//! P17: keep Basalt up to date. Check for a newer signed release, install it beside the current
//! version, switch only when no reply is being written, check it works, and go back if it doesn't.
//!
//! Verification is never repeated here: releases come from `release::fetch_*` (minisign on
//! `release.json`) and archives from `release::download_with` (size and SHA-256).

use crate::doctor::DoctorReport;
use crate::error::{OnyxError, Result};
use crate::paths::Locations;
use crate::release::{
    self, compare_versions, list_installed_versions, prune_versions, read_current, unpack_version,
    Asset, Release, Version,
};
use crate::server::{ServerManager, ServerState};
use crate::store;
use crate::{Progress, ProgressFn};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};
use std::time::Duration;

/// Basalt versions (major.minor, inclusive) this Onyx Studio has been tested with.
/// A newer release outside this range is shown as "not yet tested" and is not offered by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TestedRange {
    pub min: (u32, u32),
    pub max: (u32, u32),
}

impl TestedRange {
    /// Whether the version's major.minor lies inside the range.
    pub fn contains(&self, v: &Version) -> bool {
        let mm = (v.major, v.minor);
        mm >= self.min && mm <= self.max
    }
}

/// The range this build of Onyx Studio was tested against.
pub const TESTED_BASALT: TestedRange = TestedRange {
    min: (0, 8),
    max: (0, 8),
};

/// How often the automatic check runs.
pub const CHECK_EVERY_SECS: u64 = 24 * 60 * 60;
/// The release page for a tag (the "What's new" link).
pub const RELEASE_PAGE_BASE: &str = "https://github.com/jesdga95/basalt/releases/tag";

/// Where a Basalt release stands compared with the installed one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UpdateStatus {
    /// Nothing newer (or nothing known yet).
    UpToDate,
    /// Newer and inside the tested range: offered.
    Ready,
    /// Newer but outside the tested range: not offered by default.
    NotTested,
}

/// Decides how `latest` compares with `current`. Pre-releases and unreadable versions are never offered.
pub fn classify(current: &str, latest: &str, range: &TestedRange) -> UpdateStatus {
    let (Some(cur), Some(new)) = (Version::parse(current), Version::parse(latest)) else {
        return UpdateStatus::UpToDate;
    };
    if new.pre || new <= cur {
        return UpdateStatus::UpToDate;
    }
    if range.contains(&new) {
        UpdateStatus::Ready
    } else {
        UpdateStatus::NotTested
    }
}

// ---------- what the screens see ----------

/// The update picture for the screens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateState {
    /// This PC runs Basalt itself (false on a client: nothing about updates shows).
    pub applicable: bool,
    pub auto_check: bool,
    pub current: Option<String>,
    pub latest: Option<String>,
    pub status: UpdateStatus,
    /// Release notes text from `release.json`, when it has some.
    pub notes: Option<String>,
    /// The release page, for "What's new".
    pub notes_url: Option<String>,
    /// The older version kept for "Go back", if any (P29: or the user's own Basalt).
    pub previous: Option<String>,
    /// P29: the Basalt in use is the user's own; an update installs beside it and never changes it.
    #[serde(default)]
    pub adopted: bool,
    /// When the last check ran (Unix seconds).
    pub last_checked: Option<u64>,
    /// The new version passed only Basalt's own health check; its first real start is being watched.
    pub unverified: bool,
    /// That first start failed: offer "Go back".
    pub start_failed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Stored {
    auto_check: bool,
    last_checked: Option<u64>,
    latest: Option<String>,
    notes: Option<String>,
    notes_url: Option<String>,
    unverified: bool,
    start_failed: bool,
}

impl Default for Stored {
    fn default() -> Self {
        Stored {
            auto_check: true,
            last_checked: None,
            latest: None,
            notes: None,
            notes_url: None,
            unverified: false,
            start_failed: false,
        }
    }
}

fn stored_path(app: &Path) -> PathBuf {
    app.join("config").join("basalt-update.json")
}

fn load_stored(app: &Path) -> Stored {
    store::load_json(&stored_path(app)).unwrap_or_default()
}

/// Seconds since 1970.
pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Whether the daily check is due.
pub fn check_due(last_checked: Option<u64>, now: u64) -> bool {
    last_checked.is_none_or(|t| now.saturating_sub(t) >= CHECK_EVERY_SECS)
}

/// The newest installed version that is older than `current` (the one "Go back" returns to).
pub fn previous_version(basalt_root: &Path, current: &str) -> Option<String> {
    list_installed_versions(basalt_root)
        .into_iter()
        .rev()
        .find(|v| compare_versions(v, current) == Some(Ordering::Less))
        .filter(|v| {
            basalt_root
                .join(v)
                .join("bin")
                .join(release::basalt_exe())
                .is_file()
        })
}

/// Where "Go back" goes: the newest older version Onyx kept, else (P29) the user's own Basalt that an
/// update was installed beside.
pub fn rollback_target(
    locations: &Locations,
    cur: &release::CurrentInstall,
) -> Option<release::CurrentInstall> {
    let exe_ok = |d: &Path| d.join("bin").join(release::basalt_exe()).is_file();
    if let Some(v) = previous_version(&locations.basalt, &cur.version) {
        let dir = locations.basalt.join(&v);
        return Some(release::CurrentInstall {
            version: v,
            path: dir,
            installed_at: release::utc_now_iso(),
            adopted: false,
            exe_sha256: None,
            doctor_ok: None,
        });
    }
    if cur.adopted {
        return None;
    }
    let theirs = crate::discover::load_record(&locations.app).basalt?;
    (exe_ok(&theirs.path) && theirs.path != cur.path).then(|| release::CurrentInstall {
        version: theirs.version,
        path: theirs.path,
        installed_at: release::utc_now_iso(),
        adopted: true,
        exe_sha256: theirs.exe_sha256,
        doctor_ok: Some(true),
    })
}

/// Reads the update picture from disk. No network.
pub fn get_update_state(locations: &Locations) -> UpdateState {
    let stored = load_stored(&locations.app);
    let current = read_current(&locations.basalt)
        .filter(|c| c.path.join("bin").join(release::basalt_exe()).is_file())
        .map(|c| c.version);
    let Some(cur) = current else {
        return UpdateState {
            applicable: false,
            auto_check: stored.auto_check,
            current: None,
            latest: None,
            status: UpdateStatus::UpToDate,
            notes: None,
            notes_url: None,
            previous: None,
            adopted: false,
            last_checked: stored.last_checked,
            unverified: false,
            start_failed: false,
        };
    };
    let status = stored
        .latest
        .as_deref()
        .map(|l| classify(&cur, l, &TESTED_BASALT))
        .unwrap_or(UpdateStatus::UpToDate);
    UpdateState {
        applicable: true,
        auto_check: stored.auto_check,
        previous: read_current(&locations.basalt)
            .and_then(|c| rollback_target(locations, &c))
            .map(|t| t.version),
        adopted: read_current(&locations.basalt).is_some_and(|c| c.adopted),
        current: Some(cur),
        latest: stored.latest,
        status,
        notes: stored.notes,
        notes_url: stored.notes_url,
        last_checked: stored.last_checked,
        unverified: stored.unverified,
        start_failed: stored.start_failed,
    }
}

fn set_flags(app: &Path, unverified: bool, start_failed: bool) -> Result<()> {
    let mut s = load_stored(app);
    s.unverified = unverified;
    s.start_failed = start_failed;
    store::save_json(&stored_path(app), &s)
}

/// Whether the first real start after an update is still being watched.
pub fn is_unverified(app: &Path) -> bool {
    load_stored(app).unverified
}

/// Reports how a real start went. While the new version is unverified, a start that reaches ready
/// clears the watch and one that crashes first raises `start_failed` ("Go back to ...?").
pub fn note_start_result(app: &Path, reached_ready: bool) -> Result<()> {
    let s = load_stored(app);
    if !s.unverified {
        return Ok(());
    }
    if reached_ready {
        set_flags(app, false, false)
    } else {
        set_flags(app, true, true)
    }
}

/// Turns the daily check on or off.
pub fn set_auto_check(app: &Path, on: bool) -> Result<()> {
    let mut s = load_stored(app);
    s.auto_check = on;
    store::save_json(&stored_path(app), &s)
}

/// Remembers what a verified release said, and when we looked.
pub fn record_check(locations: &Locations, release: &Release, now: u64) -> Result<UpdateState> {
    let mut s = load_stored(&locations.app);
    s.last_checked = Some(now);
    s.latest = Some(release.manifest.version.clone());
    s.notes = release
        .manifest
        .notes
        .clone()
        .filter(|n| !n.trim().is_empty());
    s.notes_url = Some(format!("{RELEASE_PAGE_BASE}/{}", release.manifest.tag));
    store::save_json(&stored_path(&locations.app), &s)?;
    Ok(get_update_state(locations))
}

/// Looks at GitHub for the latest signed release and records it.
pub async fn check_for_update(locations: &Locations) -> Result<UpdateState> {
    if !get_update_state(locations).applicable {
        return Ok(get_update_state(locations));
    }
    let release = release::fetch_latest_release().await?;
    record_check(locations, &release, now_secs())
}

// ---------- planning ----------

/// What an update will download.
#[derive(Debug, Clone)]
pub struct UpdatePlan {
    pub version: String,
    pub asset: Asset,
    pub url: String,
}

/// Decides whether `release` may be installed over `current` and which file to fetch.
/// A release outside [`TESTED_BASALT`] needs `allow_untested`.
pub fn plan_update(
    current: &str,
    release: &Release,
    platform: &str,
    allow_untested: bool,
) -> Result<UpdatePlan> {
    let m = &release.manifest;
    match classify(current, &m.version, &TESTED_BASALT) {
        UpdateStatus::UpToDate => {
            return Err(OnyxError::Invalid("Basalt is already up to date.".into()))
        }
        UpdateStatus::NotTested if !allow_untested => {
            return Err(OnyxError::Invalid(
                "This Basalt release hasn't been tested with this version of Onyx Studio yet."
                    .into(),
            ))
        }
        _ => {}
    }
    let asset = m.asset_for(platform).ok_or_else(|| {
        OnyxError::Unsupported(format!(
            "This Basalt release has no download for this computer ({platform})."
        ))
    })?;
    let url = release.urls.get(&asset.name).ok_or_else(|| {
        OnyxError::BadRelease(format!("the release has no file named {}", asset.name))
    })?;
    Ok(UpdatePlan {
        version: m.version.clone(),
        asset: asset.clone(),
        url: url.clone(),
    })
}

// ---------- replies in progress ----------

static REPLIES: AtomicUsize = AtomicUsize::new(0);

/// Held while a reply is being written; an update waits until none is held.
pub struct ReplyGuard(());

impl ReplyGuard {
    /// Marks a reply as started.
    pub fn begin() -> Self {
        REPLIES.fetch_add(1, AtomicOrdering::SeqCst);
        ReplyGuard(())
    }
}

impl Drop for ReplyGuard {
    fn drop(&mut self) {
        REPLIES.fetch_sub(1, AtomicOrdering::SeqCst);
    }
}

/// Whether any reply is being written right now.
pub fn reply_in_progress() -> bool {
    REPLIES.load(AtomicOrdering::SeqCst) > 0
}

static UPDATING: AtomicUsize = AtomicUsize::new(0);

/// Held while the AI is being switched to another version; new replies are refused meanwhile.
pub struct UpdatingGuard(());

impl UpdatingGuard {
    /// Marks the switch as started.
    pub fn begin() -> Self {
        UPDATING.fetch_add(1, AtomicOrdering::SeqCst);
        UpdatingGuard(())
    }
}

impl Drop for UpdatingGuard {
    fn drop(&mut self) {
        UPDATING.fetch_sub(1, AtomicOrdering::SeqCst);
    }
}

/// Refuses a new reply while the AI is being switched to another version.
pub fn check_not_updating() -> Result<()> {
    if UPDATING.load(AtomicOrdering::SeqCst) > 0 {
        return Err(OnyxError::Server(
            "The AI is updating, back in a moment.".into(),
        ));
    }
    Ok(())
}

// ---------- applying ----------

/// What the update code needs from the running app. The Tauri shell implements it with the real
/// server start path; tests use a fake.
#[async_trait::async_trait]
pub trait UpdateHost: Send + Sync {
    /// A reply is being written.
    fn reply_in_progress(&self) -> bool;
    /// The AI is running (or starting) on this PC.
    fn server_running(&self) -> bool;
    /// A model is downloaded, so the AI could be started at all.
    async fn has_model(&self) -> bool;
    /// Stops new replies from starting until the returned guard is dropped.
    fn block_new_replies(&self) -> Box<dyn std::any::Any + Send>;
    async fn stop_server(&self) -> Result<()>;
    /// Starts the AI with the user's current settings, using whatever `current.json` names.
    async fn start_server(&self) -> Result<()>;
    /// Waits for `/health` to be ready and one token to come back.
    async fn wait_ready(&self, timeout: Duration) -> Result<()>;
    /// `basalt doctor --json` for that folder.
    async fn run_doctor(&self, basalt_dir: &Path) -> Result<DoctorReport>;
    /// Python and cuBLAS for a freshly unpacked version (the same steps as the first install).
    async fn prepare_runtime(&self, basalt_dir: &Path, progress: ProgressFn<'_>) -> Result<()>;
    /// The last lines of Basalt's log, for "Show details".
    fn log_tail(&self) -> Vec<String>;
}

/// Timings and switches for an update.
#[derive(Debug, Clone)]
pub struct ApplyOptions {
    pub platform: String,
    /// Install a release outside the tested range (Advanced > "Install anyway").
    pub allow_untested: bool,
    /// How long the new version gets to become ready.
    pub health_timeout: Duration,
    /// How often to look whether a reply is still being written.
    pub idle_poll: Duration,
    /// How long to wait for replies to finish before giving up.
    pub idle_max: Duration,
}

impl Default for ApplyOptions {
    fn default() -> Self {
        ApplyOptions {
            platform: release::platform_key(),
            allow_untested: false,
            health_timeout: Duration::from_secs(180),
            idle_poll: Duration::from_millis(500),
            idle_max: Duration::from_secs(600),
        }
    }
}

/// How an update or "Go back" ended. Failures are results, not errors, so the screen can show the
/// plain message, the log lines and "Try again".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateResult {
    pub ok: bool,
    /// The version in use now.
    pub version: String,
    pub message: String,
    /// What went wrong and the log tail (for "Show details"). Empty on success.
    pub details: Vec<String>,
}

pub(crate) struct Failure {
    pub(crate) error: OnyxError,
    pub(crate) details: Vec<String>,
}

impl From<OnyxError> for Failure {
    fn from(error: OnyxError) -> Self {
        Failure {
            error,
            details: Vec::new(),
        }
    }
}

fn up(p: ProgressFn<'_>, stage: &str, done: u64, total: u64, message: &str) {
    p(Progress::new("update", stage, done, total, message));
}

fn nice(v: &str) -> String {
    format!("v{}", v.trim_start_matches('v'))
}

async fn wait_for_idle(
    host: &dyn UpdateHost,
    opts: &ApplyOptions,
    progress: ProgressFn<'_>,
) -> Result<()> {
    let start = std::time::Instant::now();
    let mut told = false;
    while host.reply_in_progress() {
        if start.elapsed() >= opts.idle_max {
            return Err(OnyxError::Server(
                "A reply is still being written. Try the update again when it has finished.".into(),
            ));
        }
        if !told {
            up(
                progress,
                "wait",
                0,
                1,
                "Waiting for the current reply to finish",
            );
            told = true;
        }
        tokio::time::sleep(opts.idle_poll).await;
    }
    Ok(())
}

/// Waits for replies to finish, then blocks new ones. Returns the block (held until dropped).
pub async fn wait_and_block(
    host: &dyn UpdateHost,
    opts: &ApplyOptions,
    progress: ProgressFn<'_>,
) -> Result<Box<dyn std::any::Any + Send>> {
    loop {
        wait_for_idle(host, opts, progress).await?;
        let block = host.block_new_replies();
        // A reply may have started between the last look and the block.
        if !host.reply_in_progress() {
            return Ok(block);
        }
        drop(block);
    }
}

/// Switches `current.json` to `to`, restarts the AI and checks it. On any failure `current.json`
/// goes back to `from`, the AI is restarted on it (when it was running) and the failure is returned.
/// `remove_on_fail` deletes the `to` folder (a fresh install that never worked).
#[allow(clippy::too_many_arguments)]
pub(crate) async fn switch_and_verify(
    host: &dyn UpdateHost,
    root: &Path,
    from: &release::CurrentInstall,
    to: &release::CurrentInstall,
    remove_on_fail: bool,
    opts: &ApplyOptions,
    progress: ProgressFn<'_>,
) -> std::result::Result<(), Failure> {
    let to_dir = to.path.as_path();
    // `remove_on_fail` deletes a version Onyx just unpacked, never the user's own Basalt.
    let remove_on_fail = remove_on_fail && !to.adopted;
    let was_running = host.server_running();
    up(progress, "restart", 0, 1, "Restarting the AI…");
    if !was_running {
        // The AI isn't running: don't load a model just for a check (minutes, many GB of memory).
        // Basalt's own health check must pass; the first real start is watched afterwards.
        let note = if host.has_model().await {
            "Checking the new Basalt"
        } else {
            "Checking the new Basalt (no model is downloaded yet)"
        };
        up(progress, "check", 0, 1, note);
        release::write_current_full(root, to.clone())?;
        let verdict = match host.run_doctor(to_dir).await {
            Ok(r) if r.ok => Ok(()),
            Ok(_) => Err(OnyxError::Tool(
                "Basalt's own health check found a problem".into(),
            )),
            Err(e) => Err(e),
        };
        return match verdict {
            Ok(()) => {
                up(progress, "restart", 1, 1, "The new Basalt checks out");
                Ok(())
            }
            Err(error) => {
                release::write_current_full(root, from.clone())?;
                if remove_on_fail {
                    let _ = std::fs::remove_dir_all(to_dir);
                }
                Err(Failure {
                    details: vec![error.message()],
                    error,
                })
            }
        };
    }
    host.stop_server().await?;
    release::write_current_full(root, to.clone())?;
    let attempt = async {
        host.start_server().await?;
        host.wait_ready(opts.health_timeout).await?;
        let report = host.run_doctor(to_dir).await?;
        if !report.ok {
            return Err(OnyxError::Tool(
                "Basalt's own health check found a problem".into(),
            ));
        }
        Ok::<(), OnyxError>(())
    }
    .await;
    match attempt {
        Ok(()) => {
            up(progress, "restart", 1, 1, "The AI is running");
            Ok(())
        }
        Err(error) => {
            let mut details = vec![error.message()];
            details.extend(host.log_tail());
            let _ = host.stop_server().await;
            release::write_current_full(root, from.clone())?;
            if remove_on_fail {
                let _ = std::fs::remove_dir_all(to_dir);
            }
            let _ = host.start_server().await;
            Err(Failure { error, details })
        }
    }
}

fn failed(kept: &str, what: &str, f: Failure) -> UpdateResult {
    let mut details = f.details;
    if details.is_empty() {
        details.push(f.error.message());
    }
    UpdateResult {
        ok: false,
        version: kept.to_string(),
        message: format!(
            "{what} didn't work, so Onyx Studio kept {}. Your AI is running as before.",
            nice(kept)
        ),
        details,
    }
}

/// Installs `release` beside the current version and switches to it when it passes its checks.
/// Nothing the user relies on changes unless every check passes.
pub async fn apply_update(
    host: &dyn UpdateHost,
    locations: &Locations,
    release: &Release,
    opts: &ApplyOptions,
    progress: ProgressFn<'_>,
) -> UpdateResult {
    let Some(old) = read_current(&locations.basalt) else {
        return failed(
            "",
            "The update",
            OnyxError::NotFound("Basalt isn't installed yet. Finish setup first.".into()).into(),
        );
    };
    match apply_inner(host, locations, release, &old, opts, progress).await {
        Ok(version) => UpdateResult {
            ok: true,
            message: format!("Updated to {}.", nice(&version)),
            version,
            details: Vec::new(),
        },
        Err(f) => failed(&old.version, "The update", f),
    }
}

async fn apply_inner(
    host: &dyn UpdateHost,
    locations: &Locations,
    release: &Release,
    old: &release::CurrentInstall,
    opts: &ApplyOptions,
    progress: ProgressFn<'_>,
) -> std::result::Result<String, Failure> {
    let root = &locations.basalt;
    let plan = plan_update(&old.version, release, &opts.platform, opts.allow_untested)?;

    // Download: same size and SHA-256 check as the first install.
    let archive = locations.app.join("downloads").join(&plan.asset.name);
    let relay = |p: Progress| {
        progress(Progress {
            job: "update".into(),
            ..p
        })
    };
    release::download_with(
        &release::http_client()?,
        &plan.url,
        &archive,
        Some(plan.asset.size),
        &plan.asset.sha256,
        &relay,
        "download",
        &format!("Downloading Basalt {}", nice(&plan.version)),
    )
    .await?;

    up(
        progress,
        "check",
        0,
        1,
        "Checking and unpacking the download",
    );
    let new_dir = unpack_version(&archive, root, &plan.version)?;
    let _ = std::fs::remove_file(&archive);
    let result = async {
        up(progress, "install", 0, 1, "Installing");
        host.prepare_runtime(&new_dir, progress).await?;
        up(
            progress,
            "install",
            1,
            1,
            "Installed beside your current version",
        );
        wait_and_block(host, opts, progress).await
    }
    .await;
    let block = match result {
        Ok(b) => b,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&new_dir);
            return Err(e.into());
        }
    };
    let was_running = host.server_running();

    let new_cur = release::CurrentInstall {
        version: plan.version.clone(),
        path: new_dir.clone(),
        installed_at: release::utc_now_iso(),
        adopted: false,
        exe_sha256: None,
        doctor_ok: None,
    };
    switch_and_verify(host, root, old, &new_cur, true, opts, progress).await?;
    drop(block);
    // Only a full start proves the new version; otherwise its first real start is watched.
    let _ = set_flags(&locations.app, !was_running, false);

    // The new version works: keep it and exactly one older version.
    let _ = prune_versions(root, &[plan.version.as_str(), old.version.as_str()]);
    Ok(plan.version)
}

/// Goes back to the previous version kept on disk.
pub async fn rollback_update(
    host: &dyn UpdateHost,
    locations: &Locations,
    opts: &ApplyOptions,
    progress: ProgressFn<'_>,
) -> UpdateResult {
    let root = &locations.basalt;
    let Some(cur) = read_current(root) else {
        return failed(
            "",
            "Going back",
            OnyxError::NotFound("Basalt isn't installed yet.".into()).into(),
        );
    };
    let outcome: std::result::Result<String, Failure> = async {
        let target = rollback_target(locations, &cur).ok_or_else(|| {
            OnyxError::NotFound("There's no earlier version kept on this PC.".into())
        })?;
        let prev = target.version.clone();
        let block = wait_and_block(host, opts, progress).await?;
        switch_and_verify(host, root, &cur, &target, false, opts, progress).await?;
        drop(block);
        // The older version was proven before; nothing is left to watch.
        let _ = set_flags(&locations.app, false, false);
        Ok(prev)
    }
    .await;
    match outcome {
        Ok(v) => UpdateResult {
            ok: true,
            message: format!("Went back to {}.", nice(&v)),
            version: v,
            details: Vec::new(),
        },
        Err(f) => failed(&cur.version, "Going back", f),
    }
}

// ---------- the real health check ----------

/// Waits until the server reports ready, then asks for one token. Used by the shell's [`UpdateHost`].
pub async fn wait_until_ready(
    mgr: &ServerManager,
    api_key: Option<&str>,
    timeout: Duration,
) -> Result<()> {
    let deadline = std::time::Instant::now() + timeout;
    let (port, model) = loop {
        let s = mgr.status();
        match s.state {
            ServerState::Running | ServerState::Asleep | ServerState::External => {
                break (s.port.unwrap_or(8080), s.model)
            }
            ServerState::Crashed | ServerState::Stopped => {
                return Err(OnyxError::Server(s.message.unwrap_or_else(|| {
                    "The new Basalt stopped before it was ready.".into()
                })))
            }
            ServerState::Starting => {}
        }
        if std::time::Instant::now() >= deadline {
            return Err(OnyxError::Server(
                "The new Basalt didn't become ready in time.".into(),
            ));
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    };
    let left = deadline.saturating_duration_since(std::time::Instant::now());
    one_token_completion(
        &format!("http://127.0.0.1:{port}"),
        model.as_deref(),
        api_key,
        left.max(Duration::from_secs(10)),
    )
    .await
}

/// Asks the server at `base` for a single token.
pub async fn one_token_completion(
    base: &str,
    model: Option<&str>,
    api_key: Option<&str>,
    timeout: Duration,
) -> Result<()> {
    let client = reqwest::Client::builder().timeout(timeout).build()?;
    let mut body = serde_json::json!({
        "messages": [{"role": "user", "content": "Hi"}],
        "max_tokens": 1,
        "stream": false,
    });
    if let Some(m) = model {
        body["model"] = m.into();
    }
    let mut req = client
        .post(format!("{base}/v1/chat/completions"))
        .json(&body);
    if let Some(k) = api_key {
        req = req.bearer_auth(k);
    }
    let resp = req
        .send()
        .await
        .map_err(|_| OnyxError::Server("The new Basalt didn't answer a test message.".into()))?;
    if !resp.status().is_success() {
        return Err(OnyxError::Server(format!(
            "The new Basalt refused a test message ({}).",
            resp.status().as_u16()
        )));
    }
    let v: serde_json::Value = resp
        .json()
        .await
        .map_err(|_| OnyxError::Server("The new Basalt's test answer couldn't be read.".into()))?;
    if v["choices"].as_array().is_some_and(|c| !c.is_empty()) {
        Ok(())
    } else {
        Err(OnyxError::Server(
            "The new Basalt's test answer was empty.".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    /// The app updates from GitHub's "latest release" address, which skips pre-releases and answers 404 for them.
    /// So the release workflow must publish normal releases and check that the address answers.
    #[test]
    fn releases_are_published_so_the_latest_address_answers() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let yml = std::fs::read_to_string(root.join(".github/workflows/release.yml")).unwrap();
        let conf = std::fs::read_to_string(root.join("src-tauri/tauri.conf.json")).unwrap();
        assert!(conf.contains("/releases/latest/download/latest.json"));
        assert!(!yml.contains("prerelease=true") && !yml.contains("prerelease=$"), "never publish as a pre-release");
        assert!(yml.contains("-F prerelease=false"));
        assert!(yml.contains("make_latest=true"));
        assert!(yml.contains("releases/latest/download/latest.json"), "the publish job checks the update address");
        // The previous release's latest.json answering must not pass the check: the version inside is compared.
        assert!(
            yml.contains("jq -r '.version // empty'") && yml.contains(r#"[ "$found" = "$VERSION" ]"#),
            "the update-address check compares the version inside latest.json with this release"
        );
    }

    use super::*;
    use crate::release::write_current;
    use crate::release::{fetch_release_direct, http_client, Manifest};
    use sha2::{Digest, Sha256};
    use std::io::{Cursor, Write};
    use std::sync::{Arc, Mutex};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const PLATFORM: &str = "linux-x64";

    fn noop(_: Progress) {}

    fn keypair() -> (String, minisign::SecretKey) {
        let minisign::KeyPair { pk, sk } =
            minisign::KeyPair::generate_unencrypted_keypair(minisign::KeyAlgorithm::Ed25519)
                .unwrap();
        (pk.to_base64(), sk)
    }

    fn sign(sk: &minisign::SecretKey, data: &[u8]) -> String {
        minisign::sign(
            None,
            sk,
            Cursor::new(data),
            Some("trusted"),
            Some("untrusted"),
        )
        .unwrap()
        .to_string()
    }

    fn zip_bytes(version: &str) -> Vec<u8> {
        let mut buf = Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut buf);
            z.start_file(
                format!("basalt-{version}/bin/{}", release::basalt_exe()),
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
            z.write_all(version.as_bytes()).unwrap();
            z.finish().unwrap();
        }
        buf.into_inner()
    }

    /// A signed release on a local server whose archive hashes to `sha_of` (so tests can break it).
    struct Fixture {
        server: MockServer,
        pk: String,
    }

    async fn serve(version: &str, break_hash: bool, tamper_manifest: bool) -> Fixture {
        let (pk, sk) = keypair();
        let archive = zip_bytes(version);
        let name = format!("basalt-v{version}-{PLATFORM}.zip");
        let sha = if break_hash {
            "0".repeat(64)
        } else {
            hex::encode(Sha256::digest(&archive))
        };
        let json = serde_json::to_vec(&serde_json::json!({
            "schema": 1, "version": version, "tag": format!("v{version}"), "commit": "a".repeat(40),
            "min_driver": 580, "notes": "Faster and fixed.",
            "assets": [{"name": name, "platform": PLATFORM, "size": archive.len(), "sha256": sha}]
        }))
        .unwrap();
        let sig = sign(&sk, &json);
        let served = if tamper_manifest {
            let mut b = json.clone();
            b[12] ^= 1;
            b
        } else {
            json
        };
        let server = MockServer::start().await;
        for (p, body) in [
            ("/release.json", served),
            ("/release.json.minisig", sig.into_bytes()),
        ] {
            Mock::given(method("GET"))
                .and(path(p))
                .respond_with(ResponseTemplate::new(200).set_body_bytes(body))
                .mount(&server)
                .await;
        }
        Mock::given(method("GET"))
            .and(path(format!("/dl/v{version}/{name}")))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(archive))
            .mount(&server)
            .await;
        Fixture { server, pk }
    }

    async fn fetch(fx: &Fixture) -> Result<Release> {
        fetch_release_direct(
            &http_client().unwrap(),
            &fx.server.uri(),
            &format!("{}/dl", fx.server.uri()),
            &fx.pk,
        )
        .await
    }

    /// An installed `version` with a fake `bin/basalt`, named by `current.json`.
    fn install_fake(root: &Path, version: &str, make_current: bool) -> PathBuf {
        let dir = root.join(version);
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        std::fs::write(dir.join("bin").join(release::basalt_exe()), b"x").unwrap();
        if make_current {
            write_current(root, version, &dir).unwrap();
        }
        dir
    }

    fn locations(dir: &Path) -> Locations {
        Locations {
            app: dir.join("app"),
            basalt: dir.join("basalt"),
            models: dir.join("models"),
        }
    }

    fn dummy_release(version: &str) -> Release {
        Release {
            manifest: Manifest {
                schema: 1,
                version: version.into(),
                tag: format!("v{version}"),
                commit: "a".repeat(40),
                min_driver: 580,
                assets: vec![],
                notes: None,
            },
            urls: Default::default(),
        }
    }

    fn report(ok: bool) -> DoctorReport {
        crate::doctor::parse_doctor_json(&format!(
            r#"{{"schema":1,"ok":{ok},"python":null,"driver":null,"gpus":[],"cuda":null,"ram":null,"disk":null,"checks":[]}}"#
        ))
        .unwrap()
    }

    /// A pretend app: records what happened, and can be told to fail or to be busy.
    struct FakeHost {
        root: PathBuf,
        events: Mutex<Vec<String>>,
        /// Number of times `reply_in_progress` still answers yes.
        busy_polls: AtomicUsize,
        running: bool,
        model: bool,
        blocks: Arc<AtomicUsize>,
        ready_ok: bool,
        doctor_ok: bool,
    }

    impl FakeHost {
        fn new(root: &Path) -> Self {
            FakeHost {
                root: root.to_path_buf(),
                events: Mutex::new(vec![]),
                busy_polls: AtomicUsize::new(0),
                running: true,
                model: true,
                blocks: Arc::new(AtomicUsize::new(0)),
                ready_ok: true,
                doctor_ok: true,
            }
        }
        fn log(&self, e: impl Into<String>) {
            self.events.lock().unwrap().push(e.into());
        }
        fn events(&self) -> Vec<String> {
            self.events.lock().unwrap().clone()
        }
    }

    #[async_trait::async_trait]
    impl UpdateHost for FakeHost {
        fn reply_in_progress(&self) -> bool {
            let left = self.busy_polls.load(AtomicOrdering::SeqCst);
            if left > 0 {
                self.busy_polls.store(left - 1, AtomicOrdering::SeqCst);
                self.log("busy");
                true
            } else {
                false
            }
        }
        fn server_running(&self) -> bool {
            self.running
        }
        async fn has_model(&self) -> bool {
            self.model
        }
        fn block_new_replies(&self) -> Box<dyn std::any::Any + Send> {
            struct Block(Arc<AtomicUsize>);
            impl Drop for Block {
                fn drop(&mut self) {
                    self.0.fetch_sub(1, AtomicOrdering::SeqCst);
                }
            }
            self.blocks.fetch_add(1, AtomicOrdering::SeqCst);
            Box::new(Block(self.blocks.clone()))
        }
        async fn stop_server(&self) -> Result<()> {
            self.log("stop");
            Ok(())
        }
        async fn start_server(&self) -> Result<()> {
            let v = read_current(&self.root).unwrap().version;
            self.log(format!(
                "start {v} blocked={}",
                self.blocks.load(AtomicOrdering::SeqCst)
            ));
            Ok(())
        }
        async fn wait_ready(&self, _: Duration) -> Result<()> {
            if self.ready_ok {
                Ok(())
            } else {
                Err(OnyxError::Server("never became ready".into()))
            }
        }
        async fn run_doctor(&self, _: &Path) -> Result<DoctorReport> {
            Ok(report(self.doctor_ok))
        }
        async fn prepare_runtime(&self, _: &Path, _: ProgressFn<'_>) -> Result<()> {
            self.log("prepare");
            Ok(())
        }
        fn log_tail(&self) -> Vec<String> {
            vec!["log line".into()]
        }
    }

    fn fast_opts() -> ApplyOptions {
        ApplyOptions {
            platform: PLATFORM.into(),
            allow_untested: false,
            health_timeout: Duration::from_secs(5),
            idle_poll: Duration::from_millis(5),
            idle_max: Duration::from_secs(5),
        }
    }

    // ----- offered or not -----

    #[test]
    fn classify_follows_the_tested_range() {
        assert_eq!(
            classify("0.8.0", "0.8.1", &TESTED_BASALT),
            UpdateStatus::Ready
        );
        assert_eq!(
            classify("0.8.0", "0.8.1", &TESTED_BASALT),
            UpdateStatus::Ready
        );
        assert_eq!(
            classify("0.8.0", "0.8.0", &TESTED_BASALT),
            UpdateStatus::UpToDate
        );
        assert_eq!(
            classify("0.8.1", "0.8.0", &TESTED_BASALT),
            UpdateStatus::UpToDate
        );
        assert_eq!(
            classify("0.8.0", "0.10.0", &TESTED_BASALT),
            UpdateStatus::NotTested
        );
        assert_eq!(
            classify("0.8.0", "1.0.0", &TESTED_BASALT),
            UpdateStatus::NotTested
        );
        assert_eq!(
            classify("0.8.0", "0.9.1-rc1", &TESTED_BASALT),
            UpdateStatus::UpToDate
        );
        assert_eq!(
            classify("0.8.0", "weird", &TESTED_BASALT),
            UpdateStatus::UpToDate
        );
    }

    #[tokio::test]
    async fn newer_in_range_release_is_offered() {
        let dir = tempfile::tempdir().unwrap();
        let loc = locations(dir.path());
        install_fake(&loc.basalt, "0.8.0", true);
        let fx = serve("0.8.1", false, false).await;
        let rel = fetch(&fx).await.unwrap();
        let state = record_check(&loc, &rel, 1000).unwrap();
        assert!(state.applicable);
        assert_eq!(state.status, UpdateStatus::Ready);
        assert_eq!(state.latest.as_deref(), Some("0.8.1"));
        assert_eq!(state.notes.as_deref(), Some("Faster and fixed."));
        assert_eq!(state.last_checked, Some(1000));
        assert!(state.notes_url.unwrap().ends_with("/v0.8.1"));
        // and the plan is allowed without any override
        assert!(plan_update("0.8.0", &rel, PLATFORM, false).is_ok());
    }

    #[tokio::test]
    async fn newer_out_of_range_release_is_not_offered_by_default() {
        let dir = tempfile::tempdir().unwrap();
        let loc = locations(dir.path());
        install_fake(&loc.basalt, "0.8.0", true);
        let fx = serve("0.9.0", false, false).await;
        let rel = fetch(&fx).await.unwrap();
        let state = record_check(&loc, &rel, 1000).unwrap();
        assert_eq!(state.status, UpdateStatus::NotTested);
        let err = plan_update("0.8.0", &rel, PLATFORM, false).unwrap_err();
        assert!(err.message().contains("hasn't been tested"));
        // "Install anyway" in Advanced
        assert!(plan_update("0.8.0", &rel, PLATFORM, true).is_ok());
    }

    #[test]
    fn up_to_date_and_client_states() {
        let dir = tempfile::tempdir().unwrap();
        let loc = locations(dir.path());
        // client: no local Basalt
        let s = get_update_state(&loc);
        assert!(!s.applicable);
        install_fake(&loc.basalt, "0.8.0", true);
        let s = get_update_state(&loc);
        assert!(s.applicable && s.status == UpdateStatus::UpToDate);
        assert!(s.auto_check, "on by default");
        set_auto_check(&loc.app, false).unwrap();
        assert!(!get_update_state(&loc).auto_check);
        assert!(plan_update("0.8.0", &dummy_release("0.8.0"), PLATFORM, true).is_err());
    }

    #[test]
    fn daily_check_is_due_once_a_day() {
        assert!(check_due(None, 5));
        assert!(!check_due(Some(1000), 1000 + CHECK_EVERY_SECS - 1));
        assert!(check_due(Some(1000), 1000 + CHECK_EVERY_SECS));
    }

    // ----- tampered releases -----

    #[tokio::test]
    async fn tampered_release_list_is_refused() {
        let fx = serve("0.8.1", false, true).await;
        assert!(matches!(fetch(&fx).await, Err(OnyxError::BadRelease(_))));
    }

    #[tokio::test]
    async fn tampered_archive_is_refused_and_nothing_changes() {
        let dir = tempfile::tempdir().unwrap();
        let loc = locations(dir.path());
        install_fake(&loc.basalt, "0.8.0", true);
        let fx = serve("0.8.1", true, false).await;
        let rel = fetch(&fx).await.unwrap();
        let host = FakeHost::new(&loc.basalt);
        let r = apply_update(&host, &loc, &rel, &fast_opts(), &noop).await;
        assert!(!r.ok);
        assert_eq!(r.version, "0.8.0");
        assert!(r.message.contains("kept v0.8.0"));
        assert_eq!(read_current(&loc.basalt).unwrap().version, "0.8.0");
        assert!(!loc.basalt.join("0.8.1").exists());
        assert!(host.events().is_empty(), "the running AI was never touched");
    }

    // ----- applying -----

    #[tokio::test]
    async fn success_switches_and_prunes_to_one_previous_version() {
        let dir = tempfile::tempdir().unwrap();
        let loc = locations(dir.path());
        install_fake(&loc.basalt, "0.7.0", false);
        install_fake(&loc.basalt, "0.8.0", true);
        let fx = serve("0.8.1", false, false).await;
        let rel = fetch(&fx).await.unwrap();
        let host = FakeHost::new(&loc.basalt);
        let r = apply_update(&host, &loc, &rel, &fast_opts(), &noop).await;
        assert!(r.ok, "{r:?}");
        assert_eq!(r.message, "Updated to v0.8.1.");
        assert_eq!(read_current(&loc.basalt).unwrap().version, "0.8.1");
        assert_eq!(list_installed_versions(&loc.basalt), vec!["0.8.0", "0.8.1"]);
        assert_eq!(
            host.events(),
            vec!["prepare", "stop", "start 0.8.1 blocked=1"]
        );
        let s = get_update_state(&loc);
        assert_eq!(s.previous.as_deref(), Some("0.8.0"));
        assert_eq!(s.status, UpdateStatus::UpToDate);
    }

    #[tokio::test]
    async fn failed_health_check_rolls_back_to_the_old_version() {
        for (ready_ok, doctor_ok) in [(false, true), (true, false)] {
            let dir = tempfile::tempdir().unwrap();
            let loc = locations(dir.path());
            install_fake(&loc.basalt, "0.8.0", true);
            let fx = serve("0.8.1", false, false).await;
            let rel = fetch(&fx).await.unwrap();
            let mut host = FakeHost::new(&loc.basalt);
            host.ready_ok = ready_ok;
            host.doctor_ok = doctor_ok;
            let r = apply_update(&host, &loc, &rel, &fast_opts(), &noop).await;
            assert!(!r.ok);
            assert_eq!(
                r.message,
                "The update didn't work, so Onyx Studio kept v0.8.0. Your AI is running as before."
            );
            assert!(r.details.contains(&"log line".to_string()));
            let cur = read_current(&loc.basalt).unwrap();
            assert_eq!(cur.version, "0.8.0");
            assert_eq!(cur.path, loc.basalt.join("0.8.0"));
            assert!(
                !loc.basalt.join("0.8.1").exists(),
                "the failed version is removed"
            );
            // the old version was started again at the end
            let ev = host.events();
            assert_eq!(ev.last().unwrap(), "start 0.8.0 blocked=1", "{ev:?}");
            assert!(ev.contains(&"start 0.8.1 blocked=1".to_string()));
            assert_eq!(
                host.blocks.load(AtomicOrdering::SeqCst),
                0,
                "replies unblocked"
            );
        }
    }

    #[tokio::test]
    async fn update_waits_while_a_reply_is_streaming() {
        let dir = tempfile::tempdir().unwrap();
        let loc = locations(dir.path());
        install_fake(&loc.basalt, "0.8.0", true);
        let fx = serve("0.8.1", false, false).await;
        let rel = fetch(&fx).await.unwrap();
        let host = FakeHost::new(&loc.basalt);
        host.busy_polls.store(3, AtomicOrdering::SeqCst);
        let r = apply_update(&host, &loc, &rel, &fast_opts(), &noop).await;
        assert!(r.ok);
        let ev = host.events();
        let last_busy = ev.iter().rposition(|e| e == "busy").unwrap();
        let first_stop = ev.iter().position(|e| e == "stop").unwrap();
        assert_eq!(ev.iter().filter(|e| *e == "busy").count(), 3);
        assert!(
            last_busy < first_stop,
            "the switch waited for the reply: {ev:?}"
        );
    }

    #[tokio::test]
    async fn update_gives_up_if_replies_never_finish() {
        let dir = tempfile::tempdir().unwrap();
        let loc = locations(dir.path());
        install_fake(&loc.basalt, "0.8.0", true);
        let fx = serve("0.8.1", false, false).await;
        let rel = fetch(&fx).await.unwrap();
        let host = FakeHost::new(&loc.basalt);
        host.busy_polls.store(usize::MAX, AtomicOrdering::SeqCst);
        let mut opts = fast_opts();
        opts.idle_max = Duration::from_millis(30);
        let r = apply_update(&host, &loc, &rel, &opts, &noop).await;
        assert!(!r.ok);
        assert_eq!(read_current(&loc.basalt).unwrap().version, "0.8.0");
        assert!(!host.events().contains(&"stop".to_string()));
    }

    #[tokio::test]
    async fn stopped_ai_with_a_model_is_checked_by_doctor_only() {
        let dir = tempfile::tempdir().unwrap();
        let loc = locations(dir.path());
        install_fake(&loc.basalt, "0.8.0", true);
        let fx = serve("0.8.1", false, false).await;
        let rel = fetch(&fx).await.unwrap();
        let mut host = FakeHost::new(&loc.basalt);
        host.running = false;
        // a failing start or readiness would sink the update if they were used
        host.ready_ok = false;
        let r = apply_update(&host, &loc, &rel, &fast_opts(), &noop).await;
        assert!(r.ok, "{r:?}");
        assert_eq!(host.events(), vec!["prepare"], "no model was started");
        assert_eq!(read_current(&loc.basalt).unwrap().version, "0.8.1");
        let s = get_update_state(&loc);
        assert!(s.unverified && !s.start_failed);
    }

    #[tokio::test]
    async fn no_model_downloaded_still_updates_with_doctor_only() {
        let dir = tempfile::tempdir().unwrap();
        let loc = locations(dir.path());
        install_fake(&loc.basalt, "0.8.0", true);
        let fx = serve("0.8.1", false, false).await;
        let rel = fetch(&fx).await.unwrap();
        let mut host = FakeHost::new(&loc.basalt);
        host.running = false;
        host.model = false;
        let r = apply_update(&host, &loc, &rel, &fast_opts(), &noop).await;
        assert!(r.ok, "{r:?}");
        assert_eq!(host.events(), vec!["prepare"]);
        assert_eq!(read_current(&loc.basalt).unwrap().version, "0.8.1");
    }

    #[tokio::test]
    async fn no_model_and_failing_doctor_rolls_back() {
        let dir = tempfile::tempdir().unwrap();
        let loc = locations(dir.path());
        install_fake(&loc.basalt, "0.8.0", true);
        let fx = serve("0.8.1", false, false).await;
        let rel = fetch(&fx).await.unwrap();
        let mut host = FakeHost::new(&loc.basalt);
        host.running = false;
        host.model = false;
        host.doctor_ok = false;
        let r = apply_update(&host, &loc, &rel, &fast_opts(), &noop).await;
        assert!(!r.ok);
        assert!(r.message.contains("kept v0.8.0"));
        assert_eq!(read_current(&loc.basalt).unwrap().version, "0.8.0");
        assert!(!loc.basalt.join("0.8.1").exists());
        assert_eq!(host.events(), vec!["prepare"]);
        assert_eq!(host.blocks.load(AtomicOrdering::SeqCst), 0);
    }

    #[tokio::test]
    async fn replies_are_blocked_during_the_switch_and_released_after() {
        let dir = tempfile::tempdir().unwrap();
        let loc = locations(dir.path());
        install_fake(&loc.basalt, "0.8.0", true);
        let fx = serve("0.8.1", false, false).await;
        let rel = fetch(&fx).await.unwrap();
        let host = FakeHost::new(&loc.basalt);
        assert!(
            apply_update(&host, &loc, &rel, &fast_opts(), &noop)
                .await
                .ok
        );
        assert!(host.events().contains(&"start 0.8.1 blocked=1".to_string()));
        assert_eq!(host.blocks.load(AtomicOrdering::SeqCst), 0);
        // and released after a failure too (see the rollback test above)
    }

    #[test]
    fn new_replies_are_refused_while_updating() {
        // other tests may hold the block too, so only the "refused while held" direction is exact
        let g = UpdatingGuard::begin();
        let err = check_not_updating().unwrap_err();
        assert_eq!(err.message(), "The AI is updating, back in a moment.");
        drop(g);
    }

    #[tokio::test]
    async fn a_failed_first_start_is_remembered_until_a_start_works() {
        let dir = tempfile::tempdir().unwrap();
        let loc = locations(dir.path());
        install_fake(&loc.basalt, "0.8.0", true);
        install_fake(&loc.basalt, "0.8.1", false);
        set_flags(&loc.app, true, false).unwrap();
        note_start_result(&loc.app, false).unwrap();
        let s = get_update_state(&loc);
        assert!(s.unverified && s.start_failed);
        assert_eq!(s.current.as_deref(), Some("0.8.0"));
        // one click back (here from 0.8.1)
        write_current(&loc.basalt, "0.8.1", &loc.basalt.join("0.8.1")).unwrap();
        let host = FakeHost::new(&loc.basalt);
        let r = rollback_update(&host, &loc, &fast_opts(), &noop).await;
        assert!(r.ok, "{r:?}");
        let s = get_update_state(&loc);
        assert!(!s.unverified && !s.start_failed);
        // a good start clears the watch
        set_flags(&loc.app, true, false).unwrap();
        note_start_result(&loc.app, true).unwrap();
        assert!(!is_unverified(&loc.app));
    }

    // ----- going back -----

    #[tokio::test]
    async fn go_back_returns_to_the_previous_version_and_keeps_both() {
        let dir = tempfile::tempdir().unwrap();
        let loc = locations(dir.path());
        install_fake(&loc.basalt, "0.8.0", false);
        install_fake(&loc.basalt, "0.8.1", true);
        let host = FakeHost::new(&loc.basalt);
        let r = rollback_update(&host, &loc, &fast_opts(), &noop).await;
        assert!(r.ok, "{r:?}");
        assert_eq!(r.version, "0.8.0");
        assert_eq!(read_current(&loc.basalt).unwrap().version, "0.8.0");
        assert_eq!(list_installed_versions(&loc.basalt), vec!["0.8.0", "0.8.1"]);
        assert!(get_update_state(&loc).previous.is_none());
    }

    #[tokio::test]
    async fn go_back_that_fails_restores_the_newer_version() {
        let dir = tempfile::tempdir().unwrap();
        let loc = locations(dir.path());
        install_fake(&loc.basalt, "0.8.0", false);
        install_fake(&loc.basalt, "0.8.1", true);
        let mut host = FakeHost::new(&loc.basalt);
        host.doctor_ok = false;
        let r = rollback_update(&host, &loc, &fast_opts(), &noop).await;
        assert!(!r.ok);
        assert_eq!(read_current(&loc.basalt).unwrap().version, "0.8.1");
        assert!(
            loc.basalt.join("0.8.0").exists(),
            "the older folder is not deleted"
        );
    }

    #[tokio::test]
    async fn go_back_without_an_older_version_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let loc = locations(dir.path());
        install_fake(&loc.basalt, "0.8.0", true);
        let host = FakeHost::new(&loc.basalt);
        let r = rollback_update(&host, &loc, &fast_opts(), &noop).await;
        assert!(!r.ok);
        assert!(r.details[0].contains("no earlier version"));
    }

    // ----- the real health probe -----

    #[tokio::test]
    async fn one_token_probe_accepts_an_answer_and_refuses_an_error() {
        let ok = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"choices": [{"message": {"content": "H"}}]})),
            )
            .mount(&ok)
            .await;
        one_token_completion(&ok.uri(), Some("qwen4"), Some("k"), Duration::from_secs(5))
            .await
            .unwrap();
        let bad = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&bad)
            .await;
        assert!(
            one_token_completion(&bad.uri(), None, None, Duration::from_secs(5))
                .await
                .is_err()
        );
    }

    #[test]
    fn reply_guard_counts_replies() {
        assert!(!reply_in_progress());
        let g = ReplyGuard::begin();
        assert!(reply_in_progress());
        drop(g);
        assert!(!reply_in_progress());
    }

    // ----- P29: an adopted (the user's own) Basalt is never changed -----

    /// Every file under `dir` with its bytes, to prove nothing changed.
    fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut out = Vec::new();
        fn walk(d: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
            let mut es: Vec<_> = std::fs::read_dir(d).unwrap().flatten().collect();
            es.sort_by_key(|e| e.path());
            for e in es {
                if e.path().is_dir() {
                    walk(&e.path(), out);
                } else {
                    out.push((e.path(), std::fs::read(e.path()).unwrap()));
                }
            }
        }
        walk(dir, &mut out);
        out
    }

    /// The user's own Basalt `0.8.0`, outside Onyx's engine folder, adopted.
    fn adopt_fake(loc: &Locations, base: &Path) -> PathBuf {
        let theirs = base.join("shy-basalt");
        std::fs::create_dir_all(theirs.join("bin")).unwrap();
        std::fs::write(
            theirs.join("bin").join(release::basalt_exe()),
            b"their basalt",
        )
        .unwrap();
        std::fs::write(theirs.join("my-config.json"), b"{}").unwrap();
        release::write_current_adopted(&loc.basalt, "0.8.0", &theirs, None).unwrap();
        crate::store::save_json(
            &crate::discover::record_file(&loc.app),
            &crate::discover::AdoptedRecord {
                basalt: Some(crate::discover::AdoptedBasalt {
                    path: theirs.clone(),
                    version: "0.8.0".into(),
                    exe_sha256: None,
                    adopted_at: "now".into(),
                }),
                models: vec![],
            },
        )
        .unwrap();
        theirs
    }

    #[tokio::test]
    async fn p29_update_installs_beside_an_adopted_basalt_and_leaves_it_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let loc = locations(dir.path());
        let theirs = adopt_fake(&loc, dir.path());
        let before = snapshot(&theirs);
        let fx = serve("0.8.1", false, false).await;
        let rel = fetch(&fx).await.unwrap();
        let host = FakeHost::new(&loc.basalt);
        let r = apply_update(&host, &loc, &rel, &fast_opts(), &noop).await;
        assert!(r.ok, "{r:?}");
        let cur = read_current(&loc.basalt).unwrap();
        assert_eq!((cur.version.as_str(), cur.adopted), ("0.8.1", false));
        assert_eq!(
            cur.path,
            loc.basalt.join("0.8.1"),
            "installed in Onyx's own folder"
        );
        assert_eq!(
            snapshot(&theirs),
            before,
            "their folder is byte-for-byte the same"
        );
        assert!(!theirs.join("current.json").exists());
        // "Go back" returns to theirs, and that is still theirs afterwards
        assert_eq!(get_update_state(&loc).previous.as_deref(), Some("0.8.0"));
        let r = rollback_update(&host, &loc, &fast_opts(), &noop).await;
        assert!(r.ok, "{r:?}");
        let cur = read_current(&loc.basalt).unwrap();
        assert!(cur.adopted && cur.path == theirs, "{cur:?}");
        assert_eq!(snapshot(&theirs), before);
        assert!(loc.basalt.join("0.8.1").exists(), "Onyx's new copy is kept");
    }

    #[tokio::test]
    async fn p29_a_failed_update_keeps_the_adopted_basalt_as_theirs() {
        let dir = tempfile::tempdir().unwrap();
        let loc = locations(dir.path());
        let theirs = adopt_fake(&loc, dir.path());
        let before = snapshot(&theirs);
        let fx = serve("0.8.1", false, false).await;
        let rel = fetch(&fx).await.unwrap();
        let mut host = FakeHost::new(&loc.basalt);
        host.doctor_ok = false;
        let r = apply_update(&host, &loc, &rel, &fast_opts(), &noop).await;
        assert!(!r.ok);
        let cur = read_current(&loc.basalt).unwrap();
        assert!(cur.adopted && cur.path == theirs, "still theirs: {cur:?}");
        assert_eq!(snapshot(&theirs), before);
        assert!(!loc.basalt.join("0.8.1").exists());
        // a failed "Go back" never deletes it either
        let mut host = FakeHost::new(&loc.basalt);
        host.doctor_ok = false;
        let _ = rollback_update(&host, &loc, &fast_opts(), &noop).await;
        assert_eq!(snapshot(&theirs), before);
    }

    // ----- P29: adopting a Basalt while the AI is running -----

    struct AdoptProbe;
    #[async_trait::async_trait]
    impl crate::discover::BasaltProbe for AdoptProbe {
        async fn version(&self, _: &Path) -> Result<String> {
            Ok("basalt 0.8.0".into())
        }
        async fn doctor(&self, _: &Path, _: &Path) -> Result<DoctorReport> {
            Ok(report(true))
        }
    }

    fn their_folder(base: &Path) -> PathBuf {
        let theirs = base.join("shy-basalt");
        std::fs::create_dir_all(theirs.join("bin")).unwrap();
        std::fs::write(theirs.join("bin").join(release::basalt_exe()), b"theirs").unwrap();
        theirs
    }

    #[tokio::test]
    async fn p29_adopting_while_running_waits_for_replies_stops_switches_and_restarts() {
        let dir = tempfile::tempdir().unwrap();
        let loc = locations(dir.path());
        install_fake(&loc.basalt, "0.7.0", true);
        let theirs = their_folder(dir.path());
        let host = FakeHost::new(&loc.basalt);
        host.busy_polls.store(2, AtomicOrdering::SeqCst);
        let opts = fast_opts();
        let sw = crate::discover::Switcher {
            host: &host,
            opts: &opts,
            progress: &noop,
        };
        let out = crate::discover::adopt_basalt_with(&loc, &theirs, &AdoptProbe, Some(&sw))
            .await
            .unwrap();
        assert!(
            matches!(out, crate::discover::AdoptOutcome::Adopted { .. }),
            "{out:?}"
        );
        assert_eq!(
            host.events(),
            vec!["busy", "busy", "stop", "start 0.8.0 blocked=1"]
        );
        let cur = read_current(&loc.basalt).unwrap();
        assert!(cur.adopted && cur.path == theirs);
        assert!(crate::discover::is_adopted_basalt(&loc.app, &theirs));
        assert!(!theirs.join("current.json").exists());
    }

    #[tokio::test]
    async fn p29_a_failed_start_on_the_adopted_engine_puts_the_old_one_back() {
        let dir = tempfile::tempdir().unwrap();
        let loc = locations(dir.path());
        let old = install_fake(&loc.basalt, "0.7.0", true);
        let theirs = their_folder(dir.path());
        let mut host = FakeHost::new(&loc.basalt);
        host.ready_ok = false;
        let opts = fast_opts();
        let sw = crate::discover::Switcher {
            host: &host,
            opts: &opts,
            progress: &noop,
        };
        let out = crate::discover::adopt_basalt_with(&loc, &theirs, &AdoptProbe, Some(&sw))
            .await
            .unwrap();
        assert!(
            matches!(out, crate::discover::AdoptOutcome::NotReady { .. }),
            "{out:?}"
        );
        let cur = read_current(&loc.basalt).unwrap();
        assert!(!cur.adopted && cur.path == old, "{cur:?}");
        assert!(
            !crate::discover::record_file(&loc.app).exists(),
            "nothing recorded as adopted"
        );
        let ev = host.events();
        assert_eq!(ev.last().unwrap(), "start 0.7.0 blocked=1", "{ev:?}");
        assert!(old.exists() && theirs.join("bin").exists());
    }

    #[tokio::test]
    async fn p29_adopting_while_stopped_does_not_start_anything() {
        let dir = tempfile::tempdir().unwrap();
        let loc = locations(dir.path());
        install_fake(&loc.basalt, "0.7.0", true);
        let theirs = their_folder(dir.path());
        let mut host = FakeHost::new(&loc.basalt);
        host.running = false;
        let opts = fast_opts();
        let sw = crate::discover::Switcher {
            host: &host,
            opts: &opts,
            progress: &noop,
        };
        crate::discover::adopt_basalt_with(&loc, &theirs, &AdoptProbe, Some(&sw))
            .await
            .unwrap();
        assert!(host.events().is_empty());
        assert!(read_current(&loc.basalt).unwrap().adopted);
    }
}
