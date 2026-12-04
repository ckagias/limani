//! Hot corners, as on macOS: pushing the pointer into a corner of a screen does something
//! the user chose for it, like showing the desktop. For now only the main screen has them.
//! Each corner in use holds a tiny window that notices the pointer arriving; the dock
//! carries out the action.

use std::cell::{Cell, RefCell};

use tiny_skia::{Color, Pixmap};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_LBUTTON, VK_MBUTTON,
    VK_RBUTTON,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetCursorPos, KillTimer, PostMessageW, RegisterClassExW,
    SW_HIDE, SW_SHOWNOACTIVATE, SetTimer, ShowWindow, WM_MOUSEMOVE, WM_TIMER, WNDCLASSEXW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::w;

use crate::surface::Surface;

const WM_MOUSELEAVE: u32 = 0x02A3;
/// The pointer has to stay in the corner this long, so passing through doesn't count.
const DWELL_MS: u32 = 150;

/// What a corner does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Nothing,
    Desktop,
    TaskView,
    Notifications,
    QuickSettings,
    Spotlight,
    Start,
    Lock,
    ScreenSaver,
    DisplayOff,
}

impl Action {
    pub const ALL: [Action; 10] = [
        Action::Nothing,
        Action::Desktop,
        Action::TaskView,
        Action::Notifications,
        Action::QuickSettings,
        Action::Spotlight,
        Action::Start,
        Action::Lock,
        Action::ScreenSaver,
        Action::DisplayOff,
    ];

    /// Its name in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            Action::Nothing => "nothing",
            Action::Desktop => "desktop",
            Action::TaskView => "task_view",
            Action::Notifications => "notifications",
            Action::QuickSettings => "quick_settings",
            Action::Spotlight => "spotlight",
            Action::Start => "start",
            Action::Lock => "lock",
            Action::ScreenSaver => "screen_saver",
            Action::DisplayOff => "display_off",
        }
    }

    /// Its name in the settings window.
    pub fn label(self) -> &'static str {
        match self {
            Action::Nothing => "Nothing",
            Action::Desktop => "Desktop",
            Action::TaskView => "Task View",
            Action::Notifications => "Notification Center",
            Action::QuickSettings => "Quick Settings",
            Action::Spotlight => "Spotlight",
            Action::Start => "Start",
            Action::Lock => "Lock Screen",
            Action::ScreenSaver => "Start Screen Saver",
            Action::DisplayOff => "Put Display to Sleep",
        }
    }

    pub fn from_key(key: &str) -> Option<Action> {
        Action::ALL.into_iter().find(|action| action.key() == key)
    }
}

/// The corners, in the order they're stored and shown.
pub const NAMES: [(&str, &str); 4] = [
    ("hot_corner_top_left", "Top left"),
    ("hot_corner_top_right", "Top right"),
    ("hot_corner_bottom_left", "Bottom left"),
    ("hot_corner_bottom_right", "Bottom right"),
];

/// Out of the box only the bottom-left corner does something: it shows the desktop.
pub const DEFAULT: [Action; 4] = [
    Action::Nothing,
    Action::Nothing,
    Action::Desktop,
    Action::Nothing,
];

thread_local! {
    /// The window told when a corner is reached, and the message it's told with; the
    /// corner's place in `NAMES` goes in wParam.
    static TARGET: Cell<Option<(HWND, u32)>> = const { Cell::new(None) };
    /// The corner windows made so far, each with the corner it's in (its place in `NAMES`)
    /// and whether it has fired since the pointer arrived; it fires once per visit.
    static WINDOWS: RefCell<Vec<Corner>> = const { RefCell::new(Vec::new()) };
}

struct Corner {
    hwnd: HWND,
    index: usize,
    fired: bool,
}

/// Sets up the corners, which post `message` to `target` when one is reached.
pub fn create(target: HWND, message: u32) {
    TARGET.set(Some((target, message)));
    unsafe {
        let Ok(instance) = GetModuleHandleW(None) else {
            return;
        };
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(corner_proc),
            hInstance: instance.into(),
            lpszClassName: w!("LimaniCorner"),
            ..Default::default()
        });
    }
}

fn new_window() -> Option<HWND> {
    unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            w!("LimaniCorner"),
            w!("Limani"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            GetModuleHandleW(None).ok().map(Into::into),
            None,
        )
        .ok()
    }
}

/// The pixel at corner `index` of `monitor`.
fn corner_point(monitor: &RECT, index: usize) -> POINT {
    POINT {
        x: if index % 2 == 0 {
            monitor.left
        } else {
            monitor.right - 1
        },
        y: if index < 2 {
            monitor.top
        } else {
            monitor.bottom - 1
        },
    }
}

/// How far a corner's strip reaches along the edge, where the corner itself touches another
/// screen and the pointer would slide past it.
const STRIP: i32 = 8;

/// Where the pointer rests to use corner `index` of `monitor`. The corner pixel itself, when
/// no other screen lies beyond it; when one does, the pointer slides through it onto that
/// screen, so the first few pixels of whichever edge still stops the pointer take its place.
/// None when neither edge does.
pub fn zone(monitor: &RECT, index: usize, screens: &[RECT]) -> Option<RECT> {
    let corner = corner_point(monitor, index);
    let dx = if index % 2 == 0 { -1 } else { 1 };
    let dy = if index < 2 { -1 } else { 1 };
    let open = |x: i32, y: i32| {
        let p = POINT {
            x: corner.x + x,
            y: corner.y + y,
        };
        screens
            .iter()
            .any(|s| p.x >= s.left && p.x < s.right && p.y >= s.top && p.y < s.bottom)
    };
    let (side, end, diagonal) = (open(dx, 0), open(0, dy), open(dx, dy));
    // From the corner, `length` pixels along x (or y) away from the edge it's on.
    let along = |horizontal: bool, length: i32| {
        let (w, h) = if horizontal { (length, 1) } else { (1, length) };
        let left = if dx < 0 { corner.x } else { corner.x + 1 - w };
        let top = if dy < 0 { corner.y } else { corner.y + 1 - h };
        RECT {
            left,
            top,
            right: left + w,
            bottom: top + h,
        }
    };
    if !side && !end && !diagonal {
        Some(along(true, 1))
    } else if !end {
        Some(along(true, STRIP))
    } else if !side {
        Some(along(false, STRIP))
    } else {
        None
    }
}

/// Puts a window in each corner of `monitor` that has something to do, and takes the rest
/// away; `screens` are all the screens, to see which corners lead onto another. `active`
/// false takes them all away, as while a full-screen app is in front.
pub fn place(actions: [Action; 4], monitor: &RECT, screens: &[RECT], active: bool) {
    let wanted: Vec<(usize, RECT)> = (0..4)
        .filter(|&index| active && actions[index] != Action::Nothing)
        .filter_map(|index| Some((index, zone(monitor, index, screens)?)))
        .collect();
    while WINDOWS.with_borrow(|w| w.len()) < wanted.len() {
        let Some(hwnd) = new_window() else { break };
        WINDOWS.with_borrow_mut(|w| {
            w.push(Corner {
                hwnd,
                index: 0,
                fired: false,
            })
        });
    }
    // Showing a window sends it messages straight away, and its window procedure looks at
    // the list: note each window's corner first, then show or hide them with the list free.
    let placed: Vec<(HWND, Option<RECT>)> = WINDOWS.with_borrow_mut(|windows| {
        windows
            .iter_mut()
            .enumerate()
            .map(|(i, corner)| {
                let spot = wanted.get(i).map(|&(index, area)| {
                    corner.index = index;
                    corner.fired = false;
                    area
                });
                (corner.hwnd, spot)
            })
            .collect()
    });
    for (hwnd, spot) in placed {
        unsafe {
            let Some(area) = spot else {
                let _ = ShowWindow(hwnd, SW_HIDE);
                continue;
            };
            // Barely there, but enough for the pointer to land on.
            let (w, h) = (
                (area.right - area.left) as u32,
                (area.bottom - area.top) as u32,
            );
            if let (Some(mut pixels), Some(surface)) = (Pixmap::new(w, h), Surface::new(w, h)) {
                pixels.fill(Color::from_rgba8(0, 0, 0, 1));
                let at = POINT {
                    x: area.left,
                    y: area.top,
                };
                surface.present(hwnd, &pixels, at);
            }
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
    }
}

/// The corner `hwnd` sits in, and whether it has fired this visit.
fn corner_of(hwnd: HWND) -> Option<(usize, bool)> {
    WINDOWS.with_borrow(|w| {
        w.iter()
            .find(|c| c.hwnd == hwnd)
            .map(|c| (c.index, c.fired))
    })
}

fn set_fired(hwnd: HWND, fired: bool) {
    WINDOWS.with(|w| {
        if let Ok(mut w) = w.try_borrow_mut()
            && let Some(corner) = w.iter_mut().find(|c| c.hwnd == hwnd)
        {
            corner.fired = fired;
        }
    });
}

fn button_held() -> bool {
    [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON]
        .iter()
        .any(|key| unsafe { GetAsyncKeyState(key.0 as i32) } as u16 & 0x8000 != 0)
}

unsafe extern "system" fn corner_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let Some((index, fired)) = corner_of(hwnd) else {
        return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) };
    };
    match message {
        WM_MOUSEMOVE => {
            if !fired {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                unsafe {
                    let _ = TrackMouseEvent(&mut track);
                    SetTimer(Some(hwnd), 1, DWELL_MS, None);
                }
            }
            LRESULT(0)
        }
        WM_TIMER => {
            unsafe {
                let _ = KillTimer(Some(hwnd), 1);
            }
            let mut cursor = POINT::default();
            let _ = unsafe { GetCursorPos(&mut cursor) };
            let mut place = RECT::default();
            let _ =
                unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd, &mut place) };
            let still_there = cursor.x >= place.left
                && cursor.x < place.right
                && cursor.y >= place.top
                && cursor.y < place.bottom;
            // Dragging something into a corner isn't asking for it.
            if still_there && !button_held() && !fired {
                set_fired(hwnd, true);
                if let Some((target, message)) = TARGET.get() {
                    unsafe {
                        let _ = PostMessageW(Some(target), message, WPARAM(index), LPARAM(0));
                    }
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            set_fired(hwnd, false);
            unsafe {
                let _ = KillTimer(Some(hwnd), 1);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn every_action_reads_back_from_its_key() {
        for action in Action::ALL {
            assert_eq!(Action::from_key(action.key()), Some(action));
        }
        assert_eq!(Action::from_key("bogus"), None);
    }

    #[test]
    fn corners_next_to_another_screen_become_strips_along_the_edge() {
        // A landscape screen with a taller portrait one to its left, overlapping it top to
        // bottom: the main screen's left corners lead onto the other screen.
        let main = rect(0, 0, 1920, 1080);
        let left = rect(-1080, -674, 0, 1246);
        let screens = [main, left];
        assert_eq!(zone(&main, 0, &screens), Some(rect(0, 0, STRIP, 1)));
        assert_eq!(zone(&main, 2, &screens), Some(rect(0, 1079, STRIP, 1080)));
        assert_eq!(zone(&main, 1, &screens), Some(rect(1919, 0, 1920, 1)));
        assert_eq!(zone(&main, 3, &screens), Some(rect(1919, 1079, 1920, 1080)));
        // Alone, every corner is its own pixel.
        assert_eq!(zone(&main, 2, &[main]), Some(rect(0, 1079, 1, 1080)));
        // A screen directly below: the bottom-left corner's strip runs up the left edge.
        let below = rect(0, 1080, 1920, 2160);
        assert_eq!(
            zone(&main, 2, &[main, below]),
            Some(rect(0, 1080 - STRIP, 1, 1080))
        );
    }
}
