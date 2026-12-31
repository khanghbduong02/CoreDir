//! `coredir-shell` — start, stop and check CoreDir shell mode. Also hosts the
//! watchdog process (`--watchdog`) that restarts the shell host and restores
//! Explorer when the host fails twice.
//!
//! Nothing here changes the registry; shell mode starts only when this
//! command is run (or from the per-user startup entry the installer adds when
//! asked).

use coredir_shell_host::{WatchdogAction, WatchdogState, CLASS_HOST, STOP_EVENT};
use std::path::PathBuf;
use std::process::{Child, Command};
use std::time::Duration;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0, HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::{
    CreateEventW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE,
    SYNCHRONIZATION_ACCESS_RIGHTS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, MessageBoxW, SendMessageTimeoutW, SMTO_ABORTIFHUNG, SW_SHOW, ShowWindow, MB_ICONWARNING,
    MB_OK, WM_NULL,
};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn sibling_exe(name: &str) -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join(name)))
        .unwrap_or_else(|| PathBuf::from(name))
}

fn host_running() -> bool {
    unsafe {
        let cls = wide(CLASS_HOST);
        match FindWindowW(PCWSTR(cls.as_ptr()), PCWSTR::null()) {
            Ok(h) if !h.0.is_null() => {
                let r = SendMessageTimeoutW(
                    h,
                    WM_NULL,
                    WPARAM(0),
                    LPARAM(0),
                    SMTO_ABORTIFHUNG,
                    1500,
                    None,
                );
                r.0 != 0
            }
            _ => false,
        }
    }
}

fn signal_stop() {
    unsafe {
        let name = wide(STOP_EVENT);
        let ev = match OpenEventW(EVENT_MODIFY_STATE | SYNCHRONIZATION_ACCESS_RIGHTS(0x0010_0000), false, PCWSTR(name.as_ptr())) {
            Ok(e) => e,
            Err(_) => match CreateEventW(None, true, false, PCWSTR(name.as_ptr())) {
                Ok(e) => e,
                Err(_) => return,
            },
        };
        let _ = SetEvent(ev);
        let _ = CloseHandle(ev);
    }
}

fn stop_event_signaled() -> bool {
    unsafe {
        let name = wide(STOP_EVENT);
        let Ok(ev) = OpenEventW(SYNCHRONIZATION_ACCESS_RIGHTS(0x0010_0000), false, PCWSTR(name.as_ptr())) else {
            return false;
        };
        let r = WaitForSingleObject(ev, 0);
        let _ = CloseHandle(ev);
        r == WAIT_OBJECT_0
    }
}

fn restore_explorer() {
    unsafe {
        let tray = wide("Shell_TrayWnd");
        if let Ok(h) = FindWindowW(PCWSTR(tray.as_ptr()), PCWSTR::null()) {
            if !h.0.is_null() {
                let _ = ShowWindow(h, SW_SHOW);
                return;
            }
        }
        let explorer = wide("explorer.exe");
        let _ = Command::new("explorer.exe").spawn().or_else(|_| {
            Command::new("cmd")
                .args(["/C", "start", "", &String::from_utf16_lossy(&explorer[..explorer.len() - 1])])
                .spawn()
        });
    }
}

fn spawn_host() -> Option<Child> {
    let host = sibling_exe("coredir-shell-host.exe");
    Command::new(host).spawn().ok()
}

fn start() -> i32 {
    if host_running() {
        println!("shell host: already running");
        return 0;
    }
    // Clear a left-over stop event from an earlier session.
    unsafe {
        let name = wide(STOP_EVENT);
        if let Ok(ev) = OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(name.as_ptr())) {
            let _ = windows::Win32::System::Threading::ResetEvent(ev);
            let _ = CloseHandle(ev);
        }
    }
    let watchdog = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("coredir-shell.exe"));
    match Command::new(watchdog).arg("--watchdog").spawn() {
        Ok(_) => {
            for _ in 0..40 {
                std::thread::sleep(Duration::from_millis(100));
                if host_running() {
                    println!("shell host: started");
                    return 0;
                }
            }
            eprintln!("shell host did not start");
            1
        }
        Err(e) => {
            eprintln!("cannot start watchdog: {e}");
            1
        }
    }
}

fn stop() -> i32 {
    if !host_running() {
        // Signal anyway so a watchdog waiting on the event also exits.
        signal_stop();
        println!("shell host: not running");
        return 0;
    }
    signal_stop();
    for _ in 0..50 {
        std::thread::sleep(Duration::from_millis(100));
        if !host_running() {
            println!("shell host: stopped (Explorer taskbar restored)");
            return 0;
        }
    }
    eprintln!("shell host did not stop");
    1
}

fn watchdog() -> i32 {
    // Create the stop event first so the host does not race us to it.
    unsafe {
        let name = wide(STOP_EVENT);
        if let Ok(ev) = CreateEventW(None, true, false, PCWSTR(name.as_ptr())) {
            let _ = CloseHandle(ev);
        }
    }
    let mut child = spawn_host();
    let mut state = WatchdogState::new(2);
    // Grace period for the first start.
    std::thread::sleep(Duration::from_millis(600));
    loop {
        if stop_event_signaled() {
            if let Some(c) = child.as_mut() {
                let _ = c.try_wait();
            }
            return 0;
        }
        let alive = match child.as_mut() {
            Some(c) => matches!(c.try_wait(), Ok(None)),
            None => false,
        };
        let ok = alive && host_running();
        match state.on_ping(ok) {
            WatchdogAction::None => {}
            WatchdogAction::Restart => {
                if let Some(c) = child.as_mut() {
                    let _ = c.kill();
                    let _ = c.wait();
                }
                child = spawn_host();
                std::thread::sleep(Duration::from_millis(700));
            }
            WatchdogAction::RestoreExplorer => {
                if let Some(c) = child.as_mut() {
                    let _ = c.kill();
                    let _ = c.wait();
                }
                restore_explorer();
                unsafe {
                    MessageBoxW(
                        HWND::default(),
                        PCWSTR(wide("CoreDir shell host did not answer twice. Explorer was restored.").as_ptr()),
                        PCWSTR(wide("CoreDir Shell").as_ptr()),
                        MB_OK | MB_ICONWARNING,
                    );
                }
                return 3;
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(|s| s.as_str()) {
        Some("--start") => start(),
        Some("--stop") => stop(),
        Some("--status") => {
            if host_running() {
                println!("shell host: running");
                0
            } else {
                println!("shell host: not running");
                1
            }
        }
        Some("--watchdog") => watchdog(),
        _ => {
            println!(
                "coredir-shell — CoreDir shell mode control\n\
                 Usage:\n\
                 \x20 coredir-shell --start    start the shell host with the watchdog\n\
                 \x20 coredir-shell --stop     stop shell mode and show the Explorer taskbar again\n\
                 \x20 coredir-shell --status   print whether the shell host is running\n\
                 Shell mode hides the Explorer taskbar while it runs. It writes no registry\n\
                 keys and needs no admin rights. Use the tray menu or --stop to return to Explorer."
            );
            0
        }
    };
    std::process::exit(code);
}
