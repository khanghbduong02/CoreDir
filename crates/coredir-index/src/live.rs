//! Live updates for a `.cdix` snapshot.
//!
//! A snapshot is immutable. Changes found by the `ReadDirectoryChangesW`
//! watch (`watch.rs`) or by the USN journal catch-up (`usn.rs`) are written
//! to an append-only `<volume>.delta` file next to the snapshot and kept in
//! memory; queries merge the snapshot with the delta. A snapshot rebuild
//! clears the delta: the base generation in the delta header must match the
//! snapshot generation, or the delta is ignored.
//!
//! Delta file layout (all integers little-endian):
//! - header, 64 bytes: magic `CDXD` (0..4), version 1 (4), reserved (5..8),
//!   base generation (8..16), USN journal id (16..24), saved USN (24..32),
//!   zeros (32..64);
//! - records, appended in order: kind (1 = upsert, 2 = delete), reserved (1),
//!   path length in bytes (2..4), attributes (4..8), size (8..16), last-write
//!   time (16..24), USN (24..32), then the UTF-8 path relative to the index
//!   root (`\` separated). A delete record carries the path only.
//!
//! A record is written before the change is visible to queries. A torn last
//! record (a crash in the middle of a write) is dropped at open; a complete
//! record with a bad kind, path or UTF-8 counts as an error and asks for a
//! rebuild. The delta asks for a rebuild (`LiveStats::needs_rebuild`) past
//! 50,000 records or 4 MB, on a watcher buffer overflow or watch error, and
//! when a deleted folder comes back.

use crate::builder::ScanOptions;
use crate::dirread::read_dir_entries;
use crate::index::NameIndex;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

pub(crate) const DELTA_MAGIC: [u8; 4] = *b"CDXD";
pub(crate) const DELTA_VERSION: u8 = 1;
pub(crate) const DELTA_HEADER_LEN: usize = 64;
pub(crate) const REC_UPSERT: u8 = 1;
pub(crate) const REC_DELETE: u8 = 2;
pub(crate) const REC_HEADER_LEN: usize = 32;
/// Delta size limits: past these the caller should rebuild the snapshot.
pub const DELTA_MAX_RECORDS: u64 = 50_000;
pub const DELTA_MAX_BYTES: u64 = 4 << 20;

/// One hit of a live query: the base snapshot merged with the delta.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveHit {
    pub name: String,
    /// Full path (index root + relative path).
    pub path: String,
    /// Path relative to the index root (`\` separated).
    pub rel_path: String,
    pub size: u64,
    pub mtime: u64,
    pub attrs: u32,
    /// True when the entry was added or changed by the live delta.
    pub live: bool,
}

/// Live-index counters (for the bench and reports).
#[derive(Clone, Copy, Debug, Default)]
pub struct LiveStats {
    pub base_entries: u64,
    pub delta_records: u64,
    pub delta_bytes: u64,
    pub delta_upserts: usize,
    pub delta_deletes: usize,
    /// Delta records that could not be written (0 = the delta is complete).
    pub delta_errors: u64,
    /// The caller should rebuild the snapshot (delta limits, overflow,
    /// restored folder, directory rename/delete seen by the USN catch-up).
    pub needs_rebuild: bool,
}

#[derive(Clone, Debug)]
struct LiveEntry {
    rel_path: String,
    parent_rel: String,
    name: String,
    size: u64,
    mtime: u64,
    attrs: u32,
}

impl LiveEntry {
    fn from_rel(rel: String, size: u64, mtime: u64, attrs: u32) -> Self {
        let (parent_rel, name) = match rel.rsplit_once('\\') {
            Some((p, n)) => (p.to_string(), n.to_string()),
            None => (String::new(), rel.clone()),
        };
        Self { rel_path: rel, parent_rel, name, size, mtime, attrs }
    }
}

struct DiskItem {
    name: String,
    size: u64,
    mtime: u64,
    attrs: u32,
}

fn strip_verbatim(p: &str) -> &str {
    p.strip_prefix(r"\\?\").unwrap_or(p)
}

fn normalize_root(root: &str) -> String {
    let mut s = strip_verbatim(root).replace('/', "\\");
    if !s.ends_with('\\') {
        s.push('\\');
    }
    s
}

fn fold(s: &str) -> String {
    s.to_ascii_lowercase()
}

/// Path relative to `root` (normalized with a trailing backslash), or `None`
/// when `full` is outside the root.
fn rel_of_full(root: &str, full: &str) -> Option<String> {
    let f = strip_verbatim(full).trim_end_matches('\\');
    let r = root.trim_end_matches('\\');
    let fb = f.as_bytes();
    let rb = r.as_bytes();
    if fb.len() == rb.len() {
        return if fb.eq_ignore_ascii_case(rb) { Some(String::new()) } else { None };
    }
    if fb.len() > rb.len() && fb[..rb.len()].eq_ignore_ascii_case(rb) && fb[rb.len()] == b'\\' {
        let rest = &f[rb.len() + 1..];
        Some(rest.to_string())
    } else {
        None
    }
}

/// Full parent folder path of a delta entry (index root + relative parent
/// folder), so `from:` matches the same folder text as snapshot entries.
fn full_parent(root: &str, parent_rel: &str) -> String {
    let r = root.trim_end_matches('\\');
    if parent_rel.is_empty() {
        r.to_string()
    } else {
        format!("{r}\\{parent_rel}")
    }
}

fn normalize_rel(rel: &str) -> Option<String> {
    let r = rel.replace('/', "\\");
    let r = r.trim_matches('\\');
    if r.is_empty() || r.split('\\').any(|c| c.is_empty() || c == "." || c == "..") {
        return None;
    }
    Some(r.to_string())
}

fn join_rel(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}\\{name}")
    }
}

#[cfg(windows)]
fn meta_of(md: &fs::Metadata) -> (bool, u32, u64, u64) {
    use std::os::windows::fs::MetadataExt;
    (md.is_dir(), md.file_attributes(), md.len(), md.last_write_time())
}

#[cfg(not(windows))]
fn meta_of(md: &fs::Metadata) -> (bool, u32, u64, u64) {
    use std::time::UNIX_EPOCH;
    const UNIX_TO_FILETIME: u64 = 116_444_736_000_000_000;
    let mut attrs = 0u32;
    if md.is_dir() {
        attrs |= 0x10;
    }
    if md.file_type().is_symlink() {
        attrs |= 0x400;
    }
    let mtime = match md.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()) {
        Some(d) => UNIX_TO_FILETIME + d.as_secs() * 10_000_000 + d.subsec_nanos() as u64 / 100,
        None => 0,
    };
    (md.is_dir(), attrs, md.len(), mtime)
}

/// A `.cdix` snapshot plus its delta: queries see both, and file changes are
/// appended to the delta file and the in-memory overlay.
pub struct LiveIndex {
    base: NameIndex,
    root: String,
    delta_path: PathBuf,
    file: Option<File>,
    options: ScanOptions,
    generation: u64,
    journal_id: u64,
    last_usn: u64,
    upserts: HashMap<String, LiveEntry>,
    deletes: HashSet<String>,
    delta_records: u64,
    delta_bytes: u64,
    errors: u64,
    needs_rebuild: bool,
}

impl LiveIndex {
    /// Open a snapshot and its delta file (`<name>.delta` next to the
    /// snapshot, created when missing). A delta written for another base
    /// generation is ignored and replaced.
    pub fn open(base_path: &Path) -> Result<Self, String> {
        let base = NameIndex::open(base_path)?;
        let stats = base.stats();
        let root = normalize_root(base.root());
        let delta_path = base_path.with_extension("delta");
        if let Some(parent) = delta_path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
            }
        }
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .open(&delta_path)
            .map_err(|e| format!("open {}: {e}", delta_path.display()))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)
            .map_err(|e| format!("read {}: {e}", delta_path.display()))?;
        let mut live = LiveIndex {
            base,
            root,
            delta_path: delta_path.clone(),
            file: Some(file),
            options: ScanOptions::default(),
            generation: stats.generation,
            journal_id: 0,
            last_usn: 0,
            upserts: HashMap::new(),
            deletes: HashSet::new(),
            delta_records: 0,
            delta_bytes: 0,
            errors: 0,
            needs_rebuild: false,
        };
        let mut valid_end: Option<usize> = None;
        if bytes.len() >= DELTA_HEADER_LEN && bytes[0..4] == DELTA_MAGIC && bytes[4] == DELTA_VERSION {
            let gen = u64::from_le_bytes(bytes[8..16].try_into().unwrap());
            if gen == stats.generation {
                live.journal_id = u64::from_le_bytes(bytes[16..24].try_into().unwrap());
                live.last_usn = u64::from_le_bytes(bytes[24..32].try_into().unwrap());
                let mut off = DELTA_HEADER_LEN;
                let mut corrupt = false;
                while off + REC_HEADER_LEN <= bytes.len() {
                    let kind = bytes[off];
                    let plen = u16::from_le_bytes([bytes[off + 2], bytes[off + 3]]) as usize;
                    let rec_end = off + REC_HEADER_LEN + plen;
                    if rec_end > bytes.len() {
                        break; // torn last record
                    }
                    let attrs = u32::from_le_bytes(bytes[off + 4..off + 8].try_into().unwrap());
                    let size = u64::from_le_bytes(bytes[off + 8..off + 16].try_into().unwrap());
                    let mtime = u64::from_le_bytes(bytes[off + 16..off + 24].try_into().unwrap());
                    // A complete record with bad content is corruption, not a
                    // torn write: keep the records before it and ask for a
                    // rebuild so valid records after it are not lost silently.
                    let rel = std::str::from_utf8(&bytes[off + REC_HEADER_LEN..rec_end])
                        .ok()
                        .and_then(normalize_rel);
                    let Some(rel) = rel else {
                        corrupt = true;
                        break;
                    };
                    match kind {
                        REC_UPSERT => {
                            let entry = LiveEntry::from_rel(rel, size, mtime, attrs);
                            live.apply_upsert_mem(entry);
                        }
                        REC_DELETE => live.apply_delete_mem(&rel),
                        _ => {
                            corrupt = true;
                            break;
                        }
                    }
                    live.delta_records += 1;
                    off = rec_end;
                }
                if corrupt {
                    live.errors += 1;
                    live.needs_rebuild = true;
                }
                valid_end = Some(off);
            }
        }
        let file = live.file.as_mut().unwrap();
        match valid_end {
            Some(end) => {
                // Drop a torn tail so the next append starts on a record boundary.
                file.set_len(end as u64)
                    .map_err(|e| format!("truncate {}: {e}", delta_path.display()))?;
                file.seek(SeekFrom::Start(end as u64))
                    .map_err(|e| format!("seek {}: {e}", delta_path.display()))?;
                live.delta_bytes = end as u64;
            }
            None => {
                file.set_len(0)
                    .map_err(|e| format!("truncate {}: {e}", delta_path.display()))?;
                file.seek(SeekFrom::Start(0))
                    .map_err(|e| format!("seek {}: {e}", delta_path.display()))?;
                live.delta_bytes = 0;
                live.write_header()?;
                live.delta_bytes = DELTA_HEADER_LEN as u64;
            }
        }
        // A replayed delta can already be past the size limits.
        live.check_limits();
        Ok(live)
    }

    fn write_header(&mut self) -> Result<(), String> {
        let mut h = [0u8; DELTA_HEADER_LEN];
        h[0..4].copy_from_slice(&DELTA_MAGIC);
        h[4] = DELTA_VERSION;
        h[8..16].copy_from_slice(&self.generation.to_le_bytes());
        h[16..24].copy_from_slice(&self.journal_id.to_le_bytes());
        h[24..32].copy_from_slice(&self.last_usn.to_le_bytes());
        let path = self.delta_path.clone();
        let f = self.file.as_mut().ok_or("delta file is not open")?;
        f.seek(SeekFrom::Start(0)).map_err(|e| format!("seek {}: {e}", path.display()))?;
        f.write_all(&h).map_err(|e| format!("write {}: {e}", path.display()))?;
        f.seek(SeekFrom::End(0)).map_err(|e| format!("seek {}: {e}", path.display()))?;
        Ok(())
    }

    /// Save the USN journal position (journal id + next USN to read) in the
    /// delta header.
    pub fn set_usn_cursor(&mut self, journal_id: u64, usn: u64) -> Result<(), String> {
        self.journal_id = journal_id;
        self.last_usn = usn;
        self.write_header()
    }

    pub fn last_usn(&self) -> u64 {
        self.last_usn
    }

    pub fn journal_id(&self) -> u64 {
        self.journal_id
    }

    pub fn needs_rebuild(&self) -> bool {
        self.needs_rebuild
    }

    /// Ask the caller for a snapshot rebuild because the delta may be stale
    /// (a watcher buffer overflow or error, or a USN folder that could not be
    /// re-read).
    pub fn mark_rebuild(&mut self) {
        self.needs_rebuild = true;
    }

    pub fn root(&self) -> &str {
        &self.root
    }

    /// Folder completion over the snapshot and the delta (D-097): folder
    /// paths hidden by a deleted folder are dropped. Deleted folders and new
    /// folders are not in the snapshot until a rebuild; the snapshot folders
    /// that are still visible are returned.
    pub fn complete_folders(&self, text: &str, limit: usize) -> crate::index::FolderMatches {
        let keep = |p: &str| -> bool {
            let Some(rel) = rel_of_full(&self.root, p) else { return false };
            if rel.is_empty() {
                return true;
            }
            let key = fold(&rel);
            if self.is_hidden(&key) {
                return false;
            }
            // A file row on the path replaced the folder (rebuild pending).
            if let Some(e) = self.upserts.get(&key) {
                if e.attrs & 0x10 == 0 {
                    return false;
                }
            }
            true
        };
        // Deleted or hidden base folders are filtered after the snapshot
        // call, so ask for more candidates until enough valid rows survive
        // (or the snapshot has no more folders).
        let total = (self.base.stats().folder_count as usize).max(1);
        let mut want = limit.saturating_mul(4).saturating_add(16).max(limit);
        loop {
            let mut m = self.base.complete_folders(text, want);
            let raw = m.prefix.len() + m.substring.len();
            m.prefix.retain(|p| keep(p));
            m.substring.retain(|p| keep(p));
            if (m.prefix.len() >= limit && m.substring.len() >= limit)
                || want >= total
                || raw < want
            {
                m.prefix.truncate(limit);
                m.substring.truncate(limit);
                return m;
            }
            want = want.saturating_mul(4).min(total);
        }
    }

    pub fn delta_path(&self) -> &Path {
        &self.delta_path
    }

    pub fn stats(&self) -> LiveStats {
        LiveStats {
            base_entries: self.base.stats().entry_count,
            delta_records: self.delta_records,
            delta_bytes: self.delta_bytes,
            delta_upserts: self.upserts.len(),
            delta_deletes: self.deletes.len(),
            delta_errors: self.errors,
            needs_rebuild: self.needs_rebuild,
        }
    }

    /// Path relative to the index root, or `None` when outside the root.
    pub(crate) fn rel_path_of(&self, full: &str) -> Option<String> {
        rel_of_full(&self.root, full)
    }

    fn is_skipped(&self, rel: &str) -> bool {
        // Skip-list folders are not indexed; only parent components count.
        let comps: Vec<&str> = rel.split('\\').collect();
        comps
            .iter()
            .take(comps.len().saturating_sub(1))
            .any(|c| self.options.skip_dirs.iter().any(|s| s.eq_ignore_ascii_case(c)))
    }

    fn is_skipped_dir(&self, rel_dir: &str) -> bool {
        rel_dir
            .split('\\')
            .filter(|c| !c.is_empty())
            .any(|c| self.options.skip_dirs.iter().any(|s| s.eq_ignore_ascii_case(c)))
    }

    fn has_deleted_ancestor(&self, key: &str) -> bool {
        let mut p = key;
        while let Some(i) = p.rfind('\\') {
            p = &p[..i];
            if self.deletes.contains(p) {
                return true;
            }
        }
        false
    }

    /// True when the path is hidden: an ancestor folder was deleted, or the
    /// path itself has a tombstone and no newer upsert. A file that replaces
    /// a tombstoned folder stays visible; the old subtree stays hidden.
    fn is_hidden(&self, key: &str) -> bool {
        self.has_deleted_ancestor(key)
            || (self.deletes.contains(key) && !self.upserts.contains_key(key))
    }

    /// Rule for a folder on disk at `rel`: mark a snapshot rebuild when the
    /// folder is stale. The folder is stale when the overlay hides its path
    /// (it is back after a delete, or a file row on the path was dropped),
    /// or when the caller knows why it is stale (`stale`: a renamed folder,
    /// a new folder that already has children, or a folder that replaces a
    /// file row). A new empty folder is not stale.
    fn folder_needs_rebuild(&mut self, rel: &str, stale: bool) {
        if stale || self.is_hidden(&fold(rel)) {
            self.needs_rebuild = true;
        }
    }

    fn apply_upsert_mem(&mut self, e: LiveEntry) {
        // Keep a tombstone on the path: it still hides a deleted folder's
        // subtree from the snapshot; `is_hidden` lets this upsert show.
        self.upserts.insert(fold(&e.rel_path), e);
    }

    fn apply_delete_mem(&mut self, rel: &str) {
        let Some(rel) = normalize_rel(rel) else { return };
        let key = fold(&rel);
        self.upserts.remove(&key);
        self.deletes.insert(key);
    }

    fn check_limits(&mut self) {
        if self.delta_records >= DELTA_MAX_RECORDS || self.delta_bytes >= DELTA_MAX_BYTES {
            self.needs_rebuild = true;
        }
    }

    fn append_upsert(&mut self, e: &LiveEntry, usn: u64) -> bool {
        let path_bytes = e.rel_path.as_bytes();
        if path_bytes.len() > u16::MAX as usize {
            return false;
        }
        let mut buf = Vec::with_capacity(REC_HEADER_LEN + path_bytes.len());
        buf.push(REC_UPSERT);
        buf.push(0);
        buf.extend_from_slice(&(path_bytes.len() as u16).to_le_bytes());
        buf.extend_from_slice(&e.attrs.to_le_bytes());
        buf.extend_from_slice(&e.size.to_le_bytes());
        buf.extend_from_slice(&e.mtime.to_le_bytes());
        buf.extend_from_slice(&usn.to_le_bytes());
        buf.extend_from_slice(path_bytes);
        self.append_bytes(&buf)
    }

    fn append_delete(&mut self, rel: &str, usn: u64) -> bool {
        let path_bytes = rel.as_bytes();
        if path_bytes.len() > u16::MAX as usize {
            return false;
        }
        let mut buf = Vec::with_capacity(REC_HEADER_LEN + path_bytes.len());
        buf.push(REC_DELETE);
        buf.push(0);
        buf.extend_from_slice(&(path_bytes.len() as u16).to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&0u64.to_le_bytes());
        buf.extend_from_slice(&0u64.to_le_bytes());
        buf.extend_from_slice(&usn.to_le_bytes());
        buf.extend_from_slice(path_bytes);
        self.append_bytes(&buf)
    }

    fn append_bytes(&mut self, buf: &[u8]) -> bool {
        let path = self.delta_path.clone();
        let ok = match self.file.as_mut() {
            Some(f) => f
                .seek(SeekFrom::End(0))
                .and_then(|_| f.write_all(buf))
                .map_err(|e| format!("write {}: {e}", path.display()))
                .is_ok(),
            None => false,
        };
        if ok {
            self.delta_records += 1;
            self.delta_bytes += buf.len() as u64;
            self.check_limits();
        }
        ok
    }

    /// Add or update one path relative to the index root; writes the delta
    /// record first, then shows the entry to queries.
    pub fn upsert(&mut self, rel_path: &str, size: u64, mtime: u64, attrs: u32, usn: u64) -> bool {
        let Some(rel) = normalize_rel(rel_path) else { return false };
        if self.is_skipped(&rel) {
            return false;
        }
        let entry = LiveEntry::from_rel(rel, size, mtime, attrs);
        if self.has_deleted_ancestor(&fold(&entry.rel_path)) {
            // A deleted folder came back under the same path; its snapshot
            // subtree is stale and the new entry stays hidden until rebuild.
            self.needs_rebuild = true;
        }
        if !self.append_upsert(&entry, usn) {
            self.errors += 1;
            self.needs_rebuild = true;
        }
        self.apply_upsert_mem(entry);
        true
    }

    /// Remove one path (a file, or a folder whose path hides its subtree)
    /// from queries; writes the delta record first.
    pub fn delete(&mut self, rel_path: &str, usn: u64) {
        let Some(rel) = normalize_rel(rel_path) else { return };
        if self.is_skipped(&rel) {
            return;
        }
        if !self.append_delete(&rel, usn) {
            self.errors += 1;
            self.needs_rebuild = true;
        }
        self.apply_delete_mem(&rel);
    }

    /// Apply one `ReadDirectoryChangesW` notification. `action` is the
    /// FILE_ACTION_* code (1 added, 2 removed, 3 modified, 4 renamed old, 5
    /// renamed new); `rel_name` is relative to the index root.
    pub fn apply_notify(&mut self, action: u32, rel_name: &str) {
        let Some(rel) = normalize_rel(rel_name) else { return };
        match action {
            1 | 3 | 5 => {
                // Added, modified, renamed new name: read the file's metadata.
                let full = format!("{}{}", self.root, rel);
                match fs::metadata(&full) {
                    Ok(md) => {
                        let (is_dir, attrs, size, mtime) = meta_of(&md);
                        let is_reparse = attrs & 0x400 != 0;
                        if is_dir && !is_reparse {
                            // Folders are not entries. A delta file row on
                            // this path is replaced by the folder; the folder
                            // rule then decides on a rebuild. A renamed
                            // folder and a new folder with children (those
                            // files send no events) are stale.
                            let key = fold(&rel);
                            if self.upserts.contains_key(&key) {
                                self.delete(&rel, 0);
                            }
                            let stale = action == 5
                                || (action == 1
                                    && !self.is_hidden(&key)
                                    && match fs::read_dir(&full) {
                                        Ok(mut it) => it.next().is_some(),
                                        Err(_) => true,
                                    });
                            self.folder_needs_rebuild(&rel, stale);
                        } else {
                            let size = if is_dir { 0 } else { size };
                            self.upsert(&rel, size, mtime, attrs, 0);
                        }
                    }
                    Err(_) => {
                        // Gone before the stat: a deleted or renamed temp file.
                        if action != 5 {
                            self.delete(&rel, 0);
                        }
                    }
                }
            }
            2 | 4 => self.delete(&rel, 0),
            _ => {}
        }
    }

    /// Re-read one folder from disk and apply the difference to the delta:
    /// new or changed files are upserted, files that are gone are deleted,
    /// child folders that are gone are tombstoned (hides their subtree).
    /// Used by the USN journal catch-up. Returns the number of changes.
    pub fn refresh_folder(&mut self, rel_dir: &str) -> Result<u64, String> {
        let rel_dir = rel_dir.replace('/', "\\");
        let rel_dir = rel_dir.trim_matches('\\').to_string();
        if self.is_skipped_dir(&rel_dir) {
            return Ok(0);
        }
        if !rel_dir.is_empty() {
            // The folder is back on disk after it was deleted; the snapshot
            // subtree under the old path may be stale.
            self.folder_needs_rebuild(&rel_dir, false);
        }
        let full_dir = if rel_dir.is_empty() {
            PathBuf::from(&self.root)
        } else {
            PathBuf::from(format!("{}{}", self.root, rel_dir))
        };
        let mut disk = Vec::new();
        read_dir_entries(&full_dir, &mut disk)?;

        let mut changes = 0u64;
        let base_id = if rel_dir.is_empty() {
            Some(0)
        } else {
            self.base.folder_id(&full_dir.to_string_lossy())
        };
        let mut base_files: HashMap<String, (String, u64, u64, u32)> = HashMap::new();
        let mut base_folders: Vec<String> = Vec::new();
        if let Some(id) = base_id {
            for (name, size, mtime, attrs) in self.base.folder_entries(id) {
                base_files.insert(fold(&name), (name, size, mtime, attrs));
            }
            for (name, _) in self.base.child_folders(id) {
                base_folders.push(name);
            }
        }

        let mut disk_items: HashMap<String, DiskItem> = HashMap::new();
        let mut disk_dirs: HashSet<String> = HashSet::new();
        for ent in &disk {
            let is_dir = ent.attrs & 0x10 != 0;
            let is_reparse = ent.attrs & 0x400 != 0;
            if is_dir && !is_reparse {
                disk_dirs.insert(fold(&ent.name));
            } else {
                disk_items.insert(
                    fold(&ent.name),
                    DiskItem { name: ent.name.clone(), size: ent.size, mtime: ent.mtime, attrs: ent.attrs },
                );
            }
        }

        // Deletions: snapshot files and child folders gone from disk.
        for (lower, (raw, _, _, _)) in &base_files {
            if !disk_items.contains_key(lower) {
                let rel = join_rel(&rel_dir, raw);
                if !self.deletes.contains(&fold(&rel)) {
                    self.delete(&rel, 0);
                    changes += 1;
                }
                if disk_dirs.contains(lower) {
                    // A folder took the file's name: its files are not
                    // indexed until a rebuild.
                    self.folder_needs_rebuild(&rel, true);
                }
            }
        }
        for name in &base_folders {
            if !disk_dirs.contains(&fold(name)) {
                let rel = join_rel(&rel_dir, name);
                if !self.deletes.contains(&fold(&rel)) {
                    self.delete(&rel, 0);
                    changes += 1;
                }
            }
        }
        // Deletions: delta entries under this folder that are gone from disk.
        let dir_key = fold(&rel_dir);
        let stale: Vec<(String, String)> = self
            .upserts
            .iter()
            .filter(|(_, e)| fold(&e.parent_rel) == dir_key)
            .map(|(k, e)| (k.clone(), e.rel_path.clone()))
            .collect();
        for (key, rel_path) in stale {
            let name_fold = key.rsplit('\\').next().unwrap_or("");
            if !disk_items.contains_key(name_fold) {
                self.delete(&rel_path, 0);
                changes += 1;
                if disk_dirs.contains(name_fold) {
                    // A folder took the place of a delta file row.
                    self.folder_needs_rebuild(&rel_path, true);
                }
            }
        }

        // Upserts: disk items that are new or differ from the snapshot/delta.
        let mut items: Vec<&DiskItem> = disk_items.values().collect();
        items.sort_by(|a, b| a.name.cmp(&b.name));
        for item in items {
            let rel = join_rel(&rel_dir, &item.name);
            let key = fold(&rel);
            if let Some(existing) = self.upserts.get(&key) {
                if existing.name == item.name
                    && existing.size == item.size
                    && existing.mtime == item.mtime
                    && existing.attrs == item.attrs
                {
                    continue;
                }
            } else if let Some((bname, bsize, bmtime, battrs)) = base_files.get(&fold(&item.name)) {
                if *bname == item.name
                    && *bsize == item.size
                    && *bmtime == item.mtime
                    && *battrs == item.attrs
                    && !self.deletes.contains(&key)
                {
                    continue;
                }
            }
            self.upsert(&rel, item.size, item.mtime, item.attrs, 0);
            changes += 1;
        }
        Ok(changes)
    }

    fn push_base_hit(&self, hit: &crate::Hit<'_>, out: &mut Vec<LiveHit>, seen: &mut HashSet<String>) {
        let Some(path) = self.base.hit_path(hit) else { return };
        let Some(rel) = rel_of_full(&self.root, &path) else { return };
        if rel.is_empty() {
            return;
        }
        let key = fold(&rel);
        if seen.contains(&key) || self.is_hidden(&key) {
            return;
        }
        seen.insert(key.clone());
        let (name, size, mtime, attrs, live) = match self.upserts.get(&key) {
            Some(e) => (e.name.clone(), e.size, e.mtime, e.attrs, true),
            None => (hit.name.to_string(), hit.size, hit.mtime, hit.attrs, false),
        };
        out.push(LiveHit {
            name,
            path: format!("{}{}", self.root, rel),
            rel_path: rel,
            size,
            mtime,
            attrs,
            live,
        });
    }

    fn collect_delta(
        &self,
        needle: &str,
        prefix_only: bool,
        limit: usize,
        out: &mut Vec<LiveHit>,
        seen: &mut HashSet<String>,
    ) {
        let mut matches: Vec<(&String, &LiveEntry)> = self
            .upserts
            .iter()
            .filter(|(key, e)| {
                if seen.contains(*key) || self.is_hidden(key) {
                    return false;
                }
                let fname = fold(&e.name);
                if prefix_only {
                    fname.starts_with(needle)
                } else {
                    !fname.starts_with(needle) && fname.contains(needle)
                }
            })
            .collect();
        matches.sort_by(|a, b| fold(&a.1.name).cmp(&fold(&b.1.name)).then_with(|| a.1.rel_path.cmp(&b.1.rel_path)));
        for (key, e) in matches {
            if out.len() >= limit {
                return;
            }
            if seen.insert(key.clone()) {
                out.push(LiveHit {
                    name: e.name.clone(),
                    path: format!("{}{}", self.root, e.rel_path),
                    rel_path: e.rel_path.clone(),
                    size: e.size,
                    mtime: e.mtime,
                    attrs: e.attrs,
                    live: true,
                });
            }
        }
    }

    /// Mixed query over the snapshot and the delta: name matches (exact and
    /// prefix) first, then substring matches; at most `limit` hits. Deleted
    /// paths are hidden and modified snapshot entries show the delta fields.
    pub fn query(&self, text: &str, limit: usize) -> Vec<LiveHit> {
        if limit == 0 || text.is_empty() {
            return Vec::new();
        }
        let needle = text.to_ascii_lowercase();
        let extra = (self.deletes.len() + 8).min(4096);
        let base_want = limit + extra;
        let mut out: Vec<LiveHit> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        for h in self.base.query_prefix(text, base_want) {
            self.push_base_hit(&h, &mut out, &mut seen);
            if out.len() >= limit {
                return out;
            }
        }
        self.collect_delta(&needle, true, limit, &mut out, &mut seen);
        if out.len() >= limit {
            return out;
        }
        for h in self.base.query_substring(text, base_want) {
            self.push_base_hit(&h, &mut out, &mut seen);
            if out.len() >= limit {
                return out;
            }
        }
        self.collect_delta(&needle, false, limit, &mut out, &mut seen);
        out
    }

    /// Filtered search over the snapshot and the delta (Phase 2B). Returns
    /// an error for a bad filter value. Deleted paths are hidden, modified
    /// snapshot entries use the delta size and time for the filters, and
    /// delta-only entries come after the snapshot hits, sorted by name.
    pub fn search(&self, text: &str, limit: usize) -> Result<Vec<LiveHit>, String> {
        let q = crate::search::SearchQuery::parse(text)?;
        Ok(self.search_query(&q, limit))
    }

    /// Filtered search for an already parsed query.
    pub fn search_query(&self, q: &crate::search::SearchQuery, limit: usize) -> Vec<LiveHit> {
        let mut out: Vec<LiveHit> = Vec::new();
        if limit == 0 || q.is_empty() {
            return out;
        }
        let mut seen: HashSet<String> = HashSet::new();
        let mut folders: HashMap<u32, Option<String>> = HashMap::new();
        let extra = (self.deletes.len() + 8).min(4096);
        let want = limit + extra;
        let hits = {
            let upserts = &self.upserts;
            let mut entry_ok = |hit: &crate::Hit<'_>| -> bool {
                if !folders.contains_key(&hit.parent_id) {
                    let p = self.base.folder_path(hit.parent_id);
                    folders.insert(hit.parent_id, p);
                }
                let folder = match folders.get(&hit.parent_id) {
                    Some(Some(f)) => f,
                    _ => return false,
                };
                let mut path = String::with_capacity(folder.len() + 1 + hit.name.len());
                path.push_str(folder);
                if !path.ends_with('\\') {
                    path.push('\\');
                }
                path.push_str(hit.name);
                let Some(rel) = rel_of_full(&self.root, &path) else { return false };
                if rel.is_empty() {
                    return false;
                }
                let key = fold(&rel);
                if self.is_hidden(&key) {
                    return false;
                }
                let (size, mtime) = match upserts.get(&key) {
                    Some(e) => (e.size, e.mtime),
                    None => (hit.size, hit.mtime),
                };
                q.meta_ok(size, mtime)
            };
            self.base.collect_filtered(q, want, &mut entry_ok)
        };
        for h in hits {
            self.push_base_hit(&h, &mut out, &mut seen);
            if out.len() >= limit {
                return out;
            }
        }
        // Delta-only entries (new or changed paths): check the name, size,
        // date and folder filters on the delta fields.
        let mut extra: Vec<(&String, &LiveEntry)> = self
            .upserts
            .iter()
            .filter(|(key, e)| {
                if seen.contains(*key) || self.is_hidden(key) {
                    return false;
                }
                q.name_ok(&e.name)
                    && q.meta_ok(e.size, e.mtime)
                    && (q.from.is_empty() || q.folder_ok(&full_parent(&self.root, &e.parent_rel)))
            })
            .collect();
        extra.sort_by(|a, b| {
            fold(&a.1.name)
                .cmp(&fold(&b.1.name))
                .then_with(|| a.1.rel_path.cmp(&b.1.rel_path))
        });
        for (key, e) in extra {
            if out.len() >= limit {
                break;
            }
            if seen.insert(key.clone()) {
                out.push(LiveHit {
                    name: e.name.clone(),
                    path: format!("{}{}", self.root, e.rel_path),
                    rel_path: e.rel_path.clone(),
                    size: e.size,
                    mtime: e.mtime,
                    attrs: e.attrs,
                    live: true,
                });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builder::{scan_into, IndexBuilder};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let p = std::env::temp_dir().join(format!(
            "coredir-live-test-{}-{tag}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&p).unwrap();
        p
    }

    fn build_base(root: &Path, out: &Path, generation: u64) -> u64 {
        let root_text = format!("{}\\", root.display());
        let mut b = IndexBuilder::new(&root_text, 0);
        b.set_generation(generation);
        let mut tick = |_: u64, _: &Path| {};
        scan_into(&mut b, root, &ScanOptions::none(), &mut tick).unwrap();
        b.write_to_path(out).unwrap().entry_count
    }

    fn query_names(idx: &LiveIndex, text: &str) -> Vec<LiveHit> {
        idx.query(text, 20)
    }

    #[test]
    fn delta_merges_with_snapshot_and_survives_reopen() {
        let dir = temp_dir("merge");
        let root = dir.join("root");
        fs::create_dir_all(root.join("docs")).unwrap();
        fs::write(root.join("base.txt"), b"base").unwrap();
        fs::write(root.join("docs").join("inner.txt"), b"inner").unwrap();
        let cdix = dir.join("T.cdix");
        assert_eq!(build_base(&root, &cdix, 7), 2);

        let mut live = LiveIndex::open(&cdix).unwrap();
        // New file found by the folder refresh (what the USN catch-up does).
        fs::write(root.join("new.txt"), b"new file").unwrap();
        let md = fs::metadata(root.join("new.txt")).unwrap();
        let (_, attrs, size, mtime) = meta_of(&md);
        assert_eq!(live.refresh_folder("").unwrap(), 1);
        let hits = query_names(&live, "new");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].name, "new.txt");
        assert_eq!(hits[0].size, size);
        assert_eq!(hits[0].mtime, mtime);
        assert_eq!(hits[0].attrs, attrs);
        assert!(hits[0].live);
        // Unchanged snapshot entries are still found and stay non-live.
        let base = query_names(&live, "base");
        assert_eq!(base.len(), 1);
        assert!(!base[0].live);
        // A second refresh with nothing changed adds no records.
        assert_eq!(live.refresh_folder("").unwrap(), 0);

        // Delete a snapshot file: hidden from queries, written to the delta.
        fs::remove_file(root.join("base.txt")).unwrap();
        assert_eq!(live.refresh_folder("").unwrap(), 1);
        assert!(query_names(&live, "base").is_empty());

        // Modify a nested snapshot file: delta fields override the snapshot.
        fs::write(root.join("docs").join("inner.txt"), b"inner changed size").unwrap();
        let md = fs::metadata(root.join("docs").join("inner.txt")).unwrap();
        let (_, _, new_size, new_mtime) = meta_of(&md);
        assert_eq!(live.refresh_folder("docs").unwrap(), 1);
        let inner = query_names(&live, "inner");
        assert_eq!(inner.len(), 1);
        assert_eq!(inner[0].size, new_size);
        assert_eq!(inner[0].mtime, new_mtime);
        assert!(inner[0].live);
        assert_eq!(inner[0].rel_path, "docs\\inner.txt");
        let stats = live.stats();
        assert_eq!(stats.delta_errors, 0);
        assert_eq!(stats.delta_upserts, 2);
        assert_eq!(stats.delta_deletes, 1);
        let delta_bytes = stats.delta_bytes;

        // Reopen: the delta (upserts + tombstone) is replayed.
        drop(live);
        let live = LiveIndex::open(&cdix).unwrap();
        assert_eq!(live.stats().delta_records, 3);
        assert_eq!(live.stats().delta_bytes, delta_bytes);
        assert_eq!(query_names(&live, "new").len(), 1);
        assert!(query_names(&live, "base").is_empty());
        let inner = query_names(&live, "inner");
        assert_eq!(inner.len(), 1);
        assert_eq!(inner[0].size, new_size);
        drop(live);

        // A new snapshot generation ignores the old delta (the new snapshot
        // was built from disk: base.txt and new.txt are gone there, docs/ is left).
        fs::remove_file(root.join("new.txt")).unwrap();
        assert_eq!(build_base(&root, &cdix, 8), 1);
        let live = LiveIndex::open(&cdix).unwrap();
        assert_eq!(live.stats().delta_records, 0);
        assert!(live.query("new", 5).is_empty());
        assert!(live.query("base", 5).is_empty());
        assert_eq!(live.query("inner", 5).len(), 1);
        assert_eq!(fs::metadata(live.delta_path()).unwrap().len(), DELTA_HEADER_LEN as u64);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn folder_delete_hides_subtree_and_upsert_wins() {
        let dir = temp_dir("folder");
        let root = dir.join("root");
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::write(root.join("sub").join("deep.txt"), b"deep").unwrap();
        let cdix = dir.join("D.cdix");
        build_base(&root, &cdix, 1);
        let mut live = LiveIndex::open(&cdix).unwrap();
        assert_eq!(live.query("deep", 5).len(), 1);
        // Removing the folder from disk hides the snapshot entry under it.
        fs::remove_dir_all(root.join("sub")).unwrap();
        assert_eq!(live.refresh_folder("").unwrap(), 1);
        assert!(live.query("deep", 5).is_empty());
        // The tombstone is in the delta and persists.
        drop(live);
        let live = LiveIndex::open(&cdix).unwrap();
        assert!(live.query("deep", 5).is_empty());
        // A file added directly by the watcher path is found even if it has
        // the same name as a deleted snapshot entry (last record wins).
        let mut live = live;
        live.delete("sub", 0);
        live.delete("sub", 0);
        fs::create_dir_all(root.join("sub")).unwrap();
        live.upsert("sub\\deep.txt", 4, 123, 0x20, 0);
        let hits = live.query("deep", 5);
        assert!(hits.is_empty(), "ancestor tombstone hides the subtree until rebuild");
        assert!(live.needs_rebuild(), "a restored folder asks for a rebuild");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn file_replacing_a_folder_hides_the_old_subtree() {
        let dir = temp_dir("replace");
        let root = dir.join("root");
        fs::create_dir_all(root.join("item")).unwrap();
        fs::write(root.join("item").join("inner.txt"), b"inner").unwrap();
        let cdix = dir.join("F.cdix");
        build_base(&root, &cdix, 1);
        let mut live = LiveIndex::open(&cdix).unwrap();
        assert_eq!(live.query("inner", 5).len(), 1);
        // Replace the folder with a file of the same name.
        fs::remove_dir_all(root.join("item")).unwrap();
        fs::write(root.join("item"), b"now a file").unwrap();
        assert_eq!(live.refresh_folder("").unwrap(), 2);
        let hits = live.query("item", 5);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].rel_path, "item");
        assert_eq!(hits[0].size, 10);
        assert!(hits[0].live);
        // The old snapshot entry under the folder stays hidden.
        assert!(live.query("inner", 5).is_empty());
        drop(live);
        let live = LiveIndex::open(&cdix).unwrap();
        assert_eq!(live.query("item", 5).len(), 1);
        assert!(live.query("inner", 5).is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn folder_rename_asks_for_rebuild() {
        let dir = temp_dir("rename-notify");
        let root = dir.join("root");
        fs::create_dir_all(root.join("old")).unwrap();
        fs::write(root.join("old").join("x.txt"), b"x").unwrap();
        let cdix = dir.join("V.cdix");
        build_base(&root, &cdix, 1);
        let mut live = LiveIndex::open(&cdix).unwrap();
        assert_eq!(live.query("x.txt", 5).len(), 1);
        fs::rename(root.join("old"), root.join("new")).unwrap();
        // The watcher reports rename-old then rename-new; files inside a
        // renamed folder send no notifications of their own.
        live.apply_notify(4, "old");
        live.apply_notify(5, "new");
        assert!(live.needs_rebuild(), "a renamed folder asks for a rebuild");
        // The old snapshot subtree stays hidden; the new name is indexed
        // only after the rebuild.
        assert!(live.query("x.txt", 5).is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn added_folder_asks_for_rebuild_only_when_it_has_children() {
        let dir = temp_dir("add-notify");
        let root = dir.join("root");
        fs::create_dir_all(&root).unwrap();
        let cdix = dir.join("A.cdix");
        build_base(&root, &cdix, 1);
        let mut live = LiveIndex::open(&cdix).unwrap();
        // A new empty folder has no files to index.
        fs::create_dir_all(root.join("empty")).unwrap();
        live.apply_notify(1, "empty");
        assert!(!live.needs_rebuild(), "an empty added folder needs no rebuild");
        // A folder that arrives with files (moved in) has no notifications
        // for its children.
        fs::create_dir_all(root.join("moved")).unwrap();
        fs::write(root.join("moved").join("in.txt"), b"in").unwrap();
        live.apply_notify(1, "moved");
        assert!(live.needs_rebuild(), "an added folder with children asks for a rebuild");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn added_notify_on_a_tombstoned_folder_asks_for_rebuild() {
        let dir = temp_dir("restore-notify");
        let root = dir.join("root");
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::write(root.join("sub").join("old.txt"), b"old").unwrap();
        let cdix = dir.join("N.cdix");
        build_base(&root, &cdix, 1);
        let mut live = LiveIndex::open(&cdix).unwrap();
        assert_eq!(live.query("old", 5).len(), 1);
        // A folder delete hides the subtree; it does not ask for a rebuild.
        fs::remove_dir_all(root.join("sub")).unwrap();
        live.apply_notify(2, "sub");
        assert!(live.query("old", 5).is_empty());
        assert!(!live.needs_rebuild());
        // The folder comes back empty. The added notification still sees
        // the tombstoned path and asks for a rebuild.
        fs::create_dir_all(root.join("sub")).unwrap();
        live.apply_notify(1, "sub");
        assert!(live.needs_rebuild(), "an added folder on a tombstoned path asks for a rebuild");
        assert!(live.query("old", 5).is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn refresh_folder_on_a_restored_subfolder_asks_for_rebuild() {
        let dir = temp_dir("restore-refresh");
        let root = dir.join("root");
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::write(root.join("sub").join("old.txt"), b"old").unwrap();
        fs::create_dir_all(root.join("other")).unwrap();
        fs::write(root.join("other").join("keep.txt"), b"keep").unwrap();
        let cdix = dir.join("S.cdix");
        build_base(&root, &cdix, 1);
        let mut live = LiveIndex::open(&cdix).unwrap();
        // Delete the folder: the old subtree is hidden and no rebuild is asked yet.
        fs::remove_dir_all(root.join("sub")).unwrap();
        assert_eq!(live.refresh_folder("").unwrap(), 1);
        assert!(live.query("old", 5).is_empty());
        assert!(!live.needs_rebuild());
        // A refresh of a folder that is not hidden does not ask for a rebuild.
        assert_eq!(live.refresh_folder("other").unwrap(), 0);
        assert!(!live.needs_rebuild());
        // The folder comes back empty; refreshing it sees the tombstone and
        // asks for a rebuild.
        fs::create_dir_all(root.join("sub")).unwrap();
        assert_eq!(live.refresh_folder("sub").unwrap(), 1);
        assert!(live.needs_rebuild(), "a restored subfolder asks for a rebuild");
        assert!(live.query("old", 5).is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn refresh_folder_under_a_tombstoned_ancestor_asks_for_rebuild() {
        let dir = temp_dir("restore-ancestor");
        let root = dir.join("root");
        fs::create_dir_all(root.join("sub").join("inner")).unwrap();
        fs::write(root.join("sub").join("inner").join("old.txt"), b"old").unwrap();
        fs::create_dir_all(root.join("other")).unwrap();
        fs::write(root.join("other").join("keep.txt"), b"keep").unwrap();
        let cdix = dir.join("T.cdix");
        build_base(&root, &cdix, 1);
        let mut live = LiveIndex::open(&cdix).unwrap();
        // Delete the top folder: the old subtree is hidden and no rebuild is asked yet.
        fs::remove_dir_all(root.join("sub")).unwrap();
        assert_eq!(live.refresh_folder("").unwrap(), 1);
        assert!(live.query("old", 5).is_empty());
        assert!(!live.needs_rebuild());
        // A refresh of a folder that is not hidden does not ask for a rebuild.
        assert_eq!(live.refresh_folder("other").unwrap(), 0);
        assert!(!live.needs_rebuild());
        // The empty folder comes back under the tombstoned `sub`; refreshing
        // `sub/inner` sees the tombstoned ancestor and asks for a rebuild.
        fs::create_dir_all(root.join("sub").join("inner")).unwrap();
        assert_eq!(live.refresh_folder("sub/inner").unwrap(), 1);
        assert!(live.needs_rebuild(), "a folder under a tombstoned ancestor asks for a rebuild");
        assert!(live.query("old", 5).is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn folder_replacing_a_file_drops_the_row_and_asks_for_rebuild() {
        let dir = temp_dir("replace-file");
        let root = dir.join("root");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("base-file"), b"file").unwrap();
        let cdix = dir.join("K.cdix");
        build_base(&root, &cdix, 1);
        let mut live = LiveIndex::open(&cdix).unwrap();
        assert_eq!(live.query("base-file", 5).len(), 1);
        // A delta file row (for example from the watcher) on another path.
        fs::write(root.join("delta-file"), b"file").unwrap();
        live.upsert("delta-file", 4, 1, 0x20, 0);
        assert_eq!(live.query("delta-file", 5).len(), 1);
        // Replace both files with folders of the same names.
        for name in ["base-file", "delta-file"] {
            fs::remove_file(root.join(name)).unwrap();
            fs::create_dir_all(root.join(name)).unwrap();
            fs::write(root.join(name).join("inside.txt"), b"in").unwrap();
        }
        assert_eq!(live.refresh_folder("").unwrap(), 2);
        assert!(live.needs_rebuild(), "a folder replacing a file asks for a rebuild");
        assert!(live.query("base-file", 5).is_empty());
        assert!(live.query("delta-file", 5).is_empty());
        drop(live);
        let live = LiveIndex::open(&cdix).unwrap();
        assert!(live.query("base-file", 5).is_empty());
        assert!(live.query("delta-file", 5).is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn upsert_and_delete_roundtrip_delta_file() {
        let dir = temp_dir("replay");
        let root = dir.join("root");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("a.txt"), b"a").unwrap();
        let cdix = dir.join("R.cdix");
        build_base(&root, &cdix, 3);
        let mut live = LiveIndex::open(&cdix).unwrap();
        live.set_usn_cursor(0xABCD, 0x1234).unwrap();
        live.upsert("added.txt", 11, 22, 0x20, 9);
        live.delete("a.txt", 10);
        // A truncated last record (crash during write) is dropped at open.
        drop(live);
        let delta = cdix.with_extension("delta");
        let len = fs::metadata(&delta).unwrap().len();
        let f = OpenOptions::new().write(true).open(&delta).unwrap();
        f.set_len(len - 3).unwrap();
        drop(f);
        let live = LiveIndex::open(&cdix).unwrap();
        assert_eq!(live.journal_id(), 0xABCD);
        assert_eq!(live.last_usn(), 0x1234);
        // The torn delete record was dropped, so a.txt is still there and the
        // upsert (written before it) is kept.
        assert_eq!(live.query("added", 5).len(), 1);
        assert_eq!(live.query("a.txt", 5).len(), 1);
        // The torn tail was trimmed and a new record appends cleanly.
        drop(live);
        let mut live = LiveIndex::open(&cdix).unwrap();
        live.upsert("added2.txt", 1, 2, 0x20, 11);
        drop(live);
        let live = LiveIndex::open(&cdix).unwrap();
        assert_eq!(live.query("added2", 5).len(), 1);
        assert_eq!(live.query("added.txt", 5).len(), 1);
        assert_eq!(live.query("added", 5).len(), 2);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn corrupt_delta_record_counts_as_error_and_asks_for_rebuild() {
        let dir = temp_dir("corrupt");
        let root = dir.join("root");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("a.txt"), b"a").unwrap();
        let cdix = dir.join("C.cdix");
        build_base(&root, &cdix, 5);
        let mut live = LiveIndex::open(&cdix).unwrap();
        live.upsert("good.txt", 1, 2, 0x20, 0);
        drop(live);
        // Append a complete record of unknown kind: not a torn tail, so it
        // keeps the earlier record and asks for a rebuild.
        let delta = cdix.with_extension("delta");
        let mut f = OpenOptions::new().append(true).open(&delta).unwrap();
        let mut bad = [0u8; 32 + 3];
        bad[0] = 9;
        bad[2..4].copy_from_slice(&3u16.to_le_bytes());
        bad[32..35].copy_from_slice(b"x.y");
        f.write_all(&bad).unwrap();
        drop(f);
        let live = LiveIndex::open(&cdix).unwrap();
        let st = live.stats();
        assert_eq!(st.delta_records, 1);
        assert_eq!(st.delta_errors, 1);
        assert!(st.needs_rebuild);
        assert_eq!(live.query("good", 5).len(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn query_merge_prefers_name_matches_and_respects_limit() {
        let dir = temp_dir("mergeorder");
        let root = dir.join("root");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("alpha-1.txt"), b"x").unwrap();
        fs::write(root.join("beta-alpha.txt"), b"x").unwrap();
        let cdix = dir.join("Q.cdix");
        build_base(&root, &cdix, 1);
        let mut live = LiveIndex::open(&cdix).unwrap();
        live.upsert("alpha-2.txt", 1, 1, 0x20, 0);
        live.upsert("gamma-alpha.txt", 1, 1, 0x20, 0);
        let hits = live.query("alpha", 2);
        assert_eq!(hits.len(), 2);
        assert!(hits.iter().all(|h| h.name.starts_with("alpha-")));
        let all = live.query("alpha", 10);
        let names: Vec<&str> = all.iter().map(|h| h.name.as_str()).collect();
        assert_eq!(names, ["alpha-1.txt", "alpha-2.txt", "beta-alpha.txt", "gamma-alpha.txt"]);
        assert_eq!(all[1].path, format!("{}alpha-2.txt", live.root()));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn watcher_sees_add_rename_and_delete() {
        use crate::watch::DirWatcher;
        use std::sync::{Arc, Mutex};
        use std::time::{Duration, Instant};
        let dir = temp_dir("watch");
        let root = dir.join("root");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("old.txt"), b"old").unwrap();
        let cdix = dir.join("W.cdix");
        build_base(&root, &cdix, 1);
        let live = Arc::new(Mutex::new(LiveIndex::open(&cdix).unwrap()));
        let watcher = DirWatcher::start(&root, live.clone()).unwrap();
        fs::write(root.join("fresh.txt"), b"fresh data").unwrap();
        let md = fs::metadata(root.join("fresh.txt")).unwrap();
        let (_, attrs, size, mtime) = meta_of(&md);
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut found = false;
        while Instant::now() < deadline {
            let g = live.lock().unwrap();
            if g.query("fresh", 5).iter().any(|h| h.name == "fresh.txt" && h.size == size && h.mtime == mtime && h.attrs == attrs) {
                found = true;
                break;
            }
            drop(g);
            std::thread::yield_now();
        }
        assert!(found, "the watcher did not index the new file");
        // Rename.
        fs::rename(root.join("fresh.txt"), root.join("renamed.txt")).unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut renamed = false;
        while Instant::now() < deadline {
            let g = live.lock().unwrap();
            if g.query("renamed", 5).iter().any(|h| h.name == "renamed.txt") && g.query("fresh", 5).is_empty() {
                renamed = true;
                break;
            }
            drop(g);
            std::thread::yield_now();
        }
        assert!(renamed, "the watcher did not apply the rename");
        // Delete (both a watched file and a snapshot file).
        fs::remove_file(root.join("renamed.txt")).unwrap();
        fs::remove_file(root.join("old.txt")).unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut deleted = false;
        while Instant::now() < deadline {
            let g = live.lock().unwrap();
            if g.query("renamed", 5).is_empty() && g.query("old", 5).is_empty() {
                deleted = true;
                break;
            }
            drop(g);
            std::thread::yield_now();
        }
        assert!(deleted, "the watcher did not apply the deletes");
        watcher.stop();
        let stats = live.lock().unwrap().stats();
        assert_eq!(stats.delta_errors, 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn completion_skips_deleted_folders_without_starving_valid_matches() {
        let dir = temp_dir("complete-hidden");
        let root = dir.join("root");
        for i in 0..25 {
            fs::create_dir_all(root.join(format!("proj-{i:02}"))).unwrap();
        }
        let cdix = dir.join("T.cdix");
        build_base(&root, &cdix, 1);
        assert_eq!(NameIndex::open(&cdix).unwrap().stats().folder_count, 26);
        let mut live = LiveIndex::open(&cdix).unwrap();
        // Mark the first 23 folders deleted (only proj-23 and proj-24 remain).
        for i in 0..23 {
            live.apply_delete_mem(&format!("proj-{i:02}"));
        }
        let m = live.complete_folders("proj", 1);
        assert_eq!(m.prefix.len(), 1, "{m:?}");
        assert!(m.prefix[0].ends_with("proj-23"), "{:?}", m.prefix);
        // Path-mode prefix completion also survives deletions in the window.
        let root_text = format!("{}\\", root.display());
        let m2 = live.complete_folders(&format!("{root_text}proj"), 1);
        assert_eq!(m2.prefix.len(), 1, "{m2:?}");
        assert!(m2.prefix[0].ends_with("proj-23"), "{:?}", m2.prefix);
        let _ = fs::remove_dir_all(&dir);
    }
}
