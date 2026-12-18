//! P38: "Auto-tune this PC" (Dashboard).
//!
//! Tries a few of Basalt's own documented tunables one at a time with `basalt-bench` (each a few minutes),
//! keeps the fastest that the memory planner still accepts, and shows before and after. Nothing is written to the
//! person's settings until they press Keep; Cancel (or any failure) leaves the settings file byte for byte as it was.
//!
//! The tunables (docs/reference/basalt/configuration.md):
//! - `spec`: how many guessed words are checked at once (default 8 for MTP; 0 or 1 turns it off).
//! - `drafter`: which small helper guesses ahead (`mtp`, `dflash2`; only for a pack that has both).
//! - `pool-workers`: how many CPU helpers read model parts from RAM ("it can pay to try a few values with `basalt-bench`").
//! - `expert-profile-save`: Basalt saves where the model's busy parts ended up, and the next start places from it.

use crate::autoconfig::{load_settings, save_settings_exact, Settings};
use crate::error::{OnyxError, Result};
use crate::Progress;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;

/// A try must beat the best so far by this much to count (Basalt's own docs use 2% as "the same speed").
pub const MARGIN: f64 = 1.02;
/// Basalt's engine for Qwen4-35B-A3B: the only one the options below that "name their models" are given to.
pub const FLASH_NEXT_ARCH: &str = "qwen4exp";

/// One setting to try.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TuneOption {
    pub id: String,
    /// Plain words for the progress line and the result.
    pub label: String,
    /// Basalt's setting name and the value tried.
    pub key: String,
    pub value: Value,
}

/// Options that change the same thing; only one of them is kept.
#[derive(Debug, Clone, PartialEq)]
pub struct TuneGroup {
    pub options: Vec<TuneOption>,
}

fn opt(key: &str, value: Value, label: &str) -> TuneOption {
    TuneOption {
        id: format!("{key}={}", value.to_string().trim_matches('"')),
        label: label.to_string(),
        key: key.to_string(),
        value,
    }
}

/// The small set of things worth trying on this PC. Values already in use are left out.
pub fn tune_groups(
    arch: &str,
    both_drafters: bool,
    physical_cores: u32,
    current: &BTreeMap<String, Value>,
) -> Vec<TuneGroup> {
    let mut groups = Vec::new();
    let using = |k: &str, v: &Value| current.get(k) == Some(v);

    let depth: Vec<TuneOption> = [4u64, 12]
        .iter()
        .filter(|n| !using("spec", &json!(n)))
        .map(|n| {
            opt(
                "spec",
                json!(n),
                &format!("Guess {n} words ahead at a time"),
            )
        })
        .collect();
    if !depth.is_empty() {
        groups.push(TuneGroup { options: depth });
    }

    // `drafter` picks between two drafters, so it is tried only on a pack that holds both (docs/configuration).
    if arch == FLASH_NEXT_ARCH && both_drafters {
        let helpers: Vec<TuneOption> = [
            ("mtp", "Use the plain speed-up helper"),
            ("dflash2", "Use the block speed-up helper"),
        ]
        .iter()
        .filter(|(d, _)| !using("drafter", &json!(d)))
        .map(|(d, l)| opt("drafter", json!(d), l))
        .collect();
        if !helpers.is_empty() {
            groups.push(TuneGroup { options: helpers });
        }
    }

    if physical_cores >= 4 && !current.contains_key("pool-workers") {
        let mut counts = vec![physical_cores - 2, physical_cores / 2];
        counts.dedup();
        let workers: Vec<TuneOption> = counts
            .into_iter()
            .map(|n| {
                opt(
                    "pool-workers",
                    json!(n),
                    &format!("Use {n} processor cores to help"),
                )
            })
            .collect();
        groups.push(TuneGroup { options: workers });
    }
    groups
}

/// How a try is measured and checked. The real one runs `basalt-bench` and the memory planner; tests use fakes.
#[async_trait::async_trait]
pub trait TuneRunner: Send + Sync {
    /// Decode speed (tokens per second) with these tunables on top of the current settings. `Ok(None)`: Basalt
    /// refused or printed no speed, so this try is skipped. `Err(Cancelled)` when the person cancelled.
    async fn measure(
        &self,
        tunables: &BTreeMap<String, Value>,
        cancel: &CancellationToken,
    ) -> Result<Option<f64>>;
    /// Whether the pack holds both an MTP and a DFlash 2 drafter (only then is the `drafter` choice tried).
    fn ships_both_drafters(&self) -> bool {
        true
    }
    /// Whether the memory planner accepts the model with these tunables.
    async fn fits(&self, tunables: &BTreeMap<String, Value>) -> Result<bool>;
}

/// One thing that was tried.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Trial {
    pub label: String,
    pub key: String,
    pub value: Value,
    pub tokens_per_second: Option<f64>,
    /// The memory planner accepted it.
    pub passes_planner: bool,
    /// This try is what was kept for its group.
    pub kept: bool,
}

/// One change Keep would make.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TuneChange {
    pub key: String,
    pub value: Value,
    pub plain: String,
}

/// What Auto-tune found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TuneResult {
    pub model: String,
    pub before_tokens_per_second: f64,
    pub after_tokens_per_second: f64,
    /// Something measurably faster was found.
    pub faster: bool,
    pub trials: Vec<Trial>,
    pub changes: Vec<TuneChange>,
}

/// What was kept, so it can be undone exactly.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeptTune {
    pub result: TuneResult,
    /// Each changed setting's value before Keep (`null`: it was not set).
    pub before: BTreeMap<String, Option<Value>>,
}

/// The last result that is waiting for Keep, and the last one that was kept (for Undo).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TuneState {
    pub pending: Option<TuneResult>,
    pub kept: Option<KeptTune>,
}

fn state_file(app_dir: &Path) -> PathBuf {
    app_dir.join("config").join("autotune.json")
}

fn settings_file(app_dir: &Path) -> PathBuf {
    app_dir.join("config").join("settings.json")
}

/// Reads the saved Auto-tune state (empty when none).
pub fn load_state(app_dir: &Path) -> Result<TuneState> {
    crate::store::load_json(&state_file(app_dir))
}

fn save_state(app_dir: &Path, state: &TuneState) -> Result<()> {
    crate::store::save_json(&state_file(app_dir), state)
}

/// Puts the settings file back exactly as it was when `snapshot` was taken (`None`: it did not exist).
fn restore_settings_file(app_dir: &Path, snapshot: &Option<Vec<u8>>) {
    let path = settings_file(app_dir);
    let now = std::fs::read(&path).ok();
    if &now == snapshot {
        return;
    }
    match snapshot {
        Some(bytes) => {
            let _ = std::fs::write(&path, bytes);
        }
        None => {
            let _ = std::fs::remove_file(&path);
        }
    }
}

fn plain_for(key: &str, value: &Value, label: &str) -> String {
    match key {
        "spec" => format!("{label}."),
        "drafter" => format!("{label}."),
        "pool-workers" => format!("{label} when model parts are read from RAM."),
        "expert-profile-save" => {
            let _ = value;
            "Remember which parts of the model you use most, so the next start places them on the card.".to_string()
        }
        _ => format!("{label}."),
    }
}

/// Runs the tries and returns what was found. The person's settings are never written here; whatever happens,
/// the settings file is left as it was (cancel included). The result is saved as "waiting for Keep".
#[allow(clippy::too_many_arguments)]
pub async fn run_autotune(
    app_dir: &Path,
    runner: &dyn TuneRunner,
    settings: &Settings,
    model: &str,
    arch: &str,
    physical_cores: u32,
    profile_path: Option<&Path>,
    progress: &(dyn Fn(Progress) + Send + Sync),
    cancel: &CancellationToken,
) -> Result<TuneResult> {
    let snapshot = std::fs::read(settings_file(app_dir)).ok();
    let outcome = tune_inner(
        runner,
        settings,
        model,
        arch,
        physical_cores,
        profile_path,
        progress,
        cancel,
    )
    .await;
    // Whatever happened, the settings are exactly what they were.
    restore_settings_file(app_dir, &snapshot);
    let result = outcome?;
    let mut state = load_state(app_dir).unwrap_or_default();
    state.pending = Some(result.clone());
    save_state(app_dir, &state)?;
    Ok(result)
}

#[allow(clippy::too_many_arguments)]
async fn tune_inner(
    runner: &dyn TuneRunner,
    settings: &Settings,
    model: &str,
    arch: &str,
    physical_cores: u32,
    profile_path: Option<&Path>,
    progress: &(dyn Fn(Progress) + Send + Sync),
    cancel: &CancellationToken,
) -> Result<TuneResult> {
    let current = settings.effective_advanced(model);
    let groups = tune_groups(arch, runner.ships_both_drafters(), physical_cores, &current);
    let total = 1 + groups.iter().map(|g| g.options.len()).sum::<usize>() as u64;
    let mut done = 0u64;
    let say =
        |done: u64, msg: &str| progress(Progress::new("autotune", "running", done, total, msg));
    let check_cancel = || {
        if cancel.is_cancelled() {
            Err(OnyxError::Cancelled)
        } else {
            Ok(())
        }
    };

    check_cancel()?;
    say(done, "Measuring your speed as it is now…");
    let mut tunables: BTreeMap<String, Value> = BTreeMap::new();
    let baseline = runner.measure(&tunables, cancel).await?.ok_or_else(|| {
        OnyxError::Tool(
            "Basalt couldn't measure the speed on this PC, so nothing was changed.".into(),
        )
    })?;
    done += 1;
    let mut best = baseline;
    let mut trials = Vec::new();

    for group in &groups {
        let mut group_best: Option<(usize, f64)> = None;
        let first_trial = trials.len();
        for option in &group.options {
            check_cancel()?;
            say(done, &format!("Trying: {}…", option.label));
            let mut cand = tunables.clone();
            cand.insert(option.key.clone(), option.value.clone());
            let passes = runner.fits(&cand).await.unwrap_or(false);
            let tps = if passes {
                runner.measure(&cand, cancel).await?
            } else {
                None
            };
            done += 1;
            trials.push(Trial {
                label: option.label.clone(),
                key: option.key.clone(),
                value: option.value.clone(),
                tokens_per_second: tps,
                passes_planner: passes,
                kept: false,
            });
            if let Some(t) = tps {
                let to_beat = group_best.map_or(best * MARGIN, |(_, g)| g);
                if t > to_beat {
                    group_best = Some((trials.len() - 1, t));
                }
            }
        }
        if let Some((i, t)) = group_best {
            let _ = first_trial;
            trials[i].kept = true;
            tunables.insert(trials[i].key.clone(), trials[i].value.clone());
            best = t;
        }
    }
    check_cancel()?;

    let mut changes: Vec<TuneChange> = trials
        .iter()
        .filter(|t| t.kept)
        .map(|t| TuneChange {
            key: t.key.clone(),
            value: t.value.clone(),
            plain: plain_for(&t.key, &t.value, &t.label),
        })
        .collect();
    // Basalt's learned expert placement, saved the way its documents describe (`expert-profile-save`: Flash-Next
    // and Qwen4-35B-A3B only, needs the adaptive tier, which `adapt-swaps 0` turns off).
    let adaptive_off = current.get("adapt-swaps").and_then(Value::as_u64) == Some(0);
    if arch == FLASH_NEXT_ARCH
        && !adaptive_off
        && !current.contains_key("expert-profile-save")
    {
        if let Some(p) = profile_path {
            let value = json!(p.display().to_string());
            changes.push(TuneChange {
                plain: plain_for("expert-profile-save", &value, ""),
                key: "expert-profile-save".into(),
                value,
            });
        }
    }
    Ok(TuneResult {
        model: model.to_string(),
        before_tokens_per_second: baseline,
        after_tokens_per_second: best,
        faster: best > baseline * MARGIN,
        trials,
        changes,
    })
}

/// Keep: saves the waiting result's changes for that model only (`settings.tuned[model]`), and remembers what they
/// replaced (for Undo). Other models, and the settings the person chose by hand, are not touched.
pub fn keep(app_dir: &Path) -> Result<KeptTune> {
    let mut state = load_state(app_dir)?;
    let result = state.pending.take().ok_or_else(|| {
        OnyxError::Invalid("There is no Auto-tune result to keep. Run Auto-tune first.".into())
    })?;
    let mut settings = load_settings(app_dir)?;
    let mut before = BTreeMap::new();
    let tuned = settings.tuned.entry(result.model.clone()).or_default();
    for c in &result.changes {
        before.insert(c.key.clone(), tuned.get(&c.key).cloned());
        tuned.insert(c.key.clone(), c.value.clone());
    }
    save_settings_exact(app_dir, &settings)?;
    let kept = KeptTune { result, before };
    state.kept = Some(kept.clone());
    save_state(app_dir, &state)?;
    Ok(kept)
}

/// What Undo did, in words the Dashboard can show.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UndoReport {
    pub model: String,
    /// Settings put back.
    pub restored: Vec<String>,
    /// Settings left as they are now, because they were changed after Keep wrote them.
    pub kept_changed: Vec<String>,
    /// One plain sentence about what was left (empty when nothing was).
    pub message: String,
}

/// Undo: puts back the settings Keep wrote for that model. A setting whose value is no longer what Keep wrote
/// (changed since) is left alone, and reported.
pub fn undo(app_dir: &Path) -> Result<UndoReport> {
    let mut state = load_state(app_dir)?;
    let kept = state
        .kept
        .take()
        .ok_or_else(|| OnyxError::Invalid("There is no Auto-tune to undo.".into()))?;
    let model = kept.result.model.clone();
    let mut settings = load_settings(app_dir)?;
    let mut report = UndoReport { model: model.clone(), ..Default::default() };
    let tuned = settings.tuned.entry(model.clone()).or_default();
    for c in &kept.result.changes {
        if tuned.get(&c.key) != Some(&c.value) {
            report.kept_changed.push(c.key.clone());
            continue;
        }
        match kept.before.get(&c.key).cloned().flatten() {
            Some(v) => {
                tuned.insert(c.key.clone(), v);
            }
            None => {
                tuned.remove(&c.key);
            }
        }
        report.restored.push(c.key.clone());
    }
    if tuned.is_empty() {
        settings.tuned.remove(&model);
    }
    if !report.kept_changed.is_empty() {
        report.message = format!(
            "Kept as they are now, because they changed after Auto-tune: {}.",
            report.kept_changed.join(", ")
        );
    }
    save_settings_exact(app_dir, &settings)?;
    save_state(app_dir, &state)?;
    Ok(report)
}

/// "Go back to how it was" before Keep: forgets the waiting result. Nothing was changed, so nothing is restored.
pub fn discard(app_dir: &Path) -> Result<()> {
    let mut state = load_state(app_dir)?;
    state.pending = None;
    save_state(app_dir, &state)
}

// ---------- the real runner ----------

/// Basalt's engine options for a bench or plan run, from the model entry of the config Onyx Studio writes, with
/// the tunables on top. Only options Basalt documents for the engine; nothing else is passed.
pub fn flags_for(entry: &Value, tunables: &BTreeMap<String, Value>) -> Vec<String> {
    let mut merged: BTreeMap<String, Value> = BTreeMap::new();
    for k in [
        "kv",
        "max-context",
        "mmap-experts",
        "gpu",
        "gpu-mode",
        "gpu-share",
        "ple-io",
        "spec",
        "drafter",
        "pool-workers",
    ] {
        if let Some(v) = entry.get(k) {
            merged.insert(k.to_string(), v.clone());
        }
    }
    // `gpu-mode pool` is the server's: one single-card engine per card. The bench and the engine take only peer,
    // split and tensor (docs/configuration/gpus.md), so a pool is measured as one of its replicas: the first card.
    if merged.get("gpu-mode").and_then(Value::as_str) == Some("pool") {
        merged.remove("gpu-mode");
        merged.remove("gpu-share");
        let first = merged
            .get("gpu")
            .and_then(Value::as_str)
            .and_then(|g| g.split(',').next())
            .filter(|g| !g.trim().is_empty() && *g != "all")
            .unwrap_or("0")
            .trim()
            .to_string();
        merged.insert("gpu".into(), json!(first));
    }
    for (k, v) in tunables {
        merged.insert(k.clone(), v.clone());
    }
    let mut out = Vec::new();
    for (k, v) in merged {
        match v {
            Value::Bool(true) => out.push(format!("--{k}")),
            Value::Bool(false) | Value::Null => {}
            Value::String(s) => {
                out.push(format!("--{k}"));
                out.push(s);
            }
            other => {
                out.push(format!("--{k}"));
                out.push(other.to_string());
            }
        }
    }
    out
}

/// The real thing: `basalt-bench` for speed and the memory planner for "does it still fit".
pub struct BenchTuner<'a> {
    pub basalt_dir: &'a Path,
    pub model_path: &'a Path,
    /// The model entry of the config Onyx Studio writes for the current settings.
    pub entry: &'a Value,
    pub plans: &'a dyn crate::plan::PlanSource,
    pub settings: &'a Settings,
    pub env: &'a [(String, String)],
    pub progress: &'a (dyn Fn(Progress) + Send + Sync),
}

/// The section names in a `.basalt` pack's header (docs/model-file.md; `model_format.hpp`: a 64-byte header with the
/// section count at byte 12, then 128-byte entries whose first 64 bytes are the NUL-padded name). Empty when the
/// file can't be read as a pack.
pub fn pack_section_names(path: &Path) -> Vec<String> {
    use std::io::Read;
    let mut buf = vec![0u8; 64 * 1024];
    let Ok(mut f) = std::fs::File::open(path) else { return Vec::new() };
    let n = f.read(&mut buf).unwrap_or(0);
    buf.truncate(n);
    section_names_from_header(&buf)
}

fn section_names_from_header(buf: &[u8]) -> Vec<String> {
    if buf.len() < 64 || &buf[..8] != b"BASALTMF" {
        return Vec::new();
    }
    let count = u32::from_le_bytes([buf[12], buf[13], buf[14], buf[15]]) as usize;
    (0..count)
        .map_while(|i| buf.get(64 + i * 128..64 + i * 128 + 64))
        .map(|b| String::from_utf8_lossy(b.split(|c| *c == 0).next().unwrap_or(&[])).to_string())
        .collect()
}

/// A pack holds both drafters when it has the MTP layer (`mtp/…`) and the `dflash2` section.
pub fn has_both_drafters(sections: &[String]) -> bool {
    sections.iter().any(|n| n.starts_with("mtp/"))
        && sections.iter().any(|n| n == "dflash2" || n.starts_with("dflash2/"))
}

#[async_trait::async_trait]
impl TuneRunner for BenchTuner<'_> {
    fn ships_both_drafters(&self) -> bool {
        has_both_drafters(&pack_section_names(self.model_path))
    }

    async fn measure(
        &self,
        tunables: &BTreeMap<String, Value>,
        cancel: &CancellationToken,
    ) -> Result<Option<f64>> {
        let flags = flags_for(self.entry, tunables);
        crate::bench::run_tune_bench(
            self.basalt_dir,
            self.model_path,
            &flags,
            self.env,
            self.progress,
            cancel,
        )
        .await
    }

    async fn fits(&self, tunables: &BTreeMap<String, Value>) -> Result<bool> {
        let mut settings = self.settings.clone();
        for (k, v) in tunables {
            settings.advanced.insert(k.clone(), v.clone());
        }
        let (gpu, mut extra) = crate::autoconfig::planned_gpu(&settings);
        extra.extend(crate::autoconfig::max_running_args(&settings));
        for (k, v) in tunables {
            if matches!(k.as_str(), "spec" | "drafter") {
                extra.push(format!("--{k}"));
                extra.push(v.to_string().trim_matches('"').to_string());
            }
        }
        let plan = self.plans.plan(&gpu, &extra).await?;
        Ok(plan.verdict != crate::plan::Verdict::No)
    }
}

#[cfg(test)]
mod tests;
