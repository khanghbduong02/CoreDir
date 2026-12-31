//! CoreDir content search (Phase 3A): text extractors and a tantivy index.
//!
//! Extractors: plain text, Markdown, code files, HTML, DOCX/XLSX/PPTX (zip
//! XML text) and PDF text layer (`pdf-extract`; encrypted or image-only PDFs
//! and unreadable PDFs are skipped). Files over `max_file_bytes` (default
//! 50 MB) are skipped; unknown files are skipped when they look binary
//! (a NUL byte or many control bytes in the first 8 KiB).
//!
//! Query syntax: words (all must match), `"exact phrase"`, `from:` (folder
//! words), `before:YYYY-MM-DD` (exclusive), `after:YYYY-MM-DD` (inclusive),
//! `size:>10mb` (`> >= < <= =`, units b/kb/mb/gb/tb), `type:`/`kind:` (image,
//! video, audio, document, archive, text, code, other; any other value is an
//! extension), `ext:` (extension). Unknown `key:value` stays a normal word.
//! Bad filter values are errors. Results are ranked by tantivy (BM25).

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::Read;
use std::ops::Bound;
use std::path::{Path, PathBuf};
use std::time::Instant;
use tantivy::collector::{Count, TopDocs};
use tantivy::query::{AllQuery, BooleanQuery, Occur, Query, RangeQuery, RegexQuery, TermQuery};
use tantivy::schema::{Field, IndexRecordOption, Schema, TextFieldIndexing, TextOptions, FAST};
use tantivy::{doc, DocAddress, Index, IndexReader, IndexWriter, ReloadPolicy, Searcher, Term};

/// Default limit for files that are read for text (50 MB).
pub const DEFAULT_MAX_FILE_BYTES: u64 = 50 * 1024 * 1024;
/// Default skipped folder names for the content index.
pub const DEFAULT_CONTENT_SKIP_DIRS: &[&str] = &[
    "node_modules",
    ".git",
    "target",
    "build",
    "dist",
    "__pycache__",
    ".venv",
    "venv",
    ".cache",
    "$RECYCLE.BIN",
    "System Volume Information",
    "AppData",
    "Windows",
];

#[derive(Clone, Debug)]
pub struct IndexOptions {
    /// Files larger than this are skipped.
    pub max_file_bytes: u64,
    /// Folder names skipped at any depth (case-insensitive).
    pub skip_dirs: Vec<String>,
}

impl Default for IndexOptions {
    fn default() -> Self {
        Self {
            max_file_bytes: DEFAULT_MAX_FILE_BYTES,
            skip_dirs: DEFAULT_CONTENT_SKIP_DIRS.iter().map(|s| s.to_string()).collect(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct IndexStats {
    pub docs: usize,
    pub text_bytes: u64,
    pub index_bytes: u64,
    pub skipped: usize,
    pub errors: usize,
    pub ms: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SearchHit {
    pub path: String,
    pub name: String,
    pub size: u64,
    pub mtime: u64,
    pub score: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SearchReply {
    pub hits: Vec<SearchHit>,
    pub total: usize,
    pub ms: f64,
}

// ---------------------------------------------------------------------------
// Schema

struct Fields {
    path: Field,
    dpath: Field,
    fname: Field,
    ext: Field,
    kind: Field,
    size: Field,
    mtime: Field,
    dir: Field,
    body: Field,
}

fn raw_no_norms() -> TextOptions {
    TextOptions::default().set_indexing_options(
        TextFieldIndexing::default()
            .set_tokenizer("raw")
            .set_index_option(IndexRecordOption::Basic)
            .set_fieldnorms(false),
    )
}

fn words_no_norms() -> TextOptions {
    TextOptions::default().set_indexing_options(
        TextFieldIndexing::default()
            .set_tokenizer("default")
            .set_index_option(IndexRecordOption::WithFreqs)
            .set_fieldnorms(false),
    )
}

/// Schema for the on-disk cap (index <= 8 % of the indexed text, D-100):
/// no stored document, no positions and no field norms. The hit metadata
/// lives in fast fields (folder path and file name dictionaries, size,
/// mtime); the full path is rebuilt from the folder and the name. A phrase
/// query finds documents that contain every phrase word in the inverted
/// index and then checks the word order against the file text, so no
/// position data is needed on disk.
fn build_schema() -> (Schema, Fields) {
    let mut b = Schema::builder();
    let path = b.add_text_field("path", raw_no_norms());
    let dpath = b.add_text_field("dpath", TextOptions::default().set_fast("raw"));
    let fname = b.add_text_field("fname", TextOptions::default().set_fast("raw"));
    let ext = b.add_text_field("ext", raw_no_norms());
    let kind = b.add_text_field("kind", raw_no_norms());
    let size = b.add_u64_field("size", FAST);
    let mtime = b.add_u64_field("mtime", FAST);
    let dir = b.add_text_field("dir", words_no_norms());
    let body = b.add_text_field("body", words_no_norms());
    (
        b.build(),
        Fields {
            path,
            dpath,
            fname,
            ext,
            kind,
            size,
            mtime,
            dir,
            body,
        },
    )
}

// ---------------------------------------------------------------------------
// Text extractors

fn decode_text(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let units: Vec<u16> = rest.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        return String::from_utf16_lossy(&units);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let units: Vec<u16> = rest.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        return String::from_utf16_lossy(&units);
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => {
            const CP1252: [char; 32] = [
                '\u{20AC}', '\u{81}', '\u{201A}', '\u{192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
                '\u{2C6}', '\u{2030}', '\u{160}', '\u{2039}', '\u{152}', '\u{8D}', '\u{17D}', '\u{8F}',
                '\u{90}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
                '\u{2DC}', '\u{2122}', '\u{161}', '\u{203A}', '\u{153}', '\u{9D}', '\u{17E}', '\u{178}',
            ];
            bytes
                .iter()
                .map(|&b| {
                    if (0x80..0xA0).contains(&b) {
                        CP1252[(b - 0x80) as usize]
                    } else {
                        b as char
                    }
                })
                .collect()
        }
    }
}

fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '&' {
            let mut j = i + 1;
            let mut ent = String::new();
            while j < chars.len() && chars[j] != ';' && ent.len() < 10 && chars[j] != '&' && !chars[j].is_whitespace() {
                ent.push(chars[j]);
                j += 1;
            }
            if j < chars.len() && chars[j] == ';' {
                let rep: Option<char> = match ent.as_str() {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    "nbsp" => Some(' '),
                    _ => {
                        if let Some(hex) = ent.strip_prefix("#x").or_else(|| ent.strip_prefix("#X")) {
                            u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
                        } else if let Some(dec) = ent.strip_prefix('#') {
                            dec.parse::<u32>().ok().and_then(char::from_u32)
                        } else {
                            None
                        }
                    }
                };
                if let Some(c) = rep {
                    out.push(c);
                    i = j + 1;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn strip_xml(xml: &str) -> String {
    let mut out = String::with_capacity(xml.len() / 2);
    let mut in_tag = false;
    for ch in xml.chars() {
        match ch {
            '<' => {
                in_tag = true;
                if !out.ends_with(' ') && !out.ends_with('\n') {
                    out.push(' ');
                }
            }
            '>' => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    decode_entities(&out)
}

fn strip_html(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len() / 2);
    let mut i = 0usize;
    while i < html.len() {
        let rest = &lower[i..];
        let tag = if rest.starts_with("<script") {
            Some("</script")
        } else if rest.starts_with("<style") {
            Some("</style")
        } else {
            None
        };
        if let Some(tag) = tag {
            if let Some(pos) = lower[i..].find(tag) {
                let after = i + pos;
                match lower[after..].find('>') {
                    Some(g) => i = after + g + 1,
                    None => i = html.len(),
                }
                out.push(' ');
                continue;
            } else {
                break;
            }
        }
        let ch = html[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    strip_xml(&out)
}

fn ext_lower(path: &Path) -> String {
    path.extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

fn is_plain_text_ext(ext: &str) -> bool {
    matches!(
        ext,
        "txt" | "text" | "md" | "markdown" | "rst" | "log" | "csv" | "tsv" | "json" | "xml"
            | "yaml" | "yml" | "toml" | "ini" | "cfg" | "conf" | "properties" | "rs" | "c" | "h"
            | "cpp" | "hpp" | "cc" | "cxx" | "hh" | "py" | "js" | "mjs" | "cjs" | "ts" | "tsx"
            | "jsx" | "java" | "kt" | "kts" | "cs" | "go" | "rb" | "php" | "swift" | "m" | "mm"
            | "lua" | "pl" | "r" | "sql" | "sh" | "bash" | "zsh" | "bat" | "cmd" | "ps1"
            | "tex" | "css" | "scss" | "less" | "vue" | "svelte" | "gradle" | "cmake" | "diff"
            | "patch" | "jsonl"
    )
}

fn is_html_ext(ext: &str) -> bool {
    matches!(ext, "html" | "htm" | "xhtml")
}

fn is_zip_doc_ext(ext: &str) -> bool {
    matches!(ext, "docx" | "xlsx" | "pptx")
}

/// Read selected XML members of an Office zip file and return their text.
fn extract_zip_xml(path: &Path, members: &dyn Fn(&str) -> bool) -> Result<Option<String>, String> {
    let file = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let mut ar = zip::ZipArchive::new(file).map_err(|e| format!("zip {}: {e}", path.display()))?;
    let mut names: Vec<String> = ar.file_names().map(|s| s.to_string()).collect();
    names.sort();
    let mut text = String::new();
    for name in names {
        let lower = name.to_ascii_lowercase();
        if !members(&lower) {
            continue;
        }
        let Ok(mut f) = ar.by_name(&name) else { continue };
        let mut bytes = Vec::new();
        if f.read_to_end(&mut bytes).is_err() {
            continue;
        }
        let s = decode_text(&bytes);
        let stripped = strip_xml(&s);
        if !stripped.trim().is_empty() {
            text.push_str(&stripped);
            text.push('\n');
            if text.len() > 32 * 1024 * 1024 {
                break;
            }
        }
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        Ok(None)
    } else {
        Ok(Some(trimmed.to_string()))
    }
}

fn has_utf16_bom(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF])
}

fn sniff_binary(bytes: &[u8]) -> bool {
    if bytes.iter().take(8192).any(|&b| b == 0) {
        return true;
    }
    let n = bytes.len().min(8192);
    if n == 0 {
        return true;
    }
    let ctrl = bytes[..n]
        .iter()
        .filter(|&&b| (b < 0x09) || (0x0E..0x20).contains(&b))
        .count();
    ctrl * 10 > n
}

/// Extract text from one file. `Ok(None)` means the file is skipped (binary,
/// too big, unsupported or unreadable); `Err` is an extractor failure.
pub fn extract_text(path: &Path, max_bytes: u64) -> Result<Option<String>, String> {
    let md = match fs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    if !md.is_file() || md.len() > max_bytes {
        return Ok(None);
    }
    let ext = ext_lower(path);
    let text: Option<String> = match ext.as_str() {
        "pdf" => {
            let p = path.to_path_buf();
            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| pdf_extract::extract_text(&p)));
            match res {
                Ok(Ok(t)) => Some(t),
                _ => None,
            }
        }
        e if is_zip_doc_ext(e) => {
            let kind = e.to_string();
            extract_zip_xml(path, &|name| match kind.as_str() {
                "docx" => {
                    name == "word/document.xml"
                        || ((name.starts_with("word/header") || name.starts_with("word/footer"))
                            && name.ends_with(".xml"))
                }
                "xlsx" => {
                    name == "xl/sharedstrings.xml"
                        || (name.starts_with("xl/worksheets/sheet") && name.ends_with(".xml"))
                }
                "pptx" => name.starts_with("ppt/slides/slide") && name.ends_with(".xml"),
                _ => false,
            })?
        }
        e if is_html_ext(e) => {
            let bytes = match fs::read(path) {
                Ok(b) => b,
                Err(e) => return Err(format!("{}: {e}", path.display())),
            };
            if sniff_binary(&bytes) && !has_utf16_bom(&bytes) {
                None
            } else {
                Some(strip_html(&decode_text(&bytes)))
            }
        }
        e if is_plain_text_ext(e) => {
            let bytes = match fs::read(path) {
                Ok(b) => b,
                Err(e) => return Err(format!("{}: {e}", path.display())),
            };
            if sniff_binary(&bytes) && !has_utf16_bom(&bytes) {
                None
            } else {
                Some(decode_text(&bytes))
            }
        }
        _ => {
            // Unknown extension: index it only when it looks like text.
            let mut buf = vec![0u8; 8192];
            let n = match File::open(path).and_then(|mut f| f.read(&mut buf)) {
                Ok(n) => n,
                Err(e) => return Err(format!("{}: {e}", path.display())),
            };
            if sniff_binary(&buf[..n]) {
                None
            } else {
                let bytes = match fs::read(path) {
                    Ok(b) => b,
                    Err(e) => return Err(format!("{}: {e}", path.display())),
                };
                Some(decode_text(&bytes))
            }
        }
    };
    match text {
        Some(t) if !t.trim().is_empty() => Ok(Some(t)),
        _ => Ok(None),
    }
}

fn kind_of(ext: &str) -> &'static str {
    match ext {
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "avif" | "tif" | "tiff" | "svg" | "ico"
        | "heic" | "heif" => "image",
        "mp4" | "mkv" | "avi" | "mov" | "wmv" | "webm" | "m4v" | "mpg" | "mpeg" | "flv" => "video",
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" | "wma" | "opus" => "audio",
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "ods" | "odp" | "rtf" => "document",
        "zip" | "7z" | "rar" | "tar" | "gz" | "bz2" | "xz" | "tgz" | "iso" | "cab" => "archive",
        "txt" | "text" | "md" | "markdown" | "rst" | "log" | "csv" | "tsv" | "json" | "jsonl"
        | "xml" | "yaml" | "yml" | "toml" | "ini" | "cfg" | "conf" | "properties" => "text",
        e if is_plain_text_ext(e) => "code",
        e if is_html_ext(e) => "code",
        _ => "other",
    }
}

fn kind_name(s: &str) -> bool {
    matches!(
        s,
        "image" | "video" | "audio" | "document" | "archive" | "text" | "code" | "other"
    )
}

// ---------------------------------------------------------------------------
// Paths and folders list

fn normalize_path(p: &Path) -> PathBuf {
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(p)
    };
    let canon = fs::canonicalize(&abs).unwrap_or(abs);
    let s = canon.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        canon
    }
}

fn path_string(p: &Path) -> String {
    normalize_path(p).to_string_lossy().into_owned()
}

fn mtime_secs(md: &fs::Metadata) -> u64 {
    md.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Chosen folders stored with the index (`<index_dir>\folders.txt`).
pub fn folders_file(index_dir: &Path) -> Vec<PathBuf> {
    let Ok(text) = fs::read_to_string(index_dir.join("folders.txt")) else {
        return Vec::new();
    };
    text.lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .map(PathBuf::from)
        .collect()
}

pub fn save_folders(index_dir: &Path, folders: &[PathBuf]) -> Result<(), String> {
    fs::create_dir_all(index_dir).map_err(|e| format!("create {}: {e}", index_dir.display()))?;
    let mut text = String::new();
    for f in folders {
        text.push_str(&path_string(f));
        text.push('\n');
    }
    let p = index_dir.join("folders.txt");
    let tmp = index_dir.join("folders.txt.part");
    fs::write(&tmp, text.as_bytes()).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    fs::rename(&tmp, &p).map_err(|e| format!("rename {}: {e}", p.display()))
}

fn dir_size(dir: &Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = fs::read_dir(&d) else { continue };
        for ent in rd.flatten() {
            let Ok(ft) = ent.file_type() else { continue };
            if ft.is_dir() {
                stack.push(ent.path());
            } else if ft.is_file() {
                if let Ok(md) = ent.metadata() {
                    total += md.len();
                }
            }
        }
    }
    total
}

fn read_build_stats(index_dir: &Path) -> (u64, usize, usize) {
    let Ok(text) = fs::read_to_string(index_dir.join("stats.txt")) else {
        return (0, 0, 0);
    };
    let mut text_bytes = 0u64;
    let mut skipped = 0usize;
    let mut errors = 0usize;
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        match k.trim() {
            "text_bytes" => text_bytes = v.trim().parse().unwrap_or(0),
            "skipped" => skipped = v.trim().parse().unwrap_or(0),
            "errors" => errors = v.trim().parse().unwrap_or(0),
            _ => {}
        }
    }
    (text_bytes, skipped, errors)
}

// ---------------------------------------------------------------------------
// Indexing

fn add_doc(
    writer: &IndexWriter,
    f: &Fields,
    path: &str,
    name: &str,
    ext: &str,
    size: u64,
    mtime: u64,
    dir: &str,
    text: String,
) -> Result<(), String> {
    let doc = doc!(
        f.path => path.to_string(),
        f.dpath => dir.to_string(),
        f.fname => name.to_string(),
        f.ext => ext.to_string(),
        f.kind => kind_of(ext).to_string(),
        f.size => size,
        f.mtime => mtime,
        f.dir => dir.to_string(),
        f.body => text
    );
    writer.add_document(doc).map(|_| ()).map_err(|e| format!("add document: {e}"))
}

struct WalkFile {
    path: PathBuf,
}

fn walk_files(root: &Path, skip: &[String], out: &mut Vec<WalkFile>, errors: &mut usize, depth: usize) {
    if depth > 64 {
        return;
    }
    let rd = match fs::read_dir(root) {
        Ok(r) => r,
        Err(_) => {
            *errors += 1;
            return;
        }
    };
    for ent in rd.flatten() {
        let name = ent.file_name();
        let name_s = name.to_string_lossy();
        let Ok(ft) = ent.file_type() else { continue };
        if ft.is_dir() {
            if skip.iter().any(|s| s.eq_ignore_ascii_case(&name_s)) {
                continue;
            }
            walk_files(&ent.path(), skip, out, errors, depth + 1);
        } else if ft.is_file() {
            out.push(WalkFile { path: ent.path() });
        }
    }
}

/// Build a new content index from `folders` (chosen folders) into
/// `index_dir`. The old index is replaced only after the new one is written.
/// The chosen folder list is stored in `<index_dir>\folders.txt`.
pub fn index_folders(index_dir: &Path, folders: &[PathBuf], opts: &IndexOptions) -> Result<IndexStats, String> {
    let started = Instant::now();
    if folders.is_empty() {
        return Err("no folders to index".into());
    }
    let mut roots: Vec<PathBuf> = Vec::new();
    for f in folders {
        let n = normalize_path(f);
        if !n.is_dir() {
            return Err(format!("folder not found: {}", n.display()));
        }
        if !roots.iter().any(|r| r == &n) {
            roots.push(n);
        }
    }
    let parent = index_dir
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    fs::create_dir_all(&parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
    let base = index_dir
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "content-index".into());
    let new_dir = parent.join(format!(".{base}.new-{}", std::process::id()));
    let old_dir = parent.join(format!(".{base}.old-{}", std::process::id()));
    let _ = fs::remove_dir_all(&new_dir);
    fs::create_dir_all(&new_dir).map_err(|e| format!("create {}: {e}", new_dir.display()))?;
    let (schema, f) = build_schema();
    let index = Index::create_in_dir(&new_dir, schema).map_err(|e| format!("create index: {e}"))?;
    let mut writer: IndexWriter = index
        .writer_with_num_threads(1, 32_000_000)
        .map_err(|e| format!("index writer: {e}"))?;
    let mut stats = IndexStats::default();
    let mut files: Vec<WalkFile> = Vec::new();
    for root in &roots {
        walk_files(root, &opts.skip_dirs, &mut files, &mut stats.errors, 0);
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    for wf in files {
        let path = &wf.path;
        let md = match fs::metadata(path) {
            Ok(m) if m.is_file() => m,
            _ => continue,
        };
        if md.len() > opts.max_file_bytes {
            stats.skipped += 1;
            continue;
        }
        let text = match extract_text(path, opts.max_file_bytes) {
            Ok(Some(t)) => t,
            Ok(None) => {
                stats.skipped += 1;
                continue;
            }
            Err(_) => {
                stats.errors += 1;
                continue;
            }
        };
        let ext = ext_lower(path);
        let name = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let norm = normalize_path(path);
        let dir = norm.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
        let text_len = text.len() as u64;
        match add_doc(&writer, &f, &norm.to_string_lossy(), &name, &ext, md.len(), mtime_secs(&md), &dir, text) {
            Ok(()) => {
                stats.docs += 1;
                stats.text_bytes += text_len;
            }
            Err(_) => stats.errors += 1,
        }
    }
    writer.commit().map_err(|e| format!("commit: {e}"))?;
    writer.wait_merging_threads().map_err(|e| format!("merge: {e}"))?;
    drop(index);
    let build_stats = format!(
        "text_bytes={}\nskipped={}\nerrors={}\n",
        stats.text_bytes, stats.skipped, stats.errors
    );
    fs::write(new_dir.join("stats.txt"), build_stats.as_bytes())
        .map_err(|e| format!("stats: {e}"))?;
    // Swap the new index in.
    let _ = fs::remove_dir_all(&old_dir);
    if index_dir.exists() {
        fs::rename(index_dir, &old_dir).map_err(|e| {
            let _ = fs::remove_dir_all(&new_dir);
            format!("replace index: {e}")
        })?;
    }
    if let Err(e) = fs::rename(&new_dir, index_dir) {
        let _ = fs::rename(&old_dir, index_dir);
        let _ = fs::remove_dir_all(&new_dir);
        return Err(format!("replace index: {e}"));
    }
    let _ = fs::remove_dir_all(&old_dir);
    save_folders(index_dir, &roots)?;
    stats.index_bytes = dir_size(index_dir);
    stats.ms = started.elapsed().as_secs_f64() * 1000.0;
    Ok(stats)
}

/// Add new files or re-index changed files in an existing index. A file that
/// no longer exists (or is skipped now) loses its old document.
pub fn add_or_update_files(index_dir: &Path, paths: &[PathBuf], opts: &IndexOptions) -> Result<usize, String> {
    if !index_dir.join("meta.json").is_file() {
        return Err(format!("no content index in {}", index_dir.display()));
    }
    let index = Index::open_in_dir(index_dir).map_err(|e| format!("open index: {e}"))?;
    let (_, f) = build_schema();
    let mut writer: IndexWriter = index
        .writer_with_num_threads(1, 32_000_000)
        .map_err(|e| format!("index writer: {e}"))?;
    let mut updated = 0usize;
    for p in paths {
        let norm = normalize_path(p);
        let norm_s = norm.to_string_lossy().into_owned();
        let roots = folders_file(index_dir);
        let norm_l = norm_s.replace('/', "\\").to_ascii_lowercase();
        let rel: Option<Vec<String>> = roots.iter().find_map(|r| {
            let rl = normalize_path(r).to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_ascii_lowercase();
            norm_l
                .strip_prefix(&format!("{rl}\\"))
                .map(|rest| rest.split('\\').map(|s| s.to_string()).collect())
        });
        if let Some(comps) = rel {
            if comps.len() > 1
                && comps[..comps.len() - 1]
                    .iter()
                    .any(|c| opts.skip_dirs.iter().any(|d| d.eq_ignore_ascii_case(c)))
            {
                continue;
            }
        }
        let md = match fs::metadata(&norm) {
            Ok(m) if m.is_file() && m.len() <= opts.max_file_bytes => m,
            _ => {
                writer.delete_term(Term::from_field_text(f.path, &norm_s));
                updated += 1;
                continue;
            }
        };
        let text = match extract_text(&norm, opts.max_file_bytes) {
            Ok(Some(t)) => t,
            _ => {
                writer.delete_term(Term::from_field_text(f.path, &norm_s));
                updated += 1;
                continue;
            }
        };
        let ext = ext_lower(&norm);
        let name = norm.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let dir = norm.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
        // Remove the old document first so a changed file never shows old words.
        writer.delete_term(Term::from_field_text(f.path, &norm_s));
        add_doc(&writer, &f, &norm_s, &name, &ext, md.len(), mtime_secs(&md), &dir, text)?;
        updated += 1;
    }
    writer.commit().map_err(|e| format!("commit: {e}"))?;
    writer.wait_merging_threads().map_err(|e| format!("merge: {e}"))?;
    Ok(updated)
}

/// Document count, disk use and the last build's text/skip counts.
pub fn index_stats(index_dir: &Path) -> Result<IndexStats, String> {
    let mut stats = IndexStats::default();
    if !index_dir.join("meta.json").is_file() {
        return Ok(stats);
    }
    let index = Index::open_in_dir(index_dir).map_err(|e| format!("open index: {e}"))?;
    let reader: IndexReader = index
        .reader_builder()
        .reload_policy(ReloadPolicy::Manual)
        .try_into()
        .map_err(|e| format!("reader: {e}"))?;
    stats.docs = reader.searcher().num_docs() as usize;
    stats.index_bytes = dir_size(index_dir);
    let (text_bytes, skipped, errors) = read_build_stats(index_dir);
    stats.text_bytes = text_bytes;
    stats.skipped = skipped;
    stats.errors = errors;
    Ok(stats)
}

/// Remove the content index and the chosen folder list.
pub fn clear_index(index_dir: &Path) -> Result<(), String> {
    match fs::remove_dir_all(index_dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("clear {}: {e}", index_dir.display())),
    }
}

// ---------------------------------------------------------------------------
// Query parsing

fn tokenize_words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in s.chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                cur.push(lc);
            }
        } else if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn date_to_unix(s: &str) -> Option<u64> {
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() != 3 || parts[0].len() != 4 || parts[1].is_empty() || parts[2].is_empty() {
        return None;
    }
    let y: i64 = parts[0].parse().ok()?;
    let m: u32 = parts[1].parse().ok()?;
    let d: u32 = parts[2].parse().ok()?;
    if !(1970..=9999).contains(&y) || !(1..=12).contains(&m) || d < 1 {
        return None;
    }
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let dim = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            if leap {
                29
            } else {
                28
            }
        }
    };
    if d > dim {
        return None;
    }
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = if y2 >= 0 { y2 } else { y2 - 399 } / 400;
    let yoe = y2 - era * 400;
    let doy = (153 * (if m > 2 { m as i64 - 3 } else { m as i64 + 9 }) + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    if days < 0 {
        return None;
    }
    Some(days as u64 * 86_400)
}

fn parse_size(v: &str) -> Option<(u8, u64)> {
    // Returns (operator code, bytes): 0 >, 1 >=, 2 <, 3 <=, 4 =.
    let v = v.trim().to_ascii_lowercase();
    let (op, rest) = if let Some(r) = v.strip_prefix(">=") {
        (1u8, r)
    } else if let Some(r) = v.strip_prefix("<=") {
        (3u8, r)
    } else if let Some(r) = v.strip_prefix('>') {
        (0u8, r)
    } else if let Some(r) = v.strip_prefix('<') {
        (2u8, r)
    } else if let Some(r) = v.strip_prefix('=') {
        (4u8, r)
    } else {
        return None;
    };
    let rest = rest.trim();
    let split = rest
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(rest.len());
    let (num_s, unit) = rest.split_at(split);
    if num_s.is_empty() {
        return None;
    }
    let n: f64 = num_s.parse().ok()?;
    if !n.is_finite() || n < 0.0 {
        return None;
    }
    let mult: f64 = match unit.trim() {
        "" | "b" => 1.0,
        "kb" | "k" => 1024.0,
        "mb" | "m" => 1024.0 * 1024.0,
        "gb" | "g" => 1024.0 * 1024.0 * 1024.0,
        "tb" | "t" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    let bytes = n * mult;
    if !bytes.is_finite() || bytes > u64::MAX as f64 {
        return None;
    }
    Some((op, bytes.floor() as u64))
}

fn term(field: Field, text: &str) -> TermQuery {
    TermQuery::new(Term::from_field_text(field, text), IndexRecordOption::Basic)
}

fn u64_range(field: Field, lower: Bound<u64>, upper: Bound<u64>) -> RangeQuery {
    let l = match lower {
        Bound::Included(v) => Bound::Included(Term::from_field_u64(field, v)),
        Bound::Excluded(v) => Bound::Excluded(Term::from_field_u64(field, v)),
        Bound::Unbounded => Bound::Unbounded,
    };
    let u = match upper {
        Bound::Included(v) => Bound::Included(Term::from_field_u64(field, v)),
        Bound::Excluded(v) => Bound::Excluded(Term::from_field_u64(field, v)),
        Bound::Unbounded => Bound::Unbounded,
    };
    RangeQuery::new(l, u)
}

fn regex_escape(t: &str) -> String {
    let mut out = String::with_capacity(t.len() + 4);
    for ch in t.chars() {
        if matches!(ch, '.' | '+' | '*' | '?' | '(' | ')' | '|' | '[' | ']' | '{' | '}' | '^' | '$' | '\\') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// Build the tantivy query and the list of phrase token sequences that must
/// be verified against the file text (the index stores no positions).
fn build_query(q: &str, f: &Fields) -> Result<(Box<dyn Query>, Vec<Vec<String>>), String> {
    let chars: Vec<char> = q.chars().collect();
    let mut i = 0usize;
    let mut text_clauses: Vec<Box<dyn Query>> = Vec::new();
    let mut filters: Vec<Box<dyn Query>> = Vec::new();
    let mut phrases: Vec<Vec<String>> = Vec::new();
    let mut saw_any = false;
    while i < chars.len() {
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= chars.len() {
            break;
        }
        if chars[i] == '"' {
            i += 1;
            let mut s = String::new();
            while i < chars.len() && chars[i] != '"' {
                s.push(chars[i]);
                i += 1;
            }
            if i < chars.len() {
                i += 1;
            }
            let toks = tokenize_words(&s);
            if toks.is_empty() {
                return Err("empty phrase".into());
            }
            saw_any = true;
            if toks.len() == 1 {
                text_clauses.push(Box::new(term(f.body, &toks[0])));
            } else {
                // No positions on disk: require every phrase word here and
                // check the word order against the file text for each hit.
                for t in &toks {
                    text_clauses.push(Box::new(term(f.body, t)));
                }
                phrases.push(toks);
            }
            continue;
        }
        // A plain token, up to whitespace or a quote.
        let start = i;
        while i < chars.len() && !chars[i].is_whitespace() && chars[i] != '"' {
            i += 1;
        }
        let word: String = chars[start..i].iter().collect();
        if let Some((key, val0)) = word.split_once(':') {
            let key_l = key.to_ascii_lowercase();
            if matches!(key_l.as_str(), "from" | "before" | "after" | "size" | "type" | "kind" | "ext") {
                let mut val = val0.to_string();
                if val.is_empty() && i < chars.len() && chars[i] == '"' {
                    i += 1;
                    while i < chars.len() && chars[i] != '"' {
                        val.push(chars[i]);
                        i += 1;
                    }
                    if i < chars.len() {
                        i += 1;
                    }
                }
                let val = val.trim().to_string();
                saw_any = true;
                match key_l.as_str() {
                    "from" => {
                        let toks = tokenize_words(&val);
                        if toks.is_empty() {
                            return Err("from: needs a folder name".into());
                        }
                        // Folder-name substring match (like the name index
                        // `from:`): each token matches any folder word that
                        // contains it, so `from:d03` finds folder `d003`.
                        let mut subs: Vec<(Occur, Box<dyn Query>)> = Vec::with_capacity(toks.len());
                        for t in &toks {
                            let pat = format!(".*{}.*", regex_escape(t));
                            let rq = RegexQuery::from_pattern(&pat, f.dir)
                                .map_err(|e| format!("bad from filter: {e}"))?;
                            subs.push((Occur::Must, Box::new(rq)));
                        }
                        filters.push(Box::new(BooleanQuery::new(subs)));
                    }
                    "before" => {
                        let t = date_to_unix(&val).ok_or_else(|| format!("bad date filter: {val} (use YYYY-MM-DD)"))?;
                        filters.push(Box::new(u64_range(f.mtime, Bound::Unbounded, Bound::Excluded(t))));
                    }
                    "after" => {
                        let t = date_to_unix(&val).ok_or_else(|| format!("bad date filter: {val} (use YYYY-MM-DD)"))?;
                        filters.push(Box::new(u64_range(f.mtime, Bound::Included(t), Bound::Unbounded)));
                    }
                    "size" => {
                        let (op, bytes) = parse_size(&val).ok_or_else(|| format!("bad size filter: {val}"))?;
                        let rq = match op {
                            0 => u64_range(f.size, Bound::Excluded(bytes), Bound::Unbounded),
                            1 => u64_range(f.size, Bound::Included(bytes), Bound::Unbounded),
                            2 => u64_range(f.size, Bound::Unbounded, Bound::Excluded(bytes)),
                            3 => u64_range(f.size, Bound::Unbounded, Bound::Included(bytes)),
                            _ => u64_range(f.size, Bound::Included(bytes), Bound::Included(bytes)),
                        };
                        filters.push(Box::new(rq));
                    }
                    "type" | "kind" => {
                        let v = val.trim_start_matches('.').to_ascii_lowercase();
                        if v.is_empty() {
                            return Err("type: needs a value".into());
                        }
                        if kind_name(&v) && key_l == "type" || kind_name(&v) && key_l == "kind" {
                            filters.push(Box::new(term(f.kind, &v)));
                        } else if key_l == "kind" {
                            filters.push(Box::new(term(f.kind, &v)));
                        } else {
                            filters.push(Box::new(term(f.ext, &v)));
                        }
                    }
                    "ext" => {
                        let v = val.trim_start_matches('.').to_ascii_lowercase();
                        if v.is_empty() {
                            return Err("ext: needs a value".into());
                        }
                        filters.push(Box::new(term(f.ext, &v)));
                    }
                    _ => {}
                }
                continue;
            }
        }
        let toks = tokenize_words(&word);
        if toks.is_empty() {
            continue;
        }
        saw_any = true;
        for t in toks {
            text_clauses.push(Box::new(term(f.body, &t)));
        }
    }
    if !saw_any {
        return Err("empty query".into());
    }
    let mut clauses: Vec<(Occur, Box<dyn Query>)> = Vec::new();
    if text_clauses.is_empty() {
        clauses.push((Occur::Must, Box::new(AllQuery)));
    } else {
        for c in text_clauses {
            clauses.push((Occur::Must, c));
        }
    }
    for fl in filters {
        clauses.push((Occur::Must, fl));
    }
    Ok((Box::new(BooleanQuery::new(clauses)), phrases))
}

/// True when `phrase` appears as consecutive words in `words`.
fn contains_phrase(words: &[String], phrase: &[String]) -> bool {
    if phrase.is_empty() || words.len() < phrase.len() {
        return false;
    }
    words.windows(phrase.len()).any(|w| w == phrase)
}

/// Read the hit metadata from the segment fast fields (no stored document).
fn hit_for(searcher: &Searcher, addr: DocAddress, score: f32) -> Option<SearchHit> {
    let segment = searcher.segment_reader(addr.segment_ord);
    let ff = segment.fast_fields();
    let dir_col = ff.str("dpath").ok().flatten()?;
    let name_col = ff.str("fname").ok().flatten()?;
    let size_col = ff.u64("size").ok()?;
    let mtime_col = ff.u64("mtime").ok()?;
    let d_ord = dir_col.ords().first(addr.doc_id)?;
    let n_ord = name_col.ords().first(addr.doc_id)?;
    let mut dir = String::new();
    let mut name = String::new();
    if !dir_col.ord_to_str(d_ord, &mut dir).ok()? || !name_col.ord_to_str(n_ord, &mut name).ok()? {
        return None;
    }
    let path = if dir.ends_with('\\') {
        format!("{dir}{name}")
    } else {
        format!("{dir}\\{name}")
    };
    Some(SearchHit {
        path,
        name,
        size: size_col.first(addr.doc_id).unwrap_or(0),
        mtime: mtime_col.first(addr.doc_id).unwrap_or(0),
        score,
    })
}

/// Search the content index. `limit` is clamped to 1..=10,000. Returns the
/// hits ranked by score, the exact match count and the query time in ms.
pub fn search(index_dir: &Path, query: &str, limit: usize) -> Result<SearchReply, String> {
    let started = Instant::now();
    if query.trim().is_empty() {
        return Err("empty query".into());
    }
    if !index_dir.join("meta.json").is_file() {
        return Err(format!("no content index in {}", index_dir.display()));
    }
    let (_, f) = build_schema();
    let (q, phrases) = build_query(query, &f)?;
    let index = Index::open_in_dir(index_dir).map_err(|e| format!("open index: {e}"))?;
    let reader: IndexReader = index
        .reader_builder()
        .reload_policy(ReloadPolicy::Manual)
        .try_into()
        .map_err(|e| format!("reader: {e}"))?;
    reader.reload().map_err(|e| format!("reader: {e}"))?;
    let searcher = reader.searcher();
    let limit = limit.clamp(1, 10_000);
    let mut hits: Vec<SearchHit> = Vec::new();
    let total: usize;
    if phrases.is_empty() {
        total = searcher.search(q.as_ref(), &Count).map_err(|e| format!("search: {e}"))?;
        let top = searcher
            .search(q.as_ref(), &TopDocs::with_limit(limit).order_by_score())
            .map_err(|e| format!("search: {e}"))?;
        for (score, addr) in top {
            if let Some(hit) = hit_for(&searcher, addr, score) {
                hits.push(hit);
            }
        }
    } else {
        // Phrase query: the inverted index finds the candidate documents in
        // score order (every phrase word must occur); the word order is then
        // checked against the file text. At most PHRASE_CANDIDATES candidates
        // are checked so a phrase of very common words stays fast.
        const PHRASE_CANDIDATES: usize = 2000;
        let top = searcher
            .search(q.as_ref(), &TopDocs::with_limit(PHRASE_CANDIDATES).order_by_score())
            .map_err(|e| format!("search: {e}"))?;
        let mut verified = 0usize;
        for (score, addr) in top {
            let Some(hit) = hit_for(&searcher, addr, score) else { continue };
            let Ok(Some(text)) = extract_text(Path::new(&hit.path), DEFAULT_MAX_FILE_BYTES) else {
                continue;
            };
            let words = tokenize_words(&text);
            if phrases.iter().all(|p| contains_phrase(&words, p)) {
                verified += 1;
                if hits.len() < limit {
                    hits.push(hit);
                }
            }
        }
        total = verified;
    }
    Ok(SearchReply {
        hits,
        total,
        ms: started.elapsed().as_secs_f64() * 1000.0,
    })
}

/// Unique folder list helper used by tests and callers that add a folder.
pub fn with_folder(folders: &[PathBuf], new_folder: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = folders.to_vec();
    let n = normalize_path(new_folder);
    if !out.iter().any(|f| normalize_path(f) == n) {
        out.push(n);
    }
    out
}

/// All distinct extensions of indexed folders' files (not used by search).
pub fn unique_exts(paths: &[PathBuf]) -> BTreeSet<String> {
    paths.iter().map(|p| ext_lower(p)).collect()
}

// ---------------------------------------------------------------------------
// Tests

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(tag: &str) -> Self {
            let p = std::env::temp_dir().join(format!("coredir-content-{}-{}", std::process::id(), tag));
            let _ = fs::remove_dir_all(&p);
            fs::create_dir_all(&p).unwrap();
            Self(p)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write(path: &Path, bytes: &[u8]) {
        if let Some(p) = path.parent() {
            fs::create_dir_all(p).unwrap();
        }
        fs::write(path, bytes).unwrap();
    }

    fn make_pdf(text: &str) -> Vec<u8> {
        let content = format!("BT /F1 24 Tf 72 720 Td ({text}) Tj ET");
        let objs: Vec<Vec<u8>> = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>".to_vec(),
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()).into_bytes(),
        ];
        let mut out: Vec<u8> = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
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

    fn make_docx(text: &str) -> Vec<u8> {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut buf);
            let opts = zip::write::FileOptions::default();
            w.start_file("word/document.xml", opts).unwrap();
            w.write_all(
                format!("<w:document><w:body><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:body></w:document>")
                    .as_bytes(),
            )
            .unwrap();
            w.finish().unwrap();
        }
        buf.into_inner()
    }

    fn make_office(kind: &str, part: &str, xml: &str) -> Vec<u8> {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut buf);
            let opts = zip::write::FileOptions::default();
            w.start_file(part, opts).unwrap();
            w.write_all(xml.as_bytes()).unwrap();
            let _ = kind;
            w.finish().unwrap();
        }
        buf.into_inner()
    }

    #[test]
    fn extractors_text_html_office_pdf_and_skips() {
        let td = TempDir::new("extract");
        let txt = td.path().join("a.txt");
        write(&txt, b"hello plain text");
        assert_eq!(extract_text(&txt, DEFAULT_MAX_FILE_BYTES).unwrap().unwrap(), "hello plain text");
        let utf16 = td.path().join("b.txt");
        let mut bytes = vec![0xFF, 0xFE];
        for u in "wide text".encode_utf16() {
            bytes.extend_from_slice(&u.to_le_bytes());
        }
        write(&utf16, &bytes);
        assert_eq!(extract_text(&utf16, DEFAULT_MAX_FILE_BYTES).unwrap().unwrap(), "wide text");

        let html = td.path().join("c.html");
        write(
            &html,
            b"<html><head><style>body{color:red}</style><script>var secretword=1;</script></head><body><h1>Title &amp; More</h1><p>Hello <b>world</b></p></body></html>",
        );
        let t = extract_text(&html, DEFAULT_MAX_FILE_BYTES).unwrap().unwrap();
        assert!(t.contains("Title & More"), "{t}");
        assert!(t.contains("Hello") && t.contains("world"), "{t}");
        assert!(!t.contains("secretword"), "{t}");
        assert!(!t.contains("color:red"), "{t}");

        let docx = td.path().join("d.docx");
        write(&docx, &make_docx("quarterly budget report"));
        let t = extract_text(&docx, DEFAULT_MAX_FILE_BYTES).unwrap().unwrap();
        assert!(t.contains("quarterly budget report"), "{t}");

        let xlsx = td.path().join("e.xlsx");
        write(
            &xlsx,
            &make_office(
                "xlsx",
                "xl/sharedStrings.xml",
                "<sst><si><t>spreadsheet revenue total</t></si></sst>",
            ),
        );
        let t = extract_text(&xlsx, DEFAULT_MAX_FILE_BYTES).unwrap().unwrap();
        assert!(t.contains("spreadsheet revenue total"), "{t}");

        let pptx = td.path().join("f.pptx");
        write(
            &pptx,
            &make_office("pptx", "ppt/slides/slide1.xml", "<p:sld><a:t>slide show agenda</a:t></p:sld>"),
        );
        let t = extract_text(&pptx, DEFAULT_MAX_FILE_BYTES).unwrap().unwrap();
        assert!(t.contains("slide show agenda"), "{t}");

        let pdf = td.path().join("g.pdf");
        write(&pdf, &make_pdf("content search phrase"));
        let t = extract_text(&pdf, DEFAULT_MAX_FILE_BYTES).unwrap();
        assert!(t.is_some(), "PDF text layer must extract");
        assert!(t.unwrap().contains("content"), "pdf text");

        let bin = td.path().join("h.bin");
        write(&bin, &[0u8, 1, 2, 3, b'w', b'o', b'r', b'd']);
        assert!(extract_text(&bin, DEFAULT_MAX_FILE_BYTES).unwrap().is_none());
        let unknown_bin = td.path().join("i.xyz");
        write(&unknown_bin, &[0u8, 0, 65, 66, 67]);
        assert!(extract_text(&unknown_bin, DEFAULT_MAX_FILE_BYTES).unwrap().is_none());
        let big = td.path().join("j.txt");
        write(&big, b"0123456789");
        assert!(extract_text(&big, 5).unwrap().is_none());
        let empty = td.path().join("k.txt");
        write(&empty, b"   \n");
        assert!(extract_text(&empty, DEFAULT_MAX_FILE_BYTES).unwrap().is_none());
    }

    #[test]
    fn index_search_phrase_filters_and_reopen() {
        let td = TempDir::new("search");
        let root = td.path().join("docs");
        let idx = td.path().join("content-index");
        write(&root.join("a.txt"), b"The quick brown fox jumps over the lazy dog");
        write(&root.join("b.md"), b"# Notes\ninvoice 42 for the client");
        write(&root.join("sub").join("c.pdf"), &make_pdf("content search phrase in pdf"));
        write(&root.join("d.docx"), &make_docx("quarterly budget report"));
        let stats = index_folders(&idx, &[root.clone()], &IndexOptions::default()).unwrap();
        assert_eq!(stats.docs, 4, "{stats:?}");
        assert!(stats.text_bytes > 40);
        assert!(stats.index_bytes > 0);
        // Phrase search finds only the exact phrase.
        let r = search(&idx, "\"quick brown\"", 10).unwrap();
        assert_eq!(r.total, 1);
        assert!(r.hits[0].path.ends_with("a.txt"));
        assert!(r.ms >= 0.0);
        let r = search(&idx, "\"brown quick\"", 10).unwrap();
        assert_eq!(r.total, 0);
        // Words are ANDed; case does not matter.
        let r = search(&idx, "QUICK brown", 10).unwrap();
        assert_eq!(r.total, 1);
        let r = search(&idx, "quick invoice", 10).unwrap();
        assert_eq!(r.total, 0);
        // Filters.
        let r = search(&idx, "invoice ext:md", 10).unwrap();
        assert_eq!(r.total, 1);
        assert!(r.hits[0].path.ends_with("b.md"));
        let r = search(&idx, "type:pdf", 10).unwrap();
        assert_eq!(r.total, 1);
        assert!(r.hits[0].path.ends_with("c.pdf"));
        let r = search(&idx, "type:document", 10).unwrap();
        assert_eq!(r.total, 2, "pdf + docx are documents");
        let r = search(&idx, "from:sub", 10).unwrap();
        assert_eq!(r.total, 1);
        assert!(r.hits[0].path.ends_with("c.pdf"));
        let r = search(&idx, "from:\"sub\" budget", 10).unwrap();
        assert_eq!(r.total, 0, "budget is not in sub");
        let r = search(&idx, "budget from:sub", 10).unwrap();
        assert_eq!(r.total, 0);
        let r = search(&idx, "budget", 10).unwrap();
        assert_eq!(r.total, 1);
        // Date and size filters (files were just written: mtime is now).
        let r = search(&idx, "budget after:2020-01-01 before:2099-01-01", 10).unwrap();
        assert_eq!(r.total, 1);
        let r = search(&idx, "budget before:2020-01-01", 10).unwrap();
        assert_eq!(r.total, 0);
        let r = search(&idx, "budget after:2099-01-01", 10).unwrap();
        assert_eq!(r.total, 0);
        let r = search(&idx, "size:>1kb type:all", 10).err();
        // type:all is an extension, not an error.
        assert!(r.is_none() || r.unwrap().contains("size"));
        let r = search(&idx, "budget size:>1b", 10).unwrap();
        assert_eq!(r.total, 1);
        let r = search(&idx, "budget size:<1b", 10).unwrap();
        assert_eq!(r.total, 0);
        let r = search(&idx, "budget size:>10mb", 10).unwrap();
        assert_eq!(r.total, 0);
        // Bad filters are errors; unknown key:value stays a word.
        assert!(search(&idx, "size:>10xb", 10).unwrap_err().contains("size"));
        assert!(search(&idx, "before:2026-13-40", 10).unwrap_err().contains("date"));
        assert!(search(&idx, "from:", 10).is_err());
        assert!(search(&idx, "   ", 10).is_err());
        let r = search(&idx, "budget foo:bar", 10).unwrap();
        assert_eq!(r.total, 0);
        // Stats and folders file.
        let st = index_stats(&idx).unwrap();
        assert_eq!(st.docs, 4);
        assert_eq!(st.text_bytes, stats.text_bytes);
        assert_eq!(folders_file(&idx), vec![normalize_path(&root)]);
        // Hits carry path, name, size and mtime.
        let h = &search(&idx, "budget", 10).unwrap().hits[0];
        assert_eq!(h.name, "d.docx");
        assert!(h.size > 0 && h.mtime > 0 && h.score > 0.0);
    }

    #[test]
    fn update_remove_and_clear() {
        let td = TempDir::new("update");
        let root = td.path().join("docs");
        let idx = td.path().join("content-index");
        let f = root.join("note.txt");
        write(&f, b"oldword alpha");
        index_folders(&idx, &[root.clone()], &IndexOptions::default()).unwrap();
        assert_eq!(search(&idx, "oldword", 10).unwrap().total, 1);
        write(&f, b"newword beta");
        assert_eq!(add_or_update_files(&idx, &[f.clone()], &IndexOptions::default()).unwrap(), 1);
        assert_eq!(search(&idx, "oldword", 10).unwrap().total, 0);
        assert_eq!(search(&idx, "newword", 10).unwrap().total, 1);
        let f2 = root.join("added.md");
        write(&f2, b"freshly added sentence");
        add_or_update_files(&idx, &[f2.clone()], &IndexOptions::default()).unwrap();
        assert_eq!(search(&idx, "freshly", 10).unwrap().total, 1);
        fs::remove_file(&f2).unwrap();
        add_or_update_files(&idx, &[f2.clone()], &IndexOptions::default()).unwrap();
        assert_eq!(search(&idx, "freshly", 10).unwrap().total, 0);
        // An update on a missing index is an error.
        let missing_idx = td.path().join("none");
        assert!(add_or_update_files(&missing_idx, &[f.clone()], &IndexOptions::default()).is_err());
        assert_eq!(index_stats(&idx).unwrap().docs, 1);
        clear_index(&idx).unwrap();
        assert_eq!(index_stats(&idx).unwrap().docs, 0);
        assert!(search(&idx, "newword", 10).is_err());
        clear_index(&idx).unwrap(); // clearing twice is fine
    }

    #[test]
    fn skips_dirs_binary_and_oversize_files() {
        let td = TempDir::new("skips");
        let root = td.path().join("root");
        let idx = td.path().join("content-index");
        write(&root.join("keep.txt"), b"keepword visible");
        write(&root.join("node_modules").join("dep.txt"), b"hiddenword dependency");
        write(&root.join(".git").join("config.txt"), b"hiddenword git");
        let mut bin = vec![0u8, 1, 2, 3];
        bin.extend_from_slice(b" binaryword");
        write(&root.join("data.bin"), &bin);
        write(&root.join("empty.txt"), b"");
        let mut opts = IndexOptions::default();
        opts.max_file_bytes = 1024;
        let big = root.join("big.txt");
        write(&big, &vec![b'a'; 2048]);
        let stats = index_folders(&idx, &[root.clone()], &opts).unwrap();
        assert_eq!(stats.docs, 1, "{stats:?}");
        assert!(stats.skipped >= 3, "{stats:?}");
        assert_eq!(search(&idx, "keepword", 10).unwrap().total, 1);
        assert_eq!(search(&idx, "hiddenword", 10).unwrap().total, 0);
        assert_eq!(search(&idx, "binaryword", 10).unwrap().total, 0);
        // Chosen folders can be two roots, and a missing folder is an error.
        let root2 = td.path().join("more");
        write(&root2.join("x.txt"), b"secondroot word");
        let both = with_folder(&folders_file(&idx), &root2);
        let stats = index_folders(&idx, &both, &opts).unwrap();
        assert_eq!(stats.docs, 2);
        assert_eq!(search(&idx, "secondroot", 10).unwrap().total, 1);
        assert!(index_folders(&idx, &[td.path().join("nope")], &opts).is_err());
        assert!(index_folders(&idx, &[], &opts).is_err());
    }

    #[test]
    fn limit_and_date_helpers() {
        let td = TempDir::new("limit");
        let root = td.path().join("docs");
        let idx = td.path().join("ci");
        for i in 0..5 {
            write(&root.join(format!("f{i}.txt")), format!("commonword item {i}").as_bytes());
        }
        index_folders(&idx, &[root.clone()], &IndexOptions::default()).unwrap();
        let r = search(&idx, "commonword", 2).unwrap();
        assert_eq!(r.total, 5);
        assert_eq!(r.hits.len(), 2);
        assert_eq!(search(&idx, "commonword", 0).unwrap().hits.len(), 1);
        assert_eq!(date_to_unix("1970-01-01"), Some(0));
        assert_eq!(date_to_unix("2026-01-01"), Some(1_767_225_600));
        assert_eq!(date_to_unix("2024-02-29"), Some(1_709_164_800));
        assert!(date_to_unix("2023-02-29").is_none());
        assert_eq!(parse_size(">10mb"), Some((0, 10 * 1024 * 1024)));
        assert_eq!(parse_size(">= 1.5 kb"), Some((1, 1536)));
        assert_eq!(parse_size("<=3gb"), Some((3, 3 * 1024 * 1024 * 1024)));
        assert_eq!(parse_size("=5"), Some((4, 5)));
        assert!(parse_size(">10xb").is_none());
        assert!(parse_size(">mb").is_none());
    }
}
