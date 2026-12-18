//! The order of groups and channels of a target, as target `sort` rules.
//!
//! Only the rules in the shape written here are read and replaced; any other sort rule of the
//! target is kept as it is.

use crate::model::{ConfigSortDto, ConfigSortRuleDto, ItemField, SortOrder, SortTarget};

const ID_SUFFIX: &str = r"(\.[A-Za-z0-9]+)?$";
const ALL_GROUPS: &str = r#"Group ~ ".*""#;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OrderModel {
    /// group names, in the order they should come out
    pub groups: Vec<String>,
    /// per group: the ids (the number at the end of the stream url) in the order they should come out
    pub channels: Vec<(String, Vec<u32>)>,
}

/// A pattern matching exactly `value`, safe inside a quoted filter string.
pub fn exact_pattern(value: &str) -> String {
    format!("^{}$", regex::escape(value).replace('!', r"\x21").replace('"', r#"\""#))
}

fn unescape_pattern(pattern: &str) -> Option<String> {
    let inner = pattern.strip_prefix('^')?.strip_suffix('$')?.replace(r"\x21", "!").replace(r#"\""#, "\"");
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' { out.push(chars.next()?); } else { out.push(c); }
    }
    Some(out)
}

fn group_of_filter(filter: &str) -> Option<String> {
    let quoted = filter.strip_prefix(r#"Group ~ ""#)?.strip_suffix('"')?;
    unescape_pattern(quoted)
}

fn channel_id(entry: &str) -> Option<u32> {
    entry.strip_prefix('/')?.strip_suffix(ID_SUFFIX)?.parse().ok()
}

fn is_group_rule(rule: &ConfigSortRuleDto) -> bool {
    rule.target == SortTarget::Group
        && rule.field == ItemField::Group
        && rule.filter == ALL_GROUPS
        && rule.sequence.as_ref().is_some_and(|s| s.iter().all(|e| unescape_pattern(e).is_some()))
}

fn is_channel_rule(rule: &ConfigSortRuleDto) -> bool {
    rule.target == SortTarget::Channel
        && rule.field == ItemField::Url
        && group_of_filter(&rule.filter).is_some()
        && rule.sequence.as_ref().is_some_and(|s| s.iter().all(|e| channel_id(e).is_some()))
}

impl OrderModel {
    pub fn is_empty(&self) -> bool { self.groups.is_empty() && self.channels.is_empty() }

    pub fn from_sort(sort: Option<&ConfigSortDto>) -> Self {
        let mut model = Self::default();
        let Some(sort) = sort else { return model };
        for rule in &sort.rules {
            if is_group_rule(rule) {
                model.groups = rule.sequence.iter().flatten().filter_map(|e| unescape_pattern(e)).collect();
            } else if is_channel_rule(rule) {
                if let Some(group) = group_of_filter(&rule.filter) {
                    model.channels.push((group, rule.sequence.iter().flatten().filter_map(|e| channel_id(e)).collect()));
                }
            }
        }
        model
    }

    /// The sort block with this order in it: rules of this shape are replaced, others are kept.
    pub fn to_sort(&self, existing: Option<&ConfigSortDto>) -> Option<ConfigSortDto> {
        let mut sort = existing.cloned().unwrap_or_default();
        sort.rules.retain(|rule| !is_group_rule(rule) && !is_channel_rule(rule));
        let rule = |target, field, filter: String, sequence: Vec<String>| ConfigSortRuleDto {
            target,
            field,
            order: SortOrder::Asc,
            sequence: Some(sequence),
            filter,
            t_sequence: None,
            t_filter: None,
        };
        if !self.groups.is_empty() {
            sort.rules.push(rule(SortTarget::Group, ItemField::Group, ALL_GROUPS.to_string(), self.groups.iter().map(|g| exact_pattern(g)).collect()));
        }
        for (group, ids) in self.channels.iter().filter(|(_, ids)| !ids.is_empty()) {
            sort.rules.push(rule(
                SortTarget::Channel,
                ItemField::Url,
                format!(r#"Group ~ "{}""#, exact_pattern(group)),
                ids.iter().map(|id| format!("/{id}{ID_SUFFIX}")).collect(),
            ));
        }
        if sort.rules.is_empty() && !sort.match_as_ascii { None } else { Some(sort) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model() -> OrderModel {
        OrderModel {
            groups: vec!["Sport".to_string(), "Film & \"Serie\"!".to_string()],
            channels: vec![("Sport".to_string(), vec![7, 3, 5])],
        }
    }

    #[test]
    fn order_survives_a_round_trip() {
        let sort = model().to_sort(None).unwrap();
        assert_eq!(sort.rules.len(), 2);
        assert_eq!(OrderModel::from_sort(Some(&sort)), model());
    }

    #[test]
    fn other_rules_are_kept() {
        let mut existing = model().to_sort(None).unwrap();
        existing.rules.push(ConfigSortRuleDto {
            target: SortTarget::Channel,
            field: ItemField::Name,
            order: SortOrder::Desc,
            sequence: None,
            filter: r#"Group ~ "Other""#.to_string(),
            t_sequence: None,
            t_filter: None,
        });
        let replaced = OrderModel { groups: vec!["B".to_string()], channels: vec![] }.to_sort(Some(&existing)).unwrap();
        assert_eq!(replaced.rules.len(), 2);
        assert!(replaced.rules.iter().any(|r| r.field == ItemField::Name));
        assert_eq!(OrderModel::from_sort(Some(&replaced)).groups, vec!["B".to_string()]);
    }

    #[test]
    fn nothing_left_means_no_sort_block() {
        let sort = model().to_sort(None);
        assert!(OrderModel::default().to_sort(sort.as_ref()).is_none());
    }
}
