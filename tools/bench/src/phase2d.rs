//! Phase 2D scenarios: archives (ZIP, 7z, RAR, tar, tar.gz browsed as folders).
//!
//! Gate 2D (build plan): a ZIP with 10,000 entries opens in <= 300 ms; 1 GB
//! extracts in <= 5 s on NVMe (warm); a corrupt archive shows an error in
//! <= 100 ms; manager private working set stays <= 35 MB with an archive open.
//!
//! Scenarios:
//!   archive-open     app: open the 10,000-entry ZIP `tenk.zip` (100 folders,
//!                    nested folders, Unicode names), a folder inside it, the
//!                    Unicode folder and a deep folder; sample the manager's
//!                    private working set with the archive open.
//!   archive-extract  app: extract the 1 GiB `onegb.zip` (4 x 256 MiB stored)
//!                    into a folder, check reply bytes/files and the extracted
//!                    bytes (first and last 4 KiB block of each part), no
//!                    `.coredir-part` temp files left.
//!   archive-corrupt  app: open `corrupt.zip` (garbage) -> error in <= 100 ms,
//!                    window alive, next archive opens.
//!   archive-checks   app: zip-slip entry rejected and nothing written outside
//!                    the destination; cancel in the middle of a 1 GiB
//!                    extract leaves no temp files; `OPENENTRY` extracts one
//!                    Unicode file to the private temp folder, the temp folder
//!                    is removed on exit; `EXTRACT SEL` without selection is an
//!                    error; `ARCHIVEPASS` keeps the password in memory only.
//!
//! Fixtures live under `target/bench-archive/` (made once):
//! `tenk.zip` (10,000 entries), `onegb.zip` (1 GiB, stored), `corrupt.zip`
//! (64 KiB garbage), `slip.zip` (`..\escape.txt` + `good.txt`).

use crate::csv::Row;
use crate::phase1::{add, run_table};
use crate::proto::{num, sample_memory, HelperSession, MB};
use crate::scenarios::{Ctx, Gate, ScenarioDef};
use serde_json::Value;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Gate 2D limits (build plan milestone 2D).
pub const ARCHIVE_OPEN_LIMIT_MS: f64 = 300.0;
pub const ARCHIVE_EXTRACT_LIMIT_MS: f64 = 5_000.0;
pub const ARCHIVE_CORRUPT_LIMIT_MS: f64 = 100.0;
pub const ARCHIVE_MANAGER_RAM_MB: f64 = 35.0;
/// 1 GiB of extracted files.
pub const ARCHIVE_EXTRACT_BYTES: f64 = 1_073_741_824.0;
/// Entries in the open fixture.
pub const ARCHIVE_TENK_ENTRIES: f64 = 10_000.0;
/// Rows in the ZIP root: 100 numbered folders + `unicode`.
pub const ARCHIVE_TENK_ROOT_ROWS: f64 = 101.0;
/// Bytes per part in the 1 GiB fixture.
pub const ARCHIVE_PART_BYTES: u64 = 256 * 1024 * 1024;
pub const ARCHIVE_PARTS: usize = 4;
const PART_SUFFIX: &str = ".coredir-part";
const UNICODE_NAME: &str = "caf\u{00e9}-\u{65e5}\u{672c}\u{8a9e}.txt";
const UNICODE_TEXT: &str = "caf\u{00e9} \u{65e5}\u{672c}\u{8a9e} contents\n";
const FIXTURE_VERSION: &str = "v1";

pub const PHASE2D: &[ScenarioDef] = &[
    ScenarioDef {
        name: "archive-open",
        title: "ZIP with 10,000 entries (nested folders, Unicode names) opens in the list (<= 300 ms), manager RAM <= 35 MB",
        set: "none",
        gates: &[
            Gate { metric: "open_ms", limit: ARCHIVE_OPEN_LIMIT_MS, min: Some(0.0), limit_pass_with_work: None, unit: "ms", label: "Phase 2D gate" },
            Gate { metric: "private_ws_mb", limit: ARCHIVE_MANAGER_RAM_MB, min: Some(0.0), limit_pass_with_work: None, unit: "MB", label: "Phase 2D gate" },
            Gate { metric: "open_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 2D gate" },
        ],
        run: run_archive_open,
    },
    ScenarioDef {
        name: "archive-extract",
        title: "Extract 1 GiB from a ZIP into a folder (<= 5 s warm) with the extracted bytes checked",
        set: "none",
        gates: &[
            Gate { metric: "extract_ms", limit: ARCHIVE_EXTRACT_LIMIT_MS, min: Some(0.0), limit_pass_with_work: None, unit: "ms", label: "Phase 2D gate" },
            Gate { metric: "extract_bytes", limit: ARCHIVE_EXTRACT_BYTES, min: Some(ARCHIVE_EXTRACT_BYTES), limit_pass_with_work: None, unit: "bytes", label: "Phase 2D gate" },
            Gate { metric: "extract_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 2D gate" },
        ],
        run: run_archive_extract,
    },
    ScenarioDef {
        name: "archive-corrupt",
        title: "Corrupt ZIP shows an error in <= 100 ms, the window stays alive and the next archive opens",
        set: "none",
        gates: &[
            Gate { metric: "corrupt_ms", limit: ARCHIVE_CORRUPT_LIMIT_MS, min: Some(0.0), limit_pass_with_work: None, unit: "ms", label: "Phase 2D gate" },
            Gate { metric: "corrupt_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 2D gate" },
        ],
        run: run_archive_corrupt,
    },
    ScenarioDef {
        name: "archive-checks",
        title: "Archive safety: zip-slip rejected, cancel leaves no temp files, open-in-archive temp file cleaned on exit, selection and password checks",
        set: "none",
        gates: &[
            Gate { metric: "checks_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 2D gate" },
        ],
        run: run_archive_checks,
    },
];

pub fn run_app_2d(ctx: &Ctx, runs: u32, filter: &[String], print: bool) -> Result<Vec<Row>, String> {
    run_table(ctx, runs, filter, print, PHASE2D, "Phase 2D")
}

struct Fixtures {
    tenk: PathBuf,
    onegb: PathBuf,
    corrupt: PathBuf,
    slip: PathBuf,
}

fn work_dir() -> PathBuf {
    PathBuf::from("target").join("bench-archive")
}

fn marked(path: &Path, min_len: u64) -> bool {
    let marker = work_dir().join(format!(
        "{}.made",
        path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
    ));
    let ok_marker = std::fs::read_to_string(&marker).map(|s| s.trim() == FIXTURE_VERSION).unwrap_or(false);
    ok_marker && std::fs::metadata(path).map(|m| m.len() >= min_len).unwrap_or(false)
}

fn mark(path: &Path) -> Result<(), String> {
    let marker = work_dir().join(format!(
        "{}.made",
        path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
    ));
    std::fs::write(&marker, FIXTURE_VERSION).map_err(|e| format!("write {}: {e}", marker.display()))
}

/// Deterministic byte of the 1 GiB fixture: every 4 KiB block is filled with
/// one byte that depends on the block index and the part number.
fn pattern_byte(part: usize, offset: u64) -> u8 {
    (((offset / 4096) as usize).wrapping_add(part.wrapping_mul(37)) & 0xFF) as u8
}

fn make_tenk_zip(path: &Path) -> Result<(), String> {
    let f = File::create(path).map_err(|e| format!("create {}: {e}", path.display()))?;
    let mut z = zip::ZipWriter::new(f);
    let opts = zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut n = 0usize;
    for i in 0..9_996usize {
        let name = format!("dir-{:02}/file-{:05}.txt", i / 100, i);
        z.start_file(&name, opts).map_err(|e| format!("zip entry {name}: {e}"))?;
        z.write_all(format!("file {i}\n").as_bytes()).map_err(|e| format!("zip write {name}: {e}"))?;
        n += 1;
    }
    for (name, data) in [
        (format!("unicode/{UNICODE_NAME}"), UNICODE_TEXT.as_bytes()),
        ("unicode/nested/na\u{ef}ve.txt".to_string(), b"naive\n".as_slice()),
        ("unicode/nested/deep/leaf.txt".to_string(), b"leaf\n".as_slice()),
        ("unicode/readme.txt".to_string(), b"root unicode\n".as_slice()),
    ] {
        z.start_file(&name, opts).map_err(|e| format!("zip entry {name}: {e}"))?;
        z.write_all(data).map_err(|e| format!("zip write {name}: {e}"))?;
        n += 1;
    }
    z.finish().map_err(|e| format!("finish {}: {e}", path.display()))?;
    if n != ARCHIVE_TENK_ENTRIES as usize {
        return Err(format!("tenk.zip has {n} entries, expected {ARCHIVE_TENK_ENTRIES}"));
    }
    Ok(())
}

fn make_onegb_zip(path: &Path) -> Result<(), String> {
    let f = File::create(path).map_err(|e| format!("create {}: {e}", path.display()))?;
    let mut z = zip::ZipWriter::new(f);
    let opts = zip::write::FileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .large_file(true);
    let mut buf = vec![0u8; 1 << 20];
    for part in 0..ARCHIVE_PARTS {
        z.start_file(format!("part-{part}.bin"), opts)
            .map_err(|e| format!("zip entry part-{part}: {e}"))?;
        let mut offset = 0u64;
        while offset < ARCHIVE_PART_BYTES {
            let chunk = ((ARCHIVE_PART_BYTES - offset) as usize).min(buf.len());
            let mut i = 0usize;
            while i < chunk {
                let b = pattern_byte(part, offset + i as u64);
                buf[i..i + 4096].fill(b);
                i += 4096;
            }
            z.write_all(&buf[..chunk]).map_err(|e| format!("zip write part-{part}: {e}"))?;
            offset += chunk as u64;
        }
    }
    z.finish().map_err(|e| format!("finish {}: {e}", path.display()))?;
    Ok(())
}

fn make_corrupt_zip(path: &Path) -> Result<(), String> {
    let mut bytes = vec![0u8; 64 * 1024];
    for (i, b) in bytes.iter_mut().enumerate() {
        *b = ((i.wrapping_mul(73).wrapping_add(19)) & 0xFF) as u8;
    }
    bytes[0] = b'P';
    bytes[1] = b'K';
    bytes[2] = 3;
    bytes[3] = 4;
    std::fs::write(path, &bytes).map_err(|e| format!("write {}: {e}", path.display()))
}

fn make_slip_zip(path: &Path) -> Result<(), String> {
    let f = File::create(path).map_err(|e| format!("create {}: {e}", path.display()))?;
    let mut z = zip::ZipWriter::new(f);
    let opts = zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    z.start_file("..\\escape.txt", opts).map_err(|e| format!("zip entry: {e}"))?;
    z.write_all(b"evil").map_err(|e| format!("zip write: {e}"))?;
    z.start_file("good.txt", opts).map_err(|e| format!("zip entry: {e}"))?;
    z.write_all(b"ok").map_err(|e| format!("zip write: {e}"))?;
    z.finish().map_err(|e| format!("finish {}: {e}", path.display()))?;
    Ok(())
}

/// Create the fixture files once under `target/bench-archive/`.
fn ensure_fixtures() -> Result<Fixtures, String> {
    let dir = work_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let tenk = dir.join("tenk.zip");
    if !marked(&tenk, 1) {
        eprintln!("  archive fixtures: making tenk.zip (10,000 entries)");
        make_tenk_zip(&tenk)?;
        mark(&tenk)?;
    }
    let onegb = dir.join("onegb.zip");
    if !marked(&onegb, ARCHIVE_EXTRACT_BYTES as u64) {
        eprintln!("  archive fixtures: making onegb.zip (1 GiB)");
        make_onegb_zip(&onegb)?;
        mark(&onegb)?;
    }
    let corrupt = dir.join("corrupt.zip");
    if !marked(&corrupt, 1024) {
        make_corrupt_zip(&corrupt)?;
        mark(&corrupt)?;
    }
    let slip = dir.join("slip.zip");
    if !marked(&slip, 1) {
        make_slip_zip(&slip)?;
        mark(&slip)?;
    }
    Ok(Fixtures { tenk, onegb, corrupt, slip })
}

fn names(v: &Value, want: &[&str]) -> bool {
    let arr = v["visible_names"].as_array();
    let Some(arr) = arr else { return false };
    want.iter().all(|w| arr.iter().any(|x| x.as_str() == Some(*w)))
}

fn has_part_files(dir: &Path) -> bool {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.to_string_lossy().ends_with(PART_SUFFIX) {
                return true;
            }
        }
    }
    false
}

fn verify_part(path: &Path, part: usize, size: u64) -> bool {
    let Ok(mut f) = File::open(path) else { return false };
    if f.metadata().map(|m| m.len() != size).unwrap_or(true) {
        return false;
    }
    let mut b = [0u8; 4096];
    if f.read_exact(&mut b).is_err() || b.iter().any(|&x| x != pattern_byte(part, 0)) {
        return false;
    }
    if f.seek(SeekFrom::Start(size - 4096)).is_err() {
        return false;
    }
    let want = pattern_byte(part, size - 4096);
    f.read_exact(&mut b).is_ok() && b.iter().all(|&x| x == want)
}

fn warm_file(path: &Path) -> Result<(), String> {
    let mut f = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).map_err(|e| format!("read {}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
    }
    Ok(())
}

fn temp_local(tag: &str) -> Result<PathBuf, String> {
    let local = work_dir().join(format!("local-{tag}"));
    let _ = std::fs::remove_dir_all(&local);
    std::fs::create_dir_all(&local).map_err(|e| format!("create {}: {e}", local.display()))?;
    Ok(local)
}

fn run_archive_open(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let fx = ensure_fixtures()?;
    let local = temp_local("open")?;
    let local_s = local.to_string_lossy().to_string();
    let mut sess = HelperSession::start_env(ctx.app, "archive-open", &[("COREDIR_LOCAL_DIR", local_s.as_str())])?;
    let pid = sess.pid();
    let root = fx.tenk.to_string_lossy().to_string();
    let (v, _) = sess.send(&format!("OPEN {root}"))?;
    let open_ms = num(&v, "ms")?;
    let rows_n = num(&v, "rows")?;
    let state_ok = v["ok"].as_bool() == Some(true) && v["state"].as_str() == Some("ready");
    // STATUS lists the visible rows (up to 40 from the scroll position), so
    // scroll to the top and to the end of the list to see both ends.
    let (s1, _) = sess.send("STATUS")?;
    let root_top = names(&s1, &["dir-00"]) && !names(&s1, &["dir-99"]);
    let _ = sess.send("SCROLL 100000")?;
    let (s1b, _) = sess.send("STATUS")?;
    let root_names = root_top && names(&s1b, &["dir-99", "unicode"]);
    let (v2, _) = sess.send(&format!("OPEN {root}\\dir-42"))?;
    let warm_ms = num(&v2, "ms")?;
    let d42_rows = num(&v2, "rows")?;
    let (s2, _) = sess.send("STATUS")?;
    let d42_top = names(&s2, &["file-04200.txt"]);
    let _ = sess.send("SCROLL 100000")?;
    let (s2b, _) = sess.send("STATUS")?;
    let d42 = d42_rows == 100.0 && d42_top && names(&s2b, &["file-04299.txt"]);
    let (v3, _) = sess.send(&format!("OPEN {root}\\unicode"))?;
    let uni_rows = num(&v3, "rows")?;
    let (s3, _) = sess.send("STATUS")?;
    let uni = uni_rows == 3.0 && names(&s3, &[UNICODE_NAME, "nested", "readme.txt"]);
    let (v4, _) = sess.send(&format!("OPEN {root}\\unicode\\nested\\deep"))?;
    let deep = num(&v4, "rows")? == 1.0 && names(&sess.send("STATUS")?.0, &["leaf.txt"]);
    // Leave the 10,000-entry archive open at its root for the RAM sample.
    let (v5, _) = sess.send(&format!("OPEN {root}"))?;
    let back_ok = v5["state"].as_str() == Some("ready") && num(&v5, "rows")? == ARCHIVE_TENK_ROOT_ROWS;
    let mem = sample_memory(pid)?;
    let private_ws_mb = mem.private_ws as f64 / MB;
    sess.close();
    let _ = std::fs::remove_dir_all(&local);
    let ok = state_ok && back_ok && rows_n == ARCHIVE_TENK_ROOT_ROWS && root_names && d42 && uni && deep;
    add(rows, ctx, run, sc.name, "open_ms", "ms", open_ms, "OPEN <tenk.zip, 10,000 entries> to the painted archive root in coredir.exe --stdio (archive parsed in the list worker)");
    add(rows, ctx, run, sc.name, "open_warm_ms", "ms", warm_ms, "open a folder inside the same ZIP (dir-42, 100 rows)");
    add(rows, ctx, run, sc.name, "rows", "rows", rows_n, "rows listed for the ZIP root (100 folders + unicode)");
    add(rows, ctx, run, sc.name, "private_ws_mb", "MB", private_ws_mb, "process private working set with the 10,000-entry archive open at its root");
    add(rows, ctx, run, sc.name, "open_ok", "bool", if ok { 1.0 } else { 0.0 }, "1 = root (101 rows), nested folder dir-42 (100 rows), unicode folder (caf\u{00e9}-...txt, nested, readme.txt) and the deep folder leaf.txt all listed");
    Ok(())
}

fn run_archive_extract(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let fx = ensure_fixtures()?;
    let local = temp_local("extract")?;
    let local_s = local.to_string_lossy().to_string();
    let dest = work_dir().join("extract-out");
    let _ = std::fs::remove_dir_all(&dest);
    let mut sess = HelperSession::start_env(ctx.app, "archive-extract", &[("COREDIR_LOCAL_DIR", local_s.as_str())])?;
    let zip = fx.onegb.to_string_lossy().to_string();
    let (v, _) = sess.send(&format!("OPEN {zip}"))?;
    if v["state"].as_str() != Some("ready") || num(&v, "rows")? != ARCHIVE_PARTS as f64 {
        let _ = sess.close();
        return Err(format!("onegb.zip did not list 4 parts: {v}"));
    }
    // Warm run: the source archive is read through by the OS cache first.
    warm_file(&fx.onegb)?;
    let (v, _wall) = sess.send_timeout(&format!("EXTRACT {}", dest.display()), 180_000)?;
    let ms = num(&v, "ms")?;
    let files = num(&v, "files")?;
    let bytes = num(&v, "bytes")?;
    let reply_ok = v["ok"].as_bool() == Some(true)
        && v["canceled"].as_bool() == Some(false)
        && files == ARCHIVE_PARTS as f64
        && (bytes - ARCHIVE_EXTRACT_BYTES).abs() < 1.0;
    let mut disk_ok = true;
    let mut disk_bytes = 0u64;
    for part in 0..ARCHIVE_PARTS {
        let p = dest.join(format!("part-{part}.bin"));
        match std::fs::metadata(&p) {
            Ok(m) => disk_bytes += m.len(),
            Err(_) => disk_ok = false,
        }
        if !verify_part(&p, part, ARCHIVE_PART_BYTES) {
            disk_ok = false;
        }
    }
    let no_parts = !has_part_files(&dest);
    sess.close();
    let _ = std::fs::remove_dir_all(&dest);
    let _ = std::fs::remove_dir_all(&local);
    let ok = reply_ok && disk_ok && no_parts && disk_bytes == ARCHIVE_EXTRACT_BYTES as u64;
    add(rows, ctx, run, sc.name, "extract_ms", "ms", ms, "EXTRACT <onegb.zip, 1 GiB in 4 stored files> to a folder from command to reply (source read through the OS cache first; destination writes + CRC check + final renames)");
    add(rows, ctx, run, sc.name, "extract_mb_s", "MB/s", if ms > 0.0 { ARCHIVE_EXTRACT_BYTES / MB / (ms / 1000.0) } else { 0.0 }, "extracted megabytes per second (1 GiB / extract_ms)");
    add(rows, ctx, run, sc.name, "extract_files", "files", files, "files written by the extraction (4 x 256 MiB)");
    add(rows, ctx, run, sc.name, "extract_bytes", "bytes", bytes, "bytes written by the extraction (1 GiB = 1,073,741,824)");
    add(rows, ctx, run, sc.name, "extract_ok", "bool", if ok { 1.0 } else { 0.0 }, "1 = reply ok, 4 files and 1 GiB reported, every part size and first/last 4 KiB block match, no .coredir-part file left");
    Ok(())
}

fn run_archive_corrupt(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let fx = ensure_fixtures()?;
    let local = temp_local("corrupt")?;
    let local_s = local.to_string_lossy().to_string();
    let mut sess = HelperSession::start_env(ctx.app, "archive-corrupt", &[("COREDIR_LOCAL_DIR", local_s.as_str())])?;
    let bad = fx.corrupt.to_string_lossy().to_string();
    let (v, _) = sess.send(&format!("OPEN {bad}"))?;
    let ms = num(&v, "ms")?;
    let err = v["error"].as_str().unwrap_or("");
    let shown = v["state"].as_str() == Some("error") && !err.is_empty();
    let (alive_v, _) = sess.send(&format!("OPEN {}", fx.tenk.to_string_lossy()))?;
    let alive = alive_v["state"].as_str() == Some("ready") && num(&alive_v, "rows")? == ARCHIVE_TENK_ROOT_ROWS;
    sess.close();
    let _ = std::fs::remove_dir_all(&local);
    let ok = shown && alive;
    add(rows, ctx, run, sc.name, "corrupt_ms", "ms", ms, "OPEN <corrupt.zip, 64 KiB garbage with a PK header> to the error reply in coredir.exe --stdio");
    add(rows, ctx, run, sc.name, "corrupt_ok", "bool", if ok { 1.0 } else { 0.0 }, "1 = error shown (state error, message present) and the next archive (tenk.zip, 101 rows) opens in the same window");
    Ok(())
}

fn dir_contains_bytes(dir: &Path, needle: &[u8]) -> bool {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if let Ok(data) = std::fs::read(&p) {
                if data.windows(needle.len()).any(|w| w == needle) {
                    return true;
                }
            }
        }
    }
    false
}

fn run_archive_checks(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let fx = ensure_fixtures()?;
    let local = temp_local("checks")?;
    let local_s = local.to_string_lossy().to_string();
    let mut sess = HelperSession::start_env(ctx.app, "archive-checks", &[("COREDIR_LOCAL_DIR", local_s.as_str())])?;
    let pid = sess.pid();
    let mut detail = String::new();

    // 1. Zip-slip: the unsafe entry is hidden in the list and extraction fails
    //    without writing anything outside the destination folder.
    let slip_dest = work_dir().join("slip-out");
    let escape = work_dir().join("escape.txt");
    let _ = std::fs::remove_dir_all(&slip_dest);
    let _ = std::fs::remove_file(&escape);
    let slip = fx.slip.to_string_lossy().to_string();
    let (sv, _) = sess.send(&format!("OPEN {slip}"))?;
    let (ss, _) = sess.send("STATUS")?;
    let slip_listed = sv["state"].as_str() == Some("ready")
        && num(&sv, "rows")? == 1.0
        && names(&ss, &["good.txt"])
        && !names(&ss, &["escape.txt"]);
    let (ev, _) = sess.send_timeout(&format!("EXTRACT {}", slip_dest.display()), 30_000)?;
    let slip_blocked = ev["ok"].as_bool() == Some(false)
        && ev["error"].as_str().unwrap_or("").contains("Unsafe path")
        && !escape.exists();
    if !(slip_listed && slip_blocked) {
        detail.push_str(&format!("zip-slip: listed {slip_listed}, blocked {slip_blocked} (reply {ev}); "));
    }
    let _ = std::fs::remove_dir_all(&slip_dest);

    // 2. Selection required: EXTRACT SEL with nothing selected is an error.
    let sel_dest = work_dir().join("sel-out");
    let _ = std::fs::remove_dir_all(&sel_dest);
    let (selv, _) = sess.send_timeout(&format!("EXTRACT SEL {}", sel_dest.display()), 30_000)?;
    let sel_ok = selv["ok"].as_bool() == Some(false)
        && selv["error"].as_str().unwrap_or("").to_ascii_lowercase().contains("select")
        && !sel_dest.exists();
    if !sel_ok {
        detail.push_str(&format!("selection check: {selv}; "));
    }

    // 3. Cancel in the middle of a 1 GiB extraction: canceled reply, temp files
    //    removed, destination smaller than the full 1 GiB. A second EXTRACT
    //    while the first runs is rejected (busy) and writes nothing.
    let cancel_dest = work_dir().join("cancel-out");
    let busy_dest = work_dir().join("busy-out");
    let _ = std::fs::remove_dir_all(&cancel_dest);
    let _ = std::fs::remove_dir_all(&busy_dest);
    let onegb = fx.onegb.to_string_lossy().to_string();
    let (ov, _) = sess.send(&format!("OPEN {onegb}"))?;
    let opened_onegb = ov["state"].as_str() == Some("ready");
    warm_file(&fx.onegb)?;
    sess.send_nowait(&format!("EXTRACT {}", cancel_dest.display()))?;
    std::thread::sleep(Duration::from_millis(15));
    sess.send_nowait(&format!("EXTRACT SEL {}", busy_dest.display()))?;
    std::thread::sleep(Duration::from_millis(10));
    sess.send_nowait("EXTRACTCANCEL")?;
    let mut extract_reply: Option<Value> = None;
    let mut busy_reply: Option<Value> = None;
    let mut cancel_status = false;
    for _ in 0..6 {
        let line = sess.recv(180_000)?;
        if line["kind"].as_str() == Some("extract") {
            if line["error"].as_str().unwrap_or("").contains("already running") {
                busy_reply = Some(line);
            } else {
                extract_reply = Some(line);
            }
        } else if line["kind"].as_str() == Some("status") {
            cancel_status = true;
        }
        if extract_reply.is_some() && busy_reply.is_some() && cancel_status {
            break;
        }
    }
    let busy_ok = busy_reply.as_ref().map_or(false, |r| r["ok"].as_bool() == Some(false)) && !busy_dest.exists();
    let cancel_bytes = cancel_dest_bytes(&cancel_dest);
    let cancel_ok = opened_onegb
        && extract_reply.as_ref().map_or(false, |r| {
            r["ok"].as_bool() == Some(true)
                && r["canceled"].as_bool() == Some(true)
                && r["running"].as_bool() == Some(false)
        })
        && !has_part_files(&cancel_dest)
        && cancel_bytes < ARCHIVE_EXTRACT_BYTES as u64;
    if !cancel_ok || !busy_ok {
        detail.push_str(&format!(
            "cancel/busy: status {cancel_status}, bytes {cancel_bytes}, busy ok {busy_ok} ({:?}), reply {:?}, temps {}; ",
            busy_reply,
            extract_reply,
            has_part_files(&cancel_dest)
        ));
    }
    let _ = std::fs::remove_dir_all(&cancel_dest);
    let _ = std::fs::remove_dir_all(&busy_dest);

    // 4. Open a file inside an archive: extracted to the private temp folder,
    //    content matches, and the folder is gone after the app exits.
    let (uv, _) = sess.send(&format!("OPEN {}\\unicode", fx.tenk.to_string_lossy()))?;
    let uni_open = uv["state"].as_str() == Some("ready");
    let (entv, _) = sess.send_timeout(&format!("OPENENTRY {UNICODE_NAME}"), 30_000)?;
    let temp_path = entv["path"].as_str().unwrap_or("").to_string();
    let content_ok = !temp_path.is_empty()
        && std::fs::read(&temp_path).map(|b| b == UNICODE_TEXT.as_bytes()).unwrap_or(false);
    let (st, _) = sess.send("STATUS")?;
    let reported = st["archive_open_temp"].as_str() == Some(temp_path.as_str());
    let inside_local = Path::new(&temp_path).starts_with(&local);
    if !(uni_open
        && entv["ok"].as_bool() == Some(true)
        && num(&entv, "files")? == 1.0
        && content_ok
        && reported
        && inside_local)
    {
        detail.push_str(&format!("open entry: open {uni_open}, reply {entv}, content {content_ok}, reported {reported}, inside local {inside_local}; "));
    }

    // 5. Password is kept in memory only: STATUS shows it is set, no file in
    //    the profile holds the password text after the window closes.
    let secret = "s3cret-pw-42";
    let (pv, _) = sess.send(&format!("ARCHIVEPASS {secret}"))?;
    let pw_flag = pv["archive_password_set"].as_bool() == Some(true);
    sess.close();
    let pw_leak = dir_contains_bytes(&local, secret.as_bytes());
    let temp_dir = Path::new(&temp_path).parent().and_then(|p| p.parent()).map(|p| p.to_path_buf());
    let temp_cleaned = temp_dir.map_or(false, |d| !d.exists()) && !Path::new(&temp_path).exists();
    let temp_root_gone = !local.join(format!("open-{pid}")).exists();
    if !(pw_flag && !pw_leak && temp_cleaned && temp_root_gone) {
        detail.push_str(&format!(
            "password/temp: flag {pw_flag}, leak {pw_leak}, temp cleaned {temp_cleaned}, root gone {temp_root_gone}; "
        ));
    }
    let _ = std::fs::remove_dir_all(&local);
    let ok = slip_listed && slip_blocked && sel_ok && cancel_ok && busy_ok && uni_open && content_ok && reported && inside_local && pw_flag && !pw_leak && temp_cleaned && temp_root_gone;
    let detail = if detail.is_empty() {
        "zip-slip rejected, EXTRACT SEL needs a selection, a second EXTRACT while running is rejected (busy), cancel leaves no temp files, OPENENTRY temp file cleaned on exit, password memory only".to_string()
    } else {
        detail
    };
    add(rows, ctx, run, sc.name, "checks_ok", "bool", if ok { 1.0 } else { 0.0 }, &format!("1 = {detail}"));
    Ok(())
}

fn cancel_dest_bytes(dir: &Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if let Ok(m) = p.metadata() {
                total += m.len();
            }
        }
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phase2d_constants_match_the_plan() {
        assert_eq!(ARCHIVE_OPEN_LIMIT_MS, 300.0);
        assert_eq!(ARCHIVE_EXTRACT_LIMIT_MS, 5_000.0);
        assert_eq!(ARCHIVE_CORRUPT_LIMIT_MS, 100.0);
        assert_eq!(ARCHIVE_MANAGER_RAM_MB, 35.0);
        assert_eq!(ARCHIVE_EXTRACT_BYTES as u64, ARCHIVE_PART_BYTES * ARCHIVE_PARTS as u64);
        let names: Vec<&str> = PHASE2D.iter().map(|s| s.name).collect();
        assert_eq!(names, ["archive-open", "archive-extract", "archive-corrupt", "archive-checks"]);
    }

    #[test]
    fn fixture_pattern_blocks_differ_by_part_and_index() {
        assert_eq!(pattern_byte(0, 0), 0);
        assert_eq!(pattern_byte(0, 4096), 1);
        assert_eq!(pattern_byte(1, 0), 37);
        assert_ne!(pattern_byte(0, 0), pattern_byte(0, 4096));
    }
}
