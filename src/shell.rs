//! Everything that touches the Windows shell: hiding the real taskbar while the dock runs,
//! reading the user's taskbar auto-hide setting, and the screen work area.

use std::cell::Cell;

use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
    MonitorFromPoint, MonitorFromWindow,
};
use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Shutdown::{
    EWX_LOGOFF, ExitWindowsEx, LockWorkStation, SHTDN_REASON_FLAG_PLANNED,
};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_LWIN,
};
use windows::Win32::UI::Shell::{
    ABE_BOTTOM, ABM_GETSTATE, ABM_GETTASKBARPOS, ABM_NEW, ABM_REMOVE, ABM_SETSTATE, ABS_AUTOHIDE,
    APPBARDATA, SHAppBarMessage,
};
use windows::Win32::UI::Shell::{SHEmptyRecycleBinW, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_OBJECT_SHOW, EnumWindows, FindWindowExW, GetWindowRect, GetWindowThreadProcessId,
    HWND_BROADCAST, IsWindowVisible, IsZoomed, OBJID_WINDOW, PostMessageW, SPI_SETWORKAREA,
    SW_HIDE, SW_SHOWNA, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOZORDER,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetWindowPos, ShowWindow, SystemParametersInfoW,
    WINEVENT_OUTOFCONTEXT, WM_SETTINGCHANGE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    IDYES, MB_DEFBUTTON2, MB_ICONQUESTION, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO, MessageBoxW,
    SW_SHOWNORMAL,
};
use windows::core::{BOOL, HSTRING, PCWSTR, w};

thread_local! {
    static TRAY: Cell<Option<HWND>> = const { Cell::new(None) };
    static HOOK: Cell<Option<HWINEVENTHOOK>> = const { Cell::new(None) };
}

fn find_tray() -> Option<HWND> {
    explorer_tray()
}

/// Explorer's taskbar window. The dock has a window of the same class (to receive tray
/// icons), so this skips windows belonging to the dock itself.
pub fn explorer_tray() -> Option<HWND> {
    let own = unsafe { GetCurrentProcessId() };
    let mut after = None;
    loop {
        let found = unsafe { FindWindowExW(None, after, w!("Shell_TrayWnd"), None) }.ok()?;
        let mut process = 0;
        unsafe { GetWindowThreadProcessId(found, Some(&mut process)) };
        if process != own {
            return Some(found);
        }
        after = Some(found);
    }
}

/// Hides the primary taskbar and keeps it hidden: Explorer shows it again on its own now and
/// then, so this listens for Explorer showing a window and hides the taskbar straight away.
/// The listener is an event callback, not a poll, so it costs nothing while nothing happens.
pub fn hide_taskbar() {
    restore_taskbar();
    let Some(tray) = find_tray() else { return };
    TRAY.set(Some(tray));
    unsafe {
        let mut explorer = 0;
        GetWindowThreadProcessId(tray, Some(&mut explorer));
        let hook = SetWinEventHook(
            EVENT_OBJECT_SHOW,
            EVENT_OBJECT_SHOW,
            None,
            Some(on_show),
            explorer,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        if !hook.is_invalid() {
            HOOK.set(Some(hook));
        }
        let _ = ShowWindow(tray, SW_HIDE);
    }
}

unsafe extern "system" fn on_show(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    if object == OBJID_WINDOW.0 && TRAY.get() == Some(hwnd) {
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

/// Stops keeping the taskbar hidden and shows it again.
pub fn restore_taskbar() {
    if let Some(hook) = HOOK.take() {
        unsafe {
            let _ = UnhookWinEvent(hook);
        }
    }
    let tray = TRAY.take().or_else(find_tray);
    if let Some(tray) = tray {
        unsafe {
            if !IsWindowVisible(tray).as_bool() {
                let _ = ShowWindow(tray, SW_SHOWNA);
            }
        }
    }
}

/// Used from the panic hook, which may run on any thread: shows the taskbar without
/// touching the thread-local hook state.
pub fn show_taskbar_now() {
    if let Some(tray) = find_tray() {
        unsafe {
            let _ = ShowWindow(tray, SW_SHOWNA);
        }
    }
}

fn appbar_data(hwnd: HWND, callback: u32) -> APPBARDATA {
    APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        hWnd: hwnd,
        uCallbackMessage: callback,
        ..Default::default()
    }
}

/// Registers the dock as an app bar without reserving any space, so the shell tells it when
/// the taskbar settings change and when a full-screen app comes and goes.
pub fn register_appbar(hwnd: HWND, callback: u32) {
    let mut data = appbar_data(hwnd, callback);
    unsafe { SHAppBarMessage(ABM_NEW, &mut data) };
}

pub fn unregister_appbar(hwnd: HWND) {
    let mut data = appbar_data(hwnd, 0);
    unsafe { SHAppBarMessage(ABM_REMOVE, &mut data) };
}

/// Makes Limani start when the user logs in, or stops it doing so, through the same per-user
/// list Task Manager's Startup apps shows.
pub fn set_start_at_login(on: bool) {
    use windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegDeleteValueW, RegOpenKeyExW,
        RegSetValueExW,
    };
    let mut key = Default::default();
    let opened = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Run"),
            None,
            KEY_SET_VALUE,
            &mut key,
        )
    };
    if opened.is_err() {
        return;
    }
    unsafe {
        if on {
            if let Ok(exe) = std::env::current_exe() {
                let command = format!("\"{}\"", exe.display());
                let wide: Vec<u16> = command.encode_utf16().chain([0]).collect();
                let bytes = std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), wide.len() * 2);
                let _ = RegSetValueExW(key, w!("Limani"), None, REG_SZ, Some(bytes));
            }
        } else {
            let _ = RegDeleteValueW(key, w!("Limani"));
        }
        let _ = RegCloseKey(key);
    }
}

/// Whether the user has "Automatically hide the taskbar" turned on.
pub fn taskbar_autohides() -> bool {
    let mut data = appbar_data(HWND::default(), 0);
    let state = unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data) };
    state as u32 & ABS_AUTOHIDE != 0
}

/// Turns the user's "Automatically hide the taskbar" setting on or off. The shell then
/// announces the change, and the dock follows it as it would a change made in Settings.
pub fn set_taskbar_autohide(on: bool) {
    let mut data = appbar_data(HWND::default(), 0);
    let state = unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data) } as u32;
    let state = if on {
        state | ABS_AUTOHIDE
    } else {
        state & !ABS_AUTOHIDE
    };
    data.lParam = LPARAM(state as isize);
    unsafe { SHAppBarMessage(ABM_SETSTATE, &mut data) };
}

/// Top of the taskbar when it sits at the bottom of the screen and doesn't auto-hide: the
/// bottom of the work area the shell itself would leave free.
pub fn taskbar_top() -> Option<i32> {
    if taskbar_autohides() {
        return None;
    }
    let mut data = appbar_data(HWND::default(), 0);
    unsafe { SHAppBarMessage(ABM_GETTASKBARPOS, &mut data) };
    (data.uEdge == ABE_BOTTOM).then_some(data.rc.top)
}

pub struct Screen {
    pub monitor: RECT,
    pub work: RECT,
}

pub fn primary_screen() -> Screen {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        let _ = GetMonitorInfoW(monitor, &mut info);
    }
    Screen {
        monitor: info.rcMonitor,
        work: info.rcWork,
    }
}

/// Sets the area maximized windows fill, then tells every window without waiting for answers:
/// a synchronous broadcast blocks for as long as any window in the system is hung.
pub fn set_work_area(work: RECT) {
    let before = primary_screen().work;
    let mut work = work;
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_SETWORKAREA,
            0,
            Some((&raw mut work).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
        let _ = PostMessageW(
            Some(HWND_BROADCAST),
            WM_SETTINGCHANGE,
            WPARAM(SPI_SETWORKAREA.0 as usize),
            LPARAM(0),
        );
    }
    refit_maximized(&before, &work);
}

/// Windows doesn't move maximized windows when the work area changes (Explorer does that for
/// its own taskbar), so stretch or shrink the ones on the primary screen to the new top and
/// bottom.
fn refit_maximized(old: &RECT, new: &RECT) {
    if old.top == new.top && old.bottom == new.bottom {
        return;
    }
    let mut change = (*old, *new);
    unsafe {
        let _ = EnumWindows(Some(refit_one), LPARAM((&raw mut change) as isize));
    }
}

unsafe extern "system" fn refit_one(hwnd: HWND, change: LPARAM) -> BOOL {
    let (old, new) = unsafe { *(change.0 as *const (RECT, RECT)) };
    unsafe {
        let primary = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        if !IsWindowVisible(hwnd).as_bool()
            || !IsZoomed(hwnd).as_bool()
            || MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL) != primary
        {
            return true.into();
        }
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return true.into();
        }
        // A maximized window hangs a few pixels of invisible frame past the work area.
        let overhang_bottom = rect.bottom - old.bottom;
        let overhang_top = old.top - rect.top;
        if !(0..=32).contains(&overhang_bottom) || !(0..=32).contains(&overhang_top) {
            return true.into();
        }
        let top = new.top - overhang_top;
        let _ = SetWindowPos(
            hwnd,
            None,
            rect.left,
            top,
            rect.right - rect.left,
            new.bottom + overhang_bottom - top,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
        );
    }
    true.into()
}

/// Presses Windows+`key`, as if typed: Windows+A opens Quick Settings, Windows+N the
/// notifications and calendar.
pub fn press_win_key(key: u8) {
    let input = |vk: VIRTUAL_KEY, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    Default::default()
                },
                ..Default::default()
            },
        },
    };
    let key = VIRTUAL_KEY(key as u16);
    let inputs = [
        input(VK_LWIN, false),
        input(key, false),
        input(key, true),
        input(VK_LWIN, true),
    ];
    unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
}

/// Opens a file, program or link the way double-clicking it would.
pub fn open(target: PCWSTR) {
    unsafe { ShellExecuteW(None, w!("open"), target, None, None, SW_SHOWNORMAL) };
}

/// Opens a File Explorer window with `file` selected.
pub fn show_in_explorer(file: &str) {
    let arguments = HSTRING::from(format!("/select,\"{file}\""));
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            w!("explorer.exe"),
            &arguments,
            None,
            SW_SHOWNORMAL,
        )
    };
}

/// Empties the Recycle Bin, with Windows' own confirmation, progress and sound.
pub fn empty_recycle_bin(owner: HWND) {
    unsafe {
        let _ = SHEmptyRecycleBinW(Some(owner), PCWSTR::null(), 0);
    }
}

/// Runs a program without a window, such as shutdown.exe.
pub fn run_hidden(program: PCWSTR, arguments: PCWSTR) {
    unsafe { ShellExecuteW(None, w!("open"), program, arguments, None, SW_HIDE) };
}

/// Asks a yes-or-no question, defaulting to no.
pub fn confirm(owner: HWND, question: PCWSTR) -> bool {
    unsafe {
        MessageBoxW(
            Some(owner),
            question,
            w!("Limani"),
            MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2 | MB_TOPMOST | MB_SETFOREGROUND,
        ) == IDYES
    }
}

pub fn sleep() {
    unsafe { SetSuspendState(0, 0, 0) };
}

pub fn lock() {
    unsafe {
        let _ = LockWorkStation();
    }
}

pub fn log_out() {
    unsafe {
        let _ = ExitWindowsEx(EWX_LOGOFF, SHTDN_REASON_FLAG_PLANNED);
    }
}
