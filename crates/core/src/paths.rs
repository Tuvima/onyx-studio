//! Where Onyx Studio keeps its files.

use crate::error::{OnyxError, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The main folders Onyx Studio uses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Locations {
    /// App data folder: holds `config/`, `logs/`, `chats/`.
    pub app: PathBuf,
    /// Basalt engine folder: one sub-folder per version.
    pub basalt: PathBuf,
    /// Model folder (user-chosen; defaults to `<app>/models`).
    pub models: PathBuf,
}

/// Where Onyx Studio keeps things by default.
///
/// `app` is the data folder (settings, chats, logs). `install_dir` is set when everything defaults
/// to the folder the app was installed in (`<install>\data`, `<install>\basalt`, `<install>\models`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub app: PathBuf,
    pub install_dir: Option<PathBuf>,
}

/// Picks the default layout.
///
/// - An existing install (the old per-user data folder already has `config/locations.json`) keeps using it.
/// - Otherwise, when the install folder can be written by the user, everything goes inside it.
/// - Otherwise (Program Files, Linux, macOS) the standard per-user data folder is used.
pub fn resolve_layout(
    legacy: &Path,
    install_dir: Option<&Path>,
    writable: &dyn Fn(&Path) -> bool,
) -> Layout {
    if locations_file(legacy).is_file() {
        return Layout {
            app: legacy.to_path_buf(),
            install_dir: None,
        };
    }
    if let Some(i) = install_dir.filter(|i| writable(i)) {
        return Layout {
            app: i.join("data"),
            install_dir: Some(i.to_path_buf()),
        };
    }
    Layout {
        app: legacy.to_path_buf(),
        install_dir: None,
    }
}

/// Whether a folder can be written to by the current user.
pub fn dir_is_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".onyx-write-test-{}", std::process::id()));
    let ok = std::fs::write(&probe, b"ok").is_ok();
    let _ = std::fs::remove_file(probe);
    ok
}

/// The folder the app runs from, on Windows release builds only (development runs and other systems use the standard folders).
fn install_candidate() -> Option<PathBuf> {
    if cfg!(windows) && !cfg!(debug_assertions) {
        std::env::current_exe()
            .ok()?
            .parent()
            .map(Path::to_path_buf)
    } else {
        None
    }
}

/// The layout in use (worked out once per run).
pub fn layout() -> Result<Layout> {
    static LAYOUT: std::sync::OnceLock<Layout> = std::sync::OnceLock::new();
    if let Some(l) = LAYOUT.get() {
        return Ok(l.clone());
    }
    let legacy = legacy_data_dir()?;
    let l = resolve_layout(&legacy, install_candidate().as_deref(), &dir_is_writable);
    Ok(LAYOUT.get_or_init(|| l).clone())
}

/// The folder Onyx Studio was installed in, when everything lives there by default.
pub fn install_dir() -> Option<PathBuf> {
    layout().ok().and_then(|l| l.install_dir)
}

/// Default Basalt and models folders for an app data folder.
fn default_children(app: &Path) -> (PathBuf, PathBuf) {
    if let Some(i) = layout()
        .ok()
        .filter(|l| l.app == app)
        .and_then(|l| l.install_dir)
    {
        return (i.join("basalt"), i.join("models"));
    }
    (app.join("basalt"), app.join("models"))
}

/// Builds the locations from the default layout.
pub fn default_locations() -> Result<Locations> {
    let app = default_data_dir()?;
    let (basalt, models) = default_children(&app);
    Ok(Locations {
        app,
        basalt,
        models,
    })
}

static DATA_DIR_OVERRIDE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Sets the app data folder for this run. The phone apps use it for the app's private folder, which the
/// operating system chooses (the desktop folders below do not exist there). Only the first call counts,
/// and it must come before anything asks for the locations.
pub fn set_data_dir_override(dir: PathBuf) {
    let _ = DATA_DIR_OVERRIDE.set(dir);
}

/// The standard per-user app data folder.
///
/// Windows: `%LOCALAPPDATA%\Tuvima\Onyx Studio\data`.
pub fn legacy_data_dir() -> Result<PathBuf> {
    if let Some(dir) = DATA_DIR_OVERRIDE.get() {
        return Ok(dir.clone());
    }
    let dirs = directories::ProjectDirs::from("com", "Tuvima", "Onyx Studio")
        .ok_or(OnyxError::NoDataFolder)?;
    Ok(dirs.data_local_dir().to_path_buf())
}

/// The app data folder in use: `<install folder>\data` for a fresh Windows install, else the standard folder.
pub fn default_data_dir() -> Result<PathBuf> {
    Ok(layout()?.app)
}

/// What Onyx Studio keeps directly inside its data folder (settings, chats, their files, logs, downloaded
/// installers, tools). The uninstaller removes only these when the data folder is one the user picked.
pub const DATA_ENTRIES: [&str; 7] = [
    "config",
    "chats",
    "attachments",
    "logs",
    "downloads",
    "tools",
    "speech",
];

/// Where the chosen locations are remembered: `<app data>/config/locations.json`.
pub fn locations_file(app: &Path) -> PathBuf {
    app.join("config").join("locations.json")
}

/// The locations in use: the defaults, with any Basalt or models folder the user chose.
/// The app data folder itself is fixed (it holds this file).
pub fn load_locations() -> Result<Locations> {
    let mut loc = default_locations()?;
    let saved: serde_json::Value =
        crate::store::load_json(&locations_file(&loc.app)).unwrap_or_default();
    if let Some(b) = saved["basalt"].as_str().filter(|b| !b.is_empty()) {
        loc.basalt = PathBuf::from(b);
    }
    if let Some(m) = saved["models"].as_str().filter(|m| !m.is_empty()) {
        loc.models = PathBuf::from(m);
    }
    Ok(loc)
}

/// Creates the Basalt and models folders, checks they can be written to, and remembers them.
pub fn save_locations(app: &Path, basalt: &Path, models: &Path) -> Result<Locations> {
    for (what, dir) in [("the Basalt folder", basalt), ("the models folder", models)] {
        std::fs::create_dir_all(dir).map_err(|e| {
            crate::error::OnyxError::Invalid(format!(
                "Onyx Studio couldn't create {what} at {}: {e}",
                dir.display()
            ))
        })?;
        let probe = dir.join(".onyx-write-test");
        std::fs::write(&probe, b"ok").map_err(|_| {
            crate::error::OnyxError::Invalid(format!(
                "Onyx Studio can't save files in {what} at {}. Pick a folder you own.",
                dir.display()
            ))
        })?;
        let _ = std::fs::remove_file(probe);
    }
    let value = serde_json::json!({ "basalt": basalt, "models": models });
    crate::store::save_json(&locations_file(app), &value)?;
    let _ = write_uninstall_ini(app, basalt, models);
    Ok(Locations {
        app: app.to_path_buf(),
        basalt: basalt.to_path_buf(),
        models: models.to_path_buf(),
    })
}

/// Remembers a new models folder and keeps the Basalt folder the user chose (or the default) as it was.
pub fn set_models_location(app: &Path, models: &Path) -> Result<Locations> {
    let saved: serde_json::Value =
        crate::store::load_json(&locations_file(app)).unwrap_or_default();
    let basalt = saved["basalt"]
        .as_str()
        .filter(|b| !b.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| default_children(app).0);
    save_locations(app, &basalt, models)
}

/// Where the uninstaller looks for the three folders: `<app data>/config/uninstall.ini`.
pub fn uninstall_ini_file(app: &Path) -> PathBuf {
    app.join("config").join("uninstall.ini")
}

/// Tells the uninstaller where Onyx Studio's folders are (`BasaltDir`, `ModelsDir`, `DataDir`).
/// Written as UTF-16 with a byte-order mark so Windows reads folder names with any letters.
pub fn write_uninstall_ini(app: &Path, basalt: &Path, models: &Path) -> Result<()> {
    let text = format!(
        "[Onyx]\r\nBasaltDir={}\r\nModelsDir={}\r\nDataDir={}\r\n",
        basalt.display(),
        models.display(),
        app.display()
    );
    let mut bytes = vec![0xFF, 0xFE];
    for u in text.encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    let file = uninstall_ini_file(app);
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = file.with_extension("ini.tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, &file)?;
    Ok(())
}

/// Keeps `uninstall.ini` in step with the folders in use. Call at start.
pub fn sync_uninstall_ini(loc: &Locations) {
    let _ = write_uninstall_ini(&loc.app, &loc.basalt, &loc.models);
}

/// The wizard's saved progress (shape owned by the setup screens): `<app data>/config/setup.json`.
pub fn load_setup_state(app: &Path) -> serde_json::Value {
    crate::store::load_json(&app.join("config").join("setup.json"))
        .unwrap_or(serde_json::Value::Null)
}

/// Saves the wizard's progress.
pub fn save_setup_state(app: &Path, state: &serde_json::Value) -> Result<()> {
    crate::store::save_json(&app.join("config").join("setup.json"), state)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locations_are_nested_under_app_dir() {
        let loc = default_locations().unwrap();
        assert!(loc.basalt.starts_with(&loc.app));
        assert!(loc.models.starts_with(&loc.app));
    }
    #[test]
    fn save_locations_creates_and_remembers_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let app = tmp.path().join("app");
        let basalt = tmp.path().join("engine");
        let models = tmp.path().join("models here");
        let loc = save_locations(&app, &basalt, &models).unwrap();
        assert!(basalt.is_dir() && models.is_dir());
        assert_eq!(loc.models, models);
        let saved: serde_json::Value = crate::store::load_json(&locations_file(&app)).unwrap();
        assert_eq!(saved["basalt"].as_str().unwrap(), basalt.to_str().unwrap());
    }

    #[test]
    fn m5_moving_models_keeps_a_custom_basalt_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let app = tmp.path().join("app");
        let basalt = tmp.path().join("my engine");
        save_locations(&app, &basalt, &tmp.path().join("m1")).unwrap();
        let moved = set_models_location(&app, &tmp.path().join("m2")).unwrap();
        assert_eq!(moved.basalt, basalt);
        let saved: serde_json::Value = crate::store::load_json(&locations_file(&app)).unwrap();
        assert_eq!(saved["basalt"].as_str().unwrap(), basalt.to_str().unwrap());
        assert_eq!(
            saved["models"].as_str().unwrap(),
            tmp.path().join("m2").to_str().unwrap()
        );
    }

    #[test]
    fn setup_state_round_trips() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(load_setup_state(tmp.path()).is_null());
        let v = serde_json::json!({"step": 3, "done": false});
        save_setup_state(tmp.path(), &v).unwrap();
        assert_eq!(load_setup_state(tmp.path()), v);
    }

    fn read_ini(p: &Path) -> String {
        let b = std::fs::read(p).unwrap();
        assert_eq!(&b[..2], &[0xFF, 0xFE]);
        let units: Vec<u16> = b[2..]
            .chunks(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16(&units).unwrap()
    }

    #[test]
    fn p27_fresh_install_goes_where_the_app_was_installed() {
        let tmp = tempfile::tempdir().unwrap();
        let (legacy, install) = (
            tmp.path().join("legacy"),
            tmp.path().join("Apps/Onyx Studio"),
        );
        let l = resolve_layout(&legacy, Some(&install), &|_| true);
        assert_eq!(l.app, install.join("data"));
        assert_eq!(l.install_dir.as_deref(), Some(install.as_path()));
    }

    #[test]
    fn p27_unwritable_install_folder_and_other_systems_use_the_standard_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let legacy = tmp.path().join("legacy");
        let l = resolve_layout(&legacy, Some(&tmp.path().join("Program Files")), &|_| false);
        assert_eq!(
            (l.app.clone(), l.install_dir.clone()),
            (legacy.clone(), None)
        );
        assert_eq!(resolve_layout(&legacy, None, &|_| true).app, legacy);
    }

    #[test]
    fn p27_an_existing_install_keeps_its_old_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let legacy = tmp.path().join("legacy");
        save_locations(&legacy, &tmp.path().join("b"), &tmp.path().join("m")).unwrap();
        let l = resolve_layout(&legacy, Some(&tmp.path().join("install")), &|_| true);
        assert_eq!((l.app, l.install_dir), (legacy, None));
    }

    #[test]
    fn p27_write_check_tells_writable_from_missing_folders() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(dir_is_writable(tmp.path()));
        assert!(!dir_is_writable(&tmp.path().join("nope")));
    }

    #[test]
    fn p27_uninstall_ini_lists_the_three_folders_and_follows_changes() {
        let tmp = tempfile::tempdir().unwrap();
        let app = tmp.path().join("app");
        save_locations(&app, &tmp.path().join("engine é"), &tmp.path().join("m1")).unwrap();
        let t = read_ini(&uninstall_ini_file(&app));
        assert!(t.contains("[Onyx]"));
        assert!(t.contains(&format!(
            "BasaltDir={}",
            tmp.path().join("engine é").display()
        )));
        assert!(t.contains(&format!("ModelsDir={}", tmp.path().join("m1").display())));
        assert!(t.contains(&format!("DataDir={}", app.display())));
        set_models_location(&app, &tmp.path().join("m2")).unwrap();
        let t = read_ini(&uninstall_ini_file(&app));
        assert!(t.contains(&format!("ModelsDir={}", tmp.path().join("m2").display())));
        assert!(t.contains("engine é"));
    }
}
