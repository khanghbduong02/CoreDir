//! Crash log: a panic hook writes a small `crash.log`; the next start turns it
//! into a one-time notice and keeps the file as `crash.last.log`.

use std::fs;
use std::io::Read as _;
use std::panic::PanicHookInfo;
use std::path::{Path, PathBuf};

use crate::time::utc_now_iso;

pub const CRASH_FILE: &str = "crash.log";
pub const CRASH_LAST_FILE: &str = "crash.last.log";
const MAX_READ: u64 = 4096;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrashNotice {
    /// Short summary from the log, e.g. "panic: boom".
    pub summary: String,
    /// Where the log is kept after the notice was taken.
    pub log_path: PathBuf,
}

/// One small crash record. Keeps the panic message short.
pub fn format_record(version: &str, thread: &str, message: &str, location: Option<&str>) -> String {
    let msg: String = message.chars().take(500).collect();
    let msg = msg.replace(['\r', '\n'], " ");
    let mut out = String::new();
    out.push_str("CoreDir crash log\n");
    out.push_str(&format!("time: {}\n", utc_now_iso()));
    out.push_str(&format!("version: {version}\n"));
    out.push_str(&format!("thread: {thread}\n"));
    out.push_str(&format!("panic: {msg}\n"));
    if let Some(loc) = location {
        out.push_str(&format!("location: {loc}\n"));
    }
    out
}

/// Write `crash.log` in `dir` (overwrites the previous crash record).
pub fn write_crash_log(
    dir: &Path,
    version: &str,
    thread: &str,
    message: &str,
    location: Option<&str>,
) -> Option<PathBuf> {
    fs::create_dir_all(dir).ok()?;
    let path = dir.join(CRASH_FILE);
    let text = format_record(version, thread, message, location);
    fs::write(&path, text).ok()?;
    Some(path)
}

/// If `crash.log` exists in `dir`, read a short summary, rename the file to
/// `crash.last.log` and return the notice. Returns `None` when there is no
/// crash record. If the rename fails the notice is still returned.
pub fn take_notice(dir: &Path) -> Option<CrashNotice> {
    let log = dir.join(CRASH_FILE);
    let mut buf = Vec::new();
    fs::File::open(&log).ok()?.take(MAX_READ).read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf);
    let summary = text
        .lines()
        .find_map(|l| l.strip_prefix("panic:"))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown error".to_string());
    let summary: String = summary.chars().take(160).collect();
    let last = dir.join(CRASH_LAST_FILE);
    let kept = if fs::rename(&log, &last).is_ok() { last } else { log };
    Some(CrashNotice { summary, log_path: kept })
}

/// Install the global panic hook. It writes the record to `dir/crash.log`
/// (when `dir` is set), replacing an older file, and then calls the previous
/// hook so stderr output stays.
pub fn install_panic_hook(dir: Option<PathBuf>, version: &'static str) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info: &PanicHookInfo| {
        if let Some(dir) = &dir {
            let message = if let Some(s) = info.payload().downcast_ref::<&str>() {
                (*s).to_string()
            } else if let Some(s) = info.payload().downcast_ref::<String>() {
                s.clone()
            } else {
                "non-string panic payload".to_string()
            };
            let location = info.location().map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()));
            let thread = std::thread::current().name().unwrap_or("unnamed").to_string();
            let _ = write_crash_log(dir, version, &thread, &message, location.as_deref());
        }
        previous(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "coredir-crash-test-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn write_then_take_notice_once() {
        let dir = temp_dir("notice");
        assert!(take_notice(&dir).is_none());
        let path = write_crash_log(&dir, "0.1.0", "main", "boom\nsecond line", Some("a.rs:1:2")).unwrap();
        assert_eq!(path, dir.join(CRASH_FILE));
        let notice = take_notice(&dir).unwrap();
        assert_eq!(notice.summary, "boom second line");
        assert_eq!(notice.log_path, dir.join(CRASH_LAST_FILE));
        assert!(!dir.join(CRASH_FILE).exists());
        assert!(dir.join(CRASH_LAST_FILE).exists());
        // The notice is shown once; the log stays for diagnosis.
        assert!(take_notice(&dir).is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn panic_hook_writes_crash_log() {
        let dir = temp_dir("hook");
        install_panic_hook(Some(dir.clone()), "test-version");
        let ok = std::thread::Builder::new()
            .name("crash-test".into())
            .spawn(|| panic!("hook test boom"))
            .unwrap()
            .join();
        assert!(ok.is_err());
        let text = fs::read_to_string(dir.join(CRASH_FILE)).unwrap();
        assert!(text.contains("panic: hook test boom"));
        assert!(text.contains("thread: crash-test"));
        assert!(text.contains("version: test-version"));
        assert!(text.contains("location: "));
        let notice = take_notice(&dir).unwrap();
        assert_eq!(notice.summary, "hook test boom");
        let _ = fs::remove_dir_all(&dir);
    }
}
