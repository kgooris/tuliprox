//! What the wizard shows of the stored items: groups, the chosen items and the list as the outputs get it.

use crate::mapper::wizard::{self, kind_of, Config};
use crate::mapper::service::{MapperFiles, FREE_FILTER};
use crate::model::ConfigTarget;
use crate::processing::processor::preview::{filter_decides, groups_after_mapping, is_kept, preview_target, seen_by_filter, StoredItems};
use shared::model::{
    PlaylistItem, UUIDType, WizardConvertDto, WizardConvertRequestDto, WizardCountDto, WizardDraftDto, WizardGroupDto, WizardGroupMove,
    WizardItemDto, WizardItemMove, WizardKind, WizardPreviewDto, WizardPreviewGroupDto, WizardPreviewRequestDto,
};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};

/// Items sent for one group.
const MAX_ITEMS: usize = 1000;
/// Items sent per side for groups that are not open yet, so that opening one needs no question.
const MAX_AHEAD: usize = 2000;
/// Names in the list of what a save adds and removes.
const MAX_NAMES: usize = 20;

fn count(number: usize) -> u32 { u32::try_from(number).unwrap_or(u32::MAX) }

fn kind(item: &PlaylistItem) -> WizardKind { kind_of(item.header.xtream_cluster) }

/// The id as the filter finds it in the url: `/12`, `/12.ts` or `series_id=12`.
pub fn item_id(item: &PlaylistItem) -> Option<u32> {
    let url: &str = &item.header.url;
    if kind(item) == WizardKind::Series {
        return url.rsplit_once("series_id=").and_then(|(_, id)| id.parse().ok());
    }
    let last = url.rsplit_once('/')?.1;
    let id = match last.split_once('.') {
        Some((id, ext)) if !ext.is_empty() && ext.chars().all(|c| c.is_ascii_alphanumeric()) => id,
        Some(_) => return None,
        None => last,
    };
    // `/012` is not found by `/12`
    id.parse().ok().filter(|n: &u32| n.to_string() == id)
}

fn seen<'a>(target: Option<&ConfigTarget>, items: &'a StoredItems) -> Cow<'a, [PlaylistItem]> {
    target.and_then(|t| seen_by_filter(t, items)).map_or(Cow::Borrowed(items.as_slice()), Cow::Owned)
}

/// Every group per input and type, with the names the filter of the target sees.
pub fn groups(target: Option<&ConfigTarget>, inputs: &[(String, StoredItems)]) -> Vec<WizardGroupDto> {
    let mut result = vec![];
    for (input, items) in inputs {
        let mut at: HashMap<(WizardKind, &str), usize> = HashMap::new();
        let list = seen(target, items);
        let original: HashMap<UUIDType, &str> = match &list {
            Cow::Borrowed(_) => HashMap::new(),
            Cow::Owned(_) => items.iter().map(|i| (i.header.uuid, &*i.header.group)).collect(),
        };
        let first = result.len();
        for item in list.iter() {
            let index = *at.entry((kind(item), &item.header.group)).or_insert_with(|| {
                result.push(WizardGroupDto {
                    input: input.clone(),
                    kind: kind(item),
                    name: item.header.group.to_string(),
                    count: 0,
                    provider: vec![],
                });
                result.len() - 1
            });
            let group: &mut WizardGroupDto = &mut result[index];
            group.count += 1;
            if let Some(name) = original.get(&item.header.uuid) {
                if *name != group.name && !group.provider.iter().any(|p| p == name) {
                    group.provider.push((*name).to_string());
                }
            }
        }
        result[first..].sort_by_key(|g| g.kind);
    }
    result
}

fn matches_search(name: &str, search: &str) -> bool { name.to_lowercase().contains(search) }

struct Collected<'a> {
    name: &'a str,
    items: Vec<WizardItemDto>,
    group: WizardPreviewGroupDto,
}

fn draft_config(files: &MapperFiles, config: &Config, draft: &WizardDraftDto) -> Result<(Config, String), String> {
    if draft.text.trim().is_empty() {
        // nothing chosen yet, the left side is still of use
        let nothing = WizardDraftDto { text: FREE_FILTER.to_string(), ..draft.clone() };
        return wizard::changed(files, config, &nothing);
    }
    wizard::changed(files, config, draft)
}

/// The items the target ends up with, without the extra copies of `favourites`.
fn for_each_chosen(target: &ConfigTarget, items: &[StoredItems], mut each: impl FnMut(&PlaylistItem)) {
    if filter_decides(target) {
        // much faster than running all steps
        for list in items {
            seen(Some(target), list).iter().filter(|item| is_kept(target, item)).for_each(&mut each);
        }
    } else {
        let (groups, copies) = preview_target(target, items);
        groups.iter().flat_map(|g| &g.channels).filter(|item| !copies.contains(&item.header.uuid)).for_each(each);
    }
}

fn count_items(target: &ConfigTarget, items: &[StoredItems], mut is_new: impl FnMut(&PlaylistItem) -> bool) -> (u32, u32, u32) {
    let (mut live, mut vod, mut series) = (0, 0, 0);
    for_each_chosen(target, items, |item| {
        if is_new(item) {
            match kind(item) {
                WizardKind::Live => live += 1,
                WizardKind::Vod => vod += 1,
                WizardKind::Series => series += 1,
            }
        }
    });
    (live, vod, series)
}

/// What every filter lets through in the first target that uses it, or in all inputs.
pub fn counts(config: &Config, names: &[String], inputs: &[(String, StoredItems)]) -> Vec<WizardCountDto> {
    let count = |name: &String| {
        let target = config.users(name).into_iter().next();
        let (layout, _) = wizard::open(config, Some(name), target.as_deref())?;
        let runnable = wizard::runnable_target(config, name, target.as_deref(), &layout, &[])?;
        let wanted = config.inputs(target.as_deref())?;
        let items: Vec<StoredItems> = inputs.iter().filter(|(n, _)| wanted.contains(n)).map(|(_, i)| i.clone()).collect();
        let once = target.is_none() && items.len() > 1;
        let mut known: HashSet<(WizardKind, Option<u32>, String, String)> = HashSet::new();
        let (live, vod, series) = count_items(&runnable, &items, |item| {
            !once || known.insert((kind(item), item_id(item), item.header.name.to_string(), item.header.group.to_string()))
        });
        Ok::<_, String>(WizardCountDto { name: name.clone(), live, vod, series, error: None, layout: !layout.is_empty() })
    };
    names
        .iter()
        .map(|name| count(name).unwrap_or_else(|err| WizardCountDto { name: name.clone(), error: Some(err), ..Default::default() }))
        .collect()
}

pub fn preview(
    files: &MapperFiles,
    config: &Config,
    request: &WizardPreviewRequestDto,
    inputs: &[(String, StoredItems)],
) -> Result<WizardPreviewDto, String> {
    let draft = &request.draft;
    let (new, name) = draft_config(files, config, draft)?;
    let target = wizard::runnable_target(&new, &name, draft.target.as_deref(), &draft.layout, &[])?;
    let items: Vec<StoredItems> = inputs.iter().map(|(_, i)| i.clone()).collect();
    let mut result = WizardPreviewDto::default();
    // without a target several inputs may hold the same items; they are counted once
    let mut known: HashSet<(WizardKind, Option<u32>, String, String)> = HashSet::new();
    let once = draft.target.is_none() && inputs.len() > 1;
    let mut is_new = |item: &PlaylistItem| {
        !once || known.insert((kind(item), item_id(item), item.header.name.to_string(), item.header.group.to_string()))
    };

    if request.counts_only {
        let (live, vod, series) = count_items(&target, &items, &mut is_new);
        return Ok(WizardPreviewDto { live, vod, series, ..result });
    }

    let (list, copies) = preview_target(&target, &items);
    let own_mapping = !draft.layout.groups.is_empty() || !draft.layout.items.is_empty();
    let before: Option<HashMap<UUIDType, PlaylistItem>> = own_mapping
        .then(|| wizard::runnable_target(&new, &name, draft.target.as_deref(), &draft.layout, &[&name]))
        .transpose()?
        .map(|t| groups_after_mapping(&t, &items));
    let has_scripts = draft.target.is_some() && !wizard::scripts_of(&new, &name, draft.target.as_deref())?.is_empty();
    let provider_group: HashMap<UUIDType, &str> = if has_scripts {
        items.iter().flat_map(|l| l.iter()).map(|i| (i.header.uuid, &*i.header.group)).collect()
    } else {
        HashMap::new()
    };
    let search_own = request.search_own.trim().to_lowercase();
    let mut chosen: HashSet<UUIDType> = HashSet::new();
    // where the items of the own list are, to add what the provider side knows about them
    let mut shown_at: HashMap<UUIDType, Vec<(usize, usize)>> = HashMap::new();
    let mut ahead = MAX_AHEAD;
    for group in &list {
        let group_kind = kind_of(group.xtream_cluster);
        let mut out = WizardPreviewGroupDto { name: group.title.to_string(), ..Default::default() };
        let mut is_open = request.open_own.iter().any(|o| *o == *group.title) || !search_own.is_empty();
        if !is_open && group_kind == request.kind && group.channels.len() <= ahead {
            ahead -= group.channels.len();
            is_open = true;
        }
        let mut shown = vec![];
        for item in &group.channels {
            let copy = copies.contains(&item.header.uuid);
            if !copy {
                chosen.insert(item.header.uuid);
                if !is_new(item) {
                    continue;
                }
                match group_kind {
                    WizardKind::Live => result.live += 1,
                    WizardKind::Vod => result.vod += 1,
                    WizardKind::Series => result.series += 1,
                }
            }
            if group_kind != request.kind {
                continue;
            }
            out.total += 1;
            let from = before.as_ref().and_then(|b| b.get(&item.header.uuid)).map_or(&*item.header.group, |i| &*i.header.group);
            if !copy && !out.from.iter().any(|f| f == from) {
                out.from.push(from.to_string());
            }
            out.by_script |= !copy && provider_group.get(&item.header.uuid).is_some_and(|p| *p != from);
            if is_open && (search_own.is_empty() || matches_search(&item.header.name, &search_own)) {
                if shown.len() < MAX_ITEMS {
                    shown_at.entry(item.header.uuid).or_default().push((result.own.len(), shown.len()));
                }
                shown.push(WizardItemDto {
                    input: item.header.input_name.to_string(),
                    id: item_id(item),
                    name: item.header.name.to_string(),
                    logo: item.header.logo.clone(),
                    chosen: true,
                    from: if copy { String::new() } else { from.to_string() },
                    copy,
                    group: String::new(),
                    also_in: vec![],
                });
            }
        }
        if out.total > 0 {
            out.count = out.total;
            if is_open {
                out.more = count(shown.len().saturating_sub(MAX_ITEMS));
                shown.truncate(MAX_ITEMS);
                out.items = Some(shown);
            }
            result.own.push(out);
        }
    }

    provider_side(request, &target, &items, &chosen, &shown_at, &mut result);
    Ok(result)
}

/// The groups of the provider for one type, with what is chosen of them.
fn provider_side(
    request: &WizardPreviewRequestDto,
    target: &ConfigTarget,
    items: &[StoredItems],
    chosen: &HashSet<UUIDType>,
    shown_at: &HashMap<UUIDType, Vec<(usize, usize)>>,
    result: &mut WizardPreviewDto,
) {
    let search = request.search_provider.trim().to_lowercase();
    let wanted: HashSet<u32> = request.ids.iter().copied().collect();
    let mut found: HashSet<u32> = HashSet::new();
    let lists: Vec<Cow<[PlaylistItem]>> = items.iter().map(|l| seen(Some(target), l)).collect();
    let mut at: HashMap<&str, usize> = HashMap::new();
    let mut groups: Vec<Collected> = vec![];
    let once = request.draft.target.is_none() && items.len() > 1;
    let mut known: HashMap<(usize, Option<u32>, &str), usize> = HashMap::new();
    // place in the own list, and the same item here
    let mut pairs: Vec<((usize, usize), (usize, usize))> = vec![];
    for item in lists.iter().flat_map(|l| l.iter()).filter(|i| kind(i) == request.kind) {
        let index = *at.entry(&item.header.group).or_insert_with(|| {
            let name = item.header.group.to_string();
            groups.push(Collected { name: &item.header.group, items: vec![], group: WizardPreviewGroupDto { name, ..Default::default() } });
            groups.len() - 1
        });
        let entry = &mut groups[index];
        let id = item_id(item);
        let is_chosen = chosen.contains(&item.header.uuid);
        let same = if once { known.get(&(index, id, &*item.header.name)).copied() } else { None };
        if let Some(places) = shown_at.get(&item.header.uuid) {
            pairs.extend(places.iter().map(|place| (*place, (index, same.unwrap_or(entry.items.len())))));
        }
        if once {
            // the same item of a second input: chosen counts when one of them is
            if let Some(shown) = same {
                let shown = &mut entry.items[shown];
                let mut other = item.header.input_name.to_string();
                if is_chosen && !shown.chosen {
                    shown.chosen = true;
                    std::mem::swap(&mut shown.input, &mut other);
                    entry.group.count += 1;
                }
                if other != shown.input && !shown.also_in.contains(&other) {
                    shown.also_in.push(other);
                }
                continue;
            }
            known.insert((index, id, &item.header.name), entry.items.len());
        }
        entry.group.total += 1;
        entry.group.count += u32::from(is_chosen);
        if let Some(id) = id.filter(|id| wanted.contains(id)) {
            found.insert(id);
            entry.group.listed.push(id);
        }
        entry.items.push(WizardItemDto {
            input: item.header.input_name.to_string(),
            id,
            name: item.header.name.to_string(),
            logo: item.header.logo.clone(),
            chosen: is_chosen,
            from: String::new(),
            copy: false,
            group: String::new(),
            also_in: vec![],
        });
    }
    for ((group, at), (index, same)) in pairs {
        let Some(item) = result.own.get_mut(group).and_then(|g| g.items.as_mut()?.get_mut(at)) else { continue };
        let (name, same) = (groups[index].name, &groups[index].items[same]);
        if item.from != name {
            item.group = name.to_string();
        }
        item.also_in = std::iter::once(&same.input).chain(&same.also_in).filter(|i| **i != item.input).cloned().collect();
    }
    let mut ahead = MAX_AHEAD;
    for mut entry in groups {
        let hit = !search.is_empty() && matches_search(entry.name, &search);
        if !search.is_empty() && !hit {
            entry.items.retain(|i| matches_search(&i.name, &search));
            if entry.items.is_empty() {
                continue;
            }
        }
        let mut is_open = !search.is_empty() && !hit || request.open_provider.iter().any(|o| o == entry.name);
        if !is_open && search.is_empty() && entry.group.count > 0 && entry.items.len() <= ahead {
            ahead -= entry.items.len();
            is_open = true;
        }
        if is_open {
            entry.group.more = count(entry.items.len().saturating_sub(MAX_ITEMS));
            entry.items.truncate(MAX_ITEMS);
            entry.group.items = Some(entry.items);
        }
        result.provider.push(entry.group);
    }
    result.gone = request.ids.iter().copied().filter(|id| !found.contains(id)).collect();
}

/// The items a target ends up with, with their names.
fn chosen_by(target: &ConfigTarget, items: &[StoredItems]) -> HashMap<UUIDType, String> {
    let mut result = HashMap::new();
    for_each_chosen(target, items, |item| {
        result.insert(item.header.uuid, item.header.name.to_string());
    });
    result
}

pub struct Difference {
    pub added: u32,
    pub removed: u32,
    pub added_names: Vec<String>,
    pub removed_names: Vec<String>,
}

/// Which items a save adds to and removes from the filter.
pub fn difference(before: Option<&ConfigTarget>, after: &ConfigTarget, items: &[StoredItems]) -> Difference {
    let old = before.map(|t| chosen_by(t, items)).unwrap_or_default();
    let new = chosen_by(after, items);
    let only = |a: &HashMap<UUIDType, String>, b: &HashMap<UUIDType, String>| {
        let mut names: Vec<String> = a.iter().filter(|(id, _)| !b.contains_key(*id)).map(|(_, n)| n.clone()).collect();
        names.sort();
        let total = count(names.len());
        names.truncate(MAX_NAMES);
        (total, names)
    };
    let (added, added_names) = only(&new, &old);
    let (removed, removed_names) = only(&old, &new);
    Difference { added, removed, added_names, removed_names }
}

/// The groups a script makes now become groups of the wizard.
pub fn convert(
    files: &MapperFiles,
    config: &Config,
    request: &WizardConvertRequestDto,
    inputs: &[(String, StoredItems)],
) -> Result<WizardConvertDto, String> {
    let draft = &request.draft;
    let target_name = draft.target.as_deref();
    let (_, scripts) = wizard::open(config, draft.old.as_deref(), target_name)?;
    let script = scripts.iter().find(|s| s.id == request.script).ok_or("This script is not used by the target.")?;
    if !script.only_groups {
        return Err("This script does more than choosing groups, so it stays a script.".to_string());
    }
    let (new, name) = draft_config(files, config, draft)?;
    let items: Vec<StoredItems> = inputs.iter().map(|(_, i)| i.clone()).collect();
    let run = |skip: &[&str]| {
        wizard::runnable_target(&new, &name, target_name, &draft.layout, skip).map(|t| groups_after_mapping(&t, &items))
    };
    let now = run(&[])?;
    let without = run(&[&name, &request.script])?;
    if now.len() != without.len() {
        return Err("This script adds or removes items, so it stays a script.".to_string());
    }
    let mut groups: BTreeMap<(WizardKind, String), Vec<(&PlaylistItem, &PlaylistItem)>> = BTreeMap::new();
    for (id, item) in &without {
        let after = now.get(id).ok_or("This script changes items, so it stays a script.")?;
        if after.header.name != item.header.name || after.header.title != item.header.title || after.header.logo != item.header.logo {
            return Err("This script changes names or logos, so it stays a script.".to_string());
        }
        groups.entry((kind(item), item.header.group.to_string())).or_default().push((item, after));
    }
    let with_input = inputs.len() > 1;
    let mut result = WizardConvertDto { layout: draft.layout.clone(), ..Default::default() };
    result.layout.groups.clear();
    result.layout.items.clear();
    for ((kind, from), mut list) in groups {
        list.sort_by_key(|(item, _)| item.header.source_ordinal);
        let first = &list[0].1.header.group;
        if list.iter().all(|(_, after)| after.header.group == *first) {
            if **first != *from {
                result.layout.groups.push(WizardGroupMove { kind, from, to: first.to_string() });
                result.whole += 1;
            }
            continue;
        }
        for (item, after) in list {
            if after.header.group == item.header.group {
                continue;
            }
            let id = item_id(item).ok_or("Some items have no number in their address, so the script stays a script.")?;
            let input = with_input.then(|| item.header.input_name.to_string());
            result.layout.items.push(WizardItemMove { kind, input, id, to: after.header.group.to_string() });
            result.fixed += 1;
        }
    }
    Ok(result)
}
