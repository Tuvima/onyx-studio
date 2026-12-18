//! P8: power settings (start with the OS, idle memory, device hours) and the pure time rules around them.

use crate::error::Result;
use crate::store::{load_json, save_json};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// A day of the week.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Day {
    Mon,
    Tue,
    Wed,
    Thu,
    Fri,
    Sat,
    Sun,
}

impl Day {
    /// The day before this one.
    pub fn yesterday(self) -> Day {
        match self {
            Day::Mon => Day::Sun,
            Day::Tue => Day::Mon,
            Day::Wed => Day::Tue,
            Day::Thu => Day::Wed,
            Day::Fri => Day::Thu,
            Day::Sat => Day::Fri,
            Day::Sun => Day::Sat,
        }
    }
}

impl From<chrono::Weekday> for Day {
    fn from(d: chrono::Weekday) -> Self {
        use chrono::Weekday::*;
        match d {
            Mon => Day::Mon,
            Tue => Day::Tue,
            Wed => Day::Wed,
            Thu => Day::Thu,
            Fri => Day::Fri,
            Sat => Day::Sat,
            Sun => Day::Sun,
        }
    }
}

/// When the model stays loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum IdleMode {
    /// Keep the model loaded all the time.
    Always,
    /// Free memory after the model has been idle for a while.
    Idle,
    /// Keep it loaded only while the Onyx Studio window is open.
    WhileOpen,
}

/// The hours when other devices may use this PC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DeviceHours {
    pub enabled: bool,
    /// `HH:MM`, 24-hour.
    pub start: String,
    pub end: String,
    pub days: Vec<Day>,
}

impl Default for DeviceHours {
    fn default() -> Self {
        DeviceHours {
            enabled: false,
            start: "07:00".into(),
            end: "23:30".into(),
            days: vec![
                Day::Mon,
                Day::Tue,
                Day::Wed,
                Day::Thu,
                Day::Fri,
                Day::Sat,
                Day::Sun,
            ],
        }
    }
}

/// The two ways to start at sign-in exclude each other (one shows a tray icon, the other has no window at all).
/// `settings` with "start with the computer" turned off for when "start without a window" is turned on; the flag
/// says whether anything changed.
pub fn for_windowless_start(settings: &PowerSettings) -> (PowerSettings, bool) {
    let changed = settings.start_with_os;
    (
        PowerSettings {
            start_with_os: false,
            ..settings.clone()
        },
        changed,
    )
}

/// Whether turning on "start with the computer" must turn off "start without a window".
pub fn tray_start_replaces_windowless(settings: &PowerSettings, windowless_on: bool) -> bool {
    settings.start_with_os && windowless_on
}

/// Power and background behaviour.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PowerSettings {
    pub start_with_os: bool,
    pub open_window_at_start: bool,
    pub idle_mode: IdleMode,
    pub idle_minutes: u32,
    pub free_gpu_for_games: bool,
    pub device_hours: DeviceHours,
    pub keep_awake_while_sharing: bool,
}

impl Default for PowerSettings {
    fn default() -> Self {
        PowerSettings {
            start_with_os: true,
            open_window_at_start: false,
            idle_mode: IdleMode::Idle,
            idle_minutes: 15,
            free_gpu_for_games: true,
            device_hours: DeviceHours::default(),
            keep_awake_while_sharing: true,
        }
    }
}

/// Parses `HH:MM` into minutes since midnight.
pub fn parse_hhmm(s: &str) -> Option<u32> {
    let (h, m) = s.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// Whether devices may use this PC at `day` / `minutes` (since local midnight).
/// With hours switched off the answer is always yes. A window that crosses midnight
/// (for example 22:00 to 06:00) belongs to the day it started on.
pub fn within_device_hours(hours: &DeviceHours, day: Day, minutes: u32) -> bool {
    if !hours.enabled {
        return true;
    }
    let (Some(start), Some(end)) = (parse_hhmm(&hours.start), parse_hhmm(&hours.end)) else {
        return true;
    };
    if start == end {
        return hours.days.contains(&day);
    }
    if start < end {
        hours.days.contains(&day) && minutes >= start && minutes < end
    } else {
        (hours.days.contains(&day) && minutes >= start)
            || (hours.days.contains(&day.yesterday()) && minutes < end)
    }
}

/// The local day of the week and minutes since local midnight.
pub fn local_day_and_minutes() -> (Day, u32) {
    use chrono::{Datelike, Timelike};
    let now = chrono::Local::now();
    (now.weekday().into(), now.hour() * 60 + now.minute())
}

/// Whether devices may use this PC right now (local time).
pub fn within_device_hours_now(hours: &DeviceHours) -> bool {
    let (day, minutes) = local_day_and_minutes();
    within_device_hours(hours, day, minutes)
}

/// Whether the computer should be kept awake: only while devices are paired, sharing is allowed now, and the switch is on.
pub fn should_keep_awake(p: &PowerSettings, devices_paired: bool, day: Day, minutes: u32) -> bool {
    p.keep_awake_while_sharing
        && devices_paired
        && within_device_hours(&p.device_hours, day, minutes)
}

/// What to do about a game, after one more look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameAction {
    Nothing,
    /// A full-screen program has been in front long enough: free the graphics card.
    Unload,
    /// It is gone: load the model again.
    Reload,
}

/// Watches for a full-screen program (a game) and says when to free the graphics card and when to take it back.
#[derive(Debug, Clone)]
pub struct GameWatch {
    looks_needed: u32,
    streak: u32,
    unloaded: bool,
}

impl GameWatch {
    /// `interval_secs` is how often [`GameWatch::observe`] is called; `hold_secs` how long a program must stay full-screen.
    pub fn new(interval_secs: u32, hold_secs: u32) -> Self {
        GameWatch {
            looks_needed: hold_secs.div_ceil(interval_secs.max(1)).max(1),
            streak: 0,
            unloaded: false,
        }
    }

    /// Records one look at the screen.
    pub fn observe(&mut self, fullscreen_other_program: bool) -> GameAction {
        if fullscreen_other_program {
            self.streak += 1;
            if !self.unloaded && self.streak >= self.looks_needed {
                self.unloaded = true;
                return GameAction::Unload;
            }
        } else {
            self.streak = 0;
            if self.unloaded {
                self.unloaded = false;
                return GameAction::Reload;
            }
        }
        GameAction::Nothing
    }

    /// Whether we freed the card and still owe a reload.
    pub fn is_unloaded(&self) -> bool {
        self.unloaded
    }
}

fn power_file(app_dir: &Path) -> std::path::PathBuf {
    app_dir.join("config").join("power.json")
}

/// Reads the saved power settings (defaults when none).
pub fn load_power(app_dir: &Path) -> Result<PowerSettings> {
    load_json(&power_file(app_dir))
}

/// Saves the power settings.
pub fn save_power(app_dir: &Path, p: &PowerSettings) -> Result<()> {
    save_json(&power_file(app_dir), p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_two_ways_to_start_at_sign_in_exclude_each_other() {
        let on = PowerSettings {
            start_with_os: true,
            ..PowerSettings::default()
        };
        let (next, changed) = for_windowless_start(&on);
        assert!(changed && !next.start_with_os);
        assert_eq!(next.idle_minutes, on.idle_minutes, "nothing else changes");
        let (_, changed) = for_windowless_start(&next);
        assert!(!changed);
        assert!(tray_start_replaces_windowless(&on, true));
        assert!(!tray_start_replaces_windowless(&on, false));
        assert!(!tray_start_replaces_windowless(&next, true));
    }

    fn hours(start: &str, end: &str, days: &[Day]) -> DeviceHours {
        DeviceHours {
            enabled: true,
            start: start.into(),
            end: end.into(),
            days: days.to_vec(),
        }
    }

    #[test]
    fn defaults_match_the_spec() {
        let p = PowerSettings::default();
        assert!(
            p.start_with_os
                && !p.open_window_at_start
                && p.free_gpu_for_games
                && p.keep_awake_while_sharing
        );
        assert_eq!(p.idle_mode, IdleMode::Idle);
        assert_eq!(p.idle_minutes, 15);
        assert_eq!(p.device_hours.start, "07:00");
        assert_eq!(p.device_hours.end, "23:30");
        assert_eq!(p.device_hours.days.len(), 7);
        assert!(!p.device_hours.enabled);
    }

    #[test]
    fn parses_times() {
        assert_eq!(parse_hhmm("07:00"), Some(420));
        assert_eq!(parse_hhmm("23:30"), Some(1410));
        assert_eq!(parse_hhmm("24:00"), None);
        assert_eq!(parse_hhmm("7"), None);
    }

    #[test]
    fn disabled_hours_always_allow() {
        assert!(within_device_hours(
            &DeviceHours::default(),
            Day::Sun,
            3 * 60
        ));
    }

    #[test]
    fn daytime_window() {
        let h = hours("07:00", "23:30", &[Day::Mon, Day::Tue]);
        assert!(within_device_hours(&h, Day::Mon, 7 * 60));
        assert!(within_device_hours(&h, Day::Tue, 23 * 60 + 29));
        assert!(!within_device_hours(&h, Day::Mon, 6 * 60 + 59));
        assert!(!within_device_hours(&h, Day::Mon, 23 * 60 + 30));
        assert!(!within_device_hours(&h, Day::Wed, 12 * 60));
    }

    #[test]
    fn overnight_window_belongs_to_its_starting_day() {
        let h = hours("22:00", "06:00", &[Day::Fri]);
        assert!(within_device_hours(&h, Day::Fri, 23 * 60));
        assert!(within_device_hours(&h, Day::Sat, 5 * 60));
        assert!(!within_device_hours(&h, Day::Sat, 7 * 60));
        assert!(!within_device_hours(&h, Day::Fri, 5 * 60));
        assert!(!within_device_hours(&h, Day::Sat, 23 * 60));
    }

    #[test]
    fn keep_awake_needs_paired_devices_and_open_hours() {
        let mut p = PowerSettings::default();
        assert!(should_keep_awake(&p, true, Day::Mon, 600));
        assert!(!should_keep_awake(&p, false, Day::Mon, 600));
        p.device_hours = hours("07:00", "23:30", &[Day::Mon]);
        assert!(should_keep_awake(&p, true, Day::Mon, 600));
        assert!(!should_keep_awake(&p, true, Day::Mon, 60));
        p.keep_awake_while_sharing = false;
        assert!(!should_keep_awake(&p, true, Day::Mon, 600));
    }

    #[test]
    fn a_game_must_stay_in_front_for_thirty_seconds() {
        let mut w = GameWatch::new(10, 30);
        assert_eq!(w.observe(true), GameAction::Nothing);
        assert_eq!(w.observe(true), GameAction::Nothing);
        assert_eq!(w.observe(false), GameAction::Nothing); // a short full-screen video doesn't count
        assert_eq!(w.observe(true), GameAction::Nothing);
        assert_eq!(w.observe(true), GameAction::Nothing);
        assert_eq!(w.observe(true), GameAction::Unload);
        assert!(w.is_unloaded());
        assert_eq!(w.observe(true), GameAction::Nothing);
        assert_eq!(w.observe(false), GameAction::Reload);
        assert!(!w.is_unloaded());
        assert_eq!(w.observe(false), GameAction::Nothing);
    }

    #[test]
    fn saves_and_loads() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load_power(dir.path()).unwrap(), PowerSettings::default());
        let p = PowerSettings {
            idle_mode: IdleMode::WhileOpen,
            device_hours: DeviceHours {
                enabled: true,
                ..DeviceHours::default()
            },
            ..PowerSettings::default()
        };
        save_power(dir.path(), &p).unwrap();
        assert_eq!(load_power(dir.path()).unwrap(), p);
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!(v["idleMode"], "while-open");
        assert_eq!(v["deviceHours"]["days"][0], "mon");
    }
}
