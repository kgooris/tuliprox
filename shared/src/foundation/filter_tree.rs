//! A filter as the tree the wizard shows: input, type, group, item. Reads any filter text of the
//! official grammar and writes it back in one fixed form.
//!
//! Templates are pasted into a filter as plain text and the grammar groups `a AND b OR c` to the
//! right. Therefore a written filter is always one bracketed whole, and a template is kept as a
//! reference only when pasting it does not change the meaning.

use crate::{
    foundation::{apply_templates_to_pattern_single, get_filter, Filter, Leaf, Node, NodeId, StringOperator},
    model::{ItemField, PatternTemplate, PlaylistItemType, WizardKind},
};
use std::collections::BTreeMap;

const MAX_BRANCHES: usize = 2000;
/// A filter is walked recursively, so its depth has to be limited.
const MAX_NODES: usize = 10_000;
const META: &str = ".*+?^${}()|[]\\";
/// What follows the id in the url of a channel or movie.
const ID_SUFFIX: &str = r"(\.[A-Za-z0-9]+)?$";

/// How a pattern is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatternOp {
    Starts,
    Contains,
    Ends,
    Is,
    Regex,
}

impl PatternOp {
    pub const ALL: [Self; 5] = [Self::Starts, Self::Contains, Self::Ends, Self::Is, Self::Regex];

    pub fn pattern(self, value: &str) -> String {
        match self {
            Self::Starts => format!("^{}", escape(value)),
            Self::Contains => escape(value),
            Self::Ends => format!("{}$", escape(value)),
            Self::Is => exact(value),
            Self::Regex => file_form(value),
        }
    }
}

/// The text as a pattern without special meaning. A `!` is written as `\x21`, because `!name!` is a template.
pub fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '!' => out.push_str("\\x21"),
            '"' => out.push_str("\\\""),
            c => {
                if META.contains(c) {
                    out.push('\\');
                }
                out.push(c);
            }
        }
    }
    out
}

pub fn exact(value: &str) -> String { format!("^{}$", escape(value)) }

/// A typed regex in the form a filter text can hold.
fn file_form(regex: &str) -> String {
    let mut out = String::with_capacity(regex.len());
    let mut chars = regex.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('!') => out.push_str("\\x21"),
                Some(next) => out.extend(['\\', next]),
                None => out.push('\\'),
            },
            '!' => out.push_str("\\x21"),
            '"' => out.push_str("\\\""),
            c => out.push(c),
        }
    }
    out
}

/// The text of a pattern without wildcards.
fn plain(pattern: &str) -> Option<String> {
    let mut out = String::with_capacity(pattern.len());
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next()? {
                'x' if chars.as_str().starts_with("21") => {
                    chars.nth(1);
                    out.push('!');
                }
                c if c.is_alphanumeric() => return None,
                c => out.push(c),
            }
        } else if META.contains(c) {
            return None;
        } else {
            out.push(c);
        }
    }
    Some(out)
}

pub fn describe(pattern: &str) -> (PatternOp, String) {
    let regex = || (PatternOp::Regex, pattern.to_string());
    let (start, body) = pattern.strip_prefix('^').map_or((false, pattern), |rest| (true, rest));
    let escaped_end = |text: &str| text.chars().rev().take_while(|c| *c == '\\').count() % 2 == 1;
    let (end, body) = match body.strip_suffix('$') {
        Some(rest) if !escaped_end(rest) => (true, rest),
        _ => (false, body),
    };
    let body = if end { body } else { body.strip_suffix(".*").filter(|rest| !escaped_end(rest)).unwrap_or(body) };
    match plain(body) {
        Some(text) if !text.is_empty() => {
            let op = match (start, end) {
                (true, true) => PatternOp::Is,
                (true, false) => PatternOp::Starts,
                (false, true) => PatternOp::Ends,
                (false, false) => PatternOp::Contains,
            };
            (op, text)
        }
        _ => regex(),
    }
}

pub fn compile(pattern: &str) -> Result<std::sync::Arc<regex::Regex>, String> {
    crate::model::REGEX_CACHE.get_or_compile(pattern).map_err(|err| err.to_string())
}

pub fn is_match(pattern: &str, value: &str) -> bool { compile(pattern).is_ok_and(|re| re.is_match(value)) }

/// Accepts any name, usually because of an empty alternative (`A|`).
pub fn matches_everything(pattern: &str) -> bool { is_match(pattern, "") && is_match(pattern, "\u{1}zz") }

/// The same pattern with every `|` as a normal character.
pub fn literal_pipes(pattern: &str) -> String {
    let mut out = String::with_capacity(pattern.len() + 2);
    let mut escaped = false;
    for c in pattern.chars() {
        if c == '|' && !escaped {
            out.push('\\');
        }
        escaped = c == '\\' && !escaped;
        out.push(c);
    }
    out
}

/// A condition on a text of the item. Without a field, `pattern` is a condition as it is in the
/// filter, for what the tabs have no field for (`Year > 2020`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct TextRule {
    pub field: String,
    pub pattern: String,
    pub not: bool,
}

impl TextRule {
    /// Shown as it is, it can only be removed.
    pub fn is_fixed(&self) -> bool { self.field.is_empty() }

    pub fn condition(&self) -> String {
        if self.is_fixed() {
            self.pattern.clone()
        } else {
            comparison(&self.field, &self.pattern)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Pick {
    /// every group, also new ones
    All,
    Group(String),
    /// groups whose name matches a pattern
    Rule(String),
    /// single items, whatever their group
    Items,
}

/// One line of tab 3.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Entry {
    pub pick: Pick,
    /// only these items
    pub ids: Option<Vec<u32>>,
    /// patterns of groups which are left out
    pub except: Vec<String>,
    /// items which are left out
    pub drop: Vec<u32>,
    pub text: Vec<TextRule>,
}

impl Entry {
    pub fn new(pick: Pick) -> Self { Self { pick, ids: None, except: vec![], drop: vec![], text: vec![] } }

    /// From a pattern, in the form in which the text reads back: an exact name is a group, `.*` is all.
    pub fn from_pattern(pattern: &str) -> Self { Self::new(pick_of(pattern)) }

    pub fn covers(&self, group: &str) -> bool {
        (match &self.pick {
            Pick::All => true,
            Pick::Group(name) => name == group,
            Pick::Rule(pattern) => is_match(pattern, group),
            Pick::Items => false,
        }) && !self.except.iter().any(|pattern| is_match(pattern, group))
    }

    /// Whether the item comes in through this entry, as far as its name can tell.
    fn takes(&self, group: &str, id: u32, name: &str) -> bool {
        (self.pick == Pick::Items || self.covers(group))
            && self.ids.as_ref().is_none_or(|ids| ids.contains(&id))
            && !self.drop.contains(&id)
            && self.text.iter().all(|t| {
                matches!(t.field.as_str(), "Name" | "Title" | "Caption") && is_match(&t.pattern, name) != t.not
            })
    }

    fn normalized(&self) -> Self {
        let mut entry = self.clone();
        if let Some(ids) = &mut entry.ids {
            ids.sort_unstable();
            ids.dedup();
        }
        entry.drop.sort_unstable();
        entry.drop.dedup();
        entry.except.sort();
        entry.except.dedup();
        entry.text.sort();
        entry.text.dedup();
        entry
    }
}

fn pick_of(pattern: &str) -> Pick {
    match describe(pattern) {
        _ if pattern == ".*" => Pick::All,
        (PatternOp::Is, name) => Pick::Group(name),
        _ => Pick::Rule(pattern.to_string()),
    }
}

/// `None` stands for all inputs / all types.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CellKey {
    pub input: Option<String>,
    pub kind: Option<WizardKind>,
}

impl CellKey {
    pub fn new(input: Option<&str>, kind: Option<WizardKind>) -> Self {
        Self { input: input.map(ToString::to_string), kind }
    }

    pub fn has_kind(&self, kind: WizardKind) -> bool { self.kind.is_none_or(|k| k == kind) }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FilterTree {
    pub cells: BTreeMap<CellKey, Vec<Entry>>,
    /// other filters which are included as a whole
    pub refs: Vec<String>,
}

#[derive(Debug, Clone)]
enum Literal {
    Kind(WizardKind, bool),
    Field(ItemField, String, bool),
    Other(String, bool),
}

/// The pattern for a comparison that does not look at upper and lower case (`=`, `CONTAINS`, ...).
/// `None` when a pattern could give another result.
fn pattern_of(op: StringOperator, value: &str) -> Option<String> {
    // the comparison ignores case for a-z only, a pattern for every letter
    if value.is_empty() || value.chars().any(|c| !c.is_ascii() && c.is_alphabetic()) {
        return None;
    }
    let op = match op {
        StringOperator::Eq | StringOperator::NotEq => PatternOp::Is,
        StringOperator::Contains => PatternOp::Contains,
        StringOperator::StartsWith => PatternOp::Starts,
    };
    Some(format!("(?i){}", op.pattern(value)))
}

fn leaf_branches(leaf: &Leaf, not: bool) -> Result<Vec<Vec<Literal>>, String> {
    let other = || vec![vec![Literal::Other(leaf.to_string(), not)]];
    Ok(match leaf {
        Leaf::FieldComparison(field, regex) => vec![vec![Literal::Field(*field, regex.restr.clone(), not)]],
        Leaf::TypeComparison(_, item_type) => {
            let kind = match item_type {
                PlaylistItemType::Live => WizardKind::Live,
                PlaylistItemType::Video => WizardKind::Vod,
                PlaylistItemType::Series => WizardKind::Series,
                other => return Err(format!("Type {other:?} can't be shown in tabs.")),
            };
            vec![vec![Literal::Kind(kind, not)]]
        }
        Leaf::StringComparison(field, op, value) => match pattern_of(*op, value) {
            Some(pattern) => vec![vec![Literal::Field(*field, pattern, not != (*op == StringOperator::NotEq))]],
            // the parser takes the text between two `!=` for a template name
            None if *op == StringOperator::NotEq => {
                let equal = Leaf::StringComparison(*field, StringOperator::Eq, value.clone());
                vec![vec![Literal::Other(equal.to_string(), !not)]]
            }
            None => other(),
        },
        Leaf::SetComparison(field, values) => {
            let patterns: Option<Vec<String>> = values.iter().map(|v| pattern_of(StringOperator::Eq, v)).collect();
            match patterns {
                Some(patterns) if not => {
                    vec![patterns.into_iter().map(|p| Literal::Field(*field, p, true)).collect()]
                }
                Some(patterns) => patterns.into_iter().map(|p| vec![Literal::Field(*field, p, false)]).collect(),
                None => other(),
            }
        }
        Leaf::PresenceComparison(..) | Leaf::NumericComparison(..) => other(),
        Leaf::PluginCall { plugin, .. } => {
            return Err(format!("This filter asks the plugin {plugin}, which can't be shown in tabs."));
        }
    })
}

/// The filter as alternatives, each a list of conditions which all hold.
fn branches(filter: &Filter, id: NodeId, not: bool) -> Result<Vec<Vec<Literal>>, String> {
    let too_many = || "This filter has too many combinations to show in tabs.".to_string();
    let (left, right, or) = match filter.node(id) {
        Some(Node::Leaf(leaf)) => return filter.leaf(*leaf).map_or_else(|| Err(too_many()), |l| leaf_branches(l, not)),
        Some(Node::Group(inner)) => return branches(filter, *inner, not),
        Some(Node::Not(inner)) => return branches(filter, *inner, !not),
        Some(Node::And(left, right)) => (*left, *right, false),
        Some(Node::Or(left, right)) => (*left, *right, true),
        None => return Err(too_many()),
    };
    let (mut left, right) = (branches(filter, left, not)?, branches(filter, right, not)?);
    if or != not {
        left.extend(right);
        return if left.len() > MAX_BRANCHES { Err(too_many()) } else { Ok(left) };
    }
    if left.len() * right.len() > MAX_BRANCHES {
        return Err(too_many());
    }
    Ok(left.iter().flat_map(|l| right.iter().map(move |r| l.iter().chain(r).cloned().collect())).collect())
}

enum IdTail {
    /// `/<id>.<ext>`: channels and movies
    Path,
    /// `series_id=<id>`
    Series,
}

fn ids_in(pattern: &str) -> Option<(IdTail, Vec<u32>)> {
    let (tail, rest) = match pattern.strip_prefix('/') {
        Some(rest) => (IdTail::Path, rest),
        None => (IdTail::Series, pattern.strip_prefix("series_id=")?),
    };
    let rest = rest.strip_suffix('$')?;
    let (list, suffix) = match rest.strip_prefix('(') {
        Some(rest) => rest.split_once(')')?,
        None => rest.split_at(rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len())),
    };
    let known = matches!(suffix, "" | r"(\.[A-Za-z0-9]+)?" | r"(\.\w+)?")
        || suffix.strip_prefix(r"\.").is_some_and(|ext| !ext.is_empty() && ext.chars().all(char::is_alphanumeric))
        || suffix
            .strip_prefix(r"(\.")
            .and_then(|s| s.strip_suffix(")?"))
            .is_some_and(|ext| !ext.is_empty() && ext.chars().all(char::is_alphanumeric));
    let ids: Option<Vec<u32>> = list.split('|').map(|id| id.parse().ok()).collect();
    known.then_some((tail, ids?))
}

/// Pattern on `Url` for these items.
pub fn id_pattern(kind: Option<WizardKind>, ids: &[u32]) -> String {
    let list = ids.iter().map(ToString::to_string).collect::<Vec<_>>().join("|");
    if kind == Some(WizardKind::Series) { format!("series_id=({list})$") } else { format!("/({list}){ID_SUFFIX}") }
}

/// Pattern on `Url` for one item, as used in an order list.
pub fn id_order_pattern(kind: WizardKind, id: u32) -> String {
    if kind == WizardKind::Series { format!("series_id={id}$") } else { format!("/{id}{ID_SUFFIX}") }
}

pub fn id_of_order_pattern(pattern: &str) -> Option<u32> {
    match ids_in(pattern) {
        Some((_, ids)) if ids.len() == 1 => ids.first().copied(),
        _ => None,
    }
}

/// `Field ~ "pattern"`
pub fn comparison(field: &str, pattern: &str) -> String { format!("{field} ~ \"{pattern}\"") }

fn joined(parts: &[String], op: &str) -> String {
    if let [one] = parts { one.clone() } else { format!("({})", parts.join(&format!(" {op} "))) }
}

fn is_word(c: char) -> bool { c.is_alphanumeric() || c == '_' || c == '-' }

/// The parts of `text` between the keyword `kw` (`or` / `and`) outside quotes, brackets and `!names!`.
fn split_top<'a>(text: &'a str, kw: &str) -> Vec<&'a str> {
    let (mut parts, mut start, mut depth, mut i) = (vec![], 0, 0_i32, 0);
    let bytes = text.as_bytes();
    while i < text.len() {
        let c = text[i..].chars().next().unwrap_or(' ');
        let mut next = i + c.len_utf8();
        match c {
            '"' => {
                while next < text.len() && bytes[next] != b'"' {
                    next += if bytes[next] == b'\\' && bytes.get(next + 1) == Some(&b'"') { 2 } else { 1 };
                }
                next = (next + 1).min(text.len());
            }
            '!' => {
                let len = text[next..].find(|c: char| !is_word(c)).unwrap_or(0);
                if len > 0 && text[next + len..].starts_with('!') {
                    next += len + 1;
                }
            }
            '(' => depth += 1,
            ')' => depth -= 1,
            c if c.is_alphabetic() => {
                next = i + text[i..].find(|c: char| !is_word(c)).unwrap_or(text.len() - i);
                if depth == 0 && text[i..next].eq_ignore_ascii_case(kw) {
                    parts.push(text[start..i].trim());
                    start = next;
                }
            }
            _ => {}
        }
        i = next;
        while !text.is_char_boundary(i) {
            i += 1;
        }
    }
    parts.push(text[start..].trim());
    parts
}

fn has_top(text: &str, kw: &str) -> bool { split_top(text, kw).len() > 1 }

/// Takes off one pair of brackets around the whole text.
fn unwrap_brackets(text: &str) -> Option<&str> {
    let inner = text.trim().strip_prefix('(')?.strip_suffix(')')?;
    let (mut depth, mut i, bytes) = (0_i32, 0, inner.as_bytes());
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    i += if bytes[i] == b'\\' && bytes.get(i + 1) == Some(&b'"') { 2 } else { 1 };
                }
            }
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            _ => {}
        }
        i += 1;
    }
    (depth == 0).then(|| inner.trim())
}

fn unwrap_all(text: &str) -> &str {
    let mut text = text.trim();
    while let Some(inner) = unwrap_brackets(text) {
        text = inner;
    }
    text
}

fn template_name(text: &str) -> Option<&str> {
    let name = text.strip_prefix('!')?.strip_suffix('!')?;
    (!name.is_empty() && name.chars().all(is_word)).then_some(name)
}

/// The filters a target filter consists of (`!a! OR !b!`), or `None` when it holds more than names.
pub fn filter_names(text: &str) -> Option<Vec<String>> {
    if text.trim().is_empty() {
        return None;
    }
    split_top(unwrap_all(text), "or").into_iter().map(|t| template_name(unwrap_all(t)).map(ToString::to_string)).collect()
}

/// The filter text of a target which uses these filters.
pub fn filter_of_names(names: &[String]) -> String {
    match names {
        [one] => format!("!{one}!"),
        // templates are pasted in as text, so each one needs its own brackets
        names => names.iter().map(|n| format!("(!{n}!)")).collect::<Vec<_>>().join(" OR "),
    }
}

impl FilterTree {
    /// `templates` have to be prepared; `inputs` are all inputs that can be meant.
    pub fn read(text: &str, templates: &[PatternTemplate], inputs: &[String]) -> Result<Self, String> {
        let mut tree = Self::default();
        if text.trim().is_empty() {
            return Ok(tree);
        }
        let all = |text: &str| get_filter(text, Some(templates)).map_err(|err| err.to_string());
        all(text)?;
        let inner = unwrap_all(text);
        let terms = split_top(inner, "or");
        let expand = |text: &str| apply_templates_to_pattern_single(text, Some(templates)).unwrap_or_default();
        // pasted text that has a loose AND takes the following alternatives with it
        let separate = !has_top(inner, "and")
            && terms.iter().enumerate().all(|(i, term)| {
                template_name(term).is_none() || i + 1 == terms.len() || !has_top(&expand(term), "and")
            });
        let terms = if separate { terms } else { vec![inner] };
        for term in terms {
            if let Some(name) = template_name(unwrap_all(term)) {
                if !tree.refs.iter().any(|r| r == name) {
                    tree.refs.push(name.to_string());
                }
                continue;
            }
            let filter = all(term)?;
            if filter.node_count() > MAX_NODES {
                return Err("This filter has too many combinations to show in tabs.".to_string());
            }
            for branch in branches(&filter, filter.root(), false)? {
                tree.add_branch(&branch, inputs)?;
            }
        }
        tree.simplify();
        Ok(tree)
    }

    fn add_branch(&mut self, literals: &[Literal], all_inputs: &[String]) -> Result<(), String> {
        let mut inputs: Option<Vec<String>> = None;
        let mut kinds: Vec<WizardKind> = WizardKind::ALL.to_vec();
        let mut entry = Entry::new(Pick::All);
        let mut only: Option<Vec<u32>> = None;
        for literal in literals {
            if let Literal::Kind(kind, not) = literal {
                kinds.retain(|k| (k == kind) != *not);
            }
        }
        // ids: the url of a series differs from the others, so each type is looked at on its own
        let has_ids = |l: &Literal| matches!(l, Literal::Field(ItemField::Url, pattern, _) if ids_in(pattern).is_some());
        if kinds.len() > 1 && literals.iter().any(has_ids) {
            for kind in kinds {
                let mut one = literals.to_vec();
                one.push(Literal::Kind(kind, false));
                self.add_branch(&one, all_inputs)?;
            }
            return Ok(());
        }
        let series = kinds == [WizardKind::Series];
        for literal in literals {
            let (field, pattern, not) = match literal {
                Literal::Field(field, pattern, not) => (field, pattern, not),
                Literal::Other(text, not) => {
                    entry.text.push(TextRule { field: String::new(), pattern: text.clone(), not: *not });
                    continue;
                }
                Literal::Kind(..) => continue,
            };
            match field {
                ItemField::Input => {
                    let mut found: Vec<String> =
                        all_inputs.iter().filter(|name| is_match(pattern, name) != *not).cloned().collect();
                    if found.is_empty() && !not {
                        let (op, name) = describe(pattern);
                        found = vec![if op == PatternOp::Regex { pattern.clone() } else { name }];
                    }
                    inputs = Some(match inputs {
                        Some(before) => before.into_iter().filter(|name| found.contains(name)).collect(),
                        None => found,
                    });
                    continue;
                }
                ItemField::Url => {
                    if let Some((tail, ids)) = ids_in(pattern) {
                        match (matches!(tail, IdTail::Series) == series, *not) {
                            (true, true) => entry.drop.extend(ids),
                            (true, false) => {
                                only = Some(only.map_or(ids.clone(), |o| o.into_iter().filter(|i| ids.contains(i)).collect()));
                            }
                            // never in the url of this type
                            (false, true) => {}
                            (false, false) => return Ok(()),
                        }
                        continue;
                    }
                }
                ItemField::Group if *not => {
                    entry.except.push(pattern.clone());
                    continue;
                }
                ItemField::Group if pattern == ".*" => continue,
                ItemField::Group if entry.pick == Pick::All => {
                    entry.pick = pick_of(pattern);
                    continue;
                }
                _ => {}
            }
            entry.text.push(TextRule { field: field.to_string(), pattern: pattern.clone(), not: *not });
        }
        if let Some(mut ids) = only {
            ids.retain(|id| !entry.drop.contains(id));
            entry.drop.clear();
            if ids.is_empty() {
                return Ok(());
            }
            if entry.pick == Pick::All && entry.except.is_empty() && entry.text.is_empty() {
                entry.pick = Pick::Items;
            }
            entry.ids = Some(ids);
        }
        let entry = entry.normalized();
        let inputs: Vec<Option<String>> = inputs.map_or(vec![None], |list| list.into_iter().map(Some).collect());
        let kinds: Vec<Option<WizardKind>> = if kinds.len() == 3 { vec![None] } else { kinds.into_iter().map(Some).collect() };
        for input in &inputs {
            for kind in &kinds {
                let list = self.cells.entry(CellKey { input: input.clone(), kind: *kind }).or_default();
                add_entry(list, entry.clone());
            }
        }
        Ok(())
    }

    /// The filter text: one name, or everything between one pair of brackets.
    pub fn write(&self) -> String {
        // cells with the same content go together
        let mut sets: Vec<(Vec<Entry>, BTreeMap<Option<String>, Vec<Option<WizardKind>>>)> = vec![];
        for (key, entries) in &self.cells {
            let entries: Vec<Entry> = entries.iter().map(Entry::normalized).collect();
            if entries.is_empty() {
                continue;
            }
            // the url of a series differs from the others
            let by_id = entries.iter().any(|e| e.ids.is_some() || !e.drop.is_empty());
            let series = |k: Option<WizardKind>| k == Some(WizardKind::Series);
            let found = sets.iter_mut().find(|(other, by)| {
                *other == entries && (!by_id || by.values().flatten().all(|k| series(*k) == series(key.kind)))
            });
            match found {
                Some((_, by)) => by.entry(key.input.clone()).or_default().push(key.kind),
                None => sets.push((entries, BTreeMap::from([(key.input.clone(), vec![key.kind])]))),
            }
        }
        let mut terms: Vec<String> = self.refs.iter().map(|name| format!("(!{name}!)")).collect();
        for (entries, by) in &sets {
            let mut shapes: Vec<(&Vec<Option<WizardKind>>, Vec<&Option<String>>)> = vec![];
            for (input, kinds) in by {
                match shapes.iter_mut().find(|(k, _)| *k == kinds) {
                    Some((_, inputs)) => inputs.push(input),
                    None => shapes.push((kinds, vec![input])),
                }
            }
            for (kinds, inputs) in shapes {
                let mut parts = vec![];
                if !inputs.contains(&&None) {
                    let list: Vec<String> = inputs.iter().filter_map(|i| i.as_ref()).map(|i| comparison("Input", &exact(i))).collect();
                    parts.push(joined(&list, "OR"));
                }
                if !kinds.contains(&None) {
                    let list: Vec<String> = kinds.iter().flatten().map(|k| format!("Type = {}", k.as_str())).collect();
                    parts.push(joined(&list, "OR"));
                }
                let texts: Vec<Vec<String>> = entries.iter().map(|e| entry_text(e, kinds.first().copied().flatten())).collect();
                if texts.iter().all(|t| !t.is_empty()) {
                    if let [one] = &texts[..] {
                        parts.extend(one.clone());
                    } else {
                        let list: Vec<String> = texts.iter().map(|t| joined(t, "AND")).collect();
                        parts.push(format!("(\n    {}\n  )", list.join(" OR\n    ")));
                    }
                }
                if parts.is_empty() {
                    parts.push(comparison("Group", ".*"));
                }
                terms.push(joined(&parts, "AND"));
            }
        }
        match &terms[..] {
            [] => String::new(),
            [one] if self.refs.len() == 1 => format!("!{}!", one.trim_matches(['(', ')', '!'])),
            [one] if one.starts_with('(') => one.replace("\n  ", "\n"),
            [one] => one.clone(),
            many => format!("(\n  {}\n)", many.join(" OR\n  ")),
        }
    }

    /// The same content, whatever the order in which it was made.
    pub fn same_as(&self, other: &Self) -> bool {
        let canon = |tree: &Self| {
            let mut tree = tree.clone();
            tree.simplify();
            for entries in tree.cells.values_mut() {
                entries.sort();
            }
            tree.refs.sort();
            tree
        };
        canon(self) == canon(other)
    }

    /// Leaves out what is in the filter twice, and empty parts.
    fn simplify(&mut self) {
        for entries in self.cells.values_mut() {
            *entries = entries.iter().map(Entry::normalized).collect();
            if entries.contains(&Entry::new(Pick::All)) {
                *entries = vec![Entry::new(Pick::All)];
            }
        }
        let all = self.cells.clone();
        for (key, entries) in &mut self.cells {
            entries.retain(|entry| {
                !all.iter().any(|(wide, other)| {
                    wide != key
                        && (wide.input.is_none() || wide.input == key.input)
                        && (wide.kind.is_none() || wide.kind == key.kind)
                        && (other.contains(entry) || other.contains(&Entry::new(Pick::All)))
                })
            });
        }
        self.cells.retain(|_, entries| !entries.is_empty());
    }

    pub fn is_empty(&self) -> bool { self.refs.is_empty() && self.cells.values().all(Vec::is_empty) }

    pub fn all_inputs(&self) -> bool { self.cells.keys().any(|k| k.input.is_none()) }

    pub fn input_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.cells.keys().filter_map(|k| k.input.clone()).collect();
        names.dedup();
        names
    }

    /// "All inputs" becomes one part per input, with the same content.
    pub fn split_inputs(&mut self, inputs: &[(String, Vec<WizardKind>)]) {
        for (key, entries) in std::mem::take(&mut self.cells) {
            if key.input.is_some() {
                merge_cell(&mut self.cells, key, entries);
                continue;
            }
            for (name, kinds) in inputs {
                if key.kind.is_none_or(|k| kinds.contains(&k)) {
                    merge_cell(&mut self.cells, CellKey::new(Some(name), key.kind), entries.clone());
                }
            }
        }
    }

    /// Everything counts for all inputs from now on.
    pub fn join_inputs(&mut self) {
        for (key, entries) in std::mem::take(&mut self.cells) {
            merge_cell(&mut self.cells, CellKey { input: None, kind: key.kind }, entries);
        }
        if self.cells.is_empty() {
            self.cells.insert(CellKey::default(), vec![]);
        }
    }

    /// "All types" of an input becomes one part per type. `kinds` tells which types an input has.
    pub fn split_kinds(&mut self, input: Option<&str>, kinds: &[WizardKind]) {
        if let Some(entries) = self.cells.remove(&CellKey::new(input, None)) {
            for kind in kinds {
                merge_cell(&mut self.cells, CellKey::new(input, Some(*kind)), entries.clone());
            }
        }
    }

    pub fn join_kinds(&mut self, input: Option<&str>) {
        let mut all = self.cells.remove(&CellKey::new(input, None)).unwrap_or_default();
        for kind in WizardKind::ALL {
            for entry in self.cells.remove(&CellKey::new(input, Some(kind))).unwrap_or_default() {
                add_entry(&mut all, entry);
            }
        }
        self.cells.insert(CellKey::new(input, None), all);
    }

    fn lists_mut<'a>(&'a mut self, input: &'a str, kind: WizardKind) -> impl Iterator<Item = &'a mut Vec<Entry>> + 'a {
        self.cells
            .iter_mut()
            .filter(move |(key, _)| key.has_kind(kind) && key.input.as_ref().is_none_or(|i| i == input))
            .map(|(_, list)| list)
    }

    /// Takes one item in or out. The types and inputs have to be split already.
    pub fn set_item(&mut self, input: &str, kind: WizardKind, group: &str, id: u32, name: &str, on: bool) {
        if on {
            let mut taken = false;
            for list in self.lists_mut(input, kind) {
                for entry in list.iter_mut() {
                    entry.drop.retain(|i| *i != id);
                    taken |= entry.takes(group, id, name);
                }
            }
            if !taken {
                let mut item = Entry::new(Pick::Items);
                item.ids = Some(vec![id]);
                if self.lists_mut(input, kind).next().is_none() {
                    self.cells.insert(CellKey::new(Some(input), Some(kind)), vec![]);
                }
                if let Some(list) = self.lists_mut(input, kind).next() {
                    add_entry(list, item);
                }
            }
        } else {
            for list in self.lists_mut(input, kind) {
                for entry in list.iter_mut() {
                    if let Some(ids) = &mut entry.ids {
                        ids.retain(|i| *i != id);
                    } else if entry.covers(group) && !entry.drop.contains(&id) {
                        entry.drop.push(id);
                    }
                }
                list.retain(|e| e.ids.as_ref().is_none_or(|ids| !ids.is_empty()));
            }
        }
    }

    /// Forgets a single item in every part.
    pub fn forget_item(&mut self, kind: WizardKind, id: u32) {
        for (key, list) in &mut self.cells {
            if key.has_kind(kind) {
                for ids in list.iter_mut().filter_map(|e| e.ids.as_mut()) {
                    ids.retain(|i| *i != id);
                }
                list.retain(|e| e.ids.as_ref().is_none_or(|ids| !ids.is_empty()));
            }
        }
    }
}

fn merge_cell(cells: &mut BTreeMap<CellKey, Vec<Entry>>, key: CellKey, entries: Vec<Entry>) {
    let list = cells.entry(key).or_default();
    for entry in entries {
        add_entry(list, entry);
    }
}

/// Adds an entry; single items come together in one entry and nothing is there twice.
pub fn add_entry(list: &mut Vec<Entry>, entry: Entry) {
    if entry.pick == Pick::Items {
        if let Some(ids) = list.iter_mut().find(|e| e.pick == Pick::Items).and_then(|e| e.ids.as_mut()) {
            ids.extend(entry.ids.unwrap_or_default());
            ids.sort_unstable();
            ids.dedup();
            return;
        }
    }
    if !list.iter().any(|e| e.normalized() == entry.normalized()) {
        list.push(entry);
    }
}

/// Gives a rule another pattern.
pub fn set_pattern(list: &mut Vec<Entry>, at: usize, pattern: &str) {
    if at >= list.len() {
        return;
    }
    let mut entry = list.remove(at);
    entry.pick = pick_of(pattern);
    if matches!(entry.pick, Pick::Group(_)) {
        entry.except.clear();
    }
    if !list.iter().any(|e| e.normalized() == entry.normalized()) {
        list.insert(at, entry);
    }
}

/// Ticks or unticks a group.
pub fn set_group(list: &mut Vec<Entry>, group: &str, on: bool) {
    let pattern = exact(group);
    if on {
        for entry in list.iter_mut() {
            entry.except.retain(|p| *p != pattern);
        }
        if !list.iter().any(|e| e.ids.is_none() && e.covers(group)) {
            list.push(Entry::new(Pick::Group(group.to_string())));
        }
    } else {
        list.retain(|e| e.pick != Pick::Group(group.to_string()));
        for entry in list.iter_mut().filter(|e| e.covers(group) && e.ids.is_none()) {
            entry.except.push(pattern.clone());
        }
    }
}

/// Takes a group in as a whole, without exceptions for the given items, or leaves it out.
pub fn set_whole_group(list: &mut Vec<Entry>, group: &str, ids: &[u32], on: bool) {
    for entry in list.iter_mut() {
        if let Some(own) = &mut entry.ids {
            own.retain(|i| !ids.contains(i));
        }
        entry.drop.retain(|i| !ids.contains(i));
    }
    list.retain(|e| e.ids.as_ref().is_none_or(|own| !own.is_empty()));
    set_group(list, group, on);
    if on && !list.iter().any(|e| e.ids.is_none() && e.text.is_empty() && e.covers(group)) {
        list.push(Entry::new(Pick::Group(group.to_string())));
    }
}

fn entry_text(entry: &Entry, kind: Option<WizardKind>) -> Vec<String> {
    let mut parts = vec![];
    match &entry.pick {
        Pick::Group(name) => parts.push(comparison("Group", &exact(name))),
        Pick::Rule(pattern) => parts.push(comparison("Group", pattern)),
        Pick::All | Pick::Items => {}
    }
    if let Some(ids) = &entry.ids {
        parts.push(comparison("Url", &id_pattern(kind, ids)));
    }
    parts.extend(entry.except.iter().map(|p| format!("NOT ({})", comparison("Group", p))));
    if !entry.drop.is_empty() {
        parts.push(format!("NOT ({})", comparison("Url", &id_pattern(kind, &entry.drop))));
    }
    parts.extend(entry.text.iter().map(|t| {
        let text = t.condition();
        if t.not { format!("NOT ({text})") } else { text }
    }));
    parts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::foundation::{prepare_templates, ValueProvider};
    use crate::model::{PlaylistItem, PlaylistItemHeader, TemplateValue, XtreamCluster};
    use crate::utils::Internable;

    fn templates() -> Vec<PatternTemplate> {
        let t = |name: &str, value: &str| PatternTemplate {
            name: name.to_string(),
            value: TemplateValue::Single(value.to_string()),
            placeholder: String::new(),
        };
        let mut list = vec![
            t("open", r#"Group ~ "NEWS" AND Type = live"#),
            t("sealed", r#"(Group ~ "NEWS" AND Type = live)"#),
            t("either", r#"Group ~ "^XX\| NEWS$" OR Group ~ "MOVIES""#),
            PatternTemplate {
                name: "a_list".to_string(),
                value: TemplateValue::Multi(vec!["^a$".to_string(), "^b$".to_string()]),
                placeholder: String::new(),
            },
        ];
        prepare_templates(&mut list).unwrap()
    }

    fn inputs() -> Vec<String> { ["demo_live", "demo_movies", "demo_all"].map(ToString::to_string).to_vec() }

    fn items() -> Vec<PlaylistItem> {
        let mut out = vec![];
        let mut id = 10;
        for input in ["demo_live", "demo_movies", "demo_all"] {
            for (cluster, kind) in [
                (XtreamCluster::Live, PlaylistItemType::Live),
                (XtreamCluster::Video, PlaylistItemType::Video),
                (XtreamCluster::Series, PlaylistItemType::SeriesInfo),
            ] {
                for group in ["XX| NEWS", "XX| SPORTS", "YY| MOVIES 4K", "A!B!C \"x\""] {
                    for name in ["Channel One", "Sports One HD", "4K Two"] {
                        id += 1;
                        let url = match kind {
                            PlaylistItemType::Live => format!("http://p/live/u/p/{id}.ts"),
                            PlaylistItemType::Video => format!("http://p/movie/u/p/{id}.mkv"),
                            _ => format!("http://p/player_api.php?action=get_series_info&series_id={id}"),
                        };
                        out.push(PlaylistItem {
                            header: PlaylistItemHeader {
                                id: id.to_string().intern(),
                                name: name.into(),
                                title: name.into(),
                                group: group.intern(),
                                input_name: input.intern(),
                                url: url.into(),
                                xtream_cluster: cluster,
                                item_type: kind,
                                ..Default::default()
                            },
                        });
                    }
                }
            }
        }
        out
    }

    fn chosen(text: &str, items: &[PlaylistItem]) -> Vec<String> {
        let filter = get_filter(text, Some(&templates())).unwrap_or_else(|e| panic!("{e}: {text}"));
        items
            .iter()
            .filter(|pli| filter.filter(&ValueProvider { pli, match_as_ascii: false }))
            .map(|i| i.header.id.to_string())
            .collect()
    }

    fn check(text: &str, items: &[PlaylistItem]) -> FilterTree {
        let tree = FilterTree::read(text, &templates(), &inputs()).unwrap_or_else(|e| panic!("{e}: {text}"));
        let written = tree.write();
        if written.is_empty() {
            assert!(chosen(text, items).is_empty(), "{text}");
            return tree;
        }
        assert_eq!(chosen(text, items), chosen(&written, items), "{text}\n=> {written}");
        let again = FilterTree::read(&written, &templates(), &inputs()).unwrap();
        assert!(again.same_as(&tree), "{text}\n=> {written}\n{tree:?}\n{again:?}");
        // it may be pasted next to anything
        assert!(!has_top(&written, "and") && !has_top(&written, "or"), "{written}");
        tree
    }

    #[test]
    fn known_shapes_keep_their_items() {
        let items = items();
        for text in [
            r#"Group ~ "NEWS" OR Group ~ "SPORTS|4K""#,
            r#"Input ~ "demo_movies" AND (Group ~ "XX\|.*" OR Group ~ "YY\|.*")"#,
            r#"((Group ~ "NEWS" OR Group ~ "MOVIES") AND Input ~ "demo_all")"#,
            r#"Group ~ ".*""#,
            r#"Type = live AND NOT (Group ~ "SPORT" OR Name ~ "HD$")"#,
            r#"Group ~ "NEWS" AND Type = live OR Type = vod"#,
            r#"NOT (Type = vod) AND Group ~ "^XX\| NEWS$""#,
            r#"NOT (Type = live AND Group ~ "XX")"#,
            r#"Url ~ "/(11|12)(\.[A-Za-z0-9]+)?$" OR Url ~ "series_id=(35|36)$""#,
            r#"Type = series AND NOT (Url ~ "series_id=35$") AND Group ~ "NEWS""#,
            r#"NOT (Url ~ "series_id=(35|36)$")"#,
            r#"Type = series AND Url ~ "/(35)$""#,
            r#"!open! OR Type = vod"#,
            r#"!sealed! OR (Type = vod AND !either!)"#,
            r#"!either! OR !open!"#,
            r#"(!open!) OR (!either!)"#,
            r#"Input ~ "gone" AND Type = live"#,
            r#"Group ~ "\x21B\x21""#,
            r#"Group = "xx| news" OR Input = "DEMO_ALL""#,
            r#"Input != "demo_all" AND Group STARTSWITH "yy|" AND Name CONTAINS "one""#,
            r#"Group IN ["XX| News", "XX| SPORTS"] AND NOT (Name IN ["channel one", "4k two"])"#,
            r#"Group != "XX| NEWS" AND Type = live"#,
            r#"NOT (Group = "XX| NEWS" OR Name CONTAINS "a.b\"c")"#,
            r#"Year > 2020 OR Genre IS EMPTY AND Type = vod"#,
            r#"NOT (Rating >= 7.5) AND Epgid IS NOT EMPTY OR Group ~ "NEWS""#,
            r#"Caption = "channel one" OR Caption != "4K Two" AND Group = "Ünter""#,
        ] {
            check(text, &items);
        }
    }

    #[test]
    fn comparisons_that_ignore_case_are_rules_and_the_rest_stays_as_it_is() {
        let entries = |text: &str| -> Vec<Entry> {
            let tree = FilterTree::read(text, &[], &inputs()).unwrap();
            tree.cells.into_values().flatten().collect()
        };
        // a tick would be exact
        assert_eq!(entries(r#"Group = "XX| News""#)[0].pick, Pick::Rule(r"(?i)^XX\| News$".to_string()));
        let fixed = &entries(r#"Group ~ "NEWS" AND NOT (Year > 2020)"#)[0].text[0];
        assert!(fixed.is_fixed() && fixed.not && fixed.condition() == "Year > 2020", "{fixed:?}");
        let tree = FilterTree::read(r#"Input IN ["Demo_Live", "demo_all"]"#, &[], &inputs()).unwrap();
        assert_eq!(tree.input_names(), ["demo_all", "demo_live"]);
        let err = FilterTree::read(r#"plugin.sports.is_match("x")"#, &[], &inputs()).unwrap_err();
        assert!(err.contains("sports"), "{err}");
    }

    #[test]
    fn templates_stay_references_only_when_that_is_safe() {
        let items = items();
        let refs = |text: &str| check(text, &items).refs;
        assert_eq!(refs("!open!"), ["open"]);
        assert_eq!(refs("(!open!) OR (!either!)"), ["open", "either"]);
        assert_eq!(refs("!sealed! OR !open!"), ["sealed", "open"]);
        // `!open! OR x` means `NEWS AND (live OR x)`
        assert!(refs(r#"!open! OR Type = vod"#).is_empty());
        assert_eq!(filter_names("!open!  OR (!either!)").unwrap(), ["open", "either"]);
        assert_eq!(filter_names(r#"!open! OR Type = vod"#), None);
        assert_eq!(filter_of_names(&["a".to_string(), "b".to_string()]), "(!a!) OR (!b!)");
    }

    #[test]
    fn random_filters_keep_their_items() {
        let items = items();
        let mut seed: u64 = 7;
        let mut pick = |n: u64| {
            seed = seed * 48271 % 2_147_483_647;
            seed % n
        };
        const LEAVES: [&str; 18] = [
            "Type = live", "Type = vod", "Type = series", r#"Input ~ "^demo_live$""#, r#"Input ~ "demo""#, r#"Input ~ "all""#,
            r#"Group ~ "^XX\| NEWS$""#, r#"Group ~ "XX""#, r#"Group ~ "4K|""#, r#"Name ~ "HD""#, r#"Url ~ "/(11|23|60)(\.[A-Za-z0-9]+)?$""#,
            r#"Url ~ "series_id=(35|36|70)$""#, "!either!",
            r#"Group = "xx| NEWS""#, r#"Group != "XX| news""#, r#"Name IN ["4k two", "channel one"]"#, "Year > 2020",
            r#"Input STARTSWITH "Demo_l""#,
        ];
        fn make(depth: u32, pick: &mut dyn FnMut(u64) -> u64) -> String {
            if depth == 0 || pick(4) == 0 {
                return LEAVES[pick(18) as usize].to_string();
            }
            if pick(5) == 0 {
                return format!("NOT ({})", make(depth - 1, pick));
            }
            let op = if pick(2) == 0 { "AND" } else { "OR" };
            format!("({}) {op} ({})", make(depth - 1, pick), make(depth - 1, pick))
        }
        for _ in 0..400 {
            let text = make(3, &mut pick);
            // the parser takes the text between two `!=` for a template name
            if text.matches("!=").count() < 2 {
                check(&text, &items);
            }
        }
    }

    #[test]
    fn names_with_special_characters() {
        let items = items();
        let name = "A!B!C \"x\"";
        assert_eq!(describe(&exact(name)), (PatternOp::Is, name.to_string()));
        let mut tree = FilterTree::default();
        tree.cells.insert(CellKey::new(None, Some(WizardKind::Live)), vec![Entry::new(Pick::Group(name.to_string()))]);
        assert_eq!(chosen(&tree.write(), &items).len(), 9);
        check(&tree.write(), &items);
    }

    #[test]
    fn patterns_are_described_and_repaired() {
        assert_eq!(describe(r"^XX\| N"), (PatternOp::Starts, "XX| N".to_string()));
        assert_eq!(describe(r"XX\|.*"), (PatternOp::Contains, "XX|".to_string()));
        assert_eq!(describe("One$"), (PatternOp::Ends, "One".to_string()));
        assert_eq!(describe("A|B").0, PatternOp::Regex);
        assert!(matches_everything("NEWS|4K|") && !matches_everything(&literal_pipes("NEWS|4K|")));
        for op in [PatternOp::Starts, PatternOp::Contains, PatternOp::Ends, PatternOp::Is] {
            assert_eq!(describe(&op.pattern("a.b| (c)")), (op, "a.b| (c)".to_string()));
        }
    }

    #[test]
    fn ticks_exceptions_and_single_items() {
        let items = items();
        let mut tree = check(r#"Type = live AND Group ~ "^XX""#, &items);
        let key = CellKey::new(None, Some(WizardKind::Live));
        let list = tree.cells.get_mut(&key).unwrap();
        set_group(list, "XX| SPORTS", false);
        assert_eq!(chosen(&tree.write(), &items).len(), 9);
        // 11 = first item of demo_live: out and in again
        tree.set_item("demo_live", WizardKind::Live, "XX| NEWS", 11, "Channel One", false);
        assert_eq!(chosen(&tree.write(), &items).len(), 8);
        tree.set_item("demo_live", WizardKind::Live, "XX| NEWS", 11, "Channel One", true);
        assert_eq!(chosen(&tree.write(), &items).len(), 9);
        // an item of a group that is not chosen becomes a single item
        tree.set_item("demo_live", WizardKind::Live, "XX| SPORTS", 14, "Channel One", true);
        assert!(chosen(&tree.write(), &items).contains(&"14".to_string()));
        check(&tree.write(), &items);
        tree.set_item("demo_live", WizardKind::Live, "XX| SPORTS", 14, "Channel One", false);
        assert_eq!(chosen(&tree.write(), &items).len(), 9);
        let list = tree.cells.get_mut(&key).unwrap();
        set_whole_group(list, "XX| SPORTS", &[14, 15, 16], true);
        assert_eq!(chosen(&tree.write(), &items).len(), 18);
        set_pattern(tree.cells.get_mut(&key).unwrap(), 0, &exact("XX| NEWS"));
        assert_eq!(chosen(&tree.write(), &items).len(), 9);
        check(&tree.write(), &items);
    }

    #[test]
    fn splitting_and_joining_inputs_and_types() {
        let items = items();
        let mut tree = check(r#"Group ~ "NEWS""#, &items);
        let before = chosen(&tree.write(), &items);
        let all: Vec<(String, Vec<WizardKind>)> = inputs().into_iter().map(|i| (i, WizardKind::ALL.to_vec())).collect();
        tree.split_inputs(&all);
        for name in inputs() {
            tree.split_kinds(Some(&name), &WizardKind::ALL);
        }
        assert_eq!((tree.cells.len(), chosen(&tree.write(), &items)), (9, before.clone()));
        for name in inputs() {
            tree.join_kinds(Some(&name));
        }
        tree.join_inputs();
        assert_eq!((tree.cells.len(), chosen(&tree.write(), &items)), (1, before));
    }

    #[test]
    fn invalid_and_too_large_filters_are_refused() {
        assert!(FilterTree::read(r#"Group ~ "a" AND"#, &templates(), &inputs()).is_err());
        assert!(FilterTree::read("!nothing!", &templates(), &inputs()).is_err());
        let wide = |f: &str| format!("({})", (0..60).map(|i| format!("{f} ~ \"{i}\"")).collect::<Vec<_>>().join(" OR "));
        assert!(FilterTree::read(&format!("{} AND {}", wide("Group"), wide("Name")), &templates(), &inputs()).is_err());
    }
}
