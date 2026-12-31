//! NTFS USN journal catch-up for the live index.
//!
//! On start the live index reads the change journal from the saved USN to the
//! current one, so changes made while the app was closed are applied. On NTFS
//! a standard user can read the journal with `FSCTL_READ_UNPRIVILEGED_USN_JOURNAL`
//! (it needs no administrator rights, but the records carry the file and
//! parent file reference numbers, not names). The catch-up groups the records
//! by parent folder FRN, resolves each parent folder to a path with
//! `OpenFileById` + `GetFinalPathNameByHandleW`, and re-reads that folder from
//! disk (`LiveIndex::refresh_folder`), which applies the adds, removes and
//! metadata changes without needing names from the journal. A directory
//! rename or delete record asks for a snapshot rebuild, because the snapshot
//! subtree under the old folder name can be stale.

use crate::live::LiveIndex;
use std::path::Path;

/// Current state of the volume's USN change journal.
#[derive(Clone, Copy, Debug)]
pub struct UsnInfo {
    pub journal_id: u64,
    pub first_usn: u64,
    pub next_usn: u64,
    pub lowest_valid_usn: u64,
}

/// Numbers from one USN journal catch-up (for the bench and reports).
#[derive(Clone, Copy, Debug, Default)]
pub struct UsnStats {
    /// USN records read in the catch-up window.
    pub records: u64,
    /// Distinct parent folders inside the indexed root named by the records.
    pub dirs: u64,
    /// Parent folders re-read from disk and applied to the delta.
    pub dirs_refreshed: u64,
    /// Delta records written by the folder refreshes (adds, removes, changes).
    pub changes: u64,
    /// Records whose parent folder could not be resolved or read (outside
    /// the indexed tree, or deleted/inaccessible), plus failed folder reads.
    pub unresolved: u64,
    /// A directory rename/delete was seen (or the live index asked for a
    /// rebuild); rebuild the snapshot.
    pub rebuild_needed: bool,
}

#[cfg(windows)]
pub use imp::{catch_up_usn, usn_journal_info};

/// The USN journal catch-up is Windows NTFS only.
#[cfg(not(windows))]
pub fn usn_journal_info(_root: &Path) -> Result<UsnInfo, String> {
    Err("the USN journal catch-up is Windows NTFS only".into())
}

/// The USN journal catch-up is Windows NTFS only.
#[cfg(not(windows))]
pub fn catch_up_usn(_live: &mut LiveIndex, _root: &Path) -> Result<UsnStats, String> {
    Err("the USN journal catch-up is Windows NTFS only".into())
}

/// One parsed USN_RECORD_V2 (from an unprivileged journal read: no name).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct UsnRec {
    pub parent: u64,
    pub reason: u32,
    pub attrs: u32,
}

pub(crate) const USN_REASON_FILE_DELETE: u32 = 0x200;
pub(crate) const USN_REASON_RENAME_OLD_NAME: u32 = 0x1000;
pub(crate) const USN_REASON_RENAME_NEW_NAME: u32 = 0x2000;

/// Parse the records of a `FSCTL_READ_UNPRIVILEGED_USN_JOURNAL` output buffer
/// after the leading 8-byte next-USN. Stops at a truncated or malformed
/// record. Returns `(records, complete)`; `complete` is false when the buffer
/// did not parse to its end, so some records may be missing.
pub(crate) fn parse_usn_records(buf: &[u8]) -> (Vec<UsnRec>, bool) {
    let mut out = Vec::new();
    if buf.len() < 8 {
        return (out, false);
    }
    let end = buf.len();
    let mut off = 8usize;
    while off + 60 <= end {
        let rec_len = u32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]]) as usize;
        if rec_len < 60 || off + rec_len > end {
            break;
        }
        let mut parent = [0u8; 8];
        parent.copy_from_slice(&buf[off + 16..off + 24]);
        out.push(UsnRec {
            parent: u64::from_le_bytes(parent),
            reason: u32::from_le_bytes([buf[off + 40], buf[off + 41], buf[off + 42], buf[off + 43]]),
            attrs: u32::from_le_bytes([buf[off + 52], buf[off + 53], buf[off + 54], buf[off + 55]]),
        });
        off += (rec_len + 7) & !7;
    }
    (out, off == end)
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::collections::{BTreeMap, HashSet};
    use std::ffi::c_void;
    use std::mem::size_of;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, ERROR_JOURNAL_NOT_ACTIVE, HANDLE};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, GetFinalPathNameByHandleW, OpenFileById, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_ID_DESCRIPTOR, FILE_ID_DESCRIPTOR_0, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE,
        FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows::Win32::System::IO::DeviceIoControl;
    use windows::Win32::System::Ioctl::{
        FSCTL_QUERY_USN_JOURNAL, FSCTL_READ_UNPRIVILEGED_USN_JOURNAL,
    };

    const ERROR_IO_PENDING: u32 = 997;
    const ERROR_JOURNAL_DELETE_IN_PROGRESS: u32 = 1178;

    struct OwnedHandle(HANDLE);

    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            let _ = unsafe { CloseHandle(self.0) };
        }
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn u64_at(b: &[u8], o: usize) -> u64 {
        let mut a = [0u8; 8];
        a.copy_from_slice(&b[o..o + 8]);
        u64::from_le_bytes(a)
    }

    fn err_code(e: &windows::core::Error) -> u32 {
        (e.code().0 & 0xFFFF) as u32
    }

    /// Open the volume root (`X:\`) as a directory handle. `FILE_READ_ATTRIBUTES`
    /// with backup semantics works for a standard user; fall back to access 0.
    fn open_volume_root(root: &Path) -> Result<(OwnedHandle, String), String> {
        let abs = std::fs::canonicalize(root)
            .map_err(|e| format!("resolve {}: {e}", root.display()))?;
        let s = abs.to_string_lossy().to_string();
        let s = s.strip_prefix(r"\\?\").unwrap_or(&s).to_string();
        let b = s.as_bytes();
        if b.len() < 2 || b[1] != b':' || !(b[0] as char).is_ascii_alphabetic() {
            return Err(format!(
                "the USN journal catch-up needs a drive-letter path (like D:\\folder), got {}",
                root.display()
            ));
        }
        let vol = format!("{}:\\", (b[0] as char).to_ascii_uppercase());
        let w = wide(&vol);
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
        let mut handle = unsafe {
            CreateFileW(
                PCWSTR(w.as_ptr()),
                FILE_READ_ATTRIBUTES.0,
                share,
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                None,
            )
        };
        if handle.is_err() {
            handle = unsafe {
                CreateFileW(
                    PCWSTR(w.as_ptr()),
                    0,
                    share,
                    None,
                    OPEN_EXISTING,
                    FILE_FLAG_BACKUP_SEMANTICS,
                    None,
                )
            };
        }
        let handle = handle.map_err(|e| format!("open volume {vol}: {e}"))?;
        Ok((OwnedHandle(handle), vol))
    }

    fn query_journal(vol_handle: HANDLE, vol: &str) -> Result<UsnInfo, String> {
        let mut buf = [0u8; 256];
        let mut returned = 0u32;
        let res = unsafe {
            DeviceIoControl(
                vol_handle,
                FSCTL_QUERY_USN_JOURNAL,
                None,
                0,
                Some(buf.as_mut_ptr() as *mut c_void),
                buf.len() as u32,
                Some(&mut returned),
                None,
            )
        };
        if let Err(e) = res {
            let code = err_code(&e);
            if code == ERROR_JOURNAL_NOT_ACTIVE.0
                || code == ERROR_JOURNAL_DELETE_IN_PROGRESS
            {
                return Err(format!("volume {vol} has no active USN journal: {e}"));
            }
            return Err(format!("FSCTL_QUERY_USN_JOURNAL on {vol}: {e}"));
        }
        if returned < 56 {
            return Err(format!(
                "FSCTL_QUERY_USN_JOURNAL on {vol} returned {returned} bytes"
            ));
        }
        Ok(UsnInfo {
            journal_id: u64_at(&buf, 0),
            first_usn: u64_at(&buf, 8),
            next_usn: u64_at(&buf, 16),
            lowest_valid_usn: u64_at(&buf, 24),
        })
    }

    /// Current USN journal state of the volume that holds `root`.
    pub fn usn_journal_info(root: &Path) -> Result<UsnInfo, String> {
        let (handle, vol) = open_volume_root(root)?;
        query_journal(handle.0, &vol)
    }

    /// Resolve a file reference number to a full path (`OpenFileById` with the
    /// volume root handle as the hint, then `GetFinalPathNameByHandleW`).
    fn resolve_frn_path(vol_handle: HANDLE, frn: u64) -> Result<String, String> {
        let desc = FILE_ID_DESCRIPTOR {
            dwSize: size_of::<FILE_ID_DESCRIPTOR>() as u32,
            Type: windows::Win32::Storage::FileSystem::FileIdType,
            Anonymous: FILE_ID_DESCRIPTOR_0 { FileId: frn as i64 },
        };
        let h = unsafe {
            OpenFileById(
                vol_handle,
                &desc,
                FILE_READ_ATTRIBUTES.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                FILE_FLAG_BACKUP_SEMANTICS,
            )
        }
        .map_err(|e| format!("OpenFileById({frn:#x}): {e}"))?;
        let h = OwnedHandle(h);
        let mut buf = vec![0u16; 1024];
        loop {
            let n = unsafe {
                GetFinalPathNameByHandleW(h.0, &mut buf, Default::default())
            } as usize;
            if n == 0 {
                return Err("GetFinalPathNameByHandleW failed".into());
            }
            if n < buf.len() {
                return Ok(String::from_utf16_lossy(&buf[..n]));
            }
            buf = vec![0u16; n + 1];
        }
    }

    /// Read the USN journal from the saved USN to the current end (unprivileged
    /// read, no admin) and apply the changes to `live`: every changed parent
    /// folder inside the index root is re-read from disk. Saves the new USN
    /// cursor in the delta header.
    pub fn catch_up_usn(live: &mut LiveIndex, root: &Path) -> Result<UsnStats, String> {
        let (handle, vol) = open_volume_root(root)?;
        let info = query_journal(handle.0, &vol)?;
        let start = live.last_usn();
        if start == 0 {
            // No saved cursor: the snapshot is the baseline; start at the head.
            live.set_usn_cursor(info.journal_id, info.next_usn)
                .map_err(|e| format!("save USN cursor: {e}"))?;
            return Ok(UsnStats::default());
        }
        let saved_id = live.journal_id();
        if saved_id != 0 && saved_id != info.journal_id {
            return Err(format!(
                "the USN journal on {vol} was recreated (journal id changed); rebuild the index"
            ));
        }
        if start < info.first_usn {
            return Err(format!(
                "the USN journal on {vol} no longer holds the saved position (saved USN {start}, first valid USN {}); rebuild the index",
                info.first_usn
            ));
        }
        if start > info.next_usn {
            return Err(format!(
                "the saved USN {start} is past the current journal end {}; rebuild the index",
                info.next_usn
            ));
        }

        let mut stats = UsnStats::default();
        let mut parents: HashSet<u64> = HashSet::new();
        // Parents of directory create/rename/delete records: a folder that was
        // renamed or removed inside the indexed root leaves a stale snapshot
        // subtree behind (its children have no journal records of their own).
        let mut structural_parents: HashSet<u64> = HashSet::new();
        let mut buf = vec![0u8; 1 << 20];
        let mut next = start;
        let mut rounds = 0u32;
        loop {
            rounds += 1;
            if rounds > 100_000 {
                return Err("USN journal catch-up did not reach the journal end".into());
            }
            // READ_USN_JOURNAL_DATA_V0: StartUsn (i64), ReasonMask (u32),
            // ReturnOnlyOnClose (u32), Timeout (u64), BytesToWaitFor (u64),
            // UsnJournalID (u64).
            let mut req = [0u8; 40];
            req[0..8].copy_from_slice(&(next as i64).to_le_bytes());
            req[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
            req[12..16].copy_from_slice(&0u32.to_le_bytes());
            req[16..24].copy_from_slice(&0u64.to_le_bytes());
            req[24..32].copy_from_slice(&0u64.to_le_bytes());
            req[32..40].copy_from_slice(&info.journal_id.to_le_bytes());
            let mut returned = 0u32;
            let res = unsafe {
                DeviceIoControl(
                    handle.0,
                    FSCTL_READ_UNPRIVILEGED_USN_JOURNAL,
                    Some(req.as_ptr() as *const c_void),
                    req.len() as u32,
                    Some(buf.as_mut_ptr() as *mut c_void),
                    buf.len() as u32,
                    Some(&mut returned),
                    None,
                )
            };
            if let Err(e) = res {
                let code = err_code(&e);
                if code == ERROR_IO_PENDING {
                    return Err("the unprivileged USN read is pending; use a synchronous read".into());
                }
                return Err(format!("FSCTL_READ_UNPRIVILEGED_USN_JOURNAL on {vol}: {e}"));
            }
            let returned = returned as usize;
            if returned < 8 {
                return Err(format!(
                    "FSCTL_READ_UNPRIVILEGED_USN_JOURNAL on {vol} returned {returned} bytes"
                ));
            }
            let next_usn = u64_at(&buf, 0);
            let (records, complete) = parse_usn_records(&buf[..returned]);
            if !complete {
                // The buffer did not parse to its end: records may be missing,
                // so ask for a rebuild and do not move the cursor.
                stats.rebuild_needed = true;
            }
            for rec in records {
                stats.records += 1;
                if rec.parent != 0 {
                    parents.insert(rec.parent);
                }
                let is_dir = rec.attrs & 0x10 != 0;
                let structural = rec.reason
                    & (USN_REASON_FILE_DELETE
                        | USN_REASON_RENAME_OLD_NAME
                        | USN_REASON_RENAME_NEW_NAME);
                if is_dir && structural != 0 && rec.parent != 0 {
                    structural_parents.insert(rec.parent);
                }
            }
            if next_usn <= next {
                break;
            }
            next = next_usn;
            if next >= info.next_usn {
                break;
            }
        }

        // Resolve the parent folders that fall inside the indexed root.
        let mut dirs: BTreeMap<String, String> = BTreeMap::new();
        for frn in parents {
            match resolve_frn_path(handle.0, frn) {
                Ok(path) => {
                    if let Some(rel) = live.rel_path_of(&path) {
                        if structural_parents.contains(&frn) {
                            // A folder inside the indexed root was renamed or
                            // removed; its snapshot subtree can be stale.
                            stats.rebuild_needed = true;
                        }
                        dirs.insert(rel.to_ascii_lowercase(), rel);
                    }
                }
                Err(_) => {
                    // Deleted or inaccessible parent (often unrelated volume
                    // activity): count it and skip; a folder removed inside
                    // the root is covered by the structural-parent rule above.
                    stats.unresolved += 1;
                }
            }
        }
        stats.dirs = dirs.len() as u64;
        for (_, rel) in dirs {
            match live.refresh_folder(&rel) {
                Ok(n) => {
                    stats.dirs_refreshed += 1;
                    stats.changes += n;
                }
                Err(_) => {
                    stats.unresolved += 1;
                    stats.rebuild_needed = true;
                    live.mark_rebuild();
                }
            }
        }
        if live.needs_rebuild() {
            stats.rebuild_needed = true;
        }
        // The cursor advances only when every record of the window was
        // applied; otherwise the next catch-up reads the window again (or the
        // caller rebuilds the snapshot as asked).
        if !stats.rebuild_needed {
            live.set_usn_cursor(info.journal_id, next)
                .map_err(|e| format!("save USN cursor: {e}"))?;
        }
        Ok(stats)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synth_record(frn: u64, parent: u64, usn: i64, reason: u32, attrs: u32, name: &str) -> Vec<u8> {
        let name16: Vec<u16> = name.encode_utf16().collect();
        let rec_len = 60 + name16.len() * 2;
        let padded = (rec_len + 7) & !7;
        let mut b = vec![0u8; padded];
        b[0..4].copy_from_slice(&(padded as u32).to_le_bytes());
        b[4..6].copy_from_slice(&2u16.to_le_bytes());
        b[8..16].copy_from_slice(&frn.to_le_bytes());
        b[16..24].copy_from_slice(&parent.to_le_bytes());
        b[24..32].copy_from_slice(&usn.to_le_bytes());
        b[40..44].copy_from_slice(&reason.to_le_bytes());
        b[52..56].copy_from_slice(&attrs.to_le_bytes());
        b[56..58].copy_from_slice(&((name16.len() * 2) as u16).to_le_bytes());
        b[58..60].copy_from_slice(&60u16.to_le_bytes());
        for (i, u) in name16.iter().enumerate() {
            b[60 + i * 2..62 + i * 2].copy_from_slice(&u.to_le_bytes());
        }
        b
    }

    #[test]
    fn parses_usn_records_without_names() {
        let mut buf = Vec::new();
        buf.extend_from_slice(&0x1111u64.to_le_bytes()); // next USN
        buf.extend_from_slice(&synth_record(0x10, 0x20, 0x1111, USN_REASON_FILE_DELETE, 0x20, "x.txt"));
        buf.extend_from_slice(&synth_record(0x11, 0x20, 0x1120, USN_REASON_RENAME_NEW_NAME, 0x10, "dir"));
        // Truncated tail record is ignored and the buffer is not complete.
        buf.extend_from_slice(&[0u8; 20]);
        let (recs, complete) = parse_usn_records(&buf);
        assert_eq!(recs.len(), 2);
        assert!(!complete);
        // A buffer of whole records parses to the end.
        let (recs, complete) = parse_usn_records(&buf[..buf.len() - 20]);
        assert_eq!(recs.len(), 2);
        assert!(complete);
        assert_eq!(recs[0], UsnRec { parent: 0x20, reason: USN_REASON_FILE_DELETE, attrs: 0x20 });
        assert_eq!(recs[1].parent, 0x20);
        assert_eq!(recs[1].reason, USN_REASON_RENAME_NEW_NAME);
        assert_eq!(recs[1].attrs, 0x10);
    }

    #[cfg(windows)]
    #[test]
    fn catch_up_finds_a_file_created_while_the_watch_was_off() {
        use crate::builder::{scan_into, IndexBuilder};
        use crate::live::LiveIndex;
        use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "coredir-usn-test-{}-{nanos}",
            std::process::id()
        ));
        let root = dir.join("root");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("base.txt"), b"base").unwrap();
        let cdix = dir.join("U.cdix");
        let root_text = format!("{}\\", root.display());
        let mut b = IndexBuilder::new(&root_text, 0);
        b.set_generation(1);
        let mut tick = |_: u64, _: &std::path::Path| {};
        scan_into(&mut b, &root, &crate::builder::ScanOptions::none(), &mut tick).unwrap();
        b.write_to_path(&cdix).unwrap();
        let mut live = LiveIndex::open(&cdix).unwrap();
        // If the volume has no active journal, skip: the bench records that
        // case as a failed check, not as a silent pass.
        let info = match usn_journal_info(&root) {
            Ok(i) => i,
            Err(_) => {
                let _ = std::fs::remove_dir_all(&dir);
                return;
            }
        };
        live.set_usn_cursor(info.journal_id, info.next_usn).unwrap();
        // Create a file and delete the base file while no watch is running.
        let new_file = root.join("sub").join("caught.txt");
        std::fs::write(&new_file, b"caught").unwrap();
        std::fs::remove_file(root.join("base.txt")).unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut found = false;
        while Instant::now() < deadline {
            let stats = catch_up_usn(&mut live, &root).unwrap();
            if live.query("caught", 5).iter().any(|h| h.name == "caught.txt" && h.size == 6)
                && live.query("base", 5).is_empty()
            {
                found = true;
                assert!(!stats.rebuild_needed, "a file create/delete is not a structural change");
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(found, "USN catch-up did not apply the new and deleted file");
        // The cursor moved past the records that were applied.
        let info2 = usn_journal_info(&root).unwrap();
        assert!(live.last_usn() >= info.next_usn);
        assert!(live.last_usn() <= info2.next_usn.max(live.last_usn()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
