//! Onyx Studio Tauri shell: builder, plugins and command registration.
//!
//! Two apps share this crate: the desktop app (below) and the phone apps (`mobile.rs`, built when the
//! `client_only` cfg is set by `build.rs`: always on Android and iOS).

mod commands;
mod events;
#[cfg(not(client_only))]
mod mic;
#[cfg(client_only)]
mod mobile;
mod sandbox_scheme;
#[cfg(not(client_only))]
mod power_os;
#[cfg(not(client_only))]
mod server_mode;
#[cfg(not(client_only))]
mod state;
#[cfg(not(client_only))]
mod updates;

#[cfg(client_only)]
pub use mobile::run;

#[cfg(not(client_only))]
use onyx_core::chats::ChatService;
#[cfg(not(client_only))]
use onyx_core::download::DownloadManager;
#[cfg(not(client_only))]
use onyx_core::paths::default_locations;
#[cfg(not(client_only))]
use onyx_core::providers::ProviderService;
#[cfg(not(client_only))]
use onyx_core::remote::{self, EventBus, RemoteClient, RemoteHost};
#[cfg(not(client_only))]
use onyx_core::secrets::KeyringStore;
#[cfg(not(client_only))]
use onyx_core::server::ServerManager;
#[cfg(not(client_only))]
use state::AppState;
#[cfg(not(client_only))]
use std::sync::atomic::AtomicBool;
#[cfg(not(client_only))]
use std::sync::{Arc, Mutex};
#[cfg(not(client_only))]
use tauri::{Manager, RunEvent, WindowEvent};

/// Starts the Onyx Studio desktop app.
#[cfg(not(client_only))]
pub fn run() {
    // P27: the Windows uninstaller runs this program once to remove what the user ticked, then exits.
    let args: Vec<String> = std::env::args().collect();
    if let Some(code) = onyx_core::uninstall::run_from_args(&args) {
        std::process::exit(code);
    }
    // P40: `--server` runs the host with no window. One host per data folder: a second one is refused here,
    // before anything starts, with a plain message.
    let server_args = onyx_core::servermode::ServerArgs::parse(&args);
    let server_lock = if server_args.server {
        // No data folder: say so plainly and stop (a relative path would put the lock in the wrong place).
        let Ok(dir) = default_locations().map(|l| l.app) else {
            server_mode::print_out(onyx_core::servermode::NO_DATA_FOLDER);
            std::process::exit(1);
        };
        match onyx_core::servermode::InstanceLock::acquire(&dir) {
            Ok(lock) => Some(lock),
            Err(e) => {
                server_mode::print_out(&e.to_string());
                onyx_core::servermode::log_line(
                    &dir,
                    &format!("Server mode refused to start: {e}"),
                );
                std::process::exit(1);
            }
        }
    } else {
        None
    };
    // Linux: the window toolkit still starts in server mode (accepted for 0.6), so without a display say so
    // plainly instead of crashing inside it.
    #[cfg(target_os = "linux")]
    if server_args.server {
        if let Some(msg) =
            onyx_core::servermode::display_problem(&|k| std::env::var_os(k), &|p| p.exists())
        {
            server_mode::print_out(msg);
            if let Ok(l) = default_locations() {
                onyx_core::servermode::log_line(
                    &l.app,
                    &format!("Server mode didn't start: {msg}"),
                );
            }
            std::process::exit(1);
        }
    }
    let server_lock = Mutex::new(server_lock);
    let mut builder = tauri::Builder::default();
    if !server_args.server {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            power_os::show_main(app)
        }));
    }
    let mut context = tauri::generate_context!();
    if server_args.server {
        context.config_mut().app.windows.clear();
    }
    let app = builder
        // P42: the Python sandbox's own address and strict policy (the app window never allows eval).
        .register_asynchronous_uri_scheme_protocol(sandbox_scheme::SCHEME, sandbox_scheme::handle)
        .on_page_load(sandbox_scheme::on_page_load)
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        // P18: app updates from GitHub releases (see updates.rs).
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(updates::UpdateState::default())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--hidden"]),
        ))
        .setup(move |app| {
            // P43: Linux's web view denies the microphone unless the app answers; allow it only for the button.
            #[cfg(target_os = "linux")]
            if let Some(w) = app.get_webview_window("main") {
                mic::install(&w);
            }
            let hidden = std::env::args().any(|a| a == "--hidden") || server_args.server;
            let handle = app.handle().clone();
            let locations = default_locations()?;
            // P27: keep the uninstaller's list of folders current (also for installs from before it existed).
            if let Ok(chosen) = onyx_core::paths::load_locations() {
                onyx_core::paths::sync_uninstall_ini(&chosen);
            }
            let bus = EventBus::default();
            app.manage(bus.clone());
            // P40: the one host for this data folder. The app takes the lock too (without it, because a
            // server-mode host already has it, this app doesn't start sharing or the control channel).
            let host_lock = match server_lock.lock().unwrap().take() {
                Some(l) => Some(l),
                None => onyx_core::servermode::InstanceLock::acquire(&locations.app).ok(),
            };
            let is_host = host_lock.is_some();
            if !is_host {
                // Server mode already hosts this data folder: this window says so on the Devices page
                // (`get_host_elsewhere`) and refuses sharing and device changes there.
                onyx_core::servermode::log_line(
                    &locations.app,
                    "The app opened while server mode hosts this PC; sharing stays with server mode",
                );
            }
            app.manage(state::HostLock(host_lock));
            app.manage(state::ControlHandle(Mutex::new(None)));
            let control_bus = bus.clone();
            let downloads = DownloadManager::new(
                locations.app.clone(),
                Arc::new(KeyringStore),
                events::download_emitter(handle.clone()),
            )?;
            let server = ServerManager::new(events::server_emitter(handle.clone()))?;
            let providers = Arc::new(ProviderService::new(&locations.app, Arc::new(KeyringStore)));
            let local_server = server.clone();
            let chats = Arc::new(ChatService::new(
                &locations.app,
                providers.clone(),
                Arc::new(KeyringStore),
                Arc::new(move || {
                    format!(
                        "http://127.0.0.1:{}",
                        local_server.status().port.unwrap_or(8080)
                    )
                }),
            ));
            chats.sandbox().set_asker(events::sandbox_asker(handle.clone()));
            #[cfg(not(client_only))]
            {
                let ready_handle = handle.clone();
                chats.set_local_ready(Arc::new(move |model: String| {
                    let h = ready_handle.clone();
                    Box::pin(async move { commands::ensure_local_ready(&h, model).await })
                }));
            }
            let hours_dir = locations.app.clone();
            let hours_ok = Arc::new(move || {
                onyx_core::power::load_power(&hours_dir)
                    .map(|p| onyx_core::power::within_device_hours_now(&p.device_hours))
                    .unwrap_or(true)
            });
            let remote_host = RemoteHost::new(
                &locations.app,
                Arc::new(commands::TauriDispatcher::new(handle.clone())),
                bus,
                hours_ok,
            )?;
            let remote_client = RemoteClient::new(&locations.app, Arc::new(KeyringStore));
            app.manage(commands::Services {
                chats,
                providers,
                remote_host: remote_host.clone(),
                remote_client,
                forwarder: Mutex::new(None),
            });
            // Sharing carries on from last time, and keep-awake follows whether any device is paired.
            let share_dir = locations.app.clone();
            let share_handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                if is_host {
                    // The `onyx` command's local channel (127.0.0.1 only, secret token in the data folder).
                    match onyx_core::control::ControlServer::start(
                        &share_dir,
                        Arc::new(commands::OwnerDispatcher::new(share_handle.clone())),
                        control_bus,
                    )
                    .await
                    {
                        Ok(c) => {
                            *share_handle.state::<state::ControlHandle>().0.lock().unwrap() = Some(c)
                        }
                        Err(e) => onyx_core::servermode::log_line(
                            &share_dir,
                            &format!("The onyx command's channel didn't start: {e}"),
                        ),
                    }
                }
                if server_args.server {
                    if let Err(e) = server_mode::start_hosting(&share_dir, &remote_host, server_args).await {
                        server_mode::print_out(&format!("Onyx Studio couldn't start sharing: {e}"));
                        onyx_core::servermode::log_line(&share_dir, &format!("Sharing didn't start: {e}"));
                        share_handle.exit(1);
                        return;
                    }
                } else if is_host
                    && remote::get_sharing(&share_dir).unwrap_or(false)
                    && remote_host.start(remote::PORT).await.is_err()
                {
                    let _ = remote::save_sharing(&share_dir, false);
                }
                loop {
                    let paired = remote_host.address().is_some() && remote_host.device_count() > 0;
                    share_handle
                        .state::<AppState>()
                        .devices_paired
                        .store(paired, std::sync::atomic::Ordering::Relaxed);
                    tokio::time::sleep(std::time::Duration::from_secs(10)).await;
                }
            });
            app.manage(AppState {
                downloads: downloads.clone(),
                server,
                vram_total_mib: Mutex::new(None),
                devices_paired: AtomicBool::new(false),
                started_by_os: hidden,
                is_host,
            });
            // Downloads that were running when the app was closed carry on.
            tauri::async_runtime::spawn(async move {
                let _ = downloads.resume_pending();
            });
            // Look for a newer Basalt once a day (GitHub only; the setting can turn it off).
            let update_handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_secs(60)).await;
                loop {
                    commands::daily_update_check(&update_handle).await;
                    // P37: the same daily rhythm looks for newer versions of the downloaded models.
                    commands::daily_model_check(&update_handle).await;
                    tokio::time::sleep(std::time::Duration::from_secs(30 * 60)).await;
                }
            });
            if server_args.server {
                power_os::setup_headless(app);
                server_mode::exit_on_signals(app.handle().clone());
            } else {
                power_os::setup(app, hidden)?;
            }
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
            commands::get_locations,
            commands::get_install_dir,
            commands::set_locations,
            commands::get_setup_state,
            commands::save_setup_state,
            commands::pick_folder,
            commands::has_hf_token,
            commands::open_folder,
            commands::open_logs_folder,
            commands::get_hardware_report,
            commands::list_drives,
            commands::install_basalt,
            commands::get_install_status,
            commands::get_basalt_update_state,
            commands::check_basalt_update,
            commands::set_basalt_auto_check,
            commands::update_basalt,
            commands::rollback_basalt,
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
            commands::search_hf_models,
            commands::get_community_warning,
            commands::accept_community_warning,
            commands::get_model_updates,
            commands::check_model_updates,
            commands::update_model,
            commands::list_cleanup,
            commands::remove_cleanup,
            commands::get_router,
            commands::save_router,
            commands::scan_existing,
            commands::cancel_scan,
            commands::inspect_engine_folder,
            commands::adopt_basalt,
            commands::repair_adopted_basalt,
            commands::scan_models_folder,
            commands::adopt_models,
            commands::check_official_model,
            commands::move_models_folder,
            commands::cancel_move_models,
            commands::run_speed_test,
            commands::get_speed_history,
            commands::get_fit,
            commands::get_pack_fits,
            commands::get_hf_details,
            commands::start_bench,
            commands::cancel_bench,
            commands::get_more_speed_info,
            commands::preview_gpu_modes,
            commands::preview_max_running,
            commands::start_autotune,
            commands::cancel_autotune,
            commands::get_autotune_state,
            commands::keep_autotune,
            commands::discard_autotune,
            commands::undo_autotune,
            commands::prepare_bench_share,
            commands::open_external_url,
            commands::get_trusted_link_sites,
            commands::add_trusted_link_site,
            commands::reset_trusted_link_sites,
            commands::recommend,
            commands::start_server,
            commands::stop_server,
            commands::get_server_status,
            commands::get_server_log,
            commands::get_settings,
            commands::save_settings,
            commands::preview_settings,
            commands::get_memory_advice,
            commands::get_basalt_config,
            commands::get_power_settings,
            commands::save_power_settings,
            commands::get_metrics,
            commands::list_projects,
            commands::save_project,
            commands::delete_project,
            commands::add_project_file,
            commands::remove_project_file,
            commands::list_chats,
            commands::get_chat,
            commands::save_chat,
            commands::delete_chat,
            commands::send_message,
            commands::stop_generation,
            commands::answer_tool_call,
            commands::pending_tool_calls,
            commands::sandbox_result,
            commands::sandbox_input_files,
            commands::get_sandbox_folder,
            commands::set_sandbox_folder,
            commands::get_tool_settings,
            commands::get_mcp_summary,
            commands::list_mcp_servers,
            commands::add_mcp_server,
            commands::remove_mcp_server,
            commands::set_mcp_enabled,
            commands::confirm_mcp_server,
            commands::set_mcp_tool_policy,
            commands::check_mcp_server,
            commands::preview_mcp_import,
            commands::get_answer_format,
            commands::save_answer_format,
            commands::compare_message,
            commands::save_tool_settings,
            commands::get_connect_info,
            commands::write_connect_config,
            commands::edit_message,
            commands::regenerate_message,
            commands::select_branch,
            commands::search_chats,
            commands::export_chat,
            commands::list_instructions,
            commands::save_instruction,
            commands::delete_instruction,
            commands::duplicate_instruction,
            commands::export_instruction,
            commands::import_instructions,
            commands::save_export_file,
            commands::list_providers,
            commands::connect_provider,
            commands::disconnect_provider,
            commands::list_cloud_models,
            commands::list_image_models,
            commands::estimate_image_cost,
            commands::make_picture,
            commands::read_attachment,
            commands::save_binary_file,
            commands::get_speech_status,
            commands::download_speech_model,
            commands::remove_speech_model,
            commands::transcribe_audio,
            commands::arm_microphone,
            commands::get_role,
            commands::set_role,
            commands::get_sharing,
            commands::set_sharing,
            commands::set_devices_cloud,
            commands::start_pairing,
            commands::pair_with_host,
            commands::pair_with_qr,
            commands::get_paired_host,
            commands::forget_host,
            commands::list_devices,
            commands::remove_device,
            commands::set_device_manage,
            commands::get_host_elsewhere,
            commands::get_server_autostart,
            commands::set_server_autostart,
            commands::get_onyx_command,
            commands::set_onyx_command,
            commands::find_hosts,
            commands::remote_call,
            commands::remote_events,
            // P18: app updates
            updates::check_for_update,
            updates::download_update,
            updates::restart_to_update,
            updates::open_release_page,
            updates::get_update_settings,
            updates::save_update_settings,
        ])
        .build(context)
        .expect("error while building Onyx Studio");

    app.run(move |handle, event| {
        // Server mode has no window, so nothing closing should end it; only `exit` (a signal) does.
        if let RunEvent::ExitRequested {
            api, code: None, ..
        } = &event
        {
            if server_args.server {
                api.prevent_exit();
            }
        }
        if let RunEvent::Exit = event {
            if let Some(c) = handle.try_state::<state::ControlHandle>() {
                if let Some(server) = c.0.lock().unwrap().take() {
                    server.stop();
                }
            }
            // Stop the AI we started when the app quits.
            if let Some(state) = handle.try_state::<AppState>() {
                let _ = tauri::async_runtime::block_on(state.server.stop_server());
            }
            // Programs started for MCP connections stop with the app.
            if let Some(services) = handle.try_state::<commands::Services>() {
                tauri::async_runtime::block_on(services.chats.mcp().stop_all());
            }
        }
    });
}
