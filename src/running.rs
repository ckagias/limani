//! Windows that would show on the taskbar, with the app each belongs to, and a listener that says when windows come and go so the dock can look again.

use std::cell::Cell;
use std::collections::HashMap;

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_TRANSITIONS_FORCEDISABLED, DwmGetWindowAttribute, DwmSetWindowAttribute,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_OBJECT_CLOAKED, EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE, EVENT_OBJECT_UNCLOAKED,
    EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART, EnumWindows,
    GA_ROOTOWNER, GW_OWNER, GWL_EXSTYLE, GetAncestor, GetClassNameW, GetForegroundWindow,
    GetWindow, GetWindowLongW, GetWindowTextLengthW, GetWindowThreadProcessId, IsIconic,
    IsWindowVisible, OBJID_WINDOW, PostMessageW, SW_MINIMIZE, SW_RESTORE, SetForegroundWindow,
    ShowWindow, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, PWSTR};

/// Shell windows that look like app windows but are part of Windows itself.
const SHELL_CLASSES: [&str; 4] = [
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
];

thread_local! {
    /// The window to tell, the message for windows coming and going, and the message for
    /// the foreground window changing.
    static NOTIFY: Cell<Option<(HWND, u32, u32)>> = const { Cell::new(None) };
}

/// Posts `message` to `hwnd` whenever a window anywhere appears, disappears, or is cloaked or
/// uncloaked. These arrive in bursts, so the receiver should wait for quiet before looking.
/// `focus_message` is posted when another window comes to the front or one is minimized or
/// restored.
pub fn watch(hwnd: HWND, message: u32, focus_message: u32) {
    NOTIFY.set(Some((hwnd, message, focus_message)));
    let ranges = [
        (EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE),
        (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
        (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
        (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
    ];
    for (first, last) in ranges {
        unsafe {
            SetWinEventHook(
                first,
                last,
                None,
                Some(on_window_event),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            );
        }
    }
}

unsafe extern "system" fn on_window_event(
    _hook: HWINEVENTHOOK,
    event: u32,
    _hwnd: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    if object != OBJID_WINDOW.0 || child != 0 {
        return;
    }
    if let Some((hwnd, windows_message, focus_message)) = NOTIFY.get() {
        let message = match event {
            EVENT_SYSTEM_FOREGROUND | EVENT_SYSTEM_MINIMIZESTART | EVENT_SYSTEM_MINIMIZEEND => {
                focus_message
            }
            _ => windows_message,
        };
        unsafe {
            let _ = PostMessageW(Some(hwnd), message, WPARAM(0), LPARAM(0));
        }
    }
}

/// The top-level window the user is working in: the foreground window, or for a dialog, the
/// window that owns it. None while it's minimized or there's no foreground window.
pub fn foreground_window() -> Option<HWND> {
    unsafe {
        let foreground = GetForegroundWindow();
        if foreground.is_invalid() {
            return None;
        }
        let root = GetAncestor(foreground, GA_ROOTOWNER);
        let root = if root.is_invalid() { foreground } else { root };
        (!IsIconic(root).as_bool()).then_some(root)
    }
}

/// A window the taskbar would show a button for.
pub struct Window {
    pub hwnd: HWND,
    /// Lower-case app ID the window declares, if any.
    pub aumid: Option<String>,
    /// Lower-case full path of the window's executable.
    pub exe: Option<String>,
    /// Lower-case file name of the window's executable.
    pub exe_name: Option<String>,
}

/// Windows that have a taskbar button, front to back.
pub fn taskbar_windows() -> Vec<Window> {
    let mut found = Search::default();
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM((&raw mut found) as isize));
    }
    found.windows
}

#[derive(Default)]
struct Search {
    windows: Vec<Window>,
    exes: HashMap<u32, Option<String>>,
}

unsafe extern "system" fn visit(hwnd: HWND, search: LPARAM) -> BOOL {
    let search = unsafe { &mut *(search.0 as *mut Search) };
    if !is_taskbar_window(hwnd) {
        return true.into();
    }
    let class = class_name(hwnd);
    if SHELL_CLASSES.contains(&class.as_str()) {
        return true.into();
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    let exe = search
        .exes
        .entry(pid)
        .or_insert_with(|| exe_path(pid))
        .clone();
    let exe_name = exe.as_deref().and_then(file_name);
    let mut aumid = window_app_id(hwnd);
    if exe_name.as_deref() == Some("explorer.exe") {
        // explorer.exe also runs the desktop and other shell windows; only its folder
        // windows are File Explorer.
        if class != "CabinetWClass" {
            return true.into();
        }
        aumid.get_or_insert_with(|| EXPLORER_APP_ID.to_owned());
    }
    search.windows.push(Window {
        hwnd,
        aumid,
        exe,
        exe_name,
    });
    true.into()
}

const EXPLORER_APP_ID: &str = "microsoft.windows.explorer";

fn window_app_id(hwnd: HWND) -> Option<String> {
    let store: IPropertyStore = unsafe { SHGetPropertyStoreForWindow(hwnd).ok()? };
    crate::apps::string_property(&store)
}

/// Roughly the rule the taskbar uses: visible, not cloaked, not a tool window, and either
/// unowned or explicitly marked as an app window. Untitled windows are helpers, not apps.
fn is_taskbar_window(hwnd: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || GetWindowTextLengthW(hwnd) == 0 {
            return false;
        }
        let mut cloaked = 0u32;
        let cloak_known = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        )
        .is_ok();
        if cloak_known && cloaked != 0 {
            return false;
        }
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if ex_style & WS_EX_TOOLWINDOW.0 != 0 {
            return false;
        }
        ex_style & WS_EX_APPWINDOW.0 != 0 || GetWindow(hwnd, GW_OWNER).is_err()
    }
}

/// Whether `hwnd` is the desktop itself rather than an app's window.
pub fn is_desktop(hwnd: HWND) -> bool {
    matches!(class_name(hwnd).as_str(), "Progman" | "WorkerW")
}

/// Whether `hwnd` belongs to the dock itself.
pub fn is_own(hwnd: HWND) -> bool {
    let mut process = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut process)) };
    process == std::process::id()
}

fn class_name(hwnd: HWND) -> String {
    let mut buffer = [0u16; 64];
    let len = unsafe { GetClassNameW(hwnd, &mut buffer) };
    String::from_utf16_lossy(&buffer[..len.max(0) as usize])
}

fn exe_path(pid: u32) -> Option<String> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buffer = [0u16; 1024];
        let mut len = buffer.len() as u32;
        let named = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(process);
        named.ok()?;
        Some(String::from_utf16_lossy(&buffer[..len as usize]).to_lowercase())
    }
}

pub fn file_name(path: &str) -> Option<String> {
    let name = path.rsplit(['\\', '/']).next()?.trim();
    (!name.is_empty()).then(|| name.to_lowercase())
}

/// Brings a window to the front the way clicking its taskbar button does, restoring it first
/// if it's minimized.
pub fn activate(hwnd: HWND) {
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    }
}

/// Turns Windows' minimize and restore animation off or on for every window, without saving
/// the change: some apps put their windows' own setting back, which `set_animations` can't
/// stop. Returns whether it was on before.
pub fn set_minimize_animation(on: bool) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        ANIMATIONINFO, SPI_GETANIMATION, SPI_SETANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
        SystemParametersInfoW,
    };
    let mut info = ANIMATIONINFO {
        cbSize: size_of::<ANIMATIONINFO>() as u32,
        iMinAnimate: 0,
    };
    let flags = SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0);
    unsafe {
        let was_on = SystemParametersInfoW(
            SPI_GETANIMATION,
            info.cbSize,
            Some((&raw mut info).cast()),
            flags,
        )
        .is_ok()
            && info.iMinAnimate != 0;
        if was_on != on {
            info.iMinAnimate = on.into();
            let _ = SystemParametersInfoW(
                SPI_SETANIMATION,
                info.cbSize,
                Some((&raw mut info).cast()),
                flags,
            );
        }
        was_on
    }
}

/// Where `hwnd`, minimized, will be on screen once restored, borders included: its normal
/// place, or its monitor's work area if it was maximized.
pub fn restored_rect(hwnd: HWND) -> Option<RECT> {
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect,
    };
    use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_STYLE, GetWindowPlacement, SM_CXPADDEDBORDER, SM_CXSIZEFRAME, SM_CYSIZEFRAME,
        WINDOWPLACEMENT, WPF_RESTORETOMAXIMIZED, WS_THICKFRAME,
    };
    let mut placement = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    unsafe { GetWindowPlacement(hwnd, &mut placement) }.ok()?;
    let normal = placement.rcNormalPosition;
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let monitor = MonitorFromRect(&normal, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(monitor, &mut info).ok().ok()?;
    }
    if placement.flags.0 & WPF_RESTORETOMAXIMIZED.0 == 0 {
        // The normal place is counted from the work area's corner, not the screen's (unless
        // it's a tool window), so a menu bar at the top pushes it down.
        let tool = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32 & WS_EX_TOOLWINDOW.0 != 0;
        return Some(if tool {
            normal
        } else {
            let dx = info.rcWork.left - info.rcMonitor.left;
            let dy = info.rcWork.top - info.rcMonitor.top;
            RECT {
                left: normal.left + dx,
                top: normal.top + dy,
                right: normal.right + dx,
                bottom: normal.bottom + dy,
            }
        });
    }
    // A maximized window's resize borders hang off the work area's edges.
    let resizable = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32 & WS_THICKFRAME.0 != 0;
    let (bx, by) = if resizable {
        unsafe {
            let dpi = GetDpiForWindow(hwnd);
            let padded = GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
            (
                GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + padded,
                GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + padded,
            )
        }
    } else {
        (0, 0)
    };
    let work = info.rcWork;
    Some(RECT {
        left: work.left - bx,
        top: work.top - by,
        right: work.right + bx,
        bottom: work.bottom + by,
    })
}

/// Turns Windows' own minimize and restore animations off or on for one window, so the dock's
/// zoom isn't followed by a second animation of the same window.
pub fn set_animations(hwnd: HWND, on: bool) {
    let disabled = windows::core::BOOL::from(!on);
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_TRANSITIONS_FORCEDISABLED,
            (&raw const disabled).cast(),
            size_of::<windows::core::BOOL>() as u32,
        );
    }
}

pub fn minimize(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_MINIMIZE);
    }
}

/// Whether `hwnd` is the window in front and not minimized.
pub fn is_in_front(hwnd: HWND) -> bool {
    unsafe { GetForegroundWindow() == hwnd && !IsIconic(hwnd).as_bool() }
}

#[cfg(test)]
mod restore_tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GetWindowRect, SW_MAXIMIZE, SW_SHOWNORMAL, WINDOW_EX_STYLE,
        WS_OVERLAPPEDWINDOW,
    };
    use windows::core::w;

    /// Where the window really is after restoring, against where the dock predicted.
    fn check(hwnd: HWND, show: windows::Win32::UI::WindowsAndMessaging::SHOW_WINDOW_CMD) {
        unsafe {
            let _ = ShowWindow(hwnd, show);
            std::thread::sleep(std::time::Duration::from_millis(300));
            let _ = ShowWindow(hwnd, SW_MINIMIZE);
            std::thread::sleep(std::time::Duration::from_millis(300));
            let predicted = restored_rect(hwnd).unwrap();
            let was_on = set_minimize_animation(false);
            let _ = ShowWindow(hwnd, SW_RESTORE);
            let mut actual = RECT::default();
            GetWindowRect(hwnd, &mut actual).unwrap();
            if was_on {
                set_minimize_animation(true);
            }
            println!("{show:?}: predicted {predicted:?}, actual {actual:?}");
            assert_eq!(
                (
                    predicted.left,
                    predicted.top,
                    predicted.right,
                    predicted.bottom
                ),
                (actual.left, actual.top, actual.right, actual.bottom)
            );
        }
    }

    #[test]
    #[ignore = "shows a window"]
    fn restored_rect_is_where_the_window_reappears() {
        let x: i32 = std::env::var("LIMANI_TEST_X")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(200);
        let y: i32 = std::env::var("LIMANI_TEST_Y")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(200);
        unsafe {
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("Limani restore test"),
                WS_OVERLAPPEDWINDOW,
                x,
                y,
                500,
                350,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            check(hwnd, SW_SHOWNORMAL);
            check(hwnd, SW_MAXIMIZE);
            let _ = DestroyWindow(hwnd);
        }
    }
}
