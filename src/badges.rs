//! The badges apps put on their taskbar buttons, such as Discord's unread count, for the Dock's
//! icons. Windows doesn't let one program read another's, but an app doesn't hand them to the
//! taskbar directly either: it asks the taskbar's window (the first `Shell_TrayWnd`, which is
//! the dock's own, see `tray`) which window takes care of the buttons, and sends them there.
//! While badges are on, that's a hidden window of the dock's. It keeps a copy and passes them on
//! to Explorer, whose taskbar shows them once Limani quits.
//!
//! An app asks only once, so the badges of one that did before Limani started go to Explorer
//! only. Discord's are read off Explorer's taskbar then, as a dot (see `watch_explorer`); other
//! apps have to be restarted. The messages, which Windows doesn't document, are as Muelle found them
//! (github.com/crafter-station/Muelle, MIT).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use tiny_skia::{Color, Pixmap};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{BITMAP, DeleteObject, GetObjectW, HGDIOBJ};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, TreeScope_Descendants, UIA_AutomationIdPropertyId,
    UIA_HelpTextPropertyId,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, FindWindowExW, GetIconInfo, GetPropW, HICON, ICONINFO, IsWindow, PostMessageW,
    SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_APP, WM_USER, WS_EX_TOOLWINDOW,
};
use windows::core::w;

use crate::{render, running, shell, tray, win};

/// The messages apps send for their taskbar buttons all fall in here.
const CALLS: std::ops::RangeInclusive<u32> = WM_USER + 50..=WM_USER + 100;
const MARK_FULLSCREEN: u32 = WM_USER + 60;
const SET_PROGRESS_VALUE: u32 = WM_USER + 64;
const SET_PROGRESS_STATE: u32 = WM_USER + 65;
/// The button's window in wParam, and its badge, an icon, in lParam: none takes it away.
const SET_OVERLAY_ICON: u32 = WM_USER + 79;
/// Where messages registered by name start: adding, removing and activating buttons.
const REGISTERED: u32 = 0xC000;
/// Sent by the thread that reads Explorer's taskbar when `UNREAD` changed.
const WM_UNREAD: u32 = WM_APP + 1;
const EXPLORER_CHECK: Duration = Duration::from_secs(5);

/// The app IDs, in lower case, of the apps whose badge is on Explorer's taskbar only.
static UNREAD: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// Goes up whenever badges turn on or off, which ends the thread reading Explorer's taskbar.
static TURN: AtomicU32 = AtomicU32::new(0);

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
    /// Dots for the apps in `UNREAD`.
    static DOTS: RefCell<Vec<Rc<Badge>>> = const { RefCell::new(Vec::new()) };
}

/// Starts or stops taking badges; `notify` gets `message` whenever one changes.
pub fn set_on(on: bool, notify: HWND, message: u32) {
    NOTIFY.set(Some((notify, message)));
    let changed = ON.replace(on) != on;
    if !on {
        BADGES.take();
        DOTS.take();
    } else if WINDOW.get().is_none() {
        win::register(win::bare_class(w!("LimaniTaskband"), taskband_proc));
        WINDOW.set(win::popup(WS_EX_TOOLWINDOW, w!("LimaniTaskband"), w!("")).ok());
    }
    if changed {
        let turn = TURN.fetch_add(1, Ordering::AcqRel) + 1;
        if let Some(window) = window() {
            watch_explorer(window, turn);
        }
    }
}

/// The window apps should send their taskbar buttons' messages to, while badges are on.
pub fn window() -> Option<HWND> {
    WINDOW.get().filter(|_| ON.get())
}

/// The badges set now, the ones to prefer last.
pub fn all() -> Vec<Rc<Badge>> {
    let mut all = DOTS.with_borrow(Vec::clone);
    BADGES.with_borrow_mut(|badges| {
        badges.retain(|b| unsafe { IsWindow(Some(b.window.hwnd)) }.as_bool());
        all.extend(badges.iter().cloned());
    });
    all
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
        WM_UNREAD => {
            update_dots();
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
    notify();
}

fn notify() {
    if let Some((notify, message)) = NOTIFY.get() {
        unsafe {
            let _ = PostMessageW(Some(notify), message, WPARAM(0), LPARAM(0));
        }
    }
}

/// Keeps `UNREAD` up to date until badges are turned off, telling `window` of changes.
fn watch_explorer(window: HWND, turn: u32) {
    let window = window.0 as usize;
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let Ok(automation) =
            CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
        else {
            return;
        };
        // The last turn's, which no longer has dots.
        let mut last = Vec::new();
        while TURN.load(Ordering::Acquire) == turn {
            // Failing, as while Explorer restarts, says nothing about the badges.
            if let Ok(found) = unread_in_explorer(&automation)
                && found != last
            {
                last.clone_from(&found);
                *UNREAD.lock().unwrap_or_else(|e| e.into_inner()) = found;
                let window = HWND(window as *mut _);
                let _ = PostMessageW(Some(window), WM_UNREAD, WPARAM(0), LPARAM(0));
            }
            std::thread::sleep(EXPLORER_CHECK);
        }
    });
}

/// The apps with a badge on Explorer's taskbar, going by the descriptions apps give badges for
/// screen readers: the taskbar tells them even while hidden.
fn unread_in_explorer(automation: &IUIAutomation) -> windows::core::Result<Vec<String>> {
    let mut found = Vec::new();
    unsafe {
        let tray = shell::explorer_tray().ok_or_else(windows::core::Error::empty)?;
        let buttons = FindWindowExW(
            Some(tray),
            None,
            w!("Windows.UI.Composition.DesktopWindowContentBridge"),
            None,
        )?;
        let wanted = automation.CreateCacheRequest()?;
        wanted.AddProperty(UIA_AutomationIdPropertyId)?;
        wanted.AddProperty(UIA_HelpTextPropertyId)?;
        let all = automation.ElementFromHandle(buttons)?.FindAllBuildCache(
            TreeScope_Descendants,
            &automation.CreateTrueCondition()?,
            &wanted,
        )?;
        for i in 0..all.Length()? {
            let button = all.GetElement(i)?;
            let id = String::from_utf16_lossy(&button.CachedAutomationId()?);
            let text = String::from_utf16_lossy(&button.CachedHelpText()?);
            found.extend(unread_app(&id, &text));
        }
    }
    Ok(found)
}

/// The app ID of the taskbar button called `id`, if its badge's description says it has one.
/// Only Discord's is trusted: Explorer keeps the description of a badge that's been taken away,
/// but Discord then changes it to "No Notifications". Its count can't be used, as it says
/// "0 notifications" for one.
fn unread_app(id: &str, description: &str) -> Option<String> {
    let app = id.strip_prefix("Appid: ")?.to_lowercase();
    let description = description.to_lowercase();
    let unread = description == "unread messages"
        || description
            .strip_suffix(" notifications")
            .is_some_and(|count| count.parse::<u32>().is_ok());
    (app.starts_with("com.squirrel.discord") && unread).then_some(app)
}

fn update_dots() {
    let unread = UNREAD.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let dots = unread.into_iter().filter_map(|app| {
        Some(Rc::new(Badge {
            window: running::Window {
                hwnd: HWND::default(),
                aumid: Some(app),
                exe: None,
                exe_name: None,
            },
            picture: dot()?,
        }))
    });
    DOTS.set(if ON.get() { dots.collect() } else { Vec::new() });
    notify();
}

/// A plain red badge.
fn dot() -> Option<Pixmap> {
    let mut picture = Pixmap::new(64, 64)?;
    render::circle(
        &mut picture,
        32.0,
        32.0,
        24.0,
        Color::from_rgba8(255, 59, 48, 255),
    );
    Some(picture)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_discords_unread_descriptions_count() {
        let discord = "Appid: com.squirrel.Discord.Discord";
        let found = Some("com.squirrel.discord.discord".to_owned());
        assert_eq!(unread_app(discord, "0 notifications"), found);
        assert_eq!(unread_app(discord, "Unread messages"), found);
        assert_eq!(unread_app(discord, "No Notifications"), None);
        assert_eq!(unread_app(discord, ""), None);
        assert_eq!(unread_app("Appid: Brave", "3 notifications"), None);
        assert_eq!(unread_app("StartButton", "3 notifications"), None);
    }
}
