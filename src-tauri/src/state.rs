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
    /// This copy holds the host lock for its data folder (no server-mode copy runs the AI for it): only then may it
    /// end a Basalt left over from an earlier run.
    pub is_host: bool,
}

/// Held for the whole run when this program is the host for the data folder (see `onyx_core::servermode`).
/// `None` when another host (the app or server mode) already holds it.
#[allow(dead_code)] // kept only so the lock lives as long as the app
pub struct HostLock(pub Option<onyx_core::servermode::InstanceLock>);

/// The `onyx` command's local control channel, stopped when the app quits.
pub struct ControlHandle(pub Mutex<Option<onyx_core::control::ControlServer>>);
