//! Reads and writes what the filter wizard shows: a filter template, its own groups (a mapping), its
//! order (list templates used by the sort rules of a target) and items in a second group (`favourites`).
//!
//! Only official configuration is written. Everything else in the files stays as it was: the new
//! text is parsed and compared with the expected result before it is used.

use crate::mapper::service::{filter_text, find_target, FREE_FILTER, parse_mappings, parse_sources, parse_templates, read_optional, yaml_files, Changes, MapperFiles};
use crate::mapper::yaml;
use crate::model::{CompiledMappings, CompiledTargetMappings, ConfigTarget};
use shared::foundation::filter_tree::{
    comparison, describe, escape, exact, filter_names, filter_of_names, id_of_order_pattern, id_order_pattern,
    id_pattern, CellKey, Entry, FilterTree, PatternOp, Pick,
};
use shared::foundation::{get_filter, prepare_templates};
use shared::model::{
    ConfigFavouritesDto, ConfigSortDto, ConfigSortRuleDto, ConfigTargetDto, ItemField, MapperDto, MapperType, MappingDefinitionDto,
    MappingDto, MappingsDto, PatternTemplate, Prepare, ProcessingOrder, SortOrder, SortTarget, SourcesConfigDto,
    M3uTargetOutputDto, TargetOutputDto, TemplateValue, WizardAutoOrder, WizardDirection, WizardDraftDto, WizardFileDiffDto,
    WizardGroupMove, WizardItemMove, WizardKind, WizardLayout, WizardMapperDto, WizardScriptDto, XtreamCluster,
};
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

/// Name used for a preview as long as the filter has no valid name.
const NO_NAME: &str = "wizard_preview";

/// The configuration files, as text and parsed.
#[derive(Clone)]
pub struct Config {
    pub sources: SourcesConfigDto,
    pub templates: Vec<(PathBuf, Vec<PatternTemplate>)>,
    pub mappings: Vec<(PathBuf, MappingsDto)>,
}

fn no_mappings() -> MappingsDto { MappingsDto { mappings: MappingDefinitionDto { templates: None, mapping: vec![] } } }

struct Texts {
    sources: String,
    templates: Vec<(PathBuf, String)>,
    mappings: Vec<(PathBuf, String)>,
}

impl Texts {
    fn load(files: &MapperFiles) -> Result<Self, String> {
        let read = |path: &PathBuf| -> Result<Vec<(PathBuf, String)>, String> {
            yaml_files(path)?.into_iter().map(|p| read_optional(&p).map(|text| (p, text))).collect()
        };
        Ok(Self { sources: read_optional(&files.sources)?, templates: read(&files.templates)?, mappings: read(&files.mappings)? })
    }

    fn parse(&self) -> Result<Config, String> {
        Ok(Config {
            sources: parse_sources(&self.sources)?,
            templates: self.templates.iter().map(|(p, t)| Ok((p.clone(), parse_templates(t)?))).collect::<Result<_, String>>()?,
            mappings: self
                .mappings
                .iter()
                .map(|(p, t)| Ok((p.clone(), parse_mappings(t)?.unwrap_or_else(no_mappings))))
                .collect::<Result<_, String>>()?,
        })
    }
}

impl Texts {
    /// `templates:` and `mapping:` without items are not valid.
    fn keep_lists_valid(&mut self) {
        self.sources = yaml::close_empty_list(&self.sources, &["templates"]);
        for (_, text) in &mut self.templates {
            *text = yaml::close_empty_list(text, &["templates"]);
        }
        for (_, text) in &mut self.mappings {
            *text = yaml::close_empty_list(text, &["mappings", "mapping"]);
        }
    }
}

/// Hash of every file the wizard may touch.
pub fn revision(files: &MapperFiles) -> Result<String, String> {
    let texts = Texts::load(files)?;
    let mut hasher = blake3::Hasher::new();
    hasher.update(texts.sources.as_bytes());
    for (path, text) in texts.templates.iter().chain(&texts.mappings) {
        hasher.update(path.to_string_lossy().as_bytes());
        hasher.update(text.as_bytes());
    }
    Ok(hasher.finalize().to_hex().to_string())
}

fn list_name(name: &str, what: &str, kind: WizardKind) -> String { format!("{name}_{what}_{}", kind.as_str()) }

/// Names of the lists with the order of a filter.
fn own_lists(name: &str) -> Vec<String> {
    WizardKind::ALL.iter().flat_map(|k| [list_name(name, "groups", *k), list_name(name, "order", *k)]).collect()
}

/// `my_tv_groups_live` belongs to `my_tv` when that filter exists.
pub fn is_order_list(name: &str, value: &TemplateValue) -> bool {
    matches!(value, TemplateValue::Multi(_))
        && WizardKind::ALL.iter().any(|k| {
            ["groups", "order"].iter().any(|w| name.strip_suffix(&format!("_{w}_{}", k.as_str())).is_some_and(|n| !n.is_empty()))
        })
}

fn cluster_of(kind: WizardKind) -> XtreamCluster {
    match kind {
        WizardKind::Live => XtreamCluster::Live,
        WizardKind::Vod => XtreamCluster::Video,
        WizardKind::Series => XtreamCluster::Series,
    }
}

pub fn kind_of(cluster: XtreamCluster) -> WizardKind {
    match cluster {
        XtreamCluster::Live => WizardKind::Live,
        XtreamCluster::Video => WizardKind::Vod,
        XtreamCluster::Series => WizardKind::Series,
    }
}

impl Config {
    pub fn load(files: &MapperFiles) -> Result<Self, String> { Texts::load(files)?.parse() }

    pub fn all_templates(&self) -> impl Iterator<Item = &PatternTemplate> {
        self.sources.templates.iter().flatten().chain(self.templates.iter().flat_map(|(_, list)| list)).chain(
            self.mappings.iter().flat_map(|(_, dto)| dto.mappings.templates.iter().flatten()),
        )
    }

    pub fn prepared(&self) -> Result<Vec<PatternTemplate>, String> {
        prepare_templates(&mut self.all_templates().cloned().collect()).map_err(|err| err.to_string())
    }

    fn list(&self, name: &str) -> Option<&Vec<String>> {
        self.all_templates().find(|t| t.name == name).and_then(|t| match &t.value {
            TemplateValue::Multi(list) => Some(list),
            TemplateValue::Single(_) => None,
        })
    }

    fn targets(&self) -> impl Iterator<Item = &ConfigTargetDto> { self.sources.sources.iter().flat_map(|s| &s.targets) }

    fn targets_mut(&mut self) -> impl Iterator<Item = &mut ConfigTargetDto> {
        self.sources.sources.iter_mut().flat_map(|s| &mut s.targets)
    }

    pub fn target(&self, name: &str) -> Result<&ConfigTargetDto, String> { find_target(&self.sources, name).map(|(_, t)| t) }

    /// Inputs of a target, or all.
    pub fn inputs(&self, target: Option<&str>) -> Result<Vec<String>, String> {
        match target {
            Some(name) => find_target(&self.sources, name).map(|(inputs, _)| inputs),
            None => Ok(self.sources.inputs.iter().map(|i| i.name.to_string()).collect()),
        }
    }

    /// The inputs these filters can let something through of; all of them when that can't be told.
    pub fn needed_inputs(&self, target: Option<&str>, texts: &[&str]) -> Result<Vec<String>, String> {
        let all = self.inputs(target)?;
        if all.len() < 2 || target.is_some_and(|name| self.target(name).map_or(true, changed_names)) {
            return Ok(all);
        }
        let Ok(templates) = self.prepared() else { return Ok(all) };
        let mut found: HashSet<String> = HashSet::new();
        let mut seen: HashSet<String> = HashSet::new();
        let mut todo: Vec<String> = texts.iter().map(ToString::to_string).collect();
        while let Some(text) = todo.pop() {
            let Ok(tree) = FilterTree::read(&text, &templates, &all) else { return Ok(all) };
            if tree.is_empty() || tree.all_inputs() {
                return Ok(all);
            }
            found.extend(tree.input_names());
            for name in tree.refs.into_iter().filter(|name| seen.insert(name.clone())) {
                match self.all_templates().find(|t| t.name == name).map(|t| &t.value) {
                    Some(TemplateValue::Single(text)) => todo.push(text.clone()),
                    _ => return Ok(all),
                }
            }
        }
        let needed: Vec<String> = all.iter().filter(|name| found.contains(*name)).cloned().collect();
        Ok(if needed.is_empty() { all } else { needed })
    }

    fn mapping(&self, id: &str) -> Option<&MappingDto> {
        self.mappings.iter().flat_map(|(_, dto)| &dto.mappings.mapping).find(|m| m.id == id)
    }

    /// Targets whose filter holds `!name!`.
    pub fn users(&self, name: &str) -> Vec<String> {
        let mark = format!("!{name}!");
        self.targets().filter(|t| filter_text(t).contains(&mark)).map(|t| t.name.clone()).collect()
    }
}

// ---------- own groups <-> mapping ----------

/// One group or some items of one type, or nothing when the filter says more than that.
fn simple_filter(text: &str, inputs: &[String]) -> Option<Vec<(CellKey, Entry)>> {
    let tree = FilterTree::read(text, &[], inputs).ok()?;
    let entries: Vec<(CellKey, Entry)> =
        tree.cells.into_iter().flat_map(|(key, list)| list.into_iter().map(move |e| (key.clone(), e))).collect();
    let simple = |e: &Entry| {
        e.except.is_empty()
            && e.drop.is_empty()
            && e.text.is_empty()
            && match e.pick {
                Pick::Group(_) => e.ids.is_none(),
                Pick::Items => true,
                Pick::All | Pick::Rule(_) => false,
            }
    };
    (tree.refs.is_empty() && !entries.is_empty() && entries.iter().all(|(_, e)| simple(e))).then_some(entries)
}

/// The group name of `@Group = "name"`.
fn fixed_group(script: &str) -> Option<String> {
    let value = script.trim().strip_prefix("@Group")?.trim_start().strip_prefix('=')?.trim();
    let inner = value.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return None,
            '\\' => out.push(chars.next().filter(|c| matches!(c, '"' | '\\'))?),
            c => out.push(c),
        }
    }
    Some(out)
}

fn read_mapping(mapping: &MappingDto, inputs: &[String]) -> Option<(Vec<WizardGroupMove>, Vec<WizardItemMove>)> {
    if mapping.counter.as_ref().is_some_and(|c| !c.is_empty()) || mapping.match_as_ascii || !mapping.stage.is_processing() {
        return None;
    }
    let (mut groups, mut items): (Vec<WizardGroupMove>, Vec<WizardItemMove>) = (vec![], vec![]);
    for mapper in mapping.mapper.iter().flatten() {
        if mapper.name.is_some() || !mapper.mapper_type.is_dsl() {
            return None;
        }
        let to = fixed_group(&mapper.script)?;
        for (key, entry) in simple_filter(&mapper.filter, inputs)? {
            for kind in WizardKind::ALL.into_iter().filter(|k| key.has_kind(*k)) {
                if let Some(ids) = &entry.ids {
                    items.extend(ids.iter().map(|id| WizardItemMove { kind, input: key.input.clone(), id: *id, to: to.clone() }));
                } else if let (Pick::Group(from), None, true) = (&entry.pick, &key.input, items.is_empty()) {
                    groups.push(WizardGroupMove { kind, from: from.clone(), to: to.clone() });
                } else {
                    return None;
                }
            }
        }
    }
    Some((groups, items))
}

fn set_group_script(name: &str) -> String { format!("@Group = \"{}\"", name.replace('\\', "\\\\").replace('"', "\\\"")) }

fn item_filters(items: &[&WizardItemMove]) -> Vec<String> {
    let mut by: BTreeMap<(WizardKind, Option<&String>), Vec<u32>> = BTreeMap::new();
    for item in items {
        by.entry((item.kind, item.input.as_ref())).or_default().push(item.id);
    }
    by.into_iter()
        .map(|((kind, input), ids)| {
            let input = input.map(|i| format!("{} AND ", comparison("Input", &exact(i)))).unwrap_or_default();
            format!("({input}Type = {} AND {})", kind.as_str(), comparison("Url", &id_pattern(Some(kind), &ids)))
        })
        .collect()
}

/// Each step of a mapping sees the group the step before gave, so `B` has to leave before `A` becomes `B`.
fn ordered_moves(moves: &[WizardGroupMove]) -> Result<Vec<&WizardGroupMove>, String> {
    let mut left: Vec<&WizardGroupMove> = moves.iter().filter(|m| m.from != m.to).collect();
    let mut done = vec![];
    while !left.is_empty() {
        let free = |m: &WizardGroupMove| !left.iter().any(|o| o.kind == m.kind && o.from == m.to);
        let (ready, rest): (Vec<_>, Vec<_>) = left.iter().partition(|m| free(m));
        if ready.is_empty() {
            let names: Vec<&str> = rest.iter().map(|m: &&WizardGroupMove| m.from.as_str()).collect();
            return Err(format!("These groups swap names, which a mapping can't do in one go: {}. Give one of them another name.", names.join(", ")));
        }
        done.extend(ready);
        left = rest;
    }
    Ok(done)
}

fn mappers_of(layout: &WizardLayout) -> Result<Vec<WizardMapperDto>, String> {
    let mut out: Vec<(String, Vec<String>)> = vec![];
    for step in ordered_moves(&layout.groups)? {
        let filter = format!("(Type = {} AND {})", step.kind.as_str(), comparison("Group", &exact(&step.from)));
        match out.last_mut() {
            Some((to, filters)) if *to == step.to => filters.push(filter),
            _ => out.push((step.to.clone(), vec![filter])),
        }
    }
    let mut by: Vec<(&str, Vec<&WizardItemMove>)> = vec![];
    for item in &layout.items {
        match by.iter_mut().find(|(to, _)| *to == item.to) {
            Some((_, list)) => list.push(item),
            None => by.push((&item.to, vec![item])),
        }
    }
    let step = |filter: String, to: &str| WizardMapperDto { filter, script: set_group_script(to), name: None, rhai: false };
    let mut mappers: Vec<WizardMapperDto> = out.iter().map(|(to, f)| step(f.join(" OR "), to)).collect();
    mappers.extend(by.into_iter().map(|(to, items)| step(item_filters(&items).join(" OR "), to)));
    Ok(mappers)
}

// ---------- order <-> sort rules ----------

fn rule(target: SortTarget, field: ItemField, order: SortOrder, filter: String, sequence: Option<Vec<String>>) -> ConfigSortRuleDto {
    ConfigSortRuleDto { target, field, order, natural: false, sequence, filter, t_sequence: None, t_filter: None }
}

fn sort_rules(name: &str, layout: &WizardLayout) -> Vec<ConfigSortRuleDto> {
    let mut rules = vec![];
    for kind in WizardKind::ALL {
        if !layout.order(kind).groups.is_empty() {
            let list = vec![format!("!{}!", list_name(name, "groups", kind))];
            rules.push(rule(SortTarget::Group, ItemField::Group, SortOrder::None, format!("Type = {}", kind.as_str()), Some(list)));
        }
    }
    for kind in WizardKind::ALL {
        if !layout.order(kind).items.is_empty() {
            let list = vec![format!("!{}!", list_name(name, "order", kind))];
            rules.push(rule(SortTarget::Channel, ItemField::Url, SortOrder::None, format!("Type = {}", kind.as_str()), Some(list)));
        }
    }
    // the rule of one group goes before the rule for all groups
    let mut auto: Vec<&WizardAutoOrder> = layout.auto.iter().collect();
    auto.sort_by_key(|a| a.group.is_none());
    for a in auto {
        let order = match a.direction {
            WizardDirection::Asc => SortOrder::Asc,
            WizardDirection::Desc => SortOrder::Desc,
            WizardDirection::None => SortOrder::None,
        };
        if order == SortOrder::None && a.first.is_empty() {
            continue;
        }
        let group = a.group.as_ref().map(|g| format!(" AND {}", comparison("Group", &exact(g)))).unwrap_or_default();
        let first = (!a.first.is_empty()).then(|| a.first.iter().map(|t| format!("(?i){}", escape(t))).collect());
        let by_name = rule(SortTarget::Channel, ItemField::Name, order, format!("Type = {}{group}", a.kind.as_str()), first);
        rules.push(ConfigSortRuleDto { natural: a.natural, ..by_name });
    }
    rules
}

fn read_auto(rule: &ConfigSortRuleDto) -> Option<WizardAutoOrder> {
    if rule.target != SortTarget::Channel || rule.field != ItemField::Name {
        return None;
    }
    let tree = FilterTree::read(&rule.filter, &[], &[]).ok()?;
    let mut cells = tree.cells.into_iter();
    let (Some((CellKey { input: None, kind: Some(kind) }, entries)), None) = (cells.next(), cells.next()) else { return None };
    let [entry] = &entries[..] else { return None };
    let group = match &entry.pick {
        Pick::All => None,
        Pick::Group(name) => Some(name.clone()),
        Pick::Rule(_) | Pick::Items => return None,
    };
    let bare = Entry::new(entry.pick.clone());
    if *entry != bare || !tree.refs.is_empty() {
        return None;
    }
    let first = rule
        .sequence
        .iter()
        .flatten()
        .map(|p| match describe(p.strip_prefix("(?i)")?) {
            (PatternOp::Contains, text) => Some(text),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    let direction = match rule.order {
        SortOrder::Asc => WizardDirection::Asc,
        SortOrder::Desc => WizardDirection::Desc,
        SortOrder::None => WizardDirection::None,
    };
    Some(WizardAutoOrder { kind, group, direction, natural: rule.natural, first })
}

fn read_favourite(favourite: &ConfigFavouritesDto, inputs: &[String]) -> Option<Vec<WizardItemMove>> {
    if favourite.match_as_ascii {
        return None;
    }
    let kind = kind_of(favourite.cluster);
    let entries = simple_filter(&favourite.filter, inputs)?;
    let mut out = vec![];
    for (key, entry) in entries {
        if key.has_kind(kind) {
            out.extend(entry.ids?.into_iter().map(|id| WizardItemMove { kind, input: key.input.clone(), id, to: favourite.group.to_string() }));
        }
    }
    Some(out)
}

fn favourites_of(layout: &WizardLayout) -> Vec<ConfigFavouritesDto> {
    let mut by: Vec<((WizardKind, &str), Vec<&WizardItemMove>)> = vec![];
    for item in &layout.also {
        match by.iter_mut().find(|(k, _)| *k == (item.kind, item.to.as_str())) {
            Some((_, list)) => list.push(item),
            None => by.push(((item.kind, &item.to), vec![item])),
        }
    }
    by.into_iter()
        .map(|((kind, to), items)| ConfigFavouritesDto {
            cluster: cluster_of(kind),
            group: to.into(),
            filter: item_filters(&items).join(" OR "),
            match_as_ascii: false,
            t_filter: None,
        })
        .collect()
}

/// Own groups and order of the filter `name` in this target, plus what is not the wizard's.
struct TargetLayout {
    layout: WizardLayout,
    other_favourites: Vec<ConfigFavouritesDto>,
    /// mapping ids of the target which the wizard did not make
    scripts: Vec<String>,
    own_mapping: bool,
}

fn read_layout(config: &Config, name: &str, target: Option<&str>) -> Result<TargetLayout, String> {
    let mut layout = WizardLayout::default();
    let inputs = config.inputs(target)?;
    for kind in WizardKind::ALL {
        let group = |p: &String| match describe(p) {
            (PatternOp::Is, text) => Some(text),
            _ => None,
        };
        let order = layout.order_mut(kind);
        order.groups = config.list(&list_name(name, "groups", kind)).into_iter().flatten().filter_map(group).collect();
        order.items =
            config.list(&list_name(name, "order", kind)).into_iter().flatten().filter_map(|p| id_of_order_pattern(p)).collect();
    }
    let own = config.mapping(name).and_then(|m| read_mapping(m, &inputs));
    let own_mapping = own.is_some();
    if let Some((groups, items)) = own {
        (layout.groups, layout.items) = (groups, items);
    }
    let mut result = TargetLayout { layout, other_favourites: vec![], scripts: vec![], own_mapping };
    let Some(target) = target else { return Ok(result) };
    let target = config.target(target)?;
    let lists: Vec<String> = own_lists(name).into_iter().map(|l| format!("!{l}!")).collect();
    for r in target.sort.iter().flat_map(|s| &s.rules) {
        let is_list = |r: &ConfigSortRuleDto| r.sequence.as_ref().is_some_and(|s| matches!(&s[..], [one] if lists.contains(one)));
        if is_list(r) {
            continue;
        }
        match read_auto(r) {
            Some(auto) => result.layout.auto.push(auto),
            None => result.layout.rules.push(ConfigSortRuleDto { t_sequence: None, t_filter: None, ..r.clone() }),
        }
    }
    for favourite in target.favourites.iter().flatten() {
        match read_favourite(favourite, &inputs) {
            Some(items) => result.layout.also.extend(items),
            None => result.other_favourites.push(favourite.clone()),
        }
    }
    let filters = filter_names(filter_text(target)).unwrap_or_default();
    for id in target.mapping.iter().flatten() {
        let wizard_made = |id: &String| (id == name || filters.contains(id)) && config.mapping(id).is_none_or(|m| read_mapping(m, &inputs).is_some());
        if !wizard_made(id) {
            result.scripts.push(id.clone());
        }
    }
    Ok(result)
}

/// Whether the target uses the filter without the own groups and order that were saved with it. That is
/// so when the filter was made first and the target was pointed to it later.
pub fn is_unlinked(config: &Config, name: &str, target: &str) -> bool {
    if !config.users(name).iter().any(|user| user == target) {
        return false;
    }
    let (Ok(inputs), Ok(target)) = (config.inputs(Some(target)), config.target(target)) else { return false };
    let has_groups = config.mapping(name).is_some_and(|m| read_mapping(m, &inputs).is_some());
    let no_mapping = has_groups && !target.mapping.iter().flatten().any(|id| id == name);
    let sorts_by = |list: &String| {
        let mark = format!("!{list}!");
        target.sort.iter().flat_map(|s| &s.rules).filter_map(|r| r.sequence.as_ref()).any(|s| s.contains(&mark))
    };
    no_mapping || own_lists(name).iter().any(|list| config.list(list).is_some() && !sorts_by(list))
}

/// The own groups, order and scripts of a filter as the wizard shows them.
pub fn open(config: &Config, name: Option<&str>, target: Option<&str>) -> Result<(WizardLayout, Vec<WizardScriptDto>), String> {
    let found = read_layout(config, name.unwrap_or(NO_NAME), target)?;
    let scripts = found
        .scripts
        .iter()
        .map(|id| {
            let mapping = config.mapping(id);
            let mappers: Vec<&MapperDto> = mapping.iter().flat_map(|m| m.mapper.iter().flatten()).collect();
            let assigns = regex::Regex::new(r"(?i)@(\w+)\s*=[^>~=]").ok();
            let only_groups = mapping.is_some_and(|m| m.counter.as_ref().is_none_or(Vec::is_empty))
                && mappers.iter().all(|m| {
                    m.mapper_type.is_dsl()
                        && !m.script.contains("add_favourite")
                        && assigns.as_ref().is_some_and(|re| re.captures_iter(&m.script).all(|c| c[1].eq_ignore_ascii_case("group")))
                });
            let uses = |t: &&ConfigTargetDto| Some(t.name.as_str()) != target && t.mapping.iter().flatten().any(|m| m == id);
            WizardScriptDto {
                id: id.clone(),
                mappers: mappers.iter().map(|m| WizardMapperDto { filter: m.filter.clone(), script: m.script.clone(), name: m.name.clone(), rhai: !m.mapper_type.is_dsl() }).collect(),
                only_groups,
                used_by: config.targets().filter(uses).map(|t| t.name.clone()).collect(),
            }
        })
        .collect();
    Ok((found.layout, scripts))
}

impl Config {
    /// A mapping of this target that runs after the guide is there.
    pub fn needs_guide(&self, target: &ConfigTargetDto) -> bool {
        target.mapping.iter().flatten().any(|id| self.mapping(id).is_some_and(|m| !m.stage.is_processing()))
    }
}

/// The filter of this target sees names that rename or mapping already changed.
pub fn changed_names(target: &ConfigTargetDto) -> bool {
    let rename = target.rename.as_ref().is_some_and(|r| !r.is_empty());
    let map = target.mapping.as_ref().is_some_and(|m| !m.is_empty());
    match target.processing_order {
        ProcessingOrder::Frm | ProcessingOrder::Fmr => false,
        ProcessingOrder::Rfm => rename,
        ProcessingOrder::Mfr => map,
        ProcessingOrder::Rmf | ProcessingOrder::Mrf => rename || map,
    }
}

// ---------- change ----------

/// Where a template is stored.
#[derive(Clone, PartialEq, Eq, Debug)]
enum Place {
    Sources,
    File(PathBuf),
}

impl Place {
    /// Tuliprox writes `template.yml` itself; other files of a template directory are not touched.
    fn editable(&self, single_file: bool) -> bool {
        match self {
            Self::Sources => true,
            Self::File(path) => single_file || path.file_name().is_some_and(|name| name == "template.yml"),
        }
    }
}

/// What will be different, before it is written as text.
struct Plan {
    name: String,
    old: Option<String>,
    place: Place,
    /// `None`: the filter text stays exactly as it is
    text: Option<String>,
    /// lists with the order; `None`: they stay
    lists: Option<Vec<(String, Vec<String>)>>,
    /// lists which are replaced
    old_lists: Vec<String>,
    /// mapping id and its new steps; without steps it is removed
    mappings: Vec<(String, Vec<WizardMapperDto>)>,
    /// changed targets
    targets: Vec<ConfigTargetDto>,
}

fn valid_name(name: &str) -> Result<(), String> {
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err("Use letters, digits and _ only for the name of a filter.".to_string());
    }
    if WizardKind::ALL.iter().any(|k| ["groups", "order"].iter().any(|w| name.ends_with(&format!("_{w}_{}", k.as_str())))) {
        return Err("Names which end in _groups_... or _order_... are used for the order of a filter.".to_string());
    }
    Ok(())
}

fn free_name(config: &Config, wanted: &str) -> String {
    let taken = |name: &str| config.all_templates().any(|t| t.name == name);
    let mut name = wanted.to_string();
    let mut number = 2;
    while taken(&name) {
        name = format!("{wanted}_{number}");
        number += 1;
    }
    name
}

fn plan(files: &MapperFiles, config: &Config, draft: &WizardDraftDto, preview: bool) -> Result<Plan, String> {
    let mut name = draft.name.trim().to_string();
    if preview && (valid_name(&name).is_err() || (draft.old.as_ref() != Some(&name) && config.all_templates().any(|t| t.name == name))) {
        name = free_name(config, NO_NAME);
    }
    if draft.old.as_ref() != Some(&name) {
        valid_name(&name)?;
    }
    if draft.text.trim().is_empty() {
        return Err("Choose at least one group or item.".to_string());
    }
    let find = |wanted: &str| {
        let inline = config.sources.templates.iter().flatten().find(|t| t.name == wanted).map(|t| (Place::Sources, t));
        inline.or_else(|| {
            config.templates.iter().find_map(|(p, list)| list.iter().find(|t| t.name == wanted).map(|t| (Place::File(p.clone()), t)))
        })
    };
    // saving Sources moves templates to the template file, so that is where new ones go as soon as it holds any
    let single_file = !files.templates.is_dir();
    let new_place = match config.templates.first() {
        Some((path, list)) if single_file && !list.is_empty() => Place::File(path.clone()),
        _ => Place::Sources,
    };
    let mut place = new_place;
    let mut old_text = None;
    if let Some(old) = &draft.old {
        let (at, template) = find(old).ok_or_else(|| format!("The filter {old} does not exist any more."))?;
        let TemplateValue::Single(text) = &template.value else { return Err(format!("{old} is a list, not a filter.")) };
        if !draft.only_target && !at.editable(single_file) {
            return Err(format!("The filter {old} is stored in a template directory and can only be changed there."));
        }
        if at.editable(single_file) {
            place = at;
        }
        old_text = Some(text.clone());
    }
    if draft.only_target {
        let target = draft.target.as_ref().ok_or("No target is given.")?;
        if draft.old.as_ref() == Some(&name) {
            name = free_name(config, &format!("{name}_{}", target.replace(|c: char| !c.is_ascii_alphanumeric(), "_")));
        }
    }
    let renamed = !draft.only_target && draft.old.as_ref().is_some_and(|old| *old != name);
    if (draft.old.is_none() || renamed || draft.only_target) && config.all_templates().any(|t| t.name == name) {
        return Err(format!("There is already a filter called {name}."));
    }
    if renamed && !single_file {
        let mark = format!("!{}!", draft.old.clone().unwrap_or_default());
        let fixed = config.templates.iter().filter(|(path, _)| !Place::File(path.clone()).editable(false));
        if fixed.flat_map(|(_, l)| l).any(|t| t.value.to_string().contains(&mark)) {
            return Err("A template in the template directory uses this filter, so it can't get another name.".to_string());
        }
    }

    let source_name = draft.old.clone().unwrap_or_else(|| name.clone());
    let before = read_layout(config, &source_name, draft.target.as_deref())?;
    // an existing filter that this target does not use yet: it is added, like a new one
    let joins = |target: &String| draft.old.as_ref().is_some_and(|old| !draft.only_target && !config.users(old).contains(target));
    let joining = draft.target.as_ref().filter(|target| joins(target));
    let same_layout = before.layout == draft.layout && !draft.only_target && draft.drop_scripts.is_empty();
    let layout_changed = !same_layout && (draft.old.is_some() || !draft.layout.is_empty() || !draft.drop_scripts.is_empty()) || (renamed && !draft.layout.is_empty())
        || draft.old.as_ref().is_some_and(|old| config.users(old).iter().any(|user| is_unlinked(config, old, user)))
        || (joining.is_some() && !draft.layout.is_empty());

    let mut lists = vec![];
    let mut mappings: Vec<(String, Vec<WizardMapperDto>)> = vec![];
    let mut mappers = vec![];
    if layout_changed {
        for kind in WizardKind::ALL {
            let order = draft.layout.order(kind);
            if !order.groups.is_empty() {
                lists.push((list_name(&name, "groups", kind), order.groups.iter().map(|g| exact(g)).collect()));
            }
            if !order.items.is_empty() {
                lists.push((list_name(&name, "order", kind), order.items.iter().map(|i| id_order_pattern(kind, *i)).collect()));
            }
        }
        mappers = mappers_of(&draft.layout)?;
        if config.mapping(&name).is_some() && !(before.own_mapping && name == source_name) {
            if !mappers.is_empty() {
                return Err(format!("There is already a mapping called {name}, made by hand. Give the filter another name."));
            }
        } else if !mappers.is_empty() || before.own_mapping && name == source_name {
            mappings.push((name.clone(), mappers.clone()));
        }
        if renamed && before.own_mapping {
            mappings.push((source_name.clone(), vec![]));
        }
    }
    for script in &draft.scripts {
        if config.mapping(&script.id).is_none() {
            return Err(format!("The mapping {} does not exist any more.", script.id));
        }
        mappings.push((script.id.clone(), script.mappers.clone()));
    }

    let affected: Vec<String> = match (&draft.old, &draft.target) {
        (Some(_), Some(target)) if draft.only_target => vec![target.clone()],
        (Some(old), _) => config.users(old).into_iter().chain(joining.cloned()).collect(),
        (None, Some(target)) => vec![target.clone()],
        (None, None) => vec![],
    };
    let mut targets = vec![];
    for target_name in &affected {
        let current = config.target(target_name)?;
        let mut target = current.clone();
        let current_filter = filter_text(current);
        let new_filter = match &draft.old {
            Some(old) if *old == name && joining != Some(target_name) => current_filter.to_string(),
            Some(old) if joining != Some(target_name) => current_filter.replace(&format!("!{old}!"), &format!("!{name}!")),
            None if draft.inline => filter_of_names(std::slice::from_ref(&name)),
            _ => match filter_names(current_filter) {
                Some(mut names) => {
                    names.push(name.clone());
                    filter_of_names(&names)
                }
                None if current_filter.trim().is_empty() || current_filter.trim() == FREE_FILTER => format!("!{name}!"),
                None => format!("({}) OR (!{name}!)", current_filter.trim()),
            },
        };
        if new_filter != current_filter {
            target.filter.processing = Some(new_filter);
        }
        if let (Some(old), Some(persist)) = (draft.old.as_ref().filter(|_| !draft.only_target), &mut target.filter.persist) {
            *persist = persist.replace(&format!("!{old}!"), &format!("!{name}!"));
        }
        if layout_changed {
            let mut own = read_layout(config, &source_name, Some(target_name))?;
            let mut layout = draft.layout.clone();
            if draft.target.as_ref() != Some(target_name) {
                // groups and order belong to the filter; what this target has for itself stays
                if own.layout.auto != before.layout.auto {
                    layout.auto.clone_from(&own.layout.auto);
                }
                if own.layout.also != before.layout.also {
                    layout.also.clone_from(&own.layout.also);
                }
                if own.layout.rules != before.layout.rules {
                    layout.rules.clone_from(&own.layout.rules);
                }
            }
            let mut ids: Vec<String> = target.mapping.unwrap_or_default();
            ids.retain(|id| !(draft.drop_scripts.contains(id) || own.own_mapping && *id == source_name));
            if !mappers.is_empty() {
                // after the scripts: what is set by hand wins
                ids.push(name.clone());
            }
            target.mapping = (!ids.is_empty()).then_some(ids);
            let mut rules = sort_rules(&name, &layout);
            rules.extend(layout.rules.iter().cloned());
            // a plugin that sorts stays
            let match_as_ascii = target.sort.as_ref().is_some_and(|s| s.match_as_ascii);
            let strategy = target.sort.and_then(|s| s.strategy);
            target.sort =
                (!rules.is_empty() || strategy.is_some()).then_some(ConfigSortDto { match_as_ascii, rules, strategy });
            own.other_favourites.extend(favourites_of(&layout));
            target.favourites = (!own.other_favourites.is_empty()).then_some(own.other_favourites);
        }
        if target != *current {
            targets.push(target);
        }
    }
    let old_lists = if layout_changed && !draft.only_target {
        own_lists(&source_name).into_iter().filter(|l| config.list(l).is_some()).collect()
    } else {
        vec![]
    };
    let text = (old_text.as_deref().map(str::trim) != Some(draft.text.trim()) || draft.only_target).then(|| draft.text.trim().to_string());
    Ok(Plan {
        old: draft.old.clone().filter(|_| !draft.only_target),
        name,
        place,
        text,
        lists: layout_changed.then_some(lists),
        old_lists,
        mappings,
        targets,
    })
}

fn template(name: &str, value: TemplateValue) -> PatternTemplate {
    PatternTemplate { name: name.to_string(), value, placeholder: String::new() }
}

impl Plan {
    /// The configuration as it will be.
    fn apply(&self, config: &Config, files: &MapperFiles) -> Config {
        let mut new = config.clone();
        let rename = self.old.as_ref().filter(|old| **old != self.name).map(|old| (format!("!{old}!"), format!("!{}!", self.name)));
        for target in &self.targets {
            for t in new.targets_mut().filter(|t| t.name == target.name) {
                *t = target.clone();
            }
        }
        if let Some((from, to)) = &rename {
            let swap = |value: &mut TemplateValue| match value {
                TemplateValue::Single(text) => *text = text.replace(from, to),
                TemplateValue::Multi(list) => list.iter_mut().for_each(|text| *text = text.replace(from, to)),
            };
            new.sources.templates.iter_mut().flatten().for_each(|t| swap(&mut t.value));
            for persist in new.targets_mut().filter_map(|t| t.filter.persist.as_mut()) {
                *persist = persist.replace(from, to);
            }
            new.templates.iter_mut().flat_map(|(_, l)| l).for_each(|t| swap(&mut t.value));
            for (_, dto) in &mut new.mappings {
                dto.mappings.templates.iter_mut().flatten().for_each(|t| swap(&mut t.value));
                for mapper in dto.mappings.mapping.iter_mut().filter_map(|m| m.mapper.as_mut()).flatten() {
                    mapper.filter = mapper.filter.replace(from, to);
                }
            }
        }
        let list = match &self.place {
            Place::Sources => new.sources.templates.get_or_insert_with(Vec::new),
            Place::File(path) => {
                let at = new.templates.iter().position(|(p, _)| p == path).unwrap_or_else(|| {
                    new.templates.push((path.clone(), vec![]));
                    new.templates.len() - 1
                });
                &mut new.templates[at].1
            }
        };
        match self.old.as_ref().and_then(|old| list.iter_mut().find(|t| t.name == *old)) {
            Some(found) => {
                found.name.clone_from(&self.name);
                if let Some(text) = &self.text {
                    found.value = TemplateValue::Single(text.clone());
                }
            }
            None => list.push(template(&self.name, TemplateValue::Single(self.text.clone().unwrap_or_default()))),
        }
        if let Some(lists) = &self.lists {
            list.extend(lists.iter().map(|(name, values)| template(name, TemplateValue::Multi(values.clone()))));
            let fresh: HashSet<&String> = lists.iter().map(|(n, _)| n).collect();
            let added = lists.len();
            let start = list.len() - added;
            let mut at = 0;
            list.retain(|t| {
                at += 1;
                at > start || !(self.old_lists.contains(&t.name) || fresh.contains(&t.name))
            });
        }
        for (id, steps) in &self.mappings {
            let (_, dto) = new.mapping_file(id, files);
            let mappers: Vec<MapperDto> = steps
                .iter()
                .map(|step| MapperDto {
                    name: step.name.clone(),
                    mapper_type: if step.rhai { MapperType::Rhai } else { MapperType::Dsl },
                    filter: step.filter.clone(),
                    script: step.script.clone(),
                    ..MapperDto::default()
                })
                .collect();
            let list = &mut dto.mappings.mapping;
            match (list.iter_mut().find(|m| m.id == *id), mappers.is_empty()) {
                (Some(found), false) => found.mapper = Some(mappers),
                (Some(_), true) => list.retain(|m| m.id != *id),
                (None, false) => list.push(MappingDto { id: id.clone(), mapper: Some(mappers), ..MappingDto::default() }),
                (None, true) => {}
            }
        }
        new
    }

    /// The same change on the text of the files.
    fn write(&self, texts: &mut Texts, config: &Config, files: &MapperFiles) -> Result<(), String> {
        if let Some(old) = self.old.as_ref().filter(|old| **old != self.name) {
            let (from, to) = (format!("!{old}!"), format!("!{}!", self.name));
            let all = std::iter::once(&mut texts.sources).chain(texts.templates.iter_mut().chain(&mut texts.mappings).map(|(_, t)| t));
            for text in all {
                if text.contains(&from) {
                    *text = text.replace(&from, &to);
                }
            }
        }
        for target in &self.targets {
            let current = config.target(&target.name)?;
            let mut keys: Vec<(&str, Option<Vec<String>>)> = vec![];
            if target.filter != current.filter {
                keys.push(("filter", Some(filter_lines(target, filter_text(target)))));
            }
            if target.mapping != current.mapping {
                keys.push(("mapping", target.mapping.as_ref().map(|ids| list_lines("mapping", ids))));
            }
            if target.sort != current.sort {
                keys.push(("sort", target.sort.as_ref().map(sort_lines)));
            }
            if target.favourites != current.favourites {
                keys.push(("favourites", target.favourites.as_ref().map(|f| favourite_lines(f))));
            }
            texts.sources = yaml::set_target_keys(&texts.sources, &target.name, &keys)?;
        }
        let text = match &self.place {
            Place::Sources => &mut texts.sources,
            Place::File(path) => {
                if !texts.templates.iter().any(|(p, _)| p == path) {
                    texts.templates.push((path.clone(), String::new()));
                }
                &mut texts.templates.iter_mut().find(|(p, _)| p == path).ok_or("template file")?.1
            }
        };
        match (&self.old, &self.text) {
            (Some(old), Some(value)) => *text = yaml::set_template(text, old, &self.name, Some(value))?,
            (Some(old), None) if *old != self.name => *text = yaml::set_template(text, old, &self.name, None)?,
            (Some(_), None) => {}
            (None, value) => *text = yaml::add_template(text, &self.name, value.as_deref().unwrap_or_default())?,
        }
        if let Some(lists) = &self.lists {
            let items: Vec<Vec<String>> = lists
                .iter()
                .map(|(name, values)| {
                    let mut lines = vec![format!("- name: {name}"), "  value:".to_string()];
                    lines.extend(values.iter().map(|v| format!("    - {}", yaml::quote(v))));
                    lines
                })
                .collect();
            let gone = |n: &str| self.old_lists.iter().any(|l| l == n) || lists.iter().any(|(l, _)| l == n);
            *text = yaml::replace_list_items(text, &["templates"], "name", gone, &items)?;
        }
        for (id, steps) in &self.mappings {
            let file = config.clone().mapping_file(id, files).0.clone();
            if !texts.mappings.iter().any(|(p, _)| *p == file) {
                texts.mappings.push((file.clone(), String::new()));
            }
            let text = &mut texts.mappings.iter_mut().find(|(p, _)| *p == file).ok_or("mapping file")?.1;
            let mut lines = vec![];
            for WizardMapperDto { filter, script, name, rhai } in steps {
                lines.push(format!("    - filter: {}", yaml::quote(filter)));
                lines.extend(name.iter().map(|name| format!("      name: {}", yaml::quote(name))));
                if *rhai {
                    lines.push("      type: rhai".to_string());
                }
                if script.trim_end().contains('\n') {
                    lines.push("      script: |".to_string());
                    lines.extend(script.trim_end().lines().map(|l| if l.is_empty() { String::new() } else { format!("        {l}") }));
                } else {
                    lines.push(format!("      script: {}", yaml::quote(script)));
                }
            }
            *text = if steps.is_empty() {
                yaml::replace_list_items(text, &["mappings", "mapping"], "id", |v| v == id, &[])?
            } else if config.mapping(id).is_some() {
                yaml::set_mapping_steps(text, id, &lines)?
            } else {
                let mut item = vec![format!("- id: {id}"), "  mapper:".to_string()];
                item.extend(lines);
                yaml::replace_list_items(text, &["mappings", "mapping"], "id", |_| false, &[item])?
            };
        }
        Ok(())
    }
}

impl Config {
    /// The file that holds the mapping `id`, or the one a new mapping goes to.
    fn mapping_file(&mut self, id: &str, files: &MapperFiles) -> &mut (PathBuf, MappingsDto) {
        let holds_it = |(_, dto): &(PathBuf, MappingsDto)| dto.mappings.mapping.iter().any(|m| m.id == id);
        let path = if files.mappings.is_dir() { files.mappings.join(format!("{id}.yml")) } else { files.mappings.clone() };
        let at = self
            .mappings
            .iter()
            .position(holds_it)
            .or_else(|| self.mappings.iter().position(|(p, _)| *p == path))
            .unwrap_or_else(|| {
                self.mappings.push((path, no_mappings()));
                self.mappings.len() - 1
            });
        &mut self.mappings[at]
    }
}

fn list_lines(key: &str, values: &[String]) -> Vec<String> {
    let mut lines = vec![format!("{key}:")];
    lines.extend(values.iter().map(|v| format!("  - {}", if v.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') { v.clone() } else { yaml::quote(v) })));
    lines
}

/// `filter:` of a target; its `persist` filter stays.
fn filter_lines(target: &ConfigTargetDto, text: &str) -> Vec<String> {
    match &target.filter.persist {
        Some(persist) => vec![
            "filter:".to_string(),
            format!("  processing: {}", yaml::quote(text)),
            format!("  persist: {}", yaml::quote(persist)),
        ],
        None => vec![format!("filter: {}", yaml::quote(text))],
    }
}

fn sort_lines(sort: &ConfigSortDto) -> Vec<String> {
    let mut lines = vec!["sort:".to_string()];
    if sort.match_as_ascii {
        lines.push("  match_as_ascii: true".to_string());
    }
    if let Some(strategy) = &sort.strategy {
        lines.push(format!("  strategy: {}", yaml::quote(&strategy.to_string())));
    }
    if sort.rules.is_empty() {
        return lines;
    }
    lines.push("  rules:".to_string());
    for rule in &sort.rules {
        lines.push(format!("    - target: {}", rule.target));
        lines.push(format!("      field: {}", rule.field.to_string().to_lowercase()));
        lines.push(format!("      order: {}", rule.order));
        if rule.natural {
            lines.push("      natural: true".to_string());
        }
        lines.push(format!("      filter: {}", yaml::quote(&rule.filter)));
        if let Some(sequence) = &rule.sequence {
            if sequence.is_empty() {
                lines.push("      sequence: []".to_string());
            } else {
                lines.push("      sequence:".to_string());
                lines.extend(sequence.iter().map(|s| format!("        - {}", yaml::quote(s))));
            }
        }
    }
    lines
}

fn favourite_lines(favourites: &[ConfigFavouritesDto]) -> Vec<String> {
    let mut lines = vec!["favourites:".to_string()];
    for favourite in favourites {
        lines.push(format!("  - cluster: {}", kind_name(favourite.cluster)));
        lines.push(format!("    group: {}", yaml::quote(&favourite.group)));
        lines.push(format!("    filter: {}", yaml::quote(&favourite.filter)));
        if favourite.match_as_ascii {
            lines.push("    match_as_ascii: true".to_string());
        }
    }
    lines
}

fn kind_name(cluster: XtreamCluster) -> &'static str {
    match cluster {
        XtreamCluster::Live => "live",
        XtreamCluster::Video => "video",
        XtreamCluster::Series => "series",
    }
}

/// The configuration after this change, without touching a file.
pub fn changed(files: &MapperFiles, config: &Config, draft: &WizardDraftDto) -> Result<(Config, String), String> {
    let plan = plan(files, config, draft, true)?;
    Ok((plan.apply(config, files), plan.name))
}

pub struct Saved {
    pub name: String,
    pub changes: Changes,
    pub diff: Vec<WizardFileDiffDto>,
    pub before: Config,
    pub after: Config,
}

/// Everything has to load: a mapping that does not is skipped by Tuliprox with only a line in the log.
fn check(config: &Config) -> Result<(), String> {
    let prepared = config.prepared()?;
    for target in config.targets() {
        let mut target = target.clone();
        // the output is not of interest here, but it can't be missing
        target.output = vec![TargetOutputDto::M3u(M3uTargetOutputDto::default())];
        target.prepare(1, Some(&prepared), None).map_err(|err| format!("Target {} would no longer be valid: {err}", target.name))?;
    }
    for (_, dto) in &config.mappings {
        dto.clone().prepare(Some(&prepared)).map_err(|err| format!("Mapping: {err}"))?;
    }
    Ok(())
}

fn changes(files: &MapperFiles, old: &Texts, new: Texts) -> Changes {
    let mut changes: Changes = vec![];
    if new.sources != old.sources {
        changes.push((files.sources.clone(), new.sources));
    }
    for (path, text) in new.templates.into_iter().chain(new.mappings) {
        if old.templates.iter().chain(&old.mappings).find(|(p, _)| *p == path).map(|(_, t)| t) != Some(&text) {
            changes.push((path, text));
        }
    }
    changes
}

/// Order of templates and an empty list or none do not matter.
fn comparable(config: &Config) -> (SourcesConfigDto, Vec<(PathBuf, Vec<PatternTemplate>)>, Vec<(PathBuf, Vec<MappingDto>, Vec<PatternTemplate>)>) {
    let sorted = |mut list: Vec<PatternTemplate>| {
        list.sort_by(|a, b| a.name.cmp(&b.name));
        list
    };
    let mut sources = config.sources.clone();
    sources.templates = Some(sorted(sources.templates.unwrap_or_default()));
    let trimmed = |m: &MappingDto| {
        let mut m = m.clone();
        m.mapper.iter_mut().flatten().for_each(|s| s.script = s.script.trim_end().to_string());
        m
    };
    (
        sources,
        config.templates.iter().map(|(p, l)| (p.clone(), sorted(l.clone()))).collect(),
        config
            .mappings
            .iter()
            .map(|(p, d)| {
                let mut list: Vec<MappingDto> = d.mappings.mapping.iter().map(trimmed).collect();
                list.sort_by(|a, b| a.id.cmp(&b.id));
                (p.clone(), list, d.mappings.templates.clone().unwrap_or_default())
            })
            .collect(),
    )
}

pub fn plan_save(files: &MapperFiles, draft: &WizardDraftDto) -> Result<Saved, String> {
    let old = Texts::load(files)?;
    let config = old.parse()?;
    let prepared = config.prepared()?;
    // the text has to come back as the same tabs, or at least be a valid filter
    get_filter(&draft.text, Some(&prepared)).map_err(|err| err.to_string())?;
    let plan = plan(files, &config, draft, false)?;
    let expected = plan.apply(&config, files);
    let mut new = Texts { sources: old.sources.clone(), templates: old.templates.clone(), mappings: old.mappings.clone() };
    plan.write(&mut new, &config, files)?;
    new.keep_lists_valid();
    let after = new.parse().map_err(|err| format!("Nothing is saved: {err}"))?;
    if comparable(&after) != comparable(&expected) {
        return Err("Nothing is saved: the change would touch other settings in the files.".to_string());
    }
    check(&after)?;
    let changes = changes(files, &old, new);
    let diff = changes
        .iter()
        .map(|(path, text)| {
            let before = std::iter::once((&files.sources, &old.sources))
                .chain(old.templates.iter().chain(&old.mappings).map(|(p, t)| (p, t)))
                .find(|(p, _)| *p == path)
                .map(|(_, t)| t.as_str())
                .unwrap_or_default();
            WizardFileDiffDto {
                file: path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default(),
                lines: changed_lines(before, text),
            }
        })
        .collect();
    Ok(Saved { name: plan.name, changes, diff, before: config, after })
}

/// Lines that go (`-`) and come (`+`); unchanged lines are left out, they can hold passwords.
fn changed_lines(before: &str, after: &str) -> Vec<String> {
    let (a, b): (Vec<&str>, Vec<&str>) = (before.lines().collect(), after.lines().collect());
    let start = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let end = a[start..].iter().rev().zip(b[start..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[start..a.len() - end], &b[start..b.len() - end]);
    let mut out = vec![];
    if a.len() * b.len() > 4_000_000 {
        out.extend(a.iter().map(|l| format!("- {l}")));
        out.extend(b.iter().map(|l| format!("+ {l}")));
        return out;
    }
    let width = b.len() + 1;
    let mut table = vec![0_u32; (a.len() + 1) * width];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            table[i * width + j] =
                if a[i] == b[j] { table[(i + 1) * width + j + 1] + 1 } else { table[(i + 1) * width + j].max(table[i * width + j + 1]) };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            (i, j) = (i + 1, j + 1);
        } else if i < a.len() && (j >= b.len() || table[(i + 1) * width + j] >= table[i * width + j + 1]) {
            out.push(format!("- {}", a[i]));
            i += 1;
        } else {
            out.push(format!("+ {}", b[j]));
            j += 1;
        }
    }
    out
}

/// The target ready to run with only the filter `name`, without the mappings in `skip`.
/// Without a target the filter still shows its own groups and order.
pub fn runnable_target(
    config: &Config,
    name: &str,
    target: Option<&str>,
    layout: &WizardLayout,
    skip: &[&str],
) -> Result<ConfigTarget, String> {
    let templates = config.prepared()?;
    let mut dto = match target {
        Some(target) => config.target(target)?.clone(),
        None => {
            let rules = sort_rules(name, layout);
            let favourites = favourites_of(layout);
            ConfigTargetDto {
                name: NO_NAME.to_string(),
                output: vec![TargetOutputDto::M3u(M3uTargetOutputDto::default())],
                mapping: config.mapping(name).map(|m| vec![m.id.clone()]),
                sort: (!rules.is_empty()).then_some(ConfigSortDto { match_as_ascii: false, rules, strategy: None }),
                favourites: (!favourites.is_empty()).then_some(favourites),
                ..ConfigTargetDto::default()
            }
        }
    };
    dto.filter.processing = Some(format!("!{name}!"));
    dto.prepare(1, Some(&templates), None).map_err(|err| err.to_string())?;
    let target = ConfigTarget::from(&dto);
    let mut mappings = vec![];
    for id in dto.mapping.iter().flatten().filter(|id| !skip.contains(&id.as_str())) {
        // a target may name a mapping that does not exist; Tuliprox skips it
        let Some((_, file)) = config.mappings.iter().find(|(_, d)| d.mappings.mapping.iter().any(|m| m.id == *id)) else { continue };
        let mut only = file.clone();
        only.mappings.mapping.retain(|m| m.id == *id);
        only.prepare(Some(&templates)).map_err(|err| format!("Mapping {id}: {err}"))?;
        let compiled = CompiledMappings::try_from(&only).map_err(|err| format!("Mapping {id}: {err}"))?;
        mappings.extend(compiled.get_mapping(id));
    }
    if !mappings.is_empty() {
        target.mapping.store(Some(Arc::new(CompiledTargetMappings::new(mappings))));
    }
    Ok(target)
}

/// The target with a filter that lets nothing through, to see which names the filter gets.
pub fn unfiltered_target(files: &MapperFiles, config: &Config, target: Option<&str>) -> Result<ConfigTarget, String> {
    let draft = WizardDraftDto { text: FREE_FILTER.to_string(), target: target.map(str::to_string), ..WizardDraftDto::default() };
    let layout = read_layout(config, NO_NAME, target)?.layout;
    let (new, name) = changed(files, config, &WizardDraftDto { layout: layout.clone(), ..draft })?;
    runnable_target(&new, &name, target, &layout, &[])
}

/// The target with the filter as it was before this change; `None` for a new filter.
pub fn previous_target(config: &Config, draft: &WizardDraftDto) -> Result<Option<ConfigTarget>, String> {
    let layout = WizardLayout::default();
    let target = draft.target.as_deref();
    if let Some(old) = &draft.old {
        if target.is_some_and(|t| !draft.only_target && !config.users(old).iter().any(|user| user == t)) {
            // the target gets the filter with this change
            return Ok(None);
        }
        return runnable_target(config, old, target, &layout, &[]).map(Some);
    }
    let Some(target) = target.filter(|_| draft.inline) else { return Ok(None) };
    let mut config = config.clone();
    let filter = filter_text(config.target(target)?).to_string();
    let name = free_name(&config, NO_NAME);
    config.sources.templates.get_or_insert_with(Vec::new).push(template(&name, TemplateValue::Single(filter)));
    runnable_target(&config, &name, Some(target), &layout, &[]).map(Some)
}

/// Mapping ids of a target which the wizard did not make.
pub fn scripts_of(config: &Config, name: &str, target: Option<&str>) -> Result<Vec<String>, String> {
    Ok(read_layout(config, name, target)?.scripts)
}

/// Deletes a filter with its order and its own groups. Targets which used it lose it too.
pub fn plan_delete(files: &MapperFiles, name: &str) -> Result<Changes, String> {
    let old = Texts::load(files)?;
    let config = old.parse()?;
    let single_file = !files.templates.is_dir();
    let inline = config.sources.templates.iter().flatten().any(|t| t.name == name);
    let place = if inline {
        Place::Sources
    } else {
        let found = config.templates.iter().find(|(_, l)| l.iter().any(|t| t.name == name));
        Place::File(found.ok_or_else(|| format!("The filter {name} does not exist any more."))?.0.clone())
    };
    if !place.editable(single_file) {
        return Err(format!("The filter {name} is stored in a template directory and can only be deleted there."));
    }
    let mut texts = Texts { sources: old.sources.clone(), templates: old.templates.clone(), mappings: old.mappings.clone() };
    let mark = format!("!{name}!");
    if let Some(target) = config.targets().find(|t| t.filter.persist.as_ref().is_some_and(|f| f.contains(&mark))) {
        return Err(format!("The target {} uses {name} in its persist filter. Take it out there first.", target.name));
    }
    let lists: Vec<String> = own_lists(name).into_iter().filter(|l| config.list(l).is_some()).collect();
    let marks: Vec<String> = lists.iter().map(|l| format!("!{l}!")).collect();
    let own_mapping = read_layout(&config, name, None)?.own_mapping;
    for target in config.targets() {
        let mut keys: Vec<(&str, Option<Vec<String>>)> = vec![];
        if filter_text(target).contains(&mark) {
            let left = yaml::strip_placeholder(filter_text(target), name);
            let left = if left.trim().is_empty() { FREE_FILTER } else { left.trim() };
            keys.push(("filter", Some(filter_lines(target, left))));
        }
        if let Some(ids) = target.mapping.as_ref().filter(|ids| own_mapping && ids.iter().any(|id| id == name)) {
            let ids: Vec<String> = ids.iter().filter(|id| *id != name).cloned().collect();
            keys.push(("mapping", (!ids.is_empty()).then(|| list_lines("mapping", &ids))));
        }
        if let Some(sort) = &target.sort {
            let mut left = sort.clone();
            left.rules.retain(|r| !r.sequence.iter().flatten().any(|s| marks.contains(s)));
            if left != *sort {
                keys.push(("sort", (!left.rules.is_empty() || left.strategy.is_some()).then(|| sort_lines(&left))));
            }
        }
        texts.sources = yaml::set_target_keys(&texts.sources, &target.name, &keys)?;
    }
    let gone = |n: &str| n == name || lists.iter().any(|l| l == n);
    let others = |text: &str| -> String {
        let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let lines: Vec<String> =
            text.lines().map(|l| if l.contains(&mark) { yaml::strip_placeholder(l, name) } else { l.to_string() }).collect();
        lines.join(eol) + if text.ends_with('\n') { eol } else { "" }
    };
    if texts.sources.contains(&mark) {
        texts.sources = others(&texts.sources);
    }
    for (path, text) in &mut texts.templates {
        if text.contains(&mark) {
            if !Place::File(path.clone()).editable(single_file) {
                return Err("A template in the template directory uses this filter.".to_string());
            }
            *text = others(text);
        }
    }
    let text = match &place {
        Place::Sources => &mut texts.sources,
        Place::File(path) => &mut texts.templates.iter_mut().find(|(p, _)| p == path).ok_or("template file")?.1,
    };
    *text = yaml::replace_list_items(text, &["templates"], "name", gone, &[])?;
    if own_mapping {
        for (_, text) in &mut texts.mappings {
            *text = yaml::replace_list_items(text, &["mappings", "mapping"], "id", |v| v == name, &[])?;
        }
    }
    texts.keep_lists_valid();
    let after = texts.parse().map_err(|err| format!("Nothing is deleted: {err}"))?;
    if after.all_templates().any(|t| matches!(&t.value, TemplateValue::Single(v) if v.trim().is_empty())) {
        return Err("Another template only holds this filter and would be left empty. Delete that one first.".to_string());
    }
    check(&after)?;
    // nothing but the filter and what belongs to it may be different
    let strip = |config: &Config| {
        let mut config = config.clone();
        for t in config.targets_mut() {
            (t.filter.processing, t.mapping, t.sort) = (None, None, None);
        }
        let (sources, _, mappings) = comparable(&config);
        (SourcesConfigDto { templates: None, ..sources }, mappings.into_iter().map(|(p, mut l, t)| {
            l.retain(|m| m.id != name);
            (p, l, t)
        }).collect::<Vec<_>>())
    };
    if strip(&after) != strip(&config) {
        return Err("Nothing is deleted: the change would touch other settings in the files.".to_string());
    }
    Ok(changes(files, &old, texts))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mapper::service::apply;
    use shared::model::WizardKindOrder;

    const SOURCE: &str = r#"# keep this comment
templates:
  - name: news   # stays
    value: 'Type = live AND Group ~ "^XX\| NEWS$"'
  - name: sports
    value: 'Group = "XX| SPORTS"'
  - {name: hd, value: 'Name CONTAINS "HD"'}
  - name: base
    value: '!news! OR Group ~ "^YY"'
inputs:
  - name: demo_live
    type: xtream
    url: http://example.invalid
    username: u
    password: p
sources:
  - inputs: [demo_live]
    targets:
      # the living room
      - name: living_room
        output:
          - type: m3u
        filter: "!news!"   # by hand
        sort:
          rules:
            - {target: channel, field: title, order: desc, filter: 'Type = vod'}
      - name: kids_tv
        output:
          - type: m3u
        filter: '!news!'
        mapping: [logic]
      - name: inline
        output: [{type: m3u}]
        filter: 'Type = live AND Group ~ "^ZZ"'
      - name: staged
        output: [{type: m3u}]
        filter: {processing: '!sports!', persist: '!hd! OR !sports!'}
        mapping: [named]
        sort: {strategy: 'plugin:demo-sort', rules: [{target: channel, field: name, order: asc, natural: true, filter: 'Type = live'}]}
"#;
    const MAPPING: &str = "mappings:\n  mapping:\n    - id: logic   # by hand\n      mapper:\n        - filter: 'Type = live'\n          script: |\n            @Group = \"Logic\"\n    - id: named\n      stage: after_epg\n      mapper:\n        - name: first step\n          filter: 'Type = live'\n          script: '@Group = \"A\"'\n        - type: rhai\n          filter: 'Type = live'\n          script: 'let a = 1;'\n";

    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }

    fn setup(name: &str) -> (Dir, MapperFiles) {
        let dir = std::env::temp_dir().join(format!("tuliprox-wizard-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        std::fs::write(dir.join("source.yml"), SOURCE).expect("source");
        std::fs::write(dir.join("mapping.yml"), MAPPING).expect("mapping");
        let files = MapperFiles {
            sources: dir.join("source.yml"),
            templates: dir.join("template.yml"),
            mappings: dir.join("mapping.yml"),
            backup_dir: dir.join("backup"),
        };
        (Dir(dir), files)
    }

    fn read(path: &PathBuf) -> String { std::fs::read_to_string(path).unwrap_or_default() }

    fn save(files: &MapperFiles, draft: &WizardDraftDto) -> String {
        let saved = plan_save(files, draft).expect("plan");
        apply(files, &saved.changes).expect("apply");
        saved.name
    }

    fn item(id: u32, to: &str) -> WizardItemMove {
        WizardItemMove { kind: WizardKind::Live, input: None, id, to: to.to_string() }
    }

    fn layout() -> WizardLayout {
        WizardLayout {
            groups: vec![WizardGroupMove { kind: WizardKind::Live, from: "XX| NEWS".into(), to: "The \"news\"!".into() }],
            items: vec![item(12, "My sports"), item(15, "My sports")],
            also: vec![item(12, "Best")],
            live: WizardKindOrder { groups: vec!["My sports".into(), "Best".into()], items: vec![15, 12] },
            auto: vec![
                WizardAutoOrder { kind: WizardKind::Live, group: Some("Best".into()), direction: WizardDirection::Desc, natural: true, first: vec!["UHD".into(), "HD+".into()] },
                WizardAutoOrder { kind: WizardKind::Vod, ..Default::default() },
            ],
            ..Default::default()
        }
    }

    fn draft(old: Option<&str>, name: &str, target: Option<&str>) -> WizardDraftDto {
        WizardDraftDto {
            old: old.map(str::to_string),
            name: name.to_string(),
            text: r#"(Type = live AND Group ~ "^XX\| NEWS$")"#.to_string(),
            target: target.map(str::to_string),
            ..Default::default()
        }
    }

    #[test]
    fn saving_without_a_change_leaves_the_files_alone() {
        let (_dir, files) = setup("same");
        let config = Config::load(&files).expect("config");
        for (name, target) in [("news", Some("living_room")), ("news", Some("kids_tv")), ("news", None), ("base", None)] {
            let text = config.sources.templates.iter().flatten().find(|t| t.name == name).map(|t| t.value.to_string()).unwrap();
            let (layout, _) = open(&config, Some(name), target).expect("open");
            let draft = WizardDraftDto { text, layout, ..draft(Some(name), name, target) };
            assert_eq!(plan_save(&files, &draft).expect("plan").changes, vec![], "{name} {target:?}");
        }
    }

    #[test]
    fn a_new_filter_with_groups_and_order_reads_back() {
        let (_dir, files) = setup("new");
        let mut wanted = draft(None, "my_tv", Some("living_room"));
        let config = Config::load(&files).expect("config");
        let (found, _) = open(&config, None, Some("living_room")).expect("open");
        assert_eq!(found.rules.len(), 1, "the sort rule of the target is shown");
        wanted.layout = WizardLayout { rules: found.rules, ..layout() };
        save(&files, &wanted);
        let config = Config::load(&files).expect("config");
        let (after, scripts) = open(&config, Some("my_tv"), Some("living_room")).expect("open");
        assert_eq!((after, scripts), (wanted.layout.clone(), vec![]));
        assert_eq!(filter_text(config.target("living_room").unwrap()), "(!news!) OR (!my_tv!)");
        let text = read(&files.sources);
        for kept in ["# keep this comment", "# stays", "# the living room", "- name: kids_tv\n        output:\n          - type: m3u\n        filter: '!news!'"] {
            assert!(text.contains(kept), "{kept}\n{text}");
        }
        assert!(read(&files.mappings).starts_with(MAPPING), "{}", read(&files.mappings));
        // saving the same again changes nothing
        let again = WizardDraftDto { old: Some("my_tv".into()), ..wanted };
        assert_eq!(plan_save(&files, &again).expect("plan").changes, vec![]);
        // and Tuliprox can run it
        runnable_target(&config, "my_tv", Some("living_room"), &again.layout, &[]).expect("runs");
    }

    #[test]
    fn only_the_inputs_of_the_filter_are_read() {
        let (_dir, files) = setup("needed");
        let mut config = Config::load(&files).expect("config");
        let more: Vec<_> = ["demo_movies", "demo_all"]
            .iter()
            .map(|name| shared::model::ConfigInputDto { name: (*name).into(), ..config.sources.inputs[0].clone() })
            .collect();
        config.sources.inputs.extend(more);
        let templates = config.sources.templates.get_or_insert_with(Vec::new);
        templates.push(template("one", TemplateValue::Single(r#"Input ~ "^demo_live$" AND Type = live"#.into())));
        let needed = |texts: &[&str]| config.needed_inputs(None, texts).expect("inputs");
        let all = ["demo_live", "demo_movies", "demo_all"];
        assert_eq!(needed(&[r#"Input ~ "^demo_live$" AND Group ~ "XX""#]), ["demo_live"]);
        assert_eq!(needed(&["!one!"]), ["demo_live"]);
        assert_eq!(needed(&["!one!", r#"Input ~ "^demo_all$""#]), ["demo_live", "demo_all"]);
        assert_eq!(needed(&[r#"(!one!) OR (Input ~ "^demo_movies$")"#]), ["demo_live", "demo_movies"]);
        assert_eq!(needed(&[r#"NOT Input ~ "^demo_all$""#]), ["demo_live", "demo_movies"]);
        assert_eq!(needed(&[r#"(Input ~ "^demo_live$") OR (Type = vod)"#]), all);
        assert_eq!(needed(&["Type = live"]), all);
        assert_eq!(needed(&[""]), all);
        assert_eq!(needed(&["Group ~ \"("]), all);
    }

    #[test]
    fn what_came_with_3_4_stays() {
        let (_dir, files) = setup("staged");
        let config = Config::load(&files).expect("config");
        let (found, scripts) = open(&config, Some("sports"), Some("staged")).expect("open");
        assert_eq!(found.auto.iter().map(|a| a.natural).collect::<Vec<_>>(), [true]);
        let steps = &scripts[0].mappers;
        assert_eq!((steps[0].name.as_deref(), steps[0].rhai, steps[1].rhai), (Some("first step"), false, true));
        assert!(config.needs_guide(config.target("staged").unwrap()) && !scripts[0].only_groups);

        let text = r#"(Type = live AND Group ~ "^XX\| SPORTS$")"#.to_string();
        let mut change = WizardDraftDto { text, layout: layout(), ..draft(Some("sports"), "games", Some("staged")) };
        let mut mappers = steps.clone();
        mappers[0].script = "@Group = \"B\"".into();
        change.scripts = vec![WizardScriptDto { mappers, ..scripts[0].clone() }];
        save(&files, &change);
        let config = Config::load(&files).expect("config");
        let target = config.target("staged").unwrap();
        assert_eq!(filter_text(target), "!games!");
        assert_eq!(target.filter.persist.as_deref(), Some("!hd! OR !games!"));
        assert_eq!(target.sort.as_ref().and_then(|s| s.strategy.as_ref()).map(ToString::to_string).as_deref(), Some("plugin:demo-sort"));
        let named = config.mapping("named").unwrap();
        assert!(!named.stage.is_processing());
        let steps = named.mapper.as_ref().unwrap();
        assert_eq!((steps[0].name.as_deref(), steps[0].script.as_str()), (Some("first step"), "@Group = \"B\""));
        assert!(!steps[1].mapper_type.is_dsl());
        let (after, _) = open(&config, Some("games"), Some("staged")).expect("open");
        assert_eq!(after, change.layout);
        assert!(plan_delete(&files, "games").is_err_and(|err| err.contains("persist")));
    }

    #[test]
    fn everything_goes_away_again() {
        let (_dir, files) = setup("away");
        let before = Config::load(&files).expect("config");
        let mut draft = draft(None, "my_tv", Some("living_room"));
        draft.layout = WizardLayout { rules: open(&before, None, Some("living_room")).unwrap().0.rules, ..layout() };
        save(&files, &draft);
        let changes = plan_delete(&files, "my_tv").expect("delete");
        apply(&files, &changes).expect("apply");
        let text = read(&files.sources);
        assert!(!text.contains("my_tv") && !read(&files.mappings).contains("my_tv"), "{text}");
        assert!(text.contains("- name: living_room"), "{text}");
    }

    #[test]
    fn a_shared_filter_gives_both_targets_the_groups_and_keeps_their_own_things() {
        let (_dir, files) = setup("shared");
        let config = Config::load(&files).expect("config");
        let mut draft = draft(Some("news"), "news", Some("kids_tv"));
        draft.text = r#"Type = live AND Group ~ "^XX\| NEWS$""#.into();
        draft.layout.groups = layout().groups;
        draft.layout.live.items = vec![3];
        assert_eq!(open(&config, Some("news"), Some("kids_tv")).unwrap().1.len(), 1);
        save(&files, &draft);
        let config = Config::load(&files).expect("config");
        let kids = config.target("kids_tv").unwrap();
        assert_eq!(kids.mapping, Some(vec!["logic".to_string(), "news".to_string()]), "own groups come after the script");
        let living = config.target("living_room").unwrap();
        assert_eq!(living.mapping, Some(vec!["news".to_string()]));
        let rules = &living.sort.as_ref().unwrap().rules;
        assert_eq!((rules.len(), rules[1].field), (2, ItemField::Title), "the own rule stays, after the list");
        assert!(read(&files.sources).contains("filter: \"!news!\"   # by hand"));
        assert!(read(&files.sources).contains("- name: news   # stays"), "the text did not change");
    }

    #[test]
    fn only_this_target_makes_a_copy() {
        let (_dir, files) = setup("copy");
        let mut draft = draft(Some("news"), "news", Some("kids_tv"));
        draft.only_target = true;
        draft.text = r#"(Type = live AND Group ~ "^XX\| SPORTS$")"#.into();
        draft.layout.live.groups = vec!["XX| SPORTS".into()];
        let name = save(&files, &draft);
        assert_eq!(name, "news_kids_tv");
        let config = Config::load(&files).expect("config");
        assert_eq!(filter_text(config.target("kids_tv").unwrap()), "!news_kids_tv!");
        assert_eq!(filter_text(config.target("living_room").unwrap()), "!news!");
        assert!(config.target("living_room").unwrap().sort.as_ref().is_some_and(|s| s.rules.len() == 1));
    }

    #[test]
    fn an_inline_filter_becomes_a_template() {
        let (_dir, files) = setup("inline");
        let mut draft = draft(None, "inline", Some("inline"));
        draft.inline = true;
        save(&files, &draft);
        let config = Config::load(&files).expect("config");
        assert_eq!(filter_text(config.target("inline").unwrap()), "!inline!");
    }

    #[test]
    fn a_target_that_comes_later_gets_the_groups_and_order() {
        let (_dir, files) = setup("later");
        save(&files, &WizardDraftDto { layout: layout(), ..draft(None, "my_tv", None) });
        let text = read(&files.sources).replace("filter: \"!news!\"", "filter: \"!my_tv!\"");
        assert!(text.contains("!my_tv!"), "{text}");
        std::fs::write(&files.sources, text).unwrap();
        let config = Config::load(&files).unwrap();
        let target = config.users("my_tv").remove(0);
        assert!(is_unlinked(&config, "my_tv", &target));
        let (layout, _) = open(&config, Some("my_tv"), Some(&target)).unwrap();
        save(&files, &WizardDraftDto { layout, ..draft(Some("my_tv"), "my_tv", Some(&target)) });
        let config = Config::load(&files).unwrap();
        assert!(!is_unlinked(&config, "my_tv", &target));
        assert!(config.target(&target).unwrap().mapping.iter().flatten().any(|id| id == "my_tv"));
    }

    #[test]
    fn a_saved_filter_is_added_to_a_target() {
        let (_dir, files) = setup("joins");
        save(&files, &WizardDraftDto { layout: layout(), ..draft(None, "my_tv", None) });
        let config = Config::load(&files).unwrap();
        assert!(config.users("my_tv").is_empty());
        let joined = WizardDraftDto { layout: layout(), ..draft(Some("my_tv"), "my_tv", Some("kids_tv")) };
        assert!(previous_target(&config, &joined).unwrap().is_none());
        save(&files, &joined);
        let config = Config::load(&files).unwrap();
        let target = config.target("kids_tv").unwrap();
        assert_eq!(filter_text(target), "(!news!) OR (!my_tv!)");
        assert_eq!(target.mapping, Some(vec!["logic".to_string(), "my_tv".to_string()]), "its own script stays");
        assert!(!is_unlinked(&config, "my_tv", "kids_tv"));
        assert_eq!(config.users("news"), ["living_room", "kids_tv"], "the other targets stay as they were");
    }

    #[test]
    fn another_name_is_followed_everywhere() {
        let (_dir, files) = setup("rename");
        let mut first = draft(Some("news"), "news", Some("living_room"));
        first.layout = WizardLayout { rules: open(&Config::load(&files).unwrap(), Some("news"), Some("living_room")).unwrap().0.rules, ..layout() };
        save(&files, &first);
        save(&files, &WizardDraftDto { name: "world_news".into(), ..first.clone() });
        let config = Config::load(&files).expect("config");
        let text = read(&files.sources);
        assert!(!text.contains("!news!") && !text.contains("name: news") && text.contains("!world_news! OR Group"), "{text}");
        assert_eq!(open(&config, Some("world_news"), Some("living_room")).unwrap().0, first.layout);
        assert!(config.mapping("news").is_none() && config.mapping("world_news").is_some());
    }

    #[test]
    fn a_template_file_is_used_and_can_be_changed() {
        let (_dir, files) = setup("file");
        std::fs::write(&files.templates, "# mine\ntemplates:\n  - name: films\n    value: 'Type = vod'\n").unwrap();
        save(&files, &draft(None, "fresh", None));
        assert!(read(&files.templates).contains("name: fresh") && read(&files.templates).contains("# mine"));
        let mut films = draft(Some("films"), "films", None);
        films.text = "(Type = series)".into();
        save(&files, &films);
        assert!(read(&files.templates).contains("- name: films\n    value: '(Type = series)'"), "{}", read(&files.templates));
        assert_eq!(read(&files.sources), SOURCE);
    }

    #[test]
    fn a_script_is_changed_as_text() {
        let (_dir, files) = setup("script");
        let config = Config::load(&files).expect("config");
        let (layout, mut scripts) = open(&config, Some("news"), Some("kids_tv")).unwrap();
        assert!(scripts[0].only_groups);
        scripts[0].mappers[0].script = "@Group = \"One\"\n@Name = \"x\"\n".into();
        let text = config.sources.templates.iter().flatten().find(|t| t.name == "news").unwrap().value.to_string();
        let draft = WizardDraftDto { text, layout, scripts, ..draft(Some("news"), "news", Some("kids_tv")) };
        save(&files, &draft);
        let text = read(&files.mappings);
        assert!(text.contains("- id: logic   # by hand") && text.contains("            @Name = \"x\""), "{text}");
        assert_eq!(read(&files.sources), SOURCE);
        assert!(!open(&Config::load(&files).unwrap(), Some("news"), Some("kids_tv")).unwrap().1[0].only_groups);
    }

    #[test]
    fn moves_are_put_in_an_order_that_works() {
        let step = |from: &str, to: &str| WizardGroupMove { kind: WizardKind::Live, from: from.into(), to: to.into() };
        let moves = [step("A", "B"), step("B", "C"), step("D", "B")];
        let order: Vec<&str> = ordered_moves(&moves).unwrap().iter().map(|m| m.from.as_str()).collect();
        assert_eq!(order, ["B", "A", "D"]);
        assert!(ordered_moves(&[step("A", "B"), step("B", "A")]).is_err());
    }

    #[test]
    fn what_can_not_be_saved_is_refused() {
        let (_dir, files) = setup("refuse");
        let error = |d: &WizardDraftDto| plan_save(&files, d).err().unwrap_or_default();
        assert!(error(&draft(None, "news", None)).contains("already"));
        assert!(error(&draft(None, "my tv", None)).contains("letters"));
        assert!(error(&draft(None, "a_groups_live", None)).contains("order of a filter"));
        let mut logic = draft(None, "logic", None);
        logic.layout.items = vec![item(1, "x")];
        assert!(error(&logic).contains("made by hand"));
        assert!(!error(&WizardDraftDto { text: "Group ~".into(), ..draft(None, "x", None) }).is_empty());
        assert!(plan_delete(&files, "nothing").is_err());
    }
}
