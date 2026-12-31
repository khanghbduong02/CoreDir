//! GDI fallback renderer: draws a `Scene` (filled rectangles and single-line
//! text) with cached brushes. Used for the first frame before Direct2D is
//! ready and whenever the Direct2D target is not available.

use crate::icons::IconImage;
use crate::scene::{Align, Role, Scene, NO_ICON, NO_IMAGE};
use crate::theme::Tokens;
use std::collections::HashMap;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, RECT, SIZE};
use windows::Win32::Graphics::Gdi::{
    AlphaBlend, CreateCompatibleDC, CreateDIBSection, CreateFontW, CreatePen, CreateSolidBrush,
    DeleteDC, DeleteObject, DrawTextW, FillRect, GetStockObject, GetTextExtentPoint32W, RoundRect,
    SelectObject, SetBkMode, SetTextColor, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, DIB_RGB_COLORS,
    DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, FF_DONTCARE,
    FW_NORMAL, HBITMAP, HBRUSH, HDC, HFONT, HGDIOBJ, HPEN, NULL_BRUSH, NULL_PEN,
    OUT_DEFAULT_PRECIS, PS_SOLID, TRANSPARENT,
};

/// One cached GDI icon: a memory DC with a 32-bit top-down DIB selected.
struct IconGdi {
    dc: HDC,
    bmp: HBITMAP,
    w: i32,
    h: i32,
}

impl IconGdi {
    unsafe fn free(self) {
        let _ = DeleteDC(self.dc);
        let _ = DeleteObject(HGDIOBJ(self.bmp.0));
    }
}

unsafe fn make_icon_gdi(img: &IconImage) -> Option<IconGdi> {
    make_dib_gdi(&img.bgra, img.width as u32, img.height as u32)
}

/// One cached GDI bitmap for a BGRA buffer (icons and preview pictures).
unsafe fn make_dib_gdi(bgra: &[u8], width: u32, height: u32) -> Option<IconGdi> {
    let w = width as i32;
    let h = height as i32;
    if w <= 0 || h <= 0 || bgra.len() != (w as usize) * (h as usize) * 4 {
        return None;
    }
    let mut bmi = BITMAPINFO::default();
    bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = w;
    bmi.bmiHeader.biHeight = -h; // top-down DIB
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB.0 as u32;
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    let bmp = CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
    if bits.is_null() {
        let _ = DeleteObject(HGDIOBJ(bmp.0));
        return None;
    }
    std::ptr::copy_nonoverlapping(bgra.as_ptr(), bits as *mut u8, bgra.len());
    let dc = CreateCompatibleDC(None);
    let old = SelectObject(dc, HGDIOBJ(bmp.0));
    if old.is_invalid() {
        let _ = DeleteDC(dc);
        let _ = DeleteObject(HGDIOBJ(bmp.0));
        return None;
    }
    Some(IconGdi { dc, bmp, w, h })
}

pub struct GdiRenderer {
    font: HFONT,
    brushes: [HBRUSH; Role::COUNT],
    /// 1 px pens for the rounded outlines (one per theme role).
    pens: [HPEN; Role::COUNT],
    tokens: Tokens,
    theme_name: &'static str,
    dpi: f32,
    text_buf: Vec<u16>,
    icons: HashMap<u64, Option<IconGdi>>,
    /// Preview picture bitmaps of the current scene (at most one is kept).
    images: HashMap<u64, Option<IconGdi>>,
}

impl GdiRenderer {
    pub fn new(dpi: f32, tokens: &'static Tokens) -> Self {
        unsafe {
            Self {
                font: make_font(dpi),
                brushes: make_brushes(tokens),
                pens: make_pens(tokens),
                tokens: *tokens,
                theme_name: crate::theme::name(tokens),
                dpi,
                text_buf: Vec::with_capacity(256),
                icons: HashMap::new(),
                images: HashMap::new(),
            }
        }
    }

    pub fn set_dpi(&mut self, dpi: f32) {
        if (dpi - self.dpi).abs() < 0.01 {
            return;
        }
        self.dpi = dpi;
        unsafe {
            let _ = DeleteObject(HGDIOBJ(self.font.0));
            self.font = make_font(dpi);
        }
    }

    pub fn set_theme(&mut self, tokens: &'static Tokens) {
        unsafe {
            let old = std::mem::replace(&mut self.brushes, make_brushes(tokens));
            delete_brushes(&old);
            let old_pen = std::mem::replace(&mut self.pens, make_pens(tokens));
            delete_pens(&old_pen);
        }
        self.tokens = *tokens;
        self.theme_name = crate::theme::name(tokens);
    }

    /// Change the reported theme name now; the colors follow via `set_colors`
    /// (used when the theme cross-fade starts).
    pub fn set_theme_name(&mut self, tokens: &'static Tokens) {
        self.theme_name = crate::theme::name(tokens);
    }

    /// Use blended colors for the next frames of the theme cross-fade.
    pub fn set_colors(&mut self, colors: &Tokens) {
        unsafe {
            let old = std::mem::replace(&mut self.brushes, make_brushes(colors));
            delete_brushes(&old);
            let old_pen = std::mem::replace(&mut self.pens, make_pens(colors));
            delete_pens(&old_pen);
        }
        self.tokens = *colors;
    }

    /// Theme of the installed token table: "light" or "dark".
    pub fn theme_name(&self) -> &'static str {
        self.theme_name
    }

    pub fn paint(&mut self, hdc: HDC, scene: &Scene) {
        let scale = self.dpi / 96.0;
        unsafe {
            let _ = SetBkMode(hdc, TRANSPARENT);
            let old_font = SelectObject(hdc, HGDIOBJ(self.font.0));
            let null_brush = GetStockObject(NULL_BRUSH);
            let old_brush = SelectObject(hdc, null_brush);
            let null_pen = GetStockObject(NULL_PEN);
            for item in &scene.items {
                let mut rc = RECT {
                    left: (item.rect.l * scale).round() as i32,
                    top: (item.rect.t * scale).round() as i32,
                    right: (item.rect.r * scale).round() as i32,
                    bottom: (item.rect.b * scale).round() as i32,
                };
                if item.fill {
                    if item.outline || item.radius > 0.0 {
                        let min_side = (rc.right - rc.left).min(rc.bottom - rc.top) as f32;
                        let d = (2.0 * item.radius.min((min_side * 0.5).max(0.0)) * scale).round() as i32;
                        let d = d.max(2);
                        if item.outline {
                            let old_pen = SelectObject(hdc, HGDIOBJ(self.pens[item.role.index()].0));
                            let _ = RoundRect(hdc, rc.left, rc.top, rc.right, rc.bottom, d, d);
                            SelectObject(hdc, old_pen);
                        } else {
                            let old_pen = SelectObject(hdc, null_pen);
                            SelectObject(hdc, HGDIOBJ(self.brushes[item.role.index()].0));
                            let _ = RoundRect(hdc, rc.left, rc.top, rc.right, rc.bottom, d, d);
                            SelectObject(hdc, null_brush);
                            SelectObject(hdc, old_pen);
                        }
                    } else {
                        let _ = FillRect(hdc, &rc, self.brushes[item.role.index()]);
                    }
                } else if item.icon != NO_ICON {
                    if let Some(si) = scene.icons.get(item.icon as usize) {
                        if !self.icons.contains_key(&si.key) {
                            if self.icons.len() >= 512 {
                                for (_, old) in self.icons.drain() {
                                    if let Some(ig) = old {
                                        ig.free();
                                    }
                                }
                            }
                            let built = make_icon_gdi(&si.image);
                            self.icons.insert(si.key, built);
                        }
                        if let Some(Some(ig)) = self.icons.get(&si.key) {
                            let ftn = BLENDFUNCTION {
                                BlendOp: 0,
                                BlendFlags: 0,
                                SourceConstantAlpha: 255,
                                AlphaFormat: 1,
                            };
                            let _ = AlphaBlend(
                                hdc, rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top, ig.dc, 0, 0, ig.w, ig.h, ftn,
                            );
                        }
                    }
                } else if item.image != NO_IMAGE {
                    if let Some(si) = scene.images.get(item.image as usize) {
                        if !self.images.contains_key(&si.key) {
                            let built = make_dib_gdi(&si.bgra, si.width, si.height);
                            self.images.insert(si.key, built);
                        }
                        if let Some(Some(ig)) = self.images.get(&si.key) {
                            let ftn = BLENDFUNCTION {
                                BlendOp: 0,
                                BlendFlags: 0,
                                SourceConstantAlpha: 255,
                                AlphaFormat: 1,
                            };
                            let _ = AlphaBlend(
                                hdc, rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top, ig.dc, 0, 0, ig.w, ig.h, ftn,
                            );
                        }
                    }
                } else if item.text_len > 0 {
                    let start = item.text_start as usize;
                    let end = start + item.text_len as usize;
                    self.text_buf.clear();
                    self.text_buf.extend_from_slice(&scene.text[start..end]);
                    let color = self.tokens.color(item.role);
                    let _ = SetTextColor(hdc, COLORREF(color.colorref()));
                    let align = match item.align {
                        Align::Left => DT_LEFT,
                        Align::Right => DT_RIGHT,
                        Align::Center => DT_CENTER,
                    };
                    DrawTextW(
                        hdc,
                        &mut self.text_buf,
                        &mut rc,
                        align | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                    );
                }
            }
            // Keep only the preview pictures of this frame: a new preview
            // replaces the old bitmap instead of piling them up.
            self.images.retain(|k, v| {
                let keep = scene.images.iter().any(|s| s.key == *k);
                if !keep {
                    if let Some(ig) = v.take() {
                        ig.free();
                    }
                }
                keep
            });
            let _ = SelectObject(hdc, old_brush);
            let _ = SelectObject(hdc, old_font);
        }
    }
}

impl Drop for GdiRenderer {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(self.font.0));
            delete_brushes(&self.brushes);
            delete_pens(&self.pens);
            for (_, old) in self.icons.drain() {
                if let Some(ig) = old {
                    ig.free();
                }
            }
            for (_, old) in self.images.drain() {
                if let Some(ig) = old {
                    ig.free();
                }
            }
        }
    }
}

/// Text width measurement with the same Segoe UI 13 DIP font the renderers
/// use. Used for breadcrumb, tab and text-caret geometry in DIPs. GDI widths
/// are close to DirectWrite widths for this UI font, so both renderers get the
/// same layout.
pub struct TextMeasure {
    dc: HDC,
    font: HFONT,
    dpi: f32,
    buf: Vec<u16>,
}

impl TextMeasure {
    pub fn new(dpi: f32) -> Self {
        unsafe {
            let dc = CreateCompatibleDC(None);
            let font = make_font(dpi);
            let _ = SelectObject(dc, HGDIOBJ(font.0));
            Self { dc, font, dpi, buf: Vec::with_capacity(256) }
        }
    }

    pub fn set_dpi(&mut self, dpi: f32) {
        if (dpi - self.dpi).abs() < 0.01 {
            return;
        }
        self.dpi = dpi;
        unsafe {
            let _ = DeleteObject(HGDIOBJ(self.font.0));
            self.font = make_font(dpi);
            let _ = SelectObject(self.dc, HGDIOBJ(self.font.0));
        }
    }

    /// Width of `s` in DIPs (device-independent pixels).
    pub fn width_dip(&mut self, s: &str) -> f32 {
        self.buf.clear();
        self.buf.extend(s.encode_utf16());
        let mut size = SIZE::default();
        unsafe {
            let _ = GetTextExtentPoint32W(self.dc, &self.buf, &mut size);
        }
        size.cx as f32 * 96.0 / self.dpi
    }
}

impl Drop for TextMeasure {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(self.font.0));
            let _ = DeleteDC(self.dc);
        }
    }
}

unsafe fn make_brushes(tokens: &Tokens) -> [HBRUSH; Role::COUNT] {
    std::array::from_fn(|i| {
        let role = Role::ALL[i];
        CreateSolidBrush(COLORREF(tokens.color(role).colorref()))
    })
}

unsafe fn delete_brushes(brushes: &[HBRUSH; Role::COUNT]) {
    for b in brushes {
        let _ = DeleteObject(HGDIOBJ(b.0));
    }
}

unsafe fn make_pens(tokens: &Tokens) -> [HPEN; Role::COUNT] {
    std::array::from_fn(|i| {
        let role = Role::ALL[i];
        CreatePen(PS_SOLID, 1, COLORREF(tokens.color(role).colorref()))
    })
}

unsafe fn delete_pens(pens: &[HPEN; Role::COUNT]) {
    for p in pens {
        let _ = DeleteObject(HGDIOBJ(p.0));
    }
}

unsafe fn make_font(dpi: f32) -> HFONT {
    let family: Vec<u16> = "Segoe UI\0".encode_utf16().collect();
    let height = -((13.0 * dpi / 96.0).round() as i32).max(1);
    CreateFontW(
        height,
        0,
        0,
        0,
        FW_NORMAL.0 as i32,
        0,
        0,
        0,
        DEFAULT_CHARSET.0 as u32,
        OUT_DEFAULT_PRECIS.0 as u32,
        CLIP_DEFAULT_PRECIS.0 as u32,
        CLEARTYPE_QUALITY.0 as u32,
        (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
        PCWSTR(family.as_ptr()),
    )
}
