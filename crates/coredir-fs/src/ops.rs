//! File operations engine: copy, move, Recycle Bin delete, rename and the
//! undo/redo journal. No UI code.
//!
//! Safety rules (coredir-plan.md section 9):
//! - Every copy is written to `<final name>.coredir-part` in the destination
//!   folder and renamed to its final name in one step. A crash can leave a
//!   temp file, never a complete-looking partial file under the real name.
//! - An existing destination file is only replaced by that final rename, and
//!   the source is never modified or deleted unless the copy was verified.
//! - Every undoable action (copy, move, rename, Recycle Bin delete) writes an
//!   "intent" record to the journal before it touches a file and updates the
//!   record when it is done. Undo repairs an intent record left by a crash.
//!
//! Speed (measured on the test PC, see D-066, D-071, D-074 and D-076):
//! - A folder copied into a fresh destination name is written directly into a
//!   single `<name>.coredir-part` folder with final file names on 5 worker
//!   threads, one `CopyFileEx` call per small file (D-076), then that folder
//!   is renamed in one step. A kill leaves only files inside a `.coredir-part`
//!   folder, never a complete-looking file.
//! - Every copy path keeps the source file's copied attributes (read-only,
//!   hidden, system, temporary) and last-write time, the same set `CopyFileEx`
//!   keeps for tree copies (D-077): tree copies through `CopyFileExW`, all
//!   other paths with `source_meta` / `apply_source_meta`. A new copy gets the
//!   archive bit and the current creation and last-access times, as with
//!   `CopyFileEx`. Undo clears read-only before it removes a copied file.
//! - Small files copied into an existing folder, or as single files (up to
//!   64 MiB), copy on 2 worker threads. The finished temp file is renamed
//!   through its own open handle (`SetFileInformationByHandle` with
//!   `FileRenameInfo`); closing it and calling `MoveFileEx` was about 1.7x
//!   slower per file.
//! - Larger files use a two-buffer pipeline (one reader thread, 16 MiB
//!   buffers) into the temp name. The destination is written unbuffered
//!   (`FILE_FLAG_NO_BUFFERING`) in 4 KiB-aligned pieces; see D-074. When the
//!   drive throttles the pipeline, the copy restarts with one `CopyFileEx`
//!   call. Both paths report bytes, pause and cancel.
//! - Recycle Bin delete and undo run in chunks of 1024 files: the `$R` moves
//!   run on one thread, then the `$I` records of that chunk are written (or
//!   deleted on undo) on 2 threads. Moves in one folder do not get faster with
//!   more threads (NTFS directory index lock), and overlapping `$R` moves with
//!   `$I` writes in the Recycle Bin folder is slower than doing them in turn.

use crate::recycle;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, FILETIME, GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CopyFileExW, CreateFileW, FileRenameInfo, FindClose, FindFirstFileW, FindNextFileW, GetFileAttributesW,
    LPPROGRESS_ROUTINE_CALLBACK_REASON, MoveFileExW, ReadFile, SetFileAttributesW, SetFileInformationByHandle,
    SetFilePointerEx, SetFileTime, WriteFile, CREATE_ALWAYS, DELETE, FILE_ATTRIBUTE_ARCHIVE,
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_READONLY,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SYSTEM, FILE_ATTRIBUTE_TEMPORARY,
    FILE_BEGIN, FILE_CREATION_DISPOSITION, FILE_FLAGS_AND_ATTRIBUTES, FILE_FLAG_NO_BUFFERING,
    FILE_FLAG_SEQUENTIAL_SCAN, FILE_SHARE_DELETE, FILE_SHARE_MODE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    FILE_WRITE_ATTRIBUTES, INVALID_FILE_ATTRIBUTES, MOVEFILE_REPLACE_EXISTING, MOVE_FILE_FLAGS, OPEN_EXISTING,
    WIN32_FIND_DATAW,
};

/// Suffix of an in-progress copy. A file with this suffix is never a complete
/// copy and is never shown under its final name.
pub const PART_SUFFIX: &str = ".coredir-part";

/// Files larger than this use the large-file pipeline (with a `CopyFileEx`
/// fallback).
const SMALL_MAX: u64 = 64 * 1024 * 1024;
/// Buffer size of the two-buffer large-file pipeline (one buffer being read,
/// one being written). The buffers are 4 KiB aligned for unbuffered writes to
/// the destination.
const LARGE_BUF_BYTES: usize = 16 * 1024 * 1024;
/// The pipeline is abandoned and the copy restarts with `CopyFileEx` when,
/// after `LARGE_FAST_AFTER`, it has written fewer than `LARGE_FAST_MIN` bytes:
/// the drive is throttling then. Probes (D-074): unbuffered pipeline runs copy
/// 4.3 GiB in 1.00–1.06 s (4.1–4.6 GB/s); the buffered `CopyFileEx` path took
/// 1.05 s fast and up to 11.3 s when the drive stalled.
const LARGE_FAST_AFTER: std::time::Duration = std::time::Duration::from_millis(1500);
const LARGE_FAST_MIN: u64 = 1280 * 1024 * 1024;
/// Small-file copy threads for single files and merges into an existing
/// folder: 2 and 4 were equal in the probes, 8 was slower; 2 keeps the fixed
/// cost low.
const COPY_WORKERS: usize = 2;
/// Worker threads for a folder copied into a fresh destination name (one
/// `CopyFileEx` call per small file). Probes on 10,000 x 4 KB bench files
/// (D-076): 5 workers 1450–1500 ms (4: 1492–1509, 3: 1567–1617, 6: 1481–1591),
/// against 2365 ms for open + read + write + close on 2 workers.
const TREE_WORKERS: usize = 5;
/// Rename work on NTFS: measured on the test PC, two or more threads renaming
/// in the same folder are up to 18x SLOWER than one thread (directory index
/// lock contention: 1 thread 0.36 ms/file, 2 threads 1.5 ms/file, 12 threads
/// 6.9 ms/file for Recycle Bin moves), so moves, rename and undo move passes
/// run on a single thread.
const RENAME_WORKERS: usize = 1;
/// Threads that write or delete the `$I` records of a Recycle Bin chunk.
const INFO_WORKERS: usize = 2;
/// Recycle Bin moves and undo run in chunks of this many files: the `$R`
/// moves run first, then the `$I` records of the chunk. Keeps the window in
/// which a crash can leave a moved file without its `$I` record small.
const RECYCLE_BATCH: usize = 1024;
const SHARE_ALL: u32 = FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0 | FILE_SHARE_DELETE.0;
const VERIFY_BUF: usize = 1024 * 1024;
/// File attributes copied from the source: the set `CopyFileExW` keeps for
/// tree copies (probe, D-077: read-only, hidden, system and temporary).
const COPIED_ATTRS: u32 = FILE_ATTRIBUTE_READONLY.0
    | FILE_ATTRIBUTE_HIDDEN.0
    | FILE_ATTRIBUTE_SYSTEM.0
    | FILE_ATTRIBUTE_TEMPORARY.0;
/// Attributes recorded and checked for a copied file: the copied set plus the
/// archive bit that every new copy gets (as `CopyFileExW` does).
const KEPT_ATTRS: u32 = COPIED_ATTRS | FILE_ATTRIBUTE_ARCHIVE.0;

pub fn part_suffix() -> &'static str {
    PART_SUFFIX
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictPolicy {
    Replace,
    Skip,
    Rename,
}

#[derive(Clone, Debug)]
pub struct OpOptions {
    pub verify: bool,
    pub conflict: ConflictPolicy,
}

impl Default for OpOptions {
    fn default() -> Self {
        Self { verify: false, conflict: ConflictPolicy::Replace }
    }
}

#[derive(Default, Clone, Debug)]
pub struct OpProgress {
    pub files_total: u64,
    pub files_done: u64,
    pub bytes_total: u64,
    pub bytes_done: u64,
    pub current: String,
}

#[derive(Default)]
pub struct OpControl {
    cancel: AtomicBool,
    paused: AtomicBool,
}

impl OpControl {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
    pub fn is_canceled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }
    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::SeqCst);
    }
    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }
}

#[derive(Clone, Debug, Default)]
pub struct OpOutcome {
    pub ok: bool,
    pub error: Option<String>,
    pub files: u64,
    pub files_done: u64,
    pub bytes: u64,
    pub bytes_done: u64,
    pub failed: u64,
    pub skipped: u64,
    pub canceled: bool,
    pub verified: bool,
    pub ms: f64,
}

// ---------------------------------------------------------------------------
// Win32 helpers
// ---------------------------------------------------------------------------

/// Owned file handle. Closed on drop.
struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn win_code(e: &windows::core::Error) -> u32 {
    (e.code().0 as u32) & 0xFFFF
}

fn win_err(e: windows::core::Error) -> String {
    format!("Windows error {}", win_code(&e))
}

fn open_file(
    path: &str,
    access: u32,
    share: u32,
    disp: FILE_CREATION_DISPOSITION,
    flags: u32,
) -> Result<Handle, String> {
    let w = wide(path);
    unsafe {
        CreateFileW(
            PCWSTR(w.as_ptr()),
            access,
            FILE_SHARE_MODE(share),
            None,
            disp,
            FILE_FLAGS_AND_ATTRIBUTES(flags),
            None,
        )
    }
    .map(Handle)
    .map_err(|e| format!("Cannot open {}: {}", short_path(path), win_err(e)))
}

fn move_raw(from: &str, to: &str) -> Result<(), String> {
    let a = wide(from);
    let b = wide(to);
    unsafe { MoveFileExW(PCWSTR(a.as_ptr()), PCWSTR(b.as_ptr()), MOVE_FILE_FLAGS(0)) }
        .map_err(|e| format!("Cannot move {}: {}", short_path(from), win_err(e)))
}

fn move_replace(from: &str, to: &str) -> Result<(), String> {
    let a = wide(from);
    let b = wide(to);
    unsafe { MoveFileExW(PCWSTR(a.as_ptr()), PCWSTR(b.as_ptr()), MOVE_FILE_FLAGS(MOVEFILE_REPLACE_EXISTING.0)) }
        .map_err(|e| format!("Cannot rename {} to {}: {}", short_path(from), short_path(to), win_err(e)))
}

// ---------------------------------------------------------------------------
// Path helpers
// ---------------------------------------------------------------------------

fn split_ext(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    }
}

fn join(dir: &str, name: &str) -> String {
    Path::new(dir).join(name).to_string_lossy().into_owned()
}

fn file_name_of(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn parent_of(path: &str) -> String {
    Path::new(path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
}

fn short_path(path: &str) -> String {
    let n = file_name_of(path);
    if n.is_empty() { path.to_string() } else { n }
}

fn path_exists(path: &str) -> bool {
    let w = wide(path);
    unsafe { GetFileAttributesW(PCWSTR(w.as_ptr())) != INVALID_FILE_ATTRIBUTES }
}

fn is_dir_path(path: &str) -> bool {
    let w = wide(path);
    let a = unsafe { GetFileAttributesW(PCWSTR(w.as_ptr())) };
    a != INVALID_FILE_ATTRIBUTES && (a & 0x10) != 0
}

/// Directory entries from one `FindFirstFileW` / `FindNextFileW` pass:
/// `(name, is_directory, size_bytes)`. No per-entry stat call (the copy plan
/// needs the name, the directory flag and the size of every entry).
fn find_entries(dir: &str) -> Result<Vec<(String, bool, u64)>, String> {
    let pattern = if dir.ends_with('\\') { format!("{dir}*") } else { format!("{dir}\\*") };
    let w = wide(&pattern);
    let mut data = WIN32_FIND_DATAW::default();
    let h = match unsafe { FindFirstFileW(PCWSTR(w.as_ptr()), &mut data) } {
        Ok(h) => h,
        Err(e) => {
            let code = win_code(&e);
            if code == 2 || code == 18 {
                return Ok(Vec::new());
            }
            return Err(format!("Cannot read {}: {}", short_path(dir), win_err(e)));
        }
    };
    let mut out = Vec::new();
    loop {
        let len = data.cFileName.iter().position(|&c| c == 0).unwrap_or(data.cFileName.len());
        if len > 0 {
            let name = String::from_utf16_lossy(&data.cFileName[..len]);
            if name != "." && name != ".." {
                let is_dir = (data.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0) != 0
                    && (data.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0) == 0;
                let size = ((data.nFileSizeHigh as u64) << 32) | data.nFileSizeLow as u64;
                out.push((name, is_dir, size));
            }
        }
        match unsafe { FindNextFileW(h, &mut data) } {
            Ok(()) => {}
            Err(e) => {
                let code = win_code(&e);
                let _ = unsafe { FindClose(h) };
                if code == 18 {
                    return Ok(out);
                }
                return Err(format!("Cannot read {}: {}", short_path(dir), win_err(e)));
            }
        }
    }
}

/// Clear the read-only attribute of one path, when it is set. A copied
/// read-only file cannot be deleted before this (D-077).
fn clear_readonly(path: &str) {
    let w = wide(path);
    unsafe {
        let a = GetFileAttributesW(PCWSTR(w.as_ptr()));
        if a != INVALID_FILE_ATTRIBUTES && (a & FILE_ATTRIBUTE_READONLY.0) != 0 {
            let _ = SetFileAttributesW(
                PCWSTR(w.as_ptr()),
                FILE_FLAGS_AND_ATTRIBUTES(a & !FILE_ATTRIBUTE_READONLY.0),
            );
        }
    }
}

fn clear_readonly_tree(path: &str) {
    clear_readonly(path);
    let Ok(rd) = std::fs::read_dir(path) else { return };
    for e in rd.flatten() {
        let p = e.path().to_string_lossy().into_owned();
        if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            clear_readonly_tree(&p);
        } else {
            clear_readonly(&p);
        }
    }
}

fn remove_any(path: &str) -> Result<(), String> {
    if is_dir_path(path) {
        if std::fs::remove_dir_all(path).is_ok() {
            return Ok(());
        }
        clear_readonly_tree(path);
        std::fs::remove_dir_all(path).map_err(|e| format!("Cannot remove {}: {e}", short_path(path)))
    } else {
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(_) => {
                clear_readonly(path);
                std::fs::remove_file(path).map_err(|e| format!("Cannot remove {}: {e}", short_path(path)))
            }
        }
    }
}

/// Cached `recycle::volume_root`: `GetVolumePathNameW` costs 0.4-0.7 ms per
/// call on the test PC, which is fine once per volume but far too slow per
/// file. Drive-letter paths are cached under their `x:` key.
fn fast_volume_root(path: &str) -> Option<String> {
    use std::sync::OnceLock;
    static CACHE: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    let bytes = path.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let key = format!("{}:", (bytes[0] as char).to_ascii_lowercase());
        let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
        if let Ok(mut g) = cache.lock() {
            if let Some(v) = g.get(&key) {
                return Some(v.clone());
            }
            let root = recycle::volume_root(path)?;
            g.insert(key, root.clone());
            return Some(root);
        }
    }
    recycle::volume_root(path)
}

fn same_volume(a: &str, b: &str) -> bool {
    match (fast_volume_root(a), fast_volume_root(b)) {
        (Some(x), Some(y)) => x == y,
        _ => {
            let da = a.chars().next().map(|c| c.to_ascii_lowercase());
            let db = b.chars().next().map(|c| c.to_ascii_lowercase());
            da.is_some() && da == db
        }
    }
}

fn elapsed_ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

/// Resolve the destination of `name` inside `dir` under the conflict policy.
/// Returns the final path and whether the item must be skipped.
fn resolve_dest(dir: &str, name: &str, conflict: ConflictPolicy) -> (String, bool) {
    let cand = join(dir, name);
    if conflict == ConflictPolicy::Replace {
        // The final rename replaces an existing file; no check needed.
        return (cand, false);
    }
    if !path_exists(&cand) {
        return (cand, false);
    }
    match conflict {
        ConflictPolicy::Replace => (cand, false),
        ConflictPolicy::Skip => (cand, true),
        ConflictPolicy::Rename => {
            let (stem, ext) = split_ext(name);
            for n in 2..100_000u32 {
                let c = join(dir, &format!("{stem} ({n}){ext}"));
                if !path_exists(&c) {
                    return (c, false);
                }
            }
            (cand, false)
        }
    }
}

// ---------------------------------------------------------------------------
// Copy
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct FileCopy {
    src: String,
    dst: String,
    temp: String,
    size: u64,
}

/// A folder copied into a fresh destination name: every file is written
/// directly under `temp_root` (a `.coredir-part` folder) with its final name,
/// and the finished folder is renamed to `dst_root` in one step. This removes
/// one rename per file.
struct TreeCopy {
    temp_root: String,
    dst_root: String,
    dirs: Vec<String>,
    files: Vec<FileCopy>,
    bytes: u64,
}

struct CopyPlan {
    files: Vec<FileCopy>,
    trees: Vec<TreeCopy>,
    dirs: Vec<String>,
    skipped: u64,
    bytes: u64,
    failed_expand: u64,
    first_error: Option<String>,
}

impl CopyPlan {
    fn fail(&mut self, msg: String) {
        self.failed_expand += 1;
        if self.first_error.is_none() {
            self.first_error = Some(msg);
        }
    }
}

fn plan_copy(sources: &[String], dest_dir: &str, conflict: ConflictPolicy) -> CopyPlan {
    let mut plan = CopyPlan { files: Vec::new(), trees: Vec::new(), dirs: Vec::new(), skipped: 0, bytes: 0, failed_expand: 0, first_error: None };
    for src in sources {
        let meta = match std::fs::symlink_metadata(src) {
            Ok(m) => m,
            Err(e) => {
                plan.fail(format!("{}: {e}", short_path(src)));
                continue;
            }
        };
        let name = file_name_of(src);
        if name.is_empty() {
            plan.fail(format!("{src}: not a file or folder"));
            continue;
        }
        let (dst_root, skip) = resolve_dest(dest_dir, &name, conflict);
        if skip {
            plan.skipped += 1;
            continue;
        }
        if meta.is_dir() {
            if path_exists(&dst_root) {
                plan.dirs.push(dst_root.clone());
                walk_copy(src, &dst_root, conflict, &mut plan);
            } else {
                let temp_root = format!("{dst_root}{PART_SUFFIX}");
                let mut tree = TreeCopy {
                    temp_root: temp_root.clone(),
                    dst_root: dst_root.clone(),
                    dirs: vec![temp_root.clone()],
                    files: Vec::new(),
                    bytes: 0,
                };
                walk_copy_tree(src, &dst_root, &temp_root, &mut tree, &mut plan);
                plan.bytes += tree.bytes;
                plan.trees.push(tree);
            }
        } else {
            plan.files.push(FileCopy {
                src: src.clone(),
                temp: format!("{dst_root}{PART_SUFFIX}"),
                dst: dst_root,
                size: meta.len(),
            });
            plan.bytes += meta.len();
        }
    }
    plan
}

fn walk_copy(src_dir: &str, dst_dir: &str, conflict: ConflictPolicy, plan: &mut CopyPlan) {
    let entries = match find_entries(src_dir) {
        Ok(e) => e,
        Err(e) => {
            plan.fail(e);
            return;
        }
    };
    for (name, is_dir, size) in entries {
        let src = join(src_dir, &name);
        let (dst, skip) = resolve_dest(dst_dir, &name, conflict);
        if skip {
            plan.skipped += 1;
            continue;
        }
        if is_dir {
            plan.dirs.push(dst.clone());
            walk_copy(&src, &dst, conflict, plan);
        } else {
            plan.files.push(FileCopy {
                src,
                temp: format!("{dst}{PART_SUFFIX}"),
                dst,
                size,
            });
            plan.bytes += size;
        }
    }
}

/// Plan a folder whose destination name does not exist yet: every file gets a
/// temp path inside `temp_dir` (the `.coredir-part` copy of the folder) and
/// keeps its final relative name there.
fn walk_copy_tree(src_dir: &str, dst_dir: &str, temp_dir: &str, tree: &mut TreeCopy, plan: &mut CopyPlan) {
    let entries = match find_entries(src_dir) {
        Ok(e) => e,
        Err(e) => {
            plan.fail(e);
            return;
        }
    };
    for (name, is_dir, size) in entries {
        let src = join(src_dir, &name);
        let dst = join(dst_dir, &name);
        let temp = join(temp_dir, &name);
        if is_dir {
            tree.dirs.push(temp.clone());
            walk_copy_tree(&src, &dst, &temp, tree, plan);
        } else {
            tree.files.push(FileCopy { src, dst, temp, size });
            tree.bytes += size;
        }
    }
}

struct ParStats {
    done: AtomicU64,
    failed: AtomicU64,
    bytes: AtomicU64,
    canceled: AtomicBool,
    current: Mutex<String>,
    errors: Mutex<Vec<String>>,
}

impl ParStats {
    fn new() -> Self {
        Self {
            done: AtomicU64::new(0),
            failed: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
            canceled: AtomicBool::new(false),
            current: Mutex::new(String::new()),
            errors: Mutex::new(Vec::new()),
        }
    }
    fn set_current(&self, name: &str) {
        if let Ok(mut g) = self.current.lock() {
            g.clear();
            g.push_str(name);
        }
    }
    fn push_error(&self, msg: String) {
        if let Ok(mut g) = self.errors.lock() {
            if g.len() < 8 {
                g.push(msg);
            }
        }
    }
    fn first_error(&self) -> Option<String> {
        self.errors.lock().ok().and_then(|g| g.first().cloned())
    }
    fn snapshot(&self, files_total: u64, bytes_total: u64) -> OpProgress {
        OpProgress {
            files_total,
            files_done: self.done.load(Ordering::Relaxed),
            bytes_total,
            bytes_done: self.bytes.load(Ordering::Relaxed),
            current: self.current.lock().map(|g| g.clone()).unwrap_or_default(),
        }
    }
}

/// Run `work(0..n)` on up to `threads` worker threads and report progress from
/// the calling thread every ~30 ms.
fn run_parallel<F>(
    n: usize,
    threads: usize,
    ctl: &OpControl,
    st: &ParStats,
    files_total: u64,
    bytes_total: u64,
    progress: &dyn Fn(OpProgress),
    work: F,
) where
    F: Fn(usize, &ParStats) + Sync,
{
    if n == 0 {
        return;
    }
    let threads = threads.min(n).max(1);
    let next = AtomicUsize::new(0);
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    std::thread::scope(|scope| {
        for _ in 0..threads {
            let tx = tx.clone();
            let next = &next;
            let work = &work;
            scope.spawn(move || {
                loop {
                    if ctl.is_canceled() {
                        st.canceled.store(true, Ordering::Relaxed);
                        break;
                    }
                    while ctl.is_paused() && !ctl.is_canceled() {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    if ctl.is_canceled() {
                        st.canceled.store(true, Ordering::Relaxed);
                        break;
                    }
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= n {
                        break;
                    }
                    work(i, st);
                }
                drop(tx);
            });
        }
        drop(tx);
        loop {
            match rx.recv_timeout(std::time::Duration::from_millis(30)) {
                Ok(()) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => progress(st.snapshot(files_total, bytes_total)),
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
    });
}

thread_local! {
    /// Reused copy buffer per worker thread (64 KiB, grown up to 1 MiB for
    /// larger small files).
    static COPY_BUF: std::cell::RefCell<Vec<u8>> = std::cell::RefCell::new(vec![0u8; 64 * 1024]);
}

/// Source file data a copy keeps: the copied attributes and the last-write
/// time (FILETIME ticks, 0 = unknown). `CopyFileExW` keeps the same set: a
/// probe showed that it copies read-only, hidden, system and temporary, marks
/// the new file archive, keeps the last-write time, and sets the creation and
/// last-access times to the copy time (D-077).
#[derive(Clone, Copy)]
struct SourceMeta {
    attrs: u32,
    modified: u64,
}

fn system_time_ticks(t: std::time::SystemTime) -> Option<u64> {
    const EPOCH_DIFF: u64 = 116_444_736_000_000_000;
    let d = t.duration_since(std::time::UNIX_EPOCH).ok()?;
    d.as_secs()
        .checked_mul(10_000_000)?
        .checked_add(d.subsec_nanos() as u64 / 100)?
        .checked_add(EPOCH_DIFF)
}

fn meta_ticks(t: Result<std::time::SystemTime, std::io::Error>) -> u64 {
    t.ok().and_then(system_time_ticks).unwrap_or(0)
}

fn source_meta(src: &str) -> Result<SourceMeta, String> {
    let meta = std::fs::metadata(src).map_err(|e| format!("Cannot read {}: {e}", short_path(src)))?;
    let w = wide(src);
    let attrs = unsafe { GetFileAttributesW(PCWSTR(w.as_ptr())) };
    Ok(SourceMeta {
        attrs: if attrs == INVALID_FILE_ATTRIBUTES { 0 } else { attrs & COPIED_ATTRS },
        modified: meta_ticks(meta.modified()),
    })
}

fn filetime_of(ticks: u64) -> Option<FILETIME> {
    if ticks == 0 {
        return None;
    }
    Some(FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 })
}

/// Give `dst` the copied attributes and last-write time of the source, like a
/// tree copy does through `CopyFileExW` (D-077). The archive bit is always
/// set, and the other attributes of the new file (for example the
/// not-content-indexed bit from its folder) are kept. Creation and last-access
/// times stay at the copy time, as they do for `CopyFileExW`.
fn apply_file_meta(attrs: u32, modified: u64, dst: &str) -> Result<(), String> {
    if let Some(m) = filetime_of(modified) {
        let h = open_file(dst, FILE_WRITE_ATTRIBUTES.0, SHARE_ALL, OPEN_EXISTING, 0)?;
        unsafe { SetFileTime(h.0, None, None, Some(&m as *const FILETIME)) }
            .map_err(|e| format!("Cannot set the time of {}: {}", short_path(dst), win_err(e)))?;
    }
    let w = wide(dst);
    let cur = unsafe { GetFileAttributesW(PCWSTR(w.as_ptr())) };
    let base = if cur == INVALID_FILE_ATTRIBUTES {
        FILE_ATTRIBUTE_ARCHIVE.0
    } else {
        cur & !FILE_ATTRIBUTE_NORMAL.0
    };
    let flags = ((base & !COPIED_ATTRS) | (attrs & COPIED_ATTRS) | FILE_ATTRIBUTE_ARCHIVE.0)
        & !FILE_ATTRIBUTE_DIRECTORY.0;
    unsafe { SetFileAttributesW(PCWSTR(w.as_ptr()), FILE_FLAGS_AND_ATTRIBUTES(flags)) }
        .map_err(|e| format!("Cannot set the attributes of {}: {}", short_path(dst), win_err(e)))
}

/// Give `dst` the attributes and last-write time of the source file: the same
/// set a tree copy keeps through `CopyFileExW` (D-077). Used by single-file
/// copies, merges into an existing folder, redo and large files in a tree.
fn apply_source_meta(meta: &SourceMeta, dst: &str) -> Result<(), String> {
    apply_file_meta(meta.attrs, meta.modified, dst)
}

/// Attributes and last-write time of an existing file, recorded on undo so
/// redo restores the copied file's metadata even when the source changed
/// (D-077).
fn capture_meta(path: &str) -> Option<(u32, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    let w = wide(path);
    let attrs = unsafe { GetFileAttributesW(PCWSTR(w.as_ptr())) };
    if attrs == INVALID_FILE_ATTRIBUTES {
        return None;
    }
    Some((attrs & KEPT_ATTRS, meta_ticks(meta.modified())))
}

/// Copy one file. `meta` overrides the source metadata (used by redo to
/// restore the metadata recorded when the copy was undone).
fn copy_file_any(task: &FileCopy, verify: bool, ctl: &OpControl, meta: Option<&SourceMeta>) -> Result<(), String> {
    if task.size > SMALL_MAX {
        copy_large_file(task, verify, ctl, &mut |_| {}, meta)
    } else {
        COPY_BUF.with(|b| {
            let mut buf = b.borrow_mut();
            let need = (task.size as usize).clamp(64 * 1024, 1024 * 1024);
            if buf.len() < need {
                buf.resize(need, 0);
            }
            copy_small_file(task, verify, &mut buf, meta)
        })
    }
}

fn copy_small_file(task: &FileCopy, verify: bool, buf: &mut [u8], meta: Option<&SourceMeta>) -> Result<(), String> {
    let r = copy_small_inner(task, verify, buf, meta);
    if r.is_err() {
        let _ = remove_any(&task.temp);
    }
    r
}

/// Rename an open file (`DELETE` access) to the full path `dest` in one step
/// (`FILE_RENAME_INFO`, replace allowed).
fn rename_handle_to(h: HANDLE, dest: &str) -> Result<(), String> {
    let units: Vec<u16> = dest.encode_utf16().collect();
    let name_bytes = units.len() * 2;
    // FILE_RENAME_INFO (64-bit): Flags/RootDirectory at 0/8, FileNameLength at
    // 16, FileName (UTF-16, not NUL terminated) at 20.
    let mut buf = vec![0u8; 20 + name_bytes + 2];
    buf[0..4].copy_from_slice(&1u32.to_le_bytes()); // ReplaceIfExists
    buf[16..20].copy_from_slice(&(name_bytes as u32).to_le_bytes());
    for (i, u) in units.iter().enumerate() {
        buf[20 + i * 2..22 + i * 2].copy_from_slice(&u.to_le_bytes());
    }
    unsafe {
        SetFileInformationByHandle(
            h,
            FileRenameInfo,
            buf.as_ptr() as *const std::ffi::c_void,
            buf.len() as u32,
        )
    }
    .map_err(|e| format!("Cannot rename {}: {}", short_path(dest), win_err(e)))
}

/// Copy the open file `src_h` into `dst_h` with `buf` until end of file.
fn stream_handles(src_h: HANDLE, dst_h: HANDLE, src_path: &str, dst_path: &str, buf: &mut [u8]) -> Result<(), String> {
    loop {
        let mut n = 0u32;
        if let Err(e) = unsafe { ReadFile(src_h, Some(&mut buf[..]), Some(&mut n), None) } {
            return Err(format!("Cannot read {}: {}", short_path(src_path), win_err(e)));
        }
        if n == 0 {
            break;
        }
        let mut off = 0usize;
        let total = n as usize;
        while off < total {
            let mut w = 0u32;
            if let Err(e) = unsafe { WriteFile(dst_h, Some(&buf[off..total]), Some(&mut w), None) } {
                return Err(format!("Cannot write {}: {}", short_path(dst_path), win_err(e)));
            }
            if w == 0 {
                return Err(format!("Cannot write {}: the disk returned zero bytes", short_path(dst_path)));
            }
            off += w as usize;
        }
    }
    Ok(())
}

fn copy_small_inner(task: &FileCopy, verify: bool, buf: &mut [u8], meta: Option<&SourceMeta>) -> Result<(), String> {
    let meta = match meta {
        Some(m) => *m,
        None => source_meta(&task.src)?,
    };
    let src = open_file(&task.src, GENERIC_READ.0, SHARE_ALL, OPEN_EXISTING, FILE_FLAG_SEQUENTIAL_SCAN.0)?;
    // DELETE access lets the finished temp file be renamed through this same
    // handle; closing it and calling MoveFileEx would cost a second open.
    let tmp = open_file(
        &task.temp,
        GENERIC_WRITE.0 | DELETE.0,
        SHARE_ALL,
        CREATE_ALWAYS,
        FILE_ATTRIBUTE_NORMAL.0,
    )?;
    stream_handles(src.0, tmp.0, &task.src, &task.temp, buf)?;
    drop(src);
    if verify && !files_equal(&task.src, &task.temp)? {
        return Err(format!("Verification failed: the copy of {} does not match the source", short_path(&task.src)));
    }
    // Set the copied attributes and last-write time on the temp file before
    // the rename (D-077): a failure then leaves no final file.
    apply_source_meta(&meta, &task.temp)?;
    match rename_handle_to(tmp.0, &task.dst) {
        Ok(()) => drop(tmp),
        Err(e) => {
            drop(tmp);
            move_replace(&task.temp, &task.dst).map_err(|_| e)?;
        }
    }
    Ok(())
}

/// Copy one small file straight to `task.temp` under its final file name (used
/// inside a folder tree, where the one folder rename makes it final) with one
/// `CopyFileEx` call: no user buffer and no separate open/read/write/close
/// round trips. D-076 measured 1450–1500 ms for 10,000 x 4 KB files on 5
/// workers, against 2365 ms for the read/write loop on 2 workers.
fn copy_small_direct(task: &FileCopy, verify: bool, ctl: &OpControl) -> Result<(), String> {
    if ctl.is_canceled() {
        return Err("canceled".into());
    }
    let a = wide(&task.src);
    let b = wide(&task.temp);
    // COPY_FILE_FAIL_IF_EXISTS: the temp folder is fresh, so the destination
    // never exists; this skips the replace check inside CopyFileEx.
    const COPY_FILE_FAIL_IF_EXISTS: u32 = 1;
    if let Err(e) = unsafe { CopyFileExW(PCWSTR(a.as_ptr()), PCWSTR(b.as_ptr()), None, None, None, COPY_FILE_FAIL_IF_EXISTS) } {
        let _ = remove_any(&task.temp);
        return Err(format!("Cannot copy {}: {}", short_path(&task.src), win_err(e)));
    }
    if ctl.is_canceled() {
        let _ = remove_any(&task.temp);
        return Err("canceled".into());
    }
    if verify && !files_equal(&task.src, &task.temp)? {
        return Err(format!("Verification failed: the copy of {} does not match the source", short_path(&task.src)));
    }
    Ok(())
}

/// Compare two files byte for byte (1 MiB read buffers).
fn files_equal(a: &str, b: &str) -> Result<bool, String> {
    let ma = std::fs::metadata(a).map_err(|e| format!("{}: {e}", short_path(a)))?;
    let mb = std::fs::metadata(b).map_err(|e| format!("{}: {e}", short_path(b)))?;
    if ma.len() != mb.len() {
        return Ok(false);
    }
    let mut fa = std::fs::File::open(a).map_err(|e| format!("{}: {e}", short_path(a)))?;
    let mut fb = std::fs::File::open(b).map_err(|e| format!("{}: {e}", short_path(b)))?;
    let mut ba = vec![0u8; VERIFY_BUF];
    let mut bb = vec![0u8; VERIFY_BUF];
    loop {
        let na = read_full(&mut fa, &mut ba).map_err(|e| format!("{}: {e}", short_path(a)))?;
        let nb = read_full(&mut fb, &mut bb).map_err(|e| format!("{}: {e}", short_path(b)))?;
        if na != nb {
            return Ok(false);
        }
        if na == 0 {
            return Ok(true);
        }
        if ba[..na] != bb[..nb] {
            return Ok(false);
        }
    }
}

fn read_full(f: &mut std::fs::File, buf: &mut [u8]) -> std::io::Result<usize> {
    use std::io::Read as _;
    let mut n = 0usize;
    while n < buf.len() {
        match f.read(&mut buf[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}

struct CopyProgressCtx<'a> {
    ctl: &'a OpControl,
    on_bytes: &'a mut dyn FnMut(u64),
    last: u64,
    canceled: bool,
}

/// Progress callback for `CopyFileEx`: reports new bytes, pauses while
/// `OpControl` is paused and cancels the copy when `OpControl` is canceled.
unsafe extern "system" fn copy_progress_cb(
    _total: i64,
    transferred: i64,
    _stream_size: i64,
    _stream_transferred: i64,
    _stream: u32,
    _reason: LPPROGRESS_ROUTINE_CALLBACK_REASON,
    _src: HANDLE,
    _dst: HANDLE,
    data: *const std::ffi::c_void,
) -> u32 {
    let ctx = &mut *(data as *mut CopyProgressCtx);
    while ctx.ctl.is_paused() && !ctx.ctl.is_canceled() {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    if ctx.ctl.is_canceled() {
        ctx.canceled = true;
        return 1; // PROGRESS_CANCEL
    }
    let now = if transferred > 0 { transferred as u64 } else { 0 };
    if now > ctx.last {
        let d = now - ctx.last;
        ctx.last = now;
        (ctx.on_bytes)(d);
    }
    0 // PROGRESS_CONTINUE
}

fn copy_large_file(
    task: &FileCopy,
    verify: bool,
    ctl: &OpControl,
    on_bytes: &mut dyn FnMut(u64),
    meta: Option<&SourceMeta>,
) -> Result<(), String> {
    let r = copy_large_inner(task, verify, ctl, on_bytes, meta);
    if r.is_err() {
        let _ = remove_any(&task.temp);
    }
    r
}

/// Large-file copy into the temp name: two-buffer pipeline (or `CopyFileEx`
/// when the drive throttles the pipeline), then a verify (when asked), one
/// rename to the final name, and the copied source attributes and last-write
/// time (D-077).
fn copy_large_inner(
    task: &FileCopy,
    verify: bool,
    ctl: &OpControl,
    on_bytes: &mut dyn FnMut(u64),
    meta: Option<&SourceMeta>,
) -> Result<(), String> {
    let meta = match meta {
        Some(m) => *m,
        None => source_meta(&task.src)?,
    };
    copy_large_stream(&task.src, &task.temp, ctl, on_bytes)?;
    if ctl.is_canceled() {
        return Err("canceled".into());
    }
    if verify && !files_equal(&task.src, &task.temp)? {
        return Err(format!("Verification failed: the copy of {} does not match the source", short_path(&task.src)));
    }
    // Set the copied attributes and last-write time on the temp file before
    // the rename (D-077): a failure then leaves no final file.
    apply_source_meta(&meta, &task.temp)?;
    move_replace(&task.temp, &task.dst)
}

/// Copy a large file into `dst` (a `.coredir-part` name): fast two-buffer
/// pipeline, or `CopyFileEx` when the pipeline is throttled.
fn copy_large_stream(src: &str, dst: &str, ctl: &OpControl, on_bytes: &mut dyn FnMut(u64)) -> Result<(), String> {
    match copy_large_pipe(src, dst, ctl, on_bytes) {
        Err(e) if e == "__slow__" => {
            let _ = std::fs::remove_file(dst);
            copy_large_ex(src, dst, ctl, on_bytes)
        }
        r => r,
    }
}

/// 4 KiB-aligned buffer of the large-file pipeline. Unbuffered writes need an
/// aligned address, offset and size.
struct AlignedBuf {
    ptr: *mut u8,
    len: usize,
}

// A buffer is only used by one thread at a time: it moves between the reader
// and the writer through the pipeline channels.
unsafe impl Send for AlignedBuf {}

impl AlignedBuf {
    fn new(len: usize) -> Option<Self> {
        let layout = std::alloc::Layout::from_size_align(len, 4096).ok()?;
        let ptr = unsafe { std::alloc::alloc(layout) };
        if ptr.is_null() {
            None
        } else {
            Some(Self { ptr, len })
        }
    }
    fn len(&self) -> usize {
        self.len
    }
    fn slice(&self, n: usize) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.ptr, n.min(self.len)) }
    }
    fn slice_mut(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.ptr, self.len) }
    }
}

impl Drop for AlignedBuf {
    fn drop(&mut self) {
        if let Ok(layout) = std::alloc::Layout::from_size_align(self.len, 4096) {
            unsafe { std::alloc::dealloc(self.ptr, layout) };
        }
    }
}

/// Write all of `buf` to `h` with `WriteFile`.
fn write_handle(h: HANDLE, buf: &[u8], dst_path: &str) -> Result<(), String> {
    let mut off = 0usize;
    while off < buf.len() {
        let mut w = 0u32;
        if let Err(e) = unsafe { WriteFile(h, Some(&buf[off..]), Some(&mut w), None) } {
            return Err(format!("Cannot write {}: {}", short_path(dst_path), win_err(e)));
        }
        if w == 0 {
            return Err(format!("Cannot write {}: the disk returned zero bytes", short_path(dst_path)));
        }
        off += w as usize;
    }
    Ok(())
}

/// Two-buffer pipeline: a reader thread reads `LARGE_BUF_BYTES` chunks into one
/// buffer while this thread writes the other one, so reads and writes overlap.
/// The destination is opened with `FILE_FLAG_NO_BUFFERING` and written in
/// 4 KiB-aligned pieces; a file tail that is not a multiple of 4 KiB is written
/// through a short buffered handle after the unbuffered handle is closed. If
/// the volume refuses the flag, the same pipeline writes buffered.
/// Returns `Err("__slow__")` when the drive throttles the copy.
fn copy_large_pipe(src: &str, dst: &str, ctl: &OpControl, on_bytes: &mut dyn FnMut(u64)) -> Result<(), String> {
    use std::io::Read as _;
    let (full_tx, full_rx) = std::sync::mpsc::channel::<(AlignedBuf, usize)>();
    let (free_tx, free_rx) = std::sync::mpsc::channel::<AlignedBuf>();
    for _ in 0..2 {
        match AlignedBuf::new(LARGE_BUF_BYTES) {
            Some(b) => {
                let _ = free_tx.send(b);
            }
            None => return Err("Cannot allocate the copy buffer".into()),
        }
    }
    let (out, unbuffered) = match open_file(
        dst,
        GENERIC_WRITE.0,
        SHARE_ALL,
        CREATE_ALWAYS,
        FILE_FLAG_NO_BUFFERING.0,
    ) {
        Ok(h) => (h, true),
        Err(e) => match open_file(dst, GENERIC_WRITE.0, SHARE_ALL, CREATE_ALWAYS, 0) {
            Ok(h) => (h, false),
            Err(_) => return Err(e),
        },
    };
    let start = Instant::now();
    let mut written: u64 = 0;
    let mut out_err: Option<String> = None;
    let mut slow = false;
    let mut canceled = false;
    let mut tail: Vec<u8> = Vec::new();
    let src_s = src.to_string();
    let dst_s = dst.to_string();
    std::thread::scope(|scope| {
        let reader = scope.spawn(move || -> Result<(), String> {
            let mut f = std::fs::File::open(&src_s).map_err(|e| format!("Cannot open {}: {e}", short_path(&src_s)))?;
            loop {
                let Ok(mut buf) = free_rx.recv() else { break };
                let len = buf.len();
                let mut n = 0usize;
                let mut eof = false;
                let dst_slice = buf.slice_mut();
                while n < len {
                    match f.read(&mut dst_slice[n..]) {
                        Ok(0) => {
                            eof = true;
                            break;
                        }
                        Ok(k) => n += k,
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(e) => return Err(format!("Cannot read {}: {e}", short_path(&src_s))),
                    }
                }
                // A full buffer is never EOF, so the writer can spot the last
                // chunk by its size (n < len).
                if full_tx.send((buf, n)).is_err() {
                    break;
                }
                if eof {
                    break;
                }
            }
            Ok(())
        });
        loop {
            let Ok((buf, n)) = full_rx.recv() else { break };
            while ctl.is_paused() && !ctl.is_canceled() {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            if ctl.is_canceled() {
                canceled = true;
                break;
            }
            let eof = n < buf.len();
            let mut werr = None;
            if n > 0 {
                let r = if unbuffered {
                    // Unbuffered writes need a 4 KiB-aligned size. Only the last
                    // chunk (a short read at EOF) can carry a tail; keep the tail
                    // for a buffered write after the unbuffered handle is closed.
                    let aligned = n & !4095;
                    if aligned < n && !eof {
                        Err(format!("Cannot copy {}: short unaligned read", short_path(src)))
                    } else {
                        match write_handle(out.0, buf.slice(aligned), &dst_s) {
                            Ok(()) => {
                                if aligned < n {
                                    tail.extend_from_slice(&buf.slice(n)[aligned..]);
                                }
                                Ok(())
                            }
                            Err(e) => Err(e),
                        }
                    }
                } else {
                    write_handle(out.0, buf.slice(n), &dst_s)
                };
                werr = r.err();
            }
            // The reader may already have exited after sending the last chunk;
            // that is fine while chunks are still queued here.
            let _ = free_tx.send(buf);
            if let Some(e) = werr {
                out_err = Some(e);
                break;
            }
            written += n as u64;
            if n > 0 {
                on_bytes(n as u64);
            }
            if eof {
                break;
            }
            if start.elapsed() >= LARGE_FAST_AFTER && written < LARGE_FAST_MIN {
                slow = true;
                break;
            }
        }
        drop(free_tx);
        drop(full_rx);
        match reader.join() {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                if out_err.is_none() {
                    out_err = Some(e);
                }
            }
            Err(_) => {
                if out_err.is_none() {
                    out_err = Some("Copy reader stopped unexpectedly".into());
                }
            }
        }
    });
    drop(out);
    if canceled || ctl.is_canceled() {
        return Err("canceled".into());
    }
    if let Some(e) = out_err {
        return Err(e);
    }
    if slow {
        return Err("__slow__".into());
    }
    if !tail.is_empty() {
        // The unbuffered handle is closed; append the not-aligned tail through
        // a normal buffered handle at the end of the file.
        let h = open_file(dst, GENERIC_WRITE.0, SHARE_ALL, OPEN_EXISTING, 0)?;
        let aligned_len = written - tail.len() as u64;
        unsafe { SetFilePointerEx(h.0, aligned_len as i64, None, FILE_BEGIN) }
            .map_err(|e| format!("Cannot write {}: {}", short_path(&dst_s), win_err(e)))?;
        write_handle(h.0, &tail, &dst_s)?;
    }
    Ok(())
}

/// One `CopyFileEx` call into `dst` (used for large files when the pipeline is
/// throttled).
fn copy_large_ex(src: &str, dst: &str, ctl: &OpControl, on_bytes: &mut dyn FnMut(u64)) -> Result<(), String> {
    let a = wide(src);
    let b = wide(dst);
    let ctx = CopyProgressCtx { ctl, on_bytes, last: 0, canceled: false };
    let res = unsafe {
        CopyFileExW(
            PCWSTR(a.as_ptr()),
            PCWSTR(b.as_ptr()),
            Some(copy_progress_cb),
            Some(&ctx as *const CopyProgressCtx as *const std::ffi::c_void),
            None,
            0,
        )
    };
    if let Err(e) = res {
        let code = win_code(&e);
        if ctx.canceled || ctl.is_canceled() || code == 1235 || code == 1223 {
            // ERROR_REQUEST_ABORTED / ERROR_CANCELLED
            return Err("canceled".into());
        }
        return Err(format!("Cannot copy {}: {}", short_path(src), win_err(e)));
    }
    if ctl.is_canceled() {
        return Err("canceled".into());
    }
    Ok(())
}

/// Copy one file of a folder tree straight to its temp path.
fn copy_file_direct(task: &FileCopy, verify: bool, ctl: &OpControl) -> Result<(), String> {
    if task.size > SMALL_MAX {
        let meta = source_meta(&task.src)?;
        copy_large_stream(&task.src, &task.temp, ctl, &mut |_| {})?;
        if ctl.is_canceled() {
            return Err("canceled".into());
        }
        if verify && !files_equal(&task.src, &task.temp)? {
            return Err(format!("Verification failed: the copy of {} does not match the source", short_path(&task.src)));
        }
        // The pipeline writes a normal-attribute file; keep the copied source
        // attributes and last-write time like the small-file `CopyFileEx` path.
        if let Err(e) = apply_source_meta(&meta, &task.temp) {
            let _ = remove_any(&task.temp);
            return Err(e);
        }
        Ok(())
    } else {
        copy_small_direct(task, verify, ctl)
    }
}

/// Copy the files of a folder tree into `tree.temp_root` on `TREE_WORKERS`
/// threads, then rename the finished folder to `tree.dst_root` in one step.
/// On a failure or cancel the temp folder is removed and no file of the tree
/// is counted as done.
fn run_tree_copy(
    tree: &TreeCopy,
    verify: bool,
    ctl: &OpControl,
    stats: &ParStats,
    files_total: u64,
    bytes_total: u64,
    progress: &dyn Fn(OpProgress),
) -> Result<(), String> {
    for d in &tree.dirs {
        if let Err(e) = std::fs::create_dir_all(d) {
            // Remove the part folder and every subfolder made so far.
            let _ = remove_any(&tree.temp_root);
            stats.failed.fetch_add(1, Ordering::Relaxed);
            stats.push_error(format!("Cannot create {}: {e}", short_path(d)));
            return Err("create folder failed".into());
        }
    }
    let n = tree.files.len();
    let done = AtomicU64::new(0);
    let bytes = AtomicU64::new(0);
    let failed = AtomicU64::new(0);
    let canceled = AtomicBool::new(false);
    let base_done = stats.done.load(Ordering::Relaxed);
    let base_bytes = stats.bytes.load(Ordering::Relaxed);
    if n > 0 {
        let next = AtomicUsize::new(0);
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        std::thread::scope(|scope| {
            for _ in 0..TREE_WORKERS.min(n) {
                let tx = tx.clone();
                let next = &next;
                let done = &done;
                let bytes = &bytes;
                let failed = &failed;
                let canceled = &canceled;
                scope.spawn(move || {
                    loop {
                        if ctl.is_canceled() {
                            canceled.store(true, Ordering::Relaxed);
                            break;
                        }
                        while ctl.is_paused() && !ctl.is_canceled() {
                            std::thread::sleep(std::time::Duration::from_millis(10));
                        }
                        if ctl.is_canceled() {
                            canceled.store(true, Ordering::Relaxed);
                            break;
                        }
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= n {
                            break;
                        }
                        let f = &tree.files[i];
                        stats.set_current(&f.src);
                        match copy_file_direct(f, verify, ctl) {
                            Ok(()) => {
                                done.fetch_add(1, Ordering::Relaxed);
                                bytes.fetch_add(f.size, Ordering::Relaxed);
                            }
                            Err(e) if e == "canceled" || ctl.is_canceled() => {
                                canceled.store(true, Ordering::Relaxed);
                                break;
                            }
                            Err(e) => {
                                failed.fetch_add(1, Ordering::Relaxed);
                                stats.push_error(format!("{}: {e}", short_path(&f.src)));
                            }
                        }
                    }
                    drop(tx);
                });
            }
            drop(tx);
            loop {
                match rx.recv_timeout(std::time::Duration::from_millis(30)) {
                    Ok(()) => {}
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => progress(OpProgress {
                        files_total,
                        files_done: base_done + done.load(Ordering::Relaxed),
                        bytes_total,
                        bytes_done: base_bytes + bytes.load(Ordering::Relaxed),
                        current: stats.current.lock().map(|g| g.clone()).unwrap_or_default(),
                    }),
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        });
    }
    let failed_n = failed.load(Ordering::Relaxed);
    let was_canceled = canceled.load(Ordering::Relaxed) || ctl.is_canceled();
    if failed_n > 0 || was_canceled {
        let _ = remove_any(&tree.temp_root);
        stats.failed.fetch_add(failed_n, Ordering::Relaxed);
        if was_canceled {
            stats.canceled.store(true, Ordering::Relaxed);
        }
        return Err(if was_canceled { "canceled".into() } else { "copy failed".into() });
    }
    // One rename makes the whole folder final. Before it succeeds, nothing in
    // the folder is visible under the final folder name.
    if let Err(e) = move_raw(&tree.temp_root, &tree.dst_root) {
        let _ = remove_any(&tree.temp_root);
        stats.failed.fetch_add(n as u64, Ordering::Relaxed);
        stats.push_error(format!("Cannot rename {}: {e}", short_path(&tree.temp_root)));
        return Err("rename failed".into());
    }
    stats.done.fetch_add(n as u64, Ordering::Relaxed);
    stats.bytes.fetch_add(bytes.load(Ordering::Relaxed), Ordering::Relaxed);
    Ok(())
}

/// First ancestor folder of `path` whose name ends with `PART_SUFFIX` (the
/// `.coredir-part` folder of a folder copy), if any.
fn part_root_of(path: &str) -> Option<String> {
    let mut cur = parent_of(path);
    loop {
        let n = file_name_of(&cur);
        if n.is_empty() {
            return None;
        }
        if n.ends_with(PART_SUFFIX) {
            return Some(cur);
        }
        cur = parent_of(&cur);
    }
}

fn copy_impl(
    sources: &[String],
    dest_dir: &str,
    opts: &OpOptions,
    ctl: &OpControl,
    progress: &dyn Fn(OpProgress),
    journal: Option<&Path>,
) -> OpOutcome {
    let t0 = Instant::now();
    let mut out = OpOutcome::default();
    let dest_dir = if dest_dir.is_empty() { "." } else { dest_dir };
    if let Err(e) = std::fs::create_dir_all(dest_dir) {
        out.error = Some(format!("Cannot create the destination folder: {e}"));
        out.ms = elapsed_ms(t0);
        return out;
    }
    let plan = plan_copy(sources, dest_dir, opts.conflict);
    for d in &plan.dirs {
        let _ = std::fs::create_dir_all(d);
    }
    out.files = (plan.files.len() + plan.trees.iter().map(|t| t.files.len()).sum::<usize>()) as u64 + plan.failed_expand;
    out.bytes = plan.bytes;
    out.skipped = plan.skipped;
    let mut jrec = None;
    if let Some(jd) = journal {
        if !plan.files.is_empty() || plan.trees.iter().any(|t| !t.files.is_empty()) {
            let entries: Vec<JEntry> = plan
                .files
                .iter()
                .chain(plan.trees.iter().flat_map(|t| t.files.iter()))
                .map(|f| JEntry { from: f.src.clone(), to: f.dst.clone(), extra: String::new(), temp: f.temp.clone(), ..JEntry::default() })
                .collect();
            match journal_begin(jd, Kind::Copy, entries) {
                Ok(r) => jrec = Some(r),
                Err(e) => {
                    out.error = Some(format!("Cannot write the undo journal: {e}"));
                    out.failed = out.files;
                    out.ms = elapsed_ms(t0);
                    return out;
                }
            }
        }
    }
    let stats = ParStats::new();
    let small: Vec<&FileCopy> = plan.files.iter().filter(|f| f.size <= SMALL_MAX).collect();
    run_parallel(small.len(), COPY_WORKERS, ctl, &stats, out.files, out.bytes, progress, |i, st| {
        let f = small[i];
        st.set_current(&f.src);
        match copy_file_any(f, opts.verify, ctl, None) {
            Ok(()) => {
                st.done.fetch_add(1, Ordering::Relaxed);
                st.bytes.fetch_add(f.size, Ordering::Relaxed);
            }
            Err(e) => {
                st.failed.fetch_add(1, Ordering::Relaxed);
                st.push_error(format!("{}: {e}", short_path(&f.src)));
            }
        }
    });
    // Large files: one CopyFileEx stream at a time.
    for f in plan.files.iter().filter(|f| f.size > SMALL_MAX) {
        if ctl.is_canceled() {
            stats.canceled.store(true, Ordering::Relaxed);
            break;
        }
        let base = stats.bytes.load(Ordering::Relaxed);
        let files_done_now = stats.done.load(Ordering::Relaxed);
        let mut copied = 0u64;
        let r = {
            let mut on_bytes = |n: u64| {
                copied += n;
                progress(OpProgress {
                    files_total: out.files,
                    files_done: files_done_now,
                    bytes_total: out.bytes,
                    bytes_done: base + copied,
                    current: f.src.clone(),
                });
            };
            copy_large_file(f, opts.verify, ctl, &mut on_bytes, None)
        };
        match r {
            Ok(()) => {
                stats.done.fetch_add(1, Ordering::Relaxed);
                stats.bytes.fetch_add(f.size, Ordering::Relaxed);
            }
            Err(e) if e == "canceled" => {
                stats.canceled.store(true, Ordering::Relaxed);
                break;
            }
            Err(e) => {
                stats.failed.fetch_add(1, Ordering::Relaxed);
                stats.push_error(format!("{}: {e}", short_path(&f.src)));
            }
        }
    }
    // Folders copied into a fresh destination name: files are written straight
    // into a `.coredir-part` folder, then one folder rename makes them final.
    for t in &plan.trees {
        if ctl.is_canceled() {
            stats.canceled.store(true, Ordering::Relaxed);
            break;
        }
        if let Err(e) = run_tree_copy(t, opts.verify, ctl, &stats, out.files, out.bytes, progress) {
            if e == "canceled" {
                break;
            }
        }
    }
    finish_parallel_outcome(&mut out, &stats, &plan, ctl, opts.verify);
    if let (Some(jd), Some(rec)) = (journal, jrec.as_mut()) {
        if let Err(e) = journal_set(jd, rec, JState::Done) {
            out.ok = false;
            if out.error.is_none() {
                out.error = Some(format!("Journal update failed: {e}"));
            }
        }
    }
    out.ms = elapsed_ms(t0);
    out
}

fn finish_parallel_outcome(out: &mut OpOutcome, stats: &ParStats, plan: &CopyPlan, ctl: &OpControl, verify: bool) {
    out.files_done = stats.done.load(Ordering::Relaxed);
    out.failed = stats.failed.load(Ordering::Relaxed) + plan.failed_expand;
    out.bytes_done = stats.bytes.load(Ordering::Relaxed);
    out.canceled = ctl.is_canceled() || stats.canceled.load(Ordering::Relaxed);
    out.error = if let Some(e) = stats.first_error() {
        Some(e)
    } else if let Some(e) = &plan.first_error {
        Some(e.clone())
    } else if out.canceled {
        Some("Canceled".into())
    } else {
        None
    };
    out.ok = out.failed == 0 && !out.canceled;
    out.verified = verify && out.ok && out.files_done > 0;
}

/// Copy files and folders into `dest_dir`. No journal record (use
/// [`copy_paths_journaled`] when the copy must be undoable).
pub fn copy_paths(
    sources: &[String],
    dest_dir: &str,
    opts: &OpOptions,
    ctl: &OpControl,
    progress: &dyn Fn(OpProgress),
) -> OpOutcome {
    copy_impl(sources, dest_dir, opts, ctl, progress, None)
}

/// Same as [`copy_paths`], but writes an undo record under `journal_dir` so
/// [`undo`] can remove the copied files again.
pub fn copy_paths_journaled(
    sources: &[String],
    dest_dir: &str,
    opts: &OpOptions,
    ctl: &OpControl,
    progress: &dyn Fn(OpProgress),
    journal_dir: &Path,
) -> OpOutcome {
    copy_impl(sources, dest_dir, opts, ctl, progress, Some(journal_dir))
}

// ---------------------------------------------------------------------------
// Move
// ---------------------------------------------------------------------------

fn move_impl(
    sources: &[String],
    dest_dir: &str,
    opts: &OpOptions,
    ctl: &OpControl,
    progress: &dyn Fn(OpProgress),
    journal: Option<&Path>,
) -> OpOutcome {
    let t0 = Instant::now();
    let mut out = OpOutcome::default();
    let dest_dir = if dest_dir.is_empty() { "." } else { dest_dir };
    if let Err(e) = std::fs::create_dir_all(dest_dir) {
        out.error = Some(format!("Cannot create the destination folder: {e}"));
        out.ms = elapsed_ms(t0);
        return out;
    }
    let mut items: Vec<(String, String, u64, bool)> = Vec::new();
    let mut pre_failed = 0u64;
    let mut first_err: Option<String> = None;
    let mut skipped = 0u64;
    for src in sources {
        let meta = match std::fs::symlink_metadata(src) {
            Ok(m) => m,
            Err(e) => {
                pre_failed += 1;
                if first_err.is_none() {
                    first_err = Some(format!("{}: {e}", short_path(src)));
                }
                continue;
            }
        };
        let name = file_name_of(src);
        let (dst, skip) = resolve_dest(dest_dir, &name, opts.conflict);
        if skip {
            skipped += 1;
            continue;
        }
        let size = if meta.is_dir() { 0 } else { meta.len() };
        items.push((src.clone(), dst, size, false));
    }
    out.files = items.len() as u64 + pre_failed;
    out.skipped = skipped;
    out.bytes = items.iter().map(|i| i.2).sum();
    let mut jrec = None;
    if let Some(jd) = journal {
        if !items.is_empty() {
            let entries: Vec<JEntry> = items
                .iter()
                .map(|it| JEntry { from: it.0.clone(), to: it.1.clone(), extra: String::new(), temp: String::new(), ..JEntry::default() })
                .collect();
            match journal_begin(jd, Kind::Move, entries) {
                Ok(r) => jrec = Some(r),
                Err(e) => {
                    out.error = Some(format!("Cannot write the undo journal: {e}"));
                    out.failed = out.files;
                    out.ms = elapsed_ms(t0);
                    return out;
                }
            }
        }
    }
    let mut bytes_done = 0u64;
    for (src, dst, size, _) in &items {
        if ctl.is_canceled() {
            out.canceled = true;
            break;
        }
        while ctl.is_paused() && !ctl.is_canceled() {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let r: Result<(), String> = if same_volume(src, dst) {
            let flags = if opts.conflict == ConflictPolicy::Replace { MOVEFILE_REPLACE_EXISTING.0 } else { 0 };
            let a = wide(src);
            let b = wide(dst);
            unsafe { MoveFileExW(PCWSTR(a.as_ptr()), PCWSTR(b.as_ptr()), MOVE_FILE_FLAGS(flags)) }
                .map_err(|e| format!("Cannot move {}: {}", short_path(src), win_err(e)))
        } else {
            // Cross volume: copy (temp + rename + verify) and delete the
            // source only after the copy is complete.
            let dest_parent = parent_of(dst);
            let dest_parent = if dest_parent.is_empty() { ".".to_string() } else { dest_parent };
            let o = copy_impl(&[src.clone()], &dest_parent, opts, ctl, &|_| {}, None);
            if o.ok && path_exists(dst) {
                remove_any(src)
            } else if o.canceled {
                Err("canceled".into())
            } else {
                Err(o.error.unwrap_or_else(|| format!("Cannot copy {}", short_path(src))))
            }
        };
        match r {
            Ok(()) => {
                out.files_done += 1;
                bytes_done += size;
                progress(OpProgress {
                    files_total: out.files,
                    files_done: out.files_done,
                    bytes_total: out.bytes,
                    bytes_done,
                    current: src.clone(),
                });
            }
            Err(e) if e == "canceled" => {
                out.canceled = true;
                break;
            }
            Err(e) => {
                out.failed += 1;
                if first_err.is_none() {
                    first_err = Some(e);
                }
            }
        }
    }
    out.failed += pre_failed;
    out.bytes_done = bytes_done;
    out.bytes = out.bytes.max(out.bytes_done);
    out.error = if let Some(e) = first_err {
        Some(e)
    } else if out.canceled {
        Some("Canceled".into())
    } else {
        None
    };
    out.ok = out.failed == 0 && !out.canceled;
    if let (Some(jd), Some(rec)) = (journal, jrec.as_mut()) {
        if let Err(e) = journal_set(jd, rec, JState::Done) {
            out.ok = false;
            if out.error.is_none() {
                out.error = Some(format!("Journal update failed: {e}"));
            }
        }
    }
    out.ms = elapsed_ms(t0);
    out
}

/// Move files and folders into `dest_dir` (rename on the same volume, copy +
/// delete across volumes). No journal record.
pub fn move_paths(
    sources: &[String],
    dest_dir: &str,
    opts: &OpOptions,
    ctl: &OpControl,
    progress: &dyn Fn(OpProgress),
) -> OpOutcome {
    move_impl(sources, dest_dir, opts, ctl, progress, None)
}

/// Same as [`move_paths`], with an undo record under `journal_dir`.
pub fn move_paths_journaled(
    sources: &[String],
    dest_dir: &str,
    opts: &OpOptions,
    ctl: &OpControl,
    progress: &dyn Fn(OpProgress),
    journal_dir: &Path,
) -> OpOutcome {
    move_impl(sources, dest_dir, opts, ctl, progress, Some(journal_dir))
}

// ---------------------------------------------------------------------------
// Recycle Bin delete
// ---------------------------------------------------------------------------

/// Move items to the Recycle Bin in one journaled batch (`$R` + `$I` pair per
/// item). Undo moves them back and removes the `$I` records.
///
/// The batch runs in chunks of `RECYCLE_BATCH` files: the `$R` moves of a
/// chunk run one at a time on this thread, then the `$I` records of that
/// chunk are written on `INFO_WORKERS` threads. Moves and `$I` writes must not
/// overlap: both change the same Recycle Bin folder, and NTFS gets much slower
/// when two threads do that at once (measured 0.56 ms/file with one thread,
/// 0.93 ms/file overlapped, 0.39 ms/file in chunks).
pub fn recycle_paths(
    paths: &[String],
    journal_dir: &Path,
    ctl: &OpControl,
    progress: &dyn Fn(OpProgress),
) -> OpOutcome {
    let t0 = Instant::now();
    let mut out = OpOutcome::default();
    let now = recycle::filetime_now();
    let mut entries: Vec<JEntry> = Vec::new();
    let mut sizes: Vec<u64> = Vec::new();
    let mut pre_errors: Vec<String> = Vec::new();
    // Per volume: the Recycle Bin folder and the names already in it (so new
    // tags are chosen without two stat calls per file).
    let mut dirs_by_root: HashMap<String, Result<(String, HashSet<String>), String>> = HashMap::new();
    // Per source folder: name -> (is_dir, size) from one directory read. A
    // stat call per file costs 38 us on the test PC; one directory read of a
    // 20,000-file folder costs about 10 ms.
    let mut parent_sizes: HashMap<String, HashMap<String, (bool, u64)>> = HashMap::new();
    let seed = (now as u32) ^ ((std::process::id().wrapping_mul(0x9E37_79B1)) & 0xFFFF_FFFF);
    let mut counter: u32 = 0;
    for p in paths {
        let parent = parent_of(p);
        let name = file_name_of(p);
        if !parent_sizes.contains_key(&parent) {
            let map = find_entries(&parent)
                .map(|v| {
                    v.into_iter()
                        .map(|(n, d, sz)| (n.to_lowercase(), (d, sz)))
                        .collect::<HashMap<_, _>>()
                })
                .unwrap_or_default();
            parent_sizes.insert(parent.clone(), map);
        }
        let size = match parent_sizes.get(&parent).and_then(|m| m.get(&name.to_lowercase())) {
            Some(&(_, sz)) => sz,
            None => match std::fs::symlink_metadata(p) {
                Ok(m) => m.len(),
                Err(e) => {
                    pre_errors.push(format!("{}: {e}", short_path(p)));
                    continue;
                }
            },
        };
        let root = fast_volume_root(p).unwrap_or_default();
        if !dirs_by_root.contains_key(&root) {
            let entry = recycle::recycle_dir(p).map(|d| {
                let names = find_entries(&d)
                    .map(|v| v.into_iter().map(|(n, _, _)| n.to_uppercase()).collect::<HashSet<_>>())
                    .unwrap_or_default();
                (d, names)
            });
            dirs_by_root.insert(root.clone(), entry);
        }
        let rdir = match dirs_by_root.get(&root) {
            Some(Ok((d, _))) => d.clone(),
            Some(Err(e)) => {
                pre_errors.push(e.clone());
                continue;
            }
            None => continue,
        };
        let ext = recycle::ext_with_dot(&name);
        let (r, i) = loop {
            counter = counter.wrapping_add(1);
            let tag = (seed.wrapping_add(counter.wrapping_mul(0x9E37_79B1)) ^ (counter << 7)) & 0xFF_FFFF;
            let (r, i) = recycle::pair_paths(&rdir, tag, &ext);
            let free = match dirs_by_root.get_mut(&root).and_then(|x| x.as_mut().ok()) {
                Some((_, names)) => {
                    let rn = file_name_of(&r).to_uppercase();
                    let iname = file_name_of(&i).to_uppercase();
                    if names.contains(&rn) || names.contains(&iname) {
                        false
                    } else {
                        names.insert(rn);
                        names.insert(iname);
                        true
                    }
                }
                None => true,
            };
            if free {
                break (r, i);
            }
        };
        entries.push(JEntry { from: p.clone(), to: r, extra: i, temp: String::new(), ..JEntry::default() });
        sizes.push(size);
    }
    out.files = entries.len() as u64 + pre_errors.len() as u64;
    out.bytes = sizes.iter().sum();
    out.failed = pre_errors.len() as u64;
    let mut jrec = None;
    if !entries.is_empty() {
        match journal_begin(journal_dir, Kind::Recycle, entries.clone()) {
            Ok(r) => jrec = Some(r),
            Err(e) => {
                out.error = Some(format!("Cannot write the undo journal: {e}"));
                out.failed = out.files;
                out.ms = elapsed_ms(t0);
                return out;
            }
        }
    }
    let stats = ParStats::new();
    let n = entries.len();
    let mut start = 0;
    while start < n {
        if ctl.is_canceled() {
            stats.canceled.store(true, Ordering::Relaxed);
            break;
        }
        while ctl.is_paused() && !ctl.is_canceled() {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        if ctl.is_canceled() {
            stats.canceled.store(true, Ordering::Relaxed);
            break;
        }
        let end = (start + RECYCLE_BATCH).min(n);
        let mut moved: Vec<usize> = Vec::with_capacity(end - start);
        for idx in start..end {
            if ctl.is_canceled() {
                break;
            }
            let e = &entries[idx];
            stats.set_current(&e.from);
            match move_raw(&e.from, &e.to) {
                Ok(()) => moved.push(idx),
                Err(msg) => {
                    stats.failed.fetch_add(1, Ordering::Relaxed);
                    stats.push_error(msg);
                }
            }
        }
        // Write the $I records of the files that moved in this chunk.
        if !moved.is_empty() {
            let next = AtomicUsize::new(0);
            let info_failed: Mutex<Vec<usize>> = Mutex::new(Vec::new());
            let entries_ref: &[JEntry] = &entries;
            let sizes_ref: &[u64] = &sizes;
            let stats_ref: &ParStats = &stats;
            std::thread::scope(|scope| {
                for _ in 0..INFO_WORKERS.min(moved.len()) {
                    let moved = &moved;
                    let next = &next;
                    let info_failed = &info_failed;
                    scope.spawn(move || loop {
                        let k = next.fetch_add(1, Ordering::Relaxed);
                        if k >= moved.len() {
                            break;
                        }
                        let idx = moved[k];
                        let e = &entries_ref[idx];
                        match recycle::write_info(&e.extra, &e.from, sizes_ref[idx], now) {
                            Ok(()) => {
                                stats_ref.done.fetch_add(1, Ordering::Relaxed);
                                stats_ref.bytes.fetch_add(sizes_ref[idx], Ordering::Relaxed);
                            }
                            Err(err) => {
                                if let Ok(mut g) = info_failed.lock() {
                                    g.push(idx);
                                }
                                stats_ref.failed.fetch_add(1, Ordering::Relaxed);
                                stats_ref.push_error(format!(
                                    "Cannot write the Recycle Bin record for {}: {err}",
                                    short_path(&e.from)
                                ));
                            }
                        }
                    });
                }
            });
            // Roll back moved files whose $I record could not be written.
            // A failed rollback leaves the file in the Recycle Bin without a
            // record; report it so the caller sees an incomplete operation.
            if let Ok(fails) = info_failed.into_inner() {
                for idx in fails {
                    let e = &entries[idx];
                    if let Err(rb) = move_raw(&e.to, &e.from) {
                        stats.push_error(format!(
                            "Cannot move {} back after a failed Recycle Bin record: {rb}",
                            short_path(&e.from)
                        ));
                    }
                }
            }
        }
        start = end;
        progress(stats.snapshot(out.files, out.bytes));
    }
    out.files_done = stats.done.load(Ordering::Relaxed);
    out.failed += stats.failed.load(Ordering::Relaxed);
    out.bytes_done = stats.bytes.load(Ordering::Relaxed);
    out.canceled = ctl.is_canceled() || stats.canceled.load(Ordering::Relaxed);
    out.error = if let Some(e) = pre_errors.into_iter().next() {
        Some(e)
    } else if let Some(e) = stats.first_error() {
        Some(e)
    } else if out.canceled {
        Some("Canceled".into())
    } else {
        None
    };
    out.ok = out.failed == 0 && !out.canceled;
    if let (Some(rec), Some(jd)) = (jrec.as_mut(), Some(journal_dir)) {
        if let Err(e) = journal_set(jd, rec, JState::Done) {
            out.ok = false;
            if out.error.is_none() {
                out.error = Some(format!("Journal update failed: {e}"));
            }
        }
    }
    out.ms = elapsed_ms(t0);
    out
}

// ---------------------------------------------------------------------------
// Rename
// ---------------------------------------------------------------------------

/// Rename one item inside its folder and journal it (`new_name` is a bare
/// name, no path separators). Returns the new full path.
pub fn rename_path(path: &str, new_name: &str, journal_dir: &Path) -> Result<String, String> {
    if new_name.is_empty() || new_name.contains('\\') || new_name.contains('/') || new_name == "." || new_name == ".." {
        return Err("The name is not valid.".into());
    }
    let parent = parent_of(path);
    let to = if parent.is_empty() { new_name.to_string() } else { join(&parent, new_name) };
    if to == path {
        return Ok(to);
    }
    if !path_exists(path) {
        return Err("The item no longer exists.".into());
    }
    if to.eq_ignore_ascii_case(path) {
        // Case-only rename: same file, no undo step needed on a case-insensitive volume.
        move_raw(path, &to)?;
        return Ok(to);
    }
    if path_exists(&to) {
        return Err("An item with that name already exists.".into());
    }
    let mut rec = journal_begin(
        journal_dir,
        Kind::Rename,
        vec![JEntry { from: path.to_string(), to: to.clone(), extra: String::new(), temp: String::new(), ..JEntry::default() }],
    )
    .map_err(|e| format!("Cannot write the undo journal: {e}"))?;
    if let Err(e) = move_raw(path, &to) {
        let _ = std::fs::remove_file(journal_dir.join(record_name(rec.id)));
        return Err(e);
    }
    // If this update fails the record stays "intent", which undo still handles.
    let _ = journal_set(journal_dir, &mut rec, JState::Done);
    Ok(to)
}

// ---------------------------------------------------------------------------
// Undo / redo
// ---------------------------------------------------------------------------

fn restore_moved(from: &str, to: &str) -> Result<(), String> {
    if !path_exists(from) {
        return if path_exists(to) {
            Ok(())
        } else {
            Err(format!("Missing item: {}", short_path(from)))
        };
    }
    if path_exists(to) {
        return Err(format!("Cannot restore {}: the original path is in use", short_path(to)));
    }
    if let Some(parent) = Path::new(to).parent() {
        let ps = parent.to_string_lossy();
        if !ps.is_empty() && !is_dir_path(&ps) {
            let _ = std::fs::create_dir_all(parent);
        }
    }
    if same_volume(from, to) {
        move_raw(from, to)
    } else {
        let dest_parent = parent_of(to);
        let dest_parent = if dest_parent.is_empty() { ".".to_string() } else { dest_parent };
        let o = copy_impl(&[from.to_string()], &dest_parent, &OpOptions::default(), &OpControl::new(), &|_| {}, None);
        if !o.ok || !path_exists(to) {
            return Err(o.error.unwrap_or_else(|| format!("Cannot copy {} back", short_path(from))));
        }
        remove_any(from)
    }
}

/// Move one recycled item back from `$R` to its original path. Ok when the
/// item is back (or was already restored).
fn undo_recycle_move(e: &JEntry) -> Result<(), String> {
    match move_raw(&e.to, &e.from) {
        Ok(()) => Ok(()),
        Err(err) => {
            if !path_exists(&e.to) {
                if path_exists(&e.from) {
                    Ok(())
                } else {
                    Err(format!("Missing item: {}", short_path(&e.to)))
                }
            } else if path_exists(&e.from) {
                Err(format!("Cannot restore {}: the original path is in use", short_path(&e.from)))
            } else {
                // The original folder may be gone (deleted after the recycle):
                // recreate it and try once more. No stat call on the normal path.
                if let Some(parent) = Path::new(&e.from).parent() {
                    let ps = parent.to_string_lossy();
                    if !ps.is_empty() && !is_dir_path(&ps) {
                        let _ = std::fs::create_dir_all(parent);
                        if move_raw(&e.to, &e.from).is_ok() {
                            return Ok(());
                        }
                    }
                }
                Err(err)
            }
        }
    }
}

fn remove_info_file(path: &str) -> Result<(), String> {
    if path.is_empty() {
        return Ok(());
    }
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!("Cannot delete the Recycle Bin record {}: {err}", short_path(path))),
    }
}

fn undo_recycle_one(e: &JEntry) -> Result<(), String> {
    undo_recycle_move(e)?;
    remove_info_file(&e.extra)
}

fn redo_recycle_one(e: &JEntry) -> Result<(), String> {
    if path_exists(&e.to) {
        return Err(format!("The Recycle Bin entry already exists: {}", short_path(&e.to)));
    }
    let meta = std::fs::metadata(&e.from).map_err(|_| format!("Missing item: {}", short_path(&e.from)))?;
    move_raw(&e.from, &e.to)?;
    if let Err(err) = recycle::write_info(&e.extra, &e.from, meta.len(), recycle::filetime_now()) {
        return match move_raw(&e.to, &e.from) {
            Ok(()) => Err(err),
            Err(rb) => Err(format!("{err}; cannot move the item back: {rb}")),
        };
    }
    Ok(())
}

/// Undo a Recycle Bin batch in chunks: move the chunk's `$R` files back on
/// this thread, then delete the `$I` records of the restored items on
/// `INFO_WORKERS` threads. No extra stat calls: the journal already knows
/// every pair.
fn undo_recycle_entries(
    entries: &[JEntry],
    ctl: &OpControl,
    progress: &dyn Fn(OpProgress),
    st: &ParStats,
    files_total: u64,
    bytes_total: u64,
) {
    let n = entries.len();
    let mut start = 0;
    while start < n {
        if ctl.is_canceled() {
            st.canceled.store(true, Ordering::Relaxed);
            break;
        }
        while ctl.is_paused() && !ctl.is_canceled() {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        if ctl.is_canceled() {
            st.canceled.store(true, Ordering::Relaxed);
            break;
        }
        let end = (start + RECYCLE_BATCH).min(n);
        let mut restored: Vec<usize> = Vec::with_capacity(end - start);
        for idx in start..end {
            if ctl.is_canceled() {
                break;
            }
            let e = &entries[idx];
            st.set_current(&e.to);
            match undo_recycle_move(e) {
                Ok(()) => restored.push(idx),
                Err(msg) => {
                    st.failed.fetch_add(1, Ordering::Relaxed);
                    st.push_error(msg);
                }
            }
        }
        if !restored.is_empty() {
            let next = AtomicUsize::new(0);
            std::thread::scope(|scope| {
                for _ in 0..INFO_WORKERS.min(restored.len()) {
                    let restored = &restored;
                    let next = &next;
                    scope.spawn(move || loop {
                        let k = next.fetch_add(1, Ordering::Relaxed);
                        if k >= restored.len() {
                            break;
                        }
                        let e = &entries[restored[k]];
                        // A leftover $I blocks a later redo of this entry; count
                        // the item as failed so the record stays undoable and a
                        // retry can remove the record.
                        if let Err(err) = remove_info_file(&e.extra) {
                            st.failed.fetch_add(1, Ordering::Relaxed);
                            st.push_error(err);
                            continue;
                        }
                        st.done.fetch_add(1, Ordering::Relaxed);
                    });
                }
            });
        }
        start = end;
        progress(st.snapshot(files_total, bytes_total));
    }
}

fn redo_recycle_entries(
    entries: &[JEntry],
    ctl: &OpControl,
    progress: &dyn Fn(OpProgress),
    st: &ParStats,
    files_total: u64,
    bytes_total: u64,
) {
    for (k, e) in entries.iter().enumerate() {
        if ctl.is_canceled() {
            st.canceled.store(true, Ordering::Relaxed);
            break;
        }
        while ctl.is_paused() && !ctl.is_canceled() {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        if ctl.is_canceled() {
            st.canceled.store(true, Ordering::Relaxed);
            break;
        }
        st.set_current(&e.from);
        match redo_recycle_one(e) {
            Ok(()) => {
                st.done.fetch_add(1, Ordering::Relaxed);
            }
            Err(msg) => {
                st.failed.fetch_add(1, Ordering::Relaxed);
                st.push_error(msg);
            }
        }
        if k % 256 == 255 {
            progress(st.snapshot(files_total, bytes_total));
        }
    }
}

fn apply_undo_entry(kind: Kind, e: &JEntry) -> Result<(), String> {
    match kind {
        Kind::Copy => {
            if path_exists(&e.to) {
                remove_any(&e.to)?;
            }
            let temp = if e.temp.is_empty() { format!("{}{PART_SUFFIX}", e.to) } else { e.temp.clone() };
            if path_exists(&temp) {
                let _ = remove_any(&temp);
            }
            Ok(())
        }
        Kind::Move => restore_moved(&e.to, &e.from),
        Kind::Recycle => undo_recycle_one(e),
        Kind::Rename => {
            if path_exists(&e.to) {
                if path_exists(&e.from) {
                    return Err(format!("Cannot restore {}: the original name is in use", short_path(&e.from)));
                }
                move_raw(&e.to, &e.from)
            } else if path_exists(&e.from) {
                Ok(())
            } else {
                Err(format!("Missing item: {}", short_path(&e.to)))
            }
        }
    }
}

fn apply_redo_entry(kind: Kind, e: &JEntry, ctl: &OpControl) -> Result<(), String> {
    match kind {
        Kind::Copy => {
            if path_exists(&e.to) {
                remove_any(&e.to)?;
            }
            // Folder copies redo file by file (their folder temp name is gone),
            // so make sure the parent folder exists again.
            if let Some(parent) = Path::new(&e.to).parent() {
                let ps = parent.to_string_lossy().into_owned();
                if !ps.is_empty() && !is_dir_path(&ps) {
                    let _ = std::fs::create_dir_all(parent);
                }
            }
            let temp = format!("{}{PART_SUFFIX}", e.to);
            let size = std::fs::metadata(&e.from).map(|m| m.len()).unwrap_or(0);
            let task = FileCopy { src: e.from.clone(), dst: e.to.clone(), temp, size };
            // Restore the metadata recorded when the copy was undone, so redo
            // agrees with the first copy even when the source changed (D-077).
            let meta = if e.attrs != 0 || e.modified != 0 {
                Some(SourceMeta { attrs: e.attrs & COPIED_ATTRS, modified: e.modified })
            } else {
                None
            };
            copy_file_any(&task, false, ctl, meta.as_ref())
        }
        Kind::Rename => move_raw(&e.from, &e.to),
        Kind::Move => {
            if path_exists(&e.to) {
                return Err(format!("The destination already exists: {}", short_path(&e.to)));
            }
            if let Some(parent) = Path::new(&e.to).parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if same_volume(&e.from, &e.to) {
                move_raw(&e.from, &e.to)
            } else {
                let dest_parent = parent_of(&e.to);
                let dest_parent = if dest_parent.is_empty() { ".".to_string() } else { dest_parent };
                let o = copy_impl(&[e.from.clone()], &dest_parent, &OpOptions::default(), ctl, &|_| {}, None);
                if !o.ok || !path_exists(&e.to) {
                    return Err(o.error.unwrap_or_else(|| format!("Cannot copy {}", short_path(&e.from))));
                }
                remove_any(&e.from)
            }
        }
        Kind::Recycle => redo_recycle_one(e),
    }
}

fn history_impl(journal_dir: &Path, ctl: &OpControl, progress: &dyn Fn(OpProgress), redo: bool) -> OpOutcome {
    let t0 = Instant::now();
    let mut out = OpOutcome::default();
    let ops = list_ops(journal_dir);
    let pick = if redo {
        ops.iter().filter(|r| r.state == JState::Undone).min_by_key(|r| r.id).cloned()
    } else {
        ops.iter().filter(|r| r.state != JState::Undone).max_by_key(|r| r.id).cloned()
    };
    let Some(mut rec) = pick else {
        out.error = Some(if redo { "Nothing to redo".into() } else { "Nothing to undo".into() });
        out.ms = elapsed_ms(t0);
        return out;
    };
    let n = rec.entries.len();
    out.files = n as u64;
    if rec.kind == Kind::Copy {
        // Only copy undo needs the sizes; stat calls per entry are skipped for
        // the other kinds (undo of a 20,000-file delete has no time for them).
        out.bytes = rec
            .entries
            .iter()
            .map(|e| {
                let p = if redo { &e.from } else { &e.to };
                std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)
            })
            .sum();
    }
    let stats = ParStats::new();
    let kind = rec.kind;
    // Metadata of the copied files captured during undo, so redo restores it.
    let captured: Mutex<Vec<(usize, u32, u64)>> = Mutex::new(Vec::new());
    {
        let entries: &[JEntry] = &rec.entries;
        if kind == Kind::Recycle {
            if redo {
                redo_recycle_entries(entries, ctl, progress, &stats, out.files, out.bytes);
            } else {
                undo_recycle_entries(entries, ctl, progress, &stats, out.files, out.bytes);
            }
        } else {
            run_parallel(n, RENAME_WORKERS, ctl, &stats, out.files, out.bytes, progress, |i, st| {
                let e = &entries[i];
                st.set_current(if redo { &e.from } else { &e.to });
                let r = if redo {
                    apply_redo_entry(kind, e, ctl)
                } else {
                    if kind == Kind::Copy {
                        if let Some((attrs, modified)) = capture_meta(&e.to) {
                            if let Ok(mut g) = captured.lock() {
                                g.push((i, attrs, modified));
                            }
                        }
                    }
                    apply_undo_entry(kind, e)
                };
                match r {
                    Ok(()) => {
                        if kind == Kind::Copy {
                            let sz = std::fs::metadata(if redo { &e.to } else { &e.from }).map(|m| m.len()).unwrap_or(0);
                            st.bytes.fetch_add(sz, Ordering::Relaxed);
                        }
                        st.done.fetch_add(1, Ordering::Relaxed);
                    }
                    Err(msg) => {
                        st.failed.fetch_add(1, Ordering::Relaxed);
                        st.push_error(msg);
                    }
                }
            });
        }
    }
    if kind == Kind::Copy && !redo {
        if let Ok(g) = captured.lock() {
            for &(idx, attrs, modified) in g.iter() {
                let e = &mut rec.entries[idx];
                e.attrs = attrs;
                e.modified = modified;
            }
        }
    }
    // Undo of a folder copy: a kill leaves temp files inside the folder's
    // `.coredir-part` folder (removed one by one above); remove that folder
    // too, including empty subfolders.
    if kind == Kind::Copy && !redo {
        let mut roots: HashSet<String> = HashSet::new();
        for e in &rec.entries {
            let temp = if e.temp.is_empty() { format!("{}{PART_SUFFIX}", e.to) } else { e.temp.clone() };
            if let Some(root) = part_root_of(&temp) {
                roots.insert(root);
            }
        }
        for root in roots {
            if is_dir_path(&root) {
                let _ = remove_any(&root);
            }
        }
    }
    out.files_done = stats.done.load(Ordering::Relaxed);
    out.failed = stats.failed.load(Ordering::Relaxed);
    out.bytes_done = stats.bytes.load(Ordering::Relaxed);
    out.canceled = ctl.is_canceled() || stats.canceled.load(Ordering::Relaxed);
    out.error = if let Some(e) = stats.first_error() {
        Some(e)
    } else if out.canceled {
        Some("Canceled".into())
    } else {
        None
    };
    out.ok = out.failed == 0 && !out.canceled;
    if out.ok {
        let new_state = if redo { JState::Done } else { JState::Undone };
        if let Err(e) = journal_set(journal_dir, &mut rec, new_state) {
            out.ok = false;
            out.error = Some(format!("Journal update failed: {e}"));
        }
    }
    out.ms = elapsed_ms(t0);
    out
}

/// Undo the newest undoable journal operation (Done, or Intent left by a
/// crash). Missing items are skipped; returns ok only when every entry was
/// restored.
pub fn undo(journal_dir: &Path, ctl: &OpControl, progress: &dyn Fn(OpProgress)) -> OpOutcome {
    history_impl(journal_dir, ctl, progress, false)
}

/// Re-apply the newest undone journal operation.
pub fn redo(journal_dir: &Path, ctl: &OpControl, progress: &dyn Fn(OpProgress)) -> OpOutcome {
    history_impl(journal_dir, ctl, progress, true)
}

/// (undoable operations, redoable operations) currently in the journal.
pub fn journal_status(journal_dir: &Path) -> (usize, usize) {
    let ops = list_ops(journal_dir);
    let redoable = ops.iter().filter(|r| r.state == JState::Undone).count();
    let undoable = ops.len() - redoable;
    (undoable, redoable)
}

// ---------------------------------------------------------------------------
// Journal
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Copy,
    Move,
    Recycle,
    Rename,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Kind::Copy => "copy",
            Kind::Move => "move",
            Kind::Recycle => "recycle",
            Kind::Rename => "rename",
        }
    }
    fn parse(s: &str) -> Option<Kind> {
        match s {
            "copy" => Some(Kind::Copy),
            "move" => Some(Kind::Move),
            "recycle" => Some(Kind::Recycle),
            "rename" => Some(Kind::Rename),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum JState {
    Intent,
    Done,
    Undone,
}

impl JState {
    fn as_str(self) -> &'static str {
        match self {
            JState::Intent => "intent",
            JState::Done => "done",
            JState::Undone => "undone",
        }
    }
    fn parse(s: &str) -> Option<JState> {
        match s {
            "intent" => Some(JState::Intent),
            "done" => Some(JState::Done),
            "undone" => Some(JState::Undone),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default)]
struct JEntry {
    from: String,
    to: String,
    /// Recycle Bin `$I` record path (Recycle only).
    extra: String,
    /// Temp file path (Copy only).
    temp: String,
    /// Copy only, recorded on undo: the copied attributes and last-write time
    /// (FILETIME ticks, 0 = not recorded) of the copied file, restored by redo
    /// (D-077).
    attrs: u32,
    modified: u64,
}

#[derive(Clone, Debug)]
struct JRecord {
    id: u64,
    kind: Kind,
    state: JState,
    time_ms: u64,
    entries: Vec<JEntry>,
}

const RECORD_HEADER: &str = "coredir-journal 1";

fn record_name(id: u64) -> String {
    format!("op-{id:010}.txt")
}

fn enc(s: &str) -> String {
    if s.is_empty() {
        return "-".to_string();
    }
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let bytes = s.as_bytes();
    let mut o = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        o.push(HEX[(b >> 4) as usize] as char);
        o.push(HEX[(b & 15) as usize] as char);
    }
    o
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn dec(t: &str) -> Option<String> {
    if t == "-" {
        return Some(String::new());
    }
    let bytes = t.as_bytes();
    if bytes.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    let mut i = 0;
    while i < bytes.len() {
        let hi = hex_val(bytes[i])?;
        let lo = hex_val(bytes[i + 1])?;
        out.push((hi << 4) | lo);
        i += 2;
    }
    String::from_utf8(out).ok()
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Write one record atomically: temp file, sync, rename over the record file.
fn write_record(dir: &Path, rec: &JRecord) -> Result<(), String> {
    use std::io::Write as _;
    let mut s = String::with_capacity(128 + rec.entries.len() * 160);
    s.push_str(RECORD_HEADER);
    s.push('\n');
    let _ = writeln!(s, "id {}", rec.id);
    let _ = writeln!(s, "kind {}", rec.kind.as_str());
    let _ = writeln!(s, "state {}", rec.state.as_str());
    let _ = writeln!(s, "time {}", rec.time_ms);
    let _ = writeln!(s, "entries {}", rec.entries.len());
    for e in &rec.entries {
        let _ = writeln!(
            s,
            "E {} {} {} {} {:x} {:x}",
            enc(&e.from),
            enc(&e.to),
            enc(&e.extra),
            enc(&e.temp),
            e.attrs,
            e.modified
        );
    }
    let tmp = dir.join(format!("op-{:010}.tmp", rec.id));
    let fin = dir.join(record_name(rec.id));
    {
        let mut f = std::fs::File::create(&tmp).map_err(|e| format!("{tmp:?}: {e}"))?;
        f.write_all(s.as_bytes()).map_err(|e| format!("{tmp:?}: {e}"))?;
        f.sync_data().map_err(|e| format!("{tmp:?}: {e}"))?;
    }
    if let Err(e) = std::fs::rename(&tmp, &fin) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("{fin:?}: {e}"));
    }
    Ok(())
}

fn parse_record(text: &str) -> Option<JRecord> {
    let mut lines = text.lines();
    if lines.next()?.trim() != RECORD_HEADER {
        return None;
    }
    let mut id = None;
    let mut kind = None;
    let mut state = None;
    let mut time_ms = 0u64;
    let mut count: Option<usize> = None;
    let mut entries = Vec::new();
    for line in lines {
        let mut it = line.split_whitespace();
        match it.next()? {
            "id" => id = Some(it.next()?.parse::<u64>().ok()?),
            "kind" => kind = Some(Kind::parse(it.next()?)?),
            "state" => state = Some(JState::parse(it.next()?)?),
            "time" => time_ms = it.next()?.parse::<u64>().ok()?,
            "entries" => count = Some(it.next()?.parse::<usize>().ok()?),
            "E" => {
                let from = dec(it.next()?)?;
                let to = dec(it.next()?)?;
                let extra = dec(it.next()?)?;
                let temp = dec(it.next()?)?;
                // Optional fields: old records end after the temp path.
                let num = |v: Option<&str>| v.and_then(|x| u64::from_str_radix(x, 16).ok()).unwrap_or(0);
                let attrs = num(it.next()) as u32;
                let modified = num(it.next());
                entries.push(JEntry { from, to, extra, temp, attrs, modified });
            }
            _ => {}
        }
    }
    if count? != entries.len() {
        return None;
    }
    Some(JRecord { id: id?, kind: kind?, state: state?, time_ms, entries })
}

fn list_ops(dir: &Path) -> Vec<JRecord> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else { return out };
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("op-") || !name.ends_with(".txt") {
            continue;
        }
        if let Ok(text) = std::fs::read_to_string(entry.path()) {
            if let Some(rec) = parse_record(&text) {
                out.push(rec);
            }
        }
    }
    out.sort_by_key(|r| r.id);
    out
}

/// Start a journal operation: drop the redo stack, write the intent record
/// (synced) and return it. Call this before touching any file.
fn journal_begin(dir: &Path, kind: Kind, entries: Vec<JEntry>) -> Result<JRecord, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{dir:?}: {e}"))?;
    let ops = list_ops(dir);
    for r in ops.iter().filter(|r| r.state == JState::Undone) {
        let _ = std::fs::remove_file(dir.join(record_name(r.id)));
    }
    let next = ops.iter().map(|r| r.id).max().unwrap_or(0) + 1;
    let rec = JRecord { id: next, kind, state: JState::Intent, time_ms: now_ms(), entries };
    write_record(dir, &rec)?;
    Ok(rec)
}

fn journal_set(dir: &Path, rec: &mut JRecord, state: JState) -> Result<(), String> {
    let old = rec.state;
    rec.state = state;
    match write_record(dir, rec) {
        Ok(()) => Ok(()),
        Err(e) => {
            rec.state = old;
            Err(e)
        }
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn uniq(tag: &str) -> PathBuf {
        let n = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let p = std::env::temp_dir().join(format!("coredir-ops-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn s(p: &Path) -> String {
        p.to_string_lossy().into_owned()
    }

    fn write_file(path: &Path, data: &[u8]) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, data).unwrap();
    }

    fn noop(_: OpProgress) {}

    fn parts_in(dir: &Path) -> usize {
        let mut n = 0;
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.ends_with(PART_SUFFIX) {
                    n += 1;
                } else if e.path().is_dir() {
                    n += parts_in(&e.path());
                }
            }
        }
        n
    }

    const T0: u64 = 132_223_104_000_000_000; // 2020-01-01 00:00:00 UTC, in FILETIME ticks
    const T1: u64 = T0 + 10_000_000; // last access: +1 s
    const T2: u64 = T0 + 20_000_000; // last write: +2 s

    fn ft(ticks: u64) -> FILETIME {
        FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 }
    }

    /// Give a file known times (creation / access / write) and the read-only,
    /// hidden and system attributes, like a file that must keep its metadata
    /// across copies.
    fn set_known_meta(path: &Path) {
        let h = open_file(&s(path), FILE_WRITE_ATTRIBUTES.0, SHARE_ALL, OPEN_EXISTING, 0).unwrap();
        let (c, a, m) = (ft(T0), ft(T1), ft(T2));
        unsafe { SetFileTime(h.0, Some(&c), Some(&a), Some(&m)) }.unwrap();
        drop(h);
        let w = wide(&s(path));
        let attrs = FILE_ATTRIBUTE_READONLY.0 | FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0;
        unsafe { SetFileAttributesW(PCWSTR(w.as_ptr()), FILE_FLAGS_AND_ATTRIBUTES(attrs)) }.unwrap();
    }

    /// (attributes in `KEPT_ATTRS`, creation, last access, last write) of a file.
    fn file_meta(path: &Path) -> (u32, u64, u64, u64) {
        let w = wide(&s(path));
        let attrs = unsafe { GetFileAttributesW(PCWSTR(w.as_ptr())) };
        let meta = std::fs::metadata(path).unwrap();
        let ticks = |t: std::time::SystemTime| -> u64 {
            let d = t.duration_since(std::time::UNIX_EPOCH).unwrap();
            d.as_secs() * 10_000_000 + d.subsec_nanos() as u64 / 100 + 116_444_736_000_000_000
        };
        (
            attrs & KEPT_ATTRS,
            ticks(meta.created().unwrap()),
            ticks(meta.accessed().unwrap()),
            ticks(meta.modified().unwrap()),
        )
    }

    /// A copy keeps the read-only, hidden, system and archive attribute and the
    /// source last-write time; creation and last access are the copy time, as
    /// they are for a tree copy through `CopyFileExW` (D-077).
    fn check_copy_meta(path: &Path, label: &str) {
        let (attrs, created, accessed, modified) = file_meta(path);
        let want_attrs = FILE_ATTRIBUTE_READONLY.0
            | FILE_ATTRIBUTE_HIDDEN.0
            | FILE_ATTRIBUTE_SYSTEM.0
            | FILE_ATTRIBUTE_ARCHIVE.0;
        assert_eq!(attrs, want_attrs, "{label}: attributes");
        assert_eq!(modified, T2, "{label}: last-write time");
        assert!(
            created > T2 && accessed > T2,
            "{label}: creation and last access should be the copy time, got {created} {accessed}"
        );
        assert!(std::fs::metadata(path).unwrap().permissions().readonly(), "{label}: read-only");
    }

    #[test]
    fn read_only_copy_undo_redo_keeps_attributes_and_times() {
        let root = uniq("rometa");
        let journal = root.join("journal");
        let src_dir = root.join("src");
        let src = src_dir.join("ro.txt");
        write_file(&src, b"read-only data");
        set_known_meta(&src);
        assert_eq!(file_meta(&src), (0x7, T0, T1, T2));
        let ctl = OpControl::new();
        let opts = OpOptions::default();

        // 1. Single-file copy, then undo and redo.
        let single = root.join("single");
        let out = copy_paths_journaled(&[s(&src)], &s(&single), &opts, &ctl, &noop, &journal);
        assert!(out.ok, "{:?}", out.error);
        let dst = single.join("ro.txt");
        check_copy_meta(&dst, "single-file copy");
        // Change the source after the copy: redo must restore the metadata of
        // the first copy (recorded at undo), not the new source values.
        {
            let h = open_file(&s(&src), FILE_WRITE_ATTRIBUTES.0, SHARE_ALL, OPEN_EXISTING, 0).unwrap();
            let (c, a, m) = (ft(T0), ft(T1), ft(T0 + 90_000_000));
            unsafe { SetFileTime(h.0, Some(&c), Some(&a), Some(&m)) }.unwrap();
            drop(h);
            let w = wide(&s(&src));
            unsafe { SetFileAttributesW(PCWSTR(w.as_ptr()), FILE_FLAGS_AND_ATTRIBUTES(FILE_ATTRIBUTE_NORMAL.0)) }
                .unwrap();
        }
        assert_eq!(file_meta(&src), (0, T0, T1, T0 + 90_000_000));
        let out = undo(&journal, &ctl, &noop);
        assert!(out.ok, "single undo: {:?}", out.error);
        assert!(!dst.exists(), "undo must remove the read-only copy");
        let out = redo(&journal, &ctl, &noop);
        assert!(out.ok, "single redo: {:?}", out.error);
        check_copy_meta(&dst, "single-file redo");

        // 2. Folder merged into an existing folder (per-file temp + rename).
        // Reset the source metadata: a copy read updates the source's last
        // access time (last-access updates are enabled on this PC).
        set_known_meta(&src);
        let merge = root.join("merge");
        std::fs::create_dir_all(merge.join("src")).unwrap();
        let out = copy_paths_journaled(&[s(&src_dir)], &s(&merge), &opts, &ctl, &noop, &journal);
        assert!(out.ok, "{:?}", out.error);
        let dst = merge.join("src/ro.txt");
        check_copy_meta(&dst, "merge copy");
        let out = undo(&journal, &ctl, &noop);
        assert!(out.ok, "merge undo: {:?}", out.error);
        assert!(!dst.exists(), "undo must remove the read-only merged file");
        let out = redo(&journal, &ctl, &noop);
        assert!(out.ok, "merge redo: {:?}", out.error);
        check_copy_meta(&dst, "merge redo");

        // 3. Folder copied into a fresh name (tree path, `CopyFileEx`).
        set_known_meta(&src);
        let tree = root.join("tree");
        let out = copy_paths_journaled(&[s(&src_dir)], &s(&tree), &opts, &ctl, &noop, &journal);
        assert!(out.ok, "{:?}", out.error);
        let dst = tree.join("src/ro.txt");
        check_copy_meta(&dst, "tree copy");
        let out = undo(&journal, &ctl, &noop);
        assert!(out.ok, "tree undo: {:?}", out.error);
        assert!(!dst.exists(), "undo must remove the read-only tree copy");
        let out = redo(&journal, &ctl, &noop);
        assert!(out.ok, "tree redo: {:?}", out.error);
        check_copy_meta(&dst, "tree redo");

        assert_eq!(parts_in(&single) + parts_in(&merge) + parts_in(&tree), 0);
        let _ = remove_any(&s(&root));
    }

    #[test]
    fn copy_small_files_verify_and_temp_cleanup() {
        let root = uniq("copy");
        let src = root.join("src");
        let dst = root.join("dst");
        std::fs::create_dir_all(&src).unwrap();
        let mut expect = Vec::new();
        for i in 0..200 {
            let data: Vec<u8> = (0..(i * 37) % 5000).map(|k| ((k + i * 13) % 251) as u8).collect();
            write_file(&src.join(format!("f{i:03}.bin")), &data);
            expect.push((format!("f{i:03}.bin"), data));
        }
        std::fs::create_dir_all(src.join("sub/deep")).unwrap();
        write_file(&src.join("sub/deep/note.txt"), b"deep file");

        let ctl = OpControl::new();
        let opts = OpOptions { verify: true, conflict: ConflictPolicy::Replace };
        let out = copy_paths(&[s(&src)], &s(&dst), &opts, &ctl, &noop);
        assert!(out.ok, "{:?}", out.error);
        assert_eq!(out.files_done, 201);
        assert_eq!(out.failed, 0);
        assert!(out.verified);
        assert!(!out.ms.is_nan());
        let target = dst.join("src");
        for (name, data) in &expect {
            assert_eq!(&std::fs::read(target.join(name)).unwrap(), data, "{name}");
        }
        assert_eq!(std::fs::read(target.join("sub/deep/note.txt")).unwrap(), b"deep file");
        assert_eq!(parts_in(&dst), 0);

        // Verify catches a mismatch between two files.
        let a = target.join("f001.bin");
        let b = root.join("other.bin");
        std::fs::write(&b, b"different").unwrap();
        assert_eq!(files_equal(&s(&a), &s(&b)).unwrap(), false);
        assert_eq!(files_equal(&s(&a), &s(&a)).unwrap(), true);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn tree_copy_uses_part_folder_and_undo_redo() {
        let root = uniq("tree");
        let src = root.join("src");
        let dst = root.join("dst");
        let journal = root.join("journal");
        write_file(&src.join("a.txt"), b"alpha");
        write_file(&src.join("sub/b.txt"), b"beta");
        write_file(&src.join("sub/deep/c.bin"), &vec![9u8; 70_000]);
        std::fs::create_dir_all(src.join("empty")).unwrap();
        let ctl = OpControl::new();
        let opts = OpOptions { verify: true, conflict: ConflictPolicy::Replace };
        let out = copy_paths_journaled(&[s(&src)], &s(&dst), &opts, &ctl, &noop, &journal);
        assert!(out.ok, "{:?}", out.error);
        assert!(out.verified);
        assert_eq!(out.files_done, 3);
        assert_eq!(out.failed, 0);
        let target = dst.join("src");
        assert_eq!(std::fs::read(target.join("a.txt")).unwrap(), b"alpha");
        assert_eq!(std::fs::read(target.join("sub/b.txt")).unwrap(), b"beta");
        assert_eq!(std::fs::read(target.join("sub/deep/c.bin")).unwrap(), vec![9u8; 70_000]);
        assert!(target.join("empty").is_dir());
        assert_eq!(parts_in(&dst), 0);

        // Undo removes the copied files; redo copies them again (file by file).
        let out = undo(&journal, &ctl, &noop);
        assert!(out.ok, "{:?}", out.error);
        assert_eq!(out.files_done, 3);
        assert!(!target.join("a.txt").exists() && !target.join("sub/b.txt").exists());
        assert!(src.join("a.txt").exists(), "undo must not touch the source");
        let out = redo(&journal, &ctl, &noop);
        assert!(out.ok, "{:?}", out.error);
        assert_eq!(out.files_done, 3);
        assert_eq!(std::fs::read(target.join("sub/deep/c.bin")).unwrap(), vec![9u8; 70_000]);
        assert!(target.join("empty").is_dir(), "empty subfolder should remain after undo/redo");
        assert_eq!(parts_in(&dst), 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn tree_copy_handles_empty_and_exact_block_files() {
        let root = uniq("treeedge");
        let src = root.join("src");
        let dst = root.join("dst");
        let block: Vec<u8> = (0..4096).map(|k| (k % 253) as u8).collect();
        write_file(&src.join("empty.bin"), &[]);
        write_file(&src.join("one.bin"), &[0xAB]);
        write_file(&src.join("sub/block.bin"), &block);
        write_file(&src.join("sub/deep/tail.bin"), &vec![5u8; 4096 + 17]);
        let ctl = OpControl::new();
        let opts = OpOptions { verify: true, conflict: ConflictPolicy::Replace };
        let out = copy_paths(&[s(&src)], &s(&dst), &opts, &ctl, &noop);
        assert!(out.ok, "{:?}", out.error);
        assert!(out.verified);
        assert_eq!(out.files_done, 4);
        assert_eq!(out.failed, 0);
        let target = dst.join("src");
        assert_eq!(std::fs::read(target.join("empty.bin")).unwrap().len(), 0);
        assert_eq!(std::fs::read(target.join("one.bin")).unwrap(), vec![0xAB]);
        assert_eq!(std::fs::read(target.join("sub/block.bin")).unwrap(), block);
        assert_eq!(std::fs::read(target.join("sub/deep/tail.bin")).unwrap(), vec![5u8; 4096 + 17]);
        assert_eq!(parts_in(&dst), 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn tree_copy_handles_large_file_inside_folder() {
        let root = uniq("treelarge");
        let src = root.join("src");
        let dst = root.join("dst");
        std::fs::create_dir_all(&src).unwrap();
        write_file(&src.join("small.txt"), b"small");
        let big = src.join("big.bin");
        {
            use std::io::Write as _;
            let mut f = std::fs::File::create(&big).unwrap();
            let block = vec![0x3Cu8; 1024 * 1024];
            for _ in 0..66 {
                f.write_all(&block).unwrap();
            }
            f.write_all(&[7u8; 55]).unwrap();
        }
        let ctl = OpControl::new();
        let opts = OpOptions { verify: true, conflict: ConflictPolicy::Replace };
        let out = copy_paths(&[s(&src)], &s(&dst), &opts, &ctl, &noop);
        assert!(out.ok, "{:?}", out.error);
        assert!(out.verified);
        assert_eq!(out.files_done, 2);
        let copy = dst.join("src");
        assert_eq!(std::fs::read(copy.join("small.txt")).unwrap(), b"small");
        let copy_big = copy.join("big.bin");
        assert_eq!(std::fs::metadata(&copy_big).unwrap().len(), 66 * 1024 * 1024 + 55);
        assert!(files_equal(&s(&big), &s(&copy_big)).unwrap());
        assert_eq!(parts_in(&dst), 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn undo_of_killed_tree_copy_removes_part_folder() {
        let root = uniq("killtree");
        let dst = root.join("dst");
        let journal = root.join("journal");
        let part = dst.join("src.coredir-part");
        write_file(&part.join("a.txt"), b"partial");
        write_file(&part.join("sub/b.txt"), b"part");
        std::fs::create_dir_all(part.join("empty")).unwrap();
        // A copy plan as the journal holds it for a killed folder copy.
        let src_a = root.join("orig/a.txt");
        let src_b = root.join("orig/sub/b.txt");
        let entries = vec![
            JEntry { from: s(&src_a), to: s(&dst.join("src/a.txt")), extra: String::new(), temp: s(&part.join("a.txt")), ..JEntry::default() },
            JEntry { from: s(&src_b), to: s(&dst.join("src/sub/b.txt")), extra: String::new(), temp: s(&part.join("sub/b.txt")), ..JEntry::default() },
        ];
        journal_begin(&journal, Kind::Copy, entries).unwrap();
        let ctl = OpControl::new();
        let out = undo(&journal, &ctl, &noop);
        assert!(out.ok, "{:?}", out.error);
        assert!(!part.exists(), "temp folder left behind");
        assert_eq!(parts_in(&dst), 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn tree_copy_cancel_removes_temp_folder() {
        let root = uniq("treecancel");
        let src = root.join("src");
        let dst = root.join("dst");
        for i in 0..30 {
            write_file(&src.join(format!("f{i}.txt")), &vec![i as u8; 4096]);
        }
        let ctl = OpControl::new();
        ctl.cancel();
        let out = copy_paths(&[s(&src)], &s(&dst), &OpOptions::default(), &ctl, &noop);
        assert!(out.canceled);
        assert_eq!(out.files_done, 0);
        assert!(!dst.join("src").exists());
        assert_eq!(parts_in(&dst), 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn folder_copy_into_existing_folder_merges() {
        let root = uniq("merge");
        let src = root.join("src");
        let dst = root.join("dst");
        write_file(&src.join("a.txt"), b"new");
        write_file(&src.join("b.txt"), b"added");
        write_file(&dst.join("src/a.txt"), b"old");
        write_file(&dst.join("src/keep.txt"), b"keep");
        let ctl = OpControl::new();
        let out = copy_paths(&[s(&src)], &s(&dst), &OpOptions::default(), &ctl, &noop);
        assert!(out.ok, "{:?}", out.error);
        assert_eq!(out.files_done, 2);
        assert_eq!(std::fs::read(dst.join("src/a.txt")).unwrap(), b"new");
        assert_eq!(std::fs::read(dst.join("src/b.txt")).unwrap(), b"added");
        assert_eq!(std::fs::read(dst.join("src/keep.txt")).unwrap(), b"keep");
        assert_eq!(parts_in(&dst), 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn copy_conflict_policies() {
        let root = uniq("conflict");
        let src = root.join("src");
        let dst = root.join("dst");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&dst).unwrap();
        write_file(&src.join("a.txt"), b"new");
        write_file(&dst.join("a.txt"), b"old");
        let ctl = OpControl::new();

        let skip = OpOptions { verify: false, conflict: ConflictPolicy::Skip };
        let out = copy_paths(&[s(&src.join("a.txt"))], &s(&dst), &skip, &ctl, &noop);
        assert!(out.ok);
        assert_eq!(out.skipped, 1);
        assert_eq!(std::fs::read(dst.join("a.txt")).unwrap(), b"old");

        let ren = OpOptions { verify: false, conflict: ConflictPolicy::Rename };
        let out = copy_paths(&[s(&src.join("a.txt"))], &s(&dst), &ren, &ctl, &noop);
        assert!(out.ok);
        assert_eq!(std::fs::read(dst.join("a.txt")).unwrap(), b"old");
        assert_eq!(std::fs::read(dst.join("a (2).txt")).unwrap(), b"new");

        let rep = OpOptions { verify: false, conflict: ConflictPolicy::Replace };
        let out = copy_paths(&[s(&src.join("a.txt"))], &s(&dst), &rep, &ctl, &noop);
        assert!(out.ok);
        assert_eq!(std::fs::read(dst.join("a.txt")).unwrap(), b"new");
        assert_eq!(parts_in(&dst), 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn copy_canceled_leaves_no_final_or_temp_file() {
        let root = uniq("cancel");
        let src = root.join("src");
        let dst = root.join("dst");
        std::fs::create_dir_all(&src).unwrap();
        for i in 0..20 {
            write_file(&src.join(format!("c{i}.txt")), b"data");
        }
        let ctl = OpControl::new();
        ctl.cancel();
        let out = copy_paths(&[s(&src)], &s(&dst), &OpOptions::default(), &ctl, &noop);
        assert!(!out.ok);
        assert!(out.canceled);
        assert_eq!(out.files_done, 0);
        let copied = dst.join("src");
        let finals: Vec<_> = std::fs::read_dir(&copied).map(|rd| rd.flatten().collect()).unwrap_or_default();
        assert!(finals.is_empty(), "files copied after cancel: {}", finals.len());
        assert_eq!(parts_in(&dst), 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn copy_large_stream_with_tail_and_cancel() {
        let root = uniq("large");
        let src = root.join("src");
        let dst = root.join("dst");
        std::fs::create_dir_all(&src).unwrap();
        let size: usize = 66 * 1024 * 1024 + 123;
        let big = src.join("big.bin");
        {
            use std::io::Write as _;
            let mut f = std::fs::File::create(&big).unwrap();
            let mut block = vec![0u8; 1024 * 1024];
            for (i, b) in block.iter_mut().enumerate() {
                *b = ((i * 31 + 7) % 251) as u8;
            }
            for _ in 0..66 {
                f.write_all(&block).unwrap();
            }
            let tail: Vec<u8> = (0..123).map(|i| (i * 3 + 1) as u8).collect();
            f.write_all(&tail).unwrap();
        }
        set_known_meta(&big);
        let journal = root.join("journal");
        let ctl = OpControl::new();
        let opts = OpOptions { verify: true, conflict: ConflictPolicy::Replace };
        let updates = std::cell::Cell::new(0u32);
        let out = copy_paths_journaled(&[s(&big)], &s(&dst), &opts, &ctl, &|p| {
            if p.bytes_done > 0 {
                updates.set(updates.get() + 1);
            }
        }, &journal);
        assert!(out.ok, "{:?}", out.error);
        assert!(out.verified);
        assert_eq!(out.files_done, 1);
        assert!(updates.get() > 0, "no progress reported");
        let copy = dst.join("big.bin");
        assert_eq!(std::fs::metadata(&copy).unwrap().len() as usize, size);
        check_copy_meta(&copy, "large single-file copy");
        assert!(files_equal(&s(&big), &s(&copy)).unwrap());
        assert_eq!(std::fs::metadata(&copy).unwrap().len() as usize, size);

        // Undo removes the read-only copy; redo copies it again with the same
        // attributes and timestamps (large path, D-077).
        assert_eq!(parts_in(&dst), 0);
        let out = undo(&journal, &ctl, &noop);
        assert!(out.ok, "large undo: {:?}", out.error);
        assert!(!copy.exists(), "undo must remove the read-only large copy");
        let out = redo(&journal, &ctl, &noop);
        assert!(out.ok, "large redo: {:?}", out.error);
        check_copy_meta(&copy, "large single-file redo");
        assert_eq!(parts_in(&dst), 0);

        // Canceled large copy leaves no temp.
        let ctl2 = OpControl::new();
        ctl2.cancel();
        let out = copy_paths(&[s(&big)], &s(&dst), &OpOptions::default(), &ctl2, &noop);
        assert!(out.canceled);
        assert_eq!(std::fs::metadata(&copy).unwrap().len() as usize, size);
        assert_eq!(parts_in(&dst), 0);

        // Cancel in flight (from another thread): the progress callback
        // returns PROGRESS_CANCEL, the existing destination file stays intact
        // and the temp file is removed.
        let ctl3 = OpControl::new();
        let cancelled = std::thread::scope(|sc| {
            sc.spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(2));
                ctl3.cancel();
            });
            copy_paths(&[s(&big)], &s(&dst), &OpOptions::default(), &ctl3, &noop)
        });
        assert!(cancelled.canceled, "not canceled: {:?}", cancelled.error);
        assert_eq!(cancelled.files_done, 0);
        assert_eq!(std::fs::metadata(&copy).unwrap().len() as usize, size);
        assert!(files_equal(&s(&big), &s(&copy)).unwrap());
        assert_eq!(parts_in(&dst), 0);
        let _ = remove_any(&s(&root));
    }

    #[test]
    fn large_copy_exact_aligned_size_without_tail() {
        let root = uniq("largealign");
        let src = root.join("src");
        let dst = root.join("dst");
        std::fs::create_dir_all(&src).unwrap();
        let block: Vec<u8> = (0..1024 * 1024).map(|i| ((i * 17 + 5) % 253) as u8).collect();
        let big = src.join("big.bin");
        {
            use std::io::Write as _;
            let mut f = std::fs::File::create(&big).unwrap();
            for _ in 0..66 {
                f.write_all(&block).unwrap();
            }
        }
        let ctl = OpControl::new();
        let opts = OpOptions { verify: true, conflict: ConflictPolicy::Replace };
        let out = copy_paths(&[s(&big)], &s(&dst), &opts, &ctl, &noop);
        assert!(out.ok, "{:?}", out.error);
        assert!(out.verified);
        let copy = dst.join("big.bin");
        assert_eq!(std::fs::metadata(&copy).unwrap().len(), 66 * 1024 * 1024);
        assert!(files_equal(&s(&big), &s(&copy)).unwrap());
        assert_eq!(parts_in(&dst), 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn large_copy_chunk_boundary_cases() {
        let root = uniq("largechunks");
        let src = root.join("src");
        let dst = root.join("dst");
        std::fs::create_dir_all(&src).unwrap();
        let block: Vec<u8> = (0..1024 * 1024).map(|i| ((i * 29 + 3) % 251) as u8).collect();
        let exact = src.join("exact80.bin");
        let tail_only = src.join("tailonly.bin");
        {
            use std::io::Write as _;
            // 5 x 16 MiB: the reader sends one full chunk after the last data and
            // then a zero-byte EOF chunk.
            let mut f = std::fs::File::create(&exact).unwrap();
            for _ in 0..80 {
                f.write_all(&block).unwrap();
            }
            // 64 MiB + 123 bytes: the last chunk is the tail alone (no aligned part).
            let mut g = std::fs::File::create(&tail_only).unwrap();
            for _ in 0..64 {
                g.write_all(&block).unwrap();
            }
            let tail: Vec<u8> = (0..123).map(|i| (i * 7 + 11) as u8).collect();
            g.write_all(&tail).unwrap();
        }
        let ctl = OpControl::new();
        let opts = OpOptions { verify: true, conflict: ConflictPolicy::Replace };
        let out = copy_paths(&[s(&exact), s(&tail_only)], &s(&dst), &opts, &ctl, &noop);
        assert!(out.ok, "{:?}", out.error);
        assert!(out.verified);
        assert_eq!(out.files_done, 2);
        let c1 = dst.join("exact80.bin");
        let c2 = dst.join("tailonly.bin");
        assert_eq!(std::fs::metadata(&c1).unwrap().len(), 80 * 1024 * 1024);
        assert_eq!(std::fs::metadata(&c2).unwrap().len(), 64 * 1024 * 1024 + 123);
        assert!(files_equal(&s(&exact), &s(&c1)).unwrap());
        assert!(files_equal(&s(&tail_only), &s(&c2)).unwrap());
        assert_eq!(parts_in(&dst), 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn old_journal_record_without_meta_parses() {
        // A journal written before D-077 ends the E line after the temp path.
        let text = "coredir-journal 1\nid 7\nkind copy\nstate undone\ntime 1\nentries 1\nE 66726f6d 746f - 74656d70\n";
        let rec = parse_record(text).unwrap();
        assert_eq!(rec.id, 7);
        assert_eq!(rec.kind, Kind::Copy);
        assert_eq!(rec.state, JState::Undone);
        let e = &rec.entries[0];
        assert_eq!(e.from, "from");
        assert_eq!(e.to, "to");
        assert_eq!(e.extra, "");
        assert_eq!(e.temp, "temp");
        assert_eq!((e.attrs, e.modified), (0, 0));
    }

    #[test]
    fn move_journal_undo_redo() {
        let root = uniq("move");
        let src = root.join("src");
        let dst = root.join("dst");
        let journal = root.join("journal");
        std::fs::create_dir_all(&src).unwrap();
        for i in 0..5 {
            write_file(&src.join(format!("m{i}.txt")), format!("move {i}").as_bytes());
        }
        write_file(&src.join("dir/inner.txt"), b"inner");
        let sources: Vec<String> = (0..5).map(|i| s(&src.join(format!("m{i}.txt")))).collect();
        let mut all = sources.clone();
        all.push(s(&src.join("dir")));
        let ctl = OpControl::new();
        let out = move_paths_journaled(&all, &s(&dst), &OpOptions::default(), &ctl, &noop, &journal);
        assert!(out.ok, "{:?}", out.error);
        assert_eq!(out.files_done, 6);
        assert!(dst.join("m0.txt").exists());
        assert!(dst.join("dir/inner.txt").exists());
        assert!(!src.join("m0.txt").exists());
        assert_eq!(journal_status(&journal), (1, 0));

        let out = undo(&journal, &ctl, &noop);
        assert!(out.ok, "{:?}", out.error);
        assert_eq!(out.files_done, 6);
        for i in 0..5 {
            assert_eq!(std::fs::read(src.join(format!("m{i}.txt"))).unwrap(), format!("move {i}").as_bytes());
            assert!(!dst.join(format!("m{i}.txt")).exists());
        }
        assert_eq!(std::fs::read(src.join("dir/inner.txt")).unwrap(), b"inner");
        assert_eq!(journal_status(&journal), (0, 1));

        let out = redo(&journal, &ctl, &noop);
        assert!(out.ok, "{:?}", out.error);
        assert!(dst.join("m3.txt").exists());
        assert!(dst.join("dir/inner.txt").exists());
        assert_eq!(journal_status(&journal), (1, 0));

        // A new operation clears the redo stack.
        let out = undo(&journal, &ctl, &noop);
        assert!(out.ok);
        let out = move_paths_journaled(&[s(&src.join("m0.txt"))], &s(&dst), &OpOptions::default(), &ctl, &noop, &journal);
        assert!(out.ok);
        assert_eq!(journal_status(&journal), (1, 0));
        let out = redo(&journal, &ctl, &noop);
        assert!(!out.ok);
        assert!(out.error.unwrap().contains("Nothing to redo"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn recycle_and_undo_restore_files() {
        let root = uniq("recycle");
        let src = root.join("src");
        let journal = root.join("journal");
        std::fs::create_dir_all(&src).unwrap();
        let mut paths = Vec::new();
        for i in 0..50 {
            let p = src.join(format!("r{i:02}.txt"));
            write_file(&p, format!("recycled file {i}").as_bytes());
            paths.push(s(&p));
        }
        let ctl = OpControl::new();
        let out = recycle_paths(&paths, &journal, &ctl, &noop);
        assert!(out.ok, "{:?}", out.error);
        assert_eq!(out.files_done, 50);
        assert_eq!(out.failed, 0);
        assert_eq!(journal_status(&journal), (1, 0));
        for p in &paths {
            assert!(!Path::new(p).exists(), "{p} still exists");
        }
        // The journal entry lists the $R/$I pair; both exist and $I reads back.
        let rec = list_ops(&journal).pop().unwrap();
        assert_eq!(rec.kind, Kind::Recycle);
        assert_eq!(rec.state, JState::Done);
        let e = &rec.entries[0];
        assert!(Path::new(&e.to).exists(), "missing {}", e.to);
        assert!(Path::new(&e.extra).exists(), "missing {}", e.extra);
        let (size, _t, orig) = recycle::read_info(&e.extra).expect("read $I");
        assert_eq!(orig, e.from);
        assert_eq!(size, "recycled file 0".len() as u64);

        let out = undo(&journal, &ctl, &noop);
        assert!(out.ok, "{:?}", out.error);
        assert_eq!(out.files_done, 50);
        for (i, p) in paths.iter().enumerate() {
            assert_eq!(std::fs::read(p).unwrap(), format!("recycled file {i}").as_bytes());
        }
        for en in &rec.entries {
            assert!(!Path::new(&en.to).exists(), "$R left behind: {}", en.to);
            assert!(!Path::new(&en.extra).exists(), "$I left behind: {}", en.extra);
        }
        assert_eq!(journal_status(&journal), (0, 1));

        let out = redo(&journal, &ctl, &noop);
        assert!(out.ok, "{:?}", out.error);
        assert!(!Path::new(&paths[0]).exists());
        assert!(Path::new(&rec.entries[0].to).exists());
        let out = undo(&journal, &ctl, &noop);
        assert!(out.ok, "{:?}", out.error);
        assert_eq!(std::fs::read(&paths[0]).unwrap(), b"recycled file 0");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn rename_journal_undo_redo_and_errors() {
        let root = uniq("rename");
        let journal = root.join("journal");
        let a = root.join("old.txt");
        write_file(&a, b"hello");
        write_file(&root.join("taken.txt"), b"x");
        let ctl = OpControl::new();
        assert!(rename_path(&s(&a), "bad\\name.txt", &journal).is_err());
        assert!(rename_path(&s(&a), "taken.txt", &journal).is_err());
        let new_path = rename_path(&s(&a), "new.txt", &journal).unwrap();
        assert_eq!(Path::new(&new_path), root.join("new.txt"));
        assert!(!a.exists());
        assert_eq!(std::fs::read(&new_path).unwrap(), b"hello");
        assert_eq!(journal_status(&journal), (1, 0));
        let out = undo(&journal, &ctl, &noop);
        assert!(out.ok, "{:?}", out.error);
        assert!(a.exists() && !Path::new(&new_path).exists());
        assert_eq!(journal_status(&journal), (0, 1));
        let out = redo(&journal, &ctl, &noop);
        assert!(out.ok, "{:?}", out.error);
        assert!(Path::new(&new_path).exists() && !a.exists());
        let _ = undo(&journal, &ctl, &noop);
        assert!(a.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn intent_record_left_by_crash_is_repaired_by_undo() {
        let root = uniq("crash");
        let src = root.join("src");
        let dst = root.join("dst");
        let journal = root.join("journal");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&dst).unwrap();

        // Simulated crashed copy: file 1 finished (final exists), file 2 was
        // still in its temp file, file 3 was never started.
        let f1_src = src.join("done.txt");
        let f1_dst = dst.join("done.txt");
        write_file(&f1_src, b"one");
        write_file(&f1_dst, b"one");
        let f2_dst = dst.join("partial.txt");
        let f2_tmp = dst.join("partial.txt.coredir-part");
        write_file(&src.join("partial.txt"), b"two");
        write_file(&f2_tmp, b"tw");
        let unrelated = dst.join("unrelated.txt");
        write_file(&unrelated, b"keep me");
        let entries = vec![
            JEntry { from: s(&f1_src), to: s(&f1_dst), extra: String::new(), temp: format!("{}.coredir-part", s(&f1_dst)), ..JEntry::default() },
            JEntry {
                from: s(&src.join("partial.txt")),
                to: s(&f2_dst),
                extra: String::new(),
                temp: s(&f2_tmp),
                ..JEntry::default()
            },
            JEntry {
                from: s(&src.join("never.txt")),
                to: s(&dst.join("never.txt")),
                extra: String::new(),
                temp: s(&dst.join("never.txt.coredir-part")),
                ..JEntry::default()
            },
        ];
        let rec = journal_begin(&journal, Kind::Copy, entries).unwrap();
        assert_eq!(rec.state, JState::Intent);
        // The record is on disk as intent before anything else happens.
        let on_disk = std::fs::read_to_string(journal.join(record_name(rec.id))).unwrap();
        assert!(on_disk.contains("state intent"));
        assert_eq!(journal_status(&journal), (1, 0));

        let ctl = OpControl::new();
        let out = undo(&journal, &ctl, &noop);
        assert!(out.ok, "{:?}", out.error);
        assert!(!f1_dst.exists(), "finished copy was not removed");
        assert!(!f2_tmp.exists(), "temp file was not removed");
        assert!(!f2_dst.exists());
        assert!(f1_src.exists() && src.join("partial.txt").exists());
        assert_eq!(std::fs::read(&unrelated).unwrap(), b"keep me", "unrelated file was touched");

        // Simulated crashed move: one item already at the destination, one not moved yet,
        // plus a recycle entry whose $R exists but whose $I was never written.
        let mv = src.join("moved.txt");
        let mv_dst = dst.join("moved.txt");
        write_file(&mv_dst, b"moved");
        let stay = src.join("stay.txt");
        write_file(&stay, b"stay");
        let rec = journal_begin(
            &journal,
            Kind::Move,
            vec![
                JEntry { from: s(&mv), to: s(&mv_dst), extra: String::new(), temp: String::new(), ..JEntry::default() },
                JEntry { from: s(&stay), to: s(&dst.join("stay.txt")), extra: String::new(), temp: String::new(), ..JEntry::default() },
            ],
        )
        .unwrap();
        assert_eq!(rec.state, JState::Intent);
        let out = undo(&journal, &ctl, &noop);
        assert!(out.ok, "{:?}", out.error);
        assert_eq!(std::fs::read(&mv).unwrap(), b"moved");
        assert!(!mv_dst.exists());
        assert!(stay.exists());

        // Recycle with missing $I: undo restores the file from $R.
        let rdir = recycle::recycle_dir(&s(&root)).unwrap();
        let (r, i) = recycle::pair_paths(&rdir, 0x5A5A5A ^ (std::process::id() & 0xFFF), ".txt");
        let orig = src.join("crashrec.txt");
        write_file(Path::new(&r), b"from recycle");
        let rec = journal_begin(
            &journal,
            Kind::Recycle,
            vec![JEntry { from: s(&orig), to: r.clone(), extra: i.clone(), temp: String::new(), ..JEntry::default() }],
        )
        .unwrap();
        assert_eq!(rec.state, JState::Intent);
        let out = undo(&journal, &ctl, &noop);
        assert!(out.ok, "{:?}", out.error);
        assert_eq!(std::fs::read(&orig).unwrap(), b"from recycle");
        assert!(!Path::new(&r).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    fn probe_n() -> usize {
        std::env::var("PROBE_N").ok().and_then(|v| v.parse().ok()).unwrap_or(2000)
    }

    fn probe_stage() -> String {
        std::env::var("PROBE_STAGE").unwrap_or_else(|_| "recycle".to_string())
    }

    /// Local timing probe for the Phase 1E targets (not run by default).
    /// `PROBE_STAGE=copy10k|large|recycle PROBE_N=<count> cargo test -p coredir-fs --release perf_probe -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn perf_probe() {
        let root = PathBuf::from("D:/CoreDir/target/ops-probe");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let ctl = OpControl::new();
        let opts = OpOptions::default();
        let stage = probe_stage();

        if stage == "copy10k" {
            let s10 = root.join("src10k");
            std::fs::create_dir_all(&s10).unwrap();
            let block = vec![0xA5u8; 4096];
            let t = Instant::now();
            for i in 0..10_000 {
                write_file(&s10.join(format!("f{i:05}.dat")), &block);
            }
            println!("create-10k: ms={:.1}", elapsed_ms(t));
            let d10 = root.join("dst10k");
            let out = copy_paths(&[s(&s10)], &s(&d10), &opts, &ctl, &noop);
            println!("copy-10k: err={:?} ok={} files_done={} failed={} ms={:.1}", out.error, out.ok, out.files_done, out.failed, out.ms);
            let _ = std::fs::remove_dir_all(&d10);
        }

        if stage == "large" {
            let bigdir = root.join("bigsrc");
            std::fs::create_dir_all(&bigdir).unwrap();
            let big = bigdir.join("big.bin");
            let target: u64 = 4_617_089_024;
            {
                use std::io::Write as _;
                let mut f = std::fs::File::create(&big).unwrap();
                let chunk = vec![0x5Au8; 4 * 1024 * 1024];
                let t = Instant::now();
                let mut left = target;
                while left > 0 {
                    let n = (left as usize).min(chunk.len());
                    f.write_all(&chunk[..n]).unwrap();
                    left -= n as u64;
                }
                f.sync_all().unwrap();
                println!("create-large: ms={:.1}", elapsed_ms(t));
            }
            let dbig = root.join("bigdst");
            let out = copy_paths(&[s(&big)], &s(&dbig), &opts, &ctl, &noop);
            println!("copy-large(CopyFileEx): err={:?} ok={} bytes_done={} ms={:.1}", out.error, out.ok, out.bytes_done, out.ms);
            let _ = std::fs::remove_dir_all(&dbig);
            let _ = std::fs::remove_dir_all(&bigdir);
        }

        if stage == "recycle" {
            let n = probe_n();
            let r20 = root.join("rec");
            std::fs::create_dir_all(&r20).unwrap();
            let one = vec![0x11u8; 1024];
            let mut paths = Vec::with_capacity(n);
            let t = Instant::now();
            for i in 0..n {
                let p = r20.join(format!("r{i:05}.dat"));
                write_file(&p, &one);
                paths.push(s(&p));
            }
            println!("create-{n}: ms={:.1}", elapsed_ms(t));
            let journal = root.join("journal");
            let out = recycle_paths(&paths, &journal, &ctl, &noop);
            println!("delete-{n}: err={:?} ok={} files_done={} failed={} ms={:.1}", out.error, out.ok, out.files_done, out.failed, out.ms);
            let out = undo(&journal, &ctl, &noop);
            println!("undo-{n}: err={:?} ok={} files_done={} failed={} ms={:.1}", out.error, out.ok, out.files_done, out.failed, out.ms);
        }

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn cross_volume_move_and_undo_when_two_volumes_exist() {
        let src_root = uniq("xvol-src");
        let target_base = PathBuf::from("D:/CoreDir/target");
        if !target_base.is_dir() || !same_volume(&s(&src_root), "D:/CoreDir/target") {
            // No second volume in this environment: nothing to test here.
            let _ = std::fs::remove_dir_all(&src_root);
            return;
        }
        let dst = target_base.join(format!("ops-xvol-{}-{}", std::process::id(), now_ms()));
        let journal = src_root.join("journal");
        let file = src_root.join("big.txt");
        write_file(&file, &vec![7u8; 700_000]);
        let dir = src_root.join("folder");
        write_file(&dir.join("inside.txt"), b"inside");
        let ctl = OpControl::new();
        let sources = vec![s(&file), s(&dir)];
        let out = move_paths_journaled(&sources, &s(&dst), &OpOptions::default(), &ctl, &noop, &journal);
        assert!(out.ok, "{:?}", out.error);
        assert_eq!(out.files_done, 2);
        assert!(!file.exists() && !dir.exists());
        assert_eq!(std::fs::read(dst.join("big.txt")).unwrap(), vec![7u8; 700_000]);
        assert_eq!(std::fs::read(dst.join("folder/inside.txt")).unwrap(), b"inside");
        assert_eq!(parts_in(&dst), 0);

        let out = undo(&journal, &ctl, &noop);
        assert!(out.ok, "{:?}", out.error);
        assert_eq!(std::fs::read(&file).unwrap(), vec![7u8; 700_000]);
        assert_eq!(std::fs::read(dir.join("inside.txt")).unwrap(), b"inside");
        assert!(!dst.join("big.txt").exists() && !dst.join("folder").exists());

        let out = redo(&journal, &ctl, &noop);
        assert!(out.ok, "{:?}", out.error);
        assert!(dst.join("big.txt").exists() && dst.join("folder/inside.txt").exists());
        assert!(!file.exists());
        let _ = undo(&journal, &ctl, &noop);
        assert!(file.exists());
        let _ = std::fs::remove_dir_all(&dst);
        let _ = std::fs::remove_dir_all(&src_root);
    }

    #[test]
    fn journal_status_tracks_multiple_kinds() {
        let root = uniq("stack");
        let journal = root.join("journal");
        let a = root.join("a.txt");
        write_file(&a, b"a");
        let ctl = OpControl::new();
        copy_paths_journaled(&[s(&a)], &s(&root.join("out")), &OpOptions::default(), &ctl, &noop, &journal);
        assert_eq!(journal_status(&journal), (1, 0));
        rename_path(&s(&a), "b.txt", &journal).unwrap();
        assert_eq!(journal_status(&journal), (2, 0));
        // Undo rename, then undo copy, then redo copy, then redo rename.
        let out = undo(&journal, &ctl, &noop);
        assert!(out.ok, "{:?}", out.error);
        assert!(a.exists());
        let out = undo(&journal, &ctl, &noop);
        assert!(out.ok, "{:?}", out.error);
        assert!(!root.join("out/a.txt").exists());
        assert!(a.exists(), "copy undo must not touch the source");
        assert_eq!(journal_status(&journal), (0, 2));
        let out = redo(&journal, &ctl, &noop);
        assert!(out.ok, "{:?}", out.error);
        assert!(root.join("out/a.txt").exists());
        let out = redo(&journal, &ctl, &noop);
        assert!(out.ok, "{:?}", out.error);
        assert!(root.join("b.txt").exists());
        assert!(!a.exists());
                assert_eq!(journal_status(&journal), (2, 0));
        let _ = std::fs::remove_dir_all(&root);
    }
}
