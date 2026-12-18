//! Onyx Studio Tauri shell: builder, plugins and command registration.

mod commands;
mod events;
mod power_os;
mod state;

use onyx_core::download::DownloadManager;
use onyx_core::paths::default_locations;
use onyx_core::secrets::KeyringStore;
use onyx_core::server::ServerManager;
use state::AppState;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use tauri::{Manager, RunEvent, WindowEvent};

/// Starts the Onyx Studio desktop app.
pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| power_os::show_main(app)))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec!["--hidden"])))
        .setup(|app| {
            let hidden = std::env::args().any(|a| a == "--hidden");
            let handle = app.handle().clone();
            let locations = default_locations()?;
            let downloads = DownloadManager::new(locations.app.clone(), Arc::new(KeyringStore), events::download_emitter(handle.clone()))?;
            let server = ServerManager::new(events::server_emitter(handle))?;
            app.manage(AppState { downloads: downloads.clone(), server, vram_total_mib: Mutex::new(None), devices_paired: AtomicBool::new(false), started_by_os: hidden });
            // Downloads that were running when the app was closed carry on.
            tauri::async_runtime::spawn(async move {
                let _ = downloads.resume_pending();
            });
            power_os::setup(app, hidden)?;
            if hidden {
                // Started by the computer: get the AI ready, loading the model only when it is first used.
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    let state = handle.state::<AppState>();
                    let _ = commands::start_server_impl(&state, None, true).await;
                });
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" && power_os::close_hides_to_tray() {
                    api.prevent_close();
                    power_os::hide_main(window.app_handle());
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_app_info,
            commands::get_hardware_report,
            commands::list_drives,
            commands::install_basalt,
            commands::get_install_status,
            commands::run_doctor,
            commands::install_ffmpeg,
            commands::get_ffmpeg_status,
            commands::get_catalog,
            commands::inspect_link,
            commands::add_model_link,
            commands::set_hf_token,
            commands::clear_hf_token,
            commands::get_sources,
            commands::set_sources,
            commands::start_download,
            commands::pause_download,
            commands::cancel_download,
            commands::list_downloads,
            commands::list_local_models,
            commands::delete_model,
            commands::move_models_folder,
            commands::get_fit,
            commands::recommend,
            commands::start_server,
            commands::stop_server,
            commands::get_server_status,
            commands::get_server_log,
            commands::get_settings,
            commands::save_settings,
            commands::preview_settings,
            commands::get_basalt_config,
            commands::get_power_settings,
            commands::save_power_settings,
            commands::get_metrics,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Onyx Studio");

    app.run(|handle, event| {
        if let RunEvent::Exit = event {
            // Stop the AI we started when the app quits.
            if let Some(state) = handle.try_state::<AppState>() {
                let _ = tauri::async_runtime::block_on(state.server.stop_server());
            }
        }
    });
}
