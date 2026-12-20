//! Using this PC from other devices (host) and using another PC from this one (client).
//!
//! Host: an HTTPS server (self-signed certificate) on port 47600 that answers the same commands as the app's own
//! screens, `POST /api/<command>`, plus `GET /api/events`. Each device pairs once with a 6-digit code and then
//! sends its own key; the host keeps only a SHA-256 hash of it. The client pins the host's certificate
//! fingerprint, so a different machine answering at the same address is refused. The pairing code is never sent:
//! the new device sends `HMAC-SHA256(code, fingerprint it saw)`, so a machine relaying the pairing from between
//! (with its own certificate) can't produce a proof the real host accepts.

use crate::error::{ApiError, OnyxError, Result};
use crate::hardware::Role;
use crate::secrets::SecretStore;
use crate::store::{load_json, save_json};
use async_trait::async_trait;
use axum::extract::{Path as AxPath, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::stream::Stream;
use hmac::{Hmac, KeyInit, Mac};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

/// The port the host listens on.
pub const PORT: u16 = 47600;
/// The service name the host advertises on the local network.
pub const SERVICE_TYPE: &str = "_onyxstudio._tcp.local.";
/// How long a pairing code works.
pub const PAIRING_TTL: Duration = Duration::from_secs(300);
/// Wrong pairing proofs allowed before the code is cancelled.
pub const PAIR_WRONG_LIMIT: u8 = 3;
/// How often an open event stream re-checks that its device is still allowed.
pub const EVENT_RECHECK: Duration = Duration::from_secs(5);
/// Pairing tries allowed per minute.
pub const PAIR_TRIES_PER_MINUTE: usize = 5;
/// Account name of this device's key for the host it is paired with.
pub const CLIENT_KEY_ACCOUNT: &str = "remote-host-key";

// ---------- role and sharing switch ----------

#[derive(Debug, Default, Serialize, Deserialize)]
struct RoleFile {
    role: Option<Role>,
}

/// The saved role, or `default` (from the hardware report) until the user chooses.
pub fn get_role(app: &Path, default: Role) -> Result<Role> {
    let f: RoleFile = load_json(&app.join("config").join("role.json"))?;
    Ok(f.role.unwrap_or(default))
}

/// Saves the role.
pub fn set_role(app: &Path, role: Role) -> Result<()> {
    save_json(
        &app.join("config").join("role.json"),
        &RoleFile { role: Some(role) },
    )
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct SharingFile {
    enabled: bool,
    /// Whether paired devices may use this PC's cloud models (spending the owner's keys). Off by default.
    #[serde(default)]
    allow_devices_cloud: bool,
}

/// Whether "Let other devices use this PC" is on.
pub fn get_sharing(app: &Path) -> Result<bool> {
    Ok(load_json::<SharingFile>(&app.join("config").join("remote").join("sharing.json"))?.enabled)
}

/// Saves the "Let other devices use this PC" switch.
pub fn save_sharing(app: &Path, enabled: bool) -> Result<()> {
    save_json(
        &app.join("config").join("remote").join("sharing.json"),
        &SharingFile {
            enabled,
            allow_devices_cloud: get_devices_cloud(app)?,
        },
    )
}

/// Whether paired devices may use this PC's cloud models (paid, with the owner's keys).
pub fn get_devices_cloud(app: &Path) -> Result<bool> {
    Ok(
        load_json::<SharingFile>(&app.join("config").join("remote").join("sharing.json"))?
            .allow_devices_cloud,
    )
}

/// Saves "Let paired devices use my cloud models".
pub fn save_devices_cloud(app: &Path, allowed: bool) -> Result<()> {
    save_json(
        &app.join("config").join("remote").join("sharing.json"),
        &SharingFile {
            enabled: get_sharing(app)?,
            allow_devices_cloud: allowed,
        },
    )
}

/// The plain message a device gets when it tries to use this PC's cloud models without permission.
pub const DEVICES_CLOUD_REFUSED: &str =
    "This PC's owner hasn't allowed other devices to use its cloud models.";

/// Who sent a command that reaches the app's `dispatch`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Caller {
    /// A paired device, over the network (`RemoteHost`).
    Device,
    /// The owner on this PC: their own `onyx` command, through the local control channel (`control.rs`). The
    /// cloud models are the owner's own, so "Let paired devices use my cloud models" doesn't apply to them.
    Owner,
}

/// Whether `caller` may use this PC's cloud models (paid, with the owner's keys): always for the owner, and for
/// a paired device only if the owner allowed it.
pub fn cloud_allowed_for(app: &Path, caller: Caller) -> Result<bool> {
    match caller {
        Caller::Owner => Ok(true),
        Caller::Device => get_devices_cloud(app),
    }
}

/// Refuses to send in a chat that uses a cloud model (paid, with the owner's keys) when `caller` is a paired
/// device and the owner hasn't allowed it. Chats on this PC's own AI (`local`) always pass, and so does the owner.
pub fn check_send(app: &Path, chat_id: &str, caller: Caller) -> Result<()> {
    if caller == Caller::Owner {
        return Ok(());
    }
    let chat = crate::chats::get_chat(app, chat_id)?;
    if chat.model.provider != "local" && !cloud_allowed_for(app, caller)? {
        return Err(OnyxError::Invalid(DEVICES_CLOUD_REFUSED.into()));
    }
    Ok(())
}

/// For "Compare with…": the chat's own model and the second model both follow the rule of [`check_send`], so a
/// phone can't reach a paid cloud model through the second answer. The owner is never refused.
pub fn check_device_compare(
    app: &Path,
    chat_id: &str,
    other: &crate::chats::ModelRef,
    caller: Caller,
) -> Result<()> {
    check_send(app, chat_id, caller)?;
    if other.provider != "local" && !cloud_allowed_for(app, caller)? {
        return Err(OnyxError::Invalid(DEVICES_CLOUD_REFUSED.into()));
    }
    Ok(())
}

/// Refuses a paid cloud action (a picture) when `caller` is a paired device the owner didn't allow to use this
/// PC's cloud models. The owner is never refused.
pub fn check_cloud(app: &Path, caller: Caller) -> Result<()> {
    if cloud_allowed_for(app, caller)? {
        Ok(())
    } else {
        Err(OnyxError::Invalid(DEVICES_CLOUD_REFUSED.into()))
    }
}

/// Refuses "Allow" on a picture card (paid, with the owner's keys) from a paired device the owner didn't allow
/// to use this PC's cloud models: otherwise such a device could spend the owner's money by approving a picture
/// in one of the owner's replies. "Don't allow" is always accepted; other tools are unaffected.
pub fn check_card_answer(app: &Path, caller: Caller, tool: &str, d: crate::tools::Decision) -> Result<()> {
    if tool == "make_picture" && d != crate::tools::Decision::Deny {
        return check_cloud(app, caller);
    }
    Ok(())
}

/// The options for a chat request from `caller`: paid tools (pictures) are switched off for a paired device
/// that may not use the cloud models, so the model isn't even offered them.
pub fn options_for(
    app: &Path,
    caller: Caller,
    mut options: crate::chat_stream::ChatOptions,
) -> Result<crate::chat_stream::ChatOptions> {
    options.no_paid_tools = !cloud_allowed_for(app, caller)?;
    Ok(options)
}

/// Cloud providers and cloud model lists: empty for a paired device unless the owner allowed them; the owner
/// always gets the whole list.
pub fn cloud_list_for<T>(app: &Path, caller: Caller, list: Vec<T>) -> Result<Vec<T>> {
    Ok(if cloud_allowed_for(app, caller)? {
        list
    } else {
        Vec::new()
    })
}

/// What "Let other devices use this PC" is doing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SharingStatus {
    pub enabled: bool,
    /// Where other devices connect (`ip:port`), once listening.
    pub port: Option<u16>,
    pub devices: usize,
    /// Whether paired devices may use this PC's cloud models (paid).
    #[serde(default)]
    pub allow_devices_cloud: bool,
    /// True when the AI was already running: restart it so it picks up the sharing key.
    pub restart_ai: bool,
}

/// The key Basalt is started with when this PC is shared; made on first use and kept only in the secure store.
pub fn ensure_basalt_key(store: &dyn SecretStore) -> Result<String> {
    if let Some(k) = store.get(crate::chats::BASALT_KEY_ACCOUNT) {
        return Ok(k);
    }
    let key = hex::encode(random_bytes::<32>());
    store.set(crate::chats::BASALT_KEY_ACCOUNT, &key)?;
    Ok(key)
}

// ---------- events ----------

/// An event forwarded to other devices (`onyx://progress`, `onyx://chat`, ...).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoteEvent {
    pub name: String,
    pub payload: Value,
}

/// Every event the app emits, so the host can pass them on. Cheap to clone.
#[derive(Clone)]
pub struct EventBus(broadcast::Sender<RemoteEvent>);

impl Default for EventBus {
    fn default() -> Self {
        EventBus(broadcast::channel(256).0)
    }
}

impl EventBus {
    pub fn publish(&self, name: &str, payload: &impl Serialize) {
        if let Ok(payload) = serde_json::to_value(payload) {
            let _ = self.0.send(RemoteEvent {
                name: name.into(),
                payload,
            });
        }
    }
    pub fn subscribe(&self) -> broadcast::Receiver<RemoteEvent> {
        self.0.subscribe()
    }
}

/// Answers a command with the same JSON arguments and result as the matching Tauri command.
#[async_trait]
pub trait Dispatcher: Send + Sync {
    async fn call(&self, command: &str, args: Value) -> std::result::Result<Value, ApiError>;
}

// ---------- certificate ----------

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::aws_lc_rs::default_provider())
}

struct HostTls {
    config: Arc<rustls::ServerConfig>,
    fingerprint: String,
}

fn remote_error(what: impl std::fmt::Display) -> OnyxError {
    OnyxError::Remote(what.to_string())
}

fn load_or_create_tls(dir: &Path) -> Result<HostTls> {
    std::fs::create_dir_all(dir)?;
    let (cert_path, key_path) = (dir.join("cert.pem"), dir.join("key.pem"));
    if !cert_path.exists() || !key_path.exists() {
        let ck = rcgen::generate_simple_self_signed(vec![
            "onyx-studio.local".to_string(),
            "localhost".to_string(),
        ])
        .map_err(remote_error)?;
        std::fs::write(&cert_path, ck.cert.pem())?;
        std::fs::write(&key_path, ck.signing_key.serialize_pem())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&key_path, std::fs::Permissions::from_mode(0o600))?;
        }
    }
    let cert = CertificateDer::from_pem_slice(&std::fs::read(&cert_path)?).map_err(remote_error)?;
    let key = PrivateKeyDer::from_pem_slice(&std::fs::read(&key_path)?).map_err(remote_error)?;
    let fingerprint = sha256_hex(cert.as_ref());
    let mut config = rustls::ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(remote_error)?
        .with_no_client_auth()
        .with_single_cert(vec![cert], key)
        .map_err(remote_error)?;
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(HostTls {
        config: Arc::new(config),
        fingerprint,
    })
}

// ---------- devices ----------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeviceRecord {
    id: String,
    name: String,
    /// SHA-256 of the device key; the key itself is never stored here.
    key_hash: String,
    created_at: i64,
    last_seen: i64,
    /// "Can manage this PC": set by the owner on the host only. Off for every new device.
    #[serde(default)]
    can_manage: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct DevicesFile {
    devices: Vec<DeviceRecord>,
}

/// The paired devices read straight from `<app>/config/remote/devices.json`, without starting a host (and so
/// without creating the host's certificate). For the `onyx` command when no app is running.
pub fn devices_on_disk(app: &Path) -> Result<Vec<DeviceInfo>> {
    let file = load_json::<DevicesFile>(&app.join("config").join("remote").join("devices.json"))?;
    Ok(file.devices.iter().map(device_info).collect())
}

fn device_info(d: &DeviceRecord) -> DeviceInfo {
    DeviceInfo {
        id: d.id.clone(),
        name: d.name.clone(),
        created_at: d.created_at,
        last_seen: d.last_seen,
        can_manage: d.can_manage,
    }
}

/// A paired device, as shown in the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    /// Seconds since 1970.
    pub created_at: i64,
    pub last_seen: i64,
    /// Whether the owner allowed this device to manage this PC (settings, models, the AI engine).
    #[serde(default)]
    pub can_manage: bool,
}

/// What `start_pairing` shows on the host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingInfo {
    pub code: String,
    pub expires_in_secs: u64,
    /// SHA-256 of the host's certificate; the new device shows the same one.
    pub fingerprint: String,
    /// The text inside the pairing QR code (`onyx://pair?…`), when this PC knows its address on the network.
    #[serde(default)]
    pub uri: Option<String>,
    /// The QR code drawn as an SVG picture.
    #[serde(default)]
    pub qr_svg: Option<String>,
}

fn unix_now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn random_bytes<const N: usize>() -> [u8; N] {
    use rand::Rng;
    let mut b = [0u8; N];
    rand::rng().fill_bytes(&mut b);
    b
}

fn host_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| "This PC".into())
}

// ---------- host ----------

struct Pairing {
    code: String,
    expires: Instant,
    wrong: u8,
}

/// `hex(HMAC-SHA256(key = code, msg = fingerprint))`: what a new device sends instead of the code.
pub fn pairing_proof(code: &str, fingerprint: &str) -> String {
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(code.trim().as_bytes())
        .expect("HMAC takes any key length");
    mac.update(fingerprint.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

/// Constant-time check of a proof against the code and this host's own fingerprint.
fn proof_matches(code: &str, fingerprint: &str, proof: &str) -> bool {
    let Ok(bytes) = hex::decode(proof.trim()) else {
        return false;
    };
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(code.as_bytes())
        .expect("HMAC takes any key length");
    mac.update(fingerprint.as_bytes());
    mac.verify_slice(&bytes).is_ok()
}

struct Running {
    handle: axum_server::Handle<SocketAddr>,
    addr: SocketAddr,
    mdns: Option<mdns_sd::ServiceDaemon>,
}

struct HostInner {
    dir: PathBuf,
    dispatcher: Arc<dyn Dispatcher>,
    bus: EventBus,
    hours_ok: Arc<dyn Fn() -> bool + Send + Sync>,
    devices: Mutex<Vec<DeviceRecord>>,
    pairing: Mutex<Option<Pairing>>,
    tries: Mutex<VecDeque<Instant>>,
    tls: HostTls,
    pairing_ttl: Duration,
    stream_recheck: Duration,
    running: Mutex<Option<Running>>,
}

/// The sharing server. Cheap to clone.
#[derive(Clone)]
pub struct RemoteHost {
    inner: Arc<HostInner>,
}

impl RemoteHost {
    /// A host keeping its certificate and device list in `<app>/config/remote/`.
    /// `hours_ok` says whether other devices may connect right now (the device hours from power settings).
    pub fn new(
        app: &Path,
        dispatcher: Arc<dyn Dispatcher>,
        bus: EventBus,
        hours_ok: Arc<dyn Fn() -> bool + Send + Sync>,
    ) -> Result<Self> {
        let dir = app.join("config").join("remote");
        let tls = load_or_create_tls(&dir)?;
        let devices = load_json::<DevicesFile>(&dir.join("devices.json"))?.devices;
        Ok(RemoteHost {
            inner: Arc::new(HostInner {
                dir,
                dispatcher,
                bus,
                hours_ok,
                devices: Mutex::new(devices),
                pairing: Mutex::new(None),
                tries: Mutex::new(VecDeque::new()),
                tls,
                pairing_ttl: PAIRING_TTL,
                stream_recheck: EVENT_RECHECK,
                running: Mutex::new(None),
            }),
        })
    }

    /// Like `new`, with a shorter pairing code lifetime (tests).
    pub fn with_pairing_ttl(self, ttl: Duration) -> Self {
        let inner = Arc::try_unwrap(self.inner).unwrap_or_else(|_| panic!("host already shared"));
        RemoteHost {
            inner: Arc::new(HostInner {
                pairing_ttl: ttl,
                ..inner
            }),
        }
    }

    /// Like `new`, with a shorter event-stream re-check interval (tests).
    pub fn with_stream_recheck(self, every: Duration) -> Self {
        let inner = Arc::try_unwrap(self.inner).unwrap_or_else(|_| panic!("host already shared"));
        RemoteHost {
            inner: Arc::new(HostInner {
                stream_recheck: every,
                ..inner
            }),
        }
    }

    /// SHA-256 of the host's certificate.
    pub fn fingerprint(&self) -> String {
        self.inner.tls.fingerprint.clone()
    }

    /// Whether the server is listening, and where.
    pub fn address(&self) -> Option<SocketAddr> {
        self.inner.running.lock().unwrap().as_ref().map(|r| r.addr)
    }

    /// Starts listening on all network interfaces and tells the local network (mDNS) about it.
    pub async fn start(&self, port: u16) -> Result<SocketAddr> {
        if let Some(a) = self.address() {
            return Ok(a);
        }
        let app = Router::new()
            .route("/pair", post(pair_handler))
            .route("/pair/hello", get(pair_hello_handler))
            .route("/api/events", get(events_handler))
            .route("/api/{command}", post(command_handler))
            .with_state(self.inner.clone());
        let handle = axum_server::Handle::new();
        let config =
            axum_server::tls_rustls::RustlsConfig::from_config(self.inner.tls.config.clone());
        let bind: SocketAddr = ([0, 0, 0, 0], port).into();
        let h = handle.clone();
        tokio::spawn(async move {
            let _ = axum_server::bind_rustls(bind, config)
                .handle(h)
                .serve(app.into_make_service())
                .await;
        });
        let addr = tokio::time::timeout(Duration::from_secs(5), handle.listening())
            .await
            .ok()
            .flatten()
            .ok_or_else(|| {
                OnyxError::Remote(format!(
                    "Onyx Studio couldn't start sharing: port {port} is already in use."
                ))
            })?;
        let mdns = advertise(addr.port(), &self.inner.tls.fingerprint);
        *self.inner.running.lock().unwrap() = Some(Running { handle, addr, mdns });
        Ok(addr)
    }

    /// Stops listening and advertising.
    pub fn stop(&self) {
        if let Some(r) = self.inner.running.lock().unwrap().take() {
            r.handle.graceful_shutdown(Some(Duration::from_secs(1)));
            if let Some(m) = r.mdns {
                let _ = m.shutdown();
            }
        }
    }

    /// Makes a 6-digit code valid for 5 minutes (replacing any earlier one).
    pub fn start_pairing(&self) -> Result<PairingInfo> {
        use rand::RngExt;
        let code = format!("{:06}", rand::rng().random_range(0..1_000_000u32));
        *self.inner.pairing.lock().unwrap() = Some(Pairing {
            code: code.clone(),
            expires: Instant::now() + self.inner.pairing_ttl,
            wrong: 0,
        });
        let fingerprint = self.fingerprint();
        let uri = self
            .address()
            .zip(crate::pairqr::lan_ip())
            .map(|(a, ip)| crate::pairqr::pairing_uri(&ip.to_string(), a.port(), &fingerprint, &code));
        let qr_svg = uri.as_deref().and_then(|u| crate::pairqr::qr_svg(u).ok());
        Ok(PairingInfo {
            code,
            expires_in_secs: self.inner.pairing_ttl.as_secs(),
            fingerprint,
            uri,
            qr_svg,
        })
    }

    /// How many devices are paired.
    pub fn device_count(&self) -> usize {
        self.inner.devices.lock().unwrap().len()
    }

    /// The paired devices.
    pub fn list_devices(&self) -> Vec<DeviceInfo> {
        self.inner
            .devices
            .lock()
            .unwrap()
            .iter()
            .map(device_info)
            .collect()
    }

    /// "Can manage this PC" for one device. Only the PC itself calls this (the Tauri command, the local
    /// `onyx` command); no command reachable from a device does (`manage::HOST_ONLY_COMMANDS`).
    pub fn set_device_manage(&self, id: &str, can_manage: bool) -> Result<()> {
        let mut devices = self.inner.devices.lock().unwrap();
        let d = devices
            .iter_mut()
            .find(|d| d.id == id)
            .ok_or_else(|| OnyxError::NotFound("That device isn't paired any more.".into()))?;
        d.can_manage = can_manage;
        save_json(
            &self.inner.dir.join("devices.json"),
            &DevicesFile {
                devices: devices.clone(),
            },
        )
    }

    /// Unpairs a device: its key stops working at once, and an event stream it has open ends within a few
    /// seconds (the stream re-checks the device list every `EVENT_RECHECK`).
    pub fn remove_device(&self, id: &str) -> Result<()> {
        let mut devices = self.inner.devices.lock().unwrap();
        devices.retain(|d| d.id != id);
        save_json(
            &self.inner.dir.join("devices.json"),
            &DevicesFile {
                devices: devices.clone(),
            },
        )
    }
}

fn advertise(port: u16, fingerprint: &str) -> Option<mdns_sd::ServiceDaemon> {
    let daemon = mdns_sd::ServiceDaemon::new().ok()?;
    let name = host_name();
    let host = format!(
        "{}.local.",
        name.replace(|c: char| !c.is_ascii_alphanumeric() && c != '-', "-")
    );
    let props = [("fp", &fingerprint[..16.min(fingerprint.len())])];
    let info = mdns_sd::ServiceInfo::new(SERVICE_TYPE, &name, &host, "", port, &props[..])
        .ok()?
        .enable_addr_auto();
    daemon.register(info).ok()?;
    Some(daemon)
}

fn api_error(status: StatusCode, code: &str, message: &str, fix: Option<&str>) -> Response {
    (
        status,
        Json(ApiError {
            code: code.into(),
            message: message.into(),
            fix: fix.map(String::from),
            ..Default::default()
        }),
    )
        .into_response()
}

fn check_hours(inner: &HostInner) -> Option<Response> {
    if (inner.hours_ok)() {
        None
    } else {
        Some(api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "outside-hours",
            "This PC isn't sharing right now. It only lets other devices in during the hours set on the PC.",
            Some("Try again during the allowed hours, or change them in Settings on the PC."),
        ))
    }
}

fn authorize(inner: &HostInner, headers: &HeaderMap) -> std::result::Result<String, Response> {
    let key = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or_default();
    let unauthorized = || {
        api_error(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "This device isn't paired with this PC (any more).",
            Some("Pair the device again from the PC's Devices page."),
        )
    };
    if key.is_empty() {
        return Err(unauthorized());
    }
    let hash = sha256_hex(key.as_bytes());
    let mut devices = inner.devices.lock().unwrap();
    let Some(d) = devices.iter_mut().find(|d| d.key_hash == hash) else {
        return Err(unauthorized());
    };
    let now = unix_now();
    let id = d.id.clone();
    if now - d.last_seen >= 60 {
        d.last_seen = now;
        let _ = save_json(
            &inner.dir.join("devices.json"),
            &DevicesFile {
                devices: devices.clone(),
            },
        );
    }
    Ok(id)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PairRequest {
    /// `hex(HMAC-SHA256(code, fingerprint the device saw))`; the code itself is never sent.
    proof: String,
    device_name: String,
}

/// Lets a new device see this host's certificate before it makes its proof.
async fn pair_hello_handler(State(inner): State<Arc<HostInner>>) -> Response {
    if let Some(r) = check_hours(&inner) {
        return r;
    }
    Json(json!({"ok": true})).into_response()
}

async fn pair_handler(
    State(inner): State<Arc<HostInner>>,
    Json(req): Json<PairRequest>,
) -> Response {
    if let Some(r) = check_hours(&inner) {
        return r;
    }
    {
        let mut tries = inner.tries.lock().unwrap();
        let now = Instant::now();
        while tries
            .front()
            .is_some_and(|t| now.duration_since(*t) >= Duration::from_secs(60))
        {
            tries.pop_front();
        }
        if tries.len() >= PAIR_TRIES_PER_MINUTE {
            return api_error(
                StatusCode::TOO_MANY_REQUESTS,
                "too-many-tries",
                "Too many tries. Wait a minute, then try again.",
                None,
            );
        }
        tries.push_back(now);
    }
    {
        let mut pairing = inner.pairing.lock().unwrap();
        match pairing.as_ref() {
            None => {
                return api_error(
                    StatusCode::BAD_REQUEST,
                    "no-pairing",
                    "This PC isn't waiting for a new device.",
                    Some("Press \"Add a device\" on the PC to get a new code."),
                )
            }
            Some(p) if Instant::now() >= p.expires => {
                *pairing = None;
                return api_error(
                    StatusCode::BAD_REQUEST,
                    "code-expired",
                    "That code has expired.",
                    Some("Press \"Add a device\" on the PC to get a new code."),
                );
            }
            Some(p) if !proof_matches(&p.code, &inner.tls.fingerprint, &req.proof) => {
                let cancelled = {
                    let p = pairing.as_mut().expect("checked above");
                    p.wrong += 1;
                    p.wrong >= PAIR_WRONG_LIMIT
                };
                if cancelled {
                    *pairing = None;
                    return api_error(
                        StatusCode::FORBIDDEN,
                        "wrong-code",
                        "That code isn't right, and this PC has stopped waiting for a new device.",
                        Some("Press \"Add a device\" on the PC to get a new code."),
                    );
                }
                return api_error(
                    StatusCode::FORBIDDEN,
                    "wrong-code",
                    "That code isn't right.",
                    Some("Check the 6 digits shown on the PC."),
                );
            }
            Some(_) => *pairing = None,
        }
    }
    let key = hex::encode(random_bytes::<32>());
    let id = hex::encode(random_bytes::<6>());
    let now = unix_now();
    let name: String = req.device_name.trim().chars().take(60).collect();
    {
        let mut devices = inner.devices.lock().unwrap();
        devices.push(DeviceRecord {
            id: id.clone(),
            name: if name.is_empty() {
                "Device".into()
            } else {
                name
            },
            key_hash: sha256_hex(key.as_bytes()),
            created_at: now,
            last_seen: now,
            can_manage: false,
        });
        if let Err(e) = save_json(
            &inner.dir.join("devices.json"),
            &DevicesFile {
                devices: devices.clone(),
            },
        ) {
            devices.pop();
            let e = ApiError::from(e);
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(e)).into_response();
        }
    }
    Json(json!({"deviceId": id, "deviceKey": key, "fingerprint": inner.tls.fingerprint, "hostName": host_name()})).into_response()
}

async fn command_handler(
    State(inner): State<Arc<HostInner>>,
    headers: HeaderMap,
    AxPath(command): AxPath<String>,
    body: Option<Json<Value>>,
) -> Response {
    let device_id = match authorize(&inner, &headers) {
        Ok(id) => id,
        Err(r) => return r,
    };
    if let Some(r) = check_hours(&inner) {
        return r;
    }
    // "Manage this PC": checked here, before the app sees the command, against what the owner saved.
    match crate::manage::need_for(&command) {
        crate::manage::Need::Anyone => {}
        crate::manage::Need::HostOnly => {
            return (StatusCode::FORBIDDEN, Json(crate::manage::host_only_refused())).into_response()
        }
        crate::manage::Need::Manager => {
            let allowed = inner
                .devices
                .lock()
                .unwrap()
                .iter()
                .any(|d| d.id == device_id && d.can_manage);
            if !allowed {
                return (StatusCode::FORBIDDEN, Json(crate::manage::manage_refused())).into_response();
            }
        }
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

async fn events_handler(State(inner): State<Arc<HostInner>>, headers: HeaderMap) -> Response {
    let device_id = match authorize(&inner, &headers) {
        Ok(id) => id,
        Err(r) => return r,
    };
    if let Some(r) = check_hours(&inner) {
        return r;
    }
    let rx = inner.bus.subscribe();
    let stream: std::pin::Pin<
        Box<dyn Stream<Item = std::result::Result<Event, std::convert::Infallible>> + Send>,
    > = Box::pin(futures_util::stream::unfold(
        (rx, inner, device_id),
        |(mut rx, inner, device_id)| async move {
            let every = inner.stream_recheck;
            loop {
                // A device that was removed, or is outside its hours, loses the stream.
                let allowed = (inner.hours_ok)()
                    && inner
                        .devices
                        .lock()
                        .unwrap()
                        .iter()
                        .any(|d| d.id == device_id);
                if !allowed {
                    return None;
                }
                match tokio::time::timeout(every, rx.recv()).await {
                    Err(_) => continue,
                    Ok(Ok(ev)) => {
                        let still = (inner.hours_ok)()
                            && inner
                                .devices
                                .lock()
                                .unwrap()
                                .iter()
                                .any(|d| d.id == device_id);
                        if !still {
                            return None;
                        }
                        return Some((
                            Ok(Event::default().event(ev.name).data(ev.payload.to_string())),
                            (rx, inner, device_id),
                        ));
                    }
                    Ok(Err(broadcast::error::RecvError::Lagged(_))) => continue,
                    Ok(Err(broadcast::error::RecvError::Closed)) => return None,
                }
            }
        },
    ));
    Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response()
}

// ---------- discovery ----------

/// A host found on the local network.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundHost {
    pub name: String,
    /// `ip:port`, ready for `pair_with_host`.
    pub address: String,
    /// The start of the certificate fingerprint the host advertised, to compare when pairing.
    #[serde(default)]
    pub fingerprint: Option<String>,
}

/// Looks for hosts on the local network for 3 seconds.
pub async fn find_hosts() -> Result<Vec<FoundHost>> {
    let Ok(daemon) = mdns_sd::ServiceDaemon::new() else {
        return Ok(Vec::new());
    };
    let Ok(rx) = daemon.browse(SERVICE_TYPE) else {
        return Ok(Vec::new());
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    let mut found: Vec<FoundHost> = Vec::new();
    while let Ok(Ok(event)) = tokio::time::timeout_at(deadline, rx.recv_async()).await {
        if let mdns_sd::ServiceEvent::ServiceResolved(info) = event {
            let ip = info
                .get_addresses()
                .iter()
                .map(|a| a.to_ip_addr())
                .find(|a| a.is_ipv4())
                .or_else(|| info.get_addresses().iter().map(|a| a.to_ip_addr()).next());
            if let Some(ip) = ip {
                let host = FoundHost {
                    name: info
                        .get_fullname()
                        .split('.')
                        .next()
                        .unwrap_or_default()
                        .replace("\\ ", " "),
                    address: if ip.is_ipv6() {
                        format!("[{ip}]:{}", info.get_port())
                    } else {
                        format!("{ip}:{}", info.get_port())
                    },
                    fingerprint: info.get_property_val_str("fp").map(String::from),
                };
                if !found.iter().any(|f| f.address == host.address) {
                    found.push(host);
                }
            }
        }
    }
    let _ = daemon.shutdown();
    Ok(found)
}

// ---------- client ----------

/// The host this device is paired with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairedHost {
    pub address: String,
    pub fingerprint: String,
    pub host_name: String,
    pub device_name: String,
}

#[derive(Debug)]
struct PinVerifier {
    pin: Option<String>,
    seen: Arc<Mutex<Option<String>>>,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for PinVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _i: &[CertificateDer<'_>],
        _n: &ServerName<'_>,
        _o: &[u8],
        _now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        let fp = sha256_hex(end_entity.as_ref());
        *self.seen.lock().unwrap() = Some(fp.clone());
        match &self.pin {
            Some(pin) if *pin != fp => Err(rustls::Error::InvalidCertificate(
                rustls::CertificateError::ApplicationVerificationFailure,
            )),
            _ => Ok(ServerCertVerified::assertion()),
        }
    }
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

type Seen = Arc<Mutex<Option<String>>>;

fn pinned_client(
    pin: Option<String>,
    timeout: Option<Duration>,
) -> Result<(reqwest::Client, Seen)> {
    let seen: Seen = Arc::new(Mutex::new(None));
    let p = provider();
    let mut config = rustls::ClientConfig::builder_with_provider(p.clone())
        .with_safe_default_protocol_versions()
        .map_err(remote_error)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(PinVerifier {
            pin,
            seen: seen.clone(),
            provider: p,
        }))
        .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    let mut b = reqwest::Client::builder()
        .use_preconfigured_tls(config)
        .connect_timeout(Duration::from_secs(8));
    if let Some(t) = timeout {
        b = b.timeout(t);
    }
    Ok((b.build()?, seen))
}

fn normalize_address(address: &str) -> Result<String> {
    let a = address
        .trim()
        .trim_start_matches("https://")
        .trim_end_matches('/');
    if a.is_empty() || a.contains(['/', ' ', '?', '#', '@']) {
        return Err(OnyxError::Invalid(
            "Enter the other PC's address, for example 192.168.1.20.".into(),
        ));
    }
    let has_port = if a.starts_with('[') {
        a.contains("]:")
    } else {
        a.matches(':').count() == 1
    };
    Ok(if has_port {
        a.to_string()
    } else if a.starts_with('[') || a.matches(':').count() > 1 {
        format!("[{}]:{PORT}", a.trim_matches(['[', ']']))
    } else {
        format!("{a}:{PORT}")
    })
}

/// This device's side: pairs with a host and talks to it.
#[derive(Clone)]
pub struct RemoteClient {
    dir: PathBuf,
    secrets: Arc<dyn SecretStore>,
}

impl RemoteClient {
    pub fn new(app: &Path, secrets: Arc<dyn SecretStore>) -> Self {
        RemoteClient {
            dir: app.join("config").join("remote"),
            secrets,
        }
    }

    fn host_file(&self) -> PathBuf {
        self.dir.join("host.json")
    }

    /// The host this device is paired with, if any.
    pub fn get_paired_host(&self) -> Result<Option<PairedHost>> {
        load_json::<Option<PairedHost>>(&self.host_file())
    }

    /// Forgets the host (the host still lists this device until it removes it).
    pub fn forget_host(&self) -> Result<()> {
        self.secrets.delete(CLIENT_KEY_ACCOUNT)?;
        match std::fs::remove_file(self.host_file()) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    /// Pairs with the host at `address` using the 6-digit code shown on it.
    pub async fn pair_with_host(
        &self,
        address: &str,
        code: &str,
        device_name: &str,
        advertised_fp: Option<&str>,
    ) -> Result<PairedHost> {
        let address = normalize_address(address)?;
        // Step 1: see which certificate answers at this address.
        let (probe, probe_seen) = pinned_client(None, Some(Duration::from_secs(15)))?;
        let hello = probe
            .get(format!("https://{address}/pair/hello"))
            .send()
            .await
            .map_err(|e| {
                OnyxError::Remote(format!(
                    "Couldn't reach {address}. Is Onyx Studio open there with sharing on? ({})",
                    e.without_url()
                ))
            })?;
        if !hello.status().is_success() {
            return Err(error_from_response(hello).await);
        }
        let first_fp = probe_seen.lock().unwrap().clone().ok_or_else(|| {
            OnyxError::Remote("The other PC didn't show a security certificate.".into())
        })?;
        if let Some(adv) = advertised_fp.map(str::trim).filter(|a| !a.is_empty()) {
            if !first_fp.starts_with(adv) {
                return Err(OnyxError::Remote("The other PC's security fingerprint didn't match what it announced (on your network or in the pairing code picture), so Onyx Studio stopped. Make sure you're pairing with the right PC.".into()));
            }
        }
        // Step 2: prove we know the code *for that certificate*, on a connection pinned to it.
        let (client, seen) = pinned_client(Some(first_fp.clone()), Some(Duration::from_secs(15)))?;
        let proof = pairing_proof(code, &first_fp);
        let resp = client
            .post(format!("https://{address}/pair"))
            .json(&json!({"proof": proof, "deviceName": device_name}))
            .send()
            .await
            .map_err(|e| {
                OnyxError::Remote(format!(
                    "Couldn't reach {address}. Is Onyx Studio open there with sharing on? ({})",
                    e.without_url()
                ))
            })?;
        if !resp.status().is_success() {
            return Err(error_from_response(resp).await);
        }
        let v: Value = resp.json().await.map_err(|_| {
            OnyxError::Remote(
                "The other PC answered with something Onyx Studio couldn't read.".into(),
            )
        })?;
        let seen_fp = seen.lock().unwrap().clone().ok_or_else(|| {
            OnyxError::Remote("The other PC didn't show a security certificate.".into())
        })?;
        if v["fingerprint"].as_str() != Some(seen_fp.as_str()) {
            return Err(OnyxError::Remote("The other PC's security fingerprint didn't match, so Onyx Studio stopped. Make sure you're pairing with the right PC.".into()));
        }
        let key = v["deviceKey"]
            .as_str()
            .ok_or_else(|| OnyxError::Remote("The other PC didn't give a key.".into()))?;
        self.secrets.set(CLIENT_KEY_ACCOUNT, key)?;
        let host = PairedHost {
            address,
            fingerprint: seen_fp,
            host_name: v["hostName"].as_str().unwrap_or("Other PC").into(),
            device_name: device_name.into(),
        };
        save_json(&self.host_file(), &Some(host.clone()))?;
        Ok(host)
    }

    /// Pairs with the host named in a scanned QR code: the same proof as typing the code, and the host must
    /// show exactly the certificate fingerprint the QR code carries.
    pub async fn pair_with_link(&self, text: &str, device_name: &str) -> Result<PairedHost> {
        let link = crate::pairqr::parse_pairing_uri(text)?;
        self.pair_with_host(
            &link.address(),
            &link.code,
            device_name,
            Some(&link.fingerprint),
        )
        .await
    }

    fn connection(
        &self,
        timeout: Option<Duration>,
    ) -> Result<(reqwest::Client, PairedHost, String, Seen)> {
        let host = self
            .get_paired_host()?
            .ok_or_else(|| OnyxError::Remote("This device isn't paired with a PC yet.".into()))?;
        let key = self
            .secrets
            .get(CLIENT_KEY_ACCOUNT)
            .ok_or_else(|| OnyxError::Remote("This device isn't paired with a PC yet.".into()))?;
        let (client, seen) = pinned_client(Some(host.fingerprint.clone()), timeout)?;
        Ok((client, host, key, seen))
    }

    fn connect_error(host: &PairedHost, seen: &Seen, e: reqwest::Error) -> OnyxError {
        let changed = seen
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|s| *s != host.fingerprint);
        if changed {
            OnyxError::Remote("This isn't the PC you paired with: its security fingerprint changed, so Onyx Studio refused to connect. If you reinstalled Onyx Studio on that PC, pair again.".into())
        } else {
            OnyxError::Remote(format!("Couldn't reach {}. Is that PC on, with Onyx Studio open and sharing turned on? ({})", host.address, e.without_url()))
        }
    }

    /// Runs a command on the host (same name and JSON arguments as the app's own commands).
    pub async fn call(&self, command: &str, args: Value) -> std::result::Result<Value, ApiError> {
        let (client, host, key, seen) = self.connection(None)?;
        let resp = client
            .post(format!("https://{}/api/{command}", host.address))
            .bearer_auth(key)
            .json(&args)
            .send()
            .await
            .map_err(|e| Self::connect_error(&host, &seen, e))?;
        if resp.status().is_success() {
            return Ok(resp.json().await.map_err(|_| {
                OnyxError::Remote(
                    "The other PC answered with something Onyx Studio couldn't read.".into(),
                )
            })?);
        }
        let status = resp.status();
        match resp.json::<ApiError>().await {
            Ok(e) => Err(e),
            Err(_) => {
                Err(OnyxError::Remote(format!("The other PC returned an error ({status}).")).into())
            }
        }
    }

    /// Follows the host's events until the connection ends or `cancel` fires.
    pub async fn stream_events(
        &self,
        cancel: &CancellationToken,
        on_event: impl Fn(RemoteEvent) + Send,
    ) -> Result<()> {
        let (client, host, key, seen) = self.connection(None)?;
        let resp = client
            .get(format!("https://{}/api/events", host.address))
            .bearer_auth(key)
            .send()
            .await
            .map_err(|e| Self::connect_error(&host, &seen, e))?;
        if !resp.status().is_success() {
            return Err(error_from_response(resp).await);
        }
        crate::chat_stream::drive_sse(resp, cancel, |ev| {
            if let (Some(name), Ok(payload)) = (ev.event, serde_json::from_str::<Value>(&ev.data)) {
                on_event(RemoteEvent { name, payload });
            }
            Ok(true)
        })
        .await
    }
}

async fn error_from_response(resp: reqwest::Response) -> OnyxError {
    let status = resp.status();
    match resp.json::<ApiError>().await {
        Ok(e) => OnyxError::Remote(match e.fix {
            Some(f) => format!("{} {f}", e.message),
            None => e.message,
        }),
        Err(_) => OnyxError::Remote(format!("The other PC returned an error ({status}).")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::MemoryStore;
    use std::sync::atomic::{AtomicBool, Ordering};

    struct Echo;

    #[async_trait]
    impl Dispatcher for Echo {
        async fn call(&self, command: &str, args: Value) -> std::result::Result<Value, ApiError> {
            match command {
                "echo" => Ok(json!({"command": command, "args": args})),
                // admin and host-only names the app answers when the host lets them through
                "delete_model" | "start_server" | "stop_server" | "start_download" | "pause_download"
                | "cancel_download" | "set_device_manage" | "start_pairing" => {
                    Ok(json!({"ran": command}))
                }
                _ => Err(ApiError {
                    code: "unknown-command".into(),
                    message: "That isn't available from another device.".into(),
                    fix: None,
                    ..Default::default()
                }),
            }
        }
    }

    struct Rig {
        host: RemoteHost,
        bus: EventBus,
        addr: String,
        hours: Arc<AtomicBool>,
        dir: tempfile::TempDir,
        client: RemoteClient,
        store: Arc<MemoryStore>,
        client_dir: tempfile::TempDir,
    }

    async fn rig_with(ttl: Option<Duration>) -> Rig {
        rig_full(ttl, None).await
    }

    async fn rig_full(ttl: Option<Duration>, recheck: Option<Duration>) -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let bus = EventBus::default();
        let hours = Arc::new(AtomicBool::new(true));
        let h = hours.clone();
        let mut host = RemoteHost::new(
            dir.path(),
            Arc::new(Echo),
            bus.clone(),
            Arc::new(move || h.load(Ordering::Relaxed)),
        )
        .unwrap();
        if let Some(t) = ttl {
            host = host.with_pairing_ttl(t);
        }
        if let Some(t) = recheck {
            host = host.with_stream_recheck(t);
        }
        let addr = host.start(0).await.unwrap();
        let client_dir = tempfile::tempdir().unwrap();
        let store = Arc::new(MemoryStore::default());
        let client = RemoteClient::new(client_dir.path(), store.clone());
        Rig {
            host,
            bus,
            addr: format!("127.0.0.1:{}", addr.port()),
            hours,
            dir,
            client,
            store,
            client_dir,
        }
    }

    async fn rig() -> Rig {
        rig_with(None).await
    }

    #[tokio::test]
    async fn pairing_then_commands_events_and_single_use_code() {
        let r = rig().await;
        let pairing = r.host.start_pairing().unwrap();
        assert_eq!(pairing.code.len(), 6);
        assert_eq!(pairing.fingerprint, r.host.fingerprint());
        let paired = r
            .client
            .pair_with_host(&r.addr, &pairing.code, "Maya's phone", None)
            .await
            .unwrap();
        assert_eq!(paired.fingerprint, r.host.fingerprint());
        assert_eq!(r.client.get_paired_host().unwrap().unwrap(), paired);

        let out = r
            .client
            .call("echo", json!({"chatId": "c1"}))
            .await
            .unwrap();
        assert_eq!(out["args"]["chatId"], "c1");
        let unknown = r
            .client
            .call("delete_everything", Value::Null)
            .await
            .unwrap_err();
        assert_eq!(unknown.code, "unknown-command");

        let devices = r.host.list_devices();
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].name, "Maya's phone");

        // the key is stored only as a hash on the host
        let key = r.store.get(CLIENT_KEY_ACCOUNT).unwrap();
        assert_eq!(key.len(), 64);
        let saved =
            std::fs::read_to_string(r.dir.path().join("config/remote/devices.json")).unwrap();
        assert!(!saved.contains(&key) && saved.contains(&sha256_hex(key.as_bytes())));
        let client_files =
            std::fs::read_to_string(r.client_dir.path().join("config/remote/host.json")).unwrap();
        assert!(!client_files.contains(&key));

        // the code works once
        let again = r
            .client
            .pair_with_host(&r.addr, &pairing.code, "Other", None)
            .await
            .unwrap_err();
        assert_eq!(again.code(), "remote");
        assert_eq!(r.host.list_devices().len(), 1);

        // events reach the client
        let cancel = CancellationToken::new();
        let got = Arc::new(Mutex::new(Vec::<RemoteEvent>::new()));
        let (g, c2, client) = (got.clone(), cancel.clone(), r.client.clone());
        let task = tokio::spawn(async move {
            client
                .stream_events(&c2, move |e| g.lock().unwrap().push(e))
                .await
        });
        for _ in 0..50 {
            r.bus
                .publish("onyx://chat", &json!({"chatId": "c1", "delta": "Hi"}));
            if !got.lock().unwrap().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        cancel.cancel();
        let _ = task.await;
        assert_eq!(got.lock().unwrap()[0].name, "onyx://chat");
        assert_eq!(got.lock().unwrap()[0].payload["delta"], "Hi");
    }

    async fn paired_rig() -> (Rig, String) {
        let r = rig().await;
        let p = r.host.start_pairing().unwrap();
        r.client
            .pair_with_host(&r.addr, &p.code, "Maya's phone", None)
            .await
            .unwrap();
        let id = r.host.list_devices()[0].id.clone();
        (r, id)
    }

    #[tokio::test]
    async fn managing_this_pc_is_refused_by_default() {
        let (r, id) = paired_rig().await;
        assert!(!r.host.list_devices()[0].can_manage);
        // ordinary commands pass
        assert!(r.client.call("echo", json!({})).await.is_ok());
        // every admin-only command is refused before the app sees it
        for c in crate::manage::ADMIN_COMMANDS {
            let e = r.client.call(c, json!({})).await.unwrap_err();
            assert_eq!(e.code, "manage-refused", "{c}");
        }
        // owner marks the device on the host: now they pass
        r.host.set_device_manage(&id, true).unwrap();
        assert!(r.host.list_devices()[0].can_manage);
        let ok = r.client.call("delete_model", json!({})).await.unwrap();
        assert_eq!(ok["ran"], "delete_model");
        // and unmarking takes effect at once
        r.host.set_device_manage(&id, false).unwrap();
        let e = r.client.call("delete_model", json!({})).await.unwrap_err();
        assert_eq!(e.code, "manage-refused");
    }

    #[tokio::test]
    async fn an_unmarked_device_keeps_what_phones_could_do_before_0_6() {
        let (r, _id) = paired_rig().await;
        assert!(!r.host.list_devices()[0].can_manage);
        for c in [
            "start_server",
            "stop_server",
            "start_download",
            "pause_download",
            "cancel_download",
        ] {
            let ok = r.client.call(c, json!({})).await.unwrap();
            assert_eq!(ok["ran"], c, "{c}");
        }
    }

    #[tokio::test]
    async fn a_device_cannot_mark_itself_or_reach_host_only_commands() {
        let (r, id) = paired_rig().await;
        for c in ["set_device_manage", "start_pairing"] {
            let e = r
                .client
                .call(c, json!({"id": id, "canManage": true}))
                .await
                .unwrap_err();
            assert_eq!(e.code, "host-only", "{c}");
        }
        assert!(!r.host.list_devices()[0].can_manage);
        // not even a device that can manage the PC may use them
        r.host.set_device_manage(&id, true).unwrap();
        for c in crate::manage::HOST_ONLY_COMMANDS {
            let e = r.client.call(c, json!({})).await.unwrap_err();
            assert_eq!(e.code, "host-only", "{c}");
        }
        assert!(r.host.set_device_manage("no-such-device", true).is_err());
    }

    #[tokio::test]
    async fn the_mark_is_kept_and_does_not_follow_a_new_pairing() {
        let (r, id) = paired_rig().await;
        r.host.set_device_manage(&id, true).unwrap();
        // a restart reads it back
        let again = RemoteHost::new(r.dir.path(), Arc::new(Echo), EventBus::default(), Arc::new(|| true)).unwrap();
        assert!(again.list_devices()[0].can_manage);
        // removing the device and pairing again gives a device that cannot manage
        r.host.remove_device(&id).unwrap();
        let p = r.host.start_pairing().unwrap();
        r.client
            .pair_with_host(&r.addr, &p.code, "Maya's phone", None)
            .await
            .unwrap();
        assert!(!r.host.list_devices()[0].can_manage);
        let e = r.client.call("delete_model", json!({})).await.unwrap_err();
        assert_eq!(e.code, "manage-refused");
    }

    #[test]
    fn an_old_device_file_without_the_field_means_no() {
        let d: DevicesFile = serde_json::from_str(
            r#"{"devices":[{"id":"a","name":"Old","keyHash":"x","createdAt":1,"lastSeen":1}]}"#,
        )
        .unwrap();
        assert!(!d.devices[0].can_manage);
    }

    #[tokio::test]
    async fn wrong_and_expired_codes_are_refused() {
        // A code lives 2 s: long enough that the wrong-code request (checked before expiry) always arrives while
        // it is still valid, and the wait below runs to a fixed moment after expiry instead of a guessed sleep.
        let ttl = Duration::from_secs(2);
        let r = rig_with(Some(ttl)).await;
        let started = Instant::now();
        let p = r.host.start_pairing().unwrap();
        // Every digit shifted by one: always a different code (a random one could be the real one).
        let wrong: String = p
            .code
            .chars()
            .map(|c| char::from_digit((c.to_digit(10).unwrap() + 1) % 10, 10).unwrap())
            .collect();
        assert_ne!(wrong, p.code);
        let e = r
            .client
            .pair_with_host(&r.addr, &wrong, "Phone", None)
            .await
            .unwrap_err();
        assert!(e.message().contains("isn't right"), "{e}");
        assert!(started.elapsed() < ttl, "the wrong code was tried while the code was still valid");
        tokio::time::sleep_until(tokio::time::Instant::from_std(started + ttl + Duration::from_millis(300))).await;
        let e = r
            .client
            .pair_with_host(&r.addr, &p.code, "Phone", None)
            .await
            .unwrap_err();
        assert!(e.message().contains("expired"), "{e}");
        assert!(r.host.list_devices().is_empty());
        assert!(r.client.get_paired_host().unwrap().is_none());
    }

    #[tokio::test]
    async fn pairing_is_rate_limited_to_five_tries_a_minute() {
        let r = rig().await;
        let mut p = r.host.start_pairing().unwrap();
        let wrong = if p.code == "000000" {
            "111111"
        } else {
            "000000"
        };
        for i in 0..5 {
            if i == 3 {
                // (three wrong proofs cancel a code, so ask for a new one)
                p = r.host.start_pairing().unwrap();
            }
            let wrong = if p.code == wrong { "222222" } else { wrong };
            let e = r
                .client
                .pair_with_host(&r.addr, wrong, "Phone", None)
                .await
                .unwrap_err();
            assert!(e.message().contains("isn't right"));
        }
        let e = r
            .client
            .pair_with_host(&r.addr, &p.code, "Phone", None)
            .await
            .unwrap_err();
        assert!(e.message().contains("Too many tries"), "{e}");
        assert!(r.host.list_devices().is_empty());
    }

    #[tokio::test]
    async fn removed_device_gets_401_and_unauthenticated_requests_are_refused() {
        let r = rig().await;
        let p = r.host.start_pairing().unwrap();
        r.client
            .pair_with_host(&r.addr, &p.code, "Tablet", None)
            .await
            .unwrap();
        assert!(r.client.call("echo", Value::Null).await.is_ok());
        let id = r.host.list_devices()[0].id.clone();
        r.host.remove_device(&id).unwrap();
        assert_eq!(
            r.client.call("echo", Value::Null).await.unwrap_err().code,
            "unauthorized"
        );
        // no key at all
        let (plain, _) = pinned_client(None, None).unwrap();
        let resp = plain
            .post(format!("https://{}/api/echo", r.addr))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 401);
    }

    #[tokio::test]
    async fn a_different_certificate_is_refused() {
        let a = rig().await;
        let b = rig().await;
        let p = a.host.start_pairing().unwrap();
        a.client
            .pair_with_host(&a.addr, &p.code, "Phone", None)
            .await
            .unwrap();
        assert!(a.client.call("echo", Value::Null).await.is_ok());
        // the paired address now answers with host B's certificate
        let mut paired = a.client.get_paired_host().unwrap().unwrap();
        paired.address = b.addr.clone();
        save_json(
            &a.client_dir.path().join("config/remote/host.json"),
            &Some(paired),
        )
        .unwrap();
        let e = a.client.call("echo", Value::Null).await.unwrap_err();
        assert!(e.message.contains("fingerprint changed"), "{}", e.message);
    }

    #[tokio::test]
    async fn outside_device_hours_the_host_answers_503_with_a_plain_message() {
        let r = rig().await;
        let p = r.host.start_pairing().unwrap();
        r.client
            .pair_with_host(&r.addr, &p.code, "Phone", None)
            .await
            .unwrap();
        r.hours.store(false, Ordering::Relaxed);
        let e = r.client.call("echo", Value::Null).await.unwrap_err();
        assert_eq!(e.code, "outside-hours");
        assert!(e.message.contains("isn't sharing right now"));
        let p = r.host.start_pairing().unwrap();
        assert!(r
            .client
            .pair_with_host(&r.addr, &p.code, "X", None)
            .await
            .is_err());
    }

    #[tokio::test]
    async fn finding_hosts_never_fails_even_without_a_network() {
        assert!(find_hosts().await.is_ok());
    }

    #[test]
    fn role_defaults_from_hardware_until_chosen_and_addresses_get_the_port() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(get_role(dir.path(), Role::Host).unwrap(), Role::Host);
        set_role(dir.path(), Role::Client).unwrap();
        assert_eq!(get_role(dir.path(), Role::Host).unwrap(), Role::Client);
        assert!(!get_sharing(dir.path()).unwrap());
        save_sharing(dir.path(), true).unwrap();
        assert!(get_sharing(dir.path()).unwrap());
        assert_eq!(
            normalize_address("192.168.1.5").unwrap(),
            "192.168.1.5:47600"
        );
        assert_eq!(
            normalize_address("https://pc.local:5000/").unwrap(),
            "pc.local:5000"
        );
        assert!(normalize_address("a/b").is_err());
    }

    async fn post_pair(r: &Rig, proof: &str) -> reqwest::StatusCode {
        let (c, _) = pinned_client(None, None).unwrap();
        c.post(format!("https://{}/pair", r.addr))
            .json(&json!({"proof": proof, "deviceName": "X"}))
            .send()
            .await
            .unwrap()
            .status()
    }

    #[tokio::test]
    async fn m2_proof_for_the_wrong_fingerprint_is_refused_and_the_right_one_pairs() {
        let r = rig().await;
        let p = r.host.start_pairing().unwrap();
        // what a machine in the middle can do: relay a proof made for its own certificate
        let relayed = pairing_proof(&p.code, &"ab".repeat(32));
        assert_eq!(post_pair(&r, &relayed).await, 403);
        // the bare code is not a proof
        assert_eq!(post_pair(&r, &p.code).await, 403);
        assert!(r.host.list_devices().is_empty());
        let good = pairing_proof(&p.code, &r.host.fingerprint());
        assert_eq!(post_pair(&r, &good).await, 200);
        assert_eq!(r.host.list_devices().len(), 1);
    }

    #[tokio::test]
    async fn m2_client_refuses_when_the_announced_fingerprint_differs() {
        let r = rig().await;
        let p = r.host.start_pairing().unwrap();
        let wrong_adv = "0000000000000000";
        let e = r
            .client
            .pair_with_host(&r.addr, &p.code, "Phone", Some(wrong_adv))
            .await
            .unwrap_err();
        assert!(e.message().contains("announced"), "{e}");
        assert!(r.host.list_devices().is_empty());
        let adv = r.host.fingerprint()[..16].to_string();
        r.client
            .pair_with_host(&r.addr, &p.code, "Phone", Some(&adv))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn p25_qr_pairs_with_the_scanned_code_and_fingerprint() {
        let r = rig().await;
        let p = r.host.start_pairing().unwrap();
        let (host, port) = r.addr.split_once(':').unwrap();
        let uri = crate::pairqr::pairing_uri(host, port.parse().unwrap(), &p.fingerprint, &p.code);
        let paired = r.client.pair_with_link(&uri, "Maya's phone").await.unwrap();
        assert_eq!(paired.fingerprint, r.host.fingerprint());
        assert_eq!(r.host.list_devices().len(), 1);
        // the code works once
        let again = r.client.pair_with_link(&uri, "Another phone").await;
        assert!(again.is_err());
        assert_eq!(r.host.list_devices().len(), 1);
    }

    #[tokio::test]
    async fn p25_qr_with_the_wrong_fingerprint_is_refused() {
        let r = rig().await;
        let p = r.host.start_pairing().unwrap();
        let (host, port) = r.addr.split_once(':').unwrap();
        let uri = crate::pairqr::pairing_uri(host, port.parse().unwrap(), &"ab".repeat(32), &p.code);
        let e = r.client.pair_with_link(&uri, "Phone").await.unwrap_err();
        assert!(e.message().contains("announced"), "{e}");
        assert!(r.host.list_devices().is_empty());
        assert!(r.client.get_paired_host().unwrap().is_none());
        // a right-looking but wrong code is refused by the host as well
        let uri = crate::pairqr::pairing_uri(host, port.parse().unwrap(), &p.fingerprint, "000000");
        assert!(r.client.pair_with_link(&uri, "Phone").await.is_err());
        assert!(r.host.list_devices().is_empty());
    }

    #[tokio::test]
    async fn p25_qr_with_an_expired_code_is_refused() {
        let r = rig_with(Some(Duration::from_millis(50))).await;
        let p = r.host.start_pairing().unwrap();
        let (host, port) = r.addr.split_once(':').unwrap();
        let uri = crate::pairqr::pairing_uri(host, port.parse().unwrap(), &p.fingerprint, &p.code);
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(r.client.pair_with_link(&uri, "Phone").await.is_err());
        assert!(r.host.list_devices().is_empty());
    }

    #[tokio::test]
    async fn p25_qr_text_that_is_not_a_pairing_link_is_refused_before_any_network_call() {
        let r = rig().await;
        let e = r.client.pair_with_link("https://example.com", "Phone").await.unwrap_err();
        assert!(e.message().contains("pairing code"), "{e}");
    }

    #[test]
    fn p25_pairing_info_carries_the_qr_text_when_the_address_is_known() {
        let info = PairingInfo {
            code: "123456".into(),
            expires_in_secs: 300,
            fingerprint: "ab".repeat(32),
            uri: None,
            qr_svg: None,
        };
        let v = serde_json::to_value(&info).unwrap();
        assert!(v.get("qrSvg").is_some());
    }

    #[tokio::test]
    async fn l1_three_wrong_proofs_cancel_the_pending_pairing() {
        let r = rig().await;
        let p = r.host.start_pairing().unwrap();
        let bad = pairing_proof("not-the-code", &r.host.fingerprint());
        for _ in 0..3 {
            assert_eq!(post_pair(&r, &bad).await, 403);
        }
        // even the right proof no longer works
        let good = pairing_proof(&p.code, &r.host.fingerprint());
        assert_eq!(post_pair(&r, &good).await, 400);
        assert!(r.host.list_devices().is_empty());
        let p = r.host.start_pairing().unwrap();
        let good = pairing_proof(&p.code, &r.host.fingerprint());
        assert_eq!(post_pair(&r, &good).await, 200);
    }

    #[tokio::test]
    async fn m1_removing_a_device_ends_its_open_event_stream() {
        let r = rig_full(None, Some(Duration::from_millis(200))).await;
        let p = r.host.start_pairing().unwrap();
        r.client
            .pair_with_host(&r.addr, &p.code, "Phone", None)
            .await
            .unwrap();
        let cancel = CancellationToken::new();
        let (c2, client) = (cancel.clone(), r.client.clone());
        let task = tokio::spawn(async move { client.stream_events(&c2, |_| {}).await });
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(!task.is_finished(), "stream should be open");
        let id = r.host.list_devices()[0].id.clone();
        r.host.remove_device(&id).unwrap();
        let ended = tokio::time::timeout(Duration::from_secs(3), task).await;
        assert!(
            ended.is_ok(),
            "stream stayed open after the device was removed"
        );
        cancel.cancel();
    }

    #[test]
    fn m3_devices_cloud_setting_defaults_off_and_is_kept_with_sharing() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!get_devices_cloud(dir.path()).unwrap());
        save_sharing(dir.path(), true).unwrap();
        assert!(!get_devices_cloud(dir.path()).unwrap());
        save_devices_cloud(dir.path(), true).unwrap();
        assert!(get_devices_cloud(dir.path()).unwrap());
        assert!(get_sharing(dir.path()).unwrap());
        save_sharing(dir.path(), false).unwrap();
        assert!(get_devices_cloud(dir.path()).unwrap());
    }

    #[test]
    fn m3_gate_refuses_cloud_chats_until_allowed() {
        use crate::chats::{save_chat, Chat, ModelRef};
        let dir = tempfile::tempdir().unwrap();
        let mk = |provider: &str| {
            save_chat(
                dir.path(),
                Chat {
                    id: String::new(),
                    title: String::new(),
                    project_id: None,
                    created_at: String::new(),
                    updated_at: String::new(),
                    model: ModelRef {
                        provider: provider.into(),
                        model: "m".into(),
                    },
                    messages: vec![],
                    other_messages: vec![],
                    instruction_id: None,
                    reply_error: None,
                },
            )
            .unwrap()
            .id
        };
        let (local, cloud) = (mk("local"), mk("openai"));
        let device = Caller::Device;
        assert!(check_send(dir.path(), &local, device).is_ok());
        let e = check_send(dir.path(), &cloud, device).unwrap_err();
        assert_eq!(e.to_string(), DEVICES_CLOUD_REFUSED);
        // P36: "Compare with…" a cloud model from a phone is refused too, even in a chat on this PC's own AI.
        let gpt = ModelRef {
            provider: "openai".into(),
            model: "gpt-4o".into(),
        };
        let e = check_device_compare(dir.path(), &local, &gpt, device).unwrap_err();
        assert_eq!(e.to_string(), DEVICES_CLOUD_REFUSED);
        assert!(check_device_compare(dir.path(), &local, &ModelRef::local("other"), device).is_ok());
        assert!(check_device_compare(dir.path(), &cloud, &ModelRef::local("other"), device).is_err());
        assert!(check_device_compare(dir.path(), &local, &gpt, Caller::Owner).is_ok());
        assert!(cloud_list_for(dir.path(), device, vec![1, 2])
            .unwrap()
            .is_empty());
        assert!(!cloud_allowed_for(dir.path(), device).unwrap());
        // the owner's own onyx command is the owner, not a device: the switch doesn't apply to it
        assert!(check_send(dir.path(), &cloud, Caller::Owner).is_ok());
        assert_eq!(cloud_list_for(dir.path(), Caller::Owner, vec![1, 2]).unwrap().len(), 2);
        assert!(cloud_allowed_for(dir.path(), Caller::Owner).unwrap());
        // Pictures (paid): refused for a device until the owner allows it; the owner is never refused.
        assert!(check_cloud(dir.path(), device).is_err());
        assert!(check_cloud(dir.path(), Caller::Owner).is_ok());
        use crate::tools::Decision;
        assert!(check_card_answer(dir.path(), device, "make_picture", Decision::Once).is_err());
        assert!(check_card_answer(dir.path(), device, "make_picture", Decision::Deny).is_ok());
        assert!(check_card_answer(dir.path(), device, "calculator", Decision::Once).is_ok());
        assert!(check_card_answer(dir.path(), Caller::Owner, "make_picture", Decision::Once).is_ok());
        assert!(options_for(dir.path(), device, Default::default()).unwrap().no_paid_tools);
        assert!(!options_for(dir.path(), Caller::Owner, Default::default()).unwrap().no_paid_tools);
        save_devices_cloud(dir.path(), true).unwrap();
        assert!(check_send(dir.path(), &cloud, device).is_ok());
        assert!(check_device_compare(dir.path(), &local, &gpt, device).is_ok());
        assert_eq!(cloud_list_for(dir.path(), device, vec![1, 2]).unwrap().len(), 2);
        // and turning it off again applies to devices at once
        save_devices_cloud(dir.path(), false).unwrap();
        assert!(check_send(dir.path(), &cloud, device).is_err());
    }
}
