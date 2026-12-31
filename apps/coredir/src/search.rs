//! Search and index worker state for Phase 2B and the Phase 2A leftovers
//! (D-086, D-097): search history and pinned searches (kept in the local
//! profile folder, never uploaded), suggestion rows, and the worker thread
//! that opens the name indexes and runs queries, folder completion for the
//! address bar, health reports and rebuilds off the UI thread.
//!
//! At app start the worker opens every `.cdix` snapshot in `<local>/index/`
//! (or `COREDIR_INDEX_FILE` when that environment variable is set for the
//! bench helper), runs the USN journal catch-up, starts a
//! `ReadDirectoryChangesW` watch and reports health. When there is no
//! snapshot, nothing is built until a search asks for one (then it builds
//! one for the drive of the folder the user is looking at, or `C:\`, and
//! keeps it live).

use coredir_index::{
    catch_up_usn, index_dir_report, index_health, rebuild_from_root_with, rebuild_snapshot_with,
    root_of_snapshot, usn_journal_info, DirWatcher, FolderMatches, LiveIndex, ScanOptions, UsnInfo,
};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use crate::phase3::{P3Cmd, P3State};

/// Maximum hits a search keeps in the result list (10,000 rows).
pub const SEARCH_LIMIT: usize = 10_000;
/// Delay after the last key before a query runs (ms).
pub const SEARCH_DEBOUNCE_MS: u32 = 30;
pub const SEARCH_HISTORY_CAP: usize = 20;
pub const SEARCH_PINS_CAP: usize = 20;
/// Maximum suggestion rows under the search box.
pub const SEARCH_SUGGESTIONS: usize = 8;
/// Maximum address-bar folder suggestions (history + name index).
pub const ADDRESS_SUGGESTIONS: usize = 8;
pub const SEARCH_HISTORY_FILE: &str = "search-history.txt";
pub const SEARCH_PINS_FILE: &str = "search-pins.txt";
/// Posted by the search worker when a query result is ready.
pub const WM_APP_SEARCH: u32 = WM_APP + 11;
/// Posted by the search worker when completion or index status is ready.
pub const WM_APP_INDEX: u32 = WM_APP + 15;
/// Label of the suggestion row that clears the search history.
pub const CLEAR_HISTORY_LABEL: &str = "Clear search history";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SuggestionKind {
    Pin,
    History,
    ClearHistory,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    pub label: String,
    pub query: String,
    pub kind: SuggestionKind,
}

/// Local search history and pinned searches (one query per line on disk).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchStore {
    pub history: Vec<String>,
    pub pins: Vec<String>,
}

fn read_list(path: &Path, cap: usize) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(path) else { return Vec::new() };
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let q = line.trim();
        if q.is_empty() || out.iter().any(|h: &String| h.eq_ignore_ascii_case(q)) {
            continue;
        }
        out.push(q.to_string());
        if out.len() >= cap {
            break;
        }
    }
    out
}

fn write_list(path: &Path, items: &[String]) {
    let mut text = String::new();
    for it in items {
        text.push_str(it);
        text.push('\n');
    }
    let _ = std::fs::write(path, text);
}

impl SearchStore {
    /// Load the history and pins from `local_dir` (missing files = empty).
    pub fn load(local_dir: &Path) -> Self {
        Self {
            history: read_list(&local_dir.join(SEARCH_HISTORY_FILE), SEARCH_HISTORY_CAP),
            pins: read_list(&local_dir.join(SEARCH_PINS_FILE), SEARCH_PINS_CAP),
        }
    }

    pub fn save(&self, local_dir: &Path) {
        let _ = std::fs::create_dir_all(local_dir);
        write_list(&local_dir.join(SEARCH_HISTORY_FILE), &self.history);
        write_list(&local_dir.join(SEARCH_PINS_FILE), &self.pins);
    }

    /// Add `q` to the front of the history (moved to the front when it is
    /// already there, ignoring ASCII case). Empty queries are ignored.
    pub fn record(&mut self, q: &str) -> bool {
        let q = q.trim();
        if q.is_empty() {
            return false;
        }
        self.history.retain(|h| !h.eq_ignore_ascii_case(q));
        self.history.insert(0, q.to_string());
        self.history.truncate(SEARCH_HISTORY_CAP);
        true
    }

    /// Pin or unpin `q`; returns true when `q` is pinned now.
    pub fn toggle_pin(&mut self, q: &str) -> bool {
        let q = q.trim();
        if q.is_empty() {
            return false;
        }
        if let Some(i) = self.pins.iter().position(|p| p.eq_ignore_ascii_case(q)) {
            self.pins.remove(i);
            false
        } else {
            self.pins.insert(0, q.to_string());
            self.pins.truncate(SEARCH_PINS_CAP);
            true
        }
    }

    pub fn is_pinned(&self, q: &str) -> bool {
        let q = q.trim();
        !q.is_empty() && self.pins.iter().any(|p| p.eq_ignore_ascii_case(q))
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
    }

    /// Suggestion rows: pinned searches first, then history entries not
    /// already pinned, both filtered by `text` (empty = all). When the
    /// history has entries and there is room, the last row clears it.
    pub fn suggestions(&self, text: &str) -> Vec<Suggestion> {
        let needle = text.trim().to_ascii_lowercase();
        let hit = |q: &String| needle.is_empty() || q.to_ascii_lowercase().contains(&needle);
        let mut out: Vec<Suggestion> = Vec::new();
        for p in self.pins.iter().filter(|q| hit(q)) {
            out.push(Suggestion {
                label: format!("\u{2605} {p}"),
                query: p.clone(),
                kind: SuggestionKind::Pin,
            });
        }
        for h in self.history.iter().filter(|q| hit(q)) {
            if self.pins.iter().any(|p| p.eq_ignore_ascii_case(h)) {
                continue;
            }
            out.push(Suggestion { label: h.clone(), query: h.clone(), kind: SuggestionKind::History });
        }
        out.truncate(SEARCH_SUGGESTIONS);
        if !self.history.is_empty() && out.len() < SEARCH_SUGGESTIONS {
            out.push(Suggestion {
                label: CLEAR_HISTORY_LABEL.to_string(),
                query: String::new(),
                kind: SuggestionKind::ClearHistory,
            });
        }
        out
    }
}

/// One hit sent back to the UI thread.
#[derive(Clone, Debug)]
pub struct SearchHit {
    pub name: String,
    pub path: String,
    pub size: u64,
    pub mtime: u64,
    pub attrs: u32,
}

/// Work item for the search worker.
#[derive(Debug)]
pub enum SearchJob {
    Query { gen: u64, text: String, limit: usize, root_hint: Option<String> },
    /// Content search (D-100): the search box text starts with `content:`;
    /// `query` is the part after the prefix. The ranked hits come from the
    /// content helper and go into the same result list as name hits.
    ContentQuery { gen: u64, text: String, query: String },
    /// Address-bar folder completion (D-097).
    Complete { gen: u64, text: String, limit: usize },
    /// Rebuild all snapshots (`None`) or one volume (D-097).
    Rebuild { volume: Option<String> },
    /// Health and disk-use report of the index snapshots (D-097).
    Health,
}

/// Result of one search job.
#[derive(Debug)]
pub struct SearchDone {
    pub gen: u64,
    pub text: String,
    pub hits: Vec<SearchHit>,
    /// Time spent inside the index queries (worst index of this job).
    pub query_ms: f64,
    pub error: Option<String>,
}

/// Result of one address-bar completion job.
#[derive(Clone, Debug)]
pub struct CompleteDone {
    pub gen: u64,
    pub text: String,
    pub suggestions: Vec<String>,
    /// Time spent inside the index completion calls (worst index).
    pub query_ms: f64,
    pub error: Option<String>,
}

/// Health and disk use of one index snapshot as reported to the UI.
#[derive(Clone, Debug, Default)]
pub struct VolumeStatus {
    pub volume: String,
    pub root: String,
    pub path: String,
    pub ok: bool,
    pub version: u32,
    pub entries: u64,
    pub folders: u64,
    pub names: u64,
    pub built_unix: u64,
    pub base_bytes: u64,
    pub delta_bytes: u64,
    pub delta_records: u64,
    pub needs_rebuild: bool,
    /// The startup USN journal catch-up ran without a rebuild request.
    pub caught_up: bool,
    pub watcher: bool,
    pub rebuilt: bool,
    pub error: Option<String>,
}

impl VolumeStatus {
    pub fn disk_bytes(&self) -> u64 {
        self.base_bytes.saturating_add(self.delta_bytes)
    }
}

/// Index health report of the worker (`startup`, `health` or `rebuild`).
#[derive(Clone, Debug, Default)]
pub struct IndexReport {
    /// True once the startup pass is done.
    pub ready: bool,
    /// Time of the startup pass (open, catch-up, watch).
    pub startup_ms: f64,
    pub mode: String,
    /// Time of the health or rebuild job.
    pub ms: f64,
    pub volumes: Vec<VolumeStatus>,
    pub error: Option<String>,
    pub rebuilt: bool,
    pub rebuild_ok: bool,
    pub rebuilt_count: usize,
}

impl IndexReport {
    pub fn disk_bytes(&self) -> u64 {
        self.volumes.iter().map(|v| v.disk_bytes()).sum()
    }
}

/// Event sent from the worker to the UI thread.
#[derive(Clone, Debug)]
pub enum WorkerEvent {
    Complete(CompleteDone),
    /// `request` is true for the answer to `Health` or `Rebuild`; the startup
    /// report has `request` false and never answers a pending command.
    Index { report: IndexReport, request: bool },
}

struct IndexSlot {
    live: Arc<Mutex<LiveIndex>>,
    path: PathBuf,
    volume: String,
    root: String,
    caught_up: bool,
    rebuilt: bool,
    /// Keeps the directory watch alive for interactive indexes.
    _watcher: Option<DirWatcher>,
}

fn post_msg(hwnd_bits: isize, msg: u32, wparam: usize, lparam: isize) {
    let h = HWND(hwnd_bits as *mut core::ffi::c_void);
    unsafe {
        let _ = PostMessageW(h, msg, WPARAM(wparam), LPARAM(lparam));
    }
}

/// The drive root of a folder path (`D:\work` -> `D:\`), or `None`.
fn drive_root(hint: &str) -> Option<PathBuf> {
    let b = hint.as_bytes();
    if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
        return Some(PathBuf::from(format!("{}:\\", (b[0] as char).to_ascii_uppercase())));
    }
    None
}

fn volume_file_name(root: &Path) -> String {
    root.to_string_lossy()
        .chars()
        .next()
        .unwrap_or('C')
        .to_ascii_uppercase()
        .to_string()
}

fn volume_of_path(path: &Path) -> String {
    path.file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_uppercase()
}

/// Open an existing snapshot and make it live: catch up from the USN journal
/// and start a watcher on the snapshot root. When the snapshot or its delta
/// asks for a rebuild, or the catch-up fails (changed journal, cursor before
/// the journal start), the snapshot is built again from its root first. The
/// USN position is saved before the scan and the catch-up runs from it after
/// the scan, so changes made during the scan are not lost.
fn open_live_slot(path: &Path, volume: String, scan: &ScanOptions) -> Result<IndexSlot, String> {
    let mut live = LiveIndex::open(path)?;
    let root = live.root().to_string();
    let root_folder = PathBuf::from(&root);
    let mut ok = false;
    if !live.stats().needs_rebuild {
        if let Ok(us) = catch_up_usn(&mut live, &root_folder) {
            ok = !us.rebuild_needed;
        }
    }
    if !ok {
        let saved = usn_journal_info(&root_folder).ok();
        rebuild_snapshot_with(path, scan)?;
        return open_rebuilt_slot(path, volume, saved);
    }
    let arc = Arc::new(Mutex::new(live));
    let watcher = DirWatcher::start(&root_folder, arc.clone()).ok();
    Ok(IndexSlot { live: arc, path: path.to_path_buf(), volume, root, caught_up: ok, rebuilt: false, _watcher: watcher })
}

fn status_from_slot(slot: &IndexSlot) -> VolumeStatus {
    // Health opens files read-only and takes no lock on the live slot; the
    // delta counters come from the slot itself, so the watcher is never
    // raced or blocked.
    let h = index_health(&slot.path);
    let (delta_records, delta_bytes, needs_rebuild, root) = match slot.live.lock() {
        Ok(g) => {
            let st = g.stats();
            (
                st.delta_records,
                h.delta_bytes.max(st.delta_bytes),
                st.needs_rebuild || st.delta_errors > 0,
                slot.root.clone(),
            )
        }
        Err(_) => (0, h.delta_bytes, true, slot.root.clone()),
    };
    VolumeStatus {
        volume: slot.volume.clone(),
        root,
        path: slot.path.to_string_lossy().to_string(),
        ok: h.ok,
        version: h.version,
        entries: h.entries,
        folders: h.folders,
        names: h.names,
        built_unix: h.built_unix,
        base_bytes: h.base_bytes,
        delta_bytes,
        delta_records,
        needs_rebuild,
        caught_up: slot.caught_up,
        watcher: slot._watcher.is_some(),
        rebuilt: slot.rebuilt,
        error: h.error,
    }
}

fn status_from_health(h: &coredir_index::IndexHealth) -> VolumeStatus {
    VolumeStatus {
        volume: h.volume.clone(),
        root: h.root.clone(),
        path: h.path.to_string_lossy().to_string(),
        ok: h.ok,
        version: h.version,
        entries: h.entries,
        folders: h.folders,
        names: h.names,
        built_unix: h.built_unix,
        base_bytes: h.base_bytes,
        delta_bytes: h.delta_bytes,
        delta_records: h.delta_records,
        needs_rebuild: h.needs_rebuild,
        caught_up: false,
        watcher: false,
        rebuilt: false,
        error: h.error.clone(),
    }
}

/// Build a status list: the open slots first, then snapshot files in the
/// index folder that are not open (bad or unreadable ones).
fn collect_volumes(slots: &[IndexSlot], local: &Path, fixed_file: bool) -> Vec<VolumeStatus> {
    let mut volumes: Vec<VolumeStatus> = slots.iter().map(status_from_slot).collect();
    if !fixed_file {
        for h in index_dir_report(&local.join("index")) {
            if slots.iter().any(|s| s.path == h.path) {
                continue;
            }
            volumes.push(status_from_health(&h));
        }
    }
    volumes.sort_by(|a, b| a.volume.cmp(&b.volume).then_with(|| a.path.cmp(&b.path)));
    volumes
}

struct StartupState {
    slots: Vec<IndexSlot>,
    volumes: Vec<VolumeStatus>,
    /// No snapshot files exist yet: the first query may build one.
    lazy_build: bool,
    error: Option<String>,
}

fn startup_indexes(env_file: Option<PathBuf>, local: &Path, scan: &ScanOptions) -> StartupState {
    let mut slots: Vec<IndexSlot> = Vec::new();
    let mut volumes: Vec<VolumeStatus> = Vec::new();
    let mut error: Option<String> = None;
    let mut lazy_build = false;
    if let Some(file) = env_file {
        let volume = volume_of_path(&file);
        // Fixed bench snapshot: no USN catch-up and no watch on a real volume.
        match LiveIndex::open(&file) {
            Ok(live) => {
                let root = live.root().to_string();
                let slot = IndexSlot {
                    live: Arc::new(Mutex::new(live)),
                    path: file.clone(),
                    volume,
                    root,
                    caught_up: false,
                    rebuilt: false,
                    _watcher: None,
                };
                volumes.push(status_from_slot(&slot));
                slots.push(slot);
            }
            Err(e) => {
                let h = index_health(&file);
                let mut v = status_from_health(&h);
                v.volume = volume;
                v.ok = false;
                if v.error.is_none() {
                    v.error = Some(e.clone());
                }
                volumes.push(v);
                error = Some(e);
            }
        }
    } else {
        let idx_dir = local.join("index");
        let report = index_dir_report(&idx_dir);
        if report.is_empty() {
            lazy_build = true;
        }
        for h in report {
            match open_live_slot(&h.path, h.volume.clone(), scan) {
                Ok(slot) => {
                    volumes.push(status_from_slot(&slot));
                    slots.push(slot);
                }
                Err(e) => {
                    let mut v = status_from_health(&h);
                    v.ok = false;
                    if v.error.is_none() {
                        v.error = Some(e.clone());
                    }
                    volumes.push(v);
                    error = Some(format!("{}: {e}", h.volume));
                }
            }
        }
    }
    volumes.sort_by(|a, b| a.volume.cmp(&b.volume).then_with(|| a.path.cmp(&b.path)));
    StartupState { slots, volumes, lazy_build, error }
}

/// Build a fresh snapshot for the drive of `root_hint` (first search with no
/// snapshot yet) and keep it live.
fn build_lazy(slots: &mut Vec<IndexSlot>, root_hint: Option<&str>, local: &Path, scan: &ScanOptions) -> Result<(), String> {
    let hint = root_hint.unwrap_or("C:\\");
    let root = drive_root(hint).ok_or_else(|| format!("cannot find the drive of {hint}"))?;
    let idx_dir = local.join("index");
    std::fs::create_dir_all(&idx_dir).map_err(|e| format!("create {}: {e}", idx_dir.display()))?;
    let path = idx_dir.join(format!("{}.cdix", volume_file_name(&root)));
    // Save the USN position before the scan; the catch-up after the scan
    // picks up changes made while the snapshot was being built.
    let saved = usn_journal_info(&root).ok();
    let root_text = format!("{}\\", root.display());
    rebuild_from_root_with(&path, &root, &root_text, scan)?;
    let slot = open_rebuilt_slot(&path, volume_file_name(&root), saved)?;
    slots.push(slot);
    Ok(())
}

/// Replace or add one snapshot slot after a rebuild: the snapshot is current
/// as of the scan start. The saved USN position (taken before the scan) is
/// written to the delta, the watch starts, and the catch-up applies every
/// change made from the saved position to now.
fn open_rebuilt_slot(
    path: &Path,
    volume: String,
    saved: Option<UsnInfo>,
) -> Result<IndexSlot, String> {
    let mut live = LiveIndex::open(path)?;
    let root = live.root().to_string();
    let root_folder = PathBuf::from(&root);
    if let Some(info) = &saved {
        live.set_usn_cursor(info.journal_id, info.next_usn)
            .map_err(|e| format!("save USN cursor: {e}"))?;
    }
    let arc = Arc::new(Mutex::new(live));
    let watcher = DirWatcher::start(&root_folder, arc.clone()).ok();
    let mut caught_up = saved.is_none();
    if saved.is_some() {
        if let Ok(mut guard) = arc.lock() {
            match catch_up_usn(&mut guard, &root_folder) {
                Ok(us) if !us.rebuild_needed => caught_up = true,
                Ok(_) => {}
                Err(_) => guard.mark_rebuild(),
            }
        }
    }
    Ok(IndexSlot { live: arc, path: path.to_path_buf(), volume, root, caught_up, rebuilt: true, _watcher: watcher })
}

/// Rebuild the snapshot at `path` from its own root, keeping live changes:
/// the USN position is saved before the scan and applied after it.
fn rebuild_slot(path: &Path, volume: String, scan: &ScanOptions) -> Result<IndexSlot, String> {
    let root_text = root_of_snapshot(path)?;
    let saved = usn_journal_info(Path::new(&root_text)).ok();
    rebuild_snapshot_with(path, scan)?;
    open_rebuilt_slot(path, volume, saved)
}

/// Merge folder matches from all open volumes, one candidate per volume per
/// round (round-robin), so a volume with many matches cannot push another
/// volume out of the list. Name-prefix matches come before substring matches.
fn merge_completions(parts: &[FolderMatches], limit: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for group in 0..2 {
        let mut idx = vec![0usize; parts.len()];
        loop {
            let mut advanced = false;
            for (pi, part) in parts.iter().enumerate() {
                let list = if group == 0 { &part.prefix } else { &part.substring };
                while idx[pi] < list.len() {
                    let p = &list[idx[pi]];
                    idx[pi] += 1;
                    advanced = true;
                    if out.len() >= limit {
                        return out;
                    }
                    if seen.insert(p.to_ascii_lowercase()) {
                        out.push(p.clone());
                        break;
                    }
                }
            }
            if !advanced {
                break;
            }
        }
    }
    out
}

/// Folder completion across every open index: name/prefix matches from all
/// volumes first, then substring matches from all volumes (D-097).
fn run_complete(slots: &[IndexSlot], text: &str, limit: usize) -> (Vec<String>, f64, Option<String>) {
    let mut parts: Vec<FolderMatches> = Vec::new();
    let mut worst = 0.0f64;
    for slot in slots {
        let Ok(g) = slot.live.lock() else {
            return (Vec::new(), worst, Some("search index lock poisoned".into()));
        };
        let t0 = Instant::now();
        let m = g.complete_folders(text, limit);
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        if ms > worst {
            worst = ms;
        }
        parts.push(m);
    }
    (merge_completions(&parts, limit), worst, None)
}

/// Merge hits from all open volumes round-robin (one hit per volume per
/// round), dropping duplicate paths (ASCII case-insensitive). Every volume
/// stays visible even when another one has more matches than the limit.
fn merge_hits(parts: Vec<Vec<SearchHit>>, limit: usize) -> Vec<SearchHit> {
    let mut out: Vec<SearchHit> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut idx = vec![0usize; parts.len()];
    loop {
        let mut advanced = false;
        for (pi, part) in parts.iter().enumerate() {
            while idx[pi] < part.len() {
                let h = &part[idx[pi]];
                idx[pi] += 1;
                advanced = true;
                if out.len() >= limit {
                    return out;
                }
                if seen.insert(h.path.to_ascii_lowercase()) {
                    out.push(h.clone());
                    break;
                }
            }
        }
        if !advanced {
            break;
        }
    }
    out
}

fn run_query(slots: &[IndexSlot], text: &str, limit: usize) -> (Vec<SearchHit>, f64, Option<String>) {
    let mut parts: Vec<Vec<SearchHit>> = Vec::new();
    let mut query_ms = 0.0f64;
    let mut error: Option<String> = None;
    for slot in slots {
        let Ok(g) = slot.live.lock() else {
            error = Some("search index lock poisoned".into());
            break;
        };
        let t0 = Instant::now();
        let res = g.search(text, limit);
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        if ms > query_ms {
            query_ms = ms;
        }
        match res {
            Ok(part) => parts.push(
                part.into_iter()
                    .map(|h| SearchHit {
                        name: h.name,
                        path: h.path,
                        size: h.size,
                        mtime: h.mtime,
                        attrs: h.attrs,
                    })
                    .collect(),
            ),
            Err(e) => {
                error = Some(e);
                break;
            }
        }
    }
    (merge_hits(parts, limit), query_ms, error)
}

/// Rebuild the named volume, or every snapshot when `volume` is `None`.
/// Returns the number of rebuilt snapshots and an error text when any
/// rebuild failed. Snapshots are replaced atomically; the old mapping stays
/// readable while the new one is written.
fn rebuild_indexes(
    slots: &mut Vec<IndexSlot>,
    volume: Option<&str>,
    local: &Path,
    fixed_file: bool,
    scan: &ScanOptions,
) -> (usize, Option<String>) {
    let mut targets: Vec<(PathBuf, String)> = Vec::new();
    if let Some(v) = volume {
        let v = v.trim().trim_end_matches(':').to_ascii_uppercase();
        if v.len() != 1 || !v.as_bytes()[0].is_ascii_alphabetic() {
            return (0, Some(format!("bad volume '{v}' (use one drive letter, for example D)")));
        }
        if let Some(s) = slots.iter().find(|s| s.volume.eq_ignore_ascii_case(&v)) {
            targets.push((s.path.clone(), s.volume.clone()));
        } else {
            targets.push((local.join("index").join(format!("{v}.cdix")), v));
        }
    } else {
        for s in slots.iter() {
            targets.push((s.path.clone(), s.volume.clone()));
        }
        if !fixed_file {
            for h in index_dir_report(&local.join("index")) {
                if !targets.iter().any(|(p, _)| p == &h.path) {
                    targets.push((h.path.clone(), h.volume.clone()));
                }
            }
        }
    }
    if targets.is_empty() {
        return (0, Some("no index snapshot to rebuild".into()));
    }
    let mut rebuilt = 0usize;
    let mut errors: Vec<String> = Vec::new();
    for (path, vol) in targets {
        let res = (|| -> Result<(), String> {
            let slot = rebuild_slot(&path, vol.clone(), scan)?;
            if let Some(pos) = slots.iter().position(|s| s.path == path) {
                slots[pos] = slot;
            } else {
                slots.push(slot);
            }
            Ok(())
        })();
        match res {
            Ok(()) => rebuilt += 1,
            Err(e) => errors.push(format!("{vol}: {e}")),
        }
    }
    let err = if errors.is_empty() { None } else { Some(errors.join("; ")) };
    (rebuilt, err)
}

#[allow(clippy::too_many_arguments)]
fn make_report(
    slots: &[IndexSlot],
    local: &Path,
    fixed_file: bool,
    mode: &str,
    startup_ms: f64,
    ms: f64,
    rebuilt: bool,
    rebuild_ok: bool,
    rebuilt_count: usize,
    error: Option<String>,
) -> IndexReport {
    let volumes = collect_volumes(slots, local, fixed_file);
    IndexReport {
        ready: true,
        startup_ms,
        mode: mode.to_string(),
        ms,
        volumes,
        error,
        rebuilt,
        rebuild_ok,
        rebuilt_count,
    }
}

/// Convert Unix seconds (the content helper `mtime`) to Windows FILETIME
/// (100 ns intervals since 1601-01-01), which the row arena and the date
/// formatter expect: seconds * 10,000,000 + 116,444,736,000,000,000.
fn unix_secs_to_filetime(secs: u64) -> u64 {
    const EPOCH_DIFF_100NS: u64 = 116_444_736_000_000_000;
    secs.saturating_mul(10_000_000).saturating_add(EPOCH_DIFF_100NS)
}

/// Parse one content helper `SEARCH` reply into search hits for the result
/// list. Helper errors become a `Search error: ...` line in the search box.
fn parse_content_search(reply: &str) -> (Vec<SearchHit>, f64, Option<String>) {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(reply) else {
        return (Vec::new(), 0.0, Some("Search error: bad content helper reply".into()));
    };
    let ms = v.get("ms").and_then(|x| x.as_f64()).unwrap_or(0.0);
    if v.get("ok").and_then(|x| x.as_bool()) != Some(true) {
        let msg = v
            .get("error")
            .and_then(|x| x.as_str())
            .unwrap_or("content search failed");
        return (Vec::new(), ms, Some(format!("Search error: {msg}")));
    }
    let mut hits = Vec::new();
    if let Some(arr) = v.get("hits").and_then(|x| x.as_array()) {
        for h in arr {
            let path = h.get("path").and_then(|x| x.as_str()).unwrap_or_default().to_string();
            if path.is_empty() {
                continue;
            }
            let name = h
                .get("name")
                .and_then(|x| x.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| {
                    Path::new(&path)
                        .file_name()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default()
                });
            hits.push(SearchHit {
                name,
                path,
                size: h.get("size").and_then(|x| x.as_u64()).unwrap_or(0),
                mtime: unix_secs_to_filetime(h.get("mtime").and_then(|x| x.as_u64()).unwrap_or(0)),
                attrs: 0x80,
            });
        }
    }
    (hits, ms, None)
}

/// Search worker: owns the index snapshots, runs queries, folder
/// completion, health reports and rebuilds off the UI thread, and posts
/// `WM_APP_SEARCH` (query results) or `WM_APP_INDEX` (completion and index
/// events) when something is ready.
pub fn spawn_search_worker(
    hwnd: HWND,
    local_dir: PathBuf,
    _root_hint: Option<String>,
    index_options: Arc<Mutex<ScanOptions>>,
    p3: Arc<P3State>,
) -> (Sender<SearchJob>, Receiver<SearchDone>, Receiver<WorkerEvent>) {
    let (job_tx, job_rx) = std::sync::mpsc::channel::<SearchJob>();
    let (done_tx, done_rx) = std::sync::mpsc::channel::<SearchDone>();
    let (event_tx, event_rx) = std::sync::mpsc::channel::<WorkerEvent>();
    let bits = hwnd.0 as isize;
    let _ = std::thread::Builder::new().name("search".into()).spawn(move || {
        let env_file: Option<PathBuf> = std::env::var_os("COREDIR_INDEX_FILE").map(PathBuf::from);
        let fixed_file = env_file.is_some();
        let scan_now = |o: &Arc<Mutex<ScanOptions>>| -> ScanOptions {
            o.lock().map(|g| g.clone()).unwrap_or_default()
        };
        let t0 = Instant::now();
        let start = startup_indexes(env_file, &local_dir, &scan_now(&index_options));
        let startup_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let mut slots = start.slots;
        let mut lazy_build = start.lazy_build;
        let mut lazy_error = start.error;
        let startup_report = IndexReport {
            ready: true,
            startup_ms,
            mode: "startup".into(),
            ms: startup_ms,
            volumes: start.volumes,
            error: lazy_error.clone(),
            rebuilt: false,
            rebuild_ok: true,
            rebuilt_count: 0,
        };
        if event_tx.send(WorkerEvent::Index { report: startup_report, request: false }).is_ok() {
            post_msg(bits, WM_APP_INDEX, 0, 0);
        }
        while let Ok(job) = job_rx.recv() {
            match job {
                SearchJob::Query { gen, text, limit, root_hint } => {
                    let mut error: Option<String> = None;
                    if slots.is_empty() && lazy_build {
                        lazy_build = false;
                        match build_lazy(&mut slots, root_hint.as_deref(), &local_dir, &scan_now(&index_options)) {
                            Ok(()) => {
                                lazy_error = None;
                                let report = make_report(&slots, &local_dir, fixed_file, "startup", startup_ms, 0.0, false, true, 0, None);
                                if event_tx.send(WorkerEvent::Index { report, request: false }).is_ok() {
                                    post_msg(bits, WM_APP_INDEX, 0, 0);
                                }
                            }
                            Err(e) => {
                                lazy_error = Some(e.clone());
                                error = Some(e);
                            }
                        }
                    }
                    if error.is_none() && slots.is_empty() {
                        error = lazy_error.clone();
                    }
                    let (hits, query_ms, qerr) = if error.is_none() {
                        run_query(&slots, &text, limit)
                    } else {
                        (Vec::new(), 0.0, None)
                    };
                    if error.is_none() {
                        error = qerr;
                    }
                    let done = SearchDone { gen, text, hits, query_ms, error };
                    if done_tx.send(done).is_ok() {
                        post_msg(bits, WM_APP_SEARCH, 0, 0);
                    }
                }
                SearchJob::ContentQuery { gen, text, query } => {
                    let reply = p3.execute(&local_dir, P3Cmd::ContentSearch(query));
                    let (hits, query_ms, error) = parse_content_search(&reply);
                    let done = SearchDone { gen, text, hits, query_ms, error };
                    if done_tx.send(done).is_ok() {
                        post_msg(bits, WM_APP_SEARCH, 0, 0);
                    }
                }
                SearchJob::Complete { gen, text, limit } => {
                    let (suggestions, query_ms, mut error) = run_complete(&slots, &text, limit);
                    if error.is_none() && slots.is_empty() {
                        error = lazy_error.clone();
                    }
                    let done = CompleteDone { gen, text, suggestions, query_ms, error };
                    if event_tx.send(WorkerEvent::Complete(done)).is_ok() {
                        post_msg(bits, WM_APP_INDEX, 0, 0);
                    }
                }
                SearchJob::Health => {
                    let t = Instant::now();
                    let mut report = make_report(&slots, &local_dir, fixed_file, "health", startup_ms, 0.0, false, true, 0, None);
                    report.ms = t.elapsed().as_secs_f64() * 1000.0;
                    if event_tx.send(WorkerEvent::Index { report, request: true }).is_ok() {
                        post_msg(bits, WM_APP_INDEX, 0, 0);
                    }
                }
                SearchJob::Rebuild { volume } => {
                    let t = Instant::now();
                    let (count, err) = rebuild_indexes(&mut slots, volume.as_deref(), &local_dir, fixed_file, &scan_now(&index_options));
                    let ok = err.is_none() && count > 0;
                    let mut report = make_report(&slots, &local_dir, fixed_file, "rebuild", startup_ms, 0.0, true, ok, count, err);
                    report.ms = t.elapsed().as_secs_f64() * 1000.0;
                    if event_tx.send(WorkerEvent::Index { report, request: true }).is_ok() {
                        post_msg(bits, WM_APP_INDEX, 0, 0);
                    }
                }
            }
            // Delta compaction: when a live slot asks for a rebuild (the delta
            // reached 50,000 records or 4 MB, a folder was renamed, or the
            // watch/catch-up found an overflow), rebuild it here off the UI
            // thread and reopen it live.
            if !fixed_file {
                let scan = scan_now(&index_options);
                let mut compacted = false;
                for i in 0..slots.len() {
                    let need = match slots[i].live.lock() {
                        Ok(g) => {
                            let st = g.stats();
                            st.needs_rebuild || st.delta_errors > 0
                        }
                        Err(_) => true,
                    };
                    if need {
                        if let Ok(slot) = rebuild_slot(&slots[i].path, slots[i].volume.clone(), &scan) {
                            slots[i] = slot;
                            compacted = true;
                        }
                    }
                }
                if compacted {
                    let report = make_report(&slots, &local_dir, fixed_file, "compact", startup_ms, 0.0, false, true, 0, None);
                    if event_tx.send(WorkerEvent::Index { report, request: false }).is_ok() {
                        post_msg(bits, WM_APP_INDEX, 0, 0);
                    }
                }
            }
        }
    });
    (job_tx, done_rx, event_rx)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "coredir-search-test-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn history_and_pins_round_trip() {
        let dir = temp_dir("store");
        let mut s = SearchStore::load(&dir);
        assert!(s.history.is_empty() && s.pins.is_empty());
        assert!(s.record("report ext:pdf"));
        assert!(s.record("meeting kind:document"));
        assert!(s.record("report ext:pdf")); // moved to the front, not repeated
        assert_eq!(s.history, ["report ext:pdf", "meeting kind:document"]);
        assert!(!s.record("   "));
        assert!(s.toggle_pin("report ext:pdf"));
        assert!(s.is_pinned("REPORT EXT:PDF"));
        assert_eq!(s.pins, ["report ext:pdf"]);
        s.save(&dir);
        let loaded = SearchStore::load(&dir);
        assert_eq!(loaded, s);
        // Unpin removes it; a second pin adds another.
        assert!(!s.toggle_pin("report ext:pdf"));
        assert!(!s.is_pinned("report ext:pdf"));
        assert!(s.toggle_pin("from:docs"));
        assert_eq!(s.pins, ["from:docs"]);
        // History cap.
        for i in 0..30 {
            s.record(&format!("q{i}"));
        }
        assert_eq!(s.history.len(), SEARCH_HISTORY_CAP);
        assert_eq!(s.history[0], "q29");
        s.clear_history();
        assert!(s.history.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn suggestions_order_filter_and_clear_row() {
        let mut s = SearchStore::default();
        assert!(s.suggestions("").is_empty());
        s.record("report ext:pdf");
        s.record("meeting size:>10mb");
        s.toggle_pin("meeting size:>10mb");
        let all = s.suggestions("");
        // Pinned first, then history without the pinned duplicate, then clear.
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].kind, SuggestionKind::Pin);
        assert_eq!(all[0].query, "meeting size:>10mb");
        assert!(all[0].label.starts_with('\u{2605}'));
        assert_eq!(all[1].kind, SuggestionKind::History);
        assert_eq!(all[1].query, "report ext:pdf");
        assert_eq!(all[2].kind, SuggestionKind::ClearHistory);
        assert_eq!(all[2].label, CLEAR_HISTORY_LABEL);
        // Filter by the typed text (ASCII case-insensitive).
        let rep = s.suggestions("REP");
        assert_eq!(rep.len(), 2);
        assert_eq!(rep[0].query, "report ext:pdf");
        assert_eq!(rep[1].kind, SuggestionKind::ClearHistory);
        let none = s.suggestions("zzz");
        assert_eq!(none.len(), 1);
        assert_eq!(none[0].kind, SuggestionKind::ClearHistory);
        s.clear_history();
        assert!(s.suggestions("").iter().all(|x| x.kind == SuggestionKind::Pin));
    }

    #[test]
    fn drive_roots_and_volume_names() {
        assert_eq!(drive_root("D:\\work\\sub"), Some(PathBuf::from("D:\\")));
        assert_eq!(drive_root("c:/x"), Some(PathBuf::from("C:\\")));
        assert_eq!(drive_root("\\\\server\\share"), None);
        assert_eq!(drive_root("relative"), None);
        assert_eq!(volume_file_name(Path::new("D:\\")), "D");
        assert_eq!(volume_of_path(Path::new("C:\\x\\d.cdix")), "D");
    }

    #[test]
    fn completions_merge_prefixes_across_volumes_before_substrings() {
        let a = FolderMatches {
            prefix: vec!["D:\\docs\\report".into()],
            substring: vec!["D:\\old-report".into()],
        };
        let b = FolderMatches {
            prefix: vec!["E:\\reports".into(), "D:\\DOCS\\REPORT".into()],
            substring: vec!["E:\\my-report".into()],
        };
        let out = merge_completions(&[a.clone(), b.clone()], 8);
        assert_eq!(
            out,
            vec!["D:\\docs\\report", "E:\\reports", "D:\\old-report", "E:\\my-report"]
        );
        // Duplicates (ASCII case) are dropped and the limit applies.
        let out3 = merge_completions(&[a, b], 3);
        assert_eq!(out3.len(), 3);
        assert_eq!(out3[2], "D:\\old-report");
    }

    #[test]
    fn every_volume_stays_visible_when_another_fills_the_limit() {
        // Completion: volume D has many prefixes, volume E has one; the
        // round-robin merge must still show E in a short list.
        let d = FolderMatches {
            prefix: (0..20).map(|i| format!("D:\\docs\\report-{i:02}")).collect(),
            substring: Vec::new(),
        };
        let e = FolderMatches { prefix: vec!["E:\\reports".into()], substring: Vec::new() };
        let out = merge_completions(&[d.clone(), e.clone()], 4);
        assert_eq!(out.len(), 4);
        assert!(out.contains(&"E:\\reports".to_string()), "{out:?}");
        assert_eq!(out[0], "D:\\docs\\report-00");
        assert_eq!(out[1], "E:\\reports");

        // Search hits: D has 5 hits, E has 2; a limit of 4 alternates D/E.
        let hit = |path: &str| SearchHit {
            name: path.rsplit('\\').next().unwrap_or(path).to_string(),
            path: path.to_string(),
            size: 0,
            mtime: 0,
            attrs: 0,
        };
        let d_hits: Vec<SearchHit> = (0..5).map(|i| hit(&format!("D:\\work\\file-{i}.txt"))).collect();
        let e_hits: Vec<SearchHit> = (0..2).map(|i| hit(&format!("E:\\work\\file-{i}.txt"))).collect();
        let merged = merge_hits(vec![d_hits, e_hits], 4);
        let paths: Vec<&str> = merged.iter().map(|h| h.path.as_str()).collect();
        assert_eq!(
            paths,
            ["D:\\work\\file-0.txt", "E:\\work\\file-0.txt", "D:\\work\\file-1.txt", "E:\\work\\file-1.txt"]
        );
        // Duplicate paths are dropped; the limit still holds.
        let dup = vec![hit("D:\\a.txt"), hit("D:\\A.TXT"), hit("D:\\b.txt")];
        let merged2 = merge_hits(vec![dup, vec![hit("D:\\b.txt")]], 10);
        assert_eq!(merged2.len(), 2);
    }

    #[test]
    fn content_search_reply_becomes_result_hits_or_an_error() {
        let ok = r#"{"kind":"search","ok":true,"total":2,"ms":1.5,"hits":[{"path":"D:\\docs\\plan.txt","name":"plan.txt","size":12,"mtime":34,"score":1.0}]}"#;
        let (hits, ms, err) = parse_content_search(ok);
        assert_eq!(err, None);
        assert!((ms - 1.5).abs() < 1e-9);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].path, "D:\\docs\\plan.txt");
        assert_eq!(hits[0].name, "plan.txt");
        assert_eq!(hits[0].size, 12);
        assert_eq!(hits[0].mtime, 116_444_736_340_000_000, "34 Unix seconds as FILETIME");
        assert_eq!(unix_secs_to_filetime(0), 116_444_736_000_000_000);
        assert_eq!(unix_secs_to_filetime(1_700_000_000), 133_444_736_000_000_000);
        assert_eq!(unix_secs_to_filetime(u64::MAX), u64::MAX, "saturates, never wraps");
        let bad = r#"{"kind":"search","ok":false,"error":"no content index in D:\\x"}"#;
        let (hits, _, err) = parse_content_search(bad);
        assert!(hits.is_empty());
        assert_eq!(err.as_deref(), Some("Search error: no content index in D:\\x"));
        let (hits, _, err) = parse_content_search("not json");
        assert!(hits.is_empty());
        assert!(err.unwrap().starts_with("Search error:"));
    }
}
