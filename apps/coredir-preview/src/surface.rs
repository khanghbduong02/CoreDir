//! Shared surface (manager-owned file mapping) and the offscreen canvas the
//! helper draws into before it publishes the frame.
//!
//! Shared memory layout (little-endian):
//!   0..4   magic "CDPV"
//!   4..8   version u32 (1)
//!   8..12  width u32 (pixels)
//!   12..16 height u32 (pixels)
//!   16..20 kind u32 (0 none, 1 text, 2 image, 3 video, 4 pdf)
//!   20..24 sequence u32 (incremented on every publish)
//!   24..64 reserved (zero)
//!   64..   width * height * 4 bytes, BGRA, top-down, alpha 255

use std::ffi::c_void;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
};
use windows::Win32::System::Memory::{
    MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, FILE_MAP_ALL_ACCESS,
    MEMORY_MAPPED_VIEW_ADDRESS,
};

pub const HEADER_BYTES: usize = 64;
pub const MAGIC: &[u8; 4] = b"CDPV";
pub const VERSION: u32 = 1;

pub const KIND_NONE: u32 = 0;
pub const KIND_TEXT: u32 = 1;
pub const KIND_IMAGE: u32 = 2;
pub const KIND_VIDEO: u32 = 3;
pub const KIND_PDF: u32 = 4;

/// The file-mapping view the manager created for one preview pane size.
pub struct Surface {
    mapping: HANDLE,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
    pub w: u32,
    pub h: u32,
    seq: u32,
}

impl Surface {
    pub fn open(name: &str, w: u32, h: u32) -> Result<Self, String> {
        if w == 0 || h == 0 || w > 8192 || h > 8192 {
            return Err(format!("bad surface size {w}x{h}"));
        }
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        let mapping =
            unsafe { OpenFileMappingW(FILE_MAP_ALL_ACCESS.0, false, PCWSTR(wide.as_ptr())) }
                .map_err(|e| format!("OpenFileMappingW: {e}"))?;
        let view = unsafe { MapViewOfFile(mapping, FILE_MAP_ALL_ACCESS, 0, 0, 0) };
        if view.Value.is_null() {
            unsafe {
                let _ = CloseHandle(mapping);
            }
            return Err("MapViewOfFile failed".into());
        }
        Ok(Self { mapping, view, w, h, seq: 0 })
    }

    /// Copy the canvas pixels and the header to the shared view.
    pub fn publish(&mut self, canvas: &mut Canvas, kind: u32) {
        let len = canvas.w as usize * canvas.h as usize * 4;
        let px = canvas.pixels_mut();
        for p in px.chunks_exact_mut(4) {
            p[3] = 255;
        }
        unsafe {
            let base = self.view.Value as *mut u8;
            std::ptr::copy_nonoverlapping(px.as_ptr(), base.add(HEADER_BYTES), len);
            self.seq = self.seq.wrapping_add(1);
            let mut hdr = [0u8; HEADER_BYTES];
            hdr[0..4].copy_from_slice(MAGIC);
            hdr[4..8].copy_from_slice(&VERSION.to_le_bytes());
            hdr[8..12].copy_from_slice(&self.w.to_le_bytes());
            hdr[12..16].copy_from_slice(&self.h.to_le_bytes());
            hdr[16..20].copy_from_slice(&kind.to_le_bytes());
            hdr[20..24].copy_from_slice(&self.seq.to_le_bytes());
            std::ptr::copy_nonoverlapping(hdr.as_ptr(), base, HEADER_BYTES);
        }
        std::sync::atomic::fence(std::sync::atomic::Ordering::Release);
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

/// Offscreen 32-bit top-down DIB (BGRA byte order) with a memory DC for GDI
/// text drawing.
pub struct Canvas {
    dc: HDC,
    bmp: HBITMAP,
    bits: *mut u8,
    pub w: u32,
    pub h: u32,
}

impl Canvas {
    pub fn new(w: u32, h: u32) -> Result<Self, String> {
        if w == 0 || h == 0 {
            return Err("empty canvas".into());
        }
        unsafe {
            let mut bmi = BITMAPINFO::default();
            bmi.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32), // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0 as u32,
                ..Default::default()
            };
            let mut bits: *mut c_void = std::ptr::null_mut();
            let bmp = CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
                .map_err(|e| format!("CreateDIBSection: {e}"))?;
            if bits.is_null() {
                let _ = DeleteObject(HGDIOBJ(bmp.0));
                return Err("CreateDIBSection: no pixel memory".into());
            }
            let dc = CreateCompatibleDC(None);
            let old = SelectObject(dc, HGDIOBJ(bmp.0));
            if old.is_invalid() {
                let _ = DeleteDC(dc);
                let _ = DeleteObject(HGDIOBJ(bmp.0));
                return Err("SelectObject: failed".into());
            }
            Ok(Self { dc, bmp, bits: bits as *mut u8, w, h })
        }
    }

    pub fn dc(&self) -> HDC {
        self.dc
    }

    pub fn pixels_mut(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.bits, self.w as usize * self.h as usize * 4) }
    }

    /// Fill the whole canvas with an opaque BGR color.
    pub fn fill(&mut self, bg_bgr: [u8; 3]) {
        let px = self.pixels_mut();
        for p in px.chunks_exact_mut(4) {
            p[0] = bg_bgr[0];
            p[1] = bg_bgr[1];
            p[2] = bg_bgr[2];
            p[3] = 255;
        }
    }

    /// Fill a rectangle (clamped) with an opaque BGR color.
    pub fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, bgr: [u8; 3]) {
        let cw = self.w as i32;
        let ch = self.h as i32;
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w).min(cw);
        let y1 = (y + h).min(ch);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let cw_u = cw as usize;
        let px = self.pixels_mut();
        for cy in y0..y1 {
            let row = cy as usize * cw_u;
            for cx in x0..x1 {
                let i = (row + cx as usize) * 4;
                px[i] = bgr[0];
                px[i + 1] = bgr[1];
                px[i + 2] = bgr[2];
                px[i + 3] = 255;
            }
        }
    }

    /// Copy a BGRA image (straight alpha) into the canvas at (dx, dy), one
    /// source pixel per canvas pixel, with alpha compositing.
    pub fn blit(&mut self, src: &[u8], sw: u32, sh: u32, dx: i32, dy: i32) {
        let cw = self.w as i32;
        let ch = self.h as i32;
        let px = self.pixels_mut();
        for y in 0..sh as i32 {
            let cy = dy + y;
            if cy < 0 || cy >= ch {
                continue;
            }
            for x in 0..sw as i32 {
                let cx = dx + x;
                if cx < 0 || cx >= cw {
                    continue;
                }
                let si = ((y * sw as i32 + x) * 4) as usize;
                let a = src[si + 3] as u32;
                if a == 0 {
                    continue;
                }
                let di = ((cy * cw + cx) * 4) as usize;
                if a == 255 {
                    px[di] = src[si];
                    px[di + 1] = src[si + 1];
                    px[di + 2] = src[si + 2];
                } else {
                    for k in 0..3 {
                        px[di + k] = ((src[si + k] as u32 * a + px[di + k] as u32 * (255 - a)) / 255) as u8;
                    }
                }
            }
        }
    }

    /// Bilinear scale of a BGRA image (straight alpha) into a rectangle of
    /// the canvas (used for video frames, which are decoded at source size).
    #[allow(clippy::too_many_arguments)]
    pub fn blit_scaled(&mut self, src: &[u8], sw: u32, sh: u32, dx: i32, dy: i32, dw: u32, dh: u32) {
        if sw == 0 || sh == 0 || dw == 0 || dh == 0 {
            return;
        }
        let cw = self.w as i32;
        let ch = self.h as i32;
        let swf = sw as f32;
        let shf = sh as f32;
        let px = self.pixels_mut();
        for y in 0..dh as i32 {
            let cy = dy + y;
            if cy < 0 || cy >= ch {
                continue;
            }
            let fy = ((y as f32 + 0.5) * shf / dh as f32 - 0.5).clamp(0.0, shf - 1.0);
            let y0 = fy.floor() as u32;
            let y1 = (y0 + 1).min(sh - 1);
            let wy = fy - y0 as f32;
            for x in 0..dw as i32 {
                let cx = dx + x;
                if cx < 0 || cx >= cw {
                    continue;
                }
                let fx = ((x as f32 + 0.5) * swf / dw as f32 - 0.5).clamp(0.0, swf - 1.0);
                let x0 = fx.floor() as u32;
                let x1 = (x0 + 1).min(sw - 1);
                let wx = fx - x0 as f32;
                let p00 = ((y0 * sw + x0) * 4) as usize;
                let p10 = ((y0 * sw + x1) * 4) as usize;
                let p01 = ((y1 * sw + x0) * 4) as usize;
                let p11 = ((y1 * sw + x1) * 4) as usize;
                let w00 = (1.0 - wx) * (1.0 - wy);
                let w10 = wx * (1.0 - wy);
                let w01 = (1.0 - wx) * wy;
                let w11 = wx * wy;
                let mut c = [0u32; 4];
                for (k, slot) in c.iter_mut().enumerate() {
                    let v = src[p00 + k] as f32 * w00
                        + src[p10 + k] as f32 * w10
                        + src[p01 + k] as f32 * w01
                        + src[p11 + k] as f32 * w11;
                    *slot = v.round().clamp(0.0, 255.0) as u32;
                }
                let a = c[3];
                if a == 0 {
                    continue;
                }
                let di = ((cy * cw + cx) * 4) as usize;
                if a >= 255 {
                    px[di] = c[0] as u8;
                    px[di + 1] = c[1] as u8;
                    px[di + 2] = c[2] as u8;
                } else {
                    for k in 0..3 {
                        px[di + k] = ((c[k] * a + px[di + k] as u32 * (255 - a)) / 255) as u8;
                    }
                }
            }
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(HGDIOBJ(self.bmp.0));
        }
    }
}

/// Fit `sw`x`sh` inside `max_w`x`max_h` keeping the aspect ratio.
pub fn fit_dims(sw: u32, sh: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    if sw == 0 || sh == 0 || max_w == 0 || max_h == 0 {
        return (0, 0);
    }
    let scale = (max_w as f32 / sw as f32).min(max_h as f32 / sh as f32);
    let dw = ((sw as f32 * scale).round() as u32).max(1).min(max_w);
    let dh = ((sh as f32 * scale).round() as u32).max(1).min(max_h);
    (dw, dh)
}

/// Average RGB (0..255) of a BGRA buffer, sampled.
pub fn avg_rgb(bgra: &[u8]) -> (u32, u32, u32) {
    let n = bgra.len() / 4;
    if n == 0 {
        return (0, 0, 0);
    }
    let step = (n / 50_000).max(1);
    let (mut r, mut g, mut b, mut c) = (0u64, 0u64, 0u64, 0u64);
    let mut i = 0;
    while i < n {
        let p = i * 4;
        b += bgra[p] as u64;
        g += bgra[p + 1] as u64;
        r += bgra[p + 2] as u64;
        c += 1;
        i += step;
    }
    ((r / c) as u32, (g / c) as u32, (b / c) as u32)
}
