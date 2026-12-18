//! The list a target publishes, as edited on the mapper screen.

use shared::model::{MapperChannelRef, MapperGroupDto, MapperSourceGroup, UiPlaylistItem};
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

/// A channel is identified by its input and provider stream id.
pub(super) type ChannelKey = (usize, u32);

pub(super) struct Channel {
    pub id: u32,
    pub name: Rc<str>,
}

pub(super) struct ProviderGroup {
    pub input: usize,
    pub name: Rc<str>,
    pub channels: Vec<Channel>,
}

/// Everything the inputs of a target offer, in provider order.
#[derive(Default)]
pub(super) struct Catalog {
    pub inputs: Vec<String>,
    pub groups: Vec<ProviderGroup>,
    /// channel -> (provider group, position in provider order)
    index: HashMap<ChannelKey, (usize, usize)>,
}

/// The mapping rules match the stream id at the end of the provider url.
fn stream_id(url: &str) -> Option<u32> {
    let last = url.rsplit('/').next()?;
    last.split('.').next()?.parse().ok()
}

impl Catalog {
    pub fn new(inputs: Vec<(String, Vec<UiPlaylistItem>)>) -> Self {
        let mut catalog = Catalog::default();
        let mut position = 0;
        for (input, (input_name, items)) in inputs.into_iter().enumerate() {
            catalog.inputs.push(input_name);
            let mut by_name: HashMap<Rc<str>, usize> = HashMap::new();
            for item in items {
                let Some(id) = stream_id(&item.url) else { continue };
                if catalog.index.contains_key(&(input, id)) {
                    continue;
                }
                let group_name: Rc<str> = Rc::from(item.group.as_ref());
                let group = *by_name.entry(group_name.clone()).or_insert_with(|| {
                    catalog.groups.push(ProviderGroup { input, name: group_name.clone(), channels: Vec::new() });
                    catalog.groups.len() - 1
                });
                catalog.groups[group].channels.push(Channel { id, name: Rc::from(item.name.as_ref()) });
                catalog.index.insert((input, id), (group, position));
                position += 1;
            }
        }
        catalog
    }

    pub fn channel(&self, key: ChannelKey) -> Option<(&ProviderGroup, &Channel)> {
        let (group, _) = *self.index.get(&key)?;
        let group = &self.groups[group];
        group.channels.iter().find(|c| c.id == key.1).map(|c| (group, c))
    }

    fn position(&self, key: ChannelKey) -> usize { self.index.get(&key).map_or(usize::MAX, |(_, p)| *p) }

    fn input_index(&self, name: &str) -> Option<usize> { self.inputs.iter().position(|i| i == name) }

    fn key(&self, channel: &MapperChannelRef) -> Option<ChannelKey> {
        self.input_index(&channel.input).map(|input| (input, channel.id))
    }

    fn reference(&self, key: ChannelKey) -> MapperChannelRef {
        MapperChannelRef { input: self.inputs.get(key.0).cloned().unwrap_or_default(), id: key.1 }
    }

    pub fn provider_group(&self, input: &str, name: &str) -> Option<usize> {
        let input = self.input_index(input)?;
        self.groups.iter().position(|g| g.input == input && g.name.as_ref() == name)
    }

    fn keys_of(&self, group: usize) -> Vec<ChannelKey> {
        let group = &self.groups[group];
        group.channels.iter().map(|c| (group.input, c.id)).collect()
    }

    fn whole_keys(&self, group: &MapperGroupDto) -> Vec<ChannelKey> {
        group
            .whole
            .as_ref()
            .and_then(|whole| self.provider_group(&whole.input, &whole.group))
            .map(|g| self.keys_of(g))
            .unwrap_or_default()
    }

    /// The channels `group` publishes, in publishing order.
    pub fn members(&self, group: &MapperGroupDto) -> Vec<ChannelKey> {
        let excluded: HashSet<ChannelKey> = group.excluded.iter().filter_map(|c| self.key(c)).collect();
        let mut seen = HashSet::new();
        let mut members: Vec<ChannelKey> = self
            .whole_keys(group)
            .into_iter()
            .filter(|k| !excluded.contains(k))
            .chain(group.picked.iter().filter_map(|c| self.key(c)))
            .filter(|k| seen.insert(*k))
            .collect();
        let rank: HashMap<u32, usize> = group.order.iter().enumerate().map(|(i, id)| (*id, i)).collect();
        members.sort_by_key(|k| (rank.get(&k.1).copied().unwrap_or(usize::MAX), self.position(*k)));
        members
    }

    /// Where every published channel is.
    pub fn placed(&self, groups: &[MapperGroupDto]) -> HashMap<ChannelKey, usize> {
        groups.iter().enumerate().flat_map(|(i, g)| self.members(g).into_iter().map(move |k| (k, i))).collect()
    }

    fn take(&self, group: &mut MapperGroupDto, keys: &HashSet<ChannelKey>, whole: &HashSet<ChannelKey>) {
        group.picked.retain(|c| !self.key(c).is_some_and(|k| keys.contains(&k)));
        group.order.retain(|id| !keys.iter().any(|k| k.1 == *id));
        for key in keys.iter().filter(|k| whole.contains(k)) {
            let reference = self.reference(*key);
            if !group.excluded.contains(&reference) {
                group.excluded.push(reference);
            }
        }
    }

    /// Removes channels from one group. Channels of a whole provider group are excluded.
    pub fn remove(&self, group: &mut MapperGroupDto, keys: &[ChannelKey]) {
        let whole: HashSet<ChannelKey> = self.whole_keys(group).into_iter().collect();
        self.take(group, &keys.iter().copied().collect(), &whole);
    }

    /// Puts channels into `target`, before `before` or at the end. A channel is in one group only.
    pub fn put(&self, groups: &mut [MapperGroupDto], target: usize, keys: &[ChannelKey], before: Option<ChannelKey>) {
        let keys: Vec<ChannelKey> = keys.iter().copied().filter(|k| Some(*k) != before).collect();
        if keys.is_empty() || target >= groups.len() {
            return;
        }
        let set: HashSet<ChannelKey> = keys.iter().copied().collect();
        for (i, group) in groups.iter_mut().enumerate() {
            if i != target && self.members(group).iter().any(|k| set.contains(k)) {
                self.remove(group, &keys);
            }
        }
        let group = &mut groups[target];
        let mut members: Vec<ChannelKey> = self.members(group).into_iter().filter(|k| !set.contains(k)).collect();
        let whole: HashSet<ChannelKey> = self.whole_keys(group).into_iter().collect();
        for key in &keys {
            let reference = self.reference(*key);
            if whole.contains(key) {
                group.excluded.retain(|c| *c != reference);
            } else if !group.picked.contains(&reference) {
                group.picked.push(reference);
            }
        }
        // A whole group keeps following the provider order until something is moved.
        if group.whole.is_none() || !group.order.is_empty() || before.is_some() {
            let at = before.and_then(|b| members.iter().position(|k| *k == b)).unwrap_or(members.len());
            members.splice(at..at, keys);
            group.order = members.iter().map(|k| k.1).collect();
        }
    }

    pub fn sort_by_name(&self, group: &mut MapperGroupDto) {
        let mut members = self.members(group);
        members.sort_by_cached_key(|k| self.channel(*k).map(|(_, c)| c.name.to_lowercase()));
        group.order = members.iter().map(|k| k.1).collect();
    }

    /// Takes a provider group as a whole, so channels added by the provider follow.
    pub fn add_whole(&self, groups: &mut Vec<MapperGroupDto>, provider: usize) {
        let source = &self.groups[provider];
        let whole = MapperSourceGroup { input: self.inputs[source.input].clone(), group: source.name.to_string() };
        if groups.iter().any(|g| g.whole.as_ref() == Some(&whole)) {
            return;
        }
        let elsewhere = self.placed(groups);
        let keys = self.keys_of(provider);
        let index = match groups.iter().position(|g| g.whole.is_none() && g.name == source.name.as_ref()) {
            Some(index) => {
                groups[index].picked.retain(|c| !self.key(c).is_some_and(|k| keys.contains(&k)));
                index
            }
            None => {
                let name = free_name(groups, &source.name);
                groups.push(MapperGroupDto { name, ..MapperGroupDto::default() });
                groups.len() - 1
            }
        };
        // channels already published by another group stay there
        let excluded: Vec<MapperChannelRef> = keys
            .iter()
            .filter(|k| elsewhere.get(k).is_some_and(|at| *at != index))
            .map(|k| self.reference(*k))
            .collect();
        let group = &mut groups[index];
        group.whole = Some(whole);
        group.excluded = excluded;
    }

    /// Adds single channels under the name of their provider group.
    pub fn add_as_is(&self, groups: &mut Vec<MapperGroupDto>, keys: &[ChannelKey]) {
        for key in keys {
            if self.placed(groups).contains_key(key) {
                continue;
            }
            let Some((source, _)) = self.channel(*key) else { continue };
            let input = &self.inputs[source.input];
            let target = groups
                .iter()
                .position(|g| g.whole.as_ref().is_some_and(|w| w.input == *input && w.group == source.name.as_ref()))
                .or_else(|| groups.iter().position(|g| g.name == source.name.as_ref()))
                .unwrap_or_else(|| {
                    groups.push(MapperGroupDto { name: source.name.to_string(), ..MapperGroupDto::default() });
                    groups.len() - 1
                });
            self.put(groups, target, &[*key], None);
        }
    }

    pub fn provider_keys(&self, provider: usize) -> Vec<ChannelKey> { self.keys_of(provider) }
}

pub(super) fn free_name(groups: &[MapperGroupDto], wanted: &str) -> String {
    let mut name = wanted.to_string();
    let mut n = 2;
    while groups.iter().any(|g| g.name == name) {
        name = format!("{wanted} ({n})");
        n += 1;
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;
    use shared::model::{PlaylistItemType, XtreamCluster};
    use std::sync::Arc;

    fn item(id: u32, group: &str, name: &str) -> UiPlaylistItem {
        UiPlaylistItem {
            url: Arc::from(format!("http://host/live/u/p/{id}.ts")),
            group: Arc::from(group),
            name: Arc::from(name),
            title: Arc::from(name),
            virtual_id: 0,
            provider_id: Arc::from(id.to_string()),
            logo: Arc::from(""),
            item_type: PlaylistItemType::Live,
            xtream_cluster: XtreamCluster::Live,
            category_id: 0,
            rating: 0.0,
        }
    }

    fn catalog() -> Catalog {
        Catalog::new(vec![(
            "in".to_string(),
            vec![item(1, "A", "b one"), item(2, "A", "a two"), item(3, "B", "three")],
        )])
    }

    fn ids(catalog: &Catalog, group: &MapperGroupDto) -> Vec<u32> { catalog.members(group).iter().map(|k| k.1).collect() }

    #[test]
    fn moving_a_channel_out_of_a_whole_group_excludes_it() {
        let catalog = catalog();
        let mut groups = vec![];
        catalog.add_whole(&mut groups, 0);
        groups.push(MapperGroupDto { name: "Own".to_string(), ..MapperGroupDto::default() });
        catalog.put(&mut groups, 1, &[(0, 2)], None);
        assert_eq!(ids(&catalog, &groups[0]), vec![1]);
        assert_eq!(ids(&catalog, &groups[1]), vec![2]);
        catalog.put(&mut groups, 0, &[(0, 2)], None);
        assert_eq!(ids(&catalog, &groups[0]), vec![1, 2]);
        assert!(groups[0].order.is_empty(), "a whole group keeps following the provider");
    }

    #[test]
    fn channels_can_be_reordered_and_added_as_is() {
        let catalog = catalog();
        let mut groups = vec![];
        catalog.add_as_is(&mut groups, &[(0, 1), (0, 2), (0, 3)]);
        assert_eq!(groups.len(), 2);
        catalog.put(&mut groups, 0, &[(0, 2)], Some((0, 1)));
        assert_eq!(ids(&catalog, &groups[0]), vec![2, 1]);
        catalog.sort_by_name(&mut groups[0]);
        assert_eq!(groups[0].order, vec![2, 1]);
    }
}
