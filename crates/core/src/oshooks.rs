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
    /// True when it is already there without Onyx Studio doing anything (the `onyx` command from a `.deb`
    /// package sits in a folder that is already on the PATH): the switch is replaced by the note.
    #[serde(default)]
    pub built_in: bool,
    /// Plain words about the result or why it isn't available.
    pub note: Option<String>,
}

fn unsupported(note: &str) -> OsSwitch {
    OsSwitch {
        supported: false,
        enabled: false,
        built_in: false,
        note: Some(note.into()),
    }
}

fn quiet(cmd: &mut Command) -> &mut Command {
    crate::proc::quiet_std(cmd); // no console window
    cmd
}

fn run(cmd: &mut Command) -> Result<String> {
    let out = crate::proc::output_std(quiet(cmd))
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
        "[Unit]\nDescription=Onyx Studio (server mode, no window)\nAfter=network-online.target\n# A few tries (the desktop may still be starting), then stop: no endless restarts without a display.\nStartLimitIntervalSec=300\nStartLimitBurst=5\n\n[Service]\nExecStart={} --server\nRestart=on-failure\nRestartSec=15\n\n[Install]\nWantedBy=default.target\n",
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

/// The program to start at sign-in. An AppImage runs from a temporary folder that is gone once it ends, so the
/// AppImage file itself (`$APPIMAGE`) is what must be started.
pub fn launcher(exe: &Path, appimage: Option<&std::ffi::OsStr>) -> PathBuf {
    match appimage.filter(|a| !a.is_empty()) {
        Some(a) => PathBuf::from(a),
        None => exe.to_path_buf(),
    }
}

fn unit_path() -> Result<PathBuf> {
    directories::BaseDirs::new()
        .map(|d| d.config_dir().join("systemd").join("user").join(UNIT_NAME))
        .ok_or_else(|| OnyxError::Invalid("Couldn't find your settings folder.".into()))
}

/// Whether the host starts at sign-in without a window.
pub fn server_autostart_status() -> OsSwitch {
    if cfg!(windows) {
        let on = run(crate::proc::std_command("reg").args(["query", RUN_KEY, "/v", RUN_VALUE])).is_ok();
        OsSwitch {
            supported: true,
            enabled: on,
            built_in: false,
            note: None,
        }
    } else if cfg!(target_os = "linux") {
        OsSwitch {
            supported: true,
            enabled: unit_path().is_ok_and(|p| p.exists()),
            built_in: false,
            note: None,
        }
    } else {
        unsupported("Hosting without a window is for Windows and Linux PCs.")
    }
}

/// Turns "start at sign-in without a window" on or off for the current user. `exe` is this program.
pub fn set_server_autostart(enabled: bool, exe: &Path) -> Result<OsSwitch> {
    let exe = launcher(exe, std::env::var_os("APPIMAGE").as_deref());
    let exe = exe.to_string_lossy();
    if cfg!(windows) {
        if enabled {
            let cmd = windows_run_command(&exe)?;
            run(crate::proc::std_command("reg").args([
                "add", RUN_KEY, "/v", RUN_VALUE, "/t", "REG_SZ", "/d", &cmd, "/f",
            ]))?;
        } else if server_autostart_status().enabled {
            run(crate::proc::std_command("reg").args(["delete", RUN_KEY, "/v", RUN_VALUE, "/f"]))?;
        }
    } else if cfg!(target_os = "linux") {
        let path = unit_path()?;
        if enabled {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::write(&path, systemd_unit(&exe)?)?;
            run(crate::proc::std_command("systemctl").args(["--user", "daemon-reload"]))?;
            run(crate::proc::std_command("systemctl").args(["--user", "enable", UNIT_NAME]))?;
        } else if path.exists() {
            let _ = run(crate::proc::std_command("systemctl").args(["--user", "disable", UNIT_NAME]));
            std::fs::remove_file(&path)?;
            let _ = run(crate::proc::std_command("systemctl").args(["--user", "daemon-reload"]));
        }
    } else {
        return Ok(server_autostart_status());
    }
    Ok(server_autostart_status())
}

// ---------- taking Onyx's own hooks away again (uninstall) ----------

/// The sign-in list entry for server mode, behind a trait so removal can be tested without a registry.
pub trait RunValue {
    /// The stored command, or `None` when there is no such entry.
    fn read(&self) -> Result<Option<String>>;
    fn delete(&self) -> Result<()>;
}

/// Whether a sign-in command is the one Onyx Studio writes: `"<folder>\onyx-studio.exe" --server`. Anything
/// else under the same name (somebody else's entry) is not ours.
pub fn run_value_is_ours(value: &str) -> bool {
    let Some(inner) = value
        .trim()
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix("\" --server"))
    else {
        return false;
    };
    let name = inner.rsplit(['\\', '/']).next().unwrap_or("");
    name.eq_ignore_ascii_case("onyx-studio.exe") && !inner.contains('"')
}

/// Takes the sign-in entry away, only when it is Onyx Studio's. Returns whether it removed one.
pub fn remove_run_value(store: &dyn RunValue) -> Result<bool> {
    match store.read()? {
        Some(v) if run_value_is_ours(&v) => {
            store.delete()?;
            Ok(true)
        }
        _ => Ok(false),
    }
}

/// `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, value `OnyxStudioServer`.
#[cfg(windows)]
pub struct RegistryRunValue;

#[cfg(windows)]
impl RegistryRunValue {
    const SUBKEY: &'static str = r"Software\Microsoft\Windows\CurrentVersion\Run";
}

#[cfg(windows)]
impl RunValue for RegistryRunValue {
    fn read(&self) -> Result<Option<String>> {
        let Ok(key) = windows_registry::CURRENT_USER.open(Self::SUBKEY) else {
            return Ok(None);
        };
        match key.get_string(RUN_VALUE) {
            Ok(v) => Ok(Some(v)),
            // ERROR_FILE_NOT_FOUND: no such entry.
            Err(e) if e.code().0 == 0x8007_0002_u32 as i32 => Ok(None),
            Err(e) => Err(reg_err(e)),
        }
    }

    fn delete(&self) -> Result<()> {
        let key = windows_registry::CURRENT_USER
            .options()
            .write()
            .open(Self::SUBKEY)
            .map_err(reg_err)?;
        key.remove_value(RUN_VALUE).map_err(reg_err)
    }
}

/// Whether a unit file's text is the one Onyx Studio writes.
pub fn unit_is_ours(text: &str) -> bool {
    text.lines()
        .any(|l| l.trim() == "Description=Onyx Studio (server mode, no window)")
        && text
            .lines()
            .any(|l| l.starts_with("ExecStart=") && l.trim_end().ends_with(" --server"))
}

/// Disables and removes the `systemd --user` unit at `path`, only when it is Onyx Studio's. `systemctl` runs the
/// given arguments (replaced in tests). Returns whether it removed the unit.
pub fn remove_systemd_unit(path: &Path, systemctl: &dyn Fn(&[&str])) -> Result<bool> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Ok(false);
    };
    if !unit_is_ours(&text) {
        return Ok(false);
    }
    systemctl(&["--user", "disable", UNIT_NAME]);
    std::fs::remove_file(path)?;
    systemctl(&["--user", "daemon-reload"]);
    Ok(true)
}

/// Everything Onyx Studio put in the operating system for the current user, taken away again, only where it is
/// Onyx's own: the sign-in entry (Windows), the PATH folder (Windows), the `systemd --user` unit and the
/// `~/.local/bin/onyx` link (Linux). `app_exe` is the program that is being uninstalled. Best effort: one
/// failure doesn't stop the rest. Returns what was removed and what couldn't be.
pub fn remove_os_hooks(app_exe: &Path) -> (Vec<String>, Vec<String>) {
    let mut removed = Vec::new();
    let mut failed = Vec::new();
    let mut note = |name: &str, r: Result<bool>| match r {
        Ok(true) => removed.push(name.to_string()),
        Ok(false) => {}
        Err(_) => failed.push(name.to_string()),
    };
    #[cfg(windows)]
    {
        note("sign-in entry", remove_run_value(&RegistryRunValue));
        note(
            "onyx command",
            disable_windows_command(&RegistryUserPath, app_exe),
        );
    }
    #[cfg(not(windows))]
    {
        note(
            "start at sign-in unit",
            unit_path().and_then(|p| {
                remove_systemd_unit(&p, &|args| {
                    let _ = run(crate::proc::std_command("systemctl").args(args));
                })
            }),
        );
        note("onyx command", remove_link_for(app_exe));
    }
    (removed, failed)
}

#[cfg(not(windows))]
fn remove_link_for(app_exe: &Path) -> Result<bool> {
    let onyx = bundled_onyx(app_exe)
        .or_else(|| app_exe.parent().map(|d| d.join("onyx")))
        .ok_or_else(|| OnyxError::Invalid("Couldn't find the onyx command.".into()))?;
    let link = link_path()?;
    let had = std::fs::symlink_metadata(&link).is_ok();
    #[cfg(unix)]
    remove_onyx_link(&link, &onyx)?;
    Ok(had && std::fs::symlink_metadata(&link).is_err())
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

/// The user's own PATH value, exactly as stored: its text and whether it may hold `%VARIABLES%`
/// (REG_EXPAND_SZ). Read and written through the registry itself, never through a text tool, so letters outside
/// English (a folder like `C:\Users\José`) and the value's kind survive unchanged.
pub trait UserPath {
    /// `Ok(None)` when the user has no PATH value of their own yet. Any other problem is an error, and then
    /// nothing is written.
    fn read(&self) -> Result<Option<(String, bool)>>;
    fn write(&self, value: &str, expand: bool) -> Result<()>;
}

/// Whether `dir` is in the user's PATH.
pub fn user_path_has(store: &dyn UserPath, dir: &str) -> bool {
    store
        .read()
        .ok()
        .flatten()
        .is_some_and(|(v, _)| path_with(&v, dir).is_none())
}

/// Adds `dir` to the end of the user's PATH, or takes it out, keeping every other entry and the value's kind.
/// Writes only when something changes. Returns whether it did.
pub fn edit_user_path(store: &dyn UserPath, dir: &str, enabled: bool) -> Result<bool> {
    let (current, expand) = store.read()?.unwrap_or((String::new(), true));
    let next = if enabled {
        path_with(&current, dir)
    } else {
        Some(path_without(&current, dir)).filter(|n| *n != current)
    };
    match next {
        Some(next) => {
            store.write(&next, expand)?;
            Ok(true)
        }
        None => Ok(false),
    }
}

/// `HKCU\Environment\Path`, through the Windows registry functions.
#[cfg(windows)]
pub struct RegistryUserPath;

#[cfg(windows)]
fn reg_err(e: impl std::fmt::Display) -> OnyxError {
    OnyxError::Invalid(format!("Couldn't read or change your PATH setting: {e}"))
}

#[cfg(windows)]
impl UserPath for RegistryUserPath {
    fn read(&self) -> Result<Option<(String, bool)>> {
        let key = windows_registry::CURRENT_USER
            .create("Environment")
            .map_err(reg_err)?;
        match key.get_value("Path") {
            Ok(v) => {
                let expand = match v.ty() {
                    windows_registry::Type::ExpandString => true,
                    windows_registry::Type::String => false,
                    _ => {
                        return Err(OnyxError::Invalid(
                            "Your PATH setting isn't text, so Onyx Studio left it alone.".into(),
                        ))
                    }
                };
                Ok(Some((String::try_from(v).map_err(reg_err)?, expand)))
            }
            // ERROR_FILE_NOT_FOUND: no PATH of the user's own yet.
            Err(e) if e.code().0 == 0x8007_0002_u32 as i32 => Ok(None),
            Err(e) => Err(reg_err(e)),
        }
    }

    fn write(&self, value: &str, expand: bool) -> Result<()> {
        let key = windows_registry::CURRENT_USER
            .create("Environment")
            .map_err(reg_err)?;
        if expand {
            key.set_expand_string("Path", value)
        } else {
            key.set_string("Path", value)
        }
        .map_err(reg_err)
    }
}

#[cfg(not(windows))]
fn link_path() -> Result<PathBuf> {
    directories::BaseDirs::new()
        .map(|d| d.home_dir().join(".local").join("bin").join("onyx"))
        .ok_or_else(|| OnyxError::Invalid("Couldn't find your home folder.".into()))
}

/// Where the link at `link` points, as a full path (a relative target counts from the link's folder).
pub fn link_target(link: &Path) -> Option<PathBuf> {
    let t = std::fs::read_link(link).ok()?;
    Some(if t.is_relative() {
        link.parent().map(|p| p.join(&t)).unwrap_or(t)
    } else {
        t
    })
}

/// Whether a link pointing at `target` was made by Onyx Studio: it points at this installation's `onyx`, or at
/// an `onyx` that sits next to an `onyx-studio` program (an earlier installation). Anything else (another tool
/// called onyx, a file somebody put there) is left alone.
pub fn link_is_ours(target: &Path, onyx: &Path) -> bool {
    target == onyx
        || (target.file_name() == Some(std::ffi::OsStr::new("onyx"))
            && target
                .parent()
                .is_some_and(|d| d.join("onyx-studio").is_file()))
}

/// Puts the `onyx` link at `link`, replacing only a link of Onyx Studio's own.
#[cfg(unix)]
pub fn place_onyx_link(link: &Path, onyx: &Path) -> Result<()> {
    if let Some(dir) = link.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if std::fs::symlink_metadata(link).is_ok() {
        let target = link_target(link);
        if target.as_deref() == Some(onyx) {
            return Ok(());
        }
        if !target.is_some_and(|t| link_is_ours(&t, onyx)) {
            return Err(OnyxError::Invalid(format!(
                "{} already exists and isn't Onyx Studio's, so it was left alone. Rename or remove it, then try again.",
                link.display()
            )));
        }
        std::fs::remove_file(link)?;
    }
    std::os::unix::fs::symlink(onyx, link)?;
    Ok(())
}

/// Takes away the `onyx` link at `link`, only if it is Onyx Studio's.
#[cfg(unix)]
pub fn remove_onyx_link(link: &Path, onyx: &Path) -> Result<()> {
    if link_target(link).is_some_and(|t| link_is_ours(&t, onyx)) {
        std::fs::remove_file(link)?;
    }
    Ok(())
}

/// The folder that holds only the `onyx` command on Windows, so the PATH never exposes the app's other
/// programs (`uv.exe`, `onyx-studio.exe`).
pub fn windows_bin_dir(app_exe: &Path) -> Option<PathBuf> {
    app_exe.parent().map(|d| d.join("bin"))
}

/// Copies `src` to `dst` when `dst` is missing or differs. Returns whether it copied. The copy goes through a
/// temporary name, so a running or half-copied file is never left under the final name.
pub fn sync_copy(src: &Path, dst: &Path) -> Result<bool> {
    if let (Ok(a), Ok(b)) = (std::fs::read(src), std::fs::read(dst)) {
        if a == b {
            return Ok(false);
        }
    }
    if let Some(dir) = dst.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = dst.with_extension("tmp-onyx");
    std::fs::copy(src, &tmp)?;
    if let Err(e) = std::fs::rename(&tmp, dst) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(true)
}

/// Windows: puts a copy of `onyx_src` in the `bin` folder and adds only that folder to the PATH. A folder an
/// earlier build put on the PATH (the whole install folder) is taken off again.
pub fn enable_windows_command(store: &dyn UserPath, onyx_src: &Path, app_exe: &Path) -> Result<()> {
    let bin = windows_bin_dir(app_exe)
        .ok_or_else(|| OnyxError::Invalid("Couldn't find the install folder.".into()))?;
    let dir = bin.to_string_lossy().into_owned();
    if dir.contains(['"', ';', '\n']) {
        return Err(OnyxError::Invalid(
            "That folder can't be added to the PATH.".into(),
        ));
    }
    let name = onyx_src
        .file_name()
        .ok_or_else(|| OnyxError::Invalid("Couldn't find the onyx command.".into()))?;
    sync_copy(onyx_src, &bin.join(name))?;
    edit_user_path(store, &dir, true)?;
    if let Some(install) = app_exe.parent() {
        edit_user_path(store, &install.to_string_lossy(), false)?;
    }
    Ok(())
}

/// Windows: takes the `bin` folder (and the install folder an earlier build added) off the PATH, then removes the
/// copy of `onyx` and the empty `bin` folder. Safe to run again. Returns whether anything changed.
pub fn disable_windows_command(store: &dyn UserPath, app_exe: &Path) -> Result<bool> {
    let Some(bin) = windows_bin_dir(app_exe) else {
        return Ok(false);
    };
    let mut changed = edit_user_path(store, &bin.to_string_lossy(), false)?;
    if let Some(install) = app_exe.parent() {
        changed |= edit_user_path(store, &install.to_string_lossy(), false)?;
    }
    for name in ["onyx.exe", "onyx"] {
        let f = bin.join(name);
        if f.is_file() {
            std::fs::remove_file(&f)?;
            changed = true;
        }
    }
    // Only an empty folder goes; anything else in it isn't Onyx's.
    if std::fs::remove_dir(&bin).is_ok() {
        changed = true;
    }
    Ok(changed)
}

/// Whether `dir` is one of the folders in a PATH value.
pub fn dir_on_path(dir: &Path, path_var: &std::ffi::OsStr) -> bool {
    std::env::split_paths(path_var).any(|p| p == dir)
}

/// Whether the `onyx` command is on this person's PATH because Onyx Studio added it.
pub fn onyx_command_status(app_exe: &Path) -> OsSwitch {
    let Some(onyx) = bundled_onyx(app_exe) else {
        return unsupported("The onyx command isn't part of this installation.");
    };
    #[cfg(windows)]
    {
        let bin = windows_bin_dir(app_exe).unwrap_or_default();
        let dir = bin.to_string_lossy().into_owned();
        let on = user_path_has(&RegistryUserPath, &dir);
        if on {
            // After an app update the copy in `bin` is the old one: bring it up to date.
            let _ = sync_copy(&onyx, &bin.join("onyx.exe"));
        }
        OsSwitch {
            supported: true,
            enabled: on,
            built_in: false,
            note: None,
        }
    }
    #[cfg(not(windows))]
    {
        if std::env::var_os("APPIMAGE").is_some() {
            return unsupported("The onyx command can't be added from the AppImage. Install the .deb package, or run the app from a folder.");
        }
        if onyx_is_built_in(&onyx) {
            return OsSwitch {
                supported: true,
                enabled: true,
                built_in: true,
                note: Some("Already available as the onyx command.".into()),
            };
        }
        let on = link_path()
            .ok()
            .and_then(|l| link_target(&l))
            .is_some_and(|t| t == onyx);
        OsSwitch {
            supported: true,
            enabled: on,
            built_in: false,
            note: None,
        }
    }
}

/// Linux package installs (`.deb`) put `onyx` in a folder that is already on every PATH, next to the app's own
/// program: nothing to add.
#[cfg(not(windows))]
fn onyx_is_built_in(onyx: &Path) -> bool {
    built_in_for(onyx, std::env::var_os("PATH").as_deref())
}

/// [`onyx_is_built_in`] with the PATH given (tests): `onyx` is in one of its folders and sits beside `onyx-studio`.
pub fn built_in_for(onyx: &Path, path_var: Option<&std::ffi::OsStr>) -> bool {
    let Some(dir) = onyx.parent() else {
        return false;
    };
    path_var.is_some_and(|p| dir_on_path(dir, p))
        && dir.join("onyx-studio").is_file()
        && onyx.is_file()
}

/// Adds or removes the `onyx` command for the current user (no administrator rights).
pub fn set_onyx_command(enabled: bool, app_exe: &Path) -> Result<OsSwitch> {
    let onyx = bundled_onyx(app_exe).ok_or_else(|| {
        OnyxError::Invalid("The onyx command isn't part of this installation.".into())
    })?;
    #[cfg(windows)]
    {
        if enabled {
            enable_windows_command(&RegistryUserPath, &onyx, app_exe)?;
        } else {
            disable_windows_command(&RegistryUserPath, app_exe)?;
        }
    }
    #[cfg(unix)]
    {
        if std::env::var_os("APPIMAGE").is_some() {
            return Err(OnyxError::Invalid(
                "The onyx command can't be added from the AppImage. Install the .deb package instead.".into(),
            ));
        }
        if onyx_is_built_in(&onyx) {
            return Ok(onyx_command_status(app_exe));
        }
        let link = link_path()?;
        if enabled {
            place_onyx_link(&link, &onyx)?;
        } else {
            remove_onyx_link(&link, &onyx)?;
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

    use std::cell::RefCell;

    /// A stand-in for the registry: what is stored, how often it was written, and whether reading fails.
    struct FakePath {
        stored: RefCell<Option<(String, bool)>>,
        writes: RefCell<usize>,
        broken: bool,
    }

    impl FakePath {
        fn new(stored: Option<(&str, bool)>) -> Self {
            FakePath {
                stored: RefCell::new(stored.map(|(v, e)| (v.to_string(), e))),
                writes: RefCell::new(0),
                broken: false,
            }
        }
    }

    impl UserPath for FakePath {
        fn read(&self) -> Result<Option<(String, bool)>> {
            if self.broken {
                return Err(OnyxError::Invalid("access denied".into()));
            }
            Ok(self.stored.borrow().clone())
        }
        fn write(&self, value: &str, expand: bool) -> Result<()> {
            *self.writes.borrow_mut() += 1;
            *self.stored.borrow_mut() = Some((value.to_string(), expand));
            Ok(())
        }
    }

    #[test]
    fn the_user_path_keeps_every_entry_its_letters_and_its_kind() {
        let dir = r"C:\Users\José\AppData\Local\Onyx Studio";
        let base = r"C:\Users\José\AppData\Local\Programs\Python;%USERPROFILE%\bin;D:\工具";
        let p = FakePath::new(Some((base, true)));
        assert!(edit_user_path(&p, dir, true).unwrap());
        assert_eq!(*p.stored.borrow(), Some((format!("{base};{dir}"), true)));
        assert!(user_path_has(&p, dir));
        // twice changes nothing and writes nothing
        assert!(!edit_user_path(&p, dir, true).unwrap());
        assert_eq!(*p.writes.borrow(), 1);
        assert!(edit_user_path(&p, dir, false).unwrap());
        assert_eq!(*p.stored.borrow(), Some((base.to_string(), true)));
        assert!(!user_path_has(&p, dir));
        assert!(!edit_user_path(&p, dir, false).unwrap());
        // a plain (REG_SZ) value stays plain
        let plain = FakePath::new(Some((r"C:\Tools", false)));
        edit_user_path(&plain, dir, true).unwrap();
        assert!(!plain.stored.borrow().as_ref().unwrap().1);
        // no PATH of the user's own yet: one is made, able to hold %VARIABLES%
        let none = FakePath::new(None);
        edit_user_path(&none, dir, true).unwrap();
        assert_eq!(*none.stored.borrow(), Some((dir.to_string(), true)));
    }

    #[test]
    fn a_path_that_cant_be_read_is_never_overwritten() {
        let mut p = FakePath::new(Some((r"C:\Tools;C:\Other", true)));
        p.broken = true;
        assert!(edit_user_path(&p, r"C:\Onyx", true).is_err());
        assert!(edit_user_path(&p, r"C:\Onyx", false).is_err());
        assert_eq!(*p.writes.borrow(), 0);
        assert!(!user_path_has(&p, r"C:\Tools"));
    }

    #[test]
    fn an_appimage_starts_from_its_own_file() {
        let exe = Path::new("/tmp/.mount_OnyxAbC/usr/bin/onyx-studio");
        assert_eq!(
            launcher(
                exe,
                Some(std::ffi::OsStr::new("/home/me/Apps/Onyx.AppImage"))
            ),
            PathBuf::from("/home/me/Apps/Onyx.AppImage")
        );
        assert_eq!(launcher(exe, None), exe);
        assert_eq!(launcher(exe, Some(std::ffi::OsStr::new(""))), exe);
    }

    #[test]
    fn the_unit_gives_up_after_a_few_quick_failures() {
        let unit = systemd_unit("/usr/bin/onyx-studio").unwrap();
        assert!(unit.contains("StartLimitIntervalSec=300") && unit.contains("StartLimitBurst=5"));
        assert!(unit.contains("Restart=on-failure"));
        // the start limits belong to [Unit], before [Service]
        assert!(unit.find("StartLimitBurst").unwrap() < unit.find("[Service]").unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn the_onyx_link_never_replaces_or_removes_another_tool() {
        let home = tempfile::tempdir().unwrap();
        let install = home.path().join("onyx-install");
        std::fs::create_dir_all(&install).unwrap();
        let onyx = install.join("onyx");
        std::fs::write(&onyx, "").unwrap();
        std::fs::write(install.join("onyx-studio"), "").unwrap();
        let link = home.path().join(".local").join("bin").join("onyx");

        // made fresh, and making it again is fine
        place_onyx_link(&link, &onyx).unwrap();
        assert_eq!(std::fs::read_link(&link).unwrap(), onyx);
        place_onyx_link(&link, &onyx).unwrap();

        // another tool's link called onyx is left alone, both ways
        std::fs::remove_file(&link).unwrap();
        let other = home.path().join("other-tool").join("onyx");
        std::fs::create_dir_all(other.parent().unwrap()).unwrap();
        std::fs::write(&other, "").unwrap();
        std::os::unix::fs::symlink(&other, &link).unwrap();
        assert!(place_onyx_link(&link, &onyx).is_err());
        remove_onyx_link(&link, &onyx).unwrap();
        assert_eq!(std::fs::read_link(&link).unwrap(), other);

        // a real file is left alone
        std::fs::remove_file(&link).unwrap();
        std::fs::write(&link, "#!/bin/sh").unwrap();
        assert!(place_onyx_link(&link, &onyx).is_err());
        remove_onyx_link(&link, &onyx).unwrap();
        assert!(link.is_file());

        // a link to an earlier Onyx Studio installation is ours: replaced, and removed when turned off
        std::fs::remove_file(&link).unwrap();
        let old = home.path().join("old-install");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("onyx"), "").unwrap();
        std::fs::write(old.join("onyx-studio"), "").unwrap();
        std::os::unix::fs::symlink(old.join("onyx"), &link).unwrap();
        place_onyx_link(&link, &onyx).unwrap();
        assert_eq!(std::fs::read_link(&link).unwrap(), onyx);
        remove_onyx_link(&link, &onyx).unwrap();
        assert!(std::fs::symlink_metadata(&link).is_err());
    }

    struct FakeRun(RefCell<Option<String>>);
    impl RunValue for FakeRun {
        fn read(&self) -> Result<Option<String>> {
            Ok(self.0.borrow().clone())
        }
        fn delete(&self) -> Result<()> {
            *self.0.borrow_mut() = None;
            Ok(())
        }
    }

    #[test]
    fn the_sign_in_entry_is_removed_only_when_it_is_onyxs() {
        let ours =
            windows_run_command(r"C:\Users\Me\AppData\Local\Onyx Studio\onyx-studio.exe").unwrap();
        assert!(run_value_is_ours(&ours));
        assert!(!run_value_is_ours(r#""C:\Tools\other.exe" --server"#));
        assert!(!run_value_is_ours(
            r#""C:\a\onyx-studio.exe" --server && calc"#
        ));
        assert!(!run_value_is_ours(r"C:\a\onyx-studio.exe --server"));
        let mine = FakeRun(RefCell::new(Some(ours)));
        assert!(remove_run_value(&mine).unwrap());
        assert!(mine.0.borrow().is_none());
        assert!(!remove_run_value(&mine).unwrap(), "twice is fine");
        let theirs = FakeRun(RefCell::new(Some(
            r#""C:\Tools\other.exe" --server"#.into(),
        )));
        assert!(!remove_run_value(&theirs).unwrap());
        assert!(theirs.0.borrow().is_some(), "somebody else's entry stays");
    }

    #[test]
    fn the_unit_is_removed_only_when_it_is_onyxs() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(UNIT_NAME);
        let calls = RefCell::new(Vec::<String>::new());
        let ctl = |args: &[&str]| calls.borrow_mut().push(args.join(" "));
        assert!(
            !remove_systemd_unit(&path, &ctl).unwrap(),
            "no file, nothing to do"
        );

        std::fs::write(&path, systemd_unit("/opt/Onyx/onyx-studio").unwrap()).unwrap();
        assert!(remove_systemd_unit(&path, &ctl).unwrap());
        assert!(!path.exists());
        let c = calls.borrow().join("|");
        assert!(c.contains("--user disable onyx-studio.service") && c.contains("daemon-reload"));
        assert!(!remove_systemd_unit(&path, &ctl).unwrap(), "twice is fine");

        calls.borrow_mut().clear();
        std::fs::write(&path, "[Service]\nExecStart=/usr/bin/other\n").unwrap();
        assert!(!remove_systemd_unit(&path, &ctl).unwrap());
        assert!(
            path.exists() && calls.borrow().is_empty(),
            "another service of that name stays"
        );
    }

    #[test]
    fn windows_puts_only_a_bin_folder_on_the_path_and_takes_it_off_again() {
        let tmp = tempfile::tempdir().unwrap();
        let install = tmp.path().join("Onyx Studio");
        std::fs::create_dir_all(&install).unwrap();
        let app = install.join("onyx-studio.exe");
        let onyx = install.join("onyx.exe");
        std::fs::write(&app, "app").unwrap();
        std::fs::write(&onyx, "cli-v1").unwrap();
        std::fs::write(install.join("uv.exe"), "uv").unwrap();
        let bin = install.join("bin");
        let install_s = install.to_string_lossy().into_owned();
        let bin_s = bin.to_string_lossy().into_owned();

        // an earlier build had put the whole install folder on the PATH
        let p = FakePath::new(Some((&format!(r"C:\Tools;{install_s}"), true)));
        enable_windows_command(&p, &onyx, &app).unwrap();
        let (value, expand) = p.stored.borrow().clone().unwrap();
        assert!(expand);
        assert_eq!(
            value,
            format!(r"C:\Tools;{bin_s}"),
            "only bin; the install folder is gone"
        );
        assert_eq!(std::fs::read(bin.join("onyx.exe")).unwrap(), b"cli-v1");
        assert!(!bin.join("uv.exe").exists() && !bin.join("onyx-studio.exe").exists());

        // again: nothing written; an update refreshes the copy
        let writes = *p.writes.borrow();
        std::fs::write(&onyx, "cli-v2").unwrap();
        enable_windows_command(&p, &onyx, &app).unwrap();
        assert_eq!(*p.writes.borrow(), writes);
        assert_eq!(std::fs::read(bin.join("onyx.exe")).unwrap(), b"cli-v2");

        // off: PATH back to what it was, copy and empty folder gone; again is a no-op
        assert!(disable_windows_command(&p, &app).unwrap());
        assert_eq!(p.stored.borrow().as_ref().unwrap().0, r"C:\Tools");
        assert!(!bin.exists() && onyx.exists() && app.exists());
        assert!(!disable_windows_command(&p, &app).unwrap());

        // a file somebody else put in bin keeps the folder
        enable_windows_command(&p, &onyx, &app).unwrap();
        std::fs::write(bin.join("mine.txt"), "x").unwrap();
        disable_windows_command(&p, &app).unwrap();
        assert!(bin.join("mine.txt").exists() && !bin.join("onyx.exe").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_deb_install_already_has_the_command() {
        let tmp = tempfile::tempdir().unwrap();
        let bin = tmp.path().join("usr").join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("onyx"), "").unwrap();
        std::fs::write(bin.join("onyx-studio"), "").unwrap();
        let on_path = std::env::join_paths([Path::new("/bin"), bin.as_path()]).unwrap();
        assert!(built_in_for(&bin.join("onyx"), Some(&on_path)));
        // a folder that isn't on the PATH (an extracted download) needs the tick
        let other = std::env::join_paths([Path::new("/bin")]).unwrap();
        assert!(!built_in_for(&bin.join("onyx"), Some(&other)));
        assert!(!built_in_for(&bin.join("onyx"), None));
    }
}
