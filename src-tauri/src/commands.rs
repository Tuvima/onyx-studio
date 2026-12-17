//! Tauri command wrappers. Each calls exactly one core function.

use onyx_core::app::{app_info, AppInfo};
use onyx_core::ApiError;

/// Returns name, version and platform of this build.
#[tauri::command]
pub fn get_app_info() -> Result<AppInfo, ApiError> {
    Ok(app_info())
}

use crate::events::progress_emitter;
use onyx_core::doctor::{self, DoctorReport};
use onyx_core::hardware::{self, DriveInfo, HardwareReport};
use onyx_core::media::{self, FfmpegStatus};
use onyx_core::paths::default_locations;
use onyx_core::runtime::{self, InstallStatus};
use onyx_core::OnyxError;
use tauri::AppHandle;

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, ApiError> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| ApiError { code: "internal".into(), message: format!("Something went wrong inside Onyx Studio: {e}"), fix: Some("Try again.".into()) })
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
    let locations = default_locations()?;
    let emit = progress_emitter(app);
    Ok(runtime::install_basalt(&locations, &emit).await?)
}

/// Whether Basalt is installed and its last health check passed.
#[tauri::command]
pub fn get_install_status() -> Result<InstallStatus, ApiError> {
    let locations = default_locations()?;
    Ok(runtime::get_install_status(&locations.basalt))
}

/// Runs Basalt's own health check.
#[tauri::command]
pub async fn run_doctor() -> Result<DoctorReport, ApiError> {
    let locations = default_locations()?;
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
    let locations = default_locations()?;
    runtime::get_install_status(&locations.basalt)
        .path
        .ok_or_else(|| OnyxError::Unsupported("Basalt isn't installed yet. Finish setup first.".into()).into())
}
