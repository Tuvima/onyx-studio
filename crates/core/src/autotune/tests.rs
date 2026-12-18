use super::*;
use crate::autoconfig::save_settings;
use std::sync::Mutex;

/// Speeds by the tunables in play ("" = as it is now); `bad` tunables fail the memory planner.
struct Fake {
    speeds: Vec<(String, f64)>,
    bad: Vec<String>,
    calls: Mutex<Vec<String>>,
    /// On this measurement (1-based) overwrite the settings file and cancel.
    sabotage: Option<(usize, PathBuf, CancellationToken)>,
}

fn key(t: &BTreeMap<String, Value>) -> String {
    t.iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join(",")
}

#[async_trait::async_trait]
impl TuneRunner for Fake {
    async fn measure(
        &self,
        t: &BTreeMap<String, Value>,
        _c: &CancellationToken,
    ) -> Result<Option<f64>> {
        let k = key(t);
        let n = {
            let mut c = self.calls.lock().unwrap();
            c.push(k.clone());
            c.len()
        };
        if let Some((at, path, token)) = &self.sabotage {
            if n == *at {
                std::fs::write(path, b"{\"damaged\":true}").unwrap();
                token.cancel();
                return Err(OnyxError::Cancelled);
            }
        }
        Ok(self.speeds.iter().find(|(s, _)| *s == k).map(|(_, v)| *v))
    }
    async fn fits(&self, t: &BTreeMap<String, Value>) -> Result<bool> {
        Ok(!self.bad.contains(&key(t)))
    }
}

fn setup() -> (tempfile::TempDir, Settings) {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Settings::default();
    s.advanced.insert("kv".into(), json!("int8"));
    save_settings(dir.path(), &s).unwrap();
    (dir, s)
}

fn quiet(_: Progress) {}

#[tokio::test]
async fn keeps_the_fastest_setting_that_passes_the_planner_and_undoes() {
    let (dir, settings) = setup();
    let runner = Fake {
        speeds: vec![
            ("".into(), 100.0),
            ("spec=4".into(), 90.0),
            ("spec=12".into(), 150.0), // fastest, but the planner refuses it
            ("drafter=\"mtp\"".into(), 120.0),
            ("drafter=\"dflash2\"".into(), 110.0),
            ("drafter=\"mtp\",pool-workers=6".into(), 121.0), // inside the 2% margin: not worth it
            ("drafter=\"mtp\",pool-workers=4".into(), 118.0),
        ],
        bad: vec!["spec=12".into()],
        calls: Mutex::new(vec![]),
        sabotage: None,
    };
    let profile = dir.path().join("profiles").join("qwen4.prof");
    let before_bytes = std::fs::read(settings_file(dir.path())).unwrap();
    let r = run_autotune(
        dir.path(),
        &runner,
        &settings,
        "Qwen4",
        FLASH_NEXT_ARCH,
        8,
        Some(&profile),
        &quiet,
        &CancellationToken::new(),
    )
    .await
    .unwrap();
    assert_eq!(r.before_tokens_per_second, 100.0);
    assert_eq!(r.after_tokens_per_second, 120.0);
    assert!(r.faster);
    // The refused setting was never measured.
    assert!(!runner
        .calls
        .lock()
        .unwrap()
        .contains(&"spec=12".to_string()));
    let kept: Vec<_> = r.changes.iter().map(|c| c.key.as_str()).collect();
    assert_eq!(kept, ["drafter", "expert-profile-save"]);
    assert_eq!(r.changes[0].value, json!("mtp"));
    // Nothing is written until Keep.
    assert_eq!(
        std::fs::read(settings_file(dir.path())).unwrap(),
        before_bytes
    );
    assert!(load_state(dir.path()).unwrap().pending.is_some());

    keep(dir.path()).unwrap();
    let s = load_settings(dir.path()).unwrap();
    // Kept for this model only; the general settings are untouched.
    assert_eq!(s.tuned["Qwen4"]["drafter"], json!("mtp"));
    assert!(s.tuned["Qwen4"].contains_key("expert-profile-save"));
    assert_eq!(s.advanced, settings.advanced);
    assert_eq!(s.effective_advanced("Qwen4")["drafter"], json!("mtp"));
    assert!(!s.effective_advanced("Other").contains_key("drafter"));

    let report = undo(dir.path()).unwrap();
    assert!(report.kept_changed.is_empty());
    let s = load_settings(dir.path()).unwrap();
    assert_eq!(s.advanced, settings.advanced);
    assert!(s.tuned.is_empty());
    assert!(load_state(dir.path()).unwrap().kept.is_none());
}

#[tokio::test]
async fn cancel_restores_the_original_settings_exactly() {
    let (dir, settings) = setup();
    let token = CancellationToken::new();
    let runner = Fake {
        speeds: vec![("".into(), 100.0)],
        bad: vec![],
        calls: Mutex::new(vec![]),
        sabotage: Some((2, settings_file(dir.path()), token.clone())),
    };
    let before = std::fs::read(settings_file(dir.path())).unwrap();
    let r = run_autotune(
        dir.path(),
        &runner,
        &settings,
        "Qwen4",
        "",
        8,
        None,
        &quiet,
        &token,
    )
    .await;
    assert!(matches!(r, Err(OnyxError::Cancelled)));
    assert_eq!(std::fs::read(settings_file(dir.path())).unwrap(), before);
    assert!(load_state(dir.path()).unwrap().pending.is_none());
}

#[tokio::test]
async fn nothing_faster_changes_nothing_but_the_remembered_placement() {
    let (dir, settings) = setup();
    let runner = Fake {
        speeds: vec![
            ("".into(), 100.0),
            ("spec=4".into(), 99.0),
            ("spec=12".into(), 101.0),
        ],
        bad: vec![],
        calls: Mutex::new(vec![]),
        sabotage: None,
    };
    let r = run_autotune(
        dir.path(),
        &runner,
        &settings,
        "M",
        "other-arch",
        2,
        None,
        &quiet,
        &CancellationToken::new(),
    )
    .await
    .unwrap();
    assert!(!r.faster);
    assert!(r.changes.is_empty());
}

#[test]
fn options_skip_what_is_already_set_and_model_only_ones() {
    let mut cur = BTreeMap::new();
    cur.insert("spec".to_string(), json!(4));
    let g = tune_groups("other", true, 8, &cur);
    let keys: Vec<_> = g
        .iter()
        .flat_map(|g| g.options.iter().map(|o| o.id.clone()))
        .collect();
    assert_eq!(keys, ["spec=12", "pool-workers=6", "pool-workers=4"]);
    assert!(tune_groups(FLASH_NEXT_ARCH, true, 8, &BTreeMap::new())
        .iter()
        .any(|g| g.options[0].key == "drafter"));
}

#[test]
fn bench_flags_come_from_the_entry_with_tunables_on_top() {
    let entry = json!({"model": "/m.basalt", "kv": "int8", "max-context": 131072, "mmap-experts": true, "spec": 8, "alias": "x"});
    let mut t = BTreeMap::new();
    t.insert("spec".to_string(), json!(12));
    let f = flags_for(&entry, &t);
    assert_eq!(
        f,
        [
            "--kv",
            "int8",
            "--max-context",
            "131072",
            "--mmap-experts",
            "--spec",
            "12"
        ]
    );
}

#[test]
fn reads_the_speed_from_what_the_bench_printed() {
    use crate::bench::parse_tune_output as p;
    // The shape `basalt-bench -o json` prints (bench_report.cpp): no `decode_tps` outside --community.
    let json = r#"{"engine_version":"0.8.0","summary":[{"test":"tg conv","tok_s_mean":190,"tok_s_stddev":0,"accept_pct_mean":70,"draft_len_mean":3}],"results":[{"repetition":1,"test":"tg conv","tok_s":200,"tokens":1200,"decode_ms":6000},{"repetition":1,"test":"tg struct","tok_s":250,"tokens":800,"decode_ms":3200},{"repetition":1,"test":"pp16384","engine_tok_s":9000}]}"#;
    // Token-weighted over the decode fixtures: 2000 tokens / 9.2 s.
    let t = p(&format!("{json}\n")).unwrap();
    assert!((t - 2000.0 / 9.2).abs() < 1e-9, "{t}");
    // Only the summary: the mean of the decode rows.
    assert_eq!(
        p(r#"{"summary":[{"test":"tg conv","tok_s_mean":100},{"test":"tg prose","tok_s_mean":200},{"test":"pp16384","tok_s_mean":9000}]}"#),
        Some(150.0)
    );
    // A markdown table or a community-style line is not what Auto-tune asks for.
    assert_eq!(p("| tg conv | 201 | - | - |\ndecode_tps: 150.5"), None);
    assert_eq!(p("nothing useful"), None);
}

#[test]
fn the_bench_command_is_one_basalt_bench_takes_without_community() {
    let a = crate::bench::tune_args(
        std::path::Path::new("/m/q.basalt"),
        &["--kv".into(), "int8".into(), "--mmap-experts".into()],
        Some(std::path::Path::new("/b/data/bench")),
    );
    assert_eq!(
        a,
        [
            "--model", "/m/q.basalt", "-t", "conv,struct,prose", "-o", "json", "--fixtures", "/b/data/bench",
            "--kv", "int8", "--mmap-experts"
        ]
    );
    // Nothing that needs --community (or is refused without it).
    assert!(!a.iter().any(|x| x == "--community" || x == "--submitter" || x == "--community-dir"));
}

#[test]
fn a_pool_is_measured_as_one_of_its_cards() {
    // basalt-bench takes peer, split and tensor only; `gpu-mode pool` is the server's.
    let entry = json!({"gpu": "1,2", "gpu-mode": "pool", "kv": "int8"});
    let f = flags_for(&entry, &BTreeMap::new());
    assert_eq!(f, ["--gpu", "1", "--kv", "int8"]);
    let entry = json!({"gpu": "0,1", "gpu-mode": "peer", "gpu-share": "3,1"});
    let f = flags_for(&entry, &BTreeMap::new());
    assert_eq!(f, ["--gpu", "0,1", "--gpu-mode", "peer", "--gpu-share", "3,1"]);
}

fn pending_for(model: &str, changes: Vec<(&str, Value)>) -> TuneResult {
    TuneResult {
        model: model.into(),
        before_tokens_per_second: 100.0,
        after_tokens_per_second: 120.0,
        faster: true,
        trials: vec![],
        changes: changes
            .into_iter()
            .map(|(k, v)| TuneChange { key: k.into(), value: v, plain: String::new() })
            .collect(),
    }
}

fn set_pending(dir: &Path, r: TuneResult) {
    let mut st = load_state(dir).unwrap();
    st.pending = Some(r);
    save_state(dir, &st).unwrap();
}

#[test]
fn undo_only_removes_that_models_tuning() {
    let (dir, _) = setup();
    set_pending(dir.path(), pending_for("A", vec![("spec", json!(12))]));
    keep(dir.path()).unwrap();
    set_pending(dir.path(), pending_for("B", vec![("spec", json!(4))]));
    keep(dir.path()).unwrap();
    undo(dir.path()).unwrap();
    let s = load_settings(dir.path()).unwrap();
    assert_eq!(s.tuned["A"]["spec"], json!(12));
    assert!(!s.tuned.contains_key("B"));
}

#[test]
fn undo_leaves_a_value_changed_after_keep_and_says_so() {
    let (dir, _) = setup();
    set_pending(
        dir.path(),
        pending_for("A", vec![("spec", json!(12)), ("drafter", json!("mtp"))]),
    );
    keep(dir.path()).unwrap();
    // The person later changed `spec` by hand.
    let mut s = load_settings(dir.path()).unwrap();
    s.tuned.get_mut("A").unwrap().insert("spec".into(), json!(6));
    save_settings_exact(dir.path(), &s).unwrap();
    let r = undo(dir.path()).unwrap();
    assert_eq!(r.kept_changed, ["spec"]);
    assert_eq!(r.restored, ["drafter"]);
    assert!(r.message.contains("spec"));
    let s = load_settings(dir.path()).unwrap();
    assert_eq!(s.tuned["A"]["spec"], json!(6));
    assert!(!s.tuned["A"].contains_key("drafter"));
}

#[test]
fn a_hand_change_in_settings_replaces_the_tuned_value_and_undo_reports_it() {
    let (dir, _) = setup();
    set_pending(dir.path(), pending_for("A", vec![("spec", json!(12))]));
    keep(dir.path()).unwrap();
    let mut edited = load_settings(dir.path()).unwrap();
    edited.advanced.insert("spec".into(), json!(2));
    save_settings(dir.path(), &edited).unwrap();
    let s = load_settings(dir.path()).unwrap();
    assert_eq!(s.effective_advanced("A")["spec"], json!(2));
    let r = undo(dir.path()).unwrap();
    assert_eq!(r.kept_changed, ["spec"]);
    assert_eq!(load_settings(dir.path()).unwrap().advanced["spec"], json!(2));
}

#[test]
fn a_stale_settings_save_does_not_wipe_tuning() {
    let (dir, settings) = setup();
    set_pending(dir.path(), pending_for("A", vec![("spec", json!(12))]));
    keep(dir.path()).unwrap();
    save_settings(dir.path(), &settings).unwrap();
    assert_eq!(load_settings(dir.path()).unwrap().tuned["A"]["spec"], json!(12));
}

fn fake_pack(names: &[&str]) -> Vec<u8> {
    let mut b = vec![0u8; 64 * 1024];
    b[..8].copy_from_slice(b"BASALTMF");
    b[8..12].copy_from_slice(&2u32.to_le_bytes());
    b[12..16].copy_from_slice(&(names.len() as u32).to_le_bytes());
    for (i, n) in names.iter().enumerate() {
        b[64 + i * 128..64 + i * 128 + n.len()].copy_from_slice(n.as_bytes());
    }
    b
}

#[test]
fn the_drafter_choice_is_tried_only_on_a_pack_that_holds_both_drafters() {
    let both = section_names_from_header(&fake_pack(&["meta", "dense", "mtp/dense", "mtp/experts", "dflash2"]));
    let mtp_only = section_names_from_header(&fake_pack(&["meta", "dense", "mtp/dense", "mtp/experts"]));
    assert!(has_both_drafters(&both));
    assert!(!has_both_drafters(&mtp_only));
    assert!(!has_both_drafters(&section_names_from_header(b"not a pack")));
    let has = |both| {
        tune_groups(FLASH_NEXT_ARCH, both, 8, &BTreeMap::new())
            .iter()
            .any(|g| g.options[0].key == "drafter")
    };
    assert!(has(true));
    assert!(!has(false));
}
