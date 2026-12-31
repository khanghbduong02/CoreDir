//! App update check, download and install handoff.
//!
//! The Updates panel (F12), the `UPDATE check|download|skip` helper verbs and
//! the once-a-day automatic check use the engine in `coredir-update`. Checks
//! and downloads run on a worker thread (the app posts `WM_APP_UPDATE` when a
//! JSON line is ready). An install starts the downloaded setup with
//! `install --dir <app folder> --wait-pid <pid> --launch` and closes the
//! window, so the setup replaces the files after this process exits and then
//! opens the new version. A check never throws files away: nothing is
//! downloaded until the user clicks the button, and the installer's SHA-256
//! must match the manifest.

use coredir_update::{
    check_due, cmp_version, download_installer, evaluate, fetch_manifest, load_state, mark_checked,
    now_unix, save_state, skip_version, CheckStatus,
};
use serde_json::json;
use std::cmp::Ordering;
use std::path::{Path, PathBuf};

/// Version of this app build.
pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Update state file inside the profile folder (`last_check_unix`,
/// `skipped_version`, `downloaded_version`, `downloaded_path`, `notes`).
pub fn state_path(local: &Path) -> PathBuf {
    local.join("update-state.json")
}

/// Where downloaded installers are kept.
pub fn downloads_dir(local: &Path) -> PathBuf {
    local.join("updates")
}

/// One update request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateCmd {
    /// `force` = the user asked (Check now); false = the automatic daily check.
    Check { force: bool },
    Download,
    Skip,
}

fn err(mode: &str, msg: String) -> String {
    json!({ "kind": "update", "mode": mode, "ok": false, "error": msg }).to_string()
}

fn status_name(status: &CheckStatus) -> &'static str {
    match status {
        CheckStatus::Available => "available",
        CheckStatus::UpToDate => "up-to-date",
        CheckStatus::Skipped => "skipped",
        CheckStatus::NotDue => "not-due",
    }
}

/// `UPDATE check`: fetch the manifest and compare it with this build.
/// An automatic check (`force` false) is due at most once a day; when it is
/// not due no network request is made. A manual check shows a newer version
/// even when it was skipped for automatic checks.
pub fn run_check(source: &str, local: &Path, force: bool) -> String {
    let source = source.trim();
    if source.is_empty() {
        return err("check", "Update checks are off (update_manifest is empty).".into());
    }
    let now = now_unix();
    let sp = state_path(local);
    let mut state = load_state(&sp);
    let due = force || check_due(now, &state);
    if !due {
        // Nothing to fetch: report the newest version this profile knows.
        let known = state.downloaded_version.clone().unwrap_or_default();
        let manifest = coredir_update::Manifest {
            version: known,
            url: String::new(),
            sha256: String::new(),
            notes: state.notes.clone().unwrap_or_default(),
            published: String::new(),
        };
        let result = evaluate(&manifest, current_version(), &state, false);
        return json!({
            "kind": "update",
            "mode": "check",
            "ok": true,
            "status": status_name(&result.status),
            "version": result.manifest.version,
            "url": "",
            "sha256": "",
            "notes": result.manifest.notes,
            "published": "",
            "current": current_version(),
            "ready": false,
            "path": null,
        })
        .to_string();
    }
    let manifest = match fetch_manifest(source) {
        Ok(m) => m,
        Err(e) => return err("check", e),
    };
    let mut result = evaluate(&manifest, current_version(), &state, due);
    if force && result.status == CheckStatus::Skipped {
        result.status = CheckStatus::Available;
    }
    mark_checked(&mut state, now);
    if let Err(e) = save_state(&sp, &state) {
        return err("check", e);
    }
    // A previous download of this exact version is still ready to install?
    let ready_path = verified_installer(&state)
        .filter(|(v, _)| v == &manifest.version)
        .map(|(_, p)| p.to_string_lossy().into_owned());
    json!({
        "kind": "update",
        "mode": "check",
        "ok": true,
        "status": status_name(&result.status),
        "version": manifest.version,
        "url": manifest.url,
        "sha256": manifest.sha256,
        "notes": manifest.notes,
        "published": manifest.published,
        "current": current_version(),
        "ready": ready_path.is_some(),
        "path": ready_path,
    })
    .to_string()
}

/// `UPDATE download`: fetch the manifest, download the newer installer into
/// `updates/`, check its SHA-256 and remember it in the state file.
pub fn run_download(source: &str, local: &Path) -> String {
    let source = source.trim();
    if source.is_empty() {
        return err("download", "Update checks are off (update_manifest is empty).".into());
    }
    let manifest = match fetch_manifest(source) {
        Ok(m) => m,
        Err(e) => return err("download", e),
    };
    if cmp_version(&manifest.version, current_version()) != Ordering::Greater {
        return err("download", "CoreDir is already up to date.".into());
    }
    if manifest.sha256.trim().is_empty() {
        return err("download", "The update manifest has no SHA-256 checksum.".into());
    }
    let dest = downloads_dir(local);
    let path = match download_installer(&manifest, source, &dest) {
        Ok(p) => p,
        Err(e) => return err("download", e),
    };
    // Remove installers of other versions so only the current download stays.
    if let Ok(rd) = std::fs::read_dir(&dest) {
        for entry in rd.flatten() {
            let p = entry.path();
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if p != path && name.starts_with("coredirsetup-") && p.is_file() {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
    let sp = state_path(local);
    let mut state = load_state(&sp);
    state.downloaded_version = Some(manifest.version.clone());
    state.downloaded_path = Some(path.to_string_lossy().into_owned());
    state.downloaded_sha256 = Some(manifest.sha256.trim().to_ascii_lowercase());
    state.notes = Some(manifest.notes.clone());
    if let Err(e) = save_state(&sp, &state) {
        return err("download", e);
    }
    json!({
        "kind": "update",
        "mode": "download",
        "ok": true,
        "status": "ready",
        "version": manifest.version,
        "path": path.to_string_lossy(),
        "sha256": manifest.sha256,
        "notes": manifest.notes,
        "published": manifest.published,
        "url": manifest.url,
    })
    .to_string()
}

/// `UPDATE skip`: remember a version so automatic checks stop offering it.
pub fn run_skip(local: &Path, version: &str) -> String {
    let v = version.trim();
    if v.is_empty() {
        return err("skip", "No version to skip. Check for updates first.".into());
    }
    let sp = state_path(local);
    let mut state = load_state(&sp);
    skip_version(&mut state, v);
    if let Err(e) = save_state(&sp, &state) {
        return err("skip", e);
    }
    json!({ "kind": "update", "mode": "skip", "ok": true, "status": "skipped", "version": v }).to_string()
}

/// SHA-256 of a file (lower-case hex), or None when it cannot be read.
fn file_sha256(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    Some(coredir_update::sha256_hex(&bytes))
}

/// A downloaded installer that is newer than this build and still matches the
/// SHA-256 recorded when it was downloaded. A stale download of the running
/// version (left in the profile after an earlier update) is ignored.
fn verified_installer(state: &coredir_update::UpdateState) -> Option<(String, PathBuf)> {
    let version = state.downloaded_version.clone()?;
    if cmp_version(&version, current_version()) != Ordering::Greater {
        return None;
    }
    let path = PathBuf::from(state.downloaded_path.clone()?);
    if !path.is_file() {
        return None;
    }
    let want = state
        .downloaded_sha256
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let got = file_sha256(&path)?;
    if got.eq_ignore_ascii_case(want) {
        Some((version, path))
    } else {
        None
    }
}

/// The downloaded installer from the saved state, when the file still exists,
/// is newer than this build and its SHA-256 still matches.
pub fn ready_installer(local: &Path) -> Option<(String, PathBuf)> {
    verified_installer(&load_state(&state_path(local)))
}

/// Forget the downloaded-update fields after the install handoff has started.
pub fn clear_ready(local: &Path) {
    let sp = state_path(local);
    let mut state = load_state(&sp);
    state.downloaded_version = None;
    state.downloaded_path = None;
    state.downloaded_sha256 = None;
    state.notes = None;
    let _ = save_state(&sp, &state);
}

/// Arguments for the downloaded setup: install over the app in `dir` after
/// process `pid` exits, then start the new `coredir.exe`. An isolated profile
/// (`COREDIR_LOCAL_DIR`, used by tests and bench helpers) never touches the
/// registry or the Start Menu.
pub fn install_args(dir: &Path, pid: u32, isolated_profile: bool) -> Vec<String> {
    let mut args = vec![
        "install".to_string(),
        "--dir".to_string(),
        dir.to_string_lossy().into_owned(),
        "--wait-pid".to_string(),
        pid.to_string(),
        "--launch".to_string(),
    ];
    if isolated_profile {
        args.push("--no-registry".to_string());
    }
    args
}

/// Start the downloaded installer for the update and return its path.
pub fn apply_installer(local: &Path, dir: &Path, pid: u32, isolated_profile: bool) -> Result<PathBuf, String> {
    let (_version, path) = ready_installer(local)
        .ok_or_else(|| "No downloaded update. Download it first.".to_string())?;
    let mut cmd = std::process::Command::new(&path);
    cmd.args(install_args(dir, pid, isolated_profile));
    // Detached: the installer must not hold this process's std handles (a
    // helper's stdout pipe would stay open until the new app exits).
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        cmd.creation_flags(CREATE_NEW_PROCESS_GROUP | DETACHED_PROCESS);
    }
    cmd.spawn().map_err(|e| format!("start {}: {e}", path.display()))?;
    // The installer is running now; do not offer this download again.
    clear_ready(local);
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "coredir-update-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn install_args_wait_for_this_process_and_launch() {
        let a = install_args(Path::new("C:\\Apps\\CoreDir"), 4321, false);
        assert_eq!(
            a,
            vec!["install", "--dir", "C:\\Apps\\CoreDir", "--wait-pid", "4321", "--launch"]
        );
        // An isolated profile (tests and bench helpers) never writes the registry.
        let b = install_args(Path::new("C:\\Apps\\CoreDir"), 7, true);
        assert_eq!(b.last().map(|s| s.as_str()), Some("--no-registry"));
        assert!(b.contains(&"--wait-pid".to_string()));
        assert!(b.contains(&"--launch".to_string()));
    }

    #[test]
    fn download_rejects_up_to_date_and_missing_checksum() {
        let dir = temp_dir("run");
        let manifest = dir.join("latest.json");
        // Same version: nothing to download.
        std::fs::write(
            &manifest,
            format!(r#"{{"version":"{}","url":"x.exe","sha256":"","notes":"","published":""}}"#, current_version()),
        )
        .unwrap();
        let js = run_download(manifest.to_str().unwrap(), &dir);
        assert!(js.contains("\"ok\":false") && js.contains("already up to date"), "{js}");
        // Newer version but no checksum: refused before any download.
        std::fs::write(
            &manifest,
            "{\"version\":\"9.9.9\",\"url\":\"x.exe\",\"sha256\":\"\",\"notes\":\"\",\"published\":\"\"}",
        )
        .unwrap();
        let js = run_download(manifest.to_str().unwrap(), &dir);
        assert!(js.contains("\"ok\":false") && js.contains("SHA-256"), "{js}");
        assert!(!dir.join("updates").exists(), "nothing may be written for a refused download");
        // Empty manifest source: update checks are off.
        let js = run_check("", &dir, true);
        assert!(js.contains("Update checks are off"), "{js}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ready_installer_requires_a_newer_version_and_a_valid_hash() {
        let dir = temp_dir("ready");
        let installer = dir.join("CoreDirSetup-9.9.9.exe");
        let bytes = b"fake installer bytes";
        std::fs::write(&installer, bytes).unwrap();
        let good_sha = coredir_update::sha256_hex(bytes);
        let sp = state_path(&dir);
        let mut st = coredir_update::UpdateState {
            downloaded_version: Some("9.9.9".into()),
            downloaded_path: Some(installer.to_string_lossy().into_owned()),
            downloaded_sha256: Some(good_sha.clone()),
            ..Default::default()
        };
        save_state(&sp, &st).unwrap();
        assert!(ready_installer(&dir).is_some());
        // A stale download of the running version or an older one is ignored.
        st.downloaded_version = Some(current_version().to_string());
        save_state(&sp, &st).unwrap();
        assert!(ready_installer(&dir).is_none());
        st.downloaded_version = Some("0.0.1".into());
        save_state(&sp, &st).unwrap();
        assert!(ready_installer(&dir).is_none());
        // A changed file or a missing recorded hash is refused.
        st.downloaded_version = Some("9.9.9".into());
        st.downloaded_sha256 = Some("00".repeat(32));
        save_state(&sp, &st).unwrap();
        assert!(ready_installer(&dir).is_none());
        st.downloaded_sha256 = None;
        save_state(&sp, &st).unwrap();
        assert!(ready_installer(&dir).is_none());
        // Clearing the state removes the offer but keeps the file on disk.
        st.downloaded_sha256 = Some(good_sha);
        save_state(&sp, &st).unwrap();
        assert!(ready_installer(&dir).is_some());
        clear_ready(&dir);
        assert!(ready_installer(&dir).is_none());
        assert!(installer.is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn daily_check_skip_and_forced_check_state() {
        let dir = temp_dir("check");
        let src = dir.join("latest.json");
        let manifest = r#"{"version":"0.2.0","url":"x.exe","sha256":"","notes":"n","published":"2026-12-31"}"#;
        std::fs::write(&src, manifest).unwrap();
        let source = src.to_str().unwrap();
        // The first automatic check runs; a second one on the same day is not due.
        let js = run_check(source, &dir, false);
        assert!(js.contains("\"status\":\"available\""), "{js}");
        let js = run_check(source, &dir, false);
        assert!(js.contains("\"status\":\"not-due\""), "{js}");
        // A not-due check makes no request at all: the manifest may be gone.
        std::fs::remove_file(&src).unwrap();
        let js = run_check(source, &dir, false);
        assert!(js.contains("\"status\":\"not-due\""), "{js}");
        // Skip hides the version from automatic checks but not from Check now.
        let js = run_skip(&dir, "0.2.0");
        assert!(js.contains("\"status\":\"skipped\""), "{js}");
        std::fs::write(&src, manifest).unwrap();
        let mut st = load_state(&state_path(&dir));
        st.last_check_unix = 0;
        save_state(&state_path(&dir), &st).unwrap();
        let js = run_check(source, &dir, false);
        assert!(js.contains("\"status\":\"skipped\""), "{js}");
        let js = run_check(source, &dir, true);
        assert!(js.contains("\"status\":\"available\""), "{js}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
