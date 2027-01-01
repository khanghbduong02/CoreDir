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
    SHGetKnownFolderPath, FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music,
    FOLDERID_Pictures, FOLDERID_Videos, KNOWN_FOLDER_FLAG,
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
    data.cloud = cloud_folders();
    data.network = network_shares();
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
    // File Explorer Libraries: Documents, Music, Pictures and Videos known folders.
    let libraries: [(&str, *const GUID); 4] = [
        ("Documents", &FOLDERID_Documents),
        ("Music", &FOLDERID_Music),
        ("Pictures", &FOLDERID_Pictures),
        ("Videos", &FOLDERID_Videos),
    ];
    for (label, id) in libraries {
        if let Some(path) = known_folder(id) {
            if std::path::Path::new(&path).is_dir() {
                data.libraries.push(SidebarPin { label: label.to_string(), path });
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

// ---------------------------------------------------------------------------
// Cloud folders and network shares (D-109)
// ---------------------------------------------------------------------------

/// Known cloud sync folders that exist on this PC. The app browses them like
/// any local folder.
fn push_pin(out: &mut Vec<SidebarPin>, label: &str, path: String) {
    if label.is_empty() || path.is_empty() {
        return;
    }
    if !out.iter().any(|p| p.path.eq_ignore_ascii_case(&path)) {
        out.push(SidebarPin { label: label.to_string(), path });
    }
}

pub fn cloud_folders() -> Vec<SidebarPin> {
    let mut out: Vec<SidebarPin> = Vec::new();
    let env_dir = |name: &str| -> Option<String> {
        let v = std::env::var_os(name)?;
        let s = v.to_string_lossy().trim().to_string();
        if !s.is_empty() && std::path::Path::new(&s).is_dir() {
            Some(s)
        } else {
            None
        }
    };
    let local = std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from);
    let user = std::env::var_os("USERPROFILE").map(std::path::PathBuf::from);
    let add = |out: &mut Vec<SidebarPin>, label: &str, path: String| push_pin(out, label, path);
    for (label, var) in [("OneDrive", "OneDrive"), ("OneDrive", "OneDriveConsumer"), ("OneDrive", "OneDriveCommercial")] {
        if let Some(p) = env_dir(var) {
            add(&mut out, label, p);
        }
    }
    if let Some(base) = &local {
        let p = base.join("Proton").join("Proton Drive");
        if p.is_dir() {
            add(&mut out, "Proton Drive", p.to_string_lossy().to_string());
        }
    }
    if let Some(base) = &user {
        for (label, rel) in [("Proton Drive", "Proton Drive"), ("Google Drive", "Google Drive"), ("Google Drive", "My Drive"), ("Dropbox", "Dropbox")] {
            let p = base.join(rel);
            if p.is_dir() {
                add(&mut out, label, p.to_string_lossy().to_string());
            }
        }
    }
    out
}

/// One buffer of `NETRESOURCEW` entries from a `WNetOpenEnumW` enumeration.
fn enum_net(scope: windows::Win32::NetworkManagement::WNet::NET_RESOURCE_SCOPE, usage: u32, nr: Option<&windows::Win32::NetworkManagement::WNet::NETRESOURCEW>) -> Vec<(String, String)> {
    use windows::Win32::NetworkManagement::WNet::{WNetCloseEnum, WNetEnumResourceW, WNetOpenEnumW, NETRESOURCEW, RESOURCETYPE_DISK, WNET_OPEN_ENUM_USAGE};
    let mut out = Vec::new();
    let mut h = HANDLE::default();
    let rc = unsafe { WNetOpenEnumW(scope, RESOURCETYPE_DISK, WNET_OPEN_ENUM_USAGE(usage), nr.map(|x| x as *const NETRESOURCEW), &mut h) };
    if rc.0 != 0 {
        return out;
    }
    // u64 words keep the buffer aligned for `NETRESOURCEW`.
    let mut buf = vec![0u64; 32 * 1024 / 8];
    loop {
        let mut count: u32 = u32::MAX;
        let mut size = (buf.len() * 8) as u32;
        let rc = unsafe { WNetEnumResourceW(h, &mut count, buf.as_mut_ptr() as *mut core::ffi::c_void, &mut size) };
        if rc.0 != 0 || count == 0 || count == u32::MAX {
            break;
        }
        let items = unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const NETRESOURCEW, (count as usize).min(buf.len() * 8 / std::mem::size_of::<NETRESOURCEW>())) };
        for it in items {
            let remote = if it.lpRemoteName.is_null() { String::new() } else { unsafe { it.lpRemoteName.to_string() }.unwrap_or_default() };
            let local = if it.lpLocalName.is_null() { String::new() } else { unsafe { it.lpLocalName.to_string() }.unwrap_or_default() };
            if !remote.is_empty() || !local.is_empty() {
                out.push((remote, local));
            }
            if out.len() >= 40 {
                break;
            }
        }
        if out.len() >= 40 {
            break;
        }
    }
    unsafe {
        let _ = WNetCloseEnum(h);
    }
    out
}

pub fn discover_network() -> Vec<SidebarPin> {
    use windows::Win32::NetworkManagement::WNet::{RESOURCE_CONNECTED, RESOURCE_CONTEXT, RESOURCE_REMEMBERED};
    let mut out: Vec<SidebarPin> = Vec::new();
    for (scope, usage) in [(RESOURCE_CONNECTED, 0), (RESOURCE_REMEMBERED, 0), (RESOURCE_CONTEXT, 0)] {
        for (remote, local) in enum_net(scope, usage, None) {
            let path = if remote.starts_with("\\\\") { remote.clone() } else { local.clone() };
            if path.is_empty() {
                continue;
            }
            let label = if !local.is_empty() && !remote.is_empty() {
                format!("{local} \u{2192} {remote}")
            } else if !remote.is_empty() {
                remote.clone()
            } else {
                local.clone()
            };
            push_pin(&mut out, &label, path);
            if out.len() >= 6 {
                return out;
            }
        }
    }
    out
}

/// Network shares Windows keeps locally: mapped drives and remembered
/// shares. The sidebar shows at most 6 rows so the fixed rows below (Recycle
/// Bin, Updates, Delete Vault) stay on screen. Network discovery
/// (`RESOURCE_CONTEXT`) is not used: it stalled start-up for more than 30 s on
/// this PC. Never blocks the UI thread (runs on the settings worker).
pub fn network_shares() -> Vec<SidebarPin> {
    use windows::Win32::NetworkManagement::WNet::{RESOURCE_CONNECTED, RESOURCE_REMEMBERED};
    let mut out: Vec<SidebarPin> = Vec::new();

    for (remote, local) in enum_net(RESOURCE_CONNECTED, 0, None) {
        if out.len() >= 6 {
            return out;
        }
        let path = if remote.starts_with("\\\\") { remote.clone() } else { local.clone() };
        let label = if !local.is_empty() && !remote.is_empty() { format!("{local} → {remote}") } else if !remote.is_empty() { remote.clone() } else { local.clone() };
        push_pin(&mut out, &label, path);
    }
    for (remote, local) in enum_net(RESOURCE_REMEMBERED, 0, None) {
        if out.len() >= 6 {
            break;
        }
        let path = if remote.starts_with("\\\\") { remote.clone() } else { local.clone() };
        let label = if !remote.is_empty() { remote.clone() } else { local.clone() };
        push_pin(&mut out, &label, path);
    }
    out
}
