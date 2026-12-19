//! P7: which models suit this PC and what the user wants to do.

use crate::autoconfig::{kv_for, requested_context, SimpleSettings};
use crate::catalog::{Ability, CatalogModel, Pack, Source};
use crate::download::LocalModel;
use crate::error::{OnyxError, Result};
use crate::hardware::HardwareReport;
use crate::plan::{estimate_fit_with, fit_from_plan, run_plan_fitting, Fit, FitBadge};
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

/// The graphics memory (bytes) and the RAM available (bytes) of the best card, and its short name.
fn machine(hw: &HardwareReport) -> (u64, u64, String) {
    let gpu = hw.gpus.iter().max_by_key(|g| g.vram_mib);
    let vram = gpu.map(|g| g.vram_mib * MIB).unwrap_or(0);
    let name = gpu
        .map(|g| g.name.replace("NVIDIA GeForce ", "").replace("NVIDIA ", ""))
        .unwrap_or_else(|| "graphics card".into());
    (vram, hw.ram.available_bytes, name)
}

/// Graphics memory to estimate with: the card less what other programs hold right now (the desktop with several
/// screens, browsers and overlays held 3.6 GB on one 16 GB PC, enough to stop a 14 GB model fitting). At most 4 GiB
/// is taken off, so a model that is already loaded doesn't make every other one look too big.
fn estimate_vram(hw: &HardwareReport) -> u64 {
    let gpu = hw.gpus.iter().max_by_key(|g| g.vram_mib);
    gpu.map(|g| g.vram_mib.saturating_sub(g.used_mib.min(4096)) * MIB)
        .unwrap_or(0)
}

/// Whether the models drive (the fastest one the report found) can be read from directly.
fn has_fast_drive(hw: &HardwareReport) -> bool {
    use crate::hardware::DriveSpeed;
    hw.drives
        .iter()
        .any(|d| matches!(d.speed, DriveSpeed::Fastest | DriveSpeed::Fast))
}

/// The best pack of a model for this PC: the largest one that fits the card, else the smallest that runs with RAM help.
pub fn best_pack(model: &CatalogModel, vram: u64, ram: u64, mmap_ok: bool) -> Option<(Pack, Fit)> {
    let scored: Vec<(Pack, Fit)> = model
        .packs
        .iter()
        .map(|p| {
            (
                p.clone(),
                estimate_fit_with(p.total_size, vram, ram, mmap_ok),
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

/// How well a model runs on this PC. Downloaded models are checked by Basalt itself (`--gpu-plan`);
/// others, or when Basalt can't answer, are estimated from the file size.
pub async fn get_fit(
    model: &CatalogModel,
    local: Option<&LocalModel>,
    hardware: &HardwareReport,
    basalt: Option<(&Path, &[(String, String)])>,
    simple: &SimpleSettings,
) -> Result<Fit> {
    if let (Some(local), Some((dir, env))) = (local, basalt) {
        let ctx = requested_context(simple, model.max_context).min(131_072);
        if let Ok(plan) = run_plan_fitting(dir, &local.path, kv_for(simple), ctx, "0", None, env).await
        {
            return Ok(fit_from_plan(&plan));
        }
    }
    let (_, ram, _) = machine(hardware);
    let vram = estimate_vram(hardware);
    let mmap_ok = has_fast_drive(hardware);
    if let Some((_, fit)) = best_pack(model, vram, ram, mmap_ok) {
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
    Ok(estimate_fit_with(smallest.total_size, vram, ram, mmap_ok))
}

/// Suggests models for the user's goals, best first.
pub fn recommend(
    goals: &[Goal],
    hw: &HardwareReport,
    catalog: &[CatalogModel],
) -> Vec<Recommendation> {
    let (card, ram, gpu_name) = machine(hw);
    let vram = estimate_vram(hw);
    let mmap_ok = has_fast_drive(hw);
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
) -> Vec<PackFit> {
    let (_, ram, _) = machine(hardware);
    let vram = estimate_vram(hardware);
    let mmap_ok = has_fast_drive(hardware);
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
                        why: "Too big for this PC: this version is far larger than your graphics card and RAM together, even with the drive helping.".into(),
                        largest_context: Default::default(),
                        split: None,
                    }
                } else {
                    match planner.measure(p).await {
                        Some(f) => f,
                        None => estimate_fit_with(p.total_size, vram, ram, mmap_ok),
                    }
                };
                cache.put(key, f.clone());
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
        // A model that fits the card entirely comes right after the pick.
        assert_eq!(recs[1].model_id, "Gemma-4-12B");
        assert_eq!(recs[1].fit.badge, FitBadge::FitsGpu);
        assert!(recs[1].reason.contains("fits entirely"));
        // Far too big: dropped.
        assert!(recs.iter().all(|r| r.model_id != "ERNIE-5.5-Flash"));
        // The real PC: 3.6 GB held by the desktop and apps, and the 14.4 GB Gemma no longer "fits entirely".
        hw.gpus[0].used_mib = 3_700;
        let busy = recommend(&[Goal::Chat], &hw, &catalog());
        let g = busy.iter().find(|r| r.model_id == "Gemma-4-12B");
        assert!(g.is_none_or(|g| g.fit.badge != FitBadge::FitsGpu), "{g:?}");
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
        let fit = get_fit(q, None, &reference_hw(), None, &SimpleSettings::default())
            .await
            .unwrap();
        assert_eq!((fit.badge, fit.estimate), (FitBadge::RamHelp, true));
        let g = cat.iter().find(|m| m.id == "Gemma-4-12B").unwrap();
        let mut quiet = reference_hw();
        quiet.gpus[0].used_mib = 0;
        assert_eq!(
            get_fit(g, None, &quiet, None, &SimpleSettings::default())
                .await
                .unwrap()
                .badge,
            FitBadge::FitsGpu
        );
        let e = cat.iter().find(|m| m.id == "ERNIE-5.5-Flash").unwrap();
        assert_eq!(
            get_fit(e, None, &reference_hw(), None, &SimpleSettings::default())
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
            &SimpleSettings::default()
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
        let rows = pack_fits(&m, &reference_hw(), &planner, &cache, "k").await;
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
        let again = pack_fits(&m, &reference_hw(), &planner, &cache, "k").await;
        assert_eq!(rows, again);
        assert_eq!(
            planner.0.load(std::sync::atomic::Ordering::SeqCst),
            2,
            "cached: planned once each, and the huge one is never planned"
        );
        pack_fits(&m, &reference_hw(), &planner, &cache, "other settings").await;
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
        let rows = pack_fits(&m, &reference_hw(), &planner, &FitCache::default(), "k").await;
        assert_eq!(planner.0.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(rows[0].fit.badge, FitBadge::RamHelp, "Basalt's answer wins over the size rule");
        assert!(!rows[0].fit.estimate);
    }
}
