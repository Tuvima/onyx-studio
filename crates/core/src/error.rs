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

    /// 0.9.1: Hugging Face couldn't give a model's details, and why.
    #[error("{}", .0.message())]
    Hf(HfTrouble),
}

/// Why Hugging Face didn't give a model's details, so the screen can say so and offer Try again only when it helps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HfTrouble {
    /// Hugging Face couldn't be reached at all (no connection, or it timed out).
    Offline,
    /// Hugging Face answered "too many requests" or had a server error.
    Busy,
    /// The repository isn't there any more (404).
    Removed,
    /// Hugging Face wants a sign-in to show it (401 or 403).
    SignIn,
}

impl HfTrouble {
    /// The plain sentence for the screen.
    pub fn message(self) -> &'static str {
        match self {
            HfTrouble::Offline => "You're offline, so the model card didn't load.",
            HfTrouble::Busy => "Hugging Face is busy right now, so the model card didn't load.",
            HfTrouble::Removed => "This copy was removed or renamed on Hugging Face.",
            HfTrouble::SignIn => "This model needs a Hugging Face sign-in to see its details.",
        }
    }

    /// The stable code the screen tells the cases apart by.
    pub fn code(self) -> &'static str {
        match self {
            HfTrouble::Offline => "hf-offline",
            HfTrouble::Busy => "hf-busy",
            HfTrouble::Removed => "hf-removed",
            HfTrouble::SignIn => "hf-sign-in",
        }
    }

    /// Whether trying again later can help (not for a removed repository or one that needs a sign-in).
    pub fn passing(self) -> bool {
        matches!(self, HfTrouble::Offline | HfTrouble::Busy)
    }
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
            OnyxError::Hf(t) => t.code(),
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
            OnyxError::Hf(HfTrouble::Offline) => Some("Check your internet connection, then try again.".into()),
            OnyxError::Hf(HfTrouble::Busy) => Some("Try again in a minute.".into()),
            OnyxError::Hf(_) => None,
        }
    }
}

impl From<reqwest::Error> for OnyxError {
    fn from(err: reqwest::Error) -> Self {
        OnyxError::Network(err.without_url().to_string())
    }
}

/// The error shape that crosses to the UI (serialised camelCase).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiError {
    pub code: String,
    pub message: String,
    pub fix: Option<String>,
    /// The engine's own words, shown only behind "Show details" (set when Your AI refused or stopped an answer).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<String>,
    /// For `low-memory`: the programs using the most memory right now, largest first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub programs: Option<Vec<ProgramMemory>>,
}

/// A program (all its processes together) and the memory it uses, in GB to one decimal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgramMemory {
    pub name: String,
    pub gb: f64,
}

// `gb` is always a finite, rounded number, so equality is total.
impl Eq for ProgramMemory {}

impl From<OnyxError> for ApiError {
    fn from(err: OnyxError) -> Self {
        ApiError::from(&err)
    }
}

impl From<&OnyxError> for ApiError {
    fn from(err: &OnyxError) -> Self {
        api_error_with(err, || top_programs(3))
    }
}

/// The UI's error for `err`. Your AI's own refusals get a plain headline and their own code, with the engine's
/// words kept as details; `programs` is asked only for a low-memory refusal.
pub fn api_error_with(err: &OnyxError, programs: impl FnOnce() -> Vec<ProgramMemory>) -> ApiError {
    let plain = ApiError {
        code: err.code().to_string(),
        message: err.message(),
        fix: err.fix(),
        ..Default::default()
    };
    match err {
        OnyxError::Provider(m) => engine_refusal(m, programs).unwrap_or(plain),
        _ => plain,
    }
}

/// What Your AI (this PC's engine, named "Your AI" in provider messages) said, when a message carries its words:
/// "Your AI stopped the answer: <text>" or "Your AI … It said: <text>".
fn engine_words(message: &str) -> Option<(&str, bool)> {
    let rest = message.strip_prefix("Your AI ")?;
    if let Some(text) = rest.strip_prefix("stopped the answer: ") {
        return Some((text, true));
    }
    let at = rest.find(" It said: ")?;
    let generic = rest.starts_with("returned an error");
    Some((&rest[at + " It said: ".len()..], generic))
}

/// Free MiB in Basalt's RAM refusal (`ram_stop_message` in its source), for example
/// "RAM critical (949 MiB free < 1024 MiB hard floor): request stopped" or
/// "RAM low (1441 MiB free < 2048 MiB guard): request stopped".
pub fn ram_stop_free_mib(text: &str) -> Option<u64> {
    let at = text.find("RAM critical (").or_else(|| text.find("RAM low ("))?;
    let rest = &text[at..];
    let open = rest.find('(')? + 1;
    let digits: String = rest[open..].chars().take_while(|c| c.is_ascii_digit()).collect();
    let mib: u64 = digits.parse().ok()?;
    rest[open + digits.len()..].trim_start().starts_with("MiB free").then_some(mib)
}

/// A request over the model's context (Basalt's `context_overflow`, `context_no_room` and `context_kv_room`, all
/// answered as "request exceeds the context window: …", or an API's `context_length_exceeded`).
fn is_context_refusal(text: &str) -> bool {
    let t = text.to_ascii_lowercase();
    t.contains("exceeds the context")
        || t.contains("context window")
        || t.contains("leaves no room to answer")
        || t.contains("context_length_exceeded")
        || t.contains("context_overflow")
        || t.contains("context_no_room")
        || t.contains("context_kv_room")
}

/// The graphics card's memory ran out: CUDA's "out of memory" and Basalt's refusals about free VRAM.
fn is_vram_refusal(text: &str) -> bool {
    let t = text.to_ascii_lowercase();
    // Host-RAM failures ("pinned host memory", "host allocation") also say "out of memory": they aren't the card's.
    (t.contains("out of memory") && !t.contains("ffmpeg") && !t.contains("host") && !t.contains(" ram"))
        || t.contains("cudaerrormemoryallocation")
        || t.contains("the gpu is in use by another program")
        || (t.contains("vram") && (t.contains("floor") || t.contains("free") || t.contains("reserve")))
}

fn engine_refusal(message: &str, programs: impl FnOnce() -> Vec<ProgramMemory>) -> Option<ApiError> {
    let (text, generic) = engine_words(message)?;
    let details = Some(text.to_string());
    if is_context_refusal(text) {
        return Some(ApiError {
            code: "chat-too-long".into(),
            message: "This chat is longer than the model can read at once.".into(),
            fix: Some("Start a new chat, or pick a model that reads longer chats.".into()),
            details,
            programs: None,
        });
    }
    if let Some(mib) = ram_stop_free_mib(text) {
        let gb = mib as f64 / 1024.0;
        let system = if cfg!(windows) { "Windows" } else { "your PC" };
        return Some(ApiError {
            code: "low-memory".into(),
            message: "Your PC is low on memory.".into(),
            fix: Some(format!(
                "Only {gb:.1} GB of memory is free, and Your AI keeps some free so {system} doesn't freeze. Longer messages and pictures need extra room. Close a program you aren't using, then try again."
            )),
            details,
            programs: Some(programs()),
        });
    }
    if is_vram_refusal(text) {
        return Some(ApiError {
            code: "out-of-graphics-memory".into(),
            message: "Your graphics card ran out of memory.".into(),
            fix: Some("Close games or other programs that use the graphics card, or start a smaller model.".into()),
            details,
            programs: None,
        });
    }
    generic.then(|| ApiError {
        code: "provider".into(),
        message: "Your AI couldn't answer.".into(),
        fix: Some("Try again. If it keeps happening, start a new chat.".into()),
        details,
        programs: None,
    })
}

/// The `n` programs using the most memory right now, largest first: processes grouped by name (without `.exe`),
/// their memory added up, Basalt itself left out. One failed answer reaches the screen more than once (the live
/// event, the saved error, the command's result), so a reading is reused for a few seconds and they all agree.
pub fn top_programs(n: usize) -> Vec<ProgramMemory> {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    static RECENT: Mutex<Option<(Instant, usize, Vec<ProgramMemory>)>> = Mutex::new(None);
    if let Some((at, k, list)) = RECENT.lock().unwrap().as_ref() {
        if *k == n && at.elapsed() < Duration::from_secs(5) {
            return list.clone();
        }
    }
    let list = read_top_programs(n);
    *RECENT.lock().unwrap() = Some((Instant::now(), n, list.clone()));
    list
}

fn read_top_programs(n: usize) -> Vec<ProgramMemory> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
    let Ok(mut sys) = System::new() else {
        return Vec::new();
    };
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_memory());
    let list = sys
        .processes()
        .values()
        .map(|p| (p.name().to_string_lossy().into_owned(), p.memory()));
    biggest_programs(list, n)
}

/// The names people know for common programs whose process names are cryptic ("msedge" is Microsoft Edge).
fn friendly_program_name(process: &str) -> Option<&'static str> {
    Some(match process {
        "msedge" | "msedgewebview2" => "Microsoft Edge",
        "chrome" => "Google Chrome",
        "firefox" => "Firefox",
        "brave" => "Brave",
        "opera" => "Opera",
        "claude" => "Claude",
        "discord" => "Discord",
        "slack" => "Slack",
        "teams" | "ms-teams" => "Microsoft Teams",
        "spotify" => "Spotify",
        "steam" | "steamwebhelper" => "Steam",
        "code" => "Visual Studio Code",
        "devenv" => "Visual Studio",
        "explorer" => "File Explorer",
        "onedrive" => "OneDrive",
        "outlook" | "olk" => "Outlook",
        "vmmem" | "vmmemwsl" => "Windows Subsystem for Linux",
        "onyx-studio" => "Onyx Studio",
        "lm studio" | "lmstudio" => "LM Studio",
        "obs64" => "OBS Studio",
        _ => return None,
    })
}

/// Groups `(process name, bytes)` by program and keeps the `n` largest (see [`top_programs`]).
pub fn biggest_programs(processes: impl IntoIterator<Item = (String, u64)>, n: usize) -> Vec<ProgramMemory> {
    let mut by_name: std::collections::HashMap<String, (String, u64)> = std::collections::HashMap::new();
    for (name, bytes) in processes {
        let shown = match name.len().checked_sub(4) {
            Some(cut) if name.is_char_boundary(cut) && name[cut..].eq_ignore_ascii_case(".exe") => name[..cut].to_string(),
            _ => name,
        };
        let key = shown.to_lowercase();
        if shown.is_empty() || key == "basalt" || key.starts_with("basalt-") {
            continue;
        }
        // Helpers of one program (Edge and its WebView2) count together under the name people know.
        let (key, shown) = match friendly_program_name(&key) {
            Some(friendly) => (friendly.to_lowercase(), friendly.to_string()),
            None => (key, shown),
        };
        by_name.entry(key).or_insert((shown, 0)).1 += bytes;
    }
    let mut all: Vec<(String, u64)> = by_name.into_values().collect();
    all.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    all.into_iter()
        .take(n)
        .map(|(name, bytes)| ProgramMemory {
            name,
            gb: (bytes as f64 / (1024.0 * 1024.0 * 1024.0) * 10.0).round() / 10.0,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn host_memory_failures_are_not_called_graphics_card_failures() {
        assert!(is_vram_refusal("CUDA error: out of memory"));
        assert!(!is_vram_refusal("pinned host buffer: out of memory"));
        assert!(!is_vram_refusal("could not allocate RAM: out of memory"));
    }

    #[test]
    fn common_programs_show_the_names_people_know() {
        let gib = 1u64 << 30;
        let list = biggest_programs(
            vec![("msedge.exe".into(), 2 * gib), ("msedgewebview2.exe".into(), gib), ("SomeTool.exe".into(), gib / 2)],
            3,
        );
        assert_eq!(list[0].name, "Microsoft Edge");
        assert!((list[0].gb - 3.0).abs() < 0.05, "{list:?}");
        assert_eq!(list[1].name, "SomeTool");
    }

    use super::*;

    #[test]
    fn api_error_is_camel_case_and_keeps_fix() {
        let api: ApiError = OnyxError::NoDataFolder.into();
        assert_eq!(api.code, "no-data-folder");
        assert!(api.fix.is_some());
        let json = serde_json::to_value(&api).unwrap();
        assert!(json.get("message").is_some());
        assert!(json.get("fix").is_some());
        // The new fields stay out of the JSON when unset, and older JSON without them still reads.
        assert!(json.get("details").is_none() && json.get("programs").is_none());
        let old: ApiError = serde_json::from_str(r#"{"code":"x","message":"y","fix":null}"#).unwrap();
        assert_eq!(old.details, None);
    }

    fn hogs() -> Vec<ProgramMemory> {
        vec![ProgramMemory { name: "msedge".into(), gb: 4.1 }]
    }

    fn refusal(message: &str) -> ApiError {
        api_error_with(&OnyxError::Provider(message.into()), hogs)
    }

    // Basalt's own words (src/platform/memory_available.cpp ram_stop_message, serve/prompt.py, protocol.hpp).
    const RAM_LOW: &str = "RAM low (1441 MiB free < 2048 MiB guard): request stopped; other programs took 3733 MiB since the engine was ready";
    const RAM_CRITICAL: &str = "RAM critical (949 MiB free < 1024 MiB hard floor): request stopped";
    const RAM_STALLS: &str = "RAM low (1200 MiB free < 2048 MiB guard) and the system stalls on memory (some 40%, full 5%): request stopped";
    const OVERFLOW: &str = "request exceeds the context window: prompt (5000 tokens) + max tokens (20) exceeds the context (4096); requests are never truncated";
    const NO_ROOM: &str = "request exceeds the context window: prompt (4000 tokens) leaves no room to answer in the context (4000); requests are never truncated";
    const KV_ROOM: &str = "request exceeds the context window: prompt (700000 tokens) exceeds the context the KV pool has room for (elastic KV: 700416 cells of KV (+8017 MiB) would take the expert cache below the 452 slots the next prompt chunk needs (9734 now, 112 MiB free above the reserve)); requests are never truncated";
    const GPU_BUSY: &str = "the GPU is in use by another program: 900 MiB of VRAM free, the model needs 14000 MiB";
    const CUDA_OOM: &str = "out of memory";
    const FAILED: &str = "verify: a device wait timed out (mid chain: kind 2, line 69, block 3); the window is discarded; restart the engine";

    #[test]
    fn a_low_memory_stop_says_so_in_plain_words_with_the_biggest_programs() {
        let e = refusal(&format!("Your AI stopped the answer: {RAM_LOW}"));
        assert_eq!(e.code, "low-memory");
        assert_eq!(e.message, "Your PC is low on memory.");
        let fix = e.fix.unwrap();
        assert!(fix.starts_with("Only 1.4 GB of memory is free, and Your AI keeps some free so "), "{fix}");
        assert!(fix.ends_with("doesn't freeze. Longer messages and pictures need extra room. Close a program you aren't using, then try again."));
        assert_eq!(e.details.as_deref(), Some(RAM_LOW));
        assert_eq!(e.programs, Some(hogs()));
        for raw in [RAM_CRITICAL, RAM_STALLS] {
            assert_eq!(refusal(&format!("Your AI stopped the answer: {raw}")).code, "low-memory");
        }
        // Also when it arrives as an HTTP error.
        assert_eq!(refusal(&format!("Your AI is busy or switched off right now. It said: {RAM_CRITICAL}")).code, "low-memory");
        assert!(refusal(&format!("Your AI stopped the answer: {RAM_CRITICAL}")).fix.unwrap().starts_with("Only 0.9 GB"));
    }

    #[test]
    fn graphics_memory_and_long_chat_refusals_get_their_own_codes() {
        for raw in [GPU_BUSY, CUDA_OOM, "glm5next forward: out of memory for the wide-window product"] {
            let e = refusal(&format!("Your AI stopped the answer: {raw}"));
            assert_eq!(e.code, "out-of-graphics-memory", "{raw}");
            assert_eq!(e.message, "Your graphics card ran out of memory.");
            assert!(e.fix.unwrap().contains("smaller model"));
            assert_eq!(e.details.as_deref(), Some(raw));
            assert_eq!(e.programs, None);
        }
        for raw in [OVERFLOW, NO_ROOM, KV_ROOM] {
            let e = refusal(&format!("Your AI returned an error (400). It said: {raw}"));
            assert_eq!(e.code, "chat-too-long", "{raw}");
            assert_eq!(e.message, "This chat is longer than the model can read at once.");
            assert_eq!(e.fix.as_deref(), Some("Start a new chat, or pick a model that reads longer chats."));
            assert_eq!(e.details.as_deref(), Some(raw));
        }
    }

    #[test]
    fn any_other_engine_failure_is_a_plain_headline_with_the_words_as_details() {
        let e = refusal(&format!("Your AI stopped the answer: {FAILED}"));
        assert_eq!(e.code, "provider");
        assert_eq!(e.message, "Your AI couldn't answer.");
        assert_eq!(e.details.as_deref(), Some(FAILED));
        let e = refusal(&format!("Your AI returned an error (500). It said: {FAILED}"));
        assert_eq!((e.code.as_str(), e.message.as_str()), ("provider", "Your AI couldn't answer."));
        // Messages that aren't the engine's words, and cloud providers, are unchanged.
        let e = refusal("Couldn't reach Your AI: error sending request");
        assert_eq!(e.message, "Couldn't reach Your AI: error sending request");
        assert_eq!(e.details, None);
        let e = refusal(&format!("Anthropic stopped the answer: {RAM_LOW}"));
        assert_eq!(e.code, "provider");
        assert!(e.message.starts_with("Anthropic stopped the answer"));
        let e = refusal("Your AI is busy or switched off right now. It said: queue full");
        assert_eq!(e.message, "Your AI is busy or switched off right now. It said: queue full");
    }

    #[test]
    fn the_biggest_programs_are_grouped_by_name_without_basalt() {
        const GIB: u64 = 1024 * 1024 * 1024;
        let list = vec![
            ("msedge.exe".to_string(), 2 * GIB),
            ("msedge.exe".to_string(), GIB + GIB / 10),
            ("MSEDGE.EXE".to_string(), GIB),
            ("basalt.exe".to_string(), 20 * GIB),
            ("Discord.exe".to_string(), GIB + GIB / 5),
            ("claude".to_string(), 2 * GIB + GIB * 8 / 10),
            ("tiny.exe".to_string(), GIB / 10),
        ];
        let top = biggest_programs(list, 3);
        assert_eq!(
            top,
            vec![
                ProgramMemory { name: "Microsoft Edge".into(), gb: 4.1 },
                ProgramMemory { name: "Claude".into(), gb: 2.8 },
                ProgramMemory { name: "Discord".into(), gb: 1.2 },
            ]
        );
    }
}
