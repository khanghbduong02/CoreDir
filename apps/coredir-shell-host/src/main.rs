//! CoreDir shell host: a taskbar window (Start button, running-app buttons,
//! clock, tray icon), a Start menu with a search box wired to the name index,
//! a small Run box, Win+E / Win+R / Win+D hotkeys, and a reversible switch
//! that hides the Explorer taskbar while the host runs and shows it again on
//! exit. It never writes the registry and never needs admin rights.

use coredir_index::NameIndex;
use coredir_shell_host::{
    clock_text, collect_links, filter_items, CLASS_HOST, CLASS_RUN, CLASS_START, HOST_MUTEX,
    OPEN_COREDIR, RETURN_TO_EXPLORER, STOP_EVENT,
};
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::thread;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    GetLastError, BOOL, COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, SYSTEMTIME, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, GetStockObject, InvalidateRect,
    SelectObject, SetBkMode, SetTextColor, TextOutW, DEFAULT_GUI_FONT, HDC, HGDIOBJ, PAINTSTRUCT,
    TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, GetCurrentProcessId, OpenEventW, WaitForSingleObject, INFINITE,
    SYNCHRONIZATION_ACCESS_RIGHTS,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, SetFocus, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_WIN,
};
use windows::Win32::UI::Shell::{
    ShellExecuteW, Shell_NotifyIconW, APPBARDATA, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD,
    NIM_DELETE, NOTIFYICONDATAW, SHAppBarMessage,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, EnumWindows, FindWindowW, GetClientRect, GetCursorPos, GetForegroundWindow,
    GetMessageW, GetWindow, GetWindowLongPtrW, GetWindowTextW, GetWindowThreadProcessId, HWND_TOPMOST,
    IsIconic, IsWindowVisible, LoadCursorW, LoadIconW, PostMessageW, PostQuitMessage,
    RegisterClassExW, SendMessageW, SetForegroundWindow, SetTimer, SetWindowPos,
    ShowWindow, TrackPopupMenuEx, TranslateMessage, GWL_EXSTYLE, GW_OWNER, IDC_ARROW,
    IDI_APPLICATION, LB_ADDSTRING, LB_GETCURSEL, LB_RESETCONTENT, LB_SETCURSEL, MF_STRING, MSG,
    SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, SW_MINIMIZE, SW_RESTORE, SW_SHOWNORMAL, SW_SHOW,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLOSE, WM_COMMAND,
    WM_DESTROY, WM_ERASEBKGND, WM_HOTKEY, WM_KEYDOWN, WM_LBUTTONUP, WM_PAINT, WM_TIMER,
    WM_ACTIVATE, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_VSCROLL,
};
use windows::Win32::UI::WindowsAndMessaging::{HMENU, SW_SHOWNOACTIVATE};

// Message / control constants not exported as named constants above.
const WS_CHILD: u32 = 0x4000_0000;
const WS_VISIBLE: u32 = 0x1000_0000;
const WS_BORDER: u32 = 0x0080_0000;
const ES_AUTOHSCROLL: u32 = 0x0080;
const LBS_NOTIFY: u32 = 0x0001;
const LBS_NOINTEGRALHEIGHT: u32 = 0x0100;
const EN_CHANGE: usize = 0x0300;
const LBN_DBLCLK: usize = 2;
const WM_APP_TRAY: u32 = 0x8003;
const WM_SETTEXT: u32 = 0x000C;
const ID_START_EDIT: usize = 101;
const ID_START_LIST: usize = 102;
const ID_RUN_EDIT: usize = 103;
const HOTKEY_OPEN: i32 = 1;
const HOTKEY_RUN: i32 = 2;
const HOTKEY_DESKTOP: i32 = 3;
const TRAY_TIMER: usize = 1;
const TASK_H: i32 = 40;
const SENTINEL_COREDIR: &str = "\u{1}coredir";
const SENTINEL_EXPLORER: &str = "\u{1}explorer";

static HOST: OnceLock<Mutex<Option<Host>>> = OnceLock::new();

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hit {
    Start,
    Tray,
    Window(isize),
}

// Only touched on the UI thread; the mutex is for the static holder.
unsafe impl Send for Host {}

struct Host {
    hwnd: HWND,
    start_hwnd: HWND,
    start_edit: HWND,
    start_list: HWND,
    run_hwnd: HWND,
    run_edit: HWND,
    tray_added: bool,
    tray_icon: isize,
    appbar: bool,
    hits: Vec<(RECT, Hit)>,
    items: Vec<(String, String)>,
    results: Vec<(String, String)>,
    windows: Vec<(isize, String)>,
    index: Option<NameIndex>,
    index_loaded: bool,
    clock: String,
    font: HGDIOBJ,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn hinstance() -> HINSTANCE {
    let h = unsafe { GetModuleHandleW(None) }.expect("GetModuleHandleW");
    HINSTANCE(h.0)
}

fn with_host<R>(f: impl FnOnce(&mut Host) -> R) -> Option<R> {
    let m = HOST.get()?;
    let mut g = m.lock().ok()?;
    g.as_mut().map(f)
}

unsafe fn launch(target: &str) {
    let file = wide(target);
    let r = ShellExecuteW(
        None,
        PCWSTR(wide("open").as_ptr()),
        PCWSTR(file.as_ptr()),
        PCWSTR::null(),
        PCWSTR::null(),
        SW_SHOWNORMAL,
    );
    if r.0 as isize <= 32 {
        let params = wide(&format!("/C start \"\" \"{}\"", target));
        let cmd = wide("cmd.exe");
        ShellExecuteW(
            None,
            PCWSTR(wide("open").as_ptr()),
            PCWSTR(cmd.as_ptr()),
            PCWSTR(params.as_ptr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

fn coredir_exe() -> String {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let p = dir.join("coredir.exe");
            if p.exists() {
                return p.to_string_lossy().into_owned();
            }
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let p = PathBuf::from(local).join("Programs\\CoreDir\\coredir.exe");
        if p.exists() {
            return p.to_string_lossy().into_owned();
        }
    }
    "coredir.exe".to_string()
}

fn launch_coredir() {
    unsafe { launch(&coredir_exe()) };
}

/// Show the Explorer taskbar again; start `explorer.exe` when it is missing.
fn restore_explorer() {
    unsafe {
        let tray = FindWindowW(PCWSTR(wide("Shell_TrayWnd").as_ptr()), PCWSTR::null());
        match tray {
            Ok(h) if !h.0.is_null() => {
                let _ = ShowWindow(h, SW_SHOW);
            }
            _ => {
                launch("explorer.exe");
            }
        }
    }
}

fn hide_explorer_taskbar() {
    unsafe {
        if let Ok(h) = FindWindowW(PCWSTR(wide("Shell_TrayWnd").as_ptr()), PCWSTR::null()) {
            if !h.0.is_null() {
                let _ = ShowWindow(h, SW_HIDE);
            }
        }
    }
}

fn screen_size() -> (i32, i32) {
    unsafe {
        (
            windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
                windows::Win32::UI::WindowsAndMessaging::SM_CXSCREEN,
            ),
            windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
                windows::Win32::UI::WindowsAndMessaging::SM_CYSCREEN,
            ),
        )
    }
}

unsafe fn appbar_register(hwnd: HWND) -> bool {
    let (sw, sh) = screen_size();
    let mut abd = APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        hWnd: hwnd,
        uCallbackMessage: 0,
        uEdge: 3, // ABE_BOTTOM
        rc: RECT { left: 0, top: sh - TASK_H, right: sw, bottom: sh },
        lParam: LPARAM(0),
    };
    if SHAppBarMessage(0, &mut abd) == 0 {
        return false;
    }
    SHAppBarMessage(2, &mut abd); // ABM_QUERYPOS
    abd.rc.top = sh - TASK_H;
    abd.rc.bottom = sh;
    SHAppBarMessage(3, &mut abd); // ABM_SETPOS
    true
}

unsafe fn appbar_remove(hwnd: HWND) {
    let mut abd = APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        hWnd: hwnd,
        ..Default::default()
    };
    SHAppBarMessage(1, &mut abd); // ABM_REMOVE
}

fn index_dir() -> PathBuf {
    if let Some(local) = std::env::var_os("COREDIR_LOCAL_DIR") {
        return PathBuf::from(local).join("index");
    }
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("CoreDir").join("index")
}

fn load_index(h: &mut Host) {
    if h.index_loaded {
        return;
    }
    h.index_loaded = true;
    let dir = index_dir();
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("cdix"))
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    for f in files {
        if let Ok(idx) = NameIndex::open(&f) {
            h.index = Some(idx);
            break;
        }
    }
}

fn reload_items(h: &mut Host) {
    let mut items = vec![
        (OPEN_COREDIR.to_string(), SENTINEL_COREDIR.to_string()),
        (RETURN_TO_EXPLORER.to_string(), SENTINEL_EXPLORER.to_string()),
    ];
    for dir in coredir_shell_host::start_menu_dirs() {
        collect_links(&dir, &mut items, 300);
    }
    items.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
    h.items = items;
}

unsafe fn fill_listbox(h: &mut Host) {
    SendMessageW(
        h.start_list,
        LB_RESETCONTENT,
        WPARAM(0),
        LPARAM(0),
    );
    for (name, _target) in &h.results {
        let w = wide(name);
        SendMessageW(
            h.start_list,
            LB_ADDSTRING,
            WPARAM(0),
            LPARAM(w.as_ptr() as isize),
        );
    }
    if !h.results.is_empty() {
        SendMessageW(h.start_list, LB_SETCURSEL, WPARAM(0), LPARAM(0));
    }
}

unsafe fn refresh_results(h: &mut Host, query: &str) {
    let mut res = filter_items(&h.items, query, 60);
    let q = query.trim();
    if q.len() >= 2 {
        load_index(h);
        let mut extra: Vec<(String, String)> = Vec::new();
        if let Some(idx) = &h.index {
            if let Ok(hits) = idx.search(q, 20) {
                for hit in hits {
                    if let Some(path) = idx.hit_path(&hit) {
                        extra.push((format!("{}  —  {}", hit.name, path), path));
                    }
                }
            }
        }
        res.extend(extra);
    }
    h.results = res;
    fill_listbox(h);
}

unsafe fn edit_text(hwnd: HWND) -> String {
    let mut buf = [0u16; 512];
    let n = GetWindowTextW(hwnd, &mut buf) as usize;
    String::from_utf16_lossy(&buf[..n.min(buf.len())])
}

unsafe fn set_text(hwnd: HWND, s: &str) {
    let w = wide(s);
    SendMessageW(
        hwnd,
        WM_SETTEXT,
        WPARAM(0),
        LPARAM(w.as_ptr() as isize),
    );
}

unsafe fn hide_overlays() {
    with_host(|h| {
        let _ = ShowWindow(h.start_hwnd, SW_HIDE);
        let _ = ShowWindow(h.run_hwnd, SW_HIDE);
    });
}

unsafe fn open_start() {
    let (sw, sh) = screen_size();
    with_host(|h| {
        reload_items(h);
        set_text(h.start_edit, "");
        refresh_results(h, "");
        let w = 520.min(sw - 16);
        let ht = 480.min(sh - TASK_H - 16);
        let x = 8;
        let y = sh - TASK_H - ht - 4;
        let _ = SetWindowPos(
            h.start_hwnd,
            HWND_TOPMOST,
            x,
            y,
            w,
            ht,
            SWP_SHOWWINDOW,
        );
        let _ = SetForegroundWindow(h.start_hwnd);
        let _ = SetFocus(h.start_edit);
        let _ = InvalidateRect(h.start_hwnd, None, false);
    });
}

unsafe fn launch_result(index: usize) {
    let picked = with_host(|h| h.results.get(index).cloned()).flatten();
    let Some((_, target)) = picked else { return };
    hide_overlays();
    if target == SENTINEL_COREDIR {
        launch_coredir();
    } else if target == SENTINEL_EXPLORER {
        restore_explorer();
    } else if !target.is_empty() {
        launch(&target);
    }
}

unsafe fn launch_selected() {
    let sel = with_host(|h| SendMessageW(h.start_list, LB_GETCURSEL, WPARAM(0), LPARAM(0)).0);
    let idx = match sel {
        Some(i) if i >= 0 => i as usize,
        _ => 0,
    };
    launch_result(idx);
}

unsafe fn run_command() {
    let text = with_host(|h| edit_text(h.run_edit));
    let Some(text) = text else { return };
    let t = text.trim().to_string();
    hide_overlays();
    if t.is_empty() {
        return;
    }
    let file = wide(&t);
    let r = ShellExecuteW(
        None,
        PCWSTR(wide("open").as_ptr()),
        PCWSTR(file.as_ptr()),
        PCWSTR::null(),
        PCWSTR::null(),
        SW_SHOWNORMAL,
    );
    if r.0 as isize <= 32 {
        let params = wide(&format!("/C start \"\" {}", t));
        let cmd = wide("cmd.exe");
        ShellExecuteW(
            None,
            PCWSTR(wide("open").as_ptr()),
            PCWSTR(cmd.as_ptr()),
            PCWSTR(params.as_ptr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

unsafe fn show_run() {
    let (sw, sh) = screen_size();
    let w = 460;
    let hgt = 96;
    let x = (sw - w) / 2;
    let y = (sh - TASK_H - hgt) / 2;
    with_host(|h| {
        set_text(h.run_edit, "");
        let _ = SetWindowPos(h.run_hwnd, HWND_TOPMOST, x, y, w, hgt, SWP_SHOWWINDOW);
        let _ = SetForegroundWindow(h.run_hwnd);
        let _ = SetFocus(h.run_edit);
        let _ = InvalidateRect(h.run_hwnd, None, false);
    });
}

unsafe fn refresh_windows(h: &mut Host) {
    let mut list: Vec<(isize, String)> = Vec::new();
    let _ = EnumWindows(Some(enum_windows_cb), LPARAM(&mut list as *mut _ as isize));
    list.truncate(12);
    h.windows = list;
}

unsafe extern "system" fn enum_windows_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let out = &mut *(lparam.0 as *mut Vec<(isize, String)>);
    if out.len() >= 16 {
        return BOOL(1);
    }
    if !IsWindowVisible(hwnd).as_bool() {
        return BOOL(1);
    }
    if let Ok(owner) = GetWindow(hwnd, GW_OWNER) {
        if !owner.0.is_null() {
            return BOOL(1);
        }
    }
    let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
    if ex & windows::Win32::UI::WindowsAndMessaging::WS_EX_TOOLWINDOW.0 != 0 {
        return BOOL(1);
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == GetCurrentProcessId() {
        return BOOL(1);
    }
    let mut buf = [0u16; 256];
    let n = GetWindowTextW(hwnd, &mut buf);
    if n <= 0 {
        return BOOL(1);
    }
    let title = String::from_utf16_lossy(&buf[..n as usize]);
    out.push((hwnd.0 as isize, title));
    BOOL(1)
}

unsafe extern "system" fn minimize_cb(hwnd: HWND, _lparam: LPARAM) -> BOOL {
    if IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() {
        if let Ok(owner) = GetWindow(hwnd, GW_OWNER) {
            if !owner.0.is_null() {
                return BOOL(1);
            }
        }
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        if ex & windows::Win32::UI::WindowsAndMessaging::WS_EX_TOOLWINDOW.0 != 0 {
            return BOOL(1);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid != GetCurrentProcessId() {
            let _ = ShowWindow(hwnd, SW_MINIMIZE);
        }
    }
    BOOL(1)
}

unsafe fn minimize_all() {
    let _ = EnumWindows(Some(minimize_cb), LPARAM(0));
}

unsafe fn activate_window(raw: isize) {
    let h = HWND(raw as *mut c_void);
    if IsIconic(h).as_bool() {
        let _ = ShowWindow(h, SW_RESTORE);
        let _ = SetForegroundWindow(h);
    } else if GetForegroundWindow() == h {
        let _ = ShowWindow(h, SW_MINIMIZE);
    } else {
        let _ = SetForegroundWindow(h);
    }
}

unsafe fn tray_menu(hwnd: HWND) {
    let Ok(menu) = CreatePopupMenu() else { return };
    let _ = AppendMenuW(menu, MF_STRING, 1, PCWSTR(wide("Open CoreDir").as_ptr()));
    let _ = AppendMenuW(
        menu,
        MF_STRING,
        2,
        PCWSTR(wide("Return to Explorer").as_ptr()),
    );
    let mut pt = windows::Win32::Foundation::POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = SetForegroundWindow(hwnd);
    let cmd = TrackPopupMenuEx(
        menu,
        (TPM_RETURNCMD | TPM_RIGHTBUTTON).0,
        pt.x,
        pt.y,
        hwnd,
        None,
    )
    .0;
    let _ = DestroyMenu(menu);
    if cmd == 1 {
        launch_coredir();
    } else if cmd == 2 {
        hide_overlays();
        restore_explorer();
        let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

fn add_tray(hwnd: HWND) -> isize {
    unsafe {
        let icon = LoadIconW(None, IDI_APPLICATION)
            .map(|i| i.0)
            .unwrap_or(std::ptr::null_mut());
        let mut tip = [0u16; 128];
        let text = "CoreDir shell — right-click to return to Explorer";
        for (i, c) in text.encode_utf16().take(127).enumerate() {
            tip[i] = c;
        }
        let nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_APP_TRAY,
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(icon),
            szTip: tip,
            ..Default::default()
        };
        let ok = Shell_NotifyIconW(NIM_ADD, &nid).as_bool();
        if ok {
            icon as isize
        } else {
            0
        }
    }
}

fn remove_tray(hwnd: HWND, icon: isize) {
    unsafe {
        let nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            ..Default::default()
        };
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        if icon != 0 {
            let _ = windows::Win32::UI::WindowsAndMessaging::DestroyIcon(
                windows::Win32::UI::WindowsAndMessaging::HICON(icon as *mut c_void),
            );
        }
    }
}

unsafe fn draw_text(hdc: HDC, x: i32, y: i32, s: &str, color: u32) {
    let _ = SetTextColor(hdc, COLORREF(color));
    let w: Vec<u16> = s.encode_utf16().collect();
    let _ = TextOutW(hdc, x, y, &w);
}

unsafe fn paint_taskbar(hwnd: HWND) -> LRESULT {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let bg = CreateSolidBrush(COLORREF(0x0020_2020));
    let _ = FillRect(hdc, &rc, bg);
    let _ = DeleteObject(bg);
    let _ = SetBkMode(hdc, TRANSPARENT);
    let old = SelectObject(hdc, HGDIOBJ(get_stock_font()));
    let w = rc.right - rc.left;
    let hgt = rc.bottom - rc.top;
    let mut hits: Vec<(RECT, Hit)> = Vec::new();

    // Start button.
    let start_rc = RECT { left: 6, top: 4, right: 96, bottom: hgt - 4 };
    let sb = CreateSolidBrush(COLORREF(0x0030_6E_AC));
    let _ = FillRect(hdc, &start_rc, sb);
    let _ = DeleteObject(sb);
    draw_text(hdc, 22, 12, "Start", 0x00FF_FFFF);
    hits.push((start_rc, Hit::Start));

    // Running-app buttons.
    let clock_x = w - 64;
    let tray_x = w - 150;
    let mut x = 104;
    let win_list: Vec<(isize, String)> = with_host(|h| h.windows.clone()).unwrap_or_default();
    for (raw, title) in &win_list {
        let bw = 170;
        if x + bw > tray_x - 4 {
            break;
        }
        let r = RECT { left: x, top: 4, right: x + bw, bottom: hgt - 4 };
        let bb = CreateSolidBrush(COLORREF(0x0038_3838));
        let _ = FillRect(hdc, &r, bb);
        let _ = DeleteObject(bb);
        let label: String = if title.chars().count() > 20 {
            format!("{}…", title.chars().take(19).collect::<String>())
        } else {
            title.clone()
        };
        draw_text(hdc, x + 8, 12, &label, 0x00E8_E8E8);
        hits.push((r, Hit::Window(*raw)));
        x += bw + 4;
    }

    // Clock and tray switch.
    let clock: String = with_host(|h| h.clock.clone()).unwrap_or_default();
    draw_text(hdc, clock_x, 12, &clock, 0x00FF_FFFF);
    let tray_rc = RECT { left: tray_x, top: 4, right: w - 4, bottom: hgt - 4 };
    draw_text(hdc, tray_x + 8, 12, "CoreDir", 0x00C8_C8C8);
    hits.push((tray_rc, Hit::Tray));

    let _ = SelectObject(hdc, old);
    let _ = EndPaint(hwnd, &ps);
    with_host(|h| h.hits = hits);
    LRESULT(0)
}

fn get_stock_font() -> *mut c_void {
    unsafe { GetStockObject(DEFAULT_GUI_FONT).0 }
}

unsafe extern "system" fn taskbar_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => paint_taskbar(hwnd),
        WM_ERASEBKGND => LRESULT(1),
        WM_TIMER if wparam.0 == TRAY_TIMER => {
            let st = GetLocalTime();
            with_host(|h| {
                refresh_windows(h);
                h.clock = clock_text(st.wHour as u32, st.wMinute as u32);
            });
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let hit = with_host(|h| {
                h.hits
                    .iter()
                    .find(|(r, _)| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
                    .map(|(_, a)| *a)
            })
            .flatten();
            match hit {
                Some(Hit::Start) => {
                    let visible = with_host(|h| IsWindowVisible(h.start_hwnd).as_bool()).unwrap_or(false);
                    if visible {
                        hide_overlays();
                    } else {
                        open_start();
                    }
                }
                Some(Hit::Tray) => tray_menu(hwnd),
                Some(Hit::Window(raw)) => activate_window(raw),
                None => {}
            }
            LRESULT(0)
        }
        WM_APP_TRAY => {
            let ev = (lparam.0 & 0xFFFF) as u32;
            if ev == 0x0205 || ev == 0x007B {
                tray_menu(hwnd);
            } else if ev == 0x0202 {
                launch_coredir();
            }
            LRESULT(0)
        }
        WM_HOTKEY => {
            match wparam.0 as i32 {
                HOTKEY_OPEN => launch_coredir(),
                HOTKEY_RUN => show_run(),
                HOTKEY_DESKTOP => minimize_all(),
                _ => {}
            }
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 == 0x1B => {
            hide_overlays();
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = UnregisterHotKey(hwnd, HOTKEY_OPEN);
            let _ = UnregisterHotKey(hwnd, HOTKEY_RUN);
            let _ = UnregisterHotKey(hwnd, HOTKEY_DESKTOP);
            let removed = with_host(|h| (h.tray_added, h.tray_icon, h.appbar)).unwrap_or((false, 0, false));
            if removed.0 {
                remove_tray(hwnd, removed.1);
            }
            if removed.2 {
                appbar_remove(hwnd);
            }
            restore_explorer();
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn start_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let id = wparam.0 & 0xFFFF;
            let code = (wparam.0 >> 16) & 0xFFFF;
            if id == ID_START_EDIT && code == EN_CHANGE {
                with_host(|h| {
                    let text = edit_text(h.start_edit);
                    refresh_results(h, &text);
                });
            } else if id == ID_START_LIST && code == LBN_DBLCLK {
                launch_selected();
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let bg = CreateSolidBrush(COLORREF(0x0028_2828));
            let _ = FillRect(hdc, &rc, bg);
            let _ = DeleteObject(bg);
            let _ = SetBkMode(hdc, TRANSPARENT);
            let old = SelectObject(hdc, HGDIOBJ(get_stock_font()));
            draw_text(hdc, 12, 10, "Search programs and indexed files", 0x00C8_C8C8);
            let _ = SelectObject(hdc, old);
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_ACTIVATE if (wparam.0 & 0xFFFF) == 0 => {
            let _ = ShowWindow(hwnd, SW_HIDE);
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = ShowWindow(hwnd, SW_HIDE);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn run_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let bg = CreateSolidBrush(COLORREF(0x0028_2828));
            let _ = FillRect(hdc, &rc, bg);
            let _ = DeleteObject(bg);
            let _ = SetBkMode(hdc, TRANSPARENT);
            let old = SelectObject(hdc, HGDIOBJ(get_stock_font()));
            draw_text(hdc, 12, 8, "Run (Enter to start, Esc to close)", 0x00E8_E8E8);
            let _ = SelectObject(hdc, old);
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_ACTIVATE if (wparam.0 & 0xFFFF) == 0 => {
            let _ = ShowWindow(hwnd, SW_HIDE);
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = ShowWindow(hwnd, SW_HIDE);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn register(class: &str, proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT) {
    let c = wide(class);
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default();
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(proc),
        hInstance: hinstance(),
        hCursor: cursor,
        lpszClassName: PCWSTR(c.as_ptr()),
        ..Default::default()
    };
    unsafe {
        let atom = RegisterClassExW(&wc);
        let _ = atom;
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "coredir-shell-host — CoreDir shell mode host (taskbar, Start menu, tray, hotkeys)\n\
             Started by `coredir-shell --start` (with the watchdog). `coredir-shell --stop`\n\
             or the tray menu returns to Explorer. The registry is never changed."
        );
        return;
    }
    register(CLASS_HOST, taskbar_proc);
    register(CLASS_START, start_proc);
    register(CLASS_RUN, run_proc);
    let inst = hinstance();

    // Single instance: a second host exits at once.
    let name = wide(HOST_MUTEX);
    let mutex = unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) };
    let already = unsafe { GetLastError().0 == 183 };
    if already || mutex.is_err() {
        if let Ok(m) = mutex {
            unsafe {
                let _ = windows::Win32::Foundation::CloseHandle(m);
            }
        }
        return;
    }

    unsafe {
        let stop_name = wide(STOP_EVENT);
        let stop = CreateEventW(None, true, false, PCWSTR(stop_name.as_ptr()));
        let (sw, sh) = screen_size();
        let style = WINDOW_STYLE(WS_POPUP.0);
        let ex = WINDOW_EX_STYLE(WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0);

        let Ok(hwnd) = CreateWindowExW(
            ex,
            PCWSTR(wide(CLASS_HOST).as_ptr()),
            PCWSTR(wide("CoreDir Shell").as_ptr()),
            style,
            0,
            sh - TASK_H,
            sw,
            TASK_H,
            None,
            None,
            inst,
            None,
        ) else {
            return;
        };
        let Ok(start_hwnd) = CreateWindowExW(
            ex,
            PCWSTR(wide(CLASS_START).as_ptr()),
            PCWSTR(wide("CoreDir Start").as_ptr()),
            WINDOW_STYLE(WS_POPUP.0 | WS_BORDER),
            8,
            100,
            520,
            480,
            None,
            None,
            inst,
            None,
        ) else {
            return;
        };
        let Ok(run_hwnd) = CreateWindowExW(
            ex,
            PCWSTR(wide(CLASS_RUN).as_ptr()),
            PCWSTR(wide("CoreDir Run").as_ptr()),
            WINDOW_STYLE(WS_POPUP.0 | WS_BORDER),
            100,
            100,
            460,
            96,
            None,
            None,
            inst,
            None,
        ) else {
            return;
        };

        let child = WINDOW_STYLE(WS_CHILD | WS_VISIBLE | WS_BORDER | ES_AUTOHSCROLL);
        let Ok(start_edit) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(wide("EDIT").as_ptr()),
            PCWSTR::null(),
            WINDOW_STYLE(child.0),
            8,
            6,
            480,
            26,
            start_hwnd,
            HMENU(ID_START_EDIT as isize as *mut c_void),
            inst,
            None,
        ) else {
            return;
        };
        let Ok(start_list) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(wide("LISTBOX").as_ptr()),
            PCWSTR::null(),
            WINDOW_STYLE(WS_CHILD | WS_VISIBLE | WS_BORDER | WS_VSCROLL.0 | LBS_NOTIFY | LBS_NOINTEGRALHEIGHT),
            8,
            38,
            490,
            420,
            start_hwnd,
            HMENU(ID_START_LIST as isize as *mut c_void),
            inst,
            None,
        ) else {
            return;
        };
        let Ok(run_edit) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(wide("EDIT").as_ptr()),
            PCWSTR::null(),
            WINDOW_STYLE(child.0),
            12,
            32,
            400,
            26,
            run_hwnd,
            HMENU(ID_RUN_EDIT as isize as *mut c_void),
            inst,
            None,
        ) else {
            return;
        };
        let clock_st: SYSTEMTIME = GetLocalTime();
        let h = Host {
            hwnd,
            start_hwnd,
            start_edit,
            start_list,
            run_hwnd,
            run_edit,
            tray_added: false,
            tray_icon: 0,
            appbar: false,
            hits: Vec::new(),
            items: Vec::new(),
            results: Vec::new(),
            windows: Vec::new(),
            index: None,
            index_loaded: false,
            clock: clock_text(clock_st.wHour as u32, clock_st.wMinute as u32),
            font: GetStockObject(DEFAULT_GUI_FONT),
        };
        let _ = HOST.set(Mutex::new(Some(h)));

        // Hide the Explorer taskbar and reserve the bottom edge (best effort).
        hide_explorer_taskbar();
        let appbar = appbar_register(hwnd);
        with_host(|h| h.appbar = appbar);
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            sh - TASK_H,
            sw,
            TASK_H,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        with_host(|h| refresh_windows(h));
        let icon = add_tray(hwnd);
        if icon != 0 {
            with_host(|h| {
                h.tray_added = true;
                h.tray_icon = icon;
            });
        }
        let _ = SetTimer(hwnd, TRAY_TIMER, 1000, None);

        // Hotkeys: Win+E opens CoreDir, Win+R opens the Run box, Win+D shows
        // the desktop (minimizes windows).
        let mods = HOT_KEY_MODIFIERS(MOD_WIN.0 | 0x4000); // MOD_NOREPEAT
        let _ = RegisterHotKey(hwnd, HOTKEY_OPEN, mods, 0x45);
        let _ = RegisterHotKey(hwnd, HOTKEY_RUN, mods, 0x52);
        let _ = RegisterHotKey(hwnd, HOTKEY_DESKTOP, mods, 0x44);

        // Stop event: `coredir-shell --stop` (or the watchdog's restore path)
        // sets it; a waiter thread closes the taskbar window on the UI thread.
        let _ = stop;
        let stop_name2 = wide(STOP_EVENT);
        let hwnd_raw = hwnd.0 as isize;
        thread::spawn(move || {
            let access = SYNCHRONIZATION_ACCESS_RIGHTS(0x0010_0000); // SYNCHRONIZE
            let Ok(ev) = OpenEventW(access, false, PCWSTR(stop_name2.as_ptr())) else {
                return;
            };
            WaitForSingleObject(ev, INFINITE);
            let hwnd = HWND(hwnd_raw as *mut c_void);
            let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
        });

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_KEYDOWN && (msg.wParam.0 == 0x0D || msg.wParam.0 == 0x1B) {
                let edits = with_host(|h| (h.start_edit, h.run_edit, h.start_hwnd, h.run_hwnd));
                if let Some((start_edit, run_edit, start_hwnd, run_hwnd)) = edits {
                    let on_start = msg.hwnd == start_edit;
                    let on_run = msg.hwnd == run_edit;
                    if on_start || on_run {
                        if msg.wParam.0 == 0x0D {
                            if on_run {
                                run_command();
                            } else {
                                launch_selected();
                            }
                        } else {
                            let _ = ShowWindow(start_hwnd, SW_HIDE);
                            let _ = ShowWindow(run_hwnd, SW_HIDE);
                        }
                        continue;
                    }
                }
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
