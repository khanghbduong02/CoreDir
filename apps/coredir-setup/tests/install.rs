//! Installer check in temporary folders (no registry, redirected Start Menu
//! shortcut folder): pack a small payload, install it with a Start Menu
//! shortcut, then uninstall from inside the install folder and verify the
//! folder and shortcut are gone.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const SETUP: &str = env!("CARGO_BIN_EXE_coredir-setup");

struct TempDir {
    dir: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("coredir-setup-test-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self { dir }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn run(exe: &Path, args: &[&str]) -> (bool, String, String) {
    let out = Command::new(exe).args(args).output().unwrap_or_else(|e| panic!("run {}: {e}", exe.display()));
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn install_makes_a_start_menu_shortcut_and_uninstall_removes_it() {
    let td = TempDir::new("shortcut");
    let packed = td.dir.join("packed-setup.exe");
    let packed_s = packed.to_string_lossy().into_owned();
    let spec_a = format!("coredir.exe={SETUP}");
    let spec_b = format!("coredir-setup.exe={SETUP}");
    let (ok, out, err) = run(
        Path::new(SETUP),
        &["pack", "--stub", SETUP, "--out", &packed_s, "--file", &spec_a, "--file", &spec_b],
    );
    assert!(ok, "pack failed: {out} {err}");

    let inst = td.dir.join("inst");
    let shortcuts = td.dir.join("shortcuts");
    let inst_s = inst.to_string_lossy().into_owned();
    let shortcuts_s = shortcuts.to_string_lossy().into_owned();
    let (ok, out, err) = run(
        &packed,
        &["install", "--from", &packed_s, "--dir", &inst_s, "--no-registry", "--shortcut-dir", &shortcuts_s],
    );
    assert!(ok, "install failed: {out} {err}");
    assert!(inst.join("coredir.exe").is_file(), "installed coredir.exe missing");
    assert!(inst.join("coredir-setup.exe").is_file(), "installed coredir-setup.exe missing");
    let lnk = shortcuts.join("CoreDir.lnk");
    let data = std::fs::read(&lnk).unwrap_or_else(|e| panic!("shortcut {}: {e}; stdout: {out}; stderr: {err}", lnk.display()));
    assert!(data.len() > 64, "shortcut is too small: {}", data.len());
    assert_eq!(&data[..4], &[0x4C, 0, 0, 0], "shortcut must start with the Shell Link header");
    assert!(out.contains("shortcut:"), "{out}");

    // Uninstall from inside the install folder: the uninstaller copies itself
    // to TEMP, removes the folder and the shortcut.
    let (ok, out, err) = run(
        &inst.join("coredir-setup.exe"),
        &["uninstall", "--dir", &inst_s, "--no-registry", "--yes", "--shortcut-dir", &shortcuts_s],
    );
    assert!(ok, "uninstall failed: {out} {err}");
    let deadline = Instant::now() + Duration::from_secs(10);
    while (inst.exists() || lnk.exists()) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(!inst.exists(), "install folder was not removed: {out} {err}");
    assert!(!lnk.exists(), "Start Menu shortcut was not removed");
}

#[test]
fn install_waits_for_pid_and_launches_the_new_exe() {
    let td = TempDir::new("waitpid");
    let hostname = PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into()))
        .join("System32")
        .join("hostname.exe");
    assert!(hostname.is_file(), "hostname.exe missing: {}", hostname.display());

    // Payload: a tiny program as coredir.exe (so --launch can start it and it
    // exits by itself), plus the real setup binary.
    let packed = td.dir.join("packed-setup.exe");
    let packed_s = packed.to_string_lossy().into_owned();
    let spec_a = format!("coredir.exe={}", hostname.to_string_lossy());
    let spec_b = format!("coredir-setup.exe={SETUP}");
    let (ok, out, err) = run(
        Path::new(SETUP),
        &["pack", "--stub", SETUP, "--out", &packed_s, "--file", &spec_a, "--file", &spec_b],
    );
    assert!(ok, "pack failed: {out} {err}");

    // A child process that lives for about two seconds (ping -n 3 localhost).
    let mut sleeper = Command::new("cmd.exe")
        .args(["/C", "ping", "-n", "3", "127.0.0.1"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("start sleeper process");
    let pid = sleeper.id();
    let pid_s = pid.to_string();
    let inst = td.dir.join("inst");
    let shortcuts = td.dir.join("shortcuts");
    let inst_s = inst.to_string_lossy().into_owned();
    let shortcuts_s = shortcuts.to_string_lossy().into_owned();

    let started = Instant::now();
    let (ok, out, err) = run(
        &packed,
        &[
            "install", "--from", &packed_s, "--dir", &inst_s, "--no-registry", "--shortcut-dir", &shortcuts_s,
            "--wait-pid", &pid_s, "--launch",
        ],
    );
    let elapsed = started.elapsed();
    assert!(ok, "install failed: {out} {err}");
    // The installer must not return before the waited process has exited.
    let status = sleeper.try_wait().expect("try_wait on sleeper");
    assert!(status.is_some(), "installer returned before the waited process exited ({elapsed:?})");
    assert!(elapsed >= Duration::from_millis(800), "installer did not wait ({elapsed:?})");
    // The old exe was replaced by the payload and --launch started it.
    assert!(inst.join("coredir.exe").is_file(), "coredir.exe missing after update install");
    assert_eq!(
        std::fs::read(inst.join("coredir.exe")).unwrap(),
        std::fs::read(&hostname).unwrap(),
        "coredir.exe must be the payload file"
    );
    // A bad --wait-pid value is rejected by the option parser.
    let (ok, _, err) = run(&packed, &["install", "--from", &packed_s, "--dir", &inst_s, "--no-registry", "--wait-pid", "abc"]);
    assert!(!ok && err.contains("--wait-pid"), "bad --wait-pid must fail: {err}");
}
