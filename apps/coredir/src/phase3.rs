//! Phase 3 helper commands: content search (through `coredir-contentd.exe`
//! over its named pipe), file versions, the delete vault and sync/backup jobs.
//!
//! The helper protocol commands (D-099) run the work on a short-lived thread so
//! the window never waits, and reply with one JSON line:
//!
//! Content:  `CONTENTINDEX <folder>`, `CONTENTSEARCH <query>`,
//!           `CONTENTSTATUS`, `CONTENTCLEAR`
//! Versions: `VERSIONWATCH <folder>`, `VERSIONSCAN`, `VERSIONSTATUS`, `VERSIONS <path>`,
//!           `VERSIONSAVE <path>`, `VERSIONRESTORE <path>|<id>`,
//!           `VERSIONCOMPARE <path>|<id>`, `VERSIONPRUNE`,
//!           `VERSIONOPT <name> <value>`
//! Vault:    `VAULT on|off`, `VAULTCAP <mb>`, `VAULTDAYS <days>`,
//!           `VAULTADD <path>|<path>...`, `VAULTCAPTURE <recycle-dir>`,
//!           `VAULTCAPTUREBIN`, `VAULTSTATUS`, `VAULTLIST`, `VAULTPURGE`,
//!           `VAULTRESTORE <id>`, `VAULTRESTORETO <id>|<dir>`,
//!           `VAULTDELETE <id>`, `VAULTKEEP <id>|<days>`
//! Jobs:     `JOBS`, `JOBSAVE <kind>|<source>|<target>|<name>`,
//!           `JOBDEL <id>`, `JOBRUN <id>[|<flag>...]` (flags: dry, allow,
//!           verify), `JOBREPORT <id>`

use serde_json::{json, Value};
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};

pub const WM_APP_PHASE3: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 16;

/// A helper command of Phase 3D-3A (parsed in `parse_cmd`).
#[derive(Clone, Debug, PartialEq)]
pub enum P3Cmd {
    ContentIndex(String),
    ContentSearch(String),
    ContentStatus,
    ContentClear,
    VersionWatch(String),
    /// Scan the already watched folders and save versions of changed files.
    VersionScan,
    VersionStatus,
    Versions(String),
    VersionSave(String),
    VersionRestore(String, u64),
    VersionCompare(String, u64),
    VersionPrune,
    VersionOpt(String, String),
    VaultOn(bool),
    VaultCap(u64),
    VaultDays(u32),
    VaultAdd(Vec<String>),
    VaultCapture(String),
    VaultCaptureBin,
    VaultList,
    VaultStatus,
    VaultRestore(String),
    VaultRestoreTo(String, String),
    VaultDelete(String),
    VaultKeep(String, u32),
    VaultPurge,
    Jobs,
    JobSave { kind: String, source: String, target: String, name: String, schedule: String },
    JobDelete(String),
    JobSched(String, String),
    JobRun { id: String, flags: Vec<String> },
    JobReport(String),
}

fn parse_pair_u64(s: &str) -> Option<(String, u64)> {
    let (path, id) = s.rsplit_once('|')?;
    let id: u64 = id.trim().parse().ok()?;
    if path.trim().is_empty() {
        return None;
    }
    Some((path.trim().to_string(), id))
}

/// Parse a Phase 3 helper verb (the caller already split verb and rest).
pub fn parse_cmd(verb: &str, rest: &str) -> Option<P3Cmd> {
    let rest = rest.trim();
    match verb.to_ascii_uppercase().as_str() {
        "CONTENTINDEX" if !rest.is_empty() => Some(P3Cmd::ContentIndex(rest.to_string())),
        "CONTENTSEARCH" if !rest.is_empty() => Some(P3Cmd::ContentSearch(rest.to_string())),
        "CONTENTSTATUS" if rest.is_empty() => Some(P3Cmd::ContentStatus),
        "CONTENTCLEAR" if rest.is_empty() => Some(P3Cmd::ContentClear),
        "VERSIONWATCH" if !rest.is_empty() => Some(P3Cmd::VersionWatch(rest.to_string())),
        "VERSIONSCAN" if rest.is_empty() => Some(P3Cmd::VersionScan),
        "VERSIONSTATUS" if rest.is_empty() => Some(P3Cmd::VersionStatus),
        "VERSIONS" if !rest.is_empty() => Some(P3Cmd::Versions(rest.to_string())),
        "VERSIONSAVE" if !rest.is_empty() => Some(P3Cmd::VersionSave(rest.to_string())),
        "VERSIONRESTORE" => parse_pair_u64(rest).map(|(p, id)| P3Cmd::VersionRestore(p, id)),
        "VERSIONCOMPARE" => parse_pair_u64(rest).map(|(p, id)| P3Cmd::VersionCompare(p, id)),
        "VERSIONPRUNE" if rest.is_empty() => Some(P3Cmd::VersionPrune),
        "VERSIONOPT" => {
            let (k, v) = rest.split_once(' ')?;
            if k.trim().is_empty() || v.trim().is_empty() {
                None
            } else {
                Some(P3Cmd::VersionOpt(k.trim().to_ascii_lowercase(), v.trim().to_string()))
            }
        }
        "VAULT" => match rest.to_ascii_lowercase().as_str() {
            "on" => Some(P3Cmd::VaultOn(true)),
            "off" => Some(P3Cmd::VaultOn(false)),
            _ => None,
        },
        "VAULTCAP" => rest.parse::<u64>().ok().map(P3Cmd::VaultCap),
        "VAULTDAYS" => rest.parse::<u32>().ok().map(P3Cmd::VaultDays),
        "VAULTADD" if !rest.is_empty() => {
            let paths: Vec<String> = rest
                .split('|')
                .map(|p| p.trim().to_string())
                .filter(|p| !p.is_empty())
                .collect();
            if paths.is_empty() {
                None
            } else {
                Some(P3Cmd::VaultAdd(paths))
            }
        }
        "VAULTCAPTURE" if !rest.is_empty() => Some(P3Cmd::VaultCapture(rest.to_string())),
        "VAULTCAPTUREBIN" if rest.is_empty() => Some(P3Cmd::VaultCaptureBin),
        "VAULTLIST" if rest.is_empty() => Some(P3Cmd::VaultList),
        "VAULTSTATUS" if rest.is_empty() => Some(P3Cmd::VaultStatus),
        "VAULTPURGE" if rest.is_empty() => Some(P3Cmd::VaultPurge),
        "VAULTRESTORE" if !rest.is_empty() => Some(P3Cmd::VaultRestore(rest.to_string())),
        "VAULTRESTORETO" => {
            let (id, dir) = rest.split_once('|')?;
            if id.trim().is_empty() || dir.trim().is_empty() {
                None
            } else {
                Some(P3Cmd::VaultRestoreTo(id.trim().to_string(), dir.trim().to_string()))
            }
        }
        "VAULTDELETE" if !rest.is_empty() => Some(P3Cmd::VaultDelete(rest.to_string())),
        "VAULTKEEP" => {
            let (id, days) = rest.split_once('|')?;
            days.trim().parse::<u32>().ok().map(|d| P3Cmd::VaultKeep(id.trim().to_string(), d))
        }
        "JOBS" if rest.is_empty() => Some(P3Cmd::Jobs),
        "JOBSAVE" => {
            let parts: Vec<&str> = rest.split('|').collect();
            if parts.len() < 3 {
                return None;
            }
            let kind = parts[0].trim().to_ascii_lowercase();
            let source = parts[1].trim().to_string();
            let target = parts[2].trim().to_string();
            let name = parts.get(3).map(|s| s.trim().to_string()).unwrap_or_default();
            let schedule = parts.get(4).map(|s| s.trim().to_string()).unwrap_or_default();
            if source.is_empty() || target.is_empty() || !matches!(kind.as_str(), "mirror" | "twoway" | "backup") {
                return None;
            }
            if !schedule.is_empty() && coredir_jobs::schedule::normalize_schedule(&schedule).is_err() {
                return None;
            }
            let display_name = if name.is_empty() { kind.clone() } else { name };
            Some(P3Cmd::JobSave {
                kind,
                source,
                target,
                name: display_name,
                schedule,
            })
        }
        "JOBDEL" if !rest.is_empty() => Some(P3Cmd::JobDelete(rest.to_string())),
        "JOBSCHED" => {
            let (id, sched) = rest.split_once('|')?;
            let id = id.trim();
            let sched = sched.trim();
            if id.is_empty() || coredir_jobs::schedule::normalize_schedule(sched).is_err() {
                return None;
            }
            Some(P3Cmd::JobSched(id.to_string(), sched.to_string()))
        }
        "JOBRUN" if !rest.is_empty() => {
            let mut parts = rest.split(['|', ' ']).filter(|s| !s.trim().is_empty());
            let id = parts.next()?.trim().to_string();
            let flags: Vec<String> = parts.map(|s| s.trim().to_ascii_lowercase()).collect();
            Some(P3Cmd::JobRun { id, flags })
        }
        "JOBREPORT" if !rest.is_empty() => Some(P3Cmd::JobReport(rest.to_string())),
        _ => None,
    }
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn err_json(kind: &str, msg: &str) -> String {
    json!({"kind": kind, "ok": false, "error": msg}).to_string()
}

// ---------------------------------------------------------------------------
// Content helper client (named pipe)

struct ContentClient {
    child: Child,
    pipe: File,
    reader: BufReader<File>,
}

fn connect_pipe(name: &str) -> Result<File, String> {
    use std::os::windows::io::FromRawHandle;
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match unsafe {
            CreateFileW(
                PCWSTR(wide.as_ptr()),
                GENERIC_READ.0 | GENERIC_WRITE.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
        } {
            Ok(h) => return Ok(unsafe { File::from_raw_handle(h.0) }),
            Err(e) => {
                if Instant::now() >= deadline {
                    return Err(format!("connect {name}: {e}"));
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

impl ContentClient {
    fn spawn(index_dir: &Path) -> Result<Self, String> {
        let exe = std::env::current_exe()
            .map_err(|e| format!("current exe: {e}"))?
            .parent()
            .map(|p| p.join("coredir-contentd.exe"))
            .ok_or_else(|| "cannot find the helper folder".to_string())?;
        if !exe.is_file() {
            return Err(format!("content helper not found: {}", exe.display()));
        }
        let mut child = Command::new(&exe)
            .arg("--pipe")
            .arg("--index-dir")
            .arg(index_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("start {}: {e}", exe.display()))?;
        let stdout = child.stdout.take().ok_or_else(|| "helper stdout".to_string())?;
        let mut line = String::new();
        BufReader::new(stdout)
            .read_line(&mut line)
            .map_err(|e| format!("helper ready line: {e}"))?;
        let v: Value = serde_json::from_str(line.trim()).map_err(|e| format!("helper ready: {e}"))?;
        if v.get("kind").and_then(|k| k.as_str()) != Some("ready") {
            let _ = child.kill();
            return Err("content helper did not say ready".into());
        }
        let pipe_name = v
            .get("pipe")
            .and_then(|p| p.as_str())
            .ok_or_else(|| "helper gave no pipe name".to_string())?
            .to_string();
        let pipe = match connect_pipe(&pipe_name) {
            Ok(p) => p,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e);
            }
        };
        let reader = BufReader::new(pipe.try_clone().map_err(|e| format!("clone pipe: {e}"))?);
        Ok(Self { child, pipe, reader })
    }

    fn cmd(&mut self, line: &str) -> Result<String, String> {
        self.pipe
            .write_all(line.as_bytes())
            .and_then(|_| self.pipe.write_all(b"\n"))
            .and_then(|_| self.pipe.flush())
            .map_err(|e| format!("content helper write: {e}"))?;
        let mut out = String::new();
        let n = self
            .reader
            .read_line(&mut out)
            .map_err(|e| format!("content helper read: {e}"))?;
        if n == 0 {
            return Err("content helper closed the pipe".into());
        }
        Ok(out.trim().to_string())
    }
}

impl Drop for ContentClient {
    fn drop(&mut self) {
        let _ = self.pipe.write_all(b"QUIT\n");
        let _ = self.pipe.flush();
        for _ in 0..20 {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// ---------------------------------------------------------------------------
// Command execution

/// Shared Phase 3 state of one app process (the content helper process lives
/// here; it starts on the first content command and closes on app exit or
/// after 10 minutes idle).
pub struct P3State {
    content: Mutex<Option<ContentClient>>,
}

impl Default for P3State {
    fn default() -> Self {
        Self::new()
    }
}

impl P3State {
    pub fn new() -> Self {
        Self {
            content: Mutex::new(None),
        }
    }

    /// Run one Phase 3 command on the calling (worker) thread and return the
    /// JSON reply line.
    pub fn execute(&self, local: &Path, cmd: P3Cmd) -> String {
        match cmd {
            P3Cmd::ContentIndex(folder) => self.content_cmd(local, &format!("INDEX {folder}"), "index"),
            P3Cmd::ContentSearch(query) => self.content_cmd(local, &format!("SEARCH {query}"), "search"),
            P3Cmd::ContentStatus => self.content_cmd(local, "STATUS", "status"),
            P3Cmd::ContentClear => self.content_cmd(local, "CLEAR", "clear"),
            P3Cmd::VersionWatch(folder) => versions_watch(local, &folder),
            P3Cmd::VersionScan => versions_scan(local),
            P3Cmd::VersionStatus => versions_status(local),
            P3Cmd::Versions(path) => versions_list(local, &path),
            P3Cmd::VersionSave(path) => versions_save(local, &path),
            P3Cmd::VersionRestore(path, id) => versions_restore(local, &path, id),
            P3Cmd::VersionCompare(path, id) => versions_compare(local, &path, id),
            P3Cmd::VersionPrune => versions_prune(local),
            P3Cmd::VersionOpt(key, value) => versions_opt(local, &key, &value),
            P3Cmd::VaultOn(on) => vault_set(local, |l| l.enabled = on, "enable"),
            P3Cmd::VaultCap(mb) => vault_set(local, |l| l.cap_bytes = mb.saturating_mul(1024 * 1024), "cap"),
            P3Cmd::VaultDays(days) => vault_set(local, |l| l.days = days.clamp(1, 3650), "days"),
            P3Cmd::VaultAdd(paths) => vault_add(local, &paths),
            P3Cmd::VaultCapture(dir) => vault_capture(local, &dir, false),
            P3Cmd::VaultCaptureBin => vault_capture(local, "", true),
            P3Cmd::VaultList | P3Cmd::VaultStatus => vault_status(local),
            P3Cmd::VaultRestore(id) => vault_restore(local, &id, None),
            P3Cmd::VaultRestoreTo(id, dir) => vault_restore(local, &id, Some(&dir)),
            P3Cmd::VaultDelete(id) => vault_delete(local, &id),
            P3Cmd::VaultKeep(id, days) => vault_keep(local, &id, days),
            P3Cmd::VaultPurge => vault_purge(local),
            P3Cmd::Jobs => jobs_list(local),
            P3Cmd::JobSave { kind, source, target, name, schedule } => jobs_save(local, &kind, &source, &target, &name, &schedule),
            P3Cmd::JobDelete(id) => jobs_delete(local, &id),
            P3Cmd::JobSched(id, sched) => jobs_sched(local, &id, &sched),
            P3Cmd::JobRun { id, flags } => jobs_run(local, &id, &flags),
            P3Cmd::JobReport(id) => jobs_report(local, &id),
        }
    }

    fn content_cmd(&self, local: &Path, line: &str, kind: &str) -> String {
        let index_dir = local.join("content-index");
        let mut guard = match self.content.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        for attempt in 0..2 {
            if guard.is_none() {
                match ContentClient::spawn(&index_dir) {
                    Ok(c) => *guard = Some(c),
                    Err(e) => return err_json(kind, &e),
                }
            }
            let res = guard.as_mut().map(|c| c.cmd(line));
            match res {
                Some(Ok(reply)) => return reply,
                Some(Err(e)) => {
                    // Helper died: drop the client and try one new spawn.
                    *guard = None;
                    if attempt == 1 {
                        return err_json(kind, &e);
                    }
                }
                None => return err_json(kind, "content helper is not running"),
            }
        }
        err_json(kind, "content helper failed")
    }
}

// ---------------------------------------------------------------------------
// Versions

fn versions_dir(local: &Path) -> PathBuf {
    local.join("versions")
}

fn opt_value_json(o: &coredir_versions::VersionOptions) -> Value {
    json!({
        "quiet_ms": o.quiet_ms,
        "first_of_day": o.first_of_day,
        "max_versions": o.max_versions,
        "max_days": o.max_days,
        "exclude": o.exclude,
    })
}

fn versions_watch(local: &Path, folder: &str) -> String {
    let t0 = Instant::now();
    let mut store = match coredir_versions::VersionStore::open(&versions_dir(local)) {
        Ok(s) => s,
        Err(e) => return err_json("versions", &e),
    };
    let mut folders = store.watched();
    let f = PathBuf::from(folder);
    let key = f.to_string_lossy().to_ascii_lowercase();
    if !folders.iter().any(|w| w.to_string_lossy().eq_ignore_ascii_case(&key)) {
        folders.push(f);
    }
    if let Err(e) = store.set_watched(&folders) {
        return err_json("versions", &e);
    }
    match store.scan_and_save(now_unix()) {
        Ok(saved) => json!({
            "kind": "versions",
            "mode": "watch",
            "ok": true,
            "saved": saved,
            "watched": store.watched().iter().map(|w| w.to_string_lossy()).collect::<Vec<_>>(),
            "ms": t0.elapsed().as_secs_f64() * 1000.0,
        })
        .to_string(),
        Err(e) => err_json("versions", &e),
    }
}

/// Scan the folders already on the watch list and save a version of every
/// file whose size or modified time changed. No folder is added.
fn versions_scan(local: &Path) -> String {
    let t0 = Instant::now();
    let mut store = match coredir_versions::VersionStore::open(&versions_dir(local)) {
        Ok(s) => s,
        Err(e) => return err_json("versions", &e),
    };
    let watched = store.watched().len();
    if watched == 0 {
        return json!({"kind": "versions", "mode": "scan", "ok": true, "saved": 0, "watched": 0, "ms": 0.0}).to_string();
    }
    match store.scan_and_save(now_unix()) {
        Ok(saved) => json!({
            "kind": "versions",
            "mode": "scan",
            "ok": true,
            "saved": saved,
            "watched": watched,
            "ms": t0.elapsed().as_secs_f64() * 1000.0,
        })
        .to_string(),
        Err(e) => err_json("versions", &e),
    }
}

fn versions_status(local: &Path) -> String {
    let store = match coredir_versions::VersionStore::open(&versions_dir(local)) {
        Ok(s) => s,
        Err(e) => return err_json("versions", &e),
    };
    let rep = match store.storage_report() {
        Ok(r) => r,
        Err(e) => return err_json("versions", &e),
    };
    let folders: Vec<Value> = rep
        .by_folder
        .iter()
        .map(|(f, b, c)| json!({"folder": f, "bytes": b, "versions": c}))
        .collect();
    json!({
        "kind": "versions",
        "mode": "status",
        "ok": true,
        "watched": store.watched().iter().map(|w| w.to_string_lossy()).collect::<Vec<_>>(),
        "options": opt_value_json(store.options()),
        "storage": {
            "versions": rep.versions,
            "files": rep.files,
            "blob_bytes": rep.blob_bytes,
            "total_version_bytes": rep.total_version_bytes,
            "by_folder": folders,
        },
    })
    .to_string()
}

fn versions_list(local: &Path, path: &str) -> String {
    let store = match coredir_versions::VersionStore::open(&versions_dir(local)) {
        Ok(s) => s,
        Err(e) => return err_json("versions", &e),
    };
    match store.list(Path::new(path)) {
        Ok(list) => {
            let items: Vec<Value> = list
                .iter()
                .map(|v| json!({"id": v.id, "time": v.time, "size": v.size, "hash": v.hash}))
                .collect();
            json!({"kind": "versions", "mode": "list", "ok": true, "versions": items}).to_string()
        }
        Err(e) => err_json("versions", &e),
    }
}

fn versions_save(local: &Path, path: &str) -> String {
    let t0 = Instant::now();
    let mut store = match coredir_versions::VersionStore::open(&versions_dir(local)) {
        Ok(s) => s,
        Err(e) => return err_json("versions", &e),
    };
    // An explicit save request (helper or "Save version now" button) always
    // writes a new version when the content changed, even on the same day.
    match store.save_version_force(Path::new(path), now_unix()) {
        Ok(id) => json!({
            "kind": "versions",
            "mode": "save",
            "ok": true,
            "saved": id.is_some(),
            "id": id,
            "ms": t0.elapsed().as_secs_f64() * 1000.0,
        })
        .to_string(),
        Err(e) => err_json("versions", &e),
    }
}

fn versions_restore(local: &Path, path: &str, id: u64) -> String {
    let t0 = Instant::now();
    let mut store = match coredir_versions::VersionStore::open(&versions_dir(local)) {
        Ok(s) => s,
        Err(e) => return err_json("versions", &e),
    };
    match store.restore(Path::new(path), id, now_unix()) {
        Ok(p) => json!({
            "kind": "versions",
            "mode": "restore",
            "ok": true,
            "restored": p.to_string_lossy(),
            "ms": t0.elapsed().as_secs_f64() * 1000.0,
        })
        .to_string(),
        Err(e) => err_json("versions", &e),
    }
}

fn versions_compare(local: &Path, path: &str, id: u64) -> String {
    let store = match coredir_versions::VersionStore::open(&versions_dir(local)) {
        Ok(s) => s,
        Err(e) => return err_json("versions", &e),
    };
    match store.compare_copy(Path::new(path), id) {
        Ok(p) => json!({
            "kind": "versions",
            "mode": "compare",
            "ok": true,
            "copy": p.to_string_lossy(),
        })
        .to_string(),
        Err(e) => err_json("versions", &e),
    }
}

fn versions_prune(local: &Path) -> String {
    let mut store = match coredir_versions::VersionStore::open(&versions_dir(local)) {
        Ok(s) => s,
        Err(e) => return err_json("versions", &e),
    };
    match store.prune(now_unix()) {
        Ok(n) => json!({"kind": "versions", "mode": "prune", "ok": true, "removed": n}).to_string(),
        Err(e) => err_json("versions", &e),
    }
}

fn versions_opt(local: &Path, key: &str, value: &str) -> String {
    let mut store = match coredir_versions::VersionStore::open(&versions_dir(local)) {
        Ok(s) => s,
        Err(e) => return err_json("versions", &e),
    };
    let mut o = store.options().clone();
    match key {
        "first_of_day" => match value.to_ascii_lowercase().as_str() {
            "on" | "true" | "1" => o.first_of_day = true,
            "off" | "false" | "0" => o.first_of_day = false,
            _ => return err_json("versions", "first_of_day needs on or off"),
        },
        "max_versions" => match value.parse::<usize>() {
            Ok(n) if (1..=10_000).contains(&n) => o.max_versions = n,
            _ => return err_json("versions", "max_versions needs 1..10000"),
        },
        "max_days" => match value.parse::<u64>() {
            Ok(n) if (1..=36_500).contains(&n) => o.max_days = n,
            _ => return err_json("versions", "max_days needs 1..36500"),
        },
        "quiet_ms" => match value.parse::<u64>() {
            Ok(n) if n <= 600_000 => o.quiet_ms = n,
            _ => return err_json("versions", "quiet_ms needs 0..600000"),
        },
        "exclude" => {
            o.exclude = value
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        }
        _ => return err_json("versions", &format!("unknown option: {key}")),
    }
    match store.set_options(o) {
        Ok(()) => json!({"kind": "versions", "mode": "opt", "ok": true, "options": opt_value_json(store.options())}).to_string(),
        Err(e) => err_json("versions", &e),
    }
}

// ---------------------------------------------------------------------------
// Delete vault

fn vault_dir(local: &Path) -> PathBuf {
    local.join("vault")
}

fn usage_json(v: &coredir_vault::Vault) -> Value {
    let u = v.usage();
    let l = v.limits();
    json!({
        "entries": u.entries,
        "bytes": u.bytes,
        "cap_bytes": u.cap_bytes,
        "enabled": u.enabled,
        "days": l.days,
    })
}

fn entries_json(entries: &[coredir_vault::VaultEntry]) -> Vec<Value> {
    entries
        .iter()
        .map(|e| {
            json!({
                "id": e.id,
                "original": e.original,
                "deleted_at": e.deleted_at,
                "size": e.size,
                "sha256": e.sha256,
                "source": e.source,
                "keep_until": e.keep_until,
            })
        })
        .collect()
}

fn vault_open(local: &Path) -> Result<coredir_vault::Vault, String> {
    coredir_vault::Vault::open(&vault_dir(local))
}

fn vault_set(local: &Path, f: impl FnOnce(&mut coredir_vault::VaultLimits), mode: &str) -> String {
    let mut v = match vault_open(local) {
        Ok(v) => v,
        Err(e) => return err_json("vault", &e),
    };
    let mut l = v.limits();
    f(&mut l);
    match v.set_limits(l) {
        Ok(()) => json!({"kind": "vault", "mode": mode, "ok": true, "usage": usage_json(&v)}).to_string(),
        Err(e) => err_json("vault", &e),
    }
}

fn vault_add(local: &Path, paths: &[String]) -> String {
    let mut v = match vault_open(local) {
        Ok(v) => v,
        Err(e) => return err_json("vault", &e),
    };
    let list: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
    match v.add_files(&list, "shift_delete", now_unix()) {
        Ok(adds) => {
            let items: Vec<Value> = adds
                .iter()
                .map(|a| json!({"id": a.id, "original": a.original, "size": a.size}))
                .collect();
            json!({"kind": "vault", "mode": "add", "ok": true, "added": items, "usage": usage_json(&v)}).to_string()
        }
        Err(e) => err_json("vault", &e),
    }
}

fn vault_capture(local: &Path, dir: &str, real_bin: bool) -> String {
    let mut v = match vault_open(local) {
        Ok(v) => v,
        Err(e) => return err_json("vault", &e),
    };
    let res = if real_bin {
        v.capture_recycle_bin(now_unix())
    } else {
        v.capture_recycle_from(Path::new(dir), now_unix())
    };
    match res {
        Ok(n) => json!({"kind": "vault", "mode": "capture", "ok": true, "captured": n, "usage": usage_json(&v)}).to_string(),
        Err(e) => err_json("vault", &e),
    }
}

fn vault_status(local: &Path) -> String {
    let v = match vault_open(local) {
        Ok(v) => v,
        Err(e) => return err_json("vault", &e),
    };
    json!({
        "kind": "vault",
        "mode": "status",
        "ok": true,
        "entries": entries_json(&v.list()),
        "usage": usage_json(&v),
    })
    .to_string()
}

fn vault_restore(local: &Path, id: &str, dir: Option<&str>) -> String {
    let mut v = match vault_open(local) {
        Ok(v) => v,
        Err(e) => return err_json("vault", &e),
    };
    let res = match dir {
        Some(d) => v.restore_to(id, Path::new(d)),
        None => v.restore(id),
    };
    match res {
        Ok(p) => json!({
            "kind": "vault",
            "mode": "restore",
            "ok": true,
            "restored": p.to_string_lossy(),
            "usage": usage_json(&v),
        })
        .to_string(),
        Err(e) => err_json("vault", &e),
    }
}

fn vault_delete(local: &Path, id: &str) -> String {
    let mut v = match vault_open(local) {
        Ok(v) => v,
        Err(e) => return err_json("vault", &e),
    };
    match v.delete_forever(id) {
        Ok(done) => json!({"kind": "vault", "mode": "delete", "ok": true, "deleted": done, "usage": usage_json(&v)}).to_string(),
        Err(e) => err_json("vault", &e),
    }
}

fn vault_keep(local: &Path, id: &str, days: u32) -> String {
    let mut v = match vault_open(local) {
        Ok(v) => v,
        Err(e) => return err_json("vault", &e),
    };
    match v.keep_days(id, days, now_unix()) {
        Ok(done) => json!({"kind": "vault", "mode": "keep", "ok": true, "kept": done}).to_string(),
        Err(e) => err_json("vault", &e),
    }
}

fn vault_purge(local: &Path) -> String {
    let mut v = match vault_open(local) {
        Ok(v) => v,
        Err(e) => return err_json("vault", &e),
    };
    match v.purge(now_unix()) {
        Ok(rep) => json!({
            "kind": "vault",
            "mode": "purge",
            "ok": true,
            "removed_expired": rep.removed_expired.len(),
            "removed_cap": rep.removed_cap.len(),
            "kept": rep.kept,
            "usage": usage_json(&v),
        })
        .to_string(),
        Err(e) => err_json("vault", &e),
    }
}

// ---------------------------------------------------------------------------
// Sync and backup jobs

fn jobs_dir(local: &Path) -> PathBuf {
    local.join("jobs")
}

fn job_def_json(d: &coredir_jobs::JobDef) -> Value {
    json!({
        "id": d.id,
        "name": d.name,
        "kind": d.kind.as_str(),
        "source": d.source,
        "target": d.target,
        "target_volume": d.target_volume,
        "verify": d.verify,
        "schedule": d.schedule,
    })
}

fn report_json(r: &coredir_jobs::JobReport, extra: Option<(&str, &str)>) -> Value {
    let mut v = json!({
        "ok": r.ok,
        "needs_confirm": r.needs_confirm,
        "copied": r.copied,
        "skipped": r.skipped,
        "deleted": r.deleted,
        "failed": r.failed,
        "bytes_copied": r.bytes_copied,
        "verify_failed": r.verify_failed,
        "delete_count": r.delete_count,
        "delete_bytes": r.delete_bytes,
        "open_skipped": r.open_skipped,
        "warnings": r.warnings,
        "ms": r.ms,
        "log_path": r.log_path,
    });
    if let Some((k, val)) = extra {
        v[k] = json!(val);
    }
    v
}

fn jobs_list(local: &Path) -> String {
    match coredir_jobs::load_jobs(&jobs_dir(local)) {
        Ok(jobs) => {
            let items: Vec<Value> = jobs.iter().map(job_def_json).collect();
            json!({"kind": "jobs", "mode": "list", "ok": true, "jobs": items}).to_string()
        }
        Err(e) => err_json("jobs", &e),
    }
}

fn jobs_save(local: &Path, kind: &str, source: &str, target: &str, name: &str, schedule: &str) -> String {
    let k = match kind {
        "mirror" => coredir_jobs::JobKind::Mirror,
        "twoway" => coredir_jobs::JobKind::Twoway,
        "backup" => coredir_jobs::JobKind::Backup,
        _ => return err_json("jobs", "kind must be mirror, twoway or backup"),
    };
    let sched = match coredir_jobs::schedule::normalize_schedule(schedule) {
        Ok(s) => s,
        Err(e) => return err_json("jobs", &e),
    };
    let target_volume = coredir_jobs::volume_id(Path::new(target)).unwrap_or_default();
    let def = coredir_jobs::JobDef {
        id: String::new(),
        name: name.to_string(),
        kind: k,
        source: source.to_string(),
        target: target.to_string(),
        target_volume,
        verify: false,
        schedule: sched,
    };
    match coredir_jobs::save_job(&jobs_dir(local), &def) {
        Ok(saved) => json!({"kind": "jobs", "mode": "save", "ok": true, "job": job_def_json(&saved)}).to_string(),
        Err(e) => err_json("jobs", &e),
    }
}

fn jobs_delete(local: &Path, id: &str) -> String {
    let mut v: Value = match serde_json::from_str(&json!({"kind": "jobs", "mode": "delete", "ok": true, "deleted": coredir_jobs::delete_job(&jobs_dir(local), id).unwrap_or(false)}).to_string()) {
        Ok(v) => v,
        Err(e) => return err_json("jobs", &e.to_string()),
    };
    v["id"] = json!(id);
    v.to_string()
}

fn jobs_sched(local: &Path, id: &str, sched: &str) -> String {
    let sched = match coredir_jobs::schedule::normalize_schedule(sched) {
        Ok(s) => s,
        Err(e) => return err_json("jobs", &e),
    };
    let mut jobs = match coredir_jobs::load_jobs(&jobs_dir(local)) {
        Ok(j) => j,
        Err(e) => return err_json("jobs", &e),
    };
    let Some(pos) = jobs.iter().position(|j| j.id == id) else {
        return err_json("jobs", &format!("job not found: {id}"));
    };
    jobs[pos].schedule = sched;
    match coredir_jobs::save_job(&jobs_dir(local), &jobs[pos]) {
        Ok(saved) => json!({"kind": "jobs", "mode": "sched", "ok": true, "id": id, "schedule": saved.schedule, "job": job_def_json(&saved)}).to_string(),
        Err(e) => err_json("jobs", &e),
    }
}

fn jobs_run(local: &Path, id: &str, flags: &[String]) -> String {
    let def = match coredir_jobs::load_jobs(&jobs_dir(local)) {
        Ok(jobs) => match jobs.into_iter().find(|j| j.id == id) {
            Some(d) => d,
            None => return err_json("jobs", &format!("job not found: {id}")),
        },
        Err(e) => return err_json("jobs", &e),
    };
    let mut opts = coredir_jobs::JobOptions::default();
    for f in flags {
        match f.as_str() {
            "dry" | "dry_run" | "dryrun" => opts.dry_run = true,
            "allow" | "mass" | "allow_mass_delete" => opts.allow_mass_delete = true,
            "verify" => opts.verify = true,
            other => return err_json("jobs", &format!("unknown job flag: {other}")),
        }
    }
    let t0 = Instant::now();
    match coredir_jobs::run_job(&jobs_dir(local), &def, &opts, now_unix()) {
        Ok(rep) => {
            let mut v = report_json(&rep, Some(("mode", "run")));
            v["kind"] = json!("jobs");
            v["id"] = json!(id);
            v["wall_ms"] = json!(t0.elapsed().as_secs_f64() * 1000.0);
            v.to_string()
        }
        Err(e) => err_json("jobs", &e),
    }
}

fn jobs_report(local: &Path, id: &str) -> String {
    match coredir_jobs::last_report(&jobs_dir(local), id) {
        Some(rep) => {
            let mut v = report_json(&rep, Some(("mode", "report")));
            v["kind"] = json!("jobs");
            v["found"] = json!(true);
            v["id"] = json!(id);
            v.to_string()
        }
        None => json!({"kind": "jobs", "mode": "report", "ok": false, "found": false, "error": "no report for this job"}).to_string(),
    }
}

// ---------------------------------------------------------------------------
// Tests

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_content_and_version_commands() {
        assert_eq!(parse_cmd("CONTENTINDEX", "D:\\docs"), Some(P3Cmd::ContentIndex("D:\\docs".into())));
        assert_eq!(parse_cmd("contentsearch", "\"exact phrase\""), Some(P3Cmd::ContentSearch("\"exact phrase\"".into())));
        assert_eq!(parse_cmd("CONTENTSTATUS", ""), Some(P3Cmd::ContentStatus));
        assert_eq!(parse_cmd("CONTENTCLEAR", ""), Some(P3Cmd::ContentClear));
        assert_eq!(parse_cmd("VERSIONWATCH", "D:\\docs"), Some(P3Cmd::VersionWatch("D:\\docs".into())));
        assert_eq!(parse_cmd("VERSIONSCAN", ""), Some(P3Cmd::VersionScan));
        assert_eq!(parse_cmd("VERSIONSCAN", "extra"), None);
        assert_eq!(parse_cmd("VERSIONSTATUS", ""), Some(P3Cmd::VersionStatus));
        assert_eq!(parse_cmd("VERSIONS", "D:\\a.txt"), Some(P3Cmd::Versions("D:\\a.txt".into())));
        assert_eq!(parse_cmd("VERSIONSAVE", "D:\\a.txt"), Some(P3Cmd::VersionSave("D:\\a.txt".into())));
        assert_eq!(
            parse_cmd("VERSIONRESTORE", "D:\\my docs\\a.txt|12"),
            Some(P3Cmd::VersionRestore("D:\\my docs\\a.txt".into(), 12))
        );
        assert_eq!(parse_cmd("VERSIONCOMPARE", "D:\\a.txt|x"), None);
        assert_eq!(parse_cmd("VERSIONPRUNE", ""), Some(P3Cmd::VersionPrune));
        assert_eq!(
            parse_cmd("VERSIONOPT", "first_of_day off"),
            Some(P3Cmd::VersionOpt("first_of_day".into(), "off".into()))
        );
        assert_eq!(parse_cmd("VERSIONOPT", "max_versions"), None);
    }

    #[test]
    fn parse_vault_and_job_commands() {
        assert_eq!(parse_cmd("VAULT", "on"), Some(P3Cmd::VaultOn(true)));
        assert_eq!(parse_cmd("VAULT", "off"), Some(P3Cmd::VaultOn(false)));
        assert_eq!(parse_cmd("VAULT", "maybe"), None);
        assert_eq!(parse_cmd("VAULTCAP", "512"), Some(P3Cmd::VaultCap(512)));
        assert_eq!(parse_cmd("VAULTDAYS", "30"), Some(P3Cmd::VaultDays(30)));
        assert_eq!(
            parse_cmd("VAULTADD", "D:\\a.txt|E:\\b.txt"),
            Some(P3Cmd::VaultAdd(vec!["D:\\a.txt".into(), "E:\\b.txt".into()]))
        );
        assert_eq!(parse_cmd("VAULTCAPTURE", "D:\\bin"), Some(P3Cmd::VaultCapture("D:\\bin".into())));
        assert_eq!(parse_cmd("VAULTCAPTUREBIN", ""), Some(P3Cmd::VaultCaptureBin));
        assert_eq!(parse_cmd("VAULTRESTORE", "v000001"), Some(P3Cmd::VaultRestore("v000001".into())));
        assert_eq!(
            parse_cmd("VAULTRESTORETO", "v000001|D:\\out"),
            Some(P3Cmd::VaultRestoreTo("v000001".into(), "D:\\out".into()))
        );
        assert_eq!(
            parse_cmd("VAULTKEEP", "v000001|60"),
            Some(P3Cmd::VaultKeep("v000001".into(), 60))
        );
        assert_eq!(parse_cmd("VAULTKEEP", "v000001"), None);
        assert_eq!(
            parse_cmd("JOBSAVE", "mirror|D:\\src|E:\\tgt|Daily"),
            Some(P3Cmd::JobSave {
                kind: "mirror".into(),
                source: "D:\\src".into(),
                target: "E:\\tgt".into(),
                name: "Daily".into(),
                schedule: "".into(),
            })
        );
        assert_eq!(
            parse_cmd("JOBSAVE", "backup|D:\\src|E:\\tgt|Daily|daily 02:00"),
            Some(P3Cmd::JobSave {
                kind: "backup".into(),
                source: "D:\\src".into(),
                target: "E:\\tgt".into(),
                name: "Daily".into(),
                schedule: "daily 02:00".into(),
            })
        );
        assert_eq!(parse_cmd("JOBSAVE", "mirror|D:\\src|E:\\tgt|Daily|hourly"), None);
        assert_eq!(parse_cmd("JOBSAVE", "copy|a|b"), None);
        assert_eq!(parse_cmd("JOBSCHED", "job-1|weekly 1 02:00"), Some(P3Cmd::JobSched("job-1".into(), "weekly 1 02:00".into())));
        assert_eq!(parse_cmd("JOBSCHED", "job-1|off"), Some(P3Cmd::JobSched("job-1".into(), "off".into())));
        assert_eq!(parse_cmd("JOBSCHED", "job-1|sometimes"), None);
        assert_eq!(parse_cmd("JOBSCHED", "job-1"), None);
        assert_eq!(
            parse_cmd("JOBRUN", "job-1|dry|allow"),
            Some(P3Cmd::JobRun { id: "job-1".into(), flags: vec!["dry".into(), "allow".into()] })
        );
        assert_eq!(
            parse_cmd("JOBRUN", "job-1"),
            Some(P3Cmd::JobRun { id: "job-1".into(), flags: vec![] })
        );
        assert_eq!(parse_cmd("JOBREPORT", "job-1"), Some(P3Cmd::JobReport("job-1".into())));
        assert_eq!(parse_cmd("NOPE", ""), None);
    }
}
