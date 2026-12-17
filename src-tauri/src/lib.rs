//! Onyx Studio Tauri shell: builder, plugins and command registration.

mod commands;
mod events;

/// Starts the Onyx Studio desktop app.
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|_app, _args, _cwd| {}))
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            commands::get_app_info,
            commands::get_hardware_report,
            commands::list_drives,
            commands::install_basalt,
            commands::get_install_status,
            commands::run_doctor,
            commands::install_ffmpeg,
            commands::get_ffmpeg_status,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Onyx Studio");
}
