//! Operating-system side of power features: start with the computer, tray icon, keep-awake while
//! sharing, and freeing the graphics card while a game is in front.

use crate::commands::{current_locations, start_server_impl};
use crate::state::AppState;
use onyx_core::power::{self, GameAction, GameWatch, IdleMode};
use onyx_core::server::ServerState;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager};
use tauri_plugin_autostart::ManagerExt;

const LOOK_EVERY: Duration = Duration::from_secs(10);
const GAME_HOLD_SECS: u32 = 30;

/// Turns "start with the computer" on or off. The app is launched with `--hidden`, so it starts in the tray.
pub fn apply_autostart(app: &AppHandle, enabled: bool) {
    let launcher = app.autolaunch();
    let _ = if enabled {
        launcher.enable()
    } else {
        launcher.disable()
    };
}

/// Shows and focuses the main window. With "while the window is open" memory mode this also reloads the model.
pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
    if idle_mode() == Some(IdleMode::WhileOpen) {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let state = app.state::<AppState>();
            if state.server.status().state == ServerState::Asleep {
                let _ = state.server.load().await;
            }
        });
    }
}

/// Hides the main window to the tray. With "while the window is open" memory mode this also frees the model.
pub fn hide_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.hide();
    }
    if idle_mode() == Some(IdleMode::WhileOpen) {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let state = app.state::<AppState>();
            if state.server.status().state == ServerState::Running {
                let _ = state.server.unload().await;
            }
        });
    }
}

fn idle_mode() -> Option<IdleMode> {
    let loc = current_locations().ok()?;
    power::load_power(&loc.app).ok().map(|p| p.idle_mode)
}

/// Whether closing the window should hide it to the tray.
pub fn close_hides_to_tray() -> bool {
    current_locations()
        .ok()
        .and_then(|l| power::load_power(&l.app).ok())
        .is_some_and(|p| p.start_with_os)
}

/// Sets up the tray icon and the background watcher.
pub fn setup(app: &tauri::App, started_hidden: bool) -> Result<(), Box<dyn std::error::Error>> {
    let handle = app.handle().clone();
    if started_hidden {
        let open = current_locations()
            .ok()
            .and_then(|l| power::load_power(&l.app).ok())
            .is_some_and(|p| p.open_window_at_start);
        if !open {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.hide();
            }
        }
    }
    // A missing tray (for example no system tray on this Linux desktop) must not stop the app.
    if let Err(e) = build_tray(&handle) {
        eprintln!("Onyx Studio: no tray icon ({e})");
    }
    spawn_watcher(handle);
    Ok(())
}

/// Server mode: no window and no tray, only the watcher (games, keep-awake while devices are paired).
pub fn setup_headless(app: &tauri::App) {
    spawn_watcher(app.handle().clone());
}

fn build_tray(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let open = MenuItem::with_id(app, "open", "Open Onyx Studio", true, None::<&str>)?;
    let toggle = MenuItem::with_id(app, "toggle", "Start or stop the AI", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &toggle, &quit])?;
    let mut builder = TrayIconBuilder::with_id("main")
        .tooltip("Onyx Studio")
        .menu(&menu)
        .show_menu_on_left_click(false);
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => show_main(app),
            "toggle" => {
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    let state = app.state::<AppState>();
                    match state.server.status().state {
                        ServerState::Stopped | ServerState::Crashed => {
                            let _ = start_server_impl(&state, None, false).await;
                        }
                        _ => {
                            let _ = state.server.stop_server().await;
                        }
                    }
                });
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let tauri::tray::TrayIconEvent::Click {
                button: tauri::tray::MouseButton::Left,
                button_state: tauri::tray::MouseButtonState::Up,
                ..
            } = event
            {
                show_main(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

/// One thread that looks every ten seconds: is a game in front, and should the PC stay awake for shared devices?
fn spawn_watcher(app: AppHandle) {
    std::thread::spawn(move || {
        let mut game = GameWatch::new(LOOK_EVERY.as_secs() as u32, GAME_HOLD_SECS);
        let mut awake: Option<keepawake::KeepAwake> = None;
        loop {
            std::thread::sleep(LOOK_EVERY);
            let Some(settings) = current_locations()
                .ok()
                .and_then(|l| power::load_power(&l.app).ok())
            else {
                continue;
            };
            let state = app.state::<AppState>();

            let in_front = settings.free_gpu_for_games && fullscreen_other_program();
            match game.observe(in_front) {
                GameAction::Unload => {
                    if state.server.status().state == ServerState::Running {
                        let _ = tauri::async_runtime::block_on(state.server.unload());
                    }
                }
                GameAction::Reload => {
                    let _ = tauri::async_runtime::block_on(state.server.load());
                }
                GameAction::Nothing => {}
            }

            let (day, minutes) = power::local_day_and_minutes();
            let want = power::should_keep_awake(
                &settings,
                state.devices_paired.load(Ordering::Relaxed),
                day,
                minutes,
            );
            if want && awake.is_none() {
                awake = keepawake::Builder::default()
                    .idle(true)
                    .sleep(true)
                    .reason("Sharing your AI with your devices")
                    .app_name("Onyx Studio")
                    .app_reverse_domain("com.tuvima.onyxstudio")
                    .create()
                    .ok();
            } else if !want {
                awake = None;
            }
        }
    });
}

/// Whether the window in front belongs to another program and covers a whole screen (a game or full-screen video).
#[cfg(windows)]
pub fn fullscreen_other_program() -> bool {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId,
    };
    // SAFETY: plain Win32 queries about the foreground window, with correctly sized out-parameters.
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid as *mut u32));
        if pid == std::process::id() {
            return false;
        }
        // The desktop itself covers the screen but is not a game.
        let mut class = [0u16; 64];
        let len = GetClassNameW(hwnd, &mut class).max(0) as usize;
        let class = String::from_utf16_lossy(&class[..len]);
        if matches!(class.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd") {
            return false;
        }
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return false;
        }
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return false;
        }
        let m = info.rcMonitor;
        rect.left <= m.left && rect.top <= m.top && rect.right >= m.right && rect.bottom >= m.bottom
    }
}

/// Game detection is Windows-only for now.
#[cfg(not(windows))]
pub fn fullscreen_other_program() -> bool {
    false
}
