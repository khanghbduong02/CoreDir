//! Small time helpers (no OS calls): UTC timestamps for logs and reports.

use std::time::{SystemTime, UNIX_EPOCH};

/// UTC timestamp "YYYY-MM-DDTHH:MM:SSZ".
pub fn utc_now_iso() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    utc_from_unix(secs)
}

/// Format Unix seconds as "YYYY-MM-DDTHH:MM:SSZ".
pub fn utc_from_unix(secs: i64) -> String {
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
    fn date_conversion() {
        // 2026-12-24 is 20811 days after 1970-01-01.
        assert_eq!(civil_from_days(20811), (2026, 12, 24));
        assert_eq!(civil_from_days(20810), (2026, 12, 23));
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(utc_from_unix(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc_from_unix(20811 * 86400 + 3661), "2026-12-24T01:01:01Z");
    }
}
