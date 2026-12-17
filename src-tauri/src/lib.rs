//! Onyx Studio Tauri shell: builder, plugins and command registration.

mod commands;

/// Starts the Onyx Studio desktop app.
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|_app, _args, _cwd| {}))
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![commands::get_app_info])
        .run(tauri::generate_context!())
        .expect("error while running Onyx Studio");
}
