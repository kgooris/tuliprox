//! Reads the mapper state of a target from the configuration files and writes it back.
//! Hand written configuration is never changed: the result is parsed and compared before
//! anything is written.

use crate::mapper::artifacts::{self, Artifacts, SortRule, FREE_FILTER};
use crate::mapper::yaml;
use shared::model::{
    ConfigSortDto, ConfigTargetDto, InputType, MapperGroupDto, MappingsDto, PatternTemplate, SourcesConfigDto,
    TemplateDefinitionDto, TemplateValue,
};
use std::path::{Path, PathBuf};

pub struct MapperFiles {
    pub sources: PathBuf,
    /// template file, or directory of template files
    pub templates: PathBuf,
    /// mapping file, or directory of mapping files
    pub mappings: PathBuf,
    pub backup_dir: PathBuf,
}

pub struct TargetState {
    pub inputs: Vec<String>,
    pub read_only: Option<String>,
    pub groups: Vec<MapperGroupDto>,
}

/// Files with their new content.
pub type Changes = Vec<(PathBuf, String)>;

fn read_optional(path: &Path) -> Result<String, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(err) => Err(format!("Can't read {}: {err}", path.display())),
    }
}

fn yaml_files(path: &Path) -> Result<Vec<PathBuf>, String> {
    if path.is_dir() {
        let mut files: Vec<PathBuf> = std::fs::read_dir(path)
            .map_err(|err| format!("Can't read {}: {err}", path.display()))?
            .filter_map(|entry| entry.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|e| e == "yml" || e == "yaml"))
            .collect();
        files.sort();
        Ok(files)
    } else if path.is_file() {
        Ok(vec![path.to_path_buf()])
    } else {
        Ok(vec![])
    }
}

fn parse_sources(text: &str) -> Result<SourcesConfigDto, String> {
    serde_saphyr::from_str(text).map_err(|err| format!("Can't parse source.yml: {err}"))
}

fn parse_templates(text: &str) -> Result<Vec<PatternTemplate>, String> {
    if text.trim().is_empty() {
        return Ok(vec![]);
    }
    serde_saphyr::from_str::<TemplateDefinitionDto>(text)
        .map(|t| t.templates)
        .map_err(|err| format!("Can't parse template file: {err}"))
}

fn parse_mappings(text: &str) -> Result<Option<MappingsDto>, String> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    serde_saphyr::from_str(text).map(Some).map_err(|err| format!("Can't parse mapping file: {err}"))
}

fn find_target<'a>(sources: &'a SourcesConfigDto, name: &str) -> Result<(Vec<String>, &'a ConfigTargetDto), String> {
    let mut found = sources.sources.iter().flat_map(|source| {
        source.targets.iter().filter(|t| t.name == name).map(move |t| (source.inputs.iter().map(ToString::to_string).collect(), t))
    });
    match (found.next(), found.next()) {
        (Some(result), None) => Ok(result),
        (None, _) => Err(format!("Unknown target `{name}`")),
        _ => Err(format!("Several targets are called `{name}`")),
    }
}

fn is_own_template(target: &str, name: &str) -> bool {
    name.strip_prefix(&artifacts::template_prefix(target))
        .is_some_and(|number| !number.is_empty() && number.chars().all(|c| c.is_ascii_digit()))
}

fn sort_rules(sort: Option<&ConfigSortDto>) -> Vec<SortRule> {
    let text = |value: serde_json::Value| value.as_str().unwrap_or_default().to_ascii_lowercase();
    sort.map(|sort| {
        sort.rules
            .iter()
            .map(|rule| SortRule {
                target: if rule.target.as_str() == "group" { "group" } else { "channel" },
                field: match text(serde_json::to_value(rule.field).unwrap_or_default()).as_str() {
                    "group" => "group",
                    "url" => "url",
                    _ => "other",
                },
                filter: rule.filter.clone(),
                sequence: rule.sequence.clone().unwrap_or_default(),
            })
            .collect()
    })
    .unwrap_or_default()
}

/// What the configuration currently holds for this target under the mapper's own names.
fn current_artifacts(files: &MapperFiles, target: &ConfigTargetDto, sources: &SourcesConfigDto) -> Result<Artifacts, String> {
    let mut templates = sources.templates.clone().unwrap_or_default();
    for file in yaml_files(&files.templates)? {
        templates.extend(parse_templates(&read_optional(&file)?)?);
    }
    let prefix = artifacts::template_prefix(&target.name);
    let mut own: Vec<(usize, String, String)> = templates
        .iter()
        .filter(|t| is_own_template(&target.name, &t.name))
        .filter_map(|t| match &t.value {
            TemplateValue::Single(value) => Some((t.name[prefix.len()..].parse().ok()?, t.name.clone(), value.clone())),
            TemplateValue::Multi(_) => None,
        })
        .collect();
    own.sort();

    let id = artifacts::mapping_id(&target.name);
    let mut mappers = vec![];
    for file in yaml_files(&files.mappings)? {
        if let Some(dto) = parse_mappings(&read_optional(&file)?)? {
            for mapping in dto.mappings.mapping.iter().filter(|m| m.id == id) {
                mappers.extend(mapping.mapper.iter().flatten().map(|m| (m.filter.clone(), m.script.clone())));
            }
        }
    }
    Ok(Artifacts {
        templates: own.into_iter().map(|(_, name, value)| (name, value)).collect(),
        filter: target.filter.clone(),
        mappers,
        sort: sort_rules(target.sort.as_ref()),
    })
}

pub fn read_target(files: &MapperFiles, name: &str) -> Result<TargetState, String> {
    let sources = parse_sources(&read_optional(&files.sources)?)?;
    let (inputs, target) = find_target(&sources, name)?;
    let read_only = |reason: &str, inputs: Vec<String>| {
        Ok(TargetState { inputs, read_only: Some(reason.to_string()), groups: vec![] })
    };

    let not_xtream = inputs.iter().any(|input| {
        sources.inputs.iter().any(|i| i.name.as_ref() == input.as_str() && !matches!(i.input_type, InputType::Xtream))
    });
    if not_xtream {
        return read_only("The mapper supports Xtream inputs only for now.", inputs);
    }
    if target.rename.as_ref().is_some_and(|r| !r.is_empty())
        || target.favourites.as_ref().is_some_and(|f| !f.is_empty())
        || target.processing_order != shared::model::ProcessingOrder::default()
    {
        return read_only("This target uses rename, favourites or another processing order.", inputs);
    }
    let mapping = target.mapping.clone().unwrap_or_default();
    if target.filter.trim() == FREE_FILTER && mapping.is_empty() && sort_rules(target.sort.as_ref()).is_empty() {
        return Ok(TargetState { inputs, read_only: None, groups: vec![] });
    }
    let current = current_artifacts(files, target, &sources)?;
    if mapping == [artifacts::mapping_id(name)] {
        if let Some(groups) = artifacts::parse(&current) {
            // anything edited by hand does not survive the round trip
            if artifacts::generate(name, &groups) == current {
                return Ok(TargetState { inputs, read_only: None, groups });
            }
        }
        return read_only("The mapping of this target was changed by hand; the mapper will not overwrite it.", inputs);
    }
    read_only("This target has its own filter rules. To map it, set its filter to Name ~ \"^$\" in Sources.", inputs)
}

fn template_items(artifacts: &Artifacts) -> Vec<Vec<String>> {
    artifacts
        .templates
        .iter()
        .map(|(name, value)| vec![format!("- name: {name}"), format!("  value: {}", yaml::quote(value))])
        .collect()
}

fn target_keys(target: &str, artifacts: &Artifacts) -> Vec<String> {
    let mut lines = vec![
        format!("filter: {}", yaml::quote(&artifacts.filter)),
        "mapping:".to_string(),
        format!("  - {}", artifacts::mapping_id(target)),
        "sort:".to_string(),
        "  rules:".to_string(),
    ];
    for rule in &artifacts.sort {
        lines.push(format!("    - target: {}", rule.target));
        lines.push(format!("      field: {}", rule.field));
        lines.push(format!("      filter: {}", yaml::quote(&rule.filter)));
        lines.push("      order: asc".to_string());
        lines.push("      sequence:".to_string());
        lines.extend(rule.sequence.iter().map(|s| format!("        - {}", yaml::quote(s))));
    }
    lines
}

fn mapping_item(target: &str, artifacts: &Artifacts) -> Vec<String> {
    let mut lines = vec![format!("- id: {}", artifacts::mapping_id(target)), "  mapper:".to_string()];
    for (filter, script) in &artifacts.mappers {
        lines.push(format!("    - filter: {}", yaml::quote(filter)));
        lines.push(format!("      script: {}", yaml::quote(script)));
    }
    lines
}

/// Everything of `source.yml` the mapper is not allowed to touch.
fn untouchable(text: &str, target: &str) -> Result<SourcesConfigDto, String> {
    let mut sources = parse_sources(text)?;
    let mut templates = sources.templates.take().unwrap_or_default();
    templates.retain(|t| !is_own_template(target, &t.name));
    sources.templates = Some(templates);
    for source in &mut sources.sources {
        for t in source.targets.iter_mut().filter(|t| t.name == target) {
            t.filter = String::new();
            t.mapping = None;
            t.sort = None;
        }
    }
    Ok(sources)
}

fn other_mappings(text: &str, id: &str) -> Result<serde_json::Value, String> {
    let mut mappings = parse_mappings(text)?.map(|m| m.mappings.mapping).unwrap_or_default();
    mappings.retain(|m| m.id != id);
    serde_json::to_value(mappings).map_err(|err| err.to_string())
}

pub fn plan_save(files: &MapperFiles, name: &str, groups: &[MapperGroupDto]) -> Result<Changes, String> {
    let state = read_target(files, name)?;
    if let Some(reason) = state.read_only {
        return Err(reason);
    }
    artifacts::validate(groups)?;
    let known = |input: &str| state.inputs.iter().any(|i| i == input);
    if !groups.iter().all(|g| {
        g.whole.as_ref().is_none_or(|w| known(&w.input)) && g.picked.iter().chain(&g.excluded).all(|c| known(&c.input))
    }) {
        return Err("A group refers to an input this target does not read".to_string());
    }
    let generated = artifacts::generate(name, groups);
    let own = |template: &str| is_own_template(name, template);
    let mut changes = vec![];

    let old_sources = read_optional(&files.sources)?;
    let with_templates =
        yaml::replace_list_items(&old_sources, &["templates"], "name", own, &template_items(&generated))?;
    let new_sources = yaml::replace_target_keys(&with_templates, name, &target_keys(name, &generated))?;
    if untouchable(&old_sources, name)? != untouchable(&new_sources, name)? {
        return Err("Refusing to save: the edit of source.yml would change other settings".to_string());
    }
    changes.push((files.sources.clone(), new_sources));

    // The existing Sources screen moves templates into the template file.
    for file in yaml_files(&files.templates)? {
        let old = read_optional(&file)?;
        let new = yaml::replace_list_items(&old, &["templates"], "name", own, &[])?;
        if new == old {
            continue;
        }
        let mut before = parse_templates(&old)?;
        before.retain(|t| !own(&t.name));
        let remaining = if new.trim() == "templates:" { vec![] } else { parse_templates(&new)? };
        if before != remaining {
            return Err(format!("Refusing to save: the edit of {} would change other templates", file.display()));
        }
        let new = if remaining.is_empty() { "templates: []\n".to_string() } else { new };
        changes.push((file, new));
    }

    let id = artifacts::mapping_id(name);
    let mapping_file =
        if files.mappings.is_dir() { files.mappings.join(format!("{id}.yml")) } else { files.mappings.clone() };
    let old = read_optional(&mapping_file)?;
    let new = yaml::replace_list_items(&old, &["mappings", "mapping"], "id", |v| v == id, &[mapping_item(name, &generated)])?;
    if other_mappings(&old, &id)? != other_mappings(&new, &id)? {
        return Err("Refusing to save: the edit would change other mappings".to_string());
    }
    changes.push((mapping_file, new));
    Ok(changes)
}

/// The input names of a saved target.
pub fn target_inputs(files: &MapperFiles, name: &str) -> Option<Vec<String>> {
    let sources = parse_sources(&read_optional(&files.sources).ok()?).ok()?;
    find_target(&sources, name).ok().map(|(inputs, _)| inputs)
}

pub struct TemplateInfo {
    pub name: String,
    /// the template text; several values are joined with ` | `
    pub value: String,
    pub multi: bool,
    /// `inline` (source.yml) or the name of the template file
    pub location: String,
    pub file: PathBuf,
    pub used_by: Vec<String>,
}

pub enum TemplateEdit {
    Save { old: Option<String>, name: String, value: String },
    Delete { name: String },
}

fn template_files(files: &MapperFiles) -> Result<Vec<PathBuf>, String> { yaml_files(&files.templates) }

/// Hash of every file a template edit may touch.
pub fn templates_revision(files: &MapperFiles) -> Result<String, String> {
    let mut hasher = blake3::Hasher::new();
    for path in std::iter::once(files.sources.clone()).chain(template_files(files)?) {
        hasher.update(read_optional(&path)?.as_bytes());
    }
    Ok(hasher.finalize().to_hex().to_string())
}

pub fn list_templates(files: &MapperFiles) -> Result<Vec<TemplateInfo>, String> {
    let sources = parse_sources(&read_optional(&files.sources)?)?;
    let mut all: Vec<(PatternTemplate, String, PathBuf)> = sources
        .templates
        .clone()
        .unwrap_or_default()
        .into_iter()
        .map(|t| (t, "inline".to_string(), files.sources.clone()))
        .collect();
    for file in template_files(files)? {
        let label = file.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
        for template in parse_templates(&read_optional(&file)?)? {
            all.push((template, label.clone(), file.clone()));
        }
    }
    let targets: Vec<(&str, &str)> =
        sources.sources.iter().flat_map(|s| s.targets.iter()).map(|t| (t.name.as_str(), t.filter.as_str())).collect();
    let texts: Vec<(&str, String)> = all
        .iter()
        .map(|(t, _, _)| {
            (
                t.name.as_str(),
                match &t.value {
                    TemplateValue::Single(v) => v.clone(),
                    TemplateValue::Multi(list) => list.join(" | "),
                },
            )
        })
        .collect();
    Ok(all
        .iter()
        .filter(|(t, _, _)| !is_generated_template(&t.name))
        .map(|(t, location, file)| {
            let placeholder = format!("!{}!", t.name);
            let mut used_by: Vec<String> =
                targets.iter().filter(|(_, f)| f.contains(&placeholder)).map(|(n, _)| (*n).to_string()).collect();
            used_by.extend(
                texts
                    .iter()
                    .filter(|(n, v)| *n != t.name && v.contains(&placeholder))
                    .map(|(n, _)| format!("template {n}")),
            );
            TemplateInfo {
                name: t.name.clone(),
                value: texts.iter().find(|(n, _)| *n == t.name).map(|(_, v)| v.clone()).unwrap_or_default(),
                multi: matches!(t.value, TemplateValue::Multi(_)),
                location: location.clone(),
                file: file.clone(),
                used_by,
            }
        })
        .collect())
}

/// Templates which the mapper generated itself (`wb_<target>_g<n>`) are not offered.
fn is_generated_template(name: &str) -> bool {
    name.strip_prefix("wb_").is_some_and(|rest| {
        rest.rsplit_once("_g").is_some_and(|(_, n)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
    })
}

fn valid_template_name(name: &str) -> bool { !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_') }

/// The file changes for one template edit. The result is parsed and every target filter is
/// compiled before anything is written.
pub fn plan_template(files: &MapperFiles, edit: &TemplateEdit) -> Result<Changes, String> {
    let current = list_templates(files)?;
    let mut texts: Vec<(PathBuf, String)> = vec![(files.sources.clone(), read_optional(&files.sources)?)];
    for file in template_files(files)? {
        texts.push((file.clone(), read_optional(&file)?));
    }
    let text_of = |texts: &mut Vec<(PathBuf, String)>, path: &Path| -> usize {
        texts.iter().position(|(p, _)| p == path).unwrap_or_else(|| {
            texts.push((path.to_path_buf(), String::new()));
            texts.len() - 1
        })
    };
    match edit {
        TemplateEdit::Delete { name } => {
            let info = current.iter().find(|t| &t.name == name).ok_or_else(|| format!("Unknown template `{name}`"))?;
            if !info.used_by.is_empty() {
                return Err(format!("Template `{name}` is used by {}", info.used_by.join(", ")));
            }
            let at = text_of(&mut texts, &info.file);
            texts[at].1 = yaml::remove_template(&texts[at].1, name)?;
        }
        TemplateEdit::Save { old, name, value } => {
            if !valid_template_name(name) {
                return Err("A template name has letters, digits and `_` only".to_string());
            }
            if value.trim().is_empty() {
                return Err("A template can't be empty".to_string());
            }
            let value = value.trim();
            match old {
                Some(old) => {
                    let info = current.iter().find(|t| &t.name == old).ok_or_else(|| format!("Unknown template `{old}`"))?;
                    if info.multi {
                        return Err("Templates with several values can't be edited here".to_string());
                    }
                    if name != old && current.iter().any(|t| &t.name == name) {
                        return Err(format!("A template `{name}` exists already"));
                    }
                    let at = text_of(&mut texts, &info.file);
                    texts[at].1 = yaml::set_template(&texts[at].1, old, name, value)?;
                    if name != old {
                        // targets and templates which use the old name follow it
                        let (from, to) = (format!("!{old}!"), format!("!{name}!"));
                        for (path, text) in &mut texts {
                            if path.extension().is_some_and(|e| e == "yml" || e == "yaml") && text.contains(&from) {
                                *text = text.replace(&from, &to);
                            }
                        }
                    }
                }
                None => {
                    if current.iter().any(|t| &t.name == name) {
                        return Err(format!("A template `{name}` exists already"));
                    }
                    // new templates go where most of the existing ones are
                    let inline = current.iter().filter(|t| t.location == "inline").count();
                    let in_files = current.len() - inline;
                    let target_file = if inline >= in_files {
                        files.sources.clone()
                    } else {
                        current.iter().find(|t| t.location != "inline").map_or_else(|| files.sources.clone(), |t| t.file.clone())
                    };
                    let at = text_of(&mut texts, &target_file);
                    texts[at].1 = yaml::add_template(&texts[at].1, name, value)?;
                }
            }
        }
    }
    // everything has to parse and every target filter has to compile
    let sources = parse_sources(&texts[0].1)?;
    let mut all = sources.templates.clone().unwrap_or_default();
    for (path, text) in texts.iter().skip(1) {
        if path.exists() || !text.is_empty() {
            all.extend(parse_templates(text)?);
        }
    }
    let prepared = shared::foundation::prepare_templates(&mut all).map_err(|err| err.to_string())?;
    for target in sources.sources.iter().flat_map(|s| s.targets.iter()) {
        shared::foundation::get_filter(&target.filter, Some(&prepared))
            .map_err(|err| format!("The filter of target `{}` would no longer be valid: {err}", target.name))?;
    }
    let before: Vec<(PathBuf, String)> = {
        let mut list = vec![(files.sources.clone(), read_optional(&files.sources)?)];
        for file in template_files(files)? {
            list.push((file.clone(), read_optional(&file)?));
        }
        list
    };
    Ok(texts.into_iter().filter(|(path, text)| before.iter().find(|(p, _)| p == path).is_none_or(|(_, old)| old != text)).collect())
}

/// Writes the files, keeping a copy of each previous version. Returns what is needed to undo.
pub fn apply(files: &MapperFiles, changes: &Changes) -> Result<Vec<(PathBuf, Option<String>)>, String> {
    let stamp = chrono::Local::now().format("%Y%m%d_%H%M%S");
    let mut undo = vec![];
    for (path, content) in changes {
        let previous = path.is_file().then(|| read_optional(path)).transpose()?;
        if previous.is_some() {
            let filename = path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
            std::fs::create_dir_all(&files.backup_dir).map_err(|err| format!("Can't create backup directory: {err}"))?;
            std::fs::copy(path, files.backup_dir.join(format!("{filename}_{stamp}")))
                .map_err(|err| format!("Can't back up {}: {err}", path.display()))?;
        }
        undo.push((path.clone(), previous));
        if let Err(err) = std::fs::write(path, content) {
            restore(&undo);
            return Err(format!("Can't write {}: {err}", path.display()));
        }
    }
    Ok(undo)
}

pub fn restore(undo: &[(PathBuf, Option<String>)]) {
    for (path, content) in undo {
        let result = match content {
            Some(content) => std::fs::write(path, content),
            None => std::fs::remove_file(path),
        };
        if let Err(err) = result {
            log::error!("Failed to restore {}: {err}", path.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shared::model::{MapperChannelRef, MapperSourceGroup};

    const SOURCE: &str = r#"# keep this comment
templates:
  - name: mine
    value: 'Group ~ "x"'
inputs:
  - name: tv
    type: xtream
    url: http://example.invalid
    username: u
    password: p
sources:
  - inputs: [tv]
    targets:
      - name: handmade   # and this one
        output:
          - type: m3u
        filter: '!mine!'
      - name: mapped
        output:
          - type: m3u
        filter: 'Name ~ "^$"'
"#;

    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }

    fn setup(name: &str) -> (Dir, MapperFiles) {
        let dir = std::env::temp_dir().join(format!("tuliprox-mapper-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        std::fs::write(dir.join("source.yml"), SOURCE).expect("source");
        let files = MapperFiles {
            sources: dir.join("source.yml"),
            templates: dir.join("template.yml"),
            mappings: dir.join("mapping.yml"),
            backup_dir: dir.join("backup"),
        };
        (Dir(dir), files)
    }

    fn groups() -> Vec<MapperGroupDto> {
        let channel = |id| MapperChannelRef { input: "tv".to_string(), id };
        vec![
            MapperGroupDto { name: "Sport".to_string(), picked: vec![channel(2), channel(1)], order: vec![2, 1], ..Default::default() },
            MapperGroupDto {
                name: "Kids' TV".to_string(),
                whole: Some(MapperSourceGroup { input: "tv".to_string(), group: "EU| KIDS".to_string() }),
                excluded: vec![channel(5)],
                order: vec![4, 3],
                ..Default::default()
            },
        ]
    }

    #[test]
    fn saves_reads_back_and_saves_again() {
        let (_dir, files) = setup("roundtrip");
        let changes = plan_save(&files, "mapped", &groups()).expect("plan");
        apply(&files, &changes).expect("apply");
        let source = std::fs::read_to_string(&files.sources).expect("read");
        assert!(source.contains("# keep this comment") && source.contains("# and this one"), "{source}");
        let state = read_target(&files, "mapped").expect("state");
        assert_eq!(state.read_only, None);
        assert_eq!(state.groups, groups());

        let fewer = vec![groups().remove(0)];
        apply(&files, &plan_save(&files, "mapped", &fewer).expect("plan")).expect("apply");
        assert_eq!(read_target(&files, "mapped").expect("state").groups, fewer);
        let source = std::fs::read_to_string(&files.sources).expect("read");
        assert!(!source.contains("wb_mapped_g2"), "{source}");
    }

    #[test]
    fn hand_written_targets_are_read_only() {
        let (_dir, files) = setup("readonly");
        assert!(read_target(&files, "handmade").expect("state").read_only.is_some());
        assert!(plan_save(&files, "handmade", &groups()).is_err());
    }

    #[test]
    fn a_hand_edit_blocks_further_saves() {
        let (_dir, files) = setup("handedit");
        apply(&files, &plan_save(&files, "mapped", &groups()).expect("plan")).expect("apply");
        let mapping = std::fs::read_to_string(&files.mappings).expect("read").replace("Sport", "Sports");
        std::fs::write(&files.mappings, mapping).expect("write");
        assert!(plan_save(&files, "mapped", &groups()).is_err());
    }
}
