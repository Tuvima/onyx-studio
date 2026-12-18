//! P27: clean removal. The Windows uninstaller asks which parts to remove and then runs
//! `onyx-studio.exe --uninstall-cleanup …`, which calls [`cleanup`]. Keeping the deleting here (not in
//! the installer script) means it is tested, and it only ever removes what Onyx Studio owns:
//!
//! - models: the files listed in `<models>/.onyx-models.txt` (and their `.part` files), then the folder if empty;
//! - Basalt: the folder, only if it holds Onyx's `current.json`;
//! - chats and settings: the data folder, only if it holds Onyx's `config/` folder.
//!
//! Nothing is followed through a link, and nothing outside these three folders is touched.

use crate::download::{manifest_read, MANIFEST_NAME};
use crate::error::{OnyxError, Result};
use std::path::{Component, Path, PathBuf};

/// What the user ticked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Choices {
    pub models: bool,
    pub basalt: bool,
    pub data: bool,
}

/// The three folders from `uninstall.ini`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folders {
    pub basalt: PathBuf,
    pub models: PathBuf,
    pub data: PathBuf,
}

/// What a clean-up did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Report {
    pub removed: Vec<String>,
    pub skipped: Vec<String>,
}

/// Reads `uninstall.ini` (UTF-16 with a byte-order mark as Onyx Studio writes it, or plain UTF-8).
pub fn read_ini(file: &Path) -> Result<Folders> {
    let bytes = std::fs::read(file)?;
    let text = if bytes.starts_with(&[0xFF, 0xFE]) {
        let (pairs, _) = bytes[2..].as_chunks::<2>();
        let units: Vec<u16> = pairs.iter().map(|c| u16::from_le_bytes(*c)).collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(&bytes).into_owned()
    };
    let get = |key: &str| {
        text.lines()
            .filter_map(|l| l.split_once('='))
            .find(|(k, _)| k.trim().eq_ignore_ascii_case(key))
            .map(|(_, v)| PathBuf::from(v.trim()))
            .filter(|p| !p.as_os_str().is_empty())
    };
    match (get("BasaltDir"), get("ModelsDir"), get("DataDir")) {
        (Some(basalt), Some(models), Some(data)) => Ok(Folders {
            basalt,
            models,
            data,
        }),
        _ => Err(OnyxError::Invalid("uninstall.ini is incomplete.".into())),
    }
}

/// Whether the path itself is a link (symbolic link, or a junction on Windows).
pub(crate) fn is_link(path: &Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & REPARSE_POINT != 0 {
            return true;
        }
    }
    meta.file_type().is_symlink()
}

/// A folder this clean-up is willing to work in: absolute, real (not a link), deep enough not to be a
/// drive root, and not the user's home folder or one that holds it.
pub(crate) fn usable_root(dir: &Path) -> bool {
    if !dir.is_absolute() || dir.components().any(|c| matches!(c, Component::ParentDir)) {
        return false;
    }
    let depth = dir
        .components()
        .filter(|c| matches!(c, Component::Normal(_)))
        .count();
    if depth < 2 || !dir.is_dir() || is_link(dir) {
        return false;
    }
    if let Some(base) = directories::BaseDirs::new() {
        if base.home_dir().starts_with(dir) {
            return false;
        }
    }
    true
}

/// A path from the list that stays inside `root`: plain names only, no folder on the way is a link.
pub(crate) fn listed_target(root: &Path, rel: &str) -> Option<PathBuf> {
    let r = Path::new(rel);
    if rel.is_empty() || rel.contains('\\') || r.is_absolute() {
        return None;
    }
    let mut cur = root.to_path_buf();
    let comps: Vec<_> = r.components().collect();
    if comps.is_empty() || comps.iter().any(|c| !matches!(c, Component::Normal(_))) {
        return None;
    }
    for (i, c) in comps.iter().enumerate() {
        cur.push(c);
        if i + 1 < comps.len() && is_link(&cur) {
            return None;
        }
    }
    Some(cur)
}

/// Removes a file (and a file that is only a link, without following it). Missing files count as done.
fn remove_file(path: &Path) -> bool {
    match std::fs::remove_file(path) {
        Ok(()) => true,
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

fn remove_models(root: &Path, data: &Path, report: &mut Report) {
    // Models the user already had and Onyx only uses (P29) are never removed, even if listed.
    let adopted = crate::discover::adopted_model_files(data);
    if !usable_root(root) {
        report.skipped.push(format!(
            "models folder {} (not a safe folder)",
            root.display()
        ));
        return;
    }
    for rel in manifest_read(root) {
        let Some(file) = listed_target(root, &rel) else {
            report.skipped.push(format!("{rel} (not a safe path)"));
            continue;
        };
        if adopted.contains(&std::fs::canonicalize(&file).unwrap_or_else(|_| file.clone())) {
            report
                .skipped
                .push(format!("{rel} (a model you added yourself)"));
            continue;
        }
        let mut part = file.clone().into_os_string();
        part.push(".part");
        let part = PathBuf::from(part);
        let ok = (file.is_file() || !file.exists()) && remove_file(&file) && remove_file(&part);
        if !ok {
            report.skipped.push(format!("{rel} (could not be removed)"));
            continue;
        }
        report.removed.push(rel);
        // Folders the file lived in go too, once empty (never the models folder itself here).
        let mut dir = file.parent().map(Path::to_path_buf);
        while let Some(d) = dir {
            if d == root || !d.starts_with(root) || std::fs::remove_dir(&d).is_err() {
                break;
            }
            dir = d.parent().map(Path::to_path_buf);
        }
    }
    let _ = std::fs::remove_file(root.join(MANIFEST_NAME));
    let _ = std::fs::remove_file(root.join(format!("{MANIFEST_NAME}.tmp")));
    // Only removes the folder when nothing else (such as a model you added yourself) is inside.
    if std::fs::remove_dir(root).is_ok() {
        report.removed.push(root.display().to_string());
    }
}

/// Stops anything running from inside `dir` (the Basalt engine and its Python).
fn stop_processes_under(dir: &Path) {
    use sysinfo::{ProcessesToUpdate, System};
    let Ok(mut sys) = System::new() else {
        return;
    };
    sys.refresh_processes(ProcessesToUpdate::All, true);
    let me = std::process::id();
    for (pid, p) in sys.processes() {
        if pid.as_u32() != me && p.exe().is_some_and(|e| e.starts_with(dir)) {
            p.kill();
        }
    }
}

/// Removes one thing Onyx Studio created (a link is removed itself, never followed).
fn remove_entry(path: &Path) -> std::io::Result<()> {
    if is_link(path) || path.is_file() {
        std::fs::remove_file(path).or_else(|_| std::fs::remove_dir(path))
    } else {
        std::fs::remove_dir_all(path)
    }
}

/// The Basalt folder may be any folder the user picked (it can hold their own things), so only what Onyx's
/// install created there goes: each version folder, `current.json`, unfinished unpacking folders. The folder
/// itself goes only if that leaves it empty.
fn remove_basalt(root: &Path, data: &Path, report: &mut Report) {
    if !usable_root(root) || !root.join(crate::release::CURRENT_FILE).is_file() {
        report.skipped.push(format!(
            "Basalt folder {} (not Onyx Studio's)",
            root.display()
        ));
        return;
    }
    stop_processes_under(root);
    let mut failed = false;
    // A Basalt the user already had (P29) is never Onyx's, wherever it is.
    let mut protected: Vec<PathBuf> = crate::discover::load_record(data)
        .basalt
        .map(|b| b.path)
        .into_iter()
        .collect();
    protected.extend(
        crate::release::read_current(root)
            .filter(|c| c.adopted)
            .map(|c| c.path),
    );
    for entry in crate::release::owned_entries_except(root, &protected) {
        match remove_entry(&entry) {
            Ok(()) => report.removed.push(entry.display().to_string()),
            Err(e) => {
                failed = true;
                report.skipped.push(format!("{} ({e})", entry.display()));
            }
        }
    }
    if !failed && std::fs::remove_dir(root).is_ok() {
        report.removed.push(root.display().to_string());
    }
}

/// Removes everything in `dir` except the folders (or files) in `keep` and the folders leading to them.
fn remove_all_except(dir: &Path, keep: &[PathBuf]) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if keep.contains(&path) {
            continue;
        }
        if !is_link(&path) && path.is_dir() && keep.iter().any(|k| k.starts_with(&path)) {
            remove_all_except(&path, keep)?;
        } else if !is_link(&path) && path.is_dir() {
            std::fs::remove_dir_all(&path)?;
        } else {
            std::fs::remove_file(&path)?;
        }
    }
    Ok(())
}

/// `whole` is true when the data folder is one Onyx Studio chose itself (`<install folder>\data` or the standard
/// per-user folder): then all of it goes, except kept folders inside it. A folder the user picked may hold their
/// own things, so there only Onyx's known entries go, and the folder itself only if that leaves it empty.
fn remove_data(root: &Path, keep: &[PathBuf], whole: bool, report: &mut Report) {
    if !usable_root(root) || !root.join("config").is_dir() {
        report.skipped.push(format!(
            "data folder {} (not Onyx Studio's)",
            root.display()
        ));
        return;
    }
    let result = if whole {
        remove_all_except(root, keep)
    } else {
        crate::paths::DATA_ENTRIES
            .iter()
            .map(|n| root.join(n))
            .filter(|p| p.exists() && !keep.contains(p) && !keep.iter().any(|k| k.starts_with(p)))
            .try_for_each(|p| remove_entry(&p))
    };
    match result {
        Ok(()) => {
            // Removes the folder itself when nothing was kept (or is somebody else's) inside it.
            let _ = std::fs::remove_dir(root);
            report.removed.push(root.display().to_string());
        }
        Err(e) => report.skipped.push(format!("data folder ({e})")),
    }
}

/// Whether this is a data folder Onyx Studio chose by default: `<install folder>\data` (the folder the running
/// program is in) or the standard per-user folder.
fn is_default_data_dir(dir: &Path) -> bool {
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let dir = canon(dir);
    let standard = crate::paths::legacy_data_dir().ok().map(|p| canon(&p));
    let beside_exe = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|p| canon(&p.join("data"))));
    standard.as_deref() == Some(dir.as_path()) || beside_exe.as_deref() == Some(dir.as_path())
}

/// Removes what was ticked. Order: models, Basalt, then chats and settings (so a kept folder inside the data folder survives).
pub fn cleanup(folders: &Folders, choices: Choices) -> Report {
    cleanup_with(folders, choices, &is_default_data_dir)
}

/// [`cleanup`] with the "is this Onyx Studio's own data folder" check replaceable (tests).
pub fn cleanup_with(
    folders: &Folders,
    choices: Choices,
    default_data: &dyn Fn(&Path) -> bool,
) -> Report {
    let mut report = Report::default();
    if choices.models {
        remove_models(&folders.models, &folders.data, &mut report);
    }
    if choices.basalt {
        remove_basalt(&folders.basalt, &folders.data, &mut report);
    }
    if choices.data {
        let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let root = canon(&folders.data);
        let keep: Vec<PathBuf> = [
            (!choices.models, &folders.models),
            (!choices.basalt, &folders.basalt),
        ]
        .into_iter()
        .filter(|(kept, _)| *kept)
        .map(|(_, p)| canon(p))
        .filter(|p| p.starts_with(&root) && *p != root)
        .collect();
        remove_data(&root, &keep, default_data(&folders.data), &mut report);
    }
    report
}

/// The command line the installer uses: `--uninstall-cleanup [--hooks] [--models] [--basalt] [--data] [<uninstall.ini>]`.
/// `--hooks` takes away what Onyx Studio set up in the operating system for this person (the sign-in entry, the
/// PATH folder, the systemd unit and the onyx link; see [`crate::oshooks::remove_os_hooks`]); it needs no ini.
/// Returns the exit code when the arguments are for this, else `None` (a normal start).
pub fn run_from_args(args: &[String]) -> Option<i32> {
    run_from_args_with(args, &|| match std::env::current_exe() {
        Ok(exe) => crate::oshooks::remove_os_hooks(&exe),
        Err(_) => (Vec::new(), vec!["this program".into()]),
    })
}

/// [`run_from_args`] with the operating-system clean-up replaceable (tests).
pub fn run_from_args_with(
    args: &[String],
    hooks: &dyn Fn() -> (Vec<String>, Vec<String>),
) -> Option<i32> {
    let pos = args.iter().position(|a| a == "--uninstall-cleanup")?;
    let rest = &args[pos + 1..];
    let choices = Choices {
        models: rest.iter().any(|a| a == "--models"),
        basalt: rest.iter().any(|a| a == "--basalt"),
        data: rest.iter().any(|a| a == "--data"),
    };
    let want_hooks = rest.iter().any(|a| a == "--hooks");
    let ini = rest.iter().find(|a| !a.starts_with("--"));
    let wants_folders = choices.models || choices.basalt || choices.data;
    if ini.is_none() && !(want_hooks && !wants_folders) {
        return Some(2);
    }
    let mut code = 0;
    if want_hooks {
        let (_, failed) = hooks();
        if !failed.is_empty() {
            code = 1;
        }
    }
    if wants_folders {
        match read_ini(Path::new(ini?)) {
            Ok(folders) => {
                let report = cleanup(&folders, choices);
                if !report.skipped.is_empty() {
                    code = 1;
                }
            }
            Err(_) => return Some(2),
        }
    }
    Some(code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::download::{manifest_add, manifest_read};

    fn put(dir: &Path, rel: &str) {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b"x").unwrap();
    }

    struct Setup {
        _tmp: tempfile::TempDir,
        f: Folders,
    }

    fn setup() -> Setup {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Onyx Studio");
        let f = Folders {
            basalt: root.join("basalt"),
            models: root.join("models"),
            data: root.join("data"),
        };
        put(&f.basalt, "current.json");
        put(&f.basalt, "0.8.0/bin/basalt.exe");
        put(&f.basalt, "0.8.0/onyx-runtime.json");
        put(&f.models, "Qwen-Basalt/Qwen-01.basalt");
        put(&f.models, "Qwen-Basalt/Qwen-02.basalt");
        put(&f.models, "Qwen-Basalt/Qwen-03.basalt.part");
        put(&f.models, "Mine/mine.basalt");
        manifest_add(
            &f.models,
            &[
                "Qwen-Basalt/Qwen-01.basalt".into(),
                "Qwen-Basalt/Qwen-02.basalt".into(),
                "Qwen-Basalt/Qwen-03.basalt".into(),
            ],
        )
        .unwrap();
        put(&f.data, "config/settings.json");
        put(&f.data, "chats/a.json");
        crate::paths::write_uninstall_ini(&f.data, &f.basalt, &f.models).unwrap();
        Setup { _tmp: tmp, f }
    }

    #[test]
    fn p27_reads_the_ini_the_app_writes() {
        let s = setup();
        let got = read_ini(&crate::paths::uninstall_ini_file(&s.f.data)).unwrap();
        assert_eq!(got, s.f);
        assert!(read_ini(&s._tmp.path().join("nope.ini")).is_err());
    }

    #[test]
    fn p27_models_removes_only_listed_files_and_partials_and_keeps_your_own() {
        let s = setup();
        let r = cleanup(
            &s.f,
            Choices {
                models: true,
                ..Default::default()
            },
        );
        assert!(!s.f.models.join("Qwen-Basalt").exists());
        assert!(
            s.f.models.join("Mine/mine.basalt").exists(),
            "a model you added yourself stays"
        );
        assert!(!s.f.models.join(MANIFEST_NAME).exists());
        assert!(
            s.f.models.exists(),
            "folder is kept while it holds your own files"
        );
        assert!(r.skipped.is_empty(), "{r:?}");
        // untouched: engine and chats
        assert!(s.f.basalt.join("current.json").exists() && s.f.data.join("chats/a.json").exists());
    }

    #[test]
    fn p27_models_folder_goes_when_nothing_else_is_in_it() {
        let s = setup();
        std::fs::remove_dir_all(s.f.models.join("Mine")).unwrap();
        cleanup(
            &s.f,
            Choices {
                models: true,
                ..Default::default()
            },
        );
        assert!(!s.f.models.exists());
    }

    #[test]
    fn p27_list_entries_that_try_to_leave_the_folder_are_ignored() {
        let s = setup();
        let outside = s._tmp.path().join("outside.txt");
        std::fs::write(&outside, b"keep me").unwrap();
        let list = s.f.models.join(MANIFEST_NAME);
        let mut text = std::fs::read_to_string(&list).unwrap();
        text.push_str("../../outside.txt\n/etc/passwd\nC:/Windows/x.dll\nMine/../../outside.txt\n");
        std::fs::write(&list, text).unwrap();
        let r = cleanup(
            &s.f,
            Choices {
                models: true,
                ..Default::default()
            },
        );
        assert!(outside.exists());
        assert!(r.skipped.iter().any(|m| m.contains("not a safe path")));
    }

    #[cfg(unix)]
    #[test]
    fn p27_a_linked_folder_is_never_followed() {
        let s = setup();
        let elsewhere = s._tmp.path().join("elsewhere");
        put(&elsewhere, "precious.basalt");
        std::os::unix::fs::symlink(&elsewhere, s.f.models.join("Linked")).unwrap();
        let list = s.f.models.join(MANIFEST_NAME);
        let mut text = std::fs::read_to_string(&list).unwrap();
        text.push_str("Linked/precious.basalt\n");
        std::fs::write(&list, text).unwrap();
        cleanup(
            &s.f,
            Choices {
                models: true,
                ..Default::default()
            },
        );
        assert!(elsewhere.join("precious.basalt").exists());
        // a models folder that is itself a link is refused
        let alias = s._tmp.path().join("alias");
        std::os::unix::fs::symlink(&s.f.models, &alias).unwrap();
        let r = cleanup(
            &Folders {
                models: alias,
                ..s.f.clone()
            },
            Choices {
                models: true,
                ..Default::default()
            },
        );
        assert!(r.removed.is_empty() && !r.skipped.is_empty());
    }

    #[test]
    fn p27_basalt_goes_only_when_it_holds_onyxs_current_json() {
        let s = setup();
        let other = s._tmp.path().join("Other Tool");
        put(&other, "bin/tool.exe");
        let r = cleanup(
            &Folders {
                basalt: other.clone(),
                ..s.f.clone()
            },
            Choices {
                basalt: true,
                ..Default::default()
            },
        );
        assert!(other.join("bin/tool.exe").exists());
        assert!(r.skipped.iter().any(|m| m.contains("not Onyx Studio's")));
        cleanup(
            &s.f,
            Choices {
                basalt: true,
                ..Default::default()
            },
        );
        assert!(!s.f.basalt.exists());
        assert!(s.f.models.join("Qwen-Basalt/Qwen-01.basalt").exists());
    }

    #[test]
    fn p27_chats_and_settings_are_removed_only_when_ticked() {
        let s = setup();
        cleanup(
            &s.f,
            Choices {
                models: true,
                basalt: true,
                data: false,
            },
        );
        assert!(s.f.data.join("chats/a.json").exists());
        cleanup_with(
            &s.f,
            Choices {
                data: true,
                ..Default::default()
            },
            &|_| true,
        );
        assert!(!s.f.data.exists());
    }

    #[test]
    fn p27_kept_models_inside_the_data_folder_survive_removing_chats() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("Onyx/data");
        let f = Folders {
            basalt: data.join("basalt"),
            models: data.join("models"),
            data: data.clone(),
        };
        put(&f.models, "R/a.basalt");
        put(&f.basalt, "current.json");
        put(&data, "config/settings.json");
        put(&data, "chats/a.json");
        cleanup(
            &f,
            Choices {
                data: true,
                ..Default::default()
            },
        );
        assert!(f.models.join("R/a.basalt").exists() && f.basalt.join("current.json").exists());
        assert!(!data.join("chats").exists() && !data.join("config").exists());
    }

    #[test]
    fn p27_a_basalt_folder_you_picked_keeps_everything_that_is_not_onyxs() {
        let s = setup();
        put(&s.f.basalt, "my-notes.txt");
        put(&s.f.basalt, "Other Tool/tool.exe");
        put(&s.f.basalt, "0.9.0.unpacking/half.bin");
        put(&s.f.basalt, "current.json.tmp");
        put(&s.f.basalt, "0.7.0/onyx-runtime.json");
        cleanup(
            &s.f,
            Choices {
                basalt: true,
                ..Default::default()
            },
        );
        assert!(s.f.basalt.join("my-notes.txt").exists());
        assert!(s.f.basalt.join("Other Tool/tool.exe").exists());
        for gone in [
            "current.json",
            "current.json.tmp",
            "0.8.0",
            "0.7.0",
            "0.9.0.unpacking",
        ] {
            assert!(!s.f.basalt.join(gone).exists(), "{gone} should be removed");
        }
        assert!(s.f.basalt.exists(), "still holds the user's things");
    }

    #[test]
    fn p27_a_data_folder_you_picked_keeps_everything_that_is_not_onyxs() {
        let s = setup();
        put(&s.f.data, "my-project/readme.md");
        put(&s.f.data, "attachments/c/cat.png");
        put(&s.f.data, "logs/basalt.log");
        cleanup_with(
            &s.f,
            Choices {
                data: true,
                ..Default::default()
            },
            &|_| false,
        );
        assert!(s.f.data.join("my-project/readme.md").exists());
        for gone in ["config", "chats", "attachments", "logs"] {
            assert!(!s.f.data.join(gone).exists(), "{gone} should be removed");
        }
        // with nothing else inside, the folder itself goes too
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("Mine/data");
        put(&data, "config/settings.json");
        let f = Folders {
            basalt: data.join("b"),
            models: data.join("m"),
            data: data.clone(),
        };
        cleanup_with(
            &f,
            Choices {
                data: true,
                ..Default::default()
            },
            &|_| false,
        );
        assert!(!data.exists());
    }

    #[test]
    fn p27_the_standard_data_folder_is_recognised_as_onyxs_own() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(!is_default_data_dir(&tmp.path().join("data")));
        if let Ok(standard) = crate::paths::legacy_data_dir() {
            assert!(is_default_data_dir(&standard));
        }
    }

    #[test]
    fn p27_unrelated_folders_and_roots_are_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let plain = tmp.path().join("Documents");
        put(&plain, "thesis.docx");
        let f = Folders {
            basalt: plain.clone(),
            models: plain.clone(),
            data: plain.clone(),
        };
        cleanup(
            &f,
            Choices {
                models: true,
                basalt: true,
                data: true,
            },
        );
        assert!(
            plain.join("thesis.docx").exists(),
            "no config/ and no current.json means it is not ours"
        );
        assert!(!usable_root(Path::new("/")));
        assert!(!usable_root(Path::new("relative/dir")));
        if let Some(b) = directories::BaseDirs::new() {
            assert!(!usable_root(b.home_dir()));
        }
    }

    #[test]
    fn p27_the_installer_command_line() {
        let s = setup();
        let ini = crate::paths::uninstall_ini_file(&s.f.data)
            .display()
            .to_string();
        assert_eq!(run_from_args(&["onyx-studio.exe".into()]), None);
        let code = run_from_args(&[
            "x".into(),
            "--uninstall-cleanup".into(),
            "--models".into(),
            ini.clone(),
        ]);
        assert_eq!(code, Some(0));
        assert!(!s.f.models.join("Qwen-Basalt").exists());
        assert_eq!(
            run_from_args(&["x".into(), "--uninstall-cleanup".into()]),
            Some(2)
        );
        assert_eq!(manifest_read(&s.f.models), Vec::<String>::new());
    }

    #[test]
    fn the_installer_asks_for_the_operating_system_clean_up_only_with_hooks() {
        use std::cell::Cell;
        let calls = Cell::new(0);
        let ok = || {
            calls.set(calls.get() + 1);
            (vec!["onyx command".to_string()], Vec::new())
        };
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        // no ini needed for the hooks alone
        assert_eq!(
            run_from_args_with(&a(&["x", "--uninstall-cleanup", "--hooks"]), &ok),
            Some(0)
        );
        assert_eq!(calls.get(), 1);
        // without --hooks (an update, or nothing ticked) the system is left alone
        assert_eq!(
            run_from_args_with(&a(&["x", "--uninstall-cleanup"]), &ok),
            Some(2)
        );
        assert_eq!(calls.get(), 1);
        // a failure is reported in the exit code
        let bad = || (Vec::new(), vec!["sign-in entry".to_string()]);
        assert_eq!(
            run_from_args_with(&a(&["x", "--uninstall-cleanup", "--hooks"]), &bad),
            Some(1)
        );
        // folders ticked but no ini is still an error
        assert_eq!(
            run_from_args_with(&a(&["x", "--uninstall-cleanup", "--hooks", "--data"]), &ok),
            Some(2)
        );
    }

    // ----- P29: things the user already had are never removed -----

    fn record_adopted(f: &Folders, basalt: Option<&Path>, files: &[PathBuf]) {
        let rec = crate::discover::AdoptedRecord {
            basalt: basalt.map(|p| crate::discover::AdoptedBasalt {
                path: p.to_path_buf(),
                version: "0.8.0".into(),
                exe_sha256: None,
                adopted_at: "now".into(),
            }),
            models: files
                .iter()
                .map(|f| crate::discover::AdoptedModel {
                    id: f.display().to_string(),
                    files: vec![f.clone()],
                    size: 1,
                    catalog_id: None,
                    name: None,
                    official: None,
                })
                .collect(),
        };
        crate::store::save_json(&crate::discover::record_file(&f.data), &rec).unwrap();
    }

    #[test]
    fn p29_uninstall_leaves_an_adopted_basalt_that_sits_in_the_engine_folder() {
        let s = setup();
        // a Basalt the user had, which looks exactly like a version folder Onyx made
        let theirs = s.f.basalt.join("0.7.0");
        put(
            &s.f.basalt,
            &format!("0.7.0/bin/{}", crate::release::basalt_exe()),
        );
        record_adopted(&s.f, Some(&theirs), &[]);
        cleanup(
            &s.f,
            Choices {
                basalt: true,
                ..Default::default()
            },
        );
        assert!(theirs
            .join("bin")
            .join(crate::release::basalt_exe())
            .exists());
        assert!(
            !s.f.basalt.join("0.8.0").exists(),
            "Onyx's own version still goes"
        );
        assert!(!s.f.basalt.join("current.json").exists());
    }

    #[test]
    fn p29_uninstall_never_touches_an_adopted_basalt_elsewhere() {
        let s = setup();
        let theirs = s._tmp.path().join("shy-basalt");
        put(&theirs, &format!("bin/{}", crate::release::basalt_exe()));
        put(&theirs, "my-notes.txt");
        crate::release::write_current_adopted(&s.f.basalt, "0.8.0", &theirs, None).unwrap();
        record_adopted(&s.f, Some(&theirs), &[]);
        cleanup(
            &s.f,
            Choices {
                basalt: true,
                data: true,
                models: true,
            },
        );
        assert!(theirs
            .join("bin")
            .join(crate::release::basalt_exe())
            .exists());
        assert!(theirs.join("my-notes.txt").exists());
        assert!(!theirs.join("current.json").exists());
    }

    #[test]
    fn p29_uninstall_skips_an_adopted_model_even_if_the_list_names_it() {
        let s = setup();
        let mine = s.f.models.join("Qwen-Basalt/Qwen-01.basalt");
        record_adopted(&s.f, None, std::slice::from_ref(&mine));
        let r = cleanup(
            &s.f,
            Choices {
                models: true,
                ..Default::default()
            },
        );
        assert!(mine.exists(), "{r:?}");
        assert!(!s.f.models.join("Qwen-Basalt/Qwen-02.basalt").exists());
    }
}
