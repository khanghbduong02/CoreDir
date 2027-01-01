//! Shell integration for Phase 1D/1F: shell icons through the system image
//! list on a worker thread, the context menu worker (real `IContextMenu`, a
//! synthetic 20-handler menu for the benchmark, and a simulated hung handler
//! that the UI catches after 1.9 s) and the per-user shell entry helpers.

use coredir_ui::icons::IconImage;
use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use windows::core::{PCSTR, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ,
};
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    SHDoDragDrop, SHFree, SHGetDesktopFolder, SHGetFileInfoW, SHGetImageList, SHParseDisplayName, CMF_NORMAL,
    CMINVOKECOMMANDINFO, IContextMenu, SHGFI_SYSICONINDEX, SHGFI_USEFILEATTRIBUTES, SHFILEINFOW,
    SHIL_EXTRALARGE, SHIL_SMALL,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyIcon, DestroyMenu, GetIconInfo, GetMenuItemCount,
    PostMessageW, TrackPopupMenuEx, HICON, HMENU, ICONINFO, MF_POPUP, MF_SEPARATOR, MF_STRING, SW_SHOWNORMAL,
    TPM_RETURNCMD, TPM_RIGHTBUTTON,
};

/// Command ids of CoreDir's own items added to the real shell context menu
/// (above the shell handler range 1..=0x7FFF).
pub const MENU_VERSIONS_ID: u32 = 0x8F01;
pub const MENU_EXTRACT_ID: u32 = 0x8F02;
// CoreDir's own commands added to the real shell menu (D-109); each maps to
// the same action as the fallback menu id of the same name.
pub const MENU_BATCH_ID: u32 = 0x8F03;
pub const MENU_COMPRESS_ID: u32 = 0x8F04;
pub const MENU_SHARE_ID: u32 = 0x8F05;
pub const MENU_OPENWITH_ID: u32 = 0x8F06;
pub const MENU_PIN_ID: u32 = 0x8F07;
pub const MENU_NEW_FOLDER_ID: u32 = 0x8F08;
pub const MENU_NEW_TXT_ID: u32 = 0x8F09;
pub const MENU_NEW_RTF_ID: u32 = 0x8F0A;
pub const MENU_NEW_MD_ID: u32 = 0x8F0B;
pub const MENU_NEW_BMP_ID: u32 = 0x8F0C;
pub const MENU_NEW_ZIP_ID: u32 = 0x8F0D;
/// Command ids of the popup menu shown inside an archive folder.
pub const ARCHIVE_MENU_EXTRACT_ALL: u32 = 1;
pub const ARCHIVE_MENU_EXTRACT_SEL: u32 = 2;
pub const ARCHIVE_MENU_CANCEL: u32 = 3;

/// Time the UI waits for a shell handler before it shows the basic menu.
pub const MENU_TIMEOUT_MS: u64 = 1900;
/// Number of handlers in the synthetic menu of the benchmark.
pub const TEST20_HANDLERS: usize = 20;
/// The simulated hung handler sleeps this long (the bench kills the helper
/// long before it returns, and the leaked worker thread simply ends with the
/// process).
pub const HANG_SLEEP_MS: u64 = 4000;

// ---------------------------------------------------------------------------
// Icons
// ---------------------------------------------------------------------------

/// Icon class for a row: folders share the folder icon, files share one icon
/// per extension, and a few types (programs, shortcuts) use their own file
/// icon. Returns `(class, needs_full_path)`.
pub fn icon_class_for(name: &str, is_dir: bool) -> (String, bool) {
    if is_dir {
        return ("dir".to_string(), true);
    }
    let ext = match name.rsplit_once('.') {
        Some((stem, e)) if !stem.is_empty() && !e.is_empty() => e.to_ascii_lowercase(),
        _ => String::new(),
    };
    match ext.as_str() {
        "exe" | "lnk" | "ico" | "cur" | "ani" | "url" => ("path".to_string(), true),
        "" => ("file".to_string(), false),
        _ => (format!("ext:{ext}"), false),
    }
}

unsafe fn hicon_to_image(hicon: HICON) -> Option<IconImage> {
    let mut ii = ICONINFO::default();
    GetIconInfo(hicon, &mut ii).ok()?;
    let mut out: Option<IconImage> = None;
    if !ii.hbmColor.is_invalid() {
        let mut bm = BITMAP::default();
        let got = GetObjectW(
            HGDIOBJ(ii.hbmColor.0),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bm as *mut BITMAP as *mut c_void),
        );
        let w = bm.bmWidth;
        let h = bm.bmHeight;
        if got > 0 && w > 0 && h > 0 && w <= 256 && h <= 256 {
            let mut bmi = BITMAPINFO::default();
            bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bmi.bmiHeader.biWidth = w;
            bmi.bmiHeader.biHeight = -h; // top-down
            bmi.bmiHeader.biPlanes = 1;
            bmi.bmiHeader.biBitCount = 32;
            bmi.bmiHeader.biCompression = BI_RGB.0 as u32;
            let mut pixels = vec![0u8; (w * h * 4) as usize];
            let dc = CreateCompatibleDC(None);
            let lines = GetDIBits(
                dc,
                ii.hbmColor,
                0,
                h as u32,
                Some(pixels.as_mut_ptr() as *mut c_void),
                &mut bmi,
                DIB_RGB_COLORS,
            );
            let _ = DeleteDC(dc);
            if lines > 0 {
                // Icons without an alpha channel: make every non-black pixel
                // opaque so the icon does not vanish in AlphaBlend.
                let any_alpha = pixels.chunks_exact(4).any(|p| p[3] != 0);
                if !any_alpha {
                    for p in pixels.chunks_exact_mut(4) {
                        let lum = p[0].max(p[1]).max(p[2]);
                        p[3] = if lum > 0 { 255 } else { 0 };
                    }
                }
                // Premultiply for AlphaBlend and Direct2D.
                for p in pixels.chunks_exact_mut(4) {
                    let a = p[3] as u32;
                    p[0] = ((p[0] as u32 * a + 127) / 255) as u8;
                    p[1] = ((p[1] as u32 * a + 127) / 255) as u8;
                    p[2] = ((p[2] as u32 * a + 127) / 255) as u8;
                }
                out = Some(IconImage { width: w as u16, height: h as u16, bgra: pixels });
            }
        }
    }
    let _ = DeleteObject(HGDIOBJ(ii.hbmColor.0));
    let _ = DeleteObject(HGDIOBJ(ii.hbmMask.0));
    out
}

fn icon_index(class: &str, full_path: &str, is_dir: bool) -> Option<i32> {
    unsafe {
        let mut shfi = SHFILEINFOW::default();
        let sz = std::mem::size_of::<SHFILEINFOW>() as u32;
        let ok = if class == "dir" || class == "path" {
            let wide: Vec<u16> = full_path.encode_utf16().chain(std::iter::once(0)).collect();
            let attr = if is_dir { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_NORMAL };
            SHGetFileInfoW(PCWSTR(wide.as_ptr()), attr, Some(&mut shfi), sz, SHGFI_SYSICONINDEX)
        } else {
            // Generic icon for an extension: a fake name with file attributes.
            let fake = match class.strip_prefix("ext:") {
                Some(ext) => format!("coredir.{ext}"),
                None => "coredir".to_string(),
            };
            let wide: Vec<u16> = fake.encode_utf16().chain(std::iter::once(0)).collect();
            SHGetFileInfoW(
                PCWSTR(wide.as_ptr()),
                FILE_ATTRIBUTE_NORMAL,
                Some(&mut shfi),
                sz,
                SHGFI_SYSICONINDEX | SHGFI_USEFILEATTRIBUTES,
            )
        };
        if ok == 0 {
            None
        } else {
            Some(shfi.iIcon)
        }
    }
}

/// Load one icon from the system image list: small (16 px) for the details
/// list, extra-large (48 px) for the grid. Runs on the icon worker.
pub fn load_icon_image(class: &str, full_path: &str, is_dir: bool, large: bool) -> Option<IconImage> {
    let idx = icon_index(class, full_path, is_dir)?;
    unsafe {
        let list: IImageList = SHGetImageList(if large { SHIL_EXTRALARGE as i32 } else { SHIL_SMALL as i32 }).ok()?;
        let hicon = list.GetIcon(idx, ILD_TRANSPARENT.0 as u32).ok()?;
        let img = hicon_to_image(hicon);
        let _ = DestroyIcon(hicon);
        img
    }
}

pub struct IconJob {
    pub key: String,
    pub class: String,
    pub path: String,
    pub is_dir: bool,
    pub large: bool,
}

pub struct IconDone {
    pub key: String,
    pub image: Option<IconImage>,
}

/// Start the icon worker: it reads icons from the shell image list and posts
/// `notify_msg` after each result.
pub fn spawn_icon_worker(hwnd: HWND, notify_msg: u32) -> (Sender<IconJob>, Receiver<IconDone>) {
    let (job_tx, job_rx) = channel::<IconJob>();
    let (done_tx, done_rx) = channel::<IconDone>();
    let bits = hwnd.0 as isize;
    let _ = std::thread::Builder::new().name("icons".into()).spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        while let Ok(job) = job_rx.recv() {
            let image = load_icon_image(&job.class, &job.path, job.is_dir, job.large);
            if done_tx.send(IconDone { key: job.key, image }).is_ok() {
                unsafe {
                    let _ = PostMessageW(HWND(bits as *mut c_void), notify_msg, WPARAM(0), LPARAM(0));
                }
            }
        }
    });
    (job_tx, done_rx)
}

// ---------------------------------------------------------------------------
// Context menu worker
// ---------------------------------------------------------------------------

/// One built menu. `hmenu` is a live Win32 popup menu when `ok && hmenu != 0`.
#[derive(Clone, Debug)]
pub struct MenuResult {
    pub gen: u64,
    pub real: bool,
    pub ok: bool,
    pub error: Option<String>,
    pub hmenu: isize,
    pub items: u32,
    pub ms: f64,
}

pub enum MenuCmd {
    BuildTest { handlers: usize, hang_ms: u64, gen: u64 },
    BuildReal { target: String, gen: u64 },
    Invoke(u32),
    Destroy,
}

#[derive(Default)]
struct MenuSlot {
    results: Mutex<VecDeque<MenuResult>>,
    cv: Condvar,
}

/// Shared result slot filled by the menu worker; the UI drains it on
/// `WM_APP_MENU` and the helper commands wait on the condition variable.
#[derive(Clone)]
pub struct MenuResults(Arc<MenuSlot>);

impl MenuResults {
    pub fn new() -> Self {
        Self(Arc::new(MenuSlot::default()))
    }

    pub fn push(&self, r: MenuResult) {
        self.0.results.lock().unwrap().push_back(r);
        self.0.cv.notify_all();
    }

    /// Remove the result for generation `gen`, if it is already here.
    pub fn take(&self, gen: u64) -> Option<MenuResult> {
        let mut q = self.0.results.lock().unwrap();
        let pos = q.iter().position(|r| r.gen == gen)?;
        q.remove(pos)
    }

    /// Drop results of older generations (their menus are destroyed by the
    /// worker on the next request).
    pub fn drop_stale(&self, keep_gen: u64) {
        let mut q = self.0.results.lock().unwrap();
        q.retain(|r| r.gen == keep_gen);
    }

    /// Wait for the result of generation `gen` (used by helper commands with
    /// a bounded timeout; the UI thread only waits a few ms here for a real
    /// menu build, never while a handler is hung).
    pub fn wait(&self, gen: u64, timeout: Duration) -> Option<MenuResult> {
        let deadline = Instant::now() + timeout;
        let mut q = self.0.results.lock().unwrap();
        loop {
            if let Some(pos) = q.iter().position(|r| r.gen == gen) {
                return Some(q.remove(pos).unwrap());
            }
            let now = Instant::now();
            if now >= deadline {
                return None;
            }
            let (guard, _) = self.0.cv.wait_timeout(q, deadline - now).unwrap();
            q = guard;
        }
    }
}

pub struct MenuWorker {
    pub tx: Sender<MenuCmd>,
    pub results: MenuResults,
}

struct CurMenu {
    icm: IContextMenu,
    hmenu: HMENU,
}

unsafe fn build_real_menu(target: &str) -> Result<(IContextMenu, HMENU, u32), String> {
    let desktop = SHGetDesktopFolder().map_err(|e| format!("SHGetDesktopFolder: {e}"))?;
    let wide: Vec<u16> = target.encode_utf16().chain(std::iter::once(0)).collect();
    let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
    SHParseDisplayName(PCWSTR(wide.as_ptr()), None, &mut pidl, 0, None)
        .map_err(|e| format!("SHParseDisplayName: {e}"))?;
    if pidl.is_null() {
        return Err("SHParseDisplayName returned no item".into());
    }
    let cm: Result<IContextMenu, _> =
        desktop.GetUIObjectOf(HWND::default(), &[pidl as *const ITEMIDLIST], None);
    SHFree(Some(pidl as *const c_void));
    let cm = cm.map_err(|e| format!("GetUIObjectOf: {e}"))?;
    let hmenu = CreatePopupMenu().map_err(|e| format!("CreatePopupMenu: {e}"))?;
    if let Err(e) = cm.QueryContextMenu(hmenu, 0, 1, 0x7FFF, CMF_NORMAL) {
        let _ = DestroyMenu(hmenu);
        return Err(format!("QueryContextMenu: {e}"));
    }
    // CoreDir's own items after the shell items: Versions for any item, and
    // Extract all for an archive file (D-107).
    let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
    let versions = wide0("Versions...");
    let _ = AppendMenuW(hmenu, MF_STRING, MENU_VERSIONS_ID as usize, PCWSTR(versions.as_ptr()));
    let is_archive = coredir_archive::format_of(target).is_some()
        && std::fs::metadata(target).map(|m| m.is_file()).unwrap_or(false);
    if is_archive {
        let extract = wide0("Extract all...");
        let _ = AppendMenuW(hmenu, MF_STRING, MENU_EXTRACT_ID as usize, PCWSTR(extract.as_ptr()));
    }
    let extra: &[(u32, &str)] = &[
        (MENU_BATCH_ID, "Batch rename..."),
        (MENU_COMPRESS_ID, "Compress to ZIP"),
        (MENU_SHARE_ID, "Share"),
        (MENU_OPENWITH_ID, "Open with..."),
        (MENU_PIN_ID, "Pin / Unpin Quick Access"),
    ];
    for (id, text) in extra {
        let w = wide0(text);
        let _ = AppendMenuW(hmenu, MF_STRING, *id as usize, PCWSTR(w.as_ptr()));
    }
    if let Ok(newm) = CreatePopupMenu() {
        let sub: &[(u32, &str)] = &[
            (MENU_NEW_FOLDER_ID, "Folder"),
            (MENU_NEW_TXT_ID, "Text Document"),
            (MENU_NEW_RTF_ID, "Rich Text Document"),
            (MENU_NEW_MD_ID, "Markdown Document"),
            (MENU_NEW_BMP_ID, "Bitmap Image"),
            (MENU_NEW_ZIP_ID, "ZIP Archive"),
        ];
        for (id, text) in sub {
            let w = wide0(text);
            let _ = AppendMenuW(newm, MF_STRING, *id as usize, PCWSTR(w.as_ptr()));
        }
        let label = wide0("New file");
        let _ = AppendMenuW(hmenu, MF_POPUP, newm.0 as usize, PCWSTR(label.as_ptr()));
    }
    let items = GetMenuItemCount(hmenu).max(0) as u32;
    Ok((cm, hmenu, items))
}

unsafe fn invoke_real_menu(icm: &IContextMenu, hwnd: HWND, cmd: u32) {
    if cmd == 0 {
        return;
    }
    let mut info = CMINVOKECOMMANDINFO::default();
    info.cbSize = std::mem::size_of::<CMINVOKECOMMANDINFO>() as u32;
    info.hwnd = hwnd;
    info.lpVerb = PCSTR((cmd - 1) as usize as *const u8);
    info.nShow = SW_SHOWNORMAL.0;
    let _ = icm.InvokeCommand(&info);
}

/// Start the context menu worker. It is a COM single-threaded apartment: the
/// real `IContextMenu` is queried, tracked and invoked on this thread only.
pub fn spawn_menu_worker(hwnd: HWND, notify_msg: u32) -> MenuWorker {
    let (tx, rx) = channel::<MenuCmd>();
    let results = MenuResults::new();
    let res2 = results.clone();
    let bits = hwnd.0 as isize;
    let _ = std::thread::Builder::new().name("shell-menu".into()).spawn(move || {
        let hwnd = HWND(bits as *mut core::ffi::c_void);
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let mut cur: Option<CurMenu> = None;
        while let Ok(cmd) = rx.recv() {
            let r = match cmd {
                MenuCmd::Destroy => {
                    if let Some(c) = cur.take() {
                        unsafe {
                            let _ = DestroyMenu(c.hmenu);
                        }
                    }
                    None
                }
                MenuCmd::Invoke(cmd_id) => {
                    if let Some(c) = cur.take() {
                        unsafe {
                            invoke_real_menu(&c.icm, hwnd, cmd_id);
                            let _ = DestroyMenu(c.hmenu);
                        }
                    }
                    None
                }
                MenuCmd::BuildTest { handlers, hang_ms, gen } => {
                    if hang_ms > 0 {
                        // Simulated handler that never returns in time.
                        std::thread::sleep(Duration::from_millis(hang_ms));
                    }
                    let t = Instant::now();
                    let mut ok = true;
                    let mut items = 0u32;
                    unsafe {
                        match CreatePopupMenu() {
                            Ok(hm) => {
                                for i in 0..handlers {
                                    let text = format!("Handler {}", i + 1);
                                    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
                                    let _ = AppendMenuW(hm, MF_STRING, 1000 + i, PCWSTR(wide.as_ptr()));
                                }
                                items = GetMenuItemCount(hm).max(0) as u32;
                                let _ = DestroyMenu(hm);
                            }
                            Err(_) => ok = false,
                        }
                    }
                    Some(MenuResult { gen, real: false, ok, error: if ok { None } else { Some("CreatePopupMenu failed".into()) }, hmenu: 0, items, ms: t.elapsed().as_secs_f64() * 1000.0 })
                }
                MenuCmd::BuildReal { target, gen } => {
                    if let Some(c) = cur.take() {
                        unsafe {
                            let _ = DestroyMenu(c.hmenu);
                        }
                    }
                    let t = Instant::now();
                    let res = unsafe { build_real_menu(&target) };
                    let ms = t.elapsed().as_secs_f64() * 1000.0;
                    match res {
                        Ok((icm, hmenu, items)) => {
                            let h = hmenu.0 as isize;
                            cur = Some(CurMenu { icm, hmenu });
                            Some(MenuResult { gen, real: true, ok: true, error: None, hmenu: h, items, ms })
                        }
                        Err(e) => Some(MenuResult { gen, real: true, ok: false, error: Some(e), hmenu: 0, items: 0, ms }),
                    }
                }
            };
            if let Some(r) = r {
                res2.push(r);
                unsafe {
                    let _ = PostMessageW(HWND(bits as *mut c_void), notify_msg, WPARAM(0), LPARAM(0));
                }
            }
        }
    });
    MenuWorker { tx, results }
}

/// Show a popup menu at screen pixel position (x, y) and return the chosen
/// command id (0 = cancelled). Must run on the UI thread.
pub fn track_popup(hwnd: HWND, hmenu: isize, x_px: i32, y_px: i32) -> u32 {
    unsafe {
        TrackPopupMenuEx(
            HMENU(hmenu as *mut c_void),
            TPM_RETURNCMD.0 | TPM_RIGHTBUTTON.0,
            x_px,
            y_px,
            hwnd,
            None,
        )
        .0 as u32
    }
}

/// Basic fallback menu (used when the shell handler does not answer in time).
/// Returns the chosen command id: 1 Open, 2 Open in new window, 3 Copy,
/// 4 Cut, 5 Rename, 6 Recycle, 7 Properties, 8 New folder, 9 Refresh,
/// 10 Versions..., 11 Open in Terminal, 12 Copy path, 13 Duplicate,
/// 14 New text file, 15 Check for updates..., 16 Batch rename...,
/// 17 Compress to ZIP, 18 Share, 19 Open with..., 20 Pin/Unpin Quick Access,
/// 21 New rich text document, 22 New markdown document, 23 New bitmap image,
/// 24 New ZIP archive.
pub fn show_basic_menu(hwnd: HWND, x_px: i32, y_px: i32) -> u32 {
    unsafe {
        let Ok(hm) = CreatePopupMenu() else { return 0 };
        let sep = |hm: HMENU| {
            let _ = AppendMenuW(hm, MF_SEPARATOR, 0, PCWSTR::null());
        };
        let item = |hm: HMENU, id: u32, text: &str| {
            let w = wide0(text);
            let _ = AppendMenuW(hm, MF_STRING, id as usize, PCWSTR(w.as_ptr()));
        };
        item(hm, 1, "Open");
        item(hm, 2, "Open in new window");
        sep(hm);
        item(hm, 3, "Copy");
        item(hm, 4, "Cut");
        item(hm, 5, "Rename");
        item(hm, 16, "Batch rename...");
        item(hm, 6, "Delete");
        item(hm, 17, "Compress to ZIP");
        sep(hm);
        // New submenu with the item types File Explorer offers and more.
        if let Ok(newm) = CreatePopupMenu() {
            item(newm, 8, "Folder");
            sep(newm);
            item(newm, 14, "Text Document");
            item(newm, 21, "Rich Text Document");
            item(newm, 22, "Markdown Document");
            item(newm, 23, "Bitmap Image");
            item(newm, 24, "ZIP Archive");
            let label = wide0("New");
            let _ = AppendMenuW(hm, MF_POPUP, newm.0 as usize, PCWSTR(label.as_ptr()));
        }
        sep(hm);
        item(hm, 18, "Share");
        item(hm, 19, "Open with...");
        item(hm, 20, "Pin / Unpin Quick Access");
        sep(hm);
        item(hm, 7, "Properties");
        item(hm, 10, "Versions...");
        item(hm, 11, "Open in Terminal");
        item(hm, 12, "Copy path");
        item(hm, 13, "Duplicate");
        item(hm, 9, "Refresh");
        sep(hm);
        item(hm, 15, "Check for updates...");
        let cmd = TrackPopupMenuEx(hm, TPM_RETURNCMD.0 | TPM_RIGHTBUTTON.0, x_px, y_px, hwnd, None).0 as u32;
        let _ = DestroyMenu(hm);
        cmd
    }
}

/// Drive right-click menu command ids (D-111).
pub const DRIVE_MENU_OPEN: u32 = 1;
pub const DRIVE_MENU_FORMAT: u32 = 2;
pub const DRIVE_MENU_DISKMGMT: u32 = 3;

/// Popup menu of a sidebar drive: Open, Format... and Disk Management.
/// Returns the chosen command id (0 = cancelled). Must run on the UI thread.
pub fn show_drive_menu(hwnd: HWND, x_px: i32, y_px: i32) -> u32 {
    unsafe {
        let Ok(hm) = CreatePopupMenu() else { return 0 };
        let item = |hm: HMENU, id: u32, text: &str| {
            let w = wide0(text);
            let _ = AppendMenuW(hm, MF_STRING, id as usize, PCWSTR(w.as_ptr()));
        };
        item(hm, DRIVE_MENU_OPEN, "Open");
        let _ = AppendMenuW(hm, MF_SEPARATOR, 0, PCWSTR::null());
        item(hm, DRIVE_MENU_FORMAT, "Format...");
        item(hm, DRIVE_MENU_DISKMGMT, "Disk Management");
        let cmd = TrackPopupMenuEx(hm, TPM_RETURNCMD.0 | TPM_RIGHTBUTTON.0, x_px, y_px, hwnd, None).0 as u32;
        let _ = DestroyMenu(hm);
        cmd
    }
}

// SHFormatDrive opens the Windows Format dialog for one drive letter
// (0 = A:, 1 = B:, ...). It is exported by shell32 but not in the windows
// crate bindings, so declare it here.
#[link(name = "shell32")]
extern "system" {
    fn SHFormatDrive(hwnd: HWND, drive: u32, fmt_id: u32, options: u32) -> u32;
}

/// Open the Windows Format dialog for a drive index (0 = A:). The user still
/// has to confirm the format in the Windows dialog; nothing is formatted here.
pub fn format_drive(hwnd: HWND, drive_index: u32) {
    const SHFMT_ID_DEFAULT: u32 = 0xFFFF;
    unsafe {
        let _ = SHFormatDrive(hwnd, drive_index, SHFMT_ID_DEFAULT, 0);
    }
}

/// Popup menu shown when Right-click is used inside an archive folder:
/// 1 = extract all to the folder next to the archive, 2 = extract selected,
/// 3 = cancel the running extraction (only offered while one runs).
pub fn show_archive_menu(hwnd: HWND, x_px: i32, y_px: i32, running: bool) -> u32 {
    unsafe {
        let Ok(hm) = CreatePopupMenu() else { return 0 };
        let mut items: Vec<(u32, &str)> = vec![
            (ARCHIVE_MENU_EXTRACT_ALL, "Extract all to a folder next to the archive"),
            (ARCHIVE_MENU_EXTRACT_SEL, "Extract selected to that folder"),
        ];
        if running {
            items.push((ARCHIVE_MENU_CANCEL, "Cancel extraction"));
        }
        for (id, text) in items {
            let wide = wide0(text);
            let _ = AppendMenuW(hm, MF_STRING, id as usize, PCWSTR(wide.as_ptr()));
        }
        let cmd = TrackPopupMenuEx(hm, TPM_RETURNCMD.0 | TPM_RIGHTBUTTON.0, x_px, y_px, hwnd, None).0 as u32;
        let _ = DestroyMenu(hm);
        cmd
    }
}

// ---------------------------------------------------------------------------
// Warm helper process
// ---------------------------------------------------------------------------

pub const HELPER_STOP_EVENT: &str = "Local\\CoreDir.HelperStop";

/// Body of `coredir.exe --helper`: one helper per session, waits on the stop
/// event until the window sets it or `idle_ms` passes. No window is created.
pub fn helper_main(idle_ms: u64) -> i32 {
    use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
    let name = wide0(HELPER_STOP_EVENT);
    let Ok(ev) = (unsafe { CreateEventW(None, true, false, PCWSTR(name.as_ptr())) }) else {
        return 0;
    };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe {
            let _ = CloseHandle(ev);
        }
        return 0;
    }
    unsafe {
        let _ = WaitForSingleObject(ev, idle_ms.min(u32::MAX as u64) as u32);
        let _ = CloseHandle(ev);
    }
    0
}

/// Ask a running helper to exit (called when a window starts).
pub fn signal_helper_stop() {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenEventW, SetEvent, EVENT_MODIFY_STATE};
    let name = wide0(HELPER_STOP_EVENT);
    if let Ok(ev) = unsafe { OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(name.as_ptr())) } {
        unsafe {
            let _ = SetEvent(ev);
            let _ = CloseHandle(ev);
        }
    }
}

/// Start `coredir.exe --helper` detached, without a console window.
pub fn spawn_helper(exe: &std::path::Path) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new(exe)
        .arg("--helper")
        .creation_flags(0x0800_0000 | 0x0000_0008)
        .spawn();
}

/// True when Windows is set to dark mode for apps (AppsUseLightTheme = 0).
pub fn system_prefers_dark() -> bool {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let sub = wide0("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    let name = wide0("AppsUseLightTheme");
    let mut val: u32 = 1;
    let mut size: u32 = 4;
    let err = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut val as *mut u32 as *mut c_void),
            Some(&mut size),
        )
    };
    err.0 == 0 && val == 0
}

// ---------------------------------------------------------------------------
// Per-user shell entry ("Open folder with CoreDir") and the hotkey spec
// ---------------------------------------------------------------------------

pub const SHELL_KEY: &str = "Software\\Classes\\Directory\\shell\\CoreDir";

fn wide0(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn reg_set_str(subkey: &str, value: Option<&str>, data: &str) -> Result<(), String> {
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_WRITE,
        REG_OPTION_NON_VOLATILE, REG_SZ,
    };
    unsafe {
        let key = wide0(subkey);
        let mut hkey = HKEY::default();
        let err = RegCreateKeyExW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr()), 0, PCWSTR::null(), REG_OPTION_NON_VOLATILE, KEY_WRITE, None, &mut hkey, None);
        if err.0 != 0 {
            return Err(format!("RegCreateKeyExW failed ({})", err.0));
        }
        let vname = value.map(wide0);
        let data_w = wide0(data);
        let err = RegSetValueExW(
            hkey,
            match &vname {
                Some(v) => PCWSTR(v.as_ptr()),
                None => PCWSTR::null(),
            },
            0,
            REG_SZ,
            Some(std::slice::from_raw_parts(data_w.as_ptr() as *const u8, data_w.len() * 2)),
        );
        let _ = RegCloseKey(hkey);
        if err.0 != 0 {
            return Err(format!("RegSetValueExW failed ({})", err.0));
        }
        Ok(())
    }
}

/// Add the per-user folder context menu entry (no admin rights needed).
pub fn install_shell_entry(exe: &str) -> Result<(), String> {
    reg_set_str(SHELL_KEY, None, "Open folder with CoreDir")?;
    reg_set_str(SHELL_KEY, Some("Icon"), &format!("\"{exe}\",0"))?;
    reg_set_str(&format!("{SHELL_KEY}\\command"), None, &format!("\"{exe}\" \"%1\""))?;
    Ok(())
}

/// Remove the per-user folder context menu entry.
pub fn uninstall_shell_entry() -> Result<(), String> {
    use windows::Win32::System::Registry::{RegDeleteTreeW, HKEY_CURRENT_USER};
    unsafe {
        let key = wide0(SHELL_KEY);
        let err = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr()));
        // ERROR_FILE_NOT_FOUND (2) means it was not installed: fine.
        if err.0 != 0 && err.0 != 2 {
            return Err(format!("RegDeleteTreeW failed ({})", err.0));
        }
    }
    Ok(())
}

/// True when the per-user context menu entry exists.
pub fn shell_entry_installed() -> bool {
    use windows::Win32::System::Registry::{RegCloseKey, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_READ};
    unsafe {
        let key = wide0(SHELL_KEY);
        let mut hkey = HKEY::default();
        let err = RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr()), 0, KEY_READ, &mut hkey);
        if err.0 == 0 {
            let _ = RegCloseKey(hkey);
            true
        } else {
            false
        }
    }
}

/// Parse a hotkey spec like "Ctrl+Alt+E" into (modifiers, virtual key).
/// Returns None for an empty spec (off) or invalid text.
/// Put `text` on the system clipboard as Unicode text (search: copy path).
pub fn set_clipboard_text(hwnd: HWND, text: &str) -> bool {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::System::Ole::CF_UNICODETEXT;
    if text.is_empty() {
        return false;
    }
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = wide.len() * 2;
    unsafe {
        if OpenClipboard(hwnd).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let Ok(h) = GlobalAlloc(GMEM_MOVEABLE, bytes) else {
            let _ = CloseClipboard();
            return false;
        };
        let p = GlobalLock(h);
        if p.is_null() {
            let _ = CloseClipboard();
            return false;
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), p as *mut u16, wide.len());
        let _ = GlobalUnlock(h);
        let ok = SetClipboardData(CF_UNICODETEXT.0 as u32, HANDLE(h.0)).is_ok();
        let _ = CloseClipboard();
        ok
    }
}

/// Open Explorer with the item selected (`/select,<path>`).
pub fn reveal_in_explorer(path: &str) -> bool {
    if path.is_empty() {
        return false;
    }
    std::process::Command::new("explorer")
        .arg(format!("/select,{path}"))
        .spawn()
        .is_ok()
}

pub fn parse_hotkey(spec: &str) -> Option<(u32, u32)> {
    let spec = spec.trim();
    if spec.is_empty() {
        return None;
    }
    let mut mods = 0u32;
    let mut key: Option<u32> = None;
    for part in spec.split('+').map(|p| p.trim()) {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => mods |= 0x2,      // MOD_CONTROL
            "alt" => mods |= 0x1,                   // MOD_ALT
            "shift" => mods |= 0x4,                 // MOD_SHIFT
            "win" => mods |= 0x8,                   // MOD_WIN
            _ => {
                if key.is_some() {
                    return None;
                }
                let up = part.to_ascii_uppercase();
                let mut chars = up.chars();
                let c = chars.next()?;
                if chars.next().is_some() {
                    return None;
                }
                if c.is_ascii_alphanumeric() {
                    key = Some(c as u32);
                } else {
                    return None;
                }
            }
        }
    }
    let k = key?;
    if mods == 0 {
        return None;
    }
    Some((mods, k))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_classes() {
        assert_eq!(icon_class_for("docs", true), ("dir".into(), true));
        assert_eq!(icon_class_for("photo.JPG", false), ("ext:jpg".into(), false));
        assert_eq!(icon_class_for("README", false), ("file".into(), false));
        assert_eq!(icon_class_for(".gitignore", false), ("file".into(), false));
        assert_eq!(icon_class_for("app.exe", false), ("path".into(), true));
    }

    #[test]
    fn hotkey_specs() {
        assert_eq!(parse_hotkey("Ctrl+Alt+E"), Some((0x3, 'E' as u32)));
        assert_eq!(parse_hotkey("ctrl+shift+k"), Some((0x6, 'K' as u32)));
        assert_eq!(parse_hotkey("E"), None);
        assert_eq!(parse_hotkey(""), None);
        assert_eq!(parse_hotkey("Ctrl+F1"), None);
        assert_eq!(parse_hotkey("Ctrl+Alt+Foo"), None);
        assert_eq!(parse_hotkey("Ctrl+Alt"), None);
    }
}
// ---------------------------------------------------------------------------
// Drag and drop (D-109)
// ---------------------------------------------------------------------------

/// Minimal drop source: finishes on button release, cancels on Esc, and
/// asks the shell for the standard drag cursor.
#[windows::core::implement(windows::Win32::System::Ole::IDropSource)]
struct DirDropSource;

impl windows::Win32::System::Ole::IDropSource_Impl for DirDropSource_Impl {
    fn QueryContinueDrag(&self, escape: windows::Win32::Foundation::BOOL, keys: windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS) -> windows::core::HRESULT {
        use windows::Win32::Foundation::{DRAGDROP_S_CANCEL, DRAGDROP_S_DROP};
        use windows::Win32::System::SystemServices::{MK_LBUTTON, MK_MBUTTON, MK_RBUTTON};
        if escape.as_bool() {
            return DRAGDROP_S_CANCEL;
        }
        if keys.0 & (MK_LBUTTON.0 | MK_RBUTTON.0 | MK_MBUTTON.0) == 0 {
            return DRAGDROP_S_DROP;
        }
        windows::Win32::Foundation::S_OK
    }
    fn GiveFeedback(&self, _effect: windows::Win32::System::Ole::DROPEFFECT) -> windows::core::HRESULT {
        windows::Win32::Foundation::DRAGDROP_S_USEDEFAULTCURSORS
    }
}

/// Build the Windows shell data object for files/folders of one folder, so
/// Explorer, other file managers and the desktop accept a drop from CoreDir.
/// The object carries the standard CF_HDROP file list.
pub fn drag_data_object(paths: &[String]) -> Result<windows::Win32::System::Com::IDataObject, String> {
    use windows::Win32::System::Com::{CoInitializeEx, IDataObject, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::Shell::{ILFree, SHBindToParent, SHCreateDataObject, IShellFolder};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let Some(first) = paths.first() else { return Err("Nothing to drag".into()) };
        let parent = std::path::Path::new(first).parent().ok_or_else(|| "The item has no parent folder".to_string())?.to_path_buf();
        let pw = wide0(&parent.to_string_lossy());
        let mut ppidl: *mut ITEMIDLIST = std::ptr::null_mut();
        SHParseDisplayName(PCWSTR(pw.as_ptr()), None, &mut ppidl, 0, None).map_err(|e| format!("Could not read the folder: {e}"))?;
        let mut fulls: Vec<*mut ITEMIDLIST> = Vec::new();
        let mut children: Vec<*const ITEMIDLIST> = Vec::new();
        let result = (|| -> Result<IDataObject, String> {
            for p in paths {
                let w = wide0(p);
                let mut full: *mut ITEMIDLIST = std::ptr::null_mut();
                SHParseDisplayName(PCWSTR(w.as_ptr()), None, &mut full, 0, None).map_err(|e| format!("{p}: {e}"))?;
                fulls.push(full);
                let mut child: *mut ITEMIDLIST = std::ptr::null_mut();
                let _folder: IShellFolder = SHBindToParent(full, Some(&mut child)).map_err(|e| format!("{p}: {e}"))?;
                children.push(child);
            }
            SHCreateDataObject(Some(ppidl), Some(&children), None::<&IDataObject>).map_err(|e| format!("Could not build the drag data: {e}"))
        })();
        for f in fulls {
            ILFree(Some(f));
        }
        ILFree(Some(ppidl));
        result
    }
}

/// Read the CF_HDROP file list back from a shell data object.
pub fn drag_file_list(data: &windows::Win32::System::Com::IDataObject) -> Result<Vec<String>, String> {
    use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
    use windows::Win32::System::Ole::{CF_HDROP, ReleaseStgMedium};
    use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
    unsafe {
        let fmt = FORMATETC { cfFormat: CF_HDROP.0, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
        let mut medium = data.GetData(&fmt).map_err(|e| format!("No file list in the drag data: {e}"))?;
        let hdrop = HDROP(medium.u.hGlobal.0);
        let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, None);
        let mut out = Vec::with_capacity(count as usize);
        for i in 0..count {
            let len = DragQueryFileW(hdrop, i, None) as usize;
            let mut buf = vec![0u16; len + 1];
            let got = DragQueryFileW(hdrop, i, Some(&mut buf)) as usize;
            out.push(String::from_utf16_lossy(&buf[..got.min(len)]));
        }
        ReleaseStgMedium(&mut medium);
        Ok(out)
    }
}

/// Start an Explorer-style drag from CoreDir. Both copy and move are offered
/// to the drop target (Ctrl = copy, Shift = move on the same drive, the
/// default follows the target's Explorer rules); the target performs the
/// file action. Blocks until the user drops or cancels (the shell runs the
/// drag loop). Must run on the window thread.
pub fn start_drag(hwnd: HWND, paths: &[String]) -> Result<(), String> {
    use windows::Win32::System::Ole::{DROPEFFECT_COPY, DROPEFFECT_MOVE, IDropSource};
    let data = drag_data_object(paths)?;
    let src: IDropSource = windows::core::ComObject::new(DirDropSource).into_interface();
    unsafe {
        SHDoDragDrop(hwnd, &data, &src, DROPEFFECT_COPY | DROPEFFECT_MOVE)
            .map(|_| ())
            .map_err(|e| format!("Drag failed: {e}"))
    }
}
