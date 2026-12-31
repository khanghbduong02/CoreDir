//! coredir-contentd: the CoreDir content index helper (Phase 3A).
//!
//! The helper owns the tantivy content index. The manager starts it on the
//! first content search and talks to it over a local named pipe
//! (`\\.\pipe\CoreDirContent.<pid>`); `--stdio` uses stdin/stdout instead
//! (tests and tools). It closes after 10 minutes idle (`--idle-ms N`).
//!
//! Commands are one line of text; every reply is one JSON line:
//!   INDEX <folder>   rebuild the index from all chosen folders (adds folder),
//!                    start the folder watcher; reply kind "index"
//!   SEARCH <query>   search; reply kind "search" with hits (limit 200)
//!   STATUS           counts, disk use, folders, watcher state; kind "status"
//!   CLEAR            remove the index and the folder list; kind "clear"
//!   QUIT             reply kind "quit" and exit 0
//! Unknown commands reply `{"kind":"error","ok":false,"error":"unknown command"}`.
//! `--no-watch` turns the folder watcher off (tests).

use coredir_content::{
    add_or_update_files, clear_index, folders_file, index_folders, index_stats, save_folders, search,
    with_folder, IndexOptions,
};
use serde_json::{json, Value};
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

const SEARCH_LIMIT: usize = 200;
const WATCH_DEBOUNCE_MS: u64 = 500;

fn default_index_dir() -> PathBuf {
    match std::env::var_os("LOCALAPPDATA") {
        Some(v) if !v.is_empty() => PathBuf::from(v).join("CoreDir").join("content-index"),
        _ => PathBuf::from(".coredir-content-index"),
    }
}

fn send(w: &mut dyn Write, v: Value) {
    let line = serde_json::to_string(&v).unwrap_or_else(|_| "{\"ok\":false,\"error\":\"json\"}".into());
    let _ = w.write_all(line.as_bytes());
    let _ = w.write_all(b"\n");
    let _ = w.flush();
}

struct Watcher {
    stop: Arc<AtomicBool>,
}

impl Watcher {
    fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.stop();
    }
}

struct State {
    index_dir: PathBuf,
    idle_ms: u64,
    options: IndexOptions,
    watch_enabled: bool,
    updates: Arc<AtomicU64>,
    lock: Arc<Mutex<()>>,
    watcher: Option<Watcher>,
}

impl State {
    fn watching(&self) -> bool {
        self.watcher.is_some()
    }

    fn stop_watcher(&mut self) {
        if let Some(mut w) = self.watcher.take() {
            w.stop();
        }
    }

    fn start_watcher(&mut self, folders: &[PathBuf]) {
        self.stop_watcher();
        if !self.watch_enabled {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        for folder in folders {
            let folder = folder.clone();
            let index_dir = self.index_dir.clone();
            let options = self.options.clone();
            let updates = self.updates.clone();
            let lock = self.lock.clone();
            let stop = stop.clone();
            std::thread::spawn(move || watch_folder(folder, index_dir, options, updates, lock, stop));
        }
        self.watcher = Some(Watcher { stop });
    }

    fn folders_json(&self) -> Value {
        Value::Array(
            folders_file(&self.index_dir)
                .iter()
                .map(|f| json!(f.to_string_lossy()))
                .collect(),
        )
    }

    fn status(&self) -> Value {
        let st = index_stats(&self.index_dir).unwrap_or_default();
        let ratio = if st.text_bytes > 0 {
            st.index_bytes as f64 / st.text_bytes as f64
        } else {
            0.0
        };
        json!({
            "kind": "status",
            "ok": true,
            "docs": st.docs,
            "text_bytes": st.text_bytes,
            "index_bytes": st.index_bytes,
            "ratio": ratio,
            "folders": self.folders_json(),
            "watching": self.watching(),
            "updates": self.updates.load(Ordering::Relaxed),
            "idle_ms": self.idle_ms,
        })
    }

    fn cmd_index(&mut self, folder: &str) -> Value {
        let folder = folder.trim();
        if folder.is_empty() {
            return json!({"kind":"index","ok":false,"error":"INDEX needs a folder"});
        }
        let path = PathBuf::from(folder);
        if !path.is_dir() {
            return json!({"kind":"index","ok":false,"error":format!("folder not found: {folder}")});
        }
        let lock = self.lock.clone();
        let _guard = lock.lock().unwrap_or_else(|p| p.into_inner());
        let folders = with_folder(&folders_file(&self.index_dir), &path);
        match index_folders(&self.index_dir, &folders, &self.options) {
            Ok(st) => {
                self.updates.store(0, Ordering::Relaxed);
                self.start_watcher(&folders);
                let ratio = if st.text_bytes > 0 {
                    st.index_bytes as f64 / st.text_bytes as f64
                } else {
                    0.0
                };
                json!({
                    "kind": "index",
                    "ok": true,
                    "docs": st.docs,
                    "text_bytes": st.text_bytes,
                    "index_bytes": st.index_bytes,
                    "ratio": ratio,
                    "skipped": st.skipped,
                    "errors": st.errors,
                    "ms": st.ms,
                    "folders": self.folders_json(),
                    "watching": self.watching(),
                })
            }
            Err(e) => json!({"kind":"index","ok":false,"error":e}),
        }
    }

    fn cmd_search(&self, query: &str) -> Value {
        let query = query.trim();
        if query.is_empty() {
            return json!({"kind":"search","ok":false,"error":"SEARCH needs a query"});
        }
        match search(&self.index_dir, query, SEARCH_LIMIT) {
            Ok(rep) => {
                let hits: Vec<Value> = rep
                    .hits
                    .iter()
                    .map(|h| {
                        json!({
                            "path": h.path,
                            "name": h.name,
                            "size": h.size,
                            "mtime": h.mtime,
                            "score": h.score,
                        })
                    })
                    .collect();
                json!({
                    "kind": "search",
                    "ok": true,
                    "hits": hits,
                    "total": rep.total,
                    "ms": rep.ms,
                })
            }
            Err(e) => json!({"kind":"search","ok":false,"error":e}),
        }
    }

    fn cmd_clear(&mut self) -> Value {
        let lock = self.lock.clone();
        let _guard = lock.lock().unwrap_or_else(|p| p.into_inner());
        self.stop_watcher();
        match clear_index(&self.index_dir) {
            Ok(()) => {
                self.updates.store(0, Ordering::Relaxed);
                let _ = save_folders(&self.index_dir, &[]);
                json!({"kind":"clear","ok":true})
            }
            Err(e) => json!({"kind":"clear","ok":false,"error":e}),
        }
    }
}

/// Read `ReadDirectoryChangesW` records: `(action, relative name)` pairs.
fn parse_notes(buf: &[u8]) -> Vec<(u32, String)> {
    let mut out = Vec::new();
    let mut off = 0usize;
    while off + 12 <= buf.len() {
        let next = u32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]]) as usize;
        let action = u32::from_le_bytes([buf[off + 4], buf[off + 5], buf[off + 6], buf[off + 7]]);
        let len = u32::from_le_bytes([buf[off + 8], buf[off + 9], buf[off + 10], buf[off + 11]]) as usize;
        let start = off + 12;
        if len % 2 != 0 || len == 0 || start + len > buf.len() {
            break;
        }
        let mut units = Vec::with_capacity(len / 2);
        for k in (0..len).step_by(2) {
            units.push(u16::from_le_bytes([buf[start + k], buf[start + k + 1]]));
        }
        out.push((action, String::from_utf16_lossy(&units)));
        if next == 0 {
            break;
        }
        if next < 12 || off + next > buf.len() {
            break;
        }
        off += next;
    }
    out
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>, depth: usize) {
    if depth > 32 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for ent in rd.flatten() {
        let Ok(ft) = ent.file_type() else { continue };
        if ft.is_dir() {
            collect_files(&ent.path(), out, depth + 1);
        } else if ft.is_file() {
            out.push(ent.path());
        }
    }
}

/// Watch one folder subtree with `ReadDirectoryChangesW` and update the
/// content index after a 500 ms quiet period (new, changed and deleted files).
fn watch_folder(
    folder: PathBuf,
    index_dir: PathBuf,
    options: IndexOptions,
    updates: Arc<AtomicU64>,
    lock: Arc<Mutex<()>>,
    stop: Arc<AtomicBool>,
) {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, ReadDirectoryChangesW, FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY,
        FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
        FILE_NOTIFY_CHANGE_SIZE, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        OPEN_EXISTING,
    };
    let wide: Vec<u16> = folder.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let handle = match unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            FILE_LIST_DIRECTORY.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            None,
        )
    } {
        Ok(h) => h,
        Err(_) => return,
    };
    let mut buf = vec![0u64; 8192]; // 64 KiB, 8-byte aligned
    let filter = FILE_NOTIFY_CHANGE_FILE_NAME
        | FILE_NOTIFY_CHANGE_DIR_NAME
        | FILE_NOTIFY_CHANGE_LAST_WRITE
        | FILE_NOTIFY_CHANGE_SIZE;
    while !stop.load(Ordering::Relaxed) {
        let mut returned = 0u32;
        let res = unsafe {
            ReadDirectoryChangesW(
                handle,
                buf.as_mut_ptr() as *mut core::ffi::c_void,
                (buf.len() * 8) as u32,
                true,
                filter,
                Some(&mut returned),
                None,
                None,
            )
        };
        if res.is_err() {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
            continue;
        }
        let n = (returned as usize).min(buf.len() * 8);
        if n == 0 {
            continue; // overflow: the next change triggers an update again
        }
        let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u8, n) };
        let notes = parse_notes(bytes);
        if notes.is_empty() {
            continue;
        }
        let mut paths: Vec<PathBuf> = Vec::new();
        for (_action, name) in &notes {
            let p = folder.join(name);
            if name.ends_with(".coredir-part") {
                continue;
            }
            if let Ok(ft) = std::fs::symlink_metadata(&p) {
                if ft.is_dir() {
                    collect_files(&p, &mut paths, 0);
                } else {
                    paths.push(p);
                }
            } else {
                // Deleted or renamed away: remove its old document.
                paths.push(p);
            }
        }
        if paths.is_empty() {
            continue;
        }
        std::thread::sleep(Duration::from_millis(WATCH_DEBOUNCE_MS));
        let _guard = lock.lock().unwrap_or_else(|p| p.into_inner());
        if stop.load(Ordering::Relaxed) || !index_dir.join("meta.json").is_file() {
            continue;
        }
        paths.sort();
        paths.dedup();
        if let Ok(n) = add_or_update_files(&index_dir, &paths, &options) {
            if n > 0 {
                updates.fetch_add(n as u64, Ordering::Relaxed);
            }
        }
    }
    unsafe {
        let _ = CloseHandle(handle);
    }
}

/// Create the named pipe server (not yet connected).
fn make_pipe(name: &str) -> Result<windows::Win32::Foundation::HANDLE, String> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
    use windows::Win32::System::Pipes::{
        CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
    };
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let handle = unsafe {
        CreateNamedPipeW(
            PCWSTR(wide.as_ptr()),
            PIPE_ACCESS_DUPLEX,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
            PIPE_UNLIMITED_INSTANCES,
            65536,
            65536,
            0,
            None,
        )
    };
    if handle == INVALID_HANDLE_VALUE || handle.is_invalid() {
        return Err("CreateNamedPipeW failed".into());
    }
    Ok(handle)
}

/// Input source of the command loop: stdin lines (stdio mode, read on a
/// thread) or the connected named pipe (polled in the loop itself).
enum Input {
    Channel(mpsc::Receiver<String>),
    Pipe { handle: windows::Win32::Foundation::HANDLE, pending: Vec<u8> },
}

fn take_pipe_line(pending: &mut Vec<u8>) -> Option<String> {
    let pos = pending.iter().position(|&b| b == b'\n')?;
    let line: Vec<u8> = pending.drain(..=pos).collect();
    Some(String::from_utf8_lossy(&line).trim().to_string())
}

/// Read what the pipe has now. `Ok(true)`: bytes were appended to `pending`;
/// `Ok(false)`: no data yet; `Err(())`: the client closed the pipe.
fn read_pipe_some(
    handle: windows::Win32::Foundation::HANDLE,
    pending: &mut Vec<u8>,
) -> Result<bool, ()> {
    use windows::Win32::Storage::FileSystem::ReadFile;
    use windows::Win32::System::Pipes::PeekNamedPipe;
    let mut avail: u32 = 0;
    if unsafe { PeekNamedPipe(handle, None, 0, None, Some(&mut avail), None) }.is_err() {
        return Err(());
    }
    if avail == 0 {
        return Ok(false);
    }
    let mut buf = [0u8; 8192];
    let n = (avail as usize).min(buf.len());
    let mut got: u32 = 0;
    if unsafe { ReadFile(handle, Some(&mut buf[..n]), Some(&mut got), None) }.is_err() || got == 0 {
        return Err(());
    }
    pending.extend_from_slice(&buf[..got as usize]);
    Ok(true)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut index_dir: Option<PathBuf> = None;
    let mut idle_ms: u64 = std::env::var("COREDIR_CONTENT_IDLE_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|n| *n > 0)
        .unwrap_or(600_000);
    let mut use_stdio = false;
    let mut watch_enabled = true;
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--index-dir" => {
                if let Some(v) = args.get(i + 1) {
                    index_dir = Some(PathBuf::from(v));
                    i += 1;
                }
            }
            "--idle-ms" => {
                if let Some(v) = args.get(i + 1) {
                    if let Ok(n) = v.parse::<u64>() {
                        idle_ms = n.max(1);
                    }
                    i += 1;
                }
            }
            "--stdio" => use_stdio = true,
            // Named pipe is the default transport; accepted explicitly for the
            // manager and for scripts.
            "--pipe" => {}
            "--no-watch" => watch_enabled = false,
            other => {
                eprintln!("coredir-contentd: unknown argument {other}");
                std::process::exit(2);
            }
        }
        i += 1;
    }
    let index_dir = index_dir
        .or_else(|| std::env::var_os("COREDIR_CONTENT_INDEX_DIR").filter(|v| !v.is_empty()).map(PathBuf::from))
        .unwrap_or_else(default_index_dir);
    let _ = std::fs::create_dir_all(&index_dir);
    let mut state = State {
        index_dir: index_dir.clone(),
        idle_ms,
        options: IndexOptions::default(),
        watch_enabled,
        updates: Arc::new(AtomicU64::new(0)),
        lock: Arc::new(Mutex::new(())),
        watcher: None,
    };

    // Transport: named pipe by default, stdin/stdout with --stdio. The pipe
    // input is polled with PeekNamedPipe: a synchronous ReadFile left pending
    // blocks WriteFile on the same pipe handle, which stalls every reply
    // (D-100 fix).
    let (mut input, mut writer): (Input, Box<dyn Write>) = if use_stdio {
        println!(
            "{}",
            json!({"event":"ready","kind":"ready","pipe":"stdio","pid":std::process::id(),"index_dir":index_dir.to_string_lossy()})
        );
        let _ = std::io::stdout().flush();
        let (tx, rx) = mpsc::channel::<String>();
        let stdin = std::io::stdin();
        std::thread::spawn(move || {
            let mut br = BufReader::new(stdin);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match br.read_until(b'\n', &mut buf) {
                    Ok(0) => break,
                    Ok(_) => {
                        let line = String::from_utf8_lossy(&buf).trim().to_string();
                        if tx.send(line).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        });
        (Input::Channel(rx), Box::new(std::io::stdout()))
    } else {
        let name = format!(r"\\.\pipe\CoreDirContent.{}", std::process::id());
        let handle = match make_pipe(&name) {
            Ok(h) => h,
            Err(e) => {
                eprintln!("coredir-contentd: {e}");
                std::process::exit(1);
            }
        };
        println!(
            "{}",
            json!({"event":"ready","kind":"ready","pipe":name,"pid":std::process::id(),"index_dir":index_dir.to_string_lossy()})
        );
        let _ = std::io::stdout().flush();
        if let Err(e) = unsafe { windows::Win32::System::Pipes::ConnectNamedPipe(handle, None) } {
            // ERROR_PIPE_CONNECTED (535 = 0x80070217 as an HRESULT) means the
            // client connected between our ready line and this call: the pipe
            // is connected, so go on instead of failing.
            if e.code().0 as u32 != 0x8007_0217 {
                eprintln!("coredir-contentd: connect: {e}");
                std::process::exit(1);
            }
        }
        let file = unsafe { File::from_raw_handle(handle.0) };
        let raw = windows::Win32::Foundation::HANDLE(file.as_raw_handle());
        (Input::Pipe { handle: raw, pending: Vec::new() }, Box::new(file))
    };

    let mut last_activity = Instant::now();
    'main: loop {
        let line = match &mut input {
            Input::Channel(rx) => {
                let remaining = Duration::from_millis(state.idle_ms).saturating_sub(last_activity.elapsed());
                if remaining.is_zero() {
                    break; // idle timeout: exit 0
                }
                match rx.recv_timeout(remaining) {
                    Ok(l) => l,
                    Err(mpsc::RecvTimeoutError::Timeout) => break,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
            Input::Pipe { handle, pending } => loop {
                if let Some(l) = take_pipe_line(pending) {
                    break l;
                }
                let remaining = Duration::from_millis(state.idle_ms).saturating_sub(last_activity.elapsed());
                if remaining.is_zero() {
                    break 'main;
                }
                match read_pipe_some(*handle, pending) {
                    Ok(true) => continue,
                    Ok(false) => std::thread::sleep(Duration::from_millis(5)),
                    Err(()) => break 'main,
                }
            },
        };
        last_activity = Instant::now();
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let (verb, rest) = match line.split_once(' ') {
            Some((v, r)) => (v, r.trim()),
            None => (line, ""),
        };
        match verb.to_ascii_uppercase().as_str() {
            "QUIT" => {
                send(&mut writer, json!({"kind":"quit","ok":true}));
                break;
            }
            "STATUS" => {
                let v = state.status();
                send(&mut writer, v);
            }
            "INDEX" => {
                let v = state.cmd_index(rest);
                send(&mut writer, v);
            }
            "SEARCH" => {
                let v = state.cmd_search(rest);
                send(&mut writer, v);
            }
            "CLEAR" => {
                let v = state.cmd_clear();
                send(&mut writer, v);
            }
            _ => send(
                &mut writer,
                json!({"kind":"error","ok":false,"error":"unknown command"}),
            ),
        }
    }
    state.stop_watcher();
}
