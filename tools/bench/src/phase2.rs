//! Phase 2A scenarios: name index (`.cdix`, D-083, D-084).
//!
//! `index-query-5m`: builds (once, cached under `target/bench-index/`) a
//! 5,000,000-entry synthetic index, then measures exact/prefix/substring
//! queries, search-as-you-type with the 30 ms debounce, and the resident
//! mapped pages of the index.
//! `index-build-100k`: scans the real `data/100k` folder without admin,
//! builds a `.cdix` snapshot, opens it and queries it.
//! `index-build-1m`: full scan of the real 1,000,000-file tree `data/1m`
//! (1,000 folders) without admin. `index-build-1m-admin`: admin fast build of
//! the same tree from the NTFS MFT. Each 1m scenario skips with a message in
//! the wrong shell (the no-admin one needs a normal shell, the MFT one an
//! elevated shell), so its CSV rows always state which shell measured them.
//! `index-live`: live updates on the `data/live` tree (200 files, 4 folders):
//! a `ReadDirectoryChangesW` watch finds 5 newly saved files (`find_ms`,
//! target <= 1 s), then the watch stops and files created/deleted while it is
//! off are applied by the USN journal catch-up; reopening the base + delta
//! checks that the changes persist. Runs in a normal (not elevated) shell; an
//! elevated shell skips it (no rows written).

use crate::csv::Row;
use crate::phase1::{add, run_table};
use crate::proto::{num, sample_memory, HelperSession, MB};
use crate::scenarios::{Ctx, Gate, ScenarioDef};
use coredir_index::{
    catch_up_usn, date_ticks, is_elevated, scan_into, scan_mft_into, usn_journal_info, DirWatcher,
    Hit, IndexBuilder, LiveIndex, NameIndex, ScanOptions,
};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const INDEX_5M_ENTRIES: usize = 5_000_000;
pub const INDEX_FOLDERS: usize = 1_000;
pub const QUERY_LIMIT: usize = 50;
pub const TYPE_DEBOUNCE_MS: u64 = 30;
/// 2020-01-01 00:00:00 UTC in FILETIME ticks.
const FILETIME_BASE: u64 = 132_223_104_000_000_000;

const WORDS: [&str; 16] = [
    "annual", "report", "invoice", "meeting", "notes", "design", "budget", "summary", "draft",
    "final", "client", "project", "photo", "backup", "plan", "review",
];
const EXTS: [&str; 16] = [
    "pdf", "txt", "docx", "xlsx", "pptx", "jpg", "png", "zip", "rs", "toml", "md", "mp4", "csv",
    "json", "log", "",
];

/// Phase 2A scenarios for the name index.
/// Gate 2A: 5,000,000 names searched <= 20 ms; typing shows results <= 50 ms
/// after the key (30 ms delay + query); an index build of 1,000,000 files
/// <= 5 s with admin (NTFS MFT) and <= 60 s without admin (full scan); index
/// RAM pages <= 6 MB; a new file is found <= 1 s after save (live updates).
pub const PHASE2A: &[ScenarioDef] = &[
    ScenarioDef {
        name: "index-query-5m",
        title: "Search 5,000,000 names in the memory-mapped name index (exact, prefix, substring) and type-ahead",
        set: "none",
        gates: &[
            Gate { metric: "query_ms", limit: 20.0, min: Some(0.0), limit_pass_with_work: None, unit: "ms", label: "Phase 2A gate" },
            Gate { metric: "type_ms", limit: 50.0, min: Some(0.0), limit_pass_with_work: None, unit: "ms", label: "Phase 2A gate" },
            Gate { metric: "index_ram_mb", limit: 6.0, min: Some(0.0), limit_pass_with_work: None, unit: "MB", label: "Phase 2A gate" },
            Gate { metric: "entries", limit: 5_000_000.0, min: Some(5_000_000.0), limit_pass_with_work: None, unit: "entries", label: "Phase 2A gate" },
            Gate { metric: "query_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 2A gate" },
        ],
        run: run_index_query_5m,
    },
    ScenarioDef {
        name: "index-build-100k",
        title: "Build a name index from the real 100,000-file folder without admin, open it and query it",
        set: "100k",
        gates: &[
            Gate { metric: "entries", limit: 100_000.0, min: Some(100_000.0), limit_pass_with_work: None, unit: "files", label: "Phase 2A gate" },
            Gate { metric: "build_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 2A gate" },
        ],
        run: run_index_build_100k,
    },
    ScenarioDef {
        name: "index-build-1m",
        title: "Build a name index from the real 1,000,000-file tree (1,000 folders) without admin, open it and query it",
        set: "1m",
        gates: &[
            Gate { metric: "build_ms", limit: 60_000.0, min: Some(0.0), limit_pass_with_work: None, unit: "ms", label: "Phase 2A gate" },
            Gate { metric: "entries", limit: 1_000_000.0, min: Some(1_000_000.0), limit_pass_with_work: None, unit: "files", label: "Phase 2A gate" },
            Gate { metric: "build_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 2A gate" },
        ],
        run: run_index_build_1m,
    },
    ScenarioDef {
        name: "index-build-1m-admin",
        title: "Admin fast build: read the NTFS MFT directly for the same 1,000,000-file tree, open it and query it",
        set: "1m",
        gates: &[
            Gate { metric: "build_ms", limit: 5_000.0, min: Some(0.0), limit_pass_with_work: None, unit: "ms", label: "Phase 2A gate" },
            Gate { metric: "entries", limit: 1_000_000.0, min: Some(1_000_000.0), limit_pass_with_work: None, unit: "files", label: "Phase 2A gate" },
            Gate { metric: "build_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 2A gate" },
        ],
        run: run_index_build_1m_admin,
    },
    ScenarioDef {
        name: "index-live",
        title: "Live updates: a ReadDirectoryChangesW watch finds 5 newly saved files; USN journal catch-up applies changes made while the watch was off",
        set: "live",
        gates: &[
            Gate { metric: "find_ms", limit: 1_000.0, min: Some(0.0), limit_pass_with_work: None, unit: "ms", label: "Phase 2A gate" },
            Gate { metric: "live_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 2A gate" },
            Gate { metric: "caught_up", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 2A gate" },
            Gate { metric: "reload_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 2A gate" },
        ],
        run: run_index_live,
    },
    ScenarioDef {
        name: "index-autocomplete",
        title: "Address-bar folder completion from the name index: typed prefixes show suggestions in <= 50 ms (30 ms debounce + index completion + paint)",
        set: "none",
        gates: &[
            Gate { metric: "ac_ms", limit: 50.0, min: Some(0.0), limit_pass_with_work: None, unit: "ms", label: "Phase 2A gate" },
            Gate { metric: "ac_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 2A gate" },
        ],
        run: run_index_autocomplete,
    },
    ScenarioDef {
        name: "index-startup",
        title: "App start-up index watch and catch-up: files saved and deleted while the app was closed are caught up from the USN journal at launch (<= 1 s) and watched after",
        set: "live",
        gates: &[
            Gate { metric: "startup_ms", limit: 1_000.0, min: Some(0.0), limit_pass_with_work: None, unit: "ms", label: "Phase 2A gate" },
            Gate { metric: "found_ms", limit: 1_000.0, min: Some(0.0), limit_pass_with_work: None, unit: "ms", label: "Phase 2A gate" },
            Gate { metric: "startup_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 2A gate" },
        ],
        run: run_index_startup,
    },
    ScenarioDef {
        name: "index-health",
        title: "Index health, disk-use report and rebuild: version check (bad snapshot reported), INDEXSTATUS, INDEXREBUILD D while the UI answers STATUS pings (<= 200 ms)",
        set: "100k",
        gates: &[
            Gate { metric: "ui_ping_ms", limit: 200.0, min: Some(0.0), limit_pass_with_work: None, unit: "ms", label: "Phase 2A gate" },
            Gate { metric: "health_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 2A gate" },
            Gate { metric: "rebuilt_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 2A gate" },
            Gate { metric: "bad_reported", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 2A gate" },
        ],
        run: run_index_health,
    },
];

pub fn run_app_2a(ctx: &Ctx, runs: u32, filter: &[String], print: bool) -> Result<Vec<Row>, String> {
    run_table(ctx, runs, filter, print, PHASE2A, "Phase 2A")
}

/// Phase 2B constants: filter query limit and the UI result list size.
pub const FILTER_QUERY_LIMIT: usize = 50;
pub const UI_SEARCH_LIMIT: usize = 10_000;

/// Phase 2B scenarios: search filters and the app search box.
/// Gate 2B: filter query on 5,000,000 names <= 40 ms; no UI hitch while typing
/// (the measurable form is `type_ms` <= 100 ms from the last key to painted
/// results: 30 ms debounce + query + list fill + paint); the search result
/// list with 10,000 hits <= 35 MB RAM (`private_ws_mb`).
pub const PHASE2B: &[ScenarioDef] = &[
    ScenarioDef {
        name: "index-filter-5m",
        title: "Filtered search on 5,000,000 names: words with ext:, kind:, size:, before:, after: and from: filters, limit 50 hits (<= 40 ms)",
        set: "none",
        gates: &[
            Gate { metric: "filter_ms", limit: 40.0, min: Some(0.0), limit_pass_with_work: None, unit: "ms", label: "Phase 2B gate" },
            Gate { metric: "entries", limit: 5_000_000.0, min: Some(5_000_000.0), limit_pass_with_work: None, unit: "entries", label: "Phase 2B gate" },
            Gate { metric: "filter_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 2B gate" },
        ],
        run: run_index_filter_5m,
    },
    ScenarioDef {
        name: "search-ui",
        title: "Search box in the app: type-as-you-go results (<= 100 ms after the last key) and a 10,000-hit result list (<= 35 MB RAM)",
        set: "none",
        gates: &[
            Gate { metric: "type_ms", limit: 100.0, min: Some(0.0), limit_pass_with_work: None, unit: "ms", label: "Phase 2B gate" },
            Gate { metric: "private_ws_mb", limit: 35.0, min: Some(0.0), limit_pass_with_work: None, unit: "MB", label: "Phase 2B gate" },
            Gate { metric: "rows", limit: 10_000.0, min: Some(10_000.0), limit_pass_with_work: None, unit: "rows", label: "Phase 2B gate" },
            Gate { metric: "search_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 2B gate" },
        ],
        run: run_search_ui,
    },
];

pub fn run_app_2b(ctx: &Ctx, runs: u32, filter: &[String], print: bool) -> Result<Vec<Row>, String> {
    run_table(ctx, runs, filter, print, PHASE2B, "Phase 2B")
}

fn index_root() -> PathBuf {
    PathBuf::from("target").join("bench-index")
}

fn synth_name(i: usize) -> String {
    let word = WORDS[i % WORDS.len()];
    let ext = EXTS[(i * 5 + 1) % EXTS.len()];
    if ext.is_empty() {
        format!("{word}-{i:07}")
    } else {
        format!("{word}-{i:07}.{ext}")
    }
}

fn synth_fields(i: usize) -> (u32, u64, u64, u32) {
    let parent = 1 + (i % INDEX_FOLDERS) as u32;
    let size = ((i * 7919) % 9_000_000) as u64;
    let mtime = FILETIME_BASE + (i as u64) * 1000;
    let attrs = 0x20 | if i % 17 == 0 { 0x2 } else { 0 };
    (parent, size, mtime, attrs)
}

/// Build the 5,000,000-entry synthetic index once and reuse it.
fn ensure_index_5m() -> Result<PathBuf, String> {
    let dir = index_root();
    let path = dir.join("index-5m.cdix");
    if let Ok(idx) = NameIndex::open(&path) {
        if idx.stats().entry_count == INDEX_5M_ENTRIES as u64
            && idx.stats().folder_count == INDEX_FOLDERS as u64 + 1
        {
            return Ok(path);
        }
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let t0 = Instant::now();
    let mut b = IndexBuilder::new("D:\\", 0);
    for k in 0..INDEX_FOLDERS {
        b.add_folder(0, &format!("folder-{k:04}"));
    }
    for i in 0..INDEX_5M_ENTRIES {
        let (parent, size, mtime, attrs) = synth_fields(i);
        b.add_entry(&synth_name(i), parent, size, mtime, attrs);
    }
    let stats = b.write_to_path(&path)?;
    eprintln!(
        "  index-query-5m: built synthetic index: {} entries, {} names, {} folders, {:.1} MB in {:.1} s",
        stats.entry_count,
        stats.name_count,
        stats.folder_count,
        stats.bytes as f64 / MB,
        t0.elapsed().as_secs_f64()
    );
    Ok(path)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum QKind {
    Exact,
    Prefix,
    Substring,
}

struct Query {
    text: String,
    kind: QKind,
}

fn query_set() -> Vec<Query> {
    let mut qs = Vec::new();
    // 8 exact names across the index.
    for k in 0..8usize {
        let i = (k * 659_921 + 137) % INDEX_5M_ENTRIES;
        qs.push(Query { text: synth_name(i), kind: QKind::Exact });
    }
    // 8 prefixes: word + "-" + 3 digits.
    for k in 0..8usize {
        let i = (k * 509_231 + 91) % INDEX_5M_ENTRIES;
        let name = synth_name(i);
        let cut = name.find('-').unwrap() + 1 + 3;
        qs.push(Query { text: name[..cut].to_string(), kind: QKind::Prefix });
    }
    // 8 unique 7-digit substrings (the file index), plus one broad substring.
    for k in 0..8usize {
        let i = (k * 379_913 + 53) % INDEX_5M_ENTRIES;
        let name = synth_name(i);
        let dash = name.find('-').unwrap();
        qs.push(Query { text: name[dash + 1..dash + 8].to_string(), kind: QKind::Substring });
    }
    qs.push(Query { text: "000".to_string(), kind: QKind::Substring });
    qs
}

fn query_ok(q: &Query, hits: &[Hit<'_>]) -> bool {
    if hits.is_empty() {
        return false;
    }
    let needle = q.text.to_ascii_lowercase();
    match q.kind {
        QKind::Exact => {
            let h = &hits[0];
            if h.name.to_ascii_lowercase() != needle {
                return false;
            }
            let Some(dash) = h.name.find('-') else { return false };
            let Some(dot) = h.name.rfind('.') else { return false };
            let Ok(i) = h.name[dash + 1..dot].parse::<usize>() else { return false };
            if i >= INDEX_5M_ENTRIES {
                return false;
            }
            let (parent, size, mtime, attrs) = synth_fields(i);
            h.parent_id == parent && h.size == size && h.mtime == mtime && h.attrs == attrs
        }
        QKind::Prefix => hits.iter().all(|h| h.name.to_ascii_lowercase().starts_with(&needle)),
        QKind::Substring => hits.iter().all(|h| h.name.to_ascii_lowercase().contains(&needle)),
    }
}

fn run_index_query_5m(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let path = ensure_index_5m()?;
    let index = NameIndex::open(&path)?;
    let stats = index.stats();
    if stats.entry_count != INDEX_5M_ENTRIES as u64 {
        return Err(format!("index has {} entries, expected {INDEX_5M_ENTRIES}", stats.entry_count));
    }
    let queries = query_set();
    let mut times = Vec::with_capacity(queries.len());
    let mut ok = true;
    for q in &queries {
        let t0 = Instant::now();
        let hits = index.query(&q.text, QUERY_LIMIT);
        times.push(t0.elapsed().as_secs_f64() * 1000.0);
        if !query_ok(q, &hits) {
            ok = false;
        }
    }
    let query_ms = crate::csv::median(&times).ok_or("no query times")?;
    let query_max_ms = times.iter().cloned().fold(0.0f64, f64::max);

    // Search-as-you-type: 8 keys, 30 ms debounce before each query; the
    // measured time is key to results (debounce + query).
    let typed = ["rep", "repo", "repor", "report", "report-", "report-0", "report-00", "report-000"];
    let mut type_times = Vec::new();
    for prefix in typed {
        std::thread::sleep(Duration::from_millis(TYPE_DEBOUNCE_MS));
        let t0 = Instant::now();
        let hits = index.query(prefix, QUERY_LIMIT);
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        type_times.push(TYPE_DEBOUNCE_MS as f64 + ms);
        if hits.is_empty()
            || !hits
                .iter()
                .all(|h| h.name.to_ascii_lowercase().starts_with(prefix))
        {
            ok = false;
        }
    }
    let type_ms = type_times.iter().cloned().fold(0.0f64, f64::max);

    // Resident pages of the mapped index after all queries (QueryWorkingSetEx).
    let (ptr, len) = index.mapping();
    let resident = mapped_resident_bytes(ptr, len)?;
    // Index RAM = resident mapped pages + the in-memory block directory.
    let index_ram_mb = (resident + index.heap_bytes() as u64) as f64 / MB;

    add(rows, ctx, run, sc.name, "query_ms", "ms", query_ms, "median of 25 queries (8 exact, 8 prefix, 9 substring), limit 50 hits, over 5,000,000 names");
    add(rows, ctx, run, sc.name, "query_max_ms", "ms", query_max_ms, "slowest of the 25 queries");
    add(rows, ctx, run, sc.name, "type_ms", "ms", type_ms, "worst key-to-results time for 8 keys (30 ms debounce + query), limit 50 hits");
    add(rows, ctx, run, sc.name, "query_ok", "bool", if ok { 1.0 } else { 0.0 }, "1 = every query returned valid hits with the right fields and the typed prefixes matched");
    add(rows, ctx, run, sc.name, "entries", "entries", stats.entry_count as f64, "5,000,000 synthetic names in the index");
    add(rows, ctx, run, sc.name, "names", "names", stats.name_count as f64, "unique names in the dictionary");
    add(rows, ctx, run, sc.name, "folders", "folders", stats.folder_count as f64, "folders in the index (1,000 + root)");
    add(rows, ctx, run, sc.name, "index_mb", "MB", stats.bytes as f64 / MB, "size of the .cdix file on disk");
    add(rows, ctx, run, sc.name, "index_ram_mb", "MB", index_ram_mb, "resident pages of the mapped .cdix view after the queries (QueryWorkingSetEx) plus the in-memory block directory");
    add(rows, ctx, run, sc.name, "queries", "queries", queries.len() as f64, "queries in the median");
    Ok(())
}

/// Verify a built `.cdix`: entry and folder counts, and each sample file
/// found by name with the right parent path, size, last-write time and
/// attributes compared with the file on disk. Returns (stats, ok, detail).
fn check_built_index(
    path: &Path,
    folder: &Path,
    expected_entries: u64,
    expected_folders: u64,
    samples: &[String],
) -> Result<(coredir_index::IndexStats, bool, String), String> {
    let index = NameIndex::open(path)?;
    let stats = index.stats();
    let mut ok = stats.entry_count == expected_entries && stats.folder_count == expected_folders;
    let mut good = 0usize;
    let mut problems: Vec<String> = Vec::new();
    for sample_rel in samples {
        let sample_name = sample_rel.rsplit('\\').next().unwrap_or(sample_rel);
        let hits = index.query(sample_name, 5);
        match hits.iter().find(|h| h.name == sample_name) {
            Some(h) => {
                let parent_ok = index
                    .hit_path(h)
                    .map(|p| p.to_ascii_lowercase().ends_with(&sample_rel.to_ascii_lowercase()))
                    .unwrap_or(false);
                let (size_ok, mtime_ok, attrs_ok) = match std::fs::metadata(folder.join(sample_rel)) {
                    Ok(md) => {
                        use std::os::windows::fs::MetadataExt;
                        (
                            h.size == md.len(),
                            h.mtime == md.last_write_time(),
                            h.attrs == md.file_attributes(),
                        )
                    }
                    Err(_) => (false, false, false),
                };
                if parent_ok && size_ok && mtime_ok && attrs_ok {
                    good += 1;
                } else {
                    problems.push(format!(
                        "{sample_rel}: path ok {parent_ok}, size ok {size_ok}, mtime ok {mtime_ok}, attrs ok {attrs_ok}"
                    ));
                }
            }
            None => problems.push(format!("{sample_rel}: not found")),
        }
    }
    if good != samples.len() {
        ok = false;
    }
    let detail = if problems.is_empty() {
        format!(
            "{good}/{} sample files match path, size, mtime and attributes on disk",
            samples.len()
        )
    } else {
        format!("samples {good}/{} ok; {}", samples.len(), problems.join("; "))
    };
    Ok((stats, ok, detail))
}

/// Four sample files of the flat 100,000-file folder, spread through the list.
fn samples_100k() -> Vec<String> {
    [0usize, 25_000, 50_000, 99_999]
        .iter()
        .map(|&i| crate::data::data_file_name(i))
        .collect()
}

/// Four sample files in four folders of the 1,000,000-file tree.
fn samples_1m() -> Vec<String> {
    [0usize, 250_000, 500_000, 999_000]
        .iter()
        .map(|&i| format!("folder-{:04}\\{}", i / 1000, crate::data::data_file_name(i)))
        .collect()
}

fn run_index_build_100k(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let folder = ctx.data.join(sc.set);
    if !folder.is_dir() {
        return Err(format!(
            "data set {} is missing; run `coredir-bench gen` first",
            folder.display()
        ));
    }
    let root_text = format!("{}\\", folder.to_string_lossy());
    let out = index_root().join("build-100k.cdix");
    let samples = samples_100k();
    let t0 = Instant::now();
    let mut b = IndexBuilder::new(&root_text, 0);
    let scan_stats = scan_into(
        &mut b,
        &folder,
        &ScanOptions::default(),
        &mut |n, p| {
            if n % 25_000 == 0 {
                eprintln!("  index-build-100k: scanned {n} files ({})", p.display());
            }
        },
    )?;
    let scan_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let t1 = Instant::now();
    let bstats = b.write_to_path(&out)?;
    let write_ms = t1.elapsed().as_secs_f64() * 1000.0;
    let build_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let (istats, check_ok, detail) = check_built_index(&out, &folder, 100_000, 1, &samples)?;
    let ok = scan_stats.files == 100_000
        && scan_stats.folders == 0
        && scan_stats.errors == 0
        && bstats.entry_count == 100_000
        && check_ok;
    add(rows, ctx, run, sc.name, "build_ms", "ms", build_ms, "scan + sort + write of the .cdix snapshot for the real 100,000-file folder (flat, one folder)");
    add(rows, ctx, run, sc.name, "scan_ms", "ms", scan_ms, "one FindFirstFileExW / FindNextFileW pass over 100,000 files into memory");
    add(rows, ctx, run, sc.name, "write_ms", "ms", write_ms, "dictionary sort, entries sort, trigram index and file write");
    add(rows, ctx, run, sc.name, "entries", "files", istats.entry_count as f64, "entries in the index");
    add(rows, ctx, run, sc.name, "files_scanned", "files", scan_stats.files as f64, "files found by the scan");
    add(rows, ctx, run, sc.name, "folders", "folders", scan_stats.folders as f64, "subfolders found by the scan");
    add(rows, ctx, run, sc.name, "scan_errors", "errors", scan_stats.errors as f64, "folders or entries the scan could not read");
    add(rows, ctx, run, sc.name, "index_mb", "MB", bstats.bytes as f64 / MB, "size of the .cdix file on disk");
    add(rows, ctx, run, sc.name, "build_ok", "bool", if ok { 1.0 } else { 0.0 }, &format!("1 = 100,000 entries, 1 folder (root), 0 scan errors, 4 sample files found by name with the right path, size, mtime and attributes ({detail})"));
    let _ = std::fs::remove_file(&out);
    Ok(())
}

/// Full scan of the real 1,000,000-file tree without admin (`scan_into`).
/// Runs only in a normal (not elevated) shell; an elevated shell skips it so
/// the row always means "measured without admin".
fn run_index_build_1m(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    if is_elevated() {
        eprintln!(
            "  index-build-1m: skipped: this is the no-admin build and the process has administrator rights; run it in a normal shell (no rows written)"
        );
        return Ok(());
    }
    let folder = ctx.data.join(sc.set);
    if !folder.is_dir() {
        return Err(format!(
            "data set {} is missing; run `coredir-bench gen` first",
            folder.display()
        ));
    }
    let root_text = format!("{}\\", folder.to_string_lossy());
    let out = index_root().join("build-1m.cdix");
    let samples = samples_1m();
    let t0 = Instant::now();
    let mut b = IndexBuilder::new(&root_text, 0);
    let scan_stats = scan_into(&mut b, &folder, &ScanOptions::default(), &mut |n, p| {
        if n % 100_000 == 0 {
            eprintln!("  index-build-1m: scanned {n} files ({})", p.display());
        }
    })?;
    let scan_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let t1 = Instant::now();
    let bstats = b.write_to_path(&out)?;
    let write_ms = t1.elapsed().as_secs_f64() * 1000.0;
    let build_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let (istats, check_ok, detail) = check_built_index(&out, &folder, 1_000_000, 1_001, &samples)?;
    let ok = scan_stats.files == 1_000_000
        && scan_stats.folders == 1_000
        && scan_stats.errors == 0
        && bstats.entry_count == 1_000_000
        && check_ok;
    add(rows, ctx, run, sc.name, "build_ms", "ms", build_ms, "full build of the real 1,000,000-file tree (1,000 folders) without admin: scan + sort + trigram index + write");
    add(rows, ctx, run, sc.name, "scan_ms", "ms", scan_ms, "folder walk of 1,000,000 files into memory with FindFirstFileExW / FindNextFileW, no admin");
    add(rows, ctx, run, sc.name, "write_ms", "ms", write_ms, "dictionary sort, entries sort, trigram index and file write");
    add(rows, ctx, run, sc.name, "entries", "files", istats.entry_count as f64, "entries in the index");
    add(rows, ctx, run, sc.name, "files_scanned", "files", scan_stats.files as f64, "files found by the scan");
    add(rows, ctx, run, sc.name, "folders", "folders", scan_stats.folders as f64, "subfolders found by the scan (1,000 folders of 1,000 files)");
    add(rows, ctx, run, sc.name, "scan_errors", "errors", scan_stats.errors as f64, "folders or entries the scan could not read");
    add(rows, ctx, run, sc.name, "index_mb", "MB", bstats.bytes as f64 / MB, "size of the .cdix file on disk");
    add(rows, ctx, run, sc.name, "elevated", "bool", if is_elevated() { 1.0 } else { 0.0 }, "0 = the build ran in a normal (not elevated) process");
    add(rows, ctx, run, sc.name, "build_ok", "bool", if ok { 1.0 } else { 0.0 }, &format!("1 = 1,000,000 entries, 1,001 folders (with root), 0 scan errors, 4 sample files in 4 folders found by name with the right path, size, mtime and attributes ({detail})"));
    let _ = std::fs::remove_file(&out);
    Ok(())
}

/// Admin fast build from the NTFS MFT (`scan_mft_into`). Runs only in an
/// elevated shell; a normal shell skips it (no rows written).
fn run_index_build_1m_admin(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    if !is_elevated() {
        eprintln!(
            "  index-build-1m-admin: skipped: the MFT fast build needs administrator rights; run this scenario from an elevated shell (no rows written)"
        );
        return Ok(());
    }
    let folder = ctx.data.join(sc.set);
    if !folder.is_dir() {
        return Err(format!(
            "data set {} is missing; run `coredir-bench gen` first",
            folder.display()
        ));
    }
    let root_text = format!("{}\\", folder.to_string_lossy());
    let out = index_root().join("build-1m-admin.cdix");
    let samples = samples_1m();
    let t0 = Instant::now();
    let mut b = IndexBuilder::new(&root_text, 0);
    let (scan_stats, mft) = scan_mft_into(&mut b, &folder, &ScanOptions::default(), &mut |n, p| {
        if n % 100_000 == 0 {
            eprintln!("  index-build-1m-admin: added {n} files ({})", p.display());
        }
    })?;
    let mft_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let t1 = Instant::now();
    let bstats = b.write_to_path(&out)?;
    let write_ms = t1.elapsed().as_secs_f64() * 1000.0;
    let build_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let (istats, check_ok, detail) = check_built_index(&out, &folder, 1_000_000, 1_001, &samples)?;
    let errors = scan_stats.errors + mft.errors;
    let ok = scan_stats.files == 1_000_000
        && scan_stats.folders == 1_000
        && errors == 0
        && bstats.entry_count == 1_000_000
        && check_ok;
    add(rows, ctx, run, sc.name, "build_ms", "ms", build_ms, "full admin fast build of the 1,000,000-file tree: read the NTFS MFT + add the subtree + sort + trigram index + write");
    add(rows, ctx, run, sc.name, "mft_ms", "ms", mft_ms, "read the volume MFT directly and add the 1,000,000-file subtree to the builder");
    add(rows, ctx, run, sc.name, "write_ms", "ms", write_ms, "dictionary sort, entries sort, trigram index and file write");
    add(rows, ctx, run, sc.name, "mft_records", "records", mft.records as f64, "MFT records read on the volume (all records, in use or not)");
    add(rows, ctx, run, sc.name, "mft_in_use", "records", mft.in_use as f64, "in-use base records with a name on the volume");
    add(rows, ctx, run, sc.name, "mft_mb", "MB", mft.bytes as f64 / MB, "bytes of the MFT data stream read");
    add(rows, ctx, run, sc.name, "entries", "files", istats.entry_count as f64, "entries in the index");
    add(rows, ctx, run, sc.name, "files_scanned", "files", scan_stats.files as f64, "files in the subtree added from the MFT");
    add(rows, ctx, run, sc.name, "folders", "folders", scan_stats.folders as f64, "subfolders in the subtree added from the MFT");
    add(rows, ctx, run, sc.name, "scan_errors", "errors", errors as f64, "subtree or MFT records the build could not parse");
    add(rows, ctx, run, sc.name, "index_mb", "MB", bstats.bytes as f64 / MB, "size of the .cdix file on disk");
    add(rows, ctx, run, sc.name, "elevated", "bool", if is_elevated() { 1.0 } else { 0.0 }, "1 = the build ran with administrator rights (needed to open the volume MFT)");
    add(rows, ctx, run, sc.name, "build_ok", "bool", if ok { 1.0 } else { 0.0 }, &format!("1 = 1,000,000 entries, 1,001 folders (with root), 0 errors, 4 sample files in 4 folders found by name with the right path, size, mtime and attributes ({detail})"));
    let _ = std::fs::remove_file(&out);
    Ok(())
}

/// Remove files left behind by an earlier interrupted live run (only the
/// `live-new-*`, `live-gone-*` and `live-caught-*` names this scenario creates).
fn cleanup_live_files(folder: &Path) {
    let is_live_name = |name: &str| {
        name.starts_with("live-new-") || name.starts_with("live-gone-") || name.starts_with("live-caught-")
    };
    let mut dirs: Vec<PathBuf> = vec![folder.to_path_buf()];
    if let Ok(rd) = std::fs::read_dir(folder) {
        for e in rd.flatten() {
            if e.path().is_dir() {
                dirs.push(e.path());
            } else if is_live_name(&e.file_name().to_string_lossy()) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    for d in dirs {
        if let Ok(rd) = std::fs::read_dir(&d) {
            for e in rd.flatten() {
                if e.path().is_file() && is_live_name(&e.file_name().to_string_lossy()) {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
    }
}

/// Live updates (`data/live`: 200 files in 4 folders). Build a base snapshot,
/// start the `ReadDirectoryChangesW` watch, save 5 new files one at a time and
/// poll a query until each is found (`find_ms` = worst; the poll requires the
/// right path, size, mtime and attributes, so a half-written file does not
/// count). Then stop the watch, delete one watched file and create 3 files in
/// `folder-0002` while nothing is watching, run the USN journal catch-up, and
/// check the files are found, the deleted file is hidden and a fresh
/// `LiveIndex::open` (base + delta on disk) sees the same state. Needs no
/// admin; the volume needs an active USN journal for the catch-up step.
fn run_index_live(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    use std::os::windows::fs::MetadataExt;
    if is_elevated() {
        println!(
            "  index-live: skipped: this scenario must run in a normal shell (no rows written)"
        );
        return Ok(());
    }
    let folder = ctx.data.join(sc.set);
    if !folder.is_dir() {
        return Err(format!(
            "data set {} is missing; run `coredir-bench gen` first",
            folder.display()
        ));
    }
    let root = index_root();
    std::fs::create_dir_all(&root).map_err(|e| format!("create {}: {e}", root.display()))?;
    let out = root.join("live.cdix");
    let delta_path = out.with_extension("delta");
    let _ = std::fs::remove_file(&out);
    let _ = std::fs::remove_file(&delta_path);
    cleanup_live_files(&folder);

    // Base snapshot of data/live.
    let root_text = format!("{}\\", folder.to_string_lossy());
    let gen = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(1);
    let t_build = Instant::now();
    let mut b = IndexBuilder::new(&root_text, 0);
    b.set_generation(gen);
    let scan = scan_into(&mut b, &folder, &ScanOptions::default(), &mut |_, _| {})?;
    let bstats = b.write_to_path(&out)?;
    let base_ms = t_build.elapsed().as_secs_f64() * 1000.0;
    if scan.files != 200
        || scan.folders != 4
        || scan.errors != 0
        || bstats.entry_count != 200
        || bstats.folder_count != 5
    {
        cleanup_live_files(&folder);
        return Err(format!(
            "data/live snapshot has {} files, {} folders (scan {} files, {} folders, {} errors); expected 200 files in 4 folders",
            bstats.entry_count, bstats.folder_count, scan.files, scan.folders, scan.errors
        ));
    }

    let live = Arc::new(Mutex::new(LiveIndex::open(&out)?));
    // The snapshot is current now: catch-up starts at the journal head.
    let info = usn_journal_info(&folder)?;
    live.lock()
        .map_err(|_| "live index lock poisoned".to_string())?
        .set_usn_cursor(info.journal_id, info.next_usn)?;
    let watcher = DirWatcher::start(&folder, live.clone())?;

    let pid = std::process::id();
    let payload = b"live update";
    let mut times: Vec<f64> = Vec::new();
    let mut live_ok = true;
    let mut created: Vec<PathBuf> = Vec::new();

    for i in 0..5 {
        let name = format!("live-new-{pid}-{run}-{i}.txt");
        let path = folder.join(&name);
        std::fs::write(&path, payload).map_err(|e| format!("write {}: {e}", path.display()))?;
        created.push(path.clone());
        let md = std::fs::metadata(&path).map_err(|e| format!("stat {}: {e}", path.display()))?;
        let (size, mtime, attrs) = (md.len(), md.last_write_time(), md.file_attributes());
        let t0 = Instant::now();
        let mut found = false;
        loop {
            {
                let g = live.lock().map_err(|_| "live index lock poisoned".to_string())?;
                if g.query(&name, 5)
                    .iter()
                    .any(|h| {
                        h.name == name
                            && h.rel_path == name
                            && h.size == size
                            && h.mtime == mtime
                            && h.attrs == attrs
                    })
                {
                    found = true;
                }
            }
            if found || t0.elapsed() >= Duration::from_millis(2000) {
                break;
            }
            std::thread::yield_now();
        }
        times.push(t0.elapsed().as_secs_f64() * 1000.0);
        if !found {
            live_ok = false;
        }
    }

    // One more watched file; it is deleted later while the watch is off.
    let gone_name = format!("live-gone-{pid}-{run}.txt");
    let gone_path = folder.join(&gone_name);
    std::fs::write(&gone_path, payload).map_err(|e| format!("write {}: {e}", gone_path.display()))?;
    created.push(gone_path.clone());
    let t_gone = Instant::now();
    loop {
        let seen = {
            let g = live.lock().map_err(|_| "live index lock poisoned".to_string())?;
            g.query(&gone_name, 5)
                .iter()
                .any(|h| h.name == gone_name && h.rel_path == gone_name)
        };
        if seen || t_gone.elapsed() >= Duration::from_millis(2000) {
            break;
        }
        std::thread::yield_now();
    }

    watcher.stop();
    // The watch is off: start the catch-up window at the current journal head.
    let info2 = usn_journal_info(&folder)?;
    live.lock()
        .map_err(|_| "live index lock poisoned".to_string())?
        .set_usn_cursor(info2.journal_id, info2.next_usn)?;
    std::fs::remove_file(&gone_path).map_err(|e| format!("remove {}: {e}", gone_path.display()))?;
    let caught_dir = folder.join("folder-0002");
    let mut caught_meta: Vec<(String, u64, u64, u32)> = Vec::new();
    for i in 0..3 {
        let name = format!("live-caught-{pid}-{run}-{i}.txt");
        let path = caught_dir.join(&name);
        std::fs::write(&path, payload).map_err(|e| format!("write {}: {e}", path.display()))?;
        created.push(path.clone());
        let md = std::fs::metadata(&path).map_err(|e| format!("stat {}: {e}", path.display()))?;
        caught_meta.push((name, md.len(), md.last_write_time(), md.file_attributes()));
    }
    let t_catch = Instant::now();
    let usn = {
        let mut g = live.lock().map_err(|_| "live index lock poisoned".to_string())?;
        catch_up_usn(&mut g, &folder)?
    };
    let catchup_ms = t_catch.elapsed().as_secs_f64() * 1000.0;

    let mut caught_found = 0usize;
    let gone_hidden;
    let (delta_records, delta_errors, needs_rebuild);
    {
        let g = live.lock().map_err(|_| "live index lock poisoned".to_string())?;
        for (name, size, mtime, attrs) in &caught_meta {
            let rel = format!("folder-0002\\{name}");
            if g.query(name, 5)
                .iter()
                .any(|h| {
                    h.name == *name
                        && h.rel_path == rel
                        && h.size == *size
                        && h.mtime == *mtime
                        && h.attrs == *attrs
                })
            {
                caught_found += 1;
            }
        }
        gone_hidden = g.query(&gone_name, 5).iter().all(|h| h.name != gone_name);
        let st = g.stats();
        delta_records = st.delta_records;
        delta_errors = st.delta_errors;
        needs_rebuild = st.needs_rebuild;
    }
    let caught_up = usn.records > 0
        && caught_found == caught_meta.len()
        && gone_hidden
        && delta_errors == 0
        && !needs_rebuild
        && !usn.rebuild_needed;

    // Reopen base + delta: the change must survive a restart.
    drop(live);
    let reload_ok = match LiveIndex::open(&out) {
        Ok(g) => {
            let all_found = caught_meta.iter().all(|(name, size, mtime, attrs)| {
                let rel = format!("folder-0002\\{name}");
                g.query(name, 5)
                    .iter()
                    .any(|h| {
                        h.name == *name
                            && h.rel_path == rel
                            && h.size == *size
                            && h.mtime == *mtime
                            && h.attrs == *attrs
                    })
            });
            let gone_gone = g.query(&gone_name, 5).iter().all(|h| h.name != gone_name);
            all_found && gone_gone
        }
        Err(_) => false,
    };

    for p in &created {
        let _ = std::fs::remove_file(p);
    }
    let _ = std::fs::remove_file(&out);
    let _ = std::fs::remove_file(&delta_path);

    let find_ms = times.iter().cloned().fold(0.0f64, f64::max);
    let find_median_ms = crate::csv::median(&times).unwrap_or(-1.0);
    let ok_all = live_ok && delta_errors == 0;
    add(rows, ctx, run, sc.name, "find_ms", "ms", find_ms, "worst save-to-query-hit time for 5 new files saved one at a time while the ReadDirectoryChangesW watch runs (query polled in a yield loop, 2 s limit per file, right path/size/mtime/attributes required; needs no admin)");
    add(rows, ctx, run, sc.name, "find_median_ms", "ms", find_median_ms, "median of the 5 save-to-query-hit times");
    add(rows, ctx, run, sc.name, "live_ok", "bool", if ok_all { 1.0 } else { 0.0 }, "1 = all 5 new files found by query with the right path, size, mtime and attributes, and 0 delta write errors");
    add(rows, ctx, run, sc.name, "catchup_ms", "ms", catchup_ms, "USN journal catch-up: read the journal from the saved USN and re-read the changed folders");
    add(rows, ctx, run, sc.name, "usn_records", "records", usn.records as f64, "USN journal records read in the catch-up window (unprivileged read without names; parent folders resolved with OpenFileById)");
    add(rows, ctx, run, sc.name, "usn_dirs", "folders", usn.dirs as f64, "distinct parent folders inside data/live named by the USN records");
    add(rows, ctx, run, sc.name, "usn_dirs_refreshed", "folders", usn.dirs_refreshed as f64, "changed parent folders re-read from disk and applied to the delta");
    add(rows, ctx, run, sc.name, "usn_unresolved", "folders", usn.unresolved as f64, "parent folders whose FRN could not be resolved with OpenFileById (deleted or inaccessible; records outside data/live are ignored)");
    add(rows, ctx, run, sc.name, "caught_up", "bool", if caught_up { 1.0 } else { 0.0 }, "1 = 3 files created and 1 file deleted while the watch was off were found/hidden after the USN catch-up, with no delta errors and no rebuild request");
    add(rows, ctx, run, sc.name, "reload_ok", "bool", if reload_ok { 1.0 } else { 0.0 }, "1 = reopening the base snapshot + delta file still finds the caught-up files and hides the deleted one");
    add(rows, ctx, run, sc.name, "delta_records", "records", delta_records as f64, "records in the delta file after the run (before cleanup)");
    add(rows, ctx, run, sc.name, "entries", "files", bstats.entry_count as f64, "files in the base snapshot of data/live (200 files in 4 folders)");
    add(rows, ctx, run, sc.name, "base_ms", "ms", base_ms, "scan + write of the base snapshot of data/live (200 files, 4 folders)");
    add(rows, ctx, run, sc.name, "elevated", "bool", if is_elevated() { 1.0 } else { 0.0 }, "0 = the live-update run used no administrator rights");
    Ok(())
}

/// Resident bytes of the mapped view: every 4 KB page queried with
/// QueryWorkingSetEx; the Valid bit (bit 0) means the page is in the process
/// working set.
fn mapped_resident_bytes(ptr: *const u8, len: usize) -> Result<u64, String> {
    use windows::Win32::System::ProcessStatus::{QueryWorkingSetEx, PSAPI_WORKING_SET_EX_INFORMATION};
    use windows::Win32::System::Threading::GetCurrentProcess;
    const PAGE: usize = 4096;
    let base = ptr as usize;
    let pages = len.div_ceil(PAGE);
    if pages == 0 {
        return Ok(0);
    }
    let chunk = 4096usize;
    let mut buf = vec![PSAPI_WORKING_SET_EX_INFORMATION::default(); chunk.min(pages)];
    let mut resident = 0u64;
    let mut done = 0usize;
    while done < pages {
        let n = (pages - done).min(buf.len());
        for (i, slot) in buf.iter_mut().take(n).enumerate() {
            slot.VirtualAddress = (base + (done + i) * PAGE) as *mut core::ffi::c_void;
        }
        let cb = (n * std::mem::size_of::<PSAPI_WORKING_SET_EX_INFORMATION>()) as u32;
        unsafe {
            QueryWorkingSetEx(
                GetCurrentProcess(),
                buf.as_mut_ptr() as *mut core::ffi::c_void,
                cb,
            )
            .map_err(|e| format!("QueryWorkingSetEx: {e}"))?;
        }
        for slot in buf.iter().take(n) {
            let flags = unsafe { slot.VirtualAttributes.Flags };
            if flags & 1 != 0 {
                resident += PAGE as u64;
            }
        }
        done += n;
    }
    Ok(resident)
}

// ------------------------------------------------------------ Phase 2B ---

/// Filtered queries over the synthetic 5,000,000-name index. Every name has
/// the form `word-NNNNNNN[.ext]` (word and extension depend on the file index
/// modulo 16), lives in `folder-NNNN` (parent 1 + index % 1000), has size
/// (index * 7919) % 9,000,000 and a last-write time right after 2020-01-01.
/// Each query combines words with filters and must return hits that satisfy
/// every filter.
fn filter_set() -> Vec<&'static str> {
    vec![
        "report ext:png",
        "report 000 ext:png",
        "meeting ext:pdf size:>4mb",
        "notes kind:image",
        "invoice kind:video size:<8mb",
        "kind:document ext:txt size:<1mb",
        "report from:0001 ext:png",
        "review kind:document after:2020-01-01 size:<8mb",
        "plan kind:archive before:2020-01-02 size:>1mb",
        "annual kind:document 000 before:2020-01-02",
        "kind:image 000 size:>8mb",
        "meeting ext:pdf from:0003",
    ]
}

/// Independent check of one hit against the query text: words in the name,
/// `ext:` / `kind:` on the extension, `size:` on the size, `before:` /
/// `after:` on the modified time and `from:` on the parent folder path. This
/// does not call the index's own matcher.
fn filter_hit_ok(text: &str, h: &Hit<'_>, folder: &str) -> bool {
    let lname = h.name.to_ascii_lowercase();
    let lext = match lname.rsplit_once('.') {
        Some((stem, e)) if !stem.is_empty() && !e.is_empty() => e,
        _ => "",
    };
    let lfolder = folder.to_ascii_lowercase();
    const IMAGE: &[&str] = &["jpg", "jpeg", "png", "gif", "bmp", "webp", "avif", "tif", "tiff", "heic", "heif", "svg", "ico"];
    const VIDEO: &[&str] = &["mp4", "mkv", "avi", "mov", "wmv", "flv", "webm", "m4v", "mpg", "mpeg", "3gp"];
    const DOCUMENT: &[&str] = &["pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "txt", "md", "rtf", "odt", "ods", "odp", "csv"];
    const ARCHIVE: &[&str] = &["zip", "7z", "rar", "tar", "gz", "bz2", "xz", "iso", "cab"];
    let mut words: Vec<String> = Vec::new();
    for tok in text.split_whitespace() {
        let low = tok.to_ascii_lowercase();
        let (key, val) = match low.split_once(':') {
            Some((k, v)) => (k, v),
            None => {
                words.push(low.clone());
                continue;
            }
        };
        match key {
            "ext" => {
                if !val.split(',').any(|e| e.trim_start_matches('.') == lext) {
                    return false;
                }
            }
            "kind" => {
                let ok = val.split(',').any(|k| match k {
                    "image" => IMAGE.contains(&lext),
                    "video" => VIDEO.contains(&lext),
                    "document" => DOCUMENT.contains(&lext),
                    "archive" => ARCHIVE.contains(&lext),
                    _ => false,
                });
                if !ok {
                    return false;
                }
            }
            "size" => {
                let (op, rest) = if let Some(r) = val.strip_prefix(">=") {
                    (">=", r)
                } else if let Some(r) = val.strip_prefix("<=") {
                    ("<=", r)
                } else if let Some(r) = val.strip_prefix('>') {
                    (">", r)
                } else if let Some(r) = val.strip_prefix('<') {
                    ("<", r)
                } else {
                    ("=", val)
                };
                let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
                let num: u64 = rest[..end].parse().unwrap_or(0);
                let mult: u64 = match &rest[end..] {
                    "" | "b" => 1,
                    "k" | "kb" => 1024,
                    "m" | "mb" => 1024 * 1024,
                    "g" | "gb" => 1 << 30,
                    "t" | "tb" => 1u64 << 40,
                    _ => 1,
                };
                let want = num.saturating_mul(mult);
                let ok = match op {
                    ">" => h.size > want,
                    ">=" => h.size >= want,
                    "<" => h.size < want,
                    "<=" => h.size <= want,
                    _ => h.size == want,
                };
                if !ok {
                    return false;
                }
            }
            "before" | "after" => {
                let parts: Vec<&str> = val.split('-').collect();
                let ticks = match (parts.len(), parts.first().and_then(|p| p.parse::<i64>().ok()), parts.get(1).and_then(|p| p.parse::<i64>().ok()), parts.get(2).and_then(|p| p.parse::<i64>().ok())) {
                    (3, Some(y), Some(m), Some(d)) => date_ticks(y, m, d),
                    _ => None,
                };
                let Some(ticks) = ticks else { return false };
                let ok = if key == "before" { h.mtime < ticks } else { h.mtime >= ticks };
                if !ok {
                    return false;
                }
            }
            "from" => {
                if !lfolder.contains(val) {
                    return false;
                }
            }
            _ => words.push(low.clone()),
        }
    }
    words.iter().all(|w| lname.contains(w.as_str()))
}

/// Independent expected hit count for a filter query over the synthetic
/// 5,000,000-entry data set, computed from the synthetic formulas (word and
/// extension by index % 16, folder by index % 1000, size and time by index)
/// without the index or the library parser. Checks that a query does not miss
/// hits: the hits returned must number min(limit, expected).
fn oracle_count(text: &str) -> u64 {
    const IMAGE: &[&str] = &["jpg", "jpeg", "png", "gif", "bmp", "webp", "avif", "tif", "tiff", "heic", "heif", "svg", "ico"];
    const VIDEO: &[&str] = &["mp4", "mkv", "avi", "mov", "wmv", "flv", "webm", "m4v", "mpg", "mpeg", "3gp"];
    const DOCUMENT: &[&str] = &["pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "txt", "md", "rtf", "odt", "ods", "odp", "csv"];
    const ARCHIVE: &[&str] = &["zip", "7z", "rar", "tar", "gz", "bz2", "xz", "iso", "cab"];
    let mut words: Vec<String> = Vec::new();
    let mut exts: Vec<String> = Vec::new();
    let mut kinds: Vec<String> = Vec::new();
    let mut size: Option<(String, u64)> = None;
    let mut before: Option<u64> = None;
    let mut after: Option<u64> = None;
    let mut from: Vec<String> = Vec::new();
    for tok in text.split_whitespace() {
        let low = tok.to_ascii_lowercase();
        let (key, val) = match low.split_once(':') {
            Some((k, v)) => (k, v),
            None => {
                words.push(low);
                continue;
            }
        };
        match key {
            "ext" => {
                for e in val.split(',') {
                    exts.push(e.trim().trim_start_matches('.').to_string());
                }
            }
            "kind" => {
                for k in val.split(',') {
                    kinds.push(k.trim().to_string());
                }
            }
            "size" => {
                let (op, rest) = if let Some(r) = val.strip_prefix(">=") {
                    (">=".to_string(), r)
                } else if let Some(r) = val.strip_prefix("<=") {
                    ("<=".to_string(), r)
                } else if let Some(r) = val.strip_prefix('>') {
                    (">".to_string(), r)
                } else if let Some(r) = val.strip_prefix('<') {
                    ("<".to_string(), r)
                } else {
                    ("=".to_string(), val.strip_prefix('=').unwrap_or(val))
                };
                let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
                let n: u64 = rest[..end].parse().unwrap_or(0);
                let mult: u64 = match &rest[end..] {
                    "" | "b" => 1,
                    "k" | "kb" => 1024,
                    "m" | "mb" => 1024 * 1024,
                    "g" | "gb" => 1 << 30,
                    "t" | "tb" => 1u64 << 40,
                    _ => 1,
                };
                size = Some((op, n * mult));
            }
            "before" | "after" => {
                let p: Vec<&str> = val.split('-').collect();
                let t = match (
                    p.len(),
                    p.first().and_then(|x| x.parse::<i64>().ok()),
                    p.get(1).and_then(|x| x.parse::<i64>().ok()),
                    p.get(2).and_then(|x| x.parse::<i64>().ok()),
                ) {
                    (3, Some(y), Some(m), Some(d)) => date_ticks(y, m, d).unwrap_or(0),
                    _ => 0,
                };
                if key == "before" {
                    before = Some(t);
                } else {
                    after = Some(t);
                }
            }
            "from" => from.push(val.to_string()),
            _ => words.push(low),
        }
    }
    let kind_exts: Vec<&str> = kinds
        .iter()
        .flat_map(|k| match k.as_str() {
            "image" | "images" | "photo" | "photos" => IMAGE,
            "video" | "videos" => VIDEO,
            "document" | "documents" | "doc" | "docs" => DOCUMENT,
            "archive" | "archives" => ARCHIVE,
            _ => &[] as &[&str],
        })
        .copied()
        .collect();
    // Folder k is "D:\\folder-{k:04}"; every from: fragment must occur.
    let mut folder_ok = [true; INDEX_FOLDERS];
    for (k, ok) in folder_ok.iter_mut().enumerate() {
        let f = format!("folder-{k:04}");
        *ok = from.iter().all(|frag| f.contains(frag.as_str()));
    }
    // Word and extension rules for each index residue modulo 16.
    let mut res_ok = [true; 16];
    for (r, ok) in res_ok.iter_mut().enumerate() {
        let w = WORDS[r];
        let e = EXTS[(r * 5 + 1) % 16];
        let mut good = true;
        for t in &words {
            if t.bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            if !w.contains(t.as_str()) {
                good = false;
                break;
            }
        }
        if good && !exts.is_empty() && !exts.iter().any(|x| x == e) {
            good = false;
        }
        if good && !kind_exts.is_empty() && !kind_exts.contains(&e) {
            good = false;
        }
        *ok = good;
    }
    let digit_words: Vec<&[u8]> = words
        .iter()
        .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()))
        .map(|t| t.as_bytes())
        .collect();
    let mut n = 0u64;
    let mut d = [b'0'; 7];
    for i in 0..INDEX_5M_ENTRIES {
        if !res_ok[i & 15] || !folder_ok[i % INDEX_FOLDERS] {
            continue;
        }
        if !digit_words.is_empty() {
            let mut x = i as u32;
            for k in (0..7).rev() {
                d[k] = b'0' + (x % 10) as u8;
                x /= 10;
            }
            let mut all = true;
            for w in &digit_words {
                if w.len() > 7 || !(0..=7 - w.len()).any(|s| &d[s..s + w.len()] == *w) {
                    all = false;
                    break;
                }
            }
            if !all {
                continue;
            }
        }
        if let Some((op, want)) = &size {
            let sz = ((i as u64) * 7919) % 9_000_000;
            let ok = match op.as_str() {
                ">" => sz > *want,
                ">=" => sz >= *want,
                "<" => sz < *want,
                "<=" => sz <= *want,
                _ => sz == *want,
            };
            if !ok {
                continue;
            }
        }
        let mtime = FILETIME_BASE + (i as u64) * 1000;
        if let Some(b) = before {
            if mtime >= b {
                continue;
            }
        }
        if let Some(a) = after {
            if mtime < a {
                continue;
            }
        }
        n += 1;
    }
    n
}

fn run_index_filter_5m(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let path = ensure_index_5m()?;
    let index = NameIndex::open(&path)?;
    let stats = index.stats();
    if stats.entry_count != INDEX_5M_ENTRIES as u64 {
        return Err(format!("index has {} entries, expected {INDEX_5M_ENTRIES}", stats.entry_count));
    }
    let queries = filter_set();
    static ORACLE: std::sync::OnceLock<Vec<u64>> = std::sync::OnceLock::new();
    let expected = ORACLE.get_or_init(|| queries.iter().map(|q| oracle_count(q)).collect());
    let mut times: Vec<f64> = Vec::with_capacity(queries.len());
    let mut ok = true;
    let mut detail = String::new();
    for (qi, text) in queries.iter().enumerate() {
        let t0 = Instant::now();
        let hits = match index.search(text, FILTER_QUERY_LIMIT) {
            Ok(h) => h,
            Err(e) => {
                ok = false;
                detail.push_str(&format!("{text}: error {e}; "));
                continue;
            }
        };
        times.push(t0.elapsed().as_secs_f64() * 1000.0);
        let want = (expected[qi] as usize).min(FILTER_QUERY_LIMIT);
        if want == 0 {
            ok = false;
            detail.push_str(&format!("{text}: oracle expects no hits; "));
        }
        if hits.len() != want {
            ok = false;
            detail.push_str(&format!("{text}: {} hits, expected {want}; ", hits.len()));
        }
        for h in &hits {
            let Some(full) = index.hit_path(h) else {
                ok = false;
                detail.push_str(&format!("{text}: no path; "));
                break;
            };
            let folder = match full.rfind('\\') {
                Some(i) => &full[..i],
                None => "",
            };
            if !filter_hit_ok(text, h, folder) {
                ok = false;
                detail.push_str(&format!("{text}: bad hit {}; ", h.name));
                break;
            }
        }
    }
    // Date bounds: `before:` is exclusive, `after:` is inclusive. All mtimes
    // of the synthetic index are after 2020-01-01, so these match nothing.
    let none_before = match index.search("report before:2020-01-01", FILTER_QUERY_LIMIT) {
        Ok(h) => h.is_empty(),
        Err(_) => false,
    };
    let none_after = match index.search("report after:2021-01-01", FILTER_QUERY_LIMIT) {
        Ok(h) => h.is_empty(),
        Err(_) => false,
    };
    if !none_before || !none_after {
        ok = false;
        detail.push_str("date bound matched entries outside the range; ");
    }
    // A bad filter value is an error, not a different query.
    let err_ok = index.search("size:huge", FILTER_QUERY_LIMIT).is_err() && index.search("kind:music", FILTER_QUERY_LIMIT).is_err();
    if !err_ok {
        ok = false;
        detail.push_str("bad filter values were not rejected; ");
    }
    let filter_ms = crate::csv::median(&times).ok_or("no filter times")?;
    let filter_max_ms = times.iter().cloned().fold(0.0f64, f64::max);
    let detail = if detail.is_empty() {
        "every hit satisfies the words and all filters, each query returned min(50, expected) hits (independent count from the synthetic formulas), date bounds and bad values checked".into()
    } else {
        detail
    };
    add(rows, ctx, run, sc.name, "filter_ms", "ms", filter_ms, "median of 12 filtered queries (words with ext:/kind:/size:/before:/after:/from:), limit 50 hits, over 5,000,000 names");
    add(rows, ctx, run, sc.name, "filter_max_ms", "ms", filter_max_ms, "slowest of the 12 filtered queries");
    add(rows, ctx, run, sc.name, "filter_ok", "bool", if ok { 1.0 } else { 0.0 }, &format!("1 = every query returned hits that satisfy the words and every filter and numbered min(50, expected) from an independent count ({detail})"));
    add(rows, ctx, run, sc.name, "entries", "entries", stats.entry_count as f64, "5,000,000 synthetic names in the index");
    add(rows, ctx, run, sc.name, "queries", "queries", queries.len() as f64, "filtered queries in the median");
    Ok(())
}

/// Search box in the app (`coredir.exe --stdio`), with `COREDIR_INDEX_FILE`
/// pointing at the cached 5,000,000-name index and an isolated local folder:
/// 5 typed queries (character input, 30 ms debounce, query, list fill, paint;
/// `type_ms` = worst time from the last key to painted results), a query with
/// 10,000 hits (`rows` = 10,000, `private_ws_mb` sampled from outside after
/// the list is shown), a bad filter value (shown as an error), and the local
/// history / pin / clear-history helper commands.
fn run_search_ui(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let path = ensure_index_5m()?;
    let abs = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
    let index_file = abs.to_string_lossy().to_string();
    let local = index_root().join("search-ui-local");
    let _ = std::fs::remove_dir_all(&local);
    std::fs::create_dir_all(&local).map_err(|e| format!("create {}: {e}", local.display()))?;
    let local_s = local.to_string_lossy().to_string();
    let delta = abs.with_extension("delta");
    let _ = std::fs::remove_file(&delta);
    let mut sess = HelperSession::start_env(
        ctx.app,
        "search-ui",
        &[("COREDIR_INDEX_FILE", index_file.as_str()), ("COREDIR_LOCAL_DIR", local_s.as_str())],
    )?;
    let pid = sess.pid();
    let mut ok = true;
    let mut detail = String::new();
    let mut type_times: Vec<f64> = Vec::new();
    let mut query_times: Vec<f64> = Vec::new();
    let typed = [
        "rep",
        "report ext:png 000",
        "meeting ext:pdf size:>4mb",
        "kind:image 000 size:>8mb",
        "report from:0001 ext:png",
    ];
    for t in typed {
        let (v, _wall) = sess.send(&format!("TYPE {t}"))?;
        let ms = num(&v, "ms")?;
        let qms = num(&v, "query_ms")?;
        let hits = num(&v, "hits")?;
        let shown = num(&v, "rows")?;
        let good = v["ok"].as_bool() == Some(true)
            && v["mode"].as_str() == Some("type")
            && v["text"].as_str() == Some(t)
            && hits > 0.0
            && shown == hits;
        if !good {
            ok = false;
            detail.push_str(&format!("TYPE {t} failed ({v}); "));
        }
        type_times.push(ms);
        query_times.push(qms);
    }
    // 10,000 hits in the list: the same virtual list adopts the result rows.
    let (v, _wall) = sess.send("SEARCH report ext:png")?;
    let big_hits = num(&v, "hits")?;
    let big_rows = num(&v, "rows")?;
    let search_ms = num(&v, "ms")?;
    let search_query_ms = num(&v, "query_ms")?;
    if !(v["ok"].as_bool() == Some(true) && big_hits == UI_SEARCH_LIMIT as f64 && big_rows == UI_SEARCH_LIMIT as f64) {
        ok = false;
        detail.push_str(&format!("10,000-hit search failed ({v}); "));
    }
    let painted_ok = num(&v, "painted_rows")? <= 50.0;
    if !painted_ok {
        ok = false;
        detail.push_str("result list painted more than 50 rows; ");
    }
    let mem = sample_memory(pid)?;
    let private_ws_mb = mem.private_ws as f64 / MB;
    // A bad filter value is reported as an error in the status bar, no rows.
    let (v, _wall) = sess.send("SEARCH size:huge")?;
    let err_text = v["error"].as_str().unwrap_or("");
    if !(v["ok"].as_bool() == Some(false) && err_text.contains("size") && num(&v, "rows")? == 0.0) {
        ok = false;
        detail.push_str(&format!("bad filter value not reported ({v}); "));
    }
    // Pins and history: SEARCH sets the box text, SEARCHPIN pins it, STATUS
    // reports the local store, SEARCHUNPIN removes it, SEARCHCLEARHISTORY
    // empties the history.
    let _ = sess.send("SEARCH report ext:png")?;
    let (pin, _) = sess.send("SEARCHPIN")?;
    let pinned_now = pin["search_pinned"].as_bool() == Some(true)
        && pin["search_pins"].as_array().map_or(false, |a| a.iter().any(|x| x.as_str() == Some("report ext:png")));
    let listed = pin["search_history"].as_array().map_or(false, |a| {
        a.iter().any(|x| x.as_str() == Some("report ext:png")) && a.iter().any(|x| x.as_str() == Some("meeting ext:pdf size:>4mb"))
    });
    let (unpin, _) = sess.send("SEARCHUNPIN")?;
    let unpinned = unpin["search_pinned"].as_bool() == Some(false)
        && unpin["search_pins"].as_array().map_or(true, |a| a.is_empty());
    let (cleared, _) = sess.send("SEARCHCLEARHISTORY")?;
    let cleared_ok = cleared["search_history"].as_array().map_or(false, |a| a.is_empty());
    if !(pinned_now && listed && unpinned && cleared_ok) {
        ok = false;
        detail.push_str(&format!("history/pins: pinned {pinned_now}, history listed {listed}, unpinned {unpinned}, cleared {cleared_ok}; "));
    }
    let qf_reg = sess.send("STATUS")?.0;
    let qf_spec = qf_reg["quick_find_hotkey"].as_str().unwrap_or("");
    if qf_spec != "Ctrl+Shift+F" {
        ok = false;
        detail.push_str(&format!("quick find hotkey default is '{qf_spec}'; "));
    }
    sess.close();
    let _ = std::fs::remove_file(&delta);
    let _ = std::fs::remove_dir_all(&local);
    let type_ms = type_times.iter().cloned().fold(0.0f64, f64::max);
    let type_query_ms = query_times.iter().cloned().fold(0.0f64, f64::max);
    let detail = if detail.is_empty() {
        "5 typed queries ok, 10,000-hit list ok, bad filter value reported, history/pins/clear ok, quick find hotkey default Ctrl+Shift+F".to_string()
    } else {
        detail
    };
    add(rows, ctx, run, sc.name, "type_ms", "ms", type_ms, "worst time from the last typed key to the painted result list of 5 queries (30 ms debounce + index query + row fill + paint), search box in coredir.exe");
    add(rows, ctx, run, sc.name, "type_query_ms", "ms", type_query_ms, "worst index query time of the 5 typed queries (inside the worker thread)");
    add(rows, ctx, run, sc.name, "search_ms", "ms", search_ms, "SEARCH command to painted results for the 10,000-hit query `report ext:png`");
    add(rows, ctx, run, sc.name, "search_query_ms", "ms", search_query_ms, "index query time of the 10,000-hit query (inside the worker thread)");
    add(rows, ctx, run, sc.name, "hits", "hits", big_hits, "hits returned for the 10,000-hit query (limit 10,000)");
    add(rows, ctx, run, sc.name, "rows", "rows", big_rows, "rows in the virtual result list for the 10,000-hit query");
    add(rows, ctx, run, sc.name, "private_ws_mb", "MB", private_ws_mb, "process private working set (GetProcessMemoryInfo, same as Task Manager) while the 10,000-hit result list is shown");
    add(rows, ctx, run, sc.name, "search_ok", "bool", if ok { 1.0 } else { 0.0 }, &format!("1 = typed queries, 10,000-hit list, bad-value error, local history/pins and Quick Find default all passed ({detail})"));
    Ok(())
}
/// Build `<local>/index/<vol>.cdix` from `folder` and leave its delta cursor
/// at the current USN journal head, as a closed CoreDir leaves it (D-097).
fn prepare_local_snapshot(local: &Path, vol: &str, folder: &Path) -> Result<PathBuf, String> {
    let idx_dir = local.join("index");
    std::fs::create_dir_all(&idx_dir).map_err(|e| format!("create {}: {e}", idx_dir.display()))?;
    let path = idx_dir.join(format!("{vol}.cdix"));
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("delta"));
    let root_text = format!("{}\\", folder.to_string_lossy());
    let mut b = IndexBuilder::new(&root_text, 0);
    scan_into(&mut b, folder, &ScanOptions::default(), &mut |_, _| {})?;
    b.write_to_path(&path)?;
    let mut live = LiveIndex::open(&path)?;
    let info = usn_journal_info(folder)?;
    live.set_usn_cursor(info.journal_id, info.next_usn)?;
    Ok(path)
}

/// Address-bar folder completion in the app (`coredir.exe --stdio`) with
/// `COREDIR_INDEX_FILE` pointing at the cached 5,000,000-name index:
/// `ADDRTYPE <text>` enters the address-bar edit, types the text, lets the
/// 30 ms debounce ask the worker and answers when the suggestion list is
/// painted. `ac_ms` = worst command-to-painted time over 6 typed prefixes
/// (path prefixes, name prefix, name substring, drive root).
fn run_index_autocomplete(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    if is_elevated() {
        println!("  index-autocomplete: skipped: normal shell only (no rows written)");
        return Ok(());
    }
    let path = ensure_index_5m()?;
    let abs = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
    let index_file = abs.to_string_lossy().to_string();
    let local = index_root().join("autocomplete-local");
    let _ = std::fs::remove_dir_all(&local);
    std::fs::create_dir_all(&local).map_err(|e| format!("create {}: {e}", local.display()))?;
    let local_s = local.to_string_lossy().to_string();
    let delta = abs.with_extension("delta");
    let _ = std::fs::remove_file(&delta);
    let mut sess = HelperSession::start_env(
        ctx.app,
        "index-autocomplete",
        &[("COREDIR_INDEX_FILE", index_file.as_str()), ("COREDIR_LOCAL_DIR", local_s.as_str())],
    )?;
    let typed: [(&str, &str); 6] = [
        ("D:\\folder-0", "path"),
        ("D:\\folder-012", "path"),
        ("D:\\folder-099", "path"),
        ("folder-05", "name"),
        ("099", "name"),
        ("D:", "drive"),
    ];
    let mut ok = true;
    let mut detail = String::new();
    let mut times: Vec<f64> = Vec::new();
    let mut qtimes: Vec<f64> = Vec::new();
    let mut first_count = 0usize;
    for (t, kind) in typed {
        let (v, _wall) = sess.send(&format!("ADDRTYPE {t}"))?;
        let ms = num(&v, "ms")?;
        let qms = num(&v, "query_ms")?;
        let sugg: Vec<String> = v["suggestions"]
            .as_array()
            .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
            .unwrap_or_default();
        let tl = t.to_ascii_lowercase();
        let good = v["ok"].as_bool() == Some(true)
            && v["mode"].as_str() == Some("addrtype")
            && v["text"].as_str() == Some(t)
            && v["address_editing"].as_bool() == Some(true)
            && !sugg.is_empty()
            && sugg.len() <= 8
            && match kind {
                "path" => sugg.iter().all(|s| s.to_ascii_lowercase().starts_with(&tl)),
                "name" => sugg.iter().all(|s| s.to_ascii_lowercase().contains(&tl)),
                _ => sugg.iter().all(|s| s == "D:\\"),
            };
        if !good {
            ok = false;
            detail.push_str(&format!("ADDRTYPE {t} failed ({v}); "));
        }
        if first_count == 0 {
            first_count = sugg.len();
        }
        times.push(ms);
        qtimes.push(qms);
    }
    if first_count != 8 {
        ok = false;
        detail.push_str(&format!("expected 8 suggestions for the first prefix, got {first_count}; "));
    }
    sess.close();
    let _ = std::fs::remove_file(&delta);
    let _ = std::fs::remove_dir_all(&local);
    let ac_ms = times.iter().cloned().fold(0.0f64, f64::max);
    let query_ms = qtimes.iter().cloned().fold(0.0f64, f64::max);
    let detail = if detail.is_empty() {
        "6 typed prefixes returned the right folder suggestions (path prefixes, name prefix/substring, drive root), capped at 8".to_string()
    } else {
        detail
    };
    add(rows, ctx, run, sc.name, "ac_ms", "ms", ac_ms, "worst time from the ADDRTYPE command (typing) to the painted folder suggestion list over 6 typed prefixes (30 ms debounce + index completion + paint), address bar in coredir.exe");
    add(rows, ctx, run, sc.name, "query_ms", "ms", query_ms, "worst time inside the index folder completion (5,000,000 entries, 1,000 folders, worker thread)");
    add(rows, ctx, run, sc.name, "suggestions", "suggestions", first_count as f64, "number of suggestions for the first typed prefix (path prefix, capped at 8)");
    add(rows, ctx, run, sc.name, "entries", "entries", 5_000_000.0, "entries in the synthetic index behind the completion");
    add(rows, ctx, run, sc.name, "ac_ok", "bool", if ok { 1.0 } else { 0.0 }, &format!("1 = all 6 typed prefixes returned the right folder suggestions in the address-bar edit state ({detail})"));
    add(rows, ctx, run, sc.name, "elevated", "bool", if is_elevated() { 1.0 } else { 0.0 }, "0 = normal shell");
    Ok(())
}

/// App start-up index watch and catch-up: a snapshot of `data/live` (with
/// one extra file) and its delta cursor are prepared while the app is not
/// running; the extra file is deleted and 3 new files are saved; then the
/// app starts. `startup_ms` = worker startup pass (open, USN catch-up,
/// watch); `found_ms` = launch to the 3 new files found by a search and the
/// deleted file hidden; `ping_ms` = worst STATUS round trip while the worker
/// starts.
fn run_index_startup(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    if is_elevated() {
        println!("  index-startup: skipped: normal shell only (no rows written)");
        return Ok(());
    }
    let folder = ctx.data.join(sc.set);
    if !folder.is_dir() {
        return Err(format!("data set {} is missing; run `coredir-bench gen` first", folder.display()));
    }
    let local = index_root().join("startup-local");
    let _ = std::fs::remove_dir_all(&local);
    cleanup_live_files(&folder);
    let pid = std::process::id();
    let gone_name = format!("live-gone-start-{pid}-{run}.txt");
    let gone_path = folder.join(&gone_name);
    std::fs::write(&gone_path, b"snapshot then gone").map_err(|e| format!("write {}: {e}", gone_path.display()))?;
    // Snapshot has 201 entries (200 data/live files + the extra file).
    prepare_local_snapshot(&local, "D", &folder)?;
    std::fs::remove_file(&gone_path).map_err(|e| format!("remove {}: {e}", gone_path.display()))?;
    let mut created: Vec<PathBuf> = Vec::new();
    for i in 0..3 {
        let name = format!("live-new-start-{pid}-{run}-{i}.txt");
        let p = folder.join(&name);
        std::fs::write(&p, b"caught up at startup").map_err(|e| format!("write {}: {e}", p.display()))?;
        created.push(p);
    }
    let local_s = local.to_string_lossy().to_string();
    let t0 = Instant::now();
    let mut sess = HelperSession::start_env(ctx.app, "index-startup", &[("COREDIR_LOCAL_DIR", local_s.as_str())])?;
    let mut ready = false;
    let mut startup_ms = -1.0f64;
    let mut entries = -1.0f64;
    let mut caught_up = false;
    let mut watcher = false;
    let mut vol_ok = false;
    let mut ping_ms = 0.0f64;
    let mut polls = 0u32;
    while t0.elapsed() < Duration::from_secs(5) {
        let (v, wall) = sess.send("STATUS")?;
        polls += 1;
        if wall > ping_ms {
            ping_ms = wall;
        }
        let idx = &v["index"];
        if idx["ready"].as_bool() == Some(true) {
            if let Some(a) = idx["volumes"].as_array() {
                if !a.is_empty() {
                    ready = true;
                    startup_ms = num(idx, "startup_ms")?;
                    let vol = &a[0];
                    caught_up = vol["caught_up"].as_bool() == Some(true);
                    watcher = vol["watcher"].as_bool() == Some(true);
                    entries = num(vol, "entries")?;
                    vol_ok = vol["ok"].as_bool() == Some(true) && num(vol, "version")? == 1.0;
                    break;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let (v, _) = sess.send("SEARCH live-new-start")?;
    let hits = num(&v, "hits")?;
    let list_rows = num(&v, "rows")?;
    let found_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let found_ok = hits == 3.0 && list_rows == 3.0;
    let (v2, _) = sess.send("SEARCH live-gone-start")?;
    let gone_hidden = num(&v2, "hits")? == 0.0 && num(&v2, "rows")? == 0.0;
    // The watch must also see a file saved after launch: create one and poll
    // SEARCH until the app's index shows it (2 s guard; part of startup_ok).
    let watch_name = format!("live-watch-start-{pid}-{run}.txt");
    let watch_path = folder.join(&watch_name);
    let wt0 = Instant::now();
    let mut watch_ok = false;
    let mut watch_ms = -1.0f64;
    if std::fs::write(&watch_path, b"watcher after launch").is_ok() {
        while wt0.elapsed() < Duration::from_secs(2) {
            let (vw, _) = sess.send(&format!("SEARCH {watch_name}"))?;
            if num(&vw, "hits")? >= 1.0 {
                watch_ok = true;
                watch_ms = wt0.elapsed().as_secs_f64() * 1000.0;
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    sess.close();
    let _ = std::fs::remove_file(&watch_path);
    for p in &created {
        let _ = std::fs::remove_file(p);
    }
    cleanup_live_files(&folder);
    let _ = std::fs::remove_dir_all(&local);
    let entries_ok = entries == 201.0;
    let ok = ready && caught_up && watcher && vol_ok && found_ok && gone_hidden && watch_ok && entries_ok;
    let mut detail = String::new();
    if !ready { detail.push_str("no startup index report; "); }
    if !caught_up { detail.push_str("USN catch-up did not run clean; "); }
    if !watcher { detail.push_str("no folder watch; "); }
    if !vol_ok { detail.push_str("volume status not ok/version 1; "); }
    if !found_ok { detail.push_str(&format!("expected 3 new files, got hits {hits} rows {list_rows}; ")); }
    if !gone_hidden { detail.push_str(&format!("deleted file not hidden (hits {}, rows {}; {v2}); ", num(&v2, "hits")?, num(&v2, "rows")?)); }
    if !watch_ok { detail.push_str("a file saved after launch was not found by the watch within 2 s; "); }
    if !entries_ok { detail.push_str(&format!("expected 201 snapshot entries, got {entries}; ")); }
    let detail = if detail.is_empty() {
        format!("startup catch-up found the 3 files saved while the app was closed, hid the deleted file, started the watch (a file saved after launch was found in {watch_ms:.1} ms); 201 snapshot entries")
    } else {
        detail
    };
    add(rows, ctx, run, sc.name, "startup_ms", "ms", startup_ms, "worker startup pass at app launch: open the snapshot, USN journal catch-up, start the ReadDirectoryChangesW watch (off the UI thread)");
    add(rows, ctx, run, sc.name, "found_ms", "ms", found_ms, "from launching coredir.exe --stdio to the 3 new files found by SEARCH and the deleted file hidden");
    add(rows, ctx, run, sc.name, "ping_ms", "ms", ping_ms, "worst STATUS round trip while the worker started (UI thread responsive; number of STATUS polls in `polls`)");
    add(rows, ctx, run, sc.name, "polls", "polls", polls as f64, "STATUS polls sent while waiting for the startup index report");
    add(rows, ctx, run, sc.name, "entries", "files", entries, "snapshot entries reported at startup (200 data/live files + 1 extra file present when the snapshot was built)");
    add(rows, ctx, run, sc.name, "caught_up", "bool", if caught_up { 1.0 } else { 0.0 }, "1 = startup USN catch-up ran without a rebuild request");
    add(rows, ctx, run, sc.name, "startup_ok", "bool", if ok { 1.0 } else { 0.0 }, &format!("1 = startup report ready, catch-up clean, watch running and a file saved after launch found, volume ok/version 1, 3 new files found, deleted file hidden, 201 entries ({detail})"));
    add(rows, ctx, run, sc.name, "elevated", "bool", if is_elevated() { 1.0 } else { 0.0 }, "0 = normal shell");
    Ok(())
}

/// Index health, disk-use report and rebuild: a snapshot of `data/100k` and
/// a copy with a wrong version byte sit in the app's index folder.
/// `INDEXSTATUS` must report the good volume (counts, bytes, version 1) and
/// the bad one (`ok` false, version 9, error); `INDEXREBUILD D` rebuilds the
/// good volume in the worker while STATUS pings measure UI responsiveness.
fn run_index_health(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    if is_elevated() {
        println!("  index-health: skipped: normal shell only (no rows written)");
        return Ok(());
    }
    let folder = ctx.data.join(sc.set);
    if !folder.is_dir() {
        return Err(format!("data set {} is missing; run `coredir-bench gen` first", folder.display()));
    }
    let local = index_root().join("health-local");
    let _ = std::fs::remove_dir_all(&local);
    let good = prepare_local_snapshot(&local, "D", &folder)?;
    // A second snapshot with a wrong version byte (same root in its header).
    let bad = local.join("index").join("E.cdix");
    let mut bytes = std::fs::read(&good).map_err(|e| format!("read {}: {e}", good.display()))?;
    bytes[4] = 9;
    std::fs::write(&bad, &bytes).map_err(|e| format!("write {}: {e}", bad.display()))?;
    let local_s = local.to_string_lossy().to_string();
    let mut sess = HelperSession::start_env(ctx.app, "index-health", &[("COREDIR_LOCAL_DIR", local_s.as_str())])?;
    let t0 = Instant::now();
    let mut startup_ms = -1.0f64;
    while t0.elapsed() < Duration::from_secs(5) {
        let (v, _wall) = sess.send("STATUS")?;
        let idx = &v["index"];
        if idx["ready"].as_bool() == Some(true)
            && idx["volumes"].as_array().map_or(false, |a| a.len() >= 2)
        {
            startup_ms = num(idx, "startup_ms")?;
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let (h, _) = sess.send("INDEXSTATUS")?;
    let h_kind = h["kind"].as_str() == Some("index") && h["mode"].as_str() == Some("index-status") && h["ok"].as_bool() == Some(true);
    let version = num(&h, "version")?;
    let disk_bytes = num(&h["index"], "disk_bytes")?;
    let disk_mb = num(&h["index"], "disk_mb")?;
    let vols = h["index"]["volumes"].as_array().cloned().unwrap_or_default();
    let find_vol = |name: &str| -> Option<serde_json::Value> {
        vols.iter().find(|v| v["volume"].as_str() == Some(name)).cloned()
    };
    let vd = find_vol("D");
    let ve = find_vol("E");
    let good_ok = match &vd {
        Some(v) => {
            v["ok"].as_bool() == Some(true)
                && num(v, "version")? == 1.0
                && num(v, "entries")? == 100_000.0
                && num(v, "base_bytes")? > 0.0
                && v["error"].is_null()
        }
        None => false,
    };
    let bad_ok = match &ve {
        Some(v) => {
            v["ok"].as_bool() == Some(false)
                && num(v, "version")? == 9.0
                && v["error"].as_str().unwrap_or("").to_ascii_lowercase().contains("version")
        }
        None => false,
    };
    let health_ok = h_kind && version == 1.0 && disk_bytes > 0.0 && disk_mb > 0.0 && good_ok && bad_ok && startup_ms >= 0.0;
    // Rebuild D in the worker; ping STATUS while it runs.
    sess.send_nowait("INDEXREBUILD D")?;
    let mut pings: Vec<f64> = Vec::new();
    let mut rebuild_reply: Option<serde_json::Value> = None;
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        let t = Instant::now();
        sess.send_nowait("STATUS")?;
        let v = sess.recv(5_000)?;
        let wall = t.elapsed().as_secs_f64() * 1000.0;
        if v["kind"].as_str() == Some("index") && v["mode"].as_str() == Some("index-rebuild") {
            rebuild_reply = Some(v);
            break;
        }
        pings.push(wall);
        if v["index"]["rebuilding"].as_bool() == Some(false) {
            if let Ok(rv) = sess.recv(5_000) {
                rebuild_reply = Some(rv);
            }
            break;
        }
    }
    let ui_ping_ms = pings.iter().cloned().fold(-1.0f64, f64::max);
    let (rebuild_ms, rebuilt_count, reply_ok) = match &rebuild_reply {
        Some(r) => (
            num(r, "rebuild_ms").unwrap_or(-1.0),
            num(r, "rebuilt_count").unwrap_or(-1.0),
            r["ok"].as_bool() == Some(true) && r["mode"].as_str() == Some("index-rebuild"),
        ),
        None => (-1.0, -1.0, false),
    };
    // After the rebuild: health again and a search that must find a file.
    let (h2, _) = sess.send("INDEXSTATUS")?;
    let vd2 = h2["index"]["volumes"]
        .as_array()
        .and_then(|a| a.iter().find(|v| v["volume"].as_str() == Some("D")).cloned());
    let rebuilt_state_ok = match &vd2 {
        Some(v) => {
            v["ok"].as_bool() == Some(true)
                && v["rebuilt"].as_bool() == Some(true)
                && num(v, "entries")? == 100_000.0
                && v["needs_rebuild"].as_bool() == Some(false)
        }
        None => false,
    };
    let (q, _) = sess.send("SEARCH annual-meeting-000000.txt")?;
    let query_ok = num(&q, "hits")? >= 1.0;
    // The bad volume is still reported after the rebuild of D.
    let bad_still = h2["index"]["volumes"]
        .as_array()
        .and_then(|a| a.iter().find(|v| v["volume"].as_str() == Some("E")))
        .map_or(false, |v| v["ok"].as_bool() == Some(false));
    // Rebuild the corrupt version-9 snapshot too: INDEXREBUILD must repair a
    // bad file, not only a good one.
    let (er, _) = sess.send("INDEXREBUILD E")?;
    let e_reply_ok = er["kind"].as_str() == Some("index")
        && er["mode"].as_str() == Some("index-rebuild")
        && er["ok"].as_bool() == Some(true)
        && num(&er, "rebuilt_count")? == 1.0;
    let (h3, _) = sess.send("INDEXSTATUS")?;
    let ve_fixed = h3["index"]["volumes"]
        .as_array()
        .and_then(|a| a.iter().find(|v| v["volume"].as_str() == Some("E")).cloned());
    let e_fixed_ok = match &ve_fixed {
        Some(v) => {
            v["ok"].as_bool() == Some(true)
                && num(v, "version")? == 1.0
                && num(v, "entries")? == 100_000.0
                && v["error"].is_null()
        }
        None => false,
    };
    let rebuilt_ok = reply_ok
        && rebuilt_count == 1.0
        && rebuilt_state_ok
        && query_ok
        && rebuild_ms >= 0.0
        && e_reply_ok
        && e_fixed_ok;
    sess.close();
    let _ = std::fs::remove_dir_all(&local);
    let mut detail = String::new();
    if !h_kind || version != 1.0 { detail.push_str(&format!("INDEXSTATUS kind/version wrong ({h}); ")); }
    if !good_ok { detail.push_str("good volume D status wrong; "); }
    if !bad_ok { detail.push_str("bad version volume E not reported correctly; "); }
    if !reply_ok || rebuilt_count != 1.0 { detail.push_str(&format!("rebuild reply wrong ({rebuild_reply:?}); ")); }
    if !rebuilt_state_ok { detail.push_str("rebuilt volume status wrong; "); }
    if !query_ok { detail.push_str("search after rebuild found nothing; "); }
    if !bad_still { detail.push_str("bad volume E missing after rebuild; "); }
    if !e_reply_ok { detail.push_str(&format!("rebuild of bad E reply wrong ({er}); ")); }
    if !e_fixed_ok { detail.push_str("bad E was not repaired by INDEXREBUILD E; "); }
    if pings.is_empty() { detail.push_str("no STATUS ping during rebuild; "); }
    let detail = if detail.is_empty() {
        "health reported D (100,000 entries, version 1) and bad E (version 9, error); rebuild D completed; search and health ok after; UI answered STATUS pings during the rebuild; INDEXREBUILD E repaired the bad-version snapshot (version 1, 100,000 entries)".to_string()
    } else {
        detail
    };
    add(rows, ctx, run, sc.name, "startup_ms", "ms", startup_ms, "worker startup pass with a 100,000-entry snapshot and one bad-version snapshot in the index folder");
    add(rows, ctx, run, sc.name, "rebuild_ms", "ms", rebuild_ms, "index rebuild of data/100k (100,000 files, full scan without admin) in the worker");
    add(rows, ctx, run, sc.name, "ui_ping_ms", "ms", ui_ping_ms, "worst STATUS round trip while INDEXREBUILD D ran in the worker (UI thread never blocked; number of pings in `pings`)");
    add(rows, ctx, run, sc.name, "pings", "pings", pings.len() as f64, "STATUS pings answered during the rebuild");
    add(rows, ctx, run, sc.name, "disk_mb", "MB", disk_mb, "index disk use reported by INDEXSTATUS (snapshots + delta files)");
    add(rows, ctx, run, sc.name, "version", "version", version, "format version reported for the good snapshot");
    add(rows, ctx, run, sc.name, "health_ok", "bool", if health_ok { 1.0 } else { 0.0 }, &format!("1 = INDEXSTATUS reported D (100,000 entries, version 1, disk bytes) and bad-version E (ok false, version 9, error) ({detail})"));
    add(rows, ctx, run, sc.name, "bad_reported", "bool", if bad_ok { 1.0 } else { 0.0 }, "1 = the snapshot with a wrong version byte is reported with ok false, version 9 and an error that names the version");
    add(rows, ctx, run, sc.name, "rebuilt_ok", "bool", if rebuilt_ok { 1.0 } else { 0.0 }, &format!("1 = INDEXREBUILD D rebuilt one snapshot, D reports 100,000 entries and rebuilt true, a search finds a file, bad E still reported ({detail})"));
    add(rows, ctx, run, sc.name, "elevated", "bool", if is_elevated() { 1.0 } else { 0.0 }, "0 = normal shell");
    Ok(())
}
