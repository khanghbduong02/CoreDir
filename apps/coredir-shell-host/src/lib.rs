//! Shared logic for CoreDir shell mode: window class names, the stop event,
//! Start menu link collection and filtering, clock text and the watchdog
//! state machine. No window is created here, so tests never touch the desktop.

use std::path::{Path, PathBuf};

/// Window class of the taskbar host window.
pub const CLASS_HOST: &str = "CoreDirShellHost";
/// Window class of the Start menu window.
pub const CLASS_START: &str = "CoreDirShellStart";
/// Window class of the Run box window.
pub const CLASS_RUN: &str = "CoreDirShellRun";
/// Named event that asks the shell host and the watchdog to stop.
pub const STOP_EVENT: &str = "Local\\CoreDir.ShellStop";
/// Single-instance mutex of the shell host.
pub const HOST_MUTEX: &str = "Local\\CoreDir.ShellHost";

/// The first entry of the Start menu list: opens the CoreDir main window.
pub const OPEN_COREDIR: &str = "Open CoreDir";
/// The second entry of the Start menu list: shows the Explorer taskbar again.
pub const RETURN_TO_EXPLORER: &str = "Return to Explorer";

/// `HH:MM` clock text (24-hour, two digits each).
pub fn clock_text(hour: u32, minute: u32) -> String {
    format!("{:02}:{:02}", hour % 24, minute % 60)
}

/// Folder roots of the Start menu program lists.
pub fn start_menu_dirs() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(a) = std::env::var_os("APPDATA") {
        out.push(PathBuf::from(a).join("Microsoft\\Windows\\Start Menu\\Programs"));
    }
    if let Some(p) = std::env::var_os("ProgramData") {
        out.push(PathBuf::from(p).join("Microsoft\\Windows\\Start Menu\\Programs"));
    }
    out
}

/// Collect `.lnk`, `.url` and `.exe` files under `root` (up to 3 levels) as
/// `(display name, full path)` pairs, sorted by display name.
pub fn collect_links(root: &Path, out: &mut Vec<(String, String)>, max: usize) {
    fn walk(dir: &Path, depth: usize, out: &mut Vec<(String, String)>, max: usize) {
        if depth > 3 || out.len() >= max {
            return;
        }
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            if out.len() >= max {
                return;
            }
            let Ok(md) = std::fs::metadata(&p) else { continue };
            if md.is_dir() {
                walk(&p, depth + 1, out, max);
                continue;
            }
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .unwrap_or_default();
            if matches!(ext.as_str(), "lnk" | "url" | "exe") {
                let name = p
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default()
                    .to_string();
                if !name.is_empty() {
                    out.push((name, p.to_string_lossy().into_owned()));
                }
            }
        }
    }
    walk(root, 0, out, max);
}

/// Case-insensitive name filter for the Start menu list.
pub fn filter_items(items: &[(String, String)], query: &str, max: usize) -> Vec<(String, String)> {
    let q = query.trim().to_lowercase();
    let mut out = Vec::new();
    for (name, target) in items {
        if out.len() >= max {
            break;
        }
        if q.is_empty() || name.to_lowercase().contains(&q) {
            out.push((name.clone(), target.clone()));
        }
    }
    out
}

/// What the watchdog does after one ping check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchdogAction {
    /// Host answers (or gave no answer yet but still has attempts left).
    None,
    /// Restart the shell host.
    Restart,
    /// The host failed twice in a row: restore Explorer and stop.
    RestoreExplorer,
}

/// Watchdog state machine: one failed ping restarts the host; a second
/// failure without a successful ping in between restores Explorer.
#[derive(Debug, Clone)]
pub struct WatchdogState {
    pub failures: u32,
    pub max_failures: u32,
}

impl WatchdogState {
    pub fn new(max_failures: u32) -> Self {
        Self { failures: 0, max_failures: max_failures.max(1) }
    }

    pub fn on_ping(&mut self, ok: bool) -> WatchdogAction {
        if ok {
            self.failures = 0;
            return WatchdogAction::None;
        }
        self.failures = self.failures.saturating_add(1);
        if self.failures >= self.max_failures {
            WatchdogAction::RestoreExplorer
        } else {
            WatchdogAction::Restart
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_formats_two_digits() {
        assert_eq!(clock_text(0, 5), "00:05");
        assert_eq!(clock_text(23, 59), "23:59");
        assert_eq!(clock_text(9, 7), "09:07");
    }

    #[test]
    fn collects_and_filters_links() {
        let dir = std::env::temp_dir().join(format!(
            "coredir-shell-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let sub = dir.join("Tools");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("Paint.lnk"), b"x").unwrap();
        std::fs::write(dir.join("Notes.txt"), b"x").unwrap();
        std::fs::write(dir.join("Editor.exe"), b"x").unwrap();
        let mut items = Vec::new();
        collect_links(&dir, &mut items, 50);
        assert_eq!(items.len(), 2, "{items:?}");
        let names: Vec<&str> = items.iter().map(|(n, _)| n.as_str()).collect();
        assert!(names.contains(&"Editor"));
        assert!(names.contains(&"Paint"));
        let hit = filter_items(&items, "PAI", 10);
        assert_eq!(hit.len(), 1);
        assert_eq!(hit[0].0, "Paint");
        assert!(filter_items(&items, "", 1).len() == 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn watchdog_restarts_once_then_restores() {
        let mut w = WatchdogState::new(2);
        assert_eq!(w.on_ping(true), WatchdogAction::None);
        assert_eq!(w.on_ping(false), WatchdogAction::Restart);
        // A successful ping after the restart clears the failure count.
        assert_eq!(w.on_ping(true), WatchdogAction::None);
        assert_eq!(w.on_ping(false), WatchdogAction::Restart);
        // Second failure without recovery restores Explorer.
        assert_eq!(w.on_ping(false), WatchdogAction::RestoreExplorer);
    }
}
