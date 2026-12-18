//! P7: which models suit this PC and what the user wants to do.

use crate::autoconfig::{kv_for, requested_context, SimpleSettings};
use crate::catalog::{Ability, CatalogModel, Pack, Source};
use crate::download::LocalModel;
use crate::error::{OnyxError, Result};
use crate::hardware::HardwareReport;
use crate::plan::{estimate_fit_with, fit_from_plan, run_plan_auto, Fit, FitBadge};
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
        if let Ok(plan) = run_plan_auto(dir, &local.path, kv_for(simple), ctx, "0", None, env).await
        {
            return Ok(fit_from_plan(&plan));
        }
    }
    let (vram, ram, _) = machine(hardware);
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
    let (vram, ram, gpu_name) = machine(hw);
    let mmap_ok = has_fast_drive(hw);
    let needed: Vec<Ability> = goals.iter().map(|g| g.ability()).collect();
    let tier = tier_for(vram, catalog);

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
        let recs = recommend(&[Goal::Chat], &reference_hw(), &catalog());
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
        assert_eq!(
            get_fit(g, None, &reference_hw(), None, &SimpleSettings::default())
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
}
