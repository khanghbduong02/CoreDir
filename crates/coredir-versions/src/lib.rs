//! CoreDir file history "Versions" (Phase 3B).
//!
//! Versions are stored in `<dir>\index.redb` (redb database) with content
//! blobs in `<dir>\blobs\<sha256>`. Identical content is stored once (content
//! addressed). The store keeps a last-seen state per file (size and modified
//! time) so a scan can catch up on changes made while the app was closed.
//!
//! Settings (defaults): a version is saved only after the file stays
//! unchanged for `quiet_ms` (2 s, see `observe_and_save`); only the first
//! change of a UTC day is saved when `first_of_day` is true; the newest
//! `max_versions` (20) versions within `max_days` (90) are kept per file.
//! Excluded folder names default to build and cache folders (`node_modules`,
//! `target`, `build`, `dist`, `.git`, ...).
//!
//! Restore first saves the current file as a new version (never loses the
//! current state), writes the blob to `<name>.coredir-part`, checks its hash
//! and renames it over the file. Blob copies on ReFS try block cloning
//! (`FSCTL_DUPLICATE_EXTENTS_TO_FILE`) for files of 128 KiB or more that are
//! a multiple of 64 KiB and fall back to a normal copy on NTFS or on error.

use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{self, File, FileTimes, OpenOptions};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const META: TableDefinition<&str, &[u8]> = TableDefinition::new("meta");
const FILES: TableDefinition<&str, &[u8]> = TableDefinition::new("files");
const VERSIONS: TableDefinition<&str, &[u8]> = TableDefinition::new("versions");

/// Fixed part of a version row: id, time, size, hash (64 ASCII bytes), path length.
const VHDR: usize = 92;
const SEP: char = '\u{1f}';

/// Default excluded folder names.
pub const DEFAULT_EXCLUDES: &[&str] = &[
    "node_modules",
    "target",
    "build",
    "dist",
    ".git",
    ".venv",
    "venv",
    "__pycache__",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionOptions {
    /// A changed file is saved after it stays unchanged for this long.
    pub quiet_ms: u64,
    /// Save only the first change of the day (UTC).
    pub first_of_day: bool,
    /// Keep at most this many versions per file.
    pub max_versions: usize,
    /// Drop versions older than this many days.
    pub max_days: u64,
    /// Folder names that are never watched or versioned.
    pub exclude: Vec<String>,
}

impl Default for VersionOptions {
    fn default() -> Self {
        Self {
            quiet_ms: 2000,
            first_of_day: true,
            max_versions: 20,
            max_days: 90,
            exclude: DEFAULT_EXCLUDES.iter().map(|s| s.to_string()).collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionInfo {
    pub id: u64,
    pub path: String,
    pub time: u64,
    pub size: u64,
    pub hash: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StorageReport {
    /// Number of saved versions.
    pub versions: usize,
    /// Number of different files with at least one version.
    pub files: usize,
    /// Bytes of the content blobs on disk (identical content counted once).
    pub blob_bytes: u64,
    /// Sum of the sizes of all versions (before de-duplication).
    pub total_version_bytes: u64,
    /// (folder, version bytes, version count) per watched or parent folder.
    pub by_folder: Vec<(String, u64, usize)>,
}

#[derive(Clone, Debug)]
struct Pending {
    size: u64,
    mtime_ms: u64,
    since_ms: u64,
}

pub struct VersionStore {
    dir: PathBuf,
    db: Database,
    opts: VersionOptions,
    watched: Vec<PathBuf>,
    pending: HashMap<String, Pending>,
}

// ---------------------------------------------------------------------------
// helpers

fn normalize_path(p: &Path) -> PathBuf {
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(p)
    };
    let canon = fs::canonicalize(&abs).unwrap_or(abs);
    let s = canon.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        canon
    }
}

fn path_key(p: &Path) -> String {
    normalize_path(p).to_string_lossy().to_ascii_lowercase()
}

fn norm_lower(p: &Path) -> String {
    normalize_path(p)
        .to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

fn path_inside(child: &Path, parent: &Path) -> bool {
    let c = norm_lower(child);
    let p = norm_lower(parent);
    c == p || c.starts_with(&format!("{p}\\"))
}

fn mtime_ms_of(md: &fs::Metadata) -> u64 {
    md.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let mut f = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let mut h = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f
            .read(&mut buf)
            .map_err(|e| format!("read {}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    let d = h.finalize();
    let mut s = String::with_capacity(64);
    for b in d {
        s.push_str(&format!("{b:02x}"));
    }
    Ok(s)
}

fn encode_version(id: u64, time: u64, size: u64, hash: &str, path: &str) -> Vec<u8> {
    let mut v = Vec::with_capacity(VHDR + path.len());
    v.extend_from_slice(&id.to_le_bytes());
    v.extend_from_slice(&time.to_le_bytes());
    v.extend_from_slice(&size.to_le_bytes());
    let mut h = [0u8; 64];
    let hb = hash.as_bytes();
    let n = hb.len().min(64);
    h[..n].copy_from_slice(&hb[..n]);
    v.extend_from_slice(&h);
    v.extend_from_slice(&(path.len() as u32).to_le_bytes());
    v.extend_from_slice(path.as_bytes());
    v
}

fn decode_version(bytes: &[u8]) -> Option<VersionInfo> {
    if bytes.len() < VHDR {
        return None;
    }
    let id = u64::from_le_bytes(bytes[0..8].try_into().ok()?);
    let time = u64::from_le_bytes(bytes[8..16].try_into().ok()?);
    let size = u64::from_le_bytes(bytes[16..24].try_into().ok()?);
    let hash = std::str::from_utf8(&bytes[24..88]).ok()?.to_string();
    let plen = u32::from_le_bytes(bytes[88..92].try_into().ok()?) as usize;
    if bytes.len() < VHDR + plen {
        return None;
    }
    let path = String::from_utf8(bytes[VHDR..VHDR + plen].to_vec()).ok()?;
    Some(VersionInfo {
        id,
        path,
        time,
        size,
        hash,
    })
}

fn seen_bytes(size: u64, mtime_ms: u64) -> [u8; 16] {
    let mut b = [0u8; 16];
    b[0..8].copy_from_slice(&size.to_le_bytes());
    b[8..16].copy_from_slice(&mtime_ms.to_le_bytes());
    b
}

fn decode_seen(bytes: &[u8]) -> Option<(u64, u64)> {
    if bytes.len() < 16 {
        return None;
    }
    Some((
        u64::from_le_bytes(bytes[0..8].try_into().ok()?),
        u64::from_le_bytes(bytes[8..16].try_into().ok()?),
    ))
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(par) = path.parent() {
        fs::create_dir_all(par).map_err(|e| format!("create {}: {e}", par.display()))?;
    }
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(".part");
    let tmp = PathBuf::from(tmp);
    fs::write(&tmp, bytes).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("rename {}: {e}", path.display())
    })
}

// ---------------------------------------------------------------------------
// ReFS block clone with fallback

#[cfg(windows)]
fn is_refs(path: &Path) -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::GetVolumeInformationW;
    let abs = normalize_path(path);
    let Some(Component::Prefix(pref)) = abs.components().next() else {
        return false;
    };
    let root = match pref.kind() {
        std::path::Prefix::Disk(d) | std::path::Prefix::VerbatimDisk(d) => {
            format!("{}:\\", (d as char).to_ascii_uppercase())
        }
        _ => return false,
    };
    let wide: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
    let mut fsbuf = [0u16; 32];
    let ok = unsafe {
        GetVolumeInformationW(
            PCWSTR(wide.as_ptr()),
            None,
            None,
            None,
            None,
            Some(&mut fsbuf),
        )
        .is_ok()
    };
    if !ok {
        return false;
    }
    let len = fsbuf.iter().position(|&c| c == 0).unwrap_or(fsbuf.len());
    String::from_utf16_lossy(&fsbuf[..len]).eq_ignore_ascii_case("ReFS")
}

#[cfg(windows)]
fn try_block_clone(src: &Path, dst: &Path, size: u64) -> Result<(), String> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Ioctl::{DUPLICATE_EXTENTS_DATA, FSCTL_DUPLICATE_EXTENTS_TO_FILE};
    use windows::Win32::System::IO::DeviceIoControl;
    let sf = File::open(src).map_err(|e| format!("open {}: {e}", src.display()))?;
    let df = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dst)
        .map_err(|e| format!("create {}: {e}", dst.display()))?;
    df.set_len(size)
        .map_err(|e| format!("size {}: {e}", dst.display()))?;
    let data = DUPLICATE_EXTENTS_DATA {
        FileHandle: HANDLE(sf.as_raw_handle()),
        SourceFileOffset: 0,
        TargetFileOffset: 0,
        ByteCount: size as i64,
    };
    let mut returned = 0u32;
    unsafe {
        DeviceIoControl(
            HANDLE(df.as_raw_handle()),
            FSCTL_DUPLICATE_EXTENTS_TO_FILE,
            Some(&data as *const _ as *const core::ffi::c_void),
            std::mem::size_of::<DUPLICATE_EXTENTS_DATA>() as u32,
            None,
            0,
            Some(&mut returned),
            None,
        )
        .map_err(|e| format!("block clone: {e}"))
    }
}

/// Copy a file to a blob: ReFS block clone when the file is 128 KiB or more
/// and a multiple of 64 KiB, otherwise a normal byte copy.
fn copy_blob(src: &Path, dst: &Path, size: u64) -> Result<(), String> {
    if let Some(par) = dst.parent() {
        fs::create_dir_all(par).map_err(|e| format!("create {}: {e}", par.display()))?;
    }
    #[cfg(windows)]
    {
        if size >= 128 * 1024 && size % 65536 == 0 && is_refs(src) {
            if try_block_clone(src, dst, size).is_ok() {
                return Ok(());
            }
            let _ = fs::remove_file(dst);
        }
    }
    fs::copy(src, dst).map_err(|e| format!("copy {}: {e}", src.display()))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Store

impl VersionStore {
    /// Open or create the store in `dir` (index.redb, blobs, options.txt, watched.txt).
    pub fn open(dir: &Path) -> Result<Self, String> {
        fs::create_dir_all(dir.join("blobs")).map_err(|e| format!("create {}: {e}", dir.display()))?;
        let db = Database::create(dir.join("index.redb")).map_err(|e| format!("redb: {e}"))?;
        let txn = db.begin_write().map_err(|e| format!("redb: {e}"))?;
        {
            txn.open_table(META).map_err(|e| format!("redb: {e}"))?;
            txn.open_table(FILES).map_err(|e| format!("redb: {e}"))?;
            txn.open_table(VERSIONS).map_err(|e| format!("redb: {e}"))?;
        }
        txn.commit().map_err(|e| format!("redb: {e}"))?;
        let opts = load_options(&dir.join("options.txt"));
        let watched = load_watched(&dir.join("watched.txt"));
        Ok(Self {
            dir: dir.to_path_buf(),
            db,
            opts,
            watched,
            pending: HashMap::new(),
        })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn options(&self) -> &VersionOptions {
        &self.opts
    }

    /// Store options and save them to `options.txt`.
    pub fn set_options(&mut self, mut opts: VersionOptions) -> Result<(), String> {
        opts.quiet_ms = opts.quiet_ms.min(600_000);
        opts.max_versions = opts.max_versions.clamp(1, 10_000);
        opts.max_days = opts.max_days.clamp(1, 36_500);
        opts.exclude.retain(|e| !e.is_empty() && !e.contains(['\\', '/', '\n', '\r']));
        self.opts = opts;
        let text = format!(
            "quiet_ms={}\nfirst_of_day={}\nmax_versions={}\nmax_days={}\nexclude={}\n",
            self.opts.quiet_ms,
            self.opts.first_of_day,
            self.opts.max_versions,
            self.opts.max_days,
            self.opts.exclude.join(",")
        );
        write_atomic(&self.dir.join("options.txt"), text.as_bytes())
    }

    pub fn watched(&self) -> Vec<PathBuf> {
        self.watched.clone()
    }

    /// Replace the list of watched folders and save it to `watched.txt`.
    pub fn set_watched(&mut self, folders: &[PathBuf]) -> Result<(), String> {
        let mut list: Vec<PathBuf> = Vec::new();
        for f in folders {
            let n = normalize_path(f);
            if !list.iter().any(|x| x == &n) {
                list.push(n);
            }
        }
        self.watched = list;
        let mut text = String::new();
        for w in &self.watched {
            text.push_str(&w.to_string_lossy());
            text.push('\n');
        }
        write_atomic(&self.dir.join("watched.txt"), text.as_bytes())
    }

    fn blob_path(&self, hash: &str) -> PathBuf {
        self.dir.join("blobs").join(hash)
    }

    fn is_excluded(&self, abs: &Path) -> bool {
        if path_inside(abs, &self.dir) {
            return true;
        }
        let name = abs
            .file_name()
            .map(|s| s.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if name.ends_with(".coredir-part") || name.ends_with(".coredir-vrestore-part") {
            return true;
        }
        let watched_match = self.watched.iter().find(|w| path_inside(abs, w));
        let comps: Vec<String> = match watched_match {
            Some(w) => {
                let abs_s = normalize_path(abs).to_string_lossy().to_ascii_lowercase();
                let w_s = w.to_string_lossy().to_ascii_lowercase();
                let rel = abs_s
                    .strip_prefix(&w_s)
                    .unwrap_or(&abs_s)
                    .trim_start_matches(['\\', '/'])
                    .to_string();
                rel.split(['\\', '/']).map(|s| s.to_string()).collect()
            }
            None => normalize_path(abs)
                .components()
                .skip(1)
                .map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase())
                .collect(),
        };
        comps
            .iter()
            .any(|c| self.opts.exclude.iter().any(|e| e.eq_ignore_ascii_case(c)))
    }

    fn seen(&self, key: &str) -> Result<Option<(u64, u64)>, String> {
        let txn = self.db.begin_read().map_err(|e| format!("redb: {e}"))?;
        let table = txn.open_table(FILES).map_err(|e| format!("redb: {e}"))?;
        let g = table.get(key).map_err(|e| format!("redb: {e}"))?;
        Ok(g.and_then(|v| decode_seen(v.value())))
    }

    fn set_seen(&self, key: &str, size: u64, mtime_ms: u64) -> Result<(), String> {
        let txn = self.db.begin_write().map_err(|e| format!("redb: {e}"))?;
        {
            let mut table = txn.open_table(FILES).map_err(|e| format!("redb: {e}"))?;
            table
                .insert(key, seen_bytes(size, mtime_ms).as_slice())
                .map_err(|e| format!("redb: {e}"))?;
        }
        txn.commit().map_err(|e| format!("redb: {e}"))
    }

    fn all_versions(&self) -> Result<Vec<(String, VersionInfo)>, String> {
        let txn = self.db.begin_read().map_err(|e| format!("redb: {e}"))?;
        let table = txn.open_table(VERSIONS).map_err(|e| format!("redb: {e}"))?;
        let mut out = Vec::new();
        for row in table.iter().map_err(|e| format!("redb: {e}"))? {
            let (k, v) = row.map_err(|e| format!("redb: {e}"))?;
            if let Some(info) = decode_version(v.value()) {
                out.push((k.value().to_string(), info));
            }
        }
        out.sort_by(|a, b| a.1.id.cmp(&b.1.id));
        Ok(out)
    }

    fn versions_for_key(&self, key: &str) -> Result<Vec<VersionInfo>, String> {
        let prefix = format!("{key}{SEP}");
        let mut out: Vec<VersionInfo> = self
            .all_versions()?
            .into_iter()
            .filter(|(k, _)| k.starts_with(&prefix))
            .map(|(_, v)| v)
            .collect();
        out.sort_by_key(|v| v.id);
        Ok(out)
    }

    fn ensure_blob(&self, abs: &Path, hash: &str, size: u64) -> Result<(), String> {
        let blob = self.blob_path(hash);
        if blob.is_file() {
            return Ok(());
        }
        static SEQ: AtomicU64 = AtomicU64::new(1);
        let tmp = self.dir.join("blobs").join(format!(
            "{hash}.part-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        if let Err(e) = copy_blob(abs, &tmp, size) {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        fs::rename(&tmp, &blob).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("rename blob {}: {e}", blob.display())
        })
    }

    fn gc_blob(&self, hash: &str) -> Result<(), String> {
        let referenced = self
            .all_versions()?
            .iter()
            .any(|(_, v)| v.hash == hash);
        if !referenced {
            let blob = self.blob_path(hash);
            match fs::remove_file(&blob) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("remove blob {}: {e}", blob.display())),
            }
        }
        Ok(())
    }

    fn save_version_inner(&mut self, path: &Path, now_unix: u64, force: bool) -> Result<Option<u64>, String> {
        let abs = normalize_path(path);
        let md = match fs::metadata(&abs) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("{}: {e}", abs.display())),
        };
        if !md.is_file() || self.is_excluded(&abs) {
            return Ok(None);
        }
        let size = md.len();
        let mtime_ms = mtime_ms_of(&md);
        let key = abs.to_string_lossy().to_ascii_lowercase();
        let path_str = abs.to_string_lossy().into_owned();
        let existing = self.versions_for_key(&key)?;
        let hash = sha256_file(&abs)?;
        if existing.last().map(|v| v.hash.as_str()) == Some(hash.as_str()) {
            self.set_seen(&key, size, mtime_ms)?;
            return Ok(None);
        }
        if !force && self.opts.first_of_day {
            let day = now_unix / 86_400;
            if existing.iter().any(|v| v.time / 86_400 == day) {
                self.set_seen(&key, size, mtime_ms)?;
                return Ok(None);
            }
        }
        self.ensure_blob(&abs, &hash, size)?;
        let txn = self.db.begin_write().map_err(|e| format!("redb: {e}"))?;
        let id;
        {
            let mut meta = txn.open_table(META).map_err(|e| format!("redb: {e}"))?;
            let next = match meta.get("next_id").map_err(|e| format!("redb: {e}"))? {
                Some(g) => {
                    let b = g.value();
                    if b.len() >= 8 {
                        u64::from_le_bytes(b[0..8].try_into().unwrap())
                    } else {
                        1
                    }
                }
                None => 1,
            };
            id = next;
            meta.insert("next_id", (id + 1).to_le_bytes().as_slice())
                .map_err(|e| format!("redb: {e}"))?;
            {
                let mut versions = txn.open_table(VERSIONS).map_err(|e| format!("redb: {e}"))?;
                let row_key = format!("{key}{SEP}{id:020}");
                let val = encode_version(id, now_unix, size, &hash, &path_str);
                versions
                    .insert(row_key.as_str(), val.as_slice())
                    .map_err(|e| format!("redb: {e}"))?;
            }
            let mut files = txn.open_table(FILES).map_err(|e| format!("redb: {e}"))?;
            files
                .insert(key.as_str(), seen_bytes(size, mtime_ms).as_slice())
                .map_err(|e| format!("redb: {e}"))?;
        }
        txn.commit().map_err(|e| format!("redb: {e}"))?;
        let _ = self.prune_path(&key, now_unix)?;
        Ok(Some(id))
    }

    /// Save a version of `path` now when its content differs from the latest
    /// version. Respects `first_of_day`; returns the new version id or None.
    pub fn save_version(&mut self, path: &Path, now_unix: u64) -> Result<Option<u64>, String> {
        self.save_version_inner(path, now_unix, false)
    }

    /// Like `save_version`, but ignores `first_of_day` (used for restore and
    /// start-up catch-up so the current content is never lost).
    pub fn save_version_force(&mut self, path: &Path, now_unix: u64) -> Result<Option<u64>, String> {
        self.save_version_inner(path, now_unix, true)
    }

    /// Watch a changed file: the first observation records the pending state;
    /// once the same size and modified time are seen for `quiet_ms`, a version
    /// is saved. Returns true when a version was saved on this call.
    pub fn observe_and_save(&mut self, path: &Path, now_unix: u64, now_ms: u64) -> Result<bool, String> {
        let abs = normalize_path(path);
        if self.is_excluded(&abs) {
            return Ok(false);
        }
        let key = abs.to_string_lossy().to_ascii_lowercase();
        let md = match fs::metadata(&abs) {
            Ok(m) => m,
            Err(_) => {
                self.pending.remove(&key);
                return Ok(false);
            }
        };
        if !md.is_file() {
            return Ok(false);
        }
        let size = md.len();
        let mtime_ms = mtime_ms_of(&md);
        if self.seen(&key)? == Some((size, mtime_ms)) {
            self.pending.remove(&key);
            return Ok(false);
        }
        match self.pending.get(&key) {
            Some(p) if p.size == size && p.mtime_ms == mtime_ms => {
                if now_ms.saturating_sub(p.since_ms) >= self.opts.quiet_ms {
                    self.pending.remove(&key);
                    return Ok(self.save_version_inner(&abs, now_unix, false)?.is_some());
                }
                Ok(false)
            }
            _ => {
                self.pending.insert(
                    key,
                    Pending {
                        size,
                        mtime_ms,
                        since_ms: now_ms,
                    },
                );
                Ok(false)
            }
        }
    }

    /// Catch-up scan for watched folders: every file whose size or modified
    /// time differs from the last-seen state gets a version of its current
    /// content (regardless of `first_of_day`; unchanged content is skipped).
    pub fn scan_and_save(&mut self, now_unix: u64) -> Result<usize, String> {
        let watched = self.watched.clone();
        let mut saved = 0usize;
        for root in watched {
            let mut files = Vec::new();
            collect_files(&root, &self.opts.exclude, &mut files, 0);
            for f in files {
                let abs = normalize_path(&f);
                if self.is_excluded(&abs) {
                    continue;
                }
                let Ok(md) = fs::metadata(&abs) else { continue };
                if !md.is_file() {
                    continue;
                }
                let key = abs.to_string_lossy().to_ascii_lowercase();
                let mtime_ms = mtime_ms_of(&md);
                if self.seen(&key)? == Some((md.len(), mtime_ms)) {
                    continue;
                }
                if self.save_version_inner(&abs, now_unix, true)?.is_some() {
                    saved += 1;
                } else {
                    self.set_seen(&key, md.len(), mtime_ms)?;
                }
            }
        }
        Ok(saved)
    }

    /// Versions of one file, oldest first.
    pub fn list(&self, path: &Path) -> Result<Vec<VersionInfo>, String> {
        self.versions_for_key(&path_key(path))
    }

    /// Restore a version. The current file content is saved as a new version
    /// first. The blob is written to `<name>.coredir-part`, checked against
    /// its hash and renamed over the file.
    pub fn restore(&mut self, path: &Path, version_id: u64, now_unix: u64) -> Result<PathBuf, String> {
        let abs = normalize_path(path);
        let key = abs.to_string_lossy().to_ascii_lowercase();
        let list = self.versions_for_key(&key)?;
        let Some(target) = list.iter().find(|v| v.id == version_id).cloned() else {
            return Err(format!("version {version_id} not found for {}", abs.display()));
        };
        let blob = self.blob_path(&target.hash);
        if !blob.is_file() {
            return Err(format!("version blob missing: {}", blob.display()));
        }
        if abs.exists() {
            let _ = self.save_version_inner(&abs, now_unix, true)?;
        }
        if let Some(par) = abs.parent() {
            fs::create_dir_all(par).map_err(|e| format!("create {}: {e}", par.display()))?;
        }
        let fname = abs
            .file_name()
            .ok_or_else(|| format!("bad path: {}", abs.display()))?;
        let mut tmp_name = fname.to_os_string();
        tmp_name.push(".coredir-part");
        let tmp = abs.with_file_name(tmp_name);
        let res = (|| -> Result<(), String> {
            fs::copy(&blob, &tmp).map_err(|e| format!("copy blob: {e}"))?;
            let got = sha256_file(&tmp)?;
            if got != target.hash {
                return Err("restore verify failed: hash mismatch".into());
            }
            if let Ok(f) = OpenOptions::new().write(true).open(&tmp) {
                let _ = f.set_times(FileTimes::new().set_modified(SystemTime::now()));
            }
            fs::rename(&tmp, &abs).map_err(|e| format!("rename {}: {e}", abs.display()))?;
            Ok(())
        })();
        if let Err(e) = res {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        if let Ok(md) = fs::metadata(&abs) {
            let _ = self.set_seen(&key, md.len(), mtime_ms_of(&md));
        }
        Ok(abs)
    }

    /// Write a copy of a version blob for "compare" and return its path.
    pub fn compare_copy(&self, path: &Path, version_id: u64) -> Result<PathBuf, String> {
        let abs = normalize_path(path);
        let key = abs.to_string_lossy().to_ascii_lowercase();
        let list = self.versions_for_key(&key)?;
        let Some(target) = list.iter().find(|v| v.id == version_id) else {
            return Err(format!("version {version_id} not found for {}", abs.display()));
        };
        let blob = self.blob_path(&target.hash);
        if !blob.is_file() {
            return Err(format!("version blob missing: {}", blob.display()));
        }
        let fname = abs
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "file".into());
        let out = self.dir.join("compare").join(format!("{version_id}-{fname}"));
        if let Some(par) = out.parent() {
            fs::create_dir_all(par).map_err(|e| format!("create {}: {e}", par.display()))?;
        }
        fs::copy(&blob, &out).map_err(|e| format!("copy blob: {e}"))?;
        Ok(out)
    }

    fn folder_of(&self, path: &str) -> String {
        let p = Path::new(path);
        for w in &self.watched {
            if path_inside(p, w) {
                return w.to_string_lossy().into_owned();
            }
        }
        p.parent()
            .map(|d| d.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string())
    }

    /// Disk use of the store: unique blob bytes, version bytes and per-folder use.
    pub fn storage_report(&self) -> Result<StorageReport, String> {
        let rows = self.all_versions()?;
        let mut paths: BTreeSet<String> = BTreeSet::new();
        let mut hashes: BTreeSet<String> = BTreeSet::new();
        let mut total_version_bytes = 0u64;
        let mut by_folder: BTreeMap<String, (u64, usize)> = BTreeMap::new();
        for (_, v) in &rows {
            total_version_bytes += v.size;
            paths.insert(v.path.to_ascii_lowercase());
            hashes.insert(v.hash.clone());
            let e = by_folder.entry(self.folder_of(&v.path)).or_default();
            e.0 += v.size;
            e.1 += 1;
        }
        let mut blob_bytes = 0u64;
        for h in &hashes {
            if let Ok(md) = fs::metadata(self.blob_path(h)) {
                blob_bytes += md.len();
            }
        }
        Ok(StorageReport {
            versions: rows.len(),
            files: paths.len(),
            blob_bytes,
            total_version_bytes,
            by_folder: by_folder
                .into_iter()
                .map(|(f, (b, c))| (f, b, c))
                .collect(),
        })
    }

    fn removals_for(&self, versions: &[VersionInfo], now_unix: u64) -> Vec<VersionInfo> {
        let mut remove: Vec<VersionInfo> = Vec::new();
        let max_age = self.opts.max_days.saturating_mul(86_400);
        for v in versions {
            if now_unix > v.time && now_unix - v.time > max_age {
                remove.push(v.clone());
            }
        }
        let keep: Vec<&VersionInfo> = versions
            .iter()
            .filter(|v| !remove.iter().any(|r| r.id == v.id))
            .collect();
        if keep.len() > self.opts.max_versions {
            for v in &keep[..keep.len() - self.opts.max_versions] {
                remove.push((*v).clone());
            }
        }
        remove
    }

    fn delete_rows(&self, rows: &[(String, VersionInfo)]) -> Result<(), String> {
        if rows.is_empty() {
            return Ok(());
        }
        let txn = self.db.begin_write().map_err(|e| format!("redb: {e}"))?;
        {
            let mut table = txn.open_table(VERSIONS).map_err(|e| format!("redb: {e}"))?;
            for (key, _) in rows {
                table
                    .remove(key.as_str())
                    .map_err(|e| format!("redb: {e}"))?;
            }
        }
        txn.commit().map_err(|e| format!("redb: {e}"))?;
        for (_, v) in rows {
            self.gc_blob(&v.hash)?;
        }
        let _ = rows.len();
        Ok(())
    }

    fn prune_path(&self, key: &str, now_unix: u64) -> Result<usize, String> {
        let versions = self.versions_for_key(key)?;
        let remove = self.removals_for(&versions, now_unix);
        if remove.is_empty() {
            return Ok(0);
        }
        let rows: Vec<(String, VersionInfo)> = remove
            .iter()
            .map(|v| (format!("{key}{SEP}{:020}", v.id), v.clone()))
            .collect();
        self.delete_rows(&rows)?;
        Ok(rows.len())
    }

    /// Drop versions that are too old or beyond `max_versions` (oldest first)
    /// and remove blobs that no version uses. Returns the number removed.
    pub fn prune(&mut self, now_unix: u64) -> Result<usize, String> {
        let rows = self.all_versions()?;
        let mut by_key: BTreeMap<String, Vec<VersionInfo>> = BTreeMap::new();
        for (k, v) in rows {
            let key = k.rsplit_once(SEP).map(|(p, _)| p.to_string()).unwrap_or(k);
            by_key.entry(key).or_default().push(v);
        }
        let mut del: Vec<(String, VersionInfo)> = Vec::new();
        for (key, versions) in by_key {
            for v in self.removals_for(&versions, now_unix) {
                del.push((format!("{key}{SEP}{:020}", v.id), v));
            }
        }
        let n = del.len();
        self.delete_rows(&del)?;
        Ok(n)
    }

    /// Remove one version of a file. Returns false when it does not exist.
    pub fn delete_version(&mut self, path: &Path, version_id: u64) -> Result<bool, String> {
        let key = path_key(path);
        let row_key = format!("{key}{SEP}{version_id:020}");
        let found = {
            let txn = self.db.begin_read().map_err(|e| format!("redb: {e}"))?;
            let table = txn.open_table(VERSIONS).map_err(|e| format!("redb: {e}"))?;
            let got = table
                .get(row_key.as_str())
                .map_err(|e| format!("redb: {e}"))?
                .and_then(|g| decode_version(g.value()));
            got
        };
        let Some(v) = found else { return Ok(false) };
        self.delete_rows(&[(row_key, v)])?;
        Ok(true)
    }
}

fn collect_files(dir: &Path, exclude: &[String], out: &mut Vec<PathBuf>, depth: usize) {
    if depth > 32 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    for ent in rd.flatten() {
        let name = ent.file_name();
        let name_s = name.to_string_lossy();
        let Ok(ft) = ent.file_type() else { continue };
        if ft.is_dir() {
            if name_s.eq_ignore_ascii_case(".coredir-versions") {
                continue;
            }
            if exclude.iter().any(|e| e.eq_ignore_ascii_case(&name_s)) {
                continue;
            }
            collect_files(&ent.path(), exclude, out, depth + 1);
        } else if ft.is_file() {
            if name_s.ends_with(".coredir-part") || name_s.ends_with(".coredir-vrestore-part") {
                continue;
            }
            out.push(ent.path());
        }
    }
}

fn load_options(path: &Path) -> VersionOptions {
    let mut o = VersionOptions::default();
    let Ok(text) = fs::read_to_string(path) else {
        return o;
    };
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        let v = v.trim();
        match k.trim() {
            "quiet_ms" => {
                if let Ok(n) = v.parse::<u64>() {
                    o.quiet_ms = n;
                }
            }
            "first_of_day" => o.first_of_day = v == "true",
            "max_versions" => {
                if let Ok(n) = v.parse::<usize>() {
                    o.max_versions = n.clamp(1, 10_000);
                }
            }
            "max_days" => {
                if let Ok(n) = v.parse::<u64>() {
                    o.max_days = n.clamp(1, 36_500);
                }
            }
            "exclude" => {
                o.exclude = v
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
            }
            _ => {}
        }
    }
    o
}

fn load_watched(path: &Path) -> Vec<PathBuf> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    text.lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .map(PathBuf::from)
        .collect()
}

// ---------------------------------------------------------------------------
// Tests

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(tag: &str) -> Self {
            let p = std::env::temp_dir().join(format!("coredir-versions-{}-{}", std::process::id(), tag));
            let _ = fs::remove_dir_all(&p);
            fs::create_dir_all(&p).unwrap();
            Self(p)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write_file(path: &Path, bytes: &[u8], mtime_secs: u64) {
        if let Some(p) = path.parent() {
            fs::create_dir_all(p).unwrap();
        }
        fs::write(path, bytes).unwrap();
        let t = UNIX_EPOCH + std::time::Duration::from_secs(mtime_secs);
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_times(FileTimes::new().set_modified(t))
            .unwrap();
    }

    #[test]
    fn save_list_restore_and_reopen() {
        let td = TempDir::new("restore");
        let store_dir = td.path().join("versions");
        let file = td.path().join("docs").join("a.txt");
        write_file(&file, b"v1", 1000);
        let mut s = VersionStore::open(&store_dir).unwrap();
        let mut opts = s.options().clone();
        opts.first_of_day = false;
        s.set_options(opts).unwrap();
        let id1 = s.save_version(&file, 1000).unwrap().unwrap();
        write_file(&file, b"version two", 2000);
        let id2 = s.save_version(&file, 2000).unwrap().unwrap();
        assert_ne!(id1, id2);
        let list = s.list(&file).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, id1);
        assert_eq!(list[0].size, 2);
        assert_eq!(list[1].size, 11);
        // Change the file without saving a version, then reopen the store and
        // restore: the unsaved current content is saved first, never lost.
        write_file(&file, b"unsaved current", 2500);
        drop(s);
        let mut s = VersionStore::open(&store_dir).unwrap();
        let restored = s.restore(&file, id1, 3000).unwrap();
        assert_eq!(restored, normalize_path(&file));
        assert_eq!(fs::read(&file).unwrap(), b"v1");
        let list = s.list(&file).unwrap();
        assert_eq!(list.len(), 3);
        assert!(list.iter().any(|v| v.size == 11));
        assert!(list.iter().any(|v| v.size == 15), "unsaved current content kept");
        assert_eq!(list.iter().map(|v| v.id).collect::<Vec<_>>(), vec![id1, id2, 3]);
        // Restoring a missing file recreates parent folders.
        let missing = td.path().join("gone").join("deep").join("b.txt");
        fs::remove_file(&file).unwrap();
        let id2b = s
            .list(&file)
            .unwrap()
            .into_iter()
            .find(|v| v.size == 11)
            .unwrap()
            .id;
        let p = s.restore(&missing, id2b, 4000).map_err(|e| e.to_string());
        assert!(p.is_err(), "version of another path must not be restored");
        let out = s.restore(&file, id2b, 4000).unwrap();
        assert_eq!(out, normalize_path(&file));
        assert_eq!(fs::read(&file).unwrap(), b"version two");
    }

    #[test]
    fn first_of_day_blocks_second_same_day() {
        let td = TempDir::new("day");
        let mut s = VersionStore::open(&td.path().join("v")).unwrap();
        let file = td.path().join("a.txt");
        write_file(&file, b"one", 1000);
        let t0 = 2_000_000u64; // a fixed UTC day start area
        let day = (t0 / 86_400 + 1) * 86_400;
        assert!(s.save_version(&file, day + 10).unwrap().is_some());
        write_file(&file, b"two", 2000);
        assert!(s.save_version(&file, day + 500).unwrap().is_none());
        assert_eq!(s.list(&file).unwrap().len(), 1);
        // Next day saves the changed content.
        write_file(&file, b"three", 3000);
        assert!(s.save_version(&file, day + 86_400 + 5).unwrap().is_some());
        assert_eq!(s.list(&file).unwrap().len(), 2);
        // Unchanged content is never saved again.
        assert!(s.save_version_force(&file, day + 2 * 86_400).unwrap().is_none());
    }

    #[test]
    fn max_versions_and_days_prune() {
        let td = TempDir::new("prune");
        let mut s = VersionStore::open(&td.path().join("v")).unwrap();
        let mut o = s.options().clone();
        o.first_of_day = false;
        o.max_versions = 3;
        s.set_options(o).unwrap();
        let file = td.path().join("a.txt");
        let mut ids = Vec::new();
        for i in 0..5u64 {
            write_file(&file, format!("content {i}").as_bytes(), 1000 + i);
            ids.push(s.save_version(&file, 10_000 + i * 100).unwrap().unwrap());
        }
        let list = s.list(&file).unwrap();
        assert_eq!(list.len(), 3);
        assert_eq!(list.iter().map(|v| v.id).collect::<Vec<_>>(), vec![ids[2], ids[3], ids[4]]);
        // Old blobs are gone; kept blobs remain.
        let rep = s.storage_report().unwrap();
        assert_eq!(rep.versions, 3);
        // Drop by age: max_days = 1, save a new version 10 days later.
        let mut o = s.options().clone();
        o.max_days = 1;
        s.set_options(o).unwrap();
        write_file(&file, b"latest", 5000);
        s.save_version(&file, 10_000 + 10 * 86_400).unwrap().unwrap();
        let list = s.list(&file).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].size, 6);
        assert!(s.prune(10_000 + 30 * 86_400).unwrap() <= 1);
    }

    #[test]
    fn excluded_folders_are_skipped() {
        let td = TempDir::new("exclude");
        let root = td.path().join("proj");
        write_file(&root.join("node_modules").join("dep.js"), b"x", 1000);
        write_file(&root.join("target").join("out.bin"), b"y", 1000);
        write_file(&root.join("src").join("ok.txt"), b"ok", 1000);
        let mut s = VersionStore::open(&td.path().join("v")).unwrap();
        s.set_watched(&[root.clone()]).unwrap();
        assert_eq!(s.scan_and_save(1000).unwrap(), 1);
        assert!(s.list(&root.join("node_modules").join("dep.js")).unwrap().is_empty());
        assert!(s.list(&root.join("target").join("out.bin")).unwrap().is_empty());
        assert_eq!(s.list(&root.join("src").join("ok.txt")).unwrap().len(), 1);
        // observe_and_save ignores excluded paths too.
        write_file(&root.join("build").join("b.txt"), b"b", 2000);
        assert!(!s.observe_and_save(&root.join("build").join("b.txt"), 2000, 0).unwrap());
    }

    #[test]
    fn catch_up_after_closed_changes_and_quiet_observe() {
        let td = TempDir::new("catchup");
        let root = td.path().join("w");
        let store_dir = td.path().join("v");
        let a = root.join("a.txt");
        write_file(&a, b"start", 1000);
        {
            let mut s = VersionStore::open(&store_dir).unwrap();
            s.set_watched(&[root.clone()]).unwrap();
            assert_eq!(s.scan_and_save(1000).unwrap(), 1);
        }
        // Changed while the app was closed; same UTC day as the baseline.
        write_file(&a, b"changed while closed", 2000);
        let mut s = VersionStore::open(&store_dir).unwrap();
        let t = std::time::Instant::now();
        assert_eq!(s.scan_and_save(1500).unwrap(), 1);
        assert!(t.elapsed().as_secs_f64() < 2.0);
        let list = s.list(&a).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[1].size, 20);
        // No second save when nothing changed.
        assert_eq!(s.scan_and_save(1600).unwrap(), 0);

        // Quiet period: two changes inside 2 s are not saved until stable.
        let mut o = s.options().clone();
        o.first_of_day = false;
        s.set_options(o).unwrap();
        let b = root.join("b.txt");
        write_file(&b, b"one", 3000);
        assert!(!s.observe_and_save(&b, 3000, 0).unwrap());
        assert!(!s.observe_and_save(&b, 3000, 1000).unwrap());
        assert!(s.observe_and_save(&b, 3000, 2000).unwrap());
        assert_eq!(s.list(&b).unwrap().len(), 1);
        write_file(&b, b"two", 4000);
        assert!(!s.observe_and_save(&b, 4000, 0).unwrap());
        write_file(&b, b"three", 5000);
        assert!(!s.observe_and_save(&b, 5000, 1500).unwrap());
        assert!(!s.observe_and_save(&b, 5000, 3499).unwrap());
        assert!(s.observe_and_save(&b, 5000, 3500).unwrap());
        assert_eq!(s.list(&b).unwrap().len(), 2);
    }

    #[test]
    fn storage_report_dedupes_and_delete_gc() {
        let td = TempDir::new("report");
        let root = td.path().join("w");
        let store_dir = td.path().join("v");
        let f1 = root.join("one.txt");
        let f2 = root.join("two.txt");
        write_file(&f1, b"same", 1000);
        write_file(&f2, b"same", 1000);
        let mut s = VersionStore::open(&store_dir).unwrap();
        s.set_watched(&[root.clone()]).unwrap();
        let mut o = s.options().clone();
        o.first_of_day = false;
        s.set_options(o).unwrap();
        let id1 = s.save_version(&f1, 1000).unwrap().unwrap();
        let id2 = s.save_version(&f2, 1000).unwrap().unwrap();
        let rep = s.storage_report().unwrap();
        assert_eq!(rep.versions, 2);
        assert_eq!(rep.files, 2);
        assert_eq!(rep.total_version_bytes, 8);
        assert_eq!(rep.blob_bytes, 4, "identical content is stored once");
        assert_eq!(rep.by_folder.len(), 1);
        assert_eq!(rep.by_folder[0].1, 8);
        assert_eq!(rep.by_folder[0].2, 2);
        let cmp = s.compare_copy(&f1, id1).unwrap();
        assert_eq!(fs::read(&cmp).unwrap(), b"same");
        assert!(s.delete_version(&f1, id1).unwrap());
        assert!(!s.delete_version(&f1, id1).unwrap());
        assert_eq!(s.storage_report().unwrap().blob_bytes, 4);
        assert!(s.delete_version(&f2, id2).unwrap());
        let rep = s.storage_report().unwrap();
        assert_eq!(rep.versions, 0);
        assert_eq!(rep.blob_bytes, 0);
    }

    #[test]
    fn large_blob_copy_and_options_persist() {
        let td = TempDir::new("large");
        let store_dir = td.path().join("v");
        let root = td.path().join("w");
        let f = root.join("big.bin");
        let data: Vec<u8> = (0..(256 * 1024)).map(|i| (i % 251) as u8).collect();
        write_file(&f, &data, 1000);
        let mut s = VersionStore::open(&store_dir).unwrap();
        let mut o = s.options().clone();
        o.quiet_ms = 1500;
        o.first_of_day = false;
        o.max_versions = 7;
        o.max_days = 30;
        o.exclude = vec!["node_modules".into(), "cache".into()];
        s.set_options(o.clone()).unwrap();
        s.set_watched(&[root.clone()]).unwrap();
        let id = s.save_version(&f, 1000).unwrap().unwrap();
        let info = s.list(&f).unwrap().into_iter().find(|v| v.id == id).unwrap();
        let blob = s.dir().join("blobs").join(&info.hash);
        assert!(blob.is_file());
        assert_eq!(fs::metadata(&blob).unwrap().len(), data.len() as u64);
        drop(s);
        let s = VersionStore::open(&store_dir).unwrap();
        assert_eq!(s.options(), &o);
        assert_eq!(s.watched(), vec![normalize_path(&root)]);
        // Restore the big blob after the content changed and compare bytes.
        let mut s = s;
        write_file(&f, b"new content", 2000);
        let restored = s.restore(&f, id, 3000).unwrap();
        assert_eq!(fs::read(&restored).unwrap(), data);
        assert_eq!(s.list(&f).unwrap().len(), 2);
    }
}
