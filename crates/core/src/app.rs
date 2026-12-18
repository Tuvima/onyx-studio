//! Basic facts about the running app.

use serde::{Deserialize, Serialize};

/// Name, version and platform of this build.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub name: String,
    pub version: String,
    pub platform: String,
    pub arch: String,
}

/// Returns facts about this build.
pub fn app_info() -> AppInfo {
    AppInfo {
        name: "Onyx Studio".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        platform: std::env::consts::OS.into(),
        arch: std::env::consts::ARCH.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_info_has_name_and_version() {
        let info = app_info();
        assert_eq!(info.name, "Onyx Studio");
        assert!(!info.version.is_empty());
    }
}
