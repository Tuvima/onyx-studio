//! Events sent to the UI.

use onyx_core::download::DownloadItem;
use onyx_core::server::ServerStatus;
use onyx_core::Progress;
use tauri::{AppHandle, Emitter};

/// Event name the UI listens on for install and move progress.
pub const PROGRESS_EVENT: &str = "onyx://progress";
/// Download progress (one `DownloadItem` per event, at most every 500 ms).
pub const DOWNLOAD_EVENT: &str = "onyx://download";
/// Server status changes (a `ServerStatus` per event).
pub const SERVER_EVENT: &str = "onyx://server";

/// Returns a callback that forwards each progress update to the UI as `onyx://progress`.
pub fn progress_emitter(app: AppHandle) -> impl Fn(Progress) + Send + Sync + 'static {
    move |p: Progress| {
        let _ = app.emit(PROGRESS_EVENT, p);
    }
}

/// Returns a callback that forwards download updates to the UI.
pub fn download_emitter(app: AppHandle) -> impl Fn(&DownloadItem) + Send + Sync + 'static {
    move |i: &DownloadItem| {
        let _ = app.emit(DOWNLOAD_EVENT, i);
    }
}

/// Returns a callback that forwards server status changes to the UI.
pub fn server_emitter(app: AppHandle) -> impl Fn(&ServerStatus) + Send + Sync + 'static {
    move |s: &ServerStatus| {
        let _ = app.emit(SERVER_EVENT, s);
    }
}
