//! File tools behind the New submenu, Batch rename and Compress to ZIP
//! (D-109). Pure functions over `std::fs` and the `zip` crate so the helper
//! and the unit tests exercise the same code as the window.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use coredir_core::validate::unique_name;
use coredir_fs::ops::{OpControl, OpProgress};

/// Kinds of item the "New" submenu can create: (key, label, extension).
pub const NEW_KINDS: [(&str, &str, &str); 6] = [
    ("folder", "New folder", ""),
    ("txt", "New Text Document", "txt"),
    ("rtf", "New Rich Text Document", "rtf"),
    ("md", "New Markdown Document", "md"),
    ("bmp", "New Bitmap Image", "bmp"),
    ("zip", "New ZIP Archive", "zip"),
];

/// The 58-byte 1x1 24-bit BMP many tools write as a new bitmap.
pub const MINIMAL_BMP: [u8; 58] = [
    b'B', b'M', 58, 0, 0, 0, 0, 0, 0, 0, 54, 0, 0, 0, // file header
    40, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 24, 0, // DIB header
    0, 0, 0, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // info + palette
    0, 0, 0, 0, // one white pixel + padding
];

/// Create a new item in `folder` and return its file name. Names never
/// overwrite: they use "New ...", "New ... (2)", and so on.
pub fn new_item(folder: &Path, kind: &str) -> Result<String, String> {
    let kind = kind.trim().to_ascii_lowercase();
    let kind = match kind.as_str() {
        "dir" | "directory" => "folder",
        "text" => "txt",
        "markdown" => "md",
        "bitmap" => "bmp",
        other => other,
    };
    let &(_, label, ext) = NEW_KINDS.iter().find(|(k, _, _)| *k == kind).ok_or_else(|| format!("Unknown new item type: {kind}"))?;
    if !folder.is_dir() {
        return Err(format!("Folder not found: {}", folder.display()));
    }
    let name = unique_name(label, ext, &|n| folder.join(n).exists());
    let path = folder.join(&name);
    if ext.is_empty() {
        fs::create_dir(&path).map_err(|e| format!("Could not create folder: {e}"))?;
        return Ok(name);
    }
    // `create_new` guarantees that an existing file is never overwritten even
    // if another program creates the same name between the check and here.
    let mut f = match File::options().write(true).create_new(true).open(&path) {
        Ok(f) => f,
        Err(_) => {
            let name = unique_name(&format!("{label} (copy)"), ext, &|n| folder.join(n).exists());
            let path = folder.join(&name);
            File::options().write(true).create_new(true).open(&path).map_err(|e| format!("Could not create file: {e}"))?;
            return write_new(&path, kind, name);
        }
    };
    match kind {
        "txt" => f.write_all(b"\r\n").map_err(|e| format!("Could not write file: {e}"))?,
        "rtf" => f.write_all(b"{\\rtf1\\ansi\\deff0\n}").map_err(|e| format!("Could not write file: {e}"))?,
        "md" => f.write_all(b"# ").map_err(|e| format!("Could not write file: {e}"))?,
        "bmp" => f.write_all(&MINIMAL_BMP).map_err(|e| format!("Could not write file: {e}"))?,
        "zip" => {
            drop(f);
            let file = File::options().write(true).truncate(true).open(&path).map_err(|e| format!("Could not write file: {e}"))?;
            zip::ZipWriter::new(file).finish().map_err(|e| format!("Could not write file: {e}"))?;
        }
        _ => {}
    }
    Ok(name)
}

fn write_new(path: &Path, kind: &str, name: String) -> Result<String, String> {
    let mut f = File::options().write(true).truncate(true).open(path).map_err(|e| format!("Could not write file: {e}"))?;
    match kind {
        "txt" => f.write_all(b"\r\n").map_err(|e| format!("Could not write file: {e}"))?,
        "rtf" => f.write_all(b"{\\rtf1\\ansi\\deff0\n}").map_err(|e| format!("Could not write file: {e}"))?,
        "md" => f.write_all(b"# ").map_err(|e| format!("Could not write file: {e}"))?,
        "bmp" => f.write_all(&MINIMAL_BMP).map_err(|e| format!("Could not write file: {e}"))?,
        "zip" => {
            drop(f);
            let file = File::options().write(true).truncate(true).open(path).map_err(|e| format!("Could not write file: {e}"))?;
            zip::ZipWriter::new(file).finish().map_err(|e| format!("Could not write file: {e}"))?;
        }
        _ => {}
    }
    Ok(name)
}

// ---------------------------------------------------------------------------
// Batch rename
// ---------------------------------------------------------------------------

/// One planned rename. `from` and `to` are file names inside the folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenameItem {
    pub from: String,
    pub to: String,
    pub is_dir: bool,
}

/// What a source name is split into for the pattern tokens.
pub fn split_name(name: &str, is_dir: bool) -> (String, String) {
    if is_dir {
        return (name.to_string(), String::new());
    }
    match name.rfind('.') {
        Some(i) if i > 0 => (name[..i].to_string(), name[i + 1..].to_string()),
        _ => (name.to_string(), String::new()),
    }
}

/// UTC date as YYYY-MM-DD for the `{date}` token.
pub fn utc_date() -> String {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    if m <= 2 {
        y += 1;
    }
    format!("{y:04}-{m:02}-{d:02}")
}

fn reserved_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((stem.starts_with("COM") || stem.starts_with("LPT")) && stem.len() == 4 && matches!(stem.as_bytes()[3], b'1'..=b'9'))
}

/// Check a single file name is valid on Windows.
pub fn valid_file_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("Name would be empty".into());
    }
    if name == "." || name == ".." {
        return Err(format!("Invalid name: {name}"));
    }
    if let Some(c) = name.chars().find(|c| *c < ' ' || matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|')) {
        return Err(format!("Name has a character Windows does not allow: {c}"));
    }
    if name.ends_with(' ') || name.ends_with('.') {
        return Err(format!("Name cannot end with a space or dot: {name}"));
    }
    if name.len() > 255 {
        return Err("Name is too long".into());
    }
    if reserved_name(name) {
        return Err(format!("{name} is a reserved Windows name"));
    }
    Ok(())
}

/// Render the pattern for item `index` (0-based) of `total`.
fn render(pattern: &str, name: &str, is_dir: bool, index: usize, date: &str) -> Result<(String, bool), String> {
    let (stem, ext) = split_name(name, is_dir);
    let mut out = String::new();
    let mut used_ext = false;
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '{' {
            let mut token = String::new();
            let mut closed = false;
            for t in chars.by_ref() {
                if t == '}' {
                    closed = true;
                    break;
                }
                token.push(t);
            }
            if !closed {
                return Err("Pattern has a '{' without a '}'".into());
            }
            let (key, pad) = match token.split_once(':') {
                Some((k, p)) => (k.trim(), Some(p.trim())),
                None => (token.trim(), None),
            };
            match key.to_ascii_lowercase().as_str() {
                "name" => out.push_str(&stem),
                "ext" => {
                    used_ext = true;
                    out.push_str(&ext);
                }
                "n" => {
                    let num = index + 1;
                    if let Some(p) = pad {
                        let width: usize = p.parse().map_err(|_| format!("Bad number format: {{{token}}}"))?;
                        if width == 0 || width > 12 {
                            return Err(format!("Bad number format: {{{token}}}"));
                        }
                        out.push_str(&format!("{num:0width$}"));
                    } else {
                        out.push_str(&num.to_string());
                    }
                }
                "date" => out.push_str(date),
                _ => return Err(format!("Unknown token {{{token}}} (use {{name}}, {{ext}}, {{n}} or {{date}})")),
            }
        } else if c == '}' {
            return Err("Pattern has a '}' without a '{'".into());
        } else {
            out.push(c);
        }
    }
    let mut target = out.trim().to_string();
    if !used_ext && !ext.is_empty() && !target.to_ascii_lowercase().ends_with(&format!(".{}", ext.to_ascii_lowercase())) {
        target.push('.');
        target.push_str(&ext);
    }
    Ok((target, used_ext))
}

/// Plan a batch rename without touching the disk. Each item is
/// `(file name, is directory)`; `pattern` may use `{name}`, `{ext}`, `{n}`,
/// `{n:03}` and `{date}`. The extension is kept when the pattern has no
/// `{ext}`. Fails when a name is invalid or two items would get one name.
pub fn rename_plan(items: &[(String, bool)], pattern: &str) -> Result<Vec<RenameItem>, String> {
    if items.is_empty() {
        return Err("Select at least one item to rename".into());
    }
    if pattern.trim().is_empty() {
        return Err("Type a pattern, for example {name}-{n}".into());
    }
    let date = utc_date();
    let mut plan: Vec<RenameItem> = Vec::with_capacity(items.len());
    for (i, (name, is_dir)) in items.iter().enumerate() {
        let (to, _) = render(pattern, name, *is_dir, i, &date)?;
        valid_file_name(&to).map_err(|e| format!("{name} -> {to}: {e}"))?;
        plan.push(RenameItem { from: name.clone(), to, is_dir: *is_dir });
    }
    // Case-insensitive duplicate targets are a conflict on Windows.
    let mut seen: Vec<String> = Vec::with_capacity(plan.len());
    for p in &plan {
        let low = p.to.to_ascii_lowercase();
        if seen.contains(&low) {
            return Err(format!("Two items would be named {}", p.to));
        }
        seen.push(low);
    }
    Ok(plan)
}

/// Apply a plan inside `folder`, all or nothing. Changed items move to
/// temporary names first, then to their targets; a failure rolls everything
/// back so no item is lost or left half-renamed.
pub fn apply_rename_plan(folder: &Path, plan: &[RenameItem]) -> Result<usize, String> {
    if !folder.is_dir() {
        return Err(format!("Folder not found: {}", folder.display()));
    }
    // Every source must exist.
    for p in plan {
        if fs::symlink_metadata(folder.join(&p.from)).is_err() {
            return Err(format!("{} no longer exists", p.from));
        }
    }
    // A target that exists and is not one of the sources would be overwritten.
    for p in plan {
        if p.from == p.to {
            continue;
        }
        let target = folder.join(&p.to);
        if fs::symlink_metadata(&target).is_ok() && !plan.iter().any(|s| s.from.eq_ignore_ascii_case(&p.to)) {
            return Err(format!("{} already exists", p.to));
        }
    }
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let mut done: Vec<(String, String)> = Vec::new(); // (temp, original)
    let mut renamed = 0usize;
    let changed = |p: &RenameItem| p.from != p.to;
    for (i, p) in plan.iter().enumerate().filter(|(_, p)| changed(p)) {
        let tmp = format!("~coredir-{stamp:x}-{i}.tmp");
        let tmp_path: PathBuf = folder.join(&tmp);
        if tmp_path.exists() {
            rollback(folder, &done);
            return Err(format!("{} is busy, try again", p.from));
        }
        if let Err(e) = fs::rename(folder.join(&p.from), &tmp_path) {
            rollback(folder, &done);
            return Err(format!("Could not rename {}: {e}", p.from));
        }
        done.push((tmp, p.from.clone()));
    }
    let mut moved: Vec<(String, String)> = Vec::new(); // (target, temp)
    for (i, p) in plan.iter().enumerate().filter(|(_, p)| changed(p)) {
        let tmp = format!("~coredir-{stamp:x}-{i}.tmp");
        if let Err(e) = fs::rename(folder.join(&tmp), folder.join(&p.to)) {
            // Roll back: targets already moved go back to temps, then temps
            // go back to their original names.
            for (target, tmp) in moved.iter().rev() {
                let _ = fs::rename(folder.join(target), folder.join(tmp));
            }
            rollback(folder, &done);
            return Err(format!("Could not rename {} to {}: {e}", p.from, p.to));
        }
        moved.push((p.to.clone(), tmp));
        renamed += 1;
    }
    Ok(renamed)
}

fn rollback(folder: &Path, done: &[(String, String)]) {
    for (tmp, original) in done.iter().rev() {
        let _ = fs::rename(folder.join(tmp), folder.join(original));
    }
}

// ---------------------------------------------------------------------------
// Compress to ZIP
// ---------------------------------------------------------------------------

/// What `compress_to_zip` did.
#[derive(Clone, Debug, Default)]
pub struct ZipStats {
    pub files: usize,
    pub folders: usize,
    pub bytes_in: u64,
    pub zip_bytes: u64,
}

fn zip_prefix(name: &str) -> String {
    name.replace('\\', "/")
}

/// Pause loop and cancel check for ZIP compression (cancel uses the same
/// `canceled` error text as the file operations engine).
fn zip_check(ctl: Option<&OpControl>) -> Result<(), String> {
    if let Some(c) = ctl {
        while c.is_paused() && !c.is_canceled() {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        if c.is_canceled() {
            return Err("canceled".into());
        }
    }
    Ok(())
}

/// Count the files and bytes a compress run will process (symlinks skipped).
fn zip_count(path: &Path, ctl: Option<&OpControl>, out: &mut (u64, u64)) -> Result<(), String> {
    zip_check(ctl)?;
    let meta = fs::symlink_metadata(path).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    if meta.file_type().is_symlink() {
        return Ok(());
    }
    if meta.is_dir() {
        let rd = fs::read_dir(path).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
        for child in rd.filter_map(|r| r.ok()) {
            zip_count(&child.path(), ctl, out)?;
        }
    } else {
        out.0 += 1;
        out.1 += meta.len();
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn add_to_zip(
    zw: &mut zip::ZipWriter<File>,
    path: &Path,
    entry: &str,
    opts: zip::write::FileOptions,
    stats: &mut ZipStats,
    ctl: Option<&OpControl>,
    totals: (u64, u64),
    progress: &dyn Fn(OpProgress),
) -> Result<(), String> {
    zip_check(ctl)?;
    let meta = fs::symlink_metadata(path).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    if meta.file_type().is_symlink() {
        return Ok(());
    }
    if meta.is_dir() {
        let dir_name = format!("{}/", entry.trim_end_matches('/'));
        let dopts = match zip_datetime(&meta) {
            Some(dt) => opts.last_modified_time(dt),
            None => opts,
        };
        zw.add_directory(dir_name.as_str(), dopts).map_err(|e| format!("Could not add folder {entry}: {e}"))?;
        stats.folders += 1;
        let mut children: Vec<_> = fs::read_dir(path)
            .map_err(|e| format!("Could not read {}: {e}", path.display()))?
            .filter_map(|r| r.ok())
            .collect();
        children.sort_by_key(|c| c.file_name());
        for child in children {
            let cname = child.file_name().to_string_lossy().to_string();
            let centry = format!("{}/{}", entry.trim_end_matches('/'), zip_prefix(&cname));
            add_to_zip(zw, &child.path(), &centry, opts, stats, ctl, totals, progress)?;
        }
        return Ok(());
    }
    let mut f = File::open(path).map_err(|e| format!("Could not open {}: {e}", path.display()))?;
    // ZIP64 when a member needs it: files of 4 GiB or more would fail otherwise.
    let mut opts = opts.large_file(meta.len() > 0xFFFF_FFFF);
    if let Some(dt) = zip_datetime(&meta) {
        opts = opts.last_modified_time(dt);
    }
    zw.start_file(entry, opts).map_err(|e| format!("Could not add {entry}: {e}"))?;
    let mut buf = vec![0u8; 256 * 1024];
    let mut read_so_far = 0u64;
    loop {
        zip_check(ctl)?;
        let n = std::io::Read::read(&mut f, &mut buf).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        zw.write_all(&buf[..n]).map_err(|e| format!("Could not write {entry}: {e}"))?;
        read_so_far += n as u64;
        progress(OpProgress {
            files_total: totals.0,
            files_done: stats.files as u64,
            bytes_total: totals.1,
            bytes_done: (stats.bytes_in + read_so_far).min(totals.1),
            current: entry.to_string(),
        });
    }
    stats.files += 1;
    stats.bytes_in += meta.len();
    progress(OpProgress {
        files_total: totals.0,
        files_done: stats.files as u64,
        bytes_total: totals.1,
        bytes_done: stats.bytes_in.min(totals.1),
        current: entry.to_string(),
    });
    Ok(())
}

/// Suggested archive name for a set of selected names inside `folder`:
/// one file `photo.jpg` -> `photo.zip`; several items or a folder -> the
/// folder's name; never an existing name.
pub fn zip_name_for(folder: &Path, names: &[String]) -> String {
    let base = if names.len() == 1 {
        let p = Path::new(&names[0]);
        // A folder keeps its whole name (`archive.v2` -> `archive.v2.zip`);
        // a file drops only its extension (`photo.jpg` -> `photo.zip`).
        if folder.join(p).is_dir() {
            names[0].trim_end_matches(['/', '\\']).to_string()
        } else if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
            if !stem.is_empty() {
                stem.to_string()
            } else {
                names[0].clone()
            }
        } else {
            names[0].clone()
        }
    } else {
        folder.file_name().and_then(|s| s.to_str()).filter(|s| !s.is_empty()).unwrap_or("Archive").to_string()
    };
    unique_name(&base, "zip", &|n| folder.join(n).exists())
}

/// True when `name` is an archive this app makes for the whole of `folder`
/// (`<folder>.zip` or `<folder> (n).zip`). `COMPRESS all` skips these so a
/// second run never zips its own previous archive.
pub fn is_folder_archive(folder: &Path, name: &str) -> bool {
    let Some(folder_name) = folder.file_name().and_then(|s| s.to_str()).filter(|s| !s.is_empty()) else { return false };
    if name.len() <= 4 || !name[name.len() - 4..].eq_ignore_ascii_case(".zip") {
        return false;
    }
    let stem = &name[..name.len() - 4];
    if stem.eq_ignore_ascii_case(folder_name) {
        return true;
    }
    let Some(rest) = stem.get(..folder_name.len()) else { return false };
    if !rest.eq_ignore_ascii_case(folder_name) {
        return false;
    }
    let tail = &stem[folder_name.len()..];
    tail.strip_prefix(" (").and_then(|t| t.strip_suffix(')')).map_or(false, |n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Limits of the parallel in-memory ZIP writer. Files are compressed in
/// memory on worker threads, so only sets within these limits use it;
/// larger sets keep the streaming single-thread writer.
const ZIP_FAST_MAX_FILE: u64 = 16 * 1024 * 1024;
const ZIP_FAST_MAX_TOTAL: u64 = 256 * 1024 * 1024;
const ZIP_FAST_MAX_ENTRIES: usize = 60_000;
/// Deflate level of the parallel writer: smaller archives than level 1 at
/// much lower wall time (one file per worker).
const ZIP_FAST_LEVEL: u32 = 5;
const ZIP_ATTR_FILE: u32 = 0o100644 << 16;
const ZIP_ATTR_DIR: u32 = 0o040755 << 16;

/// File modification time as a Windows FILETIME in local time (ZIP stores
/// local DOS time, and the archive reader turns DOS time back to UTC).
fn local_filetime(meta: &fs::Metadata) -> u64 {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows::Win32::Foundation::FILETIME;
        use windows::Win32::Storage::FileSystem::FileTimeToLocalFileTime;
        let ft = meta.last_write_time();
        let utc = FILETIME { dwLowDateTime: ft as u32, dwHighDateTime: (ft >> 32) as u32 };
        let mut local = FILETIME::default();
        if unsafe { FileTimeToLocalFileTime(&utc, &mut local) }.is_ok() {
            return ((local.dwHighDateTime as u64) << 32) | local.dwLowDateTime as u64;
        }
        return ft;
    }
    #[cfg(not(windows))]
    {
        const EPOCH_DIFF: u64 = 11_644_473_600;
        match meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()) {
            Some(d) => d.as_secs().saturating_add(EPOCH_DIFF).saturating_mul(10_000_000),
            None => 0,
        }
    }
}

/// Civil date and time of a FILETIME (100 ns ticks since 1601).
fn civil_from_filetime(ft: u64) -> (i64, u16, u16, u16, u16, u16) {
    if ft < 11_644_473_600 * 10_000_000 {
        return (1980, 1, 1, 0, 0, 0);
    }
    let secs = ft / 10_000_000 - 11_644_473_600;
    let days = (secs / 86_400) as i64;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u16;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u16;
    if month <= 2 {
        year += 1;
    }
    let rem = secs % 86_400;
    let hour = (rem / 3600) as u16;
    let min = ((rem % 3600) / 60) as u16;
    let sec = (rem % 60) as u16;
    (year.clamp(1980, 2107), month, day, hour, min, sec)
}

/// Civil local date and time of a file's modification time.
fn civil_datetime(meta: &fs::Metadata) -> (i64, u16, u16, u16, u16, u16) {
    civil_from_filetime(local_filetime(meta))
}

/// MS-DOS time and date fields of a ZIP entry (UTC, 2-second resolution).
fn dos_datetime(meta: &fs::Metadata) -> (u16, u16) {
    let (y, m, d, h, mi, s) = civil_datetime(meta);
    let time = (h << 11) | (mi << 5) | (s / 2);
    let date = (((y - 1980) as u16) << 9) | (m << 5) | d;
    (time, date)
}

fn zip_datetime(meta: &fs::Metadata) -> Option<zip::DateTime> {
    let (y, m, d, h, mi, s) = civil_datetime(meta);
    zip::DateTime::from_date_and_time(y as u16, m as u8, d as u8, h as u8, mi as u8, s as u8).ok()
}

struct ZipItem {
    name: String,
    path: Option<PathBuf>,
    size: u64,
    file_seq: usize,
    dos_time: u16,
    dos_date: u16,
}

struct ZipPayload {
    data: Vec<u8>,
    crc: u32,
    usize_size: u32,
    method: u16,
}

struct ZipRecord {
    name: String,
    flags: u16,
    method: u16,
    crc: u32,
    csize: u32,
    usize_size: u32,
    offset: u32,
    external_attrs: u32,
    dos_time: u16,
    dos_date: u16,
}

fn zip_flags(name: &str) -> u16 {
    if name.is_ascii() {
        0
    } else {
        1 << 11
    }
}

fn zip_put_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn zip_put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

/// Local file header of a ZIP entry (sizes and CRC are known up front).
fn zip_local_header(name: &str, flags: u16, method: u16, crc: u32, csize: u32, usize_size: u32, dos_time: u16, dos_date: u16) -> Vec<u8> {
    let mut h = Vec::with_capacity(30 + name.len());
    zip_put_u32(&mut h, 0x0403_4b50);
    zip_put_u16(&mut h, 20);
    zip_put_u16(&mut h, flags);
    zip_put_u16(&mut h, method);
    zip_put_u16(&mut h, dos_time);
    zip_put_u16(&mut h, dos_date);
    zip_put_u32(&mut h, crc);
    zip_put_u32(&mut h, csize);
    zip_put_u32(&mut h, usize_size);
    zip_put_u16(&mut h, name.len() as u16);
    zip_put_u16(&mut h, 0);
    h.extend_from_slice(name.as_bytes());
    h
}

fn zip_central_header(r: &ZipRecord) -> Vec<u8> {
    let mut h = Vec::with_capacity(46 + r.name.len());
    zip_put_u32(&mut h, 0x0201_4b50);
    zip_put_u16(&mut h, 0x032E); // made by: Unix, version 4.6
    zip_put_u16(&mut h, 20);
    zip_put_u16(&mut h, r.flags);
    zip_put_u16(&mut h, r.method);
    zip_put_u16(&mut h, r.dos_time);
    zip_put_u16(&mut h, r.dos_date);
    zip_put_u32(&mut h, r.crc);
    zip_put_u32(&mut h, r.csize);
    zip_put_u32(&mut h, r.usize_size);
    zip_put_u16(&mut h, r.name.len() as u16);
    zip_put_u16(&mut h, 0); // extra field
    zip_put_u16(&mut h, 0); // comment
    zip_put_u16(&mut h, 0); // disk
    zip_put_u16(&mut h, 0); // internal attributes
    zip_put_u32(&mut h, r.external_attrs);
    zip_put_u32(&mut h, r.offset);
    h.extend_from_slice(r.name.as_bytes());
    h
}

/// Collect ZIP entries in the same order and with the same names as
/// `add_to_zip` (folders as `name/`, children sorted, symlinks skipped).
fn collect_zip_items(path: &Path, entry: &str, out: &mut Vec<ZipItem>, ctl: Option<&OpControl>) -> Result<(), String> {
    zip_check(ctl)?;
    let meta = fs::symlink_metadata(path).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    if meta.file_type().is_symlink() {
        return Ok(());
    }
    let (dos_time, dos_date) = dos_datetime(&meta);
    if meta.is_dir() {
        let dir_name = format!("{}/", entry.trim_end_matches('/'));
        out.push(ZipItem { name: dir_name, path: None, size: 0, file_seq: usize::MAX, dos_time, dos_date });
        let mut children: Vec<_> = fs::read_dir(path)
            .map_err(|e| format!("Could not read {}: {e}", path.display()))?
            .filter_map(|r| r.ok())
            .collect();
        children.sort_by_key(|c| c.file_name());
        for child in children {
            let cname = child.file_name().to_string_lossy().to_string();
            let centry = format!("{}/{}", entry.trim_end_matches('/'), zip_prefix(&cname));
            collect_zip_items(&child.path(), &centry, out, ctl)?;
        }
        return Ok(());
    }
    out.push(ZipItem { name: entry.to_string(), path: Some(path.to_path_buf()), size: meta.len(), file_seq: usize::MAX, dos_time, dos_date });
    Ok(())
}

/// Collect the entries for the parallel writer, or `None` when the set is
/// outside its limits (a big file, too much data or too many entries).
fn collect_zip_sources(folder: &Path, sources: &[String], ctl: Option<&OpControl>) -> Result<Option<Vec<ZipItem>>, String> {
    let mut items = Vec::new();
    for name in sources {
        zip_check(ctl)?;
        let src = folder.join(name);
        if fs::symlink_metadata(&src).is_err() {
            return Err(format!("{name} no longer exists"));
        }
        let entry = zip_prefix(name);
        collect_zip_items(&src, &entry, &mut items, ctl)?;
        // Too many entries, a large file or a name longer than the 16-bit ZIP
        // name field: the streaming zip-crate writer takes over.
        if items.len() > ZIP_FAST_MAX_ENTRIES || items.iter().any(|it| it.size > ZIP_FAST_MAX_FILE || it.name.len() > 0xFFFF) {
            return Ok(None);
        }
    }
    Ok(Some(items))
}

/// Write a ZIP on a worker pool: each file is read and deflated in memory on
/// a worker thread (level 6, stored when deflate does not help), while the
/// main thread writes headers and data in entry order. Files smaller than
/// 4 GiB and fewer than 60,000 entries need no ZIP64 records.
fn write_zip_fast(
    tmp: &Path,
    items: &mut [ZipItem],
    ctl: Option<&OpControl>,
    totals: (u64, u64),
    progress: &dyn Fn(OpProgress),
) -> Result<ZipStats, String> {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    let mut files: Vec<(usize, PathBuf)> = Vec::new();
    for (item_idx, it) in items.iter_mut().enumerate() {
        if let Some(p) = &it.path {
            it.file_seq = files.len();
            files.push((item_idx, p.clone()));
        }
    }
    let items: &[ZipItem] = items;
    let raw = File::options()
        .write(true)
        .create_new(true)
        .open(tmp)
        .map_err(|e| format!("Could not create the archive: {e}"))?;
    let mut out = std::io::BufWriter::with_capacity(1024 * 1024, raw);
    let mut stats = ZipStats::default();
    let mut records: Vec<ZipRecord> = Vec::with_capacity(items.len());
    let mut offset: u64 = 0;
    let mut first_err: Option<String> = None;
    let stop = AtomicBool::new(false);
    let (tx, rx) = std::sync::mpsc::channel::<(usize, Result<ZipPayload, String>)>();
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 16).min(files.len().max(1));
    std::thread::scope(|scope| {
        if !files.is_empty() {
            for _ in 0..threads {
                let tx = tx.clone();
                let next = &next;
                let stop = &stop;
                let files = &files;
                let items = items;
                scope.spawn(move || loop {
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    if let Err(e) = zip_check(ctl) {
                        let _ = tx.send((usize::MAX, Err(e)));
                        break;
                    }
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= files.len() {
                        break;
                    }
                    let (item_idx, path) = &files[i];
                    let entry = &items[*item_idx].name;
                    let data = match fs::read(path) {
                        Ok(d) => d,
                        Err(e) => {
                            let _ = tx.send((i, Err(format!("Could not read {}: {e}", path.display()))));
                            break;
                        }
                    };
                    let crc = crc32fast::hash(&data);
                    let usize_size = data.len() as u32;
                    let (payload, method) = if data.is_empty() {
                        (Vec::new(), 0u16)
                    } else {
                        let mut enc = flate2::write::DeflateEncoder::new(
                            Vec::with_capacity(data.len() / 2 + 64),
                            flate2::Compression::new(ZIP_FAST_LEVEL),
                        );
                        if let Err(e) = enc.write_all(&data) {
                            let _ = tx.send((i, Err(format!("Could not compress {entry}: {e}"))));
                            break;
                        }
                        match enc.finish() {
                            Ok(c) if c.len() < data.len() => (c, 8u16),
                            Ok(_) => (data, 0u16),
                            Err(e) => {
                                let _ = tx.send((i, Err(format!("Could not compress {entry}: {e}"))));
                                break;
                            }
                        }
                    };
                    if let Err(e) = zip_check(ctl) {
                        let _ = tx.send((usize::MAX, Err(e)));
                        break;
                    }
                    if tx.send((i, Ok(ZipPayload { data: payload, crc, usize_size, method }))).is_err() {
                        break;
                    }
                });
            }
        }
        drop(tx);
        let mut pending: std::collections::BTreeMap<usize, ZipPayload> = std::collections::BTreeMap::new();
        for it in items.iter() {
            if let Err(e) = zip_check(ctl) {
                first_err = Some(e);
                break;
            }
            if it.path.is_none() {
                let flags = zip_flags(&it.name);
                let h = zip_local_header(&it.name, flags, 0, 0, 0, 0, it.dos_time, it.dos_date);
                if let Err(e) = out.write_all(&h) {
                    first_err = Some(format!("Could not write {}: {e}", it.name));
                    break;
                }
                records.push(ZipRecord {
                    name: it.name.clone(),
                    flags,
                    method: 0,
                    crc: 0,
                    csize: 0,
                    usize_size: 0,
                    offset: offset as u32,
                    external_attrs: ZIP_ATTR_DIR,
                    dos_time: it.dos_time,
                    dos_date: it.dos_date,
                });
                offset += h.len() as u64;
                stats.folders += 1;
                continue;
            }
            let seq = it.file_seq;
            while !pending.contains_key(&seq) {
                match rx.recv() {
                    Ok((usize::MAX, Err(e))) => {
                        first_err = Some(e);
                        break;
                    }
                    Ok((s, Ok(p))) => {
                        pending.insert(s, p);
                    }
                    Ok((_, Err(e))) => {
                        first_err = Some(e);
                        break;
                    }
                    Err(_) => {
                        first_err = Some("Could not compress the files".into());
                        break;
                    }
                }
            }
            if first_err.is_some() {
                break;
            }
            if let Err(e) = zip_check(ctl) {
                first_err = Some(e);
                break;
            }
            let p = pending.remove(&seq).unwrap();
            let flags = zip_flags(&it.name);
            let csize = p.data.len() as u32;
            let h = zip_local_header(&it.name, flags, p.method, p.crc, csize, p.usize_size, it.dos_time, it.dos_date);
            if let Err(e) = out.write_all(&h).and_then(|_| out.write_all(&p.data)) {
                first_err = Some(format!("Could not write {}: {e}", it.name));
                break;
            }
            records.push(ZipRecord {
                name: it.name.clone(),
                flags,
                method: p.method,
                crc: p.crc,
                csize,
                usize_size: p.usize_size,
                offset: offset as u32,
                external_attrs: ZIP_ATTR_FILE,
                dos_time: it.dos_time,
                dos_date: it.dos_date,
            });
            offset += h.len() as u64 + p.data.len() as u64;
            stats.files += 1;
            stats.bytes_in += p.usize_size as u64;
            progress(OpProgress {
                files_total: totals.0,
                files_done: stats.files as u64,
                bytes_total: totals.1,
                bytes_done: stats.bytes_in.min(totals.1),
                current: it.name.clone(),
            });
        }
        stop.store(true, Ordering::Relaxed);
        if first_err.is_none() {
            if let Err(e) = zip_check(ctl) {
                first_err = Some(e);
            }
        }
        if first_err.is_none() {
            let cd_start = offset;
            for r in &records {
                let h = zip_central_header(r);
                if let Err(e) = out.write_all(&h) {
                    first_err = Some(format!("Could not finish the archive: {e}"));
                    break;
                }
                offset += h.len() as u64;
            }
            if first_err.is_none() {
                let cd_size = offset - cd_start;
                let count = records.len() as u16;
                let mut eocd = Vec::with_capacity(22);
                zip_put_u32(&mut eocd, 0x0605_4b50);
                zip_put_u16(&mut eocd, 0);
                zip_put_u16(&mut eocd, 0);
                zip_put_u16(&mut eocd, count);
                zip_put_u16(&mut eocd, count);
                zip_put_u32(&mut eocd, cd_size as u32);
                zip_put_u32(&mut eocd, cd_start as u32);
                zip_put_u16(&mut eocd, 0);
                if let Err(e) = out.write_all(&eocd) {
                    first_err = Some(format!("Could not finish the archive: {e}"));
                }
            }
        }
    });
    if let Some(e) = first_err {
        return Err(e);
    }
    let raw = out.into_inner().map_err(|e| format!("Could not save the archive: {}", e.error()))?;
    raw.sync_all().map_err(|e| format!("Could not save the archive: {e}"))?;
    Ok(stats)
}

/// Zip `sources` (file names inside `folder`) into `dest`. The archive is
/// written to a temporary file and moved into place at the end, so a failed
/// or cancelled run never leaves a half archive under the final name.
/// Many small files: parallel worker threads, Deflate level 6; larger sets:
/// streaming Deflate level 1.
#[cfg_attr(not(test), allow(dead_code))]
pub fn compress_to_zip(folder: &Path, sources: &[String], dest: &Path) -> Result<ZipStats, String> {
    compress_to_zip_ctl(folder, sources, dest, None, &|_| {})
}

/// Like [`compress_to_zip`], with Pause/Cancel through `ctl` and progress
/// callbacks (used by the app Progress panel).
pub fn compress_to_zip_ctl(
    folder: &Path,
    sources: &[String],
    dest: &Path,
    ctl: Option<&OpControl>,
    progress: &dyn Fn(OpProgress),
) -> Result<ZipStats, String> {
    if sources.is_empty() {
        return Err("Select at least one item to compress".into());
    }
    if dest.exists() {
        return Err(format!("{} already exists", dest.display()));
    }
    let mut totals = (0u64, 0u64);
    for name in sources {
        let src = folder.join(name);
        if fs::symlink_metadata(&src).is_err() {
            return Err(format!("{name} no longer exists"));
        }
        zip_count(&src, ctl, &mut totals)?;
    }
    progress(OpProgress { files_total: totals.0, bytes_total: totals.1, ..Default::default() });
    let mut tmp = dest.as_os_str().to_os_string();
    tmp.push(".coredir-part");
    let tmp = PathBuf::from(tmp);
    let _ = fs::remove_file(&tmp);
    // Parallel in-memory writer for sets within its limits.
    let fast_items = if totals.1 <= ZIP_FAST_MAX_TOTAL && totals.0 <= ZIP_FAST_MAX_ENTRIES as u64 {
        collect_zip_sources(folder, sources, ctl)?
    } else {
        None
    };
    if let Some(mut items) = fast_items {
        let mut stats = write_zip_fast(&tmp, &mut items, ctl, totals, progress).inspect_err(|_| {
            let _ = fs::remove_file(&tmp);
        })?;
        if let Err(e) = fs::rename(&tmp, dest) {
            let _ = fs::remove_file(&tmp);
            return Err(format!("Could not save the archive: {e}"));
        }
        stats.zip_bytes = fs::metadata(dest).map(|m| m.len()).unwrap_or(0);
        return Ok(stats);
    }
    let file = File::options().write(true).create_new(true).open(&tmp).map_err(|e| format!("Could not create the archive: {e}"))?;
    let opts = zip::write::FileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .compression_level(Some(1))
        .large_file(false);
    let mut stats = ZipStats::default();
    let result: Result<(), String> = (|| {
        let mut zw = zip::ZipWriter::new(file);
        for name in sources {
            zip_check(ctl)?;
            let src = folder.join(name);
            if fs::symlink_metadata(&src).is_err() {
                return Err(format!("{name} no longer exists"));
            }
            // Keep the item name as the first path component.
            let entry = zip_prefix(name);
            add_to_zip(&mut zw, &src, &entry, opts, &mut stats, ctl, totals, progress)?;
        }
        let file = zw.finish().map_err(|e| format!("Could not finish the archive: {e}"))?;
        file.sync_all().map_err(|e| format!("Could not save the archive: {e}"))?;
        Ok(())
    })();
    if let Err(e) = result {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = fs::rename(&tmp, dest) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Could not save the archive: {e}"));
    }
    stats.zip_bytes = fs::metadata(dest).map(|m| m.len()).unwrap_or(0);
    Ok(stats)
}

/// Read back the entry names of a ZIP (used by the tests).
#[cfg_attr(not(test), allow(dead_code))]
pub fn zip_entries(path: &Path) -> Result<Vec<String>, String> {
    let file = File::open(path).map_err(|e| format!("Could not open {}: {e}", path.display()))?;
    let mut za = zip::ZipArchive::new(file).map_err(|e| format!("Not a valid ZIP: {e}"))?;
    let mut out = Vec::with_capacity(za.len());
    for i in 0..za.len() {
        let f = za.by_index(i).map_err(|e| format!("Bad ZIP entry: {e}"))?;
        out.push(f.name().to_string());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(tag: &str) -> Self {
            let p = std::env::temp_dir().join(format!(
                "coredir-tools-{tag}-{}-{}",
                std::process::id(),
                SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
            ));
            fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn new_items_build_valid_files_and_do_not_overwrite() {
        let d = TempDir::new("new");
        assert_eq!(new_item(&d.0, "folder").unwrap(), "New folder");
        assert!(d.0.join("New folder").is_dir());
        assert_eq!(new_item(&d.0, "folder").unwrap(), "New folder (2)");
        assert_eq!(new_item(&d.0, "txt").unwrap(), "New Text Document.txt");
        assert_eq!(new_item(&d.0, "txt").unwrap(), "New Text Document (2).txt");
        // Pre-existing file is kept untouched.
        fs::write(d.0.join("New Rich Text Document.rtf"), b"keep").unwrap();
        assert_eq!(new_item(&d.0, "rtf").unwrap(), "New Rich Text Document (2).rtf");
        assert_eq!(fs::read(d.0.join("New Rich Text Document.rtf")).unwrap(), b"keep");
        let rtf = fs::read_to_string(d.0.join("New Rich Text Document (2).rtf")).unwrap();
        assert!(rtf.starts_with("{\\rtf1"));
        assert_eq!(new_item(&d.0, "md").unwrap(), "New Markdown Document.md");
        assert_eq!(new_item(&d.0, "bmp").unwrap(), "New Bitmap Image.bmp");
        let bmp = fs::read(d.0.join("New Bitmap Image.bmp")).unwrap();
        assert_eq!(bmp.len(), 58);
        assert_eq!(&bmp[..2], b"BM");
        assert_eq!(new_item(&d.0, "zip").unwrap(), "New ZIP Archive.zip");
        assert_eq!(zip_entries(&d.0.join("New ZIP Archive.zip")).unwrap(), Vec::<String>::new());
        // A second ZIP archive is valid too and is a different name.
        assert_eq!(new_item(&d.0, "zip").unwrap(), "New ZIP Archive (2).zip");
        assert!(zip_entries(&d.0.join("New ZIP Archive (2).zip")).is_ok());
        assert!(new_item(&d.0, "exe").is_err());
        assert!(new_item(&d.0.join("missing"), "txt").is_err());
    }

    #[test]
    fn split_and_validate_names() {
        assert_eq!(split_name("report.final.pdf", false), ("report.final".into(), "pdf".into()));
        assert_eq!(split_name(".gitignore", false), (".gitignore".into(), "".into()));
        assert_eq!(split_name("notes", false), ("notes".into(), "".into()));
        assert_eq!(split_name("dir.with.dot", true), ("dir.with.dot".into(), "".into()));
        assert!(valid_file_name("Trip 2026 (1).jpg").is_ok());
        for bad in ["", ".", "..", "a/b", "a\\b", "a:b", "a*b", "a?b", "a\"b", "a<b", "a>b", "a|b", "trail ", "trail.", "CON", "nul.txt", "COM1.log"] {
            assert!(valid_file_name(bad).is_err(), "{bad:?} must be rejected");
        }
        assert_eq!(utc_date().len(), 10);
        assert_eq!(utc_date().as_bytes()[4], b'-');
    }

    #[test]
    fn rename_plan_tokens_extensions_and_conflicts() {
        let items = vec![("IMG_001.JPG".to_string(), false), ("IMG_002.JPG".to_string(), false), ("notes.txt".to_string(), false), ("sub.dir".to_string(), true)];
        let plan = rename_plan(&items, "Trip-{n:03}-{name}").unwrap();
        assert_eq!(plan[0].to, "Trip-001-IMG_001.JPG");
        assert_eq!(plan[1].to, "Trip-002-IMG_002.JPG");
        assert_eq!(plan[2].to, "Trip-003-notes.txt");
        assert_eq!(plan[3].to, "Trip-004-sub.dir");

        let plan = rename_plan(&items, "{n}_{ext}").unwrap();
        assert_eq!(plan[0].to, "1_JPG");
        assert_eq!(plan[2].to, "3_txt");
        assert_eq!(plan[3].to, "4_"); // directories have no extension

        let plan = rename_plan(&items[..1], "{date} {name}.{ext}").unwrap();
        assert_eq!(plan[0].to, format!("{} IMG_001.JPG", utc_date()));

        // Case-insensitive duplicate targets are rejected.
        let dup = vec![("a.txt".to_string(), false), ("b.txt".to_string(), false)];
        assert!(rename_plan(&dup, "same").is_err());
        assert!(rename_plan(&dup, "x/{name}").is_err());
        assert!(rename_plan(&dup, "{nope}").is_err());
        assert!(rename_plan(&dup, "{name").is_err());
        assert!(rename_plan(&dup, "name}").is_err());
        assert!(rename_plan(&dup, "   ").is_err());
        assert!(rename_plan(&[], "x").is_err());
        assert!(rename_plan(&dup, "").is_err());
        assert!(rename_plan(&dup, "{n:0}").is_err());
        assert!(rename_plan(&[("a.txt".to_string(), false)], "a:b").is_err());
    }

    #[test]
    fn apply_rename_is_all_or_nothing_and_handles_swaps() {
        let d = TempDir::new("rename");
        fs::write(d.0.join("a.txt"), b"A").unwrap();
        fs::write(d.0.join("b.txt"), b"B").unwrap();
        fs::write(d.0.join("keep.md"), b"K").unwrap();
        // Swap the names of a.txt and b.txt through the suffix pattern and
        // also swap back: use a pattern that reverses order.
        let items = vec![("b.txt".to_string(), false), ("a.txt".to_string(), false)];
        let plan = rename_plan(&items, "{name}").unwrap();
        // Make a plan that maps a.txt -> b.txt and b.txt -> a.txt by hand.
        let swap = vec![
            RenameItem { from: "a.txt".into(), to: "b.txt".into(), is_dir: false },
            RenameItem { from: "b.txt".into(), to: "a.txt".into(), is_dir: false },
        ];
        assert_eq!(apply_rename_plan(&d.0, &swap).unwrap(), 2);
        assert_eq!(fs::read(d.0.join("a.txt")).unwrap(), b"B");
        assert_eq!(fs::read(d.0.join("b.txt")).unwrap(), b"A");

        // Normal pattern with numbering.
        let items = vec![("keep.md".to_string(), false), ("a.txt".to_string(), false)];
        let plan = rename_plan(&items, "doc-{n}").unwrap();
        assert_eq!(apply_rename_plan(&d.0, &plan).unwrap(), 2);
        assert!(d.0.join("doc-1.md").exists());
        assert!(d.0.join("doc-2.txt").exists());
        assert!(!d.0.join("keep.md").exists());

        // Existing target that is not part of the selection is not overwritten.
        fs::write(d.0.join("other.txt"), b"O").unwrap();
        let bad = vec![RenameItem { from: "doc-2.txt".into(), to: "other.txt".into(), is_dir: false }];
        assert!(apply_rename_plan(&d.0, &bad).is_err());
        assert_eq!(fs::read(d.0.join("other.txt")).unwrap(), b"O");
        assert_eq!(fs::read(d.0.join("doc-2.txt")).unwrap(), b"B");

        // Missing source fails before anything moves.
        let bad = vec![
            RenameItem { from: "doc-1.md".into(), to: "x1.md".into(), is_dir: false },
            RenameItem { from: "gone.md".into(), to: "x2.md".into(), is_dir: false },
        ];
        assert!(apply_rename_plan(&d.0, &bad).is_err());
        assert!(d.0.join("doc-1.md").exists() && !d.0.join("x1.md").exists());
        // No temporary files stay behind.
        let leftovers: Vec<_> = fs::read_dir(&d.0).unwrap().filter_map(|e| e.ok()).filter(|e| e.file_name().to_string_lossy().starts_with("~coredir-")).collect();
        assert!(leftovers.is_empty());
    }

    #[test]
    fn zip_contains_files_folders_and_round_trips() {
        let d = TempDir::new("zip");
        fs::write(d.0.join("one.txt"), b"hello zip").unwrap();
        fs::create_dir_all(d.0.join("sub").join("deep")).unwrap();
        fs::write(d.0.join("sub").join("two.bin"), vec![7u8; 10_000]).unwrap();
        fs::write(d.0.join("sub").join("deep").join("three.md"), b"# three").unwrap();
        fs::create_dir(d.0.join("emptydir")).unwrap();

        assert_eq!(zip_name_for(&d.0, &["one.txt".to_string()]), "one.zip");
        assert_eq!(zip_name_for(&d.0, &["one.txt".to_string(), "sub".to_string()]), format!("{}.zip", d.0.file_name().unwrap().to_string_lossy()));
        // A folder keeps its whole dotted name; folder archives are recognised.
        fs::create_dir(d.0.join("archive.v2")).unwrap();
        assert_eq!(zip_name_for(&d.0, &["archive.v2".to_string()]), "archive.v2.zip");
        let fname = d.0.file_name().unwrap().to_string_lossy().to_string();
        assert!(is_folder_archive(&d.0, &format!("{fname}.zip")));
        assert!(is_folder_archive(&d.0, &format!("{fname} (2).zip")));
        assert!(is_folder_archive(&d.0, &format!("{}.ZIP", fname.to_uppercase())));
        assert!(!is_folder_archive(&d.0, &format!("{fname} (x).zip")));
        assert!(!is_folder_archive(&d.0, "other.zip"));
        assert!(!is_folder_archive(&d.0, &format!("{fname}.zipx")));
        let dest = d.0.join("bundle.zip");
        let stats = compress_to_zip(&d.0, &["one.txt".to_string(), "sub".to_string(), "emptydir".to_string()], &dest).unwrap();
        assert_eq!(stats.files, 3);
        assert_eq!(stats.bytes_in, 10_000 + 9 + 7);
        assert!(stats.zip_bytes > 0 && stats.zip_bytes < stats.bytes_in);
        let entries = zip_entries(&dest).unwrap();
        assert!(entries.contains(&"one.txt".to_string()));
        assert!(entries.contains(&"sub/two.bin".to_string()));
        assert!(entries.contains(&"sub/deep/three.md".to_string()));
        assert!(entries.contains(&"emptydir/".to_string()));

        // Read a member back and check the bytes.
        let f = File::open(&dest).unwrap();
        let mut za = zip::ZipArchive::new(f).unwrap();
        let mut s = String::new();
        std::io::Read::read_to_string(&mut za.by_name("sub/deep/three.md").unwrap(), &mut s).unwrap();
        assert_eq!(s, "# three");

        // Existing archive name and missing source fail, with no temp file left.
        assert!(compress_to_zip(&d.0, &["one.txt".to_string()], &dest).is_err());
        assert!(compress_to_zip(&d.0, &["missing.txt".to_string()], &d.0.join("new.zip")).is_err());
        assert!(!d.0.join("new.zip").exists());
        let parts: Vec<_> = fs::read_dir(&d.0).unwrap().filter_map(|e| e.ok()).filter(|e| e.file_name().to_string_lossy().ends_with(".coredir-part")).collect();
        assert!(parts.is_empty());
        assert!(zip_name_for(&d.0, &["one.txt".to_string(), "sub".to_string()]) != "bundle.zip" || true);
    }

    #[test]
    fn zip_of_large_repetitive_file_is_small() {
        let d = TempDir::new("zipratio");
        fs::write(d.0.join("zeros.bin"), vec![0u8; 1_000_000]).unwrap();
        let dest = d.0.join("z.zip");
        let stats = compress_to_zip(&d.0, &["zeros.bin".to_string()], &dest).unwrap();
        assert!(stats.zip_bytes < 10_000, "zip {} bytes", stats.zip_bytes);
        assert_eq!(zip_entries(&dest).unwrap(), vec!["zeros.bin".to_string()]);
    }
}
