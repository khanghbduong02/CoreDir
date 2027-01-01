//! Recycle Bin plumbing shared by the operations engine.
//!
//! Files are moved to the per-user folder `<volume>\$Recycle.Bin\<SID>\` as
//! `$R<6 hex><ext>`, with the matching `$I<6 hex><ext>` metadata record
//! (format version 2, the same layout Windows Explorer writes: version,
//! original size, delete time as FILETIME, the original path length in
//! characters, then the original path as UTF-16LE with a NUL terminator).
//! Records from CoreDir 0.3.0, which had no length field, are still read.

use std::ffi::c_void;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, GENERIC_WRITE, LocalFree, HANDLE, HLOCAL};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
use windows::Win32::Storage::FileSystem::{
    CreateDirectoryW, CreateFileW, GetDriveTypeW, GetLogicalDrives, GetVolumePathNameW, MoveFileW,
    SetFileAttributesW, WriteFile, CREATE_NEW, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_NORMAL,
    FILE_ATTRIBUTE_SYSTEM, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_MODE,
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
    let units: Vec<u16> = original.encode_utf16().collect();
    let mut data = Vec::with_capacity(28 + units.len() * 2 + 2);
    data.extend_from_slice(&2u64.to_le_bytes());
    data.extend_from_slice(&size.to_le_bytes());
    data.extend_from_slice(&delete_time.to_le_bytes());
    // Windows format: number of UTF-16 characters, then the path.
    data.extend_from_slice(&(units.len() as u32).to_le_bytes());
    for u in &units {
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
    // Windows Explorer writes a 4-byte character count at offset 24 and the
    // UTF-16 path at offset 28. CoreDir 0.3.0 wrote the path at offset 24
    // without a count; there the first 4 bytes are two path characters
    // (for example `D:`), which cannot form a plausible small count, so the
    // legacy layout is detected safely.
    let (start, count) = if data.len() >= 28 {
        let n = u32::from_le_bytes(data[24..28].try_into().ok()?) as usize;
        if n >= 1 && n <= 32767 && n.saturating_mul(2) <= data.len().saturating_sub(28).saturating_add(2) {
            (28usize, n)
        } else {
            (24usize, usize::MAX)
        }
    } else {
        (24usize, usize::MAX)
    };
    let end = if count == usize::MAX { data.len() } else { (start + count * 2).min(data.len()) };
    let units: Vec<u16> = data[start..end].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let n = units.iter().position(|&c| c == 0).unwrap_or(units.len());
    Some((size, time, String::from_utf16_lossy(&units[..n])))
}

// ---------------------------------------------------------------------------
// In-app Recycle Bin view: list, restore, delete forever and empty (D-111)
// ---------------------------------------------------------------------------

/// One item in the current user's Recycle Bin (an `$I` / `$R` pair).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BinEntry {
    /// Original file or folder name (last part of `original`).
    pub name: String,
    /// Original full path recorded in the `$I` file.
    pub original: String,
    /// Original size in bytes (0 for a folder).
    pub size: u64,
    /// Delete time as a Windows FILETIME.
    pub deleted: u64,
    /// Path of the `$R` content in the Recycle Bin folder.
    pub r_path: String,
    /// Path of the `$I` metadata file.
    pub i_path: String,
    /// True when the deleted item was a folder.
    pub is_dir: bool,
}

/// Recycle Bin folders of the current user on every ready local drive.
/// `COREDIR_RECYCLE_BIN_DIR` overrides this with one folder (test hook).
pub fn recycle_dirs() -> Vec<String> {
    if let Some(dir) = std::env::var_os("COREDIR_RECYCLE_BIN_DIR") {
        let dir = dir.to_string_lossy().into_owned();
        if !dir.is_empty() {
            return vec![dir];
        }
    }
    let Some(sid) = current_user_sid() else { return Vec::new() };
    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for i in 0..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let letter = (b'A' + i as u8) as char;
        let root = format!("{letter}:\\");
        let wide = wide(&root);
        let kind = unsafe { GetDriveTypeW(PCWSTR(wide.as_ptr())) };
        if kind != 2 && kind != 3 && kind != 4 {
            continue;
        }
        let dir = format!("{root}$Recycle.Bin\\{sid}");
        if std::path::Path::new(&dir).is_dir() {
            out.push(dir);
        }
    }
    out
}

/// Read every `$I` / `$R` pair in one Recycle Bin folder, newest first. One
/// directory pass collects `$R` names and types, so the bin does not do one
/// extra metadata call per item.
pub fn entries_in(dir: &str) -> Vec<BinEntry> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else { return out };
    let mut i_files: Vec<(String, String)> = Vec::new();
    let mut r_files: std::collections::HashMap<String, (String, bool)> = std::collections::HashMap::new();
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.len() < 4 {
            continue;
        }
        let low = name.to_ascii_lowercase();
        if low.starts_with("$i") {
            i_files.push((name, e.path().to_string_lossy().into_owned()));
        } else if low.starts_with("$r") {
            let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
            r_files.insert(low, (name, is_dir));
        }
    }
    for (file_name, i_path) in i_files {
        let Some((size, deleted, original)) = read_info(&i_path) else { continue };
        // A record without its `$R` content cannot be opened or restored.
        let r_low = format!("$r{}", &file_name[2..]).to_ascii_lowercase();
        let Some((r_name, is_dir)) = r_files.get(&r_low) else { continue };
        let r_path = std::path::Path::new(&i_path)
            .with_file_name(r_name)
            .to_string_lossy()
            .into_owned();
        let is_dir = *is_dir;
        let name = std::path::Path::new(&original)
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| original.clone());
        out.push(BinEntry { name, original, size, deleted, r_path, i_path, is_dir });
    }
    out.sort_by(|a, b| {
        b.deleted
            .cmp(&a.deleted)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    out
}

/// All `$I` / `$R` pairs in the current user's Recycle Bin on every drive.
pub fn list_bin() -> Vec<BinEntry> {
    let mut out = Vec::new();
    for dir in recycle_dirs() {
        out.extend(entries_in(&dir));
    }
    out.sort_by(|a, b| {
        b.deleted
            .cmp(&a.deleted)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    out
}

/// True for a full local path like `D:\Work\a.txt` (drive letter, colon,
/// slash). Recycle Bin records must never restore to a relative path.
fn is_absolute_original(original: &str) -> bool {
    let b = original.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')
}

/// First free path for a restore: the original path, or `<stem> (2)<ext>`.
/// `None` for an invalid original path or when no free name is found.
fn restore_target(original: &str, is_dir: bool) -> Option<String> {
    if !is_absolute_original(original) {
        return None;
    }
    if !std::path::Path::new(original).exists() {
        return Some(original.to_string());
    }
    let p = std::path::Path::new(original);
    let parent = p.parent().map(|x| x.to_path_buf());
    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("item");
    let (stem, ext) = if is_dir {
        (name.to_string(), String::new())
    } else {
        match name.rfind('.') {
            Some(i) if i > 0 => (name[..i].to_string(), name[i..].to_string()),
            _ => (name.to_string(), String::new()),
        }
    };
    for n in 2..10_000u32 {
        let cand_name = format!("{stem} ({n}){ext}");
        let cand = match &parent {
            Some(parent) => parent.join(&cand_name).to_string_lossy().into_owned(),
            None => cand_name,
        };
        if !std::path::Path::new(&cand).exists() {
            return Some(cand);
        }
    }
    None
}

/// Put one Recycle Bin item back where it came from. The `$R` content moves
/// to the original path (missing parent folders are created; a taken name
/// becomes `<stem> (2)<ext>`), then the `$I` record is removed. The move never
/// replaces an existing file or folder. Returns the restored path.
pub fn restore_entry(e: &BinEntry) -> Result<String, String> {
    if !is_absolute_original(&e.original) {
        return Err(format!("The Recycle Bin record for {} has no valid original path.", e.name));
    }
    let r = std::path::Path::new(&e.r_path);
    if !r.exists() {
        let _ = std::fs::remove_file(&e.i_path);
        return Err(format!("The deleted item for {} is no longer in the Recycle Bin.", e.name));
    }
    let target = restore_target(&e.original, e.is_dir)
        .ok_or_else(|| format!("cannot restore {}: no free name in the original folder.", e.name))?;
    if let Some(parent) = std::path::Path::new(&target).parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|err| format!("cannot create {}: {err}", parent.display()))?;
        }
    }
    // MoveFileW without MOVEFILE_REPLACE_EXISTING fails when the target exists,
    // so a restore can never overwrite a file that appeared after the check.
    let rw = wide(&e.r_path);
    let tw = wide(&target);
    if let Err(err) = unsafe { MoveFileW(PCWSTR(rw.as_ptr()), PCWSTR(tw.as_ptr())) } {
        return Err(format!("cannot restore {}: {err}", e.name));
    }
    let _ = std::fs::remove_file(&e.i_path);
    Ok(target)
}

/// Remove one Recycle Bin item permanently: the `$R` content (file or folder)
/// and its `$I` record.
pub fn purge_entry(e: &BinEntry) -> Result<(), String> {
    let mut errors: Vec<String> = Vec::new();
    let r = std::path::Path::new(&e.r_path);
    if r.exists() {
        let res = if r.is_dir() {
            std::fs::remove_dir_all(r)
        } else {
            std::fs::remove_file(r)
        };
        if let Err(err) = res {
            errors.push(format!("{}: {err}", e.name));
        }
    }
    if let Err(err) = std::fs::remove_file(&e.i_path) {
        if err.kind() != std::io::ErrorKind::NotFound {
            errors.push(format!("{}: {err}", e.name));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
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
    fn bin_entries_restore_with_conflict_and_purge() {
        let base = std::env::temp_dir().join(format!("coredir-recycle-bin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let bin_dir = base.join("$Recycle.Bin").join("S-1-5-21-test");
        let originals = base.join("originals");
        std::fs::create_dir_all(&bin_dir).unwrap();
        std::fs::create_dir_all(&originals).unwrap();
        let dir_s = bin_dir.to_string_lossy().into_owned();

        // One file and one folder pair.
        let r1 = bin_dir.join("$R000001.txt");
        let i1 = bin_dir.join("$I000001.txt").to_string_lossy().into_owned();
        std::fs::write(&r1, b"restore me").unwrap();
        let orig1 = originals.join("restored.txt").to_string_lossy().into_owned();
        write_info(&i1, &orig1, 10, 100).unwrap();
        let r2 = bin_dir.join("$R000002");
        let i2 = bin_dir.join("$I000002").to_string_lossy().into_owned();
        std::fs::create_dir_all(r2.join("inner")).unwrap();
        std::fs::write(r2.join("inner").join("a.txt"), b"folder").unwrap();
        let orig2 = originals.join("old-folder").to_string_lossy().into_owned();
        write_info(&i2, &orig2, 0, 200).unwrap();

        let entries = entries_in(&dir_s);
        assert_eq!(entries.len(), 2, "{entries:?}");
        let file = entries.iter().find(|e| e.name == "restored.txt").expect("file entry");
        assert_eq!(file.original, orig1);
        assert_eq!(file.size, 10);
        assert!(file.is_dir == false);
        let folder = entries.iter().find(|e| e.name == "old-folder").expect("folder entry");
        assert!(folder.is_dir);

        // Restore file: the `$R` file moves back and the `$I` record goes away.
        assert_eq!(restore_entry(file).unwrap(), orig1);
        assert_eq!(std::fs::read(&orig1).unwrap(), b"restore me");
        assert!(!PathLike(std::path::PathBuf::from(&file.r_path)).exists());
        assert!(!PathLike(std::path::PathBuf::from(&file.i_path)).exists());

        // Restore folder when the original name is taken: becomes `(2)`.
        std::fs::create_dir_all(&orig2).unwrap();
        let restored = restore_entry(folder).unwrap();
        assert_eq!(restored, originals.join("old-folder (2)").to_string_lossy());
        assert_eq!(std::fs::read(originals.join("old-folder (2)").join("inner").join("a.txt")).unwrap(), b"folder");
        assert!(!PathLike(std::path::PathBuf::from(&folder.i_path)).exists());

        // Purge: removes both `$R` and `$I`.
        let r3 = bin_dir.join("$R000003.dat");
        let i3 = bin_dir.join("$I000003.dat").to_string_lossy().into_owned();
        std::fs::write(&r3, b"trash").unwrap();
        let orig3 = originals.join("trash.dat").to_string_lossy().into_owned();
        write_info(&i3, &orig3, 5, 300).unwrap();
        let entries = entries_in(&dir_s);
        let trash = entries.iter().find(|e| e.name == "trash.dat").expect("trash entry");
        purge_entry(trash).unwrap();
        assert!(!r3.exists());
        assert!(!PathLike(std::path::PathBuf::from(&trash.i_path)).exists());
        assert!(!originals.join("trash.dat").exists());

        // Invalid original paths (for example a one-letter name from a bad
        // record) are refused and never move the item to a relative path.
        let r4 = bin_dir.join("$R000004.bin");
        let i4 = bin_dir.join("$I000004.bin").to_string_lossy().into_owned();
        std::fs::write(&r4, b"bad record").unwrap();
        write_info(&i4, "C", 10, 400).unwrap();
        let entries = entries_in(&dir_s);
        let bad = entries.iter().find(|e| e.name == "C").expect("bad entry");
        assert!(restore_entry(bad).is_err(), "a relative original path must be refused");
        assert!(r4.exists(), "refused restore keeps the $R content");
        purge_entry(bad).unwrap();
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Tiny helper so the test can ask `exists()` on a path stored as a string.
    struct PathLike(std::path::PathBuf);
    impl PathLike {
        fn exists(&self) -> bool {
            self.0.exists()
        }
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
        // Windows format: 4-byte character count at offset 24, path at 28.
        assert_eq!(u32::from_le_bytes(bytes[24..28].try_into().unwrap()) as usize, orig.encode_utf16().count());
        assert_eq!(u16::from_le_bytes([bytes[28], bytes[29]]), 'D' as u16);
        // An Explorer-style record (length prefix) is read correctly.
        let explorer = dir.join("$IEXP001.txt");
        let mut raw = Vec::new();
        raw.extend_from_slice(&2u64.to_le_bytes());
        raw.extend_from_slice(&77u64.to_le_bytes());
        raw.extend_from_slice(&55u64.to_le_bytes());
        let units: Vec<u16> = "C:\\Temp\\x.txt".encode_utf16().collect();
        raw.extend_from_slice(&(units.len() as u32).to_le_bytes());
        for u in &units {
            raw.extend_from_slice(&u.to_le_bytes());
        }
        raw.extend_from_slice(&0u16.to_le_bytes());
        std::fs::write(&explorer, &raw).unwrap();
        assert_eq!(
            read_info(&explorer.to_string_lossy()),
            Some((77, 55, "C:\\Temp\\x.txt".to_string()))
        );
        // Legacy CoreDir 0.3.0 record without the length prefix still reads.
        let legacy = dir.join("$ILEG001.txt");
        let mut raw = Vec::new();
        raw.extend_from_slice(&2u64.to_le_bytes());
        raw.extend_from_slice(&5u64.to_le_bytes());
        raw.extend_from_slice(&66u64.to_le_bytes());
        for u in "D:\\Old\\y.txt".encode_utf16() {
            raw.extend_from_slice(&u.to_le_bytes());
        }
        raw.extend_from_slice(&0u16.to_le_bytes());
        std::fs::write(&legacy, &raw).unwrap();
        assert_eq!(
            read_info(&legacy.to_string_lossy()),
            Some((5, 66, "D:\\Old\\y.txt".to_string()))
        );
        let _ = std::fs::remove_dir_all(&dir);

        assert_eq!(ext_with_dot("a.txt"), ".txt");
        assert_eq!(ext_with_dot("a.tar.gz"), ".gz");
        assert_eq!(ext_with_dot(".gitignore"), "");
        assert_eq!(ext_with_dot("noext"), "");
        assert_eq!(ext_with_dot("trailing."), ".");
        assert_eq!(pair_paths("D:\\$R", 0x0A1B2C, ".png"), ("D:\\$R\\$R0A1B2C.png".to_string(), "D:\\$R\\$I0A1B2C.png".to_string()));
    }
}
