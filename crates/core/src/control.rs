//! The local control channel: how the `onyx` command talks to the Onyx Studio that is running on this PC.
//!
//! It is plain HTTP on `127.0.0.1` only (a random free port, never an address other computers can reach), and
//! every request must carry the owner's secret token. The token is made fresh each time Onyx Studio starts and is
//! kept in `<app>/config/control/` with owner-only permissions (0600 on Linux and Mac; on Windows the file sits in
//! the user's own profile, which only that user and administrators can read). The folder also holds
//! `control.json` (the port) so the command knows where to knock. Nothing here is reachable without the token.
//!
//! The owner's commands are the same ones the screens use, answered by the same `Dispatcher` as the remote API,
//! but without the "Can manage this PC" check: this is the owner on their own PC.

use crate::error::{ApiError, OnyxError, Result};
use crate::remote::{Dispatcher, EventBus};
use axum::extract::{Path as AxPath, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

const TOKEN_FILE: &str = "control.token";
const INFO_FILE: &str = "control.json";

/// Where the control files live.
pub fn control_dir(app: &Path) -> PathBuf {
    app.join("config").join("control")
}

/// What the `onyx` command reads to find the running app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlInfo {
    pub port: u16,
    pub pid: u32,
}

/// Makes the control folder, readable only by its owner (0700 on Unix; on Windows it inherits the data folder's
/// permissions).
fn make_private_dir(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Writes a file only its owner can read (0600 on Unix), all at once: the contents go to a new private file that
/// then replaces the old one, so there is never a moment when the new secret sits in a file somebody else could
/// read, and a program still holding the old file open never sees the new contents.
pub fn write_private(path: &Path, contents: &[u8]) -> Result<()> {
    use std::io::Write;
    let parent = path
        .parent()
        .ok_or_else(|| OnyxError::Invalid("That file has no folder.".into()))?;
    make_private_dir(parent)?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut salt = [0u8; 8];
    {
        use rand::Rng;
        rand::rng().fill_bytes(&mut salt);
    }
    let tmp = parent.join(format!(".{name}.{}.tmp", hex::encode(salt)));
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let written = (|| -> Result<()> {
        let mut f = opts.open(&tmp)?;
        f.write_all(contents)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)?;
        Ok(())
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

/// Makes a new secret token and saves it (owner-only). Called each time the app starts.
pub fn create_token(app: &Path) -> Result<String> {
    use rand::Rng;
    let mut b = [0u8; 32];
    rand::rng().fill_bytes(&mut b);
    let token = hex::encode(b);
    write_private(&control_dir(app).join(TOKEN_FILE), token.as_bytes())?;
    Ok(token)
}

/// Reads the token the running app saved.
pub fn read_token(app: &Path) -> Option<String> {
    std::fs::read_to_string(control_dir(app).join(TOKEN_FILE))
        .ok()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
}

/// Reads where the running app listens, if it wrote that.
pub fn read_info(app: &Path) -> Option<ControlInfo> {
    serde_json::from_slice(&std::fs::read(control_dir(app).join(INFO_FILE)).ok()?).ok()
}

/// Whether a program with this process id is running (the app that wrote the control files may have closed
/// since). Unknown counts as not running.
pub fn process_alive(pid: u32) -> bool {
    use sysinfo::{Pid, ProcessesToUpdate, System};
    let Ok(mut sys) = System::new() else {
        return false;
    };
    let pid = Pid::from_u32(pid);
    sys.refresh_processes(ProcessesToUpdate::Some(&[pid]), true);
    sys.process(pid).is_some()
}

/// Only the computer's own loopback address is allowed.
pub fn ensure_loopback(addr: &SocketAddr) -> Result<()> {
    if addr.ip().is_loopback() {
        Ok(())
    } else {
        Err(OnyxError::Invalid(
            "The control channel only listens on this computer's own address (127.0.0.1).".into(),
        ))
    }
}

fn digest(s: &str) -> [u8; 32] {
    Sha256::digest(s.as_bytes()).into()
}

/// Compares two secrets without stopping at the first difference.
pub fn token_matches(expected: &str, given: &str) -> bool {
    let (a, b) = (digest(expected), digest(given));
    a.iter()
        .zip(b.iter())
        .fold(0u8, |acc, (x, y)| acc | (x ^ y))
        == 0
}

struct Inner {
    token: String,
    dispatcher: Arc<dyn Dispatcher>,
    bus: EventBus,
}

fn unauthorized() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(ApiError {
            code: "unauthorized".into(),
            message: "The onyx command isn't allowed to use this Onyx Studio.".into(),
            fix: Some("Run the command as the same person who started Onyx Studio.".into()),
            ..Default::default()
        }),
    )
        .into_response()
}

/// Whether a `Host` header names this computer's own loopback address (`127.0.0.1`, `localhost` or `[::1]`,
/// with or without a port). A web page that tricks the browser into reaching 127.0.0.1 under its own name
/// ("DNS rebinding") sends its own name here.
pub fn host_is_loopback(host: &str) -> bool {
    let host = host.trim();
    let name = if let Some(rest) = host.strip_prefix('[') {
        match rest.split_once(']') {
            Some((inner, port)) if port.is_empty() || port.starts_with(':') => inner,
            _ => return false,
        }
    } else {
        match host.rsplit_once(':') {
            Some((name, _port)) => name,
            None => host,
        }
    };
    name.eq_ignore_ascii_case("localhost")
        || name
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// Only the `onyx` command may use the channel: the request must carry the token, name a loopback address as its
/// `Host` and come without an `Origin` (a browser adds one to every request a web page makes; the `onyx` command
/// never does).
fn check(inner: &Inner, headers: &HeaderMap) -> bool {
    if headers.contains_key("origin") {
        return false;
    }
    let host_ok = headers
        .get("host")
        .and_then(|v| v.to_str().ok())
        .is_some_and(host_is_loopback);
    if !host_ok {
        return false;
    }
    let given = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or_default();
    !given.is_empty() && token_matches(&inner.token, given)
}

async fn command_handler(
    State(inner): State<Arc<Inner>>,
    headers: HeaderMap,
    AxPath(command): AxPath<String>,
    body: Option<Json<Value>>,
) -> Response {
    if !check(&inner, &headers) {
        return unauthorized();
    }
    let args = body.map(|Json(v)| v).unwrap_or(Value::Null);
    match inner.dispatcher.call(&command, args).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => {
            let status = match e.code.as_str() {
                "unknown-command" | "not-found" => StatusCode::NOT_FOUND,
                _ => StatusCode::BAD_REQUEST,
            };
            (status, Json(e)).into_response()
        }
    }
}

async fn events_handler(State(inner): State<Arc<Inner>>, headers: HeaderMap) -> Response {
    if !check(&inner, &headers) {
        return unauthorized();
    }
    let rx = inner.bus.subscribe();
    let stream = futures_util::stream::unfold(rx, |mut rx| async move {
        loop {
            match rx.recv().await {
                Ok(ev) => {
                    return Some((
                        Ok::<_, std::convert::Infallible>(
                            Event::default().event(ev.name).data(ev.payload.to_string()),
                        ),
                        rx,
                    ))
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => return None,
            }
        }
    });
    Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response()
}

/// The running control channel.
pub struct ControlServer {
    addr: SocketAddr,
    stop: CancellationToken,
    app: PathBuf,
}

impl ControlServer {
    /// Starts listening on `127.0.0.1` (a free port) and saves the new token and the port for the `onyx` command.
    pub async fn start(app: &Path, dispatcher: Arc<dyn Dispatcher>, bus: EventBus) -> Result<Self> {
        Self::start_on(app, dispatcher, bus, ([127, 0, 0, 1], 0).into()).await
    }

    /// Like `start`, on a chosen address; anything but a loopback address is refused.
    pub async fn start_on(
        app: &Path,
        dispatcher: Arc<dyn Dispatcher>,
        bus: EventBus,
        bind: SocketAddr,
    ) -> Result<Self> {
        ensure_loopback(&bind)?;
        let token = create_token(app)?;
        let listener = tokio::net::TcpListener::bind(bind).await?;
        let addr = listener.local_addr()?;
        ensure_loopback(&addr)?;
        let router = Router::new()
            .route("/api/events", get(events_handler))
            .route("/api/{command}", post(command_handler))
            .with_state(Arc::new(Inner {
                token,
                dispatcher,
                bus,
            }));
        let stop = CancellationToken::new();
        let s = stop.clone();
        tokio::spawn(async move {
            let _ = axum::serve(listener, router)
                .with_graceful_shutdown(async move { s.cancelled().await })
                .await;
        });
        let info = ControlInfo {
            port: addr.port(),
            pid: std::process::id(),
        };
        write_private(
            &control_dir(app).join(INFO_FILE),
            &serde_json::to_vec(&info)?,
        )?;
        Ok(ControlServer {
            addr,
            stop,
            app: app.to_path_buf(),
        })
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Stops listening and removes the files that point at it.
    pub fn stop(&self) {
        self.stop.cancel();
        let dir = control_dir(&self.app);
        let _ = std::fs::remove_file(dir.join(INFO_FILE));
        let _ = std::fs::remove_file(dir.join(TOKEN_FILE));
    }
}

impl Drop for ControlServer {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_whether_a_process_is_running() {
        assert!(process_alive(std::process::id()));
        assert!(!process_alive(u32::MAX - 1));
    }
    use async_trait::async_trait;
    use serde_json::json;

    struct Echo;
    #[async_trait]
    impl Dispatcher for Echo {
        async fn call(&self, command: &str, args: Value) -> std::result::Result<Value, ApiError> {
            Ok(json!({"command": command, "args": args}))
        }
    }

    async fn start(dir: &Path) -> ControlServer {
        ControlServer::start(dir, Arc::new(Echo), EventBus::default())
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn answers_only_with_the_right_token() {
        let dir = tempfile::tempdir().unwrap();
        let s = start(dir.path()).await;
        assert!(s.addr().ip().is_loopback());
        let info = read_info(dir.path()).unwrap();
        assert_eq!(info.port, s.addr().port());
        let token = read_token(dir.path()).unwrap();
        let http = reqwest::Client::new();
        let url = format!("http://127.0.0.1:{}/api/status", info.port);
        // no token, a wrong token, a token without "Bearer"
        let none = http.post(&url).json(&json!({})).send().await.unwrap();
        assert_eq!(none.status(), 401);
        let wrong = http
            .post(&url)
            .bearer_auth("not-the-token")
            .json(&json!({}))
            .send()
            .await
            .unwrap();
        assert_eq!(wrong.status(), 401);
        let bare = http
            .post(&url)
            .header("authorization", &token)
            .json(&json!({}))
            .send()
            .await
            .unwrap();
        assert_eq!(bare.status(), 401);
        let events = http
            .get(format!("http://127.0.0.1:{}/api/events", info.port))
            .send()
            .await
            .unwrap();
        assert_eq!(events.status(), 401);
        let ok = http
            .post(&url)
            .bearer_auth(&token)
            .json(&json!({"a": 1}))
            .send()
            .await
            .unwrap();
        assert_eq!(ok.status(), 200);
        assert_eq!(ok.json::<Value>().await.unwrap()["args"]["a"], 1);
    }

    #[tokio::test]
    async fn a_web_page_cannot_use_the_channel_even_with_the_token() {
        let dir = tempfile::tempdir().unwrap();
        let s = start(dir.path()).await;
        let token = read_token(dir.path()).unwrap();
        let http = reqwest::Client::new();
        let url = format!("http://127.0.0.1:{}/api/status", s.addr().port());
        // a browser adds Origin to a page's requests
        let with_origin = http
            .post(&url)
            .bearer_auth(&token)
            .header("origin", "http://127.0.0.1:1234")
            .json(&json!({}))
            .send()
            .await
            .unwrap();
        assert_eq!(with_origin.status(), 401);
        // DNS rebinding: the page's own name arrives as Host
        let rebound = http
            .post(&url)
            .bearer_auth(&token)
            .header("host", format!("evil.example:{}", s.addr().port()))
            .json(&json!({}))
            .send()
            .await
            .unwrap();
        assert_eq!(rebound.status(), 401);
        let events = http
            .get(format!("http://127.0.0.1:{}/api/events", s.addr().port()))
            .bearer_auth(&token)
            .header("origin", "https://evil.example")
            .send()
            .await
            .unwrap();
        assert_eq!(events.status(), 401);
        // the onyx command's own requests still work
        let ok = http
            .post(&url)
            .bearer_auth(&token)
            .json(&json!({}))
            .send()
            .await
            .unwrap();
        assert_eq!(ok.status(), 200);
    }

    #[test]
    fn loopback_host_names() {
        for ok in ["127.0.0.1:5000", "127.0.0.1", "localhost:5000", "LOCALHOST", "[::1]:5000", "[::1]", "127.1.2.3:9"] {
            assert!(host_is_loopback(ok), "{ok}");
        }
        for bad in ["evil.example:5000", "192.168.1.2:5000", "", "[::1]x", "localhost.evil.example", "127.0.0.1.evil.example:80", "[fe80::1]:80"] {
            assert!(!host_is_loopback(bad), "{bad}");
        }
    }

    #[tokio::test]
    async fn refuses_to_listen_anywhere_but_loopback() {
        let dir = tempfile::tempdir().unwrap();
        for bad in ["0.0.0.0:0", "192.168.1.20:0", "[::]:0"] {
            let r = ControlServer::start_on(
                dir.path(),
                Arc::new(Echo),
                EventBus::default(),
                bad.parse().unwrap(),
            )
            .await;
            assert!(r.is_err(), "{bad}");
        }
        // nothing was written for a refused start
        assert!(read_token(dir.path()).is_none());
        assert!(read_info(dir.path()).is_none());
        assert!(ensure_loopback(&"127.0.0.1:1".parse().unwrap()).is_ok());
        assert!(ensure_loopback(&"[::1]:1".parse().unwrap()).is_ok());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn the_token_and_port_files_are_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        // an older, too-open token file is tightened when the app starts
        let f = control_dir(dir.path()).join(TOKEN_FILE);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(&f, "old").unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).unwrap();
        // somebody who opened the old file before it was tightened ...
        let mut held = std::fs::File::open(&f).unwrap();
        let _s = start(dir.path()).await;
        for name in [TOKEN_FILE, INFO_FILE] {
            let mode = std::fs::metadata(control_dir(dir.path()).join(name))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600, "{name}");
        }
        let dir_mode = std::fs::metadata(control_dir(dir.path()))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(dir_mode & 0o777, 0o700);
        let token = read_token(dir.path()).unwrap();
        assert_ne!(token, "old");
        // ... still sees only the old file: the new token went into a new file
        use std::io::Read;
        let mut seen = String::new();
        held.read_to_string(&mut seen).unwrap();
        assert_eq!(seen, "old");
        // and no temporary file is left behind
        let names: Vec<_> = std::fs::read_dir(control_dir(dir.path()))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(names.iter().all(|n| !n.ends_with(".tmp")), "{names:?}");
    }

    #[tokio::test]
    async fn stopping_removes_the_files() {
        let dir = tempfile::tempdir().unwrap();
        let s = start(dir.path()).await;
        s.stop();
        assert!(read_token(dir.path()).is_none());
        assert!(read_info(dir.path()).is_none());
    }

    #[test]
    fn token_comparison() {
        assert!(token_matches("abc", "abc"));
        assert!(!token_matches("abc", "abd"));
        assert!(!token_matches("abc", ""));
    }
}
