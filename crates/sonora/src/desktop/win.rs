//! Windows: whether the desktop on the main screen shows, kept up to date from a small thread of
//! its own, and how the lyrics window is made to sit on it. A window covers the desktop when it
//! is on the main screen, visible on this virtual desktop and not minimized, and takes up at least
//! a third of it; a small window left open is no more in the way than a floating one on Hyprland.

use std::thread;
use std::time::Duration;

use futures::channel::mpsc::UnboundedSender;
use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_EXSTYLE, GetClassNameW, GetWindowLongPtrW, GetWindowRect, HWND_BOTTOM,
    IsIconic, IsWindowVisible, LWA_ALPHA, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
};

/// How often the windows are looked over. A look is one walk of the window list, well under a
/// millisecond.
const LOOK: Duration = Duration::from_millis(300);
/// The share of the main screen a window has to take up to hide the lyrics.
const COVERS: f64 = 1. / 3.;
/// Windows that are the desktop itself, or always there, and never count.
const SHELL: [&str; 4] = [
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
];

/// Sends whether the desktop shows now, then again on every change, until the receiver goes.
pub fn watch(sender: UnboundedSender<bool>) {
    let spawned = thread::Builder::new()
        .name("desktop-watch".into())
        .spawn(move || {
            let mut last = None;
            loop {
                let now = empty();
                if last != Some(now) {
                    last = Some(now);
                    if sender.unbounded_send(now).is_err() {
                        return;
                    }
                }
                thread::sleep(LOOK);
            }
        });
    if let Err(error) = spawned {
        log::warn!("desktop lyrics: cannot watch the desktop: {error}");
    }
}

/// The main screen's work area, the part the taskbar leaves, in physical pixels.
pub fn work_area() -> Option<RECT> {
    // Safety: plain Win32 calls on a stack value of the size they are told.
    unsafe {
        let monitor = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        (GetMonitorInfoW(monitor, &mut info) != 0).then_some(info.rcWork)
    }
}

/// True while no window covers the main screen.
fn empty() -> bool {
    let Some(screen) = work_area() else {
        return false;
    };
    let mut look = Look {
        screen,
        covered: false,
    };
    // Safety: the callback only runs during this call, and `look` outlives it.
    unsafe { EnumWindows(Some(each), &mut look as *mut Look as LPARAM) };
    !look.covered
}

struct Look {
    screen: RECT,
    covered: bool,
}

unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> i32 {
    // Safety: `lparam` is the `Look` that `empty` passed, alive for the whole walk.
    let look = unsafe { &mut *(lparam as *mut Look) };
    if unsafe { covers(hwnd, look.screen) } {
        look.covered = true;
        return 0;
    }
    1
}

/// Whether `hwnd` is a window someone is looking at, over a good part of `screen`.
unsafe fn covers(hwnd: HWND, screen: RECT) -> bool {
    unsafe {
        if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
            return false;
        }
        // tool windows are tray menus, overlays and the lyrics themselves
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        if style & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) != 0 {
            return false;
        }
        // a window on another virtual desktop, or an app Windows has put away, is cloaked
        let mut cloaked = 0u32;
        let asked = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED as u32,
            &mut cloaked as *mut u32 as *mut _,
            std::mem::size_of::<u32>() as u32,
        );
        if asked == 0 && cloaked != 0 {
            return false;
        }
        let mut class = [0u16; 64];
        let length = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32).max(0) as usize;
        let class = String::from_utf16_lossy(&class[..length]);
        if SHELL.contains(&class.as_str()) {
            return false;
        }
        let mut rect: RECT = std::mem::zeroed();
        if GetWindowRect(hwnd, &mut rect) == 0 {
            return false;
        }
        let overlap = |a: (i32, i32), b: (i32, i32)| (a.1.min(b.1) - a.0.max(b.0)).max(0) as f64;
        let shared = overlap((rect.left, rect.right), (screen.left, screen.right))
            * overlap((rect.top, rect.bottom), (screen.top, screen.bottom));
        let whole =
            ((screen.right - screen.left) as f64 * (screen.bottom - screen.top) as f64).max(1.);
        shared / whole >= COVERS
    }
}

/// Makes the lyrics window part of the desktop: clicks go through it, it never takes focus or
/// shows in Alt+Tab, it sits under every other window, and it fills the main screen's work area.
pub fn settle(window: &gpui::Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    // GPUI's own `window_handle` is another thing, so the trait's is named
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    let hwnd = handle.hwnd.get() as HWND;
    let area = work_area();
    // Safety: `hwnd` is this process's own window, alive while `window` is.
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let style = (style & !WS_EX_TOPMOST)
            | WS_EX_LAYERED
            | WS_EX_TRANSPARENT
            | WS_EX_NOACTIVATE
            | WS_EX_TOOLWINDOW;
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style as isize);
        // a layered window shows nothing until told how opaque it is; the lyrics bring their own
        SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);
        match area {
            Some(area) => SetWindowPos(
                hwnd,
                HWND_BOTTOM,
                area.left,
                area.top,
                area.right - area.left,
                area.bottom - area.top,
                SWP_NOACTIVATE,
            ),
            None => SetWindowPos(
                hwnd,
                HWND_BOTTOM,
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
            ),
        };
    }
}
