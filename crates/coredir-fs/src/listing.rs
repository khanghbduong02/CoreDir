//! Directory listing on an I/O completion port worker pool.
//!
//! An `Open` request opens the folder with `FILE_FLAG_OVERLAPPED` and reads it
//! with asynchronous `NtQueryDirectoryFile` calls on a handle associated with
//! the pool's completion port. A pool thread takes each completion, parses the
//! `FILE_DIRECTORY_INFORMATION` entries into the flat arena, issues the next
//! read, and sorts the 32-bit index list on the same worker thread when the
//! read is done. A `Sort` request re-sorts an existing arena on a worker.
//!
//! A newer request generation supersedes an older one: the older job lets its
//! one pending read finish, closes its handle and recycles the arena for the
//! next request; its result is not sent.
//!
//! Windows returns names, attributes, sizes and dates together from the
//! directory index in one read, so one pass fills the arena (decision D-029).

use coredir_core::{
    RowArena, SortSpec, FLAG_DIR, FLAG_HIDDEN, FLAG_READONLY, FLAG_REPARSE, FLAG_SYSTEM,
};
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, BOOLEAN, HANDLE, HWND, INVALID_HANDLE_VALUE, LPARAM, NTSTATUS, STATUS_NO_MORE_FILES,
    STATUS_PENDING, WPARAM,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, SetFileCompletionNotificationModes, FILE_ATTRIBUTE_DIRECTORY,
    FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_ATTRIBUTE_SYSTEM, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::{
    CreateIoCompletionPort, GetQueuedCompletionStatus, IO_STATUS_BLOCK, PostQueuedCompletionStatus,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::Wdk::Storage::FileSystem::{FileDirectoryInformation, NtQueryDirectoryFile};

use crate::utf16_to_utf8;

/// Read buffer per active listing job (1 MB holds about 8,000 entries).
const READ_BUFFER_BYTES: usize = 1 << 20;
/// Completion key bit that marks an I/O completion (start packets have it clear).
const COMPLETION_BIT: usize = 1 << 63;
const SHUTDOWN_KEY: usize = usize::MAX;
/// `SetFileCompletionNotificationModes` flag: no completion packet when the
/// call returns a status other than STATUS_PENDING.
const SKIP_COMPLETION_ON_SUCCESS: u8 = 1;

/// One request for the pool. `generation` must increase for each new request
/// (newest wins). `folder = Some(path)` reads the folder then sorts it;
/// `folder = None` re-sorts `arena`. `arena` is reused when given, otherwise
/// the pool's spare arena is used or a new one is allocated.
pub struct ListRequest {
    pub generation: u64,
    pub folder: Option<Vec<u16>>,
    pub sort: SortSpec,
    pub arena: Option<RowArena>,
    /// Password for an encrypted archive folder (never stored on disk).
    pub password: Option<String>,
    /// Include hidden and system entries (Ctrl+H in the app).
    pub show_hidden: bool,
}

/// Result of one request, sent on the channel given to `ListPool::spawn`.
pub struct ListDone {
    pub generation: u64,
    /// True for a folder read, false for a re-sort.
    pub opened: bool,
    /// Sort order the worker used.
    pub sort: SortSpec,
    pub arena: RowArena,
    pub error: Option<String>,
    /// Non-fatal warning of the folder read (for example a huge archive).
    pub warning: Option<String>,
    pub read_ms: f64,
    pub sort_ms: f64,
}

#[derive(Clone, Copy)]
struct SendHandle(HANDLE);
// Handles are plain kernel object values; the pool threads use them through
// the job mutex and the completion port.
unsafe impl Send for SendHandle {}
unsafe impl Sync for SendHandle {}

#[derive(Clone, Copy)]
struct SendHwnd(HWND);
unsafe impl Send for SendHwnd {}
unsafe impl Sync for SendHwnd {}

struct Shared {
    iocp: SendHandle,
    jobs: Mutex<HashMap<u64, Arc<Mutex<Job>>>>,
    next_id: AtomicU64,
    latest: AtomicU64,
    spare: Mutex<Option<RowArena>>,
    done_tx: Sender<ListDone>,
    notify_msg: u32,
    hwnd: SendHwnd,
}

/// Handle to the listing worker pool. Lives for the process lifetime.
pub struct ListPool {
    shared: Arc<Shared>,
}

impl ListPool {
    /// Start `threads` workers waiting on a new completion port. Results are
    /// sent on `done_tx`; when `hwnd` is not null, `notify_msg` is posted to it
    /// after each result.
    pub fn spawn(
        threads: usize,
        hwnd: HWND,
        notify_msg: u32,
        done_tx: Sender<ListDone>,
    ) -> Result<Self, String> {
        // FileHandle = INVALID_HANDLE_VALUE with no existing port creates a new
        // completion port (NULL as FileHandle fails with ERROR_INVALID_HANDLE).
        let iocp = unsafe { CreateIoCompletionPort(INVALID_HANDLE_VALUE, HANDLE::default(), 0, 0) }
            .map_err(|e| format!("CreateIoCompletionPort: {e}"))?;
        let shared = Arc::new(Shared {
            iocp: SendHandle(iocp),
            jobs: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
            latest: AtomicU64::new(0),
            spare: Mutex::new(None),
            done_tx,
            notify_msg,
            hwnd: SendHwnd(hwnd),
        });
        for i in 0..threads.max(1) {
            let s = Arc::clone(&shared);
            std::thread::Builder::new()
                .name(format!("list-{i}"))
                .spawn(move || worker_loop(&s))
                .map_err(|e| format!("spawn list worker: {e}"))?;
        }
        Ok(Self { shared })
    }

    /// Queue a request. Returns at once; the work runs on the pool.
    pub fn request(&self, req: ListRequest) {
        let s = &self.shared;
        s.latest.store(req.generation, Ordering::Relaxed);
        let id = s.next_id.fetch_add(1, Ordering::Relaxed);
        let job = Arc::new(Mutex::new(Job::new(id, req)));
        s.jobs.lock().unwrap().insert(id, job);
        unsafe {
            let _ = PostQueuedCompletionStatus(s.iocp.0, 0, id as usize, None);
        }
    }
}

fn worker_loop(shared: &Shared) {
    loop {
        let mut bytes = 0u32;
        let mut key = 0usize;
        let mut ov: *mut windows::Win32::System::IO::OVERLAPPED = std::ptr::null_mut();
        let ok = unsafe {
            GetQueuedCompletionStatus(shared.iocp.0, &mut bytes, &mut key, &mut ov, u32::MAX)
        }
        .is_ok();
        if !ok && ov.is_null() {
            // No packet: the port is closed. (A failed I/O still delivers a
            // packet with GetQueuedCompletionStatus returning FALSE.)
            break;
        }
        if key == SHUTDOWN_KEY {
            break;
        }
        let is_completion = key & COMPLETION_BIT != 0;
        let id = (key & !COMPLETION_BIT) as u64;
        let job = { shared.jobs.lock().unwrap().get(&id).cloned() };
        if let Some(j) = job {
            let mut job = j.lock().unwrap();
            if is_completion {
                job.on_complete(shared);
            } else {
                job.start(shared);
            }
        }
    }
}

/// Fixed part of `FILE_DIRECTORY_INFORMATION` (the name follows it).
#[repr(C)]
#[derive(Clone, Copy)]
struct DirEntryHeader {
    next_entry_offset: u32,
    file_index: u32,
    creation_time: i64,
    last_access_time: i64,
    last_write_time: i64,
    change_time: i64,
    end_of_file: i64,
    allocation_size: i64,
    file_attributes: u32,
    file_name_length: u32,
}
const ENTRY_HEADER: usize = 64;

struct Job {
    id: u64,
    gen: u64,
    opened: bool,
    folder: Option<Vec<u16>>,
    sort: SortSpec,
    arena: Option<RowArena>,
    handle: SendHandle,
    handle_open: bool,
    pending: bool,
    finished: bool,
    buf: Vec<u64>,
    iosb: IO_STATUS_BLOCK,
    name_buf: Vec<u8>,
    read_start: Instant,
    read_ms: f64,
    sort_ms: f64,
    password: Option<String>,
    warning: Option<String>,
    show_hidden: bool,
}

// `IO_STATUS_BLOCK` holds a union with a pointer and `HANDLE` is a raw pointer
// wrapper, so the compiler cannot see that a job is Send. A job is only used
// through its mutex (one pool thread at a time) and its handle stays on the
// pool's completion port until the job finishes.
unsafe impl Send for Job {}

impl Job {
    fn new(id: u64, req: ListRequest) -> Self {
        Self {
            id,
            gen: req.generation,
            opened: req.folder.is_some(),
            folder: req.folder,
            sort: req.sort,
            arena: req.arena,
            handle: SendHandle(HANDLE::default()),
            handle_open: false,
            pending: false,
            finished: false,
            buf: Vec::new(),
            iosb: IO_STATUS_BLOCK::default(),
            name_buf: Vec::with_capacity(256),
            read_start: Instant::now(),
            read_ms: 0.0,
            sort_ms: 0.0,
            password: req.password,
            warning: None,
            show_hidden: req.show_hidden,
        }
    }

    fn start(&mut self, shared: &Shared) {
        if self.stale(shared) {
            self.finish_cancelled(shared);
            return;
        }
        let mut arena = self
            .arena
            .take()
            .or_else(|| shared.spare.lock().unwrap().take())
            .unwrap_or_default();
        let Some(folder) = self.folder.take() else {
            // Re-sort an existing arena.
            let t = Instant::now();
            arena.sort(self.sort);
            self.sort_ms = elapsed_ms(t);
            self.finish(shared, arena, None);
            return;
        };
        arena.clear_rows();
        arena.set_parent(&folder);
        // Phase 2D: a path inside an archive (or the archive file itself) is
        // listed from the archive on this worker thread; the app and the
        // virtual list do not see a difference.
        let folder_text = String::from_utf16_lossy(&folder);
        if let Some(ar) = coredir_archive::split_archive_path(&folder_text) {
            let t = Instant::now();
            let res = coredir_archive::list_folder(&ar.archive, &ar.inner, self.password.take().as_deref());
            self.read_ms = elapsed_ms(t);
            match res {
                Ok(listing) => {
                    for e in &listing.entries {
                        arena.push(&e.name, e.size, e.mtime, e.attrs);
                    }
                    let t = Instant::now();
                    arena.sort(self.sort);
                    self.sort_ms = elapsed_ms(t);
                    self.warning = listing.warning;
                    self.finish(shared, arena, None);
                }
                Err(msg) => {
                    self.arena = Some(arena);
                    self.finish_error(shared, msg);
                }
            }
            return;
        }
        let handle = match open_directory(&folder) {
            Ok(h) => h,
            Err(msg) => {
                self.arena = Some(arena);
                self.finish_error(shared, msg);
                return;
            }
        };
        let key = (self.id as usize) | COMPLETION_BIT;
        if let Err(e) = unsafe { CreateIoCompletionPort(handle, shared.iocp.0, key, 0) } {
            unsafe {
                let _ = CloseHandle(handle);
            }
            self.arena = Some(arena);
            self.finish_error(shared, format!("I/O completion port: {e}"));
            return;
        }
        unsafe {
            let _ = SetFileCompletionNotificationModes(handle, SKIP_COMPLETION_ON_SUCCESS);
        }
        self.handle = SendHandle(handle);
        self.handle_open = true;
        self.buf = vec![0u64; READ_BUFFER_BYTES / 8];
        self.arena = Some(arena);
        self.read_start = Instant::now();
        self.pump(shared, None);
    }

    fn on_complete(&mut self, shared: &Shared) {
        if self.finished || !self.pending {
            return;
        }
        self.pending = false;
        let status = unsafe { self.iosb.Anonymous.Status };
        self.pump(shared, Some(status));
    }

    /// Issue reads until one is pending, the folder is done, or it fails.
    /// `status = Some(s)` continues from a completed read; `None` starts a
    /// new scan.
    fn pump(&mut self, shared: &Shared, mut status: Option<NTSTATUS>) {
        let mut restart = true;
        loop {
            if self.stale(shared) {
                self.finish_cancelled(shared);
                return;
            }
            let st = match status.take() {
                Some(s) => s,
                None => {
                    self.iosb = IO_STATUS_BLOCK::default();
                    // ApcContext must be non-NULL: the I/O manager posts the
                    // completion packet only for a tagged asynchronous request;
                    // the packet's overlapped pointer is this value.
                    unsafe {
                        NtQueryDirectoryFile(
                            self.handle.0,
                            HANDLE::default(),
                            None,
                            Some(&mut self.iosb as *mut IO_STATUS_BLOCK as *const c_void),
                            &mut self.iosb,
                            self.buf.as_mut_ptr() as *mut c_void,
                            READ_BUFFER_BYTES as u32,
                            FileDirectoryInformation,
                            BOOLEAN(0),
                            None,
                            BOOLEAN(if restart { 1 } else { 0 }),
                        )
                    }
                }
            };
            restart = false;
            if st == STATUS_PENDING {
                self.pending = true;
                return;
            }
            if st == STATUS_NO_MORE_FILES {
                self.finish_ok(shared);
                return;
            }
            if st.0 >= 0 {
                let info = self.iosb.Information;
                if info == 0 {
                    self.finish_ok(shared);
                    return;
                }
                self.parse(info.min(self.buf.len() * 8));
                continue;
            }
            self.finish_error(shared, describe_status(st));
            return;
        }
    }

    fn parse(&mut self, bytes: usize) {
        let Job { arena, name_buf, buf, show_hidden, .. } = self;
        let arena = arena.as_mut().expect("arena available while reading");
        let base = buf.as_ptr() as *const u8;
        let mut off = 0usize;
        loop {
            if off + ENTRY_HEADER > bytes {
                break;
            }
            // SAFETY: the buffer is 8-byte aligned and the bounds are checked above.
            let h = unsafe { std::ptr::read_unaligned(base.add(off) as *const DirEntryHeader) };
            let name_bytes = h.file_name_length as usize;
            let start = off + ENTRY_HEADER;
            if start + name_bytes > bytes {
                break;
            }
            let units = unsafe {
                std::slice::from_raw_parts(base.add(start) as *const u16, name_bytes / 2)
            };
            let is_dot = units.len() == 1 && units[0] == b'.' as u16;
            let is_dotdot =
                units.len() == 2 && units[0] == b'.' as u16 && units[1] == b'.' as u16;
            if !is_dot && !is_dotdot {
                utf16_to_utf8(units, name_buf);
                // SAFETY: `utf16_to_utf8` always writes valid UTF-8.
                let name = unsafe { std::str::from_utf8_unchecked(name_buf) };
                let flags = flag_bits(h.file_attributes);
                // Hidden and system items stay out of the list unless the
                // user turned them on (the File Explorer default, D-109).
                if !*show_hidden && flags & (FLAG_HIDDEN | FLAG_SYSTEM) != 0 {
                    if h.next_entry_offset == 0 {
                        break;
                    }
                    let next = h.next_entry_offset as usize;
                    if next < ENTRY_HEADER || off + next > bytes {
                        break;
                    }
                    off += next;
                    continue;
                }
                let is_dir = flags & FLAG_DIR != 0;
                let size = if is_dir { 0 } else { h.end_of_file.max(0) as u64 };
                arena.push(name, size, h.last_write_time as u64, flags);
            }
            if h.next_entry_offset == 0 {
                break;
            }
            let next = h.next_entry_offset as usize;
            if next < ENTRY_HEADER || off + next > bytes {
                break;
            }
            off += next;
        }
    }

    #[inline]
    fn stale(&self, shared: &Shared) -> bool {
        self.gen < shared.latest.load(Ordering::Relaxed)
    }

    fn finish_ok(&mut self, shared: &Shared) {
        self.read_ms = elapsed_ms(self.read_start);
        let mut arena = self.arena.take().unwrap_or_default();
        let t = Instant::now();
        arena.sort(self.sort);
        self.sort_ms = elapsed_ms(t);
        self.finish(shared, arena, None);
    }

    fn finish_error(&mut self, shared: &Shared, msg: String) {
        self.read_ms = elapsed_ms(self.read_start);
        let arena = self.arena.take().unwrap_or_default();
        self.finish(shared, arena, Some(msg));
    }

    /// Superseded by a newer request: close the handle, keep the arena as the
    /// pool's spare, send nothing.
    fn finish_cancelled(&mut self, shared: &Shared) {
        if self.finished {
            return;
        }
        self.finished = true;
        self.close_handle();
        shared.jobs.lock().unwrap().remove(&self.id);
        if let Some(a) = self.arena.take() {
            let mut spare = shared.spare.lock().unwrap();
            if spare.is_none() {
                let mut a = a;
                a.clear_rows();
                *spare = Some(a);
            }
        }
    }

    fn finish(&mut self, shared: &Shared, arena: RowArena, error: Option<String>) {
        if self.finished {
            return;
        }
        self.finished = true;
        self.pending = false;
        self.close_handle();
        shared.jobs.lock().unwrap().remove(&self.id);
        if self.stale(shared) {
            let mut spare = shared.spare.lock().unwrap();
            if spare.is_none() {
                let mut a = arena;
                a.clear_rows();
                *spare = Some(a);
            }
            return;
        }
        let done = ListDone {
            generation: self.gen,
            opened: self.opened,
            sort: self.sort,
            arena,
            error,
            warning: self.warning.take(),
            read_ms: self.read_ms,
            sort_ms: self.sort_ms,
        };
        if shared.done_tx.send(done).is_ok() && !shared.hwnd.0 .0.is_null() {
            unsafe {
                let _ = PostMessageW(shared.hwnd.0, shared.notify_msg, WPARAM(0), LPARAM(0));
            }
        }
    }

    fn close_handle(&mut self) {
        if self.handle_open {
            unsafe {
                let _ = CloseHandle(self.handle.0);
            }
            self.handle_open = false;
        }
    }
}

fn open_directory(folder: &[u16]) -> Result<HANDLE, String> {
    let mut wide: Vec<u16> = Vec::with_capacity(folder.len() + 1);
    wide.extend_from_slice(folder);
    if wide.last() != Some(&0) {
        wide.push(0);
    }
    let share = windows::Win32::Storage::FileSystem::FILE_SHARE_MODE(
        FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0 | FILE_SHARE_DELETE.0,
    );
    let flags = windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(
        FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OVERLAPPED.0,
    );
    unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            FILE_LIST_DIRECTORY.0,
            share,
            None,
            OPEN_EXISTING,
            flags,
            None,
        )
    }
    .map_err(|e| describe_win32((e.code().0 as u32) & 0xFFFF))
}

fn describe_win32(code: u32) -> String {
    match code {
        2 | 3 => format!("The folder was not found (Windows error {code})"),
        5 => "Access is denied (Windows error 5)".to_string(),
        _ => format!("Cannot open the folder (Windows error {code})"),
    }
}

fn describe_status(st: NTSTATUS) -> String {
    let code = st.0 as u32;
    match code {
        0xC000_0022 => "Access is denied (Windows status 0xC0000022)".to_string(),
        0xC000_0034 | 0xC000_003A => {
            format!("The folder was not found (Windows status 0x{code:08X})")
        }
        0xC000_0103 => "This is not a folder (Windows status 0xC0000103)".to_string(),
        _ => format!("Cannot read the folder (Windows status 0x{code:08X})"),
    }
}

#[inline]
fn flag_bits(attrs: u32) -> u32 {
    let mut flags = 0u32;
    if attrs & FILE_ATTRIBUTE_DIRECTORY.0 != 0 {
        flags |= FLAG_DIR;
    }
    if attrs & FILE_ATTRIBUTE_HIDDEN.0 != 0 {
        flags |= FLAG_HIDDEN;
    }
    if attrs & FILE_ATTRIBUTE_SYSTEM.0 != 0 {
        flags |= FLAG_SYSTEM;
    }
    if attrs & FILE_ATTRIBUTE_READONLY.0 != 0 {
        flags |= FLAG_READONLY;
    }
    if attrs & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
        flags |= FLAG_REPARSE;
    }
    flags
}

#[inline]
fn elapsed_ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::to_full_path_utf16;
    use coredir_core::SortKey;
    use std::path::PathBuf;
    use std::sync::mpsc::{self, Receiver};
    use std::time::Duration;

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(tag: &str) -> Self {
            let p = std::env::temp_dir().join(format!(
                "coredir-fs-test-{tag}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn pool() -> (ListPool, Receiver<ListDone>) {
        let (tx, rx) = mpsc::channel();
        let pool = ListPool::spawn(2, HWND::default(), 0, tx).unwrap();
        (pool, rx)
    }

    fn open(pool: &ListPool, rx: &Receiver<ListDone>, gen: u64, dir: &TempDir, sort: SortSpec) -> ListDone {
        let folder = to_full_path_utf16(dir.0.to_str().unwrap());
        pool.request(ListRequest { generation: gen, folder: Some(folder), sort, arena: None, password: None, show_hidden: false });
        rx.recv_timeout(Duration::from_secs(5)).expect("list result")
    }

    fn names(a: &RowArena) -> Vec<&str> {
        a.order().iter().map(|&i| a.name(i as usize)).collect()
    }

    #[test]
    fn lists_names_dirs_sizes_and_sorts() {
        let dir = TempDir::new("basic");
        std::fs::write(dir.0.join("beta.txt"), b"hello").unwrap();
        std::fs::write(dir.0.join("Alpha.TXT"), b"hello world!").unwrap();
        std::fs::create_dir(dir.0.join("sub")).unwrap();
        std::fs::write(dir.0.join("notes.md"), b"").unwrap();
        std::fs::write(dir.0.join("résumé 日本語.txt"), b"x").unwrap();

        let (pool, rx) = pool();
        let done = open(&pool, &rx, 1, &dir, SortSpec::default());
        assert!(done.opened);
        assert_eq!(done.error, None);
        assert_eq!(done.arena.len(), 5);
        assert_eq!(names(&done.arena), ["sub", "Alpha.TXT", "beta.txt", "notes.md", "résumé 日本語.txt"]);

        let find = |name: &str| -> usize {
            done.arena.order().iter().map(|&i| i as usize).find(|&i| done.arena.name(i) == name).unwrap()
        };
        let beta = find("beta.txt");
        assert_eq!(done.arena.meta(beta).size, 5);
        assert!(done.arena.meta(beta).mtime > 0);
        assert_eq!(done.arena.ext(beta), "txt");
        let sub = find("sub");
        assert!(done.arena.meta(sub).is_dir());
        assert_eq!(done.arena.meta(sub).size, 0);

        let mut path = Vec::new();
        done.arena.build_path(beta, &mut path);
        let expected = format!("{}\\beta.txt", dir.0.to_str().unwrap());
        assert_eq!(String::from_utf16(&path).unwrap(), expected);
    }

    #[test]
    fn sort_request_resorts_the_same_arena() {
        let dir = TempDir::new("sort");
        std::fs::write(dir.0.join("a.txt"), b"12345").unwrap();
        std::fs::write(dir.0.join("b.txt"), b"1").unwrap();
        std::fs::write(dir.0.join("c.txt"), b"123").unwrap();
        std::fs::create_dir(dir.0.join("dir")).unwrap();

        let (pool, rx) = pool();
        let first = open(&pool, &rx, 1, &dir, SortSpec::default());
        assert_eq!(names(&first.arena), ["dir", "a.txt", "b.txt", "c.txt"]);

        let by_size_desc = SortSpec { key: SortKey::Size, descending: true, folders_first: true };
        pool.request(ListRequest {
            generation: 2,
            folder: None,
            sort: by_size_desc,
            arena: Some(first.arena),
            password: None,
          show_hidden: false,
        });
        let second = rx.recv_timeout(Duration::from_secs(5)).expect("sort result");
        assert!(!second.opened);
        assert_eq!(second.error, None);
        assert_eq!(names(&second.arena), ["dir", "a.txt", "c.txt", "b.txt"]);

        // Files first when the option is off.
        pool.request(ListRequest {
            generation: 3,
            folder: None,
            sort: SortSpec { key: SortKey::Name, descending: false, folders_first: false },
            arena: Some(second.arena),
            password: None,
          show_hidden: false,
        });
        let third = rx.recv_timeout(Duration::from_secs(5)).expect("sort result");
        assert_eq!(names(&third.arena), ["a.txt", "b.txt", "c.txt", "dir"]);
    }

    #[test]
    fn empty_and_missing_folders() {
        let dir = TempDir::new("empty");
        let (pool, rx) = pool();
        let done = open(&pool, &rx, 1, &dir, SortSpec::default());
        assert_eq!(done.error, None);
        assert_eq!(done.arena.len(), 0);

        let missing = TempDir::new("missing");
        let gone = missing.0.join("does-not-exist");
        let folder = to_full_path_utf16(gone.to_str().unwrap());
        pool.request(ListRequest { generation: 2, folder: Some(folder), sort: SortSpec::default(), arena: None, password: None, show_hidden: false });
        let err = rx.recv_timeout(Duration::from_secs(5)).expect("error result");
        assert_eq!(err.arena.len(), 0);
        assert!(err.error.as_deref().unwrap_or("").contains("not found"), "{:?}", err.error);
    }

    #[test]
    fn newest_generation_wins() {
        let dir = TempDir::new("race");
        for i in 0..2000 {
            std::fs::write(dir.0.join(format!("f{i:04}.txt")), b"x").unwrap();
        }
        let (pool, rx) = pool();
        let folder = to_full_path_utf16(dir.0.to_str().unwrap());
        for gen in 1..=8 {
            pool.request(ListRequest {
                generation: gen,
                folder: Some(folder.clone()),
                sort: SortSpec::default(),
                arena: None,
                password: None,
                show_hidden: false,
            });
        }
        // Results may arrive for generations that finished before being
        // superseded; the last one must be generation 8 with every row.
        let mut last = None;
        while let Ok(done) = rx.recv_timeout(Duration::from_secs(5)) {
            last = Some(done);
            if last.as_ref().unwrap().generation == 8 {
                break;
            }
        }
        let last = last.expect("a result");
        assert_eq!(last.generation, 8);
        assert_eq!(last.arena.len(), 2000);
        assert_eq!(last.error, None);
    }

    #[test]
    fn hidden_items_need_show_hidden() {
        use windows::Win32::Storage::FileSystem::SetFileAttributesW;
        let dir = TempDir::new("hidden");
        std::fs::write(dir.0.join("plain.txt"), b"a").unwrap();
        std::fs::write(dir.0.join("secret.txt"), b"b").unwrap();
        let wide: Vec<u16> = dir.0.join("secret.txt").to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
        assert!(unsafe { SetFileAttributesW(PCWSTR(wide.as_ptr()), FILE_ATTRIBUTE_HIDDEN) }.is_ok());
        let (pool, rx) = pool();
        let folder = to_full_path_utf16(dir.0.to_str().unwrap());
        pool.request(ListRequest { generation: 1, folder: Some(folder.clone()), sort: SortSpec::default(), arena: None, password: None, show_hidden: false });
        let hidden = rx.recv_timeout(Duration::from_secs(5)).expect("list result");
        assert_eq!(names(&hidden.arena), ["plain.txt"]);
        let arena = hidden.arena;
        pool.request(ListRequest { generation: 2, folder: Some(folder), sort: SortSpec::default(), arena: None, password: None, show_hidden: true });
        let shown = rx.recv_timeout(Duration::from_secs(5)).expect("list result");
        assert_eq!(names(&shown.arena), ["plain.txt", "secret.txt"]);
        drop(arena);
    }
}
