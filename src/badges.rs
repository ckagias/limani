//! The badges apps put on their taskbar buttons, such as Discord's unread count, for the Dock's
//! icons. Windows doesn't let one program read another's, but an app doesn't hand them to the
//! taskbar directly either: it asks the taskbar's window (the first `Shell_TrayWnd`, which is
//! the dock's own, see `tray`) which window takes care of the buttons, and sends them there.
//! While badges are on, that's a hidden window of the dock's. It keeps a copy and passes them on
//! to Explorer, whose taskbar shows them once Limani quits.
//!
//! An app asks only once, so one that set a badge before Limani started may have to be
//! restarted. The messages, which Windows doesn't document, are as Muelle found them
//! (github.com/crafter-station/Muelle, MIT).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use tiny_skia::Pixmap;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{BITMAP, DeleteObject, GetObjectW, HGDIOBJ};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, GetIconInfo, GetPropW, HICON, ICONINFO, IsWindow, PostMessageW,
    SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_USER, WS_EX_TOOLWINDOW,
};
use windows::core::w;

use crate::{running, shell, tray, win};

/// The messages apps send for their taskbar buttons all fall in here.
const CALLS: std::ops::RangeInclusive<u32> = WM_USER + 50..=WM_USER + 100;
const MARK_FULLSCREEN: u32 = WM_USER + 60;
const SET_PROGRESS_VALUE: u32 = WM_USER + 64;
const SET_PROGRESS_STATE: u32 = WM_USER + 65;
/// The button's window in wParam, and its badge, an icon, in lParam: none takes it away.
const SET_OVERLAY_ICON: u32 = WM_USER + 79;
/// Where messages registered by name start: adding, removing and activating buttons.
const REGISTERED: u32 = 0xC000;

pub struct Badge {
    /// The window whose button it's on.
    pub window: running::Window,
    pub picture: Pixmap,
}

thread_local! {
    static WINDOW: Cell<Option<HWND>> = const { Cell::new(None) };
    static ON: Cell<bool> = const { Cell::new(false) };
    /// Who to tell of changes, and with which message.
    static NOTIFY: Cell<Option<(HWND, u32)>> = const { Cell::new(None) };
    static BADGES: RefCell<Vec<Rc<Badge>>> = const { RefCell::new(Vec::new()) };
}

/// Starts or stops taking badges; `notify` gets `message` whenever one changes.
pub fn set_on(on: bool, notify: HWND, message: u32) {
    NOTIFY.set(Some((notify, message)));
    ON.set(on);
    if !on {
        BADGES.take();
    } else if WINDOW.get().is_none() {
        win::register(win::bare_class(w!("LimaniTaskband"), taskband_proc));
        WINDOW.set(win::popup(WS_EX_TOOLWINDOW, w!("LimaniTaskband"), w!("")).ok());
    }
}

/// The window apps should send their taskbar buttons' messages to, while badges are on.
pub fn window() -> Option<HWND> {
    WINDOW.get().filter(|_| ON.get())
}

/// The badges set now, newest last.
pub fn all() -> Vec<Rc<Badge>> {
    BADGES.with_borrow_mut(|badges| {
        badges.retain(|b| unsafe { IsWindow(Some(b.window.hwnd)) }.as_bool());
        badges.clone()
    })
}

unsafe extern "system" fn taskband_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        SET_OVERLAY_ICON => {
            set(HWND(wparam.0 as *mut _), HICON(lparam.0 as *mut _));
            forward(message, wparam, lparam);
            LRESULT(0)
        }
        MARK_FULLSCREEN | SET_PROGRESS_VALUE | SET_PROGRESS_STATE | REGISTERED.. => {
            forward(message, wparam, lparam);
            LRESULT(0)
        }
        // The others may hold memory handles made for this process, which would mean nothing
        // to Explorer. They're for the buttons of previews nobody can see.
        _ if CALLS.contains(&message) => LRESULT(0),
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

/// Passes a message on to the window that takes care of Explorer's own taskbar buttons.
fn forward(message: u32, wparam: WPARAM, lparam: LPARAM) {
    let Some(explorer) = shell::explorer_tray() else {
        return;
    };
    unsafe {
        let band = HWND(GetPropW(explorer, w!("TaskbandHWND")).0);
        if !band.is_invalid() {
            SendMessageTimeoutW(band, message, wparam, lparam, SMTO_ABORTIFHUNG, 500, None);
        }
    }
}

fn set(hwnd: HWND, icon: HICON) {
    // Copied now: the app may destroy its icon once this returns.
    let badge = picture(icon).map(|picture| {
        Rc::new(Badge {
            window: running::window(hwnd),
            picture,
        })
    });
    BADGES.with_borrow_mut(|badges| {
        badges.retain(|b| b.window.hwnd != hwnd);
        if ON.get() {
            badges.extend(badge);
        }
    });
    if let Some((notify, message)) = NOTIFY.get() {
        unsafe {
            let _ = PostMessageW(Some(notify), message, WPARAM(0), LPARAM(0));
        }
    }
}

/// `icon` as a picture, at its own size.
fn picture(icon: HICON) -> Option<Pixmap> {
    let mut info = ICONINFO::default();
    let mut bitmap = BITMAP::default();
    unsafe {
        GetIconInfo(icon, &mut info).ok()?;
        GetObjectW(
            HGDIOBJ(info.hbmMask.0),
            size_of::<BITMAP>() as i32,
            Some((&raw mut bitmap).cast()),
        );
        let _ = DeleteObject(HGDIOBJ(info.hbmMask.0));
        let _ = DeleteObject(HGDIOBJ(info.hbmColor.0));
    }
    tray::render(icon, bitmap.bmWidth.clamp(0, 256) as u32)
}
