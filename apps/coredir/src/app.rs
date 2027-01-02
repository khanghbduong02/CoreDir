//! Window shell, panes, tabs, sidebar, address bar, file lists and message
//! handling for CoreDir Phase 1C.
//!
//! First frame: the window is shown and painted with GDI at once. A worker
//! thread creates the Direct2D/DirectWrite factory and HWND render target
//! (about 140 ms cold on the test PC) and hands it to this thread; the next
//! frame is painted with Direct2D. Folder reads and sorts run on the
//! `coredir-fs` worker pool (I/O completion ports) and report back through a
//! posted message; the UI thread never waits on the disk. Settings, the crash
//! notice and the sidebar data (known folders and drives) load on a second
//! worker thread.
//!
//! Each pane owns one list (`ListState`: the row arena of the active tab) and
//! a tab strip. A tab keeps only its folder, sort order, scroll position,
//! title and history; switching tabs re-uses the loaded list when the folder
//! and sort match, otherwise the pane reads the folder again.

use crate::instance::COPYDATA_MAGIC;
use crate::preview::{self, PreviewEvent, PreviewReply, PreviewState, Tag};
use crate::phase3::{self, P3Cmd, P3State};
use crate::search::{self, IndexReport, SearchDone, SearchJob, SearchStore, SuggestionKind, WorkerEvent};
use crate::shellglue::{
    self, IconDone, IconJob, MenuCmd, MenuWorker, HANG_SLEEP_MS, MENU_TIMEOUT_MS, TEST20_HANDLERS,
};
use coredir_core::crash::{self, CrashNotice};
use coredir_core::settings::{self, Settings, ThemeSetting, ViewSetting};
use coredir_core::path::trim_folder;
use coredir_core::validate;
use coredir_core::{RowArena, SortKey, SortSpec};
use coredir_fs::listing::{ListDone, ListPool, ListRequest};
use coredir_index::ScanOptions;
use coredir_fs::ops::{self, ConflictPolicy, OpControl, OpOptions, OpOutcome, OpProgress};
use coredir_fs::to_full_path_utf16;
use coredir_ui::columns::{ColId, ColumnLayout};
use coredir_ui::icons::{IconCache, IconImage, IconKey, ICON_CACHE_CAP_BYTES};
use coredir_ui::ease;
use coredir_ui::theme;
use coredir_ui::views::{self, ViewMode};
use coredir_ui::d2d::{self, D2dInit, D2dJob, D2dRenderer, SendInit, SendJob};
use coredir_ui::format::{fmt_filetime, fmt_size, fmt_type};
use coredir_ui::gdi::{GdiRenderer, TextMeasure};
use coredir_ui::layout::{
    self, address_box, content_top, search_box, visible_rows_in, Crumb, PaneLayout, TabBox, NOTICE_H,
    PAD, ROW_H, SUGGESTION_ROW_H,
};
use coredir_ui::list::{KeepSel, ListState, LoadState, Nav};
use coredir_ui::scene::{
    AddressEditView, AddressView, Content, CrumbView, ListView, MillerColView, MillerView, OverlayButtonView,
    OverlayInputView, OverlayRowView, PaneView, Rect, PreviewView, RenameView, Scene, SceneInput, SearchView,
    SidebarRowView, SidebarView, TabView,
};
use coredir_ui::sidebar::{Sidebar, SidebarData, SidebarPin, SidebarRow, SidebarRowKind, SidebarVaultEntry};
use crate::extras;
use crate::share;
use crate::tools;
use coredir_ui::sys::{load_sidebar_data, process_memory};
use coredir_ui::theme::Tokens;
use coredir_ui::window;
use coredir_ui::workspace::{AddressEdit, Recent, Tab, Tabs, TextEdit};
use std::collections::{HashMap, HashSet, VecDeque};
use crate::ui3;
use crate::ui3::{FollowUp, Panel, PanelKind, Ui3};
use crate::update::{self, UpdateCmd};
use std::fmt::Write as _;
use std::io::{BufRead as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, PAINTSTRUCT};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::Controls::SetScrollInfo;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, RegisterHotKey, ReleaseCapture, SetCapture, SetFocus, UnregisterHotKey, VK_A, VK_BACK, VK_H, VK_CONTROL, VK_D, VK_DELETE,
    VK_DOWN, VK_END, VK_ESCAPE, VK_F2, VK_F4, VK_F5, VK_F8, VK_HOME, VK_L, VK_LEFT, VK_MENU,
    VK_NEXT, VK_PRIOR, VK_R, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_T, VK_TAB, VK_UP, VK_W,
};
use windows::Win32::UI::Shell::{
    DragAcceptFiles, DragFinish, DragQueryFileW, DragQueryPoint, ShellExecuteExW, ShellExecuteW, HDROP,
    SHELLEXECUTEINFOW, SEE_MASK_INVOKEIDLIST,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, GetScrollInfo,
    GetWindowLongPtrW, KillTimer, PostMessageW, PostQuitMessage, SetTimer,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage, GWLP_USERDATA,
    MSG, SB_BOTTOM, SB_LINEDOWN, SB_LINEUP, SB_PAGEDOWN, SB_PAGEUP, SB_THUMBPOSITION,
    SB_THUMBTRACK, SB_TOP, SB_VERT, SCROLLINFO, SIF_DISABLENOSCROLL, SIF_PAGE, SIF_POS, SIF_RANGE,
    SIF_TRACKPOS, SWP_NOACTIVATE, SWP_NOZORDER, SW_SHOW, SW_SHOWNOACTIVATE, SW_SHOWNORMAL, WM_APP,
    WM_CAPTURECHANGED, WM_CHAR, WM_CLOSE, WM_COPYDATA, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND,
    WM_HOTKEY, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_DROPFILES, WM_MOUSEWHEEL, WM_PAINT, WM_RBUTTONUP, WM_SETTINGCHANGE, WM_SIZE, WM_TIMER, WM_VSCROLL,
};

pub const WM_APP_BACKEND: u32 = WM_APP + 1;
pub const WM_APP_SETTINGS: u32 = WM_APP + 2;
pub const WM_APP_LIST: u32 = WM_APP + 6;
pub const WM_APP_CMD: u32 = WM_APP + 7;
pub const WM_APP_ICONS: u32 = WM_APP + 8;
pub const WM_APP_MENU: u32 = WM_APP + 9;
pub const WM_APP_OPS: u32 = WM_APP + 10;
/// Preview helper replies (search uses WM_APP + 11).
pub const WM_APP_PREVIEW: u32 = WM_APP + 12;
/// Archive extraction worker done (Phase 2D).
pub const WM_APP_ARCHIVE: u32 = WM_APP + 14;
/// Update worker replied with a JSON line (Phase 4 / D-108).
pub const WM_APP_UPDATE: u32 = WM_APP + 17;
pub const WM_APP_SHARE: u32 = WM_APP + 18;
/// Network share scan finished (runs on a worker thread because discovery can block).
pub const WM_APP_NETWORK: u32 = WM_APP + 19;
/// Timer that catches a hung shell menu handler (1.9 s).
const MENU_TIMER_ID: usize = 1;
/// Timer for the search-as-you-type debounce (30 ms after the last key).
const SEARCH_TIMER_ID: usize = 2;
/// Timer that steps the theme cross-fade in the interactive window.
const THEME_TIMER_ID: usize = 3;
/// Timer for the address-bar folder completion debounce (30 ms).
const ADDRESS_TIMER_ID: usize = 4;
/// Timer period of the theme cross-fade (about 60 fps).
const THEME_TIMER_MS: u32 = 15;
/// Duration of the theme cross-fade on F7 or a Windows theme change.
const THEME_FADE_MS: f32 = 200.0;
/// `WM_MOUSELEAVE`: the pointer left the client area (WindowsAndMessaging
/// has only the non-client variant; the value is 0x02A3).
const WM_MOUSELEAVE: u32 = 0x02A3;
/// Global hotkey id: open CoreDir.
const HOTKEY_ID: i32 = 1;
/// Global hotkey id: Quick Find (focus the search box of the focused pane).
const QUICK_FIND_HOTKEY_ID: i32 = 2;
/// Default keyboard shortcuts (raw virtual-key codes).
const VK_C_KEY: u32 = 0x43;
const VK_E_KEY: u32 = 0x45;
const VK_F_KEY: u32 = 0x46;
const VK_P_KEY: u32 = 0x50;
const VK_F3_KEY: u32 = 0x72;
const VK_V_KEY: u32 = 0x56;
const VK_X_KEY: u32 = 0x58;
const VK_Y_KEY: u32 = 0x59;
const VK_Z_KEY: u32 = 0x5A;
const VK_N_KEY: u32 = 0x4E;
const VK_F6_KEY: u32 = 0x75;
/// F7: switch between the light and dark theme in the open window.
const VK_F7_KEY: u32 = 0x76;
/// F9: Versions panel; F10: Jobs window; F11: Content search settings.
const VK_F9_KEY: u32 = 0x78;
const VK_F10_KEY: u32 = 0x79;
const VK_F11_KEY: u32 = 0x7A;
const VK_F12_KEY: u32 = 0x7B;
/// Timer that runs the Jobs scheduler (interactive window, once a second).
const SCHED_TIMER_ID: usize = 5;
const SCHED_TIMER_MS: u32 = 1000;
/// Timer that refreshes the progress dialog while a file operation runs.
const OP_TIMER_ID: usize = 6;
const OP_TIMER_MS: u32 = 60;
/// Comma key (Ctrl+, opens Settings).
const VK_COMMA_KEY: u32 = 0xBC;

/// Message from a `change` schedule watcher thread.
enum SchedMsg {
    Changed(String),
}
/// `WM_SIZE` wParam value.
/// Work sent to the update worker thread.
enum UpdateJob {
    Check { manifest: String, force: bool },
    Download { manifest: String },
}

const SIZE_MINIMIZED: usize = 1;
/// Mouse travel (DIPs) before a press turns into a marquee drag or a tab drag.
const DRAG_THRESHOLD: f32 = 4.0;
/// Rows scrolled per mouse wheel notch.
const WHEEL_ROWS: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Interactive,
    Bench,
    Stdio,
}

pub struct RunOptions {
    pub mode: Mode,
    pub folder: Option<String>,
    pub t_start: Instant,
    pub tracing: bool,
    pub trace_file: Option<PathBuf>,
    pub roaming_dir: Option<PathBuf>,
    pub local_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Quit,
    Status,
    Resize(i32, i32),
    Dismiss,
    Open(String),
    Scroll(usize),
    Sort(SortKey, bool),
    Folders(bool),
    // Phase 1C
    TabNew,
    TabDup,
    TabClose,
    TabNext,
    TabPrev,
    TabSelect(usize),
    TabMove(usize, usize),
    /// `None` = enter tab rename edit mode; `Some(text)` = commit the title.
    TabRename(Option<String>),
    PaneToggle,
    PaneOn,
    PaneOff,
    PaneLeft,
    PaneRight,
    NavBack,
    NavForward,
    NavUp,
    Refresh,
    /// `None` = toggle; `Some(true/false)` = show/hide.
    Sidebar(Option<bool>),
    /// Enter address bar edit mode (same as Ctrl+L).
    AddressEdit,
    /// Simulated typing in the address bar: type the text, then let the
    /// 30 ms debounce ask the name index for folder matches (D-097).
    AddrType(String),
    // Phase 1D / 1E / 1F
    View(ViewMode),
    IconsFlood(usize),
    MenuTest20,
    MenuReal,
    MenuHang,
    Theme(ThemeSetting),
    Set(String, String),
    Columns(ColumnCmd),
    /// `None` = start the in-place rename editor on the focused row;
    /// `Some(name)` = rename the focused row to `name` on disk.
    RenameRow(Option<String>),
    NewFolder,
    NewFile,
    Properties,
    OpenNew,
    CopySel,
    CutSel,
    Paste,
    DeleteSel,
    Undo,
    Redo,
    OpCopy { dest: String, sources: Vec<String> },
    OpMove { dest: String, sources: Vec<String> },
    OpRecycle(String),
    OpUndo,
    OpRedo,
    OpStatus,
    Pause(bool),
    CancelOp,
    ContextMenu,
    // Phase 2B
    /// Set the search box text and run the query now (empty = close search).
    Search(String),
    /// Simulated typing: insert the text character by character, then let the
    /// 30 ms debounce run the query.
    SearchType(String),
    SearchPin,
    SearchUnpin,
    SearchClearHistory,
    /// Index health and disk-use report (D-097).
    IndexStatus,
    /// Rebuild all index snapshots or one volume (D-097).
    IndexRebuild(Option<String>),
    // Phase 2C
    Preview(PreviewCmd),
    /// `next`, `prev` or a 1-based page number.
    PreviewPage(String),
    // Phase 2D
    /// Extract the current archive folder: `selected` = only selected rows.
    Extract { dest: String, selected: bool },
    /// Extract the current archive folder into a folder next to the archive
    /// file (the same action as the archive right-click menu).
    ExtractDefault { selected: bool },
    ExtractCancel,
    /// Password for the next archive read/extract, kept in memory only.
    ArchivePass(String),
    /// Extract one entry of the current archive folder to the private temp folder.
    OpenEntry(String),
    // Phase 3: content search, versions, delete vault, sync/backup jobs.
    Phase3(P3Cmd),
    // Phase 3 interactive UI (D-103).
    /// `PANEL <versions|jobs|vault|content>` or `PANEL close`.
    Panel(Option<String>),
    /// Click a panel button by index (same path as a mouse click).
    PanelClick(usize),
    /// Set one Jobs form field (`PANELFIELD <n>|<text>`).
    PanelField(usize, String),
    /// Select the row with this index in the open panel (`PANELROW <n>`).
    PanelRow(usize),
    /// Shift+Delete: move selected files to the Delete Vault.
    ShiftDelete,
    /// Select the row with this name in the focused list.
    Select(String),
    /// Open a terminal in the focused folder (Ctrl+Alt+T).
    Terminal,
    /// Copy the full path(s) of the selected items (Ctrl+Shift+C).
    CopyPath,
    /// Copy the selected items in the same folder as "<name> - Copy" (Ctrl+Shift+D).
    Duplicate,
    /// Update check, download or skip (the Updates panel uses the same worker).
    Update(UpdateCmd),
    // D-109: File Explorer gaps.
    /// Show/hide hidden and system items: None = toggle, Some = explicit.
    Hidden(Option<bool>),
    /// Create a new item type in the focused folder (tools::NEW_KINDS keys).
    New(String),
    /// Batch rename the selected items with a pattern (all or nothing).
    BatchRename(String),
    /// Compress the selection (or the whole folder) to a ZIP beside it.
    Compress { selected: bool },
    // D-114: tags, shelf, workspaces, converter, grouping, ZIP edit, network.
    Tag(String),
    Shelf(String),
    Workspace(String),
    Convert(String),
    GroupBy(String),
    ZipEdit(String),
    NetTree,
    UncCmd(String),
    /// Open the Windows Share sheet for the selected files.
    Share,
    /// Show the "Open with" dialog for the focused item.
    OpenWith,
    /// Pin/unpin the focused folder in Quick Access: None = toggle.
    Pin(Option<bool>),
    /// Copy dropped paths into a folder (drag and drop in, helper DROP).
    Drop { dest: String, sources: Vec<String> },
    /// Resolve the open file conflict dialog: replace, skip, rename or cancel.
    Conflict(String),
    /// Test hook: build the shell drag data object for the selection.
    DragData,
}

/// Sub-command of helper `PREVIEW`.
#[derive(Debug, Clone, PartialEq)]
pub enum PreviewCmd {
    Toggle,
    On,
    Off,
    Path(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ColumnCmd {
    Set(ColId, f32),
    Move(usize, usize),
    Fit(ColId),
    Reset,
}

fn parse_view(s: &str) -> Option<ViewMode> {
    match s.to_ascii_lowercase().as_str() {
        "details" => Some(ViewMode::Details),
        "list" => Some(ViewMode::List),
        "tiles" => Some(ViewMode::Tiles),
        "grid" => Some(ViewMode::Grid),
        "columns" => Some(ViewMode::Columns),
        _ => None,
    }
}

fn parse_theme(s: &str) -> Option<ThemeSetting> {
    match s.to_ascii_lowercase().as_str() {
        "system" => Some(ThemeSetting::System),
        "light" => Some(ThemeSetting::Light),
        "dark" => Some(ThemeSetting::Dark),
        _ => None,
    }
}

fn split_pipe_paths(rest: &str) -> Option<(String, Vec<String>)> {
    let parts: Vec<String> = rest.split('|').map(|p| p.trim().to_string()).collect();
    if parts.len() < 2 || parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    let dest = parts[0].clone();
    let sources = parts[1..].to_vec();
    Some((dest, sources))
}

pub fn parse_command(line: &str) -> Option<Command> {
    let line = line.trim();
    if line.is_empty() {
        return None;
    }
    let (verb, rest) = match line.split_once(' ') {
        Some((v, r)) => (v, r.trim()),
        None => (line, ""),
    };
    match verb.to_ascii_uppercase().as_str() {
        "QUIT" if rest.is_empty() => Some(Command::Quit),
        "STATUS" if rest.is_empty() => Some(Command::Status),
        "DISMISS" if rest.is_empty() => Some(Command::Dismiss),
        "REFRESH" if rest.is_empty() => Some(Command::Refresh),
        "ADDRESS" if rest.is_empty() => Some(Command::AddressEdit),
        "ADDRTYPE" => {
            if rest.is_empty() {
                None
            } else {
                Some(Command::AddrType(rest.to_string()))
            }
        }
        "OPEN" => {
            if rest.is_empty() {
                None
            } else {
                Some(Command::Open(rest.to_string()))
            }
        }
        "SCROLL" => rest.parse::<usize>().ok().map(Command::Scroll),
        "SORT" => {
            let mut it = rest.split_whitespace();
            let key = match it.next()?.to_ascii_lowercase().as_str() {
                "name" => SortKey::Name,
                "size" => SortKey::Size,
                "date" | "modified" => SortKey::DateModified,
                "type" => SortKey::Type,
                _ => return None,
            };
            let desc = match it.next().map(|s| s.to_ascii_lowercase()).as_deref() {
                None | Some("asc") => false,
                Some("desc") => true,
                _ => return None,
            };
            if it.next().is_some() {
                return None;
            }
            Some(Command::Sort(key, desc))
        }
        "FOLDERS" => match rest.to_ascii_lowercase().as_str() {
            "first" => Some(Command::Folders(true)),
            "off" => Some(Command::Folders(false)),
            _ => None,
        },
        "RESIZE" => {
            let (w, h) = rest.split_once('x').or_else(|| rest.split_once('X'))?;
            let w: i32 = w.trim().parse().ok()?;
            let h: i32 = h.trim().parse().ok()?;
            if w > 0 && h > 0 {
                Some(Command::Resize(w, h))
            } else {
                None
            }
        }
        "TAB" => {
            let (sub, arg) = match rest.split_once(' ') {
                Some((a, b)) => (a.to_ascii_lowercase(), b.trim()),
                None => (rest.to_ascii_lowercase(), ""),
            };
            match sub.as_str() {
                "new" if arg.is_empty() => Some(Command::TabNew),
                "dup" | "duplicate" if arg.is_empty() => Some(Command::TabDup),
                "close" if arg.is_empty() => Some(Command::TabClose),
                "next" if arg.is_empty() => Some(Command::TabNext),
                "prev" if arg.is_empty() => Some(Command::TabPrev),
                "select" => arg.parse::<usize>().ok().map(Command::TabSelect),
                "move" => {
                    let mut it = arg.split_whitespace();
                    let a = it.next()?.parse::<usize>().ok()?;
                    let b = it.next()?.parse::<usize>().ok()?;
                    if it.next().is_some() {
                        return None;
                    }
                    Some(Command::TabMove(a, b))
                }
                "rename" => Some(Command::TabRename(if arg.is_empty() {
                    None
                } else {
                    Some(arg.to_string())
                })),
                _ => None,
            }
        }
        "PANE" => match rest.to_ascii_lowercase().as_str() {
            "toggle" => Some(Command::PaneToggle),
            "on" | "dual" => Some(Command::PaneOn),
            "off" | "single" => Some(Command::PaneOff),
            "left" => Some(Command::PaneLeft),
            "right" => Some(Command::PaneRight),
            _ => None,
        },
        "NAV" => match rest.to_ascii_lowercase().as_str() {
            "back" => Some(Command::NavBack),
            "forward" => Some(Command::NavForward),
            "up" => Some(Command::NavUp),
            _ => None,
        },
        "SIDEBAR" => match rest.to_ascii_lowercase().as_str() {
            "" | "toggle" => Some(Command::Sidebar(None)),
            "on" | "show" => Some(Command::Sidebar(Some(true))),
            "off" | "hide" => Some(Command::Sidebar(Some(false))),
            _ => None,
        },
        "VIEW" => parse_view(rest).map(Command::View),
        "ICONS" => {
            if rest.is_empty() {
                Some(Command::Status)
            } else {
                let mut it = rest.split_whitespace();
                match (it.next().map(|s| s.to_ascii_lowercase()).as_deref(), it.next()) {
                    (Some("flood"), Some(n)) => n.parse::<usize>().ok().filter(|&n| n <= 100_000).map(Command::IconsFlood),
                    _ => None,
                }
            }
        }
        "MENU" => match rest.to_ascii_lowercase().as_str() {
            "test20" => Some(Command::MenuTest20),
            "real" => Some(Command::MenuReal),
            "hang" => Some(Command::MenuHang),
            _ => None,
        },
        "THEME" => parse_theme(rest).map(Command::Theme),
        "SET" => {
            let (key, value) = rest.split_once(' ')?;
            let value = value.trim();
            if key.is_empty() || value.is_empty() {
                None
            } else {
                Some(Command::Set(key.to_ascii_lowercase(), value.to_string()))
            }
        }
        "COLUMNS" => {
            let mut it = rest.split_whitespace();
            let sub = it.next()?.to_ascii_lowercase();
            match sub.as_str() {
                "reset" if it.next().is_none() => Some(Command::Columns(ColumnCmd::Reset)),
                "set" => {
                    let col = ColId::parse(it.next()?)?;
                    let w: f32 = it.next()?.parse().ok()?;
                    if it.next().is_some() || !(1.0..=4000.0).contains(&w) {
                        return None;
                    }
                    Some(Command::Columns(ColumnCmd::Set(col, w)))
                }
                "fit" => Some(Command::Columns(ColumnCmd::Fit(ColId::parse(it.next()?)?))),
                "move" => {
                    let a: usize = it.next()?.parse().ok()?;
                    let b: usize = it.next()?.parse().ok()?;
                    if it.next().is_some() || !(1..=4).contains(&a) || !(1..=4).contains(&b) {
                        return None;
                    }
                    Some(Command::Columns(ColumnCmd::Move(a - 1, b - 1)))
                }
                _ => None,
            }
        }
        "RENAME" => Some(Command::RenameRow(if rest.is_empty() { None } else { Some(rest.to_string()) })),
        "NEWFOLDER" if rest.is_empty() => Some(Command::NewFolder),
        "NEWFILE" if rest.is_empty() => Some(Command::NewFile),
        "PROPERTIES" if rest.is_empty() => Some(Command::Properties),
        "OPENNEW" if rest.is_empty() => Some(Command::OpenNew),
        "COPY" if rest.is_empty() => Some(Command::CopySel),
        "CUT" if rest.is_empty() => Some(Command::CutSel),
        "PASTE" if rest.is_empty() => Some(Command::Paste),
        "DELETE" if rest.is_empty() => Some(Command::DeleteSel),
        "UNDO" if rest.is_empty() => Some(Command::Undo),
        "REDO" if rest.is_empty() => Some(Command::Redo),
        "OPCOPY" => split_pipe_paths(rest).map(|(dest, sources)| Command::OpCopy { dest, sources }),
        "OPMOVE" => split_pipe_paths(rest).map(|(dest, sources)| Command::OpMove { dest, sources }),
        "OPRECYCLE" => {
            if rest.is_empty() {
                None
            } else {
                Some(Command::OpRecycle(rest.to_string()))
            }
        }
        "OPUNDO" if rest.is_empty() => Some(Command::OpUndo),
        "OPREDO" if rest.is_empty() => Some(Command::OpRedo),
        "OPSTATUS" if rest.is_empty() => Some(Command::OpStatus),
        "OPPAUSE" if rest.is_empty() => Some(Command::Pause(true)),
        "OPRESUME" if rest.is_empty() => Some(Command::Pause(false)),
        "OPCANCEL" if rest.is_empty() => Some(Command::CancelOp),
        "CONTEXT" if rest.is_empty() => Some(Command::ContextMenu),
        "SEARCH" => Some(Command::Search(rest.to_string())),
        "TYPE" => {
            if rest.is_empty() {
                None
            } else {
                Some(Command::SearchType(rest.to_string()))
            }
        }
        "SEARCHPIN" if rest.is_empty() => Some(Command::SearchPin),
        "SEARCHUNPIN" if rest.is_empty() => Some(Command::SearchUnpin),
        "SEARCHCLEARHISTORY" if rest.is_empty() => Some(Command::SearchClearHistory),
        "INDEXSTATUS" | "INDEX" if rest.is_empty() => Some(Command::IndexStatus),
        "INDEXREBUILD" => Some(Command::IndexRebuild(if rest.is_empty() {
            None
        } else {
            Some(rest.to_string())
        })),
        "PREVIEW" => Some(Command::Preview(match rest {
            "" | "toggle" => PreviewCmd::Toggle,
            "on" => PreviewCmd::On,
            "off" => PreviewCmd::Off,
            _ => PreviewCmd::Path(rest.to_string()),
        })),
        "PREVIEWPAGE" => {
            let a = rest.to_ascii_lowercase();
            if a == "next" || a == "prev" || a.parse::<u32>().map_or(false, |n| n >= 1) {
                Some(Command::PreviewPage(a))
            } else {
                None
            }
        }
        "EXTRACT" => {
            if rest.is_empty() {
                None
            } else {
                let mut it = rest.splitn(2, ' ');
                let first = it.next().unwrap_or("");
                let second = it.next().map(|s| s.trim());
                match (first.to_ascii_lowercase().as_str(), second) {
                    ("all", Some(d)) if !d.is_empty() => {
                        Some(Command::Extract { dest: d.to_string(), selected: false })
                    }
                    ("sel" | "selected", Some(d)) if !d.is_empty() => {
                        Some(Command::Extract { dest: d.to_string(), selected: true })
                    }
                    _ => Some(Command::Extract { dest: rest.to_string(), selected: false }),
                }
            }
        }
        "EXTRACTALL" if rest.is_empty() => Some(Command::ExtractDefault { selected: false }),
        "EXTRACTSEL" if rest.is_empty() => Some(Command::ExtractDefault { selected: true }),
        "EXTRACTCANCEL" if rest.is_empty() => Some(Command::ExtractCancel),
        "ARCHIVEPASS" if !rest.is_empty() => Some(Command::ArchivePass(rest.to_string())),
        "OPENENTRY" if !rest.is_empty() => Some(Command::OpenEntry(rest.to_string())),
        "PANEL" => {
            let a = rest.to_ascii_lowercase();
            if a.is_empty() || a == "close" {
                Some(Command::Panel(None))
            } else if PanelKind::parse(&a).is_some() {
                Some(Command::Panel(Some(a)))
            } else {
                None
            }
        }
        "PANELCLICK" => rest.parse::<usize>().ok().map(Command::PanelClick),
        "PANELFIELD" => {
            let (n, text) = rest.split_once('|')?;
            let i: usize = n.trim().parse().ok()?;
            if i > 8 {
                return None;
            }
            Some(Command::PanelField(i, text.to_string()))
        }
        "PANELROW" => rest.parse::<usize>().ok().map(Command::PanelRow),
        "SHIFTDELETE" if rest.is_empty() => Some(Command::ShiftDelete),
        "SELECT" if !rest.is_empty() => Some(Command::Select(rest.to_string())),
        "TERMINAL" if rest.is_empty() => Some(Command::Terminal),
        "COPYPATH" if rest.is_empty() => Some(Command::CopyPath),
        "DUPLICATE" if rest.is_empty() => Some(Command::Duplicate),
        "UPDATE" => match rest.to_ascii_lowercase().as_str() {
            "" | "check" => Some(Command::Update(UpdateCmd::Check { force: true })),
            "download" => Some(Command::Update(UpdateCmd::Download)),
            "skip" => Some(Command::Update(UpdateCmd::Skip)),
            _ => None,
        },
        "HIDDEN" => match rest.to_ascii_lowercase().as_str() {
            "" | "toggle" => Some(Command::Hidden(None)),
            "on" | "true" | "1" => Some(Command::Hidden(Some(true))),
            "off" | "false" | "0" => Some(Command::Hidden(Some(false))),
            _ => None,
        },
        "NEW" if !rest.is_empty() => Some(Command::New(rest.to_string())),
        "BATCHRENAME" if !rest.is_empty() => Some(Command::BatchRename(rest.to_string())),
        "COMPRESS" => match rest.to_ascii_lowercase().as_str() {
            "" | "sel" | "selected" => Some(Command::Compress { selected: true }),
            "all" | "folder" => Some(Command::Compress { selected: false }),
            _ => None,
        },
        "TAG" | "TAGS" if !rest.is_empty() => Some(Command::Tag(rest.to_string())),
        "SHELF" => Some(Command::Shelf(rest.to_string())),
        "WORKSPACE" | "WORKSPACES" => Some(Command::Workspace(rest.to_string())),
        "CONVERT" if !rest.is_empty() => Some(Command::Convert(rest.to_string())),
        "GROUPBY" | "GROUP" => Some(Command::GroupBy(rest.to_string())),
        "ZIPEDIT" if !rest.is_empty() => Some(Command::ZipEdit(rest.to_string())),
        "NETTREE" => Some(Command::NetTree),
        "UNC" => Some(Command::UncCmd(rest.to_string())),
        "SHARE" if rest.is_empty() => Some(Command::Share),
        "OPENWITH" if rest.is_empty() => Some(Command::OpenWith),
        "PIN" if rest.is_empty() => Some(Command::Pin(Some(true))),
        "UNPIN" if rest.is_empty() => Some(Command::Pin(Some(false))),
        "DROP" => split_pipe_paths(rest).map(|(dest, sources)| Command::Drop { dest, sources }),
        "CONFLICT" | "OPCONFLICT" => match rest.to_ascii_lowercase().as_str() {
            "replace" | "skip" | "rename" | "cancel" => Some(Command::Conflict(rest.to_ascii_lowercase())),
            _ => None,
        },
        "DRAGDATA" if rest.is_empty() => Some(Command::DragData),
        _ => phase3::parse_cmd(verb, rest).map(Command::Phase3),
    }
}

/// Folder names for the name-index skip list: up to 300 characters, no
/// quotes, slashes, '=', '#' or control characters.
fn valid_skip_names(s: &str) -> bool {
    s.len() <= 300 && s.chars().all(|c| !c.is_control() && !matches!(c, '"' | '\\' | '/' | '=' | '#'))
}

/// `content:<query>` in the search box (Phase 3A) returns the query part so
/// the content index helper answers it instead of the name index. Case-
/// insensitive; text that only looks similar (`contented`) stays a name query.
fn content_query(text: &str) -> Option<String> {
    let t = text.trim();
    let is_prefix = t.get(..8).map_or(false, |p| p.eq_ignore_ascii_case("content:"));
    if is_prefix {
        Some(t.get(8..).unwrap_or("").trim().to_string())
    } else {
        None
    }
}

/// Build the name-index scan options from the settings: the default list
/// (system folders and caches) unless turned off, minus `index_skip_off`,
/// plus `index_skips`.
fn index_scan_options(s: &Settings) -> ScanOptions {
    let mut names: Vec<String> = Vec::new();
    if s.index_skip_defaults {
        names.extend(coredir_index::DEFAULT_SKIP_DIRS.iter().map(|x| x.to_string()));
    }
    for n in s.index_skip_off.split(',') {
        let n = n.trim();
        if !n.is_empty() {
            names.retain(|x| !x.eq_ignore_ascii_case(n));
        }
    }
    for n in s.index_skips.split(',') {
        let n = n.trim();
        if !n.is_empty() && !names.iter().any(|x| x.eq_ignore_ascii_case(n)) {
            names.push(n.to_string());
        }
    }
    ScanOptions { skip_dirs: names }
}

struct InitMsg {
    settings: Settings,
    notice: Option<CrashNotice>,
    sidebar: SidebarData,
}

/// A helper reply that waits for the worker's list result and the frame.
enum Pending {
    Open { started: Instant },
    Status,
    /// SEARCH / TYPE: reply when the search result is applied and painted.
    Search { started: Instant, mode: &'static str },
    /// PREVIEW / PREVIEWPAGE: reply when the helper frame is painted.
    Preview { started: Instant, mode: &'static str },
    /// EXTRACT / OPENENTRY: reply when the extraction worker is done.
    Extract { started: Instant },
    /// INDEXSTATUS / INDEXREBUILD: reply when the index worker answers.
    Index { started: Instant, mode: &'static str },
    /// ADDRTYPE: reply when the folder matches are applied and painted.
    Complete { started: Instant, mode: &'static str },
}

/// A helper command that must run some Win32 calls with no app borrow alive.
enum HelperReply {
    None,
    /// Paint synchronously, then reply with STATUS.
    Status,
    /// Paint synchronously, then reply with the scroll metric.
    Scroll,
    /// The worker will answer through `WM_APP_LIST`.
    Pending,
    /// No-worker fallback: paint, then send the open metric now.
    PaintPending,
    Resize(i32, i32),
    /// Paint synchronously, then reply with the preview metric.
    Preview { started: Instant, mode: &'static str },
    /// Paint synchronously, then reply with the extract metric.
    Extract { started: Instant },
    /// Rejected: another extraction is still running.
    ExtractBusy { started: Instant },
}

/// A mouse press in a list body that may become a marquee drag.
struct Drag {
    start_x: f32,
    start_y: f32,
    ctrl: bool,
    /// Selection before the press, used when the drag is additive (Ctrl).
    base: Vec<u32>,
    moved: bool,
    /// The press landed on an item row, so a drag can leave the window.
    on_row: bool,
    pane: usize,
}

/// A mouse press on a tab (click, drag to reorder).
struct TabPress {
    pane: usize,
    from: usize,
    start_x: f32,
    moved: bool,
}

/// One extra column of the Miller columns view (column 1 and deeper).
struct MillerCol {
    folder: String,
    message: Option<String>,
    arena: RowArena,
    top: usize,
    sel_row: Option<u32>,
    visible: usize,
}

/// In-place rename editor over one list row.
struct RowRename {
    row: u32,
    edit: TextEdit,
}

/// Search results shown in the pane list: full path of each row.
struct SearchResults {
    paths: Vec<String>,
}

/// Search box state of one pane (Phase 2B).
struct PaneSearch {
    edit: TextEdit,
    focused: bool,
    /// `Some` while the pane list shows search results.
    results: Option<SearchResults>,
    suggestions: Vec<search::Suggestion>,
    sel: Option<usize>,
    /// Generation of the last query sent for this pane (0 = none).
    gen: u64,
    /// True while the 30 ms debounce timer runs for this pane.
    debounce: bool,
    query_ms: f64,
    hits: usize,
    error: Option<String>,
    /// Text of the last query sent (for the status bar).
    searched_text: String,
    /// Record the query in the local history when its results arrive (true
    /// for an accepted query: Enter on a hit, a suggestion pick, or the
    /// helper `SEARCH`/`TYPE` commands; false for plain typing).
    record: bool,
    /// Set while a debounced query waits for its timer (helper `TYPE`).
    record_pending: bool,
}

impl PaneSearch {
    fn new() -> Self {
        Self {
            edit: TextEdit::new(""),
            focused: false,
            results: None,
            suggestions: Vec::new(),
            sel: None,
            gen: 0,
            debounce: false,
            query_ms: 0.0,
            hits: 0,
            error: None,
            searched_text: String::new(),
            record: false,
            record_pending: false,
        }
    }
}

/// Clear the search state of a pane (navigation, close, refresh).
fn reset_pane_search(p: &mut Pane) {
    p.search.edit = TextEdit::new("");
    p.search.focused = false;
    p.search.results = None;
    p.search.suggestions.clear();
    p.search.sel = None;
    p.search.gen = 0;
    p.search.debounce = false;
    p.search.query_ms = 0.0;
    p.search.hits = 0;
    p.search.error = None;
    p.search.searched_text.clear();
    p.search.record = false;
    p.search.record_pending = false;
}

/// A shell menu build the UI is waiting for.
struct MenuPending {
    gen: u64,
    started: Instant,
    /// Screen pixel position of the click (None = helper/bench, no popup).
    popup: Option<(i32, i32)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ColPressKind {
    Resize,
    Reorder,
}

/// A mouse press on a column header (resize handle or header body).
struct ColPress {
    pane: usize,
    kind: ColPressKind,
    pos: usize,
    id: ColId,
    start_x: f32,
    orig_width: f32,
    moved: bool,
}

/// Work item for the operations worker thread.
enum OpJob {
    Copy { sources: Vec<String>, dest: String, opts: OpOptions, journaled: bool, ctl: Arc<OpControl> },
    Move { sources: Vec<String>, dest: String, opts: OpOptions, journaled: bool, ctl: Arc<OpControl> },
    Recycle { paths: Vec<String>, ctl: Arc<OpControl> },
    Undo { ctl: Arc<OpControl> },
    Redo { ctl: Arc<OpControl> },
    Compress { folder: String, sources: Vec<String>, dest: String, ctl: Arc<OpControl> },
}

struct OpDone {
    outcome: OpOutcome,
}

/// A copy, move or drop that waits in the file conflict dialog.
struct PendingConflict {
    sources: Vec<String>,
    dest: String,
    cut: bool,
    journaled: bool,
}

/// Operations worker: runs copy/move/recycle/undo/redo off the UI thread and
/// posts `WM_APP_OPS` when a job finishes. Progress goes into a shared slot.
fn spawn_ops_worker(
    hwnd: HWND,
    journal: PathBuf,
    slot: Arc<Mutex<OpProgress>>,
) -> (Sender<OpJob>, Receiver<OpDone>) {
    let (job_tx, job_rx) = std::sync::mpsc::channel::<OpJob>();
    let (done_tx, done_rx) = std::sync::mpsc::channel::<OpDone>();
    let bits = hwnd.0 as isize;
    let _ = std::thread::Builder::new().name("ops".into()).spawn(move || {
        let progress = move |p: OpProgress| {
            if let Ok(mut guard) = slot.lock() {
                *guard = p;
            }
        };
        while let Ok(job) = job_rx.recv() {
            let outcome = match job {
                OpJob::Copy { sources, dest, opts, journaled, ctl } => {
                    if journaled {
                        ops::copy_paths_journaled(&sources, &dest, &opts, &ctl, &progress, &journal)
                    } else {
                        ops::copy_paths(&sources, &dest, &opts, &ctl, &progress)
                    }
                }
                OpJob::Move { sources, dest, opts, journaled, ctl } => {
                    if journaled {
                        ops::move_paths_journaled(&sources, &dest, &opts, &ctl, &progress, &journal)
                    } else {
                        ops::move_paths(&sources, &dest, &opts, &ctl, &progress)
                    }
                }
                OpJob::Recycle { paths, ctl } => ops::recycle_paths(&paths, &journal, &ctl, &progress),
                OpJob::Undo { ctl } => ops::undo(&journal, &ctl, &progress),
                OpJob::Redo { ctl } => ops::redo(&journal, &ctl, &progress),
                OpJob::Compress { folder, sources, dest, ctl } => {
                    let started = Instant::now();
                    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
                    match crate::tools::compress_to_zip_ctl(Path::new(&folder), &sources, Path::new(&dest), Some(&ctl), &progress) {
                        Ok(st) => OpOutcome {
                            ok: true,
                            error: None,
                            files: st.files as u64,
                            files_done: st.files as u64,
                            bytes: st.bytes_in,
                            bytes_done: st.bytes_in,
                            failed: 0,
                            skipped: 0,
                            canceled: false,
                            verified: false,
                            ms: ms(started),
                        },
                        Err(e) => {
                            let canceled = ctl.is_canceled() || e == "canceled";
                            OpOutcome {
                                ok: false,
                                error: Some(if canceled { "Canceled".into() } else { e }),
                                files: 0,
                                files_done: 0,
                                bytes: 0,
                                bytes_done: 0,
                                failed: if canceled { 0 } else { 1 },
                                skipped: 0,
                                canceled,
                                verified: false,
                                ms: ms(started),
                            }
                        }
                    }
                }
            };
            if done_tx.send(OpDone { outcome }).is_ok() {
                post_msg(bits, WM_APP_OPS, 0, 0);
            }
        }
    });
    (job_tx, done_rx)
}

/// True when `src` is directly inside `dest` (case-insensitive).
fn same_parent(src: &str, dest: &str) -> bool {
    Path::new(src).parent().map_or(false, |p| p.to_string_lossy().eq_ignore_ascii_case(dest))
}

/// True when both paths are on the same drive or UNC share.
fn same_volume(a: &str, b: &str) -> bool {
    use std::path::Component;
    let root = |p: &str| -> String {
        match Path::new(p).components().next() {
            Some(Component::Prefix(pre)) => pre.as_os_str().to_string_lossy().to_lowercase(),
            _ => String::new(),
        }
    };
    let (ra, rb) = (root(a), root(b));
    !ra.is_empty() && ra == rb
}

/// Recursively copy a folder for "Duplicate". Files keep their bytes; a
/// failure returns the error message (the caller removes the partial copy).
fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dst).map_err(|e| format!("create {}: {e}", dst.display()))?;
    let rd = std::fs::read_dir(src).map_err(|e| format!("read {}: {e}", src.display()))?;
    for entry in rd {
        let entry = entry.map_err(|e| e.to_string())?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            copy_dir_recursive(&from, &to)?;
        } else {
            std::fs::copy(&from, &to).map_err(|e| format!("copy {}: {e}", from.display()))?;
        }
    }
    Ok(())
}

fn join_archive_entry(inner: &str, name: &str) -> String {
    let i = coredir_archive::normalize_inner(inner);
    let n = name.replace('\\', "/");
    if i.is_empty() {
        n
    } else {
        format!("{i}/{n}")
    }
}

/// Turn a raw Windows error text from a folder read into a friendly message.
pub fn friendly_error(raw: &str) -> String {
    let low = raw.to_ascii_lowercase();
    if low.contains("access is denied") || low.contains("access denied") || raw.contains("(5)") {
        "You don't have permission to open this folder.".into()
    } else if low.contains("cannot find the file") || low.contains("cannot find the path") || low.contains("no such file") || low.contains("does not exist") {
        "This folder no longer exists. It may have been moved, renamed or deleted.".into()
    } else if low.contains("network path") || low.contains("network name") || low.contains("bad network") {
        "The network location can't be reached. Check the connection and try again.".into()
    } else if low.contains("not ready") {
        "This drive is not ready. Insert a disc or connect the device.".into()
    } else if low.contains("is not a directory") || low.contains("directory name is invalid") || low.contains("not a folder") {
        "This location is not a folder.".into()
    } else if low.contains("sharing violation") || low.contains("in use by another process") {
        "This folder is in use by another program. Close it and try again.".into()
    } else if raw.trim().is_empty() {
        "This folder can't be opened.".into()
    } else {
        raw.to_string()
    }
}

fn effective_theme(setting: ThemeSetting, system_dark: bool) -> ThemeSetting {
    match setting {
        ThemeSetting::Light => ThemeSetting::Light,
        ThemeSetting::Dark => ThemeSetting::Dark,
        ThemeSetting::System => if system_dark { ThemeSetting::Dark } else { ThemeSetting::Light },
    }
}

/// F7: the theme after a theme-key press. `current` is the effective theme
/// (light or dark): light becomes dark, dark becomes light.
fn toggled_theme(current: ThemeSetting) -> ThemeSetting {
    match current {
        ThemeSetting::Dark => ThemeSetting::Light,
        _ => ThemeSetting::Dark,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ListEvent {
    None,
    Painted,
}

/// One pane: its tab strip, the list of the active tab and the view state.
struct Pane {
    tabs: Tabs,
    list: ListState,
    /// Generation of the last worker request for this pane.
    list_gen: u64,
    /// Scroll position to apply when the next open/sort result arrives.
    restore_top: Option<usize>,
    /// Selection to keep by name when a refresh result arrives.
    keep: Option<KeepSel>,
    address: Option<AddressEdit>,
    rename: Option<TextEdit>,
    view: ViewMode,
    columns: ColumnLayout,
    miller: Vec<MillerCol>,
    miller_active: usize,
    row_rename: Option<RowRename>,
    row_rename_rect: Rect,
    row_rename_caret_x: f32,
    // Geometry, recomputed from the window size and the pane contents.
    rect: Rect,
    layout: PaneLayout,
    rows_visible: usize,
    tab_titles: Vec<String>,
    tab_boxes: Vec<TabBox>,
    plus_rect: Rect,
    crumbs: Vec<Crumb>,
    crumb_ellipsis: bool,
    rename_rect: Rect,
    address_caret_x: f32,
    rename_caret_x: f32,
    search: PaneSearch,
    search_caret_x: f32,
    // Status bar text (reused buffers).
    status_left: String,
    status_right: String,
}

impl Pane {
    fn new(folder: Option<String>, sort: SortSpec) -> Self {
        let mut list = ListState::new();
        list.sort = sort;
        Self {
            tabs: Tabs::new(folder, sort),
            list,
            list_gen: 0,
            restore_top: None,
            keep: None,
            address: None,
            rename: None,
            view: ViewMode::Details,
            columns: ColumnLayout::default(),
            miller: Vec::new(),
            miller_active: 0,
            row_rename: None,
            row_rename_rect: Rect::default(),
            row_rename_caret_x: 0.0,
            rect: Rect::default(),
            layout: PaneLayout::default(),
            rows_visible: 0,
            tab_titles: Vec::new(),
            tab_boxes: Vec::new(),
            plus_rect: Rect::default(),
            crumbs: Vec::new(),
            crumb_ellipsis: false,
            rename_rect: Rect::default(),
            address_caret_x: 0.0,
            rename_caret_x: 0.0,
            search: PaneSearch::new(),
            search_caret_x: 0.0,
            status_left: String::with_capacity(64),
            status_right: String::with_capacity(64),
        }
    }
}

/// Theme cross-fade state: the colors go from `from` to `to` in THEME_FADE_MS.
struct ThemeFade {
    from: Tokens,
    to: &'static Tokens,
    start: Instant,
}

/// One step of the theme cross-fade: the colors at `elapsed_ms` and `true`
/// when the fade is done (the whole time has passed).
fn theme_fade_step(from: &Tokens, to: &Tokens, elapsed_ms: f32) -> (Tokens, bool) {
    let t = (elapsed_ms / THEME_FADE_MS).clamp(0.0, 1.0);
    if t >= 1.0 {
        (*to, true)
    } else {
        (theme::blend(from, to, ease::ease_out_settle(t)), false)
    }
}

/// Result sent by the archive extraction worker (Phase 2D).
struct ExtractDone {
    ok: bool,
    canceled: bool,
    files: u64,
    bytes: u64,
    ms: f64,
    dest: String,
    path: Option<String>,
    error: Option<String>,
    /// Open the extracted path with the shell when it finishes.
    open_after: bool,
}

/// Progress shared with the extraction worker.
struct ExtractShared {
    canceled: AtomicBool,
    files_total: AtomicU64,
    bytes_total: AtomicU64,
    files_done: AtomicU64,
    bytes_done: AtomicU64,
}

/// Extract state of the window (Phase 2D).
struct ExtractUi {
    tx: Sender<ExtractDone>,
    rx: Receiver<ExtractDone>,
    shared: Option<Arc<ExtractShared>>,
    running: bool,
    ok: bool,
    canceled: bool,
    files: u64,
    files_total: u64,
    bytes: u64,
    bytes_total: u64,
    ms: f64,
    dest: String,
    path: Option<String>,
    error: Option<String>,
    open_after: bool,
}

impl ExtractUi {
    fn new() -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        Self {
            tx,
            rx,
            shared: None,
            running: false,
            ok: true,
            canceled: false,
            files: 0,
            files_total: 0,
            bytes: 0,
            bytes_total: 0,
            ms: 0.0,
            dest: String::new(),
            path: None,
            error: None,
            open_after: false,
        }
    }
}

struct App {
    hwnd: HWND,
    t_start: Instant,
    tracing: bool,
    dpi: f32,
    theme: ThemeSetting,
    tokens: &'static Tokens,
    /// Colors currently installed in the renderers (a blend while fading).
    shown_tokens: Tokens,
    /// Running theme cross-fade, if any.
    theme_fade: Option<ThemeFade>,
    notice: Option<String>,
    settings_loaded: bool,
    settings_rx: Option<Receiver<InitMsg>>,
    backend_done: bool,
    backend_ms: f64,
    d2d: Option<D2dRenderer>,
    d2d_error: Option<String>,
    init_rx: Receiver<SendInit>,
    gdi: GdiRenderer,
    measure: TextMeasure,
    panes: Vec<Pane>,
    focused: usize,
    sidebar: Sidebar,
    sidebar_rect: Rect,
    sidebar_rows: Vec<SidebarRow>,
    recent: Recent,
    list_pool: Option<ListPool>,
    list_rx: Receiver<ListDone>,
    /// App-wide request counter: every open or sort request gets a new value.
    list_gen: u64,
    cmd_rx: Receiver<Command>,
    pending: Option<Pending>,
    drag: Option<Drag>,
    marquee: Option<Rect>,
    /// Pointer position in DIPs while it is over the window (hover fills).
    hover: Option<(f32, f32)>,
    tab_press: Option<TabPress>,
    wheel_acc: i32,
    shell_queue: VecDeque<String>,
    view_w: f32,
    view_h: f32,
    minimized: bool,
    frames: u64,
    d2d_frames: u64,
    gdi_frames: u64,
    first_frame_backend: &'static str,
    last_frame_backend: &'static str,
    last_frame_ms: f64,
    last_painted_rows: usize,
    max_painted_rows: usize,
    last_read_ms: f64,
    last_sort_ms: f64,
    bench_pending: bool,
    scene: Scene,
    trace_file: Option<PathBuf>,
    // Phase 1D / 1E / 1F
    interactive: bool,
    roaming_dir: Option<PathBuf>,
    local_dir: PathBuf,
    settings: Settings,
    theme_setting: ThemeSetting,
    system_dark: bool,
    icon_cache: IconCache,
    icon_tx: Sender<IconJob>,
    icon_rx: Receiver<IconDone>,
    icon_inflight: HashSet<String>,
    icons_loaded: u64,
    viewport_icons: Vec<Vec<Option<Arc<IconImage>>>>,
    miller_load: Option<(usize, usize, u64)>,
    rename_after_refresh: Option<String>,
    menu: Option<MenuWorker>,
    menu_gen: u64,
    menu_pending: Option<MenuPending>,
    menu_fallback: bool,
    menu_hang_ms: Option<f64>,
    menu_ms: Option<f64>,
    menu_items: Option<u32>,
    real_menu_ms: Option<f64>,
    real_menu_items: Option<u32>,
    real_menu_ok: Option<bool>,
    clipboard: Vec<String>,
    clipboard_cut: bool,
    ops_tx: Sender<OpJob>,
    ops_rx: Receiver<OpDone>,
    ops_ctl: Option<Arc<OpControl>>,
    ops_progress: Arc<Mutex<OpProgress>>,
    pending_conflict: Option<PendingConflict>,
    net_tx: Sender<Vec<SidebarPin>>,
    net_rx: Receiver<Vec<SidebarPin>>,
    net_scanning: bool,
    op_running: bool,
    op_paused: bool,
    op_ok: bool,
    op_error: Option<String>,
    op_ms: f64,
    op_files: u64,
    op_files_done: u64,
    op_bytes: u64,
    op_bytes_done: u64,
    op_failed: u64,
    op_skipped: u64,
    op_canceled: bool,
    undoable: usize,
    redoable: usize,
    hotkey_registered: bool,
    col_press: Option<ColPress>,
    // Phase 2B: search worker, local history/pins, Quick Find hotkey.
    search_tx: Sender<SearchJob>,
    search_rx: Receiver<SearchDone>,
    search_store: SearchStore,
    search_gen: u64,
    // Phase 2A leftovers (D-097): index health, completion, rebuild state.
    index_rx: Receiver<WorkerEvent>,
    // Phase 3: index skip options shared with the search worker, and the
    // content helper / versions / vault / jobs command state.
    index_options: Arc<Mutex<ScanOptions>>,
    p3: Arc<P3State>,
    p3_tx: Sender<String>,
    p3_rx: Receiver<String>,
    // Phase 3 interactive UI: panels, vault sidebar, Jobs scheduler.
    ui3: Ui3,
    ui3_cmd_tx: Sender<P3Cmd>,
    ui3_rx: Receiver<String>,
    sched_tx: Sender<SchedMsg>,
    sched_rx: Receiver<SchedMsg>,
    sched_watchers: Vec<coredir_jobs::watch::ChangeWatch>,
    sched_last: HashMap<String, u64>,
    sched_changes: HashMap<String, u64>,
    sched_running: HashSet<String>,
    complete_gen: u64,
    address_gen: u64,
    /// Pane that sent the latest address-bar completion request (D-097).
    complete_pane: usize,
    complete_query_ms: f64,
    index_report: IndexReport,
    index_rebuilding: bool,
    address_debounce: Option<usize>,
    quick_find_registered: bool,
    /// Paths to reveal in Explorer (`/select,<path>`), run by `run_shell_queue`.
    shell_select: VecDeque<String>,
    // Phase 2C: preview pane and the preview helper process.
    preview: PreviewState,
    preview_client: Option<preview::PreviewClient>,
    preview_queue: VecDeque<Tag>,
    // Phase 2D: archives (password is kept in memory only), extraction.
    archive_password: Option<String>,
    archive_open_dir: PathBuf,
    archive_open_seq: u64,
    archive_open_temp: Option<String>,
    archive_warning: Option<String>,
    extract: ExtractUi,
    // D-107: background ticks for watched-folder versions, vault purge and Recycle Bin capture.
    sched_ticks: u64,
    versions_scan_busy: bool,
    vault_capture_busy: bool,
    vault_purge_done: bool,
    // D-108: update worker, once-per-run automatic check and the update handoff.
    update_tx: Sender<UpdateJob>,
    update_rx: Receiver<String>,
    update_auto_checked: bool,
    closing_for_update: bool,
    /// Name of the ZIP being written by the ops worker (for the notice).
    compress_notice: Option<String>,
    /// Windows Share sheet worker channel.
    share_tx: Sender<Result<share::Prepared, String>>,
    share_rx: Receiver<Result<share::Prepared, String>>,
    /// File list read back from the last DRAGDATA shell data object.
    drag_files: Option<Vec<String>>,
}

fn trace_at(app: &App, label: &str) {
    if app.tracing {
        app.emit_trace(&format!(
            "[trace] {:>8.2} ms  {label}",
            app.t_start.elapsed().as_secs_f64() * 1000.0
        ));
    }
}

/// Write one trace line: to `COREDIR_UI_TRACE_FILE` when set (a GUI app has
/// no console), else to stderr.
fn trace_write(trace_file: &Option<PathBuf>, line: &str) {
    if let Some(path) = trace_file {
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(f, "{line}");
        }
    } else {
        eprintln!("{line}");
    }
}

fn post_msg(hwnd_bits: isize, msg: u32, wparam: usize, lparam: isize) {
    let h = HWND(hwnd_bits as *mut core::ffi::c_void);
    unsafe {
        let _ = PostMessageW(h, msg, WPARAM(wparam), LPARAM(lparam));
    }
}

fn key_down(vk: i32) -> bool {
    unsafe { GetKeyState(vk) < 0 }
}

fn lparam_xy(lparam: LPARAM) -> (i32, i32) {
    let x = (lparam.0 & 0xFFFF) as i16 as i32;
    let y = (((lparam.0 as u64) >> 16) & 0xFFFF) as i16 as i32;
    (x, y)
}

/// Open a file with its default app, or a `shell:` folder in the Windows
/// shell. Called outside any `&mut App` borrow: ShellExecuteW can pump
/// messages and re-enter the window procedure.
fn shell_exec(hwnd: HWND, target: &str) {
    let op = window::wide("open");
    let file = window::wide(target);
    unsafe {
        ShellExecuteW(
            hwnd,
            PCWSTR(op.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

/// Run the deferred shell actions (file open, Network, Recycle Bin) with no
/// app borrow alive.
unsafe fn run_shell_queue(ptr: *mut App, hwnd: HWND) {
    loop {
        let next = (*ptr).shell_queue.pop_front();
        let Some(target) = next else { break };
        shell_exec(hwnd, &target);
    }
    loop {
        let next = (*ptr).shell_select.pop_front();
        let Some(path) = next else { break };
        shellglue::reveal_in_explorer(&path);
    }
}

/// Load the recent-folder list saved in `<local>/recent.txt` (newest first).
fn load_recent(local_dir: &Path) -> Recent {
    let mut recent = Recent::new();
    if let Ok(text) = std::fs::read_to_string(local_dir.join("recent.txt")) {
        for line in text.lines() {
            let f = line.trim();
            if !f.is_empty() && !recent.folders.iter().any(|x| x.eq_ignore_ascii_case(f)) {
                recent.folders.push(f.to_string());
                if recent.folders.len() >= 30 {
                    break;
                }
            }
        }
    }
    recent
}

/// Drive letter normalized to `Z:`; `None` for anything else.
fn normalize_drive(s: &str) -> Option<String> {
    let t = s.trim().trim_end_matches(':').trim_end_matches('\\');
    let mut chars = t.chars();
    let c = chars.next()?;
    if chars.next().is_some() || !c.is_ascii_alphabetic() {
        return None;
    }
    Some(format!("{}:", c.to_ascii_uppercase()))
}

/// Friendly text for a WNet error code.
fn net_error(code: u32) -> String {
    let msg = match code {
        5 => "Access is denied.",
        53 => "The network path was not found.",
        67 => "The network name cannot be found.",
        86 => "The password is not valid for this network share.",
        1203 => "No network provider accepted the path.",
        1219 => "The credentials conflict with an existing connection to this share.",
        1223 => "The connection was canceled.",
        1326 => "The user name or password is incorrect.",
        _ => "",
    };
    if msg.is_empty() {
        format!("Windows error {code}.")
    } else {
        format!("{msg} (Windows error {code})")
    }
}

/// Open a Windows Control Panel page: a System32 file (.cpl, .msc, .exe) or
/// a settings URI such as `ms-settings:windowsupdate`.
fn shell_open_page(hwnd: HWND, file: &str, params: &str) {
    let mut target = file.to_string();
    let is_uri = target.contains("://") || target.starts_with("ms-settings:");
    if !is_uri {
        if let Some(root) = std::env::var_os("SystemRoot") {
            let cand = Path::new(&root).join("System32").join(file);
            if cand.exists() {
                target = cand.to_string_lossy().into_owned();
            }
        }
    }
    let op = window::wide("open");
    let t = window::wide(&target);
    let p = window::wide(params);
    unsafe {
        ShellExecuteW(
            hwnd,
            PCWSTR(op.as_ptr()),
            PCWSTR(t.as_ptr()),
            if params.is_empty() { PCWSTR::null() } else { PCWSTR(p.as_ptr()) },
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

pub fn run_window(opts: RunOptions) -> i32 {
    window::set_dpi_awareness_v2();
    let class_name = match opts.mode {
        Mode::Interactive => window::CLASS_MAIN,
        _ => window::CLASS_BENCH,
    };
    // Start the Direct2D worker before the window exists: it creates the
    // factories while this thread creates the window and paints frame one.
    let (job_tx, init_rx) = d2d::spawn_worker(WM_APP_BACKEND);
    if let Err(e) = window::register_class(class_name, wndproc) {
        eprintln!("coredir: {e}");
        return 1;
    }
    // The interactive window opens at a fixed spot. Bench/helper windows open
    // just outside the virtual screen: visible and painted, but out of reach of
    // the pointer, so user input on the PC cannot land in a measurement.
    let (win_x, win_y) = match opts.mode {
        Mode::Interactive => (80, 60),
        _ => window::offscreen_position(),
    };
    let hwnd = match window::create_window(class_name, "CoreDir", win_x, win_y, 1100, 720) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("coredir: {e}");
            return 1;
        }
    };
    window::set_window_icon(hwnd);
    unsafe {
        DragAcceptFiles(hwnd, true);
    }
    let dpi = window::get_dpi(hwnd);
    // Bench window: 1600 x 1000 DIPs (37 visible rows on any DPI, decision D-011/D-047).
    let (cw, ch) = match opts.mode {
        Mode::Interactive => (1100.0, 720.0),
        _ => (1600.0, 1000.0),
    };
    let _ = window::set_client_size_dip(hwnd, cw, ch);
    let system_dark = shellglue::system_prefers_dark();
    let theme_setting = ThemeSetting::System;
    let theme = effective_theme(theme_setting, system_dark);
    let tokens = theme::resolve(theme_setting, system_dark);
    window::set_titlebar_dark(hwnd, theme::name(tokens) == "dark");
    let gdi = GdiRenderer::new(dpi, tokens);
    let measure = TextMeasure::new(dpi);
    let (px_w, px_h) = window::client_size_px(hwnd);
    let view_w = px_w as f32 * 96.0 / dpi;
    let view_h = px_h as f32 * 96.0 / dpi;

    let (list_tx, list_rx) = std::sync::mpsc::channel::<ListDone>();
    let list_pool = match ListPool::spawn(2, hwnd, WM_APP_LIST, list_tx) {
        Ok(p) => Some(p),
        Err(e) => {
            eprintln!("coredir: list worker: {e}");
            None
        }
    };
    let (cmd_tx, cmd_rx) = std::sync::mpsc::channel::<Command>();
    let (icon_tx, icon_rx) = shellglue::spawn_icon_worker(hwnd, WM_APP_ICONS);
    let menu = Some(shellglue::spawn_menu_worker(hwnd, WM_APP_MENU));
    let local_dir = opts
        .local_dir
        .clone()
        .unwrap_or_else(|| std::env::temp_dir().join("CoreDir"));
    let ops_progress = Arc::new(Mutex::new(OpProgress::default()));
    let (ops_tx, ops_rx) = spawn_ops_worker(hwnd, local_dir.join("journal"), ops_progress.clone());
    let (net_tx, net_rx) = std::sync::mpsc::channel::<Vec<SidebarPin>>();
    let index_options = Arc::new(Mutex::new(ScanOptions::default()));
    let (p3_tx, p3_rx) = std::sync::mpsc::channel::<String>();
    let p3 = Arc::new(P3State::new());
    // One ordered worker for the interactive UI's own Phase 3 requests.
    let (ui3_cmd_tx, ui3_cmd_rx) = std::sync::mpsc::channel::<P3Cmd>();
    let (ui3_tx, ui3_rx) = std::sync::mpsc::channel::<String>();
    {
        let p3w = p3.clone();
        let localw = local_dir.clone();
        let txw = ui3_tx;
        let hwnd_bits = hwnd.0 as isize;
        let _ = std::thread::Builder::new().name("coredir-p3ui".into()).spawn(move || {
            while let Ok(cmd) = ui3_cmd_rx.recv() {
                let json = p3w.execute(&localw, cmd);
                let _ = txw.send(json);
                let h = HWND(hwnd_bits as *mut core::ffi::c_void);
                unsafe {
                    let _ = PostMessageW(h, phase3::WM_APP_PHASE3, WPARAM(0), LPARAM(0));
                }
            }
        });
    }
    // Update worker: checks and downloads leave the UI thread and report
    // back as JSON lines through `WM_APP_UPDATE`.
    let (update_tx, update_cmd_rx) = std::sync::mpsc::channel::<UpdateJob>();
    let (update_out_tx, update_rx) = std::sync::mpsc::channel::<String>();
    {
        let localw = local_dir.clone();
        let txw = update_out_tx;
        let hwnd_bits = hwnd.0 as isize;
        let _ = std::thread::Builder::new().name("coredir-update".into()).spawn(move || {
            while let Ok(job) = update_cmd_rx.recv() {
                let json = match job {
                    UpdateJob::Check { manifest, force } => update::run_check(&manifest, &localw, force),
                    UpdateJob::Download { manifest } => update::run_download(&manifest, &localw),
                };
                let _ = txw.send(json);
                let h = HWND(hwnd_bits as *mut core::ffi::c_void);
                unsafe {
                    let _ = PostMessageW(h, WM_APP_UPDATE, WPARAM(0), LPARAM(0));
                }
            }
        });
    }
    let (share_tx, share_rx) = std::sync::mpsc::channel::<Result<share::Prepared, String>>();
    let (sched_tx, sched_rx) = std::sync::mpsc::channel::<SchedMsg>();
    let (search_tx, search_rx, index_rx) = search::spawn_search_worker(
        hwnd,
        local_dir.clone(),
        opts.folder.clone(),
        index_options.clone(),
        p3.clone(),
    );
    let search_store = SearchStore::load(&local_dir);
    let (undoable, redoable) = ops::journal_status(&local_dir.join("journal"));
    let interactive = opts.mode == Mode::Interactive;
    if interactive {
        shellglue::signal_helper_stop();
    }
    let archive_open_dir = local_dir.join(format!("open-{}", std::process::id()));

    let mut app = Box::new(App {
        hwnd,
        t_start: opts.t_start,
        tracing: opts.tracing,
        dpi,
        theme,
        tokens,
        shown_tokens: *tokens,
        theme_fade: None,
        notice: None,
        settings_loaded: false,
        settings_rx: None,
        backend_done: false,
        backend_ms: 0.0,
        d2d: None,
        d2d_error: None,
        init_rx,
        gdi,
        measure,
        panes: vec![Pane::new(None, SortSpec::default())],
        focused: 0,
        sidebar: Sidebar::new(),
        sidebar_rect: Rect::default(),
        sidebar_rows: Vec::new(),
        recent: load_recent(&local_dir),
        list_pool,
        list_rx,
        list_gen: 0,
        cmd_rx,
        pending: None,
        drag: None,
        marquee: None,
        hover: None,
        tab_press: None,
        wheel_acc: 0,
        shell_queue: VecDeque::new(),
        view_w,
        view_h,
        minimized: false,
        frames: 0,
        d2d_frames: 0,
        gdi_frames: 0,
        first_frame_backend: "",
        last_frame_backend: "",
        last_frame_ms: 0.0,
        last_painted_rows: 0,
        max_painted_rows: 0,
        last_read_ms: 0.0,
        last_sort_ms: 0.0,
        bench_pending: opts.mode == Mode::Bench && opts.folder.is_some(),
        scene: Scene::new(),
        trace_file: opts.trace_file.clone(),
        interactive,
        roaming_dir: opts.roaming_dir.clone(),
        local_dir,
        settings: Settings::default(),
        theme_setting,
        system_dark,
        icon_cache: IconCache::new(ICON_CACHE_CAP_BYTES),
        icon_tx,
        icon_rx,
        icon_inflight: HashSet::new(),
        icons_loaded: 0,
        viewport_icons: Vec::new(),
        miller_load: None,
        rename_after_refresh: None,
        menu,
        menu_gen: 0,
        menu_pending: None,
        menu_fallback: false,
        menu_hang_ms: None,
        menu_ms: None,
        menu_items: None,
        real_menu_ms: None,
        real_menu_items: None,
        real_menu_ok: None,
        clipboard: Vec::new(),
        clipboard_cut: false,
        ops_tx,
        ops_rx,
        ops_ctl: None,
        ops_progress,
        pending_conflict: None,
        net_tx,
        net_rx,
        net_scanning: false,
        op_running: false,
        op_paused: false,
        op_ok: true,
        op_error: None,
        op_ms: 0.0,
        op_files: 0,
        op_files_done: 0,
        op_bytes: 0,
        op_bytes_done: 0,
        op_failed: 0,
        op_skipped: 0,
        op_canceled: false,
        undoable,
        redoable,
        hotkey_registered: false,
        col_press: None,
        search_tx,
        search_rx,
        search_store,
        search_gen: 0,
        index_rx,
        index_options,
        p3,
        p3_tx,
        p3_rx,
        ui3: Ui3::new(),
        ui3_cmd_tx,
        ui3_rx,
        sched_tx,
        sched_rx,
        sched_watchers: Vec::new(),
        sched_last: HashMap::new(),
        sched_changes: HashMap::new(),
        sched_running: HashSet::new(),
        complete_gen: 0,
        address_gen: 0,
        complete_pane: 0,
        complete_query_ms: 0.0,
        index_report: IndexReport::default(),
        index_rebuilding: false,
        address_debounce: None,
        quick_find_registered: false,
        shell_select: VecDeque::new(),
        preview: PreviewState::new(),
        preview_client: None,
        preview_queue: VecDeque::new(),
        archive_password: None,
        archive_open_dir,
        archive_open_seq: 0,
        archive_open_temp: None,
        archive_warning: None,
        extract: ExtractUi::new(),
        sched_ticks: 0,
        versions_scan_busy: false,
        vault_capture_busy: false,
        vault_purge_done: false,
        update_tx,
        update_rx,
        update_auto_checked: false,
        closing_for_update: false,
        compress_notice: None,
        share_tx,
        share_rx,
        drag_files: None,
    });
    let app_ptr: *mut App = &mut *app;
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, app_ptr as isize);
    }
    app.update_metrics();
    trace_at(&app, "window created");

    // Hand the window to the Direct2D worker; creation runs in the background.
    // Test hook: COREDIR_UI_GDI=1 skips Direct2D to exercise the GDI fallback.
    if std::env::var_os("COREDIR_UI_GDI").is_some() {
        drop(job_tx);
        app.backend_done = true;
        app.d2d_error = Some("Direct2D disabled by COREDIR_UI_GDI".into());
        trace_at(&app, "Direct2D disabled by COREDIR_UI_GDI; GDI fallback");
    } else {
        let _ = job_tx.send(SendJob(D2dJob { hwnd, dpi }));
        drop(job_tx);
    }
    let take_notice = opts.mode == Mode::Interactive;
    app.spawn_init_worker(opts.roaming_dir, opts.local_dir, take_notice);
    if let Some(folder) = opts.folder.clone() {
        app.navigate_to(0, &folder);
    }

    // Show the window and present the first frame with GDI right now.
    unsafe {
        match opts.mode {
            Mode::Interactive => {
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = SetFocus(hwnd);
            }
            _ => {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
        }
    }
    window::paint_now(hwnd);
    let first_ms = opts.t_start.elapsed().as_secs_f64() * 1000.0;
    let label = format!("first frame ({}) presented", app.first_frame_backend);
    trace_at(&app, &label);

    match opts.mode {
        Mode::Bench => {
            // No folder: the empty shell frame is the cold-open result.
            if opts.folder.is_none() {
                let mem = process_memory();
                let _ = write_stdout_line(&app.cold_metric_json(first_ms, mem));
            }
            // The bench closes stdin after it reads the metric line.
            let bits = hwnd.0 as isize;
            let _ = std::thread::Builder::new()
                .name("stdin".into())
                .spawn(move || {
                    let mut s = String::new();
                    let _ = std::io::stdin().read_line(&mut s);
                    post_msg(bits, WM_CLOSE, 0, 0);
                });
            run_message_loop(app_ptr, hwnd, None);
            // Private temp files opened from archives are removed at exit.
            unsafe {
                let _ = std::fs::remove_dir_all(&(*app_ptr).archive_open_dir);
            }
            0
        }
        Mode::Stdio => {
            let bits = hwnd.0 as isize;
            let spawned = std::thread::Builder::new()
                .name("stdin".into())
                .spawn(move || {
                    let stdin = std::io::stdin();
                    let mut line = String::new();
                    loop {
                        line.clear();
                        match stdin.lock().read_line(&mut line) {
                            Ok(0) | Err(_) => break,
                            Ok(_) => match parse_command(&line) {
                                Some(Command::Quit) => break,
                                Some(cmd) => {
                                    if cmd_tx.send(cmd).is_ok() {
                                        post_msg(bits, WM_APP_CMD, 0, 0);
                                    }
                                }
                                None => continue,
                            },
                        }
                    }
                    // QUIT or end of input: close the window (WM_CLOSE posts WM_QUIT).
                    post_msg(bits, WM_CLOSE, 0, 0);
                });
            if spawned.is_err() {
                // Without stdin, quit at once instead of hanging the bench.
                post_msg(bits, WM_CLOSE, 0, 0);
            }
            run_message_loop(app_ptr, hwnd, Some(App::ready_json));
            unsafe {
                let _ = std::fs::remove_dir_all(&(*app_ptr).archive_open_dir);
            }
            0
        }
        Mode::Interactive => {
            run_message_loop(app_ptr, hwnd, None);
            unsafe {
                let _ = std::fs::remove_dir_all(&(*app_ptr).archive_open_dir);
            }
            0
        }
    }
}

/// Shared message loop. In stdio mode `ready` is printed once the Direct2D
/// backend and the settings worker are done (the first Direct2D frame is
/// already painted at that point).
///
/// The loop touches the app only through `app_ptr` (the same pointer the
/// window procedure gets from GWLP_USERDATA): the window procedure changes
/// the app while messages are dispatched, so no `&mut App` may be held across
/// `DispatchMessageW`.
fn run_message_loop(app_ptr: *mut App, hwnd: HWND, ready: Option<fn(&App) -> String>) {
    let mut ready_sent = false;
    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            if let Some(make) = ready {
                if !ready_sent && (*app_ptr).settings_loaded && (*app_ptr).backend_done {
                    ready_sent = true;
                    if !write_stdout_line(&make(&*app_ptr)) {
                        // The reader closed our stdout: leave instead of hanging.
                        post_msg(hwnd.0 as isize, WM_CLOSE, 0, 0);
                    }
                }
            }
        }
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
    }
}

impl App {
    fn spawn_init_worker(
        &mut self,
        roaming_dir: Option<PathBuf>,
        local_dir: Option<PathBuf>,
        take_notice: bool,
    ) {
        let (tx, rx) = std::sync::mpsc::channel::<InitMsg>();
        self.settings_rx = Some(rx);
        let hwnd_bits = self.hwnd.0 as isize;
        let t_start = self.t_start;
        let tracing = self.tracing;
        let trace_file = self.trace_file.clone();
        let spawned = std::thread::Builder::new()
            .name("settings".into())
            .spawn(move || {
                let settings = match &roaming_dir {
                    Some(d) => settings::load_or_create(&d.join("settings.toml")).0,
                    None => Settings::default(),
                };
                // Only a normal launch shows (and consumes) the crash notice;
                // bench/helper runs must not eat it.
                let notice = if take_notice {
                    local_dir.as_deref().and_then(crash::take_notice)
                } else {
                    None
                };
                let sidebar = load_sidebar_data();
                if tracing {
                    trace_write(
                        &trace_file,
                        &format!(
                            "[trace] {:>8.2} ms  settings + crash notice + sidebar read (worker)",
                            t_start.elapsed().as_secs_f64() * 1000.0
                        ),
                    );
                }
                if tx.send(InitMsg { settings, notice, sidebar }).is_ok() {
                    post_msg(hwnd_bits, WM_APP_SETTINGS, 0, 0);
                }
            });
        if spawned.is_err() {
            self.settings_rx = None;
            self.settings_loaded = true;
        }
    }

    fn emit_trace(&self, line: &str) {
        trace_write(&self.trace_file, line);
    }

    fn invalidate(&self) {
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(self.hwnd, None, false);
        }
    }

    /// Window title follows the focused pane's active tab folder.
    fn update_title(&mut self) {
        let folder = self
            .panes
            .get(self.focused)
            .map(|p| p.tabs.active().folder.clone())
            .unwrap_or(None);
        match folder {
            Some(f) => window::set_title(self.hwnd, &format!("CoreDir - {f}")),
            None => window::set_title(self.hwnd, "CoreDir"),
        }
    }

    /// Recompute pane, sidebar and list geometry from the client size.
    fn update_metrics(&mut self) {
        let (cw, ch) = window::client_size_px(self.hwnd);
        let scale = 96.0 / self.dpi;
        self.view_w = cw as f32 * scale;
        self.view_h = ch as f32 * scale;
        let top = content_top(self.notice.is_some());
        let rects = layout::pane_rects(self.view_w, self.view_h, top, self.sidebar.visible, self.panes.len());
        self.sidebar_rect = layout::sidebar_rect(self.view_w, self.view_h, top);
        for (p, r) in self.panes.iter_mut().zip(rects) {
            p.rect = r;
            p.layout = layout::pane_layout(r.l, r.r, r.t, r.b - r.t);
            p.rows_visible = visible_items_in(&p.layout, p.view);
            if p.list.load == LoadState::Ready {
                p.list.clamp_top(p.rows_visible);
            }
        }
        self.sidebar_rows = if self.sidebar.visible {
            layout::sidebar_rows(self.sidebar_rect, &self.sidebar)
        } else {
            Vec::new()
        };
    }

    /// Recompute tab boxes, breadcrumbs, rename box and caret positions with
    /// the measured text widths (needed for drawing and hit-testing).
    fn refresh_view_geometry(&mut self) {
        let measure = &mut self.measure;
        for p in self.panes.iter_mut() {
            let l = p.layout;
            p.tab_titles.clear();
            for t in &p.tabs.tabs {
                p.tab_titles.push(t.display_title());
            }
            let (boxes, plus) = layout::tab_boxes(l.x0, l.x1, l.tabs_top, l.tabs_bottom, &p.tab_titles, &mut |s: &str| {
                measure.width_dip(s)
            });
            p.tab_boxes = boxes;
            p.plus_rect = plus;
            let folder = p.list.folder.clone().unwrap_or_default();
            let sb = search_box(&l);
            // Breadcrumbs stay left of the search box.
            let crumb_x1 = (sb.l - 4.0).max(l.x0 + PAD);
            let (crumbs, ell) = layout::crumb_boxes(l.x0, crumb_x1, l.address_top, l.address_bottom - 1.0, &folder, &mut |s: &str| {
                measure.width_dip(s)
            });
            p.crumbs = crumbs;
            p.crumb_ellipsis = ell;
            p.search_caret_x = sb.l + 6.0 + measure.width_dip(p.search.edit.before_caret());
            let abox = address_box(&l);
            p.address_caret_x = abox.l + 6.0
                + match &p.address {
                    Some(a) => measure.width_dip(a.edit.before_caret()),
                    None => 0.0,
                };
            if let Some(r) = &p.rename {
                let active = p.tabs.active.min(p.tab_boxes.len().saturating_sub(1));
                let base = p
                    .tab_boxes
                    .get(active)
                    .map(|b| b.rect)
                    .unwrap_or(Rect::new(l.x0, l.tabs_top, l.x0 + 120.0, l.tabs_bottom));
                let tw = measure.width_dip(r.text());
                let want = (tw + 24.0).max(base.r - base.l).max(96.0);
                let right = (base.l + want).min(l.x1 - 4.0).max(base.l + 96.0).min(l.x1).max(base.l + 20.0);
                p.rename_rect = Rect::new(base.l, base.t + 1.0, right, base.b - 1.0);
                p.rename_caret_x = p.rename_rect.l + 5.0 + measure.width_dip(r.before_caret());
            }
            p.row_rename_rect = Rect::default();
            p.row_rename_caret_x = 0.0;
            if let Some(rr) = &p.row_rename {
                let cols = p.columns.layout(l.x0, l.x1);
                if let Some(top_idx) = p.list.pos_of(rr.row) {
                    let slot = top_idx.saturating_sub(p.list.top);
                    let (rx, rw, ry) = if p.view.is_icons() {
                        let body = Rect::new(l.x0, l.body_top, l.x1, l.body_bottom);
                        let gl = views::cell_layout(p.view, body);
                        let cr = views::cell_rect(p.view, body, gl.cols, slot);
                        if p.view == ViewMode::Tiles {
                            (cr.l + 10.0, (cr.r - cr.l - 20.0).max(60.0), cr.t + 8.0)
                        } else {
                            (cr.l + 6.0, (cr.r - cr.l - 12.0).max(60.0), cr.b - 20.0)
                        }
                    } else {
                        (
                            cols.name_l + 2.0,
                            (cols.name_r - cols.name_l - 4.0).max(60.0),
                            l.body_top + slot as f32 * ROW_H,
                        )
                    };
                    let w = (measure.width_dip(rr.edit.text()) + 14.0).max(60.0).min(rw);
                    let rect = Rect::new(rx, ry + 2.0, rx + w, ry + ROW_H - 2.0);
                    p.row_rename_rect = rect;
                    p.row_rename_caret_x = rect.l + 5.0 + measure.width_dip(rr.edit.before_caret());
                }
            }
        }
    }

    /// The window's single vertical scrollbar follows the focused pane.
    fn update_scrollbar(&self) {
        let p = &self.panes[self.focused];
        let total = p.list.arena.len();
        let page = p.rows_visible.max(1);
        let scrollable = p.list.load == LoadState::Ready && total > page;
        let si = SCROLLINFO {
            cbSize: std::mem::size_of::<SCROLLINFO>() as u32,
            fMask: SIF_RANGE | SIF_PAGE | SIF_POS | SIF_DISABLENOSCROLL,
            nMin: 0,
            nMax: if scrollable { total.saturating_sub(1).min(i32::MAX as usize) as i32 } else { 0 },
            nPage: if scrollable { page as u32 } else { 1 },
            nPos: if scrollable { p.list.top.min(i32::MAX as usize) as i32 } else { 0 },
            nTrackPos: 0,
        };
        unsafe {
            SetScrollInfo(self.hwnd, SB_VERT, &si, true);
        }
    }

    /// Start reading `raw` in pane `pi` on the worker. When the rows arrive
    /// `restore_top` is applied as the scroll position and `keep` remaps the
    /// selection by name (refresh). Returns true when the request went to the
    /// worker.
    fn start_open(&mut self, pi: usize, raw: &str, restore_top: Option<usize>, keep: Option<KeepSel>) -> bool {
        let full = to_full_path_utf16(raw);
        let folder = trim_folder(&String::from_utf16_lossy(&full));
        // A new folder closes the preview pane.
        if self.preview.open {
            self.preview.reset();
        }
        self.archive_warning = None;
        if self.drag.as_ref().map_or(false, |d| d.pane == pi) {
            self.drag = None;
            self.marquee = None;
        }
        self.list_gen += 1;
        let gen = self.list_gen;
        let password = self.archive_password.clone();
        let show_hidden = self.settings.show_hidden;
        let request = {
            let p = &mut self.panes[pi];
            p.list.begin_load(folder);
            p.restore_top = restore_top;
            p.keep = keep;
            p.address = None;
            p.rename = None;
            p.row_rename = None;
            reset_pane_search(p);
            p.miller.clear();
            p.miller_active = 0;
            p.list_gen = gen;
            let arena = Some(std::mem::take(&mut p.list.arena));
            ListRequest { generation: gen, folder: Some(full), sort: p.list.sort, arena, password, show_hidden }
        };
        unsafe {
            let _ = KillTimer(self.hwnd, SEARCH_TIMER_ID);
        }
        self.update_title();
        let started = match &self.list_pool {
            Some(pool) => {
                pool.request(request);
                true
            }
            None => {
                let p = &mut self.panes[pi];
                let rows_visible = p.rows_visible;
                p.list.adopt_open(
                    request.arena.unwrap_or_default(),
                    Some("The folder reader is not available".into()),
                    rows_visible,
                );
                p.restore_top = None;
                p.keep = None;
                false
            }
        };
        self.update_scrollbar();
        self.invalidate();
        trace_at(self, &format!("open requested: {}", self.panes[pi].list.folder.as_deref().unwrap_or("")));
        started
    }

    /// Navigate pane `pi` to `raw` as a new history step (address bar,
    /// sidebar, Enter on a folder, helper `OPEN`). Re-entering the folder that
    /// is already listed reloads it and keeps the scroll position and the
    /// selection by name.
    fn navigate_to(&mut self, pi: usize, raw: &str) -> bool {
        let full = to_full_path_utf16(raw);
        let folder = trim_folder(&String::from_utf16_lossy(&full));
        if folder.is_empty() {
            return false;
        }
        // A navigation clears the last extraction error shown in the status bar.
        self.extract.error = None;
        self.recent.add(&folder);
        self.save_recent();
        let (same_ready, keep, top) = {
            let p = &mut self.panes[pi];
            p.tabs.active_mut().navigate_to(&folder);
            let same_ready = p.list.folder.as_deref() == Some(folder.as_str()) && p.list.load == LoadState::Ready;
            let keep = if same_ready { Some(KeepSel::capture(&p.list)) } else { None };
            let top = if same_ready { p.list.top } else { p.tabs.active().top };
            (same_ready, keep, top)
        };
        let target = if same_ready {
            self.panes[pi].list.folder.clone().unwrap_or(folder)
        } else {
            folder
        };
        self.start_open(pi, &target, Some(top), keep)
    }

    fn go_back(&mut self, pi: usize) -> bool {
        let target = self.panes[pi].tabs.active_mut().back();
        let Some(target) = target else { return false };
        self.recent.add(&target);
        self.save_recent();
        let top = self.panes[pi].tabs.active().top;
        self.start_open(pi, &target, Some(top), None)
    }

    fn go_forward(&mut self, pi: usize) -> bool {
        let target = self.panes[pi].tabs.active_mut().forward();
        let Some(target) = target else { return false };
        self.recent.add(&target);
        self.save_recent();
        let top = self.panes[pi].tabs.active().top;
        self.start_open(pi, &target, Some(top), None)
    }

    fn go_up(&mut self, pi: usize) -> bool {
        let parent = self.panes[pi].tabs.active_mut().up();
        let Some(parent) = parent else { return false };
        self.recent.add(&parent);
        self.save_recent();
        let top = self.panes[pi].tabs.active().top;
        self.start_open(pi, &parent, Some(top), None)
    }

    /// F5 / Ctrl+R: read the current folder again. The scroll position stays;
    /// the selection, focus and anchor stay on the rows whose names still
    /// exist.
    fn refresh(&mut self, pi: usize) -> bool {
        let p = &self.panes[pi];
        let Some(folder) = p.list.folder.clone() else { return false };
        if p.list.load == LoadState::Loading {
            return false;
        }
        let (keep, top) = if p.list.load == LoadState::Ready {
            (Some(KeepSel::capture(&p.list)), p.list.top)
        } else {
            (None, 0)
        };
        self.start_open(pi, &folder, Some(top), keep)
    }

    /// Copy the visible list state (scroll, sort) into the active tab.
    fn save_active_tab(&mut self, pi: usize) {
        let p = &mut self.panes[pi];
        let idx = p.tabs.active;
        let t = &mut p.tabs.tabs[idx];
        t.top = p.list.top;
        t.sort = p.list.sort;
    }

    /// Re-sort the loaded list of pane `pi` on the worker.
    fn start_sort(&mut self, pi: usize) -> bool {
        if self.panes[pi].list.load != LoadState::Ready || self.list_pool.is_none() {
            return false;
        }
        self.list_gen += 1;
        let gen = self.list_gen;
        let show_hidden = self.settings.show_hidden;
        let request = {
            let p = &mut self.panes[pi];
            let arena = std::mem::take(&mut p.list.arena);
            p.list.begin_sort();
            p.list_gen = gen;
            ListRequest { generation: gen, folder: None, sort: p.list.sort, arena: Some(arena), password: None, show_hidden }
        };
        if let Some(pool) = &self.list_pool {
            pool.request(request);
        }
        true
    }

    /// Interactive header click: same column toggles the direction, a new
    /// column starts ascending. No reply is sent.
    fn click_header(&mut self, pi: usize, key: SortKey) {
        let old = self.panes[pi].list.sort;
        let desc = if old.key == key { !old.descending } else { false };
        {
            let p = &mut self.panes[pi];
            p.list.sort.key = key;
            p.list.sort.descending = desc;
            p.tabs.active_mut().sort = p.list.sort;
        }
        self.pending = None;
        if !self.start_sort(pi) && self.panes[pi].list.load != LoadState::Sorting {
            self.invalidate();
        }
    }

    /// Make the pane's list show its active tab (after a tab switch, new,
    /// duplicate, or close). Reuses the loaded list when the folder and sort
    /// match; otherwise re-sorts or re-reads the folder. Returns true when
    /// worker work was started.
    fn sync_to_active_tab(&mut self, pi: usize) -> bool {
        let rows_visible = self.panes[pi].rows_visible;
        let (folder, sort, top) = {
            let t = self.panes[pi].tabs.active();
            (t.folder.clone(), t.sort, t.top)
        };
        let (prev_sort, same_ready, same_sorting) = {
            let p = &mut self.panes[pi];
            let prev = p.list.sort;
            p.list.sort = sort;
            p.address = None;
            p.rename = None;
            let same_folder = p.list.folder == folder;
            (prev, same_folder && p.list.load == LoadState::Ready, same_folder && p.list.load == LoadState::Sorting)
        };
        if same_ready || same_sorting {
            {
                let p = &mut self.panes[pi];
                if prev_sort != sort || same_sorting {
                    p.restore_top = Some(top);
                    p.keep = None;
                } else {
                    p.list.reset_view(top, rows_visible);
                }
            }
            if prev_sort != sort || same_sorting {
                if same_ready {
                    self.start_sort(pi);
                }
                self.update_scrollbar();
                self.invalidate();
                return true;
            }
            self.update_title();
            self.update_scrollbar();
            self.invalidate();
            return false;
        }
        self.open_tab_folder(pi, folder, top)
    }

    /// Show the folder of the active tab in pane `pi` (`None` = blank tab).
    fn open_tab_folder(&mut self, pi: usize, folder: Option<String>, top: usize) -> bool {
        match folder {
            None => {
                let p = &mut self.panes[pi];
                p.list.reset_none();
                p.restore_top = None;
                p.keep = None;
                p.list_gen = 0;
                p.address = None;
                p.rename = None;
                p.row_rename = None;
                p.miller.clear();
                p.miller_active = 0;
                self.update_title();
                self.update_scrollbar();
                self.invalidate();
                false
            }
            Some(f) => self.start_open(pi, &f, Some(top), None),
        }
    }
}

impl App {
    fn tab_new(&mut self, pi: usize) -> bool {
        self.save_active_tab(pi);
        {
            let p = &mut self.panes[pi];
            p.tabs.new_tab();
        }
        self.sync_to_active_tab(pi)
    }

    fn tab_dup(&mut self, pi: usize) -> bool {
        self.save_active_tab(pi);
        {
            let p = &mut self.panes[pi];
            p.tabs.duplicate();
        }
        self.sync_to_active_tab(pi)
    }

    fn tab_goto(&mut self, pi: usize, idx: usize) -> bool {
        self.save_active_tab(pi);
        let changed = self.panes[pi].tabs.select(idx);
        if changed {
            self.sync_to_active_tab(pi)
        } else {
            false
        }
    }

    fn tab_step(&mut self, pi: usize, forward: bool) -> bool {
        self.save_active_tab(pi);
        let changed = {
            let t = &mut self.panes[pi].tabs;
            if forward {
                t.next()
            } else {
                t.prev()
            }
        };
        if changed {
            self.sync_to_active_tab(pi)
        } else {
            false
        }
    }

    fn tab_move(&mut self, pi: usize, from: usize, to: usize) -> bool {
        self.save_active_tab(pi);
        let changed = self.panes[pi].tabs.move_tab(from, to);
        if changed {
            self.invalidate();
        }
        changed
    }

    fn tab_shift(&mut self, pi: usize, dir: i32) -> bool {
        self.save_active_tab(pi);
        let changed = self.panes[pi].tabs.shift_active(dir);
        if changed {
            self.invalidate();
        }
        changed
    }

    /// Close tab `idx` of pane `pi`. Closing the last tab of a dual pane
    /// closes that pane; closing the last tab of the only pane leaves one
    /// blank tab. Returns true when worker work was started.
    fn tab_close(&mut self, pi: usize, idx: usize) -> bool {
        self.save_active_tab(pi);
        let res = self.panes[pi].tabs.close(idx);
        if res.was_last {
            if self.panes.len() == 2 {
                self.panes.remove(pi);
                self.focused = 0;
                self.drag = None;
                self.marquee = None;
                self.tab_press = None;
                self.update_metrics();
                self.update_title();
                self.update_scrollbar();
                self.invalidate();
                return false;
            }
            let sort = self.panes[pi].list.sort;
            {
                let p = &mut self.panes[pi];
                p.tabs.reset_blank(sort);
                p.list.reset_none();
                p.list.sort = sort;
                p.restore_top = None;
                p.keep = None;
                p.list_gen = 0;
                p.address = None;
                p.rename = None;
            }
            self.update_title();
            self.update_scrollbar();
            self.invalidate();
            return false;
        }
        if res.active_changed {
            self.sync_to_active_tab(pi)
        } else {
            self.invalidate();
            false
        }
    }

    fn begin_rename(&mut self, pi: usize) {
        let title = self.panes[pi].tabs.active().display_title();
        let p = &mut self.panes[pi];
        p.address = None;
        p.rename = Some(TextEdit::new(&title));
        self.invalidate();
    }

    fn commit_rename(&mut self, pi: usize) {
        if let Some(edit) = self.panes[pi].rename.take() {
            let idx = self.panes[pi].tabs.active;
            self.panes[pi].tabs.rename(idx, edit.text());
        }
        self.invalidate();
    }

    fn cancel_rename(&mut self, pi: usize) {
        if self.panes[pi].rename.take().is_some() {
            self.invalidate();
        }
    }

    /// Commit a tab title without the inline editor (helper `TAB rename`).
    fn commit_title(&mut self, pi: usize, text: &str) {
        let idx = self.panes[pi].tabs.active;
        self.panes[pi].tabs.rename(idx, text);
        self.invalidate();
    }

    fn begin_address_edit(&mut self, pi: usize) {
        self.address_debounce = None;
        let current = {
            let p = &self.panes[pi];
            p.list.folder.clone().or_else(|| p.tabs.active().folder.clone())
        };
        let edit = AddressEdit::new(current.as_deref(), &self.recent);
        let p = &mut self.panes[pi];
        p.rename = None;
        p.search.focused = false;
        p.search.suggestions.clear();
        p.search.sel = None;
        p.address = Some(edit);
        self.invalidate();
    }

    /// Enter in the address bar (or a click on a suggestion): navigate the
    /// focused pane to the accepted text. Returns true when reading started.
    fn commit_address(&mut self, pi: usize) -> bool {
        self.address_debounce = None;
        let Some(edit) = self.panes[pi].address.take() else { return false };
        let text = edit.accepted();
        let text = text.trim().to_string();
        if text.is_empty() {
            self.invalidate();
            return false;
        }
        self.navigate_to(pi, &text)
    }

    fn cancel_address(&mut self, pi: usize) {
        self.address_debounce = None;
        if self.panes[pi].address.take().is_some() {
            self.invalidate();
        }
    }

    /// Make pane `pi` the focused pane (keyboard, scrollbar, status text).
    fn focus_pane(&mut self, pi: usize) {
        if pi >= self.panes.len() || pi == self.focused {
            return;
        }
        self.address_debounce = None;
        for (i, p) in self.panes.iter_mut().enumerate() {
            p.address = None;
            p.rename = None;
            if i != pi {
                p.search.focused = false;
                p.search.suggestions.clear();
                p.search.sel = None;
            }
        }
        self.focused = pi;
        self.drag = None;
        self.marquee = None;
        self.tab_press = None;
        self.update_title();
        self.update_scrollbar();
        self.invalidate();
    }

    /// Toggle or set the dual pane. Turning it on adds a right pane with one
    /// tab on the focused tab's folder and sort; turning it off drops the
    /// right pane (its rows are freed). Returns true when reading started.
    fn set_dual(&mut self, on: bool) -> bool {
        if on == (self.panes.len() == 2) {
            return false;
        }
        if !on {
            self.save_active_tab(self.focused);
            self.panes.pop();
            self.focused = 0;
            for p in self.panes.iter_mut() {
                p.address = None;
                p.rename = None;
            }
            self.drag = None;
            self.marquee = None;
            self.tab_press = None;
            self.update_metrics();
            self.update_title();
            self.update_scrollbar();
            self.invalidate();
            return false;
        }
        self.save_active_tab(self.focused);
        let (folder, sort) = {
            let t = self.panes[self.focused].tabs.active();
            (t.folder.clone(), t.sort)
        };
        self.panes.push(Pane::new(folder.clone(), sort));
        self.update_metrics();
        self.update_title();
        self.update_scrollbar();
        self.invalidate();
        match folder {
            Some(f) => self.start_open(1, &f, Some(0), None),
            None => false,
        }
    }

    /// Collapse or show the sidebar (F4 / `SIDEBAR`).
    fn set_sidebar(&mut self, visible: bool) {
        if self.sidebar.visible == visible {
            return;
        }
        self.sidebar.visible = visible;
        self.update_metrics();
        self.update_scrollbar();
        self.invalidate();
    }

    fn dismiss_notice(&mut self) {
        if self.notice.take().is_some() {
            self.update_metrics();
            self.update_scrollbar();
            self.invalidate();
        }
    }

    fn scroll_to(&mut self, pi: usize, top: usize) {
        let rows_visible = self.panes[pi].rows_visible;
        {
            let p = &mut self.panes[pi];
            p.list.top = top;
            p.list.clamp_top(rows_visible);
        }
        if pi == self.focused {
            self.update_scrollbar();
        }
        self.invalidate();
    }

    fn on_vscroll(&mut self, code: u32) {
        let pi = self.focused;
        let (visible, cur, max_top) = {
            let p = &self.panes[pi];
            let visible = p.rows_visible.max(1);
            let total = p.list.arena.len();
            (visible, p.list.top, total.saturating_sub(visible))
        };
        let new_top = if code == SB_LINEUP.0 as u32 {
            cur.saturating_sub(1)
        } else if code == SB_LINEDOWN.0 as u32 {
            (cur + 1).min(max_top)
        } else if code == SB_PAGEUP.0 as u32 {
            cur.saturating_sub(visible)
        } else if code == SB_PAGEDOWN.0 as u32 {
            (cur + visible).min(max_top)
        } else if code == SB_TOP.0 as u32 {
            0
        } else if code == SB_BOTTOM.0 as u32 {
            max_top
        } else if code == SB_THUMBTRACK.0 as u32 || code == SB_THUMBPOSITION.0 as u32 {
            let mut si = SCROLLINFO {
                cbSize: std::mem::size_of::<SCROLLINFO>() as u32,
                fMask: SIF_TRACKPOS,
                ..Default::default()
            };
            if unsafe { GetScrollInfo(self.hwnd, SB_VERT, &mut si) }.is_ok() {
                si.nTrackPos.max(0) as usize
            } else {
                cur
            }
        } else {
            return;
        };
        self.scroll_to(pi, new_top.min(max_top));
    }

    fn on_wheel(&mut self, delta: i32) {
        self.wheel_acc += delta;
        let mut steps = 0i32;
        while self.wheel_acc >= 120 {
            steps += 1;
            self.wheel_acc -= 120;
        }
        while self.wheel_acc <= -120 {
            steps -= 1;
            self.wheel_acc += 120;
        }
        if steps == 0 {
            return;
        }
        let pi = self.focused;
        let (top, max_top) = {
            let p = &self.panes[pi];
            (p.list.top, p.list.arena.len().saturating_sub(p.rows_visible.max(1)))
        };
        let new_top = (top as i64 - steps as i64 * WHEEL_ROWS as i64).clamp(0, max_top as i64) as usize;
        self.scroll_to(pi, new_top);
    }
}

impl App {
    /// Archive reference of the focused pane's folder (None in normal folders
    /// or while a search result list is shown).
    fn archive_ref(&self, pi: usize) -> Option<coredir_archive::ArchiveRef> {
        let p = &self.panes[pi];
        if p.search.results.is_some() {
            return None;
        }
        let folder = p.list.folder.as_deref()?;
        coredir_archive::split_archive_path(folder)
    }

    /// Show a notice and return true when the pane shows a folder inside an
    /// archive, where rename/delete/copy/new are not available.
    fn block_in_archive(&mut self, pi: usize, what: &str) -> bool {
        if self.archive_ref(pi).is_some() {
            self.show_error(format!("{what} is not available inside an archive. Extract the items first."));
            return true;
        }
        false
    }

    /// Extract reply for a command rejected because another extraction is
    /// still running; it does not touch the running job's state.
    fn extract_busy_json(&self, elapsed_ms: f64) -> String {
        format!(
            "{{\"event\":\"metric\",\"kind\":\"extract\",\"ok\":false,\"canceled\":false,\"ms\":{elapsed_ms:.2},\"files\":0,\"bytes\":0,\"dest\":\"\",\"error\":\"An extraction is already running.\",\"path\":null,\"running\":true}}"
        )
    }

    fn next_archive_temp_dir(&mut self) -> PathBuf {
        self.archive_open_seq += 1;
        self.archive_open_dir.join(self.archive_open_seq.to_string())
    }

    /// Folder next to an archive file used by the "Extract all" actions:
    /// `D:\\x\\a.zip` -> `D:\\x\\a`, `D:\\x\\a.tar.gz` -> `D:\\x\\a`.
    /// When that folder already exists, `a (2)`, `a (3)` ... is used, so an
    /// existing folder is never merged into or overwritten.
    fn default_extract_dest(archive: &str) -> Option<String> {
        let p = Path::new(archive);
        let parent = p.parent()?;
        let name = p.file_name()?.to_string_lossy().into_owned();
        let mut stem = name.as_str();
        for ext in [".tar.gz", ".tgz", ".zip", ".7z", ".rar", ".tar"] {
            if stem.len() > ext.len() && stem[stem.len() - ext.len()..].eq_ignore_ascii_case(ext) {
                stem = &stem[..stem.len() - ext.len()];
                break;
            }
        }
        let stem = stem.trim();
        let stem = if stem.is_empty() { "archive" } else { stem };
        let mut dest = parent.join(stem);
        if dest.exists() {
            let mut n = 2;
            loop {
                let next = parent.join(format!("{stem} ({n})"));
                if !next.exists() || n >= 10_000 {
                    dest = next;
                    break;
                }
                n += 1;
            }
        }
        Some(dest.to_string_lossy().to_string())
    }

    /// Extract the open archive folder to the folder next to the archive file.
    /// Returns true when the extraction started.
    fn extract_default(&mut self, selected: bool) -> bool {
        if self.extract.running {
            self.show_error("An extraction is already running.".into());
            return false;
        }
        let pi = self.focused;
        let Some(ar) = self.archive_ref(pi) else {
            self.extract_fail("Open an archive first.");
            return false;
        };
        let Some(dest) = Self::default_extract_dest(&ar.archive) else {
            self.extract_fail("Cannot choose a destination folder for this archive.");
            return false;
        };
        if self.start_extract(Some(dest.clone()), selected, None, false) {
            self.notice = Some(format!("Extracting to {dest}..."));
            self.update_metrics();
            self.invalidate();
            true
        } else {
            let msg = self.extract.error.clone().unwrap_or_else(|| "The extraction could not start.".into());
            self.show_error(msg);
            false
        }
    }

    /// Right-click inside an archive folder: extract menu (all / selected / cancel).
    fn show_archive_menu(&mut self) {
        let mut pt = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
        }
        let cmd = shellglue::show_archive_menu(self.hwnd, pt.x, pt.y, self.extract.running);
        match cmd {
            shellglue::ARCHIVE_MENU_EXTRACT_ALL => {
                let _ = self.extract_default(false);
            }
            shellglue::ARCHIVE_MENU_EXTRACT_SEL => {
                let _ = self.extract_default(true);
            }
            shellglue::ARCHIVE_MENU_CANCEL => {
                if let Some(sh) = &self.extract.shared {
                    sh.canceled.store(true, Ordering::Relaxed);
                }
                self.notice = Some("Canceling the extraction...".into());
                self.update_metrics();
                self.invalidate();
            }
            _ => {}
        }
    }

    /// Extract a whole archive file into `dest` (right-click "Extract all...").
    fn start_extract_archive_file(&mut self, path: &str, dest: String) -> bool {
        // Do not touch `self.extract` here: a running job keeps its cancel
        // handle and state until its own reply arrives.
        if self.extract.running {
            self.show_error("An extraction is already running.".into());
            return false;
        }
        let Some(ar) = coredir_archive::split_archive_path(path) else {
            self.extract_fail("Not an archive file.");
            return false;
        };
        let dest_label = dest.clone();
        self.spawn_extract_job(ar.archive, Vec::new(), PathBuf::from(dest), dest_label, false, false, true)
    }

    /// Mark an extraction as failed before its worker started.
    fn extract_fail(&mut self, msg: &str) {
        let ui = &mut self.extract;
        ui.running = false;
        ui.ok = false;
        ui.canceled = false;
        ui.files = 0;
        ui.files_total = 0;
        ui.bytes = 0;
        ui.bytes_total = 0;
        ui.path = None;
        ui.shared = None;
        ui.error = Some(msg.to_string());
    }

    /// Start extracting the current archive folder (all rows or the selected
    /// rows), or one named entry, on a worker thread. Returns false when the
    /// extraction could not start (the error is in `self.extract`).
    fn start_extract(
        &mut self,
        dest: Option<String>,
        selected: bool,
        single: Option<String>,
        open_after: bool,
    ) -> bool {
        // One extraction at a time: a second request must not overwrite the
        // running job's state or its pending reply.
        if self.extract.running {
            return false;
        }
        let pi = self.focused;
        let Some(ar) = self.archive_ref(pi) else {
            self.extract_fail("Open an archive first.");
            return false;
        };
        let mut names: Vec<String> = Vec::new();
        let is_single = single.is_some();
        if let Some(name) = &single {
            names.push(join_archive_entry(&ar.inner, name));
        } else {
            let p = &self.panes[pi];
            let rows: Vec<u32> = if selected { p.list.sel.clone() } else { p.list.arena.order().to_vec() };
            if selected && rows.is_empty() {
                self.extract_fail("Select the items to extract first.");
                return false;
            }
            if rows.is_empty() {
                self.extract_fail("This folder is empty.");
                return false;
            }
            for r in rows {
                let nm = p.list.arena.name(r as usize).to_string();
                names.push(join_archive_entry(&ar.inner, &nm));
            }
        }
        let (dest_dir, dest_label) = if is_single {
            (self.next_archive_temp_dir(), String::new())
        } else {
            let d = dest.unwrap_or_default();
            if d.trim().is_empty() {
                self.extract_fail("No destination folder was given.");
                return false;
            }
            (PathBuf::from(&d), d)
        };
        self.spawn_extract_job(ar.archive.clone(), names, dest_dir, dest_label, is_single, open_after, false)
    }

    /// Start the extraction worker for one archive. `names` holds the entry
    /// paths to extract (with their children); `all_entries` extracts every
    /// entry (used when the archive file itself is not open in a pane).
    #[allow(clippy::too_many_arguments)]
    fn spawn_extract_job(
        &mut self,
        archive: String,
        names: Vec<String>,
        dest_dir: PathBuf,
        dest_label: String,
        is_single: bool,
        open_after: bool,
        all_entries: bool,
    ) -> bool {
        let password = self.archive_password.clone();
        let shared = Arc::new(ExtractShared {
            canceled: AtomicBool::new(false),
            files_total: AtomicU64::new(0),
            bytes_total: AtomicU64::new(0),
            files_done: AtomicU64::new(0),
            bytes_done: AtomicU64::new(0),
        });
        let shared2 = Arc::clone(&shared);
        let tx = self.extract.tx.clone();
        let hwnd_bits = self.hwnd.0 as isize;
        self.extract.running = true;
        self.extract.ok = true;
        self.extract.canceled = false;
        self.extract.files = 0;
        self.extract.files_total = 0;
        self.extract.bytes = 0;
        self.extract.bytes_total = 0;
        self.extract.ms = 0.0;
        self.extract.dest = dest_label.clone();
        self.extract.path = None;
        self.extract.error = None;
        self.extract.open_after = open_after;
        self.extract.shared = Some(Arc::clone(&shared));
        self.invalidate();
        let spawned = std::thread::Builder::new().name("extract".into()).spawn(move || {
            let started = Instant::now();
            let mut last_files = 0u64;
            let mut last_bytes = 0u64;
            let result: Result<(coredir_archive::ExtractReport, Option<PathBuf>), String> = if is_single {
                match coredir_archive::extract_single(&archive, &names[0], &dest_dir, password.as_deref()) {
                    Ok(path) => {
                        let sz = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                        Ok((coredir_archive::ExtractReport { files: 1, bytes: sz, canceled: false }, Some(path)))
                    }
                    Err(e) => {
                        if shared2.canceled.load(Ordering::Relaxed) {
                            Ok((coredir_archive::ExtractReport { files: 0, bytes: 0, canceled: true }, None))
                        } else {
                            Err(e)
                        }
                    }
                }
            } else {
                let set: HashSet<String> = names.into_iter().collect();
                let filter = move |name: &str, _is_dir: bool| -> bool {
                    if all_entries || set.contains(name) {
                        return true;
                    }
                    let mut idx = 0usize;
                    while let Some(pos) = name[idx..].find('/') {
                        let end = idx + pos;
                        if set.contains(&name[..end]) {
                            return true;
                        }
                        idx = end + 1;
                    }
                    false
                };
                let cancel = &shared2.canceled;
                let mut progress = |p: &coredir_archive::ExtractProgress| {
                    shared2.files_total.store(p.files_total, Ordering::Relaxed);
                    shared2.bytes_total.store(p.bytes_total, Ordering::Relaxed);
                    shared2.files_done.store(p.files_done, Ordering::Relaxed);
                    shared2.bytes_done.store(p.bytes_done, Ordering::Relaxed);
                    last_files = p.files_done;
                    last_bytes = p.bytes_done;
                };
                coredir_archive::extract_wanted(
                    &archive,
                    &dest_dir,
                    Some(&filter),
                    password.as_deref(),
                    cancel,
                    &mut progress,
                )
                .map(|rep| (rep, None))
            };
            let ms = started.elapsed().as_secs_f64() * 1000.0;
            let done = match result {
                Ok((rep, path)) => ExtractDone {
                    ok: true,
                    canceled: rep.canceled,
                    files: rep.files.max(last_files),
                    bytes: rep.bytes.max(last_bytes),
                    ms,
                    dest: dest_label,
                    path: path.map(|p| p.to_string_lossy().to_string()),
                    error: None,
                    open_after,
                },
                Err(e) => ExtractDone {
                    ok: false,
                    canceled: shared2.canceled.load(Ordering::Relaxed),
                    files: last_files,
                    bytes: last_bytes,
                    ms,
                    dest: dest_label,
                    path: None,
                    error: Some(e),
                    open_after,
                },
            };
            let _ = tx.send(done);
            post_msg(hwnd_bits, WM_APP_ARCHIVE, 0, 0);
        });
        if spawned.is_err() {
            self.extract_fail("The extraction worker could not start.");
            return false;
        }
        true
    }

    fn on_archive_msg(&mut self) {
        loop {
            let done = match self.extract.rx.try_recv() {
                Ok(d) => d,
                Err(_) => break,
            };
            self.extract.running = false;
            self.extract.ok = done.ok;
            self.extract.canceled = done.canceled;
            self.extract.files = done.files;
            self.extract.bytes = done.bytes;
            self.extract.ms = done.ms;
            self.extract.dest = done.dest.clone();
            self.extract.path = done.path.clone();
            self.extract.error = done.error.clone();
            self.extract.open_after = done.open_after;
            if let Some(sh) = &self.extract.shared {
                self.extract.files_total = sh.files_total.load(Ordering::Relaxed);
                self.extract.bytes_total = sh.bytes_total.load(Ordering::Relaxed);
            }
            self.extract.shared = None;
            if done.ok && !done.canceled {
                if let Some(path) = done.path {
                    self.archive_open_temp = Some(path.clone());
                    if done.open_after {
                        self.shell_queue.push_back(path);
                    }
                }
                if !done.dest.is_empty() {
                    self.notice = Some(format!("Extracted {} file(s) to {}.", done.files, done.dest));
                    self.update_metrics();
                }
            } else if !done.ok {
                if let Some(e) = &done.error {
                    self.show_error(format!("The archive action did not finish. {e}"));
                }
            }
        }
    }

    fn extract_json(&self, elapsed_ms: f64) -> String {
        let mut s = String::with_capacity(256);
        let _ = write!(
            s,
            "{{\"event\":\"metric\",\"kind\":\"extract\",\"ok\":{},\"canceled\":{},\"ms\":{elapsed_ms:.2},\"files\":{},\"bytes\":{},\"dest\":{},\"error\":",
            self.extract.ok,
            self.extract.canceled,
            self.extract.files,
            self.extract.bytes,
            json_str(&self.extract.dest)
        );
        push_json_opt(&mut s, self.extract.error.as_deref());
        s.push_str(",\"path\":");
        push_json_opt(&mut s, self.extract.path.as_deref());
        s.push_str(",\"running\":");
        s.push_str(if self.extract.running { "true" } else { "false" });
        s.push('}');
        s
    }

    /// Open a file row: inside an archive extract it to the private temp
    /// folder and open it with the shell; an archive file opens as a folder;
    /// other files go to the shell directly.
    fn open_file_row(&mut self, pi: usize, row: u32) {
        if self.archive_ref(pi).is_some() {
            if self.extract.running {
                self.show_error("An extraction is already running.".into());
                return;
            }
            let name = self.panes[pi].list.arena.name(row as usize).to_string();
            let _ = self.start_extract(None, false, Some(name), true);
            return;
        }
        let path = self.row_path(pi, row);
        if path.is_empty() {
            return;
        }
        if coredir_archive::format_of(&path).is_some()
            && std::fs::metadata(&path).map(|m| m.is_file()).unwrap_or(false)
        {
            let _ = self.navigate_to(pi, &path);
            return;
        }
        self.shell_queue.push_back(path);
    }

    /// Run one helper command and schedule the reply. Win32 calls (window
    /// resize, painting, stdin) run later in the caller with no app borrow.
    fn exec_helper(&mut self, cmd: Command) -> HelperReply {
        match cmd {
            Command::Quit => HelperReply::None,
            Command::Status => HelperReply::Status,
            Command::Dismiss => {
                self.pending = None;
                self.dismiss_notice();
                HelperReply::Status
            }
            Command::Resize(w, h) => HelperReply::Resize(w, h),
            Command::Open(path) => {
                let started = Instant::now();
                self.pending = None;
                let async_started = self.navigate_to(self.focused, &path);
                self.pending = Some(Pending::Open { started });
                if async_started {
                    HelperReply::Pending
                } else {
                    HelperReply::PaintPending
                }
            }
            Command::Scroll(top) => {
                self.pending = None;
                let pi = self.focused;
                self.scroll_to(pi, top);
                HelperReply::Scroll
            }
            Command::Sort(key, desc) => {
                self.pending = None;
                let pi = self.focused;
                let changed = {
                    let p = &mut self.panes[pi];
                    let old = p.list.sort;
                    p.list.sort.key = key;
                    p.list.sort.descending = desc;
                    if p.list.sort != old {
                        p.tabs.active_mut().sort = p.list.sort;
                        true
                    } else {
                        false
                    }
                };
                if changed && self.start_sort(pi) {
                    self.pending = Some(Pending::Status);
                    HelperReply::Pending
                } else {
                    self.invalidate();
                    HelperReply::Status
                }
            }
            Command::Folders(first) => {
                self.pending = None;
                let pi = self.focused;
                let changed = {
                    let p = &mut self.panes[pi];
                    if p.list.sort.folders_first == first {
                        false
                    } else {
                        p.list.sort.folders_first = first;
                        p.tabs.active_mut().sort = p.list.sort;
                        true
                    }
                };
                if changed && self.start_sort(pi) {
                    self.pending = Some(Pending::Status);
                    HelperReply::Pending
                } else {
                    self.invalidate();
                    HelperReply::Status
                }
            }
            Command::TabNew => {
                self.pending = None;
                let a = self.tab_new(self.focused);
                self.helper_after(a)
            }
            Command::TabDup => {
                self.pending = None;
                let a = self.tab_dup(self.focused);
                self.helper_after(a)
            }
            Command::TabNext => {
                self.pending = None;
                let a = self.tab_step(self.focused, true);
                self.helper_after(a)
            }
            Command::TabPrev => {
                self.pending = None;
                let a = self.tab_step(self.focused, false);
                self.helper_after(a)
            }
            Command::TabSelect(n) => {
                self.pending = None;
                let idx = n.saturating_sub(1);
                let a = self.tab_goto(self.focused, idx);
                self.helper_after(a)
            }
            Command::TabClose => {
                self.pending = None;
                let pi = self.focused;
                let idx = self.panes[pi].tabs.active;
                let a = self.tab_close(pi, idx);
                self.helper_after(a)
            }
            Command::TabMove(from, to) => {
                self.pending = None;
                self.tab_move(self.focused, from.saturating_sub(1), to.saturating_sub(1));
                HelperReply::Status
            }
            Command::TabRename(None) => {
                self.pending = None;
                self.begin_rename(self.focused);
                HelperReply::Status
            }
            Command::TabRename(Some(text)) => {
                self.pending = None;
                let pi = self.focused;
                self.commit_title(pi, &text);
                HelperReply::Status
            }
            Command::PaneToggle => {
                self.pending = None;
                let on = self.panes.len() != 2;
                let a = self.set_dual(on);
                self.helper_after(a)
            }
            Command::PaneOn => {
                self.pending = None;
                let a = self.set_dual(true);
                self.helper_after(a)
            }
            Command::PaneOff => {
                self.pending = None;
                let a = self.set_dual(false);
                self.helper_after(a)
            }
            Command::PaneLeft => {
                self.pending = None;
                self.focus_pane(0);
                HelperReply::Status
            }
            Command::PaneRight => {
                self.pending = None;
                if self.panes.len() == 2 {
                    self.focus_pane(1);
                }
                HelperReply::Status
            }
            Command::NavBack => {
                self.pending = None;
                let a = self.go_back(self.focused);
                self.helper_after(a)
            }
            Command::NavForward => {
                self.pending = None;
                let a = self.go_forward(self.focused);
                self.helper_after(a)
            }
            Command::NavUp => {
                self.pending = None;
                let a = self.go_up(self.focused);
                self.helper_after(a)
            }
            Command::Refresh => {
                self.pending = None;
                let a = self.refresh(self.focused);
                self.helper_after(a)
            }
            Command::Sidebar(mode) => {
                self.pending = None;
                let v = mode.unwrap_or(!self.sidebar.visible);
                self.set_sidebar(v);
                HelperReply::Status
            }
            Command::AddressEdit => {
                self.pending = None;
                self.begin_address_edit(self.focused);
                HelperReply::Status
            }
            Command::View(v) => {
                self.pending = None;
                let pi = self.focused;
                self.set_view(pi, v);
                HelperReply::Status
            }
            Command::IconsFlood(n) => {
                self.pending = None;
                self.flood_icons(n);
                HelperReply::Status
            }
            Command::MenuTest20 => {
                self.pending = None;
                let gen = self.next_menu_gen();
                if let Some(m) = &self.menu {
                    let _ = m.tx.send(MenuCmd::BuildTest { handlers: TEST20_HANDLERS, hang_ms: 0, gen });
                    match m.results.wait(gen, Duration::from_millis(600)) {
                        Some(r) => {
                            self.menu_ms = Some(r.ms);
                            self.menu_items = Some(r.items);
                            self.menu_fallback = !r.ok;
                        }
                        None => self.menu_fallback = true,
                    }
                }
                HelperReply::Status
            }
            Command::MenuReal => {
                self.pending = None;
                let target = self.menu_target();
                let handles = self.menu.as_ref().map(|m| (m.tx.clone(), m.results.clone()));
                if let Some((tx, results)) = handles {
                    // Warm-up build: the first QueryContextMenu in a process
                    // loads the shell handler DLLs (one-time OS cost). The
                    // measured build is the next one, as for a user whose
                    // shell is already warm.
                    let g0 = self.next_menu_gen();
                    let _ = tx.send(MenuCmd::BuildReal { target: target.clone(), gen: g0 });
                    let _ = results.wait(g0, Duration::from_millis(3000));
                    let _ = tx.send(MenuCmd::Destroy);
                    let gen = self.next_menu_gen();
                    let _ = tx.send(MenuCmd::BuildReal { target, gen });
                    match results.wait(gen, Duration::from_millis(3000)) {
                        Some(r) => {
                            self.real_menu_ms = Some(r.ms);
                            self.real_menu_items = Some(r.items);
                            self.real_menu_ok = Some(r.ok);
                        }
                        None => self.real_menu_ok = Some(false),
                    }
                    let _ = tx.send(MenuCmd::Destroy);
                }
                HelperReply::Status
            }
            Command::MenuHang => {
                self.pending = None;
                let gen = self.next_menu_gen();
                if let Some(m) = &self.menu {
                    let _ = m.tx.send(MenuCmd::BuildTest { handlers: TEST20_HANDLERS, hang_ms: HANG_SLEEP_MS, gen });
                    self.menu_pending = Some(MenuPending { gen, started: Instant::now(), popup: None });
                    self.menu_fallback = false;
                    self.menu_hang_ms = None;
                    unsafe {
                        SetTimer(self.hwnd, MENU_TIMER_ID, MENU_TIMEOUT_MS as u32, None);
                    }
                }
                HelperReply::Status
            }
            Command::ContextMenu => {
                self.pending = None;
                let target = self.menu_target();
                let gen = self.next_menu_gen();
                if let Some(m) = &self.menu {
                    let _ = m.tx.send(MenuCmd::BuildReal { target, gen });
                    self.menu_pending = Some(MenuPending { gen, started: Instant::now(), popup: None });
                    self.menu_fallback = false;
                    self.menu_hang_ms = None;
                    self.real_menu_ok = None;
                }
                HelperReply::Status
            }
            Command::Theme(t) => {
                self.pending = None;
                self.set_theme_setting(t);
                HelperReply::Status
            }
            Command::Set(k, v) => {
                self.pending = None;
                self.set_setting(&k, &v);
                HelperReply::Status
            }
            Command::Columns(c) => {
                self.pending = None;
                self.apply_column_cmd(c);
                HelperReply::Status
            }
            Command::RenameRow(None) => {
                self.pending = None;
                let pi = self.focused;
                self.begin_row_rename(pi);
                HelperReply::Status
            }
            Command::RenameRow(Some(text)) => {
                self.pending = None;
                let started = if text.is_empty() {
                    let pi = self.focused;
                    let rr_row = self.panes[pi].row_rename.as_ref().map(|r| r.row);
                    let edit_text = self.panes[pi].row_rename.as_ref().map(|r| r.edit.text().to_string()).unwrap_or_default();
                    self.panes[pi].row_rename = None;
                    match rr_row {
                        Some(row) => self.rename_row_to(pi, row, edit_text.trim()),
                        None => false,
                    }
                } else {
                    self.rename_first_to(&text)
                };
                if started {
                    self.pending = Some(Pending::Status);
                    HelperReply::Pending
                } else {
                    HelperReply::Status
                }
            }
            Command::Hidden(h) => {
                self.pending = None;
                self.set_hidden(h);
                HelperReply::Status
            }
            Command::New(kind) => {
                self.pending = None;
                if self.new_item_cmd(&kind) {
                    self.pending = Some(Pending::Status);
                    HelperReply::Pending
                } else {
                    HelperReply::Status
                }
            }
            Command::BatchRename(pattern) => {
                self.pending = None;
                if self.batch_rename(&pattern) {
                    self.pending = Some(Pending::Status);
                    HelperReply::Pending
                } else {
                    HelperReply::Status
                }
            }
            Command::Compress { selected } => {
                self.pending = None;
                if self.compress_cmd(selected) {
                    self.pending = Some(Pending::Status);
                    HelperReply::Pending
                } else {
                    HelperReply::Status
                }
            }
            Command::Tag(rest) => {
                self.pending = None;
                self.cmd_tag(&rest);
                HelperReply::Status
            }
            Command::Shelf(rest) => {
                self.pending = None;
                if self.cmd_shelf(&rest) {
                    self.pending = Some(Pending::Status);
                    HelperReply::Pending
                } else {
                    HelperReply::Status
                }
            }
            Command::Workspace(rest) => {
                self.pending = None;
                self.cmd_workspace(&rest);
                HelperReply::Status
            }
            Command::Convert(rest) => {
                self.pending = None;
                self.cmd_convert(&rest);
                HelperReply::Status
            }
            Command::GroupBy(rest) => {
                self.pending = None;
                self.open_groupby_panel(&rest);
                HelperReply::Status
            }
            Command::ZipEdit(rest) => {
                self.pending = None;
                self.cmd_zipedit(&rest);
                HelperReply::Status
            }
            Command::NetTree => {
                self.pending = None;
                let mut wait = false;
                self.open_panel(PanelKind::Network, &mut wait);
                HelperReply::Status
            }
            Command::UncCmd(rest) => {
                self.pending = None;
                self.cmd_unc(&rest);
                HelperReply::Status
            }
            Command::Drop { dest, sources } => {
                self.pending = None;
                if self.drop_copy_to(&dest, &sources) {
                    self.pending = Some(Pending::Status);
                    HelperReply::Pending
                } else {
                    HelperReply::Status
                }
            }
            Command::Conflict(choice) => {
                self.pending = None;
                let policy = match choice.as_str() {
                    "replace" => Some(ConflictPolicy::Replace),
                    "skip" => Some(ConflictPolicy::Skip),
                    "rename" => Some(ConflictPolicy::Rename),
                    _ => None,
                };
                if self.resolve_conflict(policy) {
                    self.pending = Some(Pending::Status);
                    HelperReply::Pending
                } else {
                    HelperReply::Status
                }
            }
            Command::Share => {
                self.pending = None;
                self.start_share();
                HelperReply::Status
            }
            Command::OpenWith => {
                self.pending = None;
                if self.interactive {
                    self.open_with();
                } else {
                    self.notice = Some("Open with needs the window.".into());
                    self.update_metrics();
                }
                HelperReply::Status
            }
            Command::Pin(want) => {
                self.pending = None;
                self.pin_current(want);
                HelperReply::Status
            }
            Command::DragData => {
                self.pending = None;
                let paths = self.selected_paths(self.focused);
                match shellglue::drag_data_object(&paths).and_then(|d| shellglue::drag_file_list(&d)) {
                    Ok(names) => self.drag_files = Some(names),
                    Err(e) => self.show_error(format!("Drag data: {e}")),
                }
                HelperReply::Status
            }
            Command::NewFolder => {
                self.pending = None;
                let pi = self.focused;
                if self.new_folder(pi) {
                    self.pending = Some(Pending::Status);
                    HelperReply::Pending
                } else {
                    HelperReply::Status
                }
            }
            Command::NewFile => {
                self.pending = None;
                let pi = self.focused;
                if self.new_text_file(pi) {
                    self.pending = Some(Pending::Status);
                    HelperReply::Pending
                } else {
                    HelperReply::Status
                }
            }
            Command::Properties => {
                self.pending = None;
                let mut wait = false;
                self.open_panel(PanelKind::Properties, &mut wait);
                HelperReply::Status
            }
            Command::OpenNew => {
                self.pending = None;
                self.open_new_window();
                HelperReply::Status
            }
            Command::CopySel => {
                self.pending = None;
                self.copy_sel(false);
                HelperReply::Status
            }
            Command::CutSel => {
                self.pending = None;
                self.copy_sel(true);
                HelperReply::Status
            }
            Command::Paste => {
                self.pending = None;
                if self.paste() {
                    self.pending = Some(Pending::Status);
                    HelperReply::Pending
                } else {
                    HelperReply::Status
                }
            }
            Command::DeleteSel => {
                self.pending = None;
                if self.delete_sel() {
                    self.pending = Some(Pending::Status);
                    HelperReply::Pending
                } else {
                    HelperReply::Status
                }
            }
            Command::Undo => {
                self.pending = None;
                if self.undo_op() {
                    self.pending = Some(Pending::Status);
                    HelperReply::Pending
                } else {
                    HelperReply::Status
                }
            }
            Command::Redo => {
                self.pending = None;
                if self.redo_op() {
                    self.pending = Some(Pending::Status);
                    HelperReply::Pending
                } else {
                    HelperReply::Status
                }
            }
            Command::OpCopy { dest, sources } => {
                self.pending = None;
                let ctl = self.new_ctl();
                let opts = OpOptions { verify: self.settings.verify_copy, conflict: ConflictPolicy::Replace };
                if self.start_op(OpJob::Copy { sources, dest, opts, journaled: true, ctl }) {
                    self.pending = Some(Pending::Status);
                    HelperReply::Pending
                } else {
                    HelperReply::Status
                }
            }
            Command::OpMove { dest, sources } => {
                self.pending = None;
                let ctl = self.new_ctl();
                let opts = OpOptions { verify: self.settings.verify_copy, conflict: ConflictPolicy::Replace };
                if self.start_op(OpJob::Move { sources, dest, opts, journaled: true, ctl }) {
                    self.pending = Some(Pending::Status);
                    HelperReply::Pending
                } else {
                    HelperReply::Status
                }
            }
            Command::OpRecycle(dir) => {
                self.pending = None;
                let mut paths: Vec<String> = Vec::new();
                if let Ok(rd) = std::fs::read_dir(&dir) {
                    for e in rd.flatten() {
                        paths.push(e.path().to_string_lossy().to_string());
                    }
                }
                if paths.is_empty() {
                    self.op_running = false;
                    self.op_ok = true;
                    self.op_error = None;
                    HelperReply::Status
                } else {
                    let ctl = self.new_ctl();
                    if self.start_op(OpJob::Recycle { paths, ctl }) {
                        self.pending = Some(Pending::Status);
                        HelperReply::Pending
                    } else {
                        HelperReply::Status
                    }
                }
            }
            Command::OpUndo => {
                self.pending = None;
                if self.undo_op() {
                    self.pending = Some(Pending::Status);
                    HelperReply::Pending
                } else {
                    HelperReply::Status
                }
            }
            Command::OpRedo => {
                self.pending = None;
                if self.redo_op() {
                    self.pending = Some(Pending::Status);
                    HelperReply::Pending
                } else {
                    HelperReply::Status
                }
            }
            Command::OpStatus => {
                self.pending = None;
                HelperReply::Status
            }
            Command::Pause(p) => {
                self.pending = None;
                if let Some(c) = &self.ops_ctl {
                    c.set_paused(p);
                }
                self.op_paused = p;
                if let Some(panel) = self.ui3.panel.as_mut() {
                    if panel.kind == PanelKind::Progress {
                        panel.progress_paused = p;
                    }
                }
                self.invalidate();
                HelperReply::Status
            }
            Command::CancelOp => {
                self.pending = None;
                if let Some(c) = &self.ops_ctl {
                    c.cancel();
                }
                if let Some(panel) = self.ui3.panel.as_mut() {
                    if panel.kind == PanelKind::Progress {
                        panel.progress_canceling = true;
                    }
                }
                self.invalidate();
                HelperReply::Status
            }
            Command::Search(text) => {
                self.pending = None;
                let pi = self.focused;
                let q = text.trim().to_string();
                {
                    let p = &mut self.panes[pi];
                    p.address = None;
                    p.rename = None;
                    p.row_rename = None;
                    p.search.focused = true;
                    p.search.edit = TextEdit::new(&q);
                    p.search.suggestions.clear();
                    p.search.sel = None;
                    p.search.debounce = false;
                }
                unsafe {
                    let _ = KillTimer(self.hwnd, SEARCH_TIMER_ID);
                }
                if q.is_empty() {
                    self.close_search(pi, true);
                    return HelperReply::Status;
                }
                self.run_search(pi, true);
                // With content search off nothing is sent to the worker: finish
                // the reply at once (the notice is already set) instead of
                // leaving the helper waiting for a result that never comes.
                if content_query(&q).is_some() && !self.ui3.content_enabled {
                    self.paint_now();
                    return HelperReply::Status;
                }
                self.pending = Some(Pending::Search { started: Instant::now(), mode: "search" });
                HelperReply::Pending
            }
            Command::SearchType(text) => {
                self.pending = None;
                let pi = self.focused;
                {
                    let p = &mut self.panes[pi];
                    p.address = None;
                    p.rename = None;
                    p.row_rename = None;
                    p.search.focused = true;
                    p.search.edit = TextEdit::new("");
                    p.search.suggestions.clear();
                    p.search.sel = None;
                    for c in text.chars() {
                        p.search.edit.insert(c);
                    }
                }
                let started = Instant::now();
                self.refresh_view_geometry();
                self.arm_search_debounce(pi);
                // The helper TYPE command is an explicit query (it records history).
                self.panes[pi].search.record_pending = true;
                self.pending = Some(Pending::Search { started, mode: "type" });
                self.invalidate();
                HelperReply::Pending
            }
            Command::AddrType(text) => {
                self.pending = None;
                let pi = self.focused;
                self.begin_address_edit(pi);
                let recent = &self.recent;
                if let Some(a) = self.panes[pi].address.as_mut() {
                    a.edit = TextEdit::new("");
                    for c in text.chars() {
                        a.edit.insert(c);
                    }
                    a.sel = None;
                    a.refresh(recent);
                }
                let started = Instant::now();
                self.refresh_view_geometry();
                self.arm_address_complete(pi);
                self.pending = Some(Pending::Complete { started, mode: "addrtype" });
                self.invalidate();
                HelperReply::Pending
            }
            Command::IndexStatus => {
                self.pending = None;
                let started = Instant::now();
                self.pending = Some(Pending::Index { started, mode: "index-status" });
                let _ = self.search_tx.send(SearchJob::Health);
                self.invalidate();
                HelperReply::Pending
            }
            Command::IndexRebuild(volume) => {
                self.pending = None;
                let started = Instant::now();
                self.index_rebuilding = true;
                self.pending = Some(Pending::Index { started, mode: "index-rebuild" });
                let _ = self.search_tx.send(SearchJob::Rebuild { volume });
                self.invalidate();
                HelperReply::Pending
            }
            Command::SearchPin => {
                self.pending = None;
                self.toggle_search_pin();
                HelperReply::Status
            }
            Command::SearchUnpin => {
                self.pending = None;
                let pi = self.focused;
                let q = self.panes[pi].search.edit.text().trim().to_string();
                if !q.is_empty() && self.search_store.is_pinned(&q) {
                    self.search_store.toggle_pin(&q);
                    self.search_store.save(&self.local_dir);
                    self.refresh_search_suggestions(pi);
                    self.invalidate();
                }
                HelperReply::Status
            }
            Command::SearchClearHistory => {
                self.pending = None;
                self.search_store.clear_history();
                self.search_store.save(&self.local_dir);
                self.refresh_search_suggestions(self.focused);
                self.invalidate();
                HelperReply::Status
            }
            Command::Preview(pc) => {
                self.pending = None;
                let started = Instant::now();
                match pc {
                    PreviewCmd::Off => {
                        self.close_preview();
                        HelperReply::Preview { started, mode: "off" }
                    }
                    PreviewCmd::Path(path) => self.open_preview_path(&path, Some((started, "open"))),
                    PreviewCmd::On => self.preview_open_selected(started, "on"),
                    PreviewCmd::Toggle => {
                        if self.preview.open {
                            self.close_preview();
                            HelperReply::Preview { started, mode: "toggle" }
                        } else {
                            self.preview_open_selected(started, "toggle")
                        }
                    }
                }
            }
            Command::PreviewPage(arg) => {
                self.pending = None;
                let started = Instant::now();
                self.preview_page_cmd(&arg, started, "page")
            }
            Command::Extract { dest, selected } => {
                let started = Instant::now();
                if self.extract.running {
                    // Keep the running job's pending reply; this command only
                    // gets its own busy reply.
                    self.show_error("An extraction is already running.".into());
                    HelperReply::ExtractBusy { started }
                } else {
                    self.pending = None;
                    if self.start_extract(Some(dest), selected, None, false) {
                        self.pending = Some(Pending::Extract { started });
                        HelperReply::Pending
                    } else {
                        HelperReply::Extract { started }
                    }
                }
            }
            Command::ExtractCancel => {
                // Keep the pending EXTRACT reply: the worker sends the
                // extract metric (canceled = true) when it stops.
                if let Some(sh) = &self.extract.shared {
                    sh.canceled.store(true, Ordering::Relaxed);
                }
                HelperReply::Status
            }
            Command::ExtractDefault { selected } => {
                let started = Instant::now();
                self.pending = None;
                if self.extract.running {
                    self.show_error("An extraction is already running.".into());
                    HelperReply::ExtractBusy { started }
                } else if self.extract_default(selected) {
                    self.pending = Some(Pending::Extract { started });
                    HelperReply::Pending
                } else {
                    HelperReply::Extract { started }
                }
            }
            Command::ArchivePass(pw) => {
                self.pending = None;
                self.archive_password = Some(pw);
                HelperReply::Status
            }
            Command::OpenEntry(name) => {
                let started = Instant::now();
                if self.extract.running {
                    self.show_error("An extraction is already running.".into());
                    HelperReply::ExtractBusy { started }
                } else {
                    self.pending = None;
                    if self.start_extract(None, false, Some(name), false) {
                        self.pending = Some(Pending::Extract { started });
                        HelperReply::Pending
                    } else {
                        HelperReply::Extract { started }
                    }
                }
            }
            Command::Phase3(cmd) => {
                // Run on a short worker thread; the reply is a raw JSON line
                // sent to the message loop as WM_APP_PHASE3.
                self.pending = None;
                self.spawn_p3_plain(cmd);
                HelperReply::Pending
            }
            Command::Panel(kind) => {
                self.pending = None;
                let mut wait = false;
                match kind.as_deref().and_then(PanelKind::parse) {
                    Some(k) => self.open_panel(k, &mut wait),
                    None => {
                        if self.modal_panel_open() {
                            self.invalidate();
                        } else {
                            self.ui3.close_panel();
                        }
                    }
                }
                if wait {
                    self.pending = Some(Pending::Status);
                    HelperReply::Pending
                } else {
                    HelperReply::Status
                }
            }
            Command::PanelClick(n) => {
                self.pending = None;
                let wait = self.panel_activate(n);
                if wait {
                    self.pending = Some(Pending::Status);
                    HelperReply::Pending
                } else {
                    HelperReply::Status
                }
            }
            Command::PanelField(n, text) => {
                self.pending = None;
                if let Some(p) = self.ui3.panel.as_mut() {
                    if panel_has_inputs(p.kind) && n < p.inputs.len() {
                        p.inputs[n] = TextEdit::new(&text);
                        p.confirm = None;
                    }
                }
                HelperReply::Status
            }
            Command::PanelRow(n) => {
                self.pending = None;
                let len = self.ui3.build_view().map(|v| v.rows.len()).unwrap_or(0);
                if let Some(p) = self.ui3.panel.as_mut() {
                    if n < len {
                        p.sel = n;
                        p.confirm = None;
                    }
                }
                self.invalidate();
                HelperReply::Status
            }
            Command::ShiftDelete => {
                self.pending = None;
                if self.block_in_archive(self.focused, "Shift+Delete") {
                    return HelperReply::None;
                }
                let enabled = coredir_vault::Vault::open(&self.local_dir.join("vault"))
                    .map(|v| v.limits().enabled)
                    .unwrap_or(false);
                if !enabled {
                    let js = "{\"kind\":\"vault\",\"mode\":\"add\",\"ok\":false,\"error\":\"Delete Vault is off\"}";
                    write_stdout_line(js);
                    return HelperReply::None;
                }
                let paths = self.selected_paths(self.focused);
                if paths.is_empty() {
                    let js = "{\"kind\":\"vault\",\"mode\":\"add\",\"ok\":false,\"error\":\"no selected files\"}";
                    write_stdout_line(js);
                    return HelperReply::None;
                }
                self.spawn_p3_plain(P3Cmd::VaultAdd(paths));
                HelperReply::Pending
            }
            Command::Select(name) => {
                self.pending = None;
                let pi = self.focused;
                let pos = {
                    let p = &self.panes[pi];
                    (0..p.list.arena.len()).find(|&i| {
                        let r = p.list.arena.row_at(i) as usize;
                        p.list.arena.name(r) == name
                    })
                };
                if let Some(i) = pos {
                    let row = self.panes[pi].list.arena.row_at(i);
                    self.panes[pi].list.sel = vec![row];
                    self.panes[pi].list.focus = Some(row);
                    self.panes[pi].list.anchor = Some(row);
                }
                HelperReply::Status
            }
            Command::Terminal => {
                self.pending = None;
                if self.interactive {
                    self.open_terminal();
                }
                HelperReply::Status
            }
            Command::CopyPath => {
                self.pending = None;
                self.copy_path_sel();
                HelperReply::Status
            }
            Command::Duplicate => {
                self.pending = None;
                let pi = self.focused;
                if self.duplicate_sel(pi) {
                    self.pending = Some(Pending::Status);
                    HelperReply::Pending
                } else {
                    HelperReply::Status
                }
            }
            Command::Update(cmd) => {
                self.pending = None;
                match cmd {
                    UpdateCmd::Check { force } => self.start_update_check(force),
                    UpdateCmd::Download => self.start_update_download(),
                    UpdateCmd::Skip => {
                        let ver = self.ui3.update.version.clone();
                        let js = update::run_skip(&self.local_dir, &ver);
                        self.apply_update_reply(&js);
                        if !self.interactive {
                            write_stdout_line(&js);
                        }
                    }
                }
                HelperReply::None
            }
        }
    }

    /// Run a Phase 3 command on a short worker thread; the reply is a raw
    /// JSON line sent to the message loop as WM_APP_PHASE3 and printed.
    fn spawn_p3_plain(&self, cmd: P3Cmd) {
        let local = self.local_dir.clone();
        let p3 = self.p3.clone();
        let tx = self.p3_tx.clone();
        let hwnd_bits = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            let json = p3.execute(&local, cmd);
            let _ = tx.send(json);
            let h = HWND(hwnd_bits as *mut core::ffi::c_void);
            unsafe {
                let _ = PostMessageW(h, phase3::WM_APP_PHASE3, WPARAM(0), LPARAM(0));
            }
        });
    }

    fn helper_after(&mut self, async_started: bool) -> HelperReply {
        if async_started {
            self.pending = Some(Pending::Status);
            HelperReply::Pending
        } else {
            HelperReply::Status
        }
    }

    /// Helper `RESIZE`: set the client size in DIPs, then recompute geometry.
    fn apply_helper_resize(&mut self, w: i32, h: i32) {
        let _ = window::set_client_size_dip(self.hwnd, w as f32, h as f32);
        let (cw, ch) = window::client_size_px(self.hwnd);
        let scale = 96.0 / self.dpi;
        self.view_w = cw as f32 * scale;
        self.view_h = ch as f32 * scale;
        self.update_metrics();
        self.update_scrollbar();
        self.invalidate();
    }

    fn paint_now(&mut self) {
        window::paint_now(self.hwnd);
    }

    /// Paint synchronously (so the frame is on screen) and, when a helper
    /// command is waiting, send its reply. The paint runs before the reply.
    fn finish_pending(&mut self, paint: impl FnOnce(&mut App)) {
        let pending = self.pending.take();
        let Some(pending) = pending else { return };
        paint(self);
        let reply = match pending {
            Pending::Status => self.status_json(),
            Pending::Open { started } => self.open_json(started.elapsed().as_secs_f64() * 1000.0),
            Pending::Search { started, mode } => {
                self.search_json(started.elapsed().as_secs_f64() * 1000.0, mode)
            }
            Pending::Preview { started, mode } => {
                self.preview.reply_json(started.elapsed().as_secs_f64() * 1000.0, mode)
            }
            Pending::Extract { started } => {
                self.extract_json(started.elapsed().as_secs_f64() * 1000.0)
            }
            Pending::Index { started, mode } => {
                self.index_json(started.elapsed().as_secs_f64() * 1000.0, mode)
            }
            Pending::Complete { started, mode } => {
                self.address_json(started.elapsed().as_secs_f64() * 1000.0, mode)
            }
        };
        let _ = write_stdout_line(&reply);
    }

    /// Cold bench mode: report total time and private memory once the first
    /// open result (or error) is painted.
    fn report_bench_cold(&mut self) {
        if self.bench_pending && self.panes[0].list.load == LoadState::Ready {
            self.bench_pending = false;
            let ms = self.t_start.elapsed().as_secs_f64() * 1000.0;
            let mem = process_memory();
            let _ = write_stdout_line(&self.cold_metric_json(ms, mem));
        }
    }

    /// Apply finished worker list results. A pane only accepts a result whose
    /// generation matches its latest request (a tab switch or a new open
    /// bumps the generation, so stale results are dropped and their rows
    /// freed). A sort result whose spec is stale re-sorts the same rows with
    /// the current spec.
    fn on_list_message(&mut self) -> ListEvent {
        let mut painted = false;
        loop {
            let done = match self.list_rx.try_recv() {
                Ok(d) => d,
                Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
            };
            if let Some((mpi, mcol, mgen)) = self.miller_load {
                if done.generation == mgen {
                    self.miller_load = None;
                    let visible = Self::miller_visible(&self.panes[mpi].layout);
                    let failed = done.error.is_some();
                    if let Some(m) = self.panes[mpi].miller.get_mut(mcol) {
                        m.message = if failed {
                            Some(friendly_error(done.error.as_deref().unwrap_or("")))
                        } else {
                            None
                        };
                        m.arena = if failed { RowArena::new() } else { done.arena };
                        m.top = 0;
                        m.visible = visible;
                    }
                    painted = true;
                    continue;
                }
            }
            let Some(pi) = self.panes.iter().position(|p| p.list_gen == done.generation) else {
                continue;
            };
            self.last_read_ms = done.read_ms;
            self.last_sort_ms = done.sort_ms;
            if done.opened && done.error.is_none() {
                self.archive_warning = done.warning.clone();
            }
            let rows = done.arena.len();
            let cur_sort = self.panes[pi].list.sort;
            if done.sort != cur_sort {
                let was_opened = done.opened;
                if was_opened && done.error.is_some() {
                    // A failed folder load cannot be re-sorted: keep the error.
                    let rows_visible = self.panes[pi].rows_visible;
                    let p = &mut self.panes[pi];
                    p.list.adopt_open(done.arena, done.error, rows_visible);
                    let _ = p.restore_top.take();
                    let _ = p.keep.take();
                    self.update_scrollbar();
                    painted = true;
                    continue;
                }
                // A sort changed while the load was running: sort the rows
                // again with the current spec; `restore_top` and `keep` wait
                // for the sort result.
                self.list_gen += 1;
                let gen = self.list_gen;
                let request = {
                    let p = &mut self.panes[pi];
                    p.list_gen = gen;
                    if !was_opened && p.list.load == LoadState::Ready {
                        p.list.begin_sort();
                    }
                    ListRequest { generation: gen, folder: None, sort: cur_sort, arena: Some(done.arena), password: None, show_hidden: self.settings.show_hidden }
                };
                if let Some(pool) = &self.list_pool {
                    pool.request(request);
                }
                continue;
            }
            let rows_visible = self.panes[pi].rows_visible;
            {
                let p = &mut self.panes[pi];
                if done.opened {
                    let add_failed = done.error.as_ref().map(|e| friendly_error(e));
                    p.list.adopt_open(done.arena, add_failed, rows_visible);
                    if let Some(top) = p.restore_top.take() {
                        p.list.top = top;
                        p.list.clamp_top(rows_visible);
                    }
                    if let Some(keep) = p.keep.take() {
                        p.list.restore_keep(&keep);
                    }
                    if let Some(name) = self.rename_after_refresh.take() {
                        if let Some(pos) = (0..p.list.arena.len()).find(|&i| {
                            let r = p.list.arena.row_at(i) as usize;
                            p.list.arena.name(r) == name
                        }) {
                            let row = p.list.arena.row_at(pos);
                            p.list.sel = vec![row];
                            p.list.focus = Some(row);
                            p.list.anchor = Some(row);
                            if pos >= p.list.top {
                                let rows_vis = visible_rows_in(&p.layout);
                                if pos >= p.list.top + rows_vis {
                                    p.list.top = pos + 1 - rows_vis.max(1);
                                }
                            } else {
                                p.list.top = pos;
                            }
                        }
                    }
                } else {
                    p.list.adopt_sort(done.arena, rows_visible);
                    if let Some(top) = p.restore_top.take() {
                        p.list.top = top;
                        p.list.clamp_top(rows_visible);
                    }
                    if let Some(keep) = p.keep.take() {
                        p.list.restore_keep(&keep);
                    }
                }
            }
            self.update_scrollbar();
            trace_at(
                self,
                &format!(
                    "list ready: {rows} rows (read {:.2} ms, sort {:.2} ms)",
                    done.read_ms, done.sort_ms
                ),
            );
            painted = true;
        }
        if painted {
            ListEvent::Painted
        } else {
            ListEvent::None
        }
    }

    /// Apply the Direct2D init result when the worker has finished.
    fn apply_backend(&mut self) {
        loop {
            match self.init_rx.try_recv() {
                Ok(SendInit(D2dInit::Ready(mut r))) => {
                    self.backend_done = true;
                    self.backend_ms = self.t_start.elapsed().as_secs_f64() * 1000.0;
                    // The worker creates the target without theme resources.
                    // Install the app's current tokens before the renderer
                    // becomes active, so it never runs with another theme
                    // (apply_theme may already have received the saved theme).
                    // During a theme cross-fade it starts with the blended
                    // colors and the target theme name.
                    if self.theme_fade.is_some() {
                        r.set_theme_name(self.tokens);
                        r.set_colors(&self.shown_tokens);
                    } else {
                        r.set_theme(self.tokens);
                    }
                    self.d2d = Some(r);
                    self.d2d_error = None;
                    self.invalidate();
                }
                Ok(SendInit(D2dInit::Failed(msg))) => {
                    self.backend_done = true;
                    self.backend_ms = self.t_start.elapsed().as_secs_f64() * 1000.0;
                    self.d2d = None;
                    self.d2d_error = Some(msg.clone());
                    trace_at(self, &format!("Direct2D unavailable, staying on GDI: {msg}"));
                    self.invalidate();
                }
                Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
            }
        }
    }

    /// Apply settings, crash notice and sidebar data from the init worker.
    fn on_settings_msg(&mut self) {
        let msg = match &self.settings_rx {
            Some(rx) => rx.try_recv().ok(),
            None => None,
        };
        let Some(m) = msg else { return };
        self.settings_loaded = true;
        self.settings_rx = None;
        self.settings = m.settings.clone();
        self.refresh_index_options();
        self.system_dark = shellglue::system_prefers_dark();
        self.apply_theme();
        self.apply_view_settings();
        self.register_hotkey();
        if m.notice.is_some() {
            self.notice = Some("CoreDir closed unexpectedly last time. Your settings are safe.".into());
        }
        self.sidebar.apply(m.sidebar);
        self.load_user_pins();
        self.ui3.content_enabled = m.settings.content_search;
        if self.interactive {
            // Load the vault sidebar, jobs list and content status, then run
            // the Jobs scheduler once a second.
            self.ui3_request(P3Cmd::VaultStatus);
            self.ui3_request(P3Cmd::Jobs);
            self.ui3_request(P3Cmd::ContentStatus);
            unsafe {
                let _ = SetTimer(self.hwnd, SCHED_TIMER_ID, SCHED_TIMER_MS, None);
            }
        }
        self.update_metrics();
        // Apply folders_first to every tab and list; re-sort ready lists.
        let mut restart: Vec<usize> = Vec::new();
        for (pi, p) in self.panes.iter_mut().enumerate() {
            let want = m.settings.folders_first;
            for t in p.tabs.tabs.iter_mut() {
                t.sort.folders_first = want;
            }
            if p.list.sort.folders_first != want {
                p.list.sort.folders_first = want;
                if p.list.load == LoadState::Ready {
                    restart.push(pi);
                } else {
                    p.tabs.active_mut().sort = p.list.sort;
                }
            }
        }
        for pi in restart {
            self.start_sort(pi);
        }
        self.update_scrollbar();
        self.invalidate();
        trace_at(self, "settings applied");
    }

    fn on_size(&mut self, wparam: usize, lparam: LPARAM) {
        let w = (lparam.0 & 0xFFFF) as u32 as i32;
        let h = (((lparam.0 as u64) >> 16) & 0xFFFF) as u32 as i32;
        self.minimized = wparam == SIZE_MINIMIZED || w == 0 || h == 0;
        if self.minimized {
            return;
        }
        let scale = 96.0 / self.dpi;
        if (w as f32 * scale - self.view_w).abs() > 0.01 || (h as f32 * scale - self.view_h).abs() > 0.01 {
            self.view_w = w as f32 * scale;
            self.view_h = h as f32 * scale;
            self.update_metrics();
            self.update_scrollbar();
        }
    }

    /// DPI change: scale the renderers and geometry, resize the window to the
    /// suggested rect and recreate the Direct2D backend at the new DPI.
    fn on_dpi_changed(&mut self, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        let dpi = ((wparam.0 & 0xFFFF) as f32).max(96.0);
        self.dpi = dpi;
        self.gdi.set_dpi(dpi);
        self.measure.set_dpi(dpi);
        if let Some(r) = self.d2d.as_mut() {
            r.set_dpi(dpi);
        }
        if lparam.0 != 0 {
            let r = unsafe { &*(lparam.0 as *const RECT) };
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    None,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
        let (cw, ch) = window::client_size_px(self.hwnd);
        let scale = 96.0 / dpi;
        self.view_w = cw as f32 * scale;
        self.view_h = ch as f32 * scale;
        self.update_metrics();
        self.update_scrollbar();
        self.invalidate();
        LRESULT(0)
    }
}

impl App {
    /// Open the row at display position `pos` in pane `pi` when it is a
    /// folder (mouse double-click, Enter, Left arrow). Returns true when the
    /// folder read started.
    fn open_row(&mut self, pi: usize, pos: usize) -> bool {
        let mut open_file: Option<(u32, String)> = None;
        let in_archive = self.archive_ref(pi).is_some();
        let full = {
            let p = &self.panes[pi];
            let Some(&row) = p.list.arena.order().get(pos) else { return false };
            let r = row as usize;
            let is_dir = p.list.arena.meta(r).is_dir();
            if let Some(sr) = &p.search.results {
                // Search hit: the full path comes from the result list.
                let path = sr.paths.get(r).cloned().unwrap_or_default();
                if !is_dir {
                    open_file = Some((row, path));
                    String::new()
                } else {
                    path
                }
            } else {
                let mut buf = Vec::new();
                p.list.arena.build_path(r, &mut buf);
                let path = String::from_utf16_lossy(&buf);
                if !is_dir {
                    // Inside an archive: extract the file to the private temp
                    // folder and open it. An archive file opens as a folder.
                    if in_archive {
                        open_file = Some((row, path));
                        String::new()
                    } else if coredir_archive::format_of(&path).is_some()
                        && std::fs::metadata(&path).map(|m| m.is_file()).unwrap_or(false)
                    {
                        path
                    } else {
                        return false;
                    }
                } else {
                    path
                }
            }
        };
        if let Some((row, path)) = open_file {
            if in_archive && self.panes[pi].search.results.is_none() {
                self.open_file_row(pi, row);
            } else if !path.is_empty() {
                self.shell_queue.push_back(path);
            }
            return false;
        }
        if full.is_empty() {
            return false;
        }
        self.navigate_to(pi, &full)
    }

    fn list_nav(&mut self, pi: usize, nav: Nav, extend: bool) {
        let moved = {
            let p = &mut self.panes[pi];
            let rv = p.rows_visible;
            p.list.nav(nav, extend, rv)
        };
        if moved {
            if pi == self.focused {
                self.update_scrollbar();
            }
            self.invalidate();
        }
    }

    /// Left button down at (x, y) in DIPs. Returns true when the window should
    /// capture the mouse (list click that may become a marquee, tab press that
    /// may become a drag).
    fn on_lbutton_down(&mut self, x: f32, y: f32) -> bool {
        let ctrl = key_down(VK_CONTROL.0 as i32);
        let shift = key_down(VK_SHIFT.0 as i32);
        if self.tracing {
            let msg = format!("lbutton down at ({x:.1}, {y:.1}) DIP, dpi {:.0}", self.dpi);
            self.emit_trace(&msg);
        }
        if self.notice.is_some() && y < NOTICE_H {
            self.dismiss_notice();
            return false;
        }
        // Phase 3 overlay panels take every click while they are open.
        if self.ui3.panel.is_some() {
            self.panel_handle_click(x, y);
            return false;
        }
        // Phase 2C: a click in the preview pane steps a PDF to the next page.
        if self.preview.open && self.preview_rect_dip().contains(x, y) {
            if self.preview.kind == "pdf" && self.preview.state == "ready" && self.preview.pages > 1 {
                let next = if self.preview.page >= self.preview.pages { 1 } else { self.preview.page + 1 };
                self.preview_goto_page(next);
            }
            return false;
        }
        if self.sidebar.visible && self.sidebar_rect.contains(x, y) {
            if let Some(kind) = layout::sidebar_hit(&self.sidebar_rows, x, y) {
                match kind {
                    SidebarRowKind::ThisPc => {
                        self.sidebar.drives_open = !self.sidebar.drives_open;
                        self.update_metrics();
                        self.invalidate();
                    }
                    SidebarRowKind::Drive(i) => {
                        if let Some(d) = self.sidebar.drives.get(i) {
                            let path = d.path.clone();
                            let _ = self.navigate_to(self.focused, &path);
                        }
                    }
                    SidebarRowKind::Pin(i) => {
                        let path = self.sidebar.all_pins().get(i).map(|p| p.path.clone());
                        if let Some(path) = path {
                            let _ = self.navigate_to(self.focused, &path);
                        }
                    }
                    SidebarRowKind::HeaderCloud => {}
                    SidebarRowKind::Cloud(i) => {
                        let path = self.sidebar.cloud.get(i).map(|p| p.path.clone());
                        if let Some(path) = path {
                            let _ = self.navigate_to(self.focused, &path);
                        }
                    }
                    SidebarRowKind::NetworkShare(i) => {
                        let path = self.sidebar.network.get(i).map(|p| p.path.clone());
                        if let Some(path) = path {
                            let _ = self.navigate_to(self.focused, &path);
                        }
                    }
                    SidebarRowKind::Network => self.scan_network_shares(),
                    SidebarRowKind::MapNetwork => {
                        let mut wait = false;
                        self.open_panel(PanelKind::MapNetwork, &mut wait);
                    }
                    SidebarRowKind::RecycleBin => {
                        let mut wait = false;
                        self.open_panel(PanelKind::RecycleBin, &mut wait);
                    }
                    SidebarRowKind::Home => {
                        let mut wait = false;
                        self.open_panel(PanelKind::Home, &mut wait);
                    }
                    SidebarRowKind::Shelf => {
                        let mut wait = false;
                        self.open_panel(PanelKind::Shelf, &mut wait);
                    }
                    SidebarRowKind::Tags => {
                        let mut wait = false;
                        self.open_panel(PanelKind::Tags, &mut wait);
                    }
                    SidebarRowKind::Workspaces => {
                        let mut wait = false;
                        self.open_panel(PanelKind::Workspaces, &mut wait);
                    }
                    SidebarRowKind::Convert => {
                        let mut wait = false;
                        self.open_panel(PanelKind::Convert, &mut wait);
                    }
                    SidebarRowKind::GroupBy => {
                        let mut wait = false;
                        self.open_panel(PanelKind::GroupBy, &mut wait);
                    }
                    SidebarRowKind::ZipEdit => {
                        let mut wait = false;
                        self.open_panel(PanelKind::ZipEdit, &mut wait);
                    }
                    SidebarRowKind::NetworkTree => {
                        let mut wait = false;
                        self.open_panel(PanelKind::Network, &mut wait);
                    }
                    SidebarRowKind::ShellFolders => {
                        let mut wait = false;
                        self.open_panel(PanelKind::ShellFolders, &mut wait);
                    }
                    SidebarRowKind::HeaderLibraries => {}
                    SidebarRowKind::Library(i) => {
                        let path = self.sidebar.libraries.get(i).map(|p| p.path.clone());
                        if let Some(path) = path {
                            let _ = self.navigate_to(self.focused, &path);
                        }
                    }
                    SidebarRowKind::ControlPanel => {
                        let mut wait = false;
                        self.open_panel(PanelKind::ControlPanel, &mut wait);
                    }
                    SidebarRowKind::Updates => {
                        let mut wait = false;
                        self.open_panel(PanelKind::Updates, &mut wait);
                    }
                    SidebarRowKind::Settings => {
                        let mut wait = false;
                        self.open_panel(PanelKind::Settings, &mut wait);
                    }
                    SidebarRowKind::VaultHeader => {
                        let mut wait = false;
                        self.open_panel(PanelKind::Vault, &mut wait);
                    }
                    SidebarRowKind::VaultEntry(i) => {
                        let mut wait = false;
                        self.open_panel(PanelKind::Vault, &mut wait);
                        if let Some(p) = self.ui3.panel.as_mut() {
                            p.sel = i;
                        }
                    }
                    SidebarRowKind::HeaderQuickAccess => {}
                }
            }
            return false;
        }
        let Some(pi) = self.panes.iter().position(|p| p.rect.contains(x, y)) else {
            for p in self.panes.iter_mut() {
                p.address = None;
                p.rename = None;
            }
            self.invalidate();
            return false;
        };
        self.focus_pane(pi);
        self.tab_press = None;
        if self.panes[pi].row_rename.is_some() {
            // A click outside the rename editor commits it.
            self.finish_row_rename(pi, true);
            return false;
        }
        let l = self.panes[pi].layout;

        // Search suggestions (overlay below the search box) take the click first.
        if self.panes[pi].search.focused {
            let sb = search_box(&l);
            let n = self.panes[pi].search.suggestions.len();
            if n > 0 {
                let top = sb.b;
                let bottom = top + n as f32 * SUGGESTION_ROW_H;
                if x >= sb.l && x <= sb.r && y >= top && y < bottom {
                    let idx = (((y - top) / SUGGESTION_ROW_H).floor() as usize).min(n - 1);
                    self.panes[pi].search.sel = Some(idx);
                    self.accept_search_suggestion(pi);
                    return false;
                }
            }
        }

        // While the address bar is edited its suggestion list (overlaying the
        // area below the bar) takes the click first.
        if self.panes[pi].address.is_some() {
            let ob = address_box(&l);
            let sw = (l.x1 - 4.0 - ob.l).max(120.0);
            let top = l.address_bottom - 1.0;
            let n = self.panes[pi].address.as_ref().map(|a| a.suggestions.len()).unwrap_or(0);
            let bottom = top + n as f32 * SUGGESTION_ROW_H;
            if n > 0 && x >= ob.l && x <= ob.l + sw && y >= top && y < bottom {
                let idx = (((y - top) / SUGGESTION_ROW_H).floor() as usize).min(n - 1);
                if let Some(a) = self.panes[pi].address.as_mut() {
                    a.sel = Some(idx);
                }
                let _ = self.commit_address(pi);
                return false;
            }
            if y >= l.address_top && y < l.address_bottom {
                return false;
            }
            // Click elsewhere while editing: cancel the edit, then handle the click.
            self.cancel_address(pi);
        }

        // Tab strip.
        if y >= l.tabs_top && y < l.tabs_bottom {
            let (plus_hit, tab_hit, close_hit, active) = {
                let p = &self.panes[pi];
                let hit = p.tab_boxes.iter().position(|b| b.rect.contains(x, y));
                let close = hit.map_or(false, |i| p.tab_boxes[i].close.contains(x, y));
                (p.plus_rect.contains(x, y), hit, close, p.tabs.active)
            };
            if plus_hit {
                let _ = self.tab_new(pi);
                return false;
            }
            if let Some(i) = tab_hit {
                if close_hit {
                    let _ = self.tab_close(pi, i);
                    return false;
                }
                let was_active = active == i;
                if !was_active {
                    self.save_active_tab(pi);
                    self.panes[pi].tabs.select(i);
                }
                self.tab_press = Some(TabPress { pane: pi, from: i, start_x: x, moved: false });
                self.panes[pi].rename = None;
                if !was_active {
                    let _ = self.sync_to_active_tab(pi);
                } else {
                    self.invalidate();
                }
                return true;
            }
            self.panes[pi].address = None;
            self.panes[pi].rename = None;
            self.invalidate();
            return false;
        }

        // Address bar: click the search box to search, click a breadcrumb to go
        // there, click the empty end left of the search box to edit (Ctrl+L).
        if y >= l.address_top && y < l.address_bottom {
            let sb = search_box(&l);
            if sb.contains(x, y) {
                self.focus_search(pi);
                return false;
            }
            if self.panes[pi].search.focused {
                self.blur_search(pi);
                self.invalidate();
            }
            let crumb_hit = self.panes[pi].crumbs.iter().position(|c| c.rect.contains(x, y));
            if let Some(ci) = crumb_hit {
                let target = self.panes[pi].crumbs[ci].target.clone();
                let _ = self.navigate_to(pi, &target);
                return false;
            }
            if x > address_box(&l).r - 140.0 {
                self.begin_address_edit(pi);
            }
            return false;
        }
        if self.panes[pi].search.focused {
            self.blur_search(pi);
            self.invalidate();
        }

        // Column header: resize handle, reorder drag, or click to sort.
        if y >= l.header_top && y < l.header_bottom {
            if self.panes[pi].view == ViewMode::Details {
                if let Some((pos, id)) = self.panes[pi].columns.boundary_at(x, l.x0, l.x1, 5.0) {
                    let orig_width = self.panes[pi].columns.widths[id.index()];
                    self.col_press = Some(ColPress { pane: pi, kind: ColPressKind::Resize, pos, id, start_x: x, orig_width, moved: false });
                    return true;
                }
                if let Some((pos, id)) = self.panes[pi].columns.col_at(x, l.x0, l.x1) {
                    let orig_width = self.panes[pi].columns.widths[id.index()];
                    self.col_press = Some(ColPress { pane: pi, kind: ColPressKind::Reorder, pos, id, start_x: x, orig_width, moved: false });
                    return true;
                }
            }
            let key = layout::header_sort_at_in(x, l.x0, l.x1);
            self.click_header(pi, key);
            return false;
        }
        if y >= l.status_top {
            return false;
        }

        // List body: click selects, drag makes a marquee (details/grid), or
        // selects in a Miller column.
        self.panes[pi].rename = None;
        if self.panes[pi].view == ViewMode::Columns {
            if let Some((col, pos)) = self.miller_pos_at(pi, x, y) {
                self.miller_on_select(pi, col, pos);
                if col == 0 {
                    let base = if ctrl { self.panes[pi].list.sel.clone() } else { Vec::new() };
                    self.panes[pi].list.click(Some(pos), ctrl, shift);
                    self.drag = Some(Drag { start_x: x, start_y: y, ctrl, base, moved: false, on_row: false, pane: pi });
                    return true;
                }
                self.invalidate();
            }
            return false;
        }
        let slot = if self.panes[pi].view.is_icons() {
            let view = self.panes[pi].view;
            let body = Rect::new(l.x0, l.body_top, l.x1, l.body_bottom);
            let gl = views::cell_layout(view, body);
            match views::cell_at(view, body, gl.cols, x, y) {
                Some(s) => s,
                None => {
                    if !ctrl && !shift {
                        self.panes[pi].list.clear_selection();
                    }
                    self.invalidate();
                    return false;
                }
            }
        } else {
            ((y - l.body_top) / ROW_H).floor().max(0.0) as usize
        };
        let pos = self.panes[pi].list.top + slot;
        let in_rows = pos < self.panes[pi].list.arena.len();
        let base = if ctrl { self.panes[pi].list.sel.clone() } else { Vec::new() };
        if in_rows {
            self.panes[pi].list.click(Some(pos), ctrl, shift);
        } else if !ctrl && !shift {
            self.panes[pi].list.clear_selection();
        }
        self.drag = Some(Drag { start_x: x, start_y: y, ctrl, base, moved: false, on_row: in_rows && !ctrl, pane: pi });
        self.invalidate();
        true
    }

    /// WM_MOUSEMOVE: remember the pointer for hover fills and repaint when it
    /// moved.
    fn set_hover(&mut self, x: f32, y: f32) {
        // No hover fills under the preview pane overlay.
        let pos = if self.preview.open && self.preview_rect_dip().contains(x, y) {
            None
        } else {
            Some((x, y))
        };
        if self.hover != pos {
            self.hover = pos;
            self.invalidate();
        }
    }

    /// WM_MOUSELEAVE: no hover fills while the pointer is outside the window.
    fn clear_hover(&mut self) {
        if self.hover.is_some() {
            self.hover = None;
            self.invalidate();
        }
    }

    fn on_mouse_move(&mut self, x: f32, y: f32) {
        if let Some(mut cp) = self.col_press.take() {
            match cp.kind {
                ColPressKind::Resize => {
                    let d = x - cp.start_x;
                    if d.abs() >= 1.0 {
                        let l = self.panes[cp.pane].layout;
                        let cols = &mut self.panes[cp.pane].columns;
                        if !cols.custom {
                            cols.customize(l.x0, l.x1);
                        }
                        cols.resize(cp.id, cp.orig_width + d);
                        cp.moved = true;
                    }
                    self.col_press = Some(cp);
                    self.invalidate();
                    return;
                }
                ColPressKind::Reorder => {
                    if !cp.moved && (x - cp.start_x).abs() >= DRAG_THRESHOLD {
                        cp.moved = true;
                    }
                    if cp.moved {
                        let l = self.panes[cp.pane].layout;
                        if let Some((target, _)) = self.panes[cp.pane].columns.col_at(x, l.x0, l.x1) {
                            if target != cp.pos {
                                let cols = &mut self.panes[cp.pane].columns;
                                if !cols.custom {
                                    cols.customize(l.x0, l.x1);
                                }
                                cols.move_col(cp.pos, target);
                                cp.pos = target;
                                self.apply_columns_all();
                                self.invalidate();
                            }
                        }
                    }
                    self.col_press = Some(cp);
                    return;
                }
            }
        }
        if let Some(mut tp) = self.tab_press.take() {
            if !tp.moved && (x - tp.start_x).abs() >= DRAG_THRESHOLD {
                tp.moved = true;
            }
            if tp.moved {
                let target = {
                    let p = &self.panes[tp.pane];
                    let n = p.tabs.len();
                    let mut t = tp.from.min(n.saturating_sub(1));
                    for (i, b) in p.tab_boxes.iter().enumerate() {
                        if i >= n {
                            break;
                        }
                        if x >= b.rect.l {
                            t = i;
                        }
                    }
                    t.min(n.saturating_sub(1))
                };
                if target != tp.from && self.tab_move(tp.pane, tp.from, target) {
                    tp.from = target;
                }
            }
            self.tab_press = Some(tp);
            return;
        }
        let Some(mut d) = self.drag.take() else { return };
        if !d.moved {
            if (x - d.start_x).abs() < DRAG_THRESHOLD && (y - d.start_y).abs() < DRAG_THRESHOLD {
                self.drag = Some(d);
                return;
            }
            d.moved = true;
        }
        if d.on_row {
            let pi = d.pane;
            // Drag selected items out to Explorer or another app (interactive window).
            if self.interactive && !self.block_in_archive(pi, "Drag") {
                let paths = self.selected_paths(pi);
                if !paths.is_empty() {
                    self.drag = None;
                    self.marquee = None;
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    if let Err(e) = shellglue::start_drag(self.hwnd, &paths) {
                        self.notice = Some(e);
                        self.update_metrics();
                    }
                    self.invalidate();
                    return;
                }
            }
            d.on_row = false;
        }
        let pi = d.pane;
        let l = self.panes[pi].layout;
        let cx = x.clamp(l.x0, l.x1);
        let cy = y.clamp(l.body_top, l.body_bottom);
        let sx = d.start_x.clamp(l.x0, l.x1);
        let sy = d.start_y.clamp(l.body_top, l.body_bottom);
        let r = Rect::new(sx.min(cx), sy.min(cy), sx.max(cx), sy.max(cy));
        let top = self.panes[pi].list.top;
        let total = self.panes[pi].list.arena.len();
        let (first, last) = if total > 0 && r.b > r.t {
            if self.panes[pi].view.is_icons() {
                let view = self.panes[pi].view;
                let body = Rect::new(l.x0, l.body_top, l.x1, l.body_bottom);
                let gl = views::cell_layout(view, body);
                let s = views::cell_at(view, body, gl.cols, sx, sy).unwrap_or(0);
                let e = views::cell_at(view, body, gl.cols, cx, cy)
                    .unwrap_or_else(|| gl.visible_cells.saturating_sub(1));
                let a = top + s.min(e);
                let b = top + s.max(e);
                (a.min(total - 1), b.min(total - 1))
            } else {
                let first_row = ((r.t - l.body_top) / ROW_H).floor().max(0.0) as usize;
                let last_row = (((r.b - l.body_top) / ROW_H).ceil() as usize).saturating_sub(1);
                ((top + first_row).min(total - 1), (top + last_row).min(total - 1))
            }
        } else {
            (1, 0)
        };
        {
            let p = &mut self.panes[pi];
            let _ = p.list.select_band(first, last, d.ctrl, &d.base);
        }
        self.marquee = Some(r);
        self.drag = Some(d);
        self.invalidate();
    }

    /// Left button up or lost capture: finish any tab drag or marquee. Returns
    /// true when a drag or marquee was active.
    fn end_press(&mut self) -> bool {
        let had_col = match self.col_press.take() {
            Some(cp) => {
                if cp.moved {
                    self.save_columns();
                    self.invalidate();
                } else if cp.kind == ColPressKind::Reorder {
                    // A plain click on a header sorts by that column.
                    self.click_header(cp.pane, sort_key_of(cp.id));
                }
                true
            }
            None => false,
        };
        let had_tab = self.tab_press.take().is_some();
        let had_marquee = self.marquee.take().is_some();
        // A plain list click sets `drag` without a marquee; it still holds
        // the mouse capture, so it must release it on button up.
        let had_drag = self.drag.take().is_some();
        if had_tab || had_marquee {
            self.invalidate();
        }
        had_tab || had_marquee || had_drag || had_col
    }

    fn on_capture_changed(&mut self) {
        let had = self.end_press();
        let _ = had;
    }

    /// Double-click: on a tab = rename it, on a folder row = open it.
    fn on_lbutton_dblclk(&mut self, x: f32, y: f32) {
        if self.notice.is_some() && y < NOTICE_H {
            return;
        }
        let Some(pi) = self.panes.iter().position(|p| p.rect.contains(x, y)) else { return };
        self.focus_pane(pi);
        let l = self.panes[pi].layout;
        if y >= l.tabs_top && y < l.tabs_bottom {
            let hit = {
                let p = &self.panes[pi];
                p.tab_boxes.iter().position(|b| b.rect.contains(x, y) && !b.close.contains(x, y))
            };
            if let Some(i) = hit {
                if self.panes[pi].tabs.active != i {
                    self.save_active_tab(pi);
                    self.panes[pi].tabs.select(i);
                    let _ = self.sync_to_active_tab(pi);
                }
                self.begin_rename(pi);
            }
            return;
        }
        if y >= l.address_top && y < l.address_bottom {
            return;
        }
        if y >= l.header_top && y < l.header_bottom {
            // Double-click on a header boundary fits the column to its content.
            if self.panes[pi].view == ViewMode::Details {
                if let Some((_pos, id)) = self.panes[pi].columns.boundary_at(x, l.x0, l.x1, 5.0) {
                    self.fit_column(pi, id);
                }
            }
            return;
        }
        if y < l.body_top || y >= l.status_top {
            return;
        }
        if self.panes[pi].view == ViewMode::Columns {
            if let Some((col, pos)) = self.miller_pos_at(pi, x, y) {
                let row = self.miller_row_at(pi, col, pos);
                let is_dir = row.map_or(false, |r| {
                    let p = &self.panes[pi];
                    let arena = if col == 0 { &p.list.arena } else { match p.miller.get(col - 1) { Some(m) => &m.arena, None => return false } };
                    arena.meta(r as usize).is_dir()
                });
                if is_dir {
                    self.miller_on_select(pi, col, pos);
                }
            }
            return;
        }
        let Some(pos) = self.item_pos_at(pi, x, y) else { return };
        let row = self.panes[pi].list.arena.order().get(pos).copied();
        let Some(row) = row else { return };
        let is_dir = self.panes[pi].list.arena.meta(row as usize).is_dir();
        if is_dir {
            let _ = self.open_row(pi, pos);
        } else {
            self.panes[pi].list.click(Some(pos), false, false);
            self.open_file_row(pi, row);
            self.invalidate();
        }
    }

    /// Key down with the modifier state read at the event. Editors (address
    /// bar, tab rename) take keys first; then Alt+Left/Right/Up, the Ctrl
    /// shortcuts, and the plain keys.
    fn on_key_down(&mut self, vk: u32, ctrl: bool, shift: bool, alt: bool) {
        let pi = self.focused;
        if self.ui3.panel.is_some() && self.panel_key(vk, ctrl, shift, alt) {
            return;
        }
        if self.panes[pi].address.is_some() {
            self.address_key(vk, ctrl);
            return;
        }
        if self.panes[pi].search.focused && self.search_key(pi, vk, ctrl, shift) {
            return;
        }
        if let Some(rp) = self.panes.iter().position(|p| p.row_rename.is_some()) {
            if self.row_rename_key(rp, vk) {
                return;
            }
        }
        if let Some(rp) = self.panes.iter().position(|p| p.rename.is_some()) {
            if self.rename_key(rp, vk) {
                return;
            }
        }
        // Phase 2C: Space toggles the preview pane; PgUp/PgDn step PDF pages.
        if !ctrl && !alt {
            if vk == VK_SPACE.0 as u32 {
                self.toggle_preview();
                return;
            }
            if self.preview.open && self.preview.kind == "pdf" && self.preview.pages > 1 {
                if vk == VK_NEXT.0 as u32 {
                    self.step_preview_page(true);
                    return;
                }
                if vk == VK_PRIOR.0 as u32 {
                    self.step_preview_page(false);
                    return;
                }
            }
        }
        if ctrl && alt {
            if vk == VK_T.0 as u32 {
                self.open_terminal();
            }
            return;
        }
        if alt {
            if vk == VK_LEFT.0 as u32 {
                let _ = self.go_back(pi);
                return;
            }
            if vk == VK_RIGHT.0 as u32 {
                let _ = self.go_forward(pi);
                return;
            }
            if vk == VK_UP.0 as u32 {
                let _ = self.go_up(pi);
                return;
            }
            if vk == VK_RETURN.0 as u32 {
                // Alt+Enter: in-app Properties for the focused item.
                let mut wait = false;
                self.open_panel(PanelKind::Properties, &mut wait);
                return;
            }
            return;
        }
        if ctrl {
            match vk {
                v if v == VK_T.0 as u32 => {
                    let _ = self.tab_new(pi);
                    return;
                }
                v if v == VK_W.0 as u32 => {
                    let idx = self.panes[pi].tabs.active;
                    let _ = self.tab_close(pi, idx);
                    return;
                }
                v if v == VK_D.0 as u32 => {
                    if shift {
                        // Ctrl+Shift+D duplicates the selected items in place.
                        if self.duplicate_sel(pi) {
                            self.pending = None;
                        }
                    } else {
                        let _ = self.tab_dup(pi);
                    }
                    return;
                }
                v if v == VK_F2.0 as u32 => {
                    self.begin_rename(pi);
                    return;
                }
                v if v == VK_R.0 as u32 => {
                    let _ = self.refresh(pi);
                    return;
                }
                v if v == VK_L.0 as u32 => {
                    self.begin_address_edit(pi);
                    return;
                }
                v if v == VK_H.0 as u32 => {
                    // Ctrl+H toggles hidden and system items (D-109).
                    self.set_hidden(None);
                    return;
                }
                v if v == VK_RETURN.0 as u32 => {
                    // Ctrl+Enter on a search hit (box focused or not): open its folder.
                    if self.panes[pi].search.results.is_some() {
                        self.activate_hit(pi, true, false);
                    }
                    return;
                }
                v if v == VK_E_KEY && shift => {
                    if self.panes[pi].search.results.is_some() {
                        self.reveal_hit(pi);
                    }
                    return;
                }
                v if v == VK_F_KEY => {
                    self.focus_search(pi);
                    return;
                }
                v if v == VK_TAB.0 as u32 => {
                    if self.panes.len() == 2 && !shift {
                        self.focus_pane(1 - self.focused);
                    } else {
                        let _ = self.tab_step(pi, !shift);
                    }
                    return;
                }
                v if v == VK_PRIOR.0 as u32 => {
                    if shift {
                        let _ = self.tab_shift(pi, -1);
                    } else {
                        let _ = self.tab_step(pi, false);
                    }
                    return;
                }
                v if v == VK_NEXT.0 as u32 => {
                    if shift {
                        let _ = self.tab_shift(pi, 1);
                    } else {
                        let _ = self.tab_step(pi, true);
                    }
                    return;
                }
                v if v == VK_A.0 as u32 => {
                    self.panes[pi].list.select_all();
                    self.invalidate();
                    return;
                }
                v if v == VK_C_KEY => {
                    // Ctrl+Shift+C copies the full path(s): the hit path in
                    // search results, the selected paths in a folder.
                    if shift {
                        if self.panes[pi].search.results.is_some() {
                            self.copy_hit_path(pi);
                        } else {
                            self.copy_path_sel();
                        }
                    } else {
                        self.copy_sel(false);
                    }
                    return;
                }
                v if v == VK_X_KEY => {
                    self.copy_sel(true);
                    return;
                }
                v if v == VK_V_KEY => {
                    let _ = self.paste();
                    return;
                }
                v if v == VK_Z_KEY => {
                    let _ = self.undo_op();
                    return;
                }
                v if v == VK_Y_KEY => {
                    let _ = self.redo_op();
                    return;
                }
                v if v == VK_N_KEY => {
                    if shift {
                        let _ = self.new_folder(pi);
                    } else {
                        self.open_new_window();
                    }
                    return;
                }
                v if v >= 0x31 && v <= 0x39 => {
                    let _ = self.tab_goto(pi, (v - 0x31) as usize);
                    return;
                }
                v if v == VK_COMMA_KEY => {
                    // Ctrl+, opens Settings (Folder Options).
                    let mut wait = false;
                    self.open_panel(PanelKind::Settings, &mut wait);
                    return;
                }
                _ => return,
            }
        }
        match vk {
            v if v == VK_F2.0 as u32 => {
                self.begin_row_rename(pi);
            }
            v if v == VK_F3_KEY => {
                self.focus_search(pi);
            }
            v if v == VK_F6_KEY => {
                self.cycle_view(pi);
            }
            v if v == VK_F7_KEY => {
                self.toggle_theme();
            }
            v if v == VK_DELETE.0 as u32 => {
                if shift {
                    self.shift_delete();
                } else {
                    let _ = self.delete_sel();
                }
            }
            v if v == VK_F9_KEY => {
                self.panel_hotkey(PanelKind::Versions);
            }
            v if v == VK_F10_KEY => {
                self.panel_hotkey(PanelKind::Jobs);
            }
            v if v == VK_F11_KEY => {
                self.panel_hotkey(PanelKind::Content);
            }
            v if v == VK_F12_KEY => {
                self.panel_hotkey(PanelKind::Updates);
            }
            v if v == VK_F8.0 as u32 => {
                let on = self.panes.len() != 2;
                let _ = self.set_dual(on);
            }
            v if v == VK_F4.0 as u32 => {
                let v = !self.sidebar.visible;
                self.set_sidebar(v);
            }
            v if v == VK_F5.0 as u32 => {
                let _ = self.refresh(pi);
            }
            v if v == VK_TAB.0 as u32 => {
                if self.panes.len() == 2 {
                    self.focus_pane(1 - self.focused);
                } else {
                    self.panes[pi].list.clear_type_buf();
                }
            }
            v if v == VK_RETURN.0 as u32 => {
                // Search results: Enter opens the hit, Shift+Enter opens it with
                // the shell (also after a click moved focus out of the box).
                if self.panes[pi].search.results.is_some() {
                    self.activate_hit(pi, false, shift);
                } else {
                    let pos = {
                        let p = &self.panes[pi];
                        p.list.focus.and_then(|f| p.list.pos_of(f))
                    };
                    if let Some(pos) = pos {
                        let _ = self.open_row(pi, pos);
                    }
                }
            }
            v if v == VK_BACK.0 as u32 => {
                let _ = self.go_back(pi);
            }
            v if v == VK_LEFT.0 as u32 => {
                let parent = self.panes[pi]
                    .tabs
                    .active()
                    .folder
                    .clone()
                    .as_deref()
                    .and_then(coredir_core::path::parent_folder);
                if let Some(p) = parent {
                    let _ = self.navigate_to(pi, &p);
                }
            }
            v if v == VK_ESCAPE.0 as u32 => {
                if self.preview.open {
                    self.close_preview();
                } else if self.panes[pi].search.results.is_some() {
                    self.close_search(pi, true);
                } else {
                    self.panes[pi].list.clear_selection();
                    self.panes[pi].rename = None;
                    self.invalidate();
                }
            }
            v if v == VK_UP.0 as u32 => self.list_nav(pi, Nav::Up, shift),
            v if v == VK_DOWN.0 as u32 => self.list_nav(pi, Nav::Down, shift),
            v if v == VK_PRIOR.0 as u32 => self.list_nav(pi, Nav::PageUp, shift),
            v if v == VK_NEXT.0 as u32 => self.list_nav(pi, Nav::PageDown, shift),
            v if v == VK_HOME.0 as u32 => self.list_nav(pi, Nav::Home, shift),
            v if v == VK_END.0 as u32 => self.list_nav(pi, Nav::End, shift),
            _ => {}
        }
    }

    fn address_key(&mut self, vk: u32, ctrl: bool) {
        let pi = self.focused;
        let mut geometry = false;
        match vk {
            v if v == VK_ESCAPE.0 as u32 => {
                self.cancel_address(pi);
                return;
            }
            v if v == VK_RETURN.0 as u32 => {
                let _ = self.commit_address(pi);
                return;
            }
            v if v == VK_DOWN.0 as u32 => {
                if let Some(a) = self.panes[pi].address.as_mut() {
                    a.down();
                }
            }
            v if v == VK_UP.0 as u32 => {
                if let Some(a) = self.panes[pi].address.as_mut() {
                    a.up();
                }
            }
            v if v == VK_TAB.0 as u32 => {
                self.address_debounce = None;
                unsafe {
                    let _ = KillTimer(self.hwnd, ADDRESS_TIMER_ID);
                }
                if let Some(a) = self.panes[pi].address.as_mut() {
                    a.complete();
                }
                geometry = true;
            }
            v if v == VK_BACK.0 as u32 => {
                let recent = &self.recent;
                if let Some(a) = self.panes[pi].address.as_mut() {
                    a.backspace(recent);
                }
                self.arm_address_complete(pi);
                geometry = true;
            }
            v if v == VK_DELETE.0 as u32 => {
                let recent = &self.recent;
                if let Some(a) = self.panes[pi].address.as_mut() {
                    a.delete(recent);
                }
                self.arm_address_complete(pi);
                geometry = true;
            }
            v if v == VK_LEFT.0 as u32 => {
                if let Some(a) = self.panes[pi].address.as_mut() {
                    a.edit.left();
                }
                geometry = true;
            }
            v if v == VK_RIGHT.0 as u32 => {
                if let Some(a) = self.panes[pi].address.as_mut() {
                    a.edit.right();
                }
                geometry = true;
            }
            v if v == VK_HOME.0 as u32 => {
                if let Some(a) = self.panes[pi].address.as_mut() {
                    a.edit.home();
                }
                geometry = true;
            }
            v if v == VK_END.0 as u32 => {
                if let Some(a) = self.panes[pi].address.as_mut() {
                    a.edit.end();
                }
                geometry = true;
            }
            v if v == VK_A.0 as u32 && ctrl => {
                if let Some(a) = self.panes[pi].address.as_mut() {
                    a.edit.select_all = true;
                }
                geometry = true;
            }
            _ => return,
        }
        if geometry {
            self.refresh_view_geometry();
        }
        self.invalidate();
    }

    /// Keys while a tab title is edited. Returns false for keys the rename
    /// editor does not use (so F5 and the other shortcuts still work).
    fn rename_key(&mut self, pi: usize, vk: u32) -> bool {
        match vk {
            v if v == VK_ESCAPE.0 as u32 => {
                self.cancel_rename(pi);
                true
            }
            v if v == VK_RETURN.0 as u32 => {
                self.commit_rename(pi);
                true
            }
            v if v == VK_BACK.0 as u32 => {
                if let Some(r) = self.panes[pi].rename.as_mut() {
                    r.backspace();
                }
                self.refresh_view_geometry();
                self.invalidate();
                true
            }
            v if v == VK_DELETE.0 as u32 => {
                if let Some(r) = self.panes[pi].rename.as_mut() {
                    r.delete();
                }
                self.refresh_view_geometry();
                self.invalidate();
                true
            }
            v if v == VK_LEFT.0 as u32 => {
                if let Some(r) = self.panes[pi].rename.as_mut() {
                    r.left();
                }
                self.refresh_view_geometry();
                self.invalidate();
                true
            }
            v if v == VK_RIGHT.0 as u32 => {
                if let Some(r) = self.panes[pi].rename.as_mut() {
                    r.right();
                }
                self.refresh_view_geometry();
                self.invalidate();
                true
            }
            v if v == VK_HOME.0 as u32 => {
                if let Some(r) = self.panes[pi].rename.as_mut() {
                    r.home();
                }
                self.refresh_view_geometry();
                self.invalidate();
                true
            }
            v if v == VK_END.0 as u32 => {
                if let Some(r) = self.panes[pi].rename.as_mut() {
                    r.end();
                }
                self.refresh_view_geometry();
                self.invalidate();
                true
            }
            _ => false,
        }
    }

    /// Keys of the in-place row rename editor (Enter commits, Escape cancels).
    fn row_rename_key(&mut self, pi: usize, vk: u32) -> bool {
        let commit;
        match vk {
            v if v == VK_RETURN.0 as u32 => commit = Some(true),
            v if v == VK_ESCAPE.0 as u32 => commit = Some(false),
            v if v == VK_BACK.0 as u32 => {
                if let Some(rr) = self.panes[pi].row_rename.as_mut() {
                    rr.edit.backspace();
                }
                commit = None;
            }
            v if v == VK_DELETE.0 as u32 => {
                if let Some(rr) = self.panes[pi].row_rename.as_mut() {
                    rr.edit.delete();
                }
                commit = None;
            }
            v if v == VK_LEFT.0 as u32 => {
                if let Some(rr) = self.panes[pi].row_rename.as_mut() {
                    rr.edit.left();
                }
                commit = None;
            }
            v if v == VK_RIGHT.0 as u32 => {
                if let Some(rr) = self.panes[pi].row_rename.as_mut() {
                    rr.edit.right();
                }
                commit = None;
            }
            v if v == VK_HOME.0 as u32 => {
                if let Some(rr) = self.panes[pi].row_rename.as_mut() {
                    rr.edit.home();
                }
                commit = None;
            }
            v if v == VK_END.0 as u32 => {
                if let Some(rr) = self.panes[pi].row_rename.as_mut() {
                    rr.edit.end();
                }
                commit = None;
            }
            _ => return false,
        }
        match commit {
            Some(c) => self.finish_row_rename(pi, c),
            None => {
                self.refresh_view_geometry();
                self.invalidate();
            }
        }
        true
    }

    /// Character input: goes to the address bar or a rename editor when one is
    /// open, otherwise to type-to-select in the focused list. Returns true
    /// when the key was used.
    fn on_char(&mut self, c: char, ctrl: bool) -> bool {
        if ctrl || c.is_control() {
            return false;
        }
        if let Some(p) = self.ui3.panel.as_mut() {
            if panel_has_inputs(p.kind) {
                if let Some(i) = p.focus_row {
                    if let Some(e) = p.inputs.get_mut(i) {
                        e.insert(c);
                        p.confirm = None;
                    }
                }
            }
            self.invalidate();
            return true;
        }
        let pi = self.focused;
        if self.panes[pi].address.is_some() {
            let recent = &self.recent;
            if let Some(a) = self.panes[pi].address.as_mut() {
                a.insert(c, recent);
            }
            self.refresh_view_geometry();
            self.arm_address_complete(pi);
            self.invalidate();
            return true;
        }
        if self.panes[pi].search.focused {
            self.panes[pi].search.edit.insert(c);
            self.refresh_search_suggestions(pi);
            self.refresh_view_geometry();
            self.arm_search_debounce(pi);
            self.invalidate();
            return true;
        }
        if let Some(pi) = self.panes.iter().position(|p| p.row_rename.is_some()) {
            if let Some(rr) = self.panes[pi].row_rename.as_mut() {
                rr.edit.insert(c);
            }
            self.refresh_view_geometry();
            self.invalidate();
            return true;
        }
        if let Some(pi) = self.panes.iter().position(|p| p.rename.is_some()) {
            if let Some(r) = self.panes[pi].rename.as_mut() {
                r.insert(c);
            }
            self.refresh_view_geometry();
            self.invalidate();
            return true;
        }
        let now = Instant::now();
        let moved = {
            let p = &mut self.panes[pi];
            let rv = p.rows_visible;
            p.list.type_select(c, now, rv)
        };
        if moved {
            self.update_scrollbar();
            self.invalidate();
        }
        moved
    }
}

/// Visible items on one page of a pane: grid cells in grid view, rows otherwise.
fn visible_items_in(layout: &PaneLayout, view: ViewMode) -> usize {
    if view.is_icons() {
        let body = Rect::new(layout.x0, layout.body_top, layout.x1, layout.body_bottom);
        views::cell_layout(view, body).visible_cells
    } else {
        visible_rows_in(layout)
    }
}

fn icon_key(class: &str, large: bool) -> String {
    format!("{}|{}", if large { "L" } else { "S" }, class)
}

fn sort_key_of(id: ColId) -> SortKey {
    match id {
        ColId::Name => SortKey::Name,
        ColId::Type => SortKey::Type,
        ColId::Size => SortKey::Size,
        ColId::Date => SortKey::DateModified,
    }
}

// ---------------------------------------------------------------------------
// Phase 1D/1E/1F: views, icons, columns, context menu, theme, rename, new,
// file operations and settings.
// ---------------------------------------------------------------------------
impl App {
    fn recompute_journal(&mut self) {
        let (u, r) = ops::journal_status(&self.local_dir.join("journal"));
        self.undoable = u;
        self.redoable = r;
    }

    fn save_settings(&mut self) {
        let Some(dir) = self.roaming_dir.clone() else { return };
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("settings.toml");
        let tmp = path.with_extension("toml.tmp");
        if std::fs::write(&tmp, self.settings.to_toml()).is_ok() && std::fs::rename(&tmp, &path).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }

    /// Install the saved theme at once (startup, helper commands and the
    /// bench window): name and colors switch in the same frame.
    fn apply_theme(&mut self) {
        self.theme_setting = self.settings.theme;
        self.theme = effective_theme(self.theme_setting, self.system_dark);
        let tokens = theme::resolve(self.theme_setting, self.system_dark);
        self.tokens = tokens;
        self.shown_tokens = *tokens;
        self.theme_fade = None;
        window::set_titlebar_dark(self.hwnd, theme::name(tokens) == "dark");
        unsafe {
            let _ = KillTimer(self.hwnd, THEME_TIMER_ID);
        }
        self.gdi.set_theme(tokens);
        if let Some(r) = self.d2d.as_mut() {
            r.set_theme(tokens);
        }
        self.invalidate();
    }

    /// Switch to the saved theme while the window is open. The interactive
    /// window blends the colors to the new table over ~200 ms with an ease-out
    /// curve; the bench/helper window switches at once.
    fn apply_theme_animated(&mut self) {
        if !self.interactive {
            self.apply_theme();
            return;
        }
        self.theme_setting = self.settings.theme;
        self.theme = effective_theme(self.theme_setting, self.system_dark);
        let target = theme::resolve(self.theme_setting, self.system_dark);
        window::set_titlebar_dark(self.hwnd, theme::name(target) == "dark");
        let from = self.shown_tokens;
        if self.theme_fade.is_none() && from == *target {
            // Same colors (for example light -> system on a light Windows):
            // only the reported theme name changes.
            self.tokens = target;
            self.gdi.set_theme_name(target);
            if let Some(r) = self.d2d.as_mut() {
                r.set_theme_name(target);
            }
            return;
        }
        self.tokens = target;
        self.theme_fade = Some(ThemeFade { from, to: target, start: Instant::now() });
        self.gdi.set_theme_name(target);
        if let Some(r) = self.d2d.as_mut() {
            r.set_theme_name(target);
        }
        let timer_ok = unsafe { SetTimer(self.hwnd, THEME_TIMER_ID, THEME_TIMER_MS, None) != 0 };
        if !timer_ok {
            // No timer: show the target colors at once instead of a stuck frame.
            self.apply_theme();
            return;
        }
        self.invalidate();
    }

    /// WM_TIMER: one step of the theme cross-fade.
    fn on_theme_timer(&mut self) {
        let Some((from, to, start)) = self.theme_fade.as_ref().map(|f| (f.from, f.to, f.start)) else {
            unsafe {
                let _ = KillTimer(self.hwnd, THEME_TIMER_ID);
            }
            return;
        };
        let elapsed_ms = start.elapsed().as_secs_f32() * 1000.0;
        let (colors, done) = theme_fade_step(&from, to, elapsed_ms);
        self.shown_tokens = colors;
        self.gdi.set_colors(&colors);
        if let Some(r) = self.d2d.as_mut() {
            r.set_colors(&colors);
        }
        if done {
            self.theme_fade = None;
            unsafe {
                let _ = KillTimer(self.hwnd, THEME_TIMER_ID);
            }
        }
        self.invalidate();
    }

    fn set_theme_setting(&mut self, t: ThemeSetting) {
        self.settings.theme = t;
        self.apply_theme_animated();
        self.save_settings();
    }

    /// F7: switch between light and dark while the window is open. The chosen
    /// theme is saved as an explicit `theme = "light"` or `"dark"`.
    fn toggle_theme(&mut self) {
        let next = toggled_theme(self.theme);
        self.set_theme_setting(next);
    }

    /// Windows changed its app theme (WM_SETTINGCHANGE): re-read the setting
    /// when CoreDir follows Windows.
    fn on_setting_change(&mut self) {
        let sys = shellglue::system_prefers_dark();
        if sys != self.system_dark && self.settings.theme == ThemeSetting::System {
            self.system_dark = sys;
            self.apply_theme_animated();
        }
    }

    fn register_hotkey(&mut self) {
        unsafe {
            let _ = UnregisterHotKey(self.hwnd, HOTKEY_ID);
            let _ = UnregisterHotKey(self.hwnd, QUICK_FIND_HOTKEY_ID);
        }
        self.hotkey_registered = false;
        self.quick_find_registered = false;
        if !self.interactive {
            return;
        }
        if let Some((mods, vk)) = shellglue::parse_hotkey(&self.settings.hotkey) {
            let ok = unsafe {
                RegisterHotKey(
                    self.hwnd,
                    HOTKEY_ID,
                    windows::Win32::UI::Input::KeyboardAndMouse::HOT_KEY_MODIFIERS(mods),
                    vk,
                )
            }
            .is_ok();
            self.hotkey_registered = ok;
        }
        if let Some((mods, vk)) = shellglue::parse_hotkey(&self.settings.quick_find_hotkey) {
            let ok = unsafe {
                RegisterHotKey(
                    self.hwnd,
                    QUICK_FIND_HOTKEY_ID,
                    windows::Win32::UI::Input::KeyboardAndMouse::HOT_KEY_MODIFIERS(mods),
                    vk,
                )
            }
            .is_ok();
            self.quick_find_registered = ok;
        }
    }

    fn apply_view_settings(&mut self) {
        let view = match self.settings.view {
            ViewSetting::Details => ViewMode::Details,
            ViewSetting::List => ViewMode::List,
            ViewSetting::Tiles => ViewMode::Tiles,
            ViewSetting::Grid => ViewMode::Grid,
            ViewSetting::Columns => ViewMode::Columns,
        };
        let cols = ColumnLayout::parse(&self.settings.details_columns).unwrap_or_default();
        for p in self.panes.iter_mut() {
            p.view = view;
            p.columns = cols.clone();
            if view != ViewMode::Columns {
                p.miller.clear();
                p.miller_active = 0;
            }
        }
    }

    fn cycle_view(&mut self, pi: usize) {
        let next = self.panes[pi].view.next();
        self.set_view(pi, next);
    }

    fn set_view(&mut self, pi: usize, mode: ViewMode) {
        {
            let p = &mut self.panes[pi];
            if p.view == mode {
                return;
            }
            p.view = mode;
            p.miller.clear();
            p.miller_active = 0;
            p.address = None;
            p.row_rename = None;
        }
        self.update_metrics();
        self.update_scrollbar();
        self.invalidate();
    }

    fn apply_columns_all(&mut self) {
        let c = self.panes[self.focused].columns.clone();
        for p in self.panes.iter_mut() {
            p.columns = c.clone();
        }
    }

    fn save_columns(&mut self) {
        let custom = self.panes[self.focused].columns.custom;
        self.settings.details_columns = if custom { self.panes[self.focused].columns.to_setting() } else { String::new() };
        self.save_settings();
    }

    fn fit_column(&mut self, pi: usize, id: ColId) {
        {
            let l = self.panes[pi].layout;
            if !self.panes[pi].columns.custom {
                self.panes[pi].columns.customize(l.x0, l.x1);
            }
        }
        let p = &self.panes[pi];
        let measure = &mut self.measure;
        let mut scratch = String::new();
        let mut widest: f32 = 40.0;
        for pos in 0..p.list.arena.len() {
            let row = p.list.arena.row_at(pos) as usize;
            let meta = *p.list.arena.meta(row);
            scratch.clear();
            match id {
                ColId::Name => scratch.push_str(p.list.arena.name(row)),
                ColId::Type => fmt_type(meta.is_dir(), p.list.arena.ext(row), &mut scratch),
                ColId::Size => {
                    if !meta.is_dir() {
                        fmt_size(meta.size, &mut scratch);
                    }
                }
                ColId::Date => fmt_filetime(meta.mtime, &mut scratch),
            }
            if scratch.is_empty() {
                continue;
            }
            let w = measure.width_dip(&scratch);
            if w > widest {
                widest = w;
            }
        }
        self.panes[pi].columns.resize(id, ColumnLayout::fit_width(widest));
        self.apply_columns_all();
        self.save_columns();
        self.invalidate();
    }

    fn apply_column_cmd(&mut self, cmd: ColumnCmd) {
        let pi = self.focused;
        let l = self.panes[pi].layout;
        match cmd {
            ColumnCmd::Set(id, w) => {
                if !self.panes[pi].columns.custom {
                    self.panes[pi].columns.customize(l.x0, l.x1);
                }
                self.panes[pi].columns.resize(id, w);
                self.apply_columns_all();
                self.save_columns();
            }
            ColumnCmd::Move(a, b) => {
                if !self.panes[pi].columns.custom {
                    self.panes[pi].columns.customize(l.x0, l.x1);
                }
                self.panes[pi].columns.move_col(a, b);
                self.apply_columns_all();
                self.save_columns();
            }
            ColumnCmd::Fit(id) => self.fit_column(pi, id),
            ColumnCmd::Reset => {
                self.panes[pi].columns = ColumnLayout::default();
                self.apply_columns_all();
                self.save_columns();
                self.invalidate();
            }
        }
    }

    // ---- Icons ----------------------------------------------------------

    fn icon_lookup(&mut self, name: &str, is_dir: bool, full: &str, large: bool) -> Option<Arc<IconImage>> {
        let (class, needs_path) = shellglue::icon_class_for(name, is_dir);
        // Per-file icons (exe/lnk/ico/...) key on the full path, so two programs
        // in one folder never share a cache entry.
        let key = if needs_path {
            format!("{}|path:{}", if large { "L" } else { "S" }, full)
        } else {
            icon_key(&class, large)
        };
        if let Some(img) = self.icon_cache.get(&IconKey(key.clone())) {
            return Some(img);
        }
        if !self.icon_inflight.contains(&key) {
            self.icon_inflight.insert(key.clone());
            let path = if needs_path { full.to_string() } else { String::new() };
            let _ = self.icon_tx.send(IconJob { key, class, path, is_dir, large });
        }
        None
    }

    /// Ask the icon worker for the icons of the visible items of every pane.
    fn collect_icons(&mut self) {
        let mut all: Vec<Vec<Option<Arc<IconImage>>>> = Vec::with_capacity(self.panes.len());
        for pi in 0..self.panes.len() {
            let view = self.panes[pi].view;
            let mut icons: Vec<Option<Arc<IconImage>>> = Vec::new();
            if view != ViewMode::Columns && self.panes[pi].list.load == LoadState::Ready {
                let large = view.is_icons();
                let (start, count) = {
                    let p = &self.panes[pi];
                    let total = p.list.arena.len();
                    let start = p.list.top.min(total);
                    let end = (start + p.rows_visible.max(1)).min(total);
                    (start, end - start)
                };
                let mut buf: Vec<u16> = Vec::new();
                for i in 0..count {
                    let (name, is_dir, full) = {
                        let p = &self.panes[pi];
                        let row = p.list.arena.row_at(start + i) as usize;
                        let name = p.list.arena.name(row).to_string();
                        let is_dir = p.list.arena.meta(row).is_dir();
                        let (_, needs_path) = shellglue::icon_class_for(&name, is_dir);
                        let mut full = String::new();
                        if needs_path {
                            if let Some(sr) = &p.search.results {
                                full = sr.paths.get(row).cloned().unwrap_or_default();
                            } else {
                                buf.clear();
                                p.list.arena.build_path(row, &mut buf);
                                full = String::from_utf16_lossy(&buf);
                            }
                        }
                        (name, is_dir, full)
                    };
                    icons.push(self.icon_lookup(&name, is_dir, &full, large));
                }
            }
            all.push(icons);
        }
        self.viewport_icons = all;
    }

    fn on_icons_msg(&mut self) {
        let mut changed = false;
        loop {
            match self.icon_rx.try_recv() {
                Ok(done) => {
                    self.icon_inflight.remove(&done.key);
                    if let Some(img) = done.image {
                        let key = IconKey(done.key.clone());
                        if self.icon_cache.peek(&key).is_none() && self.icon_cache.insert(key, Arc::new(img)) {
                            self.icons_loaded += 1;
                        }
                        changed = true;
                    }
                }
                Err(_) => break,
            }
        }
        if changed {
            self.invalidate();
        }
    }

    fn flood_icons(&mut self, n: usize) {
        for i in 0..n {
            let key = IconKey(icon_key(&format!("flood:{i}"), true));
            let img = IconImage::synthetic(48, 48, [(i * 37 % 255) as u8, (i * 91 % 255) as u8, (i * 53 % 255) as u8, 0xFF]);
            self.icon_cache.insert(key, Arc::new(img));
        }
    }

    // ---- Miller columns ---------------------------------------------------

    fn miller_visible(l: &PaneLayout) -> usize {
        (((l.body_bottom - l.body_top) - 6.0).max(0.0) / ROW_H).floor() as usize
    }

    /// Miller column index and display position under (x, y).
    fn miller_pos_at(&self, pi: usize, x: f32, y: f32) -> Option<(usize, usize)> {
        let p = &self.panes[pi];
        if p.view != ViewMode::Columns {
            return None;
        }
        let l = p.layout;
        let body = Rect::new(l.x0, l.body_top, l.x1, l.body_bottom);
        let n = 1 + p.miller.len();
        let rects = views::miller_cols(body, n);
        let ci = rects.iter().position(|r| x >= r.l && x < r.r && y >= r.t && y < r.b)?;
        let cr = rects[ci];
        let row = ((y - (cr.t + 2.0)) / ROW_H).floor().max(0.0) as usize;
        let (top, len) = if ci == 0 {
            (p.list.top, p.list.arena.len())
        } else {
            match p.miller.get(ci - 1) {
                Some(m) => (m.top, m.arena.len()),
                None => return None,
            }
        };
        let pos = top + row;
        if pos < len {
            Some((ci, pos))
        } else {
            None
        }
    }

    fn miller_row_at(&self, pi: usize, col: usize, pos: usize) -> Option<u32> {
        let p = &self.panes[pi];
        let arena = if col == 0 {
            &p.list.arena
        } else {
            &p.miller.get(col - 1)?.arena
        };
        arena.order().get(pos).copied()
    }

    /// Select a row in a Miller column: a folder opens the next column.
    fn miller_on_select(&mut self, pi: usize, col: usize, pos: usize) {
        let (is_dir, full, sort, row_id) = {
            let p = &self.panes[pi];
            let arena = if col == 0 {
                &p.list.arena
            } else {
                match p.miller.get(col - 1) {
                    Some(m) => &m.arena,
                    None => return,
                }
            };
            let Some(&row) = arena.order().get(pos) else { return };
            let r = row as usize;
            let is_dir = arena.meta(r).is_dir();
            let mut buf = Vec::new();
            arena.build_path(r, &mut buf);
            (is_dir, String::from_utf16_lossy(&buf), p.list.sort, row)
        };
        {
            let p = &mut self.panes[pi];
            if col == 0 {
                p.miller.clear();
            } else {
                // Keep the clicked column and drop the columns to its right;
                // mark the clicked row so the highlight follows the click.
                p.miller.truncate(col);
                if let Some(m) = p.miller.get_mut(col - 1) {
                    m.sel_row = Some(row_id);
                }
            }
            p.miller_active = col;
        }
        if !is_dir || full.is_empty() {
            self.invalidate();
            return;
        }
        let Some(pool) = &self.list_pool else { return };
        self.list_gen += 1;
        let gen = self.list_gen;
        let request = ListRequest {
            generation: gen,
            folder: Some(to_full_path_utf16(&full)),
            sort,
            arena: Some(RowArena::new()),
            password: None,
            show_hidden: self.settings.show_hidden,
        };
        self.panes[pi].miller.push(MillerCol {
            folder: full,
            message: Some("Reading folder...".into()),
            arena: RowArena::new(),
            top: 0,
            sel_row: None,
            visible: 0,
        });
        self.miller_load = Some((pi, col, gen));
        pool.request(request);
        self.invalidate();
    }

    // ---- Selection helpers ------------------------------------------------

    fn selection_rows(&self, pi: usize) -> Vec<u32> {
        let p = &self.panes[pi];
        if !p.list.sel.is_empty() {
            p.list.sel.clone()
        } else {
            p.list.focus.into_iter().collect()
        }
    }

    fn row_path(&self, pi: usize, row: u32) -> String {
        let p = &self.panes[pi];
        if let Some(sr) = &p.search.results {
            return sr.paths.get(row as usize).cloned().unwrap_or_default();
        }
        let mut buf = Vec::new();
        p.list.arena.build_path(row as usize, &mut buf);
        String::from_utf16_lossy(&buf)
    }

    fn selected_paths(&self, pi: usize) -> Vec<String> {
        self.selection_rows(pi).into_iter().map(|r| self.row_path(pi, r)).collect()
    }

    fn menu_target(&self) -> String {
        let pi = self.focused;
        let rows = self.selection_rows(pi);
        if let Some(&r) = rows.first() {
            let path = self.row_path(pi, r);
            if !path.is_empty() {
                return path;
            }
        }
        self.panes[pi].list.folder.clone().unwrap_or_default()
    }

    /// Display position of the item under (x, y) in pane `pi` (details or
    /// grid view).
    fn item_pos_at(&self, pi: usize, x: f32, y: f32) -> Option<usize> {
        let p = &self.panes[pi];
        let l = p.layout;
        if y < l.body_top || y >= l.body_bottom || x < l.x0 || x >= l.x1 {
            return None;
        }
        let total = p.list.arena.len();
        let pos = if p.view.is_icons() {
            let body = Rect::new(l.x0, l.body_top, l.x1, l.body_bottom);
            let gl = views::cell_layout(p.view, body);
            let slot = views::cell_at(p.view, body, gl.cols, x, y)?;
            p.list.top + slot
        } else {
            let row = ((y - l.body_top) / ROW_H).floor().max(0.0) as usize;
            p.list.top + row
        };
        if pos < total {
            Some(pos)
        } else {
            None
        }
    }

    // ---- Context menu -----------------------------------------------------

    fn next_menu_gen(&mut self) -> u64 {
        self.menu_gen += 1;
        self.menu_gen
    }

    /// Right-click menu of a sidebar drive: Open, Format... and Disk Management.
    fn show_drive_menu(&mut self, d: &coredir_ui::sidebar::SidebarDrive) {
        let mut pt = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
        }
        let cmd = shellglue::show_drive_menu(self.hwnd, pt.x, pt.y);
        let pi = self.focused;
        match cmd {
            shellglue::DRIVE_MENU_OPEN => {
                let _ = self.navigate_to(pi, &d.path);
            }
            shellglue::DRIVE_MENU_FORMAT => {
                if let Some(letter) = d.path.chars().next().filter(|c| c.is_ascii_alphabetic()) {
                    shellglue::format_drive(self.hwnd, letter.to_ascii_uppercase() as u32 - 'A' as u32);
                }
            }
            shellglue::DRIVE_MENU_DISKMGMT => {
                shell_open_page(self.hwnd, "diskmgmt.msc", "");
            }
            _ => {}
        }
        self.invalidate();
    }

    fn on_rbutton_up(&mut self, x: f32, y: f32) {
        if self.sidebar.visible && self.sidebar_rect.contains(x, y) {
            if let Some(SidebarRowKind::Drive(i)) = layout::sidebar_hit(&self.sidebar_rows, x, y) {
                if self.interactive {
                    let drive = self.sidebar.drives.get(i).cloned();
                    if let Some(d) = drive {
                        self.show_drive_menu(&d);
                    }
                }
                return;
            }
        }
        let Some(pi) = self.panes.iter().position(|p| p.rect.contains(x, y)) else { return };
        self.focus_pane(pi);
        if let Some(pos) = self.item_pos_at(pi, x, y) {
            let already = {
                let p = &self.panes[pi];
                p.list.focus.and_then(|f| p.list.pos_of(f)) == Some(pos)
            };
            if !already {
                self.panes[pi].list.click(Some(pos), false, false);
            }
        }
        // Inside an archive: a small menu with the extract actions (D-107).
        if self.archive_ref(pi).is_some() {
            if self.interactive {
                self.show_archive_menu();
            }
            return;
        }
        let target = self.menu_target();
        if target.is_empty() {
            return;
        }
        let mut pt = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
        }
        let gen = self.next_menu_gen();
        if let Some(m) = &self.menu {
            let _ = m.tx.send(MenuCmd::BuildReal { target, gen });
        }
        self.menu_pending = Some(MenuPending { gen, started: Instant::now(), popup: Some((pt.x, pt.y)) });
        self.menu_fallback = false;
        self.menu_hang_ms = None;
        unsafe {
            SetTimer(self.hwnd, MENU_TIMER_ID, MENU_TIMEOUT_MS as u32, None);
        }
        self.invalidate();
    }

    /// `WM_APP_MENU`: the worker built a menu (or finished a hung test build).
    fn on_menu_msg(&mut self) {
        let tx = self.menu.as_ref().map(|m| m.tx.clone());
        let results = self.menu.as_ref().map(|m| m.results.clone());
        let (Some(tx), Some(results)) = (tx, results) else { return };
        let Some(mp) = self.menu_pending.take() else {
            // Late result (the timer already used the fallback menu): drop it.
            results.drop_stale(0);
            let _ = tx.send(MenuCmd::Destroy);
            return;
        };
        let Some(res) = results.take(mp.gen) else {
            self.menu_pending = Some(mp);
            return;
        };
        unsafe {
            let _ = KillTimer(self.hwnd, MENU_TIMER_ID);
        }
        if res.real {
            self.real_menu_ms = Some(res.ms);
            self.real_menu_items = Some(res.items);
            self.real_menu_ok = Some(res.ok);
        }
        if let Some((x_px, y_px)) = mp.popup {
            if self.interactive {
                if res.ok && res.hmenu != 0 {
                    let cmd = shellglue::track_popup(self.hwnd, res.hmenu, x_px, y_px);
                    match cmd {
                        0 => {
                            let _ = tx.send(MenuCmd::Destroy);
                        }
                        // CoreDir's own items added to the real menu (D-107).
                        shellglue::MENU_VERSIONS_ID => {
                            let _ = tx.send(MenuCmd::Destroy);
                            self.panel_hotkey(PanelKind::Versions);
                        }
                        shellglue::MENU_EXTRACT_ID => {
                            let _ = tx.send(MenuCmd::Destroy);
                            let path = self.menu_target();
                            if let Some(dest) = Self::default_extract_dest(&path) {
                                if self.start_extract_archive_file(&path, dest.clone()) {
                                    self.notice = Some(format!("Extracting to {dest}..."));
                                    self.update_metrics();
                                } else if let Some(e) = self.extract.error.clone() {
                                    self.show_error(format!("The extraction could not start. {e}"));
                                }
                            }
                            self.invalidate();
                        }
                        // CoreDir's own commands in the real menu (D-109); each
                        // runs the same action as its fallback-menu id.
                        shellglue::MENU_BATCH_ID => { let _ = tx.send(MenuCmd::Destroy); self.execute_basic(16); }
                        shellglue::MENU_COMPRESS_ID => { let _ = tx.send(MenuCmd::Destroy); self.execute_basic(17); }
                        shellglue::MENU_SHARE_ID => { let _ = tx.send(MenuCmd::Destroy); self.execute_basic(18); }
                        shellglue::MENU_OPENWITH_ID => { let _ = tx.send(MenuCmd::Destroy); self.execute_basic(19); }
                        shellglue::MENU_PIN_ID => { let _ = tx.send(MenuCmd::Destroy); self.execute_basic(20); }
                        shellglue::MENU_NEW_FOLDER_ID => { let _ = tx.send(MenuCmd::Destroy); self.execute_basic(8); }
                        shellglue::MENU_NEW_TXT_ID => { let _ = tx.send(MenuCmd::Destroy); self.execute_basic(14); }
                        shellglue::MENU_NEW_RTF_ID => { let _ = tx.send(MenuCmd::Destroy); self.execute_basic(21); }
                        shellglue::MENU_NEW_MD_ID => { let _ = tx.send(MenuCmd::Destroy); self.execute_basic(22); }
                        shellglue::MENU_NEW_BMP_ID => { let _ = tx.send(MenuCmd::Destroy); self.execute_basic(23); }
                        shellglue::MENU_NEW_ZIP_ID => { let _ = tx.send(MenuCmd::Destroy); self.execute_basic(24); }
                        _ => {
                            let _ = tx.send(MenuCmd::Invoke(cmd));
                        }
                    }
                } else {
                    let cmd = shellglue::show_basic_menu(self.hwnd, x_px, y_px);
                    self.execute_basic(cmd);
                }
            } else {
                let _ = tx.send(MenuCmd::Destroy);
            }
        } else {
            let _ = tx.send(MenuCmd::Destroy);
        }
        self.invalidate();
    }

    /// `WM_TIMER`: the shell handler did not answer in time, show the basic menu.
    fn on_menu_timer(&mut self) {
        unsafe {
            let _ = KillTimer(self.hwnd, MENU_TIMER_ID);
        }
        let Some(mp) = self.menu_pending.take() else { return };
        self.menu_fallback = true;
        self.menu_hang_ms = Some(mp.started.elapsed().as_secs_f64() * 1000.0);
        if let Some((x_px, y_px)) = mp.popup {
            if self.interactive {
                let cmd = shellglue::show_basic_menu(self.hwnd, x_px, y_px);
                self.execute_basic(cmd);
            }
        }
        self.invalidate();
    }

    fn execute_basic(&mut self, cmd: u32) {
        let pi = self.focused;
        match cmd {
            1 => {
                if let Some(f) = self.panes[pi].list.focus.and_then(|r| self.panes[pi].list.pos_of(r)) {
                    let _ = self.open_row(pi, f);
                }
            }
            2 => self.open_new_window(),
            3 => self.copy_sel(false),
            4 => self.copy_sel(true),
            5 => self.begin_row_rename(pi),
            6 => {
                let _ = self.delete_sel();
            }
            7 => {
                let mut wait = false;
                self.open_panel(PanelKind::Properties, &mut wait);
            }
            8 => {
                let _ = self.new_folder(pi);
            }
            16 => {
                let mut wait = false;
                self.open_rename_panel(&mut wait);
            }
            17 => {
                self.compress_cmd(true);
            }
            18 => self.start_share(),
            19 => self.open_with(),
            20 => self.pin_current(None),
            9 => {
                let _ = self.refresh(pi);
            }
            10 => {
                self.panel_hotkey(PanelKind::Versions);
            }
            11 => self.open_terminal(),
            12 => {
                self.copy_path_sel();
            }
            13 => {
                let pi = self.focused;
                self.duplicate_sel(pi);
            }
            14 => {
                let pi = self.focused;
                self.new_text_file(pi);
            }
            21 => {
                self.new_item_cmd("rtf");
            }
            22 => {
                self.new_item_cmd("md");
            }
            23 => {
                self.new_item_cmd("bmp");
            }
            24 => {
                self.new_item_cmd("zip");
            }
            15 => {
                let mut wait = false;
                self.open_panel(PanelKind::Updates, &mut wait);
            }
            _ => {}
        }
    }

    // ---- Theme / settings -------------------------------------------------

    fn set_setting(&mut self, key: &str, value: &str) {
        match key {
            "verify_copy" => {
                self.settings.verify_copy = value == "on" || value == "true" || value == "1";
                self.save_settings();
            }
            "helper" => {
                self.settings.helper = value == "on" || value == "true" || value == "1";
                self.save_settings();
            }
            "hotkey" => {
                let spec = value.trim();
                if spec.is_empty() || shellglue::parse_hotkey(spec).is_some() {
                    self.settings.hotkey = spec.to_string();
                    self.register_hotkey();
                    self.save_settings();
                }
            }
            "quick_find_hotkey" => {
                let spec = value.trim();
                if spec.is_empty() || shellglue::parse_hotkey(spec).is_some() {
                    self.settings.quick_find_hotkey = spec.to_string();
                    self.register_hotkey();
                    self.save_settings();
                }
            }
            "folders_first" => {
                let v = value == "on" || value == "true" || value == "1";
                self.settings.folders_first = v;
                self.save_settings();
                for p in self.panes.iter_mut() {
                    for t in p.tabs.tabs.iter_mut() {
                        t.sort.folders_first = v;
                    }
                    p.list.sort.folders_first = v;
                    p.tabs.active_mut().sort = p.list.sort;
                }
                for pi in 0..self.panes.len() {
                    if self.panes[pi].list.load == LoadState::Ready {
                        self.start_sort(pi);
                    }
                }
            }
            "shell" => {
                let exe = std::env::current_exe().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
                let r = if value == "on" || value == "true" || value == "1" {
                    shellglue::install_shell_entry(&exe)
                } else {
                    shellglue::uninstall_shell_entry()
                };
                if let Err(e) = r {
                    self.notice = Some(format!("The folder menu entry could not be changed. {e}"));
                    self.update_metrics();
                }
            }
            "view" => {
                if let Some(v) = parse_view(value) {
                    self.set_view(self.focused, v);
                }
            }
            "show_hidden" => {
                let v = value == "on" || value == "true" || value == "1";
                self.set_hidden(Some(v));
            }
            "index_skip_defaults" => {
                self.settings.index_skip_defaults = value == "on" || value == "true" || value == "1";
                self.save_settings();
                self.refresh_index_options();
            }
            "index_skips" => {
                let v = value.trim();
                if valid_skip_names(v) {
                    self.settings.index_skips = v.to_string();
                    self.save_settings();
                    self.refresh_index_options();
                }
            }
            "index_skip_off" => {
                let v = value.trim();
                if valid_skip_names(v) {
                    self.settings.index_skip_off = v.to_string();
                    self.save_settings();
                    self.refresh_index_options();
                }
            }
            "update_manifest" => {
                let v = value.trim();
                if v.is_empty() || settings::valid_update_manifest(v) {
                    self.settings.update_manifest = v.to_string();
                    self.save_settings();
                    // A new update source starts a clean check.
                    self.ui3.update = ui3::UpdateInfo::default();
                    self.sync_sidebar_update();
                }
            }
            "update_auto" => {
                self.settings.update_auto = value == "on" || value == "true" || value == "1";
                self.save_settings();
            }
            _ => {}
        }
        self.invalidate();
    }

    /// Push the current index skip settings to the search worker. The next
    /// scan or rebuild uses them.
    fn refresh_index_options(&self) {
        if let Ok(mut g) = self.index_options.lock() {
            *g = index_scan_options(&self.settings);
        }
    }

    // ---- Row rename, new items, properties --------------------------------

    fn begin_row_rename(&mut self, pi: usize) {
        if self.block_in_archive(pi, "Rename") {
            return;
        }
        let target = {
            let p = &self.panes[pi];
            p.list
                .focus
                .or_else(|| p.list.sel.first().copied())
                .map(|r| (r, p.list.arena.name(r as usize).to_string(), p.list.arena.meta(r as usize).is_dir()))
        };
        let Some((row, name, is_dir)) = target else { return };
        let (s, _e) = validate::rename_selection(&name, is_dir);
        let byte_start = name.char_indices().nth(s).map(|(i, _)| i).unwrap_or(name.len());
        let edit = TextEdit::new_at(&name, byte_start);
        {
            let p = &mut self.panes[pi];
            p.address = None;
            p.rename = None;
            p.row_rename = Some(RowRename { row, edit });
        }
        self.refresh_view_geometry();
        self.invalidate();
    }

    /// Commit the inline rename editor: validate the name, rename on disk and
    /// refresh the folder with the renamed row selected.
    fn finish_row_rename(&mut self, pi: usize, commit: bool) {
        let Some(rr) = self.panes[pi].row_rename.take() else { return };
        let new_name = rr.edit.text().trim().to_string();
        if !commit {
            self.invalidate();
            return;
        }
        self.rename_row_to(pi, rr.row, &new_name);
    }

    fn rename_first_to(&mut self, text: &str) -> bool {
        let pi = self.focused;
        let Some(row) = self.panes[pi].list.focus.or_else(|| self.panes[pi].list.sel.first().copied()) else { return false };
        self.rename_row_to(pi, row, text.trim())
    }

    /// Returns true when a folder refresh was started.
    fn rename_row_to(&mut self, pi: usize, row: u32, new_name: &str) -> bool {
        if self.block_in_archive(pi, "Rename") {
            return false;
        }
        let old_name = self.panes[pi].list.arena.name(row as usize).to_string();
        if new_name.is_empty() || new_name == old_name {
            self.invalidate();
            return false;
        }
        if let Err(e) = validate::validate_name(new_name) {
            self.show_error(format!("{} ({})", e.message(), old_name));
            return false;
        }
        let old_path = self.row_path(pi, row);
        let journal = self.local_dir.join("journal");
        let mut started = false;
        match ops::rename_path(&old_path, new_name, &journal) {
            Ok(_) => {
                self.recompute_journal();
                self.rename_after_refresh = Some(new_name.to_string());
                started = self.refresh(pi);
            }
            Err(e) => self.show_error(format!("The item could not be renamed. {e}")),
        }
        self.invalidate();
        started
    }

    /// Friendly error in the notice banner (click the banner or DISMISS).
    fn show_error(&mut self, msg: String) {
        self.notice = Some(msg);
        self.update_metrics();
        self.invalidate();
    }

    fn new_folder(&mut self, pi: usize) -> bool {
        if self.block_in_archive(pi, "New folder") {
            return false;
        }
        let Some(folder) = self.panes[pi].list.folder.clone() else { return false };
        let name = validate::unique_name("New folder", "", &|n| Path::new(&folder).join(n).exists());
        match std::fs::create_dir(Path::new(&folder).join(&name)) {
            Ok(()) => {
                self.rename_after_refresh = Some(name);
                return self.refresh(pi);
            }
            Err(e) => self.show_error(format!("The new folder could not be created. {e}")),
        }
        false
    }

    fn new_text_file(&mut self, pi: usize) -> bool {
        if self.block_in_archive(pi, "New text file") {
            return false;
        }
        let Some(folder) = self.panes[pi].list.folder.clone() else { return false };
        let name = validate::unique_name("New Text Document", "txt", &|n| Path::new(&folder).join(n).exists());
        match std::fs::OpenOptions::new().write(true).create_new(true).open(Path::new(&folder).join(&name)) {
            Ok(_) => {
                self.rename_after_refresh = Some(name);
                return self.refresh(pi);
            }
            Err(e) => self.show_error(format!("The new text file could not be created. {e}")),
        }
        false
    }

    fn open_new_window(&mut self) {
        let Some(folder) = self.panes[self.focused].list.folder.clone() else { return };
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe).arg("--new-window").arg(folder).spawn();
        }
    }


    // ---- D-109: File Explorer gaps ---------------------------------------

    /// Create a new item of `kind` in the focused folder (tools::NEW_KINDS).
    fn new_item_cmd(&mut self, kind: &str) -> bool {
        if self.block_in_archive(self.focused, "New") {
            return false;
        }
        let pi = self.focused;
        let Some(folder) = self.panes[pi].list.folder.clone() else { return false };
        match tools::new_item(Path::new(&folder), kind) {
            Ok(name) => {
                self.rename_after_refresh = Some(name);
                self.refresh(pi)
            }
            Err(e) => {
                self.show_error(format!("The new item could not be created. {e}"));
                false
            }
        }
    }

    /// Show or hide hidden and system items in every pane (Ctrl+H).
    fn set_hidden(&mut self, want: Option<bool>) {
        let new = want.unwrap_or(!self.settings.show_hidden);
        self.settings.show_hidden = new;
        self.save_settings();
        for pi in 0..self.panes.len() {
            if self.panes[pi].list.folder.is_some() && self.panes[pi].list.load != LoadState::Loading {
                let _ = self.refresh(pi);
            }
        }
        self.invalidate();
    }

    /// Selected rows of pane `pi` as (name, is directory), top to bottom.
    fn selected_names(&self, pi: usize) -> Vec<(String, bool)> {
        let p = &self.panes[pi];
        let arena = &p.list.arena;
        let mut rows: Vec<u32> = p.list.sel.clone();
        rows.sort_unstable();
        rows.into_iter()
            .filter_map(|r| {
                let r = r as usize;
                if r >= arena.len() {
                    return None;
                }
                Some((arena.name(r).to_string(), arena.meta(r).is_dir()))
            })
            .collect()
    }

    /// Apply a batch-rename pattern to the selection of the focused pane.
    /// Returns true when the list is reloading.
    /// Refresh every pane that shows `folder`; true when any reload started.
    fn refresh_folder(&mut self, folder: &str) -> bool {
        let want = folder.trim_end_matches(['\\', '/']);
        let mut started = false;
        for i in 0..self.panes.len() {
            let same = self.panes[i].list.folder.as_deref().map_or(false, |f| f.trim_end_matches(['\\', '/']).eq_ignore_ascii_case(want));
            if same {
                started |= self.refresh(i);
            }
        }
        started
    }

    fn batch_rename(&mut self, pattern: &str) -> bool {
        if self.block_in_archive(self.focused, "Batch rename") {
            return false;
        }
        let pi = self.focused;
        let Some(folder) = self.panes[pi].list.folder.clone() else { return false };
        let items = self.selected_names(pi);
        if items.is_empty() {
            self.show_error("Select the items to rename first.".into());
            return false;
        }
        let plan = match tools::rename_plan(&items, pattern) {
            Ok(p) => p,
            Err(e) => {
                self.show_error(format!("Batch rename: {e}"));
                return false;
            }
        };
        match tools::apply_rename_plan(Path::new(&folder), &plan) {
            Ok(n) => {
                self.notice = Some(format!("Renamed {n} item{}.", if n == 1 { "" } else { "s" }));
                self.update_metrics();
                let reload = self.refresh_folder(&folder);
                let _ = pi;
                self.invalidate();
                reload
            }
            Err(e) => {
                self.show_error(format!("Batch rename: {e}"));
                false
            }
        }
    }

    /// Compress the selected items (or the whole folder) to a ZIP beside them.
    fn compress_cmd(&mut self, selected: bool) -> bool {
        if self.block_in_archive(self.focused, "Compress") || self.op_running {
            return false;
        }
        let pi = self.focused;
        let Some(folder) = self.panes[pi].list.folder.clone() else { return false };
        let names: Vec<String> = if selected {
            self.selected_names(pi).into_iter().map(|(n, _)| n).collect()
        } else {
            let a = &self.panes[pi].list.arena;
            let folder_path = Path::new(&folder);
            a.order()
                .iter()
                .map(|&r| a.name(r as usize).to_string())
                .filter(|n| !tools::is_folder_archive(folder_path, n))
                .collect()
        };
        if names.is_empty() {
            self.show_error("Select at least one item to compress.".into());
            return false;
        }
        let zip_name = tools::zip_name_for(Path::new(&folder), &names);
        let dest = Path::new(&folder).join(&zip_name);
        self.compress_notice = Some(zip_name.clone());
        self.notice = Some(format!("Compressing to {zip_name}..."));
        self.update_metrics();
        let ctl = self.new_ctl();
        let ok = self.start_op(OpJob::Compress { folder, sources: names, dest: dest.to_string_lossy().to_string(), ctl });
        if !ok {
            self.compress_notice = None;
        }
        ok
    }

    /// Open the Batch rename panel for the selection of the focused pane.
    fn open_rename_panel(&mut self, _wait: &mut bool) {
        if self.modal_panel_open() {
            return;
        }
        let pi = self.focused;
        let Some(folder) = self.panes[pi].list.folder.clone() else { return };
        let items = self.selected_names(pi);
        let mut panel = ui3::Panel::rename(&folder, &items);
        if items.is_empty() {
            panel.message = "Select the items to rename first.".into();
        }
        self.ui3.panel = Some(panel);
        self.invalidate();
    }

    /// Share the selected files through the Windows Share sheet.
    fn start_share(&mut self) {
        let paths: Vec<String> = self.selected_paths(self.focused).into_iter().filter(|p| !p.is_empty() && Path::new(p).is_file()).collect();
        if paths.is_empty() {
            self.show_error("Select at least one file to share.".into());
            return;
        }
        if !self.interactive {
            self.notice = Some(format!("Share is ready for {} file(s).", paths.len()));
            self.update_metrics();
            self.invalidate();
            return;
        }
        let tx = self.share_tx.clone();
        let bits = self.hwnd.0 as isize;
        let _ = std::thread::Builder::new().name("share".into()).spawn(move || {
            let r = share::prepare(&paths);
            let _ = tx.send(r);
            post_msg(bits, WM_APP_SHARE, 0, 0);
        });
    }

    fn on_share_msg(&mut self) {
        let res = match self.share_rx.try_recv() {
            Ok(r) => r,
            Err(_) => return,
        };
        match res {
            Ok(prep) => {
                let title = self.panes[self.focused]
                    .list
                    .folder
                    .as_deref()
                    .and_then(|f| Path::new(f).file_name())
                    .and_then(|n| n.to_str())
                    .unwrap_or("CoreDir")
                    .to_string();
                match share::show(self.hwnd, &prep, &format!("Shared from {title}")) {
                    Ok(()) => self.notice = Some(format!("Sharing {} file{}.", prep.count, if prep.count == 1 { "" } else { "s" })),
                    Err(e) => self.notice = Some(e),
                }
            }
            Err(e) => self.notice = Some(format!("The share sheet could not open. {e}")),
        }
        self.update_metrics();
        self.invalidate();
    }

    /// Ask Windows for nearby network shares on a worker thread (discovery
    /// can block for many seconds on a network with dead hosts).
    fn scan_network_shares(&mut self) {
        if self.net_scanning {
            self.notice = Some("Still looking for network shares...".into());
            self.update_metrics();
            self.invalidate();
            return;
        }
        self.net_scanning = true;
        self.notice = Some("Looking for network shares...".into());
        self.update_metrics();
        self.invalidate();
        let tx = self.net_tx.clone();
        let bits = self.hwnd.0 as isize;
        let spawned = std::thread::Builder::new().name("net-scan".into()).spawn(move || {
            let shares = coredir_ui::sys::discover_network();
            let _ = tx.send(shares);
            post_msg(bits, WM_APP_NETWORK, 0, 0);
        });
        if spawned.is_err() {
            self.net_scanning = false;
            self.notice = Some("The network scan could not start.".into());
        }
    }

    fn on_network_done(&mut self) {
        let mut last = None;
        while let Ok(v) = self.net_rx.try_recv() {
            last = Some(v);
        }
        let Some(shares) = last else { return };
        self.net_scanning = false;
        let n = shares.len();
        self.sidebar.network = shares;
        self.notice = Some(if n == 0 {
            "No network shares found. Type \\\\server\\share in the address bar to open one.".into()
        } else {
            format!("Found {n} network share{}.", if n == 1 { "" } else { "s" })
        });
        self.update_metrics();
        self.invalidate();
    }

    /// Connect a shared folder for the current user: `drive` is a letter like
    /// `Z:`, `remote` is `\\server\share`; the user name and password are
    /// optional and never leave this call.
    fn connect_network_share(drive: &str, remote: &str, user: &str, pass: &str) -> Result<(String, String), String> {
        use windows::Win32::NetworkManagement::WNet::{WNetAddConnection2W, NETRESOURCEW, RESOURCETYPE_DISK};
        let local = normalize_drive(drive).ok_or_else(|| "Enter a drive letter, for example Z:.".to_string())?;
        if Path::new(&format!("{local}\\")).exists() {
            return Err(format!("Drive {local} is already in use."));
        }
        let r = remote.trim();
        if !r.starts_with("\\\\") {
            return Err("Enter a share path like \\\\server\\share.".into());
        }
        let parts: Vec<&str> = r[2..].split('\\').filter(|s| !s.is_empty()).collect();
        if parts.len() < 2 {
            return Err("Enter a share path like \\\\server\\share.".into());
        }
        let remote_norm = format!("\\\\{}\\{}", parts[0], parts[1..].join("\\"));
        let local_w = window::wide(&local);
        let remote_w = window::wide(&remote_norm);
        let user_w = if user.trim().is_empty() { Vec::new() } else { window::wide(user.trim()) };
        let pass_w = if pass.is_empty() { Vec::new() } else { window::wide(pass) };
        let mut nr = NETRESOURCEW::default();
        nr.dwType = RESOURCETYPE_DISK;
        nr.lpLocalName = windows::core::PWSTR(local_w.as_ptr() as *mut u16);
        nr.lpRemoteName = windows::core::PWSTR(remote_w.as_ptr() as *mut u16);
        let user_p = if user_w.is_empty() { PCWSTR::null() } else { PCWSTR(user_w.as_ptr()) };
        let pass_p = if pass_w.is_empty() { PCWSTR::null() } else { PCWSTR(pass_w.as_ptr()) };
        // 0x1 = CONNECT_UPDATE_PROFILE: remember the mapping for the next sign-in.
        let flags = windows::Win32::NetworkManagement::WNet::NET_CONNECT_FLAGS(0x0000_0001);
        let rc = unsafe { WNetAddConnection2W(&nr, pass_p, user_p, flags) };
        if rc.0 != 0 {
            return Err(net_error(rc.0));
        }
        Ok((local, remote_norm))
    }

    /// Remove a mapped network drive (`Z:` or `Z`).
    fn disconnect_network_share(drive: &str) -> Result<String, String> {
        use windows::Win32::Foundation::BOOL;
        use windows::Win32::NetworkManagement::WNet::{WNetCancelConnection2W, NET_CONNECT_FLAGS};
        let local = normalize_drive(drive).ok_or_else(|| "Enter the drive letter to disconnect, for example Z:.".to_string())?;
        let local_w = window::wide(&local);
        // 0x1 = CONNECT_UPDATE_PROFILE: also removes a remembered mapping.
        let rc = unsafe { WNetCancelConnection2W(PCWSTR(local_w.as_ptr()), NET_CONNECT_FLAGS(0x0000_0001), BOOL(1)) };
        if rc.0 != 0 {
            return Err(net_error(rc.0));
        }
        Ok(local)
    }

    /// "Open with" dialog for the focused item.
    fn open_with(&mut self) {
        let target = self.menu_target();
        if target.is_empty() {
            return;
        }
        unsafe {
            let verb = window::wide("openas");
            let file = window::wide(&target);
            let mut info = SHELLEXECUTEINFOW::default();
            info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
            info.fMask = SEE_MASK_INVOKEIDLIST;
            info.hwnd = self.hwnd;
            info.lpVerb = PCWSTR(verb.as_ptr());
            info.lpFile = PCWSTR(file.as_ptr());
            info.nShow = SW_SHOWNORMAL.0;
            if ShellExecuteExW(&mut info).is_err() {
                self.notice = Some("The Open with dialog could not open.".into());
                self.update_metrics();
            }
        }
        self.invalidate();
    }

    fn pins_path(&self) -> PathBuf {
        self.local_dir.join("pins.txt")
    }

    fn load_user_pins(&mut self) {
        let mut pins: Vec<SidebarPin> = Vec::new();
        if let Ok(text) = std::fs::read_to_string(self.pins_path()) {
            for line in text.lines() {
                if line.trim().is_empty() {
                    continue;
                }
                let (label, path) = match line.split_once('\t') {
                    Some((l, p)) => (l.to_string(), p.to_string()),
                    None => {
                        let p = line.to_string();
                        let l = Path::new(&p).file_name().and_then(|n| n.to_str()).unwrap_or(&p).to_string();
                        (l, p)
                    }
                };
                if !path.is_empty() && !pins.iter().any(|p| p.path.eq_ignore_ascii_case(&path)) {
                    pins.push(SidebarPin { label, path });
                }
            }
        }
        self.sidebar.user_pins = pins;
    }

    fn save_user_pins(&mut self) {
        let _ = std::fs::create_dir_all(&self.local_dir);
        let mut text = String::new();
        for p in &self.sidebar.user_pins {
            text.push_str(&p.label.replace(['\t', '\n', '\r'], " "));
            text.push('\t');
            text.push_str(&p.path.replace(['\n', '\r'], " "));
            text.push('\n');
        }
        let path = self.pins_path();
        let tmp = path.with_extension("txt.tmp");
        if std::fs::write(&tmp, text).is_ok() && std::fs::rename(&tmp, &path).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }

    /// Pin or unpin the focused folder in Quick Access (menu id 20).
    fn pin_current(&mut self, want: Option<bool>) {
        let Some(folder) = self.panes[self.focused].list.folder.clone() else { return };
        let pinned = self.sidebar.is_user_pinned(&folder);
        let add = want.unwrap_or(!pinned);
        if add {
            if pinned {
                self.notice = Some("This folder is already pinned.".into());
            } else {
                let label = Path::new(&folder).file_name().and_then(|n| n.to_str()).filter(|s| !s.is_empty()).unwrap_or(&folder).to_string();
                self.sidebar.user_pins.push(SidebarPin { label: label.clone(), path: folder.clone() });
                self.save_user_pins();
                self.notice = Some(format!("Pinned {label} to Quick Access."));
            }
        } else if pinned {
            self.sidebar.user_pins.retain(|p| !p.path.eq_ignore_ascii_case(&folder));
            self.save_user_pins();
            self.notice = Some("Removed the pin from Quick Access.".into());
        } else {
            self.notice = Some("This folder is not a Quick Access pin that CoreDir added. Default pins stay.".into());
        }
        self.update_metrics();
        self.invalidate();
    }

    /// Drag and drop in (helper DROP): copy dropped paths into `dest`.
    fn drop_copy_to(&mut self, dest: &str, sources: &[String]) -> bool {
        self.drop_to(dest, sources, false)
    }

    /// Drop paths into `dest`. A taken name opens the conflict dialog; the
    /// caller decides copy (`cut = false`) or move (`cut = true`).
    fn drop_to(&mut self, dest: &str, sources: &[String], cut: bool) -> bool {
        if self.op_running || sources.is_empty() || self.pending_conflict.is_some() {
            return false;
        }
        if !Path::new(dest).is_dir() {
            self.show_error(format!("Drop target folder not found: {dest}"));
            return false;
        }
        if dest.starts_with("::") || dest.to_ascii_lowercase().starts_with("shell:") {
            self.show_error("Items cannot be copied into this shell folder.".into());
            return false;
        }
        let sources: Vec<String> = sources.iter().filter(|s| !same_parent(s, dest)).cloned().collect();
        if sources.is_empty() {
            self.notice = Some("The dropped items are already in this folder.".into());
            self.update_metrics();
            self.invalidate();
            return false;
        }
        self.begin_transfer(sources, dest.to_string(), cut, true)
    }

    /// WM_DROPFILES: dropped paths go to the folder row under the pointer,
    /// else to the pane under the pointer, else to the focused folder.
    fn on_drop_files(&mut self, hdrop: HDROP) {
        unsafe {
            let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, None);
            let mut sources = Vec::new();
            for i in 0..count {
                let len = DragQueryFileW(hdrop, i, None) as usize;
                if len == 0 {
                    continue;
                }
                let mut buf = vec![0u16; len + 1];
                let got = DragQueryFileW(hdrop, i, Some(&mut buf)) as usize;
                sources.push(String::from_utf16_lossy(&buf[..got.min(len)]));
            }
            if sources.is_empty() {
                return;
            }
            let mut pt = windows::Win32::Foundation::POINT::default();
            let _ = DragQueryPoint(hdrop, &mut pt);
            let scale = 96.0 / self.dpi;
            let (x, y) = (pt.x as f32 * scale, pt.y as f32 * scale);
            let mut dest: Option<String> = None;
            if self.sidebar.visible && self.sidebar_rect.contains(x, y) {
                if let Some(kind) = layout::sidebar_hit(&self.sidebar_rows, x, y) {
                    dest = match kind {
                        SidebarRowKind::Pin(i) => self.sidebar.all_pins().get(i).map(|p| p.path.clone()),
                        SidebarRowKind::Cloud(i) => self.sidebar.cloud.get(i).map(|p| p.path.clone()),
                        SidebarRowKind::NetworkShare(i) => self.sidebar.network.get(i).map(|p| p.path.clone()),
                        SidebarRowKind::Drive(i) => self.sidebar.drives.get(i).map(|d| d.path.clone()),
                        _ => None,
                    };
                }
            }
            if dest.is_none() {
                if let Some(pi) = self.panes.iter().position(|p| p.rect.contains(x, y)) {
                    let l = self.panes[pi].layout;
                    if y >= l.body_top && y < l.body_bottom {
                        if let Some(pos) = self.item_pos_at(pi, x, y) {
                            if let Some(&row) = self.panes[pi].list.arena.order().get(pos) {
                                if self.panes[pi].list.arena.meta(row as usize).is_dir() && self.panes[pi].search.results.is_none() {
                                    let name = self.panes[pi].list.arena.name(row as usize).to_string();
                                    dest = self.panes[pi].list.folder.as_ref().map(|f| Path::new(f).join(&name).to_string_lossy().to_string());
                                }
                            }
                        }
                    }
                    if dest.is_none() {
                        dest = self.panes[pi].list.folder.clone();
                    }
                }
            }
            let dest = dest.unwrap_or_else(|| self.panes[self.focused].list.folder.clone().unwrap_or_default());
            if dest.is_empty() {
                self.notice = Some("Open a folder to drop items into.".into());
                self.update_metrics();
                self.invalidate();
                return;
            }
            let ctrl = key_down(VK_CONTROL.0 as i32);
            let shift = key_down(VK_SHIFT.0 as i32);
            // Explorer rules: Shift = move, Ctrl = copy, else move on the same
            // volume and copy across volumes.
            let cut = if shift {
                true
            } else if ctrl {
                false
            } else {
                sources.first().map_or(false, |s| same_volume(s, &dest))
            };
            self.drop_to(&dest, &sources, cut);
        }
    }

    /// Open the Windows system Properties dialog for `target`.
    fn open_windows_properties(&mut self, target: &str) {
        if target.is_empty() {
            return;
        }
        unsafe {
            let verb = window::wide("properties");
            let file = window::wide(target);
            let mut info = SHELLEXECUTEINFOW::default();
            info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
            info.fMask = SEE_MASK_INVOKEIDLIST;
            info.hwnd = self.hwnd;
            info.lpVerb = PCWSTR(verb.as_ptr());
            info.lpFile = PCWSTR(file.as_ptr());
            info.nShow = SW_SHOWNORMAL.0;
            let _ = ShellExecuteExW(&mut info);
        }
    }

    // ---- File operations --------------------------------------------------

    fn start_op(&mut self, job: OpJob) -> bool {
        if self.op_running || self.pending_conflict.is_some() {
            return false;
        }
        self.op_running = true;
        self.op_paused = false;
        self.op_ok = true;
        self.op_error = None;
        self.op_ms = 0.0;
        self.op_files = 0;
        self.op_files_done = 0;
        self.op_bytes = 0;
        self.op_bytes_done = 0;
        self.op_failed = 0;
        self.op_skipped = 0;
        self.op_canceled = false;
        if let Ok(mut slot) = self.ops_progress.lock() {
            *slot = OpProgress::default();
        }
        let many = |n: usize| if n == 1 { String::new() } else { "s".to_string() };
        let title = match &job {
            OpJob::Copy { sources, .. } => format!("Copying {} item{}", sources.len(), many(sources.len())),
            OpJob::Move { sources, .. } => format!("Moving {} item{}", sources.len(), many(sources.len())),
            OpJob::Recycle { paths, .. } => format!("Deleting {} item{} to the Recycle Bin", paths.len(), many(paths.len())),
            OpJob::Undo { .. } => "Undoing the last file action".to_string(),
            OpJob::Redo { .. } => "Redoing the file action".to_string(),
            OpJob::Compress { .. } => "Compressing to a ZIP file".to_string(),
        };
        {
            let mut panel = Panel::new(PanelKind::Progress);
            panel.progress_title = title;
            self.ui3.panel = Some(panel);
        }
        unsafe {
            let _ = KillTimer(self.hwnd, OP_TIMER_ID);
            SetTimer(self.hwnd, OP_TIMER_ID, OP_TIMER_MS, None);
        }
        let _ = self.ops_tx.send(job);
        true
    }

    /// Refresh the progress dialog from the operations worker slot.
    fn on_op_timer(&mut self) {
        if !self.op_running {
            unsafe {
                let _ = KillTimer(self.hwnd, OP_TIMER_ID);
            }
            return;
        }
        let p = self.ops_progress.lock().map(|g| g.clone()).unwrap_or_default();
        self.op_files_done = p.files_done;
        self.op_files = p.files_total.max(self.op_files);
        self.op_bytes_done = p.bytes_done;
        self.op_bytes = p.bytes_total.max(self.op_bytes);
        if let Some(panel) = self.ui3.panel.as_mut() {
            if panel.kind == PanelKind::Progress {
                panel.progress_current = p.current;
                panel.progress_files_done = p.files_done;
                panel.progress_files_total = p.files_total;
                panel.progress_bytes_done = p.bytes_done;
                panel.progress_bytes_total = p.bytes_total;
            }
        }
        self.invalidate();
    }

    fn new_ctl(&mut self) -> Arc<OpControl> {
        let ctl = Arc::new(OpControl::new());
        self.ops_ctl = Some(ctl.clone());
        ctl
    }

    fn on_ops_msg(&mut self) {
        let mut any = false;
        let mut compressed = false;
        loop {
            match self.ops_rx.try_recv() {
                Ok(done) => {
                    let o = done.outcome;
                    self.op_running = false;
                    self.op_paused = false;
                    self.ops_ctl = None;
                    unsafe {
                        let _ = KillTimer(self.hwnd, OP_TIMER_ID);
                    }
                    if self.ui3.panel_kind() == Some(PanelKind::Progress) {
                        self.ui3.close_panel();
                    }
                    // Undo/redo with an empty history is a quiet no-op, not an error.
                    let nothing = matches!(o.error.as_deref(), Some("Nothing to undo") | Some("Nothing to redo"));
                    self.op_ok = o.ok || nothing;
                    self.op_error = if nothing { None } else { o.error.clone() };
                    self.op_ms = o.ms;
                    self.op_files = o.files;
                    self.op_files_done = o.files_done;
                    self.op_bytes = o.bytes;
                    self.op_bytes_done = o.bytes_done;
                    self.op_failed = o.failed;
                    self.op_skipped = o.skipped;
                    self.op_canceled = o.canceled;
                    if !o.ok {
                        if let Some(e) = &o.error {
                            self.notice = Some(format!("The file action did not finish. {e}"));
                        }
                        self.compress_notice = None;
                    } else if let Some(name) = self.compress_notice.take() {
                        compressed = true;
                        self.notice = Some(format!("Created {name} ({} file{}).", self.op_files, if self.op_files == 1 { "" } else { "s" }));
                    }
                    any = true;
                }
                Err(_) => break,
            }
        }
        if any {
            self.recompute_journal();
            self.update_metrics();
            if self.interactive || compressed {
                for pi in 0..self.panes.len() {
                    if self.panes[pi].list.load == LoadState::Ready {
                        let _ = self.refresh(pi);
                    }
                }
            }
            self.invalidate();
        }
    }

    fn copy_sel(&mut self, cut: bool) {
        if self.block_in_archive(self.focused, if cut { "Cut" } else { "Copy" }) {
            return;
        }
        let paths = self.selected_paths(self.focused);
        if paths.is_empty() {
            return;
        }
        self.clipboard = paths;
        self.clipboard_cut = cut;
        self.invalidate();
    }

    fn paste(&mut self) -> bool {
        if self.block_in_archive(self.focused, "Paste") {
            return false;
        }
        let Some(dest) = self.panes[self.focused].list.folder.clone() else { return false };
        if self.clipboard.is_empty() || self.op_running || self.pending_conflict.is_some() {
            return false;
        }
        let cut = self.clipboard_cut;
        let mut sources = self.clipboard.clone();
        if cut {
            // Cutting and pasting into the same folder changes nothing.
            sources.retain(|s| !same_parent(s, &dest));
            if sources.is_empty() {
                self.clipboard.clear();
                self.clipboard_cut = false;
                self.notice = Some("The cut items are already in this folder.".into());
                self.update_metrics();
                self.invalidate();
                return false;
            }
        }
        self.begin_transfer(sources, dest, cut, true)
    }

    /// Existing destination names for these sources (case-insensitive names).
    fn conflict_names(dest: &str, sources: &[String]) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for s in sources {
            let Some(name) = Path::new(s).file_name().and_then(|n| n.to_str()) else { continue };
            if Path::new(dest).join(name).exists() && !out.iter().any(|x| x.eq_ignore_ascii_case(name)) {
                out.push(name.to_string());
            }
        }
        out
    }

    /// Start a copy/move with the given conflict policy.
    fn start_transfer(&mut self, sources: Vec<String>, dest: String, cut: bool, journaled: bool, policy: ConflictPolicy) -> bool {
        let ctl = self.new_ctl();
        let opts = OpOptions { verify: self.settings.verify_copy, conflict: policy };
        let job = if cut {
            OpJob::Move { sources, dest, opts, journaled, ctl }
        } else {
            OpJob::Copy { sources, dest, opts, journaled, ctl }
        };
        let started = self.start_op(job);
        if started && cut {
            self.clipboard.clear();
            self.clipboard_cut = false;
        }
        started
    }

    /// Show the conflict dialog, or start the transfer when nothing collides.
    fn begin_transfer(&mut self, sources: Vec<String>, dest: String, cut: bool, journaled: bool) -> bool {
        if self.op_running || sources.is_empty() {
            return false;
        }
        let conflicts = Self::conflict_names(&dest, &sources);
        if !conflicts.is_empty() {
            self.pending_conflict = Some(PendingConflict { sources, dest: dest.clone(), cut, journaled });
            let mut panel = Panel::new(PanelKind::Conflict);
            panel.conflict_names = conflicts;
            panel.conflict_dest = dest;
            panel.conflict_cut = cut;
            self.ui3.panel = Some(panel);
            self.invalidate();
            return false;
        }
        self.start_transfer(sources, dest, cut, journaled, ConflictPolicy::Rename)
    }

    /// Apply the conflict dialog choice (`None` = cancel). Returns true when an
    /// operation started.
    fn resolve_conflict(&mut self, policy: Option<ConflictPolicy>) -> bool {
        let Some(pc) = self.pending_conflict.take() else { return false };
        if self.ui3.panel_kind() == Some(PanelKind::Conflict) {
            self.ui3.close_panel();
        }
        match policy {
            None => {
                self.notice = Some("The file action was canceled.".into());
                self.update_metrics();
                self.invalidate();
                false
            }
            Some(pol) => {
                let ok = self.start_transfer(pc.sources, pc.dest, pc.cut, pc.journaled, pol);
                self.invalidate();
                ok
            }
        }
    }

    fn delete_sel(&mut self) -> bool {
        if self.block_in_archive(self.focused, "Delete") {
            return false;
        }
        let paths = self.selected_paths(self.focused);
        if paths.is_empty() || self.op_running {
            return false;
        }
        let ctl = self.new_ctl();
        self.start_op(OpJob::Recycle { paths, ctl })
    }

    fn undo_op(&mut self) -> bool {
        if self.op_running {
            return false;
        }
        let ctl = self.new_ctl();
        self.start_op(OpJob::Undo { ctl })
    }

    fn redo_op(&mut self) -> bool {
        if self.op_running {
            return false;
        }
        let ctl = self.new_ctl();
        self.start_op(OpJob::Redo { ctl })
    }
}

impl App {
    // ---- Phase 2B: search box, suggestions, results, history and pins ----

    /// Keys while the search box has focus. Returns false for keys the box
    /// does not use (so F5 and the other window shortcuts still work).
    fn search_key(&mut self, pi: usize, vk: u32, ctrl: bool, shift: bool) -> bool {
        let n = self.panes[pi].search.suggestions.len();
        match vk {
            v if v == VK_ESCAPE.0 as u32 => {
                self.close_search(pi, true);
                true
            }
            v if v == VK_RETURN.0 as u32 => {
                if !ctrl && !shift && n > 0 && self.panes[pi].search.sel.is_some() {
                    self.accept_search_suggestion(pi);
                } else {
                    self.activate_hit(pi, ctrl && !shift, shift && !ctrl);
                }
                true
            }
            v if v == VK_DOWN.0 as u32 => {
                if n > 0 {
                    let cur = self.panes[pi].search.sel;
                    let next = match cur {
                        None => 0,
                        Some(i) => (i + 1).min(n - 1),
                    };
                    self.panes[pi].search.sel = Some(next);
                    self.invalidate();
                } else {
                    self.list_nav(pi, Nav::Down, shift);
                }
                true
            }
            v if v == VK_UP.0 as u32 => {
                if n > 0 {
                    let cur = self.panes[pi].search.sel;
                    let next = match cur {
                        None => n - 1,
                        Some(i) => i.saturating_sub(1),
                    };
                    self.panes[pi].search.sel = Some(next);
                    self.invalidate();
                } else {
                    self.list_nav(pi, Nav::Up, shift);
                }
                true
            }
            v if v == VK_TAB.0 as u32 => {
                if n > 0 {
                    if self.panes[pi].search.sel.is_none() {
                        self.panes[pi].search.sel = Some(0);
                    }
                    self.accept_search_suggestion(pi);
                }
                true
            }
            v if v == VK_BACK.0 as u32 => {
                self.panes[pi].search.edit.backspace();
                self.refresh_search_suggestions(pi);
                self.refresh_view_geometry();
                self.arm_search_debounce(pi);
                self.invalidate();
                true
            }
            v if v == VK_DELETE.0 as u32 => {
                self.panes[pi].search.edit.delete();
                self.refresh_search_suggestions(pi);
                self.refresh_view_geometry();
                self.arm_search_debounce(pi);
                self.invalidate();
                true
            }
            v if v == VK_LEFT.0 as u32 => {
                self.panes[pi].search.edit.left();
                self.refresh_view_geometry();
                self.invalidate();
                true
            }
            v if v == VK_RIGHT.0 as u32 => {
                self.panes[pi].search.edit.right();
                self.refresh_view_geometry();
                self.invalidate();
                true
            }
            v if v == VK_HOME.0 as u32 => {
                self.panes[pi].search.edit.home();
                self.refresh_view_geometry();
                self.invalidate();
                true
            }
            v if v == VK_END.0 as u32 => {
                self.panes[pi].search.edit.end();
                self.refresh_view_geometry();
                self.invalidate();
                true
            }
            v if v == VK_A.0 as u32 && ctrl => {
                self.panes[pi].search.edit.select_all = true;
                self.refresh_view_geometry();
                self.invalidate();
                true
            }
            v if v == VK_P_KEY && ctrl => {
                self.toggle_search_pin();
                true
            }
            v if v == VK_C_KEY && ctrl && shift => {
                self.copy_hit_path(pi);
                true
            }
            v if v == VK_E_KEY && ctrl && shift => {
                self.reveal_hit(pi);
                true
            }
            _ => false,
        }
    }

    /// Ctrl+F / F3 / Quick Find: focus the search box of pane `pi` and show
    /// the history/pin suggestions.
    fn focus_search(&mut self, pi: usize) {
        let text = {
            let p = &mut self.panes[pi];
            p.address = None;
            p.rename = None;
            p.row_rename = None;
            p.search.focused = true;
            p.search.sel = None;
            p.search.edit.text().to_string()
        };
        let sugg = self.search_store.suggestions(&text);
        self.panes[pi].search.suggestions = sugg;
        self.refresh_view_geometry();
        self.invalidate();
    }

    fn blur_search(&mut self, pi: usize) {
        let p = &mut self.panes[pi];
        p.search.focused = false;
        p.search.suggestions.clear();
        p.search.sel = None;
    }

    /// Restart the 30 ms address-bar completion timer after a key (D-097).
    fn arm_address_complete(&mut self, pi: usize) {
        if self.panes[pi].address.is_none() {
            self.address_debounce = None;
            return;
        }
        self.address_debounce = Some(pi);
        unsafe {
            let _ = KillTimer(self.hwnd, ADDRESS_TIMER_ID);
            let _ = SetTimer(self.hwnd, ADDRESS_TIMER_ID, search::SEARCH_DEBOUNCE_MS, None);
        }
    }

    /// 30 ms after the last address-bar key: ask the index worker for folder
    /// matches for the typed text.
    fn on_address_timer(&mut self) {
        let Some(pi) = self.address_debounce.take() else { return };
        let Some(a) = self.panes.get(pi).and_then(|p| p.address.as_ref()) else { return };
        let text = a.edit.text().trim().to_string();
        if text.is_empty() {
            return;
        }
        self.complete_gen += 1;
        let gen = self.complete_gen;
        self.address_gen = gen;
        self.complete_pane = pi;
        let _ = self.search_tx.send(SearchJob::Complete {
            gen,
            text,
            limit: search::ADDRESS_SUGGESTIONS,
        });
    }

    /// `WM_APP_INDEX`: apply address-bar folder matches and index health
    /// reports. Returns true when a pending helper command was answered (the
    /// caller then paints and sends the reply).
    fn on_index_msg(&mut self) -> bool {
        let mut changed = false;
        let mut replied = false;
        loop {
            let ev = match self.index_rx.try_recv() {
                Ok(e) => e,
                Err(_) => break,
            };
            match ev {
                WorkerEvent::Complete(done) => {
                    // Only the newest request may change suggestions or answer
                    // an ADDRTYPE command; an older in-flight reply is dropped.
                    if done.gen == self.address_gen {
                        let pi = self.complete_pane;
                        let recent = &self.recent;
                        if done.error.is_none() {
                            if let Some(a) = self.panes.get_mut(pi).and_then(|p| p.address.as_mut()) {
                                if a.set_index_suggestions(&done.text, done.suggestions.clone(), recent) {
                                    self.complete_query_ms = done.query_ms;
                                    changed = true;
                                }
                            }
                        }
                        if matches!(self.pending, Some(Pending::Complete { .. })) {
                            replied = true;
                        }
                    }
                }
                WorkerEvent::Index { mut report, request } => {
                    let startup_ms = if report.startup_ms > 0.0 {
                        report.startup_ms
                    } else {
                        self.index_report.startup_ms
                    };
                    report.startup_ms = startup_ms;
                    self.index_report = report;
                    self.index_rebuilding = false;
                    changed = true;
                    if request && matches!(self.pending, Some(Pending::Index { .. })) {
                        replied = true;
                    }
                }
            }
        }
        if changed {
            self.invalidate();
        }
        replied
    }

    fn refresh_search_suggestions(&mut self, pi: usize) {
        let text = self.panes[pi].search.edit.text().to_string();
        let sugg = self.search_store.suggestions(&text);
        let p = &mut self.panes[pi];
        p.search.suggestions = sugg;
        p.search.sel = None;
    }

    /// Restart the 30 ms debounce timer after a key in the search box.
    /// Typing does not record history: `record_pending` stays false unless a
    /// caller (helper `TYPE`) sets it after this call.
    fn arm_search_debounce(&mut self, pi: usize) {
        self.panes[pi].search.debounce = true;
        self.panes[pi].search.record_pending = false;
        unsafe {
            let _ = KillTimer(self.hwnd, SEARCH_TIMER_ID);
            let _ = SetTimer(self.hwnd, SEARCH_TIMER_ID, search::SEARCH_DEBOUNCE_MS, None);
        }
    }

    fn on_search_timer(&mut self) {
        if let Some(pi) = self.panes.iter().position(|p| p.search.debounce) {
            let record = self.panes[pi].search.record_pending;
            self.panes[pi].search.record_pending = false;
            self.run_search(pi, record);
            // Content search off: finish a waiting TYPE/Search request now.
            if content_query(&self.panes[pi].search.searched_text).is_some() && !self.ui3.content_enabled {
                self.finish_pending(|app| app.paint_now());
            }
        }
    }

    /// Send the search box text of pane `pi` to the search worker. An empty
    /// text ends the search and reloads the folder. `record` puts the query in
    /// the local history when its results arrive.
    fn run_search(&mut self, pi: usize, record: bool) {
        self.panes[pi].search.debounce = false;
        let text = self.panes[pi].search.edit.text().trim().to_string();
        {
            let p = &mut self.panes[pi];
            p.search.suggestions.clear();
            p.search.sel = None;
            p.search.error = None;
            p.search.record = record;
        }
        unsafe {
            let _ = KillTimer(self.hwnd, SEARCH_TIMER_ID);
        }
        if text.is_empty() {
            if self.panes[pi].search.results.is_some() {
                self.close_search(pi, true);
            } else {
                self.invalidate();
            }
            return;
        }
        self.search_gen += 1;
        let gen = self.search_gen;
        self.panes[pi].search.gen = gen;
        self.panes[pi].search.searched_text = text.clone();
        let root_hint = self.panes[pi].list.folder.clone();
        if let Some(query) = content_query(&text) {
            if !self.ui3.content_enabled {
                self.notice = Some("Content search is off. Press F11 and turn it on in Content settings.".into());
                self.update_metrics();
                self.invalidate();
                return;
            }
            let _ = self.search_tx.send(SearchJob::ContentQuery { gen, text, query });
        } else {
            let _ = self.search_tx.send(SearchJob::Query {
                gen,
                text,
                limit: search::SEARCH_LIMIT,
                root_hint,
            });
        }
        self.invalidate();
    }

    /// `WM_APP_SEARCH`: apply finished search results whose generation still
    /// matches the pane, record the query in the local history, and put the
    /// hits in the pane list (same virtual list and row arena as a folder).
    fn on_search_msg(&mut self) -> bool {
        let mut applied = false;
        loop {
            let done = match self.search_rx.try_recv() {
                Ok(d) => d,
                Err(_) => break,
            };
            let Some(pi) = self.panes.iter().position(|p| p.search.gen == done.gen) else {
                continue;
            };
            applied = true;
            if self.preview.open {
                self.preview.reset();
            }
            let rows_visible = self.panes[pi].rows_visible;
            let record;
            {
                let p = &mut self.panes[pi];
                record = p.search.record;
                let mut arena = RowArena::new();
                let mut paths: Vec<String> = Vec::with_capacity(done.hits.len());
                for h in &done.hits {
                    arena.push(&h.name, h.size, h.mtime, h.attrs);
                    paths.push(h.path.clone());
                }
                let err = done.error.clone();
                p.list.adopt_open(arena, err.clone(), rows_visible);
                p.search.error = err;
                p.search.query_ms = done.query_ms;
                p.search.hits = done.hits.len();
                p.search.results = Some(SearchResults { paths });
                if p.list.arena.len() > 0 {
                    let first = p.list.arena.row_at(0);
                    p.list.sel = vec![first];
                    p.list.focus = Some(first);
                    p.list.anchor = Some(first);
                }
            }
            if done.error.is_none() && record && self.search_store.record(&done.text) {
                self.search_store.save(&self.local_dir);
            }
            self.update_scrollbar();
        }
        if applied {
            self.invalidate();
        }
        applied
    }

    /// End the search of pane `pi`: clear the box and suggestions; when
    /// `reload` is set and results were showing, read the folder again.
    fn close_search(&mut self, pi: usize, reload: bool) {
        unsafe {
            let _ = KillTimer(self.hwnd, SEARCH_TIMER_ID);
        }
        let (active, folder) = {
            let p = &mut self.panes[pi];
            let active = p.search.results.is_some();
            reset_pane_search(p);
            (active, p.list.folder.clone())
        };
        if reload && active {
            if let Some(f) = folder {
                self.start_open(pi, &f, None, None);
                return;
            }
        }
        self.update_scrollbar();
        self.invalidate();
    }

    /// Accept the selected suggestion row: a pin or history entry runs its
    /// query at once; the clear row empties the local history.
    fn accept_search_suggestion(&mut self, pi: usize) {
        let Some(s) = self.panes[pi]
            .search
            .sel
            .and_then(|i| self.panes[pi].search.suggestions.get(i).cloned())
        else {
            return;
        };
        match s.kind {
            SuggestionKind::ClearHistory => {
                self.search_store.clear_history();
                self.search_store.save(&self.local_dir);
                self.refresh_search_suggestions(pi);
                self.invalidate();
            }
            SuggestionKind::Pin | SuggestionKind::History => {
                {
                    let p = &mut self.panes[pi];
                    p.search.edit = TextEdit::new(&s.query);
                    p.search.suggestions.clear();
                    p.search.sel = None;
                }
                self.run_search(pi, true);
            }
        }
    }

    /// Ctrl+P in the search box: pin or unpin its text in the local store.
    fn toggle_search_pin(&mut self) {
        let pi = self.focused;
        let q = self.panes[pi].search.edit.text().trim().to_string();
        if q.is_empty() {
            return;
        }
        self.search_store.toggle_pin(&q);
        self.search_store.save(&self.local_dir);
        self.refresh_search_suggestions(pi);
        self.invalidate();
    }

    /// Enter / Shift+Enter / Ctrl+Enter on the focused search hit: Enter
    /// opens a file with its default app (or goes to a folder hit), Shift+Enter
    /// opens the path with the shell, Ctrl+Enter opens the containing folder
    /// with the hit selected.
    fn activate_hit(&mut self, pi: usize, ctrl: bool, shift: bool) {
        let row = self.panes[pi]
            .list
            .focus
            .or_else(|| self.panes[pi].list.sel.first().copied());
        let Some(row) = row else { return };
        let path = self.row_path(pi, row);
        if path.is_empty() {
            return;
        }
        // Opening a hit accepts the query: put it in the local history.
        let accepted = self.panes[pi].search.searched_text.clone();
        if !accepted.is_empty() && self.search_store.record(&accepted) {
            self.search_store.save(&self.local_dir);
        }
        let is_dir = self.panes[pi].list.arena.meta(row as usize).is_dir();
        if shift {
            self.shell_queue.push_back(path);
            self.invalidate();
            return;
        }
        if ctrl {
            let parent = coredir_core::path::parent_folder(&path);
            let name = coredir_core::path::last_component(&path);
            if let Some(parent) = parent {
                if let Some(n) = name {
                    self.rename_after_refresh = Some(n);
                }
                let _ = self.navigate_to(pi, &parent);
            }
            return;
        }
        if is_dir {
            let _ = self.navigate_to(pi, &path);
        } else {
            self.shell_queue.push_back(path);
            self.invalidate();
        }
    }

    /// Ctrl+Shift+C: copy the full path of the focused hit to the system
    /// clipboard (and to the internal copy buffer).
    fn copy_hit_path(&mut self, pi: usize) -> bool {
        let row = self.panes[pi]
            .list
            .focus
            .or_else(|| self.panes[pi].list.sel.first().copied());
        let Some(row) = row else { return false };
        let path = self.row_path(pi, row);
        if path.is_empty() {
            return false;
        }
        let ok = shellglue::set_clipboard_text(self.hwnd, &path);
        self.clipboard = vec![path];
        self.invalidate();
        ok
    }

    /// Ctrl+Shift+E: reveal the focused hit in File Explorer (selected).
    fn reveal_hit(&mut self, pi: usize) -> bool {
        let row = self.panes[pi]
            .list
            .focus
            .or_else(|| self.panes[pi].list.sel.first().copied());
        let Some(row) = row else { return false };
        let path = self.row_path(pi, row);
        if path.is_empty() {
            return false;
        }
        self.shell_select.push_back(path);
        self.invalidate();
        true
    }

    /// SEARCH / TYPE helper reply: command to results shown and painted.
    /// Index health, disk use and rebuild state as JSON (D-097).
    fn push_index_json(&self, s: &mut String) {
        let r = &self.index_report;
        let _ = write!(
            s,
            "{{\"ready\":{},\"startup_ms\":{:.2},\"mode\":{},\"ms\":{:.2},\"rebuilding\":{},\"rebuilt\":{},\"rebuild_ok\":{},\"rebuilt_count\":{},\"disk_bytes\":{},\"disk_mb\":{:.3},\"error\":",
            r.ready,
            r.startup_ms,
            json_str(&r.mode),
            r.ms,
            self.index_rebuilding,
            r.rebuilt,
            r.rebuild_ok,
            r.rebuilt_count,
            r.disk_bytes(),
            r.disk_bytes() as f64 / (1024.0 * 1024.0)
        );
        push_json_opt(s, r.error.as_deref());
        s.push_str(",\"volumes\":[");
        for (i, v) in r.volumes.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            let _ = write!(
                s,
                "{{\"volume\":{},\"root\":{},\"path\":{},\"ok\":{},\"version\":{},\"entries\":{},\"folders\":{},\"names\":{},\"built_unix\":{},\"base_bytes\":{},\"delta_bytes\":{},\"delta_records\":{},\"needs_rebuild\":{},\"caught_up\":{},\"watcher\":{},\"rebuilt\":{},\"error\":",
                json_str(&v.volume),
                json_str(&v.root),
                json_str(&v.path),
                v.ok,
                v.version,
                v.entries,
                v.folders,
                v.names,
                v.built_unix,
                v.base_bytes,
                v.delta_bytes,
                v.delta_records,
                v.needs_rebuild,
                v.caught_up,
                v.watcher,
                v.rebuilt
            );
            push_json_opt(s, v.error.as_deref());
            s.push('}');
        }
        s.push_str("]}");
    }

    /// INDEXSTATUS / INDEXREBUILD helper reply: the cached report plus the
    /// round-trip time (D-097).
    fn index_json(&self, elapsed_ms: f64, mode: &str) -> String {
        let r = &self.index_report;
        let ok = r.error.is_none() && (!r.rebuilt || r.rebuild_ok);
        let mut s = String::with_capacity(512);
        let _ = write!(
            s,
            "{{\"event\":\"metric\",\"kind\":\"index\",\"mode\":\"{mode}\",\"ok\":{ok},\"ms\":{elapsed_ms:.2},\"rebuild_ms\":{:.2},\"rebuilt_count\":{},\"version\":{},\"index\":",
            r.ms,
            r.rebuilt_count,
            r.volumes.first().map(|v| v.version).unwrap_or(0)
        );
        self.push_index_json(&mut s);
        self.push_metric_fields(&mut s);
        s.push('}');
        s
    }

    /// ADDRTYPE helper reply: typed text, merged suggestions and the time
    /// from the command to the painted suggestion list (D-097).
    fn address_json(&self, elapsed_ms: f64, mode: &str) -> String {
        let p = &self.panes[self.focused];
        let (text, editing, sugg) = match &p.address {
            Some(a) => (a.edit.text().to_string(), true, a.suggestions.clone()),
            None => (String::new(), false, Vec::new()),
        };
        let ok = editing && !sugg.is_empty();
        let mut s = String::with_capacity(256);
        let _ = write!(
            s,
            "{{\"event\":\"metric\",\"kind\":\"address\",\"mode\":\"{mode}\",\"ok\":{ok},\"ms\":{elapsed_ms:.2},\"address_editing\":{editing},\"text\":{},\"query_ms\":{:.2},\"suggestions\":",
            json_str(&text),
            self.complete_query_ms
        );
        push_json_list(&mut s, &sugg);
        self.push_metric_fields(&mut s);
        s.push('}');
        s
    }

    fn search_json(&self, elapsed_ms: f64, mode: &str) -> String {
        let p = &self.panes[self.focused];
        let mut s = String::with_capacity(320);
        let ok = p.search.results.is_some() && p.search.error.is_none();
        let _ = write!(
            s,
            "{{\"event\":\"metric\",\"kind\":\"search\",\"mode\":\"{mode}\",\"ok\":{ok},\"ms\":{elapsed_ms:.2},\"text\":{},\"hits\":{},\"query_ms\":{:.2},\"error\":",
            json_str(&p.search.searched_text),
            p.search.hits,
            p.search.query_ms
        );
        push_json_opt(&mut s, p.search.error.as_deref());
        self.push_metric_fields(&mut s);
        s.push('}');
        s
    }

    /// Rebuild the scene for the current state (geometry must be fresh).
    fn build_scene(&mut self) {
        let backend = self.last_frame_backend;
        let dpi = self.dpi;
        let pane_in_archive: Vec<bool> = (0..self.panes.len()).map(|pi| self.archive_ref(pi).is_some()).collect();
        for (pane_idx, p) in self.panes.iter_mut().enumerate() {
            p.status_left.clear();
            p.list.status_left(&mut p.status_left);
            if self.op_running {
                p.status_left = "Working...".into();
            }
            if p.search.results.is_some() {
                p.status_left = match &p.search.error {
                    Some(e) => format!("Search error: {e}"),
                    None => format!(
                        "{} results for \"{}\" ({:.0} ms)",
                        p.list.arena.len(),
                        p.search.searched_text,
                        p.search.query_ms
                    ),
                };
            }
            // Extraction state and archive warnings belong to panes that
            // show a folder inside an archive.
            if pane_in_archive[pane_idx] {
                if self.extract.running {
                    p.status_left = "Extracting...".into();
                } else if let Some(e) = &self.extract.error {
                    p.status_left = format!("Extract error: {e}");
                } else if p.search.results.is_none() {
                    if let Some(w) = &self.archive_warning {
                        p.status_left = w.clone();
                    }
                }
            }
            p.status_right.clear();
            let total = p.list.arena.len();
            let listed = matches!(p.list.load, LoadState::Ready | LoadState::Sorting);
            if listed && total > 0 {
                let first = p.list.top + 1;
                let last = (p.list.top + p.rows_visible).min(total);
                let _ = write!(p.status_right, "{first}-{last} of {total}  |  {backend} {dpi:.0}% DPI");
            } else {
                let _ = write!(p.status_right, "{backend} {dpi:.0}% DPI");
            }
        }
        // Ask for the icons of the visible rows before the views borrow the panes.
        self.collect_icons();
        let mut all_tabs: Vec<Vec<TabView>> = Vec::with_capacity(self.panes.len());
        let mut all_crumbs: Vec<Vec<CrumbView>> = Vec::with_capacity(self.panes.len());
        let mut all_miller: Vec<Option<(Vec<MillerColView>, usize)>> = Vec::with_capacity(self.panes.len());
        for p in self.panes.iter() {
            let tabs: Vec<TabView> = p
                .tab_boxes
                .iter()
                .enumerate()
                .map(|(ti, b)| TabView {
                    rect: b.rect,
                    title_rect: b.title,
                    close_rect: b.close,
                    title: p.tab_titles.get(ti).map(|s| s.as_str()).unwrap_or(""),
                    active: ti == p.tabs.active,
                })
                .collect();
            all_tabs.push(tabs);
            let crumbs: Vec<CrumbView> = p
                .crumbs
                .iter()
                .map(|c| CrumbView { rect: c.rect, label: c.label.as_str() })
                .collect();
            all_crumbs.push(crumbs);
            if p.view == ViewMode::Columns
                && p.search.results.is_none()
                && matches!(p.list.load, LoadState::Ready | LoadState::Sorting)
                && p.list.folder.is_some()
            {
                let l = p.layout;
                let body = Rect::new(l.x0, l.body_top, l.x1, l.body_bottom);
                let n = 1 + p.miller.len();
                let rects = views::miller_cols(body, n);
                let mut cols: Vec<MillerColView> = Vec::with_capacity(n);
                cols.push(MillerColView {
                    rect: rects[0],
                    arena: Some(&p.list.arena),
                    message: None,
                    top: p.list.top,
                    sel_row: p.list.focus,
                    icons: &[],
                    key_prefix: 1,
                });
                for (ci, m) in p.miller.iter().enumerate() {
                    let ready = m.message.is_none();
                    cols.push(MillerColView {
                        rect: rects[ci + 1],
                        arena: if ready { Some(&m.arena) } else { None },
                        message: m.message.as_deref(),
                        top: m.top,
                        sel_row: m.sel_row,
                        icons: &[],
                        key_prefix: (ci + 2) as u64,
                    });
                }
                all_miller.push(Some((cols, p.miller_active)));
            } else {
                all_miller.push(None);
            }
        }
        let search_labels: Vec<Vec<String>> = self
            .panes
            .iter()
            .map(|p| p.search.suggestions.iter().map(|s| s.label.clone()).collect())
            .collect();
        let mut pane_views: Vec<PaneView> = Vec::with_capacity(self.panes.len());
        for (i, p) in self.panes.iter().enumerate() {
            let address = if let Some(a) = &p.address {
                AddressView::Edit(AddressEditView {
                    rect: address_box(&p.layout),
                    text: a.edit.text(),
                    caret_x: p.address_caret_x,
                    selected_all: a.edit.select_all,
                    suggestions: &a.suggestions,
                    suggestion_sel: a.sel,
                })
            } else if p.crumbs.is_empty() {
                AddressView::Empty
            } else {
                AddressView::Breadcrumb { crumbs: &all_crumbs[i], ellipsis: p.crumb_ellipsis }
            };
            let content = match &p.list.load {
                LoadState::None => Content::NoFolder,
                LoadState::Loading => Content::Message {
                    line1: p.list.folder.as_deref().unwrap_or(""),
                    line2: "Reading folder...",
                },
                LoadState::Error(e) => Content::Message {
                    line1: p.list.folder.as_deref().unwrap_or(""),
                    line2: e.as_str(),
                },
                LoadState::Sorting | LoadState::Ready => Content::List(ListView {
                    arena: &p.list.arena,
                    top: p.list.top,
                    selected: &p.list.sel,
                }),
            };
            let rename = p.rename.as_ref().map(|r| RenameView {
                rect: p.rename_rect,
                text: r.text(),
                caret_x: p.rename_caret_x,
                selected_all: r.select_all,
            });
            let marquee = if self.marquee.is_some() && self.drag.as_ref().map_or(false, |d| d.pane == i) {
                self.marquee
            } else {
                None
            };
            let row_rename = p.row_rename.as_ref().map(|rr| RenameView {
                rect: p.row_rename_rect,
                text: rr.edit.text(),
                caret_x: p.row_rename_caret_x,
                selected_all: rr.edit.select_all,
            });
            let use_miller = all_miller[i].as_ref().map(|(cols, active)| MillerView { cols, active: *active });
            let row_icons: &[Option<Arc<IconImage>>] = self.viewport_icons.get(i).map(|v| v.as_slice()).unwrap_or(&[]);
            pane_views.push(PaneView {
                layout: p.layout,
                focused: i == self.focused,
                tabs: &all_tabs[i],
                plus: p.plus_rect,
                address,
                search: SearchView {
                    rect: search_box(&p.layout),
                    text: p.search.edit.text(),
                    caret_x: p.search_caret_x,
                    focused: p.search.focused,
                    selected_all: p.search.edit.select_all,
                    suggestions: &search_labels[i],
                    suggestion_sel: p.search.sel,
                },
                sort: p.list.sort,
                content,
                status_left: &p.status_left,
                status_right: &p.status_right,
                marquee,
                rename,
                row_rename,
                view: p.view,
                columns: &p.columns,
                row_icons,
                miller: use_miller,
            });
        }
        let sidebar_rows_v: Vec<SidebarRowView> = self
            .sidebar_rows
            .iter()
            .map(|r| SidebarRowView {
                rect: r.rect,
                indent: r.indent,
                header: matches!(r.kind, SidebarRowKind::HeaderQuickAccess | SidebarRowKind::HeaderCloud | SidebarRowKind::VaultHeader),
                label: &r.label,
                detail: &r.detail,
            })
            .collect();
        let sidebar = if self.sidebar.visible {
            Some(SidebarView { rect: self.sidebar_rect, rows: &sidebar_rows_v })
        } else {
            None
        };
        let notice = self.notice.as_deref();
        // Phase 2C: preview pane overlay.
        let preview_rect = self.preview_rect_dip();
        let preview_content = layout::preview_content_rect(preview_rect);
        let preview_frame = self.preview.frame.clone();
        let preview_view = if self.preview.open {
            Some(PreviewView {
                rect: preview_rect,
                content: preview_content,
                title: &self.preview.title,
                info: &self.preview.info,
                message: self.preview.message.as_deref(),
                image: preview_frame.as_ref().map(|f| (f, self.preview.frame_w, self.preview.frame_h)),
            })
        } else {
            None
        };
        // Hover fills only in the interactive window, and not during a drag
        // (marquee, tab drag or column resize/reorder).
        let hover = if self.interactive && self.drag.is_none() && self.tab_press.is_none() && self.col_press.is_none() {
            self.hover
        } else {
            None
        };
        // Phase 3 overlay panel (Versions, Jobs, Vault, Content settings).
        let p3_view = self.ui3.build_view();
        let p3_rects = p3_view.as_ref().map(|v| ui3::panel_rects(v, self.view_w, self.view_h));
        let p3_rows: Vec<OverlayRowView> = match (&p3_view, &p3_rects) {
            (Some(v), Some(r)) => v
                .rows
                .iter()
                .skip(r.first_row)
                .take(r.rows.len())
                .enumerate()
                .map(|(i, row)| OverlayRowView {
                    rect: r.rows[i],
                    label: &row.label,
                    detail: &row.detail,
                    selected: row.selected,
                    header: row.header,
                })
                .collect(),
            _ => Vec::new(),
        };
        let p3_buttons: Vec<OverlayButtonView> = match (&p3_view, &p3_rects) {
            (Some(v), Some(r)) => v
                .buttons
                .iter()
                .enumerate()
                .take(r.buttons.len())
                .map(|(i, b)| OverlayButtonView { rect: r.buttons[i], label: &b.label, primary: b.primary, active: false })
                .collect(),
            _ => Vec::new(),
        };
        let p3_inputs: Vec<OverlayInputView> = match (&p3_view, &p3_rects) {
            (Some(v), Some(r)) => v
                .inputs
                .iter()
                .enumerate()
                .take(r.inputs.len())
                .map(|(i, inp)| OverlayInputView { rect: r.inputs[i], label: &inp.label, text: &inp.text, focused: inp.focused })
                .collect(),
            _ => Vec::new(),
        };
        let p3_overlay = match (&p3_view, &p3_rects) {
            (Some(v), Some(r)) => Some(ui3::overlay_view(v, r, &p3_rows, &p3_buttons, &p3_inputs)),
            _ => None,
        };
        let input = SceneInput {
            width: self.view_w,
            height: self.view_h,
            notice,
            sidebar,
            panes: &pane_views,
            preview: preview_view,
            overlay: p3_overlay,
            hover,
        };
        self.scene.build(&input);
    }

    /// WM_PAINT: build the scene and draw it with Direct2D when the backend is
    /// ready, otherwise with GDI. A failed Direct2D frame stays on GDI for
    /// the rest of the session.
    fn paint(&mut self) {
        let mut ps = PAINTSTRUCT::default();
        let hdc = unsafe { BeginPaint(self.hwnd, &mut ps) };
        let mut use_d2d = false;
        if !self.minimized {
            self.refresh_view_geometry();
            self.preview_check_resize();
            self.build_scene();
            self.preview.painted = self.scene.preview_painted;
            if self.d2d.is_some() && self.d2d_error.is_none() {
                let res = {
                    let r = self.d2d.as_mut().expect("d2d exists");
                    r.sync_to_window(self.hwnd, self.dpi);
                    r.render(&self.scene)
                };
                match res {
                    Ok(()) => {
                        self.d2d_frames += 1;
                        use_d2d = true;
                    }
                    Err(e) => {
                        self.d2d_error = Some(e.clone());
                        self.d2d = None;
                        trace_at(self, &format!("Direct2D render failed, GDI fallback: {e}"));
                    }
                }
            }
            if !use_d2d {
                self.gdi.paint(hdc, &self.scene);
                self.gdi_frames += 1;
            }
        }
        unsafe {
            let _ = EndPaint(self.hwnd, &ps);
        }
        self.frames += 1;
        let backend = if use_d2d { "Direct2D" } else { "GDI" };
        if self.frames == 1 {
            self.first_frame_backend = backend;
        }
        self.last_frame_backend = backend;
        self.last_frame_ms = self.t_start.elapsed().as_secs_f64() * 1000.0;
        self.last_painted_rows = self.scene.painted_rows;
        if self.scene.painted_rows > self.max_painted_rows {
            self.max_painted_rows = self.scene.painted_rows;
        }
    }
}

fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn push_json_opt(s: &mut String, v: Option<&str>) {
    match v {
        Some(x) => s.push_str(&json_str(x)),
        None => s.push_str("null"),
    }
}

fn push_json_list(s: &mut String, items: &[String]) {
    s.push('[');
    for (i, it) in items.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&json_str(it));
    }
    s.push(']');
}

fn state_name(l: &LoadState) -> &'static str {
    match l {
        LoadState::None => "none",
        LoadState::Loading => "loading",
        LoadState::Sorting => "sorting",
        LoadState::Ready => "ready",
        LoadState::Error(_) => "error",
    }
}

/// Panels whose text fields accept typing in the window.
fn panel_has_inputs(kind: PanelKind) -> bool {
    matches!(
        kind,
        PanelKind::Jobs | PanelKind::Rename | PanelKind::MapNetwork | PanelKind::Tags | PanelKind::Workspaces | PanelKind::Convert | PanelKind::ZipEdit | PanelKind::Unc
    )
}

fn parse_sort_key(s: &str) -> SortKey {
    match s.trim().to_ascii_lowercase().as_str() {
        "size" => SortKey::Size,
        "date" | "modified" => SortKey::DateModified,
        "type" => SortKey::Type,
        _ => SortKey::Name,
    }
}

fn view_mode_name(v: ViewMode) -> &'static str {
    match v {
        ViewMode::Details => "details",
        ViewMode::List => "list",
        ViewMode::Tiles => "tiles",
        ViewMode::Grid => "grid",
        ViewMode::Columns => "columns",
    }
}

fn expand_env_vars(input: &str) -> String {
    let mut out = String::new();
    let mut rest = input;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        if let Some(end) = after.find('%') {
            let name = &after[..end];
            match std::env::var(name) {
                Ok(v) => out.push_str(&v),
                Err(_) => {
                    out.push('%');
                    out.push_str(name);
                    out.push('%');
                }
            }
            rest = &after[end + 1..];
        } else {
            out.push_str(&rest[start..]);
            rest = "";
        }
    }
    out.push_str(rest);
    out
}

fn sort_name(k: SortKey) -> &'static str {
    match k {
        SortKey::Name => "name",
        SortKey::Size => "size",
        SortKey::DateModified => "date",
        SortKey::Type => "type",
    }
}

/// Write one JSON line to stdout and flush. Returns false when stdout is gone.
fn write_stdout_line(v: &str) -> bool {
    let mut out = std::io::stdout().lock();
    if writeln!(out, "{v}").is_err() {
        return false;
    }
    out.flush().is_ok()
}

impl App {
    /// Renderer name for the bench protocol: "d2d" when the Direct2D target
    /// is active, "gdi" otherwise.
    fn renderer_name(&self) -> &'static str {
        if self.d2d.is_some() && self.d2d_error.is_none() {
            "d2d"
        } else {
            "gdi"
        }
    }

    /// Theme of the active renderer's token table: "light" or "dark". When
    /// Direct2D is installed, its own token table is reported, so a renderer
    /// theme that differs from the app's tokens shows up in the helper STATUS.
    fn renderer_theme(&self) -> &'static str {
        if let (Some(r), None) = (&self.d2d, &self.d2d_error) {
            r.theme_name()
        } else {
            self.gdi.theme_name()
        }
    }

    /// Fields shared by every metric line (focused pane + session counters).
    fn push_metric_fields(&self, s: &mut String) {
        let p = &self.panes[self.focused];
        let _ = write!(
            s,
            ",\"icons_loaded\":{},\"icon_cache_bytes\":{},\"view\":\"{}\"",
            self.icons_loaded,
            self.icon_cache.used_bytes(),
            p.view.as_str()
        );
        let _ = write!(
            s,
            ",\"rows\":{},\"painted_rows\":{},\"visible_rows\":{},\"frame_ms\":{:.2},\"max_painted_rows\":{},\"arena_bytes\":{},\"selected_count\":{},\"top_row\":{}",
            p.list.arena.len(),
            self.last_painted_rows,
            p.rows_visible,
            self.last_frame_ms,
            self.max_painted_rows,
            p.list.arena.capacity_bytes(),
            p.list.sel.len(),
            p.list.top
        );
        let tabs: usize = self.panes.iter().map(|p| p.tabs.len()).sum();
        let _ = write!(
            s,
            ",\"pane_count\":{},\"active_pane\":{},\"sidebar\":{},\"tabs_open\":{},\"renderer\":\"{}\",\"renderer_theme\":\"{}\"",
            self.panes.len(),
            self.focused + 1,
            self.sidebar.visible,
            tabs,
            self.renderer_name(),
            self.renderer_theme()
        );
    }

    /// Ready line of the helper (`--stdio`): printed once the settings worker
    /// and the Direct2D backend are done.
    fn ready_json(&self) -> String {
        let p = &self.panes[0];
        let mut s = String::with_capacity(256);
        let _ = write!(
            s,
            "{{\"event\":\"ready\",\"renderer\":\"{}\",\"renderer_theme\":\"{}\",\"d2d_init_ms\":{:.2},\"frames\":{},\"visible_rows\":{},\"rows_visible\":{},\"view_w\":{:.0},\"view_h\":{:.0},\"dpi\":{:.0},\"sidebar\":{},\"tabs_open\":{}",
            self.renderer_name(),
            self.renderer_theme(),
            self.backend_ms,
            self.frames,
            p.rows_visible,
            p.rows_visible,
            self.view_w,
            self.view_h,
            self.dpi,
            self.sidebar.visible,
            self.panes.iter().map(|x| x.tabs.len()).sum::<usize>()
        );
        if let Some(e) = &self.d2d_error {
            let _ = write!(s, ",\"d2d_error\":{}", json_str(e));
        }
        s.push('}');
        s
    }

    /// Cold bench metric (first frame, or first list frame with `--folder`).
    fn cold_metric_json(&self, ms: f64, mem: (u64, u64)) -> String {
        let p = &self.panes[0];
        let mut s = String::with_capacity(384);
        let _ = write!(
            s,
            "{{\"event\":\"metric\",\"kind\":\"cold\",\"ms\":{ms:.2},\"wall_ms\":{ms:.2},\"frame_ms\":{:.2},\"first_frame_ms\":{:.2},\"backend\":\"{}\",\"first_frame_backend\":\"{}\",\"d2d_init_ms\":{:.2},\"renderer\":\"{}\"",
            self.last_frame_ms,
            self.last_frame_ms,
            if self.d2d.is_some() { "Direct2D" } else { "GDI" },
            self.first_frame_backend,
            self.backend_ms,
            self.renderer_name()
        );
        let _ = write!(
            s,
            ",\"read_ms\":{:.2},\"sort_ms\":{:.2},\"state\":\"{}\",\"folder\":",
            self.last_read_ms,
            self.last_sort_ms,
            state_name(&p.list.load)
        );
        push_json_opt(&mut s, p.list.folder.as_deref());
        let _ = write!(s, ",\"private_ws_bytes\":{},\"private_commit_bytes\":{}", mem.0, mem.1);
        match &p.list.load {
            LoadState::Error(e) => {
                let _ = write!(s, ",\"error\":{}", json_str(e));
            }
            _ => s.push_str(",\"error\":null"),
        }
        self.push_metric_fields(&mut s);
        s.push('}');
        s
    }

    /// OPEN / REFRESH / nav reply: command to painted frame.
    fn open_json(&self, elapsed_ms: f64) -> String {
        let p = &self.panes[self.focused];
        let mut s = String::with_capacity(384);
        let _ = write!(
            s,
            "{{\"event\":\"metric\",\"kind\":\"open\",\"ok\":true,\"ms\":{elapsed_ms:.2},\"read_ms\":{:.2},\"sort_ms\":{:.2},\"state\":\"{}\",\"folder\":",
            self.last_read_ms,
            self.last_sort_ms,
            state_name(&p.list.load)
        );
        push_json_opt(&mut s, p.list.folder.as_deref());
        match &p.list.load {
            LoadState::Error(e) => {
                let _ = write!(s, ",\"error\":{}", json_str(e));
            }
            _ => s.push_str(",\"error\":null"),
        }
        self.push_metric_fields(&mut s);
        s.push('}');
        s
    }

    fn scroll_json(&self, elapsed_ms: f64) -> String {
        let p = &self.panes[self.focused];
        let mut s = String::with_capacity(256);
        let _ = write!(
            s,
            "{{\"event\":\"metric\",\"kind\":\"scroll\",\"ok\":true,\"ms\":{elapsed_ms:.2},\"top_row\":{}",
            p.list.top
        );
        self.push_metric_fields(&mut s);
        s.push('}');
        s
    }

    /// STATUS reply: 1B fields plus the 1C navigation state (tabs, panes,
    /// sidebar, address bar, rename, recent folders, sidebar items).
    fn status_json(&self) -> String {
        let p = &self.panes[self.focused];
        let mut s = String::with_capacity(1024);
        s.push('{');
        let _ = write!(s, "\"event\":\"metric\",\"kind\":\"status\",\"state\":\"{}\",\"error\":", state_name(&p.list.load));
        match &p.list.load {
            LoadState::Error(e) => {
                let _ = write!(s, "{}", json_str(e));
            }
            _ => s.push_str("null"),
        }
        s.push_str(",\"folder\":");
        push_json_opt(&mut s, p.list.folder.as_deref());
        let _ = write!(s, ",\"ms\":{:.2},\"sort\":\"{}\",\"desc\":{},\"folders_first\":{},\"view\":\"{}\",\"show_hidden\":{}", self.last_frame_ms, sort_name(p.list.sort.key), p.list.sort.descending, p.list.sort.folders_first, p.view.as_str(), self.settings.show_hidden);
        // Address bar / rename state of the focused pane.
        let (addr_editing, addr_text, addr_sel) = match &p.address {
            Some(a) => (true, Some(a.edit.text()), a.sel),
            None => (false, None, None),
        };
        let _ = write!(s, ",\"address_editing\":{addr_editing},\"address_text\":");
        push_json_opt(&mut s, addr_text);
        s.push_str(",\"address_suggestions\":");
        let sugg: Vec<String> = p.address.as_ref().map(|a| a.suggestions.clone()).unwrap_or_default();
        push_json_list(&mut s, &sugg);
        match addr_sel {
            Some(i) => {
                let _ = write!(s, ",\"address_suggestion_sel\":{i}");
            }
            None => s.push_str(",\"address_suggestion_sel\":null"),
        }
        let (renaming, rename_text) = match &p.rename {
            Some(r) => (true, Some(r.text())),
            None => (false, None),
        };
        let _ = write!(s, ",\"renaming\":{renaming},\"rename_text\":");
        push_json_opt(&mut s, rename_text);
        s.push_str(",\"recent\":");
        push_json_list(&mut s, &self.recent.folders);
        if let Some(names) = &self.drag_files {
            s.push_str(",\"drag_files\":");
            push_json_list(&mut s, names);
        }
        // Sidebar rows as shown (kind, label, detail, target path).
        s.push_str(",\"sidebar_items\":[");
        for (i, r) in self.sidebar_rows.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            let (kind, path) = match r.kind {
                SidebarRowKind::HeaderQuickAccess => ("header", String::new()),
                SidebarRowKind::Pin(pi) => ("pin", self.sidebar.all_pins().get(pi).map(|x| x.path.clone()).unwrap_or_default()),
                SidebarRowKind::ThisPc => ("this_pc", String::new()),
                SidebarRowKind::Drive(di) => ("drive", self.sidebar.drives.get(di).map(|x| x.path.clone()).unwrap_or_default()),
                SidebarRowKind::HeaderCloud => ("cloud_header", String::new()),
                SidebarRowKind::Cloud(ci) => ("cloud", self.sidebar.cloud.get(ci).map(|x| x.path.clone()).unwrap_or_default()),
                SidebarRowKind::Network => ("network", String::new()),
                SidebarRowKind::MapNetwork => ("map_network", String::new()),
                SidebarRowKind::NetworkShare(ni) => ("network_share", self.sidebar.network.get(ni).map(|x| x.path.clone()).unwrap_or_default()),
                SidebarRowKind::RecycleBin => ("recycle_bin", "panel:recyclebin".to_string()),
                SidebarRowKind::Home => ("home", String::new()),
                SidebarRowKind::Shelf => ("shelf", "panel:shelf".to_string()),
                SidebarRowKind::Tags => ("tags", "panel:tags".to_string()),
                SidebarRowKind::Workspaces => ("workspaces", "panel:workspaces".to_string()),
                SidebarRowKind::Convert => ("convert", "panel:convert".to_string()),
                SidebarRowKind::GroupBy => ("groupby", "panel:groupby".to_string()),
                SidebarRowKind::ZipEdit => ("zipedit", "panel:zipedit".to_string()),
                SidebarRowKind::NetworkTree => ("network_tree", "panel:networktree".to_string()),
                SidebarRowKind::ShellFolders => ("shellfolders", "panel:shellfolders".to_string()),
                SidebarRowKind::HeaderLibraries => ("libraries_header", String::new()),
                SidebarRowKind::Library(li) => ("library", self.sidebar.libraries.get(li).map(|x| x.path.clone()).unwrap_or_default()),
                SidebarRowKind::ControlPanel => ("control_panel", String::new()),
                SidebarRowKind::Updates => ("updates", String::new()),
                SidebarRowKind::Settings => ("settings", String::new()),
                SidebarRowKind::VaultHeader => ("vault_header", String::new()),
                SidebarRowKind::VaultEntry(vi) => ("vault_entry", self.sidebar.vault_entries.get(vi).map(|e| e.id.clone()).unwrap_or_default()),
            };
            let _ = write!(s, "{{\"kind\":\"{kind}\",\"label\":{},\"detail\":{},\"path\":{}}}", json_str(&r.label), json_str(&r.detail), json_str(&path));
        }
        s.push(']');
        // Every pane: folder, state, top, active tab and all tabs.
        s.push_str(",\"panes\":[");
        for (i, px) in self.panes.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            let active_tab = px.tabs.active;
            // While a folder is loaded, the live list is the truth for the
            // active tab's scroll position and sort order.
            let live = px.list.folder.is_some();
            let _ = write!(s, "{{\"focused\":{},\"folder\":", i == self.focused);
            push_json_opt(&mut s, px.list.folder.as_deref());
            let _ = write!(
                s,
                ",\"state\":\"{}\",\"top\":{},\"selected\":{},\"active_tab\":{},\"address_editing\":{},\"renaming\":{},\"tabs\":[",
                state_name(&px.list.load),
                px.list.top,
                px.list.sel.len(),
                active_tab,
                px.address.is_some(),
                px.rename.is_some()
            );
            for (ti, t) in px.tabs.tabs.iter().enumerate() {
                if ti > 0 {
                    s.push(',');
                }
                let _ = write!(
                    s,
                    "{{\"title\":{},\"default_title\":{},\"folder\":",
                    json_str(&t.display_title()),
                    json_str(&t.default_title())
                );
                push_json_opt(&mut s, t.folder.as_deref());
                let (top, sort) = if ti == active_tab && live { (px.list.top, px.list.sort) } else { (t.top, t.sort) };
                let _ = write!(
                    s,
                    ",\"custom_title\":{},\"sort\":\"{}\",\"desc\":{},\"folders_first\":{},\"top\":{},\"active\":{},\"can_back\":{},\"can_forward\":{},\"back\":{},\"forward\":{}}}",
                    match &t.title {
                        Some(x) => json_str(x),
                        None => "null".to_string(),
                    },
                    sort_name(sort.key),
                    sort.descending,
                    sort.folders_first,
                    top,
                    ti == active_tab,
                    t.can_back(),
                    t.can_forward(),
                    t.back.len(),
                    t.forward.len()
                );
            }
            s.push_str("]}");
        }
        s.push(']');
        // ---- Phase 1D/1E/1F state ----
        let cols_layout = p.columns.layout(p.layout.x0, p.layout.x1);
        s.push_str(",\"columns\":[");
        for (ci, id) in p.columns.order.iter().enumerate() {
            let (cl, cr) = match id {
                ColId::Name => (cols_layout.name_l, cols_layout.name_r),
                ColId::Type => (cols_layout.type_l, cols_layout.type_r),
                ColId::Size => (cols_layout.size_l, cols_layout.size_r),
                ColId::Date => (cols_layout.date_l, cols_layout.date_r),
            };
            if ci > 0 {
                s.push(',');
            }
            let _ = write!(s, "{{\"id\":\"{}\",\"x\":{:.1},\"w\":{:.1}}}", id.as_str(), cl, cr - cl);
        }
        s.push(']');
        let theme_setting_name = match self.theme_setting {
            ThemeSetting::System => "system",
            ThemeSetting::Light => "light",
            ThemeSetting::Dark => "dark",
        };
        let _ = write!(
            s,
            ",\"theme\":\"{}\",\"theme_setting\":\"{}\",\"icon_cache_cap_bytes\":{},\"icon_evictions\":{},\"menu_pending\":{},\"menu_fallback\":{},\"shell_installed\":{},\"hotkey_registered\":{},\"verify_copy\":{},\"helper\":{},\"hotkey\":",
            if self.theme == ThemeSetting::Dark { "dark" } else { "light" },
            theme_setting_name,
            self.icon_cache.cap_bytes(),
            self.icon_cache.evictions(),
            self.menu_pending.is_some(),
            self.menu_fallback,
            shellglue::shell_entry_installed(),
            self.hotkey_registered,
            self.settings.verify_copy,
            self.settings.helper,
        );
        s.push_str(&json_str(&self.settings.hotkey));
        let opt_f = |v: Option<f64>| match v {
            Some(x) => format!("{x:.2}"),
            None => "null".to_string(),
        };
        let opt_u = |v: Option<u32>| match v {
            Some(x) => x.to_string(),
            None => "null".to_string(),
        };
        let opt_b = |v: Option<bool>| match v {
            Some(x) => x.to_string(),
            None => "null".to_string(),
        };
        let _ = write!(
            s,
            ",\"menu_hang_ms\":{},\"menu_ms\":{},\"menu_items\":{},\"real_menu_ms\":{},\"real_menu_items\":{},\"real_menu_ok\":{}",
            opt_f(self.menu_hang_ms),
            opt_f(self.menu_ms),
            opt_u(self.menu_items),
            opt_f(self.real_menu_ms),
            opt_u(self.real_menu_items),
            opt_b(self.real_menu_ok)
        );
        let (row_renaming, row_rename_text) = match &p.row_rename {
            Some(rr) => (true, Some(rr.edit.text())),
            None => (false, None),
        };
        let _ = write!(s, ",\"row_renaming\":{row_renaming},\"row_rename_text\":");
        push_json_opt(&mut s, row_rename_text);
        let _ = write!(s, ",\"op_running\":{},\"op_ok\":{},\"op_error\":", self.op_running, self.op_ok);
        push_json_opt(&mut s, self.op_error.as_deref());
        let _ = write!(
            s,
            ",\"op_ms\":{:.2},\"op_files\":{},\"op_files_done\":{},\"op_bytes\":{},\"op_bytes_done\":{},\"op_failed\":{},\"op_skipped\":{},\"op_canceled\":{},\"undoable\":{},\"redoable\":{}",
            self.op_ms, self.op_files, self.op_files_done, self.op_bytes, self.op_bytes_done, self.op_failed, self.op_skipped, self.op_canceled, self.undoable, self.redoable
        );
        let prog = self.ops_progress.lock().map(|g| g.clone()).unwrap_or_default();
        let (prog_paused, prog_canceling) = self
            .ui3
            .panel
            .as_ref()
            .filter(|panel| panel.kind == PanelKind::Progress)
            .map(|panel| (panel.progress_paused, panel.progress_canceling))
            .unwrap_or((self.op_paused, false));
        let _ = write!(
            s,
            ",\"progress\":{{\"running\":{},\"paused\":{},\"canceling\":{},\"files_done\":{},\"files_total\":{},\"bytes_done\":{},\"bytes_total\":{},\"current\":",
            self.op_running, prog_paused, prog_canceling, prog.files_done, prog.files_total, prog.bytes_done, prog.bytes_total
        );
        push_json_opt(&mut s, Some(prog.current.as_str()));
        s.push('}');
        let mut names: Vec<String> = Vec::new();
        if matches!(p.list.load, LoadState::Ready | LoadState::Sorting) {
            let total = p.list.arena.len();
            let end = (p.list.top + p.rows_visible.max(1)).min(total).min(p.list.top + 40);
            for i in p.list.top..end {
                let r = p.list.arena.row_at(i) as usize;
                names.push(p.list.arena.name(r).to_string());
            }
        }
        s.push_str(",\"visible_names\":");
        push_json_list(&mut s, &names);
        let sel_names: Vec<String> = p
            .list
            .sel
            .iter()
            .take(40)
            .filter(|&&r| (r as usize) < p.list.arena.len())
            .map(|&r| p.list.arena.name(r as usize).to_string())
            .collect();
        s.push_str(",\"selected_names\":");
        push_json_list(&mut s, &sel_names);
        let miller_folders: Vec<String> = p.miller.iter().map(|m| m.folder.clone()).collect();
        s.push_str(",\"miller\":");
        push_json_list(&mut s, &miller_folders);
        s.push_str(",\"clipboard\":");
        push_json_list(&mut s, &self.clipboard);
        s.push_str(",\"notice\":");
        push_json_opt(&mut s, self.notice.as_deref());
        s.push_str(",\"panel\":");
        s.push_str(&self.ui3.panel_json());
        // ---- Phase 2B search state ----
        let (search_active, search_error) = match &p.search.results {
            Some(_) => (true, p.search.error.clone()),
            None => (false, None),
        };
        let _ = write!(
            s,
            ",\"search_focused\":{},\"search_active\":{search_active},\"search_text\":",
            p.search.focused
        );
        push_json_opt(&mut s, Some(p.search.edit.text()));
        s.push_str(",\"search_error\":");
        push_json_opt(&mut s, search_error.as_deref());
        let _ = write!(
            s,
            ",\"search_query_ms\":{:.2},\"search_hits\":{},\"search_pinned\":{},\"quick_find_hotkey\":",
            p.search.query_ms,
            p.search.hits,
            self.search_store.is_pinned(p.search.edit.text())
        );
        s.push_str(&json_str(&self.settings.quick_find_hotkey));
        let _ = write!(
            s,
            ",\"quick_find_registered\":{},\"search_history\":",
            self.quick_find_registered
        );
        push_json_list(&mut s, &self.search_store.history);
        s.push_str(",\"search_pins\":");
        push_json_list(&mut s, &self.search_store.pins);
        // ---- Phase 2A leftovers: index health, disk use and rebuild (D-097) ----
        s.push_str(",\"index\":");
        self.push_index_json(&mut s);
        // ---- Phase 2C preview state ----
        s.push_str(",\"preview\":");
        s.push_str(&self.preview.status_json());
        // ---- Phase 2D archive and extraction state ----
        s.push_str(",\"archive_warning\":");
        push_json_opt(&mut s, self.archive_warning.as_deref());
        let _ = write!(
            s,
            ",\"archive_password_set\":{},\"archive_open_temp\":",
            self.archive_password.is_some()
        );
        push_json_opt(&mut s, self.archive_open_temp.as_deref());
        let (ef, eb, et) = match &self.extract.shared {
            Some(sh) => (
                sh.files_done.load(Ordering::Relaxed),
                sh.bytes_done.load(Ordering::Relaxed),
                sh.files_total.load(Ordering::Relaxed),
            ),
            None => (self.extract.files, self.extract.bytes, self.extract.files_total),
        };
        let _ = write!(
            s,
            ",\"extract\":{{\"running\":{},\"ok\":{},\"canceled\":{},\"files\":{},\"files_done\":{},\"files_total\":{},\"bytes\":{},\"bytes_done\":{},\"bytes_total\":{},\"ms\":{:.2},\"dest\":",
            self.extract.running,
            self.extract.ok,
            self.extract.canceled,
            self.extract.files,
            ef,
            et,
            self.extract.bytes,
            eb,
            self.extract.bytes_total,
            self.extract.ms
        );
        push_json_opt(&mut s, Some(self.extract.dest.as_str()));
        s.push_str(",\"path\":");
        push_json_opt(&mut s, self.extract.path.as_deref());
        s.push_str(",\"error\":");
        push_json_opt(&mut s, self.extract.error.as_deref());
        s.push('}');
        // ---- Phase 3 interactive UI state (D-103) ----
        s.push_str(",\"panel\":");
        s.push_str(&self.ui3.panel_json());
        s.push_str(",\"notice\":");
        push_json_opt(&mut s, self.notice.as_deref());
        // Update state (D-108).
        {
            let u = &self.ui3.update;
            s.push_str(",\"update\":{\"status\":");
            s.push_str(&json_str(&u.status));
            s.push_str(",\"current\":");
            s.push_str(&json_str(&u.current));
            s.push_str(",\"version\":");
            s.push_str(&json_str(&u.version));
            let _ = write!(s, ",\"busy\":{}", u.busy);
            s.push_str(",\"path\":");
            push_json_opt(&mut s, u.path.as_deref());
            s.push_str(",\"error\":");
            push_json_opt(&mut s, u.error.as_deref());
            s.push('}');
        }
        let _ = write!(
            s,
            ",\"vault\":{{\"enabled\":{},\"entries\":{},\"bytes\":{},\"cap_bytes\":{},\"days\":{}}}",
            self.ui3.vault.enabled,
            self.ui3.vault.entries.len(),
            self.ui3.vault.bytes,
            self.ui3.vault.cap_bytes,
            self.ui3.vault.days
        );
        let _ = write!(
            s,
            ",\"content_search\":{{\"enabled\":{},\"docs\":{},\"text_bytes\":{},\"index_bytes\":{},\"folders\":",
            self.ui3.content_enabled, self.ui3.content.docs, self.ui3.content.text_bytes, self.ui3.content.index_bytes
        );
        push_json_list(&mut s, &self.ui3.content.folders);
        s.push('}');
        self.push_metric_fields(&mut s);
        s.push('}');
        s
    }
}

impl App {
    /// Preview pane rectangle in DIPs (right overlay).
    fn preview_rect_dip(&self) -> Rect {
        layout::preview_rect(self.view_w, self.view_h, content_top(self.notice.is_some()))
    }

    fn preview_theme_name(&self) -> &'static str {
        theme::name(self.tokens)
    }

    /// Pixel size of the preview content area at the current DPI.
    fn preview_content_px(&self) -> (u32, u32) {
        let r = layout::preview_content_rect(self.preview_rect_dip());
        let scale = self.dpi / 96.0;
        let w = ((r.r - r.l).max(16.0) * scale).round() as u32;
        let h = ((r.b - r.t).max(16.0) * scale).round() as u32;
        (w.clamp(16, 4096), h.clamp(16, 4096))
    }

    /// Close the preview pane. The picture and the decoded data are dropped.
    fn close_preview(&mut self) {
        if !self.preview.open && self.preview.frame.is_none() {
            return;
        }
        self.preview.reset();
        self.invalidate();
    }

    fn preview_title_for(path: &str) -> String {
        let name = Path::new(path).file_name().and_then(|s| s.to_str()).unwrap_or(path);
        format!("Preview — {name}")
    }

    /// Show the preview pane with a message and no helper work.
    fn preview_show_message(&mut self, path: &str, kind: &str, state: &str, msg: &str, ok: bool) {
        self.preview.reset();
        self.preview.open = true;
        self.preview.path = path.to_string();
        self.preview.title = if path.is_empty() { "Preview".into() } else { Self::preview_title_for(path) };
        self.preview.set_message(kind, state, msg, ok);
        self.invalidate();
    }

    fn preview_reply_now(cmd: Option<(Instant, &'static str)>) -> HelperReply {
        match cmd {
            Some((started, mode)) => HelperReply::Preview { started, mode },
            None => HelperReply::None,
        }
    }

    /// Drop the helper client after a write error.
    fn preview_drop_client(&mut self) {
        if let Some(mut c) = self.preview_client.take() {
            c.shutdown();
        }
        self.preview_queue.clear();
        self.preview.helper_pid = 0;
    }

    /// Open `path` in the preview pane. `cmd` is Some when a helper command
    /// waits for the reply line of this open.
    fn open_preview_path(&mut self, path: &str, cmd: Option<(Instant, &'static str)>) -> HelperReply {
        if path.trim().is_empty() {
            self.preview_show_message("", "none", "none", "Select a file to preview", true);
            return Self::preview_reply_now(cmd);
        }
        match std::fs::metadata(path) {
            Err(e) => {
                let msg = format!("Preview failed: {e}");
                self.preview_show_message(path, "error", "error", &msg, false);
                return Self::preview_reply_now(cmd);
            }
            Ok(m) if m.is_dir() => {
                self.preview_show_message(path, "unsupported", "unsupported", "No preview for folders", true);
                return Self::preview_reply_now(cmd);
            }
            Ok(m) if m.len() > preview::MAX_FILE_BYTES => {
                self.preview_show_message(path, "skipped", "skipped", "Preview skipped: file is larger than 200 MB", true);
                return Self::preview_reply_now(cmd);
            }
            Ok(_) => {}
        }
        // Start the helper on demand: one process serves all previews until
        // it closes itself after 60 s idle.
        if self.preview_client.is_none() {
            match preview::PreviewClient::spawn(self.hwnd, WM_APP_PREVIEW) {
                Ok(c) => {
                    self.preview.helper_pid = c.pid;
                    self.preview_queue.clear();
                    self.preview_client = Some(c);
                }
                Err(e) => {
                    let msg = format!("Preview failed: {e}");
                    self.preview_show_message(path, "error", "error", &msg, false);
                    return Self::preview_reply_now(cmd);
                }
            }
        }
        let (pw, ph) = self.preview_content_px();
        let scale = self.dpi / 96.0;
        let theme_name = self.preview_theme_name();
        let res = match self.preview_client.as_mut() {
            Some(c) => c.ensure_surface(pw, ph, theme_name, scale),
            None => Err("preview helper missing".into()),
        };
        let recreated = match res {
            Ok(r) => r,
            Err(e) => {
                self.preview_drop_client();
                let msg = format!("Preview failed: {e}");
                self.preview_show_message(path, "error", "error", &msg, false);
                return Self::preview_reply_now(cmd);
            }
        };
        if recreated {
            self.preview_queue.push_back(Tag::Theme);
            self.preview_queue.push_back(Tag::Surface);
        } else {
            self.preview_queue.push_back(Tag::Theme);
        }
        self.preview.surface_w = pw;
        self.preview.surface_h = ph;
        self.preview.surface_theme = theme_name.to_string();
        let now = Instant::now();
        let send = match self.preview_client.as_mut() {
            Some(c) => c.send(&format!("PREVIEW {path}")),
            None => Err("preview helper missing".into()),
        };
        if let Err(e) = send {
            self.preview_drop_client();
            let msg = format!("Preview failed: {e}");
            self.preview_show_message(path, "error", "error", &msg, false);
            return Self::preview_reply_now(cmd);
        }
        let pid = self.preview_client.as_ref().map(|c| c.pid).unwrap_or(0);
        self.preview.reset();
        self.preview.open = true;
        self.preview.path = path.to_string();
        self.preview.title = Self::preview_title_for(path);
        self.preview.state = "loading".into();
        self.preview.message = Some("Loading preview...".into());
        self.preview.helper_pid = pid;
        self.preview.opens += 1;
        let tag_mode = cmd.map(|(_, m)| m).unwrap_or("resync");
        let epoch = self.preview.epoch;
        self.preview_queue.push_back(Tag::Open { started: now, mode: tag_mode, then_page: None, epoch });
        match cmd {
            Some((started, mode)) => {
                self.pending = Some(Pending::Preview { started, mode });
                HelperReply::Pending
            }
            None => {
                self.invalidate();
                HelperReply::None
            }
        }
    }

    /// PREVIEW on / toggle for a helper command: preview the focused row.
    fn preview_open_selected(&mut self, started: Instant, mode: &'static str) -> HelperReply {
        let pi = self.focused;
        let row = self.panes[pi].list.focus.or_else(|| self.panes[pi].list.sel.first().copied());
        match row {
            Some(r) => {
                let path = self.row_path(pi, r);
                self.open_preview_path(&path, Some((started, mode)))
            }
            None => {
                self.preview_show_message("", "none", "none", "Select a file to preview", true);
                HelperReply::Preview { started, mode }
            }
        }
    }

    /// Space key: toggle the preview pane for the focused row.
    fn toggle_preview(&mut self) {
        if self.preview.open {
            self.close_preview();
            return;
        }
        let pi = self.focused;
        let row = self.panes[pi].list.focus.or_else(|| self.panes[pi].list.sel.first().copied());
        match row {
            Some(r) => {
                let path = self.row_path(pi, r);
                let _ = self.open_preview_path(&path, None);
            }
            None => self.preview_show_message("", "none", "none", "Select a file to preview", true),
        }
    }

    /// Show `target` (1-based) page of the open PDF; starts the helper again
    /// when it has gone.
    fn preview_goto_page(&mut self, target: u32) {
        if !(self.preview.open && self.preview.kind == "pdf" && self.preview.state == "ready") {
            return;
        }
        let pages = self.preview.pages.max(1);
        let target = target.clamp(1, pages);
        if self.preview_client.is_none() {
            let path = self.preview.path.clone();
            let _ = self.open_preview_path(&path, None);
            if let Some(Tag::Open { then_page, .. }) = self.preview_queue.back_mut() {
                *then_page = Some(target);
            }
            return;
        }
        let send = match self.preview_client.as_mut() {
            Some(c) => c.send(&format!("PAGE {target}")),
            None => Err("preview helper missing".into()),
        };
        if send.is_ok() {
            let epoch = self.preview.epoch;
            self.preview_queue.push_back(Tag::Page { started: Instant::now(), mode: "page", epoch });
        }
    }

    fn step_preview_page(&mut self, next: bool) {
        let pages = self.preview.pages.max(1);
        let cur = self.preview.page.max(1);
        let target = if next { (cur + 1).min(pages) } else { cur.saturating_sub(1).max(1) };
        if target != cur || self.preview_client.is_none() {
            self.preview_goto_page(target);
        }
    }

    /// Helper PREVIEWPAGE: reply when the page frame is painted.
    fn preview_page_cmd(&mut self, arg: &str, started: Instant, mode: &'static str) -> HelperReply {
        if !(self.preview.open && self.preview.kind == "pdf" && self.preview.state == "ready") {
            return HelperReply::Preview { started, mode };
        }
        let pages = self.preview.pages.max(1);
        let cur = self.preview.page.max(1);
        let target = match arg {
            "next" => (cur + 1).min(pages),
            "prev" => cur.saturating_sub(1).max(1),
            n => match n.parse::<u32>() {
                Ok(v) => v.clamp(1, pages),
                Err(_) => return HelperReply::Preview { started, mode },
            },
        };
        if let Some(c) = self.preview_client.as_mut() {
            if c.send(&format!("PAGE {target}")).is_ok() {
                let epoch = self.preview.epoch;
                self.preview_queue.push_back(Tag::Page { started, mode, epoch });
                self.pending = Some(Pending::Preview { started, mode });
                return HelperReply::Pending;
            }
        }
        // Helper gone: open the file again, then show the page.
        let path = self.preview.path.clone();
        let r = self.open_preview_path(&path, Some((started, mode)));
        if let HelperReply::Pending = r {
            if let Some(Tag::Open { then_page, .. }) = self.preview_queue.back_mut() {
                *then_page = Some(target);
            }
        }
        r
    }

    /// The window or theme changed while a preview is shown: make the helper
    /// draw the same file into a surface of the new size and theme.
    fn preview_check_resize(&mut self) {
        if !self.preview.open || self.preview.state != "ready" || self.preview_client.is_none() {
            return;
        }
        let (pw, ph) = self.preview_content_px();
        let theme_name = self.preview_theme_name();
        if pw == self.preview.surface_w && ph == self.preview.surface_h && theme_name == self.preview.surface_theme {
            return;
        }
        let scale = self.dpi / 96.0;
        let res = match self.preview_client.as_mut() {
            Some(c) => c.ensure_surface(pw, ph, theme_name, scale),
            None => {
                self.preview_drop_client();
                self.preview.set_failure();
                self.invalidate();
                return;
            }
        };
        let recreated = match res {
            Ok(r) => r,
            Err(_) => {
                self.preview_drop_client();
                self.preview.set_failure();
                self.invalidate();
                return;
            }
        };
        if recreated {
            self.preview_queue.push_back(Tag::Theme);
            self.preview_queue.push_back(Tag::Surface);
        } else {
            self.preview_queue.push_back(Tag::Theme);
        }
        self.preview.surface_w = pw;
        self.preview.surface_h = ph;
        self.preview.surface_theme = theme_name.to_string();
        let path = self.preview.path.clone();
        let then_page = if self.preview.kind == "pdf" && self.preview.page > 1 { Some(self.preview.page) } else { None };
        let sent = match self.preview_client.as_mut() {
            Some(c) => c.send(&format!("PREVIEW {path}")),
            None => Err("preview helper missing".into()),
        };
        if let Err(_) = sent {
            self.preview_drop_client();
            self.preview.set_failure();
            self.invalidate();
            return;
        }
        let epoch = self.preview.epoch;
        self.preview_queue.push_back(Tag::Open { started: Instant::now(), mode: "resync", then_page, epoch });
        self.preview.state = "loading".into();
    }

    /// Line from the helper: apply it to the preview state. Returns (changed,
    /// replied): the pane changed and must be painted, and the reply of a
    /// waiting helper command (PREVIEW / PREVIEWPAGE) arrived.
    fn on_preview_msg(&mut self) -> (bool, bool) {
        let mut events: Vec<PreviewEvent> = Vec::new();
        if let Some(c) = &self.preview_client {
            loop {
                match c.try_recv() {
                    Ok(ev) => events.push(ev),
                    Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
                }
            }
        }
        let mut changed = false;
        let mut replied = false;
        let mut stale_reply = false;
        for ev in events {
            match ev {
                PreviewEvent::Line(line) => {
                    let Some(tag) = self.preview_queue.pop_front() else { continue };
                    let Some(r) = PreviewReply::parse(&line) else { continue };
                    let cur_epoch = self.preview.epoch;
                    match tag {
                        Tag::Theme | Tag::Surface => {}
                        Tag::Open { started, mode, then_page, epoch } => {
                            if epoch != cur_epoch {
                                stale_reply = true;
                                continue;
                            }
                            if let Some(n) = then_page {
                                if r.ok && r.kind == "pdf" {
                                    let send = match self.preview_client.as_mut() {
                                        Some(c) => c.send(&format!("PAGE {n}")).is_ok(),
                                        None => false,
                                    };
                                    if send {
                                        self.preview_queue.push_back(Tag::Page { started, mode, epoch });
                                        continue;
                                    }
                                }
                            }
                            let elapsed = started.elapsed().as_secs_f64() * 1000.0;
                            let surface = self.preview_client.as_ref().and_then(|c| c.surface.as_ref());
                            self.preview.apply_reply(&r, surface, elapsed, mode);
                            changed = true;
                            replied = true;
                            if r.ok && r.kind == "video" {
                                let send = match self.preview_client.as_mut() {
                                    Some(c) => c.send("SEEK 3000").is_ok(),
                                    None => false,
                                };
                                if send {
                                    self.preview.seek = preview::SeekState { state: "pending".into(), ..Default::default() };
                                    self.preview_queue.push_back(Tag::Seek { started: Instant::now(), epoch });
                                }
                            }
                        }
                        Tag::Page { started, mode, epoch } => {
                            if epoch != cur_epoch {
                                stale_reply = true;
                                continue;
                            }
                            let elapsed = started.elapsed().as_secs_f64() * 1000.0;
                            let surface = self.preview_client.as_ref().and_then(|c| c.surface.as_ref());
                            let prev_pages = self.preview.pages;
                            self.preview.apply_reply(&r, surface, elapsed, mode);
                            if self.preview.ok_now() && self.preview.pages == 0 && prev_pages > 0 {
                                self.preview.pages = prev_pages;
                            }
                            changed = true;
                            replied = true;
                        }
                        Tag::Seek { started, epoch } => {
                            if epoch != cur_epoch {
                                continue;
                            }
                            let elapsed = started.elapsed().as_secs_f64() * 1000.0;
                            let surface = self.preview_client.as_ref().and_then(|c| c.surface.as_ref());
                            self.preview.apply_seek(&r, surface, elapsed);
                            changed = true;
                        }
                    }
                }
                PreviewEvent::Eof => {
                    let code = match self.preview_client.as_mut() {
                        Some(c) => c.wait_exit_code(200),
                        None => None,
                    };
                    self.preview_client = None;
                    let had_pending = !self.preview_queue.is_empty();
                    self.preview_queue.clear();
                    self.preview.helper_pid = 0;
                    // A normal idle exit (code 0, no waiting request) keeps the
                    // last picture; a crash shows "Preview failed".
                    if self.preview.open && self.preview.state != "error" && (had_pending || code != Some(0)) {
                        self.preview.set_failure();
                        changed = true;
                    }
                    // A waiting helper command gets its error reply now.
                    if matches!(self.pending, Some(Pending::Preview { .. })) {
                        replied = true;
                    }
                    break;
                }
            }
        }
        // A helper command whose preview was closed while it waited still
        // gets its reply; the pane stays closed.
        if stale_reply && !self.preview.open && matches!(self.pending, Some(Pending::Preview { .. })) {
            replied = true;
        }
        (changed, replied)
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut App;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    match msg {
        WM_APP_BACKEND => {
            (*ptr).apply_backend();
            (*ptr).finish_pending(|app| app.paint_now());
            LRESULT(0)
        }
        WM_APP_SETTINGS => {
            (*ptr).on_settings_msg();
            (*ptr).finish_pending(|app| app.paint_now());
            LRESULT(0)
        }
        WM_APP_LIST => {
            let event = (*ptr).on_list_message();
            if event == ListEvent::Painted {
                window::paint_now(hwnd);
            }
            (*ptr).report_bench_cold();
            (*ptr).finish_pending(|app| app.paint_now());
            LRESULT(0)
        }
        WM_APP_ICONS => {
            (*ptr).on_icons_msg();
            LRESULT(0)
        }
        WM_APP_MENU => {
            (*ptr).on_menu_msg();
            LRESULT(0)
        }
        WM_APP_OPS => {
            (*ptr).on_ops_msg();
            window::paint_now(hwnd);
            (*ptr).finish_pending(|app| app.paint_now());
            LRESULT(0)
        }
        search::WM_APP_SEARCH => {
            (*ptr).on_search_msg();
            (*ptr).finish_pending(|app| app.paint_now());
            LRESULT(0)
        }
        search::WM_APP_INDEX => {
            let replied = (*ptr).on_index_msg();
            if replied {
                (*ptr).finish_pending(|app| app.paint_now());
            }
            LRESULT(0)
        }
        phase3::WM_APP_PHASE3 => {
            let mut helper_printed = false;
            loop {
                let next = { (*ptr).p3_rx.try_recv() };
                let Ok(js) = next else { break };
                (*ptr).apply_p3_reply(&js);
                write_stdout_line(&js);
                helper_printed = true;
            }
            let mut ui_any = false;
            loop {
                let next = { (*ptr).ui3_rx.try_recv() };
                let Ok(js) = next else { break };
                (*ptr).apply_p3_reply(&js);
                ui_any = true;
            }
            if ui_any {
                (*ptr).paint_now();
            }
            if ui_any || helper_printed {
                (*ptr).finish_pending(|app| app.paint_now());
            }
            LRESULT(0)
        }
        WM_APP_UPDATE => {
            let mut any = false;
            loop {
                let next = { (*ptr).update_rx.try_recv() };
                let Ok(js) = next else { break };
                (*ptr).apply_update_reply(&js);
                if !(*ptr).interactive {
                    write_stdout_line(&js);
                }
                any = true;
            }
            if any {
                (*ptr).paint_now();
            }
            LRESULT(0)
        }
        WM_APP_SHARE => {
            (*ptr).on_share_msg();
            window::paint_now(hwnd);
            LRESULT(0)
        }
        WM_APP_NETWORK => {
            (*ptr).on_network_done();
            (*ptr).paint_now();
            (*ptr).finish_pending(|app| app.paint_now());
            LRESULT(0)
        }
        WM_DROPFILES => {
            let hdrop = HDROP(wparam.0 as *mut core::ffi::c_void);
            (*ptr).on_drop_files(hdrop);
            DragFinish(hdrop);
            run_shell_queue(ptr, hwnd);
            (*ptr).finish_pending(|app| app.paint_now());
            LRESULT(0)
        }
        WM_APP_PREVIEW => {
            let (changed, replied) = (*ptr).on_preview_msg();
            if changed {
                (*ptr).paint_now();
            }
            if replied {
                (*ptr).finish_pending(|app| app.paint_now());
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == MENU_TIMER_ID as usize {
                (*ptr).on_menu_timer();
            } else if wparam.0 == SEARCH_TIMER_ID as usize {
                (*ptr).on_search_timer();
            } else if wparam.0 == THEME_TIMER_ID as usize {
                (*ptr).on_theme_timer();
            } else if wparam.0 == ADDRESS_TIMER_ID as usize {
                (*ptr).on_address_timer();
            } else if wparam.0 == SCHED_TIMER_ID as usize {
                (*ptr).scheduler_tick();
            } else if wparam.0 == OP_TIMER_ID as usize {
                (*ptr).on_op_timer();
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let (px, py) = lparam_xy(lparam);
            let dpi = (*ptr).dpi;
            (*ptr).on_rbutton_up(px as f32 * 96.0 / dpi, py as f32 * 96.0 / dpi);
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            (*ptr).on_setting_change();
            LRESULT(0)
        }
        WM_HOTKEY => {
            if wparam.0 == HOTKEY_ID as usize {
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(hwnd, windows::Win32::UI::WindowsAndMessaging::SW_SHOW);
                    let _ = windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(hwnd);
                }
            } else if wparam.0 == QUICK_FIND_HOTKEY_ID as usize {
                // Quick Find: show the window and focus the search box.
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(hwnd, windows::Win32::UI::WindowsAndMessaging::SW_SHOW);
                    let _ = windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(hwnd);
                }
                let pi = (*ptr).focused;
                (*ptr).focus_search(pi);
                (*ptr).paint_now();
            }
            LRESULT(0)
        }
        WM_APP_CMD => {
            loop {
                let next = { (*ptr).cmd_rx.try_recv() };
                let Ok(cmd) = next else { break };
                let reply = (*ptr).exec_helper(cmd);
                match reply {
                    HelperReply::None => {}
                    HelperReply::Status => {
                        (*ptr).paint_now();
                        let js = (*ptr).status_json();
                        write_stdout_line(&js);
                    }
                    HelperReply::Scroll => {
                        (*ptr).paint_now();
                        let js = (*ptr).scroll_json(0.0);
                        write_stdout_line(&js);
                    }
                    HelperReply::Pending => {}
                    HelperReply::PaintPending => {
                        (*ptr).paint_now();
                        let started = match (*ptr).pending.take() {
                            Some(Pending::Open { started }) => Some(started),
                            other => {
                                (*ptr).pending = other;
                                None
                            }
                        };
                        if let Some(t) = started {
                            let js = (*ptr).open_json(t.elapsed().as_secs_f64() * 1000.0);
                            write_stdout_line(&js);
                        }
                    }
                    HelperReply::Resize(w, h) => {
                        (*ptr).apply_helper_resize(w, h);
                        (*ptr).paint_now();
                        let js = (*ptr).status_json();
                        write_stdout_line(&js);
                    }
                    HelperReply::Preview { started, mode } => {
                        (*ptr).paint_now();
                        let js = (*ptr).preview.reply_json(started.elapsed().as_secs_f64() * 1000.0, mode);
                        write_stdout_line(&js);
                    }
                    HelperReply::Extract { started } => {
                        (*ptr).paint_now();
                        let js = (*ptr).extract_json(started.elapsed().as_secs_f64() * 1000.0);
                        write_stdout_line(&js);
                    }
                    HelperReply::ExtractBusy { started } => {
                        (*ptr).paint_now();
                        let js = (*ptr).extract_busy_json(started.elapsed().as_secs_f64() * 1000.0);
                        write_stdout_line(&js);
                    }
                }
            }
            LRESULT(0)
        }
        WM_APP_ARCHIVE => {
            (*ptr).on_archive_msg();
            window::paint_now(hwnd);
            run_shell_queue(ptr, hwnd);
            (*ptr).finish_pending(|app| app.paint_now());
            LRESULT(0)
        }
        WM_PAINT => {
            (*ptr).paint();
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_SIZE => {
            (*ptr).on_size(wparam.0, lparam);
            LRESULT(0)
        }
        WM_DPICHANGED => (*ptr).on_dpi_changed(wparam, lparam),
        WM_VSCROLL => {
            (*ptr).on_vscroll((wparam.0 & 0xFFFF) as u32);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32;
            (*ptr).on_wheel(delta);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (px, py) = lparam_xy(lparam);
            let dpi = (*ptr).dpi;
            let (x, y) = (px as f32 * 96.0 / dpi, py as f32 * 96.0 / dpi);
            (*ptr).set_hover(x, y);
            let capture = (*ptr).on_lbutton_down(x, y);
            if capture {
                let _ = SetCapture(hwnd);
            }
            run_shell_queue(ptr, hwnd);
            (*ptr).finish_pending(|app| app.paint_now());
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (px, py) = lparam_xy(lparam);
            let dpi = (*ptr).dpi;
            let (x, y) = (px as f32 * 96.0 / dpi, py as f32 * 96.0 / dpi);
            (*ptr).set_hover(x, y);
            window::track_mouse_leave(hwnd);
            if (*ptr).drag.is_some() || (*ptr).tab_press.is_some() || (*ptr).col_press.is_some() {
                (*ptr).on_mouse_move(x, y);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            (*ptr).clear_hover();
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let had = (*ptr).end_press();
            if had {
                let _ = ReleaseCapture();
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            (*ptr).on_capture_changed();
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            let (px, py) = lparam_xy(lparam);
            let dpi = (*ptr).dpi;
            (*ptr).on_lbutton_dblclk(px as f32 * 96.0 / dpi, py as f32 * 96.0 / dpi);
            run_shell_queue(ptr, hwnd);
            (*ptr).finish_pending(|app| app.paint_now());
            LRESULT(0)
        }
        WM_KEYDOWN | 0x0105 => {
            // 0x0105 = WM_SYSKEYDOWN: Windows sends F10 (and Alt+keys) there.
            let vk = wparam.0 as u32;
            let ctrl = key_down(VK_CONTROL.0 as i32);
            let shift = key_down(VK_SHIFT.0 as i32);
            let alt = key_down(VK_MENU.0 as i32);
            (*ptr).on_key_down(vk, ctrl, shift, alt);
            run_shell_queue(ptr, hwnd);
            LRESULT(0)
        }
        WM_CHAR => {
            let ctrl = key_down(VK_CONTROL.0 as i32);
            if let Some(c) = char::from_u32(wparam.0 as u32 & 0xFFFF) {
                (*ptr).on_char(c, ctrl);
            }
            run_shell_queue(ptr, hwnd);
            LRESULT(0)
        }
        WM_COPYDATA => {
            let cds = &*(lparam.0 as *const COPYDATASTRUCT);
            if cds.dwData == COPYDATA_MAGIC && !cds.lpData.is_null() && cds.cbData >= 2 {
                let units = std::slice::from_raw_parts(cds.lpData as *const u16, (cds.cbData as usize) / 2);
                let len = units.iter().position(|&c| c == 0).unwrap_or(units.len());
                let path = String::from_utf16_lossy(&units[..len]);
                if !path.is_empty() {
                    let _ = (*ptr).navigate_to((*ptr).focused, &path);
                }
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            if let Some(mut c) = (*ptr).preview_client.take() {
                c.shutdown();
            }
            (*ptr).preview.helper_pid = 0;
            unsafe {
                let _ = UnregisterHotKey(hwnd, HOTKEY_ID);
                let _ = UnregisterHotKey(hwnd, QUICK_FIND_HOTKEY_ID);
            }
            if (*ptr).interactive && (*ptr).settings.helper && !(*ptr).closing_for_update {
                if let Ok(exe) = std::env::current_exe() {
                    shellglue::spawn_helper(&exe);
                }
            }
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

impl App {
    // ---- Phase 3 interactive UI (D-103): panels, vault sidebar, scheduler --

    /// Queue a Phase 3 command for the UI worker (reply goes to `ui3_rx`).
    fn ui3_request(&self, cmd: P3Cmd) {
        let _ = self.ui3_cmd_tx.send(cmd);
    }

    /// Copy the vault state into the sidebar model and lay it out again.
    fn sync_sidebar_vault(&mut self) {
        self.sidebar.vault_on = self.ui3.vault.enabled;
        self.sidebar.vault_entries = self
            .ui3
            .vault
            .entries
            .iter()
            .map(|e| SidebarVaultEntry {
                id: e.id.clone(),
                label: ui3::base_name(&e.original).to_string(),
                detail: ui3::size_text(e.size),
            })
            .collect();
    }

    /// Path of the focused (or first selected) file of the focused pane.
    fn focused_file_path(&self) -> Option<String> {
        let pi = self.focused;
        let p = &self.panes[pi];
        if p.search.results.is_some() || self.archive_ref(pi).is_some() {
            return None;
        }
        if !matches!(p.list.load, LoadState::Ready | LoadState::Sorting) {
            return None;
        }
        let rows = self.selection_rows(pi);
        let row = rows.first().copied().or(p.list.focus)?;
        if row as usize >= p.list.arena.len() {
            return None;
        }
        let path = self.row_path(pi, row);
        if path.is_empty() { None } else { Some(path) }
    }

    fn selected_job_row(&self) -> Option<ui3::JobRow> {
        let p = self.ui3.panel.as_ref()?;
        self.ui3.jobs.jobs.get(p.sel).cloned()
    }

    fn selected_vault_row(&self) -> Option<ui3::VaultEntry> {
        let p = self.ui3.panel.as_ref()?;
        self.ui3.vault.entries.get(p.sel).cloned()
    }

    /// Selected paths of the focused pane; falls back to the focused row or
    /// the open folder so panels work without an explicit selection.
    fn panel_targets(&self) -> Vec<String> {
        let mut targets = self.selected_paths(self.focused);
        if targets.is_empty() {
            let t = self.menu_target();
            if !t.is_empty() {
                targets.push(t);
            }
        }
        targets
    }

    fn panel_input(&self, n: usize) -> String {
        self.ui3.panel.as_ref().and_then(|p| p.inputs.get(n)).map(|e| e.text().to_string()).unwrap_or_default()
    }

    fn refresh_tags_panel(&mut self, targets: &[String]) {
        let rows: Vec<(String, String)> = targets
            .iter()
            .map(|t| {
                let label = Path::new(t).file_name().and_then(|n| n.to_str()).map(str::to_string).unwrap_or_else(|| t.clone());
                let tags = extras::tags_for(&self.local_dir, t);
                let detail = if tags.is_empty() { "(no tags)".to_string() } else { tags.join(", ") };
                (label, detail)
            })
            .collect();
        if let Some(p) = self.ui3.panel.as_mut() {
            p.extra_rows = rows;
            p.sel = p.sel.min(p.extra_rows.len().saturating_sub(1));
            p.message = if p.extra_rows.is_empty() {
                "Select a file or folder first.".into()
            } else {
                format!("Tags for {} item(s).", p.extra_rows.len())
            };
        }
    }

    fn refresh_workspaces_panel(&mut self) {
        let list = extras::load_workspaces(&self.local_dir);
        let rows: Vec<(String, String)> = list
            .iter()
            .map(|w| {
                let tabs: usize = w.panes.iter().map(|p| p.tabs.len()).sum();
                (w.name.clone(), format!("{} pane(s), {} tab(s)", w.panes.len(), tabs))
            })
            .collect();
        if let Some(p) = self.ui3.panel.as_mut() {
            p.extra_rows = rows;
            p.sel = p.sel.min(p.extra_rows.len().saturating_sub(1));
            p.message = if p.extra_rows.is_empty() {
                "No saved workspaces yet. Enter a name and click Save.".into()
            } else {
                format!("{} workspace(s).", p.extra_rows.len())
            };
        }
    }

    fn refresh_shelf_panel(&mut self) {
        let items = extras::load_shelf(&self.local_dir);
        let rows: Vec<(String, String)> = items
            .iter()
            .map(|path| {
                let label = Path::new(path).file_name().and_then(|n| n.to_str()).map(str::to_string).unwrap_or_else(|| path.clone());
                (label, path.clone())
            })
            .collect();
        if let Some(p) = self.ui3.panel.as_mut() {
            p.extra_rows = rows;
            p.sel = p.sel.min(p.extra_rows.len().saturating_sub(1));
            p.message = if p.extra_rows.is_empty() {
                "The Shelf is empty. Select files and click 'Add selected'.".into()
            } else {
                format!("{} item(s) on the Shelf.", p.extra_rows.len())
            };
        }
    }

    fn zipedit_target(&self) -> String {
        if let Some(a) = self.archive_ref(self.focused) {
            return a.archive;
        }
        let target = self.menu_target();
        if target.to_ascii_lowercase().ends_with(".zip") && Path::new(&target).is_file() {
            return target;
        }
        String::new()
    }

    fn refresh_zipedit_panel(&mut self) {
        let archive = self.ui3.panel.as_ref().map(|p| p.extra_path.clone()).unwrap_or_default();
        let (rows, msg) = if archive.is_empty() {
            (Vec::new(), "Open a ZIP archive or select a .zip file first.".to_string())
        } else {
            match tools::zip_entries(Path::new(&archive)) {
                Ok(list) => {
                    let n = list.len();
                    let rows: Vec<(String, String)> = list
                        .into_iter()
                        .map(|e| {
                            let label = e.trim_end_matches('/').to_string();
                            let label = if label.is_empty() { e.clone() } else { label };
                            (label, e)
                        })
                        .collect();
                    (rows, format!("{n} entry(s) in the archive."))
                }
                Err(e) => (Vec::new(), format!("ZIP edit: {e}")),
            }
        };
        if let Some(p) = self.ui3.panel.as_mut() {
            p.extra_rows = rows;
            p.sel = p.sel.min(p.extra_rows.len().saturating_sub(1));
            p.message = msg;
        }
    }

    fn open_groupby_panel(&mut self, by: &str) {
        let mut panel = Panel::new(PanelKind::GroupBy);
        panel.extra_mode = "type".into();
        self.ui3.panel = Some(panel);
        self.refresh_groupby_rows(by);
    }

    fn refresh_groupby_rows(&mut self, by: &str) {
        let by = match by.trim().to_ascii_lowercase().as_str() {
            "date" => "date",
            "size" => "size",
            "name" | "letter" | "first-letter" => "name",
            _ => "type",
        };
        let mut inputs = Vec::new();
        {
            let p = &self.panes[self.focused];
            if p.search.results.is_none() {
                let arena = &p.list.arena;
                for &ri in arena.order() {
                    let m = arena.meta(ri as usize);
                    inputs.push(extras::GroupInput {
                        name: arena.name(ri as usize).to_string(),
                        is_dir: m.is_dir(),
                        size: m.size,
                        mtime: m.mtime,
                    });
                }
            }
        }
        let groups = extras::group_entries(&inputs, by);
        let rows: Vec<(String, String)> = groups
            .iter()
            .map(|(label, count, bytes)| (label.clone(), format!("{count} item(s) \u{00B7} {}", ui3::size_text(*bytes))))
            .collect();
        if let Some(p) = self.ui3.panel.as_mut() {
            p.extra_mode = by.to_string();
            p.message = format!("{} item(s) in {} group(s), by {by}.", inputs.len(), rows.len());
            p.extra_rows = rows;
            p.sel = 0;
        }
    }

    fn cmd_tag(&mut self, rest: &str) {
        let mut it = rest.trim().splitn(2, char::is_whitespace);
        let op = it.next().unwrap_or("").to_ascii_lowercase();
        let arg = it.next().unwrap_or("").trim();
        let targets = self.panel_targets();
        if targets.is_empty() {
            self.finish_extra("Select a file or folder first.".into());
            return;
        }
        let tags: Vec<String> = arg
            .split(|c| c == ',' || c == ';')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let mut err = None;
        let mut last = Vec::new();
        for t in &targets {
            match op.as_str() {
                "add" | "set" => match extras::add_tags(&self.local_dir, t, &tags) {
                    Ok(v) => last = v,
                    Err(e) => err = Some(e),
                },
                "remove" | "rm" | "del" | "delete" => match extras::remove_tags(&self.local_dir, t, &tags) {
                    Ok(v) => last = v,
                    Err(e) => err = Some(e),
                },
                "clear" => {
                    if let Err(e) = extras::clear_tags(&self.local_dir, t) {
                        err = Some(e);
                    }
                    last = Vec::new();
                }
                _ => last = extras::tags_for(&self.local_dir, t),
            }
        }
        let msg = if let Some(e) = err {
            format!("Tag: {e}")
        } else {
            match op.as_str() {
                "add" | "set" => format!("Tagged {} item(s): {}", targets.len(), tags.join(", ")),
                "remove" | "rm" | "del" | "delete" => format!("Removed tags from {} item(s).", targets.len()),
                "clear" => format!("Cleared tags on {} item(s).", targets.len()),
                _ => format!("Tags for {}: {}", targets.len(), if last.is_empty() { "(none)".to_string() } else { last.join(", ") }),
            }
        };
        if self.ui3.panel_kind() == Some(PanelKind::Tags) {
            self.refresh_tags_panel(&targets);
            self.set_panel_message(&msg);
        }
        self.finish_extra(msg);
    }

    fn cmd_shelf(&mut self, rest: &str) -> bool {
        let mut it = rest.trim().splitn(2, char::is_whitespace);
        let op = it.next().unwrap_or("").to_ascii_lowercase();
        let arg = it.next().unwrap_or("").trim();
        match op.as_str() {
            "add" => {
                let paths = self.selected_paths(self.focused);
                if paths.is_empty() {
                    self.finish_extra("Select one or more items first.".into());
                } else {
                    let mut items = extras::load_shelf(&self.local_dir);
                    let before = items.len();
                    for path in paths {
                        if !items.iter().any(|x| x.eq_ignore_ascii_case(&path)) {
                            items.push(path);
                        }
                    }
                    let added = items.len() - before;
                    let msg = match extras::save_shelf(&self.local_dir, &items) {
                        Ok(()) => format!("Added {added} item(s) to the Shelf."),
                        Err(e) => format!("Shelf: {e}"),
                    };
                    self.refresh_shelf_panel();
                    self.finish_extra(msg);
                }
                false
            }
            "remove" | "rm" => {
                let mut items = extras::load_shelf(&self.local_dir);
                let idx = arg.parse::<usize>().ok().and_then(|n| if n >= 1 && n <= items.len() { Some(n - 1) } else { None });
                if let Some(i) = idx {
                    items.remove(i);
                    let _ = extras::save_shelf(&self.local_dir, &items);
                    self.refresh_shelf_panel();
                    self.finish_extra("Removed the item from the Shelf.".into());
                } else {
                    self.finish_extra("Shelf: give an item number from 1.".into());
                }
                false
            }
            "clear" => {
                let _ = extras::save_shelf(&self.local_dir, &[]);
                self.refresh_shelf_panel();
                self.finish_extra("The Shelf is empty.".into());
                false
            }
            "copy" | "move" | "paste" => {
                let items = extras::load_shelf(&self.local_dir);
                let dest = self.panes[self.focused].list.folder.clone().unwrap_or_default();
                if items.is_empty() {
                    self.finish_extra("The Shelf is empty.".into());
                    false
                } else if dest.is_empty() || self.archive_ref(self.focused).is_some() {
                    self.finish_extra("Open a normal folder to copy or move Shelf items.".into());
                    false
                } else {
                    let cut = op == "move";
                    let started = self.begin_transfer(items, dest, cut, true);
                    if !started && self.pending_conflict.is_none() {
                        self.finish_extra("The file action could not start.".into());
                    }
                    started
                }
            }
            _ => {
                let mut wait = false;
                self.open_panel(PanelKind::Shelf, &mut wait);
                false
            }
        }
    }

    fn capture_workspace(&self, name: &str) -> Result<extras::Workspace, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Enter a workspace name.".into());
        }
        let mut panes = Vec::new();
        for p in &self.panes {
            let tabs: Vec<extras::WsTab> = p
                .tabs
                .tabs
                .iter()
                .filter_map(|t| {
                    t.folder.as_ref().map(|f| extras::WsTab { folder: f.clone(), title: t.title.clone().unwrap_or_default() })
                })
                .collect();
            let active = p.tabs.active.min(tabs.len().saturating_sub(1));
            let at = p.tabs.active();
            panes.push(extras::WsPane {
                tabs,
                active,
                view: view_mode_name(p.view).to_string(),
                sort_key: sort_name(at.sort.key).to_string(),
                sort_desc: at.sort.descending,
            });
        }
        Ok(extras::Workspace { name: name.to_string(), panes, focused: self.focused })
    }

    fn apply_workspace(&mut self, ws: &extras::Workspace) {
        if ws.panes.len() > 1 && self.panes.len() == 1 {
            self.save_active_tab(self.focused);
            self.set_dual(true);
        }
        let n = ws.panes.len().min(self.panes.len());
        for i in 0..n {
            let wp = &ws.panes[i];
            let key = parse_sort_key(&wp.sort_key);
            let sort = SortSpec { key, descending: wp.sort_desc, folders_first: true };
            let tabs: Vec<Tab> = wp
                .tabs
                .iter()
                .filter(|t| !t.folder.trim().is_empty())
                .map(|t| {
                    let mut tab = Tab::new(Some(t.folder.clone()), sort);
                    if !t.title.trim().is_empty() {
                        tab.title = Some(t.title.clone());
                    }
                    tab
                })
                .collect();
            if tabs.is_empty() {
                continue;
            }
            let active = wp.active.min(tabs.len() - 1);
            let view = parse_view(&wp.view).unwrap_or(ViewMode::Details);
            let (folder, elapsed) = {
                let p = &mut self.panes[i];
                p.tabs = Tabs { tabs, active };
                if p.view != view {
                    p.view = view;
                    p.miller.clear();
                    p.miller_active = 0;
                }
                p.list.sort = sort;
                (p.tabs.active().folder.clone().unwrap_or_default(), true)
            };
            if elapsed {
                let _ = self.navigate_to(i, &folder);
            }
        }
        self.focused = ws.focused.min(self.panes.len().saturating_sub(1));
        self.invalidate();
    }

    fn cmd_workspace(&mut self, rest: &str) {
        let mut it = rest.trim().splitn(2, char::is_whitespace);
        let op = it.next().unwrap_or("").to_ascii_lowercase();
        let arg = it.next().unwrap_or("").trim();
        match op.as_str() {
            "save" => {
                let msg = match self.capture_workspace(arg).and_then(|ws| extras::save_workspace(&self.local_dir, &ws)) {
                    Ok(()) => format!("Saved workspace {}.", arg),
                    Err(e) => format!("Workspace: {e}"),
                };
                self.refresh_workspaces_panel();
                if self.ui3.panel_kind() == Some(PanelKind::Workspaces) {
                    self.set_panel_message(&msg);
                }
                self.finish_extra(msg);
            }
            "open" | "load" => {
                let list = extras::load_workspaces(&self.local_dir);
                if let Some(ws) = list.iter().find(|w| w.name.eq_ignore_ascii_case(arg)).cloned() {
                    self.apply_workspace(&ws);
                    self.finish_extra(format!("Opened workspace {}.", ws.name));
                } else {
                    self.finish_extra(format!("Workspace not found: {arg}"));
                }
            }
            "delete" | "del" | "rm" => {
                let msg = match extras::delete_workspace(&self.local_dir, arg) {
                    Ok(true) => format!("Deleted workspace {arg}."),
                    Ok(false) => format!("Workspace not found: {arg}"),
                    Err(e) => format!("Workspace: {e}"),
                };
                self.refresh_workspaces_panel();
                self.finish_extra(msg);
            }
            _ => {
                let mut wait = false;
                self.open_panel(PanelKind::Workspaces, &mut wait);
                if self.ui3.panel_kind() == Some(PanelKind::Workspaces) {
                    let first = self.ui3.panel.as_ref().and_then(|p| p.extra_rows.first()).map(|r| r.0.clone()).unwrap_or_default();
                    self.set_panel_message(&format!("Workspaces ({})", if first.is_empty() { "none saved".to_string() } else { format!("first: {first}") }));
                }
            }
        }
    }

    fn run_convert(&self, src: &str, dest: &str, fmt: &str) -> (String, Option<String>) {
        let src = src.trim();
        if src.is_empty() {
            return ("Convert: enter a source file.".into(), None);
        }
        let fmt = fmt.trim().trim_start_matches('.').to_ascii_lowercase();
        if fmt.is_empty() {
            return ("Convert: enter an output format.".into(), None);
        }
        let source = Path::new(src);
        let dest_path = if dest.trim().is_empty() {
            extras::default_converted_dest(source, &fmt)
        } else {
            Path::new(dest.trim()).to_path_buf()
        };
        match extras::convert_file(source, &dest_path, &fmt) {
            Ok(msg) => (format!("Converted: {msg}"), Some(dest_path.to_string_lossy().into_owned())),
            Err(e) => (format!("Convert: {e}"), None),
        }
    }

    fn cmd_convert(&mut self, rest: &str) {
        let parts: Vec<&str> = rest.split('|').collect();
        let (src, dest, fmt) = match parts.len() {
            0 | 1 => (String::new(), String::new(), String::new()),
            2 => (parts[0].to_string(), String::new(), parts[1].to_string()),
            _ => (parts[0].to_string(), parts[1].to_string(), parts[2].to_string()),
        };
        let (msg, out) = self.run_convert(&src, &dest, &fmt);
        if self.ui3.panel_kind() == Some(PanelKind::Convert) {
            if let Some(p) = self.ui3.panel.as_mut() {
                p.extra_rows = out.map(|path| vec![("Output".to_string(), path)]).unwrap_or_default();
            }
            self.set_panel_message(&msg);
        }
        if msg.starts_with("Converted:") && self.interactive {
            let _ = self.refresh(self.focused);
        }
        self.finish_extra(msg);
    }

    fn cmd_zipedit(&mut self, rest: &str) {
        let mut it = rest.trim().splitn(2, char::is_whitespace);
        let op = it.next().unwrap_or("").to_ascii_lowercase();
        let arg = it.next().unwrap_or("").trim();
        let parts: Vec<&str> = arg.split('|').collect();
        let msg = match op.as_str() {
            "add" => {
                if parts.len() < 2 || parts[0].trim().is_empty() || parts[1].trim().is_empty() {
                    "ZIPEDIT add: use ZIPEDIT add <archive.zip>|<local path>|<entry name>".to_string()
                } else {
                    let entry = parts.get(2).map(|s| s.trim()).filter(|s| !s.is_empty());
                    match extras::zip_add(Path::new(parts[0].trim()), Path::new(parts[1].trim()), entry) {
                        Ok(m) => m,
                        Err(e) => format!("ZIP edit: {e}"),
                    }
                }
            }
            "del" | "delete" | "remove" | "rm" => {
                if parts.len() < 2 || parts[0].trim().is_empty() {
                    "ZIPEDIT del: use ZIPEDIT del <archive.zip>|<entry name>[|<entry name>...]".to_string()
                } else {
                    let entries: Vec<String> = parts[1..].iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                    match extras::zip_delete(Path::new(parts[0].trim()), &entries) {
                        Ok(m) => m,
                        Err(e) => format!("ZIP edit: {e}"),
                    }
                }
            }
            _ => {
                let mut wait = false;
                self.open_panel(PanelKind::ZipEdit, &mut wait);
                "ZIP editor".to_string()
            }
        };
        if self.ui3.panel_kind() == Some(PanelKind::ZipEdit) {
            self.refresh_zipedit_panel();
            self.set_panel_message(&msg);
        }
        if (op == "add" || op == "del" || op == "delete" || op == "remove" || op == "rm") && self.interactive {
            let _ = self.refresh(self.focused);
        }
        self.finish_extra(msg);
    }

    fn cmd_unc(&mut self, rest: &str) {
        if rest.trim().is_empty() {
            let mut wait = false;
            self.open_panel(PanelKind::Unc, &mut wait);
            self.finish_extra("UNC credentials panel".into());
            return;
        }
        let parts: Vec<&str> = rest.split('|').collect();
        let share = parts.first().copied().unwrap_or("");
        let user = parts.get(1).copied().unwrap_or("");
        let pass = parts.get(2).copied().unwrap_or("");
        let msg = match extras::connect_unc(share, user, pass) {
            Ok(remote) => format!("Connected to {remote}."),
            Err(e) => format!("UNC: {e}"),
        };
        if self.ui3.panel_kind() == Some(PanelKind::Unc) {
            self.set_panel_message(&msg);
        }
        self.finish_extra(msg);
    }

    fn finish_extra(&mut self, msg: String) {
        self.notice = Some(msg);
        self.update_metrics();
        self.invalidate();
    }

    fn set_panel_message(&mut self, msg: &str) {
        if let Some(p) = self.ui3.panel.as_mut() {
            p.message = msg.to_string();
        }
    }

    /// Open one of the Phase 3 panels; `wait` is set when a background
    /// request must finish before the helper reply is complete.
    /// True while a modal dialog (Conflict or Progress) owns the overlay.
    fn modal_panel_open(&self) -> bool {
        matches!(self.ui3.panel_kind(), Some(PanelKind::Conflict | PanelKind::Progress))
    }

    fn open_panel(&mut self, kind: PanelKind, wait: &mut bool) {
        if self.modal_panel_open() {
            self.invalidate();
            return;
        }
        match kind {
            PanelKind::Versions => {
                let path = self.focused_file_path().unwrap_or_default();
                let mut panel = Panel::new(PanelKind::Versions);
                panel.versions_path = path.clone();
                self.ui3.versions = ui3::VersionsInfo::default();
                if path.is_empty() {
                    panel.message = "Select a file to see its versions.".into();
                } else {
                    panel.message = "Reading versions...".into();
                    self.ui3_request(P3Cmd::Versions(path));
                    *wait = true;
                }
                self.ui3.panel = Some(panel);
            }
            PanelKind::Jobs => {
                let source = self.panes[self.focused].list.folder.clone().unwrap_or_default();
                self.ui3.panel = Some(Panel::jobs("", &source, ""));
                self.ui3_request(P3Cmd::Jobs);
                *wait = true;
            }
            PanelKind::Vault => {
                self.ui3.panel = Some(Panel::new(PanelKind::Vault));
                self.ui3_request(P3Cmd::VaultStatus);
                *wait = true;
            }
            PanelKind::Content => {
                self.ui3.panel = Some(Panel::new(PanelKind::Content));
                self.ui3_request(P3Cmd::ContentStatus);
                *wait = true;
            }
            PanelKind::Rename => {
                self.open_rename_panel(wait);
            }
            PanelKind::Updates => {
                // A downloaded installer from an earlier run is still ready.
                if !self.ui3.update.loaded && self.ui3.update.status == "idle" {
                    if let Some((ver, path)) = update::ready_installer(&self.local_dir) {
                        self.ui3.update.loaded = true;
                        self.ui3.update.status = "ready".into();
                        self.ui3.update.version = ver;
                        self.ui3.update.path = Some(path.to_string_lossy().into_owned());
                    }
                }
                let mut panel = Panel::new(PanelKind::Updates);
                if self.ui3.update.status == "idle" {
                    panel.message = "Click 'Check now' to look for a new version.".into();
                }
                self.ui3.panel = Some(panel);
                self.sync_sidebar_update();
            }
            PanelKind::Settings => {
                self.ui3.panel = Some(Panel::new(PanelKind::Settings));
                self.refresh_settings_panel();
            }
            PanelKind::RecycleBin => {
                let entries = coredir_fs::recycle::list_bin();
                let n = entries.len();
                self.ui3.bin_entries = entries;
                let mut panel = Panel::new(PanelKind::RecycleBin);
                panel.message = if n == 0 {
                    "The Recycle Bin is empty.".into()
                } else {
                    format!("{n} item(s) in the Recycle Bin.")
                };
                self.ui3.panel = Some(panel);
            }
            PanelKind::Home => {
                self.rebuild_home_rows();
                let n = self.ui3.home_rows.len();
                let mut panel = Panel::new(PanelKind::Home);
                panel.message = format!("{n} folder(s). Select one and click Open.");
                self.ui3.panel = Some(panel);
            }
            PanelKind::MapNetwork => {
                let mut panel = Panel::new(PanelKind::MapNetwork);
                panel.inputs = vec![TextEdit::new(""), TextEdit::new(""), TextEdit::new(""), TextEdit::new("")];
                panel.focus_row = Some(0);
                self.ui3.panel = Some(panel);
            }
            PanelKind::ControlPanel => {
                self.ui3.panel = Some(Panel::new(PanelKind::ControlPanel));
            }
            PanelKind::Properties => {
                let mut panel = Panel::new(PanelKind::Properties);
                if self.block_in_archive(self.focused, "Properties") {
                    panel.message = "Properties are not available inside an archive.".into();
                } else {
                    let target = self.menu_target();
                    if target.is_empty() {
                        panel.message = "Select a file or folder to see its properties.".into();
                    } else {
                        panel.prop_path = target.clone();
                        panel.prop_rows = properties_rows(&target);
                        let tags = extras::tags_for(&self.local_dir, &target);
                        if !tags.is_empty() {
                            panel.prop_rows.push(("Tags".into(), tags.join(", ")));
                        }
                        panel.message = "Read-only view. Use Windows Properties for the full system dialog.".into();
                    }
                }
                self.ui3.panel = Some(panel);
            }
            PanelKind::Tags => {
                let targets = self.panel_targets();
                let mut panel = Panel::new(PanelKind::Tags);
                panel.inputs = vec![TextEdit::new("")];
                panel.focus_row = Some(0);
                self.ui3.panel = Some(panel);
                self.refresh_tags_panel(&targets);
                if targets.is_empty() {
                    self.set_panel_message("Select a file or folder first.");
                }
            }
            PanelKind::Workspaces => {
                let mut panel = Panel::new(PanelKind::Workspaces);
                panel.inputs = vec![TextEdit::new("")];
                panel.focus_row = Some(0);
                self.ui3.panel = Some(panel);
                self.refresh_workspaces_panel();
            }
            PanelKind::Shelf => {
                self.ui3.panel = Some(Panel::new(PanelKind::Shelf));
                self.refresh_shelf_panel();
            }
            PanelKind::Convert => {
                let mut panel = Panel::new(PanelKind::Convert);
                let target = self.menu_target();
                let src = if Path::new(&target).is_file() { target } else { String::new() };
                panel.inputs = vec![TextEdit::new(&src), TextEdit::new(""), TextEdit::new("")];
                panel.focus_row = Some(0);
                panel.message = format!("Built-in formats: {}", extras::supported_formats().join(", "));
                self.ui3.panel = Some(panel);
            }
            PanelKind::GroupBy => {
                self.open_groupby_panel("");
            }
            PanelKind::ZipEdit => {
                let archive = self.zipedit_target();
                let mut panel = Panel::new(PanelKind::ZipEdit);
                panel.extra_path = archive;
                panel.inputs = vec![TextEdit::new(""), TextEdit::new("")];
                panel.focus_row = Some(0);
                self.ui3.panel = Some(panel);
                self.refresh_zipedit_panel();
            }
            PanelKind::Network => {
                let mut panel = Panel::new(PanelKind::Network);
                panel.message = "Listing network items...".into();
                let (tx, rx) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    let _ = tx.send(extras::network_tree());
                });
                let rows = rx.recv_timeout(std::time::Duration::from_millis(1500)).unwrap_or_default();
                panel.extra_rows = rows;
                panel.message = if panel.extra_rows.is_empty() {
                    "No network shares found (or the network did not answer in time).".into()
                } else {
                    format!("{} network item(s). Select one and click Open.", panel.extra_rows.len())
                };
                self.ui3.panel = Some(panel);
            }
            PanelKind::Unc => {
                let mut panel = Panel::new(PanelKind::Unc);
                panel.inputs = vec![TextEdit::new(""), TextEdit::new(""), TextEdit::new("")];
                panel.focus_row = Some(0);
                self.ui3.panel = Some(panel);
            }
            PanelKind::ShellFolders => {
                let mut panel = Panel::new(PanelKind::ShellFolders);
                panel.extra_rows = extras::shell_namespaces().into_iter().map(|(label, target, mode)| (label.to_string(), format!("{target} ({mode})"))).collect();
                panel.message = format!("{} shell folder(s).", panel.extra_rows.len());
                self.ui3.panel = Some(panel);
            }
            PanelKind::Conflict | PanelKind::Progress => {}
        }
        self.invalidate();
    }

    /// Read the user's Recycle Bin again and keep the panel selection valid.
    fn reload_bin_panel(&mut self) {
        let entries = coredir_fs::recycle::list_bin();
        self.ui3.bin_entries = entries;
        let n = self.ui3.bin_entries.len();
        if let Some(p) = self.ui3.panel.as_mut() {
            if p.kind == PanelKind::RecycleBin {
                let max = n.saturating_sub(1);
                if p.sel > max {
                    p.sel = max;
                }
                p.confirm = None;
            }
        }
    }

    /// Fill the Home panel rows: Quick Access pins, then recent folders.
    fn rebuild_home_rows(&mut self) {
        let mut rows: Vec<(String, String, String)> = Vec::new();
        let mut seen: Vec<String> = Vec::new();
        for p in self.sidebar.all_pins() {
            if p.path.is_empty() {
                continue;
            }
            rows.push((p.label, "Quick Access".into(), p.path.clone()));
            seen.push(p.path.to_lowercase());
        }
        let recent = self.recent.folders.clone();
        for f in recent {
            if rows.len() >= 20 {
                break;
            }
            if seen.iter().any(|x| *x == f.to_lowercase()) {
                continue;
            }
            seen.push(f.to_lowercase());
            rows.push((f.clone(), "Recent".into(), f));
        }
        self.ui3.home_rows = rows;
    }

    /// Save the recent-folder list to `<local>/recent.txt`.
    fn save_recent(&self) {
        let _ = std::fs::create_dir_all(&self.local_dir);
        let _ = std::fs::write(self.local_dir.join("recent.txt"), self.recent.folders.join("\n"));
    }

    /// Fill the Settings panel rows from the live settings.
    fn refresh_settings_panel(&mut self) {
        let onoff = |b: bool| if b { "On".to_string() } else { "Off".to_string() };
        let theme = match self.settings.theme {
            ThemeSetting::System => "System (follows Windows)",
            ThemeSetting::Light => "Light",
            ThemeSetting::Dark => "Dark",
        };
        let view = match self.settings.view {
            ViewSetting::Details => "Details",
            ViewSetting::List => "List",
            ViewSetting::Tiles => "Tiles",
            ViewSetting::Grid => "Grid (icons)",
            ViewSetting::Columns => "Miller columns",
        };
        let path = self
            .roaming_dir
            .as_ref()
            .map(|d| d.join("settings.toml").to_string_lossy().to_string())
            .unwrap_or_else(|| "settings.toml".into());
        let rows = vec![
            ("Theme".to_string(), theme.to_string()),
            ("Default view".to_string(), view.to_string()),
            ("Folders first".to_string(), onoff(self.settings.folders_first)),
            ("Hidden and system items".to_string(), if self.settings.show_hidden { "Shown".into() } else { "Hidden".into() }),
            ("Verify copies".to_string(), onoff(self.settings.verify_copy)),
            ("Warm helper after close".to_string(), onoff(self.settings.helper)),
            ("Content search".to_string(), onoff(self.settings.content_search)),
            ("Settings file".to_string(), path),
        ];
        if let Some(p) = self.ui3.panel.as_mut() {
            if p.kind == PanelKind::Settings {
                p.settings_rows = rows;
            }
        }
    }

    /// Hotkey entry (F9 Versions, F10 Jobs, F11 Content settings): opens the
    /// panel, or closes it when the same panel is already open.
    fn panel_hotkey(&mut self, kind: PanelKind) {
        if self.modal_panel_open() {
            return;
        }
        if self.ui3.panel_kind() == Some(kind) {
            self.ui3.close_panel();
            self.invalidate();
            return;
        }
        let mut wait = false;
        self.open_panel(kind, &mut wait);
    }

    /// Mouse click while an overlay panel is open.
    fn panel_handle_click(&mut self, x: f32, y: f32) {
        let Some(view) = self.ui3.build_view() else { return };
        let rects = ui3::panel_rects(&view, self.view_w, self.view_h);
        if !rects.panel.contains(x, y) {
            if matches!(view.kind, PanelKind::Progress | PanelKind::Conflict) {
                return;
            }
            self.ui3.close_panel();
            self.invalidate();
            return;
        }
        if let Some(i) = rects.buttons.iter().position(|b| b.contains(x, y)) {
            let _ = self.panel_activate(i);
            return;
        }
        if let Some(i) = rects.inputs.iter().position(|r| r.contains(x, y)) {
            if let Some(p) = self.ui3.panel.as_mut() {
                p.focus_row = Some(i);
                p.confirm = None;
            }
            self.invalidate();
            return;
        }
        if let Some(i) = rects.rows.iter().position(|r| r.contains(x, y)) {
            let kind = view.kind;
            let selectable = match kind {
                PanelKind::Versions => self.ui3.versions.loaded && !self.ui3.versions.rows.is_empty(),
                PanelKind::Jobs => self.ui3.jobs.loaded && !self.ui3.jobs.jobs.is_empty(),
                PanelKind::Vault => !self.ui3.vault.entries.is_empty(),
                PanelKind::Content => false,
                PanelKind::Updates => false,
                PanelKind::Rename => false,
                PanelKind::Settings => false,
                PanelKind::Conflict => false,
                PanelKind::Progress => false,
                PanelKind::RecycleBin => !self.ui3.bin_entries.is_empty(),
                PanelKind::Home => !self.ui3.home_rows.is_empty(),
                PanelKind::MapNetwork => false,
                PanelKind::ControlPanel => true,
                PanelKind::Properties => false,
                PanelKind::Tags | PanelKind::Workspaces | PanelKind::Shelf | PanelKind::GroupBy | PanelKind::ZipEdit | PanelKind::Network | PanelKind::ShellFolders => {
                    self.ui3.panel.as_ref().map_or(false, |p| !p.extra_rows.is_empty())
                }
                PanelKind::Convert | PanelKind::Unc => false,
            };
            let row_idx = rects.first_row + i;
            if selectable && row_idx < view.rows.len() && !view.rows[row_idx].header {
                if let Some(p) = self.ui3.panel.as_mut() {
                    p.sel = row_idx;
                    p.confirm = None;
                }
            }
            self.invalidate();
        }
    }

    /// Run a panel button action (mouse click, Enter, helper `PANELCLICK`).
    /// Returns true when an async request now completes the helper reply.
    fn panel_activate(&mut self, idx: usize) -> bool {
        let Some(kind) = self.ui3.panel_kind() else { return false };
        let mut wait = false;
        match kind {
            PanelKind::Versions => {
                let path = self.ui3.panel.as_ref().map(|p| p.versions_path.clone()).unwrap_or_default();
                let sel = self.ui3.panel.as_ref().map(|p| p.sel).unwrap_or(0);
                let ver = self.ui3.versions.rows.get(sel).cloned();
                match idx {
                    0 => {
                        if let Some(v) = ver {
                            self.ui3_request(P3Cmd::VersionRestore(path, v.id));
                            self.set_panel_message("Restoring version...");
                            wait = true;
                        } else {
                            self.set_panel_message("Select a version first.");
                        }
                    }
                    1 => {
                        if let Some(v) = ver {
                            self.ui3_request(P3Cmd::VersionCompare(path, v.id));
                            self.set_panel_message("Making comparison copy...");
                            wait = true;
                        } else {
                            self.set_panel_message("Select a version first.");
                        }
                    }
                    2 => {
                        if !path.is_empty() {
                            self.ui3_request(P3Cmd::VersionSave(path));
                            self.set_panel_message("Saving a version...");
                            wait = true;
                        }
                    }
                    3 => {
                        let (folder, special) = {
                            let p = &self.panes[self.focused];
                            (
                                p.list.folder.clone().unwrap_or_default(),
                                p.search.results.is_some() || self.archive_ref(self.focused).is_some(),
                            )
                        };
                        if folder.is_empty() || special {
                            self.set_panel_message("Open a folder to watch for versions.");
                        } else {
                            self.ui3_request(P3Cmd::VersionWatch(folder));
                            self.set_panel_message("Watching folder...");
                            wait = true;
                        }
                    }
                    _ => self.ui3.close_panel(),
                }
            }
            PanelKind::Jobs => match idx {
                0 => {
                    let Some(p) = self.ui3.panel.as_ref() else { return false };
                    let name = p.inputs.first().map(|e| e.text().trim().to_string()).unwrap_or_default();
                    let source = p.inputs.get(1).map(|e| e.text().trim().to_string()).unwrap_or_default();
                    let target = p.inputs.get(2).map(|e| e.text().trim().to_string()).unwrap_or_default();
                    let kind = ui3::JOB_KINDS[p.kind_sel.min(2)].to_string();
                    if name.is_empty() || source.is_empty() || target.is_empty() {
                        self.set_panel_message("Name, source and target are required.");
                    } else if !Path::new(&source).is_dir() {
                        self.set_panel_message("Source folder not found.");
                    } else {
                        self.ui3_request(P3Cmd::JobSave { kind, source, target, name, schedule: "off".into() });
                        self.set_panel_message("Saving job...");
                        wait = true;
                    }
                }
                1 => {
                    if let Some(p) = self.ui3.panel.as_mut() {
                        p.kind_sel = (p.kind_sel + 1) % 3;
                        p.confirm = None;
                    }
                }
                2 | 3 => {
                    if let Some(j) = self.selected_job_row() {
                        let mut flags = Vec::new();
                        if idx == 3 {
                            flags.push("dry".to_string());
                        } else {
                            let armed = self.ui3.panel.as_ref().and_then(|p| p.confirm.clone());
                            if armed.as_deref() == Some(format!("allow:{}", j.id).as_str()) {
                                flags.push("allow".to_string());
                            }
                        }
                        self.ui3_request(P3Cmd::JobRun { id: j.id, flags });
                        self.set_panel_message(if idx == 3 { "Dry run..." } else { "Running job..." });
                        wait = true;
                    } else {
                        self.set_panel_message("Select a job first.");
                    }
                }
                4 => {
                    if let Some(j) = self.selected_job_row() {
                        self.ui3_request(P3Cmd::JobDelete(j.id));
                        self.set_panel_message("Deleting job...");
                        wait = true;
                    } else {
                        self.set_panel_message("Select a job first.");
                    }
                }
                5 => {
                    if let Some(j) = self.selected_job_row() {
                        let next = coredir_jobs::schedule::next_schedule(&j.schedule);
                        self.ui3_request(P3Cmd::JobSched(j.id, next));
                        self.set_panel_message("Saving schedule...");
                        wait = true;
                    } else {
                        self.set_panel_message("Select a job first.");
                    }
                }
                _ => self.ui3.close_panel(),
            },
            PanelKind::Vault => match idx {
                0 => {
                    let on = !self.ui3.vault.enabled;
                    self.ui3_request(P3Cmd::VaultOn(on));
                    self.set_panel_message("Updating the Delete Vault...");
                    wait = true;
                }
                1 => {
                    if let Some(e) = self.selected_vault_row() {
                        self.ui3_request(P3Cmd::VaultRestore(e.id));
                        self.set_panel_message("Restoring...");
                        wait = true;
                    } else {
                        self.set_panel_message("Select a vault item first.");
                    }
                }
                2 => {
                    if let Some(e) = self.selected_vault_row() {
                        self.ui3_request(P3Cmd::VaultKeep(e.id, 30));
                        self.set_panel_message("Extending the keep time...");
                        wait = true;
                    } else {
                        self.set_panel_message("Select a vault item first.");
                    }
                }
                3 => {
                    if let Some(e) = self.selected_vault_row() {
                        let armed = self.ui3.panel.as_ref().and_then(|p| p.confirm.clone());
                        if armed.as_deref() == Some(format!("delete:{}", e.id).as_str()) {
                            self.ui3_request(P3Cmd::VaultDelete(e.id));
                            self.set_panel_message("Deleting forever...");
                            wait = true;
                        } else {
                            if let Some(p) = self.ui3.panel.as_mut() {
                                p.confirm = Some(format!("delete:{}", e.id));
                            }
                            let name = ui3::base_name(&e.original).to_string();
                            self.set_panel_message(&format!("Click 'Delete forever' again to remove {name} permanently."));
                        }
                    } else {
                        self.set_panel_message("Select a vault item first.");
                    }
                }
                4 => {
                    self.ui3_request(P3Cmd::VaultPurge);
                    self.set_panel_message("Purging expired items...");
                    wait = true;
                }
                5 => {
                    self.ui3_request(P3Cmd::VaultCaptureBin);
                    self.set_panel_message("Capturing Recycle Bin items...");
                    wait = true;
                }
                _ => self.ui3.close_panel(),
            },
            PanelKind::Content => match idx {
                0 => {
                    self.settings.content_search = !self.settings.content_search;
                    self.ui3.content_enabled = self.settings.content_search;
                    self.save_settings();
                    if let Some(p) = self.ui3.panel.as_mut() {
                        p.confirm = None;
                    }
                    self.set_panel_message(if self.settings.content_search {
                        "Content search is on. Type content:<words> in the search box."
                    } else {
                        "Content search is off. content: queries stay off until you turn it on."
                    });
                }
                1 => {
                    let folder = self.panes[self.focused].list.folder.clone().unwrap_or_default();
                    if folder.is_empty() || self.panes[self.focused].search.results.is_some() {
                        self.set_panel_message("Open a folder to index.");
                    } else {
                        self.ui3_request(P3Cmd::ContentIndex(folder));
                        self.set_panel_message("Indexing folder... this can take a while.");
                        wait = true;
                    }
                }
                2 => {
                    self.ui3_request(P3Cmd::ContentStatus);
                    self.set_panel_message("Reading content index status...");
                    wait = true;
                }
                3 => {
                    let armed = self.ui3.panel.as_ref().and_then(|p| p.confirm.clone());
                    if armed.as_deref() == Some("clear") {
                        self.ui3_request(P3Cmd::ContentClear);
                        self.set_panel_message("Clearing the content index...");
                        wait = true;
                    } else {
                        if let Some(p) = self.ui3.panel.as_mut() {
                            p.confirm = Some("clear".into());
                        }
                        self.set_panel_message("Click 'Clear index' again to remove the content index and the indexed folder list.");
                    }
                }
                _ => self.ui3.close_panel(),
            },
            PanelKind::Rename => match idx {
                0 => {
                    let (folder, items, pattern) = match self.ui3.panel.as_ref() {
                        Some(p) => (
                            p.rename_folder.clone(),
                            p.rename_items.clone(),
                            p.inputs.first().map(|e| e.text().to_string()).unwrap_or_default(),
                        ),
                        None => (String::new(), Vec::new(), String::new()),
                    };
                    match tools::rename_plan(&items, &pattern) {
                        Ok(plan) => match tools::apply_rename_plan(Path::new(&folder), &plan) {
                            Ok(n) => {
                                self.notice = Some(format!("Renamed {n} item{}.", if n == 1 { "" } else { "s" }));
                                self.update_metrics();
                                self.ui3.close_panel();
                                let _ = self.refresh_folder(&folder);
                            }
                            Err(e) => self.set_panel_message(&format!("Batch rename: {e}")),
                        },
                        Err(e) => self.set_panel_message(&format!("Batch rename: {e}")),
                    }
                }
                _ => self.ui3.close_panel(),
            },
            PanelKind::Settings => {
                match idx {
                    0 => {
                        let next = match self.settings.theme {
                            ThemeSetting::System => ThemeSetting::Light,
                            ThemeSetting::Light => ThemeSetting::Dark,
                            ThemeSetting::Dark => ThemeSetting::System,
                        };
                        self.set_theme_setting(next);
                        self.set_panel_message("Theme saved.");
                    }
                    1 => {
                        let next = match self.settings.view {
                            ViewSetting::Details => ViewSetting::List,
                            ViewSetting::List => ViewSetting::Tiles,
                            ViewSetting::Tiles => ViewSetting::Grid,
                            ViewSetting::Grid => ViewSetting::Columns,
                            ViewSetting::Columns => ViewSetting::Details,
                        };
                        self.settings.view = next;
                        self.save_settings();
                        let vm = match next {
                            ViewSetting::Details => ViewMode::Details,
                            ViewSetting::List => ViewMode::List,
                            ViewSetting::Tiles => ViewMode::Tiles,
                            ViewSetting::Grid => ViewMode::Grid,
                            ViewSetting::Columns => ViewMode::Columns,
                        };
                        self.set_view(self.focused, vm);
                        self.set_panel_message("Default view saved.");
                    }
                    2 => {
                        let v = !self.settings.folders_first;
                        self.set_setting("folders_first", if v { "on" } else { "off" });
                        self.set_panel_message("Folders-first saved.");
                    }
                    3 => {
                        self.set_hidden(None);
                        self.set_panel_message("Hidden items setting saved.");
                    }
                    4 => {
                        let v = !self.settings.verify_copy;
                        self.set_setting("verify_copy", if v { "on" } else { "off" });
                        self.set_panel_message("Verify copies saved.");
                    }
                    5 => {
                        let v = !self.settings.helper;
                        self.set_setting("helper", if v { "on" } else { "off" });
                        self.set_panel_message("Warm helper saved.");
                    }
                    _ => {
                        self.ui3.close_panel();
                        self.invalidate();
                        return false;
                    }
                }
                self.refresh_settings_panel();
            }
            PanelKind::Conflict => {
                let policy = match idx {
                    0 => Some(ConflictPolicy::Replace),
                    1 => Some(ConflictPolicy::Skip),
                    2 => Some(ConflictPolicy::Rename),
                    _ => None,
                };
                if self.resolve_conflict(policy) {
                    wait = true;
                }
            }
            PanelKind::Progress => match idx {
                0 => {
                    let paused = self
                        .ui3
                        .panel
                        .as_ref()
                        .map(|p| p.kind == PanelKind::Progress && !p.progress_paused)
                        .unwrap_or(false);
                    if let Some(c) = &self.ops_ctl {
                        c.set_paused(paused);
                    }
                    self.op_paused = paused;
                    if let Some(p) = self.ui3.panel.as_mut() {
                        if p.kind == PanelKind::Progress {
                            p.progress_paused = paused;
                        }
                    }
                }
                _ => {
                    if let Some(c) = &self.ops_ctl {
                        c.cancel();
                    }
                    if let Some(p) = self.ui3.panel.as_mut() {
                        if p.kind == PanelKind::Progress {
                            p.progress_canceling = true;
                        }
                    }
                }
            },
            PanelKind::RecycleBin => match idx {
                0 => {
                    let sel = self.ui3.panel.as_ref().map(|p| p.sel).unwrap_or(0);
                    let entry = self.ui3.bin_entries.get(sel).cloned();
                    if let Some(e) = entry {
                        match coredir_fs::recycle::restore_entry(&e) {
                            Ok(dest) => {
                                self.reload_bin_panel();
                                self.set_panel_message(&format!("Restored to {dest}. Press F5 to refresh an open folder."));
                            }
                            Err(err) => {
                                self.reload_bin_panel();
                                self.set_panel_message(&format!("Recycle Bin: {err}"));
                            }
                        }
                    } else {
                        self.set_panel_message("Select an item first.");
                    }
                }
                1 => {
                    let sel = self.ui3.panel.as_ref().map(|p| p.sel).unwrap_or(0);
                    let entry = self.ui3.bin_entries.get(sel).cloned();
                    if let Some(e) = entry {
                        let key = format!("bin:{}", e.i_path);
                        let armed = self.ui3.panel.as_ref().and_then(|p| p.confirm.clone()).as_deref() == Some(key.as_str());
                        if armed {
                            let res = coredir_fs::recycle::purge_entry(&e);
                            self.reload_bin_panel();
                            match res {
                                Ok(()) => self.set_panel_message(&format!("Deleted {} forever.", e.name)),
                                Err(err) => self.set_panel_message(&format!("Recycle Bin: {err}")),
                            }
                        } else {
                            if let Some(p) = self.ui3.panel.as_mut() {
                                p.confirm = Some(key);
                            }
                            self.set_panel_message(&format!("Click 'Delete forever' again to remove {} permanently.", e.name));
                        }
                    } else {
                        self.set_panel_message("Select an item first.");
                    }
                }
                2 => {
                    let armed = self.ui3.panel.as_ref().and_then(|p| p.confirm.as_deref()) == Some("emptybin");
                    if armed {
                        let entries = coredir_fs::recycle::list_bin();
                        let n = entries.len();
                        let mut removed = 0usize;
                        let mut errors: Vec<String> = Vec::new();
                        for e in &entries {
                            match coredir_fs::recycle::purge_entry(e) {
                                Ok(()) => removed += 1,
                                Err(err) => errors.push(err),
                            }
                        }
                        self.reload_bin_panel();
                        if errors.is_empty() {
                            self.set_panel_message(&format!("Emptied the Recycle Bin: {removed} item(s) removed."));
                        } else {
                            let first = errors.first().cloned().unwrap_or_default();
                            self.set_panel_message(&format!("Removed {removed} of {n} item(s); {} failed ({first}).", errors.len()));
                        }
                    } else if self.ui3.bin_entries.is_empty() {
                        self.set_panel_message("The Recycle Bin is empty.");
                    } else {
                        if let Some(p) = self.ui3.panel.as_mut() {
                            p.confirm = Some("emptybin".into());
                        }
                        let n = self.ui3.bin_entries.len();
                        self.set_panel_message(&format!("Click 'Empty Recycle Bin' again to remove all {n} item(s) permanently. This cannot be undone."));
                    }
                }
                3 => {
                    self.reload_bin_panel();
                    let n = self.ui3.bin_entries.len();
                    self.set_panel_message(&format!("Recycle Bin refreshed: {n} item(s)."));
                }
                _ => self.ui3.close_panel(),
            },
            PanelKind::Home => match idx {
                0 => {
                    let sel = self.ui3.panel.as_ref().map(|p| p.sel).unwrap_or(0);
                    let path = self.ui3.home_rows.get(sel).map(|r| r.2.clone());
                    if let Some(path) = path {
                        self.ui3.close_panel();
                        let _ = self.navigate_to(self.focused, &path);
                    } else {
                        self.set_panel_message("No folder selected.");
                    }
                }
                1 => {
                    self.rebuild_home_rows();
                    let n = self.ui3.home_rows.len();
                    self.set_panel_message(&format!("{n} folder(s)."));
                }
                _ => self.ui3.close_panel(),
            },
            PanelKind::MapNetwork => match idx {
                0 => {
                    let (drive, remote, user, pass) = match self.ui3.panel.as_ref() {
                        Some(p) => (
                            p.inputs.first().map(|e| e.text().trim().to_string()).unwrap_or_default(),
                            p.inputs.get(1).map(|e| e.text().trim().to_string()).unwrap_or_default(),
                            p.inputs.get(2).map(|e| e.text().trim().to_string()).unwrap_or_default(),
                            p.inputs.get(3).map(|e| e.text().to_string()).unwrap_or_default(),
                        ),
                        None => (String::new(), String::new(), String::new(), String::new()),
                    };
                    match Self::connect_network_share(&drive, &remote, &user, &pass) {
                        Ok((local, server)) => {
                            let label = format!("{local} \u{2192} {server}");
                            let path = format!("{local}\\");
                            if !self.sidebar.network.iter().any(|p| p.path.eq_ignore_ascii_case(&path)) {
                                self.sidebar.network.push(SidebarPin { label, path: path.clone() });
                            }
                            self.ui3.close_panel();
                            self.notice = Some(format!("Mapped {local} to {server}."));
                            self.update_metrics();
                            let _ = self.navigate_to(self.focused, &path);
                        }
                        Err(msg) => self.set_panel_message(&format!("Map network drive: {msg}")),
                    }
                }
                1 => {
                    let drive = self.ui3.panel.as_ref().and_then(|p| p.inputs.first()).map(|e| e.text().trim().to_string()).unwrap_or_default();
                    match Self::disconnect_network_share(&drive) {
                        Ok(local) => {
                            self.sidebar.network.retain(|p| !p.path.eq_ignore_ascii_case(&format!("{local}\\")) && !p.label.starts_with(&format!("{local} ")));
                            self.set_panel_message(&format!("Disconnected {local}."));
                            self.update_metrics();
                        }
                        Err(msg) => self.set_panel_message(&format!("Disconnect: {msg}")),
                    }
                }
                _ => self.ui3.close_panel(),
            },
            PanelKind::Properties => {
                let target = self.ui3.panel.as_ref().map(|p| p.prop_path.clone()).unwrap_or_default();
                match idx {
                    0 => {
                        if target.is_empty() {
                            self.set_panel_message("Select a file or folder first.");
                        } else if self.interactive {
                            self.open_windows_properties(&target);
                            self.set_panel_message("Opened the Windows Properties dialog.");
                        } else {
                            self.set_panel_message("Windows Properties needs the window; it was not opened in helper mode.");
                        }
                    }
                    1 => {
                        if target.is_empty() {
                            self.set_panel_message("Select a file or folder first.");
                        } else if self.interactive {
                            if shellglue::set_clipboard_text(self.hwnd, &target) {
                                self.set_panel_message(&format!("Copied path: {target}"));
                            } else {
                                self.set_panel_message("The clipboard could not be set.");
                            }
                        } else {
                            self.set_panel_message(&format!("Path: {target}"));
                        }
                    }
                    2 => {
                        if target.is_empty() {
                            self.set_panel_message("Select a file or folder first.");
                        } else {
                            match unblock_path(&target) {
                                Ok(true) => {
                                    let rows = properties_rows(&target);
                                    if let Some(p) = self.ui3.panel.as_mut() {
                                        p.prop_rows = rows;
                                    }
                                    self.set_panel_message("Unblocked.");
                                }
                                Ok(false) => self.set_panel_message("This item is not blocked."),
                                Err(e) => self.set_panel_message(&format!("Unblock: {e}")),
                            }
                        }
                    }
                    _ => self.ui3.close_panel(),
                }
            }
            PanelKind::ControlPanel => match idx {
                0 => {
                    let sel = self.ui3.panel.as_ref().map(|p| p.sel).unwrap_or(0);
                    if let Some((label, file, params)) = ui3::CONTROL_ITEMS.get(sel) {
                        if self.interactive {
                            shell_open_page(self.hwnd, file, params);
                            self.set_panel_message(&format!("Opened {label}."));
                        } else {
                            self.set_panel_message(&format!("{label} needs the window; it was not opened in helper mode."));
                        }
                    }
                }
                _ => self.ui3.close_panel(),
            },
            PanelKind::Tags => match idx {
                0 => {
                    let targets = self.panel_targets();
                    let tags = self.ui3.panel.as_ref().and_then(|p| p.inputs.first()).map(|e| e.text().to_string()).unwrap_or_default();
                    let list: Vec<String> = tags.split(|c| c == ',' || c == ';').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                    if targets.is_empty() {
                        self.set_panel_message("Select a file or folder first.");
                    } else if list.is_empty() {
                        self.set_panel_message("Enter one or more tags first.");
                    } else {
                        let mut err = None;
                        for t in &targets {
                            if let Err(e) = extras::add_tags(&self.local_dir, t, &list) {
                                err = Some(e);
                            }
                        }
                        self.refresh_tags_panel(&targets);
                        self.set_panel_message(&match err {
                            Some(e) => format!("Tag: {e}"),
                            None => format!("Tagged {} item(s): {}", targets.len(), list.join(", ")),
                        });
                    }
                }
                1 => {
                    let targets = self.panel_targets();
                    let tags = self.ui3.panel.as_ref().and_then(|p| p.inputs.first()).map(|e| e.text().to_string()).unwrap_or_default();
                    let list: Vec<String> = tags.split(|c| c == ',' || c == ';').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                    if targets.is_empty() {
                        self.set_panel_message("Select a file or folder first.");
                    } else if list.is_empty() {
                        self.set_panel_message("Enter one or more tags first.");
                    } else {
                        let mut err = None;
                        for t in &targets {
                            if let Err(e) = extras::remove_tags(&self.local_dir, t, &list) {
                                err = Some(e);
                            }
                        }
                        self.refresh_tags_panel(&targets);
                        self.set_panel_message(&match err {
                            Some(e) => format!("Tag: {e}"),
                            None => format!("Removed tags from {} item(s).", targets.len()),
                        });
                    }
                }
                2 => {
                    let targets = self.panel_targets();
                    for t in &targets {
                        let _ = extras::clear_tags(&self.local_dir, t);
                    }
                    self.refresh_tags_panel(&targets);
                    self.set_panel_message(&format!("Cleared tags on {} item(s).", targets.len()));
                }
                _ => self.ui3.close_panel(),
            },
            PanelKind::Workspaces => match idx {
                0 => {
                    let name = self.ui3.panel.as_ref().and_then(|p| p.inputs.first()).map(|e| e.text().to_string()).unwrap_or_default();
                    match self.capture_workspace(&name).and_then(|ws| extras::save_workspace(&self.local_dir, &ws)) {
                        Ok(()) => {
                            self.refresh_workspaces_panel();
                            self.set_panel_message(&format!("Saved workspace {}.", name.trim()));
                        }
                        Err(e) => self.set_panel_message(&format!("Workspace: {e}")),
                    }
                }
                1 => {
                    let sel = self.ui3.panel.as_ref().map(|p| p.sel).unwrap_or(0);
                    let list = extras::load_workspaces(&self.local_dir);
                    if let Some(ws) = list.get(sel).cloned() {
                        self.apply_workspace(&ws);
                        self.ui3.close_panel();
                        self.notice = Some(format!("Opened workspace {}.", ws.name));
                        self.update_metrics();
                    } else {
                        self.set_panel_message("Select a workspace first.");
                    }
                }
                2 => {
                    let sel = self.ui3.panel.as_ref().map(|p| p.sel).unwrap_or(0);
                    let list = extras::load_workspaces(&self.local_dir);
                    if let Some(ws) = list.get(sel) {
                        let name = ws.name.clone();
                        match extras::delete_workspace(&self.local_dir, &name) {
                            Ok(_) => {
                                self.refresh_workspaces_panel();
                                self.set_panel_message(&format!("Deleted workspace {name}."));
                            }
                            Err(e) => self.set_panel_message(&format!("Workspace: {e}")),
                        }
                    } else {
                        self.set_panel_message("Select a workspace first.");
                    }
                }
                _ => self.ui3.close_panel(),
            },
            PanelKind::Shelf => match idx {
                0 => {
                    let paths = self.selected_paths(self.focused);
                    if paths.is_empty() {
                        self.set_panel_message("Select one or more items first.");
                    } else {
                        let mut items = extras::load_shelf(&self.local_dir);
                        let before = items.len();
                        for path in paths {
                            if !items.iter().any(|x| x.eq_ignore_ascii_case(&path)) {
                                items.push(path);
                            }
                        }
                        let added = items.len() - before;
                        match extras::save_shelf(&self.local_dir, &items) {
                            Ok(()) => {
                                self.refresh_shelf_panel();
                                self.set_panel_message(&format!("Added {added} item(s) to the Shelf."));
                            }
                            Err(e) => self.set_panel_message(&format!("Shelf: {e}")),
                        }
                    }
                }
                1 | 2 => {
                    let items = extras::load_shelf(&self.local_dir);
                    let dest = self.panes[self.focused].list.folder.clone().unwrap_or_default();
                    if items.is_empty() {
                        self.set_panel_message("The Shelf is empty.");
                    } else if dest.is_empty() || self.archive_ref(self.focused).is_some() {
                        self.set_panel_message("Open a normal folder to copy or move Shelf items.");
                    } else {
                        let cut = idx == 2;
                        let started = self.begin_transfer(items, dest, cut, true);
                        if started {
                            self.set_panel_message(if cut { "Moving Shelf items..." } else { "Copying Shelf items..." });
                            wait = true;
                        } else if !self.pending_conflict.is_some() {
                            self.set_panel_message("The file action could not start.");
                        }
                    }
                }
                3 => {
                    let sel = self.ui3.panel.as_ref().map(|p| p.sel).unwrap_or(0);
                    let mut items = extras::load_shelf(&self.local_dir);
                    if sel < items.len() {
                        items.remove(sel);
                        let _ = extras::save_shelf(&self.local_dir, &items);
                        self.refresh_shelf_panel();
                        if let Some(p) = self.ui3.panel.as_mut() {
                            p.sel = p.sel.min(p.extra_rows.len().saturating_sub(1));
                        }
                        self.set_panel_message("Removed the item from the Shelf.");
                    } else {
                        self.set_panel_message("Select a Shelf item first.");
                    }
                }
                4 => {
                    let _ = extras::save_shelf(&self.local_dir, &[]);
                    self.refresh_shelf_panel();
                    self.set_panel_message("The Shelf is empty.");
                }
                _ => self.ui3.close_panel(),
            },
            PanelKind::Convert => match idx {
                0 => {
                    let src = self.panel_input(0);
                    let fmt = self.panel_input(1);
                    let dest = self.panel_input(2);
                    let (msg, out) = self.run_convert(&src, &dest, &fmt);
                    if let Some(p) = self.ui3.panel.as_mut() {
                        p.extra_rows = out.map(|path| vec![("Output".to_string(), path)]).unwrap_or_default();
                    }
                    self.set_panel_message(&msg);
                    if self.interactive {
                        let _ = self.refresh(self.focused);
                    }
                }
                _ => self.ui3.close_panel(),
            },
            PanelKind::GroupBy => match idx {
                0 => self.refresh_groupby_rows("type"),
                1 => self.refresh_groupby_rows("date"),
                2 => self.refresh_groupby_rows("size"),
                3 => self.refresh_groupby_rows("name"),
                _ => self.ui3.close_panel(),
            },
            PanelKind::ZipEdit => match idx {
                0 => {
                    let local = self.panel_input(0);
                    let entry = self.panel_input(1);
                    let archive = self.ui3.panel.as_ref().map(|p| p.extra_path.clone()).unwrap_or_default();
                    let msg = if archive.is_empty() {
                        "Open a ZIP archive or select a .zip file first.".to_string()
                    } else if local.trim().is_empty() {
                        "Enter a local file or folder to add.".to_string()
                    } else {
                        match extras::zip_add(Path::new(&archive), Path::new(local.trim()), if entry.trim().is_empty() { None } else { Some(entry.trim()) }) {
                            Ok(m) => m,
                            Err(e) => format!("ZIP edit: {e}"),
                        }
                    };
                    self.refresh_zipedit_panel();
                    self.set_panel_message(&msg);
                    if self.interactive {
                        let _ = self.refresh(self.focused);
                    }
                }
                1 => {
                    let archive = self.ui3.panel.as_ref().map(|p| p.extra_path.clone()).unwrap_or_default();
                    let row = self.ui3.panel.as_ref().and_then(|p| p.extra_rows.get(p.sel)).map(|r| r.1.clone());
                    match (archive.is_empty(), row) {
                        (true, _) => self.set_panel_message("Open a ZIP archive first."),
                        (false, None) => self.set_panel_message("Select an entry first."),
                        (false, Some(name)) => {
                            let key = format!("zipdel:{name}");
                            let armed = self.ui3.panel.as_ref().and_then(|p| p.confirm.clone()).as_deref() == Some(key.as_str());
                            if !armed {
                                if let Some(p) = self.ui3.panel.as_mut() {
                                    p.confirm = Some(key);
                                }
                                self.set_panel_message(&format!("Click 'Delete selected' again to delete {} from the archive.", name.trim_end_matches('/')));
                            } else {
                                if let Some(p) = self.ui3.panel.as_mut() {
                                    p.confirm = None;
                                }
                                let msg = match extras::zip_delete(Path::new(&archive), &[name]) {
                                    Ok(m) => m,
                                    Err(e) => format!("ZIP edit: {e}"),
                                };
                                self.refresh_zipedit_panel();
                                self.set_panel_message(&msg);
                                if self.interactive {
                                    let _ = self.refresh(self.focused);
                                }
                            }
                        }
                    }
                }
                2 => {
                    self.refresh_zipedit_panel();
                }
                _ => self.ui3.close_panel(),
            },
            PanelKind::Network => match idx {
                0 => {
                    let sel = self.ui3.panel.as_ref().map(|p| p.sel).unwrap_or(0);
                    let row = self.ui3.panel.as_ref().and_then(|p| p.extra_rows.get(sel)).cloned();
                    match row {
                        Some((label, path)) if !path.is_empty() => {
                            let started = self.navigate_to(self.focused, &path);
                            if started {
                                self.ui3.close_panel();
                                wait = true;
                            } else {
                                self.set_panel_message(&format!("Could not open {label}."));
                            }
                        }
                        _ => self.set_panel_message("Select a network item first."),
                    }
                }
                1 => {
                    self.open_panel(PanelKind::Unc, &mut wait);
                }
                2 => {
                    self.open_panel(PanelKind::Network, &mut wait);
                }
                _ => self.ui3.close_panel(),
            },
            PanelKind::Unc => match idx {
                0 => {
                    let share = self.panel_input(0);
                    let user = self.panel_input(1);
                    let pass = self.panel_input(2);
                    let msg = match extras::connect_unc(&share, &user, &pass) {
                        Ok(remote) => format!("Connected to {remote}."),
                        Err(e) => format!("UNC: {e}"),
                    };
                    if let Some(p) = self.ui3.panel.as_mut() {
                        p.inputs[2] = TextEdit::new("");
                    }
                    self.set_panel_message(&msg);
                }
                _ => self.ui3.close_panel(),
            },
            PanelKind::ShellFolders => match idx {
                0 => {
                    let sel = self.ui3.panel.as_ref().map(|p| p.sel).unwrap_or(0);
                    if let Some((label, target, mode)) = extras::shell_namespaces().get(sel).copied() {
                        if mode == "shell" {
                            if self.interactive {
                                shell_open_page(self.hwnd, "explorer.exe", &format!("\"{target}\""));
                                self.set_panel_message(&format!("Opened {label} in Windows Explorer."));
                            } else {
                                self.set_panel_message(&format!("{label} opens in Windows Explorer; it was not opened in helper mode."));
                            }
                        } else {
                            let path = expand_env_vars(target);
                            let started = self.navigate_to(self.focused, &path);
                            if started {
                                self.ui3.close_panel();
                                wait = true;
                            } else {
                                self.set_panel_message(&format!("Could not open {label}."));
                            }
                        }
                    } else {
                        self.set_panel_message("Select a shell folder first.");
                    }
                }
                _ => self.ui3.close_panel(),
            },
            PanelKind::Updates => match idx {
                0 => {
                    if self.ui3.update.busy {
                        self.set_panel_message("An update check or download is already running.");
                    } else {
                        self.start_update_check(true);
                    }
                }
                1 => match self.ui3.update.status.as_str() {
                    "available" => {
                        if self.ui3.update.busy {
                            self.set_panel_message("An update check or download is already running.");
                        } else {
                            self.start_update_download();
                        }
                    }
                    "ready" => {
                        self.install_update_and_close();
                    }
                    _ => {
                        if self.ui3.update.busy {
                            self.set_panel_message("An update check or download is already running.");
                        } else {
                            self.start_update_check(true);
                        }
                    }
                },
                2 => {
                    let ver = self.ui3.update.version.clone();
                    if ver.is_empty() {
                        self.set_panel_message("Check for updates first.");
                    } else {
                        let js = update::run_skip(&self.local_dir, &ver);
                        self.apply_update_reply(&js);
                        if !self.interactive {
                            write_stdout_line(&js);
                        }
                    }
                }
                _ => self.ui3.close_panel(),
            },
        }
        self.invalidate();
        wait
    }

    /// Keys while an overlay panel is open. Returns true when the key was used.
    fn panel_key(&mut self, vk: u32, ctrl: bool, _shift: bool, alt: bool) -> bool {
        if self.ui3.panel.is_none() {
            return false;
        }
        if ctrl || alt {
            return true;
        }
        let count = match self.ui3.panel_kind() {
            Some(PanelKind::Versions) => self.ui3.versions.rows.len(),
            Some(PanelKind::Jobs) => self.ui3.jobs.jobs.len(),
            Some(PanelKind::Vault) => self.ui3.vault.entries.len(),
            Some(PanelKind::RecycleBin) => self.ui3.bin_entries.len(),
            Some(PanelKind::Home) => self.ui3.home_rows.len(),
            Some(PanelKind::ControlPanel) => ui3::CONTROL_ITEMS.len(),
            Some(PanelKind::Tags | PanelKind::Workspaces | PanelKind::Shelf | PanelKind::GroupBy | PanelKind::ZipEdit | PanelKind::Network | PanelKind::ShellFolders) => {
                self.ui3.panel.as_ref().map_or(0, |p| p.extra_rows.len())
            }
            _ => 0,
        };
        match vk {
            // The other panel hotkeys switch panels while one is open (D-107).
            v if v == VK_F9_KEY => {
                self.panel_hotkey(PanelKind::Versions);
            }
            v if v == VK_F10_KEY => {
                self.panel_hotkey(PanelKind::Jobs);
            }
            v if v == VK_F11_KEY => {
                self.panel_hotkey(PanelKind::Content);
            }
            v if v == VK_F12_KEY => {
                self.panel_hotkey(PanelKind::Updates);
            }
            v if v == VK_ESCAPE.0 as u32 => {
                match self.ui3.panel_kind() {
                    Some(PanelKind::Progress) => {
                        let _ = self.panel_activate(1);
                    }
                    Some(PanelKind::Conflict) => {
                        let _ = self.panel_activate(3);
                    }
                    _ => {
                        let armed = self.ui3.panel.as_mut().and_then(|p| p.confirm.take()).is_some();
                        if armed {
                            self.set_panel_message("");
                        } else {
                            self.ui3.close_panel();
                        }
                    }
                }
            }
            v if v == VK_UP.0 as u32 || v == VK_DOWN.0 as u32 => {
                if count > 0 {
                    if let Some(p) = self.ui3.panel.as_mut() {
                        p.sel = if vk == VK_UP.0 as u32 { p.sel.saturating_sub(1) } else { (p.sel + 1).min(count - 1) };
                        p.confirm = None;
                    }
                }
            }
            v if v == VK_TAB.0 as u32 => {
                if self.ui3.panel_kind() == Some(PanelKind::Jobs) {
                    if let Some(p) = self.ui3.panel.as_mut() {
                        p.focus_row = match p.focus_row {
                            Some(0) => Some(1),
                            Some(1) => Some(2),
                            _ => Some(0),
                        };
                    }
                } else if self.ui3.panel_kind().map_or(false, panel_has_inputs) {
                    if let Some(p) = self.ui3.panel.as_mut() {
                        let n = p.inputs.len().max(1);
                        p.focus_row = Some(match p.focus_row {
                            Some(i) if i + 1 < n => i + 1,
                            _ => 0,
                        });
                    }
                }
            }
            v if v == VK_BACK.0 as u32 => {
                if let Some(p) = self.ui3.panel.as_mut() {
                    if let Some(i) = p.focus_row {
                        if let Some(e) = p.inputs.get_mut(i) {
                            e.backspace();
                        }
                    }
                }
            }
            v if v == VK_DELETE.0 as u32 => {
                if let Some(p) = self.ui3.panel.as_mut() {
                    if let Some(i) = p.focus_row {
                        if let Some(e) = p.inputs.get_mut(i) {
                            e.delete();
                        }
                    }
                }
            }
            v if v == VK_RETURN.0 as u32 => {
                let kind = self.ui3.panel_kind();
                let focus = self.ui3.panel.as_ref().and_then(|p| p.focus_row);
                match (kind, focus) {
                    (Some(PanelKind::Jobs), Some(0)) => {
                        if let Some(p) = self.ui3.panel.as_mut() {
                            p.focus_row = Some(1);
                        }
                    }
                    (Some(PanelKind::Jobs), Some(1)) => {
                        if let Some(p) = self.ui3.panel.as_mut() {
                            p.focus_row = Some(2);
                        }
                    }
                    (Some(PanelKind::Jobs), Some(_)) => {
                        let _ = self.panel_activate(0);
                    }
                    (Some(PanelKind::MapNetwork), Some(i)) if i + 1 < 4 => {
                        if let Some(p) = self.ui3.panel.as_mut() {
                            p.focus_row = Some(i + 1);
                        }
                    }
                    (Some(k @ (PanelKind::Convert | PanelKind::ZipEdit | PanelKind::Unc)), Some(i)) => {
                        let n = self.ui3.panel.as_ref().map(|p| p.inputs.len()).unwrap_or(0);
                        if i + 1 < n {
                            if let Some(p) = self.ui3.panel.as_mut() {
                                p.focus_row = Some(i + 1);
                            }
                        } else {
                            let _ = k;
                            let _ = self.panel_activate(0);
                        }
                    }
                    (Some(PanelKind::Versions), _) => {
                        let _ = self.panel_activate(if count > 0 { 0 } else { 2 });
                    }
                    (Some(PanelKind::Rename), _) => {
                        let _ = self.panel_activate(0);
                    }
                    (Some(PanelKind::Conflict), _) => {
                        let _ = self.panel_activate(1);
                    }
                    (Some(PanelKind::Settings), _) => {}
                    (Some(PanelKind::Properties), _) => {}
                    (Some(PanelKind::Vault), _) => {
                        if count > 0 {
                            let _ = self.panel_activate(1);
                        }
                    }
                    _ => {
                        let _ = self.panel_activate(0);
                    }
                }
            }
            _ => return true,
        }
        self.invalidate();
        true
    }

    /// Shift+Delete: move the selected files to the Delete Vault. Opt-in: when
    /// the vault is off, nothing is deleted and a notice explains how to turn
    /// it on.
    fn shift_delete(&mut self) {
        if self.block_in_archive(self.focused, "Shift+Delete") || self.op_running {
            return;
        }
        if !self.ui3.vault.enabled {
            let enabled = coredir_vault::Vault::open(&self.local_dir.join("vault"))
                .map(|v| v.limits().enabled)
                .unwrap_or(false);
            if !enabled {
                self.notice = Some("Delete Vault is off. Click 'Delete Vault (off)' in the sidebar and turn it on first.".into());
                self.update_metrics();
                self.invalidate();
                return;
            }
            self.ui3.vault.enabled = true;
            self.sync_sidebar_vault();
            self.update_metrics();
        }
        let paths = self.selected_paths(self.focused);
        if paths.is_empty() {
            return;
        }
        self.ui3_request(P3Cmd::VaultAdd(paths));
        self.invalidate();
    }

    /// Apply a Phase 3 JSON reply to the UI state (panels and vault sidebar).
    fn apply_p3_reply(&mut self, line: &str) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(line) {
            let kind = v.get("kind").and_then(|k| k.as_str());
            let mode = v.get("mode").and_then(|k| k.as_str());
            let ok = v.get("ok").and_then(|k| k.as_bool()) == Some(true);
            if kind == Some("versions") && (mode == Some("scan") || !ok) {
                // Background watched-folder scan finished (also an error reply,
                // which carries no mode, must clear the busy flag).
                self.versions_scan_busy = false;
                let saved = v.get("saved").and_then(|k| k.as_u64()).unwrap_or(0);
                let panel_versions = self.ui3.panel.as_ref().map(|p| p.kind) == Some(PanelKind::Versions);
                if ok && saved > 0 && !panel_versions {
                    self.notice = Some(format!("Saved {saved} new version(s) in watched folders."));
                    self.update_metrics();
                }
            }
            if kind == Some("vault") && (mode == Some("capture") || !ok) {
                // Background Recycle Bin capture finished (error replies have no
                // mode and must clear the busy flag too).
                self.vault_capture_busy = false;
                let captured = v.get("captured").and_then(|k| k.as_u64()).unwrap_or(0);
                let panel_vault = self.ui3.panel.as_ref().map(|p| p.kind) == Some(PanelKind::Vault);
                if ok && captured > 0 && !panel_vault {
                    self.notice = Some(format!("Kept {captured} item(s) deleted to the Recycle Bin in the Delete Vault."));
                    self.update_metrics();
                }
            }
            if kind == Some("jobs") && mode == Some("run") {
                if let Some(id) = v.get("id").and_then(|k| k.as_str()) {
                    self.sched_running.remove(id);
                    // Record the run only after it finished so a failed or
                    // interrupted run is not counted as done.
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    self.sched_last.insert(id.to_string(), now);
                    let _ = coredir_jobs::schedule::set_last_run(&self.local_dir.join("jobs"), id, now);
                }
            }
            if kind == Some("vault") && mode == Some("add") && v.get("ok").and_then(|k| k.as_bool()) == Some(true) {
                let n = v.get("added").and_then(|k| k.as_array()).map(|a| a.len()).unwrap_or(0);
                if self.ui3.panel.is_none() {
                    self.notice = Some(format!("Moved {n} item(s) to the Delete Vault. Restore them from the sidebar."));
                }
            }
        }
        let out = self.ui3.apply_reply(line);
        if out.vault_changed {
            self.sync_sidebar_vault();
            self.update_metrics();
        }
        if out.jobs_changed {
            self.rebuild_job_watchers();
        }
        if let Some(f) = out.follow_up {
            match f {
                FollowUp::VaultStatus => self.ui3_request(P3Cmd::VaultStatus),
                FollowUp::VersionsList => {
                    if let Some(p) = self.ui3.panel.as_ref() {
                        if !p.versions_path.is_empty() {
                            self.ui3_request(P3Cmd::Versions(p.versions_path.clone()));
                        }
                    }
                }
            }
        }
        if out.refresh_panes {
            for pi in 0..self.panes.len() {
                if self.panes[pi].list.load == LoadState::Ready && self.panes[pi].search.results.is_none() {
                    let _ = self.refresh(pi);
                }
            }
        }
        self.invalidate();
    }

    /// Start one change watcher for every job with schedule `change`.
    fn rebuild_job_watchers(&mut self) {
        if !self.interactive {
            return;
        }
        self.sched_watchers.clear();
        for j in &self.ui3.jobs.jobs {
            if j.schedule == "change" {
                let tx = self.sched_tx.clone();
                let id = j.id.clone();
                if let Ok(w) = coredir_jobs::watch::ChangeWatch::start(Path::new(&j.source), move || {
                    let _ = tx.send(SchedMsg::Changed(id.clone()));
                }) {
                    self.sched_watchers.push(w);
                }
            }
        }
    }

    /// Copy the sidebar's update badge state and lay out the sidebar again.
    fn sync_sidebar_update(&mut self) {
        self.sidebar.update_new = matches!(self.ui3.update.status.as_str(), "available" | "ready");
        self.update_metrics();
    }

    /// Apply an update JSON reply (check, download, skip or install).
    fn apply_update_reply(&mut self, line: &str) {
        let out = self.ui3.apply_reply(line);
        if out.changed {
            self.sync_sidebar_update();
        }
        self.invalidate();
    }

    /// Start a background update check (force = Check now; false = automatic).
    fn start_update_check(&mut self, force: bool) {
        if self.ui3.update.busy {
            return;
        }
        let manifest = self.settings.update_manifest.trim().to_string();
        if manifest.is_empty() {
            if force {
                let js = serde_json::json!({
                    "kind": "update", "mode": "check", "ok": false,
                    "error": "Update checks are off (update_manifest is empty)."
                })
                .to_string();
                self.apply_update_reply(&js);
                if !self.interactive {
                    write_stdout_line(&js);
                }
            }
            return;
        }
        self.ui3.update.busy = true;
        if force {
            self.ui3.update.status = "checking".into();
            if self.ui3.panel_kind() == Some(PanelKind::Updates) {
                self.set_panel_message("Checking for updates...");
            }
        }
        let _ = self.update_tx.send(UpdateJob::Check { manifest, force });
        self.invalidate();
    }

    /// Start the background download of the available update.
    fn start_update_download(&mut self) {
        if self.ui3.update.busy {
            return;
        }
        let manifest = self.settings.update_manifest.trim().to_string();
        if manifest.is_empty() {
            let js = serde_json::json!({
                "kind": "update", "mode": "download", "ok": false,
                "error": "Update checks are off (update_manifest is empty)."
            })
            .to_string();
            self.apply_update_reply(&js);
            if !self.interactive {
                write_stdout_line(&js);
            }
            return;
        }
        self.ui3.update.busy = true;
        self.ui3.update.status = "downloading".into();
        if self.ui3.panel_kind() == Some(PanelKind::Updates) {
            self.set_panel_message("Downloading the update...");
        }
        let _ = self.update_tx.send(UpdateJob::Download { manifest });
        self.invalidate();
    }

    /// Start the downloaded installer for the app folder and close this
    /// window; the installer waits for this process, updates the files and
    /// opens the new version.
    fn install_update_and_close(&mut self) -> bool {
        let exe = match std::env::current_exe() {
            Ok(e) => e,
            Err(e) => {
                self.set_panel_message(&format!("The update could not start: {e}"));
                return false;
            }
        };
        let dir = exe.parent().map(|p| p.to_path_buf()).unwrap_or_default();
        let isolated = std::env::var_os("COREDIR_LOCAL_DIR").is_some();
        match update::apply_installer(&self.local_dir, &dir, std::process::id(), isolated) {
            Ok(path) => {
                let js = serde_json::json!({
                    "kind": "update", "mode": "install", "ok": true,
                    "status": "installing", "path": path.to_string_lossy(),
                })
                .to_string();
                self.apply_update_reply(&js);
                if !self.interactive {
                    write_stdout_line(&js);
                }
                self.closing_for_update = true;
                let hwnd_bits = self.hwnd.0 as isize;
                std::thread::spawn(move || {
                    // Let the reply reach the helper's stdout first.
                    std::thread::sleep(Duration::from_millis(150));
                    let h = HWND(hwnd_bits as *mut core::ffi::c_void);
                    unsafe {
                        let _ = PostMessageW(h, WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                });
                true
            }
            Err(e) => {
                self.set_panel_message(&format!("The update could not start: {e}"));
                self.invalidate();
                false
            }
        }
    }

    /// Folder "Open in Terminal" uses: the focused folder row, else the
    /// current folder. Search results and archive folders have no target.
    fn terminal_target(&self) -> Option<String> {
        let pi = self.focused;
        let p = &self.panes[pi];
        if p.search.results.is_some() || self.archive_ref(pi).is_some() {
            return None;
        }
        if let Some(row) = p.list.focus {
            if (row as usize) < p.list.arena.len() && p.list.arena.meta(row as usize).is_dir() {
                let path = self.row_path(pi, row);
                if !path.is_empty() {
                    return Some(path);
                }
            }
        }
        p.list.folder.clone().filter(|f| !f.is_empty())
    }

    /// Ctrl+Alt+T / basic menu: open Windows Terminal (or cmd.exe) at the
    /// focused folder.
    fn open_terminal(&mut self) {
        if self.block_in_archive(self.focused, "Open in Terminal") {
            return;
        }
        let Some(dir) = self.terminal_target() else {
            self.show_error("Open a folder first. Open in Terminal does not work in search results or inside an archive.".into());
            return;
        };
        let launched = std::process::Command::new("wt.exe").arg("-d").arg(&dir).spawn().is_ok();
        if !launched {
            let cd = format!("cd /d \"{dir}\"");
            let ok = std::process::Command::new("cmd.exe")
                .args(["/C", "start", "", "cmd.exe", "/K", &cd])
                .spawn()
                .is_ok();
            if !ok {
                self.show_error("No terminal could be started. Windows Terminal (wt.exe) and cmd.exe were both not found.".into());
            }
        }
    }

    /// Ctrl+Shift+C / basic menu: copy the full path(s) of the selection (or
    /// the current folder when nothing is selected) to the clipboard.
    fn copy_path_sel(&mut self) -> bool {
        let pi = self.focused;
        let mut paths: Vec<String> = Vec::new();
        for row in self.selection_rows(pi) {
            let path = self.row_path(pi, row);
            if !path.is_empty() && !paths.contains(&path) {
                paths.push(path);
            }
        }
        if paths.is_empty() && self.panes[pi].search.results.is_none() && self.archive_ref(pi).is_none() {
            if let Some(folder) = self.panes[pi].list.folder.clone() {
                if !folder.is_empty() {
                    paths.push(folder);
                }
            }
        }
        if paths.is_empty() {
            self.show_error("Select a file or folder to copy its path.".into());
            return false;
        }
        let text = paths.join("\r\n");
        if shellglue::set_clipboard_text(self.hwnd, &text) {
            self.notice = Some(format!("Copied path: {}", paths[0]));
            self.update_metrics();
            self.invalidate();
            true
        } else {
            self.show_error("The clipboard could not be set.".into());
            false
        }
    }

    /// Ctrl+Shift+D / basic menu: copy the selected items in the same folder
    /// as "<name> - Copy", "<name> - Copy (2)", ... Returns true when a
    /// refresh was started.
    fn duplicate_sel(&mut self, pi: usize) -> bool {
        if self.block_in_archive(pi, "Duplicate") {
            return false;
        }
        if self.panes[pi].search.results.is_some() {
            self.show_error("Duplicating works in a folder, not in search results.".into());
            return false;
        }
        let paths: Vec<String> = self.selected_paths(pi).into_iter().filter(|p| !p.is_empty()).collect();
        if paths.is_empty() {
            self.show_error("Select a file or folder to duplicate.".into());
            return false;
        }
        let mut done = 0usize;
        let mut first_error: Option<String> = None;
        for src in &paths {
            let from = Path::new(src);
            let Some(parent) = from.parent() else { continue };
            let Some(name) = from.file_name().and_then(|n| n.to_str()) else { continue };
            let is_dir = from.is_dir();
            let (stem, ext) = if is_dir {
                (name.to_string(), String::new())
            } else {
                match name.rfind('.') {
                    Some(i) if i > 0 => (name[..i].to_string(), name[i..].to_string()),
                    _ => (name.to_string(), String::new()),
                }
            };
            let mut n = 1u32;
            let mut target = parent.join(format!("{stem} - Copy{ext}"));
            while target.exists() && n < 10_000 {
                n += 1;
                target = parent.join(format!("{stem} - Copy ({n}){ext}"));
            }
            if target.exists() {
                first_error.get_or_insert_with(|| format!("{name}: no free copy name"));
                continue;
            }
            let res = if is_dir {
                copy_dir_recursive(from, &target)
            } else {
                std::fs::copy(from, &target).map(|_| ()).map_err(|e| e.to_string())
            };
            match res {
                Ok(()) => done += 1,
                Err(e) => {
                    // Do not leave a half-made copy behind.
                    if is_dir {
                        let _ = std::fs::remove_dir_all(&target);
                    } else {
                        let _ = std::fs::remove_file(&target);
                    }
                    first_error.get_or_insert_with(|| format!("{name}: {e}"));
                }
            }
        }
        if done > 0 {
            self.update_metrics();
            let started = self.refresh(pi);
            // The error text is the last write, so a partial failure stays visible.
            if let Some(e) = first_error {
                self.show_error(format!("Some items could not be duplicated. {e}"));
            } else {
                self.notice = Some(format!("Duplicated {done} item(s) as \"- Copy\"."));
            }
            return started;
        }
        if let Some(e) = first_error {
            self.show_error(format!("Some items could not be duplicated. {e}"));
        } else {
            self.invalidate();
        }
        false
    }

    /// Jobs scheduler tick: runs daily, weekly and change-scheduled jobs.
    fn scheduler_tick(&mut self) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        loop {
            match self.sched_rx.try_recv() {
                Ok(SchedMsg::Changed(id)) => {
                    self.sched_changes.insert(id, now);
                }
                Err(_) => break,
            }
        }
        if !self.interactive {
            return;
        }
        // D-108: one automatic update check per run (the engine itself only
        // asks the network when a day passed since the last check).
        if !self.update_auto_checked && self.settings_loaded {
            self.update_auto_checked = true;
            if self.settings.update_auto && !self.settings.update_manifest.trim().is_empty() {
                self.start_update_check(false);
            }
        }
        // D-107 background checks: watched-folder versions every 20 s, and
        // (when the Delete Vault is on) a one-time purge plus a Recycle Bin
        // capture every 30 s. One request of each kind at a time.
        self.sched_ticks = self.sched_ticks.wrapping_add(1);
        if !self.versions_scan_busy && self.sched_ticks % 20 == 0 {
            self.versions_scan_busy = true;
            self.ui3_request(P3Cmd::VersionScan);
        }
        if self.ui3.vault.known && self.ui3.vault.enabled {
            if !self.vault_purge_done {
                self.vault_purge_done = true;
                self.ui3_request(P3Cmd::VaultPurge);
            } else if !self.vault_capture_busy && self.sched_ticks % 30 == 0 {
                self.vault_capture_busy = true;
                self.ui3_request(P3Cmd::VaultCaptureBin);
            }
        }
        if !self.ui3.jobs.loaded {
            return;
        }
        let dir = self.local_dir.join("jobs");
        let jobs = self.ui3.jobs.jobs.clone();
        for j in jobs {
            if self.sched_running.contains(&j.id) {
                continue;
            }
            let last = match self.sched_last.get(&j.id) {
                Some(v) => *v,
                None => {
                    let disk = coredir_jobs::schedule::last_run(&dir, &j.id);
                    self.sched_last.insert(j.id.clone(), disk);
                    // A job that was never run gets its baseline now, so a new
                    // daily or weekly job waits for its next occurrence instead
                    // of running on the first tick.
                    if disk == 0 && j.schedule != "change" && j.schedule != "off" && !j.schedule.is_empty() {
                        let _ = coredir_jobs::schedule::set_last_run(&dir, &j.id, now);
                        self.sched_last.insert(j.id.clone(), now);
                        continue;
                    }
                    disk
                }
            };
            let due = if j.schedule == "change" {
                let ch = *self.sched_changes.get(&j.id).unwrap_or(&0);
                coredir_jobs::schedule::change_due(ch, last, now)
            } else {
                coredir_jobs::schedule::schedule_due(&j.schedule, last, now)
            };
            if due {
                if j.schedule == "change" {
                    self.sched_changes.insert(j.id.clone(), 0);
                }
                self.sched_running.insert(j.id.clone());
                self.ui3_request(P3Cmd::JobRun { id: j.id.clone(), flags: Vec::new() });
            }
        }
    }
}

/// Largest file for which the Properties panel computes SHA-256 inline.
const PROP_HASH_LIMIT: u64 = 64 * 1024 * 1024;
/// Entry budget of the folder size summary in the Properties panel.
const PROP_FOLDER_BUDGET: usize = 50_000;

/// Label/value rows of the in-app Properties panel for `path` (a file or a
/// folder). A folder gets an item count and a total size with an entry budget
/// so a huge tree cannot freeze the window.
fn properties_rows(path: &str) -> Vec<(String, String)> {
    use std::os::windows::fs::MetadataExt;
    let mut rows: Vec<(String, String)> = Vec::new();
    let p = Path::new(path);
    let meta = match std::fs::symlink_metadata(p) {
        Ok(m) => m,
        Err(e) => {
            rows.push(("Error".into(), format!("Cannot read this item: {e}")));
            return rows;
        }
    };
    let name = p.file_name().and_then(|s| s.to_str()).unwrap_or(path).to_string();
    let is_dir = meta.is_dir();
    rows.push(("Name".into(), name));
    rows.push(("Path".into(), path.to_string()));
    let kind = if is_dir {
        "Folder".to_string()
    } else {
        match p.extension().and_then(|s| s.to_str()) {
            Some(ext) if !ext.is_empty() => format!("File ({})", ext.to_ascii_uppercase()),
            _ => "File".to_string(),
        }
    };
    rows.push(("Type".into(), kind));
    rows.push(("Size".into(), ui3::size_text(meta.len())));
    if is_dir {
        let mut budget = PROP_FOLDER_BUDGET;
        let (files, dirs, bytes, complete) = folder_summary(p, &mut budget);
        let more = if complete { "" } else { " (stopped at the entry limit)" };
        rows.push(("Contains".into(), format!("{files} file(s), {dirs} folder(s){more}")));
        rows.push(("Total size".into(), format!("{}{more}", ui3::size_text(bytes))));
    }
    let a = meta.file_attributes();
    let mut names: Vec<&str> = Vec::new();
    if a & 0x1 != 0 {
        names.push("Read-only");
    }
    if a & 0x2 != 0 {
        names.push("Hidden");
    }
    if a & 0x4 != 0 {
        names.push("System");
    }
    if a & 0x10 != 0 {
        names.push("Directory");
    }
    if a & 0x20 != 0 {
        names.push("Archive");
    }
    if a & 0x400 != 0 {
        names.push("Reparse point");
    }
    rows.push(("Attributes".into(), if names.is_empty() { "Normal".into() } else { names.join(", ") }));
    if let Ok(t) = meta.modified() {
        if let Ok(d) = t.duration_since(std::time::UNIX_EPOCH) {
            rows.push(("Modified".into(), ui3::fmt_time(d.as_secs())));
        }
    }
    if let Ok(t) = meta.created() {
        if let Ok(d) = t.duration_since(std::time::UNIX_EPOCH) {
            rows.push(("Created".into(), ui3::fmt_time(d.as_secs())));
        }
    }
    if is_dir {
        rows.push(("SHA-256".into(), "Not available for folders".into()));
    } else if meta.len() > PROP_HASH_LIMIT {
        rows.push(("SHA-256".into(), format!("Not computed (file is over {})", ui3::size_text(PROP_HASH_LIMIT))));
    } else {
        let value = match sha256_file(p) {
            Ok(h) => h,
            Err(e) => format!("Cannot read the file: {e}"),
        };
        rows.push(("SHA-256".into(), value));
    }
    if !is_dir {
        rows.push(("Blocked".into(), if is_blocked(path) { "Yes (downloaded from the internet)".into() } else { "No".into() }));
    }
    rows
}

/// Recursive item count and byte total with an entry budget.
fn folder_summary(dir: &Path, budget: &mut usize) -> (u64, u64, u64, bool) {
    let mut files = 0u64;
    let mut dirs = 0u64;
    let mut bytes = 0u64;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            if *budget == 0 {
                return (files, dirs, bytes, false);
            }
            *budget -= 1;
            let p = e.path();
            let Ok(m) = std::fs::symlink_metadata(&p) else { continue };
            if m.file_type().is_symlink() {
                continue;
            }
            if m.is_dir() {
                dirs += 1;
                stack.push(p);
            } else {
                files += 1;
                bytes += m.len();
            }
        }
    }
    (files, dirs, bytes, true)
}

/// Lower-case hex SHA-256 of a file, read in 1 MiB chunks.
fn sha256_file(path: &Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1024 * 1024];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn zone_stream_path(path: &str) -> String {
    format!("{path}:Zone.Identifier")
}

fn is_blocked(path: &str) -> bool {
    std::fs::metadata(zone_stream_path(path)).is_ok()
}

/// Remove the Zone.Identifier stream: `Ok(true)` when it existed.
fn unblock_path(path: &str) -> Result<bool, String> {
    match std::fs::remove_file(zone_stream_path(path)) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;



    #[test]
    fn parse_command_1c_verbs() {
        assert_eq!(parse_command("TAB new"), Some(Command::TabNew));
        assert_eq!(parse_command("tab close"), Some(Command::TabClose));
        assert_eq!(parse_command("TAB select 3"), Some(Command::TabSelect(3)));
        assert_eq!(parse_command("TAB move 1 3"), Some(Command::TabMove(1, 3)));
        assert_eq!(parse_command("TAB rename"), Some(Command::TabRename(None)));
        assert_eq!(
            parse_command("TAB rename My notes"),
            Some(Command::TabRename(Some("My notes".into())))
        );
        assert_eq!(parse_command("TAB new extra"), None);
        assert_eq!(parse_command("TAB bogus"), None);
        assert_eq!(parse_command("PANE toggle"), Some(Command::PaneToggle));
        assert_eq!(parse_command("PANE right"), Some(Command::PaneRight));
        assert_eq!(parse_command("NAV back"), Some(Command::NavBack));
        assert_eq!(parse_command("NAV forward"), Some(Command::NavForward));
        assert_eq!(parse_command("NAV up"), Some(Command::NavUp));
        assert_eq!(parse_command("REFRESH"), Some(Command::Refresh));
        assert_eq!(parse_command("SIDEBAR"), Some(Command::Sidebar(None)));
        assert_eq!(parse_command("SIDEBAR off"), Some(Command::Sidebar(Some(false))));
        assert_eq!(parse_command("ADDRESS"), Some(Command::AddressEdit));
    }

    #[test]
    fn parse_command_2d_archive_verbs() {
        assert_eq!(parse_command("EXTRACT"), None);
        assert_eq!(
            parse_command("EXTRACT D:\\out dir"),
            Some(Command::Extract { dest: "D:\\out dir".into(), selected: false })
        );
        assert_eq!(
            parse_command("EXTRACT all D:\\out"),
            Some(Command::Extract { dest: "D:\\out".into(), selected: false })
        );
        assert_eq!(
            parse_command("EXTRACT SEL D:\\out"),
            Some(Command::Extract { dest: "D:\\out".into(), selected: true })
        );
        assert_eq!(parse_command("EXTRACT sel"), Some(Command::Extract { dest: "sel".into(), selected: false }));
        assert_eq!(parse_command("EXTRACTALL"), Some(Command::ExtractDefault { selected: false }));
        assert_eq!(parse_command("EXTRACTSEL"), Some(Command::ExtractDefault { selected: true }));
        assert_eq!(parse_command("EXTRACTALL now"), None);
        assert_eq!(parse_command("EXTRACTCANCEL"), Some(Command::ExtractCancel));
        assert_eq!(parse_command("EXTRACTCANCEL now"), None);
        assert_eq!(parse_command("ARCHIVEPASS"), None);
        assert_eq!(parse_command("ARCHIVEPASS secret"), Some(Command::ArchivePass("secret".into())));
        assert_eq!(parse_command("OPENENTRY"), None);
        assert_eq!(
            parse_command("OPENENTRY dir/caf\u{e9}.txt"),
            Some(Command::OpenEntry("dir/caf\u{e9}.txt".into()))
        );
    }

    #[test]
    fn default_extract_dest_uses_the_archive_name_without_extension() {
        assert_eq!(App::default_extract_dest("D:\\x\\a.zip").as_deref(), Some("D:\\x\\a"));
        assert_eq!(App::default_extract_dest("D:\\x\\a.tar.gz").as_deref(), Some("D:\\x\\a"));
        assert_eq!(App::default_extract_dest("D:\\x\\a.TGZ").as_deref(), Some("D:\\x\\a"));
        assert_eq!(App::default_extract_dest("D:\\x\\a.7z").as_deref(), Some("D:\\x\\a"));
        assert_eq!(App::default_extract_dest("D:\\x\\plain").as_deref(), Some("D:\\x\\plain"));
    }

    #[test]
    fn default_extract_dest_avoids_an_existing_folder() {
        let dir = std::env::temp_dir().join(format!("coredir-unit-dest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("pack")).unwrap();
        let zip = dir.join("pack.zip");
        let zip_s = zip.to_string_lossy().into_owned();
        let two = dir.join("pack (2)");
        let two_s = two.to_string_lossy().into_owned();
        assert_eq!(App::default_extract_dest(&zip_s).as_deref(), Some(two_s.as_str()));
        std::fs::create_dir_all(&two).unwrap();
        let three = dir.join("pack (3)");
        let three_s = three.to_string_lossy().into_owned();
        assert_eq!(App::default_extract_dest(&zip_s).as_deref(), Some(three_s.as_str()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn theme_fade_steps_from_start_to_target_and_ends() {
        let from = theme::LIGHT;
        let to = theme::DARK;
        let (c0, done0) = theme_fade_step(&from, &to, 0.0);
        assert_eq!(c0, from);
        assert!(!done0);
        let (mid, done_mid) = theme_fade_step(&from, &to, THEME_FADE_MS * 0.5);
        assert!(!done_mid);
        assert!(mid != from && mid != to);
        assert!(mid.bg.r < from.bg.r && mid.bg.r > to.bg.r);
        let (c1, done1) = theme_fade_step(&from, &to, THEME_FADE_MS);
        assert_eq!(c1, to);
        assert!(done1);
        let (c2, done2) = theme_fade_step(&from, &to, THEME_FADE_MS * 2.0);
        assert_eq!(c2, to);
        assert!(done2);
    }

    #[test]
    fn theme_fade_retarget_starts_from_the_shown_colors() {
        let from = theme::LIGHT;
        let to = theme::DARK;
        let (mid, _) = theme_fade_step(&from, &to, THEME_FADE_MS * 0.3);
        // F7 again mid-fade: the new fade starts at the colors on screen.
        let (start, done) = theme_fade_step(&mid, &from, 0.0);
        assert_eq!(start, mid);
        assert!(!done);
        let (end, done) = theme_fade_step(&mid, &from, THEME_FADE_MS);
        assert_eq!(end, from);
        assert!(done);
    }

    #[test]
    fn theme_toggle_switches_light_and_dark() {
        assert_eq!(toggled_theme(ThemeSetting::Light), ThemeSetting::Dark);
        assert_eq!(toggled_theme(ThemeSetting::Dark), ThemeSetting::Light);
        // A window that follows Windows resolves to light or dark first.
        assert_eq!(toggled_theme(ThemeSetting::System), ThemeSetting::Dark);
    }

    #[test]
    fn parse_command_2a_leftover_verbs() {
        assert_eq!(parse_command("ADDRTYPE D:\\wo"), Some(Command::AddrType("D:\\wo".into())));
        assert_eq!(parse_command("ADDRTYPE"), None);
        assert_eq!(parse_command("INDEXSTATUS"), Some(Command::IndexStatus));
        assert_eq!(parse_command("INDEX"), Some(Command::IndexStatus));
        assert_eq!(parse_command("INDEX extra"), None);
        assert_eq!(parse_command("INDEXREBUILD"), Some(Command::IndexRebuild(None)));
        assert_eq!(parse_command("INDEXREBUILD D"), Some(Command::IndexRebuild(Some("D".into()))));
    }

    #[test]
    fn content_prefix_routes_to_content_search() {
        assert_eq!(content_query("content:invoice"), Some("invoice".into()));
        assert_eq!(
            content_query("CONTENT: \"annual budget\" from:d03"),
            Some("\"annual budget\" from:d03".into())
        );
        assert_eq!(content_query("content:"), Some(String::new()));
        assert_eq!(content_query("contented"), None);
        assert_eq!(content_query("invoice content:plan"), None);
        assert_eq!(content_query("  content: report  "), Some("report".into()));
    }

    #[test]
    fn parse_command_phase3_verbs() {
        assert_eq!(
            parse_command("CONTENTINDEX D:\\docs"),
            Some(Command::Phase3(P3Cmd::ContentIndex("D:\\docs".into())))
        );
        assert_eq!(
            parse_command("CONTENTSEARCH invoice"),
            Some(Command::Phase3(P3Cmd::ContentSearch("invoice".into())))
        );
        assert_eq!(parse_command("CONTENTSTATUS"), Some(Command::Phase3(P3Cmd::ContentStatus)));
        assert_eq!(
            parse_command("VERSIONRESTORE D:\\a.txt|3"),
            Some(Command::Phase3(P3Cmd::VersionRestore("D:\\a.txt".into(), 3)))
        );
        assert_eq!(parse_command("VAULT on"), Some(Command::Phase3(P3Cmd::VaultOn(true))));
        assert_eq!(
            parse_command("VAULTADD D:\\a.txt|D:\\b.txt"),
            Some(Command::Phase3(P3Cmd::VaultAdd(vec!["D:\\a.txt".into(), "D:\\b.txt".into()])))
        );
        assert_eq!(
            parse_command("JOBSAVE mirror|D:\\s|D:\\t|Daily"),
            Some(Command::Phase3(P3Cmd::JobSave {
                kind: "mirror".into(),
                source: "D:\\s".into(),
                target: "D:\\t".into(),
                name: "Daily".into(),
                schedule: "".into(),
            }))
        );
        assert_eq!(parse_command("PANEL jobs"), Some(Command::Panel(Some("jobs".into()))));
        assert_eq!(parse_command("PANEL close"), Some(Command::Panel(None)));
        assert_eq!(parse_command("PANEL"), Some(Command::Panel(None)));
        assert_eq!(parse_command("PANEL nope"), None);
        assert_eq!(parse_command("PANELCLICK 3"), Some(Command::PanelClick(3)));
        assert_eq!(parse_command("PANELCLICK x"), None);
        assert_eq!(parse_command("PANELFIELD 1|D:\\src"), Some(Command::PanelField(1, "D:\\src".into())));
        assert_eq!(parse_command("PANELFIELD 12|a"), None);
        assert_eq!(parse_command("SHIFTDELETE"), Some(Command::ShiftDelete));
        assert_eq!(parse_command("SHIFTDELETE now"), None);
        assert_eq!(parse_command("SELECT beta.txt"), Some(Command::Select("beta.txt".into())));
        assert_eq!(parse_command("NOTACOMMAND"), None);
        assert_eq!(parse_command("VAULT maybe"), None);
        // Settings helper: skip-list options map to ScanOptions.
        let mut s = Settings::default();
        s.index_skip_off = "build,dist".into();
        s.index_skips = "my cache".into();
        let o = index_scan_options(&s);
        assert!(o.skip_dirs.iter().any(|x| x.eq_ignore_ascii_case("node_modules")));
        assert!(!o.skip_dirs.iter().any(|x| x.eq_ignore_ascii_case("build")));
        assert!(o.skip_dirs.iter().any(|x| x == "my cache"));
        s.index_skip_defaults = false;
        let o = index_scan_options(&s);
        assert_eq!(o.skip_dirs, vec!["my cache".to_string()]);
    }

    #[test]
    fn parse_command_1b_verbs_still_work() {
        assert_eq!(parse_command("QUIT"), Some(Command::Quit));
        assert_eq!(parse_command("STATUS"), Some(Command::Status));
        assert_eq!(parse_command("DISMISS"), Some(Command::Dismiss));
        assert_eq!(parse_command("OPEN D:\\work"), Some(Command::Open("D:\\work".into())));
        assert_eq!(parse_command("SCROLL 50000"), Some(Command::Scroll(50000)));
        assert_eq!(parse_command("SORT size desc"), Some(Command::Sort(SortKey::Size, true)));
        assert_eq!(parse_command("FOLDERS off"), Some(Command::Folders(false)));
        assert_eq!(parse_command("RESIZE 1600x1000"), Some(Command::Resize(1600, 1000)));
        assert_eq!(parse_command("WHAT"), None);
        assert_eq!(parse_command("SCROLL x"), None);
    }

    #[test]
    fn parse_command_d108_verbs() {
        assert_eq!(parse_command("TERMINAL"), Some(Command::Terminal));
        assert_eq!(parse_command("TERMINAL extra"), None);
        assert_eq!(parse_command("COPYPATH"), Some(Command::CopyPath));
        assert_eq!(parse_command("DUPLICATE"), Some(Command::Duplicate));
        assert_eq!(parse_command("UPDATE"), Some(Command::Update(UpdateCmd::Check { force: true })));
        assert_eq!(parse_command("UPDATE check"), Some(Command::Update(UpdateCmd::Check { force: true })));
        assert_eq!(parse_command("UPDATE download"), Some(Command::Update(UpdateCmd::Download)));
        assert_eq!(parse_command("UPDATE skip"), Some(Command::Update(UpdateCmd::Skip)));
        assert_eq!(parse_command("UPDATE nope"), None);
        assert_eq!(parse_command("PANEL updates"), Some(Command::Panel(Some("updates".into()))));
        assert_eq!(parse_command("PANEL update"), Some(Command::Panel(Some("update".into()))));
    }

    #[test]
    fn duplicate_copy_tree_keeps_files_and_content() {
        let dir = std::env::temp_dir().join(format!(
            "coredir-dup-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        let src = dir.join("tree");
        std::fs::create_dir_all(src.join("sub")).unwrap();
        std::fs::write(src.join("a.txt"), "alpha").unwrap();
        std::fs::write(src.join("sub").join("b.txt"), "beta").unwrap();
        let dst = dir.join("tree - Copy");
        copy_dir_recursive(&src, &dst).unwrap();
        assert_eq!(std::fs::read_to_string(dst.join("a.txt")).unwrap(), "alpha");
        assert_eq!(std::fs::read_to_string(dst.join("sub").join("b.txt")).unwrap(), "beta");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

