use super::*;
use crate::catalog::PackFile;
use crate::download::{update_download_id, VerifiedFile};

fn h(c: char) -> String {
    c.to_string().repeat(64)
}

fn locations(root: &Path) -> Locations {
    Locations {
        app: root.join("app"),
        basalt: root.join("basalt"),
        models: root.join("models"),
    }
}

fn write(path: &Path, content: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

fn item(
    loc: &Locations,
    repo: &str,
    file: &str,
    size: u64,
    sha: &str,
    state: DownloadState,
    beside: bool,
) -> DownloadItem {
    let name = repo.rsplit('/').next().unwrap();
    let dest_dir = if beside {
        loc.models.join(UPDATES_DIR).join(name)
    } else {
        loc.models.join(name)
    };
    DownloadItem {
        id: if beside {
            update_download_id(repo, file)
        } else {
            format!("{repo}/{file}")
        },
        model_id: name.trim_end_matches("-Basalt").into(),
        repo: repo.into(),
        file: file.into(),
        parts: vec![PackFile {
            name: file.into(),
            size,
            sha256: sha.into(),
        }],
        total_size: size,
        done_bytes: size,
        state,
        speed_bps: 0,
        eta_secs: None,
        file_index: 1,
        file_count: 1,
        error: None,
        dest_dir,
        verified: if beside && state == DownloadState::Done {
            vec![VerifiedFile {
                name: file.into(),
                size,
                sha256: sha.into(),
                modified_ms: 0,
            }]
        } else {
            Vec::new()
        },
    }
}

fn save_items(loc: &Locations, items: &[DownloadItem]) {
    save_json(&downloads_file(&loc.app), &items.to_vec()).unwrap();
}

/// One downloaded model, `Tiny-Basalt/Tiny.basalt` ("old", sha `a…`), listed in the manifest.
fn downloaded(loc: &Locations) {
    write(&loc.models.join("Tiny-Basalt/Tiny.basalt"), b"old");
    manifest_add(&loc.models, &["Tiny-Basalt/Tiny.basalt".to_string()]).unwrap();
    save_items(
        loc,
        &[item(
            loc,
            "me/Tiny-Basalt",
            "Tiny.basalt",
            3,
            &h('a'),
            DownloadState::Done,
            false,
        )],
    );
}

fn remote(sha: &str, size: u64) -> Vec<HfFile> {
    vec![
        HfFile {
            path: "Tiny.basalt".into(),
            size,
            sha256: Some(sha.into()),
        },
        HfFile {
            path: "README.md".into(),
            size: 10,
            sha256: None,
        },
    ]
}

#[test]
fn p37_the_community_warning_is_asked_once_and_only_for_community_uploads() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    assert!(!community_warning_accepted(app));
    // Other sources never need it.
    for s in [Source::OnyxPick, Source::BasaltOfficial, Source::AddedByMe] {
        require_community_ack(app, s).unwrap();
    }
    let err = require_community_ack(app, Source::Community).unwrap_err();
    assert!(err.message().contains("hasn't checked it"));
    accept_community_warning(app).unwrap();
    require_community_ack(app, Source::Community).unwrap();
    // It stays accepted for the next start.
    assert!(community_warning_accepted(app));
}

#[test]
fn p37_change_detection_compares_hashes_and_ignores_what_it_cannot_check() {
    let rec = ModelRecord {
        model_id: "Tiny".into(),
        repo: "me/Tiny-Basalt".into(),
        first_file: "Tiny.basalt".into(),
        parts: vec![PackFile {
            name: "Tiny.basalt".into(),
            size: 3,
            sha256: h('a'),
        }],
        recorded_at: 1,
    };
    let none = |_: &str| None;
    assert!(
        detect_changes(std::slice::from_ref(&rec), &none, 5).is_empty(),
        "unreachable repository"
    );
    let same = |_: &str| Some(remote(&h('A'), 3));
    assert!(
        detect_changes(std::slice::from_ref(&rec), &same, 5).is_empty(),
        "same hash, any letter case"
    );
    let nohash = |_: &str| {
        Some(vec![HfFile {
            path: "Tiny.basalt".into(),
            size: 9,
            sha256: None,
        }])
    };
    assert!(
        detect_changes(std::slice::from_ref(&rec), &nohash, 5).is_empty(),
        "no published hash"
    );
    let gone = |_: &str| Some(remote(&h('b'), 9)[1..].to_vec());
    assert!(
        detect_changes(std::slice::from_ref(&rec), &gone, 5).is_empty(),
        "file removed"
    );
    let changed = |_: &str| Some(remote(&h('b'), 9));
    // A record without a known hash can't be compared: never a false "new version is out".
    let mut unknown = rec.clone();
    unknown.parts[0].sha256 = String::new();
    assert!(
        detect_changes(std::slice::from_ref(&unknown), &changed, 5).is_empty(),
        "no local hash"
    );
    let found = detect_changes(&[rec], &changed, 5);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].status, UpdateStatus::Available);
    assert_eq!(found[0].new_pack.parts[0].sha256, h('b'));
    assert_eq!(found[0].new_pack.total_size, 9);
}

#[tokio::test]
async fn p37_the_daily_check_records_updates_and_never_looks_at_adopted_models() {
    let dir = tempfile::tempdir().unwrap();
    let loc = locations(dir.path());
    downloaded(&loc);
    // A model the person adopted lives in the same folder and has a finished "download" item by accident.
    write(&loc.models.join("Mine-Basalt/Mine.basalt"), b"mine");
    let mut items = load_items(&loc.app);
    items.push(item(
        &loc,
        "me/Mine-Basalt",
        "Mine.basalt",
        4,
        &h('c'),
        DownloadState::Done,
        false,
    ));
    save_items(&loc, &items);
    let rec = crate::discover::AdoptedRecord {
        basalt: None,
        models: vec![crate::discover::AdoptedModel {
            id: loc
                .models
                .join("Mine-Basalt/Mine.basalt")
                .to_string_lossy()
                .into(),
            files: vec![loc.models.join("Mine-Basalt/Mine.basalt")],
            size: 4,
            catalog_id: None,
            name: None,
            official: None,
        }],
    };
    save_json(&crate::discover::record_file(&loc.app), &rec).unwrap();

    assert!(check_due(&loc.app, 100));
    let asked = std::sync::Mutex::new(Vec::new());
    let result = check_for_updates(&loc.app, &loc.models, |repo| {
        asked.lock().unwrap().push(repo.clone());
        async move { Some(remote(&h('b'), 9)) }
    })
    .await;
    assert_eq!(
        asked.lock().unwrap().as_slice(),
        ["me/Tiny-Basalt"],
        "the adopted model was never looked up"
    );
    assert_eq!(result.updates.len(), 1);
    assert_eq!(result.updates[0].model_id, "Tiny");
    assert!(
        !check_due(&loc.app, result.checked_at.unwrap() + 60),
        "checked once a day"
    );
    assert!(check_due(
        &loc.app,
        result.checked_at.unwrap() + 24 * 60 * 60
    ));
    assert_eq!(load_updates(&loc.app), result);

    // An update for an adopted file cannot be started either.
    let mut u = load_updates(&loc.app);
    let mut fake = u.updates[0].clone();
    fake.model_id = "Mine".into();
    fake.repo = "me/Mine-Basalt".into();
    fake.first_file = "Mine.basalt".into();
    u.updates.push(fake);
    save_updates(&loc.app, &u).unwrap();
    assert!(update_request(&loc.app, &loc.models, "Mine").is_err());
    let req = update_request(&loc.app, &loc.models, "Tiny").unwrap();
    assert!(req.beside);
    assert_eq!(req.parts[0].sha256, h('b'));
}

/// The model is downloaded, a newer version is known, and its files wait beside it, verified.
async fn with_update_waiting(loc: &Locations) {
    downloaded(loc);
    check_for_updates(&loc.app, &loc.models, |_| async {
        Some(remote(&h('b'), 5))
    })
    .await;
    let mut items = load_items(&loc.app);
    items.push(item(
        loc,
        "me/Tiny-Basalt",
        "Tiny.basalt",
        5,
        &h('b'),
        DownloadState::Done,
        true,
    ));
    save_items(loc, &items);
    write(
        &loc.models.join(UPDATES_DIR).join("Tiny-Basalt/Tiny.basalt"),
        b"newer",
    );
}

#[tokio::test]
async fn p37_an_update_swaps_in_only_after_the_start_test_and_the_old_copy_is_removed_last() {
    let dir = tempfile::tempdir().unwrap();
    let loc = locations(dir.path());
    with_update_waiting(&loc).await;
    let old = loc.models.join("Tiny-Basalt/Tiny.basalt");
    let seen_old = std::cell::Cell::new(false);
    let outcome = finish_update(&loc.app, &loc.models, "Tiny", false, async |new: &Path| {
        // While the test runs, the old copy is still in place and the new one is beside it.
        seen_old.set(std::fs::read(&old).unwrap() == b"old");
        assert_eq!(std::fs::read(new).unwrap(), b"newer");
        assert!(new.starts_with(loc.models.join(UPDATES_DIR)));
        Ok(())
    })
    .await
    .unwrap();
    assert_eq!(outcome, FinishOutcome::Swapped);
    assert!(seen_old.get());
    assert_eq!(std::fs::read(&old).unwrap(), b"newer");
    assert!(!loc.models.join("Tiny-Basalt/Tiny.basalt.onyx-old").exists());
    assert!(
        !loc.models.join(UPDATES_DIR).exists(),
        "the staging folder is gone"
    );
    // The record now describes the new version, so the same update is not offered again.
    let rec = sync_records(&loc.app, &loc.models);
    assert_eq!(rec.len(), 1);
    assert_eq!(rec[0].parts[0].sha256, h('b'));
    assert!(load_updates(&loc.app).updates.is_empty());
    assert_eq!(manifest_read(&loc.models), ["Tiny-Basalt/Tiny.basalt"]);
    assert!(load_items(&loc.app)
        .iter()
        .all(|i| !i.id.starts_with("update:")));
}

#[tokio::test]
async fn p37_when_the_start_test_fails_the_old_copy_is_kept_and_the_new_files_are_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let loc = locations(dir.path());
    with_update_waiting(&loc).await;
    let outcome = finish_update(&loc.app, &loc.models, "Tiny", false, async |_: &Path| {
        Err(OnyxError::Server("It ran out of memory.".into()))
    })
    .await
    .unwrap();
    let FinishOutcome::KeptOld { reason } = outcome else {
        panic!("the swap must not happen");
    };
    assert!(reason.contains("didn't start") && reason.contains("ran out of memory"));
    assert_eq!(
        std::fs::read(loc.models.join("Tiny-Basalt/Tiny.basalt")).unwrap(),
        b"old"
    );
    assert!(!loc
        .models
        .join(UPDATES_DIR)
        .join("Tiny-Basalt/Tiny.basalt")
        .exists());
    let u = load_updates(&loc.app);
    assert_eq!(u.updates[0].status, UpdateStatus::Failed);
    assert_eq!(manifest_read(&loc.models), ["Tiny-Basalt/Tiny.basalt"]);
    assert_eq!(
        sync_records(&loc.app, &loc.models)[0].parts[0].sha256,
        h('a')
    );
}

#[tokio::test]
async fn p37_nothing_is_swapped_while_the_model_is_in_use_or_before_the_files_are_verified() {
    let dir = tempfile::tempdir().unwrap();
    let loc = locations(dir.path());
    with_update_waiting(&loc).await;
    let never = async |_: &Path| -> Result<()> { panic!("must not be tested") };
    let busy = finish_update(&loc.app, &loc.models, "Tiny", true, never)
        .await
        .unwrap();
    assert!(matches!(busy, FinishOutcome::KeptOld { .. }));
    let old = loc.models.join("Tiny-Basalt/Tiny.basalt");
    assert_eq!(std::fs::read(&old).unwrap(), b"old");
    assert!(loc
        .models
        .join(UPDATES_DIR)
        .join("Tiny-Basalt/Tiny.basalt")
        .is_file());

    // A file of the right size that the download never marked as checked is not trusted.
    let mut items = load_items(&loc.app);
    for i in &mut items {
        i.verified.clear();
    }
    save_items(&loc, &items);
    let r = finish_update(&loc.app, &loc.models, "Tiny", false, never).await;
    assert!(r.is_err());
    assert_eq!(std::fs::read(&old).unwrap(), b"old");

    // Right checked state but the wrong size on disk: also refused.
    let mut items = load_items(&loc.app);
    for i in &mut items {
        if i.id.starts_with("update:") {
            i.verified = vec![VerifiedFile {
                name: "Tiny.basalt".into(),
                size: 5,
                sha256: h('b'),
                modified_ms: 0,
            }];
        }
    }
    save_items(&loc, &items);
    write(
        &loc.models.join(UPDATES_DIR).join("Tiny-Basalt/Tiny.basalt"),
        b"cut",
    );
    assert!(finish_update(&loc.app, &loc.models, "Tiny", false, never)
        .await
        .is_err());
    assert_eq!(std::fs::read(&old).unwrap(), b"old");
}

fn version_dir(loc: &Locations, v: &str) {
    write(
        &loc.basalt
            .join(v)
            .join("bin")
            .join(crate::release::basalt_exe()),
        b"x",
    );
    write(&loc.basalt.join(v).join("lib.bin"), &[0u8; 1000]);
}

#[test]
fn p37_clean_up_lists_only_onyx_owned_idle_things_and_never_touches_adopted_or_in_use_files() {
    let dir = tempfile::tempdir().unwrap();
    let loc = locations(dir.path());
    let now = now_secs() + 45 * DAY;
    // Models: idle download, running one, adopted one inside the folder, and a file the person put there.
    for (rel, bytes) in [
        ("Idle-Basalt/Idle.basalt", 2000usize),
        ("Busy-Basalt/Busy.basalt", 3000),
        ("Yours-Basalt/Yours.basalt", 4000),
        ("Theirs/Theirs.basalt", 5000),
    ] {
        write(&loc.models.join(rel), &vec![1u8; bytes]);
    }
    manifest_add(
        &loc.models,
        &[
            "Idle-Basalt/Idle.basalt".to_string(),
            "Busy-Basalt/Busy.basalt".to_string(),
            "Yours-Basalt/Yours.basalt".to_string(),
        ],
    )
    .unwrap();
    let yours = loc.models.join("Yours-Basalt/Yours.basalt");
    save_json(
        &crate::discover::record_file(&loc.app),
        &crate::discover::AdoptedRecord {
            basalt: None,
            models: vec![crate::discover::AdoptedModel {
                id: yours.to_string_lossy().into(),
                files: vec![yours.clone()],
                size: 4000,
                catalog_id: None,
                name: None,
                official: None,
            }],
        },
    )
    .unwrap();
    // A recently used model is not offered.
    write(&loc.models.join("Fresh-Basalt/Fresh.basalt"), b"fresh");
    manifest_add(&loc.models, &["Fresh-Basalt/Fresh.basalt".to_string()]).unwrap();
    note_used(&loc.app, "Fresh-Basalt/Fresh.basalt");
    // ...used a day before "now" (the test looks 45 days ahead of the files' own dates).
    let usage: BTreeMap<String, u64> =
        [("Fresh-Basalt/Fresh.basalt".to_string(), now - DAY)].into();
    save_json(&usage_file(&loc.app), &usage).unwrap();
    // Partial downloads: one nobody is working on, one a paused download will resume.
    write(
        &loc.models.join("Idle-Basalt/Abandoned.basalt.part"),
        &[0u8; 700],
    );
    write(
        &loc.models.join("Next-Basalt/Next.basalt.part"),
        &[0u8; 800],
    );
    save_items(
        &loc,
        &[item(
            &loc,
            "me/Next-Basalt",
            "Next.basalt",
            5000,
            &h('d'),
            DownloadState::Paused,
            false,
        )],
    );
    // Basalt: current 0.9.0, kept rollback 0.8.0, old 0.7.0.
    for v in ["0.7.0", "0.8.0", "0.9.0"] {
        version_dir(&loc, v);
    }
    crate::release::write_current(&loc.basalt, "0.9.0", &loc.basalt.join("0.9.0")).unwrap();
    write(&loc.app.join("config/hf-details/me__x.json"), b"{}");

    let local = crate::download::list_local_models_adopted(&loc.app, &loc.models, &[]);
    assert!(local.iter().any(|m| m.adopted));
    let in_use = vec!["Busy-Basalt/Busy.basalt".to_string()];
    let name = |m: &LocalModel| m.file.clone();
    let offered = list_cleanup(&loc, &local, &name, &in_use, now);
    let ids: Vec<&str> = offered.iter().map(|i| i.id.as_str()).collect();
    for want in [
        "model:Idle-Basalt/Idle.basalt",
        "basalt:0.7.0",
        "partial:Idle-Basalt/Abandoned.basalt.part",
        "cache:hf-details",
    ] {
        assert!(ids.contains(&want), "{want} should be offered: {ids:?}");
    }
    for never in [
        "model:Busy-Basalt/Busy.basalt",
        "model:Yours-Basalt/Yours.basalt",
        "model:Theirs/Theirs.basalt",
        "model:Fresh-Basalt/Fresh.basalt",
        "basalt:0.8.0",
        "basalt:0.9.0",
        "partial:Next-Basalt/Next.basalt.part",
    ] {
        assert!(
            !ids.contains(&never),
            "{never} must not be offered: {ids:?}"
        );
    }
    let idle = offered
        .iter()
        .find(|i| i.id == "model:Idle-Basalt/Idle.basalt")
        .unwrap();
    assert_eq!(idle.size, 2000);
    assert!(idle.last_used.is_some());
    assert!(idle.confirm.contains("Idle.basalt") && idle.confirm.contains("permanently deletes"));
    let old_basalt = offered.iter().find(|i| i.id == "basalt:0.7.0").unwrap();
    assert!(old_basalt.confirm.contains("0.7.0") && old_basalt.size >= 1000);

    // Asking for something that is not on the list is refused, whatever the screen sends.
    for bad in [
        "model:Yours-Basalt/Yours.basalt",
        "model:Busy-Basalt/Busy.basalt",
        "model:Theirs/Theirs.basalt",
        "basalt:0.8.0",
        "basalt:0.9.0",
        "partial:Next-Basalt/Next.basalt.part",
        "partial:../outside.part",
        "model:../outside.basalt",
    ] {
        assert!(
            remove_cleanup(&loc, &local, &in_use, bad, true, now).is_err(),
            "{bad}"
        );
    }
    assert!(yours.is_file());
    assert!(loc.models.join("Busy-Basalt/Busy.basalt").is_file());
    assert!(loc.models.join("Theirs/Theirs.basalt").is_file());
    assert!(loc.basalt.join("0.8.0").is_dir() && loc.basalt.join("0.9.0").is_dir());
    assert!(loc.models.join("Next-Basalt/Next.basalt.part").is_file());
    // Nothing goes without the confirm.
    assert!(remove_cleanup(
        &loc,
        &local,
        &in_use,
        "model:Idle-Basalt/Idle.basalt",
        false,
        now
    )
    .is_err());
    assert!(loc.models.join("Idle-Basalt/Idle.basalt").is_file());

    // The offered rows do go, and report what they freed.
    assert_eq!(
        remove_cleanup(
            &loc,
            &local,
            &in_use,
            "model:Idle-Basalt/Idle.basalt",
            true,
            now
        )
        .unwrap(),
        2000
    );
    assert!(!loc.models.join("Idle-Basalt/Idle.basalt").exists());
    assert!(!manifest_read(&loc.models).contains(&"Idle-Basalt/Idle.basalt".to_string()));
    remove_cleanup(&loc, &local, &in_use, "basalt:0.7.0", true, now).unwrap();
    assert!(!loc.basalt.join("0.7.0").exists());
    remove_cleanup(
        &loc,
        &local,
        &in_use,
        "partial:Idle-Basalt/Abandoned.basalt.part",
        true,
        now,
    )
    .unwrap();
    assert!(!loc
        .models
        .join("Idle-Basalt/Abandoned.basalt.part")
        .exists());
    remove_cleanup(&loc, &local, &in_use, "cache:hf-details", true, now).unwrap();
    assert!(!loc.app.join("config/hf-details").exists());
    assert!(loc.basalt.join("0.8.0/bin").is_dir());
}

#[test]
fn p37_an_adopted_basalt_and_a_basalt_folder_that_is_not_onyxs_are_never_offered() {
    let dir = tempfile::tempdir().unwrap();
    let loc = locations(dir.path());
    for v in ["0.6.0", "0.8.0", "0.9.0"] {
        version_dir(&loc, v);
    }
    // No current.json: the folder is not known to be Onyx's, nothing is offered.
    assert!(list_cleanup(&loc, &[], &|m| m.file.clone(), &[], now_secs()).is_empty());
    crate::release::write_current(&loc.basalt, "0.9.0", &loc.basalt.join("0.9.0")).unwrap();
    // The user's own Basalt, adopted from a version-looking folder inside the same root, stays.
    save_json(
        &crate::discover::record_file(&loc.app),
        &crate::discover::AdoptedRecord {
            basalt: Some(crate::discover::AdoptedBasalt {
                path: loc.basalt.join("0.6.0"),
                version: "0.6.0".into(),
                exe_sha256: None,
                adopted_at: "now".into(),
            }),
            models: vec![],
        },
    )
    .unwrap();
    let offered = list_cleanup(&loc, &[], &|m| m.file.clone(), &[], now_secs());
    assert!(
        offered.iter().all(|i| i.kind != CleanupKind::OldBasalt),
        "{offered:?}"
    );
}
