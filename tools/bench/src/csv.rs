//! CSV storage for bench results: one row per run, metric and target.
//! Columns: date,run,target,version,scenario,metric,unit,value,pc,note

use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub const HEADER: &str =
    "date,run,target,version,scenario,metric,unit,value,pc,note";

#[derive(Clone, Debug)]
pub struct Row {
    pub date: String,
    pub run: u32,
    pub target: String,
    pub version: String,
    pub scenario: String,
    pub metric: String,
    pub unit: String,
    pub value: f64,
    pub pc: String,
    pub note: String,
}

impl Row {
    pub fn to_csv_line(&self) -> String {
        let fields: [String; 10] = [
            self.date.clone(),
            self.run.to_string(),
            self.target.clone(),
            self.version.clone(),
            self.scenario.clone(),
            self.metric.clone(),
            self.unit.clone(),
            format!("{:.4}", self.value),
            self.pc.clone(),
            self.note.clone(),
        ];
        fields.iter().map(|f| escape(f)).collect::<Vec<_>>().join(",")
    }

    fn from_fields(f: &[String]) -> Result<Row, String> {
        if f.len() != 10 {
            return Err(format!("expected 10 CSV fields, got {}", f.len()));
        }
        Ok(Row {
            date: f[0].clone(),
            run: f[1].parse().map_err(|_| format!("bad run '{}'", f[1]))?,
            target: f[2].clone(),
            version: f[3].clone(),
            scenario: f[4].clone(),
            metric: f[5].clone(),
            unit: f[6].clone(),
            value: f[7].parse().map_err(|_| format!("bad value '{}'", f[7]))?,
            pc: f[8].clone(),
            note: f[9].clone(),
        })
    }
}

fn escape(field: &str) -> String {
    if field.contains(',') || field.contains('"') || field.contains('\n') || field.contains('\r') {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

/// Parse CSV text (RFC 4180 style, with quoted fields).
pub fn parse_csv(text: &str) -> Result<Vec<Row>, String> {
    let mut records: Vec<Vec<String>> = Vec::new();
    let mut rec: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut chars = text.chars().peekable();
    let mut in_quotes = false;
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(c);
            }
        } else {
            match c {
                '"' if field.is_empty() => in_quotes = true,
                ',' => {
                    rec.push(std::mem::take(&mut field));
                }
                '\r' => {}
                '\n' => {
                    rec.push(std::mem::take(&mut field));
                    if !(rec.len() == 1 && rec[0].is_empty()) {
                        records.push(std::mem::take(&mut rec));
                    } else {
                        rec.clear();
                    }
                }
                _ => field.push(c),
            }
        }
    }
    if !field.is_empty() || !rec.is_empty() {
        rec.push(field);
        records.push(rec);
    }
    let mut rows = Vec::new();
    for (i, r) in records.iter().enumerate() {
        if i == 0 && r.first().map(|s| s.as_str()) == Some("date") {
            continue;
        }
        rows.push(Row::from_fields(r)?);
    }
    Ok(rows)
}

pub fn read_rows(path: &Path) -> Result<Vec<Row>, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    parse_csv(&text)
}

pub fn write_rows(path: &Path, rows: &[Row]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
        }
    }
    let mut out = String::new();
    out.push_str(HEADER);
    out.push('\n');
    for r in rows {
        out.push_str(&r.to_csv_line());
        out.push('\n');
    }
    fs::write(path, out).map_err(|e| format!("write {}: {e}", path.display()))
}

/// Append rows to an existing CSV, writing the header if the file is new or empty.
pub fn append_rows(path: &Path, rows: &[Row]) -> Result<(), String> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
        }
    }
    let new_file = !path.exists() || fs::metadata(path).map(|m| m.len() == 0).unwrap_or(true);
    let mut f = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| format!("open {}: {e}", path.display()))?;
    if new_file {
        writeln!(f, "{HEADER}").map_err(|e| e.to_string())?;
    }
    for r in rows {
        writeln!(f, "{}", r.to_csv_line()).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Median of a list of values (average of the two middle values for even counts).
pub fn median(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let mut v = values.to_vec();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = v.len();
    if n % 2 == 1 {
        Some(v[n / 2])
    } else {
        Some((v[n / 2 - 1] + v[n / 2]) / 2.0)
    }
}

pub fn round(v: f64, decimals: i32) -> f64 {
    let m = 10f64.powi(decimals);
    (v * m).round() / m
}

/// UTC timestamp "YYYY-MM-DDTHH:MM:SSZ".
pub fn utc_now_iso() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        y,
        m,
        d,
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_round_trip_with_quotes() {
        let rows = vec![Row {
            date: "2026-12-24T00:00:00Z".into(),
            run: 1,
            target: "coredir".into(),
            version: "proto-list 0.1.0".into(),
            scenario: "open-100k-warm".into(),
            metric: "open_ms".into(),
            unit: "ms".into(),
            value: 12.3456,
            pc: "CPU, 32 GB".into(),
            note: "has \"quotes\" and, commas".into(),
        }];
        let text = format!("{HEADER}\n{}\n", rows[0].to_csv_line());
        let back = parse_csv(&text).unwrap();
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].pc, "CPU, 32 GB");
        assert_eq!(back[0].note, "has \"quotes\" and, commas");
        assert!((back[0].value - 12.3456).abs() < 1e-9);
    }

    #[test]
    fn median_odd_and_even() {
        assert_eq!(median(&[5.0, 1.0, 3.0]), Some(3.0));
        assert_eq!(median(&[4.0, 1.0, 3.0, 2.0]), Some(2.5));
        assert_eq!(median(&[]), None);
    }

    #[test]
    fn date_conversion() {
        // 2026-12-24 is 20811 days after 1970-01-01.
        assert_eq!(civil_from_days(20811), (2026, 12, 24));
        assert_eq!(civil_from_days(20810), (2026, 12, 23));
        assert_eq!(civil_from_days(0), (1970, 1, 1));
    }
}
