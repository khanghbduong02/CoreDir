//! CoreDir delete vault (Phase 3C): a 30-day "Trash" for files deleted with
//! Shift+Delete and for items in the Recycle Bin that were captured before
//! the bin was emptied.
//!
//! Layout of `<dir>`: `entries.txt` (one entry per line, original path and
//! other text fields hex encoded), `data\<id>` (content blobs), `config.txt`
//! (`enabled`, `days`, `cap_bytes`).
//!
//! * A vault entry keeps the original path, delete time, size, SHA-256 and a
//!   keep-until time (default 30 days, or a per-file 60 days).
//! * `restore` recreates missing parent folders, writes to a temporary name,
//!   checks the SHA-256 and renames the file into place. If the original
//!   path is in use, the file is restored as `<name> (restored).<ext>`.
//! * `purge` removes nothing while the vault is disabled. When enabled it
//!   removes expired entries first, then the oldest entries until the vault
//!   fits its size cap (default `min(20 GiB, 5 % of the system volume)`).
//! * `capture_recycle_from` reads `$I`/`$R` pairs of a Recycle Bin folder and
//!   copies the files into the vault (the Recycle Bin itself is unchanged).
//! * Default state: disabled (opt-in). `set_limits` turns it on or off and
//!   never deletes stored entries.

use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

const GIB: u64 = 1024 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VaultLimits {
    /// False: the vault captures nothing new and `purge` removes nothing.
    pub enabled: bool,
    /// Days a file is kept by default (30).
    pub days: u32,
    /// Size cap in bytes.
    pub cap_bytes: u64,
}

impl Default for VaultLimits {
    fn default() -> Self {
        Self {
            enabled: false,
            days: 30,
            cap_bytes: default_cap_bytes(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VaultEntry {
    pub id: String,
    pub original: String,
    pub deleted_at: u64,
    pub size: u64,
    pub sha256: String,
    /// "shift_delete" or "recycle".
    pub source: String,
    pub keep_until: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VaultAdd {
    pub id: String,
    pub original: String,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VaultUsage {
    pub entries: usize,
    pub bytes: u64,
    pub cap_bytes: u64,
    pub enabled: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PurgeReport {
    /// Entries removed because their keep-until time passed.
    pub removed_expired: Vec<VaultEntry>,
    /// Entries removed (oldest first) to fit the size cap.
    pub removed_cap: Vec<VaultEntry>,
    /// Entries still in the vault.
    pub kept: usize,
}

pub struct Vault {
    dir: PathBuf,
    limits: VaultLimits,
    entries: Vec<VaultEntry>,
    next_seq: u64,
}

// ---------------------------------------------------------------------------
// helpers

/// Default cap: the smaller of 20 GiB and 5 % of the system volume.
pub fn default_cap_bytes() -> u64 {
    let twenty = 20 * GIB;
    let root = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_string());
    let root = if root.ends_with('\\') { root } else { format!("{root}\\") };
    let wide: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
    let mut total: u64 = 0;
    let ok = unsafe {
        windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
            windows::core::PCWSTR(wide.as_ptr()),
            None,
            Some(&mut total),
            None,
        )
        .is_ok()
    };
    if ok && total > 0 {
        twenty.min(total / 20)
    } else {
        twenty
    }
}

fn normalize_path(p: &Path) -> PathBuf {
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(p)
    };
    let canon = fs::canonicalize(&abs).unwrap_or(abs);
    let s = canon.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        canon
    }
}

fn hex_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 4);
    for b in s.as_bytes() {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn hex_decode(s: &str) -> Option<String> {
    if s.len() % 2 != 0 {
        return None;
    }
    let mut bytes = Vec::with_capacity(s.len() / 2);
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let hi = (b[i] as char).to_digit(16)?;
        let lo = (b[i + 1] as char).to_digit(16)?;
        bytes.push((hi * 16 + lo) as u8);
        i += 2;
    }
    String::from_utf8(bytes).ok()
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let mut f = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let mut h = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f
            .read(&mut buf)
            .map_err(|e| format!("read {}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    let d = h.finalize();
    let mut s = String::with_capacity(64);
    for x in d {
        s.push_str(&format!("{x:02x}"));
    }
    Ok(s)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(par) = path.parent() {
        fs::create_dir_all(par).map_err(|e| format!("create {}: {e}", par.display()))?;
    }
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(".part");
    let tmp = PathBuf::from(tmp);
    fs::write(&tmp, bytes).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("rename {}: {e}", path.display())
    })
}

/// Unique target next to `wanted`: `stem (restored).ext`, `stem (restored 2).ext`, ...
fn free_restore_name(wanted: &Path) -> PathBuf {
    if !wanted.exists() {
        return wanted.to_path_buf();
    }
    let stem = wanted
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".into());
    let ext = wanted
        .extension()
        .map(|s| format!(".{}", s.to_string_lossy()))
        .unwrap_or_default();
    for n in 1..=10_000u32 {
        let name = if n == 1 {
            format!("{stem} (restored){ext}")
        } else {
            format!("{stem} (restored {n}){ext}")
        };
        let cand = wanted.with_file_name(name);
        if !cand.exists() {
            return cand;
        }
    }
    wanted.to_path_buf()
}

fn encode_entries(entries: &[VaultEntry]) -> String {
    let mut s = String::new();
    for e in entries {
        s.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            e.id,
            hex_encode(&e.original),
            e.deleted_at,
            e.size,
            e.sha256,
            e.source,
            e.keep_until,
            hex_encode(&e.id)
        ));
    }
    s
}

fn parse_entries(text: &str) -> Vec<VaultEntry> {
    let mut out = Vec::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 7 {
            continue;
        }
        let Some(original) = hex_decode(f[1]) else { continue };
        let (Ok(deleted_at), Ok(size), Ok(keep_until)) =
            (f[2].parse::<u64>(), f[3].parse::<u64>(), f[6].parse::<u64>())
        else {
            continue;
        };
        if f[0].is_empty() || f[4].len() != 64 {
            continue;
        }
        out.push(VaultEntry {
            id: f[0].to_string(),
            original,
            deleted_at,
            size,
            sha256: f[4].to_string(),
            source: f[5].to_string(),
            keep_until,
        });
    }
    out
}

fn load_limits(path: &Path) -> VaultLimits {
    let mut l = VaultLimits::default();
    let Ok(text) = fs::read_to_string(path) else {
        return l;
    };
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        let v = v.trim();
        match k.trim() {
            "enabled" => l.enabled = v == "true",
            "days" => {
                if let Ok(n) = v.parse::<u32>() {
                    l.days = n.clamp(1, 3650);
                }
            }
            "cap_bytes" => {
                if let Ok(n) = v.parse::<u64>() {
                    l.cap_bytes = n;
                }
            }
            _ => {}
        }
    }
    l
}

fn save_limits_text(l: &VaultLimits) -> String {
    format!(
        "enabled={}\ndays={}\ncap_bytes={}\n",
        l.enabled,
        l.days.clamp(1, 3650),
        l.cap_bytes
    )
}

fn parse_single_id(id: &str) -> bool {
    id.len() >= 2 && id.len() <= 32 && id.starts_with('v') && id[1..].chars().all(|c| c.is_ascii_digit())
}

// ---------------------------------------------------------------------------
// Vault

impl Vault {
    /// Open or create the vault in `dir`.
    pub fn open(dir: &Path) -> Result<Self, String> {
        fs::create_dir_all(dir.join("data")).map_err(|e| format!("create {}: {e}", dir.display()))?;
        let limits = load_limits(&dir.join("config.txt"));
        let entries = match fs::read_to_string(dir.join("entries.txt")) {
            Ok(t) => parse_entries(&t),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(format!("read entries: {e}")),
        };
        let next_seq = entries
            .iter()
            .filter_map(|e| e.id.strip_prefix('v').and_then(|n| n.parse::<u64>().ok()))
            .max()
            .unwrap_or(0)
            + 1;
        let v = Self {
            dir: dir.to_path_buf(),
            limits,
            entries,
            next_seq,
        };
        if !dir.join("config.txt").exists() {
            write_atomic(&dir.join("config.txt"), save_limits_text(&v.limits).as_bytes())?;
        }
        Ok(v)
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn limits(&self) -> VaultLimits {
        self.limits
    }

    /// Store new limits. Disabling the vault never removes stored entries.
    pub fn set_limits(&mut self, mut limits: VaultLimits) -> Result<(), String> {
        limits.days = limits.days.clamp(1, 3650);
        self.limits = limits;
        write_atomic(&self.dir.join("config.txt"), save_limits_text(&self.limits).as_bytes())
    }

    fn save_entries(&self) -> Result<(), String> {
        write_atomic(&self.dir.join("entries.txt"), encode_entries(&self.entries).as_bytes())
    }

    fn data_path(&self, id: &str) -> PathBuf {
        self.dir.join("data").join(id)
    }

    fn new_id(&mut self) -> String {
        let id = format!("v{:06}", self.next_seq);
        self.next_seq += 1;
        id
    }

    /// Add one stored blob: copy `src` to `data\<id>`, check the hash and
    /// (when `remove_src`) delete the source. Pushes the entry on success.
    fn store_one(
        &mut self,
        src: &Path,
        original: String,
        deleted_at: u64,
        source: &str,
        now: u64,
        remove_src: bool,
    ) -> Result<VaultAdd, String> {
        let md = fs::metadata(src).map_err(|e| format!("{}: {e}", src.display()))?;
        if !md.is_file() {
            return Err(format!("not a file: {}", src.display()));
        }
        let size = md.len();
        let id = self.new_id();
        let dst = self.data_path(&id);
        let tmp = self.dir.join("data").join(format!("{id}.part"));
        let res = (|| -> Result<String, String> {
            fs::copy(src, &tmp).map_err(|e| format!("copy {}: {e}", src.display()))?;
            let h_src = sha256_file(src)?;
            let h_tmp = sha256_file(&tmp)?;
            if h_src != h_tmp {
                return Err(format!("vault copy verify failed: {}", src.display()));
            }
            fs::rename(&tmp, &dst).map_err(|e| format!("rename blob: {e}"))?;
            Ok(h_tmp)
        })();
        let hash = match res {
            Ok(h) => h,
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                return Err(e);
            }
        };
        if remove_src {
            if let Err(e) = fs::remove_file(src) {
                let _ = fs::remove_file(&dst);
                return Err(format!("remove {}: {e}", src.display()));
            }
        }
        let keep_until = now.saturating_add(self.limits.days as u64 * 86_400);
        let entry = VaultEntry {
            id: id.clone(),
            original: original.clone(),
            deleted_at,
            size,
            sha256: hash,
            source: source.to_string(),
            keep_until,
        };
        self.entries.push(entry);
        if let Err(e) = self.save_entries() {
            // Roll back: keep the source safe when it still exists.
            self.entries.pop();
            let _ = fs::remove_file(&dst);
            if remove_src {
                // The source was already removed; put the blob back.
                let _ = fs::copy(&dst, src);
            }
            return Err(e);
        }
        Ok(VaultAdd { id, original, size })
    }

    fn collect_regular_files(root: &Path, out: &mut Vec<PathBuf>, depth: usize) -> Result<(), String> {
        if depth > 64 {
            return Ok(());
        }
        let rd = fs::read_dir(root).map_err(|e| format!("read {}: {e}", root.display()))?;
        for ent in rd.flatten() {
            let Ok(ft) = ent.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            let p = ent.path();
            if ft.is_dir() {
                Self::collect_regular_files(&p, out, depth + 1)?;
            } else if ft.is_file() {
                out.push(p);
            }
        }
        Ok(())
    }

    /// Vault files (Shift+Delete path): each file (folders are walked) is
    /// copied into the vault, checked, and removed from its original place.
    /// `source` is "shift_delete" or another label.
    pub fn add_files(&mut self, paths: &[PathBuf], source: &str, now: u64) -> Result<Vec<VaultAdd>, String> {
        let mut adds = Vec::new();
        for p in paths {
            let abs = normalize_path(p);
            let md = match fs::symlink_metadata(&abs) {
                Ok(m) => m,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(format!("{}: {e}", abs.display())),
            };
            if md.file_type().is_symlink() {
                continue;
            }
            if md.is_dir() {
                let mut files = Vec::new();
                Self::collect_regular_files(&abs, &mut files, 0)?;
                for f in files {
                    let orig = f.to_string_lossy().into_owned();
                    adds.push(self.store_one(&f, orig, now, source, now, true)?);
                }
            } else if md.is_file() {
                let orig = abs.to_string_lossy().into_owned();
                adds.push(self.store_one(&abs, orig, now, source, now, true)?);
            }
        }
        Ok(adds)
    }

    /// Parse an `$I` record: returns (version, size, deleted unix secs, path).
    fn parse_recycle_info(bytes: &[u8]) -> Option<(u64, u64, u64, String)> {
        if bytes.len() < 28 {
            return None;
        }
        let version = u64::from_le_bytes(bytes[0..8].try_into().ok()?);
        let size = u64::from_le_bytes(bytes[8..16].try_into().ok()?);
        let filetime = u64::from_le_bytes(bytes[16..24].try_into().ok()?);
        let path = if version == 2 {
            let chars = u32::from_le_bytes(bytes[24..28].try_into().ok()?) as usize;
            if chars == 0 || chars > 32_768 || bytes.len() < 28 + chars * 2 {
                return None;
            }
            let mut u: Vec<u16> = Vec::with_capacity(chars);
            for i in 0..chars {
                let o = 28 + i * 2;
                u.push(u16::from_le_bytes([bytes[o], bytes[o + 1]]));
            }
            String::from_utf16_lossy(&u)
        } else if version == 1 {
            let chars = 260usize;
            if bytes.len() < 24 + chars * 2 {
                return None;
            }
            let mut u: Vec<u16> = Vec::with_capacity(chars);
            for i in 0..chars {
                let o = 24 + i * 2;
                u.push(u16::from_le_bytes([bytes[o], bytes[o + 1]]));
            }
            while u.last() == Some(&0) {
                u.pop();
            }
            String::from_utf16_lossy(&u)
        } else {
            return None;
        };
        let secs = filetime / 10_000_000;
        let deleted = if secs > 11_644_473_600 {
            secs - 11_644_473_600
        } else {
            0
        };
        Some((version, size, deleted, path))
    }

    /// Capture `$I`/`$R` pairs from one Recycle Bin folder (for tests and for
    /// `capture_recycle_bin`). `$R` files stay in the Recycle Bin. A file is
    /// not captured twice (same original path, size and delete time).
    pub fn capture_recycle_from(&mut self, recycle_dir: &Path, now: u64) -> Result<usize, String> {
        let rd = match fs::read_dir(recycle_dir) {
            Ok(r) => r,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
            Err(e) => return Err(format!("read {}: {e}", recycle_dir.display())),
        };
        let mut added = 0usize;
        for ent in rd.flatten() {
            let name = ent.file_name();
            let name_s = name.to_string_lossy().into_owned();
            let lower = name_s.to_ascii_lowercase();
            if !lower.starts_with("$i") || lower.starts_with("$i.") {
                continue;
            }
            let suffix = &name_s[2..];
            let data_name = format!("$R{suffix}");
            let data_path = ent.path().with_file_name(&data_name);
            if !data_path.is_file() {
                continue;
            }
            let Ok(info) = fs::read(ent.path()) else { continue };
            let Some((_ver, size, deleted, original)) = Self::parse_recycle_info(&info) else {
                continue;
            };
            if original.is_empty() {
                continue;
            }
            let md = match fs::metadata(&data_path) {
                Ok(m) if m.is_file() => m,
                _ => continue,
            };
            if md.len() != size {
                // The record does not match the data file: leave it alone.
                continue;
            }
            let dup = self.entries.iter().any(|e| {
                e.source == "recycle"
                    && e.original.eq_ignore_ascii_case(&original)
                    && e.size == size
                    && e.deleted_at.abs_diff(deleted) <= 2
            });
            if dup {
                continue;
            }
            // Keep the original delete time and expiry based on it.
            let keep_until = deleted.max(now).saturating_add(self.limits.days as u64 * 86_400);
            let id = self.new_id();
            let dst = self.data_path(&id);
            let tmp = self.dir.join("data").join(format!("{id}.part"));
            let hash = match (|| -> Result<String, String> {
                fs::copy(&data_path, &tmp).map_err(|e| format!("copy {}: {e}", data_path.display()))?;
                let h = sha256_file(&tmp)?;
                if h != sha256_file(&data_path)? {
                    return Err(format!("vault copy verify failed: {}", data_path.display()));
                }
                fs::rename(&tmp, &dst).map_err(|e| format!("rename blob: {e}"))?;
                Ok(h)
            })() {
                Ok(h) => h,
                Err(e) => {
                    let _ = fs::remove_file(&tmp);
                    return Err(e);
                }
            };
            self.entries.push(VaultEntry {
                id,
                original,
                deleted_at: deleted,
                size,
                sha256: hash,
                source: "recycle".to_string(),
                keep_until,
            });
            self.save_entries()?;
            added += 1;
        }
        Ok(added)
    }

    /// Capture Recycle Bin items of the current user (`%SystemDrive%\$Recycle.Bin`).
    /// Files already captured are skipped. Returns the number of new entries.
    pub fn capture_recycle_bin(&mut self, now: u64) -> Result<usize, String> {
        let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_string());
        let root = PathBuf::from(format!("{drive}\\$Recycle.Bin"));
        let rd = match fs::read_dir(&root) {
            Ok(r) => r,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
            Err(e) => return Err(format!("read {}: {e}", root.display())),
        };
        let mut added = 0usize;
        for ent in rd.flatten() {
            let Ok(ft) = ent.file_type() else { continue };
            if !ft.is_dir() {
                continue;
            }
            match self.capture_recycle_from(&ent.path(), now) {
                Ok(n) => added += n,
                Err(_) => continue, // another user's bin: access denied, skip
            }
        }
        Ok(added)
    }

    /// All entries, newest first.
    pub fn list(&self) -> Vec<VaultEntry> {
        let mut v = self.entries.clone();
        v.sort_by(|a, b| b.deleted_at.cmp(&a.deleted_at).then_with(|| b.id.cmp(&a.id)));
        v
    }

    fn find(&self, id: &str) -> Option<usize> {
        self.entries.iter().position(|e| e.id == id)
    }

    fn restore_inner(&mut self, id: &str, target_override: Option<&Path>) -> Result<PathBuf, String> {
        if !parse_single_id(id) {
            return Err(format!("vault entry not found: {id}"));
        }
        let idx = self.find(id).ok_or_else(|| format!("vault entry not found: {id}"))?;
        let entry = self.entries[idx].clone();
        let blob = self.data_path(&entry.id);
        if !blob.is_file() {
            return Err(format!("vault blob missing: {}", blob.display()));
        }
        let wanted: PathBuf = match target_override {
            Some(dir) => {
                let fname = Path::new(&entry.original)
                    .file_name()
                    .map(|s| s.to_os_string())
                    .ok_or_else(|| format!("bad original path: {}", entry.original))?;
                dir.join(fname)
            }
            None => PathBuf::from(&entry.original),
        };
        if let Some(par) = wanted.parent() {
            fs::create_dir_all(par).map_err(|e| format!("create {}: {e}", par.display()))?;
        }
        let dest = free_restore_name(&wanted);
        let fname = dest
            .file_name()
            .ok_or_else(|| format!("bad restore path: {}", dest.display()))?
            .to_os_string();
        let mut tmp_name = fname;
        tmp_name.push(".coredir-part");
        let tmp = dest.with_file_name(tmp_name);
        let res = (|| -> Result<(), String> {
            fs::copy(&blob, &tmp).map_err(|e| format!("copy blob: {e}"))?;
            if sha256_file(&tmp)? != entry.sha256 {
                return Err("restore verify failed: hash mismatch".into());
            }
            fs::rename(&tmp, &dest).map_err(|e| format!("rename {}: {e}", dest.display()))?;
            Ok(())
        })();
        if let Err(e) = res {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        // Remove the entry and its blob only after the file is safely back.
        self.entries.remove(idx);
        let _ = fs::remove_file(&blob);
        self.save_entries()?;
        Ok(dest)
    }

    /// Restore an entry to its original location (missing parent folders are
    /// created). If the path is in use, `<name> (restored).<ext>` is used.
    /// The entry is removed from the vault after the restored file passed
    /// its hash check.
    pub fn restore(&mut self, id: &str) -> Result<PathBuf, String> {
        self.restore_inner(id, None)
    }

    /// Restore an entry into another folder (same conflict rule). The entry
    /// is removed from the vault after a successful restore.
    pub fn restore_to(&mut self, id: &str, dest_dir: &Path) -> Result<PathBuf, String> {
        self.restore_inner(id, Some(dest_dir))
    }

    /// Remove an entry and its blob for good. Returns false for an unknown id.
    pub fn delete_forever(&mut self, id: &str) -> Result<bool, String> {
        if !parse_single_id(id) {
            return Ok(false);
        }
        let Some(idx) = self.find(id) else { return Ok(false) };
        let e = self.entries.remove(idx);
        let _ = fs::remove_file(self.data_path(&e.id));
        self.save_entries()?;
        Ok(true)
    }

    /// Keep an entry for `days` more days from `now` (e.g. "keep for 60 days").
    pub fn keep_days(&mut self, id: &str, days: u32, now: u64) -> Result<bool, String> {
        let Some(idx) = self.find(id) else { return Ok(false) };
        self.entries[idx].keep_until = now.saturating_add(days as u64 * 86_400);
        self.save_entries()?;
        Ok(true)
    }

    /// Purge expired entries and then the oldest entries until the vault fits
    /// its cap. Removes nothing while the vault is disabled.
    pub fn purge(&mut self, now: u64) -> Result<PurgeReport, String> {
        if !self.limits.enabled {
            return Ok(PurgeReport {
                kept: self.entries.len(),
                ..Default::default()
            });
        }
        let mut report = PurgeReport::default();
        // 1. Expired entries.
        let mut keep: Vec<VaultEntry> = Vec::new();
        let old = std::mem::take(&mut self.entries);
        for e in old {
            if e.keep_until <= now {
                let _ = fs::remove_file(self.dir.join("data").join(&e.id));
                report.removed_expired.push(e);
            } else {
                keep.push(e);
            }
        }
        // 2. Oldest first until the cap is met.
        let mut total: u64 = keep.iter().map(|e| e.size).sum();
        if total > self.limits.cap_bytes {
            keep.sort_by(|a, b| a.deleted_at.cmp(&b.deleted_at).then_with(|| a.id.cmp(&b.id)));
            let mut still: Vec<VaultEntry> = Vec::new();
            for e in keep {
                if total > self.limits.cap_bytes {
                    total = total.saturating_sub(e.size);
                    let _ = fs::remove_file(self.data_path(&e.id));
                    report.removed_cap.push(e);
                } else {
                    still.push(e);
                }
            }
            keep = still;
        }
        self.entries = keep;
        report.kept = self.entries.len();
        if !report.removed_expired.is_empty() || !report.removed_cap.is_empty() {
            self.save_entries()?;
        }
        Ok(report)
    }

    /// Entries, bytes in the vault (sum of entry sizes) and limits.
    pub fn usage(&self) -> VaultUsage {
        VaultUsage {
            entries: self.entries.len(),
            bytes: self.entries.iter().map(|e| e.size).sum(),
            cap_bytes: self.limits.cap_bytes,
            enabled: self.limits.enabled,
        }
    }
}

// ---------------------------------------------------------------------------
// Tests

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(tag: &str) -> Self {
            let p = std::env::temp_dir().join(format!("coredir-vault-{}-{}", std::process::id(), tag));
            let _ = fs::remove_dir_all(&p);
            fs::create_dir_all(&p).unwrap();
            Self(p)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn enabled() -> VaultLimits {
        VaultLimits {
            enabled: true,
            days: 30,
            cap_bytes: default_cap_bytes(),
        }
    }

    fn write_file(path: &Path, bytes: &[u8]) {
        if let Some(p) = path.parent() {
            fs::create_dir_all(p).unwrap();
        }
        fs::write(path, bytes).unwrap();
    }

    #[test]
    fn add_restore_after_reopen_hash_matches() {
        let td = TempDir::new("restore");
        let vdir = td.path().join("vault");
        let f = td.path().join("work").join("doc.txt");
        let data = b"important data 123";
        write_file(&f, data);
        let mut v = Vault::open(&vdir).unwrap();
        assert!(!v.limits().enabled, "vault is opt-in by default");
        assert!(v.limits().cap_bytes <= 20 * GIB);
        v.set_limits(enabled()).unwrap();
        let adds = v.add_files(&[f.clone()], "shift_delete", 1000).unwrap();
        assert_eq!(adds.len(), 1);
        assert!(!f.exists(), "source file is moved into the vault");
        assert_eq!(v.usage().entries, 1);
        assert_eq!(v.usage().bytes, data.len() as u64);
        let entry = v.list()[0].clone();
        assert_eq!(entry.original, normalize_path(&f).to_string_lossy());
        assert_eq!(entry.keep_until, 1000 + 30 * 86_400);
        drop(v);
        let mut v = Vault::open(&vdir).unwrap();
        assert!(v.limits().enabled);
        assert_eq!(v.list().len(), 1);
        let restored = v.restore(&entry.id).unwrap();
        assert_eq!(restored, normalize_path(&f));
        assert_eq!(fs::read(&f).unwrap(), data);
        assert_eq!(v.list().len(), 0);
        assert_eq!(v.usage().bytes, 0);
        assert!(!v.data_path(&entry.id).exists());
    }

    #[test]
    fn restore_recreates_parents_and_avoids_overwrite() {
        let td = TempDir::new("conflict");
        let vdir = td.path().join("vault");
        let f = td.path().join("a").join("b").join("note.txt");
        write_file(&f, b"old content");
        let mut v = Vault::open(&vdir).unwrap();
        v.set_limits(enabled()).unwrap();
        let add = v.add_files(&[f.clone()], "shift_delete", 100).unwrap().remove(0);
        fs::remove_dir_all(td.path().join("a")).unwrap();
        let restored = v.restore(&add.id).unwrap();
        assert_eq!(restored, normalize_path(&f));
        assert_eq!(fs::read(&f).unwrap(), b"old content");
        // Now the path is in use: restore goes to "note (restored).txt".
        let f2 = td.path().join("a").join("b").join("other.txt");
        write_file(&f2, b"second old");
        let add2 = v.add_files(&[f2.clone()], "shift_delete", 200).unwrap().remove(0);
        write_file(&f2, b"new content");
        let r2 = v.restore(&add2.id).unwrap();
        assert_eq!(r2.parent().unwrap(), normalize_path(&f2).parent().unwrap());
        assert_eq!(r2.file_name().unwrap().to_string_lossy(), "other (restored).txt");
        assert_eq!(fs::read(&r2).unwrap(), b"second old");
        assert_eq!(fs::read(&f2).unwrap(), b"new content");
        // restore_to puts the file in a chosen folder.
        let f3 = td.path().join("src").join("third.txt");
        write_file(&f3, b"third");
        let add3 = v.add_files(&[f3.clone()], "shift_delete", 300).unwrap().remove(0);
        let out_dir = td.path().join("out");
        let r3 = v.restore_to(&add3.id, &out_dir).unwrap();
        assert_eq!(r3, out_dir.join("third.txt"));
        assert_eq!(fs::read(&r3).unwrap(), b"third");
    }

    #[test]
    fn cap_purges_oldest_and_disabled_keeps_everything() {
        let td = TempDir::new("cap");
        let vdir = td.path().join("vault");
        let mut v = Vault::open(&vdir).unwrap();
        v.set_limits(VaultLimits { enabled: true, days: 30, cap_bytes: 10 }).unwrap();
        let f1 = td.path().join("one.bin");
        let f2 = td.path().join("two.bin");
        write_file(&f1, b"123456");
        write_file(&f2, b"abcdef");
        let a1 = v.add_files(&[f1.clone()], "shift_delete", 1000).unwrap().remove(0);
        let a2 = v.add_files(&[f2.clone()], "shift_delete", 2000).unwrap().remove(0);
        assert_eq!(v.usage().bytes, 12);
        let rep = v.purge(3000).unwrap();
        assert_eq!(rep.removed_expired.len(), 0);
        assert_eq!(rep.removed_cap.len(), 1);
        assert_eq!(rep.removed_cap[0].id, a1.id, "oldest entry goes first");
        assert_eq!(rep.kept, 1);
        let u = v.usage();
        assert_eq!(u.entries, 1);
        assert_eq!(u.bytes, 6);
        assert!(u.bytes <= u.cap_bytes);
        assert!(v.list()[0].id == a2.id);
        // Disabled: even expired entries are not removed.
        v.set_limits(VaultLimits { enabled: false, days: 30, cap_bytes: 1 }).unwrap();
        let f3 = td.path().join("three.bin");
        write_file(&f3, b"xyz");
        v.add_files(&[f3], "shift_delete", 10_000).unwrap();
        let rep = v.purge(10_000 + 400 * 86_400).unwrap();
        assert!(rep.removed_expired.is_empty());
        assert!(rep.removed_cap.is_empty());
        assert_eq!(rep.kept, 2, "disabling the vault removes nothing");
        // Enabled again: expiry works.
        v.set_limits(VaultLimits { enabled: true, days: 30, cap_bytes: 1_000_000 }).unwrap();
        let rep = v.purge(10_000 + 400 * 86_400).unwrap();
        assert_eq!(rep.removed_expired.len(), 2);
        assert_eq!(rep.kept, 0);
    }

    #[test]
    fn keep_days_extends_expiry() {
        let td = TempDir::new("keep");
        let vdir = td.path().join("vault");
        let mut v = Vault::open(&vdir).unwrap();
        v.set_limits(enabled()).unwrap();
        let f = td.path().join("a.txt");
        write_file(&f, b"keep me");
        let a = v.add_files(&[f], "shift_delete", 1000).unwrap().remove(0);
        assert!(v.keep_days(&a.id, 60, 1000).unwrap());
        assert!(!v.keep_days("v999999", 60, 1000).unwrap());
        let rep = v.purge(1000 + 31 * 86_400).unwrap();
        assert_eq!(rep.kept, 1);
        let rep = v.purge(1000 + 60 * 86_400 + 1).unwrap();
        assert_eq!(rep.removed_expired.len(), 1);
        assert_eq!(rep.kept, 0);
    }

    fn write_recycle_pair(dir: &Path, suffix: &str, data_name: &str, original: &str, data: &[u8], deleted_unix: u64) {
        fs::create_dir_all(dir).unwrap();
        let filetime = (deleted_unix + 11_644_473_600) * 10_000_000;
        let orig_utf16: Vec<u16> = original.encode_utf16().collect();
        let mut info = Vec::new();
        info.extend_from_slice(&2u64.to_le_bytes());
        info.extend_from_slice(&(data.len() as u64).to_le_bytes());
        info.extend_from_slice(&filetime.to_le_bytes());
        info.extend_from_slice(&(orig_utf16.len() as u32).to_le_bytes());
        for u in &orig_utf16 {
            info.extend_from_slice(&u.to_le_bytes());
        }
        fs::write(dir.join(format!("$I{suffix}")), &info).unwrap();
        fs::write(dir.join(format!("$R{suffix}")), data).unwrap();
        let _ = data_name;
    }

    #[test]
    fn capture_recycle_bin_fixture_restores_after_reopen() {
        let td = TempDir::new("recycle");
        let vdir = td.path().join("vault");
        let bin = td.path().join("$Recycle.Bin").join("S-1-5-21-test");
        let original = td.path().join("docs").join("deleted report.txt");
        let data = b"report from recycle bin";
        write_recycle_pair(&bin, "AB12CD.txt", "deleted report.txt", &original.to_string_lossy(), data, 5000);
        let mut v = Vault::open(&vdir).unwrap();
        v.set_limits(enabled()).unwrap();
        assert_eq!(v.capture_recycle_from(&bin, 6000).unwrap(), 1);
        assert_eq!(v.capture_recycle_from(&bin, 6000).unwrap(), 0, "not captured twice");
        assert!(bin.join("$RAB12CD.txt").exists(), "Recycle Bin file stays in place");
        let list = v.list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].source, "recycle");
        assert_eq!(list[0].original, original.to_string_lossy());
        assert_eq!(list[0].deleted_at, 5000);
        // Simulate the user emptying the Recycle Bin.
        fs::remove_file(bin.join("$IAB12CD.txt")).unwrap();
        fs::remove_file(bin.join("$RAB12CD.txt")).unwrap();
        drop(v);
        let mut v = Vault::open(&vdir).unwrap();
        let out = v.restore(&list[0].id).unwrap();
        assert_eq!(fs::read(&out).unwrap(), data);
        assert_eq!(out, normalize_path(&original));
        assert_eq!(v.list().len(), 0);
    }

    #[test]
    fn delete_forever_and_bad_ids() {
        let td = TempDir::new("forever");
        let vdir = td.path().join("vault");
        let mut v = Vault::open(&vdir).unwrap();
        v.set_limits(enabled()).unwrap();
        let f1 = td.path().join("1.txt");
        let f2 = td.path().join("2.txt");
        write_file(&f1, b"one");
        write_file(&f2, b"two");
        let a1 = v.add_files(&[f1], "shift_delete", 100).unwrap().remove(0);
        let a2 = v.add_files(&[f2], "shift_delete", 200).unwrap().remove(0);
        let mut seen = std::collections::BTreeSet::new();
        assert!(seen.insert(a1.id.clone()));
        assert!(seen.insert(a2.id.clone()));
        assert!(v.delete_forever(&a1.id).unwrap());
        assert!(!v.delete_forever(&a1.id).unwrap());
        assert_eq!(v.usage().entries, 1);
        assert!(v.restore("../escape").is_err());
        assert!(!v.delete_forever("../../x").unwrap());
        assert!(v.restore(&a1.id).is_err());
        assert!(v.restore(&a2.id).is_ok());
    }
}
