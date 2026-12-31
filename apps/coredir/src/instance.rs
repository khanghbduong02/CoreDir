//! Single instance: a named mutex marks the running app; a second launch sends
//! its folder path to the running window with WM_COPYDATA and exits.

use coredir_fs::to_full_path_utf16;
use coredir_ui::window;
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, LPARAM, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, IsIconic, SendMessageTimeoutW, SetForegroundWindow, ShowWindow, SMTO_ABORTIFHUNG,
    SMTO_BLOCK, SW_RESTORE, WM_COPYDATA,
};

pub const MAIN_MUTEX: &str = "Local\\CoreDir.SingleInstance";
/// Identifies the payload of WM_COPYDATA as "CDIR".
pub const COPYDATA_MAGIC: usize = 0x4344_4952;

pub enum Acquire {
    /// No other instance; keep the guard alive for the process lifetime.
    First(InstanceGuard),
    AlreadyRunning,
    /// The mutex could not be created; the app still starts without the lock.
    Unavailable(String),
}

pub struct InstanceGuard(HANDLE);

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

pub fn acquire(mutex_name: &str) -> Acquire {
    let name = window::wide(mutex_name);
    match unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) } {
        Ok(handle) => {
            let err = unsafe { GetLastError() };
            if err == ERROR_ALREADY_EXISTS {
                unsafe {
                    let _ = CloseHandle(handle);
                }
                Acquire::AlreadyRunning
            } else {
                Acquire::First(InstanceGuard(handle))
            }
        }
        Err(e) => Acquire::Unavailable(format!("CreateMutexW: {e}")),
    }
}

/// Find the running main window (waiting up to `wait_ms` for a starting
/// instance), send `folder` when given, bring the window to the front.
/// Returns false when no window answered.
pub fn forward_to_running(folder: Option<&str>, wait_ms: u64) -> bool {
    let class = window::wide(window::CLASS_MAIN);
    let deadline = Instant::now() + Duration::from_millis(wait_ms);
    let hwnd = loop {
        if let Ok(h) = unsafe { FindWindowW(PCWSTR(class.as_ptr()), None) } {
            if !h.0.is_null() {
                break Some(h);
            }
        }
        if Instant::now() >= deadline {
            break None;
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    let Some(hwnd) = hwnd else { return false };

    if let Some(folder) = folder {
        let mut path = to_full_path_utf16(folder);
        path.push(0);
        let cds = COPYDATASTRUCT {
            dwData: COPYDATA_MAGIC,
            cbData: (path.len() * 2) as u32,
            lpData: path.as_ptr() as *mut core::ffi::c_void,
        };
        let mut result: usize = 0;
        let ok = unsafe {
            SendMessageTimeoutW(
                hwnd,
                WM_COPYDATA,
                WPARAM(0),
                LPARAM(&cds as *const COPYDATASTRUCT as isize),
                SMTO_ABORTIFHUNG | SMTO_BLOCK,
                2000,
                Some(&mut result),
            )
        };
        if ok.0 == 0 {
            return false;
        }
    }
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    }
    true
}

