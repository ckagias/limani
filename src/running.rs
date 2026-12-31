//! Windows that would show on the taskbar, with the app each belongs to, and a listener that says when windows come and go so the dock can look again.

use std::cell::Cell;
use std::collections::HashMap;

use windows::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWM_CLOAKED_SHELL, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DWMWA_TRANSITIONS_FORCEDISABLED,
    DwmGetWindowAttribute, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::Storage::Packaging::Appx::{
    APPLICATION_USER_MODEL_ID_MAX_LENGTH, GetApplicationUserModelId,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::ProcessStatus::EnumProcesses;
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
    QueryFullProcessImageNameW, TerminateProcess,
};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::{IVirtualDesktopManager, VirtualDesktopManager};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_OBJECT_CLOAKED, EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE, EVENT_OBJECT_LOCATIONCHANGE,
    EVENT_OBJECT_UNCLOAKED, EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND,
    EVENT_SYSTEM_MINIMIZESTART, EnumChildWindows, EnumWindows, FindWindowExW, GA_ROOTOWNER,
    GW_OWNER, GWL_EXSTYLE, GetAncestor, GetClassNameW, GetForegroundWindow, GetShellWindow,
    GetWindow, GetWindowLongW, GetWindowRect, GetWindowTextLengthW, GetWindowThreadProcessId,
    IsHungAppWindow, IsIconic, IsWindowVisible, IsZoomed, OBJID_WINDOW, PostMessageW, SC_MINIMIZE,
    SC_RESTORE, SHOW_WINDOW_CMD, SW_MINIMIZE, SW_RESTORE, SetForegroundWindow, ShowWindowAsync,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_CLOSE, WM_SYSCOMMAND, WS_EX_APPWINDOW,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
};
use windows::core::{BOOL, GUID, PWSTR, w};

/// Shell windows that look like app windows but are part of Windows itself.
const SHELL_CLASSES: [&str; 4] = [
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
];

/// Maximized, full screen, and the window's rectangle.
type FrontShape = (bool, bool, [i32; 4]);

thread_local! {
    /// The window to tell, the message for windows coming and going, and the message for
    /// the foreground window changing.
    static NOTIFY: Cell<Option<(HWND, u32, u32)>> = const { Cell::new(None) };
    /// Whether the front window was maximized, whether it filled its screen as a
    /// full-screen game or video does, and where it was, when last seen, so only a change is
    /// reported.
    static FRONT_SHAPE: Cell<FrontShape> = const { Cell::new((false, false, [0; 4])) };
    /// The message posted, with the window in wParam, when a window starts to minimize.
    static MINIMIZE_NOTIFY: Cell<Option<u32>> = const { Cell::new(None) };
    /// Where each top-level window last was on screen while not minimized, for the genie
    /// from the title bar: a snapped window's place is known only this way.
    static LAST_PLACE: std::cell::RefCell<std::collections::HashMap<isize, RECT>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// Also posts `message`, with the window in wParam, whenever a window starts to minimize,
/// however it was minimized.
pub fn watch_minimizes(message: u32) {
    MINIMIZE_NOTIFY.set(Some(message));
}

/// Says the Dock that its own window `hwnd` (Settings) was minimized: the watch above skips
/// the Dock's own process, so it never hears.
pub fn own_minimized(hwnd: HWND) {
    if let (Some(message), Some((dock, _, _))) = (MINIMIZE_NOTIFY.get(), NOTIFY.get()) {
        unsafe {
            let _ = PostMessageW(Some(dock), message, WPARAM(hwnd.0 as usize), LPARAM(0));
        }
    }
}

/// Where `hwnd` last was on screen before it was minimized, if it was seen moving.
pub fn last_place(hwnd: HWND) -> Option<RECT> {
    LAST_PLACE.with_borrow(|places| places.get(&(hwnd.0 as isize)).copied())
}

/// Notes where top-level `window` is, unless it's minimized.
fn note_place(window: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor};
    unsafe {
        if IsIconic(window).as_bool() || GetAncestor(window, GA_ROOT) != window {
            return;
        }
        let mut rect = RECT::default();
        if GetWindowRect(window, &mut rect).is_ok() && rect.right > rect.left {
            LAST_PLACE.with_borrow_mut(|places| {
                places.insert(window.0 as isize, rect);
            });
        }
    }
}

/// Posts `message` to `hwnd` whenever a window anywhere appears, disappears, or is cloaked or
/// uncloaked. These arrive in bursts, so the receiver should wait for quiet before looking.
/// `focus_message` is posted when another window comes to the front, one is minimized or
/// restored, or the front window is maximized or un-maximized, or goes full screen or back.
pub fn watch(hwnd: HWND, message: u32, focus_message: u32) {
    NOTIFY.set(Some((hwnd, message, focus_message)));
    let ranges = [
        (EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE),
        (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
        (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
        (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
        (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE),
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
    window: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    if object != OBJID_WINDOW.0 || child != 0 {
        return;
    }
    let front = unsafe { GetForegroundWindow() };
    if event == EVENT_SYSTEM_FOREGROUND {
        LAST_FRONT.set(window.0 as isize);
        note_front(window);
    }
    match event {
        EVENT_OBJECT_LOCATIONCHANGE | EVENT_SYSTEM_FOREGROUND => note_place(window),
        EVENT_OBJECT_DESTROY => LAST_PLACE.with_borrow_mut(|places| {
            places.remove(&(window.0 as isize));
        }),
        EVENT_SYSTEM_MINIMIZESTART => {
            if let (Some(message), Some((hwnd, _, _))) = (MINIMIZE_NOTIFY.get(), NOTIFY.get()) {
                unsafe {
                    let _ = PostMessageW(Some(hwnd), message, WPARAM(window.0 as usize), LPARAM(0));
                }
            }
        }
        _ => {}
    }
    if event == EVENT_OBJECT_LOCATIONCHANGE {
        // Windows move all the time; only the front one moving, resizing, being maximized or
        // restored, or going full screen or coming back, matters.
        if window != front {
            return;
        }
        let shape = front_shape(window);
        if FRONT_SHAPE.replace(shape) == shape {
            return;
        }
    } else if event == EVENT_SYSTEM_FOREGROUND {
        FRONT_SHAPE.set(front_shape(front));
    }
    if let Some((hwnd, windows_message, focus_message)) = NOTIFY.get() {
        let message = match event {
            EVENT_SYSTEM_FOREGROUND
            | EVENT_SYSTEM_MINIMIZESTART
            | EVENT_SYSTEM_MINIMIZEEND
            | EVENT_OBJECT_LOCATIONCHANGE => focus_message,
            _ => windows_message,
        };
        unsafe {
            let _ = PostMessageW(Some(hwnd), message, WPARAM(0), LPARAM(0));
        }
    }
}

thread_local! {
    static LAST_FRONT: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
}

/// The last window of another program's to have the front. A menu of Limani's takes the front
/// and keeps it after closing, so this says where the user was.
pub fn last_front() -> HWND {
    HWND(LAST_FRONT.get() as *mut _)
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

/// The menu bar window of another copy of Limani that's already running, which takes its
/// requests. Found by listing windows, since FindWindow doesn't see Limani's window classes
/// from another process.
pub fn other_limani() -> Option<HWND> {
    unsafe extern "system" fn visit_dock(hwnd: HWND, found: LPARAM) -> BOOL {
        let found = unsafe { &mut *(found.0 as *mut Option<HWND>) };
        if class_name(hwnd) == "LimaniMenuBar" && !is_own(hwnd) {
            *found = Some(hwnd);
            return false.into();
        }
        true.into()
    }
    let mut found: Option<HWND> = None;
    unsafe {
        let _ = EnumWindows(Some(visit_dock), LPARAM((&raw mut found) as isize));
    }
    found
}

/// One of the dock's own app windows (Settings) opened, closed, came to the front or was
/// minimized. The window watch skips the dock's own process, so it says so itself.
pub fn own_window_changed() {
    if let Some((hwnd, windows_message, focus_message)) = NOTIFY.get() {
        for message in [windows_message, focus_message] {
            unsafe {
                let _ = PostMessageW(Some(hwnd), message, WPARAM(0), LPARAM(0));
            }
        }
    }
}

/// The screen (its whole area) that `hwnd`'s window fills, if it's maximized there. A dialog
/// counts as the window that owns it.
pub fn maximized_on(hwnd: HWND) -> Option<RECT> {
    unsafe {
        let root = GetAncestor(hwnd, GA_ROOTOWNER);
        let root = if root.is_invalid() { hwnd } else { root };
        if !IsZoomed(root).as_bool() || IsIconic(root).as_bool() {
            return None;
        }
        let mut rect = RECT::default();
        GetWindowRect(root, &mut rect).ok()?;
        Some(crate::shell::screen_at(crate::shell::centre(&rect)).monitor)
    }
}

/// The app window showing in front, as the user sees it: the frontmost visible, unminimized
/// window with a taskbar button, leaving out the shell and the dock's own windows, and any
/// window the desktop was raised above, such as a game Show Desktop can't minimize. `None`
/// means the desktop is all there is to see. Asked when the foreground window says little,
/// since Windows can leave a just-minimized window, its hidden taskbar or the dock in front.
pub fn front_app_window() -> Option<HWND> {
    first_app_window(None)
}

/// The app window showing in front on the screen with rectangle `monitor`, judged as
/// `front_app_window` does; a window belongs to the screen holding its centre.
pub fn front_app_window_on(monitor: RECT) -> Option<HWND> {
    first_app_window(Some(monitor))
}

/// The most two snapped windows may leave between them, or short of an edge, and still count
/// as filling the screen: twice this many pixels.
const SNAP_SLACK: i32 = 4;

/// Whether the app windows showing on the screen `monitor` cover its work area `work` between
/// them, as snapped windows do. A maximized one fills it by itself, also with smaller
/// windows open over it, and ends the search.
pub fn windows_fill(monitor: RECT, work: RECT) -> bool {
    struct Search {
        monitor: RECT,
        frames: Vec<RECT>,
        maximized: bool,
    }
    unsafe extern "system" fn visit_fill(hwnd: HWND, search: LPARAM) -> BOOL {
        let search = unsafe { &mut *(search.0 as *mut Search) };
        if is_desktop_view(hwnd) {
            return false.into();
        }
        if !is_taskbar_window(hwnd)
            || unsafe { IsIconic(hwnd).as_bool() }
            || is_own(hwnd)
            || SHELL_CLASSES.contains(&class_name(hwnd).as_str())
        {
            return true.into();
        }
        // The frame as seen: the window's own rectangle has invisible borders around it.
        let mut frame = RECT::default();
        let seen = unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                (&raw mut frame).cast(),
                size_of::<RECT>() as u32,
            )
        };
        if seen.is_err()
            || crate::shell::screen_at(crate::shell::centre(&frame)).monitor != search.monitor
        {
            return true.into();
        }
        if unsafe { IsZoomed(hwnd).as_bool() } {
            // An overlay that clicks pass through, or that never takes the front, isn't
            // an app, and mustn't keep the menu bar away for good.
            let style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
            if style & (WS_EX_TRANSPARENT.0 | WS_EX_NOACTIVATE.0) != 0 {
                return true.into();
            }
            search.maximized = true;
            return false.into();
        }
        search.frames.push(frame);
        true.into()
    }
    let mut search = Search {
        monitor,
        frames: Vec::new(),
        maximized: false,
    };
    unsafe {
        let _ = EnumWindows(Some(visit_fill), LPARAM((&raw mut search) as isize));
    }
    search.maximized || covered(work, &search.frames)
}

/// Whether `frames`, each `SNAP_SLACK` wider all round, leave none of `area` bare.
fn covered(area: RECT, frames: &[RECT]) -> bool {
    let frames: Vec<RECT> = frames
        .iter()
        .map(|f| RECT {
            left: f.left - SNAP_SLACK,
            top: f.top - SNAP_SLACK,
            right: f.right + SNAP_SLACK,
            bottom: f.bottom + SNAP_SLACK,
        })
        .collect();
    // The area cut along every frame's edges: each piece is wholly inside a frame or outside it.
    let cuts = |low: i32, high: i32, edges: Vec<i32>| {
        let mut cuts: Vec<i32> = edges.into_iter().map(|e| e.clamp(low, high)).collect();
        cuts.extend([low, high]);
        cuts.sort_unstable();
        cuts.dedup();
        cuts
    };
    let xs = cuts(
        area.left,
        area.right,
        frames.iter().flat_map(|f| [f.left, f.right]).collect(),
    );
    let ys = cuts(
        area.top,
        area.bottom,
        frames.iter().flat_map(|f| [f.top, f.bottom]).collect(),
    );
    xs.windows(2).all(|x| {
        ys.windows(2).all(|y| {
            frames
                .iter()
                .any(|f| f.left <= x[0] && f.right >= x[1] && f.top <= y[0] && f.bottom >= y[1])
        })
    })
}

/// The frames, as seen, of the app windows showing on the screen `monitor`, front to back:
/// every window with a taskbar button that isn't minimized, the dock's own included, whose
/// middle is on that screen.
pub fn app_frames(monitor: RECT) -> Vec<(HWND, RECT)> {
    struct Search {
        monitor: RECT,
        found: Vec<(HWND, RECT)>,
    }
    unsafe extern "system" fn visit_frames(hwnd: HWND, search: LPARAM) -> BOOL {
        let search = unsafe { &mut *(search.0 as *mut Search) };
        if is_desktop_view(hwnd) {
            return false.into();
        }
        if !is_taskbar_window(hwnd)
            || unsafe { IsIconic(hwnd).as_bool() }
            || SHELL_CLASSES.contains(&class_name(hwnd).as_str())
        {
            return true.into();
        }
        let mut frame = RECT::default();
        let seen = unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                (&raw mut frame).cast(),
                size_of::<RECT>() as u32,
            )
        };
        if seen.is_ok()
            && crate::shell::screen_at(crate::shell::centre(&frame)).monitor == search.monitor
        {
            search.found.push((hwnd, frame));
        }
        true.into()
    }
    let mut search = Search {
        monitor,
        found: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(Some(visit_frames), LPARAM((&raw mut search) as isize));
    }
    search.found
}

fn first_app_window(on: Option<RECT>) -> Option<HWND> {
    struct Search {
        on: Option<RECT>,
        found: Option<HWND>,
    }
    unsafe extern "system" fn visit_front(hwnd: HWND, search: LPARAM) -> BOOL {
        let search = unsafe { &mut *(search.0 as *mut Search) };
        // Windows are visited front to back, so nothing past the desktop can be seen.
        if is_desktop_view(hwnd) {
            return false.into();
        }
        if !is_taskbar_window(hwnd)
            || unsafe { IsIconic(hwnd).as_bool() }
            || is_own(hwnd)
            || SHELL_CLASSES.contains(&class_name(hwnd).as_str())
        {
            return true.into();
        }
        if let Some(monitor) = search.on {
            let mut rect = RECT::default();
            if unsafe { GetWindowRect(hwnd, &mut rect) }.is_err()
                || crate::shell::screen_at(crate::shell::centre(&rect)).monitor != monitor
            {
                return true.into();
            }
        }
        search.found = Some(hwnd);
        false.into()
    }
    let mut search = Search { on, found: None };
    unsafe {
        let _ = EnumWindows(Some(visit_front), LPARAM((&raw mut search) as isize));
    }
    search.found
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

/// `hwnd` and the app it belongs to, whether or not it has a taskbar button now.
pub fn window(hwnd: HWND) -> Window {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    let exe = exe_path(pid);
    let exe_name = exe.as_deref().and_then(file_name);
    let mut aumid = window_app_id(hwnd).or_else(|| process_app_id(pid));
    // Such as the one copying files.
    if exe_name.as_deref() == Some("explorer.exe") {
        aumid.get_or_insert_with(|| EXPLORER_APP_ID.to_owned());
    }
    Window {
        hwnd,
        aumid,
        exe_name,
        exe,
    }
}

thread_local! {
    /// The windows that have had the front, latest first.
    static FRONTS: std::cell::RefCell<Vec<isize>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub fn note_front(window: HWND) {
    if window.is_invalid() {
        return;
    }
    // A dialog counts for the window it belongs to, which is what has the button.
    let window = unsafe { GetAncestor(window, GA_ROOTOWNER) }.0 as isize;
    FRONTS.with_borrow_mut(|fronts| {
        fronts.retain(|&w| w != window);
        fronts.insert(0, window);
        fronts.truncate(64);
    });
}

/// Sorts `windows`, front to back, by when they were last in use. A window kept on top is
/// ahead of the others without having been used, so z-order alone won't do.
pub fn by_last_use(windows: &mut [Window]) {
    note_front(unsafe { GetForegroundWindow() });
    FRONTS.with_borrow(|fronts| {
        windows.sort_by_key(|w| {
            let style = unsafe { GetWindowLongW(w.hwnd, GWL_EXSTYLE) } as u32;
            use_rank(fronts, w.hwnd.0 as isize, style & WS_EX_TOPMOST.0 != 0)
        });
    });
}

/// Where `window` goes: by its place in `fronts`; one not in it comes after those that are,
/// and after the other such ones if it's `on_top`.
fn use_rank(fronts: &[isize], window: isize, on_top: bool) -> (usize, bool) {
    match fronts.iter().position(|&w| w == window) {
        Some(at) => (at, false),
        None => (fronts.len(), on_top),
    }
}

/// Windows that have a taskbar button, front to back; with `all_desktops`, those on other
/// virtual desktops too.
pub fn taskbar_windows(all_desktops: bool) -> Vec<Window> {
    let mut found = Search {
        all_desktops,
        ..Search::default()
    };
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM((&raw mut found) as isize));
    }
    found.windows
}

#[derive(Default)]
struct Search {
    all_desktops: bool,
    windows: Vec<Window>,
    exes: HashMap<u32, Option<String>>,
    /// The app ID of each process that has one.
    app_ids: HashMap<u32, Option<String>>,
}

unsafe extern "system" fn visit(hwnd: HWND, search: LPARAM) -> BOOL {
    let search = unsafe { &mut *(search.0 as *mut Search) };
    if !has_button(hwnd) || !(cloak(hwnd) == 0 || search.all_desktops && on_other_desktop(hwnd)) {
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
    // Some Store apps, such as Notepad, leave their ID off their windows: Windows knows it by
    // their process.
    let mut aumid = window_app_id(hwnd).or_else(|| {
        search
            .app_ids
            .entry(pid)
            .or_insert_with(|| process_app_id(pid))
            .clone()
    });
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

/// The lower-case app ID of a Store app's process; other programs have none.
fn process_app_id(pid: u32) -> Option<String> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buffer = [0u16; APPLICATION_USER_MODEL_ID_MAX_LENGTH as usize];
        let mut len = buffer.len() as u32;
        let found = GetApplicationUserModelId(process, &mut len, Some(PWSTR(buffer.as_mut_ptr())));
        let _ = CloseHandle(process);
        found.ok().ok()?;
        // The length counts the closing zero.
        let id = String::from_utf16_lossy(&buffer[..(len as usize).saturating_sub(1)]);
        (!id.is_empty()).then(|| id.to_lowercase())
    }
}

/// Whether the taskbar of the desktop on show would have a button for `hwnd`.
pub fn is_taskbar_window(hwnd: HWND) -> bool {
    has_button(hwnd) && cloak(hwnd) == 0
}

/// Why Windows is keeping `hwnd` off the screen though it's visible; 0 if it isn't.
fn cloak(hwnd: HWND) -> u32 {
    let mut cloaked = 0u32;
    let known = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        )
    };
    if known.is_ok() { cloaked } else { 0 }
}

/// Whether `hwnd` is on another virtual desktop. Windows cloaks such a window, as it does
/// the frames of suspended Store apps, which are on no desktop.
pub fn on_other_desktop(hwnd: HWND) -> bool {
    if cloak(hwnd) != DWM_CLOAKED_SHELL {
        return false;
    }
    // Made each time: one kept would stop answering when Explorer restarts.
    let desktops: windows::core::Result<IVirtualDesktopManager> =
        unsafe { CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_ALL) };
    desktops.is_ok_and(|desktops| unsafe {
        desktops
            .IsWindowOnCurrentVirtualDesktop(hwnd)
            .is_ok_and(|current| !current.as_bool())
            && desktops
                .GetWindowDesktopId(hwnd)
                .is_ok_and(|id| id != GUID::zeroed())
    })
}

/// Keeps the windows on the desktop on show, or all of them when none is: an app is gone to
/// on another desktop only when it has nothing here.
pub fn keep_here(windows: &mut Vec<HWND>) {
    let away: Vec<HWND> = windows
        .iter()
        .copied()
        .filter(|&w| on_other_desktop(w))
        .collect();
    if away.len() < windows.len() {
        windows.retain(|w| !away.contains(w));
    }
}

/// Roughly the rule the taskbar uses, cloaking aside: visible, not a tool window, and either
/// unowned or explicitly marked as an app window. Untitled windows are helpers, not apps.
fn has_button(hwnd: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || GetWindowTextLengthW(hwnd) == 0 {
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

/// Whether `hwnd` is the desktop window on show: the one holding the icons, which spans
/// every screen. Other `WorkerW` windows may sit above apps without hiding them.
fn is_desktop_view(hwnd: HWND) -> bool {
    is_desktop(hwnd)
        && unsafe { IsWindowVisible(hwnd).as_bool() }
        && unsafe { FindWindowExW(Some(hwnd), None, w!("SHELLDLL_DefView"), None) }.is_ok()
}

/// Whether `hwnd` is part of the shell: the desktop or Windows' (hidden) taskbar.
pub fn is_shell(hwnd: HWND) -> bool {
    SHELL_CLASSES.contains(&class_name(hwnd).as_str())
}

/// Whether `hwnd` belongs to the dock itself.
pub fn is_own(hwnd: HWND) -> bool {
    let mut process = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut process)) };
    process == std::process::id()
}

/// Whether `hwnd` is the Start menu or Windows Search. They sit above every other window,
/// topmost ones too, and won't give up the front to another app.
pub fn is_start_or_search(hwnd: HWND) -> bool {
    if hwnd.is_invalid() {
        return false;
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    exe_path(pid)
        .and_then(|p| file_name(&p))
        .is_some_and(|name| {
            matches!(
                name.as_str(),
                "startmenuexperiencehost.exe" | "searchhost.exe" | "searchapp.exe" | "searchui.exe"
            )
        })
}

/// Whether `window` is maximized, whether it's full screen, and where it is: moved or snapped,
/// it may fill its screen along with others, or stop doing so.
fn front_shape(window: HWND) -> FrontShape {
    let mut r = RECT::default();
    let _ = unsafe { GetWindowRect(window, &mut r) };
    (
        unsafe { IsZoomed(window).as_bool() },
        is_fullscreen(window),
        [r.left, r.top, r.right, r.bottom],
    )
}

/// Whether `hwnd` fills its whole screen as a full-screen game or video does: not the desktop,
/// and not just a maximized window, whose frame hangs over the screen's edges.
pub fn is_fullscreen(hwnd: HWND) -> bool {
    if hwnd.is_invalid() || hwnd == unsafe { GetShellWindow() } {
        return false;
    }
    if matches!(class_name(hwnd).as_str(), "Progman" | "WorkerW") {
        return false;
    }
    let mut window = RECT::default();
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        if GetWindowRect(hwnd, &mut window).is_err() {
            return false;
        }
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return false;
        }
    }
    fills_screen(window, info.rcMonitor, unsafe { IsZoomed(hwnd) }.as_bool())
}

/// A window `window` big fills the screen `monitor`: it covers it all, and if it's maximized
/// it doesn't hang over the edges (as a maximized window's frame does).
fn fills_screen(window: RECT, monitor: RECT, maximized: bool) -> bool {
    let covers = window.left <= monitor.left
        && window.top <= monitor.top
        && window.right >= monitor.right
        && window.bottom >= monitor.bottom;
    let overhangs = window.left < monitor.left
        || window.top < monitor.top
        || window.right > monitor.right
        || window.bottom > monitor.bottom;
    covers && !(maximized && overhangs)
}

pub fn class_name(hwnd: HWND) -> String {
    let mut buffer = [0u16; 64];
    let len = unsafe { GetClassNameW(hwnd, &mut buffer) };
    String::from_utf16_lossy(&buffer[..len.max(0) as usize])
}

pub fn exe_path(pid: u32) -> Option<String> {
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
            show_async(hwnd, SW_RESTORE, SC_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
        if GetForegroundWindow() != hwnd {
            force_foreground(hwnd);
        }
    }
}

/// Brings an app forward, as macOS does when it's chosen in Cmd-Tab: `windows` (front to
/// back) all come up together, the first in front with the others right behind it in the
/// order they were. Minimized windows stay minimized, unless every window is.
pub fn activate_app(windows: &[HWND]) {
    use windows::Win32::UI::WindowsAndMessaging::{
        SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SetWindowPos,
    };
    let mut windows = windows.to_vec();
    keep_here(&mut windows);
    let open: Vec<HWND> = windows
        .iter()
        .copied()
        .filter(|&w| !unsafe { IsIconic(w) }.as_bool())
        .collect();
    let Some(&front) = open.first().or(windows.first()) else {
        return;
    };
    activate(front);
    // Each of the others goes just behind the one before it, so the app's windows end up
    // above every other app's, keeping their own order.
    let mut above = front;
    for &window in open.iter().skip(1) {
        unsafe {
            let _ = SetWindowPos(
                window,
                Some(above),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS,
            );
        }
        above = window;
    }
}

/// Brings `hwnd` forward when Windows won't let the dock: after a keyboard shortcut, the key
/// went to the app in front, not the dock. Sharing that app's input state for a moment lets
/// the switch through, as the taskbar's own shortcuts do. Not with an app that has stopped
/// responding, which the dock would then wait for.
fn force_foreground(hwnd: HWND) {
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows::Win32::UI::WindowsAndMessaging::BringWindowToTop;
    unsafe {
        let front = GetForegroundWindow();
        if IsHungAppWindow(front).as_bool() || IsHungAppWindow(hwnd).as_bool() {
            return;
        }
        let front_thread = GetWindowThreadProcessId(front, None);
        let own = GetCurrentThreadId();
        let attached = front_thread != 0
            && front_thread != own
            && AttachThreadInput(own, front_thread, true).as_bool();
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        if attached {
            let _ = AttachThreadInput(own, front_thread, false);
        }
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

/// Where minimized `hwnd` will be on screen once restored: its normal rectangle, or the work
/// area of its screen if it was maximized. None if it isn't minimized.
pub fn restored_place(hwnd: HWND) -> Option<RECT> {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowPlacement, WINDOWPLACEMENT, WPF_RESTORETOMAXIMIZED,
    };
    let mut placement = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    unsafe {
        if !IsIconic(hwnd).as_bool() || GetWindowPlacement(hwnd, &mut placement).is_err() {
            return None;
        }
    }
    let mut place = placement.rcNormalPosition;
    // Ordinary windows give it relative to the primary screen's work area, not the screen.
    let style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
    if style & WS_EX_TOOLWINDOW.0 == 0 {
        let work = crate::shell::primary_screen().work;
        place.left += work.left;
        place.right += work.left;
        place.top += work.top;
        place.bottom += work.top;
    }
    if placement.flags.contains(WPF_RESTORETOMAXIMIZED) {
        place = crate::shell::screen_at(crate::shell::centre(&place)).work;
    }
    Some(place)
}

pub fn minimize(hwnd: HWND) {
    show_async(hwnd, SW_MINIMIZE, SC_MINIMIZE);
}

/// Minimizes or restores `hwnd` without waiting for its app, which may have stopped
/// responding. Windows refuses that for an app running as administrator, such as Task Manager,
/// but passes on `command`, the request the window's own title bar buttons make.
fn show_async(hwnd: HWND, show: SHOW_WINDOW_CMD, command: u32) {
    unsafe {
        if !ShowWindowAsync(hwnd, show).as_bool() {
            let _ = PostMessageW(
                Some(hwnd),
                WM_SYSCOMMAND,
                WPARAM(command as usize),
                LPARAM(0),
            );
        }
    }
}

/// Asks `window` to close, as its close button does.
pub fn close(window: HWND) {
    unsafe {
        let _ = PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

/// Ends the processes behind `windows` straight away, as macOS's Force Quit does. File
/// Explorer's windows are only closed, since its process also runs the desktop and taskbar;
/// Limani never ends itself. False if Windows didn't let Limani end one, as with an app
/// running as administrator.
pub fn force_quit(windows: &[HWND]) -> bool {
    let mut done: Vec<u32> = Vec::new();
    let mut allowed = true;
    for &hwnd in windows {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid == 0 {
            continue;
        }
        let exe = exe_path(pid).as_deref().and_then(file_name);
        // Each window is closed, though they share a process.
        if exe.as_deref() == Some("explorer.exe") || pid == std::process::id() {
            close(hwnd);
            continue;
        }
        // A Store app's window belongs to Windows' frame host, which holds other Store
        // apps' windows too: end the app's own process instead.
        let pids = if exe.as_deref() == Some("applicationframehost.exe") {
            let pids = framed_processes(hwnd, pid);
            if pids.is_empty() {
                close(hwnd);
            }
            pids
        } else {
            vec![pid]
        };
        for pid in pids {
            if !done.contains(&pid) {
                done.push(pid);
                allowed &= end_process(pid);
            }
        }
    }
    allowed
}

/// Ends process `pid`. False if Windows didn't let Limani.
fn end_process(pid: u32) -> bool {
    unsafe {
        match OpenProcess(PROCESS_TERMINATE, false, pid) {
            Ok(process) => {
                let _ = TerminateProcess(process, 1);
                let _ = CloseHandle(process);
                true
            }
            // Any other error means it has gone already.
            Err(error) => error.code() != ERROR_ACCESS_DENIED.to_hresult(),
        }
    }
}

/// The processes of the Store app whose window the frame host `host` holds in `frame`: the one
/// drawing inside it, and any with the window's app ID, which is all there is to find while
/// it's minimized.
fn framed_processes(frame: HWND, host: u32) -> Vec<u32> {
    struct Inside {
        host: u32,
        found: Vec<u32>,
    }
    unsafe extern "system" fn visit_child(hwnd: HWND, inside: LPARAM) -> BOOL {
        let inside = unsafe { &mut *(inside.0 as *mut Inside) };
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid != 0 && pid != inside.host && class_name(hwnd) == "Windows.UI.Core.CoreWindow" {
            inside.found.push(pid);
        }
        true.into()
    }
    let mut inside = Inside {
        host,
        found: Vec::new(),
    };
    unsafe {
        let _ = EnumChildWindows(
            Some(frame),
            Some(visit_child),
            LPARAM((&raw mut inside) as isize),
        );
    }
    let mut found = inside.found;
    if let Some(app) = window_app_id(frame) {
        found.extend(
            all_processes()
                .into_iter()
                .filter(|&pid| pid != host && process_app_id(pid).as_ref() == Some(&app)),
        );
    }
    found
}

/// Every process running.
fn all_processes() -> Vec<u32> {
    let mut pids = vec![0u32; 4096];
    let mut used = 0;
    let listed = unsafe {
        EnumProcesses(
            pids.as_mut_ptr(),
            (pids.len() * size_of::<u32>()) as u32,
            &mut used,
        )
    };
    let count = if listed.is_ok() {
        used as usize / size_of::<u32>()
    } else {
        0
    };
    pids.truncate(count);
    pids
}

pub fn is_minimized(hwnd: HWND) -> bool {
    unsafe { IsIconic(hwnd).as_bool() }
}

/// Whether `hwnd` is the window in front and not minimized.
pub fn is_in_front(hwnd: HWND) -> bool {
    unsafe { GetForegroundWindow() == hwnd && !IsIconic(hwnd).as_bool() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switching_goes_by_use_not_by_what_is_on_top() {
        // Z-order: 1 is kept on top, 2 is in front, 3 was used before it, 4 not at all.
        let fronts = [2, 3, 1];
        let mut windows = [(1, true), (5, true), (2, false), (3, false), (4, false)];
        windows.sort_by_key(|&(w, on_top)| use_rank(&fronts, w, on_top));
        assert_eq!(windows.map(|w| w.0), [2, 3, 1, 4, 5]);
    }

    const SCREEN: RECT = RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };

    /// A window whose thread is busy for two seconds, as a frozen app's is.
    #[test]
    fn snapped_windows_fill_a_screen_between_them() {
        let rect = |left, top, right, bottom| RECT {
            left,
            top,
            right,
            bottom,
        };
        let (top, bottom) = (rect(0, 0, 1920, 540), rect(0, 540, 1920, 1080));
        assert!(covered(SCREEN, &[top, bottom]));
        assert!(covered(
            SCREEN,
            &[rect(0, 0, 959, 1080), rect(961, 0, 1920, 1080)]
        ));
        assert!(!covered(SCREEN, &[top]));
        assert!(!covered(SCREEN, &[top, rect(0, 540, 960, 1080)]));
        assert!(!covered(SCREEN, &[]));
    }

    #[test]
    fn minimizing_does_not_wait_for_a_busy_app() {
        use std::time::{Duration, Instant};
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, WS_EX_NOACTIVATE, WS_OVERLAPPED, WS_VISIBLE,
        };
        let (send, receive) = std::sync::mpsc::channel();
        let busy = std::thread::spawn(move || unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                windows::core::w!("STATIC"),
                None,
                WS_OVERLAPPED | WS_VISIBLE,
                -30000,
                -30000,
                100,
                100,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            send.send(hwnd.0 as isize).unwrap();
            std::thread::sleep(Duration::from_secs(2));
            let _ = DestroyWindow(hwnd);
        });
        let hwnd = HWND(receive.recv().unwrap() as *mut _);
        let start = Instant::now();
        minimize(hwnd);
        assert!(start.elapsed() < Duration::from_millis(500));
        busy.join().unwrap();
    }

    #[test]
    fn a_game_or_video_fills_the_screen_but_a_maximized_window_does_not() {
        let rect = |left, top, right, bottom| RECT {
            left,
            top,
            right,
            bottom,
        };
        // A game, or a browser's full-screen video (which Windows may still call maximized).
        assert!(fills_screen(SCREEN, SCREEN, false));
        assert!(fills_screen(SCREEN, SCREEN, true));
        // A maximized window's frame hangs over every edge.
        assert!(!fills_screen(rect(-8, -8, 1928, 1088), SCREEN, true));
        // Ordinary windows, smaller than the screen.
        assert!(!fills_screen(rect(0, 0, 1920, 1040), SCREEN, true));
        assert!(!fills_screen(rect(100, 100, 900, 700), SCREEN, false));
    }
}
