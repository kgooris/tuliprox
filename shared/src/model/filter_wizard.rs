//! Data of the filter wizard. A filter is shown as a tree: input, type, group, item.

use crate::model::ConfigSortRuleDto;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// The part of a provider playlist an item belongs to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WizardKind {
    #[default]
    Live,
    Vod,
    Series,
}

impl WizardKind {
    pub const ALL: [Self; 3] = [Self::Live, Self::Vod, Self::Series];

    /// Value of `Type = ...` in a filter, also the ending of the list templates.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Live => "live",
            Self::Vod => "vod",
            Self::Series => "series",
        }
    }
}

/// Another group name for a whole provider group; items the provider adds later follow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WizardGroupMove {
    pub kind: WizardKind,
    pub from: String,
    pub to: String,
}

/// One item in (or also in) another group. `input` is given when a target reads several inputs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WizardItemMove {
    pub kind: WizardKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<String>,
    pub id: u32,
    pub to: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WizardDirection {
    #[default]
    Asc,
    Desc,
    /// provider order
    None,
}

/// Automatic order by name, for one group or for all groups of a type.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WizardAutoOrder {
    pub kind: WizardKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    pub direction: WizardDirection,
    /// numbers in the names count as numbers: 2 before 10
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub natural: bool,
    /// names which contain the first text come first, and so on
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub first: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WizardKindOrder {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<u32>,
}

/// Own groups and order: everything of tab 4 which is not the filter itself.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WizardLayout {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<WizardGroupMove>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<WizardItemMove>,
    /// items which are in a second group as well
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<WizardItemMove>,
    #[serde(default)]
    pub live: WizardKindOrder,
    #[serde(default)]
    pub vod: WizardKindOrder,
    #[serde(default)]
    pub series: WizardKindOrder,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub auto: Vec<WizardAutoOrder>,
    /// other sort rules of the target, in their own form
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<ConfigSortRuleDto>,
}

impl WizardLayout {
    pub fn order(&self, kind: WizardKind) -> &WizardKindOrder {
        match kind {
            WizardKind::Live => &self.live,
            WizardKind::Vod => &self.vod,
            WizardKind::Series => &self.series,
        }
    }

    pub fn order_mut(&mut self, kind: WizardKind) -> &mut WizardKindOrder {
        match kind {
            WizardKind::Live => &mut self.live,
            WizardKind::Vod => &mut self.vod,
            WizardKind::Series => &mut self.series,
        }
    }

    pub fn is_empty(&self) -> bool { *self == Self::default() }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WizardInputDto {
    pub name: String,
    /// `xtream`, `m3u`, ...
    pub input_type: String,
    pub kinds: Vec<WizardKind>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WizardTargetDto {
    pub name: String,
    pub inputs: Vec<String>,
    pub filter: String,
    /// `xtream`, `m3u`, `strm`, `hdhomerun`
    pub outputs: Vec<String>,
    /// an output has its own filter as well
    pub output_filter: bool,
    /// the filter sees names which rename or mapping already changed
    pub changed_names: bool,
    /// what this target does after the filter that the preview does not show
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub not_shown: Vec<WizardStep>,
}

/// Steps of a target which the preview leaves out, so its counts can differ from the outputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WizardStep {
    /// groups chosen in the bouquet of the target
    Bouquet,
    /// channels hidden or changed by hand in the playlist explorer
    Overrides,
    /// lists of Trakt or TMDB
    Curation,
    FailoverGroups,
    ManagedChannels,
    /// a plugin decides on groups, duplicates or the order
    Plugins,
    /// a mapping which needs the guide
    AfterEpg,
}

impl WizardStep {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Bouquet => "bouquet",
            Self::Overrides => "overrides",
            Self::Curation => "curation",
            Self::FailoverGroups => "failover_groups",
            Self::ManagedChannels => "managed_channels",
            Self::Plugins => "plugins",
            Self::AfterEpg => "after_epg",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateDto {
    pub name: String,
    pub value: String,
    /// a template with several values: shown, not edited
    pub multi: bool,
    /// `inline` or the name of the template file
    pub location: String,
    pub used_by: Vec<String>,
}

/// What the wizard needs for all filters.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WizardOverviewDto {
    pub revision: String,
    pub inputs: Vec<WizardInputDto>,
    pub targets: Vec<WizardTargetDto>,
    pub templates: Vec<TemplateDto>,
}

/// A mapper of a mapping which was not made by the wizard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WizardScriptDto {
    pub id: String,
    pub mappers: Vec<WizardMapperDto>,
    /// it only sets the group, so it can become wizard groups
    pub only_groups: bool,
    /// other targets which use it too
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub used_by: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WizardMapperDto {
    pub filter: String,
    pub script: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// written in Rhai instead of the mapper language
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rhai: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WizardOpenDto {
    pub layout: WizardLayout,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scripts: Vec<WizardScriptDto>,
    /// the target uses the filter, but not yet its groups and order; a save links them
    #[serde(default)]
    pub unlinked: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WizardOpenRequestDto {
    /// an existing filter
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WizardGroupDto {
    pub input: String,
    pub kind: WizardKind,
    pub name: String,
    pub count: u32,
    /// names of the provider, when the target changes them before the filter
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub provider: Vec<String>,
}

/// The filter as it is in the wizard now.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WizardDraftDto {
    /// name of the filter as it is in the files; empty for a new one
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old: Option<String>,
    pub name: String,
    pub text: String,
    #[serde(default)]
    pub layout: WizardLayout,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// a copy for `target`; the other targets keep the filter as it was
    #[serde(default)]
    pub only_target: bool,
    /// the filter was written in the target itself
    #[serde(default)]
    pub inline: bool,
    /// mappings which are replaced by wizard groups
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub drop_scripts: Vec<String>,
    /// mappings whose text was changed
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scripts: Vec<WizardScriptDto>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WizardPreviewRequestDto {
    pub draft: WizardDraftDto,
    #[serde(default)]
    pub kind: WizardKind,
    /// groups whose items are wanted in any case (provider side / own list); the others come along
    /// as long as there are not too many
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub open_provider: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub open_own: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub search_provider: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub search_own: String,
    /// single items of the filter: which of them the provider still has is reported
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ids: Vec<u32>,
    /// only counts, no groups
    #[serde(default)]
    pub counts_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WizardItemDto {
    pub input: String,
    /// `None`: the url has no id, so the item can't be picked one by one
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<u32>,
    pub name: String,
    /// address the browser can ask, empty without a logo
    #[serde(default, with = "crate::utils::arc_str_serde", skip_serializing_if = "str::is_empty")]
    pub logo: Arc<str>,
    /// provider side: it is in the filter; own list: always true
    pub chosen: bool,
    /// own list: group before the wizard's own moves
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub from: String,
    /// own list: an extra copy (`favourites`)
    #[serde(default)]
    pub copy: bool,
    /// own list: group as the filter sees it, when it is not `from`
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
    /// other inputs with the same item, which is shown once
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also_in: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WizardPreviewGroupDto {
    pub name: String,
    /// provider side: chosen items; own list: all items
    pub count: u32,
    pub total: u32,
    /// `None`: not asked for, and too many to send without asking
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub items: Option<Vec<WizardItemDto>>,
    /// more items than are sent
    #[serde(default)]
    pub more: u32,
    /// provider side: the asked `ids` which are in this group
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub listed: Vec<u32>,
    /// own list: group names before the wizard's own moves
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub from: Vec<String>,
    /// own list: made by a mapping script
    #[serde(default)]
    pub by_script: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WizardPreviewDto {
    pub live: u32,
    pub vod: u32,
    pub series: u32,
    pub provider: Vec<WizardPreviewGroupDto>,
    pub own: Vec<WizardPreviewGroupDto>,
    /// ids of `ids` the provider no longer has
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gone: Vec<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WizardSaveDto {
    pub revision: String,
    pub draft: WizardDraftDto,
    /// only tell what would change
    #[serde(default)]
    pub dry_run: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WizardFileDiffDto {
    pub file: String,
    /// each line starts with `+`, `-` or a blank
    pub lines: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WizardSaveResultDto {
    /// name under which the filter is stored
    pub name: String,
    pub files: Vec<WizardFileDiffDto>,
    pub added: u32,
    pub removed: u32,
    /// a few names of added and removed items
    #[serde(default)]
    pub added_names: Vec<String>,
    #[serde(default)]
    pub removed_names: Vec<String>,
}

/// Turns a mapping script into wizard groups.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WizardConvertRequestDto {
    pub draft: WizardDraftDto,
    pub script: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WizardConvertDto {
    pub layout: WizardLayout,
    /// whole provider groups: new items follow
    pub whole: u32,
    /// items which are in a fixed list from now on
    pub fixed: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WizardDeleteDto {
    pub revision: String,
    pub name: String,
}

/// What one filter lets through, for the table of filters.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WizardCountDto {
    pub name: String,
    pub live: u32,
    pub vod: u32,
    pub series: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// it has own groups or an own order
    #[serde(default)]
    pub layout: bool,
}
