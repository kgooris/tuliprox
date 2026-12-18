use serde::{Deserialize, Serialize};

/// A channel of one input, identified by the provider stream id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapperChannelRef {
    pub input: String,
    pub id: u32,
}

/// A provider group taken as a whole: channels the provider adds later follow automatically.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapperSourceGroup {
    pub input: String,
    pub group: String,
}

/// One group a target publishes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapperGroupDto {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whole: Option<MapperSourceGroup>,
    /// channels added one by one
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub picked: Vec<MapperChannelRef>,
    /// channels of the whole group which are not published
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excluded: Vec<MapperChannelRef>,
    /// publishing order (stream ids)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapperInputDto {
    pub id: u16,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapperStateDto {
    pub target: String,
    pub revision: String,
    /// `None` when the mapper may save this target, otherwise why it may not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_only: Option<String>,
    pub inputs: Vec<MapperInputDto>,
    #[serde(default)]
    pub groups: Vec<MapperGroupDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapperSaveDto {
    pub revision: String,
    pub groups: Vec<MapperGroupDto>,
}

/// Check of filter texts on the stored channels of some inputs. No provider is contacted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilterCheckRequestDto {
    /// the (saved) target the filter is for: its inputs are used; empty means every input
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    pub filters: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilterCheckDto {
    pub valid: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub groups: u32,
    pub channels: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilterCheckResultDto {
    pub results: Vec<FilterCheckDto>,
    /// stored channels on the inputs; `0`: counts are not available
    pub stored_channels: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilterMatchesRequestDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    pub filter: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilterMatchChannelDto {
    pub id: u32,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilterMatchGroupDto {
    pub group: String,
    pub channels: Vec<FilterMatchChannelDto>,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateListDto {
    pub revision: String,
    pub templates: Vec<TemplateDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateEditDto {
    pub revision: String,
    /// create (`old` empty) or change a template; a new `name` renames it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub save: Option<TemplateSaveDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delete: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateSaveDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old: Option<String>,
    pub name: String,
    pub value: String,
}
