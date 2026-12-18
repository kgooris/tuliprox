//! The "Order" view of the filter screen: the order of the groups and, per group, of its channels.
//! The result is written as target `sort` rules (see `shared::foundation::OrderModel`).

use crate::i18n::use_translation;
use shared::{
    foundation::OrderModel,
    model::{ConfigSortDto, FilterMatchChannelDto, FilterMatchGroupDto},
};
use yew::prelude::*;

#[derive(Properties, Clone, PartialEq)]
pub struct OrderViewProps {
    /// what the filter lets through, in the order the provider has it
    pub groups: Vec<FilterMatchGroupDto>,
    /// the sort block of the target when the screen opened
    pub sort: Option<ConfigSortDto>,
    pub on_sort: Callback<Option<ConfigSortDto>>,
}

fn move_item<T>(items: &mut Vec<T>, from: usize, to: usize) {
    if from < items.len() && to < items.len() && from != to {
        let item = items.remove(from);
        items.insert(to, item);
    }
}

fn group_order(matches: &[FilterMatchGroupDto], wanted: &[String]) -> Vec<String> {
    let mut out: Vec<String> = wanted.iter().filter(|w| matches.iter().any(|g| &g.group == *w)).cloned().collect();
    out.dedup();
    let rest: Vec<String> = matches.iter().filter(|g| !out.contains(&g.group)).map(|g| g.group.clone()).collect();
    out.extend(rest);
    out
}

fn channel_order(channels: &[FilterMatchChannelDto], wanted: &[u32]) -> Vec<FilterMatchChannelDto> {
    let mut out: Vec<FilterMatchChannelDto> = wanted.iter().filter_map(|id| channels.iter().find(|c| c.id == *id).cloned()).collect();
    let rest: Vec<FilterMatchChannelDto> = channels.iter().filter(|c| !out.iter().any(|o| o.id == c.id)).cloned().collect();
    out.extend(rest);
    out
}

#[component]
pub fn OrderView(props: &OrderViewProps) -> Html {
    let translate = use_translation();
    let model = use_state(|| OrderModel::from_sort(props.sort.as_ref()));
    let open = use_state(|| None::<String>);
    let dragging = use_state(|| None::<usize>);

    let groups = group_order(&props.groups, &model.groups);

    let commit = {
        let (model, on_sort, sort) = (model.clone(), props.on_sort.clone(), props.sort.clone());
        Callback::from(move |next: OrderModel| {
            on_sort.emit(next.to_sort(sort.as_ref()));
            model.set(next);
        })
    };

    let move_group = {
        let (commit, model, matches) = (commit.clone(), model.clone(), props.groups.clone());
        Callback::from(move |(from, to): (usize, usize)| {
            let mut order = group_order(&matches, &model.groups);
            move_item(&mut order, from, to);
            commit.emit(OrderModel { groups: order, channels: model.channels.clone() });
        })
    };
    let move_channel = {
        let (commit, model, matches) = (commit.clone(), model.clone(), props.groups.clone());
        Callback::from(move |(group, from, to): (String, usize, usize)| {
            let Some(found) = matches.iter().find(|g| g.group == group) else { return };
            let current = model.channels.iter().find(|(g, _)| *g == group).map(|(_, ids)| ids.clone()).unwrap_or_default();
            let mut order = channel_order(&found.channels, &current);
            move_item(&mut order, from, to);
            let mut channels: Vec<(String, Vec<u32>)> = model.channels.iter().filter(|(g, _)| *g != group).cloned().collect();
            channels.push((group, order.iter().map(|c| c.id).collect()));
            commit.emit(OrderModel { groups: model.groups.clone(), channels });
        })
    };
    let reset = { let commit = commit.clone(); Callback::from(move |_| commit.emit(OrderModel::default())) };
    let alphabetical = {
        let (commit, model) = (commit.clone(), model.clone());
        let matches = props.groups.clone();
        Callback::from(move |_| {
            let mut order = group_order(&matches, &[]);
            order.sort_by_key(|g| g.to_lowercase());
            commit.emit(OrderModel { groups: order, channels: model.channels.clone() });
        })
    };

    let rows = groups.iter().enumerate().map(|(index, name)| {
        let found = props.groups.iter().find(|g| &g.group == name);
        let count = found.map_or(0, |g| g.channels.len());
        let is_open = (*open).as_deref() == Some(name.as_str());
        let toggle = { let (open, name) = (open.clone(), name.clone()); Callback::from(move |_| open.set(if (*open).as_deref() == Some(name.as_str()) { None } else { Some(name.clone()) })) };
        let up = { let m = move_group.clone(); Callback::from(move |_| if index > 0 { m.emit((index, index - 1)) }) };
        let down = { let m = move_group.clone(); Callback::from(move |_| m.emit((index, index + 1))) };
        let on_drag_start = { let dragging = dragging.clone(); Callback::from(move |_: DragEvent| dragging.set(Some(index))) };
        let on_drop = {
            let (dragging, m) = (dragging.clone(), move_group.clone());
            Callback::from(move |e: DragEvent| { e.prevent_default(); if let Some(from) = *dragging { m.emit((from, index)); } dragging.set(None); })
        };
        let allow = Callback::from(|e: DragEvent| e.prevent_default());
        let channels_html = if is_open {
            let current = model.channels.iter().find(|(g, _)| g == name).map(|(_, ids)| ids.clone()).unwrap_or_default();
            let ordered = channel_order(&found.map(|g| g.channels.clone()).unwrap_or_default(), &current);
            let last = ordered.len().saturating_sub(1);
            ordered.iter().enumerate().map(|(ci, channel)| {
                let (m1, m2, g1, g2) = (move_channel.clone(), move_channel.clone(), name.clone(), name.clone());
                html! {
                    <div class="tp__fb__chan" key={channel.id}>
                        <span class="tp__mapper__count">{ ci + 1 }</span>
                        <span class="tp__mapper__name">{ channel.name.clone() }</span>
                        <button class="tp__mapper__icon" disabled={ci == 0} title={translate.t("FILTER_BUILDER.UP")} onclick={Callback::from(move |_| m1.emit((g1.clone(), ci, ci - 1)))}>{ "↑" }</button>
                        <button class="tp__mapper__icon" disabled={ci == last} title={translate.t("FILTER_BUILDER.DOWN")} onclick={Callback::from(move |_| m2.emit((g2.clone(), ci, ci + 1)))}>{ "↓" }</button>
                    </div>
                }
            }).collect::<Html>()
        } else { html! {} };
        html! {
            <div key={name.clone()}>
                <div class="tp__mapper__row tp__fb__item" draggable="true" ondragstart={on_drag_start} ondragover={allow} ondrop={on_drop}>
                    <span class="tp__fb__handle" aria-hidden="true">{ "⠿" }</span>
                    <span class="tp__mapper__count">{ index + 1 }</span>
                    <button class="tp__mapper__icon" title={translate.t("FILTER_BUILDER.SHOW_CHANNELS")} onclick={toggle}>{ if is_open { "▾" } else { "▸" } }</button>
                    <span class="tp__mapper__name" title={name.clone()}>{ name.clone() }</span>
                    <span class="tp__mapper__count">{ format!("{count} {}", translate.t("FILTER_BUILDER.CHANNELS")) }</span>
                    <button class="tp__mapper__icon" disabled={index == 0} title={translate.t("FILTER_BUILDER.UP")} onclick={up}>{ "↑" }</button>
                    <button class="tp__mapper__icon" disabled={index + 1 == groups.len()} title={translate.t("FILTER_BUILDER.DOWN")} onclick={down}>{ "↓" }</button>
                </div>
                { channels_html }
            </div>
        }
    }).collect::<Html>();

    html! {
        <>
            <p class="tp__mapper__notice">{ translate.t("FILTER_BUILDER.ORDER_HINT") }</p>
            <div class="tp__fb__bar">
                <button onclick={alphabetical}>{ translate.t("FILTER_BUILDER.ORDER_ALPHA") }</button>
                <button onclick={reset} disabled={model.is_empty()}>{ translate.t("FILTER_BUILDER.ORDER_RESET") }</button>
            </div>
            if props.groups.is_empty() { <p class="tp__mapper__notice">{ translate.t("FILTER_BUILDER.ORDER_EMPTY") }</p> }
            { rows }
        </>
    }
}
