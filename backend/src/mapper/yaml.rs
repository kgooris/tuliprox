//! Replaces single blocks in a YAML file and leaves every other line, including comments,
//! as it was. The caller verifies the result by parsing it.

fn indent(line: &str) -> usize { line.len() - line.trim_start_matches(' ').len() }

fn is_content(line: &str) -> bool {
    let trimmed = line.trim_start();
    !trimmed.is_empty() && !trimmed.starts_with('#')
}

fn is_item(line: &str) -> bool {
    let trimmed = line.trim_start();
    trimmed == "-" || trimmed.starts_with("- ")
}

/// Single quoted YAML scalar.
pub fn quote(value: &str) -> String { format!("'{}'", value.replace('\'', "''")) }

fn scalar(value: &str) -> String {
    let value = value.trim();
    if let Some(inner) = value.strip_prefix('\'') {
        return inner.split('\'').next().unwrap_or_default().to_string();
    }
    if let Some(inner) = value.strip_prefix('"') {
        return inner.split('"').next().unwrap_or_default().to_string();
    }
    value.split(" #").next().unwrap_or_default().trim().to_string()
}

fn key_of(line: &str) -> Option<(&str, &str)> {
    let trimmed = line.trim_start();
    if trimmed.starts_with('#') || trimmed.starts_with('-') {
        return None;
    }
    trimmed.split_once(':').map(|(k, v)| (k.trim(), v))
}

/// Range `[start, end)` of the block starting at `start`, without trailing blank and comment lines.
/// `compact_items` treats list items at the same indent as part of a key block.
fn block_end(lines: &[String], start: usize, limit: usize, level: usize, compact_items: bool) -> usize {
    let mut end = start + 1;
    for (i, line) in lines.iter().enumerate().take(limit).skip(start + 1) {
        if !is_content(line) {
            continue;
        }
        let depth = indent(line);
        if depth > level || (compact_items && depth == level && is_item(line)) {
            end = i + 1;
        } else {
            break;
        }
    }
    end
}

/// Range of the lines below the top level key `key`.
fn section(lines: &[String], key: &str) -> Option<(usize, usize)> {
    let start = lines.iter().position(|l| indent(l) == 0 && key_of(l).is_some_and(|(k, _)| k == key))?;
    Some((start, block_end(lines, start, lines.len(), 0, true)))
}

/// All list items in `[from, to)`: `(start, end, indent of the dash)`.
fn items(lines: &[String], from: usize, to: usize) -> Vec<(usize, usize, usize)> {
    (from..to)
        .filter(|&i| is_item(&lines[i]))
        .map(|i| (i, block_end(lines, i, to, indent(&lines[i]), false), indent(&lines[i])))
        .collect()
}

/// Splits an item into its keys. The dash of the first line is replaced by a blank.
fn item_entries(lines: &[String], start: usize, end: usize) -> Option<(usize, Vec<(String, Vec<String>)>)> {
    let mut body: Vec<String> = lines[start..end].to_vec();
    let dash = body[0].find('-')?;
    body[0].replace_range(dash..=dash, " ");
    let level = indent(&body[0]);
    if body[0].trim_start().starts_with(['{', '[']) {
        return None;
    }
    let mut entries: Vec<(String, Vec<String>)> = vec![];
    let mut i = 0;
    while i < body.len() {
        match key_of(&body[i]) {
            Some((key, _)) if indent(&body[i]) == level => {
                let next = block_end(&body, i, body.len(), level, true);
                entries.push((key.to_string(), body[i..next].to_vec()));
                i = next;
            }
            _ => {
                // comments and blank lines between keys stay where they are
                entries.push((String::new(), vec![body[i].clone()]));
                i += 1;
            }
        }
    }
    Some((level, entries))
}

fn item_value(lines: &[String], start: usize, end: usize, key: &str) -> Option<String> {
    let (_, entries) = item_entries(lines, start, end)?;
    entries.iter().find(|(k, _)| k == key).and_then(|(_, l)| key_of(&l[0]).map(|(_, v)| scalar(v)))
}

fn split(text: &str) -> (Vec<String>, &'static str) {
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    (text.lines().map(str::to_string).collect(), eol)
}

fn join(lines: &[String], eol: &str) -> String {
    let mut text = lines.join(eol);
    text.push_str(eol);
    text
}

/// Sets `filter`, `mapping` and `sort` of the target called `name`. `new_lines` is written
/// without indentation and placed where the old `filter` was.
pub fn replace_target_keys(text: &str, name: &str, new_lines: &[String]) -> Result<String, String> {
    let (mut lines, eol) = split(text);
    let (from, to) = section(&lines, "sources").ok_or("no `sources:` section found")?;
    let matches: Vec<_> = items(&lines, from + 1, to)
        .into_iter()
        .filter(|&(s, e, _)| {
            item_value(&lines, s, e, "name").as_deref() == Some(name) && item_value(&lines, s, e, "output").is_some()
        })
        .collect();
    let [(start, end, dash)] = matches[..] else {
        return Err(format!("expected exactly one target `{name}` in block layout, found {}", matches.len()));
    };
    let (level, entries) = item_entries(&lines, start, end).ok_or("unsupported target layout")?;
    let pad = " ".repeat(level);
    let replacement: Vec<String> = new_lines.iter().map(|l| format!("{pad}{l}")).collect();
    let mut body = vec![];
    let mut inserted = false;
    for (key, key_lines) in entries {
        if matches!(key.as_str(), "filter" | "mapping" | "sort") {
            if !inserted && key == "filter" {
                body.extend(replacement.clone());
                inserted = true;
            }
        } else {
            body.extend(key_lines);
        }
    }
    if !inserted {
        body.extend(replacement);
    }
    let first = body.first_mut().ok_or("empty target")?;
    if indent(first) != level {
        return Err("unsupported target layout: comment before the first key".to_string());
    }
    first.replace_range(dash..=dash, "-");
    lines.splice(start..end, body);
    Ok(join(&lines, eol))
}

/// Rewrites `name` and `value` of the template called `old` in the top level `templates:` list.
/// Every other line, comments included, stays as it was. A value without line breaks is written
/// as one quoted scalar, a longer one as a literal block.
pub fn set_template(text: &str, old: &str, new: &str, value: &str) -> Result<String, String> {
    let (mut lines, eol) = split(text);
    let (from, to) = section(&lines, "templates").ok_or("no `templates:` section found")?;
    let matches: Vec<_> = items(&lines, from + 1, to)
        .into_iter()
        .filter(|&(s, e, _)| item_value(&lines, s, e, "name").as_deref() == Some(old))
        .collect();
    let [(start, end, dash)] = matches[..] else {
        return Err(format!("expected exactly one template `{old}`, found {}", matches.len()));
    };
    let (level, entries) = item_entries(&lines, start, end).ok_or("unsupported template layout")?;
    let pad = " ".repeat(level);
    let value_lines: Vec<String> = if value.contains('\n') {
        let mut out = vec![format!("{pad}value: |-")];
        out.extend(value.lines().map(|l| format!("{pad}  {l}")));
        out
    } else {
        vec![format!("{pad}value: {}", quote(value))]
    };
    let mut body = vec![];
    let mut wrote_value = false;
    for (key, key_lines) in entries {
        match key.as_str() {
            "name" => body.push(format!("{pad}name: {new}")),
            "value" => {
                body.extend(value_lines.clone());
                wrote_value = true;
            }
            _ => body.extend(key_lines),
        }
    }
    if !wrote_value {
        body.extend(value_lines);
    }
    let first = body.first_mut().ok_or("empty template")?;
    if indent(first) != level {
        return Err("unsupported template layout: comment before the first key".to_string());
    }
    first.replace_range(dash..=dash, "-");
    lines.splice(start..end, body);
    Ok(join(&lines, eol))
}

/// A new template at the end of the `templates:` list (the section is created when missing).
pub fn add_template(text: &str, name: &str, value: &str) -> Result<String, String> {
    let mut item = vec![format!("- name: {name}")];
    if value.contains('\n') {
        item.push("  value: |-".to_string());
        item.extend(value.lines().map(|l| format!("    {l}")));
    } else {
        item.push(format!("  value: {}", quote(value)));
    }
    replace_list_items(text, &["templates"], "name", |_| false, &[item])
}

/// Removes the template called `name`.
pub fn remove_template(text: &str, name: &str) -> Result<String, String> {
    replace_list_items(text, &["templates"], "name", |value| value == name, &[])
}

/// Removes the items of the list at `path` whose `key` satisfies `remove`, then appends `new_items`
/// (each written without indentation, starting with `- `). Missing sections are created.
pub fn replace_list_items(
    text: &str,
    path: &[&str],
    key: &str,
    remove: impl Fn(&str) -> bool,
    new_items: &[Vec<String>],
) -> Result<String, String> {
    let (mut lines, eol) = split(text);
    let mut range: Option<(usize, usize, usize)> = None; // key line, end of its block, indent
    for (depth, part) in path.iter().enumerate() {
        let (from, to, level) = match range {
            None => (0, lines.len(), 0),
            Some((at, end, level)) => {
                let child = (at + 1..end).find(|&i| is_content(&lines[i])).map_or(level + 2, |i| indent(&lines[i]));
                (at + 1, end, child)
            }
        };
        let found = (from..to).find(|&i| indent(&lines[i]) == level && key_of(&lines[i]).is_some_and(|(k, _)| k == *part));
        let at = match found {
            Some(at) => {
                let rest = key_of(&lines[at]).map(|(_, v)| scalar(v)).unwrap_or_default();
                if rest == "[]" {
                    lines[at] = format!("{}{part}:", " ".repeat(level));
                } else if !rest.is_empty() {
                    return Err(format!("unsupported layout of `{part}:`"));
                }
                at
            }
            None => {
                if new_items.is_empty() {
                    return Ok(text.to_string());
                }
                // a new top level section goes to the top so that existing lines keep their place
                let at = if depth == 0 { 0 } else { from };
                lines.insert(at, format!("{}{part}:", " ".repeat(level)));
                if let Some((_, end, _)) = range.as_mut() {
                    *end += 1;
                }
                at
            }
        };
        range = Some((at, block_end(&lines, at, lines.len(), level, true), level));
    }
    let (at, mut end, level) = range.ok_or("empty path")?;
    let item_indent = (at + 1..end).find(|&i| is_item(&lines[i])).map(|i| indent(&lines[i]));
    let mut candidates: Vec<_> =
        items(&lines, at + 1, end).into_iter().filter(|&(_, _, d)| Some(d) == item_indent).collect();
    candidates.reverse();
    for (s, e, _) in candidates {
        if item_value(&lines, s, e, key).is_some_and(|v| remove(&v)) {
            lines.drain(s..e);
            end -= e - s;
        }
    }
    let pad = " ".repeat(item_indent.unwrap_or(if level == 0 { 0 } else { level + 2 }));
    let added: Vec<String> = new_items.iter().flatten().map(|l| format!("{pad}{l}")).collect();
    lines.splice(end..end, added);
    Ok(join(&lines, eol))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "# my templates
templates:
- name: keep
  value: 'Group ~ \"a\"'   # stays
- name: wb_t_g1
  value: 'old'

inputs:
  - name: t
sources:
  - inputs: [t]
    targets:
      # hand made
      - name: other
        output: [{type: m3u}]
        filter: '!keep!'
      - name: t
        output:
          - type: xtream
        filter: 'Name ~ \"^$\"'
        sort:
          rules:
          - target: group
        options: {ignore_logo: false}
";

    fn new_keys() -> Vec<String> { vec!["filter: '!wb_t_g1!'".to_string(), "mapping: [wb_t]".to_string()] }

    #[test]
    fn replaces_only_the_named_target() {
        let result = replace_target_keys(SOURCE, "t", &new_keys()).expect("edit");
        let expected = SOURCE.replace(
            "        filter: 'Name ~ \"^$\"'\n        sort:\n          rules:\n          - target: group\n",
            "        filter: '!wb_t_g1!'\n        mapping: [wb_t]\n",
        );
        assert_eq!(result, expected);
    }

    #[test]
    fn replaces_only_prefixed_templates() {
        let new = vec![vec!["- name: wb_t_g1".to_string(), "  value: 'new'".to_string()]];
        let result = replace_list_items(SOURCE, &["templates"], "name", |n| n.starts_with("wb_t_g"), &new).expect("edit");
        assert_eq!(result, SOURCE.replace("value: 'old'", "value: 'new'"));
    }

    #[test]
    fn creates_missing_sections() {
        let new = vec![vec!["- id: wb_t".to_string()]];
        let result = replace_list_items("", &["mappings", "mapping"], "id", |_| false, &new).expect("edit");
        assert_eq!(result, "mappings:\n  mapping:\n    - id: wb_t\n");
    }

    #[test]
    fn appends_to_an_existing_mapping_list() {
        let text = "mappings:\n  mapping:\n  - id: mine\n    mapper: []\n";
        let new = vec![vec!["- id: wb_t".to_string()]];
        let result = replace_list_items(text, &["mappings", "mapping"], "id", |id| id == "wb_t", &new).expect("edit");
        assert_eq!(result, format!("{text}  - id: wb_t\n"));
    }

    #[test]
    fn keeps_the_dash_when_filter_is_the_first_key() {
        let text = "sources:\n- inputs: [a]\n  targets:\n  - filter: x\n    name: t\n    output: []\n";
        let result = replace_target_keys(text, "t", &new_keys()).expect("edit");
        assert!(result.contains("  - filter: '!wb_t_g1!'\n    mapping: [wb_t]\n    name: t\n"), "{result}");
    }

    #[test]
    fn a_template_is_rewritten_in_place() {
        let out = set_template(SOURCE, "keep", "keep", "Group ~ \"b\"").unwrap();
        assert!(out.contains("- name: keep\n  value: 'Group ~ \"b\"'\n- name: wb_t_g1"), "{out}");
        assert_eq!(out.matches("# my templates").count(), 1);
        let renamed = set_template(SOURCE, "keep", "kept", "x").unwrap();
        assert!(renamed.contains("- name: kept\n  value: 'x'"), "{renamed}");
    }

    #[test]
    fn templates_are_added_and_removed() {
        let added = add_template(SOURCE, "fresh", "Group ~ \"z\"").unwrap();
        assert!(added.contains("- name: fresh\n  value: 'Group ~ \"z\"'"), "{added}");
        let removed = remove_template(&added, "fresh").unwrap();
        assert_eq!(removed, SOURCE);
    }
}
