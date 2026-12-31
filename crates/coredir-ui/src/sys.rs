//! Process queries and the sidebar data worker (known folders and drives).

use crate::format::fmt_free;
use crate::sidebar::{SidebarData, SidebarDrive, SidebarPin};
use windows::core::{GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
};
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::UI::Shell::{
    SHGetKnownFolderPath, FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Pictures,
    KNOWN_FOLDER_FLAG,
};

/// Private working set (Task Manager "Memory" column) and private commit, in bytes.
pub fn process_memory() -> (u64, u64) {
    let mut pmc = PROCESS_MEMORY_COUNTERS_EX2::default();
    pmc.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
    let ok = unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            &mut pmc as *mut PROCESS_MEMORY_COUNTERS_EX2 as *mut PROCESS_MEMORY_COUNTERS,
            pmc.cb,
        )
    }
    .is_ok();
    if ok {
        (pmc.PrivateWorkingSetSize as u64, pmc.PrivateUsage as u64)
    } else {
        (0, 0)
    }
}

fn wide0(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn known_folder(id: *const GUID) -> Option<String> {
    unsafe {
        let p: PWSTR = SHGetKnownFolderPath(id, KNOWN_FOLDER_FLAG(0), HANDLE::default()).ok()?;
        if p.is_null() {
            return None;
        }
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const core::ffi::c_void));
        s
    }
}

/// Volume label for a drive letter, or a type-based name when it has none.
fn drive_label(letter: char, kind: u32) -> String {
    let root = format!("{letter}:\\");
    let wide = wide0(&root);
    let mut buf = [0u16; 261];
    let ok = unsafe {
        GetVolumeInformationW(PCWSTR(wide.as_ptr()), Some(&mut buf[..]), None, None, None, None)
    }
    .is_ok();
    let vol = if ok {
        let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..n])
    } else {
        String::new()
    };
    if !vol.is_empty() {
        format!("{vol} ({letter}:)")
    } else {
        let base = match kind {
            2 => "Removable Disk",
            4 => "Network Drive",
            _ => "Local Disk",
        };
        format!("{base} ({letter}:)")
    }
}

/// Collect the sidebar: Quick Access pins (Desktop, Downloads, Documents,
/// Pictures known folders that exist) and ready drives with free space.
/// Runs on the settings worker; disk queries never touch the UI thread.
pub fn load_sidebar_data() -> SidebarData {
    let mut data = SidebarData::default();
    let pins: [(&str, *const GUID); 4] = [
        ("Desktop", &FOLDERID_Desktop),
        ("Downloads", &FOLDERID_Downloads),
        ("Documents", &FOLDERID_Documents),
        ("Pictures", &FOLDERID_Pictures),
    ];
    for (label, id) in pins {
        if let Some(path) = known_folder(id) {
            if std::path::Path::new(&path).is_dir() {
                data.pins.push(SidebarPin { label: label.to_string(), path });
            }
        }
    }
    // Drive types from GetDriveTypeW: 2 = removable, 3 = fixed, 4 = remote.
    let mask = unsafe { GetLogicalDrives() };
    for i in 0..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let letter = (b'A' + i as u8) as char;
        let root = format!("{letter}:\\");
        let wide = wide0(&root);
        let kind = unsafe { GetDriveTypeW(PCWSTR(wide.as_ptr())) };
        if kind != 2 && kind != 3 && kind != 4 {
            continue;
        }
        let mut free: u64 = 0;
        let mut total: u64 = 0;
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                PCWSTR(wide.as_ptr()),
                Some(&mut free as *mut u64),
                Some(&mut total as *mut u64),
                None,
            )
        }
        .is_ok();
        if !ok {
            // Not ready (empty card reader, disconnected network drive, ...).
            continue;
        }
        let mut free_text = String::new();
        fmt_free(free, &mut free_text);
        free_text.push_str(" free");
        data.drives.push(SidebarDrive { label: drive_label(letter, kind), free_text, path: root });
    }
    data
}
