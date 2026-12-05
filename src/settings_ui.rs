//! Limani's settings window, after macOS's System Settings › Desktop & Dock: grouped rounded
//! panels on a dark window, with sliders and switches that change the dock as they move.

use std::cell::RefCell;
use std::time::Instant;

use tiny_skia::{Color, FillRule, Paint, Pixmap, PixmapPaint, Rect, Stroke, Transform};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CAPTION_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, ClientToScreen, DIB_RGB_COLORS, EndPaint,
    InvalidateRect, PAINTSTRUCT, SetDIBitsToDevice,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetClientRect, IDC_ARROW, IsIconic, LoadCursorW,
    RegisterClassExW, SW_RESTORE, SW_SHOWNORMAL, SetForegroundWindow, ShowWindow, WINDOW_EX_STYLE,
    WM_ACTIVATE, WM_DESTROY, WM_ERASEBKGND, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_PAINT, WM_SHOWWINDOW, WM_SIZE, WNDCLASSEXW, WS_CAPTION, WS_MINIMIZEBOX,
    WS_OVERLAPPED, WS_SYSMENU,
};
use windows::Win32::UI::WindowsAndMessaging::{SM_CXICON, SM_CXSMICON};
use windows::core::w;

use crate::corners::Action;
use crate::render::rounded_rect;
use crate::settings::{DELAY_RANGE, Feature, Features, MAGNIFY_RANGE, SIZE_RANGE, SLIDE_RANGE};
use crate::text;

/// What the window shows and changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Values {
    pub icon_size: f32,
    pub reveal_delay: f32,
    pub reveal_seconds: f32,
    pub magnify: bool,
    pub magnification: f32,
    pub dock_hides: bool,
    pub hide_menu_bar: bool,
    pub hide_over_maximized: bool,
    pub start_at_login: bool,
    pub win_key: crate::settings::WinTap,
    pub features: Features,
    pub corners: [Action; 4],
    pub downloads_view: crate::stack::View,
}

/// How the window reaches the dock.
pub struct Host {
    pub read: fn() -> Values,
    /// Applies the values; `done` is false while a slider is still being dragged, so the
    /// dock can follow along without saving each step.
    pub apply: fn(&Values, done: bool),
}

#[derive(Clone, Copy, PartialEq)]
enum Control {
    Size,
    Magnify,
    Amount,
    DockHides,
    BarHides,
    MaximizedHides,
    Login,
    WinKey,
    /// A feature's on/off switch.
    Feature(Feature),
    /// What a hot corner does, chosen from a menu; its place in `corners::NAMES`.
    Corner(usize),
    /// How the Downloads stack opens, chosen from a menu.
    DownloadsView,
    /// How long the pointer waits at the edge before a hidden Dock comes.
    RevealDelay,
    /// How long a hidden Dock takes to slide in.
    RevealSpeed,
}

impl Control {
    fn is_slider(self) -> bool {
        matches!(
            self,
            Control::Size | Control::Amount | Control::RevealDelay | Control::RevealSpeed
        )
    }
}

struct Row {
    control: Control,
    label: &'static str,
    caption: Option<&'static str>,
    /// The words at either end of a slider.
    ends: Option<(&'static str, &'static str)>,
}

const GROUPS: [(&str, &[Row]); 7] = [
    (
        "Dock",
        &[
            Row {
                control: Control::Size,
                label: "Size",
                caption: None,
                ends: Some(("Small", "Large")),
            },
            Row {
                control: Control::Magnify,
                label: "Magnification",
                caption: None,
                ends: None,
            },
            Row {
                control: Control::Amount,
                label: "Amount",
                caption: None,
                ends: Some(("Small", "Large")),
            },
            Row {
                control: Control::DockHides,
                label: "Automatically hide and show the Dock",
                caption: None,
                ends: None,
            },
            Row {
                control: Control::MaximizedHides,
                label: "Hide the Dock and menu bar over maximized apps",
                caption: Some("The app fills the screen; they come back at the screen's edge."),
                ends: None,
            },
            Row {
                control: Control::RevealDelay,
                label: "Delay",
                caption: None,
                ends: Some(("None", "1 second")),
            },
            Row {
                control: Control::RevealSpeed,
                label: "Slide",
                caption: None,
                ends: Some(("Fast", "Slow")),
            },
            Row {
                control: Control::Feature(Feature::ShowIndicators),
                label: "Show indicators for open apps",
                caption: None,
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::FadeMinimized),
                label: "Fade the icons of minimized apps",
                caption: Some("When all of an app's windows are minimized."),
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::ShowNames),
                label: "Show app names on hover",
                caption: None,
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::ShowPreviews),
                label: "Show window previews on hover",
                caption: None,
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::MinimizedTiles),
                label: "Minimized windows get their own tiles",
                caption: Some("Past the divider, showing the window. Off: into the app's icon."),
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::ScrollPreviews),
                label: "Scroll on an icon to see its windows",
                caption: Some("Up shows them at once; down puts them away."),
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::LaunchBounce),
                label: "Animate opening apps",
                caption: None,
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::AttentionBounce),
                label: "Bounce apps that need your attention",
                caption: Some("Until you switch to them, where the taskbar would flash them."),
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::MinimizeAnimation),
                label: "Animate minimizing into the Dock",
                caption: None,
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::Genie),
                label: "Use the genie effect",
                caption: Some("The window pours into its icon. Off, it shrinks instead."),
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::TitleBarGenie),
                label: "Genie from the title bar too",
                caption: Some("However a window is minimized. Turns Windows' own animation off."),
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::Rearrange),
                label: "Rearrange icons by dragging",
                caption: Some("Drag one off the Dock to remove it."),
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::DividerResize),
                label: "Resize by dragging the divider",
                caption: Some("Drag a divider in the Dock up or down."),
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::DockSpacers),
                label: "Show spacers",
                caption: Some("Add one from an app's menu: Options, Add Spacer After."),
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::ModifierClicks),
                label: "Ctrl and Alt clicks on icons",
                caption: Some("Ctrl shows in Explorer; Alt hides the app you were in."),
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::AllApps),
                label: "Show Apps",
                caption: Some("Every installed app, by category, A to Z. Type to search."),
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::ShowDownloads),
                label: "Show the Downloads stack",
                caption: None,
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::FolderStacks),
                label: "Show added folders",
                caption: Some("Add one from the Downloads menu: Add Folder to Dock."),
                ends: None,
            },
            Row {
                control: Control::DownloadsView,
                label: "Open stacks as",
                caption: Some("Fan rises from the icon; Grid shows previews."),
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::ShowRecycleBin),
                label: "Show the Recycle Bin",
                caption: None,
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::RecentApps),
                label: "Show recent apps in the Dock",
                caption: Some("Up to three apps you closed stay past the divider."),
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::FollowPointer),
                label: "Move the Dock to the screen with the pointer",
                caption: Some("With more than one screen, at the bottom edge of another."),
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::NumberHotkeys),
                label: "Open Dock apps with Win+1 to 9 and Win+0",
                caption: None,
                ends: None,
            },
        ],
    ),
    (
        "Menu Bar",
        &[
            Row {
                control: Control::Feature(Feature::ShowMenuBar),
                label: "Show the menu bar",
                caption: None,
                ends: None,
            },
            Row {
                control: Control::BarHides,
                label: "Automatically hide and show the menu bar",
                caption: Some(
                    "Always on the desktop; over apps, when the pointer reaches the top.",
                ),
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::MenuBarStatus),
                label: "Show network, volume and battery",
                caption: None,
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::MenuBarTray),
                label: "Show apps' tray icons",
                caption: None,
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::MenuBarDate),
                label: "Show the date",
                caption: None,
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::ClockWeekday),
                label: "Show the day of the week",
                caption: None,
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::ClockSeconds),
                label: "Show seconds",
                caption: None,
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::Clock24Hour),
                label: "Use a 24-hour clock",
                caption: Some("Off follows Windows' own time format."),
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::NowPlaying),
                label: "Show Now Playing",
                caption: Some("What's playing, with play, pause and skip."),
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::PrivacyDots),
                label: "Show microphone and camera dots",
                caption: Some("Orange while an app uses the mic, green for the camera."),
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::MenuBarLanguage),
                label: "Show the keyboard language",
                caption: Some("Click it to switch languages, as the input menu on macOS."),
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::NotificationCenter),
                label: "Clicking the clock opens Notification Center",
                caption: Some("Notifications and a calendar, as on macOS. Off: Windows' own."),
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::ControlCenter),
                label: "Show Control Center",
                caption: Some("Wi-Fi, Bluetooth, brightness, sound and what's playing."),
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::MenuIcons),
                label: "Show icons in the system menu",
                caption: Some("A small icon beside each item, as on macOS."),
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::AboutWindow),
                label: "About This PC opens Limani's own window",
                caption: Some("As About This Mac. Off, it opens Windows' About page."),
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::RecentItems),
                label: "Show Recent Items in the system menu",
                caption: Some("The apps and documents you opened lately."),
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::PowerCountdown),
                label: "Shut down automatically if left unanswered",
                caption: Some("Restart, Shut Down and Log Out go ahead after 60 seconds."),
                ends: None,
            },
        ],
    ),
    (
        "Spotlight",
        &[
            Row {
                control: Control::Feature(Feature::SpotlightWinS),
                label: "Open Spotlight with Win+S",
                caption: None,
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::SpotlightRunAsAdmin),
                label: "Run as administrator with Ctrl+Shift",
                caption: Some("Ctrl+Shift+Enter, Ctrl+Shift+click, or right-click a result."),
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::ClipboardHistory),
                label: "Clipboard history with Ctrl+4",
                caption: Some("Text you copy, in memory only. Passwords are never kept."),
                ends: None,
            },
            Row {
                control: Control::WinKey,
                label: "The Windows key opens",
                caption: Some("A tap of the key alone. Ctrl+Esc still opens Start."),
                ends: None,
            },
        ],
    ),
    (
        "App Switcher",
        &[Row {
            control: Control::Feature(Feature::AppSwitcher),
            label: "Switch apps with Alt+Tab, as Cmd-Tab",
            caption: Some(
                "One icon per app. Q quits, H hides. Full-screen games keep Windows' own.",
            ),
            ends: None,
        }],
    ),
    (
        "Shortcuts",
        &[
            Row {
                control: Control::Feature(Feature::CycleWindows),
                label: "Cycle an app's windows with Alt+`",
                caption: Some(
                    "As Cmd+` on macOS. Shift goes back. Full-screen games keep the keys.",
                ),
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::ForceQuitWindow),
                label: "Force Quit window with Ctrl+Alt+Esc",
                caption: Some("As Cmd+Option+Esc. Also in the system menu."),
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::HideShortcuts),
                label: "Hide apps with Win+H",
                caption: Some(
                    "Win+Alt+H hides the others, as Cmd+Option+H. Replaces voice typing's Win+H.",
                ),
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::QuickLook),
                label: "Quick Look (Space in File Explorer)",
                caption: Some("Previews the selected file. Never while typing a name."),
                ends: None,
            },
            Row {
                control: Control::Feature(Feature::Screenshots),
                label: "Screenshots with Win+Shift+3, 4 and 5",
                caption: Some(
                    "Screen, part (Space: window) and toolbar. Add Ctrl to copy instead of saving.",
                ),
                ends: None,
            },
        ],
    ),
    (
        "Hot Corners",
        &[
            Row {
                control: Control::Feature(Feature::HotCorners),
                label: "Hot corners",
                caption: Some("Push the pointer into a corner of the main screen."),
                ends: None,
            },
            Row {
                control: Control::Corner(0),
                label: "Top left",
                caption: None,
                ends: None,
            },
            Row {
                control: Control::Corner(1),
                label: "Top right",
                caption: None,
                ends: None,
            },
            Row {
                control: Control::Corner(2),
                label: "Bottom left",
                caption: None,
                ends: None,
            },
            Row {
                control: Control::Corner(3),
                label: "Bottom right",
                caption: None,
                ends: None,
            },
        ],
    ),
    (
        "General",
        &[Row {
            control: Control::Login,
            label: "Open Limani at login",
            caption: None,
            ends: None,
        }],
    ),
];

/// Window width at 100% scaling.
const WIDTH: f32 = 560.0;

struct Window {
    hwnd: HWND,
    scale: f32,
    host: Host,
    values: Values,
    /// The slider being dragged.
    dragging: Option<Control>,
    last_live: Instant,
    /// How far the content is scrolled down, in pixels, when it's taller than the window.
    scroll: f32,
    /// A hot corner's button was pressed: its menu opens once the window isn't borrowed,
    /// below this point on screen.
    choice_menu: Option<(Control, POINT)>,
}

/// Where a row and its control are, in pixels within the window.
struct Placed {
    control: Control,
    row: Rect,
    /// A slider's track or a switch.
    target: Rect,
}

thread_local! {
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
}

/// Opens the settings window, or brings it forward if it's open.
/// Shows `values` in the window if it's open, after the settings changed elsewhere (the file
/// was edited, or the Dock was resized by its divider).
pub fn show_values(values: Values) {
    WINDOW.with(|w| {
        if let Ok(mut w) = w.try_borrow_mut()
            && let Some(w) = w.as_mut()
            && w.values != values
        {
            w.values = values;
            w.redraw();
        }
    });
}

pub fn open(host: Host) {
    let open = WINDOW.with_borrow(|w| w.as_ref().map(|w| w.hwnd));
    if let Some(hwnd) = open {
        unsafe {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(hwnd);
        }
        return;
    }
    register_class();
    let dpi = unsafe { GetDpiForSystem() };
    let scale = dpi as f32 / 96.0;
    // Taller than the screen allows, the content scrolls.
    let screen = crate::shell::primary_screen().work;
    let height = content_height(scale).min(((screen.bottom - screen.top) as f32 * 0.85) as i32);
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
    let mut frame = RECT {
        left: 0,
        top: 0,
        right: (WIDTH * scale).round() as i32,
        bottom: height,
    };
    unsafe {
        let _ = AdjustWindowRectExForDpi(&mut frame, style, false, WINDOW_EX_STYLE(0), dpi);
    }
    let (width, height) = (frame.right - frame.left, frame.bottom - frame.top);
    let x = screen.left + (screen.right - screen.left - width) / 2;
    let y = screen.top + (screen.bottom - screen.top - height) / 3;
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("LimaniSettings"),
            w!("Limani Settings"),
            style,
            x,
            y,
            width,
            height,
            None,
            None,
            GetModuleHandleW(None).ok().map(Into::into),
            None,
        )
    }) else {
        return;
    };
    unsafe {
        // A dark title bar the same colour as the window, as in macOS's dark mode.
        let dark = windows::core::BOOL::from(true);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const dark).cast(),
            size_of_val(&dark) as u32,
        );
        let caption = COLORREF(u32::from_le_bytes([
            BACKGROUND.0,
            BACKGROUND.1,
            BACKGROUND.2,
            0,
        ]));
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CAPTION_COLOR,
            (&raw const caption).cast(),
            size_of_val(&caption) as u32,
        );
    }
    let values = (host.read)();
    WINDOW.with_borrow_mut(|w| {
        *w = Some(Window {
            hwnd,
            scale,
            host,
            values,
            dragging: None,
            last_live: Instant::now(),
            scroll: 0.0,
            choice_menu: None,
        })
    });
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(hwnd);
    }
}

const BACKGROUND: (u8, u8, u8) = (30, 30, 32);
const PANEL: (u8, u8, u8) = (44, 44, 47);
const BLUE: (u8, u8, u8) = (10, 132, 255);
const TRACK: (u8, u8, u8) = (72, 72, 76);

/// How tall the window's content is, in pixels.
fn content_height(scale: f32) -> i32 {
    let (rows, bottom) = layout(scale);
    let _ = rows;
    bottom.round() as i32
}

fn row_height(row: &Row) -> f32 {
    if row.ends.is_some() {
        58.0
    } else if row.caption.is_some() {
        58.0
    } else {
        44.0
    }
}

/// Places every row and control; returns them and the bottom of the content.
fn layout(scale: f32) -> (Vec<Placed>, f32) {
    let s = scale;
    let margin = 20.0 * s;
    let width = WIDTH * s;
    let mut y = 64.0 * s;
    let mut placed = Vec::new();
    for (_, rows) in GROUPS {
        y += 26.0 * s; // the group's heading
        for row in rows {
            let h = row_height(row) * s;
            let rect = Rect::from_xywh(margin, y, width - 2.0 * margin, h).unwrap();
            let right = rect.right() - 16.0 * s;
            let target = if row.control.is_slider() {
                Rect::from_ltrb(margin + 190.0 * s, y + 12.0 * s, right, y + 32.0 * s)
            } else if matches!(
                row.control,
                Control::Corner(_) | Control::DownloadsView | Control::WinKey
            ) {
                Rect::from_xywh(
                    right - 190.0 * s,
                    y + h / 2.0 - 12.0 * s,
                    190.0 * s,
                    24.0 * s,
                )
            } else {
                Rect::from_xywh(right - 40.0 * s, y + h / 2.0 - 12.0 * s, 40.0 * s, 24.0 * s)
            }
            .unwrap();
            placed.push(Placed {
                control: row.control,
                row: rect,
                target,
            });
            y += h;
        }
        y += 18.0 * s;
    }
    (placed, y + 4.0 * s)
}

impl Window {
    fn enabled(&self, control: Control) -> bool {
        let bar = self.values.features.has(Feature::ShowMenuBar);
        match control {
            Control::Amount => self.values.magnify,
            Control::Feature(Feature::Genie) => {
                self.values.features.has(Feature::MinimizeAnimation)
            }
            Control::Feature(Feature::TitleBarGenie) => {
                self.values.features.has(Feature::MinimizeAnimation)
                    && self.values.features.has(Feature::Genie)
            }
            Control::BarHides
            | Control::Feature(
                Feature::MenuBarStatus
                | Feature::MenuBarTray
                | Feature::MenuBarDate
                | Feature::ClockSeconds
                | Feature::Clock24Hour
                | Feature::NowPlaying
                | Feature::PrivacyDots
                | Feature::MenuBarLanguage
                | Feature::ControlCenter
                | Feature::MenuIcons
                | Feature::RecentItems
                | Feature::AboutWindow
                | Feature::NotificationCenter,
            ) => bar,
            Control::Feature(Feature::ClockWeekday) => {
                bar && self.values.features.has(Feature::MenuBarDate)
            }
            Control::RevealDelay | Control::RevealSpeed => {
                self.values.dock_hides || self.values.hide_over_maximized
            }
            Control::DownloadsView => {
                let f = &self.values.features;
                f.has(Feature::ShowDownloads) || f.has(Feature::FolderStacks)
            }
            Control::Corner(_) => self.values.features.has(Feature::HotCorners),
            _ => true,
        }
    }

    /// A slider's value as a fraction of its range, and back.
    fn fraction(&self, control: Control) -> f32 {
        let (value, (low, high)) = match control {
            Control::Size => (self.values.icon_size, SIZE_RANGE),
            Control::RevealDelay => (self.values.reveal_delay, DELAY_RANGE),
            Control::RevealSpeed => (self.values.reveal_seconds, SLIDE_RANGE),
            _ => (self.values.magnification, MAGNIFY_RANGE),
        };
        ((value - low) / (high - low)).clamp(0.0, 1.0)
    }

    fn set_fraction(&mut self, control: Control, fraction: f32) {
        let fraction = fraction.clamp(0.0, 1.0);
        match control {
            Control::Size => {
                let (low, high) = SIZE_RANGE;
                self.values.icon_size = (low + (high - low) * fraction).round();
            }
            // To the nearest twentieth of a second.
            Control::RevealDelay => {
                let (low, high) = DELAY_RANGE;
                self.values.reveal_delay = ((low + (high - low) * fraction) * 20.0).round() / 20.0;
            }
            Control::RevealSpeed => {
                let (low, high) = SLIDE_RANGE;
                self.values.reveal_seconds =
                    ((low + (high - low) * fraction) * 20.0).round() / 20.0;
            }
            _ => {
                let (low, high) = MAGNIFY_RANGE;
                self.values.magnification =
                    ((low + (high - low) * fraction) * 100.0).round() / 100.0;
            }
        }
    }

    fn switched_on(&self, control: Control) -> bool {
        match control {
            Control::Magnify => self.values.magnify,
            Control::DockHides => self.values.dock_hides,
            Control::BarHides => self.values.hide_menu_bar,
            Control::MaximizedHides => self.values.hide_over_maximized,
            Control::Login => self.values.start_at_login,
            Control::Feature(feature) => self.values.features.has(feature),
            _ => false,
        }
    }

    fn flip(&mut self, control: Control) {
        let v = &mut self.values;
        match control {
            Control::Magnify => v.magnify = !v.magnify,
            Control::DockHides => v.dock_hides = !v.dock_hides,
            Control::BarHides => v.hide_menu_bar = !v.hide_menu_bar,
            Control::MaximizedHides => v.hide_over_maximized = !v.hide_over_maximized,
            Control::Login => v.start_at_login = !v.start_at_login,
            Control::Feature(feature) => v.features.set(feature, !v.features.has(feature)),
            _ => {}
        }
    }

    /// The pointer went down at `(x, y)`. Returns values to apply, and whether they're final.
    fn press(&mut self, x: f32, y: f32) -> Option<(Values, bool)> {
        let y = y + self.scroll;
        let (placed, _) = layout(self.scale);
        let hit = placed.iter().find(|p| {
            let grow = 6.0 * self.scale;
            x >= p.target.left() - grow
                && x <= p.target.right() + grow
                && y >= p.target.top() - grow
                && y <= p.target.bottom() + grow
        })?;
        if !self.enabled(hit.control) {
            return None;
        }
        if matches!(
            hit.control,
            Control::Corner(_) | Control::DownloadsView | Control::WinKey
        ) {
            let mut below = POINT {
                x: hit.target.left().round() as i32,
                y: (hit.target.bottom() - self.scroll).round() as i32 + 4,
            };
            unsafe {
                let _ = ClientToScreen(self.hwnd, &mut below);
            }
            self.choice_menu = Some((hit.control, below));
            return None;
        }
        if hit.control.is_slider() {
            self.dragging = Some(hit.control);
            unsafe { SetCapture(self.hwnd) };
            return self.drag(x);
        }
        self.flip(hit.control);
        self.redraw();
        Some((self.values, true))
    }

    /// The dragged slider follows the pointer to `x`.
    fn drag(&mut self, x: f32) -> Option<(Values, bool)> {
        let control = self.dragging?;
        let (placed, _) = layout(self.scale);
        let track = placed.iter().find(|p| p.control == control)?.target;
        let before = self.values;
        self.set_fraction(control, (x - track.left()) / track.width());
        if self.values == before {
            return None;
        }
        self.redraw();
        // The dock rebuilds its icons for each size: follow along a few times a second.
        if self.last_live.elapsed().as_millis() < 60 {
            return None;
        }
        self.last_live = Instant::now();
        Some((self.values, false))
    }

    fn release(&mut self) -> Option<(Values, bool)> {
        self.dragging.take()?;
        unsafe {
            let _ = ReleaseCapture();
        }
        Some((self.values, true))
    }

    fn redraw(&self) {
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn draw(&self) -> Option<Pixmap> {
        let s = self.scale;
        let (placed, bottom) = layout(s);
        let mut canvas = Pixmap::new((WIDTH * s).round() as u32, bottom.round() as u32)?;
        let rgb = |(r, g, b): (u8, u8, u8)| Color::from_rgba8(r, g, b, 255);
        canvas.fill(rgb(BACKGROUND));
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        let id = Transform::identity();
        let label = |size: f32, bold: bool| text::Style {
            size: size * s,
            bold,
        };
        let write = |canvas: &mut Pixmap,
                     text: &str,
                     style: &text::Style,
                     x: f32,
                     mid: f32,
                     opacity: f32| {
            if let Some((glyphs, _)) = text::render(text, style, (420.0 * s) as u32) {
                canvas.draw_pixmap(
                    x.round() as i32,
                    (mid - glyphs.height() as f32 / 2.0).round() as i32,
                    glyphs.as_ref(),
                    &PixmapPaint {
                        opacity,
                        ..PixmapPaint::default()
                    },
                    Transform::identity(),
                    None,
                );
            }
        };
        let margin = 20.0 * s;
        write(
            &mut canvas,
            "Desktop & Dock",
            &label(20.0, true),
            margin,
            34.0 * s,
            1.0,
        );

        let mut index = 0;
        for (heading, rows) in GROUPS {
            let first = &placed[index];
            let last = &placed[index + rows.len() - 1];
            write(
                &mut canvas,
                heading,
                &label(13.0, true),
                margin + 4.0 * s,
                first.row.top() - 13.0 * s,
                0.6,
            );
            // The group's panel, with a hairline between its rows.
            if let Some(panel) = rounded_rect(
                first.row.left(),
                first.row.top(),
                first.row.width(),
                last.row.bottom() - first.row.top(),
                10.0 * s,
            ) {
                paint.set_color(rgb(PANEL));
                canvas.fill_path(&panel, &paint, FillRule::Winding, id, None);
                paint.set_color(Color::from_rgba8(255, 255, 255, 18));
                canvas.stroke_path(&panel, &paint, &Stroke::default(), id, None);
            }
            for (i, row) in rows.iter().enumerate() {
                let p = &placed[index + i];
                if i > 0 {
                    if let Some(rule) = Rect::from_xywh(
                        p.row.left() + 14.0 * s,
                        p.row.top(),
                        p.row.width() - 28.0 * s,
                        1.0,
                    ) {
                        paint.set_color(Color::from_rgba8(255, 255, 255, 20));
                        canvas.fill_rect(rule, &paint, id, None);
                    }
                }
                let enabled = self.enabled(row.control);
                let dim = if enabled { 1.0 } else { 0.4 };
                let x = p.row.left() + 14.0 * s;
                let mid = if row.control.is_slider() {
                    (p.target.top() + p.target.bottom()) / 2.0
                } else if row.caption.is_some() {
                    p.row.top() + 20.0 * s
                } else {
                    (p.row.top() + p.row.bottom()) / 2.0
                };
                write(&mut canvas, row.label, &label(13.0, false), x, mid, dim);
                if let Some(caption) = row.caption {
                    write(
                        &mut canvas,
                        caption,
                        &label(11.0, false),
                        x,
                        mid + 18.0 * s,
                        0.55,
                    );
                }
                if row.control.is_slider() {
                    self.draw_slider(&mut canvas, p.target, self.fraction(row.control), dim);
                    if let Some((low, high)) = row.ends {
                        let small = label(11.0, false);
                        let y = p.target.bottom() + 8.0 * s;
                        write(&mut canvas, low, &small, p.target.left(), y, 0.55 * dim);
                        if let Some((_, used)) = text::render(high, &small, (200.0 * s) as u32) {
                            write(
                                &mut canvas,
                                high,
                                &small,
                                p.target.right() - used as f32,
                                y,
                                0.55 * dim,
                            );
                        }
                    }
                } else if let Control::Corner(corner) = row.control {
                    let label = self.values.corners[corner].label();
                    self.draw_choice(&mut canvas, p.target, label, dim);
                } else if row.control == Control::DownloadsView {
                    let label = self.values.downloads_view.label();
                    self.draw_choice(&mut canvas, p.target, label, dim);
                } else if row.control == Control::WinKey {
                    let label = self.values.win_key.label();
                    self.draw_choice(&mut canvas, p.target, label, dim);
                } else {
                    self.draw_switch(&mut canvas, p.target, self.switched_on(row.control), dim);
                }
            }
            index += rows.len();
        }
        Some(canvas)
    }

    fn draw_slider(&self, canvas: &mut Pixmap, area: Rect, fraction: f32, opacity: f32) {
        let s = self.scale;
        let mid = (area.top() + area.bottom()) / 2.0;
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        let id = Transform::identity();
        let alpha = (opacity * 255.0) as u8;
        let x = area.left() + area.width() * fraction;
        let bar = |canvas: &mut Pixmap, left: f32, right: f32, color: (u8, u8, u8)| {
            if let Some(track) = rounded_rect(
                left,
                mid - 2.0 * s,
                (right - left).max(0.1),
                4.0 * s,
                2.0 * s,
            ) {
                let mut paint = Paint {
                    anti_alias: true,
                    ..Paint::default()
                };
                paint.set_color(Color::from_rgba8(color.0, color.1, color.2, alpha));
                canvas.fill_path(
                    &track,
                    &paint,
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        };
        bar(canvas, area.left(), area.right(), TRACK);
        bar(canvas, area.left(), x, BLUE);
        // The knob: white, with a faint shadow.
        let r = 10.0 * s;
        for (grow, a) in [(1.5 * s, 50u8), (0.0, 255)] {
            if let Some(knob) = tiny_skia::PathBuilder::from_circle(
                x,
                mid + if a == 255 { 0.0 } else { 1.0 * s },
                r + grow,
            ) {
                paint.set_color(if a == 255 {
                    Color::from_rgba8(255, 255, 255, alpha)
                } else {
                    Color::from_rgba8(0, 0, 0, (a as f32 * opacity) as u8)
                });
                canvas.fill_path(&knob, &paint, FillRule::Winding, id, None);
            }
        }
    }

    fn draw_switch(&self, canvas: &mut Pixmap, area: Rect, on: bool, opacity: f32) {
        let s = self.scale;
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        let id = Transform::identity();
        if let Some(pill) = rounded_rect(
            area.left(),
            area.top(),
            area.width(),
            area.height(),
            area.height() / 2.0,
        ) {
            let (r, g, b) = if on { BLUE } else { TRACK };
            paint.set_color(Color::from_rgba8(r, g, b, (opacity * 255.0) as u8));
            canvas.fill_path(&pill, &paint, FillRule::Winding, id, None);
        }
        let r = area.height() / 2.0 - 2.0 * s;
        let cx = if on {
            area.right() - 2.0 * s - r
        } else {
            area.left() + 2.0 * s + r
        };
        if let Some(knob) =
            tiny_skia::PathBuilder::from_circle(cx, (area.top() + area.bottom()) / 2.0, r)
        {
            paint.set_color(Color::from_rgba8(255, 255, 255, (opacity * 255.0) as u8));
            canvas.fill_path(&knob, &paint, FillRule::Winding, id, None);
        }
    }

    /// A pop-up button showing `text`, with a chevron, as macOS draws menus to choose from.
    fn draw_choice(&self, canvas: &mut Pixmap, area: Rect, text: &str, opacity: f32) {
        let s = self.scale;
        let alpha = (opacity * 255.0) as u8;
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        if let Some(button) = rounded_rect(
            area.left(),
            area.top(),
            area.width(),
            area.height(),
            6.0 * s,
        ) {
            paint.set_color(Color::from_rgba8(TRACK.0, TRACK.1, TRACK.2, alpha));
            canvas.fill_path(
                &button,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
        let style = text::Style {
            size: 13.0 * s,
            bold: false,
        };
        if let Some((glyphs, _)) = text::render(text, &style, (area.width() - 34.0 * s) as u32) {
            let mid = (area.top() + area.bottom()) / 2.0;
            canvas.draw_pixmap(
                (area.left() + 10.0 * s).round() as i32,
                (mid - glyphs.height() as f32 / 2.0).round() as i32,
                glyphs.as_ref(),
                &PixmapPaint {
                    opacity,
                    ..PixmapPaint::default()
                },
                Transform::identity(),
                None,
            );
        }
        // A small chevron pointing down.
        let (cx, cy) = (area.right() - 14.0 * s, (area.top() + area.bottom()) / 2.0);
        let mut chevron = tiny_skia::PathBuilder::new();
        chevron.move_to(cx - 4.0 * s, cy - 2.0 * s);
        chevron.line_to(cx, cy + 2.0 * s);
        chevron.line_to(cx + 4.0 * s, cy - 2.0 * s);
        if let Some(chevron) = chevron.finish() {
            paint.set_color(Color::from_rgba8(255, 255, 255, (opacity * 200.0) as u8));
            let stroke = Stroke {
                width: 1.5 * s,
                line_cap: tiny_skia::LineCap::Round,
                line_join: tiny_skia::LineJoin::Round,
                ..Stroke::default()
            };
            canvas.stroke_path(&chevron, &paint, &stroke, Transform::identity(), None);
        }
    }

    /// The window's inside height, in pixels.
    fn view_height(&self) -> f32 {
        let mut client = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut client);
        }
        (client.bottom - client.top) as f32
    }

    /// Scrolls by `lines` wheel notches (positive is down), within the content.
    fn scroll_by(&mut self, lines: f32) {
        let (_, bottom) = layout(self.scale);
        let most = (bottom - self.view_height()).max(0.0);
        let scroll = (self.scroll + lines * 60.0 * self.scale).clamp(0.0, most);
        if scroll != self.scroll {
            self.scroll = scroll;
            self.redraw();
        }
    }

    fn paint(&self) {
        let hwnd = self.hwnd;
        let mut ps = PAINTSTRUCT::default();
        let dc = unsafe { BeginPaint(hwnd, &mut ps) };
        if let Some(mut canvas) = self.draw() {
            let view = (self.view_height().round() as u32).clamp(1, canvas.height());
            let top = (self.scroll.round() as u32).min(canvas.height() - view);
            if view < canvas.height() {
                // A thin scroll bar, as macOS shows while there's more to see.
                let s = self.scale;
                let total = canvas.height() as f32;
                let length = view as f32 * view as f32 / total;
                let at = top as f32 + view as f32 * top as f32 / total;
                if let Some(bar) = rounded_rect(
                    canvas.width() as f32 - 8.0 * s,
                    at + 2.0 * s,
                    4.0 * s,
                    length - 4.0 * s,
                    2.0 * s,
                ) {
                    let mut paint = Paint {
                        anti_alias: true,
                        ..Paint::default()
                    };
                    paint.set_color(Color::from_rgba8(255, 255, 255, 70));
                    canvas.fill_path(&bar, &paint, FillRule::Winding, Transform::identity(), None);
                }
            }
            let row = canvas.width() as usize * 4;
            let canvas_height = view;
            // Windows wants blue, green, red; the picture is opaque, so no alpha to undo.
            let mut bits = canvas.data()[top as usize * row..(top + view) as usize * row].to_vec();
            for pixel in bits.chunks_exact_mut(4) {
                pixel.swap(0, 2);
            }
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: canvas.width() as i32,
                    biHeight: -(canvas_height as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            unsafe {
                SetDIBitsToDevice(
                    dc,
                    0,
                    0,
                    canvas.width(),
                    canvas_height,
                    0,
                    0,
                    0,
                    canvas_height,
                    bits.as_ptr().cast(),
                    &info,
                    DIB_RGB_COLORS,
                );
            }
        }
        unsafe {
            let _ = EndPaint(hwnd, &ps);
        }
    }
}

unsafe extern "system" fn settings_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let point = || {
        let x = (lparam.0 & 0xFFFF) as u16 as i16 as f32;
        let y = ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as f32;
        (x, y)
    };
    // Changes go to the dock once this window is no longer borrowed.
    let apply = |change: Option<Option<(Values, bool)>>, apply: Option<fn(&Values, bool)>| {
        if let (Some(Some((values, done))), Some(apply)) = (change, apply) {
            apply(&values, done);
        }
    };
    let host = || WINDOW.with_borrow(|w| w.as_ref().map(|w| w.host.apply));
    match message {
        WM_PAINT => {
            WINDOW.with_borrow(|w| match w {
                Some(w) => w.paint(),
                None => unsafe {
                    let mut ps = PAINTSTRUCT::default();
                    BeginPaint(hwnd, &mut ps);
                    let _ = EndPaint(hwnd, &ps);
                },
            });
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_LBUTTONDOWN => {
            let (x, y) = point();
            let change = WINDOW.with_borrow_mut(|w| w.as_mut().map(|w| w.press(x, y)));
            apply(change, host());
            // A hot corner's menu runs its own message loop, so it opens with nothing borrowed.
            let pending = WINDOW.with_borrow_mut(|w| w.as_mut().and_then(|w| w.choice_menu.take()));
            let change = match pending {
                Some((Control::Corner(corner), below)) => choose_corner(hwnd, corner, below),
                Some((Control::DownloadsView, below)) => choose_downloads_view(hwnd, below),
                Some((Control::WinKey, below)) => choose_win_key(hwnd, below),
                _ => None,
            };
            if change.is_some() {
                apply(Some(change), host());
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, _) = point();
            let change = WINDOW.with_borrow_mut(|w| w.as_mut().map(|w| w.drag(x)));
            apply(change, host());
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let notches = -((wparam.0 >> 16) as u16 as i16 as f32) / 120.0;
            WINDOW.with_borrow_mut(|w| {
                if let Some(w) = w.as_mut() {
                    w.scroll_by(notches);
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let change = WINDOW.with_borrow_mut(|w| w.as_mut().map(|w| w.release()));
            apply(change, host());
            LRESULT(0)
        }
        WM_DESTROY => {
            WINDOW.with_borrow_mut(|w| *w = None);
            crate::running::own_window_changed();
            LRESULT(0)
        }
        // The dock shows this window under Limani's icon, and a click there minimizes it
        // while it's in front, so the dock needs to hear when it comes and goes.
        WM_ACTIVATE | WM_SIZE | WM_SHOWWINDOW => {
            crate::running::own_window_changed();
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

/// Shows the actions for hot corner `corner` in a menu below `below`; returns the values to
/// apply if one was chosen.
fn choose_corner(hwnd: HWND, corner: usize, below: POINT) -> Option<(Values, bool)> {
    let current = WINDOW.with_borrow(|w| w.as_ref().map(|w| w.values.corners[corner]))?;
    let mut menu = crate::menu::Menu::new();
    for (i, action) in Action::ALL.iter().enumerate() {
        menu.add(i + 1, action.label()).checked(*action == current);
        if *action == Action::Nothing {
            menu.separator();
        }
    }
    let chosen = crate::menu::show(
        hwnd,
        &menu,
        crate::menu::Anchor {
            point: below,
            align: crate::menu::Align::Left,
            edge: crate::menu::Edge::Top,
        },
    );
    let action = *Action::ALL.get(chosen.checked_sub(1)?)?;
    WINDOW.with_borrow_mut(|w| {
        let w = w.as_mut()?;
        w.values.corners[corner] = action;
        w.redraw();
        Some((w.values, true))
    })
}

fn choose_downloads_view(hwnd: HWND, below: POINT) -> Option<(Values, bool)> {
    use crate::stack::View;
    let current = WINDOW.with_borrow(|w| w.as_ref().map(|w| w.values.downloads_view))?;
    let mut menu = crate::menu::Menu::new();
    for (i, view) in View::ALL.iter().enumerate() {
        menu.add(i + 1, view.label()).checked(*view == current);
    }
    let chosen = crate::menu::show(
        hwnd,
        &menu,
        crate::menu::Anchor {
            point: below,
            align: crate::menu::Align::Left,
            edge: crate::menu::Edge::Top,
        },
    );
    let view = *View::ALL.get(chosen.checked_sub(1)?)?;
    WINDOW.with_borrow_mut(|w| {
        let w = w.as_mut()?;
        w.values.downloads_view = view;
        w.redraw();
        Some((w.values, true))
    })
}

fn choose_win_key(hwnd: HWND, below: POINT) -> Option<(Values, bool)> {
    use crate::settings::WinTap;
    let current = WINDOW.with_borrow(|w| w.as_ref().map(|w| w.values.win_key))?;
    let mut menu = crate::menu::Menu::new();
    for (i, tap) in WinTap::ALL.iter().enumerate() {
        menu.add(i + 1, tap.label()).checked(*tap == current);
    }
    let chosen = crate::menu::show(
        hwnd,
        &menu,
        crate::menu::Anchor {
            point: below,
            align: crate::menu::Align::Left,
            edge: crate::menu::Edge::Top,
        },
    );
    let tap = *WinTap::ALL.get(chosen.checked_sub(1)?)?;
    WINDOW.with_borrow_mut(|w| {
        let w = w.as_mut()?;
        w.values.win_key = tap;
        w.redraw();
        Some((w.values, true))
    })
}

/// Limani's own icon, built into the exe, at the size of system metric `size`.
fn app_icon(
    instance: windows::Win32::Foundation::HINSTANCE,
    size: windows::Win32::UI::WindowsAndMessaging::SYSTEM_METRICS_INDEX,
) -> windows::Win32::UI::WindowsAndMessaging::HICON {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, HICON, IMAGE_ICON, LR_DEFAULTCOLOR, LoadImageW,
    };
    let side = unsafe { GetSystemMetrics(size) };
    // Id 1 in limani.rc.
    let id = windows::core::PCWSTR(1 as *const u16);
    unsafe { LoadImageW(Some(instance), id, IMAGE_ICON, side, side, LR_DEFAULTCOLOR) }
        .map(|handle| HICON(handle.0))
        .unwrap_or_default()
}

fn register_class() {
    static REGISTER: std::sync::Once = std::sync::Once::new();
    REGISTER.call_once(|| unsafe {
        let Ok(instance) = GetModuleHandleW(None) else {
            return;
        };
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(settings_proc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hIcon: app_icon(instance.into(), SM_CXICON),
            hIconSm: app_icon(instance.into(), SM_CXSMICON),
            lpszClassName: w!("LimaniSettings"),
            ..Default::default()
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window() -> Window {
        Window {
            hwnd: HWND::default(),
            scale: 1.0,
            host: Host {
                read: || unreachable!(),
                apply: |_, _| {},
            },
            values: Values {
                icon_size: 40.0,
                reveal_delay: 0.0,
                reveal_seconds: 0.2,
                magnify: true,
                magnification: 1.75,
                dock_hides: false,
                hide_menu_bar: true,
                hide_over_maximized: true,
                start_at_login: true,
                win_key: crate::settings::WinTap::Apps,
                features: Features::default(),
                corners: crate::corners::DEFAULT,
                downloads_view: crate::stack::View::Fan,
            },
            dragging: None,
            last_live: Instant::now(),
            scroll: 0.0,
            choice_menu: None,
        }
    }

    #[test]
    fn sliders_cover_their_whole_range() {
        let mut w = window();
        w.set_fraction(Control::Size, 0.0);
        assert_eq!(w.values.icon_size, SIZE_RANGE.0);
        w.set_fraction(Control::Size, 2.0);
        assert_eq!(w.values.icon_size, SIZE_RANGE.1);
        w.set_fraction(Control::Amount, 0.5);
        assert!((w.fraction(Control::Amount) - 0.5).abs() < 0.01);
    }

    #[test]
    fn switches_flip_and_magnification_off_greys_its_slider() {
        let mut w = window();
        w.flip(Control::Magnify);
        assert!(!w.values.magnify);
        assert!(!w.enabled(Control::Amount));
        w.flip(Control::Login);
        assert!(!w.values.start_at_login);
        w.flip(Control::Feature(Feature::ShowMenuBar));
        assert!(!w.values.features.has(Feature::ShowMenuBar));
        assert!(!w.enabled(Control::Feature(Feature::MenuBarTray)));
    }

    #[test]
    fn every_feature_has_a_switch() {
        for info in &crate::settings::FEATURES {
            let control = Control::Feature(info.feature);
            assert!(
                GROUPS
                    .iter()
                    .any(|(_, rows)| rows.iter().any(|row| row.control == control)),
                "{} has no switch in the settings window",
                info.key
            );
        }
    }

    #[test]
    fn every_row_fits_in_the_window() {
        let (placed, bottom) = layout(1.0);
        let rows: usize = GROUPS.iter().map(|(_, rows)| rows.len()).sum();
        assert_eq!(placed.len(), rows);
        assert!(
            placed
                .iter()
                .all(|p| p.row.bottom() <= bottom && p.target.right() <= WIDTH)
        );
    }
}
