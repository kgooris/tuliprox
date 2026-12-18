//! Translates the groups of the channel mapper into ordinary Tuliprox configuration
//! (templates, target filter, mapping rules, sort rules) and back.

use regex::Regex;
use shared::model::{MapperChannelRef, MapperGroupDto, MapperSourceGroup};
use std::collections::HashSet;

/// Filter of a target which publishes nothing yet and may therefore be taken by the mapper.
pub const FREE_FILTER: &str = r#"Name ~ "^$""#;

const ID_SUFFIX: &str = r"(\.[A-Za-z0-9]+)?$";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SortRule {
    pub target: &'static str,
    pub field: &'static str,
    pub filter: String,
    pub sequence: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Artifacts {
    /// template name and value, one per group, in group order
    pub templates: Vec<(String, String)>,
    pub filter: String,
    /// mapping rules: filter and script
    pub mappers: Vec<(String, String)>,
    pub sort: Vec<SortRule>,
}

pub fn slug(target: &str) -> String {
    target.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect()
}

pub fn mapping_id(target: &str) -> String { format!("wb_{}", slug(target)) }

pub fn template_prefix(target: &str) -> String { format!("wb_{}_g", slug(target)) }

/// Regex matching exactly `value`, safe inside a quoted filter string.
fn exact(value: &str) -> String {
    // `!` would be read as the start of a template placeholder
    format!("^{}$", regex::escape(value).replace('!', r"\x21").replace('"', r#"\""#))
}

fn unescape(pattern: &str) -> String {
    let inner = pattern.strip_prefix('^').unwrap_or(pattern);
    let inner = inner.strip_suffix('$').unwrap_or(inner).replace(r"\x21", "!");
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(next) = chars.next() {
                out.push(next);
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn id_pattern(ids: &[u32]) -> String {
    format!("/({}){ID_SUFFIX}", ids.iter().map(ToString::to_string).collect::<Vec<_>>().join("|"))
}

/// ids per input, in the order the inputs first appear
fn by_input(channels: &[MapperChannelRef]) -> Vec<(&str, Vec<u32>)> {
    let mut result: Vec<(&str, Vec<u32>)> = vec![];
    for channel in channels {
        match result.iter_mut().find(|(input, _)| *input == channel.input) {
            Some((_, ids)) => ids.push(channel.id),
            None => result.push((&channel.input, vec![channel.id])),
        }
    }
    result
}

fn template_value(group: &MapperGroupDto) -> String {
    let mut parts = vec![];
    if let Some(whole) = &group.whole {
        let mut part = format!(r#"Input ~ "{}" AND Group ~ "{}""#, exact(&whole.input), exact(&whole.group));
        for (input, ids) in by_input(&group.excluded) {
            if input == whole.input {
                part.push_str(&format!(r#" AND NOT (Url ~ "{}")"#, id_pattern(&ids)));
            }
        }
        parts.push(format!("({part})"));
    }
    for (input, ids) in by_input(&group.picked) {
        parts.push(format!(r#"(Input ~ "{}" AND Url ~ "{}")"#, exact(input), id_pattern(&ids)));
    }
    format!("({})", parts.join(" OR "))
}

pub fn validate(groups: &[MapperGroupDto]) -> Result<(), String> {
    if groups.is_empty() {
        return Err("Add at least one group or channel before saving".to_string());
    }
    let mut names = HashSet::new();
    for group in groups {
        let name = group.name.as_str();
        if name.trim().is_empty() || name.contains(['"', '\\', '\n', '\r']) || name.contains("${") {
            return Err(format!("Group name `{name}` is empty or contains a quote, backslash or `${{`"));
        }
        if !names.insert(name) {
            return Err(format!("Two groups are called `{name}`"));
        }
        if group.whole.is_none() && group.picked.is_empty() {
            return Err(format!("Group `{name}` has no channels"));
        }
    }
    // Mapping rules run one after the other: renaming one whole group to the provider name
    // of another one would move its channels a second time.
    for a in groups.iter().filter(|g| g.whole.is_some()) {
        for b in groups.iter().filter(|g| g.name != a.name) {
            if b.whole.as_ref().is_some_and(|whole| whole.group == a.name) {
                return Err(format!("`{}` cannot be used as a name while that provider group is published as `{}`", a.name, b.name));
            }
        }
    }
    Ok(())
}

pub fn generate(target: &str, groups: &[MapperGroupDto]) -> Artifacts {
    let prefix = template_prefix(target);
    let templates: Vec<(String, String)> =
        groups.iter().enumerate().map(|(i, g)| (format!("{prefix}{}", i + 1), template_value(g))).collect();
    let filter = templates.iter().map(|(name, _)| format!("!{name}!")).collect::<Vec<_>>().join(" OR ");

    // rules which match on the provider group name have to run before any rename
    let mut order: Vec<usize> = (0..groups.len()).collect();
    order.sort_by_key(|i| groups[*i].whole.is_none());
    let mappers = order
        .iter()
        .map(|&i| (format!("!{}!", templates[i].0), format!(r#"@Group = "{}""#, groups[i].name)))
        .collect();

    let mut sort = vec![SortRule {
        target: "group",
        field: "group",
        filter: r#"Group ~ ".*""#.to_string(),
        sequence: groups.iter().map(|g| exact(&g.name)).collect(),
    }];
    for group in groups {
        if !group.order.is_empty() {
            sort.push(SortRule {
                target: "channel",
                field: "url",
                filter: format!(r#"Group ~ "{}""#, exact(&group.name)),
                sequence: group.order.iter().map(|id| format!("/{id}{ID_SUFFIX}")).collect(),
            });
        }
    }
    Artifacts { templates, filter, mappers, sort }
}

fn parse_ids(list: &str) -> Vec<u32> { list.split('|').filter_map(|id| id.parse().ok()).collect() }

/// Reads groups back from generated configuration. The caller has to `generate` again and
/// compare: anything edited by hand does not survive that comparison.
pub fn parse(artifacts: &Artifacts) -> Option<Vec<MapperGroupDto>> {
    let quoted = r#""((?:\\"|[^"])*)""#;
    let part = Regex::new(&format!(r"\(Input ~ {quoted} AND (Group|Url) ~ {quoted}((?: AND NOT \(Url ~ {quoted}\))*)\)")).ok()?;
    let ids = Regex::new(r"^/\(([0-9|]+)\)").ok()?;
    let excluded = Regex::new(r#"Url ~ "/\(([0-9|]+)\)"#).ok()?;
    let script = Regex::new(r#"^@Group = "([^"]*)"$"#).ok()?;
    let sequence_id = Regex::new(r"^/([0-9]+)").ok()?;

    let mut groups = vec![];
    for (name, value) in &artifacts.templates {
        let placeholder = format!("!{name}!");
        let (_, code) = artifacts.mappers.iter().find(|(filter, _)| *filter == placeholder)?;
        let mut group = MapperGroupDto { name: script.captures(code)?[1].to_string(), ..MapperGroupDto::default() };
        for captures in part.captures_iter(value) {
            let input = unescape(&captures[1]);
            if &captures[2] == "Group" {
                for found in excluded.captures_iter(&captures[4]) {
                    group.excluded.extend(parse_ids(&found[1]).into_iter().map(|id| MapperChannelRef { input: input.clone(), id }));
                }
                group.whole = Some(MapperSourceGroup { input, group: unescape(&captures[3]) });
            } else {
                let found = ids.captures(&captures[3])?;
                group.picked.extend(parse_ids(&found[1]).into_iter().map(|id| MapperChannelRef { input: input.clone(), id }));
            }
        }
        let rule_filter = format!(r#"Group ~ "{}""#, exact(&group.name));
        if let Some(rule) = artifacts.sort.iter().find(|r| r.target == "channel" && r.filter == rule_filter) {
            group.order = rule.sequence.iter().filter_map(|s| sequence_id.captures(s)?[1].parse().ok()).collect();
        }
        groups.push(group);
    }
    Some(groups)
}

#[cfg(test)]
mod tests {
    use super::*;
    use shared::foundation::get_filter;

    fn channel(id: u32) -> MapperChannelRef { MapperChannelRef { input: "tv_live".to_string(), id } }

    fn sample() -> Vec<MapperGroupDto> {
        vec![
            MapperGroupDto {
                name: "Sport!".to_string(),
                picked: vec![channel(360_903), channel(360_902)],
                order: vec![360_903, 360_902],
                ..MapperGroupDto::default()
            },
            MapperGroupDto {
                name: "Vlaams".to_string(),
                whole: Some(MapperSourceGroup { input: "tv_live".to_string(), group: "EU- NL ALGEMEEN |4K|".to_string() }),
                excluded: vec![channel(7)],
                picked: vec![channel(9)],
                order: vec![9, 8],
            },
        ]
    }

    #[test]
    fn generated_configuration_reads_back() {
        let groups = sample();
        let artifacts = generate("Jelly-Fin", &groups);
        assert_eq!(artifacts.filter, "!wb_jelly_fin_g1! OR !wb_jelly_fin_g2!");
        assert_eq!(parse(&artifacts), Some(groups));
    }

    #[test]
    fn templates_are_valid_filters() {
        let artifacts = generate("t", &sample());
        for (name, value) in &artifacts.templates {
            assert!(get_filter(value, None).is_ok(), "{name}: {value}");
        }
    }

    #[test]
    fn whole_groups_are_renamed_first() {
        let artifacts = generate("t", &sample());
        assert_eq!(artifacts.mappers[0].0, "!wb_t_g2!");
    }

    #[test]
    fn duplicate_and_unsafe_names_are_rejected() {
        let mut groups = sample();
        groups[1].name = groups[0].name.clone();
        assert!(validate(&groups).is_err());
        groups[1].name = "a\"b".to_string();
        assert!(validate(&groups).is_err());
        assert!(validate(&sample()).is_ok());
    }
}
