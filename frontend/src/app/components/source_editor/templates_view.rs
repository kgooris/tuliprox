//! The Templates screen: all filter templates of the sources, with the same rule builder as the target filter.

use super::filter_builder::FilterBuilder;
use crate::{hooks::use_service_context, i18n::use_translation};
use shared::model::{TemplateDto, TemplateEditDto, TemplateListDto, TemplateSaveDto};
use std::rc::Rc;
use web_sys::HtmlInputElement;
use yew::{platform::spawn_local, prelude::*};

#[component]
pub fn TemplatesView() -> Html {
    let translate = use_translation();
    let services = use_service_context();
    let data = use_state(|| None::<Rc<TemplateListDto>>);
    // the template which is opened; `None` while a new one is being made
    let selected = use_state(|| None::<String>);
    let editing = use_state(|| false);
    let name = use_state(String::new);
    let draft = use_state(|| (String::new(), false));
    let initial = use_state(String::new);
    let editor_key = use_state(|| 0_u32);
    let message = use_state(|| None::<(bool, String)>);
    let busy = use_state(|| false);

    let load = {
        let (services, data, message) = (services.clone(), data.clone(), message.clone());
        Callback::from(move |()| {
            let (services, data, message) = (services.clone(), data.clone(), message.clone());
            spawn_local(async move {
                match services.playlist.get_templates().await {
                    Ok(list) => data.set(Some(Rc::new(list))),
                    Err(err) => message.set(Some((false, err.to_string()))),
                }
            });
        })
    };
    {
        let load = load.clone();
        use_effect_with((), move |()| load.emit(()));
    }

    let open = {
        let (selected, editing, name, draft, initial, editor_key, message) =
            (selected.clone(), editing.clone(), name.clone(), draft.clone(), initial.clone(), editor_key.clone(), message.clone());
        Callback::from(move |template: TemplateDto| {
            selected.set(Some(template.name.clone()));
            editing.set(true);
            name.set(template.name.clone());
            draft.set((template.value.clone(), !template.multi));
            initial.set(template.value.clone());
            editor_key.set(*editor_key + 1);
            message.set(None);
        })
    };
    // a new template, or a copy of the opened one
    let start_new = {
        let (selected, editing, name, draft, initial, editor_key, message) =
            (selected.clone(), editing.clone(), name.clone(), draft.clone(), initial.clone(), editor_key.clone(), message.clone());
        Callback::from(move |(new_name, value): (String, String)| {
            selected.set(None);
            editing.set(true);
            name.set(new_name);
            draft.set((value.clone(), !value.trim().is_empty()));
            initial.set(value);
            editor_key.set(*editor_key + 1);
            message.set(None);
        })
    };

    let current: Option<TemplateDto> = (*selected)
        .as_ref()
        .and_then(|n| data.as_ref().and_then(|d| d.templates.iter().find(|t| &t.name == n).cloned()));
    let is_multi = current.as_ref().is_some_and(|t| t.multi);
    let used = current.as_ref().map(|t| t.used_by.clone()).unwrap_or_default();

    let save = {
        let (services, data, selected, name, draft, message, busy, initial) =
            (services.clone(), data.clone(), selected.clone(), name.clone(), draft.clone(), message.clone(), busy.clone(), initial.clone());
        Callback::from(move |_| {
            let Some(list) = (*data).clone() else { return };
            let edit = TemplateEditDto {
                revision: list.revision.clone(),
                save: Some(TemplateSaveDto { old: (*selected).clone(), name: name.trim().to_string(), value: draft.0.clone() }),
                delete: None,
            };
            let (services, data, selected, message, busy, initial) =
                (services.clone(), data.clone(), selected.clone(), message.clone(), busy.clone(), initial.clone());
            let saved_name = name.trim().to_string();
            let saved_value = draft.0.clone();
            busy.set(true);
            spawn_local(async move {
                match services.playlist.edit_templates(edit).await {
                    Ok(list) => {
                        data.set(Some(Rc::new(list)));
                        selected.set(Some(saved_name));
                        initial.set(saved_value);
                        message.set(Some((true, "✓".to_string())));
                    }
                    Err(err) => message.set(Some((false, err.to_string()))),
                }
                busy.set(false);
            });
        })
    };
    let delete = {
        let (services, data, selected, editing, message, busy) =
            (services.clone(), data.clone(), selected.clone(), editing.clone(), message.clone(), busy.clone());
        let confirm_text = translate.t("TEMPLATES.CONFIRM_DELETE");
        Callback::from(move |_| {
            let (Some(list), Some(target)) = ((*data).clone(), (*selected).clone()) else { return };
            let confirmed = web_sys::window().and_then(|w| w.confirm_with_message(&format!("{confirm_text} {target}")).ok()).unwrap_or(false);
            if !confirmed {
                return;
            }
            let edit = TemplateEditDto { revision: list.revision.clone(), save: None, delete: Some(target) };
            let (services, data, selected, editing, message, busy) =
                (services.clone(), data.clone(), selected.clone(), editing.clone(), message.clone(), busy.clone());
            busy.set(true);
            spawn_local(async move {
                match services.playlist.edit_templates(edit).await {
                    Ok(list) => {
                        data.set(Some(Rc::new(list)));
                        selected.set(None);
                        editing.set(false);
                        message.set(Some((true, "✓".to_string())));
                    }
                    Err(err) => message.set(Some((false, err.to_string()))),
                }
                busy.set(false);
            });
        })
    };

    let on_name = { let name = name.clone(); Callback::from(move |e: InputEvent| { let input: HtmlInputElement = e.target_unchecked_into(); name.set(input.value()); }) };
    let on_change = { let draft = draft.clone(); Callback::from(move |value: (String, bool)| draft.set(value)) };
    let new_click = { let start_new = start_new.clone(); Callback::from(move |_| start_new.emit((String::new(), String::new()))) };
    let copy_click = {
        let (start_new, name, draft) = (start_new.clone(), name.clone(), draft.clone());
        Callback::from(move |_| start_new.emit((format!("{}_copy", *name), draft.0.clone())))
    };

    let templates: Rc<Vec<TemplateDto>> = Rc::new(data.as_ref().map(|d| d.templates.clone()).unwrap_or_default());
    let name_ok = {
        let n = name.trim();
        !n.is_empty() && n.chars().all(|c| c.is_alphanumeric() || c == '_')
    };
    let name_taken = templates.iter().any(|t| t.name == name.trim() && Some(&t.name) != (*selected).as_ref());
    let can_save = !*busy && !is_multi && name_ok && !name_taken && draft.1;
    let renamed = (*selected).as_ref().is_some_and(|s| s != name.trim()) && !used.is_empty();

    let list_html = templates.iter().map(|t| {
        let on_open = { let open = open.clone(); let t = t.clone(); Callback::from(move |_| open.emit(t.clone())) };
        let active = (*selected).as_deref() == Some(t.name.as_str());
        html! {
            <li key={t.name.clone()}>
                <button class={classes!("tp__tpl__item", active.then_some("on"))} onclick={on_open}>
                    <span class="tp__mapper__name">{ t.name.clone() }</span>
                    <small class="tp__fb__value">{ t.value.split_whitespace().collect::<Vec<_>>().join(" ") }</small>
                    <span class="tp__tpl__meta">
                        <span class="tp__mapper__badge">{ if t.location == "inline" { translate.t("TEMPLATES.INLINE") } else { t.location.clone() } }</span>
                        if t.multi { <span class="tp__mapper__badge">{ translate.t("TEMPLATES.MULTI") }</span> }
                        <span class="tp__mapper__count">{
                            if t.used_by.is_empty() { translate.t("TEMPLATES.UNUSED") } else { format!("{} {}", translate.t("TEMPLATES.USED_BY"), t.used_by.join(", ")) }
                        }</span>
                    </span>
                </button>
            </li>
        }
    }).collect::<Html>();

    html! {
        <div class="tp__mapper tp__tpl">
            <div class="tp__mapper__header">
                <h1>{ translate.t("TEMPLATES.TITLE") }</h1>
                <span class="tp__mapper__spacer"></span>
                <button class="primary" onclick={new_click}>{ format!("+ {}", translate.t("TEMPLATES.NEW")) }</button>
            </div>
            <div class="tp__tpl__body">
                <aside class="tp__mapper__scroll">
                    <p class="tp__mapper__notice">{ translate.t("TEMPLATES.HINT") }</p>
                    if data.is_none() { <p class="tp__mapper__notice">{ translate.t("FILTER_BUILDER.LOADING") }</p> }
                    <ul class="tp__tpl__list">{ list_html }</ul>
                </aside>
                <main class="tp__tpl__editor">
                    if let Some((ok, text)) = (*message).as_ref() {
                        <div class={classes!("tp__mapper__notice", (!*ok).then_some("tp__fb__bad"))} role="alert">{ text.clone() }</div>
                    }
                    if !*editing {
                        <p class="tp__mapper__notice">{ translate.t("TEMPLATES.PICK") }</p>
                    } else {
                        <div class="tp__tpl__bar">
                            <label>{ translate.t("TEMPLATES.NAME") }<input type="text" value={(*name).clone()} oninput={on_name} /></label>
                            if !name_ok && !name.is_empty() { <span class="tp__fb__bad">{ translate.t("TEMPLATES.NAME_INVALID") }</span> }
                            if name_taken { <span class="tp__fb__bad">{ translate.t("TEMPLATES.NAME_TAKEN") }</span> }
                            if renamed { <span class="tp__mapper__count">{ format!("{} {}", translate.t("TEMPLATES.RENAME_HINT"), used.join(", ")) }</span> }
                            <span class="tp__mapper__spacer"></span>
                            if selected.is_some() {
                                <button onclick={copy_click}>{ translate.t("TEMPLATES.DUPLICATE") }</button>
                                <button disabled={!used.is_empty() || *busy} onclick={delete}
                                    title={if used.is_empty() { String::new() } else { translate.t("TEMPLATES.DELETE_BLOCKED") }}>
                                    { translate.t("TEMPLATES.DELETE") }
                                </button>
                            }
                            <button class="primary" disabled={!can_save} onclick={save}>{ translate.t("TEMPLATES.SAVE") }</button>
                        </div>
                        if is_multi {
                            <p class="tp__mapper__notice">{ translate.t("TEMPLATES.MULTI_HINT") }</p>
                            <pre class="tp__fb__pre">{ (*initial).clone() }</pre>
                        } else {
                            <FilterBuilder
                                key={*editor_key}
                                text={(*initial).clone()}
                                templates={templates.clone()}
                                self_name={(*selected).clone()}
                                allow_templates={false}
                                {on_change} />
                        }
                    }
                </main>
            </div>
        </div>
    }
}
