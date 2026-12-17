//! Progress events sent to the UI.

use onyx_core::Progress;
use tauri::{AppHandle, Emitter};

/// Event name the UI listens on.
pub const PROGRESS_EVENT: &str = "onyx://progress";

/// Returns a callback that forwards each progress update to the UI as `onyx://progress`.
pub fn progress_emitter(app: AppHandle) -> impl Fn(Progress) + Send + Sync + 'static {
    move |p: Progress| {
        let _ = app.emit(PROGRESS_EVENT, p);
    }
}
