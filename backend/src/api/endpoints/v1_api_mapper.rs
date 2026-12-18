use crate::api::config_file::ConfigFile;
use crate::api::model::AppState;
use crate::mapper::service::{self, MapperFiles};
use crate::utils;
use axum::response::IntoResponse;
use log::error;
use serde_json::json;
use shared::model::{MapperInputDto, MapperSaveDto, MapperStateDto};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(super) fn files(app_state: &AppState) -> MapperFiles {
    let config = app_state.app_config.config.load();
    let paths = app_state.app_config.paths.load();
    let (templates, mappings) = utils::resolve_template_and_mapping_paths(
        &paths,
        config.template_path.as_deref(),
        config.mapping_path.as_deref(),
    );
    MapperFiles {
        sources: PathBuf::from(&paths.sources_file_path),
        templates: PathBuf::from(templates),
        mappings: PathBuf::from(mappings),
        backup_dir: PathBuf::from(config.get_backup_dir().to_string()),
    }
}

pub(super) fn revision(path: &Path) -> Result<String, String> {
    std::fs::read(path).map(|bytes| blake3::hash(&bytes).to_hex().to_string()).map_err(|err| err.to_string())
}

fn state(app_state: &AppState, target: &str) -> Result<MapperStateDto, String> {
    let files = files(app_state);
    let revision = revision(&files.sources)?;
    let state = service::read_target(&files, target)?;
    let sources = app_state.app_config.sources.load();
    let inputs = state
        .inputs
        .iter()
        .filter_map(|name| sources.inputs.iter().find(|i| i.name.as_ref() == name.as_str()))
        .map(|input| MapperInputDto { id: input.id, name: input.name.to_string() })
        .collect();
    Ok(MapperStateDto {
        target: target.to_string(),
        revision,
        read_only: state.read_only,
        inputs,
        groups: state.groups,
    })
}

pub(super) fn failure(status: axum::http::StatusCode, message: &str) -> axum::response::Response {
    (status, axum::Json(json!({ "error": message }))).into_response()
}

async fn get_mapper(
    axum::extract::State(app_state): axum::extract::State<Arc<AppState>>,
    axum::extract::Path(target): axum::extract::Path<String>,
) -> axum::response::Response {
    match state(&app_state, &target) {
        Ok(state) => axum::Json(state).into_response(),
        Err(err) => failure(axum::http::StatusCode::BAD_REQUEST, &err),
    }
}

async fn save_mapper(
    axum::extract::State(app_state): axum::extract::State<Arc<AppState>>,
    axum::extract::Path(target): axum::extract::Path<String>,
    axum::extract::Json(save): axum::extract::Json<MapperSaveDto>,
) -> axum::response::Response {
    let files = files(&app_state);
    let _lock = app_state.app_config.file_locks.write_lock(&files.sources).await;
    match revision(&files.sources) {
        Ok(current) if current == save.revision => {}
        Ok(_) => {
            return failure(axum::http::StatusCode::CONFLICT, "source.yml was changed in the meantime, reload the mapper");
        }
        Err(err) => return failure(axum::http::StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
    let undo = match service::plan_save(&files, &target, &save.groups).and_then(|changes| service::apply(&files, &changes)) {
        Ok(undo) => undo,
        Err(err) => return failure(axum::http::StatusCode::BAD_REQUEST, &err),
    };
    if let Err(err) = ConfigFile::load_sources(&app_state).await {
        error!("Mapper save of '{target}' rejected on reload: {err}");
        service::restore(&undo);
        return failure(axum::http::StatusCode::BAD_REQUEST, &err.to_string());
    }
    match state(&app_state, &target) {
        Ok(state) => axum::Json(state).into_response(),
        Err(err) => failure(axum::http::StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}

pub fn read_routes() -> axum::Router<Arc<AppState>> {
    axum::Router::new().route("/mapper/{target}", axum::routing::get(get_mapper))
}

pub fn write_routes() -> axum::Router<Arc<AppState>> {
    axum::Router::new().route("/mapper/{target}", axum::routing::post(save_mapper))
}
