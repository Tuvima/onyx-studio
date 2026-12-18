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

/// Builds the locations from the computer's standard app data folder.
pub fn default_locations() -> Result<Locations> {
    let app = default_data_dir()?;
    Ok(Locations {
        basalt: app.join("basalt"),
        models: app.join("models"),
        app,
    })
}

static DATA_DIR_OVERRIDE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Sets the app data folder for this run. The phone apps use it for the app's private folder, which the
/// operating system chooses (the desktop folders below do not exist there). Only the first call counts.
pub fn set_data_dir_override(dir: PathBuf) {
    let _ = DATA_DIR_OVERRIDE.set(dir);
}

/// The platform app data folder for Onyx Studio.
///
/// Windows: `%LOCALAPPDATA%\Tuvima\Onyx Studio\data`.
pub fn default_data_dir() -> Result<PathBuf> {
    if let Some(dir) = DATA_DIR_OVERRIDE.get() {
        return Ok(dir.clone());
    }
    let dirs = directories::ProjectDirs::from("com", "Tuvima", "Onyx Studio")
        .ok_or(OnyxError::NoDataFolder)?;
    Ok(dirs.data_local_dir().to_path_buf())
}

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
        .unwrap_or_else(|| app.join("basalt"));
    save_locations(app, &basalt, models)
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
}
