//! Baseline measurements for other file managers on the same PC.
//!
//! Explorer is measured through `scripts/explorer-open.ps1` (Shell.Application
//! opens a folder, UI Automation reads the status bar item count for "list ready").
//! `rustyfiles` and `Files` are measured only when found on this PC; otherwise a
//! single "not installed" status row is written.

use crate::csv::Row;
use crate::proto::MB;
use crate::sysinfo::{run_powershell, scripts_dir, SystemInfo};
use serde_json::Value;
use std::path::Path;
use std::time::Duration;

pub const EXPLORER_SCENARIOS: &[(&str, &str, usize)] = &[
    ("open-empty", "empty", 0),
    ("open-1k", "1k", 1_000),
    ("open-10k", "10k", 10_000),
    ("open-100k", "100k", 100_000),
    ("open-2k-photos", "2k-photos", 2_000),
];

fn add(
    rows: &mut Vec<Row>,
    date: &str,
    run: u32,
    target: &str,
    version: &str,
    scenario: &str,
    metric: &str,
    unit: &str,
    value: f64,
    pc: &str,
    note: &str,
) {
    rows.push(Row {
        date: date.to_string(),
        run,
        target: target.to_string(),
        version: version.to_string(),
        scenario: scenario.to_string(),
        metric: metric.to_string(),
        unit: unit.to_string(),
        value: crate::csv::round(value, 4),
        pc: pc.to_string(),
        note: note.to_string(),
    });
}

/// Look for rustyfiles / Files on this PC. Returns the exe path when found.
pub fn find_installed(product: &str) -> Option<String> {
    let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let pf = std::env::var("ProgramFiles").unwrap_or_default();
    let candidates: Vec<String> = match product {
        "rustyfiles" => vec![
            format!("{local}\\Programs\\rustyfiles\\rustyfiles.exe"),
            format!("{pf}\\rustyfiles\\rustyfiles.exe"),
            format!("{local}\\rustyfiles\\rustyfiles.exe"),
        ],
        "files" => vec![
            format!("{local}\\Programs\\Files\\Files.exe"),
            format!("{pf}\\Files\\Files.exe"),
        ],
        _ => vec![],
    };
    candidates.into_iter().find(|p| Path::new(p).is_file())
}

fn parse_last_json(text: &str) -> Result<Value, String> {
    let line = text
        .lines()
        .rev()
        .find(|l| l.trim_start().starts_with('{'))
        .ok_or_else(|| format!("script printed no JSON: {}", text.trim()))?;
    serde_json::from_str::<Value>(line).map_err(|e| format!("parse JSON: {e}: {line}"))
}

pub fn run_explorer_baseline(
    data: &Path,
    runs: u32,
    filter: &[String],
    pc: &str,
    date: &str,
    info: &SystemInfo,
) -> Result<Vec<Row>, String> {
    let script = scripts_dir().join("explorer-open.ps1");
    let version = format!(
        "explorer.exe {}",
        if info.explorer_version.is_empty() { "?" } else { &info.explorer_version }
    );
    let mut rows = Vec::new();
    for run in 1..=runs {
        for &(scenario, set, count) in EXPLORER_SCENARIOS {
            if !filter.is_empty() && !filter.iter().any(|f| f == scenario) {
                continue;
            }
            let folder = data.join(set);
            if !folder.is_dir() {
                return Err(format!("data folder missing: {} (run: coredir-bench gen)", folder.display()));
            }
            let args = vec![
                "-Path".to_string(),
                folder.to_string_lossy().into_owned(),
                "-Count".to_string(),
                count.to_string(),
                "-TimeoutMs".to_string(),
                "120000".to_string(),
            ];
            let out = run_powershell(&script, &args).map_err(|e| format!("{scenario} run {run}: {e}"))?;
            let v = parse_last_json(&out)?;
            let ok = v["ok"].as_bool().unwrap_or(false);
            if !ok {
                return Err(format!(
                    "{scenario} run {run}: Explorer never reported {count} items (ready_text='{}')",
                    v["ready_text"].as_str().unwrap_or("")
                ));
            }
            let open_ms = v["open_ms"].as_f64().unwrap_or(0.0);
            let ws_bytes = v["private_ws_bytes"].as_u64().unwrap_or(0);
            let commit_bytes = v["private_commit_bytes"].as_u64().unwrap_or(0);
            let ready_text = v["ready_text"].as_str().unwrap_or("");
            add(&mut rows, date, run, "explorer", &version, scenario, "open_ms", "ms", open_ms, pc,
                &format!("Shell.Application Open() to status bar showing the item count ('{ready_text}')"));
            if ws_bytes > 0 {
                add(&mut rows, date, run, "explorer", &version, scenario, "private_ws_mb", "MB", ws_bytes as f64 / MB, pc,
                    "explorer.exe private working set (Task Manager Memory column) 200 ms after list ready");
            }
            if commit_bytes > 0 {
                add(&mut rows, date, run, "explorer", &version, scenario, "private_commit_mb", "MB", commit_bytes as f64 / MB, pc,
                    "explorer.exe private bytes (commit)");
            }
            eprintln!("  [explorer] {scenario} run {run}: {open_ms:.0} ms, {:.1} MB", ws_bytes as f64 / MB);
            // Small pause between runs so Explorer closes cleanly.
            std::thread::sleep(Duration::from_millis(300));
        }
    }
    Ok(rows)
}

/// Status rows for products that are not installed on this PC.
pub fn not_installed_rows(products: &[&str], pc: &str, date: &str, note: &str) -> Vec<Row> {
    let mut rows = Vec::new();
    for &p in products {
        add(
            &mut rows,
            date,
            0,
            p,
            "not installed",
            "status",
            "installed",
            "bool",
            0.0,
            pc,
            note,
        );
    }
    rows
}
