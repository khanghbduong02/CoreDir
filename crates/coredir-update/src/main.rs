//! `coredir-update` — command-line front end of the CoreDir update engine.
//! It is also the reference for the app wiring: check on start when a day
//! passed, offer the version unless skipped, download in the background,
//! install on exit.

use coredir_update::{
    check_due, download_installer, evaluate, fetch_manifest, load_state, mark_checked, now_unix,
    save_state, skip_version, CheckStatus,
};
use std::path::PathBuf;

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
}

fn usage() {
    println!(
        "coredir-update — CoreDir auto-update engine\n\
         Usage:\n\
         \x20 coredir-update check --manifest <file|url> --current <version> [--state <file>]\n\
         \x20                        [--force] [--now <unix>]\n\
         \x20 coredir-update skip --version <version> [--state <file>]\n\
         \x20 coredir-update download --manifest <file|url> [--dest <folder>] [--state <file>]\n\
         The manifest is JSON: {{\"version\",\"url\",\"sha256\",\"notes\",\"published\"}}.\n\
         An automatic check runs at most once a day unless --force is given.\n\
         The app window does not call this engine yet; use it from scripts."
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(|s| s.as_str()).unwrap_or("");
    if cmd.is_empty() || cmd == "--help" || cmd == "-h" {
        usage();
        return;
    }
    let state_path = arg(&args, "--state").map(PathBuf::from);
    let run = || -> Result<i32, String> {
        match cmd {
            "check" => {
                let source = arg(&args, "--manifest").ok_or("check needs --manifest")?;
                let current = arg(&args, "--current").ok_or("check needs --current")?;
                let force = args.iter().any(|a| a == "--force");
                let now = arg(&args, "--now")
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or_else(now_unix);
                let manifest = fetch_manifest(&source)?;
                let mut state = state_path
                    .as_deref()
                    .map(load_state)
                    .unwrap_or_default();
                let due = force || check_due(now, &state);
                let result = evaluate(&manifest, &current, &state, due);
                if due {
                    mark_checked(&mut state, now);
                    if let Some(p) = &state_path {
                        save_state(p, &state)?;
                    }
                }
                println!("{}", result.as_json());
                Ok(match result.status {
                    CheckStatus::Available => 0,
                    CheckStatus::UpToDate | CheckStatus::Skipped | CheckStatus::NotDue => 1,
                })
            }
            "skip" => {
                let version = arg(&args, "--version").ok_or("skip needs --version")?;
                let p = state_path.ok_or("skip needs --state")?;
                let mut state = load_state(&p);
                skip_version(&mut state, &version);
                save_state(&p, &state)?;
                println!("skipped version {version}");
                Ok(0)
            }
            "download" => {
                let source = arg(&args, "--manifest").ok_or("download needs --manifest")?;
                let manifest = fetch_manifest(&source)?;
                let dest = arg(&args, "--dest")
                    .map(PathBuf::from)
                    .unwrap_or_else(std::env::temp_dir);
                let path = download_installer(&manifest, &source, &dest)?;
                if let Some(p) = &state_path {
                    let mut state = load_state(p);
                    state.downloaded_version = Some(manifest.version.clone());
                    state.downloaded_path = Some(path.to_string_lossy().into_owned());
                    state.downloaded_sha256 =
                        Some(manifest.sha256.trim().to_ascii_lowercase());
                    state.notes = Some(manifest.notes.clone());
                    save_state(p, &state)?;
                }
                println!(
                    "downloaded {} ({}) -> {}",
                    manifest.version,
                    manifest.url,
                    path.display()
                );
                Ok(0)
            }
            other => Err(format!("unknown command: {other}")),
        }
    };
    match run() {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(2);
        }
    }
}
