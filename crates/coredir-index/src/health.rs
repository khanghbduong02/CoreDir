//! Index health, disk-use report and rebuild for Phase 2A leftovers (D-097).
//!
//! `index_health` validates one `.cdix` snapshot (magic, version, bounds),
//! reads its entry counts and reports the disk space used by the snapshot
//! and its `.delta` file. It opens every file read-only and never creates,
//! truncates or rewrites a snapshot or delta. `index_dir_report` repeats this
//! for every snapshot in the index folder. `rebuild_snapshot` scans the
//! snapshot root again, writes a fresh snapshot atomically with the next
//! generation number and removes the old delta after the write succeeded.

use crate::builder::{scan_into, BuildStats, IndexBuilder, ScanOptions};
use crate::format::{BLOCK_SIZE, MAGIC, ROOT_PATH_OFF};
use crate::index::NameIndex;
use crate::live::{DELTA_HEADER_LEN, DELTA_MAGIC, DELTA_VERSION, REC_DELETE, REC_HEADER_LEN, REC_UPSERT};
use std::io::Read;
use std::path::{Path, PathBuf};

/// Health and disk use of one index snapshot.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IndexHealth {
    pub path: PathBuf,
    pub volume: String,
    pub exists: bool,
    /// True when the snapshot opened and passed the header, version and
    /// bounds checks.
    pub ok: bool,
    /// Version byte of the file (0 when the file is missing or too small).
    pub version: u32,
    pub error: Option<String>,
    pub root: String,
    pub entries: u64,
    pub folders: u64,
    pub names: u64,
    pub built_unix: u64,
    pub base_bytes: u64,
    pub delta_bytes: u64,
    pub delta_records: u64,
    pub needs_rebuild: bool,
}

impl IndexHealth {
    /// Bytes on disk of the snapshot plus its delta file.
    pub fn disk_bytes(&self) -> u64 {
        self.base_bytes.saturating_add(self.delta_bytes)
    }
}

fn volume_of(path: &Path) -> String {
    path.file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_uppercase()
}

/// Version byte of a file when it is large enough to hold a header.
fn file_version(path: &Path) -> u32 {
    let Ok(mut f) = std::fs::File::open(path) else { return 0 };
    let mut head = [0u8; 5];
    match f.read_exact(&mut head) {
        Ok(()) => head[4] as u32,
        Err(_) => 0,
    }
}

/// Read-only look at the delta file next to `path`: `(records, needs_rebuild,
/// error)`. Nothing is opened for write and no byte is changed. The rules
/// follow `LiveIndex::open`: a missing, short, bad-magic or other-generation
/// delta is ignored (it would be replaced); a complete record with a bad kind
/// or non-UTF-8 path asks for a rebuild; a torn last record is ignored.
fn delta_health(path: &Path, generation: u64) -> (u64, bool, Option<String>) {
    let delta = path.with_extension("delta");
    let Ok(mut f) = std::fs::File::open(&delta) else { return (0, false, None) };
    let mut bytes = Vec::new();
    if f.read_to_end(&mut bytes).is_err() {
        return (0, false, None);
    }
    if bytes.len() < DELTA_HEADER_LEN || bytes[0..4] != DELTA_MAGIC || bytes[4] != DELTA_VERSION {
        return (0, false, None);
    }
    let gen = u64::from_le_bytes(bytes[8..16].try_into().unwrap());
    if gen != generation {
        return (0, false, None);
    }
    let mut off = DELTA_HEADER_LEN;
    let mut records = 0u64;
    let mut corrupt = false;
    while off + REC_HEADER_LEN <= bytes.len() {
        let kind = bytes[off];
        let plen = u16::from_le_bytes([bytes[off + 2], bytes[off + 3]]) as usize;
        let rec_end = off + REC_HEADER_LEN + plen;
        if rec_end > bytes.len() {
            break; // torn last record
        }
        let ok_kind = kind == REC_UPSERT || kind == REC_DELETE;
        let ok_path = std::str::from_utf8(&bytes[off + REC_HEADER_LEN..rec_end]).is_ok();
        if !ok_kind || !ok_path {
            corrupt = true;
            break;
        }
        records += 1;
        off = rec_end;
    }
    let error = if corrupt {
        Some(format!("corrupt delta record in {}; rebuild recommended", delta.display()))
    } else {
        None
    };
    (records, corrupt, error)
}

/// Health and disk use of one snapshot. A missing file is reported with
/// `exists` false and `ok` false. Every file is opened read-only: no file is
/// created, truncated or changed.
pub fn index_health(path: &Path) -> IndexHealth {
    let mut h = IndexHealth {
        path: path.to_path_buf(),
        volume: volume_of(path),
        ..IndexHealth::default()
    };
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) => {
            h.error = Some(format!("{}: {e}", path.display()));
            return h;
        }
    };
    h.exists = true;
    h.base_bytes = meta.len();
    h.version = file_version(path);
    let delta = path.with_extension("delta");
    if let Ok(dm) = std::fs::metadata(&delta) {
        h.delta_bytes = dm.len();
    }
    match NameIndex::open(path) {
        Ok(idx) => {
            let st = idx.stats();
            h.ok = true;
            h.version = st.version as u32;
            h.root = idx.root().to_string();
            h.entries = st.entry_count;
            h.folders = st.folder_count;
            h.names = st.name_count;
            h.built_unix = idx.built_unix();
            if h.delta_bytes > 0 {
                let (records, needs_rebuild, error) = delta_health(path, st.generation);
                h.delta_records = records;
                h.needs_rebuild = needs_rebuild;
                if h.error.is_none() {
                    h.error = error;
                }
            }
        }
        Err(e) => {
            h.error = Some(e);
        }
    }
    h
}

/// Health report for every `.cdix` snapshot in `dir` (sorted by file name).
/// A missing folder gives an empty list.
pub fn index_dir_report(dir: &Path) -> Vec<IndexHealth> {
    let mut files: Vec<PathBuf> = match std::fs::read_dir(dir) {
        Ok(rd) => rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().map_or(false, |x| x.eq_ignore_ascii_case("cdix")))
            .collect(),
        Err(_) => Vec::new(),
    };
    files.sort_by(|a, b| {
        a.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase()
            .cmp(&b.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase())
    });
    files.iter().map(|p| index_health(p)).collect()
}

/// Root folder of a snapshot: the header root when the file has a valid
/// magic and root text (even when the version byte or another header field is
/// bad), else the drive letter of the file name (`D.cdix` -> `D:\`). Reads
/// only the first block of the file.
pub fn root_of_snapshot(path: &Path) -> Result<String, String> {
    if let Ok(idx) = NameIndex::open(path) {
        return Ok(idx.root().to_string());
    }
    let mut bytes = vec![0u8; BLOCK_SIZE];
    if let Ok(mut f) = std::fs::File::open(path) {
        if f.read_exact(&mut bytes).is_ok() && bytes[0..4] == MAGIC {
            let len = u16::from_le_bytes([bytes[136], bytes[137]]) as usize;
            if len > 0 && ROOT_PATH_OFF + len <= bytes.len() {
                if let Ok(root) = std::str::from_utf8(&bytes[ROOT_PATH_OFF..ROOT_PATH_OFF + len]) {
                    if root.len() >= 3 && root.as_bytes()[1] == b':' {
                        return Ok(root.replace('/', "\\"));
                    }
                }
            }
        }
    }
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    if stem.len() == 1 && stem.as_bytes()[0].is_ascii_alphabetic() {
        return Ok(format!("{}:\\", stem.to_ascii_uppercase()));
    }
    Err(format!("cannot find the root folder of {}", path.display()))
}

/// Generation number for the next snapshot written to `path`: one more than
/// the current snapshot or its delta header (whichever is larger), so an old
/// delta can never be replayed onto the new snapshot even if its file could
/// not be removed.
fn next_generation(path: &Path) -> u64 {
    let mut gen = NameIndex::open(path).ok().map(|i| i.stats().generation).unwrap_or(0);
    let delta = path.with_extension("delta");
    if let Ok(mut f) = std::fs::File::open(&delta) {
        let mut head = [0u8; DELTA_HEADER_LEN];
        if f.read_exact(&mut head).is_ok() && head[0..4] == DELTA_MAGIC && head[4] == DELTA_VERSION {
            let g = u64::from_le_bytes(head[8..16].try_into().unwrap());
            if g > gen {
                gen = g;
            }
        }
    }
    gen.saturating_add(1)
}

/// Build a new snapshot of `root_folder` with root text `root_text` at `path`
/// (next generation, atomic rename), then remove the old delta file. When the
/// write fails, the old snapshot and delta are left in place.
pub fn rebuild_from_root(
    path: &Path,
    root_folder: &Path,
    root_text: &str,
) -> Result<(BuildStats, String), String> {
    rebuild_from_root_with(path, root_folder, root_text, &ScanOptions::default())
}

/// Like `rebuild_from_root`, with a scan skip list. In an elevated shell the
/// admin MFT fast build is tried first (it reads the NTFS file table); when
/// that fails or the shell is not elevated, the full folder scan runs. The
/// generation is one more than the old snapshot/delta, and the old delta is
/// removed only after the new snapshot was written.
pub fn rebuild_from_root_with(
    path: &Path,
    root_folder: &Path,
    root_text: &str,
    options: &ScanOptions,
) -> Result<(BuildStats, String), String> {
    if !root_folder.is_dir() {
        return Err(format!("root folder {root_text} is not available"));
    }
    let generation = next_generation(path);
    if crate::mft::is_elevated() {
        let mut mb = IndexBuilder::new(root_text, 0);
        mb.set_generation(generation);
        if crate::mft::scan_mft_into(&mut mb, root_folder, options, &mut |_, _| {}).is_ok() {
            let stats = mb.write_to_path(path)?;
            let _ = std::fs::remove_file(path.with_extension("delta"));
            return Ok((stats, root_text.to_string()));
        }
    }
    let mut b = IndexBuilder::new(root_text, 0);
    b.set_generation(generation);
    scan_into(&mut b, root_folder, options, &mut |_, _| {})?;
    let stats = b.write_to_path(path)?;
    // The new snapshot has a new generation, so an old delta is ignored even
    // if this remove fails; try to clean it up for the disk-use report.
    let _ = std::fs::remove_file(path.with_extension("delta"));
    Ok((stats, root_text.to_string()))
}

/// Build a new snapshot of the snapshot root in `path`, replacing the old
/// snapshot atomically and removing its delta file. Returns the write stats
/// and the root folder that was scanned.
pub fn rebuild_snapshot(path: &Path) -> Result<(BuildStats, String), String> {
    let root = root_of_snapshot(path)?;
    let root_folder = PathBuf::from(&root);
    rebuild_from_root(path, &root_folder, &root)
}

/// Like `rebuild_snapshot`, with a scan skip list.
pub fn rebuild_snapshot_with(
    path: &Path,
    options: &ScanOptions,
) -> Result<(BuildStats, String), String> {
    let root = root_of_snapshot(path)?;
    let root_folder = PathBuf::from(&root);
    rebuild_from_root_with(path, &root_folder, &root, options)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let p = std::env::temp_dir().join(format!(
            "coredir-health-test-{}-{tag}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    /// A delta header for generation `gen` plus zero or more raw records.
    fn delta_bytes(gen: u64, records: &[u8]) -> Vec<u8> {
        let mut b = vec![0u8; DELTA_HEADER_LEN];
        b[0..4].copy_from_slice(&DELTA_MAGIC);
        b[4] = DELTA_VERSION;
        b[8..16].copy_from_slice(&gen.to_le_bytes());
        b.extend_from_slice(records);
        b
    }

    fn upsert_record(rel: &str) -> Vec<u8> {
        let mut rec = vec![0u8; REC_HEADER_LEN];
        rec[0] = REC_UPSERT;
        rec[2..4].copy_from_slice(&(rel.len() as u16).to_le_bytes());
        rec.extend_from_slice(rel.as_bytes());
        rec
    }

    fn build_tree(dir: &Path) -> (PathBuf, PathBuf, PathBuf) {
        let root = dir.join("root");
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::write(root.join("a.txt"), b"hello").unwrap();
        std::fs::write(root.join("docs").join("b.txt"), b"xy").unwrap();
        let idx_dir = dir.join("index");
        std::fs::create_dir_all(&idx_dir).unwrap();
        let path = idx_dir.join("D.cdix");
        let root_text = format!("{}\\", root.display());
        let mut b = IndexBuilder::new(&root_text, 0);
        scan_into(&mut b, &root, &ScanOptions::default(), &mut |_, _| {}).unwrap();
        b.write_to_path(&path).unwrap();
        (root, idx_dir, path)
    }

    #[test]
    fn health_reports_counts_disk_use_and_version_errors() {
        let dir = temp_dir("health");
        let (root, idx_dir, path) = build_tree(&dir);

        let h = index_health(&path);
        assert!(h.exists && h.ok, "{h:?}");
        assert_eq!(h.volume, "D");
        assert_eq!(h.version, 1);
        assert_eq!(h.entries, 2);
        assert_eq!(h.folders, 2);
        assert_eq!(h.root, format!("{}\\", root.display()));
        assert_eq!(h.base_bytes, std::fs::metadata(&path).unwrap().len());
        assert_eq!(h.delta_bytes, 0);
        assert_eq!(h.disk_bytes(), h.base_bytes);
        assert!(!h.needs_rebuild);
        assert!(h.error.is_none());

        // A wrong version byte is reported with the version and the error.
        let bad = idx_dir.join("E.cdix");
        let mut bytes = std::fs::read(&path).unwrap();
        bytes[4] = 9;
        std::fs::write(&bad, &bytes).unwrap();
        let hb = index_health(&bad);
        assert!(hb.exists && !hb.ok);
        assert_eq!(hb.version, 9);
        let err = hb.error.unwrap_or_default();
        assert!(err.contains("version"), "{err:?}");

        // Bad magic and a truncated file are reported too, never panic.
        let magic = idx_dir.join("M.cdix");
        let mut mbytes = std::fs::read(&path).unwrap();
        mbytes[0] = b'X';
        std::fs::write(&magic, &mbytes).unwrap();
        let hm = index_health(&magic);
        assert!(hm.exists && !hm.ok && hm.error.is_some());
        let trunc = idx_dir.join("T.cdix");
        std::fs::write(&trunc, &bytes[..200]).unwrap();
        let ht = index_health(&trunc);
        assert!(ht.exists && !ht.ok && ht.error.is_some());

        // The report lists the snapshots, sorted by name.
        let list = index_dir_report(&idx_dir);
        assert_eq!(list.len(), 4);
        let names: Vec<&str> = list.iter().map(|x| x.volume.as_str()).collect();
        assert_eq!(names, ["D", "E", "M", "T"]);
        assert!(list[0].ok);
        assert!(!list[1].ok && !list[2].ok && !list[3].ok);

        // A missing file.
        let missing = index_health(&idx_dir.join("Z.cdix"));
        assert!(!missing.exists && !missing.ok);
        assert!(missing.error.is_some());

        // Rebuild the bad snapshot from the root stored in its header.
        let (stats, rebuilt_root) = rebuild_snapshot(&bad).unwrap();
        assert_eq!(stats.entry_count, 2);
        assert_eq!(rebuilt_root.to_ascii_lowercase(), format!("{}\\", root.display()).to_ascii_lowercase());
        let fixed = index_health(&bad);
        assert!(fixed.ok, "{fixed:?}");
        assert_eq!(fixed.entries, 2);
        assert_eq!(fixed.version, 1);
        let name = NameIndex::open(&bad).unwrap();
        assert_eq!(name.query("b.txt", 5).len(), 1);

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn health_is_read_only_for_valid_and_corrupt_deltas() {
        let dir = temp_dir("readonly");
        let (_root, _idx_dir, path) = build_tree(&dir);
        let delta = path.with_extension("delta");

        // Valid delta with one record: counted, no rebuild, bytes unchanged.
        let good = delta_bytes(1, &upsert_record("new.txt"));
        std::fs::write(&delta, &good).unwrap();
        let h = index_health(&path);
        assert!(h.ok && !h.needs_rebuild, "{h:?}");
        assert_eq!(h.delta_records, 1);
        assert_eq!(h.delta_bytes, good.len() as u64);
        assert_eq!(std::fs::read(&delta).unwrap(), good, "health changed a valid delta");

        // Torn tail record: ignored, no rebuild, bytes unchanged (open would
        // have truncated it; health must not).
        let mut torn = good.clone();
        torn.extend_from_slice(&[REC_UPSERT, 0, 9, 0, 1, 2, 3]);
        std::fs::write(&delta, &torn).unwrap();
        let h = index_health(&path);
        assert!(h.ok && !h.needs_rebuild, "{h:?}");
        assert_eq!(h.delta_records, 1);
        assert_eq!(std::fs::read(&delta).unwrap(), torn, "health changed a torn delta");

        // Complete record with invalid UTF-8: corrupt, needs rebuild, no write.
        let mut corrupt = delta_bytes(1, &[]);
        let mut rec = vec![0u8; REC_HEADER_LEN];
        rec[0] = REC_UPSERT;
        rec[2..4].copy_from_slice(&2u16.to_le_bytes());
        rec.extend_from_slice(&[0xFF, 0xFE]);
        corrupt.extend_from_slice(&rec);
        // Add a valid record after the bad one (must not be counted).
        corrupt.extend_from_slice(&upsert_record("after.txt"));
        std::fs::write(&delta, &corrupt).unwrap();
        let h = index_health(&path);
        assert!(h.ok && h.needs_rebuild, "{h:?}");
        assert_eq!(h.delta_records, 0);
        assert!(h.error.as_deref().unwrap_or("").contains("delta"), "{:?}", h.error);
        assert_eq!(std::fs::read(&delta).unwrap(), corrupt, "health changed a corrupt delta");

        // A delta for another generation is ignored (not an error).
        let old = delta_bytes(99, &upsert_record("old.txt"));
        std::fs::write(&delta, &old).unwrap();
        let h = index_health(&path);
        assert!(h.ok && !h.needs_rebuild && h.error.is_none(), "{h:?}");
        assert_eq!(h.delta_records, 0);
        assert_eq!(std::fs::read(&delta).unwrap(), old);

        // Health of a missing snapshot does not create a file or a delta.
        let ghost = dir.join("index").join("G.cdix");
        let _ = index_health(&ghost);
        assert!(!ghost.exists() && !ghost.with_extension("delta").exists());

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rebuild_bumps_generation_and_removes_delta() {
        let dir = temp_dir("gen");
        let (_root, _idx_dir, path) = build_tree(&dir);
        let delta = path.with_extension("delta");
        std::fs::write(&delta, delta_bytes(1, &upsert_record("x.txt"))).unwrap();
        let h = index_health(&path);
        assert_eq!(h.delta_records, 1);
        let old_gen = NameIndex::open(&path).unwrap().stats().generation;
        let (stats, _) = rebuild_snapshot(&path).unwrap();
        assert_eq!(stats.entry_count, 2);
        assert_eq!(NameIndex::open(&path).unwrap().stats().generation, old_gen + 1);
        assert!(!delta.exists(), "old delta was not removed after a good rebuild");
        let h2 = index_health(&path);
        assert!(h2.ok && !h2.needs_rebuild);
        assert_eq!(h2.delta_records, 0);
        assert_eq!(h2.delta_bytes, 0);

        // A delta left over from before the rebuild (same old generation)
        // cannot be replayed onto the new snapshot.
        let replay = delta_bytes(old_gen, &upsert_record("stale.txt"));
        std::fs::write(&delta, &replay).unwrap();
        let live = crate::live::LiveIndex::open(&path).unwrap();
        assert_eq!(live.stats().delta_records, 0);
        assert_eq!(live.query("stale.txt", 5).len(), 0);

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rebuild_without_a_valid_root_fails_cleanly() {
        let dir = temp_dir("noroot");
        let bad = dir.join("not-a-volume.cdix");
        std::fs::write(&bad, b"garbage").unwrap();
        assert!(rebuild_snapshot(&bad).is_err());
        // A drive letter file name resolves to that drive; a missing drive fails.
        let q = dir.join("Q.cdix");
        if !Path::new("Q:\\").is_dir() {
            let err = rebuild_snapshot(&q).unwrap_err();
            assert!(err.contains("not available"), "{err}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
