//! End-to-end check of the Phase 3 interactive UI through the real app helper
//! (`coredir.exe --stdio`): the Versions panel, Jobs window (form, add,
//! schedule cycle, run), Delete Vault sidebar + Shift+Delete hook, and the
//! Content search settings panel. Isolated temporary profile; nothing touches
//! the user's settings or files.

use coredir_core::settings::Settings;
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
        let dir = std::env::temp_dir().join(format!("coredir-p3ui-{tag}-{}-{n}", std::process::id()));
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

    /// Send a command and wait for the next status-kind reply (pending UI
    /// commands answer with STATUS).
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

    /// Send a Phase 3 helper command and wait for its raw JSON reply line.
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

#[test]
fn phase3_interactive_panels_work_end_to_end() {
    let td = TempDir::new("e2e");
    let local = td.dir.clone();
    let src = local.join("src");
    let target = local.join("saved");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::create_dir_all(&target).unwrap();
    let alpha = src.join("alpha.txt");
    let beta = src.join("beta.txt");
    std::fs::write(&alpha, "hello version one").unwrap();
    std::fs::write(&beta, "beta body").unwrap();

    let mut h = Helper::start(&local);
    let ready = h.recv("ready");
    assert_eq!(ready["event"].as_str(), Some("ready"), "{ready}");

    h.send(&format!("OPEN {}", src.display()));
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let st = h.status();
        if st["state"].as_str() == Some("ready") && st["folder"].as_str().is_some() {
            assert!(board_strings(&st, "visible_names").iter().any(|n| n == "alpha.txt"), "{st}");
            break;
        }
        assert!(Instant::now() < deadline, "folder did not load: {st}");
        std::thread::sleep(Duration::from_millis(25));
    }

    // ---- Shift+Delete hook: vault off -> refused, nothing deleted ----------
    h.drain();
    h.send("SELECT beta.txt");
    let st = h.recv("select reply");
    assert_eq!(st["kind"].as_str(), Some("status"), "{st}");
    assert_eq!(st["selected_names"][0].as_str(), Some("beta.txt"), "{st}");
    h.send("SHIFTDELETE");
    let v = h.recv("vault off reply");
    assert_eq!(v["kind"].as_str(), Some("vault"), "{v}");
    assert_eq!(v["mode"].as_str(), Some("add"), "{v}");
    assert_eq!(v["ok"].as_bool(), Some(false), "{v}");
    assert!(v["error"].as_str().unwrap_or("").contains("Delete Vault is off"), "{v}");
    assert!(beta.exists(), "vault off must not delete the file");

    // ---- Vault sidebar and panel -------------------------------------------
    h.p3("VAULT on", "vault");
    let st = h.ui("PANEL vault");
    assert_eq!(st["panel"]["kind"].as_str(), Some("vault"), "{st}");
    assert!(st["vault"]["enabled"].as_bool() == Some(true), "{st}");
    let sidebar = st["sidebar_items"].as_array().unwrap();
    assert!(sidebar.iter().any(|r| r["kind"].as_str() == Some("vault_header") && r["label"].as_str().unwrap_or("").contains("Delete Vault")), "{st}");
    let buttons = board_strings(&st["panel"], "buttons");
    assert!(buttons.contains(&"Turn off".to_string()), "{buttons:?}");
    assert!(buttons.contains(&"Restore".to_string()), "{buttons:?}");

    // Shift+Delete with the vault on moves the file into the vault.
    h.send("SHIFTDELETE");
    let add_reply = loop {
        let v = h.recv("vault add reply");
        if v["kind"].as_str() == Some("vault") && v["mode"].as_str() == Some("add") {
            break v;
        }
    };
    assert_eq!(add_reply["ok"].as_bool(), Some(true), "{add_reply}");
    assert_eq!(add_reply["added"].as_array().map(|a| a.len()), Some(1), "{add_reply}");
    assert!(!beta.exists(), "Shift+Delete must move the file out of the folder");
    let entry_id = add_reply["added"][0]["id"].as_str().unwrap().to_string();

    // Sidebar now lists the vault entry; wait for the follow-up status.
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let st = h.status();
        let sidebar = st["sidebar_items"].as_array().unwrap();
        if sidebar.iter().any(|r| r["kind"].as_str() == Some("vault_entry") && r["path"].as_str() == Some(entry_id.as_str())) {
            assert_eq!(st["vault"]["entries"].as_u64(), Some(1), "{st}");
            assert_eq!(st["panel"]["rows"].as_array().map(|a| a.len()), Some(1), "{st}");
            break;
        }
        assert!(Instant::now() < deadline, "vault sidebar entry missing: {st}");
        std::thread::sleep(Duration::from_millis(25));
    }
    let st = h.status();
    assert!(st["panel"]["rows"][0].as_str().unwrap_or("").contains("beta.txt"), "{st}");

    // Restore from the panel (button 1 = Restore).
    let st = h.ui("PANELCLICK 1");
    assert!(st["panel"]["message"].as_str().unwrap_or("").contains("Restored"), "{st}");
    assert_eq!(std::fs::read_to_string(&beta).unwrap(), "beta body");
    // Delete forever needs two clicks (button 3) but first restore again?
    // The restored entry is gone; wait for the follow-up list and close.
    let st = h.ui("PANELCLICK 6");
    assert!(st["panel"].is_null(), "Close must close the panel: {st}");

    // ---- Versions panel -----------------------------------------------------
    h.send(&format!("VERSIONSAVE {}", alpha.display()));
    loop {
        let v = h.recv("version save");
        if v["kind"].as_str() == Some("versions") {
            break;
        }
    }
    std::fs::write(&alpha, "hello version two").unwrap();
    h.drain();
    h.send("SELECT alpha.txt");
    let sel = h.recv("select reply");
    assert_eq!(sel["selected_names"][0].as_str(), Some("alpha.txt"), "{sel}");
    let st = h.ui("PANEL versions");
    assert_eq!(st["panel"]["kind"].as_str(), Some("versions"), "{st}");
    assert!(st["panel"]["title"].as_str().unwrap_or("").contains("alpha.txt"), "{st}");
    assert_eq!(st["panel"]["rows"].as_array().map(|a| a.len()), Some(1), "{st}");
    // Save version now (button 2) after the file changed.
    let st = h.ui("PANELCLICK 2");
    assert!(st["panel"]["message"].as_str().unwrap_or("").contains("Version saved"), "{st}");
    // Follow-up list request now has two versions.
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let st = h.status();
        if st["panel"]["rows"].as_array().map(|a| a.len()) == Some(2) {
            break;
        }
        assert!(Instant::now() < deadline, "versions list did not refresh: {st}");
        std::thread::sleep(Duration::from_millis(25));
    }
    // Restore the selected (first, oldest) version (button 0).
    let st = h.ui("PANELCLICK 0");
    assert!(st["panel"]["message"].as_str().unwrap_or("").contains("Restored version"), "{st}");
    assert_eq!(std::fs::read_to_string(&alpha).unwrap(), "hello version one");
    h.ui("PANEL close");

    // ---- Jobs window: form, add, schedule, run ------------------------------
    let st = h.ui("PANEL jobs");
    assert_eq!(st["panel"]["kind"].as_str(), Some("jobs"), "{st}");
    assert_eq!(st["panel"]["fields"][1].as_str(), Some(src.to_string_lossy().as_ref()), "{st}");
    let st = h.ui("PANELFIELD 0|AlphaMirror");
    assert_eq!(st["panel"]["fields"][0].as_str(), Some("AlphaMirror"), "{st}");
    let st = h.ui(&format!("PANELFIELD 2|{}", target.display()));
    assert_eq!(st["panel"]["fields"][2].as_str(), Some(target.to_string_lossy().as_ref()), "{st}");
    let st = h.ui("PANELCLICK 0");
    assert!(st["panel"]["message"].as_str().unwrap_or("").contains("Saved job job-1"), "{st}");
    assert!(st["panel"]["rows"][0].as_str().unwrap_or("").contains("AlphaMirror"), "{st}");
    // Schedule (button 5): off -> daily 02:00 UTC.
    let st = h.ui("PANELCLICK 5");
    assert!(st["panel"]["message"].as_str().unwrap_or("").contains("daily 02:00 UTC"), "{st}");
    assert!(st["panel"]["rows"][0].as_str().unwrap_or("").contains("daily 02:00 UTC"), "{st}");
    // Run now (button 2).
    let st = h.ui("PANELCLICK 2");
    let msg = st["panel"]["message"].as_str().unwrap_or("").to_string();
    assert!(msg.contains("Job job-1 finished"), "{st}");
    let copied = target.join("alpha.txt");
    assert_eq!(std::fs::read_to_string(&copied).unwrap(), "hello version one", "job run copied file");
    let st = h.ui("PANELCLICK 6");
    assert!(st["panel"].is_null(), "{st}");
    // Saved job is readable through the engine command with its schedule.
    let jobs = h.p3("JOBS", "jobs");
    let j = &jobs["jobs"][0];
    assert_eq!(j["id"].as_str(), Some("job-1"), "{jobs}");
    assert_eq!(j["schedule"].as_str(), Some("daily 02:00"), "{jobs}");
    assert_eq!(j["name"].as_str(), Some("AlphaMirror"), "{jobs}");

    // ---- Content search settings panel --------------------------------------
    let st = h.ui("PANEL content");
    assert_eq!(st["panel"]["kind"].as_str(), Some("content"), "{st}");
    let rows = board_strings(&st["panel"], "rows");
    assert!(rows.iter().any(|r| r == "State: On"), "{rows:?}");
    assert!(board_strings(&st["panel"], "buttons").contains(&"Clear index".to_string()), "{st}");
    assert_eq!(st["content_search"]["enabled"].as_bool(), Some(true), "{st}");
    // Turn off (button 0): setting saved and content_search.enabled false.
    let st = h.ui("PANELCLICK 0");
    assert_eq!(st["content_search"]["enabled"].as_bool(), Some(false), "{st}");
    let saved = std::fs::read_to_string(local.join("profile").join("settings.toml")).unwrap();
    assert!(saved.contains("content_search = false"), "{saved}");
    // Clear index needs two clicks; the first only arms the confirmation.
    let st = h.ui("PANELCLICK 3");
    assert!(st["panel"]["message"].as_str().unwrap_or("").contains("Click 'Clear index' again"), "{st}");
    assert_eq!(st["panel"]["confirm"].as_str(), Some("clear"), "{st}");
    // Turn back on (button 0) resets the armed clear.
    let st = h.ui("PANELCLICK 0");
    assert_eq!(st["content_search"]["enabled"].as_bool(), Some(true), "{st}");
    assert!(st["panel"]["confirm"].is_null(), "{st}");
    h.ui("PANEL close");

    h.send("QUIT");
    drop(h.child.stdin.take());
}

#[test]
fn content_setting_round_trips_in_saved_profile() {
    let s = Settings { content_search: false, ..Settings::default() };
    let parsed = coredir_core::settings::parse(&s.to_toml());
    assert!(!parsed.content_search);
    assert!(Settings::default().content_search);
}
