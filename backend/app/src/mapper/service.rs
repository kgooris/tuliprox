//! The configuration files the filter wizard reads and writes.

use shared::model::{ConfigTargetDto, MappingsDto, PatternTemplate, SourcesConfigDto, TemplateDefinitionDto, TemplateDto, TemplateValue};
use std::path::{Path, PathBuf};

/// A filter that lets nothing through.
pub const FREE_FILTER: &str = r#"Name ~ "^$""#;

pub struct MapperFiles {
    pub sources: PathBuf,
    /// template file, or directory of template files
    pub templates: PathBuf,
    /// mapping file, or directory of mapping files
    pub mappings: PathBuf,
    pub backup_dir: PathBuf,
}

/// Files with their new content.
pub type Changes = Vec<(PathBuf, String)>;

pub(super) fn read_optional(path: &Path) -> Result<String, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(err) => Err(format!("Can't read {}: {err}", path.display())),
    }
}

pub(super) fn yaml_files(path: &Path) -> Result<Vec<PathBuf>, String> {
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

pub(super) fn parse_sources(text: &str) -> Result<SourcesConfigDto, String> {
    serde_saphyr::from_str(text).map_err(|err| format!("Can't parse source.yml: {err}"))
}

pub(super) fn parse_templates(text: &str) -> Result<Vec<PatternTemplate>, String> {
    if text.trim().is_empty() {
        return Ok(vec![]);
    }
    serde_saphyr::from_str::<TemplateDefinitionDto>(text)
        .map(|t| t.templates)
        .map_err(|err| format!("Can't parse template file: {err}"))
}

pub(super) fn parse_mappings(text: &str) -> Result<Option<MappingsDto>, String> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    serde_saphyr::from_str(text).map(Some).map_err(|err| format!("Can't parse mapping file: {err}"))
}

/// The filter the wizard works on; a `persist` filter runs at the very end and stays as it is.
pub fn filter_text(target: &ConfigTargetDto) -> &str { target.filter.processing.as_deref().unwrap_or_default() }

pub(super) fn find_target<'a>(sources: &'a SourcesConfigDto, name: &str) -> Result<(Vec<String>, &'a ConfigTargetDto), String> {
    let mut found = sources.sources.iter().flat_map(|source| {
        source.targets.iter().filter(|t| t.name == name).map(move |t| (source.inputs.iter().map(ToString::to_string).collect(), t))
    });
    match (found.next(), found.next()) {
        (Some(result), None) => Ok(result),
        (None, _) => Err(format!("Unknown target `{name}`")),
        _ => Err(format!("Several targets are called `{name}`")),
    }
}

pub fn list_templates(files: &MapperFiles) -> Result<Vec<TemplateDto>, String> {
    let sources = parse_sources(&read_optional(&files.sources)?)?;
    let mut all: Vec<(PatternTemplate, String)> = sources
        .templates
        .clone()
        .unwrap_or_default()
        .into_iter()
        .map(|t| (t, "inline".to_string()))
        .collect();
    for file in yaml_files(&files.templates)? {
        let label = file.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
        for template in parse_templates(&read_optional(&file)?)? {
            all.push((template, label.clone()));
        }
    }
    let targets: Vec<(&str, &str)> =
        sources.sources.iter().flat_map(|s| s.targets.iter()).map(|t| (t.name.as_str(), filter_text(t))).collect();
    let texts: Vec<(&str, String)> = all
        .iter()
        .map(|(t, _)| {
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
        .filter(|(t, _)| !crate::mapper::wizard::is_order_list(&t.name, &t.value))
        .map(|(t, location)| {
            let placeholder = format!("!{}!", t.name);
            let mut used_by: Vec<String> =
                targets.iter().filter(|(_, f)| f.contains(&placeholder)).map(|(n, _)| (*n).to_string()).collect();
            used_by.extend(
                texts
                    .iter()
                    .filter(|(n, v)| *n != t.name && v.contains(&placeholder))
                    .map(|(n, _)| format!("template {n}")),
            );
            TemplateDto {
                name: t.name.clone(),
                value: texts.iter().find(|(n, _)| *n == t.name).map(|(_, v)| v.clone()).unwrap_or_default(),
                multi: matches!(t.value, TemplateValue::Multi(_)),
                location: location.clone(),
                used_by,
            }
        })
        .collect())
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
