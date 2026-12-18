//! P13: FFmpeg shared libraries, which Basalt loads at run time for video input.

use crate::error::{OnyxError, Result};
use crate::release::{download_with, http_client};
use crate::runtime::parse_sha256_file;
use crate::ProgressFn;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The public FFmpeg build releases Onyx Studio reads (BtbN's LGPL shared builds).
///
/// TODO(security review M6): this still follows the moving `latest` tag and trusts the `checksums.sha256` that
/// sits next to the zip, so the check only catches damage, not a swapped release. Pin one dated
/// `autobuild-YYYY-MM-DD-HH-MM` tag with its exact `win64-lgpl-shared-8.x` and `winarm64` asset names and
/// SHA-256 values, as `UV_SHA256` does for uv. It could not be done from the review machine: the release list
/// (API and web) was blocked there, so no dated tag name could be found. The project now lives at
/// github.com/FFmpeg-Builds/FFmpeg-Builds (the BtbN address redirects).
pub const FFMPEG_RELEASE_API: &str =
    "https://api.github.com/repos/BtbN/FFmpeg-Builds/releases/tags/latest";

/// Where the libraries were found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FfmpegSource {
    Onyx,
    System,
    None,
}

/// Whether Basalt can load FFmpeg.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FfmpegStatus {
    pub available: bool,
    pub version: Option<String>,
    pub source: FfmpegSource,
    /// Plain-English next step, for example a command to copy.
    pub fix: Option<String>,
}

/// FFmpeg release for a libavformat major number (60 to 63 are releases 6 to 9).
pub fn release_for_avformat(major: u32) -> Option<&'static str> {
    match major {
        60 => Some("6"),
        61 => Some("7"),
        62 => Some("8"),
        63 => Some("9"),
        _ => None,
    }
}

/// Highest supported FFmpeg release found among Linux loader lines (`ldconfig -p` output).
pub fn detect_in_ldconfig(output: &str) -> Option<String> {
    best_release(output.lines().filter_map(|l| {
        let name = l.split_whitespace().next()?;
        let rest = name.strip_prefix("libavformat.so.")?;
        rest.split('.').next()?.parse::<u32>().ok()
    }))
}

/// Highest supported FFmpeg release found among Windows file names (`avformat-62.dll`).
pub fn detect_in_file_names<I: IntoIterator<Item = String>>(names: I) -> Option<String> {
    best_release(names.into_iter().filter_map(|n| {
        let n = n.to_ascii_lowercase();
        n.strip_prefix("avformat-")?
            .strip_suffix(".dll")?
            .parse::<u32>()
            .ok()
    }))
}

fn best_release(majors: impl Iterator<Item = u32>) -> Option<String> {
    majors
        .filter(|m| release_for_avformat(*m).is_some())
        .max()
        .and_then(release_for_avformat)
        .map(String::from)
}

fn dll_names(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.file_name().to_string_lossy().to_string())
                .collect()
        })
        .unwrap_or_default()
}

/// The install command for the user's Linux distribution, from the text of `/etc/os-release`.
pub fn linux_fix_command(os_release: &str) -> String {
    let field = |key: &str| -> String {
        os_release
            .lines()
            .find_map(|l| l.strip_prefix(&format!("{key}=")))
            .map(|v| v.trim().trim_matches('"').to_ascii_lowercase())
            .unwrap_or_default()
    };
    let id = field("ID");
    let like = field("ID_LIKE");
    let version = field("VERSION_ID");
    let is = |name: &str| id == name || like.split_whitespace().any(|l| l == name);
    if is("ubuntu") {
        let major: u32 = version
            .split('.')
            .next()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        return if major >= 26 {
            "sudo apt install libavformat62 libavcodec62 libavutil60 libswscale9".into()
        } else {
            "sudo apt install libavformat60 libavcodec60 libavutil58 libswscale7".into()
        };
    }
    if is("debian") {
        let major: u32 = version
            .split('.')
            .next()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        return if major >= 13 {
            "sudo apt install libavformat61 libavcodec61 libavutil59 libswscale8".into()
        } else {
            "sudo apt install libavformat60 libavcodec60 libavutil58 libswscale7".into()
        };
    }
    if is("fedora") || is("rhel") {
        return "sudo dnf install ffmpeg-free".into();
    }
    if is("arch") {
        return "sudo pacman -S ffmpeg".into();
    }
    if is("opensuse") || is("suse") {
        return "sudo zypper install ffmpeg".into();
    }
    "Install your distribution's FFmpeg runtime libraries (libavformat, libavcodec, libavutil and libswscale, release 6 to 9).".into()
}

/// Decides the status from what was found. Pure, so it is tested with fake listings.
pub fn decide_status(
    onyx_found: Option<String>,
    system_found: Option<String>,
    fix_if_missing: String,
) -> FfmpegStatus {
    if let Some(v) = onyx_found {
        return FfmpegStatus {
            available: true,
            version: Some(v),
            source: FfmpegSource::Onyx,
            fix: None,
        };
    }
    if let Some(v) = system_found {
        return FfmpegStatus {
            available: true,
            version: Some(v),
            source: FfmpegSource::System,
            fix: None,
        };
    }
    FfmpegStatus {
        available: false,
        version: None,
        source: FfmpegSource::None,
        fix: Some(fix_if_missing),
    }
}

/// Checks whether FFmpeg is available to Basalt.
/// Windows: DLLs in `<basalt_dir>/bin` (installed by Onyx) or in a `PATH` folder. Linux: the loader.
pub fn get_ffmpeg_status(basalt_dir: &Path) -> FfmpegStatus {
    if cfg!(windows) {
        let onyx = detect_in_file_names(dll_names(&basalt_dir.join("bin")));
        let system = std::env::var_os("PATH").and_then(|p| {
            std::env::split_paths(&p).find_map(|d| detect_in_file_names(dll_names(&d)))
        });
        decide_status(
            onyx,
            system,
            "Turn on video in setup and Onyx Studio will download FFmpeg for you.".into(),
        )
    } else if cfg!(target_os = "linux") {
        let ld = std::process::Command::new("ldconfig")
            .arg("-p")
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string());
        let found = ld.as_deref().and_then(detect_in_ldconfig);
        let release = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
        decide_status(None, found, linux_fix_command(&release))
    } else {
        FfmpegStatus {
            available: false,
            version: None,
            source: FfmpegSource::None,
            fix: Some("Video runs on the host PC, not on this computer.".into()),
        }
    }
}

// ---------- Windows download ----------

/// True when `name` matches a pattern with `*` wildcards.
pub fn glob_match(pattern: &str, name: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == name;
    }
    let mut rest = name;
    for (i, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        if i == 0 {
            match rest.strip_prefix(part) {
                Some(r) => rest = r,
                None => return false,
            }
        } else if i == parts.len() - 1 {
            return rest.ends_with(part);
        } else {
            match rest.find(part) {
                Some(pos) => rest = &rest[pos + part.len()..],
                None => return false,
            }
        }
    }
    true
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    size: u64,
}

#[derive(Deserialize)]
struct GhRelease {
    assets: Vec<GhAsset>,
}

/// The FFmpeg build chosen from a release's asset list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FfmpegAsset {
    pub name: String,
    pub url: String,
    pub size: u64,
}

fn pick_ffmpeg_asset(assets: &[(String, String, u64)], arch: &str) -> Option<FfmpegAsset> {
    let pattern = format!("ffmpeg-n8*-latest-{arch}-lgpl-shared-8*.zip");
    assets
        .iter()
        .filter(|(n, _, _)| glob_match(&pattern, n))
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(name, url, size)| FfmpegAsset {
            name: name.clone(),
            url: url.clone(),
            size: *size,
        })
}

/// FFmpeg's own library names: `^(av|sw|postproc)[A-Za-z0-9_.-]*\.dll$`, no path characters.
fn is_ffmpeg_dll_name(file: &str) -> bool {
    let Some(stem) = file.strip_suffix(".dll") else {
        return false;
    };
    let prefixed = ["av", "sw", "postproc"].iter().any(|p| stem.starts_with(p));
    prefixed
        && stem
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

/// Copies only `*/bin/*.dll` (and top-level `bin/*.dll`) from the zip into `dest_bin`. Returns the file names.
pub fn extract_dlls(zip_path: &Path, dest_bin: &Path) -> Result<Vec<String>> {
    let bad = |e: zip::result::ZipError| OnyxError::Unpack(e.to_string());
    let mut zip = zip::ZipArchive::new(std::fs::File::open(zip_path)?).map_err(bad)?;
    std::fs::create_dir_all(dest_bin)?;
    let mut written = Vec::new();
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).map_err(bad)?;
        if f.is_dir() {
            continue;
        }
        let name = f.name().map_err(bad)?.replace('\\', "/");
        let parts: Vec<&str> = name.split('/').collect();
        let n = parts.len();
        let in_bin = n >= 2 && parts[n - 2] == "bin" && n <= 3;
        let file = parts[n - 1];
        if !in_bin || !is_ffmpeg_dll_name(file) || file.contains("..") {
            continue;
        }
        let mut out = std::fs::File::create(dest_bin.join(file))?;
        std::io::copy(&mut f, &mut out)?;
        written.push(file.to_string());
    }
    if written.is_empty() {
        return Err(OnyxError::Unpack(
            "the FFmpeg download had no libraries in it".into(),
        ));
    }
    Ok(written)
}

/// Windows: downloads FFmpeg's LGPL shared build, checks it against the release's `checksums.sha256`,
/// and puts only the DLLs next to `basalt.exe`. Only call this when the user turns on video.
pub async fn install_ffmpeg(basalt_dir: &Path, progress: ProgressFn<'_>) -> Result<FfmpegStatus> {
    if !cfg!(windows) {
        let release = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
        return Err(OnyxError::Unsupported(format!(
            "Onyx Studio can't install FFmpeg for you on this system without admin rights. Run this command, then check again: {}",
            linux_fix_command(&release)
        )));
    }
    let arch = if std::env::consts::ARCH == "aarch64" {
        "winarm64"
    } else {
        "win64"
    };
    install_ffmpeg_from(
        &http_client()?,
        FFMPEG_RELEASE_API,
        arch,
        basalt_dir,
        progress,
    )
    .await
}

/// [`install_ffmpeg`] against a chosen release address (tests use a local server).
pub async fn install_ffmpeg_from(
    client: &reqwest::Client,
    api_url: &str,
    arch: &str,
    basalt_dir: &Path,
    progress: ProgressFn<'_>,
) -> Result<FfmpegStatus> {
    let gh: GhRelease = client
        .get(api_url)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let list: Vec<(String, String, u64)> = gh
        .assets
        .iter()
        .map(|a| (a.name.clone(), a.browser_download_url.clone(), a.size))
        .collect();
    let asset = pick_ffmpeg_asset(&list, arch)
        .ok_or_else(|| OnyxError::Network("no FFmpeg 8 build was found to download".into()))?;
    let sums_url = list
        .iter()
        .find(|(n, _, _)| n == "checksums.sha256")
        .map(|(_, u, _)| u.clone())
        .ok_or(OnyxError::Damaged)?;
    let sums = client
        .get(sums_url)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    let hash = parse_sha256_file(&sums, Some(&asset.name)).ok_or(OnyxError::Damaged)?;
    let tmp = basalt_dir.join(".ffmpeg-download");
    std::fs::create_dir_all(&tmp)?;
    let zip_path = tmp.join(&asset.name);
    download_with(
        client,
        &asset.url,
        &zip_path,
        Some(asset.size),
        &hash,
        progress,
        "ffmpeg",
        "Downloading FFmpeg for video",
    )
    .await?;
    extract_dlls(&zip_path, &basalt_dir.join("bin"))?;
    let _ = std::fs::remove_dir_all(&tmp);
    Ok(get_ffmpeg_status(basalt_dir))
}

/// Folder holding a path's parent, used by callers that need a display path.
pub fn bin_dir(basalt_dir: &Path) -> PathBuf {
    basalt_dir.join("bin")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const LDCONFIG: &str = "\t1234 libs found in cache `/etc/ld.so.cache'\n\tlibavformat.so.60 (libc6,x86-64) => /lib/x86_64-linux-gnu/libavformat.so.60\n\tlibavformat.so.58 (libc6,x86-64) => /lib/x86_64-linux-gnu/libavformat.so.58\n\tlibz.so.1 (libc6,x86-64) => /lib/x86_64-linux-gnu/libz.so.1\n";

    #[test]
    fn ldconfig_detection() {
        assert_eq!(detect_in_ldconfig(LDCONFIG).as_deref(), Some("6"));
        assert_eq!(
            detect_in_ldconfig("libavformat.so.62 (libc6) => /x\nlibavformat.so.60 (libc6) => /y")
                .as_deref(),
            Some("8")
        );
        assert_eq!(detect_in_ldconfig("libavformat.so.58 (libc6) => /x"), None);
        assert_eq!(detect_in_ldconfig(""), None);
    }

    #[test]
    fn windows_file_listing_detection() {
        let names = [
            "basalt.exe",
            "avutil-60.dll",
            "avformat-62.dll",
            "avcodec-62.dll",
        ]
        .map(String::from);
        assert_eq!(detect_in_file_names(names).as_deref(), Some("8"));
        assert_eq!(detect_in_file_names(["avformat-58.dll".to_string()]), None);
        assert_eq!(
            detect_in_file_names(["AVFORMAT-63.DLL".to_string()]).as_deref(),
            Some("9")
        );
        assert_eq!(detect_in_file_names(Vec::<String>::new()), None);
    }

    #[test]
    fn status_prefers_onyx_then_system_then_fix() {
        let s = decide_status(Some("8".into()), Some("6".into()), "x".into());
        assert_eq!(
            (s.available, s.source, s.version.as_deref()),
            (true, FfmpegSource::Onyx, Some("8"))
        );
        let s = decide_status(None, Some("6".into()), "x".into());
        assert_eq!(s.source, FfmpegSource::System);
        let s = decide_status(None, None, "run this".into());
        assert!(!s.available);
        assert_eq!(s.source, FfmpegSource::None);
        assert_eq!(s.fix.as_deref(), Some("run this"));
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v["source"], "none");
        assert!(v.get("available").is_some());
    }

    #[test]
    fn distro_commands() {
        let ubuntu24 = "NAME=\"Ubuntu\"\nID=ubuntu\nID_LIKE=debian\nVERSION_ID=\"24.04\"";
        assert_eq!(
            linux_fix_command(ubuntu24),
            "sudo apt install libavformat60 libavcodec60 libavutil58 libswscale7"
        );
        let ubuntu26 = "ID=ubuntu\nVERSION_ID=\"26.04\"";
        assert!(linux_fix_command(ubuntu26).contains("libavformat62"));
        assert!(
            linux_fix_command("ID=pop\nID_LIKE=\"ubuntu debian\"\nVERSION_ID=\"24.04\"")
                .contains("libavformat60")
        );
        assert_eq!(
            linux_fix_command("ID=fedora\nVERSION_ID=42"),
            "sudo dnf install ffmpeg-free"
        );
        assert!(linux_fix_command("ID=arch").contains("pacman"));
        assert!(linux_fix_command("ID=weird").starts_with("Install your distribution"));
    }

    #[test]
    fn glob_and_asset_choice() {
        assert!(glob_match(
            "ffmpeg-n8*-latest-win64-lgpl-shared-8*.zip",
            "ffmpeg-n8.0-latest-win64-lgpl-shared-8.0.zip"
        ));
        assert!(!glob_match(
            "ffmpeg-n8*-latest-win64-lgpl-shared-8*.zip",
            "ffmpeg-n8.0-latest-win64-gpl-shared-8.0.zip"
        ));
        assert!(!glob_match(
            "ffmpeg-n8*-latest-win64-lgpl-shared-8*.zip",
            "ffmpeg-n7.1-latest-win64-lgpl-shared-7.1.zip"
        ));
        assert!(!glob_match(
            "ffmpeg-n8*-latest-win64-lgpl-shared-8*.zip",
            "ffmpeg-n8.0-latest-winarm64-lgpl-shared-8.0.zip"
        ));
        let assets: Vec<(String, String, u64)> = [
            "ffmpeg-master-latest-win64-lgpl-shared.zip",
            "ffmpeg-n7.1-latest-win64-lgpl-shared-7.1.zip",
            "ffmpeg-n8.0-latest-win64-gpl-shared-8.0.zip",
            "ffmpeg-n8.0-latest-win64-lgpl-shared-8.0.zip",
            "checksums.sha256",
        ]
        .iter()
        .map(|n| (n.to_string(), format!("https://x/{n}"), 5))
        .collect();
        assert_eq!(
            pick_ffmpeg_asset(&assets, "win64").unwrap().name,
            "ffmpeg-n8.0-latest-win64-lgpl-shared-8.0.zip"
        );
        assert!(pick_ffmpeg_asset(&assets, "winarm64").is_none());
    }

    fn build_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut buf);
            let opts = zip::write::SimpleFileOptions::default();
            for (n, d) in files {
                z.start_file(*n, opts).unwrap();
                z.write_all(d).unwrap();
            }
            z.finish().unwrap();
        }
        buf.into_inner()
    }

    #[test]
    fn l4_only_ffmpeg_library_names_are_extracted() {
        let dir = tempfile::tempdir().unwrap();
        let z = dir.path().join("f.zip");
        std::fs::write(
            &z,
            build_zip(&[
                ("ffmpeg/bin/avformat-62.dll", b"A"),
                ("ffmpeg/bin/swresample-6.dll", b"B"),
                ("ffmpeg/bin/postproc-59.dll", b"C"),
                ("ffmpeg/bin/evil.dll", b"X"),
                ("ffmpeg/bin/version.dll", b"X"),
                ("ffmpeg/bin/av:stream.dll", b"X"),
                ("ffmpeg/bin/avx y.dll", b"X"),
                ("ffmpeg/bin/avformat-62.dll.exe", b"X"),
            ]),
        )
        .unwrap();
        let out = dir.path().join("bin");
        let mut names = extract_dlls(&z, &out).unwrap();
        names.sort();
        assert_eq!(
            names,
            ["avformat-62.dll", "postproc-59.dll", "swresample-6.dll"]
        );
        assert!(!out.join("evil.dll").exists() && !out.join("version.dll").exists());
    }

    #[test]
    fn extracts_only_bin_dlls() {
        let dir = tempfile::tempdir().unwrap();
        let z = dir.path().join("f.zip");
        std::fs::write(
            &z,
            build_zip(&[
                ("ffmpeg-n8.0/bin/avformat-62.dll", b"A"),
                ("ffmpeg-n8.0/bin/ffmpeg.exe", b"E"),
                ("ffmpeg-n8.0/lib/avformat.lib", b"L"),
                ("ffmpeg-n8.0/include/x.h", b"H"),
                ("ffmpeg-n8.0/bin/swscale-9.dll", b"S"),
            ]),
        )
        .unwrap();
        let out = dir.path().join("bin");
        let mut names = extract_dlls(&z, &out).unwrap();
        names.sort();
        assert_eq!(names, ["avformat-62.dll", "swscale-9.dll"]);
        assert!(!out.join("ffmpeg.exe").exists() && !out.join("avformat.lib").exists());
        let empty = dir.path().join("e.zip");
        std::fs::write(&empty, build_zip(&[("readme.txt", b"x")])).unwrap();
        assert!(extract_dlls(&empty, &dir.path().join("o2")).is_err());
    }

    #[tokio::test]
    async fn installs_from_a_local_release_listing_and_checks_the_checksum() {
        use sha2::{Digest, Sha256};
        let zip_bytes = build_zip(&[(
            "ffmpeg-n8.0-latest-win64-lgpl-shared-8.0/bin/avformat-62.dll",
            b"DLL",
        )]);
        let name = "ffmpeg-n8.0-latest-win64-lgpl-shared-8.0.zip";
        let hash = hex::encode(Sha256::digest(&zip_bytes));
        let server = MockServer::start().await;
        let base = server.uri();
        let listing = |size: u64| {
            serde_json::json!({"assets": [
                {"name": name, "browser_download_url": format!("{base}/{name}"), "size": size},
                {"name": "checksums.sha256", "browser_download_url": format!("{base}/checksums.sha256"), "size": 10}
            ]})
        };
        Mock::given(method("GET"))
            .and(path("/rel"))
            .respond_with(ResponseTemplate::new(200).set_body_json(listing(zip_bytes.len() as u64)))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/{name}")))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(zip_bytes.clone()))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/checksums.sha256"))
            .respond_with(ResponseTemplate::new(200).set_body_string(format!("{hash} *{name}\n")))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        install_ffmpeg_from(
            &http_client().unwrap(),
            &format!("{base}/rel"),
            "win64",
            dir.path(),
            &|_| {},
        )
        .await
        .unwrap();
        assert_eq!(
            std::fs::read(dir.path().join("bin/avformat-62.dll")).unwrap(),
            b"DLL"
        );
        assert!(!dir.path().join(".ffmpeg-download").exists());

        // wrong checksum is refused
        let dir2 = tempfile::tempdir().unwrap();
        server.reset().await;
        Mock::given(method("GET"))
            .and(path("/rel"))
            .respond_with(ResponseTemplate::new(200).set_body_json(listing(zip_bytes.len() as u64)))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/{name}")))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(zip_bytes))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/checksums.sha256"))
            .respond_with(
                ResponseTemplate::new(200).set_body_string(format!("{} *{name}\n", "0".repeat(64))),
            )
            .mount(&server)
            .await;
        let err = install_ffmpeg_from(
            &http_client().unwrap(),
            &format!("{base}/rel"),
            "win64",
            dir2.path(),
            &|_| {},
        )
        .await
        .unwrap_err();
        assert!(matches!(err, OnyxError::Damaged));
        assert!(!dir2.path().join("bin/avformat-62.dll").exists());
    }
}
