//! Things the Tauri shell keeps for the whole run.

use onyx_core::download::DownloadManager;
use onyx_core::server::ServerManager;
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;

/// Shared app state (managed by Tauri).
pub struct AppState {
    pub downloads: DownloadManager,
    pub server: ServerManager,
    /// Largest graphics memory seen on this PC (MiB), looked up once for the dashboard.
    pub vram_total_mib: Mutex<Option<u64>>,
    /// Set when devices are paired (P14 sets this); drives keep-awake.
    pub devices_paired: AtomicBool,
    /// Onyx Studio was started by the operating system (`--hidden`).
    pub started_by_os: bool,
}
