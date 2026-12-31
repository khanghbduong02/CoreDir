//! Integration test for the coredir-contentd helper: stdio protocol, index,
//! search, update watcher off, status, clear and idle exit.

use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!("coredir-contentd-{}-{}", std::process::id(), tag));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

struct Helper {
    child: Child,
    stdin: std::process::ChildStdin,
    out: BufReader<std::process::ChildStdout>,
}

impl Helper {
    fn start(args: &[&str]) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_coredir-contentd"))
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn coredir-contentd");
        let stdin = child.stdin.take().unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        Self { child, stdin, out }
    }
    fn read(&mut self) -> Value {
        let mut line = String::new();
        self.out.read_line(&mut line).expect("read helper reply");
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("bad json {line:?}: {e}"))
    }
    fn send(&mut self, cmd: &str) -> Value {
        self.stdin.write_all(cmd.as_bytes()).unwrap();
        self.stdin.write_all(b"\n").unwrap();
        self.stdin.flush().unwrap();
        self.read()
    }
}

#[test]
fn stdio_index_search_watch_and_clear() {
    let td = temp_dir("stdio");
    let docs = td.join("docs");
    std::fs::create_dir_all(&docs).unwrap();
    std::fs::write(docs.join("a.txt"), "alpha content word").unwrap();
    let idx = td.join("index");
    let idx_s = idx.to_string_lossy().into_owned();
    let docs_s = docs.to_string_lossy().into_owned();
    let mut h = Helper::start(&["--stdio", "--index-dir", &idx_s, "--idle-ms", "30000"]);
    let ready = h.read();
    assert_eq!(ready["kind"], "ready");
    assert_eq!(ready["pipe"], "stdio");
    let r = h.send(&format!("INDEX {docs_s}"));
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(r["kind"], "index");
    assert_eq!(r["docs"], 1);
    assert!(r["text_bytes"].as_u64().unwrap() > 0);
    assert!(r["index_bytes"].as_u64().unwrap() > 0);
    assert_eq!(r["watching"], true, "watcher starts unless --no-watch");
    let r = h.send("SEARCH alpha");
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(r["total"], 1);
    assert_eq!(r["hits"][0]["name"], "a.txt");
    let r = h.send("SEARCH \"content word\"");
    assert_eq!(r["total"], 1);
    let r = h.send("SEARCH alpha nonsenseword");
    assert_eq!(r["total"], 0);
    let r = h.send("SEARCH size:>10xb");
    assert_eq!(r["ok"], false, "{r}");
    let r = h.send("STATUS");
    assert_eq!(r["kind"], "status");
    assert_eq!(r["docs"], 1);
    assert_eq!(r["folders"][0], docs_s);
    // Watcher: a new file is indexed after the debounce.
    std::fs::write(docs.join("b.md"), "brand new watch word").unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut found = false;
    while Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(250));
        let r = h.send("STATUS");
        if r["updates"].as_u64().unwrap_or(0) >= 1 {
            found = true;
            break;
        }
    }
    assert!(found, "watcher must index the new file");
    let r = h.send("SEARCH watch");
    assert_eq!(r["total"], 1, "{r}");
    let r = h.send("BOGUS");
    assert_eq!(r["kind"], "error");
    let r = h.send("CLEAR");
    assert_eq!(r["ok"], true);
    let r = h.send("STATUS");
    assert_eq!(r["docs"], 0);
    let r = h.send("QUIT");
    assert_eq!(r["kind"], "quit");
    let status = h.child.wait().unwrap();
    assert!(status.success());
    let _ = std::fs::remove_dir_all(&td);
}

#[test]
fn idle_timeout_exits_with_no_process_left() {
    let td = temp_dir("idle");
    let idx_s = td.join("index").to_string_lossy().into_owned();
    let mut h = Helper::start(&["--stdio", "--no-watch", "--index-dir", &idx_s, "--idle-ms", "400"]);
    let ready = h.read();
    assert_eq!(ready["kind"], "ready");
    let t = Instant::now();
    let status = h.child.wait().expect("wait for idle exit");
    assert!(status.success(), "idle exit code 0");
    let took = t.elapsed();
    assert!(took >= Duration::from_millis(300), "closed too early: {took:?}");
    assert!(took < Duration::from_secs(5), "idle close took too long: {took:?}");
    let _ = std::fs::remove_dir_all(&td);
}

#[test]
fn pipe_mode_index_search_quit() {
    use std::os::windows::io::FromRawHandle;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    let td = temp_dir("pipe");
    let docs = td.join("docs");
    std::fs::create_dir_all(&docs).unwrap();
    std::fs::write(docs.join("a.txt"), "pipe transport alpha word").unwrap();
    let idx_s = td.join("index").to_string_lossy().into_owned();
    let docs_s = docs.to_string_lossy().into_owned();
    let mut child = Command::new(env!("CARGO_BIN_EXE_coredir-contentd"))
        .args(["--pipe", "--index-dir", &idx_s, "--no-watch", "--idle-ms", "30000"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("spawn coredir-contentd");
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    out.read_line(&mut line).expect("read ready line");
    let ready: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(ready["kind"], "ready");
    let name = ready["pipe"].as_str().unwrap().to_string();
    assert!(name.contains("CoreDirContent."), "{name}");
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let handle = unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            GENERIC_READ.0 | GENERIC_WRITE.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    }
    .expect("connect helper pipe");
    let file = unsafe { std::fs::File::from_raw_handle(handle.0) };
    let mut w = file.try_clone().unwrap();
    let mut r = BufReader::new(file);
    let mut send = |cmd: &str| -> Value {
        w.write_all(cmd.as_bytes()).unwrap();
        w.write_all(b"\n").unwrap();
        w.flush().unwrap();
        let mut l = String::new();
        r.read_line(&mut l).unwrap();
        assert!(!l.is_empty(), "helper closed the pipe on {cmd}");
        serde_json::from_str(&l).unwrap_or_else(|e| panic!("bad json {l:?}: {e}"))
    };
    let st = send("STATUS");
    assert_eq!(st["kind"], "status");
    assert_eq!(st["docs"], 0);
    let idx = send(&format!("INDEX {docs_s}"));
    assert_eq!(idx["kind"], "index");
    assert_eq!(idx["ok"], true, "{idx}");
    assert_eq!(idx["docs"], 1);
    let s = send("SEARCH alpha");
    assert_eq!(s["ok"], true, "{s}");
    assert_eq!(s["total"], 1);
    assert_eq!(s["hits"][0]["name"], "a.txt");
    // The next reply must still arrive: a pending blocking read must not
    // stall the writer (D-100).
    let st = send("STATUS");
    assert_eq!(st["docs"], 1);
    let q = send("QUIT");
    assert_eq!(q["kind"], "quit");
    drop(r);
    drop(w);
    let status = child.wait().unwrap();
    assert!(status.success());
    let _ = std::fs::remove_dir_all(&td);
}

#[test]
fn error_replies_for_bad_commands() {
    let td = temp_dir("errors");
    let idx_s = td.join("index").to_string_lossy().into_owned();
    let mut h = Helper::start(&["--stdio", "--no-watch", "--index-dir", &idx_s, "--idle-ms", "30000"]);
    assert_eq!(h.read()["kind"], "ready");
    let r = h.send("SEARCH word");
    assert_eq!(r["ok"], false, "no index yet");
    let r = h.send("INDEX");
    assert_eq!(r["ok"], false);
    let r = h.send("INDEX Z:\\no\\such\\folder\\anywhere");
    assert_eq!(r["ok"], false);
    let r = h.send("SEARCH");
    assert_eq!(r["ok"], false);
    let r = h.send("STATUS");
    assert_eq!(r["docs"], 0);
    let _ = h.send("QUIT");
    let _ = h.child.wait();
    let _ = std::fs::remove_dir_all(&td);
}
