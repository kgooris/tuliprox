//! Runs the steps of a target on stored items: no provider, no plugins, nothing is written.

use super::{
    deduplicate::deduplicate_playlist,
    playlist::{
        apply_persist_filter, execute_pipeline_on_groups, flatten_groups, has_mapping_stage, map_playlist_at_stage,
        process_favourites,
    },
    sort::sort_playlist,
};
use shared::{
    foundation::ValueProvider,
    model::{MappingStage, PlaylistGroup, PlaylistItem, UUIDType, XtreamCluster},
};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
use tuliprox_core::model::{ConfigTarget, TransformStage};
use tuliprox_repository::MemoryPlaylistSource;

pub type StoredItems = Arc<Vec<PlaylistItem>>;

/// The stages take the items out of the groups, so one group is enough.
fn one_group(items: Vec<PlaylistItem>) -> Vec<PlaylistGroup> {
    vec![PlaylistGroup { id: 0, title: "".into(), channels: items, xtream_cluster: XtreamCluster::Live }]
}

/// Whether the processing filter lets the item through. Without a filter everything passes.
pub fn is_kept(target: &ConfigTarget, item: &PlaylistItem) -> bool {
    target
        .filter
        .processing
        .as_ref()
        .is_none_or(|filter| filter.filter(&ValueProvider { pli: item, match_as_ascii: false }))
}

/// Whether the processing filter alone decides which items stay: no step after it takes items away.
pub fn filter_decides(target: &ConfigTarget) -> bool {
    let plan = &target.execution_plan;
    target.filter.persist.is_none() && !plan.pre_transform_identity_dedup && plan.post_merge_content_dedup.is_none()
}

/// The items as the filter sees them; `None` when nothing changes them before the filter.
pub fn seen_by_filter(target: &ConfigTarget, items: &[PlaylistItem]) -> Option<Vec<PlaylistItem>> {
    let stages: Vec<TransformStage> = target
        .execution_plan
        .transform_stages
        .iter()
        .copied()
        .take_while(|stage| *stage != TransformStage::Filter)
        .filter(|stage| match stage {
            TransformStage::Rename => target.rename.as_ref().is_some_and(|rules| !rules.is_empty()),
            TransformStage::Map => has_mapping_stage(target, MappingStage::Processing),
            TransformStage::Filter => false,
        })
        .collect();
    if stages.is_empty() {
        return None;
    }
    let (groups, _) = execute_pipeline_on_groups(one_group(items.to_vec()), target, &stages, None);
    Some(groups.into_iter().flat_map(|group| group.channels).collect())
}

/// Rename, filter and mapping, per input.
fn run_pipe(target: &ConfigTarget, inputs: &[StoredItems]) -> Vec<PlaylistGroup> {
    let plan = &target.execution_plan;
    let filter_is_first = plan.transform_stages.first() == Some(&TransformStage::Filter);
    let mut duplicates: HashSet<UUIDType> = HashSet::new();
    let mut result = vec![];
    for items in inputs {
        // copying only what the filter keeps saves most of the time
        let mut kept: Vec<PlaylistItem> = if filter_is_first && !plan.pre_transform_identity_dedup {
            items.iter().filter(|item| is_kept(target, item)).cloned().collect()
        } else {
            items.to_vec()
        };
        if plan.pre_transform_identity_dedup {
            kept.retain(|item| duplicates.insert(item.header.uuid));
        }
        let (groups, _) = execute_pipeline_on_groups(one_group(kept), target, &plan.transform_stages, None);
        let mut source = MemoryPlaylistSource::new(groups).into_source();
        source.sort_by_provider_ordinal();
        if let Some(groups) = map_playlist_at_stage(&mut source, target, MappingStage::AfterEpg, None) {
            result.extend(groups);
        } else {
            result.extend(source.take_groups());
        }
    }
    result
}

/// Each item after rename, filter and mapping.
pub fn groups_after_mapping(target: &ConfigTarget, inputs: &[StoredItems]) -> HashMap<UUIDType, PlaylistItem> {
    run_pipe(target, inputs).into_iter().flat_map(|g| g.channels).map(|c| (c.header.uuid, c)).collect()
}

/// The list as the outputs get it, and the items which `favourites` added as an extra copy.
pub fn preview_target(target: &ConfigTarget, inputs: &[StoredItems]) -> (Vec<PlaylistGroup>, HashSet<UUIDType>) {
    let mut playlist = run_pipe(target, inputs);
    let copies_from = playlist.len();
    process_favourites(&mut playlist, target.favourites.as_deref());
    let copies = playlist[copies_from..].iter().flat_map(|g| &g.channels).map(|c| c.header.uuid).collect();
    let mut playlist = flatten_groups(playlist);
    if let Some(config) = &target.execution_plan.post_merge_content_dedup {
        deduplicate_playlist(config, &mut playlist, None, &HashSet::new());
    }
    sort_playlist(target, &mut playlist, None);
    apply_persist_filter(target, &mut playlist);
    (playlist, copies)
}
