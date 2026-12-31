//! Text extractors for the content index (Phase 3A).
//!
//! The extractors live in the library (and the helper binary), never in the
//! manager. Supported inputs: plain text and code files, HTML, DOCX, XLSX,
//! PPTX and the PDF text layer. Encrypted or image-only PDFs, binaries by
//! content sniff, empty files and files over the size limit are skipped with
//! `Ok(None)`.

use std::io::{Cursor, Read};
use std::path::Path;

/// Extensions that have an extractor (or are sniffed as plain text/HTML).
pub const EXTRACT_EXTS: &[&str] = &[
    "txt", "md", "markdown", "rst", "log", "csv", "tsv", "json", "xml", "yaml", "yml", "toml",
    "ini", "cfg", "conf", "rs", "c", "h", "cpp", "hpp", "cc", "py", "js", "ts", "jsx", "tsx",
    "java", "cs", "go", "rb", "php", "html", "htm", "css", "scss", "sql", "sh", "bat", "ps1",
    "tex", "docx", "xlsx", "pptx", "pdf",
];

/// True when `ext` (lowercase, no dot) has an extractor.
pub fn supported_ext(ext: &str) -> bool {
    EXTRACT_EXTS.contains(&ext)
}

/// File kind for a lowercase extension.
pub fn kind_for_ext(ext: &str) -> &'static str {
    match ext {
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "tif" | "tiff" | "avif" | "svg"
        | "ico" | "heic" => "image",
        "mp4" | "mkv" | "avi" | "mov" | "wmv" | "webm" | "m4v" | "mpg" | "mpeg" | "flv" => "video",
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" | "wma" | "opus" => "audio",
        "zip" | "7z" | "rar" | "tar" | "gz" | "bz2" | "xz" | "tgz" | "iso" | "cab" => "archive",
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "ods" | "odp"
        | "rtf" => "document",
        "txt" | "md" | "markdown" | "rst" | "log" | "csv" | "tsv" | "json" | "xml" | "yaml"
        | "yml" | "toml" | "ini" | "cfg" | "conf" | "tex" => "text",
        "rs" | "c" | "h" | "cpp" | "hpp" | "cc" | "py" | "js" | "ts" | "jsx" | "tsx"
        | "java" | "cs" | "go" | "rb" | "php" | "html" | "htm" | "css" | "scss" | "sql"
        | "sh" | "bat" | "ps1" | "vue" => "code",
        _ => "other",
    }
}

fn looks_binary(bytes: &[u8]) -> bool {
    let sample = &bytes[..bytes.len().min(8192)];
    if sample[..sample.len().min(1024)].contains(&0) {
        return true;
    }
    let mut control = 0usize;
    for &b in sample {
        if (b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)) || b == 0x7f {
            control += 1;
        }
    }
    !sample.is_empty() && (control * 10 > sample.len())
}

fn decode_text(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units).replace('\0', " ");
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units).replace('\0', " ");
    }
    let b = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        &bytes[3..]
    } else {
        bytes
    };
    match std::str::from_utf8(b) {
        Ok(s) => s.replace('\0', " "),
        Err(_) => String::from_utf8_lossy(b).replace('\0', " "),
    }
}

fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'&' {
            if let Some(semi) = s[i..].find(';') {
                if semi <= 12 {
                    let ent = &s[i + 1..i + semi];
                    let rep: Option<String> = match ent {
                        "amp" => Some("&".into()),
                        "lt" => Some("<".into()),
                        "gt" => Some(">".into()),
                        "quot" => Some("\"".into()),
                        "apos" => Some("'".into()),
                        "nbsp" => Some(" ".into()),
                        _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                            u32::from_str_radix(&ent[2..], 16)
                                .ok()
                                .and_then(char::from_u32)
                                .map(|c| c.to_string())
                        }
                        _ if ent.starts_with('#') => ent[1..]
                            .parse::<u32>()
                            .ok()
                            .and_then(char::from_u32)
                            .map(|c| c.to_string()),
                        _ => None,
                    };
                    if let Some(r) = rep {
                        out.push_str(&r);
                        i += semi + 1;
                        continue;
                    }
                }
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn collapse_ws(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut ws = false;
    for c in s.chars() {
        if c.is_whitespace() || c == '\0' {
            if !ws && !out.is_empty() {
                out.push(' ');
            }
            ws = true;
        } else {
            out.push(c);
            ws = false;
        }
    }
    while out.ends_with(' ') {
        out.pop();
    }
    out
}

fn starts_ci(hay: &[u8], at: usize, needle: &[u8]) -> bool {
    if at + needle.len() > hay.len() {
        return false;
    }
    hay[at..at + needle.len()]
        .iter()
        .zip(needle)
        .all(|(a, b)| a.to_ascii_lowercase() == b.to_ascii_lowercase())
}

/// Remove script/style blocks, strip tags to spaces and decode entities.
fn html_to_text(html: &str) -> String {
    let bytes = html.as_bytes();
    let mut kept: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            if starts_ci(bytes, i, b"<script") {
                if let Some(end) = find_ci(&bytes[i..], b"</script") {
                    i += end + 8;
                    while i < bytes.len() && bytes[i] != b'>' {
                        i += 1;
                    }
                    continue;
                }
            }
            if starts_ci(bytes, i, b"<style") {
                if let Some(end) = find_ci(&bytes[i..], b"</style") {
                    i += end + 7;
                    while i < bytes.len() && bytes[i] != b'>' {
                        i += 1;
                    }
                    continue;
                }
            }
            // comment or declaration
            if i + 1 < bytes.len() && (bytes[i + 1] == b'!' || bytes[i + 1] == b'?') {
                while i < bytes.len() && bytes[i] != b'>' {
                    i += 1;
                }
                i += 1;
                kept.push(b' ');
                continue;
            }
            let mut j = i + 1;
            while j < bytes.len() && bytes[j] != b'>' {
                j += 1;
            }
            i = (j + 1).min(bytes.len());
            kept.push(b' ');
            continue;
        }
        kept.push(bytes[i]);
        i += 1;
    }
    let text = String::from_utf8_lossy(&kept);
    collapse_ws(&decode_entities(&text))
}

fn find_ci(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    (0..=hay.len() - needle.len()).find(|&i| starts_ci(hay, i, needle))
}

/// Text nodes of an XML document: everything between `>` and `<`, with
/// entities decoded and whitespace collapsed.
fn xml_text(xml: &str) -> String {
    let mut out = String::with_capacity(xml.len() / 2);
    let mut in_tag = false;
    for c in xml.chars() {
        match c {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    collapse_ws(&decode_entities(&out))
}

fn zip_texts(bytes: &[u8], pick: impl Fn(&str) -> bool) -> Result<Option<String>, String> {
    let reader = Cursor::new(bytes);
    let mut archive = match zip::ZipArchive::new(reader) {
        Ok(a) => a,
        Err(e) => return Err(format!("bad zip: {e}")),
    };
    let mut parts: Vec<String> = Vec::new();
    for i in 0..archive.len() {
        let mut file = match archive.by_index(i) {
            Ok(f) => f,
            Err(_) => continue,
        };
        let name = file.name().to_string();
        if !pick(&name) {
            continue;
        }
        let mut raw: Vec<u8> = Vec::new();
        if file.by_ref().take(32 * 1024 * 1024).read_to_end(&mut raw).is_err() {
            continue;
        }
        let xml = String::from_utf8_lossy(&raw);
        let text = xml_text(&xml);
        if !text.is_empty() {
            parts.push(text);
        }
    }
    if parts.is_empty() {
        Ok(None)
    } else {
        Ok(Some(collapse_ws(&parts.join(" "))))
    }
}

fn extract_docx(bytes: &[u8]) -> Result<Option<String>, String> {
    zip_texts(bytes, |name| {
        name == "word/document.xml"
            || (name.starts_with("word/header") && name.ends_with(".xml"))
            || (name.starts_with("word/footer") && name.ends_with(".xml"))
            || (name.starts_with("word/footnotes") && name.ends_with(".xml"))
            || (name.starts_with("word/endnotes") && name.ends_with(".xml"))
    })
}

fn extract_xlsx(bytes: &[u8]) -> Result<Option<String>, String> {
    zip_texts(bytes, |name| {
        name.starts_with("xl/")
            && name.ends_with(".xml")
            && (name.contains("sharedStrings")
                || name.contains("worksheets/sheet")
                || name.contains("comments"))
    })
}

fn extract_pptx(bytes: &[u8]) -> Result<Option<String>, String> {
    zip_texts(bytes, |name| {
        (name.starts_with("ppt/slides/slide") || name.starts_with("ppt/notesSlides/notesSlide"))
            && name.ends_with(".xml")
    })
}

fn extract_pdf(bytes: &[u8]) -> Result<Option<String>, String> {
    let parsed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        pdf_extract::extract_text_from_mem(bytes)
    }));
    match parsed {
        Ok(Ok(text)) => {
            let text = collapse_ws(&text);
            if text.is_empty() {
                Ok(None)
            } else {
                Ok(Some(text))
            }
        }
        Ok(Err(e)) => {
            let msg = e.to_string();
            let lower = msg.to_ascii_lowercase();
            if lower.contains("encrypt") || lower.contains("password") {
                Ok(None)
            } else {
                Err(format!("pdf: {msg}"))
            }
        }
        Err(_) => Err("pdf: parser panicked".into()),
    }
}

/// Extract the searchable text of one file.
///
/// `Ok(Some(text))` for a supported text-like file, `Ok(None)` when the file
/// must be skipped (binary, over `max_bytes`, empty, unsupported or
/// encrypted/image-only PDF), `Err` for a read or extractor failure.
pub fn extract_text(path: &Path, max_bytes: u64) -> Result<Option<String>, String> {
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    if !meta.is_file() {
        return Ok(None);
    }
    if meta.len() > max_bytes {
        return Ok(None);
    }
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    if bytes.is_empty() {
        return Ok(None);
    }
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let text: Option<String> = match ext.as_str() {
        "html" | "htm" => {
            if looks_binary(&bytes) {
                return Ok(None);
            }
            Some(html_to_text(&decode_text(&bytes)))
        }
        "docx" => extract_docx(&bytes)?,
        "xlsx" => extract_xlsx(&bytes)?,
        "pptx" => extract_pptx(&bytes)?,
        "pdf" => extract_pdf(&bytes)?,
        _ if supported_ext(&ext) => {
            if looks_binary(&bytes) {
                return Ok(None);
            }
            Some(decode_text(&bytes))
        }
        _ => {
            if looks_binary(&bytes) {
                return Ok(None);
            }
            Some(decode_text(&bytes))
        }
    };
    match text {
        Some(t) => {
            let trimmed = t.trim();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                Ok(Some(trimmed.to_string()))
            }
        }
        None => Ok(None),
    }
}
