//! File Explorer gap features (D-109) through the real app helper
//! (`coredir.exe --stdio`): hidden-items toggle, New submenu file types,
//! batch rename (command and panel), Compress to ZIP, drag and drop (DROP in,
//! DRAGDATA shell data object), pin/unpin Quick Access, Share notice,
//! List/Tiles views and the cloud/network sidebar rows. Isolated temporary
//! profile and folders; nothing touches the user's settings or files.

use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

const EXE: &str = env!("CARGO_BIN_EXE_coredir");
const TIMEOUT: Duration = Duration::from_secs(30);

struct TempDir {
    dir: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("coredir-tools-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(dir.join("profile")).expect("create temp profile");
        Self { dir }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

struct Helper {
    child: Child,
    lines: Receiver<Value>,
}

impl Helper {
    fn start(local: &Path) -> Self {
        let mut child = Command::new(EXE)
            .arg("--stdio")
            .env("COREDIR_LOCAL_DIR", local)
            .env("COREDIR_RECYCLE_BIN_DIR", local.join("bin"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap_or_else(|e| panic!("start {EXE} --stdio: {e}"));
        let stdout = child.stdout.take().expect("helper stdout");
        let (tx, rx) = mpsc::channel::<Value>();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
                if tx.send(v).is_err() {
                    break;
                }
            }
        });
        Self { child, lines: rx }
    }

    fn recv(&self, what: &str) -> Value {
        match self.lines.recv_timeout(TIMEOUT) {
            Ok(v) => v,
            Err(_) => panic!("no {what} line from the helper within {TIMEOUT:?}"),
        }
    }

    fn send(&mut self, cmd: &str) {
        let stdin = self.child.stdin.as_mut().expect("helper stdin");
        writeln!(stdin, "{cmd}").expect("write helper command");
        stdin.flush().expect("flush helper command");
    }

    fn drain(&self) {
        while self.lines.try_recv().is_ok() {}
    }

    fn status(&mut self) -> Value {
        self.drain();
        self.send("STATUS");
        loop {
            let v = self.recv("status");
            if v["kind"].as_str() == Some("status") {
                return v;
            }
        }
    }

    /// Send a command that ends with a STATUS reply (after any async work).
    fn cmd(&mut self, cmd: &str) -> Value {
        self.drain();
        self.send(cmd);
        loop {
            let v = self.recv("status");
            if v["kind"].as_str() == Some("status") {
                return v;
            }
        }
    }

    /// STATUS again until the focused pane is done loading.
    fn wait_ready(&mut self) -> Value {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let st = self.status();
            if st["state"].as_str() == Some("ready") {
                return st;
            }
            assert!(Instant::now() < deadline, "pane did not finish loading: {st}");
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    /// Send a command that starts a list reload, then wait for the reload.
    fn cmd_ready(&mut self, cmd: &str) -> Value {
        let _ = self.cmd(cmd);
        self.wait_ready()
    }

    fn open(&mut self, folder: &Path) -> Value {
        self.drain();
        self.send(&format!("OPEN {}", folder.display()));
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let st = self.status();
            let want = folder.to_string_lossy().to_string();
            if st["state"].as_str() == Some("ready") && st["folder"].as_str().map_or(false, |f| f.trim_end_matches('\\').eq_ignore_ascii_case(want.trim_end_matches('\\'))) {
                return st;
            }
            assert!(Instant::now() < deadline, "folder did not load: {st}");
            std::thread::sleep(Duration::from_millis(25));
        }
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn visible(st: &Value) -> Vec<String> {
    st["visible_names"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect()).unwrap_or_default()
}

fn selected(st: &Value) -> Vec<String> {
    st["selected_names"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect()).unwrap_or_default()
}

fn sidebar_has(st: &Value, kind: &str, path: &Path) -> bool {
    let want = path.to_string_lossy().to_lowercase();
    st["sidebar_items"].as_array().map_or(false, |rows| {
        rows.iter().any(|r| {
            r["kind"].as_str() == Some(kind) && r["path"].as_str().map_or(false, |p| p.to_lowercase().trim_end_matches('\\') == want.trim_end_matches('\\'))
        })
    })
}

fn zip_mtime(path: &Path, name: &str) -> (u16, u8, u8, u8, u8, u8) {
    let f = std::fs::File::open(path).unwrap_or_else(|e| panic!("open {}: {e}", path.display()));
    let mut za = zip::ZipArchive::new(f).unwrap_or_else(|e| panic!("not a ZIP {}: {e}", path.display()));
    let zf = za.by_name(name).unwrap_or_else(|e| panic!("entry {name}: {e}"));
    let d = zf.last_modified();
    (d.year(), d.month(), d.day(), d.hour(), d.minute(), d.second())
}

fn zip_names(path: &Path) -> Vec<String> {
    let f = std::fs::File::open(path).unwrap_or_else(|e| panic!("open {}: {e}", path.display()));
    let mut za = zip::ZipArchive::new(f).unwrap_or_else(|e| panic!("not a ZIP {}: {e}", path.display()));
    (0..za.len()).map(|i| za.by_index(i).unwrap().name().to_string()).collect()
}

#[test]
fn file_explorer_gap_features() {
    let td = TempDir::new("all");
    let local = td.dir.clone();
    let work = local.join("work");
    std::fs::create_dir_all(work.join("Sub")).unwrap();
    std::fs::write(work.join("alpha.txt"), b"alpha").unwrap();
    std::fs::write(work.join("notes.md"), b"# notes").unwrap();
    std::fs::write(work.join("Sub").join("inner.txt"), b"inner").unwrap();
    std::fs::write(work.join("secret.dat"), b"hidden").unwrap();
    let st = Command::new("attrib").args(["+h", work.join("secret.dat").to_str().unwrap()]).status().expect("attrib");
    assert!(st.success(), "could not mark secret.dat hidden");

    let mut h = Helper::start(&local);
    let ready = h.recv("ready");
    assert_eq!(ready["event"].as_str(), Some("ready"), "{ready}");

    // --- LAYOUT: hidden items are off by default and Ctrl+H toggles them ---
    let st = h.open(&work);
    let names = visible(&st);
    assert!(names.contains(&"alpha.txt".to_string()), "{names:?}");
    assert!(names.contains(&"Sub".to_string()), "{names:?}");
    assert!(!names.contains(&"secret.dat".to_string()), "hidden file visible by default: {names:?}");
    assert_eq!(st["show_hidden"].as_bool(), Some(false));
    let st = h.cmd_ready("HIDDEN on");
    assert!(visible(&st).contains(&"secret.dat".to_string()), "hidden file missing after HIDDEN on: {st}");
    assert_eq!(st["show_hidden"].as_bool(), Some(true));
    let st = h.cmd_ready("HIDDEN off");
    assert!(!visible(&st).contains(&"secret.dat".to_string()));
    let st = h.cmd_ready("HIDDEN toggle");
    assert!(visible(&st).contains(&"secret.dat".to_string()));
    let st = h.cmd_ready("HIDDEN");
    assert!(!visible(&st).contains(&"secret.dat".to_string()));
    let st = h.cmd_ready("SET show_hidden on");
    assert_eq!(st["show_hidden"].as_bool(), Some(true));
    let st = h.cmd_ready("SET show_hidden off");
    assert_eq!(st["show_hidden"].as_bool(), Some(false));

    // --- VIEWS: new List and Tiles modes ---
    let st = h.cmd("VIEW list");
    assert_eq!(st["view"].as_str(), Some("list"));
    let st = h.cmd("VIEW tiles");
    assert_eq!(st["view"].as_str(), Some("tiles"));
    let st = h.cmd("VIEW details");
    assert_eq!(st["view"].as_str(), Some("details"));

    // --- NEW submenu item types ---
    for (cmd, name) in [
        ("NEW folder", "New folder"),
        ("NEW txt", "New Text Document.txt"),
        ("NEW rtf", "New Rich Text Document.rtf"),
        ("NEW md", "New Markdown Document.md"),
        ("NEW bmp", "New Bitmap Image.bmp"),
        ("NEW zip", "New ZIP Archive.zip"),
    ] {
        let st = h.cmd_ready(cmd);
        assert!(visible(&st).contains(&name.to_string()), "{cmd}: {name} not listed: {st}");
        assert!(work.join(name).exists(), "{cmd}: {name} not on disk");
    }
    assert!(work.join("New folder").is_dir());
    assert_eq!(std::fs::metadata(work.join("New Bitmap Image.bmp")).unwrap().len(), 58);
    assert_eq!(&std::fs::read(work.join("New Bitmap Image.bmp")).unwrap()[..2], b"BM");
    assert!(std::fs::read_to_string(work.join("New Rich Text Document.rtf")).unwrap().starts_with("{\\rtf1"));
    assert_eq!(zip_names(&work.join("New ZIP Archive.zip")), Vec::<String>::new());
    // Running NEW txt again never overwrites: it picks the next name.
    let st = h.cmd_ready("NEW txt");
    assert!(visible(&st).contains(&"New Text Document (2).txt".to_string()), "{st}");
    assert!(work.join("New Text Document (2).txt").exists());

    // --- BATCH RENAME: command on the selection ---
    let st = h.cmd("SELECT alpha.txt");
    assert_eq!(selected(&st), vec!["alpha.txt".to_string()]);
    let st = h.cmd_ready("BATCHRENAME report-{n:02}-{date}");
    let renamed = format!("report-01-{}.txt", crate_date());
    assert!(visible(&st).contains(&renamed), "renamed file missing: {st}");
    assert!(work.join(format!("report-01-{}.txt", crate_date())).exists());
    assert!(!work.join("alpha.txt").exists());
    // Invalid pattern keeps everything unchanged and reports an error.
    let st = h.cmd("SELECT notes.md");
    assert_eq!(selected(&st), vec!["notes.md".to_string()]);
    let st = h.cmd("BATCHRENAME bad:name");
    let st = { let _ = st; h.wait_ready() };
    let st = { let _ = &st; h.status() };
    assert!(work.join("notes.md").exists(), "file lost after a bad pattern");
    assert!(st["notice"].as_str().unwrap_or("").contains("Batch rename"), "no error notice: {st}");

    // --- BATCH RENAME panel ---
    let st = h.cmd("PANEL rename");
    assert_eq!(st["panel"]["kind"].as_str(), Some("rename"), "{st}");
    assert_eq!(st["panel"]["fields"][0].as_str(), Some("{name}-{n}"));
    let st = h.cmd("PANELFIELD 0|doc-{n}.{ext}");
    let rows = st["panel"]["rows"].as_array().cloned().unwrap_or_default();
    assert!(rows.iter().any(|r| r.as_str().unwrap_or("").contains("doc-1.md")), "preview missing: {st}");
    let st = h.cmd("PANELCLICK 0");
    assert!(st["panel"].is_null(), "panel should close after rename: {st}");
    assert!(st["notice"].as_str().unwrap_or("").starts_with("Renamed"), "{st}");
    let st = h.wait_ready();
    assert!(visible(&st).contains(&"doc-1.md".to_string()), "{st}");
    assert!(work.join("doc-1.md").exists());
    assert!(!work.join("notes.md").exists());

    // --- COMPRESS to ZIP ---
    let st = h.cmd("SELECT doc-1.md");
    let _ = st;
    let st = h.cmd_ready("COMPRESS sel");
    assert!(visible(&st).contains(&"doc-1.zip".to_string()), "zip not listed: {st}");
    assert_eq!(zip_names(&work.join("doc-1.zip")), vec!["doc-1.md".to_string()]);
    assert_eq!(st["op_ok"].as_bool(), Some(true), "{st}");
    assert!(st["notice"].as_str().unwrap_or("").contains("Created doc-1.zip"), "{st}");
    // The whole folder (folders inside are stored with their paths).
    let st = h.cmd_ready("COMPRESS all");
    let all_zip = work.join(format!("{}.zip", work.file_name().unwrap().to_string_lossy()));
    assert!(all_zip.exists(), "folder zip missing: {st}");
    let entries = zip_names(&all_zip);
    assert!(entries.contains(&"Sub/inner.txt".to_string()), "nested entry missing: {entries:?}");
    assert!(entries.contains(&"Sub/".to_string()), "{entries:?}");
    assert!(entries.contains(&"doc-1.md".to_string()), "{entries:?}");
    // A second COMPRESS all must not archive the ZIP made by the first run.
    let st = h.cmd_ready("COMPRESS all");
    let all_zip2 = work.join(format!("{} (2).zip", work.file_name().unwrap().to_string_lossy()));
    assert!(all_zip2.exists(), "second folder zip missing: {st}");
    let entries2 = zip_names(&all_zip2);
    let first_name = all_zip.file_name().unwrap().to_string_lossy().to_string();
    assert!(!entries2.iter().any(|e| e.eq_ignore_ascii_case(&first_name)), "second zip contains the first archive: {entries2:?}");

    // --- DRAG AND DROP: shell data object (drag out) ---
    let st = h.cmd("SELECT doc-1.md");
    assert_eq!(selected(&st), vec!["doc-1.md".to_string()]);
    let st = h.cmd("DRAGDATA");
    let files: Vec<String> = st["drag_files"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect()).unwrap_or_default();
    assert_eq!(files.len(), 1, "drag data: {st}");
    assert!(files[0].to_lowercase().ends_with("doc-1.md"), "{files:?}");

    // --- DRAG AND DROP: drop in (copy to folder, conflict renamed) ---
    let drop_src = local.join("drop_src");
    let drop_dest = local.join("drop_dest");
    std::fs::create_dir_all(&drop_src).unwrap();
    std::fs::create_dir_all(&drop_dest).unwrap();
    std::fs::write(drop_src.join("a.txt"), b"A").unwrap();
    std::fs::write(drop_src.join("b.txt"), b"B").unwrap();
    let st = h.cmd(&format!("DROP {}|{}|{}", drop_dest.display(), drop_src.join("a.txt").display(), drop_src.join("b.txt").display()));
    assert_eq!(st["op_ok"].as_bool(), Some(true), "{st}");
    assert_eq!(std::fs::read(drop_dest.join("a.txt")).unwrap(), b"A");
    assert_eq!(std::fs::read(drop_dest.join("b.txt")).unwrap(), b"B");
    // Dropping a.txt again opens the conflict dialog; Keep both makes a new name.
    let st = h.cmd(&format!("DROP {}|{}", drop_dest.display(), drop_src.join("a.txt").display()));
    assert_eq!(st["panel"]["kind"].as_str(), Some("conflict"), "drop conflict dialog missing: {st}");
    let buttons: Vec<String> = st["panel"]["buttons"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect()).unwrap_or_default();
    assert_eq!(buttons, vec!["Replace", "Skip", "Keep both", "Cancel"], "{st}");
    assert!(st["panel"]["rows"].as_array().map_or(false, |rows| rows.iter().any(|r| r.as_str() == Some("a.txt"))), "{st}");
    let st = h.cmd("CONFLICT rename");
    assert_eq!(st["op_ok"].as_bool(), Some(true), "{st}");
    assert!(st["panel"].is_null(), "panel should close after the operation: {st}");
    let count = std::fs::read_dir(&drop_dest).unwrap().filter_map(|e| e.ok()).count();
    assert_eq!(count, 3, "Keep both should add a renamed copy, files: {:?}", std::fs::read_dir(&drop_dest).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name()).collect::<Vec<_>>());
    assert_eq!(std::fs::read(drop_dest.join("a.txt")).unwrap(), b"A");
    assert_eq!(std::fs::read(drop_dest.join("a (2).txt")).unwrap(), b"A");
    // Dropping into the same folder does nothing.
    let st = h.cmd(&format!("DROP {}|{}", drop_dest.display(), drop_dest.join("a.txt").display()));
    assert_eq!(st["op_running"].as_bool(), Some(false), "{st}");
    // A missing target folder is refused.
    let st = h.cmd(&format!("DROP {}|{}", local.join("no-such-dir").display(), drop_src.join("a.txt").display()));
    assert!(st["notice"].as_str().unwrap_or("").contains("not found"), "{st}");
    // Dropping back into the work folder works too.
    let st = h.cmd(&format!("DROP {}|{}", work.display(), drop_src.join("b.txt").display()));
    assert_eq!(st["op_ok"].as_bool(), Some(true), "{st}");
    assert!(work.join("b.txt").exists());
    let st = h.cmd_ready("REFRESH");
    assert!(visible(&st).contains(&"b.txt".to_string()), "{st}");

    // --- PIN / UNPIN Quick Access ---
    let st = h.open(&work);
    assert_eq!(st["state"].as_str(), Some("ready"));
    let st = h.cmd("PIN");
    assert!(sidebar_has(&st, "pin", &work), "pin row missing: {st}");
    let pins = std::fs::read_to_string(local.join("pins.txt")).expect("pins.txt");
    assert!(pins.to_lowercase().contains(&work.to_string_lossy().to_lowercase()));
    let st = h.cmd("PIN");
    assert!(st["notice"].as_str().unwrap_or("").contains("already pinned"), "{st}");
    let st = h.cmd("UNPIN");
    assert!(!sidebar_has(&st, "pin", &work), "pin row still there after UNPIN: {st}");
    let pins = std::fs::read_to_string(local.join("pins.txt")).unwrap_or_default();
    assert!(pins.trim().is_empty(), "{pins:?}");

    // --- SHARE and OPENWITH in helper mode (window-only actions) ---
    let st = h.cmd("SELECT b.txt");
    assert_eq!(selected(&st), vec!["b.txt".to_string()]);
    let st = h.cmd("SHARE");
    assert!(st["notice"].as_str().unwrap_or("").contains("Share is ready for 1 file"), "{st}");
    let st = h.cmd("OPENWITH");
    assert!(st["notice"].as_str().unwrap_or("").contains("needs the window"), "{st}");

    // --- Sidebar: network row always, cloud rows when a sync folder exists ---
    let st = h.status();
    let items = st["sidebar_items"].as_array().cloned().unwrap_or_default();
    assert!(items.iter().any(|r| r["kind"].as_str() == Some("network")), "network row missing: {items:?}");
    let local_app = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).map(|p| p.join("Proton").join("Proton Drive"));
    if let Some(p) = local_app {
        if p.is_dir() {
            assert!(sidebar_has(&st, "cloud", &p), "cloud row missing for {}", p.display());
        }
    }
}

#[test]
fn replacement_conflict_settings_and_sidebar() {
    let td = TempDir::new("replace");
    let local = td.dir.clone();
    let src = local.join("src");
    let dest = local.join("dest");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(src.join("a.txt"), b"new-a").unwrap();
    std::fs::write(dest.join("a.txt"), b"old-a").unwrap();
    std::fs::write(src.join("b.txt"), b"bee").unwrap();
    std::fs::write(src.join("c.txt"), b"new-c").unwrap();
    std::fs::write(dest.join("c.txt"), b"old-c").unwrap();
    let mut h = Helper::start(&local);
    let ready = h.recv("ready");
    assert_eq!(ready["event"].as_str(), Some("ready"), "{ready}");

    // --- Copy conflict: Skip keeps the existing file ---
    let st = h.open(&src);
    assert_eq!(st["state"].as_str(), Some("ready"));
    let st = h.cmd("SELECT a.txt");
    assert_eq!(selected(&st), vec!["a.txt".to_string()]);
    let _ = h.cmd("COPY");
    let st = h.open(&dest);
    assert_eq!(st["state"].as_str(), Some("ready"));
    let st = h.cmd("PASTE");
    assert_eq!(st["panel"]["kind"].as_str(), Some("conflict"), "{st}");
    let rows: Vec<String> = st["panel"]["rows"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
        .unwrap_or_default();
    assert!(rows.iter().any(|r| r == "a.txt"), "{rows:?}");
    assert_eq!(st["op_running"].as_bool(), Some(false), "{st}");
    // A conflict dialog is modal: other panels and a bare PANEL must not
    // replace or close it while the choice is pending.
    let st = h.cmd("PANEL settings");
    assert_eq!(st["panel"]["kind"].as_str(), Some("conflict"), "{st}");
    let st = h.cmd("PANEL");
    assert_eq!(st["panel"]["kind"].as_str(), Some("conflict"), "{st}");
    let st = h.cmd("STATUS");
    assert_eq!(st["panel"]["kind"].as_str(), Some("conflict"), "{st}");
    let st = h.cmd("CONFLICT skip");
    assert!(st["panel"].is_null(), "{st}");
    assert_eq!(st["op_ok"].as_bool(), Some(true), "{st}");
    assert_eq!(std::fs::read(dest.join("a.txt")).unwrap(), b"old-a", "Skip must keep the existing file");

    // --- Copy conflict: Keep both renames the new copy ---
    let st = h.cmd("PASTE");
    assert_eq!(st["panel"]["kind"].as_str(), Some("conflict"), "{st}");
    let st = h.cmd("CONFLICT rename");
    assert!(st["panel"].is_null(), "{st}");
    assert_eq!(std::fs::read(dest.join("a (2).txt")).unwrap(), b"new-a");

    // --- Copy conflict: Replace overwrites ---
    std::fs::write(src.join("a.txt"), b"newer-a").unwrap();
    let st = h.open(&src);
    assert_eq!(st["state"].as_str(), Some("ready"));
    let _ = h.cmd("SELECT a.txt");
    let _ = h.cmd("COPY");
    let _ = h.open(&dest);
    let st = h.cmd("PASTE");
    assert_eq!(st["panel"]["kind"].as_str(), Some("conflict"), "{st}");
    let st = h.cmd("CONFLICT replace");
    assert!(st["panel"].is_null(), "{st}");
    assert_eq!(std::fs::read(dest.join("a.txt")).unwrap(), b"newer-a", "Replace must overwrite the existing file");

    // --- Copy conflict: Cancel leaves everything as it was ---
    let _ = h.open(&src);
    let _ = h.cmd("SELECT c.txt");
    let _ = h.cmd("COPY");
    let _ = h.open(&dest);
    let st = h.cmd("PASTE");
    assert_eq!(st["panel"]["kind"].as_str(), Some("conflict"), "{st}");
    let st = h.cmd("CONFLICT cancel");
    assert!(st["panel"].is_null(), "{st}");
    assert!(st["notice"].as_str().unwrap_or("").to_lowercase().contains("canceled"), "{st}");
    assert_eq!(std::fs::read(dest.join("c.txt")).unwrap(), b"old-c");

    // --- Cut and paste moves; pasting into the same folder is a no-op ---
    let _ = h.open(&src);
    let _ = h.cmd("SELECT b.txt");
    let _ = h.cmd("CUT");
    let _ = h.open(&dest);
    let st = h.cmd("PASTE");
    assert_eq!(st["op_ok"].as_bool(), Some(true), "{st}");
    assert!(st["panel"].is_null(), "{st}");
    assert!(!src.join("b.txt").exists(), "cut and paste must remove the source");
    assert_eq!(std::fs::read(dest.join("b.txt")).unwrap(), b"bee");
    let st = h.cmd_ready("REFRESH");
    assert!(visible(&st).contains(&"b.txt".to_string()), "{st}");
    let st = h.cmd("SELECT b.txt");
    assert_eq!(selected(&st), vec!["b.txt".to_string()]);
    let _ = h.cmd("CUT");
    let st = h.cmd("PASTE");
    assert!(st["notice"].as_str().unwrap_or("").contains("already in this folder"), "{st}");
    assert!(dest.join("b.txt").exists());

    // --- Settings panel: rows, buttons, persisted toggle ---
    let st = h.cmd("PANEL settings");
    assert_eq!(st["panel"]["kind"].as_str(), Some("settings"), "{st}");
    let rows: Vec<String> = st["panel"]["rows"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
        .unwrap_or_default();
    for want in ["Theme", "Default view", "Folders first", "Hidden and system items", "Verify copies", "Warm helper after close"] {
        assert!(rows.iter().any(|r| r.starts_with(want)), "settings row {want} missing: {rows:?}");
    }
    let buttons: Vec<String> = st["panel"]["buttons"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
        .unwrap_or_default();
    assert_eq!(buttons, vec!["Theme", "Default view", "Folders first", "Hidden items", "Verify copies", "Warm helper", "Close"], "{st}");
    let st = h.cmd("PANELCLICK 2");
    assert_eq!(st["panel"]["kind"].as_str(), Some("settings"), "{st}");
    let toml = std::fs::read_to_string(local.join("profile").join("settings.toml")).unwrap_or_default();
    assert!(toml.contains("folders_first = false"), "Folders first toggle was not saved: {toml:?}");
    let st = h.cmd("PANELCLICK 2");
    assert_eq!(st["panel"]["kind"].as_str(), Some("settings"), "{st}");
    let toml = std::fs::read_to_string(local.join("profile").join("settings.toml")).unwrap_or_default();
    assert!(toml.contains("folders_first = true"), "{toml:?}");
    let st = h.cmd("PANELCLICK 6");
    assert!(st["panel"].is_null(), "Close should close Settings: {st}");

    // --- Sidebar rows: Network, Map network drive and Settings ---
    let st = h.status();
    let items = st["sidebar_items"].as_array().cloned().unwrap_or_default();
    for kind in ["network", "map_network", "settings"] {
        assert!(items.iter().any(|r| r["kind"].as_str() == Some(kind)), "sidebar row {kind} missing: {items:?}");
    }
}

#[test]
fn compress_progress_pause_resume_cancel() {
    let td = TempDir::new("zipslow");
    let local = td.dir.clone();
    let folder = local.join("work");
    std::fs::create_dir_all(&folder).unwrap();
    // Incompressible data so Deflate level 1 takes long enough to pause and cancel.
    let mut buf = vec![0u8; 16 * 1024 * 1024];
    let mut x = 0x9E37_79B9_7F4A_7C15u64;
    for chunk in buf.chunks_mut(8) {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let b = x.to_le_bytes();
        chunk.copy_from_slice(&b[..chunk.len()]);
    }
    std::fs::write(folder.join("big.bin"), &buf).unwrap();
    drop(buf);
    let mut h = Helper::start(&local);
    let ready = h.recv("ready");
    assert_eq!(ready["event"].as_str(), Some("ready"), "{ready}");
    let _ = h.open(&folder);
    let st = h.cmd("SELECT big.bin");
    assert_eq!(selected(&st), vec!["big.bin".to_string()]);

    // Send COMPRESS without waiting for its pending status so pause, resume and
    // cancel can be sent while the archive is still being written.
    h.send("COMPRESS sel");
    let deadline = Instant::now() + Duration::from_secs(25);
    let mut running = None;
    while Instant::now() < deadline {
        let st = h.cmd("STATUS");
        if st["op_running"].as_bool() == Some(true) && st["panel"]["kind"].as_str() == Some("progress") {
            running = Some(st);
            break;
        }
        if st["op_running"].as_bool() != Some(true) && st["panel"].is_null() {
            // The operation finished before it could be seen; retry with a short sleep is not possible.
            panic!("compress finished before it could be paused: {st}");
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let st = running.expect("progress panel did not appear while compressing");
    assert_eq!(st["panel"]["kind"].as_str(), Some("progress"), "{st}");

    let st = h.cmd("OPPAUSE");
    let rows: Vec<String> = st["panel"]["rows"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
        .unwrap_or_default();
    assert!(rows.iter().any(|r| r == "Paused"), "pause must show Paused: {st}");

    let st = h.cmd("OPRESUME");
    let rows: Vec<String> = st["panel"]["rows"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
        .unwrap_or_default();
    assert!(rows.iter().any(|r| r == "Working..."), "resume must leave Paused: {st}");

    let st = h.cmd("OPCANCEL");
    assert_eq!(st["panel"]["kind"].as_str(), Some("progress"), "{st}");
    let deadline = Instant::now() + Duration::from_secs(25);
    let mut done = None;
    while Instant::now() < deadline {
        let st = h.cmd("STATUS");
        if st["op_running"].as_bool() != Some(true) {
            done = Some(st);
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let st = done.expect("canceled compress did not finish");
    assert!(st["panel"].is_null(), "{st}");
    assert_eq!(st["op_canceled"].as_bool(), Some(true), "{st}");
    assert!(!folder.join("big.zip").exists(), "canceled compress must not leave the final archive: {st}");
    let parts: Vec<_> = std::fs::read_dir(&folder)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().ends_with(".coredir-part"))
        .collect();
    assert!(parts.is_empty(), "canceled compress left a partial archive");
}

#[test]
fn gap_panels_home_network_control_recycle() {
    let rows_of = |st: &Value| -> Vec<String> {
        st["panel"]["rows"]
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default()
    };
    let td = TempDir::new("gap");
    let local = td.dir.clone();
    let folder = local.join("work");
    std::fs::create_dir_all(&folder).unwrap();
    let fname = format!("coredir-gap-{}.txt", std::process::id());
    let file = folder.join(&fname);
    std::fs::write(&file, b"gap").unwrap();
    // Controlled Recycle Bin folder for this test: the real user bin is never
    // read or changed (Helper::start sets COREDIR_RECYCLE_BIN_DIR to it).
    let bin_dir = local.join("bin");
    std::fs::create_dir_all(&bin_dir).unwrap();
    let orig_dir = local.join("originals");
    std::fs::create_dir_all(&orig_dir).unwrap();

    let mut h = Helper::start(&local);
    let ready = h.recv("ready");
    assert_eq!(ready["event"].as_str(), Some("ready"), "{ready}");
    let _ = h.open(&folder);

    // Sidebar has Home, Libraries and Control Panel rows.
    let st = h.status();
    let items = st["sidebar_items"].as_array().cloned().unwrap_or_default();
    for kind in ["home", "libraries_header", "library", "control_panel", "recycle_bin", "map_network"] {
        assert!(items.iter().any(|r| r["kind"].as_str() == Some(kind)), "sidebar row {kind} missing: {items:?}");
    }

    // Home panel: the recent folder is listed, can be selected and opened.
    let st = h.cmd("PANEL home");
    assert_eq!(st["panel"]["kind"].as_str(), Some("home"), "{st}");
    let rows = rows_of(&st);
    let want = folder.to_string_lossy().to_string();
    let idx = rows
        .iter()
        .position(|r| r.trim_end_matches('\\').eq_ignore_ascii_case(want.trim_end_matches('\\')))
        .unwrap_or_else(|| panic!("recent folder {want} missing from Home rows: {rows:?}"));
    let _ = h.cmd(&format!("PANELROW {idx}"));
    let st = h.cmd("PANELCLICK 0");
    assert!(st["panel"].is_null(), "Home Open should close the panel: {st}");
    let st = h.wait_ready();
    assert_eq!(
        st["folder"].as_str().map(|f| f.trim_end_matches('\\').eq_ignore_ascii_case(want.trim_end_matches('\\'))),
        Some(true),
        "{st}"
    );
    let saved = std::fs::read_to_string(local.join("recent.txt")).unwrap_or_default();
    assert!(saved.to_lowercase().contains(&want.to_lowercase()), "recent.txt did not save the folder: {saved:?}");

    // Map network drive: four fields, password masking and input checks.
    let st = h.cmd("PANEL mapnetwork");
    assert_eq!(st["panel"]["kind"].as_str(), Some("mapnetwork"), "{st}");
    let fields = st["panel"]["fields"].as_array().cloned().unwrap_or_default();
    assert_eq!(fields.len(), 4, "four Map network fields expected: {st}");
    let _ = h.cmd("PANELFIELD 0|Z");
    let _ = h.cmd("PANELFIELD 1|not-a-share");
    let _ = h.cmd("PANELFIELD 3|secretpw");
    let st = h.cmd("PANELCLICK 0");
    let msg = st["panel"]["message"].as_str().unwrap_or_default().to_string();
    assert!(msg.contains("share path"), "invalid share must be refused: {st}");
    assert!(!st.to_string().contains("secretpw"), "password must not appear in status: {st}");
    assert_eq!(st["panel"]["fields"][3].as_str(), Some("********"), "password field must be masked: {st}");
    let _ = h.cmd("PANELFIELD 0|not-a-letter");
    let st = h.cmd("PANELCLICK 1");
    let msg = st["panel"]["message"].as_str().unwrap_or_default().to_string();
    assert!(msg.starts_with("Disconnect:") && msg.contains("drive letter"), "bad drive letter must be refused: {st}");
    let st = h.cmd("PANELCLICK 2");
    assert!(st["panel"].is_null(), "Close should close Map network drive: {st}");

    // Control Panel launcher: rows, selection and helper-mode notice.
    let st = h.cmd("PANEL controlpanel");
    assert_eq!(st["panel"]["kind"].as_str(), Some("controlpanel"), "{st}");
    let rows = rows_of(&st);
    assert_eq!(rows.len(), 10, "Control Panel rows: {rows:?}");
    assert!(rows.iter().any(|r| r == "Device Manager"), "{rows:?}");
    let st = h.cmd("PANELROW 3");
    assert_eq!(st["panel"]["selected"].as_u64(), Some(3), "{st}");
    let st = h.cmd("PANELCLICK 0");
    let msg = st["panel"]["message"].as_str().unwrap_or_default().to_string();
    assert!(msg.contains("helper mode"), "Control Panel is interactive only: {st}");
    let st = h.cmd("PANELCLICK 1");
    assert!(st["panel"].is_null(), "Close should close Control Panel: {st}");

    // Recycle Bin panel with a controlled bin folder. The $I records use the
    // Windows Explorer format (4-byte character count at offset 24, UTF-16
    // path at offset 28), so this checks real Explorer-style records without
    // touching the user's Recycle Bin.
    let orig_file = orig_dir.join(&fname);
    let write_explorer_pair = |tag: &str, orig: &Path, content: &[u8]| -> (PathBuf, PathBuf) {
        let i = bin_dir.join(format!("$I{tag}.txt"));
        let r = bin_dir.join(format!("$R{tag}.txt"));
        std::fs::write(&r, content).unwrap();
        let orig_s = orig.to_string_lossy().to_string();
        let units: Vec<u16> = orig_s.encode_utf16().collect();
        let mut raw = Vec::new();
        raw.extend_from_slice(&2u64.to_le_bytes());
        raw.extend_from_slice(&(content.len() as u64).to_le_bytes());
        raw.extend_from_slice(&1_800_000_000u64.to_le_bytes());
        raw.extend_from_slice(&(units.len() as u32).to_le_bytes());
        for u in &units {
            raw.extend_from_slice(&u.to_le_bytes());
        }
        raw.extend_from_slice(&0u16.to_le_bytes());
        std::fs::write(&i, &raw).unwrap();
        (i, r)
    };
    let (i1, r1) = write_explorer_pair("ABC123", &orig_file, b"gap");
    let st = h.cmd("PANEL recyclebin");
    assert_eq!(st["panel"]["kind"].as_str(), Some("recyclebin"), "{st}");
    let rows = rows_of(&st);
    assert_eq!(rows, vec![fname.clone()], "only the controlled bin entry is listed: {rows:?}");
    let st = h.cmd("PANELROW 0");
    assert_eq!(st["panel"]["selected"].as_u64(), Some(0), "{st}");
    let st = h.cmd("PANELCLICK 0");
    assert!(orig_file.exists(), "Restore must put the file back at the original path: {st}");
    assert_eq!(std::fs::read(&orig_file).unwrap(), b"gap");
    assert!(!r1.exists() && !i1.exists(), "the restored pair must leave the bin");
    let rows = rows_of(&st);
    assert!(rows.iter().any(|r| r.contains("empty")), "empty bin row expected: {rows:?}");
    let st = h.cmd("PANELCLICK 4");
    assert!(st["panel"].is_null(), "Close should close the Recycle Bin: {st}");

    // Second pair: Delete forever asks first and removes $R and $I on the
    // second click.
    std::fs::remove_file(&orig_file).unwrap();
    let (i2, r2) = write_explorer_pair("DEF456", &orig_file, b"gap2");
    let st = h.cmd("PANEL recyclebin");
    let rows = rows_of(&st);
    assert_eq!(rows, vec![fname.clone()], "{rows:?}");
    let st = h.cmd("PANELCLICK 1");
    let msg = st["panel"]["message"].as_str().unwrap_or_default().to_string();
    assert!(msg.contains("permanently"), "Delete forever must ask first: {st}");
    let rows = rows_of(&st);
    assert!(rows.iter().any(|r| r == &fname), "file must stay in the bin until the second click: {rows:?}");
    assert!(r2.exists() && i2.exists(), "first click must not delete anything");
    let st = h.cmd("PANELCLICK 1");
    let rows = rows_of(&st);
    assert!(!rows.iter().any(|r| r == &fname), "Delete forever must remove the file: {st}");
    assert!(!r2.exists() && !i2.exists(), "Delete forever must remove $R and $I");
    assert!(!orig_file.exists(), "deleted file must stay gone");
    let st = h.cmd("PANELCLICK 4");
    assert!(st["panel"].is_null(), "{st}");
}

fn crate_date() -> String {
    // Local copy of the {date} token (UTC YYYY-MM-DD) so the test does not
    // depend on the app's private module.
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    if m <= 2 {
        y += 1;
    }
    format!("{y:04}-{m:02}-{d:02}")
}

#[test]
fn properties_panel_details_hash_copy_and_unblock() {
    let rows_of = |st: &Value| -> Vec<String> {
        st["panel"]["rows"]
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default()
    };
    let details_of = |st: &Value| -> Vec<String> {
        st["panel"]["details"]
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default()
    };
    let td = TempDir::new("props");
    let local = td.dir.clone();
    let folder = local.join("work");
    std::fs::create_dir_all(&folder).unwrap();
    let fname = format!("coredir-props-{}.txt", std::process::id());
    let file = folder.join(&fname);
    std::fs::write(&file, b"hello properties\n").unwrap();
    // Download mark (alternate data stream) on a controlled file only.
    let ads = format!("{}:Zone.Identifier", file.display());
    std::fs::write(&ads, b"[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
    assert!(std::fs::metadata(&ads).is_ok(), "test setup: Zone.Identifier missing");

    let mut h = Helper::start(&local);
    let ready = h.recv("ready");
    assert_eq!(ready["event"].as_str(), Some("ready"), "{ready}");
    let _ = h.open(&folder);
    let st = h.cmd(&format!("SELECT {fname}"));
    assert!(selected(&st).iter().any(|s| s == &fname), "select the file first: {st}");

    let st = h.cmd("PANEL properties");
    assert_eq!(st["panel"]["kind"].as_str(), Some("properties"), "{st}");
    let rows = rows_of(&st);
    let details = details_of(&st);
    let find = |label: &str| -> String {
        let i = rows.iter().position(|r| r == label).unwrap_or_else(|| panic!("row {label} missing: {rows:?}"));
        details.get(i).cloned().unwrap_or_default()
    };
    assert_eq!(find("Name"), fname, "{st}");
    assert_eq!(find("Path"), file.to_string_lossy().to_string(), "{st}");
    assert_eq!(find("Type"), "File (TXT)", "{st}");
    assert_eq!(find("Size"), "17 B", "{st}");
    assert_eq!(find("SHA-256"), "9cb67105fca5c3968ef0020742b0eac38d3e9901b09a78cab304f520b6237156", "{st}");
    assert!(find("Blocked").starts_with("Yes"), "download mark must be shown: {st}");
    assert!(find("Attributes").contains("Archive") || find("Attributes") == "Normal", "{st}");
    let buttons: Vec<String> = st["panel"]["buttons"].as_array().unwrap().iter().filter_map(|v| v.as_str().map(String::from)).collect();
    assert_eq!(buttons, vec!["Windows Properties", "Copy path", "Unblock", "Close"], "{st}");

    // Copy path: helper mode reports the path in the message (no clipboard use).
    let st = h.cmd("PANELCLICK 1");
    let msg = st["panel"]["message"].as_str().unwrap_or_default();
    assert!(msg.contains(&file.to_string_lossy().to_string()), "Copy path message: {st}");
    // Unblock removes the Zone.Identifier stream and refreshes the rows.
    let st = h.cmd("PANELCLICK 2");
    assert_eq!(st["panel"]["message"].as_str(), Some("Unblocked."), "{st}");
    assert!(std::fs::metadata(&ads).is_err(), "Zone.Identifier must be gone after Unblock");
    let st = h.status();
    let rows = rows_of(&st);
    let details = details_of(&st);
    let i = rows.iter().position(|r| r == "Blocked").expect("Blocked row");
    assert_eq!(details.get(i).map(String::as_str), Some("No"), "Blocked must be No after Unblock: {st}");
    let st = h.cmd("PANELCLICK 2");
    assert_eq!(st["panel"]["message"].as_str(), Some("This item is not blocked."), "{st}");
    // Windows Properties opens only in the interactive window.
    let st = h.cmd("PANELCLICK 0");
    assert!(st["panel"]["message"].as_str().unwrap_or_default().contains("helper mode"), "{st}");
    let st = h.cmd("PANELCLICK 3");
    assert!(st["panel"].is_null(), "Close should close the Properties panel: {st}");
}

#[test]
fn d114_tags_shelf_workspaces_convert_group_zip_network() {
    let rows_of = |st: &Value| -> Vec<String> {
        st["panel"]["rows"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect()).unwrap_or_default()
    };
    let details_of = |st: &Value| -> Vec<String> {
        st["panel"]["details"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect()).unwrap_or_default()
    };
    let td = TempDir::new("d114");
    let local = td.dir.clone();
    let work = local.join("work");
    let out = local.join("out");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(work.join("alpha.txt"), b"hello alpha\n").unwrap();
    std::fs::write(work.join("beta.txt"), b"beta\n").unwrap();
    std::fs::write(work.join("note.md"), b"# Title\n\nBody text.\n").unwrap();
    std::fs::write(out.join("extra.txt"), b"new entry data\n").unwrap();
    // A tiny PNM image for the converter.
    std::fs::write(work.join("dot.pnm"), b"P3\n2 2\n255\n255 0 0  0 255 0  0 0 255  255 255 255\n").unwrap();
    // A ZIP archive with one old entry for the ZIP editor.
    let arc = work.join("arc.zip");
    {
        let f = std::fs::File::create(&arc).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        let opts = zip::write::FileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .last_modified_time(zip::DateTime::from_date_and_time(2020, 5, 6, 7, 8, 10).unwrap());
        use std::io::Write as _;
        zw.start_file("old.txt", opts).unwrap();
        zw.write_all(b"old entry").unwrap();
        zw.finish().unwrap();
    }

    let mut h = Helper::start(&local);
    let ready = h.recv("ready");
    assert_eq!(ready["event"].as_str(), Some("ready"), "{ready}");
    let _ = h.open(&work);

    // Sidebar rows for the new tools.
    let st = h.status();
    let items = st["sidebar_items"].as_array().cloned().unwrap_or_default();
    for kind in ["shelf", "tags", "workspaces", "convert", "groupby", "zipedit", "network_tree", "shellfolders"] {
        assert!(items.iter().any(|r| r["kind"].as_str() == Some(kind)), "sidebar row {kind} missing: {items:?}");
    }

    // --- Tags: add, list (panel + Properties), remove, clear ---
    let _ = h.cmd("SELECT alpha.txt");
    let st = h.cmd("TAG add work,red");
    assert!(st["notice"].as_str().unwrap_or("").contains("Tagged"), "TAG add: {st}");
    let st = h.cmd("PANEL tags");
    assert_eq!(st["panel"]["kind"].as_str(), Some("tags"), "{st}");
    let det = details_of(&st).join(" | ");
    assert!(det.contains("work") && det.contains("red"), "tags panel details: {st}");
    let st = h.cmd("PANEL properties");
    let rows = rows_of(&st);
    let details = details_of(&st);
    let idx = rows.iter().position(|r| r == "Tags").unwrap_or_else(|| panic!("Tags row missing in Properties: {rows:?}"));
    assert!(details[idx].contains("red"), "Properties tags: {details:?}");
    let st = h.cmd("TAG remove red");
    assert!(st["notice"].as_str().unwrap_or("").contains("Removed"), "TAG remove: {st}");
    let st = h.cmd("PANEL tags");
    assert!(details_of(&st).join(" ").contains("work"), "work tag must remain: {st}");
    let st = h.cmd("TAG clear");
    assert!(st["notice"].as_str().unwrap_or("").contains("Cleared"), "TAG clear: {st}");
    let st = h.cmd("PANEL tags");
    assert!(details_of(&st).join(" ").contains("(no tags)"), "tags must be cleared: {st}");

    // --- Shelf: add selected, copy here, clear ---
    let _ = h.cmd("SELECT beta.txt");
    let st = h.cmd("SHELF add");
    assert!(st["notice"].as_str().unwrap_or("").contains("Added"), "SHELF add: {st}");
    let st = h.cmd("PANEL shelf");
    assert_eq!(st["panel"]["kind"].as_str(), Some("shelf"), "{st}");
    assert!(details_of(&st).iter().any(|d| d.ends_with("beta.txt")), "shelf rows: {st}");
    let _ = h.open(&out);
    let _ = h.cmd("SHELF copy");
    let deadline = Instant::now() + TIMEOUT;
    loop {
        if out.join("beta.txt").exists() {
            break;
        }
        assert!(Instant::now() < deadline, "Shelf copy did not create out/beta.txt");
        std::thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(std::fs::read(out.join("beta.txt")).unwrap(), b"beta\n");
    let st = h.cmd("SHELF clear");
    assert!(st["notice"].as_str().unwrap_or("").contains("empty"), "SHELF clear: {st}");

    // --- Workspaces: save tabs, view and sort, leave, open ---
    let _ = h.open(&work);
    let _ = h.cmd_ready("VIEW grid");
    let _ = h.cmd_ready("SORT size desc");
    let st = h.cmd("WORKSPACE save demo");
    assert!(st["notice"].as_str().unwrap_or("").contains("Saved workspace"), "WORKSPACE save: {st}");
    let st = h.cmd("PANEL workspaces");
    assert_eq!(st["panel"]["kind"].as_str(), Some("workspaces"), "{st}");
    assert!(rows_of(&st).iter().any(|r| r == "demo"), "workspace row missing: {st}");
    let _ = h.open(&out);
    let _ = h.cmd_ready("VIEW details");
    let _ = h.cmd_ready("SORT name asc");
    let st = h.cmd("WORKSPACE open demo");
    assert!(st["notice"].as_str().unwrap_or("").contains("Opened workspace"), "WORKSPACE open: {st}");
    let st = h.wait_ready();
    assert!(st["folder"].as_str().unwrap_or("").to_lowercase().ends_with("work"), "workspace did not restore folder: {st}");
    assert_eq!(st["view"].as_str(), Some("grid"), "workspace did not restore the view: {st}");
    assert_eq!(st["sort"].as_str(), Some("size"), "workspace did not restore the sort key: {st}");
    assert_eq!(st["desc"].as_bool(), Some(true), "workspace did not restore the sort direction: {st}");
    let saved = std::fs::read_to_string(local.join("workspaces.json")).unwrap_or_default();
    assert!(saved.contains("demo") && saved.contains("work") && saved.contains("grid") && saved.contains("size"), "workspaces.json: {saved}");
    let _ = h.cmd_ready("VIEW details");
    let _ = h.cmd_ready("SORT name asc");

    // --- Group by: summary rows for the open folder ---
    let st = h.cmd("PANEL groupby");
    assert_eq!(st["panel"]["kind"].as_str(), Some("groupby"), "{st}");
    let gb_rows = rows_of(&st);
    assert!(!gb_rows.is_empty(), "groupby rows missing: {st}");
    assert!(gb_rows.iter().any(|r| r == "TXT files") && gb_rows.iter().any(|r| r == "ZIP files"), "groupby type rows: {gb_rows:?}");
    assert!(st["panel"]["message"].as_str().unwrap_or("").starts_with("5 item(s)"), "groupby count: {st}");
    let st = h.cmd("PANELCLICK 2");
    assert_eq!(st["panel"]["kind"].as_str(), Some("groupby"), "size grouping stays open: {st}");
    assert!(st["panel"]["message"].as_str().unwrap_or("").contains("by size"), "size grouping message: {st}");

    // --- Converter: markdown to HTML and PNM to BMP ---
    let st = h.cmd(&format!("CONVERT {}|{}|html", work.join("note.md").display(), out.join("note.html").display()));
    assert!(st["notice"].as_str().unwrap_or("").starts_with("Converted"), "text convert: {st}");
    let html = std::fs::read_to_string(out.join("note.html")).unwrap_or_default();
    assert!(html.to_lowercase().contains("<h1") && html.contains("Title"), "html output: {html}");
    let st = h.cmd(&format!("CONVERT {}|{}|bmp", work.join("dot.pnm").display(), out.join("dot.bmp").display()));
    assert!(st["notice"].as_str().unwrap_or("").starts_with("Converted"), "image convert: {st}");
    let bmp = std::fs::read(out.join("dot.bmp")).unwrap();
    assert_eq!(&bmp[..2], b"BM", "BMP signature missing");
    let st = h.cmd("PANEL convert");
    assert_eq!(st["panel"]["kind"].as_str(), Some("convert"), "{st}");
    assert_eq!(st["panel"]["fields"].as_array().map(|a| a.len()), Some(3), "convert fields: {st}");
    let _ = h.cmd(&format!("PANELFIELD 0|{}", work.join("note.md").display()));
    let _ = h.cmd("PANELFIELD 1|txt");
    let _ = h.cmd(&format!("PANELFIELD 2|{}", out.join("panel-note.txt").display()));
    let st = h.cmd("PANELCLICK 0");
    assert!(st["panel"]["message"].as_str().unwrap_or("").starts_with("Converted"), "convert panel action: {st}");
    let txt = std::fs::read_to_string(out.join("panel-note.txt")).unwrap_or_default();
    assert!(txt.contains("Body text.") && txt.contains("Title"), "text output from panel: {txt:?}");

    // --- ZIP editor: add and delete via commands ---
    let st = h.cmd(&format!("ZIPEDIT add {}|{}|new.txt", arc.display(), out.join("extra.txt").display()));
    assert!(st["notice"].as_str().unwrap_or("").contains("Added"), "ZIPEDIT add: {st}");
    let names = zip_names(&arc);
    assert!(names.contains(&"new.txt".to_string()) && names.contains(&"old.txt".to_string()), "zip after add: {names:?}");
    assert_eq!(zip_mtime(&arc, "old.txt"), (2020, 5, 6, 7, 8, 10), "untouched entry must keep its modification time after ZIPEDIT add");
    let st = h.cmd(&format!("ZIPEDIT del {}|old.txt", arc.display()));
    assert!(st["notice"].as_str().unwrap_or("").contains("Deleted"), "ZIPEDIT del: {st}");
    let names = zip_names(&arc);
    assert!(!names.contains(&"old.txt".to_string()) && names.contains(&"new.txt".to_string()), "zip after delete: {names:?}");
    assert_eq!(zip_names(&arc).len(), 1);

    // ZIP editor panel: select archive, delete selected needs two clicks, then list is empty.
    let _ = h.cmd("SELECT arc.zip");
    let st = h.cmd("PANEL zipedit");
    assert_eq!(st["panel"]["kind"].as_str(), Some("zipedit"), "{st}");
    assert!(rows_of(&st).iter().any(|r| r == "new.txt"), "zipedit rows: {st}");
    let _ = h.cmd("PANELROW 0");
    let st = h.cmd("PANELCLICK 1");
    assert!(st["panel"]["confirm"].as_str().unwrap_or("").contains("zipdel"), "first delete click must arm confirm: {st}");
    let st = h.cmd("PANELCLICK 1");
    assert!(st["notice"].as_str().unwrap_or("").contains("Deleted"), "second delete click: {st}");
    assert!(zip_names(&arc).is_empty(), "archive must be empty");
    let _ = h.cmd(&format!("PANELFIELD 0|{}", out.join("extra.txt").display()));
    let _ = h.cmd("PANELFIELD 1|panel-added.txt");
    let st = h.cmd("PANELCLICK 0");
    assert!(st["panel"]["message"].as_str().unwrap_or("").contains("Added"), "zip panel add: {st}");
    assert_eq!(zip_names(&arc), vec!["panel-added.txt".to_string()], "zip after panel add");

    // --- Shell folders, network tree, UNC panel ---
    let st = h.cmd("PANEL shellfolders");
    assert_eq!(st["panel"]["kind"].as_str(), Some("shellfolders"), "{st}");
    assert!(rows_of(&st).len() >= 6, "shell folders list: {st}");
    let _ = h.cmd("PANELROW 0");
    let st = h.cmd("PANELCLICK 0");
    assert!(st["panel"]["message"].as_str().unwrap_or("").contains("Windows Explorer"), "shell target is opened with Windows Explorer: {st}");
    let _ = h.cmd("PANELROW 5");
    let _ = h.cmd("PANELCLICK 0");
    let st = h.wait_ready();
    let profile = std::env::var("USERPROFILE").unwrap_or_default();
    assert!(st["folder"].as_str().map_or(false, |f| f.eq_ignore_ascii_case(&profile)), "shell folder 'User profile' should open {profile}: {st}");
    let st = h.cmd("PANEL networktree");
    assert_eq!(st["panel"]["kind"].as_str(), Some("networktree"), "{st}");
    let rows = rows_of(&st);
    let details = details_of(&st);
    assert!(!rows.iter().any(|r| r.contains("No network computers")), "placeholder must not be a row: {rows:?}");
    for d in &details {
        assert!(d.is_empty() || d.starts_with("\\\\"), "network row detail must be a UNC path: {details:?}");
    }
    let st = h.cmd("PANEL unc");
    assert_eq!(st["panel"]["kind"].as_str(), Some("unc"), "{st}");
    assert_eq!(st["panel"]["fields"].as_array().map(|a| a.len()), Some(3), "unc fields: {st}");
    let _ = h.cmd("PANELFIELD 0|not-a-share");
    let _ = h.cmd("PANELFIELD 2|supersecretpw");
    let st = h.status();
    assert_eq!(st["panel"]["fields"][2].as_str(), Some("********"), "UNC password field must be masked: {st}");
    let st = h.cmd("PANELCLICK 0");
    let msg = st["panel"]["message"].as_str().unwrap_or("").to_string();
    assert!(msg.to_lowercase().contains("share") || msg.contains("UNC"), "invalid UNC share must be refused: {st}");
    assert!(!st.to_string().contains("supersecretpw"), "UNC password must not appear in status: {st}");
    assert_eq!(st["panel"]["fields"][2].as_str(), Some(""), "UNC password field must be cleared after Connect: {st}");
}
