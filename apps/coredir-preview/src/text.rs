//! Text and code preview: read the file, detect the encoding (UTF-8, UTF-16
//! little or big endian, ANSI/Windows-1252) and draw the first lines into
//! the canvas with GDI.

use crate::surface::Canvas;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, RECT};
use windows::Win32::Graphics::Gdi::{
    CreateFontW, DeleteObject, DrawTextW, SelectObject, SetBkMode, SetTextColor, CLEARTYPE_QUALITY,
    CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX,
    DT_SINGLELINE, DT_TOP, FF_DONTCARE, FW_NORMAL, HGDIOBJ, HFONT, TRANSPARENT,
};

/// Windows-1252 characters for bytes 0x80..0x9F (undefined slots keep the
/// control code point).
const CP1252_HIGH: [u16; 32] = [
    0x20AC, 0x0081, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039,
    0x0152, 0x008D, 0x017D, 0x008F, 0x0090, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014,
    0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x009D, 0x017E, 0x0178,
];

fn decode_ansi(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        let cp = if b < 0x80 {
            b as u32
        } else if b < 0xA0 {
            CP1252_HIGH[(b - 0x80) as usize] as u32
        } else {
            b as u32
        };
        out.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
    }
    out
}

/// Decode text bytes: BOM first (UTF-8, UTF-16 LE/BE), then valid UTF-8, then
/// a UTF-16 heuristic without BOM, else ANSI (Windows-1252).
pub fn decode_text(bytes: &[u8]) -> (String, &'static str) {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return (String::from_utf8_lossy(&bytes[3..]).into_owned(), "utf-8");
    }
    if bytes.starts_with(&[0xFF, 0xFE]) && !(bytes.len() >= 4 && bytes[2] == 0 && bytes[3] == 0) {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return (String::from_utf16_lossy(&units), "utf-16le");
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return (String::from_utf16_lossy(&units), "utf-16be");
    }
    // UTF-16 without a byte order mark: many NUL bytes on one side.
    if bytes.len() >= 8 && bytes.len() % 2 == 0 {
        let pairs = bytes.len() / 2;
        let (mut odd_nul, mut even_nul) = (0usize, 0usize);
        for i in 0..pairs {
            if bytes[i * 2] == 0 {
                even_nul += 1;
            }
            if bytes[i * 2 + 1] == 0 {
                odd_nul += 1;
            }
        }
        if odd_nul * 10 > pairs * 3 && even_nul * 10 < pairs {
            let units: Vec<u16> = bytes
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            return (String::from_utf16_lossy(&units), "utf-16le");
        }
        if even_nul * 10 > pairs * 3 && odd_nul * 10 < pairs {
            let units: Vec<u16> = bytes
                .chunks_exact(2)
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .collect();
            return (String::from_utf16_lossy(&units), "utf-16be");
        }
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => (s.to_string(), "utf-8"),
        Err(_) => (decode_ansi(bytes), "ansi"),
    }
}

/// First non-empty line of the text, cut to `max` characters.
pub fn first_line(text: &str, max: usize) -> String {
    let line = text.lines().map(|l| l.trim_end_matches('\r')).find(|l| !l.trim().is_empty()).unwrap_or("");
    line.chars().take(max).collect()
}

/// Draw the first lines of `text` into the canvas with a monospace font.
/// Returns the number of lines drawn.
pub fn draw_text(canvas: &mut Canvas, text: &str, scale: f32, text_bgr: [u8; 3]) -> u32 {
    let scale = scale.clamp(0.75, 4.0);
    let w = canvas.w as i32;
    let h = canvas.h as i32;
    let pad = (10.0 * scale).round() as i32;
    let line_h = ((18.0 * scale).round() as i32).max(8);
    let font_px = ((13.0 * scale).round() as i32).max(8);
    let max_lines = (((h - 2 * pad).max(line_h)) / line_h).max(1) as usize;
    let font: HFONT = unsafe {
        let family: Vec<u16> = "Consolas\0".encode_utf16().collect();
        CreateFontW(
            -font_px,
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET.0 as u32,
            CLIP_DEFAULT_PRECIS.0 as u32,
            CLIP_DEFAULT_PRECIS.0 as u32,
            CLEARTYPE_QUALITY.0 as u32,
            (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
            PCWSTR(family.as_ptr()),
        )
    };
    let dc = canvas.dc();
    let colorref = (text_bgr[0] as u32) << 16 | (text_bgr[1] as u32) << 8 | text_bgr[2] as u32;
    let mut drawn = 0u32;
    let mut buf: Vec<u16> = Vec::with_capacity(256);
    unsafe {
        let _ = SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(colorref));
        let old = SelectObject(dc, HGDIOBJ(font.0));
        let mut y = pad;
        for line in text.lines().take(max_lines) {
            let line = line.trim_end_matches('\r');
            // Tabs become 4 spaces; very long lines are cut (ellipsis by GDI).
            let mut s = String::with_capacity(line.len() + 8);
            for ch in line.chars().take(2000) {
                if ch == '\t' {
                    s.push_str("    ");
                } else if ch == '\r' || ch == '\n' {
                    continue;
                } else {
                    s.push(ch);
                }
            }
            buf.clear();
            buf.extend(s.encode_utf16());
            if buf.is_empty() {
                buf.push(b' ' as u16);
            }
            let mut rc = RECT { left: pad, top: y, right: (w - pad).max(pad + 1), bottom: (y + line_h).min(h) };
            let _ = DrawTextW(dc, &mut buf, &mut rc, DT_LEFT | DT_TOP | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
            drawn += 1;
            y += line_h;
            if y + line_h > h - pad {
                break;
            }
        }
        SelectObject(dc, old);
        let _ = DeleteObject(HGDIOBJ(font.0));
    }
    drawn
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_utf8_bom_plain_and_utf16() {
        assert_eq!(decode_text(b"\xEF\xBB\xBFhello").1, "utf-8");
        assert_eq!(decode_text(b"hello = 1\r\nworld").1, "utf-8");
        let mut le = vec![0xFF, 0xFE];
        for u in "caf\u{00E9}".encode_utf16() {
            le.extend_from_slice(&u.to_le_bytes());
        }
        let (s, enc) = decode_text(&le);
        assert_eq!(enc, "utf-16le");
        assert_eq!(s, "caf\u{00E9}");
        let mut be = vec![0xFE, 0xFF];
        for u in "ok".encode_utf16() {
            be.extend_from_slice(&u.to_be_bytes());
        }
        let (s, enc) = decode_text(&be);
        assert_eq!(enc, "utf-16be");
        assert_eq!(s, "ok");
    }

    #[test]
    fn ansi_uses_cp1252() {
        let (s, enc) = decode_text(&[b'c', b'a', b'f', 0xE9, b' ', 0x80]);
        assert_eq!(enc, "ansi");
        assert_eq!(s, "caf\u{00E9} \u{20AC}");
    }

    #[test]
    fn first_line_skips_blank_lines_and_cuts() {
        assert_eq!(first_line("\n\n  hello world  \nsecond", 5), "  hel");
        assert_eq!(first_line("\r\nline one\r\n", 40), "line one");
    }
}
