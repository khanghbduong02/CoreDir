//! Phase 1D, 1E and 1F scenarios for `coredir.exe`.
//!
//! 1D (shell look and feel): `icon-cache`, `menu-20`, `menu-hang`,
//! `photos-5k-warm`. 1E (file actions): `copy-10k`, `copy-large`,
//! `delete-20k`, `kill-safety`. 1F (warm start): `helper-idle`.
//!
//! The data sets these scenarios need are generated under `target/bench-data/`
//! (build output, not the repository `data/` folder); temporary destinations
//! live under `target/bench-ops/` and are removed after each run. Ops runs get
//! their own `COREDIR_LOCAL_DIR` so the undo journal and the Recycle Bin
//! records of a benchmark never touch the user's real CoreDir data folder.
//!
//! Helper replies are read with tolerant field access: a missing field is
//! recorded as -1 (and fails the gate) instead of aborting the whole run.

use crate::csv::Row;
use crate::proto::{sample_memory, HelperSession, MB};
use crate::scenarios::{Ctx, Gate, ScenarioDef};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::os::windows::fs::{FileTimesExt as _, MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime};
use windows::core::PCWSTR;
use windows::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_FLAGS_AND_ATTRIBUTES};

/// 4.3 GiB copy target: 4,617,089,024 bytes.
pub const LARGE_FILE_BYTES: u64 = 4_617_089_024;
pub const PHOTO_COUNT: usize = 5_000;
pub const TEN_K_COUNT: usize = 10_000;
pub const TEN_K_FILE_BYTES: usize = 4_096;
pub const TWENTY_K_COUNT: usize = 20_000;
pub const KILL_ITERATIONS: usize = 20;
pub const KILL_COPY_ITERS: usize = 8;
pub const KILL_MOVE_ITERS: usize = 6;
pub const KILL_DELETE_ITERS: usize = 6;

const ICON_FLOOD_COUNT: u32 = 800;
const HELPER_IDLE_MS: u64 = 2_500;

// Copy metadata check (D-079): source files get known old times and, on 11
// files of the copy-10k set, single attributes, pairs, triples and all four
// of the attributes D-077 copies.
const ATTR_READONLY: u32 = 0x1;
const ATTR_HIDDEN: u32 = 0x2;
const ATTR_SYSTEM: u32 = 0x4;
const ATTR_ARCHIVE: u32 = 0x20;
const ATTR_TEMPORARY: u32 = 0x100;
const COPIED_ATTRS: u32 = ATTR_READONLY | ATTR_HIDDEN | ATTR_SYSTEM | ATTR_TEMPORARY;
const KEPT_ATTRS: u32 = COPIED_ATTRS | ATTR_ARCHIVE;
/// 2020-01-01 00:00:00 UTC in FILETIME ticks; last access +1 s, last write +2 s.
const META_CREATED: u64 = 132_223_104_000_000_000;
const META_ACCESSED: u64 = META_CREATED + 10_000_000;
const META_MODIFIED: u64 = META_CREATED + 20_000_000;
const FILETIME_UNIX_EPOCH: u64 = 116_444_736_000_000_000;
/// (file index, attribute bits) for the 11 copy-10k source files with
/// special attributes, spread across the tree so every worker sees some.
const COPY_10K_ATTR_CASES: &[(usize, u32)] = &[
    (0, ATTR_READONLY),
    (999, ATTR_HIDDEN),
    (1999, ATTR_SYSTEM),
    (2999, ATTR_TEMPORARY),
    (3999, ATTR_READONLY | ATTR_HIDDEN | ATTR_SYSTEM | ATTR_TEMPORARY),
    (4999, ATTR_READONLY | ATTR_HIDDEN),
    (5999, ATTR_SYSTEM | ATTR_TEMPORARY),
    (6999, ATTR_READONLY | ATTR_TEMPORARY),
    (7999, ATTR_READONLY | ATTR_HIDDEN | ATTR_TEMPORARY),
    (8999, ATTR_HIDDEN | ATTR_SYSTEM | ATTR_TEMPORARY),
    (9999, ATTR_READONLY | ATTR_HIDDEN | ATTR_SYSTEM),
];

// ------------------------------------------------------------------ tables ---

/// Phase 1D scenarios: icons, context menu, 5,000 photos.
/// Gate 1D: icon cache <= 4 MB; a menu with 20 handlers opens in <= 60 ms;
/// a hung handler is caught in <= 2 s without freezing the window; a folder
/// with 5,000 photos opens warm in <= 120 ms (icons load later).
pub const PHASE1D: &[ScenarioDef] = &[
    ScenarioDef {
        name: "icon-cache",
        title: "Icon cache while 5,000 photos are open, then 800 synthetic icons flooded into the LRU cache",
        set: "bench-data/5k-photos",
        gates: &[
            Gate { metric: "icon_cache_mb", limit: 4.0, min: None, limit_pass_with_work: None, unit: "MB", label: "Phase 1D gate" },
            Gate { metric: "icon_cache_mb_after_flood", limit: 4.0, min: None, limit_pass_with_work: None, unit: "MB", label: "Phase 1D gate" },
            Gate { metric: "icon_evictions_after_flood", limit: f64::INFINITY, min: Some(300.0), limit_pass_with_work: None, unit: "evictions", label: "Phase 1D gate" },
            Gate { metric: "icons_loaded", limit: f64::INFINITY, min: Some(1.0), limit_pass_with_work: None, unit: "icons", label: "Phase 1D gate" },
        ],
        run: run_icon_cache_1d,
    },
    ScenarioDef {
        name: "menu-20",
        title: "Context menu build: synthetic 20-handler menu and the real system menu (IContextMenu)",
        set: "data/1k",
        gates: &[
            Gate { metric: "menu_ms", limit: 60.0, min: None, limit_pass_with_work: None, unit: "ms", label: "Phase 1D gate" },
            Gate { metric: "menu_items", limit: f64::INFINITY, min: Some(20.0), limit_pass_with_work: None, unit: "items", label: "Phase 1D gate" },
            Gate { metric: "real_menu_ms", limit: 60.0, min: None, limit_pass_with_work: None, unit: "ms", label: "Phase 1D gate" },
            Gate { metric: "real_menu_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 1D gate" },
        ],
        run: run_menu_20_1d,
    },
    ScenarioDef {
        name: "menu-hang",
        title: "Hung menu handler: caught at the timeout while the window keeps answering STATUS",
        set: "none",
        gates: &[
            Gate { metric: "menu_fallback", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 1D gate" },
            Gate { metric: "hang_caught_ms", limit: 2000.0, min: Some(0.0), limit_pass_with_work: None, unit: "ms", label: "Phase 1D gate" },
            Gate { metric: "ping_max_ms", limit: 100.0, min: Some(0.0), limit_pass_with_work: None, unit: "ms", label: "Phase 1D gate" },
        ],
        run: run_menu_hang_1d,
    },
    ScenarioDef {
        name: "photos-5k-warm",
        title: "Warm open, 5,000 photos: list shows before icons load",
        set: "bench-data/5k-photos",
        gates: &[
            Gate { metric: "open_ms", limit: 120.0, min: Some(0.0), limit_pass_with_work: None, unit: "ms", label: "Phase 1D gate" },
            Gate { metric: "rows", limit: 5000.0, min: Some(5000.0), limit_pass_with_work: None, unit: "rows", label: "Phase 1D gate" },
            Gate { metric: "painted_rows", limit: 50.0, min: Some(1.0), limit_pass_with_work: None, unit: "rows", label: "Phase 1D gate" },
        ],
        run: run_photos_5k_warm_1d,
    },
];

/// Phase 1E scenarios: file actions.
/// Gate 1E: copy 10,000 small files <= 0.8 s; copy one 4.3 GB file <= 1.30 s;
/// delete 20,000 files to the Recycle Bin <= 0.5 s; 20 forced kills during
/// copy, move or delete leave no bad file and no broken undo entry; undo
/// restores 20,000 files in <= 2 s. Both copy scenarios check the copied
/// attributes and timestamps (`attrs_ok`, `times_ok`, D-079).
pub const PHASE1E: &[ScenarioDef] = &[
    ScenarioDef {
        name: "copy-10k",
        title: "Copy 10,000 small files (4 KB each, 40,960,000 bytes) into a fresh folder",
        set: "bench-data/ops/10k-src",
        gates: &[
            Gate { metric: "copy_ms", limit: 800.0, min: Some(0.0), limit_pass_with_work: None, unit: "ms", label: "Phase 1E gate" },
            Gate { metric: "ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 1E gate" },
            Gate { metric: "failed", limit: 0.0, min: None, limit_pass_with_work: None, unit: "files", label: "Phase 1E gate" },
            Gate { metric: "files_ok", limit: 10_000.0, min: Some(10_000.0), limit_pass_with_work: None, unit: "files", label: "Phase 1E gate" },
            Gate { metric: "bytes_ok", limit: 40_960_000.0, min: Some(40_960_000.0), limit_pass_with_work: None, unit: "bytes", label: "Phase 1E gate" },
            Gate { metric: "disk_files", limit: 10_000.0, min: Some(10_000.0), limit_pass_with_work: None, unit: "files", label: "Phase 1E gate" },
            Gate { metric: "attrs_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 1E gate" },
            Gate { metric: "times_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 1E gate" },
        ],
        run: run_copy_10k_1e,
    },
    ScenarioDef {
        name: "copy-large",
        title: "Copy one 4.3 GiB file (4,617,089,024 bytes), two-buffer pipeline with unbuffered destination writes (CopyFileEx fallback) into a temp name then rename",
        set: "bench-data/ops/large-src",
        gates: &[
            Gate { metric: "copy_ms", limit: 1300.0, min: Some(0.0), limit_pass_with_work: None, unit: "ms", label: "Phase 1E gate" },
            Gate { metric: "ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 1E gate" },
            Gate { metric: "failed", limit: 0.0, min: None, limit_pass_with_work: None, unit: "files", label: "Phase 1E gate" },
            Gate { metric: "bytes_ok", limit: 4_617_089_024.0, min: Some(4_617_089_024.0), limit_pass_with_work: None, unit: "bytes", label: "Phase 1E gate" },
            Gate { metric: "size_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 1E gate" },
            Gate { metric: "content_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 1E gate" },
            Gate { metric: "attrs_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 1E gate" },
            Gate { metric: "times_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 1E gate" },
        ],
        run: run_copy_large_1e,
    },
    ScenarioDef {
        name: "delete-20k",
        title: "Recycle 20,000 files (journaled batch), then undo the delete",
        set: "bench-data/ops/20k-src",
        gates: &[
            Gate { metric: "delete_ms", limit: 500.0, min: Some(0.0), limit_pass_with_work: None, unit: "ms", label: "Phase 1E gate" },
            Gate { metric: "undo_ms", limit: 2000.0, min: Some(0.0), limit_pass_with_work: None, unit: "ms", label: "Phase 1E gate" },
            Gate { metric: "files_deleted", limit: 20_000.0, min: Some(20_000.0), limit_pass_with_work: None, unit: "files", label: "Phase 1E gate" },
            Gate { metric: "files_restored", limit: 20_000.0, min: Some(20_000.0), limit_pass_with_work: None, unit: "files", label: "Phase 1E gate" },
            Gate { metric: "files_back", limit: 20_000.0, min: Some(20_000.0), limit_pass_with_work: None, unit: "files", label: "Phase 1E gate" },
            Gate { metric: "failed", limit: 0.0, min: None, limit_pass_with_work: None, unit: "files", label: "Phase 1E gate" },
            Gate { metric: "undo_failed", limit: 0.0, min: None, limit_pass_with_work: None, unit: "files", label: "Phase 1E gate" },
            Gate { metric: "undo_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 1E gate" },
        ],
        run: run_delete_20k_1e,
    },
    ScenarioDef {
        name: "kill-safety",
        title: "20 forced kills during copy, move and delete: no bad file, no broken undo entry, sources restored",
        set: "bench-ops/kill",
        gates: &[
            Gate { metric: "kill_pass", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 1E gate" },
            Gate { metric: "kills", limit: 20.0, min: Some(20.0), limit_pass_with_work: None, unit: "kills", label: "Phase 1E gate" },
            Gate { metric: "bad_files", limit: 0.0, min: None, limit_pass_with_work: None, unit: "files", label: "Phase 1E gate" },
            Gate { metric: "broken_journal", limit: 0.0, min: None, limit_pass_with_work: None, unit: "ops", label: "Phase 1E gate" },
            Gate { metric: "restore_bad", limit: 0.0, min: None, limit_pass_with_work: None, unit: "files", label: "Phase 1E gate" },
        ],
        run: run_kill_safety_1e,
    },
];

/// Phase 1F scenarios: warm helper.
/// Gate 1F: helper <= 6 MB idle (or no process), exits by itself after its
/// idle timeout and leaves no process behind.
pub const PHASE1F: &[ScenarioDef] = &[
    ScenarioDef {
        name: "helper-idle",
        title: "Warm helper: idle private memory, exit after the idle timeout, no process left",
        set: "none",
        gates: &[
            Gate { metric: "helper_ws_mb", limit: 6.0, min: Some(0.0), limit_pass_with_work: None, unit: "MB", label: "Phase 1F gate" },
            Gate { metric: "helper_exit", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 1F gate" },
            Gate { metric: "helper_left", limit: 0.0, min: None, limit_pass_with_work: None, unit: "procs", label: "Phase 1F gate" },
        ],
        run: run_helper_idle_1f,
    },
];

// ----------------------------------------------------------------- runners ---

pub fn run_app_1d(ctx: &Ctx, runs: u32, filter: &[String], print: bool) -> Result<Vec<Row>, String> {
    run_table(ctx, runs, filter, print, PHASE1D, "Phase 1D")
}

pub fn run_app_1e(ctx: &Ctx, runs: u32, filter: &[String], print: bool) -> Result<Vec<Row>, String> {
    run_table(ctx, runs, filter, print, PHASE1E, "Phase 1E")
}

pub fn run_app_1f(ctx: &Ctx, runs: u32, filter: &[String], print: bool) -> Result<Vec<Row>, String> {
    run_table(ctx, runs, filter, print, PHASE1F, "Phase 1F")
}

pub(crate) fn run_table(
    ctx: &Ctx,
    runs: u32,
    filter: &[String],
    print: bool,
    table: &[ScenarioDef],
    phase: &str,
) -> Result<Vec<Row>, String> {
    let selected: Vec<&ScenarioDef> = table
        .iter()
        .filter(|s| filter.is_empty() || filter.iter().any(|f| f == s.name))
        .collect();
    if selected.is_empty() {
        let known = table.iter().map(|s| s.name).collect::<Vec<_>>().join(", ");
        return Err(format!(
            "no {phase} scenario matched '{}'; known: {known}",
            filter.join(", ")
        ));
    }
    let mut rows = Vec::new();
    for run in 1..=runs {
        for sc in &selected {
            if print {
                println!("[coredir] run {run}/{runs}: {}", sc.name);
            }
            let t_run = Instant::now();
            (sc.run)(ctx, sc, run, &mut rows)?;
            eprintln!("  {} run {run}: done in {:.2} s", sc.name, t_run.elapsed().as_secs_f64());
        }
    }
    Ok(rows)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn add(
    rows: &mut Vec<Row>,
    ctx: &Ctx,
    run: u32,
    scenario: &str,
    metric: &str,
    unit: &str,
    value: f64,
    note: &str,
) {
    rows.push(Row {
        date: ctx.date.to_string(),
        run,
        target: "coredir".to_string(),
        version: ctx.version.to_string(),
        scenario: scenario.to_string(),
        metric: metric.to_string(),
        unit: unit.to_string(),
        value: crate::csv::round(value, 4),
        pc: ctx.pc.to_string(),
        note: note.to_string(),
    });
}

/// Numeric field of a helper JSON reply; -1 when missing (fails the gate).
fn fnum(v: &Value, key: &str) -> f64 {
    match v.get(key) {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(-1.0),
        Some(Value::Bool(b)) => {
            if *b {
                1.0
            } else {
                0.0
            }
        }
        _ => -1.0,
    }
}

fn flag(v: &Value, key: &str) -> f64 {
    fnum(v, key)
}

// ------------------------------------------------------------- file helpers ---

fn bench_data_root() -> PathBuf {
    PathBuf::from("target").join("bench-data")
}

fn bench_ops_root() -> PathBuf {
    PathBuf::from("target").join("bench-ops")
}

/// Absolute path string for helper commands (no `\\?\` prefix).
fn abs(p: &Path) -> String {
    let full = if p.is_absolute() {
        p.to_path_buf()
    } else {
        match std::env::current_dir() {
            Ok(cwd) => cwd.join(p),
            Err(_) => p.to_path_buf(),
        }
    };
    let s = full.to_string_lossy().into_owned();
    s.strip_prefix(r"\\?\").map(|x| x.to_string()).unwrap_or(s)
}

fn dir_file_count(dir: &Path) -> usize {
    match fs::read_dir(dir) {
        Ok(it) => it.filter_map(|e| e.ok()).filter(|e| e.path().is_file()).count(),
        Err(_) => 0,
    }
}

fn pattern_chunk(seed: u64) -> Vec<u8> {
    let mut chunk = vec![0u8; 64 * 1024];
    let mut x = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407) | 1;
    for b in chunk.iter_mut() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        *b = (x >> 24) as u8;
    }
    chunk
}

fn write_pattern_file(path: &Path, len: usize, seed: u64) -> Result<(), String> {
    let chunk = pattern_chunk(seed);
    let mut f = fs::File::create(path).map_err(|e| format!("create {}: {e}", path.display()))?;
    let mut left = len;
    let mut off = 0usize;
    while left > 0 {
        let n = left.min(chunk.len());
        let start = off % chunk.len();
        let piece = if start + n <= chunk.len() {
            &chunk[start..start + n]
        } else {
            // Wrap: use two writes.
            let first = chunk.len() - start;
            f.write_all(&chunk[start..]).map_err(|e| format!("write {}: {e}", path.display()))?;
            f.write_all(&chunk[..n - first]).map_err(|e| format!("write {}: {e}", path.display()))?;
            off = (off + n) % chunk.len();
            left -= n;
            continue;
        };
        f.write_all(piece).map_err(|e| format!("write {}: {e}", path.display()))?;
        off = (off + n) % chunk.len();
        left -= n;
    }
    f.flush().map_err(|e| format!("flush {}: {e}", path.display()))?;
    Ok(())
}

/// Make sure `dir` holds exactly `count` files named by `name_fn`, each
/// `len` bytes of deterministic pattern content. Rebuilds the folder when the
/// count differs. Fast path: a ready folder is only counted.
fn ensure_files(
    dir: &Path,
    count: usize,
    len: usize,
    name_fn: &dyn Fn(usize) -> String,
) -> Result<(), String> {
    if dir_file_count(dir) == count {
        return Ok(());
    }
    clean_dir(dir);
    fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    for i in 0..count {
        let p = dir.join(name_fn(i));
        write_pattern_file(&p, len, i as u64 + 1)?;
    }
    Ok(())
}

pub fn ensure_5k_photos() -> Result<PathBuf, String> {
    let dir = bench_data_root().join("5k-photos");
    let exts = ["jpg", "jpg", "jpg", "png", "heic", "webp"];
    ensure_files(&dir, PHOTO_COUNT, 200, &|i| format!("Photo {:04}.{}", i + 1, exts[i % exts.len()]))?;
    Ok(dir)
}

pub fn ensure_10k_src() -> Result<PathBuf, String> {
    let dir = bench_data_root().join("ops").join("10k-src");
    ensure_files(&dir, TEN_K_COUNT, TEN_K_FILE_BYTES, &|i| format!("file_{:05}.dat", i))?;
    Ok(dir)
}

pub fn ensure_20k_src() -> Result<PathBuf, String> {
    let dir = bench_data_root().join("ops").join("20k-src");
    ensure_files(&dir, TWENTY_K_COUNT, 1_024, &|i| format!("item_{:05}.dat", i))?;
    Ok(dir)
}

pub fn ensure_large_src() -> Result<PathBuf, String> {
    let dir = bench_data_root().join("ops").join("large-src");
    let path = dir.join("big.bin");
    if let Ok(md) = fs::metadata(&path) {
        if md.len() == LARGE_FILE_BYTES {
            return Ok(path);
        }
    }
    clean_dir(&dir);
    fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    write_pattern_file(&path, LARGE_FILE_BYTES as usize, 42)?;
    Ok(path)
}

fn copy_10k_source_attrs(i: usize) -> u32 {
    COPY_10K_ATTR_CASES
        .iter()
        .find(|(idx, _)| *idx == i)
        .map(|(_, a)| *a)
        .unwrap_or(ATTR_ARCHIVE)
}

/// Make sure the copy-10k source files have the metadata the bench checks
/// (D-079): old known times on all 10,000 files and special attributes on 11
/// spread files. The data folder is cached; this scans file metadata and
/// re-applies the setup only when a file is out of date.
fn ensure_10k_meta(dir: &Path) -> Result<(), String> {
    let created = ticks_to_system(META_CREATED).ok_or("bad created ticks")?;
    let modified = ticks_to_system(META_MODIFIED).ok_or("bad modified ticks")?;
    let mut ready = true;
    for i in 0..TEN_K_COUNT {
        let p = dir.join(format!("file_{:05}.dat", i));
        match read_copy_meta(&p) {
            Ok(m) if (m.attrs & KEPT_ATTRS) == copy_10k_source_attrs(i) && m.created == created && m.modified == modified => {}
            _ => {
                ready = false;
                break;
            }
        }
    }
    if ready {
        return Ok(());
    }
    for i in 0..TEN_K_COUNT {
        let p = dir.join(format!("file_{:05}.dat", i));
        set_source_meta(&p, copy_10k_source_attrs(i))?;
    }
    Ok(())
}

/// Give the copy-large source file old known times and all four copied
/// attributes (read-only, hidden, system, temporary); the copy must keep them,
/// add ARCHIVE and use the copy time for creation and last access (D-079).
fn ensure_large_meta(big: &Path) -> Result<(), String> {
    let created = ticks_to_system(META_CREATED).ok_or("bad created ticks")?;
    let modified = ticks_to_system(META_MODIFIED).ok_or("bad modified ticks")?;
    if let Ok(m) = read_copy_meta(big) {
        if (m.attrs & KEPT_ATTRS) == COPIED_ATTRS && m.created == created && m.modified == modified {
            return Ok(());
        }
    }
    set_source_meta(big, COPIED_ATTRS)
}

/// Copy `src` files into `dst` (a fresh delete directory) unless it already
/// holds the full set. Not measured: this is test preparation.
fn prepare_from_cache(dst: &Path, src: &Path, count: usize) -> Result<(), String> {
    if dir_file_count(dst) == count {
        return Ok(());
    }
    let _ = fs::remove_dir_all(dst);
    fs::create_dir_all(dst).map_err(|e| format!("create {}: {e}", dst.display()))?;
    let mut n = 0usize;
    for e in fs::read_dir(src).map_err(|e| format!("read {}: {e}", src.display()))? {
        let e = e.map_err(|e| format!("read entry: {e}"))?;
        let p = e.path();
        if !p.is_file() {
            continue;
        }
        let to = dst.join(e.file_name());
        fs::copy(&p, &to).map_err(|e| format!("copy {}: {e}", p.display()))?;
        n += 1;
        if n >= count {
            break;
        }
    }
    if n != count {
        return Err(format!("prepare {}: copied {n} files, expected {count}", dst.display()));
    }
    Ok(())
}

fn walk_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        match e.file_type() {
            Ok(t) if t.is_dir() => walk_files(&p, out),
            Ok(t) if t.is_file() => out.push(p),
            _ => {}
        }
    }
}

fn hash_file(path: &Path) -> Result<(u64, u64), String> {
    let mut f = fs::File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let mut buf = vec![0u8; 256 * 1024];
    let mut h: u64 = 0xcbf29ce484222325;
    let mut len = 0u64;
    loop {
        let n = f.read(&mut buf).map_err(|e| format!("read {}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        len += n as u64;
        for &b in &buf[..n] {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
    }
    Ok((len, h))
}

/// (file count, total bytes) of all files below `dir`.
fn tree_stats(dir: &Path) -> (usize, u64) {
    let mut files = Vec::new();
    walk_files(dir, &mut files);
    let mut bytes = 0u64;
    for p in &files {
        if let Ok(md) = fs::metadata(p) {
            bytes += md.len();
        }
    }
    (files.len(), bytes)
}

/// Clear hidden/system/read-only/temporary attributes on files under `dir`
/// so remove_dir_all can remove a destination that holds copies with special
/// attributes (D-079). Directories are left as they are.
fn clear_file_attrs(dir: &Path) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        match e.file_type() {
            Ok(t) if t.is_dir() => clear_file_attrs(&p),
            Ok(t) if t.is_file() => {
                let _ = set_file_attrs(&p, 0x80); // FILE_ATTRIBUTE_NORMAL
            }
            _ => {}
        }
    }
}

fn clean_dir(dir: &Path) {
    clear_file_attrs(dir);
    let _ = fs::remove_dir_all(dir);
}

fn wide_path(p: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    p.as_os_str().encode_wide().chain(Some(0)).collect()
}

fn set_file_attrs(path: &Path, attrs: u32) -> Result<(), String> {
    let w = wide_path(path);
    unsafe { SetFileAttributesW(PCWSTR(w.as_ptr()), FILE_FLAGS_AND_ATTRIBUTES(attrs)) }
        .map_err(|e| format!("set attributes of {}: {e}", path.display()))
}

fn ticks_to_system(ticks: u64) -> Option<SystemTime> {
    let d = ticks.checked_sub(FILETIME_UNIX_EPOCH)?;
    Some(SystemTime::UNIX_EPOCH + Duration::from_nanos(d.checked_mul(100)?))
}

#[derive(Clone, Copy)]
struct CopyMeta {
    attrs: u32,
    created: SystemTime,
    accessed: SystemTime,
    modified: SystemTime,
}

fn read_copy_meta(path: &Path) -> Result<CopyMeta, String> {
    let md = fs::metadata(path).map_err(|e| format!("metadata {}: {e}", path.display()))?;
    let created = md.created().map_err(|e| format!("created {}: {e}", path.display()))?;
    let accessed = md.accessed().map_err(|e| format!("accessed {}: {e}", path.display()))?;
    let modified = md.modified().map_err(|e| format!("modified {}: {e}", path.display()))?;
    Ok(CopyMeta { attrs: md.file_attributes(), created, accessed, modified })
}

const FILE_WRITE_ATTRIBUTES_ACCESS: u32 = 0x0100;

/// Set known old creation/last-access/last-write times and attributes on a
/// bench source file (D-079). A FILE_WRITE_ATTRIBUTES handle also works when
/// the file is already read-only.
fn set_source_meta(path: &Path, attrs: u32) -> Result<(), String> {
    let c = ticks_to_system(META_CREATED).ok_or("bad created ticks")?;
    let a = ticks_to_system(META_ACCESSED).ok_or("bad accessed ticks")?;
    let m = ticks_to_system(META_MODIFIED).ok_or("bad modified ticks")?;
    let f = fs::OpenOptions::new()
        .access_mode(FILE_WRITE_ATTRIBUTES_ACCESS)
        .open(path)
        .map_err(|e| format!("open {} for attributes: {e}", path.display()))?;
    f.set_times(fs::FileTimes::new().set_created(c).set_accessed(a).set_modified(m))
        .map_err(|e| format!("set times of {}: {e}", path.display()))?;
    drop(f);
    set_file_attrs(path, attrs)
}

/// (attributes ok, times ok) for one copied file against its source (D-079):
/// the copied attributes (read-only, hidden, system, temporary) match the
/// source, ARCHIVE is set, the last-write time equals the source, and
/// creation and last access are inside the copy window (5 s tolerance for
/// the window; the source times are in 2020, so old copied times still fail).
fn check_copy_meta(src: &CopyMeta, dst: &CopyMeta, window_start: SystemTime, window_end: SystemTime) -> (bool, bool) {
    let want = (src.attrs & COPIED_ATTRS) | ATTR_ARCHIVE;
    let attrs_ok = (dst.attrs & KEPT_ATTRS) == want;
    let slack = Duration::from_secs(5);
    let lo = window_start.checked_sub(slack).unwrap_or(window_start);
    let hi = window_end + slack;
    let times_ok = dst.modified == src.modified
        && dst.created >= lo
        && dst.created <= hi
        && dst.accessed >= lo
        && dst.accessed <= hi;
    (attrs_ok, times_ok)
}

#[derive(Default)]
struct MetaCheck {
    checked: usize,
    attrs_bad: usize,
    times_bad: usize,
}

/// Check the metadata of every file in `dest_dir` against the source file of
/// the same name in `src_dir`.
fn check_tree_copy_meta(src_dir: &Path, dest_dir: &Path, window_start: SystemTime, window_end: SystemTime) -> MetaCheck {
    let mut files = Vec::new();
    walk_files(dest_dir, &mut files);
    let mut out = MetaCheck::default();
    for dst_path in files {
        let Some(name) = dst_path.file_name() else { continue };
        let src_path = src_dir.join(name);
        out.checked += 1;
        let (Ok(sm), Ok(dm)) = (read_copy_meta(&src_path), read_copy_meta(&dst_path)) else {
            out.attrs_bad += 1;
            out.times_bad += 1;
            continue;
        };
        let (attrs_ok, times_ok) = check_copy_meta(&sm, &dm, window_start, window_end);
        if !attrs_ok {
            out.attrs_bad += 1;
        }
        if !times_ok {
            out.times_bad += 1;
        }
    }
    out
}

// ------------------------------------------------------------- 1D runners ---

/// Phase 1D: icon cache. Open 5,000 photos, wait for real shell icons to
/// arrive on the worker, record the cache, then flood 800 synthetic 48x48
/// icons through the same LRU cache and record the cache again. The cache
/// must stay under its 4 MB cap and evict old entries.
fn run_icon_cache_1d(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let photos = ensure_5k_photos()?;
    let mut s = HelperSession::start(ctx.app, "coredir")?;
    let (opened, _) = s.send(&format!("OPEN {}", abs(&photos)))?;
    let t0 = Instant::now();
    let mut st = opened.clone();
    loop {
        if fnum(&st, "icons_loaded") >= 1.0 || t0.elapsed() >= Duration::from_millis(2_000) {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
        let (x, _) = s.send("STATUS")?;
        st = x;
    }
    let waited_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let icons_loaded = fnum(&st, "icons_loaded");
    let cache_mb = fnum(&st, "icon_cache_bytes") / MB;
    let cap_mb = fnum(&st, "icon_cache_cap_bytes") / MB;
    let evictions = fnum(&st, "icon_evictions");
    let (fl, _) = s.send(&format!("ICONS FLOOD {ICON_FLOOD_COUNT}"))?;
    let cache_after = fnum(&fl, "icon_cache_bytes") / MB;
    let evictions_after = fnum(&fl, "icon_evictions");
    add(rows, ctx, run, sc.name, "icon_cache_mb", "MB", cache_mb, "icon cache bytes accounted after real shell icons loaded for the open photo folder");
    add(rows, ctx, run, sc.name, "icon_cache_mb_after_flood", "MB", cache_after, "icon cache bytes after 800 synthetic 48x48 icons were inserted through the LRU cache (cap must hold)");
    add(rows, ctx, run, sc.name, "icon_cache_cap_mb", "MB", cap_mb, "icon cache cap reported by the app");
    add(rows, ctx, run, sc.name, "icons_loaded", "icons", icons_loaded, "real shell icons decoded on the icon worker so far");
    add(rows, ctx, run, sc.name, "icon_evictions", "evictions", evictions, "LRU evictions before the flood");
    add(rows, ctx, run, sc.name, "icon_evictions_after_flood", "evictions", evictions_after, "LRU evictions after the flood (proves the cap evicts)");
    add(rows, ctx, run, sc.name, "icon_wait_ms", "ms", waited_ms, "time from OPEN reply until at least one real icon was loaded (max 2 s)");
    add(rows, ctx, run, sc.name, "rows", "rows", fnum(&st, "rows"), "rows in the open photo folder");
    add(rows, ctx, run, sc.name, "visible_rows", "rows", fnum(&st, "visible_rows"), "visible item rows (1600x1000 DIP window, sidebar on)");
    s.close();
    Ok(())
}

/// Phase 1D: context menu build time. `MENU test20` builds a menu with 20
/// handlers in-process; `MENU real` builds the real Windows context menu
/// (IContextMenu) for the open folder. Both must finish in <= 60 ms.
fn run_menu_20_1d(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let mut s = HelperSession::start(ctx.app, "coredir")?;
    let (opened, _) = s.send(&format!("OPEN {}", abs(&ctx.data.join("1k"))))?;
    let (t20, wall20) = s.send("MENU test20")?;
    let (real, wall_real) = s.send("MENU real")?;
    add(rows, ctx, run, sc.name, "menu_ms", "ms", fnum(&t20, "menu_ms"), "app measure: request to menu built with 20 handlers (synthetic in-process handlers, no shell extension install)");
    add(rows, ctx, run, sc.name, "menu_items", "items", fnum(&t20, "menu_items"), "menu items added by the 20 handlers");
    add(rows, ctx, run, sc.name, "menu_fallback", "bool", flag(&t20, "menu_fallback"), "1 = the basic fallback menu was used");
    add(rows, ctx, run, sc.name, "menu_wall_ms", "ms", wall20, "bench round trip of MENU test20");
    add(rows, ctx, run, sc.name, "real_menu_ms", "ms", fnum(&real, "real_menu_ms"), "app measure: QueryContextMenu of the real system context menu (IContextMenu) for the open folder");
    add(rows, ctx, run, sc.name, "real_menu_items", "items", fnum(&real, "real_menu_items"), "items in the real system menu");
    add(rows, ctx, run, sc.name, "real_menu_ok", "bool", flag(&real, "real_menu_ok"), "1 = the real system menu was built");
    add(rows, ctx, run, sc.name, "real_menu_wall_ms", "ms", wall_real, "bench round trip of MENU real");
    add(rows, ctx, run, sc.name, "rows", "rows", fnum(&opened, "rows"), "rows in the open folder (data/1k)");
    s.close();
    Ok(())
}

/// Phase 1D: hung handler. `MENU hang` starts a synthetic handler that
/// sleeps 4 s and replies at once. While it runs, 20 STATUS commands measure
/// the worst message-loop stall; then STATUS is polled until the app reports
/// the menu fell back. The timeout is 1.9 s, so the catch must be <= 2 s.
fn run_menu_hang_1d(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let mut s = HelperSession::start(ctx.app, "coredir")?;
    let (r, _) = s.send("MENU hang")?;
    let pending_at_request = flag(&r, "menu_pending");
    let mut ping_max_ms = 0.0f64;
    for _ in 0..20 {
        let (_, wall) = s.send("STATUS")?;
        ping_max_ms = ping_max_ms.max(wall);
    }
    let t0 = Instant::now();
    let mut st = r;
    loop {
        if flag(&st, "menu_pending") < 0.5 {
            break;
        }
        if t0.elapsed() >= Duration::from_millis(4_000) {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
        let (x, _) = s.send("STATUS")?;
        st = x;
    }
    add(rows, ctx, run, sc.name, "hang_caught_ms", "ms", fnum(&st, "menu_hang_ms"), "app measure: hung-handler request to fallback menu (timeout 1.9 s)");
    add(rows, ctx, run, sc.name, "menu_fallback", "bool", flag(&st, "menu_fallback"), "1 = the basic fallback menu replaced the hung handler menu");
    add(rows, ctx, run, sc.name, "menu_pending_after", "bool", flag(&st, "menu_pending"), "menu_pending after the catch (expected 0)");
    add(rows, ctx, run, sc.name, "menu_pending_at_request", "bool", pending_at_request, "menu_pending in the reply to MENU hang (expected 1)");
    add(rows, ctx, run, sc.name, "ping_max_ms", "ms", ping_max_ms, "slowest of 20 STATUS round trips while the handler was hung (window keeps answering)");
    add(rows, ctx, run, sc.name, "pings", "pings", 20.0, "STATUS commands sent while the handler was hung");
    s.close();
    Ok(())
}

/// Phase 1D: 5,000 photos open warm. The list must show in <= 120 ms; icons
/// load later on the worker (recorded as information).
fn run_photos_5k_warm_1d(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let photos = ensure_5k_photos()?;
    let mut s = HelperSession::start(ctx.app, "coredir")?;
    let t0 = Instant::now();
    let (opened, wall_ms) = s.send(&format!("OPEN {}", abs(&photos)))?;
    let icons_at_open = fnum(&opened, "icons_loaded");
    let mut icons_later_ms = 0.0;
    let mut st = opened.clone();
    if icons_at_open < 1.0 {
        loop {
            if fnum(&st, "icons_loaded") >= 1.0 {
                icons_later_ms = t0.elapsed().as_secs_f64() * 1000.0 - wall_ms;
                break;
            }
            if t0.elapsed() >= Duration::from_millis(2_200) {
                icons_later_ms = -1.0;
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
            let (x, _) = s.send("STATUS")?;
            st = x;
        }
    }
    add(rows, ctx, run, sc.name, "open_ms", "ms", fnum(&opened, "ms"), "OPEN command to the painted frame (warm helper; 5,000 photos, icons load after the list)");
    add(rows, ctx, run, sc.name, "wall_ms", "ms", wall_ms, "bench round trip of OPEN");
    add(rows, ctx, run, sc.name, "rows", "rows", fnum(&opened, "rows"), "rows in the open folder (5,000 photos)");
    add(rows, ctx, run, sc.name, "painted_rows", "rows", fnum(&opened, "painted_rows"), "rows painted in the first frame (virtual list)");
    add(rows, ctx, run, sc.name, "visible_rows", "rows", fnum(&opened, "visible_rows"), "visible item rows (1600x1000 DIP window)");
    add(rows, ctx, run, sc.name, "icons_at_open", "icons", icons_at_open, "real icons already loaded when the OPEN reply arrived (expected 0: icons load later)");
    add(rows, ctx, run, sc.name, "icons_later_ms", "ms", icons_later_ms, "time after the OPEN reply until the first real icon was loaded (max 2.2 s)");
    add(rows, ctx, run, sc.name, "icons_loaded_after", "icons", fnum(&st, "icons_loaded"), "real icons loaded after the wait");
    s.close();
    Ok(())
}

// ------------------------------------------------------------- 1E runners ---

/// Phase 1E: copy 10,000 small files (4 KB) into a fresh destination.
fn run_copy_10k_1e(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let src = ensure_10k_src()?;
    ensure_10k_meta(&src)?;
    let dest = bench_ops_root().join("copy-10k");
    clean_dir(&dest);
    fs::create_dir_all(&dest).map_err(|e| format!("create {}: {e}", dest.display()))?;
    let local = bench_ops_root().join("local-copy-10k");
    clean_dir(&local);
    let local_s = abs(&local);
    let mut s = HelperSession::start_env(ctx.app, "coredir", &[("COREDIR_LOCAL_DIR", &local_s)])?;
    let t_before = SystemTime::now();
    let (r, wall_ms) = s.send_timeout(&format!("OPCOPY {}|{}", abs(&dest), abs(&src)), 60_000)?;
    let t_after = SystemTime::now();
    s.close();
    let (disk_files, disk_bytes) = tree_stats(&dest);
    let meta = check_tree_copy_meta(&src, &dest, t_before, t_after);
    let attrs_ok = meta.checked == TEN_K_COUNT && meta.attrs_bad == 0;
    let times_ok = meta.checked == TEN_K_COUNT && meta.times_bad == 0;
    add(rows, ctx, run, sc.name, "copy_ms", "ms", fnum(&r, "op_ms"), "app measure: OPCOPY start to completion for 10,000 files x 4,096 bytes (CopyFileEx per file on 5 workers into a temp .coredir-part folder, then one folder rename)");
    add(rows, ctx, run, sc.name, "ok", "bool", flag(&r, "op_ok"), "1 = the copy reported success");
    add(rows, ctx, run, sc.name, "files_ok", "files", fnum(&r, "op_files_done"), "files copied (op_files_done)");
    add(rows, ctx, run, sc.name, "failed", "files", fnum(&r, "op_failed"), "files that failed");
    add(rows, ctx, run, sc.name, "bytes_ok", "bytes", fnum(&r, "op_bytes_done"), "bytes copied (40,960,000 for 10,000 x 4,096)");
    add(rows, ctx, run, sc.name, "skipped", "files", fnum(&r, "op_skipped"), "files skipped");
    add(rows, ctx, run, sc.name, "disk_files", "files", disk_files as f64, "files counted on disk in the destination after the copy");
    add(rows, ctx, run, sc.name, "disk_bytes", "bytes", disk_bytes as f64, "file bytes counted on disk in the destination");
    add(rows, ctx, run, sc.name, "meta_files", "files", meta.checked as f64, "files compared for copied attributes and timestamps (source vs destination after the copy)");
    add(rows, ctx, run, sc.name, "attrs_ok", "bool", if attrs_ok { 1.0 } else { 0.0 }, "1 = all 10,000 copies keep the source read-only, hidden, system and temporary attributes and have ARCHIVE set (11 source files carry the four single attributes, three pairs, three triples and all four; the other 9,989 carry ARCHIVE only)");
    add(rows, ctx, run, sc.name, "times_ok", "bool", if times_ok { 1.0 } else { 0.0 }, "1 = all 10,000 copies keep the source last-write time (2020-01-01 00:00:02 UTC) and have creation and last-access in the copy window, not the old source times");
    add(rows, ctx, run, sc.name, "wall_ms", "ms", wall_ms, "bench round trip (write command to reply line)");
    clean_dir(&dest);
    clean_dir(&local);
    Ok(())
}

/// Compare three 1 MiB windows (first, middle, last) of two files: a spot
/// check that the copied bytes match the source (the op timing stays size-free).
fn spot_equal(a: &Path, b: &Path) -> bool {
    use std::io::{Read as _, Seek as _, SeekFrom};
    let (Ok(mut fa), Ok(mut fb)) = (fs::File::open(a), fs::File::open(b)) else { return false };
    let (Ok(ma), Ok(mb)) = (fa.metadata(), fb.metadata()) else { return false };
    if ma.len() != mb.len() || ma.len() == 0 {
        return false;
    }
    let len = ma.len();
    let win = (1024 * 1024u64).min(len) as usize;
    let starts = [0u64, (len - win as u64) / 2, len - win as u64];
    let mut ba = vec![0u8; win];
    let mut bb = vec![0u8; win];
    for s in starts {
        if fa.seek(SeekFrom::Start(s)).is_err() || fb.seek(SeekFrom::Start(s)).is_err() {
            return false;
        }
        if fa.read_exact(&mut ba).is_err() || fb.read_exact(&mut bb).is_err() {
            return false;
        }
        if ba != bb {
            return false;
        }
    }
    true
}

/// Phase 1E: copy one 4.3 GiB file into a fresh destination.
fn run_copy_large_1e(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let big = ensure_large_src()?;
    ensure_large_meta(&big)?;
    let src_meta = read_copy_meta(&big)?;
    let dest = bench_ops_root().join("copy-large");
    clean_dir(&dest);
    fs::create_dir_all(&dest).map_err(|e| format!("create {}: {e}", dest.display()))?;
    let local = bench_ops_root().join("local-copy-large");
    clean_dir(&local);
    let local_s = abs(&local);
    let mut s = HelperSession::start_env(ctx.app, "coredir", &[("COREDIR_LOCAL_DIR", &local_s)])?;
    let t_before = SystemTime::now();
    let (r, wall_ms) = s.send_timeout(&format!("OPCOPY {}|{}", abs(&dest), abs(&big)), 60_000)?;
    let t_after = SystemTime::now();
    s.close();
    let mut files = Vec::new();
    walk_files(&dest, &mut files);
    let dest_big = files
        .iter()
        .find(|p| p.file_name().map(|n| n.to_string_lossy() == "big.bin").unwrap_or(false))
        .cloned();
    let dest_meta = dest_big.as_ref().map(|p| read_copy_meta(p));
    let meta_checked = matches!(&dest_meta, Some(Ok(_)));
    let (attrs_ok, times_ok) = match &dest_meta {
        Some(Ok(dm)) => check_copy_meta(&src_meta, dm, t_before, t_after),
        _ => (false, false),
    };
    let size_ok = dest_big
        .as_ref()
        .map(|p| fs::metadata(p).map(|m| m.len() == LARGE_FILE_BYTES).unwrap_or(false))
        .unwrap_or(false);
    let content_ok = size_ok && dest_big.as_ref().map(|p| spot_equal(&big, p)).unwrap_or(false);
    add(rows, ctx, run, sc.name, "copy_ms", "ms", fnum(&r, "op_ms"), "app measure: OPCOPY start to completion for one 4,617,089,024-byte file (two-buffer pipeline with unbuffered destination writes, or CopyFileEx fallback, into a temp name, then rename)");
    add(rows, ctx, run, sc.name, "ok", "bool", flag(&r, "op_ok"), "1 = the copy reported success");
    add(rows, ctx, run, sc.name, "bytes_ok", "bytes", fnum(&r, "op_bytes_done"), "bytes copied (4,617,089,024 expected)");
    add(rows, ctx, run, sc.name, "failed", "files", fnum(&r, "op_failed"), "files that failed");
    add(rows, ctx, run, sc.name, "size_ok", "bool", if size_ok { 1.0 } else { 0.0 }, "1 = big.bin exists in the destination with the exact 4,617,089,024-byte size");
    add(rows, ctx, run, sc.name, "content_ok", "bool", if content_ok { 1.0 } else { 0.0 }, "1 = first, middle and last 1 MiB of big.bin match the source byte for byte (spot check after the copy)");
    add(rows, ctx, run, sc.name, "meta_files", "files", if meta_checked { 1.0 } else { 0.0 }, "files compared for copied attributes and timestamps (big.bin source vs destination after the copy)");
    add(rows, ctx, run, sc.name, "attrs_ok", "bool", if attrs_ok { 1.0 } else { 0.0 }, "1 = big.bin keeps the source read-only, hidden, system and temporary attributes and has ARCHIVE set");
    add(rows, ctx, run, sc.name, "times_ok", "bool", if times_ok { 1.0 } else { 0.0 }, "1 = big.bin keeps the source last-write time (2020-01-01 00:00:02 UTC) and has creation and last-access in the copy window, not the old source times");
    add(rows, ctx, run, sc.name, "dest_files", "files", files.len() as f64, "files found in the destination after the copy");
    add(rows, ctx, run, sc.name, "wall_ms", "ms", wall_ms, "bench round trip (write command to reply line)");
    clean_dir(&dest);
    clean_dir(&local);
    Ok(())
}

/// Phase 1E: recycle 20,000 files in one journaled batch, then undo.
fn run_delete_20k_1e(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let cache = ensure_20k_src()?;
    let dir = bench_ops_root().join("delete-20k");
    prepare_from_cache(&dir, &cache, TWENTY_K_COUNT)?;
    let local = bench_ops_root().join("local-delete-20k");
    clean_dir(&local);
    let local_s = abs(&local);
    let mut s = HelperSession::start_env(ctx.app, "coredir", &[("COREDIR_LOCAL_DIR", &local_s)])?;
    let (del, wall_del) = s.send_timeout(&format!("OPRECYCLE {}", abs(&dir)), 60_000)?;
    let (undo, wall_undo) = s.send_timeout("OPUNDO", 60_000)?;
    let (st, _) = s.send("OPSTATUS")?;
    s.close();
    let files_back = dir_file_count(&dir) as f64;
    add(rows, ctx, run, sc.name, "delete_ms", "ms", fnum(&del, "op_ms"), "app measure: OPRECYCLE start to completion for 20,000 files (batch $I/$R move to the Recycle Bin, journaled)");
    add(rows, ctx, run, sc.name, "files_deleted", "files", fnum(&del, "op_files_done"), "files moved to the Recycle Bin");
    add(rows, ctx, run, sc.name, "failed", "files", fnum(&del, "op_failed"), "files that failed to delete");
    add(rows, ctx, run, sc.name, "delete_ok", "bool", flag(&del, "op_ok"), "1 = the delete reported success");
    add(rows, ctx, run, sc.name, "undoable_after_delete", "ops", fnum(&del, "undoable"), "undoable journal operations after the delete (1)");
    add(rows, ctx, run, sc.name, "undo_ms", "ms", fnum(&undo, "op_ms"), "app measure: OPUNDO start to completion for 20,000 files (move back from the Recycle Bin $R names)");
    add(rows, ctx, run, sc.name, "files_restored", "files", fnum(&undo, "op_files_done"), "files restored by undo");
    add(rows, ctx, run, sc.name, "undo_failed", "files", fnum(&undo, "op_failed"), "files that failed to restore");
    add(rows, ctx, run, sc.name, "undo_ok", "bool", flag(&undo, "op_ok"), "1 = undo reported success");
    add(rows, ctx, run, sc.name, "files_back", "files", files_back, "files counted in the folder after undo (20,000 expected)");
    add(rows, ctx, run, sc.name, "undoable", "ops", fnum(&undo, "undoable"), "undoable journal operations after undo (0)");
    add(rows, ctx, run, sc.name, "redoable", "ops", fnum(&undo, "redoable"), "redoable journal operations after undo (1)");
    add(rows, ctx, run, sc.name, "status_undoable", "ops", fnum(&st, "undoable"), "undoable reported by a separate OPSTATUS");
    add(rows, ctx, run, sc.name, "wall_delete_ms", "ms", wall_del, "bench round trip of OPRECYCLE");
    add(rows, ctx, run, sc.name, "wall_undo_ms", "ms", wall_undo, "bench round trip of OPUNDO");
    clean_dir(&dir);
    clean_dir(&local);
    Ok(())
}

// --------------------------------------------------------- kill-safety ---

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum KillKind {
    Copy,
    Move,
    Delete,
}

/// A source file that must survive a kill intact (somewhere).
struct Expected {
    name: String,
    len: u64,
    hash: u64,
}

fn build_kill_sources(work: &Path, kind: KillKind) -> Result<(PathBuf, Vec<Expected>), String> {
    let src = work.join("src");
    fs::create_dir_all(&src).map_err(|e| format!("create {}: {e}", src.display()))?;
    let mut expected = Vec::new();
    match kind {
        KillKind::Copy | KillKind::Move => {
            for i in 0..500u32 {
                let name = format!("f{i:04}.bin");
                let p = src.join(&name);
                write_pattern_file(&p, 8 * 1024, i as u64 + 7)?;
                let (len, hash) = hash_file(&p)?;
                expected.push(Expected { name, len, hash });
            }
            let big = src.join("big.bin");
            write_pattern_file(&big, 12 * 1024 * 1024, 99)?;
            let (len, hash) = hash_file(&big)?;
            expected.push(Expected { name: "big.bin".into(), len, hash });
        }
        KillKind::Delete => {
            for i in 0..900u32 {
                let name = format!("k{i:04}.dat");
                let p = src.join(&name);
                write_pattern_file(&p, 1024, i as u64 + 11)?;
                let (len, hash) = hash_file(&p)?;
                expected.push(Expected { name, len, hash });
            }
        }
    }
    Ok((src, expected))
}

fn is_temp_name(name: &str) -> bool {
    name.ends_with(".coredir-part")
}

/// True when a folder in `p` ends with `.coredir-part`: a file inside such a
/// folder is a temp file of a folder copy.
fn is_temp_path(p: &Path) -> bool {
    p.components().any(|c| is_temp_name(&c.as_os_str().to_string_lossy()))
}

/// Check the destination tree after a kill: every complete-looking file
/// (anything not ending in `.coredir-part` and not inside a `.coredir-part`
/// folder) must match a source file in size and content. Returns
/// (bad_files, complete_files) and adds temp files to `temp_count`.
fn audit_dest(dest: &Path, expected: &HashMap<String, (u64, u64)>, temp_count: &mut u32) -> (u32, u32) {
    let mut bad = 0u32;
    let mut complete = 0u32;
    let mut files = Vec::new();
    walk_files(dest, &mut files);
    for p in files {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if is_temp_name(&name) || is_temp_path(&p) {
            *temp_count += 1;
            continue;
        }
        match expected.get(&name) {
            Some(&(len, hash)) => match hash_file(&p) {
                Ok((l, h)) if l == len && h == hash => complete += 1,
                _ => bad += 1,
            },
            None => bad += 1, // a final-named file that is not a complete source file
        }
    }
    (bad, complete)
}

/// Phase 1E: 20 forced kills. For each iteration a fresh helper starts an
/// operation on fresh source files, the bench kills the process mid-way and
/// checks the invariants: no complete-looking partial file, no lost or
/// corrupted source, and a restarted helper can undo the journaled operation
/// until the journal is empty. The sources must be back intact afterwards.
fn run_kill_safety_1e(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let root = bench_ops_root().join("kill");
    clean_dir(&root);
    fs::create_dir_all(&root).map_err(|e| format!("create {}: {e}", root.display()))?;
    let delays_copy = [3u64, 5, 8, 12, 17, 23, 31, 42];
    let delays_move = [3u64, 6, 10, 16, 24, 36];
    let delays_delete = [3u64, 5, 8, 12, 17, 25];
    let mut bad_files = 0u32;
    let mut broken_journal = 0u32;
    let mut restore_bad = 0u32;
    let mut leftover_temps = 0u32;
    let mut journaled = 0u32;

    for i in 0..KILL_ITERATIONS {
        let kind = if i < KILL_COPY_ITERS {
            KillKind::Copy
        } else if i < KILL_COPY_ITERS + KILL_MOVE_ITERS {
            KillKind::Move
        } else {
            KillKind::Delete
        };
        let delay = match kind {
            KillKind::Copy => delays_copy[i],
            KillKind::Move => delays_move[i - KILL_COPY_ITERS],
            KillKind::Delete => delays_delete[i - KILL_COPY_ITERS - KILL_MOVE_ITERS],
        };
        let work = abs(&root.join(format!("work-{i}")));
        let local = abs(&root.join(format!("local-{i}")));
        let work_p = PathBuf::from(&work);
        let local_p = PathBuf::from(&local);
        clean_dir(&work_p);
        clean_dir(&local_p);
        fs::create_dir_all(&work_p).map_err(|e| format!("create {}: {e}", work))?;
        let (src, expected) = build_kill_sources(&work_p, kind)?;
        let exp_map: HashMap<String, (u64, u64)> =
            expected.iter().map(|e| (e.name.clone(), (e.len, e.hash))).collect();

        // Where the operation goes and which command starts it.
        let (dest, cmd) = match kind {
            KillKind::Copy | KillKind::Move => {
                let dst = work_p.join("dst");
                fs::create_dir_all(&dst).map_err(|e| format!("create {}: {e}", dst.display()))?;
                let verb = if kind == KillKind::Copy { "OPCOPY" } else { "OPMOVE" };
                (dst.clone(), format!("{verb} {}|{}", abs(&dst), abs(&src)))
            }
            KillKind::Delete => (src.clone(), format!("OPRECYCLE {}", abs(&src))),
        };

        // Start the helper, send the op, kill it after the delay.
        let mut killed = false;
        if let Ok(mut s) = HelperSession::start_env(ctx.app, "coredir", &[("COREDIR_LOCAL_DIR", &local)]) {
            let _ = s.send_nowait(&cmd);
            std::thread::sleep(Duration::from_millis(delay));
            s.kill_now();
            killed = true;
        }
        if !killed {
            bad_files += 1;
            continue;
        }
        // Did anything get journaled?
        let journal_dir = local_p.join("journal");
        let has_journal = fs::read_dir(&journal_dir).map(|mut it| it.next().is_some()).unwrap_or(false);
        if has_journal {
            journaled += 1;
        }

        // (a) and (b): check the destination / source state.
        match kind {
            KillKind::Copy => {
                let (bad, _complete) = audit_dest(&dest, &exp_map, &mut leftover_temps);
                bad_files += bad;
                // Source must be intact.
                for e in &expected {
                    match hash_file(&src.join(&e.name)) {
                        Ok((l, h)) if l == e.len && h == e.hash => {}
                        _ => bad_files += 1,
                    }
                }
            }
            KillKind::Move => {
                let (bad, _complete) = audit_dest(&dest, &exp_map, &mut leftover_temps);
                bad_files += bad;
                // Each source file must exist complete in exactly one place.
                let mut dst_files = Vec::new();
                walk_files(&dest, &mut dst_files);
                let dst_names: std::collections::HashSet<String> = dst_files
                    .iter()
                    .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
                    .collect();
                for e in &expected {
                    let mut found = false;
                    let sp = src.join(&e.name);
                    if let Ok((l, h)) = hash_file(&sp) {
                        if l == e.len && h == e.hash {
                            found = true;
                        } else {
                            bad_files += 1;
                            found = true; // counted as a problem already
                        }
                    }
                    if !found && !dst_names.contains(&e.name) {
                        bad_files += 1; // lost: neither in the source nor complete in the destination
                    }
                }
            }
            KillKind::Delete => {
                // Every file still in the source folder must be complete.
                let mut files = Vec::new();
                walk_files(&src, &mut files);
                for p in &files {
                    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    if is_temp_name(&name) {
                        leftover_temps += 1;
                        continue;
                    }
                    match exp_map.get(&name) {
                        Some(&(len, hash)) => match hash_file(p) {
                            Ok((l, h)) if l == len && h == hash => {}
                            _ => bad_files += 1,
                        },
                        None => bad_files += 1,
                    }
                }
            }
        }

        // (c) the journal must undo cleanly after the kill.
        match HelperSession::start_env(ctx.app, "coredir", &[("COREDIR_LOCAL_DIR", &local)]) {
            Ok(mut s) => {
                let mut undoable_left = 1.0f64;
                let mut first = true;
                for _ in 0..30 {
                    if !first && undoable_left <= 0.0 {
                        break;
                    }
                    first = false;
                    match s.send_timeout("OPUNDO", 15_000) {
                        Ok((u, _)) => {
                            if flag(&u, "op_ok") != 1.0 || fnum(&u, "op_failed") > 0.0 {
                                broken_journal += 1;
                                break;
                            }
                            undoable_left = fnum(&u, "undoable");
                            if undoable_left < 0.0 {
                                broken_journal += 1;
                                break;
                            }
                        }
                        Err(_) => {
                            broken_journal += 1;
                            break;
                        }
                    }
                }
                if undoable_left > 0.0 {
                    broken_journal += 1;
                }
                s.close();
            }
            Err(_) => broken_journal += 1,
        }

        // After undo: all sources must be back in the source folder.
        for e in &expected {
            match hash_file(&src.join(&e.name)) {
                Ok((l, h)) if l == e.len && h == e.hash => {}
                _ => restore_bad += 1,
            }
        }
        clean_dir(&work_p);
        clean_dir(&local_p);
    }
    clean_dir(&root);

    let pass = bad_files == 0 && broken_journal == 0 && restore_bad == 0;
    add(rows, ctx, run, sc.name, "kill_pass", "bool", if pass { 1.0 } else { 0.0 }, "1 = no bad file, no broken journal, all sources restored after 20 forced kills");
    add(rows, ctx, run, sc.name, "kills", "kills", KILL_ITERATIONS as f64, "forced kills (8 during copy, 6 during move, 6 during delete)");
    add(rows, ctx, run, sc.name, "bad_files", "files", bad_files as f64, "complete-looking files with wrong content/size, unexpected files, or lost sources after a kill");
    add(rows, ctx, run, sc.name, "broken_journal", "ops", broken_journal as f64, "restarted helpers whose undo failed or left the journal non-empty");
    add(rows, ctx, run, sc.name, "restore_bad", "files", restore_bad as f64, "source files not back with the original content after undo");
    add(rows, ctx, run, sc.name, "leftover_temps", "files", leftover_temps as f64, "leftover .coredir-part temp files seen (allowed; they never look complete)");
    add(rows, ctx, run, sc.name, "journaled", "kills", journaled as f64, "iterations where a journal record existed after the kill");
    add(rows, ctx, run, sc.name, "iterations_copy", "kills", KILL_COPY_ITERS as f64, "kills during OPCOPY");
    add(rows, ctx, run, sc.name, "iterations_move", "kills", KILL_MOVE_ITERS as f64, "kills during OPMOVE");
    add(rows, ctx, run, sc.name, "iterations_delete", "kills", KILL_DELETE_ITERS as f64, "kills during OPRECYCLE");
    Ok(())
}

// ------------------------------------------------------------- 1F runner ---

/// Phase 1F: warm helper. Start `coredir.exe --helper --idle-ms 2500`, sample
/// its private memory 600 ms after spawn, and check that it exits by itself
/// after the idle timeout and leaves no process behind.
fn run_helper_idle_1f(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let local = bench_ops_root().join("helper-local");
    clean_dir(&local);
    let local_s = abs(&local);
    let t0 = Instant::now();
    let mut child = Command::new(ctx.app)
        .arg("--helper")
        .arg("--idle-ms")
        .arg(HELPER_IDLE_MS.to_string())
        .env("COREDIR_LOCAL_DIR", &local_s)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("start helper: {e}"))?;
    let pid = child.id();
    std::thread::sleep(Duration::from_millis(600));
    let ws_mb = match sample_memory(pid) {
        Ok(m) => m.private_ws as f64 / MB,
        Err(_) => -1.0,
    };
    let mut exited = false;
    let mut exit_ms = -1.0f64;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => {
                exited = true;
                exit_ms = t0.elapsed().as_secs_f64() * 1000.0;
                break;
            }
            Err(_) => {
                exited = true;
                exit_ms = t0.elapsed().as_secs_f64() * 1000.0;
                break;
            }
            Ok(None) if t0.elapsed() >= Duration::from_millis(HELPER_IDLE_MS + 4_000) => break,
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    let mut left = 0.0;
    if !exited {
        left = 1.0;
        let _ = child.kill();
        let _ = child.wait();
    }
    add(rows, ctx, run, sc.name, "helper_ws_mb", "MB", ws_mb, "external sample of the --helper process private working set 600 ms after spawn (idle, no window)");
    add(rows, ctx, run, sc.name, "helper_idle_ms", "ms", HELPER_IDLE_MS as f64, "idle timeout passed to --helper for this run (30 minutes in normal use)");
    add(rows, ctx, run, sc.name, "helper_exit", "bool", if exited { 1.0 } else { 0.0 }, "1 = the helper exited by itself after the idle timeout");
    add(rows, ctx, run, sc.name, "helper_exit_ms", "ms", exit_ms, "spawn to helper exit (idle timeout + startup)");
    add(rows, ctx, run, sc.name, "helper_left", "procs", left, "1 = the helper was still running after idle timeout + 4 s (killed by the bench)");
    clean_dir(&local);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_have_unique_names_and_gate_metrics() {
        let mut names = Vec::new();
        for table in [PHASE1D, PHASE1E, PHASE1F] {
            for sc in table {
                assert!(!names.contains(&sc.name), "duplicate scenario {}", sc.name);
                names.push(sc.name);
                for g in sc.gates {
                    assert!(!g.metric.is_empty(), "{} gate without metric", sc.name);
                }
            }
        }
        assert_eq!(names.len(), 9);
        assert!(names.contains(&"icon-cache"));
        assert!(names.contains(&"kill-safety"));
        assert!(names.contains(&"helper-idle"));
    }

    #[test]
    fn missing_json_fields_are_negative() {
        let v: Value = serde_json::from_str(r#"{"op_ok":true,"op_ms":12.5,"op_error":null}"#).unwrap();
        assert_eq!(flag(&v, "op_ok"), 1.0);
        assert_eq!(fnum(&v, "op_ms"), 12.5);
        assert_eq!(fnum(&v, "op_failed"), -1.0);
        let b: Value = serde_json::from_str(r#"{"menu_fallback":false}"#).unwrap();
        assert_eq!(flag(&b, "menu_fallback"), 0.0);
    }

    #[test]
    fn temp_names_are_detected() {
        assert!(is_temp_name("file.txt.coredir-part"));
        assert!(!is_temp_name("file.txt"));
        assert!(!is_temp_name("coredir-part"));
        assert!(is_temp_path(Path::new("d:/dst/folder.coredir-part/sub/file.txt")));
        assert!(!is_temp_path(Path::new("d:/dst/folder/file.txt")));
    }

    #[test]
    fn spot_check_finds_changed_bytes() {
        let dir = std::env::temp_dir().join(format!("coredir-bench-spot-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let a = dir.join("a.bin");
        let b = dir.join("b.bin");
        let data: Vec<u8> = (0..2_500_000usize).map(|i| (i % 251) as u8).collect();
        fs::write(&a, &data).unwrap();
        fs::write(&b, &data).unwrap();
        assert!(spot_equal(&a, &b));
        // One changed byte in the middle window is found.
        let mut changed = data.clone();
        changed[1_250_000] ^= 0xFF;
        fs::write(&b, &changed).unwrap();
        assert!(!spot_equal(&a, &b));
        // A different length is rejected.
        fs::write(&b, &data[..data.len() - 1]).unwrap();
        assert!(!spot_equal(&a, &b));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn copy_meta_check_detects_attribute_and_time_changes() {
        let dir = std::env::temp_dir().join(format!("coredir-bench-meta-{}", std::process::id()));
        clean_dir(&dir);
        fs::create_dir_all(&dir).unwrap();
        let src = dir.join("src.bin");
        fs::write(&src, b"copy metadata test").unwrap();
        set_source_meta(&src, COPIED_ATTRS).unwrap();
        let created = ticks_to_system(META_CREATED).unwrap();
        let modified = ticks_to_system(META_MODIFIED).unwrap();
        let src_meta = read_copy_meta(&src).unwrap();
        assert_eq!(src_meta.attrs & KEPT_ATTRS, COPIED_ATTRS);
        assert_eq!(src_meta.created, created);
        assert_eq!(src_meta.modified, modified);

        // CopyFileEx (std::fs::copy) keeps the copied attributes and the
        // last-write time like the tree copy path; creation and last access
        // are the copy time.
        let dst = dir.join("dst.bin");
        let start = SystemTime::now();
        fs::copy(&src, &dst).unwrap();
        let end = SystemTime::now();
        let dst_meta = read_copy_meta(&dst).unwrap();
        assert_eq!(dst_meta.attrs & KEPT_ATTRS, COPIED_ATTRS | ATTR_ARCHIVE);
        assert_eq!(check_copy_meta(&src_meta, &dst_meta, start, end), (true, true));

        // A missing copied attribute is caught.
        set_file_attrs(&dst, ATTR_ARCHIVE).unwrap();
        let bad = read_copy_meta(&dst).unwrap();
        assert!(!check_copy_meta(&src_meta, &bad, start, end).0);

        // A wrong last-write time is caught.
        set_file_attrs(&dst, COPIED_ATTRS | ATTR_ARCHIVE).unwrap();
        let f = fs::OpenOptions::new().access_mode(FILE_WRITE_ATTRIBUTES_ACCESS).open(&dst).unwrap();
        f.set_times(fs::FileTimes::new().set_modified(created)).unwrap();
        drop(f);
        let bad = read_copy_meta(&dst).unwrap();
        assert!(!check_copy_meta(&src_meta, &bad, start, end).1);

        // Old creation and last-access times are caught (not the copy time).
        let f = fs::OpenOptions::new().access_mode(FILE_WRITE_ATTRIBUTES_ACCESS).open(&dst).unwrap();
        f.set_times(fs::FileTimes::new().set_created(created).set_accessed(created).set_modified(modified))
            .unwrap();
        drop(f);
        let bad = read_copy_meta(&dst).unwrap();
        assert!(!check_copy_meta(&src_meta, &bad, start, end).1);

        // Cleanup clears hidden/system/read-only/temporary before remove.
        clean_dir(&dir);
        assert!(!src.exists() && !dst.exists());
    }

    #[test]
    fn tree_copy_meta_check_counts_bad_files() {
        let dir = std::env::temp_dir().join(format!("coredir-bench-tree-meta-{}", std::process::id()));
        clean_dir(&dir);
        let src = dir.join("src");
        let dst = dir.join("dst");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dst).unwrap();
        let cases = [
            ("a.bin", COPIED_ATTRS),
            ("b.bin", ATTR_READONLY | ATTR_HIDDEN),
            ("c.bin", ATTR_SYSTEM | ATTR_TEMPORARY),
        ];
        for (name, attrs) in cases {
            let p = src.join(name);
            fs::write(&p, name.as_bytes()).unwrap();
            set_source_meta(&p, attrs).unwrap();
        }
        let start = SystemTime::now();
        for (name, _) in cases {
            fs::copy(src.join(name), dst.join(name)).unwrap();
        }
        let end = SystemTime::now();
        let ok = check_tree_copy_meta(&src, &dst, start, end);
        assert_eq!((ok.checked, ok.attrs_bad, ok.times_bad), (3, 0, 0));

        // b.bin loses its copied attributes; c.bin gets an old last-write time.
        set_file_attrs(&dst.join("b.bin"), ATTR_ARCHIVE).unwrap();
        let f = fs::OpenOptions::new()
            .access_mode(FILE_WRITE_ATTRIBUTES_ACCESS)
            .open(dst.join("c.bin"))
            .unwrap();
        f.set_times(fs::FileTimes::new().set_modified(ticks_to_system(META_CREATED).unwrap()))
            .unwrap();
        drop(f);
        let bad = check_tree_copy_meta(&src, &dst, start, end);
        assert_eq!((bad.checked, bad.attrs_bad, bad.times_bad), (3, 1, 1));
        clean_dir(&dir);
        assert!(!src.exists() && !dst.exists());
    }
}
