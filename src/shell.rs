//! Everything that touches the Windows shell: hiding the real taskbar while the dock runs,
//! reading the user's taskbar auto-hide setting, and the screen work area.

use std::cell::Cell;

use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONULL,
    MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint, MonitorFromWindow,
};
use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_DWORD, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_DWORD,
    RegCloseKey, RegDeleteValueW, RegGetValueW, RegOpenKeyExW, RegSetKeyValueW, RegSetValueExW,
};
use windows::Win32::System::Shutdown::{
    EWX_LOGOFF, ExitWindowsEx, LockWorkStation, SHTDN_REASON_FLAG_PLANNED,
};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY,
    VK_CONTROL, VK_ESCAPE, VK_LWIN,
};
use windows::Win32::UI::Shell::{
    ABE_BOTTOM, ABM_GETSTATE, ABM_GETTASKBARPOS, ABM_NEW, ABM_REMOVE, ABM_SETSTATE, ABS_AUTOHIDE,
    APPBARDATA, SHAppBarMessage,
};
use windows::Win32::UI::Shell::{SHEmptyRecycleBinW, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_OBJECT_SHOW, EnumWindows, FindWindowExW, GetWindowRect, GetWindowThreadProcessId,
    HWND_BROADCAST, HWND_TOPMOST, IsWindowVisible, IsZoomed, OBJID_WINDOW, PostMessageW,
    SMTO_ABORTIFHUNG, SPI_SETWORKAREA, SW_HIDE, SW_SHOWNA, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SendMessageTimeoutW,
    SetWindowPos, ShowWindow, SystemParametersInfoW, WINEVENT_OUTOFCONTEXT, WM_SETTINGCHANGE,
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
    // Only the listener is dropped: the taskbar isn't shown on the way, which would flash it.
    if let Some(hook) = HOOK.take() {
        unsafe {
            let _ = UnhookWinEvent(hook);
        }
    }
    TRAY.set(None);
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
    if object != OBJID_WINDOW.0 {
        return;
    }
    if TRAY.get() == Some(hwnd) {
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
    // Explorer showing a window is when its tray window may have come in front of the
    // dock's: check now rather than wait for the next timed check.
    crate::tray::check_front();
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

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Where Task Manager's Startup apps keeps whether each entry is switched on or off.
const APPROVED_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

/// Makes Limani start when the user logs in, or stops it doing so, through the same per-user
/// list Task Manager's Startup apps shows. Choosing it also undoes a switch-off made there.
pub fn set_start_at_login(on: bool) {
    keep_start_at_login(on);
    if on {
        allow_start_at_login(HKEY_CURRENT_USER, APPROVED_KEY);
    }
}

/// Points the login entry at this copy of Limani, in case it moved, as it is or isn't there
/// already. Task Manager's switch is left as the user put it.
pub fn keep_start_at_login(on: bool) {
    write_login_entry(HKEY_CURRENT_USER, RUN_KEY, on);
}

/// Whether the user switched Limani off in Task Manager's Startup apps.
pub fn start_at_login_switched_off() -> bool {
    switched_off(HKEY_CURRENT_USER, APPROVED_KEY)
}

fn write_login_entry(root: HKEY, subkey: &str, on: bool) {
    let mut key = Default::default();
    let opened =
        unsafe { RegOpenKeyExW(root, &HSTRING::from(subkey), None, KEY_SET_VALUE, &mut key) };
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

/// Task Manager writes a value for each startup entry: its first byte is even where the entry
/// is on and odd where the user switched it off.
fn switched_off(root: HKEY, subkey: &str) -> bool {
    let mut value = [0u8; 12];
    let mut size = value.len() as u32;
    let read = unsafe {
        RegGetValueW(
            root,
            &HSTRING::from(subkey),
            w!("Limani"),
            RRF_RT_REG_BINARY,
            None,
            Some(value.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    read.is_ok() && size > 0 && value[0] & 1 == 1
}

/// Takes away Task Manager's switch-off, which leaves the entry on, as it is without one.
fn allow_start_at_login(root: HKEY, subkey: &str) {
    let mut key = Default::default();
    let opened =
        unsafe { RegOpenKeyExW(root, &HSTRING::from(subkey), None, KEY_SET_VALUE, &mut key) };
    if opened.is_err() {
        return;
    }
    unsafe {
        let _ = RegDeleteValueW(key, w!("Limani"));
        let _ = RegCloseKey(key);
    }
}

/// Whether the user has "Automatically hide the taskbar" turned on.
pub fn taskbar_autohides() -> bool {
    let mut data = appbar_data(HWND::default(), 0);
    let state = unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data) };
    state as u32 & ABS_AUTOHIDE != 0
}

/// Turns "Automatically hide the taskbar" on or off for the Dock, noting first how the user
/// had it, to be given back when Limani stops.
pub fn set_taskbar_autohide(on: bool) {
    if let Some(file) = autohide_file()
        && !file.exists()
    {
        let own = taskbar_autohides();
        if own != on {
            write_noted(&file, Noted { own, dock: None });
        }
    }
    apply_autohide(on);
}

/// The shell announces the change, and the dock follows it as it would one made in Settings.
fn apply_autohide(on: bool) {
    let mut data = appbar_data(HWND::default(), 0);
    let state = unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data) } as u32;
    let state = if on {
        state | ABS_AUTOHIDE
    } else {
        state & !ABS_AUTOHIDE
    };
    data.lParam = LPARAM(state as isize);
    unsafe { SHAppBarMessage(ABM_SETSTATE, &mut data) };
    // Explorer may show the taskbar as it takes the setting on, and the listener hides it
    // only when the dock gets to its messages, so it is hidden here without waiting for that.
    if on && let Some(tray) = TRAY.get() {
        unsafe {
            let _ = ShowWindow(tray, SW_HIDE);
        }
    }
}

/// What's noted of "Automatically hide the taskbar" once Limani has changed it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Noted {
    /// As the user had it.
    own: bool,
    /// What the Dock had when it gave `own` back, to take again when it next starts.
    dock: Option<bool>,
}

impl Noted {
    fn parse(text: &str) -> Option<Self> {
        let mut words = text.split_whitespace().map(|word| match word {
            "0" => Some(false),
            "1" => Some(true),
            _ => None,
        });
        Some(Self {
            own: words.next()??,
            dock: words.next().flatten(),
        })
    }

    fn to_text(self) -> String {
        let dock = self
            .dock
            .map_or(String::new(), |d| format!(" {}", u8::from(d)));
        format!("{}{dock}", u8::from(self.own))
    }

    /// The note to keep and the setting to make as Limani starts, `now` being the setting.
    fn starting(self, now: bool) -> (Option<Self>, Option<bool>) {
        match self.dock {
            None => (Some(self), None),
            // The user has it that way themselves now: nothing is left to give back.
            Some(dock) if dock == now => (None, None),
            // What it is now is theirs, changed or not since it was given back.
            Some(dock) => {
                let kept = Self {
                    own: now,
                    dock: None,
                };
                (Some(kept), Some(dock))
            }
        }
    }

    /// The note to keep and the setting to make as Limani stops, `now` being the setting.
    fn stopping(self, now: bool) -> (Option<Self>, Option<bool>) {
        // Given back already: what the setting is now is the user's doing.
        if self.dock.is_some() {
            (Some(self), None)
        } else if now == self.own {
            (None, None)
        } else {
            let kept = Self {
                dock: Some(now),
                ..self
            };
            (Some(kept), Some(self.own))
        }
    }
}

fn autohide_file() -> Option<std::path::PathBuf> {
    Some(crate::settings::path()?.with_file_name("taskbar-auto-hide.txt"))
}

fn read_noted(file: &std::path::Path) -> Option<Noted> {
    Noted::parse(&std::fs::read_to_string(file).ok()?)
}

fn write_noted(file: &std::path::Path, noted: Noted) {
    let _ = std::fs::write(file, noted.to_text());
}

/// Puts the user's own auto-hide setting back, as Limani quits, is uninstalled or has
/// crashed. Safe from any thread.
pub fn give_back_autohide() {
    change_noted(Noted::stopping);
}

/// Takes the Dock's auto-hide setting again, as Limani starts.
pub fn resume_autohide() {
    change_noted(Noted::starting);
}

/// Keeps the note and makes the setting that `change` says, of the note and the setting now.
fn change_noted(change: fn(Noted, bool) -> (Option<Noted>, Option<bool>)) {
    // Without Explorer the setting can't be told, and the note waits.
    if explorer_tray().is_none() {
        return;
    }
    let Some(file) = autohide_file() else {
        return;
    };
    let Some(noted) = read_noted(&file) else {
        return;
    };
    let (keep, set) = change(noted, taskbar_autohides());
    match keep {
        Some(keep) => write_noted(&file, keep),
        None => {
            let _ = std::fs::remove_file(&file);
        }
    }
    if let Some(on) = set {
        apply_autohide(on);
    }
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
    screen_at(POINT::default())
}

/// The screen holding `point`, or the primary screen if none does (it was unplugged).
pub fn screen_at(point: POINT) -> Screen {
    screen(unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTOPRIMARY) })
}

/// The screen showing most of window `hwnd`, or the primary screen if none does.
pub fn screen_of(hwnd: HWND) -> Screen {
    screen(unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY) })
}

fn screen(monitor: HMONITOR) -> Screen {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let _ = GetMonitorInfoW(monitor, &mut info);
    }
    Screen {
        monitor: info.rcMonitor,
        work: info.rcWork,
    }
}

/// The display scale of the screen with rectangle `monitor`: 1.0 at 100%.
pub fn scale_at(monitor: &RECT) -> f32 {
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    let (mut x, mut y) = (96, 96);
    unsafe {
        let handle = MonitorFromPoint(centre(monitor), MONITOR_DEFAULTTOPRIMARY);
        let _ = GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut x, &mut y);
    }
    x as f32 / 96.0
}

/// The primary screen's display scale now. The system's own, which Windows keeps from when
/// Limani started, doesn't follow a change in Settings.
pub fn primary_scale() -> f32 {
    scale_at(&primary_screen().monitor)
}

/// Every screen connected.
pub fn screens() -> Vec<Screen> {
    unsafe extern "system" fn add(
        monitor: HMONITOR,
        _dc: HDC,
        _rect: *mut RECT,
        list: LPARAM,
    ) -> BOOL {
        let list = unsafe { &mut *(list.0 as *mut Vec<Screen>) };
        list.push(screen(monitor));
        true.into()
    }
    let mut list: Vec<Screen> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(add), LPARAM((&raw mut list) as isize));
    }
    list
}

/// A point inside `rect`, naming its screen.
pub fn centre(rect: &RECT) -> POINT {
    POINT {
        x: (rect.left + rect.right) / 2,
        y: (rect.top + rect.bottom) / 2,
    }
}

/// Sets the area maximized windows fill, then tells every window without waiting for answers:
/// a synchronous broadcast blocks for as long as any window in the system is hung.
pub fn set_work_area(work: RECT) {
    let before = screen_at(centre(&work)).work;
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
/// its own taskbar), so stretch or shrink the ones on that screen to fit it.
fn refit_maximized(old: &RECT, new: &RECT) {
    if old == new {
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
        let screen = MonitorFromPoint(centre(&new), MONITOR_DEFAULTTOPRIMARY);
        if !IsWindowVisible(hwnd).as_bool()
            || !IsZoomed(hwnd).as_bool()
            || MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL) != screen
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
        let overhang_left = old.left - rect.left;
        let overhang_right = rect.right - old.right;
        let hangs = [overhang_bottom, overhang_top, overhang_left, overhang_right];
        if !hangs.iter().all(|by| (0..=32).contains(by)) {
            return true.into();
        }
        let left = new.left - overhang_left;
        let top = new.top - overhang_top;
        let _ = SetWindowPos(
            hwnd,
            None,
            left,
            top,
            new.right + overhang_right - left,
            new.bottom + overhang_bottom - top,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
        );
    }
    true.into()
}

const ADVANCED_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced");

/// Where the user's own "Show my taskbar on all displays" is kept while Limani has it off,
/// so it's put back even after a crash.
fn other_taskbars_file() -> Option<std::path::PathBuf> {
    Some(crate::settings::path()?.with_file_name("taskbar-on-all-displays.txt"))
}

fn read_other_taskbars() -> Option<u32> {
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            ADVANCED_KEY,
            w!("MMTaskbarEnabled"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
        .ok()
        .ok()?;
    }
    Some(value)
}

fn write_other_taskbars(value: u32) {
    unsafe {
        let _ = RegSetKeyValueW(
            HKEY_CURRENT_USER,
            ADVANCED_KEY,
            w!("MMTaskbarEnabled"),
            REG_DWORD.0,
            Some((&raw const value).cast()),
            size_of::<u32>() as u32,
        );
        // Explorer takes the change from its taskbar's settings message.
        if let Some(tray) = explorer_tray() {
            let _ = SendMessageTimeoutW(
                tray,
                WM_SETTINGCHANGE,
                WPARAM(0),
                LPARAM(w!("TraySettings").as_ptr() as isize),
                SMTO_ABORTIFHUNG,
                1000,
                None,
            );
        }
    }
}

/// Takes Windows' taskbar off the other screens, as the dock now goes to whichever screen the
/// user wants it on. Their own setting is noted first, to be put back by
/// `restore_other_taskbars`.
pub fn hide_other_taskbars() {
    let Some(file) = other_taskbars_file() else {
        return;
    };
    // A note left behind means Limani didn't get to put the setting back last time: that's
    // the user's own, not the 0 Limani set.
    if !file.exists() {
        let own = read_other_taskbars().unwrap_or(1);
        if std::fs::write(&file, own.to_string()).is_err() {
            return;
        }
    }
    if read_other_taskbars() != Some(0) {
        write_other_taskbars(0);
    }
}

/// Puts the user's own "Show my taskbar on all displays" back. Safe from any thread.
pub fn restore_other_taskbars() {
    let Some(file) = other_taskbars_file() else {
        return;
    };
    let Some(own) = std::fs::read_to_string(&file)
        .ok()
        .and_then(|text| text.trim().parse::<u32>().ok())
    else {
        return;
    };
    if read_other_taskbars() != Some(own) {
        write_other_taskbars(own);
    }
    let _ = std::fs::remove_file(file);
}

/// Puts back what a Limani that didn't get to quit had changed: the taskbar, and the space
/// the Dock and menu bar kept on every screen.
pub fn give_screen_back(took_sides: bool) {
    show_taskbar_now();
    let primary = primary_screen();
    // Room taken at a side, for a Dock there, comes back too.
    let beside = took_sides || crate::settings::Settings::load().dock_side.vertical();
    for screen in screens() {
        let (left, right) = if beside {
            (screen.monitor.left, screen.monitor.right)
        } else {
            (screen.work.left, screen.work.right)
        };
        let bottom = if screen.monitor == primary.monitor {
            taskbar_top().unwrap_or(screen.monitor.bottom)
        } else {
            screen.monitor.bottom
        };
        set_work_area(RECT {
            left,
            top: screen.monitor.top,
            right,
            bottom,
        });
    }
    // After that: the taskbars that return to the other screens take their own space there.
    restore_other_taskbars();
    // The dock sent the taskbar behind every window (see `tray::take_front`).
    if let Some(tray) = explorer_tray() {
        unsafe {
            let _ = SetWindowPos(
                tray,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
            );
        }
    }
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
    let target = HSTRING::from_wide(unsafe { target.as_wide() });
    let name = target.clone();
    crate::launch::open(name, None, None, move || crate::launch::here(&target));
}

/// Opens file or folder `path` with its default app.
pub fn open_path(path: impl AsRef<std::ffi::OsStr>) {
    open(PCWSTR(windows::core::HSTRING::from(path.as_ref()).as_ptr()));
}

/// Opens text file `file` in Notepad.
pub fn edit_in_notepad(file: &std::path::Path) {
    let arguments = HSTRING::from(format!("\"{}\"", file.display()));
    let parameters = arguments.clone();
    crate::launch::open(
        "notepad.exe".into(),
        Some(arguments),
        None,
        move || unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                w!("notepad.exe"),
                &parameters,
                None,
                SW_SHOWNORMAL,
            );
        },
    );
}

/// Opens a File Explorer window with `file` selected.
pub fn show_in_explorer(file: &str) {
    let arguments = HSTRING::from(format!("/select,\"{file}\""));
    let parameters = arguments.clone();
    crate::launch::open(
        "explorer.exe".into(),
        Some(arguments),
        None,
        move || unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                w!("explorer.exe"),
                &parameters,
                None,
                SW_SHOWNORMAL,
            );
        },
    );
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

pub fn sleep() {
    unsafe { SetSuspendState(0, 0, 0) };
}

/// Opens the Start menu, as Ctrl+Esc does. (A tap of the Windows key may open Spotlight.)
pub fn open_start() {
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
    let inputs = [
        input(VK_CONTROL, false),
        input(VK_ESCAPE, false),
        input(VK_ESCAPE, true),
        input(VK_CONTROL, true),
    ];
    unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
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

/// Asks for a picture, an icon or a program to take a Dock icon from; None if cancelled. The
/// picker runs in a copy of Limani that ends with it (see `picker`), so what Windows loads for
/// it doesn't stay in the Dock.
pub fn pick_icon(owner: HWND) -> Option<String> {
    match crate::picker::ask(crate::picker::Kind::Icon, owner) {
        Some(answer) => answer,
        None => pick_icon_here(owner),
    }
}

/// Asks for a folder to keep in the Dock; None if cancelled. Through a helper, as `pick_icon`.
pub fn pick_folder(owner: HWND) -> Option<String> {
    match crate::picker::ask(crate::picker::Kind::Folder, owner) {
        Some(answer) => answer,
        None => pick_folder_here(owner),
    }
}

/// The icon picker, shown by this process.
pub fn pick_icon_here(owner: HWND) -> Option<String> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{
        FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
    };
    let kinds = HSTRING::from(crate::custom_icons::PICKABLE);
    let filters = [
        COMDLG_FILTERSPEC {
            pszName: w!("Pictures, icons and programs"),
            pszSpec: PCWSTR(kinds.as_ptr()),
        },
        COMDLG_FILTERSPEC {
            pszName: w!("All files"),
            pszSpec: w!("*.*"),
        },
    ];
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let options = dialog.GetOptions().ok()?;
        dialog
            .SetOptions(options | FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM)
            .ok()?;
        let _ = dialog.SetFileTypes(&filters);
        let _ = dialog.SetTitle(w!("Change Icon"));
        dialog.Show(Some(owner)).ok()?;
        let item = dialog.GetResult().ok()?;
        let path = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let text = path.to_string().ok();
        CoTaskMemFree(Some(path.0 as *const _));
        text
    }
}

/// The folder picker, shown by this process.
pub fn pick_folder_here(owner: HWND) -> Option<String> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
    use windows::Win32::UI::Shell::{
        FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
    };
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let options = dialog.GetOptions().ok()?;
        dialog
            .SetOptions(options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)
            .ok()?;
        let _ = dialog.SetTitle(w!("Add Folder to Dock"));
        dialog.Show(Some(owner)).ok()?;
        let item = dialog.GetResult().ok()?;
        let path = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let text = path.to_string().ok();
        CoTaskMemFree(Some(path.0 as *const _));
        text
    }
}

#[cfg(test)]
mod login_tests {
    use super::*;
    use windows::Win32::System::Registry::{
        KEY_ALL_ACCESS, REG_BINARY, REG_OPTION_NON_VOLATILE, RRF_RT_REG_SZ, RegCreateKeyExW,
        RegDeleteKeyW,
    };
    use windows::core::PCWSTR;

    /// A key of its own, made when the test starts and taken away when it ends.
    struct Scratch(String);

    impl Scratch {
        fn new(name: &str) -> Self {
            let subkey = format!(r"Software\LimaniTest-{}-{name}", std::process::id());
            let mut key = HKEY::default();
            unsafe {
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    &HSTRING::from(subkey.as_str()),
                    None,
                    PCWSTR::null(),
                    REG_OPTION_NON_VOLATILE,
                    KEY_ALL_ACCESS,
                    None,
                    &mut key,
                    None,
                )
                .ok()
                .unwrap();
                let _ = RegCloseKey(key);
            }
            Self(subkey)
        }

        /// Writes the value Task Manager keeps for Limani, starting with `first`.
        fn put(&self, first: u8) {
            let mut key = HKEY::default();
            let mut value = [0u8; 12];
            value[0] = first;
            unsafe {
                RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    &HSTRING::from(self.0.as_str()),
                    None,
                    KEY_SET_VALUE,
                    &mut key,
                )
                .ok()
                .unwrap();
                let _ = RegSetValueExW(key, w!("Limani"), None, REG_BINARY, Some(&value));
                let _ = RegCloseKey(key);
            }
        }

        fn command(&self) -> Option<String> {
            let mut buffer = [0u16; 512];
            let mut size = size_of_val(&buffer) as u32;
            unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    &HSTRING::from(self.0.as_str()),
                    w!("Limani"),
                    RRF_RT_REG_SZ,
                    None,
                    Some(buffer.as_mut_ptr().cast()),
                    Some(&mut size),
                )
                .ok()
                .ok()?;
            }
            let end = buffer.iter().position(|&c| c == 0)?;
            Some(String::from_utf16_lossy(&buffer[..end]))
        }

        fn switched_off(&self) -> bool {
            switched_off(HKEY_CURRENT_USER, &self.0)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, &HSTRING::from(self.0.as_str())) };
        }
    }

    #[test]
    fn an_entry_switched_off_in_task_manager_reads_as_off() {
        let approved = Scratch::new("read");
        // Nothing written: nobody switched it off.
        assert!(!approved.switched_off());
        approved.put(0x03);
        assert!(approved.switched_off());
        approved.put(0x07);
        assert!(approved.switched_off());
        approved.put(0x02);
        assert!(!approved.switched_off());
        approved.put(0x06);
        assert!(!approved.switched_off());
    }

    #[test]
    fn choosing_start_at_login_takes_task_managers_switch_off_away() {
        let approved = Scratch::new("allow");
        approved.put(0x03);
        allow_start_at_login(HKEY_CURRENT_USER, &approved.0);
        assert!(!approved.switched_off());
    }

    #[test]
    fn keeping_the_entry_leaves_task_managers_switch_alone() {
        let run = Scratch::new("run");
        let approved = Scratch::new("kept");
        approved.put(0x03);
        write_login_entry(HKEY_CURRENT_USER, &run.0, true);
        let exe = std::env::current_exe().unwrap();
        assert_eq!(run.command(), Some(format!("\"{}\"", exe.display())));
        assert!(approved.switched_off());
        write_login_entry(HKEY_CURRENT_USER, &run.0, false);
        assert_eq!(run.command(), None);
    }
}

#[cfg(test)]
mod autohide_tests {
    use super::Noted;

    #[test]
    fn the_users_auto_hide_is_given_back_once() {
        let noted = Noted {
            own: false,
            dock: None,
        };
        // The Dock hides: the setting goes off, and the Dock's is kept for next time.
        let (kept, set) = noted.stopping(true);
        let kept = kept.unwrap();
        assert_eq!((kept.dock, set), (Some(true), Some(false)));
        // Uninstalling after quitting changes nothing, whatever the user has done since.
        assert_eq!(kept.stopping(true), (Some(kept), None));
        // Nothing to give back: the note goes, so the next one is taken afresh.
        assert_eq!(noted.stopping(false), (None, None));
    }

    #[test]
    fn a_choice_made_while_limani_is_closed_stays_the_users() {
        let given_back = Noted {
            own: false,
            dock: Some(true),
        };
        // Untouched: the Dock's setting is taken again.
        let kept = Noted {
            own: false,
            dock: None,
        };
        assert_eq!(given_back.starting(false), (Some(kept), Some(true)));
        // The user turned it on meanwhile: theirs now, and not to be turned off later.
        assert_eq!(given_back.starting(true), (None, None));
        // The other way round.
        let given_back = Noted {
            own: true,
            dock: Some(false),
        };
        assert_eq!(given_back.starting(false), (None, None));
    }

    #[test]
    fn the_note_reads_back() {
        for own in [false, true] {
            for dock in [None, Some(false), Some(true)] {
                let noted = Noted { own, dock };
                assert_eq!(Noted::parse(&noted.to_text()), Some(noted));
            }
        }
        assert_eq!(Noted::parse(""), None);
        assert_eq!(Noted::parse("yes"), None);
    }
}
