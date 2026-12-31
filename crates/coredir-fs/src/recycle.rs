//! Recycle Bin plumbing shared by the operations engine.
//!
//! Files are moved to the per-user folder `<volume>\$Recycle.Bin\<SID>\` as
//! `$R<6 hex><ext>`, with the matching `$I<6 hex><ext>` metadata record
//! (format version 2: version, original size, delete time as FILETIME, then
//! the original path as UTF-16LE with a NUL terminator). That is the same
//! pair Windows Explorer writes, so the item shows up in the Recycle Bin and
//! our undo can move it back without the shell.

use std::ffi::c_void;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, GENERIC_WRITE, LocalFree, HANDLE, HLOCAL};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
use windows::Win32::Storage::FileSystem::{
    CreateDirectoryW, CreateFileW, GetVolumePathNameW, SetFileAttributesW, WriteFile, CREATE_NEW,
    FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_SYSTEM, FILE_FLAGS_AND_ATTRIBUTES,
    FILE_SHARE_MODE,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

pub(crate) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Volume root of `path` (for example `D:\`), lower-cased for comparisons.
pub fn volume_root(path: &str) -> Option<String> {
    let w = wide(path);
    let mut buf = vec![0u16; 512];
    unsafe { GetVolumePathNameW(PCWSTR(w.as_ptr()), &mut buf[..]) }.ok()?;
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    if n == 0 {
        return None;
    }
    Some(String::from_utf16_lossy(&buf[..n]).to_lowercase())
}

/// String SID of the current user (`S-1-5-21-...`).
pub fn current_user_sid() -> Option<String> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
        let mut len = 0u32;
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut len);
        if len == 0 {
            let _ = CloseHandle(token);
            return None;
        }
        let mut buf = vec![0u8; len as usize];
        let ok = GetTokenInformation(token, TokenUser, Some(buf.as_mut_ptr() as *mut c_void), len, &mut len);
        let _ = CloseHandle(token);
        ok.ok()?;
        let tu = &*(buf.as_ptr() as *const TOKEN_USER);
        let mut s = PWSTR::null();
        ConvertSidToStringSidW(tu.User.Sid, &mut s).ok()?;
        let out = if s.is_null() { None } else { s.to_string().ok() };
        if !s.is_null() {
            let _ = LocalFree(HLOCAL(s.0 as *mut c_void));
        }
        out
    }
}

/// Recycle Bin folder for the current user on the volume that holds `path`.
/// Creates it (hidden + system) when it is missing.
pub fn recycle_dir(path: &str) -> Result<String, String> {
    let root = volume_root(path).ok_or_else(|| "Cannot find the volume for this item.".to_string())?;
    let root = if root.ends_with('\\') { root } else { format!("{root}\\") };
    let sid = current_user_sid().ok_or_else(|| "Cannot read the current user account id.".to_string())?;
    let base = format!("{root}$Recycle.Bin");
    let dir = format!("{base}\\{sid}");
    if !std::path::Path::new(&dir).is_dir() {
        let _ = std::fs::create_dir_all(&base);
        let w = wide(&dir);
        let _ = unsafe { CreateDirectoryW(PCWSTR(w.as_ptr()), None) };
        if !std::path::Path::new(&dir).is_dir() {
            return Err(format!("Cannot create the Recycle Bin folder on {root}"));
        }
        let _ = unsafe {
            SetFileAttributesW(
                PCWSTR(w.as_ptr()),
                FILE_FLAGS_AND_ATTRIBUTES(FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0),
            )
        };
    }
    Ok(dir)
}

/// Extension of a name including the dot (".txt"), or "" when there is none.
pub fn ext_with_dot(name: &str) -> String {
    match name.rfind('.') {
        Some(i) if i > 0 => name[i..].to_string(),
        _ => String::new(),
    }
}

/// Current time as a Windows FILETIME (100 ns ticks since 1601-01-01 UTC).
pub fn filetime_now() -> u64 {
    let d = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    d.as_secs() * 10_000_000 + (d.subsec_nanos() as u64) / 100 + 116_444_736_000_000_000
}

/// `$R` and `$I` paths for a 24-bit recycle entry tag.
pub fn pair_paths(dir: &str, tag: u32, ext: &str) -> (String, String) {
    let tag = format!("{:06X}", tag & 0xFF_FFFF);
    (format!("{dir}\\$R{tag}{ext}"), format!("{dir}\\$I{tag}{ext}"))
}

/// Write an `$I` metadata file (format version 2). Fails if the file exists.
/// One `CreateFileW` / `WriteFile` / `CloseHandle` pass (a 20,000-file batch
/// writes 20,000 of these; the std file wrapper was slower per file).
pub fn write_info(i_path: &str, original: &str, size: u64, delete_time: u64) -> Result<(), String> {
    let mut data = Vec::with_capacity(24 + original.len() * 2 + 2);
    data.extend_from_slice(&2u64.to_le_bytes());
    data.extend_from_slice(&size.to_le_bytes());
    data.extend_from_slice(&delete_time.to_le_bytes());
    for u in original.encode_utf16() {
        data.extend_from_slice(&u.to_le_bytes());
    }
    data.extend_from_slice(&0u16.to_le_bytes());
    let w = wide(i_path);
    let h = unsafe {
        CreateFileW(
            PCWSTR(w.as_ptr()),
            GENERIC_WRITE.0,
            FILE_SHARE_MODE(0),
            None,
            CREATE_NEW,
            FILE_FLAGS_AND_ATTRIBUTES(FILE_ATTRIBUTE_NORMAL.0),
            None,
        )
    }
    .map_err(|e| format!("{i_path}: {e}"))?;
    let mut written = 0usize;
    let mut err: Option<String> = None;
    while written < data.len() {
        let mut n = 0u32;
        match unsafe { WriteFile(h, Some(&data[written..]), Some(&mut n), None) } {
            Ok(()) if n > 0 => written += n as usize,
            Ok(()) => {
                err = Some(format!("{i_path}: the disk returned zero bytes"));
                break;
            }
            Err(e) => {
                err = Some(format!("{i_path}: {e}"));
                break;
            }
        }
    }
    unsafe {
        let _ = CloseHandle(h);
    }
    match err {
        Some(e) => {
            // A partial `$I` would block a retry (`CREATE_NEW`) and look like a
            // record to the shell; remove it.
            let _ = std::fs::remove_file(i_path);
            Err(e)
        }
        None => Ok(()),
    }
}

/// Read an `$I` metadata file back: (original size, delete time, original path).
pub fn read_info(i_path: &str) -> Option<(u64, u64, String)> {
    let data = std::fs::read(i_path).ok()?;
    if data.len() < 26 {
        return None;
    }
    let ver = u64::from_le_bytes(data[0..8].try_into().ok()?);
    if ver != 2 {
        return None;
    }
    let size = u64::from_le_bytes(data[8..16].try_into().ok()?);
    let time = u64::from_le_bytes(data[16..24].try_into().ok()?);
    let units: Vec<u16> = data[24..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let n = units.iter().position(|&c| c == 0).unwrap_or(units.len());
    Some((size, time, String::from_utf16_lossy(&units[..n])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sid_and_recycle_dir_of_temp() {
        let sid = current_user_sid().expect("user SID");
        assert!(sid.starts_with("S-1-"), "sid = {sid}");
        let tmp = std::env::temp_dir();
        let dir = recycle_dir(&tmp.to_string_lossy()).expect("recycle dir");
        assert!(dir.to_lowercase().contains("$recycle.bin"), "dir = {dir}");
        assert!(dir.ends_with(&sid), "dir = {dir}");
        assert!(std::path::Path::new(&dir).is_dir());
    }

    #[test]
    fn info_round_trip_and_extension() {
        let dir = std::env::temp_dir().join(format!("coredir-recycle-info-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let i = dir.join("$IABC123.txt").to_string_lossy().into_owned();
        let orig = "D:\\Work\\a file.txt";
        write_info(&i, orig, 1234, 99).unwrap();
        assert_eq!(read_info(&i), Some((1234, 99, orig.to_string())));
        // create_new: a second write to the same name fails.
        assert!(write_info(&i, orig, 1, 1).is_err());
        let bytes = std::fs::read(&i).unwrap();
        assert_eq!(u64::from_le_bytes(bytes[0..8].try_into().unwrap()), 2);
        let _ = std::fs::remove_dir_all(&dir);

        assert_eq!(ext_with_dot("a.txt"), ".txt");
        assert_eq!(ext_with_dot("a.tar.gz"), ".gz");
        assert_eq!(ext_with_dot(".gitignore"), "");
        assert_eq!(ext_with_dot("noext"), "");
        assert_eq!(ext_with_dot("trailing."), ".");
        assert_eq!(pair_paths("D:\\$R", 0x0A1B2C, ".png"), ("D:\\$R\\$R0A1B2C.png".to_string(), "D:\\$R\\$I0A1B2C.png".to_string()));
    }
}
