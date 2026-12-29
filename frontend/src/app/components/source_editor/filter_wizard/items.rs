//! Tab 4: the items of the provider on the left, the own list with groups and order on the right.

use super::{number, state::{Dragged, Modal, PatternAt, PatternForm, ScriptChoice, Wizard}, tabs::text_tags, Msg, Ui};
use shared::foundation::filter_tree::{PatternOp, Pick};
use shared::model::{WizardDirection, WizardItemDto, WizardKind, WizardPreviewGroupDto};
use std::{borrow::Cow, collections::HashMap};
use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlImageElement, Node};
use yew::prelude::*;

/// Groups drawn at once; the search finds the others.
const MAX_GROUPS: usize = 120;
/// Groups to choose from below the own list.
const MAX_OPTIONS: usize = 500;

pub fn items(u: &Ui) -> Html {
    let w = u.w;
    let kinds = w.shown_kinds();
    if kinds.is_empty() {
        return html! { <div class="card pad form">{ u.t("WIZARD.CHOOSE_GROUPS_FIRST_TAB_3") }</div> };
    }
    let count = |kind| {
        w.preview.as_ref().map_or(0, |p| match kind {
            WizardKind::Live => p.live,
            WizardKind::Vod => p.vod,
            WizardKind::Series => p.series,
        })
    };
    html! { <div class="fill">
        if kinds.len() > 1 {
            <div class="seg" role="group" aria-label={u.t("WIZARD.TYPE")}>
                { for kinds.into_iter().map(|kind| html! {
                    <button type="button" aria-pressed={(kind == w.kind).to_string()} onclick={u.act(move |w| { w.kind = kind; w.kind_set = true; w.selected.clear(); })}>
                        { u.kind_name(kind) }<small>{ format!(" {}", number(count(kind))) }</small>
                    </button>
                }) }
            </div>
        }
        { for w.scripts.iter().map(|script| {
            let dropped = w.drop_scripts.contains(&script.id);
            let text = if dropped {
                u.f("WIZARD.THE_MAPPING_SCRIPT_NAME_IS_REPLACED_BY_OWN", &[("name", &script.id)])
            } else {
                u.f("WIZARD.THE_MAPPING_SCRIPT_NAME_OF_THIS_TARGET_RUNS", &[("name", &script.id)])
            };
            let modal = Modal::Script(
                w.changed_scripts.iter().find(|s| s.id == script.id).unwrap_or(script).clone(),
                if dropped { ScriptChoice::Convert } else { ScriptChoice::Keep },
            );
            html! {
                <div class="note"><span class="grow">{ text }</span>
                    <button type="button" class="small" onclick={u.act(move |w| w.modal = Some(modal.clone()))}>{ u.t("WIZARD.SCRIPT") }</button>
                </div>
            }
        }) }
        <div class="two">{ provider(u) }{ own(u) }</div>
    </div> }
}

fn provider(u: &Ui) -> Html {
    let w = u.w;
    let kind = w.kind;
    let searching = !w.search_provider.trim().is_empty();
    let entries: Vec<_> = w.tree.cells.iter().filter(|(key, _)| key.has_kind(kind)).flat_map(|(_, list)| list).collect();
    let all: Vec<&WizardPreviewGroupDto> = w
        .preview
        .iter()
        .flat_map(|p| &p.provider)
        .filter(|g| w.other_groups || searching || g.count > 0 || w.switched_off.contains(&(kind, g.name.clone())) || entries.iter().any(|e| e.covers(&g.name)))
        .collect();
    let more = all.len().saturating_sub(MAX_GROUPS);
    let chosen = w.preview.as_ref().map_or(0, |p| match kind {
        WizardKind::Live => p.live,
        WizardKind::Vod => p.vod,
        WizardKind::Series => p.series,
    });
    let group = |g: &WizardPreviewGroupDto| {
        let follows = entries.iter().any(|e| e.ids.is_none() && e.covers(&g.name));
        let open = if searching { g.items.is_some() } else { w.open_provider.contains(&(kind, g.name.clone())) };
        let some = g.count > 0 && g.count < g.total;
        let (tick, toggle, name) = (g.name.clone(), (kind, g.name.clone()), g.name.clone());
        let rule = PatternForm { at: PatternAt::NewText(name), op: PatternOp::Contains, value: String::new(), field: "Name".to_string(), not: false };
        // a text rule is shown where it can be changed: only when it belongs to this group alone
        let texts = w.current_cell().and_then(|key| w.tree.cells.get(&key).map(|list| (key, list))).filter(|(key, _)| key.has_kind(kind)).and_then(|(_, list)| {
            list.iter().enumerate().find(|(_, e)| e.pick == Pick::Group(g.name.clone()) && !e.text.is_empty())
        });
        html! {
            <div class="group" key={g.name.clone()}>
                <div class="ghead">
                    <input type="checkbox" checked={g.total > 0 && g.count == g.total} ~indeterminate={some}
                        aria-label={u.f("WIZARD.ALL_OF_NAME", &[("name", &g.name)])} onchange={u.ticked(move |w, on| w.toggle_group(&tick, on))} />
                    <button type="button" class="name" aria-expanded={open.to_string()} onclick={u.act(move |w| flip(&mut w.open_provider, toggle.clone()))}>
                        { format!("{} {}", if open { "▾" } else { "▸" }, g.name) }
                    </button>
                    <span class="auto">if follows { <span title={u.t("WIZARD.NEW_ITEMS_IN_THIS_GROUP_COME_ALONG")}>{ u.t("WIZARD.COME_ALONG") }</span> }</span>
                    <span class="count">{ if g.count == g.total { number(g.total) } else { u.f("WIZARD.N_OF_ALL", &[("n", &number(g.count)), ("all", &number(g.total))]) } }</span>
                    <button type="button" class="ghost" title={u.t("WIZARD.ONLY_ITEMS_WITH_A_CERTAIN_NAME")}
                        onclick={u.act(move |w| w.modal = Some(Modal::Pattern(rule.clone())))}>{ u.t("WIZARD.RULE") }</button>
                </div>
                if let Some((at, entry)) = texts { { text_tags(u, at, &entry.text) } }
                if open {
                    { for g.items.iter().flatten().map(|i| provider_item(u, &g.name, i)) }
                    if g.items.is_none() { <p class="empty">{ u.t("WIZARD.LOADING") }</p> }
                }
                if open && g.more > 0 { <div class="row line dim">{ u.f("WIZARD.N_MORE_SEARCH_TO_FIND_THEM", &[("n", &number(g.more))]) }</div> }
            </div>
        }
    };
    // what is dragged here from the own list leaves the filter
    let takes = |dragged: &Dragged| matches!(dragged, Dragged::Item { .. });
    let (over, drop) = drop_in_list(u, takes, |w, dragged| {
        if let Dragged::Item { group, index, .. } = dragged {
            w.drop_out(&group, index);
        }
    });
    html! {
        <section class="card" aria-label={u.t("WIZARD.FROM_THE_PROVIDER")}>
            { super::intro(&u.t(match kind {
                WizardKind::Live => "WIZARD.CHOOSE_CHANNELS",
                WizardKind::Vod => "WIZARD.CHOOSE_MOVIES",
                WizardKind::Series => "WIZARD.CHOOSE_SERIES",
            }), &u.t("WIZARD.OPEN_A_GROUP_TO_PICK_SINGLE_ITEMS"), &number(chosen), &u.t("WIZARD.CHOSEN")) }
            <div class="head">
                <input type="search" placeholder={u.t("WIZARD.SEARCH_GROUPS_AND_NAMES")} aria-label={u.t("WIZARD.SEARCH_GROUPS_AND_NAMES")}
                    value={w.search_provider.clone()} oninput={u.typed(|w, v| w.search_provider = v)} />
                <label><input type="checkbox" checked={w.other_groups} onchange={u.ticked(|w, on| w.other_groups = on)} />{ u.t("WIZARD.ALSO_SHOW_OTHER_GROUPS") }</label>
            </div>
            <div class="scroll grid provider" ondragleave={Callback::from(left_list)} ondragover={over} ondrop={drop}>
                <div class="cols"><span></span><span>{ u.t("WIZARD.GROUP_ITEM") }</span><span>{ u.t("WIZARD.NEW_ITEMS") }</span><span class="count">{ u.t("WIZARD.ITEMS_2") }</span><span></span></div>
                { for w.preview.iter().flat_map(|p| &p.gone).map(|id| {
                    let id = *id;
                    html! {
                        <div class="row line missing"><span class="name">{ u.f("WIZARD.ITEM_ID", &[("id", &id)]) }</span><span class="tag wrong">{ u.t("WIZARD.NOT_AT_THE_PROVIDER") }</span>
                            <button type="button" class="small" onclick={u.act(move |w| { let kind = w.kind; w.tree.forget_item(kind, id); w.touch(); })}>{ u.t("WIZARD.REMOVE") }</button></div>
                    }
                }) }
                { for all.iter().take(MAX_GROUPS).map(|g| group(g)) }
                if more > 0 { <p class="empty">{ u.f("WIZARD.N_MORE_GROUPS_SEARCH_TO_FIND_THEM", &[("n", &more)]) }</p> }
                if w.preview.as_ref().is_none_or(|p| p.provider.is_empty()) && w.waiting { <p class="empty">{ u.t("WIZARD.LOADING") }</p> }
                else if all.is_empty() { <p class="empty">{ u.t("WIZARD.NOTHING_FOUND") }</p> }
            </div>
        </section>
    }
}

fn provider_item(u: &Ui, group: &str, item: &WizardItemDto) -> Html {
    let (group, of) = (group.to_string(), item.clone());
    let dragged = Dragged::Provider { group: group.clone(), item: item.clone() };
    html! {
        <label class="row line" key={format!("{}{:?}{}", item.input, item.id, item.name)} draggable={item.id.is_some().to_string()}
            ondragstart={starts(u, dragged)} ondragend={ends(u)}>
            <span class="grip" aria-hidden="true">{ if item.id.is_some() { "⠿" } else { "" } }</span>
            <input type="checkbox" checked={item.chosen} disabled={item.id.is_none()}
                onchange={u.ticked(move |w, on| w.toggle_item(&of, &group, on))} />
            { logo(item) }
            <span class="name">{ &item.name }</span>
            if item.id.is_none() { <span class="tag" title={u.t("WIZARD.ITS_ADDRESS_HAS_NO_NUMBER_SO_ONLY_THE_WHOLE")}>{ u.t("WIZARD.GROUP_ONLY") }</span> }
        </label>
    }
}

fn logo(item: &WizardItemDto) -> Html {
    const MISSING: &str = "assets/missing-logo.svg";
    let src = if item.logo.is_empty() { MISSING.to_string() } else { item.logo.to_string() };
    let onerror = Callback::from(|e: Event| {
        if let Some(img) = e.target_dyn_into::<HtmlImageElement>() {
            if !img.src().ends_with(MISSING) {
                img.set_src(MISSING);
            }
        }
    });
    // the name is next to it
    html! { <img class="logo" alt="" {src} loading="lazy" draggable="false" {onerror} /> }
}

fn flip<T: std::hash::Hash + Eq>(set: &mut std::collections::HashSet<T>, value: T) {
    if !set.remove(&value) {
        set.insert(value);
    }
}

/// The row or group title a drag event is on, and whether it is on the lower half.
fn row_of(e: &DragEvent) -> Option<(Element, bool)> {
    let node: Node = e.target()?.dyn_into().ok()?;
    let at = node.dyn_ref::<Element>().cloned().or_else(|| node.parent_element())?;
    let row = at.closest(".row, .ghead").ok()??;
    let rect = row.get_bounding_client_rect();
    let below = f64::from(e.client_y()) > rect.top() + rect.height() / 2.0;
    Some((row, below))
}

/// The list a drag event is in. (Yew listens at the top of the page, so `current_target` is not the list.)
fn list_of(e: &DragEvent) -> Option<Element> {
    let node: Node = e.target()?.dyn_into().ok()?;
    let at = node.dyn_ref::<Element>().cloned().or_else(|| node.parent_element())?;
    at.closest(".scroll").ok()?
}

/// Shows where something lands: a line above or below the row, or a frame around the group.
fn mark(row: &Element, place: Option<&str>) {
    if place.is_some() && row.get_attribute("data-drop").as_deref() == place {
        return;
    }
    // both lists: something can be dragged from one to the other
    if let Ok(marks) = row.closest(".two").ok().flatten().map_or_else(|| row.query_selector_all("[data-drop]"), |both| both.query_selector_all("[data-drop]")) {
        for old in (0..marks.length()).filter_map(|i| marks.item(i)?.dyn_into::<Element>().ok()) {
            let _ = old.remove_attribute("data-drop");
        }
    }
    if let Some(place) = place {
        let _ = row.set_attribute("data-drop", place);
    }
}

fn starts(u: &Ui, dragged: Dragged) -> Callback<DragEvent> {
    let now = u.w.dragged.clone();
    Callback::from(move |e: DragEvent| {
        e.stop_propagation();
        // Firefox only drags what has data
        if let Some(data) = e.data_transfer() {
            let _ = data.set_data("application/x-tuliprox", "1");
            data.set_effect_allowed("move");
        }
        now.replace(Some(dragged.clone()));
    })
}

fn ends(u: &Ui) -> Callback<DragEvent> {
    let act = u.send::<()>(|| Msg::DragEnd);
    Callback::from(move |e: DragEvent| {
        if let Some((row, _)) = row_of(&e) {
            mark(&row, None);
        }
        act.emit(());
    })
}

/// Makes a place where something can be dropped. `takes` says what: `Some(true)` goes into the group,
/// `Some(false)` above or below the row. The `usize` given to `edit` is 0 above and 1 below.
fn drop_on(
    u: &Ui,
    takes: impl Fn(&Dragged) -> Option<bool> + 'static,
    edit: impl Fn(&mut Wizard, Dragged, usize) + Clone + 'static,
) -> (Callback<DragEvent>, Callback<DragEvent>) {
    let now = u.w.dragged.clone();
    let takes = std::rc::Rc::new(move || now.borrow().as_ref().and_then(&takes));
    let also_takes = takes.clone();
    let ondragover = Callback::from(move |e: DragEvent| {
        let Some(whole) = takes() else { return };
        if let Some((row, below)) = row_of(&e) {
            e.prevent_default();
            e.stop_propagation();
            mark(&row, Some(if whole { "in" } else if below { "below" } else { "above" }));
        }
    });
    let act = [0, 1].map(|below| {
        let edit = edit.clone();
        u.act::<()>(move |w| {
            let dragged = w.dragged.take();
            if let Some(dragged) = dragged {
                edit(w, dragged, below);
            }
        })
    });
    let ondrop = Callback::from(move |e: DragEvent| {
        if let Some((row, below)) = row_of(&e).filter(|_| also_takes().is_some()) {
            e.prevent_default();
            e.stop_propagation();
            mark(&row, None);
            act[usize::from(below)].emit(());
        }
    });
    (ondragover, ondrop)
}

/// Makes a whole list a place to drop, for what its rows do not take.
fn drop_in_list(
    u: &Ui,
    takes: impl Fn(&Dragged) -> bool + 'static,
    edit: impl Fn(&mut Wizard, Dragged) + Clone + 'static,
) -> (Callback<DragEvent>, Callback<DragEvent>) {
    let now = u.w.dragged.clone();
    let list = std::rc::Rc::new(move |e: &DragEvent| {
        let taken = now.borrow().as_ref().is_some_and(&takes);
        list_of(e).filter(|_| taken)
    });
    let also_list = list.clone();
    let ondragover = Callback::from(move |e: DragEvent| {
        if let Some(list) = list(&e) {
            e.prevent_default();
            mark(&list, Some("in"));
        }
    });
    let act = u.act::<()>(move |w| {
        let dragged = w.dragged.take();
        if let Some(dragged) = dragged {
            edit(w, dragged);
        }
    });
    let ondrop = Callback::from(move |e: DragEvent| {
        if let Some(list) = also_list(&e) {
            e.prevent_default();
            mark(&list, None);
            act.emit(());
        }
    });
    (ondragover, ondrop)
}

/// The mark goes away when the mouse leaves the list.
fn left_list(e: DragEvent) {
    let to = e.related_target().and_then(|t| t.dyn_into::<Node>().ok());
    if let Some(list) = list_of(&e) {
        if !list.contains(to.as_ref()) {
            mark(&list, None);
        }
    }
}

fn own(u: &Ui) -> Html {
    let w = u.w;
    let kind = w.kind;
    let names = w.own_names();
    let search = w.search_own.trim().to_lowercase();
    let known: HashMap<&str, &WizardPreviewGroupDto> = w.preview.iter().flat_map(|p| &p.own).map(|g| (g.name.as_str(), g)).collect();
    let blank = |name: &str| Cow::Owned(WizardPreviewGroupDto { name: name.to_string(), items: Some(vec![]), ..Default::default() });
    let groups: Vec<(usize, Cow<WizardPreviewGroupDto>)> = names
        .iter()
        .enumerate()
        .map(|(at, name)| (at, known.get(name.as_str()).map_or_else(|| blank(name), |g| Cow::Borrowed(*g))))
        .filter(|(_, g)| search.is_empty() || g.name.to_lowercase().contains(&search) || g.items.as_ref().is_some_and(|i| !i.is_empty()))
        .collect();
    let more = groups.len().saturating_sub(MAX_GROUPS);
    let outputs = w.target_dto().map(|t| t.outputs.clone()).unwrap_or_default();
    let only_strm = !outputs.is_empty() && outputs.iter().all(|o| o == "strm");
    let has_order = w.layout.auto.iter().any(|a| a.kind == kind && a.group.is_none());
    let destination = if names.contains(&w.destination) { w.destination.clone() } else { names.first().cloned().unwrap_or_default() };
    let (to, also) = (destination.clone(), destination.clone());
    let selected = w.selected.len();
    let rules = w.layout.rules.clone();
    // next to the rows: a new item goes to the group where it belongs
    let takes = |dragged: &Dragged| matches!(dragged, Dragged::Provider { item, .. } if !item.chosen);
    let (over, drop) = drop_in_list(u, takes, |w, dragged| {
        if let Dragged::Provider { group, item } = dragged {
            w.drop_provider(&group, &item, None, None);
        }
    });
    let in_list: u32 = w.preview.iter().flat_map(|p| &p.own).map(|g| g.total).sum();
    html! {
        <section class="card" aria-label={u.t("WIZARD.YOUR_LIST")}>
            { super::intro(&u.t("WIZARD.YOUR_LIST"), &u.t("WIZARD.DRAG_GROUPS_AND_ITEMS_INTO_ORDER"),
                &if names.len() == 1 { u.t("WIZARD.1_GROUP") } else { u.f("WIZARD.N_GROUPS", &[("n", &names.len())]) }, &u.f("WIZARD.N_ITEMS", &[("n", &number(in_list))])) }
            <div class="head">
                <input type="search" placeholder={u.t("WIZARD.SEARCH_YOUR_LIST")} aria-label={u.t("WIZARD.SEARCH_YOUR_LIST")}
                    value={w.search_own.clone()} oninput={u.typed(|w, v| w.search_own = v)} />
                <button type="button" onclick={u.act(|w| w.open_sort(None))}>{ u.t("WIZARD.SORT_ALL") }{ if has_order { " ✓" } else { "" } }</button>
                <button type="button" onclick={u.act(|w| w.modal = Some(Modal::NewGroup(String::new())))}>{ u.t("WIZARD.GROUP_2") }</button>
            </div>
            if w.target.is_none() {
                <div class="note">{ u.t("WIZARD.OWN_GROUPS_AND_ORDER_BELONG_TO_A_TARGET") }{ " " }{ u.target_select() }</div>
            } else if !w.is_new() && w.joins_target() {
                <div class="note">{ u.t("WIZARD.THE_FILTER_IS_ADDED_TO_THIS_TARGET_WHEN_YOU") }{ " " }{ u.target_select() }</div>
            } else if only_strm {
                <div class="note">{ u.t("WIZARD.THIS_TARGET_ONLY_WRITES_STRM_FILES_THOSE") }</div>
            } else if outputs.iter().any(|o| o == "strm") {
                <div class="head thin dim">{ u.t("WIZARD.THE_ORDER_COUNTS_FOR_XTREAM_AND_M3U_NOT_FOR") }</div>
            }
            <div class="head thin">
                <span class="dim grow">{ if !search.is_empty() { u.t("WIZARD.CLEAR_THE_SEARCH_TO_CHANGE_THE_ORDER") } else if rules.is_empty() { u.t("WIZARD.PLACED_BY_HAND_FIRST_THEN_THE_AUTOMATIC") } else {
                    u.f("WIZARD.N_OTHER_SORT_RULES_OF_THIS_TARGET_COME", &[("n", &rules.len())])
                } }</span>
                <button type="button" class="ghost" onclick={u.act(move |w| w.modal = Some(Modal::Rules(rules.clone())))}>{ u.t("WIZARD.OTHER_SORT_RULES") }</button>
            </div>
            <div class="scroll grid own" ondragleave={Callback::from(left_list)} ondragover={over} ondrop={drop}>
                <div class="cols"><span></span><span>{ u.t("WIZARD.GROUP_ITEM") }</span><span class="count">{ u.t("WIZARD.ITEMS_2") }</span><span>{ u.t("WIZARD.ORDER") }</span><span></span></div>
                { for groups.iter().take(MAX_GROUPS).map(|(at, g)| own_group(u, *at, names.len(), g, search.is_empty())) }
                if more > 0 { <p class="empty">{ u.f("WIZARD.N_MORE_GROUPS_SEARCH_TO_FIND_THEM", &[("n", &more)]) }</p> }
                if groups.is_empty() { <p class="empty">{ if w.waiting { u.t("WIZARD.LOADING") } else { u.t("WIZARD.NOTHING_HERE_YET_TICK_SOMETHING_ON_THE_LEFT") } }</p> }
            </div>
            <div class="foot2"><div class="bar">
                <span class="dim grow">{ if selected > 0 { u.f("WIZARD.N_SELECTED", &[("n", &selected)]) } else { u.t("WIZARD.SELECT_ITEMS_TO_MOVE_THEM_OR_DRAG_THEM") } }</span>
                <select aria-label={u.t("WIZARD.GROUP")} onchange={u.picked(|w, v| w.destination = v)}>
                    { for names.iter().enumerate().filter(|(i, n)| *i < MAX_OPTIONS || **n == destination).map(|(_, n)| html! { <option value={n.clone()} selected={*n == destination}>{ n }</option> }) }
                </select>
                <button type="button" disabled={selected == 0} onclick={u.act(move |w| w.put_selected(&to, false))}>{ u.t("WIZARD.MOVE_HERE") }</button>
                <button type="button" disabled={selected == 0} title={u.t("WIZARD.THE_ITEM_IS_THEN_IN_BOTH_GROUPS")}
                    onclick={u.act(move |w| w.put_selected(&also, true))}>{ u.t("WIZARD.ALSO_ADD_HERE") }</button>
            </div></div>
        </section>
    }
}

fn own_group(u: &Ui, at: usize, of: usize, g: &WizardPreviewGroupDto, movable: bool) -> Html {
    let w = u.w;
    let kind = w.kind;
    // a search opens what it finds, and nothing can be moved then
    let open = if movable { w.open_own.contains(&(kind, g.name.clone())) } else { g.items.is_some() };
    // the provider has no group of this name
    let is_own = !g.by_script && !w.groups.iter().flat_map(|l| l.iter()).any(|x| x.kind == kind && x.name == g.name);
    let sorted = w.layout.auto.iter().any(|a| a.kind == kind && a.group.as_ref() == Some(&g.name));
    let (name, rename, sort, empty) = (g.name.clone(), g.name.clone(), g.name.clone(), g.name.clone());
    let (over, drop) = {
        let name = g.name.clone();
        let here = g.name.clone();
        let takes = move |dragged: &Dragged| match dragged {
            Dragged::Group(_) => movable.then_some(false),
            Dragged::Item { group, copy, .. } => (movable && *group != here && !copy).then_some(true),
            Dragged::Provider { .. } => movable.then_some(true),
        };
        drop_on(u, takes, move |w, dragged, below| match dragged {
            Dragged::Group(from) => w.move_group(from, landing(from, at + below)),
            Dragged::Item { group, index, .. } => w.drop_item(&group, index, &name, None),
            Dragged::Provider { group, item } => w.drop_provider(&group, &item, Some(&name), None),
        })
    };
    let items = g.items.as_deref().unwrap_or_default();
    html! {
        <div class="group" key={g.name.clone()}>
            <div class="ghead" draggable={movable.to_string()} ondragstart={starts(u, Dragged::Group(at))}
                ondragend={ends(u)} ondragover={over} ondrop={drop}>
                <span class="grip" aria-hidden="true">{ "⠿" }</span>
                <span class="cell">
                <button type="button" class="name" aria-expanded={open.to_string()} onclick={u.act(move |w| flip(&mut w.open_own, (kind, name.clone())))}>
                    { format!("{} {}", if open { "▾" } else { "▸" }, g.name) }
                </button>
                if is_own { <span class="tag in">{ u.t("WIZARD.OWN_GROUP") }</span> }
                if g.by_script { <span class="tag auto">{ u.t("WIZARD.BY_SCRIPT") }</span> }
                if sorted { <span class="tag">{ u.t("WIZARD.SORTED") }</span> }
                </span>
                <span class="count">{ number(g.total) }</span>
                <span class="acts">{ arrows(u, &g.name, at, of, movable, Wizard::move_group) }</span>
                <span class="acts">
                <button type="button" class="ghost" onclick={u.act(move |w| w.modal = Some(Modal::Rename(rename.clone(), rename.clone())))}>{ u.t("WIZARD.RENAME") }</button>
                if g.total == 0 && is_own {
                    <button type="button" class="ghost remove" title={u.t("WIZARD.REMOVE")} aria-label={u.f("WIZARD.REMOVE_NAME", &[("name", &g.name)])}
                        onclick={u.act(move |w| w.remove_empty_group(&empty))}>{ "✕" }</button>
                } else {
                    <button type="button" class="ghost" onclick={u.act(move |w| w.open_sort(Some(sort.clone())))}>{ u.t("WIZARD.SORT") }</button>
                }
                </span>
            </div>
            if open {
                { for items.iter().enumerate().map(|(i, item)| own_item(u, &g.name, i, items.len(), item, movable)) }
            }
            if open && g.more > 0 { <div class="row line dim">{ u.f("WIZARD.N_MORE_SEARCH_TO_FIND_THEM", &[("n", &number(g.more))]) }</div> }
            if open && g.items.is_none() { <p class="empty">{ u.t("WIZARD.LOADING") }</p> }
            else if open && items.is_empty() { <p class="empty">{ u.t("WIZARD.DRAG_ITEMS_HERE_OR_SELECT_THEM_AND_MOVE_THEM") }</p> }
        </div>
    }
}

/// Where something of place `from` ends up when it is put before place `before`.
fn landing(from: usize, before: usize) -> usize { if before > from { before - 1 } else { before } }

fn arrows(u: &Ui, name: &str, at: usize, of: usize, movable: bool, go: impl Fn(&mut Wizard, usize, usize) + Clone + 'static) -> Html {
    let down = go.clone();
    html! { <>
        <button type="button" class="ghost" disabled={!movable || at == 0} aria-label={u.f("WIZARD.MOVE_NAME_UP", &[("name", &name)])}
            onclick={u.act(move |w| go(w, at, at.saturating_sub(1)))}>{ "↑" }</button>
        <button type="button" class="ghost" disabled={!movable || at + 1 >= of} aria-label={u.f("WIZARD.MOVE_NAME_DOWN", &[("name", &name)])}
            onclick={u.act(move |w| down(w, at, at + 1))}>{ "↓" }</button>
    </> }
}

fn own_item(u: &Ui, group: &str, at: usize, of: usize, item: &WizardItemDto, movable: bool) -> Html {
    let kind = u.w.kind;
    let key = item.id.map(|id| (item.input.clone(), id, item.from.clone()));
    let selected = key.as_ref().is_some_and(|key| u.w.selected.contains(key));
    let movable = movable && item.id.is_some();
    let (over, drop) = {
        let name = group.to_string();
        let here = group.to_string();
        let takes = move |dragged: &Dragged| {
            let fits = match dragged {
                Dragged::Item { group: from, copy, .. } => *from == here || !copy,
                Dragged::Provider { .. } => true,
                Dragged::Group(_) => false,
            };
            (movable && fits).then_some(false)
        };
        drop_on(u, takes, move |w, dragged, below| match dragged {
            Dragged::Item { group, index, .. } => w.drop_item(&group, index, &name, Some(at + below)),
            Dragged::Provider { group, item } => w.drop_provider(&group, &item, Some(&name), Some(at + below)),
            Dragged::Group(_) => {}
        })
    };
    let (whole, provider_group) = (item.clone(), if item.group.is_empty() { item.from.clone() } else { item.group.clone() });
    let (group_name, copy_of) = (group.to_string(), (item.input.clone(), item.id, group.to_string()));
    html! {
        <div class="row" key={format!("{}{:?}{}{}", item.input, item.id, item.name, item.copy)} draggable={movable.to_string()}
            ondragstart={starts(u, Dragged::Item { group: group.to_string(), index: at, copy: item.copy })} ondragend={ends(u)} ondragover={over} ondrop={drop}>
            <span></span>
            <span class="cell">
                <span class="grip" aria-hidden="true">{ "⠿" }</span>
                <input type="checkbox" checked={selected} disabled={item.copy || key.is_none()} aria-label={u.f("WIZARD.SELECT_NAME", &[("name", &item.name)])}
                    onchange={u.ticked(move |w, on| if let Some(key) = &key {
                        if on { w.selected.insert(key.clone()); } else { w.selected.remove(key); }
                    })} />
                <span class="num">{ at + 1 }</span>
                { logo(item) }
                <span class="name">{ &item.name }</span>
                if item.copy {
                    <span class="tag in">{ u.t("WIZARD.ALSO_HERE") }</span>
                    <button type="button" class="ghost" aria-label={u.f("WIZARD.REMOVE_THE_COPY_OF_NAME", &[("name", &item.name)])}
                        onclick={u.act(move |w| w.remove_copy(kind, &copy_of.0, copy_of.1, &copy_of.2))}>{ "✕" }</button>
                } else if !item.from.is_empty() && item.from != group {
                    <span class="tag">{ &item.from }</span>
                }
            </span>
            <span class="acts">{ arrows(u, &item.name, at, of, movable, move |w, from, to| w.move_item(&group_name, from, to)) }</span>
            <span class="acts">
                if item.id.is_some() && !item.copy {
                    <button type="button" class="ghost remove" title={u.t("WIZARD.REMOVE")} aria-label={u.f("WIZARD.REMOVE_NAME", &[("name", &item.name)])}
                        onclick={u.act(move |w| w.toggle_item(&whole, &provider_group, false))}>{ "✕" }</button>
                }
            </span>
        </div>
    }
}

pub fn direction_options(u: &Ui, now: WizardDirection) -> Html {
    [(WizardDirection::Asc, "asc", u.t("WIZARD.A_Z")), (WizardDirection::Desc, "desc", u.t("WIZARD.Z_A")), (WizardDirection::None, "none", u.t("WIZARD.PROVIDER_ORDER_2"))]
        .into_iter()
        .map(|(d, value, label)| html! { <option {value} selected={d == now}>{ label }</option> })
        .collect()
}
