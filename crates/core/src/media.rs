//! P13: FFmpeg shared libraries, which Basalt loads at run time for video input.

use crate::error::{OnyxError, Result};
use crate::release::{download_with, http_client};
use crate::ProgressFn;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The one FFmpeg release Onyx Studio downloads: BtbN's dated `autobuild` tag, LGPL shared build (FFmpeg 8.1,
/// avformat 62). Downloaded by direct address and checked against the SHA-256 and size pinned below, so a
/// swapped or moving release is refused (security review M6). To update, change the tag, names, sizes and hashes together.
pub const FFMPEG_TAG: &str = "autobuild-2026-11-30-12-45";

/// A pinned FFmpeg download.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PinnedFfmpeg {
    pub name: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

pub const FFMPEG_WIN64: PinnedFfmpeg = PinnedFfmpeg {
    name: "ffmpeg-n8.1.3-1018-g945159fc5b-win64-lgpl-shared-8.1.zip",
    size: 81_589_449,
    sha256: "ee25bbe9f737686b2184ff119cada3f3db3371e73d9a5839c63feaee84537d4e",
};

pub const FFMPEG_WINARM64: PinnedFfmpeg = PinnedFfmpeg {
    name: "ffmpeg-n8.1.3-1018-g945159fc5b-winarm64-lgpl-shared-8.1.zip",
    size: 56_967_528,
    sha256: "dde12c5d3b03a9c1d6aa1084fd792f3071da7009b4b518e51c34e5cddaaee503",
};

/// Where the pinned builds are downloaded from.
pub const FFMPEG_DOWNLOAD_BASE: &str = "https://github.com/BtbN/FFmpeg-Builds/releases/download";

/// The pinned download for a Windows architecture name (`win64` or `winarm64`).
pub fn pinned_ffmpeg(arch: &str) -> Option<PinnedFfmpeg> {
    match arch {
        "win64" => Some(FFMPEG_WIN64),
        "winarm64" => Some(FFMPEG_WINARM64),
        _ => None,
    }
}

/// Direct download address of a pinned build under `base`.
pub fn ffmpeg_url(base: &str, pin: &PinnedFfmpeg) -> String {
    format!("{base}/{FFMPEG_TAG}/{}", pin.name)
}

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
            "Attach a video in a chat and Onyx Studio will offer to download FFmpeg for you."
                .into(),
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

/// Windows: downloads the pinned FFmpeg LGPL shared build, checks its size and SHA-256, and puts only
/// the DLLs next to `basalt.exe`. Only call this when the user turns on video.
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
        FFMPEG_DOWNLOAD_BASE,
        arch,
        basalt_dir,
        progress,
    )
    .await
}

/// [`install_ffmpeg`] against a chosen download base (tests use a local server and their own pin).
pub async fn install_ffmpeg_from(
    client: &reqwest::Client,
    base: &str,
    arch: &str,
    basalt_dir: &Path,
    progress: ProgressFn<'_>,
) -> Result<FfmpegStatus> {
    let pin = pinned_ffmpeg(arch).ok_or_else(|| {
        OnyxError::Unsupported("There is no FFmpeg build for this computer.".into())
    })?;
    install_pinned(client, &ffmpeg_url(base, &pin), &pin, basalt_dir, progress).await
}

/// Downloads `url`, checks it against `pin`, and unpacks the DLLs.
pub async fn install_pinned(
    client: &reqwest::Client,
    url: &str,
    pin: &PinnedFfmpeg,
    basalt_dir: &Path,
    progress: ProgressFn<'_>,
) -> Result<FfmpegStatus> {
    let tmp = basalt_dir.join(".ffmpeg-download");
    std::fs::create_dir_all(&tmp)?;
    let zip_path = tmp.join(pin.name);
    let result = download_with(
        client,
        url,
        &zip_path,
        Some(pin.size),
        pin.sha256,
        progress,
        "ffmpeg",
        "Downloading FFmpeg for video",
    )
    .await;
    if let Err(e) = result {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(e);
    }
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
    fn pinned_builds_are_dated_and_complete() {
        assert!(FFMPEG_TAG.starts_with("autobuild-"));
        for pin in [FFMPEG_WIN64, FFMPEG_WINARM64] {
            assert_eq!(pin.sha256.len(), 64);
            assert!(pin.sha256.chars().all(|c| c.is_ascii_hexdigit()));
            assert!(pin.name.contains("lgpl-shared-8") && pin.name.ends_with(".zip"));
            assert!(!pin.name.contains("latest"));
            assert!(pin.size > 1_000_000);
        }
        assert_eq!(pinned_ffmpeg("win64"), Some(FFMPEG_WIN64));
        assert_eq!(pinned_ffmpeg("winarm64"), Some(FFMPEG_WINARM64));
        assert_eq!(pinned_ffmpeg("linux"), None);
        assert_eq!(
            ffmpeg_url(FFMPEG_DOWNLOAD_BASE, &FFMPEG_WIN64),
            "https://github.com/BtbN/FFmpeg-Builds/releases/download/autobuild-2026-11-30-12-45/ffmpeg-n8.1.3-1018-g945159fc5b-win64-lgpl-shared-8.1.zip"
        );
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
    async fn installs_a_pinned_zip_and_refuses_a_different_one() {
        use sha2::{Digest, Sha256};
        let zip_bytes = build_zip(&[("ffmpeg-n8.1/bin/avformat-62.dll", b"DLL")]);
        let hash: &'static str =
            Box::leak(hex::encode(Sha256::digest(&zip_bytes)).into_boxed_str());
        let pin = PinnedFfmpeg {
            name: "test.zip",
            size: zip_bytes.len() as u64,
            sha256: hash,
        };
        let server = MockServer::start().await;
        let base = server.uri();
        Mock::given(method("GET"))
            .and(path("/test.zip"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(zip_bytes.clone()))
            .mount(&server)
            .await;
        let url = format!("{base}/test.zip");
        let dir = tempfile::tempdir().unwrap();
        let status = install_pinned(&http_client().unwrap(), &url, &pin, dir.path(), &|_| {})
            .await
            .unwrap();
        assert_eq!(
            std::fs::read(dir.path().join("bin/avformat-62.dll")).unwrap(),
            b"DLL"
        );
        assert!(!dir.path().join(".ffmpeg-download").exists());
        // Only Windows reads the downloaded libraries; Linux reports what the system has installed.
        if cfg!(windows) {
            assert!(status.available);
        } else {
            assert_eq!(status, get_ffmpeg_status(dir.path()));
        }

        // A swapped file (different bytes, same address) is refused and leaves nothing behind.
        let other = build_zip(&[("ffmpeg-n8.1/bin/avformat-62.dll", b"EVIL")]);
        let pin2 = PinnedFfmpeg {
            size: other.len() as u64,
            ..pin
        };
        server.reset().await;
        Mock::given(method("GET"))
            .and(path("/test.zip"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(other))
            .mount(&server)
            .await;
        let dir2 = tempfile::tempdir().unwrap();
        let err = install_pinned(&http_client().unwrap(), &url, &pin2, dir2.path(), &|_| {})
            .await
            .unwrap_err();
        assert!(matches!(err, OnyxError::Damaged));
        assert!(!dir2.path().join("bin/avformat-62.dll").exists());
        assert!(!dir2.path().join(".ffmpeg-download").exists());
    }
}
