//! The filter wizard: reads filters, shows what they give on the stored items and saves them.

use crate::api::config_file::{ConfigFile, CONFIG_SOURCES_SAVE_LOCK};
use crate::api::model::AppState;
use crate::mapper::service::{self, MapperFiles};
use crate::mapper::{preview, wizard};
use crate::model::{ConfigInput, ConfigInputFlags};
use crate::processing::processor::preview::StoredItems;
use crate::repository::{
    get_input_storage_path, iter_raw_m3u_input_playlist, iter_raw_xtream_input_playlist, load_target_bouquet, OverrideScope,
};
use crate::utils::{self, normalized_source_ordinal};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use log::error;
use shared::model::{
    ConfigTargetDto, DeduplicateKeep, InputType, PlaylistItem, TargetOutputDto, WizardConvertRequestDto, WizardDeleteDto, WizardInputDto, WizardKind,
    WizardOpenDto, WizardOpenRequestDto, WizardOverviewDto, WizardPreviewDto, WizardPreviewRequestDto, WizardSaveDto,
    WizardSaveResultDto, WizardStep, WizardTargetDto, XtreamCluster,
};
use shared::utils::{concat_path, concat_path_leading_slash, seal_web_ui_resource_url};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};
use tokio::sync::Mutex;
use tokio_stream::StreamExt;

type State = axum::extract::State<Arc<AppState>>;

/// Reading a large input takes about a second, and the wizard asks for a preview at every click.
const KEEP_ITEMS: Duration = Duration::from_secs(180);

fn files(app_state: &AppState) -> MapperFiles {
    let config = app_state.app_config.config.load();
    let paths = app_state.app_config.paths.load();
    let (templates, mappings) = crate::config_loader::resolve_template_and_mapping_paths(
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

fn failure(status: StatusCode, message: &str) -> Response {
    (status, axum::Json(serde_json::json!({ "error": message }))).into_response()
}

struct Cached {
    stamp: String,
    used: Instant,
    items: StoredItems,
}

/// One place per input, so that several inputs can be read at the same time.
type Slot = Arc<Mutex<Option<Cached>>>;

static CACHE: LazyLock<Mutex<HashMap<String, Slot>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// Changes as soon as an update writes other items.
async fn stamp(app_state: &AppState, input: &ConfigInput) -> String {
    let config = app_state.app_config.config.load();
    let Ok(path) = get_input_storage_path(&input.name, &config.storage_dir).await else { return String::new() };
    let mut parts: Vec<String> = std::fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let meta = entry.metadata().ok()?;
            Some(format!("{:?}:{}:{:?}", entry.file_name(), meta.len(), meta.modified().ok()))
        })
        .collect();
    parts.sort();
    parts.join("|")
}

async fn read_items(app_state: &AppState, input: &ConfigInput) -> Vec<PlaylistItem> {
    let mut items: Vec<PlaylistItem> = vec![];
    match input.get_download_input_type() {
        InputType::Xtream | InputType::XtreamBatch => {
            for cluster in [XtreamCluster::Live, XtreamCluster::Video, XtreamCluster::Series] {
                if let Some(mut stream) = iter_raw_xtream_input_playlist(&app_state.app_config, input, cluster).await {
                    while let Some(item) = stream.next().await {
                        items.extend(item.ok().map(|i| PlaylistItem::from(&i)));
                    }
                }
            }
        }
        _ => {
            if let Some(mut stream) = iter_raw_m3u_input_playlist(&app_state.app_config, input, None).await {
                while let Some(item) = stream.next().await {
                    items.extend(item.ok().map(|i| PlaylistItem::from(&i)));
                }
            }
        }
    }
    items.sort_by_key(|i| normalized_source_ordinal(i.header.source_ordinal));
    items
}

async fn stored_items(app_state: &Arc<AppState>, names: &[String]) -> Vec<(String, StoredItems)> {
    let sources = app_state.app_config.sources.load();
    let mut reading = vec![];
    for name in names {
        let Some(input) = sources.inputs.iter().find(|i| i.name.as_ref() == name.as_str()) else { continue };
        let (app_state, input) = (Arc::clone(app_state), Arc::clone(input));
        reading.push((name.clone(), tokio::spawn(async move { items_of(&app_state, &input).await })));
    }
    let mut result = vec![];
    for (name, items) in reading {
        match items.await {
            Ok(items) => result.push((name, items)),
            Err(err) => error!("Reading the items of input {name} failed: {err}"),
        }
    }
    result
}

async fn items_of(app_state: &AppState, input: &ConfigInput) -> StoredItems {
    let stamp = stamp(app_state, input).await;
    let slot = Arc::clone(CACHE.lock().await.entry(input.name.to_string()).or_default());
    // held while reading, so that two requests don't read the same input twice
    let mut cached = slot.lock().await;
    if let Some(cached) = cached.as_mut().filter(|c| c.stamp == stamp) {
        cached.used = Instant::now();
        return Arc::clone(&cached.items);
    }
    let items = Arc::new(read_items(app_state, input).await);
    if cached.replace(Cached { stamp, used: Instant::now(), items: Arc::clone(&items) }).is_none() {
        tokio::spawn(forget_later(Arc::clone(&slot)));
    }
    items
}

async fn forget_later(slot: Slot) {
    loop {
        tokio::time::sleep(KEEP_ITEMS / 3).await;
        let mut cached = slot.lock().await;
        if cached.as_ref().is_none_or(|c| c.used.elapsed() > KEEP_ITEMS) {
            *cached = None;
            return;
        }
    }
}

fn bad(err: &str) -> Response { failure(StatusCode::BAD_REQUEST, err) }

/// Runs heavy work beside the requests of players.
async fn heavy<T, F>(work: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tokio::task::spawn_blocking(work).await.map_err(|err| err.to_string())?
}

/// What the target does after the filter that the preview leaves out.
async fn not_shown(app_state: &AppState, config: &wizard::Config, target: &ConfigTargetDto, inputs: &[String]) -> Vec<WizardStep> {
    // an unreadable bouquet is worth the notice too
    let bouquet = !matches!(load_target_bouquet(&app_state.app_config, &target.name).await, Ok(None));
    let override_dir = utils::resolve_override_dir(&app_state.app_config.paths.load().config_path);
    let overrides = inputs
        .iter()
        .map(|name| OverrideScope::Input(name.clone()))
        .chain([OverrideScope::Target(target.name.clone())])
        .any(|scope| scope.file_path(&override_dir).is_ok_and(|path| path.exists()));
    let trakt = target.output.iter().any(|o| matches!(o, TargetOutputDto::Xtream(o) if o.trakt.is_some()));
    let options = target.options.as_ref();
    let plugins = target.group_merge.is_some()
        || target.sort.as_ref().is_some_and(|sort| sort.strategy.is_some())
        || options
            .and_then(|o| o.deduplicate.as_ref())
            .is_some_and(|d| matches!(d.keep, DeduplicateKeep::Plugin(_)));
    [
        (bouquet, WizardStep::Bouquet),
        (overrides, WizardStep::Overrides),
        (trakt || target.curation.is_some(), WizardStep::Curation),
        (options.is_some_and(|o| o.failover_groups.is_some()), WizardStep::FailoverGroups),
        (!target.managed_channels.is_empty(), WizardStep::ManagedChannels),
        (plugins, WizardStep::Plugins),
        (config.needs_guide(target), WizardStep::AfterEpg),
    ]
    .into_iter()
    .filter_map(|(used, step)| used.then_some(step))
    .collect()
}

async fn overview(app_state: &AppState) -> Result<WizardOverviewDto, String> {
    let files = files(app_state);
    let revision = wizard::revision(&files)?;
    let config = wizard::Config::load(&files)?;
    let sources = app_state.app_config.sources.load();
    let inputs = sources
        .inputs
        .iter()
        .map(|input| {
            let kinds = WizardKind::ALL.into_iter().filter(|kind| {
                !input.has_flag(match kind {
                    WizardKind::Live => ConfigInputFlags::SkipLive,
                    WizardKind::Vod => ConfigInputFlags::SkipVod,
                    WizardKind::Series => ConfigInputFlags::SkipSeries,
                })
            });
            WizardInputDto { name: input.name.to_string(), input_type: input.input_type.to_string(), kinds: kinds.collect() }
        })
        .collect();
    let mut targets = vec![];
    for source in &config.sources.sources {
        let inputs: Vec<String> = source.inputs.iter().map(ToString::to_string).collect();
        for target in &source.targets {
            let not_shown = not_shown(app_state, &config, target, &inputs).await;
            targets.push(WizardTargetDto {
            name: target.name.clone(),
            inputs: inputs.clone(),
            filter: service::filter_text(target).to_string(),
            outputs: target
                .output
                .iter()
                .map(|o| {
                    match o {
                        TargetOutputDto::Xtream(_) => "xtream",
                        TargetOutputDto::M3u(_) => "m3u",
                        TargetOutputDto::Strm(_) => "strm",
                        TargetOutputDto::HdHomeRun(_) => "hdhomerun",
                        TargetOutputDto::Plugin(_) => "plugin",
                        TargetOutputDto::Subsonic(_) => "subsonic",
                    }
                    .to_string()
                })
                .collect(),
            output_filter: target.output.iter().any(|o| match o {
                TargetOutputDto::Xtream(o) => o.filter.is_some(),
                TargetOutputDto::M3u(o) => o.filter.is_some(),
                TargetOutputDto::Strm(o) => o.filter.is_some(),
                TargetOutputDto::Plugin(o) => o.filter.is_some(),
                TargetOutputDto::HdHomeRun(_) | TargetOutputDto::Subsonic(_) => false,
            }),
            changed_names: wizard::changed_names(target),
            not_shown,
            });
        }
    }
    let templates = service::list_templates(&files)?;
    Ok(WizardOverviewDto { revision, inputs, targets, templates })
}

async fn get_overview(axum::extract::State(app_state): State) -> Response {
    match overview(&app_state).await {
        Ok(result) => axum::Json(result).into_response(),
        Err(err) => bad(&err),
    }
}

async fn open(
    axum::extract::State(app_state): State,
    axum::extract::Json(request): axum::extract::Json<WizardOpenRequestDto>,
) -> Response {
    let result = wizard::Config::load(&files(&app_state)).and_then(|config| {
        let (layout, scripts) = wizard::open(&config, request.name.as_deref(), request.target.as_deref())?;
        let unlinked = request.name.as_ref().zip(request.target.as_ref()).is_some_and(|(n, t)| wizard::is_unlinked(&config, n, t));
        Ok(WizardOpenDto { layout, scripts, unlinked })
    });
    match result {
        Ok(result) => axum::Json(result).into_response(),
        Err(err) => bad(&err),
    }
}

async fn loaded(app_state: &Arc<AppState>, target: Option<&str>) -> Result<(MapperFiles, wizard::Config, Vec<(String, StoredItems)>), String> {
    let files = files(app_state);
    let config = wizard::Config::load(&files)?;
    let items = stored_items(app_state, &config.inputs(target)?).await;
    Ok((files, config, items))
}

/// All groups; with a target under the names its filter sees.
async fn groups(
    axum::extract::State(app_state): State,
    axum::extract::Json(request): axum::extract::Json<WizardOpenRequestDto>,
) -> Response {
    let result = async {
        let (files, config, items) = loaded(&app_state, request.target.as_deref()).await?;
        heavy(move || {
            let changed = match &request.target {
                Some(name) => wizard::changed_names(config.target(name)?),
                None => false,
            };
            let target = changed
                .then(|| wizard::unfiltered_target(&files, &config, request.target.as_deref()))
                .transpose()?;
            Ok(preview::groups(target.as_ref(), &items))
        })
        .await
    };
    match result.await {
        Ok(result) => axum::Json(result).into_response(),
        Err(err) => bad(&err),
    }
}

/// Logos go through this server, like in the playlist explorer: the browser never sees where they come from.
fn hide_logo_addresses(secret: &[u8; 16], resource_url: &str, result: &mut WizardPreviewDto) {
    for item in result.provider.iter_mut().chain(&mut result.own).flat_map(|g| g.items.iter_mut().flatten()) {
        if item.logo.starts_with("http://") || item.logo.starts_with("https://") {
            item.logo = concat_path(resource_url, &seal_web_ui_resource_url(secret, &item.logo)).into();
        } else if !item.logo.starts_with('/') {
            item.logo = "".into();
        }
    }
}

async fn show(
    axum::extract::State(app_state): State,
    axum::extract::Json(request): axum::extract::Json<WizardPreviewRequestDto>,
) -> Response {
    let result = async {
        let files = files(&app_state);
        let config = wizard::Config::load(&files)?;
        let names = config.needed_inputs(request.draft.target.as_deref(), &[&request.draft.text])?;
        let items = stored_items(&app_state, &names).await;
        let mut result = heavy(move || preview::preview(&files, &config, &request, &items)).await?;
        let config = app_state.app_config.config.load();
        let web_ui_path = config.web_ui.as_ref().and_then(|w| w.path.as_deref()).unwrap_or_default();
        let resource_url = concat_path_leading_slash(web_ui_path, "api/v1/playlist/resource");
        hide_logo_addresses(&app_state.get_encrypt_secret(), &resource_url, &mut result);
        Ok::<_, String>(result)
    };
    match result.await {
        Ok(result) => axum::Json(result).into_response(),
        Err(err) => bad(&err),
    }
}

async fn convert(
    axum::extract::State(app_state): State,
    axum::extract::Json(request): axum::extract::Json<WizardConvertRequestDto>,
) -> Response {
    let result = async {
        let (files, config, items) = loaded(&app_state, request.draft.target.as_deref()).await?;
        heavy(move || preview::convert(&files, &config, &request, &items)).await
    };
    match result.await {
        Ok(result) => axum::Json(result).into_response(),
        Err(err) => bad(&err),
    }
}

async fn save(
    axum::extract::State(app_state): State,
    axum::extract::Json(save): axum::extract::Json<WizardSaveDto>,
) -> Response {
    let files = files(&app_state);
    let _lock = app_state.app_config.file_locks.write_lock_str(CONFIG_SOURCES_SAVE_LOCK).await;
    match wizard::revision(&files) {
        Ok(current) if current == save.revision => {}
        Ok(_) => return failure(StatusCode::CONFLICT, "The configuration was changed in the meantime. Reload to see it."),
        Err(err) => return failure(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
    let saved = match wizard::plan_save(&files, &save.draft) {
        Ok(saved) => saved,
        Err(err) => return bad(&err),
    };
    let mut result = WizardSaveResultDto { name: saved.name.clone(), files: saved.diff, ..Default::default() };
    if save.dry_run {
        // the filter as it was can use other inputs than the new one
        let old = match (&save.draft.old, save.draft.target.as_deref()) {
            (Some(old), _) => Some(format!("!{old}!")),
            (None, Some(target)) if save.draft.inline => {
                saved.before.target(target).ok().map(|t| service::filter_text(t).to_string())
            }
            _ => None,
        };
        let texts: Vec<&str> = old.as_deref().into_iter().chain([save.draft.text.as_str()]).collect();
        let names = match saved.before.needed_inputs(save.draft.target.as_deref(), &texts) {
            Ok(names) => names,
            Err(err) => return bad(&err),
        };
        let items: Vec<StoredItems> = stored_items(&app_state, &names).await.into_iter().map(|(_, i)| i).collect();
        let (before, after, draft) = (saved.before, saved.after, save.draft);
        let difference = heavy(move || {
            let target = draft.target.as_deref();
            let old = wizard::previous_target(&before, &draft)?;
            let new = wizard::runnable_target(&after, &saved.name, target, &draft.layout, &[])?;
            Ok(preview::difference(old.as_ref(), &new, &items))
        })
        .await;
        return match difference {
            Ok(difference) => {
                result.added = difference.added;
                result.removed = difference.removed;
                result.added_names = difference.added_names;
                result.removed_names = difference.removed_names;
                axum::Json(result).into_response()
            }
            Err(err) => bad(&err),
        };
    }
    match write(&app_state, &files, &saved.changes).await {
        Ok(()) => axum::Json(result).into_response(),
        Err(err) => bad(&err),
    }
}

/// Writes the files and loads them; when that fails the old files come back.
async fn write(app_state: &Arc<AppState>, files: &MapperFiles, changes: &service::Changes) -> Result<(), String> {
    let undo = service::apply(files, changes)?;
    if let Err(err) = ConfigFile::load_sources(app_state).await {
        error!("Filter change rejected on reload: {err}");
        service::restore(&undo);
        return Err(err.to_string());
    }
    Ok(())
}

async fn counts(axum::extract::State(app_state): State) -> Response {
    let result = async {
        let (files, config, items) = loaded(&app_state, None).await?;
        let names: Vec<String> = service::list_templates(&files)?.into_iter().filter(|t| !t.multi).map(|t| t.name).collect();
        heavy(move || Ok(preview::counts(&config, &names, &items))).await
    };
    match result.await {
        Ok(result) => axum::Json(result).into_response(),
        Err(err) => bad(&err),
    }
}

async fn delete(
    axum::extract::State(app_state): State,
    axum::extract::Json(request): axum::extract::Json<WizardDeleteDto>,
) -> Response {
    let files = files(&app_state);
    let _lock = app_state.app_config.file_locks.write_lock_str(CONFIG_SOURCES_SAVE_LOCK).await;
    match wizard::revision(&files) {
        Ok(current) if current == request.revision => {}
        Ok(_) => return failure(StatusCode::CONFLICT, "The configuration was changed in the meantime. Reload to see it."),
        Err(err) => return failure(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
    let changes = match wizard::plan_delete(&files, &request.name) {
        Ok(changes) => changes,
        Err(err) => return bad(&err),
    };
    let result = async {
        write(&app_state, &files, &changes).await?;
        overview(&app_state).await
    };
    match result.await {
        Ok(result) => axum::Json(result).into_response(),
        Err(err) => bad(&err),
    }
}

pub fn read_routes() -> axum::Router<Arc<AppState>> {
    axum::Router::new()
        .route("/wizard", axum::routing::get(get_overview))
        .route("/wizard/counts", axum::routing::get(counts))
        .route("/wizard/open", axum::routing::post(open))
        .route("/wizard/groups", axum::routing::post(groups))
        .route("/wizard/preview", axum::routing::post(show))
        .route("/wizard/convert", axum::routing::post(convert))
}

pub fn write_routes() -> axum::Router<Arc<AppState>> {
    axum::Router::new()
        .route("/wizard/save", axum::routing::post(save))
        .route("/wizard/delete", axum::routing::post(delete))
}
