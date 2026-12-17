//! Errors. Every error has a plain-English message and, where possible, one fix hint.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Result alias used across the core.
pub type Result<T> = std::result::Result<T, OnyxError>;

/// Errors raised by the core. Each variant maps to a stable code for the UI.
#[derive(Debug, Error)]
pub enum OnyxError {
    /// A file could not be read or written.
    #[error("A file could not be read or written: {0}")]
    Io(#[from] std::io::Error),

    /// A settings or state file held invalid data.
    #[error("A settings file is damaged: {0}")]
    Json(#[from] serde_json::Error),

    /// The computer's standard folders could not be found.
    #[error("Onyx Studio could not find a folder to keep its data in.")]
    NoDataFolder,
}

impl OnyxError {
    /// Stable machine-readable code for this error.
    pub fn code(&self) -> &'static str {
        match self {
            OnyxError::Io(_) => "file-access",
            OnyxError::Json(_) => "settings-damaged",
            OnyxError::NoDataFolder => "no-data-folder",
        }
    }

    /// Plain-English description of what happened.
    pub fn message(&self) -> String {
        self.to_string()
    }

    /// One fix the user can try, if there is one.
    pub fn fix(&self) -> Option<String> {
        match self {
            OnyxError::Io(_) => Some("Check that the folder exists and that Onyx Studio can write to it, then try again.".into()),
            OnyxError::Json(_) => Some("Delete the damaged settings file; Onyx Studio will create a fresh one.".into()),
            OnyxError::NoDataFolder => Some("Choose a data folder in Settings.".into()),
        }
    }
}

/// The error shape that crosses to the UI (serialised camelCase).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiError {
    pub code: String,
    pub message: String,
    pub fix: Option<String>,
}

impl From<OnyxError> for ApiError {
    fn from(err: OnyxError) -> Self {
        ApiError {
            code: err.code().to_string(),
            message: err.message(),
            fix: err.fix(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_error_is_camel_case_and_keeps_fix() {
        let api: ApiError = OnyxError::NoDataFolder.into();
        assert_eq!(api.code, "no-data-folder");
        assert!(api.fix.is_some());
        let json = serde_json::to_value(&api).unwrap();
        assert!(json.get("message").is_some());
        assert!(json.get("fix").is_some());
    }
}
