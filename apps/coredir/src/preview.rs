//! Phase 2C: the preview pane state, the shared BGRA surface and the client
//! of the preview helper (`coredir-preview.exe`).
//!
//! The manager never decodes files. It creates a shared memory section
//! (`Local\CoreDirPreview.<pid>.<tag>`, 64-byte header + top-down BGRA
//! pixels), sends `SURFACE <name> <w> <h> <scale>` and `PREVIEW <path>` to
//! the helper, and copies the pixels out of the mapping when the helper
//! answers `ok` on its stdout. The helper closes itself after 60 s without a
//! command; the manager starts it again on the next preview.

use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, INVALID_HANDLE_VALUE, LPARAM, WPARAM};
use windows::Win32::System::Memory::{
    CreateFileMappingW, MapViewOfFile, UnmapViewOfFile, FILE_MAP_ALL_ACCESS,
    MEMORY_MAPPED_VIEW_ADDRESS, PAGE_READWRITE,
};

/// Files larger than this skip the preview (200 MB).
pub const MAX_FILE_BYTES: u64 = 200 * 1024 * 1024;
/// The helper closes itself after this much idle time (60 s).
pub const HELPER_IDLE_MS: u64 = 60_000;
/// Header of the shared surface: magic "CDPV", version, width, height, kind,
/// sequence, reserved (64 bytes), then BGRA pixels.
const SURFACE_HEADER: usize = 64;

/// Shared memory surface that the helper draws into.
pub struct Surface {
    mapping: HANDLE,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
    pub name: String,
    pub w: u32,
    pub h: u32,
}

// The view address is only used by the UI thread.
unsafe impl Send for Surface {}

impl Surface {
    pub fn create(w: u32, h: u32, tag: u64) -> Result<Self, String> {
        let name = format!("Local\\CoreDirPreview.{}.{}", std::process::id(), tag);
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        let size = SURFACE_HEADER + w as usize * h as usize * 4;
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
        .map_err(|e| format!("create preview surface: {e}"))?;
        let view = unsafe { MapViewOfFile(mapping, FILE_MAP_ALL_ACCESS, 0, 0, size) };
        if view.Value.is_null() {
            unsafe {
                let _ = CloseHandle(mapping);
            }
            return Err("map preview surface failed".into());
        }
        Ok(Self { mapping, view, name, w, h })
    }

    /// Copy the whole pixel area (top-down BGRA, w * h * 4 bytes).
    pub fn read_frame(&self) -> Vec<u8> {
        let len = self.w as usize * self.h as usize * 4;
        if len == 0 {
            return Vec::new();
        }
        let mut out = vec![0u8; len];
        unsafe {
            let src = (self.view.Value as *const u8).add(SURFACE_HEADER);
            std::ptr::copy_nonoverlapping(src, out.as_mut_ptr(), len);
        }
        out
    }

}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            let _ = UnmapViewOfFile(self.view);
            let _ = CloseHandle(self.mapping);
        }
    }
}

/// One line from the helper, or the end of its stdout.
pub enum PreviewEvent {
    Line(String),
    Eof,
}

/// Expected helper reply of one sent command, in send order.
pub enum Tag {
    Theme,
    Surface,
    /// Reply of `PREVIEW <path>`. `then_page` is a 1-based page for a PDF
    /// that must be shown after a respawn or a surface change. `epoch` is
    /// `PreviewState::epoch` at send time; a reply from an older epoch (the
    /// pane was closed or replaced) is ignored.
    Open { started: Instant, mode: &'static str, then_page: Option<u32>, epoch: u64 },
    /// Reply of `PAGE <n>`.
    Page { started: Instant, mode: &'static str, epoch: u64 },
    /// Reply of `SEEK <ms>`.
    Seek { started: Instant, epoch: u64 },
}

/// Child process of the preview helper plus its stdout reader thread.
pub struct PreviewClient {
    child: Child,
    stdin: Option<ChildStdin>,
    rx: Receiver<PreviewEvent>,
    pub pid: u32,
    pub surface: Option<Surface>,
    next_tag: u64,
}

impl PreviewClient {
    pub fn spawn(hwnd: HWND, msg: u32) -> Result<Self, String> {
        let exe = std::env::current_exe().map_err(|e| format!("current exe: {e}"))?;
        let helper = exe.with_file_name("coredir-preview.exe");
        if !helper.is_file() {
            return Err(format!("preview helper not found: {}", helper.display()));
        }
        let mut cmd = Command::new(&helper);
        cmd.arg("--stdio")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let mut child = cmd.spawn().map_err(|e| format!("start preview helper: {e}"))?;
        let pid = child.id();
        let stdin = child.stdin.take().ok_or("preview helper has no stdin")?;
        let stdout = child.stdout.take().ok_or("preview helper has no stdout")?;
        let (tx, rx) = std::sync::mpsc::channel();
        let hwnd_bits = hwnd.0 as isize;
        std::thread::Builder::new()
            .name("preview-out".into())
            .spawn(move || {
                let reader = BufReader::new(stdout);
                let post = || unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                        HWND(hwnd_bits as *mut core::ffi::c_void),
                        msg,
                        WPARAM(0),
                        LPARAM(0),
                    );
                };
                for line in reader.lines() {
                    match line {
                        Ok(l) => {
                            if tx.send(PreviewEvent::Line(l)).is_err() {
                                return;
                            }
                            // Wake the UI thread for every reply line.
                            post();
                        }
                        Err(_) => break,
                    }
                }
                let _ = tx.send(PreviewEvent::Eof);
                post();
            })
            .map_err(|e| format!("preview thread: {e}"))?;
        Ok(Self { child, stdin: Some(stdin), rx, pid, surface: None, next_tag: 1 })
    }

    pub fn send(&mut self, cmd: &str) -> Result<(), String> {
        let Some(w) = self.stdin.as_mut() else {
            return Err("preview helper stdin is closed".into());
        };
        writeln!(w, "{cmd}").map_err(|e| format!("preview helper write: {e}"))?;
        w.flush().map_err(|e| format!("preview helper flush: {e}"))
    }

    /// Make sure the helper draws into a surface of `w` x `h` pixels with
    /// the given theme. Returns true when a new surface was created.
    pub fn ensure_surface(&mut self, w: u32, h: u32, theme: &str, scale: f32) -> Result<bool, String> {
        let w = w.clamp(16, 4096);
        let h = h.clamp(16, 4096);
        let recreate = match &self.surface {
            Some(s) => s.w != w || s.h != h,
            None => true,
        };
        if !recreate {
            self.send(&format!("THEME {theme}"))?;
            return Ok(false);
        }
        let tag = self.next_tag;
        self.next_tag += 1;
        let surf = Surface::create(w, h, tag)?;
        let name = surf.name.clone();
        self.surface = Some(surf);
        self.send(&format!("THEME {theme}"))?;
        self.send(&format!("SURFACE {name} {w} {h} {scale:.3}"))?;
        Ok(true)
    }

    pub fn try_recv(&self) -> Result<PreviewEvent, TryRecvError> {
        self.rx.try_recv()
    }

    /// Exit code when the child has ended (waits a short moment for the
    /// process to finish after its stdout closed).
    pub fn wait_exit_code(&mut self, max_ms: u64) -> Option<i32> {
        let t0 = Instant::now();
        loop {
            match self.child.try_wait() {
                Ok(Some(st)) => return Some(st.code().unwrap_or(-1)),
                Ok(None) => {}
                Err(_) => return None,
            }
            if t0.elapsed() >= Duration::from_millis(max_ms) {
                return None;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Ask the helper to quit, then make sure it is gone.
    pub fn shutdown(&mut self) {
        if let Some(mut w) = self.stdin.take() {
            let _ = writeln!(w, "QUIT");
            let _ = w.flush();
            drop(w);
            if self.wait_exit_code(150).is_some() {
                return;
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for PreviewClient {
    fn drop(&mut self) {
        if self.stdin.is_some() {
            self.shutdown();
        } else {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

// ---- Flat JSON reader for the one-line helper replies ----

fn field<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let pat = format!("\"{key}\":");
    let pos = line.find(&pat)? + pat.len();
    Some(line[pos..].trim_start())
}

pub fn j_bool(line: &str, key: &str) -> bool {
    field(line, key).map(|s| s.starts_with("true")).unwrap_or(false)
}

pub fn j_u64(line: &str, key: &str) -> u64 {
    let mut v: u64 = 0;
    for b in field(line, key).unwrap_or("").bytes() {
        if !b.is_ascii_digit() {
            break;
        }
        v = v.saturating_mul(10).saturating_add((b - b'0') as u64);
    }
    v
}

pub fn j_f64(line: &str, key: &str) -> f64 {
    field(line, key)
        .and_then(|s| {
            let t: String = s
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-' || *c == '+' || *c == 'e' || *c == 'E')
                .collect();
            t.parse().ok()
        })
        .unwrap_or(0.0)
}

pub fn j_str(line: &str, key: &str) -> Option<String> {
    let s = field(line, key)?;
    if !s.starts_with('"') {
        return None;
    }
    parse_json_string(s)
}

/// Parse a JSON string starting at the opening quote.
fn parse_json_string(s: &str) -> Option<String> {
    let mut out = String::new();
    let mut it = s.chars();
    if it.next()? != '"' {
        return None;
    }
    loop {
        match it.next()? {
            '"' => return Some(out),
            '\\' => match it.next()? {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                '/' => out.push('/'),
                'b' => out.push('\u{8}'),
                'f' => out.push('\u{c}'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                'u' => {
                    let hi = hex4(&mut it)?;
                    let code = if (0xD800..0xDC00).contains(&hi) {
                        // Surrogate pair: expect \uXXXX low half.
                        if it.next()? != '\\' || it.next()? != 'u' {
                            return None;
                        }
                        let lo = hex4(&mut it)?;
                        if !(0xDC00..0xE000).contains(&lo) {
                            return None;
                        }
                        0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00)
                    } else {
                        hi
                    };
                    out.push(char::from_u32(code)?);
                }
                _ => return None,
            },
            c => out.push(c),
        }
    }
}

fn hex4(it: &mut std::str::Chars<'_>) -> Option<u32> {
    let mut v: u32 = 0;
    for _ in 0..4 {
        v = v * 16 + it.next()?.to_digit(16)?;
    }
    Some(v)
}

/// One helper reply line (unknown fields are ignored).
#[allow(dead_code)]
#[derive(Default, Clone, Debug)]
pub struct PreviewReply {
    pub ok: bool,
    pub kind: String,
    pub state: String,
    pub error: String,
    pub reason: String,
    pub ms: f64,
    pub width: u32,
    pub height: u32,
    pub src_w: u32,
    pub src_h: u32,
    pub ar: u32,
    pub ag: u32,
    pub ab: u32,
    pub sar: u32,
    pub sag: u32,
    pub sab: u32,
    pub page: u32,
    pub pages: u32,
    pub encoding: String,
    pub lines: u32,
    pub first_line: String,
    pub duration_ms: f64,
    pub target_ms: f64,
    pub idle_ms: u64,
    pub pid: u32,
    pub surface: bool,
}

impl PreviewReply {
    pub fn parse(line: &str) -> Option<Self> {
        let t = line.trim_start();
        if !t.starts_with('{') {
            return None;
        }
        Some(Self {
            ok: j_bool(t, "ok"),
            kind: j_str(t, "kind").unwrap_or_default(),
            state: j_str(t, "state").unwrap_or_default(),
            error: j_str(t, "error").unwrap_or_default(),
            reason: j_str(t, "reason").unwrap_or_default(),
            ms: j_f64(t, "ms"),
            width: j_u64(t, "width") as u32,
            height: j_u64(t, "height") as u32,
            src_w: j_u64(t, "src_width") as u32,
            src_h: j_u64(t, "src_height") as u32,
            ar: j_u64(t, "ar") as u32,
            ag: j_u64(t, "ag") as u32,
            ab: j_u64(t, "ab") as u32,
            sar: j_u64(t, "sar") as u32,
            sag: j_u64(t, "sag") as u32,
            sab: j_u64(t, "sab") as u32,
            page: j_u64(t, "page") as u32,
            pages: j_u64(t, "pages") as u32,
            encoding: j_str(t, "encoding").unwrap_or_default(),
            lines: j_u64(t, "lines") as u32,
            first_line: j_str(t, "first_line").unwrap_or_default(),
            duration_ms: j_f64(t, "duration_ms"),
            target_ms: j_f64(t, "target_ms"),
            idle_ms: j_u64(t, "idle_ms"),
            pid: j_u64(t, "pid") as u32,
            surface: j_bool(t, "surface"),
        })
    }
}

fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn opt_quote(s: &Option<String>) -> String {
    match s {
        Some(x) => quote(x),
        None => "null".into(),
    }
}

/// Second-frame (video seek) state of the preview pane.
#[derive(Default)]
pub struct SeekState {
    pub state: String,
    pub target_ms: f64,
    pub helper_ms: f64,
    pub total_ms: f64,
    pub avg: [u32; 3],
    pub diff_ok: bool,
}

/// What the manager knows about the open preview pane.
#[derive(Default)]
pub struct PreviewState {
    pub open: bool,
    pub path: String,
    /// text | image | video | pdf | skipped | unsupported | error
    pub kind: String,
    /// none | loading | ready | skipped | unsupported | error
    pub state: String,
    pub message: Option<String>,
    pub title: String,
    pub info: String,
    pub frame: Option<Arc<Vec<u8>>>,
    pub frame_w: u32,
    pub frame_h: u32,
    pub frame_gen: u64,
    pub helper_ms: f64,
    pub last_ms: f64,
    pub last_mode: String,
    pub last_ok: bool,
    pub last_error: Option<String>,
    pub reason: String,
    pub src_w: u32,
    pub src_h: u32,
    pub page: u32,
    pub pages: u32,
    pub encoding: String,
    pub lines: u32,
    pub first_line: String,
    pub duration_ms: f64,
    pub avg: [u32; 3],
    pub seek: SeekState,
    pub frame_ok: bool,
    pub painted: bool,
    pub helper_pid: u32,
    pub helper_idle_ms: u64,
    pub surface_w: u32,
    pub surface_h: u32,
    pub surface_theme: String,
    pub opens: u64,
    /// Incremented on every reset (close, new open, message): replies that
    /// were sent in an older epoch must not change the pane.
    pub epoch: u64,
}

impl PreviewState {
    pub fn new() -> Self {
        Self {
            state: "none".into(),
            kind: "none".into(),
            helper_idle_ms: HELPER_IDLE_MS,
            surface_theme: String::new(),
            ..Default::default()
        }
    }

    /// Close: forget the picture and the decoded file data.
    pub fn reset(&mut self) {
        let pid = self.helper_pid;
        let idle = self.helper_idle_ms;
        let opens = self.opens;
        let sw = self.surface_w;
        let sh = self.surface_h;
        let theme = std::mem::take(&mut self.surface_theme);
        let epoch = self.epoch.wrapping_add(1);
        *self = Self::new();
        self.helper_pid = pid;
        self.helper_idle_ms = idle;
        self.opens = opens;
        self.surface_w = sw;
        self.surface_h = sh;
        self.surface_theme = theme;
        self.epoch = epoch;
    }

    /// The helper process ended on its own (crash or unexpected exit).
    pub fn set_failure(&mut self) {
        self.kind = "error".into();
        self.state = "error".into();
        self.message = Some("Preview failed".into());
        self.last_ok = false;
        self.last_error = Some("Preview failed".into());
        self.last_mode = "helper".into();
        self.frame = None;
        self.painted = false;
        self.frame_ok = false;
        self.info.clear();
        self.helper_pid = 0;
    }

    /// Show a pane message without a helper reply (no file, folder, ...).
    pub fn set_message(&mut self, kind: &str, state: &str, msg: &str, ok: bool) {
        self.kind = kind.into();
        self.state = state.into();
        self.message = Some(msg.into());
        self.last_ok = ok;
        self.last_error = if ok { None } else { Some(msg.into()) };
        self.frame = None;
        self.painted = false;
        self.frame_ok = false;
        self.info.clear();
    }

    /// Apply the reply of `PREVIEW` (or of the helper command that opened
    /// the file again after a resize).
    pub fn apply_reply(&mut self, r: &PreviewReply, surface: Option<&Surface>, elapsed_ms: f64, mode: &'static str) {
        self.last_mode = mode.into();
        self.helper_ms = r.ms;
        self.last_ms = elapsed_ms;
        self.reason = r.reason.clone();
        if !r.ok || r.kind == "error" {
            self.kind = "error".into();
            self.state = "error".into();
            let msg = if r.error.is_empty() {
                "Preview failed".to_string()
            } else {
                format!("Preview failed: {}", r.error)
            };
            self.message = Some(msg);
            self.last_ok = false;
            self.last_error = Some(if r.error.is_empty() { "Preview failed".into() } else { r.error.clone() });
            self.frame = None;
            self.painted = false;
            self.frame_ok = false;
            self.info.clear();
            return;
        }
        self.last_ok = true;
        self.last_error = None;
        self.kind = r.kind.clone();
        if r.kind == "skipped" || r.kind == "unsupported" {
            self.state = r.kind.clone();
            self.message = Some(if r.kind == "skipped" {
                let why = if r.reason.is_empty() { "not previewed" } else { r.reason.as_str() };
                format!("Preview skipped: {why}")
            } else {
                "No preview for this file type".to_string()
            });
            self.frame = None;
            self.painted = false;
            self.frame_ok = false;
            self.info.clear();
            return;
        }
        self.state = "ready".into();
        self.message = None;
        self.src_w = r.src_w;
        self.src_h = r.src_h;
        self.page = r.page;
        self.pages = r.pages;
        self.encoding = r.encoding.clone();
        self.lines = r.lines;
        self.first_line = r.first_line.clone();
        self.duration_ms = r.duration_ms;
        self.avg = [r.ar, r.ag, r.ab];
        if let Some(s) = surface {
            let pixels = s.read_frame();
            self.frame_ok = frame_ok(&pixels);
            self.frame_w = s.w;
            self.frame_h = s.h;
            self.frame_gen += 1;
            self.frame = Some(Arc::new(pixels));
            self.painted = false;
        }
        self.info = if r.kind == "pdf" {
            format!("Page {} of {}", r.page, r.pages)
        } else if r.src_w > 0 && r.kind != "text" {
            format!("{} × {}", r.src_w, r.src_h)
        } else if !r.encoding.is_empty() {
            r.encoding.clone()
        } else {
            String::new()
        };
        if r.kind == "video" && self.seek.state != "pending" {
            self.seek = SeekState { state: "none".into(), ..Default::default() };
        }
    }

    /// Apply the reply of `SEEK <ms>` (video second frame).
    pub fn apply_seek(&mut self, r: &PreviewReply, surface: Option<&Surface>, elapsed_ms: f64) {
        self.seek.helper_ms = r.ms;
        self.seek.total_ms = elapsed_ms;
        if !(r.ok && r.kind == "video") {
            self.seek.state = "error".into();
            return;
        }
        self.seek.target_ms = r.target_ms;
        self.seek.avg = [r.sar, r.sag, r.sab];
        if let Some(s) = surface {
            let pixels = s.read_frame();
            if let Some(old) = &self.frame {
                self.seek.diff_ok = frame_diff(old, &pixels);
            }
            self.frame_ok = frame_ok(&pixels);
            self.frame_w = s.w;
            self.frame_h = s.h;
            self.frame_gen += 1;
            self.frame = Some(Arc::new(pixels));
            self.painted = false;
        }
        self.seek.state = "ready".into();
    }

    pub fn ok_now(&self) -> bool {
        matches!(self.state.as_str(), "ready" | "skipped" | "unsupported" | "none")
    }

    fn push_fields(&self, s: &mut String) {
        let _ = write!(
            s,
            "\"open\":{},\"state\":{},\"preview_kind\":{},\"path\":{},\"error\":{},\"reason\":{},\"helper_ms\":{:.2},\"last_ms\":{:.2},\"last_ok\":{},\"page\":{},\"pages\":{},\"encoding\":{},\"lines\":{},\"first_line\":{},\"src_width\":{},\"src_height\":{},\"ar\":{},\"ag\":{},\"ab\":{},\"sar\":{},\"sag\":{},\"sab\":{},\"frame_ok\":{},\"painted\":{},\"seek_state\":{},\"seek_ms\":{:.2},\"seek_target_ms\":{:.0},\"seek_diff_ok\":{},\"duration_ms\":{:.1},\"surface_w\":{},\"surface_h\":{},\"helper_pid\":{},\"helper_idle_ms\":{},\"opens\":{}",
            self.open,
            quote(&self.state),
            quote(&self.kind),
            quote(&self.path),
            opt_quote(&self.last_error),
            quote(&self.reason),
            self.helper_ms,
            self.last_ms,
            self.last_ok,
            self.page,
            self.pages,
            quote(&self.encoding),
            self.lines,
            quote(&self.first_line),
            self.src_w,
            self.src_h,
            self.avg[0],
            self.avg[1],
            self.avg[2],
            self.seek.avg[0],
            self.seek.avg[1],
            self.seek.avg[2],
            self.frame_ok,
            self.painted,
            quote(if self.seek.state.is_empty() { "none" } else { &self.seek.state }),
            self.seek.total_ms,
            self.seek.target_ms,
            self.seek.diff_ok,
            self.duration_ms,
            self.surface_w,
            self.surface_h,
            self.helper_pid,
            self.helper_idle_ms,
            self.opens
        );
    }

    /// `"preview":{...}` part of a STATUS reply.
    pub fn status_json(&self) -> String {
        let mut s = String::with_capacity(512);
        s.push('{');
        self.push_fields(&mut s);
        s.push('}');
        s
    }

    /// Reply line of a helper `PREVIEW` / `PREVIEWPAGE` command.
    pub fn reply_json(&self, elapsed_ms: f64, mode: &str) -> String {
        let mut s = String::with_capacity(560);
        let ok = self.ok_now();
        let _ = write!(
            s,
            "{{\"event\":\"metric\",\"kind\":\"preview\",\"mode\":\"{mode}\",\"ok\":{ok},\"ms\":{elapsed_ms:.2},\"message\":",
        );
        s.push_str(&opt_quote(&self.message));
        s.push(',');
        self.push_fields(&mut s);
        s.push('}');
        s
    }
}

/// True when the frame has some picture content: at least 0.1 % of the
/// sampled pixels (and at least two samples) differ from the first pixel
/// (the canvas background). Short text files can be only a few lines.
pub fn frame_ok(pixels: &[u8]) -> bool {
    let n = pixels.len() / 4;
    if n < 64 {
        return false;
    }
    let base = [pixels[0], pixels[1], pixels[2]];
    let step = (n / 20_000).max(1);
    let mut samples = 0u32;
    let mut diff = 0u32;
    let mut i = 0usize;
    while i < n {
        let p = &pixels[i * 4..i * 4 + 3];
        if (p[0] as i32 - base[0] as i32).abs() > 12
            || (p[1] as i32 - base[1] as i32).abs() > 12
            || (p[2] as i32 - base[2] as i32).abs() > 12
        {
            diff += 1;
        }
        samples += 1;
        i += step;
    }
    samples > 0 && diff >= 2 && diff * 1000 >= samples
}

/// True when two frames differ in at least 1 % of the sampled pixels.
pub fn frame_diff(old: &[u8], new: &[u8]) -> bool {
    let n = old.len().min(new.len()) / 4;
    if n < 64 {
        return false;
    }
    let step = (n / 20_000).max(1);
    let mut samples = 0u32;
    let mut diff = 0u32;
    let mut i = 0usize;
    while i < n {
        let a = &old[i * 4..i * 4 + 3];
        let b = &new[i * 4..i * 4 + 3];
        if (a[0] as i32 - b[0] as i32).abs() > 24
            || (a[1] as i32 - b[1] as i32).abs() > 24
            || (a[2] as i32 - b[2] as i32).abs() > 24
        {
            diff += 1;
        }
        samples += 1;
        i += step;
    }
    samples > 0 && diff * 100 >= samples
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_helper_reply_line() {
        let line = r#"{"ok":true,"kind":"video","state":"ready","error":"","reason":"","ms":42.5,"width":480,"height":360,"src_width":320,"src_height":240,"ar":220,"ag":30,"ab":30,"sar":30,"sag":60,"sab":220,"page":0,"pages":0,"encoding":"","lines":0,"first_line":"","duration_ms":5000,"target_ms":3000,"idle_ms":60000,"pid":1234,"surface":true}"#;
        let r = PreviewReply::parse(line).expect("reply");
        assert!(r.ok);
        assert_eq!(r.kind, "video");
        assert_eq!(r.ms, 42.5);
        assert_eq!(r.src_w, 320);
        assert_eq!(r.sar, 30);
        assert_eq!(r.pages, 0);
        assert_eq!(r.target_ms, 3000.0);
        assert_eq!(r.idle_ms, 60000);
        assert!(r.surface);
    }

    #[test]
    fn parses_strings_with_escapes() {
        let line = r#"{"ok":true,"kind":"text","first_line":"caf\u00e9 \"x\" \\ end","encoding":"utf-8"}"#;
        let r = PreviewReply::parse(line).expect("reply");
        assert_eq!(r.first_line, "café \"x\" \\ end");
        assert_eq!(r.encoding, "utf-8");
        assert!(PreviewReply::parse("not json").is_none());
    }

    #[test]
    fn frame_checks() {
        let mut bg = vec![20u8; 64 * 64 * 4];
        for p in bg.chunks_exact_mut(4) {
            p[3] = 255;
        }
        assert!(!frame_ok(&bg));
        assert!(!frame_diff(&bg, &bg));
        let mut pic = bg.clone();
        for y in 10..54 {
            for x in 10..54 {
                let i = (y * 64 + x) * 4;
                pic[i] = 30;
                pic[i + 1] = 40;
                pic[i + 2] = 200;
            }
        }
        assert!(frame_ok(&pic));
        assert!(frame_diff(&bg, &pic));
        // Two lines of short text: ~0.2 % of the pane differs.
        let mut txt = bg.clone();
        for y in [12usize, 28] {
            for x in 8..72 {
                for dy in 0..12 {
                    let i = ((y + dy) * 64 + x) * 4;
                    if i + 3 < txt.len() {
                        txt[i] = 200;
                        txt[i + 1] = 200;
                        txt[i + 2] = 200;
                    }
                }
            }
        }
        assert!(frame_ok(&txt));
    }
}
