//! Search query parsing and filters (Phase 2B).
//!
//! A query is a list of words and filters separated by spaces. Every word
//! must occur in the file name (ASCII case-insensitive). Filters narrow the
//! result:
//! - `ext:pdf` (or `ext:pdf,docx`): the extension is one of the listed ones;
//! - `kind:image|video|document|archive` (or several separated by commas):
//!   the extension belongs to that group;
//! - `size:>10mb` (`>`, `>=`, `<`, `<=`, `=`; units `b`, `kb`, `mb`, `gb`,
//!   `tb`, 1024-based);
//! - `before:2026-01-01` (modified before that UTC date) and
//!   `after:2026-01-01` (modified at or after that UTC date);
//! - `from:name`: the parent folder path contains `name`.
//!
//! Unknown `key:value` tokens are plain words. A bad filter value is an
//! error, so the UI can show it instead of running a different query.

use crate::format::contains_folded;

/// Extensions of each `kind:` group (lowercase, without the dot).
pub const KIND_IMAGE_EXTS: &[&str] = &[
    "jpg", "jpeg", "png", "gif", "bmp", "webp", "avif", "tif", "tiff", "heic", "heif", "svg", "ico",
];
pub const KIND_VIDEO_EXTS: &[&str] = &[
    "mp4", "mkv", "avi", "mov", "wmv", "flv", "webm", "m4v", "mpg", "mpeg", "3gp",
];
pub const KIND_DOCUMENT_EXTS: &[&str] = &[
    "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "txt", "md", "rtf", "odt", "ods", "odp", "csv",
];
pub const KIND_ARCHIVE_EXTS: &[&str] = &["zip", "7z", "rar", "tar", "gz", "bz2", "xz", "iso", "cab"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Image,
    Video,
    Document,
    Archive,
}

impl Kind {
    pub fn parse(s: &str) -> Result<Kind, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "image" | "images" | "photo" | "photos" => Ok(Kind::Image),
            "video" | "videos" => Ok(Kind::Video),
            "document" | "documents" | "doc" | "docs" => Ok(Kind::Document),
            "archive" | "archives" => Ok(Kind::Archive),
            other => Err(format!(
                "kind: unknown kind '{other}' (use image, video, document or archive)"
            )),
        }
    }

    pub fn exts(self) -> &'static [&'static str] {
        match self {
            Kind::Image => KIND_IMAGE_EXTS,
            Kind::Video => KIND_VIDEO_EXTS,
            Kind::Document => KIND_DOCUMENT_EXTS,
            Kind::Archive => KIND_ARCHIVE_EXTS,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SizeOp {
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
}

impl SizeOp {
    pub fn check(self, size: u64, want: u64) -> bool {
        match self {
            SizeOp::Lt => size < want,
            SizeOp::Le => size <= want,
            SizeOp::Gt => size > want,
            SizeOp::Ge => size >= want,
            SizeOp::Eq => size == want,
        }
    }
}

/// FILETIME ticks per day (100 ns ticks; 24 h).
const TICKS_PER_DAY: u64 = 864_000_000_000;
/// Seconds between 1601-01-01 and 1970-01-01 (the FILETIME epoch offset).
const UNIX_EPOCH_SECS: i64 = 11_644_473_600;

/// One parsed search: words (all must occur in the file name) plus filters.
/// Words, extensions and `from:` fragments are stored ASCII-lowercased.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchQuery {
    pub words: Vec<String>,
    pub exts: Vec<String>,
    pub kinds: Vec<Kind>,
    pub size: Option<(SizeOp, u64)>,
    /// Modified before this FILETIME (exclusive).
    pub before: Option<u64>,
    /// Modified at or after this FILETIME (inclusive).
    pub after: Option<u64>,
    /// Folder-path fragments; every one must occur in the parent folder path.
    pub from: Vec<String>,
}

impl SearchQuery {
    /// Parse a query string. Returns an error for a bad filter value.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut q = SearchQuery::default();
        for tok in text.split_whitespace() {
            if let Some((key, val)) = tok.split_once(':') {
                let k = key.to_ascii_lowercase();
                if matches!(k.as_str(), "ext" | "kind" | "size" | "before" | "after" | "from") {
                    let v = val.trim_matches('"');
                    if v.is_empty() {
                        return Err(format!("{key}: needs a value"));
                    }
                    match k.as_str() {
                        "ext" => {
                            for part in v.split(',') {
                                let e = part.trim().trim_start_matches('.').to_ascii_lowercase();
                                if e.is_empty()
                                    || !e.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                                {
                                    return Err(format!("ext: bad extension '{part}'"));
                                }
                                q.exts.push(e);
                            }
                        }
                        "kind" => {
                            for part in v.split(',') {
                                q.kinds.push(Kind::parse(part)?);
                            }
                        }
                        "size" => q.size = Some(parse_size(v)?),
                        "before" => q.before = Some(parse_date(v).map_err(|e| format!("before: {e}"))?),
                        "after" => q.after = Some(parse_date(v).map_err(|e| format!("after: {e}"))?),
                        "from" => q.from.push(v.to_ascii_lowercase()),
                        _ => unreachable!(),
                    }
                    continue;
                }
            }
            q.words.push(tok.to_ascii_lowercase());
        }
        Ok(q)
    }

    /// True when the query has no words and no filters.
    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
            && self.exts.is_empty()
            && self.kinds.is_empty()
            && self.size.is_none()
            && self.before.is_none()
            && self.after.is_none()
            && self.from.is_empty()
    }

    /// Name-level check: every word occurs in the name, the extension is in
    /// `ext:` / `kind:` (when given). Size, dates and `from:` are checked on
    /// the entry and its folder.
    pub fn name_ok(&self, name: &str) -> bool {
        let nb = name.as_bytes();
        for w in &self.words {
            if !contains_folded(nb, w.as_bytes()) {
                return false;
            }
        }
        if self.exts.is_empty() && self.kinds.is_empty() {
            return true;
        }
        let ext = name_extension(name);
        if !self.exts.is_empty() && !self.exts.iter().any(|e| ext.eq_ignore_ascii_case(e)) {
            return false;
        }
        if !self.kinds.is_empty()
            && !self
                .kinds
                .iter()
                .any(|k| k.exts().iter().any(|e| ext.eq_ignore_ascii_case(e)))
        {
            return false;
        }
        true
    }

    /// True when every `from:` fragment occurs in the folder path.
    pub fn folder_ok(&self, folder: &str) -> bool {
        let fb = folder.as_bytes();
        self.from.iter().all(|f| contains_folded(fb, f.as_bytes()))
    }

    /// Entry-level check: size and modified date filters.
    pub fn meta_ok(&self, size: u64, mtime: u64) -> bool {
        if let Some((op, want)) = self.size {
            if !op.check(size, want) {
                return false;
            }
        }
        if let Some(before) = self.before {
            if mtime >= before {
                return false;
            }
        }
        if let Some(after) = self.after {
            if mtime < after {
                return false;
            }
        }
        true
    }

    /// Full check for one entry in `folder`.
    pub fn matches(&self, name: &str, folder: &str, size: u64, mtime: u64) -> bool {
        self.name_ok(name) && self.folder_ok(folder) && self.meta_ok(size, mtime)
    }
}

/// Extension after the last dot (not a leading dot, not a trailing dot), or "".
fn name_extension(name: &str) -> &str {
    match name.rfind('.') {
        Some(dot) if dot > 0 && dot + 1 < name.len() => &name[dot + 1..],
        _ => "",
    }
}

fn parse_size(v: &str) -> Result<(SizeOp, u64), String> {
    let v = v.trim().to_ascii_lowercase();
    let (op, rest) = if let Some(r) = v.strip_prefix(">=") {
        (SizeOp::Ge, r)
    } else if let Some(r) = v.strip_prefix("<=") {
        (SizeOp::Le, r)
    } else if let Some(r) = v.strip_prefix('>') {
        (SizeOp::Gt, r)
    } else if let Some(r) = v.strip_prefix('<') {
        (SizeOp::Lt, r)
    } else if let Some(r) = v.strip_prefix('=') {
        (SizeOp::Eq, r)
    } else {
        (SizeOp::Eq, v.as_str())
    };
    let rest = rest.trim();
    let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
    if end == 0 {
        return Err(format!("size: needs a number and unit, got '{v}'"));
    }
    let num: u64 = rest[..end].parse().map_err(|_| format!("size: bad number in '{v}'"))?;
    let unit = rest[end..].trim();
    let mult: u64 = match unit {
        "" | "b" => 1,
        "k" | "kb" | "kib" => 1024,
        "m" | "mb" | "mib" => 1024 * 1024,
        "g" | "gb" | "gib" => 1024 * 1024 * 1024,
        "t" | "tb" | "tib" => 1024u64 * 1024 * 1024 * 1024,
        _ => return Err(format!("size: unknown unit '{unit}' (use b, kb, mb, gb or tb)")),
    };
    let bytes = num
        .checked_mul(mult)
        .ok_or_else(|| format!("size: value '{v}' is too large"))?;
    Ok((op, bytes))
}

/// Parse `YYYY-MM-DD` (UTC) to FILETIME ticks at 00:00:00 of that day.
fn parse_date(v: &str) -> Result<u64, String> {
    let parts: Vec<&str> = v.split('-').collect();
    let shape_ok = parts.len() == 3
        && parts[0].len() == 4
        && parts[1].len() == 2
        && parts[2].len() == 2
        && parts.iter().all(|p| p.bytes().all(|b| b.is_ascii_digit()));
    if !shape_ok {
        return Err(format!("use YYYY-MM-DD, got '{v}'"));
    }
    let y: i64 = parts[0].parse().map_err(|_| format!("bad date '{v}'"))?;
    let m: i64 = parts[1].parse().map_err(|_| format!("bad date '{v}'"))?;
    let d: i64 = parts[2].parse().map_err(|_| format!("bad date '{v}'"))?;
    if !(1601..=9999).contains(&y) || !(1..=12).contains(&m) || !(1..=days_in_month(y, m)).contains(&d) {
        return Err(format!("no such date '{v}'"));
    }
    let days = days_from_civil(y, m, d);
    // dates before 1970 are valid (after 1601); keep the math signed and safe.
    let unix_secs = days.checked_mul(86_400).ok_or_else(|| format!("date '{v}' is out of range"))?;
    let ft_secs = unix_secs
        .checked_add(UNIX_EPOCH_SECS)
        .filter(|s| *s >= 0)
        .ok_or_else(|| format!("date '{v}' is before 1601-01-01"))?;
    Ok(ft_secs as u64 * 10_000_000)
}

fn is_leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn days_in_month(y: i64, m: i64) -> i64 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap(y) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// Days since 1970-01-01 for a proleptic Gregorian date (Howard Hinnant's
/// `days_from_civil`).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// FILETIME ticks of a UTC day at 00:00:00, for tests and callers that build
/// date bounds directly.
pub fn date_ticks(y: i64, m: i64, d: i64) -> Option<u64> {
    if !(1601..=9999).contains(&y) || !(1..=12).contains(&m) || !(1..=days_in_month(y, m)).contains(&d) {
        return None;
    }
    let days = days_from_civil(y, m, d);
    let unix_secs = days.checked_mul(86_400)?;
    let ft_secs = unix_secs.checked_add(UNIX_EPOCH_SECS)?;
    if ft_secs < 0 {
        return None;
    }
    Some(ft_secs as u64 * 10_000_000)
}

/// Ticks per day, exported for tests that offset a date bound.
pub const FILETIME_TICKS_PER_DAY: u64 = TICKS_PER_DAY;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_words_and_filters() {
        let q = SearchQuery::parse("Report ext:PDF size:>10mb before:2026-01-01 after:2020-01-01 from:docs kind:image,video").unwrap();
        assert_eq!(q.words, vec!["report".to_string()]);
        assert_eq!(q.exts, vec!["pdf".to_string()]);
        assert_eq!(q.size, Some((SizeOp::Gt, 10 * 1024 * 1024)));
        assert_eq!(q.before, Some(134_116_992_000_000_000));
        assert_eq!(q.after, Some(132_223_104_000_000_000));
        assert_eq!(q.from, vec!["docs".to_string()]);
        assert_eq!(q.kinds, vec![Kind::Image, Kind::Video]);
        assert!(!q.is_empty());
    }

    #[test]
    fn size_operators_and_units() {
        assert_eq!(SearchQuery::parse("size:500").unwrap().size, Some((SizeOp::Eq, 500)));
        assert_eq!(SearchQuery::parse("size:>=1kb").unwrap().size, Some((SizeOp::Ge, 1024)));
        assert_eq!(SearchQuery::parse("size:<2MB").unwrap().size, Some((SizeOp::Lt, 2 * 1024 * 1024)));
        assert_eq!(SearchQuery::parse("size:<=3g").unwrap().size, Some((SizeOp::Le, 3u64 << 30)));
        assert_eq!(SearchQuery::parse("size:>1tb").unwrap().size, Some((SizeOp::Gt, 1u64 << 40)));
        assert!(SearchQuery::parse("size:").is_err());
        assert!(SearchQuery::parse("size:>mb").is_err());
        assert!(SearchQuery::parse("size:>10xb").is_err());
        assert!(SearchQuery::parse("size:99999999999999999999tb").is_err());
    }

    #[test]
    fn dates_and_bad_filters_are_errors() {
        assert_eq!(date_ticks(1601, 1, 1), Some(0));
        assert_eq!(date_ticks(1970, 1, 1), Some(116_444_736_000_000_000));
        assert_eq!(date_ticks(2020, 1, 1), Some(132_223_104_000_000_000));
        assert_eq!(date_ticks(2020, 2, 29), Some(132_223_104_000_000_000 + 59 * TICKS_PER_DAY));
        assert_eq!(date_ticks(2021, 2, 29), None);
        assert!(SearchQuery::parse("before:2026-13-01").is_err());
        assert!(SearchQuery::parse("after:2026-02-30").is_err());
        assert!(SearchQuery::parse("before:2026-1-1").is_err());
        assert!(SearchQuery::parse("before:yesterday").is_err());
        assert!(SearchQuery::parse("kind:music").is_err());
        assert!(SearchQuery::parse("ext:").is_err());
        assert!(SearchQuery::parse("ext:p/df").is_err());
        assert!(SearchQuery::parse("from:").is_err());
        // Unknown keys stay plain words.
        let q = SearchQuery::parse("drive:report").unwrap();
        assert_eq!(q.words, vec!["drive:report".to_string()]);
        assert!(q.exts.is_empty());
        // Empty and blank queries have no words and no filters.
        assert!(SearchQuery::parse("   ").unwrap().is_empty());
    }

    #[test]
    fn matches_name_folder_and_meta() {
        let q = SearchQuery::parse("report ext:pdf,docx kind:document size:>=1kb before:2026-01-01 after:2020-01-01 from:docs").unwrap();
        let folder = "D:\\docs\\2025";
        let mtime = 132_223_104_000_000_000 + TICKS_PER_DAY; // 2020-01-02
        assert!(q.name_ok("Report.pdf"));
        assert!(q.name_ok("annual-report.DOCX"));
        assert!(!q.name_ok("Report.png"));
        assert!(!q.name_ok("summary.pdf"));
        assert!(q.folder_ok("D:\\docs\\2025"));
        assert!(q.folder_ok("d:\\DOCS"));
        assert!(!q.folder_ok("D:\\other"));
        assert!(q.meta_ok(2048, mtime));
        assert!(!q.meta_ok(1023, mtime));
        assert!(q.meta_ok(2048, 132_223_104_000_000_000)); // at the after: bound (inclusive)
        assert!(!q.meta_ok(2048, 132_223_104_000_000_000 - 1)); // before the after: bound
        assert!(!q.meta_ok(2048, 134_116_992_000_000_000)); // before: is exclusive
        assert!(q.meta_ok(2048, 134_116_992_000_000_000 - TICKS_PER_DAY));
        assert!(q.matches("Report.pdf", folder, 2048, mtime));

        let img = SearchQuery::parse("kind:image").unwrap();
        assert!(img.name_ok("photo.JPG"));
        assert!(img.name_ok("anim.webp"));
        assert!(!img.name_ok("clip.mp4"));
        assert!(!img.name_ok("noext"));
        // A dot at position 0 or at the end is not an extension.
        assert!(!SearchQuery::parse("ext:bashrc").unwrap().name_ok(".bashrc"));
        assert!(!SearchQuery::parse("ext:txt").unwrap().name_ok("file.txt."));
    }
}
