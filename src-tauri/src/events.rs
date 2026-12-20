//! Events sent to the UI.

use onyx_core::chat_stream::ChatEvent;
use onyx_core::chats::ChatEmitter;
#[cfg(not(client_only))]
use onyx_core::download::DownloadItem;
use onyx_core::remote::EventBus;
#[cfg(not(client_only))]
use onyx_core::server::ServerStatus;
#[cfg(not(client_only))]
use onyx_core::Progress;
use serde::Serialize;
use std::sync::Arc;
use tauri::Manager;
use tauri::{AppHandle, Emitter};

/// Event name the UI listens on for install and move progress.
#[cfg(not(client_only))]
pub const PROGRESS_EVENT: &str = "onyx://progress";
#[cfg(not(client_only))]
/// Download progress (one `DownloadItem` per event, at most every 500 ms).
pub const DOWNLOAD_EVENT: &str = "onyx://download";
#[cfg(not(client_only))]
/// Server status changes (a `ServerStatus` per event).
pub const SERVER_EVENT: &str = "onyx://server";

/// Chat answers as they are written (a `ChatEvent` per event, at most every 50 ms).
pub const CHAT_EVENT: &str = "onyx://chat";

#[cfg(not(client_only))]
/// A request to run approved Python code (a `SandboxRequest`); the screen that approved the card runs it.
pub const SANDBOX_EVENT: &str = "onyx://sandbox-run";

/// Sends an event to this app's screens and to every paired device that follows this PC.
pub fn emit_everywhere(app: &AppHandle, name: &str, payload: &(impl Serialize + Clone)) {
    let _ = app.emit(name, payload.clone());
    if let Some(bus) = app.try_state::<EventBus>() {
        bus.publish(name, payload);
    }
}

/// Returns a callback that forwards chat events.
pub fn chat_emitter(app: AppHandle) -> ChatEmitter {
    Arc::new(move |e: ChatEvent| emit_everywhere(&app, CHAT_EVENT, &e))
}

#[cfg(not(client_only))]
/// Returns a callback that asks the screens to run approved Python code.
pub fn sandbox_asker(app: AppHandle) -> Arc<dyn Fn(onyx_core::sandbox::SandboxRequest) + Send + Sync> {
    Arc::new(move |r| emit_everywhere(&app, SANDBOX_EVENT, &r))
}

#[cfg(not(client_only))]
/// Returns a callback that forwards each progress update to the UI as `onyx://progress`.
pub fn progress_emitter(app: AppHandle) -> impl Fn(Progress) + Send + Sync + 'static {
    move |p: Progress| {
        emit_everywhere(&app, PROGRESS_EVENT, &p);
    }
}

#[cfg(not(client_only))]
/// Returns a callback that forwards download updates to the UI.
pub fn download_emitter(app: AppHandle) -> impl Fn(&DownloadItem) + Send + Sync + 'static {
    move |i: &DownloadItem| {
        emit_everywhere(&app, DOWNLOAD_EVENT, i);
    }
}

#[cfg(not(client_only))]
/// Returns a callback that forwards server status changes to the UI.
pub fn server_emitter(app: AppHandle) -> impl Fn(&ServerStatus) + Send + Sync + 'static {
    move |s: &ServerStatus| {
        #[cfg(not(client_only))]
        AI_LOADING.store(
            s.state == onyx_core::server::ServerState::Starting,
            std::sync::atomic::Ordering::Relaxed,
        );
        emit_everywhere(&app, SERVER_EVENT, s);
    }
}

/// Whether this PC's AI is loading a model right now (its graphics memory use is still climbing).
#[cfg(not(client_only))]
pub static AI_LOADING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
