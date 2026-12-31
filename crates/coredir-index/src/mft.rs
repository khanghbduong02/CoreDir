//! Admin fast build: read the NTFS Master File Table (MFT) directly.
//!
//! With administrator rights a volume can be opened (`\\.\X:`) and its MFT
//! data stream read. Every MFT record holds the file name, the parent folder
//! reference, the attributes, the size and the last-write time, so no folder
//! walk is needed. The scan adds the subtree under `root` (the same tree
//! `scan_into` walks), so both builds can be compared on one data set.
//! The full scan needs no admin rights; this path is the optional fast build.

use crate::builder::{IndexBuilder, ScanOptions, ScanStats};
use std::path::Path;

/// Numbers from the MFT read (for the bench and reports).
#[derive(Clone, Copy, Debug, Default)]
pub struct MftStats {
    /// MFT records read from the volume (all records, in use or not).
    pub records: u64,
    /// In-use base records with a file name (the volume's live files and folders).
    pub in_use: u64,
    /// Bytes of the MFT data stream read.
    pub bytes: u64,
    /// Records the parser rejected (bad magic, bad fixup, bad attribute).
    pub errors: u64,
}

#[cfg(windows)]
pub use imp::{is_elevated, scan_mft_into};

/// The MFT fast build is Windows NTFS only.
#[cfg(not(windows))]
pub fn is_elevated() -> bool {
    false
}

/// The MFT fast build is Windows NTFS only.
#[cfg(not(windows))]
pub fn scan_mft_into(
    _builder: &mut IndexBuilder,
    _root: &Path,
    _options: &ScanOptions,
    _progress: &mut dyn FnMut(u64, &Path),
) -> Result<(ScanStats, MftStats), String> {
    Err("the MFT fast build reads the Windows NTFS file table; it is not available on this platform"
        .into())
}

#[cfg(windows)]
mod imp {
    use super::*;
    use crate::builder::{ScanChild, ScannedChild};
    use std::collections::VecDeque;
    use std::ffi::c_void;
    use std::fs::File;
    use std::mem::size_of;
    use std::os::windows::fs::FileExt;
    use std::os::windows::io::FromRawHandle;
    use std::path::PathBuf;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{
        CloseHandle, ERROR_ACCESS_DENIED, GENERIC_READ, HANDLE,
    };
    use windows::Win32::Security::{
        GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
    };
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
        FILE_ATTRIBUTE_NORMAL, FILE_FLAG_BACKUP_SEMANTICS, FILE_READ_ATTRIBUTES,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows::Win32::System::IO::DeviceIoControl;
    use windows::Win32::System::Ioctl::{FSCTL_GET_NTFS_VOLUME_DATA, NTFS_VOLUME_DATA_BUFFER};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    const FILE_MAGIC: u32 = 0x454C_4946; // "FILE"
    const ATTR_STANDARD_INFORMATION: u32 = 0x10;
    const ATTR_ATTRIBUTE_LIST: u32 = 0x20;
    const ATTR_FILE_NAME: u32 = 0x30;
    const ATTR_DATA: u32 = 0x80;
    const ATTR_END: u32 = 0xFFFF_FFFF;
    const RECORD_IN_USE: u16 = 0x0001;
    const RECORD_IS_DIRECTORY: u16 = 0x0002;
    const ATTR_REPARSE_POINT: u32 = 0x400;
    const SECTOR_SIZE: usize = 512;
    /// MFT read chunk target: 8 MiB of clusters.
    const CHUNK_BYTES: u64 = 8 << 20;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// True when the current process runs with an elevated (administrator) token.
    pub fn is_elevated() -> bool {
        unsafe {
            let mut token = HANDLE::default();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
                return false;
            }
            let mut elevation = TOKEN_ELEVATION::default();
            let mut len = 0u32;
            let ok = GetTokenInformation(
                token,
                TokenElevation,
                Some(&mut elevation as *mut _ as *mut c_void),
                size_of::<TOKEN_ELEVATION>() as u32,
                &mut len,
            )
            .is_ok();
            let _ = CloseHandle(token);
            ok && elevation.TokenIsElevated != 0
        }
    }

    /// `\\.\X:` for a rooted path on drive X.
    fn volume_for(root: &Path) -> Result<String, String> {
        let s = root.to_string_lossy();
        let s = s.strip_prefix(r"\\?\").unwrap_or(&s);
        let b = s.as_bytes();
        if b.len() >= 2 && b[1] == b':' && (b[0] as char).is_ascii_alphabetic() {
            return Ok(format!("\\\\.\\{}:", (b[0] as char).to_ascii_uppercase()));
        }
        Err(format!(
            "the MFT fast build needs a drive-letter path (like D:\\folder), got {}",
            root.display()
        ))
    }

    /// File reference number (64-bit file id) of a file or folder.
    fn file_id_of(path: &Path) -> Result<u64, String> {
        let w = wide(&path.to_string_lossy());
        let handle = unsafe {
            CreateFileW(
                PCWSTR(w.as_ptr()),
                FILE_READ_ATTRIBUTES.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                None,
            )
        }
        .map_err(|e| format!("open {}: {e}", path.display()))?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        let res = unsafe { GetFileInformationByHandle(handle, &mut info) };
        let _ = unsafe { CloseHandle(handle) };
        res.map_err(|e| format!("file id of {}: {e}", path.display()))?;
        Ok(((info.nFileIndexHigh as u64) << 32) | info.nFileIndexLow as u64)
    }

    fn read_at(file: &File, buf: &mut [u8], offset: u64) -> Result<(), String> {
        let mut done = 0usize;
        while done < buf.len() {
            let n = file
                .seek_read(&mut buf[done..], offset + done as u64)
                .map_err(|e| format!("read volume at byte {offset}: {e}"))?;
            if n == 0 {
                return Err(format!(
                    "short read on the volume at byte {}",
                    offset + done as u64
                ));
            }
            done += n;
        }
        Ok(())
    }

    fn u16_at(b: &[u8], o: usize) -> Option<u16> {
        b.get(o..o + 2).map(|s| u16::from_le_bytes([s[0], s[1]]))
    }

    fn u32_at(b: &[u8], o: usize) -> u32 {
        u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
    }

    fn u64_at(b: &[u8], o: usize) -> u64 {
        let mut a = [0u8; 8];
        a.copy_from_slice(&b[o..o + 8]);
        u64::from_le_bytes(a)
    }

    /// Apply the update-sequence fixup of one MFT record in place. Returns
    /// false when the fixup is damaged (torn write or bad layout).
    fn apply_fixup(rec: &mut [u8]) -> bool {
        let Some(usa_off) = u16_at(rec, 4).map(|v| v as usize) else {
            return false;
        };
        let Some(usa_cnt) = u16_at(rec, 6).map(|v| v as usize) else {
            return false;
        };
        if usa_cnt < 1 || usa_off + usa_cnt * 2 > rec.len() {
            return false;
        }
        let usn = u16::from_le_bytes([rec[usa_off], rec[usa_off + 1]]);
        for i in 1..usa_cnt {
            let end = i * SECTOR_SIZE - 2;
            if end + 2 > rec.len() {
                return false;
            }
            if u16::from_le_bytes([rec[end], rec[end + 1]]) != usn {
                return false;
            }
            let val = u16::from_le_bytes([rec[usa_off + 2 * i], rec[usa_off + 2 * i + 1]]);
            rec[end] = val as u8;
            rec[end + 1] = (val >> 8) as u8;
        }
        true
    }

    /// Decode one mapping-pairs run list. Returns `(start vcn, lcn, clusters)`
    /// per run; `start_vcn` is the attribute's start VCN.
    fn decode_runs(attr: &[u8], run_off: usize, start_vcn: u64) -> Result<Vec<(u64, u64, u64)>, String> {
        let mut runs = Vec::new();
        let mut vcn = start_vcn;
        let mut lcn = 0i64;
        let mut i = run_off;
        while i < attr.len() {
            let head = attr[i];
            if head == 0 {
                break;
            }
            let len_size = (head & 0x0F) as usize;
            let off_size = (head >> 4) as usize;
            if len_size == 0
                || len_size > 8
                || off_size > 8
                || i + 1 + len_size + off_size > attr.len()
            {
                return Err("bad MFT $DATA run list".into());
            }
            i += 1;
            let mut count = 0u64;
            for k in 0..len_size {
                count |= (attr[i + k] as u64) << (8 * k);
            }
            i += len_size;
            if off_size == 0 {
                return Err("sparse MFT $DATA run is not supported".into());
            }
            let mut delta = 0i64;
            for k in 0..off_size {
                delta |= (attr[i + k] as i64) << (8 * k);
            }
            if off_size < 8 {
                let sign = 1i64 << (off_size * 8 - 1);
                if delta & sign != 0 {
                    delta |= !((1i64 << (off_size * 8)) - 1);
                }
            }
            i += off_size;
            if count == 0 {
                return Err("zero-length MFT $DATA run".into());
            }
            lcn += delta;
            if lcn < 0 {
                return Err("negative LCN in the MFT $DATA run list".into());
            }
            runs.push((vcn, lcn as u64, count));
            vcn += count;
        }
        if runs.is_empty() {
            return Err("MFT $DATA has no runs".into());
        }
        Ok(runs)
    }

    /// Data runs of the `$MFT` file, read from MFT record 0.
    fn mft_data_runs(record0: &mut [u8]) -> Result<Vec<(u64, u64, u64)>, String> {
        if record0.len() < 64 || u32_at(record0, 0) != FILE_MAGIC {
            return Err("MFT record 0 does not start with FILE".into());
        }
        if !apply_fixup(record0) {
            return Err("MFT record 0 fixup check failed".into());
        }
        let mut off = u16_at(record0, 0x14).ok_or("MFT record 0 has no attribute offset")? as usize;
        let mut runs: Vec<(u64, u64, u64)> = Vec::new();
        loop {
            if off + 8 > record0.len() {
                break;
            }
            let ty = u32_at(record0, off);
            if ty == ATTR_END {
                break;
            }
            let len = u32_at(record0, off + 4) as usize;
            if len < 16 || off + len > record0.len() {
                return Err("MFT record 0 has a bad attribute length".into());
            }
            if ty == ATTR_ATTRIBUTE_LIST {
                return Err(
                    "MFT record 0 has an $ATTRIBUTE_LIST (MFT runs in extension records); the fast build does not support this volume"
                        .into(),
                );
            }
            let non_res = record0[off + 8] != 0;
            let name_len = record0[off + 9];
            if ty == ATTR_DATA && name_len == 0 {
                if !non_res {
                    return Err("MFT $DATA is resident".into());
                }
                if len < 0x40 {
                    return Err(
                        "MFT record 0 $DATA attribute is too short for a non-resident header"
                            .into(),
                    );
                }
                let start_vcn = u64_at(record0, off + 0x10);
                let run_off = u16_at(record0, off + 0x20)
                    .ok_or("MFT $DATA has no run-list offset")? as usize;
                if run_off >= len {
                    return Err("MFT $DATA run-list offset is past the attribute".into());
                }
                let mut part = decode_runs(&record0[off..off + len], run_off, start_vcn)?;
                runs.append(&mut part);
            }
            off += len;
        }
        if runs.is_empty() {
            return Err("MFT record 0 has no unnamed $DATA attribute".into());
        }
        runs.sort_unstable_by_key(|r| r.0);
        let mut expect = 0u64;
        for r in &runs {
            if r.0 != expect {
                return Err("MFT $DATA runs have a gap".into());
            }
            expect += r.2;
        }
        Ok(runs)
    }

    struct ParsedName {
        frn: u64,
        parent: u64,
        flags: u16,
        attrs: u32,
        size: u64,
        mtime: u64,
        name_off: usize,
        name_len: usize,
    }

    enum Outcome {
        Parsed(ParsedName),
        Unused,
        Invalid,
    }

    /// Parse one fixed-up MFT record. Reads the first Win32 $FILE_NAME (not
    /// the DOS 8.3 name), $STANDARD_INFORMATION (attributes and last-write
    /// time) and the unnamed $DATA stream size.
    fn parse_record(rec: &mut [u8], index: u32) -> Outcome {
        if rec.len() < 64 {
            return Outcome::Invalid;
        }
        let magic = u32_at(rec, 0);
        if magic == 0 {
            return Outcome::Unused;
        }
        if magic != FILE_MAGIC {
            return Outcome::Invalid;
        }
        if !apply_fixup(rec) {
            return Outcome::Invalid;
        }
        let flags = u16::from_le_bytes([rec[0x16], rec[0x17]]);
        if flags & RECORD_IN_USE == 0 {
            return Outcome::Unused;
        }
        if u64_at(rec, 0x20) != 0 {
            // Extension record of a file whose attributes do not fit in one record.
            return Outcome::Unused;
        }
        let mut off = u16::from_le_bytes([rec[0x14], rec[0x15]]) as usize;
        let mut attrs: Option<u32> = None;
        let mut mtime: Option<u64> = None;
        let mut size = 0u64;
        // (name byte offset, name length in UTF-16 units, namespace)
        let mut name: Option<(usize, usize, u8, u64)> = None;
        loop {
            if off + 8 > rec.len() {
                break;
            }
            let ty = u32_at(rec, off);
            if ty == ATTR_END {
                break;
            }
            let len = u32_at(rec, off + 4) as usize;
            if len < 16 || off + len > rec.len() {
                return Outcome::Invalid;
            }
            let non_res = rec[off + 8] != 0;
            let attr_name_len = rec[off + 9] as usize;
            if !non_res && len >= 0x18 {
                let val_len = u32_at(rec, off + 0x10) as usize;
                let val_off = u16_at(rec, off + 0x14).unwrap_or(0) as usize;
                if val_off + val_len <= len {
                    let v = off + val_off;
                    match ty {
                        ATTR_STANDARD_INFORMATION if val_len >= 0x24 => {
                            mtime = Some(u64_at(rec, v + 0x08));
                            attrs = Some(u32_at(rec, v + 0x20));
                        }
                        ATTR_FILE_NAME if attr_name_len == 0 && val_len >= 0x42 => {
                            let ns = rec[v + 0x41];
                            let nlen = rec[v + 0x40] as usize;
                            if ns != 2 && 0x42 + nlen * 2 <= val_len {
                                let better = match name {
                                    None => true,
                                    Some((_, _, old_ns, _)) => {
                                        old_ns == 0 && (ns == 1 || ns == 3)
                                    }
                                };
                                if better {
                                    name = Some((v + 0x42, nlen, ns, u64_at(rec, v)));
                                }
                            }
                        }
                        ATTR_DATA if attr_name_len == 0 => {
                            size = size.max(val_len as u64);
                        }
                        _ => {}
                    }
                }
            } else if non_res && ty == ATTR_DATA && attr_name_len == 0 && len >= 0x40 {
                size = size.max(u64_at(rec, off + 0x30));
            }
            off += len;
        }
        let Some((name_off, name_len, _, parent)) = name else {
            return Outcome::Unused;
        };
        let seq = u16::from_le_bytes([rec[0x10], rec[0x11]]) as u64;
        Outcome::Parsed(ParsedName {
            frn: (seq << 48) | index as u64,
            parent,
            flags,
            attrs: attrs.unwrap_or(0),
            size,
            mtime: mtime.unwrap_or(0),
            name_off,
            name_len,
        })
    }

    struct MftRec {
        frn: u64,
        parent: u64,
        /// MFT record flags: 0x0002 = directory (the SI attributes do not
        /// carry the directory bit).
        flags: u16,
        attrs: u32,
        size: u64,
        mtime: u64,
        name_off: u32,
        name_len: u16,
    }

    fn process_record(
        rec: &mut [u8],
        index: u32,
        recs: &mut Vec<MftRec>,
        names: &mut Vec<u16>,
        stats: &mut MftStats,
    ) {
        stats.records += 1;
        match parse_record(rec, index) {
            Outcome::Parsed(p) => {
                stats.in_use += 1;
                let name_off = names.len();
                if name_off > u32::MAX as usize || p.name_len > u16::MAX as usize {
                    stats.errors += 1;
                    return;
                }
                for k in 0..p.name_len {
                    let o = p.name_off + k * 2;
                    names.push(u16::from_le_bytes([rec[o], rec[o + 1]]));
                }
                recs.push(MftRec {
                    frn: p.frn,
                    parent: p.parent,
                    flags: p.flags,
                    attrs: p.attrs,
                    size: p.size,
                    mtime: p.mtime,
                    name_off: name_off as u32,
                    name_len: p.name_len as u16,
                });
            }
            Outcome::Unused => {}
            Outcome::Invalid => stats.errors += 1,
        }
    }

    /// Read the volume MFT and add the subtree under `root` to `builder`
    /// (folder 0 = `root`). Needs administrator rights and an NTFS volume.
    pub fn scan_mft_into(
        builder: &mut IndexBuilder,
        root: &Path,
        options: &ScanOptions,
        progress: &mut dyn FnMut(u64, &Path),
    ) -> Result<(ScanStats, MftStats), String> {
        if builder.folder_count() == 0 {
            return Err("builder has no root folder".into());
        }
        let root_abs = std::fs::canonicalize(root)
            .map_err(|e| format!("scan {}: {e}", root.display()))?;
        if !root_abs.is_dir() {
            return Err(format!("scan {}: not a folder", root.display()));
        }
        let root_frn = file_id_of(&root_abs)?;
        let vol = volume_for(&root_abs)?;
        let vw = wide(&vol);
        let handle = unsafe {
            CreateFileW(
                PCWSTR(vw.as_ptr()),
                GENERIC_READ.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
        }
        .map_err(|e| {
            let code = (e.code().0 & 0xFFFF) as u32;
            if code == ERROR_ACCESS_DENIED.0 {
                format!("the MFT fast build needs administrator rights: opening {vol} was denied ({e})")
            } else {
                format!("open volume {vol}: {e}")
            }
        })?;

        let mut vd = NTFS_VOLUME_DATA_BUFFER::default();
        let mut returned = 0u32;
        let io = unsafe {
            DeviceIoControl(
                handle,
                FSCTL_GET_NTFS_VOLUME_DATA,
                None,
                0,
                Some(&mut vd as *mut _ as *mut c_void),
                size_of::<NTFS_VOLUME_DATA_BUFFER>() as u32,
                Some(&mut returned),
                None,
            )
        };
        if let Err(e) = io {
            let _ = unsafe { CloseHandle(handle) };
            return Err(format!(
                "read NTFS volume data for {vol}: {e} (the MFT fast build needs an NTFS volume)"
            ));
        }
        let file = unsafe { File::from_raw_handle(handle.0) };

        let cluster = vd.BytesPerCluster as u64;
        let record_size = vd.BytesPerFileRecordSegment as usize;
        let mft_start = vd.MftStartLcn.max(0) as u64 * cluster;
        let mft_len = vd.MftValidDataLength.max(0) as u64;
        if cluster < SECTOR_SIZE as u64 || cluster % SECTOR_SIZE as u64 != 0 {
            return Err(format!("volume {vol} has an unsupported cluster size ({cluster})"));
        }
        if record_size < SECTOR_SIZE || record_size % SECTOR_SIZE != 0 || record_size > 65536 {
            return Err(format!(
                "volume {vol} has an unsupported MFT record size ({record_size} bytes)"
            ));
        }
        if mft_len < record_size as u64 {
            return Err(format!("volume {vol} reports an empty MFT"));
        }

        // Record 0 holds the $MFT data runs; read it first.
        let rec0_buf_len = record_size.div_ceil(SECTOR_SIZE) * SECTOR_SIZE;
        let mut record0 = vec![0u8; rec0_buf_len];
        read_at(&file, &mut record0, mft_start)?;
        let runs = mft_data_runs(&mut record0[..record_size])?;

        let total_records = mft_len / record_size as u64;
        let mut stats = MftStats::default();
        let mut recs: Vec<MftRec> = Vec::new();
        let mut names: Vec<u16> = Vec::new();
        let chunk_clusters = (CHUNK_BYTES / cluster).max(1);
        let mut chunk = vec![0u8; (chunk_clusters * cluster) as usize];
        let mut leftover: Vec<u8> = Vec::new();
        let mut records_done: u64 = 0;
        let mut stream_pos: u64 = 0;
        'runs: for run in &runs {
            let mut remaining = run.2;
            let mut lcn = run.1;
            while remaining > 0 {
                if records_done >= total_records {
                    break 'runs;
                }
                let n = remaining.min(chunk_clusters);
                let bytes = (n * cluster) as usize;
                let buf = &mut chunk[..bytes];
                read_at(&file, buf, lcn * cluster)?;
                let processed = bytes.min((mft_len - stream_pos) as usize);
                stats.bytes += processed as u64;
                stream_pos += bytes as u64;
                let mut pos = 0usize;
                if !leftover.is_empty() {
                    let need = record_size - leftover.len();
                    let take = need.min(bytes);
                    leftover.extend_from_slice(&buf[..take]);
                    pos += take;
                    if leftover.len() == record_size {
                        process_record(
                            &mut leftover,
                            records_done as u32,
                            &mut recs,
                            &mut names,
                            &mut stats,
                        );
                        records_done += 1;
                        leftover.clear();
                    }
                }
                while pos + record_size <= bytes && records_done < total_records {
                    let idx = records_done as u32;
                    process_record(
                        &mut buf[pos..pos + record_size],
                        idx,
                        &mut recs,
                        &mut names,
                        &mut stats,
                    );
                    pos += record_size;
                    records_done += 1;
                }
                if pos < bytes && records_done < total_records {
                    leftover.clear();
                    leftover.extend_from_slice(&buf[pos..]);
                }
                remaining -= n;
                lcn += n;
            }
        }
        drop(file);

        if records_done < total_records {
            return Err(format!(
                "MFT data runs cover only {records_done} of {total_records} records (MFT valid length {mft_len} bytes)"
            ));
        }

        let mut scan = ScanStats::default();
        add_mft_subtree(
            &recs,
            &names,
            root_frn,
            &root_abs,
            options,
            builder,
            &mut scan,
            progress,
        )?;
        Ok((scan, stats))
    }

    /// Add the MFT records in the subtree under `root_frn` to `builder`
    /// (folder 0 = `root`), with the same scan policy as `scan_into`: folders
    /// are rebuilt from parent references, skip-list folders are counted and
    /// not added, reparse folders are stored as entries and not followed.
    #[allow(clippy::too_many_arguments)]
    fn add_mft_subtree(
        recs: &[MftRec],
        names: &[u16],
        root_frn: u64,
        root: &Path,
        options: &ScanOptions,
        builder: &mut IndexBuilder,
        scan: &mut ScanStats,
        progress: &mut dyn FnMut(u64, &Path),
    ) -> Result<(), String> {
        let mut by_parent: Vec<(u64, u32)> = recs
            .iter()
            .enumerate()
            .map(|(i, r)| (r.parent, i as u32))
            .collect();
        by_parent.sort_unstable_by_key(|x| x.0);
        let mut seen: u64 = 0;
        let mut last_progress: u64 = 0;
        let mut queue: VecDeque<(u64, u32, PathBuf)> = VecDeque::new();
        queue.push_back((root_frn, 0u32, root.to_path_buf()));
        let mut visited: u64 = 0;
        let limit = recs.len() as u64 + 2;
        while let Some((frn, folder_id, path)) = queue.pop_front() {
            visited += 1;
            if visited > limit {
                return Err("MFT folder tree has a loop or too many folder visits".into());
            }
            let lo = by_parent.partition_point(|x| x.0 < frn);
            let hi = by_parent.partition_point(|x| x.0 <= frn);
            for &(_, idx) in &by_parent[lo..hi] {
                let r = &recs[idx as usize];
                let name = String::from_utf16_lossy(
                    &names[r.name_off as usize..r.name_off as usize + r.name_len as usize],
                );
                let child = ScanChild {
                    name: &name,
                    is_dir: r.flags & RECORD_IS_DIRECTORY != 0,
                    attrs: r.attrs,
                    size: r.size,
                    mtime: r.mtime,
                };
                match builder.add_scanned_child(folder_id, &child, options, scan) {
                    ScannedChild::Folder(id) => queue.push_back((r.frn, id, path.join(&name))),
                    ScannedChild::File => {
                        seen += 1;
                        if seen % 10_000 == 0 {
                            last_progress = seen;
                            progress(seen, &path);
                        }
                    }
                    ScannedChild::Skipped => {}
                }
            }
        }
        if seen != last_progress {
            progress(seen, root);
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn put_u16(b: &mut [u8], o: usize, v: u16) {
            b[o..o + 2].copy_from_slice(&v.to_le_bytes());
        }
        fn put_u32(b: &mut [u8], o: usize, v: u32) {
            b[o..o + 4].copy_from_slice(&v.to_le_bytes());
        }
        fn put_u64(b: &mut [u8], o: usize, v: u64) {
            b[o..o + 8].copy_from_slice(&v.to_le_bytes());
        }

        /// One 1024-byte MFT record with the attributes a file record carries.
        /// The sector-end words are the update sequence number; the real
        /// values sit in the USA and are restored by the fixup.
        fn synth_record(name: &str, parent: u64, seq: u16, flags: u16) -> Vec<u8> {
            let mut r = vec![0u8; 1024];
            r[0..4].copy_from_slice(b"FILE");
            put_u16(&mut r, 4, 0x30); // USA offset
            put_u16(&mut r, 6, 3); // USA count: 1 + 2 sectors
            put_u16(&mut r, 0x10, seq);
            put_u16(&mut r, 0x16, flags);
            put_u16(&mut r, 0x14, 0x38); // first attribute
            put_u32(&mut r, 0x18, 0x30); // used size (not parsed)
            put_u64(&mut r, 0x20, 0); // base record
            put_u16(&mut r, 0x30, 0xAAAA); // USN
            // The last two bytes of each sector hold the USN on disk; the USA
            // holds the real values that the fixup writes back.
            put_u16(&mut r, 0x32, 0x1111);
            put_u16(&mut r, 0x34, 0x2222);
            put_u16(&mut r, 510, 0xAAAA);
            put_u16(&mut r, 1022, 0xAAAA);

            let mut off = 0x38;
            // $STANDARD_INFORMATION (resident, 0x30 bytes): mtime at +8, attrs at +0x20.
            let v = off + 0x18;
            put_u32(&mut r, off, ATTR_STANDARD_INFORMATION);
            put_u32(&mut r, off + 4, 0x18 + 0x30);
            put_u32(&mut r, off + 0x10, 0x30);
            put_u16(&mut r, off + 0x14, 0x18);
            put_u64(&mut r, v + 0x08, 0x01DB_0000_0000_1234);
            put_u32(&mut r, v + 0x20, 0x20);
            off += 0x18 + 0x30;

            // $FILE_NAME (resident): parent FRN, Win32 name.
            let name16: Vec<u16> = name.encode_utf16().collect();
            let val_len = 0x42 + name16.len() * 2;
            let attr_len = (0x18 + val_len + 7) & !7;
            let v = off + 0x18;
            put_u32(&mut r, off, ATTR_FILE_NAME);
            put_u32(&mut r, off + 4, attr_len as u32);
            put_u32(&mut r, off + 0x10, val_len as u32);
            put_u16(&mut r, off + 0x14, 0x18);
            put_u64(&mut r, v, parent);
            r[v + 0x40] = name16.len() as u8;
            r[v + 0x41] = 3; // Win32 & DOS
            for (i, c) in name16.iter().enumerate() {
                put_u16(&mut r, v + 0x42 + i * 2, *c);
            }
            off += attr_len;

            // $DATA (resident, unnamed): 12 bytes.
            let v = off + 0x18;
            put_u32(&mut r, off, ATTR_DATA);
            put_u32(&mut r, off + 4, 0x18 + 12);
            put_u32(&mut r, off + 0x10, 12);
            put_u16(&mut r, off + 0x14, 0x18);
            r[v] = 0xAB;
            off += 0x18 + 12;

            put_u32(&mut r, off, ATTR_END);
            r
        }

        #[test]
        fn parses_a_file_record() {
            let mut rec = synth_record("report.pdf", 0x0007_0000_0000_0005, 42, 1);
            match parse_record(&mut rec, 100) {
                Outcome::Parsed(p) => {
                    assert_eq!(p.frn, (42u64 << 48) | 100);
                    assert_eq!(p.parent, 0x0007_0000_0000_0005);
                    assert_eq!(p.flags, 1);
                    assert_eq!(p.attrs, 0x20);
                    assert_eq!(p.mtime, 0x01DB_0000_0000_1234);
                    assert_eq!(p.size, 12);
                    let units: Vec<u16> = (0..p.name_len)
                        .map(|k| u16::from_le_bytes([rec[p.name_off + k * 2], rec[p.name_off + k * 2 + 1]]))
                        .collect();
                    assert_eq!(String::from_utf16(&units).unwrap(), "report.pdf");
                }
                _ => panic!("valid record was not parsed"),
            }
        }

        #[test]
        fn rejects_bad_fixup_and_ignores_deleted_records() {
            // A torn record (wrong sector-end word) is invalid.
            let mut torn = synth_record("report.pdf", 5, 1, 1);
            put_u16(&mut torn, 1022, 0xBEEF);
            assert!(matches!(parse_record(&mut torn, 1), Outcome::Invalid));

            // A free record (in-use flag clear) is unused, not an error.
            let mut free = synth_record("old.txt", 5, 1, 0);
            assert!(matches!(parse_record(&mut free, 2), Outcome::Unused));

            // An extension record (base reference set) is not a name of its own.
            let mut ext = synth_record("ext.txt", 5, 1, 1);
            put_u64(&mut ext, 0x20, 0x0001_0000_0000_0003);
            assert!(matches!(parse_record(&mut ext, 3), Outcome::Unused));

            // A zeroed record is unused.
            let mut zero = vec![0u8; 1024];
            assert!(matches!(parse_record(&mut zero, 4), Outcome::Unused));
        }

        /// Record 0 with one non-resident unnamed $DATA attribute of
        /// `attr_len` bytes (run list at +0x40: 3 clusters at LCN 100).
        fn synth_record0(attr_len: usize, with_runs: bool) -> Vec<u8> {
            let mut r = vec![0u8; 1024];
            r[0..4].copy_from_slice(b"FILE");
            put_u16(&mut r, 4, 0x30);
            put_u16(&mut r, 6, 3);
            put_u16(&mut r, 0x10, 1);
            put_u16(&mut r, 0x16, 1);
            put_u16(&mut r, 0x14, 0x38);
            put_u16(&mut r, 0x30, 0xAAAA);
            put_u16(&mut r, 0x32, 0x1111);
            put_u16(&mut r, 0x34, 0x2222);
            put_u16(&mut r, 510, 0xAAAA);
            put_u16(&mut r, 1022, 0xAAAA);
            let off = 0x38;
            put_u32(&mut r, off, ATTR_DATA);
            put_u32(&mut r, off + 4, attr_len as u32);
            r[off + 8] = 1; // non-resident
            put_u64(&mut r, off + 0x10, 0); // start VCN
            put_u16(&mut r, off + 0x20, 0x40); // run-list offset
            if with_runs {
                r[off + 0x40] = 0x11;
                r[off + 0x41] = 3;
                r[off + 0x42] = 100;
                r[off + 0x43] = 0;
            }
            put_u32(&mut r, off + attr_len, ATTR_END);
            r
        }

        fn rec(
            frn: u64,
            parent: u64,
            flags: u16,
            attrs: u32,
            name: &str,
            names: &mut Vec<u16>,
            size: u64,
            mtime: u64,
        ) -> MftRec {
            let name16: Vec<u16> = name.encode_utf16().collect();
            let off = names.len() as u32;
            names.extend_from_slice(&name16);
            MftRec {
                frn,
                parent,
                flags,
                attrs,
                size,
                mtime,
                name_off: off,
                name_len: name16.len() as u16,
            }
        }

        #[test]
        fn record0_data_runs_are_checked() {
            let mut ok = synth_record0(0x48, true);
            assert_eq!(mft_data_runs(&mut ok[..1024]).unwrap(), vec![(0, 100, 3)]);
            // A non-resident attribute shorter than its 0x40-byte header is
            // rejected, not read out of bounds.
            let mut short = synth_record0(0x20, false);
            assert!(mft_data_runs(&mut short[..1024]).is_err());
            // A record 0 with no $DATA attribute is an error too.
            let mut none = synth_record0(0x48, true);
            put_u32(&mut none, 0x38, ATTR_END);
            assert!(mft_data_runs(&mut none[..1024]).is_err());
        }

        #[test]
        fn subtree_walk_applies_scan_policy() {
            let tmp = std::env::temp_dir().join(format!(
                "coredir-mft-test-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir_all(&tmp).unwrap();
            let mut names: Vec<u16> = Vec::new();
            let d = 0x10u32; // FILE_ATTRIBUTE_DIRECTORY
            let mut recs = Vec::new();
            // docs (101) under root 100; sub (102) under docs; Windows (103)
            // is skipped; link (104) is a reparse folder; other (999) is foreign.
            // Folders are told apart by the MFT record flag 0x0002, not by
            // the SI attributes (which carry no directory bit).
            recs.push(rec(101, 100, 2, d, "docs", &mut names, 0, 0));
            recs.push(rec(102, 101, 2, d, "sub", &mut names, 0, 0));
            recs.push(rec(103, 100, 2, d, "Windows", &mut names, 0, 0));
            recs.push(rec(104, 100, 2, d | 0x400, "link", &mut names, 0, 0));
            recs.push(rec(999, 0, 2, d, "other", &mut names, 0, 0));
            recs.push(rec(201, 100, 1, 0x20, "top.txt", &mut names, 11, 1111));
            recs.push(rec(202, 101, 1, 0x20, "a.txt", &mut names, 22, 2222));
            recs.push(rec(203, 102, 1, 0x20, "b.txt", &mut names, 33, 3333));
            recs.push(rec(204, 103, 1, 0x20, "win.txt", &mut names, 44, 4444));
            recs.push(rec(205, 104, 1, 0x20, "behind-link.txt", &mut names, 55, 5555));
            recs.push(rec(206, 999, 1, 0x20, "foreign.txt", &mut names, 66, 6666));
            let mut b = IndexBuilder::new("D:\\", 0);
            let mut scan = ScanStats::default();
            let mut ticks = 0u64;
            add_mft_subtree(
                &recs,
                &names,
                100,
                &tmp,
                &ScanOptions::default(),
                &mut b,
                &mut scan,
                &mut |_, _| ticks += 1,
            )
            .unwrap();
            // docs and sub are folders; Windows is counted as skipped; the
            // reparse folder link is stored as an entry and not followed.
            assert_eq!(scan.folders, 2);
            assert_eq!(scan.skipped_folders, 1);
            assert_eq!(scan.files, 4); // top.txt, a.txt, b.txt, link
            assert_eq!(b.entry_count(), 4);
            assert_eq!(b.folder_count(), 3); // root + docs + sub
            let path = tmp.join("mft.cdix");
            b.write_to_path(&path).unwrap();
            let index = crate::NameIndex::open(&path).unwrap();
            let a = index.query("a.txt", 5);
            assert_eq!(a.len(), 1);
            assert_eq!(a[0].size, 22);
            assert_eq!(a[0].mtime, 2222);
            assert_eq!(index.folder_path(a[0].parent_id).unwrap(), "D:\\docs");
            assert_eq!(index.query("b.txt", 5).len(), 1);
            assert_eq!(index.query("top.txt", 5).len(), 1);
            let link = index.query("link", 5);
            assert_eq!(link.len(), 1);
            assert_eq!(link[0].attrs & 0x400, 0x400);
            assert!(index.query("behind-link.txt", 5).is_empty());
            assert!(index.query("win.txt", 5).is_empty());
            assert!(index.query("foreign.txt", 5).is_empty());
            assert!(ticks >= 1);
            let _ = std::fs::remove_dir_all(&tmp);
        }

        #[test]
        fn decodes_data_runs_with_negative_deltas() {
            // run 1: 3 clusters at LCN 100; run 2: 2 clusters at LCN 110;
            // run 3: 1 cluster at LCN 90 (negative delta -20 = 0xEC as a byte).
            let attr = [0x11u8, 3, 100, 0x11, 2, 10, 0x11, 1, 0xEC, 0x00];
            let runs = decode_runs(&attr, 0, 7).unwrap();
            assert_eq!(runs, vec![(7, 100, 3), (10, 110, 2), (12, 90, 1)]);
            assert!(decode_runs(&[0x00], 0, 0).is_err());
            assert!(decode_runs(&[0x10, 0x00], 0, 0).is_err()); // sparse run
        }
    }
}
