//! P7: will this model fit? Reads Basalt's memory plan (`--gpu-plan`) for downloaded models and
//! estimates from file size for models not downloaded yet.

use crate::error::{OnyxError, Result};
use crate::release::basalt_exe;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;

/// How well a model runs on this PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FitBadge {
    /// Lives entirely in graphics memory.
    FitsGpu,
    /// Runs, with help from system memory.
    RamHelp,
    /// Too big for this PC.
    WontRun,
}

/// The largest context a KV type starts with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextLimit {
    pub starts: u64,
    pub fits: u64,
}

/// Fit verdict for a model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fit {
    pub badge: FitBadge,
    /// True when guessed from the file size (the model isn't downloaded yet).
    pub estimate: bool,
    /// Plain-English explanation.
    pub why: String,
    /// Largest context by KV type (`fp16`, `int8`, ...). Empty for estimates.
    pub largest_context: BTreeMap<String, ContextLimit>,
}

/// What Basalt's `--gpu-plan` says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub verdict: Verdict,
    pub why: String,
    pub kv: String,
    pub context: u64,
    pub largest_context: BTreeMap<String, ContextLimit>,
    /// Bytes the host (RAM) side needs in total.
    pub host_total: u64,
    /// Bytes of RAM available.
    pub host_available: u64,
    pub warning: String,
}

/// Basalt's own verdict words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Verdict {
    Fits,
    Ram,
    No,
}

#[derive(Debug, Deserialize, Default)]
struct RawPlan {
    #[serde(default)]
    error: String,
    #[serde(default)]
    warning: String,
    memory: Option<RawMemory>,
}

#[derive(Debug, Deserialize)]
struct RawMemory {
    #[serde(default)]
    kv: String,
    #[serde(default)]
    context: u64,
    verdict: String,
    #[serde(default)]
    why: String,
    host: Option<RawHost>,
    #[serde(default)]
    largest_context: BTreeMap<String, RawLimit>,
}

#[derive(Debug, Deserialize)]
struct RawHost {
    #[serde(default)]
    total: u64,
    #[serde(default)]
    available: u64,
}

#[derive(Debug, Deserialize)]
struct RawLimit {
    #[serde(default)]
    starts: u64,
    #[serde(default)]
    fits: u64,
}

/// Parses the JSON that `basalt --gpu-plan` prints.
pub fn parse_plan(json: &str) -> Result<Plan> {
    let raw: RawPlan = serde_json::from_str(json.trim())?;
    let Some(mem) = raw.memory else {
        let why = if raw.error.is_empty() {
            "Basalt didn't say whether this model fits.".to_string()
        } else {
            raw.error
        };
        return Err(OnyxError::Tool(why));
    };
    let verdict = match mem.verdict.as_str() {
        "fits" => Verdict::Fits,
        "ram" => Verdict::Ram,
        _ => Verdict::No,
    };
    let host = mem.host.unwrap_or(RawHost {
        total: 0,
        available: 0,
    });
    Ok(Plan {
        verdict,
        why: mem.why,
        kv: mem.kv,
        context: mem.context,
        largest_context: mem
            .largest_context
            .into_iter()
            .map(|(k, v)| {
                (
                    k,
                    ContextLimit {
                        starts: v.starts,
                        fits: v.fits,
                    },
                )
            })
            .collect(),
        host_total: host.total,
        host_available: host.available,
        warning: raw.warning,
    })
}

/// Turns a plan into the badge the screens show.
pub fn fit_from_plan(plan: &Plan) -> Fit {
    let (badge, base) = match plan.verdict {
        Verdict::Fits => (FitBadge::FitsGpu, "This model fits entirely in your graphics card's memory, so it runs at full speed."),
        Verdict::Ram => (FitBadge::RamHelp, "This model runs well, using some of your computer's RAM as well as your graphics card."),
        Verdict::No => (FitBadge::WontRun, "This model is too big for your PC with these settings."),
    };
    let why = if plan.why.is_empty() {
        base.to_string()
    } else {
        format!("{base} {}", plan.why)
    };
    Fit {
        badge,
        estimate: false,
        why,
        largest_context: plan.largest_context.clone(),
    }
}

/// Guesses the fit from the model's size before it is downloaded, assuming it may be read from an SSD.
pub fn estimate_fit(total_size: u64, vram_bytes: u64, ram_available_bytes: u64) -> Fit {
    estimate_fit_with(total_size, vram_bytes, ram_available_bytes, true)
}

/// Like [`estimate_fit`], with `mmap_ok` saying whether the models drive is an SSD (so the model can be read from disk).
pub fn estimate_fit_with(
    total_size: u64,
    vram_bytes: u64,
    ram_available_bytes: u64,
    mmap_ok: bool,
) -> Fit {
    let size = total_size as f64;
    let vram = vram_bytes as f64;
    let ram = ram_available_bytes as f64;
    let (badge, why) = if size <= 0.85 * vram {
        (
            FitBadge::FitsGpu,
            "Should fit entirely in your graphics card's memory (estimated from the file size).",
        )
    } else if size <= vram + 0.8 * ram
        || (mmap_ok && total_size <= vram_bytes + ram_available_bytes + 64 * GIB)
    {
        (
            FitBadge::RamHelp,
            "Should run, using some of your computer's RAM as well (estimated from the file size).",
        )
    } else {
        (
            FitBadge::WontRun,
            "This is probably too big for your PC (estimated from the file size).",
        )
    };
    Fit {
        badge,
        estimate: true,
        why: why.into(),
        largest_context: BTreeMap::new(),
    }
}

/// Stops a helper program from flashing a console window on Windows.
pub(crate) fn no_window(cmd: &mut tokio::process::Command) {
    #[cfg(windows)]
    {
        cmd.creation_flags(0x0800_0000);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

/// Runs `basalt --model <path> --serve --kv <kv> --max-context <ctx> --gpu <gpu> --gpu-plan` and parses its answer.
pub async fn run_plan(
    basalt_dir: &Path,
    model_path: &Path,
    kv: &str,
    ctx: u64,
    gpu: &str,
    env: &[(String, String)],
) -> Result<Plan> {
    let exe = basalt_dir.join("bin").join(basalt_exe());
    if !exe.is_file() {
        return Err(OnyxError::Tool("Basalt is not installed yet".into()));
    }
    let mut cmd = tokio::process::Command::new(&exe);
    cmd.current_dir(basalt_dir)
        .arg("--model")
        .arg(model_path)
        .args([
            "--serve",
            "--kv",
            kv,
            "--max-context",
            &ctx.to_string(),
            "--gpu",
            gpu,
            "--gpu-plan",
        ])
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    for (k, v) in env {
        cmd.env(k, v);
    }
    no_window(&mut cmd);
    let out = tokio::time::timeout(Duration::from_secs(90), cmd.output())
        .await
        .map_err(|_| OnyxError::Tool("Basalt took too long to check this model.".into()))?
        .map_err(|e| OnyxError::Tool(format!("Basalt could not start ({e})")))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let start = stdout.find('{').ok_or_else(|| {
        let err = String::from_utf8_lossy(&out.stderr);
        OnyxError::Tool(format!(
            "Basalt's memory check printed nothing. {}",
            err.lines().last().unwrap_or("")
        ))
    })?;
    parse_plan(&stdout[start..])
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = include_str!("../../../docs/reference/fixtures/basalt-plan.json");

    #[test]
    fn parses_the_reference_plan() {
        let p = parse_plan(FIXTURE).unwrap();
        assert_eq!(p.verdict, Verdict::Ram);
        assert_eq!(p.kv, "int8");
        assert_eq!(p.context, 131_072);
        assert_eq!(p.largest_context["int8"].starts, 691_200);
        assert_eq!(p.largest_context["nvfp4"].starts, 1_048_576);
        assert_eq!(p.host_total, 19_123_614_060);
        assert_eq!(p.host_available, 13_995_663_360);
    }

    #[test]
    fn plan_verdicts_map_to_badges() {
        let mut p = parse_plan(FIXTURE).unwrap();
        let fit = fit_from_plan(&p);
        assert_eq!(fit.badge, FitBadge::RamHelp);
        assert!(!fit.estimate);
        assert_eq!(fit.largest_context.len(), 5);
        p.verdict = Verdict::Fits;
        assert_eq!(fit_from_plan(&p).badge, FitBadge::FitsGpu);
        p.verdict = Verdict::No;
        p.why = "Needs 40 GiB more RAM.".into();
        let f = fit_from_plan(&p);
        assert_eq!(f.badge, FitBadge::WontRun);
        assert!(f.why.contains("40 GiB"));
    }

    #[test]
    fn a_plan_with_an_error_is_an_error() {
        let e = parse_plan(r#"{"error":"model file not found","memory":null}"#).unwrap_err();
        assert!(e.message().contains("model file not found"));
        assert!(parse_plan("not json").is_err());
    }

    #[test]
    fn estimates_for_models_not_downloaded_yet() {
        let vram = 16_303 * MIB;
        let ram = 13 * GIB;
        // Qwen4 NVFP4, 34.4 GB, on the reference machine.
        let f = estimate_fit(34_384_266_513, vram, ram);
        assert_eq!(f.badge, FitBadge::RamHelp);
        assert!(f.estimate);
        // Gemma 4 12B, 14.4 GB.
        assert_eq!(
            estimate_fit(14_400_000_000, vram, ram).badge,
            FitBadge::FitsGpu
        );
        // Far too big even with the disk.
        assert_eq!(estimate_fit(200 * GIB, vram, ram).badge, FitBadge::WontRun);
        // Without an SSD to read from, RAM must hold the rest.
        assert_eq!(
            estimate_fit_with(34_384_266_513, vram, ram, false).badge,
            FitBadge::WontRun
        );
        assert_eq!(
            estimate_fit_with(20 * GIB, vram, ram, false).badge,
            FitBadge::RamHelp
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn run_plan_runs_basalt_with_the_plan_flags() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("bin")).unwrap();
        let exe = dir.path().join("bin").join(basalt_exe());
        let script = format!(
            "#!/bin/sh\necho \"args: $@\" >&2\ncat <<'EOF'\nsome log line\n{}\nEOF\n",
            FIXTURE
        );
        std::fs::write(&exe, script).unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        let p = run_plan(
            dir.path(),
            Path::new("/m/q.basalt"),
            "int8",
            131_072,
            "0",
            &[],
        )
        .await
        .unwrap();
        assert_eq!(p.verdict, Verdict::Ram);
    }
}
