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

use crate::chat_stream::{SseParser, ToolSpec};
use crate::error::{OnyxError, Result};
use crate::secrets::SecretStore;
use crate::store::{load_json, save_json};
use crate::tools::ToolOutput;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::oneshot;

/// How long one MCP call may take (a first start may need to fetch the server, so this is longer than the
/// 10 seconds of the built-in tools).
pub const MCP_TIMEOUT: Duration = Duration::from_secs(60);
/// How long a server may take to start and answer its first message.
pub const START_TIMEOUT: Duration = Duration::from_secs(45);
const PROTOCOL: &str = "2025-06-18";
const MAX_RESULT_CHARS: usize = 200_000;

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
    pub name: String,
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
    if !(u.starts_with("https://") || u.starts_with("http://")) || reqwest::Url::parse(u).is_err() {
        return Err("The address must start with https:// (or http:// for this PC).".into());
    }
    if u.starts_with("http://") && !is_local_host(u) {
        return Err(
            "Addresses on the internet must use https://, so nothing is sent in the open.".into(),
        );
    }
    Ok(())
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
            if n.command.contains(['\n', '\r', '\0'])
                || n.args.iter().any(|a| a.contains(['\n', '\r', '\0']))
            {
                return Err("The command can't contain line breaks.".into());
            }
            if let Some(bad) = n.env.iter().find(|e| !valid_env_name(&e.name)) {
                return Err(format!(
                    "\"{}\" isn't a valid environment variable name.",
                    bad.name
                ));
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
        } else if let Some(url) = e.get("url").and_then(Value::as_str) {
            c.kind = McpKind::Http;
            c.url = url.to_string();
            c.command_line = url.to_string();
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

struct StdioIo {
    stdin: Arc<tokio::sync::Mutex<tokio::process::ChildStdin>>,
    pending: Pending,
    alive: Arc<AtomicBool>,
    // Held so the program stops when the client is dropped.
    _child: tokio::process::Child,
    reader: tokio::task::JoinHandle<()>,
}

struct HttpIo {
    client: reqwest::Client,
    url: String,
    token: Option<String>,
    session: Mutex<Option<String>>,
    version: Mutex<Option<String>>,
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

impl Client {
    async fn start_stdio(
        command: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> std::result::Result<Client, String> {
        let mut cmd = tokio::process::Command::new(program(command));
        cmd.args(args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true);
        for (k, v) in env {
            cmd.env(k, v);
        }
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000); // no console window
        let mut child = cmd.spawn().map_err(|e| {
            format!("Couldn't start \"{command}\" ({}). Check the program is installed and the name is right.", e.kind())
        })?;
        let stdin = child.stdin.take().ok_or("The program has no input.")?;
        let stdout = child.stdout.take().ok_or("The program has no output.")?;
        let stdin = Arc::new(tokio::sync::Mutex::new(stdin));
        let pending: Pending = Arc::new(Mutex::new(HashMap::new()));
        let alive = Arc::new(AtomicBool::new(true));
        let reader = {
            let (pending, alive, stdin) = (pending.clone(), alive.clone(), stdin.clone());
            tokio::spawn(async move {
                let mut lines = BufReader::new(stdout).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    // Programs sometimes print other text on their output; only JSON messages count.
                    let Ok(v) = serde_json::from_str::<Value>(line.trim()) else {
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
                _child: child,
                reader,
            }),
            next: AtomicU64::new(1),
        })
    }

    fn start_http(url: &str, token: Option<String>) -> std::result::Result<Client, String> {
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
                session: Mutex::new(None),
                version: Mutex::new(None),
            }),
            next: AtomicU64::new(1),
        })
    }

    fn alive(&self) -> bool {
        match &self.io {
            Io::Stdio(s) => s.alive.load(Ordering::SeqCst),
            Io::Http(_) => true,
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
        let reply = match &self.io {
            Io::Stdio(s) => {
                if !s.alive.load(Ordering::SeqCst) {
                    return Err("The connection has stopped.".into());
                }
                let (tx, rx) = oneshot::channel();
                s.pending.lock().unwrap().insert(id, tx);
                write_line(s, &msg).await?;
                match tokio::time::timeout(limit, rx).await {
                    Ok(Ok(v)) => v,
                    Ok(Err(_)) => return Err("The connection closed before it answered.".into()),
                    Err(_) => {
                        s.pending.lock().unwrap().remove(&id);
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

    async fn list_tools(&self) -> std::result::Result<Vec<McpToolInfo>, String> {
        let mut out = Vec::new();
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
                out.push(McpToolInfo {
                    name: name.to_string(),
                    description: clean(
                        t.get("description").and_then(Value::as_str).unwrap_or(""),
                        500,
                    ),
                    input_schema: t
                        .get("inputSchema")
                        .cloned()
                        .unwrap_or_else(|| json!({"type":"object","properties":{}})),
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
        Ok(out)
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
    /// Posts one message. With `want` it returns the answer to that request id (the server may answer as plain
    /// JSON or as an event stream).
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
            if is_stream {
                use futures_util::StreamExt;
                let mut parser = SseParser::new();
                let mut body = resp.bytes_stream();
                while let Some(chunk) = body.next().await {
                    let chunk = chunk.map_err(|_| "The connection dropped.".to_string())?;
                    for ev in parser.push(&chunk) {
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
                let v: Value = resp.json().await.map_err(|_| {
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
    file_lock: Mutex<()>,
}

fn token_account(id: &str) -> String {
    format!("mcp:{id}:token")
}
fn env_account(id: &str, name: &str) -> String {
    format!("mcp:{id}:env:{name}")
}

impl McpManager {
    pub fn new(app: &Path, secrets: Arc<dyn SecretStore>) -> Self {
        McpManager {
            app: app.to_path_buf(),
            secrets,
            running: tokio::sync::Mutex::new(HashMap::new()),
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
        if n.kind == McpKind::Stdio && n.confirmed_command != command_line(&n.command, &n.args) {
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
        };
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
        if let Some(s) = removed {
            let _ = self.secrets.delete(&token_account(id));
            for n in &s.env_names {
                let _ = self.secrets.delete(&env_account(id, n));
            }
        }
        Ok(())
    }

    fn edit(&self, id: &str, f: impl FnOnce(&mut McpServer)) -> Result<()> {
        let _g = self.file_lock.lock().unwrap();
        let mut file = self.load()?;
        let s = file
            .servers
            .iter_mut()
            .find(|s| s.id == id)
            .ok_or_else(|| OnyxError::NotFound("That connection isn't there any more.".into()))?;
        f(s);
        self.save(&file)
    }

    /// Turns a connection on or off. Off stops it.
    pub async fn set_enabled(&self, id: &str, on: bool) -> Result<()> {
        self.edit(id, |s| s.enabled = on)?;
        if !on {
            self.running.lock().await.remove(id);
        }
        Ok(())
    }

    /// "Allow without asking" (or back to "Ask every time") for one tool.
    pub fn set_tool_policy(&self, id: &str, tool: &str, allow_without_asking: bool) -> Result<()> {
        let mut found = false;
        self.edit(id, |s| {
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
        self.edit(id, |s| match &outcome {
            Ok(fresh) => {
                let old: HashMap<_, _> = s
                    .tools
                    .iter()
                    .map(|t| (t.name.clone(), t.allow_without_asking))
                    .collect();
                s.tools = fresh
                    .iter()
                    .cloned()
                    .map(|mut t| {
                        t.allow_without_asking = old.get(&t.name).copied().unwrap_or(false);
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
        for s in f.servers.iter().filter(|s| s.enabled) {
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
        if !s.tools.iter().any(|x| x.name == t.tool) {
            return Err("That tool isn't on the connection.".into());
        }
        let args: Value = if arguments.trim().is_empty() {
            json!({})
        } else {
            serde_json::from_str(arguments)
                .map_err(|_| "The AI sent arguments Onyx Studio couldn't read.".to_string())?
        };
        if !args.is_object() {
            return Err("The AI sent arguments Onyx Studio couldn't read.".into());
        }
        let client = {
            let mut running = self.running.lock().await;
            match running.get(&s.id).filter(|c| c.alive()) {
                Some(c) => c.clone(),
                None => {
                    let c = Arc::new(
                        tokio::time::timeout(START_TIMEOUT, self.connect(&s))
                            .await
                            .map_err(|_| {
                                format!(
                                    "\"{}\" didn't start within {} seconds.",
                                    clean(&s.name, 40),
                                    START_TIMEOUT.as_secs()
                                )
                            })??,
                    );
                    running.insert(s.id.clone(), c.clone());
                    c
                }
            }
        };
        client
            .call_tool(&t.tool, args)
            .await
            .map(|text| ToolOutput {
                text,
                attachment: None,
            })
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
            let Some(id) = v.get("id").cloned() else {
                continue;
            };
            let result = match v["method"].as_str().unwrap_or("") {
                "initialize" => {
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
        NewMcpServer {
            name: name.into(),
            kind: McpKind::Stdio,
            confirmed_command: command_line(&exe, &args),
            command: exe,
            args,
            env,
            url: String::new(),
            token: None,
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
            .find(|t| t.tool == "show env")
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
                .find(|t| t.tool == "show env")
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
            })
            .await
            .unwrap();
        assert!(secrets.get(&token_account(&s.id)).is_some());
        m.edit(&s.id, |x| {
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
}
