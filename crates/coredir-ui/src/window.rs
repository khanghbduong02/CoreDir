//! Win32 window helpers: per-monitor DPI v2, class registration, creation and
//! DIP-based client sizing.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{InvalidateRect, UpdateWindow, HBRUSH};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, GetClientRect, GetSystemMetrics, GetWindowRect, LoadCursorW, LoadImageW,
    RegisterClassExW, SendMessageW, SetWindowPos, SetWindowTextW, CS_DBLCLKS, HICON, ICON_BIG,
    ICON_SMALL, IDC_ARROW, IMAGE_ICON, LR_DEFAULTCOLOR, SM_CXICON, SM_CXSMICON, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOZORDER, WINDOW_EX_STYLE, WM_SETICON, WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
    WS_VSCROLL,
};

pub const CLASS_MAIN: &str = "CoreDirMainWindow";
pub const CLASS_BENCH: &str = "CoreDirBenchWindow";
const ERROR_CLASS_ALREADY_EXISTS: u32 = 1410;
/// Resource id of the icon group in `resources/coredir.rc` (the app logo).
pub const APP_ICON_ID: usize = 1;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn set_dpi_awareness_v2() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

pub fn hinstance() -> HINSTANCE {
    let h = unsafe { GetModuleHandleW(None) }.expect("GetModuleHandleW");
    HINSTANCE(h.0)
}

/// Load the app icon (resource id `APP_ICON_ID`) at `size` pixels per side
/// from the icon group embedded in the .exe; `None` if the resource is absent
/// (the icon is skipped when `windres` was not available at build time).
fn load_app_icon(size: i32) -> Option<HICON> {
    let name = PCWSTR(APP_ICON_ID as *const u16);
    unsafe { LoadImageW(hinstance(), name, IMAGE_ICON, size, size, LR_DEFAULTCOLOR) }
        .ok()
        .map(|h| HICON(h.0))
}

/// Give the window the app logo in its title bar, taskbar button and
/// Alt+Tab entry, at the window's DPI (small = 16 DIP, big = 32 DIP).
pub fn set_window_icon(hwnd: HWND) {
    let dpi = get_dpi(hwnd);
    let small = (16.0 * dpi / 96.0).round() as i32;
    let big = (32.0 * dpi / 96.0).round() as i32;
    unsafe {
        if let Some(icon) = load_app_icon(small) {
            SendMessageW(hwnd, WM_SETICON, WPARAM(ICON_SMALL as usize), LPARAM(icon.0 as isize));
        }
        if let Some(icon) = load_app_icon(big) {
            SendMessageW(hwnd, WM_SETICON, WPARAM(ICON_BIG as usize), LPARAM(icon.0 as isize));
        }
    }
}

/// Match the native title bar to the app theme: a dark title bar in the dark
/// theme, the default light one otherwise (Windows 11; older Windows ignores it).
pub fn set_titlebar_dark(hwnd: HWND, dark: bool) {
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
    let value: i32 = if dark { 1 } else { 0 };
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &value as *const i32 as *const core::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        );
    }
}

/// Ask Windows for one `WM_MOUSELEAVE` message after the pointer leaves.
pub fn track_mouse_leave(hwnd: HWND) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TRACKMOUSEEVENT, TME_LEAVE};
    let mut t = TRACKMOUSEEVENT {
        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    unsafe {
        let _ = TrackMouseEvent(&mut t);
    }
}

pub fn register_class(
    class_name: &str,
    wndproc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
) -> Result<(), String> {
    let class = wide(class_name);
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default();
    let (h_icon, h_icon_sm) = unsafe { (GetSystemMetrics(SM_CXICON), GetSystemMetrics(SM_CXSMICON)) };
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_DBLCLKS,
        lpfnWndProc: Some(wndproc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinstance(),
        hIcon: load_app_icon(h_icon).unwrap_or_default(),
        hCursor: cursor,
        hbrBackground: HBRUSH::default(),
        lpszMenuName: PCWSTR::null(),
        lpszClassName: PCWSTR(class.as_ptr()),
        hIconSm: load_app_icon(h_icon_sm).unwrap_or_default(),
    };
    let atom = unsafe { RegisterClassExW(&wc) };
    if atom == 0 {
        let code = unsafe { GetLastError() }.0;
        if code != ERROR_CLASS_ALREADY_EXISTS {
            return Err(format!("RegisterClassExW failed (Windows error {code})"));
        }
    }
    Ok(())
}

/// Create a top-level overlapped window. The caller owns it and must destroy it.
pub fn create_window(
    class_name: &str,
    title: &str,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
) -> Result<HWND, String> {
    let class = wide(class_name);
    let title = wide(title);
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_OVERLAPPEDWINDOW | WS_VSCROLL,
            x,
            y,
            w,
            h,
            None,
            None,
            hinstance(),
            None,
        )
    }
    .map_err(|e| format!("CreateWindowExW: {e}"))
}

/// Top-left corner for a window placed just outside the virtual screen: still
/// visible to the window manager and painted, but out of reach of the pointer.
pub fn offscreen_position() -> (i32, i32) {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
    };
    unsafe {
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN) + GetSystemMetrics(SM_CXVIRTUALSCREEN) + 64;
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN) + 64;
        (x, y)
    }
}

/// Invalidate the client area and paint it now: the `WM_PAINT` runs before
/// this returns. Call it with no borrow of the window state alive, because
/// `WM_PAINT` re-enters the window procedure.
pub fn paint_now(hwnd: HWND) {
    unsafe {
        let _ = InvalidateRect(hwnd, None, false);
        let _ = UpdateWindow(hwnd);
    }
}

pub fn get_dpi(hwnd: HWND) -> f32 {
    let d = unsafe { GetDpiForWindow(hwnd) } as f32;
    if d <= 0.0 {
        96.0
    } else {
        d
    }
}

pub fn client_size_px(hwnd: HWND) -> (i32, i32) {
    let mut rc = RECT::default();
    if unsafe { GetClientRect(hwnd, &mut rc) }.is_ok() {
        ((rc.right - rc.left).max(1), (rc.bottom - rc.top).max(1))
    } else {
        (1, 1)
    }
}

/// Resize the window so its client area is `w_dip` x `h_dip` at the current DPI.
pub fn set_client_size_dip(hwnd: HWND, w_dip: f32, h_dip: f32) -> Result<(), String> {
    let dpi = get_dpi(hwnd);
    let cw = (w_dip * dpi / 96.0).round() as i32;
    let ch = (h_dip * dpi / 96.0).round() as i32;
    let mut wr = RECT::default();
    let mut cr = RECT::default();
    unsafe {
        GetWindowRect(hwnd, &mut wr).map_err(|e| format!("GetWindowRect: {e}"))?;
        GetClientRect(hwnd, &mut cr).map_err(|e| format!("GetClientRect: {e}"))?;
    }
    let ww = cw + ((wr.right - wr.left) - (cr.right - cr.left));
    let wh = ch + ((wr.bottom - wr.top) - (cr.bottom - cr.top));
    unsafe {
        SetWindowPos(hwnd, HWND::default(), 0, 0, ww, wh, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE)
            .map_err(|e| format!("SetWindowPos: {e}"))?;
    }
    Ok(())
}

pub fn set_title(hwnd: HWND, title: &str) {
    let w = wide(title);
    unsafe {
        let _ = SetWindowTextW(hwnd, PCWSTR(w.as_ptr()));
    }
}
