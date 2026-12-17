//! Tauri command wrappers. Each calls exactly one core function.

use onyx_core::app::{app_info, AppInfo};
use onyx_core::ApiError;

/// Returns name, version and platform of this build.
#[tauri::command]
pub fn get_app_info() -> Result<AppInfo, ApiError> {
    Ok(app_info())
}
