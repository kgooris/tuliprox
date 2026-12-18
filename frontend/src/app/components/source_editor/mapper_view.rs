//! Full screen channel mapper of one target.

use super::mapper_model::{free_name, Catalog, ChannelKey};
use crate::{hooks::use_service_context, i18n::use_translation, model::DialogResult, services::DialogService};
use shared::model::{MapperGroupDto, MapperStateDto};
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};
use web_sys::{DragEvent, HtmlInputElement, KeyboardEvent};
use yew::{platform::spawn_local, prelude::*};

/// What is being dragged.
#[derive(Clone)]
enum Drag {
    Available { groups: Vec<usize>, channels: Vec<ChannelKey> },
    Channel(ChannelKey),
    Group(usize),
}

#[derive(Clone, Default, PartialEq)]
struct Ui {
    query: String,
    open_provider: HashSet<usize>,
    open_group: HashSet<usize>,
    selected_groups: HashSet<usize>,
    selected: HashSet<ChannelKey>,
    renaming: Option<usize>,
}

#[derive(Properties, PartialEq)]
pub struct MapperViewProps {
    pub target: AttrValue,
    pub on_close: Callback<()>,
}

#[component]
pub fn MapperView(props: &MapperViewProps) -> Html {
    let translate = use_translation();
    let services = use_service_context();
    let dialog = use_context::<DialogService>().expect("Dialog service not found");
    let state = use_state(|| None::<MapperStateDto>);
    let catalog = use_state(|| Rc::new(Catalog::default()));
    let groups = use_state(Vec::<MapperGroupDto>::new);
    let error = use_state(|| None::<String>);
    let loading = use_state(|| true);
    let saved = use_state(|| false);
    let ui = use_state(Ui::default);
    let drag = use_mut_ref(|| None::<Drag>);

    {
        let services = services.clone();
        let target = props.target.clone();
        let (state, catalog, groups, error, loading) =
            (state.clone(), catalog.clone(), groups.clone(), error.clone(), loading.clone());
        use_effect_with((), move |()| {
            spawn_local(async move {
                match services.playlist.get_mapper(&target).await {
                    Ok(mapper) => {
                        let mut inputs = Vec::new();
                        for input in &mapper.inputs {
                            match services.playlist.get_input_live_channels(input.id).await {
                                Ok(items) => inputs.push((input.name.clone(), items)),
                                Err(err) => error.set(Some(err.to_string())),
                            }
                        }
                        catalog.set(Rc::new(Catalog::new(inputs)));
                        groups.set(mapper.groups.clone());
                        state.set(Some(mapper));
                    }
                    Err(err) => error.set(Some(err.to_string())),
                }
                loading.set(false);
            });
        });
    }

    let read_only = state.as_ref().and_then(|s| s.read_only.clone());
    let editable = state.is_some() && read_only.is_none() && !catalog.groups.is_empty();
    let dirty = state.as_ref().is_some_and(|s| s.groups != *groups);
    let placed = catalog.placed(&groups);

    // every change to the published list goes through here
    let edit = {
        let catalog = (*catalog).clone();
        let groups = groups.clone();
        let ui = ui.clone();
        Callback::from(move |change: Rc<dyn Fn(&Catalog, &mut Vec<MapperGroupDto>, &mut Ui)>| {
            if !editable {
                return;
            }
            let mut next = (*groups).clone();
            let mut next_ui = (*ui).clone();
            change(&catalog, &mut next, &mut next_ui);
            next.retain(|g| g.whole.is_some() || !g.picked.is_empty() || next_ui.renaming.is_some());
            groups.set(next);
            ui.set(next_ui);
        })
    };
    let update_ui = {
        let ui = ui.clone();
        Callback::from(move |change: Rc<dyn Fn(&mut Ui)>| {
            let mut next = (*ui).clone();
            change(&mut next);
            ui.set(next);
        })
    };
    macro_rules! on_edit {
        (|$c:ident, $g:ident, $u:ident| $body:block) => {{
            let edit = edit.clone();
            Callback::from(move |_| {
                edit.emit(Rc::new(move |$c: &Catalog, $g: &mut Vec<MapperGroupDto>, $u: &mut Ui| $body));
            })
        }};
    }
    macro_rules! on_ui {
        (|$u:ident| $body:block) => {{
            let update_ui = update_ui.clone();
            Callback::from(move |_| update_ui.emit(Rc::new(move |$u: &mut Ui| $body)))
        }};
    }

    let start_drag = |what: Drag| {
        let drag = drag.clone();
        Callback::from(move |e: DragEvent| {
            e.stop_propagation();
            if let Some(data) = e.data_transfer() {
                let _ = data.set_data("text/plain", "mapper");
            }
            *drag.borrow_mut() = Some(what.clone());
        })
    };
    let allow_drop = Callback::from(|e: DragEvent| e.prevent_default());
    // drop on a group (optionally before one of its channels)
    let drop_on = |index: usize, before: Option<ChannelKey>| {
        let drag = drag.clone();
        let edit = edit.clone();
        Callback::from(move |e: DragEvent| {
            e.prevent_default();
            e.stop_propagation();
            let Some(what) = drag.borrow_mut().take() else { return };
            edit.emit(Rc::new(move |c: &Catalog, g: &mut Vec<MapperGroupDto>, u: &mut Ui| match &what {
                Drag::Available { groups, channels } => {
                    let keys: Vec<ChannelKey> =
                        groups.iter().flat_map(|p| c.provider_keys(*p)).chain(channels.iter().copied()).collect();
                    c.put(g, index, &keys, before);
                    u.selected.clear();
                    u.selected_groups.clear();
                }
                Drag::Channel(key) => c.put(g, index, &[*key], before),
                Drag::Group(from) => {
                    if *from != index && *from < g.len() {
                        let moved = g.remove(*from);
                        g.insert(index.min(g.len()), moved);
                        u.open_group.clear();
                    }
                }
            }));
        })
    };
    // drop on the empty part of the published list
    let drop_published = {
        let drag = drag.clone();
        let edit = edit.clone();
        Callback::from(move |e: DragEvent| {
            e.prevent_default();
            let Some(what) = drag.borrow_mut().take() else { return };
            edit.emit(Rc::new(move |c: &Catalog, g: &mut Vec<MapperGroupDto>, u: &mut Ui| match &what {
                Drag::Available { groups, channels } => {
                    for provider in groups {
                        c.add_whole(g, *provider);
                    }
                    c.add_as_is(g, channels);
                    u.selected.clear();
                    u.selected_groups.clear();
                }
                Drag::Group(from) => {
                    if *from < g.len() {
                        let moved = g.remove(*from);
                        g.push(moved);
                        u.open_group.clear();
                    }
                }
                Drag::Channel(_) => {}
            }));
        })
    };
    // dragging back to the provider side removes
    let drop_available = {
        let drag = drag.clone();
        let edit = edit.clone();
        Callback::from(move |e: DragEvent| {
            e.prevent_default();
            let Some(what) = drag.borrow_mut().take() else { return };
            edit.emit(Rc::new(move |c: &Catalog, g: &mut Vec<MapperGroupDto>, u: &mut Ui| match &what {
                Drag::Channel(key) => {
                    for group in g.iter_mut() {
                        if c.members(group).contains(key) {
                            c.remove(group, &[*key]);
                        }
                    }
                }
                Drag::Group(index) => {
                    if *index < g.len() {
                        g.remove(*index);
                        u.open_group.clear();
                    }
                }
                Drag::Available { .. } => {}
            }));
        })
    };

    // ---------------- provider side ----------------
    let query = ui.query.trim().to_lowercase();
    let available: Html = catalog
        .groups
        .iter()
        .enumerate()
        .map(|(p, provider)| {
            let group_matches = provider.name.to_lowercase().contains(&query);
            let hits: Vec<_> = provider
                .channels
                .iter()
                .filter(|c| group_matches || c.name.to_lowercase().contains(&query))
                .collect();
            if !group_matches && hits.is_empty() {
                return Html::default();
            }
            let open = ui.open_provider.contains(&p) || (!query.is_empty() && !group_matches);
            let used = provider.channels.iter().filter(|c| placed.contains_key(&(provider.input, c.id))).count();
            let total = provider.channels.len();
            let selected = ui.selected_groups.contains(&p);
            let label = if catalog.inputs.len() > 1 {
                format!("{} · {}", catalog.inputs[provider.input], provider.name)
            } else {
                provider.name.to_string()
            };
            let channels = if open {
                hits.iter()
                    .map(|channel| {
                        let key = (provider.input, channel.id);
                        let at = placed.get(&key).and_then(|i| groups.get(*i)).map(|g| g.name.clone());
                        let checked = selected || ui.selected.contains(&key);
                        let channels = if ui.selected.contains(&key) {
                            ui.selected.iter().copied().collect()
                        } else {
                            vec![key]
                        };
                        html! {
                            <label class="tp__mapper__row" draggable={editable.to_string()}
                                   ondragstart={start_drag(Drag::Available { groups: vec![], channels })}>
                                <input type="checkbox" {checked} disabled={selected || !editable}
                                       onchange={on_ui!(|u| { if !u.selected.remove(&key) { u.selected.insert(key); } })} />
                                <span class="tp__mapper__name">{channel.name.to_string()}</span>
                                { at.map(|name| html! {
                                    <span class="tp__mapper__done">
                                        { if name == provider.name.as_ref() { "✓".to_string() } else { format!("✓ {name}") } }
                                    </span>
                                }).unwrap_or_default() }
                            </label>
                        }
                    })
                    .collect::<Html>()
            } else {
                Html::default()
            };
            html! {
                <>
                <div class="tp__mapper__row" draggable={editable.to_string()}
                     ondragstart={start_drag(Drag::Available { groups: vec![p], channels: vec![] })}>
                    <button class="tp__mapper__icon" aria-expanded={open.to_string()} aria-label={label.clone()}
                            onclick={on_ui!(|u| { if !u.open_provider.remove(&p) { u.open_provider.insert(p); } })}>
                        { if open { "▾" } else { "▸" } }
                    </button>
                    <input type="checkbox" checked={selected} disabled={!editable} aria-label={label.clone()}
                           onchange={on_ui!(|u| { if !u.selected_groups.remove(&p) { u.selected_groups.insert(p); } })} />
                    <span class="tp__mapper__name">{label.clone()}</span>
                    <span class={classes!("tp__mapper__count", (used > 0).then_some("tp__mapper__done"))}>
                        { if used > 0 { format!("✓ {used} / {total}") } else { total.to_string() } }
                    </span>
                </div>
                if open { <div class="tp__mapper__channels">{channels}</div> }
                </>
            }
        })
        .collect();

    // ---------------- published side ----------------
    let published: Html = groups
        .iter()
        .enumerate()
        .map(|(index, group)| {
            let members = catalog.members(group);
            let open = ui.open_group.contains(&index);
            let name = group.name.clone();
            let title = if ui.renaming == Some(index) {
                let commit = {
                    let edit = edit.clone();
                    Callback::from(move |value: String| {
                        edit.emit(Rc::new(move |_: &Catalog, g: &mut Vec<MapperGroupDto>, u: &mut Ui| {
                            u.renaming = None;
                            let value = value.trim().replace(['"', '\\'], "");
                            if index < g.len() && !value.is_empty() && g[index].name != value {
                                let name = free_name(g, &value);
                                g[index].name = name;
                            }
                        }));
                    })
                };
                let on_key = {
                    let commit = commit.clone();
                    Callback::from(move |e: KeyboardEvent| {
                        if e.key() == "Enter" {
                            commit.emit(e.target_unchecked_into::<HtmlInputElement>().value());
                        }
                    })
                };
                let on_blur = Callback::from(move |e: FocusEvent| {
                    commit.emit(e.target_unchecked_into::<HtmlInputElement>().value());
                });
                html! {
                    <input class="tp__mapper__name" type="text" value={name.clone()} autofocus=true
                           aria-label={translate.t("MAPPER.GROUP_NAME")} onkeydown={on_key} onblur={on_blur} />
                }
            } else {
                html! { <span class="tp__mapper__name">{name.clone()}</span> }
            };
            let group_keys = {
                let edit = edit.clone();
                Callback::from(move |e: KeyboardEvent| {
                    let up = e.key() == "ArrowUp";
                    if !e.alt_key() || (!up && e.key() != "ArrowDown") {
                        return;
                    }
                    e.prevent_default();
                    edit.emit(Rc::new(move |_: &Catalog, g: &mut Vec<MapperGroupDto>, u: &mut Ui| {
                        let to = if up { index.checked_sub(1) } else { Some(index + 1) };
                        if let Some(to) = to.filter(|to| *to < g.len() && index < g.len()) {
                            g.swap(index, to);
                            u.open_group.clear();
                        }
                    }));
                })
            };
            let channel_rows = if open {
                let excluded: Vec<ChannelKey> = group
                    .excluded
                    .iter()
                    .filter_map(|c| catalog.inputs.iter().position(|i| *i == c.input).map(|i| (i, c.id)))
                    .collect();
                let member_rows: Html = members
                    .iter()
                    .enumerate()
                    .map(|(at, key)| {
                        let key = *key;
                        let label = catalog.channel(key).map(|(_, c)| c.name.to_string()).unwrap_or_default();
                        let previous = at.checked_sub(1).and_then(|i| members.get(i)).copied();
                        let next_after = members.get(at + 2).copied();
                        let has_next = at + 1 < members.len();
                        let row_keys = {
                            let edit = edit.clone();
                            Callback::from(move |e: KeyboardEvent| {
                                let up = e.key() == "ArrowUp";
                                if !e.alt_key() || (!up && e.key() != "ArrowDown") {
                                    return;
                                }
                                e.prevent_default();
                                e.stop_propagation();
                                if (up && previous.is_none()) || (!up && !has_next) {
                                    return;
                                }
                                let before = if up { previous } else { next_after };
                                edit.emit(Rc::new(move |c: &Catalog, g: &mut Vec<MapperGroupDto>, _: &mut Ui| {
                                    c.put(g, index, &[key], before);
                                }));
                            })
                        };
                        html! {
                            <div class="tp__mapper__row" tabindex="0" draggable={editable.to_string()}
                                 ondragstart={start_drag(Drag::Channel(key))} ondragover={allow_drop.clone()}
                                 ondrop={drop_on(index, Some(key))} onkeydown={row_keys}>
                                <span class="tp__mapper__name">{label}</span>
                                <button class="tp__mapper__icon tp__mapper__action" disabled={!editable}
                                        title={translate.t("MAPPER.REMOVE")} aria-label={translate.t("MAPPER.REMOVE")}
                                        onclick={on_edit!(|c, g, _u| { if index < g.len() { c.remove(&mut g[index], &[key]); } })}>
                                    {"✕"}
                                </button>
                            </div>
                        }
                    })
                    .collect();
                let excluded_rows: Html = excluded
                    .into_iter()
                    .map(|key| {
                        let label = catalog.channel(key).map(|(_, c)| c.name.to_string()).unwrap_or_default();
                        html! {
                            <div class="tp__mapper__row tp__mapper__row--off">
                                <span class="tp__mapper__name">{label}</span>
                                <button class="tp__mapper__icon" disabled={!editable}
                                        title={translate.t("MAPPER.RESTORE")} aria-label={translate.t("MAPPER.RESTORE")}
                                        onclick={on_edit!(|c, g, _u| { c.put(g, index, &[key], None); })}>
                                    {"↺"}
                                </button>
                            </div>
                        }
                    })
                    .collect();
                html! { <div class="tp__mapper__channels">{member_rows}{excluded_rows}</div> }
            } else {
                Html::default()
            };
            html! {
                <div class="tp__mapper__group" ondragover={allow_drop.clone()} ondrop={drop_on(index, None)}>
                    <div class="tp__mapper__row tp__mapper__row--group" tabindex="0" draggable={editable.to_string()}
                         ondragstart={start_drag(Drag::Group(index))} onkeydown={group_keys}>
                        <button class="tp__mapper__icon" aria-expanded={open.to_string()} aria-label={name.clone()}
                                onclick={on_ui!(|u| { if !u.open_group.remove(&index) { u.open_group.insert(index); } })}>
                            { if open { "▾" } else { "▸" } }
                        </button>
                        {title}
                        if let Some(whole) = group.whole.as_ref() {
                            <span class="tp__mapper__badge" title={whole.group.clone()}>{translate.t("MAPPER.AUTO")}</span>
                        }
                        <span class="tp__mapper__count">{members.len()}</span>
                        <button class="tp__mapper__icon tp__mapper__action" disabled={!editable} title={translate.t("MAPPER.SORT")}
                                onclick={on_edit!(|c, g, _u| { if index < g.len() { c.sort_by_name(&mut g[index]); } })}>
                            {"A–Z"}
                        </button>
                        <button class="tp__mapper__icon tp__mapper__action" disabled={!editable}
                                title={translate.t("MAPPER.RENAME")} aria-label={translate.t("MAPPER.RENAME")}
                                onclick={on_ui!(|u| { u.renaming = Some(index); })}>
                            {"✎"}
                        </button>
                        <button class="tp__mapper__icon tp__mapper__action" disabled={!editable}
                                title={translate.t("MAPPER.REMOVE")} aria-label={translate.t("MAPPER.REMOVE")}
                                onclick={on_edit!(|_c, g, u| {
                                    if index < g.len() {
                                        g.remove(index);
                                        u.open_group.clear();
                                    }
                                })}>
                            {"✕"}
                        </button>
                    </div>
                    {channel_rows}
                </div>
            }
        })
        .collect();

    // ---------------- actions ----------------
    let add = on_edit!(|c, g, u| {
        let mut providers: Vec<usize> = u.selected_groups.iter().copied().collect();
        providers.sort_unstable();
        for provider in providers {
            c.add_whole(g, provider);
        }
        let keys = sorted_selection(c, &u.selected);
        c.add_as_is(g, &keys);
        u.selected.clear();
        u.selected_groups.clear();
    });
    let add_to_new = {
        let edit = edit.clone();
        let new_name = translate.t("MAPPER.NEW_GROUP_NAME");
        Callback::from(move |_: MouseEvent| {
            let new_name = new_name.clone();
            edit.emit(Rc::new(move |c: &Catalog, g: &mut Vec<MapperGroupDto>, u: &mut Ui| {
                let mut providers: Vec<usize> = u.selected_groups.iter().copied().collect();
                providers.sort_unstable();
                let mut keys: Vec<ChannelKey> = providers.iter().flat_map(|p| c.provider_keys(*p)).collect();
                keys.extend(sorted_selection(c, &u.selected));
                if keys.is_empty() {
                    return;
                }
                let name = free_name(g, &new_name);
                g.push(MapperGroupDto { name, ..MapperGroupDto::default() });
                let index = g.len() - 1;
                c.put(g, index, &keys, None);
                u.renaming = Some(index);
                u.selected.clear();
                u.selected_groups.clear();
            }));
        })
    };

    let save = {
        let (state, groups, saved, services, dialog, translate, target) = (
            state.clone(),
            groups.clone(),
            saved.clone(),
            services.clone(),
            dialog.clone(),
            translate.clone(),
            props.target.clone(),
        );
        let channels = placed.len();
        Callback::from(move |_: MouseEvent| {
            let Some(current) = (*state).clone() else { return };
            let next: Vec<MapperGroupDto> = (*groups).clone();
            let question = format!("{} ({} / {})", translate.t("MAPPER.CONFIRM_SAVE"), next.len(), channels);
            let (state, groups, saved, services, dialog, translate, target) = (
                state.clone(),
                groups.clone(),
                saved.clone(),
                services.clone(),
                dialog.clone(),
                translate.clone(),
                target.clone(),
            );
            spawn_local(async move {
                if dialog.confirm(&question).await != DialogResult::Ok {
                    return;
                }
                match services.playlist.save_mapper(&target, current.revision, next).await {
                    Ok(mapper) => {
                        saved.set(true);
                        groups.set(mapper.groups.clone());
                        state.set(Some(mapper));
                        services.toastr.success(translate.t("MAPPER.SAVED"));
                    }
                    Err(err) => services.toastr.error(err.to_string()),
                }
            });
        })
    };

    let close = {
        let (on_close, saved, dialog, translate) =
            (props.on_close.clone(), saved.clone(), dialog.clone(), translate.clone());
        Callback::from(move |_: MouseEvent| {
            let (on_close, dialog) = (on_close.clone(), dialog.clone());
            let question = translate.t("MAPPER.CONFIRM_DISCARD");
            let reload = *saved;
            spawn_local(async move {
                if dirty && dialog.confirm(&question).await != DialogResult::Ok {
                    return;
                }
                // the sources editor holds the configuration from before the save
                if reload {
                    if let Some(window) = web_sys::window() {
                        let _ = window.location().reload();
                    }
                }
                on_close.emit(());
            });
        })
    };

    let set_query = {
        let update_ui = update_ui.clone();
        Callback::from(move |e: InputEvent| {
            let value = e.target_unchecked_into::<HtmlInputElement>().value();
            update_ui.emit(Rc::new(move |u: &mut Ui| u.query.clone_from(&value)));
        })
    };

    let selection = !ui.selected.is_empty() || !ui.selected_groups.is_empty();

    html! {
        <div class="tp__mapper" role="dialog" aria-modal="true" aria-label={format!("Mapper {}", props.target)}>
            <div class="tp__mapper__header">
                <button onclick={close}>{ format!("← {}", translate.t("MAPPER.BACK")) }</button>
                <h1>{ format!("Mapper · {}", props.target) }</h1>
                <span class="tp__mapper__spacer"></span>
                if dirty { <span class="tp__mapper__count">{ translate.t("MAPPER.UNSAVED") }</span> }
                <button class="primary" onclick={save} disabled={!editable || !dirty || groups.is_empty()}>
                    { translate.t("MAPPER.SAVE") }
                </button>
            </div>
            if let Some(reason) = read_only.as_ref() {
                <div class="tp__mapper__notice" role="status">{ format!("{} {reason}", translate.t("MAPPER.READ_ONLY")) }</div>
            }
            if let Some(message) = (*error).as_ref() {
                <div class="tp__mapper__notice" role="alert">{ message.clone() }</div>
            }
            if *loading {
                <div class="tp__mapper__notice">{ translate.t("MAPPER.LOADING") }</div>
            } else if state.is_some() && catalog.groups.is_empty() {
                <div class="tp__mapper__notice">{ translate.t("MAPPER.NO_CHANNELS") }</div>
            }
            <div class="tp__mapper__columns">
                <section aria-label={translate.t("MAPPER.AVAILABLE")}>
                    <h2>{ translate.t("MAPPER.AVAILABLE") }</h2>
                    <input type="search" value={ui.query.clone()} oninput={set_query}
                           placeholder={translate.t("MAPPER.SEARCH")} aria-label={translate.t("MAPPER.SEARCH")} />
                    <div class="tp__mapper__scroll" ondragover={allow_drop.clone()} ondrop={drop_available}>
                        { available }
                    </div>
                    <div class="tp__mapper__footer">
                        <span class="tp__mapper__count">
                            { format!("{} / {}", ui.selected_groups.len(), ui.selected.len()) }
                        </span>
                        <span class="tp__mapper__spacer"></span>
                        <button onclick={add} disabled={!editable || !selection}>{ translate.t("MAPPER.ADD") }</button>
                        <button onclick={add_to_new} disabled={!editable || !selection}>{ translate.t("MAPPER.ADD_NEW") }</button>
                    </div>
                </section>
                <section aria-label={translate.t("MAPPER.PUBLISHED")}>
                    <h2>{ translate.t("MAPPER.PUBLISHED") }</h2>
                    <div class="tp__mapper__scroll" ondragover={allow_drop.clone()} ondrop={drop_published}>
                        if groups.is_empty() && !*loading {
                            <div class="tp__mapper__notice">{ translate.t("MAPPER.EMPTY") }</div>
                        }
                        { published }
                    </div>
                    <div class="tp__mapper__footer">
                        <span class="tp__mapper__count">{ format!("{} / {}", groups.len(), placed.len()) }</span>
                        <span class="tp__mapper__spacer"></span>
                        <span class="tp__mapper__count">{ translate.t("MAPPER.ORDER_HINT") }</span>
                    </div>
                </section>
            </div>
        </div>
    }
}

/// Ticked channels in provider order.
fn sorted_selection(catalog: &Catalog, selected: &HashSet<ChannelKey>) -> Vec<ChannelKey> {
    let order: HashMap<ChannelKey, usize> = catalog
        .groups
        .iter()
        .flat_map(|g| g.channels.iter().map(move |c| (g.input, c.id)))
        .enumerate()
        .map(|(i, k)| (k, i))
        .collect();
    let mut keys: Vec<ChannelKey> = selected.iter().copied().collect();
    keys.sort_by_key(|k| order.get(k).copied().unwrap_or(usize::MAX));
    keys
}
