//! Phase 3 interactive UI model: overlay panels for Versions, Jobs, the
//! Delete Vault and Content search settings, plus the parser for the Phase 3
//! helper replies (`coredir.exe --stdio` commands and the panel's own
//! background requests share the same JSON lines).

use coredir_fs::recycle::BinEntry;
use coredir_ui::layout;
use coredir_ui::scene::{OverlayButtonView, OverlayInputView, OverlayRowView, OverlayView, Rect};
use coredir_ui::workspace::TextEdit;
use serde_json::{json, Value};
use std::path::Path;

pub const JOB_KINDS: [&str; 3] = ["mirror", "twoway", "backup"];

/// Control Panel pages the in-app launcher can open (D-111). Each item is
/// (label, file or folder, parameters). Files in System32 are resolved by
/// the app before ShellExecute.
pub const CONTROL_ITEMS: [(&str, &str, &str); 10] = [
    ("Control Panel home", "control.exe", ""),
    ("System", "control.exe", "/name Microsoft.System"),
    ("Programs and Features", "appwiz.cpl", ""),
    ("Device Manager", "devmgmt.msc", ""),
    ("Network connections", "ncpa.cpl", ""),
    ("Sound", "mmsys.cpl", ""),
    ("Power options", "powercfg.cpl", ""),
    ("Display", "desk.cpl", ""),
    ("Date and time", "timedate.cpl", ""),
    ("Windows Update", "ms-settings:windowsupdate", ""),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelKind {
    Versions,
    Jobs,
    Vault,
    Content,
    Updates,
    /// Batch rename panel (D-109).
    Rename,
    /// Settings window (Ctrl+, or the sidebar).
    Settings,
    /// File conflict dialog for copy, move and drop.
    Conflict,
    /// Running file operation dialog with Pause and Cancel.
    Progress,
    /// In-app Recycle Bin view: list, restore, delete forever, empty (D-111).
    RecycleBin,
    /// Home panel: Quick Access pins and recent folders (D-111).
    Home,
    /// Map network drive with optional SMB credentials (D-111).
    MapNetwork,
    /// In-app Control Panel launcher (D-111).
    ControlPanel,
    /// In-app Properties panel: details, folder size, SHA-256, unblock.
    Properties,
    /// Tags for the selected items (D-114).
    Tags,
    /// Saved tab and pane layouts (D-114).
    Workspaces,
    /// Staged files for a copy or move (D-114).
    Shelf,
    /// Built-in file converter (D-114).
    Convert,
    /// Folder summary grouped by type, date, size or first letter (D-114).
    GroupBy,
    /// Add files to or delete entries from a ZIP archive (D-114).
    ZipEdit,
    /// Network tree (containers and shares) (D-114).
    Network,
    /// UNC share credentials panel (D-114).
    Unc,
    /// Shell namespace launcher (D-114).
    ShellFolders,
}

impl PanelKind {
    pub fn parse(s: &str) -> Option<PanelKind> {
        match s.trim().to_ascii_lowercase().as_str() {
            "versions" | "version" => Some(PanelKind::Versions),
            "jobs" | "job" => Some(PanelKind::Jobs),
            "vault" => Some(PanelKind::Vault),
            "content" | "content-search" => Some(PanelKind::Content),
            "updates" | "update" => Some(PanelKind::Updates),
            "rename" | "batchrename" => Some(PanelKind::Rename),
            "settings" | "options" => Some(PanelKind::Settings),
            "recyclebin" | "recycle" | "bin" => Some(PanelKind::RecycleBin),
            "home" => Some(PanelKind::Home),
            "mapnetwork" | "map-network" | "mapdrive" | "networkdrive" => Some(PanelKind::MapNetwork),
            "controlpanel" | "control-panel" | "control" => Some(PanelKind::ControlPanel),
            "properties" | "property" | "props" => Some(PanelKind::Properties),
            "tags" | "tag" => Some(PanelKind::Tags),
            "workspaces" | "workspace" => Some(PanelKind::Workspaces),
            "shelf" | "staging" => Some(PanelKind::Shelf),
            "convert" | "converter" => Some(PanelKind::Convert),
            "groupby" | "group-by" | "group" | "groups" => Some(PanelKind::GroupBy),
            "zipedit" | "zip-edit" | "archiveedit" | "archive-edit" => Some(PanelKind::ZipEdit),
            "networktree" | "network-tree" | "nettree" | "network-panel" => Some(PanelKind::Network),
            "unc" | "sharelogin" | "unc-connect" => Some(PanelKind::Unc),
            "shellfolders" | "shell-folders" | "namespaces" | "shell" => Some(PanelKind::ShellFolders),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            PanelKind::Versions => "versions",
            PanelKind::Jobs => "jobs",
            PanelKind::Vault => "vault",
            PanelKind::Content => "content",
            PanelKind::Updates => "updates",
            PanelKind::Rename => "rename",
            PanelKind::Settings => "settings",
            PanelKind::Conflict => "conflict",
            PanelKind::Progress => "progress",
            PanelKind::RecycleBin => "recyclebin",
            PanelKind::Home => "home",
            PanelKind::MapNetwork => "mapnetwork",
            PanelKind::ControlPanel => "controlpanel",
            PanelKind::Properties => "properties",
            PanelKind::Tags => "tags",
            PanelKind::Workspaces => "workspaces",
            PanelKind::Shelf => "shelf",
            PanelKind::Convert => "convert",
            PanelKind::GroupBy => "groupby",
            PanelKind::ZipEdit => "zipedit",
            PanelKind::Network => "networktree",
            PanelKind::Unc => "unc",
            PanelKind::ShellFolders => "shellfolders",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ContentInfo {
    pub known: bool,
    pub docs: u64,
    pub text_bytes: u64,
    pub index_bytes: u64,
    pub folders: Vec<String>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VaultEntry {
    pub id: String,
    pub original: String,
    pub deleted_at: u64,
    pub size: u64,
}

#[derive(Clone, Debug, Default)]
pub struct VaultInfo {
    pub known: bool,
    pub enabled: bool,
    pub entries: Vec<VaultEntry>,
    pub bytes: u64,
    pub cap_bytes: u64,
    pub days: u32,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct JobRow {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub source: String,
    pub target: String,
    pub schedule: String,
    pub last: String,
}

#[derive(Clone, Debug, Default)]
pub struct JobsInfo {
    pub loaded: bool,
    pub jobs: Vec<JobRow>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VersionRow {
    pub id: u64,
    pub time: u64,
    pub size: u64,
}

#[derive(Clone, Debug, Default)]
pub struct VersionsInfo {
    pub loaded: bool,
    pub rows: Vec<VersionRow>,
    pub error: Option<String>,
}

/// Update state shown by the Updates panel (F12) and the sidebar row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateInfo {
    pub loaded: bool,
    pub busy: bool,
    /// idle, checking, up-to-date, available, downloading, ready, skipped, error,
    /// installing.
    pub status: String,
    pub current: String,
    pub version: String,
    pub notes: String,
    pub published: String,
    pub error: Option<String>,
    pub path: Option<String>,
}

impl Default for UpdateInfo {
    fn default() -> Self {
        Self {
            loaded: false,
            busy: false,
            status: "idle".into(),
            current: env!("CARGO_PKG_VERSION").into(),
            version: String::new(),
            notes: String::new(),
            published: String::new(),
            error: None,
            path: None,
        }
    }
}

impl UpdateInfo {
    /// Human status line for the panel.
    pub fn status_text(&self) -> &'static str {
        match self.status.as_str() {
            "checking" => "Checking for updates...",
            "up-to-date" => "Up to date",
            "available" => "Update available",
            "downloading" => "Downloading the update...",
            "ready" => "Ready to install",
            "skipped" => "Skipped for automatic checks",
            "error" => "Last check failed",
            "installing" => "Installing and restarting...",
            _ => "Not checked yet",
        }
    }
}

/// One open overlay panel.
#[derive(Clone, Debug)]
pub struct Panel {
    pub kind: PanelKind,
    pub sel: usize,
    /// Jobs form: focused input field (0 name, 1 source, 2 target).
    pub focus_row: Option<usize>,
    pub inputs: Vec<TextEdit>,
    pub kind_sel: usize,
    pub message: String,
    /// Armed two-click destructive action: `delete:<vault-id>` or `clear`.
    pub confirm: Option<String>,
    pub versions_path: String,
    /// Batch rename: folder and selected (name, is directory) pairs.
    pub rename_folder: String,
    pub rename_items: Vec<(String, bool)>,
    /// Settings panel: label and value rows filled by the app.
    pub settings_rows: Vec<(String, String)>,
    /// Conflict panel: names that already exist in the destination.
    pub conflict_names: Vec<String>,
    pub conflict_dest: String,
    pub conflict_cut: bool,
    /// Progress panel.
    pub progress_title: String,
    pub progress_current: String,
    pub progress_files_done: u64,
    pub progress_files_total: u64,
    pub progress_bytes_done: u64,
    pub progress_bytes_total: u64,
    pub progress_paused: bool,
    pub progress_canceling: bool,
    /// Properties panel: target path and label/value rows.
    pub prop_path: String,
    pub prop_rows: Vec<(String, String)>,
    /// Rows of the Tags, Workspaces, Shelf, GroupBy, ZipEdit, Network and
    /// ShellFolders panels (label, detail).
    pub extra_rows: Vec<(String, String)>,
    /// Context path (archive, UNC share) and mode/kind of an extra panel.
    pub extra_path: String,
    pub extra_mode: String,
}

impl Panel {
    pub fn jobs(name: &str, source: &str, target: &str) -> Self {
        Self {
            kind: PanelKind::Jobs,
            sel: 0,
            focus_row: Some(0),
            inputs: vec![TextEdit::new(name), TextEdit::new(source), TextEdit::new(target)],
            kind_sel: 0,
            message: String::new(),
            confirm: None,
            versions_path: String::new(),
            rename_folder: String::new(),
            rename_items: Vec::new(),
            settings_rows: Vec::new(),
            conflict_names: Vec::new(),
            conflict_dest: String::new(),
            conflict_cut: false,
            progress_title: String::new(),
            progress_current: String::new(),
            progress_files_done: 0,
            progress_files_total: 0,
            progress_bytes_done: 0,
            progress_bytes_total: 0,
            progress_paused: false,
            progress_canceling: false,
            prop_path: String::new(),
            prop_rows: Vec::new(),
            extra_rows: Vec::new(),
            extra_path: String::new(),
            extra_mode: String::new(),
        }
    }

    /// Batch rename panel: default pattern "{name}-{n}".
    pub fn rename(folder: &str, items: &[(String, bool)]) -> Self {
        Self {
            kind: PanelKind::Rename,
            sel: 0,
            focus_row: Some(0),
            inputs: vec![TextEdit::new("{name}-{n}")],
            kind_sel: 0,
            message: String::new(),
            confirm: None,
            versions_path: String::new(),
            rename_folder: folder.to_string(),
            rename_items: items.to_vec(),
            settings_rows: Vec::new(),
            conflict_names: Vec::new(),
            conflict_dest: String::new(),
            conflict_cut: false,
            progress_title: String::new(),
            progress_current: String::new(),
            progress_files_done: 0,
            progress_files_total: 0,
            progress_bytes_done: 0,
            progress_bytes_total: 0,
            progress_paused: false,
            progress_canceling: false,
            prop_path: String::new(),
            prop_rows: Vec::new(),
            extra_rows: Vec::new(),
            extra_path: String::new(),
            extra_mode: String::new(),
        }
    }

    pub fn new(kind: PanelKind) -> Self {
        Self {
            kind,
            sel: 0,
            focus_row: None,
            inputs: Vec::new(),
            kind_sel: 0,
            message: String::new(),
            confirm: None,
            versions_path: String::new(),
            rename_folder: String::new(),
            rename_items: Vec::new(),
            settings_rows: Vec::new(),
            conflict_names: Vec::new(),
            conflict_dest: String::new(),
            conflict_cut: false,
            progress_title: String::new(),
            progress_current: String::new(),
            progress_files_done: 0,
            progress_files_total: 0,
            progress_bytes_done: 0,
            progress_bytes_total: 0,
            progress_paused: false,
            progress_canceling: false,
            prop_path: String::new(),
            prop_rows: Vec::new(),
            extra_rows: Vec::new(),
            extra_path: String::new(),
            extra_mode: String::new(),
        }
    }
}

/// Follow-up requests the app sends after a reply changed data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FollowUp {
    VaultStatus,
    VersionsList,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct P3Outcome {
    pub changed: bool,
    pub vault_changed: bool,
    pub jobs_changed: bool,
    pub refresh_panes: bool,
    pub follow_up: Option<FollowUp>,
}

#[derive(Clone, Debug, Default)]
pub struct Ui3 {
    pub panel: Option<Panel>,
    pub content_enabled: bool,
    pub content: ContentInfo,
    pub vault: VaultInfo,
    pub jobs: JobsInfo,
    pub versions: VersionsInfo,
    pub update: UpdateInfo,
    /// Recycle Bin panel: entries read from the user's Recycle Bin folders.
    pub bin_entries: Vec<BinEntry>,
    /// Home panel rows: (label, detail, folder path).
    pub home_rows: Vec<(String, String, String)>,
    /// Last reply line that changed panel state (for tests and logging).
    pub last_reply: String,
}

/// Owned view of one panel, built from the state above; the app turns it
/// into scene items.
pub struct PanelView {
    pub kind: PanelKind,
    pub title: String,
    pub subtitle: String,
    pub rows: Vec<PanelRow>,
    pub buttons: Vec<PanelButton>,
    pub inputs: Vec<PanelInput>,
    pub message: Option<String>,
    pub footer: String,
    /// Progress bar fraction (0.0 - 1.0) for the file operation panel.
    pub progress: Option<f32>,
}

pub struct PanelRow {
    pub label: String,
    pub detail: String,
    pub selected: bool,
    pub header: bool,
}

pub struct PanelButton {
    pub label: String,
    pub primary: bool,
}

pub struct PanelInput {
    pub label: String,
    pub text: String,
    pub focused: bool,
}

pub struct PanelRects {
    pub panel: Rect,
    /// Index of the first row shown (the list scrolls to keep the selected row visible).
    pub first_row: usize,
    pub rows: Vec<Rect>,
    pub buttons: Vec<Rect>,
    pub inputs: Vec<Rect>,
}

fn v_str<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("")
}

fn v_u64(v: &Value, k: &str) -> u64 {
    v.get(k).and_then(|x| x.as_u64()).unwrap_or(0)
}

fn v_bool(v: &Value, k: &str) -> bool {
    v.get(k).and_then(|x| x.as_bool()).unwrap_or(false)
}

fn err_text(v: &Value) -> String {
    let e = v_str(v, "error");
    if e.is_empty() {
        "unknown error".to_string()
    } else {
        e.to_string()
    }
}

/// UTC time text `YYYY-MM-DD HH:MM`.
pub fn fmt_time(unix: u64) -> String {
    let days = (unix / 86_400) as i64;
    let rem = unix % 86_400;
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02} UTC", rem / 3600, (rem % 3600) / 60)
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn size_text(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if (bytes as f64) < KB * KB {
        format!("{:.1} KB", bytes as f64 / KB)
    } else if (bytes as f64) < KB * KB * KB {
        format!("{:.1} MB", bytes as f64 / (KB * KB))
    } else {
        format!("{:.2} GB", bytes as f64 / (KB * KB * KB))
    }
}

pub fn schedule_human(s: &str) -> String {
    let t = s.trim();
    if t.is_empty() || t == "off" {
        return "off".into();
    }
    if t == "change" {
        return "on change".into();
    }
    let parts: Vec<&str> = t.split_whitespace().collect();
    match parts.as_slice() {
        ["daily", time] => format!("daily {time} UTC"),
        ["weekly", d, time] => {
            let names = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
            let n: usize = d.parse().unwrap_or(0);
            let day = names.get(n.saturating_sub(1)).copied().unwrap_or("?");
            format!("weekly {day} {time} UTC")
        }
        _ => t.to_string(),
    }
}

/// Title of the window a file name belongs to.
pub fn base_name(path: &str) -> &str {
    Path::new(path).file_name().and_then(|s| s.to_str()).unwrap_or(path)
}

impl Ui3 {
    pub fn new() -> Self {
        Self {
            panel: None,
            content_enabled: true,
            ..Default::default()
        }
    }

    pub fn panel_kind(&self) -> Option<PanelKind> {
        self.panel.as_ref().map(|p| p.kind)
    }

    pub fn close_panel(&mut self) {
        self.panel = None;
    }

    fn set_message(&mut self, msg: String) {
        if let Some(p) = self.panel.as_mut() {
            p.message = msg;
        }
    }

    /// Apply one Phase 3 JSON reply line. Returns what the app must do next.
    pub fn apply_reply(&mut self, line: &str) -> P3Outcome {
        let mut out = P3Outcome::default();
        let Ok(v) = serde_json::from_str::<Value>(line.trim()) else {
            return out;
        };
        let kind = v_str(&v, "kind");
        let mode = v_str(&v, "mode");
        let ok = v.get("ok").and_then(|x| x.as_bool()).unwrap_or(true);
        match kind {
            "status" | "index" | "clear" | "error" => {
                // Content helper replies.
                if !ok {
                    let e = err_text(&v);
                    self.content.error = Some(e.clone());
                    self.set_message(format!("Content search error: {e}"));
                    out.changed = true;
                    return out;
                }
                if kind == "clear" {
                    self.content.known = true;
                    self.content.docs = 0;
                    self.content.text_bytes = 0;
                    self.content.index_bytes = 0;
                    self.content.folders.clear();
                    self.content.error = None;
                    self.set_message("Content index cleared.".into());
                } else {
                    self.content.known = true;
                    self.content.error = None;
                    self.content.docs = v_u64(&v, "docs");
                    self.content.text_bytes = v_u64(&v, "text_bytes");
                    self.content.index_bytes = v_u64(&v, "index_bytes");
                    if let Some(arr) = v.get("folders").and_then(|x| x.as_array()) {
                        self.content.folders = arr.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect();
                    }
                    if kind == "index" {
                        self.set_message(format!(
                            "Indexed {} document(s) ({} text).",
                            self.content.docs,
                            size_text(self.content.text_bytes)
                        ));
                    } else {
                        self.set_message(format!(
                            "{} document(s), index {}.",
                            self.content.docs,
                            size_text(self.content.index_bytes)
                        ));
                    }
                }
                out.changed = true;
                self.last_reply = line.trim().to_string();
            }
            "versions" => {
                let panel_versions = self.panel.as_ref().map(|p| p.kind) == Some(PanelKind::Versions);
                // A background scan error (or any versions reply while another
                // panel is open) must not overwrite that panel's text.
                if !ok && (mode == "scan" || !panel_versions) {
                    return out;
                }
                let quiet_scan = mode == "scan" && v_u64(&v, "saved") == 0 && !panel_versions;
                if !ok {
                    let e = err_text(&v);
                    self.versions.error = Some(e.clone());
                    self.set_message(format!("Versions error: {e}"));
                } else {
                    match mode {
                        "list" => {
                            let rows = v
                                .get("versions")
                                .and_then(|x| x.as_array())
                                .map(|a| {
                                    a.iter()
                                        .map(|x| VersionRow { id: v_u64(x, "id"), time: v_u64(x, "time"), size: v_u64(x, "size") })
                                        .collect()
                                })
                                .unwrap_or_default();
                            self.versions.error = None;
                            self.versions.loaded = true;
                            self.versions.rows = rows;
                            let n = self.versions.rows.len();
                            self.set_message(if n == 0 {
                                "No versions yet. Click Save now, or Watch folder to save changes automatically.".into()
                            } else {
                                format!("{n} version(s).")
                            });
                        }
                        "save" => {
                            let saved = v_bool(&v, "saved");
                            self.set_message(if saved { "Version saved.".into() } else { "No version saved (the file did not change since the last version).".into() });
                            out.follow_up = Some(FollowUp::VersionsList);
                        }
                        "restore" => {
                            self.set_message(format!("Restored version. The file now holds the old bytes ({}).", v_str(&v, "restored")));
                            out.refresh_panes = true;
                            out.follow_up = Some(FollowUp::VersionsList);
                        }
                        "compare" => {
                            self.set_message(format!("Comparison copy saved to {}.", v_str(&v, "copy")));
                        }
                        "watch" => {
                            self.set_message(format!(
                                "Folder is watched. Saved {} new version(s). It is checked every 20 seconds while the window is open.",
                                v_u64(&v, "saved")
                            ));
                        }
                        "scan" => {
                            let saved = v_u64(&v, "saved");
                            if panel_versions {
                                self.set_message(if saved == 0 {
                                    "Watched folders are up to date.".into()
                                } else {
                                    format!("Watched folders: saved {saved} new version(s).")
                                });
                            }
                        }
                        "prune" => {
                            self.set_message(format!("Removed {} old version(s).", v_u64(&v, "removed")));
                        }
                        "opt" => {
                            self.set_message("Versions option saved.".into());
                        }
                        _ => {
                            self.set_message("Versions updated.".into());
                        }
                    }
                }
                if let Some(p) = self.panel.as_mut() {
                    p.confirm = None;
                }
                out.changed = !quiet_scan;
                self.last_reply = line.trim().to_string();
            }
            "vault" => {
                if let Some(usage) = v.get("usage") {
                    self.vault.enabled = v_bool(usage, "enabled");
                    self.vault.bytes = v_u64(usage, "bytes");
                    self.vault.cap_bytes = v_u64(usage, "cap_bytes");
                    self.vault.days = v_u64(usage, "days") as u32;
                }
                if !ok {
                    let e = err_text(&v);
                    self.vault.error = Some(e.clone());
                    if self.panel.as_ref().map(|p| p.kind) == Some(PanelKind::Vault) {
                        if mode == "status" {
                            self.set_message(format!("Vault error: {e}"));
                        } else {
                            self.set_message(format!("Vault: {e}"));
                        }
                        out.changed = true;
                    }
                    self.last_reply = line.trim().to_string();
                    return out;
                }
                match mode {
                    "status" | "list" => {
                        let entries = v
                            .get("entries")
                            .and_then(|x| x.as_array())
                            .map(|a| {
                                a.iter()
                                    .map(|x| VaultEntry {
                                        id: v_str(x, "id").to_string(),
                                        original: v_str(x, "original").to_string(),
                                        deleted_at: v_u64(x, "deleted_at"),
                                        size: v_u64(x, "size"),
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        self.vault.known = true;
                        self.vault.error = None;
                        self.vault.entries = entries;
                        self.vault_changed_msg();
                        out.vault_changed = true;
                    }
                    "enable" => {
                        self.set_message(if self.vault.enabled { "Delete vault is on. Shift+Delete moves files here.".into() } else { "Delete vault is off.".into() });
                        out.vault_changed = true;
                    }
                    "add" => {
                        let added = v.get("added").and_then(|x| x.as_array()).cloned().unwrap_or_default();
                        let count = if added.is_empty() { v_u64(&v, "added_count") as usize } else { added.len() };
                        for a in &added {
                            self.vault.entries.push(VaultEntry {
                                id: v_str(a, "id").to_string(),
                                original: v_str(a, "original").to_string(),
                                deleted_at: 0,
                                size: v_u64(a, "size"),
                            });
                        }
                        self.set_message(format!("Moved {count} item(s) to the Delete Vault."));
                        self.vault.known = true;
                        out.vault_changed = true;
                        out.refresh_panes = true;
                        out.follow_up = Some(FollowUp::VaultStatus);
                    }
                    "restore" => {
                        self.set_message(format!("Restored to {}.", v_str(&v, "restored")));
                        out.vault_changed = true;
                        out.refresh_panes = true;
                        out.follow_up = Some(FollowUp::VaultStatus);
                    }
                    "delete" => {
                        self.set_message("Deleted forever.".into());
                        out.vault_changed = true;
                        out.follow_up = Some(FollowUp::VaultStatus);
                    }
                    "keep" => {
                        self.set_message("Kept 30 more days.".into());
                        out.vault_changed = true;
                        out.follow_up = Some(FollowUp::VaultStatus);
                    }
                    "purge" => {
                        let removed = v_u64(&v, "removed_expired") + v_u64(&v, "removed_cap");
                        if self.panel.as_ref().map(|p| p.kind) == Some(PanelKind::Vault) {
                            self.set_message(format!(
                                "Purged {} expired and {} over the cap; {} kept.",
                                v_u64(&v, "removed_expired"),
                                v_u64(&v, "removed_cap"),
                                v_u64(&v, "kept")
                            ));
                        }
                        if removed > 0 {
                            out.vault_changed = true;
                            out.follow_up = Some(FollowUp::VaultStatus);
                        }
                    }
                    "capture" => {
                        let captured = v_u64(&v, "captured");
                        if self.panel.as_ref().map(|p| p.kind) == Some(PanelKind::Vault) {
                            self.set_message(format!("Captured {captured} item(s) from the Recycle Bin."));
                        }
                        if captured > 0 {
                            out.vault_changed = true;
                            out.follow_up = Some(FollowUp::VaultStatus);
                        }
                    }
                    _ => {
                        self.set_message("Vault updated.".into());
                        out.vault_changed = true;
                        out.follow_up = Some(FollowUp::VaultStatus);
                    }
                }
                if let Some(p) = self.panel.as_mut() {
                    p.confirm = None;
                }
                out.changed = true;
                self.last_reply = line.trim().to_string();
            }
            "jobs" => {
                let run_result = mode == "run" && (v_bool(&v, "needs_confirm") || v.get("copied").is_some());
                if !ok && mode != "report" && !run_result {
                    let e = err_text(&v);
                    self.jobs.error = Some(e.clone());
                    if self.panel.as_ref().map(|p| p.kind) == Some(PanelKind::Jobs) {
                        self.set_message(format!("Job error: {e}"));
                        out.changed = true;
                    }
                    self.last_reply = line.trim().to_string();
                    return out;
                }
                match mode {
                    "list" => {
                        let old = self.jobs.jobs.clone();
                        let mut jobs: Vec<JobRow> = Vec::new();
                        if let Some(arr) = v.get("jobs").and_then(|x| x.as_array()) {
                            for j in arr {
                                let id = v_str(j, "id").to_string();
                                let last = old.iter().find(|o| o.id == id).map(|o| o.last.clone()).unwrap_or_default();
                                jobs.push(JobRow {
                                    id,
                                    name: v_str(j, "name").to_string(),
                                    kind: v_str(j, "kind").to_string(),
                                    source: v_str(j, "source").to_string(),
                                    target: v_str(j, "target").to_string(),
                                    schedule: v_str(j, "schedule").to_string(),
                                    last,
                                });
                            }
                        }
                        self.jobs.error = None;
                        self.jobs.loaded = true;
                        self.jobs.jobs = jobs;
                        let n = self.jobs.jobs.len();
                        if let Some(p) = self.panel.as_mut() {
                            if p.sel >= n {
                                p.sel = n.saturating_sub(1);
                            }
                        }
                        self.set_message(if n == 0 { "No jobs yet. Fill in the fields and click Add job.".into() } else { format!("{n} job(s).") });
                        out.jobs_changed = true;
                    }
                    "save" => {
                        if let Some(j) = v.get("job") {
                            let id = v_str(j, "id").to_string();
                            let mut row = JobRow {
                                id: id.clone(),
                                name: v_str(j, "name").to_string(),
                                kind: v_str(j, "kind").to_string(),
                                source: v_str(j, "source").to_string(),
                                target: v_str(j, "target").to_string(),
                                schedule: v_str(j, "schedule").to_string(),
                                last: String::new(),
                            };
                            if let Some(pos) = self.jobs.jobs.iter().position(|x| x.id == id) {
                                row.last.clone_from(&self.jobs.jobs[pos].last);
                                self.jobs.jobs[pos] = row;
                            } else {
                                self.jobs.jobs.push(row);
                            }
                            if let Some(p) = self.panel.as_mut() {
                                if p.sel >= self.jobs.jobs.len() {
                                    p.sel = self.jobs.jobs.len() - 1;
                                }
                                p.focus_row = None;
                            }
                            self.set_message(format!("Saved job {id} ({}).", v_str(j, "kind")));
                        }
                        out.jobs_changed = true;
                    }
                    "delete" => {
                        let id = v_str(&v, "id").to_string();
                        let before = self.jobs.jobs.len();
                        if !id.is_empty() {
                            self.jobs.jobs.retain(|j| j.id != id);
                        } else if let Some(p) = self.panel.as_ref() {
                            if let Some(j) = self.jobs.jobs.get(p.sel) {
                                let jid = j.id.clone();
                                self.jobs.jobs.retain(|x| x.id != jid);
                            }
                        }
                        if self.jobs.jobs.len() != before || v_bool(&v, "deleted") {
                            self.set_message("Job deleted.".into());
                        }
                        if let Some(p) = self.panel.as_mut() {
                            let n = self.jobs.jobs.len();
                            if p.sel >= n {
                                p.sel = n.saturating_sub(1);
                            }
                            p.confirm = None;
                        }
                        out.jobs_changed = true;
                    }
                    "run" | "report" => {
                        let id = v_str(&v, "id").to_string();
                        let needs_confirm = v_bool(&v, "needs_confirm");
                        let ok_run = v_bool(&v, "ok");
                        let summary = format!(
                            "copied {}, skipped {}, deleted {}, failed {} in {:.0} ms",
                            v_u64(&v, "copied"),
                            v_u64(&v, "skipped"),
                            v_u64(&v, "deleted"),
                            v_u64(&v, "failed"),
                            v.get("wall_ms").and_then(|x| x.as_f64()).or_else(|| v.get("ms").and_then(|x| x.as_f64())).unwrap_or(0.0)
                        );
                        if let Some(j) = self.jobs.jobs.iter_mut().find(|j| j.id == id) {
                            j.last = summary.clone();
                        }
                        if mode == "report" && !v_bool(&v, "found") {
                            self.set_message(format!("Job {id}: no report yet."));
                        } else if needs_confirm {
                            if let Some(p) = self.panel.as_mut() {
                                p.confirm = Some(format!("allow:{id}"));
                            }
                            self.set_message(format!(
                                "This run would delete more than 20% of the target. Nothing was deleted. Click Run now again to allow it ({}).",
                                summary
                            ));
                        } else {
                            if let Some(p) = self.panel.as_mut() {
                                p.confirm = None;
                            }
                            self.set_message(format!("Job {id} {}: {}.", if ok_run { "finished" } else { "stopped" }, summary));
                        }
                        out.jobs_changed = true;
                    }
                    "sched" => {
                        let id = v_str(&v, "id").to_string();
                        let sched = v_str(&v, "schedule").to_string();
                        if let Some(j) = self.jobs.jobs.iter_mut().find(|j| j.id == id) {
                            j.schedule = sched.clone();
                        }
                        self.set_message(format!("Schedule: {}.", schedule_human(&sched)));
                        out.jobs_changed = true;
                    }
                    _ => {
                        self.set_message("Jobs updated.".into());
                        out.jobs_changed = true;
                    }
                }
                out.changed = true;
                self.last_reply = line.trim().to_string();
            }
            "update" => {
                // Update check, download, skip or install reply (F12 panel).
                let panel_updates = self.panel_kind() == Some(PanelKind::Updates);
                self.update.busy = false;
                if !ok {
                    let e = err_text(&v);
                    self.update.error = Some(e.clone());
                    if mode != "check" || panel_updates || self.update.status == "checking" {
                        self.update.status = "error".into();
                    }
                    // Otherwise a quiet automatic check failed: keep the previous
                    // status, version and path; only the error is recorded.
                    if panel_updates {
                        self.set_message(format!("Update failed: {e}"));
                    }
                    out.changed = true;
                    self.last_reply = line.trim().to_string();
                    return out;
                }
                self.update.error = None;
                match mode {
                    "check" => {
                        self.update.loaded = true;
                        let cur = v_str(&v, "current");
                        if !cur.is_empty() {
                            self.update.current = cur.to_string();
                        }
                        let status = v_str(&v, "status");
                        match status {
                            "available" => {
                                self.update.status = "available".into();
                                self.update.version = v_str(&v, "version").to_string();
                                self.update.notes = v_str(&v, "notes").to_string();
                                self.update.published = v_str(&v, "published").to_string();
                                self.update.path = None;
                                let path = v_str(&v, "path");
                                if v_bool(&v, "ready") && !path.is_empty() {
                                    self.update.status = "ready".into();
                                    self.update.path = Some(path.to_string());
                                }
                                if panel_updates {
                                    let msg = if self.update.status == "ready" {
                                        format!(
                                            "CoreDir {} is downloaded. Click 'Restart and update' to install it.",
                                            self.update.version
                                        )
                                    } else {
                                        format!(
                                            "CoreDir {} is available (you have {}). Click 'Download and install'.",
                                            self.update.version, self.update.current
                                        )
                                    };
                                    self.set_message(msg);
                                }
                            }
                            "up-to-date" => {
                                self.update.status = "up-to-date".into();
                                self.update.version = v_str(&v, "version").to_string();
                                self.update.notes = v_str(&v, "notes").to_string();
                                self.update.published = v_str(&v, "published").to_string();
                                self.update.path = None;
                                if panel_updates {
                                    self.set_message(format!("CoreDir is up to date ({}).", self.update.current));
                                }
                            }
                            _ => {
                                // Automatic check: skipped or not due. Stay quiet.
                                let ver = v_str(&v, "version");
                                if !ver.is_empty() && self.update.version.is_empty() {
                                    self.update.version = ver.to_string();
                                }
                                if self.update.status == "checking" {
                                    self.update.status = "idle".into();
                                }
                            }
                        }
                    }
                    "download" => {
                        self.update.loaded = true;
                        self.update.status = "ready".into();
                        self.update.version = v_str(&v, "version").to_string();
                        self.update.notes = v_str(&v, "notes").to_string();
                        self.update.published = v_str(&v, "published").to_string();
                        let path = v_str(&v, "path");
                        if !path.is_empty() {
                            self.update.path = Some(path.to_string());
                        }
                        if panel_updates {
                            self.set_message(format!(
                                "CoreDir {} is downloaded and its checksum is verified. Click 'Restart and update' to install it.",
                                self.update.version
                            ));
                        }
                    }
                    "skip" => {
                        self.update.status = "skipped".into();
                        self.update.version = v_str(&v, "version").to_string();
                        if panel_updates {
                            self.set_message(format!(
                                "Version {} is skipped for automatic checks. 'Check now' still shows it.",
                                self.update.version
                            ));
                        }
                    }
                    "install" => {
                        self.update.status = "installing".into();
                        if panel_updates {
                            self.set_message("CoreDir closes now. The installer updates the files and starts the new version.".into());
                        }
                    }
                    _ => {}
                }
                out.changed = true;
                self.last_reply = line.trim().to_string();
            }
            _ => {}
        }
        out
    }

    fn vault_changed_msg(&mut self) {
        // Only fill in the default text; keep a specific message (for example
        // "Restored to ...") when the follow-up list refresh arrives.
        let show = self.panel.as_ref().map(|p| p.kind == PanelKind::Vault && p.message.is_empty()).unwrap_or(false);
        if show {
            let n = self.vault.entries.len();
            self.set_message(if n == 0 { "The vault is empty.".into() } else { format!("{n} item(s) in the Delete Vault.") });
        }
    }

    /// Build the panel view from the current state.
    pub fn build_view(&self) -> Option<PanelView> {
        let p = self.panel.as_ref()?;
        let msg = |m: &str| if m.is_empty() { None } else { Some(m.to_string()) };
        let shown = |kind: PanelKind, i: usize, text: &str| -> String {
            let secret = (kind == PanelKind::MapNetwork && i == 3) || (kind == PanelKind::Unc && i == 2);
            if secret && !text.is_empty() {
                "********".into()
            } else {
                text.to_string()
            }
        };
        match p.kind {
            PanelKind::Versions => {
                let path = p.versions_path.clone();
                let title = format!("Versions — {}", base_name(&path));
                let rows: Vec<PanelRow> = if !self.versions.loaded && self.versions.error.is_none() && !path.is_empty() {
                    vec![PanelRow { label: "Loading versions...".into(), detail: String::new(), selected: false, header: true }]
                } else if self.versions.rows.is_empty() {
                    Vec::new()
                } else {
                    self.versions
                        .rows
                        .iter()
                        .enumerate()
                        .map(|(i, v)| PanelRow {
                            label: format!("#{}  {}", v.id, fmt_time(v.time)),
                            detail: size_text(v.size),
                            selected: i == p.sel,
                            header: false,
                        })
                        .collect()
                };
                Some(PanelView {
                    progress: None,
                    kind: PanelKind::Versions,
                    title,
                    subtitle: path.clone(),
                    rows,
                    buttons: vec![
                        PanelButton { label: "Restore".into(), primary: true },
                        PanelButton { label: "Compare".into(), primary: false },
                        PanelButton { label: "Save now".into(), primary: false },
                        PanelButton { label: "Watch folder".into(), primary: false },
                        PanelButton { label: "Close".into(), primary: false },
                    ],
                    inputs: Vec::new(),
                    message: if p.message.is_empty() { None } else { Some(p.message.clone()) },
                    footer: "F9 Versions · Enter: Restore · Watch folder checks it every 20 s · Esc: close".into(),
                })
            }
            PanelKind::Jobs => {
                let mut rows: Vec<PanelRow> = Vec::new();
                if !self.jobs.loaded && self.jobs.error.is_none() {
                    rows.push(PanelRow { label: "Loading jobs...".into(), detail: String::new(), selected: false, header: true });
                } else if self.jobs.jobs.is_empty() {
                    rows.push(PanelRow { label: "No jobs yet. Fill in Name, Source and Target, then click Add job.".into(), detail: String::new(), selected: false, header: true });
                }
                for (i, j) in self.jobs.jobs.iter().enumerate() {
                    rows.push(PanelRow {
                        label: format!("{} [{}] · {}", j.name, j.kind, schedule_human(&j.schedule)),
                        detail: if j.last.is_empty() { format!("{} → {}", j.source, j.target) } else { j.last.clone() },
                        selected: i == p.sel,
                        header: false,
                    });
                }
                let labels = ["Name", "Source", "Target"];
                let inputs: Vec<PanelInput> = labels
                    .iter()
                    .enumerate()
                    .map(|(i, l)| PanelInput {
                        label: l.to_string(),
                        text: p.inputs.get(i).map(|e| e.text().to_string()).unwrap_or_default(),
                        focused: p.focus_row == Some(i),
                    })
                    .collect();
                Some(PanelView {
                    progress: None,
                    kind: PanelKind::Jobs,
                    title: "Jobs".into(),
                    subtitle: "Mirror, two-way sync and backup jobs · schedule times are UTC".into(),
                    rows,
                    buttons: vec![
                        PanelButton { label: "Add job".into(), primary: true },
                        PanelButton { label: format!("Kind: {}", JOB_KINDS[p.kind_sel.min(2)]), primary: false },
                        PanelButton { label: "Run now".into(), primary: false },
                        PanelButton { label: "Dry run".into(), primary: false },
                        PanelButton { label: "Delete".into(), primary: false },
                        PanelButton { label: "Schedule".into(), primary: false },
                        PanelButton { label: "Close".into(), primary: false },
                    ],
                    inputs,
                    message: if p.message.is_empty() { None } else { Some(p.message.clone()) },
                    footer: "Tab: next field · Enter: next field / Add job · Up/Down: select job · Esc: close".into(),
                })
            }
            PanelKind::Vault => {
                let v = &self.vault;
                let rows: Vec<PanelRow> = v
                    .entries
                    .iter()
                    .enumerate()
                    .map(|(i, e)| PanelRow {
                        label: e.original.clone(),
                        detail: format!("{} · {}", size_text(e.size), if e.deleted_at > 0 { fmt_time(e.deleted_at) } else { e.id.clone() }),
                        selected: i == p.sel,
                        header: false,
                    })
                    .collect();
                let subtitle = if v.known {
                    format!(
                        "{} · {} item(s) · {} / {} · kept {} day(s)",
                        if v.enabled { "On" } else { "Off" },
                        v.entries.len(),
                        size_text(v.bytes),
                        size_text(v.cap_bytes),
                        v.days
                    )
                } else {
                    "Loading...".into()
                };
                Some(PanelView {
                    progress: None,
                    kind: PanelKind::Vault,
                    title: "Delete Vault".into(),
                    subtitle,
                    rows,
                    buttons: vec![
                        PanelButton { label: if v.enabled { "Turn off".into() } else { "Turn on".into() }, primary: false },
                        PanelButton { label: "Restore".into(), primary: true },
                        PanelButton { label: "Keep 30 days".into(), primary: false },
                        PanelButton { label: "Delete forever".into(), primary: false },
                        PanelButton { label: "Purge".into(), primary: false },
                        PanelButton { label: "Capture bin".into(), primary: false },
                        PanelButton { label: "Close".into(), primary: false },
                    ],
                    inputs: Vec::new(),
                    message: if p.message.is_empty() {
                        if v.entries.is_empty() { Some("The vault is empty.".into()) } else { None }
                    } else {
                        msg(&p.message)
                    },
                    footer: "Shift+Delete moves selected files here · Up/Down: select · Esc: close".into(),
                })
            }
            PanelKind::Content => {
                let c = &self.content;
                let mut rows: Vec<PanelRow> = Vec::new();
                rows.push(PanelRow {
                    label: if self.content_enabled { "State: On" } else { "State: Off" }.into(),
                    detail: "content:<words> in the search box".into(),
                    selected: false,
                    header: false,
                });
                if c.known {
                    rows.push(PanelRow { label: "Documents".into(), detail: format!("{}", c.docs), selected: false, header: false });
                    rows.push(PanelRow {
                        label: "Index size".into(),
                        detail: if c.text_bytes > 0 {
                            format!("{} ({:.1}% of text)", size_text(c.index_bytes), c.index_bytes as f64 * 100.0 / c.text_bytes as f64)
                        } else {
                            size_text(c.index_bytes)
                        },
                        selected: false,
                        header: false,
                    });
                    rows.push(PanelRow { label: format!("Folders ({})", c.folders.len()), detail: String::new(), selected: false, header: true });
                    for f in &c.folders {
                        rows.push(PanelRow { label: f.clone(), detail: String::new(), selected: false, header: false });
                    }
                } else {
                    rows.push(PanelRow { label: "Loading content index status...".into(), detail: String::new(), selected: false, header: true });
                }
                Some(PanelView {
                    progress: None,
                    kind: PanelKind::Content,
                    title: "Content search".into(),
                    subtitle: "Search inside documents with content:<words> in the search box".into(),
                    rows,
                    buttons: vec![
                        PanelButton { label: if self.content_enabled { "Turn off".into() } else { "Turn on".into() }, primary: false },
                        PanelButton { label: "Index current folder".into(), primary: true },
                        PanelButton { label: "Refresh".into(), primary: false },
                        PanelButton { label: "Clear index".into(), primary: false },
                        PanelButton { label: "Close".into(), primary: false },
                    ],
                    inputs: Vec::new(),
                    message: if p.message.is_empty() { None } else { Some(p.message.clone()) },
                    footer: "F11 Content settings · clear removes the content index and folder list · Esc: close".into(),
                })
            }
            PanelKind::Rename => {
                let pattern = p.inputs.first().map(|e| e.text().to_string()).unwrap_or_default();
                let mut rows: Vec<PanelRow> = Vec::new();
                if p.rename_items.is_empty() {
                    rows.push(PanelRow { label: "Select one or more items, then open Batch rename.".into(), detail: String::new(), selected: false, header: true });
                } else {
                    match crate::tools::rename_plan(&p.rename_items, &pattern) {
                        Ok(plan) => {
                            for it in &plan {
                                rows.push(PanelRow {
                                    label: format!("{} \u{2192} {}", it.from, it.to),
                                    detail: if it.from == it.to { "unchanged".into() } else { String::new() },
                                    selected: false,
                                    header: false,
                                });
                            }
                        }
                        Err(e) => rows.push(PanelRow { label: format!("Pattern: {e}"), detail: String::new(), selected: false, header: true }),
                    }
                }
                Some(PanelView {
                    progress: None,
                    kind: PanelKind::Rename,
                    title: "Batch rename".into(),
                    subtitle: format!("{} item(s) in {}", p.rename_items.len(), base_name(&p.rename_folder)),
                    rows,
                    buttons: vec![
                        PanelButton { label: "Rename".into(), primary: true },
                        PanelButton { label: "Close".into(), primary: false },
                    ],
                    inputs: vec![PanelInput { label: "Pattern".into(), text: pattern, focused: true }],
                    message: if p.message.is_empty() { None } else { Some(p.message.clone()) },
                    footer: "Tokens: {name} {ext} {n} {n:03} {date} · Enter: rename · Esc: close".into(),
                })
            }
            PanelKind::Settings => {
                let rows: Vec<PanelRow> = if p.settings_rows.is_empty() {
                    vec![PanelRow { label: "Loading settings...".into(), detail: String::new(), selected: false, header: true }]
                } else {
                    p.settings_rows
                        .iter()
                        .map(|(label, detail)| PanelRow { label: label.clone(), detail: detail.clone(), selected: false, header: false })
                        .collect()
                };
                Some(PanelView {
                    progress: None,
                    kind: PanelKind::Settings,
                    title: "Settings".into(),
                    subtitle: "Folder options, view and file actions · changes are saved at once".into(),
                    rows,
                    buttons: vec![
                        PanelButton { label: "Theme".into(), primary: false },
                        PanelButton { label: "Default view".into(), primary: false },
                        PanelButton { label: "Folders first".into(), primary: false },
                        PanelButton { label: "Hidden items".into(), primary: false },
                        PanelButton { label: "Verify copies".into(), primary: false },
                        PanelButton { label: "Warm helper".into(), primary: false },
                        PanelButton { label: "Close".into(), primary: false },
                    ],
                    inputs: Vec::new(),
                    message: if p.message.is_empty() { None } else { Some(p.message.clone()) },
                    footer: "Ctrl+, Settings · each button changes and saves one setting · Esc: close".into(),
                })
            }
            PanelKind::Conflict => {
                let rows: Vec<PanelRow> = p
                    .conflict_names
                    .iter()
                    .take(14)
                    .map(|n| PanelRow { label: n.clone(), detail: "already exists".into(), selected: false, header: false })
                    .collect();
                Some(PanelView {
                    progress: None,
                    kind: PanelKind::Conflict,
                    title: "File conflict".into(),
                    subtitle: format!("{} item(s) already exist in {}", p.conflict_names.len(), p.conflict_dest),
                    rows,
                    buttons: vec![
                        PanelButton { label: "Replace".into(), primary: false },
                        PanelButton { label: "Skip".into(), primary: true },
                        PanelButton { label: "Keep both".into(), primary: false },
                        PanelButton { label: "Cancel".into(), primary: false },
                    ],
                    inputs: Vec::new(),
                    message: if p.message.is_empty() {
                        Some("Choose what to do with the existing item(s).".into())
                    } else {
                        Some(p.message.clone())
                    },
                    footer: "Replace: overwrite the existing item · Skip: keep it and skip this source · Keep both: give the new copy a new name · Esc: cancel".into(),
                })
            }
            PanelKind::Progress => {
                let frac = if p.progress_bytes_total > 0 {
                    p.progress_bytes_done as f32 / p.progress_bytes_total as f32
                } else if p.progress_files_total > 0 {
                    p.progress_files_done as f32 / p.progress_files_total as f32
                } else {
                    0.0
                };
                let frac = frac.clamp(0.0, 1.0);
                let current = if p.progress_current.is_empty() {
                    if p.progress_canceling { "Canceling...".to_string() } else { "Preparing...".to_string() }
                } else {
                    p.progress_current.clone()
                };
                let rows = vec![
                    PanelRow { label: current, detail: String::new(), selected: false, header: false },
                    PanelRow {
                        label: format!("{} of {} files", p.progress_files_done, p.progress_files_total),
                        detail: format!("{} of {}", size_text(p.progress_bytes_done), size_text(p.progress_bytes_total)),
                        selected: false,
                        header: false,
                    },
                    PanelRow {
                        label: if p.progress_paused { "Paused".into() } else { "Working...".into() },
                        detail: format!("{:.0}%", frac * 100.0),
                        selected: false,
                        header: false,
                    },
                ];
                Some(PanelView {
                    progress: Some(frac),
                    kind: PanelKind::Progress,
                    title: "File operation".into(),
                    subtitle: if p.progress_title.is_empty() { "Working on the selected items".into() } else { p.progress_title.clone() },
                    rows,
                    buttons: vec![
                        PanelButton { label: if p.progress_paused { "Resume".into() } else { "Pause".into() }, primary: false },
                        PanelButton { label: "Cancel".into(), primary: false },
                    ],
                    inputs: Vec::new(),
                    message: None,
                    footer: "Pause stops at the next file · Cancel stops after the current file · the window stays open".into(),
                })
            }
            PanelKind::RecycleBin => {
                let total: u64 = self.bin_entries.iter().map(|e| e.size).sum();
                let mut rows: Vec<PanelRow> = Vec::new();
                if self.bin_entries.is_empty() {
                    rows.push(PanelRow { label: "The Recycle Bin is empty.".into(), detail: String::new(), selected: false, header: true });
                }
                for (i, e) in self.bin_entries.iter().enumerate() {
                    let deleted = if e.deleted > 0 {
                        (e.deleted / 10_000_000).saturating_sub(11_644_473_600)
                    } else {
                        0
                    };
                    rows.push(PanelRow {
                        label: e.name.clone(),
                        detail: format!(
                            "{} \u{00B7} {} \u{00B7} {}{}",
                            e.original,
                            size_text(e.size),
                            fmt_time(deleted),
                            if e.is_dir { " \u{00B7} folder" } else { "" }
                        ),
                        selected: i == p.sel,
                        header: false,
                    });
                }
                Some(PanelView {
                    progress: None,
                    kind: PanelKind::RecycleBin,
                    title: "Recycle Bin".into(),
                    subtitle: format!("{} item(s) \u{00B7} {}", self.bin_entries.len(), size_text(total)),
                    rows,
                    buttons: vec![
                        PanelButton { label: "Restore".into(), primary: true },
                        PanelButton { label: "Delete forever".into(), primary: false },
                        PanelButton { label: "Empty Recycle Bin".into(), primary: false },
                        PanelButton { label: "Refresh".into(), primary: false },
                        PanelButton { label: "Close".into(), primary: false },
                    ],
                    inputs: Vec::new(),
                    message: if p.message.is_empty() { None } else { Some(p.message.clone()) },
                    footer: "Restore puts the item back in its original folder \u{00B7} Delete forever and Empty ask a second time \u{00B7} Esc: close".into(),
                })
            }
            PanelKind::Home => {
                let mut rows: Vec<PanelRow> = self
                    .home_rows
                    .iter()
                    .enumerate()
                    .map(|(i, (label, detail, _))| PanelRow { label: label.clone(), detail: detail.clone(), selected: i == p.sel, header: false })
                    .collect();
                if rows.is_empty() {
                    rows.push(PanelRow { label: "No recent folders yet. Open or pin a folder first.".into(), detail: String::new(), selected: false, header: true });
                }
                Some(PanelView {
                    progress: None,
                    kind: PanelKind::Home,
                    title: "Home".into(),
                    subtitle: "Quick Access pins and recent folders".into(),
                    rows,
                    buttons: vec![
                        PanelButton { label: "Open".into(), primary: true },
                        PanelButton { label: "Refresh".into(), primary: false },
                        PanelButton { label: "Close".into(), primary: false },
                    ],
                    inputs: Vec::new(),
                    message: if p.message.is_empty() { None } else { Some(p.message.clone()) },
                    footer: "Up/Down: select \u{00B7} Enter: open the selected folder \u{00B7} Esc: close".into(),
                })
            }
            PanelKind::MapNetwork => {
                let labels = ["Drive letter", "Share path", "User name (optional)", "Password (optional)"];
                let inputs: Vec<PanelInput> = labels
                    .iter()
                    .enumerate()
                    .map(|(i, l)| PanelInput {
                        label: l.to_string(),
                        text: shown(PanelKind::MapNetwork, i, &p.inputs.get(i).map(|e| e.text().to_string()).unwrap_or_default()),
                        focused: p.focus_row == Some(i),
                    })
                    .collect();
                Some(PanelView {
                    progress: None,
                    kind: PanelKind::MapNetwork,
                    title: "Map network drive".into(),
                    subtitle: "Connect a shared folder with your Windows credentials".into(),
                    rows: Vec::new(),
                    buttons: vec![
                        PanelButton { label: "Connect".into(), primary: true },
                        PanelButton { label: "Disconnect".into(), primary: false },
                        PanelButton { label: "Close".into(), primary: false },
                    ],
                    inputs,
                    message: if p.message.is_empty() {
                        Some("Drive: Z: \u{00B7} Share: \\\\server\\share \u{00B7} Add a user name and password when the server asks for them. The password is kept in memory only.".into())
                    } else {
                        Some(p.message.clone())
                    },
                    footer: "Tab: next field \u{00B7} Enter: next field / Connect on the last field \u{00B7} Esc: close".into(),
                })
            }
            PanelKind::Properties => {
                let rows: Vec<PanelRow> = if p.prop_rows.is_empty() {
                    vec![PanelRow { label: "Select a file or folder to see its properties.".into(), detail: String::new(), selected: false, header: true }]
                } else {
                    p.prop_rows
                        .iter()
                        .map(|(label, detail)| PanelRow { label: label.clone(), detail: detail.clone(), selected: false, header: false })
                        .collect()
                };
                Some(PanelView {
                    progress: None,
                    kind: PanelKind::Properties,
                    title: "Properties".into(),
                    subtitle: "File or folder details · SHA-256 · unblock".into(),
                    rows,
                    buttons: vec![
                        PanelButton { label: "Windows Properties".into(), primary: false },
                        PanelButton { label: "Copy path".into(), primary: false },
                        PanelButton { label: "Unblock".into(), primary: false },
                        PanelButton { label: "Close".into(), primary: false },
                    ],
                    inputs: Vec::new(),
                    message: if p.message.is_empty() { None } else { Some(p.message.clone()) },
                    footer: "Windows Properties opens the system dialog · Copy path copies the full path · Unblock removes the download mark · Esc: close".into(),
                })
            }
            PanelKind::Tags | PanelKind::Workspaces | PanelKind::Shelf | PanelKind::Convert | PanelKind::GroupBy | PanelKind::ZipEdit | PanelKind::Network | PanelKind::Unc | PanelKind::ShellFolders => {
                let (title, subtitle, buttons, input_labels, footer): (&str, String, Vec<PanelButton>, Vec<&str>, &str) = match p.kind {
                    PanelKind::Tags => (
                        "Tags",
                        "Tags for the selected files and folders".into(),
                        vec![
                            PanelButton { label: "Add".into(), primary: true },
                            PanelButton { label: "Remove".into(), primary: false },
                            PanelButton { label: "Clear".into(), primary: false },
                            PanelButton { label: "Close".into(), primary: false },
                        ],
                        vec!["Tags (comma separated)"],
                        "Add: add these tags to the selection · Remove: remove them · Clear: remove all tags",
                    ),
                    PanelKind::Workspaces => (
                        "Workspaces",
                        "Saved tabs, folders, views and sort order".into(),
                        vec![
                            PanelButton { label: "Save".into(), primary: true },
                            PanelButton { label: "Open".into(), primary: false },
                            PanelButton { label: "Delete".into(), primary: false },
                            PanelButton { label: "Close".into(), primary: false },
                        ],
                        vec!["Workspace name"],
                        "Save stores the current tabs and panes · Open restores the selected workspace",
                    ),
                    PanelKind::Shelf => (
                        "Shelf",
                        "Staged files for a later copy or move".into(),
                        vec![
                            PanelButton { label: "Add selected".into(), primary: true },
                            PanelButton { label: "Copy here".into(), primary: false },
                            PanelButton { label: "Move here".into(), primary: false },
                            PanelButton { label: "Remove".into(), primary: false },
                            PanelButton { label: "Clear".into(), primary: false },
                            PanelButton { label: "Close".into(), primary: false },
                        ],
                        Vec::new(),
                        "Add selected stages files · Copy here / Move here puts them in the current folder",
                    ),
                    PanelKind::Convert => (
                        "Convert file",
                        format!("Built-in formats: {}", crate::extras::supported_formats().join(", ")),
                        vec![
                            PanelButton { label: "Convert".into(), primary: true },
                            PanelButton { label: "Close".into(), primary: false },
                        ],
                        vec!["Source file", "Output format", "Output file (blank = beside source)"],
                        "Images convert through the built-in image library · text: txt, md, html",
                    ),
                    PanelKind::GroupBy => (
                        "Group by",
                        format!("Current folder grouped by {}", if p.extra_mode.is_empty() { "type" } else { &p.extra_mode }),
                        vec![
                            PanelButton { label: "By type".into(), primary: false },
                            PanelButton { label: "By date".into(), primary: false },
                            PanelButton { label: "By size".into(), primary: false },
                            PanelButton { label: "By first letter".into(), primary: false },
                            PanelButton { label: "Close".into(), primary: false },
                        ],
                        Vec::new(),
                        "Click a grouping to recount the current folder · Esc: close",
                    ),
                    PanelKind::ZipEdit => (
                        "Edit archive",
                        if p.extra_path.is_empty() { "Open a ZIP archive first".into() } else { p.extra_path.clone() },
                        vec![
                            PanelButton { label: "Add".into(), primary: true },
                            PanelButton { label: "Delete selected".into(), primary: false },
                            PanelButton { label: "Refresh".into(), primary: false },
                            PanelButton { label: "Close".into(), primary: false },
                        ],
                        vec!["Local file or folder to add", "Entry name (blank = file name)"],
                        "Add writes a new archive copy with the item · Delete selected removes the selected entry",
                    ),
                    PanelKind::Network => (
                        "Network",
                        "Containers and shares listed by Windows".into(),
                        vec![
                            PanelButton { label: "Open".into(), primary: true },
                            PanelButton { label: "UNC connect...".into(), primary: false },
                            PanelButton { label: "Refresh".into(), primary: false },
                            PanelButton { label: "Close".into(), primary: false },
                        ],
                        Vec::new(),
                        "Up/Down: select · Enter: open the share · UNC connect saves credentials for a network share path",
                    ),
                    PanelKind::Unc => (
                        "Connect to network share",
                        "Save SMB credentials for a UNC path (no drive letter)".into(),
                        vec![
                            PanelButton { label: "Connect".into(), primary: true },
                            PanelButton { label: "Close".into(), primary: false },
                        ],
                        vec!["Share path (like //server/share)", "User name (optional)", "Password (optional)"],
                        "Tab: next field · Enter: next field / Connect · password is used once and not stored",
                    ),
                    PanelKind::ShellFolders | _ => (
                        "Shell folders",
                        "Open Windows shell namespaces".into(),
                        vec![
                            PanelButton { label: "Open".into(), primary: true },
                            PanelButton { label: "Close".into(), primary: false },
                        ],
                        Vec::new(),
                        "Enter opens the selected shell folder · Esc: close",
                    ),
                };
                let rows: Vec<PanelRow> = if p.extra_rows.is_empty() {
                    vec![PanelRow { label: "No rows.".into(), detail: String::new(), selected: false, header: true }]
                } else {
                    p.extra_rows
                        .iter()
                        .enumerate()
                        .map(|(i, (label, detail))| PanelRow { label: label.clone(), detail: detail.clone(), selected: i == p.sel, header: false })
                        .collect()
                };
                let inputs: Vec<PanelInput> = input_labels
                    .iter()
                    .enumerate()
                    .map(|(i, l)| PanelInput {
                        label: (*l).to_string(),
                        text: shown(p.kind, i, &p.inputs.get(i).map(|e| e.text().to_string()).unwrap_or_default()),
                        focused: p.focus_row == Some(i),
                    })
                    .collect();
                Some(PanelView {
                    progress: None,
                    kind: p.kind,
                    title: title.into(),
                    subtitle,
                    rows,
                    buttons,
                    inputs,
                    message: if p.message.is_empty() { None } else { Some(p.message.clone()) },
                    footer: footer.into(),
                })
            }
            PanelKind::ControlPanel => {
                let rows: Vec<PanelRow> = CONTROL_ITEMS
                    .iter()
                    .enumerate()
                    .map(|(i, (label, file, params))| PanelRow {
                        label: (*label).to_string(),
                        detail: if params.is_empty() { (*file).to_string() } else { format!("{file} {params}") },
                        selected: i == p.sel,
                        header: false,
                    })
                    .collect();
                Some(PanelView {
                    progress: None,
                    kind: PanelKind::ControlPanel,
                    title: "Control Panel".into(),
                    subtitle: "Open a Windows Control Panel page from CoreDir".into(),
                    rows,
                    buttons: vec![
                        PanelButton { label: "Open".into(), primary: true },
                        PanelButton { label: "Close".into(), primary: false },
                    ],
                    inputs: Vec::new(),
                    message: if p.message.is_empty() { None } else { Some(p.message.clone()) },
                    footer: "Up/Down: select \u{00B7} Enter: open the selected page \u{00B7} Esc: close".into(),
                })
            }
            PanelKind::Updates => {
                let u = &self.update;
                let mut rows: Vec<PanelRow> = vec![
                    PanelRow { label: "Current version".into(), detail: u.current.clone(), selected: false, header: false },
                    PanelRow { label: "Status".into(), detail: u.status_text().into(), selected: false, header: false },
                ];
                if !u.version.is_empty() {
                    rows.push(PanelRow { label: "Latest version".into(), detail: u.version.clone(), selected: false, header: false });
                }
                if !u.published.is_empty() {
                    rows.push(PanelRow { label: "Published".into(), detail: u.published.clone(), selected: false, header: false });
                }
                if let Some(err) = &u.error {
                    rows.push(PanelRow { label: "Error".into(), detail: err.clone(), selected: false, header: false });
                }
                if let Some(path) = &u.path {
                    rows.push(PanelRow { label: "Installer".into(), detail: path.clone(), selected: false, header: false });
                }
                if !u.notes.is_empty() {
                    rows.push(PanelRow { label: "Release notes".into(), detail: String::new(), selected: false, header: true });
                    for line in u.notes.lines().take(12) {
                        rows.push(PanelRow { label: line.to_string(), detail: String::new(), selected: false, header: false });
                    }
                }
                let primary_label = match u.status.as_str() {
                    "available" => "Download and install",
                    "ready" => "Restart and update",
                    "downloading" => "Downloading...",
                    "checking" => "Checking...",
                    _ => "Check for updates",
                };
                Some(PanelView {
                    progress: None,
                    kind: PanelKind::Updates,
                    title: "Updates".into(),
                    subtitle: format!("CoreDir {} · automatic check once a day · updates come from GitHub Releases", u.current),
                    rows,
                    buttons: vec![
                        PanelButton { label: "Check now".into(), primary: false },
                        PanelButton { label: primary_label.into(), primary: true },
                        PanelButton { label: "Skip version".into(), primary: false },
                        PanelButton { label: "Close".into(), primary: false },
                    ],
                    inputs: Vec::new(),
                    message: if p.message.is_empty() { None } else { Some(p.message.clone()) },
                    footer: "F12 Updates · the installer is checked with SHA-256 · 'Restart and update' closes CoreDir, installs and opens the new version · Esc: close".into(),
                })
            }
        }
    }

    /// Build the scene overlay view (called with owned row/button/input
    /// buffers that outlive the scene build).
    pub fn panel_json(&self) -> String {
        let Some(p) = self.panel.as_ref() else {
            return "null".into();
        };
        let view = self.build_view();
        let rows: Vec<String> = view.as_ref().map(|v| v.rows.iter().map(|r| r.label.clone()).collect()).unwrap_or_default();
        let details: Vec<String> = view.as_ref().map(|v| v.rows.iter().map(|r| r.detail.clone()).collect()).unwrap_or_default();
        let buttons: Vec<String> = view.as_ref().map(|v| v.buttons.iter().map(|b| b.label.clone()).collect()).unwrap_or_default();
        let fields: Vec<String> = p
            .inputs
            .iter()
            .enumerate()
            .map(|(i, e)| {
                if (p.kind == PanelKind::MapNetwork && i == 3) || (p.kind == PanelKind::Unc && i == 2) {
                    if e.text().is_empty() { String::new() } else { "********".to_string() }
                } else {
                    e.text().to_string()
                }
            })
            .collect();
        json!({
            "kind": p.kind.name(),
            "selected": p.sel,
            "focus_field": p.focus_row,
            "fields": fields,
            "kind_sel": JOB_KINDS[p.kind_sel.min(2)],
            "title": view.as_ref().map(|v| v.title.clone()).unwrap_or_default(),
            "rows": rows,
            "details": details,
            "buttons": buttons,
            "message": p.message,
            "confirm": p.confirm,
            "versions_path": p.versions_path,
        })
        .to_string()
    }
}

/// Panel rects in DIPs; rows are capped to those that fit in the rows area.
pub fn panel_rects(view: &PanelView, view_w: f32, view_h: f32) -> PanelRects {
    let r = layout::overlay_rect(view_w, view_h);
    let n_inputs = view.inputs.len();
    let area = layout::overlay_rows_rect(r, n_inputs);
    let fit = (((area.b - area.t).max(0.0)) / layout::OVERLAY_ROW_H).floor() as usize;
    let n_rows = view.rows.len().min(fit);
    let sel = view.rows.iter().position(|row| row.selected).unwrap_or(0);
    let first_row = if fit > 0 && sel >= fit { sel + 1 - fit } else { 0 };
    let rows: Vec<Rect> = (0..n_rows).map(|i| layout::overlay_row_rect(r, n_inputs, i)).collect();
    let inputs: Vec<Rect> = (0..n_inputs).map(|i| layout::overlay_input_rect(r, i)).collect();
    let buttons = layout::overlay_button_rects(r, view.buttons.len());
    PanelRects { panel: r, first_row, rows, buttons, inputs }
}

/// Scene overlay view borrowing the buffers created by `overlay_view`.
pub fn overlay_view<'a>(
    view: &'a PanelView,
    rects: &PanelRects,
    rows: &'a [OverlayRowView<'a>],
    buttons: &'a [OverlayButtonView<'a>],
    inputs: &'a [OverlayInputView<'a>],
) -> OverlayView<'a> {
    OverlayView {
        rect: rects.panel,
        title: &view.title,
        subtitle: &view.subtitle,
        rows,
        buttons,
        inputs,
        message: view.message.as_deref(),
        footer: &view.footer,
        progress: view.progress,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_and_size_text() {
        assert_eq!(fmt_time(0), "1970-01-01 00:00 UTC");
        assert_eq!(fmt_time(1_800_000_000), "2027-01-15 08:00 UTC");
        assert_eq!(fmt_time(20_818 * 86_400 + 3 * 3600 + 25 * 60), "2026-12-31 03:25 UTC");
        assert_eq!(size_text(512), "512 B");
        assert_eq!(size_text(2048), "2.0 KB");
        assert_eq!(size_text(5 * 1024 * 1024), "5.0 MB");
        assert_eq!(schedule_human("daily 02:00"), "daily 02:00 UTC");
        assert_eq!(schedule_human("weekly 1 02:00"), "weekly Mon 02:00 UTC");
        assert_eq!(schedule_human("change"), "on change");
    }

    #[test]
    fn vault_and_content_replies_update_state() {
        let mut ui = Ui3::new();
        ui.panel = Some(Panel::new(PanelKind::Vault));
        let out = ui.apply_reply(
            r#"{"kind":"vault","mode":"status","ok":true,"entries":[{"id":"v000001","original":"D:\\a.txt","deleted_at":1800000000,"size":120,"sha256":"x","source":"shift_delete","keep_until":0}],"usage":{"entries":1,"bytes":120,"cap_bytes":1048576,"enabled":true,"days":30}}"#,
        );
        assert!(out.vault_changed && out.changed);
        assert!(ui.vault.enabled);
        assert_eq!(ui.vault.entries.len(), 1);
        assert_eq!(ui.vault.entries[0].original, "D:\\a.txt");
        let view = ui.build_view().unwrap();
        assert_eq!(view.kind, PanelKind::Vault);
        assert_eq!(view.rows.len(), 1);
        assert!(view.buttons[0].label == "Turn off");
        assert_eq!(view.buttons.len(), 7);

        // Add reply appends the new entry and asks for a status refresh.
        let out = ui.apply_reply(r#"{"kind":"vault","mode":"add","ok":true,"added":[{"id":"v000002","original":"D:\\b.txt","size":5}],"usage":{"entries":2,"bytes":125,"cap_bytes":1048576,"enabled":true,"days":30}}"#);
        assert_eq!(out.follow_up, Some(FollowUp::VaultStatus));
        assert!(out.refresh_panes);
        assert_eq!(ui.vault.entries.len(), 2);
        assert!(ui.panel.as_ref().unwrap().message.contains("Moved 1 item"));

        // Delete forever sends a status refresh after a reply.
        let out = ui.apply_reply(r#"{"kind":"vault","mode":"delete","ok":true,"deleted":true,"usage":{"entries":1,"bytes":5,"cap_bytes":1048576,"enabled":true,"days":30}}"#);
        assert_eq!(out.follow_up, Some(FollowUp::VaultStatus));

        // Disabled / off reply.
        let out = ui.apply_reply(r#"{"kind":"vault","mode":"enable","ok":true,"usage":{"entries":1,"bytes":5,"cap_bytes":1048576,"enabled":false,"days":30}}"#);
        assert!(out.vault_changed);
        assert!(!ui.vault.enabled);
        assert!(ui.build_view().unwrap().buttons[0].label == "Turn on");

        // Content status, index and clear replies.
        ui.panel = Some(Panel::new(PanelKind::Content));
        let out = ui.apply_reply(r#"{"kind":"status","ok":true,"docs":100000,"text_bytes":90000000,"index_bytes":6480000,"ratio":0.072,"folders":["D:\\docs"],"watching":true,"updates":0,"idle_ms":600000}"#);
        assert!(out.changed);
        assert_eq!(ui.content.docs, 100000);
        assert_eq!(ui.content.folders, vec!["D:\\docs".to_string()]);
        let view = ui.build_view().unwrap();
        assert!(view.rows.iter().any(|r| r.label == "Documents" && r.detail == "100000"));
        assert!(view.buttons.iter().any(|b| b.label == "Clear index"));
        let out = ui.apply_reply(r#"{"kind":"clear","ok":true}"#);
        assert!(out.changed);
        assert_eq!(ui.content.docs, 0);
        assert!(ui.content.folders.is_empty());
        assert!(ui.panel.as_ref().unwrap().message.contains("cleared"));
        let out = ui.apply_reply(r#"{"kind":"index","ok":false,"error":"folder not found: X"}"#);
        assert!(out.changed);
        assert!(ui.panel.as_ref().unwrap().message.contains("folder not found"));
    }

    #[test]
    fn jobs_and_versions_replies_update_state() {
        let mut ui = Ui3::new();
        ui.panel = Some(Panel::jobs("", "D:\\src", ""));
        let out = ui.apply_reply(r#"{"kind":"jobs","mode":"list","ok":true,"jobs":[{"id":"job-1","name":"Daily","kind":"mirror","source":"D:\\src","target":"E:\\tgt","target_volume":"","verify":false,"schedule":"off"}]}"#);
        assert!(out.jobs_changed);
        assert_eq!(ui.jobs.jobs.len(), 1);
        assert_eq!(ui.jobs.jobs[0].schedule, "off");
        let view = ui.build_view().unwrap();
        assert_eq!(view.inputs.len(), 3);
        assert_eq!(view.inputs[1].text, "D:\\src");
        assert_eq!(view.buttons.len(), 7);
        assert!(view.buttons[1].label == "Kind: mirror");

        // Save reply appends the job and clears form focus.
        let out = ui.apply_reply(r#"{"kind":"jobs","mode":"save","ok":true,"job":{"id":"job-2","name":"Backup","kind":"backup","source":"D:\\a","target":"E:\\b","verify":false,"schedule":"daily 02:00"}}"#);
        assert!(out.jobs_changed);
        assert_eq!(ui.jobs.jobs.len(), 2);
        assert!(ui.jobs.jobs[1].schedule == "daily 02:00");
        assert_eq!(ui.panel.as_ref().unwrap().focus_row, None);

        // Run needing confirmation arms `allow:<id>`.
        let out = ui.apply_reply(r#"{"kind":"jobs","mode":"run","ok":false,"id":"job-1","needs_confirm":true,"copied":0,"skipped":0,"deleted":0,"failed":0,"ms":3,"wall_ms":4.5}"#);
        assert!(out.jobs_changed);
        assert_eq!(ui.panel.as_ref().unwrap().confirm.as_deref(), Some("allow:job-1"));
        assert!(ui.panel.as_ref().unwrap().message.contains("more than 20%"));

        // Normal run reply updates the last summary.
        let out = ui.apply_reply(r#"{"kind":"jobs","mode":"run","ok":true,"id":"job-1","needs_confirm":false,"copied":2,"skipped":3,"deleted":0,"failed":0,"ms":11,"wall_ms":12.0}"#);
        assert!(out.jobs_changed);
        assert!(ui.jobs.jobs[0].last.contains("copied 2"));
        assert_eq!(ui.panel.as_ref().unwrap().confirm, None);

        // Schedule update.
        let out = ui.apply_reply(r#"{"kind":"jobs","mode":"sched","ok":true,"id":"job-1","schedule":"change"}"#);
        assert!(out.jobs_changed);
        assert_eq!(ui.jobs.jobs[0].schedule, "change");
        assert!(ui.panel.as_ref().unwrap().message.contains("on change"));

        // Delete removes the job.
        let out = ui.apply_reply(r#"{"kind":"jobs","mode":"delete","ok":true,"deleted":true}"#);
        assert!(out.jobs_changed);
        assert_eq!(ui.jobs.jobs.len(), 1);

        // Versions.
        ui.panel = Some(Panel::new(PanelKind::Versions));
        ui.panel.as_mut().unwrap().versions_path = "D:\\doc.txt".into();
        let out = ui.apply_reply(r#"{"kind":"versions","mode":"list","ok":true,"versions":[{"id":12,"time":1800000000,"size":2048}]}"#);
        assert!(out.changed);
        assert_eq!(ui.versions.rows.len(), 1);
        let view = ui.build_view().unwrap();
        assert!(view.title.contains("doc.txt"));
        assert!(view.rows[0].label.contains("#12"));
        let out = ui.apply_reply(r#"{"kind":"versions","mode":"save","ok":true,"saved":true,"id":13}"#);
        assert!(out.changed);
        assert!(ui.panel.as_ref().unwrap().message.contains("Version saved"));
        let out = ui.apply_reply(r#"{"kind":"versions","mode":"restore","ok":true,"restored":"D:\\doc.txt"}"#);
        assert!(out.refresh_panes);
    }

    #[test]
    fn panel_rects_fit_rows_and_buttons_inside_the_panel() {
        let mut ui = Ui3::new();
        ui.panel = Some(Panel::jobs("", "", ""));
        ui.jobs.jobs = (0..40)
            .map(|i| JobRow { id: format!("job-{i}"), name: format!("Job {i}"), kind: "mirror".into(), source: "D:\\a".into(), target: "E:\\b".into(), schedule: "off".into(), last: String::new() })
            .collect();
        let view = ui.build_view().unwrap();
        let rects = panel_rects(&view, 1600.0, 1000.0);
        assert!(rects.panel.l >= 0.0 && rects.panel.r <= 1600.0);
        assert!(!rects.rows.is_empty() && rects.rows.len() < 40, "rows must be capped");
        let last = *rects.rows.last().unwrap();
        assert!(last.b <= rects.panel.b - 114.0 + 0.5, "rows stay above the message area");
        assert_eq!(rects.buttons.len(), 7);
        for b in &rects.buttons {
            assert!(b.l >= rects.panel.l && b.r <= rects.panel.r, "button inside panel");
        }
        assert_eq!(rects.inputs.len(), 3);
        // Narrow window clamps the panel inside the view.
        let small = panel_rects(&view, 640.0, 480.0);
        assert!(small.panel.l >= 0.0 && small.panel.r <= 640.0 && small.panel.t >= 0.0 && small.panel.b <= 480.0);
    }

    #[test]
    fn update_replies_fill_the_panel() {
        let mut ui = Ui3::new();
        assert_eq!(PanelKind::parse("updates"), Some(PanelKind::Updates));
        assert_eq!(PanelKind::parse("update"), Some(PanelKind::Updates));
        // A quiet automatic failure keeps the state idle.
        let _ = ui.apply_reply(r#"{"kind":"update","mode":"check","ok":false,"error":"offline"}"#);
        assert_eq!(ui.update.status, "idle");
        ui.panel = Some(Panel::new(PanelKind::Updates));
        assert_eq!(ui.panel_kind(), Some(PanelKind::Updates));
        let out = ui.apply_reply(
            r#"{"kind":"update","mode":"check","ok":true,"status":"available","version":"0.2.0","url":"https://example.com/x.exe","sha256":"ab","notes":"Faster\nSecond line","published":"2026-12-31","current":"0.1.0","ready":false,"path":null}"#,
        );
        assert!(out.changed);
        assert_eq!(ui.update.status, "available");
        assert_eq!(ui.update.version, "0.2.0");
        let view = ui.build_view().unwrap();
        assert_eq!(view.kind, PanelKind::Updates);
        assert_eq!(view.buttons.len(), 4);
        assert_eq!(view.buttons[1].label, "Download and install");
        assert!(view.rows.iter().any(|r| r.label == "Status" && r.detail == "Update available"));
        assert!(view.rows.iter().any(|r| r.label == "Latest version" && r.detail == "0.2.0"));
        assert!(view.rows.iter().any(|r| r.label == "Faster"));
        assert!(ui.panel.as_ref().unwrap().message.contains("0.2.0 is available"));

        // Download reply -> ready to install.
        let out = ui.apply_reply(
            r#"{"kind":"update","mode":"download","ok":true,"status":"ready","version":"0.2.0","path":"C:\\u\\CoreDirSetup-0.2.0.exe"}"#,
        );
        assert!(out.changed);
        assert_eq!(ui.update.status, "ready");
        assert_eq!(ui.build_view().unwrap().buttons[1].label, "Restart and update");

        // Skip reply.
        let _ = ui.apply_reply(r#"{"kind":"update","mode":"skip","ok":true,"status":"skipped","version":"0.2.0"}"#);
        assert_eq!(ui.update.status, "skipped");

        // A check that finds the downloaded installer again switches to ready.
        let _ = ui.apply_reply(
            r#"{"kind":"update","mode":"check","ok":true,"status":"available","version":"0.2.0","ready":true,"path":"C:\\u\\CoreDirSetup-0.2.0.exe","current":"0.1.0"}"#,
        );
        assert_eq!(ui.update.status, "ready");

        // While the panel is open, an error is shown in its message.
        let _ = ui.apply_reply(r#"{"kind":"update","mode":"check","ok":false,"error":"HTTP status 404"}"#);
        assert_eq!(ui.update.status, "error");
        assert!(ui.panel.as_ref().unwrap().message.contains("HTTP status 404"));
        assert!(ui.build_view().unwrap().rows.iter().any(|r| r.label == "Status" && r.detail == "Last check failed"));

        // Install reply moves to the installing state; up-to-date clears the path.
        let _ = ui.apply_reply(r#"{"kind":"update","mode":"install","ok":true,"status":"installing","path":"C:\\u\\CoreDirSetup-0.2.0.exe"}"#);
        assert_eq!(ui.update.status, "installing");
        let _ = ui.apply_reply(r#"{"kind":"update","mode":"check","ok":true,"status":"up-to-date","version":"0.1.0","current":"0.1.0","ready":false,"path":null}"#);
        assert_eq!(ui.update.status, "up-to-date");
        assert!(ui.update.path.is_none());
        assert!(ui.panel.as_ref().unwrap().message.contains("up to date"));

        // A quiet automatic failure with the panel closed keeps a known offer.
        ui.panel = None;
        ui.update.status = "available".into();
        ui.update.version = "0.2.0".into();
        ui.update.error = None;
        let _ = ui.apply_reply(r#"{"kind":"update","mode":"check","ok":false,"error":"offline"}"#);
        assert_eq!(ui.update.status, "available");
        assert_eq!(ui.update.version, "0.2.0");
        assert_eq!(ui.update.error.as_deref(), Some("offline"));
    }
    #[test]
    fn settings_conflict_and_progress_views() {
        assert_eq!(PanelKind::parse("settings"), Some(PanelKind::Settings));
        assert_eq!(PanelKind::parse("options"), Some(PanelKind::Settings));
        assert_eq!(PanelKind::parse("conflict"), None);

        let mut ui = Ui3::new();
        let mut p = Panel::new(PanelKind::Settings);
        p.settings_rows = vec![("Theme".into(), "System (follows Windows)".into()), ("Folders first".into(), "On".into())];
        ui.panel = Some(p);
        let v = ui.build_view().expect("settings view");
        assert_eq!(v.kind, PanelKind::Settings);
        assert_eq!(v.rows.len(), 2);
        assert_eq!(v.rows[0].detail, "System (follows Windows)");
        assert_eq!(v.buttons.len(), 7);
        assert!(v.buttons.iter().any(|b| b.label == "Close"));
        assert!(v.progress.is_none());

        // File conflict dialog: names, safe default button and 4 choices.
        let mut p = Panel::new(PanelKind::Conflict);
        p.conflict_names = vec!["a.txt".into(), "b.txt".into()];
        p.conflict_dest = "D:\\dest".into();
        ui.panel = Some(p);
        let v = ui.build_view().expect("conflict view");
        assert_eq!(v.kind, PanelKind::Conflict);
        assert_eq!(v.rows.len(), 2);
        assert!(v.rows[0].detail.contains("already exists"));
        let labels: Vec<&str> = v.buttons.iter().map(|b| b.label.as_str()).collect();
        assert_eq!(labels, vec!["Replace", "Skip", "Keep both", "Cancel"]);
        assert!(v.buttons[1].primary, "Skip is the safe default");

        // Progress dialog: percent, current file, counts, Pause/Resume.
        let mut p = Panel::new(PanelKind::Progress);
        p.progress_title = "Copying 2 items".into();
        p.progress_current = "D:\\data\\big.bin".into();
        p.progress_files_done = 1;
        p.progress_files_total = 4;
        p.progress_bytes_done = 512;
        p.progress_bytes_total = 1024;
        ui.panel = Some(p);
        let v = ui.build_view().expect("progress view");
        assert_eq!(v.kind, PanelKind::Progress);
        assert_eq!(v.progress, Some(0.5));
        assert_eq!(v.buttons[0].label, "Pause");
        assert_eq!(v.buttons[1].label, "Cancel");
        assert!(v.rows.iter().any(|r| r.label == "D:\\data\\big.bin"));
        assert!(v.rows.iter().any(|r| r.label == "1 of 4 files"));
        assert!(v.rows.iter().any(|r| r.detail.contains("512 B")));
        assert!(v.rows.iter().any(|r| r.detail == "50%"));
        if let Some(panel) = ui.panel.as_mut() {
            panel.progress_paused = true;
                    }
        let v = ui.build_view().expect("paused progress view");
        assert_eq!(v.buttons[0].label, "Resume");
    }

    #[test]
    fn password_fields_are_masked_in_the_panel_view() {
        let mut ui = Ui3::new();
        let mut p = Panel::new(PanelKind::Unc);
        p.inputs = vec![TextEdit::new("srv/share"), TextEdit::new("user"), TextEdit::new("secretpw")];
        ui.panel = Some(p);
        let view = ui.build_view().unwrap();
        assert_eq!(view.inputs[0].text, "srv/share");
        assert_eq!(view.inputs[2].text, "********");
        let mut p = Panel::new(PanelKind::MapNetwork);
        p.inputs = vec![TextEdit::new("Z:"), TextEdit::new("share"), TextEdit::new("user"), TextEdit::new("secretpw")];
        ui.panel = Some(p);
        let view = ui.build_view().unwrap();
        assert_eq!(view.inputs[3].text, "********");
        assert!(!format!("{:?}", ui.panel_json()).contains("secretpw"));
    }
}
