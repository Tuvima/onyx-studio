//! Server mode (`onyx-studio --server`): the host with no window.
//!
//! The rules live in `onyx_core::servermode` (single-host lock, log, pairing text) and `onyx_core::control`
//! (the `onyx` command's local channel). This file wires them to the app: no window, no tray, sharing always on,
//! logs in the data folder, and a clean stop on Ctrl+C or when the system asks the program to end.

use onyx_core::remote::{self, RemoteHost};
use onyx_core::servermode::{self, ServerArgs};
use std::path::Path;
use tauri::AppHandle;

/// Writes to the terminal the program was started from. A Windows release build has no console of its own, so
/// it borrows the one it was started from (if any).
pub fn print_out(text: &str) {
    #[cfg(windows)]
    {
        use std::io::Write;
        use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
        // SAFETY: asks Windows to share the parent's console; failing (no parent console) is fine.
        let attached = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) }.is_ok();
        if attached {
            if let Ok(mut con) = std::fs::OpenOptions::new().write(true).open("CONOUT$") {
                let _ = con.write_all(text.as_bytes());
                let _ = con.write_all(b"\r\n");
                return;
            }
        }
    }
    println!("{text}");
}

/// Starts sharing for server mode (see `onyx_core::servermode::start_hosting`), with the real secure store
/// and the terminal. Returns an error message (already logged by the caller) when the host can't start.
pub async fn start_hosting(
    app_dir: &Path,
    host: &RemoteHost,
    args: ServerArgs,
) -> Result<(), String> {
    servermode::start_hosting(
        app_dir,
        host,
        args,
        remote::PORT,
        &onyx_core::secrets::KeyringStore,
        &print_out,
    )
    .await
    .map_err(|e| e.to_string())
}

/// Ends the program cleanly on Ctrl+C or when the computer or service manager asks it to stop.
pub fn exit_on_signals(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        #[cfg(unix)]
        {
            use tokio::signal::unix::{signal, SignalKind};
            if let Ok(mut term) = signal(SignalKind::terminate()) {
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {}
                    _ = term.recv() => {}
                }
                app.exit(0);
                return;
            }
        }
        let _ = tokio::signal::ctrl_c().await;
        app.exit(0);
    });
}
