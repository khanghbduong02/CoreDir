//! Gate evaluation (Phase 0 exit gate, Phase 1A gate, Phase 1B gate).
//! Report rendering lives in `report.rs`.

use crate::compare;
use crate::csv::{median, read_rows, Row};
use crate::phase2d::{
    ARCHIVE_CORRUPT_LIMIT_MS, ARCHIVE_EXTRACT_BYTES, ARCHIVE_EXTRACT_LIMIT_MS,
    ARCHIVE_MANAGER_RAM_MB, ARCHIVE_OPEN_LIMIT_MS, ARCHIVE_TENK_ROOT_ROWS,
};
use crate::phase3::{PHASE3A, PHASE3B, PHASE3C, PHASE3D};
use crate::scenarios::ScenarioDef;
use std::path::Path;

pub const OPEN_LIMIT_MS: f64 = 70.0;
pub const RAM_FULL_MB: f64 = 35.0;
pub const RAM_WORK_MB: f64 = 50.0;

// Phase 1A gate limits (build plan milestone 1A).
pub const EMPTY_RAM_LIMIT_MB: f64 = 22.0;
pub const COLD_EMPTY_LIMIT_MS: f64 = 120.0;
pub const IDLE_CPU_LIMIT_PCT: f64 = 0.0;

// Phase 1B gate limits (build plan milestone 1B).
pub const COLD_100K_LIMIT_MS: f64 = 160.0;
pub const PAINTED_ROWS_MIN: f64 = 30.0;
pub const PAINTED_ROWS_MAX: f64 = 50.0;

// Phase 1C gate limits (build plan milestone 1C).
// Empty window <= 22 MB reuses EMPTY_RAM_LIMIT_MB.
pub const TAB_DELTA_LIMIT_MB: f64 = 2.0;
pub const TABS_OPEN_9_LIMIT_MS: f64 = 200.0;
pub const TAB_CYCLES_GROWTH_LIMIT_MB: f64 = 2.0;

// Phase 1D gate limits (build plan milestone 1D).
pub const ICON_CACHE_LIMIT_MB: f64 = 4.0;
pub const ICON_EVICTIONS_MIN: f64 = 300.0;
pub const MENU_LIMIT_MS: f64 = 60.0;
pub const MENU_HANDLERS_MIN: f64 = 20.0;
pub const HANG_LIMIT_MS: f64 = 2000.0;
pub const PING_LIMIT_MS: f64 = 100.0;
pub const PHOTOS_5K_LIMIT_MS: f64 = 120.0;
pub const PHOTOS_5K_ROWS: f64 = 5000.0;

// Phase 1E gate limits (build plan milestone 1E).
pub const COPY_10K_LIMIT_MS: f64 = 800.0;
pub const COPY_10K_FILES: f64 = 10_000.0;
pub const COPY_10K_BYTES: f64 = 40_960_000.0;
pub const COPY_LARGE_LIMIT_MS: f64 = 1300.0;
pub const COPY_LARGE_BYTES: f64 = 4_617_089_024.0;
pub const DELETE_20K_LIMIT_MS: f64 = 500.0;
pub const UNDO_20K_LIMIT_MS: f64 = 2000.0;
pub const DELETE_FILES: f64 = 20_000.0;
pub const KILL_COUNT: f64 = 20.0;

// Phase 1F gate limits (build plan milestone 1F).
pub const HELPER_IDLE_LIMIT_MB: f64 = 6.0;

// Phase 2A gate limits (build plan milestone 2A).
pub const INDEX_QUERY_LIMIT_MS: f64 = 20.0;
pub const INDEX_TYPE_LIMIT_MS: f64 = 50.0;
pub const INDEX_RAM_LIMIT_MB: f64 = 6.0;
pub const INDEX_5M_ENTRIES: f64 = 5_000_000.0;
pub const INDEX_1M_ENTRIES: f64 = 1_000_000.0;
pub const INDEX_BUILD_1M_SCAN_MS: f64 = 60_000.0;
pub const INDEX_BUILD_1M_ADMIN_MS: f64 = 5_000.0;
pub const INDEX_LIVE_MS: f64 = 1_000.0;
/// Address-bar folder completion limit (last key to shown folders, D-097).
pub const INDEX_AC_MS: f64 = 50.0;
/// App start-up index catch-up and first found result limit (D-097).
pub const INDEX_STARTUP_MS: f64 = 1_000.0;
/// UI round-trip limit while the index worker rebuilds a snapshot (D-097).
pub const INDEX_UI_PING_MS: f64 = 200.0;

// Phase 2B gate limits (build plan milestone 2B).
pub const INDEX_FILTER_LIMIT_MS: f64 = 40.0;
/// "No UI hitch while typing" in measurable form: last key to painted results.
pub const SEARCH_TYPE_LIMIT_MS: f64 = 100.0;
pub const SEARCH_RAM_LIMIT_MB: f64 = 35.0;
pub const SEARCH_ROWS: f64 = 10_000.0;

// Phase 2C gate limits (build plan milestone 2C).
pub const PREVIEW_IMAGE_LIMIT_MS: f64 = 100.0;
pub const PREVIEW_VIDEO_LIMIT_MS: f64 = 200.0;
pub const PREVIEW_TEXT_LIMIT_MS: f64 = 50.0;
pub const PREVIEW_PDF_LIMIT_MS: f64 = 300.0;
pub const PREVIEW_MANAGER_RAM_MB: f64 = 35.0;
pub const PREVIEW_HELPER_RAM_MB: f64 = 120.0;
pub const PREVIEW_CYCLES: f64 = 50.0;
pub const PREVIEW_FORMATS: f64 = 6.0;
pub const PREVIEW_IDLE_MS: f64 = 60_000.0;

/// True when `v` is a real (non-negative, i.e. reported) value within `lo..=hi`.
fn in_range(v: f64, lo: f64, hi: f64) -> bool {
    v >= lo && v <= hi
}

/// True when a reported value equals the expected constant (missing = -1 fails).
fn equals(v: f64, want: f64) -> bool {
    v >= 0.0 && (v - want).abs() < 1e-6
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Verdict {
    Pass,
    PassWithWork,
    Stop,
}

impl Verdict {
    pub fn as_str(&self) -> &'static str {
        match self {
            Verdict::Pass => "PASS",
            Verdict::PassWithWork => "PASS WITH WORK",
            Verdict::Stop => "STOP",
        }
    }
}

#[derive(Debug)]
pub struct GateResult {
    pub open_ms: f64,
    pub open_runs: usize,
    pub ram_mb: f64,
    pub ram_runs: usize,
    pub verdict: Verdict,
}

/// Metric values of one scenario. When `version_prefix` is set, only rows of
/// versions with that prefix count (the Phase 0 and Phase 1B scenario names
/// `open-100k-warm` and `ram-100k` overlap).
pub fn values(rows: &[Row], target: &str, scenario: &str, metric: &str) -> Vec<f64> {
    rows.iter()
        .filter(|r| r.target == target && r.scenario == scenario && r.metric == metric)
        .map(|r| r.value)
        .collect()
}

/// Evaluate the Phase 0 exit gate from CSV rows.
pub fn evaluate_phase0(rows: &[Row], min_runs: usize) -> Result<GateResult, String> {
    let open = values(rows, "coredir", "open-100k-warm", "open_ms");
    let ram = values(rows, "coredir", "ram-100k", "private_ws_mb");
    if open.is_empty() {
        return Err("no coredir rows for open-100k-warm / open_ms in CSV".into());
    }
    if ram.is_empty() {
        return Err("no coredir rows for ram-100k / private_ws_mb in CSV".into());
    }
    if open.len() < min_runs {
        return Err(format!(
            "open-100k-warm has {} run(s); the gate needs at least {min_runs}",
            open.len()
        ));
    }
    if ram.len() < min_runs {
        return Err(format!(
            "ram-100k has {} run(s); the gate needs at least {min_runs}",
            ram.len()
        ));
    }
    let open_ms = median(&open).unwrap();
    let ram_mb = median(&ram).unwrap();
    let open_ok = open_ms <= OPEN_LIMIT_MS;
    let ram_full = ram_mb <= RAM_FULL_MB;
    let ram_ok = ram_mb <= RAM_WORK_MB;
    let verdict = if open_ok && ram_full {
        Verdict::Pass
    } else if open_ok && ram_ok {
        Verdict::PassWithWork
    } else {
        Verdict::Stop
    };
    Ok(GateResult {
        open_ms,
        open_runs: open.len(),
        ram_mb,
        ram_runs: ram.len(),
        verdict,
    })
}

#[derive(Debug)]
pub struct Gate1aResult {
    pub empty_ram_mb: f64,
    pub ram_runs: usize,
    pub cold_open_ms: f64,
    pub cold_runs: usize,
    pub idle_cpu_pct: f64,
    pub cpu_runs: usize,
    pub verdict: Verdict,
}

fn values_v(
    rows: &[Row],
    target: &str,
    scenario: &str,
    metric: &str,
    version_prefix: Option<&str>,
) -> Vec<f64> {
    rows.iter()
        .filter(|r| {
            r.target == target
                && r.scenario == scenario
                && r.metric == metric
                && version_prefix.map_or(true, |p| r.version.starts_with(p))
        })
        .map(|r| r.value)
        .collect()
}

fn gate_series(
    rows: &[Row],
    scenario: &str,
    metric: &str,
    min_runs: usize,
) -> Result<(f64, usize), String> {
    gate_series_v(rows, scenario, metric, min_runs, None)
}

fn gate_series_v(
    rows: &[Row],
    scenario: &str,
    metric: &str,
    min_runs: usize,
    version_prefix: Option<&str>,
) -> Result<(f64, usize), String> {
    let v = values_v(rows, "coredir", scenario, metric, version_prefix);
    if v.is_empty() {
        return Err(format!("no coredir rows for {scenario} / {metric} in CSV"));
    }
    if v.len() < min_runs {
        return Err(format!(
            "{scenario} / {metric} has {} run(s); the gate needs at least {min_runs}",
            v.len()
        ));
    }
    Ok((median(&v).unwrap(), v.len()))
}

/// Evaluate the Phase 1A gate from CSV rows:
/// empty window private memory <= 22 MB, cold empty open <= 120 ms, idle CPU == 0%.
pub fn evaluate_phase1a(rows: &[Row], min_runs: usize) -> Result<Gate1aResult, String> {
    let (empty_ram_mb, ram_runs) = gate_series(rows, "idle-empty", "private_ws_mb", min_runs)?;
    let (cold_open_ms, cold_runs) = gate_series(rows, "open-empty-cold", "open_ms", min_runs)?;
    let (idle_cpu_pct, cpu_runs) = gate_series(rows, "idle-empty", "cpu_pct", min_runs)?;
    let pass = empty_ram_mb <= EMPTY_RAM_LIMIT_MB
        && cold_open_ms <= COLD_EMPTY_LIMIT_MS
        && idle_cpu_pct <= IDLE_CPU_LIMIT_PCT;
    Ok(Gate1aResult {
        empty_ram_mb,
        ram_runs,
        cold_open_ms,
        cold_runs,
        idle_cpu_pct,
        cpu_runs,
        verdict: if pass { Verdict::Pass } else { Verdict::Stop },
    })
}

#[derive(Debug)]
pub struct Gate1bResult {
    pub open_ms: f64,
    pub open_runs: usize,
    pub cold_ms: f64,
    pub cold_runs: usize,
    pub ram_mb: f64,
    pub ram_runs: usize,
    pub painted_rows: f64,
    pub max_painted_rows: f64,
    pub paint_runs: usize,
    pub verdict: Verdict,
}

/// Evaluate the Phase 1B gate from CSV rows (rows of `coredir` versions only):
/// 100,000 files open warm <= 70 ms; cold <= 160 ms; RAM <= 35 MB; painted
/// rows per frame in 30..=50 and the session maximum <= 50.
pub fn evaluate_phase1b(rows: &[Row], min_runs: usize) -> Result<Gate1bResult, String> {
    let v = Some("coredir ");
    let (open_ms, open_runs) = gate_series_v(rows, "open-100k-warm", "open_ms", min_runs, v)?;
    let (cold_ms, cold_runs) = gate_series_v(rows, "open-100k-cold", "open_ms", min_runs, v)?;
    let (ram_mb, ram_runs) = gate_series_v(rows, "ram-100k", "private_ws_mb", min_runs, v)?;
    let (painted_rows, paint_runs) = gate_series_v(rows, "scroll-100k", "painted_rows", min_runs, v)?;
    let (max_painted_rows, max_runs) = gate_series_v(rows, "scroll-100k", "max_painted_rows", min_runs, v)?;
    if max_runs < min_runs {
        return Err(format!(
            "scroll-100k / max_painted_rows has {max_runs} run(s); the gate needs at least {min_runs}"
        ));
    }
    let pass = open_ms <= OPEN_LIMIT_MS
        && cold_ms <= COLD_100K_LIMIT_MS
        && ram_mb <= RAM_FULL_MB
        && (PAINTED_ROWS_MIN..=PAINTED_ROWS_MAX).contains(&painted_rows)
        && max_painted_rows <= PAINTED_ROWS_MAX;
    Ok(Gate1bResult {
        open_ms,
        open_runs,
        cold_ms,
        cold_runs,
        ram_mb,
        ram_runs,
        painted_rows,
        max_painted_rows,
        paint_runs,
        verdict: if pass { Verdict::Pass } else { Verdict::Stop },
    })
}

/// Evaluate the Phase 1C gate from CSV rows: empty window private memory
/// <= 22 MB; one extra tab on 100,000 rows adds <= 2 MB; 9 extra tabs open
/// in <= 200 ms; 50 open/close tab cycles grow private memory by <= 2 MB.
pub fn evaluate_phase1c(rows: &[Row], min_runs: usize) -> Result<Gate1cResult, String> {
    let (empty_ram_mb, empty_runs) = gate_series(rows, "empty-window", "private_ws_mb", min_runs)?;
    let (tab_delta_mb, tab_runs) = gate_series(rows, "tab-extra-ram", "tab_delta_mb", min_runs)?;
    let (tabs_open_ms, open_runs) = gate_series(rows, "tabs-open-9", "tabs_open_ms", min_runs)?;
    let (memory_growth_mb, cycle_runs) = gate_series(rows, "tab-cycles-50", "memory_growth_mb", min_runs)?;
    let pass = empty_ram_mb <= EMPTY_RAM_LIMIT_MB
        && tab_delta_mb <= TAB_DELTA_LIMIT_MB
        && tabs_open_ms <= TABS_OPEN_9_LIMIT_MS
        && memory_growth_mb <= TAB_CYCLES_GROWTH_LIMIT_MB;
    Ok(Gate1cResult {
        empty_ram_mb,
        empty_runs,
        tab_delta_mb,
        tab_runs,
        tabs_open_ms,
        open_runs,
        memory_growth_mb,
        cycle_runs,
        verdict: if pass { Verdict::Pass } else { Verdict::Stop },
    })
}

pub fn cmd_gate(csv: &Path, min_runs: usize, phase: &str, baseline_dir: &Path) -> i32 {
    if phase == "1" {
        return cmd_gate_phase1(csv, min_runs, baseline_dir);
    }
    let rows = match read_rows(csv) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("gate: {e}");
            return 2;
        }
    };
    let code = match phase {
        "0" => cmd_gate_phase0(csv, &rows, min_runs),
        "1a" => cmd_gate_phase1a(csv, &rows, min_runs),
        "1b" => cmd_gate_phase1b(csv, &rows, min_runs),
        "1c" => cmd_gate_phase1c(csv, &rows, min_runs),
        "1d" => cmd_gate_phase1d(csv, &rows, min_runs),
        "1e" => cmd_gate_phase1e(csv, &rows, min_runs),
        "1f" => cmd_gate_phase1f(csv, &rows, min_runs),
        "2a" => cmd_gate_phase2a(csv, &rows, min_runs),
        "2b" => cmd_gate_phase2b(csv, &rows, min_runs),
        "2c" => cmd_gate_phase2c(csv, &rows, min_runs),
        "2d" => cmd_gate_phase2d(csv, &rows, min_runs),
        "3a" => cmd_gate_phase3(csv, &rows, min_runs, "3a"),
        "3b" => cmd_gate_phase3(csv, &rows, min_runs, "3b"),
        "3c" => cmd_gate_phase3(csv, &rows, min_runs, "3c"),
        "3d" => cmd_gate_phase3(csv, &rows, min_runs, "3d"),
        other => {
            eprintln!("gate: unknown phase '{other}' (use 0, 1a, 1b, 1c, 1d, 1e, 1f, 2a, 2b, 2c, 2d, 3a, 3b, 3c, 3d or 1)");
            2
        }
    };
    let baselines = compare::load(baseline_dir);
    compare::print_comparison(&rows, &baselines);
    code
}

// --------------------------------------------------- Phase 1D / 1E / 1F ---

#[derive(Debug)]
pub struct Gate1dResult {
    pub icon_cache_mb: f64,
    pub icon_cache_after_flood_mb: f64,
    pub icon_evictions_after_flood: f64,
    pub icons_loaded: f64,
    pub menu_ms: f64,
    pub menu_items: f64,
    pub real_menu_ms: f64,
    pub real_menu_ok: f64,
    pub hang_caught_ms: f64,
    pub ping_max_ms: f64,
    pub menu_fallback: f64,
    pub photos_open_ms: f64,
    pub photos_rows: f64,
    pub photos_painted_rows: f64,
    pub menu_runs: usize,
    pub hang_runs: usize,
    pub photo_runs: usize,
    pub verdict: Verdict,
}

/// Evaluate the Phase 1D gate from CSV rows: icon cache <= 4 MB (before and
/// after 800 synthetic icons are flooded through the LRU cache, with
/// evictions); a menu with 20 handlers opens in <= 60 ms and the real system
/// menu builds in <= 60 ms; a hung handler is caught in <= 2 s while the
/// window keeps answering (worst STATUS round trip <= 100 ms); a folder with
/// 5,000 photos opens warm in <= 120 ms with painted rows in 1..=50.
pub fn evaluate_phase1d(rows: &[Row], min_runs: usize) -> Result<Gate1dResult, String> {
    let (icon_cache_mb, _) = gate_series(rows, "icon-cache", "icon_cache_mb", min_runs)?;
    let (icon_cache_after_flood_mb, _) = gate_series(rows, "icon-cache", "icon_cache_mb_after_flood", min_runs)?;
    let (icon_evictions_after_flood, _) = gate_series(rows, "icon-cache", "icon_evictions_after_flood", min_runs)?;
    let (icons_loaded, _) = gate_series(rows, "icon-cache", "icons_loaded", min_runs)?;
    let (menu_ms, menu_runs) = gate_series(rows, "menu-20", "menu_ms", min_runs)?;
    let (menu_items, _) = gate_series(rows, "menu-20", "menu_items", min_runs)?;
    let (real_menu_ms, _) = gate_series(rows, "menu-20", "real_menu_ms", min_runs)?;
    let (real_menu_ok, _) = gate_series(rows, "menu-20", "real_menu_ok", min_runs)?;
    let (hang_caught_ms, hang_runs) = gate_series(rows, "menu-hang", "hang_caught_ms", min_runs)?;
    let (ping_max_ms, _) = gate_series(rows, "menu-hang", "ping_max_ms", min_runs)?;
    let (menu_fallback, _) = gate_series(rows, "menu-hang", "menu_fallback", min_runs)?;
    let (photos_open_ms, photo_runs) = gate_series(rows, "photos-5k-warm", "open_ms", min_runs)?;
    let (photos_rows, _) = gate_series(rows, "photos-5k-warm", "rows", min_runs)?;
    let (photos_painted_rows, _) = gate_series(rows, "photos-5k-warm", "painted_rows", min_runs)?;
    let pass = in_range(icon_cache_mb, 0.0, ICON_CACHE_LIMIT_MB)
        && in_range(icon_cache_after_flood_mb, 0.0, ICON_CACHE_LIMIT_MB)
        && icon_evictions_after_flood >= ICON_EVICTIONS_MIN
        && icons_loaded >= 1.0
        && in_range(menu_ms, 0.0, MENU_LIMIT_MS)
        && menu_items >= MENU_HANDLERS_MIN
        && in_range(real_menu_ms, 0.0, MENU_LIMIT_MS)
        && equals(real_menu_ok, 1.0)
        && in_range(hang_caught_ms, 0.0, HANG_LIMIT_MS)
        && in_range(ping_max_ms, 0.0, PING_LIMIT_MS)
        && equals(menu_fallback, 1.0)
        && in_range(photos_open_ms, 0.0, PHOTOS_5K_LIMIT_MS)
        && equals(photos_rows, PHOTOS_5K_ROWS)
        && in_range(photos_painted_rows, 1.0, PAINTED_ROWS_MAX);
    Ok(Gate1dResult {
        icon_cache_mb,
        icon_cache_after_flood_mb,
        icon_evictions_after_flood,
        icons_loaded,
        menu_ms,
        menu_items,
        real_menu_ms,
        real_menu_ok,
        hang_caught_ms,
        ping_max_ms,
        menu_fallback,
        photos_open_ms,
        photos_rows,
        photos_painted_rows,
        menu_runs,
        hang_runs,
        photo_runs,
        verdict: if pass { Verdict::Pass } else { Verdict::Stop },
    })
}

#[derive(Debug)]
pub struct Gate1eResult {
    pub copy_ms: f64,
    pub copy_ok: f64,
    pub copy_failed: f64,
    pub copy_files: f64,
    pub copy_bytes: f64,
    pub copy_disk_files: f64,
    pub copy_attrs_ok: f64,
    pub copy_times_ok: f64,
    pub large_ms: f64,
    pub large_ok: f64,
    pub large_failed: f64,
    pub large_bytes: f64,
    pub large_size_ok: f64,
    pub large_content_ok: f64,
    pub large_attrs_ok: f64,
    pub large_times_ok: f64,
    pub delete_ms: f64,
    pub undo_ms: f64,
    pub deleted_files: f64,
    pub restored_files: f64,
    pub files_back: f64,
    pub delete_failed: f64,
    pub delete_ok: f64,
    pub undo_failed: f64,
    pub undo_ok: f64,
    pub kills: f64,
    pub kill_pass: f64,
    pub bad_files: f64,
    pub broken_journal: f64,
    pub restore_bad: f64,
    pub runs: usize,
    pub verdict: Verdict,
}

/// Evaluate the Phase 1E gate from CSV rows: copy 10,000 small files in
/// <= 0.8 s; copy one 4.3 GiB file in <= 1.30 s; recycle 20,000 files in
/// <= 0.5 s and undo them in <= 2 s; 20 forced kills leave no bad file, no
/// broken journal entry and all sources restored.
pub fn evaluate_phase1e(rows: &[Row], min_runs: usize) -> Result<Gate1eResult, String> {
    let (copy_ms, runs) = gate_series(rows, "copy-10k", "copy_ms", min_runs)?;
    let (copy_ok, _) = gate_series(rows, "copy-10k", "ok", min_runs)?;
    let (copy_failed, _) = gate_series(rows, "copy-10k", "failed", min_runs)?;
    let (copy_files, _) = gate_series(rows, "copy-10k", "files_ok", min_runs)?;
    let (copy_bytes, _) = gate_series(rows, "copy-10k", "bytes_ok", min_runs)?;
    let (copy_disk_files, _) = gate_series(rows, "copy-10k", "disk_files", min_runs)?;
    let (copy_attrs_ok, _) = gate_series(rows, "copy-10k", "attrs_ok", min_runs)?;
    let (copy_times_ok, _) = gate_series(rows, "copy-10k", "times_ok", min_runs)?;
    let (large_ms, _) = gate_series(rows, "copy-large", "copy_ms", min_runs)?;
    let (large_ok, _) = gate_series(rows, "copy-large", "ok", min_runs)?;
    let (large_failed, _) = gate_series(rows, "copy-large", "failed", min_runs)?;
    let (large_bytes, _) = gate_series(rows, "copy-large", "bytes_ok", min_runs)?;
    let (large_size_ok, _) = gate_series(rows, "copy-large", "size_ok", min_runs)?;
    let (large_content_ok, _) = gate_series(rows, "copy-large", "content_ok", min_runs)?;
    let (large_attrs_ok, _) = gate_series(rows, "copy-large", "attrs_ok", min_runs)?;
    let (large_times_ok, _) = gate_series(rows, "copy-large", "times_ok", min_runs)?;
    let (delete_ms, _) = gate_series(rows, "delete-20k", "delete_ms", min_runs)?;
    let (undo_ms, _) = gate_series(rows, "delete-20k", "undo_ms", min_runs)?;
    let (deleted_files, _) = gate_series(rows, "delete-20k", "files_deleted", min_runs)?;
    let (restored_files, _) = gate_series(rows, "delete-20k", "files_restored", min_runs)?;
    let (files_back, _) = gate_series(rows, "delete-20k", "files_back", min_runs)?;
    let (delete_failed, _) = gate_series(rows, "delete-20k", "failed", min_runs)?;
    let (delete_ok, _) = gate_series(rows, "delete-20k", "delete_ok", min_runs)?;
    let (undo_failed, _) = gate_series(rows, "delete-20k", "undo_failed", min_runs)?;
    let (undo_ok, _) = gate_series(rows, "delete-20k", "undo_ok", min_runs)?;
    let (kills, _) = gate_series(rows, "kill-safety", "kills", min_runs)?;
    let (kill_pass, _) = gate_series(rows, "kill-safety", "kill_pass", min_runs)?;
    let (bad_files, _) = gate_series(rows, "kill-safety", "bad_files", min_runs)?;
    let (broken_journal, _) = gate_series(rows, "kill-safety", "broken_journal", min_runs)?;
    let (restore_bad, _) = gate_series(rows, "kill-safety", "restore_bad", min_runs)?;
    let copy_good = in_range(copy_ms, 0.0, COPY_10K_LIMIT_MS)
        && equals(copy_ok, 1.0)
        && copy_failed == 0.0
        && equals(copy_files, COPY_10K_FILES)
        && equals(copy_bytes, COPY_10K_BYTES)
        && equals(copy_disk_files, COPY_10K_FILES)
        && equals(copy_attrs_ok, 1.0)
        && equals(copy_times_ok, 1.0);
    let large_good = in_range(large_ms, 0.0, COPY_LARGE_LIMIT_MS)
        && equals(large_ok, 1.0)
        && large_failed == 0.0
        && equals(large_bytes, COPY_LARGE_BYTES)
        && equals(large_size_ok, 1.0)
        && equals(large_content_ok, 1.0)
        && equals(large_attrs_ok, 1.0)
        && equals(large_times_ok, 1.0);
    let delete_good = in_range(delete_ms, 0.0, DELETE_20K_LIMIT_MS)
        && equals(delete_ok, 1.0)
        && in_range(undo_ms, 0.0, UNDO_20K_LIMIT_MS)
        && equals(deleted_files, DELETE_FILES)
        && equals(restored_files, DELETE_FILES)
        && equals(files_back, DELETE_FILES)
        && delete_failed == 0.0
        && undo_failed == 0.0
        && equals(undo_ok, 1.0);
    let kill_good = equals(kill_pass, 1.0)
        && equals(kills, KILL_COUNT)
        && bad_files == 0.0
        && broken_journal == 0.0
        && restore_bad == 0.0;
    let pass = copy_good && large_good && delete_good && kill_good;
    Ok(Gate1eResult {
        copy_ms,
        copy_ok,
        copy_failed,
        copy_files,
        copy_bytes,
        copy_disk_files,
        copy_attrs_ok,
        copy_times_ok,
        large_ms,
        large_ok,
        large_failed,
        large_bytes,
        large_size_ok,
        large_content_ok,
        large_attrs_ok,
        large_times_ok,
        delete_ms,
        undo_ms,
        deleted_files,
        restored_files,
        files_back,
        delete_failed,
        delete_ok,
        undo_failed,
        undo_ok,
        kills,
        kill_pass,
        bad_files,
        broken_journal,
        restore_bad,
        runs,
        verdict: if pass { Verdict::Pass } else { Verdict::Stop },
    })
}

#[derive(Debug)]
pub struct Gate1fResult {
    pub helper_ws_mb: f64,
    pub helper_exit: f64,
    pub helper_left: f64,
    pub runs: usize,
    pub verdict: Verdict,
}

/// Evaluate the Phase 1F warm-helper check: helper private memory <= 6 MB,
/// it exits by itself after its idle timeout, and no process is left.
pub fn evaluate_phase1f(rows: &[Row], min_runs: usize) -> Result<Gate1fResult, String> {
    let (helper_ws_mb, runs) = gate_series(rows, "helper-idle", "helper_ws_mb", min_runs)?;
    let (helper_exit, _) = gate_series(rows, "helper-idle", "helper_exit", min_runs)?;
    let (helper_left, _) = gate_series(rows, "helper-idle", "helper_left", min_runs)?;
    let pass = in_range(helper_ws_mb, 0.0, HELPER_IDLE_LIMIT_MB)
        && equals(helper_exit, 1.0)
        && helper_left == 0.0;
    Ok(Gate1fResult {
        helper_ws_mb,
        helper_exit,
        helper_left,
        runs,
        verdict: if pass { Verdict::Pass } else { Verdict::Stop },
    })
}

fn pf(ok: bool) -> &'static str {
    if ok {
        "PASS"
    } else {
        "FAIL"
    }
}

/// Print the Phase 1D gate lines. Returns the overall pass state.
pub fn report_phase1d(rows: &[Row], min_runs: usize) -> Result<bool, String> {
    let res = evaluate_phase1d(rows, min_runs)?;
    let cache_ok = in_range(res.icon_cache_mb, 0.0, ICON_CACHE_LIMIT_MB);
    let flood_ok = in_range(res.icon_cache_after_flood_mb, 0.0, ICON_CACHE_LIMIT_MB)
        && res.icon_evictions_after_flood >= ICON_EVICTIONS_MIN
        && res.icons_loaded >= 1.0;
    println!(
        "  icon cache <= {:.0} MB: median {:.2} MB open, {:.2} MB after 800-icon flood ({} evictions, {} real icons) -> {}",
        ICON_CACHE_LIMIT_MB,
        res.icon_cache_mb,
        res.icon_cache_after_flood_mb,
        res.icon_evictions_after_flood,
        res.icons_loaded,
        pf(cache_ok && flood_ok)
    );
    let menu_ok = in_range(res.menu_ms, 0.0, MENU_LIMIT_MS) && res.menu_items >= MENU_HANDLERS_MIN;
    println!(
        "  menu with 20 handlers opens <= {:.0} ms: median {:.2} ms ({} items, {} runs) -> {}",
        MENU_LIMIT_MS, res.menu_ms, res.menu_items, res.menu_runs, pf(menu_ok)
    );
    let real_ok = in_range(res.real_menu_ms, 0.0, MENU_LIMIT_MS) && equals(res.real_menu_ok, 1.0);
    println!(
        "  real system menu builds <= {:.0} ms: median {:.2} ms (built: {}) -> {}",
        MENU_LIMIT_MS, res.real_menu_ms, res.real_menu_ok, pf(real_ok)
    );
    let hang_ok = in_range(res.hang_caught_ms, 0.0, HANG_LIMIT_MS)
        && in_range(res.ping_max_ms, 0.0, PING_LIMIT_MS)
        && equals(res.menu_fallback, 1.0);
    println!(
        "  hung handler caught <= {:.0} ms, window stays responsive (ping <= {:.0} ms): median {:.1} ms catch, fallback {}, ping max {:.2} ms ({} runs) -> {}",
        HANG_LIMIT_MS, PING_LIMIT_MS, res.hang_caught_ms, res.menu_fallback, res.ping_max_ms, res.hang_runs, pf(hang_ok)
    );
    let photos_ok = in_range(res.photos_open_ms, 0.0, PHOTOS_5K_LIMIT_MS)
        && equals(res.photos_rows, PHOTOS_5K_ROWS)
        && in_range(res.photos_painted_rows, 1.0, PAINTED_ROWS_MAX);
    println!(
        "  5,000 photos open warm <= {:.0} ms: median {:.2} ms ({} rows, {} painted, {} runs) -> {}",
        PHOTOS_5K_LIMIT_MS, res.photos_open_ms, res.photos_rows, res.photos_painted_rows, res.photo_runs, pf(photos_ok)
    );
    println!("PHASE 1D GATE: {}", res.verdict.as_str());
    Ok(res.verdict == Verdict::Pass)
}

/// Print the Phase 1E gate lines. Returns the overall pass state.
pub fn report_phase1e(rows: &[Row], min_runs: usize) -> Result<bool, String> {
    let res = evaluate_phase1e(rows, min_runs)?;
    let copy_ok = in_range(res.copy_ms, 0.0, COPY_10K_LIMIT_MS)
        && equals(res.copy_ok, 1.0)
        && res.copy_failed == 0.0
        && equals(res.copy_files, COPY_10K_FILES)
        && equals(res.copy_bytes, COPY_10K_BYTES)
        && equals(res.copy_disk_files, COPY_10K_FILES)
        && equals(res.copy_attrs_ok, 1.0)
        && equals(res.copy_times_ok, 1.0);
    println!(
        "  copy 10,000 small files <= {:.0} ms: median {:.2} ms ({} files, {:.0} bytes, failed {}, ok {}, attrs ok {}, times ok {}, {} runs) -> {}",
        COPY_10K_LIMIT_MS, res.copy_ms, res.copy_files, res.copy_bytes, res.copy_failed, res.copy_ok, res.copy_attrs_ok, res.copy_times_ok, res.runs, pf(copy_ok)
    );
    let large_ok = in_range(res.large_ms, 0.0, COPY_LARGE_LIMIT_MS)
        && equals(res.large_ok, 1.0)
        && res.large_failed == 0.0
        && equals(res.large_bytes, COPY_LARGE_BYTES)
        && equals(res.large_size_ok, 1.0)
        && equals(res.large_content_ok, 1.0)
        && equals(res.large_attrs_ok, 1.0)
        && equals(res.large_times_ok, 1.0);
    println!(
        "  copy one 4.3 GiB file <= {:.0} ms: median {:.2} ms ({:.0} bytes, size ok {}, content ok {}, attrs ok {}, times ok {}, failed {}, ok {}) -> {}",
        COPY_LARGE_LIMIT_MS, res.large_ms, res.large_bytes, res.large_size_ok, res.large_content_ok, res.large_attrs_ok, res.large_times_ok, res.large_failed, res.large_ok, pf(large_ok)
    );
    let delete_ok = in_range(res.delete_ms, 0.0, DELETE_20K_LIMIT_MS)
        && equals(res.delete_ok, 1.0)
        && res.delete_failed == 0.0
        && equals(res.deleted_files, DELETE_FILES);
    println!(
        "  delete (Recycle Bin) 20,000 files <= {:.0} ms: median {:.2} ms ({} files, failed {}, ok {}) -> {}",
        DELETE_20K_LIMIT_MS, res.delete_ms, res.deleted_files, res.delete_failed, res.delete_ok, pf(delete_ok)
    );
    let undo_ok = in_range(res.undo_ms, 0.0, UNDO_20K_LIMIT_MS)
        && res.undo_failed == 0.0
        && equals(res.undo_ok, 1.0)
        && equals(res.restored_files, DELETE_FILES)
        && equals(res.files_back, DELETE_FILES);
    println!(
        "  undo restores 20,000 files <= {:.0} ms: median {:.2} ms ({} restored, {} back in the folder, failed {}, ok {}) -> {}",
        UNDO_20K_LIMIT_MS, res.undo_ms, res.restored_files, res.files_back, res.undo_failed, res.undo_ok, pf(undo_ok)
    );
    let kill_ok = equals(res.kill_pass, 1.0)
        && equals(res.kills, KILL_COUNT)
        && res.bad_files == 0.0
        && res.broken_journal == 0.0
        && res.restore_bad == 0.0;
    println!(
        "  20 forced kills: {} bad files, {} broken undo entries, {} not restored (kill_pass {}) -> {}",
        res.bad_files, res.broken_journal, res.restore_bad, res.kill_pass, pf(kill_ok)
    );
    println!("PHASE 1E GATE: {}", res.verdict.as_str());
    Ok(res.verdict == Verdict::Pass)
}

/// Print the Phase 1F gate lines. Returns the overall pass state.
pub fn report_phase1f(rows: &[Row], min_runs: usize) -> Result<bool, String> {
    let res = evaluate_phase1f(rows, min_runs)?;
    let ok = in_range(res.helper_ws_mb, 0.0, HELPER_IDLE_LIMIT_MB) && equals(res.helper_exit, 1.0) && res.helper_left == 0.0;
    println!(
        "  warm helper <= {:.0} MB idle, exits by itself, no process left: median {:.2} MB, exit {}, left {} ({} runs) -> {}",
        HELPER_IDLE_LIMIT_MB, res.helper_ws_mb, res.helper_exit, res.helper_left, res.runs, pf(ok)
    );
    println!("PHASE 1F GATE: {}", res.verdict.as_str());
    Ok(res.verdict == Verdict::Pass)
}

// ------------------------------------------------------------ Phase 2A ---

#[derive(Debug)]
pub struct Gate2aResult {
    pub query_ms: f64,
    pub type_ms: f64,
    pub index_ram_mb: f64,
    pub entries: f64,
    pub query_ok: f64,
    pub query_runs: usize,
    pub build_ms: f64,
    pub build_scan_ms: f64,
    pub build_write_ms: f64,
    pub build_entries: f64,
    pub build_ok: f64,
    pub build_runs: usize,
    pub build_1m: Build1mCheck,
    pub build_1m_admin: Build1mCheck,
    pub live_ms: Option<f64>,
    pub live_ok: Option<f64>,
    pub caught_up: Option<f64>,
    pub reload_ok: Option<f64>,
    pub live_elevated: Option<f64>,
    pub live_runs: usize,
    // Phase 2A leftovers (D-097): address-bar completion, start-up
    // catch-up and index health/rebuild.
    pub ac_ms: Option<f64>,
    pub ac_ok: Option<f64>,
    pub ac_elevated: Option<f64>,
    pub ac_runs: usize,
    pub startup_ms: Option<f64>,
    pub found_ms: Option<f64>,
    pub startup_ok: Option<f64>,
    pub startup_elevated: Option<f64>,
    pub startup_runs: usize,
    pub ui_ping_ms: Option<f64>,
    pub health_ok: Option<f64>,
    pub rebuilt_ok: Option<f64>,
    pub bad_reported: Option<f64>,
    pub health_elevated: Option<f64>,
    pub health_runs: usize,
    pub verdict: Verdict,
}

/// Median and run count of one optional metric; `None` when fewer than
/// `min_runs` rows exist.
fn optional_median_runs(
    rows: &[Row],
    scenario: &str,
    metric: &str,
    min_runs: usize,
) -> (Option<f64>, usize) {
    let vals = values(rows, "coredir", scenario, metric);
    let runs = vals.len();
    if runs >= min_runs {
        (median(&vals), runs)
    } else {
        (None, runs)
    }
}

/// Boolean check over all runs of one optional metric: `Some(want)` only
/// when every run equals `want`, `Some(1 - want)` when any run differs (one
/// failed run fails the check), `None` when fewer than `min_runs` rows exist.
/// A median would hide one or two failed runs out of five.
fn optional_all_equal(
    rows: &[Row],
    scenario: &str,
    metric: &str,
    min_runs: usize,
    want: f64,
) -> (Option<f64>, usize) {
    let vals = values(rows, "coredir", scenario, metric);
    let runs = vals.len();
    if runs >= min_runs {
        let all = vals.iter().all(|v| equals(*v, want));
        (Some(if all { want } else { 1.0 - want }), runs)
    } else {
        (None, runs)
    }
}

/// The rows of one 1,000,000-file build scenario: build time, entries,
/// build-ok flag, shell flag and run count.
#[derive(Debug, Clone, Copy)]
pub struct Build1mCheck {
    pub ms: Option<f64>,
    pub entries: Option<f64>,
    pub build_ok: Option<f64>,
    pub elevated: Option<f64>,
    pub runs: usize,
}

impl Build1mCheck {
    fn read(rows: &[Row], scenario: &str, min_runs: usize, want_elevated: f64) -> Self {
        let (ms, runs) = optional_median_runs(rows, scenario, "build_ms", min_runs);
        let (entries, _) = optional_median_runs(rows, scenario, "entries", min_runs);
        let (build_ok, _) = optional_all_equal(rows, scenario, "build_ok", min_runs, 1.0);
        let (elevated, _) = optional_all_equal(rows, scenario, "elevated", min_runs, want_elevated);
        Self { ms, entries, build_ok, elevated, runs }
    }

    /// True when the rows exist and pass: build <= `limit_ms`, 1,000,000
    /// entries, `build_ok` 1 in every run, and `elevated` equals
    /// `want_elevated` in every run.
    pub fn ok(&self, limit_ms: f64, want_elevated: f64) -> bool {
        self.ms.map_or(false, |v| in_range(v, 0.0, limit_ms))
            && self.entries.map_or(false, |v| equals(v, INDEX_1M_ENTRIES))
            && self.build_ok.map_or(false, |v| equals(v, 1.0))
            && self.elevated.map_or(false, |v| equals(v, want_elevated))
    }

    fn text(&self, missing: &str) -> String {
        match (self.ms, self.entries, self.build_ok, self.elevated) {
            (Some(ms), Some(entries), Some(ok), Some(elev)) => format!(
                "median {:.1} ms ({:.0} entries, ok {}, elevated {}, {} runs)",
                ms, entries, ok, elev, self.runs
            ),
            _ => missing.into(),
        }
    }
}

/// Evaluate the Phase 2A gate from CSV rows. Checks: query median <= 20 ms,
/// typing <= 50 ms (30 ms delay + query), index RAM pages <= 6 MB, 5,000,000
/// names with valid hits, the 100,000-file build check, the 1,000,000-file
/// full scan/build without admin (<= 60 s, normal shell), the admin MFT fast
/// build of the same tree (<= 5 s, elevated shell) — each 1M build needs
/// `build_ok` 1 and its shell's `elevated` value in every run — and live
/// updates: a new file found <= 1 s after save (ReadDirectoryChangesW watch,
/// normal shell: `elevated` 0), with `live_ok` 1, `caught_up` 1 (USN journal
/// catch-up), `reload_ok` 1 (delta survives a reopen) and `elevated` 0 in
/// every run (not the median). The gate stays STOP while any of these rows is
/// absent.
pub fn evaluate_phase2a(rows: &[Row], min_runs: usize) -> Result<Gate2aResult, String> {
    let (query_ms, query_runs) = gate_series(rows, "index-query-5m", "query_ms", min_runs)?;
    let (type_ms, _) = gate_series(rows, "index-query-5m", "type_ms", min_runs)?;
    let (index_ram_mb, _) = gate_series(rows, "index-query-5m", "index_ram_mb", min_runs)?;
    let (entries, _) = gate_series(rows, "index-query-5m", "entries", min_runs)?;
    let (query_ok, _) = gate_series(rows, "index-query-5m", "query_ok", min_runs)?;
    let (build_ms, build_runs) = gate_series(rows, "index-build-100k", "build_ms", min_runs)?;
    let (build_scan_ms, _) = gate_series(rows, "index-build-100k", "scan_ms", min_runs)?;
    let (build_write_ms, _) = gate_series(rows, "index-build-100k", "write_ms", min_runs)?;
    let (build_entries, _) = gate_series(rows, "index-build-100k", "entries", min_runs)?;
    let (build_ok, _) = gate_series(rows, "index-build-100k", "build_ok", min_runs)?;
    let build_1m = Build1mCheck::read(rows, "index-build-1m", min_runs, 0.0);
    let build_1m_admin = Build1mCheck::read(rows, "index-build-1m-admin", min_runs, 1.0);
    let (live_ms, live_runs) = optional_median_runs(rows, "index-live", "find_ms", min_runs);
    let (live_ok, _) = optional_all_equal(rows, "index-live", "live_ok", min_runs, 1.0);
    let (caught_up, _) = optional_all_equal(rows, "index-live", "caught_up", min_runs, 1.0);
    let (reload_ok, _) = optional_all_equal(rows, "index-live", "reload_ok", min_runs, 1.0);
    let (live_elevated, _) = optional_all_equal(rows, "index-live", "elevated", min_runs, 0.0);
    let (ac_ms, ac_runs) = optional_median_runs(rows, "index-autocomplete", "ac_ms", min_runs);
    let (ac_ok, _) = optional_all_equal(rows, "index-autocomplete", "ac_ok", min_runs, 1.0);
    let (ac_elevated, _) = optional_all_equal(rows, "index-autocomplete", "elevated", min_runs, 0.0);
    let (startup_ms, startup_runs) = optional_median_runs(rows, "index-startup", "startup_ms", min_runs);
    let (found_ms, _) = optional_median_runs(rows, "index-startup", "found_ms", min_runs);
    let (startup_ok, _) = optional_all_equal(rows, "index-startup", "startup_ok", min_runs, 1.0);
    let (startup_elevated, _) = optional_all_equal(rows, "index-startup", "elevated", min_runs, 0.0);
    let (ui_ping_ms, health_runs) = optional_median_runs(rows, "index-health", "ui_ping_ms", min_runs);
    let (health_ok, _) = optional_all_equal(rows, "index-health", "health_ok", min_runs, 1.0);
    let (rebuilt_ok, _) = optional_all_equal(rows, "index-health", "rebuilt_ok", min_runs, 1.0);
    let (bad_reported, _) = optional_all_equal(rows, "index-health", "bad_reported", min_runs, 1.0);
    let (health_elevated, _) = optional_all_equal(rows, "index-health", "elevated", min_runs, 0.0);
    let measured_ok = in_range(query_ms, 0.0, INDEX_QUERY_LIMIT_MS)
        && in_range(type_ms, 0.0, INDEX_TYPE_LIMIT_MS)
        && in_range(index_ram_mb, 0.0, INDEX_RAM_LIMIT_MB)
        && equals(entries, INDEX_5M_ENTRIES)
        && equals(query_ok, 1.0)
        && equals(build_entries, 100_000.0)
        && equals(build_ok, 1.0);
    let mut res = Gate2aResult {
        query_ms,
        type_ms,
        index_ram_mb,
        entries,
        query_ok,
        query_runs,
        build_ms,
        build_scan_ms,
        build_write_ms,
        build_entries,
        build_ok,
        build_runs,
        build_1m,
        build_1m_admin,
        live_ms,
        live_ok,
        caught_up,
        reload_ok,
        live_elevated,
        live_runs,
        ac_ms,
        ac_ok,
        ac_elevated,
        ac_runs,
        startup_ms,
        found_ms,
        startup_ok,
        startup_elevated,
        startup_runs,
        ui_ping_ms,
        health_ok,
        rebuilt_ok,
        bad_reported,
        health_elevated,
        health_runs,
        verdict: Verdict::Stop,
    };
    let live_good = live_ms.map_or(false, |v| in_range(v, 0.0, INDEX_LIVE_MS))
        && live_ok.map_or(false, |v| equals(v, 1.0))
        && caught_up.map_or(false, |v| equals(v, 1.0))
        && reload_ok.map_or(false, |v| equals(v, 1.0))
        && live_elevated.map_or(false, |v| equals(v, 0.0));
    let ac_good = ac_ms.map_or(false, |v| in_range(v, 0.0, INDEX_AC_MS))
        && ac_ok.map_or(false, |v| equals(v, 1.0))
        && ac_elevated.map_or(false, |v| equals(v, 0.0));
    let startup_good = startup_ms.map_or(false, |v| in_range(v, 0.0, INDEX_STARTUP_MS))
        && found_ms.map_or(false, |v| in_range(v, 0.0, INDEX_STARTUP_MS))
        && startup_ok.map_or(false, |v| equals(v, 1.0))
        && startup_elevated.map_or(false, |v| equals(v, 0.0));
    let health_good = ui_ping_ms.map_or(false, |v| in_range(v, 0.0, INDEX_UI_PING_MS))
        && health_ok.map_or(false, |v| equals(v, 1.0))
        && rebuilt_ok.map_or(false, |v| equals(v, 1.0))
        && bad_reported.map_or(false, |v| equals(v, 1.0))
        && health_elevated.map_or(false, |v| equals(v, 0.0));
    let pending_ok = build_1m.ok(INDEX_BUILD_1M_SCAN_MS, 0.0)
        && build_1m_admin.ok(INDEX_BUILD_1M_ADMIN_MS, 1.0)
        && live_good;
    if measured_ok && pending_ok && ac_good && startup_good && health_good {
        res.verdict = Verdict::Pass;
    }
    Ok(res)
}

/// Print the Phase 2A gate lines. Returns the overall pass state.
pub fn report_phase2a(rows: &[Row], min_runs: usize) -> Result<bool, String> {
    let res = evaluate_phase2a(rows, min_runs)?;
    let query_ok = in_range(res.query_ms, 0.0, INDEX_QUERY_LIMIT_MS)
        && equals(res.entries, INDEX_5M_ENTRIES)
        && equals(res.query_ok, 1.0);
    println!(
        "  search 5,000,000 names <= {:.0} ms: median {:.2} ms (entries {:.0}, query ok {}, {} runs) -> {}",
        INDEX_QUERY_LIMIT_MS, res.query_ms, res.entries, res.query_ok, res.query_runs, pf(query_ok)
    );
    let type_ok = in_range(res.type_ms, 0.0, INDEX_TYPE_LIMIT_MS);
    println!(
        "  typed name shows results <= {:.0} ms after the key (30 ms delay + query): worst {:.2} ms -> {}",
        INDEX_TYPE_LIMIT_MS, res.type_ms, pf(type_ok)
    );
    let ram_ok = in_range(res.index_ram_mb, 0.0, INDEX_RAM_LIMIT_MB);
    println!(
        "  index RAM pages <= {:.0} MB: median {:.2} MB (resident mapped pages + block directory) -> {}",
        INDEX_RAM_LIMIT_MB, res.index_ram_mb, pf(ram_ok)
    );
    let build_ok = equals(res.build_entries, 100_000.0) && equals(res.build_ok, 1.0);
    println!(
        "  index build, 100,000 real files without admin (correctness: entries and build ok; no time target): median {:.1} ms (scan {:.1} + write {:.1}, {:.0} files, ok {}, {} runs) -> {}",
        res.build_ms, res.build_scan_ms, res.build_write_ms, res.build_entries, res.build_ok, res.build_runs, pf(build_ok)
    );
    println!(
        "  index build of 1,000,000 files without admin <= {:.0} s: {} -> {}",
        INDEX_BUILD_1M_SCAN_MS / 1000.0,
        res.build_1m
            .text("not measured (needs a run in a normal, not elevated shell)"),
        pf(res.build_1m.ok(INDEX_BUILD_1M_SCAN_MS, 0.0))
    );
    println!(
        "  index build of 1,000,000 files with admin (MFT fast build) <= {:.0} s: {} -> {}",
        INDEX_BUILD_1M_ADMIN_MS / 1000.0,
        res.build_1m_admin.text("not measured (needs an elevated shell)"),
        pf(res.build_1m_admin.ok(INDEX_BUILD_1M_ADMIN_MS, 1.0))
    );
    let live_ok = res.live_ms.map_or(false, |v| in_range(v, 0.0, INDEX_LIVE_MS))
        && res.live_ok.map_or(false, |v| equals(v, 1.0))
        && res.caught_up.map_or(false, |v| equals(v, 1.0))
        && res.reload_ok.map_or(false, |v| equals(v, 1.0))
        && res.live_elevated.map_or(false, |v| equals(v, 0.0));
    match res.live_ms {
        Some(v) => println!(
            "  new file found <= 1 s after save (ReadDirectoryChangesW watch; USN journal catch-up): median {:.1} ms (live ok {}, caught up {}, reload ok {}, elevated {}, {} runs) -> {}",
            v,
            res.live_ok.unwrap_or(-1.0),
            res.caught_up.unwrap_or(-1.0),
            res.reload_ok.unwrap_or(-1.0),
            res.live_elevated.unwrap_or(-1.0),
            res.live_runs,
            pf(live_ok)
        ),
        None => println!("  new file found <= 1 s after save: not measured (run `index-live`) -> FAIL"),
    }
    let ac_good = res.ac_ms.map_or(false, |v| in_range(v, 0.0, INDEX_AC_MS))
        && res.ac_ok.map_or(false, |v| equals(v, 1.0))
        && res.ac_elevated.map_or(false, |v| equals(v, 0.0));
    match res.ac_ms {
        Some(v) => println!(
            "  address-bar autocomplete <= {:.0} ms after a key (30 ms debounce + index completion + paint): worst {:.1} ms (ok {}, elevated {}, {} runs) -> {}",
            INDEX_AC_MS, v, res.ac_ok.unwrap_or(-1.0), res.ac_elevated.unwrap_or(-1.0), res.ac_runs, pf(ac_good)
        ),
        None => println!("  address-bar autocomplete <= {:.0} ms after a key: not measured (run `index-autocomplete`) -> FAIL", INDEX_AC_MS),
    }
    let startup_good = res.startup_ms.map_or(false, |v| in_range(v, 0.0, INDEX_STARTUP_MS))
        && res.found_ms.map_or(false, |v| in_range(v, 0.0, INDEX_STARTUP_MS))
        && res.startup_ok.map_or(false, |v| equals(v, 1.0))
        && res.startup_elevated.map_or(false, |v| equals(v, 0.0));
    match (res.startup_ms, res.found_ms) {
        (Some(st), Some(found)) => println!(
            "  app start-up index catch-up <= {:.0} ms and files found <= {:.0} ms after launch: startup {:.1} ms, found {:.1} ms (ok {}, elevated {}, {} runs) -> {}",
            INDEX_STARTUP_MS, INDEX_STARTUP_MS, st, found, res.startup_ok.unwrap_or(-1.0), res.startup_elevated.unwrap_or(-1.0), res.startup_runs, pf(startup_good)
        ),
        _ => println!("  app start-up index catch-up <= {:.0} ms: not measured (run `index-startup`) -> FAIL", INDEX_STARTUP_MS),
    }
    let health_good = res.ui_ping_ms.map_or(false, |v| in_range(v, 0.0, INDEX_UI_PING_MS))
        && res.health_ok.map_or(false, |v| equals(v, 1.0))
        && res.rebuilt_ok.map_or(false, |v| equals(v, 1.0))
        && res.bad_reported.map_or(false, |v| equals(v, 1.0))
        && res.health_elevated.map_or(false, |v| equals(v, 0.0));
    match res.ui_ping_ms {
        Some(v) => println!(
            "  index health, bad-version report and rebuild with UI pings <= {:.0} ms: ping median {:.1} ms (health ok {}, rebuilt ok {}, bad reported {}, elevated {}, {} runs) -> {}",
            INDEX_UI_PING_MS, v, res.health_ok.unwrap_or(-1.0), res.rebuilt_ok.unwrap_or(-1.0), res.bad_reported.unwrap_or(-1.0), res.health_elevated.unwrap_or(-1.0), res.health_runs, pf(health_good)
        ),
        None => println!("  index health and rebuild with UI pings <= {:.0} ms: not measured (run `index-health`) -> FAIL", INDEX_UI_PING_MS),
    }
    println!("PHASE 2A GATE: {}", res.verdict.as_str());
    Ok(res.verdict == Verdict::Pass)
}

fn cmd_gate_phase2a(csv: &Path, rows: &[Row], min_runs: usize) -> i32 {
    println!("Phase 2A gate (from {})", csv.display());
    match report_phase2a(rows, min_runs) {
        Ok(true) => 0,
        Ok(false) => 1,
        Err(e) => {
            eprintln!("gate: {e}");
            2
        }
    }
}

// ------------------------------------------------------------ Phase 2B ---

#[derive(Debug)]
pub struct Gate2bResult {
    pub filter_ms: f64,
    pub filter_max_ms: Option<f64>,
    pub entries: f64,
    pub filter_ok: f64,
    pub filter_runs: usize,
    pub type_ms: f64,
    pub type_query_ms: Option<f64>,
    pub private_ws_mb: f64,
    pub rows: f64,
    pub search_ok: f64,
    pub search_runs: usize,
    pub verdict: Verdict,
}

/// Evaluate the Phase 2B gate from CSV rows. Checks: a filter query on
/// 5,000,000 names <= 40 ms (`index-filter-5m`: `filter_ms`, `entries`
/// 5,000,000, `filter_ok` 1 in every run); the app search box shows typed
/// results <= 100 ms after the last key (30 ms debounce + query + fill +
/// paint: `search-ui` `type_ms`), the 10,000-hit result list has 10,000 rows
/// (`rows`), `search_ok` 1 in every run and the process private working set
/// with that list shown is <= 35 MB (`private_ws_mb`). One failed boolean
/// run fails its check (no median hiding). The gate stays STOP while any
/// required row is absent.
pub fn evaluate_phase2b(rows: &[Row], min_runs: usize) -> Result<Gate2bResult, String> {
    let (filter_ms, filter_runs) = gate_series(rows, "index-filter-5m", "filter_ms", min_runs)?;
    let (entries, _) = gate_series(rows, "index-filter-5m", "entries", min_runs)?;
    let (filter_ok, _) = gate_series(rows, "index-filter-5m", "filter_ok", min_runs)?;
    let (type_ms, search_runs) = gate_series(rows, "search-ui", "type_ms", min_runs)?;
    let (private_ws_mb, _) = gate_series(rows, "search-ui", "private_ws_mb", min_runs)?;
    let (rows_n, _) = gate_series(rows, "search-ui", "rows", min_runs)?;
    let (search_ok, _) = gate_series(rows, "search-ui", "search_ok", min_runs)?;
    let (filter_max_ms, _) = optional_median_runs(rows, "index-filter-5m", "filter_max_ms", min_runs);
    let (type_query_ms, _) = optional_median_runs(rows, "search-ui", "type_query_ms", min_runs);
    let all_filter_ok = values(rows, "coredir", "index-filter-5m", "filter_ok")
        .iter()
        .all(|v| equals(*v, 1.0));
    let all_search_ok = values(rows, "coredir", "search-ui", "search_ok")
        .iter()
        .all(|v| equals(*v, 1.0));
    let pass = in_range(filter_ms, 0.0, INDEX_FILTER_LIMIT_MS)
        && equals(entries, INDEX_5M_ENTRIES)
        && all_filter_ok
        && in_range(type_ms, 0.0, SEARCH_TYPE_LIMIT_MS)
        && in_range(private_ws_mb, 0.0, SEARCH_RAM_LIMIT_MB)
        && equals(rows_n, SEARCH_ROWS)
        && all_search_ok;
    Ok(Gate2bResult {
        filter_ms,
        filter_max_ms,
        entries,
        filter_ok,
        filter_runs,
        type_ms,
        type_query_ms,
        private_ws_mb,
        rows: rows_n,
        search_ok,
        search_runs,
        verdict: if pass { Verdict::Pass } else { Verdict::Stop },
    })
}

/// Print the Phase 2B gate lines. Returns the overall pass state.
pub fn report_phase2b(rows: &[Row], min_runs: usize) -> Result<bool, String> {
    let res = evaluate_phase2b(rows, min_runs)?;
    let filter_ok = in_range(res.filter_ms, 0.0, INDEX_FILTER_LIMIT_MS)
        && equals(res.entries, INDEX_5M_ENTRIES)
        && equals(res.filter_ok, 1.0);
    let max_text = match res.filter_max_ms {
        Some(v) => format!("max {v:.2} ms, "),
        None => String::new(),
    };
    println!(
        "  filter query on 5,000,000 names <= {:.0} ms: median {:.2} ms ({max_text}entries {:.0}, filter ok {}, {} runs) -> {}",
        INDEX_FILTER_LIMIT_MS, res.filter_ms, res.entries, res.filter_ok, res.filter_runs, pf(filter_ok)
    );
    let type_ok = in_range(res.type_ms, 0.0, SEARCH_TYPE_LIMIT_MS);
    let type_max = values(rows, "coredir", "search-ui", "type_ms")
        .iter()
        .cloned()
        .fold(0.0f64, f64::max);
    let q_text = match res.type_query_ms {
        Some(v) => format!("index query median {v:.2} ms, "),
        None => String::new(),
    };
    println!(
        "  typing shows results <= {:.0} ms after the last key (30 ms debounce + query + fill + paint): median {:.2} ms of per-run worst (max run {:.2} ms, {q_text}{} runs) -> {}",
        SEARCH_TYPE_LIMIT_MS, res.type_ms, type_max, res.search_runs, pf(type_ok)
    );
    let search_ok = in_range(res.private_ws_mb, 0.0, SEARCH_RAM_LIMIT_MB)
        && equals(res.rows, SEARCH_ROWS)
        && equals(res.search_ok, 1.0);
    println!(
        "  search list with 10,000 hits <= {:.0} MB RAM: median {:.2} MB private working set (rows {:.0}, search ok {}, {} runs) -> {}",
        SEARCH_RAM_LIMIT_MB, res.private_ws_mb, res.rows, res.search_ok, res.search_runs, pf(search_ok)
    );
    println!("PHASE 2B GATE: {}", res.verdict.as_str());
    Ok(res.verdict == Verdict::Pass)
}

fn cmd_gate_phase2b(csv: &Path, rows: &[Row], min_runs: usize) -> i32 {
    println!("Phase 2B gate (from {})", csv.display());
    match report_phase2b(rows, min_runs) {
        Ok(true) => 0,
        Ok(false) => 1,
        Err(e) => {
            eprintln!("gate: {e}");
            2
        }
    }
}

#[derive(Debug)]
pub struct Gate2cResult {
    pub image_ms: f64,
    pub image_warm_ms: Option<f64>,
    pub helper_ws_mb: f64,
    pub image_ok: f64,
    pub image_runs: usize,
    pub formats: f64,
    pub format_ms: Option<f64>,
    pub format_ok: f64,
    pub format_runs: usize,
    pub text_ms: f64,
    pub text_helper_ms: Option<f64>,
    pub text_ok: f64,
    pub text_runs: usize,
    pub video_first_ms: f64,
    pub video_seek_ms: Option<f64>,
    pub video_ok: f64,
    pub video_runs: usize,
    pub pdf_ms: f64,
    pub pdf_page_ms: Option<f64>,
    pub pdf_ok: f64,
    pub pdf_runs: usize,
    pub private_ws_mb: f64,
    pub cycles: Option<f64>,
    pub cycles_ok: f64,
    pub cycles_runs: usize,
    pub idle_ms: f64,
    pub idle_plain_ms: Option<f64>,
    pub idle_closed: f64,
    pub idle_reset_ok: f64,
    pub idle_runs: usize,
    pub verdict: Verdict,
}

/// True when every value of a series equals `want` (one failed run fails it).
fn all_equal(rows: &[Row], scenario: &str, metric: &str, want: f64, min_runs: usize) -> Result<bool, String> {
    let vals = values(rows, "coredir", scenario, metric);
    if vals.len() < min_runs {
        return Err(format!(
            "{scenario} / {metric}: need at least {min_runs} runs, found {}",
            vals.len()
        ));
    }
    Ok(vals.iter().all(|v| equals(*v, want)))
}

/// Evaluate the Phase 2C gate from CSV rows. Checks: image <= 100 ms
/// (`preview-image` `image_ms`) with helper private working set <= 120 MB
/// (`helper_ws_mb`); all six image formats ok (`preview-formats` `formats` 6,
/// `format_ok` 1); text <= 50 ms with the helper running (`preview-text`
/// `text_ms`); video first frame + 3 s seek <= 200 ms (`preview-video`
/// `video_first_ms`); PDF first page <= 300 ms (`preview-pdf` `pdf_ms`);
/// manager private working set <= 35 MB after 50 open/close cycles
/// (`preview-cycles` `private_ws_mb`); helper idle default 60,000 ms, idle
/// close and timer reset (`preview-idle`). Every boolean check must be 1 in
/// every run (no median hiding). The gate stays STOP while any required row
/// is absent.
pub fn evaluate_phase2c(rows: &[Row], min_runs: usize) -> Result<Gate2cResult, String> {
    let (image_ms, image_runs) = gate_series(rows, "preview-image", "image_ms", min_runs)?;
    let (helper_ws_mb, _) = gate_series(rows, "preview-image", "helper_ws_mb", min_runs)?;
    let (image_ok, _) = gate_series(rows, "preview-image", "image_ok", min_runs)?;
    let (formats, format_runs) = gate_series(rows, "preview-formats", "formats", min_runs)?;
    let (format_ok, _) = gate_series(rows, "preview-formats", "format_ok", min_runs)?;
    let (text_ms, text_runs) = gate_series(rows, "preview-text", "text_ms", min_runs)?;
    let (text_ok, _) = gate_series(rows, "preview-text", "text_ok", min_runs)?;
    let (video_first_ms, video_runs) = gate_series(rows, "preview-video", "video_first_ms", min_runs)?;
    let (video_ok, _) = gate_series(rows, "preview-video", "video_ok", min_runs)?;
    let (pdf_ms, pdf_runs) = gate_series(rows, "preview-pdf", "pdf_ms", min_runs)?;
    let (pdf_ok, _) = gate_series(rows, "preview-pdf", "pdf_ok", min_runs)?;
    let (private_ws_mb, cycles_runs) = gate_series(rows, "preview-cycles", "private_ws_mb", min_runs)?;
    let (cycles_ok, _) = gate_series(rows, "preview-cycles", "cycles_ok", min_runs)?;
    let (idle_ms, idle_runs) = gate_series(rows, "preview-idle", "idle_ms", min_runs)?;
    let (idle_closed, _) = gate_series(rows, "preview-idle", "idle_closed", min_runs)?;
    let (idle_reset_ok, _) = gate_series(rows, "preview-idle", "idle_reset_ok", min_runs)?;
    let (image_warm_ms, _) = optional_median_runs(rows, "preview-image", "image_warm_ms", min_runs);
    let (format_ms, _) = optional_median_runs(rows, "preview-formats", "format_ms", min_runs);
    let (text_helper_ms, _) = optional_median_runs(rows, "preview-text", "text_helper_ms", min_runs);
    let (video_seek_ms, _) = optional_median_runs(rows, "preview-video", "video_seek_ms", min_runs);
    let (pdf_page_ms, _) = optional_median_runs(rows, "preview-pdf", "pdf_page_ms", min_runs);
    let (cycles, _) = optional_median_runs(rows, "preview-cycles", "cycles", min_runs);
    let (idle_plain_ms, _) = optional_median_runs(rows, "preview-idle", "idle_plain_ms", min_runs);
    let all_image = all_equal(rows, "preview-image", "image_ok", 1.0, min_runs)?;
    let all_format = all_equal(rows, "preview-formats", "format_ok", 1.0, min_runs)?
        && all_equal(rows, "preview-formats", "formats", PREVIEW_FORMATS, min_runs)?;
    let all_text = all_equal(rows, "preview-text", "text_ok", 1.0, min_runs)?;
    let all_video = all_equal(rows, "preview-video", "video_ok", 1.0, min_runs)?;
    let all_pdf = all_equal(rows, "preview-pdf", "pdf_ok", 1.0, min_runs)?;
    let all_cycles = all_equal(rows, "preview-cycles", "cycles_ok", 1.0, min_runs)?;
    let all_idle = all_equal(rows, "preview-idle", "idle_closed", 1.0, min_runs)?
        && all_equal(rows, "preview-idle", "idle_reset_ok", 1.0, min_runs)?;
    let pass = in_range(image_ms, 0.0, PREVIEW_IMAGE_LIMIT_MS)
        && in_range(helper_ws_mb, 0.0, PREVIEW_HELPER_RAM_MB)
        && all_image
        && equals(formats, PREVIEW_FORMATS)
        && all_format
        && in_range(text_ms, 0.0, PREVIEW_TEXT_LIMIT_MS)
        && all_text
        && in_range(video_first_ms, 0.0, PREVIEW_VIDEO_LIMIT_MS)
        && all_video
        && in_range(pdf_ms, 0.0, PREVIEW_PDF_LIMIT_MS)
        && all_pdf
        && in_range(private_ws_mb, 0.0, PREVIEW_MANAGER_RAM_MB)
        && all_cycles
        && equals(idle_ms, PREVIEW_IDLE_MS)
        && all_idle;
    Ok(Gate2cResult {
        image_ms,
        image_warm_ms,
        helper_ws_mb,
        image_ok,
        image_runs,
        formats,
        format_ms,
        format_ok,
        format_runs,
        text_ms,
        text_helper_ms,
        text_ok,
        text_runs,
        video_first_ms,
        video_seek_ms,
        video_ok,
        video_runs,
        pdf_ms,
        pdf_page_ms,
        pdf_ok,
        pdf_runs,
        private_ws_mb,
        cycles,
        cycles_ok,
        cycles_runs,
        idle_ms,
        idle_plain_ms,
        idle_closed,
        idle_reset_ok,
        idle_runs,
        verdict: if pass { Verdict::Pass } else { Verdict::Stop },
    })
}

/// Print the Phase 2C gate lines. Returns the overall pass state.
pub fn report_phase2c(rows: &[Row], min_runs: usize) -> Result<bool, String> {
    let res = evaluate_phase2c(rows, min_runs)?;
    let opt = |v: Option<f64>, unit: &str| match v {
        Some(x) => format!("{x:.1} {unit}, "),
        None => String::new(),
    };
    // Line statuses use the same all-runs conditions as `evaluate_phase2c`,
    // so a single failed run cannot print PASS next to an overall STOP.
    let all_image = all_equal(rows, "preview-image", "image_ok", 1.0, min_runs)?;
    let all_format = all_equal(rows, "preview-formats", "format_ok", 1.0, min_runs)?
        && all_equal(rows, "preview-formats", "formats", PREVIEW_FORMATS, min_runs)?;
    let all_text = all_equal(rows, "preview-text", "text_ok", 1.0, min_runs)?;
    let all_video = all_equal(rows, "preview-video", "video_ok", 1.0, min_runs)?;
    let all_pdf = all_equal(rows, "preview-pdf", "pdf_ok", 1.0, min_runs)?;
    let all_cycles = all_equal(rows, "preview-cycles", "cycles_ok", 1.0, min_runs)?;
    let all_idle = all_equal(rows, "preview-idle", "idle_closed", 1.0, min_runs)?
        && all_equal(rows, "preview-idle", "idle_reset_ok", 1.0, min_runs)?;
    let image_ok = in_range(res.image_ms, 0.0, PREVIEW_IMAGE_LIMIT_MS)
        && in_range(res.helper_ws_mb, 0.0, PREVIEW_HELPER_RAM_MB)
        && equals(res.image_ok, 1.0)
        && all_image;
    println!(
        "  preview picture (1920x1200 JPEG) <= {:.0} ms: median {:.2} ms (cold; {}helper {} MB, image ok {}, {} runs) -> {}",
        PREVIEW_IMAGE_LIMIT_MS, res.image_ms, opt(res.image_warm_ms, "ms warm"), res.helper_ws_mb, res.image_ok, res.image_runs, pf(image_ok)
    );
    let format_ok = equals(res.formats, PREVIEW_FORMATS) && equals(res.format_ok, 1.0) && all_format;
    println!(
        "  preview formats PNG/JPEG/WebP/GIF/BMP/AVIF: {:.0} formats ok (slowest {}format ok {}, {} runs) -> {}",
        res.formats, opt(res.format_ms, "ms"), res.format_ok, res.format_runs, pf(format_ok)
    );
    let text_ok = in_range(res.text_ms, 0.0, PREVIEW_TEXT_LIMIT_MS) && equals(res.text_ok, 1.0) && all_text;
    println!(
        "  preview text <= {:.0} ms (helper already running): median {:.2} ms ({}text ok {}, {} runs) -> {}",
        PREVIEW_TEXT_LIMIT_MS, res.text_ms, opt(res.text_helper_ms, "ms in helper"), res.text_ok, res.text_runs, pf(text_ok)
    );
    let video_ok = in_range(res.video_first_ms, 0.0, PREVIEW_VIDEO_LIMIT_MS) && equals(res.video_ok, 1.0) && all_video;
    println!(
        "  preview video first frame + 3 s seek <= {:.0} ms: median {:.2} ms ({}video ok {}, {} runs) -> {}",
        PREVIEW_VIDEO_LIMIT_MS, res.video_first_ms, opt(res.video_seek_ms, "ms seek"), res.video_ok, res.video_runs, pf(video_ok)
    );
    let pdf_ok = in_range(res.pdf_ms, 0.0, PREVIEW_PDF_LIMIT_MS) && equals(res.pdf_ok, 1.0) && all_pdf;
    println!(
        "  preview PDF first page <= {:.0} ms: median {:.2} ms ({}pdf ok {}, {} runs) -> {}",
        PREVIEW_PDF_LIMIT_MS, res.pdf_ms, opt(res.pdf_page_ms, "ms worst page step"), res.pdf_ok, res.pdf_runs, pf(pdf_ok)
    );
    let cycles_ok = in_range(res.private_ws_mb, 0.0, PREVIEW_MANAGER_RAM_MB) && equals(res.cycles_ok, 1.0) && equals(res.cycles.unwrap_or(PREVIEW_CYCLES), PREVIEW_CYCLES) && all_cycles;
    println!(
        "  manager RAM over {:.0} preview open/close cycles <= {:.0} MB: median {:.2} MB private working set (cycles ok {}, {} runs) -> {}",
        PREVIEW_CYCLES, PREVIEW_MANAGER_RAM_MB, res.private_ws_mb, res.cycles_ok, res.cycles_runs, pf(cycles_ok)
    );
    let idle_ok = equals(res.idle_ms, PREVIEW_IDLE_MS) && equals(res.idle_closed, 1.0) && equals(res.idle_reset_ok, 1.0) && all_idle;
    println!(
        "  preview helper idle: {:.0} ms default ({}idle closed {}, timer reset {}, {} runs) -> {}",
        res.idle_ms, opt(res.idle_plain_ms, "ms plain close"), res.idle_closed, res.idle_reset_ok, res.idle_runs, pf(idle_ok)
    );
    println!("PHASE 2C GATE: {}", res.verdict.as_str());
    Ok(res.verdict == Verdict::Pass)
}

fn cmd_gate_phase2c(csv: &Path, rows: &[Row], min_runs: usize) -> i32 {
    println!("Phase 2C gate (from {})", csv.display());
    match report_phase2c(rows, min_runs) {
        Ok(true) => 0,
        Ok(false) => 1,
        Err(e) => {
            eprintln!("gate: {e}");
            2
        }
    }
}

/// Phase 2D gate result (archives).
pub struct Gate2dResult {
    pub open_ms: f64,
    pub open_warm_ms: Option<f64>,
    pub rows: Option<f64>,
    pub private_ws_mb: f64,
    pub open_ok: f64,
    pub open_runs: usize,
    pub extract_ms: f64,
    pub extract_mb_s: Option<f64>,
    pub extract_bytes: f64,
    pub extract_ok: f64,
    pub extract_runs: usize,
    pub corrupt_ms: f64,
    pub corrupt_ok: f64,
    pub corrupt_runs: usize,
    pub checks_ok: f64,
    pub checks_runs: usize,
    pub verdict: Verdict,
}

/// Evaluate the Phase 2D gate from CSV rows. Checks: the 10,000-entry ZIP
/// opens in <= 300 ms (`archive-open` `open_ms`) with manager private working
/// set <= 35 MB (`private_ws_mb`), content checks ok (`open_ok` 1, root rows
/// 101 when reported); 1 GiB extracts in <= 5 s (`archive-extract`
/// `extract_ms`), `extract_bytes` equals 1,073,741,824, `extract_ok` 1; a
/// corrupt ZIP shows an error in <= 100 ms (`archive-corrupt` `corrupt_ms`),
/// `corrupt_ok` 1; archive safety checks ok (`archive-checks` `checks_ok` 1).
/// Every boolean check must be 1 in every run (no median hiding). The gate
/// stays STOP while any required row is absent.
pub fn evaluate_phase2d(rows: &[Row], min_runs: usize) -> Result<Gate2dResult, String> {
    let (open_ms, open_runs) = gate_series(rows, "archive-open", "open_ms", min_runs)?;
    let (private_ws_mb, _) = gate_series(rows, "archive-open", "private_ws_mb", min_runs)?;
    let (open_ok, _) = gate_series(rows, "archive-open", "open_ok", min_runs)?;
    let (extract_ms, extract_runs) = gate_series(rows, "archive-extract", "extract_ms", min_runs)?;
    let (extract_bytes, _) = gate_series(rows, "archive-extract", "extract_bytes", min_runs)?;
    let (extract_ok, _) = gate_series(rows, "archive-extract", "extract_ok", min_runs)?;
    let (corrupt_ms, corrupt_runs) = gate_series(rows, "archive-corrupt", "corrupt_ms", min_runs)?;
    let (corrupt_ok, _) = gate_series(rows, "archive-corrupt", "corrupt_ok", min_runs)?;
    let (checks_ok, checks_runs) = gate_series(rows, "archive-checks", "checks_ok", min_runs)?;
    let (open_warm_ms, _) = optional_median_runs(rows, "archive-open", "open_warm_ms", min_runs);
    let (rows_n, _) = optional_median_runs(rows, "archive-open", "rows", min_runs);
    let (extract_mb_s, _) = optional_median_runs(rows, "archive-extract", "extract_mb_s", min_runs);
    let all_open = all_equal(rows, "archive-open", "open_ok", 1.0, min_runs)?;
    let all_extract = all_equal(rows, "archive-extract", "extract_ok", 1.0, min_runs)?;
    let all_corrupt = all_equal(rows, "archive-corrupt", "corrupt_ok", 1.0, min_runs)?;
    let all_checks = all_equal(rows, "archive-checks", "checks_ok", 1.0, min_runs)?;
    let pass = in_range(open_ms, 0.0, ARCHIVE_OPEN_LIMIT_MS)
        && in_range(private_ws_mb, 0.0, ARCHIVE_MANAGER_RAM_MB)
        && equals(open_ok, 1.0)
        && all_open
        && rows_n.map_or(true, |r| equals(r, ARCHIVE_TENK_ROOT_ROWS))
        && in_range(extract_ms, 0.0, ARCHIVE_EXTRACT_LIMIT_MS)
        && equals(extract_bytes, ARCHIVE_EXTRACT_BYTES)
        && equals(extract_ok, 1.0)
        && all_extract
        && in_range(corrupt_ms, 0.0, ARCHIVE_CORRUPT_LIMIT_MS)
        && equals(corrupt_ok, 1.0)
        && all_corrupt
        && equals(checks_ok, 1.0)
        && all_checks;
    Ok(Gate2dResult {
        open_ms,
        open_warm_ms,
        rows: rows_n,
        private_ws_mb,
        open_ok,
        open_runs,
        extract_ms,
        extract_mb_s,
        extract_bytes,
        extract_ok,
        extract_runs,
        corrupt_ms,
        corrupt_ok,
        corrupt_runs,
        checks_ok,
        checks_runs,
        verdict: if pass { Verdict::Pass } else { Verdict::Stop },
    })
}

/// Print the Phase 2D gate report and return true when the gate passes.
pub fn report_phase2d(rows: &[Row], min_runs: usize) -> Result<bool, String> {
    let res = evaluate_phase2d(rows, min_runs)?;
    let opt = |v: Option<f64>, unit: &str| match v {
        Some(x) => format!("{x:.1} {unit}, "),
        None => String::new(),
    };
    let all_open = all_equal(rows, "archive-open", "open_ok", 1.0, min_runs)?;
    let all_extract = all_equal(rows, "archive-extract", "extract_ok", 1.0, min_runs)?;
    let all_corrupt = all_equal(rows, "archive-corrupt", "corrupt_ok", 1.0, min_runs)?;
    let all_checks = all_equal(rows, "archive-checks", "checks_ok", 1.0, min_runs)?;
    let open_ok = in_range(res.open_ms, 0.0, ARCHIVE_OPEN_LIMIT_MS) && equals(res.open_ok, 1.0) && all_open;
    let warm_s = res.open_warm_ms.map(|x| format!("{x:.1} ms warm, ")).unwrap_or_default();
    let rows_s = res.rows.map(|x| format!("{x:.0} rows, ")).unwrap_or_default();
    println!(
        "  archive open (ZIP, 10,000 entries) <= {:.0} ms: median {:.2} ms ({warm_s}{rows_s}{} runs) -> {}",
        ARCHIVE_OPEN_LIMIT_MS, res.open_ms, res.open_runs, pf(open_ok)
    );
    let ram_ok = in_range(res.private_ws_mb, 0.0, ARCHIVE_MANAGER_RAM_MB);
    println!(
        "  manager RAM with an archive open <= {:.0} MB: median {:.2} MB private working set -> {}",
        ARCHIVE_MANAGER_RAM_MB, res.private_ws_mb, pf(ram_ok)
    );
    let extract_ok = in_range(res.extract_ms, 0.0, ARCHIVE_EXTRACT_LIMIT_MS)
        && equals(res.extract_bytes, ARCHIVE_EXTRACT_BYTES)
        && equals(res.extract_ok, 1.0)
        && all_extract;
    let rate_s = res.extract_mb_s.map(|x| format!("{x:.1} MB/s, ")).unwrap_or_default();
    println!(
        "  extract 1 GiB from ZIP <= {:.0} ms: median {:.2} ms ({rate_s}extract ok {}, {} runs) -> {}",
        ARCHIVE_EXTRACT_LIMIT_MS, res.extract_ms, res.extract_ok, res.extract_runs, pf(extract_ok)
    );
    let corrupt_ok = in_range(res.corrupt_ms, 0.0, ARCHIVE_CORRUPT_LIMIT_MS) && equals(res.corrupt_ok, 1.0) && all_corrupt;
    println!(
        "  corrupt archive error <= {:.0} ms: median {:.2} ms (corrupt ok {}, {} runs) -> {}",
        ARCHIVE_CORRUPT_LIMIT_MS, res.corrupt_ms, res.corrupt_ok, res.corrupt_runs, pf(corrupt_ok)
    );
    let checks_ok = equals(res.checks_ok, 1.0) && all_checks;
    println!(
        "  archive safety checks (zip-slip, cancel, temp cleanup, selection, password): ok {}, {} runs -> {}",
        res.checks_ok, res.checks_runs, pf(checks_ok)
    );
    println!("PHASE 2D GATE: {}", res.verdict.as_str());
    Ok(res.verdict == Verdict::Pass)
}

fn cmd_gate_phase2d(csv: &Path, rows: &[Row], min_runs: usize) -> i32 {
    println!("Phase 2D gate (from {})", csv.display());
    match report_phase2d(rows, min_runs) {
        Ok(true) => 0,
        Ok(false) => 1,
        Err(e) => {
            eprintln!("gate: {e}");
            2
        }
    }
}

/// Evaluate a Phase 3 sub-gate from its scenario table: every gate metric
/// needs at least `min_runs` runs. Boolean gates (min = limit = 1) must be 1
/// in every run; other metrics use the median within [min, limit].
pub fn evaluate_phase3(
    rows: &[Row],
    table: &[ScenarioDef],
    min_runs: usize,
) -> Result<(Verdict, Vec<String>), String> {
    let mut pass = true;
    let mut lines = Vec::new();
    for sc in table {
        for g in sc.gates {
            let (med, runs) = gate_series(rows, sc.name, g.metric, min_runs)?;
            let is_bool = g.min == Some(1.0) && g.limit == 1.0;
            let ok = if is_bool {
                all_equal(rows, sc.name, g.metric, 1.0, min_runs)?
            } else {
                let lo = g.min.unwrap_or(-f64::INFINITY);
                med >= lo && med <= g.limit
            };
            if !ok {
                pass = false;
            }
            let lim = if is_bool {
                "= 1 in every run".to_string()
            } else {
                match g.min {
                    Some(m) => format!("{}..{} {}", m, g.limit, g.unit),
                    None => format!("<= {} {}", g.limit, g.unit),
                }
            };
            lines.push(format!(
                "  {} / {}: median {:.3} ({} runs) limit {} -> {}",
                sc.name,
                g.metric,
                med,
                runs,
                lim,
                pf(ok)
            ));
        }
    }
    Ok((if pass { Verdict::Pass } else { Verdict::Stop }, lines))
}

fn cmd_gate_phase3(csv: &Path, rows: &[Row], min_runs: usize, phase: &str) -> i32 {
    let (label, table): (&str, &[ScenarioDef]) = match phase {
        "3a" => ("3A", PHASE3A),
        "3b" => ("3B", PHASE3B),
        "3c" => ("3C", PHASE3C),
        _ => ("3D", PHASE3D),
    };
    println!("Phase {label} gate (from {})", csv.display());
    match evaluate_phase3(rows, table, min_runs) {
        Ok((verdict, lines)) => {
            for l in lines {
                println!("{l}");
            }
            println!("PHASE {label} GATE: {}", verdict.as_str());
            if verdict == Verdict::Pass {
                0
            } else {
                1
            }
        }
        Err(e) => {
            eprintln!("gate: {e}");
            2
        }
    }
}

fn cmd_gate_phase1d(csv: &Path, rows: &[Row], min_runs: usize) -> i32 {
    println!("Phase 1D gate (from {})", csv.display());
    match report_phase1d(rows, min_runs) {
        Ok(true) => 0,
        Ok(false) => 1,
        Err(e) => {
            eprintln!("gate: {e}");
            2
        }
    }
}

fn cmd_gate_phase1e(csv: &Path, rows: &[Row], min_runs: usize) -> i32 {
    println!("Phase 1E gate (from {})", csv.display());
    match report_phase1e(rows, min_runs) {
        Ok(true) => 0,
        Ok(false) => 1,
        Err(e) => {
            eprintln!("gate: {e}");
            2
        }
    }
}

fn cmd_gate_phase1f(csv: &Path, rows: &[Row], min_runs: usize) -> i32 {
    println!("Phase 1F gate (from {})", csv.display());
    match report_phase1f(rows, min_runs) {
        Ok(true) => 0,
        Ok(false) => 1,
        Err(e) => {
            eprintln!("gate: {e}");
            2
        }
    }
}

/// Phase 1 gate: every Phase 1 number from the build plan, read from the six
/// phase CSVs in `dir` (phase1a-runs.csv .. phase1f-runs.csv).
pub fn cmd_gate_phase1(dir: &Path, min_runs: usize, baseline_dir: &Path) -> i32 {
    println!("Phase 1 gate: all Phase 1 numbers (from {})", dir.display());
    let mut all_ok = true;
    let mut error = false;
    let baselines = compare::load(baseline_dir);
    for (label, file) in [
        ("1A", "phase1a-runs.csv"),
        ("1B", "phase1b-runs.csv"),
        ("1C", "phase1c-runs.csv"),
        ("1D", "phase1d-runs.csv"),
        ("1E", "phase1e-runs.csv"),
        ("1F", "phase1f-runs.csv"),
    ] {
        let csv = dir.join(file);
        let rows = match read_rows(&csv) {
            Ok(r) => r,
            Err(e) => {
                println!("Phase {label}: no results ({e})");
                all_ok = false;
                error = true;
                continue;
            }
        };
        let code = match label {
            "1A" => cmd_gate_phase1a(&csv, &rows, min_runs),
            "1B" => cmd_gate_phase1b(&csv, &rows, min_runs),
            "1C" => cmd_gate_phase1c(&csv, &rows, min_runs),
            "1D" => cmd_gate_phase1d(&csv, &rows, min_runs),
            "1E" => cmd_gate_phase1e(&csv, &rows, min_runs),
            _ => cmd_gate_phase1f(&csv, &rows, min_runs),
        };
        match code {
            0 => {}
            2 => {
                all_ok = false;
                error = true;
            }
            _ => all_ok = false,
        }
        compare::print_comparison(&rows, &baselines);
    }
    println!("PHASE 1 GATE: {}", if all_ok { "PASS" } else { "FAIL" });
    if all_ok {
        0
    } else if error {
        2
    } else {
        1
    }
}

fn cmd_gate_phase0(csv: &Path, rows: &[Row], min_runs: usize) -> i32 {
    match evaluate_phase0(rows, min_runs) {
        Ok(res) => {
            println!("Phase 0 exit gate (from {})", csv.display());
            println!(
                "  open 100,000 files, warm: median {:.2} ms over {} runs  (limit <= {:.0} ms)  -> {}",
                res.open_ms,
                res.open_runs,
                OPEN_LIMIT_MS,
                if res.open_ms <= OPEN_LIMIT_MS { "PASS" } else { "FAIL" }
            );
            println!(
                "  private memory, 100,000 rows: median {:.2} MB over {} runs  (full pass <= {:.0} MB, pass with work <= {:.0} MB)  -> {}",
                res.ram_mb,
                res.ram_runs,
                RAM_FULL_MB,
                RAM_WORK_MB,
                if res.ram_mb <= RAM_FULL_MB {
                    "FULL PASS"
                } else if res.ram_mb <= RAM_WORK_MB {
                    "PASS WITH WORK"
                } else {
                    "FAIL"
                }
            );
            println!("PHASE 0 GATE: {}", res.verdict.as_str());
            match res.verdict {
                Verdict::Pass => 0,
                Verdict::PassWithWork => 3,
                Verdict::Stop => 1,
            }
        }
        Err(e) => {
            eprintln!("gate: {e}");
            2
        }
    }
}

fn cmd_gate_phase1a(csv: &Path, rows: &[Row], min_runs: usize) -> i32 {
    match evaluate_phase1a(rows, min_runs) {
        Ok(res) => {
            println!("Phase 1A gate (from {})", csv.display());
            println!(
                "  empty window private memory: median {:.2} MB over {} runs  (limit <= {:.0} MB)  -> {}",
                res.empty_ram_mb,
                res.ram_runs,
                EMPTY_RAM_LIMIT_MB,
                if res.empty_ram_mb <= EMPTY_RAM_LIMIT_MB { "PASS" } else { "FAIL" }
            );
            println!(
                "  cold empty open: median {:.2} ms over {} runs  (limit <= {:.0} ms)  -> {}",
                res.cold_open_ms,
                res.cold_runs,
                COLD_EMPTY_LIMIT_MS,
                if res.cold_open_ms <= COLD_EMPTY_LIMIT_MS { "PASS" } else { "FAIL" }
            );
            println!(
                "  idle CPU, empty window: median {:.2}% over {} runs  (limit == 0%)  -> {}",
                res.idle_cpu_pct,
                res.cpu_runs,
                if res.idle_cpu_pct <= IDLE_CPU_LIMIT_PCT { "PASS" } else { "FAIL" }
            );
            println!("PHASE 1A GATE: {}", res.verdict.as_str());
            match res.verdict {
                Verdict::Pass => 0,
                _ => 1,
            }
        }
        Err(e) => {
            eprintln!("gate: {e}");
            2
        }
    }
}

fn cmd_gate_phase1b(csv: &Path, rows: &[Row], min_runs: usize) -> i32 {
    match evaluate_phase1b(rows, min_runs) {
        Ok(res) => {
            println!("Phase 1B gate (from {})", csv.display());
            println!(
                "  open 100,000 files, warm: median {:.2} ms over {} runs  (limit <= {:.0} ms)  -> {}",
                res.open_ms,
                res.open_runs,
                OPEN_LIMIT_MS,
                if res.open_ms <= OPEN_LIMIT_MS { "PASS" } else { "FAIL" }
            );
            println!(
                "  open 100,000 files, cold: median {:.2} ms over {} runs  (limit <= {:.0} ms)  -> {}",
                res.cold_ms,
                res.cold_runs,
                COLD_100K_LIMIT_MS,
                if res.cold_ms <= COLD_100K_LIMIT_MS { "PASS" } else { "FAIL" }
            );
            println!(
                "  private memory, 100,000 rows: median {:.2} MB over {} runs  (limit <= {:.0} MB)  -> {}",
                res.ram_mb,
                res.ram_runs,
                RAM_FULL_MB,
                if res.ram_mb <= RAM_FULL_MB { "PASS" } else { "FAIL" }
            );
            println!(
                "  painted rows per frame (scroll): median {:.2} over {} runs  (limit {:.0}..{:.0} rows)  -> {}",
                res.painted_rows,
                res.paint_runs,
                PAINTED_ROWS_MIN,
                PAINTED_ROWS_MAX,
                if (PAINTED_ROWS_MIN..=PAINTED_ROWS_MAX).contains(&res.painted_rows) { "PASS" } else { "FAIL" }
            );
            println!(
                "  max painted rows in a session: median {:.2} over {} runs  (limit <= {:.0} rows)  -> {}",
                res.max_painted_rows,
                res.paint_runs,
                PAINTED_ROWS_MAX,
                if res.max_painted_rows <= PAINTED_ROWS_MAX { "PASS" } else { "FAIL" }
            );
            println!("PHASE 1B GATE: {}", res.verdict.as_str());
            match res.verdict {
                Verdict::Pass => 0,
                _ => 1,
            }
        }
        Err(e) => {
            eprintln!("gate: {e}");
            2
        }
    }
}

#[derive(Debug)]
pub struct Gate1cResult {
    pub empty_ram_mb: f64,
    pub empty_runs: usize,
    pub tab_delta_mb: f64,
    pub tab_runs: usize,
    pub tabs_open_ms: f64,
    pub open_runs: usize,
    pub memory_growth_mb: f64,
    pub cycle_runs: usize,
    pub verdict: Verdict,
}

fn cmd_gate_phase1c(csv: &Path, rows: &[Row], min_runs: usize) -> i32 {
    match evaluate_phase1c(rows, min_runs) {
        Ok(res) => {
            println!("Phase 1C gate (from {})", csv.display());
            println!(
                "  empty window private memory: median {:.2} MB over {} runs  (limit <= {:.0} MB)  -> {}",
                res.empty_ram_mb,
                res.empty_runs,
                EMPTY_RAM_LIMIT_MB,
                if res.empty_ram_mb <= EMPTY_RAM_LIMIT_MB { "PASS" } else { "FAIL" }
            );
            println!(
                "  one extra tab on 100,000 rows: median {:.2} MB added over {} runs  (limit <= {:.0} MB)  -> {}",
                res.tab_delta_mb,
                res.tab_runs,
                TAB_DELTA_LIMIT_MB,
                if res.tab_delta_mb <= TAB_DELTA_LIMIT_MB { "PASS" } else { "FAIL" }
            );
            println!(
                "  9 extra tabs open on 100,000 rows: median {:.2} ms over {} runs  (limit <= {:.0} ms)  -> {}",
                res.tabs_open_ms,
                res.open_runs,
                TABS_OPEN_9_LIMIT_MS,
                if res.tabs_open_ms <= TABS_OPEN_9_LIMIT_MS { "PASS" } else { "FAIL" }
            );
            println!(
                "  50 open/close tab cycles: median {:.2} MB memory growth over {} runs  (limit <= {:.0} MB)  -> {}",
                res.memory_growth_mb,
                res.cycle_runs,
                TAB_CYCLES_GROWTH_LIMIT_MB,
                if res.memory_growth_mb <= TAB_CYCLES_GROWTH_LIMIT_MB { "PASS" } else { "FAIL" }
            );
            println!("PHASE 1C GATE: {}", res.verdict.as_str());
            match res.verdict {
                Verdict::Pass => 0,
                _ => 1,
            }
        }
        Err(e) => {
            eprintln!("gate: {e}");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(scenario: &str, metric: &str, value: f64) -> Row {
        Row {
            date: "2026-12-24T00:00:00Z".into(),
            run: 1,
            target: "coredir".into(),
            version: "coredir 0.1.0".into(),
            scenario: scenario.into(),
            metric: metric.into(),
            unit: "".into(),
            value,
            pc: "".into(),
            note: "".into(),
        }
    }

    fn rows_with(open: &[f64], ram: &[f64]) -> Vec<Row> {
        let mut rows = Vec::new();
        for &v in open {
            rows.push(row("open-100k-warm", "open_ms", v));
        }
        for &v in ram {
            rows.push(row("ram-100k", "private_ws_mb", v));
        }
        rows
    }

    fn rows_1a(ram: &[f64], cold: &[f64], cpu: &[f64]) -> Vec<Row> {
        let mut rows = Vec::new();
        for &v in ram {
            rows.push(row("idle-empty", "private_ws_mb", v));
        }
        for &v in cold {
            rows.push(row("open-empty-cold", "open_ms", v));
        }
        for &v in cpu {
            rows.push(row("idle-empty", "cpu_pct", v));
        }
        rows
    }

    fn rows_1b(warm: f64, cold: f64, ram: f64, painted: f64, max_painted: f64) -> Vec<Row> {
        let mut rows = Vec::new();
        for _ in 0..5 {
            rows.push(row("open-100k-warm", "open_ms", warm));
            rows.push(row("open-100k-cold", "open_ms", cold));
            rows.push(row("ram-100k", "private_ws_mb", ram));
            rows.push(row("scroll-100k", "painted_rows", painted));
            rows.push(row("scroll-100k", "max_painted_rows", max_painted));
        }
        rows
    }

    fn rows_1c(empty: f64, tab_delta: f64, open9: f64, growth: f64) -> Vec<Row> {
        let mut rows = Vec::new();
        for _ in 0..5 {
            rows.push(row("empty-window", "private_ws_mb", empty));
            rows.push(row("tab-extra-ram", "tab_delta_mb", tab_delta));
            rows.push(row("tabs-open-9", "tabs_open_ms", open9));
            rows.push(row("tab-cycles-50", "memory_growth_mb", growth));
        }
        rows
    }

    #[test]
    fn phase1c_thresholds() {
        let pass = evaluate_phase1c(&rows_1c(15.0, 0.2, 30.0, 0.1), 5).unwrap();
        assert_eq!(pass.verdict, Verdict::Pass);
        assert_eq!(pass.open_runs, 5);
        assert_eq!(pass.cycle_runs, 5);

        // Exact limits pass and negative delta (memory freed) is fine.
        let edges = evaluate_phase1c(&rows_1c(22.0, 2.0, 200.0, 2.0), 5).unwrap();
        assert_eq!(edges.verdict, Verdict::Pass);
        let freed = evaluate_phase1c(&rows_1c(15.0, -1.0, 30.0, -0.5), 5).unwrap();
        assert_eq!(freed.verdict, Verdict::Pass);

        assert_eq!(evaluate_phase1c(&rows_1c(22.1, 0.2, 30.0, 0.1), 5).unwrap().verdict, Verdict::Stop);
        assert_eq!(evaluate_phase1c(&rows_1c(15.0, 2.1, 30.0, 0.1), 5).unwrap().verdict, Verdict::Stop);
        assert_eq!(evaluate_phase1c(&rows_1c(15.0, 0.2, 200.1, 0.1), 5).unwrap().verdict, Verdict::Stop);
        assert_eq!(evaluate_phase1c(&rows_1c(15.0, 0.2, 30.0, 2.1), 5).unwrap().verdict, Verdict::Stop);

        assert!(evaluate_phase1c(&rows_1c(15.0, 0.2, 30.0, 0.1)[..15], 5).is_err());
        let mut missing = rows_1c(15.0, 0.2, 30.0, 0.1);
        missing.retain(|r| r.scenario != "tab-cycles-50");
        assert!(evaluate_phase1c(&missing, 5).is_err());
    }

    fn set_metric(rows: &mut [Row], scenario: &str, metric: &str, v: f64) {
        let mut hit = false;
        for r in rows.iter_mut() {
            if r.scenario == scenario && r.metric == metric {
                r.value = v;
                hit = true;
            }
        }
        assert!(hit, "no rows for {scenario} / {metric} in the test set");
    }

    fn rows_1d() -> Vec<Row> {
        let mut rows = Vec::new();
        for _ in 0..5 {
            rows.push(row("icon-cache", "icon_cache_mb", 0.02));
            rows.push(row("icon-cache", "icon_cache_mb_after_flood", 3.9));
            rows.push(row("icon-cache", "icon_evictions_after_flood", 420.0));
            rows.push(row("icon-cache", "icons_loaded", 2.0));
            rows.push(row("menu-20", "menu_ms", 4.0));
            rows.push(row("menu-20", "menu_items", 20.0));
            rows.push(row("menu-20", "real_menu_ms", 12.0));
            rows.push(row("menu-20", "real_menu_ok", 1.0));
            rows.push(row("menu-hang", "hang_caught_ms", 1905.0));
            rows.push(row("menu-hang", "ping_max_ms", 3.0));
            rows.push(row("menu-hang", "menu_fallback", 1.0));
            rows.push(row("photos-5k-warm", "open_ms", 25.0));
            rows.push(row("photos-5k-warm", "rows", 5000.0));
            rows.push(row("photos-5k-warm", "painted_rows", 37.0));
        }
        rows
    }

    fn rows_1e() -> Vec<Row> {
        let mut rows = Vec::new();
        for _ in 0..5 {
            rows.push(row("copy-10k", "copy_ms", 300.0));
            rows.push(row("copy-10k", "ok", 1.0));
            rows.push(row("copy-10k", "failed", 0.0));
            rows.push(row("copy-10k", "files_ok", 10_000.0));
            rows.push(row("copy-10k", "bytes_ok", 40_960_000.0));
            rows.push(row("copy-10k", "disk_files", 10_000.0));
            rows.push(row("copy-10k", "attrs_ok", 1.0));
            rows.push(row("copy-10k", "times_ok", 1.0));
            rows.push(row("copy-large", "copy_ms", 900.0));
            rows.push(row("copy-large", "ok", 1.0));
            rows.push(row("copy-large", "failed", 0.0));
            rows.push(row("copy-large", "bytes_ok", 4_617_089_024.0));
            rows.push(row("copy-large", "size_ok", 1.0));
            rows.push(row("copy-large", "content_ok", 1.0));
            rows.push(row("copy-large", "attrs_ok", 1.0));
            rows.push(row("copy-large", "times_ok", 1.0));
            rows.push(row("delete-20k", "delete_ms", 200.0));
            rows.push(row("delete-20k", "undo_ms", 800.0));
            rows.push(row("delete-20k", "files_deleted", 20_000.0));
            rows.push(row("delete-20k", "files_restored", 20_000.0));
            rows.push(row("delete-20k", "files_back", 20_000.0));
            rows.push(row("delete-20k", "failed", 0.0));
            rows.push(row("delete-20k", "delete_ok", 1.0));
            rows.push(row("delete-20k", "undo_failed", 0.0));
            rows.push(row("delete-20k", "undo_ok", 1.0));
            rows.push(row("kill-safety", "kills", 20.0));
            rows.push(row("kill-safety", "kill_pass", 1.0));
            rows.push(row("kill-safety", "bad_files", 0.0));
            rows.push(row("kill-safety", "broken_journal", 0.0));
            rows.push(row("kill-safety", "restore_bad", 0.0));
        }
        rows
    }

    fn rows_1f() -> Vec<Row> {
        let mut rows = Vec::new();
        for _ in 0..5 {
            rows.push(row("helper-idle", "helper_ws_mb", 1.8));
            rows.push(row("helper-idle", "helper_exit", 1.0));
            rows.push(row("helper-idle", "helper_left", 0.0));
        }
        rows
    }

    fn rows_2a() -> Vec<Row> {
        let mut rows = Vec::new();
        for _ in 0..5 {
            rows.push(row("index-query-5m", "query_ms", 1.5));
            rows.push(row("index-query-5m", "type_ms", 33.0));
            rows.push(row("index-query-5m", "index_ram_mb", 2.5));
            rows.push(row("index-query-5m", "entries", 5_000_000.0));
            rows.push(row("index-query-5m", "query_ok", 1.0));
            rows.push(row("index-build-100k", "build_ms", 250.0));
            rows.push(row("index-build-100k", "scan_ms", 150.0));
            rows.push(row("index-build-100k", "write_ms", 100.0));
            rows.push(row("index-build-100k", "entries", 100_000.0));
            rows.push(row("index-build-100k", "build_ok", 1.0));
        }
        rows
    }

    #[test]
    fn phase1d_thresholds() {
        let pass = evaluate_phase1d(&rows_1d(), 5).unwrap();
        assert_eq!(pass.verdict, Verdict::Pass);
        assert_eq!(pass.menu_runs, 5);
        assert_eq!(pass.hang_runs, 5);
        assert_eq!(pass.photo_runs, 5);

        // Exact limits pass.
        let mut edges = rows_1d();
        set_metric(&mut edges, "icon-cache", "icon_cache_mb", 4.0);
        set_metric(&mut edges, "icon-cache", "icon_cache_mb_after_flood", 4.0);
        set_metric(&mut edges, "icon-cache", "icon_evictions_after_flood", 300.0);
        set_metric(&mut edges, "menu-20", "menu_ms", 60.0);
        set_metric(&mut edges, "menu-20", "real_menu_ms", 60.0);
        set_metric(&mut edges, "menu-hang", "hang_caught_ms", 2000.0);
        set_metric(&mut edges, "menu-hang", "ping_max_ms", 100.0);
        set_metric(&mut edges, "photos-5k-warm", "open_ms", 120.0);
        set_metric(&mut edges, "photos-5k-warm", "painted_rows", 50.0);
        assert_eq!(evaluate_phase1d(&edges, 5).unwrap().verdict, Verdict::Pass);

        for (scenario, metric, bad) in [
            ("icon-cache", "icon_cache_mb", 4.1),
            ("icon-cache", "icon_cache_mb_after_flood", 4.1),
            ("icon-cache", "icon_evictions_after_flood", 299.0),
            ("icon-cache", "icons_loaded", 0.0),
            ("menu-20", "menu_ms", 60.1),
            ("menu-20", "menu_items", 19.0),
            ("menu-20", "real_menu_ms", 60.1),
            ("menu-20", "real_menu_ok", 0.0),
            ("menu-hang", "hang_caught_ms", 2000.1),
            ("menu-hang", "ping_max_ms", 100.1),
            ("menu-hang", "menu_fallback", 0.0),
            ("photos-5k-warm", "open_ms", 120.1),
            ("photos-5k-warm", "rows", 4999.0),
            ("photos-5k-warm", "painted_rows", 0.0),
        ] {
            let mut rows = rows_1d();
            set_metric(&mut rows, scenario, metric, bad);
            assert_eq!(
                evaluate_phase1d(&rows, 5).unwrap().verdict,
                Verdict::Stop,
                "{scenario} / {metric} = {bad} must fail"
            );
        }
        // Missing fields are recorded as -1: the gate must fail, not pass.
        let mut missing = rows_1d();
        set_metric(&mut missing, "menu-hang", "hang_caught_ms", -1.0);
        assert_eq!(evaluate_phase1d(&missing, 5).unwrap().verdict, Verdict::Stop);
        let mut missing = rows_1d();
        set_metric(&mut missing, "icon-cache", "icon_cache_mb_after_flood", -1.0);
        assert_eq!(evaluate_phase1d(&missing, 5).unwrap().verdict, Verdict::Stop);

        assert!(evaluate_phase1d(&rows_1d()[..10], 5).is_err());
        let mut no_menu = rows_1d();
        no_menu.retain(|r| r.scenario != "menu-20");
        assert!(evaluate_phase1d(&no_menu, 5).is_err());
    }

    #[test]
    fn phase1e_thresholds() {
        let pass = evaluate_phase1e(&rows_1e(), 5).unwrap();
        assert_eq!(pass.verdict, Verdict::Pass);
        assert_eq!(pass.runs, 5);

        let mut edges = rows_1e();
        set_metric(&mut edges, "copy-10k", "copy_ms", 800.0);
        set_metric(&mut edges, "copy-large", "copy_ms", 1300.0);
        set_metric(&mut edges, "delete-20k", "delete_ms", 500.0);
        set_metric(&mut edges, "delete-20k", "undo_ms", 2000.0);
        assert_eq!(evaluate_phase1e(&edges, 5).unwrap().verdict, Verdict::Pass);

        for (scenario, metric, bad) in [
            ("copy-10k", "copy_ms", 800.1),
            ("copy-10k", "ok", 0.0),
            ("copy-10k", "failed", 1.0),
            ("copy-10k", "files_ok", 9999.0),
            ("copy-10k", "bytes_ok", 40_959_999.0),
            ("copy-10k", "disk_files", 9999.0),
            ("copy-10k", "attrs_ok", 0.0),
            ("copy-10k", "times_ok", 0.0),
            ("copy-large", "copy_ms", 1300.1),
            ("copy-large", "ok", 0.0),
            ("copy-large", "failed", 1.0),
            ("copy-large", "bytes_ok", 4_617_089_023.0),
            ("copy-large", "size_ok", 0.0),
            ("copy-large", "content_ok", 0.0),
            ("copy-large", "attrs_ok", 0.0),
            ("copy-large", "times_ok", 0.0),
            ("delete-20k", "delete_ms", 500.1),
            ("delete-20k", "undo_ms", 2000.1),
            ("delete-20k", "files_deleted", 19_999.0),
            ("delete-20k", "files_restored", 19_999.0),
            ("delete-20k", "files_back", 19_999.0),
            ("delete-20k", "failed", 1.0),
            ("delete-20k", "undo_failed", 1.0),
            ("delete-20k", "undo_ok", 0.0),
            ("kill-safety", "kill_pass", 0.0),
            ("kill-safety", "kills", 19.0),
            ("kill-safety", "bad_files", 1.0),
            ("kill-safety", "broken_journal", 1.0),
            ("kill-safety", "restore_bad", 1.0),
        ] {
            let mut rows = rows_1e();
            set_metric(&mut rows, scenario, metric, bad);
            assert_eq!(
                evaluate_phase1e(&rows, 5).unwrap().verdict,
                Verdict::Stop,
                "{scenario} / {metric} = {bad} must fail"
            );
        }
        let mut missing = rows_1e();
        set_metric(&mut missing, "copy-large", "copy_ms", -1.0);
        assert_eq!(evaluate_phase1e(&missing, 5).unwrap().verdict, Verdict::Stop);
        // A CSV without the copy-large content check cannot pass the gate.
        let mut no_content = rows_1e();
        no_content.retain(|r| !(r.scenario == "copy-large" && r.metric == "content_ok"));
        assert!(evaluate_phase1e(&no_content, 5).is_err());
        // A CSV without the copy metadata checks cannot pass the gate.
        for (scenario, metric) in [
            ("copy-10k", "attrs_ok"),
            ("copy-10k", "times_ok"),
            ("copy-large", "attrs_ok"),
            ("copy-large", "times_ok"),
        ] {
            let mut no_meta = rows_1e();
            no_meta.retain(|r| !(r.scenario == scenario && r.metric == metric));
            assert!(
                evaluate_phase1e(&no_meta, 5).is_err(),
                "missing {scenario} / {metric} must be an error"
            );
        }

        let mut no_kill = rows_1e();
        no_kill.retain(|r| r.scenario != "kill-safety");
        assert!(evaluate_phase1e(&no_kill, 5).is_err());
        assert!(evaluate_phase1e(&rows_1e()[..20], 5).is_err());
    }

    #[test]
    fn phase1f_thresholds() {
        let pass = evaluate_phase1f(&rows_1f(), 5).unwrap();
        assert_eq!(pass.verdict, Verdict::Pass);
        assert_eq!(pass.runs, 5);
        let mut edges = rows_1f();
        set_metric(&mut edges, "helper-idle", "helper_ws_mb", 6.0);
        assert_eq!(evaluate_phase1f(&edges, 5).unwrap().verdict, Verdict::Pass);
        for (metric, bad) in [("helper_ws_mb", 6.1), ("helper_ws_mb", -1.0), ("helper_exit", 0.0), ("helper_left", 1.0)] {
            let mut rows = rows_1f();
            set_metric(&mut rows, "helper-idle", metric, bad);
            assert_eq!(evaluate_phase1f(&rows, 5).unwrap().verdict, Verdict::Stop, "{metric} = {bad} must fail");
        }
        assert!(evaluate_phase1f(&rows_1f()[..4], 5).is_err());
    }

    fn add_build_1m(rows: &mut Vec<Row>, scenario: &str, build_ms: f64, entries: f64, ok: f64, elevated: f64) {
        for _ in 0..5 {
            rows.push(row(scenario, "build_ms", build_ms));
            rows.push(row(scenario, "entries", entries));
            rows.push(row(scenario, "build_ok", ok));
            rows.push(row(scenario, "elevated", elevated));
        }
    }

    fn add_live(rows: &mut Vec<Row>, find_ms: f64, live_ok: f64, caught_up: f64, reload_ok: f64) {
        for _ in 0..5 {
            rows.push(row("index-live", "find_ms", find_ms));
            rows.push(row("index-live", "live_ok", live_ok));
            rows.push(row("index-live", "caught_up", caught_up));
            rows.push(row("index-live", "reload_ok", reload_ok));
            rows.push(row("index-live", "elevated", 0.0));
        }
    }

    fn add_autocomplete(rows: &mut Vec<Row>, ac_ms: f64, ac_ok: f64) {
        for _ in 0..5 {
            rows.push(row("index-autocomplete", "ac_ms", ac_ms));
            rows.push(row("index-autocomplete", "ac_ok", ac_ok));
            rows.push(row("index-autocomplete", "elevated", 0.0));
        }
    }

    fn add_startup(rows: &mut Vec<Row>, startup_ms: f64, found_ms: f64, startup_ok: f64) {
        for _ in 0..5 {
            rows.push(row("index-startup", "startup_ms", startup_ms));
            rows.push(row("index-startup", "found_ms", found_ms));
            rows.push(row("index-startup", "startup_ok", startup_ok));
            rows.push(row("index-startup", "elevated", 0.0));
        }
    }

    fn add_health(rows: &mut Vec<Row>, ui_ping_ms: f64, health_ok: f64, rebuilt_ok: f64, bad_reported: f64) {
        for _ in 0..5 {
            rows.push(row("index-health", "ui_ping_ms", ui_ping_ms));
            rows.push(row("index-health", "health_ok", health_ok));
            rows.push(row("index-health", "rebuilt_ok", rebuilt_ok));
            rows.push(row("index-health", "bad_reported", bad_reported));
            rows.push(row("index-health", "elevated", 0.0));
        }
    }

    #[test]
    fn phase2a_thresholds() {
        // Query and 100k rows pass, but the 1M builds and the live-update rows
        // are absent: the gate stays STOP while those rows are missing.
        let pending = evaluate_phase2a(&rows_2a(), 5).unwrap();
        assert_eq!(pending.verdict, Verdict::Stop);
        assert!(pending.build_1m.ms.is_none());
        assert!(pending.build_1m_admin.ms.is_none());
        assert!(pending.live_ms.is_none());
        assert!(pending.live_ok.is_none());
        assert_eq!(pending.live_runs, 0);

        assert!(pending.ac_ms.is_none());
        assert!(pending.startup_ms.is_none());
        assert!(pending.ui_ping_ms.is_none());

        // Only one of the two 1M builds measured is still STOP.
        let mut only_scan = rows_2a();
        add_build_1m(&mut only_scan, "index-build-1m", 30_000.0, 1_000_000.0, 1.0, 0.0);
        add_live(&mut only_scan, 250.0, 1.0, 1.0, 1.0);
        add_autocomplete(&mut only_scan, 35.0, 1.0);
        add_startup(&mut only_scan, 300.0, 200.0, 1.0);
        add_health(&mut only_scan, 10.0, 1.0, 1.0, 1.0);
        assert_eq!(evaluate_phase2a(&only_scan, 5).unwrap().verdict, Verdict::Stop);
        let mut only_admin = rows_2a();
        add_build_1m(&mut only_admin, "index-build-1m-admin", 2_500.0, 1_000_000.0, 1.0, 1.0);
        add_live(&mut only_admin, 250.0, 1.0, 1.0, 1.0);
        add_autocomplete(&mut only_admin, 35.0, 1.0);
        add_startup(&mut only_admin, 300.0, 200.0, 1.0);
        add_health(&mut only_admin, 10.0, 1.0, 1.0, 1.0);
        assert_eq!(evaluate_phase2a(&only_admin, 5).unwrap().verdict, Verdict::Stop);

        // Both 1M builds, but no live rows: still STOP.
        let mut no_live = rows_2a();
        add_build_1m(&mut no_live, "index-build-1m", 30_000.0, 1_000_000.0, 1.0, 0.0);
        add_build_1m(&mut no_live, "index-build-1m-admin", 2_500.0, 1_000_000.0, 1.0, 1.0);
        add_autocomplete(&mut no_live, 35.0, 1.0);
        add_startup(&mut no_live, 300.0, 200.0, 1.0);
        add_health(&mut no_live, 10.0, 1.0, 1.0, 1.0);
        assert_eq!(evaluate_phase2a(&no_live, 5).unwrap().verdict, Verdict::Stop);

        // Old build and live rows but no D-097 scenario rows: still STOP.
        let mut no_d097 = rows_2a();
        add_build_1m(&mut no_d097, "index-build-1m", 30_000.0, 1_000_000.0, 1.0, 0.0);
        add_build_1m(&mut no_d097, "index-build-1m-admin", 2_500.0, 1_000_000.0, 1.0, 1.0);
        add_live(&mut no_d097, 250.0, 1.0, 1.0, 1.0);
        assert_eq!(evaluate_phase2a(&no_d097, 5).unwrap().verdict, Verdict::Stop);

        // With both 1M builds, the live rows and the D-097 rows present and
        // in range, the gate passes.
        let mut full = no_d097.clone();
        add_autocomplete(&mut full, 35.0, 1.0);
        add_startup(&mut full, 300.0, 200.0, 1.0);
        add_health(&mut full, 10.0, 1.0, 1.0, 1.0);
        let pass = evaluate_phase2a(&full, 5).unwrap();
        assert_eq!(pass.verdict, Verdict::Pass);
        assert_eq!(pass.ac_ms, Some(35.0));
        assert_eq!(pass.ac_ok, Some(1.0));
        assert_eq!(pass.startup_ms, Some(300.0));
        assert_eq!(pass.found_ms, Some(200.0));
        assert_eq!(pass.ui_ping_ms, Some(10.0));
        assert_eq!(pass.health_runs, 5);
        assert_eq!(pass.query_runs, 5);
        assert_eq!(pass.build_runs, 5);
        assert_eq!(pass.build_1m.ms, Some(30_000.0));
        assert_eq!(pass.build_1m_admin.ms, Some(2_500.0));
        assert_eq!(pass.build_1m.runs, 5);
        assert_eq!(pass.build_1m_admin.runs, 5);
        assert_eq!(pass.live_ms, Some(250.0));
        assert_eq!(pass.live_ok, Some(1.0));
        assert_eq!(pass.caught_up, Some(1.0));
        assert_eq!(pass.reload_ok, Some(1.0));
        assert_eq!(pass.live_elevated, Some(0.0));
        assert_eq!(pass.live_runs, 5);

        // Limits are inclusive; over-limit, wrong-shell and missing (-1) values fail.
        let mut edges = full.clone();
        set_metric(&mut edges, "index-query-5m", "query_ms", 20.0);
        set_metric(&mut edges, "index-query-5m", "type_ms", 50.0);
        set_metric(&mut edges, "index-query-5m", "index_ram_mb", 6.0);
        set_metric(&mut edges, "index-build-1m", "build_ms", 60_000.0);
        set_metric(&mut edges, "index-build-1m-admin", "build_ms", 5_000.0);
        set_metric(&mut edges, "index-live", "find_ms", 1_000.0);
        set_metric(&mut edges, "index-autocomplete", "ac_ms", 50.0);
        set_metric(&mut edges, "index-startup", "startup_ms", 1_000.0);
        set_metric(&mut edges, "index-startup", "found_ms", 1_000.0);
        set_metric(&mut edges, "index-health", "ui_ping_ms", 200.0);
        assert_eq!(evaluate_phase2a(&edges, 5).unwrap().verdict, Verdict::Pass);
        for (scenario, metric, bad) in [
            ("index-query-5m", "query_ms", 20.1),
            ("index-query-5m", "query_ms", -1.0),
            ("index-query-5m", "type_ms", 50.1),
            ("index-query-5m", "index_ram_mb", 6.1),
            ("index-query-5m", "entries", 4_999_999.0),
            ("index-query-5m", "query_ok", 0.0),
            ("index-build-100k", "entries", 99_999.0),
            ("index-build-100k", "build_ok", 0.0),
            ("index-build-1m", "build_ms", 60_001.0),
            ("index-build-1m", "build_ms", -1.0),
            ("index-build-1m", "entries", 999_999.0),
            ("index-build-1m", "build_ok", 0.0),
            // A no-admin row from an elevated shell is not valid evidence.
            ("index-build-1m", "elevated", 1.0),
            ("index-build-1m-admin", "build_ms", 5_001.0),
            ("index-build-1m-admin", "build_ms", -1.0),
            ("index-build-1m-admin", "entries", 999_999.0),
            ("index-build-1m-admin", "build_ok", 0.0),
            // An admin row from a normal shell is not valid evidence either.
            ("index-build-1m-admin", "elevated", 0.0),
            ("index-live", "find_ms", 1_001.0),
            ("index-live", "live_ok", 0.0),
            ("index-live", "caught_up", 0.0),
            ("index-live", "reload_ok", 0.0),
            // A live row from an elevated shell is not valid evidence.
            ("index-live", "elevated", 1.0),
            ("index-autocomplete", "ac_ms", 50.1),
            ("index-autocomplete", "ac_ms", -1.0),
            ("index-autocomplete", "ac_ok", 0.0),
            ("index-autocomplete", "elevated", 1.0),
            ("index-startup", "startup_ms", 1_000.1),
            ("index-startup", "startup_ms", -1.0),
            ("index-startup", "found_ms", 1_000.1),
            ("index-startup", "found_ms", -1.0),
            ("index-startup", "startup_ok", 0.0),
            ("index-startup", "elevated", 1.0),
            ("index-health", "ui_ping_ms", 200.1),
            ("index-health", "ui_ping_ms", -1.0),
            ("index-health", "health_ok", 0.0),
            ("index-health", "rebuilt_ok", 0.0),
            ("index-health", "bad_reported", 0.0),
            ("index-health", "elevated", 1.0),
        ] {
            let mut rows = full.clone();
            set_metric(&mut rows, scenario, metric, bad);
            assert_eq!(
                evaluate_phase2a(&rows, 5).unwrap().verdict,
                Verdict::Stop,
                "{scenario} / {metric} = {bad} must fail"
            );
        }
        // The live-update checks are required: missing caught_up rows keep STOP.
        let mut no_caught = full.clone();
        no_caught.retain(|r| !(r.scenario == "index-live" && r.metric == "caught_up"));
        assert!(evaluate_phase2a(&no_caught, 5).unwrap().caught_up.is_none());
        assert_eq!(evaluate_phase2a(&no_caught, 5).unwrap().verdict, Verdict::Stop);

        // One failed live run out of five fails the check (no median hiding).
        for metric in ["live_ok", "caught_up", "reload_ok"] {
            let mut one_bad = full.clone();
            if let Some(r) = one_bad
                .iter_mut()
                .find(|r| r.scenario == "index-live" && r.metric == metric)
            {
                r.value = 0.0;
            }
            let res = evaluate_phase2a(&one_bad, 5).unwrap();
            assert_eq!(res.verdict, Verdict::Stop, "one failed {metric} run must fail");
            let got = match metric {
                "live_ok" => res.live_ok,
                "caught_up" => res.caught_up,
                _ => res.reload_ok,
            };
            assert_eq!(got, Some(0.0));
        }

        // One elevated live run out of five fails the check too.
        let mut one_elevated = full.clone();
        if let Some(r) = one_elevated
            .iter_mut()
            .find(|r| r.scenario == "index-live" && r.metric == "elevated")
        {
            r.value = 1.0;
        }
        let res = evaluate_phase2a(&one_elevated, 5).unwrap();
        assert_eq!(res.live_elevated, Some(1.0));
        assert_eq!(res.verdict, Verdict::Stop);

        // One wrong-shell or failed 1M run out of five fails the check too.
        let mut one_1m_elevated = full.clone();
        if let Some(r) = one_1m_elevated
            .iter_mut()
            .find(|r| r.scenario == "index-build-1m" && r.metric == "elevated")
        {
            r.value = 1.0;
        }
        let res = evaluate_phase2a(&one_1m_elevated, 5).unwrap();
        assert_eq!(res.build_1m.elevated, Some(1.0));
        assert_eq!(res.verdict, Verdict::Stop);
        let mut one_1m_admin = full.clone();
        if let Some(r) = one_1m_admin
            .iter_mut()
            .find(|r| r.scenario == "index-build-1m-admin" && r.metric == "build_ok")
        {
            r.value = 0.0;
        }
        let res = evaluate_phase2a(&one_1m_admin, 5).unwrap();
        assert_eq!(res.build_1m_admin.build_ok, Some(0.0));
        assert_eq!(res.verdict, Verdict::Stop);

        // Too few runs of one 1M or live metric is not enough evidence.
        let mut short = full.clone();
        let mut seen = 0;
        short.retain(|r| {
            if r.scenario == "index-build-1m-admin" && r.metric == "build_ms" {
                seen += 1;
                seen <= 4
            } else {
                true
            }
        });
        assert!(evaluate_phase2a(&short, 5).unwrap().build_1m_admin.ms.is_none());
        assert_eq!(evaluate_phase2a(&short, 5).unwrap().verdict, Verdict::Stop);
        let mut short_live = full.clone();
        let mut seen_live = 0;
        short_live.retain(|r| {
            if r.scenario == "index-live" && r.metric == "find_ms" {
                seen_live += 1;
                seen_live <= 4
            } else {
                true
            }
        });
        assert!(evaluate_phase2a(&short_live, 5).unwrap().live_ms.is_none());
        assert_eq!(evaluate_phase2a(&short_live, 5).unwrap().verdict, Verdict::Stop);
        assert!(evaluate_phase2a(&rows_2a()[..10], 5).is_err());
        let mut no_build = rows_2a();
        no_build.retain(|r| r.scenario != "index-build-100k");
        assert!(evaluate_phase2a(&no_build, 5).is_err());
    }

    fn rows_2b() -> Vec<Row> {
        let mut rows = Vec::new();
        for _ in 0..5 {
            rows.push(row("index-filter-5m", "filter_ms", 8.0));
            rows.push(row("index-filter-5m", "filter_max_ms", 15.0));
            rows.push(row("index-filter-5m", "entries", 5_000_000.0));
            rows.push(row("index-filter-5m", "filter_ok", 1.0));
            rows.push(row("search-ui", "type_ms", 60.0));
            rows.push(row("search-ui", "type_query_ms", 10.0));
            rows.push(row("search-ui", "private_ws_mb", 25.0));
            rows.push(row("search-ui", "rows", 10_000.0));
            rows.push(row("search-ui", "search_ok", 1.0));
        }
        rows
    }

    #[test]
    fn phase2b_thresholds() {
        let pass = evaluate_phase2b(&rows_2b(), 5).unwrap();
        assert_eq!(pass.verdict, Verdict::Pass);
        assert_eq!(pass.filter_runs, 5);
        assert_eq!(pass.search_runs, 5);
        assert_eq!(pass.filter_ms, 8.0);
        assert_eq!(pass.filter_max_ms, Some(15.0));
        assert_eq!(pass.type_query_ms, Some(10.0));

        // Limits are inclusive.
        let mut edges = rows_2b();
        set_metric(&mut edges, "index-filter-5m", "filter_ms", 40.0);
        set_metric(&mut edges, "search-ui", "type_ms", 100.0);
        set_metric(&mut edges, "search-ui", "private_ws_mb", 35.0);
        assert_eq!(evaluate_phase2b(&edges, 5).unwrap().verdict, Verdict::Pass);

        for (scenario, metric, bad) in [
            ("index-filter-5m", "filter_ms", 40.1),
            ("index-filter-5m", "filter_ms", -1.0),
            ("index-filter-5m", "entries", 4_999_999.0),
            ("index-filter-5m", "filter_ok", 0.0),
            ("search-ui", "type_ms", 100.1),
            ("search-ui", "type_ms", -1.0),
            ("search-ui", "private_ws_mb", 35.1),
            ("search-ui", "rows", 9_999.0),
            ("search-ui", "rows", 10_001.0),
            ("search-ui", "search_ok", 0.0),
        ] {
            let mut rows = rows_2b();
            set_metric(&mut rows, scenario, metric, bad);
            assert_eq!(
                evaluate_phase2b(&rows, 5).unwrap().verdict,
                Verdict::Stop,
                "{scenario} / {metric} = {bad} must fail"
            );
        }
        // One failed filter_ok or search_ok run out of five fails the check.
        for (scenario, metric) in [("index-filter-5m", "filter_ok"), ("search-ui", "search_ok")] {
            let mut one_bad = rows_2b();
            if let Some(r) = one_bad.iter_mut().find(|r| r.scenario == scenario && r.metric == metric) {
                r.value = 0.0;
            }
            assert_eq!(
                evaluate_phase2b(&one_bad, 5).unwrap().verdict,
                Verdict::Stop,
                "one failed {scenario} / {metric} run must fail"
            );
        }
        // Missing rows: an error for the required series, STOP for optional ones.
        for (scenario, metric) in [
            ("index-filter-5m", "filter_ms"),
            ("index-filter-5m", "filter_ok"),
            ("search-ui", "type_ms"),
            ("search-ui", "private_ws_mb"),
            ("search-ui", "rows"),
            ("search-ui", "search_ok"),
        ] {
            let mut missing = rows_2b();
            missing.retain(|r| !(r.scenario == scenario && r.metric == metric));
            assert!(evaluate_phase2b(&missing, 5).is_err(), "missing {scenario} / {metric} must be an error");
        }
        let mut no_max = rows_2b();
        no_max.retain(|r| !(r.scenario == "index-filter-5m" && r.metric == "filter_max_ms"));
        let res = evaluate_phase2b(&no_max, 5).unwrap();
        assert_eq!(res.filter_max_ms, None);
        assert_eq!(res.verdict, Verdict::Pass);
    }

    fn rows_2c() -> Vec<Row> {
        let mut rows = Vec::new();
        for _ in 0..5 {
            rows.push(row("preview-image", "image_ms", 55.0));
            rows.push(row("preview-image", "image_warm_ms", 14.0));
            rows.push(row("preview-image", "helper_ws_mb", 60.0));
            rows.push(row("preview-image", "image_ok", 1.0));
            rows.push(row("preview-formats", "formats", 6.0));
            rows.push(row("preview-formats", "format_ms", 25.0));
            rows.push(row("preview-formats", "format_ok", 1.0));
            rows.push(row("preview-text", "text_ms", 18.0));
            rows.push(row("preview-text", "text_helper_ms", 4.0));
            rows.push(row("preview-text", "text_ok", 1.0));
            rows.push(row("preview-video", "video_first_ms", 95.0));
            rows.push(row("preview-video", "video_seek_ms", 70.0));
            rows.push(row("preview-video", "video_ok", 1.0));
            rows.push(row("preview-pdf", "pdf_ms", 130.0));
            rows.push(row("preview-pdf", "pdf_page_ms", 55.0));
            rows.push(row("preview-pdf", "pdf_ok", 1.0));
            rows.push(row("preview-cycles", "cycles", 50.0));
            rows.push(row("preview-cycles", "private_ws_mb", 20.0));
            rows.push(row("preview-cycles", "cycles_ok", 1.0));
            rows.push(row("preview-idle", "idle_ms", 60_000.0));
            rows.push(row("preview-idle", "idle_plain_ms", 1200.0));
            rows.push(row("preview-idle", "idle_closed", 1.0));
            rows.push(row("preview-idle", "idle_reset_ok", 1.0));
        }
        rows
    }

    #[test]
    fn phase2c_thresholds() {
        let pass = evaluate_phase2c(&rows_2c(), 5).unwrap();
        assert_eq!(pass.verdict, Verdict::Pass);
        assert_eq!(pass.image_runs, 5);
        assert_eq!(pass.image_warm_ms, Some(14.0));
        assert_eq!(pass.video_seek_ms, Some(70.0));
        assert_eq!(pass.cycles, Some(50.0));
        // Limits are inclusive.
        let mut edges = rows_2c();
        set_metric(&mut edges, "preview-image", "image_ms", 100.0);
        set_metric(&mut edges, "preview-image", "helper_ws_mb", 120.0);
        set_metric(&mut edges, "preview-text", "text_ms", 50.0);
        set_metric(&mut edges, "preview-video", "video_first_ms", 200.0);
        set_metric(&mut edges, "preview-pdf", "pdf_ms", 300.0);
        set_metric(&mut edges, "preview-cycles", "private_ws_mb", 35.0);
        assert_eq!(evaluate_phase2c(&edges, 5).unwrap().verdict, Verdict::Pass);
        for (scenario, metric, bad) in [
            ("preview-image", "image_ms", 100.1),
            ("preview-image", "image_ms", -1.0),
            ("preview-image", "helper_ws_mb", 120.1),
            ("preview-image", "image_ok", 0.0),
            ("preview-formats", "formats", 5.0),
            ("preview-formats", "format_ok", 0.0),
            ("preview-text", "text_ms", 50.1),
            ("preview-text", "text_ms", -1.0),
            ("preview-text", "text_ok", 0.0),
            ("preview-video", "video_first_ms", 200.1),
            ("preview-video", "video_ok", 0.0),
            ("preview-pdf", "pdf_ms", 300.1),
            ("preview-pdf", "pdf_ok", 0.0),
            ("preview-cycles", "private_ws_mb", 35.1),
            ("preview-cycles", "cycles_ok", 0.0),
            ("preview-idle", "idle_ms", 59_000.0),
            ("preview-idle", "idle_closed", 0.0),
            ("preview-idle", "idle_reset_ok", 0.0),
        ] {
            let mut rows = rows_2c();
            set_metric(&mut rows, scenario, metric, bad);
            assert_eq!(
                evaluate_phase2c(&rows, 5).unwrap().verdict,
                Verdict::Stop,
                "{scenario} / {metric} = {bad} must fail"
            );
        }
        // One failed boolean run out of five fails its check.
        for (scenario, metric) in [
            ("preview-image", "image_ok"),
            ("preview-formats", "format_ok"),
            ("preview-text", "text_ok"),
            ("preview-video", "video_ok"),
            ("preview-pdf", "pdf_ok"),
            ("preview-cycles", "cycles_ok"),
            ("preview-idle", "idle_closed"),
            ("preview-idle", "idle_reset_ok"),
        ] {
            let mut one_bad = rows_2c();
            if let Some(r) = one_bad.iter_mut().find(|r| r.scenario == scenario && r.metric == metric) {
                r.value = 0.0;
            }
            assert_eq!(
                evaluate_phase2c(&one_bad, 5).unwrap().verdict,
                Verdict::Stop,
                "one failed {scenario} / {metric} run must fail"
            );
        }
        // Missing required rows are errors.
        for (scenario, metric) in [
            ("preview-image", "image_ms"),
            ("preview-image", "helper_ws_mb"),
            ("preview-image", "image_ok"),
            ("preview-formats", "formats"),
            ("preview-formats", "format_ok"),
            ("preview-text", "text_ms"),
            ("preview-text", "text_ok"),
            ("preview-video", "video_first_ms"),
            ("preview-video", "video_ok"),
            ("preview-pdf", "pdf_ms"),
            ("preview-pdf", "pdf_ok"),
            ("preview-cycles", "private_ws_mb"),
            ("preview-cycles", "cycles_ok"),
            ("preview-idle", "idle_ms"),
            ("preview-idle", "idle_closed"),
            ("preview-idle", "idle_reset_ok"),
        ] {
            let mut missing = rows_2c();
            missing.retain(|r| !(r.scenario == scenario && r.metric == metric));
            assert!(evaluate_phase2c(&missing, 5).is_err(), "missing {scenario} / {metric} must be an error");
        }
        // Too few runs is an error.
        let mut four = rows_2c();
        if let Some(r) = four.iter_mut().find(|r| r.scenario == "preview-pdf" && r.metric == "pdf_ms") {
            r.run = 1;
        }
        let mut pdf_rows: Vec<Row> = four.into_iter().filter(|r| r.scenario == "preview-pdf").collect();
        pdf_rows.truncate(4);
        assert!(evaluate_phase2c(&pdf_rows, 5).is_err());
        // Optional rows may be absent.
        let mut no_opt = rows_2c();
        no_opt.retain(|r| !matches!(r.metric.as_str(), "image_warm_ms" | "video_seek_ms" | "cycles" | "idle_plain_ms"));
        let res = evaluate_phase2c(&no_opt, 5).unwrap();
        assert_eq!(res.image_warm_ms, None);
        assert_eq!(res.cycles, None);
        assert_eq!(res.verdict, Verdict::Pass);
    }

    fn rows_2d() -> Vec<Row> {
        let mut rows = Vec::new();
        for _ in 0..5 {
            rows.push(row("archive-open", "open_ms", 40.0));
            rows.push(row("archive-open", "open_warm_ms", 12.0));
            rows.push(row("archive-open", "rows", 101.0));
            rows.push(row("archive-open", "private_ws_mb", 22.0));
            rows.push(row("archive-open", "open_ok", 1.0));
            rows.push(row("archive-extract", "extract_ms", 1200.0));
            rows.push(row("archive-extract", "extract_mb_s", 853.0));
            rows.push(row("archive-extract", "extract_bytes", 1_073_741_824.0));
            rows.push(row("archive-extract", "extract_ok", 1.0));
            rows.push(row("archive-corrupt", "corrupt_ms", 6.0));
            rows.push(row("archive-corrupt", "corrupt_ok", 1.0));
            rows.push(row("archive-checks", "checks_ok", 1.0));
        }
        rows
    }

    fn dummy_p3_run(
        _ctx: &crate::scenarios::Ctx<'_>,
        _sc: &crate::scenarios::ScenarioDef,
        _run: u32,
        _rows: &mut Vec<Row>,
    ) -> Result<(), String> {
        Ok(())
    }

    static TEST_P3: &[crate::scenarios::ScenarioDef] = &[crate::scenarios::ScenarioDef {
        name: "p3-test",
        title: "test",
        set: "none",
        gates: &[
            crate::scenarios::Gate {
                metric: "p3_ok",
                limit: 1.0,
                min: Some(1.0),
                limit_pass_with_work: None,
                unit: "bool",
                label: "test",
            },
            crate::scenarios::Gate {
                metric: "p3_ms",
                limit: 100.0,
                min: Some(0.0),
                limit_pass_with_work: None,
                unit: "ms",
                label: "test",
            },
        ],
        run: dummy_p3_run,
    }];

    #[test]
    fn phase3_gate_thresholds() {
        let make = |ok: &[f64], ms: &[f64]| -> Vec<Row> {
            let mut rows = Vec::new();
            for (i, &v) in ok.iter().enumerate() {
                let mut r = row("p3-test", "p3_ok", v);
                r.run = i as u32 + 1;
                rows.push(r);
            }
            for (i, &v) in ms.iter().enumerate() {
                let mut r = row("p3-test", "p3_ms", v);
                r.run = i as u32 + 1;
                rows.push(r);
            }
            rows
        };
        let good = make(&[1.0; 5], &[10.0, 20.0, 30.0, 40.0, 50.0]);
        assert_eq!(evaluate_phase3(&good, TEST_P3, 5).unwrap().0, Verdict::Pass);
        let edge = make(&[1.0; 5], &[100.0; 5]);
        assert_eq!(evaluate_phase3(&edge, TEST_P3, 5).unwrap().0, Verdict::Pass);
        let over = make(&[1.0; 5], &[100.1; 5]);
        assert_eq!(evaluate_phase3(&over, TEST_P3, 5).unwrap().0, Verdict::Stop);
        let one_bad = make(&[1.0, 1.0, 0.0, 1.0, 1.0], &[1.0; 5]);
        assert_eq!(evaluate_phase3(&one_bad, TEST_P3, 5).unwrap().0, Verdict::Stop);
        let short = make(&[1.0; 4], &[1.0; 4]);
        assert!(evaluate_phase3(&short, TEST_P3, 5).is_err());
    }

    #[test]
    fn phase2d_thresholds() {
        let pass = evaluate_phase2d(&rows_2d(), 5).unwrap();
        assert_eq!(pass.verdict, Verdict::Pass);
        assert_eq!(pass.open_runs, 5);
        assert_eq!(pass.open_warm_ms, Some(12.0));
        assert_eq!(pass.rows, Some(101.0));
        assert_eq!(pass.extract_mb_s, Some(853.0));
        // Limits are inclusive.
        let mut edges = rows_2d();
        set_metric(&mut edges, "archive-open", "open_ms", 300.0);
        set_metric(&mut edges, "archive-open", "private_ws_mb", 35.0);
        set_metric(&mut edges, "archive-extract", "extract_ms", 5000.0);
        set_metric(&mut edges, "archive-corrupt", "corrupt_ms", 100.0);
        assert_eq!(evaluate_phase2d(&edges, 5).unwrap().verdict, Verdict::Pass);
        for (scenario, metric, bad) in [
            ("archive-open", "open_ms", 300.1),
            ("archive-open", "open_ms", -1.0),
            ("archive-open", "private_ws_mb", 35.1),
            ("archive-open", "open_ok", 0.0),
            ("archive-open", "rows", 100.0),
            ("archive-extract", "extract_ms", 5000.1),
            ("archive-extract", "extract_ms", -1.0),
            ("archive-extract", "extract_bytes", 1_073_741_000.0),
            ("archive-extract", "extract_ok", 0.0),
            ("archive-corrupt", "corrupt_ms", 100.1),
            ("archive-corrupt", "corrupt_ok", 0.0),
            ("archive-checks", "checks_ok", 0.0),
        ] {
            let mut rows = rows_2d();
            set_metric(&mut rows, scenario, metric, bad);
            assert_eq!(
                evaluate_phase2d(&rows, 5).unwrap().verdict,
                Verdict::Stop,
                "{scenario} / {metric} = {bad} must fail"
            );
        }
        // One failed boolean run out of five fails its check.
        for (scenario, metric) in [
            ("archive-open", "open_ok"),
            ("archive-extract", "extract_ok"),
            ("archive-corrupt", "corrupt_ok"),
            ("archive-checks", "checks_ok"),
        ] {
            let mut one_bad = rows_2d();
            if let Some(r) = one_bad.iter_mut().find(|r| r.scenario == scenario && r.metric == metric) {
                r.value = 0.0;
            }
            assert_eq!(
                evaluate_phase2d(&one_bad, 5).unwrap().verdict,
                Verdict::Stop,
                "one failed {scenario} / {metric} run must fail"
            );
        }
        // Missing required rows are errors.
        for (scenario, metric) in [
            ("archive-open", "open_ms"),
            ("archive-open", "private_ws_mb"),
            ("archive-open", "open_ok"),
            ("archive-extract", "extract_ms"),
            ("archive-extract", "extract_bytes"),
            ("archive-extract", "extract_ok"),
            ("archive-corrupt", "corrupt_ms"),
            ("archive-corrupt", "corrupt_ok"),
            ("archive-checks", "checks_ok"),
        ] {
            let mut missing = rows_2d();
            missing.retain(|r| !(r.scenario == scenario && r.metric == metric));
            assert!(evaluate_phase2d(&missing, 5).is_err(), "missing {scenario} / {metric} must be an error");
        }
        // Too few runs is an error.
        let mut four: Vec<Row> = rows_2d().into_iter().filter(|r| r.scenario == "archive-corrupt").collect();
        four.truncate(4);
        assert!(evaluate_phase2d(&four, 5).is_err());
        // Optional rows may be absent.
        let mut no_opt = rows_2d();
        no_opt.retain(|r| !matches!(r.metric.as_str(), "open_warm_ms" | "rows" | "extract_mb_s"));
        let res = evaluate_phase2d(&no_opt, 5).unwrap();
        assert_eq!(res.open_warm_ms, None);
        assert_eq!(res.rows, None);
        assert_eq!(res.verdict, Verdict::Pass);
    }

    #[test]
    fn verdict_thresholds() {
        let pass = evaluate_phase0(&rows_with(&[60.0; 5], &[30.0; 5]), 5).unwrap();
        assert_eq!(pass.verdict, Verdict::Pass);

        let work = evaluate_phase0(&rows_with(&[60.0; 5], &[40.0; 5]), 5).unwrap();
        assert_eq!(work.verdict, Verdict::PassWithWork);

        let stop_ram = evaluate_phase0(&rows_with(&[60.0; 5], &[55.0; 5]), 5).unwrap();
        assert_eq!(stop_ram.verdict, Verdict::Stop);

        let stop_open = evaluate_phase0(&rows_with(&[71.0; 5], &[20.0; 5]), 5).unwrap();
        assert_eq!(stop_open.verdict, Verdict::Stop);
    }

    #[test]
    fn fewer_than_min_runs_is_an_error() {
        assert!(evaluate_phase0(&rows_with(&[60.0; 4], &[30.0; 5]), 5).is_err());
        assert!(evaluate_phase0(&rows_with(&[60.0; 5], &[30.0; 4]), 5).is_err());
        assert!(evaluate_phase0(&[], 5).is_err());
    }

    #[test]
    fn phase1a_thresholds() {
        let pass = evaluate_phase1a(&rows_1a(&[15.0; 5], &[10.0; 5], &[0.0; 5]), 5).unwrap();
        assert_eq!(pass.verdict, Verdict::Pass);
        assert_eq!(pass.cold_open_ms, 10.0);

        let at_limit = evaluate_phase1a(&rows_1a(&[22.0; 5], &[120.0; 5], &[0.0; 5]), 5).unwrap();
        assert_eq!(at_limit.verdict, Verdict::Pass);

        // Any CPU time while idle fails the 0% target.
        let cpu = evaluate_phase1a(&rows_1a(&[15.0; 5], &[10.0; 5], &[0.5; 5]), 5).unwrap();
        assert_eq!(cpu.verdict, Verdict::Stop);

        let ram = evaluate_phase1a(&rows_1a(&[22.1; 5], &[10.0; 5], &[0.0; 5]), 5).unwrap();
        assert_eq!(ram.verdict, Verdict::Stop);

        let cold = evaluate_phase1a(&rows_1a(&[15.0; 5], &[120.1; 5], &[0.0; 5]), 5).unwrap();
        assert_eq!(cold.verdict, Verdict::Stop);

        assert!(evaluate_phase1a(&rows_1a(&[15.0; 4], &[10.0; 5], &[0.0; 5]), 5).is_err());
        assert!(evaluate_phase1a(&rows_1a(&[15.0; 5], &[10.0; 4], &[0.0; 5]), 5).is_err());
        assert!(evaluate_phase1a(&rows_1a(&[15.0; 5], &[10.0; 5], &[0.0; 4]), 5).is_err());
    }

    #[test]
    fn phase1b_thresholds() {
        let pass = evaluate_phase1b(&rows_1b(30.0, 40.0, 20.0, 39.0, 39.0), 5).unwrap();
        assert_eq!(pass.verdict, Verdict::Pass);
        assert_eq!(pass.open_ms, 30.0);
        assert_eq!(pass.cold_runs, 5);

        // Exact limits pass (range bounds are inclusive).
        let edges = evaluate_phase1b(&rows_1b(70.0, 160.0, 35.0, 50.0, 50.0), 5).unwrap();
        assert_eq!(edges.verdict, Verdict::Pass);
        let low_edge = evaluate_phase1b(&rows_1b(30.0, 40.0, 20.0, 30.0, 30.0), 5).unwrap();
        assert_eq!(low_edge.verdict, Verdict::Pass);

        // "About 40" is a range: too few painted rows fails.
        let too_few = evaluate_phase1b(&rows_1b(30.0, 40.0, 20.0, 29.0, 29.0), 5).unwrap();
        assert_eq!(too_few.verdict, Verdict::Stop);
        let too_many = evaluate_phase1b(&rows_1b(30.0, 40.0, 20.0, 39.0, 51.0), 5).unwrap();
        assert_eq!(too_many.verdict, Verdict::Stop);
        let warm = evaluate_phase1b(&rows_1b(70.1, 40.0, 20.0, 39.0, 39.0), 5).unwrap();
        assert_eq!(warm.verdict, Verdict::Stop);
        let cold = evaluate_phase1b(&rows_1b(30.0, 160.1, 20.0, 39.0, 39.0), 5).unwrap();
        assert_eq!(cold.verdict, Verdict::Stop);
        let ram = evaluate_phase1b(&rows_1b(30.0, 40.0, 35.1, 39.0, 39.0), 5).unwrap();
        assert_eq!(ram.verdict, Verdict::Stop);

        // Rows from another version (proto-list) do not count as coredir rows.
        let mut mixed = rows_1b(30.0, 40.0, 20.0, 39.0, 39.0);
        for r in mixed.iter_mut() {
            if r.scenario == "open-100k-warm" {
                r.version = "proto-list 0.1.0".into();
            }
        }
        assert!(evaluate_phase1b(&mixed, 5).is_err());
    }
}
