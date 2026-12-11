//! A plain append-only log at ~/Library/Logs/Stowaway.log.

use std::io::Write;

pub fn log(msg: impl AsRef<str>) {
    let line = format!("[{}] {}\n", now_stamp(), msg.as_ref());
    eprint!("{line}");
    if let Some(home) = std::env::var_os("HOME") {
        let path = std::path::Path::new(&home).join("Library/Logs/Stowaway.log");
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = f.write_all(line.as_bytes());
        }
    }
}

fn now_stamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    secs.to_string()
}

#[macro_export]
macro_rules! logf {
    ($($t:tt)*) => { $crate::log::log(format!($($t)*)) };
}
