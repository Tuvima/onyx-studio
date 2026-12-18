//! P3: set up what Basalt runs on (uv, Python, cuBLAS) and orchestrate the guided install.

use crate::doctor::{run_doctor, DoctorReport};
use crate::error::{OnyxError, Result};
use crate::paths::Locations;
use crate::release::{
    basalt_exe, download_with, fetch_latest_release, http_client, install_archive, platform_key,
    read_current, unpack,
};
use crate::{Progress, ProgressFn};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

/// The pinned uv release Onyx Studio downloads when it has no bundled copy.
pub const UV_VERSION: &str = "0.13.17";

/// SHA-256 of each uv 0.13.17 archive, pinned here (and in `scripts/fetch-uv.mjs`) so a changed or swapped
/// download is refused even if the checksum file next to it was swapped too. Copied from astral-sh/uv's
/// published `.sha256` files; the Linux x64 value was also computed from the downloaded archive.
pub const UV_SHA256: &[(&str, &str)] = &[
    (
        "x86_64-pc-windows-msvc",
        "36f0b1614657755db8782842a627bc56f293a6275cfc5d14fa2d62b215646a55",
    ),
    (
        "aarch64-pc-windows-msvc",
        "7f95115162af9e345304e9b4e3c7a24e0d0e1601220103b4fbffb7c1dd6adfe9",
    ),
    (
        "x86_64-unknown-linux-gnu",
        "aed32e5d7f83da8d91dc5cd266791282eb2c4d0393ae825d26786d1cf72ac55c",
    ),
    (
        "aarch64-unknown-linux-gnu",
        "2eefc2d3869caf3d37b709ac7c06b5edf41fedae286a0c0d98f62ee20f8980b4",
    ),
    (
        "aarch64-apple-darwin",
        "12d7e5283a4107716389940d8b7b9eff3e5e8152edf3cf51b26d3a7b6736b4ab",
    ),
    (
        "x86_64-apple-darwin",
        "eb37547e938896bcaa35fb0d7e52b41cb5f62cf4e41f5ea5cc676216e8ef25ff",
    ),
];

/// The pinned SHA-256 for a uv target name (for example `x86_64-unknown-linux-gnu`).
pub fn uv_pinned_sha256(target: &str) -> Option<&'static str> {
    UV_SHA256
        .iter()
        .find(|(t, _)| *t == target)
        .map(|(_, h)| *h)
}

fn uv_exe_name() -> &'static str {
    if cfg!(windows) {
        "uv.exe"
    } else {
        "uv"
    }
}

// ---------- setup log ----------

/// Append-only setup log at `<app data>/logs/setup.log`.
pub struct SetupLog {
    path: PathBuf,
}

impl SetupLog {
    /// Opens (creating folders) the log at `<app>/logs/setup.log`.
    pub fn open(app_dir: &Path) -> Result<Self> {
        let dir = app_dir.join("logs");
        std::fs::create_dir_all(&dir)?;
        Ok(SetupLog {
            path: dir.join("setup.log"),
        })
    }

    /// Adds a line (best effort).
    pub fn line(&self, text: &str) {
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
        {
            let _ = writeln!(f, "[{}] {}", crate::release::utc_now_iso(), text);
        }
    }

    /// Where the log lives.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

// ---------- uv ----------

/// Looks for uv: the bundled sidecar first, then `<app data>/tools/`. Never PATH: a uv found there could be
/// any program.
pub fn find_uv(sidecar: Option<&Path>, app_dir: &Path) -> Option<PathBuf> {
    if let Some(s) = sidecar {
        if s.is_file() {
            return Some(s.to_path_buf());
        }
    }
    let tools = app_dir.join("tools").join(uv_exe_name());
    if tools.is_file() {
        return Some(tools);
    }
    None
}

/// uv's download target name for a platform key, and whether it is a zip.
pub fn uv_target(platform: &str) -> Option<(&'static str, bool)> {
    match platform {
        "windows-x64" => Some(("x86_64-pc-windows-msvc", true)),
        "windows-arm64" => Some(("aarch64-pc-windows-msvc", true)),
        "linux-x64" => Some(("x86_64-unknown-linux-gnu", false)),
        "linux-arm64" => Some(("aarch64-unknown-linux-gnu", false)),
        _ => None,
    }
}

/// Archive and checksum addresses for uv.
pub fn uv_urls(version: &str, platform: &str) -> Option<(String, String)> {
    let (target, zip) = uv_target(platform)?;
    let ext = if zip { "zip" } else { "tar.gz" };
    let archive =
        format!("https://github.com/astral-sh/uv/releases/download/{version}/uv-{target}.{ext}");
    let sha = format!("{archive}.sha256");
    Some((archive, sha))
}

/// Reads the hash from a `.sha256` file ("<hash>  <name>" or "<hash> *<name>" or just the hash).
pub fn parse_sha256_file(text: &str, file_name: Option<&str>) -> Option<String> {
    for line in text.lines() {
        let mut it = line.split_whitespace();
        let hash = it.next()?;
        if hash.len() != 64 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        match (file_name, it.next()) {
            (Some(want), Some(name)) if name.trim_start_matches('*') != want => continue,
            _ => return Some(hash.to_ascii_lowercase()),
        }
    }
    None
}

/// Downloads the pinned uv into `<app data>/tools/`, checking it against the SHA-256 pinned in this program
/// (not one fetched from the same place). No install scripts.
pub async fn install_uv(app_dir: &Path, progress: ProgressFn<'_>) -> Result<PathBuf> {
    let platform = platform_key();
    let (archive_url, _) = uv_urls(UV_VERSION, &platform).ok_or_else(|| {
        OnyxError::Unsupported(
            "This computer can't run uv, which Onyx Studio needs for the Basalt host.".into(),
        )
    })?;
    let client = http_client()?;
    let hash = uv_target(&platform)
        .and_then(|(target, _)| uv_pinned_sha256(target))
        .ok_or(OnyxError::Damaged)?
        .to_string();
    let tools = app_dir.join("tools");
    std::fs::create_dir_all(&tools)?;
    let file_name = archive_url
        .rsplit('/')
        .next()
        .unwrap_or("uv-archive")
        .to_string();
    let archive = tools.join(&file_name);
    download_with(
        &client,
        &archive_url,
        &archive,
        None,
        &hash,
        progress,
        "uv",
        "Downloading the Python tool (uv)",
    )
    .await?;
    let tmp = tools.join("uv-unpack");
    if tmp.exists() {
        std::fs::remove_dir_all(&tmp)?;
    }
    unpack(&archive, &tmp)?;
    let found = find_file(&tmp, uv_exe_name(), 3)
        .ok_or_else(|| OnyxError::Unpack("uv was not in its download".into()))?;
    let dest = tools.join(uv_exe_name());
    std::fs::copy(&found, &dest)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o755))?;
    }
    let _ = std::fs::remove_dir_all(&tmp);
    let _ = std::fs::remove_file(&archive);
    Ok(dest)
}

fn find_file(dir: &Path, name: &str, depth: u32) -> Option<PathBuf> {
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        if p.is_file() && e.file_name() == name {
            return Some(p);
        }
        if depth > 0 && p.is_dir() {
            if let Some(f) = find_file(&p, name, depth - 1) {
                return Some(f);
            }
        }
    }
    None
}

// ---------- running tools ----------

async fn run_logged(cmd: &mut tokio::process::Command, log: &SetupLog, what: &str) -> Result<()> {
    log.line(&format!("run: {what}"));
    cmd.stdin(std::process::Stdio::null());
    let out = crate::proc::output(cmd)
        .await
        .map_err(|e| OnyxError::Tool(format!("{what} could not start ({e})")))?;
    log.line(&String::from_utf8_lossy(&out.stdout));
    log.line(&String::from_utf8_lossy(&out.stderr));
    if out.status.success() {
        Ok(())
    } else {
        let tail: Vec<String> = String::from_utf8_lossy(&out.stderr)
            .lines()
            .rev()
            .take(3)
            .map(String::from)
            .collect();
        Err(OnyxError::Tool(format!(
            "{what} did not finish. {}",
            tail.into_iter().rev().collect::<Vec<_>>().join(" ")
        )))
    }
}

fn emit(progress: ProgressFn<'_>, stage: &str, done: u64, total: u64, message: &str) {
    progress(Progress::new("install", stage, done, total, message));
}

// ---------- Python ----------

/// Runs `uv sync` in the Basalt folder (copies packages instead of linking, so the install stays self-contained).
/// Skipped when an earlier run finished.
pub async fn setup_python(
    basalt_dir: &Path,
    uv: &Path,
    log: &SetupLog,
    progress: ProgressFn<'_>,
) -> Result<()> {
    let marker = basalt_dir.join(".onyx-python-ok");
    if marker.is_file() && basalt_dir.join(".venv").is_dir() {
        log.line("python: already set up, skipping");
        return Ok(());
    }
    emit(
        progress,
        "python",
        0,
        1,
        "Setting up Python (this downloads a few hundred MB the first time)",
    );
    let mut cmd = tokio::process::Command::new(uv);
    cmd.arg("sync")
        .current_dir(basalt_dir)
        .env("UV_LINK_MODE", "copy");
    run_logged(&mut cmd, log, "uv sync").await?;
    std::fs::write(&marker, b"ok")?;
    emit(progress, "python", 1, 1, "Python is ready");
    Ok(())
}

// ---------- cuBLAS ----------

/// What setup recorded for starting Basalt (read by the server code).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeFile {
    pub ld_library_path: String,
}

/// Where cuBLAS ended up inside the side environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CublasLocation {
    /// Windows: the folder holding the two DLLs.
    WindowsBin(PathBuf),
    /// Linux: the folder holding `libcublas.so.13`.
    LinuxLib(PathBuf),
}

/// Finds the cuBLAS files under a `site-packages` folder.
pub fn locate_cublas(site_packages: &Path, windows: bool) -> Option<CublasLocation> {
    if windows {
        let cands = [
            "nvidia/cu13/bin/x86_64",
            "nvidia/cu13/bin/arm64",
            "nvidia/cu13/bin",
            "nvidia/cublas/bin",
        ];
        cands
            .iter()
            .map(|c| site_packages.join(c))
            .find(|d| d.join("cublas64_13.dll").is_file() && d.join("cublasLt64_13.dll").is_file())
            .map(CublasLocation::WindowsBin)
    } else {
        ["nvidia/cu13/lib", "nvidia/cublas/lib"]
            .iter()
            .map(|c| site_packages.join(c))
            .find(|d| d.join("libcublas.so.13").exists())
            .map(CublasLocation::LinuxLib)
    }
}

/// The side environment's `site-packages` folder.
pub fn venv_site_packages(venv: &Path, windows: bool) -> Option<PathBuf> {
    if windows {
        let p = venv.join("Lib").join("site-packages");
        return p.is_dir().then_some(p);
    }
    let lib = venv.join("lib");
    for e in std::fs::read_dir(&lib).ok()?.flatten() {
        if e.file_name().to_string_lossy().starts_with("python3") {
            let p = e.path().join("site-packages");
            if p.is_dir() {
                return Some(p);
            }
        }
    }
    None
}

/// Places the cuBLAS files where Basalt will find them: next to `basalt.exe` on Windows,
/// or recorded in `onyx-runtime.json` for `LD_LIBRARY_PATH` on Linux.
pub fn place_cublas(basalt_dir: &Path, site_packages: &Path, windows: bool) -> Result<()> {
    match locate_cublas(site_packages, windows) {
        Some(CublasLocation::WindowsBin(dir)) => {
            let bin = basalt_dir.join("bin");
            std::fs::create_dir_all(&bin)?;
            for name in ["cublas64_13.dll", "cublasLt64_13.dll"] {
                std::fs::copy(dir.join(name), bin.join(name))?;
            }
            Ok(())
        }
        Some(CublasLocation::LinuxLib(dir)) => {
            let rt = RuntimeFile {
                ld_library_path: dir.to_string_lossy().to_string(),
            };
            std::fs::write(
                basalt_dir.join("onyx-runtime.json"),
                serde_json::to_vec_pretty(&rt)?,
            )?;
            Ok(())
        }
        None => Err(OnyxError::Tool(
            "the cuBLAS download did not contain the files Basalt needs".into(),
        )),
    }
}

fn cublas_done(basalt_dir: &Path, windows: bool) -> bool {
    if windows {
        basalt_dir.join("bin/cublas64_13.dll").is_file()
            && basalt_dir.join("bin/cublasLt64_13.dll").is_file()
    } else {
        basalt_dir.join("onyx-runtime.json").is_file()
    }
}

/// Installs cuBLAS 13 from the `nvidia-cublas` wheel into a side environment (no CUDA toolkit needed).
pub async fn setup_cublas(
    basalt_dir: &Path,
    uv: &Path,
    log: &SetupLog,
    progress: ProgressFn<'_>,
) -> Result<()> {
    let windows = cfg!(windows);
    if cublas_done(basalt_dir, windows) {
        log.line("cublas: already set up, skipping");
        return Ok(());
    }
    emit(
        progress,
        "cublas",
        0,
        1,
        "Getting the graphics math library (cuBLAS)",
    );
    let venv = basalt_dir.join(".cublas-venv");
    if !venv.is_dir() {
        let mut cmd = tokio::process::Command::new(uv);
        cmd.arg("venv")
            .arg(&venv)
            .current_dir(basalt_dir)
            .env("UV_LINK_MODE", "copy");
        run_logged(&mut cmd, log, "uv venv").await?;
    }
    let python = if windows {
        venv.join("Scripts").join("python.exe")
    } else {
        venv.join("bin").join("python")
    };
    let mut cmd = tokio::process::Command::new(uv);
    cmd.args(["pip", "install", "--python"])
        .arg(&python)
        .arg("nvidia-cublas>=13,<14")
        .current_dir(basalt_dir)
        .env("UV_LINK_MODE", "copy");
    run_logged(&mut cmd, log, "uv pip install nvidia-cublas").await?;
    let site = venv_site_packages(&venv, windows)
        .ok_or_else(|| OnyxError::Tool("the cuBLAS environment has no packages folder".into()))?;
    place_cublas(basalt_dir, &site, windows)?;
    emit(progress, "cublas", 1, 1, "cuBLAS is ready");
    Ok(())
}

/// Environment variables Basalt needs at run time (`LD_LIBRARY_PATH` for cuBLAS on Linux).
pub fn runtime_env(basalt_dir: &Path) -> Vec<(String, String)> {
    let Ok(bytes) = std::fs::read(basalt_dir.join("onyx-runtime.json")) else {
        return Vec::new();
    };
    let Ok(rt) = serde_json::from_slice::<RuntimeFile>(&bytes) else {
        return Vec::new();
    };
    let joined = match std::env::var("LD_LIBRARY_PATH") {
        Ok(existing) if !existing.is_empty() => format!("{}:{existing}", rt.ld_library_path),
        _ => rt.ld_library_path,
    };
    vec![("LD_LIBRARY_PATH".into(), joined)]
}

// ---------- status and install ----------

/// Whether Basalt is installed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallStatus {
    pub installed: bool,
    pub version: Option<String>,
    pub path: Option<PathBuf>,
    /// The last health check passed.
    pub doctor_ok: bool,
    /// P29: this is the user's own Basalt (found on this PC), not one Onyx Studio installed.
    #[serde(default)]
    pub adopted: bool,
}

/// Reads the install status from `current.json` and the last health check.
pub fn get_install_status(basalt_root: &Path) -> InstallStatus {
    match read_current(basalt_root) {
        Some(cur) if cur.path.join("bin").join(basalt_exe()).is_file() => {
            let doctor_ok = if cur.adopted {
                cur.doctor_ok.unwrap_or(true)
            } else {
                std::fs::read(cur.path.join("onyx-doctor.json"))
                    .ok()
                    .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
                    .and_then(|v| v.get("ok").and_then(|o| o.as_bool()))
                    .unwrap_or(false)
            };
            InstallStatus {
                installed: true,
                version: Some(cur.version),
                path: Some(cur.path),
                doctor_ok,
                adopted: cur.adopted,
            }
        }
        _ => InstallStatus {
            installed: false,
            version: None,
            path: None,
            doctor_ok: false,
            adopted: false,
        },
    }
}

/// The guided install: release, download, unpack, uv, Python, cuBLAS, health check.
/// Every stage skips itself when already done, so a failed install can simply be run again.
pub async fn install_basalt(
    locations: &Locations,
    progress: ProgressFn<'_>,
) -> Result<DoctorReport> {
    install_basalt_with(locations, None, progress).await
}

/// [`install_basalt`] with a bundled uv path (the Tauri sidecar, from P11).
pub async fn install_basalt_with(
    locations: &Locations,
    uv_sidecar: Option<&Path>,
    progress: ProgressFn<'_>,
) -> Result<DoctorReport> {
    let log = SetupLog::open(&locations.app)?;
    log.line("install started");
    let result = install_inner(locations, uv_sidecar, &log, progress).await;
    match &result {
        Ok(_) => log.line("install finished"),
        Err(e) => log.line(&format!("install stopped: {e}")),
    }
    result
}

async fn install_inner(
    locations: &Locations,
    uv_sidecar: Option<&Path>,
    log: &SetupLog,
    progress: ProgressFn<'_>,
) -> Result<DoctorReport> {
    std::fs::create_dir_all(&locations.basalt)?;
    std::fs::create_dir_all(&locations.models)?;

    // 1-3: release, download, unpack
    let status = get_install_status(&locations.basalt);
    if status.adopted {
        // The user's own Basalt: Onyx never installs into it. Just look at it again, writing nothing.
        let path = status.path.clone().unwrap_or_default();
        log.line("using the user's own Basalt; nothing is installed or changed there");
        let report = crate::doctor::run_doctor_readonly(&path, &locations.models, &[]).await?;
        crate::release::set_current_doctor_ok(&locations.basalt, report.ok);
        return Ok(report);
    }
    let basalt_dir = if let (true, Some(path)) = (status.installed, status.path.clone()) {
        log.line(&format!(
            "basalt {} already unpacked, skipping download",
            status.version.unwrap_or_default()
        ));
        path
    } else {
        emit(
            progress,
            "release",
            0,
            1,
            "Finding the latest Basalt release",
        );
        let release = fetch_latest_release().await?;
        let manifest = &release.manifest;
        let platform = platform_key();
        let asset = manifest.asset_for(&platform).ok_or_else(|| {
            OnyxError::Unsupported(format!("Basalt has no download for this computer ({platform}). You can use a host PC or cloud AI instead."))
        })?;
        let url = release.urls.get(&asset.name).ok_or_else(|| {
            OnyxError::BadRelease(format!("the release has no file named {}", asset.name))
        })?;
        emit(
            progress,
            "release",
            1,
            1,
            &format!("Basalt {} found and verified", manifest.version),
        );
        let archive = locations.app.join("downloads").join(&asset.name);
        log.line(&format!(
            "downloading {} ({} bytes)",
            asset.name, asset.size
        ));
        download_with(
            &http_client()?,
            url,
            &archive,
            Some(asset.size),
            &asset.sha256,
            progress,
            "download",
            "Downloading Basalt",
        )
        .await?;
        emit(progress, "unpack", 0, 1, "Unpacking Basalt");
        let dir = install_archive(&archive, &locations.basalt, &manifest.version)?;
        let _ = std::fs::remove_file(&archive);
        emit(progress, "unpack", 1, 1, "Basalt is unpacked");
        dir
    };

    // 4: uv
    let uv = match find_uv(uv_sidecar, &locations.app) {
        Some(p) => p,
        None => install_uv(&locations.app, progress).await?,
    };
    log.line(&format!("uv: {}", uv.display()));

    // 5-6: Python and cuBLAS
    setup_python(&basalt_dir, &uv, log, progress).await?;
    setup_cublas(&basalt_dir, &uv, log, progress).await?;

    // 7: health check
    emit(progress, "doctor", 0, 1, "Checking that everything works");
    let report = run_doctor(&basalt_dir, &locations.models, &runtime_env(&basalt_dir)).await?;
    emit(
        progress,
        "doctor",
        1,
        1,
        if report.ok {
            "Everything checks out"
        } else {
            "Basalt found a problem"
        },
    );
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(p: &Path) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b"x").unwrap();
    }

    #[test]
    fn find_uv_prefers_sidecar_then_tools_dir() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("app");
        let tools = app.join("tools").join(uv_exe_name());
        let sidecar = dir.path().join("sidecar-uv");
        touch(&tools);
        assert_eq!(find_uv(None, &app).unwrap(), tools);
        touch(&sidecar);
        assert_eq!(find_uv(Some(&sidecar), &app).unwrap(), sidecar);
        // a sidecar path that does not exist falls through
        assert_eq!(
            find_uv(Some(&dir.path().join("nope")), &app).unwrap(),
            tools
        );
    }

    #[test]
    fn m6_find_uv_ignores_path() {
        let dir = tempfile::tempdir().unwrap();
        let on_path = dir.path().join("bin");
        touch(&on_path.join(uv_exe_name()));
        let old = std::env::var_os("PATH").unwrap_or_default();
        let mut parts = vec![on_path];
        parts.extend(std::env::split_paths(&old));
        std::env::set_var("PATH", std::env::join_paths(parts).unwrap());
        let found = find_uv(None, &dir.path().join("app"));
        std::env::set_var("PATH", old);
        assert!(found.is_none(), "{found:?}");
    }

    #[test]
    fn m6_every_uv_download_has_a_pinned_hash_matching_the_fetch_script() {
        let script = include_str!("../../../scripts/fetch-uv.mjs");
        for p in ["windows-x64", "windows-arm64", "linux-x64", "linux-arm64"] {
            let (target, _) = uv_target(p).unwrap();
            assert!(uv_pinned_sha256(target).is_some(), "{target}");
        }
        assert_eq!(UV_SHA256.len(), 6);
        for (target, hash) in UV_SHA256 {
            assert_eq!(hash.len(), 64);
            assert!(hash
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
            assert!(
                script.contains(target) && script.contains(hash),
                "script lacks {target}"
            );
        }
        assert_eq!(
            uv_pinned_sha256("x86_64-unknown-linux-gnu").unwrap(),
            "aed32e5d7f83da8d91dc5cd266791282eb2c4d0393ae825d26786d1cf72ac55c"
        );
    }

    #[test]
    fn uv_urls_are_pinned_github_release_files() {
        let (a, s) = uv_urls("0.13.17", "windows-x64").unwrap();
        assert_eq!(a, "https://github.com/astral-sh/uv/releases/download/0.13.17/uv-x86_64-pc-windows-msvc.zip");
        assert_eq!(s, format!("{a}.sha256"));
        let (a, _) = uv_urls("0.13.17", "linux-x64").unwrap();
        assert!(a.ends_with("uv-x86_64-unknown-linux-gnu.tar.gz"));
        assert!(uv_urls("0.13.17", "linux-arm64")
            .unwrap()
            .0
            .contains("aarch64-unknown-linux-gnu"));
        assert!(uv_urls("0.13.17", "macos-arm64").is_none());
        assert_eq!(UV_VERSION, "0.13.17");
    }

    #[test]
    fn sha256_file_parsing() {
        let h = "ab".repeat(32);
        assert_eq!(
            parse_sha256_file(&format!("{h}  uv-x.zip\n"), None).unwrap(),
            h
        );
        assert_eq!(
            parse_sha256_file(&format!("{h} *uv-x.zip"), Some("uv-x.zip")).unwrap(),
            h
        );
        assert!(parse_sha256_file(&format!("{h}  other.zip"), Some("uv-x.zip")).is_none());
        assert_eq!(parse_sha256_file(&h, None).unwrap(), h);
        assert!(parse_sha256_file("nothing here", None).is_none());
    }

    #[test]
    fn locates_windows_cublas_in_either_layout() {
        let dir = tempfile::tempdir().unwrap();
        let site = dir.path().join("Lib/site-packages");
        assert!(locate_cublas(&site, true).is_none());
        touch(&site.join("nvidia/cublas/bin/cublas64_13.dll"));
        touch(&site.join("nvidia/cublas/bin/cublasLt64_13.dll"));
        assert_eq!(
            locate_cublas(&site, true),
            Some(CublasLocation::WindowsBin(site.join("nvidia/cublas/bin")))
        );
        // the preferred layout wins when present
        touch(&site.join("nvidia/cu13/bin/x86_64/cublas64_13.dll"));
        touch(&site.join("nvidia/cu13/bin/x86_64/cublasLt64_13.dll"));
        assert_eq!(
            locate_cublas(&site, true),
            Some(CublasLocation::WindowsBin(
                site.join("nvidia/cu13/bin/x86_64")
            ))
        );
    }

    #[test]
    fn windows_cublas_dlls_are_copied_next_to_basalt() {
        let dir = tempfile::tempdir().unwrap();
        let site = dir.path().join("site");
        touch(&site.join("nvidia/cu13/bin/x86_64/cublas64_13.dll"));
        touch(&site.join("nvidia/cu13/bin/x86_64/cublasLt64_13.dll"));
        let basalt = dir.path().join("basalt");
        place_cublas(&basalt, &site, true).unwrap();
        assert!(
            basalt.join("bin/cublas64_13.dll").is_file()
                && basalt.join("bin/cublasLt64_13.dll").is_file()
        );
        assert!(cublas_done(&basalt, true));
    }

    #[test]
    fn linux_cublas_is_recorded_for_ld_library_path() {
        let dir = tempfile::tempdir().unwrap();
        let site = dir.path().join("site");
        touch(&site.join("nvidia/cu13/lib/libcublas.so.13"));
        let basalt = dir.path().join("basalt");
        std::fs::create_dir_all(&basalt).unwrap();
        place_cublas(&basalt, &site, false).unwrap();
        let env = runtime_env(&basalt);
        assert_eq!(env[0].0, "LD_LIBRARY_PATH");
        assert!(env[0]
            .1
            .starts_with(site.join("nvidia/cu13/lib").to_str().unwrap()));
        let raw: serde_json::Value =
            serde_json::from_slice(&std::fs::read(basalt.join("onyx-runtime.json")).unwrap())
                .unwrap();
        assert!(raw.get("ld_library_path").is_some());
        assert!(runtime_env(dir.path()).is_empty());
    }

    #[test]
    fn missing_cublas_files_are_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert!(place_cublas(dir.path(), dir.path(), false).is_err());
    }

    #[test]
    fn install_status_reads_current_json() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("basalt");
        assert!(!get_install_status(&root).installed);
        let v = root.join("0.8.0");
        touch(&v.join("bin").join(basalt_exe()));
        crate::release::write_current(&root, "0.8.0", &v).unwrap();
        let s = get_install_status(&root);
        assert!(s.installed && !s.doctor_ok);
        assert_eq!(s.version.as_deref(), Some("0.8.0"));
        std::fs::write(v.join("onyx-doctor.json"), r#"{"ok":true}"#).unwrap();
        assert!(get_install_status(&root).doctor_ok);
        let json = serde_json::to_value(&s).unwrap();
        assert!(json.get("doctorOk").is_some());
    }

    #[cfg(unix)]
    fn fake_uv(dir: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let uv = dir.join("fake-uv");
        let script = r#"#!/bin/sh
echo "$@ link=$UV_LINK_MODE cwd=$(pwd)" >> "$(dirname "$0")/uv-calls.txt"
case "$1" in
  sync) mkdir -p .venv ;;
  venv) mkdir -p "$2/lib/python3.12/site-packages/nvidia/cu13/lib" && touch "$2/lib/python3.12/site-packages/nvidia/cu13/lib/libcublas.so.13" ;;
esac
exit 0
"#;
        std::fs::write(&uv, script).unwrap();
        std::fs::set_permissions(&uv, std::fs::Permissions::from_mode(0o755)).unwrap();
        uv
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn python_and_cublas_setup_run_uv_and_are_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let uv = fake_uv(dir.path());
        let log_file = dir.path().join("uv-calls.txt");
        let basalt = dir.path().join("basalt");
        std::fs::create_dir_all(&basalt).unwrap();
        let log = SetupLog::open(dir.path()).unwrap();
        let noop = |_: Progress| {};
        setup_python(&basalt, &uv, &log, &noop).await.unwrap();
        setup_cublas(&basalt, &uv, &log, &noop).await.unwrap();
        let calls = std::fs::read_to_string(&log_file).unwrap();
        assert!(calls.contains("sync link=copy"), "{calls}");
        assert!(calls.contains("pip install --python"));
        assert!(calls.contains("nvidia-cublas>=13,<14"));
        assert!(basalt.join("onyx-runtime.json").is_file());
        // second run does nothing
        let before = calls.lines().count();
        setup_python(&basalt, &uv, &log, &noop).await.unwrap();
        setup_cublas(&basalt, &uv, &log, &noop).await.unwrap();
        assert_eq!(
            std::fs::read_to_string(&log_file).unwrap().lines().count(),
            before
        );
        assert!(std::fs::read_to_string(log.path())
            .unwrap()
            .contains("already set up"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_failing_uv_gives_a_plain_error() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let uv = dir.path().join("bad-uv");
        std::fs::write(&uv, "#!/bin/sh\necho 'no network' >&2\nexit 2\n").unwrap();
        std::fs::set_permissions(&uv, std::fs::Permissions::from_mode(0o755)).unwrap();
        let basalt = dir.path().join("b");
        std::fs::create_dir_all(&basalt).unwrap();
        let log = SetupLog::open(dir.path()).unwrap();
        let err = setup_python(&basalt, &uv, &log, &|_| {}).await.unwrap_err();
        assert!(matches!(err, OnyxError::Tool(_)));
        assert!(err.message().contains("no network"));
        assert!(!basalt.join(".onyx-python-ok").exists());
    }
}
