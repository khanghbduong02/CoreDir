//! CoreDir sync and backup jobs (Phase 3D).
//!
//! The job engine lives in the manager process and shares the Phase 1 copy
//! rules: data is copied to `<name>.coredir-part` and renamed in one step,
//! finished files are never copied again after a stop, and the modified time
//! is kept. Three job kinds are built:
//!
//! * `Mirror` — one-way source -> target: copy new/changed files, delete
//!   target files that are not in the source. A mirror never deletes more
//!   than `max_delete_fraction` (default 20 %) of the target files in one run
//!   without `allow_mass_delete`; it stops with `needs_confirm` instead.
//! * `Twoway` — newest modified time wins; equal times with different
//!   content leave both originals in place and add conflict copies.
//! * `Backup` — copy new/changed files, keep the previous target content
//!   under `<target>\.coredir-versions\<rel>\<unix>-<size>` before an
//!   overwrite, and keep target files whose source disappeared.
//!
//! Safety rules: a target inside the source is rejected; the target volume is
//! checked by volume id (not by drive letter) when `target_volume` is set;
//! open files that cannot be read are skipped with a warning (no VSS snapshot
//! is taken in this build). A per-job state log makes a second run skip
//! finished files; every run appends one line per action to `<dir>\<id>.log`.

pub mod schedule;
pub mod watch;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, FileTimes, OpenOptions};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::core::PCWSTR;
use windows::Win32::Storage::FileSystem::GetVolumeNameForVolumeMountPointW;

/// The three job kinds of the plan (milestone 3D).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JobKind {
    Mirror,
    Twoway,
    Backup,
}

impl JobKind {
    pub fn as_str(self) -> &'static str {
        match self {
            JobKind::Mirror => "mirror",
            JobKind::Twoway => "twoway",
            JobKind::Backup => "backup",
        }
    }
}

/// A stored job definition (`jobs.json`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobDef {
    pub id: String,
    pub name: String,
    pub kind: JobKind,
    pub source: String,
    pub target: String,
    /// Volume id (`\\?\Volume{...}\`) the target was chosen on; empty = any.
    #[serde(default)]
    pub target_volume: String,
    /// Verify copies by SHA-256.
    #[serde(default)]
    pub verify: bool,
    /// Schedule text (see `schedule`): `off`, `daily HH:MM`, `weekly D HH:MM`
    /// (UTC) or `change`.
    #[serde(default)]
    pub schedule: String,
}

/// Options for one run (not stored).
#[derive(Clone, Debug, PartialEq)]
pub struct JobOptions {
    pub dry_run: bool,
    pub allow_mass_delete: bool,
    pub verify: bool,
    pub max_delete_fraction: f64,
}

impl Default for JobOptions {
    fn default() -> Self {
        Self {
            dry_run: false,
            allow_mass_delete: false,
            verify: false,
            max_delete_fraction: 0.2,
        }
    }
}

/// Result of one job run.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobReport {
    pub ok: bool,
    pub needs_confirm: bool,
    pub copied: usize,
    pub skipped: usize,
    pub deleted: usize,
    pub failed: usize,
    pub bytes_copied: u64,
    pub verify_failed: usize,
    pub delete_count: usize,
    pub delete_bytes: u64,
    pub open_skipped: Vec<String>,
    pub ms: u64,
    pub log_path: String,
    pub warnings: Vec<String>,
}

// ---------------------------------------------------------------------------
// Path and volume helpers

fn lexical_absolute(p: &Path) -> PathBuf {
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(p)
    };
    let mut out = PathBuf::new();
    for c in abs.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Lowercase text form with `\` separators and no trailing separator, used
/// only for case-insensitive `inside` checks on Windows.
fn norm_lower(p: &Path) -> String {
    lexical_absolute(p)
        .to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

fn is_inside(child: &Path, parent: &Path) -> bool {
    let c = norm_lower(child);
    let p = norm_lower(parent);
    c == p || c.starts_with(&format!("{p}\\"))
}

fn drive_root(path: &Path) -> Result<String, String> {
    let abs = lexical_absolute(path);
    match abs.components().next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            std::path::Prefix::Disk(d) | std::path::Prefix::VerbatimDisk(d) => {
                Ok(format!("{}:\\", (d as char).to_ascii_uppercase()))
            }
            _ => Err(format!("not a drive path: {}", path.display())),
        },
        _ => Err(format!("not an absolute drive path: {}", path.display())),
    }
}

fn volume_id_of_root(root: &str) -> Result<String, String> {
    let wide: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
    let mut buf = [0u16; 128];
    unsafe {
        GetVolumeNameForVolumeMountPointW(PCWSTR(wide.as_ptr()), &mut buf)
            .map_err(|e| format!("volume id for {root}: {e}"))?;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Ok(String::from_utf16_lossy(&buf[..len]))
}

/// Volume id of the volume that holds `path`, e.g. `\\?\Volume{...}\`.
pub fn volume_id(path: &Path) -> Result<String, String> {
    let root = drive_root(path)?;
    volume_id_of_root(&root)
}

/// Current drive root of a volume id, found by checking drive letters A..Z.
pub fn resolve_volume(id: &str) -> Option<PathBuf> {
    if id.is_empty() {
        return None;
    }
    for c in b'A'..=b'Z' {
        let root = format!("{}:\\", c as char);
        if let Ok(found) = volume_id_of_root(&root) {
            if found.eq_ignore_ascii_case(id) {
                return Some(PathBuf::from(root));
            }
        }
    }
    None
}

/// Map the job target onto the current drive letter of its stored volume id
/// when the drive letter moved. Returns `None` when the target has no drive
/// prefix or the volume is not mounted.
pub fn remap_target(def: &JobDef) -> Option<String> {
    if def.target_volume.is_empty() {
        return Some(def.target.clone());
    }
    let new_root = resolve_volume(&def.target_volume)?;
    let t = &def.target;
    let bytes = t.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' {
        let rest = t[2..].trim_start_matches(['\\', '/']);
        let mut p = new_root.to_string_lossy().into_owned();
        if !p.ends_with('\\') {
            p.push('\\');
        }
        p.push_str(rest);
        Some(p)
    } else {
        None
    }
}

/// The target to use for this run: the stored path when its volume id
/// matches, the remapped path when the drive letter moved, else an error.
fn effective_target(def: &JobDef, target: &Path) -> Result<PathBuf, String> {
    if def.target_volume.is_empty() {
        return Ok(target.to_path_buf());
    }
    let actual = volume_id(target)?;
    if actual.eq_ignore_ascii_case(&def.target_volume) {
        return Ok(target.to_path_buf());
    }
    if let Some(remapped) = remap_target(def) {
        let p = PathBuf::from(&remapped);
        if let Ok(a2) = volume_id(&p) {
            if a2.eq_ignore_ascii_case(&def.target_volume) {
                return Ok(p);
            }
        }
    }
    Err(format!(
        "target volume mismatch: job expects {} but {} is on {}",
        def.target_volume,
        target.display(),
        actual
    ))
}

fn safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

// ---------------------------------------------------------------------------
// Job storage

fn jobs_file(dir: &Path) -> PathBuf {
    dir.join("jobs.json")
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

/// Load all job definitions from `<dir>\jobs.json`. A missing file is an
/// empty list; a bad file is an error.
pub fn load_jobs(dir: &Path) -> Result<Vec<JobDef>, String> {
    let p = jobs_file(dir);
    match fs::read(&p) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", p.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("read {}: {e}", p.display())),
    }
}

/// Add or replace a job by id. An empty id gets the next free `job-N` id.
pub fn save_job(dir: &Path, def: &JobDef) -> Result<JobDef, String> {
    let mut jobs = load_jobs(dir)?;
    let mut d = def.clone();
    if d.id.trim().is_empty() {
        let mut n = 1u64;
        loop {
            let cand = format!("job-{n}");
            if !jobs.iter().any(|j| j.id == cand) {
                d.id = cand;
                break;
            }
            n += 1;
        }
    }
    if !safe_id(&d.id) {
        return Err(format!("invalid job id: {}", d.id));
    }
    d.schedule = schedule::normalize_schedule(&d.schedule)?;
    if let Some(pos) = jobs.iter().position(|j| j.id == d.id) {
        jobs[pos] = d.clone();
    } else {
        jobs.push(d.clone());
    }
    let json = serde_json::to_vec_pretty(&jobs).map_err(|e| e.to_string())?;
    write_atomic(&jobs_file(dir), &json)?;
    Ok(d)
}

/// Remove a job by id. Returns false when no job has this id.
pub fn delete_job(dir: &Path, id: &str) -> Result<bool, String> {
    let mut jobs = load_jobs(dir)?;
    let before = jobs.len();
    jobs.retain(|j| j.id != id);
    if jobs.len() == before {
        return Ok(false);
    }
    let json = serde_json::to_vec_pretty(&jobs).map_err(|e| e.to_string())?;
    write_atomic(&jobs_file(dir), &json)?;
    Ok(true)
}

/// The report of the last non-dry run of a job, when one was saved.
pub fn last_report(dir: &Path, id: &str) -> Option<JobReport> {
    if !safe_id(id) {
        return None;
    }
    let p = dir.join("state").join(format!("{id}-report.json"));
    let bytes = fs::read(p).ok()?;
    serde_json::from_slice(&bytes).ok()
}

// ---------------------------------------------------------------------------
// State, log and report files

fn state_file(dir: &Path, id: &str) -> PathBuf {
    dir.join("state").join(format!("{id}.log"))
}

fn log_file(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.log"))
}

fn load_state(dir: &Path, id: &str) -> BTreeMap<String, (u64, u64)> {
    let mut m = BTreeMap::new();
    if let Ok(text) = fs::read_to_string(state_file(dir, id)) {
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("done ") {
                let mut it = rest.rsplitn(3, ' ');
                let (Some(t), Some(s), Some(rel)) = (it.next(), it.next(), it.next()) else {
                    continue;
                };
                if let (Ok(t), Ok(s)) = (t.parse::<u64>(), s.parse::<u64>()) {
                    if rel.len() <= 1024 {
                        m.insert(rel.to_ascii_lowercase(), (s, t));
                    }
                }
            }
        }
    }
    m
}

fn append_state(dir: &Path, id: &str, rel: &str, size: u64, mtime_ms: u64) -> Result<(), String> {
    let p = state_file(dir, id);
    if let Some(par) = p.parent() {
        fs::create_dir_all(par).map_err(|e| format!("create {}: {e}", par.display()))?;
    }
    let mut f = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&p)
        .map_err(|e| format!("open {}: {e}", p.display()))?;
    writeln!(f, "done {rel} {size} {mtime_ms}").map_err(|e| format!("write {}: {e}", p.display()))?;
    f.flush().map_err(|e| format!("flush {}: {e}", p.display()))
}

fn save_report(dir: &Path, id: &str, report: &JobReport) -> Result<(), String> {
    let p = dir.join("state").join(format!("{id}-report.json"));
    let json = serde_json::to_vec_pretty(report).map_err(|e| e.to_string())?;
    write_atomic(&p, &json)
}

struct RunLog {
    path: PathBuf,
    lines: Vec<String>,
}

impl RunLog {
    fn new(dir: &Path, id: &str) -> Self {
        Self {
            path: log_file(dir, id),
            lines: Vec::new(),
        }
    }
    fn line(&mut self, s: String) {
        self.lines.push(s);
    }
    fn finish(&mut self, summary: &str) {
        self.lines.push(summary.to_string());
        if let Some(par) = self.path.parent() {
            let _ = fs::create_dir_all(par);
        }
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&self.path) {
            for l in &self.lines {
                let _ = writeln!(f, "{l}");
            }
            let _ = f.flush();
        }
    }
}

// ---------------------------------------------------------------------------
// Walking, hashing and copying

#[derive(Clone, Debug)]
struct Entry {
    rel: PathBuf,
    abs: PathBuf,
    size: u64,
    mtime_ms: u64,
}

fn mtime_parts(t: SystemTime) -> (u64, u64) {
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => (d.as_millis() as u64, 0),
        Err(_) => (0, 0),
    }
}

fn walk(root: &Path, out: &mut BTreeMap<String, Entry>, warnings: &mut Vec<String>) -> Result<(), String> {
    if !root.is_dir() {
        return Ok(());
    }
    let mut stack = vec![(root.to_path_buf(), PathBuf::new())];
    while let Some((dir, rel_dir)) = stack.pop() {
        let rd = match fs::read_dir(&dir) {
            Ok(r) => r,
            Err(e) => {
                if dir == root {
                    return Err(format!("read {}: {e}", dir.display()));
                }
                warnings.push(format!("skip {}: {e}", dir.display()));
                continue;
            }
        };
        for ent in rd.flatten() {
            let name = ent.file_name();
            let name_s = name.to_string_lossy();
            if name_s.ends_with(".coredir-part") {
                continue;
            }
            let rel = rel_dir.join(&name);
            let abs = ent.path();
            let Ok(ft) = ent.file_type() else { continue };
            if ft.is_dir() {
                if name_s.eq_ignore_ascii_case(".coredir-versions") {
                    continue;
                }
                stack.push((abs, rel));
            } else if ft.is_file() {
                let Ok(md) = ent.metadata() else { continue };
                let mtime = md.modified().unwrap_or(UNIX_EPOCH);
                let (mtime_ms, _) = mtime_parts(mtime);
                let key = rel.to_string_lossy().to_ascii_lowercase();
                out.insert(
                    key,
                    Entry {
                        rel,
                        abs,
                        size: md.len(),
                        mtime_ms,
                    },
                );
            }
        }
    }
    Ok(())
}

/// True when `a` and `b` are both files with the same bytes.
fn same_content(a: &Path, b: &Path) -> bool {
    match (fs::metadata(a), fs::metadata(b)) {
        (Ok(ma), Ok(mb)) if ma.len() == mb.len() => match (sha256_file(a), sha256_file(b)) {
            (Ok(x), Ok(y)) => x == y,
            _ => false,
        },
        _ => false,
    }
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
    let digest = h.finalize();
    let mut s = String::with_capacity(digest.len() * 2);
    for b in digest {
        s.push_str(&format!("{b:02x}"));
    }
    Ok(s)
}

enum CopyErr {
    Locked(String),
    Verify(String),
    Failed(String),
}

fn classify(e: std::io::Error, src: &Path) -> CopyErr {
    match e.raw_os_error() {
        Some(32) | Some(33) => CopyErr::Locked(format!("{}: {e}", src.display())),
        _ => CopyErr::Failed(format!("{}: {e}", src.display())),
    }
}

fn copy_attempt(src: &Path, dst: &Path, verify: bool) -> Result<(), CopyErr> {
    let md = fs::metadata(src).map_err(|e| classify(e, src))?;
    let mtime = md.modified().ok();
    if let Some(par) = dst.parent() {
        fs::create_dir_all(par).map_err(|e| CopyErr::Failed(format!("create {}: {e}", par.display())))?;
    }
    let file_name = dst
        .file_name()
        .ok_or_else(|| CopyErr::Failed(format!("bad target name: {}", dst.display())))?;
    let mut tmp_name = file_name.to_os_string();
    tmp_name.push(".coredir-part");
    let tmp = dst.with_file_name(tmp_name);
    let res = (|| -> Result<(), CopyErr> {
        fs::copy(src, &tmp).map_err(|e| classify(e, src))?;
        if let Some(t) = mtime {
            let f = OpenOptions::new()
                .write(true)
                .open(&tmp)
                .map_err(|e| CopyErr::Failed(format!("open temp {}: {e}", tmp.display())))?;
            f.set_times(FileTimes::new().set_modified(t))
                .map_err(|e| CopyErr::Failed(format!("set times {}: {e}", tmp.display())))?;
        }
        if verify {
            let a = sha256_file(src).map_err(CopyErr::Failed)?;
            let b = sha256_file(&tmp).map_err(CopyErr::Failed)?;
            if a != b {
                return Err(CopyErr::Verify(format!("verify mismatch: {}", src.display())));
            }
        }
        fs::rename(&tmp, dst).map_err(|e| classify(e, src))?;
        Ok(())
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res
}

/// Copy with up to 3 attempts and short backoff (100 ms, 300 ms). A locked
/// source is not retried here (it is reported as an open file).
fn copy_with_retry(src: &Path, dst: &Path, verify: bool) -> Result<(), CopyErr> {
    let delays = [100u64, 300u64];
    for attempt in 0..3 {
        match copy_attempt(src, dst, verify) {
            Ok(()) => return Ok(()),
            Err(CopyErr::Locked(m)) => return Err(CopyErr::Locked(m)),
            Err(e) => {
                if attempt == 2 {
                    return Err(e);
                }
                std::thread::sleep(Duration::from_millis(delays[attempt]));
            }
        }
    }
    unreachable!()
}

// ---------------------------------------------------------------------------
// Run context

struct Ctx<'a> {
    dir: &'a Path,
    id: &'a str,
    opts: &'a JobOptions,
    verify: bool,
    dry: bool,
    state: BTreeMap<String, (u64, u64)>,
    log: RunLog,
    report: JobReport,
}

fn label(e: &Entry) -> String {
    e.rel.to_string_lossy().into_owned()
}

fn conflict_path(original: &Path, tag: &str) -> PathBuf {
    let stem = original
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = original
        .extension()
        .map(|s| format!(".{}", s.to_string_lossy()))
        .unwrap_or_default();
    original.with_file_name(format!("{stem} (conflict from {tag}){ext}"))
}

impl<'a> Ctx<'a> {
    fn skip_from_state(&self, src: &Entry, dst: &Path) -> bool {
        let key = src.rel.to_string_lossy().to_ascii_lowercase();
        let Some(&(size, mtime_ms)) = self.state.get(&key) else {
            return false;
        };
        if size != src.size || mtime_ms != src.mtime_ms {
            return false;
        }
        match fs::metadata(dst) {
            Ok(md) => {
                let tm = md
                    .modified()
                    .ok()
                    .map(mtime_parts)
                    .map(|(ms, _)| ms)
                    .unwrap_or(u64::MAX);
                md.len() == src.size && tm == src.mtime_ms
            }
            Err(_) => false,
        }
    }

    fn mark_skipped(&mut self, e: &Entry) {
        self.report.skipped += 1;
        self.log.line(format!("skip {}", label(e)));
    }

    /// Copy one file into place. `src` is the file on disk; `tag` is the
    /// relative path written to the state log.
    fn copy_to(&mut self, src: &Entry, dst: &Path, tag: &str) {
        if self.dry {
            self.report.copied += 1;
            self.report.bytes_copied += src.size;
            return;
        }
        match copy_with_retry(&src.abs, dst, self.verify) {
            Ok(()) => {
                self.report.copied += 1;
                self.report.bytes_copied += src.size;
                self.log.line(format!("copy {tag} {}", src.size));
                if let Err(e) = append_state(self.dir, self.id, tag, src.size, src.mtime_ms) {
                    self.report.warnings.push(format!("state write: {e}"));
                }
            }
            Err(CopyErr::Locked(m)) => {
                self.report.skipped += 1;
                self.report.open_skipped.push(tag.to_string());
                self.report
                    .warnings
                    .push(format!("open file skipped: {tag}; VSS snapshot not available ({m})"));
                self.log.line(format!("open-skip {tag}"));
            }
            Err(CopyErr::Verify(m)) => {
                self.report.failed += 1;
                self.report.verify_failed += 1;
                self.log.line(format!("verify-fail {tag} {m}"));
            }
            Err(CopyErr::Failed(m)) => {
                self.report.failed += 1;
                self.log.line(format!("fail {tag} {m}"));
            }
        }
    }

    /// Keep the current target content under `.coredir-versions` before a
    /// backup overwrites it.
    fn preserve_old_version(&mut self, old: &Entry, target_root: &Path, now: u64) {
        if self.dry {
            return;
        }
        let dir = target_root.join(".coredir-versions").join(&old.rel);
        let mut name = format!("{now}-{}", old.size);
        let mut vpath = dir.join(&name);
        let mut n = 1u32;
        while vpath.exists() {
            name = format!("{now}-{}-{n}", old.size);
            vpath = dir.join(&name);
            n += 1;
            if n > 1000 {
                self.report.failed += 1;
                self.log.line(format!("fail versions/{} version name busy", label(old)));
                return;
            }
        }
        match copy_with_retry(&old.abs, &vpath, false) {
            Ok(()) => {}
            Err(_) => {
                self.report.failed += 1;
                self.log.line(format!("fail versions/{} could not keep old version", label(old)));
            }
        }
    }
}

// ---------------------------------------------------------------------------
// The three job kinds

fn run_mirror(ctx: &mut Ctx, src: &BTreeMap<String, Entry>, tgt: &BTreeMap<String, Entry>, target_root: &Path) {
    for (key, s) in src {
        let dst = target_root.join(&s.rel);
        if let Some(t) = tgt.get(key) {
            if t.size == s.size && t.mtime_ms == s.mtime_ms {
                ctx.mark_skipped(s);
                continue;
            }
        }
        if ctx.skip_from_state(s, &dst) {
            ctx.mark_skipped(s);
            continue;
        }
        let tag = label(s);
        ctx.copy_to(s, &dst, &tag);
    }
    let extras: Vec<&Entry> = tgt
        .iter()
        .filter(|(k, _)| !src.contains_key(*k))
        .map(|(_, v)| v)
        .collect();
    let target_count = tgt.len();
    let delete_bytes: u64 = extras.iter().map(|e| e.size).sum();
    let delete_count = extras.len();
    ctx.report.delete_count = delete_count;
    ctx.report.delete_bytes = delete_bytes;
    let fraction = if target_count == 0 {
        0.0
    } else {
        delete_count as f64 / target_count as f64
    };
    if delete_count > 0
        && fraction > ctx.opts.max_delete_fraction.clamp(0.0, 1.0)
        && !ctx.opts.allow_mass_delete
    {
        ctx.report.needs_confirm = true;
        ctx.log.line(format!(
            "confirm delete {delete_count} of {target_count} files ({delete_bytes} bytes) is more than {:.0}% of the target",
            ctx.opts.max_delete_fraction.clamp(0.0, 1.0) * 100.0
        ));
        return;
    }
    for e in extras {
        let tag = label(e);
        if ctx.dry {
            ctx.report.deleted += 1;
            continue;
        }
        match fs::remove_file(&e.abs) {
            Ok(()) => {
                ctx.report.deleted += 1;
                ctx.log.line(format!("delete {tag} {}", e.size));
            }
            Err(err) => {
                ctx.report.failed += 1;
                ctx.log.line(format!("fail {tag} {err}"));
            }
        }
    }
}

fn run_backup(ctx: &mut Ctx, src: &BTreeMap<String, Entry>, tgt: &BTreeMap<String, Entry>, target_root: &Path, now: u64) {
    for (key, s) in src {
        let dst = target_root.join(&s.rel);
        if let Some(t) = tgt.get(key) {
            if t.size == s.size && t.mtime_ms == s.mtime_ms {
                ctx.mark_skipped(s);
                continue;
            }
        }
        if ctx.skip_from_state(s, &dst) {
            ctx.mark_skipped(s);
            continue;
        }
        if let Some(t) = tgt.get(key) {
            ctx.preserve_old_version(t, target_root, now);
        }
        let tag = label(s);
        ctx.copy_to(s, &dst, &tag);
    }
    for (key, t) in tgt {
        if !src.contains_key(key) {
            ctx.report.skipped += 1;
            ctx.log.line(format!("keep {}", label(t)));
        }
    }
}

fn run_twoway(ctx: &mut Ctx, src: &BTreeMap<String, Entry>, tgt: &BTreeMap<String, Entry>, src_root: &Path, target_root: &Path) {
    let mut all: BTreeSet<String> = src.keys().cloned().collect();
    all.extend(tgt.keys().cloned());
    for key in all {
        match (src.get(&key), tgt.get(&key)) {
            (Some(s), None) => {
                let dst = target_root.join(&s.rel);
                if ctx.skip_from_state(s, &dst) {
                    ctx.mark_skipped(s);
                    continue;
                }
                let tag = label(s);
                ctx.copy_to(s, &dst, &tag);
            }
            (None, Some(t)) => {
                let dst = src_root.join(&t.rel);
                if ctx.skip_from_state(t, &dst) {
                    ctx.mark_skipped(t);
                    continue;
                }
                let tag = label(t);
                ctx.copy_to(t, &dst, &tag);
            }
            (Some(s), Some(t)) => {
                if s.size == t.size && s.mtime_ms == t.mtime_ms {
                    ctx.mark_skipped(s);
                    continue;
                }
                if s.mtime_ms > t.mtime_ms {
                    let dst = target_root.join(&s.rel);
                    if ctx.skip_from_state(s, &dst) {
                        ctx.mark_skipped(s);
                        continue;
                    }
                    let tag = label(s);
                    ctx.copy_to(s, &dst, &tag);
                } else if t.mtime_ms > s.mtime_ms {
                    let dst = src_root.join(&t.rel);
                    if ctx.skip_from_state(t, &dst) {
                        ctx.mark_skipped(t);
                        continue;
                    }
                    let tag = label(t);
                    ctx.copy_to(t, &dst, &tag);
                } else {
                    // Same modified time: same content is a skip, different
                    // content keeps both files and adds conflict copies.
                    let same = s.size == t.size
                        && match (sha256_file(&s.abs), sha256_file(&t.abs)) {
                            (Ok(a), Ok(b)) => a == b,
                            _ => false,
                        };
                    if same {
                        ctx.mark_skipped(s);
                        continue;
                    }
                    if ctx.dry {
                        ctx.report.copied += 2;
                        ctx.report.bytes_copied += s.size + t.size;
                        continue;
                    }
                    let cs = conflict_path(&t.abs, "source");
                    let ct = conflict_path(&s.abs, "target");
                    let tag_s = format!("{} (conflict from source)", label(s));
                    let tag_t = format!("{} (conflict from target)", label(t));
                    let mut did = false;
                    if !same_content(&s.abs, &cs) {
                        ctx.copy_to(s, &cs, &tag_s);
                        did = true;
                    }
                    if !same_content(&t.abs, &ct) {
                        ctx.copy_to(t, &ct, &tag_t);
                        did = true;
                    }
                    if !did {
                        ctx.mark_skipped(s);
                    }
                }
            }
            (None, None) => {}
        }
    }
}

// ---------------------------------------------------------------------------
// Public run

/// Run one job. `now` is the Unix time in seconds used in backup version
/// names. A dry run changes nothing in the source or target and writes no
/// state, log or report. A different target volume than `def.target_volume`
/// is an error.
pub fn run_job(dir: &Path, def: &JobDef, opts: &JobOptions, now: u64) -> Result<JobReport, String> {
    let started = Instant::now();
    if !safe_id(&def.id) {
        return Err(format!("invalid job id: {}", def.id));
    }
    let src_root = lexical_absolute(Path::new(&def.source));
    let target_root = effective_target(def, Path::new(&def.target))?;
    let target_root = lexical_absolute(&target_root);
    if is_inside(&target_root, &src_root) {
        return Err(format!(
            "target {} is inside the source {}",
            target_root.display(),
            src_root.display()
        ));
    }
    if matches!(def.kind, JobKind::Mirror | JobKind::Twoway) && is_inside(&src_root, &target_root) {
        return Err(format!(
            "source {} is inside the target {}",
            src_root.display(),
            target_root.display()
        ));
    }
    if !src_root.is_dir() {
        return Err(format!("source folder not found: {}", src_root.display()));
    }
    if !opts.dry_run {
        fs::create_dir_all(&target_root)
            .map_err(|e| format!("create {}: {e}", target_root.display()))?;
    }
    let mut warnings = Vec::new();
    let mut src = BTreeMap::new();
    walk(&src_root, &mut src, &mut warnings)?;
    let mut tgt = BTreeMap::new();
    walk(&target_root, &mut tgt, &mut warnings)?;
    let state = if opts.dry_run {
        BTreeMap::new()
    } else {
        load_state(dir, &def.id)
    };
    let log_path = if opts.dry_run {
        String::new()
    } else {
        log_file(dir, &def.id).to_string_lossy().into_owned()
    };
    let mut ctx = Ctx {
        dir,
        id: &def.id,
        opts,
        verify: opts.verify || def.verify,
        dry: opts.dry_run,
        state,
        log: RunLog::new(dir, &def.id),
        report: JobReport {
            log_path,
            warnings,
            ..Default::default()
        },
    };
    match def.kind {
        JobKind::Mirror => run_mirror(&mut ctx, &src, &tgt, &target_root),
        JobKind::Twoway => run_twoway(&mut ctx, &src, &tgt, &src_root, &target_root),
        JobKind::Backup => run_backup(&mut ctx, &src, &tgt, &target_root, now),
    }
    ctx.report.ms = started.elapsed().as_millis() as u64;
    ctx.report.ok = ctx.report.failed == 0 && ctx.report.verify_failed == 0 && !ctx.report.needs_confirm;
    if !opts.dry_run {
        let summary = format!(
            "run {} ok={} copied={} skipped={} deleted={} failed={} bytes={} ms={}",
            def.kind.as_str(),
            ctx.report.ok,
            ctx.report.copied,
            ctx.report.skipped,
            ctx.report.deleted,
            ctx.report.failed,
            ctx.report.bytes_copied,
            ctx.report.ms
        );
        ctx.log.finish(&summary);
        if let Err(e) = save_report(dir, &def.id, &ctx.report) {
            ctx.report.warnings.push(format!("report write: {e}"));
        }
    }
    Ok(ctx.report)
}

// ---------------------------------------------------------------------------
// Tests

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(tag: &str) -> Self {
            let p = std::env::temp_dir().join(format!("coredir-jobs-{}-{}", std::process::id(), tag));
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

    fn write_file(path: &Path, text: &str, mtime_secs: u64) {
        if let Some(p) = path.parent() {
            fs::create_dir_all(p).unwrap();
        }
        fs::write(path, text).unwrap();
        let t = UNIX_EPOCH + Duration::from_secs(mtime_secs);
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_times(FileTimes::new().set_modified(t))
            .unwrap();
    }

    fn def(id: &str, kind: JobKind, src: &Path, tgt: &Path) -> JobDef {
        JobDef {
            id: id.to_string(),
            name: id.to_string(),
            kind,
            source: src.to_string_lossy().into_owned(),
            target: tgt.to_string_lossy().into_owned(),
            target_volume: String::new(),
            verify: false,
            schedule: String::new(),
        }
    }

    #[test]
    fn mirror_copies_updates_and_skips() {
        let td = TempDir::new("mirror-basic");
        let src = td.path().join("src");
        let tgt = td.path().join("tgt");
        let jobs = td.path().join("jobs");
        write_file(&src.join("a.txt"), "hello", 1000);
        write_file(&src.join("sub").join("b.txt"), "world", 1001);
        let mut d = def("m1", JobKind::Mirror, &src, &tgt);
        d.target_volume = volume_id(&tgt).unwrap();
        let r = run_job(&jobs, &d, &JobOptions::default(), 100).unwrap();
        assert!(r.ok, "{r:?}");
        assert_eq!((r.copied, r.skipped, r.failed), (2, 0, 0));
        assert_eq!(fs::read_to_string(tgt.join("a.txt")).unwrap(), "hello");
        assert_eq!(fs::read_to_string(tgt.join("sub").join("b.txt")).unwrap(), "world");
        assert!(r.log_path.ends_with("m1.log"));
        let r = run_job(&jobs, &d, &JobOptions::default(), 100).unwrap();
        assert!(r.ok);
        assert_eq!((r.copied, r.skipped), (0, 2));
        write_file(&src.join("a.txt"), "hello again", 1002);
        let r = run_job(&jobs, &d, &JobOptions::default(), 100).unwrap();
        assert_eq!((r.copied, r.skipped), (1, 1));
        assert_eq!(fs::read_to_string(tgt.join("a.txt")).unwrap(), "hello again");
        let log = fs::read_to_string(jobs.join("m1.log")).unwrap();
        assert!(log.contains("copy a.txt 11"), "{log}");
        assert!(log.contains("skip sub\\b.txt"), "{log}");
    }

    #[test]
    fn mirror_deletes_extras_with_mass_delete_guard() {
        let td = TempDir::new("mirror-guard");
        let src = td.path().join("src");
        let tgt = td.path().join("tgt");
        let jobs = td.path().join("jobs");
        write_file(&src.join("keep.txt"), "keep", 1000);
        write_file(&tgt.join("keep.txt"), "keep", 1000);
        for i in 1..=4 {
            write_file(&tgt.join(format!("extra{i}.txt")), "x", 1000);
        }
        let d = def("g1", JobKind::Mirror, &src, &tgt);
        let r = run_job(&jobs, &d, &JobOptions::default(), 100).unwrap();
        assert!(r.needs_confirm);
        assert!(!r.ok);
        assert_eq!(r.delete_count, 4);
        assert_eq!(r.delete_bytes, 4);
        assert_eq!(r.deleted, 0);
        assert!(tgt.join("extra1.txt").exists());
        let opts = JobOptions { allow_mass_delete: true, ..Default::default() };
        let r = run_job(&jobs, &d, &opts, 100).unwrap();
        assert!(r.ok, "{r:?}");
        assert!(!r.needs_confirm);
        assert_eq!(r.deleted, 4);
        assert_eq!(r.delete_count, 4);
        assert!(!tgt.join("extra1.txt").exists());
        assert!(tgt.join("keep.txt").exists());
    }

    #[test]
    fn mirror_rejects_target_inside_source() {
        let td = TempDir::new("mirror-inside");
        let src = td.path().join("src");
        write_file(&src.join("a.txt"), "a", 1000);
        let d = def("i1", JobKind::Mirror, &src, &src.join("inner"));
        let e = run_job(td.path(), &d, &JobOptions::default(), 100).unwrap_err();
        assert!(e.contains("inside"), "{e}");
        let d = def("i2", JobKind::Mirror, &src, &src);
        assert!(run_job(td.path(), &d, &JobOptions::default(), 100).is_err());
    }

    #[test]
    fn wrong_target_volume_is_rejected() {
        let td = TempDir::new("volume");
        let src = td.path().join("src");
        let tgt = td.path().join("tgt");
        write_file(&src.join("a.txt"), "a", 1000);
        let id = volume_id(&tgt).unwrap();
        assert!(id.starts_with("\\\\?\\Volume{"), "{id}");
        assert!(id.ends_with('\\'), "{id}");
        let root = resolve_volume(&id).expect("volume resolves");
        assert!(volume_id(&root).unwrap().eq_ignore_ascii_case(&id));
        let mut d = def("v1", JobKind::Mirror, &src, &tgt);
        d.target_volume = "\\\\?\\Volume{00000000-0000-0000-0000-000000000000}\\".to_string();
        let e = run_job(td.path(), &d, &JobOptions::default(), 100).unwrap_err();
        assert!(e.contains("volume mismatch"), "{e}");
        d.target_volume = id;
        assert!(run_job(td.path(), &d, &JobOptions::default(), 100).unwrap().ok);
        assert!(remap_target(&d).is_some());
    }

    #[test]
    fn twoway_newer_wins_and_conflicts_keep_both() {
        let td = TempDir::new("twoway");
        let src = td.path().join("src");
        let tgt = td.path().join("tgt");
        let jobs = td.path().join("jobs");
        write_file(&src.join("a.txt"), "source newer", 2000);
        write_file(&tgt.join("a.txt"), "target old", 1000);
        write_file(&src.join("b.txt"), "source old", 1000);
        write_file(&tgt.join("b.txt"), "target newer", 2000);
        write_file(&src.join("c.txt"), "one", 1500);
        write_file(&tgt.join("c.txt"), "two2", 1500);
        write_file(&src.join("only-src.txt"), "s", 1500);
        write_file(&tgt.join("only-tgt.txt"), "t", 1500);
        let d = def("t1", JobKind::Twoway, &src, &tgt);
        let r = run_job(&jobs, &d, &JobOptions::default(), 100).unwrap();
        assert!(r.ok, "{r:?}");
        assert_eq!(fs::read_to_string(tgt.join("a.txt")).unwrap(), "source newer");
        assert_eq!(fs::read_to_string(src.join("b.txt")).unwrap(), "target newer");
        assert_eq!(fs::read_to_string(tgt.join("only-src.txt")).unwrap(), "s");
        assert_eq!(fs::read_to_string(src.join("only-tgt.txt")).unwrap(), "t");
        // Conflict: originals untouched, one copy on each side.
        assert_eq!(fs::read_to_string(src.join("c.txt")).unwrap(), "one");
        assert_eq!(fs::read_to_string(tgt.join("c.txt")).unwrap(), "two2");
        assert_eq!(
            fs::read_to_string(tgt.join("c (conflict from source).txt")).unwrap(),
            "one"
        );
        assert_eq!(
            fs::read_to_string(src.join("c (conflict from target).txt")).unwrap(),
            "two2"
        );
        assert_eq!(r.copied, 6, "{r:?}");
        // The next run copies the two conflict copies to the other side (so
        // both sides hold all four files) and does not rewrite the conflict
        // copies that already exist with the same bytes.
        let r2 = run_job(&jobs, &d, &JobOptions::default(), 100).unwrap();
        assert!(r2.ok);
        assert_eq!(r2.copied, 2, "{r2:?}");
        let r3 = run_job(&jobs, &d, &JobOptions::default(), 100).unwrap();
        assert!(r3.ok);
        assert_eq!(r3.copied, 0, "{r3:?}");
    }

    #[test]
    fn backup_keeps_old_target_version() {
        let td = TempDir::new("backup");
        let src = td.path().join("src");
        let tgt = td.path().join("tgt");
        let jobs = td.path().join("jobs");
        write_file(&src.join("report.txt"), "v1", 1000);
        let d = def("b1", JobKind::Backup, &src, &tgt);
        let r = run_job(&jobs, &d, &JobOptions::default(), 5000).unwrap();
        assert!(r.ok);
        assert_eq!(fs::read_to_string(tgt.join("report.txt")).unwrap(), "v1");
        write_file(&src.join("report.txt"), "version two", 2000);
        let r = run_job(&jobs, &d, &JobOptions::default(), 5000).unwrap();
        assert!(r.ok, "{r:?}");
        assert_eq!(r.copied, 1);
        assert_eq!(fs::read_to_string(tgt.join("report.txt")).unwrap(), "version two");
        let old = tgt.join(".coredir-versions").join("report.txt").join("5000-2");
        assert_eq!(fs::read_to_string(&old).unwrap(), "v1");
        // Source deletion keeps the target file.
        fs::remove_file(src.join("report.txt")).unwrap();
        let r = run_job(&jobs, &d, &JobOptions::default(), 5000).unwrap();
        assert!(r.ok);
        assert_eq!(r.deleted, 0);
        assert!(tgt.join("report.txt").exists());
        let log = fs::read_to_string(jobs.join("b1.log")).unwrap();
        assert!(log.contains("keep report.txt"), "{log}");
    }

    #[test]
    fn verify_passes_and_dry_run_changes_nothing() {
        let td = TempDir::new("verify-dry");
        let src = td.path().join("src");
        let tgt = td.path().join("tgt");
        let jobs = td.path().join("jobs");
        write_file(&src.join("a.txt"), "alpha", 1000);
        write_file(&src.join("b.txt"), "beta", 1000);
        let d = def("d1", JobKind::Mirror, &src, &tgt);
        let dry = JobOptions { dry_run: true, ..Default::default() };
        let r = run_job(&jobs, &d, &dry, 100).unwrap();
        assert_eq!((r.copied, r.bytes_copied), (2, 9));
        assert!(!tgt.exists(), "dry run must not create the target");
        assert!(r.log_path.is_empty());
        assert!(last_report(&jobs, "d1").is_none());
        assert!(!jobs.join("d1.log").exists());
        let verify = JobOptions { verify: true, ..Default::default() };
        let r = run_job(&jobs, &d, &verify, 100).unwrap();
        assert!(r.ok, "{r:?}");
        assert_eq!((r.copied, r.verify_failed), (2, 0));
        assert!(last_report(&jobs, "d1").is_some());
    }

    #[test]
    fn state_resume_skips_finished_files() {
        let td = TempDir::new("resume");
        let src = td.path().join("src");
        let tgt = td.path().join("tgt");
        let jobs = td.path().join("jobs");
        for i in 0..5 {
            write_file(&src.join(format!("f{i}.txt")), "data", 1000 + i);
        }
        let d = def("r1", JobKind::Mirror, &src, &tgt);
        let r = run_job(&jobs, &d, &JobOptions::default(), 100).unwrap();
        assert_eq!((r.copied, r.skipped), (5, 0));
        let state = fs::read_to_string(jobs.join("state").join("r1.log")).unwrap();
        assert_eq!(state.lines().filter(|l| l.starts_with("done ")).count(), 5);
        write_file(&src.join("f2.txt"), "changed", 2000);
        let r = run_job(&jobs, &d, &JobOptions::default(), 100).unwrap();
        assert!(r.ok);
        assert_eq!((r.copied, r.skipped), (1, 4), "{r:?}");
        assert_eq!(fs::read_to_string(tgt.join("f2.txt")).unwrap(), "changed");
    }

    #[test]
    fn jobs_crud_and_report_log() {
        let td = TempDir::new("crud");
        let src = td.path().join("src");
        let tgt = td.path().join("tgt");
        write_file(&src.join("a.txt"), "a", 1000);
        let jobs = td.path().join("jobs");
        let a = save_job(&jobs, &def("", JobKind::Mirror, &src, &tgt)).unwrap();
        assert_eq!(a.id, "job-1");
        let b = save_job(&jobs, &def("", JobKind::Backup, &src, &tgt.join("b"))).unwrap();
        assert_eq!(b.id, "job-2");
        assert_eq!(load_jobs(&jobs).unwrap().len(), 2);
        let mut updated = a.clone();
        updated.name = "Renamed".into();
        save_job(&jobs, &updated).unwrap();
        assert_eq!(load_jobs(&jobs).unwrap().iter().find(|j| j.id == "job-1").unwrap().name, "Renamed");
        assert!(delete_job(&jobs, "job-2").unwrap());
        assert!(!delete_job(&jobs, "job-2").unwrap());
        assert_eq!(load_jobs(&jobs).unwrap().len(), 1);
        let r = run_job(&jobs, &updated, &JobOptions::default(), 100).unwrap();
        assert!(r.ok);
        let log = fs::read_to_string(jobs.join("job-1.log")).unwrap();
        assert!(log.contains("copy a.txt"), "{log}");
        assert!(log.contains("run mirror ok=true"), "{log}");
        let rep = last_report(&jobs, "job-1").unwrap();
        assert_eq!(rep.copied, 1);
        assert!(delete_job(&jobs, "../evil").unwrap_or(false) == false);
    }
}
