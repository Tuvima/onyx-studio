//! App updates (P18): checks GitHub releases for a newer Onyx Studio and installs it on request.
//!
//! The update feed is `latest.json` on the newest GitHub release, signed with the project's updater
//! key (the public half lives in `tauri.conf.json`). Nothing else is contacted. The download happens
//! in the background; installing (which closes the app on Windows) waits until the person restarts.

use onyx_core::paths::default_locations;
use onyx_core::ApiError;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_updater::{Update, UpdaterExt};

/// Where people go for a manual download (the `.deb` build cannot update itself).
pub const RELEASES_PAGE: &str = "https://github.com/Tuvima/onyx-studio/releases/latest";

/// What a check found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum UpdateStatus {
    UpToDate,
    Available,
    /// This build has no updater key yet (a development or unsigned build).
    NotSetUp,
    /// The check itself failed (offline, GitHub unreachable). Shown quietly.
    Error,
}

/// The result of a check, as the screens see it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheck {
    pub status: UpdateStatus,
    pub version: Option<String>,
    /// Release notes from `latest.json`.
    pub notes: Option<String>,
    /// False when this install cannot update itself (the `.deb`); the screens link to the release page.
    pub can_install: bool,
    pub message: Option<String>,
}

/// The person's choice about checking for updates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateSettings {
    pub auto_check: bool,
}

impl Default for UpdateSettings {
    fn default() -> Self {
        Self { auto_check: true }
    }
}

/// An update found by the last check, and its downloaded installer once it has arrived.
#[derive(Default)]
pub struct UpdateState {
    inner: Mutex<Pending>,
}

#[derive(Default)]
struct Pending {
    update: Option<Update>,
    bytes: Option<Vec<u8>>,
}

/// True when the config holds a real updater public key (not empty, not the placeholder).
pub fn key_is_set(pubkey: &str) -> bool {
    let key = pubkey.trim();
    !key.is_empty() && !key.starts_with("REPLACE_WITH")
}

/// Whether this install can replace itself. Windows and macOS always can; on Linux only the AppImage can
/// (it sets `APPIMAGE`); the `.deb` is managed by the system, so the person downloads the new one.
pub fn can_self_update(os: &str, appimage_set: bool) -> bool {
    os != "linux" || appimage_set
}

fn this_install_can_update() -> bool {
    can_self_update(std::env::consts::OS, std::env::var_os("APPIMAGE").is_some())
}

fn configured_key(app: &AppHandle) -> String {
    app.config()
        .plugins
        .0
        .get("updater")
        .and_then(|v| v.get("pubkey"))
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string()
}

fn settings_path(dir: &Path) -> std::path::PathBuf {
    dir.join("config").join("updates.json")
}

/// Reads the update settings (on by default; a missing or unreadable file means the default).
pub fn load_update_settings(dir: &Path) -> UpdateSettings {
    std::fs::read_to_string(settings_path(dir))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// Saves the update settings.
pub fn save_update_settings_to(dir: &Path, settings: UpdateSettings) -> std::io::Result<()> {
    let path = settings_path(dir);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(
        path,
        serde_json::to_string_pretty(&settings).unwrap_or_default(),
    )
}

fn quiet(message: &str) -> UpdateCheck {
    UpdateCheck {
        status: UpdateStatus::Error,
        version: None,
        notes: None,
        can_install: false,
        message: Some(message.to_string()),
    }
}

fn update_error(message: &str) -> ApiError {
    ApiError {
        code: "update".into(),
        message: message.into(),
        fix: Some("Try again later.".into()),
        ..Default::default()
    }
}

/// Looks for a newer version of Onyx Studio.
#[tauri::command]
pub async fn check_for_update(
    app: AppHandle,
    state: State<'_, UpdateState>,
) -> Result<UpdateCheck, ApiError> {
    if !key_is_set(&configured_key(&app)) {
        return Ok(UpdateCheck {
            status: UpdateStatus::NotSetUp,
            version: None,
            notes: None,
            can_install: false,
            message: Some("Updates aren't set up in this build.".into()),
        });
    }
    // A check that hangs (a stalled connection to GitHub) would leave "Checking…" up for good: it gives up after
    // five minutes (GitHub can be slow from some networks: three minutes on one real PC) and says it couldn't check.
    // (The limit is around the check only: the updater's own request timeout would also cut the download short.)
    let checked = match app.updater() {
        Ok(updater) => match tokio::time::timeout(std::time::Duration::from_secs(300), updater.check()).await {
            Ok(r) => r,
            Err(_) => return Ok(quiet("Couldn't reach GitHub to check for updates. Try again later.")),
        },
        Err(e) => Err(e),
    };
    match checked {
        Ok(Some(update)) => {
            let found = UpdateCheck {
                status: UpdateStatus::Available,
                version: Some(update.version.clone()),
                notes: update.body.clone(),
                can_install: this_install_can_update(),
                message: None,
            };
            let mut pending = state.inner.lock().unwrap_or_else(|e| e.into_inner());
            // A different version than the one already downloaded means the download is stale.
            if pending.update.as_ref().map(|u| &u.version) != Some(&update.version) {
                pending.bytes = None;
            }
            pending.update = Some(update);
            Ok(found)
        }
        Ok(None) => Ok(UpdateCheck {
            status: UpdateStatus::UpToDate,
            version: None,
            notes: None,
            can_install: false,
            message: None,
        }),
        Err(_) => Ok(quiet("Couldn't check for updates. Try again later.")),
    }
}

/// The screen's progress event for an app update download: `{ done, total }` in bytes (`total` may be null).
pub const UPDATE_PROGRESS_EVENT: &str = "onyx://app-update-progress";
/// Seconds without a single byte after which an update download is given up.
const STALL_SECS: u64 = 60;

/// Downloads the update found by the last check, without installing it.
#[tauri::command]
pub async fn download_update(app: AppHandle, state: State<'_, UpdateState>) -> Result<(), ApiError> {
    let update = {
        let pending = state.inner.lock().unwrap_or_else(|e| e.into_inner());
        pending.update.clone()
    };
    let Some(update) = update else {
        return Err(update_error("There's no update to download."));
    };
    if !this_install_can_update() {
        return Err(update_error("This install can't update itself."));
    }
    // Progress goes to the screen ("Downloading … 45%"), and a download that receives nothing for a minute is
    // given up with a message (one real PC's download stalled and showed "Downloading…" for good).
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;
    let started = std::time::Instant::now();
    let last = Arc::new(AtomicU64::new(0));
    let done = Arc::new(AtomicU64::new(0));
    let shown = Arc::new(AtomicU64::new(u64::MAX));
    let (l, d, a, sh) = (last.clone(), done.clone(), app.clone(), shown.clone());
    let fetch = update.download(
        move |chunk, total| {
            let n = d.fetch_add(chunk as u64, Ordering::Relaxed) + chunk as u64;
            l.store(started.elapsed().as_secs(), Ordering::Relaxed);
            // One event per whole percent (or per MB when the size isn't known), not per chunk.
            let step = total.map_or(n >> 20, |t| n.saturating_mul(100) / t.max(1));
            if sh.swap(step, Ordering::Relaxed) != step {
                let _ = a.emit(UPDATE_PROGRESS_EVENT, serde_json::json!({ "done": n, "total": total }));
            }
        },
        || {},
    );
    let watchdog = async {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            if started.elapsed().as_secs().saturating_sub(last.load(Ordering::Relaxed)) >= STALL_SECS {
                break;
            }
        }
    };
    let bytes = tokio::select! {
        r = fetch => r.map_err(|_| update_error("Couldn't download the update. Try again."))?,
        _ = watchdog => return Err(update_error("The download stopped receiving anything from GitHub. Try again.")),
    };
    state.inner.lock().unwrap_or_else(|e| e.into_inner()).bytes = Some(bytes);
    Ok(())
}

/// Installs the downloaded update and restarts Onyx Studio.
#[tauri::command]
pub async fn restart_to_update(app: AppHandle, state: State<'_, UpdateState>) -> Result<(), ApiError> {
    let (update, bytes) = {
        let pending = state.inner.lock().unwrap_or_else(|e| e.into_inner());
        // A copy: if installing fails, "Restart to update" can be pressed again without downloading again.
        (pending.update.clone(), pending.bytes.clone())
    };
    let (Some(update), Some(bytes)) = (update, bytes) else {
        return Err(update_error("The update isn't downloaded yet."));
    };
    // Basalt is stopped first, so it never outlives the app it belongs to (a leftover was mistaken for one the
    // person started and couldn't answer). If the install then fails, the AI is started again.
    #[cfg(not(client_only))]
    let was_running = {
        use tauri::Manager;
        match app.try_state::<crate::state::AppState>() {
            Some(app_state) => {
                use onyx_core::server::ServerState::*;
                let running = matches!(app_state.server.status().state, Running | Asleep | Starting);
                let _ = app_state.server.stop_server().await;
                running
            }
            None => false,
        }
    };
    if update.install(bytes).is_err() {
        #[cfg(not(client_only))]
        let restarted = was_running && {
            use tauri::Manager;
            match app.try_state::<crate::state::AppState>() {
                Some(app_state) => crate::commands::start_server_impl(&app_state, None, app_state.started_by_os).await.is_ok(),
                None => false,
            }
        };
        #[cfg(client_only)]
        let restarted = false;
        #[cfg(not(client_only))]
        let ai_off = was_running && !restarted;
        #[cfg(client_only)]
        let ai_off = false;
        return Err(update_error(if restarted {
            "Couldn't install the update. Your AI was started again."
        } else if ai_off {
            "Couldn't install the update, and your AI is off. Start it from the bottom-left corner."
        } else {
            "Couldn't install the update. Try again."
        }));
    }
    // Installing closes the app on Windows; elsewhere, start the new version.
    app.restart()
}

/// Opens the releases page in the browser (for installs that can't update themselves).
#[tauri::command]
pub fn open_release_page(app: AppHandle) -> Result<(), ApiError> {
    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .open_url(RELEASES_PAGE, None::<&str>)
        .map_err(|_| update_error("Couldn't open the download page."))
}

/// Whether to check for updates automatically.
#[tauri::command]
pub fn get_update_settings() -> Result<UpdateSettings, ApiError> {
    Ok(load_update_settings(&default_locations()?.app))
}

/// Turns automatic update checks on or off.
#[tauri::command]
pub fn save_update_settings(settings: UpdateSettings) -> Result<(), ApiError> {
    save_update_settings_to(&default_locations()?.app, settings)
        .map_err(|_| update_error("Couldn't save that setting."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholder_or_empty_key_means_not_set_up() {
        assert!(!key_is_set(""));
        assert!(!key_is_set("   "));
        assert!(!key_is_set("REPLACE_WITH_ONYX_UPDATER_PUBKEY"));
        assert!(key_is_set(
            "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6"
        ));
    }

    #[test]
    fn deb_cannot_update_itself_but_appimage_and_other_systems_can() {
        assert!(!can_self_update("linux", false));
        assert!(can_self_update("linux", true));
        assert!(can_self_update("windows", false));
        assert!(can_self_update("macos", false));
    }

    #[test]
    fn auto_check_is_on_by_default_and_remembered() {
        let dir = std::env::temp_dir().join(format!("onyx-updates-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(load_update_settings(&dir).auto_check);
        save_update_settings_to(&dir, UpdateSettings { auto_check: false }).unwrap();
        assert!(!load_update_settings(&dir).auto_check);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_shipped_config_has_a_feed_and_a_key() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let updater = &conf["plugins"]["updater"];
        assert!(key_is_set(updater["pubkey"].as_str().unwrap()));
        assert_eq!(
            updater["endpoints"][0],
            "https://github.com/Tuvima/onyx-studio/releases/latest/download/latest.json"
        );
        assert_eq!(conf["bundle"]["createUpdaterArtifacts"], true);
    }
}
