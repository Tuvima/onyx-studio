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

/// Writes a file only its owner can read (0600 on Unix).
pub fn write_private(path: &Path, contents: &[u8]) -> Result<()> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // An older file may have been made with wider permissions.
        f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    f.write_all(contents)?;
    f.sync_all()?;
    Ok(())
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
        }),
    )
        .into_response()
}

fn check(inner: &Inner, headers: &HeaderMap) -> bool {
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
        let _s = start(dir.path()).await;
        for name in [TOKEN_FILE, INFO_FILE] {
            let mode = std::fs::metadata(control_dir(dir.path()).join(name))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600, "{name}");
        }
        assert_ne!(read_token(dir.path()).unwrap(), "old");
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
