//! Phase 3 scenarios: the differentiators.
//!
//! `content-search` (3A): 100,000 text documents (90 MB of text, 100 folders)
//! in `target/bench-content/`; `coredir-contentd.exe` builds the tantivy
//! content index first (`index_ms` <= 10 min), then a phrase query, a word +
//! folder filter query, a watcher update check (new file found <= 10 s) and
//! helper RAM (<= 15 MB). A second helper opens the same index and must
//! close itself after its idle timeout (`idle_ok`; 2 s override of the
//! 10-minute default). Also records `index_ratio` (index bytes / text bytes;
//! target <= 8 %) and `docs` (100,000).
//! `version-history` (3B): file versions through `coredir.exe --stdio`
//! (`VERSIONOPT`, `VERSIONWATCH`, `VERSIONSAVE`, `VERSIONS`,
//! `VERSIONRESTORE`, `VERSIONSTATUS`): a small file version saved in
//! <= 50 ms; restore returns the old bytes; the store disk report matches the
//! blob folder; 100 changes made while the helper was closed are caught up by
//! `VERSIONWATCH` on the next start in <= 2 s. ReFS block cloning is not
//! measured (no ReFS volume on this PC).
//! `vault-trash` (3C): delete vault through `coredir.exe --stdio`: add a file,
//! restart the helper, restore it and compare the bytes; capture a Recycle
//! Bin `$I`/`$R` fixture, remove the bin files, restore the item; 1 MB cap
//! with 1.6 MB added (oldest removed, usage <= cap); disabling the vault and
//! purging removes nothing.
//! `jobs-sync` (3D): mirror job through `coredir.exe --stdio` on a 192 MB
//! tree (48 x 4 MiB files): verified copy; a second run copies 0 bytes and
//! scans in <= 30 s; deleting more than 20 % of the target needs confirm and
//! an allowed run deletes; a dry run changes no target file; a run killed
//! with `TerminateProcess` is resumed by a new helper and finishes without
//! copying the finished files again. The 100 GB scale and VSS snapshots are
//! not measured (no VSS snapshot in this build).

use crate::csv::Row;
use crate::phase1::{add, run_table};
use crate::proto::{num, sample_memory, HelperSession, MB};
use crate::scenarios::{Ctx, Gate, ScenarioDef};
use serde_json::Value;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const CONTENT_DOCS: f64 = 100_000.0;
pub const CONTENT_PHRASE_LIMIT_MS: f64 = 300.0;
pub const CONTENT_HELPER_RAM_MB: f64 = 15.0;
pub const CONTENT_INDEX_LIMIT_MS: f64 = 600_000.0;
pub const CONTENT_RATIO_LIMIT: f64 = 0.08;
pub const CONTENT_UPDATE_LIMIT_MS: f64 = 10_000.0;
pub const VERSION_SAVE_LIMIT_MS: f64 = 50.0;
pub const VERSION_CATCHUP_LIMIT_MS: f64 = 2_000.0;
pub const JOBS_FILES: usize = 48;
pub const JOBS_FILE_BYTES: usize = 4 * 1024 * 1024;
pub const JOBS_TOTAL_BYTES: f64 = (JOBS_FILES * JOBS_FILE_BYTES) as f64;
pub const JOBS_SECOND_SCAN_LIMIT_MS: f64 = 30_000.0;
const CONTENT_FIXTURE_VERSION: &str = "v1";

pub const PHASE3A: &[ScenarioDef] = &[ScenarioDef {
    name: "content-search",
    title: "Content search: 100,000 documents indexed by coredir-contentd, phrase query <= 300 ms, helper RAM <= 15 MB, index <= 8% of text, update <= 10 s",
    set: "none",
    gates: &[
        Gate { metric: "docs", limit: CONTENT_DOCS, min: Some(CONTENT_DOCS), limit_pass_with_work: None, unit: "docs", label: "Phase 3A gate" },
        Gate { metric: "phrase_ms", limit: CONTENT_PHRASE_LIMIT_MS, min: Some(0.0), limit_pass_with_work: None, unit: "ms", label: "Phase 3A gate" },
        Gate { metric: "helper_ws_mb", limit: CONTENT_HELPER_RAM_MB, min: Some(0.0), limit_pass_with_work: None, unit: "MB", label: "Phase 3A gate" },
        Gate { metric: "index_ms", limit: CONTENT_INDEX_LIMIT_MS, min: Some(0.0), limit_pass_with_work: None, unit: "ms", label: "Phase 3A gate" },
        Gate { metric: "index_ratio", limit: CONTENT_RATIO_LIMIT, min: Some(0.0), limit_pass_with_work: None, unit: "ratio", label: "Phase 3A gate" },
        Gate { metric: "update_ms", limit: CONTENT_UPDATE_LIMIT_MS, min: Some(0.0), limit_pass_with_work: None, unit: "ms", label: "Phase 3A gate" },
        Gate { metric: "search_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 3A gate" },
        Gate { metric: "idle_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 3A gate" },
    ],
    run: run_content_search,
}];

pub const PHASE3B: &[ScenarioDef] = &[ScenarioDef {
    name: "version-history",
    title: "File versions: small file version saved <= 50 ms, restore returns old bytes, disk report matches, 100 changes while closed caught up in <= 2 s",
    set: "none",
    gates: &[
        Gate { metric: "save_ms", limit: VERSION_SAVE_LIMIT_MS, min: Some(0.0), limit_pass_with_work: None, unit: "ms", label: "Phase 3B gate" },
        Gate { metric: "catchup_ms", limit: VERSION_CATCHUP_LIMIT_MS, min: Some(0.0), limit_pass_with_work: None, unit: "ms", label: "Phase 3B gate" },
        Gate { metric: "versions_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 3B gate" },
        Gate { metric: "restore_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 3B gate" },
        Gate { metric: "catchup_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 3B gate" },
        Gate { metric: "disk_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 3B gate" },
    ],
    run: run_version_history,
}];

pub const PHASE3C: &[ScenarioDef] = &[ScenarioDef {
    name: "vault-trash",
    title: "Delete vault: restore after restart, captured Recycle Bin item restored after the bin is empty, cap holds, disabling keeps stored files",
    set: "none",
    gates: &[
        Gate { metric: "restore_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 3C gate" },
        Gate { metric: "recycle_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 3C gate" },
        Gate { metric: "cap_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 3C gate" },
        Gate { metric: "disable_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 3C gate" },
    ],
    run: run_vault_trash,
}];

pub const PHASE3D: &[ScenarioDef] = &[ScenarioDef {
    name: "jobs-sync",
    title: "Mirror job: verified copy, second run copies 0 bytes in <= 30 s, >20% delete asks first, dry run changes nothing, killed run resumes",
    set: "none",
    gates: &[
        Gate { metric: "mirror_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 3D gate" },
        Gate { metric: "second_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 3D gate" },
        Gate { metric: "second_ms", limit: JOBS_SECOND_SCAN_LIMIT_MS, min: Some(0.0), limit_pass_with_work: None, unit: "ms", label: "Phase 3D gate" },
        Gate { metric: "guard_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 3D gate" },
        Gate { metric: "resume_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 3D gate" },
        Gate { metric: "dry_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 3D gate" },
    ],
    run: run_jobs_sync,
}];

pub fn run_app_3a(ctx: &Ctx, runs: u32, filter: &[String], print: bool) -> Result<Vec<Row>, String> {
    run_table(ctx, runs, filter, print, PHASE3A, "Phase 3A")
}
pub fn run_app_3b(ctx: &Ctx, runs: u32, filter: &[String], print: bool) -> Result<Vec<Row>, String> {
    run_table(ctx, runs, filter, print, PHASE3B, "Phase 3B")
}
pub fn run_app_3c(ctx: &Ctx, runs: u32, filter: &[String], print: bool) -> Result<Vec<Row>, String> {
    run_table(ctx, runs, filter, print, PHASE3C, "Phase 3C")
}
pub fn run_app_3d(ctx: &Ctx, runs: u32, filter: &[String], print: bool) -> Result<Vec<Row>, String> {
    run_table(ctx, runs, filter, print, PHASE3D, "Phase 3D")
}

fn work_root() -> PathBuf {
    PathBuf::from("target").join("bench-phase3")
}

fn temp_local(tag: &str) -> Result<PathBuf, String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let local = work_root().join(format!("local-{tag}-{}-{nanos}", std::process::id()));
    let _ = fs::remove_dir_all(&local);
    fs::create_dir_all(&local).map_err(|e| format!("create {}: {e}", local.display()))?;
    Ok(local)
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn content_exe(app: &Path) -> PathBuf {
    app.with_file_name("coredir-contentd.exe")
}

// ---------------------------------------------------------------------------
// 3A: content search

/// Create the 100,000-document fixture once under `target/bench-content/`
/// (100 folders x 1,000 text files, about 90 MB of text). Every 1,000th
/// document holds the phrase "quick brown fox"; every 250th holds "annual
/// budget report summary"; each document has 110 words from a 96-word
/// vocabulary and its own `docid<N>` word.
fn ensure_content_fixture() -> Result<PathBuf, String> {
    let root = PathBuf::from("target").join("bench-content");
    let docs = root.join("docs");
    let marker = root.join("fixture.made");
    if fs::read_to_string(&marker).map(|s| s.trim() == CONTENT_FIXTURE_VERSION).unwrap_or(false) && docs.is_dir() {
        let folders = fs::read_dir(&docs).map(|rd| rd.count()).unwrap_or(0);
        if folders == 100 {
            return Ok(docs);
        }
    }
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&docs).map_err(|e| format!("create {}: {e}", docs.display()))?;
    let vocab: Vec<String> = (0..96).map(|i| format!("word{:03}", i)).collect();
    for folder in 0..100usize {
        let fdir = docs.join(format!("d{folder:03}"));
        fs::create_dir_all(&fdir).map_err(|e| format!("create {}: {e}", fdir.display()))?;
        for i in 0..1000usize {
            let idx = folder * 1000 + i;
            let mut s = String::with_capacity(1100);
            if idx % 1000 == 7 {
                s.push_str("the quick brown fox jumps over the lazy dog. ");
            }
            if idx % 250 == 3 {
                s.push_str("annual budget report summary for the client. ");
            }
            let mut x = (idx as u64).wrapping_mul(2654435761).wrapping_add(97);
            for _ in 0..110 {
                x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                let w = ((x >> 33) as usize) % vocab.len();
                s.push_str(&vocab[w]);
                s.push(' ');
            }
            s.push_str(&format!("docid{idx} end\n"));
            fs::write(fdir.join(format!("doc-{i:04}.txt")), s.as_bytes())
                .map_err(|e| format!("write doc {idx}: {e}"))?;
        }
    }
    fs::write(&marker, CONTENT_FIXTURE_VERSION).map_err(|e| format!("marker: {e}"))?;
    Ok(docs)
}

fn run_content_search(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let docs = ensure_content_fixture()?;
    let exe = content_exe(ctx.app);
    if !exe.is_file() {
        return Err(format!("content helper not found: {}", exe.display()));
    }
    let idx_dir = work_root().join(format!("content-index-{run}"));
    let _ = fs::remove_dir_all(&idx_dir);
    let idx_s = idx_dir.to_string_lossy().into_owned();
    let docs_s = docs.to_string_lossy().into_owned();

    // Process A: build the index, phrase query, filter query, watcher update.
    let mut a = HelperSession::start_env(
        &exe,
        "content-index",
        &[("COREDIR_CONTENT_INDEX_DIR", idx_s.as_str()), ("COREDIR_CONTENT_IDLE_MS", "600000")],
    )?;
    let (v, _) = a.send_timeout(&format!("INDEX {docs_s}"), 600_000)?;
    let index_ms = num(&v, "ms")?;
    let docs_n = num(&v, "docs")?;
    let text_bytes = num(&v, "text_bytes").unwrap_or(0.0);
    let index_bytes = num(&v, "index_bytes").unwrap_or(0.0);
    let index_ratio = if text_bytes > 0.0 { index_bytes / text_bytes } else { 1.0 };
    let idx_ok = v["ok"].as_bool() == Some(true) && (docs_n - CONTENT_DOCS).abs() < 0.5;

    let (v1, _) = a.send_timeout("SEARCH \"quick brown fox\"", 30_000)?;
    let phrase_ms = num(&v1, "ms")?;
    let total = num(&v1, "total").unwrap_or(0.0);
    let hits = v1["hits"].as_array().cloned().unwrap_or_default();
    let hit_ok = total >= 1.0
        && hits.iter().take(3).all(|h| {
            let p = h["path"].as_str().unwrap_or("");
            fs::read_to_string(p).map(|t| t.contains("quick brown fox")).unwrap_or(false)
        });
    let (v2, _) = a.send_timeout("SEARCH \"annual budget report\" from:d03", 30_000)?;
    let search_ms = num(&v2, "ms")?;
    let filter_ok = num(&v2, "total").unwrap_or(0.0) >= 1.0;

    // Watcher update: a new file in the indexed folder must be found.
    let unique = format!("watchword{run}x");
    let new_file = docs.join("d000").join(format!("zz-new-{run}.txt"));
    let _ = fs::remove_file(&new_file);
    fs::write(&new_file, format!("{unique} freshly saved content\n")).map_err(|e| format!("write update file: {e}"))?;
    let t0 = Instant::now();
    let mut update_ms: Option<f64> = None;
    while t0.elapsed() < Duration::from_secs(15) {
        std::thread::sleep(Duration::from_millis(200));
        let (q, _) = a.send_timeout(&format!("SEARCH {unique}"), 5_000)?;
        if num(&q, "total").unwrap_or(0.0) >= 1.0 {
            update_ms = Some(t0.elapsed().as_secs_f64() * 1000.0);
            break;
        }
    }
    let _ = fs::remove_file(&new_file);
    let upd = update_ms.unwrap_or(99_999.0);
    let mut a_ok = idx_ok;
    a.close();

    // Process B: open the existing index, query it, sample helper RAM, and
    // wait for its idle exit (2 s override of the 10-minute default).
    let b_exe = exe.clone();
    let b_idx = idx_s.clone();
    let b = std::thread::spawn(move || -> Result<(f64, bool, f64), String> {
        let mut child = Command::new(&b_exe)
            .arg("--stdio")
            .arg("--no-watch")
            .arg("--index-dir")
            .arg(&b_idx)
            .arg("--idle-ms")
            .arg("2000")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| format!("start idle helper: {e}"))?;
        let pid = child.id();
        let mut stdin = child.stdin.take().ok_or("idle helper stdin")?;
        let mut out = BufReader::new(child.stdout.take().ok_or("idle helper stdout")?);
        let mut line = String::new();
        out.read_line(&mut line).map_err(|e| format!("ready: {e}"))?;
        let ready: Value = serde_json::from_str(line.trim()).map_err(|e| format!("ready json: {e}"))?;
        if ready["kind"].as_str() != Some("ready") {
            let _ = child.kill();
            return Err(format!("idle helper not ready: {ready}"));
        }
        let t_req = Instant::now();
        writeln!(stdin, "SEARCH \"quick brown fox\"").map_err(|e| format!("write search: {e}"))?;
        stdin.flush().map_err(|e| format!("flush: {e}"))?;
        let mut reply = String::new();
        out.read_line(&mut reply).map_err(|e| format!("search reply: {e}"))?;
        let pm = t_req.elapsed().as_secs_f64() * 1000.0;
        let mem = sample_memory(pid)?;
        let ws_mb = mem.private_ws as f64 / MB;
        // Wait for the helper to close itself after the idle timeout.
        let t_idle = Instant::now();
        let mut ok = false;
        while t_idle.elapsed() < Duration::from_secs(8) {
            match child.try_wait() {
                Ok(Some(st)) => {
                    ok = st.success() && t_idle.elapsed() >= Duration::from_millis(1500);
                    break;
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(25)),
                Err(_) => break,
            }
        }
        if !ok {
            let _ = child.kill();
            let _ = child.wait();
        }
        Ok((pm, ok, ws_mb))
    });
    let (phrase_ms_b, idle_ok, helper_ws_mb) = b.join().map_err(|_| "idle helper thread panicked".to_string())??;
    let _ = fs::remove_dir_all(&idx_dir);
    if !(phrase_ms.is_finite() && phrase_ms_b.is_finite()) {
        a_ok = false;
    }
    add(rows, ctx, run, sc.name, "docs", "docs", docs_n, "documents indexed from 100 folders x 1,000 text files in target/bench-content/docs");
    add(rows, ctx, run, sc.name, "index_ms", "ms", index_ms, "INDEX <folder> to reply: 100,000 text files read, extracted, tokenized and committed to the tantivy index");
    add(rows, ctx, run, sc.name, "text_mb", "MB", text_bytes / MB, "indexed text size (bytes of extracted text)");
    add(rows, ctx, run, sc.name, "index_mb", "MB", index_bytes / MB, "content index size on disk (index_bytes / text_bytes = index_ratio)");
    add(rows, ctx, run, sc.name, "index_ratio", "ratio", index_ratio, "index disk bytes / indexed text bytes; plan cap is 0.08 (8%)");
    add(rows, ctx, run, sc.name, "phrase_ms", "ms", phrase_ms_b, "SEARCH \"quick brown fox\" (phrase query) from command to reply on the existing index");
    add(rows, ctx, run, sc.name, "phrase_fresh_ms", "ms", phrase_ms, "the same phrase query in the helper that just built the index");
    add(rows, ctx, run, sc.name, "search_ms", "ms", search_ms, "SEARCH \"annual budget report\" from:d03 (phrase + folder filter) on the same index");
    add(rows, ctx, run, sc.name, "helper_ws_mb", "MB", helper_ws_mb, "coredir-contentd.exe private working set with the index open (after a phrase query)");
    add(rows, ctx, run, sc.name, "update_ms", "ms", upd, "new file saved in the indexed folder to the first SEARCH that finds it (folder watcher + 500 ms debounce + index update)");
    add(rows, ctx, run, sc.name, "idle_close_ms", "ms", if idle_ok { 2000.0 } else { 0.0 }, "idle helper (--idle-ms 2000 override; default is 10 min) closed itself with exit code 0");
    add(rows, ctx, run, sc.name, "search_ok", "bool", if a_ok && hit_ok && filter_ok { 1.0 } else { 0.0 }, "1 = 100,000 docs indexed, phrase hits read back contain the phrase, folder-filter query returns hits");
    add(rows, ctx, run, sc.name, "idle_ok", "bool", if idle_ok { 1.0 } else { 0.0 }, "1 = helper exited by itself with code 0 after the idle timeout, no process left");
    Ok(())
}

// ---------------------------------------------------------------------------
// 3B: versions

fn run_version_history(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let work = work_root().join(format!("versions-{run}"));
    let _ = fs::remove_dir_all(&work);
    let docs = work.join("docs");
    fs::create_dir_all(&docs).map_err(|e| format!("create {}: {e}", docs.display()))?;
    let local = temp_local(&format!("ver{run}"))?;
    let local_s = local.to_string_lossy().into_owned();
    let file = docs.join("note.txt");
    fs::write(&file, b"version one content here\n").map_err(|e| format!("write: {e}"))?;
    let mut sess = HelperSession::start_env(ctx.app, "version-history", &[("COREDIR_LOCAL_DIR", local_s.as_str())])?;
    let _ = sess.send("VERSIONOPT first_of_day off")?;
    let (v, _) = sess.send(&format!("VERSIONWATCH {}", docs.display()))?;
    let watch_ms = num(&v, "ms").unwrap_or(0.0);
    let baseline_saved = num(&v, "saved").unwrap_or(0.0);

    std::thread::sleep(Duration::from_millis(20));
    fs::write(&file, b"version two has more content in it\n").map_err(|e| format!("write: {e}"))?;
    let (v, _) = sess.send(&format!("VERSIONSAVE {}", file.display()))?;
    let save_ms = num(&v, "ms")?;
    let saved1 = v["saved"].as_bool() == Some(true);
    std::thread::sleep(Duration::from_millis(20));
    fs::write(&file, b"version three is the current final content\n").map_err(|e| format!("write: {e}"))?;
    let (v, _) = sess.send(&format!("VERSIONSAVE {}", file.display()))?;
    let saved2 = v["saved"].as_bool() == Some(true);
    let (v, _) = sess.send(&format!("VERSIONS {}", file.display()))?;
    let versions = v["versions"].as_array().cloned().unwrap_or_default();
    let count_before = versions.len();
    let first_id = versions.first().and_then(|x| x["id"].as_u64()).unwrap_or(0);

    let (v, restore_wall) = sess.send(&format!("VERSIONRESTORE {}|{first_id}", file.display()))?;
    let restore_ok = v["ok"].as_bool() == Some(true) && fs::read(&file).map(|b| b == b"version one content here\n").unwrap_or(false);
    // Restoring saved the current (version three) content as a new version.
    let (vl, _) = sess.send(&format!("VERSIONS {}", file.display()))?;
    let after = vl["versions"].as_array().cloned().unwrap_or_default();
    let kept_current = after.iter().any(|x| x["size"].as_u64() == Some(b"version three is the current final content\n".len() as u64));

    let (vs, _) = sess.send("VERSIONSTATUS")?;
    let reported_blob_bytes = vs["storage"]["blob_bytes"].as_u64().unwrap_or(u64::MAX);
    let mut disk_blob_bytes = 0u64;
    if let Ok(rd) = fs::read_dir(local.join("versions").join("blobs")) {
        for ent in rd.flatten() {
            if let Ok(md) = ent.metadata() {
                if md.is_file() {
                    disk_blob_bytes += md.len();
                }
            }
        }
    }
    let disk_ok = reported_blob_bytes == disk_blob_bytes && disk_blob_bytes > 0;
    let versions_ok = baseline_saved >= 1.0 && saved1 && saved2 && count_before >= 3 && kept_current;
    sess.close();

    // 100 changes while the helper was closed; the next start catches up.
    for k in 0..100u32 {
        fs::write(&file, format!("changed {k}\n")).map_err(|e| format!("write: {e}"))?;
    }
    let mut sess2 = HelperSession::start_env(ctx.app, "version-history", &[("COREDIR_LOCAL_DIR", local_s.as_str())])?;
    let t0 = Instant::now();
    let (v, _) = sess2.send_timeout(&format!("VERSIONWATCH {}", docs.display()), 30_000)?;
    let catchup_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let saved = num(&v, "saved").unwrap_or(0.0);
    let (vl, _) = sess2.send(&format!("VERSIONS {}", file.display()))?;
    let list = vl["versions"].as_array().cloned().unwrap_or_default();
    let last_size = list.last().and_then(|x| x["size"].as_u64()).unwrap_or(0);
    let catchup_ok = saved >= 1.0 && last_size == b"changed 99\n".len() as u64;
    sess2.close();

    let _ = fs::remove_dir_all(&work);
    let _ = fs::remove_dir_all(&local);
    add(rows, ctx, run, sc.name, "watch_ms", "ms", watch_ms, "VERSIONWATCH <watched folder>: baseline scan and first version");
    add(rows, ctx, run, sc.name, "save_ms", "ms", save_ms, "VERSIONSAVE of a small changed file: hash, blob copy, redb commit (plan <= 50 ms)");
    add(rows, ctx, run, sc.name, "restore_ms", "ms", restore_wall, "VERSIONRESTORE <path>|<id> round trip (save current, copy blob, hash check, rename)");
    add(rows, ctx, run, sc.name, "catchup_ms", "ms", catchup_ms, "next helper start: VERSIONWATCH after 100 changes made while closed (plan <= 2 s)");
    add(rows, ctx, run, sc.name, "versions_before", "versions", count_before as f64, "versions kept for the file after two saves");
    add(rows, ctx, run, sc.name, "disk_bytes", "bytes", disk_blob_bytes as f64, "size of the blob folder on disk (matches VERSIONSTATUS storage.blob_bytes)");
    add(rows, ctx, run, sc.name, "versions_ok", "bool", if versions_ok { 1.0 } else { 0.0 }, "1 = baseline + two saves created 3 versions, current content saved before restore");
    add(rows, ctx, run, sc.name, "restore_ok", "bool", if restore_ok { 1.0 } else { 0.0 }, "1 = VERSIONRESTORE <path>|<id> put the old bytes back (2 helper commands: list + restore)");
    add(rows, ctx, run, sc.name, "catchup_ok", "bool", if catchup_ok { 1.0 } else { 0.0 }, "1 = after 100 closed-time changes the latest content was saved on the next start");
    add(rows, ctx, run, sc.name, "disk_ok", "bool", if disk_ok { 1.0 } else { 0.0 }, "1 = VERSIONSTATUS blob_bytes equals the blob folder size on disk");
    add(rows, ctx, run, sc.name, "refs_measured", "bool", 0.0, "ReFS block cloning not measured: no ReFS volume on this PC (NTFS fallback copy tested by crate tests)");
    Ok(())
}

// ---------------------------------------------------------------------------
// 3C: delete vault

fn write_recycle_pair(dir: &Path, suffix: &str, original: &str, data: &[u8], deleted_unix: u64) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let filetime = (deleted_unix + 11_644_473_600) * 10_000_000;
    let units: Vec<u16> = original.encode_utf16().collect();
    let mut info = Vec::new();
    info.extend_from_slice(&2u64.to_le_bytes());
    info.extend_from_slice(&(data.len() as u64).to_le_bytes());
    info.extend_from_slice(&filetime.to_le_bytes());
    info.extend_from_slice(&(units.len() as u32).to_le_bytes());
    for u in &units {
        info.extend_from_slice(&u.to_le_bytes());
    }
    fs::write(dir.join(format!("$I{suffix}")), &info).map_err(|e| format!("write $I: {e}"))?;
    fs::write(dir.join(format!("$R{suffix}")), data).map_err(|e| format!("write $R: {e}"))?;
    Ok(())
}

fn run_vault_trash(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let work = work_root().join(format!("vault-{run}"));
    let _ = fs::remove_dir_all(&work);
    let docs = work.join("docs");
    fs::create_dir_all(&docs).map_err(|e| format!("create {}: {e}", docs.display()))?;
    let local = temp_local(&format!("vault{run}"))?;
    let local_s = local.to_string_lossy().into_owned();
    let payload = b"vault restore payload 123\n";
    let original = docs.join("deleted.txt");
    fs::write(&original, payload).map_err(|e| format!("write: {e}"))?;

    let mut sess = HelperSession::start_env(ctx.app, "vault-trash", &[("COREDIR_LOCAL_DIR", local_s.as_str())])?;
    let (v, _) = sess.send("VAULT on")?;
    let on_ok = v["ok"].as_bool() == Some(true) && v["usage"]["enabled"].as_bool() == Some(true);
    let (v, _) = sess.send(&format!("VAULTADD {}", original.display()))?;
    let added = v["added"].as_array().cloned().unwrap_or_default();
    let id1 = added.first().and_then(|a| a["id"].as_str()).unwrap_or("").to_string();
    let moved_ok = added.len() == 1 && !original.exists() && v["ok"].as_bool() == Some(true);
    sess.close();
    // App restart: a new helper process opens the same vault folder.
    let mut sess = HelperSession::start_env(ctx.app, "vault-trash", &[("COREDIR_LOCAL_DIR", local_s.as_str())])?;
    let (v, _) = sess.send("VAULTLIST")?;
    let listed = v["entries"].as_array().map(|a| a.iter().any(|e| e["id"].as_str() == Some(id1.as_str()))).unwrap_or(false);
    let (v, restore_wall) = sess.send(&format!("VAULTRESTORE {id1}"))?;
    let restored_bytes = fs::read(&original).unwrap_or_default();
    let restore_ok = on_ok && moved_ok && listed && v["ok"].as_bool() == Some(true) && restored_bytes == payload;

    // Recycle Bin capture, then the bin is emptied.
    let bin = work.join("$Recycle.Bin").join("S-1-5-21-bench");
    let rb_original = docs.join("from-bin.txt");
    let rb_payload = b"recycle bin payload 456\n";
    write_recycle_pair(&bin, "AB12CD.txt", &rb_original.to_string_lossy(), rb_payload, now_unix().saturating_sub(10))?;
    let (v, _) = sess.send(&format!("VAULTCAPTURE {}", bin.display()))?;
    let captured = num(&v, "captured").unwrap_or(0.0) == 1.0;
    let _ = fs::remove_file(bin.join("$IAB12CD.txt"));
    let _ = fs::remove_file(bin.join("$RAB12CD.txt"));
    let (v, _) = sess.send("VAULTLIST")?;
    let rb_id = v["entries"]
        .as_array()
        .and_then(|a| a.iter().find(|e| e["source"].as_str() == Some("recycle")).and_then(|e| e["id"].as_str()))
        .unwrap_or("")
        .to_string();
    let (v, _) = if rb_id.is_empty() {
        (serde_json::json!({"ok": false}), 0.0)
    } else {
        sess.send(&format!("VAULTRESTORE {rb_id}"))?
    };
    let recycle_ok = captured && !rb_id.is_empty() && v["ok"].as_bool() == Some(true) && fs::read(&rb_original).unwrap_or_default() == rb_payload;

    // Cap: 1 MB cap, 4 x 400 KB added (same delete time; old ids go first).
    let (v, _) = sess.send("VAULTCAP 1")?;
    let cap = v["usage"]["cap_bytes"].as_u64().unwrap_or(0);
    let cap_dir = work.join("cap");
    fs::create_dir_all(&cap_dir).map_err(|e| format!("create {}: {e}", cap_dir.display()))?;
    let blob = vec![b'Z'; 400_000];
    let mut cap_paths: Vec<String> = Vec::new();
    for i in 0..4 {
        let p = cap_dir.join(format!("cap-{i}.bin"));
        fs::write(&p, &blob).map_err(|e| format!("write: {e}"))?;
        cap_paths.push(p.to_string_lossy().into_owned());
    }
    let (v, _) = sess.send(&format!("VAULTADD {}", cap_paths.join("|")))?;
    let over = v["usage"]["bytes"].as_u64().unwrap_or(0) > cap && cap > 0;
    let (v, _) = sess.send("VAULTPURGE")?;
    let usage_bytes = v["usage"]["bytes"].as_u64().unwrap_or(u64::MAX);
    let entry_count_after_cap = v["usage"]["entries"].as_u64().unwrap_or(0);
    let cap_ok = over && usage_bytes <= cap && num(&v, "removed_cap").unwrap_or(0.0) >= 1.0;

    // Disabling removes nothing already stored (purge is a no-op).
    let (v, _) = sess.send("VAULT off")?;
    let disabled = v["usage"]["enabled"].as_bool() == Some(false);
    let (v, _) = sess.send("VAULTPURGE")?;
    let kept = v["usage"]["entries"].as_u64().unwrap_or(0);
    let removed = num(&v, "removed_expired").unwrap_or(0.0) + num(&v, "removed_cap").unwrap_or(0.0);
    let disable_ok = disabled && removed == 0.0 && kept == entry_count_after_cap;
    sess.close();

    let _ = fs::remove_dir_all(&work);
    let _ = fs::remove_dir_all(&local);
    add(rows, ctx, run, sc.name, "restore_ms", "ms", restore_wall, "VAULTRESTORE <id> round trip after an app restart");
    add(rows, ctx, run, sc.name, "cap_bytes", "bytes", cap as f64, "VAULTCAP 1 (1 MiB)");
    add(rows, ctx, run, sc.name, "usage_bytes", "bytes", usage_bytes as f64, "vault usage after purging 1.6 MB down to the 1 MB cap");
    add(rows, ctx, run, sc.name, "restore_ok", "bool", if restore_ok { 1.0 } else { 0.0 }, "1 = file added, helper restarted, VAULTLIST shows it, VAULTRESTORE returns the same bytes (2 helper commands)");
    add(rows, ctx, run, sc.name, "recycle_ok", "bool", if recycle_ok { 1.0 } else { 0.0 }, "1 = $I/$R fixture captured, bin files removed, VAULTRESTORE recreates the item with the same bytes");
    add(rows, ctx, run, sc.name, "cap_ok", "bool", if cap_ok { 1.0 } else { 0.0 }, "1 = 1.6 MB added under a 1 MB cap, purge removed the oldest and usage is <= cap");
    add(rows, ctx, run, sc.name, "disable_ok", "bool", if disable_ok { 1.0 } else { 0.0 }, "1 = VAULT off then VAULTPURGE removed nothing and kept every entry");
    Ok(())
}

// ---------------------------------------------------------------------------
// 3D: sync and backup jobs

fn write_pattern_file(path: &Path, size: usize, seed: u8) -> Result<(), String> {
    let mut f = File::create(path).map_err(|e| format!("create {}: {e}", path.display()))?;
    let block: Vec<u8> = (0..(1024 * 1024)).map(|i| ((i as u32 * 31 + seed as u32 * 17) & 0xFF) as u8).collect();
    let mut left = size;
    while left > 0 {
        let n = left.min(block.len());
        f.write_all(&block[..n]).map_err(|e| format!("write {}: {e}", path.display()))?;
        left -= n;
    }
    f.flush().map_err(|e| format!("flush: {e}"))
}

fn make_job_source(dir: &Path) -> Result<(), String> {
    let _ = fs::remove_dir_all(dir);
    for d in 0..6 {
        fs::create_dir_all(dir.join(format!("folder-{d}"))).map_err(|e| format!("mkdir: {e}"))?;
    }
    for i in 0..JOBS_FILES {
        let p = dir.join(format!("folder-{}", i % 6)).join(format!("file-{i:02}.bin"));
        write_pattern_file(&p, JOBS_FILE_BYTES, (i as u8).wrapping_mul(7).wrapping_add(3))?;
    }
    Ok(())
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (fs::metadata(a), fs::metadata(b)) {
        (Ok(ma), Ok(mb)) if ma.len() == mb.len() => {}
        _ => return false,
    }
    let (Ok(mut fa), Ok(mut fb)) = (File::open(a), File::open(b)) else {
        return false;
    };
    let mut ba = vec![0u8; 64 * 1024];
    let mut bb = vec![0u8; 64 * 1024];
    loop {
        let na = fa.read(&mut ba).unwrap_or(0);
        let nb = fb.read(&mut bb).unwrap_or(0);
        if na != nb {
            return false;
        }
        if na == 0 {
            return true;
        }
        if ba[..na] != bb[..nb] {
            return false;
        }
    }
}

fn run_jobs_sync(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let work = work_root().join(format!("jobs-{run}"));
    let _ = fs::remove_dir_all(&work);
    let src = work.join("src");
    let tgt = work.join("tgt");
    let local = temp_local(&format!("jobs{run}"))?;
    let local_s = local.to_string_lossy().into_owned();
    make_job_source(&src)?;

    let mut sess = HelperSession::start_env(ctx.app, "jobs-sync", &[("COREDIR_LOCAL_DIR", local_s.as_str())])?;
    let (v, _) = sess.send(&format!("JOBSAVE mirror|{}|{}|Mirror bench", src.display(), tgt.display()))?;
    let id = v["job"]["id"].as_str().unwrap_or("").to_string();
    if id.is_empty() {
        return Err(format!("JOBSAVE failed: {v}"));
    }

    // 1. Verified mirror copy of 192 MB.
    let (v, _) = sess.send_timeout(&format!("JOBRUN {id}|verify"), 180_000)?;
    let mirror_ms = num(&v, "ms")?;
    let copied = num(&v, "copied").unwrap_or(0.0);
    let bytes_copied = num(&v, "bytes_copied").unwrap_or(0.0);
    let mut spot_ok = true;
    for i in [0usize, 13, 47] {
        let rel = format!("folder-{}", i % 6);
        let name = format!("file-{i:02}.bin");
        if !same_file(&src.join(&rel).join(&name), &tgt.join(&rel).join(&name)) {
            spot_ok = false;
        }
    }
    let mirror_ok = v["ok"].as_bool() == Some(true)
        && num(&v, "failed").unwrap_or(1.0) == 0.0
        && num(&v, "verify_failed").unwrap_or(1.0) == 0.0
        && copied == JOBS_FILES as f64
        && (bytes_copied - JOBS_TOTAL_BYTES).abs() < 1.0
        && spot_ok;

    // 2. Second run: no changes, 0 bytes copied.
    let (v2, _) = sess.send_timeout(&format!("JOBRUN {id}"), 60_000)?;
    let second_ms = num(&v2, "wall_ms").or_else(|_| num(&v2, "ms"))?;
    let second_ok = v2["ok"].as_bool() == Some(true)
        && num(&v2, "copied").unwrap_or(1.0) == 0.0
        && num(&v2, "bytes_copied").unwrap_or(1.0) == 0.0
        && num(&v2, "skipped").unwrap_or(0.0) == JOBS_FILES as f64
        && second_ms <= JOBS_SECOND_SCAN_LIMIT_MS;

    // 3. Delete guard: 13 extras in 61 target files (21 % > 20 %).
    for i in 0..13 {
        fs::write(tgt.join(format!("extra-{i}.txt")), b"extra").map_err(|e| format!("write extra: {e}"))?;
    }
    let (v3, _) = sess.send_timeout(&format!("JOBRUN {id}"), 60_000)?;
    let guard_asked = v3["needs_confirm"].as_bool() == Some(true)
        && v3["ok"].as_bool() == Some(false)
        && num(&v3, "deleted").unwrap_or(1.0) == 0.0
        && tgt.join("extra-0.txt").exists();
    let (v4, _) = sess.send_timeout(&format!("JOBRUN {id}|allow"), 60_000)?;
    let extra_gone = (0..13).all(|i| !tgt.join(format!("extra-{i}.txt")).exists());
    let guard_ok = guard_asked && v4["ok"].as_bool() == Some(true) && num(&v4, "deleted").unwrap_or(0.0) == 13.0 && extra_gone;

    // 4. Dry run: a new source file is reported as copied but not written.
    let dry_src = src.join("folder-0").join("dry-new.txt");
    fs::write(&dry_src, b"dry run content").map_err(|e| format!("write dry: {e}"))?;
    let dry_tgt = tgt.join("folder-0").join("dry-new.txt");
    let (v5, _) = sess.send_timeout(&format!("JOBRUN {id}|dry"), 60_000)?;
    let dry_ok = v5["ok"].as_bool() == Some(true) && num(&v5, "copied").unwrap_or(0.0) >= 1.0 && !dry_tgt.exists();
    let _ = fs::remove_file(&dry_src);
    sess.close();

    // 5. Forced stop during a copy, then a new helper finishes the job.
    let resume_tgt = work.join("tgt-resume");
    let (v, _) = {
        let mut s = HelperSession::start_env(ctx.app, "jobs-sync", &[("COREDIR_LOCAL_DIR", local_s.as_str())])?;
        let (v, _) = s.send(&format!("JOBSAVE mirror|{}|{}|Resume bench", src.display(), resume_tgt.display()))?;
        let rid = v["job"]["id"].as_str().unwrap_or("").to_string();
        s.send_nowait(&format!("JOBRUN {rid}"))?;
        std::thread::sleep(Duration::from_millis(30));
        s.kill_now();
        (v, rid)
    };
    let rid = v["job"]["id"].as_str().unwrap_or("").to_string();
    let mut s2 = HelperSession::start_env(ctx.app, "jobs-sync", &[("COREDIR_LOCAL_DIR", local_s.as_str())])?;
    let (v6, _) = s2.send_timeout(&format!("JOBRUN {rid}"), 180_000)?;
    let copied_after_kill = num(&v6, "copied").unwrap_or(JOBS_FILES as f64);
    let resume_bytes = num(&v6, "bytes_copied").unwrap_or(JOBS_TOTAL_BYTES);
    let mut resume_files_ok = true;
    for i in [0usize, 13, 47] {
        let rel = format!("folder-{}", i % 6);
        let name = format!("file-{i:02}.bin");
        if !same_file(&src.join(&rel).join(&name), &resume_tgt.join(&rel).join(&name)) {
            resume_files_ok = false;
        }
    }
    let all_files = (0..JOBS_FILES)
        .all(|i| resume_tgt.join(format!("folder-{}", i % 6)).join(format!("file-{i:02}.bin")).exists());
    let no_parts = !resume_tgt.join("folder-0").exists() || fs::read_dir(resume_tgt.join("folder-0")).map(|rd| rd.flatten().all(|e| !e.file_name().to_string_lossy().ends_with(".coredir-part"))).unwrap_or(true);
    let resume_ok = v6["ok"].as_bool() == Some(true)
        && num(&v6, "failed").unwrap_or(1.0) == 0.0
        && all_files
        && resume_files_ok
        && no_parts
        && copy_incomplete_or_skipped(copied_after_kill, resume_bytes);
    s2.close();

    let _ = fs::remove_dir_all(&work);
    let _ = fs::remove_dir_all(&local);
    add(rows, ctx, run, sc.name, "mirror_mb", "MB", JOBS_TOTAL_BYTES / MB, "fixture size (48 x 4 MiB files); the plan's 100 GB scale is not run in this bench");
    add(rows, ctx, run, sc.name, "mirror_ms", "ms", mirror_ms, "JOBRUN <mirror>|verify: copy 48 files + SHA-256 verify each copy");
    add(rows, ctx, run, sc.name, "second_ms", "ms", second_ms, "second JOBRUN with no changes: round trip of the scan of source + target (plan <= 30 s)");
    add(rows, ctx, run, sc.name, "resume_copied", "files", copied_after_kill, "files copied by the helper after a forced stop during the first run");
    add(rows, ctx, run, sc.name, "resume_bytes", "bytes", resume_bytes, "bytes copied after the forced stop");
    add(rows, ctx, run, sc.name, "mirror_ok", "bool", if mirror_ok { 1.0 } else { 0.0 }, "1 = 48 files copied, 192 MiB reported, verify_failed 0, 3 spot files byte-equal");
    add(rows, ctx, run, sc.name, "second_ok", "bool", if second_ok { 1.0 } else { 0.0 }, "1 = second run ok, copied 0, bytes_copied 0, skipped 48");
    add(rows, ctx, run, sc.name, "guard_ok", "bool", if guard_ok { 1.0 } else { 0.0 }, "1 = 13 extras in 61 target files asked first (needs_confirm, nothing deleted), allow run deleted the 13");
    add(rows, ctx, run, sc.name, "dry_ok", "bool", if dry_ok { 1.0 } else { 0.0 }, "1 = dry run reported the new file as copied and wrote nothing to the target");
    add(rows, ctx, run, sc.name, "resume_ok", "bool", if resume_ok { 1.0 } else { 0.0 }, "1 = killed run resumed by a new helper: final tree complete, no .coredir-part left, finished files not copied again");
    add(rows, ctx, run, sc.name, "vss_measured", "bool", 0.0, "VSS snapshot not built: open files are skipped with a warning (no VSS test); 100 GB scale not run");
    Ok(())
}

fn copy_incomplete_or_skipped(copied_after_kill: f64, resume_bytes: f64) -> bool {
    // After a forced stop the second run must either skip finished files
    // (fewer than all) or, if the kill came after the copy finished, copy 0.
    copied_after_kill < JOBS_FILES as f64 || resume_bytes == 0.0
}
