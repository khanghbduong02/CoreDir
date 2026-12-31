//! Comparison with saved baselines: File Explorer and rustyfiles.
//!
//! `run`, `report` and `gate` always show how CoreDir compares with the two
//! reference file managers. Baselines are read from saved CSV files (targets
//! `explorer` and `rustyfiles`) in the baseline folder (`--baseline-dir`,
//! default `bench-results`); the bench never re-runs another app's UI
//! automation. A missing baseline is shown as "not measured".

use crate::csv::{median, read_rows, round, Row};
use crate::phase1::{PHASE1D, PHASE1E, PHASE1F};
use crate::phase2::PHASE2A;
use crate::phase2d::PHASE2D;
use crate::scenarios::{ScenarioDef, PHASE0, PHASE1A, PHASE1B, PHASE1C};
use std::collections::BTreeMap;
use std::path::Path;

pub const TARGET_EXPLORER: &str = "explorer";
pub const TARGET_RUSTYFILES: &str = "rustyfiles";

#[derive(Clone, Debug)]
pub struct BaselineValue {
    pub median: f64,
    pub runs: usize,
    pub version: String,
    pub file: String,
    pub date: String,
}

#[derive(Clone, Debug, Default)]
pub struct Baselines {
    values: BTreeMap<(String, String, String), BaselineValue>,
    /// Baseline CSV files that were read.
    pub files: Vec<String>,
    /// Baseline CSV files with at least one row whose note starts with "PARTIAL".
    pub partial_files: Vec<String>,
}

impl Baselines {
    /// Baseline for a CoreDir scenario and metric. Explorer opens a folder with
    /// one scenario name (`open-100k`), so the CoreDir open and memory scenarios
    /// on the same data set use that Explorer row.
    pub fn get(&self, target: &str, scenario: &str, metric: &str) -> Option<&BaselineValue> {
        if let Some(v) = self
            .values
            .get(&(target.to_string(), scenario.to_string(), metric.to_string()))
        {
            return Some(v);
        }
        if target == TARGET_EXPLORER {
            let alias = match scenario {
                "open-100k-warm" | "open-100k-cold" | "ram-100k" => Some("open-100k"),
                "open-empty-cold" | "idle-empty" => Some("open-empty"),
                _ => None,
            };
            if let Some(a) = alias {
                return self
                    .values
                    .get(&(target.to_string(), a.to_string(), metric.to_string()));
            }
        }
        None
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// True when the baseline came from a CSV that has a `PARTIAL` note.
    pub fn is_partial(&self, file: &str) -> bool {
        self.partial_files.iter().any(|f| f == file)
    }

    /// Distinct versions recorded for one target, sorted.
    pub fn versions(&self, target: &str) -> Vec<String> {
        let mut v: Vec<String> = self
            .values
            .iter()
            .filter(|((t, _, _), _)| t == target)
            .map(|(_, b)| b.version.clone())
            .filter(|s| !s.is_empty())
            .collect();
        v.sort();
        v.dedup();
        v
    }
}

fn is_baseline_target(target: &str) -> bool {
    target == TARGET_EXPLORER || target == TARGET_RUSTYFILES
}

/// Metrics that can be compared: durations in ms and memory in MB.
pub fn comparable(unit: &str) -> bool {
    unit == "ms" || unit == "MB"
}

/// True when the metric is a gate metric in one of the scenario tables. Internal
/// bench timings (`wall_ms`, `frame_ms`, ...) are not compared.
pub fn is_gate_metric(scenario: &str, metric: &str) -> bool {
    let tables: [&[ScenarioDef]; 9] = [
        PHASE0, PHASE1A, PHASE1B, PHASE1C, PHASE1D, PHASE1E, PHASE1F, PHASE2A, PHASE2D,
    ];
    tables.iter().any(|t| {
        t.iter()
            .any(|s| s.name == scenario && s.gates.iter().any(|g| g.metric == metric))
    })
}

/// Round for display: one decimal for ms, two for MB.
pub fn fmt_value(v: f64, unit: &str) -> String {
    let decimals = if unit == "MB" { 2 } else { 1 };
    format!("{} {}", round(v, decimals), unit)
}

/// "6.43x faster" (ms) or "10.8x lower" (MB) when CoreDir is better, else
/// "0.80x slower" / "0.50x higher". None when a value is not positive.
pub fn ratio_text(core: f64, other: f64, unit: &str) -> Option<String> {
    if core <= 0.0 || other <= 0.0 {
        return None;
    }
    let (better, worse) = if unit == "MB" {
        ("lower", "higher")
    } else {
        ("faster", "slower")
    };
    let ratio = other / core;
    if ratio >= 1.0 {
        Some(format!("{:.2}x {better}", ratio))
    } else {
        Some(format!("{:.2}x {worse}", 1.0 / ratio))
    }
}

/// Build the baseline table from (file name, rows) pairs. Runs of one file are
/// grouped per target, scenario and metric and reduced to a median. When the
/// same baseline is in more than one file, the newest date wins.
fn build_from(sources: Vec<(String, Vec<Row>)>) -> Baselines {
    let mut out = Baselines::default();
    let mut per_file: BTreeMap<(String, String, String, String), (Vec<f64>, String, String)> =
        BTreeMap::new();
    for (file, rows) in sources {
        for r in rows {
            if !is_baseline_target(&r.target) || r.scenario == "status" || r.metric == "installed" {
                continue;
            }
            let key = (file.clone(), r.target.clone(), r.scenario.clone(), r.metric.clone());
            let e = per_file
                .entry(key)
                .or_insert_with(|| (Vec::new(), String::new(), String::new()));
            e.0.push(r.value);
            if r.date > e.1 {
                e.1 = r.date.clone();
                e.2 = r.version.clone();
            }
            if r.note.starts_with("PARTIAL") && !out.partial_files.contains(&file) {
                out.partial_files.push(file.clone());
            }
        }
    }
    for ((file, target, scenario, metric), (vals, date, version)) in per_file {
        let Some(med) = median(&vals) else {
            continue;
        };
        let key = (target, scenario, metric);
        let newer = out
            .values
            .get(&key)
            .map_or(true, |old| date > old.date || (date == old.date && file >= old.file));
        if newer {
            out.values.insert(
                key,
                BaselineValue { median: med, runs: vals.len(), version, file: file.clone(), date },
            );
        }
    }
    out
}

/// Read every `*baseline*.csv` in `dir` and keep the rows of the baseline
/// targets. Files that cannot be parsed are skipped.
pub fn load(dir: &Path) -> Baselines {
    let mut files: Vec<String> = Vec::new();
    let mut sources: Vec<(String, Vec<Row>)> = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Baselines::default();
    };
    let mut paths: Vec<std::path::PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .map_or(false, |e| e.eq_ignore_ascii_case("csv"))
        })
        .collect();
    paths.sort();
    for path in paths {
        let Some(name) = path.file_name().and_then(|n| n.to_str()).map(|s| s.to_string()) else {
            continue;
        };
        if !name.to_ascii_lowercase().contains("baseline") {
            continue;
        }
        let Ok(rows) = read_rows(&path) else {
            continue;
        };
        if rows.iter().any(|r| is_baseline_target(&r.target)) {
            files.push(name.clone());
            sources.push((name, rows));
        }
    }
    let mut b = build_from(sources);
    b.files = files;
    b
}

/// One CoreDir timing or memory metric of a results CSV.
pub struct CoreValue {
    pub scenario: String,
    pub metric: String,
    pub unit: String,
    pub median: f64,
    pub runs: usize,
}

/// Medians of the CoreDir rows in `rows` for timing (ms) and memory (MB)
/// metrics, sorted by scenario and metric. Negative values (-1 = not reported)
/// are skipped.
pub fn coredir_groups(rows: &[Row]) -> Vec<CoreValue> {
    let mut map: BTreeMap<(String, String), (String, Vec<f64>)> = BTreeMap::new();
    for r in rows {
        if r.target != "coredir"
            || !comparable(&r.unit)
            || !is_gate_metric(&r.scenario, &r.metric)
        {
            continue;
        }
        let e = map
            .entry((r.scenario.clone(), r.metric.clone()))
            .or_insert_with(|| (r.unit.clone(), Vec::new()));
        e.1.push(r.value);
    }
    map.into_iter()
        .filter_map(|((scenario, metric), (unit, vals))| {
            let med = median(&vals)?;
            if med < 0.0 {
                return None;
            }
            Some(CoreValue { scenario, metric, unit, median: med, runs: vals.len() })
        })
        .collect()
}

/// Print the comparison lines for the gate and run output. A partial baseline
/// is marked `PARTIAL`; when saved baselines exist but none match these
/// scenarios, one `not measured` line is printed. Nothing is printed when no
/// baseline CSV was loaded at all.
pub fn print_comparison(rows: &[Row], baselines: &Baselines) {
    if baselines.is_empty() {
        return;
    }
    let mut printed = false;
    for g in coredir_groups(rows) {
        let ex = baselines.get(TARGET_EXPLORER, &g.scenario, &g.metric);
        let rf = baselines.get(TARGET_RUSTYFILES, &g.scenario, &g.metric);
        if ex.is_none() && rf.is_none() {
            continue;
        }
        if !printed {
            println!("  Comparison with saved baselines (medians from CSV files, not re-run):");
            printed = true;
        }
        let mut parts = vec![format!("CoreDir {} (n={})", fmt_value(g.median, &g.unit), g.runs)];
        for (label, b) in [("File Explorer", ex), ("rustyfiles", rf)] {
            match b {
                Some(b) => {
                    let partial = if baselines.is_partial(&b.file) { ", PARTIAL" } else { "" };
                    let ratio = ratio_text(g.median, b.median, &g.unit)
                        .map(|t| format!(", CoreDir {t}"))
                        .unwrap_or_default();
                    parts.push(format!(
                        "{label} {} (n={}{partial}{ratio})",
                        fmt_value(b.median, &g.unit),
                        b.runs
                    ));
                }
                None => parts.push(format!("{label} not measured")),
            }
        }
        println!("    {} / {}: {}", g.scenario, g.metric, parts.join(" | "));
    }
    if !printed {
        println!(
            "  Comparison with saved baselines: File Explorer and rustyfiles not measured for these scenarios"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(target: &str, scenario: &str, metric: &str, value: f64, date: &str, note: &str) -> Row {
        let unit = if metric == "ok" {
            "bool"
        } else if metric.ends_with("_mb") {
            "MB"
        } else {
            "ms"
        };
        Row {
            date: date.into(),
            run: 1,
            target: target.into(),
            version: if target == "explorer" { "explorer.exe 1".into() } else { "rustyfiles 1".into() },
            scenario: scenario.into(),
            metric: metric.into(),
            unit: unit.into(),
            value,
            pc: String::new(),
            note: note.into(),
        }
    }

    #[test]
    fn baseline_medians_and_newest_file_wins() {
        let old = vec![
            row("explorer", "copy-10k", "copy_ms", 100.0, "2026-12-24T00:00:00Z", ""),
            row("explorer", "copy-10k", "copy_ms", 300.0, "2026-12-24T00:00:00Z", ""),
            // Status rows and CoreDir rows are not baselines.
            row("rustyfiles", "status", "installed", 0.0, "2026-12-24T00:00:00Z", ""),
            row("coredir", "copy-10k", "copy_ms", 50.0, "2026-12-24T00:00:00Z", ""),
        ];
        let new = vec![
            row("explorer", "copy-10k", "copy_ms", 60.0, "2026-12-25T00:00:00Z", ""),
            row("explorer", "copy-10k", "copy_ms", 80.0, "2026-12-25T00:00:00Z", ""),
            row("rustyfiles", "copy-10k", "copy_ms", 500.0, "2026-12-25T00:00:00Z", "PARTIAL: 1 run"),
        ];
        let b = build_from(vec![
            ("old.csv".into(), old),
            ("new.csv".into(), new),
            // An older measurement in a later file must not win.
            (
                "old2.csv".into(),
                vec![row("explorer", "copy-10k", "copy_ms", 999.0, "2026-12-23T00:00:00Z", "")],
            ),
        ]);
        let ex = b.get("explorer", "copy-10k", "copy_ms").unwrap();
        assert_eq!(ex.median, 70.0);
        assert_eq!(ex.runs, 2);
        assert_eq!(ex.file, "new.csv");
        assert!(b.get("coredir", "copy-10k", "copy_ms").is_none());
        assert!(b.get("rustyfiles", "status", "installed").is_none());
        let rf = b.get("rustyfiles", "copy-10k", "copy_ms").unwrap();
        assert_eq!(rf.median, 500.0);
        assert_eq!(rf.runs, 1);
        assert_eq!(b.partial_files, vec!["new.csv".to_string()]);
        assert_eq!(b.versions("explorer"), vec!["explorer.exe 1".to_string()]);
        assert!(b.get("rustyfiles", "copy-large", "copy_ms").is_none());
    }

    #[test]
    fn ratio_text_faster_slower_and_memory() {
        assert_eq!(ratio_text(100.0, 500.0, "ms").unwrap(), "5.00x faster");
        assert_eq!(ratio_text(500.0, 100.0, "ms").unwrap(), "5.00x slower");
        assert_eq!(ratio_text(19.2, 192.0, "MB").unwrap(), "10.00x lower");
        assert_eq!(ratio_text(40.0, 20.0, "MB").unwrap(), "2.00x higher");
        assert_eq!(ratio_text(0.0, 10.0, "ms"), None);
        // 4809.9 vs 5064.0 -> CoreDir a little faster than rustyfiles.
        assert_eq!(ratio_text(4809.9, 5063.975, "ms").unwrap(), "1.05x faster");
        // CoreDir rows: timing and memory only, negative values skipped.
        let rows = vec![
            row("coredir", "copy-10k", "copy_ms", 10.0, "", ""),
            row("coredir", "copy-10k", "copy_ms", 20.0, "", ""),
            row("coredir", "copy-10k", "ok", 1.0, "", ""),
            // Internal bench timing, not a gate metric: not compared.
            row("coredir", "copy-10k", "wall_ms", 12.0, "", ""),
        ];
        let groups = coredir_groups(&rows);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].median, 15.0);
        assert_eq!(groups[0].runs, 2);
        // Explorer measures open-100k; CoreDir open and memory scenarios reuse it.
        let b = build_from(vec![(
            "p0.csv".into(),
            vec![row("explorer", "open-100k", "open_ms", 534.0, "2026-12-24T00:00:00Z", "")],
        )]);
        assert_eq!(
            b.get("explorer", "open-100k-warm", "open_ms").map(|v| v.median),
            Some(534.0)
        );
        assert_eq!(
            b.get("explorer", "ram-100k", "open_ms").map(|v| v.median),
            Some(534.0)
        );
        assert!(b.get("rustyfiles", "open-100k-warm", "open_ms").is_none());
    }
}
