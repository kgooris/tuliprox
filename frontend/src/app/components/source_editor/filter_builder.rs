//! Filter builder: choose templates and rules (also individual provider channels) for a filter.
//! The filter text stays the single source of truth; what the builder cannot show stays locked.

use super::{mapper_model::Catalog, order_view::OrderView};
use crate::{app::ConfigContext, hooks::use_service_context, i18n::use_translation};
use shared::{
    foundation::{
        apply_templates_to_pattern_single, get_filter, prepare_templates, rule_text, FilterModel, FilterRule, RuleOp,
        FIELDS,
    },
    model::{
        ConfigSortDto, FilterCheckDto, FilterMatchGroupDto, InputType, PatternTemplate, TemplateDto, TemplateValue,
    },
};
use std::{collections::HashMap, rc::Rc};
use web_sys::{DragEvent, HtmlInputElement, HtmlSelectElement, HtmlTextAreaElement};
use yew::{platform::spawn_local, prelude::*};

const OPS: [(RuleOp, &str); 5] = [
    (RuleOp::Contains, "FILTER_BUILDER.OP_CONTAINS"),
    (RuleOp::Starts, "FILTER_BUILDER.OP_STARTS"),
    (RuleOp::Ends, "FILTER_BUILDER.OP_ENDS"),
    (RuleOp::Equals, "FILTER_BUILDER.OP_EQUALS"),
    (RuleOp::Regex, "FILTER_BUILDER.OP_REGEX"),
];

fn op_key(op: RuleOp) -> &'static str {
    match op {
        RuleOp::Contains => "contains",
        RuleOp::Starts => "starts",
        RuleOp::Ends => "ends",
        RuleOp::Equals => "equals",
        RuleOp::Regex => "regex",
    }
}

fn op_of(key: &str) -> RuleOp {
    match key {
        "starts" => RuleOp::Starts,
        "ends" => RuleOp::Ends,
        "equals" => RuleOp::Equals,
        "regex" => RuleOp::Regex,
        _ => RuleOp::Contains,
    }
}

/// What is being dragged.
#[derive(Clone, PartialEq)]
enum Drag {
    Template(String),
    Group { input: usize, name: String },
    Move { block: usize, index: usize },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Templates,
    Provider,
    Rule,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Filter,
    Order,
    Config,
}

#[derive(Clone, PartialEq)]
struct NewRule {
    field: String,
    op: RuleOp,
    value: String,
    not: bool,
}

impl Default for NewRule {
    fn default() -> Self { Self { field: "Group".to_string(), op: RuleOp::Contains, value: String::new(), not: false } }
}

// counts of filter texts on the stored channels, filled in by the server
#[derive(Clone, Default, PartialEq)]
struct Counts {
    map: HashMap<String, FilterCheckDto>,
    stored: u32,
}

enum CountsAction {
    Merge(Vec<(String, FilterCheckDto)>, u32),
}

impl Reducible for Counts {
    type Action = CountsAction;
    fn reduce(self: Rc<Self>, action: Self::Action) -> Rc<Self> {
        let CountsAction::Merge(list, stored) = action;
        let mut next = (*self).clone();
        next.map.extend(list);
        next.stored = stored;
        Rc::new(next)
    }
}

#[derive(Clone, PartialEq)]
struct Overlay {
    title: String,
    groups: Vec<FilterMatchGroupDto>,
}

fn prepared(templates: &[TemplateDto]) -> Vec<PatternTemplate> {
    let mut list: Vec<PatternTemplate> = templates
        .iter()
        .map(|t| PatternTemplate {
            name: t.name.clone(),
            value: TemplateValue::Single(t.value.clone()),
            placeholder: String::new(),
        })
        .collect();
    prepare_templates(&mut list).unwrap_or_default()
}

fn edit_rule(edit: &Callback<Rc<dyn Fn(&mut FilterModel)>>, block: usize, index: usize, change: impl Fn(&mut FilterRule) + 'static) {
    edit.emit(Rc::new(move |m: &mut FilterModel| {
        if let Some(rule) = m.blocks.get_mut(block).and_then(|b| b.get_mut(index)) {
            change(rule);
        }
    }));
}

fn block_text(block: &[FilterRule], templates: &[PatternTemplate]) -> String {
    FilterModel { blocks: vec![block.to_vec()], whole: false }.to_text(templates)
}

fn badge(count: Option<&FilterCheckDto>, stored: u32) -> (String, &'static str) {
    match count {
        Some(c) if c.valid && stored > 0 => (format!("{} gr · {} kan", c.groups, c.channels), if c.channels == 0 { " zero" } else { "" }),
        Some(c) if !c.valid => ("✗".to_string(), " zero"),
        _ => ("—".to_string(), " na"),
    }
}

#[derive(Properties, PartialEq, Clone)]
pub struct FilterBuilderProps {
    /// the filter text to start from
    pub text: String,
    /// templates of this builder; `None` while loading
    pub templates: Rc<Vec<TemplateDto>>,
    /// a template which is being edited can't contain itself
    #[prop_or_default]
    pub self_name: Option<String>,
    #[prop_or(true)]
    pub allow_templates: bool,
    /// (filter text, is valid and not empty)
    pub on_change: Callback<(String, bool)>,
    #[prop_or_default]
    pub result_label: Option<String>,
    /// the saved target this filter is for: counts use its inputs
    #[prop_or_default]
    pub target: Option<String>,
    /// show the Order view; needs a saved target (it uses what the provider has)
    #[prop_or_default]
    pub allow_order: bool,
    /// the sort block of the target when the screen opened
    #[prop_or_default]
    pub sort: Option<ConfigSortDto>,
    #[prop_or_default]
    pub on_sort: Callback<Option<ConfigSortDto>>,
}

#[component]
pub fn FilterBuilder(props: &FilterBuilderProps) -> Html {
    let translate = use_translation();
    let services = use_service_context();
    let config_ctx = use_context::<ConfigContext>().expect("Config context not found");

    let templates = prepared(&props.templates);
    let initial = FilterModel::parse(&props.text);
    let model = use_state(|| initial.clone());
    let raw = use_state(|| false);
    let raw_text = use_state(|| props.text.clone());
    let tab = use_state(|| if props.allow_templates { Tab::Templates } else { Tab::Provider });
    let view = use_state(|| View::Filter);
    let target_block = use_state(|| None::<usize>);
    let query = use_state(String::new);
    let open_groups = use_state(Vec::<(usize, String)>::new);
    let selection = use_state(Vec::<(usize, u32)>::new);
    let new_rule = use_state(NewRule::default);
    let open_lists = use_state(Vec::<(usize, usize)>::new);
    let catalog = use_state(|| Rc::new(Catalog::default()));
    let counts = use_reducer(Counts::default);
    let overlay = use_state(|| None::<Overlay>);
    let overlay_query = use_state(String::new);
    let result_groups = use_state(|| None::<Vec<FilterMatchGroupDto>>);
    let drag = use_mut_ref(|| None::<Drag>);
    let original_text = use_state(|| props.text.clone());

    // provider channels of the (Xtream) inputs, from the stored data
    {
        let services = services.clone();
        let catalog = catalog.clone();
        let inputs: Vec<(u16, String)> = config_ctx
            .config
            .as_ref()
            .map(|c| {
                c.sources
                    .inputs
                    .iter()
                    .filter(|i| matches!(i.input_type, InputType::Xtream))
                    .map(|i| (i.id, i.name.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        use_effect_with(inputs.clone(), move |inputs| {
            let inputs = inputs.clone();
            spawn_local(async move {
                let mut loaded = vec![];
                for (id, name) in inputs {
                    if let Ok(items) = services.playlist.get_input_live_channels(id).await {
                        loaded.push((name, items));
                    }
                }
                catalog.set(Rc::new(Catalog::new(loaded)));
            });
            || ()
        });
    }

    let text = if *raw { (*raw_text).clone() } else { model.to_text(&templates) };
    let current_model = if *raw { FilterModel::parse(&raw_text) } else { (*model).clone() };
    let own_check = counts.map.get(&text);
    let valid = !text.trim().is_empty() && get_filter(&text, Some(&templates)).is_ok();

    {
        let on_change = props.on_change.clone();
        use_effect_with((text.clone(), valid), move |(text, valid)| {
            on_change.emit((text.clone(), *valid));
            || ()
        });
    }

    // every text the screen shows a count for
    let mut needed: Vec<String> = vec![text.clone(), (*original_text).clone()];
    needed.extend(props.templates.iter().map(|t| format!("!{}!", t.name)));
    for block in &current_model.blocks {
        for rule in block {
            needed.push(rule_text(rule));
        }
        if block.len() > 1 {
            needed.push(block_text(block, &templates));
        }
    }
    if *tab == Tab::Rule && !new_rule.value.is_empty() {
        needed.push(rule_text(&FilterRule::Field {
            not: new_rule.not,
            field: new_rule.field.clone(),
            op: new_rule.op,
            value: new_rule.value.clone(),
        }));
    }
    needed.retain(|t| !t.trim().is_empty());
    needed.sort();
    needed.dedup();
    {
        let services = services.clone();
        let counts = counts.clone();
        let target = props.target.clone();
        use_effect_with((needed.clone(), props.templates.len()), move |(needed, _)| {
            let missing: Vec<String> = needed.iter().filter(|t| !counts.map.contains_key(*t)).cloned().collect();
            if !missing.is_empty() {
                spawn_local(async move {
                    if let Ok(result) = services.playlist.check_filters(target.clone(), missing.clone()).await {
                        counts.dispatch(CountsAction::Merge(missing.into_iter().zip(result.results).collect(), result.stored_channels));
                    }
                });
            }
            || ()
        });
    }
    let stored = counts.stored;

    // result of the whole filter, for the config view
    {
        let services = services.clone();
        let result_groups = result_groups.clone();
        let target = props.target.clone();
        use_effect_with((*view, text.clone()), move |(view, text)| {
            if *view != View::Filter && !text.trim().is_empty() {
                let text = text.clone();
                spawn_local(async move {
                    result_groups.set(services.playlist.filter_matches(target, text).await.ok());
                });
            }
            || ()
        });
    }

    // ---------- editing ----------
    let edit = {
        let model = model.clone();
        Callback::from(move |change: Rc<dyn Fn(&mut FilterModel)>| {
            let mut next = (*model).clone();
            change(&mut next);
            next.blocks.retain(|b| !b.is_empty());
            model.set(next);
        })
    };
    let add_rule = {
        let (edit, target_block) = (edit.clone(), target_block.clone());
        Callback::from(move |rule: FilterRule| {
            let target = *target_block;
            edit.emit(Rc::new(move |m: &mut FilterModel| {
                if let FilterRule::Template(name) = &rule {
                    if m.blocks.iter().flatten().any(|r| matches!(r, FilterRule::Template(n) if n == name)) {
                        return;
                    }
                }
                match target {
                    Some(block) if block < m.blocks.len() => m.blocks[block].push(rule.clone()),
                    _ => m.blocks.push(vec![rule.clone()]),
                }
            }));
        })
    };
    let drop_to = {
        let (edit, drag) = (edit.clone(), drag.clone());
        let catalog = catalog.clone();
        Callback::from(move |(e, target): (DragEvent, Option<usize>)| {
            e.prevent_default();
            e.stop_propagation();
            let Some(item) = drag.borrow_mut().take() else { return };
            let catalog = catalog.clone();
            edit.emit(Rc::new(move |m: &mut FilterModel| {
                let rule = match &item {
                    Drag::Template(name) => {
                        if m.blocks.iter().flatten().any(|r| matches!(r, FilterRule::Template(n) if n == name)) {
                            return;
                        }
                        FilterRule::Template(name.clone())
                    }
                    Drag::Group { name, .. } => {
                        FilterRule::Field { not: false, field: "Group".into(), op: RuleOp::Equals, value: name.clone() }
                    }
                    Drag::Move { block, index } => {
                        if Some(*block) == target || *block >= m.blocks.len() || *index >= m.blocks[*block].len() {
                            return;
                        }
                        let rule = m.blocks[*block].remove(*index);
                        match target {
                            Some(t) => {
                                // a removed empty block shifts the target
                                let adjusted = if m.blocks[*block].is_empty() && t > *block { t - 1 } else { t };
                                if m.blocks[*block].is_empty() {
                                    m.blocks.remove(*block);
                                }
                                if adjusted < m.blocks.len() {
                                    m.blocks[adjusted].push(rule);
                                } else {
                                    m.blocks.push(vec![rule]);
                                }
                            }
                            None => {
                                if m.blocks[*block].is_empty() {
                                    m.blocks.remove(*block);
                                }
                                m.blocks.push(vec![rule]);
                            }
                        }
                        return;
                    }
                };
                match target {
                    Some(t) if t < m.blocks.len() => m.blocks[t].push(rule),
                    _ => m.blocks.push(vec![rule]),
                }
            }));
            let _ = &catalog;
        })
    };
    let allow_drop = Callback::from(|e: DragEvent| e.prevent_default());
    let start_drag = |what: Drag| {
        let drag = drag.clone();
        Callback::from(move |e: DragEvent| {
            *drag.borrow_mut() = Some(what.clone());
            if let Some(transfer) = e.data_transfer() {
                let _ = transfer.set_data("text/plain", "x");
            }
        })
    };

    let show_matches = {
        let (services, overlay, overlay_query) = (services.clone(), overlay.clone(), overlay_query.clone());
        let target = props.target.clone();
        Callback::from(move |(title, filter): (String, String)| {
            let target = target.clone();
            let (services, overlay, overlay_query) = (services.clone(), overlay.clone(), overlay_query.clone());
            spawn_local(async move {
                if let Ok(groups) = services.playlist.filter_matches(target, filter).await {
                    overlay_query.set(String::new());
                    overlay.set(Some(Overlay { title, groups }));
                }
            });
        })
    };

    // ---------- left: templates / provider / new rule ----------
    let cat = (*catalog).clone();
    let tab_button = |t: Tab, key: &str| {
        let tab = tab.clone();
        html! { <button class={classes!((*tab == t).then_some("on"))} onclick={Callback::from(move |_| tab.set(t))}>{ translate.t(key) }</button> }
    };
    let used_templates: Vec<String> = current_model
        .blocks
        .iter()
        .flatten()
        .filter_map(|r| if let FilterRule::Template(n) = r { Some(n.clone()) } else { None })
        .collect();

    let left = match *tab {
        Tab::Templates => {
            let rows: Html = props
                .templates
                .iter()
                .filter(|t| Some(&t.name) != props.self_name.as_ref())
                .map(|t| {
                    let used = used_templates.contains(&t.name);
                    let count = counts.map.get(&format!("!{}!", t.name));
                    let (label, kind) = badge(count, stored);
                    let all = count.is_some_and(|c| stored > 0 && c.channels * 100 >= stored * 95);
                    let others: Vec<String> = t.used_by.iter().filter(|n| Some(*n) != props.self_name.as_ref()).cloned().collect();
                    let name = t.name.clone();
                    let add = { let (add_rule, name) = (add_rule.clone(), name.clone()); Callback::from(move |_| add_rule.emit(FilterRule::Template(name.clone()))) };
                    let key_add = { let (add_rule, name) = (add_rule.clone(), name.clone()); Callback::from(move |e: KeyboardEvent| if e.key() == "Enter" { add_rule.emit(FilterRule::Template(name.clone())) }) };
                    html! {
                        <div class={classes!("tp__mapper__row", "tp__fb__item", used.then_some("tp__fb__used"))} key={name.clone()} tabindex="0"
                             draggable={(!used).to_string()} ondragstart={start_drag(Drag::Template(name.clone()))} onkeydown={key_add}>
                            <span class="tp__mapper__name" title={t.value.clone()}>{ t.name.clone() }<small class="tp__fb__value">{ t.value.split_whitespace().collect::<Vec<_>>().join(" ") }</small></span>
                            if t.location != "inline" { <span class="tp__mapper__count">{ t.location.clone() }</span> }
                            if !others.is_empty() { <span class="tp__mapper__badge" title={others.join(", ")}>{ format!("{} {}", translate.t("FILTER_BUILDER.SHARED"), others.len()) }</span> }
                            if all { <span class="tp__mapper__badge tp__fb__bad">{ translate.t("FILTER_BUILDER.ALL") }</span> }
                            <span class={classes!("tp__fb__cnt", kind)}>{ label }</span>
                            if used { <span class="tp__mapper__count">{"✓"}</span> } else {
                                <button class="tp__mapper__icon" title={translate.t("FILTER_BUILDER.ADD")} aria-label={translate.t("FILTER_BUILDER.ADD")} onclick={add}>{"→"}</button>
                            }
                        </div>
                    }
                })
                .collect();
            html! { <><p class="tp__mapper__notice">{ translate.t("FILTER_BUILDER.TEMPLATES_HINT") }</p>{ rows }</> }
        }
        Tab::Provider => {
            let q = query.trim().to_lowercase();
            let on_query = { let query = query.clone(); Callback::from(move |e: InputEvent| query.set(e.target_unchecked_into::<HtmlInputElement>().value())) };
            let selected_count = selection.len();
            let add_pick = |not: bool| {
                let (selection, add_rule, cat) = (selection.clone(), add_rule.clone(), cat.clone());
                Callback::from(move |_: MouseEvent| {
                    // one rule per input
                    let mut inputs: Vec<usize> = selection.iter().map(|(i, _)| *i).collect();
                    inputs.sort_unstable();
                    inputs.dedup();
                    for input in inputs {
                        let ids: Vec<u32> = selection.iter().filter(|(i, _)| *i == input).map(|(_, id)| *id).collect();
                        add_rule.emit(FilterRule::Pick { not, input: cat.inputs.get(input).cloned().unwrap_or_default(), ids });
                    }
                    selection.set(vec![]);
                })
            };
            let clear = { let selection = selection.clone(); Callback::from(move |_| selection.set(vec![])) };
            let groups: Vec<usize> = cat.groups.iter().enumerate().filter(|(_, g)| q.is_empty() || g.name.to_lowercase().contains(&q)).map(|(i, _)| i).take(40).collect();
            let channel_row = |input: usize, id: u32, name: &str, group: Option<&str>| {
                let checked = selection.contains(&(input, id));
                let selection = selection.clone();
                let onchange = Callback::from(move |_: Event| {
                    let mut next = (*selection).clone();
                    if let Some(pos) = next.iter().position(|k| *k == (input, id)) { next.remove(pos); } else { next.push((input, id)); }
                    selection.set(next);
                });
                html! {
                    <label class="tp__fb__chan" key={format!("{input}-{id}")}>
                        <input type="checkbox" {checked} {onchange} />
                        <span>{ name.to_string() }</span>
                        if let Some(group) = group { <span class="tp__mapper__count">{ group.to_string() }</span> }
                    </label>
                }
            };
            let group_rows: Html = groups
                .iter()
                .map(|gi| {
                    let g = &cat.groups[*gi];
                    let key = (g.input, g.name.to_string());
                    let open = open_groups.contains(&key);
                    let toggle = { let (open_groups, key) = (open_groups.clone(), key.clone()); Callback::from(move |_| { let mut next = (*open_groups).clone(); if let Some(p) = next.iter().position(|k| *k == key) { next.remove(p); } else { next.push(key.clone()); } open_groups.set(next); }) };
                    let add_group = { let (add_rule, name) = (add_rule.clone(), g.name.to_string()); Callback::from(move |_| add_rule.emit(FilterRule::Field { not: false, field: "Group".into(), op: RuleOp::Equals, value: name.clone() })) };
                    let channels: Html = if open { g.channels.iter().take(150).map(|c| channel_row(g.input, c.id, &c.name, None)).collect() } else { html! {} };
                    html! {
                        <div key={format!("{}-{}", g.input, g.name)}>
                            <div class="tp__mapper__row tp__fb__item" draggable="true" ondragstart={start_drag(Drag::Group { input: g.input, name: g.name.to_string() })}>
                                <button class="tp__mapper__icon" title={translate.t("FILTER_BUILDER.SHOW_CHANNELS")} onclick={toggle}>{ if open { "▾" } else { "▸" } }</button>
                                <span class="tp__mapper__name" title={g.name.to_string()}>{ g.name.to_string() }</span>
                                <span class="tp__mapper__count">{ format!("{} kan", g.channels.len()) }</span>
                                <button class="tp__mapper__icon" title={translate.t("FILTER_BUILDER.WHOLE_GROUP")} onclick={add_group}>{"→"}</button>
                            </div>
                            { channels }
                        </div>
                    }
                })
                .collect();
            let hits: Html = if q.is_empty() {
                html! {}
            } else {
                cat.groups.iter().flat_map(|g| g.channels.iter().filter(|c| c.name.to_lowercase().contains(&q)).take(3).map(move |c| (g, c))).take(25)
                    .map(|(g, c)| channel_row(g.input, c.id, &c.name, Some(&g.name))).collect()
            };
            let search_rule = |field: &'static str, key: &'static str| {
                let (add_rule, value) = (add_rule.clone(), query.trim().to_string());
                html! { <button onclick={Callback::from(move |_| add_rule.emit(FilterRule::Field { not: false, field: field.to_string(), op: RuleOp::Contains, value: value.clone() }))}>{ translate.t(key) }</button> }
            };
            html! {
                <>
                    <div class="tp__fb__bar">
                        <span class="tp__mapper__name">{ if selected_count > 0 { format!("{selected_count} {}", translate.t("FILTER_BUILDER.CHANNELS_SELECTED")) } else { translate.t("FILTER_BUILDER.PICK_HINT") } }</span>
                        <button disabled={selected_count == 0} onclick={add_pick(false)}>{ translate.t("FILTER_BUILDER.ADD_PICK") }</button>
                        <button disabled={selected_count == 0} onclick={add_pick(true)} title={translate.t("FILTER_BUILDER.EXCLUDE_HINT")}>{ translate.t("FILTER_BUILDER.EXCLUDE") }</button>
                        <button class="tp__mapper__icon" disabled={selected_count == 0} onclick={clear}>{"✕"}</button>
                    </div>
                    <input type="search" class="tp__fb__search" value={(*query).clone()} oninput={on_query} placeholder={translate.t("FILTER_BUILDER.SEARCH")} />
                    if cat.groups.is_empty() { <p class="tp__mapper__notice">{ translate.t("FILTER_BUILDER.NO_CHANNELS") }</p> }
                    if !q.is_empty() {
                        <div class="tp__mapper__row">
                            <span class="tp__mapper__name">{ format!("{} \"{}\"", translate.t("FILTER_BUILDER.SEARCH_AS_RULE"), query.trim()) }</span>
                            { search_rule("Group", "FILTER_BUILDER.GROUPS_CONTAIN") }{ search_rule("Name", "FILTER_BUILDER.CHANNELS_CONTAIN") }
                        </div>
                    }
                    { group_rows }
                    { hits }
                </>
            }
        }
        Tab::Rule => {
            let n = (*new_rule).clone();
            let rule = FilterRule::Field { not: n.not, field: n.field.clone(), op: n.op, value: n.value.clone() };
            let rule_str = rule_text(&rule);
            let error = if n.value.is_empty() { None } else { get_filter(&rule_str, None).err().map(|e| e.to_string()) };
            let regex = n.op.to_regex(&n.value);
            let count = counts.map.get(&rule_str);
            let (label, kind) = badge(count, stored);
            let set = |f: Rc<dyn Fn(&mut NewRule)>| { let new_rule = new_rule.clone(); move |_: ()| { let mut next = (*new_rule).clone(); f(&mut next); new_rule.set(next); } };
            let on_field = { let s = set(Rc::new(|_| {})); let new_rule = new_rule.clone(); let _ = s; Callback::from(move |e: Event| { let mut next = (*new_rule).clone(); next.field = e.target_unchecked_into::<HtmlSelectElement>().value(); new_rule.set(next); }) };
            let on_op = { let new_rule = new_rule.clone(); Callback::from(move |e: Event| { let mut next = (*new_rule).clone(); next.op = op_of(&e.target_unchecked_into::<HtmlSelectElement>().value()); new_rule.set(next); }) };
            let on_value = { let new_rule = new_rule.clone(); Callback::from(move |e: InputEvent| { let mut next = (*new_rule).clone(); next.value = e.target_unchecked_into::<HtmlInputElement>().value(); new_rule.set(next); }) };
            let on_not = { let new_rule = new_rule.clone(); Callback::from(move |e: Event| { let mut next = (*new_rule).clone(); next.not = e.target_unchecked_into::<HtmlInputElement>().checked(); new_rule.set(next); }) };
            let add = { let (add_rule, new_rule, rule) = (add_rule.clone(), new_rule.clone(), rule.clone()); Callback::from(move |_| { add_rule.emit(rule.clone()); let mut next = (*new_rule).clone(); next.value.clear(); new_rule.set(next); }) };
            let preview = { let (show_matches, rule_str) = (show_matches.clone(), rule_str.clone()); Callback::from(move |_| show_matches.emit((rule_str.clone(), rule_str.clone()))) };
            html! {
                <div class="tp__fb__form">
                    <span>{ translate.t("FILTER_BUILDER.FIELD") }</span>
                    <select onchange={on_field}>{ for FIELDS.iter().map(|f| html! { <option value={*f} selected={*f == n.field}>{ *f }</option> }) }</select>
                    <span>{ translate.t("FILTER_BUILDER.OPERATION") }</span>
                    <select onchange={on_op}>{ for OPS.iter().map(|(op, key)| html! { <option value={op_key(*op)} selected={*op == n.op}>{ translate.t(key) }</option> }) }</select>
                    <span>{ translate.t("FILTER_BUILDER.VALUE") }</span>
                    <input type="text" value={n.value.clone()} oninput={on_value} />
                    <span></span>
                    <label><input type="checkbox" checked={n.not} onchange={on_not} />{ format!(" {}", translate.t("FILTER_BUILDER.NOT_HINT")) }</label>
                    <small class="tp__fb__rx">{ format!("regex: {regex}") }</small>
                    if let Some(error) = error { <small class="tp__fb__err">{ error }</small> } else if !n.value.is_empty() { <small class="tp__fb__ok">{ format!("✓ {}", translate.t("FILTER_BUILDER.VALID")) }</small> }
                    if !n.value.is_empty() {
                        <small>{ format!("{} ", translate.t("FILTER_BUILDER.WOULD_MATCH")) }<button class={classes!("tp__fb__cnt", kind)} onclick={preview}>{ label }</button></small>
                    }
                    <button class="primary" disabled={n.value.is_empty() || get_filter(&rule_str, None).is_err()} onclick={add}>{ translate.t("FILTER_BUILDER.ADD_TO_FILTER") }</button>
                </div>
            }
        }
    };

    // ---------- right: blocks ----------
    let rule_row = |bi: usize, ri: usize, rule: &FilterRule| -> Html {
        let remove = { let edit = edit.clone(); Callback::from(move |_| edit.emit(Rc::new(move |m: &mut FilterModel| { if bi < m.blocks.len() && ri < m.blocks[bi].len() { m.blocks[bi].remove(ri); } }))) };
        let handle = html! { <span class="tp__fb__handle" title={translate.t("FILTER_BUILDER.DRAG_HINT")} draggable="true" ondragstart={start_drag(Drag::Move { block: bi, index: ri })}>{"⠿"}</span> };
        let count_button = |text: String, title: String| {
            let (label, kind) = badge(counts.map.get(&text), stored);
            let show_matches = show_matches.clone();
            html! { <button class={classes!("tp__fb__cnt", kind)} title={translate.t("FILTER_BUILDER.CLICK_FOR_LIST")} onclick={Callback::from(move |_| show_matches.emit((title.clone(), text.clone())))}>{ label }</button> }
        };
        let rm = html! { <button class="tp__mapper__icon" title={translate.t("FILTER_BUILDER.REMOVE")} aria-label={translate.t("FILTER_BUILDER.REMOVE")} onclick={remove}>{"✕"}</button> };
        match rule {
            FilterRule::Template(name) => {
                let known = props.templates.iter().any(|t| &t.name == name);
                html! { <div class={classes!("tp__fb__rule", "tp__fb__tpl", (!known).then_some("tp__fb__badrule"))} key={format!("{bi}-{ri}")}>{ handle }<b>{ name.clone() }</b><span class="tp__mapper__badge">{ translate.t("FILTER_BUILDER.TEMPLATE") }</span><span class="tp__mapper__spacer"></span>{ count_button(format!("!{name}!"), format!("Template {name}")) }{ rm }
                    if !known { <span class="tp__fb__err">{ translate.t("FILTER_BUILDER.UNKNOWN_TEMPLATE") }</span> }</div> }
            }
            FilterRule::Raw(raw) => html! { <div class="tp__fb__rule tp__fb__raw" key={format!("{bi}-{ri}")} title={translate.t("FILTER_BUILDER.LOCKED")}>{ handle }<span aria-hidden="true">{"🔒"}</span><code>{ raw.clone() }</code><span class="tp__mapper__count">{ translate.t("FILTER_BUILDER.LOCKED") }</span>{ rm }</div> },
            FilterRule::Pick { not, input, ids } => {
                let key = (bi, ri);
                let open = open_lists.contains(&key);
                let toggle = { let open_lists = open_lists.clone(); Callback::from(move |_| { let mut next = (*open_lists).clone(); if let Some(p) = next.iter().position(|k| *k == key) { next.remove(p); } else { next.push(key); } open_lists.set(next); }) };
                let on_not = { let edit = edit.clone(); Callback::from(move |e: Event| { let checked = e.target_unchecked_into::<HtmlInputElement>().checked(); edit.emit(Rc::new(move |m: &mut FilterModel| { if let Some(FilterRule::Pick { not, .. }) = m.blocks.get_mut(bi).and_then(|b| b.get_mut(ri)) { *not = checked; } })) }) };
                let text = rule_text(rule);
                let input_index = cat.inputs.iter().position(|i| i == input);
                let names: Html = if open {
                    ids.iter().map(|id| {
                        let id = *id;
                        let name = input_index.and_then(|i| cat.channel((i, id))).map_or_else(|| format!("#{id}"), |(_, c)| c.name.to_string());
                        let drop_id = { let edit = edit.clone(); Callback::from(move |_| edit.emit(Rc::new(move |m: &mut FilterModel| { if let Some(FilterRule::Pick { ids, .. }) = m.blocks.get_mut(bi).and_then(|b| b.get_mut(ri)) { ids.retain(|x| *x != id); if ids.is_empty() { m.blocks[bi].remove(ri); } } }))) };
                        html! { <div class="tp__fb__pickname" key={id}>{ name }<button class="tp__mapper__icon" onclick={drop_id}>{"✕"}</button></div> }
                    }).collect()
                } else { html! {} };
                html! { <div class="tp__fb__rule" key={format!("{bi}-{ri}")}>{ handle }
                    <label><input type="checkbox" checked={*not} onchange={on_not} />{ format!(" {}", translate.t("FILTER_BUILDER.NOT")) }</label>
                    <b>{ translate.t("FILTER_BUILDER.PICK") }</b><span class="tp__mapper__badge">{ format!("{} {}", ids.len(), translate.t("FILTER_BUILDER.CHANNELS")) }</span>
                    <button class="tp__mapper__icon" onclick={toggle}>{ translate.t("FILTER_BUILDER.LIST") }</button><span class="tp__mapper__spacer"></span>
                    { count_button(text, translate.t("FILTER_BUILDER.PICK")) }{ rm }
                    <div class="tp__fb__picklist">{ names }</div></div> }
            }
            FilterRule::Field { not, field, op, value } => {
                let text = rule_text(rule);
                let error = if value.is_empty() { Some(translate.t("FILTER_BUILDER.GIVE_VALUE")) } else { get_filter(&text, None).err().map(|e| e.to_string()) };
                let on_not = { let edit = edit.clone(); Callback::from(move |e: Event| { let c = e.target_unchecked_into::<HtmlInputElement>().checked(); edit_rule(&edit, bi, ri, move |r| if let FilterRule::Field { not, .. } = r { *not = c; }) }) };
                let on_field = { let edit = edit.clone(); Callback::from(move |e: Event| { let v = e.target_unchecked_into::<HtmlSelectElement>().value(); edit_rule(&edit, bi, ri, move |r| if let FilterRule::Field { field, .. } = r { field.clone_from(&v); }) }) };
                let on_op = { let edit = edit.clone(); Callback::from(move |e: Event| { let v = op_of(&e.target_unchecked_into::<HtmlSelectElement>().value()); edit_rule(&edit, bi, ri, move |r| if let FilterRule::Field { op, .. } = r { *op = v; }) }) };
                let on_value = { let edit = edit.clone(); Callback::from(move |e: InputEvent| { let v = e.target_unchecked_into::<HtmlInputElement>().value(); edit_rule(&edit, bi, ri, move |r| if let FilterRule::Field { value, .. } = r { value.clone_from(&v); }) }) };
                html! { <div class={classes!("tp__fb__rule", error.is_some().then_some("tp__fb__badrule"))} key={format!("{bi}-{ri}")}>{ handle }
                    <label title={translate.t("FILTER_BUILDER.NOT_HINT")}><input type="checkbox" checked={*not} onchange={on_not} />{ format!(" {}", translate.t("FILTER_BUILDER.NOT")) }</label>
                    <select onchange={on_field}>{ for FIELDS.iter().map(|f| html! { <option value={*f} selected={*f == field.as_str()}>{ *f }</option> }) }</select>
                    <select onchange={on_op}>{ for OPS.iter().map(|(o, key)| html! { <option value={op_key(*o)} selected={*o == *op}>{ translate.t(key) }</option> }) }</select>
                    <input type="text" class="tp__fb__val" value={value.clone()} oninput={on_value} />
                    { count_button(text.clone(), text) }{ rm }
                    <small class="tp__fb__rx">{ format!("regex: {}", op.to_regex(value)) }</small>
                    if let Some(error) = error { <small class="tp__fb__err">{ error }</small> }</div> }
            }
        }
    };

    let blocks_html: Html = current_model
        .blocks
        .iter()
        .enumerate()
        .map(|(bi, block)| {
            let rules: Html = block.iter().enumerate().map(|(ri, rule)| html! { <>{ if ri > 0 { html! { <div class="tp__fb__and">{ translate.t("FILTER_BUILDER.AND") }</div> } } else { html! {} } }{ rule_row(bi, ri, rule) }</> }).collect();
            let select = { let target_block = target_block.clone(); Callback::from(move |_| target_block.set(Some(bi))) };
            let remove_block = { let (edit, target_block) = (edit.clone(), target_block.clone()); Callback::from(move |_| { target_block.set(None); edit.emit(Rc::new(move |m: &mut FilterModel| { if bi < m.blocks.len() { m.blocks.remove(bi); } })) }) };
            let (bl, bk) = badge(counts.map.get(&block_text(block, &templates)), stored);
            let (show_matches, block_str) = (show_matches.clone(), block_text(block, &templates));
            let drop = { let drop_to = drop_to.clone(); Callback::from(move |e: DragEvent| drop_to.emit((e, Some(bi)))) };
            html! {
                <>
                    if bi > 0 { <div class="tp__fb__or">{ format!("— {} —", translate.t("FILTER_BUILDER.OR")) }</div> }
                    <div class="tp__fb__block" key={bi} ondragover={allow_drop.clone()} ondrop={drop}>
                        <div class="tp__fb__bt"><b>{ format!("{} {}", translate.t("FILTER_BUILDER.BLOCK"), bi + 1) }</b>
                            <span>{ if block.len() > 1 { translate.t("FILTER_BUILDER.ALL_MUST_MATCH") } else { translate.t("FILTER_BUILDER.ONE_RULE") } }</span>
                            if block.len() > 1 { <button class={classes!("tp__fb__cnt", bk)} onclick={Callback::from(move |_| show_matches.emit((format!("Blok {}", bi + 1), block_str.clone())))}>{ bl }</button> }
                            <span class="tp__mapper__spacer"></span>
                            <label title={translate.t("FILTER_BUILDER.ADD_HERE_HINT")}><input type="radio" name="target_block" checked={*target_block == Some(bi)} onchange={select} />{ format!(" {}", translate.t("FILTER_BUILDER.ADD_HERE")) }</label>
                            <button class="tp__mapper__icon" title={translate.t("FILTER_BUILDER.REMOVE_BLOCK")} onclick={remove_block}>{"🗑"}</button></div>
                        { rules }
                    </div>
                </>
            }
        })
        .collect();
    let new_block_zone = {
        let drop = { let drop_to = drop_to.clone(); Callback::from(move |e: DragEvent| drop_to.emit((e, None))) };
        let select = { let target_block = target_block.clone(); Callback::from(move |_| target_block.set(None)) };
        html! { <div class="tp__fb__newblock" ondragover={allow_drop.clone()} ondrop={drop}><label><input type="radio" name="target_block" checked={target_block.is_none()} onchange={select} />{ format!(" {}", translate.t("FILTER_BUILDER.NEW_BLOCK_HINT")) }</label></div> }
    };

    let set_view = |v: View| { let view = view.clone(); Callback::from(move |_| view.set(v)) };
    let on_raw = {
        let (raw, raw_text, model, templates_for_text) = (raw.clone(), raw_text.clone(), model.clone(), templates.clone());
        Callback::from(move |e: Event| {
            let checked = e.target_unchecked_into::<HtmlInputElement>().checked();
            if checked {
                raw_text.set(model.to_text(&templates_for_text));
            } else {
                model.set(FilterModel::parse(&raw_text));
            }
            raw.set(checked);
        })
    };
    let on_raw_input = { let raw_text = raw_text.clone(); Callback::from(move |e: InputEvent| raw_text.set(e.target_unchecked_into::<HtmlTextAreaElement>().value())) };

    let right = if *raw {
        html! { <><p class="tp__mapper__notice">{ translate.t("FILTER_BUILDER.RAW_HINT") }</p><textarea class="tp__fb__rawtext" value={(*raw_text).clone()} oninput={on_raw_input} /></> }
    } else if *view == View::Order {
        html! { <OrderView groups={(*result_groups).clone().unwrap_or_default()} sort={props.sort.clone()} on_sort={props.on_sort.clone()} /> }
    } else if *view == View::Config {
        let expanded = apply_templates_to_pattern_single(&text, Some(&templates)).unwrap_or_default();
        let used: Vec<String> = props.templates.iter().filter(|t| text.contains(&format!("!{}!", t.name))).map(|t| format!("#   {} [{}]: {}", t.name, t.location, t.value.split_whitespace().collect::<Vec<_>>().join(" "))).collect();
        let yaml = format!("filter: '{}'\n{}", text.replace('\'', "''"), if used.is_empty() { String::new() } else { format!("\n# {}\n{}", translate.t("FILTER_BUILDER.USED_TEMPLATES"), used.join("\n")) });
        let result = result_groups.as_ref().map_or_else(String::new, |g| g.iter().enumerate().map(|(i, g)| format!("{}. {} ({} kan)", i + 1, g.group, g.channels.len())).collect::<Vec<_>>().join("\n"));
        html! { <>
            <p class="tp__mapper__notice">{ translate.t("FILTER_BUILDER.CONFIG_HINT") }</p>
            <div class="tp__fb__lbl">{ translate.t("FILTER_BUILDER.CONFIG_YAML") }</div><pre class="tp__fb__pre">{ yaml }</pre>
            <div class="tp__fb__lbl">{ translate.t("FILTER_BUILDER.CONFIG_EXPANDED") }</div><pre class="tp__fb__pre">{ expanded }</pre>
            <div class="tp__fb__lbl">{ translate.t("FILTER_BUILDER.CONFIG_RESULT") }</div><pre class="tp__fb__pre">{ result }</pre>
        </> }
    } else {
        html! { <>
            if current_model.whole { <p class="tp__mapper__notice">{ translate.t("FILTER_BUILDER.WHOLE_LOCKED") }</p> }
            if current_model.blocks.is_empty() { <p class="tp__mapper__notice">{ translate.t("FILTER_BUILDER.EMPTY") }</p> }
            { blocks_html }{ new_block_zone }
        </> }
    };

    // ---------- footer ----------
    let before = counts.map.get(&*original_text);
    let fmt = |c: Option<&FilterCheckDto>| match c {
        Some(c) if c.valid && stored > 0 => format!("{} {} · {} {}", c.groups, translate.t("FILTER_BUILDER.GROUPS"), c.channels, translate.t("FILTER_BUILDER.CHANNELS")),
        _ => "—".to_string(),
    };
    let problem = if text.trim().is_empty() { Some(translate.t("FILTER_BUILDER.EMPTY_FILTER")) } else { get_filter(&text, Some(&templates)).err().map(|e| e.to_string()) };
    let show_total = {
        let (show_matches, text) = (show_matches.clone(), text.clone());
        let label = props.result_label.clone().unwrap_or_else(|| translate.t("FILTER_BUILDER.SHOW_RESULT"));
        let disabled = !valid || stored == 0;
        html! { <button class="primary" {disabled} onclick={Callback::from(move |_| show_matches.emit((label.clone(), text.clone())))}>{ props.result_label.clone().unwrap_or_else(|| translate.t("FILTER_BUILDER.SHOW_RESULT")) }</button> }
    };

    let overlay_html = if let Some(o) = (*overlay).clone() {
        let q = overlay_query.trim().to_lowercase();
        let list: Vec<(String, Vec<String>)> = o.groups.iter().map(|g| {
            let channels: Vec<String> = if !q.is_empty() && !g.group.to_lowercase().contains(&q) { g.channels.iter().filter(|c| c.name.to_lowercase().contains(&q)).map(|c| c.name.clone()).collect() } else { g.channels.iter().map(|c| c.name.clone()).collect() };
            (g.group.clone(), channels)
        }).filter(|(_, c)| !c.is_empty()).collect();
        let total: usize = list.iter().map(|(_, c)| c.len()).sum();
        let close = { let overlay = overlay.clone(); Callback::from(move |_| overlay.set(None)) };
        let on_q = { let overlay_query = overlay_query.clone(); Callback::from(move |e: InputEvent| overlay_query.set(e.target_unchecked_into::<HtmlInputElement>().value())) };
        html! {
            <div class="tp__fb__overlay" role="dialog" aria-modal="true"><div class="tp__fb__overlaybox">
                <div class="tp__mapper__header"><h2>{ o.title.clone() }</h2><span class="tp__mapper__spacer"></span><button onclick={close}>{ translate.t("FILTER_BUILDER.CLOSE") }</button></div>
                <input type="search" class="tp__fb__search" value={(*overlay_query).clone()} oninput={on_q} placeholder={translate.t("FILTER_BUILDER.SEARCH_RESULT")} />
                <div class="tp__mapper__count" style="padding:0 14px">{ format!("{} {} · {} {}", list.len(), translate.t("FILTER_BUILDER.GROUPS"), total, translate.t("FILTER_BUILDER.CHANNELS")) }</div>
                <div class="tp__mapper__scroll">{ for list.iter().map(|(g, c)| html! { <details key={g.clone()} open={!q.is_empty()}><summary>{ format!("{g} — {}", c.len()) }</summary><ol class="tp__fb__names">{ for c.iter().take(200).map(|n| html! { <li>{ n.clone() }</li> }) }</ol></details> }) }</div>
            </div></div>
        }
    } else { html! {} };

    html! {
        <div class="tp__fb">
            <div class="tp__mapper__columns">
                <section>
                    <div class="tp__fb__tabs">
                        if props.allow_templates { { tab_button(Tab::Templates, "FILTER_BUILDER.TAB_TEMPLATES") } }
                        { tab_button(Tab::Provider, "FILTER_BUILDER.TAB_PROVIDER") }{ tab_button(Tab::Rule, "FILTER_BUILDER.TAB_RULE") }
                    </div>
                    <div class="tp__mapper__scroll">{ left }</div>
                </section>
                <section>
                    <div class="tp__fb__tabs">
                        <button class={classes!((*view == View::Filter).then_some("on"))} onclick={set_view(View::Filter)}>{ translate.t("FILTER_BUILDER.VIEW_FILTER") }</button>
                        if props.allow_order { <button class={classes!((*view == View::Order).then_some("on"))} onclick={set_view(View::Order)}>{ translate.t("FILTER_BUILDER.VIEW_ORDER") }</button> }
                        <button class={classes!((*view == View::Config).then_some("on"))} onclick={set_view(View::Config)} title={translate.t("FILTER_BUILDER.CONFIG_TITLE")}>{ translate.t("FILTER_BUILDER.VIEW_CONFIG") }</button>
                        <span class="tp__mapper__spacer"></span>
                        <label class="tp__mapper__count"><input type="checkbox" checked={*raw} onchange={on_raw} />{ format!(" {}", translate.t("FILTER_BUILDER.RAW")) }</label>
                    </div>
                    <div class="tp__mapper__scroll">{ right }</div>
                </section>
            </div>
            <div class="tp__mapper__footer tp__fb__foot">
                if let Some(problem) = problem.as_ref() { <span class="tp__mapper__badge tp__fb__bad">{ format!("✗ {problem}") }</span> } else { <span class="tp__mapper__badge tp__fb__okbadge">{ format!("✓ {}", translate.t("FILTER_BUILDER.VALID")) }</span> }
                <span class="tp__mapper__count">{ format!("{}: {}", translate.t("FILTER_BUILDER.NOW"), fmt(before)) }</span>
                <span class="tp__mapper__count">{ format!("{}: {}", translate.t("FILTER_BUILDER.AFTER"), fmt(own_check)) }</span>
                { show_total }
                <code class="tp__fb__gen" title={translate.t("FILTER_BUILDER.GENERATED")}>{ if text.is_empty() { "(leeg)".to_string() } else { text.clone() } }</code>
            </div>
            { overlay_html }
        </div>
    }
}
