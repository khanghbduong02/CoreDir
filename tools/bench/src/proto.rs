//! Talk to a helper binary (`coredir.exe` for Phase 1A and later) and sample
//! process memory and CPU from outside.

use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};

pub const MB: f64 = 1024.0 * 1024.0;

#[derive(Clone, Copy, Debug, Default)]
pub struct ProcMem {
    pub private_ws: u64,
    pub private_commit: u64,
    pub working_set: u64,
}

/// Sample a process from outside (same API Task Manager uses for the Memory column).
pub fn sample_memory(pid: u32) -> Result<ProcMem, String> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
            .map_err(|e| format!("OpenProcess({pid}): {e}"))?;
        let mut pmc = PROCESS_MEMORY_COUNTERS_EX2::default();
        pmc.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
        let res = GetProcessMemoryInfo(
            handle,
            &mut pmc as *mut PROCESS_MEMORY_COUNTERS_EX2 as *mut PROCESS_MEMORY_COUNTERS,
            pmc.cb,
        );
        let _ = CloseHandle(handle);
        res.map_err(|e| format!("GetProcessMemoryInfo({pid}): {e}"))?;
        Ok(ProcMem {
            private_ws: pmc.PrivateWorkingSetSize as u64,
            private_commit: pmc.PrivateUsage as u64,
            working_set: pmc.WorkingSetSize as u64,
        })
    }
}

/// Total CPU time (kernel + user) of a process, in seconds.
pub fn sample_cpu_seconds(pid: u32) -> Result<f64, String> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
            .map_err(|e| format!("OpenProcess({pid}): {e}"))?;
        let mut creation = Default::default();
        let mut exit = Default::default();
        let mut kernel = Default::default();
        let mut user = Default::default();
        let res = GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user);
        let _ = CloseHandle(handle);
        res.map_err(|e| format!("GetProcessTimes({pid}): {e}"))?;
        let ticks = |ft: windows::Win32::Foundation::FILETIME| -> u64 {
            ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64
        };
        Ok((ticks(kernel) + ticks(user)) as f64 / 1e7)
    }
}

/// How long the bench waits for a helper's ready line, a command metric or a
/// cold metric before it gives up. A stalled worker must fail the run, not
/// hang the bench.
const READY_TIMEOUT_MS: u64 = 30_000;
const COMMAND_TIMEOUT_MS: u64 = 60_000;
const COLD_TIMEOUT_MS: u64 = 30_000;
/// How long a closing helper gets to exit by itself before it is killed.
const EXIT_WAIT_MS: u64 = 3000;

/// Read JSON lines from a child's stdout on a reader thread so every wait can
/// have a timeout.
fn spawn_line_reader(stdout: ChildStdout) -> Receiver<Result<Value, String>> {
    let (tx, rx) = mpsc::channel();
    let _ = std::thread::Builder::new()
        .name("json-reader".into())
        .spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) => {
                        let _ = tx.send(Err("process closed stdout before sending a metric".into()));
                        break;
                    }
                    Ok(_) => {
                        let t = line.trim();
                        if t.is_empty() {
                            continue;
                        }
                        match serde_json::from_str::<Value>(t) {
                            Ok(v) => {
                                if tx.send(Ok(v)).is_err() {
                                    break;
                                }
                            }
                            Err(e) => {
                                let _ = tx.send(Err(format!("bad JSON line '{t}': {e}")));
                                break;
                            }
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(Err(format!("read stdout: {e}")));
                        break;
                    }
                }
            }
        });
    rx
}

fn recv_line(
    rx: &Receiver<Result<Value, String>>,
    who: &str,
    timeout_ms: u64,
    what: &str,
) -> Result<Value, String> {
    match rx.recv_timeout(Duration::from_millis(timeout_ms)) {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => Err(format!("{who}: {e}")),
        Err(RecvTimeoutError::Timeout) => {
            Err(format!("{who}: no {what} within {timeout_ms} ms (helper hung?)"))
        }
        Err(RecvTimeoutError::Disconnected) => {
            Err(format!("{who}: stdout reader stopped before {what}"))
        }
    }
}

/// Wait up to `wait_ms` for the child to exit by itself, then kill it.
fn wait_or_kill(child: &mut Child, wait_ms: u64) {
    let deadline = Instant::now() + Duration::from_millis(wait_ms);
    loop {
        match child.try_wait() {
            Ok(Some(_)) | Err(_) => return,
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
}

fn close_graceful(child: &mut Child, stdin: &mut Option<ChildStdin>) {
    if let Some(mut s) = stdin.take() {
        let _ = writeln!(s, "QUIT");
        let _ = s.flush();
        // Dropping stdin closes the pipe; the helper also exits on EOF.
    }
    wait_or_kill(child, EXIT_WAIT_MS);
}

/// A warm helper process (`--stdio`), already showing its empty window.
/// `ready` is the helper's ready JSON line (renderer, DPI, visible rows, ...).
pub struct HelperSession {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<Result<Value, String>>,
    pid: u32,
    who: String,
    ready: Value,
}

impl HelperSession {
    pub fn start(exe: &Path, who: &str) -> Result<Self, String> {
        Self::start_env(exe, who, &[])
    }

    /// Start a helper with extra environment variables (for example
    /// `COREDIR_LOCAL_DIR` to give an ops run its own journal directory).
    pub fn start_env(exe: &Path, who: &str, envs: &[(&str, &str)]) -> Result<Self, String> {
        let mut cmd = Command::new(exe);
        cmd.arg("--stdio");
        for (k, v) in envs {
            cmd.env(k, v);
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| format!("start {}: {e}", exe.display()))?;
        let pid = child.id();
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().ok_or("no stdout pipe")?;
        let lines = spawn_line_reader(stdout);
        let ready = match recv_line(&lines, who, READY_TIMEOUT_MS, "ready line") {
            Ok(v) => v,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e);
            }
        };
        if ready["event"].as_str() != Some("ready") {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("{who}: expected ready, got {ready}"));
        }
        Ok(Self { child, stdin, lines, pid, who: who.to_string(), ready })
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// The ready JSON line printed once the window and backends are initialized.
    pub fn ready(&self) -> &Value {
        &self.ready
    }

    /// Send one command line and wait for its metric line. Returns (metric, round-trip ms).
    pub fn send(&mut self, cmd: &str) -> Result<(Value, f64), String> {
        self.send_timeout(cmd, COMMAND_TIMEOUT_MS)
    }

    /// Like `send`, with a caller-chosen read timeout.
    pub fn send_timeout(&mut self, cmd: &str, timeout_ms: u64) -> Result<(Value, f64), String> {
        let who = self.who.clone();
        let t0 = Instant::now();
        self.send_nowait(cmd)?;
        let v = recv_line(&self.lines, &who, timeout_ms, "metric line")?;
        let wall_ms = t0.elapsed().as_secs_f64() * 1000.0;
        if v["event"].as_str() == Some("error") {
            return Err(format!(
                "{who} error: {}",
                v["message"].as_str().unwrap_or("unknown")
            ));
        }
        Ok((v, wall_ms))
    }

    /// Read the next metric/event JSON line from the helper (for commands sent
    /// with `send_nowait`).
    pub fn recv(&mut self, timeout_ms: u64) -> Result<Value, String> {
        let who = self.who.clone();
        recv_line(&self.lines, &who, timeout_ms, "metric line")
    }

    /// Write one command line without waiting for its reply (kill-safety tests
    /// kill the helper before a reply can arrive).
    pub fn send_nowait(&mut self, cmd: &str) -> Result<(), String> {
        let stdin = self.stdin.as_mut().ok_or("session stdin closed")?;
        writeln!(stdin, "{cmd}").map_err(|e| format!("write command: {e}"))?;
        stdin.flush().map_err(|e| format!("flush command: {e}"))
    }

    /// Kill the helper at once (kill-safety tests) without waiting for a reply.
    pub fn kill_now(&mut self) {
        self.stdin = None;
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    pub fn close(&mut self) {
        if self.stdin.is_some() {
            close_graceful(&mut self.child, &mut self.stdin);
        }
    }
}

impl Drop for HelperSession {
    fn drop(&mut self) {
        self.close();
    }
}

pub struct ColdResult {
    pub metric: Value,
    pub wall_ms: f64,
    pub mem: ProcMem,
}

/// Start a fresh process in `--bench` mode and measure from spawn to first frame report.
pub fn run_cold(exe: &Path, args: &[String]) -> Result<ColdResult, String> {
    let who = format!(
        "{} --bench",
        exe.file_name().and_then(|s| s.to_str()).unwrap_or("helper")
    );
    let t0 = Instant::now();
    let mut child = Command::new(exe)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| format!("start {}: {e}", exe.display()))?;
    let pid = child.id();
    let stdout = child.stdout.take().ok_or("no stdout pipe")?;
    let lines = spawn_line_reader(stdout);
    let metric = match recv_line(&lines, &who, COLD_TIMEOUT_MS, "metric line") {
        Ok(m) => m,
        Err(e) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
    };
    let wall_ms = t0.elapsed().as_secs_f64() * 1000.0;
    if metric["event"].as_str() != Some("metric") || metric["kind"].as_str() == Some("error") {
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("{who} failed: {metric}"));
    }
    let mem = sample_memory(pid)?;
    // Closing stdin lets the process exit cleanly.
    drop(child.stdin.take());
    wait_or_kill(&mut child, EXIT_WAIT_MS);
    Ok(ColdResult { metric, wall_ms, mem })
}

/// Value of a numeric JSON field, with a clear error when missing.
pub fn num(v: &Value, key: &str) -> Result<f64, String> {
    v.get(key)
        .and_then(|x| x.as_f64())
        .ok_or_else(|| format!("metric JSON has no numeric '{key}': {v}"))
}

fn find_exe(name: &str, explicit: Option<&str>, label: &str) -> Result<PathBuf, String> {
    if let Some(p) = explicit {
        let path = PathBuf::from(p);
        if path.is_file() {
            return Ok(path);
        }
        return Err(format!("{label} binary not found: {}", path.display()));
    }
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_default();
    for dir in [exe_dir, PathBuf::from("target/release"), PathBuf::from("target/debug")] {
        let cand = dir.join(name);
        if cand.is_file() {
            return Ok(cand);
        }
    }
    Err(format!(
        "{name} not found next to coredir-bench; build it with: cargo build --release"
    ))
}

/// Find the CoreDir app binary next to the bench exe, or at the given path.
pub fn resolve_app(explicit: Option<&str>) -> Result<PathBuf, String> {
    find_exe("coredir.exe", explicit, "coredir")
}
