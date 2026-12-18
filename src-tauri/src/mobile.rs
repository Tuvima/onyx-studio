//! The phone apps (Android and iOS): a client only. The AI runs on your PC (found on the home network and
//! paired with a code or QR code) or in a cloud service you connected with your own key. Nothing here
//! installs, starts or downloads anything on the phone.

use crate::commands;
use onyx_core::chats::ChatService;
use onyx_core::paths::default_locations;
use onyx_core::providers::ProviderService;
use onyx_core::remote::{EventBus, RemoteClient};
use onyx_core::secrets::KeyringStore;
use std::sync::{Arc, Mutex};
use tauri::Manager;

/// Starts the Onyx Studio phone app.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // P42: Python runs on the phone, in the same isolated sandbox address as on the PC.
    let builder = tauri::Builder::default()
        .register_asynchronous_uri_scheme_protocol(
            crate::sandbox_scheme::SCHEME,
            crate::sandbox_scheme::handle,
        )
        .on_page_load(crate::sandbox_scheme::on_page_load)
        .plugin(tauri_plugin_opener::init());
    // The camera scanner for the pairing QR code (only exists on phones).
    #[cfg(mobile)]
    let builder = builder.plugin(tauri_plugin_barcode_scanner::init());
    builder
        .setup(|app| {
            // The phone's own private folder for the app (the desktop folders do not exist there).
            #[cfg(mobile)]
            onyx_core::paths::set_data_dir_override(app.path().app_local_data_dir()?);
            let locations = default_locations()?;
            app.manage(EventBus::default());
            let providers = Arc::new(ProviderService::new(&locations.app, Arc::new(KeyringStore)));
            // No AI runs on a phone; chats use the paired PC or a cloud model, so this address is never used.
            let chats = Arc::new(ChatService::new(
                &locations.app,
                providers.clone(),
                Arc::new(KeyringStore),
                Arc::new(|| "http://127.0.0.1:8080".to_string()),
            ));
            app.manage(commands::Services {
                chats,
                providers,
                remote_client: RemoteClient::new(&locations.app, Arc::new(KeyringStore)),
                forwarder: Mutex::new(None),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_app_info,
            commands::get_setup_state,
            commands::save_setup_state,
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
            commands::compare_message,
            commands::stop_generation,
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
            commands::list_providers,
            commands::connect_provider,
            commands::disconnect_provider,
            commands::list_cloud_models,
            commands::list_image_models,
            commands::estimate_image_cost,
            commands::make_picture,
            commands::read_attachment,
            commands::get_role,
            commands::pair_with_host,
            commands::pair_with_qr,
            commands::get_paired_host,
            commands::forget_host,
            commands::find_hosts,
            commands::remote_call,
            commands::remote_events,
            commands::open_external_url,
            commands::get_trusted_link_sites,
            commands::add_trusted_link_site,
            commands::reset_trusted_link_sites,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Onyx Studio");
}

#[cfg(test)]
mod tests {
    /// The phone app registers only client commands: nothing that installs, starts, downloads or
    /// changes power settings on the device may be reachable from its screens.
    #[test]
    fn host_only_commands_are_not_registered_on_the_phone() {
        let src = include_str!("mobile.rs");
        let list = src
            .split("generate_handler![")
            .nth(1)
            .and_then(|s| s.split(']').next())
            .unwrap();
        for host_only in [
            "install_basalt",
            "run_doctor",
            "start_server",
            "stop_server",
            "start_download",
            "delete_model",
            "move_models_folder",
            "get_hardware_report",
            "save_power_settings",
            "set_sharing",
            "start_pairing",
            "pick_folder",
            "open_folder",
            "check_for_update",
            "set_role",
            "get_install_dir",
            "set_locations",
            "get_locations",
            "scan_existing",
            "cancel_scan",
            "inspect_engine_folder",
            "adopt_basalt",
            "repair_adopted_basalt",
            "scan_models_folder",
            "adopt_models",
            "check_official_model",
            "get_install_status",
            "install_ffmpeg",
            "start_bench",
            "cancel_bench",
            "prepare_bench_share",
            "save_export_file",
            // P33/P35: tools run on the PC (its folders, its approval), and the phone only answers the card
            // through `remote_call`. Folder settings and the Connect-an-app screen are PC-only.
            "answer_tool_call",
            "pending_tool_calls",
            "sandbox_result",
            "sandbox_input_files",
            "get_sandbox_folder",
            "set_sandbox_folder",
            "get_tool_settings",
            "save_tool_settings",
            // P34/P36: connections and the answer format are managed on the PC; a phone reads them through
            // `remote_call` and uses the PC's connections through the chat.
            "get_mcp_summary",
            "list_mcp_servers",
            "add_mcp_server",
            "remove_mcp_server",
            "set_mcp_enabled",
            "confirm_mcp_server",
            "set_mcp_tool_policy",
            "check_mcp_server",
            "preview_mcp_import",
            "get_answer_format",
            "save_answer_format",
            "get_connect_info",
            "write_connect_config",
            // P37/P39: finding, updating and tidying models, and choosing which ones stay ready, happen on the
            // PC that holds them. A phone only reads which models are ready (through `remote_call`).
            "search_hf_models",
            "get_community_warning",
            "accept_community_warning",
            "get_model_updates",
            "check_model_updates",
            "update_model",
            "list_cleanup",
            "remove_cleanup",
            "get_router",
            "save_router",
            // P38: graphics cards, several requests at once and Auto-tune change the PC that runs the AI.
            "get_more_speed_info",
            "preview_gpu_modes",
            "preview_max_running",
            "start_autotune",
            "cancel_autotune",
            "get_autotune_state",
            "keep_autotune",
            "discard_autotune",
            "undo_autotune",
            // P40/P41: managing a PC from a phone goes through `remote_call` (the PC checks "Can manage this
            // PC"); the marks, server mode and the onyx command are set on the PC itself.
            "set_device_manage",
            "get_server_autostart",
            "set_server_autostart",
            "get_onyx_command",
            "set_onyx_command",
            "list_devices",
            "remove_device",
            "get_host_elsewhere",
            // P43: speech is turned into text on a computer with whisper.cpp; phones hide the microphone button.
            "get_speech_status",
            "download_speech_model",
            "remove_speech_model",
            "transcribe_audio",
            "arm_microphone",
            // A desktop save dialog; phones share the picture instead.
            "save_binary_file",
        ] {
            assert!(
                !list.contains(host_only),
                "{host_only} must not be on the phone"
            );
        }
        // P31/P32: chat basics and saved instructions are client features and work on the phone.
        for client in [
            "compare_message",
            "edit_message",
            "regenerate_message",
            "select_branch",
            "search_chats",
            "export_chat",
            "list_instructions",
            "save_instruction",
            "delete_instruction",
            "duplicate_instruction",
            "export_instruction",
            "import_instructions",
            // P44: pictures from the phone's own cloud connections (or the PC's, if the owner allowed it).
            "list_image_models",
            "estimate_image_cost",
            "make_picture",
            "read_attachment",
        ] {
            assert!(list.contains(client), "{client} must be on the phone");
        }
        assert!(list.contains("pair_with_qr"));
        assert!(list.contains("remote_call"));
        // Links open in the phone's own browser, after the "Open this page?" question.
        assert!(list.contains("open_external_url"));
        for c in [
            "get_trusted_link_sites",
            "add_trusted_link_site",
            "reset_trusted_link_sites",
        ] {
            assert!(list.contains(c), "{c}");
        }
    }
}
