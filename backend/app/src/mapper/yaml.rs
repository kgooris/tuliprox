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
/// The keys of one item, each with the lines it spans.
type ItemKeys = Vec<(String, Vec<String>)>;

fn item_entries(lines: &[String], start: usize, end: usize) -> Option<(usize, ItemKeys)> {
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

/// Replaces, adds or removes (`None`) single keys of the target called `name`. The new lines are
/// written without indentation; new keys come after `filter`.
pub fn set_target_keys(text: &str, name: &str, keys: &[(&str, Option<Vec<String>>)]) -> Result<String, String> {
    if keys.is_empty() {
        return Ok(text.to_string());
    }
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
    let (level, mut entries) = item_entries(&lines, start, end).ok_or("unsupported target layout")?;
    let pad = " ".repeat(level);
    for (key, new) in keys {
        let new: Option<Vec<String>> = new.as_ref().map(|l| l.iter().map(|l| format!("{pad}{l}")).collect());
        match (entries.iter().position(|(k, _)| k == key), new) {
            (Some(at), Some(new)) => entries[at].1 = new,
            (Some(at), None) => {
                entries.remove(at);
            }
            (None, Some(new)) => {
                let after = ["favourites", "sort", "mapping", "filter"].iter().find_map(|k| entries.iter().position(|(e, _)| e == k));
                entries.insert(after.map_or(entries.len(), |at| at + 1), ((*key).to_string(), new));
            }
            (None, None) => {}
        }
    }
    let mut body: Vec<String> = entries.into_iter().flat_map(|(_, l)| l).collect();
    let first = body.first_mut().ok_or("empty target")?;
    if indent(first) != level {
        return Err("unsupported target layout: comment before the first key".to_string());
    }
    first.replace_range(dash..=dash, "-");
    lines.splice(start..end, body);
    Ok(join(&lines, eol))
}

/// Replaces the steps of the mapping `id`; its other keys stay. The lines are indented by 4.
pub fn set_mapping_steps(text: &str, id: &str, steps: &[String]) -> Result<String, String> {
    let (mut lines, eol) = split(text);
    let (from, to) = section(&lines, "mappings").ok_or("no `mappings:` section found")?;
    let matches: Vec<_> = items(&lines, from + 1, to)
        .into_iter()
        .filter(|&(s, e, _)| item_value(&lines, s, e, "id").as_deref() == Some(id))
        .collect();
    let [(start, end, dash)] = matches[..] else {
        return Err(format!("expected exactly one mapping `{id}` in block layout, found {}", matches.len()));
    };
    let (level, mut entries) = item_entries(&lines, start, end).ok_or("unsupported mapping layout")?;
    let mut new = vec![format!("{}mapper:", " ".repeat(level))];
    new.extend(steps.iter().map(|l| if l.is_empty() { String::new() } else { format!("{}{}", " ".repeat(level + 2), &l[4..]) }));
    match entries.iter_mut().find(|(k, _)| k == "mapper") {
        Some((_, old)) => *old = new,
        None => entries.push(("mapper".to_string(), new)),
    }
    let mut body: Vec<String> = entries.into_iter().flat_map(|(_, l)| l).collect();
    let first = body.first_mut().ok_or("empty mapping")?;
    if indent(first) != level {
        return Err("unsupported mapping layout: comment before the first key".to_string());
    }
    first.replace_range(dash..=dash, "-");
    lines.splice(start..end, body);
    Ok(join(&lines, eol))
}

/// Rewrites `name` and `value` of the template called `old` in the top level `templates:` list.
/// Every other line, comments included, stays as it was. A value without line breaks is written
/// as one quoted scalar, a longer one as a literal block.
/// Without a value only the name changes.
pub fn set_template(text: &str, old: &str, new: &str, value: Option<&str>) -> Result<String, String> {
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
    let value_lines: Option<Vec<String>> = value.map(|value| {
        if value.contains('\n') {
            let mut out = vec![format!("{pad}value: |-")];
            out.extend(value.lines().map(|l| format!("{pad}  {l}")));
            out
        } else {
            vec![format!("{pad}value: {}", quote(value))]
        }
    });
    let mut body = vec![];
    let mut wrote_value = false;
    for (key, key_lines) in entries {
        match key.as_str() {
            "name" => body.push(format!("{pad}name: {new}")),
            "value" => {
                body.extend(value_lines.clone().unwrap_or(key_lines));
                wrote_value = true;
            }
            _ => body.extend(key_lines),
        }
    }
    if !wrote_value {
        body.extend(value_lines.unwrap_or_default());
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

/// Takes the placeholder `!name!` out of the filter text on one line, together with the AND / OR
/// next to it, and drops brackets that stay empty.
pub fn strip_placeholder(line: &str, name: &str) -> String {
    let ph = regex::escape(&format!("!{name}!"));
    let op = r"(?:AND|OR)";
    let mut text = line.to_string();
    let rules = [
        format!(r"(?i)[ \t]+{op}[ \t]+{ph}"),
        format!(r"(?i){ph}[ \t]+{op}[ \t]+"),
        ph.clone(),
    ];
    for rule in &rules {
        text = regex::Regex::new(rule).map_or(text.clone(), |re| re.replace_all(&text, "").to_string());
    }
    // `( )` left over, with the operator next to it
    let empty = [
        format!(r"(?i)[ \t]+{op}[ \t]+\([ \t]*\)"),
        format!(r"(?i)\([ \t]*\)[ \t]+{op}[ \t]+"),
        r"\([ \t]*\)".to_string(),
    ];
    for _ in 0..4 {
        for rule in &empty {
            text = regex::Regex::new(rule).map_or(text.clone(), |re| re.replace_all(&text, "").to_string());
        }
    }
    text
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

/// Writes `[]` behind the last key of `path` when no items are left below it.
pub fn close_empty_list(text: &str, path: &[&str]) -> String {
    let (mut lines, eol) = split(text);
    let mut from = 0;
    let mut level = 0;
    for (depth, part) in path.iter().enumerate() {
        let Some(at) = (from..lines.len()).find(|&i| indent(&lines[i]) >= level && key_of(&lines[i]).is_some_and(|(k, _)| k == *part)) else {
            return text.to_string();
        };
        if depth + 1 == path.len() {
            let end = block_end(&lines, at, lines.len(), indent(&lines[at]), true);
            let empty = !(at + 1..end).any(|i| is_content(&lines[i]));
            if !empty || !key_of(&lines[at]).is_some_and(|(_, v)| scalar(v).is_empty()) {
                return text.to_string();
            }
            lines[at] = format!("{}{part}: []", " ".repeat(indent(&lines[at])));
        }
        (from, level) = (at + 1, 1);
    }
    join(&lines, eol)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "# my templates
templates:
- name: keep
  value: 'Group ~ \"a\"'   # stays
- name: t_news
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

    fn new_keys() -> Vec<(&'static str, Option<Vec<String>>)> {
        let line = |text: &str| Some(vec![text.to_string()]);
        vec![("filter", line("filter: '!t_news!'")), ("mapping", line("mapping: [t_own]")), ("sort", None)]
    }

    #[test]
    fn replaces_only_the_named_target() {
        let result = set_target_keys(SOURCE, "t", &new_keys()).expect("edit");
        let expected = SOURCE.replace(
            "        filter: 'Name ~ \"^$\"'\n        sort:\n          rules:\n          - target: group\n",
            "        filter: '!t_news!'\n        mapping: [t_own]\n",
        );
        assert_eq!(result, expected);
    }

    #[test]
    fn replaces_only_prefixed_templates() {
        let new = vec![vec!["- name: t_news".to_string(), "  value: 'new'".to_string()]];
        let result = replace_list_items(SOURCE, &["templates"], "name", |n| n.starts_with("t_n"), &new).expect("edit");
        assert_eq!(result, SOURCE.replace("value: 'old'", "value: 'new'"));
    }

    #[test]
    fn creates_missing_sections() {
        let new = vec![vec!["- id: t_own".to_string()]];
        let result = replace_list_items("", &["mappings", "mapping"], "id", |_| false, &new).expect("edit");
        assert_eq!(result, "mappings:\n  mapping:\n    - id: t_own\n");
    }

    #[test]
    fn appends_to_an_existing_mapping_list() {
        let text = "mappings:\n  mapping:\n  - id: mine\n    mapper: []\n";
        let new = vec![vec!["- id: t_own".to_string()]];
        let result = replace_list_items(text, &["mappings", "mapping"], "id", |id| id == "t_own", &new).expect("edit");
        assert_eq!(result, format!("{text}  - id: t_own\n"));
    }

    #[test]
    fn keeps_the_dash_when_filter_is_the_first_key() {
        let text = "sources:\n- inputs: [a]\n  targets:\n  - filter: x\n    name: t\n    output: []\n";
        let result = set_target_keys(text, "t", &new_keys()).expect("edit");
        assert!(result.contains("  - filter: '!t_news!'\n    mapping: [t_own]\n    name: t\n"), "{result}");
    }

    #[test]
    fn a_template_is_rewritten_in_place() {
        let out = set_template(SOURCE, "keep", "keep", Some("Group ~ \"b\"")).unwrap();
        assert!(out.contains("- name: keep\n  value: 'Group ~ \"b\"'\n- name: t_news"), "{out}");
        assert_eq!(out.matches("# my templates").count(), 1);
        let renamed = set_template(SOURCE, "keep", "kept", Some("x")).unwrap();
        assert!(renamed.contains("- name: kept\n  value: 'x'"), "{renamed}");
    }

    #[test]
    fn templates_are_added_and_removed() {
        let added = add_template(SOURCE, "fresh", "Group ~ \"z\"").unwrap();
        assert!(added.contains("- name: fresh\n  value: 'Group ~ \"z\"'"), "{added}");
        let removed = replace_list_items(&added, &["templates"], "name", |name| name == "fresh", &[]).unwrap();
        assert_eq!(removed, SOURCE);
    }
}

#[cfg(test)]
mod strip_tests {
    use super::strip_placeholder;

    #[test]
    fn a_placeholder_leaves_with_its_operator() {
        assert_eq!(strip_placeholder(r#"    filter: "!a! OR !b!""#, "a"), r#"    filter: "!b!""#);
        assert_eq!(strip_placeholder(r#"    filter: "!a! OR !b!""#, "b"), r#"    filter: "!a!""#);
        assert_eq!(strip_placeholder(r#"filter: "x AND !a! AND y""#, "a"), r#"filter: "x AND y""#);
        assert_eq!(strip_placeholder(r#"filter: "(!a!) OR y""#, "a"), r#"filter: "y""#);
        assert_eq!(strip_placeholder(r#"filter: "!a!""#, "a"), r#"filter: """#);
    }
}
