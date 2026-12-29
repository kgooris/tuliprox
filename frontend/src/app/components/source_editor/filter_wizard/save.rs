//! The questions of the wizard: change a pattern, names, sorting, scripts and saving.

use super::{
    items::direction_options,
    modal::Modal as Dialog,
    number, op_at,
    state::{Modal, PatternAt, PatternForm, ScriptChoice, Wizard},
    tabs::effect,
    Msg, Ui,
};
use shared::foundation::filter_tree;
use shared::model::{ConfigSortRuleDto, ItemField, SortOrder, SortTarget, WizardDirection, WizardSaveResultDto, WizardScriptDto};
use yew::prelude::*;

pub fn modals(u: &Ui) -> Html {
    match &u.w.modal {
        None => Html::default(),
        Some(Modal::Leave) => leave(u),
        Some(Modal::Pattern(form)) => pattern(u, form),
        Some(Modal::NewGroup(name)) => {
            let taken = u.w.own_names().contains(&name.trim().to_string());
            name_form(u, u.t("WIZARD.NEW_GROUP"), u.t("WIZARD.CREATE"), name, taken, |w, v| w.modal = Some(Modal::NewGroup(v)), |w| {
                if let Some(Modal::NewGroup(name)) = w.modal.take() {
                    w.new_group(name.trim());
                }
            })
        }
        Some(Modal::Rename(old, name)) => {
            let title = u.f("WIZARD.RENAME_NAME", &[("name", old)]);
            name_form(u, title, u.t("WIZARD.RENAME"), name, false, |w, v| {
                if let Some(Modal::Rename(_, name)) = &mut w.modal {
                    *name = v;
                }
            }, |w| {
                if let Some(Modal::Rename(old, name)) = w.modal.take() {
                    if name.trim() != old {
                        w.rename_group(&old, name.trim());
                    }
                }
            })
        }
        Some(Modal::Sort(group, direction, first, natural)) => sort(u, group.as_ref(), *direction, first, *natural),
        Some(Modal::Rules(rules)) => sort_rules(u, rules),
        Some(Modal::Script(script, choice)) => script_form(u, script, *choice),
        Some(Modal::Save) => save(u),
    }
}

fn close(u: &Ui) -> Callback<()> { u.event(|w| w.modal = None) }

fn cancel(u: &Ui) -> Html {
    html! { <button type="button" onclick={u.act(|w| w.modal = None)}>{ u.t("WIZARD.CANCEL") }</button> }
}

fn leave(u: &Ui) -> Html {
    let actions = html! { <>
        <button type="button" autofocus=true onclick={u.act(|w| w.modal = None)}>{ u.t("WIZARD.KEEP_EDITING") }</button>
        <button type="button" class="danger" onclick={u.send(|| Msg::Leave)}>{ u.t("WIZARD.LEAVE") }</button>
    </> };
    html! {
        <Dialog title={u.t("WIZARD.LEAVE_WITHOUT_SAVING")} on_close={close(u)} {actions}>
            <p>{ u.t("WIZARD.YOUR_CHANGES_TO_THIS_FILTER_ARE_LOST") }</p>
        </Dialog>
    }
}

fn change_form(edit: impl Fn(&mut PatternForm, String) + Clone + 'static) -> impl Fn(&mut Wizard, String) + Clone + 'static {
    move |w, value| {
        if let Some(Modal::Pattern(form)) = &mut w.modal {
            edit(form, value);
        }
    }
}

fn pattern(u: &Ui, form: &PatternForm) -> Html {
    let is_text = matches!(form.at, PatternAt::Text(..) | PatternAt::NewText(_));
    let title = match &form.at {
        PatternAt::Rule(_) => u.t("WIZARD.CHANGE_RULE"),
        PatternAt::Except(..) => u.t("WIZARD.CHANGE_EXCEPTION"),
        PatternAt::Text(..) => u.t("WIZARD.CHANGE_TEXT_RULE"),
        PatternAt::NewText(group) => u.f("WIZARD.ONLY_SOME_ITEMS_OF_NAME", &[("name", group)]),
    };
    let text = form.op.pattern(&form.value);
    let valid = !form.value.is_empty() && filter_tree::compile(&text).is_ok();
    let info = if form.value.is_empty() {
        String::new()
    } else if !is_text {
        let names: Vec<String> =
            u.w.current_cell().map(|key| u.w.groups_of(&key).into_iter().map(|g| g.1).collect()).unwrap_or_default();
        effect(u, &text, &names)
    } else if !valid {
        u.t("WIZARD.THIS_IS_NOT_A_VALID_REGEX")
    } else if filter_tree::matches_everything(&text) {
        u.t("WIZARD.THIS_MATCHES_EVERYTHING")
    } else {
        u.t("WIZARD.NEW_ITEMS_ARE_TESTED_BY_THIS_RULE_TOO")
    };
    let apply = |w: &mut Wizard| {
        if let Some(Modal::Pattern(form)) = w.modal.clone() {
            if !form.value.is_empty() && filter_tree::compile(&form.op.pattern(&form.value)).is_ok() {
                w.apply_pattern(&form);
                w.modal = None;
            }
        }
    };
    let actions = html! { <>{ cancel(u) }<button type="submit" class="primary" disabled={!valid}>{ u.t("WIZARD.APPLY") }</button></> };
    let mut fields = vec!["Name", "Title", "Caption", "Genre"];
    if is_text && !fields.contains(&form.field.as_str()) {
        fields.push(&form.field);
    }
    html! {
        <Dialog {title} on_close={close(u)} on_submit={u.event(apply)} {actions}>
            <div class="bar">
                if is_text {
                    <select aria-label={u.t("WIZARD.FIELD")} onchange={u.picked(change_form(|f, v| f.field = v))}>
                        { for fields.iter().map(|f| html! { <option value={f.to_string()} selected={**f == *form.field}>{ *f }</option> }) }
                    </select>
                    <select aria-label={u.t("WIZARD.NOT")} onchange={u.picked(change_form(|f, v| f.not = v == "1"))}>
                        <option value="0" selected={!form.not}>{ "–" }</option>
                        <option value="1" selected={form.not}>{ u.t("WIZARD.NOT_2") }</option>
                    </select>
                } else {
                    { u.t("WIZARD.NAME") }
                }
                <select aria-label={u.t("WIZARD.HOW")} onchange={u.picked(change_form(|f, v| f.op = op_at(&v)))}>{ u.op_options(form.op) }</select>
                <input type="text" class="grow" autofocus=true spellcheck="false" aria-label={u.t("WIZARD.TEXT")} value={form.value.clone()}
                    oninput={u.typed(change_form(|f, v| f.value = v))} />
            </div>
            <p class="dim" role="status">{ info }</p>
        </Dialog>
    }
}

fn name_form(
    u: &Ui,
    title: String,
    ok: String,
    name: &str,
    taken: bool,
    typed: impl Fn(&mut Wizard, String) + Clone + 'static,
    apply: impl Fn(&mut Wizard) + Clone + 'static,
) -> Html {
    let valid = !name.trim().is_empty() && !taken;
    let submit = u.event(move |w| if valid { apply(w) });
    let actions = html! { <>{ cancel(u) }<button type="submit" class="primary" disabled={!valid}>{ ok }</button></> };
    html! {
        <Dialog {title} on_close={close(u)} on_submit={submit} {actions}>
            <label class="stack">{ u.t("WIZARD.NAME_IN_YOUR_OUTPUT") }
                <input type="text" autofocus=true value={name.to_string()} oninput={u.typed(typed)} />
            </label>
            if taken { <p class="bad">{ u.t("WIZARD.THAT_GROUP_ALREADY_EXISTS") }</p> }
        </Dialog>
    }
}

fn sort(u: &Ui, group: Option<&String>, direction: WizardDirection, first: &str, natural: bool) -> Html {
    let title = match group {
        Some(name) => u.f("WIZARD.AUTOMATIC_ORDER_IN_NAME", &[("name", name)]),
        None => u.f("WIZARD.AUTOMATIC_ORDER_FOR_ALL_TYPE", &[("type", &u.kind_name(u.w.kind))]),
    };
    let exists = u.w.layout.auto.iter().any(|a| a.kind == u.w.kind && a.group.as_ref() == group);
    let actions = html! { <>
        { cancel(u) }
        if exists { <button type="button" onclick={u.act(|w| w.set_sort(false))}>{ u.t("WIZARD.REMOVE_ORDER") }</button> }
        <button type="submit" class="primary">{ u.t("WIZARD.APPLY") }</button>
    </> };
    html! {
        <Dialog {title} on_close={close(u)} on_submit={u.event(|w| w.set_sort(true))} {actions}>
            <label class="stack">{ u.t("WIZARD.FIRST_NAMES_THAT_CONTAIN_IN_THIS_ORDER") }
                <input type="text" autofocus=true value={first.to_string()} placeholder={u.t("WIZARD.E_G_4K_FHD_HD")} oninput={u.typed(|w, v| {
                    if let Some(Modal::Sort(_, _, first, _)) = &mut w.modal { *first = v; }
                })} />
            </label>
            <label class="stack">{ u.t("WIZARD.THEN_BY_NAME") }
                <select onchange={u.picked(|w, v| if let Some(Modal::Sort(_, direction, ..)) = &mut w.modal {
                    *direction = match v.as_str() { "asc" => WizardDirection::Asc, "desc" => WizardDirection::Desc, _ => WizardDirection::None };
                })}>{ direction_options(u, direction) }</select>
            </label>
            <label><input type="checkbox" checked={natural} onchange={u.ticked(|w, on| {
                if let Some(Modal::Sort(.., natural)) = &mut w.modal { *natural = on; }
            })} />{ u.t("WIZARD.NUMBERS_COUNT_AS_NUMBERS") }</label>
            <p class="dim">{ u.t("WIZARD.ITEMS_YOU_PLACED_BY_HAND_STAY_ON_TOP_THE") }</p>
        </Dialog>
    }
}

fn edit_rule(at: usize, edit: impl Fn(&mut ConfigSortRuleDto, String) + Clone + 'static) -> impl Fn(&mut Wizard, String) + Clone + 'static {
    move |w, value| {
        if let Some(rule) = w.modal.as_mut().and_then(|m| if let Modal::Rules(rules) = m { rules.get_mut(at) } else { None }) {
            edit(rule, value);
        }
    }
}

const FIELDS: [ItemField; 7] =
    [ItemField::Group, ItemField::Name, ItemField::Title, ItemField::Caption, ItemField::Genre, ItemField::Url, ItemField::Input];

fn sort_rules(u: &Ui, rules: &[ConfigSortRuleDto]) -> Html {
    let count = rules.len();
    let bad = rules.iter().any(|r| r.filter.trim().is_empty() || r.sequence.iter().flatten().any(|p| !p.contains('!') && filter_tree::compile(p).is_err()));
    let swap = |from: usize, to: usize| {
        u.act::<MouseEvent>(move |w| if let Some(Modal::Rules(rules)) = &mut w.modal { rules.swap(from, to); })
    };
    let apply = |w: &mut Wizard| {
        if let Some(Modal::Rules(mut rules)) = w.modal.take() {
            for rule in &mut rules {
                if let Some(list) = &mut rule.sequence {
                    list.retain(|line| !line.is_empty());
                }
                if rule.sequence.as_ref().is_some_and(Vec::is_empty) {
                    rule.sequence = None;
                }
            }
            if rules != w.layout.rules {
                w.layout.rules = rules;
                w.changed = true;
            }
        }
    };
    let actions = html! { <>
        <button type="button" onclick={u.act(|w| if let Some(Modal::Rules(rules)) = &mut w.modal {
            rules.push(ConfigSortRuleDto { target: SortTarget::Channel, field: ItemField::Name, order: SortOrder::Asc, natural: false, sequence: None, filter: "Group ~ \".*\"".to_string(), t_sequence: None, t_filter: None });
        })}>{ u.t("WIZARD.ADD_RULE_2") }</button>
        <span class="grow"></span>{ cancel(u) }<button type="button" class="primary" disabled={bad} onclick={u.act(apply)}>{ u.t("WIZARD.APPLY") }</button>
    </> };
    let one = |(at, rule): (usize, &ConfigSortRuleDto)| html! {
        <fieldset>
            <legend>{ u.f("WIZARD.RULE_N", &[("n", &(at + 1))]) }</legend>
            <div class="bar">
                <select aria-label={u.t("WIZARD.WHAT")} onchange={u.picked(edit_rule(at, |r, v| {
                    r.target = if v == "group" { SortTarget::Group } else { SortTarget::Channel };
                    if r.target == SortTarget::Group { r.field = ItemField::Group; }
                }))}>
                    <option value="group" selected={rule.target == SortTarget::Group}>{ u.t("WIZARD.ORDER_OF_THE_GROUPS") }</option>
                    <option value="channel" selected={rule.target == SortTarget::Channel}>{ u.t("WIZARD.ORDER_OF_THE_ITEMS") }</option>
                </select>
                { u.t("WIZARD.BY") }
                <select aria-label={u.t("WIZARD.FIELD")} onchange={u.picked(edit_rule(at, |r, v| {
                    if let Some(field) = FIELDS.into_iter().find(|f| f.to_string() == v) { r.field = field; }
                }))}>
                    { for FIELDS.into_iter().filter(|f| *f == rule.field || (rule.target == SortTarget::Channel || matches!(f, ItemField::Group | ItemField::Name | ItemField::Title | ItemField::Caption)))
                        .map(|f| html! { <option value={f.to_string()} selected={f == rule.field}>{ f.to_string() }</option> }) }
                </select>
                <select aria-label={u.t("WIZARD.DIRECTION")} onchange={u.picked(edit_rule(at, |r, v| {
                    r.order = match v.as_str() { "asc" => SortOrder::Asc, "desc" => SortOrder::Desc, _ => SortOrder::None };
                }))}>
                    { direction_options(u, match rule.order { SortOrder::Asc => WizardDirection::Asc, SortOrder::Desc => WizardDirection::Desc, SortOrder::None => WizardDirection::None }) }
                </select>
                <label><input type="checkbox" checked={rule.natural} onchange={u.ticked(move |w, on| {
                    if let Some(rule) = w.modal.as_mut().and_then(|m| if let Modal::Rules(rules) = m { rules.get_mut(at) } else { None }) {
                        rule.natural = on;
                    }
                })} />{ u.t("WIZARD.NUMBERS_COUNT_AS_NUMBERS") }</label>
                <span class="grow"></span>
                <button type="button" class="ghost" disabled={at == 0} aria-label={u.t("WIZARD.MOVE_RULE_UP")} onclick={swap(at, at.saturating_sub(1))}>{ "↑" }</button>
                <button type="button" class="ghost" disabled={at + 1 >= count} aria-label={u.t("WIZARD.MOVE_RULE_DOWN")} onclick={swap(at, at + 1)}>{ "↓" }</button>
                <button type="button" class="ghost" aria-label={u.t("WIZARD.REMOVE_RULE")} onclick={u.act(move |w| if let Some(Modal::Rules(rules)) = &mut w.modal { rules.remove(at); })}>{ "✕" }</button>
            </div>
            <label class="stack">{ u.t("WIZARD.ONLY_FOR_ITEMS_WHERE_FILTER_TEXT") }
                <input type="text" spellcheck="false" value={rule.filter.clone()} oninput={u.typed(edit_rule(at, |r, v| r.filter = v))} />
            </label>
            <label class="stack">{ u.t("WIZARD.THESE_COME_FIRST_IN_THIS_ORDER_ONE_REGEX") }
                <textarea rows="3" spellcheck="false" value={rule.sequence.clone().unwrap_or_default().join("\n")} oninput={u.typed(edit_rule(at, |r, v| {
                    r.sequence = (!v.is_empty()).then(|| v.split('\n').map(str::to_string).collect());
                }))} />
            </label>
        </fieldset>
    };
    html! {
        <Dialog title={u.t("WIZARD.OTHER_SORT_RULES_2")} wide=true on_close={close(u)} {actions}>
            <p class="dim">{ u.t("WIZARD.SORT_RULES_OF_THE_TARGET_THAT_THE_WIZARD") }</p>
            { for rules.iter().enumerate().map(one) }
            if rules.is_empty() { <p class="empty">{ u.t("WIZARD.THERE_ARE_NONE") }</p> }
        </Dialog>
    }
}

fn script_form(u: &Ui, script: &WizardScriptDto, choice: ScriptChoice) -> Html {
    let option = |value: ScriptChoice, title: String, hint: String, on: bool| html! {
        <label class={classes!("opt", (!on).then_some("off"))}>
            <input type="radio" name="tp-wiz-script" checked={value == choice} disabled={!on} onchange={u.act(move |w| {
                if let Some(Modal::Script(_, choice)) = &mut w.modal { *choice = value; }
            })} />
            <span><b>{ title }</b><small>{ hint }</small></span>
        </label>
    };
    let id = script.id.clone();
    let apply = u.link.batch_callback(move |_: MouseEvent| match choice {
        ScriptChoice::Convert => Some(Msg::Convert(id.clone())),
        _ => Some(Msg::Do(Box::new(Wizard::apply_script))),
    });
    let actions = html! { <>{ cancel(u) }<button type="button" class="primary" onclick={apply}>{ u.t("WIZARD.APPLY") }</button></> };
    let read_only = choice != ScriptChoice::Text;
    html! {
        <Dialog title={u.f("WIZARD.MAPPING_SCRIPT_NAME", &[("name", &script.id)])} wide=true on_close={close(u)} {actions}>
            { option(ScriptChoice::Keep, u.t("WIZARD.KEEP_AND_ADJUST"), u.t("WIZARD.THE_SCRIPT_STAYS_YOUR_CHANGES_ARE_APPLIED"), true) }
            { option(ScriptChoice::Convert, u.t("WIZARD.CONVERT_TO_OWN_GROUPS"),
                if script.only_groups { u.t("WIZARD.PROVIDER_GROUPS_THAT_GO_OVER_AS_A_WHOLE") }
                else { u.t("WIZARD.NOT_POSSIBLE_THIS_SCRIPT_DOES_MORE_THAN") }, script.only_groups) }
            { option(ScriptChoice::Text, u.t("WIZARD.EDIT_AS_TEXT"), u.t("WIZARD.FOR_THOSE_WHO_KNOW_THE_SCRIPT_LANGUAGE"), true) }
            if !script.used_by.is_empty() && choice != ScriptChoice::Keep {
                <p class="warnt">{ if choice == ScriptChoice::Text {
                    u.f("WIZARD.ALSO_USED_BY_NAMES_THEY_CHANGE_TOO", &[("names", &script.used_by.join(", "))])
                } else {
                    u.f("WIZARD.ALSO_USED_BY_NAMES_THEY_KEEP_THE_SCRIPT", &[("names", &script.used_by.join(", "))])
                } }</p>
            }
            { for script.mappers.iter().enumerate().map(|(i, m)| html! {
                <label class="stack">{ u.f("WIZARD.FOR_ITEMS_WHERE_FILTER", &[("filter", &m.filter)]) }
                    <textarea rows="8" spellcheck="false" readonly={read_only} value={m.script.clone()} oninput={u.typed(move |w, v| {
                        if let Some(Modal::Script(script, _)) = &mut w.modal { script.mappers[i].script = v; }
                    })} />
                </label>
            }) }
        </Dialog>
    }
}

fn save(u: &Ui) -> Html {
    let w = u.w;
    let users = w.users();
    let same = w.reads_back();
    let name_problem = w.name_problem();
    let ready = same && name_problem.is_none() && !w.saving && matches!(w.result, Some(Ok(_)));
    let actions = html! { <>
        { cancel(u) }
        <button type="submit" class="primary" disabled={!ready}>{ if w.saving { u.t("WIZARD.SAVING") } else { u.t("WIZARD.SAVE_2") } }</button>
    </> };
    let submit = u.link.batch_callback(move |()| ready.then_some(Msg::Save));
    let scope = |all: bool, title: String, hint: String| html! {
        <label class="opt">
            <input type="radio" name="tp-wiz-scope" checked={w.scope_all == all} onchange={u.act(move |w| w.scope_all = all)} />
            <span><b>{ title }</b><small>{ hint }</small></span>
        </label>
    };
    let shared = w.request.target.as_ref().filter(|_| w.old.is_some() && users.len() > 1);
    html! {
        <Dialog title={if w.name.trim().is_empty() { u.t("WIZARD.SAVE_FILTER") } else { u.f("WIZARD.SAVE_NAME", &[("name", &w.name.trim())]) }} wide=true
            on_close={close(u)} on_submit={submit} {actions}>
            if w.old.is_none() || name_problem.is_some() {
                <label class="stack">{ u.t("WIZARD.NAME_OF_THE_FILTER") }
                    <input type="text" autofocus={w.name.is_empty()} spellcheck="false" value={w.name.clone()} placeholder={u.t("WIZARD.E_G_MY_TV")} oninput={u.typed(|w, v| { w.name = v; w.changed = true; })} />
                </label>
            }
            if let Some(problem) = name_problem { <p class="bad" role="status">{ u.t(problem) }</p> }
            if let Some(target) = shared {
                <fieldset>
                    <legend>{ u.f("WIZARD.N_TARGETS_USE_THIS_FILTER_WHERE_SHOULD_THIS", &[("n", &users.len())]) }</legend>
                    { scope(false, u.f("WIZARD.ONLY_TARGET_NAME", &[("name", target)]), u.f("WIZARD.MAKES_A_COPY_WITH_ITS_OWN_NAME_NAMES_KEEP", &[("names", &users.iter().filter(|n| *n != target).cloned().collect::<Vec<_>>().join(", "))])) }
                    { scope(true, u.t("WIZARD.EVERYWHERE"), users.join(", ")) }
                </fieldset>
            } else if users.len() > 1 {
                <p>{ u.f("WIZARD.THIS_COUNTS_FOR_NAMES", &[("names", &users.join(", "))]) }</p>
            }
            if w.target.is_none() && !(w.layout.auto.is_empty() && w.layout.also.is_empty() && w.layout.rules.is_empty()) {
                <p class="bad" role="status">{ u.t("WIZARD.WITHOUT_A_TARGET_SORTING_IS_NOT_SAVED") }</p>
            }
            if !same { <p class="bad" role="alert">{ u.t("WIZARD.THE_NEW_TEXT_DOES_NOT_READ_BACK_AS_THE_SAME") }</p> }
            { match &w.result {
                _ if name_problem.is_some() => Html::default(),
                None => html! { <p class="dim" role="status">{ u.t("WIZARD.CHECKING_WHAT_CHANGES") }</p> },
                Some(Err(err)) => html! { <p class="bad" role="alert">{ err }</p> },
                Some(Ok(result)) => outcome(u, result),
            } }
        </Dialog>
    }
}

fn outcome(u: &Ui, result: &WizardSaveResultDto) -> Html {
    let some = |count: u32, names: &[String]| {
        if names.is_empty() {
            return String::new();
        }
        let more = if count as usize > names.len().min(4) { "…" } else { "" };
        format!(": {}{more}", names.iter().take(4).cloned().collect::<Vec<_>>().join(", "))
    };
    html! { <>
        <div class="res">
            <p><b class="plus">{ format!("+{}", number(result.added)) }</b>{ " " }{ u.t("WIZARD.ITEMS_ADDED") }{ some(result.added, &result.added_names) }</p>
            <p><b class="minus">{ format!("−{}", number(result.removed)) }</b>{ " " }{ u.t("WIZARD.ITEMS_REMOVED") }{ some(result.removed, &result.removed_names) }</p>
        </div>
        <p class="okt">{ u.t("WIZARD.CHECKED_READING_THE_NEW_TEXT_BACK_GIVES_THE") }</p>
        if u.w.request.inline { <p>{ u.f("WIZARD.THE_FILTER_MOVES_OUT_OF_THE_TARGET_AND", &[("name", &result.name)]) }</p> }
        <details open=true>
            <summary>{ u.t("WIZARD.WHAT_CHANGES_IN_THE_FILES") }</summary>
            if result.files.is_empty() { <p class="dim">{ u.t("WIZARD.NOTHING_CHANGES") }</p> }
            { for result.files.iter().map(|file| html! { <>
                <h3>{ &file.file }</h3>
                <pre class="diff" tabindex="0">{ for file.lines.iter().map(|line| html! {
                    <span class={if line.starts_with('+') { "add" } else if line.starts_with('-') { "del" } else { "" }}>{ line }{ "\n" }</span>
                }) }</pre>
            </> }) }
        </details>
        <p class="dim">{ u.t("WIZARD.NOTHING_ELSE_IN_THE_FILES_CHANGES_THE") }</p>
    </> }
}
