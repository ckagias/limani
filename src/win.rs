//! Window plumbing every Limani window shares: registering a class, creating a popup, raising
//! it above other windows, its timers, and the message loop a panel runs while it's open.

use std::cell::Cell;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DispatchMessageW, GetCursorPos, GetMessageW, HTCLIENT, HWND_TOPMOST,
    IDC_ARROW, KillTimer, LoadCursorW, MSG, PostQuitMessage, RegisterClassExW,
    SET_WINDOW_POS_FLAGS, SWP_NOMOVE, SWP_NOSIZE, SetCursor, SetTimer, SetWindowPos,
    TranslateMessage, WINDOW_EX_STYLE, WNDCLASSEXW, WS_POPUP,
};
use windows::core::{PCWSTR, Result};

pub type WindowProc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

/// A window class `name` run by `proc`, showing the arrow pointer. Change other fields with
/// struct update syntax before passing it to `register`.
pub fn class(name: PCWSTR, proc: WindowProc) -> WNDCLASSEXW {
    WNDCLASSEXW {
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        ..bare_class(name, proc)
    }
}

/// A window class with no pointer of its own, for windows the pointer passes through or never
/// rests on.
pub fn bare_class(name: PCWSTR, proc: WindowProc) -> WNDCLASSEXW {
    WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(proc),
        lpszClassName: name,
        ..Default::default()
    }
}

/// Registers `class` for this program. Registering a class that already exists fails without
/// harm, so panels call this each time they open.
pub fn register(class: WNDCLASSEXW) {
    unsafe {
        let Ok(instance) = GetModuleHandleW(None) else {
            return;
        };
        RegisterClassExW(&WNDCLASSEXW {
            hInstance: instance.into(),
            ..class
        });
    }
}

/// A popup window of `class`, hidden and empty until it's placed and drawn.
pub fn popup(style: WINDOW_EX_STYLE, class: PCWSTR, title: PCWSTR) -> Result<HWND> {
    popup_at(style, class, title, 0, 0, 0, 0)
}

/// A popup window of `class` at `x`, `y`, `width` by `height`, hidden until shown.
pub fn popup_at(
    style: WINDOW_EX_STYLE,
    class: PCWSTR,
    title: PCWSTR,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> Result<HWND> {
    unsafe {
        CreateWindowExW(
            style,
            class,
            title,
            WS_POPUP,
            x,
            y,
            width,
            height,
            None,
            None,
            GetModuleHandleW(None).ok().map(Into::into),
            None,
        )
    }
}

/// Puts `hwnd` above every window that isn't always on top, where it stays, without moving
/// or resizing it. `flags` adds to that, e.g. `SWP_SHOWWINDOW` or `SWP_NOACTIVATE`.
pub fn raise(hwnd: HWND, flags: SET_WINDOW_POS_FLAGS) {
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | flags,
        );
    }
}

/// Waits for this thread's next message and handles it, for a panel that runs its own loop
/// while open. False when the app is quitting: the quit is posted again for the app's own loop,
/// and the panel should close.
pub fn pump() -> bool {
    let mut msg = MSG::default();
    unsafe {
        if GetMessageW(&mut msg, None, 0, 0).0 <= 0 {
            PostQuitMessage(msg.wParam.0 as i32);
            return false;
        }
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    true
}

/// Sends `hwnd` WM_TIMER with `id` every `ms` milliseconds, until stopped. Starting it again
/// restarts the wait.
pub fn start_timer(hwnd: HWND, id: usize, ms: u32) {
    unsafe { SetTimer(Some(hwnd), id, ms, None) };
}

/// Stops timer `id` of `hwnd`, if it's running.
pub fn stop_timer(hwnd: HWND, id: usize) {
    unsafe {
        let _ = KillTimer(Some(hwnd), id);
    }
}

/// The point a mouse message carries in `lparam`, in the window's own pixels.
pub fn point(lparam: LPARAM) -> (i32, i32) {
    (
        (lparam.0 & 0xFFFF) as i16 as i32,
        ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
    )
}

/// Lets Windows take back the pages this process isn't using right now. A window that has
/// just closed leaves its pages in the working set, which Task Manager counts, until Windows
/// is short of memory; the ones the Dock still needs come back as it touches them.
pub fn trim_working_set() {
    use windows::Win32::System::ProcessStatus::K32EmptyWorkingSet;
    use windows::Win32::System::Threading::GetCurrentProcess;
    unsafe {
        let _ = K32EmptyWorkingSet(GetCurrentProcess());
    }
}

/// Where the pointer is on the screen.
pub fn cursor() -> POINT {
    let mut point = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut point);
    }
    point
}

/// Where the pointer is in `hwnd`, in the window's own pixels.
pub fn cursor_in(hwnd: HWND) -> (i32, i32) {
    let mut point = cursor();
    unsafe {
        let _ = ScreenToClient(hwnd, &mut point);
    }
    (point.x, point.y)
}

/// Asks Windows to send `hwnd` WM_MOUSELEAVE once the pointer leaves it. Asked for again after
/// each leave.
pub fn track_leave(hwnd: HWND) {
    let mut track = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    unsafe {
        let _ = TrackMouseEvent(&mut track);
    }
}

/// Sent when the pointer leaves a window, once asked for with `track_leave`.
pub const WM_MOUSELEAVE: u32 = 0x02A3;

/// Whether a WM_SETCURSOR's `lparam` says the pointer is inside the window, not on its frame.
pub fn over_inside(lparam: LPARAM) -> bool {
    (lparam.0 & 0xFFFF) as u32 == HTCLIENT
}

/// Shows pointer `shape`, one of Windows' `IDC_` pointers, in answer to WM_SETCURSOR, and
/// returns what tells Windows it's done.
pub fn show_pointer(shape: PCWSTR) -> LRESULT {
    unsafe {
        if let Ok(cursor) = LoadCursorW(None, shape) {
            SetCursor(Some(cursor));
        }
    }
    LRESULT(1)
}

thread_local! {
    static PRESSED_OUTSIDE: Cell<Option<POINT>> = const { Cell::new(None) };
}

/// An open panel or menu closed because the left button went down at screen `point` outside
/// it. Its window had the mouse captured, so nothing else saw the press.
pub fn pressed_outside(point: POINT) {
    PRESSED_OUTSIDE.set(Some(point));
}

/// Where the press that closed the last panel or menu was, if one did; forgets it.
pub fn take_pressed_outside() -> Option<POINT> {
    PRESSED_OUTSIDE.take()
}
