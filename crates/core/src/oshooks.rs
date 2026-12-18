//! Small, per-user (no administrator rights) hooks into the operating system for server mode and the `onyx`
//! command: start at sign-in without a window, and putting `onyx` on the PATH.
//!
//! Everything that decides *what* to write is a plain function so it can be tested; the functions that run
//! `systemctl` or `reg` are thin and only change the current user's own settings.

use crate::error::{OnyxError, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;

/// What a switch in Settings › Advanced shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OsSwitch {
    /// False where this computer can't do it (for example the Mac, or an AppImage).
    pub supported: bool,
    pub enabled: bool,
    /// Plain words about the result or why it isn't available.
    pub note: Option<String>,
}

fn unsupported(note: &str) -> OsSwitch {
    OsSwitch {
        supported: false,
        enabled: false,
        note: Some(note.into()),
    }
}

fn quiet(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // no console window
    }
    cmd
}

fn run(cmd: &mut Command) -> Result<String> {
    let out = quiet(cmd)
        .output()
        .map_err(|e| OnyxError::Invalid(format!("Couldn't run the computer's own tool: {e}")))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(OnyxError::Invalid(format!(
            "The computer's own tool said no: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )))
    }
}

// ---------- start at sign-in without a window ----------

const UNIT_NAME: &str = "onyx-studio.service";
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "OnyxStudioServer";

/// A path made safe to put in a systemd `ExecStart=` line.
pub fn systemd_quote(path: &str) -> Result<String> {
    if path.contains(['\n', '\r', '\0']) {
        return Err(OnyxError::Invalid(
            "That program path can't be used.".into(),
        ));
    }
    let escaped = path
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%")
        .replace('$', "$$");
    Ok(format!("\"{escaped}\""))
}

/// The `systemd --user` unit: starts the host with no window when the person signs in.
pub fn systemd_unit(exe: &str) -> Result<String> {
    Ok(format!(
        "[Unit]\nDescription=Onyx Studio (server mode, no window)\nAfter=network-online.target\n\n[Service]\nExecStart={} --server\nRestart=on-failure\nRestartSec=15\n\n[Install]\nWantedBy=default.target\n",
        systemd_quote(exe)?
    ))
}

/// The line stored in the Windows sign-in list.
pub fn windows_run_command(exe: &str) -> Result<String> {
    if exe.contains(['"', '\n', '\r', '\0']) {
        return Err(OnyxError::Invalid(
            "That program path can't be used.".into(),
        ));
    }
    Ok(format!("\"{exe}\" --server"))
}

fn unit_path() -> Result<PathBuf> {
    directories::BaseDirs::new()
        .map(|d| d.config_dir().join("systemd").join("user").join(UNIT_NAME))
        .ok_or_else(|| OnyxError::Invalid("Couldn't find your settings folder.".into()))
}

/// Whether the host starts at sign-in without a window.
pub fn server_autostart_status() -> OsSwitch {
    if cfg!(windows) {
        let on = run(Command::new("reg").args(["query", RUN_KEY, "/v", RUN_VALUE])).is_ok();
        OsSwitch {
            supported: true,
            enabled: on,
            note: None,
        }
    } else if cfg!(target_os = "linux") {
        OsSwitch {
            supported: true,
            enabled: unit_path().is_ok_and(|p| p.exists()),
            note: None,
        }
    } else {
        unsupported("Hosting without a window is for Windows and Linux PCs.")
    }
}

/// Turns "start at sign-in without a window" on or off for the current user. `exe` is this program.
pub fn set_server_autostart(enabled: bool, exe: &Path) -> Result<OsSwitch> {
    let exe = exe.to_string_lossy();
    if cfg!(windows) {
        if enabled {
            let cmd = windows_run_command(&exe)?;
            run(Command::new("reg").args([
                "add", RUN_KEY, "/v", RUN_VALUE, "/t", "REG_SZ", "/d", &cmd, "/f",
            ]))?;
        } else if server_autostart_status().enabled {
            run(Command::new("reg").args(["delete", RUN_KEY, "/v", RUN_VALUE, "/f"]))?;
        }
    } else if cfg!(target_os = "linux") {
        let path = unit_path()?;
        if enabled {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::write(&path, systemd_unit(&exe)?)?;
            run(Command::new("systemctl").args(["--user", "daemon-reload"]))?;
            run(Command::new("systemctl").args(["--user", "enable", UNIT_NAME]))?;
        } else if path.exists() {
            let _ = run(Command::new("systemctl").args(["--user", "disable", UNIT_NAME]));
            std::fs::remove_file(&path)?;
            let _ = run(Command::new("systemctl").args(["--user", "daemon-reload"]));
        }
    } else {
        return Ok(server_autostart_status());
    }
    Ok(server_autostart_status())
}

// ---------- the `onyx` command on the PATH ----------

/// Where the bundled `onyx` command sits: next to the app's own program.
pub fn bundled_onyx(app_exe: &Path) -> Option<PathBuf> {
    let name = if cfg!(windows) { "onyx.exe" } else { "onyx" };
    let p = app_exe.parent()?.join(name);
    p.is_file().then_some(p)
}

/// `existing` (a PATH value) with `dir` added at the end, or `None` when it is already there.
pub fn path_with(existing: &str, dir: &str) -> Option<String> {
    let sep = ';';
    let same = |a: &str, b: &str| {
        a.trim_end_matches(['\\', '/'])
            .eq_ignore_ascii_case(b.trim_end_matches(['\\', '/']))
    };
    if existing.split(sep).any(|p| same(p, dir)) {
        return None;
    }
    Some(if existing.trim().is_empty() {
        dir.to_string()
    } else {
        format!("{}{sep}{dir}", existing.trim_end_matches(sep))
    })
}

/// `existing` without `dir` (and the same value back when it wasn't there).
pub fn path_without(existing: &str, dir: &str) -> String {
    let same = |a: &str, b: &str| {
        a.trim_end_matches(['\\', '/'])
            .eq_ignore_ascii_case(b.trim_end_matches(['\\', '/']))
    };
    existing
        .split(';')
        .filter(|p| !same(p, dir))
        .collect::<Vec<_>>()
        .join(";")
}

/// Reads the `Path` line of `reg query HKCU\Environment /v Path`: the kind (REG_SZ or REG_EXPAND_SZ) and value.
pub fn parse_reg_path(output: &str) -> Option<(String, String)> {
    for line in output.lines() {
        let t = line.trim();
        if !t.to_ascii_lowercase().starts_with("path") {
            continue;
        }
        let rest = t[4..].trim_start();
        let kind_end = rest.find(char::is_whitespace)?;
        let (kind, value) = rest.split_at(kind_end);
        if kind.starts_with("REG_") {
            return Some((kind.to_string(), value.trim().to_string()));
        }
    }
    None
}

fn link_path() -> Result<PathBuf> {
    directories::BaseDirs::new()
        .map(|d| d.home_dir().join(".local").join("bin").join("onyx"))
        .ok_or_else(|| OnyxError::Invalid("Couldn't find your home folder.".into()))
}

/// Whether the `onyx` command is on this person's PATH because Onyx Studio added it.
pub fn onyx_command_status(app_exe: &Path) -> OsSwitch {
    let Some(onyx) = bundled_onyx(app_exe) else {
        return unsupported("The onyx command isn't part of this installation.");
    };
    if cfg!(windows) {
        let dir = onyx
            .parent()
            .map(|d| d.to_string_lossy().into_owned())
            .unwrap_or_default();
        let on = run(Command::new("reg").args(["query", r"HKCU\Environment", "/v", "Path"]))
            .ok()
            .and_then(|o| parse_reg_path(&o))
            .is_some_and(|(_, v)| path_with(&v, &dir).is_none());
        OsSwitch {
            supported: true,
            enabled: on,
            note: None,
        }
    } else {
        if std::env::var_os("APPIMAGE").is_some() {
            return unsupported("The onyx command can't be added from the AppImage. Install the .deb package, or run the app from a folder.");
        }
        let on = link_path()
            .ok()
            .and_then(|l| std::fs::read_link(l).ok())
            .is_some_and(|t| t == onyx);
        OsSwitch {
            supported: true,
            enabled: on,
            note: None,
        }
    }
}

/// Adds or removes the `onyx` command for the current user (no administrator rights).
pub fn set_onyx_command(enabled: bool, app_exe: &Path) -> Result<OsSwitch> {
    let onyx = bundled_onyx(app_exe).ok_or_else(|| {
        OnyxError::Invalid("The onyx command isn't part of this installation.".into())
    })?;
    if cfg!(windows) {
        let dir = onyx
            .parent()
            .map(|d| d.to_string_lossy().into_owned())
            .unwrap_or_default();
        if dir.contains(['"', ';', '\n']) {
            return Err(OnyxError::Invalid(
                "That folder can't be added to the PATH.".into(),
            ));
        }
        let (kind, current) =
            run(Command::new("reg").args(["query", r"HKCU\Environment", "/v", "Path"]))
                .ok()
                .and_then(|o| parse_reg_path(&o))
                .unwrap_or_else(|| ("REG_EXPAND_SZ".into(), String::new()));
        let next = if enabled {
            path_with(&current, &dir)
        } else {
            Some(path_without(&current, &dir)).filter(|n| *n != current)
        };
        if let Some(next) = next {
            run(Command::new("reg").args([
                "add",
                r"HKCU\Environment",
                "/v",
                "Path",
                "/t",
                &kind,
                "/d",
                &next,
                "/f",
            ]))?;
        }
    } else {
        if std::env::var_os("APPIMAGE").is_some() {
            return Err(OnyxError::Invalid(
                "The onyx command can't be added from the AppImage. Install the .deb package instead.".into(),
            ));
        }
        let link = link_path()?;
        if enabled {
            if let Some(dir) = link.parent() {
                std::fs::create_dir_all(dir)?;
            }
            // Only replace a link of ours; never overwrite a file somebody else put there.
            if std::fs::symlink_metadata(&link).is_ok() {
                if std::fs::read_link(&link).is_err() {
                    return Err(OnyxError::Invalid(format!(
                        "{} already exists and isn't a link made by Onyx Studio.",
                        link.display()
                    )));
                }
                std::fs::remove_file(&link)?;
            }
            #[cfg(unix)]
            std::os::unix::fs::symlink(&onyx, &link)?;
        } else if std::fs::read_link(&link).is_ok() {
            std::fs::remove_file(&link)?;
        }
    }
    Ok(onyx_command_status(app_exe))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_unit_runs_server_mode_for_the_user_and_quotes_the_path() {
        let unit = systemd_unit("/opt/Onyx Studio/onyx-studio").unwrap();
        assert!(unit.contains("ExecStart=\"/opt/Onyx Studio/onyx-studio\" --server"));
        assert!(unit.contains("WantedBy=default.target"));
        assert!(!unit.contains("User=") && !unit.contains("sudo"));
        assert!(systemd_unit("/tmp/a\nExecStart=/bin/evil").is_err());
        assert_eq!(systemd_quote("/a%b$c\"d").unwrap(), "\"/a%%b$$c\\\"d\"");
    }

    #[test]
    fn the_windows_line_runs_server_mode() {
        assert_eq!(
            windows_run_command(r"C:\Users\Me\AppData\Local\Onyx Studio\onyx-studio.exe").unwrap(),
            r#""C:\Users\Me\AppData\Local\Onyx Studio\onyx-studio.exe" --server"#
        );
        assert!(windows_run_command("C:\\a\"b").is_err());
    }

    #[test]
    fn path_edits_are_exact_and_reversible() {
        let dir = r"C:\Users\Me\AppData\Local\Onyx Studio";
        let base = r"C:\Tools;%USERPROFILE%\bin";
        let added = path_with(base, dir).unwrap();
        assert_eq!(added, format!("{base};{dir}"));
        assert!(
            path_with(&added, dir).is_none(),
            "adding twice does nothing"
        );
        assert!(path_with(&added, &format!("{dir}\\").to_lowercase()).is_none());
        assert_eq!(path_without(&added, dir), base);
        assert_eq!(path_without(base, dir), base);
        assert_eq!(path_with("", dir).unwrap(), dir);
    }

    #[test]
    fn reads_the_registry_path_line() {
        let out = "\r\nHKEY_CURRENT_USER\\Environment\r\n    Path    REG_EXPAND_SZ    C:\\Tools;%USERPROFILE%\\bin\r\n\r\n";
        assert_eq!(
            parse_reg_path(out),
            Some(("REG_EXPAND_SZ".into(), r"C:\Tools;%USERPROFILE%\bin".into()))
        );
        assert_eq!(parse_reg_path("nothing here"), None);
    }
}
