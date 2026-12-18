use super::*;
use crate::hardware::*;
use crate::plan::{parse_plan, FitBadge};
use crate::power::{IdleMode, PowerSettings};

const GIB: u64 = 1024 * 1024 * 1024;
const PLAN: &str = include_str!("../../../../docs/reference/fixtures/basalt-plan.json");

fn input(id: &str, badge: FitBadge, held_bytes: u64) -> RouterInput {
    RouterInput {
        id: id.into(),
        name: id.to_uppercase(),
        alias: crate::autoconfig::short_alias(id),
        badge,
        held_bytes,
    }
}

fn hw(cards: usize, os: OsFamily) -> HardwareReport {
    HardwareReport {
        os: OsInfo {
            family: os,
            name: "x".into(),
            version: "1".into(),
            arch: "x64".into(),
        },
        cpu: CpuInfo {
            name: "cpu".into(),
            cores: 8,
            threads: 16,
            avx2: true,
        },
        ram: RamInfo {
            total_bytes: 64 * GIB,
            available_bytes: 40 * GIB,
        },
        gpus: (0..cards)
            .map(|i| GpuInfo {
                index: i as u32,
                name: "NVIDIA GeForce RTX 5080".into(),
                vram_mib: 16_303,
                used_mib: 100,
                driver: "621.47".into(),
                compute_cap: "12.0".into(),
            })
            .collect(),
        glibc: None,
        drives: vec![],
        role: Role::Host,
        role_reason: String::new(),
        checks: vec![],
    }
}

fn cfg_model(id: &str) -> ConfigModel {
    ConfigModel {
        path: format!("/models/{id}/{id}.basalt"),
        id: id.into(),
        max_context: 262_144,
        reads_images: false,
    }
}

fn always() -> PowerSettings {
    PowerSettings {
        idle_mode: IdleMode::Always,
        ..PowerSettings::default()
    }
}

#[test]
fn p39_one_card_keeps_one_model_ready_and_says_which_one_sleeps() {
    let plan = plan_router(
        &[
            input("qwen4-35b", FitBadge::FitsGpu, 20 * GIB),
            input("gemma-4-12b", FitBadge::FitsGpu, 8 * GIB),
        ],
        1,
        false,
        32 * GIB,
    );
    assert!(!plan.fits_together);
    assert_eq!(plan.ready.len(), 1);
    assert_eq!(plan.ready[0].id, "qwen4-35b");
    assert_eq!(plan.sleeping.len(), 1);
    assert_eq!(plan.sleeping[0].id, "gemma-4-12b");
    assert!(
        !plan.sleeping[0].parked_in_ram,
        "RAM parking is a Linux-only Basalt feature"
    );
    assert_eq!(plan.max_loaded, 1);
    assert!(
        plan.message.contains("GEMMA-4-12B sleeps"),
        "{}",
        plan.message
    );
    assert!(plan.message.contains("never share a graphics card"));
}

#[test]
fn p39_two_cards_fit_two_models_together_each_on_its_own_card() {
    let plan = plan_router(
        &[
            input("a", FitBadge::FitsGpu, GIB),
            input("b", FitBadge::RamHelp, GIB),
        ],
        2,
        false,
        8 * GIB,
    );
    assert!(plan.fits_together);
    assert_eq!(plan.max_loaded, 2);
    assert_eq!(plan.ready.iter().map(|m| m.gpu).collect::<Vec<_>>(), [0, 1]);
    assert!(plan.message.starts_with("All 2 fit together"));
}

#[test]
fn p39_a_model_that_cannot_run_is_left_out_and_sleepers_wait_in_ram_on_linux_when_they_fit() {
    let plan = plan_router(
        &[
            input("a", FitBadge::FitsGpu, GIB),
            input("huge", FitBadge::WontRun, 400 * GIB),
            input("b", FitBadge::FitsGpu, 10 * GIB),
            input("c", FitBadge::FitsGpu, 30 * GIB),
        ],
        1,
        true,
        40 * GIB,
    );
    let huge = plan.sleeping.iter().find(|s| s.id == "huge").unwrap();
    assert!(!huge.can_run && huge.why.contains("too big"));
    let b = plan.sleeping.iter().find(|s| s.id == "b").unwrap();
    assert!(b.can_run && b.parked_in_ram);
    // Basalt parks only while 8 GiB of RAM stays free: b (10 of 40) is parked, then c (30 of the 30 left) is not.
    let c = plan.sleeping.iter().find(|s| s.id == "c").unwrap();
    assert!(!c.parked_in_ram);
    assert_eq!(plan.park_mib, 10 * 1024);
    assert_eq!(
        plan.config_order()
            .iter()
            .map(|(id, _)| *id)
            .collect::<Vec<_>>(),
        ["a", "b", "c"]
    );
}

#[test]
fn p39_same_short_names_get_unique_aliases() {
    let a = unique_aliases(&[
        "qwen4".into(),
        "gemma-4".into(),
        "qwen4".into(),
        "qwen4".into(),
    ]);
    assert_eq!(a, ["qwen4", "gemma-4", "qwen4-2", "qwen4-3"]);
}

#[test]
fn p39_the_choice_is_checked_and_defaults_to_one_model() {
    let dir = tempfile::tempdir().unwrap();
    let s = load_router(dir.path());
    assert!(!s.enabled && s.models.is_empty() && s.plan.is_none());
    let one = RouterSettings {
        enabled: true,
        models: vec!["a".into()],
        plan: None,
    };
    assert!(save_router(dir.path(), &one).is_err());
    let twice = RouterSettings {
        enabled: true,
        models: vec!["a".into(), "a".into()],
        plan: None,
    };
    assert!(save_router(dir.path(), &twice).is_err());
    let many = RouterSettings {
        enabled: false,
        models: (0..7).map(|i| i.to_string()).collect(),
        plan: None,
    };
    assert!(save_router(dir.path(), &many).is_err());
    let ok = RouterSettings {
        enabled: true,
        models: vec!["a".into(), "b".into()],
        plan: None,
    };
    save_router(dir.path(), &ok).unwrap();
    assert_eq!(load_router(dir.path()), ok);
    // Remembering the planner's verdict keeps the choice.
    let verdict = plan_router(
        &[
            input("a", FitBadge::FitsGpu, 1),
            input("b", FitBadge::FitsGpu, 1),
        ],
        2,
        false,
        1,
    );
    remember_plan(dir.path(), &verdict).unwrap();
    let back = load_router(dir.path());
    assert!(back.enabled && back.plan == Some(verdict));
}

#[test]
fn p39_the_router_config_is_written_with_the_documented_keys_and_checked_against_the_plan() {
    let members: Vec<(ConfigModel, Plan, usize)> = vec![
        (cfg_model("Qwen4-35B-A3B"), parse_plan(PLAN).unwrap(), 0),
        (cfg_model("Gemma-4-12B"), parse_plan(PLAN).unwrap(), 1),
    ];
    let inputs = [
        input("Qwen4-35B-A3B", FitBadge::FitsGpu, GIB),
        input("Gemma-4-12B", FitBadge::FitsGpu, GIB),
    ];
    let plan = plan_router(&inputs, 2, false, GIB);
    let hardware = hw(2, OsFamily::Windows);
    let cfg = build_router_config(
        &members,
        &plan,
        &hardware,
        &Settings::default(),
        &always(),
        &ServerContext::default(),
    )
    .unwrap();
    assert_eq!(cfg["version"], 2);
    let models = cfg["models"].as_array().unwrap();
    assert_eq!(models.len(), 2);
    assert_eq!(models[0]["alias"], "qwen4");
    assert_eq!(models[1]["alias"], "gemma-4");
    assert_eq!(
        (models[0]["gpu"].as_str(), models[1]["gpu"].as_str()),
        (Some("0"), Some("1"))
    );
    assert_eq!(cfg["server"]["max-loaded-models"], 2);
    // Every key written is one Basalt's schema knows.
    let (mk, sk) = (
        crate::autoconfig::model_keys(),
        crate::autoconfig::server_keys(),
    );
    for m in models {
        for k in m.as_object().unwrap().keys() {
            assert!(mk.contains(k), "{k}");
        }
    }
    for k in cfg["server"].as_object().unwrap().keys() {
        assert!(sk.contains(k), "{k}");
    }

    // The planner refuses a config that does not match its verdict.
    let mut shared = cfg.clone();
    shared["models"][1]["gpu"] = json!("0");
    assert!(
        validate_router_config(&shared, &plan, 2).is_err(),
        "two loaded models on one card"
    );
    let mut too_many = cfg.clone();
    too_many["server"]["max-loaded-models"] = json!(3);
    assert!(validate_router_config(&too_many, &plan, 2).is_err());
    let mut same_name = cfg.clone();
    same_name["models"][1]["alias"] = json!("qwen4");
    assert!(validate_router_config(&same_name, &plan, 2).is_err());
    let mut no_limit = cfg.clone();
    no_limit["server"]
        .as_object_mut()
        .unwrap()
        .remove("max-loaded-models");
    assert!(
        validate_router_config(&no_limit, &plan, 2).is_err(),
        "two ready models need max-loaded-models 2"
    );
    assert!(
        validate_router_config(&cfg, &plan, 1).is_err(),
        "only one card here"
    );

    // One card: the second model is in the config but sleeps, and the default of one loaded model is kept.
    let one_card = plan_router(&inputs, 1, false, GIB);
    let members: Vec<_> = one_card
        .config_order()
        .iter()
        .map(|(id, gpu)| (cfg_model(id), parse_plan(PLAN).unwrap(), *gpu))
        .collect();
    let cfg1 = build_router_config(
        &members,
        &one_card,
        &hw(1, OsFamily::Windows),
        &Settings::default(),
        &always(),
        &ServerContext::default(),
    )
    .unwrap();
    assert_eq!(cfg1["models"].as_array().unwrap().len(), 2);
    assert!(cfg1["server"].get("max-loaded-models").is_none());
    assert!(cfg1["server"].get("model-cache-mib").is_none());

    // Linux with RAM to spare writes the parking amount.
    let linux = plan_router(&inputs, 1, true, 64 * GIB);
    let members: Vec<_> = linux
        .config_order()
        .iter()
        .map(|(id, gpu)| (cfg_model(id), parse_plan(PLAN).unwrap(), *gpu))
        .collect();
    let cfg_l = build_router_config(
        &members,
        &linux,
        &hw(1, OsFamily::Linux),
        &Settings::default(),
        &always(),
        &ServerContext::default(),
    )
    .unwrap();
    assert_eq!(cfg_l["server"]["model-cache-mib"], 1024);
}

#[cfg(unix)]
#[tokio::test]
async fn p39_the_memory_planner_is_asked_for_each_model_and_the_config_follows_its_answer() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let basalt = dir.path().join("basalt");
    std::fs::create_dir_all(basalt.join("bin")).unwrap();
    let plan_file = dir.path().join("plan.json");
    std::fs::write(&plan_file, PLAN).unwrap();
    let exe = basalt.join("bin").join(crate::release::basalt_exe());
    std::fs::write(&exe, format!("#!/bin/sh\ncat '{}'\n", plan_file.display())).unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    let hardware = hw(1, OsFamily::Windows);
    let settings = Settings::default();
    let power = always();
    let server = ServerContext::default();
    let primary = cfg_model("Qwen4-35B-A3B");
    let req = ConfigRequest {
        basalt_dir: &basalt,
        env: &[],
        model: &primary,
        hardware: &hardware,
        settings: &settings,
        power: &power,
        server: &server,
    };
    let (cfg, fit, verdict) = generate_router_config(
        &req,
        "Qwen4",
        &[(cfg_model("Gemma-4-12B"), "Gemma 4".into())],
    )
    .await
    .unwrap();
    assert_eq!(verdict.ready.len(), 1, "one card, one ready model");
    assert_eq!(verdict.sleeping[0].name, "Gemma 4");
    assert_eq!(cfg["models"].as_array().unwrap().len(), 2);
    assert!(fit.badge != FitBadge::WontRun);
    assert!(verdict.message.contains("Gemma 4 sleeps"));
}

#[test]
fn ready_models_go_only_on_cards_basalt_runs_on() {
    // Card 0 is an RTX 4090 (sm_89): official Basalt builds refuse it as a main card, so no model is put there.
    let mut h = hw(3, OsFamily::Windows);
    h.gpus[0].name = "NVIDIA GeForce RTX 4090".into();
    h.gpus[0].compute_cap = "8.9".into();
    let ids = router_cards(&h);
    assert_eq!(ids, [1, 2]);
    let inputs = [
        input("a", FitBadge::FitsGpu, GIB),
        input("b", FitBadge::FitsGpu, GIB),
        input("c", FitBadge::FitsGpu, GIB),
    ];
    let mut plan = plan_router(&inputs, ids.len(), false, 0);
    place_on_cards(&mut plan, &ids);
    assert_eq!(plan.ready.iter().map(|r| r.gpu).collect::<Vec<_>>(), [1, 2]);
    // The sleeper loads on a usable card too, never on card 0.
    assert_eq!(plan.config_order(), [("a", 1), ("b", 2), ("c", 1)]);
    // No card recognised: the single-model default, card 0.
    assert_eq!(router_cards(&hw(0, OsFamily::Windows)), [0]);
}

#[test]
fn p39_parking_needs_8_gib_of_ram_left_free_after_the_models_state_is_held() {
    let two = |held: u64, ram: u64| {
        plan_router(
            &[input("a", FitBadge::FitsGpu, GIB), input("b", FitBadge::FitsGpu, held)],
            1,
            true,
            ram,
        )
    };
    // Held 14 GiB of 20 GiB free leaves 6: refused,.
    assert!(!two(14 * GIB, 20 * GIB).sleeping[0].parked_in_ram);
    // Held 11 GiB of 20 GiB (more than half) still leaves 9 GiB free, so Basalt parks it.
    let ok = two(11 * GIB, 20 * GIB);
    assert!(ok.sleeping[0].parked_in_ram);
    assert_eq!(ok.park_mib, 11 * 1024);
}
