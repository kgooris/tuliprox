//! Lists, creates, changes and deletes templates where they are stored.

use crate::api::config_file::ConfigFile;
use crate::api::endpoints::v1_api_mapper::{failure, files};
use crate::api::model::AppState;
use crate::mapper::service::{self, TemplateEdit};
use axum::response::IntoResponse;
use log::error;
use shared::model::{TemplateDto, TemplateEditDto, TemplateListDto};
use std::sync::Arc;

fn list(app_state: &AppState) -> Result<TemplateListDto, String> {
    let files = files(app_state);
    let revision = service::templates_revision(&files)?;
    let templates = service::list_templates(&files)?
        .into_iter()
        .map(|t| TemplateDto { name: t.name, value: t.value, multi: t.multi, location: t.location, used_by: t.used_by })
        .collect();
    Ok(TemplateListDto { revision, templates })
}

async fn get_templates(axum::extract::State(app_state): axum::extract::State<Arc<AppState>>) -> axum::response::Response {
    match list(&app_state) {
        Ok(list) => axum::Json(list).into_response(),
        Err(err) => failure(axum::http::StatusCode::BAD_REQUEST, &err),
    }
}

async fn edit_templates(
    axum::extract::State(app_state): axum::extract::State<Arc<AppState>>,
    axum::extract::Json(edit): axum::extract::Json<TemplateEditDto>,
) -> axum::response::Response {
    let files = files(&app_state);
    let _lock = app_state.app_config.file_locks.write_lock(&files.sources).await;
    match service::templates_revision(&files) {
        Ok(current) if current == edit.revision => {}
        Ok(_) => return failure(axum::http::StatusCode::CONFLICT, "The templates were changed in the meantime, reload"),
        Err(err) => return failure(axum::http::StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
    let change = match (edit.save, edit.delete) {
        (Some(save), None) => TemplateEdit::Save { old: save.old, name: save.name, value: save.value },
        (None, Some(name)) => TemplateEdit::Delete { name },
        _ => return failure(axum::http::StatusCode::BAD_REQUEST, "Give either `save` or `delete`"),
    };
    let undo = match service::plan_template(&files, &change).and_then(|changes| service::apply(&files, &changes)) {
        Ok(undo) => undo,
        Err(err) => return failure(axum::http::StatusCode::BAD_REQUEST, &err),
    };
    if let Err(err) = ConfigFile::load_sources(&app_state).await {
        error!("Template change rejected on reload: {err}");
        service::restore(&undo);
        return failure(axum::http::StatusCode::BAD_REQUEST, &err.to_string());
    }
    match list(&app_state) {
        Ok(list) => axum::Json(list).into_response(),
        Err(err) => failure(axum::http::StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}

pub fn read_routes() -> axum::Router<Arc<AppState>> {
    axum::Router::new().route("/templates", axum::routing::get(get_templates))
}

pub fn write_routes() -> axum::Router<Arc<AppState>> {
    axum::Router::new().route("/templates", axum::routing::post(edit_templates))
}
