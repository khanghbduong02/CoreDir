#![windows_subsystem = "windows"]

//! CoreDir preview helper (`coredir-preview.exe`).
//!
//! A separate process the manager starts on demand. It decodes text and code,
//! images, video first frames and PDF pages, draws the result into a shared
//! memory surface the manager created, and exits after 60 s without a
//! command (or at once when stdin closes or it gets `QUIT`).
//!
//! Protocol (`--stdio`): one command per line on stdin, one JSON line per
//! command on stdout.
//!   SURFACE <name> <w> <h> <scale>   attach the shared surface (BGRA pixels)
//!   THEME <light|dark>               background and text colors for fills
//!   PREVIEW <path>                   draw the first view of a file
//!   PAGE next|prev|<n>               draw another page of the open PDF
//!   SEEK <ms>                        draw the first frame and a seek frame
//!   STATUS                           helper state (idle timeout, pid)
//!   QUIT                             exit 0
//!
//! Limits: files over 200 MB are skipped; text preview reads files up to
//! 16 MB. The helper stops after the requested frame; it never plays video.

mod image;
mod pdf;
mod surface;
mod text;
mod video;

use std::fmt::Write as _;
use std::io::{BufRead, Write as _};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

/// Files larger than this are skipped by default.
const MAX_FILE_BYTES: u64 = 200 * 1024 * 1024;
/// Text preview reads files up to this size.
const MAX_TEXT_BYTES: u64 = 16 * 1024 * 1024;
/// Default idle timeout: the helper closes after 60 s without a command.
const DEFAULT_IDLE_MS: u64 = 60_000;

#[derive(Clone, Copy)]
struct Theme {
    /// BGR colors for the canvas.
    bg: [u8; 3],
    text: [u8; 3],
    line: [u8; 3],
}

const THEME_DARK: Theme = Theme { bg: [0x20, 0x20, 0x20], text: [0xF2, 0xF2, 0xF2], line: [0x3A, 0x3A, 0x3A] };
const THEME_LIGHT: Theme = Theme { bg: [0xFF, 0xFF, 0xFF], text: [0x1A, 0x1A, 0x1A], line: [0xE0, 0xE0, 0xE0] };

fn is_text_ext(ext: &str) -> bool {
    matches!(
        ext,
        "txt" | "md" | "markdown" | "rs" | "toml" | "json" | "csv" | "log" | "xml" | "yaml" | "yml"
            | "ini" | "cfg" | "conf" | "c" | "h" | "cc" | "cpp" | "hpp" | "cs" | "py" | "js" | "ts"
            | "tsx" | "jsx" | "html" | "htm" | "css" | "scss" | "sh" | "bat" | "cmd" | "ps1" | "sql"
            | "gitignore" | "editorconfig" | "nfo" | "srt" | "diff" | "patch" | "tex"
    )
}

fn is_image_ext(ext: &str) -> bool {
    matches!(ext, "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "avif" | "tif" | "tiff" | "ico" | "heic" | "heif")
}

fn is_video_ext(ext: &str) -> bool {
    matches!(ext, "mp4" | "m4v" | "mkv" | "mov" | "avi" | "wmv" | "webm" | "mpg" | "mpeg" | "3gp" | "flv" | "ts")
}

/// One reply line. All fields are always written, so the manager can read
/// them without checking which kind of reply arrived.
#[derive(Default)]
struct Reply {
    ok: bool,
    kind: &'static str,
    state: &'static str,
    error: String,
    reason: String,
    ms: f64,
    width: u32,
    height: u32,
    src_width: u32,
    src_height: u32,
    ar: u32,
    ag: u32,
    ab: u32,
    sar: u32,
    sag: u32,
    sab: u32,
    page: u32,
    pages: u32,
    encoding: &'static str,
    lines: u32,
    first_line: String,
    duration_ms: f64,
    target_ms: f64,
    idle_ms: u64,
    pid: u32,
    surface: bool,
    previews: u32,
}

impl Reply {
    fn fail(msg: &str) -> Self {
        Self { ok: false, kind: "error", state: "error", error: msg.to_string(), ..Default::default() }
    }

    fn json(&self) -> String {
        let mut s = String::with_capacity(384);
        s.push('{');
        let _ = write!(
            s,
            "\"ok\":{},\"kind\":\"{}\",\"state\":\"{}\",\"error\":{},\"reason\":{}",
            self.ok,
            self.kind,
            self.state,
            quote(&self.error),
            quote(&self.reason)
        );
        let _ = write!(
            s,
            ",\"ms\":{:.2},\"width\":{},\"height\":{},\"src_width\":{},\"src_height\":{}",
            self.ms, self.width, self.height, self.src_width, self.src_height
        );
        let _ = write!(
            s,
            ",\"ar\":{},\"ag\":{},\"ab\":{},\"sar\":{},\"sag\":{},\"sab\":{}",
            self.ar, self.ag, self.ab, self.sar, self.sag, self.sab
        );
        let _ = write!(
            s,
            ",\"page\":{},\"pages\":{},\"encoding\":\"{}\",\"lines\":{},\"first_line\":{}",
            self.page,
            self.pages,
            self.encoding,
            self.lines,
            quote(&self.first_line)
        );
        let _ = write!(
            s,
            ",\"duration_ms\":{:.1},\"target_ms\":{:.0},\"idle_ms\":{},\"pid\":{},\"surface\":{},\"previews\":{}}}",
            self.duration_ms, self.target_ms, self.idle_ms, self.pid, self.surface, self.previews
        );
        s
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

struct VideoState {
    file: video::VideoFile,
    first: video::VideoFrame,
}

struct Helper {
    idle_ms: u64,
    surface: Option<surface::Surface>,
    canvas: Option<surface::Canvas>,
    scale: f32,
    theme: Theme,
    pdf: Option<pdf::PdfDoc>,
    pdf_page: u32,
    video: Option<VideoState>,
    previews: u32,
}

impl Helper {
    fn new(idle_ms: u64) -> Self {
        Self {
            idle_ms,
            surface: None,
            canvas: None,
            scale: 1.0,
            theme: THEME_DARK,
            pdf: None,
            pdf_page: 0,
            video: None,
            previews: 0,
        }
    }

    fn dims(&self) -> Result<(u32, u32), String> {
        let c = self.canvas.as_ref().ok_or_else(|| "no surface set".to_string())?;
        Ok((c.w, c.h))
    }

    fn publish(&mut self, kind: u32) {
        if let (Some(s), Some(c)) = (self.surface.as_mut(), self.canvas.as_mut()) {
            s.publish(c, kind);
        }
    }

    fn fill_bg(&mut self) {
        let bg = self.theme.bg;
        if let Some(c) = self.canvas.as_mut() {
            c.fill(bg);
        }
    }

    fn place_centered(&mut self, bgra: &[u8], w: u32, h: u32) {
        let Some(c) = self.canvas.as_mut() else { return };
        let dx = (c.w as i32 - w as i32) / 2;
        let dy = (c.h as i32 - h as i32) / 2;
        c.blit(bgra, w, h, dx, dy);
    }

    fn draw_frame_fit(canvas: &mut surface::Canvas, f: &video::VideoFrame, x: i32, y: i32, rw: u32, rh: u32) {
        let (dw, dh) = surface::fit_dims(f.w, f.h, rw.max(1), rh.max(1));
        if dw == 0 || dh == 0 {
            return;
        }
        let dx = x + (rw as i32 - dw as i32) / 2;
        let dy = y + (rh as i32 - dh as i32) / 2;
        if dw == f.w && dh == f.h {
            canvas.blit(&f.bgra, f.w, f.h, dx, dy);
        } else {
            canvas.blit_scaled(&f.bgra, f.w, f.h, dx, dy, dw, dh);
        }
    }

    fn cmd_surface(&mut self, rest: &str) -> Reply {
        let mut it = rest.split_whitespace();
        let name = it.next().unwrap_or("");
        let w: u32 = it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
        let h: u32 = it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
        let scale: f32 = it.next().and_then(|x| x.parse::<f32>().ok()).unwrap_or(1.0).clamp(0.5, 4.0);
        if name.is_empty() || w == 0 || h == 0 {
            return Reply::fail("SURFACE needs a name, width and height");
        }
        let mut surf = match surface::Surface::open(name, w, h) {
            Ok(s) => s,
            Err(e) => return Reply::fail(&e),
        };
        let mut canvas = match surface::Canvas::new(w, h) {
            Ok(c) => c,
            Err(e) => return Reply::fail(&e),
        };
        canvas.fill(self.theme.bg);
        surf.publish(&mut canvas, surface::KIND_NONE);
        self.surface = Some(surf);
        self.canvas = Some(canvas);
        self.scale = scale;
        self.pdf = None;
        self.pdf_page = 0;
        self.video = None;
        Reply { ok: true, kind: "surface", state: "ok", width: w, height: h, ..Default::default() }
    }

    fn cmd_preview(&mut self, path: &str) -> Reply {
        if path.is_empty() {
            return Reply::fail("PREVIEW needs a path");
        }
        if self.surface.is_none() {
            return Reply::fail("no surface set");
        }
        self.previews += 1;
        let meta = match std::fs::metadata(path) {
            Ok(m) => m,
            Err(e) => {
                self.video = None;
                self.pdf = None;
                return Reply::fail(&format!("cannot read file: {e}"));
            }
        };
        let ext = std::path::Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if meta.is_dir() {
            return Reply { ok: true, kind: "unsupported", state: "unsupported", reason: "folders are not previewed".into(), ..Default::default() };
        }
        let size = meta.len();
        if size > MAX_FILE_BYTES {
            self.video = None;
            self.pdf = None;
            return Reply { ok: true, kind: "skipped", state: "skipped", reason: "file is larger than 200 MB".into(), ..Default::default() };
        }
        let (cw, ch) = match self.dims() {
            Ok(d) => d,
            Err(e) => return Reply::fail(&e),
        };
        if is_text_ext(&ext) {
            self.video = None;
            self.pdf = None;
            if size > MAX_TEXT_BYTES {
                return Reply { ok: true, kind: "skipped", state: "skipped", reason: "text file is larger than 16 MB".into(), ..Default::default() };
            }
            let bytes = match std::fs::read(path) {
                Ok(b) => b,
                Err(e) => return Reply::fail(&format!("read text: {e}")),
            };
            let (txt, encoding) = text::decode_text(&bytes);
            let first = text::first_line(&txt, 120);
            let scale = self.scale;
            let theme = self.theme;
            self.fill_bg();
            let lines = match self.canvas.as_mut() {
                Some(c) => text::draw_text(c, &txt, scale, theme.text),
                None => 0,
            };
            self.publish(surface::KIND_TEXT);
            return Reply {
                ok: true,
                kind: "text",
                state: "ready",
                width: cw,
                height: ch,
                encoding,
                lines,
                first_line: first,
                ..Default::default()
            };
        }
        if is_image_ext(&ext) {
            self.video = None;
            self.pdf = None;
            let dec = match image::decode_image_path(path, cw, ch) {
                Ok(d) => d,
                Err(e) => return Reply::fail(&e),
            };
            let (ar, ag, ab) = surface::avg_rgb(&dec.bgra);
            self.fill_bg();
            self.place_centered(&dec.bgra, dec.w, dec.h);
            self.publish(surface::KIND_IMAGE);
            return Reply {
                ok: true,
                kind: "image",
                state: "ready",
                width: cw,
                height: ch,
                src_width: dec.src_w,
                src_height: dec.src_h,
                ar,
                ag,
                ab,
                ..Default::default()
            };
        }
        if is_video_ext(&ext) {
            self.pdf = None;
            self.pdf_page = 0;
            let vf = match video::open(path) {
                Ok(v) => v,
                Err(e) => {
                    self.video = None;
                    return Reply::fail(&e);
                }
            };
            let first = match vf.frame_at(None) {
                Ok(f) => f,
                Err(e) => {
                    self.video = None;
                    return Reply::fail(&e);
                }
            };
            let (ar, ag, ab) = surface::avg_rgb(&first.bgra);
            let duration_ms = vf.duration_ms;
            let src_w = first.w;
            let src_h = first.h;
            let theme = self.theme;
            if let Some(c) = self.canvas.as_mut() {
                c.fill(theme.bg);
                Self::draw_frame_fit(c, &first, 0, 0, cw, ch);
            }
            self.publish(surface::KIND_VIDEO);
            self.video = Some(VideoState { file: vf, first });
            return Reply {
                ok: true,
                kind: "video",
                state: "ready",
                width: cw,
                height: ch,
                src_width: src_w,
                src_height: src_h,
                ar,
                ag,
                ab,
                duration_ms,
                ..Default::default()
            };
        }
        if ext == "pdf" {
            self.video = None;
            let same = self.pdf.as_ref().map(|p| p.path == path).unwrap_or(false);
            if !same {
                self.pdf = None;
                match pdf::open_pdf(path) {
                    Ok(p) => {
                        self.pdf = Some(p);
                        self.pdf_page = 0;
                    }
                    Err(e) => return Reply::fail(&e),
                }
            } else {
                self.pdf_page = 0;
            }
            return self.render_pdf_page(0, cw, ch);
        }
        self.video = None;
        self.pdf = None;
        Reply { ok: true, kind: "unsupported", state: "unsupported", reason: "no preview for this file type".into(), ..Default::default() }
    }

    fn render_pdf_page(&mut self, index: u32, cw: u32, ch: u32) -> Reply {
        let Some(pd) = self.pdf.as_ref() else { return Reply::fail("no PDF preview open") };
        let pages = pd.pages;
        let dec = match pd.render_page(index, cw, ch) {
            Ok(d) => d,
            Err(e) => return Reply::fail(&e),
        };
        let (ar, ag, ab) = surface::avg_rgb(&dec.bgra);
        self.fill_bg();
        self.place_centered(&dec.bgra, dec.w, dec.h);
        self.publish(surface::KIND_PDF);
        Reply {
            ok: true,
            kind: "pdf",
            state: "ready",
            width: cw,
            height: ch,
            src_width: dec.src_w,
            src_height: dec.src_h,
            ar,
            ag,
            ab,
            page: index + 1,
            pages,
            ..Default::default()
        }
    }

    fn cmd_page(&mut self, rest: &str) -> Reply {
        let pages = match self.pdf.as_ref() {
            Some(p) => p.pages,
            None => return Reply::fail("no PDF preview open"),
        };
        let (cw, ch) = match self.dims() {
            Ok(d) => d,
            Err(e) => return Reply::fail(&e),
        };
        let arg = rest.trim().to_ascii_lowercase();
        let target = match arg.as_str() {
            "next" => (self.pdf_page + 1).min(pages.saturating_sub(1)),
            "prev" => self.pdf_page.saturating_sub(1),
            _ => match arg.parse::<u32>() {
                Ok(n) if n >= 1 && n <= pages => n - 1,
                Ok(_) => return Reply::fail(&format!("page out of range 1..{pages}")),
                Err(_) => return Reply::fail("PAGE needs next, prev or a page number"),
            },
        };
        self.pdf_page = target;
        self.render_pdf_page(target, cw, ch)
    }

    fn cmd_seek(&mut self, rest: &str) -> Reply {
        let ms: u32 = rest.trim().parse().unwrap_or(3000);
        let (cw, ch) = match self.dims() {
            Ok(d) => d,
            Err(e) => return Reply::fail(&e),
        };
        let Some(vs) = self.video.as_ref() else { return Reply::fail("no video preview open") };
        let duration_ms = vs.file.duration_ms;
        let target = if duration_ms > 100.0 {
            ms.min((duration_ms - 50.0).max(0.0) as u32)
        } else {
            ms
        };
        let seek = match vs.file.frame_at(Some(target)) {
            Ok(f) => f,
            Err(e) => return Reply::fail(&e),
        };
        let (sar, sag, sab) = surface::avg_rgb(&seek.bgra);
        let theme = self.theme;
        if let Some(c) = self.canvas.as_mut() {
            c.fill(theme.bg);
            let gap = 2i32;
            let top_h = (((ch as i32) - gap) / 2).max(1) as u32;
            let bottom_y = top_h as i32 + gap;
            let bottom_h = ch.saturating_sub(top_h + gap as u32).max(1);
            let vs = self.video.as_ref().expect("video state exists");
            Self::draw_frame_fit(c, &vs.first, 0, 0, cw, top_h);
            c.fill_rect(0, top_h as i32, cw as i32, gap, theme.line);
            Self::draw_frame_fit(c, &seek, 0, bottom_y, cw, bottom_h);
        }
        self.publish(surface::KIND_VIDEO);
        Reply {
            ok: true,
            kind: "video",
            state: "ready",
            width: cw,
            height: ch,
            src_width: seek.w,
            src_height: seek.h,
            sar,
            sag,
            sab,
            target_ms: target as f64,
            duration_ms,
            ..Default::default()
        }
    }

    fn handle(&mut self, line: &str) -> (Reply, bool) {
        let t0 = Instant::now();
        let line = line.trim();
        let (verb, rest) = match line.split_once(' ') {
            Some((v, r)) => (v.trim().to_ascii_uppercase(), r.trim()),
            None => (line.to_ascii_uppercase(), ""),
        };
        let mut quit = false;
        let mut reply = match verb.as_str() {
            "SURFACE" => self.cmd_surface(rest),
            "THEME" => match rest.trim().to_ascii_lowercase().as_str() {
                "light" => {
                    self.theme = THEME_LIGHT;
                    Reply { ok: true, kind: "theme", state: "ok", ..Default::default() }
                }
                "dark" => {
                    self.theme = THEME_DARK;
                    Reply { ok: true, kind: "theme", state: "ok", ..Default::default() }
                }
                _ => Reply::fail("THEME needs light or dark"),
            },
            "PREVIEW" => self.cmd_preview(rest),
            "PAGE" => self.cmd_page(rest),
            "SEEK" => self.cmd_seek(rest),
            "STATUS" => Reply { ok: true, kind: "status", state: "ok", ..Default::default() },
            "QUIT" => {
                quit = true;
                Reply { ok: true, kind: "quit", state: "ok", ..Default::default() }
            }
            other => Reply::fail(&format!("unknown command: {other}")),
        };
        reply.ms = t0.elapsed().as_secs_f64() * 1000.0;
        reply.idle_ms = self.idle_ms;
        reply.pid = std::process::id();
        reply.surface = self.surface.is_some();
        reply.previews = self.previews;
        (reply, quit)
    }
}

fn write_line(s: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{s}");
    let _ = out.flush();
}

fn main() {
    let mut idle_ms = DEFAULT_IDLE_MS;
    let mut stdio = false;
    let mut help = false;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--stdio" => stdio = true,
            "--idle-ms" => {
                i += 1;
                match args.get(i).and_then(|v| v.parse::<u64>().ok()) {
                    Some(v) if v > 0 => idle_ms = v,
                    _ => {
                        eprintln!("coredir-preview: --idle-ms needs a positive number");
                        std::process::exit(2);
                    }
                }
            }
            "--help" | "-h" => help = true,
            other => {
                eprintln!("coredir-preview: unknown argument: {other}");
                std::process::exit(2);
            }
        }
        i += 1;
    }
    if help || !stdio {
        println!(
            "coredir-preview {} - CoreDir preview helper\n\
             \n\
             USAGE: coredir-preview.exe --stdio [--idle-ms N]\n\
             Reads commands on stdin, writes one JSON line per command to stdout.\n\
             Default idle timeout: {} ms (the helper exits after that time without a command).\n\
             Limits: files over 200 MB are skipped; text preview reads up to 16 MB.\n",
            env!("CARGO_PKG_VERSION"),
            DEFAULT_IDLE_MS
        );
        if !help {
            std::process::exit(2);
        }
        return;
    }

    let (tx, rx) = mpsc::channel::<Option<String>>();
    std::thread::Builder::new()
        .name("stdin-reader".into())
        .spawn(move || {
            let stdin = std::io::stdin();
            let mut line = String::new();
            loop {
                line.clear();
                match stdin.lock().read_line(&mut line) {
                    Ok(0) | Err(_) => {
                        let _ = tx.send(None);
                        break;
                    }
                    Ok(_) => {
                        if tx.send(Some(line.trim_end_matches(['\r', '\n']).to_string())).is_err() {
                            break;
                        }
                    }
                }
            }
        })
        .ok();

    let mut helper = Helper::new(idle_ms);
    loop {
        match rx.recv_timeout(Duration::from_millis(idle_ms)) {
            Ok(Some(cmd)) => {
                if cmd.trim().is_empty() {
                    continue;
                }
                let (reply, quit) = helper.handle(&cmd);
                write_line(&reply.json());
                if quit {
                    break;
                }
            }
            // stdin closed (manager exited) or idle timeout: exit 0.
            Ok(None) | Err(RecvTimeoutError::Timeout) | Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}
