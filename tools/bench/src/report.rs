//! Markdown report rendering from a results CSV.

use crate::compare::{self, BaselineValue};
use crate::csv::{median, read_rows, round, utc_now_iso};
use crate::phase1::{PHASE1D, PHASE1E, PHASE1F};
use crate::phase2::{PHASE2A, PHASE2B};
use crate::phase2c::PHASE2C;
use crate::phase2d::PHASE2D;
use crate::phase3::{PHASE3A, PHASE3B, PHASE3C, PHASE3D};
use crate::scenarios::{PHASE0, PHASE1A, PHASE1B, PHASE1C};
use std::collections::BTreeMap;
use std::path::Path;

struct Group {
    target: String,
    version: String,
    scenario: String,
    metric: String,
    unit: String,
    values: Vec<f64>,
    note: String,
}

/// One gate check for the report: inclusive range (`min..=full`) or an upper
/// limit, with an optional "pass with work" ceiling.
struct GateCheck {
    min: Option<f64>,
    full: f64,
    work: Option<f64>,
    /// Phase 1D/1E/1F: a negative value means "not reported" and must fail.
    nonneg: bool,
}

/// Gate label and limits for a report row. Scenario names overlap between
/// phases (`open-100k-warm`, `ram-100k` exist in Phase 0 and Phase 1B), so
/// the version picks the table: `proto-list` versions use the Phase 0
/// metadata, `coredir` versions use Phase 1B when the scenario is there and
/// Phase 1A otherwise.
fn gate_text(scenario: &str, metric: &str, version: &str) -> (String, Option<GateCheck>) {
    let (table, nonneg): (&[crate::scenarios::ScenarioDef], bool) = if version.starts_with("proto-list") {
        (PHASE0, false)
    } else if PHASE3A.iter().chain(PHASE3B).chain(PHASE3C).chain(PHASE3D).any(|s| s.name == scenario) {
        (PHASE3A, true)
    } else if PHASE2D.iter().any(|s| s.name == scenario) {
        (PHASE2D, true)
    } else if PHASE2A.iter().any(|s| s.name == scenario) {
        (PHASE2A, true)
    } else if PHASE2C.iter().any(|s| s.name == scenario) {
        (PHASE2C, true)
    } else if PHASE2B.iter().any(|s| s.name == scenario) {
        (PHASE2B, true)
    } else if PHASE1F.iter().any(|s| s.name == scenario) {
        (PHASE1F, true)
    } else if PHASE1E.iter().any(|s| s.name == scenario) {
        (PHASE1E, true)
    } else if PHASE1D.iter().any(|s| s.name == scenario) {
        (PHASE1D, true)
    } else if PHASE1C.iter().any(|s| s.name == scenario) {
        (PHASE1C, false)
    } else if PHASE1B.iter().any(|s| s.name == scenario) {
        (PHASE1B, false)
    } else {
        (PHASE1A, false)
    };
    for sc in table {
        if sc.name != scenario {
            continue;
        }
        for g in sc.gates {
            if g.metric != metric {
                continue;
            }
            let text = match (g.min, g.limit_pass_with_work) {
                (Some(m), _) if g.limit.is_infinite() => format!(">= {} {}", m, g.unit),
                (Some(m), _) => format!("{}..{} {}", m, g.limit, g.unit),
                (None, Some(w)) => format!(
                    "<= {} {} full pass; <= {} {} pass with work",
                    g.limit, g.unit, w, g.unit
                ),
                (None, None) => format!("<= {} {}", g.limit, g.unit),
            };
            return (
                text,
                Some(GateCheck { min: g.min, full: g.limit, work: g.limit_pass_with_work, nonneg }),
            );
        }
    }
    (String::new(), None)
}

fn status_text(median: f64, gate: Option<GateCheck>) -> &'static str {
    match gate {
        None => "",
        Some(g) => {
            let in_range = (!g.nonneg || median >= 0.0)
                && median <= g.full
                && g.min.map_or(true, |m| median >= m);
            if in_range {
                "PASS"
            } else if let Some(work) = g.work {
                if median <= work {
                    "PASS WITH WORK"
                } else {
                    "FAIL"
                }
            } else {
                "FAIL"
            }
        }
    }
}

fn md_escape(s: &str) -> String {
    s.replace('|', "\\|").replace('\n', " ")
}

pub fn write_report(csv: &Path, out: &Path, title: &str, baseline_dir: &Path) -> Result<(), String> {
    let rows = read_rows(csv)?;
    if rows.is_empty() {
        return Err(format!("{} has no rows", csv.display()));
    }
    let baselines = compare::load(baseline_dir);
    let mut groups: Vec<Group> = Vec::new();
    let mut index: BTreeMap<(String, String, String), usize> = BTreeMap::new();
    for r in &rows {
        let key = (r.target.clone(), r.scenario.clone(), r.metric.clone());
        if let Some(&i) = index.get(&key) {
            groups[i].values.push(r.value);
        } else {
            index.insert(key, groups.len());
            groups.push(Group {
                target: r.target.clone(),
                version: r.version.clone(),
                scenario: r.scenario.clone(),
                metric: r.metric.clone(),
                unit: r.unit.clone(),
                values: vec![r.value],
                note: r.note.clone(),
            });
        }
    }
    let scenario_order = |name: &str| -> usize {
        PHASE0
            .iter()
            .chain(PHASE1A.iter())
            .chain(PHASE1B.iter())
            .chain(PHASE1C.iter())
            .chain(PHASE1D.iter())
            .chain(PHASE1E.iter())
            .chain(PHASE1F.iter())
            .chain(PHASE2A.iter())
            .chain(PHASE2B.iter())
            .chain(PHASE2C.iter())
            .chain(PHASE2D.iter())
            .chain(PHASE3A.iter())
            .chain(PHASE3B.iter())
            .chain(PHASE3C.iter())
            .chain(PHASE3D.iter())
            .position(|s| s.name == name)
            .unwrap_or(usize::MAX - 1)
    };
    groups.sort_by(|a, b| {
        a.target
            .cmp(&b.target)
            .then(scenario_order(&a.scenario).cmp(&scenario_order(&b.scenario)))
            .then(a.scenario.cmp(&b.scenario))
            .then(a.metric.cmp(&b.metric))
    });

    let pc = rows.first().map(|r| r.pc.clone()).unwrap_or_default();
    let date = rows.first().map(|r| r.date.clone()).unwrap_or_default();
    let mut md = String::new();
    md.push_str(&format!("# {title}\n\n"));
    md.push_str(&format!("Generated {} from `{}`.\n\n", utc_now_iso(), csv.display()));
    md.push_str(&format!("Test PC: {}\n\n", pc));
    md.push_str(&format!("First run: {}. Rows in CSV: {}.\n\n", date, rows.len()));
    md.push_str("Memory values follow the notes per metric: `private_ws_mb` is the private working set (Task Manager \"Memory\" column), sampled from outside the process. Median, min and max are over the runs of this CSV.\n\n");
    md.push_str("| Target | Version | Scenario | Metric | Unit | Median | Min | Max | Runs | Target limit | Status | File Explorer | rustyfiles |\n");
    md.push_str("|---|---|---|---|---|---:|---:|---:|---:|---|---|---|---|\n");
    for g in &groups {
        let med = median(&g.values).unwrap_or(f64::NAN);
        let min = g.values.iter().cloned().fold(f64::INFINITY, f64::min);
        let max = g.values.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        let (gt, gate) = if g.target == "coredir" {
            gate_text(&g.scenario, &g.metric, &g.version)
        } else {
            (String::new(), None)
        };
        let status = status_text(med, gate);
        let comparable_row = g.target == "coredir" && compare::comparable(&g.unit);
        let ex = if comparable_row {
            baselines.get(compare::TARGET_EXPLORER, &g.scenario, &g.metric)
        } else {
            None
        };
        let rf = if comparable_row {
            baselines.get(compare::TARGET_RUSTYFILES, &g.scenario, &g.metric)
        } else {
            None
        };
        let cell = |b: Option<&BaselineValue>| -> String {
            if !comparable_row {
                "—".to_string()
            } else {
                match b {
                    Some(b) => {
                        let partial = if baselines.is_partial(&b.file) { ", PARTIAL" } else { "" };
                        format!(
                            "{} (n={}{partial})",
                            compare::fmt_value(b.median, &g.unit),
                            b.runs
                        )
                    }
                    None if compare::is_gate_metric(&g.scenario, &g.metric) => {
                        "not measured".to_string()
                    }
                    None => "—".to_string(),
                }
            }
        };
        md.push_str(&format!(
            "| {} | {} | {} | `{}` | {} | {} | {} | {} | {} | {} | {} | {} | {} |\n",
            md_escape(&g.target),
            md_escape(&g.version),
            md_escape(&g.scenario),
            g.metric,
            md_escape(&g.unit),
            round(med, 3),
            round(min, 3),
            round(max, 3),
            g.values.len(),
            gt,
            status,
            cell(ex),
            cell(rf)
        ));
    }
    if baselines.files.is_empty() {
        md.push_str(&format!(
            "\nComparison columns: no baseline CSV in `{}` (File Explorer and rustyfiles are shown as not measured).\n\n",
            baseline_dir.display()
        ));
    } else {
        md.push_str(&format!(
            "\nComparison columns: File Explorer and rustyfiles medians from saved baseline CSVs in `{}`: {}. `—` = not a time or memory metric.\n\n",
            baseline_dir.display(),
            baselines.files.join(", ")
        ));
    }
    md.push_str("## Comparison with File Explorer and rustyfiles\n\n");
    let cmp = compare::coredir_groups(&rows);
    if cmp.is_empty() {
        md.push_str("No timing or memory metrics in this CSV.\n\n");
    } else {
        for (target, label) in [
            (compare::TARGET_EXPLORER, "File Explorer"),
            (compare::TARGET_RUSTYFILES, "rustyfiles"),
        ] {
            let v = baselines.versions(target);
            let vs = if v.is_empty() { "not measured".to_string() } else { v.join(", ") };
            md.push_str(&format!("- {label}: {vs}\n"));
        }
        md.push_str("\n| Scenario | Metric | CoreDir (median, runs) | File Explorer | rustyfiles | CoreDir vs File Explorer | CoreDir vs rustyfiles |\n");
        md.push_str("|---|---|---:|---:|---:|---:|---:|\n");
        for g in &cmp {
            let ex = baselines.get(compare::TARGET_EXPLORER, &g.scenario, &g.metric);
            let rf = baselines.get(compare::TARGET_RUSTYFILES, &g.scenario, &g.metric);
            let cell = |b: Option<&BaselineValue>| match b {
                Some(b) => {
                    let partial = if baselines.is_partial(&b.file) { ", PARTIAL" } else { "" };
                    format!(
                        "{} (n={}{partial})",
                        compare::fmt_value(b.median, &g.unit),
                        b.runs
                    )
                }
                None => "not measured".to_string(),
            };
            let vs = |b: Option<&BaselineValue>| match b
                .and_then(|b| compare::ratio_text(g.median, b.median, &g.unit))
            {
                Some(t) => t,
                None => "—".to_string(),
            };
            md.push_str(&format!(
                "| {} | `{}` | {} (n={}) | {} | {} | {} | {} |\n",
                md_escape(&g.scenario),
                g.metric,
                compare::fmt_value(g.median, &g.unit),
                g.runs,
                cell(ex),
                cell(rf),
                vs(ex),
                vs(rf)
            ));
        }
        md.push_str("\nSmaller is better for every metric in this table. `not measured` = no saved baseline row.\n");
        if !baselines.partial_files.is_empty() {
            md.push_str(&format!(
                "Partial baselines (some runs missing or failed): {} (see the `note` column of the CSV).\n",
                baselines.partial_files.join(", ")
            ));
        }
        md.push('\n');
    }
    md.push_str("## Notes per metric\n\n");
    let mut seen: Vec<(String, String, String)> = Vec::new();
    for g in &groups {
        let key = (g.scenario.clone(), g.metric.clone(), g.target.clone());
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        md.push_str(&format!(
            "- **{} / `{}` ({}):** {}\n",
            g.scenario, g.metric, g.target, g.note
        ));
    }
    if let Some(parent) = out.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    std::fs::write(out, md).map_err(|e| format!("write {}: {e}", out.display()))?;
    println!("report: wrote {} ({} metrics)", out.display(), groups.len());
    Ok(())
}
