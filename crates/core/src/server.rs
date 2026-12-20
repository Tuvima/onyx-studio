//! P8: runs the Basalt server as a child process, watches it, and keeps its log.

use crate::autoconfig::{generate_config, ConfigModel, ConfigRequest, ServerContext, Settings};
use crate::error::{OnyxError, Result};
use crate::hardware::HardwareReport;
use crate::paths::Locations;
use crate::plan::{no_window, FitBadge};
use crate::power::PowerSettings;
use crate::release::basalt_exe;
use crate::runtime::{get_install_status, runtime_env};
use crate::store::save_json;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::VecDeque;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};

/// Lines kept in memory for the log view.
pub const RING_LINES: usize = 500;
/// The log file moves aside at this size.
pub const LOG_MAX_BYTES: u64 = 10 * 1024 * 1024;
/// How long Basalt gets to stop on its own.
pub const STOP_GRACE: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(500);

/// Where the server is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ServerState {
    Stopped,
    Starting,
    Running,
    /// Started, but the model is unloaded or asleep (it wakes on the next request).
    Asleep,
    Crashed,
    /// Another Basalt (not started by us) already serves on the port.
    External,
}

/// What the screens show.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerStatus {
    pub state: ServerState,
    /// Loading progress, 0 to 100.
    pub percent: Option<f64>,
    pub model: Option<String>,
    pub port: Option<u16>,
    pub last_lines: Vec<String>,
    pub message: Option<String>,
}

impl ServerStatus {
    fn stopped() -> Self {
        ServerStatus {
            state: ServerState::Stopped,
            percent: None,
            model: None,
            port: None,
            last_lines: Vec::new(),
            message: None,
        }
    }
}

/// What `/health` says.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Health {
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub loaded: bool,
    #[serde(default)]
    pub loading: bool,
    #[serde(default)]
    pub percent: Option<f64>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub service: Option<String>,
}

/// Decides the state from a health answer.
pub fn state_from_health(
    h: &Health,
    ever_running: bool,
    lazy: bool,
    asleep: bool,
) -> (ServerState, Option<f64>) {
    if h.loading {
        return (ServerState::Starting, h.percent);
    }
    if h.loaded {
        return (
            if asleep {
                ServerState::Asleep
            } else {
                ServerState::Running
            },
            None,
        );
    }
    if ever_running || lazy {
        (ServerState::Asleep, None)
    } else {
        (ServerState::Starting, h.percent)
    }
}

/// Plain-English message for a server that stopped by itself.
pub fn crash_message(exit_code: Option<i32>) -> String {
    match exit_code {
        Some(78) => "Your AI couldn't start because it needs more memory than this PC has free right now. Close other apps that use a lot of memory, or pick a smaller model. In Settings, a shorter conversation length also helps.".into(),
        Some(c) => format!("Your AI stopped unexpectedly (code {c}). The last lines of its log are below."),
        None => "Your AI stopped unexpectedly. The last lines of its log are below.".into(),
    }
}

// ---------- log file ----------

struct LogSink {
    path: PathBuf,
    file: Option<std::fs::File>,
    size: u64,
    max: u64,
}

impl LogSink {
    fn open(path: PathBuf, max: u64) -> Self {
        if let Some(p) = path.parent() {
            let _ = std::fs::create_dir_all(p);
        }
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let mut s = LogSink {
            path,
            file: None,
            size,
            max,
        };
        s.reopen();
        s
    }

    fn reopen(&mut self) {
        if self.size >= self.max {
            self.file = None;
            let old = PathBuf::from(format!("{}.1", self.path.display()));
            let _ = std::fs::remove_file(&old);
            let _ = std::fs::rename(&self.path, &old);
            self.size = 0;
        }
        self.file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .ok();
    }

    fn write_line(&mut self, line: &str) {
        if self.size >= self.max {
            self.reopen();
        }
        if let Some(f) = self.file.as_mut() {
            if writeln!(f, "{line}").is_ok() {
                self.size += line.len() as u64 + 1;
            }
        }
    }
}

// ---------- manager ----------

type ChangeFn = Arc<dyn Fn(&ServerStatus) + Send + Sync>;

struct Inner {
    status: Mutex<ServerStatus>,
    lines: Mutex<VecDeque<String>>,
    pid: Mutex<Option<u32>>,
    stopping: AtomicBool,
    exited: tokio::sync::watch::Sender<bool>,
    on_change: ChangeFn,
    base_override: Mutex<Option<String>>,
    api_key: Mutex<Option<String>>,
    external_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// The models this manager's own Basalt was started with (main model path first, then the extra router models'
    /// paths sorted), so a repeat start of the same models leaves it running.
    own_models: Mutex<Option<Vec<String>>>,
    client: reqwest::Client,
    log_max: u64,
    /// Windows: the Job Object Basalt runs in, so it (and its engine) ends with Onyx Studio and never outlives it.
    #[cfg(windows)]
    job: Mutex<Option<crate::mcp::job::Job>>,
}

/// Starts, watches and stops the Basalt server. Cheap to clone.
#[derive(Clone)]
pub struct ServerManager {
    inner: Arc<Inner>,
}

/// What to start.
pub struct Launch {
    pub basalt_dir: PathBuf,
    pub app_dir: PathBuf,
    /// A Basalt config v2 document.
    pub config: Value,
    pub port: u16,
    /// Needed when sharing with other devices; handed to Basalt through a temporary key file.
    pub api_key: Option<String>,
    pub env: Vec<(String, String)>,
}

impl ServerManager {
    /// A manager; `on_change` is called whenever the status changes.
    pub fn new(on_change: impl Fn(&ServerStatus) + Send + Sync + 'static) -> Result<Self> {
        Ok(ServerManager {
            inner: Arc::new(Inner {
                status: Mutex::new(ServerStatus::stopped()),
                lines: Mutex::new(VecDeque::new()),
                pid: Mutex::new(None),
                stopping: AtomicBool::new(false),
                exited: tokio::sync::watch::channel(true).0,
                on_change: Arc::new(on_change),
                base_override: Mutex::new(None),
                api_key: Mutex::new(None),
                external_task: Mutex::new(None),
                own_models: Mutex::new(None),
                client: reqwest::Client::builder()
                    .timeout(Duration::from_secs(3))
                    .build()?,
                log_max: LOG_MAX_BYTES,
                #[cfg(windows)]
                job: Mutex::new(None),
            }),
        })
    }

    /// Talks to another address than `127.0.0.1:<port>` (tests).
    pub fn with_base_url(self, url: &str) -> Self {
        *self.inner.base_override.lock().unwrap() = Some(url.trim_end_matches('/').to_string());
        self
    }

    /// The current status, with the last lines of the log.
    pub fn status(&self) -> ServerStatus {
        let mut s = self.inner.status.lock().unwrap().clone();
        if matches!(s.state, ServerState::Crashed) {
            return s;
        }
        s.last_lines = self.log_tail(20);
        s
    }

    /// The last `n` log lines (at most 500).
    pub fn log_tail(&self, n: usize) -> Vec<String> {
        let l = self.inner.lines.lock().unwrap();
        l.iter().skip(l.len().saturating_sub(n)).cloned().collect()
    }

    fn base(&self, port: Option<u16>) -> String {
        if let Some(b) = self.inner.base_override.lock().unwrap().clone() {
            return b;
        }
        format!("http://127.0.0.1:{}", port.unwrap_or(8080))
    }

    fn current_base(&self) -> String {
        let port = self.inner.status.lock().unwrap().port;
        self.base(port)
    }

    fn set_status(&self, f: impl FnOnce(&mut ServerStatus)) {
        let snapshot = {
            let mut s = self.inner.status.lock().unwrap();
            let before = s.clone();
            f(&mut s);
            if *s == before {
                return;
            }
            s.clone()
        };
        (self.inner.on_change)(&snapshot);
    }

    fn push_line(&self, line: String) {
        let mut l = self.inner.lines.lock().unwrap();
        if l.len() >= RING_LINES {
            l.pop_front();
        }
        l.push_back(line);
    }

    async fn health(&self, base: &str) -> Option<Health> {
        let mut req = self.inner.client.get(format!("{base}/health"));
        if let Some(k) = self.inner.api_key.lock().unwrap().clone() {
            req = req.bearer_auth(k);
        }
        let resp = req.send().await.ok()?;
        resp.json::<Health>().await.ok()
    }

    async fn is_asleep(&self, base: &str) -> bool {
        let mut req = self.inner.client.get(format!("{base}/v1/models"));
        if let Some(k) = self.inner.api_key.lock().unwrap().clone() {
            req = req.bearer_auth(k);
        }
        let Ok(resp) = req.send().await else {
            return false;
        };
        let Ok(v) = resp.json::<Value>().await else {
            return false;
        };
        v["data"]
            .as_array()
            .is_some_and(|d| d.iter().any(|m| m["asleep"].as_bool() == Some(true)))
    }

    /// Starts Basalt (always a new process; use [`start_server`] to attach to a running one).
    pub async fn start(&self, launch: Launch) -> Result<()> {
        {
            let s = self.inner.status.lock().unwrap();
            if matches!(
                s.state,
                ServerState::Starting
                    | ServerState::Running
                    | ServerState::Asleep
                    | ServerState::External
            ) {
                return Ok(());
            }
        }
        let exe = launch.basalt_dir.join("bin").join(basalt_exe());
        if !exe.is_file() {
            return Err(OnyxError::Server(
                "Basalt isn't installed yet. Finish setup first.".into(),
            ));
        }
        let config_dir = launch.app_dir.join("config");
        let config_path = config_dir.join("basalt_config.json");
        save_json(&config_path, &launch.config)?;

        let mut key_file = None;
        if let Some(key) = &launch.api_key {
            let p = config_dir.join("basalt_api_key");
            write_private(&p, key)?;
            key_file = Some(p);
        }
        *self.inner.api_key.lock().unwrap() = launch.api_key.clone();

        let mut cmd = crate::proc::command(&exe);
        cmd.current_dir(&launch.basalt_dir)
            .arg("serve")
            .arg("--config")
            .arg(&config_path);
        if let Some(p) = &key_file {
            cmd.arg("--api-key-file").arg(p);
        }
        for (k, v) in &launch.env {
            cmd.env(k, v);
        }
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        cmd.process_group(0);
        no_window(&mut cmd);
        let mut child = match crate::proc::spawn(&mut cmd) {
            Ok(c) => c,
            Err(e) => {
                // Basalt never read the key, so don't leave it lying around.
                if let Some(p) = &key_file {
                    let _ = std::fs::remove_file(p);
                }
                return Err(OnyxError::Server(format!("Basalt could not start ({e}).")));
            }
        };
        let pid = child.id();
        *self.inner.pid.lock().unwrap() = pid;
        // An update (or a crash) that ends Onyx Studio ends Basalt too: a Basalt left running on its own was then
        // taken for one the person started, and couldn't answer (seen on a real PC after "Restart to update").
        #[cfg(windows)]
        {
            *self.inner.job.lock().unwrap() = crate::mcp::job::Job::new(&child);
        }
        self.inner.stopping.store(false, Ordering::SeqCst);
        self.inner.exited.send_replace(false);
        self.inner.lines.lock().unwrap().clear();

        let model = launch.config["models"][0]["alias"]
            .as_str()
            .map(String::from);
        let lazy = launch.config["server"]["lazy"].as_bool() == Some(true);
        self.set_status(|s| {
            *s = ServerStatus {
                state: ServerState::Starting,
                percent: None,
                model,
                port: Some(launch.port),
                last_lines: Vec::new(),
                message: None,
            };
        });

        let sink = Arc::new(Mutex::new(LogSink::open(
            launch.app_dir.join("logs").join("basalt.log"),
            self.inner.log_max,
        )));
        let mut readers = Vec::new();
        if let Some(out) = child.stdout.take() {
            readers.push(tokio::spawn(read_lines(self.clone(), out, sink.clone())));
        }
        if let Some(err) = child.stderr.take() {
            readers.push(tokio::spawn(read_lines(self.clone(), err, sink.clone())));
        }

        let me = self.clone();
        let port = launch.port;
        tokio::spawn(async move {
            let mut ever_running = false;
            let mut tick = 0u32;
            let exit = loop {
                tokio::select! {
                    status = child.wait() => break status.ok(),
                    _ = tokio::time::sleep(POLL) => {
                        tick += 1;
                        let base = me.base(Some(port));
                        if let Some(h) = me.health(&base).await {
                            let asleep = h.loaded && !h.loading && tick.is_multiple_of(4) && me.is_asleep(&base).await;
                            let (state, pct) = state_from_health(&h, ever_running, lazy, asleep);
                            // Any answer means Basalt is up and has read the key file.
                            if let Some(p) = &key_file { let _ = std::fs::remove_file(p); }
                            if matches!(state, ServerState::Running) {
                                ever_running = true;
                            }
                            me.set_status(|s| {
                                if matches!(s.state, ServerState::Starting | ServerState::Running | ServerState::Asleep) {
                                    s.state = state;
                                    s.percent = pct;
                                }
                            });
                        }
                    }
                }
            };
            for r in readers {
                let _ = tokio::time::timeout(Duration::from_secs(2), r).await;
            }
            if let Some(p) = &key_file {
                let _ = std::fs::remove_file(p);
            }
            *me.inner.pid.lock().unwrap() = None;
            #[cfg(windows)]
            {
                me.inner.job.lock().unwrap().take();
            }
            let code = exit.and_then(|s| s.code());
            if me.inner.stopping.load(Ordering::SeqCst) {
                me.set_status(|s| {
                    *s = ServerStatus {
                        last_lines: Vec::new(),
                        ..ServerStatus::stopped()
                    }
                });
            } else {
                let tail = me.log_tail(20);
                me.set_status(|s| {
                    s.state = ServerState::Crashed;
                    s.percent = None;
                    s.last_lines = tail;
                    s.message = Some(crash_message(code));
                });
            }
            me.inner.exited.send_replace(true);
        });
        Ok(())
    }

    /// Attaches to a Basalt that is already serving on `port`.
    pub fn attach_external(&self, port: u16, model: Option<String>) {
        self.set_status(|s| {
            *s = ServerStatus {
                state: ServerState::External,
                percent: None,
                model,
                port: Some(port),
                last_lines: Vec::new(),
                message: Some(
                    "Another copy of Basalt is already running. Onyx Studio is using it.".into(),
                ),
            }
        });
        let me = self.clone();
        let task = tokio::spawn(async move {
            let mut misses = 0;
            loop {
                tokio::time::sleep(Duration::from_secs(2)).await;
                let base = me.current_base();
                match me.health(&base).await {
                    Some(h) if h.service.as_deref() == Some("basalt") || h.loaded => misses = 0,
                    _ => misses += 1,
                }
                if misses >= 3 {
                    me.set_status(|s| *s = ServerStatus::stopped());
                    break;
                }
            }
        });
        if let Some(old) = self.inner.external_task.lock().unwrap().replace(task) {
            old.abort();
        }
    }

    /// Stops the server: politely first, then by force after ten seconds. A Basalt we only attached to is left running.
    pub async fn stop_server(&self) -> Result<()> {
        if let Some(t) = self.inner.external_task.lock().unwrap().take() {
            t.abort();
        }
        let external = self.inner.status.lock().unwrap().state == ServerState::External;
        if external {
            self.set_status(|s| *s = ServerStatus::stopped());
            return Ok(());
        }
        let Some(pid) = *self.inner.pid.lock().unwrap() else {
            self.set_status(|s| {
                if s.state != ServerState::Stopped {
                    *s = ServerStatus::stopped();
                }
            });
            return Ok(());
        };
        self.inner.stopping.store(true, Ordering::SeqCst);
        terminate_gracefully(pid).await;
        let mut rx = self.inner.exited.subscribe();
        if tokio::time::timeout(STOP_GRACE, rx.wait_for(|e| *e))
            .await
            .is_err()
        {
            kill_hard(pid).await;
            let _ = tokio::time::timeout(Duration::from_secs(5), rx.wait_for(|e| *e)).await;
        }
        Ok(())
    }

    async fn control(&self, path: &str) -> Result<()> {
        let mut req = self
            .inner
            .client
            .post(format!("{}{path}", self.current_base()));
        if let Some(k) = self.inner.api_key.lock().unwrap().clone() {
            req = req.bearer_auth(k);
        }
        let resp = req
            .send()
            .await
            .map_err(|_| OnyxError::Server("The AI isn't running.".into()))?;
        if !resp.status().is_success() {
            return Err(OnyxError::Server(format!(
                "Basalt said no ({}). Try again in a moment.",
                resp.status().as_u16()
            )));
        }
        Ok(())
    }

    /// Frees the model's memory (`POST /v1/unload`).
    pub async fn unload(&self) -> Result<()> {
        self.control("/v1/unload").await?;
        self.set_status(|s| {
            if s.state == ServerState::Running {
                s.state = ServerState::Asleep;
            }
        });
        Ok(())
    }

    /// Loads the model again (`POST /v1/load`).
    pub async fn load(&self) -> Result<()> {
        self.control("/v1/load").await
    }
}

async fn read_lines(mgr: ServerManager, stream: impl AsyncRead + Unpin, sink: Arc<Mutex<LogSink>>) {
    let mut reader = BufReader::new(stream);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let line = String::from_utf8_lossy(&buf)
                    .trim_end_matches(['\r', '\n'])
                    .to_string();
                sink.lock().unwrap().write_line(&line);
                mgr.push_line(line);
            }
        }
    }
}

fn write_private(path: &Path, text: &str) -> Result<()> {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // An old file (maybe with looser permissions) is removed first, so 0600 always applies.
        let _ = std::fs::remove_file(path);
        let mut f = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(path)?;
        f.write_all(text.as_bytes())?;
    }
    #[cfg(not(unix))]
    {
        let _ = std::fs::remove_file(path);
        std::fs::write(path, text)?;
    }
    Ok(())
}

#[cfg(unix)]
async fn terminate_gracefully(pid: u32) {
    // SAFETY: sending a signal to a process id we started.
    unsafe {
        libc::kill(pid as i32, libc::SIGTERM);
    }
}

#[cfg(unix)]
async fn kill_hard(pid: u32) {
    // SAFETY: as above; the negative id signals the whole process group we created at start.
    unsafe {
        libc::kill(-(pid as i32), libc::SIGKILL);
        libc::kill(pid as i32, libc::SIGKILL);
    }
}

#[cfg(windows)]
async fn terminate_gracefully(pid: u32) {
    let mut c = crate::proc::command("taskkill");
    c.args(["/PID", &pid.to_string(), "/T"])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    no_window(&mut c);
    let _ = crate::proc::status(&mut c).await;
}

#[cfg(windows)]
async fn kill_hard(pid: u32) {
    let mut c = crate::proc::command("taskkill");
    c.args(["/PID", &pid.to_string(), "/T", "/F"])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    no_window(&mut c);
    let _ = crate::proc::status(&mut c).await;
}

// ---------- choosing a port ----------

/// Where to run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortChoice {
    /// A free port to start on.
    Free(u16),
    /// A Basalt already serves here.
    Basalt(u16),
}

/// Whether something already listens on this port on this computer.
pub fn port_is_free(port: u16) -> bool {
    std::net::TcpListener::bind(("127.0.0.1", port)).is_ok()
}

/// Whether the address answers `/health` like Basalt.
pub async fn serves_basalt(base: &str) -> bool {
    let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_secs(2))
        .build()
    else {
        return false;
    };
    let Ok(resp) = client.get(format!("{base}/health")).send().await else {
        return false;
    };
    resp.json::<Health>()
        .await
        .is_ok_and(|h| h.service.as_deref() == Some("basalt"))
}

/// The first free port from `first`; if `first` itself already serves Basalt, attach to that one.
pub async fn pick_port(first: u16) -> Result<PortChoice> {
    if port_is_free(first) {
        return Ok(PortChoice::Free(first));
    }
    if serves_basalt(&format!("http://127.0.0.1:{first}")).await {
        return Ok(PortChoice::Basalt(first));
    }
    (first.saturating_add(1)..first.saturating_add(100))
        .find(|p| port_is_free(*p))
        .map(PortChoice::Free)
        .ok_or_else(|| OnyxError::Server("No free network port was found on this PC.".into()))
}

// ---------- the whole start ----------

/// Everything `start_server` needs.
pub struct StartParams<'a> {
    pub locations: &'a Locations,
    pub model: ConfigModel,
    pub hardware: &'a HardwareReport,
    pub settings: &'a Settings,
    pub power: &'a PowerSettings,
    pub share_with_devices: bool,
    pub started_by_os: bool,
    pub api_key: Option<String>,
    pub first_port: u16,
    /// P39: the other models kept ready beside `model` (empty = the usual single model), with their display names.
    pub extra_models: Vec<(ConfigModel, String)>,
    /// P39: the name `model` is shown under (only used with `extra_models`).
    pub model_name: String,
    /// Whether a Basalt left over from an earlier run of this app (same config file) may be ended and replaced:
    /// only for the copy that holds the data folder's host lock.
    pub replace_leftovers: bool,
}

/// Ends Basalt processes that run with `config_path` (Onyx Studio's own config file) and that this run of Onyx
/// Studio did not start: leftovers from an earlier run. Returns how many were ended. A Basalt the person started
/// themselves uses another config (or none) and is never touched.
/// Which models a start asks for: the main model's path, then the extra router models' paths (sorted, so the order
/// screens list them in doesn't matter).
fn model_set(main: &ConfigModel, extra: &[(ConfigModel, String)]) -> Vec<String> {
    let mut extras: Vec<String> = extra.iter().map(|(m, _)| m.path.clone()).collect();
    extras.sort();
    let mut set = vec![main.path.clone()];
    set.extend(extras);
    set
}

/// The parts of a start request, beside the models, that change the config Basalt is started with: the model
/// settings, the power settings and whether paired devices use it (a sharing key).
fn start_fingerprint(p: &StartParams<'_>) -> String {
    fingerprint(p.settings, p.power, p.api_key.is_some(), p.share_with_devices)
}

fn fingerprint(settings: &Settings, power: &PowerSettings, key: bool, share: bool) -> String {
    format!(
        "settings={}|power={}|key={key}|share={share}",
        // Trusted link sites don't reach Basalt, so they never force a reload.
        serde_json::to_string(&Settings { trusted_link_sites: Vec::new(), ..settings.clone() }).unwrap_or_default(),
        serde_json::to_string(power).unwrap_or_default(),
    )
}

/// Before a start: when this manager's own Basalt is already starting, running or asleep with exactly the `wanted`
/// models, it is left alone and `true` is returned (several screens asking for the same model must not restart it).
/// Otherwise the Basalt this manager started is stopped (politely first), so a new start never attaches to it as if
/// someone else had started it, nor ends it as a leftover. Does nothing for an attached external Basalt (no pid).
async fn stop_own_first(mgr: &ServerManager, wanted: &[String]) -> Result<bool> {
    let own = mgr.inner.pid.lock().unwrap().is_some();
    if !own {
        return Ok(false);
    }
    let state = mgr.inner.status.lock().unwrap().state;
    let same = mgr.inner.own_models.lock().unwrap().as_deref() == Some(wanted);
    if same
        && matches!(
            state,
            ServerState::Starting | ServerState::Running | ServerState::Asleep
        )
    {
        return Ok(true);
    }
    mgr.stop_server().await?;
    *mgr.inner.own_models.lock().unwrap() = None;
    Ok(false)
}

/// A process is a leftover when it is a Basalt using Onyx's config file and is neither this app nor the Basalt this
/// run started itself.
fn is_leftover(pid: u32, me: u32, own: Option<u32>, cmd: &[std::ffi::OsString], config_path: &Path) -> bool {
    pid != me && Some(pid) != own && runs_with_config(cmd, config_path)
}

pub fn stop_leftovers(config_path: &Path, own: Option<u32>) -> usize {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let Ok(mut sys) = System::new() else {
        return 0;
    };
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always),
    );
    let me = std::process::id();
    let mut n = 0;
    for (pid, p) in sys.processes() {
        if is_leftover(pid.as_u32(), me, own, p.cmd(), config_path) {
            p.kill();
            n += 1;
        }
    }
    n
}

/// Whether a command line is `basalt … serve --config <config_path>` (compared without letter case on Windows).
fn runs_with_config(cmd: &[std::ffi::OsString], config_path: &Path) -> bool {
    let want = config_path.to_string_lossy().replace('\\', "/");
    let same = |a: &str| {
        let a = a.replace('\\', "/");
        if cfg!(windows) {
            a.eq_ignore_ascii_case(&want)
        } else {
            a == want
        }
    };
    let args: Vec<String> = cmd.iter().map(|a| a.to_string_lossy().into_owned()).collect();
    let is_basalt = args.first().is_some_and(|a| {
        let name = a.replace('\\', "/").rsplit('/').next().unwrap_or("").to_ascii_lowercase();
        name == "basalt" || name == "basalt.exe"
    });
    is_basalt
        && args.windows(2).any(|w| w[0] == "--config" && same(&w[1]))
}

/// Plans the memory, writes the config and starts Basalt, or attaches to one that already runs on the first port.
pub async fn start_server(mgr: &ServerManager, p: StartParams<'_>) -> Result<ServerStatus> {
    let install = get_install_status(&p.locations.basalt);
    let basalt_dir = install.path.ok_or_else(|| {
        OnyxError::Server("Basalt isn't installed yet. Finish setup first.".into())
    })?;
    // A repeat start of the models this run's own Basalt already has keeps it as it is. Otherwise this run's own
    // Basalt (switching models, for example) is stopped politely first: it is never a "leftover" and never attached
    // to as if someone else had started it.
    // The settings that shape Basalt's config count too: a start after "Load settings…" changed the conversation
    // length (say) must reload, while a repeat of the same request must not.
    let mut wanted = model_set(&p.model, &p.extra_models);
    wanted.push(start_fingerprint(&p));
    if stop_own_first(mgr, &wanted).await? {
        return Ok(mgr.status());
    }
    let mut choice = pick_port(p.first_port).await?;
    if let (PortChoice::Basalt(port), true) = (choice, p.replace_leftovers) {
        // A Basalt that Onyx Studio itself started earlier (it runs with Onyx's own config file) and that outlived
        // it is a leftover, not the person's own: it is replaced, never attached to.
        let config_path = p.locations.app.join("config").join("basalt_config.json");
        let own = *mgr.inner.pid.lock().unwrap();
        if stop_leftovers(&config_path, own) > 0 {
            for _ in 0..40 {
                if port_is_free(port) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            choice = pick_port(p.first_port).await?;
        }
    }
    let port = match choice {
        PortChoice::Basalt(port) => {
            mgr.attach_external(port, None);
            return Ok(mgr.status());
        }
        PortChoice::Free(port) => port,
    };
    if p.share_with_devices && p.api_key.is_none() {
        return Err(OnyxError::Server(
            "Sharing with other devices needs a key. Pair a device first.".into(),
        ));
    }
    let env = runtime_env(&basalt_dir);
    let server = ServerContext {
        port,
        share_with_devices: p.share_with_devices,
        started_by_os: p.started_by_os,
    };
    let req = ConfigRequest {
        basalt_dir: &basalt_dir,
        env: &env,
        model: &p.model,
        hardware: p.hardware,
        settings: p.settings,
        power: p.power,
        server: &server,
    };
    let (config, fit) = if p.extra_models.is_empty() {
        generate_config(&req).await?
    } else {
        let (config, fit, verdict) =
            crate::router::generate_router_config(&req, &p.model_name, &p.extra_models).await?;
        let _ = crate::router::remember_plan(&p.locations.app, &verdict);
        (config, fit)
    };
    if fit.badge == FitBadge::WontRun {
        return Err(OnyxError::Server(format!("This model won't run on your PC with these settings. {} Close other apps that use a lot of memory, or pick a smaller model. In Settings, a shorter conversation length also helps.", fit.why)));
    }
    mgr.start(Launch {
        basalt_dir,
        app_dir: p.locations.app.clone(),
        config,
        port,
        api_key: p.api_key,
        env,
    })
    .await?;
    *mgr.inner.own_models.lock().unwrap() = Some(wanted);
    Ok(mgr.status())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const HEALTH: &str = include_str!("../../../docs/reference/fixtures/basalt-health.json");

    #[test]
    fn only_basalt_started_with_onyxs_own_config_counts_as_a_leftover() {
        let cfg = Path::new("/data/config/basalt_config.json");
        let cmd = |a: &[&str]| a.iter().map(std::ffi::OsString::from).collect::<Vec<_>>();
        assert!(runs_with_config(&cmd(&["/b/bin/basalt", "serve", "--config", "/data/config/basalt_config.json"]), cfg));
        // The person's own Basalt (their own config or a model on the command line) is left alone.
        assert!(!runs_with_config(&cmd(&["/b/bin/basalt", "serve", "--config", "/home/me/my.json"]), cfg));
        assert!(!runs_with_config(&cmd(&["/b/bin/basalt", "--model", "/m.basalt", "--serve"]), cfg));
        // Another program that mentions the file is not Basalt.
        assert!(!runs_with_config(&cmd(&["/usr/bin/vim", "--config", "/data/config/basalt_config.json"]), cfg));
        // The Basalt this run started (and this app itself) are never leftovers.
        let b = cmd(&["/b/bin/basalt", "serve", "--config", "/data/config/basalt_config.json"]);
        assert!(is_leftover(42, 7, Some(9), &b, cfg));
        assert!(!is_leftover(42, 7, Some(42), &b, cfg));
        assert!(!is_leftover(7, 7, None, &b, cfg));
    }

    #[test]
    fn a_settings_change_makes_a_same_model_start_reload() {
        let (s, pw) = (Settings::default(), PowerSettings::default());
        let base = fingerprint(&s, &pw, false, false);
        assert_eq!(base, fingerprint(&s.clone(), &pw.clone(), false, false));
        let mut longer = s.clone();
        longer.advanced.insert("ctx".into(), serde_json::json!(65536));
        assert_ne!(base, fingerprint(&longer, &pw, false, false));
        assert_ne!(base, fingerprint(&s, &pw, true, false), "a sharing key changes the start");
        let mut trusted = s.clone();
        trusted.trusted_link_sites.push("example.com".into());
        assert_eq!(base, fingerprint(&trusted, &pw, false, false), "trusted sites don't reach Basalt");
    }

    fn fake_basalt(dir: &Path, script: &str) {
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        let exe = dir.join("bin").join(basalt_exe());
        std::fs::write(&exe, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn launch(dir: &Path, port: u16) -> Launch {
        Launch {
            basalt_dir: dir.join("basalt"),
            app_dir: dir.join("app"),
            config: serde_json::json!({"version": 2, "models": [{"model": "/m.basalt", "alias": "qwen4"}], "server": {"port": port}}),
            port,
            api_key: None,
            env: vec![],
        }
    }

    async fn wait_for(mgr: &ServerManager, want: ServerState) -> ServerStatus {
        for _ in 0..100 {
            let s = mgr.status();
            if s.state == want {
                return s;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("never reached {want:?}; status {:?}", mgr.status());
    }

    async fn health_server(body: &str) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/health"))
            .respond_with(ResponseTemplate::new(200).set_body_string(body))
            .mount(&server)
            .await;
        server
    }

    #[test]
    fn health_maps_to_states() {
        let loading = Health {
            loading: true,
            percent: Some(42.0),
            ..Default::default()
        };
        assert_eq!(
            state_from_health(&loading, false, false, false),
            (ServerState::Starting, Some(42.0))
        );
        let ready = Health {
            loaded: true,
            ..Default::default()
        };
        assert_eq!(
            state_from_health(&ready, false, false, false).0,
            ServerState::Running
        );
        assert_eq!(
            state_from_health(&ready, true, false, true).0,
            ServerState::Asleep
        );
        let unloaded = Health::default();
        assert_eq!(
            state_from_health(&unloaded, false, false, false).0,
            ServerState::Starting
        );
        assert_eq!(
            state_from_health(&unloaded, true, false, false).0,
            ServerState::Asleep
        );
        assert_eq!(
            state_from_health(&unloaded, false, true, false).0,
            ServerState::Asleep
        );
        assert!(crash_message(Some(78)).contains("memory"));
        assert!(crash_message(Some(1)).contains("code 1"));
    }

    #[tokio::test]
    async fn starts_logs_and_stops() {
        let dir = tempfile::tempdir().unwrap();
        fake_basalt(
            &dir.path().join("basalt"),
            "echo \"[server] hello\"\necho \"warn: something\" >&2\nexec sleep 60",
        );
        let health = health_server(HEALTH).await;
        let changes = Arc::new(Mutex::new(Vec::new()));
        let c2 = changes.clone();
        let mgr = ServerManager::new(move |s| c2.lock().unwrap().push(s.state))
            .unwrap()
            .with_base_url(&health.uri());
        mgr.start(launch(dir.path(), 18080)).await.unwrap();
        let running = wait_for(&mgr, ServerState::Running).await;
        assert_eq!(running.model.as_deref(), Some("qwen4"));
        assert_eq!(running.port, Some(18080));
        assert!(running.last_lines.iter().any(|l| l == "[server] hello"));
        assert!(running.last_lines.iter().any(|l| l == "warn: something"));
        let log = std::fs::read_to_string(dir.path().join("app/logs/basalt.log")).unwrap();
        assert!(log.contains("[server] hello") && log.contains("warn: something"));
        let cfg: Value = serde_json::from_slice(
            &std::fs::read(dir.path().join("app/config/basalt_config.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(cfg["version"], 2);
        // A second start while running changes nothing.
        mgr.start(launch(dir.path(), 18080)).await.unwrap();

        let pid = mgr.inner.pid.lock().unwrap().unwrap();
        mgr.stop_server().await.unwrap();
        assert_eq!(mgr.status().state, ServerState::Stopped);
        // SAFETY: probing whether the stopped process still exists.
        let alive = unsafe { libc::kill(pid as i32, 0) } == 0;
        assert!(!alive, "process {pid} should be gone");
        let seen = changes.lock().unwrap().clone();
        assert!(seen.contains(&ServerState::Starting) && seen.contains(&ServerState::Running));
    }

    #[tokio::test]
    async fn a_new_start_stops_this_runs_own_basalt_first() {
        let dir = tempfile::tempdir().unwrap();
        fake_basalt(&dir.path().join("basalt"), "exec sleep 60");
        let health = health_server(HEALTH).await;
        let mgr = ServerManager::new(|_| {}).unwrap().with_base_url(&health.uri());
        mgr.start(launch(dir.path(), 18081)).await.unwrap();
        wait_for(&mgr, ServerState::Running).await;
        *mgr.inner.own_models.lock().unwrap() = Some(vec!["/m/qwen4.basalt".into()]);
        let pid = mgr.inner.pid.lock().unwrap().unwrap();
        // Another model is asked for: this run's own Basalt is stopped first.
        let kept = stop_own_first(&mgr, &["/m/other.basalt".to_string()]).await.unwrap();
        assert!(!kept);
        assert_eq!(mgr.status().state, ServerState::Stopped);
        // SAFETY: probing whether the stopped process still exists.
        assert!(unsafe { libc::kill(pid as i32, 0) } != 0, "process {pid} should be gone");
        // Nothing of ours running: nothing to stop.
        assert!(!stop_own_first(&mgr, &["/m/other.basalt".to_string()]).await.unwrap());
        assert_eq!(mgr.status().state, ServerState::Stopped);
    }

    #[tokio::test]
    async fn a_start_of_the_same_models_leaves_this_runs_own_basalt_running() {
        let dir = tempfile::tempdir().unwrap();
        fake_basalt(&dir.path().join("basalt"), "exec sleep 60");
        let health = health_server(HEALTH).await;
        let mgr = ServerManager::new(|_| {}).unwrap().with_base_url(&health.uri());
        mgr.start(launch(dir.path(), 18084)).await.unwrap();
        wait_for(&mgr, ServerState::Running).await;
        let model = |p: &str| ConfigModel { path: p.into(), id: "x".into(), max_context: 0, reads_images: false };
        let extra = vec![(model("/m/b.basalt"), "B".to_string()), (model("/m/a.basalt"), "A".to_string())];
        *mgr.inner.own_models.lock().unwrap() = Some(model_set(&model("/m/main.basalt"), &extra));
        let pid = mgr.inner.pid.lock().unwrap().unwrap();
        // The same models, with the extra ones listed in another order: nothing is stopped or restarted.
        let reversed: Vec<_> = extra.iter().rev().cloned().collect();
        let kept = stop_own_first(&mgr, &model_set(&model("/m/main.basalt"), &reversed)).await.unwrap();
        assert!(kept);
        assert_eq!(mgr.status().state, ServerState::Running);
        assert_eq!(*mgr.inner.pid.lock().unwrap(), Some(pid));
        // SAFETY: probing whether the process still exists.
        assert!(unsafe { libc::kill(pid as i32, 0) } == 0, "process {pid} should still run");
        // A different set of extra models does restart.
        let kept = stop_own_first(&mgr, &model_set(&model("/m/main.basalt"), &extra[..1])).await.unwrap();
        assert!(!kept);
        assert_eq!(mgr.status().state, ServerState::Stopped);
    }

    #[tokio::test]
    async fn a_crash_shows_the_last_lines_and_a_plain_message() {
        let dir = tempfile::tempdir().unwrap();
        fake_basalt(
            &dir.path().join("basalt"),
            "i=1; while [ $i -le 30 ]; do echo \"line $i\"; i=$((i+1)); done\nexit 78",
        );
        let mgr = ServerManager::new(|_| {})
            .unwrap()
            .with_base_url("http://127.0.0.1:1");
        mgr.start(launch(dir.path(), 18081)).await.unwrap();
        let s = wait_for(&mgr, ServerState::Crashed).await;
        assert_eq!(s.last_lines.len(), 20);
        assert_eq!(s.last_lines.last().unwrap(), "line 30");
        assert!(s.message.unwrap().contains("more memory"));
        // After a crash it can be started again.
        fake_basalt(&dir.path().join("basalt"), "exec sleep 60");
        mgr.start(launch(dir.path(), 18081)).await.unwrap();
        assert_eq!(mgr.status().state, ServerState::Starting);
        mgr.stop_server().await.unwrap();
        assert_eq!(mgr.status().state, ServerState::Stopped);
    }

    #[tokio::test]
    async fn a_stubborn_server_is_killed_after_the_grace_period() {
        let dir = tempfile::tempdir().unwrap();
        // Ignores SIGTERM.
        fake_basalt(
            &dir.path().join("basalt"),
            "trap '' TERM\nwhile true; do sleep 1; done",
        );
        let mgr = ServerManager::new(|_| {})
            .unwrap()
            .with_base_url("http://127.0.0.1:1");
        mgr.start(launch(dir.path(), 18082)).await.unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        let started = std::time::Instant::now();
        mgr.stop_server().await.unwrap();
        assert!(
            started.elapsed() >= Duration::from_secs(9),
            "should have waited the grace period"
        );
        assert_eq!(mgr.status().state, ServerState::Stopped);
    }

    #[tokio::test]
    async fn a_missing_install_is_a_plain_error() {
        let dir = tempfile::tempdir().unwrap();
        let mgr = ServerManager::new(|_| {}).unwrap();
        let e = mgr.start(launch(dir.path(), 18083)).await.unwrap_err();
        assert!(e.message().contains("isn't installed"));
    }

    #[tokio::test]
    async fn attaches_to_a_basalt_that_is_already_running() {
        let server = health_server(HEALTH).await;
        let port = server.address().port();
        assert_eq!(pick_port(port).await.unwrap(), PortChoice::Basalt(port));
        let mgr = ServerManager::new(|_| {})
            .unwrap()
            .with_base_url(&server.uri());
        mgr.attach_external(port, Some("qwen4".into()));
        let s = mgr.status();
        assert_eq!((s.state, s.port), (ServerState::External, Some(port)));
        mgr.stop_server().await.unwrap();
        assert_eq!(mgr.status().state, ServerState::Stopped);
    }

    #[tokio::test]
    async fn skips_ports_used_by_other_programs() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let busy = listener.local_addr().unwrap().port();
        match pick_port(busy).await.unwrap() {
            PortChoice::Free(p) => assert!(p > busy),
            other => panic!("{other:?}"),
        }
        assert!(port_is_free({
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let p = l.local_addr().unwrap().port();
            drop(l);
            p
        }));
    }

    #[tokio::test]
    async fn unload_and_load_call_basalt() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/unload"))
            .respond_with(ResponseTemplate::new(200))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/v1/load"))
            .respond_with(ResponseTemplate::new(503))
            .mount(&server)
            .await;
        let mgr = ServerManager::new(|_| {})
            .unwrap()
            .with_base_url(&server.uri());
        mgr.unload().await.unwrap();
        assert!(mgr.load().await.is_err());
    }

    #[test]
    fn the_log_file_rotates() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("logs/basalt.log");
        let mut sink = LogSink::open(p.clone(), 100);
        for i in 0..30 {
            sink.write_line(&format!("line number {i:02}"));
        }
        assert!(p.exists());
        assert!(dir.path().join("logs/basalt.log.1").exists());
        assert!(std::fs::metadata(&p).unwrap().len() <= 200);
    }

    #[tokio::test]
    async fn the_ring_buffer_keeps_500_lines() {
        let mgr = ServerManager::new(|_| {}).unwrap();
        for i in 0..650 {
            mgr.push_line(format!("l{i}"));
        }
        assert_eq!(mgr.inner.lines.lock().unwrap().len(), RING_LINES);
        assert_eq!(mgr.log_tail(1), vec!["l649".to_string()]);
    }

    #[tokio::test]
    async fn the_api_key_goes_through_a_private_file_that_is_removed() {
        let dir = tempfile::tempdir().unwrap();
        fake_basalt(
            &dir.path().join("basalt"),
            "echo \"args: $@\"\nexec sleep 60",
        );
        let health = health_server(HEALTH).await;
        let mgr = ServerManager::new(|_| {})
            .unwrap()
            .with_base_url(&health.uri());
        let mut l = launch(dir.path(), 18084);
        l.api_key = Some("secret-key".into());
        mgr.start(l).await.unwrap();
        wait_for(&mgr, ServerState::Running).await;
        let lines = mgr.log_tail(5);
        assert!(lines.iter().any(|l| l.contains("--api-key-file")));
        assert!(!lines.iter().any(|l| l.contains("secret-key")));
        assert!(!dir.path().join("app/config/basalt_api_key").exists());
        mgr.stop_server().await.unwrap();
    }

    #[tokio::test]
    async fn l6_key_file_is_removed_on_the_first_health_answer_of_any_state() {
        let dir = tempfile::tempdir().unwrap();
        fake_basalt(&dir.path().join("basalt"), "exec sleep 60");
        // Basalt answers, but is still loading: never reaches Running.
        let health = health_server(r#"{"status":"loading","loading":true,"percent":10}"#).await;
        let mgr = ServerManager::new(|_| {})
            .unwrap()
            .with_base_url(&health.uri());
        let mut l = launch(dir.path(), 18085);
        l.api_key = Some("secret-key".into());
        mgr.start(l).await.unwrap();
        let key = dir.path().join("app/config/basalt_api_key");
        for _ in 0..50 {
            if !key.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(!key.exists(), "key file still there");
        assert_eq!(mgr.status().state, ServerState::Starting);
        mgr.stop_server().await.unwrap();
    }

    #[tokio::test]
    async fn l6_key_file_is_removed_when_spawning_fails() {
        let dir = tempfile::tempdir().unwrap();
        fake_basalt(&dir.path().join("basalt"), "exit 0");
        let exe = dir.path().join("basalt/bin").join(basalt_exe());
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o644)).unwrap();
        let mgr = ServerManager::new(|_| {}).unwrap();
        let mut l = launch(dir.path(), 18086);
        l.api_key = Some("secret-key".into());
        assert!(mgr.start(l).await.is_err());
        assert!(!dir.path().join("app/config/basalt_api_key").exists());
    }

    #[test]
    fn l6_an_existing_key_file_gets_private_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("key");
        std::fs::write(&p, "old").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
        write_private(&p, "new").unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "new");
        assert_eq!(
            std::fs::metadata(&p).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}
