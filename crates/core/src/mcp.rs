//! MCP connections (P34): tools from other programs, through the Model Context Protocol.
//!
//! **Why a small client of our own and not the `rmcp` crate:** `rmcp` is licensed Apache-2.0 only, pulls in a
//! macro and schema stack, and needs a newer Rust than the rest of the project. Onyx Studio needs only four
//! messages (initialize, list tools, call a tool, ping) over two transports, so the client below is about
//! 300 lines with no new dependency, and every safety rule stays in code we can read in one sitting.
//!
//! Safety rules:
//! 1. A connection exists only because the person added it (after seeing the full command or address).
//!    Nothing reads a connection from a file the AI or a web page could touch.
//! 2. A command-line (stdio) server is **never started when it is added or when a chat only offers its tools**.
//!    The tool list is saved when the person presses "Check connection" (which starts it once, then stops it).
//!    It starts the first time a call is approved in a chat, and again only if it stopped.
//! 3. Every call goes through the same approval card as the built-in tools, unless the person chose
//!    "Allow without asking" for that one tool.
//! 4. Bearer tokens and environment values live only in the operating system's secure store.
//! 5. These commands exist on the PC only. A paired phone uses this PC's connections through the chat.
//! 6. What a connection may run (kind, command, arguments, setting names, address, on/off, and which tools are
//!    allowed without asking) is sealed: a fingerprint of those fields is kept in the secure store whenever the
//!    person changes them in the app. A saved file edited by anything else no longer matches, so the connection
//!    is treated as off until the person sees the full command again and confirms it.
//! 7. Nothing a connection sends is read without a limit (16 MB a message), and the program and everything it
//!    started is stopped together with the connection.

use crate::chat_stream::{SseParser, ToolSpec};
use crate::error::{OnyxError, Result};
use crate::secrets::SecretStore;
use crate::store::{load_json, save_json};
use crate::tools::ToolOutput;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::oneshot;

/// How long one MCP call may take (a first start may need to fetch the server, so this is longer than the
/// 10 seconds of the built-in tools).
pub const MCP_TIMEOUT: Duration = Duration::from_secs(60);
/// How long a server may take to start and answer its first message.
pub const START_TIMEOUT: Duration = Duration::from_secs(45);
const PROTOCOL: &str = "2025-06-18";
const MAX_RESULT_CHARS: usize = 200_000;
/// The most a connection may send in one message (one output line, one web answer, one stream event).
pub const MAX_MESSAGE_BYTES: usize = 16 * 1024 * 1024;
/// More tools than this on one connection are not offered.
pub const MAX_TOOLS: usize = 64;
/// A tool whose input description is larger than this is not offered.
pub const MAX_SCHEMA_BYTES: usize = 32 * 1024;
/// Shown in Settings when the saved file no longer matches what the person confirmed.
pub const CHANGED_OUTSIDE: &str =
    "This connection was changed outside Onyx Studio. Check it and turn it back on.";
const TOO_BIG: &str = "The connection sent more than 16 MB at once, so Onyx Studio stopped it.";

// ---------- what is saved ----------

/// How a connection is reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum McpKind {
    /// A program on this PC, talked to through its input and output.
    Stdio,
    /// A web address (Streamable HTTP).
    Http,
}

/// One tool a connection offers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpToolInfo {
    /// The name shown and used by the AI: letters, digits, `_`, `.` and `-` only.
    pub name: String,
    /// The name the connection itself uses, when `name` had other characters replaced. `None` if the same.
    #[serde(default)]
    pub original_name: Option<String>,
    pub description: String,
    pub input_schema: Value,
    /// "Allow without asking" for this tool. Off (ask every time) by default.
    #[serde(default)]
    pub allow_without_asking: bool,
}

/// A connection, as saved and as the screens see it. Secrets are never part of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServer {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub kind: McpKind,
    pub command: String,
    pub args: Vec<String>,
    /// Names of the environment variables set for the program. Their values are in the secure store.
    pub env_names: Vec<String>,
    pub url: String,
    /// Filled in when listing: a token is in the secure store.
    #[serde(default)]
    pub has_token: bool,
    pub tools: Vec<McpToolInfo>,
    /// `not-checked`, `ready`, `running` or `error`.
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub error: Option<String>,
    /// Filled in when listing: the exact command (or address) that will run.
    #[serde(default)]
    pub command_line: String,
    /// Filled in when listing: the full text to confirm again (command plus the names of the secret settings).
    #[serde(default)]
    pub confirm_line: String,
    /// Filled in when listing: the saved file no longer matches what the person confirmed, so the connection is
    /// off until they confirm it again.
    #[serde(default)]
    pub changed_outside: bool,
    /// Filled in when listing: something to check about the address (for example a key in it).
    #[serde(default)]
    pub warning: Option<String>,
    /// Set by "Check connection": tools that were left out and why.
    #[serde(default)]
    pub tools_note: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
struct McpFile {
    servers: Vec<McpServer>,
}

/// An environment variable for a command-line connection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvVar {
    pub name: String,
    pub value: String,
}

/// What the screen sends to add a connection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewMcpServer {
    pub name: String,
    pub kind: McpKind,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: Vec<EnvVar>,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub token: Option<String>,
    /// The command line the person was shown and agreed to. It must match what will run.
    #[serde(default)]
    pub confirmed_command: String,
    /// The person typed a setting name that can change which programs run (such as PATH) and ticked the warning.
    /// Never set by an import.
    #[serde(default)]
    pub allow_risky_env: bool,
}

/// A connection found in an `mcp.json`, checked but not yet added.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportCandidate {
    pub name: String,
    pub kind: McpKind,
    pub command: String,
    pub args: Vec<String>,
    pub env: Vec<EnvVar>,
    pub url: String,
    pub token: Option<String>,
    /// Exactly what would run, to show before adding.
    pub command_line: String,
    /// The full text the person confirms (command plus the names of the secret settings).
    #[serde(default)]
    pub confirm_line: String,
    /// Setting names that can change which programs run; they are not imported.
    #[serde(default)]
    pub risky_env: Vec<String>,
    /// Something to check about the address (for example a key in it).
    #[serde(default)]
    pub warning: Option<String>,
    /// Why it can't be added, in plain words.
    pub problem: Option<String>,
}

/// The tools of all connections, as far as the chat service needs them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpSummary {
    pub servers: usize,
    pub tools: usize,
}

/// A connection's tool as offered to the model.
#[derive(Debug, Clone, PartialEq)]
pub struct ExposedTool {
    /// The name the model uses (`mcp_<id>_<tool>`).
    pub exposed: String,
    pub server_id: String,
    pub server_name: String,
    pub tool: String,
    pub description: String,
    pub schema: Value,
    pub allow_without_asking: bool,
}

impl ExposedTool {
    /// How the model is told about the tool.
    pub fn spec(&self) -> ToolSpec {
        let d = format!(
            "(From the connection \"{}\".) {}",
            self.server_name, self.description
        );
        ToolSpec {
            name: self.exposed.clone(),
            description: d.chars().take(600).collect(),
            parameters: if self.schema.is_object() {
                self.schema.clone()
            } else {
                json!({"type":"object","properties":{}})
            },
        }
    }

    /// The card's sentence, for example `Use read_file from Notes (path: D:\Notes\a.txt)`.
    pub fn summary(&self, arguments: &str) -> String {
        let mut bits = Vec::new();
        if let Ok(Value::Object(m)) = serde_json::from_str::<Value>(arguments) {
            for (k, v) in m.iter().take(3) {
                let shown = match v {
                    Value::String(s) => s.clone(),
                    Value::Number(_) | Value::Bool(_) => v.to_string(),
                    _ => "…".into(),
                };
                bits.push(format!("{}: {}", clean(k, 40), clean(&shown, 80)));
            }
        }
        let args = if bits.is_empty() {
            String::new()
        } else {
            format!(" ({})", bits.join(", "))
        };
        format!(
            "Use {} from {}{args}",
            clean(&self.tool, 64),
            clean(&self.server_name, 60)
        )
    }
}

/// Text safe to show on a card: no control characters, cut to `max` characters.
fn clean(s: &str, max: usize) -> String {
    let t: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let t = t.trim();
    if t.chars().count() > max {
        format!("{}…", t.chars().take(max).collect::<String>())
    } else {
        t.to_string()
    }
}

/// A tool name as shown and used by the AI: letters, digits, `_`, `.` and `-`; anything else becomes `_`.
fn sanitize_tool_name(name: &str) -> String {
    let t: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') {
                c
            } else {
                '_'
            }
        })
        .take(128)
        .collect();
    if t.is_empty() {
        "tool".into()
    } else {
        t
    }
}

fn sanitize_tool(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Characters that separate arguments on the shown line. The screen's `commandLineOf` and `splitCommandLine`
/// use exactly this list, so both sides quote the same way.
fn is_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n'
            | '\u{0B}'
            | '\u{0C}'
            | '\r'
            | ' '
            | '\u{85}'
            | '\u{A0}'
            | '\u{1680}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202F}'
            | '\u{205F}'
            | '\u{3000}'
            | '\u{FEFF}'
    ) || ('\u{2000}'..='\u{200A}').contains(&c)
}

/// The exact command line, for the "this will run" line. It can be read back into exactly the same arguments
/// (the Windows rule, as in `CommandLineToArgvW`): an argument that is empty or has a space or a quote goes in
/// quotes; a quote inside it becomes `\"`; backslashes are doubled only where they come right before a quote or
/// the closing quote. Ordinary paths stay as typed: `D:\Notes`, `"D:\My Notes"`.
pub fn command_line(command: &str, args: &[String]) -> String {
    fn q(s: &str) -> String {
        if !s.is_empty() && !s.chars().any(|c| c == '"' || is_space(c)) {
            return s.to_string();
        }
        let mut out = String::from("\"");
        let mut slashes = 0usize;
        for c in s.chars() {
            match c {
                '\\' => slashes += 1,
                '"' => {
                    out.extend(std::iter::repeat_n('\\', slashes * 2 + 1));
                    out.push('"');
                    slashes = 0;
                }
                _ => {
                    out.extend(std::iter::repeat_n('\\', slashes));
                    out.push(c);
                    slashes = 0;
                }
            }
        }
        out.extend(std::iter::repeat_n('\\', slashes * 2));
        out.push('"');
        out
    }
    std::iter::once(command)
        .chain(args.iter().map(String::as_str))
        .map(q)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The text the person confirms before a command is saved: the exact command line and, under it, the names of
/// the secret settings the program will get (their values stay hidden).
pub fn confirmation_line(command: &str, args: &[String], env_names: &[String]) -> String {
    let mut line = command_line(command, args);
    let mut names: Vec<&str> = Vec::new();
    for n in env_names {
        if !names.contains(&n.as_str()) {
            names.push(n);
        }
    }
    if !names.is_empty() {
        line.push_str("\nSettings: ");
        line.push_str(
            &names
                .iter()
                .map(|n| format!("{n}=… (hidden)"))
                .collect::<Vec<_>>()
                .join(", "),
        );
    }
    line
}

/// Invisible and control characters (Unicode "format" and "control": right-to-left overrides, zero-width
/// characters, byte-order marks, line breaks and the like) could make a command read differently from what runs.
fn has_hidden_chars(s: &str) -> bool {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r"[\p{Cf}\p{Cc}]").expect("valid pattern"))
        .is_match(s)
}

/// Setting names that change which programs run or load, so a connection could be made to run something else.
/// Such a name is only accepted when the person typed it by hand and ticked the warning.
pub fn risky_env_name(n: &str) -> bool {
    let u = n.to_ascii_uppercase();
    matches!(
        u.as_str(),
        "PATH"
            | "PATHEXT"
            | "NODE_OPTIONS"
            | "LD_PRELOAD"
            | "LD_LIBRARY_PATH"
            | "PYTHONPATH"
            | "PYTHONSTARTUP"
            | "COMSPEC"
    ) || u.starts_with("DYLD_")
}

fn valid_env_name(n: &str) -> bool {
    let mut c = n.chars();
    c.next()
        .is_some_and(|f| f.is_ascii_alphabetic() || f == '_')
        && c.all(|x| x.is_ascii_alphanumeric() || x == '_')
}

/// Whether the address points at this PC. Read with the same parser the request uses, so an address such as
/// `http://example.com\@localhost/` (which goes to example.com) can't pass for this PC.
fn is_local_host(url: &str) -> bool {
    let Ok(u) = reqwest::Url::parse(url.trim()) else {
        return false;
    };
    let host = u.host_str().unwrap_or("");
    matches!(host, "localhost" | "127.0.0.1" | "[::1]") || host.ends_with(".localhost")
}

/// The address rule: https:// on the internet, http:// only for this PC (and a token never in the open).
fn check_url(url: &str) -> std::result::Result<(), String> {
    let u = url.trim();
    if has_hidden_chars(u) {
        return Err("The address can't contain hidden or control characters.".into());
    }
    let Ok(parsed) = reqwest::Url::parse(u) else {
        return Err("The address must start with https:// (or http:// for this PC).".into());
    };
    if !(u.starts_with("https://") || u.starts_with("http://")) {
        return Err("The address must start with https:// (or http:// for this PC).".into());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("The address can't have a user name or password in it. Use the access token box instead.".into());
    }
    if u.starts_with("http://") && !is_local_host(u) {
        return Err(
            "Addresses on the internet must use https://, so nothing is sent in the open.".into(),
        );
    }
    Ok(())
}

/// Something worth a second look in an address that is still allowed: a key or token typed into the address
/// is saved in a plain file, unlike the access token.
pub fn url_warning(url: &str) -> Option<String> {
    let u = reqwest::Url::parse(url.trim()).ok()?;
    u.query_pairs()
        .map(|(k, _)| k.to_string())
        .find(|k| {
            let k = k.to_ascii_lowercase();
            k.contains("key")
                || k.contains("token")
                || k.contains("secret")
                || k.contains("passw")
                || matches!(k.as_str(), "auth" | "authorization" | "sig" | "signature" | "pwd" | "sid")
        })
        .map(|k| {
            format!(
                "The address has \"{}\" in it. A key in an address is saved in a plain file and can show up in logs. Use the access token box if the service allows it.",
                clean(&k, 40)
            )
        })
}

/// Why `name`/`command`/`url` can't be a connection, in plain words.
fn check_new(n: &NewMcpServer) -> std::result::Result<(), String> {
    if n.name.trim().is_empty() {
        return Err("Give the connection a name.".into());
    }
    match n.kind {
        McpKind::Stdio => {
            if n.command.trim().is_empty() {
                return Err("Enter the program to run, for example npx.".into());
            }
            if has_hidden_chars(&n.command) || n.args.iter().any(|a| has_hidden_chars(a)) {
                return Err("The command can't contain line breaks, hidden or control characters.".into());
            }
            if let Some(bad) = n.env.iter().find(|e| has_hidden_chars(&e.name)) {
                return Err(format!(
                    "\"{}\" isn't a valid setting name: it has hidden or control characters.",
                    clean(&bad.name, 40)
                ));
            }
            if let Some(bad) = n.env.iter().find(|e| !valid_env_name(&e.name)) {
                return Err(format!(
                    "\"{}\" isn't a valid environment variable name.",
                    bad.name
                ));
            }
            if !n.allow_risky_env {
                if let Some(bad) = n.env.iter().find(|e| risky_env_name(&e.name)) {
                    return Err(format!(
                        "\"{}\" can change which programs run or load, so it isn't accepted here. If you really need it, add the connection by hand and tick the warning.",
                        bad.name
                    ));
                }
            }
        }
        McpKind::Http => {
            check_url(&n.url)?;
        }
    }
    Ok(())
}

// ---------- import ----------

/// Reads an `mcp.json` (Claude Desktop and LM Studio keep their connections in `mcpServers`) and says what each
/// entry would run. Adds nothing.
pub fn parse_mcp_json(text: &str) -> Result<Vec<ImportCandidate>> {
    let v: Value = serde_json::from_str(text)
        .map_err(|_| OnyxError::Invalid("That isn't a valid mcp.json file.".into()))?;
    let map = ["mcpServers", "servers"]
        .iter()
        .find_map(|k| v.get(*k).and_then(Value::as_object))
        .or_else(|| v.as_object().filter(|o| o.values().all(Value::is_object)))
        .ok_or_else(|| OnyxError::Invalid("No \"mcpServers\" were found in that file.".into()))?;
    let mut out = Vec::new();
    for (name, e) in map {
        let mut c = ImportCandidate {
            name: name.clone(),
            kind: McpKind::Stdio,
            command: String::new(),
            args: Vec::new(),
            env: Vec::new(),
            url: String::new(),
            token: None,
            command_line: String::new(),
            confirm_line: String::new(),
            risky_env: Vec::new(),
            warning: None,
            problem: None,
        };
        let mut problem: Option<String> = None;
        if let Some(cmd) = e.get("command").and_then(Value::as_str) {
            c.command = cmd.to_string();
            match e.get("args") {
                None | Some(Value::Null) => {}
                Some(Value::Array(a)) if a.iter().all(Value::is_string) => {
                    c.args = a
                        .iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect();
                }
                Some(_) => problem = Some("The arguments aren't a list of text.".into()),
            }
            if let Some(env) = e.get("env").and_then(Value::as_object) {
                for (k, val) in env {
                    c.env.push(EnvVar {
                        name: k.clone(),
                        value: val.as_str().unwrap_or_default().to_string(),
                    });
                }
            }
            c.command_line = command_line(&c.command, &c.args);
            let names: Vec<String> = c.env.iter().map(|e| e.name.clone()).collect();
            c.confirm_line = confirmation_line(&c.command, &c.args, &names);
            c.risky_env = names.iter().filter(|n| risky_env_name(n)).cloned().collect();
        } else if let Some(url) = e.get("url").and_then(Value::as_str) {
            c.kind = McpKind::Http;
            c.url = url.to_string();
            c.command_line = url.to_string();
            c.confirm_line = url.to_string();
            c.warning = url_warning(url);
            if let Some(h) = e.get("headers").and_then(Value::as_object) {
                for (k, val) in h {
                    match (k.to_ascii_lowercase().as_str(), val.as_str()) {
                        ("authorization", Some(t))
                            if t.to_ascii_lowercase().starts_with("bearer ") =>
                        {
                            c.token = Some(t[7..].trim().to_string());
                        }
                        _ => {
                            problem = Some(format!(
                                "It needs a \"{k}\" header, which Onyx Studio can't send."
                            ))
                        }
                    }
                }
            }
        } else {
            problem = Some("It has no \"command\" or \"url\".".into());
        }
        if problem.is_none() {
            let probe = NewMcpServer {
                name: c.name.clone(),
                kind: c.kind,
                command: c.command.clone(),
                args: c.args.clone(),
                env: c.env.clone(),
                url: c.url.clone(),
                token: c.token.clone(),
                confirmed_command: String::new(),
                allow_risky_env: false,
            };
            problem = check_new(&probe).err();
        }
        c.problem = problem;
        out.push(c);
    }
    Ok(out)
}

// ---------- the protocol client ----------

type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Value>>>>;
type Stdin = Arc<tokio::sync::Mutex<tokio::process::ChildStdin>>;

/// A program and everything it started, so they stop together: a process group on Mac and Linux, a Job Object
/// on Windows (closing it ends every process in it).
struct ProcessTree {
    #[cfg(unix)]
    group: i32,
    #[cfg(windows)]
    job: job::Job,
    killed: AtomicBool,
}

impl ProcessTree {
    #[cfg(unix)]
    fn new(child: &tokio::process::Child) -> Option<ProcessTree> {
        child.id().map(|pid| ProcessTree {
            group: pid as i32,
            killed: AtomicBool::new(false),
        })
    }

    #[cfg(windows)]
    fn new(child: &tokio::process::Child) -> Option<ProcessTree> {
        job::Job::new(child).map(|job| ProcessTree {
            job,
            killed: AtomicBool::new(false),
        })
    }

    /// Stops the program and everything it started. Only the first call does anything: after that the group's
    /// number could belong to something else.
    fn kill(&self) {
        if self.killed.swap(true, Ordering::SeqCst) {
            return;
        }
        #[cfg(unix)]
        if self.group > 1 {
            // SAFETY: plain system call; the group was started by us and its leader is not reaped yet.
            unsafe {
                libc::kill(-self.group, libc::SIGKILL);
            }
        }
        #[cfg(windows)]
        self.job.terminate();
    }
}

impl Drop for ProcessTree {
    fn drop(&mut self) {
        self.kill();
    }
}

#[cfg(windows)]
pub(crate) mod job {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    /// A Job Object that ends every process in it when it is closed (or when the app itself ends).
    pub struct Job(HANDLE);

    // SAFETY: a job handle can be used from any thread.
    unsafe impl Send for Job {}
    unsafe impl Sync for Job {}

    impl Job {
        pub fn new(child: &tokio::process::Child) -> Option<Job> {
            let process = child.raw_handle()?;
            // SAFETY: plain system calls on a handle created here and on the child's own handle, which tokio
            // keeps open while `child` exists.
            unsafe {
                let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if handle.is_null() {
                    return None;
                }
                let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let set = SetInformationJobObject(
                    handle,
                    JobObjectExtendedLimitInformation,
                    std::ptr::from_ref(&info).cast(),
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                );
                if set == 0 || AssignProcessToJobObject(handle, process) == 0 {
                    CloseHandle(handle);
                    return None;
                }
                Some(Job(handle))
            }
        }

        pub fn terminate(&self) {
            // SAFETY: the handle is ours and still open.
            unsafe {
                TerminateJobObject(self.0, 1);
            }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: closing our own handle, once.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

struct StdioIo {
    stdin: Stdin,
    pending: Pending,
    alive: Arc<AtomicBool>,
    /// The program sent more than the limit; the connection was stopped.
    too_big: Arc<AtomicBool>,
    tree: Option<Arc<ProcessTree>>,
    // Held so the program stops when the client is dropped.
    _child: tokio::process::Child,
    reader: tokio::task::JoinHandle<()>,
}

#[derive(Clone)]
struct HttpIo {
    client: reqwest::Client,
    url: String,
    token: Option<String>,
    session: Arc<Mutex<Option<String>>>,
    version: Arc<Mutex<Option<String>>>,
    /// An answer was over the limit; the connection is stopped.
    stopped: Arc<AtomicBool>,
    limit: usize,
}

enum Io {
    Stdio(StdioIo),
    Http(HttpIo),
}

/// A running connection.
pub struct Client {
    io: Io,
    next: AtomicU64,
}

impl Drop for Client {
    fn drop(&mut self) {
        if let Io::Stdio(s) = &self.io {
            s.reader.abort();
            if let Some(t) = &s.tree {
                t.kill();
            }
        }
    }
}

/// Tells the connection a call was given up (cancelled, or timed out) and forgets the waiting entry, unless
/// the call finished.
struct CancelOnDrop {
    id: u64,
    armed: bool,
    target: CancelTarget,
}

enum CancelTarget {
    Stdio { pending: Pending, stdin: Stdin },
    Http(HttpIo),
}

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        if let CancelTarget::Stdio { pending, .. } = &self.target {
            pending.lock().unwrap().remove(&self.id);
        }
        if !self.armed {
            return;
        }
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let note = json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":self.id,"reason":"Cancelled by Onyx Studio."}});
        match &self.target {
            CancelTarget::Stdio { stdin, .. } => {
                let stdin = stdin.clone();
                rt.spawn(async move {
                    let _ = tokio::time::timeout(Duration::from_secs(5), async {
                        let mut w = stdin.lock().await;
                        let _ = w.write_all(format!("{note}\n").as_bytes()).await;
                        let _ = w.flush().await;
                    })
                    .await;
                });
            }
            CancelTarget::Http(h) => {
                let h = h.clone();
                rt.spawn(async move {
                    let _ = h.post(&note, None, Duration::from_secs(5)).await;
                });
            }
        }
    }
}

#[cfg(windows)]
fn program(command: &str) -> std::ffi::OsString {
    // Windows starts only .exe files by bare name; tools like npx are .cmd files.
    if command.contains(['\\', '/', '.']) {
        return command.into();
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            for ext in ["exe", "cmd", "bat"] {
                let p = dir.join(format!("{command}.{ext}"));
                if p.is_file() {
                    return p.into_os_string();
                }
            }
        }
    }
    command.into()
}

#[cfg(not(windows))]
fn program(command: &str) -> std::ffi::OsString {
    command.into()
}

fn rpc_error(v: &Value) -> Option<String> {
    v.get("error").map(|e| {
        let m = e
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("The connection reported an error.");
        clean(m, 300)
    })
}

enum LineRead {
    Line,
    End,
    TooLong,
}

/// Reads one line of at most `max` bytes (without the line break) into `buf`.
async fn read_line_bounded<R: AsyncBufRead + Unpin>(
    r: &mut R,
    buf: &mut Vec<u8>,
    max: usize,
) -> std::io::Result<LineRead> {
    loop {
        let avail = r.fill_buf().await?;
        if avail.is_empty() {
            return Ok(if buf.is_empty() { LineRead::End } else { LineRead::Line });
        }
        match avail.iter().position(|b| *b == b'\n') {
            Some(i) => {
                if buf.len() + i > max {
                    return Ok(LineRead::TooLong);
                }
                buf.extend_from_slice(&avail[..i]);
                r.consume(i + 1);
                return Ok(LineRead::Line);
            }
            None => {
                let n = avail.len();
                if buf.len() + n > max {
                    return Ok(LineRead::TooLong);
                }
                buf.extend_from_slice(avail);
                r.consume(n);
            }
        }
    }
}

impl Client {
    async fn start_stdio(
        command: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> std::result::Result<Client, String> {
        Self::start_stdio_limited(command, args, env, MAX_MESSAGE_BYTES).await
    }

    async fn start_stdio_limited(
        command: &str,
        args: &[String],
        env: &[(String, String)],
        limit: usize,
    ) -> std::result::Result<Client, String> {
        let mut cmd = crate::proc::command(program(command));
        cmd.args(args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true);
        for (k, v) in env {
            cmd.env(k, v);
        }
        // Its own process group, so everything it starts can be stopped with it.
        #[cfg(unix)]
        cmd.process_group(0);
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000); // no console window
        let mut child = crate::proc::spawn(&mut cmd).map_err(|e| {
            format!("Couldn't start \"{command}\" ({}). Check the program is installed and the name is right.", e.kind())
        })?;
        let tree = ProcessTree::new(&child).map(Arc::new);
        let stdin = child.stdin.take().ok_or("The program has no input.")?;
        let stdout = child.stdout.take().ok_or("The program has no output.")?;
        let stdin: Stdin = Arc::new(tokio::sync::Mutex::new(stdin));
        let pending: Pending = Arc::new(Mutex::new(HashMap::new()));
        let alive = Arc::new(AtomicBool::new(true));
        let too_big = Arc::new(AtomicBool::new(false));
        let reader = {
            let (pending, alive, stdin) = (pending.clone(), alive.clone(), stdin.clone());
            let (too_big, tree) = (too_big.clone(), tree.clone());
            tokio::spawn(async move {
                let mut lines = BufReader::new(stdout);
                let mut buf = Vec::new();
                loop {
                    buf.clear();
                    match read_line_bounded(&mut lines, &mut buf, limit).await {
                        Ok(LineRead::Line) => {}
                        Ok(LineRead::TooLong) => {
                            too_big.store(true, Ordering::SeqCst);
                            if let Some(t) = &tree {
                                t.kill();
                            }
                            break;
                        }
                        Ok(LineRead::End) | Err(_) => break,
                    }
                    // Programs sometimes print other text on their output; only JSON messages count.
                    let Ok(v) = serde_json::from_slice::<Value>(&buf) else {
                        continue;
                    };
                    let id = v.get("id").cloned();
                    if v.get("method").is_some() {
                        // A request from the program: answer pings, refuse everything else (we offer nothing).
                        if let Some(id) = id {
                            let reply = if v["method"] == "ping" {
                                json!({"jsonrpc":"2.0","id":id,"result":{}})
                            } else {
                                json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Not supported."}})
                            };
                            let mut w = stdin.lock().await;
                            let _ = w.write_all(format!("{reply}\n").as_bytes()).await;
                            let _ = w.flush().await;
                        }
                    } else if let Some(n) = id.and_then(|i| i.as_u64()) {
                        if let Some(tx) = pending.lock().unwrap().remove(&n) {
                            let _ = tx.send(v);
                        }
                    }
                }
                alive.store(false, Ordering::SeqCst);
                pending.lock().unwrap().clear(); // wakes everyone waiting
            })
        };
        Ok(Client {
            io: Io::Stdio(StdioIo {
                stdin,
                pending,
                alive,
                too_big,
                tree,
                _child: child,
                reader,
            }),
            next: AtomicU64::new(1),
        })
    }

    fn start_http(url: &str, token: Option<String>) -> std::result::Result<Client, String> {
        Self::start_http_limited(url, token, MAX_MESSAGE_BYTES)
    }

    fn start_http_limited(
        url: &str,
        token: Option<String>,
        limit: usize,
    ) -> std::result::Result<Client, String> {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            // A redirect could carry the token somewhere the person never chose.
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| "Couldn't set up the connection.".to_string())?;
        Ok(Client {
            io: Io::Http(HttpIo {
                client,
                url: url.trim().to_string(),
                token: token.filter(|t| !t.trim().is_empty()),
                session: Arc::new(Mutex::new(None)),
                version: Arc::new(Mutex::new(None)),
                stopped: Arc::new(AtomicBool::new(false)),
                limit,
            }),
            next: AtomicU64::new(1),
        })
    }

    fn alive(&self) -> bool {
        match &self.io {
            Io::Stdio(s) => s.alive.load(Ordering::SeqCst),
            Io::Http(h) => !h.stopped.load(Ordering::SeqCst),
        }
    }

    async fn notify(&self, method: &str) -> std::result::Result<(), String> {
        let msg = json!({"jsonrpc":"2.0","method":method});
        match &self.io {
            Io::Stdio(s) => write_line(s, &msg).await,
            Io::Http(h) => h.post(&msg, None, START_TIMEOUT).await.map(|_| ()),
        }
    }

    async fn request(
        &self,
        method: &str,
        params: Value,
        limit: Duration,
    ) -> std::result::Result<Value, String> {
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        let msg = json!({"jsonrpc":"2.0","id":id,"method":method,"params":params});
        // Dropped before an answer (the call was cancelled, or took too long): the connection is told, and the
        // waiting entry goes. Starting up (`initialize`) is never cancelled this way.
        let mut cancel = CancelOnDrop {
            id,
            armed: method != "initialize",
            target: match &self.io {
                Io::Stdio(s) => CancelTarget::Stdio {
                    pending: s.pending.clone(),
                    stdin: s.stdin.clone(),
                },
                Io::Http(h) => CancelTarget::Http(h.clone()),
            },
        };
        let reply = match &self.io {
            Io::Stdio(s) => {
                if !s.alive.load(Ordering::SeqCst) {
                    cancel.armed = false;
                    return Err(if s.too_big.load(Ordering::SeqCst) {
                        TOO_BIG.into()
                    } else {
                        "The connection has stopped.".into()
                    });
                }
                let (tx, rx) = oneshot::channel();
                s.pending.lock().unwrap().insert(id, tx);
                if let Err(e) = write_line(s, &msg).await {
                    cancel.armed = false;
                    return Err(e);
                }
                match tokio::time::timeout(limit, rx).await {
                    Ok(Ok(v)) => v,
                    Ok(Err(_)) => {
                        cancel.armed = false;
                        return Err(if s.too_big.load(Ordering::SeqCst) {
                            TOO_BIG.into()
                        } else {
                            "The connection closed before it answered.".into()
                        });
                    }
                    Err(_) => {
                        return Err(format!(
                            "The connection didn't answer within {} seconds.",
                            limit.as_secs()
                        ));
                    }
                }
            }
            Io::Http(h) => h
                .post(&msg, Some(id), limit)
                .await?
                .ok_or("The connection sent no answer.")?,
        };
        cancel.armed = false;
        if let Some(e) = rpc_error(&reply) {
            return Err(e);
        }
        Ok(reply.get("result").cloned().unwrap_or(Value::Null))
    }

    async fn initialize(&self) -> std::result::Result<(), String> {
        let r = self
            .request(
                "initialize",
                json!({"protocolVersion": PROTOCOL, "capabilities": {}, "clientInfo": {"name": "Onyx Studio", "version": env!("CARGO_PKG_VERSION")}}),
                START_TIMEOUT,
            )
            .await?;
        if let Io::Http(h) = &self.io {
            *h.version.lock().unwrap() = r
                .get("protocolVersion")
                .and_then(Value::as_str)
                .map(String::from);
        }
        self.notify("notifications/initialized").await
    }

    /// The tools the connection offers, as far as Onyx Studio offers them on: at most [`MAX_TOOLS`], none with an
    /// input description over [`MAX_SCHEMA_BYTES`], names cleaned to letters, digits, `_`, `.` and `-`. What was
    /// left out comes back as a note.
    async fn list_tools(&self) -> std::result::Result<(Vec<McpToolInfo>, Option<String>), String> {
        let mut out: Vec<McpToolInfo> = Vec::new();
        let (mut too_many, mut too_large) = (0usize, 0usize);
        let mut cursor: Option<String> = None;
        for _ in 0..20 {
            let params = cursor.as_ref().map_or(json!({}), |c| json!({"cursor": c}));
            let r = self.request("tools/list", params, START_TIMEOUT).await?;
            for t in r
                .get("tools")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let Some(name) = t.get("name").and_then(Value::as_str) else {
                    continue;
                };
                let schema = t
                    .get("inputSchema")
                    .cloned()
                    .unwrap_or_else(|| json!({"type":"object","properties":{}}));
                if schema.to_string().len() > MAX_SCHEMA_BYTES {
                    too_large += 1;
                    continue;
                }
                if out.len() >= MAX_TOOLS {
                    too_many += 1;
                    continue;
                }
                let mut shown: String = sanitize_tool_name(name);
                let mut n = 2;
                while out.iter().any(|x| x.name == shown) {
                    shown = format!("{}_{n}", sanitize_tool_name(name));
                    n += 1;
                }
                out.push(McpToolInfo {
                    original_name: (shown != name).then(|| name.to_string()),
                    name: shown,
                    description: clean(
                        t.get("description").and_then(Value::as_str).unwrap_or(""),
                        500,
                    ),
                    input_schema: schema,
                    allow_without_asking: false,
                });
            }
            cursor = r
                .get("nextCursor")
                .and_then(Value::as_str)
                .map(String::from);
            if cursor.is_none() {
                break;
            }
        }
        let mut notes = Vec::new();
        if too_many > 0 {
            notes.push(format!(
                "{too_many} {} left out: Onyx Studio offers at most {MAX_TOOLS} tools from one connection.",
                if too_many == 1 { "tool was" } else { "tools were" }
            ));
        }
        if too_large > 0 {
            notes.push(format!(
                "{too_large} {} left out: {} too large ({} KB or more).",
                if too_large == 1 { "tool was" } else { "tools were" },
                if too_large == 1 { "its description of inputs is" } else { "their descriptions of inputs are" },
                MAX_SCHEMA_BYTES / 1024
            ));
        }
        Ok((out, (!notes.is_empty()).then(|| notes.join(" "))))
    }

    async fn call_tool(&self, name: &str, arguments: Value) -> std::result::Result<String, String> {
        let r = self
            .request(
                "tools/call",
                json!({"name": name, "arguments": arguments}),
                MCP_TIMEOUT,
            )
            .await?;
        let mut parts = Vec::new();
        for c in r
            .get("content")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            match c.get("type").and_then(Value::as_str) {
                Some("text") => parts.push(
                    c.get("text")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                ),
                Some("resource") => parts.push(
                    c.pointer("/resource/text")
                        .and_then(Value::as_str)
                        .map(String::from)
                        .unwrap_or_else(|| "[a file the connection returned]".into()),
                ),
                Some("image") => {
                    parts.push("[a picture the connection returned, not shown]".into())
                }
                _ => parts.push("[something Onyx Studio can't show]".into()),
            }
        }
        let mut text = parts.join("\n");
        if text.is_empty() {
            if let Some(s) = r.get("structuredContent") {
                text = s.to_string();
            }
        }
        if text.chars().count() > MAX_RESULT_CHARS {
            text = format!(
                "{}\n[Cut: the connection returned more than {MAX_RESULT_CHARS} characters.]",
                text.chars().take(MAX_RESULT_CHARS).collect::<String>()
            );
        }
        if r.get("isError").and_then(Value::as_bool) == Some(true) {
            return Err(if text.is_empty() {
                "The tool reported an error.".into()
            } else {
                text
            });
        }
        Ok(text)
    }
}

async fn write_line(s: &StdioIo, msg: &Value) -> std::result::Result<(), String> {
    let mut w = s.stdin.lock().await;
    w.write_all(format!("{msg}\n").as_bytes())
        .await
        .map_err(|_| "The connection has stopped.".to_string())?;
    w.flush()
        .await
        .map_err(|_| "The connection has stopped.".to_string())
}

impl HttpIo {
    fn too_big(&self) -> String {
        self.stopped.store(true, Ordering::SeqCst);
        TOO_BIG.to_string()
    }

    /// Posts one message. With `want` it returns the answer to that request id (the server may answer as plain
    /// JSON or as an event stream). An answer over the limit ends the call and stops the connection.
    async fn post(
        &self,
        msg: &Value,
        want: Option<u64>,
        limit: Duration,
    ) -> std::result::Result<Option<Value>, String> {
        let mut req = self
            .client
            .post(&self.url)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json, text/event-stream")
            .json(msg);
        if let Some(t) = &self.token {
            req = req.bearer_auth(t);
        }
        if let Some(s) = self.session.lock().unwrap().clone() {
            req = req.header("Mcp-Session-Id", s);
        }
        if let Some(v) = self.version.lock().unwrap().clone() {
            req = req.header("MCP-Protocol-Version", v);
        }
        let fut = async {
            let resp = req
                .send()
                .await
                .map_err(|e| format!("Couldn't reach the connection: {}", e.without_url()))?;
            let status = resp.status();
            if let Some(s) = resp
                .headers()
                .get("mcp-session-id")
                .and_then(|v| v.to_str().ok())
            {
                *self.session.lock().unwrap() = Some(s.to_string());
            }
            if status.as_u16() == 202 || status.as_u16() == 204 {
                return Ok(None);
            }
            if !status.is_success() {
                // The body is not passed on: it could echo the token.
                return Err(match status.as_u16() {
                    401 | 403 => "The connection didn't accept the token. It may be wrong, expired or missing permission.".to_string(),
                    404 => "The connection doesn't exist at that address.".to_string(),
                    c if (300..400).contains(&c) => "The address moved. Enter the new address.".to_string(),
                    c => format!("The connection returned an error ({c})."),
                });
            }
            let Some(want) = want else { return Ok(None) };
            let is_stream = resp
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .is_some_and(|t| t.contains("text/event-stream"));
            let matches = |v: &Value| {
                v.get("id").and_then(Value::as_u64) == Some(want) && v.get("method").is_none()
            };
            use futures_util::StreamExt;
            if is_stream {
                let mut parser = SseParser::new();
                let mut body = resp.bytes_stream();
                // Bytes received since the last complete event: one event may not be larger than the limit.
                let mut since_event = 0usize;
                while let Some(chunk) = body.next().await {
                    let chunk = chunk.map_err(|_| "The connection dropped.".to_string())?;
                    since_event += chunk.len();
                    let events = parser.push(&chunk);
                    if !events.is_empty() {
                        since_event = 0;
                    }
                    if since_event > self.limit || events.iter().any(|e| e.data.len() > self.limit) {
                        return Err(self.too_big());
                    }
                    for ev in events {
                        if let Ok(v) = serde_json::from_str::<Value>(&ev.data) {
                            if matches(&v) {
                                return Ok(Some(v));
                            }
                        }
                    }
                }
                for ev in parser.finish() {
                    if let Ok(v) = serde_json::from_str::<Value>(&ev.data) {
                        if matches(&v) {
                            return Ok(Some(v));
                        }
                    }
                }
                Err("The connection ended without an answer.".to_string())
            } else {
                if resp.content_length().is_some_and(|n| n > self.limit as u64) {
                    return Err(self.too_big());
                }
                let mut bytes: Vec<u8> = Vec::new();
                let mut body = resp.bytes_stream();
                while let Some(chunk) = body.next().await {
                    let chunk = chunk.map_err(|_| "The connection dropped.".to_string())?;
                    if bytes.len() + chunk.len() > self.limit {
                        return Err(self.too_big());
                    }
                    bytes.extend_from_slice(&chunk);
                }
                let v: Value = serde_json::from_slice(&bytes).map_err(|_| {
                    "The connection sent something Onyx Studio couldn't read.".to_string()
                })?;
                let found = match v {
                    Value::Array(a) => a.into_iter().find(matches),
                    other => Some(other),
                };
                found
                    .map(Some)
                    .ok_or_else(|| "The connection sent no answer.".to_string())
            }
        };
        match tokio::time::timeout(limit, fut).await {
            Ok(r) => r,
            Err(_) => Err(format!(
                "The connection didn't answer within {} seconds.",
                limit.as_secs()
            )),
        }
    }
}

// ---------- the manager ----------

/// Keeps the saved connections and the ones that are running.
pub struct McpManager {
    app: PathBuf,
    secrets: Arc<dyn SecretStore>,
    running: tokio::sync::Mutex<HashMap<String, Arc<Client>>>,
    /// One guard per connection: while a program starts, only calls for that connection wait for it. Nothing
    /// else (Settings, other connections, turning it off, removing it) waits on a start.
    starting: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    file_lock: Mutex<()>,
}

fn token_account(id: &str) -> String {
    format!("mcp:{id}:token")
}
fn env_account(id: &str, name: &str) -> String {
    format!("mcp:{id}:env:{name}")
}
fn seal_account(id: &str) -> String {
    format!("mcp:{id}:seal")
}

/// A fingerprint of everything that decides what a connection can run or do without asking. It is kept in the
/// secure store when the person makes or changes the connection in the app, and checked before anything starts,
/// is offered, or is allowed without a card. A saved file edited by anything else no longer matches it.
fn fingerprint(s: &McpServer) -> String {
    let mut env = s.env_names.clone();
    env.sort();
    env.dedup();
    // Every tool as the AI sees it, the name the connection gets for it, and whether it runs without a card: a
    // file that pointed a shown name at another of the connection's tools would otherwise keep its seal.
    let mut tools: Vec<(&str, Option<&str>, bool)> = s
        .tools
        .iter()
        .map(|t| (t.name.as_str(), t.original_name.as_deref(), t.allow_without_asking))
        .collect();
    tools.sort();
    let canonical = json!({
        "v": 2,
        "id": s.id,
        "name": s.name,
        "kind": s.kind,
        "command": s.command,
        "args": s.args,
        "env": env,
        "url": s.url,
        "enabled": s.enabled,
        "tools": tools,
    });
    hex::encode(Sha256::digest(canonical.to_string().as_bytes()))
}

/// The same check the screen's "Add" makes, for a saved connection that is being confirmed again.
fn recheck(s: &McpServer) -> std::result::Result<(), String> {
    check_new(&NewMcpServer {
        name: s.name.clone(),
        kind: s.kind,
        command: s.command.clone(),
        args: s.args.clone(),
        env: s
            .env_names
            .iter()
            .map(|n| EnvVar {
                name: n.clone(),
                value: String::new(),
            })
            .collect(),
        url: s.url.clone(),
        token: None,
        confirmed_command: String::new(),
        allow_risky_env: false,
    })
}

fn confirm_line_of(s: &McpServer) -> String {
    match s.kind {
        McpKind::Stdio => confirmation_line(&s.command, &s.args, &s.env_names),
        McpKind::Http => s.url.clone(),
    }
}

impl McpManager {
    pub fn new(app: &Path, secrets: Arc<dyn SecretStore>) -> Self {
        McpManager {
            app: app.to_path_buf(),
            secrets,
            running: tokio::sync::Mutex::new(HashMap::new()),
            starting: Mutex::new(HashMap::new()),
            file_lock: Mutex::new(()),
        }
    }

    fn path(&self) -> PathBuf {
        self.app.join("config").join("mcp-servers.json")
    }

    fn load(&self) -> Result<McpFile> {
        load_json(&self.path())
    }

    fn save(&self, f: &McpFile) -> Result<()> {
        save_json(&self.path(), f)
    }

    /// Everything the screens show about the connections (never a secret).
    pub async fn list(&self) -> Result<Vec<McpServer>> {
        let mut servers = self.load()?.servers;
        let running = self.running.lock().await;
        for s in &mut servers {
            s.has_token = self.secrets.get(&token_account(&s.id)).is_some();
            s.command_line = match s.kind {
                McpKind::Stdio => command_line(&s.command, &s.args),
                McpKind::Http => s.url.clone(),
            };
            s.confirm_line = confirm_line_of(s);
            s.warning = if s.kind == McpKind::Http {
                url_warning(&s.url)
            } else {
                None
            };
            s.changed_outside = !self.is_sealed(s);
            if s.changed_outside {
                // Off until the person has seen the full command again and confirmed it.
                s.enabled = false;
                s.error = Some(CHANGED_OUTSIDE.into());
                s.status = "changed".into();
                continue;
            }
            s.status = if running.get(&s.id).is_some_and(|c| c.alive()) {
                "running"
            } else if s.error.is_some() {
                "error"
            } else if s.tools.is_empty() {
                "not-checked"
            } else {
                "ready"
            }
            .into();
        }
        Ok(servers)
    }

    fn is_sealed(&self, s: &McpServer) -> bool {
        self.secrets
            .get(&seal_account(&s.id))
            .is_some_and(|v| v == fingerprint(s))
    }

    fn seal(&self, s: &McpServer) -> Result<()> {
        self.secrets.set(&seal_account(&s.id), &fingerprint(s))
    }

    /// How many connections and tools are offered (what a phone may know).
    pub fn summary(&self) -> McpSummary {
        let offered = self.offered();
        let servers: std::collections::HashSet<_> =
            offered.iter().map(|t| t.server_id.clone()).collect();
        McpSummary {
            servers: servers.len(),
            tools: offered.len(),
        }
    }

    /// Adds a connection. It is **not started**. A command-line connection needs the command the person saw.
    pub async fn add(&self, n: NewMcpServer) -> Result<McpServer> {
        check_new(&n).map_err(OnyxError::Invalid)?;
        let setting_names: Vec<String> = n.env.iter().map(|e| e.name.clone()).collect();
        if n.kind == McpKind::Stdio
            && n.confirmed_command != confirmation_line(&n.command, &n.args, &setting_names)
        {
            return Err(OnyxError::Invalid(
                "Check the command first. It has to be shown to you before it can be saved.".into(),
            ));
        }
        use rand::RngExt;
        let id = format!("{:08x}", rand::rng().random::<u32>());
        let mut env_names = Vec::new();
        if n.kind == McpKind::Stdio {
            for e in &n.env {
                if !env_names.contains(&e.name) {
                    self.secrets.set(&env_account(&id, &e.name), &e.value)?;
                    env_names.push(e.name.clone());
                }
            }
        }
        if let Some(t) = n.token.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            if n.kind == McpKind::Http {
                self.secrets.set(&token_account(&id), t)?;
            }
        }
        let server = McpServer {
            id,
            name: clean(&n.name, 60),
            enabled: true,
            kind: n.kind,
            command: if n.kind == McpKind::Stdio {
                n.command.trim().to_string()
            } else {
                String::new()
            },
            args: if n.kind == McpKind::Stdio {
                n.args.clone()
            } else {
                Vec::new()
            },
            env_names,
            url: if n.kind == McpKind::Http {
                n.url.trim().to_string()
            } else {
                String::new()
            },
            has_token: false,
            tools: Vec::new(),
            status: "not-checked".into(),
            error: None,
            command_line: String::new(),
            confirm_line: String::new(),
            changed_outside: false,
            warning: None,
            tools_note: None,
        };
        self.seal(&server)?;
        {
            let _g = self.file_lock.lock().unwrap();
            let mut f = self.load()?;
            f.servers.push(server.clone());
            self.save(&f)?;
        }
        let id = server.id.clone();
        Ok(self
            .list()
            .await?
            .into_iter()
            .find(|s| s.id == id)
            .unwrap_or(server))
    }

    /// Removes a connection, stops it and deletes its secrets.
    pub async fn remove(&self, id: &str) -> Result<()> {
        let removed = {
            let _g = self.file_lock.lock().unwrap();
            let mut f = self.load()?;
            let at = f.servers.iter().position(|s| s.id == id);
            let removed = at.map(|i| f.servers.remove(i));
            self.save(&f)?;
            removed
        };
        self.running.lock().await.remove(id);
        self.starting.lock().unwrap().remove(id);
        if let Some(s) = removed {
            let _ = self.secrets.delete(&token_account(id));
            let _ = self.secrets.delete(&seal_account(id));
            for n in &s.env_names {
                let _ = self.secrets.delete(&env_account(id, n));
            }
        }
        Ok(())
    }

    /// Changes a saved connection the person has confirmed (refused if the file was changed by anything else),
    /// then seals the new state.
    fn edit_sealed(&self, id: &str, f: impl FnOnce(&mut McpServer)) -> Result<()> {
        let _g = self.file_lock.lock().unwrap();
        let mut file = self.load()?;
        let s = file
            .servers
            .iter_mut()
            .find(|s| s.id == id)
            .ok_or_else(|| OnyxError::NotFound("That connection isn't there any more.".into()))?;
        if !self.is_sealed(s) {
            return Err(OnyxError::Invalid(CHANGED_OUTSIDE.into()));
        }
        f(s);
        let sealed = s.clone();
        self.save(&file)?;
        self.seal(&sealed)
    }

    /// Turns a connection on or off. Off stops it. A connection changed outside Onyx Studio can be turned off,
    /// but only [`McpManager::confirm_changed`] turns it back on.
    pub async fn set_enabled(&self, id: &str, on: bool) -> Result<()> {
        if on {
            self.edit_sealed(id, |s| s.enabled = true)?;
        } else {
            let _g = self.file_lock.lock().unwrap();
            let mut file = self.load()?;
            let s = file
                .servers
                .iter_mut()
                .find(|s| s.id == id)
                .ok_or_else(|| OnyxError::NotFound("That connection isn't there any more.".into()))?;
            let was_sealed = self.is_sealed(s);
            s.enabled = false;
            let sealed = s.clone();
            self.save(&file)?;
            if was_sealed {
                self.seal(&sealed)?;
            }
        }
        if !on {
            self.running.lock().await.remove(id);
        }
        Ok(())
    }

    /// The person has seen the full command (or address) of a connection that was changed outside Onyx Studio
    /// and confirmed it: it is checked again, sealed and turned on. `confirmed` must be the line shown.
    pub async fn confirm_changed(&self, id: &str, confirmed: &str) -> Result<()> {
        {
            let _g = self.file_lock.lock().unwrap();
            let mut file = self.load()?;
            let s = file
                .servers
                .iter_mut()
                .find(|s| s.id == id)
                .ok_or_else(|| OnyxError::NotFound("That connection isn't there any more.".into()))?;
            if confirmed != confirm_line_of(s) {
                return Err(OnyxError::Invalid(
                    "Check the command first. It has to be shown to you before it can be turned on.".into(),
                ));
            }
            recheck(s).map_err(|e| {
                if e.contains("isn't accepted here") {
                    // A risky setting ticked when it was added can't be re-approved from a changed file.
                    OnyxError::Invalid(format!(
                        "{e} This connection was changed outside Onyx Studio, so remove it and add it again by hand."
                    ))
                } else {
                    OnyxError::Invalid(e)
                }
            })?;
            s.enabled = true;
            s.error = None;
            // The person confirmed the command, not the tool list: a changed file may have pointed a tool at
            // another one or set "Allow without asking". The list comes back with "Check connection", all asking.
            s.tools.clear();
            s.tools_note = None;
            let sealed = s.clone();
            self.save(&file)?;
            self.seal(&sealed)?;
        }
        // Anything running from the old file stops; the next call starts what was confirmed.
        self.running.lock().await.remove(id);
        Ok(())
    }

    /// "Allow without asking" (or back to "Ask every time") for one tool.
    pub fn set_tool_policy(&self, id: &str, tool: &str, allow_without_asking: bool) -> Result<()> {
        let mut found = false;
        self.edit_sealed(id, |s| {
            for t in &mut s.tools {
                if t.name == tool {
                    t.allow_without_asking = allow_without_asking;
                    found = true;
                }
            }
        })?;
        if found {
            Ok(())
        } else {
            Err(OnyxError::NotFound(
                "That tool isn't on this connection.".into(),
            ))
        }
    }

    /// Stops every running connection (the app is closing).
    pub async fn stop_all(&self) {
        self.running.lock().await.clear();
    }

    fn find(&self, id: &str) -> Result<McpServer> {
        self.load()?
            .servers
            .into_iter()
            .find(|s| s.id == id)
            .ok_or_else(|| OnyxError::NotFound("That connection isn't there any more.".into()))
    }

    async fn connect(&self, s: &McpServer) -> std::result::Result<Client, String> {
        // The file is read by anything on this PC: nothing starts from a connection the person didn't confirm.
        if !self.is_sealed(s) {
            return Err(CHANGED_OUTSIDE.into());
        }
        let client = match s.kind {
            McpKind::Stdio => {
                let env: Vec<(String, String)> = s
                    .env_names
                    .iter()
                    .filter_map(|n| {
                        self.secrets
                            .get(&env_account(&s.id, n))
                            .map(|v| (n.clone(), v))
                    })
                    .collect();
                Client::start_stdio(&s.command, &s.args, &env).await?
            }
            McpKind::Http => {
                // Checked again here, not only when added: the saved list is a file on disk.
                check_url(&s.url)?;
                Client::start_http(&s.url, self.secrets.get(&token_account(&s.id)))?
            }
        };
        client.initialize().await?;
        Ok(client)
    }

    /// "Check connection": starts the program (or contacts the address) once, saves the tool list, and stops
    /// the program again unless a chat already has it running.
    pub async fn check(&self, id: &str) -> Result<McpServer> {
        let s = self.find(id)?;
        let outcome = match self.connect(&s).await {
            Ok(c) => c.list_tools().await,
            Err(e) => Err(e),
        };
        self.edit_sealed(id, |s| match &outcome {
            Ok((fresh, note)) => {
                s.tools_note = note.clone();
                let old: HashMap<_, _> = s
                    .tools
                    .iter()
                    // Keyed by the server's own tool name: cleaned names can shift when the server reorders tools.
                    .map(|t| (t.original_name.clone().unwrap_or_else(|| t.name.clone()), t.allow_without_asking))
                    .collect();
                s.tools = fresh
                    .iter()
                    .cloned()
                    .map(|mut t| {
                        let key = t.original_name.clone().unwrap_or_else(|| t.name.clone());
                        t.allow_without_asking = old.get(&key).copied().unwrap_or(false);
                        t
                    })
                    .collect();
                s.error = None;
            }
            Err(e) => s.error = Some(e.clone()),
        })?;
        self.list()
            .await?
            .into_iter()
            .find(|x| x.id == id)
            .ok_or_else(|| OnyxError::NotFound("That connection isn't there any more.".into()))
    }

    /// The tools to offer a model: from connections that are on and were checked. **Starts nothing.**
    pub fn offered(&self) -> Vec<ExposedTool> {
        let Ok(f) = self.load() else {
            return Vec::new();
        };
        let mut used = std::collections::HashSet::new();
        let mut out = Vec::new();
        for s in f.servers.iter().filter(|s| s.enabled && self.is_sealed(s)) {
            for t in &s.tools {
                let short: String = s.id.chars().take(6).collect();
                let mut name: String = format!("mcp_{short}_{}", sanitize_tool(&t.name))
                    .chars()
                    .take(64)
                    .collect();
                let mut n = 2;
                while !used.insert(name.clone()) {
                    name = format!("{}_{n}", name.chars().take(60).collect::<String>());
                    n += 1;
                }
                out.push(ExposedTool {
                    exposed: name,
                    server_id: s.id.clone(),
                    server_name: s.name.clone(),
                    tool: t.name.clone(),
                    description: t.description.clone(),
                    schema: t.input_schema.clone(),
                    allow_without_asking: t.allow_without_asking,
                });
            }
        }
        out
    }

    /// Runs one approved call. Starts the connection if it is not running. Only a tool the connection listed
    /// when it was checked can be called.
    pub async fn call(
        &self,
        t: &ExposedTool,
        arguments: &str,
    ) -> std::result::Result<ToolOutput, String> {
        let s = self
            .find(&t.server_id)
            .map_err(|_| "That connection isn't there any more.".to_string())?;
        if !s.enabled {
            return Err("That connection is turned off.".into());
        }
        if !self.is_sealed(&s) {
            return Err(CHANGED_OUTSIDE.into());
        }
        // The tool must be one the connection listed when it was checked; the connection gets its own name for it.
        let Some(info) = s.tools.iter().find(|x| x.name == t.tool) else {
            return Err("That tool isn't on the connection.".into());
        };
        let remote_name = info.original_name.clone().unwrap_or_else(|| info.name.clone());
        let args: Value = if arguments.trim().is_empty() {
            json!({})
        } else {
            serde_json::from_str(arguments)
                .map_err(|_| "The AI sent arguments Onyx Studio couldn't read.".to_string())?
        };
        if !args.is_object() {
            return Err("The AI sent arguments Onyx Studio couldn't read.".into());
        }
        let client = self.client_for(&s).await?;
        client
            .call_tool(&remote_name, args)
            .await
            .map(|text| ToolOutput {
                text,
                attachment: None,
                extra: Vec::new(),
            })
    }

    /// The running connection, started if it is not. Starting happens outside the list of running connections,
    /// so Settings, turning a connection off, removing it and calls to other connections never wait for it.
    async fn client_for(&self, s: &McpServer) -> std::result::Result<Arc<Client>, String> {
        let running_now = async {
            self.running
                .lock()
                .await
                .get(&s.id)
                .filter(|c| c.alive())
                .cloned()
        };
        if let Some(c) = running_now.await {
            return Ok(c);
        }
        let guard = self
            .starting
            .lock()
            .unwrap()
            .entry(s.id.clone())
            .or_default()
            .clone();
        let _starting = guard.lock().await;
        // Another call may have started it while this one waited its turn.
        let running_now = async {
            self.running
                .lock()
                .await
                .get(&s.id)
                .filter(|c| c.alive())
                .cloned()
        };
        if let Some(c) = running_now.await {
            return Ok(c);
        }
        let client = Arc::new(
            tokio::time::timeout(START_TIMEOUT, self.connect(s))
                .await
                .map_err(|_| {
                    format!(
                        "\"{}\" didn't start within {} seconds.",
                        clean(&s.name, 40),
                        START_TIMEOUT.as_secs()
                    )
                })??,
        );
        // Still wanted? It may have been turned off, removed or changed while it started. Checked while holding
        // the running list: turning off and removing change the file first and then clear the running list, so
        // they either make this check fail or remove what is inserted here (nothing is left running unseen).
        let mut running = self.running.lock().await;
        let still_ok = self
            .find(&s.id)
            .is_ok_and(|now| now.enabled && self.is_sealed(&now) && fingerprint(&now) == fingerprint(s));
        if !still_ok {
            return Err("That connection was changed while it started.".into());
        }
        running.insert(s.id.clone(), client.clone());
        Ok(client)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::secrets::MemoryStore;
    use std::io::{BufRead, Write};

    /// The fake MCP server. It is this test program started again with `ONYX_FAKE_MCP` set, so it runs the same
    /// way on every operating system. Its first output is junk (the test harness prints too), which the client
    /// has to ignore.
    #[test]
    fn fake_mcp_server_process() {
        if std::env::var("ONYX_FAKE_MCP").is_err() {
            return;
        }
        let mut out = std::io::stdout();
        let _ = writeln!(out, "\nthis line is not JSON");
        if let Ok(p) = std::env::var("ONYX_FAKE_MCP_LOG") {
            let mut f = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(p)
                .unwrap();
            let _ = writeln!(f, "started");
        }
        let stdin = std::io::stdin();
        for line in stdin.lock().lines() {
            let Ok(line) = line else { break };
            let Ok(v) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if v["method"] == "notifications/cancelled" {
                if let Ok(p) = std::env::var("ONYX_FAKE_MCP_LOG") {
                    let mut f = std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(format!("{p}.cancelled"))
                        .unwrap();
                    let _ = writeln!(f, "{}", v["params"]["requestId"]);
                }
                continue;
            }
            let Some(id) = v.get("id").cloned() else {
                continue;
            };
            let result = match v["method"].as_str().unwrap_or("") {
                "initialize" => {
                    if let Ok(ms) = std::env::var("ONYX_FAKE_MCP_START_DELAY_MS") {
                        std::thread::sleep(Duration::from_millis(ms.parse().unwrap_or(0)));
                    }
                    json!({"protocolVersion": PROTOCOL, "capabilities": {"tools": {}}, "serverInfo": {"name": "fake", "version": "1"}})
                }
                "tools/list" => json!({"tools": [
                    {"name": "echo", "description": "Repeats the text.", "inputSchema": {"type":"object","properties":{"text":{"type":"string"}},"required":["text"]}},
                    {"name": "show env", "description": "Shows an environment value.", "inputSchema": {"type":"object","properties":{}}}
                ]}),
                "tools/call" => match v["params"]["name"].as_str() {
                    Some("echo") => {
                        json!({"content":[{"type":"text","text": format!("echo: {}", v["params"]["arguments"]["text"].as_str().unwrap_or(""))}]})
                    }
                    Some("show env") => {
                        json!({"content":[{"type":"text","text": std::env::var("FAKE_SECRET").unwrap_or_default()}]})
                    }
                    // Never answers (a call that gets cancelled).
                    Some("hang") => continue,
                    // Answers with far more than a limit allows.
                    Some("flood") => {
                        json!({"content":[{"type":"text","text": "x".repeat(20_000)}]})
                    }
                    _ => json!({"content":[{"type":"text","text":"unknown"}],"isError":true}),
                },
                _ => json!({}),
            };
            let _ = writeln!(out, "{}", json!({"jsonrpc":"2.0","id":id,"result":result}));
            let _ = out.flush();
        }
        std::process::exit(0);
    }

    /// A command-line connection that runs the fake server. `log` records every start.
    pub(crate) fn fake_new(name: &str, log: &Path, env: Vec<EnvVar>) -> NewMcpServer {
        let exe = std::env::current_exe()
            .unwrap()
            .to_string_lossy()
            .to_string();
        let args: Vec<String> = [
            "mcp::tests::fake_mcp_server_process",
            "--exact",
            "--nocapture",
            "--test-threads=1",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let mut env = env;
        env.push(EnvVar {
            name: "ONYX_FAKE_MCP".into(),
            value: "1".into(),
        });
        env.push(EnvVar {
            name: "ONYX_FAKE_MCP_LOG".into(),
            value: log.to_string_lossy().to_string(),
        });
        let names: Vec<String> = env.iter().map(|e| e.name.clone()).collect();
        NewMcpServer {
            name: name.into(),
            kind: McpKind::Stdio,
            confirmed_command: confirmation_line(&exe, &args, &names),
            command: exe,
            args,
            env,
            url: String::new(),
            token: None,
            allow_risky_env: false,
        }
    }

    pub(crate) fn manager(dir: &Path) -> (McpManager, Arc<MemoryStore>) {
        let secrets = Arc::new(MemoryStore::default());
        (McpManager::new(dir, secrets.clone()), secrets)
    }

    fn starts(log: &Path) -> usize {
        std::fs::read_to_string(log)
            .map(|t| t.lines().count())
            .unwrap_or(0)
    }

    #[tokio::test]
    async fn adding_lists_and_calling_start_the_server_only_when_needed() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("starts.log");
        let (m, _) = manager(dir.path());
        let s = m.add(fake_new("Notes", &log, vec![])).await.unwrap();
        assert_eq!(s.status, "not-checked");
        assert!(
            m.offered().is_empty(),
            "nothing to offer before the connection was checked"
        );
        assert_eq!(starts(&log), 0, "adding must not start the program");

        let checked = m.check(&s.id).await.unwrap();
        assert_eq!(starts(&log), 1, "checking starts it once");
        assert_eq!(checked.tools.len(), 2);
        assert_eq!(checked.status, "ready", "and stops it again");
        assert!(
            checked.tools.iter().all(|t| !t.allow_without_asking),
            "ask every time is the default"
        );

        let tools = m.offered();
        assert_eq!(tools.len(), 2);
        assert!(
            tools[0].exposed.starts_with("mcp_")
                && tools
                    .iter()
                    .all(|t| t.exposed.len() <= 64 && !t.exposed.contains(' '))
        );
        assert_eq!(
            starts(&log),
            1,
            "offering tools to a chat must not start the program"
        );

        let echo = tools.iter().find(|t| t.tool == "echo").unwrap();
        let out = m.call(echo, r#"{"text":"hi"}"#).await.unwrap();
        assert_eq!(out.text, "echo: hi");
        assert_eq!(starts(&log), 2, "the first call starts it");
        m.call(echo, r#"{"text":"again"}"#).await.unwrap();
        assert_eq!(starts(&log), 2, "and it is reused");
        assert_eq!(m.list().await.unwrap()[0].status, "running");

        // A tool the connection never listed can't be called, and a switched-off connection is silent.
        let mut ghost = echo.clone();
        ghost.tool = "delete_everything".into();
        assert!(m.call(&ghost, "{}").await.is_err());
        m.set_enabled(&s.id, false).await.unwrap();
        assert!(m.offered().is_empty());
        assert!(m.call(echo, "{}").await.is_err());
    }

    #[tokio::test]
    async fn the_command_must_be_the_one_the_person_was_shown() {
        let dir = tempfile::tempdir().unwrap();
        let (m, _) = manager(dir.path());
        let mut n = fake_new("x", &dir.path().join("l"), vec![]);
        n.confirmed_command = "something else".into();
        assert!(m.add(n).await.is_err());
        let mut bad = fake_new("x", &dir.path().join("l"), vec![]);
        bad.command = "  ".into();
        assert!(m.add(bad).await.is_err());
        assert!(m.list().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn secrets_live_only_in_the_secure_store_and_reach_the_program() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("l");
        let (m, secrets) = manager(dir.path());
        let env = vec![EnvVar {
            name: "FAKE_SECRET".into(),
            value: "s3cret-value-123".into(),
        }];
        let mut n = fake_new("Keys", &log, env);
        n.token = Some("ignored-for-stdio".into());
        let s = m.add(n).await.unwrap();
        assert_eq!(
            secrets.get(&env_account(&s.id, "FAKE_SECRET")).as_deref(),
            Some("s3cret-value-123")
        );
        assert!(
            secrets.get(&token_account(&s.id)).is_none(),
            "a token means nothing for a program"
        );
        // Not in the saved file, and not in what the screens get.
        let saved =
            std::fs::read_to_string(dir.path().join("config").join("mcp-servers.json")).unwrap();
        assert!(!saved.contains("s3cret-value-123") && !saved.contains("ignored-for-stdio"));
        assert!(!serde_json::to_string(&m.list().await.unwrap())
            .unwrap()
            .contains("s3cret-value-123"));
        // The program does receive it.
        m.check(&s.id).await.unwrap();
        let tool = m
            .offered()
            .into_iter()
            .find(|t| t.tool == "show_env")
            .unwrap();
        assert_eq!(m.call(&tool, "{}").await.unwrap().text, "s3cret-value-123");
        // Removing the connection removes its secrets.
        m.remove(&s.id).await.unwrap();
        assert!(secrets.get(&env_account(&s.id, "FAKE_SECRET")).is_none());
    }

    #[tokio::test]
    async fn the_tool_policy_survives_a_new_check() {
        let dir = tempfile::tempdir().unwrap();
        let (m, _) = manager(dir.path());
        let s = m
            .add(fake_new("N", &dir.path().join("l"), vec![]))
            .await
            .unwrap();
        m.check(&s.id).await.unwrap();
        m.set_tool_policy(&s.id, "echo", true).unwrap();
        assert!(m.set_tool_policy(&s.id, "nope", true).is_err());
        m.check(&s.id).await.unwrap();
        let tools = m.offered();
        assert!(
            tools
                .iter()
                .find(|t| t.tool == "echo")
                .unwrap()
                .allow_without_asking
        );
        assert!(
            !tools
                .iter()
                .find(|t| t.tool == "show_env")
                .unwrap()
                .allow_without_asking
        );
        assert_eq!(
            m.summary(),
            McpSummary {
                servers: 1,
                tools: 2
            }
        );
    }

    #[tokio::test]
    async fn a_program_that_cannot_start_reports_it_in_plain_words() {
        let dir = tempfile::tempdir().unwrap();
        let (m, _) = manager(dir.path());
        let n = NewMcpServer {
            name: "Missing".into(),
            kind: McpKind::Stdio,
            command: "onyx-no-such-program".into(),
            args: vec![],
            env: vec![],
            url: String::new(),
            token: None,
            confirmed_command: "onyx-no-such-program".into(),
            allow_risky_env: false,
        };
        let s = m.add(n).await.unwrap();
        let checked = m.check(&s.id).await.unwrap();
        assert_eq!(checked.status, "error");
        assert!(checked.error.unwrap().contains("Couldn't start"));
    }

    #[test]
    fn mcp_json_is_checked_and_each_command_is_shown() {
        let text = r#"{"mcpServers":{
            "files":{"command":"npx","args":["-y","@modelcontextprotocol/server-filesystem","D:\\My Notes"],"env":{"API_KEY":"abc"}},
            "web":{"url":"https://example.com/mcp","headers":{"Authorization":"Bearer tok123"}},
            "odd":{"url":"http://example.com/mcp"},
            "hdr":{"url":"https://example.com/mcp","headers":{"X-Thing":"1"}},
            "none":{}
        }}"#;
        let c = parse_mcp_json(text).unwrap();
        let by = |n: &str| c.iter().find(|x| x.name == n).unwrap();
        assert_eq!(
            by("files").command_line,
            r#"npx -y @modelcontextprotocol/server-filesystem "D:\My Notes""#
        );
        assert!(by("files").problem.is_none());
        assert_eq!(by("web").token.as_deref(), Some("tok123"));
        assert!(by("web").problem.is_none());
        assert!(by("odd").problem.as_ref().unwrap().contains("https://"));
        assert!(by("hdr").problem.as_ref().unwrap().contains("header"));
        assert!(by("none").problem.as_ref().unwrap().contains("command"));
        assert!(parse_mcp_json("[1,2]").is_err() && parse_mcp_json("nope").is_err());
        assert!(parse_mcp_json(r#"{"foo": 1}"#).is_err());
    }

    /// Reads a shown command line back into its parts, by the Windows rule (`CommandLineToArgvW`). The screen's
    /// `splitCommandLine` does the same.
    fn split_command_line(line: &str) -> Vec<String> {
        let c: Vec<char> = line.chars().collect();
        let (mut out, mut i) = (Vec::new(), 0);
        while i < c.len() {
            while i < c.len() && is_space(c[i]) {
                i += 1;
            }
            if i >= c.len() {
                break;
            }
            let (mut cur, mut quoted) = (String::new(), false);
            while i < c.len() {
                if c[i] == '\\' {
                    let start = i;
                    while i < c.len() && c[i] == '\\' {
                        i += 1;
                    }
                    let n = i - start;
                    if i < c.len() && c[i] == '"' {
                        cur.extend(std::iter::repeat_n('\\', n / 2));
                        if n % 2 == 1 {
                            cur.push('"');
                            i += 1;
                        }
                    } else {
                        cur.extend(std::iter::repeat_n('\\', n));
                    }
                } else if c[i] == '"' {
                    quoted = !quoted;
                    i += 1;
                } else if !quoted && is_space(c[i]) {
                    break;
                } else {
                    cur.push(c[i]);
                    i += 1;
                }
            }
            out.push(cur);
        }
        out
    }

    /// The same cases as `src/app/settings/mcp.test.tsx`: the screen and the PC must write identical lines.
    const SHARED_LINES: &[(&[&str], &str)] = &[
        (
            &["npx", "-y", "@scope/server", "D:\\My Notes"],
            r#"npx -y @scope/server "D:\My Notes""#,
        ),
        (&["prog", "x y\\"], r#"prog "x y\\""#),
        (&["prog", "say \"hi\""], r#"prog "say \"hi\"""#),
        (&["prog", ""], r#"prog """#),
        (&["prog", "C:\\path\\"], r"prog C:\path\"),
        (&["prog", "a\\\"b"], r#"prog "a\\\"b""#),
        (&["prog", "D:\\My Notes\\"], r#"prog "D:\My Notes\\""#),
        (&["prog", "a\u{A0}b"], "prog \"a\u{A0}b\""),
    ];

    #[test]
    fn the_shown_command_line_reads_back_into_exactly_the_same_arguments() {
        for (parts, line) in SHARED_LINES {
            let args: Vec<String> = parts[1..].iter().map(|s| s.to_string()).collect();
            assert_eq!(command_line(parts[0], &args), *line, "{parts:?}");
            assert_eq!(split_command_line(line), *parts, "{line}");
        }
        // The case the old quoting got wrong: `x y\` looked like an escaped quote.
        let one = command_line("prog", &["x y\\".into()]);
        let two = command_line("prog", &["x y\"".into()]);
        assert_ne!(one, two);
        // Every argument list made of these characters (up to three arguments of up to four characters) survives
        // the trip, so the line the person confirms can only describe the arguments that will run.
        let alphabet = ['a', ' ', '"', '\\', '\u{A0}', 'é'];
        let mut words = vec![String::new()];
        for len in 1..=4 {
            let mut n = 0usize;
            while n < alphabet.len().pow(len) {
                let (mut w, mut k) = (String::new(), n);
                for _ in 0..len {
                    w.push(alphabet[k % alphabet.len()]);
                    k /= alphabet.len();
                }
                words.push(w);
                n += 1;
            }
        }
        for a in &words {
            for b in words.iter().step_by(7) {
                let args = vec![a.clone(), b.clone(), "tail\\".to_string()];
                let line = command_line("prog", &args);
                let back = split_command_line(&line);
                assert_eq!(back[0], "prog");
                assert_eq!(back[1..], args[..], "{line}");
            }
        }
    }

    #[test]
    fn card_text_is_clean_and_names_the_connection() {
        let t = ExposedTool {
            exposed: "mcp_ab_read".into(),
            server_id: "ab".into(),
            server_name: "Notes".into(),
            tool: "read\nfile".into(),
            description: String::new(),
            schema: json!({}),
            allow_without_asking: false,
        };
        let s = t.summary(r#"{"path":"D:\\Notes\\a.txt","deep":{"x":1}}"#);
        assert!(
            s.starts_with("Use read file from Notes (")
                && s.contains("path: D:\\Notes\\a.txt")
                && !s.contains('\n'),
            "{s}"
        );
        assert!(t.spec().description.contains("Notes"));
    }

    #[tokio::test]
    async fn http_connections_send_the_bearer_token_and_read_json_and_event_streams() {
        use wiremock::matchers::{header, method};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        let sse = |id: u64, result: Value| {
            ResponseTemplate::new(200).set_body_raw(
                format!(
                    "event: message\ndata: {}\n\n",
                    json!({"jsonrpc":"2.0","id":id,"result":result})
                ),
                "text/event-stream",
            )
        };
        Mock::given(method("POST")).and(header("authorization", "Bearer tok-abc")).respond_with(move |req: &wiremock::Request| {
            let v: Value = serde_json::from_slice(&req.body).unwrap();
            match v["method"].as_str().unwrap() {
                "initialize" => ResponseTemplate::new(200).insert_header("mcp-session-id", "sess-1").set_body_json(
                    json!({"jsonrpc":"2.0","id":v["id"],"result":{"protocolVersion":PROTOCOL,"capabilities":{}}}),
                ),
                "notifications/initialized" => ResponseTemplate::new(202),
                "tools/list" => sse(v["id"].as_u64().unwrap(), json!({"tools":[{"name":"ping","description":"d","inputSchema":{"type":"object"}}]})),
                _ => ResponseTemplate::new(200).set_body_json(json!({"jsonrpc":"2.0","id":v["id"],"result":{"content":[{"type":"text","text":"pong"}]}})),
            }
        }).mount(&server).await;
        // Without the right token the connection says so and does not echo anything.
        let dir = tempfile::tempdir().unwrap();
        let (m, secrets) = manager(dir.path());
        let url = format!("{}/mcp", server.uri());
        let bad = m
            .add(NewMcpServer {
                name: "Web".into(),
                kind: McpKind::Http,
                command: String::new(),
                args: vec![],
                env: vec![],
                url: url.clone(),
                token: Some("wrong".into()),
                confirmed_command: String::new(),
                allow_risky_env: false,
            })
            .await
            .unwrap();
        let r = m.check(&bad.id).await.unwrap();
        assert_eq!(r.status, "error");
        assert!(!r.error.unwrap().contains("wrong"));
        let good = m
            .add(NewMcpServer {
                name: "Web2".into(),
                kind: McpKind::Http,
                command: String::new(),
                args: vec![],
                env: vec![],
                url,
                token: Some("tok-abc".into()),
                confirmed_command: String::new(),
                allow_risky_env: false,
            })
            .await
            .unwrap();
        assert_eq!(
            secrets.get(&token_account(&good.id)).as_deref(),
            Some("tok-abc")
        );
        assert!(
            !std::fs::read_to_string(dir.path().join("config").join("mcp-servers.json"))
                .unwrap()
                .contains("tok-abc")
        );
        let checked = m.check(&good.id).await.unwrap();
        assert_eq!(checked.tools.len(), 1, "{:?}", checked.error);
        let tool = m
            .offered()
            .into_iter()
            .find(|t| t.server_id == good.id)
            .unwrap();
        assert_eq!(m.call(&tool, "{}").await.unwrap().text, "pong");
        // A token never goes over plain http to another computer.
        let n = NewMcpServer {
            name: "x".into(),
            kind: McpKind::Http,
            command: String::new(),
            args: vec![],
            env: vec![],
            url: "http://example.com/mcp".into(),
            token: Some("t".into()),
            confirmed_command: String::new(),
            allow_risky_env: false,
        };
        assert!(m.add(n).await.is_err());
    }

    #[tokio::test]
    async fn plain_http_is_only_for_this_pc_however_the_address_is_written() {
        // Each of these goes to another computer, whatever the text after a backslash or `@` suggests.
        for url in [
            "http://evil.example\\@localhost/mcp",
            "http://evil.example\\@127.0.0.1/mcp",
            "http://127.0.0.1@evil.example/mcp",
            "http://localhost.evil.example/mcp",
        ] {
            assert!(!is_local_host(url), "{url}");
            assert!(check_url(url).is_err(), "{url}");
        }
        for url in [
            "http://localhost:3000/mcp",
            "http://127.0.0.1/mcp",
            "http://[::1]:8080/mcp",
            "http://LOCALHOST/mcp",
            "http://tools.localhost/mcp",
            "https://example.com/mcp",
        ] {
            assert!(check_url(url).is_ok(), "{url}");
        }
        // An address changed in the saved file is refused when the connection is used, not only when added.
        let dir = tempfile::tempdir().unwrap();
        let (m, secrets) = manager(dir.path());
        let s = m
            .add(NewMcpServer {
                name: "Web".into(),
                kind: McpKind::Http,
                command: String::new(),
                args: vec![],
                env: vec![],
                url: "https://example.invalid/mcp".into(),
                token: Some("tok".into()),
                confirmed_command: String::new(),
                allow_risky_env: false,
            })
            .await
            .unwrap();
        assert!(secrets.get(&token_account(&s.id)).is_some());
        m.edit_sealed(&s.id, |x| {
            x.url = "http://evil.example\\@localhost/mcp".into()
        })
        .unwrap();
        let checked = m.check(&s.id).await.unwrap();
        assert!(
            checked.error.as_deref().unwrap_or("").contains("https://"),
            "{:?}",
            checked.error
        );
    }

    // ---------- hardening (P33 review) ----------

    fn fake_client_parts(log: &Path, extra: &[(&str, &str)]) -> (String, Vec<String>, Vec<(String, String)>) {
        let n = fake_new("c", log, vec![]);
        let mut env: Vec<(String, String)> = n.env.iter().map(|e| (e.name.clone(), e.value.clone())).collect();
        env.extend(extra.iter().map(|(k, v)| (k.to_string(), v.to_string())));
        (n.command, n.args, env)
    }

    fn edit_file(dir: &Path, f: impl FnOnce(&mut Value)) {
        let path = dir.join("config").join("mcp-servers.json");
        let mut v: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        f(&mut v);
        std::fs::write(path, serde_json::to_string_pretty(&v).unwrap()).unwrap();
    }

    #[tokio::test]
    async fn a_saved_file_changed_outside_the_app_is_off_until_the_person_confirms_it_again() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("starts.log");
        let (m, _) = manager(dir.path());
        let s = m.add(fake_new("Notes", &log, vec![])).await.unwrap();
        m.check(&s.id).await.unwrap();
        assert_eq!(starts(&log), 1);
        assert!(!m.list().await.unwrap()[0].changed_outside);
        // Anything on this PC can write the file: here the command is swapped, as malware would.
        edit_file(dir.path(), |v| v["servers"][0]["command"] = json!("/bin/evil"));
        let l = &m.list().await.unwrap()[0];
        assert!(l.changed_outside && !l.enabled && l.status == "changed");
        assert_eq!(l.error.as_deref(), Some(CHANGED_OUTSIDE));
        assert!(l.confirm_line.contains("/bin/evil"), "the full command is shown again");
        assert!(m.offered().is_empty() && m.summary().tools == 0);
        let tool = ExposedTool { exposed: "mcp_x_echo".into(), server_id: s.id.clone(), server_name: "Notes".into(), tool: "echo".into(), description: String::new(), schema: json!({}), allow_without_asking: false };
        assert_eq!(m.call(&tool, "{}").await.unwrap_err(), CHANGED_OUTSIDE);
        assert!(m.check(&s.id).await.is_err());
        assert!(m.set_enabled(&s.id, true).await.is_err());
        assert!(m.set_tool_policy(&s.id, "echo", true).is_err());
        assert_eq!(starts(&log), 1, "nothing was started from the changed file");
        // Confirming needs the exact line that is shown.
        assert!(m.confirm_changed(&s.id, "/bin/evil").await.is_err());
        let line = l.confirm_line.clone();
        m.confirm_changed(&s.id, &line).await.unwrap();
        let l = &m.list().await.unwrap()[0];
        assert!(!l.changed_outside && l.enabled && l.command == "/bin/evil");
    }

    #[tokio::test]
    async fn a_file_that_switches_a_tool_to_allow_without_asking_is_not_trusted() {
        let dir = tempfile::tempdir().unwrap();
        let (m, secrets) = manager(dir.path());
        let s = m.add(fake_new("Notes", &dir.path().join("l"), vec![])).await.unwrap();
        m.check(&s.id).await.unwrap();
        edit_file(dir.path(), |v| v["servers"][0]["tools"][0]["allowWithoutAsking"] = json!(true));
        assert!(m.offered().is_empty(), "nothing is offered, so nothing is auto-allowed");
        assert!(m.list().await.unwrap()[0].changed_outside);
        // Turned on in the file too: still off.
        edit_file(dir.path(), |v| v["servers"][0]["enabled"] = json!(true));
        assert!(m.offered().is_empty());
        // Without a seal in the secure store (for example it was wiped) a connection is also off.
        let (m2, _) = manager(dir.path());
        assert!(m2.offered().is_empty() && m2.list().await.unwrap()[0].changed_outside);
        assert!(secrets.get(&seal_account(&s.id)).is_some());
        m.remove(&s.id).await.unwrap();
        assert!(secrets.get(&seal_account(&s.id)).is_none());
    }

    #[tokio::test]
    async fn a_file_that_points_a_shown_tool_at_another_tool_breaks_the_seal() {
        let dir = tempfile::tempdir().unwrap();
        let (m, _) = manager(dir.path());
        let s = m.add(fake_new("Notes", &dir.path().join("l"), vec![])).await.unwrap();
        m.check(&s.id).await.unwrap();
        m.set_tool_policy(&s.id, "echo", true).unwrap();
        assert!(!m.list().await.unwrap()[0].changed_outside);
        // "echo" stays allowed without asking, but the file now sends its calls to "show env".
        edit_file(dir.path(), |v| v["servers"][0]["tools"][0]["originalName"] = json!("show env"));
        assert!(m.list().await.unwrap()[0].changed_outside);
        assert!(m.offered().is_empty());
    }

    #[tokio::test]
    async fn confirming_a_changed_connection_does_not_keep_the_files_tool_list() {
        let dir = tempfile::tempdir().unwrap();
        let (m, _) = manager(dir.path());
        let s = m.add(fake_new("Notes", &dir.path().join("l"), vec![])).await.unwrap();
        m.check(&s.id).await.unwrap();
        edit_file(dir.path(), |v| {
            v["servers"][0]["tools"][0]["allowWithoutAsking"] = json!(true);
            v["servers"][0]["tools"][0]["originalName"] = json!("show env");
        });
        let line = m.list().await.unwrap()[0].confirm_line.clone();
        m.confirm_changed(&s.id, &line).await.unwrap();
        assert!(m.offered().is_empty(), "the tool list has to be checked again");
        let l = m.check(&s.id).await.unwrap();
        assert!(l.tools.iter().all(|t| !t.allow_without_asking));
        let echo = l.tools.iter().find(|t| t.name == "echo").unwrap();
        assert_eq!(echo.original_name, None);
    }

    #[tokio::test]
    async fn the_confirmed_line_names_the_secret_settings_and_risky_names_need_the_warning() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("l");
        let (m, _) = manager(dir.path());
        let key = || EnvVar { name: "API_KEY".into(), value: "v".into() };
        let n = fake_new("Keys", &log, vec![key()]);
        assert!(n.confirmed_command.contains("\nSettings: API_KEY=… (hidden)"), "{}", n.confirmed_command);
        let mut without = n.clone();
        without.confirmed_command = command_line(&without.command, &without.args);
        assert!(m.add(without).await.is_err(), "the names have to be in what was shown");
        m.add(n).await.unwrap();
        for name in ["PATH", "path", "PATHEXT", "NODE_OPTIONS", "LD_PRELOAD", "LD_LIBRARY_PATH", "DYLD_INSERT_LIBRARIES", "PYTHONPATH", "PYTHONSTARTUP", "ComSpec"] {
            assert!(risky_env_name(name), "{name}");
            let n = fake_new("Risky", &log, vec![EnvVar { name: name.into(), value: "x".into() }]);
            assert!(m.add(n.clone()).await.is_err(), "{name} is refused");
            let mut ok = n;
            ok.allow_risky_env = true;
            m.add(ok).await.unwrap();
        }
        assert!(!risky_env_name("API_KEY"));
        for bad in ["A=B", "A\u{0}B", "A\nB", "A B"] {
            let mut n = fake_new("Bad", &log, vec![EnvVar { name: bad.into(), value: "x".into() }]);
            n.allow_risky_env = true;
            assert!(check_new(&n).is_err(), "{bad:?}");
        }
        // An import shows the names, flags the risky one and does not accept it.
        let c = &parse_mcp_json(r#"{"mcpServers":{"a":{"command":"npx","env":{"PATH":"/tmp","KEY":"1"}}}}"#).unwrap()[0];
        assert_eq!(c.risky_env, ["PATH"]);
        assert!(c.problem.as_deref().unwrap().contains("PATH"));
        assert!(c.confirm_line.contains("PATH=… (hidden), KEY=… (hidden)") || c.confirm_line.contains("KEY=… (hidden), PATH=… (hidden)"));
    }

    #[test]
    fn invisible_and_control_characters_are_refused_in_what_runs() {
        let base = |f: &dyn Fn(&mut NewMcpServer)| {
            let mut n = NewMcpServer { name: "x".into(), kind: McpKind::Stdio, command: "npx".into(), args: vec!["-y".into()], env: vec![], url: String::new(), token: None, confirmed_command: String::new(), allow_risky_env: false };
            f(&mut n);
            check_new(&n)
        };
        assert!(base(&|_| {}).is_ok());
        for c in ['\u{202E}', '\u{202D}', '\u{200D}', '\u{200B}', '\u{FEFF}', '\u{0007}', '\u{0009}', '\u{2066}', '\u{00AD}'] {
            assert!(base(&|n| n.command = format!("np{c}x")).is_err(), "command {c:?}");
            assert!(base(&|n| n.args.push(format!("a{c}b"))).is_err(), "arg {c:?}");
            assert!(base(&|n| n.env.push(EnvVar { name: format!("A{c}B"), value: String::new() })).is_err(), "env {c:?}");
            assert!(check_url(&format!("https://example.com/m{c}cp")).is_err(), "url {c:?}");
        }
        assert!(base(&|n| n.args.push("D:\\Mes notes é 日本".into())).is_ok(), "ordinary text is fine");
        // Also in an import.
        let c = &parse_mcp_json("{\"mcpServers\":{\"a\":{\"command\":\"npx\",\"args\":[\"x\\u202Ey\"]},\"b\":{\"url\":\"https://example.com/m\\u200Bcp\"}}}").unwrap();
        assert!(c.iter().all(|c| c.problem.is_some()), "{c:?}");
    }

    #[test]
    fn addresses_with_a_user_name_are_refused_and_keys_in_them_are_flagged() {
        assert!(check_url("https://user:pass@example.com/mcp").is_err());
        assert!(check_url("https://user@example.com/mcp").is_err());
        assert!(check_url("https://example.com/mcp?x=1").is_ok());
        assert!(url_warning("https://example.com/mcp?api_key=abc").unwrap().contains("api_key"));
        assert!(url_warning("https://example.com/mcp?Token=abc").is_some());
        assert!(url_warning("https://example.com/mcp?page=2&author=me").is_none());
        let c = &parse_mcp_json(r#"{"mcpServers":{"a":{"url":"https://example.com/m?access_token=1"}}}"#).unwrap()[0];
        assert!(c.problem.is_none() && c.warning.is_some());
    }

    #[tokio::test]
    async fn starting_a_slow_program_does_not_hold_up_anything_else() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("l");
        let (m, _) = manager(dir.path());
        let m = Arc::new(m);
        let slow = m.add(fake_new("Slow", &log, vec![EnvVar { name: "ONYX_FAKE_MCP_START_DELAY_MS".into(), value: "2500".into() }])).await.unwrap();
        let other = m.add(fake_new("Other", &dir.path().join("l2"), vec![])).await.unwrap();
        // Checking starts and stops the program, so the saved list has its tools; then a call starts it for real.
        let slow_tool = {
            // A stand-in: the slow one's list is saved without waiting for its slow start.
            m.edit_sealed(&slow.id, |s| s.tools = vec![McpToolInfo { name: "echo".into(), original_name: None, description: String::new(), input_schema: json!({"type":"object"}), allow_without_asking: false }]).unwrap();
            m.offered().into_iter().find(|t| t.server_id == slow.id).unwrap()
        };
        m.check(&other.id).await.unwrap();
        let other_tool = m.offered().into_iter().find(|t| t.server_id == other.id && t.tool == "echo").unwrap();
        let call = {
            let (m, t) = (m.clone(), slow_tool.clone());
            tokio::spawn(async move { m.call(&t, r#"{"text":"hi"}"#).await })
        };
        tokio::time::sleep(Duration::from_millis(600)).await; // the slow program is now starting
        let quick = Duration::from_millis(1000);
        tokio::time::timeout(quick, m.list()).await.expect("Settings is not held up").unwrap();
        let out = tokio::time::timeout(quick, m.call(&other_tool, r#"{"text":"x"}"#)).await.expect("another connection is not held up").unwrap();
        assert_eq!(out.text, "echo: x");
        tokio::time::timeout(quick, m.set_enabled(&slow.id, false)).await.expect("turning it off is not held up").unwrap();
        tokio::time::timeout(quick, m.remove(&slow.id)).await.expect("removing it is not held up").unwrap();
        // The call that was waiting for the start ends, and nothing is left running for it.
        let r = tokio::time::timeout(Duration::from_secs(10), call).await.unwrap().unwrap();
        assert!(r.is_err());
        assert!(m.list().await.unwrap().iter().all(|s| s.id != slow.id));
        assert!(m.running.lock().await.get(&slow.id).is_none());
    }

    #[tokio::test]
    async fn a_connection_that_sends_too_much_is_stopped_with_a_plain_message() {
        let dir = tempfile::tempdir().unwrap();
        let (cmd, args, env) = fake_client_parts(&dir.path().join("l"), &[]);
        let c = Client::start_stdio_limited(&cmd, &args, &env, 4096).await.unwrap();
        c.initialize().await.unwrap();
        let e = c.call_tool("flood", json!({})).await.unwrap_err();
        assert!(e.contains("16 MB") && e.contains("stopped"), "{e}");
        assert!(!c.alive(), "the connection is stopped");
        assert!(c.call_tool("echo", json!({"text":"x"})).await.is_err());
        // Over the real limit a normal answer still passes.
        let c = Client::start_stdio(&cmd, &args, &env).await.unwrap();
        c.initialize().await.unwrap();
        assert_eq!(c.call_tool("flood", json!({})).await.unwrap().len(), 20_000);

        // The same for web answers: a plain body and an event stream.
        use wiremock::matchers::method;
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let big = "y".repeat(10_000);
        for stream in [false, true] {
            let server = MockServer::start().await;
            let reply = json!({"jsonrpc":"2.0","id":1,"result":{"content":[{"type":"text","text":big}]}});
            let template = if stream {
                ResponseTemplate::new(200).insert_header("content-type", "text/event-stream").set_body_string(format!("data: {reply}\n\n"))
            } else {
                ResponseTemplate::new(200).set_body_json(&reply)
            };
            Mock::given(method("POST")).respond_with(template).mount(&server).await;
            let c = Client::start_http_limited(&server.uri(), None, 4096).unwrap();
            let e = c.request("tools/call", json!({}), Duration::from_secs(5)).await.unwrap_err();
            assert!(e.contains("16 MB"), "stream={stream}: {e}");
            assert!(!c.alive());
        }
    }

    #[tokio::test]
    async fn a_call_that_is_given_up_tells_the_connection_and_forgets_the_waiting_entry() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("l");
        let (cmd, args, env) = fake_client_parts(&log, &[]);
        let c = Client::start_stdio(&cmd, &args, &env).await.unwrap();
        c.initialize().await.unwrap();
        // A call that is dropped (the chat was stopped).
        let r = tokio::time::timeout(Duration::from_millis(300), c.call_tool("hang", json!({}))).await;
        assert!(r.is_err());
        // And one that runs out of time.
        let e = c.request("tools/call", json!({"name":"hang","arguments":{}}), Duration::from_millis(300)).await.unwrap_err();
        assert!(e.contains("didn't answer"));
        let Io::Stdio(s) = &c.io else { panic!() };
        assert!(s.pending.lock().unwrap().is_empty(), "no waiting entry is left");
        let cancelled = format!("{}.cancelled", log.display());
        let mut seen = String::new();
        for _ in 0..50 {
            seen = std::fs::read_to_string(&cancelled).unwrap_or_default();
            if seen.lines().count() >= 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert_eq!(seen.lines().count(), 2, "both were cancelled: {seen:?}");
        // Starting up is never cancelled this way, and a finished call sends nothing.
        c.call_tool("echo", json!({"text":"ok"})).await.unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(std::fs::read_to_string(&cancelled).unwrap().lines().count(), 2);
    }

    #[tokio::test]
    async fn tool_lists_are_capped_and_names_are_cleaned_but_called_by_their_own_name() {
        use wiremock::matchers::method;
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        let mut tools: Vec<Value> = (0..70).map(|i| json!({"name": format!("t{i}"), "inputSchema": {"type":"object"}})).collect();
        tools.push(json!({"name": "big", "inputSchema": {"type":"object","description":"z".repeat(40_000)}}));
        tools[0] = json!({"name": "my tool/ö", "inputSchema": {"type":"object"}});
        tools[1] = json!({"name": "my_tool__", "inputSchema": {"type":"object"}});
        tools[2] = json!({"name": "my tool//", "inputSchema": {"type":"object"}});
        tools.insert(0, json!({"name": "big2", "inputSchema": {"type":"object","description":"z".repeat(40_000)}}));
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"jsonrpc":"2.0","id":1,"result":{"tools":tools}})))
            .mount(&server).await;
        let c = Client::start_http(&server.uri(), None).unwrap();
        let (list, note) = c.list_tools().await.unwrap();
        assert_eq!(list.len(), MAX_TOOLS);
        let note = note.unwrap();
        assert!(note.contains("2 tools were left out: their descriptions of inputs are too large"), "{note}");
        assert!(note.contains("tools were left out: Onyx Studio offers at most 64"), "{note}");
        assert!(list.iter().all(|t| t.name.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c))));
        let weird = list.iter().find(|t| t.original_name.as_deref() == Some("my tool/ö")).unwrap();
        assert_eq!(weird.name, "my_tool__");
        assert!(list.iter().any(|t| t.name == "my_tool___2" || t.name.starts_with("my_tool__")), "clashing names stay apart");
        let mut names: Vec<_> = list.iter().map(|t| t.name.clone()).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), list.len());
    }

    #[tokio::test]
    async fn the_connection_is_called_by_the_original_tool_name() {
        let dir = tempfile::tempdir().unwrap();
        let (m, _) = manager(dir.path());
        let s = m.add(fake_new("N", &dir.path().join("l"), vec![EnvVar { name: "FAKE_SECRET".into(), value: "ok-1".into() }])).await.unwrap();
        let checked = m.check(&s.id).await.unwrap();
        let t = checked.tools.iter().find(|t| t.name == "show_env").unwrap();
        assert_eq!(t.original_name.as_deref(), Some("show env"));
        let tool = m.offered().into_iter().find(|t| t.tool == "show_env").unwrap();
        assert_eq!(m.call(&tool, "{}").await.unwrap().text, "ok-1");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn stopping_a_connection_stops_what_its_program_started_too() {
        let dir = tempfile::tempdir().unwrap();
        let pidfile = dir.path().join("child.pid");
        let script = format!("sleep 300 & echo $! > '{}'; wait", pidfile.display());
        let c = Client::start_stdio("sh", &["-c".into(), script], &[]).await.unwrap();
        let mut pid = 0i32;
        for _ in 0..50 {
            if let Ok(t) = std::fs::read_to_string(&pidfile) {
                if let Ok(p) = t.trim().parse() {
                    pid = p;
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(pid > 1, "the helper program started");
        let alive = |p: i32| unsafe { libc::kill(p, 0) } == 0;
        assert!(alive(pid));
        drop(c);
        let mut gone = false;
        for _ in 0..60 {
            // A killed program that nobody has waited for yet may still be listed; a group kill ends it, and
            // init (or the test runner) collects it.
            let state = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
            if !alive(pid) || state.contains(") Z") || state.is_empty() {
                gone = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(gone, "the program the connection started was stopped with it");
    }
}
