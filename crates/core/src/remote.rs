//! Using this PC from other devices (host) and using another PC from this one (client).
//!
//! Host: an HTTPS server (self-signed certificate) on port 47600 that answers the same commands as the app's own
//! screens, `POST /api/<command>`, plus `GET /api/events`. Each device pairs once with a 6-digit code and then
//! sends its own key; the host keeps only a SHA-256 hash of it. The client pins the host's certificate
//! fingerprint, so a different machine answering at the same address is refused.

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
}

/// Whether "Let other devices use this PC" is on.
pub fn get_sharing(app: &Path) -> Result<bool> {
    Ok(load_json::<SharingFile>(&app.join("config").join("remote").join("sharing.json"))?.enabled)
}

/// Saves the "Let other devices use this PC" switch.
pub fn save_sharing(app: &Path, enabled: bool) -> Result<()> {
    save_json(
        &app.join("config").join("remote").join("sharing.json"),
        &SharingFile { enabled },
    )
}

/// What "Let other devices use this PC" is doing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SharingStatus {
    pub enabled: bool,
    /// Where other devices connect (`ip:port`), once listening.
    pub port: Option<u16>,
    pub devices: usize,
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
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct DevicesFile {
    devices: Vec<DeviceRecord>,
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
}

/// What `start_pairing` shows on the host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingInfo {
    pub code: String,
    pub expires_in_secs: u64,
    /// SHA-256 of the host's certificate; the new device shows the same one.
    pub fingerprint: String,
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
        });
        Ok(PairingInfo {
            code,
            expires_in_secs: self.inner.pairing_ttl.as_secs(),
            fingerprint: self.fingerprint(),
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
            .map(|d| DeviceInfo {
                id: d.id.clone(),
                name: d.name.clone(),
                created_at: d.created_at,
                last_seen: d.last_seen,
            })
            .collect()
    }

    /// Unpairs a device: its key stops working at once.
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
    code: String,
    device_name: String,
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
            Some(p) if p.code != req.code.trim() => {
                return api_error(
                    StatusCode::FORBIDDEN,
                    "wrong-code",
                    "That code isn't right.",
                    Some("Check the 6 digits shown on the PC."),
                )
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
    if let Err(r) = authorize(&inner, &headers) {
        return r;
    }
    if let Some(r) = check_hours(&inner) {
        return r;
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
    if let Err(r) = authorize(&inner, &headers) {
        return r;
    }
    if let Some(r) = check_hours(&inner) {
        return r;
    }
    let rx = inner.bus.subscribe();
    let stream: std::pin::Pin<
        Box<dyn Stream<Item = std::result::Result<Event, std::convert::Infallible>> + Send>,
    > = Box::pin(futures_util::stream::unfold(rx, |mut rx| async move {
        loop {
            match rx.recv().await {
                Ok(ev) => {
                    return Some((
                        Ok(Event::default().event(ev.name).data(ev.payload.to_string())),
                        rx,
                    ))
                }
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    }));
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
    ) -> Result<PairedHost> {
        let address = normalize_address(address)?;
        let (client, seen) = pinned_client(None, Some(Duration::from_secs(15)))?;
        let resp = client
            .post(format!("https://{address}/pair"))
            .json(&json!({"code": code.trim(), "deviceName": device_name}))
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
                _ => Err(ApiError {
                    code: "unknown-command".into(),
                    message: "That isn't available from another device.".into(),
                    fix: None,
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
            .pair_with_host(&r.addr, &pairing.code, "Maya's phone")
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
            .pair_with_host(&r.addr, &pairing.code, "Other")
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

    #[tokio::test]
    async fn wrong_and_expired_codes_are_refused() {
        let r = rig_with(Some(Duration::from_millis(80))).await;
        let p = r.host.start_pairing().unwrap();
        let wrong = if p.code == "000000" {
            "111111"
        } else {
            "000000"
        };
        let e = r
            .client
            .pair_with_host(&r.addr, wrong, "Phone")
            .await
            .unwrap_err();
        assert!(e.message().contains("isn't right"), "{e}");
        tokio::time::sleep(Duration::from_millis(150)).await;
        let e = r
            .client
            .pair_with_host(&r.addr, &p.code, "Phone")
            .await
            .unwrap_err();
        assert!(e.message().contains("expired"), "{e}");
        assert!(r.host.list_devices().is_empty());
        assert!(r.client.get_paired_host().unwrap().is_none());
    }

    #[tokio::test]
    async fn pairing_is_rate_limited_to_five_tries_a_minute() {
        let r = rig().await;
        let p = r.host.start_pairing().unwrap();
        let wrong = if p.code == "000000" {
            "111111"
        } else {
            "000000"
        };
        for _ in 0..5 {
            let e = r
                .client
                .pair_with_host(&r.addr, wrong, "Phone")
                .await
                .unwrap_err();
            assert!(e.message().contains("isn't right"));
        }
        let e = r
            .client
            .pair_with_host(&r.addr, &p.code, "Phone")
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
            .pair_with_host(&r.addr, &p.code, "Tablet")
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
            .pair_with_host(&a.addr, &p.code, "Phone")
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
            .pair_with_host(&r.addr, &p.code, "Phone")
            .await
            .unwrap();
        r.hours.store(false, Ordering::Relaxed);
        let e = r.client.call("echo", Value::Null).await.unwrap_err();
        assert_eq!(e.code, "outside-hours");
        assert!(e.message.contains("isn't sharing right now"));
        let p = r.host.start_pairing().unwrap();
        assert!(r
            .client
            .pair_with_host(&r.addr, &p.code, "X")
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
}
