//! P37: looking after the models on this PC.
//!
//! - **Community warning**: the first download of a community upload asks once, and the backend refuses until
//!   the person has said yes ([`require_community_ack`]).
//! - **Records**: what Onyx Studio downloaded (repository, files, SHA-256), kept in `config/model-records.json`.
//!   Models the person adopted ("yours") never get a record, so they are never checked, updated or removed here.
//! - **Update alerts**: once a day the Hugging Face file hashes of each downloaded model are compared with the
//!   record ([`detect_changes`]). A changed model is shown as "A new version is out"; the new files download
//!   beside the old ones (`<models>/.onyx-updates/`) and swap in only after they were verified and started once
//!   ([`finish_update`]). The old copy stays until then, and if the start test fails it stays for good.
//! - **Free up space**: models not used for 30 days, old Basalt versions beyond the kept rollback one, leftover
//!   partial downloads and caches, each removable on its own after a confirm that says exactly what goes
//!   ([`list_cleanup`], [`remove_cleanup`]). Only Onyx-owned things are listed, and the removal re-checks them.

use crate::catalog::{basalt_files, group_packs, HfFile, Pack, Source};
use crate::download::{
    downloads_file, manifest_add, manifest_read, manifest_remove, part_path, safe_relative,
    DownloadItem, DownloadState, LocalModel, UPDATES_DIR,
};
use crate::error::{OnyxError, Result};
use crate::paths::Locations;
use crate::store::{load_json, save_json};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

/// A model not used for this long is offered for removal.
pub const UNUSED_DAYS: u64 = 30;
const DAY: u64 = 24 * 60 * 60;

fn config(app: &Path, name: &str) -> PathBuf {
    app.join("config").join(name)
}

/// Seconds since 1970.
pub fn now_secs() -> u64 {
    crate::update::now_secs()
}

// ---------- the community warning ----------

/// What the first community download says.
pub const COMMUNITY_WARNING: &str = "This model was shared by someone else on Hugging Face. Onyx Studio hasn't checked it. It will still check that the files arrived complete and match what Hugging Face lists, but it can't tell you what the model does or whether its maker is trustworthy. Only download models from people you trust.";

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct WarningState {
    accepted: bool,
    accepted_at: Option<u64>,
}

/// Whether the person already said yes to the community warning.
pub fn community_warning_accepted(app: &Path) -> bool {
    load_json::<WarningState>(&config(app, "community-warning.json"))
        .map(|s| s.accepted)
        .unwrap_or(false)
}

/// Remembers the yes: the warning is not shown again.
pub fn accept_community_warning(app: &Path) -> Result<()> {
    save_json(
        &config(app, "community-warning.json"),
        &WarningState {
            accepted: true,
            accepted_at: Some(now_secs()),
        },
    )
}

/// Refuses a community download until the warning was accepted. Other sources pass.
pub fn require_community_ack(app: &Path, source: Source) -> Result<()> {
    if source == Source::Community && !community_warning_accepted(app) {
        return Err(OnyxError::Invalid(COMMUNITY_WARNING.into()));
    }
    Ok(())
}

// ---------- records of what was downloaded ----------

/// A model Onyx Studio downloaded, as it was when it arrived.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelRecord {
    pub model_id: String,
    pub repo: String,
    /// Name of the first part (the one handed to Basalt).
    pub first_file: String,
    pub parts: Vec<crate::catalog::PackFile>,
    pub recorded_at: u64,
}

impl ModelRecord {
    /// The id of the model in the Models screen: the first file relative to the models folder.
    pub fn local_id(&self) -> String {
        format!("{}/{}", repo_dir(&self.repo), self.first_file)
    }
}

fn repo_dir(repo: &str) -> &str {
    repo.rsplit('/').next().unwrap_or(repo)
}

fn load_records(app: &Path) -> Vec<ModelRecord> {
    load_json(&config(app, "model-records.json")).unwrap_or_default()
}

fn save_records(app: &Path, records: &[ModelRecord]) -> Result<()> {
    save_json(&config(app, "model-records.json"), &records)
}

fn load_items(app: &Path) -> Vec<DownloadItem> {
    load_json(&downloads_file(app)).unwrap_or_default()
}

/// Brings the records up to date with the finished downloads that are still on disk. Adopted files never count.
pub fn sync_records(app: &Path, models_dir: &Path) -> Vec<ModelRecord> {
    let mut records = load_records(app);
    let adopted = crate::discover::adopted_model_files(app);
    let before = records.len();
    for item in load_items(app) {
        if item.state != DownloadState::Done || item.id.starts_with("update:") {
            continue;
        }
        let first = item.dest_dir.join(&item.file);
        let canon = std::fs::canonicalize(&first).unwrap_or_else(|_| first.clone());
        if !first.is_file()
            || adopted.contains(&canon)
            || item.dest_dir.parent() != Some(models_dir)
        {
            continue;
        }
        if records
            .iter()
            .any(|r| r.repo == item.repo && r.first_file == item.file)
        {
            continue;
        }
        // A part listed without a SHA-256 gets the one the download computed, so the daily check compares like
        // with like (an empty record hash would look "changed" against every published one).
        let parts = item
            .parts
            .iter()
            .map(|p| {
                let mut p = p.clone();
                if p.sha256.len() != 64 {
                    if let Some(v) = item.verified.iter().find(|v| v.name == p.name && v.size == p.size) {
                        p.sha256 = v.sha256.clone();
                    }
                }
                p
            })
            .collect();
        records.push(ModelRecord {
            model_id: item.model_id.clone(),
            repo: item.repo.clone(),
            first_file: item.file.clone(),
            parts,
            recorded_at: now_secs(),
        });
    }
    // A record whose first file is gone (deleted, moved) is dropped.
    records.retain(|r| models_dir.join(r.local_id()).is_file());
    if records.len() != before || !config(app, "model-records.json").exists() {
        let _ = save_records(app, &records);
    }
    records
}

// ---------- when a model changes on Hugging Face ----------

/// Where a model update stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UpdateStatus {
    /// A newer version exists; nothing was downloaded yet.
    Available,
    /// Downloading beside the old copy.
    Downloading,
    /// Downloaded and verified; checking that it starts.
    Testing,
    /// The last try did not finish. The old copy is still in use.
    Failed,
}

/// One model with a newer version on Hugging Face.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelUpdate {
    pub model_id: String,
    pub repo: String,
    /// The first file of the copy on this PC.
    pub first_file: String,
    /// The newer pack (its sizes and SHA-256 are what the download is checked against).
    pub new_pack: Pack,
    pub detected_at: u64,
    pub status: UpdateStatus,
    pub message: Option<String>,
}

/// What the daily check found.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ModelUpdates {
    pub checked_at: Option<u64>,
    pub updates: Vec<ModelUpdate>,
}

/// Reads the saved picture (no network).
pub fn load_updates(app: &Path) -> ModelUpdates {
    load_json(&config(app, "model-updates.json")).unwrap_or_default()
}

fn save_updates(app: &Path, u: &ModelUpdates) -> Result<()> {
    save_json(&config(app, "model-updates.json"), u)
}

/// Compares each record with its repository's current file list. A model changed when a file it has is listed
/// with a different SHA-256. A file that is gone, or has no published hash, is not a change we can act on.
pub fn detect_changes(
    records: &[ModelRecord],
    listing: &dyn Fn(&str) -> Option<Vec<HfFile>>,
    now: u64,
) -> Vec<ModelUpdate> {
    let mut out = Vec::new();
    for r in records {
        let Some(files) = listing(&r.repo) else {
            continue;
        };
        let remote = basalt_files(&files);
        // A local part with no known hash can't be compared, so it never counts as changed.
        let changed = r.parts.iter().filter(|p| p.sha256.len() == 64).any(|p| {
            remote.iter().any(|f| {
                f.path == p.name
                    && f.sha256
                        .as_deref()
                        .is_some_and(|h| h.len() == 64 && !h.eq_ignore_ascii_case(&p.sha256))
            })
        });
        if !changed {
            continue;
        }
        let Some(pack) = group_packs(&remote)
            .into_iter()
            .find(|p| p.parts.iter().any(|f| f.name == r.first_file))
        else {
            continue;
        };
        // Without a published hash for every file the download could not be checked, so it is not offered.
        if pack.parts.iter().any(|f| f.sha256.len() != 64) {
            continue;
        }
        out.push(ModelUpdate {
            model_id: r.model_id.clone(),
            repo: r.repo.clone(),
            first_file: r.first_file.clone(),
            new_pack: pack,
            detected_at: now,
            status: UpdateStatus::Available,
            message: None,
        });
    }
    out
}

/// Whether the daily check is due (same rule as the Basalt update check).
pub fn check_due(app: &Path, now: u64) -> bool {
    crate::update::check_due(load_updates(app).checked_at, now)
}

/// Looks at Hugging Face (file lists only) and saves what changed. Models whose update is already being
/// fetched keep their status. `fetch` returns a repository's files, or `None` when it could not be read.
pub async fn check_for_updates<F, Fut>(app: &Path, models_dir: &Path, fetch: F) -> ModelUpdates
where
    F: Fn(String) -> Fut,
    Fut: std::future::Future<Output = Option<Vec<HfFile>>>,
{
    let records = sync_records(app, models_dir);
    let mut repos: Vec<String> = records.iter().map(|r| r.repo.clone()).collect();
    repos.sort();
    repos.dedup();
    let mut listings: BTreeMap<String, Vec<HfFile>> = BTreeMap::new();
    for repo in repos {
        if let Some(files) = fetch(repo.clone()).await {
            listings.insert(repo, files);
        }
    }
    let now = now_secs();
    let old = load_updates(app);
    let mut updates = detect_changes(&records, &|r| listings.get(r).cloned(), now);
    // A repository we could not read keeps what we knew about it.
    for o in &old.updates {
        if !listings.contains_key(&o.repo)
            && records
                .iter()
                .any(|r| r.repo == o.repo && r.first_file == o.first_file)
        {
            updates.push(o.clone());
        }
    }
    for u in &mut updates {
        if let Some(o) = old
            .updates
            .iter()
            .find(|o| o.repo == u.repo && o.first_file == u.first_file)
        {
            if o.new_pack == u.new_pack {
                u.status = o.status;
                u.message = o.message.clone();
                u.detected_at = o.detected_at;
            }
        }
    }
    let result = ModelUpdates {
        checked_at: Some(now),
        updates,
    };
    let _ = save_updates(app, &result);
    result
}

fn set_status(app: &Path, model_id: &str, status: UpdateStatus, message: Option<String>) {
    let mut u = load_updates(app);
    if let Some(e) = u.updates.iter_mut().find(|e| e.model_id == model_id) {
        e.status = status;
        e.message = message;
        let _ = save_updates(app, &u);
    }
}

/// Marks an update as started (downloading beside the old copy).
pub fn mark_downloading(app: &Path, model_id: &str) {
    set_status(app, model_id, UpdateStatus::Downloading, None);
}

/// Marks an update as failed, with a plain message. The old copy stays in use.
pub fn mark_failed(app: &Path, model_id: &str, message: &str) {
    set_status(app, model_id, UpdateStatus::Failed, Some(message.into()));
}

/// The download request that fetches a model's newer version beside the old one. Adopted models have no
/// record, so they can never get here.
pub fn update_request(
    app: &Path,
    models_dir: &Path,
    model_id: &str,
) -> Result<crate::download::DownloadRequest> {
    let u = load_updates(app)
        .updates
        .into_iter()
        .find(|u| u.model_id == model_id)
        .ok_or_else(|| {
            OnyxError::NotFound("There's no new version of that model to download.".into())
        })?;
    ensure_not_adopted(app, models_dir, &u.repo, &u.first_file)?;
    Ok(crate::download::DownloadRequest {
        model_id: u.model_id,
        repo: u.repo,
        parts: u.new_pack.parts,
        models_dir: models_dir.to_path_buf(),
        beside: true,
    })
}

fn ensure_not_adopted(app: &Path, models_dir: &Path, repo: &str, first_file: &str) -> Result<()> {
    let first = models_dir.join(repo_dir(repo)).join(first_file);
    let canon = std::fs::canonicalize(&first).unwrap_or(first);
    if crate::discover::adopted_model_files(app).contains(&canon) {
        return Err(OnyxError::Invalid(
            "That model is one you added yourself, so Onyx Studio never replaces it.".into(),
        ));
    }
    Ok(())
}

/// What finishing an update did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FinishOutcome {
    /// The new version is in place and the old files are gone.
    Swapped,
    /// The old version is still in use; `reason` says why in plain words.
    KeptOld { reason: String },
}

/// Finishes an update whose files have arrived beside the old copy:
/// 1. every new file must be there at the listed size and have passed the download's SHA-256 check;
/// 2. the model must not be in use (`in_use`), because the files are replaced;
/// 3. `start_test` runs against the new first file; if it fails the old copy stays and the new files are removed;
/// 4. only then the old files are set aside, the new ones moved in, and the old ones removed (put back if
///    anything goes wrong on the way).
pub async fn finish_update<T>(
    app: &Path,
    models_dir: &Path,
    model_id: &str,
    in_use: bool,
    start_test: T,
) -> Result<FinishOutcome>
where
    T: AsyncFnOnce(&Path) -> Result<()>,
{
    let updates = load_updates(app);
    let u = updates
        .updates
        .iter()
        .find(|u| u.model_id == model_id)
        .cloned()
        .ok_or_else(|| OnyxError::NotFound("There's no new version of that model.".into()))?;
    ensure_not_adopted(app, models_dir, &u.repo, &u.first_file)?;
    let records = sync_records(app, models_dir);
    let record = records
        .iter()
        .find(|r| r.repo == u.repo && r.first_file == u.first_file)
        .cloned()
        .ok_or_else(|| {
            OnyxError::NotFound("That model isn't one Onyx Studio downloaded.".into())
        })?;

    let beside = models_dir.join(UPDATES_DIR).join(repo_dir(&u.repo));
    verify_beside(app, &u, &beside)?;

    if in_use {
        // Nothing is touched: the new files wait beside the old ones until the model is free.
        let reason = "This model is in use right now. Stop the AI or switch to another model, then press Update again — the new version is already downloaded and checked.".to_string();
        set_status(app, model_id, UpdateStatus::Available, Some(reason.clone()));
        return Ok(FinishOutcome::KeptOld { reason });
    }

    set_status(app, model_id, UpdateStatus::Testing, None);
    let first_new = beside.join(safe_relative(&u.new_pack.file)?);
    if let Err(e) = start_test(&first_new).await {
        let reason = format!(
            "The new version didn't start, so your current version stays in use. {}",
            e.message()
        );
        discard_beside(&beside, &u);
        set_status(app, model_id, UpdateStatus::Failed, Some(reason.clone()));
        return Ok(FinishOutcome::KeptOld { reason });
    }

    let dest_dir = models_dir.join(repo_dir(&u.repo));
    swap_files(&dest_dir, &beside, &record, &u)?;

    // The list of files Onyx owns, and the record, now describe the new version.
    let rel = |name: &str| format!("{}/{name}", repo_dir(&u.repo));
    let new_names: Vec<String> = u.new_pack.parts.iter().map(|p| p.name.clone()).collect();
    let gone: Vec<String> = record
        .parts
        .iter()
        .filter(|p| !new_names.contains(&p.name))
        .map(|p| rel(&p.name))
        .collect();
    let _ = manifest_remove(models_dir, &gone);
    let _ = manifest_add(
        models_dir,
        &new_names.iter().map(|n| rel(n)).collect::<Vec<_>>(),
    );
    let mut records = load_records(app);
    records.retain(|r| !(r.repo == u.repo && r.first_file == u.first_file));
    records.push(ModelRecord {
        model_id: u.model_id.clone(),
        repo: u.repo.clone(),
        first_file: u.new_pack.file.clone(),
        parts: u.new_pack.parts.clone(),
        recorded_at: now_secs(),
    });
    save_records(app, &records)?;
    let mut remaining = load_updates(app);
    remaining.updates.retain(|e| e.model_id != model_id);
    save_updates(app, &remaining)?;
    forget_update_download(app, &u);
    let _ = std::fs::remove_dir(&beside);
    let _ = std::fs::remove_dir(models_dir.join(UPDATES_DIR));
    Ok(FinishOutcome::Swapped)
}

/// Every new file is on disk at the listed size and the download recorded its SHA-256 as checked.
fn verify_beside(app: &Path, u: &ModelUpdate, beside: &Path) -> Result<()> {
    let id = crate::download::update_download_id(&u.repo, &u.new_pack.parts[0].name);
    let item = load_items(app).into_iter().find(|i| i.id == id);
    for p in &u.new_pack.parts {
        let file = beside.join(safe_relative(&p.name)?);
        let size = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
        let checked = item.as_ref().is_some_and(|i| {
            i.verified.iter().any(|v| {
                v.name == p.name && v.size == p.size && v.sha256.eq_ignore_ascii_case(&p.sha256)
            })
        });
        if size != p.size || !checked {
            return Err(OnyxError::Invalid(
                "The new version hasn't finished downloading and being checked yet.".into(),
            ));
        }
    }
    Ok(())
}

fn discard_beside(beside: &Path, u: &ModelUpdate) {
    for p in &u.new_pack.parts {
        if let Ok(rel) = safe_relative(&p.name) {
            let f = beside.join(rel);
            let _ = std::fs::remove_file(part_path(&f));
            let _ = std::fs::remove_file(f);
        }
    }
    let _ = std::fs::remove_dir(beside);
    if let Some(parent) = beside.parent() {
        let _ = std::fs::remove_dir(parent);
    }
}

fn forget_update_download(app: &Path, u: &ModelUpdate) {
    let id = crate::download::update_download_id(&u.repo, &u.new_pack.parts[0].name);
    let mut items = load_items(app);
    let before = items.len();
    items.retain(|i| i.id != id);
    if items.len() != before {
        let _ = save_json(&downloads_file(app), &items);
    }
}

/// Sets the old files aside, moves the new ones in, then removes the old ones. Any failure puts the old files back.
fn swap_files(dest_dir: &Path, beside: &Path, record: &ModelRecord, u: &ModelUpdate) -> Result<()> {
    std::fs::create_dir_all(dest_dir)?;
    let aside = |name: &str| dest_dir.join(format!("{name}.onyx-old"));
    let mut set_aside: Vec<String> = Vec::new();
    let mut moved_in: Vec<String> = Vec::new();
    let undo = |set_aside: &[String], moved_in: &[String]| {
        for n in moved_in {
            let _ = std::fs::rename(dest_dir.join(n), beside.join(n));
        }
        for n in set_aside {
            let _ = std::fs::rename(aside(n), dest_dir.join(n));
        }
    };
    for p in &record.parts {
        let from = dest_dir.join(safe_relative(&p.name)?);
        if !from.exists() {
            continue;
        }
        if let Err(e) = std::fs::rename(&from, aside(&p.name)) {
            undo(&set_aside, &moved_in);
            return Err(OnyxError::Invalid(format!(
                "The old version couldn't be moved aside, so nothing was changed ({e}). Is the model still in use?"
            )));
        }
        set_aside.push(p.name.clone());
    }
    for p in &u.new_pack.parts {
        let rel = safe_relative(&p.name)?;
        let target = dest_dir.join(&rel);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if let Err(e) = std::fs::rename(beside.join(&rel), &target) {
            undo(&set_aside, &moved_in);
            return Err(OnyxError::Invalid(format!(
                "The new version couldn't be moved into place, so the old one was kept ({e})."
            )));
        }
        moved_in.push(p.name.clone());
    }
    for n in &set_aside {
        let _ = std::fs::remove_file(aside(n));
    }
    Ok(())
}

// ---------- when a model was last used ----------

fn usage_file(app: &Path) -> PathBuf {
    config(app, "model-usage.json")
}

/// Remembers that a model (its id in the Models screen) was just started.
pub fn note_used(app: &Path, local_id: &str) {
    let mut map: BTreeMap<String, u64> = load_json(&usage_file(app)).unwrap_or_default();
    map.insert(local_id.to_string(), now_secs());
    let _ = save_json(&usage_file(app), &map);
}

fn last_used(app: &Path, m: &LocalModel) -> u64 {
    let map: BTreeMap<String, u64> = load_json(&usage_file(app)).unwrap_or_default();
    map.get(&m.id).copied().unwrap_or_else(|| {
        // Never started: the day it arrived on this PC.
        std::fs::metadata(&m.path)
            .and_then(|x| x.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0)
    })
}

// ---------- free up space ----------

/// What kind of thing a row of "Free up space" is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CleanupKind {
    UnusedModel,
    OldBasalt,
    PartialDownload,
    Cache,
}

/// One thing that can be removed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupItem {
    /// What to pass back to [`remove_cleanup`].
    pub id: String,
    pub kind: CleanupKind,
    pub title: String,
    /// One plain line under the title.
    pub detail: String,
    pub size: u64,
    /// Unix seconds, for models.
    pub last_used: Option<u64>,
    /// The sentence the confirm dialog shows: exactly what will be deleted.
    pub confirm: String,
}

fn gb(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{:.1} GB", bytes as f64 / 1e9)
    } else {
        format!("{:.1} MB", bytes as f64 / 1e6)
    }
}

/// Total size of a folder, never following links.
fn tree_size(dir: &Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return 0;
    };
    rd.flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => tree_size(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map(|m| m.len()).unwrap_or(0),
            _ => 0,
        })
        .sum()
}

/// `.part` files under the models folder (links are not followed).
fn partial_files(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let Ok(t) = e.file_type() else { continue };
        let p = e.path();
        if t.is_dir() && depth < 4 {
            partial_files(&p, depth + 1, out);
        } else if t.is_file() && p.extension().is_some_and(|x| x == "part") {
            out.push(p);
        }
    }
}

/// Everything the clean-up may offer right now. `in_use` holds the ids of models that are running or kept
/// ready; `names` gives each model's display name.
pub fn list_cleanup(
    loc: &Locations,
    local: &[LocalModel],
    names: &dyn Fn(&LocalModel) -> String,
    in_use: &[String],
    now: u64,
) -> Vec<CleanupItem> {
    let mut out = Vec::new();
    let adopted = crate::discover::adopted_model_files(&loc.app);
    let owned: HashSet<String> = manifest_read(&loc.models).into_iter().collect();

    // Models: Onyx's own downloads that are idle.
    for m in local {
        let canon = std::fs::canonicalize(&m.path).unwrap_or_else(|_| m.path.clone());
        let busy = in_use
            .iter()
            .any(|u| *u == m.id || m.catalog_id.as_deref() == Some(u.as_str()));
        if m.adopted || adopted.contains(&canon) || busy || !owned.contains(&m.id) {
            continue;
        }
        let last = last_used(&loc.app, m);
        if now.saturating_sub(last) < UNUSED_DAYS * DAY {
            continue;
        }
        let name = names(m);
        let days = now.saturating_sub(last) / DAY;
        out.push(CleanupItem {
            id: format!("model:{}", m.id),
            kind: CleanupKind::UnusedModel,
            title: name.clone(),
            detail: format!("Not used for {days} days · {}", gb(m.size)),
            size: m.size,
            last_used: Some(last),
            confirm: format!(
                "This permanently deletes {name} ({}) from {}. You can download it again later.",
                gb(m.size),
                m.path.display()
            ),
        });
    }

    // Old Basalt versions beyond the kept rollback one.
    if let Some(cur) = crate::release::read_current(&loc.basalt).filter(|c| !c.adopted) {
        for (version, dir) in old_basalt_versions(loc, &cur.version) {
            let size = tree_size(&dir);
            out.push(CleanupItem {
                id: format!("basalt:{version}"),
                kind: CleanupKind::OldBasalt,
                title: format!("Basalt {version}"),
                detail: format!("An older version of the engine · {}", gb(size)),
                size,
                last_used: None,
                confirm: format!(
                    "This deletes the old Basalt {version} folder ({}) at {}. The version you use and the one kept for “Go back” stay.",
                    gb(size),
                    dir.display()
                ),
            });
        }
    }

    // Leftover partial downloads and an unfinished update.
    for p in leftover_partials(loc) {
        let size = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
        let rel = p
            .strip_prefix(&loc.models)
            .map(|r| r.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        out.push(CleanupItem {
            id: format!("partial:{rel}"),
            kind: CleanupKind::PartialDownload,
            title: p.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            detail: format!("A download that was never finished · {}", gb(size)),
            size,
            last_used: None,
            confirm: format!(
                "This deletes the unfinished download {} ({}). Nothing you downloaded completely is touched.",
                p.display(),
                gb(size)
            ),
        });
    }
    let hf = loc.app.join("config").join("hf-details");
    let hf_size = tree_size(&hf);
    if hf_size > 0 {
        out.push(CleanupItem {
            id: "cache:hf-details".into(),
            kind: CleanupKind::Cache,
            title: "Saved model cards".into(),
            detail: format!("Copies of Hugging Face pages kept for offline use · {}", gb(hf_size)),
            size: hf_size,
            last_used: None,
            confirm: format!(
                "This deletes the saved copies of model pages in {}. They are fetched again when you open a model.",
                hf.display()
            ),
        });
    }
    out.sort_by_key(|i| std::cmp::Reverse(i.size));
    out
}

/// Version folders in the Basalt folder that are neither in use, nor the kept "Go back" one, nor adopted.
fn old_basalt_versions(loc: &Locations, current: &str) -> Vec<(String, PathBuf)> {
    let root = &loc.basalt;
    if !crate::uninstall::usable_root(root) || !root.join(crate::release::CURRENT_FILE).is_file() {
        return Vec::new();
    }
    let keep_back = crate::update::previous_version(root, current);
    let mut protected: Vec<PathBuf> = crate::discover::load_record(&loc.app)
        .basalt
        .map(|b| b.path)
        .into_iter()
        .collect();
    protected.extend(
        crate::release::read_current(root)
            .filter(|c| c.adopted)
            .map(|c| c.path),
    );
    let versions = crate::release::list_installed_versions(root);
    crate::release::owned_entries_except(root, &protected)
        .into_iter()
        .filter_map(|dir| {
            let name = dir.file_name()?.to_string_lossy().into_owned();
            let ok = dir.is_dir()
                && !crate::uninstall::is_link(&dir)
                && versions.contains(&name)
                && name != current
                && keep_back.as_deref() != Some(name.as_str());
            ok.then_some((name, dir))
        })
        .collect()
}

/// `.part` files no download is working on (paused and failed downloads keep theirs), and the staging folder of an
/// update nobody is fetching.
fn leftover_partials(loc: &Locations) -> Vec<PathBuf> {
    if !crate::uninstall::usable_root(&loc.models) {
        return Vec::new();
    }
    let wanted: HashSet<PathBuf> = load_items(&loc.app)
        .into_iter()
        .filter(|i| !matches!(i.state, DownloadState::Done | DownloadState::Cancelled))
        .flat_map(|i| {
            i.parts
                .iter()
                .map(|p| part_path(&i.dest_dir.join(&p.name)))
                .collect::<Vec<_>>()
        })
        .collect();
    let mut found = Vec::new();
    partial_files(&loc.models, 0, &mut found);
    found.retain(|p| !wanted.contains(p) && !crate::uninstall::is_link(p));
    found
}

/// Removes one row of "Free up space" after the person confirmed it. The row is looked up again from the disk,
/// so only what [`list_cleanup`] would offer right now can go: never an adopted file, a model in use, the kept
/// rollback Basalt, or anything outside Onyx's own folders. Returns the bytes freed.
pub fn remove_cleanup(
    loc: &Locations,
    local: &[LocalModel],
    in_use: &[String],
    id: &str,
    confirmed: bool,
    now: u64,
) -> Result<u64> {
    if !confirmed {
        return Err(OnyxError::Invalid(
            "Confirm what will be deleted first.".into(),
        ));
    }
    let offered = list_cleanup(loc, local, &|m| m.file.clone(), in_use, now);
    let item = offered.iter().find(|i| i.id == id).ok_or_else(|| {
        OnyxError::Invalid("That item can't be removed (it may be in use, or already gone).".into())
    })?;
    match item.kind {
        CleanupKind::UnusedModel => {
            let local_id = id.strip_prefix("model:").unwrap_or_default();
            crate::download::delete_model(&loc.models, local_id)?;
        }
        CleanupKind::OldBasalt => {
            let version = id.strip_prefix("basalt:").unwrap_or_default();
            let cur = crate::release::read_current(&loc.basalt)
                .ok_or_else(|| OnyxError::Invalid("Basalt isn't set up here.".into()))?;
            let (_, dir) = old_basalt_versions(loc, &cur.version)
                .into_iter()
                .find(|(v, _)| v == version)
                .ok_or_else(|| OnyxError::Invalid("That version can't be removed.".into()))?;
            std::fs::remove_dir_all(dir)?;
        }
        CleanupKind::PartialDownload => {
            let rel = id.strip_prefix("partial:").unwrap_or_default();
            let path = crate::uninstall::listed_target(&loc.models, rel)
                .filter(|p| p.extension().is_some_and(|x| x == "part"))
                .ok_or_else(|| OnyxError::Invalid("That file can't be removed.".into()))?;
            std::fs::remove_file(&path)?;
            // A staging folder left empty goes with it.
            if let Some(dir) = path.parent() {
                if dir != loc.models {
                    let _ = std::fs::remove_dir(dir);
                }
            }
            let _ = std::fs::remove_dir(loc.models.join(UPDATES_DIR));
        }
        CleanupKind::Cache => {
            let _ = std::fs::remove_dir_all(loc.app.join("config").join("hf-details"));
        }
    }
    Ok(item.size)
}

#[cfg(test)]
mod tests;
