//! The filter of a target: a choice of filters by name. Changing one is done in the Templates screen.

use super::filter_wizard::FilterRequest;
use crate::{app::ConfigContext, i18n::use_translation};
use shared::foundation::filter_tree::{filter_names, filter_of_names};
use shared::model::{PatternTemplate, TemplateValue};
use web_sys::HtmlSelectElement;
use yew::prelude::*;

#[derive(Properties, Clone, PartialEq)]
pub struct FilterFieldProps {
    pub filter: String,
    pub target: String,
    pub on_change: Callback<String>,
    pub on_open: Callback<FilterRequest>,
}

#[component]
pub fn FilterField(props: &FilterFieldProps) -> Html {
    let translate = use_translation();
    let t = |key: &str| translate.t(&format!("FILTER_FIELD.{key}"));
    let config = use_context::<ConfigContext>().and_then(|c| c.config);
    let known: Vec<String> = {
        let lists = config.iter().flat_map(|c| {
            let own = c.sources.templates.iter().flatten();
            own.chain(c.templates.iter().flat_map(|d| &d.templates)).collect::<Vec<&PatternTemplate>>()
        });
        let mut names: Vec<String> =
            lists.filter(|x| matches!(x.value, TemplateValue::Single(_))).map(|x| x.name.clone()).collect();
        names.sort();
        names.dedup();
        names
    };
    let has_name = !props.target.trim().is_empty();
    let open = |name: Option<String>, inline: bool| {
        let (on_open, target) = (props.on_open.clone(), props.target.trim().to_string());
        Callback::from(move |e: MouseEvent| {
            e.prevent_default();
            on_open.emit(FilterRequest { name: name.clone(), target: Some(target.clone()), inline, text: None, from_sources: true });
        })
    };
    // a new target has no filter yet: that is an empty choice, not a filter written in the target
    let names = if props.filter.trim().is_empty() { Some(Vec::new()) } else { filter_names(&props.filter) };
    let set = {
        let on_change = props.on_change.clone();
        move |names: Vec<String>| on_change.emit(filter_of_names(&names))
    };
    let new_filter = html! {
        <button type="button" disabled={!has_name} title={if has_name { String::new() } else { t("NAME_FIRST") }} onclick={open(None, false)}>{ t("NEW") }</button>
    };
    let Some(names) = names else {
        return html! {
            <div class="tp__filter-field">
                <span class="chip"><b>{ t("INLINE") }</b><code title={props.filter.clone()}>{ props.filter.clone() }</code>
                    <button type="button" disabled={!has_name} onclick={open(None, true)}>{ t("EDIT") }</button></span>
                <span class="dim">{ t("INLINE_HINT") }</span>
            </div>
        };
    };
    let add = {
        let (names, set) = (names.clone(), set.clone());
        Callback::from(move |e: Event| {
            let select: HtmlSelectElement = e.target_unchecked_into();
            let name = select.value();
            select.set_value("");
            if !name.is_empty() {
                set([names.clone(), vec![name]].concat());
            }
        })
    };
    html! {
        <div class="tp__filter-field">
            { for names.iter().enumerate().map(|(i, name)| {
                let remove = { let (names, set) = (names.clone(), set.clone()); Callback::from(move |e: MouseEvent| {
                    e.prevent_default();
                    let mut rest = names.clone();
                    rest.remove(i);
                    set(rest);
                }) };
                let exists = known.contains(name);
                html! { <>
                    if i > 0 { <span class="dim">{ t("OR") }</span> }
                    <span class={classes!("chip", (!exists).then_some("bad"))}><b>{ name }</b>
                        if exists { <button type="button" disabled={!has_name} aria-label={format!("{} {name}", t("EDIT"))} onclick={open(Some(name.clone()), false)}>{ t("EDIT") }</button> }
                        else { <span>{ t("MISSING") }</span> }
                        if names.len() > 1 { <button type="button" class="ghost" aria-label={format!("{} {name}", t("REMOVE"))} onclick={remove}>{ "✕" }</button> }
                    </span>
                </> }
            }) }
            if names.is_empty() { <span class="dim">{ t("NONE") }</span> }
            <select aria-label={t("ADD")} onchange={add}>
                <option value="" selected=true>{ t("ADD") }</option>
                { for known.iter().filter(|n| !names.contains(n)).map(|n| html! { <option value={n.clone()}>{ n }</option> }) }
            </select>
            { new_filter }
        </div>
    }
}
