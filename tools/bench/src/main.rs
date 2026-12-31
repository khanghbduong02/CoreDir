//! coredir-bench: data generator, scenarios, CSV, Markdown report and gate checks.

mod baseline;
mod compare;
mod csv;
mod data;
mod gate;
mod phase1;
mod phase2;
mod phase2c;
mod phase2d;
mod phase3;
mod proto;
mod report;
mod scenarios;
mod sysinfo;

use std::path::PathBuf;

fn usage() {
    println!(
        "coredir-bench - CoreDir benchmark tool\n\
\n\
USAGE:\n\
  coredir-bench gen [--data <dir>] [--force]\n\
      Create the test data sets (empty, 1k, 10k, 100k, 2k-photos, 1m, live).\n\
  coredir-bench list\n\
      List scenarios and gate limits.\n\
  coredir-bench run --target coredir [--phase 1a|1b|1c|1d|1e|1f|2a|2b|2c|2d] [--out <csv>] [--runs N]\n\
                    [--data <dir>] [--app <exe>] [--baseline-dir <dir>]\n\
                    [--scenarios a,b,c] [--append]\n\
      Run CoreDir scenarios (default: 5 runs, median is used by gate/report).\n\
      --phase 1a: Phase 1A scenarios (idle-empty, open-empty-cold), coredir.exe.\n\
      --phase 1b: Phase 1B scenarios (open-100k-warm, open-100k-cold,\n\
                  ram-100k, scroll-100k), coredir.exe.\n\
      --phase 1c: Phase 1C scenarios (empty-window, tab-extra-ram,\n\
                  tabs-open-9, tab-cycles-50), coredir.exe.\n\
      --phase 1d: Phase 1D scenarios (icon-cache, menu-20, menu-hang,\n\
                  photos-5k-warm), coredir.exe.\n\
      --phase 1e: Phase 1E scenarios (copy-10k, copy-large, delete-20k,\n\
                  kill-safety), coredir.exe.\n\
      --phase 1f (default): Phase 1F scenario (helper-idle), coredir.exe --helper.\n\
      --phase 2a: Phase 2A scenarios (index-query-5m, index-build-100k,\n\
                  index-build-1m, index-build-1m-admin, index-live,\n\
                  index-autocomplete, index-startup, index-health), name index.\n\
                  index-build-1m runs a full scan without admin and must run in a\n\
                  normal shell; index-build-1m-admin reads the NTFS MFT and must\n\
                  run in an elevated shell (each skips in the other shell).\n\
                  index-live watches data/live with ReadDirectoryChangesW, then\n\
                  catches up from the USN journal; needs no admin.\n\
                  index-autocomplete completes folders on the cached 5,000,000-name\n\
                  index through ADDRTYPE (30 ms debounce + completion + paint);\n\
                  index-startup checks start-up catch-up and watch on the live\n\
                  snapshot; index-health checks INDEXSTATUS, bad-version report,\n\
                  INDEXREBUILD and UI pings during the rebuild.\n\
      --phase 2b: Phase 2B scenarios (index-filter-5m, search-ui): filter\n\
                  queries on the 5,000,000-name index, and the app search box\n\
                  (type-as-you-go results, 10,000-hit list RAM, history/pins).\n\
      --phase 2c: Phase 2C scenarios (preview-image, preview-formats,\n\
                  preview-text, preview-video, preview-pdf, preview-cycles,\n\
                  preview-idle): preview pane of coredir.exe and the preview\n\
                  helper coredir-preview.exe (started on demand).\n\
      --phase 2d: Phase 2D scenarios (archive-open, archive-extract,\n\
                  archive-corrupt, archive-checks): archives opened as folders\n\
                  in coredir.exe (fixtures made under target/bench-archive).\n\
      Phase 0 (proto-list) is retired: its scenarios no longer run; the saved\n\
      results and the Phase 0 gate over bench-results/phase0-core-runs.csv stay.\n\
  coredir-bench baseline [--data <dir>] [--out <csv>] [--runs N] [--scenarios a,b,c]\n\
      Measure Explorer (and rustyfiles / Files when installed).\n\
      Opens real File Explorer windows on the visible desktop.\n\
      Default output: bench-results/phase0-baseline.csv\n\
  coredir-bench report --csv <csv> [--out <md>] [--title <title>] [--baseline-dir <dir>]\n\
      Write a Markdown summary table from a results CSV, with File Explorer\n\
      and rustyfiles comparison columns and a comparison section.\n\
  coredir-bench gate [--csv <csv|dir>] [--phase 0|1a|1b|1c|1d|1e|1f|2a|2b|2c|2d|1] [--min-runs 5]\n\
                    [--baseline-dir <dir>]\n\
      Check a phase gate. Exit codes: 0 PASS, 3 PASS WITH WORK, 1 STOP, 2 error.\n\
      Prints the comparison with saved File Explorer and rustyfiles baselines.\n\
      --phase 1 checks every Phase 1 number from the six phase CSVs in the\n\
      results folder (default bench-results; pass --csv <dir> to change it).\n\
      Default phase: 1f.\n\
\n\
Comparison: run, report and gate always show File Explorer and rustyfiles\n\
medians from saved baseline CSVs in --baseline-dir (default: bench-results).\n\
A missing baseline is shown as \"not measured\"; other apps are never re-run.\n\
No interference: CoreDir run uses off-screen helper windows (no focus change,\n\
no pointer or keyboard input). report and gate only read CSV files.\n\
`baseline` opens real File Explorer windows on the visible desktop.\n\
\n\
Run from the repository root."
    );
}

struct Flags {
    map: std::collections::HashMap<String, Vec<String>>,
}

impl Flags {
    fn parse(args: &[String], value_flags: &[&str], bool_flags: &[&str]) -> Result<Self, String> {
        let mut map: std::collections::HashMap<String, Vec<String>> = std::collections::HashMap::new();
        let mut i = 0;
        while i < args.len() {
            let a = &args[i];
            if !a.starts_with("--") {
                return Err(format!("unexpected argument: {a}"));
            }
            if bool_flags.contains(&a.as_str()) {
                map.entry(a.clone()).or_default().push("true".into());
                i += 1;
            } else if value_flags.contains(&a.as_str()) {
                let v = args.get(i + 1).ok_or_else(|| format!("{a} needs a value"))?;
                map.entry(a.clone()).or_default().push(v.clone());
                i += 2;
            } else {
                return Err(format!("unknown flag: {a}"));
            }
        }
        Ok(Self { map })
    }
    fn get(&self, k: &str) -> Option<&str> {
        self.map.get(k).and_then(|v| v.last()).map(|s| s.as_str())
    }
    fn has(&self, k: &str) -> bool {
        self.map.contains_key(k)
    }
}

fn default_out(name: &str) -> PathBuf {
    PathBuf::from("bench-results").join(name)
}

fn cmd_gen(args: &[String]) -> i32 {
    let f = match Flags::parse(args, &["--data"], &["--force"]) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("gen: {e}");
            return 2;
        }
    };
    let root = f.get("--data").map(PathBuf::from).unwrap_or_else(data::default_data_dir);
    match data::ensure_data(&root, f.has("--force")) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("gen: {e}");
            1
        }
    }
}

fn cmd_list() -> i32 {
    for (title, table) in [
        ("Phase 0 scenarios (proto-list, RETIRED: metadata only, no runs):", scenarios::PHASE0),
        ("Phase 1A scenarios (target: coredir / coredir.exe):", scenarios::PHASE1A),
        ("Phase 1B scenarios (target: coredir / coredir.exe):", scenarios::PHASE1B),
        ("Phase 1C scenarios (target: coredir / coredir.exe):", scenarios::PHASE1C),
        ("Phase 1D scenarios (target: coredir / coredir.exe):", phase1::PHASE1D),
        ("Phase 1E scenarios (target: coredir / coredir.exe):", phase1::PHASE1E),
        ("Phase 1F scenarios (target: coredir / coredir.exe --helper):", phase1::PHASE1F),
        ("Phase 2A scenarios (name index, coredir-bench):", phase2::PHASE2A),
        ("Phase 2B scenarios (search filters and the app search box, coredir / coredir-bench):", phase2::PHASE2B),
        ("Phase 2C scenarios (preview pane and preview helper, coredir / coredir-preview / coredir-bench):", phase2c::PHASE2C),
        ("Phase 2D scenarios (archives: browse, extract, corrupt archive, safety checks):", phase2d::PHASE2D),
        ("Phase 3A scenarios (content search helper, 100,000 documents):", phase3::PHASE3A),
        ("Phase 3B scenarios (file versions):", phase3::PHASE3B),
        ("Phase 3C scenarios (delete vault):", phase3::PHASE3C),
        ("Phase 3D scenarios (sync and backup jobs):", phase3::PHASE3D),
    ] {
        println!("{title}");
        for (i, s) in table.iter().enumerate() {
            println!("  {}. {} - {}", i + 1, s.name, s.title);
            for g in s.gates {
                let lim = match (g.min, g.limit_pass_with_work) {
                    (Some(m), _) if g.limit.is_infinite() => format!(">= {} {}", m, g.unit),
                    (Some(m), _) => format!("{}..{} {}", m, g.limit, g.unit),
                    (None, Some(w)) => format!("<= {} {} (full pass); <= {} {} (pass with work)", g.limit, g.unit, w, g.unit),
                    (None, None) => format!("<= {} {}", g.limit, g.unit),
                };
                println!("       GATE `{}`: {} [{}]", g.metric, lim, g.label);
            }
        }
        println!();
    }
    println!("Explorer baseline scenarios (target: explorer):");
    for (name, set, count) in baseline::EXPLORER_SCENARIOS {
        println!("  {name} - opens data/{set} ({count} items)");
    }
    0
}

fn cmd_run(args: &[String]) -> i32 {
    let f = match Flags::parse(
        args,
        &[
            "--target", "--phase", "--out", "--runs", "--data", "--app", "--scenarios",
            "--baseline-dir",
        ],
        &["--append"],
    ) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("run: {e}");
            return 2;
        }
    };
    let target = f.get("--target").unwrap_or("coredir");
    if target != "coredir" {
        eprintln!("run: --target must be coredir (use `baseline` for Explorer/rustyfiles/Files)");
        return 2;
    }
    let phase = f.get("--phase").unwrap_or("1f").to_ascii_lowercase();
    let phase_name = match phase.as_str() {
        "1a" => "1a",
        "1b" => "1b",
        "1c" => "1c",
        "1d" => "1d",
        "1e" => "1e",
        "1f" => "1f",
        "2a" => "2a",
        "2b" => "2b",
        "2c" => "2c",
        "2d" => "2d",
        "3a" => "3a",
        "3b" => "3b",
        "3c" => "3c",
        "3d" => "3d",
        "0" => {
            eprintln!("run: Phase 0 scenarios are retired: proto-list was removed in Phase 1B; the saved results are in bench-results/phase0-*");
            return 2;
        }
        other => {
            eprintln!("run: unknown --phase '{other}' (use 1a, 1b, 1c, 1d, 1e, 1f, 2a, 2b, 2c, 2d, 3a, 3b, 3c or 3d)");
            return 2;
        }
    };
    let runs: u32 = f.get("--runs").and_then(|s| s.parse().ok()).unwrap_or(5);
    if runs == 0 {
        eprintln!("run: --runs must be at least 1");
        return 2;
    }
    let data_dir = f.get("--data").map(PathBuf::from).unwrap_or_else(data::default_data_dir);
    let baseline_dir = f
        .get("--baseline-dir")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("bench-results"));
    let out = f.get("--out").map(PathBuf::from).unwrap_or_else(|| {
        default_out(match phase_name {
            "3d" => "phase3d-runs.csv",
            "3c" => "phase3c-runs.csv",
            "3b" => "phase3b-runs.csv",
            "3a" => "phase3a-runs.csv",
            "2d" => "phase2d-runs.csv",
            "2c" => "phase2c-runs.csv",
            "2b" => "phase2b-runs.csv",
            "2a" => "phase2a-runs.csv",
            "1f" => "phase1f-runs.csv",
            "1e" => "phase1e-runs.csv",
            "1d" => "phase1d-runs.csv",
            "1c" => "phase1c-runs.csv",
            "1b" => "phase1b-runs.csv",
            _ => "phase1a-runs.csv",
        })
    });
    let filter: Vec<String> = f
        .get("--scenarios")
        .map(|s| s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect())
        .unwrap_or_default();

    let app = match proto::resolve_app(f.get("--app")) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("run: {e}");
            return 2;
        }
    };
    let info = match sysinfo::collect() {
        Ok(i) => i,
        Err(e) => {
            eprintln!("run: system info failed: {e}");
            return 2;
        }
    };
    let pc = info.pc_string();
    let date = csv::utc_now_iso();
    let version = format!("coredir {}", env!("CARGO_PKG_VERSION"));
    let ctx = scenarios::Ctx {
        app: &app,
        data: &data_dir,
        version: &version,
        pc: &pc,
        date: &date,
    };
    println!("target: coredir ({})", app.display());
    println!("phase: {phase_name}");
    println!("pc: {pc}");
    println!("runs: {runs}");
    let result = match phase_name {
        "3d" => phase3::run_app_3d(&ctx, runs, &filter, true),
        "3c" => phase3::run_app_3c(&ctx, runs, &filter, true),
        "3b" => phase3::run_app_3b(&ctx, runs, &filter, true),
        "3a" => phase3::run_app_3a(&ctx, runs, &filter, true),
        "2d" => phase2d::run_app_2d(&ctx, runs, &filter, true),
        "2c" => phase2c::run_app_2c(&ctx, runs, &filter, true),
        "2b" => phase2::run_app_2b(&ctx, runs, &filter, true),
        "2a" => phase2::run_app_2a(&ctx, runs, &filter, true),
        "1f" => phase1::run_app_1f(&ctx, runs, &filter, true),
        "1e" => phase1::run_app_1e(&ctx, runs, &filter, true),
        "1d" => phase1::run_app_1d(&ctx, runs, &filter, true),
        "1c" => scenarios::run_app_1c(&ctx, runs, &filter, true),
        "1b" => scenarios::run_app_1b(&ctx, runs, &filter, true),
        _ => scenarios::run_app(&ctx, runs, &filter, true),
    };
    let rows = match result {
        Ok(r) => r,
        Err(e) => {
            eprintln!("run: {e}");
            return 1;
        }
    };
    let res = if f.has("--append") {
        csv::append_rows(&out, &rows)
    } else {
        csv::write_rows(&out, &rows)
    };
    match res {
        Ok(()) => {
            println!("run: wrote {} rows to {}", rows.len(), out.display());
            let baselines = compare::load(&baseline_dir);
            if baselines.is_empty() {
                println!(
                    "comparison: no baseline CSV in {} (File Explorer and rustyfiles: not measured)",
                    baseline_dir.display()
                );
            } else {
                compare::print_comparison(&rows, &baselines);
            }
            0
        }
        Err(e) => {
            eprintln!("run: {e}");
            1
        }
    }
}

fn cmd_baseline(args: &[String]) -> i32 {
    let f = match Flags::parse(
        args,
        &["--data", "--out", "--runs", "--scenarios"],
        &[],
    ) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("baseline: {e}");
            return 2;
        }
    };
    let runs: u32 = f.get("--runs").and_then(|s| s.parse().ok()).unwrap_or(5);
    let data_dir = f.get("--data").map(PathBuf::from).unwrap_or_else(data::default_data_dir);
    let out = f.get("--out").map(PathBuf::from).unwrap_or_else(|| default_out("phase0-baseline.csv"));
    println!(
        "baseline: this opens real File Explorer windows on the visible desktop (Shell.Application); it does not move the pointer.\n\
         baseline: for comparison without touching the screen, use `report` or `gate` (saved baseline CSVs)."
    );
    let filter: Vec<String> = f
        .get("--scenarios")
        .map(|s| s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect())
        .unwrap_or_default();
    let info = match sysinfo::collect() {
        Ok(i) => i,
        Err(e) => {
            eprintln!("baseline: system info failed: {e}");
            return 2;
        }
    };
    let pc = info.pc_string();
    let date = csv::utc_now_iso();
    let mut rows = match baseline::run_explorer_baseline(&data_dir, runs, &filter, &pc, &date, &info) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("baseline: explorer: {e}");
            return 1;
        }
    };
    let mut missing: Vec<&str> = Vec::new();
    for product in ["rustyfiles", "files"] {
        match baseline::find_installed(product) {
            Some(p) => {
                eprintln!(
                    "baseline: {product} found at {p}, but the bench does not automate other apps (it takes the desktop); saved baselines are used for comparison (rustyfiles: bench-results/phase1e-baseline-rustyfiles.csv)"
                );
                missing.push(product);
            }
            None => missing.push(product),
        }
    }
    rows.extend(baseline::not_installed_rows(
        &missing,
        &pc,
        &date,
        "not installed on this PC; baseline not measured (install the app on the test PC and add a runner)",
    ));
    match csv::write_rows(&out, &rows) {
        Ok(()) => {
            println!("baseline: wrote {} rows to {}", rows.len(), out.display());
            0
        }
        Err(e) => {
            eprintln!("baseline: {e}");
            1
        }
    }
}

fn cmd_report(args: &[String]) -> i32 {
    let f = match Flags::parse(args, &["--csv", "--out", "--title", "--baseline-dir"], &[]) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("report: {e}");
            return 2;
        }
    };
    let csv_path = match f.get("--csv") {
        Some(p) => PathBuf::from(p),
        None => {
            eprintln!("report: --csv is required");
            return 2;
        }
    };
    let out = f.get("--out").map(PathBuf::from).unwrap_or_else(|| default_out("phase0-core.md"));
    let title = f.get("--title").unwrap_or("CoreDir Phase 0 benchmark results");
    let title = title.replace("\\n", " ");
    let baseline_dir = f
        .get("--baseline-dir")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("bench-results"));
    match report::write_report(&csv_path, &out, &title, &baseline_dir) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("report: {e}");
            1
        }
    }
}

fn cmd_gate(args: &[String]) -> i32 {
    let f = match Flags::parse(args, &["--csv", "--phase", "--min-runs", "--baseline-dir"], &[]) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("gate: {e}");
            return 2;
        }
    };
    let phase = f.get("--phase").unwrap_or("1f").to_ascii_lowercase();
    let csv_path = f
        .get("--csv")
        .map(PathBuf::from)
        .unwrap_or_else(|| match phase.as_str() {
            "1" => PathBuf::from("bench-results"),
            "3d" => default_out("phase3d-runs.csv"),
            "3c" => default_out("phase3c-runs.csv"),
            "3b" => default_out("phase3b-runs.csv"),
            "3a" => default_out("phase3a-runs.csv"),
            "2d" => default_out("phase2d-runs.csv"),
            "2c" => default_out("phase2c-runs.csv"),
            "2b" => default_out("phase2b-runs.csv"),
            "2a" => default_out("phase2a-runs.csv"),
            "1a" => default_out("phase1a-runs.csv"),
            "1b" => default_out("phase1b-runs.csv"),
            "1c" => default_out("phase1c-runs.csv"),
            "1d" => default_out("phase1d-runs.csv"),
            "1e" => default_out("phase1e-runs.csv"),
            "1f" => default_out("phase1f-runs.csv"),
            _ => default_out("phase0-core-runs.csv"),
        });
    let min_runs: usize = f.get("--min-runs").and_then(|s| s.parse().ok()).unwrap_or(5);
    let baseline_dir = f
        .get("--baseline-dir")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("bench-results"));
    gate::cmd_gate(&csv_path, min_runs, &phase, &baseline_dir)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first() else {
        usage();
        std::process::exit(2);
    };
    let rest = &args[1..];
    let code = match cmd.as_str() {
        "gen" => cmd_gen(rest),
        "list" => cmd_list(),
        "run" => cmd_run(rest),
        "baseline" => cmd_baseline(rest),
        "report" => cmd_report(rest),
        "gate" => cmd_gate(rest),
        "help" | "--help" | "-h" => {
            usage();
            0
        }
        other => {
            eprintln!("unknown command: {other}\n");
            usage();
            2
        }
    };
    std::process::exit(code);
}

