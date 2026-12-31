//! Text formatting for list cells and the status bar.

use std::fmt::Write as _;
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::Storage::FileSystem::FileTimeToLocalFileTime;
use windows::Win32::System::Time::FileTimeToSystemTime;

/// "1234567" -> "1,234,567"
pub fn fmt_thousands(n: usize, out: &mut String) {
    let digits = n.to_string();
    let len = digits.len();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (len - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
}

/// Explorer-style size text.
pub fn fmt_size(bytes: u64, out: &mut String) {
    if bytes < 1024 {
        let _ = write!(out, "{bytes} B");
    } else if bytes < 1024 * 1024 {
        let _ = write!(out, "{:.1} KB", bytes as f64 / 1024.0);
    } else if bytes < 1024 * 1024 * 1024 {
        let _ = write!(out, "{:.1} MB", bytes as f64 / (1024.0 * 1024.0));
    } else if bytes < 1024u64 * 1024 * 1024 * 1024 {
        let _ = write!(out, "{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0));
    } else {
        let _ = write!(out, "{:.2} TB", bytes as f64 / (1024.0 * 1024.0 * 1024.0 * 1024.0));
    }
}

/// Compact free-space text for the sidebar drives: "414 GB", "41.6 GB",
/// "1.8 TB". Values below 1 GB use the normal size text.
pub fn fmt_free(bytes: u64, out: &mut String) {
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    const TIB: f64 = GIB * 1024.0;
    let gb = bytes as f64 / GIB;
    if bytes as f64 >= TIB {
        let _ = write!(out, "{:.1} TB", bytes as f64 / TIB);
    } else if gb >= 100.0 {
        let _ = write!(out, "{:.0} GB", gb);
    } else if gb >= 1.0 {
        let _ = write!(out, "{:.1} GB", gb);
    } else {
        fmt_size(bytes, out);
    }
}

/// Type column text: "File folder", "PDF File", or "File".
pub fn fmt_type(is_dir: bool, ext: &str, out: &mut String) {
    out.clear();
    if is_dir {
        out.push_str("File folder");
    } else if ext.is_empty() {
        out.push_str("File");
    } else {
        for c in ext.chars() {
            out.extend(c.to_uppercase());
        }
        out.push_str(" File");
    }
}

/// FILETIME -> local "YYYY-MM-DD HH:MM". Empty text if Windows rejects the value.
pub fn fmt_filetime(ft_value: u64, out: &mut String) {
    out.clear();
    let ft = FILETIME {
        dwLowDateTime: ft_value as u32,
        dwHighDateTime: (ft_value >> 32) as u32,
    };
    let mut local = FILETIME::default();
    let mut st = SYSTEMTIME::default();
    let ok = unsafe {
        FileTimeToLocalFileTime(&ft, &mut local).is_ok()
            && FileTimeToSystemTime(&local, &mut st).is_ok()
    };
    if ok {
        let _ = write!(
            out,
            "{:04}-{:02}-{:02} {:02}:{:02}",
            st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thousands_and_sizes() {
        let mut s = String::new();
        fmt_thousands(0, &mut s);
        assert_eq!(s, "0");
        s.clear();
        fmt_thousands(999, &mut s);
        assert_eq!(s, "999");
        s.clear();
        fmt_thousands(1000, &mut s);
        assert_eq!(s, "1,000");
        s.clear();
        fmt_thousands(100_000, &mut s);
        assert_eq!(s, "100,000");
        s.clear();
        fmt_thousands(1_234_567, &mut s);
        assert_eq!(s, "1,234,567");

        let sz = |b: u64| {
            let mut t = String::new();
            fmt_size(b, &mut t);
            t
        };
        assert_eq!(sz(0), "0 B");
        assert_eq!(sz(1023), "1023 B");
        assert_eq!(sz(1024), "1.0 KB");
        assert_eq!(sz(1536), "1.5 KB");
        assert_eq!(sz(5 * 1024 * 1024), "5.0 MB");
        assert_eq!(sz(3 * 1024 * 1024 * 1024), "3.00 GB");
    }

    #[test]
    fn free_space_text() {
        let fr = |b: u64| {
            let mut t = String::new();
            fmt_free(b, &mut t);
            t
        };
        let gib = 1024u64 * 1024 * 1024;
        assert_eq!(fr(414 * gib + gib / 3), "414 GB");
        assert_eq!(fr(100 * gib), "100 GB");
        assert_eq!(fr(42 * gib), "42.0 GB");
        assert_eq!(fr(42 * gib + gib / 2), "42.5 GB");
        assert_eq!(fr(2 * 1024 * gib), "2.0 TB");
        assert_eq!(fr(512 * 1024 * 1024), "512.0 MB");
    }

    #[test]
    fn type_text() {
        let t = |dir: bool, ext: &str| {
            let mut s = String::new();
            fmt_type(dir, ext, &mut s);
            s
        };
        assert_eq!(t(true, "txt"), "File folder");
        assert_eq!(t(false, ""), "File");
        assert_eq!(t(false, "pdf"), "PDF File");
        assert_eq!(t(false, "JpG"), "JPG File");
    }
}
