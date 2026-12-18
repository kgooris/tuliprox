//! A target filter as the filter builder shows it: an `OR` of blocks, each block an `AND` of rules.
//!
//! The filter text stays the single source of truth. A filter which does not fit the model is kept
//! as one `Raw` rule and is never rewritten. The grammar groups `a AND b OR c` to the right and
//! templates are pasted in as plain text, so every block with several rules is written in
//! parentheses and templates whose text would change the meaning are wrapped as well.

use crate::foundation::apply_templates_to_pattern_single;
use crate::model::PatternTemplate;

/// What follows a channel id in a stream url.
const ID_SUFFIX: &str = r"(\.[A-Za-z0-9]+)?$";

pub const FIELDS: [&str; 6] = ["Group", "Name", "Title", "Url", "Input", "Caption"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleOp {
    Contains,
    Starts,
    Ends,
    Equals,
    Regex,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilterRule {
    /// `!name!`
    Template(String),
    /// `[NOT] Field ~ "regex"`
    Field { not: bool, field: String, op: RuleOp, value: String },
    /// individually picked channels of one input: `[NOT] (Input ~ "^x$" AND Url ~ "/(1|2)...")`
    Pick { not: bool, input: String, ids: Vec<u32> },
    /// anything else, never changed
    Raw(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FilterModel {
    pub blocks: Vec<Vec<FilterRule>>,
    /// the whole filter could not be split and is kept as one raw rule
    pub whole: bool,
}

const META: &str = ".*+?^${}()|[]\\";

pub fn escape_regex(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        if META.contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn unescape_regex(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(n) = chars.next() {
                out.push(n);
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// No regex meta characters besides escaped ones.
fn is_plain(value: &str) -> bool {
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            chars.next();
        } else if META.contains(c) {
            return false;
        }
    }
    true
}

impl RuleOp {
    pub fn to_regex(self, value: &str) -> String {
        match self {
            Self::Contains => escape_regex(value),
            Self::Starts => format!("^{}", escape_regex(value)),
            Self::Ends => format!("{}$", escape_regex(value)),
            Self::Equals => format!("^{}$", escape_regex(value)),
            Self::Regex => value.to_string(),
        }
    }

    /// The operator and value which produce exactly this regex.
    pub fn from_regex(regex: &str) -> (Self, String) {
        if let Some(inner) = regex.strip_prefix('^').and_then(|r| r.strip_suffix('$')) {
            if is_plain(inner) {
                return (Self::Equals, unescape_regex(inner));
            }
        }
        if let Some(inner) = regex.strip_prefix('^') {
            if is_plain(inner) {
                return (Self::Starts, unescape_regex(inner));
            }
        }
        if let Some(inner) = regex.strip_suffix('$') {
            if is_plain(inner) && !inner.ends_with('\\') {
                return (Self::Ends, unescape_regex(inner));
            }
        }
        if is_plain(regex) {
            return (Self::Contains, unescape_regex(regex));
        }
        (Self::Regex, regex.to_string())
    }
}

fn is_word(c: char) -> bool { c.is_alphanumeric() || c == '_' }

/// Ranges (trimmed) of the parts of `text` separated by the top level keyword `kw` (`or` / `and`),
/// ignoring quoted text, parentheses and `!placeholders!`.
fn split_top(text: &str, kw: &str) -> Vec<(usize, usize)> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut cuts: Vec<(usize, usize)> = vec![];
    let mut depth = 0i32;
    let mut i = 0;
    while i < chars.len() {
        let (pos, c) = chars[i];
        match c {
            '"' => {
                i += 1;
                while i < chars.len() {
                    match chars[i].1 {
                        '\\' if chars.get(i + 1).is_some_and(|(_, n)| *n == '"') => i += 2,
                        '"' => break,
                        _ => i += 1,
                    }
                }
            }
            '!' => {
                let mut j = i + 1;
                while j < chars.len() && is_word(chars[j].1) {
                    j += 1;
                }
                if j > i + 1 && chars.get(j).is_some_and(|(_, n)| *n == '!') {
                    i = j;
                }
            }
            '(' => depth += 1,
            ')' => depth -= 1,
            c if depth == 0 && c.is_alphabetic() && (i == 0 || !is_word(chars[i - 1].1)) => {
                let mut j = i;
                while j < chars.len() && is_word(chars[j].1) {
                    j += 1;
                }
                let end = chars.get(j).map_or(text.len(), |(p, _)| *p);
                if text[pos..end].eq_ignore_ascii_case(kw) {
                    cuts.push((pos, end));
                }
                i = j - 1;
            }
            _ => {}
        }
        i += 1;
    }
    let mut parts = vec![];
    let mut start = 0;
    for (cut_start, cut_end) in cuts {
        parts.push((start, cut_start));
        start = cut_end;
    }
    parts.push((start, text.len()));
    parts
        .into_iter()
        .map(|(s, e)| {
            let slice = &text[s..e];
            let start = s + (slice.len() - slice.trim_start().len());
            (start, start + slice.trim().len())
        })
        .collect()
}

fn parts<'a>(text: &'a str, kw: &str) -> Vec<&'a str> {
    split_top(text, kw).into_iter().map(|(s, e)| &text[s..e]).collect()
}

fn has_top(text: &str, kw: &str) -> bool { split_top(text, kw).len() > 1 }

/// Removes one pair of outer parentheses when they enclose the whole text.
fn unwrap_parens(text: &str) -> &str {
    let text = text.trim();
    if !(text.starts_with('(') && text.ends_with(')')) {
        return text;
    }
    let mut depth = 0i32;
    let mut quoted = false;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if quoted {
            match c {
                '\\' => {
                    chars.next();
                }
                '"' => quoted = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => quoted = true,
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 && i < text.len() - 1 {
                    return text;
                }
            }
            _ => {}
        }
    }
    text[1..text.len() - 1].trim()
}

fn strip_prefix_ci<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    (text.len() >= prefix.len() && text.is_char_boundary(prefix.len()) && text[..prefix.len()].eq_ignore_ascii_case(prefix))
        .then(|| &text[prefix.len()..])
}

/// `NOT` followed by whitespace or `(`.
fn strip_not(text: &str) -> (bool, &str) {
    match strip_prefix_ci(text, "not") {
        Some(rest) if rest.starts_with(|c: char| c.is_whitespace() || c == '(') => (true, rest.trim_start()),
        _ => (false, text),
    }
}

fn parse_quoted(text: &str) -> Option<String> {
    let inner = text.strip_prefix('"')?.strip_suffix('"')?;
    // no unescaped quote inside
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '"' => return None,
            _ => {}
        }
    }
    Some(inner.replace("\\\"", "\""))
}

fn quote(regex: &str) -> String { format!("\"{}\"", regex.replace('"', "\\\"")) }

fn parse_field_rule(text: &str) -> Option<(String, String)> {
    let word_end = text.find(|c: char| !c.is_alphabetic()).unwrap_or(text.len());
    let field = FIELDS.iter().find(|f| f.eq_ignore_ascii_case(&text[..word_end]))?;
    let rest = text[word_end..].trim_start().strip_prefix('~')?.trim_start();
    Some(((*field).to_string(), parse_quoted(rest)?))
}

fn parse_pick(text: &str) -> Option<FilterRule> {
    let (not, rest) = strip_not(text.trim());
    let inner = rest.strip_prefix('(')?.strip_suffix(')')?;
    let [first, second] = parts(inner, "and")[..] else { return None };
    let (field, regex) = parse_field_rule(first)?;
    if field != "Input" {
        return None;
    }
    let input = regex.strip_prefix('^')?.strip_suffix('$')?;
    if !is_plain(input) {
        return None;
    }
    let (field, regex) = parse_field_rule(second)?;
    if field != "Url" {
        return None;
    }
    let list = regex.strip_prefix("/(")?;
    let (ids, suffix) = list.split_once(')')?;
    if suffix != ID_SUFFIX && suffix != r"(\.\w+)?$" {
        return None;
    }
    let ids: Option<Vec<u32>> = ids.split('|').map(|i| i.parse().ok()).collect();
    Some(FilterRule::Pick { not, input: unescape_regex(input), ids: ids? })
}

fn parse_rule(text: &str) -> FilterRule {
    let text = text.trim();
    if let Some(pick) = parse_pick(text) {
        return pick;
    }
    let inner = unwrap_parens(text);
    if let Some(name) = inner.strip_prefix('!').and_then(|t| t.strip_suffix('!')) {
        if !name.is_empty() && name.chars().all(is_word) {
            return FilterRule::Template(name.to_string());
        }
    }
    let (not, rest) = strip_not(text);
    if let Some((field, regex)) = parse_field_rule(rest) {
        let (op, value) = RuleOp::from_regex(&regex);
        return FilterRule::Field { not, field, op, value };
    }
    FilterRule::Raw(text.to_string())
}

impl FilterModel {
    pub fn parse(text: &str) -> Self {
        let text = text.trim();
        if text.is_empty() {
            return Self::default();
        }
        let ors = parts(text, "or");
        // `a AND b OR c` without parentheses groups to the right: leave it alone
        if ors.len() > 1 && has_top(text, "and") {
            return Self { blocks: vec![vec![FilterRule::Raw(text.to_string())]], whole: true };
        }
        let blocks = ors
            .into_iter()
            .map(|term| {
                if let Some(pick) = parse_pick(term) {
                    return vec![pick];
                }
                let inner = unwrap_parens(term);
                let ands = parts(inner, "and");
                if ands.len() > 1 && has_top(inner, "or") {
                    return vec![FilterRule::Raw(term.to_string())];
                }
                if ands.len() > 1 {
                    ands.into_iter().map(parse_rule).collect()
                } else {
                    vec![parse_rule(term)]
                }
            })
            .collect();
        Self { blocks, whole: false }
    }

    pub fn is_empty(&self) -> bool { self.blocks.iter().all(Vec::is_empty) }

    /// The filter text. `templates` must be prepared (see `prepare_templates`).
    pub fn to_text(&self, templates: &[PatternTemplate]) -> String {
        let blocks: Vec<&Vec<FilterRule>> = self.blocks.iter().filter(|b| !b.is_empty()).collect();
        let several = blocks.len() > 1;
        blocks
            .iter()
            .map(|block| {
                let joined = block
                    .iter()
                    .map(|rule| {
                        let text = rule_text(rule);
                        let expansion = match rule {
                            FilterRule::Template(name) => {
                                apply_templates_to_pattern_single(&format!("!{name}!"), Some(templates)).unwrap_or_default()
                            }
                            FilterRule::Raw(raw) => raw.clone(),
                            _ => String::new(),
                        };
                        let wrapped = text.starts_with('(') && text.ends_with(')') && unwrap_parens(&text) != text;
                        let needs = matches!(rule, FilterRule::Template(_) | FilterRule::Raw(_))
                            && !wrapped
                            && ((block.len() > 1 && has_top(&expansion, "or")) || (several && has_top(&expansion, "and")));
                        if needs { format!("({text})") } else { text }
                    })
                    .collect::<Vec<_>>()
                    .join(" AND ");
                if block.len() > 1 && several { format!("({joined})") } else { joined }
            })
            .collect::<Vec<_>>()
            .join(" OR ")
    }
}

pub fn rule_text(rule: &FilterRule) -> String {
    match rule {
        FilterRule::Template(name) => format!("!{name}!"),
        FilterRule::Raw(text) => text.clone(),
        FilterRule::Field { not, field, op, value } => {
            format!("{}{field} ~ {}", if *not { "NOT " } else { "" }, quote(&op.to_regex(value)))
        }
        FilterRule::Pick { not, input, ids } => {
            let mut ids = ids.clone();
            ids.sort_unstable();
            ids.dedup();
            let list = ids.iter().map(ToString::to_string).collect::<Vec<_>>().join("|");
            format!(
                "{}(Input ~ {} AND Url ~ {})",
                if *not { "NOT " } else { "" },
                quote(&format!("^{}$", escape_regex(input))),
                quote(&format!("/({list}){ID_SUFFIX}"))
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::foundation::{get_filter, prepare_templates, ValueProvider};
    use crate::model::{PlaylistItem, PlaylistItemHeader, TemplateValue};
    use crate::utils::Internable;

    fn template(name: &str, value: &str) -> PatternTemplate {
        PatternTemplate { name: name.to_string(), value: TemplateValue::Single(value.to_string()), placeholder: String::new() }
    }

    fn templates() -> Vec<PatternTemplate> {
        let mut list = vec![
            template("tv", r#"Group ~ "BE" OR Group ~ "NL""#),
            template("movies", r#"Input ~ "movies" AND (Group ~ "EN" OR Group ~ "FR")"#),
            template("sport", r#"Group ~ "SPORT""#),
        ];
        prepare_templates(&mut list).unwrap()
    }

    fn roundtrip(text: &str) -> String { FilterModel::parse(text).to_text(&templates()) }

    fn item(group: &str, name: &str, input: &str, url: &str) -> PlaylistItem {
        PlaylistItem {
            header: PlaylistItemHeader {
                name: name.into(),
                group: group.intern(),
                input_name: input.intern(),
                url: url.into(),
                ..PlaylistItemHeader::default()
            },
        }
    }

    fn matches(filter: &str, group: &str, name: &str, input: &str, url: &str) -> bool {
        let filter = get_filter(filter, Some(&templates())).unwrap();
        let pli = item(group, name, input, url);
        filter.filter(&ValueProvider { pli: &pli, match_as_ascii: false })
    }

    #[test]
    fn plain_filters_read_back_unchanged() {
        for text in [
            r#"!tv! OR !sport!"#,
            r#"Group ~ "^EU- BE SPORTS$" OR Name ~ "^x""#,
            r#"(Group ~ "A" AND Name ~ "B") OR Group ~ "C""#,
            r#"Group ~ "A" AND NOT Name ~ "B""#,
            r#"NOT Group ~ "A""#,
        ] {
            assert_eq!(roundtrip(text), text, "{text}");
        }
    }

    #[test]
    fn operators_round_trip() {
        let model = FilterModel::parse(r#"Group ~ "^EU- BE$" OR Name ~ "^sp" OR Name ~ "x$" OR Name ~ "a\.b" OR Name ~ "a.*b""#);
        let ops: Vec<RuleOp> = model
            .blocks
            .iter()
            .map(|b| match &b[0] {
                FilterRule::Field { op, .. } => *op,
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(ops, [RuleOp::Equals, RuleOp::Starts, RuleOp::Ends, RuleOp::Contains, RuleOp::Regex]);
        assert_eq!(model.to_text(&templates()), r#"Group ~ "^EU- BE$" OR Name ~ "^sp" OR Name ~ "x$" OR Name ~ "a\.b" OR Name ~ "a.*b""#);
    }

    #[test]
    fn mixed_and_or_without_parentheses_stays_raw() {
        let model = FilterModel::parse(r#"Group ~ "A" OR Group ~ "B" AND Name ~ "C""#);
        assert!(model.whole);
        assert_eq!(model.to_text(&templates()), r#"Group ~ "A" OR Group ~ "B" AND Name ~ "C""#);
    }

    #[test]
    fn templates_get_parentheses_only_when_needed() {
        let t = templates();
        let model = FilterModel {
            blocks: vec![vec![FilterRule::Template("tv".into())], vec![FilterRule::Template("sport".into())]],
            whole: false,
        };
        assert_eq!(model.to_text(&t), "!tv! OR !sport!");
        let and_block = FilterModel {
            blocks: vec![vec![FilterRule::Template("tv".into()), FilterRule::Template("sport".into())]],
            whole: false,
        };
        assert_eq!(and_block.to_text(&t), "(!tv!) AND !sport!");
        let with_movies = FilterModel {
            blocks: vec![vec![FilterRule::Template("movies".into())], vec![FilterRule::Template("sport".into())]],
            whole: false,
        };
        assert_eq!(with_movies.to_text(&t), "(!movies!) OR !sport!");
    }

    #[test]
    fn written_filters_mean_what_the_blocks_say() {
        let t = templates();
        let model = FilterModel {
            blocks: vec![
                vec![FilterRule::Template("tv".into()), FilterRule::Template("sport".into())],
                vec![FilterRule::Template("movies".into())],
                vec![FilterRule::Field { not: false, field: "Name".into(), op: RuleOp::Starts, value: "zz".into() }],
            ],
            whole: false,
        };
        let text = model.to_text(&t);
        // (BE|NL) AND SPORT, or movies, or name starts with zz
        assert!(matches(&text, "BE SPORT", "a", "tv", ""));
        assert!(!matches(&text, "BE NEWS", "a", "tv", ""));
        assert!(matches(&text, "EN", "a", "movies", ""));
        assert!(!matches(&text, "EN", "a", "tv", ""));
        assert!(matches(&text, "X", "zz1", "tv", ""));
        assert_eq!(FilterModel::parse(&text).to_text(&t), text);
    }

    #[test]
    fn picked_channels_round_trip_and_match() {
        let rule = FilterRule::Pick { not: false, input: "tvlux_live".into(), ids: vec![360903, 360902] };
        let text = rule_text(&rule);
        assert_eq!(text, r#"(Input ~ "^tvlux_live$" AND Url ~ "/(360902|360903)(\.[A-Za-z0-9]+)?$")"#);
        assert_eq!(FilterModel::parse(&text).blocks, vec![vec![FilterRule::Pick { not: false, input: "tvlux_live".into(), ids: vec![360902, 360903] }]]);
        assert!(matches(&text, "G", "a", "tvlux_live", "http://h/live/u/p/360902.ts"));
        assert!(!matches(&text, "G", "a", "tvlux_live", "http://h/live/u/p/360904.ts"));
        let not = FilterRule::Pick { not: true, input: "tvlux_live".into(), ids: vec![5] };
        assert!(matches(&rule_text(&not), "G", "a", "tvlux_live", "http://h/live/u/p/6.ts"));
    }

    #[test]
    fn a_pick_next_to_a_group_stays_one_block() {
        let text = r#"(Group ~ "^EU- BE SPORTS$" AND NOT (Input ~ "^tvlux_live$" AND Url ~ "/(1|2)(\.[A-Za-z0-9]+)?$")) OR !sport!"#;
        let model = FilterModel::parse(text);
        assert_eq!(model.blocks.len(), 2);
        assert_eq!(model.blocks[0].len(), 2);
        assert!(matches!(model.blocks[0][1], FilterRule::Pick { not: true, .. }));
        assert_eq!(model.to_text(&templates()), text);
    }

    #[test]
    fn quotes_and_keywords_inside_values_do_not_split() {
        let text = r#"Group ~ "A OR B" OR Name ~ "say \"and\" go""#;
        let model = FilterModel::parse(text);
        assert_eq!(model.blocks.len(), 2);
        assert_eq!(model.to_text(&templates()), text);
    }

    #[test]
    fn unknown_things_are_kept_raw() {
        let text = r#"Type = live OR Group ~ "A""#;
        let model = FilterModel::parse(text);
        assert!(matches!(&model.blocks[0][0], FilterRule::Raw(t) if t == "Type = live"));
        assert_eq!(model.to_text(&templates()), text);
        assert!(FilterModel::parse("").is_empty());
    }
}
