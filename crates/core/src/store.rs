//! JSON settings/state store. Writes are atomic: write a temp file, then rename it over the target.

use crate::error::Result;
use serde::{de::DeserializeOwned, Serialize};
use std::fs;
use std::io::Write;
use std::path::Path;

/// Loads a JSON file. A missing file returns `T::default()`.
pub fn load_json<T: DeserializeOwned + Default>(path: &Path) -> Result<T> {
    match fs::read(path) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(e.into()),
    }
}

/// Saves a value as pretty JSON, atomically (temp file in the same folder, then rename).
pub fn save_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let bytes = serde_json::to_vec_pretty(value)?;
    let tmp = path.with_extension("json.tmp");
    {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::{Deserialize, Serialize};

    #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Sample {
        model_name: String,
        count: u32,
    }

    #[test]
    fn round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config").join("sample.json");
        let value = Sample {
            model_name: "qwen".into(),
            count: 3,
        };
        save_json(&path, &value).unwrap();
        let loaded: Sample = load_json(&path).unwrap();
        assert_eq!(loaded, value);
    }

    #[test]
    fn missing_file_gives_default() {
        let dir = tempfile::tempdir().unwrap();
        let loaded: Sample = load_json(&dir.path().join("nope.json")).unwrap();
        assert_eq!(loaded, Sample::default());
    }

    #[test]
    fn atomic_write_leaves_no_temp_file_and_replaces_old_content() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample.json");
        save_json(
            &path,
            &Sample {
                model_name: "old".into(),
                count: 1,
            },
        )
        .unwrap();
        save_json(
            &path,
            &Sample {
                model_name: "new".into(),
                count: 2,
            },
        )
        .unwrap();
        let loaded: Sample = load_json(&path).unwrap();
        assert_eq!(loaded.model_name, "new");
        assert!(!dir.path().join("sample.json.tmp").exists());
    }

    #[test]
    fn damaged_file_is_an_error_not_a_panic() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bad.json");
        std::fs::write(&path, "{ not json").unwrap();
        assert!(load_json::<Sample>(&path).is_err());
    }
}
