//! P3: run `basalt doctor --json` and turn it into a plain-English checklist.

use crate::error::{OnyxError, Result};
use crate::hardware::{CheckStatus, NVIDIA_DRIVERS_URL};
use crate::release::basalt_exe;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Deserialize)]
struct RawDoctor {
    schema: u32,
    ok: bool,
    python: Option<RawPython>,
    driver: Option<RawDriver>,
    #[serde(default, deserialize_with = "null_as_default")]
    gpus: Vec<RawGpu>,
    cuda: Option<RawCuda>,
    ram: Option<RawRam>,
    disk: Option<RawDisk>,
    #[serde(default, deserialize_with = "null_as_default")]
    checks: Vec<RawCheck>,
}

/// Basalt writes `null` for values the machine does not give (for example `gpus` with no driver).
fn null_as_default<'de, D, T>(d: D) -> std::result::Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + serde::Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

#[derive(Debug, Deserialize)]
struct RawPython {
    version: Option<String>,
}
#[derive(Debug, Deserialize)]
struct RawDriver {
    name: Option<String>,
    cuda: Option<String>,
}
#[derive(Debug, Deserialize)]
struct RawGpu {
    index: u32,
    name: String,
    arch: Option<String>,
    vram_mib: Option<u64>,
}
#[derive(Debug, Deserialize)]
struct RawCuda {
    cublas: Option<RawCublas>,
}
#[derive(Debug, Deserialize)]
struct RawCublas {
    version: Option<String>,
}
#[derive(Debug, Deserialize)]
struct RawRam {
    total_mib: Option<u64>,
    available_mib: Option<u64>,
}
#[derive(Debug, Deserialize)]
struct RawDisk {
    free_bytes: Option<u64>,
}
#[derive(Debug, Deserialize)]
struct RawCheck {
    id: String,
    status: CheckStatus,
    message: String,
}

/// A graphics card as Basalt sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoctorGpu {
    pub index: u32,
    pub name: String,
    pub arch: Option<String>,
    pub vram_mib: Option<u64>,
}

/// One line of Basalt's health check, in plain English.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoctorCheck {
    pub id: String,
    pub status: CheckStatus,
    /// Plain-English name of the check.
    pub title: String,
    /// Basalt's own message, kept for "Show details".
    pub detail: String,
    /// One fix for a failed check.
    pub fix: Option<String>,
    /// Link for the fix button, when there is one.
    pub fix_url: Option<String>,
}

/// Basalt's health check result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoctorReport {
    pub ok: bool,
    pub driver_version: Option<String>,
    pub cuda_version: Option<String>,
    pub gpus: Vec<DoctorGpu>,
    pub cublas_version: Option<String>,
    pub python_version: Option<String>,
    pub ram_total_mib: Option<u64>,
    pub ram_available_mib: Option<u64>,
    pub disk_free_bytes: Option<u64>,
    pub checks: Vec<DoctorCheck>,
}

fn plain_title(id: &str) -> &'static str {
    match id {
        "driver" => "Graphics driver",
        "gpu" => "Graphics card",
        "cublas" => "Graphics math library (cuBLAS)",
        "ram" => "Memory",
        "python" => "Python and its packages",
        "config" => "Settings file",
        "model" => "Model files",
        "port" => "Server port",
        "web_port" => "Web page port",
        "disk" => "Free disk space",
        "arguments" => "Start-up options",
        _ => "Check",
    }
}

fn plain_fix(id: &str) -> (Option<&'static str>, Option<&'static str>) {
    match id {
        "driver" => (Some("Update your graphics driver"), Some(NVIDIA_DRIVERS_URL)),
        "gpu" => (Some("Basalt needs an RTX 50-series graphics card. Use this computer as a client instead."), None),
        "cublas" | "python" => (Some("Run setup again to repair the install"), None),
        "ram" => (Some("Close other programs to free memory, then check again"), None),
        "config" => (Some("Reset the engine settings to the recommended ones"), None),
        "model" => (Some("Download the model again"), None),
        "port" | "web_port" => (Some("Close the program using this port, or pick another port in Settings > Advanced"), None),
        "disk" => (Some("Free up space or choose another drive for models"), None),
        _ => (Some("Run the check again"), None),
    }
}

/// Parses the object `basalt doctor --json` prints. Refuses a schema it doesn't know.
pub fn parse_doctor_json(text: &str) -> Result<DoctorReport> {
    let raw: RawDoctor = serde_json::from_str(text.trim()).map_err(|e| {
        OnyxError::Tool(format!(
            "Basalt's health check gave an unreadable answer ({e})"
        ))
    })?;
    if raw.schema != 1 {
        return Err(OnyxError::Tool(
            "Basalt's health check uses a newer format than this Onyx Studio understands".into(),
        ));
    }
    let checks = raw
        .checks
        .into_iter()
        .map(|c| {
            let (fix, fix_url) = if c.status == CheckStatus::Fail {
                plain_fix(&c.id)
            } else {
                (None, None)
            };
            DoctorCheck {
                title: plain_title(&c.id).into(),
                fix: fix.map(String::from),
                fix_url: fix_url.map(String::from),
                id: c.id,
                status: c.status,
                detail: c.message,
            }
        })
        .collect();
    Ok(DoctorReport {
        ok: raw.ok,
        driver_version: raw.driver.as_ref().and_then(|d| d.name.clone()),
        cuda_version: raw.driver.and_then(|d| d.cuda),
        gpus: raw
            .gpus
            .into_iter()
            .map(|g| DoctorGpu {
                index: g.index,
                name: g.name,
                arch: g.arch,
                vram_mib: g.vram_mib,
            })
            .collect(),
        cublas_version: raw.cuda.and_then(|c| c.cublas).and_then(|c| c.version),
        python_version: raw.python.and_then(|p| p.version),
        ram_total_mib: raw.ram.as_ref().and_then(|r| r.total_mib),
        ram_available_mib: raw.ram.and_then(|r| r.available_mib),
        disk_free_bytes: raw.disk.and_then(|d| d.free_bytes),
        checks,
    })
}

/// Runs `<basalt_dir>/bin/basalt doctor --json --models-dir <models_dir>` and parses the answer.
/// `runtime_env` adds environment variables (for example `LD_LIBRARY_PATH` for cuBLAS on Linux).
/// Basalt exits 1 when a check fails but still prints the JSON, so the exit code is not an error here.
pub async fn run_doctor(
    basalt_dir: &Path,
    models_dir: &Path,
    runtime_env: &[(String, String)],
) -> Result<DoctorReport> {
    let report = run_doctor_readonly(basalt_dir, models_dir, runtime_env).await?;
    // Remember the verdict for `get_install_status` (best effort).
    let _ = std::fs::write(
        basalt_dir.join("onyx-doctor.json"),
        serde_json::json!({ "ok": report.ok }).to_string(),
    );
    Ok(report)
}

/// [`run_doctor`] without leaving a note in the folder (P29: a Basalt the user adopted is never written to).
pub async fn run_doctor_readonly(
    basalt_dir: &Path,
    models_dir: &Path,
    runtime_env: &[(String, String)],
) -> Result<DoctorReport> {
    let exe = basalt_dir.join("bin").join(basalt_exe());
    if !exe.is_file() {
        return Err(OnyxError::Tool("Basalt is not installed yet".into()));
    }
    let mut cmd = tokio::process::Command::new(&exe);
    cmd.current_dir(basalt_dir)
        .args(["doctor", "--json", "--models-dir"])
        .arg(models_dir);
    for (k, v) in runtime_env {
        cmd.env(k, v);
    }
    cmd.stdin(std::process::Stdio::null());
    let out = crate::proc::output(&mut cmd)
        .await
        .map_err(|e| OnyxError::Tool(format!("Basalt could not start ({e})")))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    if stdout.trim().is_empty() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(OnyxError::Tool(format!(
            "Basalt's health check printed nothing. {}",
            err.lines().last().unwrap_or("")
        )));
    }
    parse_doctor_json(&stdout)
}

/// Runs the health check on the installed Basalt, with the default models folder and cuBLAS environment.
pub async fn run_installed_doctor(locations: &crate::paths::Locations) -> Result<DoctorReport> {
    let status = crate::runtime::get_install_status(&locations.basalt);
    let dir = status
        .path
        .ok_or_else(|| OnyxError::Tool("Basalt is not installed yet".into()))?;
    if status.adopted {
        // Their folder: the verdict is kept in Onyx's own `current.json`.
        let report = run_doctor_readonly(&dir, &locations.models, &[]).await?;
        crate::release::set_current_doctor_ok(&locations.basalt, report.ok);
        return Ok(report);
    }
    run_doctor(&dir, &locations.models, &crate::runtime::runtime_env(&dir)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The example from docs/reference/basalt/doctor-json.md.
    const EXAMPLE: &str = r#"{
  "schema": 1,
  "ok": true,
  "python": {"version": "3.12.4", "executable": "/path/to/python"},
  "driver": {"name": "610.57.04", "cuda": "13.3"},
  "gpus": [{"index": 0, "name": "RTX 5090", "arch": "12.0", "vram_mib": 32607}],
  "cuda": {"cublas": {"found": true, "path": "/usr/local/cuda/lib64/libcublas.so.13", "version": "13.6.0"}},
  "ram": {"total_mib": 124113, "available_mib": 89553},
  "disk": {"path": "/data/models", "free_bytes": 227761209344, "total_bytes": 488420507648},
  "checks": [{"id": "driver", "status": "ok", "message": "the NVIDIA driver 610.57.04 (CUDA 13.3)"}]
}"#;

    #[test]
    fn parses_doc_example() {
        let r = parse_doctor_json(EXAMPLE).unwrap();
        assert!(r.ok);
        assert_eq!(r.driver_version.as_deref(), Some("610.57.04"));
        assert_eq!(r.cuda_version.as_deref(), Some("13.3"));
        assert_eq!(r.cublas_version.as_deref(), Some("13.6.0"));
        assert_eq!(r.python_version.as_deref(), Some("3.12.4"));
        assert_eq!(r.gpus[0].vram_mib, Some(32607));
        assert_eq!(r.ram_total_mib, Some(124113));
        assert_eq!(r.disk_free_bytes, Some(227761209344));
        assert_eq!(r.checks.len(), 1);
        assert_eq!(r.checks[0].title, "Graphics driver");
        assert_eq!(r.checks[0].status, CheckStatus::Ok);
        assert_eq!(
            r.checks[0].detail,
            "the NVIDIA driver 610.57.04 (CUDA 13.3)"
        );
        assert!(r.checks[0].fix.is_none());
    }

    #[test]
    fn nulls_and_failures_are_handled() {
        let json = r#"{"schema":1,"ok":false,"python":null,"driver":null,"gpus":[],"cuda":null,"ram":null,"disk":null,
          "checks":[{"id":"driver","status":"fail","message":"no NVIDIA driver found: install one"},
                    {"id":"cublas","status":"fail","message":"cuBLAS 13 not found"},
                    {"id":"disk","status":"warn","message":"warning: 8 GiB free"}]}"#;
        let r = parse_doctor_json(json).unwrap();
        assert!(!r.ok);
        assert!(r.driver_version.is_none() && r.disk_free_bytes.is_none());
        assert_eq!(
            r.checks[0].fix.as_deref(),
            Some("Update your graphics driver")
        );
        assert_eq!(
            r.checks[0].fix_url.as_deref(),
            Some("https://www.nvidia.com/drivers")
        );
        assert_eq!(
            r.checks[1].fix.as_deref(),
            Some("Run setup again to repair the install")
        );
        assert_eq!(r.checks[2].status, CheckStatus::Warn);
        assert!(r.checks[2].fix.is_none());
    }

    #[test]
    fn bad_input_and_unknown_schema_refused() {
        assert!(parse_doctor_json("not json").is_err());
        assert!(parse_doctor_json(r#"{"schema":2,"ok":true}"#).is_err());
    }

    #[test]
    fn serialises_camel_case() {
        let v = serde_json::to_value(parse_doctor_json(EXAMPLE).unwrap()).unwrap();
        assert!(v.get("cublasVersion").is_some());
        assert_eq!(v["checks"][0]["status"], "ok");
    }

    #[tokio::test]
    async fn missing_install_is_a_clear_error() {
        let dir = tempfile::tempdir().unwrap();
        let err = run_doctor(dir.path(), dir.path(), &[]).await.unwrap_err();
        assert!(err.message().contains("not installed"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn runs_a_fake_basalt_that_exits_1_with_json() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("bin")).unwrap();
        let exe = dir.path().join("bin/basalt");
        std::fs::write(
            &exe,
            format!("#!/bin/sh\ncat <<'EOF'\n{EXAMPLE}\nEOF\nexit 1\n"),
        )
        .unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        let r = run_doctor(dir.path(), dir.path(), &[("X".into(), "y".into())])
            .await
            .unwrap();
        assert!(r.ok);
        assert!(dir.path().join("onyx-doctor.json").exists());
    }

    #[test]
    fn parses_real_output_with_no_driver() {
        // Captured from Basalt 0.8.0 `doctor --json` on a machine with no NVIDIA driver: `gpus` is null.
        let text = include_str!("../tests/fixtures/doctor-no-driver.json");
        let r = parse_doctor_json(text).expect("parses");
        assert!(!r.ok);
        assert!(r.gpus.is_empty());
        assert!(r.checks.iter().any(|c| c.id == "driver"));
    }
}
