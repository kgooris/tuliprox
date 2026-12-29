//! The filter wizard: one filter as four tabs that follow the data (input, type, group, item).
//! The filter text and the tabs are translated into each other; `state.rs` holds both.

mod items;
mod layout_edit;
mod modal;
mod save;
mod state;
mod tabs;

pub use state::FilterRequest;

use crate::{
    hooks::{use_service_context, Services},
    i18n::{use_translation, YewI18n},
};
use gloo_timers::callback::Timeout;
use shared::foundation::filter_tree::PatternOp;
use shared::model::{
    WizardConvertDto, WizardConvertRequestDto, WizardDraftDto, WizardGroupDto, WizardKind, WizardOpenDto,
    WizardOpenRequestDto, WizardOverviewDto, WizardPreviewDto, WizardPreviewRequestDto, WizardSaveDto,
    WizardSaveResultDto,
};
use state::{Modal, Wizard};
use std::{fmt::Display, rc::Rc};
use web_sys::{HtmlInputElement, HtmlSelectElement, HtmlTextAreaElement};
use yew::{html::Scope, prelude::*};

/// While somebody types or ticks one thing after the other.
const DELAY_MS: u32 = 250;
/// A change that is on the screen already is only checked.
const CHECK_DELAY_MS: u32 = 800;

/// Marks a text that is translated when it is shown.
pub(super) const fn k(key: &str) -> &str { key }

pub type Edit = Box<dyn FnOnce(&mut Wizard)>;

pub enum Msg {
    Do(Edit),
    Opened(u32, Result<WizardOpenDto, String>),
    Groups(u32, Result<Vec<WizardGroupDto>, String>),
    Ask,
    Preview(u32, Result<WizardPreviewDto, String>),
    DryRun,
    Checked(u32, Result<WizardSaveResultDto, String>),
    Convert(String),
    Converted(String, Result<WizardConvertDto, String>),
    Save,
    Saved(Result<WizardSaveResultDto, String>),
    Leave,
    DragEnd,
}

#[derive(Properties, Clone, PartialEq)]
struct InnerProps {
    overview: Rc<WizardOverviewDto>,
    request: FilterRequest,
    on_close: Callback<Option<String>>,
    services: Rc<Services>,
    translate: YewI18n,
}

struct Inner {
    w: Wizard,
    /// counts the times the target was changed, so that late answers are recognized
    opening: u32,
    asked: Option<WizardPreviewRequestDto>,
    ask_no: u32,
    ask_timer: Option<Timeout>,
    /// an answer that came while something was dragged; the places on the screen stay as they are
    held: Option<WizardPreviewDto>,
    checked: Option<WizardDraftDto>,
    check_no: u32,
    check_timer: Option<Timeout>,
}

/// What the parts of the screen need: the state, the texts and a way to change something.
pub struct Ui<'a> {
    pub w: &'a Wizard,
    link: &'a Scope<Inner>,
    translate: &'a YewI18n,
}

impl Ui<'_> {
    pub fn t(&self, key: &str) -> String {
        if key.starts_with("WIZARD.") { self.translate.t(key) } else { key.to_string() }
    }

    pub fn f(&self, key: &str, values: &[(&str, &dyn Display)]) -> String {
        values.iter().fold(self.t(key), |text, (name, value)| text.replace(&format!("{{{name}}}"), &value.to_string()))
    }

    pub fn act<E: 'static>(&self, edit: impl Fn(&mut Wizard) + Clone + 'static) -> Callback<E> {
        self.link.callback(move |_: E| {
            let edit = edit.clone();
            Msg::Do(Box::new(move |w| edit(w)))
        })
    }

    /// For text fields, on every key.
    pub fn typed(&self, edit: impl Fn(&mut Wizard, String) + Clone + 'static) -> Callback<InputEvent> {
        self.link.callback(move |e: InputEvent| {
            let target = e.target();
            let value = target
                .as_ref()
                .and_then(|t| wasm_bindgen::JsCast::dyn_ref::<HtmlTextAreaElement>(t).map(HtmlTextAreaElement::value))
                .unwrap_or_else(|| e.target_unchecked_into::<HtmlInputElement>().value());
            let edit = edit.clone();
            Msg::Do(Box::new(move |w| edit(w, value)))
        })
    }

    pub fn ticked(&self, edit: impl Fn(&mut Wizard, bool) + Clone + 'static) -> Callback<Event> {
        self.link.callback(move |e: Event| {
            let on = e.target_unchecked_into::<HtmlInputElement>().checked();
            let edit = edit.clone();
            Msg::Do(Box::new(move |w| edit(w, on)))
        })
    }

    pub fn picked(&self, edit: impl Fn(&mut Wizard, String) + Clone + 'static) -> Callback<Event> {
        self.link.callback(move |e: Event| {
            let value = e.target_unchecked_into::<HtmlSelectElement>().value();
            let edit = edit.clone();
            Msg::Do(Box::new(move |w| edit(w, value)))
        })
    }

    pub fn event(&self, edit: impl Fn(&mut Wizard) + Clone + 'static) -> Callback<()> { self.act::<()>(edit) }

    pub fn send<E: 'static>(&self, msg: impl Fn() -> Msg + 'static) -> Callback<E> { self.link.callback(move |_: E| msg()) }

    pub fn kind_name(&self, kind: WizardKind) -> String {
        match kind {
            WizardKind::Live => self.t("WIZARD.LIVE_CHANNELS"),
            WizardKind::Vod => self.t("WIZARD.MOVIES"),
            WizardKind::Series => self.t("WIZARD.SERIES"),
        }
    }

    pub fn op_name(&self, op: PatternOp) -> String {
        match op {
            PatternOp::Starts => self.t("WIZARD.STARTS_WITH"),
            PatternOp::Contains => self.t("WIZARD.CONTAINS"),
            PatternOp::Ends => self.t("WIZARD.ENDS_WITH"),
            PatternOp::Is => self.t("WIZARD.IS"),
            PatternOp::Regex => self.t("WIZARD.MATCHES_REGEX"),
        }
    }

    pub fn op_options(&self, selected: PatternOp) -> Html {
        PatternOp::ALL
            .into_iter()
            .enumerate()
            .map(|(i, op)| html! { <option value={i.to_string()} selected={op == selected}>{ self.op_name(op) }</option> })
            .collect()
    }

    pub fn counts(&self, live: u32, vod: u32, series: u32) -> String {
        let parts: Vec<String> = [(WizardKind::Live, live), (WizardKind::Vod, vod), (WizardKind::Series, series)]
            .into_iter()
            .filter(|(_, n)| *n > 0)
            .map(|(kind, n)| format!("{} {}", self.kind_name(kind), number(n)))
            .collect();
        if parts.is_empty() { self.t("WIZARD.NOTHING") } else { parts.join(" · ") }
    }

    /// Which target the groups and the order are shown for.
    pub fn target_select(&self) -> Html {
        let w = self.w;
        let users = w.users();
        let free = users.is_empty();
        let names: Vec<String> = if !free { users } else { w.overview.targets.iter().map(|t| t.name.clone()).collect() };
        html! {
            <select aria-label={self.t("WIZARD.TARGET")} onchange={self.picked(|w, v| w.show_target((!v.is_empty()).then_some(v)))}>
                if free { <option value="" selected={w.target.is_none()}>{ self.t("WIZARD.NO_TARGET_YET") }</option> }
                { for names.into_iter().map(|n| html! { <option value={n.clone()} selected={w.target.as_ref() == Some(&n)}>{ n.clone() }</option> }) }
            </select>
        }
    }
}

/// The choice of `op_options`.
pub fn op_at(value: &str) -> PatternOp {
    value.parse::<usize>().ok().and_then(|i| PatternOp::ALL.get(i).copied()).unwrap_or(PatternOp::Starts)
}

/// 12345 as 12,345
pub fn number(n: u32) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

impl Inner {
    fn open(&mut self, ctx: &Context<Self>) {
        self.opening += 1;
        let no = self.opening;
        let request = WizardOpenRequestDto { name: self.w.old.clone(), target: self.w.target.clone() };
        let (services, wanted) = (ctx.props().services.clone(), request.clone());
        ctx.link().send_future(async move {
            Msg::Opened(no, services.playlist.wizard_open(wanted).await.map_err(|e| e.to_string()))
        });
        let services = ctx.props().services.clone();
        ctx.link().send_future(async move {
            Msg::Groups(no, services.playlist.wizard_groups(request).await.map_err(|e| e.to_string()))
        });
    }

    /// After every change: ask again what the filter gives, and what a save would do.
    fn follow(&mut self, ctx: &Context<Self>) {
        if !self.w.loaded {
            return;
        }
        if self.w.unreadable.is_none() {
            let request = self.w.preview_request();
            let same = |asked: &WizardPreviewRequestDto| {
                WizardPreviewRequestDto { open_own: request.open_own.clone(), open_provider: request.open_provider.clone(), ..asked.clone() } == request
            };
            let only_opened = self.asked.as_ref().is_some_and(same);
            let known = only_opened && self.asked.as_ref().is_some_and(|asked| self.w.has_items_for(&request, asked));
            let shown = std::mem::take(&mut self.w.shown_already);
            if !known {
                let typed = self.asked.as_ref().is_some_and(|a| {
                    a.draft != request.draft || a.search_own != request.search_own || a.search_provider != request.search_provider
                });
                let delay = if shown { CHECK_DELAY_MS } else if typed { DELAY_MS } else { 0 };
                self.asked = Some(request);
                self.held = None;
                self.ask_no += 1;
                self.w.waiting = true;
                let link = ctx.link().clone();
                self.ask_timer = Some(Timeout::new(delay, move || link.send_message(Msg::Ask)));
            }
        }
        if self.w.modal == Some(Modal::Save) {
            let draft = self.w.save_draft();
            if self.checked.as_ref() != Some(&draft) {
                self.checked = Some(draft);
                self.check_no += 1;
                self.w.result = None;
                let link = ctx.link().clone();
                self.check_timer = Some(Timeout::new(DELAY_MS, move || link.send_message(Msg::DryRun)));
            }
        } else {
            self.checked = None;
        }
    }
}

impl Component for Inner {
    type Message = Msg;
    type Properties = InnerProps;

    fn create(ctx: &Context<Self>) -> Self {
        let mut inner = Self {
            w: Wizard::new(ctx.props().overview.clone(), ctx.props().request.clone()),
            opening: 0,
            asked: None,
            ask_no: 0,
            ask_timer: None,
            held: None,
            checked: None,
            check_no: 0,
            check_timer: None,
        };
        inner.open(ctx);
        inner
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Msg) -> bool {
        let services = ctx.props().services.clone();
        match msg {
            Msg::Do(edit) => {
                let target = self.w.target.clone();
                self.w.notice = None;
                edit(&mut self.w);
                if self.w.target != target {
                    self.held = None;
                    self.open(ctx);
                }
            }
            Msg::DragEnd => {
                self.w.dragged.take();
                match self.held.take() {
                    Some(preview) => self.w.previewed(preview),
                    None => return false,
                }
            }
            Msg::Opened(no, result) if no == self.opening => match result {
                Ok(open) => {
                    self.w.opened(open);
                    self.asked = None;
                }
                Err(err) => self.w.problem = Some(err),
            },
            Msg::Groups(no, result) if no == self.opening => match result {
                Ok(groups) => self.w.set_groups(groups),
                Err(err) => self.w.problem = Some(err),
            },
            Msg::Ask => {
                if let Some(request) = self.asked.clone() {
                    let no = self.ask_no;
                    ctx.link().send_future(async move {
                        Msg::Preview(no, services.playlist.wizard_preview(request).await.map_err(|e| e.to_string()))
                    });
                }
                return false;
            }
            Msg::Preview(no, result) if no == self.ask_no => {
                self.w.waiting = false;
                match result {
                    Ok(preview) if self.w.dragged.borrow().is_some() => {
                        self.held = Some(preview);
                        return false;
                    }
                    Ok(preview) => self.w.previewed(preview),
                    Err(err) => self.w.problem = Some(err),
                }
            }
            Msg::DryRun => {
                if let Some(draft) = self.checked.clone() {
                    let no = self.check_no;
                    let save = WizardSaveDto { revision: self.w.overview.revision.clone(), draft, dry_run: true };
                    ctx.link().send_future(async move {
                        Msg::Checked(no, services.playlist.wizard_save(save).await.map_err(|e| e.to_string()))
                    });
                }
                return false;
            }
            Msg::Checked(no, result) if no == self.check_no => self.w.result = Some(result),
            Msg::Convert(script) => {
                let request = WizardConvertRequestDto { draft: self.w.draft(), script: script.clone() };
                ctx.link().send_future(async move {
                    Msg::Converted(script, services.playlist.wizard_convert(request).await.map_err(|e| e.to_string()))
                });
                return false;
            }
            Msg::Converted(script, result) => self.w.converted(script, result),
            Msg::Save => {
                if self.w.saving {
                    return false;
                }
                self.w.saving = true;
                let save =
                    WizardSaveDto { revision: self.w.overview.revision.clone(), draft: self.w.save_draft(), dry_run: false };
                ctx.link().send_future(async move {
                    services.event.set_config_change_message_blocked(true);
                    let result = services.playlist.wizard_save(save).await;
                    services.event.set_config_change_message_blocked(false);
                    Msg::Saved(result.map_err(|e| e.to_string()))
                });
            }
            Msg::Saved(result) => {
                self.w.saving = false;
                match result {
                    Ok(saved) => {
                        ctx.props().on_close.emit(Some(saved.name));
                        return false;
                    }
                    Err(err) => self.w.result = Some(Err(err)),
                }
            }
            Msg::Leave => {
                if self.w.changed && self.w.modal != Some(Modal::Leave) {
                    self.w.modal = Some(Modal::Leave);
                } else {
                    ctx.props().on_close.emit(None);
                    return false;
                }
            }
            // an answer to an older question
            Msg::Opened(..) | Msg::Groups(..) | Msg::Preview(..) | Msg::Checked(..) => return false,
        }
        self.follow(ctx);
        true
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let u = Ui { w: &self.w, link: ctx.link(), translate: &ctx.props().translate };
        html! {
            <div class="tp__wiz">
                { header(&u) }
                { messages(&u) }
                { tab_cards(&u) }
                <div role="tabpanel" id="tp-wiz-panel" aria-labelledby={format!("tp-wiz-tab{}", self.w.tab)} class="panel">
                    if let Some(err) = &self.w.unreadable {
                        <div class="card pad form">
                            <h2>{ u.t("WIZARD.THE_TABS_CAN_T_SHOW_THIS_FILTER") }</h2>
                            <p class="bad">{ err }</p>
                            <p>{ u.t("WIZARD.IT_KEEPS_WORKING_AS_IT_IS_YOU_CAN_CHANGE_IT") }</p>
                        </div>
                    } else {
                        { match self.w.tab {
                            0 => tabs::input(&u),
                            1 => tabs::kind(&u),
                            2 => tabs::group(&u),
                            _ => items::items(&u),
                        } }
                    }
                </div>
                { steps(&u) }
                { raw_text(&u) }
                { save::modals(&u) }
            </div>
        }
    }
}

/// What a column is for.
fn intro(title: &str, text: &str, sum: &str, below: &str) -> Html {
    html! {
        <div class="intro">
            <div class="grow"><h2>{ title }</h2><p class="dim">{ text }</p></div>
            <div class="sum"><b>{ sum }</b><small class="dim">{ below }</small></div>
        </div>
    }
}

fn header(u: &Ui) -> Html {
    let w = u.w;
    let users = w.users();
    let back = match (&w.request.target, w.request.from_sources) {
        (Some(target), true) => u.f("WIZARD.TARGET_NAME", &[("name", target)]),
        _ => u.t("WIZARD.TEMPLATES"),
    };
    let total = w.preview.as_ref().map(|p| (p.live + p.vod + p.series, u.counts(p.live, p.vod, p.series)));
    html! {
        <div class="bar">
            <button type="button" onclick={u.send(|| Msg::Leave)}>{ back }</button>
            <label class="nm">{ u.t("WIZARD.NAME") }
                <input type="text" size="18" spellcheck="false" value={w.name.clone()} placeholder={u.t("WIZARD.E_G_MY_TV")}
                    oninput={u.typed(|w, v| { w.name = v; w.changed = true; })} />
            </label>
            if !users.is_empty() {
                <span class="dim">{ u.t("WIZARD.USED_BY") }{ " " }{ for users.iter().map(|n| html! { <span class="tag">{ n }</span> }) }</span>
            }
            if w.request.inline { <span class="tag">{ u.t("WIZARD.WAS_WRITTEN_IN_THE_TARGET") }</span> }
            if users.len() > 1 && !w.changed && !w.request.from_sources {
                <label class="nm">{ u.t("WIZARD.SHOWN_FOR") }{ u.target_select() }</label>
            }
            <div class="status">
            <span class={classes!("total", w.waiting.then_some("waiting"))} role="status">
                if let Some((total, text)) = total {
                    <b>{ number(total) }</b>{ format!(" {} · {text}", u.t("WIZARD.ITEMS")) }
                } else {
                    { u.t("WIZARD.COUNTING") }
                }
            </span>
            if w.changed { <span class="warnt">{ u.t("WIZARD.UNSAVED") }</span> }
            { save_button(u) }
            </div>
        </div>
    }
}

fn save_button(u: &Ui) -> Html {
    html! {
        <button type="button" class="primary save" disabled={!u.w.can_save()} onclick={u.act(|w| w.modal = Some(Modal::Save))}>
            { u.t("WIZARD.SAVE") }
        </button>
    }
}

fn messages(u: &Ui) -> Html {
    let w = u.w;
    let target = w.target_dto();
    html! { <>
        if let Some(problem) = &w.problem {
            <div class="note alarm" role="alert">
                <span class="grow">{ u.t(problem) }</span>
                <button type="button" class="small" onclick={u.act(|w| w.problem = None)}>{ u.t("WIZARD.CLOSE") }</button>
            </div>
        }
        if let Some(notice) = &w.notice { <div class="note" role="status">{ u.t(notice) }</div> }
        if !w.tree.refs.is_empty() && w.unreadable.is_none() {
            <div class="note">
                { u.t("WIZARD.ALSO_INCLUDES_THE_FILTER") }
                { for w.tree.refs.iter().map(|r| {
                    let name = r.clone();
                    html! {
                        <span class="chip"><b>{ r }</b>
                            <button type="button" class="ghost" aria-label={u.f("WIZARD.STOP_INCLUDING_NAME", &[("name", r)])}
                                onclick={u.act(move |w| { w.tree.refs.retain(|x| *x != name); w.touch(); })}>{ "✕" }</button>
                        </span>
                    }
                }) }
                <span class="dim">{ u.t("WIZARD.CHANGE_IT_IN_ITS_OWN_SCREEN_HERE_YOU_SEE") }</span>
            </div>
        }
        if w.unlinked { <div class="note">{ u.t("WIZARD.THIS_TARGET_DOES_NOT_HAVE_THE_GROUPS_YET") }</div> }
        if target.is_some_and(|t| t.changed_names) {
            <div class="note">{ u.t("WIZARD.THIS_TARGET_CHANGES_NAMES_BEFORE_THE_FILTER") }</div>
        }
        if target.is_some_and(|t| t.output_filter) {
            <div class="note">{ u.t("WIZARD.AN_OUTPUT_OF_THIS_TARGET_HAS_A_FILTER_OF") }</div>
        }
        if let Some(target) = target.filter(|t| !t.not_shown.is_empty()) {
            <div class="note">
                { u.t("WIZARD.THE_COUNTS_LEAVE_OUT") }
                { for target.not_shown.iter().map(|step| html! {
                    <span class="tag">{ u.t(&format!("WIZARD.STEP_{}", step.as_str().to_uppercase())) }</span>
                }) }
            </div>
        }
    </> }
}

/// The four steps as cards. A new filter opens them one by one.
fn tab_cards(u: &Ui) -> Html {
    let w = u.w;
    let titles = [u.t("WIZARD.INPUT"), u.t("WIZARD.TYPE"), u.t("WIZARD.GROUP"), u.t("WIZARD.CHANNELS_AND_ORDER")];
    let last = w.step;
    let onkeydown = u.link.batch_callback(move |e: KeyboardEvent| {
        let by: isize = match e.key().as_str() {
            "ArrowRight" => 1,
            "ArrowLeft" => -1,
            _ => return None,
        };
        e.prevent_default();
        Some(Msg::Do(Box::new(move |w: &mut Wizard| {
            if let Some(to) = w.tab.checked_add_signed(by).filter(|to| *to <= last) {
                w.go_to(to);
                focus(&format!("tp-wiz-tab{to}"));
            }
        })))
    });
    let cards = titles.into_iter().enumerate().map(|(i, title)| {
        let current = w.tab == i;
        let locked = i > w.step || w.unreadable.is_some();
        let done = w.is_new() && i < w.step && !current;
        let hint = if i > w.step { u.t("WIZARD.COMES_NEXT") } else { tab_hint(u, i) };
        html! {
            <button type="button" role="tab" id={format!("tp-wiz-tab{i}")} aria-controls="tp-wiz-panel"
                class={classes!(done.then_some("done"))} aria-selected={current.to_string()}
                tabindex={if current { "0" } else { "-1" }} disabled={locked} onclick={u.act(move |w| w.go_to(i))}>
                <span class="no" aria-hidden="true">{ if done { "✓".to_string() } else { (i + 1).to_string() } }</span>
                <span class="tt">{ title }</span>
                <small>{ hint }</small>
            </button>
        }
    });
    html! { <div class="tabs" role="tablist" aria-label={u.t("WIZARD.STEPS")} {onkeydown}>{ for cards }</div> }
}

fn focus(id: &str) {
    if let Some(element) = gloo_utils::document().get_element_by_id(id) {
        let _ = wasm_bindgen::JsCast::unchecked_into::<web_sys::HtmlElement>(element).focus();
    }
}

fn tab_hint(u: &Ui, tab: usize) -> String {
    let w = u.w;
    if w.unreadable.is_some() {
        return String::new();
    }
    match tab {
        0 => {
            let names = w.tree.input_names();
            match names.as_slice() {
                _ if w.tree.all_inputs() => u.t("WIZARD.ALL_INPUTS"),
                [] => u.t("WIZARD.NONE"),
                [one] => one.clone(),
                many => u.f("WIZARD.N_INPUTS", &[("n", &many.len())]),
            }
        }
        1 => {
            if w.tree.cells.is_empty() {
                return u.t("WIZARD.NONE");
            }
            if w.tree.cells.keys().any(|key| key.kind.is_none()) {
                return u.t("WIZARD.ALL_TYPES");
            }
            let kinds = WizardKind::ALL.into_iter().filter(|k| w.tree.cells.keys().any(|key| key.kind == Some(*k)));
            kinds.map(|kind| u.kind_name(kind)).collect::<Vec<_>>().join(", ")
        }
        2 => {
            if w.groups.is_none() {
                return "…".to_string();
            }
            match w.chosen_groups() {
                1 => u.t("WIZARD.1_GROUP"),
                n => u.f("WIZARD.N_GROUPS", &[("n", &number(u32::try_from(n).unwrap_or(u32::MAX)))]),
            }
        }
        _ if w.layout.is_empty() => u.t("WIZARD.PROVIDER_ORDER"),
        _ => u.t("WIZARD.OWN_GROUPS_ORDER"),
    }
}

/// Back and Next of a new filter.
fn steps(u: &Ui) -> Html {
    let w = u.w;
    if !w.is_new() || w.unreadable.is_some() {
        return Html::default();
    }
    let hint = match w.tab {
        0 => u.t("WIZARD.WHICH_SOURCES_DO_YOU_WANT_TO_USE"),
        1 => u.t("WIZARD.WHAT_DO_YOU_WANT_FROM_THEM"),
        2 if w.nothing() => u.t("WIZARD.TICK_AT_LEAST_ONE_GROUP_OR_CHOOSE_ALL_GROUPS"),
        2 => u.t("WIZARD.YOU_CAN_CHANGE_THIS_LATER_TOO"),
        _ if w.nothing() => u.t("WIZARD.NOTHING_IS_CHOSEN_ANY_MORE_GO_BACK_AND_TICK"),
        _ => u.t("WIZARD.UNTICK_WHAT_YOU_DON_T_WANT_AND_PUT_THE_REST"),
    };
    let can_next = !w.tree.cells.is_empty() && (w.tab < 2 || !w.nothing());
    html! {
        <div class="bar foot">
            <button type="button" disabled={w.tab == 0} onclick={u.act(|w| w.go_to(w.tab.saturating_sub(1)))}>{ u.t("WIZARD.BACK") }</button>
            <span class="grow dim">{ hint }</span>
            if w.tab < 3 {
                <button type="button" class="primary" disabled={!can_next}
                    onclick={u.act(|w| { w.go_to(w.tab + 1); w.step = w.step.max(w.tab); })}>{ u.t("WIZARD.NEXT") }</button>
            } else {
                { save_button(u) }
            }
        </div>
    }
}

fn raw_text(u: &Ui) -> Html {
    let w = u.w;
    let state = if w.text != w.original_text { u.t("WIZARD.WRITTEN_BY_THE_TABS") } else if w.is_new() { String::new() } else { u.t("WIZARD.EXACTLY_AS_IT_IS_IN_THE_FILE") };
    html! {
        <details class="card raw" open={w.raw_open}>
            <summary onclick={u.link.callback(|e: MouseEvent| {
                e.prevent_default();
                Msg::Do(Box::new(|w: &mut Wizard| w.raw_open = !w.raw_open))
            })}>{ u.t("WIZARD.ADVANCED_THE_FILTER_AS_TEXT") }if !state.is_empty() { <span class="dim">{ " · " }{ state }</span> }</summary>
            if w.raw_open {
                <textarea rows="7" spellcheck="false" aria-label={u.t("WIZARD.FILTER_TEXT")}
                    value={w.raw.clone().unwrap_or_else(|| w.text.clone())} oninput={u.typed(|w, v| w.raw = Some(v))} />
                <div class="bar">
                    <span class="dim grow">{ u.t("WIZARD.CHANGE_THE_TEXT_AND_READ_IT_INTO_THE_TABS") }</span>
                    <button type="button" disabled={w.raw.is_none()} onclick={u.act(|w| {
                        if let Some(text) = w.raw.take() {
                            w.changed = true;
                            w.read_text(text);
                            w.step = 3;
                            w.notice = w.unreadable.is_none().then(|| k("WIZARD.THE_TABS_NOW_SHOW_THE_TEXT").to_string());
                        }
                    })}>{ u.t("WIZARD.READ_INTO_TABS") }</button>
                </div>
            }
        </details>
    }
}

#[derive(Properties, Clone, PartialEq)]
pub struct FilterWizardProps {
    pub overview: Rc<WizardOverviewDto>,
    pub request: FilterRequest,
    /// with the name of the filter when it was saved
    pub on_close: Callback<Option<String>>,
}

#[component]
pub fn FilterWizard(props: &FilterWizardProps) -> Html {
    let services = use_service_context();
    let translate = use_translation();
    html! {
        <Inner overview={props.overview.clone()} request={props.request.clone()} on_close={props.on_close.clone()} {services} {translate} />
    }
}
