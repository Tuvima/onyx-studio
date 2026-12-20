//! Tauri command wrappers. Each calls one core function (plus the small amount of lookup it needs).

#[cfg(not(client_only))]
use crate::events::progress_emitter;
#[cfg(not(client_only))]
use crate::state::AppState;
#[cfg(not(client_only))]
use onyx_core::autoconfig::{self, ConfigModel, ConfigRequest, ServerContext, Settings};
#[cfg(not(client_only))]
use onyx_core::catalog::{self, AddedModel, CatalogModel, CatalogService, LinkInspection, Sources};
use onyx_core::chat_stream::ChatOptions;
#[cfg(not(client_only))]
use onyx_core::chats::BASALT_KEY_ACCOUNT;
use onyx_core::chats::{
    self, Chat, ChatService, ChatSummary, ExportFormat, ExportedChat, IncomingPart, Message,
    Project,
};
#[cfg(not(client_only))]
use onyx_core::doctor::{self, DoctorReport};
#[cfg(not(client_only))]
use onyx_core::download::{self, DownloadItem, DownloadRequest, LocalModel};
use onyx_core::hardware::Role;
#[cfg(not(client_only))]
use onyx_core::hardware::{self, DriveInfo, HardwareReport};
use onyx_core::instructions::{self, Instruction, InstructionExport};
#[cfg(not(client_only))]
use onyx_core::media::{self, FfmpegStatus};
#[cfg(not(client_only))]
use onyx_core::metrics::{self, Metrics};
use onyx_core::paths::default_locations;
#[cfg(not(client_only))]
use onyx_core::paths::Locations;
#[cfg(not(client_only))]
use onyx_core::plan::Fit;
#[cfg(not(client_only))]
use onyx_core::power::{self, PowerSettings};
use onyx_core::providers::{CloudModel, ProviderConnection, ProviderKind, ProviderService};
#[cfg(not(client_only))]
use onyx_core::recommend::{self, Goal, Recommendation};
use onyx_core::remote::{self, FoundHost, PairedHost, RemoteClient};
#[cfg(not(client_only))]
use onyx_core::remote::{DeviceInfo, Dispatcher, PairingInfo, RemoteHost, SharingStatus};
#[cfg(not(client_only))]
use onyx_core::runtime::{self, InstallStatus};
use onyx_core::search::{self, SearchHit};
#[cfg(not(client_only))]
use onyx_core::secrets::KeyringStore;
#[cfg(not(client_only))]
use onyx_core::secrets::SecretStore;
#[cfg(not(client_only))]
use onyx_core::server::{self, ServerStatus, StartParams};
use onyx_core::ApiError;
#[cfg(not(client_only))]
use onyx_core::OnyxError;
#[cfg(not(client_only))]
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
#[cfg(not(client_only))]
use tauri::Manager;
use tauri::{AppHandle, State};
use tokio_util::sync::CancellationToken;

/// Returns name, version and platform of this build.
#[tauri::command]
pub fn get_app_info() -> Result<onyx_core::app::AppInfo, ApiError> {
    Ok(onyx_core::app::app_info())
}

#[cfg(not(client_only))]
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T, ApiError> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| ApiError {
            code: "internal".into(),
            message: format!("Something went wrong inside Onyx Studio: {e}"),
            fix: Some("Try again.".into()),
            ..Default::default()
        })
}

#[cfg(not(client_only))]
/// The standard locations, with the models folder the user moved to (if any).
/// A moved folder is remembered in `config/locations.json` until the setup screens (P4) own this.
pub(crate) fn current_locations() -> Result<Locations, ApiError> {
    Ok(onyx_core::paths::load_locations()?)
}

#[cfg(not(client_only))]
/// The three locations in use (app data, Basalt, models).
#[tauri::command]
pub fn get_locations() -> Result<Locations, ApiError> {
    current_locations()
}

// ---- P27: install folder ----

#[cfg(not(client_only))]
/// The folder Onyx Studio was installed in, when its data, engine and models default to living there.
#[tauri::command]
pub fn get_install_dir() -> Option<String> {
    onyx_core::paths::install_dir().map(|p| p.display().to_string())
}

#[cfg(not(client_only))]
/// Creates and remembers the Basalt and models folders chosen in setup.
#[tauri::command]
pub async fn set_locations(
    app_handle: AppHandle,
    basalt: String,
    models: String,
) -> Result<Locations, ApiError> {
    let app = default_locations()?.app;
    // P29: a new engine folder means a fresh engine is installed there. If the AI is running, let the
    // reply in progress finish and stop it first (it starts again on the new engine once that is set up).
    if current_locations()?.basalt.as_os_str() != basalt.as_str() {
        use onyx_core::update::UpdateHost;
        let host = LiveUpdateHost {
            app: app_handle.clone(),
        };
        if host.server_running() {
            let emit = progress_emitter(app_handle);
            let _block =
                onyx_core::update::wait_and_block(&host, &Default::default(), &emit).await?;
            host.stop_server().await?;
        }
    }
    Ok(onyx_core::paths::save_locations(
        &app,
        &PathBuf::from(basalt),
        &PathBuf::from(models),
    )?)
}

/// The setup wizard's saved progress (null before the first save).
#[tauri::command]
pub fn get_setup_state() -> Result<serde_json::Value, ApiError> {
    Ok(onyx_core::paths::load_setup_state(
        &default_locations()?.app,
    ))
}

/// Saves the setup wizard's progress.
#[tauri::command]
pub fn save_setup_state(state: serde_json::Value) -> Result<(), ApiError> {
    Ok(onyx_core::paths::save_setup_state(
        &default_locations()?.app,
        &state,
    )?)
}

#[cfg(not(client_only))]
/// Opens the system folder picker; returns the chosen folder, or null when cancelled.
#[tauri::command]
pub async fn pick_folder(
    app: AppHandle,
    start: Option<String>,
) -> Result<Option<String>, ApiError> {
    use tauri_plugin_dialog::DialogExt;
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut dialog = app.dialog().file();
    if let Some(s) = start.filter(|s| !s.is_empty()) {
        dialog = dialog.set_directory(s);
    }
    dialog.pick_folder(move |folder| {
        let _ = tx.send(
            folder
                .and_then(|f| f.into_path().ok())
                .map(|p| p.display().to_string()),
        );
    });
    Ok(rx.await.unwrap_or(None))
}

#[cfg(not(client_only))]
/// Checks this computer and decides host or client. `min_driver` overrides the default driver minimum.
#[tauri::command]
pub async fn get_hardware_report(min_driver: Option<u32>) -> Result<HardwareReport, ApiError> {
    blocking(move || hardware::get_hardware_report(min_driver)).await
}

#[cfg(not(client_only))]
/// Lists the drives, fastest first.
#[tauri::command]
pub async fn list_drives() -> Result<Vec<DriveInfo>, ApiError> {
    blocking(hardware::list_drives).await
}

#[cfg(not(client_only))]
/// Installs Basalt: verify, download, unpack, Python, cuBLAS, health check. Progress arrives as `onyx://progress`.
#[tauri::command]
pub async fn install_basalt(app: AppHandle) -> Result<DoctorReport, ApiError> {
    let locations = current_locations()?;
    let emit = progress_emitter(app);
    let uv = bundled_uv();
    Ok(runtime::install_basalt_with(&locations, uv.as_deref(), &emit).await?)
}

#[cfg(not(client_only))]
/// The uv that ships beside the app executable as a Tauri external binary (no target suffix there).
/// `find_uv` falls back to other places when this file is not present (for example in dev builds).
fn bundled_uv() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let name = if cfg!(windows) { "uv.exe" } else { "uv" };
    Some(exe.parent()?.join(name))
}

#[cfg(not(client_only))]
/// Whether Basalt is installed and its last health check passed.
#[tauri::command]
pub fn get_install_status() -> Result<InstallStatus, ApiError> {
    let locations = current_locations()?;
    Ok(runtime::get_install_status(&locations.basalt))
}

#[cfg(not(client_only))]
/// Runs Basalt's own health check.
#[tauri::command]
pub async fn run_doctor() -> Result<DoctorReport, ApiError> {
    let locations = current_locations()?;
    Ok(doctor::run_installed_doctor(&locations).await?)
}

#[cfg(not(client_only))]
/// Downloads FFmpeg for video (Windows). Only call this when the user picks video goals.
#[tauri::command]
pub async fn install_ffmpeg(app: AppHandle) -> Result<FfmpegStatus, ApiError> {
    let dir = installed_basalt_dir()?;
    if onyx_core::discover::is_adopted_basalt(&current_locations()?.app, &dir) {
        return Err(OnyxError::Unsupported(
            "Video needs FFmpeg next to your own Basalt. Copy the FFmpeg DLLs into its bin folder, or let Onyx Studio install its own Basalt.".into(),
        )
        .into());
    }
    let emit = progress_emitter(app);
    Ok(media::install_ffmpeg(&dir, &emit).await?)
}

#[cfg(not(client_only))]
/// Whether Basalt can load FFmpeg, and what to do if not.
#[tauri::command]
pub fn get_ffmpeg_status() -> Result<FfmpegStatus, ApiError> {
    let dir = installed_basalt_dir()?;
    Ok(media::get_ffmpeg_status(&dir))
}

#[cfg(not(client_only))]
fn installed_basalt_dir() -> Result<std::path::PathBuf, ApiError> {
    let locations = current_locations()?;
    runtime::get_install_status(&locations.basalt)
        .path
        .ok_or_else(|| {
            OnyxError::Unsupported("Basalt isn't installed yet. Finish setup first.".into()).into()
        })
}

// ---------- P17: Basalt updates ----------

#[cfg(not(client_only))]
/// Only one update or "Go back" runs at a time.
static UPDATE_RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(not(client_only))]
struct UpdateSlot;

#[cfg(not(client_only))]
impl UpdateSlot {
    fn take() -> Result<Self, ApiError> {
        use std::sync::atomic::Ordering::SeqCst;
        if UPDATE_RUNNING.swap(true, SeqCst) {
            return Err(OnyxError::Invalid("An update is already running.".into()).into());
        }
        Ok(UpdateSlot)
    }
}

#[cfg(not(client_only))]
impl Drop for UpdateSlot {
    fn drop(&mut self) {
        UPDATE_RUNNING.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

#[cfg(not(client_only))]
/// Lets the update code use the same server start path, health check and setup steps as everything else.
struct LiveUpdateHost {
    app: AppHandle,
}

#[cfg(not(client_only))]
impl LiveUpdateHost {
    fn state(&self) -> tauri::State<'_, AppState> {
        self.app.state::<AppState>()
    }
}

#[cfg(not(client_only))]
#[async_trait::async_trait]
impl onyx_core::update::UpdateHost for LiveUpdateHost {
    fn reply_in_progress(&self) -> bool {
        onyx_core::update::reply_in_progress()
    }
    fn server_running(&self) -> bool {
        use onyx_core::server::ServerState::*;
        matches!(
            self.state().server.status().state,
            Starting | Running | Asleep
        )
    }
    async fn has_model(&self) -> bool {
        match current_locations() {
            Ok(loc) => local_models(&loc).await.is_ok_and(|m| !m.is_empty()),
            Err(_) => false,
        }
    }
    fn block_new_replies(&self) -> Box<dyn std::any::Any + Send> {
        Box::new(onyx_core::update::UpdatingGuard::begin())
    }
    async fn stop_server(&self) -> onyx_core::Result<()> {
        self.state().server.stop_server().await
    }
    async fn start_server(&self) -> onyx_core::Result<()> {
        let state = self.state();
        start_server_impl(&state, None, state.started_by_os)
            .await
            .map(|_| ())
            .map_err(|e| OnyxError::Server(e.message))
    }
    async fn wait_ready(&self, timeout: std::time::Duration) -> onyx_core::Result<()> {
        let loc = current_locations().map_err(|e| OnyxError::Server(e.message))?;
        let key = if remote::get_sharing(&loc.app)? {
            Some(remote::ensure_basalt_key(&KeyringStore)?)
        } else {
            None
        };
        onyx_core::update::wait_until_ready(&self.state().server, key.as_deref(), timeout).await
    }
    async fn run_doctor(&self, dir: &std::path::Path) -> onyx_core::Result<DoctorReport> {
        let loc = current_locations().map_err(|e| OnyxError::Server(e.message))?;
        if onyx_core::discover::is_adopted_basalt(&loc.app, dir) {
            // The user's own Basalt: look, don't leave notes in their folder.
            return doctor::run_doctor_readonly(dir, &loc.models, &runtime::runtime_env(dir)).await;
        }
        doctor::run_doctor(dir, &loc.models, &runtime::runtime_env(dir)).await
    }
    async fn prepare_runtime(
        &self,
        dir: &std::path::Path,
        progress: onyx_core::ProgressFn<'_>,
    ) -> onyx_core::Result<()> {
        let loc = current_locations().map_err(|e| OnyxError::Server(e.message))?;
        let log = runtime::SetupLog::open(&loc.app)?;
        log.line(&format!("update: preparing {}", dir.display()));
        let uv = match runtime::find_uv(bundled_uv().as_deref(), &loc.app) {
            Some(p) => p,
            None => runtime::install_uv(&loc.app, progress).await?,
        };
        runtime::setup_python(dir, &uv, &log, progress).await?;
        runtime::setup_cublas(dir, &uv, &log, progress).await
    }
    fn log_tail(&self) -> Vec<String> {
        self.state().server.log_tail(40)
    }
}

#[cfg(not(client_only))]
fn emit_update_state(app: &AppHandle, state: &onyx_core::update::UpdateState) {
    use tauri::Emitter;
    let _ = app.emit("onyx://update", state.clone());
}

#[cfg(not(client_only))]
/// What is known about Basalt updates (no network). `applicable` is false on a client.
#[tauri::command]
pub fn get_basalt_update_state() -> Result<onyx_core::update::UpdateState, ApiError> {
    Ok(onyx_core::update::get_update_state(&current_locations()?))
}

#[cfg(not(client_only))]
/// Looks on GitHub for a newer signed Basalt release.
#[tauri::command]
pub async fn check_basalt_update(
    app: AppHandle,
) -> Result<onyx_core::update::UpdateState, ApiError> {
    let state = onyx_core::update::check_for_update(&current_locations()?).await?;
    emit_update_state(&app, &state);
    Ok(state)
}

#[cfg(not(client_only))]
/// Turns the daily automatic check on or off.
#[tauri::command]
pub fn set_basalt_auto_check(
    app: AppHandle,
    enabled: bool,
) -> Result<onyx_core::update::UpdateState, ApiError> {
    let loc = current_locations()?;
    onyx_core::update::set_auto_check(&loc.app, enabled)?;
    let state = onyx_core::update::get_update_state(&loc);
    emit_update_state(&app, &state);
    Ok(state)
}

#[cfg(not(client_only))]
/// Installs the latest Basalt beside the current one and switches when it works. Progress arrives as
/// `onyx://progress` with job `update`. A failure comes back as a result, with the old version kept.
#[tauri::command]
pub async fn update_basalt(
    app: AppHandle,
    allow_untested: Option<bool>,
) -> Result<onyx_core::update::UpdateResult, ApiError> {
    let _slot = UpdateSlot::take()?;
    let loc = current_locations()?;
    let host = LiveUpdateHost { app: app.clone() };
    if app.state::<AppState>().server.status().state == onyx_core::server::ServerState::External {
        return Err(OnyxError::Server(
            "Another Basalt that Onyx Studio didn't start is running. Close it, then update."
                .into(),
        )
        .into());
    }
    let release = onyx_core::release::fetch_latest_release().await?;
    let emit = progress_emitter(app.clone());
    let opts = onyx_core::update::ApplyOptions {
        allow_untested: allow_untested.unwrap_or(false),
        ..Default::default()
    };
    let result = onyx_core::update::apply_update(&host, &loc, &release, &opts, &emit).await;
    emit_update_state(&app, &onyx_core::update::get_update_state(&loc));
    Ok(result)
}

#[cfg(not(client_only))]
/// Goes back to the previous Basalt version that was kept.
#[tauri::command]
pub async fn rollback_basalt(app: AppHandle) -> Result<onyx_core::update::UpdateResult, ApiError> {
    let _slot = UpdateSlot::take()?;
    let loc = current_locations()?;
    let host = LiveUpdateHost { app: app.clone() };
    let emit = progress_emitter(app.clone());
    let result = onyx_core::update::rollback_update(&host, &loc, &Default::default(), &emit).await;
    emit_update_state(&app, &onyx_core::update::get_update_state(&loc));
    Ok(result)
}

#[cfg(not(client_only))]
/// The once-a-day check, run from a timer in `lib.rs`.
pub(crate) async fn daily_update_check(app: &AppHandle) {
    let Ok(loc) = current_locations() else { return };
    let state = onyx_core::update::get_update_state(&loc);
    if !state.applicable
        || !state.auto_check
        || !onyx_core::update::check_due(state.last_checked, onyx_core::update::now_secs())
    {
        return;
    }
    if let Ok(next) = onyx_core::update::check_for_update(&loc).await {
        emit_update_state(app, &next);
    }
}

// ---------- P5: catalog ----------

#[cfg(not(client_only))]
pub(crate) fn catalog_service(loc: &Locations) -> Result<CatalogService, ApiError> {
    let basalt_dir = runtime::get_install_status(&loc.basalt).path;
    Ok(CatalogService::new(
        loc.app.clone(),
        basalt_dir,
        Arc::new(KeyringStore),
    )?)
}

#[cfg(not(client_only))]
pub(crate) async fn load_catalog(loc: &Locations) -> Result<Vec<CatalogModel>, ApiError> {
    Ok(catalog_service(loc)?.get_catalog().await?)
}

#[cfg(not(client_only))]
/// The model library: Basalt's list, Onyx picks, community and added models, with their downloads.
#[tauri::command]
pub async fn get_catalog() -> Result<Vec<CatalogModel>, ApiError> {
    load_catalog(&current_locations()?).await
}

#[cfg(not(client_only))]
/// Looks at a pasted Hugging Face link.
#[tauri::command]
pub async fn inspect_link(url: String) -> Result<LinkInspection, ApiError> {
    Ok(catalog_service(&current_locations()?)?
        .inspect_link(&url)
        .await?)
}

#[cfg(not(client_only))]
/// Adds the model behind a pasted link to "Added by me" (does nothing when the link has no Basalt model).
#[tauri::command]
pub async fn add_model_link(url: String) -> Result<LinkInspection, ApiError> {
    let loc = current_locations()?;
    let found = catalog_service(&loc)?.inspect_link(&url).await?;
    if !found.packs.is_empty() {
        catalog::add_model(
            &loc.app,
            AddedModel {
                repo: found.repo.clone(),
                packs: found.packs.clone(),
            },
        )?;
    }
    Ok(found)
}

#[cfg(not(client_only))]
/// Checks a Hugging Face token and saves it in the secure store.
#[tauri::command]
pub async fn set_hf_token(token: String) -> Result<(), ApiError> {
    Ok(catalog_service(&current_locations()?)?
        .set_hf_token(&token)
        .await?)
}

#[cfg(not(client_only))]
/// Whether a Hugging Face token is saved in the secure store (the token itself is never returned).
#[tauri::command]
pub fn has_hf_token() -> Result<bool, ApiError> {
    Ok(catalog_service(&current_locations()?)?.has_hf_token())
}

#[cfg(not(client_only))]
/// Opens a folder in File Explorer / Finder. Only folders inside Onyx Studio's own locations.
#[tauri::command]
pub fn open_folder(app: AppHandle, path: String) -> Result<(), ApiError> {
    use tauri_plugin_opener::OpenerExt;
    let loc = current_locations()?;
    let target = PathBuf::from(&path);
    let target = if target.is_file() {
        target.parent().map(|p| p.to_path_buf()).unwrap_or(target)
    } else {
        target
    };
    let inside = [&loc.app, &loc.basalt, &loc.models]
        .iter()
        .any(|root| target.starts_with(root));
    if !inside || path.contains("..") {
        return Err(OnyxError::Invalid("Onyx Studio only opens its own folders.".into()).into());
    }
    app.opener()
        .open_path(target.display().to_string(), None::<&str>)
        .map_err(|e| OnyxError::Invalid(format!("That folder couldn't be opened: {e}")).into())
}

#[cfg(not(client_only))]
/// Opens the folder that holds Onyx Studio's and Basalt's logs.
#[tauri::command]
pub fn open_logs_folder(app: AppHandle) -> Result<(), ApiError> {
    let logs = current_locations()?.app.join("logs");
    let _ = std::fs::create_dir_all(&logs);
    open_folder(app, logs.display().to_string())
}

#[cfg(not(client_only))]
/// Removes the saved Hugging Face token.
#[tauri::command]
pub fn clear_hf_token() -> Result<(), ApiError> {
    Ok(catalog_service(&current_locations()?)?.clear_hf_token()?)
}

#[cfg(not(client_only))]
/// Which model sources are switched on.
#[tauri::command]
pub fn get_sources() -> Result<Sources, ApiError> {
    Ok(catalog::get_sources(&current_locations()?.app)?)
}

#[cfg(not(client_only))]
/// Switches model sources on or off.
#[tauri::command]
pub fn set_sources(sources: Sources) -> Result<(), ApiError> {
    Ok(catalog::set_sources(&current_locations()?.app, &sources)?)
}

// ---------- P6: downloads ----------

#[cfg(not(client_only))]
/// Queues a model download (or continues a paused one).
#[tauri::command]
pub async fn start_download(
    state: State<'_, AppState>,
    model_id: String,
    pack_file: String,
) -> Result<DownloadItem, ApiError> {
    let loc = current_locations()?;
    let catalog = load_catalog(&loc).await?;
    let model = onyx_core::catalog::find_model(&catalog, &model_id)
        .ok_or_else(|| OnyxError::NotFound("That model isn't in the list any more.".into()))?;
    // P37: a community upload needs the one-time warning accepted first (the screen shows it before this call).
    onyx_core::modelcare::require_community_ack(&loc.app, model.source)?;
    let req = DownloadRequest::from_catalog(model, &pack_file, &loc.models)?;
    Ok(state.downloads.start_download(req).await?)
}

#[cfg(not(client_only))]
/// Pauses a download; it can continue later.
#[tauri::command]
pub fn pause_download(state: State<'_, AppState>, id: String) -> Result<(), ApiError> {
    Ok(state.downloads.pause_download(&id)?)
}

#[cfg(not(client_only))]
/// Cancels a download and deletes the partial file.
#[tauri::command]
pub fn cancel_download(state: State<'_, AppState>, id: String) -> Result<(), ApiError> {
    Ok(state.downloads.cancel_download(&id)?)
}

#[cfg(not(client_only))]
/// All downloads and their progress.
#[tauri::command]
pub fn list_downloads(state: State<'_, AppState>) -> Result<Vec<DownloadItem>, ApiError> {
    Ok(state.downloads.list_downloads())
}

#[cfg(not(client_only))]
pub(crate) async fn local_models(loc: &Locations) -> Result<Vec<LocalModel>, ApiError> {
    let catalog = load_catalog(loc).await.unwrap_or_default();
    let models = loc.models.clone();
    let app = loc.app.clone();
    blocking(move || download::list_local_models_adopted(&app, &models, &catalog)).await
}

#[cfg(not(client_only))]
/// The models on this computer.
#[tauri::command]
pub async fn list_local_models() -> Result<Vec<LocalModel>, ApiError> {
    local_models(&current_locations()?).await
}

#[cfg(not(client_only))]
/// Deletes a downloaded model from disk.
#[tauri::command]
pub async fn delete_model(id: String, confirmed: Option<bool>) -> Result<(), ApiError> {
    let loc = current_locations()?;
    let (app, models) = (loc.app, loc.models);
    let confirmed = confirmed.unwrap_or(false);
    blocking(move || download::delete_model_checked(&app, &models, &id, confirmed))
        .await?
        .map_err(Into::into)
}

#[cfg(not(client_only))]
/// Moves the models folder, with progress (`onyx://progress`, job `move-models`), and remembers the new place.
#[tauri::command]
pub async fn move_models_folder(
    app: AppHandle,
    state: State<'_, AppState>,
    new_folder: String,
) -> Result<(), ApiError> {
    if state.downloads.is_busy() {
        return Err(OnyxError::Invalid(
            "Wait for the download to finish (or pause it), then move your models.".into(),
        )
        .into());
    }
    if state.server.status().state != server::ServerState::Stopped {
        return Err(OnyxError::Invalid("Stop the AI first, then move your models.".into()).into());
    }
    let loc = current_locations()?;
    let (old, new) = (loc.models.clone(), PathBuf::from(&new_folder));
    let emit = progress_emitter(app);
    let (o, n) = (old.clone(), new.clone());
    MOVE_CANCEL.store(false, std::sync::atomic::Ordering::SeqCst);
    blocking(move || download::move_models_folder_cancellable(&o, &n, &emit, &MOVE_CANCEL))
        .await??;
    onyx_core::paths::set_models_location(&loc.app, &new)?;
    state.downloads.models_moved(&old, &new);
    Ok(())
}

// ----- P20: cancel a models-folder move -----

#[cfg(not(client_only))]
/// Set by `cancel_move_models`; read between the files of a running move.
static MOVE_CANCEL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(not(client_only))]
/// Stops a running models-folder move. Copies already made are removed; the old folder stays the models folder.
#[tauri::command]
pub fn cancel_move_models() {
    MOVE_CANCEL.store(true, std::sync::atomic::Ordering::SeqCst);
}

// ---------- P7: fit and recommendations ----------

#[cfg(not(client_only))]
async fn hardware_now() -> Result<HardwareReport, ApiError> {
    blocking(|| hardware::get_hardware_report(None)).await
}

#[cfg(not(client_only))]
fn ai_is_loading() -> bool {
    crate::events::AI_LOADING.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(not(client_only))]
/// How well a model runs on this PC (measured when downloaded, estimated otherwise).
#[tauri::command]
pub async fn get_fit(model_id: String) -> Result<Fit, ApiError> {
    let loc = current_locations()?;
    let catalog = load_catalog(&loc).await?;
    let model = onyx_core::catalog::find_model(&catalog, &model_id)
        .ok_or_else(|| OnyxError::NotFound("That model isn't in the list.".into()))?;
    let local = local_models(&loc)
        .await?
        .into_iter()
        .find(|l| l.catalog_id.as_deref().is_some_and(|c| onyx_core::catalog::id_matches(&catalog, c, &model.id)));
    let hw = hardware_now().await?;
    let simple = autoconfig::load_settings(&loc.app)?.simple;
    let install = runtime::get_install_status(&loc.basalt);
    let env = install
        .path
        .as_ref()
        .map(|p| runtime::runtime_env(p))
        .unwrap_or_default();
    // While a model is loading, the graphics card's use is still climbing, so Basalt's plan would be judged against a
    // moving reading and remembered for the session: the size estimate answers for now, and the next look measures.
    let basalt = install
        .path
        .as_deref()
        .filter(|_| !ai_is_loading())
        .map(|p| (p, env.as_slice()));
    Ok(recommend::get_fit(model, local.as_ref(), &hw, basalt, &simple, Some(&loc.models)).await?)
}

#[cfg(not(client_only))]
/// Models that suit this PC and what the user ticked.
#[tauri::command]
pub async fn recommend(goals: Vec<Goal>) -> Result<Vec<Recommendation>, ApiError> {
    let catalog = load_catalog(&current_locations()?).await?;
    let hw = hardware_now().await?;
    Ok(recommend::recommend(&goals, &hw, &catalog))
}

// ---------- P8: server, settings, power ----------

#[cfg(not(client_only))]
fn last_model_file(loc: &Locations) -> PathBuf {
    loc.app.join("config").join("last-model.json")
}

#[cfg(not(client_only))]
async fn resolve_model(loc: &Locations, model_id: Option<String>) -> Result<ConfigModel, ApiError> {
    let local = local_models(loc).await?;
    let catalog = load_catalog(loc).await.unwrap_or_default();
    let last: Option<String> = {
        let v: serde_json::Value =
            onyx_core::store::load_json(&last_model_file(loc)).unwrap_or_default();
        v["id"].as_str().map(String::from)
    };
    let exact = |w: &str| {
        local.iter().find(|l| {
            l.id == w
                || l.catalog_id.as_deref().is_some_and(|c| onyx_core::catalog::id_matches(&catalog, c, w) || c == w)
        })
    };
    let found = model_id
        .as_deref()
        .and_then(|w| {
            exact(w).or_else(|| {
                // A chat remembers the running model by its short name ("qwen4"), as Basalt reports it. Two
                // downloads can share one (Qwen4 35B and a smaller Qwen4): the last one used wins, else the first.
                let same: Vec<&LocalModel> = local
                    .iter()
                    .filter(|l| {
                        let id = l.catalog_id.as_deref().unwrap_or(&l.id);
                        autoconfig::short_alias(id).eq_ignore_ascii_case(w)
                    })
                    .collect();
                last.as_deref()
                    .and_then(|lw| same.iter().copied().find(|l| exact(lw).is_some_and(|e| e.id == l.id)))
                    .or_else(|| same.first().copied())
            })
        })
        // Nothing named, or a name that matches nothing any more: the last model used, then the first on disk.
        .or_else(|| last.as_deref().and_then(exact))
        .or_else(|| local.first())
        .ok_or_else(|| OnyxError::NotFound("Download a model first, then start your AI.".into()))?;
    let entry = found
        .catalog_id
        .as_deref()
        .and_then(|id| onyx_core::catalog::find_model(&catalog, id));
    Ok(ConfigModel::from_local(found, entry))
}

#[cfg(not(client_only))]
/// Starts the AI with a downloaded model (the last one used when `model_id` is empty). Shared with the tray menu.
pub(crate) async fn start_server_impl(
    state: &AppState,
    model_id: Option<String>,
    started_by_os: bool,
) -> Result<ServerStatus, ApiError> {
    let loc = current_locations()?;
    // P39: with "Keep more than one model ready" on, the AI starts with the chosen models together. Asking for
    // one specific model that is not among them starts just that one (the default stays one model).
    let router = onyx_core::router::load_router(&loc.app);
    let model_id = match (&model_id, router.enabled && router.models.len() >= 2) {
        (None, true) => router.models.first().cloned(),
        _ => model_id,
    };
    let model = resolve_model(&loc, model_id).await?;
    let (mut extra_models, mut model_name) = (Vec::new(), model.id.clone());
    if router.enabled && router.models.len() >= 2 {
        let local = local_models(&loc).await?;
        let catalog = load_catalog(&loc).await.unwrap_or_default();
        let members: Vec<(ConfigModel, String)> = router
            .models
            .iter()
            .filter_map(|id| router_member(&local, &catalog, id).ok())
            .collect();
        if let Some((_, name)) = members.iter().find(|(m, _)| m.path == model.path) {
            model_name = name.clone();
            extra_models = members
                .into_iter()
                .filter(|(m, _)| m.path != model.path)
                .collect();
        }
    }
    let hw = hardware_now().await?;
    let settings = autoconfig::load_settings(&loc.app)?;
    let power = power::load_power(&loc.app)?;
    // The clean-up page offers models that were not started for a month.
    for path in std::iter::once(&model.path).chain(extra_models.iter().map(|(m, _)| &m.path)) {
        let p = std::path::Path::new(path);
        let id = p
            .strip_prefix(&loc.models)
            .map(|r| r.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| path.clone());
        onyx_core::modelcare::note_used(&loc.app, &id);
    }
    let last_id = model.id.clone();
    // Sharing needs Basalt to be started with the key kept in the secure store.
    let sharing = remote::get_sharing(&loc.app)?;
    let api_key = if sharing {
        Some(remote::ensure_basalt_key(&KeyringStore)?)
    } else {
        None
    };
    let params = StartParams {
        replace_leftovers: state.is_host,
        locations: &loc,
        model,
        hardware: &hw,
        settings: &settings,
        power: &power,
        // Basalt stays on 127.0.0.1 even when sharing: other devices reach it only through
        // Onyx Studio's own paired HTTPS server, which checks each device's key.
        share_with_devices: false,
        started_by_os,
        api_key,
        first_port: 8080,
        extra_models,
        model_name,
    };
    let status = server::start_server(&state.server, params).await?;
    // Remembered only once the start went ahead: a model that won't run never becomes "the last model", which
    // a later plain "start" (the sidebar, a first message) would otherwise try again and again.
    let _ = onyx_core::store::save_json(&last_model_file(&loc), &serde_json::json!({ "id": last_id }));
    watch_first_start(state, &loc.app);
    Ok(status)
}

#[cfg(not(client_only))]
/// Before a message goes to this PC's AI: starts it with the chat's model when it is stopped (or crashed), then
/// waits until it has loaded (up to 5 minutes), so the message never meets a closed door.
pub(crate) async fn ensure_local_ready(app: &AppHandle, model: String) -> onyx_core::Result<()> {
    use onyx_core::server::ServerState::*;
    let state = app.state::<AppState>();
    match state.server.status().state {
        Running | Asleep | External => return Ok(()),
        Starting => {}
        Stopped | Crashed => {
            let wanted = (!model.is_empty()).then_some(model);
            start_server_impl(&state, wanted, state.started_by_os)
                .await
                .map_err(|e| OnyxError::Server(e.message))?;
        }
    }
    for _ in 0..300 {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        let s = state.server.status();
        match s.state {
            Running | Asleep | External => return Ok(()),
            Starting => {}
            Stopped | Crashed => {
                return Err(OnyxError::Server(s.message.unwrap_or_else(|| {
                    "Your AI stopped while it was starting. The Dashboard's Show details has what Basalt said.".into()
                })))
            }
        }
    }
    Err(OnyxError::Server("Your AI is taking very long to start. Wait a little, then try again.".into()))
}

#[cfg(not(client_only))]
/// After an update that was checked only by Basalt's health check, watches the first real start:
/// reaching ready clears the watch, a crash first raises "The new Basalt didn't start. Go back?".
fn watch_first_start(state: &AppState, app_dir: &std::path::Path) {
    if !onyx_core::update::is_unverified(app_dir) {
        return;
    }
    let server = state.server.clone();
    let dir = app_dir.to_path_buf();
    tauri::async_runtime::spawn(async move {
        use onyx_core::server::ServerState::*;
        for _ in 0..600 {
            match server.status().state {
                Running | Asleep => {
                    let _ = onyx_core::update::note_start_result(&dir, true);
                    return;
                }
                Crashed => {
                    let _ = onyx_core::update::note_start_result(&dir, false);
                    return;
                }
                Stopped | External => return,
                Starting => {}
            }
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }
    });
}

#[cfg(not(client_only))]
/// Starts the AI.
#[tauri::command]
pub async fn start_server(
    state: State<'_, AppState>,
    model_id: Option<String>,
) -> Result<ServerStatus, ApiError> {
    start_server_impl(&state, model_id, state.started_by_os).await
}

#[cfg(not(client_only))]
/// Stops the AI (politely first).
#[tauri::command]
pub async fn stop_server(state: State<'_, AppState>) -> Result<(), ApiError> {
    Ok(state.server.stop_server().await?)
}

#[cfg(not(client_only))]
/// Whether the AI is starting, running, asleep or stopped.
#[tauri::command]
pub fn get_server_status(state: State<'_, AppState>) -> Result<ServerStatus, ApiError> {
    Ok(state.server.status())
}

#[cfg(not(client_only))]
/// The last lines of Basalt's log (at most 500).
#[tauri::command]
pub fn get_server_log(
    state: State<'_, AppState>,
    lines: Option<usize>,
) -> Result<Vec<String>, ApiError> {
    Ok(state.server.log_tail(lines.unwrap_or(200)))
}

#[cfg(not(client_only))]
/// The saved settings.
#[tauri::command]
pub fn get_settings() -> Result<Settings, ApiError> {
    Ok(autoconfig::load_settings(&current_locations()?.app)?)
}

/// The sites whose links open without asking (phones open links too, so this is not host-only).
#[tauri::command]
pub fn get_trusted_link_sites() -> Result<Vec<String>, ApiError> {
    Ok(onyx_core::autoconfig::get_trusted_link_sites(&app_dir()?)?)
}

/// Stops asking before opening links to this site.
#[tauri::command]
pub fn add_trusted_link_site(host: String) -> Result<Vec<String>, ApiError> {
    Ok(onyx_core::autoconfig::add_trusted_link_site(
        &app_dir()?,
        &host,
    )?)
}

/// Asks again for every site.
#[tauri::command]
pub fn reset_trusted_link_sites() -> Result<(), ApiError> {
    Ok(onyx_core::autoconfig::reset_trusted_link_sites(&app_dir()?)?)
}

#[cfg(not(client_only))]
/// Saves the settings.
#[tauri::command]
pub fn save_settings(settings: Settings) -> Result<(), ApiError> {
    Ok(autoconfig::save_settings(
        &current_locations()?.app,
        &settings,
    )?)
}

#[cfg(not(client_only))]
/// Whether free memory is short right now, and whether the cautious settings are in use for it.
#[tauri::command]
pub async fn get_memory_advice(
    state: State<'_, AppState>,
) -> Result<Option<autoconfig::MemoryAdvice>, ApiError> {
    memory_advice_impl(&state).await
}

#[cfg(not(client_only))]
async fn memory_advice_impl(state: &AppState) -> Result<Option<autoconfig::MemoryAdvice>, ApiError> {
    // While the AI is loaded it holds much of the memory itself, so "free memory" would look short only
    // because of it. The advice is about what the PC has free before the AI starts.
    if autoconfig::ai_holds_memory(state.server.status().state) {
        return Ok(None);
    }
    let settings = autoconfig::load_settings(&current_locations()?.app)?;
    let hardware = hardware_now().await?;
    Ok(autoconfig::memory_advice(&settings, &hardware))
}

#[cfg(not(client_only))]
struct ConfigInputs {
    model: ConfigModel,
    hardware: HardwareReport,
    power: PowerSettings,
    basalt_dir: PathBuf,
    env: Vec<(String, String)>,
    server: ServerContext,
}

#[cfg(not(client_only))]
impl ConfigInputs {
    async fn load(loc: &Locations, model_id: Option<String>) -> Result<Self, ApiError> {
        let model = resolve_model(loc, model_id).await?;
        let hardware = hardware_now().await?;
        let power = power::load_power(&loc.app)?;
        let basalt_dir = runtime::get_install_status(&loc.basalt)
            .path
            .ok_or_else(|| {
                OnyxError::Server("Basalt isn't installed yet. Finish setup first.".into())
            })?;
        let env = runtime::runtime_env(&basalt_dir);
        Ok(ConfigInputs {
            model,
            hardware,
            power,
            basalt_dir,
            env,
            server: ServerContext::default(),
        })
    }

    fn request<'a>(&'a self, settings: &'a Settings) -> ConfigRequest<'a> {
        ConfigRequest {
            basalt_dir: &self.basalt_dir,
            env: &self.env,
            model: &self.model,
            hardware: &self.hardware,
            settings,
            power: &self.power,
            server: &self.server,
        }
    }
}

#[cfg(not(client_only))]
/// The guard rail: would these settings run on this PC? Uses Basalt's own memory plan.
#[tauri::command]
pub async fn preview_settings(
    settings: Settings,
    model_id: Option<String>,
) -> Result<Fit, ApiError> {
    let inputs = ConfigInputs::load(&current_locations()?, model_id).await?;
    Ok(autoconfig::preview_settings(&inputs.request(&settings)).await?)
}

#[cfg(not(client_only))]
/// The Basalt config Onyx Studio would write for the saved settings (shown under "Show details").
#[tauri::command]
pub async fn get_basalt_config(model_id: Option<String>) -> Result<serde_json::Value, ApiError> {
    let loc = current_locations()?;
    let settings = autoconfig::load_settings(&loc.app)?;
    let inputs = ConfigInputs::load(&loc, model_id).await?;
    Ok(autoconfig::generate_config(&inputs.request(&settings))
        .await?
        .0)
}

#[cfg(not(client_only))]
/// The saved power settings.
#[tauri::command]
pub fn get_power_settings() -> Result<PowerSettings, ApiError> {
    Ok(power::load_power(&current_locations()?.app)?)
}

#[cfg(not(client_only))]
/// Saves the power settings and turns start-with-the-computer on or off.
#[tauri::command]
pub fn save_power_settings(app: AppHandle, settings: PowerSettings) -> Result<(), ApiError> {
    // "Start with the computer" (tray) and "start at sign-in without a window" exclude each other.
    if power::tray_start_replaces_windowless(
        &settings,
        onyx_core::oshooks::server_autostart_status().enabled,
    ) {
        onyx_core::oshooks::set_server_autostart(false, &this_program()?)?;
    }
    power::save_power(&current_locations()?.app, &settings)?;
    crate::power_os::apply_autostart(&app, settings.start_with_os);
    Ok(())
}

// ---------- P9: metrics ----------

#[cfg(not(client_only))]
pub(crate) async fn get_metrics_impl(state: &AppState) -> Result<Metrics, ApiError> {
    let known = *state.vram_total_mib.lock().unwrap();
    let vram = match known {
        Some(v) => Some(v),
        None => {
            let hw = hardware_now().await?;
            let v = hw.gpus.iter().map(|g| g.vram_mib).max();
            *state.vram_total_mib.lock().unwrap() = v;
            v
        }
    };
    let status = state.server.status();
    let port = status.port.unwrap_or(8080);
    let key = KeyringStore.get(BASALT_KEY_ACCOUNT);
    Ok(metrics::get_metrics(&format!("http://127.0.0.1:{port}"), key.as_deref(), vram).await?)
}

#[cfg(not(client_only))]
/// Live numbers from the running AI (speed, memory, context).
#[tauri::command]
pub async fn get_metrics(state: State<'_, AppState>) -> Result<Metrics, ApiError> {
    get_metrics_impl(&state).await
}

// ---------- P10, P15, P14: chats, cloud providers, other devices ----------

/// Chat, provider and sharing services (managed by Tauri next to `AppState`).
pub struct Services {
    pub chats: Arc<ChatService>,
    pub providers: Arc<ProviderService>,
    #[cfg(not(client_only))]
    pub remote_host: RemoteHost,
    pub remote_client: RemoteClient,
    /// Stops the task that passes the host's events on to the screens (client mode).
    pub forwarder: Mutex<Option<CancellationToken>>,
}

fn app_dir() -> Result<PathBuf, ApiError> {
    Ok(default_locations()?.app)
}

#[cfg(not(client_only))]
/// Passes commands from other devices to the same functions the screens use. Any paired device can: manage
/// chats and projects (including deleting them), send messages and stop answers, read status, settings,
/// hardware, catalog and metrics, start/stop the AI and start, pause or cancel model downloads (what phones could
/// already do before 0.6). Cloud models (paid, with this PC's keys) only if the owner turned that on.
/// **Manage this PC (P40):** settings, deleting models, updating or rolling back Basalt, the device list and
/// speed measurements are for devices the owner marked "Can manage this PC" (off by default). That rule is enforced in `onyx_core::manage` and `RemoteHost` before a command gets here (the lists
/// there are the one source of truth, and a test below keeps this file in step with them). Never from another
/// device, even a managing one: install Basalt, move folders, power or sharing, pairing, keys, or the
/// "Can manage" marks themselves (`manage::HOST_ONLY_COMMANDS`).
pub struct TauriDispatcher {
    app: AppHandle,
}

#[cfg(not(client_only))]
impl TauriDispatcher {
    pub fn new(app: AppHandle) -> Self {
        TauriDispatcher { app }
    }
}

#[cfg(not(client_only))]
#[async_trait::async_trait]
impl Dispatcher for TauriDispatcher {
    async fn call(&self, command: &str, args: Value) -> Result<Value, ApiError> {
        dispatch(&self.app, remote::Caller::Device, command, args).await
    }
}

#[cfg(not(client_only))]
/// What the owner's own `onyx` command may ask (through the local control channel): everything a managing
/// device can, plus the things that only work on this PC: marking a device "Can manage this PC" and showing a
/// pairing code. A paired device never reaches this type; it only goes through `TauriDispatcher`.
pub struct OwnerDispatcher {
    app: AppHandle,
}

#[cfg(not(client_only))]
impl OwnerDispatcher {
    pub fn new(app: AppHandle) -> Self {
        OwnerDispatcher { app }
    }
}

#[cfg(not(client_only))]
#[async_trait::async_trait]
impl Dispatcher for OwnerDispatcher {
    async fn call(&self, command: &str, args: Value) -> Result<Value, ApiError> {
        let services = self.app.state::<Services>();
        match command {
            "set_device_manage" => out(services.remote_host.set_device_manage(
                &arg::<String>(&args, "id")?,
                arg(&args, "canManage")?,
            )?),
            "start_pairing" => out(start_pairing(
                services,
                self.app.state::<crate::state::HostLock>(),
            )?),
            // The owner, not a device: "Let paired devices use my cloud models" doesn't apply here.
            _ => dispatch(&self.app, remote::Caller::Owner, command, args).await,
        }
    }
}

#[cfg(not(client_only))]
fn arg<T: DeserializeOwned>(args: &Value, key: &str) -> Result<T, ApiError> {
    serde_json::from_value(args.get(key).cloned().unwrap_or(Value::Null)).map_err(|_| {
        OnyxError::Invalid(format!(
            "The request is missing \"{key}\" or it isn't valid."
        ))
        .into()
    })
}

#[cfg(not(client_only))]
fn out<T: serde::Serialize>(v: T) -> Result<Value, ApiError> {
    serde_json::to_value(v).map_err(|e| OnyxError::Json(e).into())
}

#[cfg(not(client_only))]
/// Runs one command for another device. Arguments use the same camelCase names the screens send.
pub async fn dispatch(
    app: &AppHandle,
    caller: remote::Caller,
    command: &str,
    args: Value,
) -> Result<Value, ApiError> {
    let state = app.state::<AppState>();
    let services = app.state::<Services>();
    let dir = app_dir()?;
    match command {
        "list_projects" => out(chats::list_projects(&dir)?),
        "save_project" => out(chats::save_project(&dir, arg(&args, "project")?)?),
        "delete_project" => out(chats::delete_project(&dir, &arg::<String>(&args, "id")?)?),
        "add_project_file" => out(chats::add_project_file(
            &dir,
            &arg::<String>(&args, "projectId")?,
            &arg::<String>(&args, "name")?,
            &arg::<String>(&args, "data")?,
        )?),
        "remove_project_file" => out(chats::remove_project_file(
            &dir,
            &arg::<String>(&args, "projectId")?,
            &arg::<String>(&args, "name")?,
        )?),
        "list_chats" => out(chats::list_chats(&dir)?),
        "get_chat" => out(chats::get_chat(&dir, &arg::<String>(&args, "id")?)?),
        "save_chat" => out(chats::save_chat(&dir, arg(&args, "chat")?)?),
        "delete_chat" => out(services.chats.delete_chat(&arg::<String>(&args, "id")?)?),
        "send_message" => {
            let options: Option<ChatOptions> = arg(&args, "options")?;
            remote::check_send(&dir, &arg::<String>(&args, "chatId")?, caller)?;
            onyx_core::update::check_not_updating()?;
            let _reply = onyx_core::update::ReplyGuard::begin();
            out(services
                .chats
                .send_message(
                    &arg::<String>(&args, "chatId")?,
                    arg(&args, "parts")?,
                    remote::options_for(&dir, caller, options.unwrap_or_default())?,
                    crate::events::chat_emitter(app.clone()),
                )
                .await?)
        }
        "stop_generation" => {
            services
                .chats
                .stop_generation(&arg::<String>(&args, "chatId")?);
            Ok(Value::Null)
        }
        // P31/P32: branches, search, export and saved instructions (the same functions the screens use).
        "edit_message" => {
            let options: Option<ChatOptions> = arg(&args, "options")?;
            remote::check_send(&dir, &arg::<String>(&args, "chatId")?, caller)?;
            onyx_core::update::check_not_updating()?;
            let _reply = onyx_core::update::ReplyGuard::begin();
            out(services
                .chats
                .edit_message(
                    &arg::<String>(&args, "chatId")?,
                    &arg::<String>(&args, "messageId")?,
                    &arg::<String>(&args, "text")?,
                    remote::options_for(&dir, caller, options.unwrap_or_default())?,
                    crate::events::chat_emitter(app.clone()),
                )
                .await?)
        }
        "regenerate_message" => {
            let options: Option<ChatOptions> = arg(&args, "options")?;
            remote::check_send(&dir, &arg::<String>(&args, "chatId")?, caller)?;
            onyx_core::update::check_not_updating()?;
            let _reply = onyx_core::update::ReplyGuard::begin();
            out(services
                .chats
                .regenerate(
                    &arg::<String>(&args, "chatId")?,
                    &arg::<String>(&args, "messageId")?,
                    remote::options_for(&dir, caller, options.unwrap_or_default())?,
                    crate::events::chat_emitter(app.clone()),
                )
                .await?)
        }
        "select_branch" => out(chats::select_branch(
            &dir,
            &arg::<String>(&args, "chatId")?,
            &arg::<String>(&args, "messageId")?,
        )?),
        "search_chats" => out(search::search_chats(
            &dir,
            &arg::<String>(&args, "query")?,
            arg::<Option<usize>>(&args, "limit")?.unwrap_or(50).min(200),
        )?),
        "export_chat" => out(chats::export_chat(
            &dir,
            &arg::<String>(&args, "chatId")?,
            arg(&args, "format")?,
        )?),
        "list_instructions" => out(instructions::list(&dir)?),
        "save_instruction" => out(instructions::save(&dir, arg(&args, "instruction")?)?),
        "delete_instruction" => out(instructions::delete(&dir, &arg::<String>(&args, "id")?)?),
        "duplicate_instruction" => {
            out(instructions::duplicate(&dir, &arg::<String>(&args, "id")?)?)
        }
        "export_instruction" => out(instructions::export(&dir, &arg::<String>(&args, "id")?)?),
        "import_instructions" => out(instructions::import(
            &dir,
            &arg::<String>(&args, "content")?,
        )?),
        // P33: a paired phone answers the approval card for a tool call that runs on this PC. It can read the
        // tool settings but never change them (folders are chosen only on this PC).
        "answer_tool_call" => {
            let (chat_id, call_id) = (arg::<String>(&args, "chatId")?, arg::<String>(&args, "callId")?);
            let decision: onyx_core::tools::Decision = arg(&args, "decision")?;
            // P44: a picture is paid with the owner's keys; a device without "use my cloud models" can't allow one.
            if let Some(card) = services.chats.pending_tool_calls(&chat_id).into_iter().find(|c| c.call_id == call_id) {
                remote::check_card_answer(&dir, caller, &card.name, decision)?;
            }
            // `runner`: the secret of the screen that will run Python if this is "Allow once" on a Python card.
            services.chats.answer_tool_call_from(
                &chat_id,
                &call_id,
                decision,
                arg::<Option<String>>(&args, "runner")?.as_deref(),
            )?;
            Ok(Value::Null)
        }
        // Cards waiting for an answer in this chat, so a reloaded screen or reopened phone can still answer them.
        "pending_tool_calls" => out(services
            .chats
            .pending_tool_calls(&arg::<String>(&args, "chatId")?)),
        "get_tool_settings" => out(onyx_core::tools::load_tool_settings(&dir)?),
        // P42: the screen that approved a Python card runs the code (a paired phone runs it on the phone) and
        // sends back the result; the files of the picked folder are read here, read-only, for that call only.
        // Both need the secret of the screen that allowed the card: any other device gets "not found".
        "sandbox_result" => {
            services.chats.sandbox().complete(
                &arg::<String>(&args, "chatId")?,
                &arg::<String>(&args, "callId")?,
                &arg::<String>(&args, "runner")?,
                arg(&args, "result")?,
            )?;
            Ok(Value::Null)
        }
        "sandbox_input_files" => {
            let (chat_id, call_id) = (arg::<String>(&args, "chatId")?, arg::<String>(&args, "callId")?);
            let runner = arg::<String>(&args, "runner")?;
            let sandbox = services.chats.sandbox().clone();
            out(tokio::task::spawn_blocking(move || sandbox.input_files(&chat_id, &call_id, &runner))
                .await
                .map_err(|_| OnyxError::Invalid("Reading the folder stopped unexpectedly.".into()))??)
        }
        "get_sandbox_folder" => out(services.chats.sandbox().folder(&arg::<String>(&args, "chatId")?)?),
        // P34/P36: a paired device may read what is on offer and compare models; it cannot manage connections
        // or change the answer format.
        "get_mcp_summary" => out(services.chats.mcp().summary()),
        "get_answer_format" => out(onyx_core::answer_format::load(&dir)?),
        "compare_message" => {
            let options: Option<ChatOptions> = arg(&args, "options")?;
            let other: onyx_core::chats::ModelRef = arg(&args, "other")?;
            // Both models follow the paired-device rule: no cloud model unless the owner allowed it.
            remote::check_device_compare(&dir, &arg::<String>(&args, "chatId")?, &other, caller)?;
            onyx_core::update::check_not_updating()?;
            let _reply = onyx_core::update::ReplyGuard::begin();
            out(services
                .chats
                .compare_message(
                    &arg::<String>(&args, "chatId")?,
                    arg(&args, "parts")?,
                    other,
                    remote::options_for(&dir, caller, options.unwrap_or_default())?,
                    crate::events::chat_emitter(app.clone()),
                )
                .await?)
        }
        "list_providers" => out(remote::cloud_list_for(
            &dir,
            caller,
            services.providers.list_providers()?,
        )?),
        // P44: pictures from cloud models. Paid, so a paired device needs the owner's "use my cloud models" switch.
        "read_attachment" => out(chats::read_attachment(
            &dir,
            &arg::<String>(&args, "chatId")?,
            &arg::<String>(&args, "file")?,
        )?),
        "list_image_models" => out(remote::cloud_list_for(
            &dir,
            caller,
            services.providers.list_image_models()?,
        )?),
        "estimate_image_cost" => {
            remote::check_cloud(&dir, caller)?;
            out(services
                .providers
                .estimate_image(&arg::<String>(&args, "providerId")?, &arg::<String>(&args, "model")?)
                .await?)
        }
        "make_picture" => {
            remote::check_cloud(&dir, caller)?;
            out(services
                .chats
                .make_picture(
                    &arg::<String>(&args, "chatId")?,
                    &arg::<String>(&args, "prompt")?,
                    &arg::<String>(&args, "providerId")?,
                    &arg::<String>(&args, "model")?,
                )
                .await?)
        }
        "list_cloud_models" => {
            if !remote::cloud_allowed_for(&dir, caller)? {
                return out(Vec::<CloudModel>::new());
            }
            out(services
                .providers
                .list_cloud_models(&arg::<String>(&args, "providerId")?)
                .await?)
        }
        // P40 "Manage this PC": reached only by a device the owner marked (the host checks before this point).
        "save_settings" => out(save_settings(arg(&args, "settings")?)?),
        "delete_model" => out(delete_model(arg(&args, "id")?, arg(&args, "confirmed")?).await?),
        "check_basalt_update" => out(check_basalt_update(app.clone()).await?),
        "update_basalt" => out(update_basalt(app.clone(), arg(&args, "allowUntested")?).await?),
        "rollback_basalt" => out(rollback_basalt(app.clone()).await?),
        "list_devices" => out(services.remote_host.list_devices()),
        "remove_device" => out(services
            .remote_host
            .remove_device(&arg::<String>(&args, "id")?)?),
        "start_bench" => out(start_bench(
            app.clone(),
            app.state::<AppState>(),
            app.state::<Services>(),
            arg(&args, "submitter")?,
            arg(&args, "modelId")?,
        )
        .await?),
        "cancel_bench" => out(cancel_bench()?),
        "get_server_status" => out(state.server.status()),
        "get_server_log" => out(state
            .server
            .log_tail(arg::<Option<usize>>(&args, "lines")?.unwrap_or(200))),
        "start_server" => {
            out(start_server_impl(&state, arg(&args, "modelId")?, state.started_by_os).await?)
        }
        "stop_server" => out(state.server.stop_server().await?),
        "get_metrics" => out(get_metrics_impl(&state).await?),
        "list_local_models" => out(local_models(&current_locations()?).await?),
        "get_catalog" => out(load_catalog(&current_locations()?).await?),
        // P39: a paired device's model picker reads which models the PC keeps ready (it never changes them).
        "get_router" => out(onyx_core::router::load_router(&dir)),
        "get_settings" => out(autoconfig::load_settings(&dir)?),
        "get_memory_advice" => out(memory_advice_impl(&state).await?),
        "get_power_settings" => out(power::load_power(&dir)?),
        "get_hardware_report" => out(hardware_now().await?),
        // A paired device may download a model to this PC (plan P14 done check).
        "start_download" => out(start_download(
            app.state::<AppState>(),
            arg(&args, "modelId")?,
            arg(&args, "packFile")?,
        )
        .await?),
        "pause_download" => out(pause_download(app.state::<AppState>(), arg(&args, "id")?)?),
        "cancel_download" => out(cancel_download(app.state::<AppState>(), arg(&args, "id")?)?),
        "list_downloads" => out(list_downloads(app.state::<AppState>())?),
        "get_fit" => out(get_fit(arg(&args, "modelId")?).await?),
        "get_pack_fits" => out(get_pack_fits(arg(&args, "modelId")?).await?),
        "get_hf_details" => out(get_hf_details(arg(&args, "repo")?).await?),
        "recommend" => out(recommend(arg(&args, "goals")?).await?),
        _ => Err(ApiError {
            code: "unknown-command".into(),
            message: "That isn't available from another device.".into(),
            fix: None,
            ..Default::default()
        }),
    }
}

// ----- chats and projects -----

/// All projects.
#[tauri::command]
pub fn list_projects() -> Result<Vec<Project>, ApiError> {
    Ok(chats::list_projects(&app_dir()?)?)
}

/// Saves a project (an empty id makes a new one).
#[tauri::command]
pub fn save_project(project: Project) -> Result<Project, ApiError> {
    Ok(chats::save_project(&app_dir()?, project)?)
}

/// Deletes a project and its files.
#[tauri::command]
pub fn delete_project(id: String) -> Result<(), ApiError> {
    Ok(chats::delete_project(&app_dir()?, &id)?)
}

/// Adds a file (base64) to a project.
#[tauri::command]
pub fn add_project_file(
    project_id: String,
    name: String,
    data: String,
) -> Result<Project, ApiError> {
    Ok(chats::add_project_file(
        &app_dir()?,
        &project_id,
        &name,
        &data,
    )?)
}

/// Removes a file from a project.
#[tauri::command]
pub fn remove_project_file(project_id: String, name: String) -> Result<Project, ApiError> {
    Ok(chats::remove_project_file(&app_dir()?, &project_id, &name)?)
}

/// All chats, newest first.
#[tauri::command]
pub fn list_chats() -> Result<Vec<ChatSummary>, ApiError> {
    Ok(chats::list_chats(&app_dir()?)?)
}

/// One chat with its messages.
#[tauri::command]
pub fn get_chat(id: String) -> Result<Chat, ApiError> {
    Ok(chats::get_chat(&app_dir()?, &id)?)
}

/// Saves a chat (an empty id makes a new one; changing `model` switches the model for the next message).
#[tauri::command]
pub fn save_chat(chat: Chat) -> Result<Chat, ApiError> {
    Ok(chats::save_chat(&app_dir()?, chat)?)
}

/// Deletes a chat (and forgets its open tool cards and "Always allow" choices).
#[cfg(not(client_only))]
#[tauri::command]
pub fn delete_chat(services: State<'_, Services>, id: String) -> Result<(), ApiError> {
    Ok(services.chats.delete_chat(&id)?)
}

/// Deletes a chat on a device that only shows screens (nothing runs tools here).
#[cfg(client_only)]
#[tauri::command]
pub fn delete_chat(id: String) -> Result<(), ApiError> {
    Ok(chats::delete_chat(&app_dir()?, &id)?)
}

/// Sends a message and streams the answer as `onyx://chat` events; returns the finished answer.
#[tauri::command]
pub async fn send_message(
    app: AppHandle,
    services: State<'_, Services>,
    chat_id: String,
    parts: Vec<IncomingPart>,
    options: Option<ChatOptions>,
) -> Result<Message, ApiError> {
    // A Basalt update waits until this reply is finished.
    onyx_core::update::check_not_updating()?;
    let _reply = onyx_core::update::ReplyGuard::begin();
    Ok(services
        .chats
        .send_message(
            &chat_id,
            parts,
            options.unwrap_or_default(),
            crate::events::chat_emitter(app),
        )
        .await?)
}

/// **Compare (P36).** Sends a message to the chat's model and to `other`; both answers are kept as branches.
/// Progress arrives as `onyx://chat` events marked with `side` 0 or 1.
#[tauri::command]
pub async fn compare_message(
    app: AppHandle,
    services: State<'_, Services>,
    chat_id: String,
    parts: Vec<IncomingPart>,
    other: onyx_core::chats::ModelRef,
    options: Option<ChatOptions>,
) -> Result<onyx_core::chats::CompareOutcome, ApiError> {
    onyx_core::update::check_not_updating()?;
    let _reply = onyx_core::update::ReplyGuard::begin();
    Ok(services
        .chats
        .compare_message(
            &chat_id,
            parts,
            other,
            options.unwrap_or_default(),
            crate::events::chat_emitter(app),
        )
        .await?)
}

#[cfg(not(client_only))]
/// Answers the card for a tool the AI wants to use ("Allow once", "Always allow for this chat", "Don't allow").
#[tauri::command]
pub fn answer_tool_call(
    services: State<'_, Services>,
    chat_id: String,
    call_id: String,
    decision: onyx_core::tools::Decision,
    runner: Option<String>,
) -> Result<(), ApiError> {
    Ok(services
        .chats
        .answer_tool_call_from(&chat_id, &call_id, decision, runner.as_deref())?)
}

#[cfg(not(client_only))]
/// The tool cards of a chat that are waiting for an answer (shown again when a screen loads the chat).
#[tauri::command]
pub fn pending_tool_calls(
    services: State<'_, Services>,
    chat_id: String,
) -> Vec<onyx_core::tools::ToolEvent> {
    services.chats.pending_tool_calls(&chat_id)
}

#[cfg(not(client_only))]
/// The screen's result for Python code it was asked to run (`onyx://sandbox-run`).
#[tauri::command]
pub fn sandbox_result(
    services: State<'_, Services>,
    chat_id: String,
    call_id: String,
    runner: String,
    result: onyx_core::sandbox::SandboxResult,
) -> Result<(), ApiError> {
    Ok(services.chats.sandbox().complete(&chat_id, &call_id, &runner, result)?)
}

#[cfg(not(client_only))]
/// The files of the folder picked for this chat, for a Python run that is waiting (read-only, links skipped).
#[tauri::command]
pub async fn sandbox_input_files(
    services: State<'_, Services>,
    chat_id: String,
    call_id: String,
    runner: String,
) -> Result<Vec<onyx_core::sandbox::SandboxFile>, ApiError> {
    let sandbox = services.chats.sandbox().clone();
    tokio::task::spawn_blocking(move || sandbox.input_files(&chat_id, &call_id, &runner))
        .await
        .map_err(|_| OnyxError::Invalid("Reading the folder stopped unexpectedly.".into()))?
        .map_err(Into::into)
}

#[cfg(not(client_only))]
/// The folder Python may read in this chat, if one was picked.
#[tauri::command]
pub fn get_sandbox_folder(
    services: State<'_, Services>,
    chat_id: String,
) -> Result<Option<onyx_core::sandbox::SandboxFolderInfo>, ApiError> {
    Ok(services.chats.sandbox().folder(&chat_id)?)
}

#[cfg(not(client_only))]
/// Picks (or with null, clears) the folder Python may read in this chat. PC only.
#[tauri::command]
pub fn set_sandbox_folder(
    services: State<'_, Services>,
    chat_id: String,
    path: Option<String>,
) -> Result<Option<onyx_core::sandbox::SandboxFolderInfo>, ApiError> {
    Ok(services.chats.sandbox().set_folder(&chat_id, path.as_deref())?)
}

#[cfg(not(client_only))]
/// What the AI may use (Settings > Tools). Everything is off until turned on.
#[tauri::command]
pub fn get_tool_settings() -> Result<onyx_core::tools::ToolSettings, ApiError> {
    Ok(onyx_core::tools::load_tool_settings(&app_dir()?)?)
}

#[cfg(not(client_only))]
/// Saves Settings > Tools. Only this PC can do this (a paired device cannot add folders).
#[tauri::command]
pub fn save_tool_settings(
    settings: onyx_core::tools::ToolSettings,
) -> Result<onyx_core::tools::ToolSettings, ApiError> {
    Ok(onyx_core::tools::save_tool_settings(&app_dir()?, settings)?)
}

#[cfg(not(client_only))]
/// The answer format (Settings > Advanced). A paired device can read it; only this PC changes it.
#[tauri::command]
pub fn get_answer_format() -> Result<onyx_core::answer_format::AnswerFormat, ApiError> {
    Ok(onyx_core::answer_format::load(&app_dir()?)?)
}

#[cfg(not(client_only))]
/// Saves the answer format. A schema must be a valid JSON Schema.
#[tauri::command]
pub fn save_answer_format(
    format: onyx_core::answer_format::AnswerFormat,
) -> Result<onyx_core::answer_format::AnswerFormat, ApiError> {
    Ok(onyx_core::answer_format::save(&app_dir()?, format)?)
}

// ---- P34: MCP connections. Managing them is for this PC only; a phone uses them through the chat. ----

#[cfg(not(client_only))]
/// How many MCP connections and tools are on offer (a paired device may read this).
#[tauri::command]
pub fn get_mcp_summary(services: State<'_, Services>) -> onyx_core::mcp::McpSummary {
    services.chats.mcp().summary()
}

#[cfg(not(client_only))]
/// The saved MCP connections, with their tools and the exact command each one runs.
#[tauri::command]
pub async fn list_mcp_servers(
    services: State<'_, Services>,
) -> Result<Vec<onyx_core::mcp::McpServer>, ApiError> {
    Ok(services.chats.mcp().list().await?)
}

#[cfg(not(client_only))]
/// Adds a connection (it is not started). The command must be the one the person was shown.
#[tauri::command]
pub async fn add_mcp_server(
    services: State<'_, Services>,
    server: onyx_core::mcp::NewMcpServer,
) -> Result<onyx_core::mcp::McpServer, ApiError> {
    Ok(services.chats.mcp().add(server).await?)
}

#[cfg(not(client_only))]
/// Removes a connection and its saved secrets.
#[tauri::command]
pub async fn remove_mcp_server(services: State<'_, Services>, id: String) -> Result<(), ApiError> {
    Ok(services.chats.mcp().remove(&id).await?)
}

#[cfg(not(client_only))]
/// Turns a connection on or off.
#[tauri::command]
pub async fn set_mcp_enabled(
    services: State<'_, Services>,
    id: String,
    enabled: bool,
) -> Result<(), ApiError> {
    Ok(services.chats.mcp().set_enabled(&id, enabled).await?)
}

#[cfg(not(client_only))]
/// Turns a connection back on after the person saw its full command again (it was changed outside the app).
#[tauri::command]
pub async fn confirm_mcp_server(
    services: State<'_, Services>,
    id: String,
    confirmed: String,
) -> Result<(), ApiError> {
    Ok(services.chats.mcp().confirm_changed(&id, &confirmed).await?)
}

#[cfg(not(client_only))]
/// "Ask every time" or "Allow without asking" for one tool of a connection.
#[tauri::command]
pub fn set_mcp_tool_policy(
    services: State<'_, Services>,
    id: String,
    tool: String,
    allow_without_asking: bool,
) -> Result<(), ApiError> {
    Ok(services.chats.mcp().set_tool_policy(&id, &tool, allow_without_asking)?)
}

#[cfg(not(client_only))]
/// "Check connection": starts it once, saves its tool list, stops it again.
#[tauri::command]
pub async fn check_mcp_server(
    services: State<'_, Services>,
    id: String,
) -> Result<onyx_core::mcp::McpServer, ApiError> {
    Ok(services.chats.mcp().check(&id).await?)
}

#[cfg(not(client_only))]
/// Reads an `mcp.json` and shows what each entry would run. Adds nothing.
#[tauri::command]
pub fn preview_mcp_import(content: String) -> Result<Vec<onyx_core::mcp::ImportCandidate>, ApiError> {
    Ok(onyx_core::mcp::parse_mcp_json(&content)?)
}

#[cfg(not(client_only))]
async fn connect_facts(state: &AppState) -> Result<(Option<u16>, Option<String>, bool), ApiError> {
    let status = state.server.status();
    let running = matches!(
        status.state,
        server::ServerState::Running | server::ServerState::External | server::ServerState::Asleep
    );
    let port = status.port.filter(|_| running);
    let needs_key = remote::get_sharing(&app_dir()?)?;
    // The name other tools must use is the one the server lists.
    let mut model = status.model.filter(|_| running);
    if let Some(p) = port {
        let key = KeyringStore.get(BASALT_KEY_ACCOUNT).unwrap_or_default();
        let local = onyx_core::providers::openai::Local::new(&format!("http://127.0.0.1:{p}"));
        if let Ok(Ok(list)) = tokio::time::timeout(
            std::time::Duration::from_secs(3),
            onyx_core::providers::Provider::list_models(&local, &key),
        )
        .await
        {
            if let Some(first) = list.into_iter().next() {
                model = Some(first.id);
            }
        }
    }
    Ok((port, model, needs_key))
}

#[cfg(not(client_only))]
/// The address, model name and one card per coding app (Settings > Connect an app).
#[tauri::command]
pub async fn get_connect_info(state: State<'_, AppState>) -> Result<onyx_core::connect::ConnectInfo, ApiError> {
    let (port, model, needs_key) = connect_facts(&state).await?;
    Ok(onyx_core::connect::info(port, model.as_deref(), needs_key))
}

#[cfg(not(client_only))]
/// "Write it for me": saves an app's settings file. An existing file is only replaced when `replace` is true,
/// and a copy is saved beside it first.
#[tauri::command]
pub async fn write_connect_config(
    state: State<'_, AppState>,
    app_id: String,
    replace: bool,
) -> Result<onyx_core::connect::WriteOutcome, ApiError> {
    let (port, model, needs_key) = connect_facts(&state).await?;
    Ok(onyx_core::connect::write_config(&app_id, port, model.as_deref(), needs_key, replace)?)
}

/// Stops the answer being written (what is written so far is kept).
#[tauri::command]
pub fn stop_generation(services: State<'_, Services>, chat_id: String) -> Result<(), ApiError> {
    services.chats.stop_generation(&chat_id);
    Ok(())
}

// ----- P31: branches, search, export -----

/// Edits one of your messages: the new wording starts a new branch and the answer is written again.
#[tauri::command]
pub async fn edit_message(
    app: AppHandle,
    services: State<'_, Services>,
    chat_id: String,
    message_id: String,
    text: String,
    options: Option<ChatOptions>,
) -> Result<Message, ApiError> {
    onyx_core::update::check_not_updating()?;
    let _reply = onyx_core::update::ReplyGuard::begin();
    Ok(services
        .chats
        .edit_message(
            &chat_id,
            &message_id,
            &text,
            options.unwrap_or_default(),
            crate::events::chat_emitter(app),
        )
        .await?)
}

/// Writes another answer to the same question (a new alternative at that spot).
#[tauri::command]
pub async fn regenerate_message(
    app: AppHandle,
    services: State<'_, Services>,
    chat_id: String,
    message_id: String,
    options: Option<ChatOptions>,
) -> Result<Message, ApiError> {
    onyx_core::update::check_not_updating()?;
    let _reply = onyx_core::update::ReplyGuard::begin();
    Ok(services
        .chats
        .regenerate(
            &chat_id,
            &message_id,
            options.unwrap_or_default(),
            crate::events::chat_emitter(app),
        )
        .await?)
}

/// Shows another branch of a chat (the one containing the given message). Nothing is deleted.
#[tauri::command]
pub fn select_branch(chat_id: String, message_id: String) -> Result<Chat, ApiError> {
    Ok(chats::select_branch(&app_dir()?, &chat_id, &message_id)?)
}

/// Searches every chat on this computer.
#[tauri::command]
pub fn search_chats(query: String, limit: Option<usize>) -> Result<Vec<SearchHit>, ApiError> {
    Ok(search::search_chats(
        &app_dir()?,
        &query,
        limit.unwrap_or(50).min(200),
    )?)
}

/// A chat as a Markdown file or a print-friendly page (for the PDF).
#[tauri::command]
pub fn export_chat(chat_id: String, format: ExportFormat) -> Result<ExportedChat, ApiError> {
    Ok(chats::export_chat(&app_dir()?, &chat_id, format)?)
}

#[cfg(not(client_only))]
/// Asks where to save an exported file and writes it there; returns the saved path, or null when cancelled.
/// (Phones share the file with the system share sheet from the screen instead.)
#[tauri::command]
pub async fn save_export_file(
    app: AppHandle,
    file_name: String,
    content: String,
) -> Result<Option<String>, ApiError> {
    use tauri_plugin_dialog::DialogExt;
    let name = chats::safe_name(&file_name);
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_file_name(name)
        .save_file(move |path| {
            let _ = tx.send(path.and_then(|p| p.into_path().ok()));
        });
    let Some(path) = rx.await.unwrap_or(None) else {
        return Ok(None);
    };
    std::fs::write(&path, content.as_bytes()).map_err(OnyxError::from)?;
    Ok(Some(path.display().to_string()))
}

// ----- P32: saved instructions -----

/// All saved instructions.
#[tauri::command]
pub fn list_instructions() -> Result<Vec<Instruction>, ApiError> {
    Ok(instructions::list(&app_dir()?)?)
}

/// Saves an instruction (an empty id makes a new one).
#[tauri::command]
pub fn save_instruction(instruction: Instruction) -> Result<Instruction, ApiError> {
    Ok(instructions::save(&app_dir()?, instruction)?)
}

/// Deletes an instruction.
#[tauri::command]
pub fn delete_instruction(id: String) -> Result<(), ApiError> {
    Ok(instructions::delete(&app_dir()?, &id)?)
}

/// Makes a copy of an instruction.
#[tauri::command]
pub fn duplicate_instruction(id: String) -> Result<Instruction, ApiError> {
    Ok(instructions::duplicate(&app_dir()?, &id)?)
}

/// One instruction as a shareable `.onyx-instructions.json` file.
#[tauri::command]
pub fn export_instruction(id: String) -> Result<InstructionExport, ApiError> {
    Ok(instructions::export(&app_dir()?, &id)?)
}

/// Adds the instructions in a shared file (checked first; nothing in it is run).
#[tauri::command]
pub fn import_instructions(content: String) -> Result<Vec<Instruction>, ApiError> {
    Ok(instructions::import(&app_dir()?, &content)?)
}

// ----- cloud providers -----

/// The connected cloud providers (never with their keys).
#[tauri::command]
pub fn list_providers(services: State<'_, Services>) -> Result<Vec<ProviderConnection>, ApiError> {
    Ok(services.providers.list_providers()?)
}

/// Checks a key with the provider, then keeps it in the secure store. `base_url` is only used for `compat`.
#[tauri::command]
pub async fn connect_provider(
    services: State<'_, Services>,
    kind: ProviderKind,
    label: Option<String>,
    base_url: Option<String>,
    key: String,
) -> Result<ProviderConnection, ApiError> {
    let base = if kind == ProviderKind::Compat {
        base_url
    } else {
        None
    };
    Ok(services
        .providers
        .connect_provider(kind, label.as_deref().unwrap_or(""), base.as_deref(), &key)
        .await?)
}

/// Forgets a provider and deletes its key.
#[tauri::command]
pub fn disconnect_provider(services: State<'_, Services>, id: String) -> Result<(), ApiError> {
    Ok(services.providers.disconnect_provider(&id)?)
}

/// The models of a connected provider (all paid, all send data off this PC).
#[tauri::command]
pub async fn list_cloud_models(
    services: State<'_, Services>,
    provider_id: String,
) -> Result<Vec<CloudModel>, ApiError> {
    Ok(services.providers.list_cloud_models(&provider_id).await?)
}

// ---- P44: pictures from cloud models (paid; the screen shows the cost first) ----

/// One file of a chat (a picture a cloud model made), to show or save.
#[tauri::command]
pub fn read_attachment(chat_id: String, file: String) -> Result<onyx_core::chats::AttachmentData, ApiError> {
    Ok(chats::read_attachment(&app_dir()?, &chat_id, &file)?)
}

#[cfg(not(client_only))]
/// Asks where to save a picture and writes it there (`data` is base64); returns the saved path, or null when
/// cancelled. Phones share the picture with the system share sheet from the screen instead.
#[tauri::command]
pub async fn save_binary_file(app: AppHandle, file_name: String, data: String) -> Result<Option<String>, ApiError> {
    use base64::Engine;
    use tauri_plugin_dialog::DialogExt;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data.trim())
        .map_err(|_| OnyxError::Invalid("That picture couldn't be read.".into()))?;
    let name = chats::safe_name(&file_name);
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog().file().set_file_name(name).save_file(move |path| {
        let _ = tx.send(path.and_then(|p| p.into_path().ok()));
    });
    let Some(path) = rx.await.unwrap_or(None) else {
        return Ok(None);
    };
    std::fs::write(&path, bytes).map_err(OnyxError::from)?;
    Ok(Some(path.display().to_string()))
}

/// The picture models of the connected cloud providers. Empty when none can make pictures.
#[tauri::command]
pub fn list_image_models(
    services: State<'_, Services>,
) -> Result<Vec<onyx_core::images::ImageModel>, ApiError> {
    Ok(services.providers.list_image_models()?)
}

/// What one picture is expected to cost ("about $0.04"), shown before anything is made.
#[tauri::command]
pub async fn estimate_image_cost(
    services: State<'_, Services>,
    provider_id: String,
    model: String,
) -> Result<String, ApiError> {
    Ok(services.providers.estimate_image(&provider_id, &model).await?)
}

/// Makes a picture from a description (paid, sent to the cloud provider) and adds it to the chat.
#[tauri::command]
pub async fn make_picture(
    services: State<'_, Services>,
    chat_id: String,
    prompt: String,
    provider_id: String,
    model: String,
) -> Result<Message, ApiError> {
    Ok(services
        .chats
        .make_picture(&chat_id, &prompt, &provider_id, &model)
        .await?)
}

// ---- P43: speaking instead of typing. Speech is turned into text on this computer; nothing goes to the cloud. ----

#[cfg(not(client_only))]
/// Whether speech can be turned into text here, and whether the speech model is downloaded.
#[tauri::command]
pub fn get_speech_status() -> Result<onyx_core::speech::SpeechStatus, ApiError> {
    Ok(onyx_core::speech::status(&app_dir()?))
}

#[cfg(not(client_only))]
/// Downloads the speech model (about 150 MB) from Hugging Face, checked by its SHA-256. Progress arrives as
/// `onyx://progress` with job `speech`.
#[tauri::command]
pub async fn download_speech_model(app: AppHandle) -> Result<onyx_core::speech::SpeechStatus, ApiError> {
    let dir = app_dir()?;
    let emit = progress_emitter(app);
    onyx_core::speech::download_model(&dir, &emit).await?;
    Ok(onyx_core::speech::status(&dir))
}

#[cfg(not(client_only))]
/// Deletes the speech model to free the space.
#[tauri::command]
pub fn remove_speech_model() -> Result<onyx_core::speech::SpeechStatus, ApiError> {
    let dir = app_dir()?;
    onyx_core::speech::remove_model(&dir)?;
    Ok(onyx_core::speech::status(&dir))
}

#[cfg(not(client_only))]
/// The microphone button was pressed: on Linux, the next microphone request in the next few seconds is allowed
/// (see `mic.rs`). Elsewhere the system asks the person itself, so this does nothing there.
#[tauri::command]
pub fn arm_microphone() {
    crate::mic::arm();
}

#[cfg(not(client_only))]
/// Turns a recording into text on this computer. `pcm` is 16 kHz mono 16-bit samples, base64. The text is only
/// returned: the screen puts it in the message box and never sends it by itself.
#[tauri::command]
pub async fn transcribe_audio(pcm: String, language: Option<String>) -> Result<String, ApiError> {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(pcm.trim())
        .map_err(|_| OnyxError::Invalid("The recording wasn't valid.".into()))?;
    Ok(onyx_core::speech::transcribe(&app_dir()?, bytes, language).await?)
}

// ----- host and client -----

/// A phone is always a client: it never runs the AI itself.
#[cfg(client_only)]
#[tauri::command]
pub async fn get_role() -> Result<Role, ApiError> {
    Ok(Role::Client)
}

/// This computer's role: what the user chose, or what the hardware check suggests.
#[cfg(not(client_only))]
#[tauri::command]
pub async fn get_role() -> Result<Role, ApiError> {
    let dir = app_dir()?;
    let default = hardware_now().await?.role;
    Ok(remote::get_role(&dir, default)?)
}

#[cfg(not(client_only))]
/// Saves the role the user chose.
#[tauri::command]
pub fn set_role(role: Role) -> Result<(), ApiError> {
    Ok(remote::set_role(&app_dir()?, role)?)
}

#[cfg(not(client_only))]
fn sharing_status(app: &AppHandle, restart_ai: bool) -> Result<SharingStatus, ApiError> {
    let services = app.state::<Services>();
    Ok(SharingStatus {
        enabled: remote::get_sharing(&app_dir()?)?,
        port: services.remote_host.address().map(|a| a.port()),
        devices: services.remote_host.device_count(),
        allow_devices_cloud: remote::get_devices_cloud(&app_dir()?)?,
        restart_ai,
    })
}

#[cfg(not(client_only))]
/// Whether other devices may use this PC, and how many are paired.
#[tauri::command]
pub fn get_sharing(app: AppHandle) -> Result<SharingStatus, ApiError> {
    sharing_status(&app, false)
}

#[cfg(not(client_only))]
/// Turns "Let other devices use this PC" on or off.
#[tauri::command]
pub async fn set_sharing(app: AppHandle, enabled: bool) -> Result<SharingStatus, ApiError> {
    host_guard(app.state::<crate::state::HostLock>().0.is_some())?;
    let services = app.state::<Services>();
    let dir = app_dir()?;
    let was = remote::get_sharing(&dir)?;
    if enabled {
        remote::ensure_basalt_key(&KeyringStore)?;
        services.remote_host.start(remote::PORT).await?;
    } else {
        services.remote_host.stop();
    }
    remote::save_sharing(&dir, enabled)?;
    let running = !matches!(
        app.state::<AppState>().server.status().state,
        server::ServerState::Stopped
    );
    sharing_status(&app, was != enabled && running)
}

#[cfg(not(client_only))]
/// Turns "Let paired devices use my cloud models (paid)" on or off.
#[tauri::command]
pub fn set_devices_cloud(app: AppHandle, allowed: bool) -> Result<SharingStatus, ApiError> {
    remote::save_devices_cloud(&app_dir()?, allowed)?;
    sharing_status(&app, false)
}

#[cfg(not(client_only))]
/// Starts the 6-digit pairing code (valid 5 minutes) and shows the certificate fingerprint.
#[tauri::command]
pub fn start_pairing(
    services: State<'_, Services>,
    lock: State<'_, crate::state::HostLock>,
) -> Result<PairingInfo, ApiError> {
    host_guard(lock.0.is_some())?;
    if services.remote_host.address().is_none() {
        return Err(
            OnyxError::Remote("Turn on \"Let other devices use this PC\" first.".into()).into(),
        );
    }
    Ok(services.remote_host.start_pairing()?)
}

/// On a client: pairs with the host at `address` using the code shown there.
#[tauri::command]
pub async fn pair_with_host(
    services: State<'_, Services>,
    address: String,
    code: String,
    device_name: String,
    fingerprint_hint: Option<String>,
) -> Result<PairedHost, ApiError> {
    Ok(services
        .remote_client
        .pair_with_host(&address, &code, &device_name, fingerprint_hint.as_deref())
        .await?)
}

/// On a client: pairs with the PC named in a scanned QR code (`onyx://pair?…`). The code inside it is used
/// only to make the proof; the host must show exactly the certificate fingerprint the QR code carries.
#[tauri::command]
pub async fn pair_with_qr(
    services: State<'_, Services>,
    text: String,
    device_name: String,
) -> Result<PairedHost, ApiError> {
    Ok(services
        .remote_client
        .pair_with_link(&text, &device_name)
        .await?)
}

/// On a client: the host this device is paired with.
#[tauri::command]
pub fn get_paired_host(services: State<'_, Services>) -> Result<Option<PairedHost>, ApiError> {
    Ok(services.remote_client.get_paired_host()?)
}

/// On a client: forgets the host.
#[tauri::command]
pub fn forget_host(services: State<'_, Services>) -> Result<(), ApiError> {
    Ok(services.remote_client.forget_host()?)
}

#[cfg(not(client_only))]
/// On the host: the paired devices.
#[tauri::command]
pub fn list_devices(services: State<'_, Services>) -> Result<Vec<DeviceInfo>, ApiError> {
    Ok(services.remote_host.list_devices())
}

#[cfg(not(client_only))]
/// On the host: unpairs a device at once.
#[tauri::command]
pub fn remove_device(
    services: State<'_, Services>,
    lock: State<'_, crate::state::HostLock>,
    id: String,
) -> Result<(), ApiError> {
    host_guard(lock.0.is_some())?;
    Ok(services.remote_host.remove_device(&id)?)
}

#[cfg(not(client_only))]
/// The plain answer in a window that opened while server mode (`onyx-studio --server`) hosts this PC.
pub fn server_mode_elsewhere() -> ApiError {
    ApiError {
        code: "server-mode-running".into(),
        message: "Onyx Studio is already running in server mode on this PC (with no window). Sharing and paired devices are managed by that copy, not by this window.".into(),
        fix: Some("Use the onyx command in a terminal (for example onyx devices list, or onyx pair), or stop server mode and open Onyx Studio again.".into()),
        ..Default::default()
    }
}

#[cfg(not(client_only))]
/// Sharing and the device list belong to the one host of this data folder. A window that isn't it (server mode
/// holds the lock) must not change them: its copy of the list is not the one in use, so a removed device would
/// still get in and could even be written back.
fn host_guard(is_host: bool) -> Result<(), ApiError> {
    if is_host {
        Ok(())
    } else {
        Err(server_mode_elsewhere())
    }
}

#[cfg(not(client_only))]
/// Whether server mode, not this window, is the host for this PC (the Devices page shows a notice).
#[tauri::command]
pub fn get_host_elsewhere(lock: State<'_, crate::state::HostLock>) -> bool {
    lock.0.is_none()
}

#[cfg(not(client_only))]
/// On the host: lets a paired device manage this PC ("Can manage this PC"), or takes that away. Only this PC
/// can do this; no command a device can send reaches it.
#[tauri::command]
pub fn set_device_manage(
    services: State<'_, Services>,
    lock: State<'_, crate::state::HostLock>,
    id: String,
    can_manage: bool,
) -> Result<(), ApiError> {
    host_guard(lock.0.is_some())?;
    Ok(services.remote_host.set_device_manage(&id, can_manage)?)
}

#[cfg(not(client_only))]
fn this_program() -> Result<PathBuf, ApiError> {
    Ok(std::env::current_exe().map_err(OnyxError::from)?)
}

#[cfg(not(client_only))]
/// Settings > Advanced: start with no window when this person signs in (Windows and Linux).
#[tauri::command]
pub fn get_server_autostart() -> onyx_core::oshooks::OsSwitch {
    onyx_core::oshooks::server_autostart_status()
}

#[cfg(not(client_only))]
/// Turns "start at sign-in without a window" on or off, for this person only (no administrator rights).
#[tauri::command]
pub fn set_server_autostart(
    app: AppHandle,
    enabled: bool,
) -> Result<onyx_core::oshooks::OsSwitch, ApiError> {
    let switch = onyx_core::oshooks::set_server_autostart(enabled, &this_program()?)?;
    // "Start with the computer" (tray) and this exclude each other: turning this on turns that off.
    if enabled && switch.enabled {
        let dir = current_locations()?.app;
        let (next, changed) = power::for_windowless_start(&power::load_power(&dir)?);
        if changed {
            power::save_power(&dir, &next)?;
            crate::power_os::apply_autostart(&app, false);
        }
    }
    Ok(switch)
}

#[cfg(not(client_only))]
/// Settings > Advanced: whether the `onyx` command is on this person's PATH.
#[tauri::command]
pub fn get_onyx_command() -> Result<onyx_core::oshooks::OsSwitch, ApiError> {
    Ok(onyx_core::oshooks::onyx_command_status(&this_program()?))
}

#[cfg(not(client_only))]
/// Adds the `onyx` command to this person's PATH (or removes it). No administrator rights.
#[tauri::command]
pub fn set_onyx_command(enabled: bool) -> Result<onyx_core::oshooks::OsSwitch, ApiError> {
    let switch = onyx_core::oshooks::set_onyx_command(enabled, &this_program()?)?;
    #[cfg(windows)]
    std::thread::spawn(announce_path_change);
    Ok(switch)
}

#[cfg(all(windows, not(client_only)))]
/// Tells Windows the user's PATH changed, so a terminal opened from now on finds `onyx` without signing out.
/// Runs on its own thread: a program that doesn't answer can hold the broadcast up for a couple of seconds.
fn announce_path_change() {
    use windows::core::w;
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
    };
    // SAFETY: a broadcast that passes a static, NUL-terminated name; nothing is written back.
    unsafe {
        let _ = SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(w!("Environment").as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            2000,
            None,
        );
    }
}

/// Looks for hosts on the local network (3 seconds).
#[tauri::command]
pub async fn find_hosts() -> Result<Vec<FoundHost>, ApiError> {
    Ok(remote::find_hosts().await?)
}

/// On a client: runs a command on the paired host (same name and arguments as the local command).
#[tauri::command]
pub async fn remote_call(
    services: State<'_, Services>,
    command: String,
    args: Option<Value>,
) -> Result<Value, ApiError> {
    services
        .remote_client
        .call(&command, args.unwrap_or(Value::Null))
        .await
}

/// On a client: starts (or stops) passing the host's events to the screens under their usual names.
#[tauri::command]
pub fn remote_events(
    app: AppHandle,
    services: State<'_, Services>,
    enabled: bool,
) -> Result<(), ApiError> {
    let mut slot = services.forwarder.lock().unwrap();
    if let Some(old) = slot.take() {
        old.cancel();
    }
    if !enabled {
        return Ok(());
    }
    let token = CancellationToken::new();
    *slot = Some(token.clone());
    let client = services.remote_client.clone();
    tauri::async_runtime::spawn(async move {
        while !token.is_cancelled() {
            let a = app.clone();
            let _ = client
                .stream_events(&token, move |e| {
                    // Only the app's own event names are passed on; a host can't make up others.
                    if e.name.starts_with("onyx://") {
                        let _ = tauri::Emitter::emit(&a, &e.name, e.payload);
                    }
                })
                .await;
            tokio::select! {
                _ = token.cancelled() => {}
                _ = tokio::time::sleep(std::time::Duration::from_secs(3)) => {}
            }
        }
    });
    Ok(())
}

// ----- P20: "Test my speed" -----

#[cfg(not(client_only))]
/// Runs the fixed speed test on the local model and keeps the result (last five). Local only.
#[tauri::command]
pub async fn run_speed_test(
    state: State<'_, AppState>,
    services: State<'_, Services>,
) -> Result<onyx_core::speedtest::SpeedResult, ApiError> {
    let status = state.server.status();
    if status.state != server::ServerState::Running {
        return Err(OnyxError::Invalid("Start your AI first, then test its speed.".into()).into());
    }
    if services.chats.is_generating() {
        return Err(OnyxError::Invalid(
            "Wait for the reply that is being written to finish, then test.".into(),
        )
        .into());
    }
    let app = app_dir()?;
    let preset = autoconfig::preset_name_for(&autoconfig::load_settings(&app)?);
    let base = format!("http://127.0.0.1:{}", status.port.unwrap_or(8080));
    let key = KeyringStore.get(BASALT_KEY_ACCOUNT).unwrap_or_default();
    // The server picks its own model name; the screens name the model the way the model list does.
    let mut result =
        onyx_core::speedtest::run_speed_test(&base, &key, "", &preset, &CancellationToken::new())
            .await?;
    if let Some(shown) = status.model.clone() {
        result.model = shown;
    }
    onyx_core::speedtest::record_result(&app, result.clone())?;
    Ok(result)
}

#[cfg(not(client_only))]
/// The last five speed tests, newest first.
#[tauri::command]
pub fn get_speed_history() -> Result<Vec<onyx_core::speedtest::SpeedResult>, ApiError> {
    Ok(onyx_core::speedtest::load_history(&app_dir()?)?)
}

// ---------- P29: use the Basalt and models already on this PC ----------

#[cfg(not(client_only))]
static SCAN_CANCEL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(not(client_only))]
/// Looks (never runs anything) for a Basalt and for model packs already on this PC. Bounded to about 2 seconds.
#[tauri::command]
pub async fn scan_existing(
    extra: Option<Vec<String>>,
) -> Result<onyx_core::discover::ScanResult, ApiError> {
    use onyx_core::discover;
    let loc = current_locations()?;
    let catalog = load_catalog(&loc).await.unwrap_or_default();
    SCAN_CANCEL.store(false, std::sync::atomic::Ordering::SeqCst);
    blocking(move || {
        let drives = hardware::list_drives()
            .into_iter()
            .map(|d| PathBuf::from(d.mount))
            .collect();
        let extra = extra
            .unwrap_or_default()
            .into_iter()
            .map(PathBuf::from)
            .collect();
        let env = discover::ScanEnv::from_system(drives, &loc, extra);
        discover::scan_existing(
            &env,
            &catalog,
            &discover::ScanLimits {
                budget: discover::SCAN_BUDGET,
                cancel: &SCAN_CANCEL,
            },
        )
    })
    .await
}

#[cfg(not(client_only))]
/// Stops a scan that is running.
#[tauri::command]
pub fn cancel_scan() {
    SCAN_CANCEL.store(true, std::sync::atomic::Ordering::SeqCst);
}

#[cfg(not(client_only))]
/// Does the folder the person chose already hold a Basalt Onyx Studio could use? Runs nothing.
#[tauri::command]
pub fn inspect_engine_folder(
    folder: String,
) -> Result<Option<onyx_core::discover::BasaltCandidate>, ApiError> {
    Ok(onyx_core::discover::inspect_folder(
        &PathBuf::from(folder),
        &current_locations()?,
    ))
}

#[cfg(not(client_only))]
/// "Use it": runs that Basalt's `--version` and health check and, if it fits, uses it as it is.
#[tauri::command]
pub async fn adopt_basalt(path: String) -> Result<onyx_core::discover::AdoptOutcome, ApiError> {
    let loc = current_locations()?;
    Ok(onyx_core::discover::adopt_basalt(
        &loc,
        &PathBuf::from(path),
        &onyx_core::discover::RealProbe,
    )
    .await?)
}

#[cfg(not(client_only))]
struct LivePreparer {
    app: PathBuf,
    emit: Box<dyn Fn(onyx_core::Progress) + Send + Sync>,
}

#[cfg(not(client_only))]
#[async_trait::async_trait]
impl onyx_core::discover::RuntimePreparer for LivePreparer {
    async fn prepare(&self, dir: &std::path::Path) -> onyx_core::Result<()> {
        let log = runtime::SetupLog::open(&self.app)?;
        log.line(&format!(
            "adopt: adding missing parts to {} (the user said yes)",
            dir.display()
        ));
        let uv = match runtime::find_uv(bundled_uv().as_deref(), &self.app) {
            Some(p) => p,
            None => runtime::install_uv(&self.app, &*self.emit).await?,
        };
        runtime::setup_python(dir, &uv, &log, &*self.emit).await?;
        runtime::setup_cublas(dir, &uv, &log, &*self.emit).await
    }
}

#[cfg(not(client_only))]
/// "Add them": adds the missing Python and cuBLAS into the person's own Basalt folder. `consent` must be true.
#[tauri::command]
pub async fn repair_adopted_basalt(
    app: AppHandle,
    path: String,
    consent: bool,
) -> Result<onyx_core::discover::AdoptOutcome, ApiError> {
    let _slot = UpdateSlot::take()?;
    let loc = current_locations()?;
    let prep = LivePreparer {
        app: loc.app.clone(),
        emit: Box::new(progress_emitter(app.clone())),
    };
    let host = LiveUpdateHost { app: app.clone() };
    let emit = progress_emitter(app);
    let opts = onyx_core::update::ApplyOptions::default();
    let sw = onyx_core::discover::Switcher {
        host: &host,
        opts: &opts,
        progress: &emit,
    };
    Ok(onyx_core::discover::repair_adopted(
        &loc,
        &PathBuf::from(path),
        consent,
        &onyx_core::discover::RealProbe,
        &prep,
        Some(&sw),
    )
    .await?)
}

#[cfg(not(client_only))]
/// Model packs in a folder the person chose (not yet added).
#[tauri::command]
pub async fn scan_models_folder(
    folder: String,
) -> Result<Vec<onyx_core::discover::FoundModel>, ApiError> {
    let loc = current_locations()?;
    let catalog = load_catalog(&loc).await.unwrap_or_default();
    blocking(move || {
        onyx_core::discover::scan_models_folder(&PathBuf::from(folder), &catalog, &loc.app)
    })
    .await
}

#[cfg(not(client_only))]
/// "Add them": uses the packs where they are (nothing is copied or moved). `ids` limits which ones.
#[tauri::command]
pub async fn adopt_models(
    folder: String,
    ids: Option<Vec<String>>,
) -> Result<Vec<onyx_core::discover::AdoptedModel>, ApiError> {
    let loc = current_locations()?;
    let catalog = load_catalog(&loc).await.unwrap_or_default();
    blocking(move || {
        onyx_core::discover::adopt_models_in(
            &loc.app,
            &PathBuf::from(folder),
            ids.as_deref(),
            &catalog,
        )
    })
    .await?
    .map_err(Into::into)
}

#[cfg(not(client_only))]
/// Checks an added model against the official pack in the background. Null when the catalog has no checksum for it.
#[tauri::command]
pub async fn check_official_model(id: String) -> Result<Option<bool>, ApiError> {
    let loc = current_locations()?;
    let catalog = load_catalog(&loc).await.unwrap_or_default();
    blocking(move || {
        onyx_core::discover::check_official(
            &loc.app,
            &id,
            &catalog,
            &std::sync::atomic::AtomicBool::new(false),
        )
    })
    .await?
    .map_err(Into::into)
}

// ---------- P28: model details and speed sharing ----------

#[cfg(not(client_only))]
static FIT_CACHE: std::sync::LazyLock<recommend::FitCache> =
    std::sync::LazyLock::new(recommend::FitCache::default);

#[cfg(not(client_only))]
/// Measures downloaded versions with Basalt's memory planner; the others are estimated by `recommend::pack_fits`.
struct InstalledPlanner {
    basalt: Option<(PathBuf, Vec<(String, String)>)>,
    local: Vec<LocalModel>,
    kv: &'static str,
    ctx: u64,
    hw: HardwareReport,
    models: PathBuf,
}

#[cfg(not(client_only))]
#[async_trait::async_trait]
impl recommend::PackPlanner for InstalledPlanner {
    async fn measure(&self, pack: &onyx_core::catalog::Pack) -> Option<Fit> {
        let (dir, env) = self.basalt.as_ref()?;
        let local = self.local.iter().find(|l| l.file == pack.file)?;
        recommend::measure_downloaded(dir, &local.path, self.kv, self.ctx, &self.hw, Some(&self.models), env).await
    }
    fn state_key(&self, pack: &onyx_core::catalog::Pack) -> String {
        if self.local.iter().any(|l| l.file == pack.file) {
            "downloaded".into()
        } else {
            String::new()
        }
    }
}

#[cfg(not(client_only))]
/// Every version of a model with a green, amber or red fit for this PC (measured when downloaded, else estimated).
/// Answers are remembered, so opening the same model again is instant. The screen shows the list as soon as it
/// has it and never waits on this.
#[tauri::command]
pub async fn get_pack_fits(model_id: String) -> Result<Vec<recommend::PackFit>, ApiError> {
    let loc = current_locations()?;
    let catalog = load_catalog(&loc).await?;
    let model = onyx_core::catalog::find_model(&catalog, &model_id)
        .ok_or_else(|| OnyxError::NotFound("That model isn't in the list.".into()))?;
    let hw = hardware_now().await?;
    let simple = autoconfig::load_settings(&loc.app)?.simple;
    let install = runtime::get_install_status(&loc.basalt);
    // Not measured while a model is loading (see `get_fit`): the estimate answers and isn't remembered.
    let basalt = install
        .path
        .as_ref()
        .filter(|_| !ai_is_loading())
        .map(|p| (p.clone(), runtime::runtime_env(p)));
    let ctx = autoconfig::requested_context(&simple, model.max_context).min(131_072);
    let kv = autoconfig::kv_for(&simple);
    let planner = InstalledPlanner {
        basalt,
        local: local_models(&loc).await.unwrap_or_default(),
        kv,
        ctx,
        hw: hw.clone(),
        models: loc.models.clone(),
    };
    Ok(recommend::pack_fits(model, &hw, &planner, &FIT_CACHE, &format!("{kv}|{ctx}"), Some(&loc.models)).await)
}

#[cfg(not(client_only))]
/// Downloads, likes, licence and the model card of a Hugging Face repository (kept for 24 hours; an older copy
/// when offline; an error when there is nothing, and then the screen shows the catalog text).
#[tauri::command]
pub async fn get_hf_details(repo: String) -> Result<onyx_core::hf::HfDetails, ApiError> {
    let svc = onyx_core::hf::HfService::new(current_locations()?.app, Arc::new(KeyringStore))?;
    Ok(svc.details(&repo).await?)
}

/// Opens a web address in the person's browser. The screens ask "Open this page in your browser?" first.
/// Only `https://` addresses with a host name are opened. Works on computers and phones.
#[tauri::command]
pub fn open_external_url(app: AppHandle, url: String) -> Result<(), ApiError> {
    use tauri_plugin_opener::OpenerExt;
    let ok = url.len() <= 16_384
        && url.starts_with("https://")
        && !url.chars().any(|c| c.is_control() || c.is_whitespace())
        && url
            .trim_start_matches("https://")
            .split(['/', '?', '#'])
            .next()
            .is_some_and(|h| h.contains('.') && !h.contains('@'));
    if !ok {
        return Err(onyx_core::OnyxError::Invalid(
            "Onyx Studio only opens secure web addresses (https).".into(),
        )
        .into());
    }
    app.opener().open_url(url, None::<&str>).map_err(|e| {
        onyx_core::OnyxError::Invalid(format!("The page couldn't be opened: {e}")).into()
    })
}

#[cfg(not(client_only))]
static BENCH_CANCEL: Mutex<Option<CancellationToken>> = Mutex::new(None);

#[cfg(not(client_only))]
/// Share your speed, step 1 (Measure): stops the AI, runs Basalt's community benchmark, starts the AI again.
/// Progress arrives as `onyx://progress` (job `bench`). Basalt's own refusal comes back as `refused`.
#[tauri::command]
pub async fn start_bench(
    app: AppHandle,
    state: State<'_, AppState>,
    services: State<'_, Services>,
    submitter: String,
    model_id: Option<String>,
) -> Result<onyx_core::bench::BenchOutcome, ApiError> {
    use onyx_core::server::ServerState;
    let submitter = onyx_core::bench::validate_submitter(&submitter)?;
    if services.chats.is_generating() {
        return Err(OnyxError::Invalid(
            "Wait for the reply that is being written to finish, then measure.".into(),
        )
        .into());
    }
    let token = CancellationToken::new();
    {
        let mut slot = BENCH_CANCEL.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_some() {
            return Err(
                OnyxError::Invalid("A speed measurement is already running.".into()).into(),
            );
        }
        *slot = Some(token.clone());
    }
    let result = async {
        let loc = current_locations()?;
        let install = runtime::get_install_status(&loc.basalt);
        let basalt_dir = install
            .path
            .clone()
            .ok_or_else(|| OnyxError::NotFound("Basalt isn't installed yet.".into()))?;
        let model = resolve_model(&loc, model_id).await?;
        let emit = progress_emitter(app.clone());
        let was_on = matches!(
            state.server.status().state,
            ServerState::Running | ServerState::Asleep | ServerState::Starting
        );
        let env = runtime::runtime_env(&basalt_dir);
        let host = PausedAi { state: &state, topic: "bench", emit: &emit };
        // The speed result is saved by the measurement itself; a failed stop or restart is reported plainly.
        let outcome = onyx_core::pause::with_ai_paused(&host, was_on, async {
            onyx_core::bench::run_bench(
                &basalt_dir,
                std::path::Path::new(&model.path),
                &submitter,
                &loc.app.join("bench-community"),
                &env,
                &emit,
                &token,
            )
            .await
        })
        .await;
        emit(onyx_core::Progress::new("bench", "done", 0, 0, ""));
        Ok::<_, ApiError>(outcome?)
    }
    .await;
    *BENCH_CANCEL.lock().unwrap_or_else(|e| e.into_inner()) = None;
    result
}

#[cfg(not(client_only))]
/// Stops a running speed measurement (the AI is started again by `start_bench`).
#[tauri::command]
pub fn cancel_bench() -> Result<(), ApiError> {
    if let Some(t) = BENCH_CANCEL
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
    {
        t.cancel();
    }
    Ok(())
}

#[cfg(not(client_only))]
/// Share your speed, steps 2 and 3 (Review and Share): the exact public file and GitHub's new-file link.
#[tauri::command]
pub fn prepare_bench_share(
    entry: onyx_core::bench::BenchEntry,
    notes: String,
) -> Result<onyx_core::bench::BenchShare, ApiError> {
    Ok(onyx_core::bench::build_share(&entry, &notes)?)
}

// ---------- P38: more speed ----------

#[cfg(not(client_only))]
/// What the "More speed" rows in Settings > Advanced need to know.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MoreSpeedInfo {
    pub gpus: hardware::GpuOptions,
    /// The cards and mode now in the settings (`gpu` empty = one card).
    pub gpu: String,
    pub gpu_mode: String,
    pub max_running: u32,
    /// 1 for one person; 2 to 4 when devices are paired or a coding app is connected.
    pub suggested_requests: u32,
    pub paired_devices: usize,
    pub coding_app: bool,
}

#[cfg(not(client_only))]
/// Cards in this PC, the current choices, and how many requests to suggest answering at once.
#[tauri::command]
pub async fn get_more_speed_info(services: State<'_, Services>) -> Result<MoreSpeedInfo, ApiError> {
    let hw = hardware_now().await?;
    let settings = autoconfig::load_settings(&current_locations()?.app)?;
    let paired = services.remote_host.list_devices().len();
    let coding_app = onyx_core::connect::coding_app_connected();
    let (gpu, extra) = autoconfig::gpu_choice(&settings);
    Ok(MoreSpeedInfo {
        gpus: hardware::assess_gpus(&hw.gpus, &hw.os.arch),
        gpu: if gpu == "0" { String::new() } else { gpu },
        gpu_mode: extra.get(1).cloned().unwrap_or_default(),
        max_running: autoconfig::max_running(&settings),
        suggested_requests: onyx_core::plan::suggest_max_running(paired, coding_app),
        paired_devices: paired,
        coding_app,
    })
}

#[cfg(not(client_only))]
struct PlannerSetup {
    basalt_dir: PathBuf,
    env: Vec<(String, String)>,
    model: ConfigModel,
    model_path: PathBuf,
    kv: &'static str,
    ctx: u64,
    user_mmap: Option<bool>,
    settings: Settings,
}

#[cfg(not(client_only))]
impl PlannerSetup {
    async fn load(model_id: Option<String>) -> Result<Self, ApiError> {
        let loc = current_locations()?;
        let settings = autoconfig::load_settings(&loc.app)?;
        let model = resolve_model(&loc, model_id).await?;
        let basalt_dir = runtime::get_install_status(&loc.basalt)
            .path
            .ok_or_else(|| OnyxError::Server("Basalt isn't installed yet. Finish setup first.".into()))?;
        let env = runtime::runtime_env(&basalt_dir);
        let ctx = autoconfig::requested_context(&settings.simple, model.max_context).min(131_072);
        Ok(PlannerSetup {
            basalt_dir,
            env,
            kv: autoconfig::kv_for(&settings.simple),
            ctx,
            user_mmap: autoconfig::user_mmap_choice(&settings),
            model_path: PathBuf::from(&model.path),
            model,
            settings,
        })
    }

    fn plans(&self) -> onyx_core::plan::BasaltPlans<'_> {
        onyx_core::plan::BasaltPlans {
            basalt_dir: &self.basalt_dir,
            model_path: &self.model_path,
            kv: self.kv,
            ctx: self.ctx,
            user_mmap: self.user_mmap,
            env: &self.env,
        }
    }
}

#[cfg(not(client_only))]
/// "Use all graphics cards": each of Basalt's modes (peer, split, pool) checked by the memory planner, with the
/// recommended one marked. Empty when this PC has fewer than two RTX 50-series cards.
#[tauri::command]
pub async fn preview_gpu_modes(model_id: Option<String>) -> Result<Vec<onyx_core::plan::GpuModePreview>, ApiError> {
    let hw = hardware_now().await?;
    let options = hardware::assess_gpus(&hw.gpus, &hw.os.arch);
    if !options.offer {
        return Ok(Vec::new());
    }
    let setup = PlannerSetup::load(model_id).await?;
    let plans = setup.plans();
    Ok(onyx_core::plan::preview_gpu_modes(&plans, &options.gpu, options.cards.iter().filter(|c| c.supported).count()).await)
}

#[cfg(not(client_only))]
/// "Answer several requests at once": the memory it costs, by the planner (1 to 8).
#[tauri::command]
pub async fn preview_max_running(requests: u32, model_id: Option<String>) -> Result<onyx_core::plan::ConcurrencyPreview, ApiError> {
    let setup = PlannerSetup::load(model_id).await?;
    let plans = setup.plans();
    let (gpu, base) = autoconfig::planned_gpu(&setup.settings);
    Ok(onyx_core::plan::preview_max_running(&plans, &gpu, &base, requests).await?)
}

#[cfg(not(client_only))]
/// Stops and starts the AI for a flow that needs the graphics card free (Auto-tune, Share your speed).
struct PausedAi<'a> {
    state: &'a AppState,
    topic: &'static str,
    emit: &'a (dyn Fn(onyx_core::Progress) + Send + Sync),
}

#[cfg(not(client_only))]
#[async_trait::async_trait]
impl onyx_core::pause::AiHost for PausedAi<'_> {
    async fn stop(&self) -> onyx_core::Result<()> {
        self.state.server.stop_server().await
    }
    async fn start(&self) -> onyx_core::Result<()> {
        start_server_impl(self.state, None, false)
            .await
            .map(|_| ())
            .map_err(|e| OnyxError::Server(e.message))
    }
    fn say(&self, step: &str) {
        let msg = if step == "stopping" {
            "Stopping your AI so the graphics card is free…"
        } else {
            "Starting your AI again…"
        };
        (self.emit)(onyx_core::Progress::new(self.topic, step, 0, 0, msg));
    }
}

#[cfg(not(client_only))]
static AUTOTUNE_CANCEL: Mutex<Option<CancellationToken>> = Mutex::new(None);

#[cfg(not(client_only))]
/// Auto-tune: stops the AI, tries a few of Basalt's documented settings with its speed test, starts the AI again
/// with the settings unchanged, and returns what was found (waiting for Keep). Progress is job `autotune`.
#[tauri::command]
pub async fn start_autotune(
    app: AppHandle,
    state: State<'_, AppState>,
    services: State<'_, Services>,
    model_id: Option<String>,
) -> Result<onyx_core::autotune::TuneResult, ApiError> {
    use onyx_core::server::ServerState;
    if services.chats.is_generating() {
        return Err(OnyxError::Invalid("Wait for the reply that is being written to finish, then tune.".into()).into());
    }
    let token = CancellationToken::new();
    {
        let mut slot = AUTOTUNE_CANCEL.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_some() {
            return Err(OnyxError::Invalid("Auto-tune is already running.".into()).into());
        }
        *slot = Some(token.clone());
    }
    let result = async {
        let loc = current_locations()?;
        let setup = PlannerSetup::load(model_id).await?;
        let hw = hardware_now().await?;
        let emit = progress_emitter(app.clone());
        let was_on = matches!(
            state.server.status().state,
            ServerState::Running | ServerState::Asleep | ServerState::Starting
        );
        let host = PausedAi { state: &state, topic: "autotune", emit: &emit };
        let tuned = onyx_core::pause::with_ai_paused(&host, was_on, async {
            let run = async {
            let inputs = ConfigInputs::load(&loc, Some(setup.model.id.clone())).await.map_err(|e| OnyxError::Server(e.message))?;
            let (config, _) = autoconfig::generate_config(&inputs.request(&setup.settings)).await?;
            let entry = config["models"][0].clone();
            let plans = setup.plans();
            let (gpu, extra) = autoconfig::planned_gpu(&setup.settings);
            let arch = onyx_core::plan::PlanSource::plan(&plans, &gpu, &extra).await.map(|p| p.arch).unwrap_or_default();
            // One placement file per model, in Onyx's own folder (the config writer keeps it per model too).
            let profile = autoconfig::expert_profile_path(&loc.app.join(autoconfig::EXPERT_PROFILES_DIR), &setup.model.id);
            std::fs::create_dir_all(profile.parent().unwrap_or(&loc.app)).map_err(OnyxError::from)?;
            let tuner = onyx_core::autotune::BenchTuner {
                basalt_dir: &setup.basalt_dir,
                model_path: &setup.model_path,
                entry: &entry,
                plans: &plans,
                settings: &setup.settings,
                env: &setup.env,
                progress: &emit,
            };
            let result = onyx_core::autotune::run_autotune(
                &loc.app,
                &tuner,
                &setup.settings,
                &setup.model.id,
                &arch,
                hw.cpu.cores,
                Some(&profile),
                &emit,
                &token,
            )
            .await?;
            Ok::<_, OnyxError>(result)
        }
            .await;
            run
        })
        .await
        .map_err(ApiError::from);
        emit(onyx_core::Progress::new("autotune", "done", 0, 0, ""));
        tuned
    }
    .await;
    *AUTOTUNE_CANCEL.lock().unwrap_or_else(|e| e.into_inner()) = None;
    result
}

#[cfg(not(client_only))]
/// Stops Auto-tune. The settings are left exactly as they were and the AI is started again.
#[tauri::command]
pub fn cancel_autotune() -> Result<(), ApiError> {
    if let Some(t) = AUTOTUNE_CANCEL.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        t.cancel();
    }
    Ok(())
}

#[cfg(not(client_only))]
/// The result waiting for Keep, and the last one that was kept (for Undo).
#[tauri::command]
pub fn get_autotune_state() -> Result<onyx_core::autotune::TuneState, ApiError> {
    Ok(onyx_core::autotune::load_state(&app_dir()?)?)
}

#[cfg(not(client_only))]
/// Keep: saves the found settings (the screen then restarts the AI).
#[tauri::command]
pub fn keep_autotune() -> Result<onyx_core::autotune::KeptTune, ApiError> {
    Ok(onyx_core::autotune::keep(&app_dir()?)?)
}

#[cfg(not(client_only))]
/// "Go back to how it was" for a result that was not kept. Nothing had been changed.
#[tauri::command]
pub fn discard_autotune() -> Result<(), ApiError> {
    Ok(onyx_core::autotune::discard(&app_dir()?)?)
}

#[cfg(not(client_only))]
/// Undo a kept Auto-tune: every setting it changed goes back (the screen then restarts the AI).
#[tauri::command]
pub fn undo_autotune() -> Result<onyx_core::autotune::UndoReport, ApiError> {
    Ok(onyx_core::autotune::undo(&app_dir()?)?)
}

// ---------- P37: find and tidy models ----------

#[cfg(not(client_only))]
/// "Search Hugging Face": repositories that hold Basalt model files. Results stay in the list as community uploads.
#[tauri::command]
pub async fn search_hf_models(query: String) -> Result<Vec<catalog::HfSearchResult>, ApiError> {
    Ok(catalog_service(&current_locations()?)?.search_hf(&query).await?)
}

#[cfg(not(client_only))]
/// Whether the one-time community warning was already accepted.
#[tauri::command]
pub fn get_community_warning() -> Result<bool, ApiError> {
    Ok(onyx_core::modelcare::community_warning_accepted(
        &current_locations()?.app,
    ))
}

#[cfg(not(client_only))]
/// Remembers that the community warning was accepted.
#[tauri::command]
pub fn accept_community_warning() -> Result<(), ApiError> {
    Ok(onyx_core::modelcare::accept_community_warning(
        &current_locations()?.app,
    )?)
}

#[cfg(not(client_only))]
fn emit_model_updates(app: &AppHandle, updates: &onyx_core::modelcare::ModelUpdates) {
    use tauri::Emitter;
    let _ = app.emit("onyx://model-updates", updates.clone());
}

#[cfg(not(client_only))]
/// What is known about newer versions of the downloaded models (no network).
#[tauri::command]
pub fn get_model_updates() -> Result<onyx_core::modelcare::ModelUpdates, ApiError> {
    Ok(onyx_core::modelcare::load_updates(&current_locations()?.app))
}

#[cfg(not(client_only))]
async fn check_models_now(app: &AppHandle) -> Result<onyx_core::modelcare::ModelUpdates, ApiError> {
    let loc = current_locations()?;
    let svc = std::sync::Arc::new(catalog_service(&loc)?);
    let found = onyx_core::modelcare::check_for_updates(&loc.app, &loc.models, |repo| {
        let svc = svc.clone();
        async move { svc.fetch_listing(&repo).await.ok() }
    })
    .await;
    emit_model_updates(app, &found);
    Ok(found)
}

#[cfg(not(client_only))]
/// Looks at Hugging Face now for newer versions of the downloaded models (file lists only).
#[tauri::command]
pub async fn check_model_updates(
    app: AppHandle,
) -> Result<onyx_core::modelcare::ModelUpdates, ApiError> {
    check_models_now(&app).await
}

#[cfg(not(client_only))]
/// The daily check, run beside the Basalt update check (same switch, same once-a-day rhythm).
pub(crate) async fn daily_model_check(app: &AppHandle) {
    let Ok(loc) = current_locations() else { return };
    let state = onyx_core::update::get_update_state(&loc);
    if state.auto_check && onyx_core::modelcare::check_due(&loc.app, onyx_core::update::now_secs())
    {
        let _ = check_models_now(app).await;
    }
    finish_ready_updates(app).await;
}

#[cfg(not(client_only))]
static FINISHING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(not(client_only))]
/// Whether the AI is running this model (or keeps it ready), so its files can't be replaced right now.
async fn model_in_use(state: &AppState, loc: &Locations, model_id: &str) -> bool {
    use onyx_core::server::ServerState::*;
    let status = state.server.status();
    if !matches!(status.state, Starting | Running | Asleep | External) {
        return false;
    }
    let router = onyx_core::router::load_router(&loc.app);
    if router.enabled {
        let local = local_models(loc).await.unwrap_or_default();
        if router.models.iter().any(|m| {
            local
                .iter()
                .any(|l| l.id == *m && l.catalog_id.as_deref() == Some(model_id))
        }) {
            return true;
        }
    }
    let alias = status.model.unwrap_or_default().to_lowercase();
    alias.is_empty() || onyx_core::catalog::short_id(model_id).to_lowercase().starts_with(&alias)
}

#[cfg(not(client_only))]
/// Finishes the updates whose files have arrived beside the old copies: checks them, starts them once, swaps.
pub(crate) async fn finish_ready_updates(app: &AppHandle) {
    use std::sync::atomic::Ordering::SeqCst;
    if FINISHING.swap(true, SeqCst) {
        return;
    }
    struct Release;
    impl Drop for Release {
        fn drop(&mut self) {
            FINISHING.store(false, SeqCst);
        }
    }
    let _release = Release;
    let Ok(loc) = current_locations() else { return };
    let state = app.state::<AppState>();
    let waiting: Vec<_> = onyx_core::modelcare::load_updates(&loc.app)
        .updates
        .into_iter()
        .filter(|u| {
            matches!(
                u.status,
                onyx_core::modelcare::UpdateStatus::Downloading
                    | onyx_core::modelcare::UpdateStatus::Testing
            )
        })
        .collect();
    for u in waiting {
        let id = onyx_core::download::update_download_id(&u.repo, &u.new_pack.parts[0].name);
        let done = state
            .downloads
            .list_downloads()
            .iter()
            .any(|d| d.id == id && d.state == onyx_core::download::DownloadState::Done);
        if !done {
            continue;
        }
        let in_use = model_in_use(&state, &loc, &u.model_id).await;
        let Some(basalt_dir) = runtime::get_install_status(&loc.basalt).path else {
            continue;
        };
        let env = runtime::runtime_env(&basalt_dir);
        let simple = autoconfig::load_settings(&loc.app)
            .map(|s| s.simple)
            .unwrap_or_default();
        let kv = autoconfig::kv_for(&simple);
        // The start test: Basalt opens the new file and plans its memory for this PC (the AI you are using is
        // never stopped for it).
        let test = async |file: &std::path::Path| -> onyx_core::Result<()> {
            let plan = onyx_core::plan::run_plan_auto(&basalt_dir, file, kv, 8192, "0", None, &env)
                .await?;
            if plan.verdict == onyx_core::plan::Verdict::No {
                return Err(OnyxError::Server(
                    "It doesn't fit on this PC.".into(),
                ));
            }
            Ok(())
        };
        let result =
            onyx_core::modelcare::finish_update(&loc.app, &loc.models, &u.model_id, in_use, test)
                .await;
        if let Err(e) = result {
            onyx_core::modelcare::mark_failed(&loc.app, &u.model_id, &e.message());
        }
        emit_model_updates(app, &onyx_core::modelcare::load_updates(&loc.app));
    }
}

#[cfg(not(client_only))]
/// "Update" on a model: downloads the new version beside the old one. It is swapped in by itself once it was
/// verified and passed its start test; until then the old copy stays in use.
#[tauri::command]
pub async fn update_model(
    app: AppHandle,
    state: State<'_, AppState>,
    model_id: String,
) -> Result<onyx_core::modelcare::ModelUpdates, ApiError> {
    let loc = current_locations()?;
    let req = onyx_core::modelcare::update_request(&loc.app, &loc.models, &model_id)?;
    state.downloads.start_download(req).await?;
    onyx_core::modelcare::mark_downloading(&loc.app, &model_id);
    let updates = onyx_core::modelcare::load_updates(&loc.app);
    emit_model_updates(&app, &updates);
    // Watch it: when the files have arrived, finish. (A restart is covered by the daily loop.)
    let watcher = app.clone();
    tauri::async_runtime::spawn(async move {
        let st = watcher.state::<AppState>();
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            let active = st.downloads.list_downloads().into_iter().any(|d| {
                d.id.starts_with("update:")
                    && matches!(
                        d.state,
                        onyx_core::download::DownloadState::Queued
                            | onyx_core::download::DownloadState::Downloading
                            | onyx_core::download::DownloadState::Verifying
                    )
            });
            if !active {
                break;
            }
        }
        finish_ready_updates(&watcher).await;
    });
    Ok(updates)
}

#[cfg(not(client_only))]
async fn in_use_ids(state: &AppState, loc: &Locations, local: &[LocalModel]) -> Vec<String> {
    use onyx_core::server::ServerState::*;
    let status = state.server.status();
    let up = matches!(status.state, Starting | Running | Asleep | External);
    let mut ids = Vec::new();
    if !up {
        return ids;
    }
    let alias = status.model.unwrap_or_default().to_lowercase();
    for l in local {
        let by_alias = alias.is_empty()
            || l.catalog_id
                .as_deref()
                .is_some_and(|c| onyx_core::catalog::short_id(c).to_lowercase().starts_with(&alias))
            || l.file.to_lowercase().starts_with(&alias);
        if by_alias {
            ids.push(l.id.clone());
        }
    }
    let router = onyx_core::router::load_router(&loc.app);
    if router.enabled {
        ids.extend(router.models);
    }
    ids
}

#[cfg(not(client_only))]
/// Settings › This computer › Free up space: what can be removed, with sizes and last-used dates.
#[tauri::command]
pub async fn list_cleanup(
    state: State<'_, AppState>,
) -> Result<Vec<onyx_core::modelcare::CleanupItem>, ApiError> {
    let loc = current_locations()?;
    let local = local_models(&loc).await?;
    let catalog = load_catalog(&loc).await.unwrap_or_default();
    let in_use = in_use_ids(&state, &loc, &local).await;
    let names = |m: &LocalModel| {
        m.catalog_id
            .as_deref()
            .and_then(|c| onyx_core::catalog::find_model(&catalog, c))
            .map(|x| x.name.clone())
            .or_else(|| m.name.clone())
            .unwrap_or_else(|| m.file.trim_end_matches(".basalt").to_string())
    };
    Ok(onyx_core::modelcare::list_cleanup(
        &loc,
        &local,
        &names,
        &in_use,
        onyx_core::update::now_secs(),
    ))
}

#[cfg(not(client_only))]
/// Removes one "Free up space" row after the person confirmed it. Returns the bytes freed.
#[tauri::command]
pub async fn remove_cleanup(
    state: State<'_, AppState>,
    id: String,
    confirmed: bool,
) -> Result<u64, ApiError> {
    let loc = current_locations()?;
    let local = local_models(&loc).await?;
    let in_use = in_use_ids(&state, &loc, &local).await;
    let now = onyx_core::update::now_secs();
    blocking(move || onyx_core::modelcare::remove_cleanup(&loc, &local, &in_use, &id, confirmed, now))
        .await?
        .map_err(Into::into)
}

// ---------- P39: several models at once ----------

#[cfg(not(client_only))]
/// The saved "Keep more than one model ready" choice and what the memory planner said about it. Read-only
/// copies are also available to paired devices (the model picker uses it).
#[tauri::command]
pub fn get_router() -> Result<onyx_core::router::RouterSettings, ApiError> {
    Ok(onyx_core::router::load_router(&current_locations()?.app))
}

#[cfg(not(client_only))]
fn router_member(
    local: &[LocalModel],
    catalog: &[CatalogModel],
    id: &str,
) -> Result<(ConfigModel, String), ApiError> {
    let l = local.iter().find(|l| l.id == id).ok_or_else(|| {
        OnyxError::NotFound("One of those models isn't on this PC any more.".into())
    })?;
    let entry = l
        .catalog_id
        .as_deref()
        .and_then(|c| onyx_core::catalog::find_model(catalog, c));
    let name = entry
        .map(|e| e.name.clone())
        .or_else(|| l.name.clone())
        .unwrap_or_else(|| l.file.trim_end_matches(".basalt").to_string());
    Ok((ConfigModel::from_local(l, entry), name))
}

#[cfg(not(client_only))]
/// Saves the choice of models to keep ready (it takes effect the next time the AI starts) and runs Basalt's
/// memory planner on them, so the screen can say which fit together and which sleeps.
#[tauri::command]
pub async fn save_router(
    enabled: bool,
    models: Vec<String>,
) -> Result<onyx_core::router::RouterSettings, ApiError> {
    let loc = current_locations()?;
    let mut s = onyx_core::router::RouterSettings {
        enabled,
        models,
        plan: None,
    };
    onyx_core::router::validate_choice(&s)?;
    if s.models.len() >= 2 {
        let local = local_models(&loc).await?;
        let catalog = load_catalog(&loc).await.unwrap_or_default();
        let members = s
            .models
            .iter()
            .map(|id| router_member(&local, &catalog, id))
            .collect::<Result<Vec<_>, _>>()?;
        let settings = autoconfig::load_settings(&loc.app)?;
        let inputs = ConfigInputs::load(&loc, Some(s.models[0].clone())).await?;
        let req = ConfigRequest {
            model: &members[0].0,
            settings: &settings,
            ..inputs.request(&settings)
        };
        s.plan = Some(onyx_core::router::plan_for_models(&req, &members).await?.0);
    }
    onyx_core::router::save_router(&loc.app, &s)?;
    Ok(s)
}

#[cfg(all(test, not(client_only)))]
mod manage_tests {
    use onyx_core::manage::{ADMIN_COMMANDS, DEVICE_COMMANDS, HOST_ONLY_COMMANDS};

    /// The command names a `match command { ... }` answers, read from source text. Handles `"a" | "b" =>` and
    /// patterns split over lines; panics on any other kind of arm (a binding or a guard before the final `_`),
    /// which could pass commands no list names.
    fn arms_in(body: &str) -> Vec<String> {
        let mut names = Vec::new();
        for line in body.lines() {
            let Some(t) = line.strip_prefix("        ") else {
                continue;
            };
            if t.starts_with(' ') {
                continue; // deeper: inside an arm
            }
            let pattern = t.split("=>").next().unwrap_or(t).trim();
            let pattern = pattern.strip_prefix('|').unwrap_or(pattern).trim_start();
            if pattern.starts_with('"') {
                // every "..." before the `=>` is a command name
                let mut rest = pattern;
                while let Some(open) = rest.find('"') {
                    let after = &rest[open + 1..];
                    let close = after.find('"').expect("closing quote");
                    names.push(after[..close].to_string());
                    rest = &after[close + 1..];
                }
            } else if t.contains("=>") && !t.starts_with('_') && !t.starts_with('/') {
                let head = t.split("=>").next().unwrap_or_default();
                assert!(
                    head.contains('(') || head.contains('.') || head.contains('{'),
                    "an arm that isn't a plain command name: {t}"
                );
            }
        }
        names
    }

    /// The command names `dispatch` answers, read from this file's own source.
    fn dispatch_arms() -> Vec<String> {
        let src = include_str!("commands.rs");
        let start = src.find("pub async fn dispatch(").expect("dispatch");
        let body = &src[start..];
        let end = body.find("_ => Err(ApiError {").expect("end of dispatch");
        arms_in(&body[..end])
    }

    #[test]
    fn the_arm_reader_sees_every_name() {
        let src = "        \"a\" => out(x),\n        \"b\" | \"c\" => {\n            \"inner\" => no,\n        }\n        \"d\"\n        | \"e\" => out(y),\n";
        assert_eq!(arms_in(src), ["a", "b", "c", "d", "e"]);
    }

    #[test]
    #[should_panic(expected = "isn't a plain command name")]
    fn a_catch_all_arm_is_refused() {
        arms_in("        \"a\" => out(x),\n        other => out(other),\n");
    }

    /// A command that another device can reach must be listed as something a device may do or as a "manage"
    /// command. A new command that is in neither list fails here, so it can never be reachable by accident.
    #[test]
    fn every_command_a_device_can_reach_has_a_permission() {
        let arms = dispatch_arms();
        assert!(arms.len() > 40, "found {} arms", arms.len());
        for a in &arms {
            assert!(
                DEVICE_COMMANDS.contains(&a.as_str()) || ADMIN_COMMANDS.contains(&a.as_str()),
                "{a} is in dispatch but not in onyx_core::manage"
            );
            assert!(!HOST_ONLY_COMMANDS.contains(&a.as_str()), "{a} must not be reachable by a device");
        }
        for c in ADMIN_COMMANDS {
            assert!(arms.iter().any(|a| a == c), "{c} is listed as manage but dispatch doesn't answer it");
        }
    }

    #[test]
    fn the_owner_only_commands_are_not_in_the_device_dispatch() {
        let arms = dispatch_arms();
        for c in ["set_device_manage", "start_pairing", "set_sharing", "set_role"] {
            assert!(!arms.iter().any(|a| a == c), "{c}");
        }
    }

    #[test]
    fn a_window_that_isnt_the_host_says_so_and_changes_nothing() {
        assert!(super::host_guard(true).is_ok());
        let e = super::host_guard(false).unwrap_err();
        assert_eq!(e.code, "server-mode-running");
        assert!(e.message.contains("server mode"));
        // every command that changes sharing or the device list checks first
        let src = include_str!("commands.rs");
        for f in [
            "pub async fn set_sharing(",
            "pub fn start_pairing(",
            "pub fn remove_device(",
            "pub fn set_device_manage(",
        ] {
            let at = src.find(f).unwrap_or_else(|| panic!("{f}"));
            let body = &src[at..];
            let body = &body[..body.find("\n}\n").unwrap()];
            assert!(body.contains("host_guard("), "{f} must check host_guard");
        }
    }

    /// The text of `impl Dispatcher for <name>`.
    fn impl_of(name: &str) -> &'static str {
        let src = include_str!("commands.rs");
        let start = src
            .find(&format!("impl Dispatcher for {name} {{"))
            .expect("impl");
        let body = &src[start..];
        &body[..body.find("\n}\n").expect("end of impl")]
    }

    /// Paired devices are `Caller::Device` (the cloud-models switch applies); the owner's own `onyx` command is
    /// `Caller::Owner` (it doesn't). `dispatch` checks the switch only through the caller.
    #[test]
    fn devices_and_the_owner_are_told_apart() {
        let device = impl_of("TauriDispatcher");
        assert!(device.contains("Caller::Device") && !device.contains("Caller::Owner"));
        let owner = impl_of("OwnerDispatcher");
        assert!(owner.contains("Caller::Owner") && !owner.contains("Caller::Device"));
        let src = include_str!("commands.rs");
        let start = src.find("pub async fn dispatch(").expect("dispatch");
        let body = &src[start..];
        let body = &body[..body.find("_ => Err(ApiError {").expect("end")];
        assert!(!body.contains("get_devices_cloud("), "check the switch through the caller");
        assert_eq!(body.matches("remote::check_send(").count(), 3);
        assert_eq!(body.matches("remote::check_device_compare(").count(), 1);
    }
}
