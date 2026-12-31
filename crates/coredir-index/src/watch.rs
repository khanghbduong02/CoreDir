//! `ReadDirectoryChangesW` watch for a live index.
//!
//! One thread opens the indexed root as a directory handle with
//! `FILE_FLAG_OVERLAPPED` and watches the whole subtree. Each notification
//! (add, remove, modify, rename) is applied to the `LiveIndex`: the delta
//! record is written before the change is visible to queries. A buffer
//! overflow (zero bytes returned by the kernel), a malformed or truncated
//! notification buffer, or a watch error sets `needs_rebuild` on the index,
//! so a dead watch never looks current.

use crate::live::LiveIndex;
use std::path::Path;
use std::sync::{Arc, Mutex};

#[cfg(windows)]
pub use imp::DirWatcher;

/// Live folder watching is Windows only.
#[cfg(not(windows))]
pub struct DirWatcher;

#[cfg(not(windows))]
impl DirWatcher {
    pub fn start(_root: &Path, _index: Arc<Mutex<LiveIndex>>) -> Result<Self, String> {
        Err("live folder watching uses ReadDirectoryChangesW; it is Windows only".into())
    }
    pub fn stop(self) {}
}

/// Parse a `ReadDirectoryChangesW` output buffer into `(action, relative name)`
/// pairs. Stops at a truncated or zero-length record. Returns `(notes,
/// complete)`; `complete` is false when the buffer did not end on a record
/// with a zero `NextEntryOffset`, so notifications may be missing.
pub(crate) fn parse_notifications(buf: &[u8]) -> (Vec<(u32, String)>, bool) {
    let mut out = Vec::new();
    let mut off = 0usize;
    let mut complete = false;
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
            complete = true;
            break;
        }
        if next < 12 || off + next > buf.len() {
            break;
        }
        off += next;
    }
    (out, complete)
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::ffi::c_void;
    use std::fs;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{sync_channel, SyncSender};
    use std::thread::JoinHandle;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, ReadDirectoryChangesW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED,
        FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE, FILE_NOTIFY_CHANGE_ATTRIBUTES,
        FILE_NOTIFY_CHANGE_CREATION, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME,
        FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE, FILE_SHARE_DELETE,
        FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
    use windows::Win32::System::Threading::{
        CreateEventW, ResetEvent, WaitForSingleObject,
    };

    struct OwnedHandle(HANDLE);

    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            let _ = unsafe { CloseHandle(self.0) };
        }
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn mark_rebuild(index: &Arc<Mutex<LiveIndex>>) {
        let mut guard = match index.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        guard.mark_rebuild();
    }

    fn post_read(
        handle: HANDLE,
        event: HANDLE,
        buf: &mut [u8],
        overlapped: &mut OVERLAPPED,
        filter: FILE_NOTIFY_CHANGE,
        root: &str,
    ) -> Result<(), String> {
        let _ = unsafe { ResetEvent(event) };
        overlapped.hEvent = event;
        match unsafe {
            ReadDirectoryChangesW(
                handle,
                buf.as_mut_ptr() as *mut c_void,
                buf.len() as u32,
                true,
                filter,
                None,
                Some(overlapped as *mut OVERLAPPED),
                None,
            )
        } {
            Ok(()) => Ok(()),
            Err(e) => {
                // An overlapped read that is still pending reports ERROR_IO_PENDING.
                if (e.code().0 & 0xFFFF) as u32 == 997 {
                    Ok(())
                } else {
                    Err(format!("watch {root}: ReadDirectoryChangesW: {e}"))
                }
            }
        }
    }

    fn apply_buffer(index: &Arc<Mutex<LiveIndex>>, buf: &[u8]) {
        let (notes, complete) = parse_notifications(buf);
        if notes.is_empty() && complete {
            return;
        }
        let mut guard = match index.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        if !complete {
            // Truncated or malformed buffer: some notifications may be
            // missing, so ask for a rebuild.
            guard.mark_rebuild();
        }
        for (action, name) in notes {
            guard.apply_notify(action, &name);
        }
    }

    /// A running watch on one folder tree. The thread stops when `stop` is
    /// called (or the watcher is dropped).
    pub struct DirWatcher {
        stop: Arc<AtomicBool>,
        thread: Option<JoinHandle<()>>,
    }

    impl DirWatcher {
        /// Start watching `root` (all subfolders). Returns after the first
        /// change notification is queued, so changes made after this call
        /// returns are not missed.
        pub fn start(root: &Path, index: Arc<Mutex<LiveIndex>>) -> Result<Self, String> {
            let root_path = fs::canonicalize(root)
                .map_err(|e| format!("watch {}: {e}", root.display()))?;
            let root_s = root_path.to_string_lossy().to_string();
            let root_s = root_s.strip_prefix(r"\\?\").unwrap_or(&root_s).to_string();
            let stop = Arc::new(AtomicBool::new(false));
            let (tx, rx) = sync_channel::<Result<(), String>>(1);
            let stop_thread = stop.clone();
            let thread = std::thread::Builder::new()
                .name("coredir-watch".into())
                .spawn(move || run(root_s, index, stop_thread, tx))
                .map_err(|e| format!("start watch thread: {e}"))?;
            match rx.recv() {
                Ok(Ok(())) => Ok(Self { stop, thread: Some(thread) }),
                Ok(Err(e)) => {
                    let _ = thread.join();
                    Err(e)
                }
                Err(e) => {
                    let _ = thread.join();
                    Err(format!("watch thread stopped before it was ready: {e}"))
                }
            }
        }

        /// Stop the watch and wait for the thread to finish.
        pub fn stop(mut self) {
            self.shutdown();
        }

        fn shutdown(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }

    impl Drop for DirWatcher {
        fn drop(&mut self) {
            self.shutdown();
        }
    }

    fn run(
        root: String,
        index: Arc<Mutex<LiveIndex>>,
        stop: Arc<AtomicBool>,
        ready: SyncSender<Result<(), String>>,
    ) {
        let mut ready = Some(ready);
        let result = run_inner(&root, &index, &stop, &mut ready);
        if let Some(tx) = ready {
            let msg = match result {
                Ok(()) => Err("watch loop ended before the first read was queued".to_string()),
                Err(e) => Err(e),
            };
            let _ = tx.send(msg);
        }
    }

    fn run_inner(
        root: &str,
        index: &Arc<Mutex<LiveIndex>>,
        stop: &Arc<AtomicBool>,
        ready: &mut Option<SyncSender<Result<(), String>>>,
    ) -> Result<(), String> {
        let w = wide(root);
        let handle = unsafe {
            CreateFileW(
                PCWSTR(w.as_ptr()),
                FILE_LIST_DIRECTORY.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
                None,
            )
        }
        .map_err(|e| format!("watch {root}: {e}"))?;
        let handle = OwnedHandle(handle);
        let event = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }
            .map_err(|e| format!("watch {root}: create event: {e}"))?;
        let event = OwnedHandle(event);
        let mut buf = vec![0u8; 64 * 1024];
        let mut overlapped = OVERLAPPED::default();
        let filter = FILE_NOTIFY_CHANGE_FILE_NAME
            | FILE_NOTIFY_CHANGE_DIR_NAME
            | FILE_NOTIFY_CHANGE_SIZE
            | FILE_NOTIFY_CHANGE_LAST_WRITE
            | FILE_NOTIFY_CHANGE_ATTRIBUTES
            | FILE_NOTIFY_CHANGE_CREATION;

        post_read(handle.0, event.0, &mut buf, &mut overlapped, filter, root)?;
        if let Some(tx) = ready.take() {
            let _ = tx.send(Ok(()));
        }
        loop {
            let w = unsafe { WaitForSingleObject(event.0, 20) };
            if w == WAIT_OBJECT_0 {
                let mut bytes = 0u32;
                let res = unsafe { GetOverlappedResult(handle.0, &overlapped, &mut bytes, false) };
                if res.is_err() {
                    // The watch died: query results stay usable but can miss
                    // changes, so ask the caller for a rebuild.
                    mark_rebuild(index);
                    break;
                }
                if bytes == 0 {
                    // Buffer overflow: notifications were lost.
                    mark_rebuild(index);
                } else {
                    apply_buffer(index, &buf[..bytes as usize]);
                }
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                if post_read(handle.0, event.0, &mut buf, &mut overlapped, filter, root).is_err() {
                    mark_rebuild(index);
                    break;
                }
            } else if w == WAIT_TIMEOUT {
                if stop.load(Ordering::SeqCst) {
                    let _ = unsafe { CancelIoEx(handle.0, Some(&overlapped as *const OVERLAPPED)) };
                    let _ = unsafe { WaitForSingleObject(event.0, 2000) };
                    break;
                }
            } else {
                mark_rebuild(index);
                break;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::parse_notifications;

    #[test]
    fn parses_two_notifications_and_stops_at_the_end() {
        let name1: Vec<u16> = "new.txt".encode_utf16().collect();
        let name2: Vec<u16> = "folder\\old.txt".encode_utf16().collect();
        let mut buf = Vec::new();
        let rec1_len = 12 + name1.len() * 2;
        let rec2_len = 12 + name2.len() * 2;
        buf.extend_from_slice(&((rec1_len as u32 + 3) & !3).to_le_bytes()); // NextEntryOffset (not used for the last)
        buf.extend_from_slice(&1u32.to_le_bytes()); // FILE_ACTION_ADDED
        buf.extend_from_slice(&((name1.len() * 2) as u32).to_le_bytes());
        for u in &name1 {
            buf.extend_from_slice(&u.to_le_bytes());
        }
        // Pad the first record to a 4-byte boundary.
        while buf.len() % 4 != 0 {
            buf.push(0);
        }
        buf.extend_from_slice(&0u32.to_le_bytes()); // last record
        buf.extend_from_slice(&5u32.to_le_bytes()); // FILE_ACTION_RENAMED_NEW_NAME
        buf.extend_from_slice(&((name2.len() * 2) as u32).to_le_bytes());
        for u in &name2 {
            buf.extend_from_slice(&u.to_le_bytes());
        }
        let (notes, complete) = parse_notifications(&buf);
        assert_eq!(
            notes,
            vec![(1, "new.txt".to_string()), (5, "folder\\old.txt".to_string())]
        );
        assert!(complete, "the buffer ends on a zero next offset");
        // A buffer that stops inside the last record is not complete.
        let (notes, complete) = parse_notifications(&buf[..buf.len() - 3]);
        assert_eq!(notes.len(), 1);
        assert!(!complete);
        // Trailing junk after the terminator is ignored.
        let mut padded = buf.clone();
        padded.extend_from_slice(&[0xAA, 0xBB]);
        let (notes, complete) = parse_notifications(&padded);
        assert_eq!(notes.len(), 2);
        assert!(complete);
    }
}
