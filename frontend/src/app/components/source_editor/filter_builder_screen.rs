//! The filter field of a target and the full screen filter builder behind its pencil.

use super::filter_builder::FilterBuilder;
use crate::{
    app::{
        components::{AppIcon, FilterView},
        ConfigContext,
    },
    hooks::use_service_context,
    i18n::use_translation,
};
use shared::{foundation::get_filter, model::{ConfigSortDto, TemplateDto}};
use std::rc::Rc;
use yew::{platform::spawn_local, prelude::*};

#[derive(Properties, Clone, PartialEq)]
pub struct FilterBuilderScreenProps {
    pub filter: String,
    pub title: AttrValue,
    #[prop_or_default]
    pub target: Option<String>,
    #[prop_or_default]
    pub sort: Option<ConfigSortDto>,
    pub on_ok: Callback<(String, Option<ConfigSortDto>)>,
    pub on_close: Callback<()>,
}

/// Full screen: templates, provider channels and rules on the left, the filter on the right.
#[component]
pub fn FilterBuilderScreen(props: &FilterBuilderScreenProps) -> Html {
    let translate = use_translation();
    let services = use_service_context();
    let templates = use_state(|| None::<Rc<Vec<TemplateDto>>>);
    let error = use_state(|| None::<String>);
    let output = use_state(|| (props.filter.clone(), true));
    let sort_out = use_state(|| props.sort.clone());

    {
        let (services, templates, error) = (services.clone(), templates.clone(), error.clone());
        use_effect_with((), move |()| {
            spawn_local(async move {
                match services.playlist.get_templates().await {
                    Ok(list) => templates.set(Some(Rc::new(list.templates))),
                    Err(err) => error.set(Some(err.to_string())),
                }
            });
        });
    }

    let on_change = { let output = output.clone(); Callback::from(move |value: (String, bool)| output.set(value)) };
    let on_sort = { let sort_out = sort_out.clone(); Callback::from(move |value: Option<ConfigSortDto>| sort_out.set(value)) };
    let ok = {
        let (output, sort_out, on_ok, on_close) = (output.clone(), sort_out.clone(), props.on_ok.clone(), props.on_close.clone());
        Callback::from(move |_| {
            on_ok.emit((output.0.clone(), (*sort_out).clone()));
            on_close.emit(());
        })
    };
    let close = { let on_close = props.on_close.clone(); Callback::from(move |_| on_close.emit(())) };

    html! {
        <div class="tp__mapper tp__fb__screen" role="dialog" aria-modal="true" aria-label={props.title.clone()}>
            <div class="tp__mapper__header">
                <button onclick={close}>{ format!("← {}", translate.t("FILTER_BUILDER.CANCEL")) }</button>
                <h1>{ props.title.clone() }</h1>
                <span class="tp__mapper__spacer"></span>
                <button class="primary" disabled={!output.1 || output.0.trim().is_empty()} onclick={ok}>{ translate.t("LABEL.OK") }</button>
            </div>
            if let Some(message) = (*error).as_ref() { <div class="tp__mapper__notice" role="alert">{ message.clone() }</div> }
            if let Some(list) = (*templates).clone() {
                <FilterBuilder text={props.filter.clone()} templates={list} target={props.target.clone()} allow_order={props.target.is_some()} sort={props.sort.clone()} {on_sort} {on_change} />
            } else if error.is_none() {
                <div class="tp__mapper__notice">{ translate.t("FILTER_BUILDER.LOADING") }</div>
            }
        </div>
    }
}

#[derive(Properties, Clone, PartialEq)]
pub struct FilterBuilderFieldProps {
    #[prop_or_default]
    pub filter: String,
    #[prop_or_default]
    pub on_change: Callback<Option<String>>,
    /// the saved target, when it has a name
    #[prop_or_default]
    pub target: Option<String>,
    #[prop_or_default]
    pub sort: Option<ConfigSortDto>,
    #[prop_or_default]
    pub on_sort_change: Callback<Option<ConfigSortDto>>,
}

/// The filter field in the target form: shows the filter, the pencil opens the builder.
#[component]
pub fn FilterBuilderField(props: &FilterBuilderFieldProps) -> Html {
    let translate = use_translation();
    let config_ctx = use_context::<ConfigContext>().expect("Config context not found");
    let open = use_state(|| false);
    let templates = config_ctx.config.as_ref().and_then(|c| {
        c.templates.as_ref().map(|definition| definition.templates.clone()).or_else(|| c.sources.templates.clone())
    });
    let parsed = if props.filter.trim().is_empty() { None } else { get_filter(&props.filter, templates.as_deref()).ok() };

    let handle_click = { let open = open.clone(); Callback::from(move |e: MouseEvent| { e.prevent_default(); e.stop_propagation(); open.set(true); }) };
    let on_ok = {
        let (on_change, on_sort_change) = (props.on_change.clone(), props.on_sort_change.clone());
        Callback::from(move |(text, sort): (String, Option<ConfigSortDto>)| { on_change.emit(Some(text)); on_sort_change.emit(sort); })
    };
    let on_close = { let open = open.clone(); Callback::from(move |()| open.set(false)) };

    html! {
        <>
            <div class="tp__filter-input tp__input" onclick={handle_click} tabindex="0">
                <div class="tp__input-wrapper">
                    <span class="tp__filter-input__preview">
                        { if let Some(preview) = parsed { html! { <FilterView inline={true} filter={preview} /> } } else { html! {} } }
                    </span>
                    <AppIcon name="Edit" />
                </div>
            </div>
            if *open {
                <FilterBuilderScreen filter={props.filter.clone()} title={translate.t("FILTER_BUILDER.TITLE")} target={props.target.clone()} sort={props.sort.clone()} {on_ok} {on_close} />
            }
        </>
    }
}
