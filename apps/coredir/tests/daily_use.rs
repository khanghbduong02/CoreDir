//! Daily-use checks through the real app helper (`coredir.exe --stdio`):
//! archive extraction to the folder next to the archive (the action of the
//! archive right-click menu) and watched-folder versions (the "Watch folder"
//! button of the Versions panel plus `VERSIONSCAN`). Isolated temporary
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
        let dir = std::env::temp_dir().join(format!("coredir-daily-{tag}-{}-{n}", std::process::id()));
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

    fn ui(&mut self, cmd: &str) -> Value {
        self.drain();
        self.send(cmd);
        loop {
            let v = self.recv("ui status");
            if v["kind"].as_str() == Some("status") {
                return v;
            }
        }
    }

    fn p3(&mut self, cmd: &str, kind: &str) -> Value {
        self.drain();
        self.send(cmd);
        loop {
            let v = self.recv(kind);
            if v["kind"].as_str() == Some(kind) {
                return v;
            }
        }
    }

    fn open(&mut self, folder: &Path) -> Value {
        self.drain();
        self.send(&format!("OPEN {}", folder.display()));
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let st = self.status();
            if st["state"].as_str() == Some("ready") && st["folder"].as_str().is_some() {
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

fn board_strings(v: &Value, key: &str) -> Vec<String> {
    v[key]
        .as_array()
        .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
        .unwrap_or_default()
}

fn make_zip(path: &Path, entries: &[(&str, &[u8])]) {
    let f = std::fs::File::create(path).unwrap();
    let mut z = zip::ZipWriter::new(f);
    let opts = zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, data) in entries {
        z.start_file(*name, opts).unwrap();
        z.write_all(data).unwrap();
    }
    z.finish().unwrap();
}

#[test]
fn archive_extract_actions_use_the_folder_next_to_the_archive() {
    let td = TempDir::new("zip");
    let local = td.dir.clone();
    let work = local.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let zip = work.join("demo.zip");
    make_zip(&zip, &[("one.txt", b"first file"), ("sub/two.txt", b"second file")]);

    let mut h = Helper::start(&local);
    let ready = h.recv("ready");
    assert_eq!(ready["event"].as_str(), Some("ready"), "{ready}");

    // No archive open: EXTRACTALL fails without starting a worker.
    let rep = h.p3("EXTRACTALL", "extract");
    assert_eq!(rep["ok"].as_bool(), Some(false), "{rep}");
    assert!(rep["error"].as_str().unwrap_or("").contains("Open an archive first"), "{rep}");

    let st = h.open(&zip);
    let names = board_strings(&st, "visible_names");
    assert!(names.iter().any(|n| n == "one.txt"), "{names:?}");
    assert!(names.iter().any(|n| n == "sub"), "{names:?}");

    // Extract selected (one.txt) to <work>\demo.
    h.send("SELECT one.txt");
    let sel = h.recv("select reply");
    assert_eq!(sel["selected_names"][0].as_str(), Some("one.txt"), "{sel}");
    let dest = work.join("demo");
    let dest_s = dest.to_string_lossy().to_string();
    let rep = h.p3("EXTRACTSEL", "extract");
    assert_eq!(rep["ok"].as_bool(), Some(true), "{rep}");
    assert_eq!(rep["files"].as_u64(), Some(1), "{rep}");
    assert_eq!(rep["dest"].as_str(), Some(dest_s.as_str()), "{rep}");
    assert_eq!(std::fs::read_to_string(dest.join("one.txt")).unwrap(), "first file");
    assert!(!dest.join("sub").exists(), "selected extract must not write the other folder");

    // Extract all: both files, into a new sibling folder because `demo` now
    // exists (the first extraction must not be overwritten or merged into).
    let dest2 = work.join("demo (2)");
    let dest2_s = dest2.to_string_lossy().to_string();
    let rep = h.p3("EXTRACTALL", "extract");
    assert_eq!(rep["ok"].as_bool(), Some(true), "{rep}");
    assert_eq!(rep["files"].as_u64(), Some(2), "{rep}");
    assert_eq!(rep["dest"].as_str(), Some(dest2_s.as_str()), "{rep}");
    assert_eq!(std::fs::read_to_string(dest2.join("one.txt")).unwrap(), "first file");
    assert_eq!(std::fs::read_to_string(dest2.join("sub").join("two.txt")).unwrap(), "second file");
    assert_eq!(std::fs::read_to_string(dest.join("one.txt")).unwrap(), "first file");
    assert!(!dest.join("sub").exists(), "the first extraction folder must stay unchanged");
    // No temporary part files are left behind.
    let leftovers: Vec<_> = std::fs::read_dir(&dest2)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".coredir-part"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");

    h.send("QUIT");
    drop(h.child.stdin.take());
}

#[test]
fn watch_folder_button_and_version_scan_save_changed_files() {
    let td = TempDir::new("watch");
    let local = td.dir.clone();
    let src = local.join("docs");
    std::fs::create_dir_all(&src).unwrap();
    let alpha = src.join("alpha.txt");
    std::fs::write(&alpha, "one").unwrap();

    let mut h = Helper::start(&local);
    let ready = h.recv("ready");
    assert_eq!(ready["event"].as_str(), Some("ready"), "{ready}");
    let st = h.open(&src);
    assert!(board_strings(&st, "visible_names").iter().any(|n| n == "alpha.txt"), "{st}");

    // Baseline version for alpha.txt.
    let saved = h.p3(&format!("VERSIONSAVE {}", alpha.display()), "versions");
    assert_eq!(saved["ok"].as_bool(), Some(true), "{saved}");

    // Versions panel lists the new "Watch folder" button (index 3).
    h.send("SELECT alpha.txt");
    let sel = h.recv("select reply");
    assert_eq!(sel["selected_names"][0].as_str(), Some("alpha.txt"), "{sel}");
    let st = h.ui("PANEL versions");
    assert_eq!(st["panel"]["kind"].as_str(), Some("versions"), "{st}");
    let buttons = board_strings(&st["panel"], "buttons");
    assert_eq!(
        buttons,
        vec!["Restore", "Compare", "Save now", "Watch folder", "Close"],
        "{buttons:?}"
    );
    let st = h.ui("PANELCLICK 3");
    let msg = st["panel"]["message"].as_str().unwrap_or("");
    assert!(msg.contains("Folder is watched"), "{msg:?} {st}");

    // A change made after the watch is saved by VERSIONSCAN (what the window
    // timer sends every 20 seconds).
    std::fs::write(&alpha, "two").unwrap();
    let scan = h.p3("VERSIONSCAN", "versions");
    assert_eq!(scan["mode"].as_str(), Some("scan"), "{scan}");
    assert_eq!(scan["ok"].as_bool(), Some(true), "{scan}");
    assert_eq!(scan["saved"].as_u64(), Some(1), "{scan}");
    assert!(scan["watched"].as_u64().unwrap_or(0) >= 1, "{scan}");
    // While the panel is open, the scan result is shown in its message.
    let st = h.status();
    assert!(
        st["panel"]["message"].as_str().unwrap_or("").contains("saved 1 new version"),
        "{st}"
    );
    let list = h.p3(&format!("VERSIONS {}", alpha.display()), "versions");
    assert_eq!(list["versions"].as_array().map(|a| a.len()), Some(2), "{list}");

    // A second change is picked up too; a scan with no change saves nothing.
    std::fs::write(&alpha, "three").unwrap();
    let scan = h.p3("VERSIONSCAN", "versions");
    assert_eq!(scan["saved"].as_u64(), Some(1), "{scan}");
    let scan = h.p3("VERSIONSCAN", "versions");
    assert_eq!(scan["saved"].as_u64(), Some(0), "{scan}");
    let list = h.p3(&format!("VERSIONS {}", alpha.display()), "versions");
    assert_eq!(list["versions"].as_array().map(|a| a.len()), Some(3), "{list}");

    // Close (now button index 4).
    let st = h.ui("PANELCLICK 4");
    assert!(st["panel"].is_null(), "Close must close the panel: {st}");

    h.send("QUIT");
    drop(h.child.stdin.take());
}
