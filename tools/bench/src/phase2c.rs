//! Phase 2C scenarios: preview pane (`coredir-preview.exe`, Phase 2C).
//!
//! Gate 2C (build plan): image <= 100 ms, video first frame + 3 s seek preview
//! <= 200 ms, text <= 50 ms, PDF first page <= 300 ms, manager private working
//! set <= 35 MB over 50 open/close cycles, helper RAM <= 120 MB, killing the
//! helper never closes the manager (the pane shows "Preview failed" and the
//! next preview starts a new helper). Files over 200 MB are skipped and text
//! over 16 MB is skipped.
//!
//! Scenarios:
//!   preview-image    app: open a 1920x1200 JPEG (cold: first preview starts
//!                    the helper), measure `image_ms`, sample `helper_ws_mb`.
//!   preview-formats  helper direct (bench-owned shared surface): PNG, JPEG,
//!                    WebP, GIF, BMP and AVIF quadrants decode with the right
//!                    colors.
//!   preview-text     app (helper warm): UTF-8, UTF-16 LE/BE, ANSI detection,
//!                    first line, 16 MB file ok, 17 MB file skipped.
//!   preview-video    app: MP4 first frame (red) <= 200 ms, automatic
//!                    `SEEK 3000` second frame (blue), changed pixels.
//!   preview-pdf      app: 3-page PDF first page <= 300 ms, page stepping
//!                    next/prev/number/clamp, page colors.
//!   preview-cycles   app: 201 MB file skipped, 50 open/close cycles, manager
//!                    RAM <= 35 MB, helper killed -> "Preview failed", manager
//!                    alive, next preview starts a new helper.
//!   preview-idle     helper direct: default idle 60,000 ms, `--idle-ms` exit,
//!                    idle timer reset by a command.
//!
//! Fixtures: `tools/bench/samples/` holds the still pictures and the MP4
//! clip (made with ffmpeg 6.1.1); text files, the 3-page PDF and the 201 MB
//! file are written at run time under `target/bench-preview/`.
//!
//! Timing notes: `ms` is the reply time of the helper command from write to
//! painted reply (helper work + surface copy + manager paint). The first
//! preview of an app session also starts `coredir-preview.exe` (cold). The
//! text gate (<= 50 ms) is measured with the helper already running (warm
//! switch); the cold helper start is reported in `text_helper_ms` (decode +
//! draw inside the helper).

use crate::csv::Row;
use crate::phase1::{add, run_table};
use crate::proto::{num, sample_memory, HelperSession, MB};
use crate::scenarios::{Ctx, Gate, ScenarioDef};
use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::System::Memory::{
    CreateFileMappingW, MapViewOfFile, UnmapViewOfFile, FILE_MAP_ALL_ACCESS,
    MEMORY_MAPPED_VIEW_ADDRESS, PAGE_READWRITE,
};
use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};

/// Gate 2C limits (build plan milestone 2C).
pub const PREVIEW_IMAGE_LIMIT_MS: f64 = 100.0;
pub const PREVIEW_VIDEO_LIMIT_MS: f64 = 200.0;
pub const PREVIEW_TEXT_LIMIT_MS: f64 = 50.0;
pub const PREVIEW_PDF_LIMIT_MS: f64 = 300.0;
pub const PREVIEW_MANAGER_RAM_MB: f64 = 35.0;
pub const PREVIEW_HELPER_RAM_MB: f64 = 120.0;
pub const PREVIEW_CYCLES: f64 = 50.0;
pub const PREVIEW_FORMATS: f64 = 6.0;
pub const PREVIEW_IDLE_MS: f64 = 60_000.0;
pub const PREVIEW_MAX_FILE_MB: u64 = 200;
pub const PREVIEW_MAX_TEXT_MB: u64 = 16;
pub const PREVIEW_PDF_PAGES: f64 = 3.0;

const SAMPLES: [&str; 8] = [
    "photo.jpg",
    "small.png",
    "small.jpg",
    "small.webp",
    "small.bmp",
    "small.gif",
    "small.avif",
    "clip.mp4",
];

pub const PHASE2C: &[ScenarioDef] = &[
    ScenarioDef {
        name: "preview-image",
        title: "Preview pane: 1920x1200 JPEG first frame (<= 100 ms), helper private working set (<= 120 MB)",
        set: "none",
        gates: &[
            Gate { metric: "image_ms", limit: PREVIEW_IMAGE_LIMIT_MS, min: Some(0.0), limit_pass_with_work: None, unit: "ms", label: "Phase 2C gate" },
            Gate { metric: "helper_ws_mb", limit: PREVIEW_HELPER_RAM_MB, min: Some(0.0), limit_pass_with_work: None, unit: "MB", label: "Phase 2C gate" },
            Gate { metric: "image_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 2C gate" },
        ],
        run: run_preview_image,
    },
    ScenarioDef {
        name: "preview-formats",
        title: "Preview helper: PNG, JPEG, WebP, GIF, BMP, AVIF decode and fit to the pane (quadrant colors)",
        set: "none",
        gates: &[
            Gate { metric: "formats", limit: PREVIEW_FORMATS, min: Some(PREVIEW_FORMATS), limit_pass_with_work: None, unit: "formats", label: "Phase 2C gate" },
            Gate { metric: "format_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 2C gate" },
        ],
        run: run_preview_formats,
    },
    ScenarioDef {
        name: "preview-text",
        title: "Preview pane: text encodings (UTF-8, UTF-16 LE/BE, ANSI), first line, <= 50 ms warm switch, 16 MB ok, 17 MB skipped",
        set: "none",
        gates: &[
            Gate { metric: "text_ms", limit: PREVIEW_TEXT_LIMIT_MS, min: Some(0.0), limit_pass_with_work: None, unit: "ms", label: "Phase 2C gate" },
            Gate { metric: "text_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 2C gate" },
        ],
        run: run_preview_text,
    },
    ScenarioDef {
        name: "preview-video",
        title: "Preview pane: MP4 first frame + 3 s seek preview (<= 200 ms), changed pixels on the seek frame",
        set: "none",
        gates: &[
            Gate { metric: "video_first_ms", limit: PREVIEW_VIDEO_LIMIT_MS, min: Some(0.0), limit_pass_with_work: None, unit: "ms", label: "Phase 2C gate" },
            Gate { metric: "video_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 2C gate" },
        ],
        run: run_preview_video,
    },
    ScenarioDef {
        name: "preview-pdf",
        title: "Preview pane: 3-page PDF first page (<= 300 ms) and page stepping next/prev/number/clamp",
        set: "none",
        gates: &[
            Gate { metric: "pdf_ms", limit: PREVIEW_PDF_LIMIT_MS, min: Some(0.0), limit_pass_with_work: None, unit: "ms", label: "Phase 2C gate" },
            Gate { metric: "pdf_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 2C gate" },
        ],
        run: run_preview_pdf,
    },
    ScenarioDef {
        name: "preview-cycles",
        title: "Preview pane: 201 MB file skipped, 50 open/close cycles, manager RAM <= 35 MB, helper kill shows Preview failed and the next preview starts a new helper",
        set: "none",
        gates: &[
            Gate { metric: "private_ws_mb", limit: PREVIEW_MANAGER_RAM_MB, min: Some(0.0), limit_pass_with_work: None, unit: "MB", label: "Phase 2C gate" },
            Gate { metric: "cycles_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 2C gate" },
        ],
        run: run_preview_cycles,
    },
    ScenarioDef {
        name: "preview-idle",
        title: "Preview helper: default idle timeout 60,000 ms, --idle-ms close, idle timer reset by a command",
        set: "none",
        gates: &[
            Gate { metric: "idle_ms", limit: PREVIEW_IDLE_MS, min: Some(PREVIEW_IDLE_MS), limit_pass_with_work: None, unit: "ms", label: "Phase 2C gate" },
            Gate { metric: "idle_closed", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 2C gate" },
            Gate { metric: "idle_reset_ok", limit: 1.0, min: Some(1.0), limit_pass_with_work: None, unit: "bool", label: "Phase 2C gate" },
        ],
        run: run_preview_idle,
    },
];

pub fn run_app_2c(ctx: &Ctx, runs: u32, filter: &[String], print: bool) -> Result<Vec<Row>, String> {
    run_table(ctx, runs, filter, print, PHASE2C, "Phase 2C")
}

// ------------------------------------------------------------ fixtures ---

fn fixtures_dir() -> PathBuf {
    PathBuf::from("target").join("bench-preview")
}

fn write_if_missing(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Ok(m) = std::fs::metadata(path) {
        if m.len() == bytes.len() as u64 {
            return Ok(());
        }
    }
    std::fs::write(path, bytes).map_err(|e| format!("write {}: {e}", path.display()))
}

/// A 3-page PDF (300 x 400 pt): page 1 red, page 2 green, page 3 blue, each
/// with a short white label. Built by hand so the bench needs no PDF library.
pub fn make_pdf_3_pages() -> Vec<u8> {
    let pages: [(&str, &str, &str); 3] = [
        ("0.85 0.10 0.10", "Page 1", "red"),
        ("0.10 0.70 0.15", "Page 2", "green"),
        ("0.10 0.20 0.85", "Page 3", "blue"),
    ];
    let mut objs: Vec<Vec<u8>> = Vec::new();
    // 1 catalog, 2 pages, 3/5/7 page objects, 4/6/8 content streams, 9 font.
    objs.push(b"<< /Type /Catalog /Pages 2 0 R >>".to_vec());
    objs.push(b"<< /Type /Pages /Kids [3 0 R 5 0 R 7 0 R] /Count 3 >>".to_vec());
    for (i, (rgb, label, _)) in pages.iter().enumerate() {
        let page_obj = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] /Resources << /Font << /F1 9 0 R >> >> /Contents {} 0 R >>",
            4 + 2 * i
        );
        objs.push(page_obj.into_bytes());
        let content = format!(
            "q {rgb} rg 0 0 300 400 re f Q BT /F1 24 Tf 1 1 1 rg 1 0 0 1 90 190 Tm ({label}) Tj ET"
        );
        objs.push(format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()).into_bytes());
    }
    objs.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec());
    // ASCII only, so byte offsets and the lossy string offsets agree.
    let mut out: Vec<u8> = b"%PDF-1.4\n".to_vec();
    let mut offsets: Vec<usize> = Vec::new();
    for (i, body) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n", objs.len() + 1).as_bytes());
    out.extend_from_slice(b"0000000000 65535 f \n");
    for off in &offsets {
        out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objs.len() + 1
        )
        .as_bytes(),
    );
    out
}

fn utf16_bytes(text: &str, le: bool) -> Vec<u8> {
    let mut out = if le { vec![0xFF, 0xFE] } else { vec![0xFE, 0xFF] };
    for u in text.encode_utf16() {
        if le {
            out.extend_from_slice(&u.to_le_bytes());
        } else {
            out.extend_from_slice(&u.to_be_bytes());
        }
    }
    out
}

fn ensure_fixtures() -> Result<PathBuf, String> {
    let dir = fixtures_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let samples = PathBuf::from("tools").join("bench").join("samples");
    for name in SAMPLES {
        let dst = dir.join(name);
        if !dst.is_file() {
            let src = samples.join(name);
            std::fs::copy(&src, &dst).map_err(|e| format!("copy {}: {e}", src.display()))?;
        }
    }
    // ~180 KB UTF-8 text, 3,000 lines.
    let mut utf8 = String::with_capacity(190_000);
    for i in 1..=3000 {
        utf8.push_str(&format!(
            "line {i:04}: the quick brown fox jumps over the lazy dog 0123456789 abcdefghijklmnopqrstuvwxyz\n"
        ));
    }
    write_if_missing(&dir.join("sample_utf8.txt"), utf8.as_bytes())?;
    // Ten-line samples: enough ink in the pane for the frame check.
    let mut le = String::from("hello utf16 le caf\u{e9}\n");
    let mut be = String::from("big endian text\n");
    for i in 1..=9 {
        le.push_str(&format!("utf16 little endian line {i}: caf\u{e9} \u{20ac} 10 \u{b0}C\n"));
        be.push_str(&format!("utf16 big endian line {i}: caf\u{e9} \u{20ac} 10 \u{b0}C\n"));
    }
    write_if_missing(&dir.join("sample_utf16le.txt"), &utf16_bytes(&le, true))?;
    write_if_missing(&dir.join("sample_utf16be.txt"), &utf16_bytes(&be, false))?;
    let mut ansi = String::from("caf\u{e9} \u{20ac} 10 \u{b0}C\r\n");
    for i in 1..=9 {
        ansi.push_str(&format!("plain ansi line {i}: caf\u{e9} \u{20ac} 10 \u{b0}C\r\n"));
    }
    let mut ansi_bytes = Vec::new();
    for ch in ansi.chars() {
        let cp = ch as u32;
        match cp {
            0x20AC => ansi_bytes.push(0x80),
            0xE9 | 0xB0 => ansi_bytes.push(cp as u8),
            _ => ansi_bytes.push(cp as u8),
        }
    }
    write_if_missing(&dir.join("sample_ansi.txt"), &ansi_bytes)?;
    // Exactly 16 MiB of text (ok) and 17 MiB (skipped).
    let line = b"big text line 0123456789 abcdefghijklmnopqrstuvwxyz ABCDEFGHIJKLMNOPQRSTUVWXYZ\n";
    let mut big16 = Vec::with_capacity(16 * 1024 * 1024);
    while big16.len() < 16 * 1024 * 1024 {
        big16.extend_from_slice(line);
    }
    big16.truncate(16 * 1024 * 1024);
    write_if_missing(&dir.join("big16.txt"), &big16)?;
    let mut too17 = Vec::with_capacity(17 * 1024 * 1024);
    while too17.len() < 17 * 1024 * 1024 {
        too17.extend_from_slice(line);
    }
    too17.truncate(17 * 1024 * 1024);
    write_if_missing(&dir.join("too17.txt"), &too17)?;
    write_if_missing(&dir.join("pages.pdf"), &make_pdf_3_pages())?;
    // 201 MB file: set_len reserves the size without writing data.
    let big = dir.join("big201.bin");
    let need = (PREVIEW_MAX_FILE_MB + 1) * 1024 * 1024;
    let ok_size = std::fs::metadata(&big).map(|m| m.len() >= need).unwrap_or(false);
    if !ok_size {
        let f = std::fs::File::create(&big).map_err(|e| format!("create {}: {e}", big.display()))?;
        f.set_len(need).map_err(|e| format!("set_len {}: {e}", big.display()))?;
    }
    // Plain paths without the \\?\ prefix.
    let abs = std::fs::canonicalize(&dir).unwrap_or(dir);
    let s = abs.to_string_lossy().into_owned();
    Ok(PathBuf::from(s.strip_prefix(r"\\?\").map(|x| x.to_string()).unwrap_or(s)))
}

fn preview_exe(ctx: &Ctx) -> PathBuf {
    ctx.app.with_file_name("coredir-preview.exe")
}

// ------------------------------------------------- helper direct driver ---

/// Bench-owned shared surface (64-byte header + top-down BGRA pixels),
/// created the same way the manager creates it.
struct BenchSurface {
    mapping: HANDLE,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
    name: String,
    w: u32,
    h: u32,
}

impl BenchSurface {
    fn create(w: u32, h: u32, tag: u32) -> Result<Self, String> {
        let name = format!("Local\\CoreDirPreviewBench.{}.{}", std::process::id(), tag);
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        let size = 64usize + w as usize * h as usize * 4;
        let mapping = unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                None,
                PAGE_READWRITE,
                (size >> 32) as u32,
                size as u32,
                PCWSTR(wide.as_ptr()),
            )
        }
        .map_err(|e| format!("CreateFileMappingW: {e}"))?;
        let view = unsafe { MapViewOfFile(mapping, FILE_MAP_ALL_ACCESS, 0, 0, size) };
        if view.Value.is_null() {
            unsafe {
                let _ = CloseHandle(mapping);
            }
            return Err("MapViewOfFile failed (bench surface)".into());
        }
        Ok(Self { mapping, view, name, w, h })
    }

    fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = 64 + ((y.min(self.h - 1) * self.w + x.min(self.w - 1)) as usize) * 4;
        unsafe {
            let p = (self.view.Value as *const u8).add(i);
            [*p, *p.add(1), *p.add(2), *p.add(3)]
        }
    }

    fn header_kind(&self) -> u32 {
        unsafe { std::ptr::read_volatile((self.view.Value as *const u32).add(4)) }
    }
}

impl Drop for BenchSurface {
    fn drop(&mut self) {
        unsafe {
            let _ = UnmapViewOfFile(self.view);
            let _ = CloseHandle(self.mapping);
        }
    }
}

/// Direct driver of `coredir-preview.exe --stdio` (no manager).
struct PreviewProc {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<Result<String, String>>,
    who: String,
}

impl PreviewProc {
    fn start(exe: &Path, idle_ms: Option<u64>) -> Result<Self, String> {
        if !exe.is_file() {
            return Err(format!("preview helper not found: {}", exe.display()));
        }
        let mut cmd = Command::new(exe);
        cmd.arg("--stdio");
        if let Some(ms) = idle_ms {
            cmd.arg("--idle-ms").arg(ms.to_string());
        }
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let mut child = cmd.spawn().map_err(|e| format!("start {}: {e}", exe.display()))?;
        let pid = child.id();
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().ok_or("preview helper has no stdout")?;
        let (tx, rx) = mpsc::channel::<Result<String, String>>();
        std::thread::spawn(move || {
            let mut rd = BufReader::new(stdout);
            let mut line = String::new();
            loop {
                line.clear();
                match rd.read_line(&mut line) {
                    Ok(0) => break,
                    Ok(_) => {
                        let t = line.trim();
                        if t.is_empty() {
                            continue;
                        }
                        if tx.send(Ok(t.to_string())).is_err() {
                            break;
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(Err(format!("read stdout: {e}")));
                        break;
                    }
                }
            }
        });
        Ok(Self { child, stdin, lines: rx, who: format!("coredir-preview[{pid}]") })
    }

    fn send(&mut self, cmd: &str, timeout_ms: u64) -> Result<(Value, f64), String> {
        let t0 = Instant::now();
        {
            let s = self.stdin.as_mut().ok_or("preview helper stdin closed")?;
            writeln!(s, "{cmd}").map_err(|e| format!("preview helper write: {e}"))?;
            s.flush().map_err(|e| format!("preview helper flush: {e}"))?;
        }
        let line = match self.lines.recv_timeout(Duration::from_millis(timeout_ms)) {
            Ok(Ok(l)) => l,
            Ok(Err(e)) => return Err(format!("{}: {e}", self.who)),
            Err(_) => return Err(format!("{}: no reply to '{cmd}' within {timeout_ms} ms", self.who)),
        };
        let v: Value = serde_json::from_str(&line).map_err(|e| format!("bad JSON '{line}': {e}"))?;
        Ok((v, t0.elapsed().as_secs_f64() * 1000.0))
    }

    /// Wait for the process to end by itself. Returns (exit code, ms waited).
    fn wait_exit(&mut self, timeout_ms: u64) -> (Option<i32>, f64) {
        let t0 = Instant::now();
        loop {
            match self.child.try_wait() {
                Ok(Some(st)) => return (Some(st.code().unwrap_or(-1)), t0.elapsed().as_secs_f64() * 1000.0),
                Ok(None) => {}
                Err(_) => return (None, t0.elapsed().as_secs_f64() * 1000.0),
            }
            if t0.elapsed() >= Duration::from_millis(timeout_ms) {
                return (None, t0.elapsed().as_secs_f64() * 1000.0);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn close(&mut self) -> Option<i32> {
        if let Some(mut s) = self.stdin.take() {
            let _ = writeln!(s, "QUIT");
            let _ = s.flush();
        }
        let (code, _) = self.wait_exit(1500);
        if code.is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        code
    }
}

impl Drop for PreviewProc {
    fn drop(&mut self) {
        if self.stdin.is_some() {
            self.close();
        } else {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

// -------------------------------------------------------------- helpers ---

fn jbool(v: &Value, key: &str) -> bool {
    v.get(key).and_then(|x| x.as_bool()).unwrap_or(false)
}

fn jstr<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(|x| x.as_str()).unwrap_or("")
}

fn jnum(v: &Value, key: &str) -> f64 {
    v.get(key).and_then(|x| x.as_f64()).unwrap_or(-1.0)
}

fn rgb(v: &Value, r: &str, g: &str, b: &str) -> [f64; 3] {
    [jnum(v, r), jnum(v, g), jnum(v, b)]
}

/// True when `a` is clearly above both other channels.
fn dominant(c: [f64; 3], main: usize, margin: f64) -> bool {
    if c.iter().any(|x| *x < 0.0) {
        return false;
    }
    let others: Vec<f64> = c.iter().enumerate().filter(|(i, _)| *i != main).map(|(_, x)| *x).collect();
    c[main] >= others[0] + margin && c[main] >= others[1] + margin
}

/// One preview reply of the app must show a painted ready frame of `kind`.
fn app_ready(v: &Value, kind: &str) -> bool {
    jstr(v, "kind") == "preview"
        && jbool(v, "ok")
        && jstr(v, "state") == "ready"
        && jstr(v, "preview_kind") == kind
        && jbool(v, "painted")
        && jbool(v, "frame_ok")
        && jnum(v, "helper_pid") > 0.0
        && jnum(v, "surface_w") > 0.0
        && jnum(v, "surface_h") > 0.0
}

fn local_dir(ctx: &Ctx, name: &str) -> Result<String, String> {
    let _ = ctx;
    let dir = fixtures_dir().join(format!("local-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    Ok(dir.to_string_lossy().to_string())
}

/// Poll STATUS until the preview part matches, or fail with the last state.
fn poll_preview<F: Fn(&Value) -> bool>(sess: &mut HelperSession, timeout_ms: u64, what: &str, pred: F) -> Result<Value, String> {
    let t0 = Instant::now();
    loop {
        let (st, _) = sess.send("STATUS")?;
        let prev = st.get("preview").cloned().unwrap_or(Value::Null);
        if pred(&prev) {
            return Ok(st);
        }
        if t0.elapsed() >= Duration::from_millis(timeout_ms) {
            return Err(format!("preview {what} not reached within {timeout_ms} ms: {prev}"));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn kill_pid(pid: u32) -> Result<(), String> {
    unsafe {
        let h = OpenProcess(PROCESS_TERMINATE, false, pid).map_err(|e| format!("OpenProcess({pid}): {e}"))?;
        let res = TerminateProcess(h, 1).map_err(|e| format!("TerminateProcess({pid}): {e}"));
        let _ = CloseHandle(h);
        res
    }
}

// ------------------------------------------------------- preview-image ---

fn run_preview_image(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let fix = ensure_fixtures()?;
    let local = local_dir(ctx, "image")?;
    let photo = fix.join("photo.jpg").to_string_lossy().to_string();
    let small = fix.join("small.png").to_string_lossy().to_string();
    let mut sess = HelperSession::start_env(ctx.app, "preview-image", &[("COREDIR_LOCAL_DIR", local.as_str())])?;
    let mut ok = true;
    let mut detail = String::new();
    // Cold: the first preview of the session starts coredir-preview.exe.
    let (v, _wall) = sess.send(&format!("PREVIEW {photo}"))?;
    let image_ms = num(&v, "ms")?;
    let checks = app_ready(&v, "image")
        && jnum(&v, "src_width") == 1920.0
        && jnum(&v, "src_height") == 1200.0;
    if !checks {
        ok = false;
        detail.push_str(&format!("cold photo preview failed ({v}); "));
    }
    let helper_pid = jnum(&v, "helper_pid") as u32;
    let helper_ws_mb = if helper_pid > 0 {
        sample_memory(helper_pid).map(|m| m.private_ws as f64 / MB).unwrap_or(-1.0)
    } else {
        -1.0
    };
    if helper_ws_mb < 0.0 || helper_ws_mb > PREVIEW_HELPER_RAM_MB {
        ok = false;
        detail.push_str(&format!("helper private working set {helper_ws_mb:.1} MB; "));
    }
    // Warm: switch between two pictures with the helper already running.
    let _ = sess.send(&format!("PREVIEW {small}"))?;
    let (off, _) = sess.send("PREVIEW off")?;
    if jstr(&off, "state") != "none" || jbool(&off, "open") {
        ok = false;
        detail.push_str(&format!("PREVIEW off left state {}; ", jstr(&off, "state")));
    }
    let (v2, _) = sess.send(&format!("PREVIEW {photo}"))?;
    let image_warm_ms = num(&v2, "ms")?;
    if !app_ready(&v2, "image") {
        ok = false;
        detail.push_str(&format!("warm photo preview failed ({v2}); "));
    }
    // The manager's preview pane shows the image: STATUS reports it painted.
    let st = poll_preview(&mut sess, 2000, "ready", |p| jstr(p, "state") == "ready" && jbool(p, "painted"))?;
    let prev = st.get("preview").cloned().unwrap_or(Value::Null);
    if !(jstr(&prev, "preview_kind") == "image" && jbool(&prev, "frame_ok")) {
        ok = false;
        detail.push_str(&format!("STATUS preview mismatch ({prev}); "));
    }
    let _ = sess.send("PREVIEW off")?;
    sess.close();
    let detail = if detail.is_empty() {
        "cold 1920x1200 JPEG first frame ok and painted, warm switch ok, PREVIEW off ok, STATUS shows the preview".to_string()
    } else {
        detail
    };
    add(rows, ctx, run, sc.name, "image_ms", "ms", image_ms, "PREVIEW <photo.jpg> to painted reply, cold: first preview of the session starts coredir-preview.exe (helper start + WIC decode + surface copy + paint)");
    add(rows, ctx, run, sc.name, "image_warm_ms", "ms", image_warm_ms, "same JPEG with the helper already running (decode + surface copy + paint)");
    add(rows, ctx, run, sc.name, "helper_ws_mb", "MB", helper_ws_mb, "coredir-preview.exe private working set (GetProcessMemoryInfo) with the 1920x1200 JPEG shown");
    add(rows, ctx, run, sc.name, "image_ok", "bool", if ok { 1.0 } else { 0.0 }, &format!("1 = ready image frame painted with the right source size, helper <= 120 MB, off works, STATUS agrees ({detail})"));
    Ok(())
}

// ----------------------------------------------------- preview-formats ---

fn quadrant_ok(px: [u8; 4], which: &str) -> bool {
    let (b, g, r, a) = (px[0] as i32, px[1] as i32, px[2] as i32, px[3]);
    if a != 255 {
        return false;
    }
    match which {
        "red" => r >= 130 && r >= g + 50 && r >= b + 50,
        "green" => g >= 110 && g >= r + 40 && g >= b + 30,
        "blue" => b >= 130 && b >= r + 50 && b >= g + 40,
        "white" => r >= 170 && g >= 170 && b >= 170,
        _ => false,
    }
}

fn run_preview_formats(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let fix = ensure_fixtures()?;
    let exe = preview_exe(ctx);
    let surf = BenchSurface::create(480, 360, run)?;
    let mut p = PreviewProc::start(&exe, None)?;
    let (v, _) = p.send("THEME dark", 5000)?;
    if !jbool(&v, "ok") {
        return Err(format!("THEME dark failed: {v}"));
    }
    let (v, _) = p.send(&format!("SURFACE {} 480 360 1.0", surf.name), 5000)?;
    if !(jbool(&v, "ok") && jbool(&v, "surface")) {
        return Err(format!("SURFACE failed: {v}"));
    }
    let files = [
        ("small.png", "png"),
        ("small.jpg", "jpg"),
        ("small.webp", "webp"),
        ("small.gif", "gif"),
        ("small.bmp", "bmp"),
        ("small.avif", "avif"),
    ];
    let mut good = 0.0;
    let mut slowest = 0.0f64;
    let mut detail = String::new();
    for (name, label) in files {
        let path = fix.join(name);
        let path_s = path.to_string_lossy().to_string();
        let (v, _) = p.send(&format!("PREVIEW {path_s}"), 15000)?;
        let mut ok = jbool(&v, "ok")
            && jstr(&v, "kind") == "image"
            && jstr(&v, "state") == "ready"
            && jnum(&v, "src_width") == 160.0
            && jnum(&v, "src_height") == 120.0
            && surf.header_kind() == 2;
        let ms = jnum(&v, "ms");
        if ms > slowest {
            slowest = ms;
        }
        if ok {
            // 4 quadrants of the 160x120 source scaled 3x to 480x360:
            // red top-left, blue top-right, green bottom-left, white bottom-right.
            let tl = surf.pixel(120, 90);
            let tr = surf.pixel(360, 90);
            let bl = surf.pixel(120, 270);
            let br = surf.pixel(360, 270);
            if !(quadrant_ok(tl, "red") && quadrant_ok(tr, "blue") && quadrant_ok(bl, "green") && quadrant_ok(br, "white")) {
                ok = false;
                detail.push_str(&format!("{label}: colors TL {tl:?} TR {tr:?} BL {bl:?} BR {br:?}; "));
            }
        } else {
            detail.push_str(&format!("{label}: reply {v}; "));
        }
        if ok {
            good += 1.0;
        }
    }
    let code = p.close();
    let quit_ok = code == Some(0);
    let ok_all = good == PREVIEW_FORMATS && quit_ok;
    if !quit_ok {
        detail.push_str(&format!("QUIT exit code {code:?}; "));
    }
    let detail = if detail.is_empty() {
        "PNG, JPEG, WebP, GIF, BMP and AVIF decoded into the bench surface with the right quadrant colors; QUIT exit 0".to_string()
    } else {
        detail
    };
    add(rows, ctx, run, sc.name, "formats", "formats", good, "image formats with the right 4 quadrant colors (red TL, blue TR, green BL, white BR) drawn into a 480x360 bench surface");
    add(rows, ctx, run, sc.name, "format_ms", "ms", slowest, "slowest helper PREVIEW time of the 6 formats");
    add(rows, ctx, run, sc.name, "format_ok", "bool", if ok_all { 1.0 } else { 0.0 }, &format!("1 = all six formats ok and QUIT exits 0 ({detail})"));
    Ok(())
}

// -------------------------------------------------------- preview-text ---

fn run_preview_text(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let fix = ensure_fixtures()?;
    let local = local_dir(ctx, "text")?;
    let mut sess = HelperSession::start_env(ctx.app, "preview-text", &[("COREDIR_LOCAL_DIR", local.as_str())])?;
    let mut ok = true;
    let mut detail = String::new();
    // Warm the helper (start it and close a preview) before the gated switch.
    let small = fix.join("small.png").to_string_lossy().to_string();
    let (w, _) = sess.send(&format!("PREVIEW {small}"))?;
    if !app_ready(&w, "image") {
        ok = false;
        detail.push_str("warm-up image preview failed; ");
    }
    let _ = sess.send("PREVIEW off")?;
    // UTF-8 sample: gated time (helper already running).
    let utf8_path = fix.join("sample_utf8.txt").to_string_lossy().to_string();
    let (v, _) = sess.send(&format!("PREVIEW {utf8_path}"))?;
    let text_ms = num(&v, "ms")?;
    let helper_ms = num(&v, "helper_ms")?;
    let lines = jnum(&v, "lines");
    let first = jstr(&v, "first_line");
    if !(app_ready(&v, "text")
        && jstr(&v, "encoding") == "utf-8"
        && lines >= 20.0
        && first.starts_with("line 0001:"))
    {
        ok = false;
        detail.push_str(&format!("utf-8 sample failed ({v}); "));
    }
    // UTF-16 LE / BE / ANSI detection and first line.
    for (file, enc, want_first) in [
        ("sample_utf16le.txt", "utf-16le", "hello utf16 le caf\u{e9}"),
        ("sample_utf16be.txt", "utf-16be", "big endian text"),
        ("sample_ansi.txt", "ansi", "caf\u{e9} \u{20ac} 10 \u{b0}C"),
    ] {
        let p = fix.join(file).to_string_lossy().to_string();
        let (v, _) = sess.send(&format!("PREVIEW {p}"))?;
        let got_first = jstr(&v, "first_line");
        let good = app_ready(&v, "text") && jstr(&v, "encoding") == enc && got_first == want_first;
        if !good {
            ok = false;
            detail.push_str(&format!("{file}: encoding '{}' first '{}' ({v}); ", jstr(&v, "encoding"), got_first));
        }
    }
    // 16 MiB text is shown, 17 MiB text is skipped.
    let big = fix.join("big16.txt").to_string_lossy().to_string();
    let (v, _) = sess.send(&format!("PREVIEW {big}"))?;
    let big_ms = num(&v, "ms")?;
    // `lines` is the number of lines drawn into the pane (the visible ones).
    if !(app_ready(&v, "text") && jstr(&v, "encoding") == "utf-8" && jnum(&v, "lines") >= 20.0) {
        ok = false;
        detail.push_str(&format!("16 MB text failed ({v}); "));
    }
    let too = fix.join("too17.txt").to_string_lossy().to_string();
    let (v, _) = sess.send(&format!("PREVIEW {too}"))?;
    let too_reason = jstr(&v, "reason");
    let text_reason = format!("{PREVIEW_MAX_TEXT_MB} MB");
    if !(jbool(&v, "ok") && jstr(&v, "state") == "skipped" && jstr(&v, "preview_kind") == "skipped" && too_reason.contains(&text_reason)) {
        ok = false;
        detail.push_str(&format!("17 MB text not skipped ({v}); "));
    }
    let _ = sess.send("PREVIEW off")?;
    sess.close();
    let detail = if detail.is_empty() {
        "UTF-8 ok, UTF-16 LE/BE and ANSI detected with the right first line, 16 MB text shown, 17 MB text skipped".to_string()
    } else {
        detail
    };
    add(rows, ctx, run, sc.name, "text_ms", "ms", text_ms, "PREVIEW <180 KB UTF-8 text> to painted reply with the helper already running (decode + encoding detect + GDI text draw + surface copy + paint)");
    add(rows, ctx, run, sc.name, "text_helper_ms", "ms", helper_ms, "decode + draw time inside the helper for the same text file");
    add(rows, ctx, run, sc.name, "big_text_ms", "ms", big_ms, "PREVIEW <16 MB text file> to painted reply (ok, not gated)");
    add(rows, ctx, run, sc.name, "text_lines", "lines", lines, "lines drawn in the preview pane for the 180 KB UTF-8 sample (the visible ones)");
    add(rows, ctx, run, sc.name, "text_ok", "bool", if ok { 1.0 } else { 0.0 }, &format!("1 = encodings, first lines, 16 MB ok and 17 MB skipped all passed ({detail})"));
    Ok(())
}

// ------------------------------------------------------- preview-video ---

fn run_preview_video(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let fix = ensure_fixtures()?;
    let local = local_dir(ctx, "video")?;
    let clip = fix.join("clip.mp4").to_string_lossy().to_string();
    let mut sess = HelperSession::start_env(ctx.app, "preview-video", &[("COREDIR_LOCAL_DIR", local.as_str())])?;
    let mut ok = true;
    let mut detail = String::new();
    let (v, _) = sess.send(&format!("PREVIEW {clip}"))?;
    let first_ms = num(&v, "ms")?;
    let a = rgb(&v, "ar", "ag", "ab");
    let duration = jnum(&v, "duration_ms");
    if !(app_ready(&v, "video")
        && jnum(&v, "src_width") == 320.0
        && jnum(&v, "src_height") == 240.0
        && dominant(a, 0, 25.0)
        && (duration - 5000.0).abs() < 400.0)
    {
        ok = false;
        detail.push_str(&format!("first frame failed (avg {a:?}, duration {duration}, {v}); "));
    }
    // The manager sends SEEK 3000 by itself after the first frame.
    let st = poll_preview(&mut sess, 5000, "seek ready", |p| jstr(p, "seek_state") == "ready" || jstr(p, "seek_state") == "error")?;
    let prev = st.get("preview").cloned().unwrap_or(Value::Null);
    let seek_state = jstr(&prev, "seek_state").to_string();
    let s = rgb(&prev, "sar", "sag", "sab");
    let target = jnum(&prev, "seek_target_ms");
    let seek_ms = jnum(&prev, "seek_ms");
    let diff_ok = jbool(&prev, "seek_diff_ok");
    let seek_ok = seek_state == "ready"
        && (target - 3000.0).abs() < 0.5
        && dominant(s, 2, 25.0)
        && diff_ok
        && seek_ms > 0.0
        && jbool(&prev, "frame_ok")
        && s[2] > a[2] + 15.0
        && s[0] + 15.0 < a[0];
    if !seek_ok {
        ok = false;
        detail.push_str(&format!("seek frame failed (state {seek_state}, avg {s:?}, first {a:?}, target {target}, diff {diff_ok}, {prev}); "));
    }
    // Repaint after the seek frame: the painted flag must come back.
    let st2 = poll_preview(&mut sess, 2000, "seek painted", |p| jstr(p, "seek_state") == "ready" && jbool(p, "painted"))?;
    let prev2 = st2.get("preview").cloned().unwrap_or(Value::Null);
    if jstr(&prev2, "state") != "ready" {
        ok = false;
        detail.push_str("pane left ready state after seek; ");
    }
    let _ = sess.send("PREVIEW off")?;
    sess.close();
    let detail = if detail.is_empty() {
        "first frame red and painted, automatic SEEK 3000 shows the blue seek frame below the first frame, pixels changed, pane repainted".to_string()
    } else {
        detail
    };
    add(rows, ctx, run, sc.name, "video_first_ms", "ms", first_ms, "PREVIEW <5 s MP4> to painted first frame (cold: starts coredir-preview.exe, Media Foundation open + first frame + surface copy + paint)");
    add(rows, ctx, run, sc.name, "video_seek_ms", "ms", seek_ms, "SEEK 3000 from the manager after the first frame to the painted seek-frame reply (MF seek + frame + surface copy + paint)");
    add(rows, ctx, run, sc.name, "seek_target_ms", "ms", target, "seek target actually decoded (clamped to duration - 50 ms)");
    add(rows, ctx, run, sc.name, "first_r", "r", a[0], "average red of the first frame (source pixels, 0-255)");
    add(rows, ctx, run, sc.name, "seek_b", "b", s[2], "average blue of the seek frame (source pixels, 0-255)");
    add(rows, ctx, run, sc.name, "video_ok", "bool", if ok { 1.0 } else { 0.0 }, &format!("1 = first frame and seek frame painted with the right colors and changed pixels ({detail})"));
    Ok(())
}

// --------------------------------------------------------- preview-pdf ---

fn run_preview_pdf(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let fix = ensure_fixtures()?;
    let local = local_dir(ctx, "pdf")?;
    let pdf = fix.join("pages.pdf").to_string_lossy().to_string();
    let mut sess = HelperSession::start_env(ctx.app, "preview-pdf", &[("COREDIR_LOCAL_DIR", local.as_str())])?;
    let mut ok = true;
    let mut detail = String::new();
    let (v, _) = sess.send(&format!("PREVIEW {pdf}"))?;
    let pdf_ms = num(&v, "ms")?;
    let n_pages = jnum(&v, "pages");
    let a = rgb(&v, "ar", "ag", "ab");
    if !(app_ready(&v, "pdf")
        && jnum(&v, "page") == 1.0
        && n_pages == PREVIEW_PDF_PAGES
        && dominant(a, 0, 40.0))
    {
        ok = false;
        detail.push_str(&format!("page 1 failed (avg {a:?}, {v}); "));
    }
    // next -> page 2 (green), 3 -> page 3 (blue), prev -> 2, next -> 3,
    // next -> 3 (clamped), 1 -> 1 (red), prev -> 1 (clamped), 9 -> 3 (clamped).
    let steps: [(&str, f64, usize); 8] = [
        ("next", 2.0, 1),
        ("3", 3.0, 2),
        ("prev", 2.0, 1),
        ("next", 3.0, 2),
        ("next", 3.0, 2),
        ("1", 1.0, 0),
        ("prev", 1.0, 0),
        ("9", 3.0, 2),
    ];
    let mut slowest = 0.0f64;
    for (arg, want_page, color) in steps {
        let (v, _) = sess.send(&format!("PREVIEWPAGE {arg}"))?;
        let ms = num(&v, "ms")?;
        if ms > slowest {
            slowest = ms;
        }
        let c = rgb(&v, "ar", "ag", "ab");
        let good = app_ready(&v, "pdf") && jnum(&v, "page") == want_page && jnum(&v, "pages") == PREVIEW_PDF_PAGES && dominant(c, color, 30.0);
        if !good {
            ok = false;
            detail.push_str(&format!("PREVIEWPAGE {arg}: page {} avg {c:?} ({v}); ", jnum(&v, "page")));
        }
    }
    let _ = sess.send("PREVIEW off")?;
    sess.close();
    let detail = if detail.is_empty() {
        "page 1 red, next/prev/number/clamp stepping ok with green page 2 and blue page 3".to_string()
    } else {
        detail
    };
    add(rows, ctx, run, sc.name, "pdf_ms", "ms", pdf_ms, "PREVIEW <3-page PDF> to painted page 1 (cold: starts coredir-preview.exe, Windows.Data.Pdf open + render page 1 + WIC decode + surface copy + paint)");
    add(rows, ctx, run, sc.name, "pdf_page_ms", "ms", slowest, "worst PREVIEWPAGE step (render + WIC decode + surface copy + paint)");
    add(rows, ctx, run, sc.name, "pdf_pages", "pages", n_pages, "pages reported for the generated PDF");
    add(rows, ctx, run, sc.name, "pdf_ok", "bool", if ok { 1.0 } else { 0.0 }, &format!("1 = page 1 <= 300 ms and all page steps show the right page color ({detail})"));
    Ok(())
}

// ------------------------------------------------------ preview-cycles ---

fn run_preview_cycles(ctx: &Ctx, sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let fix = ensure_fixtures()?;
    let local = local_dir(ctx, "cycles")?;
    let big = fix.join("big201.bin").to_string_lossy().to_string();
    let small = fix.join("small.png").to_string_lossy().to_string();
    let photo = fix.join("photo.jpg").to_string_lossy().to_string();
    let mut sess = HelperSession::start_env(ctx.app, "preview-cycles", &[("COREDIR_LOCAL_DIR", local.as_str())])?;
    let app_pid = sess.pid();
    let mut ok = true;
    let mut detail = String::new();
    // 201 MB file: skipped before the helper is asked.
    let (v, _) = sess.send(&format!("PREVIEW {big}"))?;
    let msg = jstr(&v, "message");
    let file_reason = format!("{PREVIEW_MAX_FILE_MB} MB");
    let limit_ok = jbool(&v, "ok")
        && jstr(&v, "state") == "skipped"
        && jstr(&v, "preview_kind") == "skipped"
        && msg.contains(&file_reason)
        && jnum(&v, "helper_pid") == 0.0;
    if !limit_ok {
        ok = false;
        detail.push_str(&format!("201 MB file not skipped by the manager ({v}); "));
    }
    let _ = sess.send("PREVIEW off")?;
    // 50 open/close cycles on the small picture.
    let mut cycles = 0.0;
    for i in 0..(PREVIEW_CYCLES as u32) {
        let (o, _) = sess.send(&format!("PREVIEW {small}"))?;
        if !app_ready(&o, "image") {
            ok = false;
            detail.push_str(&format!("cycle {i} open failed ({o}); "));
            break;
        }
        let (c, _) = sess.send("PREVIEW off")?;
        if jstr(&c, "state") != "none" || jbool(&c, "open") {
            ok = false;
            detail.push_str(&format!("cycle {i} close left state {}; ", jstr(&c, "state")));
            break;
        }
        cycles += 1.0;
    }
    // Manager memory with a preview open after the cycles.
    let (v, _) = sess.send(&format!("PREVIEW {photo}"))?;
    let helper_pid = jnum(&v, "helper_pid") as u32;
    if !app_ready(&v, "image") {
        ok = false;
        detail.push_str(&format!("photo after cycles failed ({v}); "));
    }
    let mem = sample_memory(app_pid)?;
    let private_ws_mb = mem.private_ws as f64 / MB;
    // Kill the helper: the pane must show "Preview failed" and the manager
    // must stay alive.
    let mut kill_ok = false;
    if helper_pid > 0 {
        kill_pid(helper_pid)?;
        match poll_preview(&mut sess, 4000, "error after helper kill", |p| jstr(p, "state") == "error") {
            Ok(st) => {
                let prev = st.get("preview").cloned().unwrap_or(Value::Null);
                let err = jstr(&prev, "error");
                let pane_alive = sample_memory(app_pid).is_ok();
                kill_ok = jstr(&prev, "preview_kind") == "error" && err.contains("Preview failed") && pane_alive;
                if !kill_ok {
                    detail.push_str(&format!("after helper kill: {prev}; "));
                }
            }
            Err(e) => detail.push_str(&format!("after helper kill: {e}; ")),
        }
    }
    if !kill_ok {
        ok = false;
    }
    // The next preview starts a new helper.
    let (v, _) = sess.send(&format!("PREVIEW {photo}"))?;
    let new_pid = jnum(&v, "helper_pid") as u32;
    let respawn_ok = app_ready(&v, "image") && new_pid > 0 && new_pid != helper_pid;
    if !respawn_ok {
        ok = false;
        detail.push_str(&format!("respawn failed (old pid {helper_pid}, reply {v}); "));
    }
    let _ = sess.send("PREVIEW off")?;
    sess.close();
    let cycles_ok = ok && limit_ok && kill_ok && respawn_ok && cycles == PREVIEW_CYCLES;
    let detail = if detail.is_empty() {
        "201 MB file skipped, 50 cycles ok, helper killed -> Preview failed with the manager alive, next preview started a new helper".to_string()
    } else {
        detail
    };
    add(rows, ctx, run, sc.name, "cycles", "cycles", cycles, "open/close cycles of the preview pane on a small PNG (PREVIEW path + PREVIEW off)");
    add(rows, ctx, run, sc.name, "private_ws_mb", "MB", private_ws_mb, "manager (coredir.exe) private working set (GetProcessMemoryInfo) after 50 open/close cycles with a 1920x1200 JPEG preview open");
    add(rows, ctx, run, sc.name, "helper_pid_before", "pid", helper_pid as f64, "preview helper pid before the kill");
    add(rows, ctx, run, sc.name, "helper_pid_after", "pid", new_pid as f64, "preview helper pid started by the next preview after the kill");
    add(rows, ctx, run, sc.name, "cycles_ok", "bool", if cycles_ok { 1.0 } else { 0.0 }, &format!("1 = 201 MB skipped, 50 cycles, kill shows Preview failed with the manager alive, next preview starts a new helper ({detail})"));
    Ok(())
}

// -------------------------------------------------------- preview-idle ---

fn run_preview_idle(ctx: &Ctx, _sc: &ScenarioDef, run: u32, rows: &mut Vec<Row>) -> Result<(), String> {
    let exe = preview_exe(ctx);
    let _ = ensure_fixtures()?;
    let mut detail = String::new();
    // 1. Default idle timeout and QUIT.
    let mut p = PreviewProc::start(&exe, None)?;
    let (st, _) = p.send("STATUS", 5000)?;
    let idle_ms = jnum(&st, "idle_ms");
    let (q, _) = p.send("QUIT", 5000)?;
    let (code, _) = p.wait_exit(2000);
    let quit_ok = jbool(&q, "ok") && jstr(&q, "kind") == "quit" && code == Some(0);
    if !quit_ok {
        detail.push_str(&format!("QUIT failed (code {code:?}, {q}); "));
    }
    // 2. Plain idle close with --idle-ms 1200 (no command at all).
    let mut p = PreviewProc::start(&exe, Some(1200))?;
    let (code, elapsed) = p.wait_exit(6000);
    let plain_ms = elapsed;
    let plain_ok = code == Some(0) && elapsed >= 900.0 && elapsed <= 5000.0;
    if !plain_ok {
        detail.push_str(&format!("plain idle close failed (code {code:?} after {elapsed:.0} ms); "));
    }
    // 3. The idle timer is reset by each command: command at 1.5 s keeps the
    //    helper alive past 2.5 s from the start and closes ~2.5 s after it.
    let mut p = PreviewProc::start(&exe, Some(2500))?;
    let (s0, _) = p.send("STATUS", 5000)?;
    if !jbool(&s0, "ok") {
        detail.push_str("STATUS failed; ");
    }
    std::thread::sleep(Duration::from_millis(1500));
    let (s1, _) = p.send("STATUS", 5000)?;
    let cmd_ok = jbool(&s1, "ok");
    let (code, after_cmd) = p.wait_exit(7000);
    let reset_ok = cmd_ok && code == Some(0) && after_cmd >= 1800.0 && after_cmd <= 4500.0;
    if !reset_ok {
        detail.push_str(&format!("timer reset failed (code {code:?}, {after_cmd:.0} ms after the second STATUS, cmd ok {cmd_ok}); "));
    }
    let idle_closed = plain_ok && quit_ok;
    let detail = if detail.is_empty() {
        format!("default idle_ms {idle_ms:.0}, QUIT exit 0, --idle-ms 1200 closed after {plain_ms:.0} ms, timer reset by STATUS closed {after_cmd:.0} ms after the command")
    } else {
        detail
    };
    add(rows, ctx, run, "preview-idle", "idle_ms", "ms", idle_ms, "default idle timeout reported by helper STATUS (60,000 ms)");
    add(rows, ctx, run, "preview-idle", "idle_plain_ms", "ms", plain_ms, "time from start to exit with --idle-ms 1200 and no command");
    add(rows, ctx, run, "preview-idle", "idle_reset_exit_ms", "ms", after_cmd, "time from a STATUS command at 1.5 s to exit with --idle-ms 2500 (timer reset; without reset the helper would exit after ~1.0 s)");
    add(rows, ctx, run, "preview-idle", "idle_closed", "bool", if idle_closed { 1.0 } else { 0.0 }, &format!("1 = QUIT exits 0 and --idle-ms 1200 closes the helper by itself ({detail})"));
    add(rows, ctx, run, "preview-idle", "idle_reset_ok", "bool", if reset_ok { 1.0 } else { 0.0 }, "1 = status/command resets the idle timer and the helper closes ~2.5 s after the last command");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pdf_fixture_is_well_formed() {
        let pdf = make_pdf_3_pages();
        assert!(pdf.starts_with(b"%PDF-1.4"));
        assert!(pdf.ends_with(b"%%EOF\n"));
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.contains("/Count 3"));
        assert!(text.contains("startxref"));
        // xref offsets point at "N 0 obj".
        let sx = text.rfind("startxref\n").expect("startxref");
        let rest = &text[sx + 10..];
        let off: usize = rest.split_whitespace().next().unwrap().parse().unwrap();
        assert!(pdf[off..].starts_with(b"xref"));
        let xref = &text[off..];
        // skip: "xref", "0 10", the free entry; then objects 1..=9.
        let mut n = 1;
        for line in xref.lines().skip(3) {
            if line.starts_with("trailer") {
                break;
            }
            let o: usize = line[..10].parse().unwrap();
            assert!(pdf[o..].starts_with(format!("{n} 0 obj").as_bytes()), "object {n} offset {o}");
            n += 1;
        }
        assert_eq!(n, 10);
    }

    #[test]
    fn dominant_channel_check() {
        assert!(dominant([220.0, 30.0, 30.0], 0, 25.0));
        assert!(dominant([180.0, 75.0, 68.0], 0, 40.0));
        assert!(!dominant([30.0, 30.0, 30.0], 0, 25.0));
        assert!(!dominant([-1.0, 30.0, 30.0], 1, 10.0));
        assert!(dominant([192.0, 199.0, 235.0], 2, 25.0));
    }

    #[test]
    fn quadrant_colors() {
        assert!(quadrant_ok([30, 30, 220, 255], "red"));
        assert!(!quadrant_ok([30, 30, 220, 255], "blue"));
        assert!(quadrant_ok([30, 180, 40, 255], "green"));
        assert!(quadrant_ok([220, 60, 30, 255], "blue"));
        assert!(quadrant_ok([240, 240, 240, 255], "white"));
        assert!(!quadrant_ok([240, 240, 240, 0], "white"));
    }
}
