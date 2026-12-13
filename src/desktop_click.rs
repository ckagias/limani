//! macOS's "Click wallpaper to show desktop": a click on the bare desktop, not on an icon and
//! not a drag, shows the desktop, and another brings the windows back, as Win+D does.
//!
//! The clicks are heard by a low-level mouse hook on a thread of its own, so that nothing
//! Limani is busy with ever holds the pointer up. The hook only passes the left button's
//! presses and releases on; `Press` decides what they were.

use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::System::Variant::{VARIANT, VT_I4};
use windows::Win32::UI::Accessibility::{AccessibleObjectFromPoint, IAccessible};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetCapture, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, EnumWindows, GA_PARENT, GUI_INMENUMODE, GUI_POPUPMENUMODE, GUITHREADINFO,
    GetAncestor, GetForegroundWindow, GetGUIThreadInfo, GetMessageW, GetShellWindow,
    GetSystemMetrics, GetWindowThreadProcessId, IsWindowVisible, MSG, MSLLHOOKSTRUCT, PM_NOREMOVE,
    PeekMessageW, PostMessageW, PostThreadMessageW, SM_CXDRAG, SM_CYDRAG, SetWindowsHookExW,
    UnhookWindowsHookEx, WH_MOUSE_LL, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_QUIT, WindowFromPoint,
};
use windows::core::BOOL;

/// Where the presses and releases are posted, and as what message.
static NOTIFY: AtomicIsize = AtomicIsize::new(0);
static MESSAGE: AtomicU32 = AtomicU32::new(0);
/// The hook's thread, while there is one.
static THREAD: Mutex<Option<u32>> = Mutex::new(None);

/// Listens for clicks, or stops. They're posted to `notify` as `message`, with the point in
/// lparam and 1 in wparam for a press, 0 for a release.
pub fn set_on(on: bool, notify: HWND, message: u32) {
    let mut thread = THREAD.lock().unwrap_or_else(|e| e.into_inner());
    if !on {
        if let Some(id) = thread.take() {
            unsafe {
                let _ = PostThreadMessageW(id, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
        return;
    }
    if thread.is_some() {
        return;
    }
    NOTIFY.store(notify.0 as isize, Ordering::Release);
    MESSAGE.store(message, Ordering::Release);
    let (ready, started) = std::sync::mpsc::channel();
    std::thread::spawn(move || unsafe {
        // So that the quit message has a queue to reach, however soon it comes.
        let mut message = MSG::default();
        let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
        // Without the hook there's no thread to remember, so switching it on tries again.
        let Ok(hook) = SetWindowsHookExW(WH_MOUSE_LL, Some(heard), None, 0) else {
            return;
        };
        let _ = ready.send(GetCurrentThreadId());
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {}
        let _ = UnhookWindowsHookEx(hook);
    });
    *thread = started.recv().ok();
}

unsafe extern "system" fn heard(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let kind = wparam.0 as u32;
    if code >= 0 && (kind == WM_LBUTTONDOWN || kind == WM_LBUTTONUP) {
        let at = unsafe { (*(lparam.0 as *const MSLLHOOKSTRUCT)).pt };
        let notify = HWND(NOTIFY.load(Ordering::Acquire) as *mut _);
        unsafe {
            let _ = PostMessageW(
                Some(notify),
                MESSAGE.load(Ordering::Acquire),
                WPARAM(usize::from(kind == WM_LBUTTONDOWN)),
                LPARAM((at.x as u32 as u64 | (at.y as u32 as u64) << 32) as isize),
            );
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// The point a posted press or release was at.
pub fn point(lparam: LPARAM) -> POINT {
    POINT {
        x: lparam.0 as i32,
        y: (lparam.0 as u64 >> 32) as i32,
    }
}

/// Follows the left button from a press on the bare desktop to its release.
#[derive(Default)]
pub struct Press {
    down: Option<POINT>,
    /// When the last click that counted was.
    clicked: Option<Instant>,
}

impl Press {
    /// The button went down at `at`; `counts` is whether that was a plain press on the bare
    /// desktop.
    pub fn down(&mut self, at: POINT, counts: bool) {
        self.down = counts.then_some(at);
    }

    /// The button came up at `at`, `now`: true if that made a click, the pointer having
    /// stayed within `slack` of where it went down. The second of a double-click, within
    /// `double` of the first, is none: it would bring back what the first put away.
    pub fn up(&mut self, at: POINT, slack: (i32, i32), now: Instant, double: Duration) -> bool {
        let still = self.down.take().is_some_and(|down| {
            (at.x - down.x).abs() <= slack.0 && (at.y - down.y).abs() <= slack.1
        });
        let again = self
            .clicked
            .is_some_and(|last| now.duration_since(last) <= double);
        if still {
            self.clicked = Some(now);
        }
        still && !again
    }
}

/// How far the pointer may move and still have clicked rather than dragged.
pub fn slack() -> (i32, i32) {
    unsafe { (GetSystemMetrics(SM_CXDRAG), GetSystemMetrics(SM_CYDRAG)) }
}

/// Whether a press at `at` is a plain one on the bare desktop: no modifier held, nothing of
/// Limani's or of Start's open to be put away by it, and no icon under the pointer.
pub fn on_bare_desktop(at: POINT) -> bool {
    let held = [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN]
        .iter()
        .any(|key| unsafe { GetAsyncKeyState(i32::from(key.0)) } < 0);
    let front = unsafe { GetForegroundWindow() };
    // A menu or panel that's open takes this click to close: it holds the mouse, or has the
    // front. The Dock and menu bar may keep the front after a menu has gone, and the settings
    // window is an ordinary window.
    let panel = !unsafe { GetCapture() }.is_invalid()
        || crate::running::is_own(front)
            && !matches!(
                crate::running::class_name(front).as_str(),
                "LimaniSettings" | "LimaniDock" | "LimaniMirror" | "LimaniMenuBar"
            );
    if held || panel || crate::running::is_start_or_search(front) || menu_open(front) {
        return false;
    }
    let window = unsafe { WindowFromPoint(at) };
    match crate::running::class_name(window).as_str() {
        // The list of icons, or whatever is left with the icons hidden.
        "SysListView32" => {
            let holder = unsafe { GetAncestor(window, GA_PARENT) };
            crate::running::class_name(holder) == "SHELLDLL_DefView" && no_icon_at(at)
        }
        "SHELLDLL_DefView" | "WorkerW" | "Progman" => true,
        _ => false,
    }
}

/// Whether something else is open that this click only closes: a menu of any program's, or
/// Windows' notification centre or quick settings.
fn menu_open(front: HWND) -> bool {
    if matches!(
        crate::running::class_name(front).as_str(),
        "Windows.UI.Core.CoreWindow" | "ControlCenterWindow"
    ) {
        return true;
    }
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    let thread = unsafe { GetWindowThreadProcessId(front, None) };
    if thread != 0
        && unsafe { GetGUIThreadInfo(thread, &mut info) }.is_ok()
        && info.flags.0 & (GUI_INMENUMODE.0 | GUI_POPUPMENUMODE.0) != 0
    {
        return true;
    }
    unsafe extern "system" fn look(window: HWND, found: LPARAM) -> BOOL {
        if !unsafe { IsWindowVisible(window) }.as_bool() || cloaked(window) {
            return true.into();
        }
        let menu = match crate::running::class_name(window).as_str() {
            "#32768" => true,
            // Explorer's own menus, as on the desktop, are drawn this way.
            "Xaml_WindowedPopupClass" | "Microsoft.UI.Content.PopupWindowSiteBridge" => {
                let (mut owner, mut shell) = (0, 0);
                unsafe {
                    GetWindowThreadProcessId(window, Some(&mut owner));
                    GetWindowThreadProcessId(GetShellWindow(), Some(&mut shell));
                }
                owner == shell
            }
            _ => false,
        };
        if menu {
            unsafe { *(found.0 as *mut bool) = true };
        }
        (!menu).into()
    }
    let mut found = false;
    let _ = unsafe { EnumWindows(Some(look), LPARAM(&raw mut found as isize)) };
    found
}

/// Whether `window` is one Windows keeps out of sight, as it does shell surfaces.
fn cloaked(window: HWND) -> bool {
    let mut value = 0u32;
    unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED,
            (&raw mut value).cast(),
            size_of::<u32>() as u32,
        )
    }
    .is_ok()
        && value != 0
}

/// Whether the desktop's list has nothing but itself at `at`, as Windows' accessibility tells
/// it. False if it won't say, so a doubtful click does nothing.
fn no_icon_at(at: POINT) -> bool {
    unsafe {
        let mut object: Option<IAccessible> = None;
        let mut child = VARIANT::default();
        if AccessibleObjectFromPoint(at, &mut object, &mut child).is_err() || object.is_none() {
            return false;
        }
        let value = &child.Anonymous.Anonymous;
        // 0 is the list itself; an icon has its number.
        value.vt == VT_I4 && value.Anonymous.lVal == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_press_and_release_in_one_place_is_a_click() {
        let at = |x, y| POINT { x, y };
        let start = Instant::now();
        let later = |seconds| start + Duration::from_secs(seconds);
        let double = Duration::from_millis(500);
        let mut press = Press::default();
        press.down(at(10, 10), true);
        assert!(press.up(at(12, 9), (4, 4), later(0), double));
        assert!(
            !press.up(at(10, 10), (4, 4), later(1), double),
            "one click a press"
        );
        press.down(at(10, 10), true);
        assert!(!press.up(at(60, 10), (4, 4), later(2), double), "a drag");
        press.down(at(10, 10), false);
        assert!(
            !press.up(at(10, 10), (4, 4), later(3), double),
            "not on the bare desktop"
        );
        press.down(at(10, 10), true);
        assert!(press.up(at(10, 10), (4, 4), later(4), double));
        press.down(at(10, 10), true);
        let soon = later(4) + Duration::from_millis(200);
        assert!(
            !press.up(at(10, 10), (4, 4), soon, double),
            "a double-click"
        );
    }

    #[test]
    fn a_point_left_or_above_the_first_screen_survives_the_posting() {
        let at = POINT { x: -1075, y: -600 };
        let lparam = LPARAM((at.x as u32 as u64 | (at.y as u32 as u64) << 32) as isize);
        assert_eq!(point(lparam), at);
    }
}
