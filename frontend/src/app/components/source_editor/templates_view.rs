//! The Templates screen: a table of all filters. One of them opens in the filter wizard.

use super::{
    filter_jump::FilterJump,
    filter_wizard::{FilterRequest, FilterWizard},
};
use crate::{
    app::components::AppIcon,
    hooks::use_service_context,
    i18n::use_translation,
    model::{DialogAction, DialogActions, DialogResult},
    services::DialogService,
};
use shared::foundation::filter_tree;
use shared::model::{TemplateDto, WizardCountDto, WizardDeleteDto, WizardOverviewDto};
use std::{cell::RefCell, rc::Rc};
use web_sys::HtmlTextAreaElement;
use yew::{platform::spawn_local, prelude::*};

/// A rule in the text that matches every group, such as `^XX|`.
fn matches_everything(text: &str) -> bool {
    filter_tree::FilterTree::read(text, &[], &[]).is_ok_and(|tree| {
        tree.cells
            .values()
            .flatten()
            .any(|e| matches!(&e.pick, filter_tree::Pick::Rule(pattern) if filter_tree::matches_everything(pattern)))
    })
}

#[component]
pub fn TemplatesView() -> Html {
    let translate = use_translation();
    let services = use_service_context();
    let dialog = use_context::<DialogService>().expect("Dialog service not found");
    let jump = use_context::<FilterJump>();
    let overview = use_state(|| None::<Rc<WizardOverviewDto>>);
    let counts = use_state(Vec::<WizardCountDto>::new);
    // what is open in the wizard; the number makes every opening a new one
    let open = use_state(|| None::<(u32, FilterRequest)>);
    let message = use_state(|| None::<(bool, String)>);
    let t = |key: &str| translate.t(&format!("TEMPLATES.{key}"));

    let load_counts = {
        let (services, counts) = (services.clone(), counts.clone());
        Callback::from(move |()| {
            let (services, counts) = (services.clone(), counts.clone());
            spawn_local(async move {
                if let Ok(list) = services.playlist.wizard_counts().await {
                    counts.set(list);
                }
            });
        })
    };
    // always from the current files; `then` runs with the fresh data
    let load = {
        let (services, overview, message) = (services.clone(), overview.clone(), message.clone());
        Callback::from(move |then: Callback<()>| {
            let (services, overview, message) = (services.clone(), overview.clone(), message.clone());
            spawn_local(async move {
                match services.playlist.wizard_overview().await {
                    Ok(data) => {
                        overview.set(Some(Rc::new(data)));
                        then.emit(());
                    }
                    Err(err) => message.set(Some((false, err.to_string()))),
                }
            });
        })
    };
    {
        let (load, load_counts) = (load.clone(), load_counts.clone());
        use_effect_with((), move |()| load.emit(load_counts));
    }

    let start = {
        let (load, open, message) = (load.clone(), open.clone(), message.clone());
        let number = use_mut_ref(|| 0_u32);
        Callback::from(move |request: FilterRequest| {
            *number.borrow_mut() += 1;
            let no = *number.borrow();
            message.set(None);
            let open = open.clone();
            load.emit(Callback::from(move |()| open.set(Some((no, request.clone())))));
        })
    };
    {
        let start = start.clone();
        use_effect_with(jump.as_ref().and_then(|j| j.request.clone()), move |request| {
            if let Some((_, request)) = request.clone() {
                start.emit(request);
            }
        });
    }
    // saving a filter reloads the sources, which would drop changes that are not saved there
    let start_here = {
        let (start, dialog, jump) = (start.clone(), dialog.clone(), jump.clone());
        let question = t("UNSAVED_SOURCES");
        Callback::from(move |request: FilterRequest| {
            let (start, dialog, question) = (start.clone(), dialog.clone(), question.clone());
            let unsaved = jump.as_ref().is_some_and(|j| (j.unsaved_sources.borrow())());
            spawn_local(async move {
                if !unsaved || dialog.confirm(&question).await == DialogResult::Ok {
                    start.emit(request);
                }
            });
        })
    };

    let on_close = {
        let (open, load, load_counts, message, services, jump) =
            (open.clone(), load.clone(), load_counts.clone(), message.clone(), services.clone(), jump.clone());
        let saved_text = t("SAVED");
        Callback::from(move |saved: Option<String>| {
            let from_sources = open.as_ref().is_some_and(|(_, r)| r.from_sources);
            open.set(None);
            if let Some(name) = saved {
                let text = saved_text.replace("{name}", &name);
                if from_sources { services.toastr.success(text) } else { message.set(Some((true, text))) }
                let services = services.clone();
                spawn_local(async move {
                    let _ = services.config.get_server_config().await;
                });
                load.emit(load_counts.clone());
            }
            if let Some(jump) = jump.as_ref().filter(|_| from_sources) {
                jump.back.emit(());
            }
        })
    };

    let paste = {
        let (start_here, dialog) = (start_here.clone(), dialog.clone());
        let (title, hint) = (t("PASTE_TITLE"), t("PASTE_HINT"));
        Callback::from(move |_: MouseEvent| {
            let (start_here, dialog) = (start_here.clone(), dialog.clone());
            // the text field is gone once the dialog is closed
            let pasted = Rc::new(RefCell::new(String::new()));
            let oninput = {
                let pasted = pasted.clone();
                Callback::from(move |e: InputEvent| *pasted.borrow_mut() = e.target_unchecked_into::<HtmlTextAreaElement>().value())
            };
            let content = html! {
                <div class="tp__tpl-paste">
                    <h3>{ title.clone() }</h3><p>{ hint.clone() }</p>
                    <textarea {oninput} rows="9" spellcheck="false" aria-label={title.clone()} />
                </div>
            };
            let actions = DialogActions {
                left: None,
                right: vec![
                    DialogAction::new("cancel", "LABEL.CANCEL", DialogResult::Cancel, None, None),
                    DialogAction::new("ok", "TEMPLATES.PASTE_OK", DialogResult::Ok, None, Some("primary".to_string())),
                ],
            };
            spawn_local(async move {
                if dialog.content(content, Some(actions), false).await != DialogResult::Ok {
                    return;
                }
                let text = pasted.borrow().clone();
                if !text.trim().is_empty() {
                    start_here.emit(FilterRequest { text: Some(text.trim().to_string()), ..Default::default() });
                }
            });
        })
    };

    let delete = {
        let (services, overview, message, dialog, load_counts) =
            (services.clone(), overview.clone(), message.clone(), dialog.clone(), load_counts.clone());
        let (title, text, in_use, empty) = (t("DELETE_TITLE"), t("DELETE_TEXT"), t("DELETE_IN_USE"), t("DELETE_LEAVES_EMPTY"));
        Callback::from(move |name: String| {
            let Some(current) = (*overview).clone() else { return };
            let used_by = current.templates.iter().find(|x| x.name == name).map(|x| x.used_by.clone()).unwrap_or_default();
            let content = html! {
                <div class="tp__tpl-confirm">
                    <div class="tp__tpl-confirm__icon"><AppIcon name="Warning" /></div>
                    <div class="tp__tpl-confirm__body">
                        <h3>{ title.clone() }</h3>
                        <p>{ text.clone() } <span class="tp__tpl-confirm__name">{ name.clone() }</span></p>
                        if !used_by.is_empty() {
                            <p>{ in_use.clone() }{ for used_by.iter().map(|n| html! { <span class="tp__tpl-confirm__name">{ n.clone() }</span> }) }</p>
                            <p>{ empty.clone() }</p>
                        }
                    </div>
                </div>
            };
            let actions = DialogActions {
                left: None,
                right: vec![
                    DialogAction::new_focused("cancel", "LABEL.CANCEL", DialogResult::Cancel, None, None),
                    DialogAction::new("delete", "TEMPLATES.DELETE", DialogResult::Ok, None, Some("tp__tpl-confirm__danger".to_string())),
                ],
            };
            let (services, overview, message, dialog, load_counts) =
                (services.clone(), overview.clone(), message.clone(), dialog.clone(), load_counts.clone());
            spawn_local(async move {
                if dialog.content(content, Some(actions), true).await != DialogResult::Ok {
                    return;
                }
                services.event.set_config_change_message_blocked(true);
                let result = services.playlist.wizard_delete(WizardDeleteDto { revision: current.revision.clone(), name }).await;
                services.event.set_config_change_message_blocked(false);
                match result {
                    Ok(data) => {
                        overview.set(Some(Rc::new(data)));
                        message.set(None);
                        load_counts.emit(());
                        let _ = services.config.get_server_config().await;
                    }
                    Err(err) => message.set(Some((false, err.to_string()))),
                }
            });
        })
    };

    if let (Some((number, request)), Some(data)) = ((*open).clone(), (*overview).clone()) {
        return html! { <FilterWizard key={number} overview={data} {request} {on_close} /> };
    }

    let row = |x: &TemplateDto| {
        let count = counts.iter().find(|c| c.name == x.name);
        // the wizard writes source.yml and template.yml; lists of patterns are not filters
        let locked = x.multi || !(x.location == "inline" || x.location.ends_with("template.yml"));
        let edit = { let (start, name) = (start_here.clone(), x.name.clone()); Callback::from(move |_| start.emit(FilterRequest { name: Some(name.clone()), ..Default::default() })) };
        let on_delete = { let (delete, name) = (delete.clone(), x.name.clone()); Callback::from(move |_| delete.emit(name.clone())) };
        let used = !x.used_by.is_empty();
        let passes = match count {
            _ if x.multi => html! { <span class="dim">{ t("MULTI") }</span> },
            None => html! { <span class="dim">{ "…" }</span> },
            Some(WizardCountDto { error: Some(err), .. }) => html! { <span class="bad">{ err }</span> },
            Some(c) => {
                let parts: Vec<String> = [("LIVE", c.live), ("VOD", c.vod), ("SERIES", c.series)]
                    .into_iter()
                    .filter(|(_, n)| *n > 0)
                    .map(|(kind, n)| format!("{} {}", t(kind), super::filter_wizard::number(n)))
                    .collect();
                html! { { if parts.is_empty() { t("NOTHING") } else { parts.join(" · ") } } }
            }
        };
        html! {
            <tr key={x.name.clone()}>
                <td><button type="button" class="link" disabled={x.multi} onclick={edit.clone()}>{ x.name.clone() }</button></td>
                <td>{ passes }if !x.multi && matches_everything(&x.value) { { " " }<span class="tag warn">{ t("MATCHES_ALL") }</span> }</td>
                <td>{ if count.is_some_and(|c| c.layout) { html! { { t("OWN_ORDER") } } } else { html! { <span class="dim">{ t("PROVIDER_ORDER") }</span> } } }</td>
                <td>{ for x.used_by.iter().map(|n| html! { <span class="tag">{ n.clone() }</span> }) }if !used { <span class="dim">{ t("UNUSED") }</span> }</td>
                <td class="actions">
                    if locked { <span class="tag" title={t("READONLY_HINT")}>{ format!("🔒 {}", x.location) }</span> }
                    else {
                        <button type="button" onclick={edit}>{ t("EDIT") }</button>
                        <button type="button" onclick={on_delete}>{ t("DELETE") }</button>
                    }
                </td>
            </tr>
        }
    };
    html! {
        <div class="tp__wiz page">
            <div class="bar">
                <h1>{ t("TITLE") }</h1><span class="grow"></span>
                <button type="button" onclick={paste}>{ t("PASTE") }</button>
                <button type="button" class="primary" onclick={{ let start = start_here.clone(); Callback::from(move |_| start.emit(FilterRequest::default())) }}>{ t("NEW") }</button>
            </div>
            <p class="dim">{ t("HINT") }</p>
            if let Some((ok, text)) = (*message).as_ref() { <div class={classes!("note", (!*ok).then_some("alarm"))} role="status">{ text.clone() }</div> }
            <div class="card tablewrap">
                <table>
                    <thead><tr>
                        <th>{ t("NAME") }</th><th>{ t("PASSES") }</th><th>{ t("ORDER") }</th><th>{ t("USED_BY") }</th><th></th>
                    </tr></thead>
                    <tbody>{ for overview.iter().flat_map(|o| &o.templates).map(row) }</tbody>
                </table>
                if overview.is_none() { <p class="empty">{ t("LOADING") }</p> }
                else if overview.as_ref().is_some_and(|o| o.templates.is_empty()) { <p class="empty">{ t("EMPTY") }</p> }
            </div>
        </div>
    }
}
