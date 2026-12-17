//! Where Onyx Studio keeps its files.

use crate::error::{OnyxError, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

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

/// The platform app data folder for Onyx Studio.
///
/// Windows: `%LOCALAPPDATA%\Tuvima\Onyx Studio\data`.
pub fn default_data_dir() -> Result<PathBuf> {
    let dirs = directories::ProjectDirs::from("com", "Tuvima", "Onyx Studio")
        .ok_or(OnyxError::NoDataFolder)?;
    Ok(dirs.data_local_dir().to_path_buf())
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
}
