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

    /// A network request failed.
    #[error("Onyx Studio could not reach the internet: {0}")]
    Network(String),

    /// A downloaded file did not match its expected size or checksum.
    #[error("The download was damaged or changed, so we didn't use it. Try again.")]
    Damaged,

    /// The release manifest signature did not verify, or the manifest is unusable.
    #[error("The Basalt release could not be verified, so we didn't use it: {0}")]
    BadRelease(String),

    /// An archive could not be unpacked safely.
    #[error("The downloaded archive could not be unpacked safely: {0}")]
    Unpack(String),

    /// A helper program (uv, Basalt) failed.
    #[error("A setup step failed: {0}")]
    Tool(String),

    /// This step does not apply to this computer.
    #[error("{0}")]
    Unsupported(String),

    /// Something asked for does not exist.
    #[error("{0}")]
    NotFound(String),

    /// Not enough free space on the drive.
    #[error("There isn't enough free space on that drive: {need_gib:.1} GB needed, {free_gib:.1} GB free.")]
    NoSpace { need_gib: f64, free_gib: f64 },

    /// The user cancelled or paused the job.
    #[error("Cancelled.")]
    Cancelled,

    /// The input was not something we can use (for example a link).
    #[error("{0}")]
    Invalid(String),

    /// The operating system's secure store failed.
    #[error("The secure key store on this computer could not be used: {0}")]
    SecretStore(String),

    /// Basalt's server could not be started or controlled.
    #[error("{0}")]
    Server(String),

    /// A cloud model provider refused or failed a request.
    #[error("{0}")]
    Provider(String),

    /// Another device or the PC being shared with refused or failed a request.
    #[error("{0}")]
    Remote(String),
}

impl OnyxError {
    /// Stable machine-readable code for this error.
    pub fn code(&self) -> &'static str {
        match self {
            OnyxError::Io(_) => "file-access",
            OnyxError::Json(_) => "settings-damaged",
            OnyxError::NoDataFolder => "no-data-folder",
            OnyxError::Network(_) => "network",
            OnyxError::Damaged => "download-damaged",
            OnyxError::BadRelease(_) => "release-not-verified",
            OnyxError::Unpack(_) => "unpack-failed",
            OnyxError::Tool(_) => "setup-step-failed",
            OnyxError::Unsupported(_) => "unsupported",
            OnyxError::NotFound(_) => "not-found",
            OnyxError::NoSpace { .. } => "no-space",
            OnyxError::Cancelled => "cancelled",
            OnyxError::Invalid(_) => "invalid",
            OnyxError::SecretStore(_) => "secret-store",
            OnyxError::Server(_) => "server",
            OnyxError::Provider(_) => "provider",
            OnyxError::Remote(_) => "remote",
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
            OnyxError::Network(_) => Some("Check your internet connection, then try again.".into()),
            OnyxError::Damaged => Some("Try the download again.".into()),
            OnyxError::BadRelease(_) => Some("Try again later. If it keeps happening, update Onyx Studio.".into()),
            OnyxError::Unpack(_) => Some("Try the download again.".into()),
            OnyxError::Tool(_) => Some("Try again. Open the setup log under Show details if it keeps failing.".into()),
            OnyxError::Unsupported(_) => None,
            OnyxError::NotFound(_) => None,
            OnyxError::NoSpace { .. } => Some("Free up space, or choose another drive for your models in Settings.".into()),
            OnyxError::Cancelled => None,
            OnyxError::Invalid(_) => None,
            OnyxError::SecretStore(_) => Some("Unlock your computer's keychain or password manager, then try again.".into()),
            OnyxError::Server(_) => Some("Press Restart. If it keeps happening, open Show details.".into()),
            // This PC's own AI is no cloud provider: its fix is starting it, not a key.
            OnyxError::Provider(m) if m.contains("Your AI") => Some("Start your AI from the bottom-left corner, then try again.".into()),
            OnyxError::Provider(_) => Some("Check the connection and key under Settings > Cloud models, then try again.".into()),
            OnyxError::Remote(_) => Some("Check that the other PC is on and Onyx Studio is open there, then try again.".into()),
        }
    }
}

impl From<reqwest::Error> for OnyxError {
    fn from(err: reqwest::Error) -> Self {
        OnyxError::Network(err.without_url().to_string())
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
