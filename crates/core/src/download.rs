//! P6: model downloads. One active download at a time, resumable, verified with SHA-256.
//! Also lists, deletes and moves the models on disk.

use crate::catalog::{split_part_name, CatalogModel, PackFile};
use crate::error::{OnyxError, Result};
use crate::secrets::{hf_token, SecretStore};
use crate::store::{load_json, save_json};
use crate::Progress;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;

const GIB: u64 = 1024 * 1024 * 1024;
const RUN: u8 = 0;
const PAUSE: u8 = 1;
const CANCEL: u8 = 2;

/// Where a download is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DownloadState {
    Queued,
    Downloading,
    Verifying,
    Paused,
    Done,
    Failed,
    Cancelled,
}

/// One download (a pack, which may have several files).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadItem {
    /// `<repo>/<first file>`.
    pub id: String,
    pub model_id: String,
    pub repo: String,
    pub file: String,
    pub parts: Vec<PackFile>,
    pub total_size: u64,
    pub done_bytes: u64,
    pub state: DownloadState,
    /// Moving average, bytes per second.
    pub speed_bps: u64,
    pub eta_secs: Option<u64>,
    /// Which file of the pack is being fetched, counting from 1 (0 before the first starts).
    #[serde(default)]
    pub file_index: u32,
    /// How many files the pack has.
    #[serde(default)]
    pub file_count: u32,
    pub error: Option<String>,
    /// Folder the files go to: `<models>/<repo-name>`.
    pub dest_dir: PathBuf,
    /// Files whose SHA-256 was checked on this PC, so they aren't hashed again on every start.
    #[serde(default)]
    pub verified: Vec<VerifiedFile>,
}

/// A finished file whose checksum was verified (size and modified time tell if it changed since).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifiedFile {
    pub name: String,
    pub size: u64,
    pub sha256: String,
    pub modified_ms: u128,
}

fn modified_ms(path: &Path) -> u128 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

/// What to download.
#[derive(Debug, Clone)]
pub struct DownloadRequest {
    pub model_id: String,
    pub repo: String,
    pub parts: Vec<PackFile>,
    pub models_dir: PathBuf,
    /// P37: a newer version of a model already on this PC. The files go beside the old ones (in
    /// `<models>/.onyx-updates/`) and are swapped in only after they were verified and started once.
    pub beside: bool,
}

impl DownloadRequest {
    /// Builds a request from a catalog model and one of its pack files.
    pub fn from_catalog(model: &CatalogModel, pack_file: &str, models_dir: &Path) -> Result<Self> {
        let pack = model
            .packs
            .iter()
            .find(|p| p.file == pack_file)
            .ok_or_else(|| OnyxError::NotFound("That version of the model isn't in the list any more. Refresh the model list and try again.".into()))?;
        Ok(DownloadRequest {
            model_id: model.id.clone(),
            repo: model.repo.clone(),
            parts: pack.parts.clone(),
            models_dir: models_dir.to_path_buf(),
            beside: false,
        })
    }
}

type UpdateFn = Arc<dyn Fn(&DownloadItem) + Send + Sync>;
type FreeFn = Arc<dyn Fn(&Path) -> Option<u64> + Send + Sync>;

struct Active {
    id: String,
    flag: Arc<AtomicU8>,
}

#[derive(Default)]
struct State {
    items: Vec<DownloadItem>,
    active: Option<Active>,
}

struct Inner {
    app_dir: PathBuf,
    hf_base: String,
    client: reqwest::Client,
    secrets: Arc<dyn SecretStore>,
    on_update: UpdateFn,
    free_space: FreeFn,
    state: Mutex<State>,
}

/// Runs and remembers downloads. Cheap to clone.
#[derive(Clone)]
pub struct DownloadManager {
    inner: Arc<Inner>,
}

pub(crate) fn downloads_file(app_dir: &Path) -> PathBuf {
    app_dir.join("config").join("downloads.json")
}

/// P37: the folder (inside the models folder) where a newer version of a model is fetched beside the old one.
pub const UPDATES_DIR: &str = ".onyx-updates";

/// The download id of a model update (kept apart from the id of the copy already on this PC).
pub fn update_download_id(repo: &str, first_file: &str) -> String {
    format!("update:{repo}/{first_file}")
}

/// Free bytes on the drive that holds `path` (walks up to the nearest folder that exists).
pub fn free_space_for(path: &Path) -> Option<u64> {
    let mut p = path.to_path_buf();
    while !p.exists() {
        if !p.pop() {
            return None;
        }
    }
    let p = p.canonicalize().ok()?;
    let disks = sysinfo::Disks::new_with_refreshed_list().ok()?;
    disks
        .iter()
        .filter(|d| p.starts_with(d.mount_point()))
        .max_by_key(|d| d.mount_point().as_os_str().len())
        .map(|d| d.available_space())
}

/// Plain-English error when `need` bytes do not fit in `free`.
pub fn check_space(need: u64, free: u64) -> Result<()> {
    if need > free {
        return Err(OnyxError::NoSpace {
            need_gib: need as f64 / GIB as f64,
            free_gib: free as f64 / GIB as f64,
        });
    }
    Ok(())
}

pub(crate) fn safe_relative(file: &str) -> Result<PathBuf> {
    let p = Path::new(file);
    let bad = file.is_empty()
        || p.is_absolute()
        || p.components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)));
    if bad || file.contains('\\') {
        return Err(OnyxError::Invalid(
            "That file name isn't safe to save.".into(),
        ));
    }
    Ok(p.to_path_buf())
}

pub(crate) fn part_path(dest: &Path) -> PathBuf {
    let mut n = dest.file_name().unwrap_or_default().to_os_string();
    n.push(".part");
    dest.with_file_name(n)
}

impl DownloadManager {
    /// A manager that talks to Hugging Face.
    pub fn new(
        app_dir: PathBuf,
        secrets: Arc<dyn SecretStore>,
        on_update: impl Fn(&DownloadItem) + Send + Sync + 'static,
    ) -> Result<Self> {
        Self::with_base(app_dir, crate::catalog::HF_BASE.into(), secrets, on_update)
    }

    /// A manager that talks to another server (tests).
    pub fn with_base(
        app_dir: PathBuf,
        hf_base: String,
        secrets: Arc<dyn SecretStore>,
        on_update: impl Fn(&DownloadItem) + Send + Sync + 'static,
    ) -> Result<Self> {
        Ok(DownloadManager {
            inner: Arc::new(Inner {
                app_dir,
                hf_base,
                client: crate::release::http_client()?,
                secrets,
                on_update: Arc::new(on_update),
                free_space: Arc::new(free_space_for),
                state: Mutex::new(State::default()),
            }),
        })
    }

    /// Replaces how free space is measured (tests).
    pub fn with_free_space(self, f: impl Fn(&Path) -> Option<u64> + Send + Sync + 'static) -> Self {
        let i = &self.inner;
        DownloadManager {
            inner: Arc::new(Inner {
                app_dir: i.app_dir.clone(),
                hf_base: i.hf_base.clone(),
                client: i.client.clone(),
                secrets: i.secrets.clone(),
                on_update: i.on_update.clone(),
                free_space: Arc::new(f),
                state: Mutex::new(State::default()),
            }),
        }
    }

    /// Picks up downloads that were running when the app was closed. Call once at start.
    pub fn resume_pending(&self) -> Result<()> {
        let saved: Vec<DownloadItem> = load_json(&downloads_file(&self.inner.app_dir))?;
        {
            let mut st = self.inner.state.lock().unwrap();
            st.items = saved
                .into_iter()
                .filter(|i| i.state != DownloadState::Cancelled)
                .map(|mut i| {
                    if matches!(
                        i.state,
                        DownloadState::Downloading
                            | DownloadState::Verifying
                            | DownloadState::Queued
                    ) {
                        i.state = DownloadState::Queued;
                        i.speed_bps = 0;
                        i.eta_secs = None;
                    }
                    i
                })
                .collect();
        }
        // Downloads from before the uninstall list existed are added to it too.
        for item in self.list_downloads() {
            manifest_add_item(&item);
        }
        self.inner.persist();
        Inner::pump(&self.inner);
        Ok(())
    }

    /// Adds a download to the queue (or resumes a paused or failed one).
    pub async fn start_download(&self, req: DownloadRequest) -> Result<DownloadItem> {
        if req.parts.is_empty() {
            return Err(OnyxError::Invalid(
                "There is nothing to download for that model yet.".into(),
            ));
        }
        if req.parts.iter().any(|p| p.sha256.len() != 64) {
            return Err(OnyxError::Invalid("We couldn't look up this file's checksum yet, so we can't check the download. Connect to the internet and refresh the model list, then try again.".into()));
        }
        let repo_name = req.repo.rsplit('/').next().unwrap_or(&req.repo).to_string();
        safe_relative(&repo_name)?;
        let dest_dir = if req.beside {
            req.models_dir.join(UPDATES_DIR).join(&repo_name)
        } else {
            req.models_dir.join(&repo_name)
        };
        // 0.8: two uploaders can use the same repository name for different files. Their folders would be the
        // same, so a second one is refused instead of overwriting (or "resuming") the other's files.
        {
            let st = self.inner.state.lock().unwrap();
            if let Some(other) = st.items.iter().find(|i| {
                i.dest_dir == dest_dir && !i.repo.eq_ignore_ascii_case(&req.repo) && dest_dir.is_dir()
            }) {
                return Err(OnyxError::Invalid(format!(
                    "A different model with the same name ({}) is already on this PC in the folder \"{repo_name}\". Delete that one first, then download this one.",
                    other.repo
                )));
            }
        }
        let mut remaining = 0u64;
        for p in &req.parts {
            let rel = safe_relative(&p.name)?;
            let dest = dest_dir.join(rel);
            let have = if dest.is_file() {
                std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0)
            } else {
                std::fs::metadata(part_path(&dest))
                    .map(|m| m.len())
                    .unwrap_or(0)
            };
            remaining += p.size.saturating_sub(have);
        }
        if remaining > 0 {
            if let Some(free) = (self.inner.free_space)(&dest_dir) {
                check_space(remaining + GIB, free)?;
            }
        }
        let id = if req.beside {
            update_download_id(&req.repo, &req.parts[0].name)
        } else {
            format!("{}/{}", req.repo, req.parts[0].name)
        };
        let file_count = req.parts.len() as u32;
        let item = {
            let mut st = self.inner.state.lock().unwrap();
            if let Some(existing) = st.items.iter_mut().find(|i| i.id == id) {
                if matches!(
                    existing.state,
                    DownloadState::Paused
                        | DownloadState::Failed
                        | DownloadState::Cancelled
                        | DownloadState::Done
                ) {
                    existing.state = DownloadState::Queued;
                    existing.error = None;
                    existing.dest_dir = dest_dir.clone();
                    if req.beside {
                        // A newer version again: the files to fetch are the ones just asked for.
                        existing.total_size = req.parts.iter().map(|p| p.size).sum();
                        existing.parts = req.parts.clone();
                        existing.file_count = file_count;
                        existing.done_bytes = 0;
                        existing.verified.clear();
                    }
                }
                existing.clone()
            } else {
                let item = DownloadItem {
                    id: id.clone(),
                    model_id: req.model_id,
                    repo: req.repo,
                    file: req.parts[0].name.clone(),
                    total_size: req.parts.iter().map(|p| p.size).sum(),
                    parts: req.parts,
                    done_bytes: 0,
                    state: DownloadState::Queued,
                    speed_bps: 0,
                    eta_secs: None,
                    file_index: 0,
                    file_count,
                    error: None,
                    dest_dir,
                    verified: Vec::new(),
                };
                st.items.push(item.clone());
                item
            }
        };
        // Onyx Studio owns these files from now on (the uninstaller may remove them).
        manifest_add_item(&item);
        self.inner.persist();
        (self.inner.on_update)(&item);
        Inner::pump(&self.inner);
        Ok(item)
    }

    /// Pauses a download; the partial file stays so it can continue later.
    pub fn pause_download(&self, id: &str) -> Result<()> {
        let mut notify = None;
        {
            let mut st = self.inner.state.lock().unwrap();
            if let Some(a) = st.active.as_ref().filter(|a| a.id == id) {
                a.flag.store(PAUSE, Ordering::SeqCst);
            } else if let Some(i) = st
                .items
                .iter_mut()
                .find(|i| i.id == id && i.state == DownloadState::Queued)
            {
                i.state = DownloadState::Paused;
                notify = Some(i.clone());
            } else if !st.items.iter().any(|i| i.id == id) {
                return Err(OnyxError::NotFound(
                    "That download isn't in the list.".into(),
                ));
            }
        }
        if let Some(i) = notify {
            self.inner.persist();
            (self.inner.on_update)(&i);
        }
        Ok(())
    }

    /// Cancels a download and deletes what was downloaded so far.
    pub fn cancel_download(&self, id: &str) -> Result<()> {
        let removed = {
            let mut st = self.inner.state.lock().unwrap();
            if let Some(a) = st.active.as_ref().filter(|a| a.id == id) {
                a.flag.store(CANCEL, Ordering::SeqCst);
                None
            } else {
                match st.items.iter().position(|i| i.id == id) {
                    Some(pos) => Some(st.items.remove(pos)),
                    None => {
                        return Err(OnyxError::NotFound(
                            "That download isn't in the list.".into(),
                        ))
                    }
                }
            }
        };
        if let Some(mut item) = removed {
            delete_partials(&item);
            manifest_forget_missing(&item);
            item.state = DownloadState::Cancelled;
            self.inner.persist();
            (self.inner.on_update)(&item);
        }
        Ok(())
    }

    /// All downloads, newest last.
    pub fn list_downloads(&self) -> Vec<DownloadItem> {
        self.inner.state.lock().unwrap().items.clone()
    }

    /// Whether a download is running right now.
    pub fn is_busy(&self) -> bool {
        self.inner.state.lock().unwrap().active.is_some()
    }

    /// Points saved downloads at a new models folder after the folder was moved.
    pub fn models_moved(&self, old: &Path, new: &Path) {
        {
            let mut st = self.inner.state.lock().unwrap();
            for i in st.items.iter_mut() {
                if let Ok(rest) = i.dest_dir.strip_prefix(old) {
                    i.dest_dir = new.join(rest);
                }
            }
        }
        self.inner.persist();
    }

    /// Waits until nothing is queued or running (tests and shutdown).
    pub async fn wait_idle(&self) {
        loop {
            let busy = {
                let st = self.inner.state.lock().unwrap();
                st.active.is_some() || st.items.iter().any(|i| i.state == DownloadState::Queued)
            };
            if !busy {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

fn delete_partials(item: &DownloadItem) {
    for p in &item.parts {
        let dest = item.dest_dir.join(&p.name);
        let _ = std::fs::remove_file(part_path(&dest));
    }
}

enum Outcome {
    Done,
    Paused,
    Cancelled,
}

impl Inner {
    fn persist(&self) {
        let items = self.state.lock().unwrap().items.clone();
        let _ = save_json(&downloads_file(&self.app_dir), &items);
    }

    /// Remembers that this file's checksum was verified (kept in downloads.json).
    fn record_verified(&self, id: &str, part: &PackFile, dest: &Path) {
        let entry = VerifiedFile {
            name: part.name.clone(),
            size: part.size,
            sha256: part.sha256.to_ascii_lowercase(),
            modified_ms: modified_ms(dest),
        };
        {
            let mut st = self.state.lock().unwrap();
            if let Some(i) = st.items.iter_mut().find(|i| i.id == id) {
                i.verified.retain(|v| v.name != entry.name);
                i.verified.push(entry);
            }
        }
        self.persist();
    }

    fn update(&self, id: &str, f: impl FnOnce(&mut DownloadItem)) {
        let snapshot = {
            let mut st = self.state.lock().unwrap();
            st.items.iter_mut().find(|i| i.id == id).map(|i| {
                f(i);
                i.clone()
            })
        };
        if let Some(i) = snapshot {
            (self.on_update)(&i);
        }
    }

    /// Starts the next queued download if none is running.
    fn pump(this: &Arc<Inner>) {
        let next = {
            let mut st = this.state.lock().unwrap();
            if st.active.is_some() {
                return;
            }
            let Some(item) = st
                .items
                .iter_mut()
                .find(|i| i.state == DownloadState::Queued)
            else {
                return;
            };
            item.state = DownloadState::Downloading;
            let id = item.id.clone();
            let flag = Arc::new(AtomicU8::new(RUN));
            st.active = Some(Active {
                id: id.clone(),
                flag: flag.clone(),
            });
            (id, flag)
        };
        let inner = this.clone();
        tokio::spawn(async move {
            let (id, flag) = next;
            inner.update(&id, |_| {});
            inner.persist();
            let result = inner.run(&id, &flag).await;
            let removed = {
                let mut st = inner.state.lock().unwrap();
                match &result {
                    Ok(Outcome::Cancelled) => st
                        .items
                        .iter()
                        .position(|i| i.id == id)
                        .map(|p| st.items.remove(p)),
                    _ => None,
                }
            };
            match result {
                Ok(Outcome::Done) => inner.update(&id, |i| {
                    i.state = DownloadState::Done;
                    i.file_index = i.file_count;
                    i.done_bytes = i.total_size;
                    i.speed_bps = 0;
                    i.eta_secs = Some(0);
                }),
                Ok(Outcome::Paused) => inner.update(&id, |i| {
                    i.state = DownloadState::Paused;
                    i.speed_bps = 0;
                    i.eta_secs = None;
                }),
                Ok(Outcome::Cancelled) => {
                    if let Some(mut item) = removed {
                        delete_partials(&item);
                        manifest_forget_missing(&item);
                        item.state = DownloadState::Cancelled;
                        (inner.on_update)(&item);
                    }
                }
                Err(e) => inner.update(&id, |i| {
                    i.state = DownloadState::Failed;
                    i.error = Some(e.message());
                    i.speed_bps = 0;
                    i.eta_secs = None;
                }),
            }
            inner.state.lock().unwrap().active = None;
            inner.persist();
            Inner::pump(&inner);
        });
    }

    async fn run(&self, id: &str, flag: &Arc<AtomicU8>) -> Result<Outcome> {
        let item = self
            .state
            .lock()
            .unwrap()
            .items
            .iter()
            .find(|i| i.id == id)
            .cloned()
            .ok_or(OnyxError::Cancelled)?;
        let mut base = 0u64;
        let mut meter = SpeedMeter::default();
        for (n, part) in item.parts.iter().enumerate() {
            self.update(id, |i| {
                i.file_index = n as u32 + 1;
                i.file_count = item.parts.len() as u32;
            });
            let dest = item.dest_dir.join(safe_relative(&part.name)?);
            if let Some(parent) = dest.parent() {
                tokio::fs::create_dir_all(parent).await?;
            }
            if dest.is_file() && std::fs::metadata(&dest)?.len() == part.size {
                // A file of the right size is only trusted if it was verified here, unchanged since, or
                // hashes correctly now (hashed once, then remembered).
                let known = item.verified.iter().any(|v| {
                    v.name == part.name
                        && v.size == part.size
                        && v.sha256.eq_ignore_ascii_case(&part.sha256)
                        && v.modified_ms == modified_ms(&dest)
                });
                let ok = if known {
                    true
                } else {
                    self.update(id, |i| i.state = DownloadState::Verifying);
                    let (d, f2) = (dest.clone(), flag.clone());
                    let hashed = tokio::task::spawn_blocking(move || -> Result<Option<String>> {
                        let mut file = std::fs::File::open(&d)?;
                        let mut h = Sha256::new();
                        let mut buf = vec![0u8; 1 << 20];
                        loop {
                            if f2.load(Ordering::SeqCst) != RUN {
                                return Ok(None);
                            }
                            let r = file.read(&mut buf)?;
                            if r == 0 {
                                break;
                            }
                            h.update(&buf[..r]);
                        }
                        Ok(Some(hex::encode(h.finalize())))
                    })
                    .await
                    .map_err(|e| OnyxError::Tool(e.to_string()))??;
                    self.update(id, |i| i.state = DownloadState::Downloading);
                    match hashed {
                        None => {
                            return Ok(if flag.load(Ordering::SeqCst) == CANCEL {
                                Outcome::Cancelled
                            } else {
                                Outcome::Paused
                            })
                        }
                        Some(d) if d.eq_ignore_ascii_case(&part.sha256) => {
                            self.record_verified(id, part, &dest);
                            true
                        }
                        Some(_) => false,
                    }
                };
                if ok {
                    base += part.size;
                    self.update(id, |i| i.done_bytes = base);
                    continue;
                }
                // Same size but not the file we expected: throw it away and download it properly.
                let _ = std::fs::remove_file(&dest);
            }
            let url = format!("{}/{}/resolve/main/{}", self.hf_base, item.repo, part.name);
            match self
                .fetch_file(id, &url, &dest, part, base, flag, &mut meter)
                .await?
            {
                Outcome::Done => base += part.size,
                other => return Ok(other),
            }
        }
        Ok(Outcome::Done)
    }

    #[allow(clippy::too_many_arguments)]
    async fn fetch_file(
        &self,
        id: &str,
        url: &str,
        dest: &Path,
        part: &PackFile,
        base: u64,
        flag: &Arc<AtomicU8>,
        meter: &mut SpeedMeter,
    ) -> Result<Outcome> {
        let partial = part_path(dest);
        let total_all = self
            .state
            .lock()
            .unwrap()
            .items
            .iter()
            .find(|i| i.id == id)
            .map(|i| i.total_size)
            .unwrap_or(part.size);

        let stop = |flag: &AtomicU8| match flag.load(Ordering::SeqCst) {
            PAUSE => Some(Outcome::Paused),
            CANCEL => Some(Outcome::Cancelled),
            _ => None,
        };

        // Re-hash what is already on disk.
        let mut hasher = Sha256::new();
        let mut have = 0u64;
        if partial.is_file() {
            self.update(id, |i| i.state = DownloadState::Verifying);
            let p = partial.clone();
            let f2 = flag.clone();
            let hashed = tokio::task::spawn_blocking(move || -> Result<Option<(Sha256, u64)>> {
                let mut file = std::fs::File::open(&p)?;
                let mut h = Sha256::new();
                let mut n = 0u64;
                let mut buf = vec![0u8; 1 << 20];
                loop {
                    if f2.load(Ordering::SeqCst) != RUN {
                        return Ok(None);
                    }
                    let r = file.read(&mut buf)?;
                    if r == 0 {
                        break;
                    }
                    h.update(&buf[..r]);
                    n += r as u64;
                }
                Ok(Some((h, n)))
            })
            .await
            .map_err(|e| OnyxError::Tool(e.to_string()))??;
            self.update(id, |i| i.state = DownloadState::Downloading);
            match hashed {
                Some((h, n)) => {
                    hasher = h;
                    have = n;
                }
                None => return Ok(stop(flag).unwrap_or(Outcome::Paused)),
            }
            if have > part.size {
                let _ = tokio::fs::remove_file(&partial).await;
                hasher = Sha256::new();
                have = 0;
            }
        }

        if have < part.size {
            let mut req = self.client.get(url);
            if let Some(t) = hf_token(self.secrets.as_ref()) {
                req = req.bearer_auth(t);
            }
            if have > 0 {
                req = req.header(reqwest::header::RANGE, format!("bytes={have}-"));
            }
            let resp = req.send().await?;
            if let Some(o) = stop(flag) {
                if matches!(o, Outcome::Cancelled) {
                    let _ = tokio::fs::remove_file(&partial).await;
                }
                return Ok(o);
            }
            let status = resp.status();
            if have > 0 && status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
                let _ = tokio::fs::remove_file(&partial).await;
                return Box::pin(self.fetch_file(id, url, dest, part, base, flag, meter)).await;
            }
            if status == reqwest::StatusCode::UNAUTHORIZED
                || status == reqwest::StatusCode::FORBIDDEN
            {
                return Err(OnyxError::Invalid("Hugging Face wouldn't let us download that model. It may need you to accept its terms on the Hugging Face website and add your Hugging Face token in Settings.".into()));
            }
            let resp = resp.error_for_status()?;
            let resumed = status == reqwest::StatusCode::PARTIAL_CONTENT;
            if !resumed {
                hasher = Sha256::new();
                have = 0;
            }
            let mut file = tokio::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .append(resumed)
                .truncate(!resumed)
                .open(&partial)
                .await?;
            let mut stream = resp.bytes_stream();
            let mut last = Instant::now() - Duration::from_secs(1);
            while let Some(chunk) = stream.next().await {
                let chunk = chunk?;
                hasher.update(&chunk);
                file.write_all(&chunk).await?;
                have += chunk.len() as u64;
                if let Some(o) = stop(flag) {
                    file.flush().await?;
                    drop(file);
                    if matches!(o, Outcome::Cancelled) {
                        let _ = tokio::fs::remove_file(&partial).await;
                    }
                    return Ok(o);
                }
                if last.elapsed() >= Duration::from_millis(400) {
                    last = Instant::now();
                    let done = base + have;
                    let speed = meter.sample(done);
                    let eta = total_all.saturating_sub(done).checked_div(speed);
                    self.update(id, |i| {
                        i.done_bytes = done;
                        i.speed_bps = speed;
                        i.eta_secs = eta;
                    });
                }
            }
            file.flush().await?;
            drop(file);
        }

        let digest = hex::encode(hasher.finalize());
        if have != part.size || !digest.eq_ignore_ascii_case(&part.sha256) {
            let _ = tokio::fs::remove_file(&partial).await;
            return Err(OnyxError::Damaged);
        }
        tokio::fs::rename(&partial, dest).await?;
        self.record_verified(id, part, dest);
        self.update(id, |i| i.done_bytes = base + part.size);
        Ok(Outcome::Done)
    }
}

/// Speed over roughly the last five seconds.
#[derive(Default)]
struct SpeedMeter {
    samples: VecDeque<(Instant, u64)>,
}

impl SpeedMeter {
    fn sample(&mut self, bytes: u64) -> u64 {
        self.sample_at(Instant::now(), bytes)
    }

    fn sample_at(&mut self, now: Instant, bytes: u64) -> u64 {
        self.samples.push_back((now, bytes));
        while self.samples.len() > 2
            && now.duration_since(self.samples[0].0) > Duration::from_secs(5)
        {
            self.samples.pop_front();
        }
        let (t0, b0) = self.samples[0];
        let secs = now.duration_since(t0).as_secs_f64();
        if secs <= 0.0 {
            0
        } else {
            (bytes.saturating_sub(b0) as f64 / secs) as u64
        }
    }
}

// ---------- the list of files Onyx Studio downloaded ----------

/// Name of the list kept in the models folder: one path per line, relative to that folder, with `/`.
/// The uninstaller deletes only files named here, so it never touches a model you put there yourself.
pub const MANIFEST_NAME: &str = ".onyx-models.txt";

static MANIFEST_LOCK: Mutex<()> = Mutex::new(());

/// The list of downloaded files for this models folder (empty when there is none).
pub fn manifest_read(models_dir: &Path) -> Vec<String> {
    std::fs::read_to_string(models_dir.join(MANIFEST_NAME))
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect()
}

fn manifest_write(models_dir: &Path, lines: &[String]) -> Result<()> {
    std::fs::create_dir_all(models_dir)?;
    let mut text = lines.join("\n");
    if !text.is_empty() {
        text.push('\n');
    }
    let tmp = models_dir.join(format!("{MANIFEST_NAME}.tmp"));
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, models_dir.join(MANIFEST_NAME))?;
    Ok(())
}

/// Adds files (paths relative to the models folder) to the list; ones already there are kept once.
pub fn manifest_add(models_dir: &Path, rels: &[String]) -> Result<()> {
    let _g = MANIFEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut lines = manifest_read(models_dir);
    let before = lines.len();
    for r in rels {
        if safe_relative(r).is_ok() && !lines.contains(r) {
            lines.push(r.clone());
        }
    }
    if lines.len() != before || !models_dir.join(MANIFEST_NAME).exists() {
        manifest_write(models_dir, &lines)?;
    }
    Ok(())
}

/// Takes files off the list (after they were deleted).
pub fn manifest_remove(models_dir: &Path, rels: &[String]) -> Result<()> {
    let _g = MANIFEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let lines = manifest_read(models_dir);
    let kept: Vec<String> = lines
        .iter()
        .filter(|l| !rels.contains(l))
        .cloned()
        .collect();
    if kept.len() != lines.len() {
        manifest_write(models_dir, &kept)?;
    }
    Ok(())
}

/// The models folder and the list entries (`<repo folder>/<file>`) of a download.
fn item_manifest_entries(item: &DownloadItem) -> Option<(PathBuf, Vec<String>)> {
    let models_dir = item.dest_dir.parent()?.to_path_buf();
    // A version fetched beside the old one is not on the list until it has been swapped in.
    if models_dir.file_name().is_some_and(|n| n == UPDATES_DIR) {
        return None;
    }
    let repo_dir = item.dest_dir.file_name()?.to_string_lossy().to_string();
    Some((
        models_dir,
        item.parts
            .iter()
            .map(|p| format!("{repo_dir}/{}", p.name))
            .collect(),
    ))
}

fn manifest_add_item(item: &DownloadItem) {
    if let Some((dir, rels)) = item_manifest_entries(item) {
        let _ = manifest_add(&dir, &rels);
    }
}

/// After a cancel: drop the entries of files that are not on disk (finished files stay listed).
fn manifest_forget_missing(item: &DownloadItem) {
    if let Some((dir, rels)) = item_manifest_entries(item) {
        let gone: Vec<String> = rels
            .into_iter()
            .filter(|r| !dir.join(r).exists() && !part_path(&dir.join(r)).exists())
            .collect();
        let _ = manifest_remove(&dir, &gone);
    }
}

// ---------- models on disk ----------

/// A model found in the models folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalModel {
    /// Path of the first file relative to the models folder, with `/`.
    pub id: String,
    /// File name of the first part.
    pub file: String,
    /// Full path of the first part (give this to Basalt).
    pub path: PathBuf,
    /// Total size of all parts.
    pub size: u64,
    /// The catalog model it matches, if any.
    pub catalog_id: Option<String>,
    /// P29: a model the user already had and Onyx Studio only uses ("yours"): deleting it needs a clear confirm.
    #[serde(default)]
    pub adopted: bool,
    /// P29: what to call an adopted model that is not in the catalog ("Added by me").
    #[serde(default)]
    pub name: Option<String>,
    /// P29: `Some(true)` once the files were checked against the official pack.
    #[serde(default)]
    pub official: Option<bool>,
}

fn walk_basalt(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        // Hidden folders (the `.onyx-updates` staging folder) never hold models in the list.
        let hidden = e.file_name().to_string_lossy().starts_with('.');
        if p.is_dir() {
            if depth < 3 && !hidden {
                walk_basalt(&p, depth + 1, out);
            }
        } else if p
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("basalt"))
        {
            out.push(p);
        }
    }
}

/// Scans the models folder for `.basalt` files; numbered parts become one model.
pub fn list_local_models(models_dir: &Path, catalog: &[CatalogModel]) -> Vec<LocalModel> {
    let mut files = Vec::new();
    walk_basalt(models_dir, 0, &mut files);
    files.sort();
    let mut out: Vec<(String, LocalModel)> = Vec::new();
    for f in files {
        let name = f.file_name().unwrap().to_string_lossy().to_string();
        let dir = f.parent().unwrap().to_path_buf();
        let size = std::fs::metadata(&f).map(|m| m.len()).unwrap_or(0);
        let key = match split_part_name(&name) {
            Some((stem, _)) => format!("{}|{stem}", dir.display()),
            None => format!("{}|{name}", dir.display()),
        };
        if let Some((_, m)) = out.iter_mut().find(|(k, _)| *k == key) {
            m.size += size;
            continue;
        }
        let rel = f
            .strip_prefix(models_dir)
            .unwrap_or(&f)
            .to_string_lossy()
            .replace('\\', "/");
        let catalog_id = match_catalog_in(&name, size, catalog);
        out.push((
            key,
            LocalModel {
                id: rel,
                file: name,
                path: f,
                size,
                catalog_id,
                adopted: false,
                name: None,
                official: None,
            },
        ));
    }
    out.into_iter().map(|(_, m)| m).collect()
}

/// The catalog model a local file belongs to. When several models list a part with that file name (the same
/// repository name under two uploaders), the file's size decides; if it can't, the file is left unmatched rather
/// than given to the wrong model.
fn match_catalog_in(file_name: &str, size: u64, catalog: &[CatalogModel]) -> Option<String> {
    let part_of = |m: &CatalogModel| {
        m.packs
            .iter()
            .flat_map(|p| p.parts.iter())
            .find(|f| f.name.rsplit('/').next() == Some(file_name))
            .map(|f| f.size)
    };
    let mut hits: Vec<(&CatalogModel, u64)> = catalog
        .iter()
        .filter_map(|m| part_of(m).map(|s| (m, s)))
        .collect();
    if hits.len() > 1 && size > 0 && hits.iter().any(|(_, s)| *s == size) {
        hits.retain(|(_, s)| *s == size);
    }
    match hits.len() {
        1 => return Some(hits[0].0.id.clone()),
        0 => {}
        _ => return None,
    }
    let norm = |s: &str| {
        s.chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_lowercase())
            .collect::<String>()
    };
    let n = norm(file_name);
    catalog
        .iter()
        .filter(|m| n.starts_with(&norm(crate::catalog::short_id(&m.id))))
        .max_by_key(|m| crate::catalog::short_id(&m.id).len())
        .map(|m| m.id.clone())
}

/// The models in Onyx's models folder plus the ones the user adopted from other folders (P29).
/// A model in the models folder that was adopted is marked `adopted` too.
pub fn list_local_models_adopted(
    app: &Path,
    models_dir: &Path,
    catalog: &[CatalogModel],
) -> Vec<LocalModel> {
    let mut out = list_local_models(models_dir, catalog);
    let rec = crate::discover::load_record(app);
    for a in &rec.models {
        let first = PathBuf::from(&a.id);
        if !first.is_file() {
            continue;
        }
        if let Some(m) = out.iter_mut().find(|m| m.path == first) {
            m.adopted = true;
            m.name = a.name.clone();
            m.official = a.official;
            continue;
        }
        out.push(LocalModel {
            id: a.id.clone(),
            file: first
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string(),
            path: first,
            size: a
                .files
                .iter()
                .map(|f| std::fs::metadata(f).map(|m| m.len()).unwrap_or(0))
                .sum(),
            catalog_id: a.catalog_id.clone(),
            adopted: true,
            name: a.name.clone(),
            official: a.official,
        });
    }
    out
}

/// Deletes a model. An adopted ("yours") model is deleted only when `confirmed` says the person
/// accepted "This deletes the file from your disk"; only the files Onyx recorded are removed and
/// the folders around them are left alone.
pub fn delete_model_checked(
    app: &Path,
    models_dir: &Path,
    id: &str,
    confirmed: bool,
) -> Result<()> {
    let rec = crate::discover::load_record(app);
    let as_path = {
        let p = Path::new(id);
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            models_dir.join(id)
        }
    };
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let wanted = canon(&as_path);
    let Some(a) = rec
        .models
        .iter()
        .find(|m| m.files.iter().any(|f| canon(f) == wanted))
    else {
        return delete_model(models_dir, id);
    };
    if !confirmed {
        return Err(OnyxError::Invalid(
            "This deletes the file from your disk. Confirm to delete it.".into(),
        ));
    }
    let rels: Vec<String> = a
        .files
        .iter()
        .filter_map(|f| f.strip_prefix(models_dir).ok())
        .map(|r| r.to_string_lossy().replace('\\', "/"))
        .collect();
    for f in &a.files {
        match std::fs::remove_file(f) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    let _ = manifest_remove(models_dir, &rels);
    crate::discover::forget_model(app, &a.id.clone())
}

/// Deletes a model's files (all parts) and its folder if that is left empty.
pub fn delete_model(models_dir: &Path, id: &str) -> Result<()> {
    let rel = safe_relative(id)
        .map_err(|_| OnyxError::NotFound("That model isn't in your models folder.".into()))?;
    let first = models_dir.join(&rel);
    if !first.is_file() {
        return Err(OnyxError::NotFound(
            "That model isn't in your models folder.".into(),
        ));
    }
    let dir = first.parent().unwrap().to_path_buf();
    let name = first.file_name().unwrap().to_string_lossy().to_string();
    let mut doomed = vec![first.clone()];
    if let Some((stem, _)) = split_part_name(&name) {
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().to_string();
                if e.path() != first && split_part_name(&n).is_some_and(|(s, _)| s == stem) {
                    doomed.push(e.path());
                }
            }
        }
    }
    let rels: Vec<String> = doomed
        .iter()
        .filter_map(|f| f.strip_prefix(models_dir).ok())
        .map(|r| r.to_string_lossy().replace('\\', "/"))
        .collect();
    for f in doomed {
        std::fs::remove_file(f)?;
    }
    let _ = manifest_remove(models_dir, &rels);
    if dir != models_dir
        && std::fs::read_dir(&dir)
            .map(|mut r| r.next().is_none())
            .unwrap_or(false)
    {
        let _ = std::fs::remove_dir(&dir);
    }
    Ok(())
}

fn all_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            all_files(&p, out);
        } else {
            out.push(p);
        }
    }
}

/// Moves the models folder: copies file by file with progress, checks sizes, then deletes the old copies.
pub fn move_models_folder(old: &Path, new: &Path, progress: &dyn Fn(Progress)) -> Result<()> {
    move_models_folder_cancellable(old, new, progress, &AtomicBool::new(false))
}

/// [`move_models_folder`] that stops when `cancel` is set. Cancelling removes only what was copied into the
/// new folder (and the folders made for it), never touches the old folder, and returns `Cancelled`.
/// Once every copy has been checked and the old files are being deleted, it is too late to cancel.
pub fn move_models_folder_cancellable(
    old: &Path,
    new: &Path,
    progress: &dyn Fn(Progress),
    cancel: &AtomicBool,
) -> Result<()> {
    let same_place = || {
        OnyxError::Invalid("Choose a different folder, outside the current models folder.".into())
    };
    // Create the new folder first, then compare the real places (links and upper/lower-case spellings resolved),
    // so moving a folder onto itself can never delete the models.
    let existed = new.exists();
    std::fs::create_dir_all(new)?;
    let (old_real, new_real) = (
        std::fs::canonicalize(old).unwrap_or_else(|_| old.to_path_buf()),
        std::fs::canonicalize(new)?,
    );
    if old_real == new_real || new_real.starts_with(&old_real) || old_real.starts_with(&new_real) {
        if !existed {
            let _ = std::fs::remove_dir(new);
        }
        return Err(same_place());
    }
    let (old, new) = (old_real.as_path(), new_real.as_path());
    let mut files = Vec::new();
    all_files(old, &mut files);
    // What each file weighs before copying; the originals are deleted only if the copies match.
    let sizes: Vec<u64> = files
        .iter()
        .map(|f| std::fs::metadata(f).map(|m| m.len()).unwrap_or(0))
        .collect();
    let total: u64 = sizes.iter().sum();
    // Never overwrite: if the new folder already holds a file at any path this move would write, refuse now,
    // before anything is copied, so a cancel or failure can only ever remove files this move made.
    if files.iter().any(|f| {
        new.join(f.strip_prefix(old).unwrap_or(f))
            .symlink_metadata()
            .is_ok()
    }) {
        if !existed {
            let _ = std::fs::remove_dir(new);
        }
        return Err(OnyxError::Invalid(
            "The new folder already has files with the same names as your models. Choose an empty folder.".into(),
        ));
    }
    if let Some(free) = free_space_for(new) {
        check_space(total + GIB, free)?;
    }
    let mut done = 0u64;
    let mut copied: Vec<PathBuf> = Vec::new();
    // Folders this move made inside the new folder (the new folder itself too when it did not exist),
    // so a cancel can leave the destination as it was.
    let mut made_dirs: Vec<PathBuf> = Vec::new();
    let mut last = Instant::now() - Duration::from_secs(1);
    let undo = |copied: &[PathBuf], made_dirs: &[PathBuf]| {
        for c in copied {
            let _ = std::fs::remove_file(c);
        }
        for d in made_dirs.iter().rev() {
            let _ = std::fs::remove_dir(d);
        }
        if !existed {
            let _ = std::fs::remove_dir(new);
        }
    };
    for f in &files {
        if cancel.load(Ordering::SeqCst) {
            undo(&copied, &made_dirs);
            return Err(OnyxError::Cancelled);
        }
        let rel = f.strip_prefix(old).unwrap_or(f);
        let target = new.join(rel);
        if let Some(parent) = target.parent() {
            let mut missing = Vec::new();
            let mut cur = Some(parent);
            while let Some(d) = cur {
                if d == new || d.exists() {
                    break;
                }
                missing.push(d.to_path_buf());
                cur = d.parent();
            }
            std::fs::create_dir_all(parent)?;
            missing.reverse();
            made_dirs.extend(missing);
        }
        // `create_new` refuses to touch a file that appeared since the check; the target joins `copied` only
        // once this move has made it, and before its first byte is written, so every undo removes it.
        let mut dst = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
        {
            Ok(file) => file,
            Err(e) => {
                undo(&copied, &made_dirs);
                return Err(e.into());
            }
        };
        copied.push(target.clone());
        let result = (|| -> Result<()> {
            let mut src = std::fs::File::open(f)?;
            let mut buf = vec![0u8; 4 << 20];
            loop {
                if cancel.load(Ordering::SeqCst) {
                    return Err(OnyxError::Cancelled);
                }
                let n = src.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                dst.write_all(&buf[..n])?;
                done += n as u64;
                if last.elapsed() >= Duration::from_millis(250) {
                    last = Instant::now();
                    progress(Progress::new(
                        "move-models",
                        "copy",
                        done,
                        total,
                        "Moving your models",
                    ));
                }
            }
            dst.sync_all()?;
            if std::fs::metadata(&target)?.len() != std::fs::metadata(f)?.len() {
                return Err(OnyxError::Damaged);
            }
            Ok(())
        })();
        if let Err(e) = result {
            // Leave the old folder untouched; remove what this move copied (including this partial file).
            drop(dst);
            undo(&copied, &made_dirs);
            return Err(e);
        }
    }
    for (target, size) in copied.iter().zip(&sizes) {
        let got = std::fs::metadata(target).map(|m| m.len()).unwrap_or(0);
        if got != *size || (*size > 0 && got == 0) {
            undo(&copied, &made_dirs);
            return Err(OnyxError::Damaged);
        }
    }
    if cancel.load(Ordering::SeqCst) {
        undo(&copied, &made_dirs);
        return Err(OnyxError::Cancelled);
    }
    for f in &files {
        std::fs::remove_file(f)?;
    }
    remove_empty_dirs(old);
    progress(Progress::new(
        "move-models",
        "done",
        total,
        total,
        "Your models are in their new folder",
    ));
    Ok(())
}

fn remove_empty_dirs(dir: &Path) {
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            if e.path().is_dir() {
                remove_empty_dirs(&e.path());
                let _ = std::fs::remove_dir(e.path());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::MemoryStore;
    use std::sync::atomic::AtomicUsize;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

    fn sha(data: &[u8]) -> String {
        hex::encode(Sha256::digest(data))
    }

    /// Serves `data`, honouring `Range: bytes=N-`, and counts requests and ranges.
    struct RangeServer {
        data: Vec<u8>,
        ranges: Arc<Mutex<Vec<String>>>,
        hits: Arc<AtomicUsize>,
        delay: Duration,
    }

    impl Respond for RangeServer {
        fn respond(&self, req: &Request) -> ResponseTemplate {
            self.hits.fetch_add(1, Ordering::SeqCst);
            let t = match req.headers.get("range").and_then(|v| v.to_str().ok()) {
                Some(r) => {
                    self.ranges.lock().unwrap().push(r.to_string());
                    let start: usize = r
                        .trim_start_matches("bytes=")
                        .trim_end_matches('-')
                        .parse()
                        .unwrap();
                    ResponseTemplate::new(206).set_body_bytes(self.data[start..].to_vec())
                }
                None => ResponseTemplate::new(200).set_body_bytes(self.data.clone()),
            };
            t.set_delay(self.delay)
        }
    }

    struct Fixture {
        server: MockServer,
        dir: tempfile::TempDir,
        ranges: Arc<Mutex<Vec<String>>>,
        hits: Arc<AtomicUsize>,
        data: Vec<u8>,
    }

    async fn fixture(delay_ms: u64) -> Fixture {
        let server = MockServer::start().await;
        let data: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        let ranges = Arc::new(Mutex::new(Vec::new()));
        let hits = Arc::new(AtomicUsize::new(0));
        Mock::given(method("GET"))
            .and(path("/me/Tiny-Basalt/resolve/main/Tiny-NVFP4.basalt"))
            .respond_with(RangeServer {
                data: data.clone(),
                ranges: ranges.clone(),
                hits: hits.clone(),
                delay: Duration::from_millis(delay_ms),
            })
            .mount(&server)
            .await;
        Fixture {
            server,
            dir: tempfile::tempdir().unwrap(),
            ranges,
            hits,
            data,
        }
    }

    fn manager(f: &Fixture) -> (DownloadManager, Arc<Mutex<Vec<DownloadItem>>>) {
        let events = Arc::new(Mutex::new(Vec::new()));
        let e2 = events.clone();
        let m = DownloadManager::with_base(
            f.dir.path().join("app"),
            f.server.uri(),
            Arc::new(MemoryStore::default()),
            move |i| e2.lock().unwrap().push(i.clone()),
        )
        .unwrap()
        .with_free_space(|_| Some(100 * GIB));
        (m, events)
    }

    fn request(f: &Fixture, sha256: String) -> DownloadRequest {
        DownloadRequest {
            beside: false,
            model_id: "Tiny".into(),
            repo: "me/Tiny-Basalt".into(),
            parts: vec![PackFile {
                name: "Tiny-NVFP4.basalt".into(),
                size: f.data.len() as u64,
                sha256,
            }],
            models_dir: f.dir.path().join("models"),
        }
    }

    #[tokio::test]
    async fn full_download_is_verified_and_reported() {
        let f = fixture(0).await;
        let (m, events) = manager(&f);
        let item = m.start_download(request(&f, sha(&f.data))).await.unwrap();
        m.wait_idle().await;
        let done = m
            .list_downloads()
            .into_iter()
            .find(|i| i.id == item.id)
            .unwrap();
        assert_eq!(done.state, DownloadState::Done, "{:?}", done.error);
        let file = f.dir.path().join("models/Tiny-Basalt/Tiny-NVFP4.basalt");
        assert_eq!(std::fs::read(&file).unwrap(), f.data);
        assert!(!part_path(&file).exists());
        assert!(events
            .lock()
            .unwrap()
            .iter()
            .any(|i| i.state == DownloadState::Done));
        // State is saved for the next start.
        let saved: Vec<DownloadItem> =
            load_json(&downloads_file(&f.dir.path().join("app"))).unwrap();
        assert_eq!(saved[0].state, DownloadState::Done);
    }

    #[tokio::test]
    async fn p37_an_update_downloads_beside_the_old_copy_and_stays_out_of_the_lists() {
        let f = fixture(0).await;
        let (m, _) = manager(&f);
        let models = f.dir.path().join("models");
        m.start_download(request(&f, sha(&f.data))).await.unwrap();
        m.wait_idle().await;
        let old = models.join("Tiny-Basalt/Tiny-NVFP4.basalt");
        assert!(old.is_file());
        let before = manifest_read(&models);
        // The same pack again, as an update: it has its own download and its own folder.
        let mut req = request(&f, sha(&f.data));
        req.beside = true;
        let item = m.start_download(req).await.unwrap();
        assert_eq!(item.id, update_download_id("me/Tiny-Basalt", "Tiny-NVFP4.basalt"));
        m.wait_idle().await;
        let beside = models.join(".onyx-updates/Tiny-Basalt/Tiny-NVFP4.basalt");
        assert_eq!(std::fs::read(&beside).unwrap(), f.data);
        assert!(old.is_file(), "the old copy is untouched");
        assert_eq!(manifest_read(&models), before, "an update beside is not listed yet");
        assert!(!models.join(UPDATES_DIR).join(MANIFEST_NAME).exists());
        // The models list shows one model, not two.
        let listed = list_local_models(&models, &[]);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].path, old);
        assert_eq!(m.list_downloads().len(), 2);
    }

    #[tokio::test]
    async fn interrupted_download_resumes_with_a_range_request() {
        let f = fixture(0).await;
        let dest = f.dir.path().join("models/Tiny-Basalt/Tiny-NVFP4.basalt");
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        std::fs::write(part_path(&dest), &f.data[..100_000]).unwrap();
        let (m, _) = manager(&f);
        m.start_download(request(&f, sha(&f.data))).await.unwrap();
        m.wait_idle().await;
        assert_eq!(m.list_downloads()[0].state, DownloadState::Done);
        assert_eq!(std::fs::read(&dest).unwrap(), f.data);
        assert_eq!(f.ranges.lock().unwrap().as_slice(), ["bytes=100000-"]);
    }

    #[tokio::test]
    async fn a_killed_app_resumes_on_restart() {
        let f = fixture(0).await;
        let dest = f.dir.path().join("models/Tiny-Basalt/Tiny-NVFP4.basalt");
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        std::fs::write(part_path(&dest), &f.data[..50_000]).unwrap();
        let item = DownloadItem {
            id: "me/Tiny-Basalt/Tiny-NVFP4.basalt".into(),
            model_id: "Tiny".into(),
            repo: "me/Tiny-Basalt".into(),
            file: "Tiny-NVFP4.basalt".into(),
            parts: request(&f, sha(&f.data)).parts,
            total_size: f.data.len() as u64,
            done_bytes: 50_000,
            state: DownloadState::Downloading,
            speed_bps: 5,
            eta_secs: Some(3),
            file_index: 0,
            file_count: 1,
            error: None,
            dest_dir: dest.parent().unwrap().to_path_buf(),
            verified: Vec::new(),
        };
        save_json(
            &downloads_file(&f.dir.path().join("app")),
            &vec![item.clone()],
        )
        .unwrap();
        let (m, _) = manager(&f);
        m.resume_pending().unwrap();
        m.wait_idle().await;
        assert_eq!(m.list_downloads()[0].state, DownloadState::Done);
        assert_eq!(std::fs::read(&dest).unwrap(), f.data);
    }

    #[tokio::test]
    async fn hash_mismatch_is_refused_and_leaves_nothing() {
        let f = fixture(0).await;
        let (m, _) = manager(&f);
        m.start_download(request(&f, "0".repeat(64))).await.unwrap();
        m.wait_idle().await;
        let i = &m.list_downloads()[0];
        assert_eq!(i.state, DownloadState::Failed);
        assert!(i.error.as_deref().unwrap().contains("damaged"));
        let dest = f.dir.path().join("models/Tiny-Basalt/Tiny-NVFP4.basalt");
        assert!(!dest.exists() && !part_path(&dest).exists());
    }

    #[tokio::test]
    async fn missing_checksum_is_refused_before_downloading() {
        let f = fixture(0).await;
        let (m, _) = manager(&f);
        assert!(m.start_download(request(&f, String::new())).await.is_err());
        assert_eq!(f.hits.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn not_enough_space_is_a_plain_error() {
        let f = fixture(0).await;
        let (m, _) = manager(&f);
        let m = m.with_free_space(|_| Some(GIB / 2));
        let err = m
            .start_download(request(&f, sha(&f.data)))
            .await
            .unwrap_err();
        assert_eq!(err.code(), "no-space");
        assert!(err.message().contains("free space"));
        assert!(check_space(10, 10).is_ok());
        assert!(check_space(11, 10).is_err());
    }

    #[tokio::test]
    async fn pause_keeps_the_partial_file_and_can_continue() {
        let f = fixture(300).await;
        let (m, _) = manager(&f);
        let item = m.start_download(request(&f, sha(&f.data))).await.unwrap();
        tokio::time::sleep(Duration::from_millis(80)).await;
        m.pause_download(&item.id).unwrap();
        m.wait_idle().await;
        assert_eq!(m.list_downloads()[0].state, DownloadState::Paused);
        let dest = f.dir.path().join("models/Tiny-Basalt/Tiny-NVFP4.basalt");
        assert!(!dest.exists());
        m.start_download(request(&f, sha(&f.data))).await.unwrap();
        m.wait_idle().await;
        assert_eq!(m.list_downloads()[0].state, DownloadState::Done);
        assert_eq!(std::fs::read(&dest).unwrap(), f.data);
    }

    #[tokio::test]
    async fn cancel_deletes_partial_files_and_clears_the_item() {
        let f = fixture(300).await;
        let (m, events) = manager(&f);
        let dest = f.dir.path().join("models/Tiny-Basalt/Tiny-NVFP4.basalt");
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        std::fs::write(part_path(&dest), &f.data[..1000]).unwrap();
        let item = m.start_download(request(&f, sha(&f.data))).await.unwrap();
        tokio::time::sleep(Duration::from_millis(80)).await;
        m.cancel_download(&item.id).unwrap();
        m.wait_idle().await;
        assert!(m.list_downloads().is_empty());
        assert!(!dest.exists() && !part_path(&dest).exists());
        assert!(events
            .lock()
            .unwrap()
            .iter()
            .any(|i| i.state == DownloadState::Cancelled));
        assert!(m.cancel_download("nope").is_err());
    }

    #[tokio::test]
    async fn only_one_download_runs_at_a_time() {
        let f = fixture(100).await;
        let (m, _) = manager(&f);
        let a = m.start_download(request(&f, sha(&f.data))).await.unwrap();
        let mut second = request(&f, sha(&f.data));
        second.parts[0].name = "Other.basalt".into();
        let b = m.start_download(second).await.unwrap();
        assert_eq!(a.state, DownloadState::Queued);
        assert_eq!(b.state, DownloadState::Queued);
        let running = m
            .list_downloads()
            .iter()
            .filter(|i| i.state == DownloadState::Downloading)
            .count();
        assert!(running <= 1);
        m.wait_idle().await;
        let list = m.list_downloads();
        assert_eq!(list[0].state, DownloadState::Done);
        assert_eq!(list[1].state, DownloadState::Failed); // the server has no such file
    }

    #[test]
    fn same_file_name_in_two_uploads_is_matched_by_size_never_guessed() {
        let mk = |repo: &str, size: u64| {
            let mut m = crate::catalog::tests_support::community(repo);
            m.packs = vec![crate::catalog::Pack {
                file: "Cool-NVFP4.basalt".into(),
                parts: vec![PackFile { name: "Cool-NVFP4.basalt".into(), size, sha256: "a".repeat(64) }],
                total_size: size,
                quant: "NVFP4".into(),
            }];
            m
        };
        let cat = vec![mk("a/Cool-Basalt", 100), mk("b/Cool-Basalt", 200)];
        assert_eq!(match_catalog_in("Cool-NVFP4.basalt", 200, &cat).as_deref(), Some("b/Cool-Basalt"));
        let same = vec![mk("a/Cool-Basalt", 100), mk("b/Cool-Basalt", 100)];
        assert_eq!(match_catalog_in("Cool-NVFP4.basalt", 100, &same), None, "can't tell: no guess");
    }

    #[tokio::test]
    async fn a_different_upload_with_the_same_repository_name_never_shares_its_folder() {
        let f = fixture(0).await;
        let (m, _) = manager(&f);
        let first = m.start_download(request(&f, sha(&f.data))).await.unwrap();
        m.wait_idle().await;
        let mut other = request(&f, sha(&f.data));
        other.repo = "you/Tiny-Basalt".into();
        other.model_id = "you/Tiny-Basalt".into();
        let err = m.start_download(other).await.unwrap_err();
        assert!(err.to_string().contains("me/Tiny-Basalt"), "{err}");
        // the first upload's file is untouched
        assert_eq!(std::fs::read(first.dest_dir.join("Tiny-NVFP4.basalt")).unwrap(), f.data);
    }

    #[test]
    fn rejects_unsafe_file_names() {
        assert!(safe_relative("../evil.basalt").is_err());
        assert!(safe_relative("/abs.basalt").is_err());
        assert!(safe_relative("a\\b.basalt").is_err());
        assert!(safe_relative("ok/dir/x.basalt").is_ok());
    }

    fn put(dir: &Path, rel: &str, bytes: usize) {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, vec![7u8; bytes]).unwrap();
    }

    #[test]
    fn lists_groups_and_deletes_local_models() {
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), "Qwen4-Basalt/Qwen4-35B-A3B-NVFP4.basalt", 100);
        put(dir.path(), "Big-Basalt/Big-01.basalt", 10);
        put(dir.path(), "Big-Basalt/Big-02.basalt", 20);
        put(dir.path(), "Big-Basalt/readme.txt", 1);
        put(dir.path(), "Qwen4-Basalt/other.basalt.part", 1);
        let catalog: Vec<CatalogModel> = {
            let onyx: crate::catalog::OnyxCatalog =
                serde_json::from_str(crate::catalog::EMBEDDED_CATALOG).unwrap();
            let basalt =
                serde_json::from_str::<serde_json::Value>(crate::catalog::EMBEDDED_BASALT_MODELS)
                    .unwrap();
            let basalt = serde_json::from_value(basalt["models"].clone()).unwrap();
            crate::catalog::build_catalog(&crate::catalog::BuildInput {
                basalt,
                onyx,
                ..Default::default()
            })
        };
        let local = list_local_models(dir.path(), &catalog);
        assert_eq!(local.len(), 2);
        let big = local.iter().find(|m| m.file == "Big-01.basalt").unwrap();
        assert_eq!(big.size, 30);
        assert_eq!(big.id, "Big-Basalt/Big-01.basalt");
        assert_eq!(big.catalog_id, None);
        let q = local.iter().find(|m| m.file.starts_with("Qwen4")).unwrap();
        assert_eq!(q.catalog_id.as_deref(), Some("Qwen4-35B-A3B"));

        assert!(delete_model(dir.path(), "../x").is_err());
        delete_model(dir.path(), &big.id).unwrap();
        assert!(!dir.path().join("Big-Basalt/Big-02.basalt").exists());
        delete_model(dir.path(), &q.id).unwrap();
        assert_eq!(list_local_models(dir.path(), &catalog).len(), 0);
    }

    #[test]
    fn cancel_set_before_the_first_file_leaves_everything_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("old");
        let new = dir.path().join("new");
        put(&old, "R-Basalt/a.basalt", 5000);
        let err = move_models_folder_cancellable(&old, &new, &|_| {}, &AtomicBool::new(true))
            .unwrap_err();
        assert!(matches!(err, OnyxError::Cancelled));
        assert_eq!(
            std::fs::metadata(old.join("R-Basalt/a.basalt"))
                .unwrap()
                .len(),
            5000
        );
        assert!(!new.exists());
    }

    #[test]
    fn cancel_mid_move_removes_copies_and_leaves_the_old_folder() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("old");
        let new = dir.path().join("new");
        std::fs::create_dir_all(&new).unwrap(); // existed before: must stay
        put(&old, "R-Basalt/a.basalt", 5000);
        put(&old, "R-Basalt/b.basalt", 3000);
        put(&old, "S-Basalt/c.basalt", 4000);
        let cancel = AtomicBool::new(false);
        // The progress callback fires after the first copy (interval 0 on the first chunk): cancel there.
        let progress = |p: Progress| {
            if p.stage == "copy" {
                cancel.store(true, Ordering::SeqCst);
            }
        };
        let err = move_models_folder_cancellable(&old, &new, &progress, &cancel).unwrap_err();
        assert!(matches!(err, OnyxError::Cancelled));
        for (f, n) in [
            ("R-Basalt/a.basalt", 5000),
            ("R-Basalt/b.basalt", 3000),
            ("S-Basalt/c.basalt", 4000),
        ] {
            assert_eq!(
                std::fs::metadata(old.join(f)).unwrap().len(),
                n,
                "{f} still in the old folder"
            );
        }
        assert!(new.exists(), "a folder that was already there stays");
        let mut left = Vec::new();
        all_files(&new, &mut left);
        assert!(left.is_empty(), "nothing copied is left: {left:?}");
        assert!(
            std::fs::read_dir(&new).unwrap().next().is_none(),
            "no empty folders left behind"
        );
    }

    #[test]
    fn a_same_named_file_in_the_new_folder_is_refused_before_anything_is_copied() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("old");
        let new = dir.path().join("new");
        put(&old, "R-Basalt/a.basalt", 5000);
        put(&old, "S-Basalt/b.basalt", 3000);
        put(&new, "S-Basalt/b.basalt", 77); // already there
        put(&new, "keep.txt", 5);
        let err = move_models_folder_cancellable(&old, &new, &|_| {}, &AtomicBool::new(false))
            .unwrap_err();
        assert!(err.message().contains("Choose an empty folder"));
        assert_eq!(
            std::fs::metadata(new.join("S-Basalt/b.basalt"))
                .unwrap()
                .len(),
            77,
            "left untouched"
        );
        assert!(!new.join("R-Basalt").exists(), "nothing was copied first");
        assert_eq!(
            std::fs::metadata(old.join("R-Basalt/a.basalt"))
                .unwrap()
                .len(),
            5000
        );
        assert_eq!(
            std::fs::metadata(old.join("S-Basalt/b.basalt"))
                .unwrap()
                .len(),
            3000
        );
        // Same through the plain function, and a cancel can't remove the file that was already there.
        assert!(move_models_folder(&old, &new, &|_| {}).is_err());
        assert_eq!(std::fs::metadata(new.join("keep.txt")).unwrap().len(), 5);
    }

    #[test]
    fn cancel_in_the_middle_of_a_big_file_removes_the_partial_copy_and_keeps_the_source() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("old");
        let new = dir.path().join("new");
        std::fs::create_dir_all(&new).unwrap();
        put(&new, "unrelated.txt", 9); // not part of the move: must survive
        put(&old, "R-Basalt/big.basalt", 10 << 20); // several 4 MiB chunks
        let cancel = AtomicBool::new(false);
        let progress = |p: Progress| {
            if p.stage == "copy" {
                cancel.store(true, Ordering::SeqCst);
            }
        };
        let err = move_models_folder_cancellable(&old, &new, &progress, &cancel).unwrap_err();
        assert!(matches!(err, OnyxError::Cancelled));
        assert_eq!(
            std::fs::metadata(old.join("R-Basalt/big.basalt"))
                .unwrap()
                .len(),
            10 << 20
        );
        assert!(
            !new.join("R-Basalt").exists(),
            "partial file and its folder are gone"
        );
        assert_eq!(
            std::fs::metadata(new.join("unrelated.txt")).unwrap().len(),
            9
        );
    }

    #[test]
    fn moves_the_models_folder_and_cleans_up() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("old");
        let new = dir.path().join("new");
        put(&old, "R-Basalt/a.basalt", 5000);
        put(&old, "R-Basalt/b-01.basalt", 3000);
        let seen = Mutex::new(Vec::new());
        move_models_folder(&old, &new, &|p| seen.lock().unwrap().push(p)).unwrap();
        assert_eq!(
            std::fs::metadata(new.join("R-Basalt/a.basalt"))
                .unwrap()
                .len(),
            5000
        );
        assert_eq!(
            std::fs::metadata(new.join("R-Basalt/b-01.basalt"))
                .unwrap()
                .len(),
            3000
        );
        assert!(!old.join("R-Basalt").exists());
        assert_eq!(seen.lock().unwrap().last().unwrap().stage, "done");
        assert!(move_models_folder(&new, &new.join("inside"), &|_| {}).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn m4_moving_onto_a_linked_alias_of_itself_keeps_the_models() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("models");
        put(&old, "R-Basalt/a.basalt", 5000);
        let alias = dir.path().join("alias");
        std::os::unix::fs::symlink(&old, &alias).unwrap();
        assert!(move_models_folder(&old, &alias, &|_| {}).is_err());
        assert!(move_models_folder(&alias, &old, &|_| {}).is_err());
        assert_eq!(
            std::fs::metadata(old.join("R-Basalt/a.basalt"))
                .unwrap()
                .len(),
            5000
        );
        // a folder containing the models folder is refused too
        assert!(move_models_folder(&old, dir.path(), &|_| {}).is_err());
        assert!(old.join("R-Basalt/a.basalt").exists());
    }

    #[test]
    fn m4_case_variant_of_the_same_folder_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("Models");
        put(&old, "R-Basalt/a.basalt", 100);
        if !dir.path().join("mODELS").exists() {
            return; // case-sensitive file system: nothing to test here
        }
        assert!(move_models_folder(&old, &dir.path().join("mODELS"), &|_| {}).is_err());
        assert!(old.join("R-Basalt/a.basalt").exists());
    }

    #[test]
    fn m4_refused_move_into_itself_leaves_no_new_folder_behind() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("models");
        put(&old, "R-Basalt/a.basalt", 100);
        assert!(move_models_folder(&old, &old.join("sub"), &|_| {}).is_err());
        assert!(!old.join("sub").exists());
    }

    #[tokio::test]
    async fn l5_a_same_size_file_with_wrong_content_is_replaced_and_verified_files_are_remembered()
    {
        let f = fixture(0).await;
        let dest = f.dir.path().join("models/Tiny-Basalt/Tiny-NVFP4.basalt");
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        std::fs::write(&dest, vec![7u8; f.data.len()]).unwrap(); // right size, wrong bytes
        let (m, _) = manager(&f);
        m.start_download(request(&f, sha(&f.data))).await.unwrap();
        m.wait_idle().await;
        assert_eq!(m.list_downloads()[0].state, DownloadState::Done);
        assert_eq!(std::fs::read(&dest).unwrap(), f.data);
        // the verified file is recorded in downloads.json
        let saved: Vec<DownloadItem> =
            load_json(&downloads_file(&f.dir.path().join("app"))).unwrap();
        assert_eq!(saved[0].verified.len(), 1);
        assert_eq!(saved[0].verified[0].sha256, sha(&f.data));
        // an existing good file is accepted without downloading again
        let hits = f.hits.load(Ordering::SeqCst);
        let (m2, _) = manager(&f);
        m2.resume_pending().unwrap();
        m2.start_download(request(&f, sha(&f.data))).await.unwrap();
        m2.wait_idle().await;
        assert_eq!(m2.list_downloads()[0].state, DownloadState::Done);
        assert_eq!(f.hits.load(Ordering::SeqCst), hits);
    }

    // ---- P27: progress details and the uninstall list ----

    #[test]
    fn p27_speed_is_smoothed_over_about_five_seconds() {
        let t0 = Instant::now();
        let mut m = SpeedMeter::default();
        assert_eq!(m.sample_at(t0, 0), 0);
        // 10 MB/s for the first four seconds...
        assert_eq!(
            m.sample_at(t0 + Duration::from_secs(4), 40_000_000),
            10_000_000
        );
        // ...then it stalls: the old fast samples age out of the window instead of hiding the stall.
        let slow = m.sample_at(t0 + Duration::from_secs(12), 40_000_000);
        assert!(slow < 1_000_000, "{slow}");
        // Steady samples every 0.4 s settle on the real rate.
        let mut m = SpeedMeter::default();
        let mut rate = 0;
        for k in 0..40u64 {
            rate = m.sample_at(t0 + Duration::from_millis(400 * k), 400_000 * k);
        }
        assert_eq!(rate, 1_000_000);
    }

    #[test]
    fn p27_old_saved_downloads_without_file_counts_still_load() {
        let json = r#"[{"id":"a/b","modelId":"M","repo":"a","file":"x.basalt","parts":[],"totalSize":1,"doneBytes":0,"state":"paused","speedBps":0,"etaSecs":null,"error":null,"destDir":"/m/a"}]"#;
        let items: Vec<DownloadItem> = serde_json::from_str(json).unwrap();
        assert_eq!((items[0].file_index, items[0].file_count), (0, 0));
    }

    #[tokio::test]
    async fn p27_a_two_file_download_reports_which_file_it_is_on() {
        let server = MockServer::start().await;
        let (a, b): (Vec<u8>, Vec<u8>) = (vec![1u8; 20_000], vec![2u8; 30_000]);
        for (name, data) in [("M-01.basalt", &a), ("M-02.basalt", &b)] {
            Mock::given(method("GET"))
                .and(path(format!("/me/Multi-Basalt/resolve/main/{name}")))
                .respond_with(ResponseTemplate::new(200).set_body_bytes(data.clone()))
                .mount(&server)
                .await;
        }
        let dir = tempfile::tempdir().unwrap();
        let seen = Arc::new(Mutex::new(Vec::<(u32, u32)>::new()));
        let s2 = seen.clone();
        let m = DownloadManager::with_base(
            dir.path().join("app"),
            server.uri(),
            Arc::new(MemoryStore::default()),
            move |i| s2.lock().unwrap().push((i.file_index, i.file_count)),
        )
        .unwrap()
        .with_free_space(|_| Some(100 * GIB));
        let item = m
            .start_download(DownloadRequest {
                beside: false,
                model_id: "Multi".into(),
                repo: "me/Multi-Basalt".into(),
                parts: vec![
                    PackFile {
                        name: "M-01.basalt".into(),
                        size: a.len() as u64,
                        sha256: sha(&a),
                    },
                    PackFile {
                        name: "M-02.basalt".into(),
                        size: b.len() as u64,
                        sha256: sha(&b),
                    },
                ],
                models_dir: dir.path().join("models"),
            })
            .await
            .unwrap();
        assert_eq!((item.file_index, item.file_count), (0, 2));
        m.wait_idle().await;
        let seen = seen.lock().unwrap();
        assert!(seen.contains(&(1, 2)) && seen.contains(&(2, 2)), "{seen:?}");
        assert_eq!(*seen.last().unwrap(), (2, 2));
        // both files are on the uninstall list
        assert_eq!(
            manifest_read(&dir.path().join("models")),
            ["Multi-Basalt/M-01.basalt", "Multi-Basalt/M-02.basalt"]
        );
    }

    #[tokio::test]
    async fn p27_downloads_are_listed_for_the_uninstaller_and_cancel_unlists_them() {
        let f = fixture(300).await;
        let (m, _) = manager(&f);
        let models = f.dir.path().join("models");
        let item = m.start_download(request(&f, sha(&f.data))).await.unwrap();
        // listed as soon as it is queued, so a half-finished download is cleaned up too
        assert_eq!(manifest_read(&models), ["Tiny-Basalt/Tiny-NVFP4.basalt"]);
        tokio::time::sleep(Duration::from_millis(80)).await;
        m.cancel_download(&item.id).unwrap();
        m.wait_idle().await;
        assert!(manifest_read(&models).is_empty());
        // a finished download stays listed
        let (m2, _) = manager(&f);
        m2.start_download(request(&f, sha(&f.data))).await.unwrap();
        m2.wait_idle().await;
        assert_eq!(manifest_read(&models), ["Tiny-Basalt/Tiny-NVFP4.basalt"]);
    }

    #[tokio::test]
    async fn p27_downloads_from_before_the_list_existed_are_added_on_start() {
        let f = fixture(0).await;
        let (m, _) = manager(&f);
        m.start_download(request(&f, sha(&f.data))).await.unwrap();
        m.wait_idle().await;
        let models = f.dir.path().join("models");
        std::fs::remove_file(models.join(MANIFEST_NAME)).unwrap();
        let (m2, _) = manager(&f);
        m2.resume_pending().unwrap();
        assert_eq!(manifest_read(&models), ["Tiny-Basalt/Tiny-NVFP4.basalt"]);
    }

    #[test]
    fn p27_deleting_a_model_takes_it_off_the_list_and_files_you_added_yourself_are_never_listed() {
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), "Big-Basalt/Big-01.basalt", 10);
        put(dir.path(), "Big-Basalt/Big-02.basalt", 20);
        put(dir.path(), "Mine/hand-made.basalt", 5);
        manifest_add(
            dir.path(),
            &[
                "Big-Basalt/Big-01.basalt".into(),
                "Big-Basalt/Big-02.basalt".into(),
                "../escape.basalt".into(),
                "/abs".into(),
            ],
        )
        .unwrap();
        // unsafe entries are refused, adding twice does not duplicate
        manifest_add(dir.path(), &["Big-Basalt/Big-01.basalt".into()]).unwrap();
        assert_eq!(
            manifest_read(dir.path()),
            ["Big-Basalt/Big-01.basalt", "Big-Basalt/Big-02.basalt"]
        );
        delete_model(dir.path(), "Big-Basalt/Big-01.basalt").unwrap();
        assert!(manifest_read(dir.path()).is_empty());
        // deleting a model that was not downloaded here leaves the list alone
        delete_model(dir.path(), "Mine/hand-made.basalt").unwrap();
        assert!(manifest_read(dir.path()).is_empty());
    }

    #[test]
    fn p27_moving_the_models_folder_carries_the_list_along() {
        let dir = tempfile::tempdir().unwrap();
        let (old, new) = (dir.path().join("old"), dir.path().join("new"));
        put(&old, "R-Basalt/a.basalt", 100);
        manifest_add(&old, &["R-Basalt/a.basalt".into()]).unwrap();
        move_models_folder(&old, &new, &|_| {}).unwrap();
        assert_eq!(manifest_read(&new), ["R-Basalt/a.basalt"]);
        assert!(manifest_read(&old).is_empty());
        assert!(new.join("R-Basalt/a.basalt").is_file());
    }

    // ----- P29: models the user already had -----

    #[test]
    fn p29_deleting_an_adopted_model_needs_the_confirm_and_only_removes_its_files() {
        let tmp = tempfile::tempdir().unwrap();
        let (app, models, theirs) = (
            tmp.path().join("app"),
            tmp.path().join("models"),
            tmp.path().join("E/Onyx Models/Q"),
        );
        std::fs::create_dir_all(&models).unwrap();
        std::fs::create_dir_all(&theirs).unwrap();
        let (a, b) = (theirs.join("Q-01.basalt"), theirs.join("Q-02.basalt"));
        std::fs::write(&a, b"aa").unwrap();
        std::fs::write(&b, b"bb").unwrap();
        std::fs::write(theirs.join("notes.txt"), b"mine").unwrap();
        crate::discover::adopt_models_in(&app, &tmp.path().join("E/Onyx Models"), None, &[])
            .unwrap();
        let listed = list_local_models_adopted(&app, &models, &[]);
        assert_eq!(listed.len(), 1);
        assert!(listed[0].adopted);
        // no confirm: nothing is deleted
        let id = listed[0].id.clone();
        assert!(delete_model_checked(&app, &models, &id, false).is_err());
        assert!(a.exists() && b.exists());
        delete_model_checked(&app, &models, &id, true).unwrap();
        assert!(!a.exists() && !b.exists());
        assert!(
            theirs.join("notes.txt").exists(),
            "their folder and other files stay"
        );
        assert!(list_local_models_adopted(&app, &models, &[]).is_empty());
    }
}
