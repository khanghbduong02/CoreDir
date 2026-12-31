//! Small directory watcher for `change` job schedules: one recursive
//! `ReadDirectoryChangesW` watch on the job source folder. The callback runs
//! on the watch thread for every notification batch; the app debounces it.

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadDirectoryChangesW, FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY,
    FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
    FILE_NOTIFY_CHANGE_SIZE, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::CancelIoEx;

/// A running watch on one folder tree. Dropping it stops the thread.
pub struct ChangeWatch {
    handle: isize,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

// The raw handle is only used by the watch thread and by CancelIoEx in Drop.
unsafe impl Send for ChangeWatch {}

impl ChangeWatch {
    /// Start watching `root` and all its subfolders. `on_change` is called on
    /// the watch thread after each change notification.
    pub fn start(root: &Path, on_change: impl Fn() + Send + 'static) -> Result<Self, String> {
        let wide: Vec<u16> = root.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        let h = unsafe {
            CreateFileW(
                PCWSTR(wide.as_ptr()),
                FILE_LIST_DIRECTORY.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                None,
            )
        }
        .map_err(|e| format!("watch {}: {e}", root.display()))?;
        let handle_bits = h.0 as isize;
        let stop = Arc::new(AtomicBool::new(false));
        let stop_t = stop.clone();
        let thread = std::thread::Builder::new()
            .name("coredir-job-watch".into())
            .spawn(move || {
                let h = HANDLE(handle_bits as *mut c_void);
                let mut buf = vec![0u8; 16 * 1024];
                while !stop_t.load(Ordering::SeqCst) {
                    let mut got = 0u32;
                    let ok = unsafe {
                        ReadDirectoryChangesW(
                            h,
                            buf.as_mut_ptr() as *mut c_void,
                            buf.len() as u32,
                            true,
                            FILE_NOTIFY_CHANGE_FILE_NAME
                                | FILE_NOTIFY_CHANGE_DIR_NAME
                                | FILE_NOTIFY_CHANGE_SIZE
                                | FILE_NOTIFY_CHANGE_LAST_WRITE,
                            Some(&mut got),
                            None,
                            None,
                        )
                    };
                    if ok.is_err() || stop_t.load(Ordering::SeqCst) {
                        break;
                    }
                    if got > 0 {
                        on_change();
                    }
                }
            })
            .map_err(|e| format!("watch thread: {e}"))?;
        Ok(Self { handle: handle_bits, stop, thread: Some(thread) })
    }
}

impl Drop for ChangeWatch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        unsafe {
            let _ = CancelIoEx(HANDLE(self.handle as *mut c_void), None);
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        unsafe {
            let _ = CloseHandle(HANDLE(self.handle as *mut c_void));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn change_watch_reports_a_new_file() {
        let dir = std::env::temp_dir().join(format!("coredir-jobwatch-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (tx, rx) = mpsc::channel();
        let w = ChangeWatch::start(&dir, move || {
            let _ = tx.send(());
        })
        .unwrap();
        std::thread::sleep(Duration::from_millis(120));
        std::fs::write(dir.join("landed.txt"), b"x").unwrap();
        let hit = rx.recv_timeout(Duration::from_secs(3)).is_ok();
        drop(w);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(hit, "watch reported no change");
    }

    #[test]
    fn change_watch_rejects_a_missing_folder() {
        let p = std::env::temp_dir().join("coredir-jobwatch-missing-xyz");
        assert!(ChangeWatch::start(&p, || {}).is_err());
    }
}
