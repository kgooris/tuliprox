//! Tabs 1 to 3: input, type and group.

use super::{number, op_at, state::{Modal, PatternAt, PatternForm, PAGE}, Ui};
use shared::foundation::filter_tree::{self, CellKey, Entry, PatternOp, Pick, TextRule};
use shared::model::WizardKind;
use yew::prelude::*;

pub fn input(u: &Ui) -> Html {
    let w = u.w;
    let all = w.tree.all_inputs();
    let chosen = w.tree.input_names();
    let linked: Vec<String> = w.inputs().into_iter().map(|(n, _)| n).collect();
    let target = w.target.clone();
    let unknown = chosen.iter().filter(|n| !w.overview.inputs.iter().any(|i| i.name == **n));
    html! {
        <div class="card pad form">
            if w.is_new() && !w.request.from_sources {
                <h2>{ u.t("WIZARD.WHICH_TARGET_IS_IT_FOR") }</h2>
                <div class="bar">{ u.target_select() }
                    <span class="dim">{ if target.is_some() { u.t("WIZARD.THE_FILTER_IS_ADDED_TO_THIS_TARGET_WHEN_YOU") } else { u.t("WIZARD.YOU_CAN_ALSO_CHOOSE_THE_FILTER_IN_THE") } }</span>
                </div>
            }
            <h2>{ u.t("WIZARD.WHERE_DOES_IT_COME_FROM") }</h2>
            <label class="opt">
                <input type="radio" name="tp-wiz-input" checked={all} onchange={u.act(|w| w.set_all_inputs(true))} />
                <span><b>{ u.t("WIZARD.ALL_INPUTS_2") }</b><small>{ match &target {
                    Some(name) => u.f("WIZARD.EVERY_INPUT_LINKED_TO_TARGET_NAME_ALSO_ONES", &[("name", name)]),
                    None => u.t("WIZARD.EVERY_INPUT_OF_THE_TARGET_THAT_USES_THIS"),
                } }</small></span>
            </label>
            <label class="opt">
                <input type="radio" name="tp-wiz-input" checked={!all} onchange={u.act(|w| w.set_all_inputs(false))} />
                <span><b>{ u.t("WIZARD.ONLY_THESE_INPUTS") }</b><small>{ u.t("WIZARD.THE_GROUPS_CAN_THEN_DIFFER_PER_INPUT") }</small></span>
            </label>
            <div class="sub">
                { for w.overview.inputs.iter().map(|i| {
                    let is_linked = linked.contains(&i.name);
                    let on = chosen.contains(&i.name) || (all && is_linked);
                    let name = i.name.clone();
                    let kinds = i.kinds.iter().map(|x| u.kind_name(*x)).collect::<Vec<_>>().join(", ");
                    html! {
                        <label class={classes!("opt", (!is_linked).then_some("off"))}>
                            <input type="checkbox" checked={on} disabled={all || (!is_linked && !on)}
                                onchange={u.ticked(move |w, on| w.set_input(&name, on))} />
                            <span><b>{ &i.name }</b><small>{ format!("{} · {kinds}", i.input_type) }
                                if !is_linked { { " · " }{ u.t("WIZARD.NOT_LINKED_TO_THIS_TARGET_LINK_IT_IN") } }
                            </small></span>
                        </label>
                    }
                }) }
                { for unknown.map(|n| {
                    let name = n.clone();
                    html! {
                        <div class="opt bad">{ u.f("WIZARD.NAME_DOES_NOT_EXIST_ANY_MORE", &[("name", n)]) }
                            <button type="button" class="small" onclick={u.act(move |w| w.set_input(&name, false))}>{ u.t("WIZARD.REMOVE") }</button>
                        </div>
                    }
                }) }
            </div>
        </div>
    }
}

pub fn kind(u: &Ui) -> Html {
    let w = u.w;
    let rows = w.cell_inputs();
    if rows.is_empty() {
        return html! { <div class="card pad form">{ u.t("WIZARD.CHOOSE_AN_INPUT_FIRST_TAB_1") }</div> };
    }
    let part = |input: Option<String>| {
        let any = w.tree.cells.contains_key(&CellKey { input: input.clone(), kind: None });
        let has = w.kinds_of(input.as_deref());
        let all_of = input.clone();
        html! {
            <fieldset>
                <legend>{ input.clone().unwrap_or_else(|| u.t("WIZARD.ALL_INPUTS_2")) }</legend>
                <label class="opt">
                    <input type="checkbox" checked={any} onchange={u.ticked(move |w, on| w.set_all_kinds(all_of.as_deref(), on))} />
                    <span><b>{ u.t("WIZARD.ALL_TYPES_2") }</b><small>{ u.t("WIZARD.ONE_LIST_OF_GROUPS_FOR_LIVE_CHANNELS_MOVIES") }</small></span>
                </label>
                <div class="sub">
                    { for WizardKind::ALL.into_iter().map(|kind| {
                        let key = CellKey { input: input.clone(), kind: Some(kind) };
                        let ok = has.contains(&kind);
                        let groups = w.groups_of(&key);
                        let sum: u32 = groups.iter().map(|g| g.2).sum();
                        let on = (any && ok) || w.tree.cells.contains_key(&key);
                        let of = input.clone();
                        html! {
                            <label class={classes!("opt", (!ok).then_some("off"))}>
                                <input type="checkbox" checked={on} disabled={!ok && !on}
                                    onchange={u.ticked(move |w, on| w.set_kind(of.as_deref(), kind, on))} />
                                <span><b>{ u.kind_name(kind) }</b><small>{
                                    if !ok { u.t("WIZARD.THIS_INPUT_HAS_NONE") }
                                    else if w.groups.is_none() { "…".to_string() }
                                    else { u.f("WIZARD.GROUPS_GROUPS_ITEMS_ITEMS", &[("groups", &groups.len()), ("items", &number(sum))]) }
                                }</small></span>
                            </label>
                        }
                    }) }
                </div>
            </fieldset>
        }
    };
    html! {
        <div class="card pad form">
            <h2>{ u.t("WIZARD.WHAT_DO_YOU_WANT_FROM_IT") }</h2>
            { for rows.into_iter().map(part) }
        </div>
    }
}

fn cell_name(u: &Ui, key: &CellKey) -> String {
    let input = key.input.clone().unwrap_or_else(|| u.t("WIZARD.ALL_INPUTS_2"));
    format!("{input} › {}", key.kind.map_or_else(|| u.t("WIZARD.ALL_TYPES_2"), |kind| u.kind_name(kind)))
}

/// How a pattern reads: the kind of match, the text, and a note when upper and lower case are the same.
fn in_words(u: &Ui, pattern: &str) -> (PatternOp, String, String) {
    let (plain, note) = match pattern.strip_prefix("(?i)") {
        Some(plain) => (plain, format!(" ({})", u.t("WIZARD.ANY_CASE"))),
        None => (pattern, String::new()),
    };
    let (op, value) = filter_tree::describe(plain);
    (op, value, note)
}

/// "starts with “XX”"
fn say(u: &Ui, pattern: &str) -> String {
    match in_words(u, pattern) {
        (PatternOp::Is, value, note) => value + &note,
        (op, value, note) => format!("{} “{value}”{note}", u.op_name(op)),
    }
}

/// What a pattern matches now.
pub fn effect(u: &Ui, pattern: &str, groups: &[String]) -> String {
    if filter_tree::compile(pattern).is_err() {
        return u.t("WIZARD.THIS_IS_NOT_A_VALID_REGEX");
    }
    if filter_tree::matches_everything(pattern) {
        return u.t("WIZARD.THIS_MATCHES_EVERYTHING");
    }
    let hits: Vec<&String> = groups.iter().filter(|g| filter_tree::is_match(pattern, g)).collect();
    let some = hits.iter().take(3).map(|g| g.as_str()).collect::<Vec<_>>().join(", ");
    match hits.len() {
        0 => u.t("WIZARD.NO_GROUP_MATCHES_THIS_NOW"),
        1 => u.f("WIZARD.1_GROUP_NAMES", &[("names", &some)]),
        n => u.f("WIZARD.N_GROUPS_NAMES", &[("n", &n), ("names", &if n > 3 { format!("{some}…") } else { some })]),
    }
}

/// Text rules on the name of the items, as tags that can be changed.
pub fn text_tags(u: &Ui, at: usize, rules: &[TextRule]) -> Html {
    html! {
        <div class="ex">{ u.t("WIZARD.ONLY_ITEMS_WHERE") }{ " " }
            { for rules.iter().enumerate().map(|(i, rule)| {
                let remove = html! {
                    <button type="button" class="ghost" aria-label={u.t("WIZARD.REMOVE_TEXT_RULE")}
                        onclick={u.act(move |w| w.edit_cell(|list| { list[at].text.remove(i); }))}>{ "✕" }</button>
                };
                if rule.is_fixed() {
                    let text = if rule.not { format!("NOT ({})", rule.condition()) } else { rule.condition() };
                    return html! { <span class="tag" title={u.t("WIZARD.THIS_CONDITION_STAYS_AS_IT_IS")}><code>{ text }</code>{ remove }</span> };
                }
                let (word, text, note) = in_words(u, &rule.pattern);
                let words = format!("{} “{text}”{note}", u.op_name(word));
                let label = if rule.not {
                    u.f("WIZARD.FIELD_NOT_RULE", &[("field", &rule.field), ("rule", &words)])
                } else {
                    format!("{} {words}", rule.field)
                };
                let (op, value) = filter_tree::describe(&rule.pattern);
                let form = PatternForm { at: PatternAt::Text(at, i), op, value, field: rule.field.clone(), not: rule.not };
                html! {
                    <span class="tag">
                        <button type="button" class="ghost" title={u.t("WIZARD.CHANGE_THIS_TEXT_RULE")}
                            onclick={u.act(move |w| w.modal = Some(Modal::Pattern(form.clone())))}>{ label }</button>
                        { remove }
                    </span>
                }
            }) }
        </div>
    }
}

fn rule_card(u: &Ui, at: usize, entry: &Entry, groups: &[(WizardKind, String, u32, Vec<String>)]) -> Html {
    let hits = groups.iter().filter(|g| entry.covers(&g.1)).count();
    let (pattern, how, text) = match &entry.pick {
        Pick::Rule(pattern) => {
            let (op, value, note) = in_words(u, pattern);
            (Some(pattern.clone()), u.op_name(op), html! { <><b>{ value }</b>{ note }</> })
        }
        _ => (None, String::new(), html! { <b>{ u.t("WIZARD.ALL_GROUPS") }</b> }),
    };
    let alarm = pattern.as_deref().is_some_and(filter_tree::matches_everything);
    let edit = pattern.clone().map(|pattern| {
        let (op, value) = filter_tree::describe(&pattern);
        PatternForm { at: PatternAt::Rule(at), op, value, field: String::new(), not: false }
    });
    html! {
        <div class={classes!("rule", alarm.then_some("alarm"))}>
            <div class="line">
                <span class="dim">{ how }</span>
                <span class="name">{ text }</span>
                <span class="count">
                    if hits == 1 { { u.t("WIZARD.1_GROUP") } }
                    else if hits > 1 { { u.f("WIZARD.N_GROUPS", &[("n", &hits)]) } }
                    else if u.w.groups.is_some() { <span class="bad">{ u.t("WIZARD.NO_MATCH") }</span> }
                </span>
                <span class="acts">
                    if pattern.is_some() && hits > 0 && !alarm && entry.ids.is_none() {
                        <button type="button" class="ghost" title={u.t("WIZARD.TURN_INTO_TICKS")} onclick={u.act(move |w| w.rule_to_ticks(at))}>{ u.t("WIZARD.TO_TICKS") }</button>
                    }
                    if let Some(form) = edit {
                        <button type="button" class="ghost" aria-label={u.t("WIZARD.EDIT_RULE")} onclick={u.act(move |w| w.modal = Some(Modal::Pattern(form.clone())))}>{ u.t("WIZARD.EDIT") }</button>
                    }
                    <button type="button" class="ghost" aria-label={u.t("WIZARD.REMOVE_RULE")}
                        onclick={u.act(move |w| { w.edit_cell(|list| { list.remove(at); }); w.settle_groups(); })}>{ "✕" }</button>
                </span>
            </div>
            if alarm {
                <div class="alarmtxt">{ u.t("WIZARD.MATCHES_EVERYTHING_THE_LAST_MEANS_OR_NOTHING") }{ " " }
                    if let Some(pattern) = pattern.clone() {
                        <button type="button" class="small" onclick={u.act(move |w| {
                            let fixed = filter_tree::literal_pipes(&pattern);
                            w.edit_cell(|list| filter_tree::set_pattern(list, at, &fixed));
                            w.settle_groups();
                        })}>{ u.t("WIZARD.READ_AS_A_NORMAL_CHARACTER") }</button>
                    }
                </div>
            }
            if !entry.except.is_empty() {
                <div class="ex">{ u.t("WIZARD.EXCEPT") }{ " " }
                    { for entry.except.iter().enumerate().map(|(i, except)| {
                        let (op, value) = filter_tree::describe(except);
                        let form = PatternForm { at: PatternAt::Except(at, i), op, value, field: String::new(), not: false };
                        html! {
                            <span class="tag">
                                <button type="button" class="ghost" title={u.t("WIZARD.CHANGE_THIS_EXCEPTION")}
                                    onclick={u.act(move |w| w.modal = Some(Modal::Pattern(form.clone())))}>{ say(u, except) }</button>
                                <button type="button" class="ghost" aria-label={u.t("WIZARD.REMOVE_EXCEPTION")}
                                    onclick={u.act(move |w| { w.edit_cell(|list| { list[at].except.remove(i); }); w.settle_groups(); })}>{ "✕" }</button>
                            </span>
                        }
                    }) }
                </div>
            }
            if !entry.text.is_empty() { { text_tags(u, at, &entry.text) } }
            if let Some(ids) = &entry.ids { <div class="ex">{ u.f("WIZARD.ONLY_N_SINGLE_ITEMS_TAB_4", &[("n", &ids.len())]) }</div> }
            if !entry.drop.is_empty() { <div class="ex">{ u.f("WIZARD.N_SINGLE_ITEMS_LEFT_OUT_TAB_4", &[("n", &entry.drop.len())]) }</div> }
        </div>
    }
}

pub fn group(u: &Ui) -> Html {
    let w = u.w;
    let Some(key) = w.current_cell() else {
        return html! { <div class="card pad form">{ u.t("WIZARD.CHOOSE_AN_INPUT_AND_A_TYPE_FIRST") }</div> };
    };
    let empty = vec![];
    let list = w.tree.cells.get(&key).unwrap_or(&empty);
    let groups = w.groups_of(&key);
    let names: Vec<String> = groups.iter().map(|g| g.1.clone()).collect();
    let search = w.search_groups.to_lowercase();
    let words: Vec<&str> = search.split_whitespace().collect();
    let whole = |name: &str| list.iter().filter(|e| e.ids.is_none() && e.covers(name)).collect::<Vec<_>>();
    let part = |name: &str| list.iter().any(|e| e.ids.is_some() && e.covers(name));
    let chosen: Vec<_> = groups.iter().filter(|g| !whole(&g.1).is_empty()).collect();
    let sum: u32 = chosen.iter().map(|g| g.2).sum();
    let count = u.f("WIZARD.N_OF_ALL", &[("n", &chosen.len()), ("all", &groups.len())]);
    let is_rule = |e: &&Entry| matches!(e.pick, Pick::All | Pick::Rule(_));
    let by_rule = chosen.iter().filter(|g| whole(&g.1).iter().any(is_rule)).count();
    let (on_top, others): (Vec<_>, Vec<_>) = groups
        .iter()
        .filter(|g| {
            let name = g.1.to_lowercase();
            words.iter().all(|x| name.contains(x)) && (!w.only_chosen || !whole(&g.1).is_empty() || part(&g.1))
        })
        .partition(|g| w.stands_on_top(g.0, &g.1, !whole(&g.1).is_empty() || part(&g.1)));
    let top_count = on_top.len();
    let shown: Vec<_> = on_top.into_iter().chain(others).collect();
    let everything = list.iter().position(|e| e.pick == Pick::All && e.ids.is_none() && e.text.is_empty());
    let mut below = vec![];
    if everything.is_none() && !chosen.is_empty() {
        below.push(u.f("WIZARD.N_TICKED", &[("n", &(chosen.len() - by_rule))]));
        if by_rule > 0 {
            below.push(u.f("WIZARD.N_BY_A_RULE", &[("n", &by_rule)]));
        }
    }
    below.push(u.f("WIZARD.N_ITEMS", &[("n", &number(sum))]));
    let gone = list.iter().enumerate().filter_map(|(at, e)| match &e.pick {
        Pick::Group(name) if w.groups.is_some() && !names.contains(name) => Some((at, name)),
        _ => None,
    });
    let has_gone = gone.clone().next().is_some();
    let singles: usize = list.iter().filter(|e| e.pick == Pick::Items).filter_map(|e| e.ids.as_ref()).map(Vec::len).sum();
    let rows = shown.iter().take(w.shown_groups).enumerate().map(|(i, (kind, name, n, provider))| {
        let kind = *kind;
        let by = whole(name);
        let single = by.is_empty() && part(name);
        let of = name.clone();
        let mut why = vec![];
        if by.iter().any(|e| e.pick == Pick::All) {
            why.push((true, u.t("WIZARD.ALL_GROUPS_2")));
        }
        let by_rules: Vec<String> = by.iter().filter_map(|e| if let Pick::Rule(pattern) = &e.pick { Some(say(u, pattern)) } else { None }).collect();
        if let Some(first) = by_rules.first() {
            let more = by_rules.len() - 1;
            why.push((true, if more > 0 { format!("{first} +{more}") } else { first.clone() }));
        }
        if why.is_empty() && !by.is_empty() {
            why.push((false, u.t("WIZARD.BY_TICK")));
        }
        if by.iter().any(|e| !e.text.is_empty() || !e.drop.is_empty()) || single {
            why.push((false, u.t("WIZARD.PARTLY")));
        }
        let title = (!by_rules.is_empty()).then(|| by_rules.join("\n"));
        let part_title = if i == 0 && top_count > 0 {
            Some(u.t("WIZARD.IN_THE_FILTER"))
        } else if i == top_count {
            Some(u.t("WIZARD.OTHER_GROUPS"))
        } else {
            None
        };
        html! { <>
            if let Some(text) = part_title { <h3 class="part">{ text }</h3> }
            <label class={classes!("row", (!why.is_empty()).then_some("on"))} key={format!("{}{name}", kind.as_str())}>
                <input type="checkbox" checked={!by.is_empty()} ~indeterminate={single}
                    onchange={u.ticked(move |w, on| w.tick_group(kind, &of, on))} />
                <span class="name">{ name }
                    if !provider.is_empty() { <small class="dim">{ format!("  ← {}", provider.join(", ")) }</small> }
                </span>
                <span class="dim">{ u.kind_name(kind) }</span>
                <span class="why" {title}>{ for why.into_iter().enumerate().map(|(i, (auto, text))| html! { <>
                    if i > 0 { { ", " } }<span class={if auto { "auto" } else { "dim" }}>{ text }</span>
                </> }) }</span>
                <span class="count">{ number(*n) }</span>
            </label>
        </> }
    });
    let rules: Vec<Html> = list
        .iter()
        .enumerate()
        .filter(|(_, e)| matches!(e.pick, Pick::All | Pick::Rule(_)))
        .map(|(at, e)| rule_card(u, at, e, &groups))
        .collect();
    let unmatched = list.iter().filter(|e| matches!(e.pick, Pick::Rule(_)) && w.groups.is_some() && !groups.iter().any(|g| e.covers(&g.1))).count();
    let rule_count = if rules.len() == 1 { u.t("WIZARD.1_RULE") } else { u.f("WIZARD.N_RULES", &[("n", &rules.len())]) };
    let without = if unmatched == 0 { String::new() } else { u.f("WIZARD.N_WITHOUT_A_MATCH", &[("n", &unmatched)]) };
    let hint = if w.rule_value.is_empty() {
        u.t("WIZARD.TYPE_A_TEXT_TO_SEE_WHAT_IT_MATCHES")
    } else {
        effect(u, &w.rule_op.pattern(&w.rule_value), &names)
    };
    let add = |except: bool| {
        u.act::<MouseEvent>(move |w| {
            if let Err(text) = w.add_rule(except) {
                w.notice = Some(text.to_string());
            }
        })
    };
    let left_to_show = shown.len().saturating_sub(w.shown_groups);
    html! { <div class="fill">
        if w.tree.cells.len() > 1 {
            <div class="seg" role="group" aria-label={u.t("WIZARD.PART")}>
                { for w.tree.cells.iter().map(|(x, entries)| {
                    let to = x.clone();
                    html! {
                        <button type="button" aria-pressed={(*x == key).to_string()} onclick={u.act(move |w| { w.cell = Some(to.clone()); w.settle_groups(); })}>
                            { cell_name(u, x) }if entries.is_empty() { <small>{ " · " }{ u.t("WIZARD.NOTHING_YET") }</small> }
                        </button>
                    }
                }) }
            </div>
        }
        <div class="two">
            <section class="card" aria-label={u.t("WIZARD.GROUPS")}>
                { super::intro(&u.t("WIZARD.SELECT_GROUPS"), &u.t("WIZARD.TICK_A_GROUP_TO_ADD_IT_TO_THE_FILTER"), &count, &below.join(" · ")) }
                <div class="head">
                    <input type="search" placeholder={u.t("WIZARD.SEARCH_GROUPS")} aria-label={u.t("WIZARD.SEARCH_GROUPS")} value={w.search_groups.clone()}
                        oninput={u.typed(|w, v| { w.search_groups = v; w.settle_groups(); })} />
                    <label><input type="checkbox" checked={w.only_chosen} onchange={u.ticked(|w, on| w.only_chosen = on)} />{ u.t("WIZARD.ONLY_CHOSEN") }</label>
                </div>
                <div class="scroll grid groups" key={w.list_top}>
                    <div class="cols"><span></span><span>{ u.t("WIZARD.GROUP") }</span><span>{ u.t("WIZARD.TYPE") }</span><span>{ u.t("WIZARD.CHOSEN_BY") }</span><span class="count">{ u.t("WIZARD.ITEMS_2") }</span></div>
                    <label class={classes!("row", "all", everything.is_some().then_some("on"))}>
                        <input type="checkbox" checked={everything.is_some()} onchange={u.ticked(move |w, on| w.edit_cell(|list| {
                            if on { list.insert(0, Entry::new(Pick::All)); } else if let Some(at) = everything { list.remove(at); }
                        }))} />
                        <b class="name">{ u.t("WIZARD.ALL_GROUPS_ALSO_NEW_ONES") }</b>
                    </label>
                    { for gone.map(|(at, name)| html! {
                        <div class="row missing"><span></span><span class="name">{ name }</span><span class="tag wrong">{ u.t("WIZARD.NOT_AT_THE_PROVIDER") }</span>
                            <button type="button" class="small" onclick={u.act(move |w| w.edit_cell(|list| { list.remove(at); }))}>{ u.t("WIZARD.REMOVE") }</button></div>
                    }) }
                    if singles > 0 { <div class="row line dim">{ u.f("WIZARD.N_SINGLE_ITEMS_ARE_CHOSEN_IN_TAB_4", &[("n", &singles)]) }</div> }
                    { for rows }
                    if left_to_show > 0 {
                        <button type="button" class="more" onclick={u.act(|w| w.shown_groups += PAGE)}>{ u.f("WIZARD.SHOW_MORE_N", &[("n", &left_to_show)]) }</button>
                    }
                    if w.groups.is_none() { <p class="empty">{ u.t("WIZARD.LOADING") }</p> }
                    else if shown.is_empty() && !has_gone { <p class="empty">{ u.t("WIZARD.NO_GROUP_FOUND") }</p> }
                </div>
            </section>
            <section class="card" aria-label={u.t("WIZARD.RULES")}>
                { super::intro(&u.t("WIZARD.CUSTOM_RULES"), &u.t("WIZARD.ADD_GROUPS_BY_THEIR_NAME"), &rule_count, &without) }
                <div class="addrule">
                    <div class="bar">
                        <select aria-label={u.t("WIZARD.HOW")} onchange={u.picked(|w, v| w.rule_op = op_at(&v))}>{ u.op_options(w.rule_op) }</select>
                        <input type="text" class="grow" aria-label={u.t("WIZARD.TEXT")} placeholder={u.t("WIZARD.E_G_XX")} spellcheck="false"
                            value={w.rule_value.clone()} oninput={u.typed(|w, v| w.rule_value = v)} />
                        <button type="button" class="primary" disabled={w.rule_value.is_empty()} onclick={add(false)}>{ u.t("WIZARD.ADD_RULE") }</button>
                        <button type="button" disabled={w.rule_value.is_empty()} onclick={add(true)} title={u.t("WIZARD.LEAVES_THESE_GROUPS_OUT_OF_THE_RULES_ABOVE")}>{ u.t("WIZARD.ADD_AS_EXCEPTION") }</button>
                    </div>
                    <div class="dim" role="status">{ hint }</div>
                </div>
                <div class="scroll grid rules">
                    if rules.is_empty() { <p class="empty">{ u.t("WIZARD.NO_RULES_TICK_GROUPS_ON_THE_LEFT_OR_ADD_A") }</p> } else {
                        <div class="cols"><span>{ u.t("WIZARD.GROUP_NAME") }</span><span>{ u.t("WIZARD.TEXT") }</span><span class="count">{ u.t("WIZARD.MATCHES") }</span><span></span></div>
                    }
                    { for rules }
                </div>
            </section>
        </div>
    </div> }
}
