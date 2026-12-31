//! Direct2D + DirectWrite renderer. The HWND render target is created on a
//! worker thread (device creation costs ~140 ms on a cold start) so the window
//! can show GDI frames at once. The worker creates no theme resources; the UI
//! thread installs the app's current tokens before the renderer is used. The
//! factory is multithreaded; the target is handed to the UI thread and used
//! there only. Draws a `Scene`.

use crate::scene::{Align, Role, Scene, NO_ICON, NO_IMAGE};
use crate::theme::Tokens;
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_ALPHA_MODE_UNKNOWN, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1SolidColorBrush,
    D2D1_BITMAP_PROPERTIES, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_FACTORY_TYPE_MULTI_THREADED,
    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_FEATURE_LEVEL_DEFAULT,
    D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_ROUNDED_RECT,
    D2D1_PRESENT_OPTIONS_IMMEDIATELY, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_RENDER_TARGET_USAGE_NONE, D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_UNKNOWN};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub struct D2dJob {
    pub hwnd: HWND,
    pub dpi: f32,
}

pub enum D2dInit {
    Ready(D2dRenderer),
    Failed(String),
}

// Direct2D interfaces and HWND hold raw pointers, so they are not auto-Send.
// The factory is multithreaded: the worker creates the target and drops its
// references when it sends the message; the UI thread is then the only owner.
// The job only carries the window handle to that one worker thread.
pub struct SendJob(pub D2dJob);
unsafe impl Send for SendJob {}
pub struct SendInit(pub D2dInit);
unsafe impl Send for SendInit {}

/// Start the Direct2D worker. It creates the factories, waits for one
/// `D2dJob`, creates the render target, sends the result on the returned
/// channel and then posts `notify_msg` to the window so the UI thread drains
/// the channel.
pub fn spawn_worker(notify_msg: u32) -> (Sender<SendJob>, Receiver<SendInit>) {
    let (job_tx, job_rx) = channel::<SendJob>();
    let (init_tx, init_rx) = channel::<SendInit>();
    let init_tx_main = init_tx.clone();
    let spawned = std::thread::Builder::new()
        .name("d2d-init".into())
        .spawn(move || {
            let factories = create_factories();
            let Ok(SendJob(job)) = job_rx.recv() else { return };
            let init = match factories {
                Ok((d2d, dwrite)) => match D2dRenderer::from_parts(d2d, dwrite, job.hwnd, job.dpi) {
                    Ok(r) => D2dInit::Ready(r),
                    Err(e) => D2dInit::Failed(e),
                },
                Err(e) => D2dInit::Failed(e),
            };
            let posted = init_tx.send(SendInit(init)).is_ok();
            if posted {
                unsafe {
                    let _ = PostMessageW(job.hwnd, notify_msg, WPARAM(0), LPARAM(0));
                }
            }
        });
    if let Err(e) = spawned {
        let _ = init_tx_main.send(SendInit(D2dInit::Failed(format!("spawn d2d-init: {e}"))));
    }
    (job_tx, init_rx)
}

fn create_factories() -> Result<(ID2D1Factory, IDWriteFactory), String> {
    let d2d: ID2D1Factory =
        unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_MULTI_THREADED, None) }
            .map_err(|e| format!("D2D1CreateFactory: {e}"))?;
    let dwrite: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }
        .map_err(|e| format!("DWriteCreateFactory: {e}"))?;
    Ok((d2d, dwrite))
}

fn make_brushes(
    rt: &ID2D1HwndRenderTarget,
    tokens: &Tokens,
) -> Result<Vec<ID2D1SolidColorBrush>, String> {
    let mut v = Vec::with_capacity(Role::COUNT);
    for role in Role::ALL {
        let b = unsafe { rt.CreateSolidColorBrush(&tokens.color(role).d2d(), None) }
            .map_err(|e| format!("CreateSolidColorBrush: {e}"))?;
        v.push(b);
    }
    Ok(v)
}

pub struct D2dRenderer {
    d2d: ID2D1Factory,
    hwnd: HWND,
    dpi: f32,
    /// Theme colors in use (the installed table, or a blend during the
    /// theme cross-fade); set by the UI thread.
    tokens: Option<Tokens>,
    /// Name of the installed theme table: "light", "dark" or "none".
    theme_name: &'static str,
    rt: Option<ID2D1HwndRenderTarget>,
    brushes: Option<Vec<ID2D1SolidColorBrush>>,
    fmt_left: IDWriteTextFormat,
    fmt_right: IDWriteTextFormat,
    fmt_center: IDWriteTextFormat,
    /// Icon bitmaps for the current render target, keyed by scene icon key.
    bitmaps: HashMap<u64, ID2D1Bitmap>,
    /// Preview picture bitmaps of the current scene (at most one is kept).
    images: HashMap<u64, ID2D1Bitmap>,
}

impl D2dRenderer {
    fn from_parts(
        d2d: ID2D1Factory,
        dwrite: IDWriteFactory,
        hwnd: HWND,
        dpi: f32,
    ) -> Result<Self, String> {
        let family: Vec<u16> = "Segoe UI\0".encode_utf16().collect();
        let locale: Vec<u16> = "en-us\0".encode_utf16().collect();
        let make = |align| -> Result<IDWriteTextFormat, String> {
            let f = unsafe {
                dwrite
                    .CreateTextFormat(
                        PCWSTR(family.as_ptr()),
                        None,
                        DWRITE_FONT_WEIGHT_NORMAL,
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        13.0,
                        PCWSTR(locale.as_ptr()),
                    )
                    .map_err(|e| format!("CreateTextFormat: {e}"))?
            };
            unsafe {
                f.SetTextAlignment(align).ok();
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER).ok();
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP).ok();
            }
            Ok(f)
        };
        let fmt_left = make(DWRITE_TEXT_ALIGNMENT_LEADING)?;
        let fmt_right = make(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
        let fmt_center = make(DWRITE_TEXT_ALIGNMENT_CENTER)?;
        let rt = create_rt(&d2d, hwnd, dpi)?;
        drop(dwrite);
        Ok(Self {
            d2d,
            hwnd,
            dpi,
            tokens: None,
            theme_name: "none",
            rt: Some(rt),
            brushes: None,
            fmt_left,
            fmt_right,
            fmt_center,
            bitmaps: HashMap::new(),
            images: HashMap::new(),
        })
    }

    /// Drop the target so the next paint recreates it (resize or DPI change).
    pub fn on_resize(&mut self) {
        self.rt = None;
        self.brushes = None;
        self.bitmaps.clear();
        self.images.clear();
    }

    pub fn set_dpi(&mut self, dpi: f32) {
        self.dpi = dpi;
        self.on_resize();
    }

    /// Make sure the target matches the window's current client size and DPI.
    /// If the window was resized or moved to another monitor while the worker
    /// was creating the target, drop it so the next paint recreates it.
    pub fn sync_to_window(&mut self, hwnd: HWND, dpi: f32) {
        if (self.dpi - dpi).abs() > 0.01 {
            self.set_dpi(dpi);
            return;
        }
        let (w, h) = crate::window::client_size_px(hwnd);
        let size_ok = match &self.rt {
            Some(rt) => {
                let s = unsafe { rt.GetPixelSize() };
                s.width == w.max(1) as u32 && s.height == h.max(1) as u32
            }
            None => false,
        };
        if !size_ok {
            self.on_resize();
        }
    }

    fn rebuild_brushes(&mut self) {
        if let (Some(rt), Some(tokens)) = (self.rt.as_ref(), self.tokens.as_ref()) {
            match make_brushes(rt, tokens) {
                Ok(b) => self.brushes = Some(b),
                Err(_) => self.on_resize(),
            }
        }
    }

    /// Install a theme table: its colors and its name.
    pub fn set_theme(&mut self, tokens: &'static Tokens) {
        self.tokens = Some(*tokens);
        self.theme_name = crate::theme::name(tokens);
        self.rebuild_brushes();
    }

    /// Change the reported theme name now; the colors follow via `set_colors`
    /// (used when the theme cross-fade starts).
    pub fn set_theme_name(&mut self, tokens: &'static Tokens) {
        self.theme_name = crate::theme::name(tokens);
    }

    /// Use blended colors for the next frames of the theme cross-fade.
    pub fn set_colors(&mut self, colors: &Tokens) {
        if self.tokens.is_some() {
            self.tokens = Some(*colors);
            self.rebuild_brushes();
        }
    }

    /// Theme of the installed token table: "light" or "dark".
    pub fn theme_name(&self) -> &'static str {
        self.theme_name
    }

    fn ensure_rt(&mut self) -> Result<(), String> {
        if self.rt.is_none() {
            let tokens = self.tokens.ok_or("renderer theme is not set")?;
            let rt = create_rt(&self.d2d, self.hwnd, self.dpi)?;
            let brushes = make_brushes(&rt, &tokens)?;
            self.rt = Some(rt);
            self.brushes = Some(brushes);
        }
        Ok(())
    }

    /// Paint one scene. On failure the target is dropped and the caller
    /// switches to the GDI fallback.
    pub fn render(&mut self, scene: &Scene) -> Result<(), String> {
        self.ensure_rt()?;
        let tokens = self.tokens.ok_or("renderer theme is not set")?;
        let rt = self.rt.as_ref().expect("rt exists").clone();
        let bg = tokens.color(Role::Bg).d2d();
        let end_ok = {
            let brushes = self.brushes.as_ref().expect("brushes exist");
            let fmt_left = &self.fmt_left;
            let fmt_right = &self.fmt_right;
            let fmt_center = &self.fmt_center;
            let bitmaps = &mut self.bitmaps;
            let images = &mut self.images;
            unsafe {
                rt.BeginDraw();
                rt.Clear(Some(&bg));
                for item in &scene.items {
                    let r = D2D_RECT_F {
                        left: item.rect.l,
                        top: item.rect.t,
                        right: item.rect.r,
                        bottom: item.rect.b,
                    };
                    let brush = &brushes[item.role.index()];
                    if item.fill {
                        if item.radius > 0.0 || item.outline {
                            let max_r = ((item.rect.r - item.rect.l).min(item.rect.b - item.rect.t) * 0.5).max(0.0);
                            let rad = item.radius.min(max_r);
                            let rr = D2D1_ROUNDED_RECT { rect: r, radiusX: rad, radiusY: rad };
                            if item.outline {
                                rt.DrawRoundedRectangle(&rr, brush, 1.0, None);
                            } else {
                                rt.FillRoundedRectangle(&rr, brush);
                            }
                        } else {
                            let _ = rt.FillRectangle(&r, brush);
                        }
                    } else if item.icon != NO_ICON {
                        if let Some(si) = scene.icons.get(item.icon as usize) {
                            if !bitmaps.contains_key(&si.key) {
                                let img = &si.image;
                                let props = D2D1_BITMAP_PROPERTIES {
                                    pixelFormat: D2D1_PIXEL_FORMAT {
                                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                                    },
                                    dpiX: 96.0,
                                    dpiY: 96.0,
                                };
                                let size = D2D_SIZE_U { width: img.width as u32, height: img.height as u32 };
                                if let Ok(bmp) = rt.CreateBitmap(
                                    size,
                                    Some(img.bgra.as_ptr() as *const core::ffi::c_void),
                                    img.width as u32 * 4,
                                    &props,
                                ) {
                                    if bitmaps.len() >= 512 {
                                        bitmaps.clear();
                                    }
                                    bitmaps.insert(si.key, bmp);
                                }
                            }
                            if let Some(bmp) = bitmaps.get(&si.key) {
                                let _ = rt.DrawBitmap(
                                    bmp,
                                    Some(&r),
                                    1.0,
                                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                                    None,
                                );
                            }
                        }
                    } else if item.image != NO_IMAGE {
                        if let Some(si) = scene.images.get(item.image as usize) {
                            if !images.contains_key(&si.key) {
                                let props = D2D1_BITMAP_PROPERTIES {
                                    pixelFormat: D2D1_PIXEL_FORMAT {
                                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                                    },
                                    dpiX: 96.0,
                                    dpiY: 96.0,
                                };
                                let size = D2D_SIZE_U { width: si.width, height: si.height };
                                if let Ok(bmp) = rt.CreateBitmap(
                                    size,
                                    Some(si.bgra.as_ptr() as *const core::ffi::c_void),
                                    si.width * 4,
                                    &props,
                                ) {
                                    images.insert(si.key, bmp);
                                }
                            }
                            if let Some(bmp) = images.get(&si.key) {
                                let _ = rt.DrawBitmap(
                                    bmp,
                                    Some(&r),
                                    1.0,
                                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                                    None,
                                );
                            }
                        }
                    } else if item.text_len > 0 {
                        let start = item.text_start as usize;
                        let end = start + item.text_len as usize;
                        let units = &scene.text[start..end];
                        let fmt = match item.align {
                            Align::Left => fmt_left,
                            Align::Right => fmt_right,
                            Align::Center => fmt_center,
                        };
                        rt.DrawText(
                            units,
                            fmt,
                            &r,
                            brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }
                // Keep only the preview pictures of this frame.
                images.retain(|k, _| scene.images.iter().any(|s| s.key == *k));
                rt.EndDraw(None, None).is_ok()
            }
        };
        if !end_ok {
            self.rt = None;
            self.brushes = None;
            return Err("EndDraw failed (device lost); using GDI fallback".into());
        }
        Ok(())
    }
}

fn create_rt(d2d: &ID2D1Factory, hwnd: HWND, dpi: f32) -> Result<ID2D1HwndRenderTarget, String> {
    let (w, h) = crate::window::client_size_px(hwnd);
    let props = D2D1_RENDER_TARGET_PROPERTIES {
        r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
        pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_UNKNOWN, alphaMode: D2D1_ALPHA_MODE_UNKNOWN },
        dpiX: dpi,
        dpiY: dpi,
        usage: D2D1_RENDER_TARGET_USAGE_NONE,
        minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
    };
    let hprops = D2D1_HWND_RENDER_TARGET_PROPERTIES {
        hwnd,
        pixelSize: D2D_SIZE_U { width: w.max(1) as u32, height: h.max(1) as u32 },
        // Present at once: EndDraw must not wait for the display refresh (it
        // blocked 25-45 ms per frame otherwise, measured in Phase 1B).
        presentOptions: D2D1_PRESENT_OPTIONS_IMMEDIATELY,
    };
    unsafe {
        let rt = d2d
            .CreateHwndRenderTarget(&props, &hprops)
            .map_err(|e| format!("CreateHwndRenderTarget: {e}"))?;
        rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE);
        Ok(rt)
    }
}
