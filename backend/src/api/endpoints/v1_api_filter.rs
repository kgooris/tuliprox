//! Checks filter texts against the stored channels of inputs (never the provider).

use crate::api::endpoints::v1_api_mapper::{files, failure};
use crate::api::model::AppState;
use crate::mapper::service;
use crate::repository::iter_raw_xtream_input_playlist;
use axum::response::IntoResponse;
use shared::foundation::{get_filter, prepare_templates, ValueProvider};
use shared::model::{
    FilterCheckDto, FilterCheckRequestDto, FilterCheckResultDto, FilterMatchChannelDto, FilterMatchGroupDto,
    FilterMatchesRequestDto, InputType, PatternTemplate, PlaylistItem, TemplateValue, XtreamCluster,
};
use std::collections::BTreeMap;
use std::sync::Arc;
use tokio_stream::StreamExt;

/// The stored live channels of the inputs, with their provider ids.
async fn stored_channels(app_state: &AppState, target: Option<&str>) -> Vec<(u32, PlaylistItem)> {
    let inputs: Vec<String> = target.and_then(|t| service::target_inputs(&files(app_state), t)).unwrap_or_default();
    let sources = app_state.app_config.sources.load();
    let mut items = vec![];
    // without a target the inputs may hold the same channels several times
    let mut seen: std::collections::HashSet<(u32, String, String)> = std::collections::HashSet::new();
    for input in &sources.inputs {
        if !(inputs.is_empty() || inputs.iter().any(|n| n.as_str() == input.name.as_ref())) {
            continue;
        }
        if !matches!(input.input_type, InputType::Xtream) {
            continue;
        }
        if let Some(mut stream) = iter_raw_xtream_input_playlist(&app_state.app_config, input, XtreamCluster::Live).await {
            while let Some(item) = stream.next().await {
                if inputs.is_empty() && !seen.insert((item.provider_id, item.name.to_string(), item.group.to_string())) {
                    continue;
                }
                items.push((item.provider_id, PlaylistItem::from(&item)));
            }
        }
    }
    items
}

fn prepared_templates(app_state: &AppState) -> Result<Vec<PatternTemplate>, String> {
    let files = files(app_state);
    let infos = service::list_templates(&files)?;
    // generated and hidden templates stay usable in filters
    let mut all: Vec<PatternTemplate> = infos
        .into_iter()
        .map(|t| PatternTemplate {
            name: t.name,
            value: TemplateValue::Single(t.value),
            placeholder: String::new(),
        })
        .collect();
    prepare_templates(&mut all).map_err(|err| err.to_string())
}

async fn check(
    axum::extract::State(app_state): axum::extract::State<Arc<AppState>>,
    axum::extract::Json(request): axum::extract::Json<FilterCheckRequestDto>,
) -> axum::response::Response {
    let templates = match prepared_templates(&app_state) {
        Ok(templates) => templates,
        Err(err) => return failure(axum::http::StatusCode::BAD_REQUEST, &err),
    };
    let items = stored_channels(&app_state, request.target.as_deref()).await;
    let results = request
        .filters
        .iter()
        .map(|text| match get_filter(text, Some(&templates)) {
            Err(err) => FilterCheckDto { valid: false, error: Some(err.to_string()), groups: 0, channels: 0 },
            Ok(filter) => {
                let mut groups: std::collections::HashSet<&str> = std::collections::HashSet::new();
                let mut channels = 0u32;
                for (_, item) in &items {
                    if filter.filter(&ValueProvider { pli: item, match_as_ascii: false }) {
                        channels += 1;
                        groups.insert(item.header.group.as_ref());
                    }
                }
                FilterCheckDto { valid: true, error: None, groups: u32::try_from(groups.len()).unwrap_or(u32::MAX), channels }
            }
        })
        .collect();
    axum::Json(FilterCheckResultDto { results, stored_channels: u32::try_from(items.len()).unwrap_or(u32::MAX) })
        .into_response()
}

async fn matches(
    axum::extract::State(app_state): axum::extract::State<Arc<AppState>>,
    axum::extract::Json(request): axum::extract::Json<FilterMatchesRequestDto>,
) -> axum::response::Response {
    let templates = match prepared_templates(&app_state) {
        Ok(templates) => templates,
        Err(err) => return failure(axum::http::StatusCode::BAD_REQUEST, &err),
    };
    let filter = match get_filter(&request.filter, Some(&templates)) {
        Ok(filter) => filter,
        Err(err) => return failure(axum::http::StatusCode::BAD_REQUEST, &err.to_string()),
    };
    let items = stored_channels(&app_state, request.target.as_deref()).await;
    let mut by_group: BTreeMap<String, Vec<FilterMatchChannelDto>> = BTreeMap::new();
    for (id, item) in &items {
        if filter.filter(&ValueProvider { pli: item, match_as_ascii: false }) {
            by_group
                .entry(item.header.group.to_string())
                .or_default()
                .push(FilterMatchChannelDto { id: *id, name: item.header.name.to_string() });
        }
    }
    let groups: Vec<FilterMatchGroupDto> =
        by_group.into_iter().map(|(group, channels)| FilterMatchGroupDto { group, channels }).collect();
    axum::Json(groups).into_response()
}

pub fn write_routes() -> axum::Router<Arc<AppState>> {
    // read only in effect; kept with the source routes so SourceRead permission applies
    axum::Router::new()
        .route("/filter-check", axum::routing::post(check))
        .route("/filter-matches", axum::routing::post(matches))
}
