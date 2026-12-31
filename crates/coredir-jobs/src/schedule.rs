//! Job schedules for the Jobs window (Phase 3D UI).
//!
//! Schedule text: `off`, `daily HH:MM`, `weekly D HH:MM` (`D` = 1 Monday
//! .. 7 Sunday; times are UTC) or `change` (run after source changes settle
//! for a debounce time). The pure `schedule_due` function decides whether a
//! time-based schedule is due; the app scheduler calls it on a one-second
//! timer and keeps the last run time per job in `state/<id>.last`.

use std::fs;
use std::path::Path;

pub const CHANGE_DEBOUNCE_SECS: u64 = 5;

fn parse_hm(s: &str) -> Result<(u64, u64), String> {
    let (h, m) = s.trim().split_once(':').ok_or_else(|| format!("bad schedule time: {s}"))?;
    if h.is_empty() || h.len() > 2 || m.len() != 2 {
        return Err(format!("bad schedule time: {s}"));
    }
    let h: u64 = h.parse().map_err(|_| format!("bad schedule time: {s}"))?;
    let m: u64 = m.parse().map_err(|_| format!("bad schedule time: {s}"))?;
    if h > 23 || m > 59 {
        return Err(format!("bad schedule time: {s}"));
    }
    Ok((h, m))
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Check and normalize a schedule text. Empty text and `none` become `off`.
pub fn normalize_schedule(text: &str) -> Result<String, String> {
    let t = text.trim();
    let low = t.to_ascii_lowercase();
    if low.is_empty() || low == "off" || low == "none" {
        return Ok("off".to_string());
    }
    if low == "change" {
        return Ok("change".to_string());
    }
    let parts: Vec<&str> = low.split_whitespace().collect();
    match parts.as_slice() {
        ["daily", time] => {
            let (h, m) = parse_hm(time)?;
            Ok(format!("daily {h:02}:{m:02}"))
        }
        ["weekly", day, time] => {
            let day: u8 = day.parse().map_err(|_| format!("bad schedule day: {day}"))?;
            if !(1..=7).contains(&day) {
                return Err("schedule day must be 1 (Monday) .. 7 (Sunday)".into());
            }
            let (h, m) = parse_hm(time)?;
            Ok(format!("weekly {day} {h:02}:{m:02}"))
        }
        _ => Err(format!("bad schedule: {text}")),
    }
}

/// The next schedule text in the Jobs window cycle.
pub fn next_schedule(current: &str) -> String {
    match normalize_schedule(current).unwrap_or_else(|_| "off".into()).as_str() {
        "off" => "daily 02:00".into(),
        "daily 02:00" => "weekly 1 02:00".into(),
        "weekly 1 02:00" => "change".into(),
        _ => "off".into(),
    }
}

/// The most recent occurrence of a time-based schedule at or before `now`
/// (Unix seconds, UTC). `None` for `off` and `change`.
pub fn last_occurrence(schedule: &str, now: u64) -> Option<u64> {
    let text = normalize_schedule(schedule).ok()?;
    let parts: Vec<&str> = text.split_whitespace().collect();
    let day = now / 86_400;
    match parts.as_slice() {
        ["daily", time] => {
            let (h, m) = parse_hm(time).ok()?;
            let at = h * 3600 + m * 60;
            let mut occ = day * 86_400 + at;
            if occ > now {
                occ -= 86_400;
            }
            Some(occ)
        }
        ["weekly", d, time] => {
            let want: u64 = d.parse().ok()?;
            let (h, m) = parse_hm(time).ok()?;
            // 1970-01-01 was a Thursday (4 with Monday = 1).
            let weekday = ((day + 3) % 7) + 1;
            let back = (weekday + 7 - want) % 7;
            let mut occ = (day - back) * 86_400 + h * 3600 + m * 60;
            if occ > now {
                occ -= 7 * 86_400;
            }
            Some(occ)
        }
        _ => None,
    }
}

/// True when a daily or weekly schedule is due at `now` and has not run
/// since the last occurrence.
pub fn schedule_due(schedule: &str, last_run: u64, now: u64) -> bool {
    match last_occurrence(schedule, now) {
        Some(occ) => occ <= now && last_run < occ,
        None => false,
    }
}

/// True when a `change` schedule should run: the last change is older than
/// the debounce time and newer than the last run.
pub fn change_due(last_change: u64, last_run: u64, now: u64) -> bool {
    last_change > last_run && last_change > 0 && now.saturating_sub(last_change) >= CHANGE_DEBOUNCE_SECS
}

fn last_file(dir: &Path, id: &str) -> Option<std::path::PathBuf> {
    if !valid_id(id) {
        return None;
    }
    Some(dir.join("state").join(format!("{id}.last")))
}

/// Last scheduled run time of a job (0 = never).
pub fn last_run(dir: &Path, id: &str) -> u64 {
    let Some(p) = last_file(dir, id) else { return 0 };
    fs::read_to_string(p).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0)
}

/// Save the last scheduled run time of a job.
pub fn set_last_run(dir: &Path, id: &str, when: u64) -> Result<(), String> {
    let p = last_file(dir, id).ok_or_else(|| format!("invalid job id: {id}"))?;
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
    }
    fs::write(&p, format!("{when}\n")).map_err(|e| format!("write {}: {e}", p.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedule_text_round_trips_and_rejects_bad_values() {
        assert_eq!(normalize_schedule("").unwrap(), "off");
        assert_eq!(normalize_schedule("OFF").unwrap(), "off");
        assert_eq!(normalize_schedule("change").unwrap(), "change");
        assert_eq!(normalize_schedule("daily 2:05").unwrap(), "daily 02:05");
        assert_eq!(normalize_schedule("weekly 7 23:59").unwrap(), "weekly 7 23:59");
        assert!(normalize_schedule("daily 24:00").is_err());
        assert!(normalize_schedule("weekly 0 02:00").is_err());
        assert!(normalize_schedule("weekly 8 02:00").is_err());
        assert!(normalize_schedule("hourly").is_err());
        assert!(normalize_schedule("daily 2").is_err());
        assert_eq!(next_schedule("off"), "daily 02:00");
        assert_eq!(next_schedule("daily 02:00"), "weekly 1 02:00");
        assert_eq!(next_schedule("weekly 1 02:00"), "change");
        assert_eq!(next_schedule("change"), "off");
    }

    #[test]
    fn daily_schedule_is_due_after_its_time_once() {
        // 2026-12-31 01:00:00 UTC = Thursday; day 20818.
        let midnight = 20_818 * 86_400;
        let now = midnight + 3600;
        // 02:00 today is still ahead: not due (yesterday's 02:00 is the last
        // occurrence, so a job that never ran is due for yesterday).
        assert!(schedule_due("daily 02:00", 0, now));
        let yest_occ = midnight - 86_400 + 2 * 3600;
        assert!(!schedule_due("daily 02:00", yest_occ, now));
        assert!(schedule_due("daily 01:00", yest_occ - 86_400, now));
        // Ran at 01:30 today: not due again until tomorrow 02:00.
        let now_later = midnight + 5 * 3600;
        assert!(!schedule_due("daily 02:00", midnight + 2 * 3600 + 3600, now_later));
        assert!(schedule_due("daily 02:00", midnight - 86_400 + 2 * 3600, now_later));
    }

    #[test]
    fn weekly_schedule_uses_monday_one_and_utc_weekdays() {
        // 2026-12-31 is a Thursday (4). 2027-01-04 is a Monday (1).
        let thu = 20_818 * 86_400;
        let mon = thu + 4 * 86_400;
        // Thursday at 10:00; weekly Thursday 09:00 is due, Wednesday not yet.
        let now = thu + 10 * 3600;
        assert!(schedule_due("weekly 4 09:00", 0, now));
        assert!(!schedule_due("weekly 4 09:00", thu + 9 * 3600, now));
        // The last Wednesday 09:00 occurrence is 7 days back from the coming one.
        let last_wed = thu - 86_400 + 9 * 3600;
        assert!(!schedule_due("weekly 3 09:00", last_wed, now));
        assert!(schedule_due("weekly 3 09:00", last_wed - 7 * 86_400, now));
        // Monday 2027-01-04 08:30.
        let m = mon + 8 * 3600 + 1800;
        assert_eq!(last_occurrence("weekly 1 09:00", m), Some(mon - 7 * 86_400 + 9 * 3600));
        assert!(schedule_due("weekly 1 09:00", 0, m));
    }

    #[test]
    fn off_and_change_are_not_time_due_and_change_waits_for_debounce() {
        assert!(!schedule_due("off", 0, 1_800_000_000));
        assert!(!schedule_due("change", 0, 1_800_000_000));
        assert!(!change_due(0, 0, 100));
        assert!(!change_due(100, 100, 200), "already ran since the change");
        assert!(!change_due(100, 0, 104), "debounce not over");
        assert!(change_due(100, 0, 105));
        assert!(!change_due(100, 102, 110), "ran after the change");
    }

    #[test]
    fn last_run_file_round_trips() {
        let dir = std::env::temp_dir().join(format!("coredir-sched-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(last_run(&dir, "job-1"), 0);
        set_last_run(&dir, "job-1", 1_234_567).unwrap();
        assert_eq!(last_run(&dir, "job-1"), 1_234_567);
        assert!(set_last_run(&dir, "../evil", 1).is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
