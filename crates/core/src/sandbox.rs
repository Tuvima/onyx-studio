//! Running Python for the AI (P42). The code itself runs in the screens (Pyodide, Python compiled to
//! WebAssembly, inside an isolated web worker: no network, no files except an in-memory copy). This module is
//! the PC's side of that: it asks the screen that approved the card to run the code, waits (with its own time
//! limit so a closed screen can't hang the reply), checks and shortens what comes back, and hands the files of
//! the folder the person picked for that chat to the sandbox, read-only.
//!
//! Safety rules:
//! 1. The code never runs here, only on the screen of the person who pressed "Allow once".
//! 2. A folder is only ever read by the sandbox for a call that is waiting for its result, never written to.
//! 3. Everything that comes back is capped again here (text 16 KB, pictures, count), whatever the screen says.

use crate::error::{OnyxError, Result};
use crate::tools::{ToolAttachment, ToolOutput};
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Wall-clock limit for the code itself (the worker is stopped after this).
pub const RUN_SECONDS: u64 = 30;
/// How long the PC waits for the screen in all: copying the folder in, starting Python (up to 90 s the first
/// time), the code (30 s) and sending back the result. A closed or frozen screen ends the call after this.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(150);
/// The most text of output handed to the AI.
pub const MAX_OUTPUT_BYTES: usize = 16 * 1024;
/// The most the picked folder may hold in all (what is copied into the sandbox).
pub const MAX_FOLDER_BYTES: u64 = 50 * 1024 * 1024;
const MAX_FOLDER_FILES: usize = 500;
const MAX_FOLDER_DEPTH: usize = 4;
/// The most pictures handed back to the AI from one run.
pub const MAX_IMAGES: usize = 4;
const MAX_IMAGE_BYTES: usize = 5 * 1024 * 1024;
/// The packages the sandbox bundles (kept equal to `PYTHON_PACKAGES` in `src/lib/sandbox/limits.ts`).
pub const PACKAGES: &[&str] = &["numpy", "pandas", "matplotlib"];

/// What the screen is asked to run (`onyx://sandbox-run`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxRequest {
    pub chat_id: String,
    pub call_id: String,
    pub code: String,
    /// True when the person picked a folder for this chat (the screen then asks for its files).
    pub has_folder: bool,
    /// SHA-256 (hex) of the secret the screen that pressed "Allow once" sent with its answer. Every screen gets
    /// this request; only the one that holds the secret runs the code (the others can't, and don't try).
    pub runner: String,
}

/// One picture the code made (a PNG), as base64.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxImage {
    pub name: String,
    pub data_base64: String,
}

/// What the screen sends back.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SandboxResult {
    pub stdout: String,
    /// Python's own error text (a traceback) and anything written to stderr.
    pub stderr: String,
    /// Set when the code could not run at all or was stopped (timeout, memory, Python missing).
    pub error: Option<String>,
    pub images: Vec<SandboxImage>,
    /// Names of the files the code wrote for the person to download (they stay on the screen).
    pub output_files: Vec<String>,
}

/// A file of the picked folder, copied into the sandbox's memory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxFile {
    /// Path inside the folder, with `/` between parts.
    pub path: String,
    pub data_base64: String,
}

/// What the picked folder holds (shown on the card).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxFolderInfo {
    pub name: String,
    pub files: usize,
    pub bytes: u64,
}

/// A run waiting for its result: the approving screen's secret, and where the result goes.
type Waiting = HashMap<(String, String), (String, tokio::sync::oneshot::Sender<SandboxResult>)>;
type Asker = Arc<dyn Fn(SandboxRequest) + Send + Sync>;

/// The PC's side of the Python sandbox.
#[derive(Default)]
pub struct SandboxHost {
    asker: Mutex<Option<Asker>>,
    waiting: Mutex<Waiting>,
    folders: Mutex<HashMap<String, PathBuf>>,
}

impl SandboxHost {
    /// Says how a request reaches the screens (the app sends an event). Until set, Python is "not available here".
    pub fn set_asker(&self, f: Asker) {
        *self.asker.lock().unwrap() = Some(f);
    }

    /// Asks the screen that allowed the card (`runner`, its secret) to run `code` and waits for the answer (at
    /// most `limit`).
    pub async fn run(
        &self,
        chat_id: &str,
        call_id: &str,
        code: &str,
        runner: &str,
        limit: Duration,
    ) -> std::result::Result<ToolOutput, String> {
        let Some(asker) = self.asker.lock().unwrap().clone() else {
            return Err("Running Python isn't available in this copy of Onyx Studio.".into());
        };
        let key = (chat_id.to_string(), call_id.to_string());
        let (tx, rx) = tokio::sync::oneshot::channel();
        {
            let mut w = self.waiting.lock().unwrap();
            if w.contains_key(&key) {
                return Err("That call is already running.".into());
            }
            w.insert(key.clone(), (runner.to_string(), tx));
        }
        // Whatever happens (answer, timeout, the reply stopped), nothing stays registered.
        struct Cleanup<'a>(&'a SandboxHost, (String, String));
        impl Drop for Cleanup<'_> {
            fn drop(&mut self) {
                self.0.waiting.lock().unwrap().remove(&self.1);
            }
        }
        let _cleanup = Cleanup(self, key);
        let has_folder = self.folders.lock().unwrap().contains_key(chat_id);
        asker(SandboxRequest {
            chat_id: chat_id.into(),
            call_id: call_id.into(),
            code: code.into(),
            has_folder,
            runner: runner_id(runner),
        });
        match tokio::time::timeout(limit, rx).await {
            Ok(Ok(result)) => to_output(result),
            Ok(Err(_)) => Err("The Python run was cancelled.".into()),
            Err(_) => Err(format!(
                "The screen didn't send back a result within {} seconds, so the code was given up on. \
                 Keep the chat open while Python runs.",
                limit.as_secs()
            )),
        }
    }

    /// The result from the screen that allowed the call (`runner`, its secret). Anything else is refused and
    /// changes nothing: a result for a call that isn't waiting, or from any other screen or device.
    pub fn complete(&self, chat_id: &str, call_id: &str, runner: &str, result: SandboxResult) -> Result<()> {
        let mut w = self.waiting.lock().unwrap();
        let key = (chat_id.to_string(), call_id.to_string());
        match w.get(&key) {
            Some((secret, _)) if same_secret(secret, runner) => {
                if let Some((_, tx)) = w.remove(&key) {
                    let _ = tx.send(result);
                }
                Ok(())
            }
            _ => Err(OnyxError::NotFound(
                "No Python run is waiting for that result.".into(),
            )),
        }
    }

    /// True while a run is waiting for its result.
    pub fn is_waiting(&self, chat_id: &str, call_id: &str) -> bool {
        self.waiting
            .lock()
            .unwrap()
            .contains_key(&(chat_id.to_string(), call_id.to_string()))
    }

    /// Chooses (or with `None`, clears) the folder Python may read in this chat. The folder is checked now.
    pub fn set_folder(&self, chat_id: &str, path: Option<&str>) -> Result<Option<SandboxFolderInfo>> {
        let Some(p) = path.map(str::trim).filter(|p| !p.is_empty()) else {
            self.folders.lock().unwrap().remove(chat_id);
            return Ok(None);
        };
        let canon = std::fs::canonicalize(p).map_err(|_| {
            OnyxError::Invalid(format!("Onyx Studio can't find the folder {p}. Check it still exists."))
        })?;
        if !canon.is_dir() {
            return Err(OnyxError::Invalid(format!("{p} is a file, not a folder.")));
        }
        let info = folder_info(&canon)?;
        self.folders.lock().unwrap().insert(chat_id.to_string(), canon);
        Ok(Some(info))
    }

    /// The folder chosen for this chat, if any.
    pub fn folder(&self, chat_id: &str) -> Result<Option<SandboxFolderInfo>> {
        let p = self.folders.lock().unwrap().get(chat_id).cloned();
        p.map(|p| folder_info(&p)).transpose()
    }

    /// The files to copy into the sandbox for a call that is waiting, for the screen that allowed it (`runner`,
    /// its secret) and no one else. Read-only on disk, links are not followed.
    pub fn input_files(&self, chat_id: &str, call_id: &str, runner: &str) -> Result<Vec<SandboxFile>> {
        let allowed = self
            .waiting
            .lock()
            .unwrap()
            .get(&(chat_id.to_string(), call_id.to_string()))
            .is_some_and(|(secret, _)| same_secret(secret, runner));
        if !allowed {
            return Err(OnyxError::NotFound(
                "No Python run is waiting for files.".into(),
            ));
        }
        let Some(root) = self.folders.lock().unwrap().get(chat_id).cloned() else {
            return Ok(Vec::new());
        };
        let found = scan(&root)?;
        let engine = base64::engine::general_purpose::STANDARD;
        let mut budget = MAX_FOLDER_BYTES;
        found
            .into_iter()
            .map(|(rel, abs)| {
                let bytes = read_regular(&abs, &mut budget)?;
                Ok(SandboxFile {
                    path: rel,
                    data_base64: engine.encode(bytes),
                })
            })
            .collect()
    }
}

/// Opens `path` without following a link (a file swapped for a link after the scan is refused), checks the opened
/// handle is a regular file within the size budget, and reads at most that many bytes.
fn read_regular(path: &Path, budget: &mut u64) -> Result<Vec<u8>> {
    use std::io::Read;
    let refused = || OnyxError::Invalid("A file in the folder changed while Python was starting, so it was not shared. Try again.".into());
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_OPEN_REPARSE_POINT: open a link itself instead of what it points to.
        opts.custom_flags(0x0020_0000);
    }
    let file = opts.open(path).map_err(|_| refused())?;
    let meta = file.metadata().map_err(|_| refused())?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(refused());
        }
    }
    if !meta.is_file() || meta.len() > *budget {
        return Err(refused());
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    // One byte past the size we saw, so a file that grew is noticed.
    file.take(meta.len() + 1).read_to_end(&mut bytes).map_err(|_| refused())?;
    if bytes.len() as u64 > meta.len() {
        return Err(refused());
    }
    *budget -= bytes.len() as u64;
    Ok(bytes)
}

fn folder_info(root: &Path) -> Result<SandboxFolderInfo> {
    let files = scan(root)?;
    let mut bytes = 0;
    for (_, abs) in &files {
        bytes += std::fs::metadata(abs).map(|m| m.len()).unwrap_or(0);
    }
    Ok(SandboxFolderInfo {
        name: root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| root.to_string_lossy().into_owned()),
        files: files.len(),
        bytes,
    })
}

const TOO_BIG: &str = "That folder is too big for Python (50 MB or 500 files at most, up to 4 folders deep). Pick a smaller folder.";

/// Regular files under `root` (relative path with `/`, absolute path), refusing a folder over the limits.
/// Links (shortcuts) are skipped, never followed.
fn scan(root: &Path) -> Result<Vec<(String, PathBuf)>> {
    let mut out = Vec::new();
    let mut total = 0u64;
    let mut stack = vec![(root.to_path_buf(), Vec::<String>::new())];
    while let Some((dir, parts)) = stack.pop() {
        let entries = std::fs::read_dir(&dir).map_err(|_| {
            OnyxError::Invalid("That folder couldn't be opened.".into())
        })?;
        for e in entries.flatten() {
            let Ok(meta) = std::fs::symlink_metadata(e.path()) else { continue };
            let name = e.file_name().to_string_lossy().into_owned();
            if meta.file_type().is_symlink() {
                continue;
            }
            let mut next = parts.clone();
            next.push(name);
            if meta.is_dir() {
                if next.len() >= MAX_FOLDER_DEPTH {
                    return Err(OnyxError::Invalid(TOO_BIG.into()));
                }
                stack.push((e.path(), next));
            } else if meta.is_file() {
                total += meta.len();
                if total > MAX_FOLDER_BYTES || out.len() >= MAX_FOLDER_FILES {
                    return Err(OnyxError::Invalid(TOO_BIG.into()));
                }
                out.push((next.join("/"), e.path()));
            }
        }
    }
    out.sort();
    Ok(out)
}

/// What every screen is told about who runs a call: the SHA-256 of the approving screen's secret (hex). The
/// secret itself never leaves the PC again, so a screen that only sees the request can't answer for it.
pub fn runner_id(secret: &str) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(secret.as_bytes()))
}

/// Compares two secrets without stopping at the first difference.
fn same_secret(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Cuts `s` to at most `max` bytes at a character boundary. `Some(original length)` when it was cut.
pub fn truncate_bytes(s: &str, max: usize) -> (String, Option<usize>) {
    if s.len() <= max {
        return (s.to_string(), None);
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    (s[..end].to_string(), Some(s.len()))
}

/// Turns what the screen sent into what the AI is told. A stopped run is an error for the AI.
pub fn to_output(r: SandboxResult) -> std::result::Result<ToolOutput, String> {
    if let Some(why) = r.error.as_deref().map(str::trim).filter(|w| !w.is_empty()) {
        let (why, _) = truncate_bytes(why, 2000);
        return Err(why);
    }
    let mut text = String::new();
    if !r.stdout.is_empty() {
        text.push_str(&r.stdout);
    }
    if !r.stderr.is_empty() {
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str("[errors]\n");
        text.push_str(&r.stderr);
    }
    if text.is_empty() {
        text = "(the code ran and printed nothing)".into();
    }
    let (mut text, cut) = truncate_bytes(&text, MAX_OUTPUT_BYTES);
    if let Some(total) = cut {
        text.push_str(&format!(
            "\n[Output shortened: this is the first {} KB of {} bytes.]",
            MAX_OUTPUT_BYTES / 1024,
            total
        ));
    }
    if !r.output_files.is_empty() {
        text.push_str(&format!(
            "\n[Files the code wrote, offered to the person as downloads: {}]",
            r.output_files
                .iter()
                .take(20)
                .map(|n| crate::chats::safe_name(n))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    let engine = base64::engine::general_purpose::STANDARD;
    let mut images = Vec::new();
    let mut skipped = 0;
    for (i, img) in r.images.iter().enumerate() {
        match engine.decode(&img.data_base64) {
            Ok(bytes) if bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.len() <= MAX_IMAGE_BYTES && images.len() < MAX_IMAGES => {
                let stem = crate::chats::safe_name(&img.name);
                let name = if stem.to_lowercase().ends_with(".png") { stem } else { format!("figure-{}.png", i + 1) };
                images.push(ToolAttachment { name, mime: "image/png".into(), bytes });
            }
            _ => skipped += 1,
        }
    }
    if skipped > 0 {
        text.push_str(&format!("\n[{skipped} picture(s) were not shown: too many or too large.]"));
    }
    let mut iter = images.into_iter();
    Ok(ToolOutput {
        text,
        attachment: iter.next(),
        extra: iter.collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png() -> String {
        let mut b = b"\x89PNG\r\n\x1a\n".to_vec();
        b.extend_from_slice(&[0; 16]);
        base64::engine::general_purpose::STANDARD.encode(b)
    }

    #[test]
    fn output_is_cut_at_16_kb_with_a_note() {
        let r = SandboxResult { stdout: "é".repeat(20_000), ..Default::default() };
        let out = to_output(r).unwrap();
        assert!(out.text.contains("[Output shortened: this is the first 16 KB of 40000 bytes.]"));
        let body = out.text.split("\n[Output shortened").next().unwrap();
        assert!(body.len() <= MAX_OUTPUT_BYTES);
    }

    #[test]
    fn short_output_is_not_marked_and_errors_are_labelled() {
        let out = to_output(SandboxResult { stdout: "hi\n".into(), stderr: "Traceback".into(), ..Default::default() }).unwrap();
        assert_eq!(out.text, "hi\n[errors]\nTraceback");
    }

    #[test]
    fn a_stopped_run_is_an_error_for_the_ai() {
        let e = to_output(SandboxResult { error: Some("Stopped after 30 seconds.".into()), ..Default::default() }).unwrap_err();
        assert_eq!(e, "Stopped after 30 seconds.");
    }

    #[test]
    fn only_real_pngs_within_limits_get_through() {
        let good = SandboxImage { name: "a.png".into(), data_base64: png() };
        let fake = SandboxImage { name: "b.png".into(), data_base64: base64::engine::general_purpose::STANDARD.encode(b"<script>") };
        let many: Vec<_> = std::iter::repeat_n(good.clone(), 6).chain([fake]).collect();
        let out = to_output(SandboxResult { images: many, ..Default::default() }).unwrap();
        assert!(out.attachment.is_some());
        assert_eq!(out.extra.len(), MAX_IMAGES - 1);
        assert!(out.text.contains("3 picture(s) were not shown"));
    }

    #[test]
    fn a_folder_is_read_without_following_links_and_refused_when_too_big() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("sub")).unwrap();
        std::fs::write(d.path().join("a.csv"), "x,y\n1,2\n").unwrap();
        std::fs::write(d.path().join("sub").join("b.txt"), "b").unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.txt"), "no").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(outside.path(), d.path().join("link")).unwrap();
        let files = scan(d.path()).unwrap();
        let names: Vec<_> = files.iter().map(|f| f.0.as_str()).collect();
        assert_eq!(names, ["a.csv", "sub/b.txt"]);
        // Too many files.
        for i in 0..MAX_FOLDER_FILES {
            std::fs::write(d.path().join(format!("f{i}")), "").unwrap();
        }
        assert!(scan(d.path()).is_err());
    }

    #[test]
    fn a_regular_file_is_read_and_counted_against_the_budget() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.txt"), "hello").unwrap();
        let mut budget = 10;
        assert_eq!(read_regular(&d.path().join("a.txt"), &mut budget).unwrap(), b"hello");
        assert_eq!(budget, 5);
        // Over what is left: refused.
        std::fs::write(d.path().join("b.txt"), "too long").unwrap();
        assert!(read_regular(&d.path().join("b.txt"), &mut budget).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_file_swapped_for_a_link_after_the_scan_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.txt"), "secret").unwrap();
        std::fs::write(d.path().join("a.csv"), "1,2").unwrap();
        let files = scan(d.path()).unwrap();
        assert_eq!(files.len(), 1);
        // After the scan, the file becomes a link to something outside the folder.
        std::fs::remove_file(&files[0].1).unwrap();
        std::os::unix::fs::symlink(outside.path().join("secret.txt"), &files[0].1).unwrap();
        let mut budget = MAX_FOLDER_BYTES;
        assert!(read_regular(&files[0].1, &mut budget).is_err());
        // And a folder swapped for a link is not a regular file either.
        let dir_link = d.path().join("dl");
        std::os::unix::fs::symlink(outside.path(), &dir_link).unwrap();
        assert!(read_regular(&dir_link, &mut budget).is_err());
    }

    #[test]
    fn a_folder_over_50_mb_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let f = std::fs::File::create(d.path().join("big.bin")).unwrap();
        f.set_len(MAX_FOLDER_BYTES + 1).unwrap();
        assert!(scan(d.path()).is_err());
    }

    const SECRET: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const OTHER: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

    #[tokio::test]
    async fn a_run_waits_for_its_result_and_nothing_else_can_answer() {
        let host = Arc::new(SandboxHost::default());
        let h = host.clone();
        host.set_asker(Arc::new(move |req| {
            // Every screen sees who runs it, never the secret itself.
            assert_eq!(req.runner, runner_id(SECRET));
            assert!(!req.runner.contains(SECRET));
            let h = h.clone();
            tokio::spawn(async move {
                // Another screen or device can't answer for the one that allowed it, nor read its folder.
                assert!(h.complete(&req.chat_id, &req.call_id, OTHER, SandboxResult { stdout: "forged".into(), ..Default::default() }).is_err());
                assert!(h.complete(&req.chat_id, &req.call_id, &req.runner, SandboxResult::default()).is_err());
                assert!(h.input_files(&req.chat_id, &req.call_id, OTHER).is_err());
                h.complete(&req.chat_id, &req.call_id, SECRET, SandboxResult { stdout: "42".into(), ..Default::default() }).unwrap();
            });
        }));
        let out = host.run("c", "k", "print(42)", SECRET, Duration::from_secs(5)).await.unwrap();
        assert_eq!(out.text, "42");
        // Already answered: a second answer, or one for a call that never ran, is refused.
        assert!(host.complete("c", "k", SECRET, SandboxResult::default()).is_err());
        assert!(host.complete("c", "other", SECRET, SandboxResult::default()).is_err());
        assert!(host.input_files("c", "k", SECRET).is_err());
    }

    #[tokio::test]
    async fn a_closed_screen_cannot_hang_the_reply() {
        let host = SandboxHost::default();
        host.set_asker(Arc::new(|_| {}));
        let e = host.run("c", "k", "while True: pass", SECRET, Duration::from_millis(50)).await.unwrap_err();
        assert!(e.contains("didn't send back a result"));
        assert!(!host.is_waiting("c", "k"));
    }

    #[test]
    fn the_pc_waits_longer_than_the_screen_may_take() {
        // Starting Python (90 s on the screen) plus the code (30 s) must fit, with room to send the result.
        assert!(REQUEST_TIMEOUT >= Duration::from_secs(90 + RUN_SECONDS + 20));
    }

    #[tokio::test]
    async fn without_a_screen_to_run_it_python_is_not_available() {
        let host = SandboxHost::default();
        assert!(host.run("c", "k", "1", SECRET, Duration::from_secs(1)).await.is_err());
    }

    #[tokio::test]
    async fn files_are_handed_over_only_while_a_run_waits() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.txt"), "hello").unwrap();
        let host = Arc::new(SandboxHost::default());
        let info = host.set_folder("c", Some(d.path().to_str().unwrap())).unwrap().unwrap();
        assert_eq!((info.files, info.bytes), (1, 5));
        let h = host.clone();
        host.set_asker(Arc::new(move |req| {
            assert!(req.has_folder);
            let files = h.input_files(&req.chat_id, &req.call_id, SECRET).unwrap();
            assert_eq!(files.len(), 1);
            assert_eq!(files[0].path, "a.txt");
            h.complete(&req.chat_id, &req.call_id, SECRET, SandboxResult::default()).unwrap();
        }));
        host.run("c", "k", "x", SECRET, Duration::from_secs(5)).await.unwrap();
        assert!(host.input_files("c", "k", SECRET).is_err());
        assert!(host.set_folder("c", None).unwrap().is_none());
        assert!(host.folder("c").unwrap().is_none());
    }
}
