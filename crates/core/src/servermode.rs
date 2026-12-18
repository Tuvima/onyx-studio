//! Server mode: Onyx Studio running as a host with no window (`onyx-studio --server`).
//!
//! The pieces that don't need Tauri live here so they can be tested: the one-host-at-a-time lock, the command-line
//! words, the log file and the text `--server --pair` prints (the 6-digit code, the fingerprint and a QR code
//! drawn with text characters). The code, its QR and the fingerprint are printed to the terminal once, and never
//! written to the log.

use crate::error::{OnyxError, Result};
use crate::remote::PairingInfo;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

/// What was asked on the command line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ServerArgs {
    /// `--server`: run the host with no window.
    pub server: bool,
    /// `--pair`: print a pairing code, the fingerprint and a QR code once.
    pub pair: bool,
}

impl ServerArgs {
    /// Reads `--server` and `--pair` from the program's arguments (the first one, the program name, is skipped).
    pub fn parse(args: &[String]) -> ServerArgs {
        let has = |w: &str| args.iter().skip(1).any(|a| a == w);
        ServerArgs {
            server: has("--server"),
            pair: has("--server") && has("--pair"),
        }
    }
}

/// What `--server` says on Linux when there is no screen to start the window toolkit on (accepted for 0.6:
/// server mode still needs a desktop session or a virtual display).
pub const NO_DISPLAY: &str = "Server mode on Linux still needs a desktop session or a virtual display, and this computer has neither right now (DISPLAY and WAYLAND_DISPLAY are empty). Sign in to the desktop first, or start it inside a virtual display, for example: xvfb-run onyx-studio --server";

/// Linux: `Some(NO_DISPLAY)` when there is no display to start on. `var` reads an environment variable and
/// `exists` checks a path (passed in so this can be tested).
pub fn display_problem(
    var: &dyn Fn(&str) -> Option<std::ffi::OsString>,
    exists: &dyn Fn(&Path) -> bool,
) -> Option<&'static str> {
    let set = |k: &str| var(k).is_some_and(|v| !v.is_empty());
    if set("DISPLAY") || set("WAYLAND_DISPLAY") {
        return None;
    }
    // Wayland's default socket also counts when WAYLAND_DISPLAY isn't set.
    let default_wayland = var("XDG_RUNTIME_DIR")
        .filter(|d| !d.is_empty())
        .is_some_and(|d| exists(&Path::new(&d).join("wayland-0")));
    if default_wayland {
        None
    } else {
        Some(NO_DISPLAY)
    }
}

/// Where the lock file is: one host per data folder.
pub fn lock_path(app: &Path) -> PathBuf {
    app.join("config").join("host.lock")
}

/// Held for as long as this program is the host for the data folder. The operating system lets go of it when the
/// program ends, however it ends, so a crash never leaves a stale lock behind.
#[derive(Debug)]
pub struct InstanceLock {
    _file: File,
}

/// The plain message when the data folder can't be found.
pub const NO_DATA_FOLDER: &str =
    "Onyx Studio couldn't find its data folder, so it didn't start. Open Onyx Studio normally once, then try again.";

/// The plain message for a second host.
pub const ALREADY_RUNNING: &str =
    "Onyx Studio is already running on this PC (as the app or in server mode), so a second host can't start.";

impl InstanceLock {
    /// Takes the lock, or fails with a plain message when another host holds it.
    pub fn acquire(app: &Path) -> Result<InstanceLock> {
        // Never a relative path: it would put the lock in whatever folder the program happened to start in, and
        // two hosts for the same data could then both run.
        if !app.is_absolute() {
            return Err(OnyxError::Server(NO_DATA_FOLDER.into()));
        }
        let path = lock_path(app);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)?;
        match file.try_lock() {
            Ok(()) => {
                let mut f = &file;
                let _ = f.set_len_and_write(std::process::id());
                Ok(InstanceLock { _file: file })
            }
            Err(std::fs::TryLockError::WouldBlock) => {
                Err(OnyxError::Server(ALREADY_RUNNING.into()))
            }
            Err(std::fs::TryLockError::Error(e)) => Err(e.into()),
        }
    }
}

trait WritePid {
    fn set_len_and_write(&mut self, pid: u32) -> std::io::Result<()>;
}

impl WritePid for &File {
    fn set_len_and_write(&mut self, pid: u32) -> std::io::Result<()> {
        self.set_len(0)?;
        write!(self, "{pid}")
    }
}

/// The server-mode log file, in the data folder (`logs/server.log`).
pub fn log_path(app: &Path) -> PathBuf {
    app.join("logs").join("server.log")
}

/// Appends one line (with the time) to the server log. Callers pass plain events only: never keys, tokens or
/// pairing codes.
pub fn log_line(app: &Path, line: &str) {
    let path = log_path(app);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    // Keep the file from growing for ever: past 2 MB the old log is kept as server.log.1.
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 2_000_000) {
        let _ = std::fs::rename(&path, path.with_extension("log.1"));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let _ = writeln!(
            f,
            "{} {}",
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
            line
        );
    }
}

/// A QR code drawn with text blocks, for a terminal.
pub fn qr_text(text: &str) -> Result<String> {
    use qrcode::render::unicode::Dense1x2;
    let code = qrcode::QrCode::new(text.as_bytes())
        .map_err(|e| OnyxError::Invalid(format!("Couldn't make the pairing code picture: {e}")))?;
    Ok(code
        .render::<Dense1x2>()
        .dark_color(Dense1x2::Light)
        .light_color(Dense1x2::Dark)
        .quiet_zone(true)
        .build())
}

/// Starts the host the way server mode does, with no window: makes the sharing key, listens on `port`, turns
/// sharing on, logs it, and (with `--pair`) hands the pairing text to `out`, once. Nothing here needs a screen.
pub async fn start_hosting(
    app: &Path,
    host: &crate::remote::RemoteHost,
    args: ServerArgs,
    port: u16,
    secrets: &dyn crate::secrets::SecretStore,
    out: &(dyn Fn(&str) + Send + Sync),
) -> Result<()> {
    crate::remote::ensure_basalt_key(secrets)?;
    let addr = host.start(port).await?;
    crate::remote::save_sharing(app, true)?;
    log_line(
        app,
        &format!(
            "Server mode started: sharing on port {} ({} paired devices)",
            addr.port(),
            host.device_count()
        ),
    );
    if args.pair {
        let info = host.start_pairing()?;
        // Shown once, to the terminal only. The code and the QR code never go in the log.
        out(&render_pairing(&info));
        log_line(app, "A pairing code was shown in the terminal");
    }
    Ok(())
}

/// Splits the fingerprint into groups of four to compare by eye.
pub fn group_fingerprint(fp: &str) -> String {
    fp.as_bytes()
        .chunks(4)
        .map(|c| String::from_utf8_lossy(c).to_uppercase())
        .collect::<Vec<_>>()
        .join(" ")
}

/// What `onyx-studio --server --pair` and `onyx pair` print: the code, how long it works, the fingerprint and
/// the QR code (when this PC knows its address on the network).
pub fn render_pairing(info: &PairingInfo) -> String {
    let mut out = String::new();
    out.push_str("Pair a new device with this PC\n\n");
    out.push_str(&format!("  Code:         {}\n", info.code));
    out.push_str(&format!(
        "  Works for:    {} minutes, once\n",
        (info.expires_in_secs / 60).max(1)
    ));
    out.push_str(&format!(
        "  Fingerprint:  {}\n\n",
        group_fingerprint(&info.fingerprint)
    ));
    out.push_str("On the new device, choose Connect to a PC and type the 6 digits. Check that the\nfingerprint it shows matches the one above before you continue.\n");
    match info.uri.as_deref().map(qr_text) {
        Some(Ok(qr)) => {
            out.push_str("\nOr scan this with Onyx Studio on your phone:\n\n");
            out.push_str(&qr);
            out.push('\n');
        }
        _ => out.push_str("\n(No QR code: this PC doesn't know its address on the network. The code above still works.)\n"),
    }
    out.push_str("\nThis is shown once. Run it again for a new code.\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::SecretStore;

    fn args(a: &[&str]) -> Vec<String> {
        std::iter::once("onyx-studio")
            .chain(a.iter().copied())
            .map(String::from)
            .collect()
    }

    #[test]
    fn the_lock_refuses_a_data_folder_it_cant_name_instead_of_using_a_relative_path() {
        for bad in ["", "config", "./data"] {
            let e = InstanceLock::acquire(Path::new(bad)).unwrap_err();
            assert_eq!(e.to_string(), NO_DATA_FOLDER, "{bad:?}");
        }
        assert!(
            !Path::new("config").join("host.lock").exists(),
            "nothing written to the working folder"
        );
        let dir = tempfile::tempdir().unwrap();
        assert!(InstanceLock::acquire(dir.path()).is_ok());
    }

    #[test]
    fn reads_the_server_words() {
        assert_eq!(ServerArgs::parse(&args(&[])), ServerArgs::default());
        assert_eq!(
            ServerArgs::parse(&args(&["--server"])),
            ServerArgs {
                server: true,
                pair: false
            }
        );
        assert_eq!(
            ServerArgs::parse(&args(&["--server", "--pair"])),
            ServerArgs {
                server: true,
                pair: true
            }
        );
        // --pair alone does nothing (it needs --server), and the program name is never an option
        assert_eq!(ServerArgs::parse(&args(&["--pair"])), ServerArgs::default());
        assert!(!ServerArgs::parse(&["--server".to_string()]).server);
    }

    #[test]
    fn a_second_host_is_refused_until_the_first_ends() {
        let dir = tempfile::tempdir().unwrap();
        let first = InstanceLock::acquire(dir.path()).unwrap();
        let second = InstanceLock::acquire(dir.path()).unwrap_err();
        assert!(second.to_string().contains("already running"), "{second}");
        drop(first);
        assert!(InstanceLock::acquire(dir.path()).is_ok());
        // a different data folder is a different host
        let other = tempfile::tempdir().unwrap();
        let _a = InstanceLock::acquire(dir.path()).unwrap();
        assert!(InstanceLock::acquire(other.path()).is_ok());
    }

    fn info(uri: Option<&str>) -> PairingInfo {
        PairingInfo {
            code: "482913".into(),
            expires_in_secs: 300,
            fingerprint: "ab12cd34ef56ab12cd34ef56ab12cd34ef56ab12cd34ef56ab12cd34ef56ab12".into(),
            uri: uri.map(String::from),
            qr_svg: None,
        }
    }

    #[test]
    fn pairing_text_shows_the_code_fingerprint_and_a_qr() {
        let uri = crate::pairqr::pairing_uri(
            "192.168.1.20",
            47600,
            "ab12cd34ef56ab12cd34ef56ab12cd34ef56ab12cd34ef56ab12cd34ef56ab12",
            "482913",
        );
        let text = render_pairing(&info(Some(&uri)));
        assert!(text.contains("482913"));
        assert!(text.contains("AB12 CD34 EF56 AB12"));
        assert!(text.contains("5 minutes"));
        assert!(
            text.contains('█') || text.contains('▀') || text.contains('▄'),
            "a drawn QR code"
        );
        let no_qr = render_pairing(&info(None));
        assert!(no_qr.contains("482913") && no_qr.contains("No QR code"));
    }

    struct Quiet;
    #[async_trait::async_trait]
    impl crate::remote::Dispatcher for Quiet {
        async fn call(
            &self,
            _c: &str,
            _a: serde_json::Value,
        ) -> std::result::Result<serde_json::Value, crate::error::ApiError> {
            Ok(serde_json::Value::Null)
        }
    }

    #[tokio::test]
    async fn server_mode_hosts_without_a_window_and_prints_the_pairing_once() {
        use std::sync::{Arc, Mutex};
        let dir = tempfile::tempdir().unwrap();
        let host = crate::remote::RemoteHost::new(
            dir.path(),
            Arc::new(Quiet),
            crate::remote::EventBus::default(),
            Arc::new(|| true),
        )
        .unwrap();
        let store = crate::secrets::MemoryStore::default();
        let printed = Mutex::new(Vec::<String>::new());
        let out = |t: &str| printed.lock().unwrap().push(t.to_string());
        start_hosting(
            dir.path(),
            &host,
            ServerArgs {
                server: true,
                pair: true,
            },
            0,
            &store,
            &out,
        )
        .await
        .unwrap();
        // listening, sharing saved on, the sharing key made
        assert!(host.address().is_some());
        assert!(crate::remote::get_sharing(dir.path()).unwrap());
        assert!(store.get(crate::chats::BASALT_KEY_ACCOUNT).is_some());
        // the code, fingerprint and QR were printed once ...
        let printed = printed.lock().unwrap().clone();
        assert_eq!(printed.len(), 1);
        assert!(printed[0].contains(&group_fingerprint(&host.fingerprint())));
        let code: String = printed[0]
            .lines()
            .find_map(|l| l.trim().strip_prefix("Code:"))
            .map(|c| c.trim().to_string())
            .unwrap();
        assert_eq!(code.len(), 6);
        // ... and none of it is in the log or the key in the output
        let log = std::fs::read_to_string(log_path(dir.path())).unwrap();
        assert!(log.contains("Server mode started"));
        assert!(!log.contains(&code) && !log.contains(&host.fingerprint()));
        assert!(!printed[0].contains(&store.get(crate::chats::BASALT_KEY_ACCOUNT).unwrap()));
        // the host really is a second-host-proof: its lock refuses another
        let _lock = InstanceLock::acquire(dir.path()).unwrap();
        assert!(InstanceLock::acquire(dir.path()).is_err());
        host.stop();
    }

    #[tokio::test]
    async fn without_pair_nothing_is_printed() {
        use std::sync::{Arc, Mutex};
        let dir = tempfile::tempdir().unwrap();
        let host = crate::remote::RemoteHost::new(
            dir.path(),
            Arc::new(Quiet),
            crate::remote::EventBus::default(),
            Arc::new(|| true),
        )
        .unwrap();
        let printed = Mutex::new(0usize);
        let out = |_: &str| *printed.lock().unwrap() += 1;
        start_hosting(
            dir.path(),
            &host,
            ServerArgs {
                server: true,
                pair: false,
            },
            0,
            &crate::secrets::MemoryStore::default(),
            &out,
        )
        .await
        .unwrap();
        assert_eq!(*printed.lock().unwrap(), 0);
        host.stop();
    }

    #[test]
    fn without_a_display_linux_server_mode_says_so_plainly() {
        use std::collections::HashMap;
        use std::ffi::OsString;
        let check = |vars: &[(&str, &str)], socket: bool| {
            let vars: HashMap<String, OsString> = vars
                .iter()
                .map(|(k, v)| (k.to_string(), OsString::from(v)))
                .collect();
            display_problem(&|k| vars.get(k).cloned(), &|p| {
                socket && p.ends_with("wayland-0")
            })
        };
        assert_eq!(check(&[], false), Some(NO_DISPLAY));
        assert_eq!(check(&[("DISPLAY", "")], false), Some(NO_DISPLAY));
        assert_eq!(check(&[("XDG_RUNTIME_DIR", "/run/user/1000")], false), Some(NO_DISPLAY));
        assert_eq!(check(&[("DISPLAY", ":0")], false), None);
        assert_eq!(check(&[("WAYLAND_DISPLAY", "wayland-1")], false), None);
        assert_eq!(check(&[("XDG_RUNTIME_DIR", "/run/user/1000")], true), None);
        assert!(NO_DISPLAY.contains("xvfb-run onyx-studio --server"));
    }

    #[test]
    fn the_log_keeps_to_the_data_folder_and_appends() {
        let dir = tempfile::tempdir().unwrap();
        log_line(dir.path(), "Server mode started");
        log_line(dir.path(), "Sharing on port 47600");
        let text = std::fs::read_to_string(log_path(dir.path())).unwrap();
        assert_eq!(text.lines().count(), 2);
        assert!(text.contains("Server mode started"));
    }
}
