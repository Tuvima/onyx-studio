//! P7: which models suit this PC and what the user wants to do.

use crate::autoconfig::{kv_for, requested_context, SimpleSettings};
use crate::catalog::{Ability, CatalogModel, Pack, Source};
use crate::download::LocalModel;
use crate::error::{OnyxError, Result};
use crate::hardware::HardwareReport;
use crate::plan::{estimate_fit_with, fit_from_plan, run_plan_fitting_with, Fit, FitBadge};
use serde::{Deserialize, Serialize};
use std::path::Path;

const MIB: u64 = 1024 * 1024;

/// What the user wants to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Goal {
    Chat,
    Code,
    Pictures,
    Video,
    LongDocuments,
}

impl Goal {
    /// The ability a model needs for this goal.
    pub fn ability(self) -> Ability {
        match self {
            Goal::Chat | Goal::Code => Ability::Text,
            Goal::Pictures => Ability::Pictures,
            Goal::Video => Ability::Video,
            Goal::LongDocuments => Ability::LongDocuments,
        }
    }
}

/// One suggested model and the version to download.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recommendation {
    pub model_id: String,
    pub pack: Pack,
    pub fit: Fit,
    pub reason: String,
}

/// The short name of the largest graphics card ("RTX 5080").
fn card_name(hw: &HardwareReport) -> String {
    hw.gpus
        .iter()
        .max_by_key(|g| g.vram_mib)
        .map(|g| g.name.replace("NVIDIA GeForce ", "").replace("NVIDIA ", ""))
        .unwrap_or_else(|| "graphics card".into())
}

/// Graphics memory the desktop is assumed to keep on Windows (screens, the compositor, a browser), in MiB.
pub const DESKTOP_ALLOWANCE_WINDOWS_MIB: u64 = 1536;
/// The same on Linux and macOS, where the desktop usually holds less.
pub const DESKTOP_ALLOWANCE_OTHER_MIB: u64 = 768;
/// RAM left to the operating system and everyday programs on Windows.
pub const OS_RAM_ALLOWANCE_WINDOWS: u64 = 4 << 30;
/// The same on Linux and macOS.
pub const OS_RAM_ALLOWANCE_OTHER: u64 = 3 << 30;

/// 0.9.1: what this PC has for models, judged from its hardware alone (the graphics card's and the RAM's total
/// sizes less fixed allowances, and whether the models drive is an SSD). Never from what is free this minute, so a
/// model's verdict doesn't change while another model runs or a browser is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    /// Graphics memory for a model on the largest card (bytes).
    pub vram: u64,
    /// RAM a model may use (bytes).
    pub ram: u64,
    /// The models drive is an SSD, so experts can be read from it.
    pub ssd: bool,
}

fn desktop_allowance_mib(hw: &HardwareReport) -> u64 {
    if hw.os.family == crate::hardware::OsFamily::Windows {
        DESKTOP_ALLOWANCE_WINDOWS_MIB
    } else {
        DESKTOP_ALLOWANCE_OTHER_MIB
    }
}

impl Budget {
    /// The budget of this PC. `models_dir` is where models are kept: its drive decides `ssd` (any fast drive when
    /// it is not known or not found in the report).
    pub fn of(hw: &HardwareReport, models_dir: Option<&Path>) -> Budget {
        // The card the AI actually starts on (the first supported one), so the list and a real start judge the same.
        let first = crate::router::router_cards(hw).first().copied().unwrap_or(0) as u32;
        let card = hw
            .gpus
            .iter()
            .find(|g| g.index == first)
            .map(|g| g.vram_mib)
            .unwrap_or_else(|| hw.gpus.iter().map(|g| g.vram_mib).max().unwrap_or(0));
        let vram = card.saturating_sub(desktop_allowance_mib(hw)) * MIB;
        let os = if hw.os.family == crate::hardware::OsFamily::Windows {
            OS_RAM_ALLOWANCE_WINDOWS
        } else {
            OS_RAM_ALLOWANCE_OTHER
        };
        Budget {
            vram,
            ram: hw.ram.total_bytes.saturating_sub(os),
            ssd: models_drive_is_fast(hw, models_dir),
        }
    }
}

/// Whether the drive holding `models_dir` (the longest matching mount) is an SSD; with no folder, or one on a drive
/// the report doesn't list, whether any drive is.
fn models_drive_is_fast(hw: &HardwareReport, models_dir: Option<&Path>) -> bool {
    use crate::hardware::DriveSpeed;
    let fast = |s: DriveSpeed| matches!(s, DriveSpeed::Fastest | DriveSpeed::Fast);
    let dir = models_dir.map(|d| d.to_string_lossy().to_lowercase().replace('\\', "/"));
    let on = dir.as_deref().and_then(|d| {
        hw.drives
            .iter()
            .filter(|drive| {
                let m = drive.mount.to_lowercase().replace('\\', "/");
                !m.is_empty() && d.starts_with(&m)
            })
            .max_by_key(|drive| drive.mount.len())
    });
    match on {
        Some(d) => fast(d.speed),
        None => hw.drives.iter().any(|d| fast(d.speed)),
    }
}

/// Basalt's `--plan-reclaim-mib` for this PC: on each card, count as free everything beyond the desktop allowance
/// (a running model, other programs), so Basalt's plan judges the card's size and not what is free right now.
/// Empty when nothing needs reclaiming.
pub fn plan_reclaim_args(hw: &HardwareReport) -> Vec<String> {
    let allowance = desktop_allowance_mib(hw);
    let parts: Vec<String> = hw
        .gpus
        .iter()
        .filter(|g| g.used_mib > allowance)
        .map(|g| format!("{}:{}", g.index, g.used_mib - allowance))
        .collect();
    if parts.is_empty() {
        Vec::new()
    } else {
        vec!["--plan-reclaim-mib".into(), parts.join(",")]
    }
}

/// A Basalt plan judged for this PC's hardware: Basalt's verdict (made with [`plan_reclaim_args`]) and, when part
/// of the model lives off the card, whether that part is read from the SSD because it is more than the RAM budget
/// holds. The note about other programs is left out: it describes this minute, not the PC.
pub fn fit_for_hardware(plan: &crate::plan::Plan, budget: Budget) -> Fit {
    let mut fit = fit_from_plan(&crate::plan::Plan {
        others_on_card: 0,
        ..plan.clone()
    });
    if fit.badge == FitBadge::RamHelp && !fit.from_ssd {
        let off_card = plan.split.as_ref().map(|s| s.ram_model).unwrap_or(0);
        fit.from_ssd = budget.ssd && off_card as f64 > 0.8 * budget.ram as f64;
    }
    fit
}

/// A dense model uses all of itself for every word, so Basalt keeps it whole on the graphics card: RAM or the SSD
/// can't help it. A size estimate that would lean on them says "too big" instead.
fn dense_rule(model: &CatalogModel, size: u64, vram: u64, fit: Fit) -> Fit {
    if model.kind != crate::catalog::ModelKind::Dense || fit.badge != FitBadge::RamHelp || (size as f64) <= 0.85 * vram as f64 {
        return fit;
    }
    Fit {
        badge: FitBadge::WontRun,
        why: "Too big for this PC: this model has to fit entirely on the graphics card (estimated from the file size).".into(),
        from_ssd: false,
        ..fit
    }
}

/// The best pack of a model for this PC: the largest one that fits the card, else the smallest that runs with RAM help.
pub fn best_pack(model: &CatalogModel, vram: u64, ram: u64, mmap_ok: bool) -> Option<(Pack, Fit)> {
    let scored: Vec<(Pack, Fit)> = model
        .packs
        .iter()
        .map(|p| {
            (
                p.clone(),
                dense_rule(model, p.total_size, vram, estimate_fit_with(p.total_size, vram, ram, mmap_ok)),
            )
        })
        .filter(|(_, f)| f.badge != FitBadge::WontRun)
        .collect();
    let gpu = scored
        .iter()
        .filter(|(_, f)| f.badge == FitBadge::FitsGpu)
        .max_by_key(|(p, _)| p.total_size);
    if let Some(best) = gpu {
        return Some(best.clone());
    }
    scored.into_iter().min_by_key(|(p, _)| p.total_size)
}

/// The VRAM tier (GiB) this PC belongs to: the largest pick tier that is not above its graphics memory.
fn tier_for(vram_bytes: u64, catalog: &[CatalogModel]) -> Option<u32> {
    let gib = ((vram_bytes + 512 * MIB) / (1024 * MIB)) as u32;
    let mut tiers: Vec<u32> = catalog
        .iter()
        .filter(|m| m.source == Source::OnyxPick)
        .filter_map(|m| m.recommended_for_vram_gib)
        .collect();
    tiers.sort_unstable();
    tiers
        .iter()
        .rev()
        .find(|t| **t <= gib)
        .or(tiers.first())
        .copied()
}

/// Basalt's measured answers for downloaded models, so a model is planned once per file, settings and PC
/// (a plan takes seconds, and the list asks for every model).
static MEASURED: std::sync::LazyLock<FitCache> = std::sync::LazyLock::new(FitCache::default);

/// How well a model runs on this PC, judged from its hardware only ([`Budget`]). Downloaded models are checked by
/// Basalt itself (`--gpu-plan` with [`plan_reclaim_args`]); others, or when Basalt can't answer, are estimated from
/// the file size.
pub async fn get_fit(
    model: &CatalogModel,
    local: Option<&LocalModel>,
    hardware: &HardwareReport,
    basalt: Option<(&Path, &[(String, String)])>,
    simple: &SimpleSettings,
    models_dir: Option<&Path>,
) -> Result<Fit> {
    let budget = Budget::of(hardware, models_dir);
    if let (Some(local), Some((dir, env))) = (local, basalt) {
        let ctx = requested_context(simple, model.max_context).min(131_072);
        let kv = kv_for(simple);
        let key = format!(
            "{}|{}|{budget:?}|{kv}|{ctx}",
            local.path.display(),
            local.size
        );
        if let Some(f) = MEASURED.get(&key) {
            return Ok(f);
        }
        if let Some(fit) =
            measure_downloaded(dir, &local.path, kv, ctx, hardware, models_dir, env).await
        {
            MEASURED.put(key, fit.clone());
            return Ok(fit);
        }
    }
    estimate_for(model, budget)
}

/// Basalt's plan for a downloaded file, judged for this PC's hardware ([`plan_reclaim_args`], [`fit_for_hardware`]).
/// None when Basalt can't answer.
#[allow(clippy::too_many_arguments)]
pub async fn measure_downloaded(
    basalt_dir: &Path,
    model_path: &Path,
    kv: &str,
    ctx: u64,
    hardware: &HardwareReport,
    models_dir: Option<&Path>,
    env: &[(String, String)],
) -> Option<Fit> {
    let extra = plan_reclaim_args(hardware);
    let card = crate::autoconfig::first_card(hardware);
    let plan = run_plan_fitting_with(basalt_dir, model_path, kv, ctx, &card, None, &extra, env)
        .await
        .ok()?;
    Some(fit_for_hardware(&plan, Budget::of(hardware, models_dir)))
}

/// The size estimate of a model's best version for this budget.
fn estimate_for(model: &CatalogModel, budget: Budget) -> Result<Fit> {
    if let Some((_, fit)) = best_pack(model, budget.vram, budget.ram, budget.ssd) {
        return Ok(fit);
    }
    let smallest = model
        .packs
        .iter()
        .min_by_key(|p| p.total_size)
        .ok_or_else(|| {
            OnyxError::NotFound(
                "There's no download for this model yet, so we can't tell how it would run.".into(),
            )
        })?;
    Ok(dense_rule(
        model,
        smallest.total_size,
        budget.vram,
        estimate_fit_with(smallest.total_size, budget.vram, budget.ram, budget.ssd),
    ))
}

/// Suggests models for the user's goals, best first.
pub fn recommend(
    goals: &[Goal],
    hw: &HardwareReport,
    catalog: &[CatalogModel],
) -> Vec<Recommendation> {
    let gpu_name = card_name(hw);
    let card = hw.gpus.iter().map(|g| g.vram_mib).max().unwrap_or(0) * MIB;
    let Budget { vram, ram, ssd: mmap_ok } = Budget::of(hw, None);
    let needed: Vec<Ability> = goals.iter().map(|g| g.ability()).collect();
    let tier = tier_for(card, catalog);

    let mut rows: Vec<(u8, u8, u64, Recommendation)> = Vec::new();
    for m in catalog {
        if !needed.iter().all(|a| m.abilities.contains(a)) {
            continue;
        }
        let Some((pack, fit)) = best_pack(m, vram, ram, mmap_ok) else {
            continue;
        };
        let is_pick = m.source == Source::OnyxPick
            && m.recommended_for_vram_gib.is_some()
            && m.recommended_for_vram_gib == tier;
        let how = match fit.badge {
            FitBadge::FitsGpu => format!("fits entirely in your {gpu_name}'s memory"),
            _ => format!("runs well on your {gpu_name} with help from your RAM"),
        };
        let start = if goals.is_empty() {
            "A good all-rounder that"
        } else {
            "Does everything you ticked and"
        };
        let reason = format!("{start} {how}.");
        let rank_fit = if fit.badge == FitBadge::FitsGpu { 0 } else { 1 };
        rows.push((
            if is_pick { 0 } else { 1 },
            rank_fit,
            u64::MAX - m.max_context,
            Recommendation {
                model_id: m.id.clone(),
                pack,
                fit,
                reason,
            },
        ));
    }
    rows.sort_by(|a, b| (a.0, a.1, a.2, &a.3.model_id).cmp(&(b.0, b.1, b.2, &b.3.model_id)));
    rows.into_iter().map(|r| r.3).collect()
}

// ---------- P28: one dot per version ----------

/// One version (pack) of a model with how it would run on this PC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackFit {
    pub file: String,
    pub quant: String,
    pub total_size: u64,
    pub fit: Fit,
    /// The version Onyx Studio would pick for this PC.
    pub recommended: bool,
}

/// Measures a downloaded version with Basalt's memory planner (`plan.rs`). Tests use a fake.
#[async_trait::async_trait]
pub trait PackPlanner: Send + Sync {
    /// The measured fit of the version with this first-part file name, or None when it isn't on this PC
    /// (or Basalt can't answer), in which case the size estimate is used.
    async fn measure(&self, pack: &Pack) -> Option<Fit>;
    /// Anything about the planner's state that changes its answer for this version (for example "downloaded").
    fn state_key(&self, _pack: &Pack) -> String {
        String::new()
    }
    /// Whether this version is on this PC, so Basalt can measure it. A downloaded version is always measured,
    /// however big: Basalt can stream experts from an SSD, and its answer beats any size rule of ours.
    fn is_local(&self, pack: &Pack) -> bool {
        !self.state_key(pack).is_empty()
    }
}

/// Remembers fits so a version is planned once (a plan can take seconds). Key: version, its size and the
/// machine and settings it was planned for.
#[derive(Default)]
pub struct FitCache(std::sync::Mutex<std::collections::HashMap<String, Fit>>);

impl FitCache {
    fn get(&self, key: &str) -> Option<Fit> {
        self.0.lock().ok()?.get(key).cloned()
    }
    fn put(&self, key: String, fit: Fit) {
        if let Ok(mut m) = self.0.lock() {
            m.insert(key, fit);
        }
    }
    /// Forgets everything (after a download finishes or the settings change).
    pub fn clear(&self) {
        if let Ok(mut m) = self.0.lock() {
            m.clear();
        }
    }
}

/// A version so large that even reading it from the drive can't work (more than 25% beyond the card plus all
/// the RAM plus the 64 GiB the drive can stand in for). Used only for versions that aren't downloaded: a
/// downloaded one is always measured by Basalt's memory planner, which knows what SSD streaming can do.
pub fn obviously_too_big(total_size: u64, vram_bytes: u64, ram_bytes: u64) -> bool {
    let limit = (vram_bytes as f64 + ram_bytes as f64 + (64u64 << 30) as f64) * 1.25;
    total_size as f64 > limit
}

/// The fit of every version of `model`: measured when the version is downloaded, else estimated from its size.
/// `settings_key` names the settings the plan was made for (so a change doesn't reuse an old answer).
pub async fn pack_fits(
    model: &CatalogModel,
    hardware: &HardwareReport,
    planner: &dyn PackPlanner,
    cache: &FitCache,
    settings_key: &str,
    models_dir: Option<&Path>,
) -> Vec<PackFit> {
    let Budget { vram, ram, ssd: mmap_ok } = Budget::of(hardware, models_dir);
    let best = best_pack(model, vram, ram, mmap_ok).map(|(p, _)| p.file);
    let mut rows = Vec::new();
    for p in &model.packs {
        let key = format!(
            "{}|{}|{vram}|{ram}|{settings_key}|{}",
            p.file,
            p.total_size,
            planner.state_key(p)
        );
        let fit = match cache.get(&key) {
            Some(f) => f,
            None => {
                let f = if !planner.is_local(p) && obviously_too_big(p.total_size, vram, ram) {
                    Fit {
                        badge: FitBadge::WontRun,
                        estimate: true,
                        why: "Too big for this PC: this size is far larger than your graphics card and RAM together, even with the drive helping.".into(),
                        largest_context: Default::default(),
                        split: None,
                        from_ssd: false,
                    }
                } else {
                    match planner.measure(p).await {
                        Some(f) => {
                            cache.put(key.clone(), f.clone());
                            f
                        }
                        // A downloaded size Basalt couldn't measure just now (it was busy loading a model, say) gets
                        // the estimate, but isn't remembered: the next look measures it.
                        None => dense_rule(model, p.total_size, vram, estimate_fit_with(p.total_size, vram, ram, mmap_ok)),
                    }
                };
                if !planner.is_local(p) {
                    cache.put(key, f.clone());
                }
                f
            }
        };
        rows.push(PackFit {
            file: p.file.clone(),
            quant: p.quant.clone(),
            total_size: p.total_size,
            recommended: best.as_deref() == Some(p.file.as_str()),
            fit,
        });
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{build_catalog, BasaltModel, BuildInput, OnyxCatalog, PackFile};
    use crate::hardware::*;
    use std::collections::HashMap;

    const GIB: u64 = 1024 * 1024 * 1024;

    fn reference_hw() -> HardwareReport {
        HardwareReport {
            os: OsInfo {
                family: OsFamily::Windows,
                name: "Windows".into(),
                version: "11".into(),
                arch: "x64".into(),
            },
            cpu: CpuInfo {
                name: "cpu".into(),
                cores: 8,
                threads: 16,
                avx2: true,
            },
            ram: RamInfo {
                total_bytes: 31 * GIB,
                available_bytes: 13 * GIB,
            },
            gpus: vec![GpuInfo {
                index: 0,
                name: "NVIDIA GeForce RTX 5080".into(),
                vram_mib: 16_303,
                used_mib: 2_227,
                driver: "621.47".into(),
                compute_cap: "12.0".into(),
            }],
            glibc: None,
            drives: vec![DriveInfo {
                mount: "E:\\".into(),
                label: "Data".into(),
                kind: DriveKind::Nvme,
                total_bytes: 2000 * GIB,
                free_bytes: 1600 * GIB,
                speed: DriveSpeed::Fastest,
            }],
            role: Role::Host,
            role_reason: String::new(),
            checks: vec![],
        }
    }

    fn pack(file: &str, size: u64, quant: &str) -> Pack {
        Pack {
            file: file.into(),
            total_size: size,
            quant: quant.into(),
            parts: vec![PackFile {
                name: file.into(),
                size,
                sha256: "a".repeat(64),
            }],
        }
    }

    fn catalog() -> Vec<CatalogModel> {
        let basalt: Vec<BasaltModel> = serde_json::from_value(
            serde_json::from_str::<serde_json::Value>(crate::catalog::EMBEDDED_BASALT_MODELS)
                .unwrap()["models"]
                .clone(),
        )
        .unwrap();
        let onyx: OnyxCatalog = serde_json::from_str(crate::catalog::EMBEDDED_CATALOG).unwrap();
        let mut cat = build_catalog(&BuildInput {
            basalt,
            onyx,
            listings: HashMap::new(),
            ..Default::default()
        });
        let sizes = [
            ("Qwen4-35B-A3B", 34_384_266_513u64),
            ("Gemma-4-12B", 14_400_000_000),
            ("Gemma-4-26B-A4B", 30_000_000_000),
            ("Qwen3.6-35B-A3B", 36_000_000_000),
            ("Qwen3.8-27B", 28_000_000_000),
            ("ERNIE-5.5-Flash", 900_000_000_000),
        ];
        for m in cat.iter_mut() {
            if let Some((_, s)) = sizes.iter().find(|(id, _)| *id == m.id) {
                m.packs = vec![pack(&format!("{}.basalt", m.id), *s, "Q")];
            } else {
                m.packs.clear();
            }
        }
        cat
    }

    #[test]
    fn p27_without_goals_the_pc_check_alone_picks_the_model() {
        let recs = recommend(&[], &reference_hw(), &catalog());
        assert_eq!(recs[0].model_id, "Qwen4-35B-A3B");
        assert_eq!(
            recs[0].reason,
            "A good all-rounder that runs well on your RTX 5080 with help from your RAM."
        );
        // the same first pick as when the user used to tick "chat"
        let chat = recommend(&[Goal::Chat], &reference_hw(), &catalog());
        assert_eq!(recs[0].model_id, chat[0].model_id);
        assert!(recs.len() >= chat.len());
    }

    #[test]
    fn sixteen_gb_picks_qwen4_first() {
        // A quiet desktop (nothing else on the card) for the estimates.
        let mut hw = reference_hw();
        hw.gpus[0].used_mib = 0;
        let recs = recommend(&[Goal::Chat], &hw, &catalog());
        assert_eq!(recs[0].model_id, "Qwen4-35B-A3B");
        assert_eq!(recs[0].fit.badge, FitBadge::RamHelp);
        assert_eq!(
            recs[0].reason,
            "Does everything you ticked and runs well on your RTX 5080 with help from your RAM."
        );
        // Far too big: dropped.
        assert!(recs.iter().all(|r| r.model_id != "ERNIE-5.5-Flash"));
        // 0.9.1: the 14.4 GB Gemma is dense, so it has to fit the 16 GB card less the desktop's allowance whole: it
        // doesn't, and RAM can't help it, so it isn't offered. The same however much other programs hold this minute.
        assert!(recs.iter().all(|r| r.model_id != "Gemma-4-12B"));
        hw.gpus[0].used_mib = 3_700;
        let busy = recommend(&[Goal::Chat], &hw, &catalog());
        assert_eq!(busy, recs);
        // A version that clearly fits the card says so, and comes right after the pick.
        let mut cat = catalog();
        cat.iter_mut().find(|m| m.id == "Gemma-4-12B").unwrap().packs = vec![pack("g.basalt", 9 * GIB, "Q4")];
        let recs = recommend(&[Goal::Chat], &hw, &cat);
        assert_eq!(recs[1].model_id, "Gemma-4-12B");
        assert_eq!(recs[1].fit.badge, FitBadge::FitsGpu);
        assert!(recs[1].reason.contains("fits entirely"));
    }

    #[test]
    fn video_only_recommends_video_models() {
        let cat = catalog();
        let recs = recommend(&[Goal::Video], &reference_hw(), &cat);
        assert!(!recs.is_empty());
        for r in &recs {
            let m = cat.iter().find(|m| m.id == r.model_id).unwrap();
            assert!(
                m.abilities.contains(&Ability::Video),
                "{} lacks video",
                m.id
            );
        }
        assert!(recs.iter().all(|r| r.model_id != "Gemma-4-12B"));
        assert_eq!(recs[0].model_id, "Qwen4-35B-A3B");
    }

    #[test]
    fn every_goal_must_be_covered() {
        let cat = catalog();
        let recs = recommend(
            &[Goal::Pictures, Goal::LongDocuments],
            &reference_hw(),
            &cat,
        );
        for r in &recs {
            let m = cat.iter().find(|m| m.id == r.model_id).unwrap();
            assert!(
                m.abilities.contains(&Ability::Pictures)
                    && m.abilities.contains(&Ability::LongDocuments)
            );
        }
        assert!(!recs.is_empty());
    }

    #[test]
    fn a_small_card_gets_a_smaller_pick_and_wont_run_is_dropped() {
        let mut hw = reference_hw();
        hw.gpus[0].vram_mib = 8 * 1024;
        hw.ram.available_bytes = 4 * GIB;
        hw.drives[0].speed = DriveSpeed::Slow;
        let recs = recommend(&[Goal::Chat], &hw, &catalog());
        assert!(recs.iter().all(|r| r.fit.badge != FitBadge::WontRun));
        assert!(recs.iter().all(|r| r.model_id != "Qwen4-35B-A3B"));
    }

    #[tokio::test]
    async fn get_fit_estimates_when_not_downloaded() {
        let cat = catalog();
        let q = cat.iter().find(|m| m.id == "Qwen4-35B-A3B").unwrap();
        let fit = get_fit(q, None, &reference_hw(), None, &SimpleSettings::default(), None)
            .await
            .unwrap();
        assert_eq!((fit.badge, fit.estimate), (FitBadge::RamHelp, true));
        let mut g = cat.iter().find(|m| m.id == "Gemma-4-12B").unwrap().clone();
        g.packs = vec![pack("g.basalt", 9 * GIB, "Q4")];
        assert_eq!(
            get_fit(&g, None, &reference_hw(), None, &SimpleSettings::default(), None)
                .await
                .unwrap()
                .badge,
            FitBadge::FitsGpu
        );
        let e = cat.iter().find(|m| m.id == "ERNIE-5.5-Flash").unwrap();
        assert_eq!(
            get_fit(e, None, &reference_hw(), None, &SimpleSettings::default(), None)
                .await
                .unwrap()
                .badge,
            FitBadge::WontRun
        );
        let none = cat.iter().find(|m| m.id == "Hy4-flash").unwrap();
        assert!(get_fit(
            none,
            None,
            &reference_hw(),
            None,
            &SimpleSettings::default(),
            None
        )
        .await
        .is_err());
    }

    #[test]
    fn picks_the_largest_pack_that_fits_the_card() {
        let mut m = catalog()
            .into_iter()
            .find(|m| m.id == "Qwen4-35B-A3B")
            .unwrap();
        m.packs = vec![
            pack("a.basalt", 34_384_266_513, "NVFP4"),
            pack("b.basalt", 12_000_000_000, "Q4"),
            pack("c.basalt", 14_000_000_000, "Q5"),
        ];
        let (p, f) = best_pack(&m, 16_303 * MIB, 13 * GIB, true).unwrap();
        assert_eq!(p.file, "c.basalt");
        assert_eq!(f.badge, FitBadge::FitsGpu);
        m.packs.remove(1);
        m.packs.remove(1);
        let (p, _) = best_pack(&m, 16_303 * MIB, 13 * GIB, true).unwrap();
        assert_eq!(p.file, "a.basalt");
    }

    #[test]
    fn a_dense_model_bigger_than_the_card_is_too_big_not_ram_help() {
        let mut m = catalog()
            .into_iter()
            .find(|m| m.id == "Qwen4-35B-A3B")
            .unwrap();
        m.packs = vec![pack("d.basalt", 15_400_000_000, "BF16")];
        let card = 14_800 * MIB;
        m.kind = crate::catalog::ModelKind::Moe;
        assert_eq!(best_pack(&m, card, 27 * GIB, true).unwrap().1.badge, FitBadge::RamHelp);
        m.kind = crate::catalog::ModelKind::Dense;
        assert!(best_pack(&m, card, 27 * GIB, true).is_none(), "a dense model can't lean on RAM");
        m.packs = vec![pack("s.basalt", 8_000_000_000, "Q8")];
        assert_eq!(best_pack(&m, card, 27 * GIB, true).unwrap().1.badge, FitBadge::FitsGpu);
    }

    /// The same PC at three moments: a quiet desktop, a running 10 GB model with a browser open, and almost no RAM
    /// free. Only free memory differs.
    fn same_pc_three_moments() -> Vec<HardwareReport> {
        let quiet = {
            let mut h = reference_hw();
            h.gpus[0].used_mib = 400;
            h.ram.available_bytes = 27 * GIB;
            h
        };
        let busy = {
            let mut h = reference_hw();
            h.gpus[0].used_mib = 12_900;
            h.ram.available_bytes = 3 * GIB;
            h
        };
        let full = {
            let mut h = reference_hw();
            h.gpus[0].used_mib = 16_000;
            h.ram.available_bytes = 0;
            h
        };
        vec![quiet, busy, full]
    }

    #[tokio::test]
    async fn the_verdict_depends_on_the_hardware_not_on_free_memory() {
        let cat = catalog();
        for m in cat.iter().filter(|m| !m.packs.is_empty()) {
            let mut answers = Vec::new();
            for hw in same_pc_three_moments() {
                answers.push(
                    get_fit(m, None, &hw, None, &SimpleSettings::default(), None)
                        .await
                        .unwrap(),
                );
                assert_eq!(Budget::of(&hw, None), Budget::of(&reference_hw(), None));
            }
            assert!(answers.windows(2).all(|w| w[0] == w[1]), "{}: {answers:?}", m.id);
        }
        let moments = same_pc_three_moments();
        assert_eq!(recommend(&[], &moments[0], &cat), recommend(&[], &moments[1], &cat));
        assert_eq!(recommend(&[], &moments[1], &cat), recommend(&[], &moments[2], &cat));
        let m = cat.iter().find(|m| m.id == "Qwen4-35B-A3B").unwrap();
        let p = FakePlanner(Default::default());
        let a = pack_fits(m, &moments[0], &p, &FitCache::default(), "k", None).await;
        let b = pack_fits(m, &moments[1], &p, &FitCache::default(), "k", None).await;
        assert_eq!(a, b);
    }

    #[test]
    fn the_budget_is_the_card_and_ram_less_fixed_allowances() {
        let hw = reference_hw();
        let b = Budget::of(&hw, None);
        assert_eq!(b.vram, (16_303 - DESKTOP_ALLOWANCE_WINDOWS_MIB) * MIB);
        assert_eq!(b.ram, 31 * GIB - OS_RAM_ALLOWANCE_WINDOWS);
        assert!(b.ssd);
        let mut linux = hw.clone();
        linux.os.family = OsFamily::Linux;
        assert_eq!(Budget::of(&linux, None).vram, (16_303 - DESKTOP_ALLOWANCE_OTHER_MIB) * MIB);
        // The models drive decides whether experts can be read from disk.
        let mut two = hw.clone();
        two.drives.push(DriveInfo {
            mount: "D:\\".into(),
            label: "Old".into(),
            kind: DriveKind::Hdd,
            total_bytes: 4000 * GIB,
            free_bytes: 3000 * GIB,
            speed: DriveSpeed::Slow,
        });
        assert!(!Budget::of(&two, Some(Path::new("D:\\models"))).ssd);
        assert!(Budget::of(&two, Some(Path::new("e:\\LocalAI\\models"))).ssd);
        assert!(Budget::of(&two, Some(Path::new("/elsewhere"))).ssd);
    }

    #[test]
    fn basalt_is_told_to_count_everything_past_the_desktop_as_free() {
        let mut hw = reference_hw();
        hw.gpus[0].used_mib = 12_000;
        assert_eq!(plan_reclaim_args(&hw), vec!["--plan-reclaim-mib".to_string(), format!("0:{}", 12_000 - DESKTOP_ALLOWANCE_WINDOWS_MIB)]);
        hw.gpus[0].used_mib = 900;
        assert!(plan_reclaim_args(&hw).is_empty());
    }

    #[test]
    fn a_measured_plan_is_judged_for_the_hardware_without_the_other_programs_note() {
        use crate::plan::{MemorySplit, Plan, Verdict};
        let budget = Budget::of(&reference_hw(), None);
        let plan = |verdict, ram_model: u64, mmap| Plan {
            verdict,
            why: String::new(),
            kv: "int8".into(),
            context: 131_072,
            largest_context: Default::default(),
            host_total: 0,
            host_available: 0,
            warning: String::new(),
            others_on_card: 8 * GIB,
            split: Some(MemorySplit::new(14 * GIB, ram_model, GIB, 0)),
            mmap_experts: mmap,
            arch: String::new(),
        };
        let f = fit_for_hardware(&plan(Verdict::No, 0, false), budget);
        assert_eq!(f.badge, FitBadge::WontRun);
        assert!(!f.why.contains("Other programs"), "{}", f.why);
        let ram = fit_for_hardware(&plan(Verdict::Ram, 18 * GIB, false), budget);
        assert_eq!((ram.badge, ram.from_ssd), (FitBadge::RamHelp, false));
        let big = fit_for_hardware(&plan(Verdict::Ram, 60 * GIB, false), budget);
        assert_eq!((big.badge, big.from_ssd), (FitBadge::RamHelp, true));
        let mapped = fit_for_hardware(&plan(Verdict::Ram, 5 * GIB, true), budget);
        assert!(mapped.from_ssd);
    }

    struct FakePlanner(std::sync::atomic::AtomicUsize);
    #[async_trait::async_trait]
    impl PackPlanner for FakePlanner {
        async fn measure(&self, pack: &Pack) -> Option<Fit> {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            (pack.quant == "MEASURED").then(|| Fit {
                badge: FitBadge::RamHelp,
                estimate: false,
                why: "measured".into(),
                largest_context: Default::default(),
                split: None,
                from_ssd: false,
            })
        }
    }

    #[tokio::test]
    async fn every_version_gets_a_dot_a_recommendation_and_is_planned_once() {
        let mut m = catalog()
            .into_iter()
            .find(|m| m.id == "Qwen4-35B-A3B")
            .unwrap();
        m.packs = vec![
            pack("small.basalt", 8 * GIB, "Q2"),
            pack("mid.basalt", 20 * GIB, "MEASURED"),
            pack("huge.basalt", 400 * GIB, "BF16"),
        ];
        let planner = FakePlanner(Default::default());
        let cache = FitCache::default();
        let rows = pack_fits(&m, &reference_hw(), &planner, &cache, "k", None).await;
        let badges: Vec<_> = rows.iter().map(|r| r.fit.badge).collect();
        assert_eq!(
            badges,
            vec![FitBadge::FitsGpu, FitBadge::RamHelp, FitBadge::WontRun]
        );
        assert!(
            !rows[1].fit.estimate,
            "the downloaded one is measured, not estimated"
        );
        assert_eq!(rows.iter().filter(|r| r.recommended).count(), 1);
        assert!(
            rows[0].recommended,
            "the largest version that fits the card is recommended"
        );
        let again = pack_fits(&m, &reference_hw(), &planner, &cache, "k", None).await;
        assert_eq!(rows, again);
        assert_eq!(
            planner.0.load(std::sync::atomic::Ordering::SeqCst),
            2,
            "cached: planned once each, and the huge one is never planned"
        );
        pack_fits(&m, &reference_hw(), &planner, &cache, "other settings", None).await;
        assert_eq!(planner.0.load(std::sync::atomic::Ordering::SeqCst), 4);
        assert!(rows[2].fit.why.starts_with("Too big for this PC"));
        assert!(obviously_too_big(510 * GIB, 16 * GIB, 31 * GIB));
        assert!(!obviously_too_big(100 * GIB, 16 * GIB, 31 * GIB));
    }

    /// Says every version is downloaded, and Basalt (SSD streaming) says the huge one runs.
    struct LocalPlanner(std::sync::atomic::AtomicUsize);
    #[async_trait::async_trait]
    impl PackPlanner for LocalPlanner {
        async fn measure(&self, _pack: &Pack) -> Option<Fit> {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Some(Fit {
                badge: FitBadge::RamHelp,
                estimate: false,
                why: "measured: experts stream from the SSD".into(),
                largest_context: Default::default(),
                split: None,
                from_ssd: false,
            })
        }
        fn state_key(&self, _pack: &Pack) -> String {
            "downloaded".into()
        }
    }

    #[tokio::test]
    async fn a_downloaded_huge_version_is_still_measured_by_basalt() {
        let mut m = catalog()
            .into_iter()
            .find(|m| m.id == "Qwen4-35B-A3B")
            .unwrap();
        m.packs = vec![pack("deepseek-iq1.basalt", 260 * GIB, "IQ1_M")];
        assert!(obviously_too_big(260 * GIB, 16 * GIB, 31 * GIB));
        let planner = LocalPlanner(Default::default());
        let rows = pack_fits(&m, &reference_hw(), &planner, &FitCache::default(), "k", None).await;
        assert_eq!(planner.0.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(rows[0].fit.badge, FitBadge::RamHelp, "Basalt's answer wins over the size rule");
        assert!(!rows[0].fit.estimate);
    }
}
