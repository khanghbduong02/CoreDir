//! Directory reading for the full scan.
//!
//! On Windows one `FindFirstFileExW` / `FindNextFileW` pass returns name,
//! attributes, size and last-write time for every entry in the same buffer
//! (`FindExInfoBasic`, large fetch). No per-entry open or stat call is needed,
//! which makes a 1,000,000-file walk take seconds instead of minutes.
//! Other platforms fall back to `read_dir` + `symlink_metadata`.

/// One directory entry as read by a full scan.
#[derive(Clone, Debug)]
pub(crate) struct DirEntryData {
    pub name: String,
    /// Windows file attribute bits (0x10 directory, 0x400 reparse point).
    pub attrs: u32,
    pub size: u64,
    /// Last-write time as a Windows FILETIME tick count.
    pub mtime: u64,
}

#[cfg(windows)]
pub(crate) fn read_dir_entries(
    dir: &std::path::Path,
    out: &mut Vec<DirEntryData>,
) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_FILES};
    use windows::Win32::Storage::FileSystem::{
        FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW, FindNextFileW,
        FIND_FIRST_EX_LARGE_FETCH, WIN32_FIND_DATAW,
    };

    out.clear();
    let mut pattern: Vec<u16> = dir.as_os_str().encode_wide().collect();
    if !pattern.last().map_or(false, |&c| c == b'\\' as u16) {
        pattern.push(b'\\' as u16);
    }
    pattern.push(b'*' as u16);
    pattern.push(0);
    let mut data = WIN32_FIND_DATAW::default();
    let handle = match unsafe {
        FindFirstFileExW(
            PCWSTR(pattern.as_ptr()),
            FindExInfoBasic,
            &mut data as *mut _ as *mut core::ffi::c_void,
            FindExSearchNameMatch,
            None,
            FIND_FIRST_EX_LARGE_FETCH,
        )
    } {
        Ok(h) => h,
        Err(e) => {
            let code = (e.code().0 & 0xFFFF) as u32;
            if code == ERROR_FILE_NOT_FOUND.0 || code == ERROR_NO_MORE_FILES.0 {
                return Ok(());
            }
            return Err(format!("read_dir {}: {e}", dir.display()));
        }
    };
    loop {
        let len = data
            .cFileName
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(data.cFileName.len());
        if len > 0 {
            let dot = b'.' as u16;
            let is_dot = len == 1 && data.cFileName[0] == dot;
            let is_dotdot = len == 2 && data.cFileName[0] == dot && data.cFileName[1] == dot;
            if !is_dot && !is_dotdot {
                out.push(DirEntryData {
                    name: String::from_utf16_lossy(&data.cFileName[..len]),
                    attrs: data.dwFileAttributes,
                    size: ((data.nFileSizeHigh as u64) << 32) | data.nFileSizeLow as u64,
                    mtime: ((data.ftLastWriteTime.dwHighDateTime as u64) << 32)
                        | data.ftLastWriteTime.dwLowDateTime as u64,
                });
            }
        }
        match unsafe { FindNextFileW(handle, &mut data) } {
            Ok(()) => {}
            Err(e) => {
                let code = (e.code().0 & 0xFFFF) as u32;
                let _ = unsafe { FindClose(handle) };
                if code == ERROR_NO_MORE_FILES.0 {
                    return Ok(());
                }
                return Err(format!("read_dir {}: {e}", dir.display()));
            }
        }
    }
}

#[cfg(not(windows))]
pub(crate) fn read_dir_entries(
    dir: &std::path::Path,
    out: &mut Vec<DirEntryData>,
) -> Result<(), String> {
    use std::time::UNIX_EPOCH;
    const UNIX_TO_FILETIME: u64 = 116_444_736_000_000_000;
    out.clear();
    let rd = std::fs::read_dir(dir).map_err(|e| format!("read_dir {}: {e}", dir.display()))?;
    for ent in rd {
        let ent = ent.map_err(|e| format!("read_dir {}: {e}", dir.display()))?;
        let md = std::fs::symlink_metadata(ent.path())
            .map_err(|e| format!("stat {}: {e}", ent.path().display()))?;
        let mut attrs = 0u32;
        if md.is_dir() {
            attrs |= 0x10;
        }
        if md.file_type().is_symlink() {
            attrs |= 0x400;
        }
        let mtime = match md.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()) {
            Some(d) => UNIX_TO_FILETIME + d.as_secs() * 10_000_000 + d.subsec_nanos() as u64 / 100,
            None => 0,
        };
        out.push(DirEntryData {
            name: ent.file_name().to_string_lossy().into_owned(),
            attrs,
            size: if md.is_file() { md.len() } else { 0 },
            mtime,
        });
    }
    Ok(())
}
