//! Tauri command wrappers. Each calls one core function (plus the small amount of lookup it needs).

use crate::events::progress_emitter;
use crate::state::AppState;
use onyx_core::doctor::{self, DoctorReport};
use onyx_core::hardware::{self, DriveInfo, HardwareReport};
use onyx_core::media::{self, FfmpegStatus};
use onyx_core::runtime::{self, InstallStatus};
use onyx_core::autoconfig::{self, ConfigModel, ConfigRequest, ServerContext, Settings};
use onyx_core::catalog::{self, AddedModel, CatalogModel, CatalogService, LinkInspection, Sources};
use onyx_core::download::{self, DownloadItem, DownloadRequest, LocalModel};
use onyx_core::metrics::{self, Metrics};
use onyx_core::paths::{default_locations, Locations};
use onyx_core::plan::Fit;
use onyx_core::power::{self, PowerSettings};
use onyx_core::recommend::{self, Goal, Recommendation};
use onyx_core::secrets::KeyringStore;
use onyx_core::server::{self, ServerStatus, StartParams};
use onyx_core::{ApiError, OnyxError};
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{AppHandle, State};

/// Returns name, version and platform of this build.
#[tauri::command]
pub fn get_app_info() -> Result<onyx_core::app::AppInfo, ApiError> {
    Ok(onyx_core::app::app_info())
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, ApiError> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| ApiError { code: "internal".into(), message: format!("Something went wrong inside Onyx Studio: {e}"), fix: Some("Try again.".into()) })
}

/// The standard locations, with the models folder the user moved to (if any).
/// A moved folder is remembered in `config/locations.json` until the setup screens (P4) own this.
pub(crate) fn current_locations() -> Result<Locations, ApiError> {
    let mut loc = default_locations()?;
    let saved: serde_json::Value = onyx_core::store::load_json(&loc.app.join("config").join("locations.json")).unwrap_or_default();
    if let Some(m) = saved["models"].as_str().filter(|m| !m.is_empty()) {
        loc.models = PathBuf::from(m);
    }
    Ok(loc)
}

/// Checks this computer and decides host or client. `min_driver` overrides the default driver minimum.
#[tauri::command]
pub async fn get_hardware_report(min_driver: Option<u32>) -> Result<HardwareReport, ApiError> {
    blocking(move || hardware::get_hardware_report(min_driver)).await
}

/// Lists the drives, fastest first.
#[tauri::command]
pub async fn list_drives() -> Result<Vec<DriveInfo>, ApiError> {
    blocking(hardware::list_drives).await
}

/// Installs Basalt: verify, download, unpack, Python, cuBLAS, health check. Progress arrives as `onyx://progress`.
#[tauri::command]
pub async fn install_basalt(app: AppHandle) -> Result<DoctorReport, ApiError> {
    let locations = current_locations()?;
    let emit = progress_emitter(app);
    Ok(runtime::install_basalt(&locations, &emit).await?)
}

/// Whether Basalt is installed and its last health check passed.
#[tauri::command]
pub fn get_install_status() -> Result<InstallStatus, ApiError> {
    let locations = current_locations()?;
    Ok(runtime::get_install_status(&locations.basalt))
}

/// Runs Basalt's own health check.
#[tauri::command]
pub async fn run_doctor() -> Result<DoctorReport, ApiError> {
    let locations = current_locations()?;
    Ok(doctor::run_installed_doctor(&locations).await?)
}

/// Downloads FFmpeg for video (Windows). Only call this when the user picks video goals.
#[tauri::command]
pub async fn install_ffmpeg(app: AppHandle) -> Result<FfmpegStatus, ApiError> {
    let dir = installed_basalt_dir()?;
    let emit = progress_emitter(app);
    Ok(media::install_ffmpeg(&dir, &emit).await?)
}

/// Whether Basalt can load FFmpeg, and what to do if not.
#[tauri::command]
pub fn get_ffmpeg_status() -> Result<FfmpegStatus, ApiError> {
    let dir = installed_basalt_dir()?;
    Ok(media::get_ffmpeg_status(&dir))
}

fn installed_basalt_dir() -> Result<std::path::PathBuf, ApiError> {
    let locations = current_locations()?;
    runtime::get_install_status(&locations.basalt)
        .path
        .ok_or_else(|| OnyxError::Unsupported("Basalt isn't installed yet. Finish setup first.".into()).into())
}

// ---------- P5: catalog ----------

pub(crate) fn catalog_service(loc: &Locations) -> Result<CatalogService, ApiError> {
    let basalt_dir = runtime::get_install_status(&loc.basalt).path;
    Ok(CatalogService::new(loc.app.clone(), basalt_dir, Arc::new(KeyringStore))?)
}

pub(crate) async fn load_catalog(loc: &Locations) -> Result<Vec<CatalogModel>, ApiError> {
    Ok(catalog_service(loc)?.get_catalog().await?)
}

/// The model library: Basalt's list, Onyx picks, community and added models, with their downloads.
#[tauri::command]
pub async fn get_catalog() -> Result<Vec<CatalogModel>, ApiError> {
    load_catalog(&current_locations()?).await
}

/// Looks at a pasted Hugging Face link.
#[tauri::command]
pub async fn inspect_link(url: String) -> Result<LinkInspection, ApiError> {
    Ok(catalog_service(&current_locations()?)?.inspect_link(&url).await?)
}

/// Adds the model behind a pasted link to "Added by me" (does nothing when the link has no Basalt model).
#[tauri::command]
pub async fn add_model_link(url: String) -> Result<LinkInspection, ApiError> {
    let loc = current_locations()?;
    let found = catalog_service(&loc)?.inspect_link(&url).await?;
    if !found.packs.is_empty() {
        catalog::add_model(&loc.app, AddedModel { repo: found.repo.clone(), packs: found.packs.clone() })?;
    }
    Ok(found)
}

/// Checks a Hugging Face token and saves it in the secure store.
#[tauri::command]
pub async fn set_hf_token(token: String) -> Result<(), ApiError> {
    Ok(catalog_service(&current_locations()?)?.set_hf_token(&token).await?)
}

/// Removes the saved Hugging Face token.
#[tauri::command]
pub fn clear_hf_token() -> Result<(), ApiError> {
    Ok(catalog_service(&current_locations()?)?.clear_hf_token()?)
}

/// Which model sources are switched on.
#[tauri::command]
pub fn get_sources() -> Result<Sources, ApiError> {
    Ok(catalog::get_sources(&current_locations()?.app)?)
}

/// Switches model sources on or off.
#[tauri::command]
pub fn set_sources(sources: Sources) -> Result<(), ApiError> {
    Ok(catalog::set_sources(&current_locations()?.app, &sources)?)
}

// ---------- P6: downloads ----------

/// Queues a model download (or continues a paused one).
#[tauri::command]
pub async fn start_download(state: State<'_, AppState>, model_id: String, pack_file: String) -> Result<DownloadItem, ApiError> {
    let loc = current_locations()?;
    let catalog = load_catalog(&loc).await?;
    let model = catalog
        .iter()
        .find(|m| m.id == model_id)
        .ok_or_else(|| OnyxError::NotFound("That model isn't in the list any more.".into()))?;
    let req = DownloadRequest::from_catalog(model, &pack_file, &loc.models)?;
    Ok(state.downloads.start_download(req).await?)
}

/// Pauses a download; it can continue later.
#[tauri::command]
pub fn pause_download(state: State<'_, AppState>, id: String) -> Result<(), ApiError> {
    Ok(state.downloads.pause_download(&id)?)
}

/// Cancels a download and deletes the partial file.
#[tauri::command]
pub fn cancel_download(state: State<'_, AppState>, id: String) -> Result<(), ApiError> {
    Ok(state.downloads.cancel_download(&id)?)
}

/// All downloads and their progress.
#[tauri::command]
pub fn list_downloads(state: State<'_, AppState>) -> Result<Vec<DownloadItem>, ApiError> {
    Ok(state.downloads.list_downloads())
}

pub(crate) async fn local_models(loc: &Locations) -> Result<Vec<LocalModel>, ApiError> {
    let catalog = load_catalog(loc).await.unwrap_or_default();
    let models = loc.models.clone();
    blocking(move || download::list_local_models(&models, &catalog)).await
}

/// The models on this computer.
#[tauri::command]
pub async fn list_local_models() -> Result<Vec<LocalModel>, ApiError> {
    local_models(&current_locations()?).await
}

/// Deletes a downloaded model from disk.
#[tauri::command]
pub async fn delete_model(id: String) -> Result<(), ApiError> {
    let models = current_locations()?.models;
    blocking(move || download::delete_model(&models, &id)).await?.map_err(Into::into)
}

/// Moves the models folder, with progress (`onyx://progress`, job `move-models`), and remembers the new place.
#[tauri::command]
pub async fn move_models_folder(app: AppHandle, state: State<'_, AppState>, new_folder: String) -> Result<(), ApiError> {
    if state.downloads.is_busy() {
        return Err(OnyxError::Invalid("Wait for the download to finish (or pause it), then move your models.".into()).into());
    }
    if state.server.status().state != server::ServerState::Stopped {
        return Err(OnyxError::Invalid("Stop the AI first, then move your models.".into()).into());
    }
    let loc = current_locations()?;
    let (old, new) = (loc.models.clone(), PathBuf::from(&new_folder));
    let emit = progress_emitter(app);
    let (o, n) = (old.clone(), new.clone());
    blocking(move || download::move_models_folder(&o, &n, &emit)).await??;
    onyx_core::store::save_json(&loc.app.join("config").join("locations.json"), &serde_json::json!({ "models": new_folder }))?;
    state.downloads.models_moved(&old, &new);
    Ok(())
}

// ---------- P7: fit and recommendations ----------

async fn hardware_now() -> Result<HardwareReport, ApiError> {
    blocking(|| hardware::get_hardware_report(None)).await
}

/// How well a model runs on this PC (measured when downloaded, estimated otherwise).
#[tauri::command]
pub async fn get_fit(model_id: String) -> Result<Fit, ApiError> {
    let loc = current_locations()?;
    let catalog = load_catalog(&loc).await?;
    let model = catalog.iter().find(|m| m.id == model_id).ok_or_else(|| OnyxError::NotFound("That model isn't in the list.".into()))?;
    let local = local_models(&loc).await?.into_iter().find(|l| l.catalog_id.as_deref() == Some(model.id.as_str()));
    let hw = hardware_now().await?;
    let simple = autoconfig::load_settings(&loc.app)?.simple;
    let install = runtime::get_install_status(&loc.basalt);
    let env = install.path.as_ref().map(|p| runtime::runtime_env(p)).unwrap_or_default();
    let basalt = install.path.as_deref().map(|p| (p, env.as_slice()));
    Ok(recommend::get_fit(model, local.as_ref(), &hw, basalt, &simple).await?)
}

/// Models that suit this PC and what the user ticked.
#[tauri::command]
pub async fn recommend(goals: Vec<Goal>) -> Result<Vec<Recommendation>, ApiError> {
    let catalog = load_catalog(&current_locations()?).await?;
    let hw = hardware_now().await?;
    Ok(recommend::recommend(&goals, &hw, &catalog))
}

// ---------- P8: server, settings, power ----------

fn last_model_file(loc: &Locations) -> PathBuf {
    loc.app.join("config").join("last-model.json")
}

async fn resolve_model(loc: &Locations, model_id: Option<String>) -> Result<ConfigModel, ApiError> {
    let local = local_models(loc).await?;
    let catalog = load_catalog(loc).await.unwrap_or_default();
    let wanted = model_id.or_else(|| {
        let v: serde_json::Value = onyx_core::store::load_json(&last_model_file(loc)).unwrap_or_default();
        v["id"].as_str().map(String::from)
    });
    let found = wanted
        .as_deref()
        .and_then(|w| local.iter().find(|l| l.id == w || l.catalog_id.as_deref() == Some(w)))
        .or_else(|| local.first())
        .ok_or_else(|| OnyxError::NotFound("Download a model first, then start your AI.".into()))?;
    let entry = found.catalog_id.as_deref().and_then(|id| catalog.iter().find(|m| m.id == id));
    Ok(ConfigModel::from_local(found, entry))
}

/// Starts the AI with a downloaded model (the last one used when `model_id` is empty). Shared with the tray menu.
pub(crate) async fn start_server_impl(state: &AppState, model_id: Option<String>, started_by_os: bool) -> Result<ServerStatus, ApiError> {
    let loc = current_locations()?;
    let model = resolve_model(&loc, model_id).await?;
    let hw = hardware_now().await?;
    let settings = autoconfig::load_settings(&loc.app)?;
    let power = power::load_power(&loc.app)?;
    let _ = onyx_core::store::save_json(&last_model_file(&loc), &serde_json::json!({ "id": model.id }));
    let params = StartParams {
        locations: &loc,
        model,
        hardware: &hw,
        settings: &settings,
        power: &power,
        share_with_devices: false,
        started_by_os,
        api_key: None,
        first_port: 8080,
    };
    Ok(server::start_server(&state.server, params).await?)
}

/// Starts the AI.
#[tauri::command]
pub async fn start_server(state: State<'_, AppState>, model_id: Option<String>) -> Result<ServerStatus, ApiError> {
    start_server_impl(&state, model_id, state.started_by_os).await
}

/// Stops the AI (politely first).
#[tauri::command]
pub async fn stop_server(state: State<'_, AppState>) -> Result<(), ApiError> {
    Ok(state.server.stop_server().await?)
}

/// Whether the AI is starting, running, asleep or stopped.
#[tauri::command]
pub fn get_server_status(state: State<'_, AppState>) -> Result<ServerStatus, ApiError> {
    Ok(state.server.status())
}

/// The last lines of Basalt's log (at most 500).
#[tauri::command]
pub fn get_server_log(state: State<'_, AppState>, lines: Option<usize>) -> Result<Vec<String>, ApiError> {
    Ok(state.server.log_tail(lines.unwrap_or(200)))
}

/// The saved settings.
#[tauri::command]
pub fn get_settings() -> Result<Settings, ApiError> {
    Ok(autoconfig::load_settings(&current_locations()?.app)?)
}

/// Saves the settings.
#[tauri::command]
pub fn save_settings(settings: Settings) -> Result<(), ApiError> {
    Ok(autoconfig::save_settings(&current_locations()?.app, &settings)?)
}

struct ConfigInputs {
    model: ConfigModel,
    hardware: HardwareReport,
    power: PowerSettings,
    basalt_dir: PathBuf,
    env: Vec<(String, String)>,
    server: ServerContext,
}

impl ConfigInputs {
    async fn load(loc: &Locations, model_id: Option<String>) -> Result<Self, ApiError> {
        let model = resolve_model(loc, model_id).await?;
        let hardware = hardware_now().await?;
        let power = power::load_power(&loc.app)?;
        let basalt_dir = runtime::get_install_status(&loc.basalt).path.ok_or_else(|| OnyxError::Server("Basalt isn't installed yet. Finish setup first.".into()))?;
        let env = runtime::runtime_env(&basalt_dir);
        Ok(ConfigInputs { model, hardware, power, basalt_dir, env, server: ServerContext::default() })
    }

    fn request<'a>(&'a self, settings: &'a Settings) -> ConfigRequest<'a> {
        ConfigRequest { basalt_dir: &self.basalt_dir, env: &self.env, model: &self.model, hardware: &self.hardware, settings, power: &self.power, server: &self.server }
    }
}

/// The guard rail: would these settings run on this PC? Uses Basalt's own memory plan.
#[tauri::command]
pub async fn preview_settings(settings: Settings, model_id: Option<String>) -> Result<Fit, ApiError> {
    let inputs = ConfigInputs::load(&current_locations()?, model_id).await?;
    Ok(autoconfig::preview_settings(&inputs.request(&settings)).await?)
}

/// The Basalt config Onyx Studio would write for the saved settings (shown under "Show details").
#[tauri::command]
pub async fn get_basalt_config(model_id: Option<String>) -> Result<serde_json::Value, ApiError> {
    let loc = current_locations()?;
    let settings = autoconfig::load_settings(&loc.app)?;
    let inputs = ConfigInputs::load(&loc, model_id).await?;
    Ok(autoconfig::generate_config(&inputs.request(&settings)).await?.0)
}

/// The saved power settings.
#[tauri::command]
pub fn get_power_settings() -> Result<PowerSettings, ApiError> {
    Ok(power::load_power(&current_locations()?.app)?)
}

/// Saves the power settings and turns start-with-the-computer on or off.
#[tauri::command]
pub fn save_power_settings(app: AppHandle, settings: PowerSettings) -> Result<(), ApiError> {
    power::save_power(&current_locations()?.app, &settings)?;
    crate::power_os::apply_autostart(&app, settings.start_with_os);
    Ok(())
}

// ---------- P9: metrics ----------

/// Live numbers from the running AI (speed, memory, context).
#[tauri::command]
pub async fn get_metrics(state: State<'_, AppState>) -> Result<Metrics, ApiError> {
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
    Ok(metrics::get_metrics(&format!("http://127.0.0.1:{port}"), None, vram).await?)
}
