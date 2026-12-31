//! Name index builder: in-memory collection, sorted-on-disk layout, and the
//! no-admin folder scan.

use crate::dirread::read_dir_entries;
use crate::format::*;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Folders skipped by default in a full scan (case-insensitive): system
/// folders and common cache/build folders (D-098). The user can add names or
/// turn default names off (`Settings::index_skips`, `index_skip_off`).
pub const DEFAULT_SKIP_DIRS: [&str; 16] = [
    "Windows",
    "AppData",
    "System Volume Information",
    "$Recycle.Bin",
    "node_modules",
    ".git",
    "target",
    "build",
    "dist",
    "__pycache__",
    ".cache",
    ".venv",
    "venv",
    "Cache",
    "GPUCache",
    "Code Cache",
];

#[derive(Clone, Debug)]
pub struct ScanOptions {
    /// Folder names to skip (matched case-insensitively at any depth).
    pub skip_dirs: Vec<String>,
}

impl ScanOptions {
    /// The default skip list: system folders and common cache/build folders.
    pub fn default_skips() -> Self {
        Self {
            skip_dirs: DEFAULT_SKIP_DIRS.iter().map(|s| s.to_string()).collect(),
        }
    }
    /// No folders skipped.
    pub fn none() -> Self {
        Self { skip_dirs: Vec::new() }
    }
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self::default_skips()
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ScanStats {
    pub files: u64,
    pub folders: u64,
    pub skipped_folders: u64,
    pub errors: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct BuildStats {
    pub entry_count: u64,
    pub name_count: u64,
    pub folder_count: u64,
    pub bytes: u64,
}

/// One directory entry handed to the shared scan policy.
pub(crate) struct ScanChild<'a> {
    pub name: &'a str,
    /// True for a real folder (attributes on a full scan, MFT record flag on
    /// the MFT build).
    pub is_dir: bool,
    pub attrs: u32,
    pub size: u64,
    pub mtime: u64,
}

/// Result of applying the scan policy to one directory entry.
pub(crate) enum ScannedChild {
    /// A real folder was added; walk into it with this folder id.
    Folder(u32),
    /// A file (or a reparse folder) was added as an entry.
    File,
    /// A folder in the skip list: counted, not added.
    Skipped,
}

struct FolderIn {
    parent: u32,
    name: String,
}

struct EntryIn {
    name: String,
    parent: u32,
    size: u64,
    mtime: u64,
    attrs: u32,
}

#[derive(Clone, Copy)]
struct EntryRec {
    name_id: u32,
    parent_id: u32,
    size: u64,
    mtime: u64,
    attrs: u32,
}

/// Collects folders and entries and writes one immutable `.cdix` snapshot.
pub struct IndexBuilder {
    root: String,
    volume_serial: u64,
    generation: u64,
    built_unix: u64,
    folders: Vec<FolderIn>,
    entries: Vec<EntryIn>,
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl IndexBuilder {
    /// New builder with folder 0 = the volume root. `root` gets a trailing
    /// backslash if it has none.
    pub fn new(root: &str, volume_serial: u64) -> Self {
        let mut root = root.to_string();
        if !root.is_empty() && !root.ends_with('\\') {
            root.push('\\');
        }
        Self {
            root,
            volume_serial,
            generation: 1,
            built_unix: unix_now(),
            folders: vec![FolderIn { parent: 0, name: String::new() }],
            entries: Vec::new(),
        }
    }

    pub fn set_generation(&mut self, generation: u64) {
        self.generation = generation;
    }

    /// Add a folder and return its folder id. Folder 0 is the root.
    pub fn add_folder(&mut self, parent: u32, name: &str) -> u32 {
        let id = self.folders.len() as u32;
        self.folders.push(FolderIn { parent, name: name.to_string() });
        id
    }

    pub fn add_entry(&mut self, name: &str, parent: u32, size: u64, mtime: u64, attrs: u32) {
        self.entries.push(EntryIn {
            name: name.to_string(),
            parent,
            size,
            mtime,
            attrs,
        });
    }

    pub fn entry_count(&self) -> usize {
        self.entries.len()
    }

    pub fn folder_count(&self) -> usize {
        self.folders.len()
    }

    /// Add one child found by a scan (full scan or MFT build) and apply the
    /// shared scan policy: skip-list folders are counted and not added;
    /// reparse folders are stored as entries and not followed; real folders
    /// are added and return their new folder id; files are added as entries.
    pub(crate) fn add_scanned_child(
        &mut self,
        parent: u32,
        child: &ScanChild<'_>,
        options: &ScanOptions,
        stats: &mut ScanStats,
    ) -> ScannedChild {
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        let is_reparse = child.attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0;
        if child.is_dir && !is_reparse {
            if options.skip_dirs.iter().any(|s| s.eq_ignore_ascii_case(child.name)) {
                stats.skipped_folders += 1;
                return ScannedChild::Skipped;
            }
            let id = self.add_folder(parent, child.name);
            stats.folders += 1;
            return ScannedChild::Folder(id);
        }
        self.add_entry(child.name, parent, child.size, child.mtime, child.attrs);
        stats.files += 1;
        ScannedChild::File
    }

    /// Write the snapshot to a temp file next to `path`, then rename it into
    /// place. The index is a cache (no fsync): a lost file is rebuilt.
    pub fn write_to_path(&self, path: &Path) -> Result<BuildStats, String> {
        let entry_count = self.entries.len();
        let folder_count = self.folders.len();
        if entry_count > u32::MAX as usize {
            return Err("too many entries for index format v1 (max 2^32 - 1)".into());
        }
        if folder_count > u32::MAX as usize {
            return Err("too many folders for index format v1 (max 2^32 - 1)".into());
        }
        if self.root.len() > MAX_ROOT_LEN {
            return Err(format!("root path too long ({} bytes, max {MAX_ROOT_LEN})", self.root.len()));
        }

        // 1. Unique names from entries and folders, sorted by (folded, raw).
        let mut all: Vec<(Vec<u8>, &str)> = Vec::with_capacity(entry_count + folder_count);
        for e in &self.entries {
            all.push((folded_name(&e.name), e.name.as_str()));
        }
        for f in &self.folders {
            all.push((folded_name(&f.name), f.name.as_str()));
        }
        all.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.as_bytes().cmp(b.1.as_bytes())));
        all.dedup_by(|a, b| a.1 == b.1);
        let name_count = all.len();
        if name_count > u32::MAX as usize {
            return Err("too many unique names for index format v1 (max 2^32 - 1)".into());
        }
        let names: Vec<&str> = all.iter().map(|(_, s)| *s).collect();
        let map: HashMap<&str, u32> = names
            .iter()
            .enumerate()
            .map(|(i, &n)| (n, i as u32))
            .collect();

        // 2. Folder records (parent folder id, name id).
        let mut folder_recs: Vec<(u32, u32)> = Vec::with_capacity(folder_count);
        for f in &self.folders {
            if f.parent as usize >= folder_count {
                return Err(format!("folder parent {} out of range", f.parent));
            }
            let name_id = *map
                .get(f.name.as_str())
                .ok_or_else(|| "internal error: folder name missing from dictionary".to_string())?;
            folder_recs.push((f.parent, name_id));
        }

        // 3. Entry records sorted by (name id, parent, size, time, attrs).
        let mut entry_recs: Vec<EntryRec> = Vec::with_capacity(entry_count);
        for e in &self.entries {
            if e.parent as usize >= folder_count {
                return Err(format!("entry parent {} out of range", e.parent));
            }
            let name_id = *map
                .get(e.name.as_str())
                .ok_or_else(|| "internal error: entry name missing from dictionary".to_string())?;
            entry_recs.push(EntryRec {
                name_id,
                parent_id: e.parent,
                size: e.size,
                mtime: e.mtime,
                attrs: e.attrs,
            });
        }
        entry_recs.sort_unstable_by_key(|e| (e.name_id, e.parent_id, e.size, e.mtime, e.attrs));

        // 4. Per-name entry ranges.
        let mut starts = vec![0u32; name_count];
        let mut counts = vec![0u32; name_count];
        let mut i = 0usize;
        while i < entry_recs.len() {
            let nid = entry_recs[i].name_id as usize;
            let s = i;
            while i < entry_recs.len() && entry_recs[i].name_id as usize == nid {
                i += 1;
            }
            starts[nid] = s as u32;
            counts[nid] = (i - s) as u32;
        }

        // 5. Name records + name blob.
        let mut blob: Vec<u8> = Vec::new();
        let mut recs: Vec<(u32, u16, u32, u32)> = Vec::with_capacity(name_count);
        for (idx, &name) in names.iter().enumerate() {
            let off = blob.len();
            if off > u32::MAX as usize {
                return Err("name blob exceeds 4 GiB (index format v1 limit)".into());
            }
            if name.len() > u16::MAX as usize {
                return Err(format!("name too long ({} UTF-8 bytes)", name.len()));
            }
            blob.extend_from_slice(name.as_bytes());
            recs.push((off as u32, name.len() as u16, starts[idx], counts[idx]));
        }

        // 6. Trigram index: for each distinct 3-byte window of a folded
        // name, the sorted list of name ids that contain it.
        let name_rec_blocks = (name_count as u64 * NAME_REC_SIZE as u64)
            .div_ceil(BLOCK_SIZE as u64) as u32;
        let mut tri_map: HashMap<u32, Vec<u32>> = HashMap::new();
        for (idx, (folded, _)) in all.iter().enumerate() {
            if folded.len() < 3 {
                continue;
            }
            let mut keys: Vec<u32> = Vec::with_capacity(folded.len() - 2);
            for w in folded.windows(3) {
                keys.push(trigram_key(w[0], w[1], w[2]));
            }
            keys.sort_unstable();
            keys.dedup();
            for k in keys {
                tri_map.entry(k).or_default().push(idx as u32);
            }
        }
        let mut tri_pairs: Vec<(u32, Vec<u32>)> = tri_map.into_iter().collect();
        tri_pairs.sort_unstable_by_key(|(k, _)| *k);
        let trigram_count = tri_pairs.len();
        let mut postings: Vec<u8> = Vec::new();
        let mut tri_recs: Vec<(u32, u32, u32)> = Vec::with_capacity(trigram_count);
        for (key, list) in &tri_pairs {
            let off = postings.len();
            if off > u32::MAX as usize {
                return Err("trigram postings exceed 4 GiB (index format v1 limit)".into());
            }
            let mut prev = 0u32;
            for &b in list {
                let delta = b.saturating_sub(prev);
                push_varint(delta, &mut postings);
                prev = b;
            }
            tri_recs.push((*key, off as u32, list.len() as u32));
        }
        if postings.len() as u64 > u32::MAX as u64 {
            return Err("trigram postings exceed 4 GiB (index format v1 limit)".into());
        }

        // 7. Block directory: the first 16 folded name bytes of each 4 KB
        // name-record block (zero-padded). Loaded at open; lets a lower bound
        // start two blocks before the answer instead of binary-searching all
        // names through random pages.
        let mut dir_keys: Vec<[u8; DIR_KEY_LEN]> = Vec::with_capacity(name_rec_blocks as usize);
        for b in 0..name_rec_blocks as usize {
            let idx = (b * NAMES_PER_BLOCK).min(all.len().saturating_sub(1));
            let folded = &all[idx].0;
            let mut key = [0u8; DIR_KEY_LEN];
            let n = folded.len().min(DIR_KEY_LEN);
            key[..n].copy_from_slice(&folded[..n]);
            dir_keys.push(key);
        }
        let dir_bytes = dir_keys.len() as u64 * DIR_KEY_LEN as u64;

        // 8. Section offsets (all 4 KB aligned).
        let names_off = BLOCK_SIZE as u64;
        let name_rec_bytes = name_count as u64 * NAME_REC_SIZE as u64;
        let name_blob_off = align_block(names_off + name_rec_bytes);
        let folders_off = align_block(name_blob_off + blob.len() as u64);
        let entries_off = align_block(folders_off + folder_count as u64 * FOLDER_SIZE as u64);
        let trigram_off = align_block(entries_off + entry_count as u64 * ENTRY_SIZE as u64);
        let postings_off =
            align_block(trigram_off + trigram_count as u64 * TRIGRAM_REC_SIZE as u64);
        let postings_bytes = postings.len() as u64;
        let dir_off = align_block(postings_off + postings_bytes);
        let total = align_block(dir_off + dir_bytes);
        let flags = if trigram_count > 0 { FLAG_TRIGRAMS } else { 0 };

        let header = Header {
            version: FORMAT_VERSION,
            flags,
            volume_serial: self.volume_serial,
            generation: self.generation,
            built_unix: self.built_unix,
            entry_count: entry_count as u64,
            name_count: name_count as u64,
            folder_count: folder_count as u64,
            names_off,
            name_blob_off,
            folders_off,
            entries_off,
            trigram_off,
            postings_off,
            postings_bytes,
            trigram_count: trigram_count as u64,
            dir_off,
            dir_bytes,
            name_rec_blocks,
            root_len: self.root.len() as u16,
        };
        let header_bytes = header.encode(self.root.as_bytes())?;

        // 9. Write to a temp file, then rename in one step.
        let parent = path.parent().unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
        let tmp = tmp_path(path);
        let write_result = write_file(
            &tmp,
            &header_bytes,
            &recs,
            &blob,
            &folder_recs,
            &entry_recs,
            &tri_recs,
            &postings,
            &dir_keys,
            &[
                names_off,
                name_blob_off,
                folders_off,
                entries_off,
                trigram_off,
                postings_off,
                dir_off,
                total,
            ],
        );
        if let Err(e) = write_result {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        // Replace the old snapshot in one rename step. The old file stays
        // readable through open mappings; new opens see the new snapshot.
        fs::rename(&tmp, path).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("rename {} -> {}: {e}", tmp.display(), path.display())
        })?;
        Ok(BuildStats {
            entry_count: entry_count as u64,
            name_count: name_count as u64,
            folder_count: folder_count as u64,
            bytes: total,
        })
    }
}

fn tmp_path(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_os_string();
    s.push(format!(".tmp-{}", std::process::id()));
    PathBuf::from(s)
}

#[allow(clippy::too_many_arguments)]
fn push_varint(mut v: u32, out: &mut Vec<u8>) {
    loop {
        let byte = (v & 0x7F) as u8;
        v >>= 7;
        if v == 0 {
            out.push(byte);
            break;
        }
        out.push(byte | 0x80);
    }
}

#[allow(clippy::too_many_arguments)]
fn write_file(
    path: &Path,
    header: &[u8; BLOCK_SIZE],
    recs: &[(u32, u16, u32, u32)],
    blob: &[u8],
    folders: &[(u32, u32)],
    entries: &[EntryRec],
    trigrams: &[(u32, u32, u32)],
    postings: &[u8],
    dir_keys: &[[u8; DIR_KEY_LEN]],
    offsets: &[u64; 8],
) -> Result<(), String> {
    let [
        names_off,
        name_blob_off,
        folders_off,
        entries_off,
        trigram_off,
        postings_off,
        dir_off,
        total,
    ] = *offsets;
    let file = File::create(path).map_err(|e| format!("create {}: {e}", path.display()))?;
    let mut w = BufWriter::with_capacity(1 << 20, file);
    let mut pos: u64 = 0;
    let put = |w: &mut BufWriter<File>, pos: &mut u64, bytes: &[u8]| -> Result<(), String> {
        w.write_all(bytes).map_err(|e| format!("write {}: {e}", path.display()))?;
        *pos += bytes.len() as u64;
        Ok(())
    };
    let pad = |w: &mut BufWriter<File>, pos: &mut u64, target: u64| -> Result<(), String> {
        if *pos > target {
            return Err(format!("internal layout error: pos {pos} past {target}"));
        }
        let zeros = [0u8; 4096];
        while *pos < target {
            let n = ((target - *pos) as usize).min(zeros.len());
            w.write_all(&zeros[..n]).map_err(|e| format!("write {}: {e}", path.display()))?;
            *pos += n as u64;
        }
        Ok(())
    };

    put(&mut w, &mut pos, header)?;
    debug_assert_eq!(pos, names_off);
    for &(off, len, start, count) in recs {
        put(&mut w, &mut pos, &off.to_le_bytes())?;
        put(&mut w, &mut pos, &0u16.to_le_bytes())?;
        put(&mut w, &mut pos, &len.to_le_bytes())?;
        put(&mut w, &mut pos, &start.to_le_bytes())?;
        put(&mut w, &mut pos, &count.to_le_bytes())?;
    }
    pad(&mut w, &mut pos, name_blob_off)?;
    put(&mut w, &mut pos, blob)?;
    pad(&mut w, &mut pos, folders_off)?;
    for &(parent, name_id) in folders {
        put(&mut w, &mut pos, &parent.to_le_bytes())?;
        put(&mut w, &mut pos, &name_id.to_le_bytes())?;
    }
    pad(&mut w, &mut pos, entries_off)?;
    for e in entries {
        put(&mut w, &mut pos, &e.name_id.to_le_bytes())?;
        put(&mut w, &mut pos, &e.parent_id.to_le_bytes())?;
        put(&mut w, &mut pos, &e.size.to_le_bytes())?;
        put(&mut w, &mut pos, &e.mtime.to_le_bytes())?;
        put(&mut w, &mut pos, &e.attrs.to_le_bytes())?;
        put(&mut w, &mut pos, &0u32.to_le_bytes())?;
    }
    pad(&mut w, &mut pos, trigram_off)?;
    for &(key, off, count) in trigrams {
        put(&mut w, &mut pos, &key.to_le_bytes())?;
        put(&mut w, &mut pos, &off.to_le_bytes())?;
        put(&mut w, &mut pos, &count.to_le_bytes())?;
        put(&mut w, &mut pos, &0u32.to_le_bytes())?;
    }
    pad(&mut w, &mut pos, postings_off)?;
    put(&mut w, &mut pos, postings)?;
    pad(&mut w, &mut pos, dir_off)?;
    for key in dir_keys {
        put(&mut w, &mut pos, key)?;
    }
    pad(&mut w, &mut pos, total)?;
    w.flush().map_err(|e| format!("flush {}: {e}", path.display()))?;
    Ok(())
}

/// Walk `root` and add every file and folder to `builder` (folder 0 = root).
/// Uses one `FindFirstFileExW` / `FindNextFileW` pass per folder on Windows
/// (no per-entry open; see `dirread.rs`); needs no admin rights. Reparse
/// points are stored as entries, not followed. Errors on one folder are
/// counted and skipped; a missing root is an error.
pub fn scan_into(
    builder: &mut IndexBuilder,
    root: &Path,
    options: &ScanOptions,
    progress: &mut dyn FnMut(u64, &Path),
) -> Result<ScanStats, String> {
    const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
    if builder.folders.is_empty() {
        return Err("builder has no root folder".into());
    }
    let meta = fs::metadata(root).map_err(|e| format!("scan {}: {e}", root.display()))?;
    if !meta.is_dir() {
        return Err(format!("scan {}: not a folder", root.display()));
    }
    let mut stats = ScanStats::default();
    let mut stack: Vec<(PathBuf, u32)> = vec![(root.to_path_buf(), 0)];
    let mut entries = Vec::new();
    let mut seen: u64 = 0;
    let mut last_progress: u64 = 0;
    while let Some((dir, folder_id)) = stack.pop() {
        if read_dir_entries(&dir, &mut entries).is_err() {
            stats.errors += 1;
            continue;
        }
        for ent in entries.drain(..) {
            let child = ScanChild {
                name: &ent.name,
                is_dir: ent.attrs & FILE_ATTRIBUTE_DIRECTORY != 0,
                attrs: ent.attrs,
                size: ent.size,
                mtime: ent.mtime,
            };
            match builder.add_scanned_child(folder_id, &child, options, &mut stats) {
                ScannedChild::Folder(child) => stack.push((dir.join(&ent.name), child)),
                ScannedChild::File => {
                    seen += 1;
                    if seen % 10_000 == 0 {
                        last_progress = seen;
                        progress(seen, &dir.join(&ent.name));
                    }
                }
                ScannedChild::Skipped => {}
            }
        }
    }
    if seen != last_progress {
        progress(seen, root);
    }
    Ok(stats)
}
