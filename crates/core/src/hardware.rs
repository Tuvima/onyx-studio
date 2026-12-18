//! P1: what this computer is, and whether it can host Basalt or should be a client.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::process::Command;
use sysinfo::{DiskKind, Disks, System};

const GIB: u64 = 1024 * 1024 * 1024;
/// Default lowest NVIDIA driver major version (the release manifest's `min_driver` overrides it).
pub const DEFAULT_MIN_DRIVER: u32 = 580;
/// Basalt needs at least this much system memory to host.
const HOST_MIN_RAM: u64 = 15 * GIB; // a "16 GB" PC reports about 15.9 GiB
/// 32 GB nominal: a "32 GB" PC reports 31+ GiB, so 30 GiB counts as meeting it for the limited-host rule.
const NOMINAL_32_RAM: u64 = 30 * GIB;
/// Below this much graphics memory the PC is a limited host.
const LIMITED_VRAM_MIB: u64 = 12_000;
const MIN_FREE_DISK: u64 = 40 * GIB;
const WARN_FREE_DISK: u64 = 60 * GIB;
/// Link shown when the graphics driver is too old.
pub const NVIDIA_DRIVERS_URL: &str = "https://www.nvidia.com/drivers";

/// Operating system family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OsFamily {
    Windows,
    Linux,
    Macos,
}

/// Operating system facts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OsInfo {
    pub family: OsFamily,
    pub name: String,
    pub version: String,
    /// `x64` or `arm64` (or the raw name on anything else).
    pub arch: String,
}

/// Processor facts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CpuInfo {
    pub name: String,
    pub cores: u32,
    pub threads: u32,
    pub avx2: bool,
}

/// System memory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RamInfo {
    pub total_bytes: u64,
    pub available_bytes: u64,
}

/// One NVIDIA graphics card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuInfo {
    pub index: u32,
    pub name: String,
    pub vram_mib: u64,
    pub used_mib: u64,
    pub driver: String,
    pub compute_cap: String,
}

/// What kind of drive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DriveKind {
    Nvme,
    Ssd,
    Hdd,
    Network,
    Removable,
    Unknown,
}

/// How fast it is for loading models.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DriveSpeed {
    Fastest,
    Fast,
    Slow,
    Unknown,
}

/// One drive or volume.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriveInfo {
    pub mount: String,
    pub label: String,
    pub kind: DriveKind,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub speed: DriveSpeed,
}

/// The computer's role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Role {
    Host,
    LimitedHost,
    Client,
}

/// Result of one hardware check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CheckStatus {
    Ok,
    Warn,
    Fail,
}

/// One line of the hardware checklist.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    pub id: String,
    pub status: CheckStatus,
    pub title: String,
    pub detail: String,
    pub fix: Option<String>,
}

/// Everything learned about this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HardwareReport {
    pub os: OsInfo,
    pub cpu: CpuInfo,
    pub ram: RamInfo,
    pub gpus: Vec<GpuInfo>,
    pub glibc: Option<String>,
    pub drives: Vec<DriveInfo>,
    pub role: Role,
    /// Plain-English reason for the role.
    pub role_reason: String,
    pub checks: Vec<Check>,
}

// ---------- nvidia-smi ----------

/// Parses `nvidia-smi --query-gpu=index,name,memory.total,memory.used,driver_version,compute_cap --format=csv,noheader,nounits`.
/// Lines that do not parse are skipped.
pub fn parse_nvidia_smi(text: &str) -> Vec<GpuInfo> {
    text.lines().filter_map(parse_nvidia_line).collect()
}

fn parse_nvidia_line(line: &str) -> Option<GpuInfo> {
    let parts: Vec<&str> = line.split(',').map(str::trim).collect();
    if parts.len() < 6 {
        return None;
    }
    let n = parts.len();
    let index = parts[0].parse().ok()?;
    let name = parts[1..n - 4].join(", ");
    let vram_mib = parts[n - 4].parse().ok()?;
    let used_mib = parts[n - 3].parse().ok()?;
    let driver = parts[n - 2].to_string();
    let compute_cap = parts[n - 1].to_string();
    if name.is_empty() || driver.is_empty() || !compute_cap.contains('.') {
        return None;
    }
    Some(GpuInfo {
        index,
        name,
        vram_mib,
        used_mib,
        driver,
        compute_cap,
    })
}

fn find_nvidia_smi() -> Option<PathBuf> {
    let exe = if cfg!(windows) {
        "nvidia-smi.exe"
    } else {
        "nvidia-smi"
    };
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let candidate = dir.join(exe);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    if cfg!(windows) {
        let candidate = PathBuf::from(r"C:\Windows\System32\nvidia-smi.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

// ---------- P38: two or more graphics cards ----------

/// One NVIDIA card as the "Use all graphics cards" row shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CardLine {
    /// The card's number, as `nvidia-smi` numbers it (what Basalt's `--gpu` takes).
    pub index: u32,
    pub name: String,
    pub vram_mib: u64,
    /// An RTX 50-series (Blackwell) card of the kind this PC's Basalt runs on.
    pub supported: bool,
}

/// What can be done with the cards in this PC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuOptions {
    /// Every NVIDIA card found.
    pub cards: Vec<CardLine>,
    /// "Use all graphics cards" is offered: two or more supported cards.
    pub offer: bool,
    /// Basalt's `--gpu` value naming the supported cards ("0,1"); empty when not offered.
    pub gpu: String,
    /// Plain words about the cards (why some are left out, or why the choice is not offered). Empty for one card.
    pub explanation: String,
}

/// Looks at every card and decides whether "Use all graphics cards" is offered. Only 2 or more RTX 50-series
/// (Blackwell) cards qualify; other cards are named and left out, never offered.
pub fn assess_gpus(gpus: &[GpuInfo], arch: &str) -> GpuOptions {
    let cards: Vec<CardLine> = gpus
        .iter()
        .map(|g| CardLine {
            index: g.index,
            name: g.name.trim_start_matches("NVIDIA ").to_string(),
            vram_mib: g.vram_mib,
            supported: gpu_is_supported(g, arch),
        })
        .collect();
    let good: Vec<&CardLine> = cards.iter().filter(|c| c.supported).collect();
    let bad: Vec<&CardLine> = cards.iter().filter(|c| !c.supported).collect();
    let names = |v: &[&CardLine]| {
        v.iter()
            .map(|c| format!("{} (card {})", c.name, c.index + 1))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let offer = good.len() >= 2;
    let explanation = match (cards.len(), good.len(), bad.len()) {
        (0 | 1, _, _) => String::new(),
        (_, 0, _) => "None of the graphics cards in this PC is an RTX 50-series card, which Basalt needs.".to_string(),
        (_, 1, _) => format!(
            "Only one of your graphics cards is an RTX 50-series card. Basalt can use several cards together only when they all are, so it runs on {} alone. Not used: {}.",
            good[0].name,
            names(&bad)
        ),
        (_, _, 0) => String::new(),
        _ => format!(
            "Basalt can use several cards together only when they are RTX 50-series cards. It will use {}. Not used: {}.",
            names(&good),
            names(&bad)
        ),
    };
    GpuOptions {
        gpu: if offer {
            good.iter()
                .map(|c| c.index.to_string())
                .collect::<Vec<_>>()
                .join(",")
        } else {
            String::new()
        },
        cards,
        offer,
        explanation,
    }
}

/// Reads the NVIDIA cards. No `nvidia-smi` (or a failing one) means no cards.
pub fn detect_gpus() -> Vec<GpuInfo> {
    let Some(smi) = find_nvidia_smi() else {
        return Vec::new();
    };
    let out = crate::proc::output_std(Command::new(smi).args([
        "--query-gpu=index,name,memory.total,memory.used,driver_version,compute_cap",
        "--format=csv,noheader,nounits",
    ]));
    match out {
        Ok(o) if o.status.success() => parse_nvidia_smi(&String::from_utf8_lossy(&o.stdout)),
        _ => Vec::new(),
    }
}

/// The driver's major version ("621.47" gives 621).
pub fn driver_major(driver: &str) -> Option<u32> {
    driver.split('.').next()?.trim().parse().ok()
}

// ---------- glibc ----------

/// Pulls the glibc version out of `ldd --version` output ("ldd (Ubuntu GLIBC 2.39-0ubuntu8.3) 2.39").
pub fn parse_glibc_version(ldd_output: &str) -> Option<String> {
    let first = ldd_output.lines().next()?;
    first.split_whitespace().rev().find_map(|tok| {
        let tok = tok.trim_matches(|c: char| !c.is_ascii_digit() && c != '.');
        let mut it = tok.split('.');
        let major = it.next()?;
        let minor = it.next()?;
        if major.chars().all(|c| c.is_ascii_digit())
            && minor.chars().all(|c| c.is_ascii_digit())
            && !major.is_empty()
            && !minor.is_empty()
        {
            Some(format!("{major}.{minor}"))
        } else {
            None
        }
    })
}

/// True when `version` ("2.39") is at least `major.minor`.
pub fn version_at_least(version: &str, major: u32, minor: u32) -> bool {
    let mut it = version.split('.');
    let a = it.next().and_then(|v| v.parse::<u32>().ok());
    let b = it.next().and_then(|v| v.parse::<u32>().ok());
    match (a, b) {
        (Some(a), Some(b)) => (a, b) >= (major, minor),
        _ => false,
    }
}

fn detect_glibc() -> Option<String> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let out = crate::proc::output_std(Command::new("ldd").arg("--version")).ok()?;
    let text =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    parse_glibc_version(&text)
}

// ---------- drives ----------

/// Decides what kind of drive this is. `device` is the device or volume name sysinfo reports.
pub fn classify_drive(
    device: &str,
    file_system: &str,
    sys_kind: Option<bool>, // Some(true)=SSD, Some(false)=HDD, None=unknown
    removable: bool,
) -> DriveKind {
    let fs = file_system.to_ascii_lowercase();
    let network_fs = [
        "nfs",
        "nfs4",
        "cifs",
        "smb",
        "smbfs",
        "smb3",
        "sshfs",
        "fuse.sshfs",
        "afpfs",
        "9p",
        "davfs",
        "webdav",
    ];
    if network_fs.contains(&fs.as_str()) || device.starts_with("\\\\") || device.starts_with("//") {
        return DriveKind::Network;
    }
    if removable {
        return DriveKind::Removable;
    }
    let dev = device.to_ascii_lowercase();
    match sys_kind {
        Some(true) if dev.contains("nvme") => DriveKind::Nvme,
        Some(true) => DriveKind::Ssd,
        Some(false) => DriveKind::Hdd,
        None if dev.contains("nvme") => DriveKind::Nvme,
        None => DriveKind::Unknown,
    }
}

/// Speed class for a kind of drive.
pub fn speed_for(kind: DriveKind) -> DriveSpeed {
    match kind {
        DriveKind::Nvme => DriveSpeed::Fastest,
        DriveKind::Ssd => DriveSpeed::Fast,
        DriveKind::Hdd | DriveKind::Network | DriveKind::Removable => DriveSpeed::Slow,
        DriveKind::Unknown => DriveSpeed::Unknown,
    }
}

fn is_pseudo_fs(fs: &str, mount: &str) -> bool {
    let pseudo = [
        "tmpfs",
        "devtmpfs",
        "overlay",
        "squashfs",
        "proc",
        "sysfs",
        "cgroup",
        "cgroup2",
        "efivarfs",
        "ramfs",
        "devfs",
        "autofs",
        "fuse.portal",
        "fusectl",
        "debugfs",
        "tracefs",
        "securityfs",
        "pstore",
        "bpf",
        "configfs",
    ];
    pseudo.contains(&fs)
        || mount.starts_with("/proc")
        || mount.starts_with("/sys")
        || mount.starts_with("/dev")
        || mount.starts_with("/run")
        || mount.starts_with("/boot")
        || mount.starts_with("/snap")
        || mount.starts_with("/var/lib/docker")
}

/// Lists the drives, fastest first, then most free space first.
pub fn list_drives() -> Vec<DriveInfo> {
    let Ok(disks) = Disks::new_with_refreshed_list() else {
        return Vec::new();
    };
    let mut drives: Vec<DriveInfo> = disks
        .iter()
        .filter_map(|d| {
            let mount = d.mount_point().to_string_lossy().to_string();
            let fs = d.file_system().to_string_lossy().to_string();
            if d.total_space() == 0 || is_pseudo_fs(&fs, &mount) {
                return None;
            }
            let device = d.name().to_string_lossy().to_string();
            let sys_kind = match d.kind() {
                DiskKind::SSD => Some(true),
                DiskKind::HDD => Some(false),
                _ => None,
            };
            let kind = classify_drive(&device, &fs, sys_kind, d.is_removable());
            let label = if device.is_empty() || device.starts_with("/dev/") {
                mount.clone()
            } else {
                device
            };
            Some(DriveInfo {
                mount,
                label,
                kind,
                total_bytes: d.total_space(),
                free_bytes: d.available_space(),
                speed: speed_for(kind),
            })
        })
        .collect();
    sort_drives(&mut drives);
    drives
}

/// Sorts fastest first, then by free space (most first).
pub fn sort_drives(drives: &mut [DriveInfo]) {
    drives.sort_by(|a, b| a.speed.cmp(&b.speed).then(b.free_bytes.cmp(&a.free_bytes)));
}

/// Picks the drive for models: fastest with the most free space; never network or removable.
pub fn suggest_models_drive(drives: &[DriveInfo]) -> Option<&DriveInfo> {
    drives
        .iter()
        .filter(|d| !matches!(d.kind, DriveKind::Network | DriveKind::Removable))
        .min_by(|a, b| a.speed.cmp(&b.speed).then(b.free_bytes.cmp(&a.free_bytes)))
}

// ---------- role ----------

fn gpu_is_supported(gpu: &GpuInfo, arch: &str) -> bool {
    match arch {
        "arm64" => gpu.compute_cap == "12.1",
        _ => gpu.compute_cap == "12.0",
    }
}

fn best_supported_gpu(r: &HardwareReport) -> Option<&GpuInfo> {
    r.gpus
        .iter()
        .filter(|g| gpu_is_supported(g, &r.os.arch))
        .max_by_key(|g| g.vram_mib)
}

/// Decides the role and explains why in plain English.
///
/// A PC that has everything except a new enough driver is still a `host`: the "graphics driver" check fails
/// and setup waits until it passes.
pub fn decide_role(r: &HardwareReport) -> (Role, String) {
    match r.os.family {
        OsFamily::Macos => {
            return (
                Role::Client,
                "This Mac can't run Basalt, which needs an NVIDIA RTX 50-series card. You can use a host PC or cloud AI.".into(),
            )
        }
        OsFamily::Windows | OsFamily::Linux => {}
    }
    let Some(gpu) = best_supported_gpu(r) else {
        return if let Some(g) = r.gpus.first() {
            (
                Role::Client,
                format!(
                    "{} can't run Basalt, which needs an NVIDIA RTX 50-series card. You can use a host PC or cloud AI.",
                    g.name
                ),
            )
        } else {
            (
                Role::Client,
                "This computer has no NVIDIA graphics card, and Basalt needs an RTX 50-series card. You can use a host PC or cloud AI.".into(),
            )
        };
    };
    if r.os.family == OsFamily::Linux {
        match &r.glibc {
            Some(v) if version_at_least(v, 2, 38) => {}
            Some(v) => {
                return (
                    Role::Client,
                    format!("This Linux version is too old for Basalt (it has glibc {v}, Basalt needs 2.38 or newer, as in Ubuntu 24.04). You can update Linux, or use a host PC or cloud AI."),
                )
            }
            None => {
                return (
                    Role::Client,
                    "We couldn't tell whether this Linux version is new enough for Basalt (it needs glibc 2.38 or newer, as in Ubuntu 24.04). You can use a host PC or cloud AI.".into(),
                )
            }
        }
    }
    if r.os.arch == "x64" && !r.cpu.avx2 {
        return (
            Role::Client,
            "This processor is too old for Basalt, which needs AVX2 support. You can use a host PC or cloud AI.".into(),
        );
    }
    if r.ram.total_bytes < HOST_MIN_RAM {
        return (
            Role::Client,
            "This computer has less than 16 GB of memory, which Basalt needs. You can use a host PC or cloud AI.".into(),
        );
    }
    if gpu.vram_mib < LIMITED_VRAM_MIB || r.ram.total_bytes < NOMINAL_32_RAM {
        return (
            Role::LimitedHost,
            format!(
                "{} can host Basalt, but with {} GB of graphics memory and {} GB of system memory, Onyx Studio will lean on your memory and SSD, so only some models fit well.",
                gpu.name,
                gpu.vram_mib / 1024,
                r.ram.total_bytes / GIB
            ),
        );
    }
    (
        Role::Host,
        format!(
            "{} with {} GB of memory can run Basalt, so this PC can host your AI.",
            gpu.name,
            gpu.vram_mib.div_ceil(1024)
        ),
    )
}

fn gb(bytes: u64) -> u64 {
    (bytes as f64 / GIB as f64).round() as u64
}

fn check(
    id: &str,
    status: CheckStatus,
    title: &str,
    detail: impl Into<String>,
    fix: Option<&str>,
) -> Check {
    Check {
        id: id.into(),
        status,
        title: title.into(),
        detail: detail.into(),
        fix: fix.map(String::from),
    }
}

/// Builds the plain-English checklist shown on the first screen.
pub fn build_checks(r: &HardwareReport, min_driver: u32) -> Vec<Check> {
    let mut out = Vec::new();
    let gpu = best_supported_gpu(r);

    // Graphics card
    out.push(match (gpu, r.gpus.first()) {
        (Some(g), _) => {
            let (status, extra, fix) = if g.vram_mib < LIMITED_VRAM_MIB {
                (CheckStatus::Warn, ". Only some models will fit well.", None)
            } else {
                (CheckStatus::Ok, "", None)
            };
            let all = if r.gpus.len() > 1 {
                format!(
                    " This PC has {} NVIDIA graphics cards: {}.",
                    r.gpus.len(),
                    r.gpus
                        .iter()
                        .map(|c| format!(
                            "{} ({} GB)",
                            c.name.trim_start_matches("NVIDIA "),
                            c.vram_mib.div_ceil(1024)
                        ))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            } else {
                String::new()
            };
            check(
                "gpu",
                status,
                "Graphics card",
                format!(
                    "NVIDIA {} with {} GB of memory{}{}",
                    g.name.trim_start_matches("NVIDIA "),
                    g.vram_mib.div_ceil(1024),
                    extra,
                    all
                ),
                fix,
            )
        }
        (None, Some(g)) => check(
            "gpu",
            CheckStatus::Fail,
            "Graphics card",
            format!(
                "{} isn't an RTX 50-series card, which Basalt needs.",
                g.name
            ),
            Some("Use this computer as a client, with a host PC or cloud AI."),
        ),
        (None, None) => check(
            "gpu",
            CheckStatus::Fail,
            "Graphics card",
            "No NVIDIA graphics card was found. Basalt needs an RTX 50-series card.",
            Some("Use this computer as a client, with a host PC or cloud AI."),
        ),
    });

    // Graphics driver (only meaningful when a card is found)
    if let Some(g) = gpu.or(r.gpus.first()) {
        let major = driver_major(&g.driver);
        out.push(match major {
            Some(m) if m >= min_driver => check(
                "driver",
                CheckStatus::Ok,
                "Graphics driver",
                format!("Version {}, new enough", g.driver),
                None,
            ),
            _ => check(
                "driver",
                CheckStatus::Fail,
                "Graphics driver",
                format!(
                    "Version {} is too old. Basalt needs version {min_driver} or newer.",
                    g.driver
                ),
                Some("Update your graphics driver"),
            ),
        });
    }

    // Memory
    let total_gb = gb(r.ram.total_bytes);
    let free_gb = gb(r.ram.available_bytes);
    out.push(if r.ram.total_bytes < HOST_MIN_RAM {
        check("memory", CheckStatus::Fail, "Memory", format!("{total_gb} GB. Basalt needs at least 16 GB."), Some("Use this computer as a client, or add memory."))
    } else if r.ram.total_bytes < 32 * GIB {
        check(
            "memory",
            CheckStatus::Warn,
            "Memory",
            format!("{total_gb} GB, with {free_gb} GB free right now. We recommend 32 GB, so Onyx Studio will read part of the model from your SSD."),
            None,
        )
    } else {
        check("memory", CheckStatus::Ok, "Memory", format!("{total_gb} GB, with {free_gb} GB free right now."), None)
    });

    // Processor
    let cpu_detail = format!("{}, {} cores", r.cpu.name.trim(), r.cpu.cores);
    out.push(if r.os.arch == "x64" && !r.cpu.avx2 {
        check(
            "processor",
            CheckStatus::Fail,
            "Processor",
            format!("{cpu_detail}. It lacks AVX2, which Basalt needs."),
            Some("Use this computer as a client, with a host PC or cloud AI."),
        )
    } else {
        check("processor", CheckStatus::Ok, "Processor", cpu_detail, None)
    });

    // Storage
    out.push(match suggest_models_drive(&r.drives) {
        Some(d) => {
            let free_gb = d.free_bytes / GIB;
            let desc = match d.kind {
                DriveKind::Nvme => "a fast SSD",
                DriveKind::Ssd => "an SSD",
                DriveKind::Hdd => "a hard drive, so models will load slowly",
                _ => "a drive",
            };
            let room = format!("Room for about {} models.", free_gb / 35);
            if d.free_bytes < MIN_FREE_DISK {
                check("storage", CheckStatus::Fail, "Storage", format!("Only {free_gb} GB free on {}, {desc}. Basalt and one model need about 40 GB.", d.mount), Some("Free up space or pick another drive."))
            } else if d.free_bytes < WARN_FREE_DISK || d.kind == DriveKind::Hdd {
                check("storage", CheckStatus::Warn, "Storage", format!("{free_gb} GB free on {}, {desc}. {room}", d.mount), Some("A drive with more space, ideally an SSD, works better."))
            } else {
                check("storage", CheckStatus::Ok, "Storage", format!("{free_gb} GB free on {}, {desc}. {room}", d.mount), None)
            }
        }
        None => check("storage", CheckStatus::Warn, "Storage", "We couldn't find a drive to keep models on.", Some("Pick a folder for models in Settings, under Computer.")),
    });

    // Operating system
    out.push(match r.os.family {
        OsFamily::Macos => check(
            "os",
            CheckStatus::Fail,
            "Operating system",
            format!("{} {}. Macs can't host Basalt.", r.os.name, r.os.version),
            Some("Use this Mac as a client."),
        ),
        OsFamily::Windows => check(
            "os",
            CheckStatus::Ok,
            "Operating system",
            format!("{} {}", r.os.name, r.os.version),
            None,
        ),
        OsFamily::Linux => match &r.glibc {
            Some(v) if version_at_least(v, 2, 38) => check(
                "os",
                CheckStatus::Ok,
                "Operating system",
                format!("{} {}", r.os.name, r.os.version),
                None,
            ),
            Some(v) => check(
                "os",
                CheckStatus::Fail,
                "Operating system",
                format!(
                    "{} {} is too old for Basalt (glibc {v}; it needs 2.38 or newer).",
                    r.os.name, r.os.version
                ),
                Some("Update to Ubuntu 24.04 or newer, or use Basalt's container image."),
            ),
            None => check(
                "os",
                CheckStatus::Warn,
                "Operating system",
                format!(
                    "{} {}. We couldn't check its glibc version.",
                    r.os.name, r.os.version
                ),
                None,
            ),
        },
    });
    out
}

// ---------- the report ----------

fn os_info() -> OsInfo {
    let family = if cfg!(windows) {
        OsFamily::Windows
    } else if cfg!(target_os = "macos") {
        OsFamily::Macos
    } else {
        OsFamily::Linux
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64".to_string(),
        "aarch64" => "arm64".to_string(),
        other => other.to_string(),
    };
    OsInfo {
        family,
        name: System::name().unwrap_or_else(|_| std::env::consts::OS.to_string()),
        version: System::os_version().unwrap_or_default(),
        arch,
    }
}

fn avx2() -> bool {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        std::is_x86_feature_detected!("avx2")
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    {
        false
    }
}

/// Collects the hardware report for this computer. `min_driver` overrides the default driver minimum.
pub fn get_hardware_report(min_driver: Option<u32>) -> HardwareReport {
    let sys = System::new().ok().map(|mut s| {
        s.refresh_memory();
        s.refresh_cpu_all();
        s
    });
    let cpus = sys.as_ref().map(|s| s.cpus()).unwrap_or(&[]);
    let cpu = CpuInfo {
        name: cpus
            .first()
            .map(|c| c.brand().to_string())
            .unwrap_or_default(),
        cores: System::physical_core_count().unwrap_or(cpus.len()) as u32,
        threads: cpus.len() as u32,
        avx2: avx2(),
    };
    let ram = sys
        .as_ref()
        .map(|s| RamInfo {
            total_bytes: s.total_memory(),
            available_bytes: s.available_memory(),
        })
        .unwrap_or(RamInfo {
            total_bytes: 0,
            available_bytes: 0,
        });
    let mut report = HardwareReport {
        os: os_info(),
        cpu,
        ram,
        gpus: detect_gpus(),
        glibc: detect_glibc(),
        drives: list_drives(),
        role: Role::Client,
        role_reason: String::new(),
        checks: Vec::new(),
    };
    let (role, reason) = decide_role(&report);
    report.role = role;
    report.role_reason = reason;
    report.checks = build_checks(&report, min_driver.unwrap_or(DEFAULT_MIN_DRIVER));
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    const REF_LINE: &str = "0, NVIDIA GeForce RTX 5080, 16303, 2227, 621.47, 12.0";

    fn report(family: OsFamily, gpus: Vec<GpuInfo>, ram_gib: u64) -> HardwareReport {
        HardwareReport {
            os: OsInfo {
                family,
                name: "Windows".into(),
                version: "11".into(),
                arch: "x64".into(),
            },
            cpu: CpuInfo {
                name: "AMD Ryzen 7 9800X3D".into(),
                cores: 8,
                threads: 16,
                avx2: true,
            },
            ram: RamInfo {
                total_bytes: ram_gib * GIB,
                available_bytes: 13 * GIB,
            },
            gpus,
            glibc: Some("2.39".into()),
            drives: vec![DriveInfo {
                mount: "E:\\".into(),
                label: "Data".into(),
                kind: DriveKind::Nvme,
                total_bytes: 2000 * GIB,
                free_bytes: 1600 * GIB,
                speed: DriveSpeed::Fastest,
            }],
            role: Role::Client,
            role_reason: String::new(),
            checks: vec![],
        }
    }

    fn rtx5080(driver: &str) -> GpuInfo {
        GpuInfo {
            index: 0,
            name: "NVIDIA GeForce RTX 5080".into(),
            vram_mib: 16303,
            used_mib: 2227,
            driver: driver.into(),
            compute_cap: "12.0".into(),
        }
    }

    #[test]
    fn parses_reference_line() {
        let gpus = parse_nvidia_smi(REF_LINE);
        assert_eq!(gpus.len(), 1);
        let g = &gpus[0];
        assert_eq!(g.name, "NVIDIA GeForce RTX 5080");
        assert_eq!(g.vram_mib, 16303);
        assert_eq!(g.used_mib, 2227);
        assert_eq!(g.driver, "621.47");
        assert_eq!(g.compute_cap, "12.0");
        assert_eq!(driver_major(&g.driver), Some(621));
    }

    #[test]
    fn skips_malformed_lines_and_reads_two_cards() {
        let text = "garbage\n\n0, RTX 5090, 32607, 100, 610.57, 12.0\n1, RTX 5080, notanumber, 1, 610.57, 12.0\n1, RTX 4090, 24564, 5, 610.57, 8.9\nNo devices were found";
        let gpus = parse_nvidia_smi(text);
        assert_eq!(gpus.len(), 2);
        assert_eq!(gpus[1].compute_cap, "8.9");
        assert!(parse_nvidia_smi("").is_empty());
        assert!(parse_nvidia_smi("0, A, B").is_empty());
    }

    #[test]
    fn card_name_with_comma_survives() {
        let gpus = parse_nvidia_smi("0, NVIDIA RTX, Pro 6000, 97887, 0, 580.65, 12.0");
        assert_eq!(gpus[0].name, "NVIDIA RTX, Pro 6000");
    }

    #[test]
    fn parses_glibc() {
        assert_eq!(
            parse_glibc_version("ldd (Ubuntu GLIBC 2.39-0ubuntu8.3) 2.39\nCopyright").as_deref(),
            Some("2.39")
        );
        assert_eq!(
            parse_glibc_version("ldd (GNU libc) 2.35").as_deref(),
            Some("2.35")
        );
        assert_eq!(parse_glibc_version("nonsense"), None);
        assert_eq!(parse_glibc_version(""), None);
        assert!(version_at_least("2.39", 2, 38));
        assert!(!version_at_least("2.35", 2, 38));
        assert!(version_at_least("3.0", 2, 38));
        assert!(!version_at_least("x", 2, 38));
    }

    #[test]
    fn reference_machine_is_host_with_memory_warning() {
        let mut r = report(OsFamily::Windows, vec![rtx5080("621.47")], 31);
        let (role, reason) = decide_role(&r);
        assert_eq!(role, Role::Host, "{reason}");
        r.role = role;
        let checks = build_checks(&r, 580);
        let mem = checks.iter().find(|c| c.id == "memory").unwrap();
        assert_eq!(mem.status, CheckStatus::Warn);
        assert!(mem.detail.contains("We recommend 32 GB"));
        assert!(
            checks
                .iter()
                .all(|c| c.id == "memory" || c.status == CheckStatus::Ok),
            "{checks:?}"
        );
        let ids: Vec<_> = checks.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(
            ids,
            ["gpu", "driver", "memory", "processor", "storage", "os"]
        );
    }

    #[test]
    fn rtx_4090_is_client() {
        let mut g = rtx5080("580.1");
        g.name = "NVIDIA GeForce RTX 4090".into();
        g.compute_cap = "8.9".into();
        let r = report(OsFamily::Windows, vec![g], 64);
        let (role, reason) = decide_role(&r);
        assert_eq!(role, Role::Client);
        assert!(reason.contains("RTX 4090") && reason.contains("RTX 50-series"));
        assert_eq!(build_checks(&r, 580)[0].status, CheckStatus::Fail);
    }

    #[test]
    fn arm64_needs_12_1() {
        let mut r = report(OsFamily::Linux, vec![rtx5080("580.1")], 128);
        r.os.arch = "arm64".into();
        assert_eq!(decide_role(&r).0, Role::Client);
        r.gpus[0].compute_cap = "12.1".into();
        assert_eq!(decide_role(&r).0, Role::Host);
    }

    #[test]
    fn macos_is_client() {
        let mut r = report(OsFamily::Macos, vec![], 32);
        r.os.arch = "arm64".into();
        let (role, reason) = decide_role(&r);
        assert_eq!(role, Role::Client);
        assert!(reason.starts_with("This Mac can't run Basalt"));
    }

    #[test]
    fn old_driver_stays_host_but_fails_check_with_link() {
        let mut r = report(OsFamily::Windows, vec![rtx5080("570.12")], 64);
        let (role, _) = decide_role(&r);
        assert_eq!(role, Role::Host);
        r.role = role;
        let d = build_checks(&r, 580)
            .into_iter()
            .find(|c| c.id == "driver")
            .unwrap();
        assert_eq!(d.status, CheckStatus::Fail);
        assert_eq!(d.fix.as_deref(), Some("Update your graphics driver"));
        assert!(NVIDIA_DRIVERS_URL.starts_with("https://www.nvidia.com"));
        // overriding the minimum passes it
        let d = build_checks(&r, 570)
            .into_iter()
            .find(|c| c.id == "driver")
            .unwrap();
        assert_eq!(d.status, CheckStatus::Ok);
    }

    #[test]
    fn limited_host_cases() {
        let mut small = rtx5080("580.1");
        small.vram_mib = 8151;
        assert_eq!(
            decide_role(&report(OsFamily::Windows, vec![small], 64)).0,
            Role::LimitedHost
        );
        assert_eq!(
            decide_role(&report(OsFamily::Windows, vec![rtx5080("580.1")], 24)).0,
            Role::LimitedHost
        );
        assert_eq!(
            decide_role(&report(OsFamily::Windows, vec![rtx5080("580.1")], 16)).0,
            Role::LimitedHost
        );
        assert_eq!(
            decide_role(&report(OsFamily::Windows, vec![rtx5080("580.1")], 8)).0,
            Role::Client
        );
        assert_eq!(
            decide_role(&report(OsFamily::Windows, vec![rtx5080("580.1")], 32)).0,
            Role::Host
        );
    }

    #[test]
    fn linux_glibc_and_avx2_rules() {
        let mut r = report(OsFamily::Linux, vec![rtx5080("580.1")], 64);
        r.glibc = Some("2.35".into());
        let (role, reason) = decide_role(&r);
        assert_eq!(role, Role::Client);
        assert!(reason.contains("2.35"));
        r.glibc = Some("2.39".into());
        assert_eq!(decide_role(&r).0, Role::Host);
        r.cpu.avx2 = false;
        assert_eq!(decide_role(&r).0, Role::Client);
    }

    fn drive(mount: &str, kind: DriveKind, free: u64) -> DriveInfo {
        DriveInfo {
            mount: mount.into(),
            label: mount.into(),
            kind,
            total_bytes: 4000 * GIB,
            free_bytes: free * GIB,
            speed: speed_for(kind),
        }
    }

    #[test]
    fn drive_classification() {
        assert_eq!(
            classify_drive("/dev/nvme0n1p2", "ext4", Some(true), false),
            DriveKind::Nvme
        );
        assert_eq!(
            classify_drive("/dev/sda1", "ext4", Some(true), false),
            DriveKind::Ssd
        );
        assert_eq!(
            classify_drive("/dev/sdb1", "ext4", Some(false), false),
            DriveKind::Hdd
        );
        assert_eq!(
            classify_drive("Samsung 990 NVMe", "NTFS", Some(true), false),
            DriveKind::Nvme
        );
        assert_eq!(
            classify_drive("Data", "NTFS", Some(true), false),
            DriveKind::Ssd
        );
        assert_eq!(
            classify_drive("server:/share", "nfs4", None, false),
            DriveKind::Network
        );
        assert_eq!(
            classify_drive("\\\\nas\\share", "NTFS", None, false),
            DriveKind::Network
        );
        assert_eq!(
            classify_drive("/dev/sdc1", "vfat", Some(true), true),
            DriveKind::Removable
        );
        assert_eq!(classify_drive("x", "ext4", None, false), DriveKind::Unknown);
    }

    #[test]
    fn suggests_fastest_roomiest_never_network_or_removable() {
        let mut drives = vec![
            drive("N:", DriveKind::Network, 9000),
            drive("D:", DriveKind::Ssd, 900),
            drive("E:", DriveKind::Nvme, 300),
            drive("F:", DriveKind::Nvme, 1600),
            drive("U:", DriveKind::Removable, 5000),
            drive("H:", DriveKind::Hdd, 4000),
        ];
        assert_eq!(suggest_models_drive(&drives).unwrap().mount, "F:");
        sort_drives(&mut drives);
        let order: Vec<_> = drives.iter().map(|d| d.mount.as_str()).collect();
        assert_eq!(&order[..3], ["F:", "E:", "D:"]);
        let only_bad = vec![
            drive("N:", DriveKind::Network, 100),
            drive("U:", DriveKind::Removable, 100),
        ];
        assert!(suggest_models_drive(&only_bad).is_none());
    }

    #[test]
    fn serialises_camel_case_and_kebab_enums() {
        let r = report(OsFamily::Windows, vec![rtx5080("621.47")], 31);
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["os"]["family"], "windows");
        assert_eq!(v["role"], "client");
        assert_eq!(v["gpus"][0]["vramMib"], 16303);
        assert_eq!(v["drives"][0]["kind"], "nvme");
        assert_eq!(
            serde_json::to_value(Role::LimitedHost).unwrap(),
            "limited-host"
        );
        assert!(v.get("roleReason").is_some());
    }

    #[test]
    fn live_report_does_not_panic() {
        let r = get_hardware_report(None);
        assert!(r.ram.total_bytes > 0);
        assert!(!r.checks.is_empty());
    }

    #[test]
    fn detects_two_blackwell_cards_from_fake_nvidia_smi_output() {
        let text = include_str!("../tests/fixtures/nvidia-smi-two-cards.csv");
        let gpus = parse_nvidia_smi(text);
        assert_eq!(gpus.len(), 2);
        let o = assess_gpus(&gpus, "x64");
        assert!(o.offer);
        assert_eq!(o.gpu, "0,1");
        assert_eq!(o.cards.len(), 2);
        assert!(o.explanation.is_empty());
        let mut r = report(OsFamily::Windows, gpus, 64);
        r.checks = build_checks(&r, 580);
        let gpu = r.checks.iter().find(|c| c.id == "gpu").unwrap();
        assert!(gpu.detail.contains("2 NVIDIA graphics cards"), "{}", gpu.detail);
        assert!(gpu.detail.contains("RTX 5080"));
    }

    #[test]
    fn mixed_or_single_cards_are_explained_not_offered() {
        let mixed = parse_nvidia_smi(include_str!("../tests/fixtures/nvidia-smi-mixed-cards.csv"));
        let o = assess_gpus(&mixed, "x64");
        assert!(!o.offer && o.gpu.is_empty());
        assert!(o.explanation.contains("RTX 4090 (card 2)"), "{}", o.explanation);
        assert!(o.cards.iter().any(|c| !c.supported));
        let one = assess_gpus(&mixed[..1], "x64");
        assert!(!one.offer && one.explanation.is_empty());
        let none = assess_gpus(&[], "x64");
        assert!(!none.offer);
        // Three cards, two usable: only those two are named in `gpu`.
        let mut three = parse_nvidia_smi(include_str!("../tests/fixtures/nvidia-smi-two-cards.csv"));
        three.push(GpuInfo { index: 2, ..mixed[1].clone() });
        let o = assess_gpus(&three, "x64");
        assert!(o.offer);
        assert_eq!(o.gpu, "0,1");
        assert!(o.explanation.contains("Not used"));
    }
}
