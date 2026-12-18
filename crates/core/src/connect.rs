//! Connect a coding app (P35): the address, model name and settings other tools need to use the AI on this
//! PC through its OpenAI-compatible server.
//!
//! Each card only says what that app's own documentation says (sources are in `docs/packets/P33.md`'s
//! pull-request notes and in each card's `doc_urls`). Where the documentation could not be read, or the app
//! cannot use a local address, the card says so and offers nothing it cannot stand behind.
//!
//! "Write it for me" exists only where the app documents where its settings file lives. It never replaces a
//! file silently: an existing file is only touched when the caller says so explicitly, and a copy is saved
//! beside it first (the write is refused if the copy fails).

use crate::error::{OnyxError, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The address used when the AI isn't running yet (the real number is chosen when it starts).
const DEFAULT_PORT: u16 = 8080;

/// How well a card can promise it works.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Support {
    /// The app documents what is needed and Onyx offers it.
    Yes,
    /// Offered, but something could not be confirmed (said on the card).
    Unconfirmed,
    /// The app cannot use an AI on this PC.
    No,
}

/// One app's card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppCard {
    pub id: String,
    pub name: String,
    pub support: Support,
    /// Plain words for the card.
    pub note: String,
    /// What "Copy settings" copies. `None` when the app can't use this AI.
    pub snippet: Option<String>,
    /// Where the snippet goes, in plain words.
    pub where_to_put: Option<String>,
    /// The app's documented settings file, when it has one that Onyx may write.
    pub config_path: Option<String>,
    pub file_exists: bool,
    pub can_write: bool,
    pub doc_urls: Vec<String>,
}

/// Everything the Connect screen needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectInfo {
    /// Whether the AI is running (the address is only final while it is).
    pub running: bool,
    pub address: String,
    pub model: String,
    /// True when sharing is on, so the engine asks for a key (Onyx does not show it).
    pub needs_key: bool,
    pub apps: Vec<AppCard>,
}

/// What a write did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WriteOutcome {
    pub path: String,
    /// The copy of the old file, when there was one.
    pub backup: Option<String>,
}

/// Where Codex keeps its settings: `$CODEX_HOME/config.toml`, by default `~/.codex/config.toml` (Codex
/// configuration docs).
pub fn codex_config_path() -> Option<PathBuf> {
    codex_config_path_from(
        std::env::var_os("CODEX_HOME"),
        directories::BaseDirs::new().map(|d| d.home_dir().to_path_buf()),
    )
    .ok()
}

/// The pure part of [`codex_config_path`]. A `CODEX_HOME` that isn't a full path would point at whatever folder
/// Onyx happens to run from, so it is refused rather than guessed at.
pub(crate) fn codex_config_path_from(
    codex_home: Option<std::ffi::OsString>,
    user_home: Option<PathBuf>,
) -> Result<PathBuf> {
    let home = match codex_home.filter(|v| !v.is_empty()) {
        Some(v) => {
            let p = PathBuf::from(v);
            if !p.is_absolute() {
                return Err(OnyxError::Invalid(
                    "Your CODEX_HOME setting isn't a full folder path, so Onyx didn't write anything. Fix it or copy the settings instead.".into(),
                ));
            }
            p
        }
        None => user_home
            .ok_or_else(|| OnyxError::Unsupported("Onyx couldn't find your home folder.".into()))?
            .join(".codex"),
    };
    Ok(home.join("config.toml"))
}

fn base(port: Option<u16>) -> String {
    format!("http://127.0.0.1:{}/v1", port.unwrap_or(DEFAULT_PORT))
}

fn key_text(needs_key: bool) -> &'static str {
    if needs_key {
        "YOUR_ENGINE_KEY"
    } else {
        "onyx"
    }
}

fn json_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

/// The Codex settings (documented keys only: `model`, `model_provider`, `[model_providers.<id>]` with
/// `name`, `base_url`, `wire_api = "responses"`, and `env_key` when a key is needed).
pub fn codex_snippet(port: Option<u16>, model: &str, needs_key: bool) -> String {
    let mut s = format!(
        "model = {}\nmodel_provider = \"onyx\"\n\n[model_providers.onyx]\nname = \"Onyx Studio\"\nbase_url = {}\nwire_api = \"responses\"\n",
        json_str(model),
        json_str(&base(port)),
    );
    if needs_key {
        s.push_str("env_key = \"ONYX_API_KEY\"\n");
    }
    s
}

fn opencode_snippet(port: Option<u16>, model: &str) -> String {
    let v = serde_json::json!({
        "providers": {
            "onyx": {
                "package": "@opencode/ai/providers/openai-compatible",
                "name": "Onyx Studio",
                "settings": {"baseURL": base(port)},
                "models": {model: {"name": model}}
            }
        }
    });
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

fn continue_snippet(port: Option<u16>, model: &str, needs_key: bool) -> String {
    format!(
        "models:\n  - name: Onyx Studio\n    provider: openai\n    model: {}\n    apiBase: {}\n    apiKey: {}\n",
        json_str(model),
        base(port),
        key_text(needs_key)
    )
}

fn cursor_text(port: Option<u16>, model: &str, needs_key: bool) -> String {
    format!(
        "Override OpenAI Base URL: {}\nOpenAI API key: {}\nModel name: {}\n",
        base(port),
        key_text(needs_key),
        model
    )
}

/// The five cards.
pub fn info(port: Option<u16>, model: Option<&str>, needs_key: bool) -> ConnectInfo {
    let running = port.is_some() && model.is_some();
    let model_name = model.unwrap_or("your-model");
    let codex_path = codex_config_path();
    let key_note = if needs_key {
        " Sharing with other devices is on, so the engine asks for its key. Onyx doesn't show that key; put it where the settings say YOUR_ENGINE_KEY (for Codex, in the ONYX_API_KEY variable)."
    } else {
        ""
    };
    let apps = vec![
        AppCard {
            id: "claude-code".into(),
            name: "Claude Code".into(),
            support: Support::No,
            note: "Claude Code can't use the AI on this PC. It only works with Claude models, and Anthropic says it doesn't support connecting it to other models, even through a gateway.".into(),
            snippet: None,
            where_to_put: None,
            config_path: None,
            file_exists: false,
            can_write: false,
            doc_urls: vec![
                "https://code.claude.com/docs/en/llm-gateway".into(),
                "https://code.claude.com/docs/en/llm-gateway-connect".into(),
            ],
        },
        AppCard {
            id: "codex".into(),
            name: "Codex CLI".into(),
            support: Support::Unconfirmed,
            note: format!("Codex documents custom model providers in its settings file, and it only talks in one style (called Responses). Your engine lists that style as supported, but Onyx hasn't tested Codex with it yet.{key_note}"),
            snippet: Some(codex_snippet(port, model_name, needs_key)),
            where_to_put: Some("Codex's settings file. If you already have one, add the [model_providers.onyx] part and the two lines above it by hand.".into()),
            config_path: codex_path.as_ref().map(|p| p.display().to_string()),
            file_exists: codex_path.as_ref().is_some_and(|p| p.exists()),
            can_write: codex_path.is_some(),
            doc_urls: vec![
                "https://learn.chatgpt.com/docs/config-file/config-advanced".into(),
                "https://learn.chatgpt.com/docs/config-file/config-sample".into(),
            ],
        },
        AppCard {
            id: "cursor".into(),
            name: "Cursor".into(),
            support: Support::Unconfirmed,
            note: "Cursor has a setting called “Override OpenAI Base URL” in its settings screen (it has no settings file Onyx can write). Cursor may send requests through its own servers, which can't reach an address on this PC, and its public pages didn't say either way. Try it; if Cursor can't connect, that is why.".into(),
            snippet: Some(cursor_text(port, model_name, needs_key)),
            where_to_put: Some("Cursor's settings, in the models section where you add an API key.".into()),
            config_path: None,
            file_exists: false,
            can_write: false,
            doc_urls: vec![
                "https://forum.cursor.com/t/how-to-use-a-custom-openai-compatible-api-in-cursor-setup-limits-and-tips/171497".into(),
                "https://forum.cursor.com/t/the-custom-override-of-the-openai-base-url-is-unusable/152675".into(),
            ],
        },
        AppCard {
            id: "opencode".into(),
            name: "OpenCode".into(),
            support: Support::Unconfirmed,
            note: "OpenCode can use any OpenAI-style server. Its settings layout changed between versions, and its documentation for the two versions disagrees, so Onyx only copies the settings (from the current docs) and won't write the file for you. If your OpenCode is older, use the layout on its older docs page.".into(),
            snippet: Some(opencode_snippet(port, model_name)),
            where_to_put: Some("Your opencode.json (OpenCode's docs list a global one and a per-project one).".into()),
            config_path: None,
            file_exists: false,
            can_write: false,
            doc_urls: vec![
                "https://opencode.ai/docs/providers".into(),
                "https://opencode.ai/docs/config/".into(),
                "https://opencode.ai/v1/docs/providers.md".into(),
            ],
        },
        AppCard {
            id: "continue".into(),
            name: "Continue".into(),
            support: Support::Yes,
            note: format!("Continue documents using a model from any OpenAI-style server with an address of your own. Its public pages didn't clearly name where the settings file lives, so Onyx only copies the settings and won't write the file for you.{key_note}"),
            snippet: Some(continue_snippet(port, model_name, needs_key)),
            where_to_put: Some("Under “models:” in Continue's settings file (open it from Continue's own settings).".into()),
            config_path: None,
            file_exists: false,
            can_write: false,
            doc_urls: vec!["https://docs.continue.dev/customize/model-providers/top-level/openai".into()],
        },
    ];
    ConnectInfo {
        running,
        address: base(port),
        model: model_name.to_string(),
        needs_key,
        apps,
    }
}

/// P38: whether a coding app is set up to use this PC's AI that Onyx Studio can see: Codex's settings file has the
/// `[model_providers.onyx]` part ("Write it for me" or a copy of it). Apps whose settings Onyx can't read aren't seen.
pub fn coding_app_connected() -> bool {
    codex_config_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .is_some_and(|t| text_has_onyx_provider(&t))
}

/// Whether a Codex settings text names the Onyx provider.
pub fn text_has_onyx_provider(text: &str) -> bool {
    text.lines()
        .any(|l| l.trim().starts_with("[model_providers.onyx"))
}

/// Writes `content` to `path`. A missing file is created. An existing file is left alone unless `replace`
/// is true; then a copy is saved first (and checked), and only then is the file replaced atomically.
pub fn write_with_backup(path: &Path, content: &str, replace: bool) -> Result<WriteOutcome> {
    let mut backup = None;
    // `symlink_metadata` does not follow links, so a link (even a broken one) is seen as a link.
    let existing = match std::fs::symlink_metadata(path) {
        Ok(m) => Some(m),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    if let Some(m) = &existing {
        if m.file_type().is_symlink() || !m.is_file() {
            return Err(OnyxError::Invalid(
                "That settings location is a shortcut or isn't an ordinary file, so Onyx left it alone. Copy the settings instead.".into(),
            ));
        }
    }
    if existing.is_some() {
        if !replace {
            return Err(OnyxError::Invalid(
                "There is already a settings file there, so Onyx left it alone.".into(),
            ));
        }
        let original = std::fs::read(path)?;
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "settings".into());
        let mut copy = path.with_file_name(format!("{name}.onyx-backup-{stamp}"));
        let mut n = 1;
        while copy.exists() {
            copy = path.with_file_name(format!("{name}.onyx-backup-{stamp}-{n}"));
            n += 1;
        }
        std::fs::write(&copy, &original)?;
        if std::fs::read(&copy)? != original {
            let _ = std::fs::remove_file(&copy);
            return Err(OnyxError::Invalid(
                "Onyx couldn't save a safe copy of your settings file, so it changed nothing."
                    .into(),
            ));
        }
        backup = Some(copy.display().to_string());
    } else if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_file_name(format!(
        "{}.onyx-tmp",
        path.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    ));
    // A leftover temporary name is cleared first (a link there is removed, never followed).
    if std::fs::symlink_metadata(&tmp).is_ok() {
        std::fs::remove_file(&tmp)?;
    }
    {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        f.write_all(content.as_bytes())?;
    }
    std::fs::rename(&tmp, path)?;
    Ok(WriteOutcome {
        path: path.display().to_string(),
        backup,
    })
}

/// "Write it for me", for an app whose settings file location is documented (only Codex).
pub fn write_config(
    app_id: &str,
    port: Option<u16>,
    model: Option<&str>,
    needs_key: bool,
    replace: bool,
) -> Result<WriteOutcome> {
    let model = model.ok_or_else(|| {
        OnyxError::Invalid("Start your AI first, so Onyx knows which model to write.".into())
    })?;
    match app_id {
        "codex" => {
            let path = codex_config_path_from(
                std::env::var_os("CODEX_HOME"),
                directories::BaseDirs::new().map(|d| d.home_dir().to_path_buf()),
            )?;
            write_with_backup(&path, &codex_snippet(port, model, needs_key), replace)
        }
        _ => Err(OnyxError::Unsupported(
            "Onyx can't write that app's settings. Copy them instead.".into(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_cards_and_only_documented_things_are_offered() {
        let i = info(Some(8123), Some("qwen"), false);
        assert_eq!(i.address, "http://127.0.0.1:8123/v1");
        assert_eq!(i.model, "qwen");
        assert!(i.running);
        let ids: Vec<_> = i.apps.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(
            ids,
            ["claude-code", "codex", "cursor", "opencode", "continue"]
        );
        let by = |id: &str| i.apps.iter().find(|a| a.id == id).unwrap();
        // Claude Code can't use a local endpoint: said plainly, nothing to copy or write.
        let cc = by("claude-code");
        assert_eq!(cc.support, Support::No);
        assert!(cc.snippet.is_none() && !cc.can_write);
        assert!(cc.note.contains("can't use the AI on this PC"));
        // Only Codex has a documented file Onyx writes.
        assert_eq!(
            i.apps
                .iter()
                .filter(|a| a.can_write)
                .map(|a| a.id.as_str())
                .collect::<Vec<_>>(),
            ["codex"]
        );
        for a in &i.apps {
            assert!(!a.doc_urls.is_empty(), "{} has no source", a.id);
            if a.support != Support::No {
                let s = a.snippet.as_ref().unwrap();
                assert!(s.contains("127.0.0.1:8123"), "{}", a.id);
            }
        }
        let codex = by("codex").snippet.clone().unwrap();
        assert!(codex.contains("wire_api = \"responses\"") && !codex.contains("env_key"));
        assert!(codex.contains("model_provider = \"onyx\""));
        assert!(by("continue")
            .snippet
            .as_ref()
            .unwrap()
            .contains("provider: openai"));
        let oc: serde_json::Value =
            serde_json::from_str(by("opencode").snippet.as_ref().unwrap()).unwrap();
        assert_eq!(
            oc["providers"]["onyx"]["settings"]["baseURL"],
            "http://127.0.0.1:8123/v1"
        );
    }

    #[test]
    fn a_stopped_ai_gets_a_placeholder_and_a_shared_one_names_the_key_without_showing_it() {
        let i = info(None, None, true);
        assert!(!i.running);
        assert!(i.address.ends_with(":8080/v1"));
        let codex = i.apps.iter().find(|a| a.id == "codex").unwrap();
        assert!(codex
            .snippet
            .as_ref()
            .unwrap()
            .contains("env_key = \"ONYX_API_KEY\""));
        assert!(codex.note.contains("YOUR_ENGINE_KEY"));
        let cont = i.apps.iter().find(|a| a.id == "continue").unwrap();
        assert!(cont
            .snippet
            .as_ref()
            .unwrap()
            .contains("apiKey: YOUR_ENGINE_KEY"));
    }

    #[test]
    fn writing_creates_a_missing_file_and_makes_its_folder() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join(".codex").join("config.toml");
        let out = write_with_backup(&p, "new", false).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "new");
        assert!(out.backup.is_none());
    }

    #[test]
    fn an_existing_file_is_never_replaced_silently() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("config.toml");
        std::fs::write(&p, "mine").unwrap();
        let err = write_with_backup(&p, "new", false).unwrap_err();
        assert_eq!(err.code(), "invalid");
        assert_eq!(
            std::fs::read_to_string(&p).unwrap(),
            "mine",
            "left exactly as it was"
        );
        assert_eq!(
            std::fs::read_dir(dir.path()).unwrap().count(),
            1,
            "no stray files"
        );
    }

    #[test]
    fn replacing_saves_a_copy_of_the_old_file_first() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("config.toml");
        std::fs::write(&p, "mine").unwrap();
        let out = write_with_backup(&p, "new", true).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "new");
        let backup = PathBuf::from(out.backup.expect("a backup path"));
        assert_eq!(std::fs::read_to_string(&backup).unwrap(), "mine");
        assert!(backup
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("config.toml.onyx-backup-"));
        // Again: the first copy is kept, a second one is made.
        std::fs::write(&p, "mine v2").unwrap();
        let again = write_with_backup(&p, "newer", true).unwrap();
        assert_ne!(PathBuf::from(again.backup.unwrap()), backup);
        assert_eq!(std::fs::read_to_string(&backup).unwrap(), "mine");
    }

    #[cfg(unix)]
    #[test]
    fn links_and_non_files_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("real.toml");
        std::fs::write(&target, "mine").unwrap();
        let link = dir.path().join("config.toml");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        for replace in [false, true] {
            assert_eq!(write_with_backup(&link, "new", replace).unwrap_err().code(), "invalid");
        }
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "mine");
        // A broken link too: writing would create the file it points at.
        let broken = dir.path().join("broken.toml");
        std::os::unix::fs::symlink(dir.path().join("nowhere.toml"), &broken).unwrap();
        assert!(write_with_backup(&broken, "new", true).is_err());
        assert!(!dir.path().join("nowhere.toml").exists());
        // A folder.
        let folder = dir.path().join("dir.toml");
        std::fs::create_dir(&folder).unwrap();
        assert!(write_with_backup(&folder, "new", true).is_err());
    }

    #[test]
    fn codex_home_must_be_a_full_path() {
        let home = Some(PathBuf::from("/home/me"));
        let rel = codex_config_path_from(Some("relative/dir".into()), home.clone());
        assert_eq!(rel.unwrap_err().code(), "invalid");
        assert_eq!(
            codex_config_path_from(None, home.clone()).unwrap(),
            PathBuf::from("/home/me/.codex/config.toml")
        );
        assert_eq!(
            codex_config_path_from(Some("".into()), home).unwrap(),
            PathBuf::from("/home/me/.codex/config.toml")
        );
        let abs = std::env::temp_dir().join("codexhome");
        assert_eq!(
            codex_config_path_from(Some(abs.clone().into_os_string()), None).unwrap(),
            abs.join("config.toml")
        );
    }

    #[test]
    fn a_failed_backup_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("config.toml");
        std::fs::write(&p, "mine").unwrap();
        // Block the backup name with a folder of the same name pattern: make the directory read-only (unix).
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if unsafe { libc::geteuid() } != 0 {
                std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o555))
                    .unwrap();
                let r = write_with_backup(&p, "new", true);
                std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755))
                    .unwrap();
                assert!(r.is_err());
                assert_eq!(std::fs::read_to_string(&p).unwrap(), "mine");
            }
        }
    }

    #[test]
    fn only_codex_can_be_written_and_it_needs_a_model() {
        assert!(write_config("cursor", Some(1), Some("m"), false, false).is_err());
        assert!(write_config("opencode", Some(1), Some("m"), false, false).is_err());
        assert!(write_config("codex", Some(1), None, false, false).is_err());
    }

    #[test]
    fn sees_the_onyx_provider_in_a_codex_file() {
        assert!(text_has_onyx_provider(&codex_snippet(Some(8080), "m", false)));
        assert!(!text_has_onyx_provider("model = \"x\"\n[model_providers.other]\n"));
    }
}
