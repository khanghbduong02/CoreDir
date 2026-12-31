//! Deterministic test-data generator.
//!
//! Sets (all inside the data folder, default `./data`):
//!   empty/       0 entries
//!   1k/          1,000 files
//!   10k/         10,000 files
//!   100k/        100,000 files (one flat folder, the Phase 0/1 gate set)
//!   2k-photos/   2,000 photo-named files (.jpg/.png/.heic/.webp)
//!   1m/          1,000,000 files in 1,000 folders (Gate 2A index build set)
//!   live/        200 files in 4 folders (Gate 2A live-update set)
//!
//! Files are empty; list benchmarks read metadata only.

use std::fs::{self, File};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

pub const DATA_VERSION: u32 = 2;

#[derive(Clone, Copy)]
pub struct DataSet {
    pub name: &'static str,
    pub count: usize,
    pub photos: bool,
    /// Subfolders for a nested set; 0 = one flat folder, 1m = 1,000 folders.
    pub folders: usize,
}

pub const SETS: &[DataSet] = &[
    DataSet { name: "empty", count: 0, photos: false, folders: 0 },
    DataSet { name: "1k", count: 1_000, photos: false, folders: 0 },
    DataSet { name: "10k", count: 10_000, photos: false, folders: 0 },
    DataSet { name: "100k", count: 100_000, photos: false, folders: 0 },
    DataSet { name: "2k-photos", count: 2_000, photos: true, folders: 0 },
    DataSet { name: "1m", count: 1_000_000, photos: false, folders: 1_000 },
    DataSet { name: "live", count: 200, photos: false, folders: 4 },
];

const WORDS: [&str; 16] = [
    "annual", "report", "invoice", "meeting", "notes", "design", "budget", "summary", "draft",
    "final", "client", "project", "photo", "backup", "plan", "review",
];
const EXTS: [&str; 16] = [
    "pdf", "txt", "docx", "xlsx", "pptx", "jpg", "png", "zip", "rs", "toml", "md", "mp4", "csv",
    "json", "log", "",
];
const PHOTO_EXTS: [&str; 4] = ["jpg", "png", "heic", "webp"];

pub fn default_data_dir() -> PathBuf {
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")).join("data")
}

pub fn data_file_name(i: usize) -> String {
    let word = WORDS[i % WORDS.len()];
    let word2 = WORDS[(i * 7 + 3) % WORDS.len()];
    let ext = EXTS[(i * 5 + 1) % EXTS.len()];
    if ext.is_empty() {
        format!("{word}-{word2}-{i:06}")
    } else {
        format!("{word}-{word2}-{i:06}.{ext}")
    }
}

pub fn photo_file_name(i: usize) -> String {
    let ext = PHOTO_EXTS[i % PHOTO_EXTS.len()];
    format!("IMG_{i:05}.{ext}")
}

/// Subfolder name of the nested `1m` set.
pub fn data_folder_name(folder: usize) -> String {
    format!("folder-{folder:04}")
}

fn meta_path(root: &Path) -> PathBuf {
    root.join("meta.json")
}

fn is_ready(root: &Path) -> bool {
    let Ok(text) = fs::read_to_string(meta_path(root)) else {
        return false;
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
        return false;
    };
    if v["version"].as_u64() != Some(DATA_VERSION as u64) {
        return false;
    }
    for s in SETS {
        let dir = root.join(s.name);
        if !dir.is_dir() {
            return false;
        }
        if s.count == 0 {
            continue;
        }
        if s.folders > 0 {
            if !nested_set_ready(&dir, *s) {
                return false;
            }
            continue;
        }
        // Cheap sanity check: folder has at least one entry and roughly the expected count
        // (exact count check for big sets costs a full directory read; meta carries truth).
        let entries = match fs::read_dir(&dir) {
            Ok(rd) => rd.count(),
            Err(_) => return false,
        };
        if s.count <= 10_000 && entries != s.count {
            return false;
        }
        if s.count > 10_000 && entries < s.count {
            return false;
        }
    }
    true
}

/// Create all data sets under `root`. Skips work when a complete, matching set exists.
pub fn ensure_data(root: &Path, force: bool) -> Result<(), String> {
    if !force && is_ready(root) {
        println!("data: already generated at {}", root.display());
        return Ok(());
    }
    fs::create_dir_all(root).map_err(|e| format!("create {}: {e}", root.display()))?;
    for s in SETS {
        let dir = root.join(s.name);
        if force && dir.exists() {
            fs::remove_dir_all(&dir).map_err(|e| format!("remove {}: {e}", dir.display()))?;
        }
        generate_set(&dir, *s)?;
    }
    let mut meta = String::from("{\"version\":");
    let _ = write!(meta, "{DATA_VERSION}");
    meta.push_str(",\"sets\":{");
    for (i, s) in SETS.iter().enumerate() {
        if i > 0 {
            meta.push(',');
        }
        let _ = write!(meta, "\"{}\":{}", s.name, s.count);
    }
    meta.push_str("}}\n");
    fs::write(meta_path(root), meta).map_err(|e| e.to_string())?;
    println!("data: generated at {}", root.display());
    Ok(())
}

/// A nested set is ready when it has the expected subfolder count and the
/// first and last subfolder hold the expected number of files.
fn nested_set_ready(dir: &Path, set: DataSet) -> bool {
    if set.folders == 0 || set.count % set.folders != 0 || !dir.is_dir() {
        return false;
    }
    let ok = fs::read_dir(dir).map(|rd| rd.count() == set.folders).unwrap_or(false);
    if !ok {
        return false;
    }
    let per = set.count / set.folders;
    for f in [0usize, set.folders - 1] {
        let ok = match fs::read_dir(dir.join(data_folder_name(f))) {
            Ok(rd) => rd.count() == per,
            Err(_) => false,
        };
        if !ok {
            return false;
        }
    }
    true
}

/// 1,000,000 files in 1,000 folders (`folder-0000` .. `folder-0999`), 1,000
/// files each with the same deterministic names as the other sets.
fn generate_nested_set(dir: &Path, set: DataSet) -> Result<(), String> {
    if nested_set_ready(dir, set) {
        println!(
            "data: {} already has {} folders and {} files",
            set.name, set.folders, set.count
        );
        return Ok(());
    }
    if dir.exists() {
        fs::remove_dir_all(dir).map_err(|e| format!("remove {}: {e}", dir.display()))?;
    }
    fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let t0 = std::time::Instant::now();
    let per = set.count / set.folders;
    let mut i = 0usize;
    for f in 0..set.folders {
        let sub = dir.join(data_folder_name(f));
        fs::create_dir(&sub).map_err(|e| format!("create {}: {e}", sub.display()))?;
        for _ in 0..per {
            let name = data_file_name(i);
            File::create(sub.join(&name)).map_err(|e| format!("create {}: {e}", name))?;
            i += 1;
        }
        if (f + 1) % 100 == 0 {
            eprintln!("data: {}: {} folders, {} files...", set.name, f + 1, i);
        }
    }
    println!(
        "data: {} -> {} files in {} folders in {:.2} s",
        set.name,
        set.count,
        set.folders,
        t0.elapsed().as_secs_f64()
    );
    Ok(())
}

fn generate_set(dir: &Path, set: DataSet) -> Result<(), String> {
    if set.count == 0 {
        fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
        return Ok(());
    }
    if set.folders > 0 {
        return generate_nested_set(dir, set);
    }
    if dir.is_dir() {
        // Reuse an existing complete set (counts match) unless --force removed it.
        let existing = fs::read_dir(dir).map(|rd| rd.count()).unwrap_or(0);
        if existing == set.count {
            println!("data: {} already has {} files", set.name, existing);
            return Ok(());
        }
        fs::remove_dir_all(dir).map_err(|e| format!("remove {}: {e}", dir.display()))?;
    }
    fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let t0 = std::time::Instant::now();
    let mut name = String::with_capacity(64);
    for i in 0..set.count {
        name.clear();
        if set.photos {
            name.push_str(&photo_file_name(i));
        } else {
            name.push_str(&data_file_name(i));
        }
        File::create(dir.join(&name)).map_err(|e| format!("create {}: {e}", name))?;
    }
    println!(
        "data: {} -> {} files in {:.2} s",
        set.name,
        set.count,
        t0.elapsed().as_secs_f64()
    );
    Ok(())
}
