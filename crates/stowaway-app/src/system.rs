//! Samples the system state that triggers look at.

use objc2_app_kit::{NSScreen, NSWorkspace};
use objc2_foundation::MainThreadMarker;
use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use stowaway_core::triggers::{ScriptResult, Snapshot};

fn run(cmd: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(cmd).args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Battery percentage and whether the Mac is on AC power, from `pmset`.
pub fn power() -> (Option<u8>, bool) {
    let Some(text) = run("/usr/bin/pmset", &["-g", "batt"]) else {
        return (None, true);
    };
    parse_pmset(&text)
}

pub fn parse_pmset(text: &str) -> (Option<u8>, bool) {
    let ac = text.contains("'AC Power'");
    let pct = text
        .split_whitespace()
        .find_map(|w| w.strip_suffix("%;").and_then(|n| n.parse::<u8>().ok()));
    (pct, ac || pct.is_none())
}

/// The connected Wi-Fi network. macOS only reveals it to apps with Location
/// access; without that it is reported as redacted and this returns `None`.
pub fn wifi_ssid() -> Option<String> {
    let text = run("/usr/sbin/ipconfig", &["getsummary", "en0"])?;
    text.lines()
        .map(str::trim)
        .find_map(|l| l.strip_prefix("SSID : "))
        .map(str::to_string)
        .filter(|s| s != "<redacted>")
}

fn local_time() -> (u16, u8) {
    unsafe {
        let t = libc_time();
        let mut tm: Tm = std::mem::zeroed();
        localtime_r(&t, &mut tm);
        let wd = if tm.tm_wday == 0 { 7 } else { tm.tm_wday as u8 };
        ((tm.tm_hour * 60 + tm.tm_min) as u16, wd)
    }
}

#[repr(C)]
struct Tm {
    tm_sec: i32,
    tm_min: i32,
    tm_hour: i32,
    tm_mday: i32,
    tm_mon: i32,
    tm_year: i32,
    tm_wday: i32,
    tm_yday: i32,
    tm_isdst: i32,
    tm_gmtoff: i64,
    tm_zone: *const i8,
}

extern "C" {
    fn localtime_r(t: *const i64, out: *mut Tm) -> *mut Tm;
    #[link_name = "time"]
    fn c_time(t: *mut i64) -> i64;
}

unsafe fn libc_time() -> i64 {
    c_time(std::ptr::null_mut())
}

/// Runs trigger scripts on a worker thread, so a slow script never blocks the
/// menu bar. The latest result for each command is kept.
#[derive(Clone, Default)]
pub struct ScriptRunner {
    results: Arc<Mutex<BTreeMap<String, ScriptResult>>>,
    busy: Arc<Mutex<bool>>,
}

impl ScriptRunner {
    pub fn request(&self, commands: BTreeSet<String>) {
        if commands.is_empty() {
            return;
        }
        {
            let mut b = self.busy.lock().unwrap();
            if *b {
                return;
            }
            *b = true;
        }
        let me = self.clone();
        std::thread::spawn(move || {
            for c in commands {
                let r = run_script(&c, Duration::from_secs(10));
                me.results.lock().unwrap().insert(c, r);
            }
            *me.busy.lock().unwrap() = false;
        });
    }

    pub fn results(&self) -> BTreeMap<String, ScriptResult> {
        self.results.lock().unwrap().clone()
    }
}

fn run_script(cmd: &str, timeout: Duration) -> ScriptResult {
    let Ok(mut child) = Command::new("/bin/sh")
        .args(["-c", cmd])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
    else {
        return ScriptResult::default();
    };
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut out = String::new();
                if let Some(mut s) = child.stdout.take() {
                    use std::io::Read;
                    let _ = s.read_to_string(&mut out);
                }
                return ScriptResult {
                    success: status.success(),
                    stdout: out,
                };
            }
            Ok(None) if start.elapsed() < timeout => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                return ScriptResult::default();
            }
        }
    }
}

pub fn display_names(mtm: MainThreadMarker) -> Vec<String> {
    NSScreen::screens(mtm)
        .iter()
        .map(|s| s.localizedName().to_string())
        .collect()
}

pub fn snapshot(mtm: MainThreadMarker, scripts: &ScriptRunner, wifi: Option<String>) -> Snapshot {
    let ws = NSWorkspace::sharedWorkspace();
    let frontmost = ws
        .frontmostApplication()
        .and_then(|a| a.bundleIdentifier())
        .map(|s| s.to_string());
    let running: BTreeSet<String> = ws
        .runningApplications()
        .iter()
        .filter_map(|a| a.bundleIdentifier().map(|s| s.to_string()))
        .collect();
    let (battery, ac) = power();
    let displays = display_names(mtm);
    let (minute, weekday) = local_time();
    Snapshot {
        battery_percent: battery,
        on_ac_power: ac,
        wifi_ssid: wifi,
        frontmost_bundle: frontmost,
        running_bundles: running,
        has_external_display: displays.len() > 1,
        displays,
        minute_of_day: minute,
        weekday,
        script_results: scripts.results(),
        changed_images: Default::default(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn pmset() {
        let t = "Now drawing from 'Battery Power'\n -InternalBattery-0 (id=1)\t57%; discharging; 3:01 remaining present: true";
        assert_eq!(super::parse_pmset(t), (Some(57), false));
        assert_eq!(
            super::parse_pmset("Now drawing from 'AC Power'"),
            (None, true)
        );
    }
}
