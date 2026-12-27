//! The state of the wizard: one filter as tabs, its own groups and order, and what the server says about it.

use super::{k, layout_edit};
use shared::foundation::filter_tree::{self, CellKey, Entry, FilterTree, PatternOp, Pick};
use shared::foundation::prepare_templates;
use shared::model::{
    PatternTemplate, TemplateValue, WizardAutoOrder, WizardConvertDto, WizardDirection, WizardDraftDto, WizardGroupDto, WizardItemDto, WizardKind, WizardLayout,
    WizardOpenDto, WizardOverviewDto, WizardPreviewDto, WizardPreviewRequestDto, WizardSaveResultDto, WizardScriptDto, WizardTargetDto,
};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    rc::Rc,
};

/// What the wizard is opened with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FilterRequest {
    /// an existing filter; `None` makes a new one
    pub name: Option<String>,
    pub target: Option<String>,
    /// the filter is written in the target itself
    pub inline: bool,
    /// pasted text for a new filter
    pub text: Option<String>,
    /// opened from the Sources screen
    pub from_sources: bool,
}

/// Which pattern is being changed.
#[derive(Clone, Debug, PartialEq)]
pub enum PatternAt {
    Rule(usize),
    Except(usize, usize),
    /// tab 3: entry and text rule
    Text(usize, usize),
    /// a new text rule for a group of tab 4
    NewText(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct PatternForm {
    pub at: PatternAt,
    pub op: PatternOp,
    pub value: String,
    pub field: String,
    pub not: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Modal {
    Leave,
    Pattern(PatternForm),
    NewGroup(String),
    Rename(String, String),
    /// group (or all), direction, names that come first, numbers count as numbers
    Sort(Option<String>, shared::model::WizardDirection, String, bool),
    Rules(Vec<shared::model::ConfigSortRuleDto>),
    Script(WizardScriptDto, ScriptChoice),
    Save,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptChoice {
    Keep,
    Convert,
    Text,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Dragged {
    Group(usize),
    Item { group: String, index: usize, copy: bool },
}

pub struct Wizard {
    pub overview: Rc<WizardOverviewDto>,
    pub templates: Vec<PatternTemplate>,
    pub request: FilterRequest,
    pub old: Option<String>,
    pub name: String,
    pub target: Option<String>,
    pub original_text: String,
    pub text: String,
    pub tree: FilterTree,
    /// why the text can't be shown in tabs
    pub unreadable: Option<String>,
    pub layout: WizardLayout,
    pub scripts: Vec<WizardScriptDto>,
    pub changed_scripts: Vec<WizardScriptDto>,
    pub drop_scripts: Vec<String>,
    /// own groups as they were before a script was converted
    pub before_convert: Option<WizardLayout>,
    pub changed: bool,
    pub tab: usize,
    /// the last tab that can be opened (a new filter goes step by step)
    pub step: usize,
    pub groups: Option<Rc<Vec<WizardGroupDto>>>,
    pub loaded: bool,
    pub preview: Option<WizardPreviewDto>,
    pub waiting: bool,
    pub problem: Option<String>,
    pub notice: Option<String>,
    pub modal: Option<Modal>,
    pub scope_all: bool,
    pub result: Option<Result<WizardSaveResultDto, String>>,
    pub saving: bool,
    // tab 3
    pub cell: Option<CellKey>,
    pub search_groups: String,
    pub only_chosen: bool,
    pub shown_groups: usize,
    pub rule_op: PatternOp,
    pub rule_value: String,
    // tab 4
    pub kind: WizardKind,
    pub search_provider: String,
    pub search_own: String,
    pub other_groups: bool,
    pub open_provider: HashSet<(WizardKind, String)>,
    pub open_own: HashSet<(WizardKind, String)>,
    pub opened_first: HashSet<WizardKind>,
    pub empty_groups: Vec<(WizardKind, String)>,
    /// input, id, group without own changes
    pub selected: BTreeSet<(String, u32, String)>,
    pub destination: String,
    pub dragged: Option<Dragged>,
    pub raw_open: bool,
    pub raw: Option<String>,
}

pub const PAGE: usize = 300;

impl Wizard {
    pub fn new(overview: Rc<WizardOverviewDto>, request: FilterRequest) -> Self {
        let mut templates: Vec<PatternTemplate> = overview
            .templates
            .iter()
            .filter(|t| !t.multi)
            .map(|t| PatternTemplate { name: t.name.clone(), value: TemplateValue::Single(t.value.clone()), placeholder: String::new() })
            .collect();
        let templates = prepare_templates(&mut templates).unwrap_or_default();
        let text_of = |name: &str| overview.templates.iter().find(|t| t.name == name).map(|t| t.value.clone());
        let target_of = |name: &str| overview.targets.iter().find(|t| t.name == name);
        let original_text = match (&request.name, request.inline) {
            (Some(name), _) => text_of(name).unwrap_or_default(),
            (None, true) => request.target.as_deref().and_then(target_of).map(|t| t.filter.clone()).unwrap_or_default(),
            (None, false) => String::new(),
        };
        let mark = request.name.as_ref().map(|n| format!("!{n}!"));
        // groups and order are part of a target, so the first one that uses the filter is shown
        let target = request.target.clone().or_else(|| {
            mark.and_then(|m| overview.targets.iter().find(|t| t.filter.contains(&m)).map(|t| t.name.clone()))
        });
        let taken = |n: &str| overview.templates.iter().any(|t| t.name == n);
        let name = match (&request.name, &request.target) {
            (Some(name), _) => name.clone(),
            (None, Some(target)) => {
                let base: String = target.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
                if request.inline && !taken(&base) { base } else { format!("{base}_filter") }
            }
            (None, None) => String::new(),
        };
        let text = request.text.clone().unwrap_or_else(|| original_text.clone());
        let is_blank = text.trim().is_empty();
        let mut wizard = Self {
            old: request.name.clone(),
            name,
            target,
            original_text,
            text: String::new(),
            tree: FilterTree::default(),
            unreadable: None,
            layout: WizardLayout::default(),
            scripts: vec![],
            changed_scripts: vec![],
            drop_scripts: vec![],
            before_convert: None,
            changed: request.text.is_some(),
            tab: if is_blank { 0 } else { 2 },
            step: if is_blank { 0 } else { 3 },
            groups: None,
            loaded: false,
            preview: None,
            waiting: false,
            problem: None,
            notice: None,
            modal: None,
            scope_all: false,
            result: None,
            saving: false,
            cell: None,
            search_groups: String::new(),
            only_chosen: false,
            shown_groups: PAGE,
            rule_op: PatternOp::Starts,
            rule_value: String::new(),
            kind: WizardKind::Live,
            search_provider: String::new(),
            search_own: String::new(),
            other_groups: false,
            open_provider: HashSet::new(),
            open_own: HashSet::new(),
            opened_first: HashSet::new(),
            empty_groups: vec![],
            selected: BTreeSet::new(),
            destination: String::new(),
            dragged: None,
            raw_open: false,
            raw: None,
            overview,
            templates,
            request,
        };
        wizard.read_text(text);
        if is_blank {
            wizard.tree.cells.insert(CellKey::default(), vec![]);
        }
        wizard
    }

    pub fn is_new(&self) -> bool { self.old.is_none() && !self.request.inline }

    pub fn target_dto(&self) -> Option<&WizardTargetDto> {
        self.target.as_ref().and_then(|n| self.overview.targets.iter().find(|t| t.name == *n))
    }

    /// Targets which use this filter.
    pub fn users(&self) -> Vec<String> {
        let Some(old) = &self.old else { return vec![] };
        let mark = format!("!{old}!");
        self.overview.targets.iter().filter(|t| t.filter.contains(&mark)).map(|t| t.name.clone()).collect()
    }

    /// The inputs this filter can use, with what they have.
    pub fn inputs(&self) -> Vec<(String, Vec<WizardKind>)> {
        let linked = self.target_dto().map(|t| t.inputs.clone());
        self.overview
            .inputs
            .iter()
            .filter(|i| linked.as_ref().is_none_or(|l| l.contains(&i.name)))
            .map(|i| (i.name.clone(), i.kinds.clone()))
            .collect()
    }

    fn all_input_names(&self) -> Vec<String> { self.overview.inputs.iter().map(|i| i.name.clone()).collect() }

    pub fn kinds_of(&self, input: Option<&str>) -> Vec<WizardKind> {
        let inputs = self.inputs();
        WizardKind::ALL
            .into_iter()
            .filter(|k| inputs.iter().any(|(n, kinds)| input.is_none_or(|i| i == n) && kinds.contains(k)))
            .collect()
    }

    pub fn read_text(&mut self, text: String) {
        match FilterTree::read(&text, &self.templates, &self.all_input_names()) {
            Ok(tree) => {
                self.tree = tree;
                self.unreadable = None;
            }
            Err(err) => {
                self.unreadable = Some(err);
                self.raw_open = true;
            }
        }
        self.text = text;
        self.cell = None;
    }

    /// After every change in the tabs.
    pub fn touch(&mut self) {
        self.text = self.tree.write();
        self.raw = None;
        self.changed = true;
    }

    pub fn opened(&mut self, open: WizardOpenDto) {
        self.layout = open.layout;
        self.scripts = open.scripts;
        self.loaded = true;
    }

    /// Another target to show: its groups, order and scripts are read again.
    pub fn show_target(&mut self, target: Option<String>) {
        self.target = target;
        self.loaded = false;
        self.groups = None;
        self.preview = None;
        self.cell = None;
        self.changed_scripts.clear();
        self.drop_scripts.clear();
    }

    /// Whether the text still says what the tabs show.
    pub fn reads_back(&self) -> bool {
        self.unreadable.is_none()
            && FilterTree::read(&self.text, &self.templates, &self.all_input_names()).is_ok_and(|t| t.same_as(&self.tree))
    }

    pub fn only_target(&self) -> bool {
        !self.scope_all && self.request.target.is_some() && self.old.is_some() && self.users().len() > 1
    }

    pub fn draft(&self) -> WizardDraftDto {
        WizardDraftDto {
            old: self.old.clone(),
            name: self.name.trim().to_string(),
            text: self.text.clone(),
            layout: self.layout.clone(),
            target: self.target.clone(),
            only_target: false,
            inline: self.request.inline,
            drop_scripts: self.drop_scripts.clone(),
            scripts: self.changed_scripts.clone(),
        }
    }

    pub fn save_draft(&self) -> WizardDraftDto { WizardDraftDto { only_target: self.only_target(), ..self.draft() } }

    pub fn preview_request(&self) -> WizardPreviewRequestDto {
        let of = |set: &HashSet<(WizardKind, String)>| {
            set.iter().filter(|(k, _)| *k == self.kind).map(|(_, n)| n.clone()).collect::<Vec<_>>()
        };
        WizardPreviewRequestDto {
            draft: self.draft(),
            kind: self.kind,
            open_provider: of(&self.open_provider),
            open_own: of(&self.open_own),
            search_provider: self.search_provider.clone(),
            search_own: self.search_own.clone(),
            ids: self.single_ids(self.kind),
            counts_only: self.tab != 3,
        }
    }

    /// Items which are in the filter one by one.
    pub fn single_ids(&self, kind: WizardKind) -> Vec<u32> {
        let mut ids: Vec<u32> = self
            .tree
            .cells
            .iter()
            .filter(|(key, _)| key.has_kind(kind))
            .flat_map(|(_, list)| list.iter().filter_map(|e| e.ids.as_ref()).flatten().copied())
            .collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    pub fn nothing(&self) -> bool { self.text.trim().is_empty() }

    pub fn can_save(&self) -> bool {
        self.loaded && !self.nothing() && self.unreadable.is_none() && !self.saving && (self.changed || self.request.inline)
    }

    // ---------- tab 1 and 2 ----------

    pub fn cell_inputs(&self) -> Vec<Option<String>> {
        let mut list: Vec<Option<String>> = self.tree.cells.keys().map(|k| k.input.clone()).collect();
        list.dedup();
        list
    }

    pub fn set_input(&mut self, input: &str, on: bool) {
        if on {
            let kinds: BTreeSet<Option<WizardKind>> = self.tree.cells.keys().map(|k| k.kind).collect();
            let has = self.kinds_of(Some(input));
            let mut wanted: Vec<Option<WizardKind>> = kinds.into_iter().filter(|k| k.is_some_and(|k| has.contains(&k))).collect();
            if wanted.is_empty() {
                wanted.push(None);
            }
            for kind in wanted {
                self.tree.cells.entry(CellKey::new(Some(input), kind)).or_default();
            }
        } else {
            self.tree.cells.retain(|key, _| key.input.as_deref() != Some(input));
        }
        self.cell = None;
        self.touch();
    }

    pub fn set_all_inputs(&mut self, all: bool) {
        if all { self.tree.join_inputs() } else { self.tree.split_inputs(&self.inputs()) }
        self.cell = None;
        self.touch();
    }

    pub fn set_all_kinds(&mut self, input: Option<&str>, all: bool) {
        if all {
            self.tree.join_kinds(input);
        } else {
            self.tree.split_kinds(input, &self.kinds_of(input));
        }
        self.cell = None;
        self.touch();
    }

    pub fn set_kind(&mut self, input: Option<&str>, kind: WizardKind, on: bool) {
        self.tree.split_kinds(input, &self.kinds_of(input));
        let key = CellKey::new(input, Some(kind));
        if on {
            self.tree.cells.entry(key).or_default();
        } else {
            self.tree.cells.remove(&key);
        }
        if !self.tree.cells.keys().any(|k| k.input.as_deref() == input) {
            self.tree.cells.insert(CellKey::new(input, None), vec![]);
        }
        self.cell = None;
        self.touch();
    }

    // ---------- tab 3 ----------

    /// The part shown in tab 3.
    pub fn current_cell(&self) -> Option<CellKey> {
        let cells = &self.tree.cells;
        self.cell
            .clone()
            .filter(|key| cells.contains_key(key))
            .or_else(|| cells.iter().find(|(_, list)| !list.is_empty()).or_else(|| cells.iter().next()).map(|(k, _)| k.clone()))
    }

    /// Provider groups of one part: type, name, items, name at the provider when it differs.
    pub fn groups_of(&self, key: &CellKey) -> Vec<(WizardKind, String, u32, Vec<String>)> {
        let mut result: Vec<(WizardKind, String, u32, Vec<String>)> = vec![];
        let mut at: BTreeMap<(WizardKind, String), usize> = BTreeMap::new();
        for group in self.groups.iter().flat_map(|g| g.iter()) {
            if !key.has_kind(group.kind) || key.input.as_ref().is_some_and(|i| *i != group.input) {
                continue;
            }
            match at.get(&(group.kind, group.name.clone())) {
                // the same group in several inputs
                Some(i) => result[*i].2 = result[*i].2.max(group.count),
                None => {
                    at.insert((group.kind, group.name.clone()), result.len());
                    result.push((group.kind, group.name.clone(), group.count, group.provider.clone()));
                }
            }
        }
        result
    }

    pub fn edit_cell(&mut self, edit: impl FnOnce(&mut Vec<Entry>)) {
        if let Some(list) = self.current_cell().and_then(|key| self.tree.cells.get_mut(&key)) {
            edit(list);
            self.touch();
        }
    }

    pub fn add_rule(&mut self, as_exception: bool) -> Result<(), &'static str> {
        if self.rule_value.is_empty() {
            return Err(k("WIZARD.TYPE_A_TEXT_FIRST"));
        }
        let pattern = self.rule_op.pattern(&self.rule_value);
        if filter_tree::compile(&pattern).is_err() {
            return Err(k("WIZARD.THIS_IS_NOT_A_VALID_REGEX"));
        }
        let mut result = Ok(());
        self.edit_cell(|list| {
            if as_exception {
                let mut any = false;
                for entry in list.iter_mut().filter(|e| matches!(e.pick, Pick::All | Pick::Rule(_))) {
                    if !entry.except.contains(&pattern) {
                        entry.except.push(pattern.clone());
                    }
                    any = true;
                }
                if !any {
                    result = Err(k("WIZARD.AN_EXCEPTION_NEEDS_ALL_GROUPS_OR_A_RULE_TO"));
                }
            } else {
                let entry = Entry::from_pattern(&pattern);
                if matches!(entry.pick, Pick::Group(_)) {
                    result = Err(k("WIZARD.THIS_IS_THE_NAME_OF_ONE_GROUP_SO_IT_IS"));
                }
                filter_tree::add_entry(list, entry);
            }
        });
        if !as_exception || result.is_ok() {
            self.rule_value.clear();
        }
        result
    }

    /// A rule becomes a tick for each group it matches now.
    pub fn rule_to_ticks(&mut self, at: usize) {
        let Some(key) = self.current_cell() else { return };
        let names: Vec<String> = self.groups_of(&key).into_iter().map(|g| g.1).collect();
        self.edit_cell(|list| {
            if at >= list.len() {
                return;
            }
            let rule = list.remove(at);
            for name in names.into_iter().filter(|n| rule.covers(n)) {
                if !list.iter().any(|e| e.ids.is_none() && e.covers(&name)) {
                    list.push(Entry { pick: Pick::Group(name), ids: None, except: vec![], drop: rule.drop.clone(), text: rule.text.clone() });
                }
            }
        });
    }

    pub fn apply_pattern(&mut self, form: &PatternForm) {
        let pattern = form.op.pattern(&form.value);
        let rule = filter_tree::TextRule { field: form.field.clone(), pattern: pattern.clone(), not: form.not };
        match form.at.clone() {
            PatternAt::Rule(at) => self.edit_cell(|list| filter_tree::set_pattern(list, at, &pattern)),
            PatternAt::Except(at, i) => self.edit_cell(|list| {
                if let Some(entry) = list.get_mut(at) {
                    entry.except.remove(i);
                    if !entry.except.contains(&pattern) {
                        entry.except.insert(i, pattern);
                    }
                }
            }),
            PatternAt::Text(at, i) => self.edit_cell(|list| {
                if let Some(old) = list.get_mut(at).and_then(|e| e.text.get_mut(i)) {
                    *old = rule;
                }
            }),
            PatternAt::NewText(group) => {
                let kind = self.kind;
                self.split_for_items();
                let inputs: Vec<Option<String>> = self.cell_inputs();
                for input in inputs {
                    let Some(list) = self.tree.cells.get_mut(&CellKey { input, kind: Some(kind) }) else { continue };
                    if !list.iter().any(|e| e.ids.is_none() && e.covers(&group)) {
                        continue;
                    }
                    let at = list.iter().position(|e| e.ids.is_none() && e.pick == Pick::Group(group.clone()));
                    let mut entry = at.map_or_else(|| Entry::new(Pick::Group(group.clone())), |at| list.remove(at));
                    filter_tree::set_group(list, &group, false);
                    entry.text.push(rule.clone());
                    list.push(entry);
                }
                self.touch();
            }
        }
    }

    // ---------- tab 4 ----------

    /// Single items have an address that differs per type, and an id counts for one input only.
    fn split_for_items(&mut self) {
        for input in self.cell_inputs() {
            self.tree.split_kinds(input.as_deref(), &self.kinds_of(input.as_deref()));
        }
    }

    pub fn toggle_item(&mut self, input: &str, group: &str, id: u32, name: &str, on: bool) {
        self.split_for_items();
        if self.inputs().len() > 1 && self.tree.all_inputs() {
            self.tree.split_inputs(&self.inputs());
        }
        self.tree.set_item(input, self.kind, group, id, name, on);
        // shown at once; the server follows
        if let Some(group) = self.preview.as_mut().and_then(|p| p.provider.iter_mut().find(|g| g.name == group)) {
            for item in group.items.iter_mut().flatten().filter(|i| i.id == Some(id) && i.input == input && i.chosen != on) {
                item.chosen = on;
                group.count = if on { group.count + 1 } else { group.count.saturating_sub(1) };
            }
        }
        self.touch();
    }

    pub fn toggle_group(&mut self, group: &str, on: bool) {
        self.split_for_items();
        let kind = self.kind;
        let listed: Vec<u32> = self
            .preview
            .iter()
            .flat_map(|p| p.provider.iter().filter(|g| g.name == group))
            .flat_map(|g| g.listed.iter().copied().chain(g.items.iter().flatten().filter_map(|i| i.id)))
            .collect();
        let inputs: Vec<String> = self.inputs().into_iter().filter(|(_, kinds)| kinds.contains(&kind)).map(|(n, _)| n).collect();
        let has_group: Vec<Option<String>> = self
            .cell_inputs()
            .into_iter()
            .filter(|input| {
                self.groups.iter().flat_map(|g| g.iter()).any(|g| {
                    g.kind == kind && g.name == group && input.as_ref().map_or(inputs.contains(&g.input), |i| *i == g.input)
                })
            })
            .collect();
        for input in has_group {
            let list = self.tree.cells.entry(CellKey { input, kind: Some(kind) }).or_default();
            // exceptions for single items of this group that are not on the screen go as well
            filter_tree::set_whole_group(list, group, &listed, on);
            if on {
                for entry in list.iter_mut().filter(|e| e.pick == Pick::Group(group.to_string())) {
                    entry.drop.clear();
                }
            }
        }
        if let Some(shown) = self.preview.as_mut().and_then(|p| p.provider.iter_mut().find(|g| g.name == group)) {
            shown.count = if on { shown.total } else { 0 };
            shown.items.iter_mut().flatten().for_each(|i| i.chosen = on);
        }
        self.touch();
    }

    pub fn has_kind(&self, kind: WizardKind) -> bool { self.tree.cells.iter().any(|(key, list)| key.has_kind(kind) && !list.is_empty()) }

    /// The input is only written when the target reads several.
    pub fn input_of<'a>(&self, input: &'a str) -> Option<&'a str> { (self.inputs().len() > 1).then_some(input) }

    /// Own list as shown: what the server gave, and new groups that are still empty.
    pub fn own_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .empty_groups
            .iter()
            .filter(|(k, n)| *k == self.kind && !self.preview.iter().any(|p| p.own.iter().any(|g| g.name == *n)))
            .map(|(_, n)| n.clone())
            .collect();
        names.extend(self.preview.iter().flat_map(|p| p.own.iter().map(|g| g.name.clone())));
        names
    }

    pub fn move_group(&mut self, from: usize, to: usize) {
        let names = self.own_names();
        layout_edit::move_group(&mut self.layout, self.kind, &names, from, to);
        // shown at once; the server follows
        let empty = names.len() - self.preview.as_ref().map_or(0, |p| p.own.len());
        if let Some(own) = self.preview.as_mut().map(|p| &mut p.own) {
            if from >= empty && to >= empty && from < names.len() && to < names.len() {
                let group = own.remove(from - empty);
                own.insert(to - empty, group);
            }
        }
        self.changed = true;
    }

    pub fn move_item(&mut self, group: &str, from: usize, to: usize) {
        let Some(items) = self.preview.as_mut().and_then(|p| p.own.iter_mut().find(|g| g.name == group)).and_then(|g| g.items.as_mut())
        else {
            return;
        };
        if from >= items.len() || to >= items.len() {
            return;
        }
        let ids: Option<Vec<u32>> = items.iter().map(|i| i.id).collect();
        let Some(ids) = ids else {
            self.notice = Some(k("WIZARD.ITEMS_WITHOUT_A_NUMBER_IN_THEIR_ADDRESS_CAN").to_string());
            return;
        };
        layout_edit::move_item(&mut self.layout, self.kind, &ids, from, to);
        let item = items.remove(from);
        items.insert(to, item);
        self.changed = true;
    }

    pub fn put_selected(&mut self, to: &str, as_copy: bool) {
        let kind = self.kind;
        for (input, id, from) in std::mem::take(&mut self.selected) {
            let input = self.input_of(&input).map(str::to_string);
            if as_copy {
                layout_edit::also(&mut self.layout, kind, input.as_deref(), id, to);
            } else {
                layout_edit::put(&mut self.layout, kind, input.as_deref(), id, &from, to);
            }
        }
        self.open_own.insert((kind, to.to_string()));
        self.changed = true;
    }

    pub fn rename_group(&mut self, old: &str, new: &str) {
        let kind = self.kind;
        for (_, name) in self.empty_groups.iter_mut().filter(|(k, n)| *k == kind && n == old) {
            *name = new.to_string();
        }
        let group = self.preview.iter().flat_map(|p| &p.own).find(|g| g.name == old).cloned();
        let group = group.unwrap_or_else(|| shared::model::WizardPreviewGroupDto { name: old.to_string(), ..Default::default() });
        layout_edit::rename(&mut self.layout, kind, &group, new);
        if self.open_own.remove(&(kind, old.to_string())) {
            self.open_own.insert((kind, new.to_string()));
        }
        self.changed = true;
    }

    pub fn new_group(&mut self, name: &str) {
        self.empty_groups.push((self.kind, name.to_string()));
        self.layout.order_mut(self.kind).groups.insert(0, name.to_string());
        self.open_own.insert((self.kind, name.to_string()));
        self.destination = name.to_string();
        self.changed = true;
    }

    /// Drops an item on a group, or before place `at` of a group (its own or another one).
    pub fn drop_item(&mut self, from: &str, index: usize, to: &str, at: Option<usize>) {
        let kind = self.kind;
        let own = self.preview.as_ref().map(|p| p.own.as_slice()).unwrap_or_default();
        let Some(item) = own.iter().find(|g| g.name == from).and_then(|g| g.items.as_ref()?.get(index)) else { return };
        let key = |i: &WizardItemDto| Some((i.input.clone(), i.id?, i.from.clone()));
        let Some(one) = key(item) else { return };
        // a copy belongs to its group; the group of an item itself is no other place
        if (item.copy && from != to) || (from == to && at.is_none()) {
            return;
        }
        // dragging one of the selected items takes them all along
        let together = !item.copy && self.selected.contains(&one);
        if !together && from == to && at.is_some_and(|at| at == index || at == index + 1) {
            return;
        }
        let (copy, selected) = (item.copy, &self.selected);
        let moves = |group: &str, i: &WizardItemDto| {
            let Some(key) = key(i) else { return false };
            if together { !i.copy && selected.contains(&key) } else { group == from && i.copy == copy && key == one }
        };
        let moving: Vec<(String, WizardItemDto)> = own
            .iter()
            .flat_map(|g| g.items.iter().flatten().filter(|i| moves(&g.name, i)).map(|i| (g.name.clone(), i.clone())))
            .collect();
        let shown: Vec<&WizardItemDto> = own.iter().filter(|g| g.name == to).flat_map(|g| g.items.iter().flatten()).collect();
        let before = at.unwrap_or(shown.len()).min(shown.len());
        // the place once the moved items are gone
        let place = shown[..before].iter().filter(|i| !moves(to, i)).count();
        if at.is_some() {
            let ids: Option<Vec<u32>> = shown.iter().map(|i| i.id).collect();
            let Some(ids) = ids else {
                self.notice = Some(k("WIZARD.ITEMS_WITHOUT_A_NUMBER_IN_THEIR_ADDRESS_CAN").to_string());
                return;
            };
            let moving: Vec<u32> = moving.iter().filter_map(|(_, i)| i.id).collect();
            layout_edit::place_items(&mut self.layout, kind, &ids, &moving, before);
        }
        // what is selected in a closed group goes along too
        let mut keys = if together { self.selected.clone() } else { BTreeSet::from([one]) };
        for key in moving.iter().filter(|(group, _)| group == to).filter_map(|(_, i)| key(i)) {
            keys.remove(&key);
        }
        for (input, id, natural) in keys {
            let input = self.input_of(&input).map(str::to_string);
            layout_edit::put(&mut self.layout, kind, input.as_deref(), id, &natural, to);
        }
        // shown at once; the server follows
        for group in self.preview.iter_mut().flat_map(|p| &mut p.own) {
            let gone = |i: &WizardItemDto| moving.iter().any(|(name, m)| *name == group.name && m == i);
            if let Some(items) = group.items.as_mut() {
                let old = items.len();
                items.retain(|i| !gone(i));
                group.total = group.total.saturating_sub(u32::try_from(old - items.len()).unwrap_or(0));
            }
            if group.name == to {
                group.total += u32::try_from(moving.len()).unwrap_or(0);
                if let Some(items) = group.items.as_mut() {
                    items.splice(place..place, moving.iter().map(|(_, i)| i.clone()));
                }
            }
        }
        self.selected.clear();
        self.open_own.insert((kind, to.to_string()));
        self.changed = true;
    }

    pub fn remove_copy(&mut self, kind: WizardKind, input: &str, id: Option<u32>, group: &str) {
        if let Some(id) = id {
            layout_edit::not_also(&mut self.layout, kind, Some(input), id, group);
            self.changed = true;
        }
    }

    pub fn open_sort(&mut self, group: Option<String>) {
        let now = self.layout.auto.iter().find(|a| a.kind == self.kind && a.group == group);
        let (direction, first, natural) =
            now.map_or((WizardDirection::Asc, String::new(), false), |a| (a.direction, a.first.join(", "), a.natural));
        self.modal = Some(Modal::Sort(group, direction, first, natural));
    }

    pub fn set_sort(&mut self, keep: bool) {
        let Some(Modal::Sort(group, direction, first, natural)) = self.modal.take() else { return };
        let kind = self.kind;
        self.layout.auto.retain(|a| !(a.kind == kind && a.group == group));
        if keep {
            let first = first.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect();
            self.layout.auto.push(WizardAutoOrder { kind, group, direction, natural, first });
        }
        self.changed = true;
    }

    /// "Keep" and "Edit as text"; converting is done by the server.
    pub fn apply_script(&mut self) {
        let Some(Modal::Script(script, choice)) = self.modal.take() else { return };
        if self.drop_scripts.contains(&script.id) {
            self.drop_scripts.retain(|id| *id != script.id);
            if let Some(before) = self.before_convert.take() {
                self.layout.groups = before.groups;
                self.layout.items = before.items;
            }
            self.changed = true;
        }
        if choice == ScriptChoice::Text {
            self.changed_scripts.retain(|s| s.id != script.id);
            if self.scripts.iter().any(|s| s.id == script.id && *s != script) {
                self.changed_scripts.push(script);
            }
            self.changed = true;
        }
    }

    pub fn converted(&mut self, script: String, result: Result<WizardConvertDto, String>) {
        self.modal = None;
        match result {
            Ok(result) => {
                if self.before_convert.is_none() {
                    self.before_convert = Some(self.layout.clone());
                }
                self.layout = result.layout;
                if !self.drop_scripts.contains(&script) {
                    self.drop_scripts.push(script);
                }
                self.changed = true;
            }
            Err(err) => self.problem = Some(err),
        }
    }

    pub fn shown_kinds(&self) -> Vec<WizardKind> { WizardKind::ALL.into_iter().filter(|k| self.has_kind(*k) || self.has_by_reference(*k)).collect() }

    /// Items that come in through another filter.
    fn has_by_reference(&self, kind: WizardKind) -> bool {
        !self.tree.refs.is_empty()
            && self.preview.as_ref().is_some_and(|p| match kind {
                WizardKind::Live => p.live,
                WizardKind::Vod => p.vod,
                WizardKind::Series => p.series,
            } > 0)
    }

    pub fn previewed(&mut self, preview: WizardPreviewDto) {
        self.problem = None;
        if self.tab == 3 {
            let names: HashSet<&String> = preview.own.iter().map(|g| &g.name).collect();
            // a new group that has something now comes from the server
            self.empty_groups.retain(|(kind, name)| *kind != self.kind || !names.contains(name));
            // the first group is opened to show what is in it
            if self.opened_first.insert(self.kind) && !self.open_own.iter().any(|(kind, _)| *kind == self.kind) {
                if let Some(first) = preview.own.first() {
                    self.open_own.insert((self.kind, first.name.clone()));
                }
            }
            self.preview = Some(preview);
        } else {
            // only counts: the groups stay as they were
            let old = self.preview.take().unwrap_or_default();
            self.preview = Some(WizardPreviewDto { provider: old.provider, own: old.own, gone: old.gone, ..preview });
        }
        let kinds = self.shown_kinds();
        if !kinds.contains(&self.kind) {
            if let Some(kind) = kinds.first() {
                self.kind = *kind;
            }
        }
    }

    pub fn name_problem(&self) -> Option<&'static str> {
        let name = self.name.trim();
        if name.is_empty() {
            return Some(k("WIZARD.GIVE_THE_FILTER_A_NAME"));
        }
        if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Some(k("WIZARD.USE_LETTERS_DIGITS_AND_ONLY"));
        }
        if self.old.as_deref() != Some(name) && self.overview.templates.iter().any(|t| t.name == name) {
            return Some(k("WIZARD.THERE_IS_ALREADY_A_FILTER_WITH_THIS_NAME"));
        }
        let reserved = ["_groups_live", "_groups_vod", "_groups_series", "_order_live", "_order_vod", "_order_series"];
        if reserved.iter().any(|end| name.ends_with(end)) {
            return Some(k("WIZARD.NAMES_THAT_END_IN_GROUPS_OR_ORDER_ARE_USED"));
        }
        None
    }
}
