//! P2: find, verify, download and unpack a Basalt release.

use crate::error::{OnyxError, Result};
use crate::{Progress, ProgressFn};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use tokio::io::AsyncWriteExt;

/// Basalt's pinned release-signing public key (docs/reference/basalt/release-manifest.md).
pub const BASALT_PUBLIC_KEY: &str = "RWRhA2IaIZdjqpYwsI09d0kn79OedZqql6BE0BIpxuM49IRvLdET+a65";
/// GitHub API address of Basalt's latest release.
pub const LATEST_RELEASE_URL: &str = "https://api.github.com/repos/jesdga95/basalt/releases/latest";
/// Direct download base for the latest release (no API rate limit).
pub const LATEST_DOWNLOAD_BASE: &str =
    "https://github.com/jesdga95/basalt/releases/latest/download";
/// Download base for a tagged release; asset names are appended.
pub const TAG_DOWNLOAD_BASE: &str = "https://github.com/jesdga95/basalt/releases/download";

/// One archive in the release manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asset {
    pub name: String,
    pub platform: String,
    pub size: u64,
    pub sha256: String,
    #[serde(default)]
    pub cuda_version: Option<String>,
}

/// Basalt's signed `release.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub schema: u32,
    pub version: String,
    pub tag: String,
    pub commit: String,
    pub min_driver: u32,
    pub assets: Vec<Asset>,
    /// Release notes, when Basalt's `release.json` carries them (P17 shows them under "What's new").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

impl Manifest {
    /// The archive built for this computer.
    pub fn asset_for(&self, platform: &str) -> Option<&Asset> {
        self.assets.iter().find(|a| a.platform == platform)
    }
}

/// A verified manifest plus where each release file can be downloaded from.
#[derive(Debug, Clone)]
pub struct Release {
    pub manifest: Manifest,
    /// Asset file name to download address.
    pub urls: HashMap<String, String>,
}

/// `windows-x64`, `linux-x64`, `linux-arm64` or `windows-arm64`.
pub fn platform_key() -> String {
    let os = if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => other,
    };
    format!("{os}-{arch}")
}

/// Checks the minisign signature of `release.json`, then reads it. Refuses unknown schemas.
pub fn verify_manifest(json_bytes: &[u8], sig_text: &str) -> Result<Manifest> {
    verify_manifest_with_key(json_bytes, sig_text, BASALT_PUBLIC_KEY)
}

/// Same as [`verify_manifest`] with an explicit public key (used by tests).
pub fn verify_manifest_with_key(
    json_bytes: &[u8],
    sig_text: &str,
    public_key: &str,
) -> Result<Manifest> {
    let bad = |m: &str| OnyxError::BadRelease(m.to_string());
    let key = minisign_verify::PublicKey::from_base64(public_key)
        .map_err(|_| bad("the built-in signing key is invalid"))?;
    let sig = minisign_verify::Signature::decode(sig_text)
        .map_err(|_| bad("the signature file is unreadable"))?;
    key.verify(json_bytes, &sig, false)
        .map_err(|_| bad("the signature does not match"))?;
    let manifest: Manifest =
        serde_json::from_slice(json_bytes).map_err(|_| bad("the release list is unreadable"))?;
    if manifest.schema != 1 {
        return Err(bad(
            "this release uses a newer format than this Onyx Studio understands",
        ));
    }
    Ok(manifest)
}

#[derive(Deserialize)]
struct GhRelease {
    assets: Vec<GhAsset>,
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
}

pub(crate) fn http_client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .user_agent(format!("OnyxStudio/{}", env!("CARGO_PKG_VERSION")))
        .build()?)
}

/// Reads the latest Basalt release from GitHub and verifies its manifest.
/// Uses GitHub's direct "latest download" links first, which have no API rate limit,
/// and falls back to the GitHub API.
pub async fn fetch_latest_release() -> Result<Release> {
    let client = http_client()?;
    match fetch_release_direct(
        &client,
        LATEST_DOWNLOAD_BASE,
        TAG_DOWNLOAD_BASE,
        BASALT_PUBLIC_KEY,
    )
    .await
    {
        Ok(r) => Ok(r),
        Err(OnyxError::BadRelease(e)) => Err(OnyxError::BadRelease(e)),
        Err(_) => fetch_release_from(&client, LATEST_RELEASE_URL, BASALT_PUBLIC_KEY).await,
    }
}

/// Reads `release.json` and its signature from `latest_base`, verifies them, and builds each
/// asset's address from `tag_base/<tag>/<name>`.
pub async fn fetch_release_direct(
    client: &reqwest::Client,
    latest_base: &str,
    tag_base: &str,
    public_key: &str,
) -> Result<Release> {
    let json = client
        .get(format!("{latest_base}/release.json"))
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;
    let sig = client
        .get(format!("{latest_base}/release.json.minisig"))
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    let manifest = verify_manifest_with_key(&json, &sig, public_key)?;
    let urls = manifest
        .assets
        .iter()
        .map(|a| {
            (
                a.name.clone(),
                format!("{tag_base}/{}/{}", manifest.tag, a.name),
            )
        })
        .collect();
    Ok(Release { manifest, urls })
}

/// Reads a GitHub-style release document at `api_url` and verifies it with `public_key`.
pub async fn fetch_release_from(
    client: &reqwest::Client,
    api_url: &str,
    public_key: &str,
) -> Result<Release> {
    let gh: GhRelease = client
        .get(api_url)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let urls: HashMap<String, String> = gh
        .assets
        .into_iter()
        .map(|a| (a.name, a.browser_download_url))
        .collect();
    let find = |name: &str| {
        urls.get(name)
            .cloned()
            .ok_or_else(|| OnyxError::BadRelease(format!("the release has no {name}")))
    };
    let json = client
        .get(find("release.json")?)
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;
    let sig = client
        .get(find("release.json.minisig")?)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    let manifest = verify_manifest_with_key(&json, &sig, public_key)?;
    Ok(Release { manifest, urls })
}

/// Downloads `url` to `dest`, hashing as it goes, resuming a `.part` file when there is one.
/// On a size or SHA-256 mismatch the partial file is deleted and an error returned.
pub async fn download_asset(
    url: &str,
    dest: &Path,
    expected_size: Option<u64>,
    expected_sha256: &str,
    progress: ProgressFn<'_>,
) -> Result<()> {
    download_with(
        &http_client()?,
        url,
        dest,
        expected_size,
        expected_sha256,
        progress,
        "download",
        "Downloading",
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn download_with(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    expected_size: Option<u64>,
    expected_sha256: &str,
    progress: ProgressFn<'_>,
    stage: &str,
    label: &str,
) -> Result<()> {
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let mut part_name = dest.file_name().unwrap_or_default().to_os_string();
    part_name.push(".part");
    let part = dest.with_file_name(part_name);

    let mut hasher = Sha256::new();
    let mut have: u64 = 0;
    if let Ok(mut f) = std::fs::File::open(&part) {
        let mut buf = vec![0u8; 1 << 20];
        loop {
            let n = f.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            have += n as u64;
        }
    }
    if let Some(size) = expected_size {
        if have > size {
            let _ = tokio::fs::remove_file(&part).await;
            hasher = Sha256::new();
            have = 0;
        }
    }

    let complete = expected_size == Some(have) && have > 0;
    let mut total = expected_size.unwrap_or(0);
    if !complete {
        let mut req = client.get(url);
        if have > 0 {
            req = req.header(reqwest::header::RANGE, format!("bytes={have}-"));
        }
        let resp = req.send().await?;
        let status = resp.status();
        if have > 0 && status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
            // The partial file is unusable: start again.
            let _ = tokio::fs::remove_file(&part).await;
            return Box::pin(download_with(
                client,
                url,
                dest,
                expected_size,
                expected_sha256,
                progress,
                stage,
                label,
            ))
            .await;
        }
        let resp = resp.error_for_status()?;
        let resumed = status == reqwest::StatusCode::PARTIAL_CONTENT;
        if !resumed {
            // The server sent the whole file: start from zero.
            hasher = Sha256::new();
            have = 0;
        }
        if total == 0 {
            total = have + resp.content_length().unwrap_or(0);
        }
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(resumed)
            .truncate(!resumed)
            .open(&part)
            .await?;
        let mut stream = resp.bytes_stream();
        let mut last_report = std::time::Instant::now();
        progress(Progress::new("install", stage, have, total, label));
        while let Some(chunk) = stream.next().await {
            let chunk = chunk?;
            hasher.update(&chunk);
            file.write_all(&chunk).await?;
            have += chunk.len() as u64;
            if last_report.elapsed().as_millis() >= 100 {
                progress(Progress::new("install", stage, have, total, label));
                last_report = std::time::Instant::now();
            }
        }
        file.flush().await?;
        drop(file);
    }

    let digest = hex::encode(hasher.finalize());
    let size_ok = expected_size.is_none_or(|s| s == have);
    if !size_ok || !digest.eq_ignore_ascii_case(expected_sha256) {
        let _ = tokio::fs::remove_file(&part).await;
        return Err(OnyxError::Damaged);
    }
    tokio::fs::rename(&part, dest).await?;
    progress(Progress::new("install", stage, have, have, label));
    Ok(())
}

/// SHA-256 of a file, as lowercase hex.
pub fn sha256_file(path: &Path) -> Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

// ---------- unpacking ----------

fn unsafe_entry(name: &str) -> OnyxError {
    OnyxError::Unpack(format!("the archive contains an unsafe path ({name})"))
}

/// Cleans an archive path: no absolute paths, no `..`, no drive letters.
fn safe_relative(name: &str) -> Result<PathBuf> {
    let normalized = name.replace('\\', "/");
    let p = Path::new(&normalized);
    let mut out = PathBuf::new();
    for comp in p.components() {
        match comp {
            Component::Normal(c) => out.push(c),
            Component::CurDir => {}
            _ => return Err(unsafe_entry(name)),
        }
    }
    if normalized.contains(':')
        && normalized
            .split('/')
            .next()
            .is_some_and(|s| s.len() == 2 && s.ends_with(':'))
    {
        return Err(unsafe_entry(name));
    }
    Ok(out)
}

/// If every entry lives under one top-level folder, that folder's name.
fn common_top_folder(paths: &[PathBuf]) -> Option<std::ffi::OsString> {
    let mut top: Option<std::ffi::OsString> = None;
    for p in paths {
        let mut comps = p.components();
        let first = comps.next()?.as_os_str().to_os_string();
        // a bare file at the top level means there is no single wrapping folder
        comps.next()?;
        match &top {
            None => top = Some(first),
            Some(t) if *t == first => {}
            Some(_) => return None,
        }
    }
    top
}

struct Entry {
    rel: PathBuf,
    is_dir: bool,
}

/// Unpacks a `.zip` or `.tar.gz` into `dest_dir`, refusing any entry that would land outside it.
/// A single wrapping top-level folder is removed, so `bin/basalt` ends up at `dest_dir/bin/basalt`.
pub fn unpack(archive: &Path, dest_dir: &Path) -> Result<()> {
    let name = archive
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    std::fs::create_dir_all(dest_dir)?;
    if name.ends_with(".zip") {
        unpack_zip(archive, dest_dir)
    } else if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        unpack_tar_gz(archive, dest_dir)
    } else {
        Err(OnyxError::Unpack("unknown archive type".into()))
    }
}

fn strip(rel: &Path, top: &Option<std::ffi::OsString>) -> PathBuf {
    if top.is_some() {
        rel.components().skip(1).collect()
    } else {
        rel.to_path_buf()
    }
}

fn unpack_zip(archive: &Path, dest: &Path) -> Result<()> {
    let bad = |e: zip::result::ZipError| OnyxError::Unpack(e.to_string());
    let mut zip = zip::ZipArchive::new(std::fs::File::open(archive)?).map_err(bad)?;
    let mut entries = Vec::new();
    for i in 0..zip.len() {
        let f = zip.by_index(i).map_err(bad)?;
        entries.push(Entry {
            rel: safe_relative(&f.name().map_err(bad)?)?,
            is_dir: f.is_dir(),
        });
    }
    let top = common_top_folder(
        &entries
            .iter()
            .filter(|e| !e.rel.as_os_str().is_empty())
            .map(|e| e.rel.clone())
            .collect::<Vec<_>>(),
    );
    for (i, e) in entries.iter().enumerate() {
        let rel = strip(&e.rel, &top);
        if rel.as_os_str().is_empty() {
            continue;
        }
        let target = dest.join(&rel);
        if e.is_dir {
            std::fs::create_dir_all(&target)?;
            continue;
        }
        if let Some(p) = target.parent() {
            std::fs::create_dir_all(p)?;
        }
        let mut f = zip.by_index(i).map_err(bad)?;
        let mut out = std::fs::File::create(&target)?;
        std::io::copy(&mut f, &mut out)?;
        #[cfg(unix)]
        if let Some(mode) = f.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&target, std::fs::Permissions::from_mode(mode & 0o777))?;
        }
    }
    Ok(())
}

fn unpack_tar_gz(archive: &Path, dest: &Path) -> Result<()> {
    let open = || -> Result<tar::Archive<flate2::read::GzDecoder<std::fs::File>>> {
        Ok(tar::Archive::new(flate2::read::GzDecoder::new(
            std::fs::File::open(archive)?,
        )))
    };
    let mut names = Vec::new();
    for entry in open()?
        .entries()
        .map_err(|e| OnyxError::Unpack(e.to_string()))?
    {
        let entry = entry.map_err(|e| OnyxError::Unpack(e.to_string()))?;
        let raw = entry
            .path()
            .map_err(|e| OnyxError::Unpack(e.to_string()))?
            .to_string_lossy()
            .to_string();
        names.push(safe_relative(&raw)?);
    }
    let top = common_top_folder(
        &names
            .iter()
            .filter(|p| !p.as_os_str().is_empty())
            .cloned()
            .collect::<Vec<_>>(),
    );
    let mut ar = open()?;
    for entry in ar.entries().map_err(|e| OnyxError::Unpack(e.to_string()))? {
        let mut entry = entry.map_err(|e| OnyxError::Unpack(e.to_string()))?;
        let raw = entry
            .path()
            .map_err(|e| OnyxError::Unpack(e.to_string()))?
            .to_string_lossy()
            .to_string();
        let rel = strip(&safe_relative(&raw)?, &top);
        if rel.as_os_str().is_empty() {
            continue;
        }
        let target = dest.join(&rel);
        let kind = entry.header().entry_type();
        if kind.is_dir() {
            std::fs::create_dir_all(&target)?;
        } else if kind.is_file() {
            if let Some(p) = target.parent() {
                std::fs::create_dir_all(p)?;
            }
            let mut out = std::fs::File::create(&target)?;
            std::io::copy(&mut entry, &mut out)?;
            out.flush()?;
            #[cfg(unix)]
            if let Ok(mode) = entry.header().mode() {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&target, std::fs::Permissions::from_mode(mode & 0o777))?;
            }
        }
        // Links and special files are skipped: Basalt's archives don't use them.
    }
    Ok(())
}

// ---------- installing ----------

/// What `current.json` records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CurrentInstall {
    pub version: String,
    pub path: PathBuf,
    pub installed_at: String,
    /// P29: the folder at `path` is the user's own Basalt (found on this PC), not one Onyx Studio unpacked.
    /// Onyx never updates, repairs or deletes it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub adopted: bool,
    /// P29: SHA-256 of the adopted Basalt program, recorded when it was adopted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exe_sha256: Option<String>,
    /// P29: the last health check of an adopted Basalt (kept here, never inside the user's folder).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doctor_ok: Option<bool>,
}

/// Name of the Basalt program for this OS.
pub fn basalt_exe() -> &'static str {
    if cfg!(windows) {
        "basalt.exe"
    } else {
        "basalt"
    }
}

/// UTC time as `2026-12-17T23:05:09Z`.
pub fn utc_now_iso() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format_unix_utc(secs)
}

/// Formats Unix seconds as an ISO 8601 UTC timestamp.
pub fn format_unix_utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Civil-from-days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// The file that says which Basalt version is in use, in the Basalt root.
pub const CURRENT_FILE: &str = "current.json";
/// The temporary name `current.json` is written under before it is renamed.
pub const CURRENT_TMP_FILE: &str = "current.json.tmp";
/// Folders being unpacked are named `<version>` + this until they are complete.
pub const UNPACKING_SUFFIX: &str = ".unpacking";
/// Files inside a version folder that only Onyx Studio's install writes (Python marker, runtime and health-check notes).
pub const VERSION_MARKERS: [&str; 3] = [".onyx-python-ok", "onyx-runtime.json", "onyx-doctor.json"];

/// Whether a folder is one Onyx Studio unpacked and set up (it holds Basalt's program or Onyx's own markers).
pub fn is_version_dir(dir: &Path) -> bool {
    dir.join("bin").join(basalt_exe()).is_file()
        || VERSION_MARKERS.iter().any(|m| dir.join(m).exists())
}

/// Everything Onyx Studio's install puts directly in the Basalt root: each version folder, `current.json`
/// (and its temporary file) and unfinished `<version>.unpacking` folders. Nothing else in the root is Onyx's.
/// uv, the Python environment, cuBLAS and FFmpeg all live inside the version folders.
pub fn owned_entries(basalt_root: &Path) -> Vec<PathBuf> {
    let mut protected = Vec::new();
    if let Some(cur) = read_current(basalt_root).filter(|c| c.adopted) {
        protected.push(cur.path);
    }
    owned_entries_except(basalt_root, &protected)
}

/// [`owned_entries`] without anything at or around the `protected` paths (a Basalt the user adopted).
/// A folder is skipped when it is one of them or holds one.
pub fn owned_entries_except(basalt_root: &Path, protected: &[PathBuf]) -> Vec<PathBuf> {
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let protected: Vec<PathBuf> = protected.iter().map(|p| canon(p)).collect();
    let is_protected = |p: &Path| {
        let c = canon(p);
        protected.iter().any(|q| q.starts_with(&c))
    };
    let mut out = Vec::new();
    for name in [CURRENT_FILE, CURRENT_TMP_FILE] {
        let p = basalt_root.join(name);
        if p.exists() {
            out.push(p);
        }
    }
    if let Ok(rd) = std::fs::read_dir(basalt_root) {
        for e in rd.flatten() {
            let (path, name) = (e.path(), e.file_name().to_string_lossy().to_string());
            if path.is_dir()
                && (name.ends_with(UNPACKING_SUFFIX) || is_version_dir(&path))
                && !is_protected(&path)
            {
                out.push(path);
            }
        }
    }
    out
}

/// Unpacks `archive` into `<basalt_root>/<version>/` (via a temporary folder) and writes `current.json`.
pub fn install_archive(archive: &Path, basalt_root: &Path, version: &str) -> Result<PathBuf> {
    let target = unpack_version(archive, basalt_root, version)?;
    write_current(basalt_root, version, &target)?;
    Ok(target)
}

/// Unpacks `archive` into `<basalt_root>/<version>/` (via a temporary folder) without touching
/// `current.json`, so an update can be installed beside the running version (P17).
pub fn unpack_version(archive: &Path, basalt_root: &Path, version: &str) -> Result<PathBuf> {
    if version.is_empty() || version.contains(['/', '\\']) || version.contains("..") {
        return Err(OnyxError::BadRelease(
            "the version name is not safe to use as a folder".into(),
        ));
    }
    let target = basalt_root.join(version);
    let tmp = basalt_root.join(format!("{version}{UNPACKING_SUFFIX}"));
    if tmp.exists() {
        std::fs::remove_dir_all(&tmp)?;
    }
    unpack(archive, &tmp)?;
    if target.exists() {
        std::fs::remove_dir_all(&target)?;
    }
    std::fs::rename(&tmp, &target)?;
    Ok(target)
}

// ---------- versions on disk (P17) ----------

/// A Basalt version such as `0.9.0` (a leading `v` is allowed; `-rc1` style suffixes mark a pre-release).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
    pub pre: bool,
}

impl Version {
    /// Reads `0.9`, `0.9.1`, `v0.9.1` or `0.9.1-rc1`. Anything else is `None`.
    pub fn parse(text: &str) -> Option<Version> {
        let t = text.trim().trim_start_matches('v');
        let (core, pre) = match t.split_once(['-', '+']) {
            Some((c, _)) => (c, true),
            None => (t, false),
        };
        let mut it = core.split('.');
        let major = it.next()?.parse().ok()?;
        let minor = it.next()?.parse().ok()?;
        let patch = match it.next() {
            Some(p) => p.parse().ok()?,
            None => 0,
        };
        if it.next().is_some() {
            return None;
        }
        Some(Version {
            major,
            minor,
            patch,
            pre,
        })
    }

    fn key(&self) -> (u32, u32, u32, bool) {
        // a pre-release sorts before its release
        (self.major, self.minor, self.patch, !self.pre)
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.key().cmp(&other.key())
    }
}

/// Compares two version texts; `None` when either is not a version.
pub fn compare_versions(a: &str, b: &str) -> Option<std::cmp::Ordering> {
    Some(Version::parse(a)?.cmp(&Version::parse(b)?))
}

/// The version folders under `basalt_root`, oldest first. Only folders named like a version count.
pub fn list_installed_versions(basalt_root: &Path) -> Vec<String> {
    let mut found: Vec<(Version, String)> = std::fs::read_dir(basalt_root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            Version::parse(&name).map(|v| (v, name))
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, n)| n).collect()
}

/// Deletes every version folder except those named in `keep`. Returns what was removed.
/// Folders that are not named like a version are never touched.
pub fn prune_versions(basalt_root: &Path, keep: &[&str]) -> Result<Vec<String>> {
    let mut removed = Vec::new();
    for name in list_installed_versions(basalt_root) {
        if keep.contains(&name.as_str()) {
            continue;
        }
        std::fs::remove_dir_all(basalt_root.join(&name))?;
        removed.push(name);
    }
    Ok(removed)
}

/// Writes `<basalt_root>/current.json`.
pub fn write_current(basalt_root: &Path, version: &str, path: &Path) -> Result<()> {
    write_current_full(
        basalt_root,
        CurrentInstall {
            version: version.into(),
            path: path.to_path_buf(),
            installed_at: utc_now_iso(),
            adopted: false,
            exe_sha256: None,
            doctor_ok: None,
        },
    )
}

/// Writes `<basalt_root>/current.json` pointing at a Basalt the user already had (P29).
/// `basalt_root` is always Onyx's own engine folder, never the adopted one.
pub fn write_current_adopted(
    basalt_root: &Path,
    version: &str,
    path: &Path,
    exe_sha256: Option<String>,
) -> Result<()> {
    write_current_full(
        basalt_root,
        CurrentInstall {
            version: version.into(),
            path: path.to_path_buf(),
            installed_at: utc_now_iso(),
            adopted: true,
            exe_sha256,
            doctor_ok: Some(true),
        },
    )
}

/// Writes a complete `current.json` (temporary file, then rename).
pub fn write_current_full(basalt_root: &Path, cur: CurrentInstall) -> Result<()> {
    std::fs::create_dir_all(basalt_root)?;
    let tmp = basalt_root.join(CURRENT_TMP_FILE);
    std::fs::write(&tmp, serde_json::to_vec_pretty(&cur)?)?;
    std::fs::rename(tmp, basalt_root.join(CURRENT_FILE))?;
    Ok(())
}

/// Updates the remembered health check of an adopted Basalt in `current.json` (best effort).
pub fn set_current_doctor_ok(basalt_root: &Path, ok: bool) {
    if let Some(mut cur) = read_current(basalt_root).filter(|c| c.adopted) {
        cur.doctor_ok = Some(ok);
        let _ = write_current_full(basalt_root, cur);
    }
}

/// Reads `<basalt_root>/current.json`, if there is one.
pub fn read_current(basalt_root: &Path) -> Option<CurrentInstall> {
    let bytes = std::fs::read(basalt_root.join(CURRENT_FILE)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

#[cfg(test)]
mod tests {
    #[test]
    fn p27_owned_entries_lists_only_what_the_install_creates() {
        let tmp = tempfile::tempdir().unwrap();
        let r = tmp.path();
        for rel in [
            "current.json",
            "current.json.tmp",
            "0.8.0/onyx-runtime.json",
            "0.9.0.unpacking/x.bin",
            "notes.txt",
            "Other/tool.exe",
        ] {
            let p = r.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"x").unwrap();
        }
        let mut names: Vec<String> = owned_entries(r)
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(
            names,
            [
                "0.8.0",
                "0.9.0.unpacking",
                "current.json",
                "current.json.tmp"
            ]
        );
    }

    use super::*;
    use std::io::Cursor;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

    fn noop(_: Progress) {}

    fn keypair() -> (String, minisign::SecretKey) {
        let minisign::KeyPair { pk, sk } =
            minisign::KeyPair::generate_unencrypted_keypair(minisign::KeyAlgorithm::Ed25519)
                .unwrap();
        (pk.to_base64(), sk)
    }

    fn sign(sk: &minisign::SecretKey, data: &[u8]) -> String {
        minisign::sign(
            None,
            sk,
            Cursor::new(data),
            Some("trusted"),
            Some("untrusted"),
        )
        .unwrap()
        .to_string()
    }

    fn fixture_manifest() -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({
            "schema": 1, "version": "0.8.0", "tag": "v0.8.0", "commit": "a".repeat(40), "min_driver": 580,
            "assets": [{"name": "basalt-v0.8.0-linux-x64.tar.gz", "platform": "linux-x64", "size": 10, "sha256": "ab".repeat(32), "cuda_version": "13.0.2"}]
        }))
        .unwrap()
    }

    #[test]
    fn signed_manifest_verifies() {
        let (pk, sk) = keypair();
        let json = fixture_manifest();
        let m = verify_manifest_with_key(&json, &sign(&sk, &json), &pk).unwrap();
        assert_eq!(m.version, "0.8.0");
        assert_eq!(m.min_driver, 580);
        assert_eq!(
            m.asset_for("linux-x64").unwrap().cuda_version.as_deref(),
            Some("13.0.2")
        );
        assert!(m.asset_for("windows-x64").is_none());
    }

    #[test]
    fn tampered_manifest_fails() {
        let (pk, sk) = keypair();
        let json = fixture_manifest();
        let sig = sign(&sk, &json);
        let mut bad = json.clone();
        bad[10] ^= 1;
        assert!(matches!(
            verify_manifest_with_key(&bad, &sig, &pk),
            Err(OnyxError::BadRelease(_))
        ));
    }

    #[test]
    fn wrong_key_fails_and_pinned_key_is_valid() {
        let (_, sk) = keypair();
        let (other_pk, _) = keypair();
        let json = fixture_manifest();
        assert!(verify_manifest_with_key(&json, &sign(&sk, &json), &other_pk).is_err());
        // the real pinned key parses, and a signature from our test key does not verify against it
        assert!(minisign_verify::PublicKey::from_base64(BASALT_PUBLIC_KEY).is_ok());
        assert!(verify_manifest(&json, &sign(&sk, &json)).is_err());
        assert!(verify_manifest(&json, "garbage").is_err());
    }

    #[test]
    fn unknown_schema_refused() {
        let (pk, sk) = keypair();
        let json = serde_json::to_vec(&serde_json::json!({"schema": 2, "version": "1", "tag": "v1", "commit": "x", "min_driver": 580, "assets": []})).unwrap();
        assert!(matches!(
            verify_manifest_with_key(&json, &sign(&sk, &json), &pk),
            Err(OnyxError::BadRelease(_))
        ));
    }

    #[test]
    fn platform_key_has_known_shape() {
        let k = platform_key();
        assert!(k.contains('-'));
    }

    #[test]
    fn iso_time_format() {
        assert_eq!(format_unix_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_unix_utc(1_797_551_109), "2026-12-17T23:45:09Z");
        assert_eq!(format_unix_utc(951_782_400), "2000-02-29T00:00:00Z");
    }

    struct RangeResponder(Vec<u8>);
    impl Respond for RangeResponder {
        fn respond(&self, req: &Request) -> ResponseTemplate {
            if let Some(r) = req.headers.get("range") {
                let start: usize = r
                    .to_str()
                    .unwrap()
                    .trim_start_matches("bytes=")
                    .trim_end_matches('-')
                    .parse()
                    .unwrap();
                ResponseTemplate::new(206).set_body_bytes(self.0[start..].to_vec())
            } else {
                ResponseTemplate::new(200).set_body_bytes(self.0.clone())
            }
        }
    }

    fn sha(data: &[u8]) -> String {
        hex::encode(Sha256::digest(data))
    }

    #[tokio::test]
    async fn download_verifies_and_renames() {
        let data: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/a.bin"))
            .respond_with(RangeResponder(data.clone()))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("a.bin");
        download_asset(
            &format!("{}/a.bin", server.uri()),
            &dest,
            Some(data.len() as u64),
            &sha(&data),
            &noop,
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), data);
        assert!(!dir.path().join("a.bin.part").exists());
    }

    #[tokio::test]
    async fn download_resumes_from_part_file() {
        let data: Vec<u8> = (0..200_000u32).map(|i| (i % 253) as u8).collect();
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/b.bin"))
            .respond_with(RangeResponder(data.clone()))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("b.bin");
        std::fs::write(dir.path().join("b.bin.part"), &data[..70_000]).unwrap();
        download_asset(
            &format!("{}/b.bin", server.uri()),
            &dest,
            Some(data.len() as u64),
            &sha(&data),
            &noop,
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), data);
        let reqs = server.received_requests().await.unwrap();
        assert_eq!(reqs.len(), 1);
        assert_eq!(
            reqs[0].headers.get("range").unwrap().to_str().unwrap(),
            "bytes=70000-"
        );
    }

    #[tokio::test]
    async fn download_restarts_when_server_ignores_range() {
        let data = vec![7u8; 5000];
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/c.bin"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(data.clone()))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("c.bin");
        std::fs::write(dir.path().join("c.bin.part"), &data[..1000]).unwrap();
        download_asset(
            &format!("{}/c.bin", server.uri()),
            &dest,
            Some(5000),
            &sha(&data),
            &noop,
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), data);
    }

    #[tokio::test]
    async fn sha_mismatch_is_refused_and_cleaned_up() {
        let data = vec![1u8; 4000];
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/d.bin"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(data.clone()))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("d.bin");
        let err = download_asset(
            &format!("{}/d.bin", server.uri()),
            &dest,
            Some(4000),
            &"0".repeat(64),
            &noop,
        )
        .await
        .unwrap_err();
        assert!(matches!(err, OnyxError::Damaged));
        assert_eq!(
            err.message(),
            "The download was damaged or changed, so we didn't use it. Try again."
        );
        assert!(!dest.exists());
        assert!(!dir.path().join("d.bin.part").exists());
    }

    #[tokio::test]
    async fn fetch_release_end_to_end_against_local_server() {
        let (pk, sk) = keypair();
        let json = fixture_manifest();
        let sig = sign(&sk, &json);
        let server = MockServer::start().await;
        let base = server.uri();
        Mock::given(method("GET")).and(path("/latest")).respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "assets": [
                {"name": "release.json", "browser_download_url": format!("{base}/release.json")},
                {"name": "release.json.minisig", "browser_download_url": format!("{base}/release.json.minisig")}
            ]
        }))).mount(&server).await;
        Mock::given(method("GET"))
            .and(path("/release.json"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(json))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/release.json.minisig"))
            .respond_with(ResponseTemplate::new(200).set_body_string(sig))
            .mount(&server)
            .await;
        let rel = fetch_release_from(&http_client().unwrap(), &format!("{base}/latest"), &pk)
            .await
            .unwrap();
        assert_eq!(rel.manifest.tag, "v0.8.0");
        // with the real pinned key the same release is refused
        assert!(fetch_release_from(
            &http_client().unwrap(),
            &format!("{base}/latest"),
            BASALT_PUBLIC_KEY
        )
        .await
        .is_err());
    }

    fn make_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let mut z = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        for (name, data) in entries {
            z.start_file(*name, opts).unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap();
    }

    fn make_tar_gz(path: &Path, entries: &[(&str, &[u8])]) {
        let gz = flate2::write::GzEncoder::new(
            std::fs::File::create(path).unwrap(),
            flate2::Compression::fast(),
        );
        let mut tar = tar::Builder::new(gz);
        for (name, data) in entries {
            let mut h = tar::Header::new_gnu();
            h.set_size(data.len() as u64);
            h.set_mode(0o755);
            h.set_cksum();
            tar.append_data(&mut h, name, *data).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap();
    }

    #[test]
    fn zip_unpacks_and_strips_single_top_folder() {
        let dir = tempfile::tempdir().unwrap();
        let z = dir.path().join("basalt.zip");
        make_zip(
            &z,
            &[
                ("basalt-v1/bin/basalt.exe", b"EXE"),
                ("basalt-v1/pyproject.toml", b"x"),
            ],
        );
        let out = dir.path().join("out");
        unpack(&z, &out).unwrap();
        assert_eq!(std::fs::read(out.join("bin/basalt.exe")).unwrap(), b"EXE");
        assert!(out.join("pyproject.toml").exists());
    }

    #[test]
    fn zip_without_wrapper_keeps_layout() {
        let dir = tempfile::tempdir().unwrap();
        let z = dir.path().join("b.zip");
        make_zip(&z, &[("bin/basalt.exe", b"EXE"), ("README", b"r")]);
        let out = dir.path().join("out");
        unpack(&z, &out).unwrap();
        assert!(out.join("bin/basalt.exe").exists());
        assert!(out.join("README").exists());
    }

    #[test]
    fn zip_slip_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let z = dir.path().join("evil.zip");
        make_zip(&z, &[("ok/file", b"1"), ("ok/../../escape.txt", b"pwn")]);
        let out = dir.path().join("out");
        let err = unpack(&z, &out).unwrap_err();
        assert!(matches!(err, OnyxError::Unpack(_)));
        assert!(!dir.path().join("escape.txt").exists());
        let z2 = dir.path().join("evil2.zip");
        make_zip(&z2, &[("/etc/evil", b"1")]);
        assert!(unpack(&z2, &dir.path().join("out2")).is_err());
        let z3 = dir.path().join("evil3.zip");
        make_zip(&z3, &[("..\\..\\evil", b"1")]);
        assert!(unpack(&z3, &dir.path().join("out3")).is_err());
    }

    #[test]
    fn tar_gz_unpacks_strips_and_keeps_exec_bit() {
        let dir = tempfile::tempdir().unwrap();
        let t = dir.path().join("basalt.tar.gz");
        make_tar_gz(
            &t,
            &[
                ("basalt-v1-linux-x64/bin/basalt", b"ELF"),
                ("basalt-v1-linux-x64/uv.lock", b"l"),
            ],
        );
        let out = dir.path().join("out");
        unpack(&t, &out).unwrap();
        assert_eq!(std::fs::read(out.join("bin/basalt")).unwrap(), b"ELF");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(out.join("bin/basalt"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o111,
                0o111
            );
        }
    }

    #[test]
    fn tar_path_escape_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let t = dir.path().join("evil.tar.gz");
        // `append_data` refuses `..` itself, so write the raw name into the header
        let gz = flate2::write::GzEncoder::new(
            std::fs::File::create(&t).unwrap(),
            flate2::Compression::fast(),
        );
        let mut tar = tar::Builder::new(gz);
        let mut h = tar::Header::new_gnu();
        h.set_size(3);
        h.set_mode(0o644);
        let name = b"x/../../escape.txt";
        h.as_old_mut().name[..name.len()].copy_from_slice(name);
        h.set_cksum();
        tar.append(&h, &b"pwn"[..]).unwrap();
        tar.into_inner().unwrap().finish().unwrap();
        assert!(matches!(
            unpack(&t, &dir.path().join("out")),
            Err(OnyxError::Unpack(_))
        ));
        assert!(!dir.path().join("escape.txt").exists());
    }

    #[test]
    fn install_archive_writes_version_folder_and_current_json() {
        let dir = tempfile::tempdir().unwrap();
        let z = dir.path().join("basalt-v0.8.0-windows-x64.zip");
        make_zip(&z, &[("basalt-v0.8.0/bin/basalt.exe", b"EXE")]);
        let root = dir.path().join("basalt");
        let target = install_archive(&z, &root, "0.8.0").unwrap();
        assert!(target.join("bin/basalt.exe").exists());
        let cur = read_current(&root).unwrap();
        assert_eq!(cur.version, "0.8.0");
        assert_eq!(cur.path, target);
        assert!(cur.installed_at.ends_with('Z'));
        assert!(install_archive(&z, &root, "../evil").is_err());
        // reinstalling replaces cleanly
        install_archive(&z, &root, "0.8.0").unwrap();
    }

    #[test]
    fn versions_parse_and_compare() {
        use std::cmp::Ordering::*;
        assert_eq!(compare_versions("0.9.0", "0.8.0"), Some(Greater));
        assert_eq!(compare_versions("v0.8.1", "0.8.0"), Some(Greater));
        assert_eq!(compare_versions("0.10.0", "0.9.9"), Some(Greater));
        assert_eq!(compare_versions("0.8", "0.8.0"), Some(Equal));
        assert_eq!(compare_versions("0.9.0-rc1", "0.9.0"), Some(Less));
        assert_eq!(compare_versions("nope", "0.9.0"), None);
        assert!(Version::parse("1.2.3.4").is_none());
    }

    #[test]
    fn lists_and_prunes_only_version_folders() {
        let dir = tempfile::tempdir().unwrap();
        for d in ["0.8.0", "0.9.0", "0.10.0", "downloads", "0.9.0.unpacking"] {
            std::fs::create_dir_all(dir.path().join(d)).unwrap();
        }
        std::fs::write(dir.path().join("current.json"), "{}").unwrap();
        assert_eq!(
            list_installed_versions(dir.path()),
            vec!["0.8.0", "0.9.0", "0.10.0"]
        );
        let removed = prune_versions(dir.path(), &["0.9.0", "0.10.0"]).unwrap();
        assert_eq!(removed, vec!["0.8.0"]);
        assert!(dir.path().join("downloads").exists());
        assert!(dir.path().join("current.json").exists());
    }

    #[test]
    fn unpack_version_does_not_switch_current() {
        let dir = tempfile::tempdir().unwrap();
        let z = dir.path().join("b.zip");
        make_zip(&z, &[("basalt/bin/basalt.exe", b"EXE")]);
        let root = dir.path().join("basalt");
        install_archive(&z, &root, "0.8.0").unwrap();
        unpack_version(&z, &root, "0.9.0").unwrap();
        assert!(root.join("0.9.0/bin/basalt.exe").exists());
        assert_eq!(read_current(&root).unwrap().version, "0.8.0");
    }
}
