//! The `onyx` command: the same actions as the app's screens, from a terminal.
//!
//! It talks to the Onyx Studio that is running on this PC over the local control channel (`127.0.0.1` only, with
//! the owner's secret token; see `onyx_core::control`). When no app is running, a few commands that only read or
//! change files (models list, devices) work directly in this program; everything else says plainly that Onyx
//! Studio has to be running, and how to start it.

pub mod parse;

use async_trait::async_trait;
use futures_util::StreamExt;
use onyx_core::error::ApiError;
use parse::{Command, Parsed};
use serde_json::{json, Value};
use std::path::PathBuf;

pub use parse::{parse, HELP};

type ApiResult<T> = std::result::Result<T, ApiError>;

fn err(code: &str, message: impl Into<String>, fix: Option<&str>) -> ApiError {
    ApiError {
        code: code.into(),
        message: message.into(),
        fix: fix.map(String::from),
        ..Default::default()
    }
}

/// How the command reaches Onyx Studio.
#[async_trait]
pub trait Backend: Send + Sync {
    /// Runs one app command (`get_server_status`, `list_local_models`, ...) and returns its JSON.
    async fn call(&self, command: &str, args: Value) -> ApiResult<Value>;
    /// Follows the app's events until `done` says to stop. Only the running app has events.
    async fn follow(
        &self,
        _on_event: &mut (dyn FnMut(String, Value) -> bool + Send),
    ) -> ApiResult<()> {
        Err(not_running())
    }
    /// Whether this is the running app (and not this program on its own).
    fn is_live(&self) -> bool;
}

fn not_running() -> ApiError {
    err(
        "not-running",
        "Onyx Studio isn't running, and this command needs it.",
        Some("Open Onyx Studio, or start it with no window: onyx-studio --server"),
    )
}

// ---------- talking to the running app ----------

/// The running app, reached over the local control channel.
pub struct Live {
    http: reqwest::Client,
    base: String,
    token: String,
}

impl Live {
    /// Finds the running app from the files it keeps in the data folder, and checks it answers.
    pub async fn connect(app: &std::path::Path) -> Option<Live> {
        let info = onyx_core::control::read_info(app)?;
        // A file left by an app that has closed can name a program that isn't there (or a different one now):
        // the token is never sent to a port nobody of ours is behind.
        if !onyx_core::control::process_alive(info.pid) {
            return None;
        }
        let token = onyx_core::control::read_token(app)?;
        let live = Live {
            http: reqwest::Client::builder()
                .connect_timeout(std::time::Duration::from_secs(2))
                .no_proxy()
                .build()
                .ok()?,
            base: format!("http://127.0.0.1:{}", info.port),
            token,
        };
        // a stale file from an app that has closed answers nothing
        live.call("get_server_status", Value::Null).await.ok()?;
        Some(live)
    }
}

#[async_trait]
impl Backend for Live {
    async fn call(&self, command: &str, args: Value) -> ApiResult<Value> {
        let resp = self
            .http
            .post(format!("{}/api/{command}", self.base))
            .bearer_auth(&self.token)
            .json(&args)
            .send()
            .await
            .map_err(|_| not_running())?;
        let status = resp.status();
        if status.is_success() {
            return resp.json().await.map_err(|_| {
                err(
                    "bad-answer",
                    "Onyx Studio answered with something the command couldn't read.",
                    None,
                )
            });
        }
        match resp.json::<ApiError>().await {
            Ok(e) => Err(e),
            Err(_) => Err(err(
                "failed",
                format!("Onyx Studio returned an error ({status})."),
                None,
            )),
        }
    }

    async fn follow(
        &self,
        on_event: &mut (dyn FnMut(String, Value) -> bool + Send),
    ) -> ApiResult<()> {
        let resp = self
            .http
            .get(format!("{}/api/events", self.base))
            .bearer_auth(&self.token)
            .send()
            .await
            .map_err(|_| not_running())?;
        let mut stream = resp.bytes_stream();
        let mut parser = SseParser::default();
        while let Some(chunk) = stream.next().await {
            let chunk =
                chunk.map_err(|_| err("remote", "The connection to Onyx Studio ended.", None))?;
            for (name, data) in parser.push(&String::from_utf8_lossy(&chunk)) {
                let value = serde_json::from_str(&data).unwrap_or(Value::Null);
                if !on_event(name, value) {
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    fn is_live(&self) -> bool {
        true
    }
}

/// Reads server-sent events (`event:` and `data:` lines, a blank line between events).
#[derive(Default)]
pub struct SseParser {
    buf: String,
}

impl SseParser {
    /// Adds text and returns the events that are now complete, as (name, data).
    pub fn push(&mut self, text: &str) -> Vec<(String, String)> {
        self.buf.push_str(&text.replace("\r\n", "\n"));
        let mut out = Vec::new();
        while let Some(end) = self.buf.find("\n\n") {
            let block: String = self.buf.drain(..end + 2).collect();
            let (mut name, mut data) = (String::new(), Vec::new());
            for line in block.lines() {
                if let Some(v) = line.strip_prefix("event:") {
                    name = v.trim().to_string();
                } else if let Some(v) = line.strip_prefix("data:") {
                    data.push(v.strip_prefix(' ').unwrap_or(v).to_string());
                }
            }
            if !name.is_empty() {
                out.push((name, data.join("\n")));
            }
        }
        out
    }
}

// ---------- no app running: only what works on the files ----------

/// This program on its own: reads and changes the files in the data folder.
pub struct InProcess {
    app: PathBuf,
}

impl InProcess {
    pub fn new(app: PathBuf) -> Self {
        InProcess { app }
    }

    /// Changing the device list on disk is only safe when no Onyx Studio is running: a running host keeps the list
    /// in memory and would go on letting a removed device in (and write it back). Holds the one-host lock while
    /// the change is made, so an app can't start halfway through.
    fn no_host_running(&self) -> ApiResult<onyx_core::servermode::InstanceLock> {
        onyx_core::servermode::InstanceLock::acquire(&self.app).map_err(|_| {
            err(
                "running-unreachable",
                "Onyx Studio is running on this PC, but the onyx command couldn't reach it, so nothing was changed.",
                Some("Run the command as the person who started Onyx Studio, or make the change in Onyx Studio's Settings > Devices."),
            )
        })
    }

    fn host(&self) -> ApiResult<onyx_core::remote::RemoteHost> {
        struct Nothing;
        #[async_trait]
        impl onyx_core::remote::Dispatcher for Nothing {
            async fn call(&self, _c: &str, _a: Value) -> ApiResult<Value> {
                Err(not_running())
            }
        }
        Ok(onyx_core::remote::RemoteHost::new(
            &self.app,
            std::sync::Arc::new(Nothing),
            onyx_core::remote::EventBus::default(),
            std::sync::Arc::new(|| true),
        )?)
    }
}

#[async_trait]
impl Backend for InProcess {
    async fn call(&self, command: &str, args: Value) -> ApiResult<Value> {
        match command {
            "get_server_status" => Ok(
                json!({"state": "stopped", "percent": null, "model": null, "port": null, "lastLines": [], "message": "Onyx Studio isn't running."}),
            ),
            "list_local_models" => {
                let loc = onyx_core::paths::load_locations()?;
                let (app, models) = (loc.app, loc.models);
                let list = tokio::task::spawn_blocking(move || {
                    onyx_core::download::list_local_models_adopted(&app, &models, &[])
                })
                .await
                .map_err(|_| err("failed", "Couldn't read the models folder.", None))?;
                to_val(&list)
            }
            // read from the file: starting a host here would create the TLS certificate as a side effect
            "list_devices" => to_val(&onyx_core::remote::devices_on_disk(&self.app)?),
            "remove_device" => {
                let _lock = self.no_host_running()?;
                let id = args["id"].as_str().unwrap_or_default();
                self.host()?.remove_device(id)?;
                Ok(Value::Null)
            }
            "set_device_manage" => {
                let _lock = self.no_host_running()?;
                let id = args["id"].as_str().unwrap_or_default();
                self.host()?
                    .set_device_manage(id, args["canManage"].as_bool().unwrap_or(false))?;
                Ok(Value::Null)
            }
            _ => Err(not_running()),
        }
    }

    fn is_live(&self) -> bool {
        false
    }
}

fn to_val<T: serde::Serialize>(v: &T) -> ApiResult<Value> {
    serde_json::to_value(v).map_err(|e| err("failed", e.to_string(), None))
}

// ---------- running a command ----------

/// What a command produced: the data, and (for the human view) the text to show.
pub struct Outcome {
    pub data: Value,
    pub text: String,
}

fn field<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

fn size_gib(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / 1_073_741_824.0)
}

/// Words for a server status (`get_server_status`).
pub fn status_text(s: &Value) -> String {
    let state = field(s, "state");
    let model = s.get("model").and_then(Value::as_str);
    match (state, model) {
        ("running", Some(m)) => format!("The AI is running with {m}."),
        ("running", None) => "The AI is running.".into(),
        ("starting", _) => format!(
            "The AI is starting ({}%).",
            s.get("percent")
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
                .round()
        ),
        ("asleep", _) => {
            "The AI is asleep (the model is unloaded) and wakes on the next question.".into()
        }
        ("crashed", _) => "The AI stopped unexpectedly. Run onyx start to try again.".into(),
        ("external", _) => "Another Basalt that Onyx Studio didn't start is running.".into(),
        _ => "The AI is stopped.".into(),
    }
}

async fn wait_for_chat(
    backend: &dyn Backend,
    chat_id: &str,
    show: &mut (dyn FnMut(&str) + Send),
) -> ApiResult<String> {
    let id = chat_id.to_string();
    let mut answer = String::new();
    let mut failure: Option<ApiError> = None;
    backend
        .follow(&mut |name, v| {
            if name != "onyx://chat" || v["chatId"] != id.as_str() {
                return true;
            }
            if let Some(d) = v["delta"].as_str().filter(|d| !d.is_empty()) {
                answer.push_str(d);
                show(d);
            }
            if let Some(e) = v.get("error").filter(|e| !e.is_null()) {
                failure = serde_json::from_value(e.clone()).ok();
                return false;
            }
            !v["done"].as_bool().unwrap_or(false)
        })
        .await?;
    match failure {
        Some(e) => Err(e),
        None => Ok(answer),
    }
}

/// What shows each piece of an answer as it arrives: for a person, written to `out` at once; with `--json`
/// nothing (the one JSON object is printed at the end).
fn chat_printer<W: std::io::Write + Send>(json_out: bool, mut out: W) -> impl FnMut(&str) + Send {
    move |d: &str| {
        if !json_out {
            let _ = write!(out, "{d}");
            let _ = out.flush();
        }
    }
}

/// Runs a command and returns what to show.
pub async fn execute(backend: &dyn Backend, cmd: &Command, json_out: bool) -> ApiResult<Outcome> {
    let plain = |data: Value, text: String| Ok(Outcome { data, text });
    match cmd {
        Command::Help => plain(json!({"help": HELP}), HELP.to_string()),
        Command::Version => plain(
            json!({"version": env!("CARGO_PKG_VERSION")}),
            format!("onyx {}", env!("CARGO_PKG_VERSION")),
        ),
        Command::Status => {
            let s = backend.call("get_server_status", Value::Null).await?;
            let text = if backend.is_live() {
                status_text(&s)
            } else {
                "Onyx Studio isn't running.".into()
            };
            plain(json!({"appRunning": backend.is_live(), "ai": s}), text)
        }
        Command::Start => {
            let s = backend
                .call("start_server", json!({"modelId": null}))
                .await?;
            plain(s.clone(), status_text(&s))
        }
        Command::Stop => {
            backend.call("stop_server", Value::Null).await?;
            plain(json!({"state": "stopped"}), "The AI is stopped.".into())
        }
        Command::ModelsList => {
            let list = backend.call("list_local_models", Value::Null).await?;
            let rows: Vec<String> = list
                .as_array()
                .map(|a| {
                    a.iter()
                        .map(|m| {
                            format!(
                                "{}  ({})",
                                field(m, "id"),
                                size_gib(m["size"].as_u64().unwrap_or(0))
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            let text = if rows.is_empty() {
                "No models downloaded yet. Try: onyx models download <id>".into()
            } else {
                rows.join("\n")
            };
            plain(list, text)
        }
        Command::ModelsDownload { id, pack } => {
            let pack_file = match pack {
                Some(p) => p.clone(),
                None => {
                    let catalog = backend.call("get_catalog", Value::Null).await?;
                    catalog
                        .as_array()
                        .and_then(|a| a.iter().find(|m| field(m, "id") == id))
                        .and_then(|m| {
                            m["packs"]
                                .as_array()?
                                .first()
                                .map(|p| field(p, "file").to_string())
                        })
                        .ok_or_else(|| {
                            err(
                                "not-found",
                                format!("{id} isn't in the model list."),
                                Some("Check the id with the Models screen, or add --pack <file>."),
                            )
                        })?
                }
            };
            let item = backend
                .call(
                    "start_download",
                    json!({"modelId": id, "packFile": pack_file}),
                )
                .await?;
            plain(
                item,
                format!("Downloading {id}. Check on it in Onyx Studio, or run onyx models list."),
            )
        }
        Command::ModelsDelete { id, yes } => {
            let r = backend
                .call("delete_model", json!({"id": id, "confirmed": yes}))
                .await?;
            plain(r, format!("Deleted {id}."))
        }
        Command::ModelsUse { id } => {
            let s = backend.call("start_server", json!({"modelId": id})).await?;
            plain(s.clone(), status_text(&s))
        }
        Command::Chat { text } => {
            let status = backend.call("get_server_status", Value::Null).await?;
            if !matches!(field(&status, "state"), "running" | "asleep" | "starting") {
                return Err(err(
                    "not-running",
                    "The AI isn't running.",
                    Some("Start it with: onyx start"),
                ));
            }
            let chat = backend
                .call(
                    "save_chat",
                    json!({"chat": {
                        "id": "", "title": "From the command line", "projectId": null, "createdAt": "", "updatedAt": "",
                        "model": {"provider": "local", "model": status["model"].as_str().unwrap_or("")},
                        "messages": []
                    }}),
                )
                .await?;
            let chat_id = field(&chat, "id").to_string();
            // Listen first, then send, so no part of the answer is missed.
            // Words appear as they come, only for a person; `--json` prints one object, at the end.
            let mut show = chat_printer(json_out, std::io::stdout());
            let follow = wait_for_chat(backend, &chat_id, &mut show);
            let send = async {
                tokio::time::sleep(std::time::Duration::from_millis(150)).await;
                backend
                    .call("send_message", json!({"chatId": chat_id, "parts": [{"kind": "text", "text": text}], "options": null}))
                    .await
            };
            let (answer, sent) = tokio::join!(follow, send);
            sent?;
            let answer = answer?;
            if !json_out {
                println!();
            }
            plain(json!({"chatId": chat_id, "answer": answer}), String::new())
        }
        Command::Bench { name } => {
            let r = backend
                .call("start_bench", json!({"submitter": name, "modelId": null}))
                .await?;
            plain(r, "The speed measurement is done.".into())
        }
        Command::DevicesList => {
            let list = backend.call("list_devices", Value::Null).await?;
            let rows: Vec<String> = list
                .as_array()
                .map(|a| {
                    a.iter()
                        .map(|d| {
                            format!(
                                "{}  {}{}",
                                field(d, "id"),
                                field(d, "name"),
                                if d["canManage"].as_bool().unwrap_or(false) {
                                    "  (can manage this PC)"
                                } else {
                                    ""
                                }
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            let text = if rows.is_empty() {
                "No devices are paired.".into()
            } else {
                rows.join("\n")
            };
            plain(list, text)
        }
        Command::DevicesRemove { id } => {
            backend.call("remove_device", json!({"id": id})).await?;
            plain(json!({"removed": id}), format!("Removed {id}."))
        }
        Command::DevicesManage { id, on } => {
            backend
                .call("set_device_manage", json!({"id": id, "canManage": on}))
                .await?;
            let text = if *on {
                format!("{id} can now manage this PC.")
            } else {
                format!("{id} can no longer manage this PC.")
            };
            plain(json!({"id": id, "canManage": on}), text)
        }
        Command::UpdateCheck => {
            let s = backend.call("check_basalt_update", Value::Null).await?;
            plain(
                s,
                "Checked for a newer Basalt. Details are in the --json output.".into(),
            )
        }
        Command::UpdateApply => {
            let r = backend
                .call("update_basalt", json!({"allowUntested": false}))
                .await?;
            plain(
                r,
                "Update finished. Details are in the --json output.".into(),
            )
        }
        Command::Pair => {
            let info = backend.call("start_pairing", Value::Null).await?;
            let parsed: onyx_core::remote::PairingInfo = serde_json::from_value(info.clone())
                .map_err(|_| {
                    err(
                        "bad-answer",
                        "Onyx Studio gave a pairing code the command couldn't read.",
                        None,
                    )
                })?;
            plain(info, onyx_core::servermode::render_pairing(&parsed))
        }
    }
}

/// Runs the command line (arguments after `onyx`) and returns the exit code.
pub async fn run(args: &[String]) -> i32 {
    let Parsed {
        json: json_out,
        command,
    } = match parse(args) {
        Ok(p) => p,
        Err(e) => {
            // a usage mistake is reported the same way as any other error
            let wants_json = args.iter().any(|a| a == "--json");
            report_error(&err("usage", e.0, None), wants_json);
            return 2;
        }
    };
    if matches!(command, Command::Help | Command::Version) {
        let out = execute(&InProcess::new(PathBuf::new()), &command, json_out)
            .await
            .expect("static text");
        print_ok(&out, json_out);
        return 0;
    }
    let app = match onyx_core::paths::default_locations() {
        Ok(l) => l.app,
        Err(e) => {
            report_error(&e.into(), json_out);
            return 1;
        }
    };
    let result = match Live::connect(&app).await {
        Some(live) => execute(&live, &command, json_out).await,
        None => execute(&InProcess::new(app), &command, json_out).await,
    };
    match result {
        Ok(out) => {
            // `chat` has already streamed its answer
            if !matches!(command, Command::Chat { .. }) || json_out {
                print_ok(&out, json_out);
            }
            0
        }
        Err(e) => {
            report_error(&e, json_out);
            1
        }
    }
}

/// What `--json` prints on success.
pub fn json_ok(data: &Value) -> Value {
    json!({"ok": true, "result": data})
}

/// What `--json` prints on failure.
pub fn json_error(e: &ApiError) -> Value {
    json!({"ok": false, "error": {"code": e.code, "message": e.message, "fix": e.fix}})
}

fn print_ok(out: &Outcome, json_out: bool) {
    if json_out {
        println!("{}", json_ok(&out.data));
    } else if !out.text.is_empty() {
        println!("{}", out.text);
    }
}

fn report_error(e: &ApiError, json_out: bool) {
    if json_out {
        println!("{}", json_error(e));
    } else {
        eprintln!("{}", e.message);
        if let Some(f) = &e.fix {
            eprintln!("{f}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Fake {
        calls: Mutex<Vec<(String, Value)>>,
        live: bool,
    }

    #[async_trait]
    impl Backend for Fake {
        async fn call(&self, command: &str, args: Value) -> ApiResult<Value> {
            self.calls.lock().unwrap().push((command.into(), args));
            Ok(match command {
                "get_server_status" => json!({"state": "running", "model": "qwen"}),
                "list_local_models" => json!([{"id": "a/b.gguf", "size": 2147483648u64}]),
                "list_devices" => {
                    json!([{"id": "d1", "name": "Maya's phone", "canManage": true}, {"id": "d2", "name": "Tablet", "canManage": false}])
                }
                "get_catalog" => json!([{"id": "m1", "packs": [{"file": "m1-q4.gguf"}]}]),
                _ => Value::Null,
            })
        }
        fn is_live(&self) -> bool {
            self.live
        }
    }

    #[tokio::test]
    async fn status_models_and_devices_read_well() {
        let f = Fake {
            live: true,
            ..Default::default()
        };
        let s = execute(&f, &Command::Status, false).await.unwrap();
        assert_eq!(s.text, "The AI is running with qwen.");
        assert_eq!(s.data["appRunning"], true);
        let m = execute(&f, &Command::ModelsList, false).await.unwrap();
        assert!(m.text.contains("a/b.gguf") && m.text.contains("2.0 GB"));
        let d = execute(&f, &Command::DevicesList, false).await.unwrap();
        assert!(d.text.contains("d1  Maya's phone  (can manage this PC)"));
        assert!(!d.text.contains("d2  Tablet  ("));
    }

    #[tokio::test]
    async fn commands_send_the_right_app_commands() {
        let f = Fake::default();
        execute(
            &f,
            &Command::ModelsDownload {
                id: "m1".into(),
                pack: None,
            },
            false,
        )
        .await
        .unwrap();
        execute(&f, &Command::ModelsUse { id: "m1".into() }, false)
            .await
            .unwrap();
        execute(
            &f,
            &Command::ModelsDelete {
                id: "m1".into(),
                yes: true,
            },
            false,
        )
        .await
        .unwrap();
        execute(
            &f,
            &Command::DevicesManage {
                id: "d1".into(),
                on: true,
            },
            false,
        )
        .await
        .unwrap();
        let calls = f.calls.lock().unwrap().clone();
        assert!(calls.contains(&(
            "start_download".into(),
            json!({"modelId": "m1", "packFile": "m1-q4.gguf"})
        )));
        assert!(calls.contains(&("start_server".into(), json!({"modelId": "m1"}))));
        assert!(calls.contains(&(
            "delete_model".into(),
            json!({"id": "m1", "confirmed": true})
        )));
        assert!(calls.contains(&(
            "set_device_manage".into(),
            json!({"id": "d1", "canManage": true})
        )));
    }

    #[test]
    fn json_output_has_one_shape() {
        let ok = json_ok(&json!({"a": 1}));
        assert_eq!(ok, json!({"ok": true, "result": {"a": 1}}));
        let bad = json_error(&err("not-running", "Nope.", Some("Do this.")));
        assert_eq!(
            bad,
            json!({"ok": false, "error": {"code": "not-running", "message": "Nope.", "fix": "Do this."}})
        );
    }

    #[test]
    fn server_sent_events_are_read_across_chunks() {
        let mut p = SseParser::default();
        assert!(p.push("event: onyx://chat\ndata: {\"delta\"").is_empty());
        let got = p.push(":\"Hi\"}\n\n: keep-alive\n\nevent: x\ndata: 1\n\n");
        assert_eq!(
            got[0],
            ("onyx://chat".to_string(), "{\"delta\":\"Hi\"}".to_string())
        );
        assert_eq!(got[1].0, "x");
    }

    #[tokio::test]
    async fn without_the_app_only_file_commands_work() {
        let dir = tempfile::tempdir().unwrap();
        let b = InProcess::new(dir.path().to_path_buf());
        // the device list works straight from the data folder
        let d = execute(&b, &Command::DevicesList, true).await.unwrap();
        assert_eq!(d.data, json!([]));
        let s = execute(&b, &Command::Status, false).await.unwrap();
        assert_eq!(s.text, "Onyx Studio isn't running.");
        // anything that needs the AI says so in plain words
        for c in [
            Command::Start,
            Command::Stop,
            Command::Pair,
            Command::UpdateCheck,
        ] {
            let e = execute(&b, &c, false).await.err().unwrap();
            assert_eq!(e.code, "not-running");
            assert!(e.fix.unwrap().contains("onyx-studio --server"));
        }
    }

    #[tokio::test]
    async fn without_reaching_the_app_the_device_list_is_not_changed_behind_its_back() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir
            .path()
            .join("config")
            .join("remote")
            .join("devices.json");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(
            &file,
            r#"{"devices":[{"id":"a","name":"Old phone","keyHash":"x","createdAt":1,"lastSeen":1}]}"#,
        )
        .unwrap();
        let b = InProcess::new(dir.path().to_path_buf());
        // a running host (here: its lock) keeps the list in memory: a removal on disk would not stop the device
        let running = onyx_core::servermode::InstanceLock::acquire(dir.path()).unwrap();
        for c in [
            Command::DevicesRemove { id: "a".into() },
            Command::DevicesManage {
                id: "a".into(),
                on: true,
            },
        ] {
            let e = execute(&b, &c, false).await.err().unwrap();
            assert_eq!(e.code, "running-unreachable");
        }
        let d = execute(&b, &Command::DevicesList, true).await.unwrap();
        assert_eq!(d.data[0]["id"], "a");
        assert_eq!(d.data[0]["canManage"], false);
        // with nothing running, the change is made on disk
        drop(running);
        execute(&b, &Command::DevicesRemove { id: "a".into() }, false)
            .await
            .unwrap();
        let d = execute(&b, &Command::DevicesList, true).await.unwrap();
        assert_eq!(d.data, json!([]));
        // and the lock was let go again
        assert!(onyx_core::servermode::InstanceLock::acquire(dir.path()).is_ok());
    }

    #[derive(Clone, Default)]
    struct Shared(std::sync::Arc<Mutex<Vec<u8>>>);
    impl std::io::Write for Shared {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    struct Talker;
    #[async_trait]
    impl Backend for Talker {
        async fn call(&self, _c: &str, _a: Value) -> ApiResult<Value> {
            Ok(Value::Null)
        }
        async fn follow(
            &self,
            on_event: &mut (dyn FnMut(String, Value) -> bool + Send),
        ) -> ApiResult<()> {
            for v in [
                json!({"chatId": "c1", "delta": "Hel"}),
                json!({"chatId": "other", "delta": "NO"}),
                json!({"chatId": "c1", "delta": "lo", "done": true}),
            ] {
                if !on_event("onyx://chat".into(), v) {
                    break;
                }
            }
            Ok(())
        }
        fn is_live(&self) -> bool {
            true
        }
    }

    #[tokio::test]
    async fn chat_streams_words_to_a_person_and_only_the_final_object_with_json() {
        let said = Shared::default();
        let mut show = chat_printer(false, said.clone());
        let answer = wait_for_chat(&Talker, "c1", &mut show).await.unwrap();
        assert_eq!(answer, "Hello");
        assert_eq!(
            String::from_utf8(said.0.lock().unwrap().clone()).unwrap(),
            "Hello"
        );

        let quiet = Shared::default();
        let mut show = chat_printer(true, quiet.clone());
        let answer = wait_for_chat(&Talker, "c1", &mut show).await.unwrap();
        assert_eq!(
            answer, "Hello",
            "the answer is still collected for the final object"
        );
        assert!(
            quiet.0.lock().unwrap().is_empty(),
            "no delta lines with --json"
        );
    }

    #[tokio::test]
    async fn listing_devices_with_nothing_running_does_not_create_a_certificate() {
        let dir = tempfile::tempdir().unwrap();
        let b = InProcess::new(dir.path().to_path_buf());
        let d = execute(&b, &Command::DevicesList, true).await.unwrap();
        assert_eq!(d.data, json!([]));
        assert!(!dir
            .path()
            .join("config")
            .join("remote")
            .join("cert.pem")
            .exists());
        assert!(!dir
            .path()
            .join("config")
            .join("remote")
            .join("key.pem")
            .exists());
    }

    #[tokio::test]
    async fn a_control_file_naming_a_program_that_is_gone_is_never_sent_the_token() {
        use onyx_core::remote::{Dispatcher, EventBus};
        struct Echo;
        #[async_trait]
        impl Dispatcher for Echo {
            async fn call(&self, c: &str, _a: Value) -> ApiResult<Value> {
                Ok(json!({"state": "stopped", "command": c}))
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let server = onyx_core::control::ControlServer::start(
            dir.path(),
            std::sync::Arc::new(Echo),
            EventBus::default(),
        )
        .await
        .unwrap();
        assert!(Live::connect(dir.path()).await.is_some());
        let info = onyx_core::control::read_info(dir.path()).unwrap();
        let file = onyx_core::control::control_dir(dir.path()).join("control.json");
        let stale = json!({"port": info.port, "pid": u32::MAX - 1});
        std::fs::write(&file, stale.to_string()).unwrap();
        assert_eq!(
            onyx_core::control::read_info(dir.path()).unwrap().pid,
            u32::MAX - 1
        );
        assert!(Live::connect(dir.path()).await.is_none());
        drop(server);
    }

    #[tokio::test]
    async fn the_live_channel_needs_the_token() {
        use onyx_core::remote::{Dispatcher, EventBus};
        struct Echo;
        #[async_trait]
        impl Dispatcher for Echo {
            async fn call(&self, c: &str, _a: Value) -> ApiResult<Value> {
                Ok(json!({"state": "stopped", "command": c}))
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let server = onyx_core::control::ControlServer::start(
            dir.path(),
            std::sync::Arc::new(Echo),
            EventBus::default(),
        )
        .await
        .unwrap();
        let live = Live::connect(dir.path())
            .await
            .expect("connects with the saved token");
        assert_eq!(
            execute(&live, &Command::Status, false).await.unwrap().data["appRunning"],
            true
        );
        // a wrong token is refused
        std::fs::write(
            onyx_core::control::control_dir(dir.path()).join("control.token"),
            "wrong",
        )
        .unwrap();
        assert!(Live::connect(dir.path()).await.is_none());
        drop(server);
        assert!(Live::connect(dir.path()).await.is_none());
    }
}
