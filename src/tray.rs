//! The apps' tray icons, for the menu bar. Apps hand their icons to the window of class
//! `Shell_TrayWnd` that Windows finds first. The dock puts up one of its own in front of
//! Explorer's, keeps a copy of each icon, and passes every message on to Explorer unchanged,
//! so Explorer and the apps carry on as if the dock weren't there.

use std::cell::RefCell;

use tiny_skia::{IntSize, Pixmap};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
    DeleteDC, DeleteObject, HGDIOBJ, SelectObject,
};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, DI_NORMAL, DefWindowProcW, DestroyWindow, DrawIconEx, EnumWindows,
    FindWindowW, GWL_STYLE, GetPropW, GetWindowLongW, GetWindowThreadProcessId, HICON, HWND_BOTTOM,
    HWND_BROADCAST, IsWindow, PostMessageW, RegisterWindowMessageW, SMTO_ABORTIFHUNG,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SendMessageTimeoutW,
    SendNotifyMessageW, SetPropW, SetWindowLongW, SetWindowPos, WINDOWPOS, WM_ACTIVATEAPP,
    WM_COMMAND, WM_CONTEXTMENU, WM_COPYDATA, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_RBUTTONDBLCLK, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_TIMER, WM_USER, WM_WINDOWPOSCHANGED,
    WS_VISIBLE,
};
use windows::core::{BOOL, GUID, w};

use crate::shell;

/// `COPYDATASTRUCT::dwData` of a tray icon message.
const TRAY_DATA: usize = 1;
/// Marks a tray icon message.
const SIGNATURE: u32 = 0x3475_3423;
const NIM_ADD: u32 = 0;
const NIM_MODIFY: u32 = 1;
const NIM_DELETE: u32 = 2;
const NIM_SETVERSION: u32 = 4;
const NIF_MESSAGE: u32 = 0x01;
const NIF_ICON: u32 = 0x02;
const NIF_TIP: u32 = 0x04;
const NIF_STATE: u32 = 0x08;
const NIF_GUID: u32 = 0x20;
const NIS_HIDDEN: u32 = 0x01;
/// Version 4 icons expect a select message after a click, and the click's place.
const NIN_SELECT: u32 = WM_USER;

pub struct Icon {
    owner: HWND,
    id: u32,
    guid: Option<GUID>,
    callback: u32,
    version: u32,
    pub picture: Option<Pixmap>,
    pub tip: String,
    hidden: bool,
}

impl Icon {
    pub fn visible(&self) -> bool {
        !self.hidden && self.picture.is_some()
    }
}

#[derive(Clone, Copy)]
pub enum Button {
    Left,
    Right,
}

/// What happened to a mouse button over a tray icon.
#[derive(Clone, Copy)]
pub enum Press {
    Down,
    Double,
    Up,
}

/// How often the dock checks that apps still find its tray window first. It also checks
/// whenever Explorer shows a window (see `check_front`), the moment it might come forward.
const FRONT_CHECK_MS: u32 = 1000;
const FRONT_CHECK_TIMER: usize = 1;
/// After the dock had to take the front back, apps are asked for their icons again once it
/// has kept it this long, in case some went to Explorer meanwhile.
const RESEND_AFTER: std::time::Duration = std::time::Duration::from_secs(3);

struct Tray {
    hwnd: HWND,
    /// Where changes are announced, with `message`.
    notify: (HWND, u32),
    size: u32,
    icons: Vec<Icon>,
    /// When to ask apps for their icons again, if the dock keeps the front till then.
    resend_at: Option<std::time::Instant>,
}

thread_local! {
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
    /// Set while the dock itself is announcing a new taskbar, so its own handler for that
    /// announcement can leave Explorer's taskbar alone.
    static ANNOUNCING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether the "TaskbarCreated" message being handled is the dock's own.
pub fn announcing() -> bool {
    ANNOUNCING.get()
}

/// Asks every app, Explorer included, to add its tray icons again, which they now send to
/// the dock first. Explorer answers by bringing its taskbar to the front for a moment.
fn ask_everyone_for_icons() {
    ANNOUNCING.set(true);
    unsafe {
        let _ = SendNotifyMessageW(HWND_BROADCAST, taskbar_created(), WPARAM(0), LPARAM(0));
    }
    ANNOUNCING.set(false);
}

/// Asks apps other than Explorer to add their tray icons again. Explorer isn't told, so it
/// leaves its taskbar where it is and the answers all reach the dock.
fn ask_apps_for_icons() {
    let explorer = shell::explorer_tray().map(|tray| {
        let mut process = 0;
        unsafe { GetWindowThreadProcessId(tray, Some(&mut process)) };
        process
    });
    let mut windows: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(collect_window), LPARAM((&raw mut windows) as isize));
    }
    let own = unsafe { GetCurrentProcessId() };
    let message = taskbar_created();
    for window in windows {
        let mut process = 0;
        unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
        if process == own || Some(process) == explorer {
            continue;
        }
        unsafe {
            let _ = SendNotifyMessageW(window, message, WPARAM(0), LPARAM(0));
        }
    }
}

unsafe extern "system" fn collect_window(hwnd: HWND, list: LPARAM) -> BOOL {
    let list = unsafe { &mut *(list.0 as *mut Vec<HWND>) };
    list.push(hwnd);
    true.into()
}

fn taskbar_created() -> u32 {
    unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) }
}

/// Starts receiving tray icons in `hwnd`, a window of class `Shell_TrayWnd`, drawing them
/// `size` pixels square. Posts `message` to `notify` whenever the icons change.
pub fn start(hwnd: HWND, notify: HWND, message: u32, size: u32) {
    TRAY.set(Some(Tray {
        hwnd,
        notify: (notify, message),
        size,
        icons: Vec::new(),
        resend_at: None,
    }));
    take_front();
    crate::win::start_timer(hwnd, FRONT_CHECK_TIMER, FRONT_CHECK_MS);
    ask_everyone_for_icons();
    // Explorer takes the front for a moment when told; catch any icons that went to it.
    schedule_resend();
}

/// Draws the icons `size` pixels square from here on, asking the apps for them again.
pub fn set_size(size: u32) {
    let changed = TRAY.with_borrow_mut(|tray| {
        tray.as_mut()
            .is_some_and(|t| std::mem::replace(&mut t.size, size) != size)
    });
    if changed {
        ask_everyone_for_icons();
        schedule_resend();
    }
}

/// Stops receiving tray icons: from here on, apps and Windows find Explorer's taskbar.
pub fn stop() {
    if let Some(tray) = TRAY.take() {
        unsafe {
            let _ = DestroyWindow(tray.hwnd);
        }
    }
}

/// Makes sure apps find the dock's tray window before Explorer's. Returns true if it had
/// fallen behind; icon changes in the meantime went to Explorer only.
pub fn take_front() -> bool {
    let Some(hwnd) = TRAY.with_borrow(|tray| tray.as_ref().map(|t| t.hwnd)) else {
        return false;
    };
    let first = unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.ok();
    if first == Some(hwnd) {
        return false;
    }
    unsafe {
        // Explorer's taskbar is hidden while the dock runs, so sending it to the back
        // changes nothing on screen.
        if let Some(explorer) = shell::explorer_tray() {
            let _ = SetWindowPos(
                explorer,
                Some(HWND_BOTTOM),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        crate::win::raise(hwnd, SWP_NOACTIVATE);
    }
    true
}

/// Called every few milliseconds: takes the front back if Explorer got it, and then, at most
/// every few seconds, asks apps for their icons again in case changes went to Explorer.
pub fn check_front() {
    keep_front();
}

fn keep_front() {
    share_taskband();
    if take_front() {
        schedule_resend();
        return;
    }
    let due = TRAY.with(|cell| {
        let Ok(mut tray) = cell.try_borrow_mut() else {
            return false;
        };
        let Some(tray) = tray.as_mut() else {
            return false;
        };
        let due = tray
            .resend_at
            .is_some_and(|at| std::time::Instant::now() >= at);
        if due {
            tray.resend_at = None;
        }
        due
    });
    if due {
        ask_apps_for_icons();
    }
}

/// Points the dock's tray window at Explorer's task buttons, as Explorer's own taskbar window
/// does. Apps find the dock's window first when they ask Windows for the taskbar, and the
/// taskbar button API (progress bars, overlay icons, thumbnail buttons) reads this property
/// from it: without it, WPF windows with taskbar info fail to open ("not implemented").
/// With badges on, it's pointed at the dock's own window for them instead (see `badges`).
/// Checked with the front, as Explorer makes a new one when it restarts.
fn share_taskband() {
    if let Some(hwnd) = TRAY.with(|cell| cell.try_borrow().ok()?.as_ref().map(|t| t.hwnd)) {
        share_taskband_on(hwnd);
    }
}

/// The same for `hwnd`, which is to be the dock's tray window. Apps find it as soon as it's
/// made and ask only once, so this can't wait for `start`.
pub fn share_taskband_on(hwnd: HWND) {
    unsafe {
        let taskband = match crate::badges::window() {
            Some(window) => HANDLE(window.0),
            None => match shell::explorer_tray() {
                Some(explorer) => GetPropW(explorer, w!("TaskbandHWND")),
                None => return,
            },
        };
        if GetPropW(hwnd, w!("TaskbandHWND")) != taskband {
            let _ = SetPropW(hwnd, w!("TaskbandHWND"), Some(taskband));
        }
    }
}

/// Asks apps for their icons again once the dock has kept the front for a while.
fn schedule_resend() {
    TRAY.with(|cell| {
        if let Ok(mut tray) = cell.try_borrow_mut()
            && let Some(tray) = tray.as_mut()
        {
            tray.resend_at = Some(std::time::Instant::now() + RESEND_AFTER);
        }
    });
}

/// Runs `f` over the icons, in the order apps added them.
pub fn with_icons<R>(f: impl FnOnce(&[Icon]) -> R) -> Option<R> {
    TRAY.with(|cell| {
        let tray = cell.try_borrow().ok()?;
        tray.as_ref().map(|tray| f(&tray.icons))
    })
}

/// Drops icons whose app has gone without removing them.
pub fn prune() {
    let changed = TRAY.with(|cell| {
        let Ok(mut tray) = cell.try_borrow_mut() else {
            return false;
        };
        let Some(tray) = tray.as_mut() else {
            return false;
        };
        let before = tray.icons.len();
        tray.icons
            .retain(|icon| unsafe { IsWindow(Some(icon.owner)) }.as_bool());
        tray.icons.len() != before
    });
    if changed {
        announce();
    }
}

/// Passes a mouse button press on icon `index` to its app, as the taskbar would. `x` and `y`
/// are where on screen the app should open anything it shows, such as its menu.
pub fn press(index: usize, button: Button, press: Press, x: i32, y: i32) {
    let Some((owner, id, callback, version)) = with_icons(|icons| {
        icons
            .iter()
            .filter(|icon| icon.visible())
            .nth(index)
            .map(|icon| (icon.owner, icon.id, icon.callback, icon.version))
    })
    .flatten() else {
        return;
    };
    if callback == 0 {
        return;
    }
    let events: &[u32] = match (button, press) {
        (Button::Left, Press::Down) => &[WM_LBUTTONDOWN],
        (Button::Left, Press::Double) => &[WM_LBUTTONDBLCLK],
        (Button::Left, Press::Up) if version >= 3 => &[WM_LBUTTONUP, NIN_SELECT],
        (Button::Left, Press::Up) => &[WM_LBUTTONUP],
        (Button::Right, Press::Down) => &[WM_RBUTTONDOWN],
        (Button::Right, Press::Double) => &[WM_RBUTTONDBLCLK],
        (Button::Right, Press::Up) if version >= 3 => &[WM_RBUTTONUP, WM_CONTEXTMENU],
        (Button::Right, Press::Up) => &[WM_RBUTTONUP],
    };
    // Let the app bring its own window or menu to the front.
    if matches!(press, Press::Down | Press::Double) {
        unsafe {
            let mut process = 0;
            GetWindowThreadProcessId(owner, Some(&mut process));
            let _ = AllowSetForegroundWindow(process);
        }
    }
    for &event in events {
        let (wparam, lparam) = if version >= 4 {
            (
                (x as u16 as usize) | ((y as u16 as usize) << 16),
                (event as usize & 0xFFFF) | ((id as usize & 0xFFFF) << 16),
            )
        } else {
            (id as usize, event as usize)
        };
        unsafe {
            let _ = SendNotifyMessageW(owner, callback, WPARAM(wparam), LPARAM(lparam as isize));
        }
    }
}

fn announce() {
    let notify = TRAY.with(|cell| cell.try_borrow().ok()?.as_ref().map(|t| t.notify));
    if let Some((hwnd, message)) = notify {
        unsafe {
            let _ = PostMessageW(Some(hwnd), message, WPARAM(0), LPARAM(0));
        }
    }
}

/// The window procedure of the dock's `Shell_TrayWnd`.
pub unsafe extern "system" fn tray_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_TIMER && wparam.0 == FRONT_CHECK_TIMER {
        keep_front();
        return LRESULT(0);
    }
    // Kept hidden: only apps looking for the taskbar should ever find it.
    if message == WM_WINDOWPOSCHANGED {
        let position = unsafe { &*(lparam.0 as *const WINDOWPOS) };
        if position.flags.contains(SWP_SHOWWINDOW) {
            unsafe {
                let style = GetWindowLongW(hwnd, GWL_STYLE);
                SetWindowLongW(hwnd, GWL_STYLE, style & !(WS_VISIBLE.0 as i32));
            }
        }
    }
    if message == WM_COPYDATA {
        let data = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
        if data.dwData == TRAY_DATA && !data.lpData.is_null() {
            let bytes = unsafe {
                std::slice::from_raw_parts(data.lpData as *const u8, data.cbData as usize)
            };
            if update(bytes) {
                announce();
            }
        }
        // Explorer still answers, so every app gets the reply it would have had anyway.
        return forward(message, wparam, lparam).unwrap_or(LRESULT(1));
    }
    // Other messages apps send the taskbar go on to Explorer too.
    if message >= WM_USER || message == WM_COMMAND || message == WM_ACTIVATEAPP {
        if let Some(result) = forward(message, wparam, lparam) {
            return result;
        }
    }
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

/// A taskbar message Explorer expects posted rather than sent.
const FORWARD_POSTED: u32 = WM_USER + 372;

fn forward(message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    let explorer = shell::explorer_tray()?;
    if message == FORWARD_POSTED {
        unsafe {
            let _ = PostMessageW(Some(explorer), message, wparam, lparam);
        }
        return Some(LRESULT(0));
    }
    let mut result = 0usize;
    let sent = unsafe {
        SendMessageTimeoutW(
            explorer,
            message,
            wparam,
            lparam,
            SMTO_ABORTIFHUNG,
            2000,
            Some(&mut result),
        )
    };
    (sent.0 != 0).then_some(LRESULT(result as isize))
}

fn u32_at(bytes: &[u8], offset: usize) -> Option<u32> {
    let b = bytes.get(offset..offset + 4)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// A handle passed between processes as 32 bits, widened as Windows does.
fn handle_at(bytes: &[u8], offset: usize) -> Option<isize> {
    Some(u32_at(bytes, offset)? as i32 as isize)
}

fn text_at(bytes: &[u8], offset: usize, chars: usize) -> Option<String> {
    let raw = bytes.get(offset..offset + chars * 2)?;
    let wide: Vec<u16> = raw
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|&c| c != 0)
        .collect();
    Some(String::from_utf16_lossy(&wide))
}

/// Applies one tray icon message: the 8-byte header, then the icon's data laid out with
/// 32-bit handles. Returns whether anything shown changed.
fn update(bytes: &[u8]) -> bool {
    if u32_at(bytes, 0) != Some(SIGNATURE) {
        return false;
    }
    let Some(command) = u32_at(bytes, 4) else {
        return false;
    };
    let nid = &bytes[8..];
    let (Some(owner), Some(id), Some(flags)) = (handle_at(nid, 4), u32_at(nid, 8), u32_at(nid, 12))
    else {
        return false;
    };
    let owner = HWND(owner as *mut _);
    let guid = (flags & NIF_GUID != 0)
        .then(|| nid.get(936..952))
        .flatten()
        .map(|g| GUID::from_u128(u128::from_be_bytes(guid_bytes(g))));

    TRAY.with(|cell| {
        let Ok(mut tray) = cell.try_borrow_mut() else {
            return false;
        };
        let Some(tray) = tray.as_mut() else {
            return false;
        };
        let size = tray.size;
        let position = tray.icons.iter().position(|icon| match (guid, icon.guid) {
            (Some(a), Some(b)) => a == b,
            _ => icon.owner == owner && icon.id == id,
        });
        match command {
            NIM_DELETE => match position {
                Some(i) => {
                    tray.icons.remove(i);
                    true
                }
                None => false,
            },
            NIM_SETVERSION => {
                if let (Some(i), Some(version)) = (position, u32_at(nid, 800)) {
                    tray.icons[i].version = version;
                }
                false
            }
            NIM_ADD | NIM_MODIFY => {
                let index = match position {
                    Some(i) => i,
                    None if command == NIM_ADD => {
                        tray.icons.push(Icon {
                            owner,
                            id,
                            guid,
                            callback: 0,
                            version: 0,
                            picture: None,
                            tip: String::new(),
                            hidden: false,
                        });
                        tray.icons.len() - 1
                    }
                    None => return false,
                };
                let icon = &mut tray.icons[index];
                icon.owner = owner;
                if flags & NIF_MESSAGE != 0 {
                    icon.callback = u32_at(nid, 16).unwrap_or(0);
                }
                if flags & NIF_ICON != 0 {
                    if let Some(handle) = handle_at(nid, 20) {
                        icon.picture = render(HICON(handle as *mut _), size);
                    }
                }
                if flags & NIF_TIP != 0 {
                    icon.tip = text_at(nid, 24, 128).unwrap_or_default();
                }
                if flags & NIF_STATE != 0 {
                    if let (Some(state), Some(mask)) = (u32_at(nid, 280), u32_at(nid, 284)) {
                        if mask & NIS_HIDDEN != 0 {
                            icon.hidden = state & NIS_HIDDEN != 0;
                        }
                    }
                }
                true
            }
            _ => false,
        }
    })
}

/// A GUID as stored in memory (first three fields little-endian), in big-endian byte order.
fn guid_bytes(g: &[u8]) -> [u8; 16] {
    [
        g[3], g[2], g[1], g[0], g[5], g[4], g[7], g[6], g[8], g[9], g[10], g[11], g[12], g[13],
        g[14], g[15],
    ]
}

/// Draws an icon into a picture with proper transparency, whether or not the icon has an
/// alpha channel: drawn once on black and once on white, the difference is its opacity.
pub fn render(icon: HICON, size: u32) -> Option<Pixmap> {
    if icon.is_invalid() || size == 0 {
        return None;
    }
    let on_black = draw_on(icon, size, 0x00)?;
    let on_white = draw_on(icon, size, 0xFF)?;
    let mut rgba = Vec::with_capacity(on_black.len());
    for (b, w) in on_black.chunks_exact(4).zip(on_white.chunks_exact(4)) {
        // Over black, each channel is already the colour times its opacity.
        let alpha = 255 - (w[1] as i32 - b[1] as i32).clamp(0, 255);
        let alpha = alpha as u8;
        let channel = |c: u8| c.min(alpha);
        rgba.extend_from_slice(&[channel(b[2]), channel(b[1]), channel(b[0]), alpha]);
    }
    Pixmap::from_vec(rgba, IntSize::from_wh(size, size)?)
}

/// The icon drawn over a background of grey level `background`, as BGRA bytes.
fn draw_on(icon: HICON, size: u32, background: u8) -> Option<Vec<u8>> {
    unsafe {
        let memory = CreateCompatibleDC(None);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size as i32,
                biHeight: -(size as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let Ok(bitmap) = CreateDIBSection(Some(memory), &info, DIB_RGB_COLORS, &mut bits, None, 0)
        else {
            let _ = DeleteDC(memory);
            return None;
        };
        let old = SelectObject(memory, HGDIOBJ(bitmap.0));
        let len = (size * size * 4) as usize;
        std::ptr::write_bytes(bits.cast::<u8>(), background, len);
        let drawn = DrawIconEx(
            memory,
            0,
            0,
            icon,
            size as i32,
            size as i32,
            0,
            None,
            DI_NORMAL,
        );
        let pixels = drawn
            .is_ok()
            .then(|| std::slice::from_raw_parts(bits.cast::<u8>(), len).to_vec());
        SelectObject(memory, old);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        let _ = DeleteDC(memory);
        pixels
    }
}
