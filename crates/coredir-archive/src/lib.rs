//! CoreDir archive layer (Phase 2D). No UI code.
//!
//! Reads ZIP, 7z and RAR through `rarchive` (MIT, the archive engine of
//! rustyfiles, with credit) and tar / tar.gz through `tar` + `flate2`.
//!
//! An archive is browsed like a folder through a virtual path:
//! `D:\x\a.zip` is the archive root and `D:\x\a.zip\dir\sub` is a folder
//! inside it. `split_archive_path` finds that split for paths whose archive
//! component is a real file on disk (a folder that happens to end in `.zip`
//! stays a normal folder).
//!
//! Extraction writes each file to `<name>.coredir-part` and renames it to the
//! final name in one step, so a cancel or error never leaves a half file
//! under a final name. Relative paths with `..`, a drive prefix or a leading
//! slash are rejected (zip-slip check). Archives over 20 GB or with more than
//! 1,000,000 entries still open read-only, with a warning.

use coredir_core::{FLAG_DIR, FLAG_HIDDEN, FLAG_READONLY, FLAG_SYSTEM};
use std::collections::HashSet;
use std::fs::File;
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// Archives larger than this open read-only with a warning (bytes).
pub const MAX_OPEN_BYTES: u64 = 20 * 1024 * 1024 * 1024;
/// At most this many rows are listed from one archive; more sets a warning.
pub const MAX_LISTED_ENTRIES: usize = 1_000_000;
/// Suffix of a file that is still being extracted.
pub const PART_SUFFIX: &str = ".coredir-part";
/// Seconds between 1601 and 1970, for FILETIME conversion.
const FILETIME_UNIX_DIFF_SECS: u64 = 11_644_473_600;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Zip,
    SevenZ,
    Rar,
    Tar,
    TarGz,
}

/// Archive format from the file name, or `None` when the name is not one of
/// the supported archive types (`.zip`, `.7z`, `.rar`, `.tar`, `.tar.gz`,
/// `.tgz`).
pub fn format_of(path: &str) -> Option<Format> {
    let lower = path.to_ascii_lowercase();
    let name = lower.rsplit(['\\', '/']).next().unwrap_or("");
    if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        Some(Format::TarGz)
    } else if name.ends_with(".zip") {
        Some(Format::Zip)
    } else if name.ends_with(".7z") {
        Some(Format::SevenZ)
    } else if name.ends_with(".rar") {
        Some(Format::Rar)
    } else if name.ends_with(".tar") {
        Some(Format::Tar)
    } else {
        None
    }
}

/// An archive file and a folder inside it (`inner` is empty for the root,
/// `/`-separated otherwise).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveRef {
    pub archive: String,
    pub inner: String,
    pub format: Format,
}

/// Split a virtual path into `(archive file, inner folder)`. Returns `Some`
/// only when the archive component exists as a regular file on disk.
pub fn split_archive_path(path: &str) -> Option<ArchiveRef> {
    let trimmed = path.trim_end_matches(['\\', '/']);
    if trimmed.is_empty() {
        return None;
    }
    let bytes = trimmed.as_bytes();
    let mut ends: Vec<usize> = Vec::new();
    for (i, b) in bytes.iter().enumerate() {
        if *b == b'\\' || *b == b'/' {
            ends.push(i);
        }
    }
    ends.push(trimmed.len());
    for end in ends {
        if end == 0 || end >= trimmed.len() + 1 {
            continue;
        }
        let cand = &trimmed[..end];
        let Some(format) = format_of(cand) else { continue };
        let is_file = std::fs::metadata(cand).map(|m| m.is_file()).unwrap_or(false);
        if !is_file {
            continue;
        }
        let rest = &trimmed[end..];
        let inner = normalize_inner(rest);
        return Some(ArchiveRef { archive: cand.to_string(), inner, format });
    }
    None
}

/// `/`-separated inner path without leading, trailing or `./` parts.
pub fn normalize_inner(raw: &str) -> String {
    let mut s = raw.replace('\\', "/");
    while let Some(r) = s.strip_prefix("./") {
        s = r.to_string();
    }
    let parts: Vec<&str> = s.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
    parts.join("/")
}

/// Entry path as stored in the archive, normalized for matching: `/`
/// separators, no leading `./` or `/`, no trailing `/`.
fn normalize_entry(raw: &str) -> String {
    let mut s = raw.replace('\\', "/");
    while let Some(r) = s.strip_prefix("./") {
        s = r.to_string();
    }
    // A leading `/` stays: it makes the entry unsafe (absolute path) and it is
    // hidden from listings and rejected by extraction.
    while s.ends_with('/') {
        s.pop();
    }
    s
}

/// One row shown for an archive folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    /// Last write time as a Windows FILETIME (0 when unknown).
    pub mtime: u64,
    pub attrs: u32,
}

/// Result of listing one archive folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    pub entries: Vec<ArchiveEntry>,
    /// Entries in the archive (all of them, also when the list is cut).
    pub total_entries: usize,
    pub warning: Option<String>,
}

/// Time in seconds (Unix) or a `SystemTime` to FILETIME ticks.
pub fn unix_to_filetime(secs: u64) -> u64 {
    secs.saturating_add(FILETIME_UNIX_DIFF_SECS).saturating_mul(10_000_000)
}

pub fn system_time_to_filetime(t: SystemTime) -> u64 {
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => unix_to_filetime(d.as_secs()).saturating_add((d.subsec_nanos() as u64) / 100),
        Err(_) => 0,
    }
}

#[cfg(windows)]
fn dos_time_to_filetime(dos: u32) -> u64 {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::Storage::FileSystem::LocalFileTimeToFileTime;
    use windows::Win32::System::WindowsProgramming::DosDateTimeToFileTime;
    let date = (dos >> 16) as u16;
    let time = (dos & 0xFFFF) as u16;
    let mut local = FILETIME::default();
    let mut utc = FILETIME::default();
    unsafe {
        if DosDateTimeToFileTime(date, time, &mut local).is_ok()
            && LocalFileTimeToFileTime(&local, &mut utc).is_ok()
        {
            return ((utc.dwHighDateTime as u64) << 32) | utc.dwLowDateTime as u64;
        }
    }
    0
}

struct RawEntry {
    name: String,
    is_dir: bool,
    size: u64,
    mtime: u64,
    attrs: u32,
}

fn map_ra_error(e: rarchive::Error) -> String {
    use rarchive::Error as E;
    match e {
        E::NeedPassword => "This archive is encrypted. A password is needed.".into(),
        E::BadPassword => "Wrong password for this archive.".into(),
        E::Unsupported(what) => format!("This archive uses an unsupported feature: {what}"),
        E::Corrupt(what) => format!("Damaged archive: {what}"),
        E::OldFormat => "RAR 1.3 / 1.4 archives are not supported.".into(),
        E::BadChecksum(name) => format!("Damaged archive: checksum mismatch in {name}"),
        E::NotArchive => "This file is not a supported archive.".into(),
        E::Io(io) => format!("Cannot read archive: {io}"),
    }
}

fn open_ra(archive: &str, password: Option<&str>) -> Result<rarchive::Archive, String> {
    rarchive::Archive::open_with_password(archive, password).map_err(map_ra_error)
}

fn ra_raw_entries(ar: &rarchive::Archive, limit: usize) -> (Vec<RawEntry>, usize, bool) {
    let all = ar.entries();
    let total = all.len();
    let mut out = Vec::with_capacity(total.min(limit));
    let mut truncated = false;
    // ZIP stores MS-DOS local time; one Win32 conversion per distinct stamp
    // (most archives have a few) keeps a 10,000-entry list fast.
    let mut dos_cache: std::collections::HashMap<u32, u64> = std::collections::HashMap::new();
    for e in all {
        if out.len() >= limit {
            truncated = true;
            break;
        }
        if e.is_link {
            continue;
        }
        let name = normalize_entry(&e.name);
        if name.is_empty() {
            continue;
        }
        let mtime = match e.mtime {
            Some(t) => system_time_to_filetime(t),
            None => e.dos_time.map(|d| *dos_cache.entry(d).or_insert_with(|| dos_time_to_filetime(d))).unwrap_or(0),
        };
        // ZIP external attributes put Unix mode in the high 16 bits; keep the
        // read-only bit when the low DOS attribute byte says so.
        let mut attrs = 0u32;
        let dos_attr = (e.attributes & 0xFFFF) as u32;
        if dos_attr & 0x1 != 0 {
            attrs |= FLAG_READONLY;
        }
        if dos_attr & 0x2 != 0 {
            attrs |= FLAG_HIDDEN;
        }
        if dos_attr & 0x4 != 0 {
            attrs |= FLAG_SYSTEM;
        }
        if e.is_dir {
            attrs |= FLAG_DIR;
        }
        out.push(RawEntry { name, is_dir: e.is_dir, size: if e.is_dir { 0 } else { e.size }, mtime, attrs });
    }
    (out, total, truncated)
}

fn zip_u16(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}

fn zip_u32(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

fn zip_u64(b: &[u8], i: usize) -> u64 {
    u64::from_le_bytes(b[i..i + 8].try_into().unwrap())
}

/// Fast listing of a plain single-disk ZIP: read the central directory on one
/// handle and follow the same entry rules as `rarchive` (names, folders,
/// links, times, attributes). Returns `None` for anything outside that case
/// (ZIP64, multi-disk, CP437 names, malformed records) so the caller falls
/// back to `rarchive`.
fn zip_raw_entries(archive: &str, limit: usize) -> Option<(Vec<RawEntry>, usize, bool)> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = File::open(archive).ok()?;
    let len = f.seek(SeekFrom::End(0)).ok()?;
    if len < 22 {
        return None;
    }
    // End record: 22 bytes plus a comment of up to 64 KiB at the very end.
    let tail_len = len.min(22 + 0xFFFF + 20);
    let mut tail = vec![0u8; tail_len as usize];
    f.seek(SeekFrom::Start(len - tail_len)).ok()?;
    f.read_exact(&mut tail).ok()?;
    let at = (0..tail.len().saturating_sub(21)).rev().find(|&i| {
        zip_u32(&tail, i) == 0x0605_4b50 && i + 22 + zip_u16(&tail, i + 20) as usize <= tail.len()
    })?;
    let e = &tail[at..];
    if at >= 20 && zip_u32(&tail, at - 20) == 0x0706_4b50 {
        return None; // ZIP64 end record: rarchive handles it
    }
    if zip_u16(e, 4) != 0 || zip_u16(e, 6) != 0 {
        return None; // multi-disk archive
    }
    let count = zip_u16(e, 10) as u64;
    let cd_size = zip_u32(e, 12) as u64;
    let cd_offset = zip_u32(e, 16) as u64;
    let eocd_pos = len - tail_len + at as u64;
    let shift = eocd_pos.checked_sub(cd_offset + cd_size).unwrap_or(0);
    // Prepended data (self-extracting stub) moves every local header; the
    // zip-crate fallback handles it, the raw path does not.
    if shift != 0 {
        return None;
    }
    let start = cd_offset + shift;
    if cd_size > len || count > cd_size / 46 + 1 || start.checked_add(cd_size)? > len {
        return None;
    }
    let mut cd = vec![0u8; cd_size as usize];
    f.seek(SeekFrom::Start(start)).ok()?;
    f.read_exact(&mut cd).ok()?;
    // First pass: count the central directory records.
    let mut total = 0usize;
    let mut i = 0usize;
    while i + 46 <= cd.len() && zip_u32(&cd, i) == 0x0201_4b50 {
        let rec = 46 + zip_u16(&cd, i + 28) as usize + zip_u16(&cd, i + 30) as usize + zip_u16(&cd, i + 32) as usize;
        if i + rec > cd.len() {
            return None;
        }
        i += rec;
        total += 1;
    }
    let mut out: Vec<RawEntry> = Vec::with_capacity(total.min(limit));
    let mut dos_cache: std::collections::HashMap<u32, u64> = std::collections::HashMap::new();
    let mut truncated = false;
    let mut i = 0usize;
    while i + 46 <= cd.len() && zip_u32(&cd, i) == 0x0201_4b50 {
        let h = &cd[i..];
        let made_by = zip_u16(h, 4);
        let flags = zip_u16(h, 8);
        let mut size = zip_u32(h, 24) as u64;
        let nlen = zip_u16(h, 28) as usize;
        let xlen = zip_u16(h, 30) as usize;
        let clen = zip_u16(h, 32) as usize;
        let external = zip_u32(h, 38);
        let rec = 46 + nlen + xlen + clen;
        if i + rec > cd.len() {
            return None;
        }
        let raw_name = &h[46..46 + nlen];
        let extra = &h[46 + nlen..46 + nlen + xlen];
        let mut mtime_ft: Option<u64> = None;
        let mut unicode_name: Option<String> = None;
        let mut x = 0usize;
        while x + 4 <= extra.len() {
            let (id, n) = (zip_u16(extra, x), zip_u16(extra, x + 2) as usize);
            let d = &extra[x + 4..(x + 4 + n).min(extra.len())];
            match id {
                // ZIP64: the uncompressed size is the first field when 32 bits overflow.
                0x0001 => {
                    if size == 0xFFFF_FFFF && d.len() >= 8 {
                        size = zip_u64(d, 0);
                    }
                }
                // NTFS times: reserved, tag 1 = mtime, atime, ctime (FILETIME).
                0x000a if d.len() >= 32 && zip_u16(d, 4) == 1 && zip_u16(d, 6) >= 24 => {
                    let t = zip_u64(d, 8);
                    // system_time_to_filetime returns 0 for times before 1970.
                    mtime_ft = Some(if t >= 116_444_736_000_000_000 { t } else { 0 });
                }
                // Extended timestamp: flags, then the Unix mtime.
                0x5455 if d.len() >= 5 && d[0] & 1 != 0 && mtime_ft.is_none() => {
                    let t = zip_u32(d, 1) as i32;
                    if t >= 0 {
                        mtime_ft = Some(unix_to_filetime(t as u64));
                    }
                }
                // Info-ZIP Unicode path: valid only if it matches the stored name's CRC.
                0x7075 if d.len() > 5 && d[0] == 1 && zip_u32(d, 1) == crc32fast::hash(raw_name) => {
                    unicode_name = std::str::from_utf8(&d[5..]).ok().map(str::to_string);
                }
                _ => {}
            }
            x += 4 + n;
        }
        let utf8 = flags & 0x800 != 0;
        let name = match unicode_name {
            Some(n) => n,
            None => match std::str::from_utf8(raw_name) {
                Ok(s) => s.to_string(),
                Err(_) if utf8 => String::from_utf8_lossy(raw_name).into_owned(),
                Err(_) => return None,
            },
        };
        let host = made_by >> 8;
        let unix_mode = external >> 16;
        let is_dir = name.ends_with('/') || name.ends_with('\\') || (host == 0 && external & 0x10 != 0) || (host == 3 && unix_mode & 0o170000 == 0o040000);
        let is_link = host == 3 && unix_mode & 0o170000 == 0o120000;
        let dos = (zip_u16(h, 14) as u32) << 16 | zip_u16(h, 12) as u32;
        let mut name = name.replace('\\', "/");
        if is_dir {
            while name.ends_with('/') {
                name.pop();
            }
        }
        i += rec;
        if out.len() >= limit {
            truncated = true;
            break;
        }
        if is_link {
            continue;
        }
        let name = normalize_entry(&name);
        if name.is_empty() {
            continue;
        }
        let mtime = match mtime_ft {
            Some(t) => t,
            None => {
                if dos != 0 {
                    *dos_cache.entry(dos).or_insert_with(|| dos_time_to_filetime(dos))
                } else {
                    0
                }
            }
        };
        let mut attrs = 0u32;
        let dos_attr = (external & 0xFFFF) as u32;
        if dos_attr & 0x1 != 0 {
            attrs |= FLAG_READONLY;
        }
        if dos_attr & 0x2 != 0 {
            attrs |= FLAG_HIDDEN;
        }
        if dos_attr & 0x4 != 0 {
            attrs |= FLAG_SYSTEM;
        }
        if is_dir {
            attrs |= FLAG_DIR;
        }
        out.push(RawEntry { name, is_dir, size: if is_dir { 0 } else { size }, mtime, attrs });
    }
    Some((out, total, truncated))
}

fn tar_raw_entries(archive: &str, gz: bool, limit: usize) -> Result<(Vec<RawEntry>, usize, bool), String> {
    let file = File::open(archive).map_err(|e| format!("Cannot open archive: {e}"))?;
    let reader: Box<dyn Read> = if gz {
        Box::new(flate2::read::GzDecoder::new(file))
    } else {
        Box::new(file)
    };
    let mut tar = tar::Archive::new(reader);
    let entries = tar.entries().map_err(|e| format!("Damaged archive: {e}"))?;
    let mut out = Vec::new();
    let mut total = 0usize;
    let mut truncated = false;
    for entry in entries {
        let entry = entry.map_err(|e| format!("Damaged archive: {e}"))?;
        total += 1;
        if out.len() >= limit {
            truncated = true;
            continue;
        }
        let path = entry.path().map_err(|e| format!("Damaged archive: {e}"))?;
        let raw = path.to_string_lossy().to_string();
        let name = normalize_entry(&raw);
        if name.is_empty() {
            continue;
        }
        let is_dir = entry.header().entry_type().is_dir();
        let size = if is_dir { 0 } else { entry.size() };
        let secs = entry.header().mtime().unwrap_or(0);
        let mtime = unix_to_filetime(secs);
        let attrs = if is_dir { FLAG_DIR } else { 0 };
        out.push(RawEntry { name, is_dir, size, mtime, attrs });
    }
    Ok((out, total, truncated))
}

fn read_raw_entries(archive: &str, fmt: Format, password: Option<&str>, limit: usize) -> Result<(Vec<RawEntry>, usize, bool), String> {
    match fmt {
        Format::Zip => {
            if password.is_none() {
                if let Some(r) = zip_raw_entries(archive, limit) {
                    return Ok(r);
                }
            }
            let ar = open_ra(archive, password)?;
            Ok(ra_raw_entries(&ar, limit))
        }
        Format::SevenZ | Format::Rar => {
            let ar = open_ra(archive, password)?;
            Ok(ra_raw_entries(&ar, limit))
        }
        Format::Tar => tar_raw_entries(archive, false, limit),
        Format::TarGz => tar_raw_entries(archive, true, limit),
    }
}

fn unsafe_entry_name(name: &str) -> bool {
    if name.starts_with('/') || name.contains(':') || name.contains('\0') {
        return true;
    }
    name.split('/').any(|c| c == "..")
}

/// List the immediate children of `inner` inside `archive`.
pub fn list_folder(archive: &str, inner: &str, password: Option<&str>) -> Result<Listing, String> {
    let trimmed = archive.trim_end_matches(['\\', '/']);
    let fmt = format_of(trimmed).ok_or_else(|| "This file is not a supported archive.".to_string())?;
    let meta = std::fs::metadata(trimmed).map_err(|e| format!("Cannot open archive: {e}"))?;
    if meta.is_dir() {
        return Err("This path is a folder, not an archive.".into());
    }
    let mut warning: Option<String> = None;
    if meta.len() > MAX_OPEN_BYTES {
        warning = Some(format!(
            "This archive is {:.1} GB (over 20 GB). It opens read-only and can be slow.",
            meta.len() as f64 / (1024.0 * 1024.0 * 1024.0)
        ));
    }
    // Read one raw entry past the list cap so a truncated archive reports it.
    let (raws, total, truncated) = read_raw_entries(trimmed, fmt, password, MAX_LISTED_ENTRIES + 1)?;
    let truncated = truncated || raws.len() > MAX_LISTED_ENTRIES;
    if truncated {
        warning = Some(format!(
            "This archive has more than {MAX_LISTED_ENTRIES} entries. Only the first {MAX_LISTED_ENTRIES} are listed."
        ));
    }
    let total_entries = if truncated { total.max(raws.len()) } else { total };
    let inner_n = normalize_inner(inner);
    let prefix = if inner_n.is_empty() { String::new() } else { format!("{inner_n}/") };
    let mut seen: HashSet<String> = HashSet::new();
    let mut out: Vec<ArchiveEntry> = Vec::new();
    let mut matched = false;
    for r in &raws {
        if out.len() >= MAX_LISTED_ENTRIES {
            break;
        }
        if unsafe_entry_name(&r.name) {
            continue;
        }
        let rem: &str = if prefix.is_empty() {
            matched = true;
            r.name.as_str()
        } else if r.name == inner_n {
            if r.is_dir {
                continue;
            }
            // A file with the same name as the folder: treat as not inside.
            continue;
        } else if let Some(x) = r.name.strip_prefix(&prefix) {
            matched = true;
            x
        } else {
            continue;
        };
        if rem.is_empty() {
            continue;
        }
        if let Some(slash) = rem.find('/') {
            // A deeper entry implies this immediate child folder.
            let dirname = &rem[..slash];
            if !dirname.is_empty() && seen.insert(dirname.to_string()) {
                out.push(ArchiveEntry { name: dirname.to_string(), is_dir: true, size: 0, mtime: 0, attrs: FLAG_DIR });
            }
            continue;
        }
        if !seen.insert(rem.to_string()) {
            continue;
        }
        if r.is_dir {
            out.push(ArchiveEntry { name: rem.to_string(), is_dir: true, size: 0, mtime: r.mtime, attrs: FLAG_DIR });
        } else {
            let mut attrs = r.attrs & !FLAG_DIR;
            attrs &= !(FLAG_HIDDEN | FLAG_SYSTEM); // keep only read-only from archive bits
            if r.attrs & FLAG_READONLY != 0 {
                attrs |= FLAG_READONLY;
            }
            out.push(ArchiveEntry { name: rem.to_string(), is_dir: false, size: r.size, mtime: r.mtime, attrs });
        }
    }
    if !prefix.is_empty() && !matched {
        return Err("This folder is not in the archive.".into());
    }
    Ok(Listing { entries: out, total_entries, warning })
}

/// Progress of one extraction; counts cover the wanted files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExtractProgress {
    pub files_total: u64,
    pub bytes_total: u64,
    pub files_done: u64,
    pub bytes_done: u64,
    pub current: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExtractReport {
    pub files: u64,
    pub bytes: u64,
    pub canceled: bool,
}

/// Convert an entry path to a safe relative path under the destination.
/// Rejects `..`, drive prefixes (`C:`), a leading slash and NUL bytes.
pub fn safe_rel_path(name: &str) -> Result<PathBuf, String> {
    let norm = name.replace('\\', "/");
    if norm.starts_with('/') {
        return Err(format!("Unsafe path in archive: {name}"));
    }
    let mut out = PathBuf::new();
    for comp in norm.split('/') {
        if comp.is_empty() || comp == "." {
            continue;
        }
        if comp == ".." || comp.contains(':') || comp.contains('\0') {
            return Err(format!("Unsafe path in archive: {name}"));
        }
        out.push(comp);
    }
    if out.as_os_str().is_empty() {
        return Err(format!("Unsafe path in archive: {name}"));
    }
    Ok(out)
}

fn tmp_path_for(final_path: &Path) -> PathBuf {
    let mut name = final_path.file_name().map(|s| s.to_os_string()).unwrap_or_default();
    name.push(PART_SUFFIX);
    final_path.with_file_name(name)
}

fn canceled_err() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, "canceled")
}

fn is_canceled_io(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::Interrupted && e.to_string().contains("canceled")
}

struct RaSink<'a> {
    dest: PathBuf,
    wanted: Option<&'a dyn Fn(&str, bool) -> bool>,
    cancel: &'a AtomicBool,
    progress: &'a mut dyn FnMut(&ExtractProgress),
    totals: (u64, u64),
    files_done: u64,
    bytes_done: u64,
    cur: Option<CurFile>,
    temps: Vec<PathBuf>,
    last_emit: Instant,
    last_name: String,
}

struct CurFile {
    final_path: PathBuf,
    temp_path: PathBuf,
    file: Option<BufWriter<File>>,
}

impl<'a> RaSink<'a> {
    fn emit(&mut self, current: &str, force: bool) {
        if !force && self.last_emit.elapsed().as_millis() < 100 {
            return;
        }
        self.last_emit = Instant::now();
        let p = ExtractProgress {
            files_total: self.totals.0,
            bytes_total: self.totals.1,
            files_done: self.files_done,
            bytes_done: self.bytes_done,
            current: current.to_string(),
        };
        (self.progress)(&p);
    }

    fn cleanup_temps(&mut self) {
        if let Some(c) = self.cur.take() {
            drop(c.file);
            let _ = std::fs::remove_file(&c.temp_path);
            self.temps.retain(|p| p != &c.temp_path);
        }
        for t in self.temps.drain(..) {
            let _ = std::fs::remove_file(t);
        }
    }
}

impl<'a> Drop for RaSink<'a> {
    fn drop(&mut self) {
        self.cleanup_temps();
    }
}

impl<'a> rarchive::Sink for RaSink<'a> {
    fn begin(&mut self, e: &rarchive::Entry) -> io::Result<bool> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(canceled_err());
        }
        let name = normalize_entry(&e.name);
        if name.is_empty() {
            return Ok(false);
        }
        if e.is_dir {
            let want = self.wanted.map_or(true, |w| w(&name, true));
            if !want {
                return Ok(false);
            }
            let rel = safe_rel_path(&name).map_err(|m| io::Error::new(io::ErrorKind::InvalidData, m))?;
            std::fs::create_dir_all(self.dest.join(rel)).map_err(io::Error::other)?;
            return Ok(false);
        }
        if e.is_link {
            return Ok(false);
        }
        let want = self.wanted.map_or(true, |w| w(&name, false));
        if !want {
            return Ok(false);
        }
        let rel = safe_rel_path(&name).map_err(|m| io::Error::new(io::ErrorKind::InvalidData, m))?;
        let final_path = self.dest.join(rel);
        if let Some(parent) = final_path.parent() {
            std::fs::create_dir_all(parent).map_err(io::Error::other)?;
        }
        let temp_path = tmp_path_for(&final_path);
        let file = File::create(&temp_path).map_err(io::Error::other)?;
        self.temps.push(temp_path.clone());
        self.cur = Some(CurFile {
            final_path,
            temp_path,
            file: Some(BufWriter::with_capacity(256 * 1024, file)),
        });
        self.last_name = name;
        let name = self.last_name.clone();
        self.emit(&name, true);
        Ok(true)
    }

    fn data(&mut self, bytes: &[u8]) -> io::Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(canceled_err());
        }
        if let Some(c) = self.cur.as_mut() {
            if let Some(f) = c.file.as_mut() {
                f.write_all(bytes).map_err(io::Error::other)?;
            }
        }
        self.bytes_done += bytes.len() as u64;
        let name = self.last_name.clone();
        self.emit(&name, false);
        Ok(())
    }

    fn end(&mut self, _entry: &rarchive::Entry) -> io::Result<()> {
        if let Some(mut c) = self.cur.take() {
            if let Some(mut f) = c.file.take() {
                f.flush().map_err(io::Error::other)?;
                drop(f);
            }
            std::fs::rename(&c.temp_path, &c.final_path).map_err(io::Error::other)?;
            self.temps.retain(|p| p != &c.temp_path);
            self.files_done += 1;
            let name = self.last_name.clone();
            self.emit(&name, true);
        }
        Ok(())
    }
}

/// End a tar extraction on a read error: a canceled read is a normal
/// canceled report with the counts so far, anything else is an error.
fn tar_read_error(e: io::Error, cancel: &AtomicBool, files: u64, bytes: u64) -> Result<ExtractReport, String> {
    if is_canceled_io(&e) && cancel.load(Ordering::Relaxed) {
        Ok(ExtractReport { files, bytes, canceled: true })
    } else {
        Err(format!("Damaged archive: {e}"))
    }
}

/// One file of the raw ZIP extraction path.
struct RawZipFile {
    name: String,
    final_path: PathBuf,
    temp_path: PathBuf,
    offset: u64,
    csize: u64,
    usize_size: u64,
    crc: u32,
    method: u16,
}

struct ZipCdEntry {
    name: String,
    is_dir: bool,
    is_link: bool,
    size: u64,
    csize: u64,
    offset: u64,
    crc: u32,
    method: u16,
    flags: u16,
}

/// Central-directory entries of a plain single-disk ZIP (no ZIP64). Returns
/// `None` for anything unusual so the caller falls back to the zip crate /
/// `rarchive` path.
fn zip_cd_entries(archive: &str) -> Option<Vec<ZipCdEntry>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = File::open(archive).ok()?;
    let len = f.seek(SeekFrom::End(0)).ok()?;
    if len < 22 {
        return None;
    }
    let tail_len = len.min(22 + 0xFFFF + 20);
    let mut tail = vec![0u8; tail_len as usize];
    f.seek(SeekFrom::Start(len - tail_len)).ok()?;
    f.read_exact(&mut tail).ok()?;
    let at = (0..tail.len().saturating_sub(21)).rev().find(|&i| {
        zip_u32(&tail, i) == 0x0605_4b50 && i + 22 + zip_u16(&tail, i + 20) as usize <= tail.len()
    })?;
    let e = &tail[at..];
    if at >= 20 && zip_u32(&tail, at - 20) == 0x0706_4b50 {
        return None;
    }
    if zip_u16(e, 4) != 0 || zip_u16(e, 6) != 0 {
        return None;
    }
    let count = zip_u16(e, 10) as usize;
    if count == 0xFFFF {
        return None;
    }
    let cd_size = zip_u32(e, 12) as u64;
    let cd_offset = zip_u32(e, 16) as u64;
    if cd_size == 0xFFFF_FFFF || cd_offset == 0xFFFF_FFFF {
        return None;
    }
    let eocd_pos = len - tail_len + at as u64;
    let shift = eocd_pos.checked_sub(cd_offset + cd_size).unwrap_or(0);
    // Prepended data (self-extracting stub) moves every local header; use the zip-crate fallback.
    if shift != 0 {
        return None;
    }
    let start = cd_offset + shift;
    if cd_size > len || count > (cd_size as usize) / 46 + 1 || start.checked_add(cd_size)? > len {
        return None;
    }
    let mut cd = vec![0u8; cd_size as usize];
    f.seek(SeekFrom::Start(start)).ok()?;
    f.read_exact(&mut cd).ok()?;
    let mut out = Vec::with_capacity(count);
    let mut i = 0usize;
    while i + 46 <= cd.len() && zip_u32(&cd, i) == 0x0201_4b50 {
        let h = &cd[i..];
        let made_by = zip_u16(h, 4);
        let flags = zip_u16(h, 8);
        let method = zip_u16(h, 10);
        let crc = zip_u32(h, 16);
        let csize = zip_u32(h, 20) as u64;
        let size = zip_u32(h, 24) as u64;
        let nlen = zip_u16(h, 28) as usize;
        let xlen = zip_u16(h, 30) as usize;
        let clen = zip_u16(h, 32) as usize;
        let disk = zip_u16(h, 34);
        let external = zip_u32(h, 38);
        let offset = zip_u32(h, 42) as u64;
        let rec = 46 + nlen + xlen + clen;
        if i + rec > cd.len() {
            return None;
        }
        if csize == 0xFFFF_FFFF || size == 0xFFFF_FFFF || offset == 0xFFFF_FFFF || disk != 0 {
            return None;
        }
        let raw_name = &h[46..46 + nlen];
        let extra = &h[46 + nlen..46 + nlen + xlen];
        let mut unicode_name: Option<String> = None;
        let mut x = 0usize;
        while x + 4 <= extra.len() {
            let (id, n) = (zip_u16(extra, x), zip_u16(extra, x + 2) as usize);
            let d = &extra[x + 4..(x + 4 + n).min(extra.len())];
            if id == 0x7075 && d.len() > 5 && d[0] == 1 && zip_u32(d, 1) == crc32fast::hash(raw_name) {
                unicode_name = std::str::from_utf8(&d[5..]).ok().map(str::to_string);
            }
            x += 4 + n;
        }
        let utf8 = flags & 0x800 != 0;
        let name = match unicode_name {
            Some(n) => n,
            None => match std::str::from_utf8(raw_name) {
                Ok(s) => s.to_string(),
                Err(_) if utf8 => String::from_utf8_lossy(raw_name).into_owned(),
                Err(_) => return None,
            },
        };
        let host = made_by >> 8;
        let unix_mode = external >> 16;
        let is_dir = name.ends_with('/')
            || name.ends_with('\\')
            || (host == 0 && external & 0x10 != 0)
            || (host == 3 && unix_mode & 0o170000 == 0o040000);
        let is_link = host == 3 && unix_mode & 0o170000 == 0o120000;
        let mut name = name.replace('\\', "/");
        if is_dir {
            while name.ends_with('/') {
                name.pop();
            }
        }
        out.push(ZipCdEntry { name, is_dir, is_link, size, csize, offset, crc, method, flags });
        i += rec;
    }
    if i != cd.len() || out.len() != count {
        return None;
    }
    Some(out)
}

/// Fast ZIP extraction without reopening the archive per worker: read the
/// central directory once, then each worker seeks and inflates its entries
/// with flate2 and checks the CRC-32 itself. Returns `Ok(None)` when the
/// archive needs the zip-crate/`rarchive` path.
fn extract_zip_fast_raw(
    archive: &str,
    dest: &Path,
    wanted: Option<&dyn Fn(&str, bool) -> bool>,
    password: Option<&str>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(&ExtractProgress),
) -> Result<Option<ExtractReport>, String> {
    use std::io::{BufReader, Read, Seek, SeekFrom};
    use std::sync::atomic::{AtomicU64, AtomicUsize};
    use std::sync::Mutex;
    if password.is_some() {
        return Ok(None);
    }
    let Some(entries) = zip_cd_entries(archive) else {
        return Ok(None);
    };
    let archive_len = File::open(archive).and_then(|f| f.metadata()).map(|m| m.len()).unwrap_or(0);
    if archive_len == 0 {
        return Ok(None);
    }
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut files: Vec<RawZipFile> = Vec::new();
    let mut seen_files: HashSet<String> = HashSet::new();
    let mut files_total = 0u64;
    let mut bytes_total = 0u64;
    for e in entries {
        if e.flags & 1 != 0 || e.flags & 0x40 != 0 {
            return Ok(None);
        }
        if e.method != 0 && e.method != 8 {
            return Ok(None);
        }
        if e.is_link {
            continue;
        }
        let name = normalize_entry(&e.name);
        if name.is_empty() {
            continue;
        }
        if e.is_dir {
            if wanted.map_or(true, |w| w(&name, true)) {
                let rel = safe_rel_path(&name)?;
                dirs.push(dest.join(rel));
            }
            continue;
        }
        if unsafe_entry_name(&name) {
            return Err(format!("Unsafe path in archive: {name}"));
        }
        if !wanted.map_or(true, |w| w(&name, false)) {
            continue;
        }
        let rel = safe_rel_path(&name)?;
        let key = rel.to_string_lossy().replace('/', "\\").to_lowercase();
        if !seen_files.insert(key) {
            // Duplicate or case-colliding file names share one destination; the
            // sequential rarchive path writes them in entry order (last wins).
            return Ok(None);
        }
        let final_path = dest.join(rel);
        let temp_path = tmp_path_for(&final_path);
        files_total += 1;
        bytes_total += e.size;
        files.push(RawZipFile {
            name,
            final_path,
            temp_path,
            offset: e.offset,
            csize: e.csize,
            usize_size: e.size,
            crc: e.crc,
            method: e.method,
        });
    }
    for d in &dirs {
        std::fs::create_dir_all(d).map_err(|e| format!("Cannot create folder: {e}"))?;
    }
    let mut parents: HashSet<PathBuf> = HashSet::new();
    for it in &files {
        if let Some(p) = it.final_path.parent() {
            parents.insert(p.to_path_buf());
        }
    }
    for p in &parents {
        std::fs::create_dir_all(p).map_err(|e| format!("Cannot create folder: {e}"))?;
    }
    let done_files = AtomicU64::new(0);
    let done_bytes = AtomicU64::new(0);
    let current_idx = AtomicUsize::new(0);
    let first_err: Mutex<Option<String>> = Mutex::new(None);
    if !files.is_empty() && !cancel.load(Ordering::Relaxed) {
        let next = AtomicUsize::new(0);
        let stop = AtomicBool::new(false);
        let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 16).min(files.len());
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        std::thread::scope(|scope| {
            for _ in 0..threads {
                let tx = tx.clone();
                let next = &next;
                let stop = &stop;
                let done_files = &done_files;
                let done_bytes = &done_bytes;
                let current_idx = &current_idx;
                let first_err = &first_err;
                let files = &files;
                scope.spawn(move || {
                    let _tx = tx;
                    let set_err = |msg: String| {
                        let mut g = first_err.lock().unwrap();
                        if g.is_none() {
                            *g = Some(msg);
                        }
                        stop.store(true, Ordering::Relaxed);
                    };
                    let mut handle = match File::open(archive) {
                        Ok(f) => f,
                        Err(_) => {
                            set_err("Cannot read archive".into());
                            return;
                        }
                    };
                    let mut buf = vec![0u8; 256 * 1024];
                    loop {
                        if stop.load(Ordering::Relaxed) || cancel.load(Ordering::Relaxed) {
                            break;
                        }
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= files.len() {
                            break;
                        }
                        let it = &files[i];
                        current_idx.store(i, Ordering::Relaxed);
                        let mut ok = true;
                        let mut canceled_run = false;
                        match handle.seek(SeekFrom::Start(it.offset)).and_then(|_| handle.read_exact(&mut buf[..30]).map(|_| ())) {
                            Ok(()) => {}
                            Err(e) => {
                                set_err(format!("Damaged archive: {e}"));
                                break;
                            }
                        }
                        if u32::from_le_bytes(buf[0..4].try_into().unwrap()) != 0x0403_4b50 {
                            set_err(format!("Damaged archive: bad local header in {}", it.name));
                            break;
                        }
                        let nlen = u16::from_le_bytes([buf[26], buf[27]]) as u64;
                        let xlen = u16::from_le_bytes([buf[28], buf[29]]) as u64;
                        let data_start = it.offset + 30 + nlen + xlen;
                        if data_start.checked_add(it.csize).map_or(true, |end| end > archive_len) {
                            set_err(format!("Damaged archive: bad data offset in {}", it.name));
                            break;
                        }
                        let mut out = match File::create(&it.temp_path) {
                            Ok(f) => f,
                            Err(e) => {
                                set_err(format!("Cannot write file: {e}"));
                                break;
                            }
                        };
                        if let Err(e) = handle.seek(SeekFrom::Start(data_start)) {
                            set_err(format!("Damaged archive: {e}"));
                            ok = false;
                        }
                        let mut written = 0u64;
                        let mut hasher = crc32fast::Hasher::new();
                        if ok {
                            match it.method {
                                0 => {
                                    let mut left = it.csize;
                                    while left > 0 {
                                        if stop.load(Ordering::Relaxed) || cancel.load(Ordering::Relaxed) {
                                            ok = false;
                                            canceled_run = cancel.load(Ordering::Relaxed);
                                            break;
                                        }
                                        let want = left.min(buf.len() as u64) as usize;
                                        match handle.read(&mut buf[..want]) {
                                            Ok(0) => {
                                                set_err(format!("Damaged archive: unexpected end of file in {}", it.name));
                                                ok = false;
                                                break;
                                            }
                                            Ok(n) => {
                                                if let Err(e) = out.write_all(&buf[..n]) {
                                                    set_err(format!("Cannot write file: {e}"));
                                                    ok = false;
                                                    break;
                                                }
                                                hasher.update(&buf[..n]);
                                                written += n as u64;
                                                left -= n as u64;
                                                done_bytes.fetch_add(n as u64, Ordering::Relaxed);
                                            }
                                            Err(e) => {
                                                set_err(format!("Damaged archive: {e}"));
                                                ok = false;
                                                break;
                                            }
                                        }
                                    }
                                }
                                8 => {
                                    let take = (&mut handle).take(it.csize);
                                    let mut dec = flate2::bufread::DeflateDecoder::new(BufReader::with_capacity(64 * 1024, take));
                                    loop {
                                        if stop.load(Ordering::Relaxed) || cancel.load(Ordering::Relaxed) {
                                            ok = false;
                                            canceled_run = cancel.load(Ordering::Relaxed);
                                            break;
                                        }
                                        match dec.read(&mut buf) {
                                            Ok(0) => break,
                                            Ok(n) => {
                                                if let Err(e) = out.write_all(&buf[..n]) {
                                                    set_err(format!("Cannot write file: {e}"));
                                                    ok = false;
                                                    break;
                                                }
                                                hasher.update(&buf[..n]);
                                                written += n as u64;
                                                done_bytes.fetch_add(n as u64, Ordering::Relaxed);
                                            }
                                            Err(e) => {
                                                set_err(format!("Damaged archive: {e}"));
                                                ok = false;
                                                break;
                                            }
                                        }
                                    }
                                }
                                _ => unreachable!(),
                            }
                        }
                        if ok && written != it.usize_size {
                            set_err(format!("Damaged archive: size mismatch in {}", it.name));
                            ok = false;
                        }
                        if ok && hasher.finalize() != it.crc {
                            set_err(format!("Damaged archive: checksum mismatch in {}", it.name));
                            ok = false;
                        }
                        let _ = canceled_run;
                        drop(out);
                        if ok && !stop.load(Ordering::Relaxed) && !cancel.load(Ordering::Relaxed) {
                            match std::fs::rename(&it.temp_path, &it.final_path) {
                                Ok(()) => {
                                    done_files.fetch_add(1, Ordering::Relaxed);
                                }
                                Err(e) => {
                                    set_err(format!("Cannot finish file: {e}"));
                                    ok = false;
                                }
                            }
                        }
                        if !ok || stop.load(Ordering::Relaxed) || cancel.load(Ordering::Relaxed) {
                            let _ = std::fs::remove_file(&it.temp_path);
                        }
                    }
                });
            }
            drop(tx);
            let mut last_emit = Instant::now();
            loop {
                match rx.recv_timeout(std::time::Duration::from_millis(30)) {
                    Ok(()) => {}
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                        if last_emit.elapsed().as_millis() >= 100 {
                            last_emit = Instant::now();
                            let cur = files.get(current_idx.load(Ordering::Relaxed)).map(|f| f.name.clone()).unwrap_or_default();
                            progress(&ExtractProgress {
                                files_total,
                                bytes_total,
                                files_done: done_files.load(Ordering::Relaxed),
                                bytes_done: done_bytes.load(Ordering::Relaxed).min(bytes_total),
                                current: cur,
                            });
                        }
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        });
    }
    let files_done = done_files.load(Ordering::Relaxed);
    let bytes_done = done_bytes.load(Ordering::Relaxed);
    if cancel.load(Ordering::Relaxed) {
        return Ok(Some(ExtractReport { files: files_done, bytes: bytes_done, canceled: true }));
    }
    if let Some(e) = first_err.lock().unwrap().take() {
        return Err(e);
    }
    progress(&ExtractProgress {
        files_total,
        bytes_total,
        files_done: files_total,
        bytes_done: bytes_total,
        current: files.get(current_idx.load(Ordering::Relaxed)).map(|f| f.name.clone()).unwrap_or_default(),
    });
    Ok(Some(ExtractReport { files: files_done, bytes: bytes_done, canceled: false }))
}

/// One file of a plain ZIP extraction (parallel path).
struct ZipFastFile {
    idx: usize,
    name: String,
    final_path: PathBuf,
    temp_path: PathBuf,
}

/// Extract an unencrypted ZIP with Stored/Deflated entries on parallel
/// per-entry workers (one archive handle each). Returns `Ok(None)` when the
/// archive needs the `rarchive` path (encrypted, other compression method or
/// unreadable central directory), before anything is written.
fn extract_zip_fast(
    archive: &str,
    dest: &Path,
    wanted: Option<&dyn Fn(&str, bool) -> bool>,
    password: Option<&str>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(&ExtractProgress),
) -> Result<Option<ExtractReport>, String> {
    if let Some(report) = extract_zip_fast_raw(archive, dest, wanted, password, cancel, progress)? {
        return Ok(Some(report));
    }
    extract_zip_fast_crate(archive, dest, wanted, password, cancel, progress)
}

fn extract_zip_fast_crate(
    archive: &str,
    dest: &Path,
    wanted: Option<&dyn Fn(&str, bool) -> bool>,
    password: Option<&str>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(&ExtractProgress),
) -> Result<Option<ExtractReport>, String> {
    use std::sync::atomic::{AtomicU64, AtomicUsize};
    use std::sync::Mutex;
    if password.is_some() {
        return Ok(None);
    }
    let file = match File::open(archive) {
        Ok(f) => f,
        Err(_) => return Ok(None),
    };
    let mut za = match zip::ZipArchive::new(file) {
        Ok(z) => z,
        Err(_) => return Ok(None),
    };
    let count = za.len();
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut files: Vec<ZipFastFile> = Vec::new();
    let mut seen_files: HashSet<String> = HashSet::new();
    let mut files_total = 0u64;
    let mut bytes_total = 0u64;
    for i in 0..count {
        let (raw_name, is_dir, size, mode, method) = {
            let zf = match za.by_index(i) {
                Ok(f) => f,
                Err(_) => return Ok(None),
            };
            (zf.name().to_string(), zf.is_dir(), zf.size(), zf.unix_mode(), zf.compression())
        };
        if method != zip::CompressionMethod::Stored && method != zip::CompressionMethod::Deflated {
            return Ok(None);
        }
        let name = normalize_entry(&raw_name);
        if name.is_empty() {
            continue;
        }
        if mode.map_or(false, |m| m & 0o170000 == 0o120000) {
            continue;
        }
        if is_dir {
            if wanted.map_or(true, |w| w(&name, true)) {
                let rel = safe_rel_path(&name)?;
                dirs.push(dest.join(rel));
            }
            continue;
        }
        if unsafe_entry_name(&name) {
            return Err(format!("Unsafe path in archive: {name}"));
        }
        if !wanted.map_or(true, |w| w(&name, false)) {
            continue;
        }
        let rel = safe_rel_path(&name)?;
        let key = rel.to_string_lossy().replace('/', "\\").to_lowercase();
        if !seen_files.insert(key) {
            // Duplicate or case-colliding file names share one destination; the
            // sequential rarchive path writes them in entry order (last wins).
            return Ok(None);
        }
        let final_path = dest.join(rel);
        let temp_path = tmp_path_for(&final_path);
        files_total += 1;
        bytes_total += size;
        files.push(ZipFastFile { idx: i, name, final_path, temp_path });
    }
    for d in &dirs {
        std::fs::create_dir_all(d).map_err(|e| format!("Cannot create folder: {e}"))?;
    }
    for it in &files {
        if let Some(p) = it.final_path.parent() {
            std::fs::create_dir_all(p).map_err(|e| format!("Cannot create folder: {e}"))?;
        }
    }
    let done_files = AtomicU64::new(0);
    let done_bytes = AtomicU64::new(0);
    let current: Mutex<String> = Mutex::new(String::new());
    let active_temps: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
    let first_err: Mutex<Option<String>> = Mutex::new(None);
    if !files.is_empty() && !cancel.load(Ordering::Relaxed) {
        let next = AtomicUsize::new(0);
        let stop = AtomicBool::new(false);
        let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 8).min(files.len());
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        std::thread::scope(|scope| {
            for _ in 0..threads {
                let tx = tx.clone();
                let next = &next;
                let stop = &stop;
                let done_files = &done_files;
                let done_bytes = &done_bytes;
                let current = &current;
                let active_temps = &active_temps;
                let first_err = &first_err;
                let files = &files;
                scope.spawn(move || {
                    let _tx = tx;
                    let set_err = |msg: String| {
                        let mut g = first_err.lock().unwrap();
                        if g.is_none() {
                            *g = Some(msg);
                        }
                        stop.store(true, Ordering::Relaxed);
                    };
                    let opened = File::open(archive).ok().and_then(|f| zip::ZipArchive::new(f).ok());
                    let Some(mut ar) = opened else {
                        set_err("Cannot read archive".into());
                        return;
                    };
                    let mut buf = vec![0u8; 1024 * 1024];
                    loop {
                        if stop.load(Ordering::Relaxed) || cancel.load(Ordering::Relaxed) {
                            break;
                        }
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= files.len() {
                            break;
                        }
                        let it = &files[i];
                        *current.lock().unwrap() = it.name.clone();
                        let mut zf = match ar.by_index(it.idx) {
                            Ok(f) => f,
                            Err(e) => {
                                set_err(format!("Damaged archive: {e}"));
                                break;
                            }
                        };
                        let mut out = match File::create(&it.temp_path) {
                            Ok(f) => f,
                            Err(e) => {
                                set_err(format!("Cannot write file: {e}"));
                                break;
                            }
                        };
                        active_temps.lock().unwrap().push(it.temp_path.clone());
                        let mut ok = true;
                        loop {
                            if stop.load(Ordering::Relaxed) || cancel.load(Ordering::Relaxed) {
                                ok = false;
                                break;
                            }
                            match zf.read(&mut buf) {
                                Ok(0) => break,
                                Ok(n) => {
                                    if let Err(e) = out.write_all(&buf[..n]) {
                                        set_err(format!("Cannot write file: {e}"));
                                        ok = false;
                                        break;
                                    }
                                    done_bytes.fetch_add(n as u64, Ordering::Relaxed);
                                }
                                Err(e) => {
                                    let msg = if e.to_string().contains("Invalid checksum") {
                                        format!("Damaged archive: checksum mismatch in {}", it.name)
                                    } else {
                                        format!("Damaged archive: {e}")
                                    };
                                    set_err(msg);
                                    ok = false;
                                    break;
                                }
                            }
                        }
                        drop(zf);
                        drop(out);
                        if ok && !stop.load(Ordering::Relaxed) && !cancel.load(Ordering::Relaxed) {
                            match std::fs::rename(&it.temp_path, &it.final_path) {
                                Ok(()) => {
                                    active_temps.lock().unwrap().retain(|p| p != &it.temp_path);
                                    done_files.fetch_add(1, Ordering::Relaxed);
                                }
                                Err(e) => {
                                    set_err(format!("Cannot finish file: {e}"));
                                    ok = false;
                                }
                            }
                        }
                        if !ok {
                            let _ = std::fs::remove_file(&it.temp_path);
                            active_temps.lock().unwrap().retain(|p| p != &it.temp_path);
                        }
                    }
                });
            }
            drop(tx);
            let mut last_emit = Instant::now();
            loop {
                match rx.recv_timeout(std::time::Duration::from_millis(30)) {
                    Ok(()) => {}
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                        if last_emit.elapsed().as_millis() >= 100 {
                            last_emit = Instant::now();
                            let cur = current.lock().map(|g| g.clone()).unwrap_or_default();
                            progress(&ExtractProgress {
                                files_total,
                                bytes_total,
                                files_done: done_files.load(Ordering::Relaxed),
                                bytes_done: done_bytes.load(Ordering::Relaxed).min(bytes_total),
                                current: cur,
                            });
                        }
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        });
    }
    for t in active_temps.lock().unwrap().drain(..) {
        let _ = std::fs::remove_file(t);
    }
    let files_done = done_files.load(Ordering::Relaxed);
    let bytes_done = done_bytes.load(Ordering::Relaxed);
    if cancel.load(Ordering::Relaxed) {
        return Ok(Some(ExtractReport { files: files_done, bytes: bytes_done, canceled: true }));
    }
    if let Some(e) = first_err.lock().unwrap().take() {
        return Err(e);
    }
    progress(&ExtractProgress {
        files_total,
        bytes_total,
        files_done: files_total,
        bytes_done: bytes_total,
        current: current.lock().map(|g| g.clone()).unwrap_or_default(),
    });
    Ok(Some(ExtractReport { files: files_done, bytes: bytes_done, canceled: false }))
}

/// Extract archive entries into `dest`.
///
/// `wanted` decides which entries to write: it gets `(normalized path,
/// is_dir)`; `None` extracts everything. Files are written to a
/// `.coredir-part` temp name and renamed when complete. When `cancel` is set
/// the extraction stops, temp files are removed and `canceled` is true.
pub fn extract_wanted(
    archive: &str,
    dest: &Path,
    wanted: Option<&dyn Fn(&str, bool) -> bool>,
    password: Option<&str>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(&ExtractProgress),
) -> Result<ExtractReport, String> {
    let trimmed = archive.trim_end_matches(['\\', '/']);
    let fmt = format_of(trimmed).ok_or_else(|| "This file is not a supported archive.".to_string())?;
    if cancel.load(Ordering::Relaxed) {
        return Ok(ExtractReport { files: 0, bytes: 0, canceled: true });
    }
    std::fs::create_dir_all(dest).map_err(|e| format!("Cannot create the destination folder: {e}"))?;
    if fmt == Format::Zip {
        if let Some(report) = extract_zip_fast(trimmed, dest, wanted, password, cancel, progress)? {
            return Ok(report);
        }
    }
    match fmt {
        Format::Zip | Format::SevenZ | Format::Rar => {
            let ar = open_ra(trimmed, password)?;
            if ar.needs_password() && password.is_none() {
                return Err("This archive is encrypted. A password is needed.".into());
            }
            if let Some(pw) = password {
                if ar.needs_password() {
                    ar.verify_password().map_err(map_ra_error)?;
                }
                let _ = pw;
            }
            let mut files_total = 0u64;
            let mut bytes_total = 0u64;
            for e in ar.entries() {
                if e.is_dir || e.is_link {
                    continue;
                }
                let name = normalize_entry(&e.name);
                if name.is_empty() {
                    continue;
                }
                // Fail closed: an archive with a zip-slip path is rejected as a
                // whole, even when only other entries were selected.
                if unsafe_entry_name(&name) {
                    return Err(format!("Unsafe path in archive: {name}"));
                }
                if wanted.map_or(true, |w| w(&name, false)) {
                    files_total += 1;
                    bytes_total += e.size;
                }
            }
            let mut sink = RaSink {
                dest: dest.to_path_buf(),
                wanted,
                cancel,
                progress,
                totals: (files_total, bytes_total),
                files_done: 0,
                bytes_done: 0,
                cur: None,
                temps: Vec::new(),
                last_emit: Instant::now(),
                last_name: String::new(),
            };
            let res = ar.extract(&mut sink);
            let files = sink.files_done;
            let bytes = sink.bytes_done;
            match res {
                Ok(()) => {
                    sink.cleanup_temps();
                    if cancel.load(Ordering::Relaxed) {
                        Ok(ExtractReport { files, bytes, canceled: true })
                    } else {
                        Ok(ExtractReport { files, bytes, canceled: false })
                    }
                }
                Err(e) => {
                    let canceled = cancel.load(Ordering::Relaxed);
                    sink.cleanup_temps();
                    if canceled {
                        Ok(ExtractReport { files, bytes, canceled: true })
                    } else {
                        match e {
                            rarchive::Error::Io(io) if is_canceled_io(&io) => {
                                Ok(ExtractReport { files, bytes, canceled: true })
                            }
                            other => Err(map_ra_error(other)),
                        }
                    }
                }
            }
        }
        Format::Tar | Format::TarGz => {
            let file = File::open(trimmed).map_err(|e| format!("Cannot open archive: {e}"))?;
            let reader: Box<dyn Read> = if fmt == Format::TarGz {
                Box::new(flate2::read::GzDecoder::new(file))
            } else {
                Box::new(file)
            };
            let mut tar = tar::Archive::new(reader);
            let entries = tar.entries().map_err(|e| format!("Damaged archive: {e}"))?;
            let mut files_done = 0u64;
            let mut bytes_done = 0u64;
            let mut last_emit = Instant::now();
            let mut emit = |files_done: u64, bytes_done: u64, current: &str| {
                if last_emit.elapsed().as_millis() < 100 && !current.is_empty() {
                    return;
                }
                last_emit = Instant::now();
                (progress)(&ExtractProgress {
                    files_total: 0,
                    bytes_total: 0,
                    files_done,
                    bytes_done,
                    current: current.to_string(),
                });
            };
            let cleanup = |temp: &mut Option<PathBuf>| {
                if let Some(t) = temp.take() {
                    let _ = std::fs::remove_file(t);
                }
            };
            for entry in entries {
                if cancel.load(Ordering::Relaxed) {
                    return Ok(ExtractReport { files: files_done, bytes: bytes_done, canceled: true });
                }
                let mut entry = match entry {
                    Ok(e) => e,
                    Err(e) => return tar_read_error(e, cancel, files_done, bytes_done),
                };
                let raw = match entry.path() {
                    Ok(p) => p.to_string_lossy().to_string(),
                    Err(e) => return tar_read_error(e, cancel, files_done, bytes_done),
                };
                let name = normalize_entry(&raw);
                if name.is_empty() {
                    continue;
                }
                if unsafe_entry_name(&name) {
                    return Err(format!("Unsafe path in archive: {name}"));
                }
                let kind = entry.header().entry_type();
                let is_dir = kind.is_dir();
                if is_dir {
                    let want = wanted.map_or(true, |w| w(&name, true));
                    if want {
                        let rel = safe_rel_path(&name)?;
                        std::fs::create_dir_all(dest.join(rel)).map_err(|e| format!("Cannot create folder: {e}"))?;
                    }
                    continue;
                }
                if !kind.is_file() {
                    continue;
                }
                let want = wanted.map_or(true, |w| w(&name, false));
                if !want {
                    continue;
                }
                let rel = safe_rel_path(&name)?;
                let final_path = dest.join(rel);
                if let Some(parent) = final_path.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| format!("Cannot create folder: {e}"))?;
                }
                let temp_path = tmp_path_for(&final_path);
                let mut temp = Some(temp_path.clone());
                let out = File::create(&temp_path).map_err(|e| format!("Cannot write file: {e}"));
                let mut out = match out {
                    Ok(f) => BufWriter::with_capacity(256 * 1024, f),
                    Err(e) => {
                        cleanup(&mut temp);
                        return Err(e);
                    }
                };
                let mut buf = vec![0u8; 256 * 1024];
                loop {
                    if cancel.load(Ordering::Relaxed) {
                        drop(out);
                        cleanup(&mut temp);
                        return Ok(ExtractReport { files: files_done, bytes: bytes_done, canceled: true });
                    }
                    let n = match entry.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => n,
                        Err(e) => {
                            drop(out);
                            cleanup(&mut temp);
                            return tar_read_error(e, cancel, files_done, bytes_done);
                        }
                    };
                    if let Err(e) = out.write_all(&buf[..n]) {
                        drop(out);
                        cleanup(&mut temp);
                        return Err(format!("Cannot write file: {e}"));
                    }
                    bytes_done += n as u64;
                    emit(files_done, bytes_done, &name);
                }
                if let Err(e) = out.flush() {
                    drop(out);
                    cleanup(&mut temp);
                    return Err(format!("Cannot write file: {e}"));
                }
                drop(out);
                if let Err(e) = std::fs::rename(&temp_path, &final_path) {
                    cleanup(&mut temp);
                    return Err(format!("Cannot finish file: {e}"));
                }
                files_done += 1;
                emit(files_done, bytes_done, "");
            }
            Ok(ExtractReport {
                files: files_done,
                bytes: bytes_done,
                canceled: cancel.load(Ordering::Relaxed),
            })
        }
    }
}

/// Extract everything in an archive.
pub fn extract_all(
    archive: &str,
    dest: &Path,
    password: Option<&str>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(&ExtractProgress),
) -> Result<ExtractReport, String> {
    extract_wanted(archive, dest, None, password, cancel, progress)
}

/// Extract one file entry (`entry_name` is the normalized archive path).
pub fn extract_single(
    archive: &str,
    entry_name: &str,
    dest_dir: &Path,
    password: Option<&str>,
) -> Result<PathBuf, String> {
    let want = normalize_entry(entry_name);
    let cancel = AtomicBool::new(false);
    let filter = |name: &str, is_dir: bool| !is_dir && name == want;
    let mut noop = |_: &ExtractProgress| {};
    let report = extract_wanted(archive, dest_dir, Some(&filter), password, &cancel, &mut noop)?;
    if report.canceled || report.files == 0 {
        return Err("The file could not be extracted from the archive.".into());
    }
    let rel = safe_rel_path(&want)?;
    Ok(dest_dir.join(rel))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("coredir-archive-test-{}-{}", std::process::id(), tag));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn make_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let f = File::create(path).unwrap();
        let mut z = zip::ZipWriter::new(f);
        let opts = zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in entries {
            if name.ends_with('/') {
                z.add_directory(*name, opts).unwrap();
            } else {
                z.start_file(*name, opts).unwrap();
                z.write_all(data).unwrap();
            }
        }
        z.finish().unwrap();
    }

    fn make_tar_gz(path: &Path, entries: &[(&str, &[u8])]) {
        let f = File::create(path).unwrap();
        let enc = flate2::write::GzEncoder::new(f, flate2::Compression::default());
        let mut b = tar::Builder::new(enc);
        for (name, data) in entries {
            let mut h = tar::Header::new_gnu();
            h.set_size(data.len() as u64);
            h.set_mode(0o644);
            h.set_mtime(1_700_000_000);
            h.set_cksum();
            b.append_data(&mut h, *name, *data).unwrap();
        }
        let enc = b.into_inner().unwrap();
        enc.finish().unwrap();
    }

    fn names(l: &Listing) -> Vec<(String, bool)> {
        l.entries.iter().map(|e| (e.name.clone(), e.is_dir)).collect()
    }

    #[test]
    fn split_archive_path_finds_archive_and_inner_folder() {
        let d = temp_dir("split");
        let zip = d.join("a.zip");
        make_zip(&zip, &[("in/one.txt", b"1")]);
        let zs = zip.to_string_lossy().to_string();
        let root = split_archive_path(&zs).unwrap();
        assert_eq!(root.archive, zs);
        assert_eq!(root.inner, "");
        assert_eq!(root.format, Format::Zip);
        let inside = split_archive_path(&format!("{zs}\\in\\sub")).unwrap();
        assert_eq!(inside.inner, "in/sub");
        let tgz = d.join("b.tar.gz");
        make_tar_gz(&tgz, &[("x.txt", b"x")]);
        let ts = tgz.to_string_lossy().to_string();
        assert_eq!(split_archive_path(&format!("{ts}\\folder")).unwrap().format, Format::TarGz);
        // A folder that ends in .zip is not an archive.
        let folder = d.join("notzip.zip");
        std::fs::create_dir_all(&folder).unwrap();
        assert!(split_archive_path(&folder.to_string_lossy()).is_none());
        assert!(split_archive_path(r"D:\no\such.zip\x").is_none());
        assert_eq!(format_of("C:\\x\\A.ZIP"), Some(Format::Zip));
        assert_eq!(format_of("C:\\x\\a.7z"), Some(Format::SevenZ));
        assert_eq!(format_of("C:\\x\\a.rar"), Some(Format::Rar));
        assert_eq!(format_of("C:\\x\\a.tar"), Some(Format::Tar));
        assert_eq!(format_of("C:\\x\\a.txt"), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn zip_browse_nested_and_unicode_folders() {
        let d = temp_dir("zipbrowse");
        let zip = d.join("a.zip");
        make_zip(
            &zip,
            &[
                ("docs/", b""),
                ("docs/readme.txt", b"hello"),
                ("docs/sub/deep.txt", b"deep"),
                ("caf\u{00e9}/\u{65e5}\u{672c}\u{8a9e}.txt", "unicode".as_bytes()),
                ("root.txt", b"root"),
            ],
        );
        let zs = zip.to_string_lossy().to_string();
        let ar = split_archive_path(&zs).unwrap();
        let root = list_folder(&ar.archive, &ar.inner, None).unwrap();
        assert_eq!(
            names(&root),
            vec![
                ("docs".to_string(), true),
                ("caf\u{00e9}".to_string(), true),
                ("root.txt".to_string(), false)
            ]
        );
        assert_eq!(root.total_entries, 5);
        let docs = list_folder(&zs, "docs", None).unwrap();
        let mut dn = names(&docs);
        dn.sort();
        assert_eq!(dn, vec![("readme.txt".to_string(), false), ("sub".to_string(), true)]);
        let sub = list_folder(&zs, r"docs\sub", None).unwrap();
        assert_eq!(names(&sub), vec![("deep.txt".to_string(), false)]);
        assert_eq!(sub.entries[0].size, 4);
        let uni = list_folder(&zs, "caf\u{00e9}", None).unwrap();
        assert_eq!(uni.entries[0].name, "\u{65e5}\u{672c}\u{8a9e}.txt");
        assert!(list_folder(&zs, "missing", None).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn zip_extract_subtree_writes_files_atomically() {
        let d = temp_dir("zipextract");
        let zip = d.join("a.zip");
        make_zip(
            &zip,
            &[("docs/a.txt", b"aaa"), ("docs/sub/b.txt", b"bbbb"), ("other.txt", b"no")],
        );
        let zs = zip.to_string_lossy().to_string();
        let dest = d.join("out");
        let cancel = AtomicBool::new(false);
        let filter = |name: &str, _dir: bool| name == "docs" || name.starts_with("docs/");
        let mut last = ExtractProgress::default();
        let mut prog = |p: &ExtractProgress| last = p.clone();
        let rep = extract_wanted(&zs, &dest, Some(&filter), None, &cancel, &mut prog).unwrap();
        assert_eq!(rep, ExtractReport { files: 2, bytes: 7, canceled: false });
        assert_eq!(std::fs::read(dest.join("docs/a.txt")).unwrap(), b"aaa");
        assert_eq!(std::fs::read(dest.join("docs/sub/b.txt")).unwrap(), b"bbbb");
        assert!(!dest.join("other.txt").exists());
        assert_eq!(last.files_total, 2);
        assert_eq!(last.bytes_total, 7);
        assert_eq!(last.files_done, 2);
        assert!(last.bytes_done >= 7);
        // No temp files left.
        let mut stack = vec![dest.clone()];
        while let Some(dir) = stack.pop() {
            for e in std::fs::read_dir(&dir).unwrap() {
                let e = e.unwrap();
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else {
                    assert!(!p.to_string_lossy().ends_with(PART_SUFFIX), "temp left: {}", p.display());
                }
            }
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn absolute_and_unsafe_entry_names_are_flagged() {
        assert_eq!(normalize_entry("/abs.txt"), "/abs.txt");
        assert!(unsafe_entry_name(&normalize_entry("/abs.txt")));
        assert!(unsafe_entry_name(&normalize_entry("a/../../b.txt")));
        assert!(unsafe_entry_name(&normalize_entry("C:drive.txt")));
        assert!(safe_rel_path("/abs.txt").is_err());
        assert!(safe_rel_path("a/../b.txt").is_err());
        assert_eq!(normalize_entry("./a\\b.txt"), "a/b.txt");
        assert!(!unsafe_entry_name(&normalize_entry("dir/file.txt")));
        assert_eq!(safe_rel_path("dir/file.txt").unwrap(), PathBuf::from("dir").join("file.txt"));
    }

    #[test]
    fn zip_slip_paths_are_rejected_and_nothing_escapes() {
        let d = temp_dir("zipslip");
        let zip = d.join("evil.zip");
        make_zip(&zip, &[("..\\escape.txt", b"evil"), ("/abs.txt", b"evil"), ("C:drive.txt", b"evil"), ("good.txt", b"ok")]);
        let zs = zip.to_string_lossy().to_string();
        // The listing hides unsafe names.
        let l = list_folder(&zs, "", None).unwrap();
        // `..`, the drive prefix and the absolute `/abs.txt` path never reach
        // the list; only the safe entry is shown.
        assert_eq!(names(&l), vec![("good.txt".to_string(), false)]);
        let dest = d.join("out");
        let cancel = AtomicBool::new(false);
        let mut prog = |_: &ExtractProgress| {};
        let err = extract_all(&zs, &dest, None, &cancel, &mut prog).unwrap_err();
        assert!(err.contains("Unsafe path"), "unexpected error: {err}");
        assert!(!d.join("escape.txt").exists());
        assert!(!d.join("abs.txt").exists());
        assert!(!dest.exists() || !dest.join("C:drive.txt").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn tar_gz_browse_extract_and_cancel() {
        let d = temp_dir("targz");
        let tgz = d.join("a.tar.gz");
        make_tar_gz(&tgz, &[("a/one.txt", b"one"), ("a/two.txt", b"two"), ("top.txt", b"top")]);
        let ts = tgz.to_string_lossy().to_string();
        let root = list_folder(&ts, "", None).unwrap();
        assert_eq!(names(&root), vec![("a".to_string(), true), ("top.txt".to_string(), false)]);
        let a = list_folder(&ts, "a", None).unwrap();
        assert_eq!(names(&a), vec![("one.txt".to_string(), false), ("two.txt".to_string(), false)]);
        assert!(a.entries[0].mtime > 132_000_000_000_000_000);
        let dest = d.join("out");
        let cancel = AtomicBool::new(false);
        let mut prog = |_: &ExtractProgress| {};
        let rep = extract_all(&ts, &dest, None, &cancel, &mut prog).unwrap();
        assert_eq!(rep.files, 3);
        assert_eq!(std::fs::read(dest.join("a/two.txt")).unwrap(), b"two");
        // Cancel after the first file: temp files are gone, report canceled.
        let dest2 = d.join("out2");
        let cancel2 = AtomicBool::new(false);
        let mut n = 0;
        let mut prog2 = |p: &ExtractProgress| {
            if p.files_done >= 1 {
                cancel2.store(true, Ordering::Relaxed);
                n += 1;
            }
        };
        let rep2 = extract_wanted(
            &ts,
            &dest2,
            Some(&|name: &str, _dir: bool| name.starts_with("a/")),
            None,
            &cancel2,
            &mut prog2,
        )
        .unwrap();
        assert!(rep2.canceled);
        assert!(rep2.files < 2);
        assert!(n >= 1);
        let mut stack = vec![dest2.clone()];
        while let Some(dir) = stack.pop() {
            for e in std::fs::read_dir(&dir).unwrap() {
                let e = e.unwrap();
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else {
                    assert!(!p.to_string_lossy().ends_with(PART_SUFFIX), "temp left: {}", p.display());
                }
            }
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn corrupt_archive_returns_error_not_panic() {
        let d = temp_dir("corrupt");
        let bad = d.join("bad.zip");
        std::fs::write(&bad, vec![0x5Au8; 4096]).unwrap();
        let bs = bad.to_string_lossy().to_string();
        let err = list_folder(&bs, "", None).unwrap_err();
        assert!(!err.is_empty());
        let cancel = AtomicBool::new(false);
        let mut prog = |_: &ExtractProgress| {};
        let dest = d.join("out");
        assert!(extract_all(&bs, &dest, None, &cancel, &mut prog).is_err());
        // Truncated ZIP: valid start, missing central directory.
        let good = d.join("good.zip");
        make_zip(&good, &[("a.txt", b"hello world")]);
        let bytes = std::fs::read(&good).unwrap();
        let cut = d.join("cut.zip");
        std::fs::write(&cut, &bytes[..bytes.len() / 2]).unwrap();
        assert!(list_folder(&cut.to_string_lossy(), "", None).is_err());
        // A bad 7z and RAR name also fail cleanly.
        let bad7 = d.join("bad.7z");
        std::fs::write(&bad7, b"not a 7z").unwrap();
        assert!(list_folder(&bad7.to_string_lossy(), "", None).is_err());
        let badrar = d.join("bad.rar");
        std::fs::write(&badrar, b"not a rar").unwrap();
        assert!(list_folder(&badrar.to_string_lossy(), "", None).is_err());
        // Not an archive type at all.
        assert!(list_folder(&good.to_string_lossy().replace(".zip", ".txt"), "x", None).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn single_entry_extract_and_cancel_before_start() {
        let d = temp_dir("single");
        let zip = d.join("a.zip");
        make_zip(&zip, &[("dir/a.txt", b"alpha"), ("dir/b.txt", b"beta")]);
        let zs = zip.to_string_lossy().to_string();
        let dest = d.join("open");
        let p = extract_single(&zs, "dir/b.txt", &dest, None).unwrap();
        assert_eq!(p, dest.join("dir/b.txt"));
        assert_eq!(std::fs::read(&p).unwrap(), b"beta");
        assert!(!dest.join("dir/a.txt").exists());
        assert!(extract_single(&zs, "dir/missing.txt", &dest, None).is_err());
        let dest2 = d.join("none");
        let cancel = AtomicBool::new(true);
        let mut prog = |_: &ExtractProgress| {};
        let rep = extract_all(&zs, &dest2, None, &cancel, &mut prog).unwrap();
        assert!(rep.canceled && rep.files == 0 && rep.bytes == 0);
        assert!(!dest2.exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn ten_thousand_entry_zip_lists_roots_and_folders() {
        let d = temp_dir("tenk");
        let zip = d.join("tenk.zip");
        {
            let f = File::create(&zip).unwrap();
            let mut z = zip::ZipWriter::new(f);
            let opts = zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Stored);
            for i in 0..10_000 {
                z.start_file(format!("dir-{:02}/file-{:05}.txt", i / 100, i), opts).unwrap();
            }
            z.finish().unwrap();
        }
        let zs = zip.to_string_lossy().to_string();
        let root = list_folder(&zs, "", None).unwrap();
        assert_eq!(root.total_entries, 10_000);
        assert_eq!(root.entries.len(), 100);
        assert!(root.entries.iter().all(|e| e.is_dir));
        let folder = list_folder(&zs, "dir-42", None).unwrap();
        assert_eq!(folder.entries.len(), 100);
        assert_eq!(folder.entries[0].name, "file-04200.txt");
        assert!(root.warning.is_none());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn duplicate_and_case_colliding_zip_entries_fall_back_and_extract_last_wins() {
        let d = temp_dir("zipdup");
        let zip = d.join("dup.zip");
        make_zip(&zip, &[("dup.txt", b"first"), ("DUP.txt", b"second")]);
        let zs = zip.to_string_lossy().to_string();
        let dest = d.join("out");
        let cancel = AtomicBool::new(false);
        let mut prog = |_: &ExtractProgress| {};
        let rep = extract_all(&zs, &dest, None, &cancel, &mut prog).unwrap();
        assert_eq!(rep.files, 2);
        let entries: Vec<String> = std::fs::read_dir(&dest)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(entries.len(), 1, "one destination file expected on Windows: {entries:?}");
        assert_eq!(std::fs::read(dest.join("dup.txt")).unwrap(), b"second");
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn prepended_data_zip_falls_back_and_extracts() {
        let d = temp_dir("sfxzip");
        let zip = d.join("sfx.zip");
        make_zip(&zip, &[("payload.txt", b"stub payload")]);
        let mut bytes: Vec<u8> = vec![0x4d, 0x5a];
        bytes.extend(std::iter::repeat(0x90u8).take(98));
        bytes.extend(std::fs::read(&zip).unwrap());
        std::fs::write(&zip, &bytes).unwrap();
        let zs = zip.to_string_lossy().to_string();
        assert!(zip_cd_entries(&zs).is_none(), "raw path must skip archives with prepended data");
        let dest = d.join("out");
        let cancel = AtomicBool::new(false);
        let mut prog = |_: &ExtractProgress| {};
        let rep = extract_all(&zs, &dest, None, &cancel, &mut prog).unwrap();
        assert_eq!(rep.files, 1);
        assert_eq!(std::fs::read(dest.join("payload.txt")).unwrap(), b"stub payload");
        let _ = std::fs::remove_dir_all(&d);
    }
}
