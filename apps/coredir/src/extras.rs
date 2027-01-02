//! Extra in-app features (D-114): tags, workspaces, shelf, converter,
//! grouping, ZIP editing, shell namespace list, network tree and UNC
//! credentials. The storage helpers read and write small JSON files in the
//! app's local data folder (same folder as settings, pins and recent.txt).

use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

// ---------------------------------------------------------------------------
// Tags (tags.json: { "<lowercase path>": ["tag", ...] })
// ---------------------------------------------------------------------------

pub fn load_tags(local: &Path) -> BTreeMap<String, Vec<String>> {
    let mut out = BTreeMap::new();
    let Ok(text) = std::fs::read_to_string(local.join("tags.json")) else { return out };
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&text) else { return out };
    for (k, v) in map {
        let tags: Vec<String> = v
            .as_array()
            .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).filter(|s| !s.is_empty()).collect())
            .unwrap_or_default();
        if !tags.is_empty() {
            out.insert(k, tags);
        }
    }
    out
}

fn save_tags(local: &Path, map: &BTreeMap<String, Vec<String>>) -> Result<(), String> {
    let _ = std::fs::create_dir_all(local);
    let obj: serde_json::Map<String, Value> = map
        .iter()
        .filter(|(_, v)| !v.is_empty())
        .map(|(k, v)| (k.clone(), json!(v)))
        .collect();
    let text = serde_json::to_string_pretty(&Value::Object(obj)).map_err(|e| e.to_string())?;
    write_atomic(&local.join("tags.json"), text.as_bytes())
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes).map_err(|e| format!("Cannot write {}: {e}", path.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("Cannot save {}: {e}", path.display())
    })
}

fn tag_key(path: &str) -> String {
    path.trim_end_matches(['\\', '/']).to_lowercase()
}

fn clean_tags(tags: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in tags {
        let t = t.trim().trim_matches(',').trim();
        if t.is_empty() || t.chars().any(|c| c == '\n' || c == '\r' || c == '\t') {
            continue;
        }
        if !out.iter().any(|x| x.eq_ignore_ascii_case(t)) {
            out.push(t.to_string());
        }
    }
    out
}

pub fn tags_for(local: &Path, path: &str) -> Vec<String> {
    load_tags(local).remove(&tag_key(path)).unwrap_or_default()
}

pub fn add_tags(local: &Path, path: &str, add: &[String]) -> Result<Vec<String>, String> {
    if path.trim().is_empty() {
        return Err("Select a file or folder first.".into());
    }
    let clean = clean_tags(add);
    if clean.is_empty() {
        return Err("Enter at least one tag.".into());
    }
    let mut map = load_tags(local);
    let entry = map.entry(tag_key(path)).or_default();
    for t in clean {
        if !entry.iter().any(|x| x.eq_ignore_ascii_case(&t)) {
            entry.push(t);
        }
    }
    let now = entry.clone();
    save_tags(local, &map)?;
    Ok(now)
}

pub fn remove_tags(local: &Path, path: &str, remove: &[String]) -> Result<Vec<String>, String> {
    let key = tag_key(path);
    let mut map = load_tags(local);
    let Some(entry) = map.get_mut(&key) else { return Ok(Vec::new()) };
    let rm = clean_tags(remove);
    entry.retain(|t| !rm.iter().any(|r| r.eq_ignore_ascii_case(t)));
    let now = entry.clone();
    if now.is_empty() {
        map.remove(&key);
    }
    save_tags(local, &map)?;
    Ok(now)
}

pub fn clear_tags(local: &Path, path: &str) -> Result<(), String> {
    let mut map = load_tags(local);
    map.remove(&tag_key(path));
    save_tags(local, &map)
}

// ---------------------------------------------------------------------------
// Workspaces (workspaces.json)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WsTab {
    pub folder: String,
    pub title: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WsPane {
    pub tabs: Vec<WsTab>,
    pub active: usize,
    pub view: String,
    pub sort_key: String,
    pub sort_desc: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Workspace {
    pub name: String,
    pub panes: Vec<WsPane>,
    pub focused: usize,
}

pub fn load_workspaces(local: &Path) -> Vec<Workspace> {
    let Ok(text) = std::fs::read_to_string(local.join("workspaces.json")) else { return Vec::new() };
    let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(&text) else { return Vec::new() };
    let mut out = Vec::new();
    for v in arr {
        let name = v["name"].as_str().unwrap_or("").to_string();
        if name.is_empty() {
            continue;
        }
        let panes = v["panes"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|p| WsPane {
                        tabs: p["tabs"]
                            .as_array()
                            .map(|t| {
                                t.iter()
                                    .map(|x| WsTab {
                                        folder: x["folder"].as_str().unwrap_or("").to_string(),
                                        title: x["title"].as_str().unwrap_or("").to_string(),
                                    })
                                    .collect()
                            })
                            .unwrap_or_default(),
                        active: p["active"].as_u64().unwrap_or(0) as usize,
                        view: p["view"].as_str().unwrap_or("details").to_string(),
                        sort_key: p["sort_key"].as_str().unwrap_or("name").to_string(),
                        sort_desc: p["sort_desc"].as_bool().unwrap_or(false),
                    })
                    .collect()
            })
            .unwrap_or_default();
        out.push(Workspace { name, panes, focused: v["focused"].as_u64().unwrap_or(0) as usize });
    }
    out
}

pub fn save_workspace(local: &Path, ws: &Workspace) -> Result<(), String> {
    let name = ws.name.trim();
    if name.is_empty() {
        return Err("Enter a workspace name.".into());
    }
    let mut list = load_workspaces(local);
    let mut ws = ws.clone();
    ws.name = name.to_string();
    if let Some(pos) = list.iter().position(|w| w.name.eq_ignore_ascii_case(name)) {
        list[pos] = ws;
    } else {
        list.push(ws);
    }
    let arr: Vec<Value> = list
        .iter()
        .map(|w| {
            json!({
                "name": w.name,
                "focused": w.focused,
                "panes": w.panes.iter().map(|p| json!({
                    "active": p.active,
                    "view": p.view,
                    "sort_key": p.sort_key,
                    "sort_desc": p.sort_desc,
                    "tabs": p.tabs.iter().map(|t| json!({"folder": t.folder, "title": t.title})).collect::<Vec<_>>(),
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    let text = serde_json::to_string_pretty(&Value::Array(arr)).map_err(|e| e.to_string())?;
    write_atomic(&local.join("workspaces.json"), text.as_bytes())
}

pub fn delete_workspace(local: &Path, name: &str) -> Result<bool, String> {
    let mut list = load_workspaces(local);
    let before = list.len();
    list.retain(|w| !w.name.eq_ignore_ascii_case(name.trim()));
    if list.len() == before {
        return Ok(false);
    }
    let arr: Vec<Value> = list
        .iter()
        .map(|w| {
            json!({
                "name": w.name,
                "focused": w.focused,
                "panes": w.panes.iter().map(|p| json!({
                    "active": p.active,
                    "view": p.view,
                    "sort_key": p.sort_key,
                    "sort_desc": p.sort_desc,
                    "tabs": p.tabs.iter().map(|t| json!({"folder": t.folder, "title": t.title})).collect::<Vec<_>>(),
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    let text = serde_json::to_string_pretty(&Value::Array(arr)).map_err(|e| e.to_string())?;
    write_atomic(&local.join("workspaces.json"), text.as_bytes())?;
    Ok(true)
}

// ---------------------------------------------------------------------------
// Shelf (shelf.json: array of absolute paths)
// ---------------------------------------------------------------------------

pub fn load_shelf(local: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(local.join("shelf.json")) else { return Vec::new() };
    serde_json::from_str::<Value>(&text)
        .ok()
        .and_then(|v| v.as_array().cloned())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).filter(|s| !s.trim().is_empty()).collect())
        .unwrap_or_default()
}

pub fn save_shelf(local: &Path, items: &[String]) -> Result<(), String> {
    let _ = std::fs::create_dir_all(local);
    let text = serde_json::to_string_pretty(&json!(items)).map_err(|e| e.to_string())?;
    write_atomic(&local.join("shelf.json"), text.as_bytes())
}

// ---------------------------------------------------------------------------
// Built-in converter (5F): common image formats via the `image` crate and
// text formats (txt, md, html) with no external program.
// ---------------------------------------------------------------------------

pub const IMAGE_FORMATS: [&str; 10] = ["png", "jpg", "jpeg", "gif", "bmp", "tiff", "ico", "webp", "qoi", "tga"];
pub const TEXT_FORMATS: [&str; 3] = ["txt", "md", "html"];

pub fn supported_formats() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = IMAGE_FORMATS.to_vec();
    v.extend_from_slice(&["pnm"]);
    v.extend_from_slice(&TEXT_FORMATS);
    v
}

fn ext_lower(path: &Path) -> String {
    path.extension().and_then(|e| e.to_str()).unwrap_or("").trim_start_matches('.').to_ascii_lowercase()
}

pub fn is_image_path(path: &Path) -> bool {
    let e = ext_lower(path);
    IMAGE_FORMATS.contains(&e.as_str()) || e == "pnm"
}

pub fn is_text_format(fmt: &str) -> bool {
    TEXT_FORMATS.contains(&fmt.to_ascii_lowercase().as_str())
}

pub fn default_converted_dest(src: &Path, fmt: &str) -> PathBuf {
    let ext = match fmt.to_ascii_lowercase().as_str() {
        "jpeg" => "jpg".to_string(),
        other => other.to_string(),
    };
    let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("converted");
    let parent = src.parent().unwrap_or_else(|| Path::new("."));
    parent.join(format!("{stem}.{ext}"))
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn html_to_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let rest = &s[i..];
            let lower = rest.to_ascii_lowercase();
            if lower.starts_with("<script") || lower.starts_with("<style") {
                let tag = if lower.starts_with("<script") { "</script>" } else { "</style>" };
                if let Some(end) = lower.find(tag) {
                    i += end + tag.len();
                    continue;
                }
            }
            if let Some(end) = rest.find('>') {
                let tag = &lower[..end];
                if tag.starts_with("<br") || tag.starts_with("</p") || tag.starts_with("</div") || tag.starts_with("</h") || tag.starts_with("</li") || tag.starts_with("</tr") {
                    out.push('\n');
                }
                i += end + 1;
                continue;
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    let mut dec = out
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    let mut lines: Vec<String> = dec.lines().map(|l| l.trim_end().to_string()).collect();
    while lines.last().map_or(false, |l| l.trim().is_empty()) {
        lines.pop();
    }
    dec = lines.join("\n");
    if !dec.ends_with('\n') {
        dec.push('\n');
    }
    dec
}

fn markdown_to_html(s: &str) -> String {
    let mut out = String::from("<!doctype html>\n<html><head><meta charset=\"utf-8\"></head><body>\n");
    let mut in_code = false;
    for line in s.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            out.push_str(if in_code { "</code></pre>\n" } else { "<pre><code>" });
            in_code = !in_code;
            continue;
        }
        if in_code {
            out.push_str(&html_escape(line));
            out.push('\n');
            continue;
        }
        let (tag, text) = if let Some(t) = trimmed.strip_prefix("### ") {
            ("h3", t)
        } else if let Some(t) = trimmed.strip_prefix("## ") {
            ("h2", t)
        } else if let Some(t) = trimmed.strip_prefix("# ") {
            ("h1", t)
        } else {
            ("p", trimmed)
        };
        if text.is_empty() {
            continue;
        }
        let mut body = html_escape(text);
        while let Some(a) = body.find("**") {
            let Some(b) = body[a + 2..].find("**") else { break };
            let end = a + 2 + b;
            let inner = body[a + 2..end].to_string();
            body.replace_range(a..end + 2, &format!("<strong>{inner}</strong>"));
        }
        out.push_str(&format!("<{tag}>{body}</{tag}>\n"));
    }
    if in_code {
        out.push_str("</code></pre>\n");
    }
    out.push_str("</body></html>\n");
    out
}

/// Convert `src` to the format `fmt` at `dest` (both are plain files).
pub fn convert_file(src: &Path, dest: &Path, fmt: &str) -> Result<String, String> {
    if !src.is_file() {
        return Err(format!("Source file not found: {}", src.display()));
    }
    let fmt = fmt.trim().trim_start_matches('.').to_ascii_lowercase();
    let src_ext = ext_lower(src);
    if dest == src {
        return Err("The output file is the same as the source file.".into());
    }
    if dest.exists() {
        return Err(format!("Output file already exists: {}", dest.display()));
    }
    if let Some(parent) = dest.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| format!("Cannot create folder: {e}"))?;
        }
    }
    // Text formats (txt, md, html) when the source is text or a text format.
    let target_is_text = is_text_format(&fmt);
    let source_is_text = matches!(src_ext.as_str(), "txt" | "md" | "markdown" | "html" | "htm") || is_text_format(&src_ext);
    if target_is_text && source_is_text && !is_image_path(src) {
        let bytes = std::fs::read(src).map_err(|e| format!("Cannot read source: {e}"))?;
        let text = String::from_utf8_lossy(&bytes);
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        let out = match fmt.as_str() {
            "html" => {
                if src_ext == "md" || src_ext == "markdown" {
                    markdown_to_html(text)
                } else if src_ext == "html" || src_ext == "htm" {
                    text.to_string()
                } else {
                    format!("<!doctype html>\n<html><head><meta charset=\"utf-8\"></head><body><pre>\n{}</pre></body></html>\n", html_escape(text))
                }
            }
            "txt" | "md" => {
                if src_ext == "html" || src_ext == "htm" {
                    html_to_text(text)
                } else {
                    text.to_string()
                }
            }
            _ => unreachable!(),
        };
        std::fs::write(dest, out.as_bytes()).map_err(|e| format!("Cannot write output: {e}"))?;
        return Ok(format!("Converted {} -> {} ({fmt})", src.display(), dest.display()));
    }
    // Image conversion. PNM is accepted as an output format too.
    let out_fmt = match fmt.as_str() {
        "png" => image::ImageFormat::Png,
        "jpg" | "jpeg" => image::ImageFormat::Jpeg,
        "gif" => image::ImageFormat::Gif,
        "bmp" => image::ImageFormat::Bmp,
        "tiff" => image::ImageFormat::Tiff,
        "ico" => image::ImageFormat::Ico,
        "webp" => image::ImageFormat::WebP,
        "qoi" => image::ImageFormat::Qoi,
        "tga" => image::ImageFormat::Tga,
        "pnm" => image::ImageFormat::Pnm,
        other => {
            return Err(format!(
                "Unsupported output format '{other}'. Formats: {} (images and text).",
                supported_formats().join(", ")
            ))
        }
    };
    let img = image::open(src).map_err(|e| format!("Cannot read image {}: {e}", src.display()))?;
    let result = match out_fmt {
        image::ImageFormat::Jpeg | image::ImageFormat::Pnm => image::DynamicImage::ImageRgb8(img.to_rgb8()).save_with_format(dest, out_fmt),
        _ => image::DynamicImage::ImageRgba8(img.to_rgba8()).save_with_format(dest, out_fmt),
    };
    if let Err(e) = result {
        let _ = std::fs::remove_file(dest);
        return Err(format!("Cannot convert to {}: {e}", fmt));
    }
    let size = std::fs::metadata(dest).map(|m| m.len()).unwrap_or(0);
    Ok(format!("Converted {} -> {} ({fmt}, {size} B)", src.display(), dest.display()))
}

// ---------------------------------------------------------------------------
// Group by: summarize folder entries into named groups.
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct GroupInput {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    /// Windows FILETIME (100 ns ticks since 1601).
    pub mtime: u64,
}

/// Group entries by `by`: "type" (default), "date", "size" or "name".
/// Returns `(group label, count, total bytes)` in a stable order.
pub fn group_entries(entries: &[GroupInput], by: &str) -> Vec<(String, usize, u64)> {
    let now_ft = {
        let unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        (unix + 11_644_473_600) * 10_000_000
    };
    let mut map: BTreeMap<String, (usize, u64)> = BTreeMap::new();
    for e in entries {
        let key = match by.to_ascii_lowercase().as_str() {
            "date" => {
                if e.mtime == 0 {
                    "Unknown date".to_string()
                } else if e.mtime >= now_ft.saturating_sub(86_400 * 10_000_000) {
                    "Today".to_string()
                } else if e.mtime >= now_ft.saturating_sub(2 * 86_400 * 10_000_000) {
                    "Yesterday".to_string()
                } else if e.mtime >= now_ft.saturating_sub(7 * 86_400 * 10_000_000) {
                    "Last 7 days".to_string()
                } else if e.mtime >= now_ft.saturating_sub(30 * 86_400 * 10_000_000) {
                    "Last 30 days".to_string()
                } else {
                    let unix = (e.mtime / 10_000_000).saturating_sub(11_644_473_600) as i64;
                    let z = unix.div_euclid(86_400) + 719_468;
                    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
                    let doe = z - era * 146_097;
                    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
                    let y = yoe + era * 400;
                    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
                    let mp = (5 * doy + 2) / 153;
                    let year = y + if mp >= 10 { 1 } else { 0 };
                    format!("{year}")
                }
            }
            "size" => {
                if e.is_dir {
                    "Folders".to_string()
                } else if e.size < 1_000_000 {
                    "Small (< 1 MB)".to_string()
                } else if e.size < 100_000_000 {
                    "Medium (1 MB - 100 MB)".to_string()
                } else if e.size < 1_000_000_000 {
                    "Large (100 MB - 1 GB)".to_string()
                } else {
                    "Very large (>= 1 GB)".to_string()
                }
            }
            "name" => {
                let c = e.name.chars().next().unwrap_or('#').to_ascii_uppercase();
                if c.is_ascii_alphabetic() {
                    c.to_string()
                } else if c.is_ascii_digit() {
                    "0-9".to_string()
                } else {
                    "#".to_string()
                }
            }
            _ => {
                if e.is_dir {
                    "Folders".to_string()
                } else {
                    let ext = e.name.rsplit_once('.').map(|(s, x)| (s, x)).filter(|(s, x)| !s.is_empty() && !x.is_empty());
                    match ext {
                        Some((_, x)) => format!("{} files", x.to_ascii_uppercase()),
                        None => "No extension".to_string(),
                    }
                }
            }
        };
        let slot = map.entry(key).or_insert((0, 0));
        slot.0 += 1;
        slot.1 += if e.is_dir { 0 } else { e.size };
    }
    let mut out: Vec<(String, usize, u64)> = map.into_iter().map(|(k, (n, b))| (k, n, b)).collect();
    // Folders first for the type/size modes, then by item count descending.
    let order = |label: &str| if label == "Folders" { 0 } else { 1 };
    out.sort_by(|a, b| order(&a.0).cmp(&order(&b.0)).then(b.1.cmp(&a.1)).then(a.0.cmp(&b.0)));
    out
}

// ---------------------------------------------------------------------------
// ZIP editing in place: add a file/folder or delete entries by rewriting the
// archive through a temporary folder and a `.coredir-part` new archive.
// ---------------------------------------------------------------------------

fn edit_temp_dir(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    std::env::temp_dir().join(format!("coredir-zipedit-{tag}-{}-{nanos}", std::process::id()))
}

fn clean_entry_rel(entry: &str) -> Result<PathBuf, String> {
    let name = entry.trim().replace('\\', "/");
    let name = name.trim_matches('/');
    if name.is_empty() {
        return Err("Enter an entry name.".into());
    }
    coredir_archive::safe_rel_path(name)
}

fn copy_recursive(src: &Path, dest: &Path) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(src).map_err(|e| format!("Cannot read {}: {e}", src.display()))?;
    if meta.is_dir() {
        std::fs::create_dir_all(dest).map_err(|e| format!("Cannot create folder: {e}"))?;
        for e in std::fs::read_dir(src).map_err(|e| format!("Cannot read {}: {e}", src.display()))? {
            let e = e.map_err(|e| e.to_string())?;
            let name = e.file_name();
            copy_recursive(&e.path(), &dest.join(name))?;
        }
    } else {
        if let Some(p) = dest.parent() {
            std::fs::create_dir_all(p).map_err(|e| format!("Cannot create folder: {e}"))?;
        }
        let _ = std::fs::remove_file(dest);
        std::fs::copy(src, dest).map_err(|e| format!("Cannot copy {}: {e}", src.display()))?;
    }
    Ok(())
}

/// Copy file modification times from the old archive to the extracted temp
/// tree, so untouched entries keep their dates after the rewrite.
fn apply_archive_times(archive: &str, temp_root: &Path) {
    use std::time::{Duration, UNIX_EPOCH};
    fn set_mtime(path: &Path, ft: u64) {
        if ft < 11_644_473_600 * 10_000_000 {
            return;
        }
        let secs = ft / 10_000_000 - 11_644_473_600;
        let t = UNIX_EPOCH + Duration::from_secs(secs);
        let times = std::fs::FileTimes::new().set_modified(t);
        if let Ok(f) = std::fs::OpenOptions::new().write(true).open(path) {
            let _ = f.set_times(times);
        }
    }
    fn walk(archive: &str, inner: &str, dir: &Path) {
        let Ok(listing) = coredir_archive::list_folder(archive, inner, None) else { return };
        for e in listing.entries {
            let path = dir.join(e.name.replace('/', "\\"));
            if e.is_dir {
                let child = if inner.is_empty() { e.name.clone() } else { format!("{inner}/{}", e.name) };
                walk(archive, &child, &path);
            } else if e.mtime != 0 {
                set_mtime(&path, e.mtime);
            }
        }
    }
    walk(archive, "", temp_root);
}

fn write_new_archive(temp_root: &Path, archive: &Path) -> Result<(), String> {
    let archive_str = archive.to_string_lossy().to_string();
    apply_archive_times(&archive_str, temp_root);
    let mut top: Vec<String> = std::fs::read_dir(temp_root)
        .map_err(|e| format!("Cannot read temporary folder: {e}"))?
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    top.sort_by_key(|n| n.to_lowercase());
    let fname = archive.file_name().and_then(|n| n.to_str()).unwrap_or("archive.zip");
    let part = archive.with_file_name(format!("{fname}.coredir-part"));
    let _ = std::fs::remove_file(&part);
    if top.is_empty() {
        // Empty ZIP: just the end-of-central-directory record.
        let mut eocd = Vec::with_capacity(22);
        eocd.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        eocd.extend_from_slice(&[0u8; 18]);
        std::fs::write(&part, &eocd).map_err(|e| format!("Cannot write the archive: {e}"))?;
    } else {
        crate::tools::compress_to_zip(temp_root, &top, &part).map_err(|e| {
            let _ = std::fs::remove_file(&part);
            e
        })?;
    }
    if let Err(e) = std::fs::rename(&part, archive) {
        let _ = std::fs::remove_file(&part);
        return Err(format!("Cannot replace the archive: {e}"));
    }
    Ok(())
}

fn extract_zip_to(archive: &Path, dest: &Path, filter: &dyn Fn(&str, bool) -> bool) -> Result<(), String> {
    let s = archive.to_string_lossy().to_string();
    let cancel = AtomicBool::new(false);
    let mut noop = |_: &coredir_archive::ExtractProgress| {};
    let rep = coredir_archive::extract_wanted(&s, dest, Some(filter), None, &cancel, &mut noop)?;
    if rep.canceled {
        return Err("The archive edit was canceled.".into());
    }
    Ok(())
}

fn finish_edit(temp_root: &Path, archive: &Path) -> Result<(), String> {
    let res = write_new_archive(temp_root, archive);
    let _ = std::fs::remove_dir_all(temp_root);
    res
}

/// Add `local` (a file or folder) to `archive` as `entry` (default: its file
/// name). An existing entry of that name is replaced.
pub fn zip_add(archive: &Path, local: &Path, entry: Option<&str>) -> Result<String, String> {
    if coredir_archive::format_of(&archive.to_string_lossy()) != Some(coredir_archive::Format::Zip) {
        return Err("ZIP editing works only on .zip archives.".into());
    }
    if !archive.is_file() {
        return Err("The archive file was not found.".into());
    }
    if !local.exists() {
        return Err(format!("Local item not found: {}", local.display()));
    }
    let rel = match entry.map(str::trim).filter(|s| !s.is_empty()) {
        Some(e) => clean_entry_rel(e)?,
        None => {
            let base = local.file_name().and_then(|n| n.to_str()).ok_or_else(|| "The local item has no name.".to_string())?;
            clean_entry_rel(base)?
        }
    };
    let root = edit_temp_dir("add");
    let res: Result<(), String> = (|| {
        extract_zip_to(archive, &root, &|_, _| true)?;
        let dest = root.join(&rel);
        copy_recursive(local, &dest)?;
        Ok(())
    })();
    if let Err(e) = res {
        let _ = std::fs::remove_dir_all(&root);
        return Err(e);
    }
    finish_edit(&root, archive)?;
    Ok(format!("Added {} to {}", rel.display(), archive.file_name().and_then(|n| n.to_str()).unwrap_or("archive.zip")))
}

/// Delete entries (or whole folders) from `archive`.
pub fn zip_delete(archive: &Path, entries: &[String]) -> Result<String, String> {
    if coredir_archive::format_of(&archive.to_string_lossy()) != Some(coredir_archive::Format::Zip) {
        return Err("ZIP editing works only on .zip archives.".into());
    }
    if !archive.is_file() {
        return Err("The archive file was not found.".into());
    }
    let names: Vec<String> = entries.iter().map(|e| e.trim().replace('\\', "/").trim_matches('/').to_string()).filter(|e| !e.is_empty()).collect();
    if names.is_empty() {
        return Err("Select at least one entry to delete from the archive.".into());
    }
    let root = edit_temp_dir("del");
    let filter = |name: &str, _is_dir: bool| {
        let n = name.trim_matches('/');
        !names.iter().any(|d| n.eq_ignore_ascii_case(d) || n.to_lowercase().starts_with(&format!("{}/", d.to_lowercase())))
    };
    if let Err(e) = extract_zip_to(archive, &root, &filter) {
        let _ = std::fs::remove_dir_all(&root);
        return Err(e);
    }
    finish_edit(&root, archive)?;
    Ok(format!("Deleted {} entr{} from {}", names.len(), if names.len() == 1 { "y" } else { "ies" }, archive.file_name().and_then(|n| n.to_str()).unwrap_or("archive.zip")))
}

// ---------------------------------------------------------------------------
// Shell namespaces (open common Windows shell folders).
// ---------------------------------------------------------------------------

/// `(label, target, mode)`; mode "shell" opens a shell folder target, "path"
/// is a normal file-system folder.
pub fn shell_namespaces() -> Vec<(&'static str, &'static str, &'static str)> {
    vec![
        ("This PC", "shell:MyComputerFolder", "shell"),
        ("Network", "shell:NetworkPlacesFolder", "shell"),
        ("Printers", "shell:PrintersFolder", "shell"),
        ("Fonts", "shell:Fonts", "shell"),
        ("Control Panel", "shell:ControlPanelFolder", "shell"),
        ("User profile", "%USERPROFILE%", "path"),
        ("Windows folder", "%SystemRoot%", "path"),
        ("Temp folder", "%TEMP%", "path"),
    ]
}

// ---------------------------------------------------------------------------
// Network tree and UNC credentials.
// ---------------------------------------------------------------------------

/// Enumerate network shares through WNet (GLOBALNET containers up to depth
/// 3, at most 40 rows). Provider containers without a UNC path are scanned
/// but are not rows; every returned row has a \\server\share path that the
/// Network panel can open. No row means no share was listed.
pub fn network_tree() -> Vec<(String, String)> {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::NetworkManagement::WNet::{
        WNetCloseEnum, WNetEnumResourceW, WNetOpenEnumW, NETRESOURCEW, NET_RESOURCE_SCOPE, NET_RESOURCE_TYPE, WNET_OPEN_ENUM_USAGE,
    };
    unsafe fn wide_text(p: *const u16) -> String {
        if p.is_null() {
            return String::new();
        }
        let mut n = 0usize;
        while *p.add(n) != 0 {
            n += 1;
            if n >= 4096 {
                break;
            }
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
    }
    unsafe fn walk(scope: NET_RESOURCE_SCOPE, ty: NET_RESOURCE_TYPE, usage: WNET_OPEN_ENUM_USAGE, parent: *const NETRESOURCEW, depth: usize, out: &mut Vec<(String, String)>) {
        if depth > 3 || out.len() >= 40 {
            return;
        }
        let mut h = HANDLE::default();
        let rc = WNetOpenEnumW(scope, ty, usage, if parent.is_null() { None } else { Some(parent) }, &mut h);
        if rc.0 != 0 {
            return;
        }
        let mut buf = vec![0u64; 32 * 1024 / 8];
        'outer: loop {
            let mut count: u32 = u32::MAX;
            let mut size = (buf.len() * 8) as u32;
            let rc = WNetEnumResourceW(h, &mut count, buf.as_mut_ptr() as *mut core::ffi::c_void, &mut size);
            if rc.0 != 0 || count == 0 || count == u32::MAX {
                break;
            }
            let cap = (count as usize).min(buf.len() * 8 / std::mem::size_of::<NETRESOURCEW>());
            for idx in 0..cap {
                if out.len() >= 40 {
                    break 'outer;
                }
                // The item lives in `buf`, which stays alive for this call and
                // any recursive call below; strings are copied before `buf` drops.
                let nr = buf.as_ptr().add(idx * std::mem::size_of::<NETRESOURCEW>()) as *const NETRESOURCEW;
                let remote = wide_text((*nr).lpRemoteName.0 as *const u16);
                let comment = wide_text((*nr).lpComment.0 as *const u16);
                let d_usage = (*nr).dwUsage;
                let is_container = (d_usage & 2) != 0 && (d_usage & 1) == 0;
                if is_container && depth < 3 {
                    walk(scope, ty, WNET_OPEN_ENUM_USAGE(2 | 1), nr, depth + 1, out);
                } else if remote.starts_with("\\\\") {
                    let label = if comment.is_empty() { remote.clone() } else { comment };
                    out.push((label, remote));
                }
            }
        }
        let _ = WNetCloseEnum(h);
    }
    let mut out = Vec::new();
    unsafe {
        walk(
            NET_RESOURCE_SCOPE(2),
            NET_RESOURCE_TYPE(0),
            WNET_OPEN_ENUM_USAGE(2),
            std::ptr::null(),
            1,
            &mut out,
        );
    }
    out
}

fn net_error(code: u32) -> String {
    let msg = match code {
        5 => "Access is denied.",
        53 => "The network path was not found.",
        67 => "The network name cannot be found.",
        86 => "The password is not valid for this network share.",
        1203 => "No network provider accepted the path.",
        1219 => "The credentials conflict with an existing connection to this share.",
        1326 => "The user name or password is incorrect.",
        _ => "",
    };
    if msg.is_empty() {
        format!("Windows error {code}.")
    } else {
        format!("{msg} (Windows error {code})")
    }
}

/// Connect to a UNC share (`\\server\share`) with optional credentials, with
/// no drive letter. The password is used for this call only.
pub fn connect_unc(share: &str, user: &str, pass: &str) -> Result<String, String> {
    use windows::core::PCWSTR;
    use windows::Win32::NetworkManagement::WNet::{WNetAddConnection2W, NETRESOURCEW, RESOURCETYPE_DISK};
    let r = share.trim();
    if !r.starts_with("\\\\") {
        return Err("Enter a share path like \\\\server\\share.".into());
    }
    let parts: Vec<&str> = r[2..].split(['\\', '/']).filter(|s| !s.is_empty()).collect();
    if parts.len() < 2 {
        return Err("Enter a share path like \\\\server\\share.".into());
    }
    let remote_norm = format!("\\\\{}\\{}", parts[0], parts[1..].join("\\"));
    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    let remote_w = wide(&remote_norm);
    let user_w = if user.trim().is_empty() { Vec::new() } else { wide(user.trim()) };
    let pass_w = if pass.is_empty() { Vec::new() } else { wide(pass) };
    let mut nr = NETRESOURCEW::default();
    nr.dwType = RESOURCETYPE_DISK;
    nr.lpRemoteName = windows::core::PWSTR(remote_w.as_ptr() as *mut u16);
    let user_p = if user_w.is_empty() { PCWSTR::null() } else { PCWSTR(user_w.as_ptr()) };
    let pass_p = if pass_w.is_empty() { PCWSTR::null() } else { PCWSTR(pass_w.as_ptr()) };
    let rc = unsafe { WNetAddConnection2W(&nr, pass_p, user_p, windows::Win32::NetworkManagement::WNet::NET_CONNECT_FLAGS(0)) };
    if rc.0 != 0 {
        return Err(net_error(rc.0));
    }
    Ok(remote_norm)
}
