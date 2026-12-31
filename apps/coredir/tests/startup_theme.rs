//! Automated check for the startup theme (D-087, D-088, D-089).
//!
//! Starts the real app helper (`coredir.exe --stdio`) with an isolated
//! temporary profile whose `settings.toml` has `theme = "light"`, then one
//! with `theme = "dark"`. The helper's `ready` line and `STATUS` reply must
//! report the theme of the installed Direct2D renderer, and it must match the
//! saved setting, not the Windows system theme. The worker creates no theme
//! resources (D-089); `apply_backend` installs the app's tokens before the
//! renderer becomes active, so without that call the `ready` line reports
//! `renderer_theme` `none` and this test fails.

use coredir_core::settings::{Settings, ThemeSetting};
use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

const EXE: &str = env!("CARGO_BIN_EXE_coredir");
const READY_TIMEOUT: Duration = Duration::from_secs(30);
const REPLY_TIMEOUT: Duration = Duration::from_secs(30);
const EXIT_TIMEOUT: Duration = Duration::from_secs(5);

/// Isolated local folder with `profile/settings.toml`, removed on drop.
struct TempProfile {
    dir: PathBuf,
}

impl TempProfile {
    fn new(theme: ThemeSetting) -> Self {
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "coredir-startup-theme-{}-{}-{}",
            std::process::id(),
            theme.as_str(),
            n
        ));
        let profile = dir.join("profile");
        std::fs::create_dir_all(&profile).expect("create temp profile");
        let settings = Settings { theme, ..Settings::default() };
        std::fs::write(profile.join("settings.toml"), settings.to_toml()).expect("write temp settings");
        Self { dir }
    }

    fn dir(&self) -> &Path {
        &self.dir
    }
}

impl Drop for TempProfile {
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

    fn recv(&self, what: &str, timeout: Duration) -> Value {
        match self.lines.recv_timeout(timeout) {
            Ok(v) => v,
            Err(_) => panic!("no {what} line from the helper within {timeout:?}"),
        }
    }

    fn send(&mut self, cmd: &str) {
        let stdin = self.child.stdin.as_mut().expect("helper stdin");
        writeln!(stdin, "{cmd}").expect("write helper command");
        stdin.flush().expect("flush helper command");
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn check_profile(theme: ThemeSetting) {
    let want = theme.as_str();
    let profile = TempProfile::new(theme);
    let mut helper = Helper::start(profile.dir());
    let ready = helper.recv("ready", READY_TIMEOUT);
    assert_eq!(ready["event"].as_str(), Some("ready"), "expected the ready line, got {ready}");
    assert_eq!(
        ready["renderer"].as_str(),
        Some("d2d"),
        "the Direct2D renderer is not installed; the startup-theme check needs it: {ready}"
    );
    assert_eq!(
        ready["renderer_theme"].as_str(),
        Some(want),
        "ready line: wrong renderer theme for a temporary profile with theme = \"{want}\": {ready}"
    );
    helper.send("STATUS");
    let status = loop {
        let v = helper.recv("status", REPLY_TIMEOUT);
        if v["kind"].as_str() == Some("status") {
            break v;
        }
    };
    assert_eq!(
        status["renderer"].as_str(),
        Some("d2d"),
        "STATUS: Direct2D is not the active renderer: {status}"
    );
    assert_eq!(
        status["renderer_theme"].as_str(),
        Some(want),
        "STATUS: wrong installed Direct2D renderer theme for a temporary profile with theme = \"{want}\": {status}"
    );
    helper.send("QUIT");
    drop(helper.child.stdin.take());
    let deadline = Instant::now() + EXIT_TIMEOUT;
    loop {
        match helper.child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            Ok(None) => {
                let _ = helper.child.kill();
                let _ = helper.child.wait();
                panic!("helper did not exit after QUIT");
            }
            Err(e) => panic!("wait for helper exit: {e}"),
        }
    }
    // Starting the helper must not rewrite the saved settings.
    let saved = std::fs::read_to_string(profile.dir().join("profile").join("settings.toml"))
        .expect("read saved settings");
    assert!(saved.contains(&format!("theme = \"{want}\"")), "settings changed at startup: {saved}");
}

#[test]
fn startup_theme_follows_saved_profile_not_system() {
    // On this dark Windows system the light profile is the race case; the dark
    // profile guards the same path on a light Windows system.
    check_profile(ThemeSetting::Light);
    check_profile(ThemeSetting::Dark);
}
