//! P28: "Share your speed with the Basalt community".
//!
//! Everything here follows Basalt's own documents, read from `jesdga95/basalt` at commit
//! `2b42b327e67deb95cd03e1c3a9a112e4c1fcfd3c`:
//! - `docs/community.md`: run `basalt-bench --community --model PACK --submitter NAME`; the bench starts its own
//!   engine, writes the row to `<community dir>/runs/<model slug>/<id>.json` and prints it; `--submitter` is one
//!   name, no spaces, at most 40 characters; `notes` (at most 200 characters) is added by hand; a row is refused
//!   when experts would be read from the SSD.
//! - `src/program/bench_help.inc`: with `--community` only `--model`, `--submitter`, `--community-dir`,
//!   `--fixtures`, `--logs` and `--print-command` are accepted (anything else makes rows incomparable).
//! - `tools/check_benchmarks.py`: the file format ("house format": fixed key order, 2-space indent, one trailing
//!   newline) and the run id (first 12 hex digits of a SHA-256 of the setup).
//!
//! Sharing is a pull request: Onyx Studio puts the file on the clipboard and opens GitHub's "new file" page with the
//! name and contents filled in; the person presses GitHub's own buttons.

use crate::error::{OnyxError, Result};
use crate::plan::no_window;
use crate::Progress;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio_util::sync::CancellationToken;

/// The repository community runs are added to.
pub const COMMUNITY_REPO: &str = "jesdga95/basalt";
/// The branch the new-file page targets (community.md: "When a run lands on `main`").
pub const COMMUNITY_BRANCH: &str = "main";
/// Where run files live in that repository (community.md: `docs/community/runs/<model>/<id>.json`).
pub const RUNS_PATH: &str = "docs/community/runs";
/// Longest submitter name and note (community.md, check_benchmarks.py).
pub const MAX_SUBMITTER: usize = 40;
pub const MAX_NOTES: usize = 200;

/// The bench program's file name for this OS.
pub fn bench_exe() -> &'static str {
    if cfg!(windows) {
        "basalt-bench.exe"
    } else {
        "basalt-bench"
    }
}

/// Checks the shown name against Basalt's rules: one name, no spaces, 1 to 40 characters, no control characters.
pub fn validate_submitter(name: &str) -> Result<String> {
    let name = name.trim();
    let bad = |m: &str| Err(OnyxError::Invalid(m.into()));
    if name.is_empty() {
        return bad("Type the name you want shown next to your result.");
    }
    if name.chars().count() > MAX_SUBMITTER {
        return bad("Use a name of 40 characters or fewer.");
    }
    if name.chars().any(|c| c.is_whitespace()) {
        return bad("Use one name with no spaces, for example MyName or my-name.");
    }
    if name.starts_with('-') {
        return bad("Start the name with a letter or number, not a dash.");
    }
    if name.chars().any(|c| c.is_control()) {
        return bad("That name has characters that can't be shown.");
    }
    if name.eq_ignore_ascii_case("YOUR_NAME") {
        return bad("Type your own name instead of YOUR_NAME.");
    }
    Ok(name.to_string())
}

/// Checks the optional note: at most 200 characters, on one line.
pub fn validate_notes(notes: &str) -> Result<String> {
    let notes = notes.trim();
    if notes.chars().count() > MAX_NOTES {
        return Err(OnyxError::Invalid(
            "Keep the note to 200 characters or fewer.".into(),
        ));
    }
    if notes.chars().any(|c| c.is_control()) {
        return Err(OnyxError::Invalid(
            "Write the note on one line, with no special characters.".into(),
        ));
    }
    Ok(notes.to_string())
}

/// The exact arguments for the community benchmark. Only the options Basalt allows with `--community`.
pub fn command_args(
    model_path: &Path,
    submitter: &str,
    community_dir: &Path,
    fixtures: Option<&Path>,
) -> Vec<String> {
    let mut a = vec![
        "--community".to_string(),
        "--model".into(),
        model_path.display().to_string(),
        "--submitter".into(),
        submitter.to_string(),
        "--community-dir".into(),
        community_dir.display().to_string(),
    ];
    if let Some(f) = fixtures {
        a.push("--fixtures".into());
        a.push(f.display().to_string());
    }
    a
}

/// A finished run: Basalt's row as it wrote it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BenchEntry {
    /// The row exactly as Basalt wrote it (keys as in `check_benchmarks.py`).
    pub row: Value,
    /// Basalt's file name without `.json` (the run id).
    pub id: String,
    pub model: String,
    pub submitter: String,
    pub decode_tps: f64,
    pub prefill_16k_tps: f64,
    pub prefill_64k_tps: f64,
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum BenchOutcome {
    /// Basalt measured and wrote a row.
    Done { entry: BenchEntry },
    /// Basalt refused to print a row; `message` is Basalt's own text.
    Refused { message: String },
}

/// Reads the row the bench wrote under `<dir>/runs/<model>/<id>.json` (the newest file). Only files changed at or
/// after `started` count, so an older result left in the folder is never offered as the new one.
pub fn read_written_row(
    community_dir: &Path,
    started: std::time::SystemTime,
) -> Result<BenchEntry> {
    let runs = community_dir.join("runs");
    let mut newest: Option<(std::time::SystemTime, PathBuf)> = None;
    for model_dir in std::fs::read_dir(&runs)?.flatten() {
        if !model_dir.path().is_dir() {
            continue;
        }
        for f in std::fs::read_dir(model_dir.path())?.flatten() {
            let p = f.path();
            if p.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let t = f
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(std::time::UNIX_EPOCH);
            if t < started {
                continue;
            }
            if newest.as_ref().is_none_or(|(n, _)| t > *n) {
                newest = Some((t, p));
            }
        }
    }
    let (_, path) = newest.ok_or_else(|| {
        OnyxError::Tool(
            "Basalt finished but did not save a result. Try the speed share again.".into(),
        )
    })?;
    let row: Value = serde_json::from_slice(&std::fs::read(&path)?)?;
    entry_from_row(row, path.file_stem().and_then(|s| s.to_str()).unwrap_or(""))
}

/// Builds a [`BenchEntry`] from a row, checking the fields the screen shows.
pub fn entry_from_row(row: Value, id: &str) -> Result<BenchEntry> {
    let text = |k: &str| row[k].as_str().map(String::from);
    let num = |k: &str| row[k].as_f64();
    let damaged =
        || OnyxError::Tool("Basalt's result was incomplete, so it can't be shared.".into());
    Ok(BenchEntry {
        id: id.to_string(),
        model: text("model").ok_or_else(damaged)?,
        submitter: text("submitter").ok_or_else(damaged)?,
        decode_tps: num("decode_tps").ok_or_else(damaged)?,
        prefill_16k_tps: num("prefill_16k_tps").ok_or_else(damaged)?,
        prefill_64k_tps: num("prefill_64k_tps").ok_or_else(damaged)?,
        row,
    })
}

// ---------- the entry file ----------

const ROW_ORDER: &[&str] = &[
    "submitter",
    "date",
    "commit",
    "engine_version",
    "preset",
    "model",
    "gpus",
    "ram_gib",
    "cpu",
    "ram_gbps",
    "os",
    "quant",
    "kv",
    "prefill_16k_tps",
    "prefill_64k_tps",
    "decode_tps",
    "decode_conv_tps",
    "decode_struct_tps",
    "decode_prose_tps",
    "accept_conv_pct",
    "accept_struct_pct",
    "accept_prose_pct",
    "draft_len_conv",
    "draft_len_struct",
    "draft_len_prose",
    "engine_args",
    "notes",
];
const GPU_ORDER: &[&str] = &[
    "name", "vram_gib", "power_w", "pcie", "h2d_gbps", "sm_mhz", "mem_mhz",
];

fn ordered(map: &serde_json::Map<String, Value>, order: &[&str]) -> Vec<(String, Value)> {
    let mut out: Vec<(String, Value)> = order
        .iter()
        .filter_map(|k| map.get(*k).map(|v| (k.to_string(), v.clone())))
        .collect();
    for (k, v) in map {
        if !order.contains(&k.as_str()) {
            out.push((k.clone(), v.clone()));
        }
    }
    out
}

fn write_value(out: &mut String, v: &Value, indent: usize, key_order: &[&str]) {
    let pad = |n: usize| " ".repeat(n * 2);
    match v {
        Value::Object(m) => {
            let items = ordered(m, key_order);
            if items.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push_str("{\n");
            for (i, (k, val)) in items.iter().enumerate() {
                out.push_str(&pad(indent + 1));
                out.push_str(&serde_json::to_string(k).unwrap_or_default());
                out.push_str(": ");
                if k == "gpus" {
                    write_gpus(out, val, indent + 1);
                } else {
                    write_value(out, val, indent + 1, &[]);
                }
                out.push_str(if i + 1 < items.len() { ",\n" } else { "\n" });
            }
            out.push_str(&pad(indent));
            out.push('}');
        }
        Value::Array(a) => {
            if a.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push_str("[\n");
            for (i, val) in a.iter().enumerate() {
                out.push_str(&pad(indent + 1));
                write_value(out, val, indent + 1, &[]);
                out.push_str(if i + 1 < a.len() { ",\n" } else { "\n" });
            }
            out.push_str(&pad(indent));
            out.push(']');
        }
        other => out.push_str(&serde_json::to_string(other).unwrap_or_default()),
    }
}

fn write_gpus(out: &mut String, v: &Value, indent: usize) {
    let Value::Array(a) = v else {
        write_value(out, v, indent, &[]);
        return;
    };
    let pad = |n: usize| " ".repeat(n * 2);
    out.push_str("[\n");
    for (i, g) in a.iter().enumerate() {
        out.push_str(&pad(indent + 1));
        write_value(out, g, indent + 1, GPU_ORDER);
        out.push_str(if i + 1 < a.len() { ",\n" } else { "\n" });
    }
    out.push_str(&pad(indent));
    out.push(']');
}

/// The run file in Basalt's house format (what `tools/check_benchmarks.py --fix` writes): fixed key order,
/// 2-space indent, one trailing newline. `notes` (already checked) is added when not empty and replaces any old one.
pub fn entry_file_contents(row: &Value, notes: &str) -> String {
    let mut row = row.clone();
    if let Value::Object(m) = &mut row {
        if notes.is_empty() {
            m.remove("notes");
        } else {
            m.insert("notes".into(), Value::String(notes.to_string()));
        }
    }
    let mut s = String::new();
    write_value(&mut s, &row, 0, ROW_ORDER);
    s.push('\n');
    s
}

/// The run id Basalt names the file by: the first 12 hex digits of the SHA-256 of
/// `[submitter (ASCII lower case), model, quant, cpu, ram_gib, os, [[gpu name, vram_gib, power_w], ...]]`
/// as compact JSON with whole numbers (`row_id` in `tools/check_benchmarks.py`).
pub fn row_id(row: &Value) -> String {
    let q = |v: &Value| serde_json::to_string(v.as_str().unwrap_or("")).unwrap_or_default();
    let n = |v: &Value| v.as_f64().map(|x| format!("{x:.0}")).unwrap_or_default();
    let gpus: Vec<String> = row["gpus"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|g| g.is_object())
                .map(|g| {
                    format!(
                        "[{},{},{}]",
                        q(&g["name"]),
                        n(&g["vram_gib"]),
                        n(&g["power_w"])
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let submitter = row["submitter"].as_str().unwrap_or("").to_ascii_lowercase();
    let text = format!(
        "[{},{},{},{},{},{},[{}]]",
        serde_json::to_string(&submitter).unwrap_or_default(),
        q(&row["model"]),
        q(&row["quant"]),
        q(&row["cpu"]),
        n(&row["ram_gib"]),
        q(&row["os"]),
        gpus.join(",")
    );
    hex::encode(Sha256::digest(text.as_bytes()))[..12].to_string()
}

/// What the Share step needs: the file, where it goes and the GitHub page that creates it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BenchShare {
    /// `<id>.json`.
    pub file_name: String,
    /// `docs/community/runs/<model slug>/<id>.json`.
    pub path: String,
    /// The exact text that becomes public (also what "Show the exact entry" shows).
    pub contents: String,
    /// GitHub's new-file page in the community repository, with name and contents filled in.
    pub new_file_url: String,
}

/// Percent-encodes everything except letters, digits and `-._~` (valid in a query string).
pub fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Builds the entry file and the GitHub "new file" link for a finished run.
pub fn build_share(entry: &BenchEntry, notes: &str) -> Result<BenchShare> {
    let notes = validate_notes(notes)?;
    let id = if entry.id.is_empty() {
        row_id(&entry.row)
    } else {
        entry.id.clone()
    };
    if id.len() != 12 || !id.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(OnyxError::Invalid(
            "That result has no valid name, so it can't be shared.".into(),
        ));
    }
    let slug = entry.model.to_ascii_lowercase();
    if slug.is_empty() || slug.contains(['/', '\\', '?', '#']) || slug.contains("..") {
        return Err(OnyxError::Invalid(
            "That result has no valid model name, so it can't be shared.".into(),
        ));
    }
    let contents = entry_file_contents(&entry.row, &notes);
    let file_name = format!("{id}.json");
    let dir = format!("{RUNS_PATH}/{slug}");
    // The folder name goes into the link's path, so it is encoded too (a space, `%` or `&` must not change the link).
    let dir_in_url = format!("{RUNS_PATH}/{}", url_encode(&slug));
    Ok(BenchShare {
        new_file_url: format!(
            "https://github.com/{COMMUNITY_REPO}/new/{COMMUNITY_BRANCH}/{dir_in_url}?filename={}&value={}",
            url_encode(&file_name),
            url_encode(&contents)
        ),
        path: format!("{dir}/{file_name}"),
        file_name,
        contents,
    })
}

// ---------- running the bench ----------

/// Picks Basalt's own words out of its output when it refuses: the last lines that explain why.
pub fn refusal_text(stdout: &str, stderr: &str) -> String {
    fn keep(s: &str) -> Vec<&str> {
        s.lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('|'))
            .collect()
    }
    let err = keep(stderr);
    let lines = if err.is_empty() { keep(stdout) } else { err };
    let tail: Vec<&str> = lines.iter().rev().take(4).rev().copied().collect();
    if tail.is_empty() {
        "Basalt stopped without saying why.".to_string()
    } else {
        tail.join(" ")
    }
}

/// Runs `basalt-bench --community …` and reads the row it wrote. The AI server must already be stopped (the
/// caller does that). Progress lines from Basalt's stderr are forwarded as `onyx://progress` (job `bench`).
pub async fn run_bench(
    basalt_dir: &Path,
    model_path: &Path,
    submitter: &str,
    community_dir: &Path,
    env: &[(String, String)],
    progress: &(dyn Fn(Progress) + Send + Sync),
    cancel: &CancellationToken,
) -> Result<BenchOutcome> {
    let submitter = validate_submitter(submitter)?;
    let exe = basalt_dir.join("bin").join(bench_exe());
    if !exe.is_file() {
        return Err(OnyxError::Tool(
            "This version of Basalt has no speed test for sharing. Update Basalt, then try again."
                .into(),
        ));
    }
    std::fs::create_dir_all(community_dir)?;
    let fixtures = basalt_dir.join("data").join("bench");
    let args = command_args(
        model_path,
        &submitter,
        community_dir,
        fixtures.is_dir().then_some(fixtures.as_path()),
    );
    let mut cmd = tokio::process::Command::new(&exe);
    cmd.current_dir(basalt_dir)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    for (k, v) in env {
        cmd.env(k, v);
    }
    no_window(&mut cmd);
    // Taken just before the run: any result file older than this is left over from an earlier run.
    // (A little slack covers file systems that store coarse modification times.)
    let started = std::time::SystemTime::now() - std::time::Duration::from_secs(2);
    let mut child = crate::proc::spawn(&mut cmd)
        .map_err(|e| OnyxError::Tool(format!("Basalt's speed test could not start ({e})")))?;
    // `next_line` is cancel safe: if the other branch of the select wins, no half-read line is lost.
    let mut out = child.stdout.take().map(|s| BufReader::new(s).lines());
    let mut err = child.stderr.take().map(|s| BufReader::new(s).lines());
    let (mut out_text, mut err_text) = (String::new(), String::new());
    let (mut out_done, mut err_done) = (out.is_none(), err.is_none());
    while !(out_done && err_done) {
        tokio::select! {
            _ = cancel.cancelled() => {
                let _ = child.kill().await;
                return Err(OnyxError::Cancelled);
            }
            n = async { out.as_mut().unwrap().next_line().await }, if !out_done => {
                match n {
                    Ok(Some(line)) => { out_text.push_str(&line); out_text.push('\n'); }
                    _ => out_done = true,
                }
            }
            n = async { err.as_mut().unwrap().next_line().await }, if !err_done => {
                match n {
                    Ok(Some(line)) => {
                        err_text.push_str(&line);
                        err_text.push('\n');
                        let line = line.trim();
                        if !line.is_empty() {
                            progress(Progress::new("bench", "running", 0, 0, line));
                        }
                    }
                    _ => err_done = true,
                }
            }
        }
    }
    let status = child.wait().await?;
    if !status.success() {
        return Ok(BenchOutcome::Refused {
            message: refusal_text(&out_text, &err_text),
        });
    }
    match read_written_row(community_dir, started) {
        Ok(entry) => Ok(BenchOutcome::Done { entry }),
        // The bench exited cleanly but printed no row (it refuses with a message and a non-zero status, but
        // be safe): show its words.
        Err(_) => Ok(BenchOutcome::Refused {
            message: refusal_text(&out_text, &err_text),
        }),
    }
}

// ---------- P38: Auto-tune runs ----------

/// Longest one Auto-tune measurement may take.
const TUNE_RUN_LIMIT: std::time::Duration = std::time::Duration::from_secs(20 * 60);

/// The decode fixtures Auto-tune runs. Giving `-t` alone skips the prefill depths (`basalt-bench --help`: "giving
/// one of -p / -t runs only what is given"), so a try measures decode speed only and takes a few minutes.
pub const TUNE_FIXTURES: &str = "conv,struct,prose";

/// Arguments for one Auto-tune measurement, exactly as `basalt-bench` takes them without `--community`
/// (`src/program/bench_options.cpp`): `--model <pack> -t conv,struct,prose -o json [--fixtures <dir>] <engine options>`.
/// `-o json` prints the full detail as one JSON object on stdout; progress goes to stderr. Engine options go last:
/// any long flag the bench does not know is passed to the engine with the value that follows it.
pub fn tune_args(model_path: &Path, flags: &[String], fixtures: Option<&Path>) -> Vec<String> {
    let mut a = vec![
        "--model".to_string(),
        model_path.display().to_string(),
        "-t".into(),
        TUNE_FIXTURES.into(),
        "-o".into(),
        "json".into(),
    ];
    if let Some(f) = fixtures {
        a.push("--fixtures".into());
        a.push(f.display().to_string());
    }
    a.extend(flags.iter().cloned());
    a
}

/// The decode speed in `basalt-bench -o json` output (`src/program/bench_report.cpp`). Without `--community` the
/// bench prints no `decode_tps`: each decode request is a `results` entry with `test` `"tg <fixture>"`, `tokens` and
/// `decode_ms`. The speed is Basalt's own community definition, tokens over decode time summed over the decode
/// fixtures (token-weighted); the `summary` rows' `tok_s_mean` are the fallback when `results` lack the counts.
pub fn parse_tune_output(stdout: &str) -> Option<f64> {
    let mut report: Option<Value> = None;
    for (i, _) in stdout.match_indices('{') {
        let mut de = serde_json::Deserializer::from_str(&stdout[i..]).into_iter::<Value>();
        if let Some(Ok(v)) = de.next() {
            if v.get("results").is_some() || v.get("summary").is_some() {
                report = Some(v);
            }
        }
    }
    let report = report?;
    let is_decode = |r: &&Value| r["test"].as_str().is_some_and(|t| t.starts_with("tg "));
    let (mut tokens, mut ms) = (0.0, 0.0);
    for r in report["results"].as_array().into_iter().flatten().filter(is_decode) {
        if let (Some(t), Some(m)) = (r["tokens"].as_f64(), r["decode_ms"].as_f64()) {
            tokens += t;
            ms += m;
        }
    }
    let speed = if tokens > 0.0 && ms > 0.0 {
        tokens / (ms / 1000.0)
    } else {
        let rows: Vec<f64> = report["summary"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(is_decode)
            .filter_map(|r| r["tok_s_mean"].as_f64())
            .collect();
        if rows.is_empty() {
            return None;
        }
        rows.iter().sum::<f64>() / rows.len() as f64
    };
    Some(speed).filter(|t| t.is_finite() && *t > 0.0)
}

/// Runs `basalt-bench` once with the given engine options and returns the decode speed. `Ok(None)` when Basalt
/// refused or printed no speed. The AI server must already be stopped (the caller does that).
pub async fn run_tune_bench(
    basalt_dir: &Path,
    model_path: &Path,
    flags: &[String],
    env: &[(String, String)],
    progress: &(dyn Fn(Progress) + Send + Sync),
    cancel: &CancellationToken,
) -> Result<Option<f64>> {
    let exe = basalt_dir.join("bin").join(bench_exe());
    if !exe.is_file() {
        return Err(OnyxError::Tool(
            "This version of Basalt has no speed test, so Auto-tune can't run. Update Basalt, then try again.".into(),
        ));
    }
    let fixtures = basalt_dir.join("data").join("bench");
    let args = tune_args(model_path, flags, fixtures.is_dir().then_some(fixtures.as_path()));
    let mut cmd = tokio::process::Command::new(&exe);
    cmd.current_dir(basalt_dir)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    for (k, v) in env {
        cmd.env(k, v);
    }
    no_window(&mut cmd);
    let mut child = crate::proc::spawn(&mut cmd)
        .map_err(|e| OnyxError::Tool(format!("Basalt's speed test could not start ({e})")))?;
    let mut out = child.stdout.take().map(|s| BufReader::new(s).lines());
    let mut err = child.stderr.take().map(|s| BufReader::new(s).lines());
    let mut out_text = String::new();
    let (mut out_done, mut err_done) = (out.is_none(), err.is_none());
    let deadline = tokio::time::sleep(TUNE_RUN_LIMIT);
    tokio::pin!(deadline);
    while !(out_done && err_done) {
        tokio::select! {
            _ = cancel.cancelled() => {
                let _ = child.kill().await;
                return Err(OnyxError::Cancelled);
            }
            _ = &mut deadline => {
                let _ = child.kill().await;
                return Ok(None);
            }
            n = async { out.as_mut().unwrap().next_line().await }, if !out_done => {
                match n {
                    Ok(Some(line)) => { out_text.push_str(&line); out_text.push('\n'); }
                    _ => out_done = true,
                }
            }
            n = async { err.as_mut().unwrap().next_line().await }, if !err_done => {
                match n {
                    Ok(Some(line)) => {
                        let line = line.trim();
                        if !line.is_empty() {
                            progress(Progress::new("autotune", "bench", 0, 0, line));
                        }
                    }
                    _ => err_done = true,
                }
            }
        }
    }
    let status = child.wait().await?;
    Ok(if status.success() { parse_tune_output(&out_text) } else { None })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A real row from Basalt's repository (`docs/community/runs/qwen3.8-flash-next/abf32eb6b9ba.json`).
    const ROW: &str = include_str!("../tests/fixtures/bench-run-abf32eb6b9ba.json");

    fn row() -> Value {
        serde_json::from_str(ROW).unwrap()
    }

    #[test]
    fn the_command_line_is_exactly_what_basalt_allows_with_community() {
        let a = command_args(
            Path::new("/m/q.basalt"),
            "Shy",
            Path::new("/c"),
            Some(Path::new("/b/data/bench")),
        );
        assert_eq!(
            a,
            [
                "--community",
                "--model",
                "/m/q.basalt",
                "--submitter",
                "Shy",
                "--community-dir",
                "/c",
                "--fixtures",
                "/b/data/bench"
            ]
        );
        // Basalt refuses any other option with --community.
        let allowed = [
            "--community",
            "--model",
            "--submitter",
            "--community-dir",
            "--fixtures",
            "--logs",
            "--print-command",
        ];
        assert!(a
            .iter()
            .filter(|x| x.starts_with("--"))
            .all(|x| allowed.contains(&x.as_str())));
        let b = command_args(Path::new("m"), "x", Path::new("c"), None);
        assert!(!b.contains(&"--fixtures".to_string()));
    }

    #[test]
    fn submitter_and_notes_follow_basaltss_limits() {
        assert_eq!(validate_submitter("  Shy ").unwrap(), "Shy");
        assert!(validate_submitter("").is_err());
        assert!(validate_submitter("two words").is_err());
        assert!(validate_submitter(&"a".repeat(41)).is_err());
        assert!(validate_submitter(&"a".repeat(40)).is_ok());
        assert!(validate_submitter("YOUR_NAME").is_err());
        assert!(validate_submitter("bad\u{7}name").is_err());
        assert_eq!(validate_notes("").unwrap(), "");
        assert!(validate_notes(&"n".repeat(200)).is_ok());
        assert!(validate_notes(&"n".repeat(201)).is_err());
        assert!(validate_notes("two\nlines").is_err());
    }

    #[test]
    fn the_run_id_matches_basaltss_own_file_name() {
        assert_eq!(row_id(&row()), "abf32eb6b9ba");
        // Case of the submitter does not matter (ASCII lower case is hashed).
        let mut r = row();
        r["submitter"] = Value::String("HAZELHOF".into());
        assert_eq!(row_id(&r), "abf32eb6b9ba");
        r["quant"] = Value::String("IQ2_XS".into());
        assert_ne!(row_id(&r), "abf32eb6b9ba");
    }

    #[test]
    fn the_entry_file_is_in_basaltss_house_format() {
        // Without notes the file is byte for byte the file Basalt wrote.
        assert_eq!(entry_file_contents(&row(), ""), ROW);
        // Scrambled key order is put back in order; notes go last.
        let mut scrambled = serde_json::Map::new();
        let r = row();
        for k in ["decode_tps", "gpus", "model", "submitter"] {
            scrambled.insert(k.into(), r[k].clone());
        }
        for (k, v) in r.as_object().unwrap() {
            scrambled.entry(k.clone()).or_insert(v.clone());
        }
        assert_eq!(entry_file_contents(&Value::Object(scrambled), ""), ROW);
        let with = entry_file_contents(&row(), "Stock clocks, \"quiet\" fans");
        assert!(
            with.ends_with(
                "  \"decode_tps\": 286.1,\n  \"notes\": \"Stock clocks, \\\"quiet\\\" fans\"\n}\n"
            ),
            "{with}"
        );
        // The note can be removed again.
        let parsed: Value = serde_json::from_str(&with).unwrap();
        assert_eq!(entry_file_contents(&parsed, ""), ROW);
    }

    #[test]
    fn the_share_link_targets_basaltss_runs_folder_with_the_file_filled_in() {
        let entry = entry_from_row(row(), "abf32eb6b9ba").unwrap();
        assert_eq!(entry.decode_tps, 286.1);
        let share = build_share(&entry, "Hi & bye").unwrap();
        assert_eq!(share.file_name, "abf32eb6b9ba.json");
        assert_eq!(
            share.path,
            "docs/community/runs/qwen3.8-flash-next/abf32eb6b9ba.json"
        );
        assert!(share.new_file_url.starts_with(
            "https://github.com/jesdga95/basalt/new/main/docs/community/runs/qwen3.8-flash-next?filename=abf32eb6b9ba.json&value=%7B%0A%20%20%22submitter%22%3A"
        ));
        assert!(share.new_file_url.contains("Hi%20%26%20bye"));
        assert!(!share.new_file_url.contains(' ') && !share.new_file_url.contains('\n'));
        assert!(share.contents.contains("\"notes\": \"Hi & bye\""));
        // A model name that could climb out of the folder is refused.
        let mut bad = entry.clone();
        bad.model = "../x".into();
        assert!(build_share(&bad, "").is_err());
        assert!(build_share(&entry, &"n".repeat(201)).is_err());
    }

    #[test]
    fn the_share_link_encodes_the_folder_and_file_name() {
        let mut entry = entry_from_row(row(), "abf32eb6b9ba").unwrap();
        entry.model = "My Model 100%&x".into();
        let share = build_share(&entry, "").unwrap();
        assert!(
            share
                .new_file_url
                .contains("/runs/my%20model%20100%25%26x?filename=abf32eb6b9ba.json&value="),
            "{}",
            share.new_file_url
        );
        // Only the real separators remain unencoded in the part before the contents.
        let before_value = share.new_file_url.split("&value=").next().unwrap();
        assert_eq!(before_value.matches('&').count(), 0, "{before_value}");
        assert!(!before_value.contains(' '));
    }

    #[test]
    fn a_name_starting_with_a_dash_is_refused() {
        assert!(validate_submitter("-rf").is_err());
        assert!(validate_submitter("--help").is_err());
        assert!(validate_submitter("my-name").is_ok());
    }

    #[test]
    fn an_old_result_is_not_offered_as_the_new_one() {
        let comm = tempfile::tempdir().unwrap();
        let d = comm.path().join("runs/qwen3.8-flash-next");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("abf32eb6b9ba.json"), ROW).unwrap();
        // A run that started after the file was written does not see it.
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
        assert!(read_written_row(comm.path(), later).is_err());
        // A run that started before the file was written does.
        let earlier = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
        assert!(read_written_row(comm.path(), earlier).is_ok());
    }

    #[test]
    fn an_incomplete_row_is_not_shareable() {
        assert!(entry_from_row(serde_json::json!({"model": "x"}), "abc").is_err());
    }

    #[test]
    fn refusal_shows_basaltss_own_words() {
        let err = "loading 12%\nloading 80%\nrefused: 3 experts would be read from the SSD; free more RAM or use a smaller model\n";
        let m = refusal_text("| table |", err);
        assert!(m.contains("experts would be read from the SSD"), "{m}");
        assert_eq!(refusal_text("", ""), "Basalt stopped without saying why.");
    }

    #[cfg(unix)]
    mod run {
        use super::*;
        use std::os::unix::fs::PermissionsExt;

        fn fake_bench(dir: &Path, script: &str) {
            let bin = dir.join("bin");
            std::fs::create_dir_all(&bin).unwrap();
            let exe = bin.join(bench_exe());
            std::fs::write(&exe, format!("#!/bin/sh\n{script}\n")).unwrap();
            std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        }

        #[tokio::test]
        async fn a_good_run_reads_the_row_basalt_wrote_and_passes_the_documented_flags() {
            let dir = tempfile::tempdir().unwrap();
            let comm = tempfile::tempdir().unwrap();
            // The fake checks the exact flags, then writes the fixture row where Basalt would.
            fake_bench(
                dir.path(),
                &format!(
                    "[ \"$1\" = --community ] && [ \"$2\" = --model ] && [ \"$4\" = --submitter ] && [ \"$5\" = Hazelhof ] && [ \"$6\" = --community-dir ] || {{ echo wrong flags >&2; exit 2; }}\n\
                     echo 'loading engine 40%' >&2\n\
                     mkdir -p \"$7/runs/qwen3.8-flash-next\"\n\
                     cat > \"$7/runs/qwen3.8-flash-next/abf32eb6b9ba.json\" <<'EOF'\n{ROW}EOF\n\
                     echo '| table |'"
                ),
            );
            let seen = std::sync::Mutex::new(Vec::new());
            let progress = |p: Progress| seen.lock().unwrap().push(p.message);
            let out = run_bench(
                dir.path(),
                Path::new("/m/q.basalt"),
                "Hazelhof",
                comm.path(),
                &[],
                &progress,
                &CancellationToken::new(),
            )
            .await
            .unwrap();
            match out {
                BenchOutcome::Done { entry } => {
                    assert_eq!(entry.id, "abf32eb6b9ba");
                    assert_eq!(entry.decode_tps, 286.1);
                }
                other => panic!("{other:?}"),
            }
            assert!(seen
                .lock()
                .unwrap()
                .iter()
                .any(|m| m.contains("loading engine 40%")));
        }

        #[tokio::test]
        async fn a_refusal_comes_back_with_basaltss_own_text() {
            let dir = tempfile::tempdir().unwrap();
            let comm = tempfile::tempdir().unwrap();
            fake_bench(
                dir.path(),
                "echo 'community run refused: experts would be read from the SSD (not enough free RAM)' >&2\nexit 1",
            );
            let out = run_bench(
                dir.path(),
                Path::new("/m/q.basalt"),
                "Shy",
                comm.path(),
                &[],
                &|_| {},
                &CancellationToken::new(),
            )
            .await
            .unwrap();
            match out {
                BenchOutcome::Refused { message } => {
                    assert!(message.contains("read from the SSD"), "{message}")
                }
                other => panic!("{other:?}"),
            }
            // A bad name never reaches Basalt.
            let e = run_bench(
                dir.path(),
                Path::new("m"),
                "two words",
                comm.path(),
                &[],
                &|_| {},
                &CancellationToken::new(),
            )
            .await;
            assert!(e.is_err());
        }

        #[tokio::test]
        async fn cancelling_stops_the_bench() {
            let dir = tempfile::tempdir().unwrap();
            let comm = tempfile::tempdir().unwrap();
            fake_bench(dir.path(), "sleep 30");
            let cancel = CancellationToken::new();
            let c2 = cancel.clone();
            tokio::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                c2.cancel();
            });
            let r = run_bench(
                dir.path(),
                Path::new("m"),
                "Shy",
                comm.path(),
                &[],
                &|_| {},
                &cancel,
            )
            .await;
            assert!(matches!(r, Err(OnyxError::Cancelled)));
        }
    }
}
