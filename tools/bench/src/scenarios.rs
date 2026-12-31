//! Scenarios for CoreDir.
//!
//! `PHASE0` is kept as metadata only (titles, data sets, gates) so the saved
//! Phase 0 report and gate stay reproducible; `proto/list` and its runners
//! were removed when the real app covered the list scenarios (Phase 1B).
//! `PHASE1A` holds the Phase 1A scenarios for `coredir.exe` (empty shell) and
//! `PHASE1B` the Phase 1B scenarios for `coredir.exe` (file list). Each table
//! is the single source of truth for its scenarios: name, title, data set,
//! gate limits and runner live in one row.
//!
//! Every scenario runs `runs` times. Each run writes one CSV row per metric.
//! A fresh helper process is started for every run, so runs do not share
//! caches or heap state.

use crate::csv::Row;
use crate::proto::{num, run_cold, sample_cpu_seconds, sample_memory, HelperSession, MB};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub struct Gate {
    pub metric: &'static str,
    /// Inclusive upper limit of the median.
    pub limit: f64,
    /// Optional inclusive lower limit (for "about N" range gates).
    pub min: Option<f64>,
    /// When set, a median up to this value is "pass with work" instead of a full pass.
    pub limit_pass_with_work: Option<f64>,
    pub unit: &'static str,
    pub label: &'static str,
}

pub struct ScenarioDef {
    pub name: &'static str,
    pub title: &'static str,
    /// Data set folder under `data/` that the scenario uses.
    pub set: &'static str,
    pub gates: &'static [Gate],
    pub run: fn(&Ctx, &ScenarioDef, u32, &mut Vec<Row>) -> Result<(), String>,
}

/// Phase 0 scenario metadata (proto-list, retired). No runs: the prototype was
/// deleted in Phase 1B. Kept for report gate labels and the saved Phase 0 gate.
pub const PHASE0: &[ScenarioDef] = &[
    ScenarioDef {
        name: "open-1k-warm",
        title: "Warm open, 1,000 files",
        set: "1k",
        gates: &[],
        run: run_retired,
    },
    ScenarioDef {
        name: "open-10k-warm",
        title: "Warm open, 10,000 files",
        set: "10k",
        gates: &[],
        run: run_retired,
    },
    ScenarioDef {
        name: "open-100k-warm",
        title: "Warm open, 100,000 files",
        set: "100k",
        gates: &[Gate {
            metric: "open_ms",
            limit: 70.0,
            min: None,
            limit_pass_with_work: None,
            unit: "ms",
            label: "Phase 0 exit gate",
        }],
        run: run_retired,
    },
    ScenarioDef {
        name: "open-100k-cold",
        title: "Cold start to first frame, 100,000 files",
        set: "100k",
        gates: &[],
        run: run_retired,
    },
    ScenarioDef {
        name: "open-2k-photos-warm",
        title: "Warm open, 2,000 photos",
        set: "2k-photos",
        gates: &[],
        run: run_retired,
    },
    ScenarioDef {
        name: "ram-100k",
        title: "Private memory with 100,000 rows loaded",
        set: "100k",
        gates: &[Gate {
            metric: "private_ws_mb",
            limit: 35.0,
            min: None,
            limit_pass_with_work: Some(50.0),
            unit: "MB",
            label: "Phase 0 exit gate",
        }],
        run: run_retired,
    },
    ScenarioDef {
        name: "scroll-synthetic-100k",
        title: "Scroll frame with 100,000 rows in memory",
        set: "empty",
        gates: &[],
        run: run_retired,
    },
    ScenarioDef {
        name: "idle-cpu-100k",
        title: "Idle CPU for 2 s with 100,000 rows loaded",
        set: "100k",
        gates: &[],
        run: run_retired,
    },
    ScenarioDef {
        name: "open-empty-warm",
        title: "Warm open, empty folder",
        set: "empty",
        gates: &[],
        run: run_retired,
    },
];

/// Phase 1A scenarios for the real app (`coredir.exe`, empty window shell).
/// Gate 1A: empty window private memory <= 22 MB; cold empty open <= 120 ms;
/// idle CPU 0%.
pub const PHASE1A: &[ScenarioDef] = &[
    ScenarioDef {
        name: "idle-empty",
        title: "Idle empty window: private memory and idle CPU",
        set: "empty",
        gates: &[
            Gate {
                metric: "private_ws_mb",
                limit: 22.0,
                min: None,
                limit_pass_with_work: None,
                unit: "MB",
                label: "Phase 1A gate",
            },
            Gate {
                metric: "cpu_pct",
                limit: 0.0,
                min: None,
                limit_pass_with_work: None,
                unit: "%",
                label: "Phase 1A gate",
            },
        ],
        run: run_idle_empty,
    },
    ScenarioDef {
        name: "open-empty-cold",
        title: "Cold start to first frame, empty window",
        set: "empty",
        gates: &[Gate {
            metric: "open_ms",
            limit: 120.0,
            min: None,
            limit_pass_with_work: None,
            unit: "ms",
            label: "Phase 1A gate",
        }],
        run: run_open_empty_cold,
    },
];

/// Phase 1B scenarios for the real app (`coredir.exe`, file list).
/// Gate 1B: 100,000 files open warm <= 70 ms; cold <= 160 ms; RAM <= 35 MB;
/// painted rows stay about 40 (30..50, and the session maximum <= 50).
pub const PHASE1B: &[ScenarioDef] = &[
    ScenarioDef {
        name: "open-100k-warm",
        title: "Warm open, 100,000 files (list, Direct2D active)",
        set: "100k",
        gates: &[Gate {
            metric: "open_ms",
            limit: 70.0,
            min: None,
            limit_pass_with_work: None,
            unit: "ms",
            label: "Phase 1B gate",
        }],
        run: run_open_100k_warm_1b,
    },
    ScenarioDef {
        name: "open-100k-cold",
        title: "Cold start to first frame with 100,000 files listed",
        set: "100k",
        gates: &[Gate {
            metric: "open_ms",
            limit: 160.0,
            min: None,
            limit_pass_with_work: None,
            unit: "ms",
            label: "Phase 1B gate",
        }],
        run: run_open_100k_cold_1b,
    },
    ScenarioDef {
        name: "ram-100k",
        title: "Private memory with 100,000 rows listed (list worker + Direct2D)",
        set: "100k",
        gates: &[Gate {
            metric: "private_ws_mb",
            limit: 35.0,
            min: None,
            limit_pass_with_work: None,
            unit: "MB",
            label: "Phase 1B gate",
        }],
        run: run_ram_100k_1b,
    },
    ScenarioDef {
        name: "scroll-100k",
        title: "Scroll through 100,000 rows: painted rows per frame",
        set: "100k",
        gates: &[
            Gate {
                metric: "painted_rows",
                limit: 50.0,
                min: Some(30.0),
                limit_pass_with_work: None,
                unit: "rows",
                label: "Phase 1B gate",
            },
            Gate {
                metric: "max_painted_rows",
                limit: 50.0,
                min: None,
                limit_pass_with_work: None,
                unit: "rows",
                label: "Phase 1B gate",
            },
        ],
        run: run_scroll_100k_1b,
    },
];

/// Phase 1C scenarios for the real app (`coredir.exe`, navigation).
/// Gate 1C: one extra tab adds <= 2 MB private memory; empty window <= 22 MB;
/// 9 extra tabs open in <= 200 ms; no memory growth after 50 open/close tab
/// cycles (+2 MB max).
pub const PHASE1C: &[ScenarioDef] = &[
    ScenarioDef {
        name: "empty-window",
        title: "Empty window: private memory with sidebar and one blank tab",
        set: "empty",
        gates: &[Gate {
            metric: "private_ws_mb",
            limit: 22.0,
            min: None,
            limit_pass_with_work: None,
            unit: "MB",
            label: "Phase 1C gate",
        }],
        run: run_empty_window_1c,
    },
    ScenarioDef {
        name: "tab-extra-ram",
        title: "One extra tab on 100,000 rows: private memory added",
        set: "100k",
        gates: &[Gate {
            metric: "tab_delta_mb",
            limit: 2.0,
            min: None,
            limit_pass_with_work: None,
            unit: "MB",
            label: "Phase 1C gate",
        }],
        run: run_tab_extra_ram_1c,
    },
    ScenarioDef {
        name: "tabs-open-9",
        title: "Open 9 extra tabs on 100,000 rows: total round-trip time",
        set: "100k",
        gates: &[Gate {
            metric: "tabs_open_ms",
            limit: 200.0,
            min: None,
            limit_pass_with_work: None,
            unit: "ms",
            label: "Phase 1C gate",
        }],
        run: run_tabs_open_9_1c,
    },
    ScenarioDef {
        name: "tab-cycles-50",
        title: "50 open/close tab cycles (each loads 100,000 rows): memory growth",
        set: "100k",
        gates: &[Gate {
            metric: "memory_growth_mb",
            limit: 2.0,
            min: None,
            limit_pass_with_work: None,
            unit: "MB",
            label: "Phase 1C gate",
        }],
        run: run_tab_cycles_50_1c,
    },
];

pub struct Ctx<'a> {
    pub app: &'a Path,
    pub data: &'a Path,
    pub version: &'a str,
    pub pc: &'a str,
    pub date: &'a str,
}

fn add(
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

fn folder(ctx: &Ctx, set: &str) -> PathBuf {
    ctx.data.join(set)
}

fn folder_str(ctx: &Ctx, set: &str) -> String {
    let p = folder(ctx, set);
    let s = p.to_string_lossy().into_owned();
    // Strip Windows verbatim prefix if present.
    s.strip_prefix(r"\\?\").map(|x| x.to_string()).unwrap_or(s)
}

fn mb(bytes: u64) -> f64 {
    bytes as f64 / MB
}

fn run_table(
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
    // Only the data sets needed by the selected scenarios must exist.
    for sc in &selected {
        let dir = folder(ctx, sc.set);
        if !dir.is_dir() {
            return Err(format!(
                "data folder missing: {} (run: coredir-bench gen)",
                dir.display()
            ));
        }
    }
    let mut rows = Vec::new();
    for run in 1..=runs {
        for sc in &selected {
            if print {
                println!("[coredir] run {run}/{runs}: {}", sc.name);
            }
            let t_run = Instant::now();
            (sc.run)(ctx, sc, run, &mut rows)?;
            eprintln!(
                "  {} run {run}: done in {:.2} s",
                sc.name,
                t_run.elapsed().as_secs_f64()
            );
        }
    }
    Ok(rows)
}

fn run_retired(_ctx: &Ctx, sc: &ScenarioDef, _run: u32, _rows: &mut Vec<Row>) -> Result<(), String> {
    Err(format!(
        "scenario '{}' belongs to the retired Phase 0 prototype (proto/list was removed in Phase 1B); the saved results are in bench-results/phase0-*",
        sc.name
    ))
}

/// Run the Phase 1A scenarios against `coredir.exe`.
pub fn run_app(
    ctx: &Ctx,
    runs: u32,
    filter: &[String],
    print: bool,
) -> Result<Vec<Row>, String> {
    run_table(ctx, runs, filter, print, PHASE1A, "Phase 1A")
}

/// Run the Phase 1B scenarios against `coredir.exe`.
pub fn run_app_1b(
    ctx: &Ctx,
    runs: u32,
    filter: &[String],
    print: bool,
) -> Result<Vec<Row>, String> {
    run_table(ctx, runs, filter, print, PHASE1B, "Phase 1B")
}

/// Run the Phase 1C scenarios against `coredir.exe`.
pub fn run_app_1c(
    ctx: &Ctx,
    runs: u32,
    filter: &[String],
    print: bool,
) -> Result<Vec<Row>, String> {
    run_table(ctx, runs, filter, print, PHASE1C, "Phase 1C")
}

// ---------------------------------------------------------------- runners ---

/// Fail the run when an open reply (or STATUS line) does not show the full
/// 100,000-file data set without an error. Without this an empty or failed
/// listing would record a small `open_ms` and memory and pass warm/cold/RAM.
fn check_100k(m: &serde_json::Value, what: &str) -> Result<(), String> {
    if !m["error"].is_null() {
        return Err(format!("{what}: open failed: {}", m["error"]));
    }
    let rows = m["rows"].as_u64().unwrap_or(0);
    if rows != 100_000 {
        return Err(format!("{what}: listed {rows} rows, expected 100000"));
    }
    Ok(())
}

/// Phase 1A: idle empty window. The helper prints `ready` after the Direct2D
/// backend and the settings worker are done. Then 2 s of idle CPU are sampled
/// and memory is read from outside.
fn run_idle_empty(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let mut s = HelperSession::start(ctx.app, "coredir")?;
    let ready = s.ready().clone();
    let renderer = ready["renderer"].as_str().unwrap_or("?");
    let d2d_ready = if renderer == "d2d" { 1.0 } else { 0.0 };
    let d2d_init_ms = ready["d2d_init_ms"].as_f64().unwrap_or(0.0);
    // Let startup work finish, then measure 2 s of idle CPU and memory.
    std::thread::sleep(Duration::from_millis(700));
    let cpu0 = sample_cpu_seconds(s.pid())?;
    let t0 = Instant::now();
    std::thread::sleep(Duration::from_millis(2000));
    let cpu1 = sample_cpu_seconds(s.pid())?;
    let dt = t0.elapsed().as_secs_f64();
    let pct = ((cpu1 - cpu0) / dt) * 100.0;
    let mem = sample_memory(s.pid())?;
    add(rows, ctx, run, sc.name, "private_ws_mb", "MB", mb(mem.private_ws), "external sample, empty window after 2 s idle (Task Manager Memory column)");
    add(rows, ctx, run, sc.name, "private_commit_mb", "MB", mb(mem.private_commit), "private bytes (commit), external sample");
    add(rows, ctx, run, sc.name, "working_set_mb", "MB", mb(mem.working_set), "total working set (private + shared)");
    add(rows, ctx, run, sc.name, "cpu_pct", "%", pct, "percent of one core over 2 s idle, empty window after startup finished");
    add(rows, ctx, run, sc.name, "renderer_d2d", "bool", d2d_ready, "1 = Direct2D target active; 0 = GDI fallback");
    add(rows, ctx, run, sc.name, "d2d_init_ms", "ms", d2d_init_ms, "main() entry to Direct2D target ready on the worker thread (raised in the background after the first frame)");
    add(rows, ctx, run, sc.name, "visible_rows", "rows", num(&ready, "visible_rows")?, "list capacity at the bench window size (1600x1000 DIPs)");
    add(rows, ctx, run, sc.name, "frames_before_ready", "frames", num(&ready, "frames")?, "frames painted from start to ready");
    s.close();
    Ok(())
}

/// Phase 1A: cold empty window. New `coredir.exe --bench` process; `open_ms`
/// runs from `main()` entry to the first frame presented (GDI first frame while
/// Direct2D initializes on a worker thread).
fn run_open_empty_cold(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let res = run_cold(ctx.app, &["--bench".into()])?;
    let m = &res.metric;
    add(rows, ctx, run, sc.name, "open_ms", "ms", num(m, "ms")?, "from main() entry to first frame presented (empty window; GDI first frame while Direct2D initializes on a worker)");
    add(rows, ctx, run, sc.name, "wall_ms", "ms", res.wall_ms, "bench: process spawn to metric line");
    add(rows, ctx, run, sc.name, "frame_ms", "ms", num(m, "frame_ms")?, "paint time of the first frame (GDI)");
    add(rows, ctx, run, sc.name, "private_ws_mb", "MB", mb(res.mem.private_ws), "external sample right after the first frame");
    add(rows, ctx, run, sc.name, "private_commit_mb", "MB", mb(res.mem.private_commit), "private bytes (commit), external sample");
    add(rows, ctx, run, sc.name, "visible_rows", "rows", num(m, "visible_rows")?, "list capacity at the bench window size (1600x1000 DIPs)");
    Ok(())
}

/// Phase 1B: warm open of 100,000 files. Helper is already showing Direct2D;
/// `OPEN` runs from the command to the painted frame (folder read + sort on
/// the IOCP worker + one frame). Then scroll to the middle and to the last
/// page, read STATUS and sample memory.
fn run_open_100k_warm_1b(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let mut s = HelperSession::start(ctx.app, "coredir")?;
    let d2d_ready = if s.ready()["renderer"].as_str() == Some("d2d") { 1.0 } else { 0.0 };
    let (resp, wall_ms) = s.send(&format!("OPEN {}", folder_str(ctx, sc.set)))?;
    check_100k(&resp, "OPEN")?;
    let (mid, _) = s.send("SCROLL 50000")?;
    let (last, _) = s.send("SCROLL 999999")?;
    let (st, _) = s.send("STATUS")?;
    check_100k(&st, "STATUS")?;
    std::thread::sleep(Duration::from_millis(300));
    let mem = sample_memory(s.pid())?;
    add(rows, ctx, run, sc.name, "open_ms", "ms", num(&resp, "ms")?, "OPEN command to the painted frame: folder read + natural sort on the IOCP worker + first list frame (Direct2D active, warm process)");
    add(rows, ctx, run, sc.name, "wall_ms", "ms", wall_ms, "bench round trip (command write to metric line)");
    add(rows, ctx, run, sc.name, "frame_ms", "ms", num(&resp, "frame_ms")?, "paint time of the first frame with rows (Direct2D)");
    add(rows, ctx, run, sc.name, "read_ms", "ms", num(&resp, "read_ms")?, "directory read on the IOCP worker (NtQueryDirectoryFile) for 100,000 entries");
    add(rows, ctx, run, sc.name, "sort_ms", "ms", num(&resp, "sort_ms")?, "natural name sort on the worker (32-bit index list, folders first)");
    add(rows, ctx, run, sc.name, "rows", "rows", num(&resp, "rows")?, "rows in arena");
    add(rows, ctx, run, sc.name, "painted_rows", "rows", num(&resp, "painted_rows")?, "rows drawn in the first frame (virtual list)");
    add(rows, ctx, run, sc.name, "visible_rows", "rows", num(&resp, "visible_rows")?, "window capacity (1600x1000 DIPs)");
    add(rows, ctx, run, sc.name, "max_painted_rows", "rows", num(&st, "max_painted_rows")?, "highest row count drawn in any frame of this session");
    add(rows, ctx, run, sc.name, "top_row_mid", "row", num(&mid, "top_row")?, "first visible row after SCROLL 50000");
    add(rows, ctx, run, sc.name, "top_row_last", "row", num(&last, "top_row")?, "first visible row after SCROLL 999999 (= rows - visible_rows)");
    let f_mid = num(&mid, "frame_ms")?;
    let f_last = num(&last, "frame_ms")?;
    add(rows, ctx, run, sc.name, "scroll_frame_ms", "ms", f_mid.max(f_last), "max paint time of the two scroll frames (row 50,000 and last page)");
    add(rows, ctx, run, sc.name, "selected_count", "rows", num(&st, "selected_count")?, "selected rows after open and scroll (0)");
    add(rows, ctx, run, sc.name, "arena_mb", "MB", num(&st, "arena_bytes")? / MB, "arena buffer capacity (names + 32-byte rows + 4-byte order list)");
    add(rows, ctx, run, sc.name, "private_ws_mb", "MB", mb(mem.private_ws), "external sample 300 ms after the open and scroll (helper process, Direct2D active)");
    add(rows, ctx, run, sc.name, "private_commit_mb", "MB", mb(mem.private_commit), "private bytes (commit), external sample");
    add(rows, ctx, run, sc.name, "renderer_d2d", "bool", d2d_ready, "1 = Direct2D target active on the helper before the open; 0 = GDI fallback");
    s.close();
    Ok(())
}

/// Phase 1B: cold start with 100,000 files. New `coredir.exe --bench --folder
/// data/100k` process; `open_ms` runs from `main()` entry to the frame that
/// paints the folder's rows (the GDI first frame while Direct2D initializes).
fn run_open_100k_cold_1b(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let path = folder_str(ctx, sc.set);
    let res = run_cold(ctx.app, &["--bench".into(), "--folder".into(), path])?;
    let m = &res.metric;
    check_100k(m, "cold metric")?;
    let d2d_ready = if m["renderer"].as_str() == Some("d2d") { 1.0 } else { 0.0 };
    add(rows, ctx, run, sc.name, "open_ms", "ms", num(m, "ms")?, "from main() entry to the frame that paints the folder rows: window + GDI first frame while Direct2D initializes on a worker + read + sort");
    add(rows, ctx, run, sc.name, "wall_ms", "ms", res.wall_ms, "bench: process spawn to metric line");
    add(rows, ctx, run, sc.name, "frame_ms", "ms", num(m, "frame_ms")?, "paint time of that frame");
    add(rows, ctx, run, sc.name, "read_ms", "ms", num(m, "read_ms")?, "directory read on the IOCP worker for 100,000 entries");
    add(rows, ctx, run, sc.name, "sort_ms", "ms", num(m, "sort_ms")?, "natural name sort on the worker (32-bit index list)");
    add(rows, ctx, run, sc.name, "rows", "rows", num(m, "rows")?, "rows in arena");
    add(rows, ctx, run, sc.name, "painted_rows", "rows", num(m, "painted_rows")?, "rows drawn in the first list frame");
    add(rows, ctx, run, sc.name, "visible_rows", "rows", num(m, "visible_rows")?, "window capacity (1600x1000 DIPs)");
    add(rows, ctx, run, sc.name, "renderer_d2d", "bool", d2d_ready, "1 = that frame was painted by Direct2D; 0 = GDI first frame");
    add(rows, ctx, run, sc.name, "private_ws_mb", "MB", mb(res.mem.private_ws), "external sample right after the first list frame (Direct2D still initializing)");
    add(rows, ctx, run, sc.name, "private_commit_mb", "MB", mb(res.mem.private_commit), "private bytes (commit), external sample");
    Ok(())
}

/// Phase 1B: private memory with 100,000 rows listed in a warm helper (IOCP
/// worker + Direct2D active), sampled 400 ms after the open.
fn run_ram_100k_1b(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let mut s = HelperSession::start(ctx.app, "coredir")?;
    let d2d_ready = if s.ready()["renderer"].as_str() == Some("d2d") { 1.0 } else { 0.0 };
    let (resp, _) = s.send(&format!("OPEN {}", folder_str(ctx, sc.set)))?;
    check_100k(&resp, "OPEN")?;
    std::thread::sleep(Duration::from_millis(400));
    let mem = sample_memory(s.pid())?;
    let (st, _) = s.send("STATUS")?;
    check_100k(&st, "STATUS")?;
    add(rows, ctx, run, sc.name, "private_ws_mb", "MB", mb(mem.private_ws), "external sample 400 ms after 100,000 rows are listed (worker pool + Direct2D active; Task Manager Memory column)");
    add(rows, ctx, run, sc.name, "private_commit_mb", "MB", mb(mem.private_commit), "private bytes (commit), external sample");
    add(rows, ctx, run, sc.name, "working_set_mb", "MB", mb(mem.working_set), "total working set (private + shared)");
    add(rows, ctx, run, sc.name, "rows", "rows", num(&resp, "rows")?, "rows in arena");
    add(rows, ctx, run, sc.name, "arena_mb", "MB", num(&st, "arena_bytes")? / MB, "arena buffer capacity (names + 32-byte rows + 4-byte order list)");
    add(rows, ctx, run, sc.name, "max_painted_rows", "rows", num(&st, "max_painted_rows")?, "highest row count drawn in any frame of this session");
    add(rows, ctx, run, sc.name, "renderer_d2d", "bool", d2d_ready, "1 = Direct2D target active; 0 = GDI fallback");
    s.close();
    Ok(())
}

/// Phase 1B: 100,000 rows, scroll to the middle and to the last page
/// (`SCROLL 999999` is past the end on purpose: the list clamps it to the
/// last page). Checks that the painted-row count stays about 40.
fn run_scroll_100k_1b(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let mut s = HelperSession::start(ctx.app, "coredir")?;
    let (opened, _) = s.send(&format!("OPEN {}", folder_str(ctx, sc.set)))?;
    check_100k(&opened, "OPEN")?;
    let (r1, _) = s.send("SCROLL 50000")?;
    let (r2, _) = s.send("SCROLL 999999")?;
    let (st, _) = s.send("STATUS")?;
    check_100k(&st, "STATUS")?;
    let f1 = num(&r1, "frame_ms")?;
    let f2 = num(&r2, "frame_ms")?;
    let p1 = num(&r1, "painted_rows")?;
    let p2 = num(&r2, "painted_rows")?;
    let p_open = num(&opened, "painted_rows")?;
    add(rows, ctx, run, sc.name, "painted_rows", "rows", p_open.max(p1).max(p2), "rows drawn per frame: first list frame and both scroll frames (stays at the visible count)");
    add(rows, ctx, run, sc.name, "max_painted_rows", "rows", num(&st, "max_painted_rows")?, "highest row count drawn in any frame of the session");
    add(rows, ctx, run, sc.name, "frame_ms", "ms", f1.max(f2), "max of the 2 scroll-and-paint frames (Direct2D)");
    add(rows, ctx, run, sc.name, "frame_ms_first", "ms", f1, "scroll to row 50,000");
    add(rows, ctx, run, sc.name, "frame_ms_last", "ms", f2, "scroll to the last page");
    add(rows, ctx, run, sc.name, "top_row_first", "row", num(&r1, "top_row")?, "first visible row after SCROLL 50000");
    add(rows, ctx, run, sc.name, "top_row_last", "row", num(&r2, "top_row")?, "first visible row after SCROLL 999999 (= rows - visible_rows)");
    add(rows, ctx, run, sc.name, "rows", "rows", num(&st, "rows")?, "rows in arena");
    add(rows, ctx, run, sc.name, "visible_rows", "rows", num(&st, "visible_rows")?, "window capacity (1600x1000 DIPs)");
    add(rows, ctx, run, sc.name, "selected_count", "rows", num(&st, "selected_count")?, "selected rows after scrolling (0)");
    add(rows, ctx, run, sc.name, "open_ms", "ms", num(&opened, "ms")?, "OPEN command to the painted frame (warm helper)");
    s.close();
    Ok(())
}

/// Phase 1C: empty window private memory. Helper ready (Direct2D + settings +
/// sidebar loaded), 400 ms settle, external memory sample.
fn run_empty_window_1c(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let mut s = HelperSession::start(ctx.app, "coredir")?;
    let ready = s.ready().clone();
    let renderer_d2d = if ready["renderer"].as_str() == Some("d2d") { 1.0 } else { 0.0 };
    std::thread::sleep(Duration::from_millis(400));
    let mem = sample_memory(s.pid())?;
    add(rows, ctx, run, sc.name, "private_ws_mb", "MB", mb(mem.private_ws), "external sample, empty window (sidebar + one blank tab), 400 ms after ready");
    add(rows, ctx, run, sc.name, "private_commit_mb", "MB", mb(mem.private_commit), "private bytes (commit), external sample");
    add(rows, ctx, run, sc.name, "working_set_mb", "MB", mb(mem.working_set), "total working set (private + shared)");
    add(rows, ctx, run, sc.name, "tabs_open", "tabs", num(&ready, "tabs_open")?, "open tabs in the empty window");
    add(rows, ctx, run, sc.name, "visible_rows", "rows", num(&ready, "visible_rows")?, "list capacity at the bench window size (1600x1000 DIPs, sidebar on)");
    add(rows, ctx, run, sc.name, "renderer_d2d", "bool", renderer_d2d, "1 = Direct2D target active; 0 = GDI fallback");
    s.close();
    Ok(())
}

/// Phase 1C: one extra tab on 100,000 rows. `TAB new` opens a second tab on
/// the same folder and sort (the rows are shared, not copied). Private memory
/// is sampled before and 250 ms after the new tab.
fn run_tab_extra_ram_1c(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let mut s = HelperSession::start(ctx.app, "coredir")?;
    let (opened, _) = s.send(&format!("OPEN {}", folder_str(ctx, sc.set)))?;
    check_100k(&opened, "OPEN")?;
    std::thread::sleep(Duration::from_millis(250));
    let before = sample_memory(s.pid())?;
    let (st, wall_ms) = s.send("TAB new")?;
    check_100k(&st, "TAB new")?;
    let tabs = num(&st, "tabs_open")?;
    if tabs != 2.0 {
        return Err(format!("TAB new: tabs_open = {tabs}, expected 2"));
    }
    std::thread::sleep(Duration::from_millis(250));
    let after = sample_memory(s.pid())?;
    let delta = (after.private_ws as f64 - before.private_ws as f64) / MB;
    add(rows, ctx, run, sc.name, "tab_delta_mb", "MB", delta, "private working set after one extra tab minus before (100,000 rows listed, same folder shared in the new tab)");
    add(rows, ctx, run, sc.name, "before_ws_mb", "MB", mb(before.private_ws), "private working set with one tab on 100,000 rows");
    add(rows, ctx, run, sc.name, "after_ws_mb", "MB", mb(after.private_ws), "private working set with two tabs (250 ms after TAB new)");
    add(rows, ctx, run, sc.name, "tab_new_wall_ms", "ms", wall_ms, "TAB new round trip (command write to status line)");
    add(rows, ctx, run, sc.name, "tabs_open", "tabs", tabs, "open tabs after TAB new");
    add(rows, ctx, run, sc.name, "rows", "rows", num(&st, "rows")?, "rows in the listed folder (still shared)");
    add(rows, ctx, run, sc.name, "painted_rows", "rows", num(&st, "painted_rows")?, "rows drawn in the last frame (visible rows only)");
    s.close();
    Ok(())
}

/// Phase 1C: open 9 extra tabs on 100,000 rows and sum the round trips of the
/// 9 `TAB new` commands (each includes its painted frame).
fn run_tabs_open_9_1c(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let mut s = HelperSession::start(ctx.app, "coredir")?;
    let (opened, _) = s.send(&format!("OPEN {}", folder_str(ctx, sc.set)))?;
    check_100k(&opened, "OPEN")?;
    std::thread::sleep(Duration::from_millis(200));
    let before = sample_memory(s.pid())?;
    let mut total_ms = 0.0;
    let mut tab_new_ms_max: f64 = 0.0;
    let mut st = opened;
    for i in 0..9 {
        let (r, wall_ms) = s.send("TAB new")?;
        if !r["error"].is_null() {
            return Err(format!("TAB new #{i}: error {}", r["error"]));
        }
        total_ms += wall_ms;
        tab_new_ms_max = tab_new_ms_max.max(wall_ms);
        st = r;
    }
    check_100k(&st, "tabs_open_9")?;
    let tabs = num(&st, "tabs_open")?;
    if tabs != 10.0 {
        return Err(format!("after 9 TAB new: tabs_open = {tabs}, expected 10"));
    }
    std::thread::sleep(Duration::from_millis(250));
    let after = sample_memory(s.pid())?;
    add(rows, ctx, run, sc.name, "tabs_open_ms", "ms", total_ms, "sum of the 9 TAB new round trips (command write to status line; each paints a frame), 10 tabs on 100,000 rows");
    add(rows, ctx, run, sc.name, "tab_new_ms_max", "ms", tab_new_ms_max, "slowest single TAB new round trip");
    add(rows, ctx, run, sc.name, "tabs_open", "tabs", tabs, "open tabs after 9 TAB new");
    add(rows, ctx, run, sc.name, "tabs_delta_mb", "MB", (after.private_ws as f64 - before.private_ws as f64) / MB, "private working set after 9 extra tabs minus before");
    add(rows, ctx, run, sc.name, "rows", "rows", num(&st, "rows")?, "rows in the listed folder");
    add(rows, ctx, run, sc.name, "painted_rows", "rows", num(&st, "painted_rows")?, "rows drawn in the last frame (visible rows only)");
    add(rows, ctx, run, sc.name, "visible_rows", "rows", num(&st, "visible_rows")?, "window capacity (1600x1000 DIPs)");
    s.close();
    Ok(())
}

/// Phase 1C: 50 open/close tab cycles. Each cycle opens a new tab (same blank
/// tab as the active one), loads 100,000 rows into it and closes it again;
/// the session starts and ends on the empty folder tab. Memory is sampled
/// before the first cycle and 500 ms after the last close.
fn run_tab_cycles_50_1c(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let mut s = HelperSession::start(ctx.app, "coredir")?;
    let folder = folder_str(ctx, sc.set);
    std::thread::sleep(Duration::from_millis(300));
    let before = sample_memory(s.pid())?;
    let t0 = Instant::now();
    for i in 0..50 {
        let (r, _) = s.send("TAB new")?;
        let tabs = num(&r, "tabs_open")?;
        if tabs != 2.0 {
            return Err(format!("cycle {i}: tabs_open after TAB new = {tabs}, expected 2"));
        }
        let (r, _) = s.send(&format!("OPEN {folder}"))?;
        check_100k(&r, &format!("cycle {i} OPEN"))?;
        let (r, _) = s.send("TAB close")?;
        let tabs = num(&r, "tabs_open")?;
        if tabs != 1.0 {
            return Err(format!("cycle {i}: tabs_open after TAB close = {tabs}, expected 1"));
        }
        if r["state"].as_str() != Some("none") || r["rows"].as_u64() != Some(0) {
            return Err(format!("cycle {i}: closing the extra tab did not return to the empty tab: {r}"));
        }
    }
    let cycles_ms = t0.elapsed().as_secs_f64() * 1000.0;
    std::thread::sleep(Duration::from_millis(500));
    let after = sample_memory(s.pid())?;
    let (st, _) = s.send("STATUS")?;
    let growth = (after.private_ws as f64 - before.private_ws as f64) / MB;
    add(rows, ctx, run, sc.name, "memory_growth_mb", "MB", growth, "private working set 500 ms after 50 open/close tab cycles minus before (each cycle loads and drops 100,000 rows)");
    add(rows, ctx, run, sc.name, "before_ws_mb", "MB", mb(before.private_ws), "private working set before the cycles (empty tab)");
    add(rows, ctx, run, sc.name, "after_ws_mb", "MB", mb(after.private_ws), "private working set 500 ms after the last close (empty tab)");
    add(rows, ctx, run, sc.name, "private_commit_mb", "MB", mb(after.private_commit), "private bytes (commit) after the cycles");
    add(rows, ctx, run, sc.name, "cycles", "cycles", 50.0, "open/load/close tab cycles");
    add(rows, ctx, run, sc.name, "cycles_ms", "ms", cycles_ms, "time for the 50 cycles (150 commands incl. 50 x 100,000-row loads)");
    add(rows, ctx, run, sc.name, "tabs_open", "tabs", num(&st, "tabs_open")?, "open tabs after the cycles (1)");
    add(rows, ctx, run, sc.name, "rows", "rows", num(&st, "rows")?, "rows in the active tab after the cycles (empty tab: 0)");
    add(rows, ctx, run, sc.name, "state", "state", if st["state"].as_str() == Some("none") { 0.0 } else { 1.0 }, "0 = session is back on the empty tab (state none)");
    s.close();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::check_100k;

    #[test]
    fn check_100k_requires_full_listing_and_no_error() {
        let ok: serde_json::Value = serde_json::from_str(r#"{"rows":100000,"error":null}"#).unwrap();
        assert!(check_100k(&ok, "OPEN").is_ok());
        let short: serde_json::Value = serde_json::from_str(r#"{"rows":6,"error":null}"#).unwrap();
        assert!(check_100k(&short, "OPEN").is_err());
        let missing: serde_json::Value = serde_json::from_str(r#"{"rows":0}"#).unwrap();
        assert!(check_100k(&missing, "STATUS").is_err());
        let failed: serde_json::Value =
            serde_json::from_str(r#"{"rows":100000,"error":"Access is denied"}"#).unwrap();
        assert!(check_100k(&failed, "cold metric").is_err());
    }
}
