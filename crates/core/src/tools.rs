//! Tools the AI can use (P33): read a file or list a folder inside folders the person added, do exact
//! arithmetic, tell the date and time, and (P42) run Python in the screens' sandbox. Nothing here writes,
//! deletes or uses the network; Python runs only in the sandbox (no network, in-memory files) and is asked about every time.
//!
//! Safety rules, in the order they apply to a call:
//! 1. A tool is offered to the model only when it is on in Settings > Tools (and, for the two folder tools,
//!    at least one folder was added).
//! 2. A path is checked **before any disk access**: it must be a full path, contain no `..`, and sit under
//!    one of the added folders when read as plain text. Only then is it resolved on disk (symlinks and, on
//!    Windows, junctions followed) and checked again, so a link that leads out of the folder is refused.
//! 3. The person approves every call on a card before it runs (see `chats.rs`).
//! 4. A call that takes longer than [`TOOL_TIMEOUT`] is stopped.

use crate::chat_stream::{ToolCall, ToolSpec};
use crate::error::{OnyxError, Result};
use crate::store::{load_json, save_json};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

/// Most tool calls the AI may make while writing one reply.
pub const MAX_TOOL_CALLS: usize = 8;
/// How long one tool call may take.
pub const TOOL_TIMEOUT: Duration = Duration::from_secs(10);
/// What the AI is told when the person says no.
pub const DECLINED: &str = "The person declined.";
/// How long a card may wait for an answer before it counts as "Don't allow", so a card nobody can answer
/// (a closed phone, a PC nobody is at) never locks the chat.
pub const APPROVAL_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// What the AI is told when nobody answered a card in time.
pub const UNANSWERED: &str = "The person didn't answer in time.";
/// The most text of a file handed to the AI.
const MAX_TEXT_BYTES: u64 = 200_000;
/// The biggest picture or PDF handed to the AI.
const MAX_ATTACHMENT_BYTES: u64 = 15 * 1024 * 1024;
const MAX_LIST_ENTRIES: usize = 300;

/// The tools Onyx Studio offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    ReadFile,
    ListFolder,
    Calculator,
    CurrentTime,
    /// P44: a picture from a cloud model. Paid; always asks, and the card shows the cost.
    MakePicture,
    /// Python in the screens' sandbox (P42). Asked about every single time.
    RunPython,
}

impl Tool {
    pub fn name(self) -> &'static str {
        match self {
            Tool::ReadFile => "read_file",
            Tool::ListFolder => "list_folder",
            Tool::Calculator => "calculator",
            Tool::CurrentTime => "current_time",
            Tool::MakePicture => "make_picture",
            Tool::RunPython => "run_python",
        }
    }

    pub fn from_name(name: &str) -> Option<Tool> {
        [
            Tool::ReadFile,
            Tool::ListFolder,
            Tool::Calculator,
            Tool::CurrentTime,
            Tool::MakePicture,
            Tool::RunPython,
        ]
        .into_iter()
        .find(|t| t.name() == name)
    }
}

/// What the person turned on in Settings > Tools. Everything is off until they do.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ToolSettings {
    pub read_file: bool,
    pub list_folder: bool,
    pub calculator: bool,
    pub current_time: bool,
    /// P44: lets the AI ask for a picture from a cloud model (paid). Needs a picture model below.
    pub make_picture: bool,
    /// The connection and model used for pictures (for example `gemini` and `gemini-2.5-flash-image`).
    pub image_provider: String,
    pub image_model: String,
    /// Run Python code in the sandbox (no internet, no files unless a folder is picked for the chat).
    pub run_python: bool,
    /// Folders the AI may read from (full paths). None by default.
    pub folders: Vec<String>,
}

impl ToolSettings {
    fn on(&self, t: Tool) -> bool {
        match t {
            Tool::ReadFile => self.read_file && !self.folders.is_empty(),
            Tool::ListFolder => self.list_folder && !self.folders.is_empty(),
            Tool::Calculator => self.calculator,
            Tool::CurrentTime => self.current_time,
            Tool::MakePicture => {
                self.make_picture && !self.image_provider.is_empty() && !self.image_model.is_empty()
            }
            Tool::RunPython => self.run_python,
        }
    }
}

fn settings_file(app: &Path) -> PathBuf {
    app.join("config").join("tools.json")
}

/// The saved tool settings (all off when nothing was saved).
pub fn load_tool_settings(app: &Path) -> Result<ToolSettings> {
    load_json(&settings_file(app))
}

/// Saves the tool settings. Every folder must exist; it is stored as its full, resolved path.
pub fn save_tool_settings(app: &Path, mut settings: ToolSettings) -> Result<ToolSettings> {
    let mut folders = Vec::new();
    for f in &settings.folders {
        let f = f.trim();
        if f.is_empty() {
            continue;
        }
        let canon = std::fs::canonicalize(f).map_err(|_| {
            OnyxError::Invalid(format!(
                "Onyx Studio can't find the folder {f}. Check it still exists."
            ))
        })?;
        if !canon.is_dir() {
            return Err(OnyxError::Invalid(format!("{f} is a file, not a folder.")));
        }
        let shown = strip_verbatim(&canon.to_string_lossy());
        if !folders.contains(&shown) {
            folders.push(shown);
        }
    }
    settings.folders = folders;
    save_json(&settings_file(app), &settings)?;
    Ok(settings)
}

/// The tools to offer the model right now.
pub fn enabled_specs(s: &ToolSettings) -> Vec<ToolSpec> {
    let mut out = Vec::new();
    if s.on(Tool::ReadFile) {
        out.push(ToolSpec {
            name: "read_file".into(),
            description: "Read a text file, a PDF or a picture from one of the folders the person shared. Give the full path.".into(),
            parameters: json!({"type":"object","properties":{"path":{"type":"string","description":"Full path of the file"}},"required":["path"]}),
        });
    }
    if s.on(Tool::ListFolder) {
        out.push(ToolSpec {
            name: "list_folder".into(),
            description: "List the names of the files and folders inside one of the folders the person shared. Leave the path empty to see which folders are shared.".into(),
            parameters: json!({"type":"object","properties":{"path":{"type":"string","description":"Full path of the folder, or empty"}}}),
        });
    }
    if s.on(Tool::Calculator) {
        out.push(ToolSpec {
            name: "calculator".into(),
            description: "Exact arithmetic with + - * / ^ and brackets. Use it instead of working numbers out yourself.".into(),
            parameters: json!({"type":"object","properties":{"expression":{"type":"string","description":"For example (12.5 + 3) * 4"}},"required":["expression"]}),
        });
    }
    if s.on(Tool::CurrentTime) {
        out.push(ToolSpec {
            name: "current_time".into(),
            description: "The current date, time and time zone of the person's computer.".into(),
            parameters: json!({"type":"object","properties":{}}),
        });
    }
    if s.on(Tool::MakePicture) {
        out.push(ToolSpec {
            name: "make_picture".into(),
            description: "Make one picture from a description with a paid cloud model. The person sees the cost and must allow it first. Use only when they ask for a picture.".into(),
            parameters: json!({"type":"object","properties":{"prompt":{"type":"string","description":"What the picture should show"}},"required":["prompt"]}),
        });
    }
    if s.on(Tool::RunPython) {
        out.push(ToolSpec {
            name: "run_python".into(),
            description: format!("Run Python code in a locked box on the person's computer and get what it prints (and any matplotlib pictures). It has no internet, can't see the person's files except a folder they picked, and stops after {} seconds. Only the standard library plus {} are available. Print what you want to see. Files written to the current folder are offered to the person as downloads. The person reads and approves the code every time.", crate::sandbox::RUN_SECONDS, crate::sandbox::PACKAGES.join(", ")),
            parameters: json!({"type":"object","properties":{"code":{"type":"string","description":"The Python code to run"}},"required":["code"]}),
        });
    }
    out
}

// ---------- events shown on the cards ----------

/// Where a tool call stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ToolStatus {
    /// Waiting for the person to choose.
    Asking,
    Running,
    Done,
    Declined,
    Failed,
}

impl ToolStatus {
    /// The word saved with a result in the chat.
    pub fn word(self) -> &'static str {
        match self {
            ToolStatus::Asking => "asking",
            ToolStatus::Running => "running",
            ToolStatus::Done => "done",
            ToolStatus::Declined => "declined",
            ToolStatus::Failed => "failed",
        }
    }
}

/// A tool call as the screens see it (`ChatEvent::tool`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolEvent {
    pub call_id: String,
    pub name: String,
    /// Plain words, for example "Read D:\Notes\budget.txt".
    pub summary: String,
    /// The arguments as JSON text, shown behind "Show details".
    pub arguments: String,
    pub status: ToolStatus,
    pub result: Option<String>,
    /// The connection the tool comes from (P34), shown on the card. `None` for the built-in tools.
    #[serde(default)]
    pub server: Option<String>,
}

/// The person's answer on a card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Decision {
    Once,
    /// Allow this tool for the rest of this chat (until the app is closed).
    Always,
    Deny,
}

/// A card waiting for an answer.
struct Card {
    tool: String,
    summary: String,
    arguments: String,
    /// The MCP connection the tool comes from (P34).
    server: Option<String>,
    tx: tokio::sync::oneshot::Sender<Decision>,
}

type Waiting = std::collections::HashMap<(String, String), Card>;

/// Cards waiting for an answer, and the tools the person allowed "for this chat".
#[derive(Default)]
pub struct Approvals {
    pending: std::sync::Mutex<Waiting>,
    always: std::sync::Mutex<std::collections::HashMap<String, std::collections::HashSet<String>>>,
    /// For a card that runs on a screen (Python): the secret the screen that pressed "Allow once" sent with its
    /// answer. Only that screen knows it, so only that screen runs the code, reads the folder and sends the result.
    runners: std::sync::Mutex<std::collections::HashMap<(String, String), String>>,
}

impl Approvals {
    /// Starts waiting for the person's answer about one call.
    pub fn ask(
        &self,
        chat_id: &str,
        call_id: &str,
        tool: &str,
        summary: &str,
        arguments: &str,
        server: Option<String>,
    ) -> tokio::sync::oneshot::Receiver<Decision> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.pending.lock().unwrap().insert(
            (chat_id.into(), call_id.into()),
            Card {
                tool: tool.into(),
                summary: summary.into(),
                arguments: arguments.into(),
                server,
                tx,
            },
        );
        rx
    }

    /// The cards of this chat that are waiting right now, so a screen that opens (or reloads) can show them.
    pub fn pending_for(&self, chat_id: &str) -> Vec<ToolEvent> {
        let mut out: Vec<ToolEvent> = self
            .pending
            .lock()
            .unwrap()
            .iter()
            .filter(|((c, _), _)| c == chat_id)
            .map(|((_, call_id), card)| ToolEvent {
                call_id: call_id.clone(),
                name: card.tool.clone(),
                summary: card.summary.clone(),
                arguments: card.arguments.clone(),
                status: ToolStatus::Asking,
                result: None,
                server: card.server.clone(),
            })
            .collect();
        out.sort_by(|a, b| a.call_id.cmp(&b.call_id));
        out
    }

    /// Forgets everything about a chat that was deleted: open cards (their reply ends as declined) and
    /// "Always allow" choices.
    pub fn forget_chat(&self, chat_id: &str) {
        self.pending.lock().unwrap().retain(|(c, _), _| c != chat_id);
        self.always.lock().unwrap().remove(chat_id);
        self.runners.lock().unwrap().retain(|(c, _), _| c != chat_id);
    }

    /// Gives the person's answer. Only a card that is waiting can be answered.
    pub fn answer(&self, chat_id: &str, call_id: &str, d: Decision) -> Result<()> {
        self.answer_from(chat_id, call_id, d, None)
    }

    /// Gives the person's answer, from a screen that can run code itself (`runner`: a secret it made for this
    /// card, see [`Approvals::take_runner`]). Python's card needs one for "Allow once": the code runs on the
    /// screen that allowed it, never on a screen that didn't, and a refused answer leaves the card open.
    pub fn answer_from(&self, chat_id: &str, call_id: &str, d: Decision, runner: Option<&str>) -> Result<()> {
        let mut pending = self.pending.lock().unwrap();
        let key = (chat_id.to_string(), call_id.to_string());
        let on_screen = pending.get(&key).is_some_and(|c| runs_on_screen(&c.tool));
        // Code is asked about every time. The card stays open so the person can still choose Once or No.
        if d == Decision::Always && pending.get(&key).is_some_and(|c| never_always(&c.tool)) {
            return Err(OnyxError::Invalid(
                "This is always asked about first. Choose \"Allow once\" or \"Don't allow\".".into(),
            ));
        }
        if on_screen && d == Decision::Once && !runner.is_some_and(valid_runner) {
            return Err(OnyxError::Invalid(
                "Python runs on the screen that allows it. Answer this card in the Onyx Studio app.".into(),
            ));
        }
        let waiting = pending.remove(&key);
        if let (true, Decision::Once, Some(r), Some(_)) = (on_screen, d, runner, waiting.as_ref()) {
            self.runners.lock().unwrap().insert(key, r.to_string());
        }
        drop(pending);
        let Some(Card { tool, tx, .. }) = waiting else {
            return Err(OnyxError::NotFound(
                "That question has already been answered, or the reply was stopped.".into(),
            ));
        };
        if d == Decision::Always {
            self.always
                .lock()
                .unwrap()
                .entry(chat_id.to_string())
                .or_default()
                .insert(tool);
        }
        let _ = tx.send(d);
        Ok(())
    }

    /// Stops waiting (the reply was stopped).
    pub fn forget(&self, chat_id: &str, call_id: &str) {
        let key = (chat_id.to_string(), call_id.to_string());
        self.pending.lock().unwrap().remove(&key);
        self.runners.lock().unwrap().remove(&key);
    }

    /// The secret of the screen that allowed this card to run code (once: it is removed).
    pub fn take_runner(&self, chat_id: &str, call_id: &str) -> Option<String> {
        self.runners
            .lock()
            .unwrap()
            .remove(&(chat_id.to_string(), call_id.to_string()))
    }

    /// True when the person chose "Always allow for this chat" for this tool.
    pub fn is_always(&self, chat_id: &str, tool: &str) -> bool {
        !never_always(tool)
            && self
            .always
            .lock()
            .unwrap()
            .get(chat_id)
            .is_some_and(|s| s.contains(tool))
    }
}

/// Tools that are asked about every time, whatever "Always allow" was chosen on another card: code, and
/// pictures (paid: each card shows its own cost).
pub fn never_always(tool: &str) -> bool {
    tool == "run_python" || tool == "make_picture"
}

/// Tools whose work is done on the screen that allowed the card (Python, in that screen's sandbox).
pub fn runs_on_screen(tool: &str) -> bool {
    tool == "run_python"
}

/// A screen's secret for one card: 32 to 128 letters, digits, `-` or `_` (the app sends 64 random hex digits).
pub fn valid_runner(r: &str) -> bool {
    (32..=128).contains(&r.len()) && r.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The longest code the AI may send in one call.
const MAX_CODE_CHARS: usize = 50_000;

// ---------- paths ----------

fn strip_verbatim(s: &str) -> String {
    // `\\?\UNC\server\share\x` is the long form of the network path `\\server\share\x`.
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{rest}");
    }
    s.strip_prefix(r"\\?\").unwrap_or(s).to_string()
}

fn fold(s: &OsStr) -> String {
    let s = strip_verbatim(&s.to_string_lossy());
    if cfg!(windows) {
        s.to_lowercase()
    } else {
        s
    }
}

/// The path as comparable pieces, read as plain text. `None` when it holds a `..` (refused outright).
fn pieces(p: &Path) -> Option<Vec<String>> {
    let mut v = Vec::new();
    for c in p.components() {
        match c {
            Component::Prefix(x) => v.push(fold(x.as_os_str())),
            Component::RootDir => v.push("/".into()),
            Component::Normal(s) => v.push(fold(s)),
            Component::CurDir => {}
            Component::ParentDir => return None,
        }
    }
    Some(v)
}

fn inside(path: &[String], root: &[String]) -> bool {
    !root.is_empty() && path.len() >= root.len() && path[..root.len()] == *root
}

const OUTSIDE: &str =
    "That isn't inside a folder you shared with the AI. Folders are added in Settings > Tools.";

/// Step 1, with no disk access: a full path, no `..`, and inside one of the folders when read as text.
/// Returns the folder it is inside.
pub fn check_path_text(raw: &str, folders: &[String]) -> std::result::Result<PathBuf, String> {
    if raw.trim().is_empty() || raw.contains('\0') {
        return Err("Give the full path of a file or folder.".into());
    }
    let p = Path::new(raw.trim());
    if !p.is_absolute() {
        return Err("Give the full path, starting from the drive or the root folder.".into());
    }
    let Some(want) = pieces(p) else {
        return Err("Paths with \"..\" aren't allowed.".into());
    };
    folders
        .iter()
        .find(|f| pieces(Path::new(f)).is_some_and(|r| inside(&want, &r)))
        .map(PathBuf::from)
        .ok_or_else(|| OUTSIDE.to_string())
}

/// Both steps: the text check, then the real path on disk (links followed) checked against the real folder.
pub fn resolve_allowed(raw: &str, folders: &[String]) -> std::result::Result<PathBuf, String> {
    let root = check_path_text(raw, folders)?;
    let real = std::fs::canonicalize(raw.trim())
        .map_err(|_| "That file or folder isn't there.".to_string())?;
    let real_root = std::fs::canonicalize(&root).map_err(|_| {
        "One of the shared folders can't be opened any more. Check Settings > Tools.".to_string()
    })?;
    match (pieces(&real), pieces(&real_root)) {
        (Some(a), Some(b)) if inside(&a, &b) => Ok(real),
        _ => Err(OUTSIDE.into()),
    }
}

// ---------- calling a tool ----------

/// A call checked and ready to ask about.
#[derive(Debug, Clone, PartialEq)]
pub struct Prepared {
    pub tool: Tool,
    pub summary: String,
}

fn args_of(call: &ToolCall) -> std::result::Result<Value, String> {
    let t = call.arguments.trim();
    if t.is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_str(t).map_err(|_| "The AI sent arguments Onyx Studio couldn't read.".into())
}

fn text_arg(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

/// Checks that a call can be asked about at all (tool is on, arguments make sense, path text is allowed), and
/// words it for the card. Touches no files.
pub fn prepare(call: &ToolCall, s: &ToolSettings) -> std::result::Result<Prepared, String> {
    let tool = Tool::from_name(&call.name)
        .filter(|t| s.on(*t))
        .ok_or_else(|| format!("The tool \"{}\" isn't turned on.", call.name))?;
    let a = args_of(call)?;
    let summary = match tool {
        Tool::ReadFile => {
            let p = text_arg(&a, "path");
            check_path_text(&p, &s.folders)?;
            format!("Read {p}")
        }
        Tool::ListFolder => {
            let p = text_arg(&a, "path");
            if p.trim().is_empty() {
                "List the folders you shared".to_string()
            } else {
                check_path_text(&p, &s.folders)?;
                format!("List the files in {p}")
            }
        }
        Tool::Calculator => format!("Work out {}", text_arg(&a, "expression")),
        Tool::CurrentTime => "Check the date and time".to_string(),
        Tool::MakePicture => {
            let prompt = text_arg(&a, "prompt");
            if prompt.trim().is_empty() {
                return Err("Describe the picture first.".into());
            }
            picture_summary(s, prompt.trim())
        }
        Tool::RunPython => {
            let code = text_arg(&a, "code");
            if code.trim().is_empty() {
                return Err("The AI sent no Python code to run.".into());
            }
            if code.chars().count() > MAX_CODE_CHARS {
                return Err("The Python code is too long to run (50,000 characters at most).".into());
            }
            "Run this Python code (no internet, no access to your files)".to_string()
        }
    };
    Ok(Prepared { tool, summary })
}

/// The card's sentence for a picture: the cost comes first, with "paid" and where the words are sent.
pub fn picture_summary(s: &ToolSettings, prompt: &str) -> String {
    let kind = crate::images::kind_from_id(&s.image_provider);
    let cost = crate::images::cost_label(kind.and_then(|k| crate::images::price_for(k, &s.image_model)));
    picture_summary_with_cost(s, prompt, &cost)
}

/// The card's sentence for a picture with a cost worked out elsewhere (for example OpenRouter's live price).
pub fn picture_summary_with_cost(s: &ToolSettings, prompt: &str, cost: &str) -> String {
    let shown: String = prompt.chars().take(200).collect();
    format!(
        "Make a picture ({cost}, paid) with {} from {}. Your description is sent to the cloud: \u{201c}{shown}\u{201d}",
        s.image_model, s.image_provider
    )
}

/// A picture or PDF a tool hands to the AI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolAttachment {
    pub name: String,
    pub mime: String,
    pub bytes: Vec<u8>,
}

/// What a tool returned.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ToolOutput {
    pub text: String,
    pub attachment: Option<ToolAttachment>,
    /// More pictures from the same call (Python can draw several).
    pub extra: Vec<ToolAttachment>,
}

impl ToolOutput {
    fn text(t: impl Into<String>) -> Self {
        ToolOutput {
            text: t.into(),
            attachment: None,
            extra: Vec::new(),
        }
    }
}

/// Runs approved calls. The real one is [`BuiltinTools`]; tests swap in their own.
#[async_trait]
pub trait ToolRunner: Send + Sync {
    async fn run(
        &self,
        call: &ToolCall,
        settings: &ToolSettings,
    ) -> std::result::Result<ToolOutput, String>;
}

/// The four built-in tools.
pub struct BuiltinTools;

#[async_trait]
impl ToolRunner for BuiltinTools {
    async fn run(
        &self,
        call: &ToolCall,
        settings: &ToolSettings,
    ) -> std::result::Result<ToolOutput, String> {
        // Everything is checked again here: the settings may have changed while the card was open.
        let prepared = prepare(call, settings)?;
        let a = args_of(call)?;
        let folders = settings.folders.clone();
        match prepared.tool {
            Tool::Calculator => calculate(&text_arg(&a, "expression")).map(ToolOutput::text),
            Tool::CurrentTime => Ok(ToolOutput::text(current_time_text())),
            Tool::ReadFile => {
                let p = text_arg(&a, "path");
                tokio::task::spawn_blocking(move || read_file(&p, &folders))
                    .await
                    .map_err(|_| "The tool stopped unexpectedly.".to_string())?
            }
            Tool::ListFolder => {
                let p = text_arg(&a, "path");
                tokio::task::spawn_blocking(move || list_folder(&p, &folders))
                    .await
                    .map_err(|_| "The tool stopped unexpectedly.".to_string())?
            }
            // Pictures need the connected providers, so the chat service runs them itself (chats.rs).
            Tool::MakePicture => Err("Pictures are made by the chat service.".into()),
            // Python runs in the screens' sandbox, started by the reply loop (`chats.rs`), never here.
            Tool::RunPython => Err("Python runs in the app's sandbox, not here.".into()),
        }
    }
}

/// Runs a call, giving up after `limit` (the screens and the model are told it took too long).
pub async fn run_with_timeout(
    limit: Duration,
    fut: impl std::future::Future<Output = std::result::Result<ToolOutput, String>>,
) -> std::result::Result<ToolOutput, String> {
    match tokio::time::timeout(limit, fut).await {
        Ok(r) => r,
        Err(_) => Err(format!(
            "The tool took longer than {} seconds and was stopped.",
            limit.as_secs()
        )),
    }
}

fn current_time_text() -> String {
    let now = chrono::Local::now();
    format!(
        "It is {} (time zone UTC{}).",
        now.format("%A, %-d %B %Y, %H:%M:%S"),
        now.format("%:z")
    )
}

fn read_file(raw: &str, folders: &[String]) -> std::result::Result<ToolOutput, String> {
    let path = resolve_allowed(raw, folders)?;
    let meta = std::fs::metadata(&path).map_err(|_| "That file isn't there.".to_string())?;
    if !meta.is_file() {
        return Err(
            "That is a folder, not a file. Use the folder tool to see what is in it.".into(),
        );
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".into());
    let mime = crate::chats::mime_for(&name);
    if mime == "application/pdf" || mime.starts_with("image/") {
        if meta.len() > MAX_ATTACHMENT_BYTES {
            return Err("That file is too big to hand to the AI (limit 15 MB).".into());
        }
        // Read one byte past the limit: a file that grew after the size check above is still refused.
        let (bytes, over) = read_text_capped(&path, MAX_ATTACHMENT_BYTES)
            .map_err(|_| "That file couldn't be read.".to_string())?;
        if over {
            return Err("That file is too big to hand to the AI (limit 15 MB).".into());
        }
        return Ok(ToolOutput {
            text: format!("The file {name} is attached below."),
            attachment: Some(ToolAttachment { name, mime, bytes }),
            extra: Vec::new(),
        });
    }
    // One byte more than the limit is read, so a file that grew since `metadata` is still noticed and cut.
    let (buf, more) = read_text_capped(&path, MAX_TEXT_BYTES)
        .map_err(|_| "That file couldn't be read.".to_string())?;
    if buf.contains(&0) {
        return Err("That isn't a text file, a PDF or a picture, so the AI can't read it.".into());
    }
    let mut text = match String::from_utf8(buf) {
        Ok(t) => t,
        Err(e) => {
            // A multi-byte character cut at the limit is fine; anything else isn't text.
            let valid = e.utf8_error().valid_up_to();
            if e.as_bytes().len() - valid > 3 {
                return Err(
                    "That isn't a text file, a PDF or a picture, so the AI can't read it.".into(),
                );
            }
            String::from_utf8_lossy(&e.as_bytes()[..valid]).into_owned()
        }
    };
    if more || meta.len() > MAX_TEXT_BYTES {
        text.push_str(&format!(
            "\n\n[Shortened: the file is {} bytes or more; this is the first {}.]",
            meta.len().max(MAX_TEXT_BYTES + 1),
            MAX_TEXT_BYTES
        ));
    }
    Ok(ToolOutput::text(text))
}

/// Reads at most `max` bytes (looking one byte further to learn whether there was more).
fn read_text_capped(path: &Path, max: u64) -> std::io::Result<(Vec<u8>, bool)> {
    use std::io::Read;
    let mut buf = Vec::new();
    std::fs::File::open(path)?
        .take(max + 1)
        .read_to_end(&mut buf)?;
    let more = buf.len() as u64 > max;
    buf.truncate(max as usize);
    Ok((buf, more))
}

fn list_folder(raw: &str, folders: &[String]) -> std::result::Result<ToolOutput, String> {
    if raw.trim().is_empty() {
        return Ok(ToolOutput::text(format!(
            "Shared folders:\n{}",
            folders.join("\n")
        )));
    }
    let path = resolve_allowed(raw, folders)?;
    if !path.is_dir() {
        return Err("That is a file, not a folder.".into());
    }
    let mut names: Vec<String> = std::fs::read_dir(&path)
        .map_err(|_| "That folder couldn't be opened.".to_string())?
        .filter_map(|e| e.ok())
        .map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            // `DirEntry::file_type` does not follow links, so a link is listed as a plain name.
            match e.file_type() {
                Ok(t) if t.is_dir() => format!("{n}/"),
                _ => n,
            }
        })
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    let total = names.len();
    names.truncate(MAX_LIST_ENTRIES);
    let mut out = names.join("\n");
    if total > MAX_LIST_ENTRIES {
        out.push_str(&format!("\n[{} more not shown]", total - MAX_LIST_ENTRIES));
    }
    if out.is_empty() {
        out = "(empty folder)".into();
    }
    Ok(ToolOutput::text(out))
}

// ---------- exact arithmetic ----------

/// An exact fraction, always reduced with a positive bottom.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Frac {
    n: i128,
    d: i128,
}

fn gcd(a: u128, b: u128) -> u128 {
    let (mut a, mut b) = (a, b);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

impl Frac {
    fn new(n: i128, d: i128) -> Option<Frac> {
        // i128::MIN has no positive twin, so it is refused: every kept value can be negated and measured safely.
        if d == 0 || n == i128::MIN || d == i128::MIN {
            return None;
        }
        let g = i128::try_from(gcd(n.unsigned_abs(), d.unsigned_abs()))
            .ok()?
            .max(1);
        let s: i128 = if d < 0 { -1 } else { 1 };
        Some(Frac {
            n: s.checked_mul(n / g)?,
            d: s.checked_mul(d / g)?,
        })
    }
    fn add(self, o: Frac) -> Option<Frac> {
        Frac::new(
            self.n
                .checked_mul(o.d)?
                .checked_add(o.n.checked_mul(self.d)?)?,
            self.d.checked_mul(o.d)?,
        )
    }
    fn neg(self) -> Option<Frac> {
        Some(Frac {
            n: self.n.checked_neg()?,
            d: self.d,
        })
    }
    fn mul(self, o: Frac) -> Option<Frac> {
        Frac::new(self.n.checked_mul(o.n)?, self.d.checked_mul(o.d)?)
    }
    fn div(self, o: Frac) -> Option<Frac> {
        Frac::new(self.n.checked_mul(o.d)?, self.d.checked_mul(o.n)?)
    }
    fn pow(self, e: i128) -> Option<Frac> {
        let mut base = if e < 0 {
            Frac::new(self.d, self.n)?
        } else {
            self
        };
        let mut e = e.unsigned_abs();
        let mut acc = Frac { n: 1, d: 1 };
        while e > 0 {
            if e & 1 == 1 {
                acc = acc.mul(base)?;
            }
            e >>= 1;
            if e > 0 {
                base = base.mul(base)?;
            }
        }
        Some(acc)
    }
}

struct Calc<'a> {
    chars: Vec<char>,
    at: usize,
    src: &'a str,
}

const BAD: &str = "Onyx Studio couldn't read that sum. Use numbers, + - * / ^ and brackets.";
const BIG: &str = "That number is too large.";

impl Calc<'_> {
    fn peek(&mut self) -> Option<char> {
        while self.chars.get(self.at).is_some_and(|c| c.is_whitespace()) {
            self.at += 1;
        }
        self.chars.get(self.at).copied()
    }
    fn expr(&mut self, depth: u32) -> std::result::Result<Frac, String> {
        if depth > 64 {
            return Err(BAD.into());
        }
        let mut v = self.term(depth)?;
        while let Some(c) = self.peek() {
            let sub = match c {
                '+' => false,
                '-' | '−' => true,
                _ => break,
            };
            self.at += 1;
            let r = self.term(depth)?;
            v = (if sub {
                r.neg().and_then(|n| v.add(n))
            } else {
                v.add(r)
            })
            .ok_or(BIG)?;
        }
        Ok(v)
    }
    fn term(&mut self, depth: u32) -> std::result::Result<Frac, String> {
        let mut v = self.unary(depth)?;
        while let Some(c) = self.peek() {
            let div = match c {
                '*' | '×' | 'x' => false,
                '/' | '÷' => true,
                _ => break,
            };
            self.at += 1;
            let r = self.unary(depth)?;
            if div && r.n == 0 {
                return Err("You can't divide by zero.".into());
            }
            v = (if div { v.div(r) } else { v.mul(r) }).ok_or(BIG)?;
        }
        Ok(v)
    }
    fn unary(&mut self, depth: u32) -> std::result::Result<Frac, String> {
        match self.peek() {
            Some('-' | '−') => {
                self.at += 1;
                self.unary(depth + 1)?.neg().ok_or_else(|| BIG.to_string())
            }
            Some('+') => {
                self.at += 1;
                self.unary(depth + 1)
            }
            _ => self.power(depth),
        }
    }
    fn power(&mut self, depth: u32) -> std::result::Result<Frac, String> {
        let base = self.atom(depth)?;
        if self.peek() == Some('^') {
            self.at += 1;
            let e = self.unary(depth + 1)?;
            if e.d != 1 || e.n.unsigned_abs() > 1000 {
                return Err("Powers must be whole numbers up to 1000.".into());
            }
            if base.n == 0 && e.n < 0 {
                return Err("You can't divide by zero.".into());
            }
            return base.pow(e.n).ok_or_else(|| BIG.to_string());
        }
        Ok(base)
    }
    fn atom(&mut self, depth: u32) -> std::result::Result<Frac, String> {
        match self.peek() {
            Some('(') => {
                self.at += 1;
                let v = self.expr(depth + 1)?;
                if self.peek() != Some(')') {
                    return Err(BAD.into());
                }
                self.at += 1;
                Ok(v)
            }
            Some(c) if c.is_ascii_digit() || c == '.' => {
                let start = self.at;
                let mut dot = false;
                while let Some(&c) = self.chars.get(self.at) {
                    if c.is_ascii_digit() {
                        self.at += 1;
                    } else if c == '.' && !dot {
                        dot = true;
                        self.at += 1;
                    } else {
                        break;
                    }
                }
                let text: String = self.chars[start..self.at].iter().collect();
                let (int, frac) = text.split_once('.').unwrap_or((&text, ""));
                if (int.is_empty() && frac.is_empty()) || int.len() + frac.len() > 30 {
                    return Err(BAD.into());
                }
                let digits = format!("{int}{frac}");
                let n: i128 = digits.parse().map_err(|_| BAD.to_string())?;
                let d = 10i128.checked_pow(frac.len() as u32).ok_or(BIG)?;
                Frac::new(n, d).ok_or_else(|| BAD.to_string())
            }
            _ => Err(BAD.into()),
        }
    }
}

/// Works out a sum exactly (as a fraction) and writes the answer in plain words.
pub fn calculate(expression: &str) -> std::result::Result<String, String> {
    if expression.len() > 500 {
        return Err(BAD.into());
    }
    let mut c = Calc {
        chars: expression.chars().collect(),
        at: 0,
        src: expression,
    };
    let v = c.expr(0)?;
    if c.peek().is_some() {
        return Err(BAD.into());
    }
    let _ = c.src;
    Ok(format!("{} = {}", expression.trim(), show(v)))
}

fn show(v: Frac) -> String {
    if v.d == 1 {
        return v.n.to_string();
    }
    // Long division, 15 places.
    let neg = v.n < 0;
    let mut rem = v.n.abs() % v.d;
    let int = v.n.abs() / v.d;
    let mut digits = String::new();
    let mut exact = false;
    for _ in 0..15 {
        if rem == 0 {
            exact = true;
            break;
        }
        match rem.checked_mul(10) {
            Some(r) => {
                digits.push(char::from(b'0' + (r / v.d) as u8));
                rem = r % v.d;
            }
            None => break,
        }
    }
    if rem == 0 {
        exact = true;
    }
    let sign = if neg { "-" } else { "" };
    let dec = format!("{sign}{int}.{digits}");
    if exact {
        format!("{dec} (exactly {}/{})", v.n, v.d)
    } else {
        format!("about {dec} (exactly {}/{})", v.n, v.d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(name: &str, args: Value) -> ToolCall {
        ToolCall {
            id: "c1".into(),
            name: name.into(),
            arguments: args.to_string(),
            thought_signature: None,
        }
    }

    fn shared() -> (tempfile::TempDir, ToolSettings) {
        let dir = tempfile::tempdir().unwrap();
        let docs = dir.path().join("docs");
        std::fs::create_dir_all(docs.join("sub")).unwrap();
        std::fs::write(docs.join("budget.txt"), "rent 900").unwrap();
        std::fs::write(docs.join("sub").join("n.md"), "# hi").unwrap();
        std::fs::write(dir.path().join("secret.txt"), "top secret").unwrap();
        let s = save_tool_settings(
            dir.path(),
            ToolSettings {
                read_file: true,
                list_folder: true,
                calculator: true,
                current_time: true,
                run_python: true,
                folders: vec![docs.to_string_lossy().into_owned()],
                ..Default::default()
            },
        )
        .unwrap();
        (dir, s)
    }

    #[test]
    fn everything_is_off_until_turned_on_and_folder_tools_need_a_folder() {
        let dir = tempfile::tempdir().unwrap();
        let s = load_tool_settings(dir.path()).unwrap();
        assert_eq!(s, ToolSettings::default());
        assert!(enabled_specs(&s).is_empty());
        let only_flags = ToolSettings {
            read_file: true,
            list_folder: true,
            ..Default::default()
        };
        assert!(
            enabled_specs(&only_flags).is_empty(),
            "no folder, no file tools"
        );
        let names: Vec<_> = enabled_specs(&ToolSettings {
            calculator: true,
            current_time: true,
            ..Default::default()
        })
        .into_iter()
        .map(|t| t.name)
        .collect();
        assert_eq!(names, ["calculator", "current_time"]);
        // no write, delete, network or shell tool exists
        let (_d, all) = shared();
        for t in enabled_specs(&all) {
            assert!(["read_file", "list_folder", "calculator", "current_time", "run_python", "make_picture"]
                .contains(&t.name.as_str()));
        }
    }

    #[test]
    fn a_folder_that_does_not_exist_is_refused_when_saving() {
        let dir = tempfile::tempdir().unwrap();
        let err = save_tool_settings(
            dir.path(),
            ToolSettings {
                folders: vec![dir.path().join("nope").to_string_lossy().into_owned()],
                ..Default::default()
            },
        )
        .unwrap_err();
        assert_eq!(err.code(), "invalid");
    }

    #[test]
    fn paths_inside_the_folder_are_allowed() {
        let (dir, s) = shared();
        let ok = dir.path().join("docs").join("budget.txt");
        let got = resolve_allowed(&ok.to_string_lossy(), &s.folders).unwrap();
        assert!(got.ends_with("budget.txt"));
        let sub = dir.path().join("docs").join("sub");
        assert!(resolve_allowed(&sub.to_string_lossy(), &s.folders).is_ok());
    }

    #[test]
    fn outside_dotdot_and_relative_paths_are_refused_before_the_disk_is_touched() {
        let (dir, s) = shared();
        // The file outside exists, but the refusal must not depend on that: use names that don't exist.
        let outside = dir.path().join("secret.txt");
        assert_eq!(
            check_path_text(&outside.to_string_lossy(), &s.folders).unwrap_err(),
            OUTSIDE
        );
        let dotdot = format!("{}/../secret.txt", dir.path().join("docs").display());
        assert!(check_path_text(&dotdot, &s.folders)
            .unwrap_err()
            .contains(".."));
        let dotdot_missing = format!(
            "{}/../nothing-here/x.txt",
            dir.path().join("docs").display()
        );
        assert!(
            check_path_text(&dotdot_missing, &s.folders)
                .unwrap_err()
                .contains(".."),
            "refused as a path, not as 'missing'"
        );
        assert!(check_path_text("budget.txt", &s.folders)
            .unwrap_err()
            .contains("full path"));
        assert!(check_path_text("", &s.folders).is_err());
        assert!(check_path_text("/etc/passwd", &s.folders).is_err());
        // a folder whose name merely starts the same is not inside
        let sibling = format!("{}-other/x.txt", dir.path().join("docs").display());
        assert!(check_path_text(&sibling, &s.folders).is_err());
        // resolve_allowed refuses the same things
        assert!(resolve_allowed(&dotdot, &s.folders).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_that_leads_out_of_the_folder_is_refused() {
        let (dir, s) = shared();
        let link = dir.path().join("docs").join("shortcut.txt");
        std::os::unix::fs::symlink(dir.path().join("secret.txt"), &link).unwrap();
        // Inside by its name, outside once resolved.
        assert!(check_path_text(&link.to_string_lossy(), &s.folders).is_ok());
        assert_eq!(
            resolve_allowed(&link.to_string_lossy(), &s.folders).unwrap_err(),
            OUTSIDE
        );
        let out = read_file(&link.to_string_lossy(), &s.folders);
        assert!(out.is_err(), "the secret must not be read");
        // a linked folder too
        let dlink = dir.path().join("docs").join("up");
        std::os::unix::fs::symlink(dir.path(), &dlink).unwrap();
        let via = dlink.join("secret.txt");
        assert!(resolve_allowed(&via.to_string_lossy(), &s.folders).is_err());
        // a link that stays inside is fine
        let inner = dir.path().join("docs").join("inner.txt");
        std::os::unix::fs::symlink(dir.path().join("docs").join("budget.txt"), &inner).unwrap();
        assert!(read_file(&inner.to_string_lossy(), &s.folders).is_ok());
    }

    #[cfg(windows)]
    #[test]
    fn a_junction_that_leads_out_of_the_folder_is_refused() {
        let (dir, s) = shared();
        let junction = dir.path().join("docs").join("jump");
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&junction)
            .arg(dir.path())
            .status()
            .unwrap();
        assert!(status.success(), "mklink /J failed");
        let via = junction.join("secret.txt");
        assert!(check_path_text(&via.to_string_lossy(), &s.folders).is_ok());
        assert_eq!(
            resolve_allowed(&via.to_string_lossy(), &s.folders).unwrap_err(),
            OUTSIDE
        );
        assert!(read_file(&via.to_string_lossy(), &s.folders).is_err());
    }

    #[test]
    fn prepare_words_the_card_and_refuses_what_cannot_run() {
        let (dir, s) = shared();
        let f = dir.path().join("docs").join("budget.txt");
        let p = prepare(&call("read_file", json!({"path": f.to_string_lossy()})), &s).unwrap();
        assert_eq!(p.summary, format!("Read {}", f.display()));
        assert_eq!(
            prepare(&call("current_time", json!({})), &s)
                .unwrap()
                .summary,
            "Check the date and time"
        );
        assert!(
            prepare(&call("calculator", json!({"expression":"1+1"})), &s)
                .unwrap()
                .summary
                .starts_with("Work out")
        );
        assert!(prepare(&call("read_file", json!({"path":"/etc/passwd"})), &s).is_err());
        assert!(
            prepare(&call("delete_file", json!({"path":"x"})), &s).is_err(),
            "unknown tools are refused"
        );
        assert!(prepare(&call("shell", json!({"command":"ls"})), &s).is_err());
        let off = ToolSettings {
            calculator: true,
            ..Default::default()
        };
        assert!(
            prepare(&call("current_time", json!({})), &off).is_err(),
            "a tool that is off is refused"
        );
        let bad = ToolCall {
            id: "x".into(),
            name: "calculator".into(),
            arguments: "{oops".into(),
            thought_signature: None,
        };
        assert!(prepare(&bad, &s).is_err());
    }

    #[tokio::test]
    async fn read_and_list_work_inside_the_folder_only() {
        let (dir, s) = shared();
        let f = dir.path().join("docs").join("budget.txt");
        let out = BuiltinTools
            .run(&call("read_file", json!({"path": f.to_string_lossy()})), &s)
            .await
            .unwrap();
        assert_eq!(out.text, "rent 900");
        let docs = dir.path().join("docs");
        let list = BuiltinTools
            .run(
                &call("list_folder", json!({"path": docs.to_string_lossy()})),
                &s,
            )
            .await
            .unwrap();
        assert_eq!(list.text, "budget.txt\nsub/");
        let roots = BuiltinTools
            .run(&call("list_folder", json!({})), &s)
            .await
            .unwrap();
        assert!(roots.text.contains("docs"));
        let secret = dir.path().join("secret.txt");
        let err = BuiltinTools
            .run(
                &call("read_file", json!({"path": secret.to_string_lossy()})),
                &s,
            )
            .await
            .unwrap_err();
        assert_eq!(err, OUTSIDE);
    }

    #[test]
    fn pictures_and_pdfs_are_attached_and_binary_files_are_not_read() {
        let (dir, s) = shared();
        let docs = dir.path().join("docs");
        std::fs::write(docs.join("a.png"), [0x89, b'P', b'N', b'G']).unwrap();
        std::fs::write(docs.join("r.pdf"), b"%PDF-1.4").unwrap();
        std::fs::write(docs.join("blob.bin"), [0u8, 1, 2, 3]).unwrap();
        let img = read_file(&docs.join("a.png").to_string_lossy(), &s.folders).unwrap();
        assert_eq!(img.attachment.as_ref().unwrap().mime, "image/png");
        let pdf = read_file(&docs.join("r.pdf").to_string_lossy(), &s.folders).unwrap();
        assert_eq!(pdf.attachment.unwrap().mime, "application/pdf");
        assert!(read_file(&docs.join("blob.bin").to_string_lossy(), &s.folders).is_err());
        assert!(
            read_file(&docs.to_string_lossy(), &s.folders).is_err(),
            "a folder is not a file"
        );
    }

    #[test]
    fn long_text_is_shortened_with_a_note() {
        let (dir, s) = shared();
        let p = dir.path().join("docs").join("big.txt");
        std::fs::write(&p, "é".repeat(150_000)).unwrap();
        let out = read_file(&p.to_string_lossy(), &s.folders).unwrap();
        assert!(out.text.contains("[Shortened"));
    }

    #[test]
    fn the_calculator_is_exact() {
        assert_eq!(
            calculate("0.1 + 0.2").unwrap(),
            "0.1 + 0.2 = 0.3 (exactly 3/10)"
        );
        assert_eq!(calculate("2^10").unwrap(), "2^10 = 1024");
        assert_eq!(calculate("(12.5 + 3) * 4").unwrap(), "(12.5 + 3) * 4 = 62");
        assert_eq!(
            calculate("-3 + 10 / 4").unwrap(),
            "-3 + 10 / 4 = -0.5 (exactly -1/2)"
        );
        assert!(calculate("1/3")
            .unwrap()
            .contains("about 0.333333333333333 (exactly 1/3)"));
        assert_eq!(calculate("2^-2").unwrap(), "2^-2 = 0.25 (exactly 1/4)");
        assert!(calculate("1/0").is_err());
        assert!(calculate("2^5000").is_err());
        assert!(calculate("99999999999999999999^9").is_err());
        assert!(calculate("system('rm -rf /')").is_err(), "no code runs");
        assert!(calculate("1 +").is_err());
        assert!(calculate("2 3").is_err());
        assert!(calculate(&"(".repeat(200)).is_err());
    }

    #[test]
    fn numbers_that_would_overflow_get_a_plain_answer() {
        // -2^127 is i128::MIN, which can't be negated or measured safely.
        for sum in ["(-2)^127", "(-2)^127/3", "-2^127", "0-(2^127)"] {
            let r = calculate(sum);
            assert_eq!(r, Err("That number is too large.".to_string()), "{sum}");
        }
        assert!(calculate("2^126").is_ok());
        assert_eq!(calculate("1/0"), Err("You can't divide by zero.".to_string()));
        assert_eq!(calculate("0^-1"), Err("You can't divide by zero.".to_string()));
    }

    #[test]
    fn windows_network_share_paths_lose_only_the_verbatim_prefix() {
        assert_eq!(strip_verbatim(r"\\?\UNC\server\share\x"), r"\\server\share\x");
        assert_eq!(strip_verbatim(r"\\?\C:\Users\a"), r"C:\Users\a");
        assert_eq!(strip_verbatim("/home/a"), "/home/a");
    }

    #[test]
    fn a_picture_that_is_over_the_limit_is_refused_however_the_size_was_reported() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("big.png");
        std::fs::write(&p, vec![1u8; 2000]).unwrap();
        let (bytes, over) = read_text_capped(&p, 1000).unwrap();
        assert!(over && bytes.len() == 1000);
        let (bytes, over) = read_text_capped(&p, 2000).unwrap();
        assert!(!over && bytes.len() == 2000);
    }

    #[test]
    fn a_file_that_grows_past_the_limit_is_still_cut_at_the_limit() {
        let (dir, s) = shared();
        let p = dir.path().join("docs").join("grown.txt");
        std::fs::write(&p, "a".repeat(MAX_TEXT_BYTES as usize + 500)).unwrap();
        let out = read_file(&p.to_string_lossy(), &s.folders).unwrap();
        assert!(out.text.len() < MAX_TEXT_BYTES as usize + 200);
        assert!(out.text.contains("[Shortened"));
        // The size seen up front said "small", but more arrives while reading.
        let read = read_text_capped(&p, MAX_TEXT_BYTES).unwrap();
        assert_eq!(read.0.len() as u64, MAX_TEXT_BYTES);
        assert!(read.1, "reports that more was left");
    }

    #[test]
    fn the_time_names_the_day_and_zone() {
        let t = current_time_text();
        assert!(t.starts_with("It is ") && t.contains("UTC"));
    }

    #[test]
    fn limits_match_the_brief() {
        assert_eq!(MAX_TOOL_CALLS, 8);
        assert_eq!(TOOL_TIMEOUT, Duration::from_secs(10));
        assert_eq!(DECLINED, "The person declined.");
    }

    #[tokio::test(start_paused = true)]
    async fn a_call_that_runs_past_ten_seconds_is_stopped() {
        let slow = async {
            tokio::time::sleep(Duration::from_secs(11)).await;
            Ok(ToolOutput::text("late"))
        };
        let err = run_with_timeout(TOOL_TIMEOUT, slow).await.unwrap_err();
        assert!(err.contains("longer than 10 seconds"));
        let quick = async {
            tokio::time::sleep(Duration::from_secs(9)).await;
            Ok(ToolOutput::text("in time"))
        };
        assert_eq!(
            run_with_timeout(TOOL_TIMEOUT, quick).await.unwrap().text,
            "in time"
        );
    }

    #[test]
    fn python_is_offered_only_when_on_and_always_allow_is_refused() {
        let off = ToolSettings { calculator: true, ..Default::default() };
        assert!(enabled_specs(&off).iter().all(|t| t.name != "run_python"));
        let on = ToolSettings { run_python: true, ..Default::default() };
        let specs = enabled_specs(&on);
        assert_eq!(specs[0].name, "run_python");
        // The card words it, and refuses empty or huge code before anything is asked.
        let call = |args: &str| ToolCall { id: "k".into(), name: "run_python".into(), arguments: args.into(), thought_signature: None };
        assert!(prepare(&call(r#"{"code":"print(1)"}"#), &on).is_ok());
        assert!(prepare(&call(r#"{"code":"  "}"#), &on).is_err());
        assert!(prepare(&call(r#"{"code":"x"}"#), &off).is_err());
        let big = format!(r#"{{"code":"{}"}}"#, "a".repeat(MAX_CODE_CHARS + 1));
        assert!(prepare(&call(&big), &on).is_err());
        // "Always allow" is refused in core and the card stays open for a real answer.
        let a = Approvals::default();
        let mut rx = a.ask("c", "k", "run_python", "Run", "{}", None);
        assert!(a.answer("c", "k", Decision::Always).is_err());
        assert!(!a.is_always("c", "run_python"));
        assert!(rx.try_recv().is_err(), "still waiting");
        a.answer_from("c", "k", Decision::Once, Some(&"a".repeat(64))).unwrap();
        assert_eq!(rx.try_recv().unwrap(), Decision::Once);
        // Other tools still accept "Always".
        let _rx2 = a.ask("c", "k2", "calculator", "Work out", "{}", None);
        a.answer("c", "k2", Decision::Always).unwrap();
        assert!(a.is_always("c", "calculator"));
    }

    /// Python runs on the screen that pressed "Allow once": its answer must carry that screen's secret, which is
    /// handed to the run once. Without one (the `onyx` command, an old screen) the card stays open.
    #[test]
    fn allowing_python_needs_the_screen_that_will_run_it() {
        let a = Approvals::default();
        let secret = "f".repeat(64);
        let mut rx = a.ask("c", "k", "run_python", "Run", "{}", None);
        assert!(a.answer("c", "k", Decision::Once).is_err(), "no screen to run it");
        assert!(a.answer_from("c", "k", Decision::Once, Some("short")).is_err());
        assert!(a.answer_from("c", "k", Decision::Once, Some(&"x/".repeat(20))).is_err());
        assert!(rx.try_recv().is_err(), "the card is still open");
        assert!(a.take_runner("c", "k").is_none());
        a.answer_from("c", "k", Decision::Once, Some(&secret)).unwrap();
        assert_eq!(rx.try_recv().unwrap(), Decision::Once);
        assert_eq!(a.take_runner("c", "k").as_deref(), Some(secret.as_str()));
        assert!(a.take_runner("c", "k").is_none(), "handed over once");
        // A second screen that answers late gets an error and its secret is never stored.
        assert!(a.answer_from("c", "k", Decision::Once, Some(&"e".repeat(64))).is_err());
        assert!(a.take_runner("c", "k").is_none());
        // "Don't allow" needs nothing; other tools ignore a secret.
        let mut rx2 = a.ask("c", "k2", "run_python", "Run", "{}", None);
        a.answer("c", "k2", Decision::Deny).unwrap();
        assert_eq!(rx2.try_recv().unwrap(), Decision::Deny);
        let _rx3 = a.ask("c", "k3", "calculator", "Work out", "{}", None);
        a.answer_from("c", "k3", Decision::Once, Some(&secret)).unwrap();
        assert!(a.take_runner("c", "k3").is_none());
    }
}

#[cfg(test)]
mod picture_tool_tests {
    use super::*;

    fn call(prompt: &str) -> ToolCall {
        ToolCall { id: "1".into(), name: "make_picture".into(), arguments: json!({"prompt": prompt}).to_string(), thought_signature: None }
    }

    #[test]
    fn the_picture_tool_is_off_until_a_picture_model_is_chosen_and_the_card_shows_the_cost() {
        let mut s = ToolSettings { make_picture: true, ..Default::default() };
        assert!(enabled_specs(&s).is_empty(), "no picture model chosen: not offered");
        assert!(prepare(&call("a fox"), &s).is_err());
        s.image_provider = "gemini".into();
        s.image_model = "gemini-2.5-flash-image".into();
        assert_eq!(enabled_specs(&s).iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["make_picture"]);
        let p = prepare(&call("a fox"), &s).unwrap();
        assert!(p.summary.contains("about $0.039") && p.summary.contains("paid") && p.summary.contains("cloud"), "{}", p.summary);
        assert!(prepare(&call("  "), &s).is_err());
        s.make_picture = false;
        assert!(enabled_specs(&s).is_empty());
    }

    /// Every picture is paid, so "Always allow" is refused in core like Python's: the card stays open.
    #[test]
    fn always_allow_is_refused_for_pictures() {
        let a = Approvals::default();
        let mut rx = a.ask("c", "k", "make_picture", "Make a picture", "{}", None);
        assert!(a.answer("c", "k", Decision::Always).is_err());
        assert!(!a.is_always("c", "make_picture"));
        assert!(rx.try_recv().is_err(), "still waiting");
        a.answer("c", "k", Decision::Once).unwrap();
        assert_eq!(rx.try_recv().unwrap(), Decision::Once);
    }
}
