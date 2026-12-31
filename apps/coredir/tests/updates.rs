//! App update checks through the real helper (`coredir.exe --stdio`): the
//! Updates panel (F12), Check now, Skip version, Download and install (SHA-256
//! checked), the ready-to-install state and error paths. Isolated temporary
//! profile with a local manifest and a fake installer; nothing touches the
//! network or the user's settings.

use coredir_update::sha256_hex;
use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

const EXE: &str = env!("CARGO_BIN_EXE_coredir");
const CURRENT: &str = env!("CARGO_PKG_VERSION");
const TIMEOUT: Duration = Duration::from_secs(30);

struct TempDir {
    dir: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("coredir-updates-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(dir.join("profile")).expect("create temp profile");
        Self { dir }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

struct Helper {
    child: Child,
    lines: Receiver<Value>,
}

impl Helper {
    fn start(local: &Path) -> Self {
        let mut child = Command::new(EXE)
            .arg("--stdio")
            .env("COREDIR_LOCAL_DIR", local)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap_or_else(|e| panic!("start {EXE} --stdio: {e}"));
        let stdout = child.stdout.take().expect("helper stdout");
        let (tx, rx) = mpsc::channel::<Value>();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
                if tx.send(v).is_err() {
                    break;
                }
            }
        });
        Self { child, lines: rx }
    }

    fn recv(&self, what: &str) -> Value {
        match self.lines.recv_timeout(TIMEOUT) {
            Ok(v) => v,
            Err(_) => panic!("no {what} line from the helper within {TIMEOUT:?}"),
        }
    }

    fn send(&mut self, cmd: &str) {
        let stdin = self.child.stdin.as_mut().expect("helper stdin");
        writeln!(stdin, "{cmd}").expect("write helper command");
        stdin.flush().expect("flush helper command");
    }

    fn drain(&self) {
        while self.lines.try_recv().is_ok() {}
    }

    fn status(&mut self) -> Value {
        self.drain();
        self.send("STATUS");
        loop {
            let v = self.recv("status");
            if v["kind"].as_str() == Some("status") {
                return v;
            }
        }
    }

    fn ui(&mut self, cmd: &str) -> Value {
        self.drain();
        self.send(cmd);
        loop {
            let v = self.recv("ui status");
            if v["kind"].as_str() == Some("status") {
                return v;
            }
        }
    }

    /// Wait for the next JSON line of kind `kind` (update worker replies are
    /// printed after the command's own status line).
    fn next_kind(&mut self, kind: &str) -> Value {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let v = self.recv(kind);
            if v["kind"].as_str() == Some(kind) {
                return v;
            }
            assert!(Instant::now() < deadline, "no {kind} line within {TIMEOUT:?}");
        }
    }

    fn p3(&mut self, cmd: &str, kind: &str) -> Value {
        self.drain();
        self.send(cmd);
        self.next_kind(kind)
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn board_strings(v: &Value, key: &str) -> Vec<String> {
    v[key]
        .as_array()
        .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
        .unwrap_or_default()
}

fn write_manifest(path: &Path, version: &str, url: &str, sha: &str, notes: &str) {
    let text = format!(
        r#"{{"version":"{version}","url":"{url}","sha256":"{sha}","notes":"{notes}","published":"2026-12-31"}}"#
    );
    std::fs::write(path, text).unwrap();
}

#[test]
fn updates_panel_checks_skips_downloads_and_reports_errors() {
    let td = TempDir::new("panel");
    let local = td.dir.clone();
    let work = local.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let payload = b"MZ fake installer payload".to_vec();
    std::fs::write(work.join("CoreDirSetup-x64.exe"), &payload).unwrap();
    let good_sha = sha256_hex(&payload);
    let manifest_path = work.join("latest.json");
    write_manifest(&manifest_path, "0.2.0", "CoreDirSetup-x64.exe", &good_sha, "Faster search\\nOpen in Terminal");

    let mut h = Helper::start(&local);
    let ready = h.recv("ready");
    assert_eq!(ready["event"].as_str(), Some("ready"), "{ready}");

    // Point the updater at the local manifest through the settings.
    let st = h.ui(&format!("SET update_manifest {}", manifest_path.display()));
    assert_eq!(st["update"]["current"].as_str(), Some(CURRENT), "{st}");

    // The Updates panel shows the current build and its four buttons.
    let st = h.ui("PANEL updates");
    assert_eq!(st["panel"]["kind"].as_str(), Some("updates"), "{st}");
    let buttons = board_strings(&st["panel"], "buttons");
    assert_eq!(buttons, vec!["Check now", "Check for updates", "Skip version", "Close"], "{buttons:?}");
    assert!(st["panel"]["message"].as_str().unwrap_or("").contains("Check now"), "{st}");

    // Check now: the worker replies with an available newer version.
    h.send("PANELCLICK 0");
    let up = h.next_kind("update");
    assert_eq!(up["mode"].as_str(), Some("check"), "{up}");
    assert_eq!(up["ok"].as_bool(), Some(true), "{up}");
    assert_eq!(up["status"].as_str(), Some("available"), "{up}");
    assert_eq!(up["version"].as_str(), Some("0.2.0"), "{up}");
    assert_eq!(up["current"].as_str(), Some(CURRENT), "{up}");
    assert!(up["notes"].as_str().unwrap_or("").contains("Faster search"), "{up}");

    let st = h.status();
    assert_eq!(st["update"]["status"].as_str(), Some("available"), "{st}");
    assert_eq!(st["update"]["busy"].as_bool(), Some(false), "{st}");
    let buttons = board_strings(&st["panel"], "buttons");
    assert_eq!(buttons[1], "Download and install", "{buttons:?}");
    let rows = board_strings(&st["panel"], "rows");
    assert!(rows.iter().any(|r| r == "Latest version"), "{rows:?}");
    assert!(rows.iter().any(|r| r == "Release notes"), "{rows:?}");
    assert!(rows.iter().any(|r| r.contains("Faster search")), "{rows:?}");
    assert_eq!(st["update"]["version"].as_str(), Some("0.2.0"), "{st}");
    let sidebar = st["sidebar_items"].as_array().cloned().unwrap_or_default();
    assert!(
        sidebar.iter().any(|r| r["kind"] == "updates" && r["label"] == "Updates (new)"),
        "the sidebar row must show the new update: {sidebar:?}"
    );
    let msg = st["panel"]["message"].as_str().unwrap_or("");
    assert!(msg.contains("0.2.0 is available") && msg.contains("Download and install"), "{msg:?}");

    // Skip version: automatic checks stop offering it.
    let st = h.ui("PANELCLICK 2");
    assert_eq!(st["update"]["status"].as_str(), Some("skipped"), "{st}");
    assert!(st["panel"]["message"].as_str().unwrap_or("").contains("skipped"), "{st}");
    let state = std::fs::read_to_string(local.join("update-state.json")).unwrap();
    assert!(state.contains("\"skipped_version\": \"0.2.0\""), "{state}");

    // Check now still shows a skipped version (only automatic checks hide it).
    h.send("PANELCLICK 0");
    let up = h.next_kind("update");
    assert_eq!(up["status"].as_str(), Some("available"), "{up}");

    // Download: saved under updates/ with its SHA-256 checked, then "ready".
    h.send("PANELCLICK 1");
    let up = h.next_kind("update");
    assert_eq!(up["mode"].as_str(), Some("download"), "{up}");
    assert_eq!(up["ok"].as_bool(), Some(true), "{up}");
    let path = PathBuf::from(up["path"].as_str().unwrap_or(""));
    assert_eq!(std::fs::read(&path).unwrap(), payload, "downloaded installer bytes");
    assert_eq!(path.file_name().and_then(|n| n.to_str()), Some("CoreDirSetup-0.2.0.exe"));
    assert!(path.starts_with(local.join("updates")), "{path:?}");

    let st = h.status();
    assert_eq!(st["update"]["status"].as_str(), Some("ready"), "{st}");
    let buttons = board_strings(&st["panel"], "buttons");
    assert_eq!(buttons[1], "Restart and update", "{buttons:?}");
    let state = std::fs::read_to_string(local.join("update-state.json")).unwrap();
    assert!(state.contains("CoreDirSetup-0.2.0.exe"), "{state}");

    // Close the panel (button 3).
    let st = h.ui("PANELCLICK 3");
    assert!(st["panel"].is_null(), "Close must close the panel: {st}");

    // A manifest whose installer hash does not match is rejected.
    write_manifest(&manifest_path, "0.3.0", "CoreDirSetup-x64.exe", &"00".repeat(32), "Bad hash");
    let up = h.p3("UPDATE download", "update");
    assert_eq!(up["ok"].as_bool(), Some(false), "{up}");
    assert!(up["error"].as_str().unwrap_or("").contains("SHA-256 mismatch"), "{up}");
    assert!(!local.join("updates").join("CoreDirSetup-0.3.0.exe").exists(), "no bad installer is kept");

    // The current version is up to date.
    write_manifest(&manifest_path, CURRENT, "CoreDirSetup-x64.exe", &good_sha, "Same version");
    let up = h.p3("UPDATE check", "update");
    assert_eq!(up["status"].as_str(), Some("up-to-date"), "{up}");
    let st = h.ui("PANEL updates");
    assert_eq!(st["panel"]["kind"].as_str(), Some("updates"), "{st}");
    h.send("PANELCLICK 1");
    let up = h.next_kind("update");
    assert_eq!(up["status"].as_str(), Some("up-to-date"), "{up}");
    let st = h.status();
    assert!(st["panel"]["message"].as_str().unwrap_or("").contains("up to date"), "{st}");
    let buttons = board_strings(&st["panel"], "buttons");
    assert_eq!(buttons[1], "Check for updates", "{buttons:?}");

    // A missing manifest gives a clear error in the panel, not a crash.
    let st = h.ui(&format!("SET update_manifest {}", work.join("missing.json").display()));
    assert_eq!(st["update"]["status"].as_str(), Some("idle"), "{st}");
    let st = h.ui("PANEL updates");
    assert_eq!(st["panel"]["kind"].as_str(), Some("updates"), "{st}");
    h.send("PANELCLICK 0");
    let up = h.next_kind("update");
    assert_eq!(up["ok"].as_bool(), Some(false), "{up}");
    assert!(!up["error"].as_str().unwrap_or("").is_empty(), "{up}");
    let st = h.status();
    assert_eq!(st["update"]["status"].as_str(), Some("error"), "{st}");
    assert!(st["panel"]["message"].as_str().unwrap_or("").contains("Update failed"), "{st}");

    h.send("QUIT");
    drop(h.child.stdin.take());
}

#[test]
fn update_skip_without_a_version_reports_an_error() {
    let td = TempDir::new("skip");
    let local = td.dir.clone();
    let mut h = Helper::start(&local);
    let ready = h.recv("ready");
    assert_eq!(ready["event"].as_str(), Some("ready"), "{ready}");
    // No check happened yet, so there is no version to skip.
    h.drain();
    h.send("UPDATE skip");
    let up = h.next_kind("update");
    assert_eq!(up["mode"].as_str(), Some("skip"), "{up}");
    assert_eq!(up["ok"].as_bool(), Some(false), "{up}");
    assert!(up["error"].as_str().unwrap_or("").contains("Check for updates first"), "{up}");
    h.send("QUIT");
    drop(h.child.stdin.take());
}
