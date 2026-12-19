//! P29: use the Basalt and the models that are already on this PC.
//!
//! Three parts:
//!
//! 1. **Finding** ([`scan_existing`]): looks (never runs anything) for a `basalt` program on PATH and under the
//!    home folder, and for `*.basalt` model packs in the usual places. The scan is bounded (one level deep,
//!    system folders skipped, a time budget, cancellable).
//! 2. **Adopting Basalt** ([`adopt_basalt`]): only after the person clicks "Use it". Runs `--version` and
//!    `doctor --json`, then records the folder as *theirs* in Onyx's own engine folder (`current.json`) and
//!    in `config/adopted.json`. Nothing is written inside their folder.
//! 3. **Adopting models** ([`adopt_models_in`]): the packs stay where they are; their paths are recorded.
//!
//! Adopted things are never updated, repaired (without consent), moved or deleted by Onyx Studio itself:
//! updates install beside them, the uninstaller skips them and deleting a model needs an explicit confirm.

use crate::catalog::{split_part_name, CatalogModel};
use crate::doctor::{run_doctor_readonly, DoctorReport};
use crate::error::{OnyxError, Result};
use crate::hardware::CheckStatus;
use crate::paths::Locations;
use crate::release::{basalt_exe, compare_versions, sha256_file, Version, CURRENT_FILE};
use crate::update::TESTED_BASALT;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

// ---------- what Onyx remembers about things that are the user's ----------

/// `<app>/config/adopted.json`.
pub fn record_file(app: &Path) -> PathBuf {
    app.join("config").join("adopted.json")
}

/// The Basalt the user already had.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdoptedBasalt {
    /// The folder that holds `bin/basalt` (theirs; Onyx never writes in it).
    pub path: PathBuf,
    pub version: String,
    /// SHA-256 of the program when it was adopted.
    pub exe_sha256: Option<String>,
    pub adopted_at: String,
}

/// A model (one file, or numbered parts) that stays where the user keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdoptedModel {
    /// The full path of the first part (this is the model's id in the Models screen).
    pub id: String,
    pub files: Vec<PathBuf>,
    pub size: u64,
    pub catalog_id: Option<String>,
    /// Shown for a model that is not in the catalog ("Added by me").
    pub name: Option<String>,
    /// `Some(true)` once every part matched the catalog's SHA-256.
    pub official: Option<bool>,
}

/// Everything adopted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdoptedRecord {
    #[serde(default)]
    pub basalt: Option<AdoptedBasalt>,
    #[serde(default)]
    pub models: Vec<AdoptedModel>,
}

/// Reads the record (empty when there is none or it is unreadable).
pub fn load_record(app: &Path) -> AdoptedRecord {
    crate::store::load_json(&record_file(app)).unwrap_or_default()
}

fn save_record(app: &Path, rec: &AdoptedRecord) -> Result<()> {
    crate::store::save_json(&record_file(app), rec)
}

fn canon(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

/// Whether `dir` is the adopted Basalt folder.
pub fn is_adopted_basalt(app: &Path, dir: &Path) -> bool {
    load_record(app)
        .basalt
        .is_some_and(|b| canon(&b.path) == canon(dir))
}

/// Every adopted model file (canonical paths).
pub fn adopted_model_files(app: &Path) -> HashSet<PathBuf> {
    load_record(app)
        .models
        .iter()
        .flat_map(|m| m.files.iter().map(|f| canon(f)))
        .collect()
}

// ---------- finding ----------

/// Where a Basalt was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FoundVia {
    Path,
    Home,
    Chosen,
}

/// A Basalt that could be used. It has **not** been run: its version is not known yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BasaltCandidate {
    /// The folder that holds `bin/basalt`.
    pub dir: PathBuf,
    pub exe: PathBuf,
    pub via: FoundVia,
}

/// A model found in a folder that is not Onyx's models folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundModel {
    /// Full path of the first part.
    pub id: String,
    /// What to call it: the catalog name for an exact match, else the file name.
    pub name: String,
    pub files: Vec<PathBuf>,
    pub size: u64,
    /// Set only for an exact catalog match (same file names and total size).
    pub catalog_id: Option<String>,
}

/// Models found in one folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelFolderFound {
    pub folder: PathBuf,
    pub models: Vec<FoundModel>,
}

/// What a scan found.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanResult {
    pub basalt: Vec<BasaltCandidate>,
    pub model_folders: Vec<ModelFolderFound>,
    /// The time budget ran out or the scan was cancelled; what is listed is what was seen so far.
    pub incomplete: bool,
}

/// Where to look. Built from the real system by [`ScanEnv::from_system`]; tests build their own.
#[derive(Debug, Clone, Default)]
pub struct ScanEnv {
    /// Folders on PATH.
    pub path_dirs: Vec<PathBuf>,
    pub home: Option<PathBuf>,
    /// Drive mount points (for `Models` and `AI Models` at the top of each drive).
    pub drives: Vec<PathBuf>,
    /// Folders the user pointed to.
    pub extra: Vec<PathBuf>,
    /// Folders that are Onyx Studio's own (its engine folder, models folder, data folder): never offered.
    pub exclude: Vec<PathBuf>,
}

impl ScanEnv {
    /// The real PATH and home folder, the given drives and Onyx's own folders.
    pub fn from_system(drives: Vec<PathBuf>, loc: &Locations, extra: Vec<PathBuf>) -> ScanEnv {
        ScanEnv {
            path_dirs: std::env::var_os("PATH")
                .map(|p| std::env::split_paths(&p).collect())
                .unwrap_or_default(),
            home: directories::BaseDirs::new().map(|b| b.home_dir().to_path_buf()),
            drives,
            extra,
            exclude: vec![loc.basalt.clone(), loc.models.clone(), loc.app.clone()],
        }
    }
}

/// How long a scan may take and how to stop it.
pub struct ScanLimits<'a> {
    pub budget: Duration,
    pub cancel: &'a AtomicBool,
}

/// The default budget.
pub const SCAN_BUDGET: Duration = Duration::from_secs(2);

struct Clock<'a> {
    end: Instant,
    cancel: &'a AtomicBool,
    hit: bool,
}

impl Clock<'_> {
    /// True when the scan must stop now.
    fn over(&mut self) -> bool {
        if self.hit || self.cancel.load(Ordering::Relaxed) || Instant::now() >= self.end {
            self.hit = true;
        }
        self.hit
    }
}

/// Folder names that are never searched (system, caches, tool folders).
fn skipped_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.starts_with('.')
        || n.starts_with('$')
        || matches!(
            n.as_str(),
            "windows"
                | "program files"
                | "program files (x86)"
                | "programdata"
                | "appdata"
                | "system volume information"
                | "node_modules"
                | "library"
                | "applications"
                | "proc"
                | "sys"
                | "dev"
                | "snap"
                | "onedrive"
        )
}

/// Folders where a lone `bin/basalt` must never be taken as "a Basalt install" (the folder would be the system's).
fn system_folder(dir: &Path) -> bool {
    let depth = dir
        .components()
        .filter(|c| matches!(c, std::path::Component::Normal(_)))
        .count();
    if depth < 1 {
        return true;
    }
    let s = dir
        .to_string_lossy()
        .replace('\\', "/")
        .to_ascii_lowercase();
    matches!(
        s.trim_end_matches('/'),
        "/usr" | "/usr/local" | "/opt" | "/bin" | "/sbin" | "/snap"
    ) || s.contains("/windows/")
        || s.ends_with("/windows")
}

fn excluded(p: &Path, exclude: &[PathBuf]) -> bool {
    let c = canon(p);
    exclude.iter().any(|e| {
        c.starts_with(canon(e))
            || canon(e).starts_with(&c) && !c.as_os_str().is_empty() && canon(e) == c
    })
}

fn basalt_in(dir: &Path) -> Option<BasaltCandidate> {
    let exe = dir.join("bin").join(basalt_exe());
    (exe.is_file() && !dir.join(CURRENT_FILE).exists() && !system_folder(dir)).then(|| {
        BasaltCandidate {
            dir: dir.to_path_buf(),
            exe,
            via: FoundVia::Home,
        }
    })
}

fn push_candidate(
    out: &mut Vec<BasaltCandidate>,
    mut c: BasaltCandidate,
    via: FoundVia,
    env: &ScanEnv,
) {
    c.via = via;
    if excluded(&c.dir, &env.exclude) {
        return;
    }
    let key = canon(&c.dir);
    if out.iter().all(|o| canon(&o.dir) != key) {
        out.push(c);
    }
}

fn sub_dirs(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter(|e| !skipped_name(&e.file_name().to_string_lossy()))
        .map(|e| e.path())
        .collect();
    v.sort();
    v
}

/// Looks for an existing Basalt and for existing models. **Nothing is executed.**
pub fn scan_existing(
    env: &ScanEnv,
    catalog: &[CatalogModel],
    limits: &ScanLimits<'_>,
) -> ScanResult {
    let mut clock = Clock {
        end: Instant::now() + limits.budget,
        cancel: limits.cancel,
        hit: false,
    };
    let mut basalt: Vec<BasaltCandidate> = Vec::new();

    // 1. a `basalt` program on PATH (its folder must be `<install>/bin`)
    for d in &env.path_dirs {
        if clock.over() {
            break;
        }
        if d.file_name().is_some_and(|n| n.eq_ignore_ascii_case("bin"))
            && d.join(basalt_exe()).is_file()
        {
            if let Some(c) = d.parent().and_then(basalt_in) {
                push_candidate(&mut basalt, c, FoundVia::Path, env);
            }
        }
    }
    // 2. `<home>/<folder>/bin/basalt`, one level deep
    let mut model_dirs: Vec<PathBuf> = Vec::new();
    if let Some(home) = &env.home {
        for d in sub_dirs(home) {
            if clock.over() {
                break;
            }
            if let Some(c) = basalt_in(&d) {
                push_candidate(&mut basalt, c, FoundVia::Home, env);
            }
        }
        for n in ["models", "Models"] {
            model_dirs.push(home.join(n));
        }
    }
    // 3. `<drive>/<folder>/bin/basalt` and `<drive>/<folder>/<folder>/bin/basalt` (E:\LocalAI\basalt, say)
    // This pass gets at most half of what is left, so a slow or crowded drive never leaves no time for the models.
    let drives_end = Instant::now() + clock.end.saturating_duration_since(Instant::now()) / 2;
    let drives_over = |clock: &mut Clock<'_>| clock.over() || Instant::now() >= drives_end;
    'drives: for drive in &env.drives {
        for d in sub_dirs(drive) {
            if drives_over(&mut clock) {
                break 'drives;
            }
            if let Some(c) = basalt_in(&d) {
                push_candidate(&mut basalt, c, FoundVia::Home, env);
                continue;
            }
            for e in sub_dirs(&d) {
                if drives_over(&mut clock) {
                    break 'drives;
                }
                if let Some(c) = basalt_in(&e) {
                    push_candidate(&mut basalt, c, FoundVia::Home, env);
                }
            }
        }
    }
    // 4. folders the user pointed to
    for d in &env.extra {
        if let Some(c) = basalt_in(d) {
            push_candidate(&mut basalt, c, FoundVia::Chosen, env);
        }
        model_dirs.push(d.clone());
    }
    for d in &env.drives {
        for n in ["Models", "AI Models"] {
            model_dirs.push(d.join(n));
        }
    }
    for b in &basalt {
        model_dirs.push(b.dir.clone());
        model_dirs.push(b.dir.join("models"));
    }

    // models
    let adopted = adopted_in_env(env);
    let mut seen: Vec<PathBuf> = Vec::new();
    let mut files_seen: HashSet<PathBuf> = HashSet::new();
    let mut model_folders = Vec::new();
    for d in model_dirs {
        if clock.over() {
            break;
        }
        let key = canon(&d);
        if !d.is_dir() || seen.contains(&key) || excluded(&d, &env.exclude) {
            continue;
        }
        seen.push(key);
        let mut models = find_models_in(&d, catalog, &mut clock);
        // A Basalt folder and its `models` folder are both searched (one level deep): list each file once.
        models.retain(|m| {
            !m.files
                .iter()
                .any(|f| adopted.contains(&canon(f)) || files_seen.contains(&canon(f)))
        });
        files_seen.extend(models.iter().flat_map(|m| m.files.iter().map(|f| canon(f))));
        if !models.is_empty() {
            model_folders.push(ModelFolderFound { folder: d, models });
        }
    }
    ScanResult {
        basalt,
        model_folders,
        incomplete: clock.hit,
    }
}

/// Files already adopted, which the env's data folder (the last `exclude` entry that holds a record) knows.
fn adopted_in_env(env: &ScanEnv) -> HashSet<PathBuf> {
    env.exclude
        .iter()
        .flat_map(|e| adopted_model_files(e))
        .collect()
}

/// `*.basalt` packs directly in `dir` or in a folder one level below it, grouped into models.
fn find_models_in(dir: &Path, catalog: &[CatalogModel], clock: &mut Clock<'_>) -> Vec<FoundModel> {
    let mut files: Vec<PathBuf> = Vec::new();
    let mut folders = vec![dir.to_path_buf()];
    folders.extend(sub_dirs(dir));
    for f in folders {
        if clock.over() {
            break;
        }
        for e in std::fs::read_dir(&f).into_iter().flatten().flatten() {
            let p = e.path();
            let is_pack = p
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("basalt"))
                && e.file_type().is_ok_and(|t| t.is_file());
            if is_pack {
                files.push(p);
            }
        }
    }
    group_models(files, catalog)
}

/// Groups pack files (numbered parts belong together) and matches them to the catalog by file names and total size.
fn group_models(mut files: Vec<PathBuf>, catalog: &[CatalogModel]) -> Vec<FoundModel> {
    files.sort();
    let mut groups: BTreeMap<String, Vec<(u32, PathBuf)>> = BTreeMap::new();
    for f in files {
        let name = f
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let parent = f.parent().unwrap_or(Path::new("")).display().to_string();
        let (key, n) = match split_part_name(&name) {
            Some((stem, n)) => (format!("{parent}|{stem}"), n),
            None => (format!("{parent}|{name}"), 0),
        };
        groups.entry(key).or_default().push((n, f));
    }
    let mut out = Vec::new();
    for (_, mut parts) in groups {
        parts.sort();
        let files: Vec<PathBuf> = parts.into_iter().map(|(_, f)| f).collect();
        let size: u64 = files
            .iter()
            .map(|f| std::fs::metadata(f).map(|m| m.len()).unwrap_or(0))
            .sum();
        let matched = match_catalog_exact(&files, size, catalog);
        let first = files[0].clone();
        let name = matched.map(|m| m.name.clone()).unwrap_or_else(|| {
            let n = first
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            match split_part_name(&format!("{n}.basalt")) {
                Some((stem, _)) => stem,
                None => n,
            }
        });
        out.push(FoundModel {
            id: first.display().to_string(),
            name,
            size,
            catalog_id: matched.map(|m| m.id.clone()),
            files,
        });
    }
    out
}

/// A catalog model whose pack has exactly these file names and this total size.
fn match_catalog_exact<'a>(
    files: &[PathBuf],
    total: u64,
    catalog: &'a [CatalogModel],
) -> Option<&'a CatalogModel> {
    let mut names: Vec<String> = files
        .iter()
        .map(|f| {
            f.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string()
        })
        .collect();
    names.sort();
    catalog.iter().find(|m| {
        m.packs.iter().any(|p| {
            let mut want: Vec<String> = p
                .parts
                .iter()
                .map(|f| f.name.rsplit('/').next().unwrap_or("").to_string())
                .collect();
            want.sort();
            let want_total = if p.total_size > 0 {
                p.total_size
            } else {
                p.parts.iter().map(|f| f.size).sum()
            };
            want == names && want_total == total
        })
    })
}

/// Models in one folder the user just chose (same rules as the first-launch scan). Not cancellable but bounded.
pub fn scan_models_folder(folder: &Path, catalog: &[CatalogModel], app: &Path) -> Vec<FoundModel> {
    let cancel = AtomicBool::new(false);
    let mut clock = Clock {
        end: Instant::now() + SCAN_BUDGET,
        cancel: &cancel,
        hit: false,
    };
    let adopted = adopted_model_files(app);
    let mut v = find_models_in(folder, catalog, &mut clock);
    v.retain(|m| !m.files.iter().any(|f| adopted.contains(&canon(f))));
    v
}

// ---------- adopting a Basalt ----------

/// Runs the user's Basalt. Only ever called after "Use it".
#[async_trait::async_trait]
pub trait BasaltProbe: Send + Sync {
    /// `basalt --version`.
    async fn version(&self, exe: &Path) -> Result<String>;
    /// `basalt doctor --json` without writing anything into `dir`.
    async fn doctor(&self, dir: &Path, models: &Path) -> Result<DoctorReport>;
}

/// The real thing.
pub struct RealProbe;

#[async_trait::async_trait]
impl BasaltProbe for RealProbe {
    async fn version(&self, exe: &Path) -> Result<String> {
        let mut cmd = crate::proc::command(exe);
        cmd.arg("--version")
            .stdin(std::process::Stdio::null())
            .kill_on_drop(true);
        crate::plan::no_window(&mut cmd);
        let out = tokio::time::timeout(Duration::from_secs(20), crate::proc::output(&mut cmd))
            .await
            .map_err(|_| OnyxError::Tool("This Basalt didn't answer in time.".into()))?
            .map_err(|e| OnyxError::Tool(format!("This Basalt could not start ({e})")))?;
        let text = String::from_utf8_lossy(&out.stdout);
        Ok(text.trim().to_string())
    }
    async fn doctor(&self, dir: &Path, models: &Path) -> Result<DoctorReport> {
        run_doctor_readonly(dir, models, &[]).await
    }
}

/// Pulls `0.8.0` out of text such as `basalt 0.8.0 (commit abc)`.
pub fn parse_version_output(text: &str) -> Option<String> {
    text.split(|c: char| c.is_whitespace() || c == '(' || c == ')' || c == ',')
        .find_map(|w| {
            let w = w.trim_start_matches('v');
            (w.chars().next().is_some_and(|c| c.is_ascii_digit()) && Version::parse(w).is_some())
                .then(|| w.to_string())
        })
}

/// What happened when the person chose a folder or clicked "Use it".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum AdoptOutcome {
    /// In the tested range and healthy: it is now the engine.
    #[serde(rename_all = "camelCase")]
    Adopted { version: String, path: PathBuf },
    /// Older or newer than what Onyx Studio was tested with. Nothing was changed.
    #[serde(rename_all = "camelCase")]
    OutOfRange { version: String, older: bool },
    /// Python or cuBLAS is missing. Nothing was changed; ask before adding them (writes into that folder).
    #[serde(rename_all = "camelCase")]
    NeedsParts {
        version: String,
        missing: Vec<String>,
        path: PathBuf,
    },
    /// Basalt's own check found something Onyx can't add (driver, graphics card…).
    #[serde(rename_all = "camelCase")]
    NotReady { version: String, problem: String },
    /// Not something Onyx can use (no Basalt there, or it's Onyx's own folder).
    #[serde(rename_all = "camelCase")]
    NotUsable { message: String },
}

/// Looks at a folder the user chose: does it hold a Basalt Onyx could adopt? Runs nothing.
pub fn inspect_folder(dir: &Path, loc: &Locations) -> Option<BasaltCandidate> {
    if dir.join(CURRENT_FILE).exists() || canon(dir).starts_with(canon(&loc.basalt)) {
        return None;
    }
    basalt_in(dir).map(|mut c| {
        c.via = FoundVia::Chosen;
        c
    })
}

/// What a check of a folder found (nothing written yet).
struct Checked {
    version: String,
    exe: PathBuf,
}

/// Runs the checks for adopting `dir`. `Err(outcome)` says why not. Writes nothing.
async fn check_adoptable(
    loc: &Locations,
    dir: &Path,
    probe: &dyn BasaltProbe,
) -> Result<std::result::Result<Checked, AdoptOutcome>> {
    let exe = dir.join("bin").join(basalt_exe());
    let root = canon(&loc.basalt);
    let d = canon(dir);
    if d == root || d.starts_with(&root) || dir.join(CURRENT_FILE).exists() {
        return Ok(Err(AdoptOutcome::NotUsable {
            message: "That folder is already Onyx Studio's own engine folder.".into(),
        }));
    }
    if !exe.is_file() {
        return Ok(Err(AdoptOutcome::NotUsable {
            message: "There's no Basalt in that folder.".into(),
        }));
    }
    let said = probe.version(&exe).await?;
    let Some(version) = parse_version_output(&said) else {
        return Ok(Err(AdoptOutcome::NotUsable {
            message: "That program didn't say which Basalt version it is.".into(),
        }));
    };
    let parsed = Version::parse(&version).expect("checked by parse_version_output");
    if !TESTED_BASALT.contains(&parsed) {
        let older = (parsed.major, parsed.minor) < TESTED_BASALT.min;
        return Ok(Err(AdoptOutcome::OutOfRange { version, older }));
    }
    let report = probe.doctor(dir, &loc.models).await?;
    if !report.ok {
        let failing: Vec<&crate::doctor::DoctorCheck> = report
            .checks
            .iter()
            .filter(|c| c.status == CheckStatus::Fail)
            .collect();
        let parts: Vec<String> = failing
            .iter()
            .filter(|c| c.id == "python" || c.id == "cublas")
            .map(|c| c.id.clone())
            .collect();
        if !parts.is_empty() && parts.len() == failing.len() {
            return Ok(Err(AdoptOutcome::NeedsParts {
                version,
                missing: parts,
                path: dir.to_path_buf(),
            }));
        }
        let problem = failing
            .first()
            .map(|c| format!("{}: {}", c.title, c.detail))
            .unwrap_or_else(|| "Basalt's health check found a problem.".into());
        return Ok(Err(AdoptOutcome::NotReady { version, problem }));
    }
    Ok(Ok(Checked { version, exe }))
}

/// How to swap the engine while the AI is running (the same guard and rollback as an update).
pub struct Switcher<'a> {
    pub host: &'a dyn crate::update::UpdateHost,
    pub opts: &'a crate::update::ApplyOptions,
    pub progress: crate::ProgressFn<'a>,
}

/// Adopts the Basalt in `dir` after the person said so. Writes only in Onyx's own folders.
pub async fn adopt_basalt(
    loc: &Locations,
    dir: &Path,
    probe: &dyn BasaltProbe,
) -> Result<AdoptOutcome> {
    adopt_basalt_with(loc, dir, probe, None).await
}

/// [`adopt_basalt`]. When the AI is running (`switcher` says so), it waits for replies to finish, stops the AI,
/// switches to the adopted engine and starts the AI again on it. If that start fails, the old engine
/// is put back and started again, and nothing is recorded as adopted.
pub async fn adopt_basalt_with(
    loc: &Locations,
    dir: &Path,
    probe: &dyn BasaltProbe,
    switcher: Option<&Switcher<'_>>,
) -> Result<AdoptOutcome> {
    let checked = match check_adoptable(loc, dir, probe).await? {
        Ok(c) => c,
        Err(outcome) => return Ok(outcome),
    };
    let (version, exe) = (checked.version, checked.exe);
    if let Some(sw) = switcher {
        if let Some(prev) =
            crate::release::read_current(&loc.basalt).filter(|_| sw.host.server_running())
        {
            let block = crate::update::wait_and_block(sw.host, sw.opts, sw.progress).await?;
            let to = crate::release::CurrentInstall {
                version: version.clone(),
                path: dir.to_path_buf(),
                installed_at: crate::release::utc_now_iso(),
                adopted: true,
                exe_sha256: sha256_file(&exe).ok(),
                doctor_ok: Some(true),
            };
            let res = crate::update::switch_and_verify(
                sw.host,
                &loc.basalt,
                &prev,
                &to,
                false,
                sw.opts,
                sw.progress,
            )
            .await;
            drop(block);
            if let Err(f) = res {
                return Ok(AdoptOutcome::NotReady {
                    version,
                    problem: format!(
                        "It didn't start, so Onyx Studio kept your previous engine. {}",
                        f.error.message()
                    ),
                });
            }
        }
    }
    record_adoption(loc, dir, &exe, &version)?;
    Ok(AdoptOutcome::Adopted {
        version,
        path: dir.to_path_buf(),
    })
}

fn record_adoption(loc: &Locations, dir: &Path, exe: &Path, version: &str) -> Result<()> {
    let sha = sha256_file(exe).ok();
    let mut rec = load_record(&loc.app);
    rec.basalt = Some(AdoptedBasalt {
        path: dir.to_path_buf(),
        version: version.to_string(),
        exe_sha256: sha.clone(),
        adopted_at: crate::release::utc_now_iso(),
    });
    save_record(&loc.app, &rec)?;
    std::fs::create_dir_all(&loc.basalt)?;
    crate::release::write_current_adopted(&loc.basalt, version, dir, sha)?;
    Ok(())
}

/// Adds the missing Python and cuBLAS into the adopted folder. Only runs with the person's consent.
#[async_trait::async_trait]
pub trait RuntimePreparer: Send + Sync {
    async fn prepare(&self, dir: &Path) -> Result<()>;
}

/// "Add them": writes Python and cuBLAS into the folder, then checks again. Refuses without `consent`.
pub async fn repair_adopted(
    loc: &Locations,
    dir: &Path,
    consent: bool,
    probe: &dyn BasaltProbe,
    preparer: &dyn RuntimePreparer,
    switcher: Option<&Switcher<'_>>,
) -> Result<AdoptOutcome> {
    if !consent {
        return Err(OnyxError::Invalid(
            "Onyx Studio needs your OK before adding anything to your Basalt folder.".into(),
        ));
    }
    // Only a folder that adoption just offered to repair (a Basalt that is not Onyx's own).
    if inspect_folder(dir, loc).is_none() {
        return Ok(AdoptOutcome::NotUsable {
            message: "That isn't a Basalt folder Onyx Studio can add parts to.".into(),
        });
    }
    preparer.prepare(dir).await?;
    adopt_basalt_with(loc, dir, probe, switcher).await
}

// ---------- adopting models ----------

/// Records the models found in `folder` (all of them, or only those whose `id` is listed) as the user's own.
/// Nothing is copied or moved. The folder is scanned again here; the caller's file lists are not trusted.
pub fn adopt_models_in(
    app: &Path,
    folder: &Path,
    only: Option<&[String]>,
    catalog: &[CatalogModel],
) -> Result<Vec<AdoptedModel>> {
    let found = scan_models_folder(folder, catalog, app);
    let mut rec = load_record(app);
    let mut added = Vec::new();
    for m in found {
        if only.is_some_and(|ids| !ids.contains(&m.id)) {
            continue;
        }
        let model = AdoptedModel {
            id: m.id,
            files: m.files,
            size: m.size,
            catalog_id: m.catalog_id,
            name: Some(m.name),
            official: None,
        };
        rec.models.retain(|x| x.id != model.id);
        rec.models.push(model.clone());
        added.push(model);
    }
    save_record(app, &rec)?;
    Ok(added)
}

/// Background check (reads the whole files: never call this on the UI thread): do all parts match the
/// catalog's SHA-256? `None` when the catalog doesn't know the hashes.
pub fn check_official(
    app: &Path,
    id: &str,
    catalog: &[CatalogModel],
    cancel: &AtomicBool,
) -> Result<Option<bool>> {
    let mut rec = load_record(app);
    let Some(m) = rec.models.iter_mut().find(|m| m.id == id) else {
        return Err(OnyxError::NotFound(
            "That model isn't one you added.".into(),
        ));
    };
    let Some(cat) = m
        .catalog_id
        .as_ref()
        .and_then(|c| crate::catalog::find_model(catalog, c))
    else {
        return Ok(None);
    };
    let Some(pack) = cat.packs.iter().find(|p| {
        let mut a: Vec<_> = p
            .parts
            .iter()
            .map(|f| f.name.rsplit('/').next().unwrap_or("").to_string())
            .collect();
        let mut b: Vec<_> = m
            .files
            .iter()
            .map(|f| {
                f.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string()
            })
            .collect();
        a.sort();
        b.sort();
        a == b
    }) else {
        return Ok(None);
    };
    if pack.parts.iter().any(|p| p.sha256.is_empty()) {
        return Ok(None);
    }
    let mut all = true;
    for f in &m.files {
        if cancel.load(Ordering::Relaxed) {
            return Err(OnyxError::Invalid("The check was stopped.".into()));
        }
        let name = f
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let want = pack
            .parts
            .iter()
            .find(|p| p.name.rsplit('/').next() == Some(name.as_str()))
            .map(|p| p.sha256.to_ascii_lowercase());
        if want.as_deref() != Some(sha256_file(f)?.as_str()) {
            all = false;
            break;
        }
    }
    m.official = Some(all);
    save_record(app, &rec)?;
    Ok(Some(all))
}

/// Forgets an adopted model (after its files were deleted, or when the person removes it from the list).
pub fn forget_model(app: &Path, id: &str) -> Result<()> {
    let mut rec = load_record(app);
    rec.models.retain(|m| m.id != id);
    save_record(app, &rec)
}

/// Which version a Basalt must be to be adopted, for messages.
pub fn tested_range_text() -> String {
    let (a, b) = (TESTED_BASALT.min, TESTED_BASALT.max);
    if a == b {
        format!("{}.{}.x", a.0, a.1)
    } else {
        format!("{}.{}.x to {}.{}.x", a.0, a.1, b.0, b.1)
    }
}

/// Orders two version texts (used by the update code to tell "theirs" from Onyx's own).
pub fn older_than(a: &str, b: &str) -> bool {
    compare_versions(a, b) == Some(std::cmp::Ordering::Less)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{Ability, ModelKind, Pack, PackFile, Source};
    use std::sync::Mutex;

    fn put(dir: &Path, rel: &str, bytes: &[u8]) -> PathBuf {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, bytes).unwrap();
        p
    }

    fn exe_rel() -> String {
        format!("bin/{}", basalt_exe())
    }

    fn loc(tmp: &Path) -> Locations {
        Locations {
            app: tmp.join("onyx/data"),
            basalt: tmp.join("onyx/basalt"),
            models: tmp.join("onyx/models"),
        }
    }

    fn catalog_with(file: &str, size: u64) -> Vec<CatalogModel> {
        vec![CatalogModel {
            id: "Qwen4".into(),
            name: "Qwen4 35B".into(),
            maker: "Qwen".into(),
            description: String::new(),
            source: Source::OnyxPick,
            repo: "x/Qwen4".into(),
            abilities: vec![Ability::Text],
            max_context: 0,
            kind: ModelKind::Moe,
            packs: vec![Pack {
                file: file.into(),
                parts: vec![PackFile {
                    name: file.into(),
                    size,
                    sha256: String::new(),
                }],
                total_size: size,
                quant: "nvfp4".into(),
            }],
            recommended_for_vram_gib: None,
            guide_url: None,
            task: None,
            base_model: None,
            downloads: None,
            updated: None,
            uploads: Vec::new(),
            family: None,
        }]
    }

    fn limits(cancel: &AtomicBool) -> ScanLimits<'_> {
        ScanLimits {
            budget: Duration::from_secs(5),
            cancel,
        }
    }

    fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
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
        let mut out = Vec::new();
        walk(dir, &mut out);
        out
    }

    // ----- finding -----

    #[test]
    fn p29_finds_basalt_on_path_and_under_home_and_ignores_the_rest() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().join("home");
        put(&home, &format!("shy-basalt/{}", exe_rel()), b"x");
        put(&home, &format!("deep/er/basalt/{}", exe_rel()), b"x"); // two levels down: not looked at
        put(&home, &format!(".hidden/{}", exe_rel()), b"x");
        put(&home, &format!("AppData/b/{}", exe_rel()), b"x");
        let on_path = t.path().join("tools/basalt-0.8/bin");
        put(&on_path, basalt_exe(), b"x");
        let lone = t.path().join("sys/bin"); // `/x/bin/basalt` where x is a system folder
        put(&lone, basalt_exe(), b"x");
        let env = ScanEnv {
            path_dirs: vec![on_path.clone(), t.path().join("nope"), lone.clone()],
            home: Some(home.clone()),
            ..Default::default()
        };
        let cancel = AtomicBool::new(false);
        let r = scan_existing(&env, &[], &limits(&cancel));
        let mut dirs: Vec<_> = r.basalt.iter().map(|c| c.dir.clone()).collect();
        dirs.sort();
        let mut want = vec![
            t.path().join("sys"),
            t.path().join("tools/basalt-0.8"),
            home.join("shy-basalt"),
        ];
        want.sort();
        assert_eq!(dirs, want);
        assert!(!r.incomplete);
        assert!(r.basalt.iter().any(|c| c.via == FoundVia::Path));
        assert!(r.basalt.iter().any(|c| c.via == FoundVia::Home));
    }

    #[test]
    fn p29_onyx_own_folders_and_installs_are_not_offered() {
        let t = tempfile::tempdir().unwrap();
        let l = loc(t.path());
        put(&l.basalt, &format!("0.8.0/{}", exe_rel()), b"x");
        put(&l.basalt, "current.json", b"{}");
        let own = t.path().join("home/own");
        put(&own, &exe_rel(), b"x");
        put(&own, "current.json", b"{}"); // an Onyx install elsewhere
        let env = ScanEnv {
            home: Some(t.path().join("home")),
            extra: vec![l.basalt.join("0.8.0")],
            exclude: vec![l.basalt.clone()],
            ..Default::default()
        };
        let cancel = AtomicBool::new(false);
        assert!(scan_existing(&env, &[], &limits(&cancel)).basalt.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn p29_scanning_never_runs_what_it_finds_on_path() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let marker = t.path().join("ran");
        let dir = t.path().join("tool/bin");
        let exe = put(
            &dir,
            "basalt",
            format!(
                "#!/bin/sh\ntouch '{}'\necho 'basalt 0.8.0'\n",
                marker.display()
            )
            .as_bytes(),
        );
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        let env = ScanEnv {
            path_dirs: vec![dir],
            home: Some(t.path().to_path_buf()),
            ..Default::default()
        };
        let cancel = AtomicBool::new(false);
        let r = scan_existing(&env, &[], &limits(&cancel));
        assert_eq!(r.basalt.len(), 1);
        assert!(!marker.exists(), "finding it must not start it");
        // it runs only when the person chooses it ("Use it")
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let v = rt.block_on(RealProbe.version(&r.basalt[0].exe)).unwrap();
        assert!(marker.exists());
        assert_eq!(parse_version_output(&v).as_deref(), Some("0.8.0"));
    }

    #[test]
    fn p29_finds_models_in_the_usual_places_one_level_deep() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().join("home");
        let drive = t.path().join("E");
        put(&home, "models/a/Mine-01.basalt", b"11");
        put(&home, "models/a/Mine-02.basalt", b"22");
        put(&home, "Models/b/too/deep/Hidden.basalt", b"zz");
        put(&drive, "AI Models/Qwen4/Qwen4.basalt", b"12345");
        put(&drive, "Models/Other.basalt", b"1");
        put(&drive, "Elsewhere/Nope.basalt", b"1");
        let env = ScanEnv {
            home: Some(home.clone()),
            drives: vec![drive.clone()],
            ..Default::default()
        };
        let cancel = AtomicBool::new(false);
        let r = scan_existing(&env, &catalog_with("Qwen4.basalt", 5), &limits(&cancel));
        let all: Vec<&FoundModel> = r.model_folders.iter().flat_map(|f| &f.models).collect();
        assert_eq!(all.len(), 3, "{all:?}");
        let mine = all.iter().find(|m| m.name == "Mine").unwrap();
        assert_eq!(
            (mine.files.len(), mine.size, mine.catalog_id.clone()),
            (2, 4, None)
        );
        let q = all.iter().find(|m| m.name == "Qwen4 35B").unwrap();
        assert_eq!(q.catalog_id.as_deref(), Some("Qwen4"));
        assert!(all.iter().any(|m| m.name == "Other"));
    }

    #[test]
    fn finds_a_basalt_two_folders_down_a_drive_with_its_models() {
        let t = tempfile::tempdir().unwrap();
        let drive = t.path().join("E");
        put(&drive, "LocalAI/basalt/bin/basalt", b"#!");
        put(&drive, "LocalAI/basalt/bin/basalt.exe", b"MZ");
        put(&drive, "LocalAI/basalt/models/Qwen4.basalt", b"12345");
        put(&drive, "Games/a/b/bin/basalt", b"#!");
        let env = ScanEnv {
            drives: vec![drive.clone()],
            ..Default::default()
        };
        let cancel = AtomicBool::new(false);
        let r = scan_existing(&env, &catalog_with("Qwen4.basalt", 5), &limits(&cancel));
        assert_eq!(r.basalt.len(), 1, "{:?}", r.basalt);
        assert!(r.basalt[0].dir.ends_with("LocalAI/basalt"));
        let all: Vec<&FoundModel> = r.model_folders.iter().flat_map(|f| &f.models).collect();
        assert_eq!(all.len(), 1);
    }

    #[test]
    fn p29_same_name_but_different_size_is_not_the_catalog_model() {
        let t = tempfile::tempdir().unwrap();
        let f = put(t.path(), "Models/Qwen4.basalt", b"1234");
        let found = group_models(vec![f], &catalog_with("Qwen4.basalt", 5));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].catalog_id, None);
        assert_eq!(
            found[0].name, "Qwen4",
            "listed as Added by me under its file name"
        );
    }

    #[test]
    fn p29_the_scan_stops_at_its_budget_and_when_cancelled() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().join("home");
        for i in 0..50 {
            put(&home, &format!("d{i}/{}", exe_rel()), b"x");
        }
        let env = ScanEnv {
            home: Some(home),
            ..Default::default()
        };
        let cancel = AtomicBool::new(false);
        let none = scan_existing(
            &env,
            &[],
            &ScanLimits {
                budget: Duration::ZERO,
                cancel: &cancel,
            },
        );
        assert!(none.incomplete && none.basalt.is_empty());
        let cancel = AtomicBool::new(true);
        let stopped = scan_existing(&env, &[], &limits(&cancel));
        assert!(stopped.incomplete && stopped.basalt.is_empty());
    }

    // ----- adopting Basalt -----

    struct FakeProbe {
        version: String,
        reports: Mutex<Vec<DoctorReport>>,
    }

    #[async_trait::async_trait]
    impl BasaltProbe for FakeProbe {
        async fn version(&self, _: &Path) -> Result<String> {
            Ok(self.version.clone())
        }
        async fn doctor(&self, _: &Path, _: &Path) -> Result<DoctorReport> {
            let mut r = self.reports.lock().unwrap();
            Ok(if r.len() > 1 {
                r.remove(0)
            } else {
                r[0].clone()
            })
        }
    }

    fn report(ok: bool, failing: &[&str]) -> DoctorReport {
        let checks: Vec<String> = failing
            .iter()
            .map(|id| format!(r#"{{"id":"{id}","status":"fail","message":"missing"}}"#))
            .collect();
        crate::doctor::parse_doctor_json(&format!(
            r#"{{"schema":1,"ok":{ok},"python":null,"driver":null,"gpus":[],"cuda":null,"ram":null,"disk":null,"checks":[{}]}}"#,
            checks.join(",")
        ))
        .unwrap()
    }

    fn probe(version: &str, reports: Vec<DoctorReport>) -> FakeProbe {
        FakeProbe {
            version: version.into(),
            reports: Mutex::new(reports),
        }
    }

    fn theirs(t: &Path) -> PathBuf {
        let d = t.join("Users/Shy/basalt");
        put(&d, &exe_rel(), b"their basalt");
        put(&d, "venv/lib.txt", b"python");
        d
    }

    #[tokio::test]
    async fn p29_adopts_a_basalt_that_passes_its_health_check_without_writing_in_it() {
        let t = tempfile::tempdir().unwrap();
        let (l, d) = (loc(t.path()), theirs(t.path()));
        let before = snapshot(&d);
        let out = adopt_basalt(
            &l,
            &d,
            &probe("basalt 0.8.0 (abc)", vec![report(true, &[])]),
        )
        .await
        .unwrap();
        assert_eq!(
            out,
            AdoptOutcome::Adopted {
                version: "0.8.0".into(),
                path: d.clone()
            }
        );
        assert_eq!(snapshot(&d), before, "their folder is unchanged");
        assert!(!d.join("current.json").exists() && !d.join("onyx-doctor.json").exists());
        let cur = crate::release::read_current(&l.basalt).unwrap();
        assert!(cur.adopted && cur.path == d && cur.exe_sha256.is_some());
        let st = crate::runtime::get_install_status(&l.basalt);
        assert!(st.installed && st.adopted && st.doctor_ok);
        assert_eq!(load_record(&l.app).basalt.unwrap().path, d);
    }

    #[tokio::test]
    async fn p29_refuses_a_version_outside_the_tested_range_and_writes_nothing() {
        for v in ["0.6.2", "0.9.0", "1.0.0"] {
            let t = tempfile::tempdir().unwrap();
            let (l, d) = (loc(t.path()), theirs(t.path()));
            let out = adopt_basalt(
                &l,
                &d,
                &probe(&format!("basalt {v}"), vec![report(true, &[])]),
            )
            .await
            .unwrap();
            assert!(
                matches!(out, AdoptOutcome::OutOfRange { .. }),
                "{v}: {out:?}"
            );
            assert!(!l.basalt.exists() && !record_file(&l.app).exists());
        }
        let t = tempfile::tempdir().unwrap();
        let (l, d) = (loc(t.path()), theirs(t.path()));
        let out = adopt_basalt(&l, &d, &probe("basalt 0.6.2", vec![report(true, &[])]))
            .await
            .unwrap();
        assert_eq!(
            out,
            AdoptOutcome::OutOfRange {
                version: "0.6.2".into(),
                older: true
            }
        );
    }

    struct FakePrep(Mutex<u32>, PathBuf);
    #[async_trait::async_trait]
    impl RuntimePreparer for FakePrep {
        async fn prepare(&self, dir: &Path) -> Result<()> {
            *self.0.lock().unwrap() += 1;
            std::fs::write(dir.join("onyx-runtime.json"), b"{}")?;
            let _ = &self.1;
            Ok(())
        }
    }

    #[tokio::test]
    async fn p29_missing_python_or_cublas_asks_first_and_changes_nothing_until_consent() {
        let t = tempfile::tempdir().unwrap();
        let (l, d) = (loc(t.path()), theirs(t.path()));
        let before = snapshot(&d);
        let p = probe(
            "0.8.0",
            vec![report(false, &["python", "cublas"]), report(true, &[])],
        );
        let out = adopt_basalt(&l, &d, &p).await.unwrap();
        match out {
            AdoptOutcome::NeedsParts { missing, .. } => {
                assert_eq!(missing, vec!["python", "cublas"])
            }
            o => panic!("{o:?}"),
        }
        assert_eq!(snapshot(&d), before);
        assert!(!l.basalt.exists(), "not adopted yet");
        // "Add them?" answered no
        let prep = FakePrep(Mutex::new(0), d.clone());
        assert!(repair_adopted(&l, &d, false, &p, &prep, None)
            .await
            .is_err());
        assert_eq!(*prep.0.lock().unwrap(), 0);
        assert_eq!(snapshot(&d), before);
        // answered yes: parts are added, then it is adopted
        let out = repair_adopted(&l, &d, true, &p, &prep, None).await.unwrap();
        assert!(matches!(out, AdoptOutcome::Adopted { .. }), "{out:?}");
        assert_eq!(*prep.0.lock().unwrap(), 1);
        assert!(d.join("onyx-runtime.json").exists());
    }

    #[tokio::test]
    async fn p29_other_failures_are_not_offered_a_repair() {
        let t = tempfile::tempdir().unwrap();
        let (l, d) = (loc(t.path()), theirs(t.path()));
        let out = adopt_basalt(
            &l,
            &d,
            &probe("0.8.0", vec![report(false, &["python", "driver"])]),
        )
        .await
        .unwrap();
        assert!(matches!(out, AdoptOutcome::NotReady { .. }), "{out:?}");
        assert!(!l.basalt.exists());
    }

    #[tokio::test]
    async fn p29_onyx_own_engine_folder_and_non_basalt_folders_are_refused() {
        let t = tempfile::tempdir().unwrap();
        let l = loc(t.path());
        let own = put(&l.basalt, &format!("0.8.0/{}", exe_rel()), b"x");
        let own_dir = own.parent().unwrap().parent().unwrap().to_path_buf();
        let p = probe("0.8.0", vec![report(true, &[])]);
        for d in [own_dir, l.basalt.clone(), t.path().join("empty")] {
            std::fs::create_dir_all(&d).unwrap();
            let out = adopt_basalt(&l, &d, &p).await.unwrap();
            assert!(
                matches!(out, AdoptOutcome::NotUsable { .. }),
                "{d:?}: {out:?}"
            );
        }
        assert!(!record_file(&l.app).exists());
    }

    #[test]
    fn p29_reads_versions_from_the_programs_own_words() {
        assert_eq!(
            parse_version_output("basalt 0.8.0").as_deref(),
            Some("0.8.0")
        );
        assert_eq!(
            parse_version_output("Basalt v0.8.1 (commit abc123)").as_deref(),
            Some("0.8.1")
        );
        assert_eq!(parse_version_output("hello"), None);
    }

    // ----- adopting models -----

    #[test]
    fn p29_adopting_models_records_them_in_place_without_touching_the_files() {
        let t = tempfile::tempdir().unwrap();
        let app = t.path().join("app");
        let folder = t.path().join("E/Onyx Models");
        put(&folder, "Qwen4/Qwen4.basalt", b"12345");
        put(&folder, "Mine/Mine.basalt", b"1");
        let before = snapshot(&folder);
        let cat = catalog_with("Qwen4.basalt", 5);
        let found = scan_models_folder(&folder, &cat, &app);
        assert_eq!(found.len(), 2);
        let added = adopt_models_in(&app, &folder, None, &cat).unwrap();
        assert_eq!(added.len(), 2);
        assert_eq!(snapshot(&folder), before, "no copying, no moving");
        assert!(
            scan_models_folder(&folder, &cat, &app).is_empty(),
            "already added"
        );
        let rec = load_record(&app);
        let q = rec
            .models
            .iter()
            .find(|m| m.catalog_id.as_deref() == Some("Qwen4"))
            .unwrap();
        assert_eq!(q.name.as_deref(), Some("Qwen4 35B"));
        assert!(rec
            .models
            .iter()
            .any(|m| m.catalog_id.is_none() && m.name.as_deref() == Some("Mine")));
    }

    #[test]
    fn p29_background_check_compares_every_part_with_the_catalog_hash() {
        use sha2::{Digest, Sha256};
        let t = tempfile::tempdir().unwrap();
        let app = t.path().join("app");
        let folder = t.path().join("M");
        let f = put(&folder, "Qwen4.basalt", b"12345");
        let mut cat = catalog_with("Qwen4.basalt", 5);
        cat[0].packs[0].parts[0].sha256 = hex::encode(Sha256::digest(b"12345"));
        let m = adopt_models_in(&app, &folder, None, &cat).unwrap();
        let cancel = AtomicBool::new(false);
        assert_eq!(
            check_official(&app, &m[0].id, &cat, &cancel).unwrap(),
            Some(true)
        );
        assert_eq!(load_record(&app).models[0].official, Some(true));
        std::fs::write(&f, b"12346").unwrap();
        assert_eq!(
            check_official(&app, &m[0].id, &cat, &cancel).unwrap(),
            Some(false)
        );
        cat[0].packs[0].parts[0].sha256 = String::new();
        assert_eq!(check_official(&app, &m[0].id, &cat, &cancel).unwrap(), None);
    }
}
