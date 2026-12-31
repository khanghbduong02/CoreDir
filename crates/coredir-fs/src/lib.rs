//! CoreDir file system layer. No UI code.
//!
//! Phase 1B provides the directory listing worker pool (I/O completion ports,
//! `listing`) plus the path and string helpers it uses. Phase 1E adds the file
//! operations engine (`ops`: copy, move, Recycle Bin delete, rename, undo
//! journal) and its Recycle Bin helpers (`recycle`).

pub mod listing;
pub mod ops;
pub mod recycle;

use windows::core::PCWSTR;
use windows::Win32::Storage::FileSystem::GetFullPathNameW;

/// Convert a folder path to a normalized absolute UTF-16 path (no NUL).
pub fn to_full_path_utf16(input: &str) -> Vec<u16> {
    let wide: Vec<u16> = input.encode_utf16().chain(std::iter::once(0)).collect();
    let mut buf = vec![0u16; 512];
    loop {
        let n = unsafe { GetFullPathNameW(PCWSTR(wide.as_ptr()), Some(&mut buf[..]), None) };
        if n == 0 {
            // Fall back to the raw input if Windows cannot resolve it.
            return input.encode_utf16().collect();
        }
        let n = n as usize;
        if n < buf.len() {
            buf.truncate(n);
            return buf;
        }
        buf.resize(n + 1, 0);
    }
}

/// Decode UTF-16 units into UTF-8 (lossy for unpaired surrogates).
pub fn utf16_to_utf8(units: &[u16], out: &mut Vec<u8>) {
    out.clear();
    let mut i = 0;
    while i < units.len() && units[i] < 0x80 {
        out.push(units[i] as u8);
        i += 1;
    }
    if i == units.len() {
        return;
    }
    for r in char::decode_utf16(units[i..].iter().copied()) {
        let c = r.unwrap_or(char::REPLACEMENT_CHARACTER);
        let mut b = [0u8; 4];
        out.extend_from_slice(c.encode_utf8(&mut b).as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_path_is_absolute_and_has_no_nul() {
        let full = to_full_path_utf16(".");
        assert!(!full.is_empty());
        assert!(!full.contains(&0));
        let s = String::from_utf16(&full).unwrap();
        assert!(s.len() >= 3 && s.as_bytes()[1] == b':', "unexpected full path: {s}");
    }

    #[test]
    fn utf16_to_utf8_handles_mixed_and_unpaired() {
        let mut out = Vec::new();
        let units: Vec<u16> = "ab€d".encode_utf16().chain([0xD800, 'e' as u16]).collect();
        utf16_to_utf8(&units, &mut out);
        assert_eq!(String::from_utf8(out).unwrap(), "ab€d\u{FFFD}e");
    }
}
