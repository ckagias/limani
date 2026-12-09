//! Limani's settings window, after macOS's System Settings › Desktop & Dock: grouped rounded
//! panels on a dark window, with sliders and switches that change the dock as they move.

use std::cell::RefCell;
use std::time::Instant;

use tiny_skia::{Color, Paint, Pixmap, Rect, Stroke, Transform};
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
    CreateWindowExW, DefWindowProcW, GetClientRect, IsIconic, SW_RESTORE, SW_SHOWNORMAL,
    SetForegroundWindow, ShowWindow, WINDOW_EX_STYLE, WM_ACTIVATE, WM_DESTROY, WM_ERASEBKGND,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_SHOWWINDOW, WM_SIZE,
    WNDCLASSEXW, WS_CAPTION, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU,
};
use windows::Win32::UI::WindowsAndMessaging::{SM_CXICON, SM_CXSMICON};
use windows::core::w;

use crate::corners::Action;
use crate::render::Canvas;
use crate::render::rounded_rect;
use crate::settings::{DELAY_RANGE, Feature, MAGNIFY_RANGE, SIZE_RANGE, SLIDE_RANGE, Settings};
use crate::text;

/// What the window shows and changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Values {
    pub settings: Settings,
    /// Windows' taskbar setting "Automatically hide the taskbar", which hides the Dock too.
    pub dock_hides: bool,
}

/// How the window reaches the dock.
pub struct Host {
    pub read: fn() -> Values,
    /// Applies the values; `done` is false while a slider is still being dragged, so the
    /// dock can follow along without saving each step.
    pub apply: fn(&Values, done: bool),
    /// Looks for a newer Limani.
    pub update: fn(),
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
    /// The button that uninstalls Limani.
    Uninstall,
    /// The button that looks for a newer Limani.
    Update,
}

impl Control {
    fn is_slider(self) -> bool {
        matches!(
            self,
            Control::Size | Control::Amount | Control::RevealDelay | Control::RevealSpeed
        )
    }

    /// A drop-down menu of choices, or a button the same size.
    fn is_choice(self) -> bool {
        matches!(
            self,
            Control::Corner(_)
                | Control::DownloadsView
                | Control::WinKey
                | Control::Uninstall
                | Control::Update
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

impl Row {
    /// A row for `control`, named `label`.
    const fn new(control: Control, label: &'static str) -> Row {
        Row {
            control,
            label,
            caption: None,
            ends: None,
        }
    }

    /// The same row with a line of explanation under its name.
    const fn note(self, caption: &'static str) -> Row {
        Row {
            caption: Some(caption),
            ..self
        }
    }

    /// The same slider with words at either end.
    const fn ends(self, low: &'static str, high: &'static str) -> Row {
        Row {
            ends: Some((low, high)),
            ..self
        }
    }
}

/// A row with a switch for `feature`.
const fn switch(feature: Feature, label: &'static str) -> Row {
    Row::new(Control::Feature(feature), label)
}

const GROUPS: [(&str, &[Row]); 7] = [
    (
        "Dock",
        &[
            Row::new(Control::Size, "Size").ends("Small", "Large"),
            Row::new(Control::Magnify, "Magnification"),
            Row::new(Control::Amount, "Amount").ends("Small", "Large"),
            Row::new(Control::DockHides, "Automatically hide and show the Dock"),
            Row::new(
                Control::MaximizedHides,
                "Hide the Dock and menu bar over maximized apps",
            )
            .note("The app fills the screen; they come back at the screen's edge."),
            Row::new(Control::RevealDelay, "Delay").ends("None", "1 second"),
            Row::new(Control::RevealSpeed, "Slide").ends("Fast", "Slow"),
            switch(Feature::ShowIndicators, "Show indicators for open apps"),
            switch(Feature::FadeMinimized, "Fade the icons of minimized apps")
                .note("When all of an app's windows are minimized."),
            switch(Feature::Badges, "Show badges on icons")
                .note("Such as unread counts. An app that's open may need a restart."),
            switch(Feature::Progress, "Show progress bars on icons")
                .note("Such as a download's. An app that's open may need a restart."),
            switch(Feature::JumpLists, "Show jump lists in icon menus")
                .note("Recent files and the app's own tasks, as on the taskbar."),
            switch(Feature::CustomIcons, "Show custom icons")
                .note("Pick one from an app's menu: Options, Change Icon."),
            switch(Feature::ShowNames, "Show app names on hover"),
            switch(Feature::ShowPreviews, "Show window previews on hover"),
            switch(
                Feature::MinimizedTiles,
                "Minimized windows get their own tiles",
            )
            .note("Past the divider, showing the window. Off: into the app's icon."),
            switch(
                Feature::ScrollPreviews,
                "Scroll on an icon to see its windows",
            )
            .note("Up shows them at once; down puts them away."),
            switch(Feature::LaunchBounce, "Animate opening apps"),
            switch(
                Feature::AttentionBounce,
                "Bounce apps that need your attention",
            )
            .note("Until you switch to them, where the taskbar would flash them."),
            switch(
                Feature::MinimizeAnimation,
                "Animate minimizing into the Dock",
            ),
            switch(Feature::Genie, "Use the genie effect")
                .note("The window pours into its icon. Off, it shrinks instead."),
            switch(Feature::TitleBarGenie, "Genie from the title bar too")
                .note("However a window is minimized. Turns Windows' own animation off."),
            switch(Feature::Rearrange, "Rearrange icons by dragging")
                .note("Drag one off the Dock to remove it."),
            switch(
                Feature::UnpinFromTaskbar,
                "Removing an app unpins it from the taskbar",
            )
            .note("Off: it only leaves the Dock."),
            switch(Feature::DividerResize, "Resize by dragging the divider")
                .note("Drag a divider in the Dock up or down."),
            switch(Feature::DockSpacers, "Show spacers")
                .note("Add one from an app's menu: Options, Add Spacer After."),
            switch(Feature::ModifierClicks, "Ctrl and Alt clicks on icons")
                .note("Ctrl shows in Explorer; Alt hides the app you were in."),
            switch(Feature::AllApps, "Show Apps")
                .note("Every installed app, by category, A to Z. Type to search."),
            switch(Feature::ShowDownloads, "Show the Downloads stack"),
            switch(Feature::FolderStacks, "Show added folders")
                .note("Add one from the Downloads menu: Add Folder to Dock."),
            Row::new(Control::DownloadsView, "Open stacks as")
                .note("Fan rises from the icon; Grid shows previews."),
            switch(Feature::ShowRecycleBin, "Show the Recycle Bin"),
            switch(Feature::RecentApps, "Show recent apps in the Dock")
                .note("Up to three apps you closed stay past the divider."),
            switch(
                Feature::FollowPointer,
                "Move the Dock to the screen with the pointer",
            )
            .note("With more than one screen, at the bottom edge of another."),
            switch(
                Feature::NumberHotkeys,
                "Open Dock apps with Win+1 to 9 and Win+0",
            ),
        ],
    ),
    (
        "Menu Bar",
        &[
            switch(Feature::ShowMenuBar, "Show the menu bar"),
            Row::new(
                Control::BarHides,
                "Automatically hide and show the menu bar",
            )
            .note("Always on the desktop; over apps, when the pointer reaches the top."),
            switch(Feature::MenuBarStatus, "Show network, volume and battery"),
            switch(Feature::MenuBarTray, "Show apps' tray icons"),
            switch(Feature::MenuBarDate, "Show the date"),
            switch(Feature::ClockWeekday, "Show the day of the week"),
            switch(Feature::ClockSeconds, "Show seconds"),
            switch(Feature::Clock24Hour, "Use a 24-hour clock")
                .note("Off follows Windows' own time format."),
            switch(Feature::NowPlaying, "Show Now Playing")
                .note("What's playing, with play, pause and skip."),
            switch(Feature::PrivacyDots, "Show microphone and camera dots")
                .note("Orange while an app uses the mic, green for the camera."),
            switch(Feature::MenuBarLanguage, "Show the keyboard language")
                .note("Click it to switch languages, as the input menu on macOS."),
            switch(
                Feature::NotificationCenter,
                "Clicking the clock opens Notification Center",
            )
            .note("Notifications and a calendar, as on macOS. Off: Windows' own."),
            switch(Feature::ControlCenter, "Show Control Center")
                .note("Wi-Fi, Bluetooth, brightness, sound and what's playing."),
            switch(Feature::MenuIcons, "Show icons in the system menu")
                .note("A small icon beside each item, as on macOS."),
            switch(
                Feature::AboutWindow,
                "About This PC opens Limani's own window",
            )
            .note("As About This Mac. Off, it opens Windows' About page."),
            switch(Feature::RecentItems, "Show Recent Items in the system menu")
                .note("The apps and documents you opened lately."),
            switch(
                Feature::PowerCountdown,
                "Shut down automatically if left unanswered",
            )
            .note("Restart, Shut Down and Log Out go ahead after 60 seconds."),
        ],
    ),
    (
        "Spotlight",
        &[
            switch(Feature::SpotlightWinS, "Open Spotlight with Win+S"),
            switch(
                Feature::SpotlightRunAsAdmin,
                "Run as administrator with Ctrl+Shift",
            )
            .note("Ctrl+Shift+Enter, Ctrl+Shift+click, or right-click a result."),
            switch(Feature::ClipboardHistory, "Clipboard history with Ctrl+4")
                .note("Text you copy, in memory only. Passwords are never kept."),
            Row::new(Control::WinKey, "The Windows key opens")
                .note("A tap of the key alone. Ctrl+Esc still opens Start."),
        ],
    ),
    (
        "App Switcher",
        &[
            switch(Feature::AppSwitcher, "Switch apps with Alt+Tab, as Cmd-Tab")
                .note("One icon per app. Q quits, H hides. Full-screen games keep Windows' own."),
        ],
    ),
    (
        "Shortcuts",
        &[
            switch(Feature::CycleWindows, "Cycle an app's windows with Alt+`")
                .note("As Cmd+` on macOS. Shift goes back. Full-screen games keep the keys."),
            switch(
                Feature::ForceQuitWindow,
                "Force Quit window with Ctrl+Alt+Esc",
            )
            .note("As Cmd+Option+Esc. Also in the system menu."),
            switch(Feature::HideShortcuts, "Hide apps with Win+H").note(
                "Win+Alt+H hides the others, as Cmd+Option+H. Replaces voice typing's Win+H.",
            ),
            switch(Feature::QuickLook, "Quick Look (Space in File Explorer)")
                .note("Previews the selected file. Never while typing a name."),
            switch(
                Feature::Screenshots,
                "Screenshots with Win+Shift+3, 4 and 5",
            )
            .note("Screen, part (Space: window) and toolbar. Add Ctrl to copy instead of saving."),
        ],
    ),
    (
        "Hot Corners",
        &[
            switch(Feature::HotCorners, "Hot corners")
                .note("Push the pointer into a corner of the main screen."),
            Row::new(Control::Corner(0), "Top left"),
            Row::new(Control::Corner(1), "Top right"),
            Row::new(Control::Corner(2), "Bottom left"),
            Row::new(Control::Corner(3), "Bottom right"),
        ],
    ),
    (
        "General",
        &[
            Row::new(Control::Login, "Open Limani at login"),
            switch(Feature::ShakePointer, "Shake the mouse to find the pointer")
                .note("It grows for a moment. Never over full-screen games."),
            Row::new(
                Control::Update,
                concat!("Limani ", env!("CARGO_PKG_VERSION")),
            )
            .note("Asks GitHub for a newer version, only when you click."),
            Row::new(Control::Uninstall, "Uninstall Limani")
                .note("Asks first. Brings the Windows taskbar back."),
        ],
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

/// Draws the window again if it's open, after something besides the settings changed.
pub fn redraw() {
    WINDOW.with(|w| {
        if let Ok(w) = w.try_borrow()
            && let Some(w) = w.as_ref()
        {
            w.redraw();
        }
    });
}

/// Opens the settings window, or brings it forward if it's open.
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
    layout(scale).1.round() as i32
}

fn row_height(row: &Row) -> f32 {
    if row.ends.is_some() || row.caption.is_some() {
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
            } else if row.control.is_choice() {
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
        let bar = self.values.settings.features.has(Feature::ShowMenuBar);
        match control {
            Control::Amount => self.values.settings.magnify,
            Control::Feature(Feature::Genie) => self
                .values
                .settings
                .features
                .has(Feature::MinimizeAnimation),
            Control::Feature(Feature::TitleBarGenie) => {
                self.values
                    .settings
                    .features
                    .has(Feature::MinimizeAnimation)
                    && self.values.settings.features.has(Feature::Genie)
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
                bar && self.values.settings.features.has(Feature::MenuBarDate)
            }
            Control::RevealDelay | Control::RevealSpeed => {
                self.values.dock_hides || self.values.settings.hide_over_maximized
            }
            Control::DownloadsView => {
                let f = &self.values.settings.features;
                f.has(Feature::ShowDownloads) || f.has(Feature::FolderStacks)
            }
            Control::Corner(_) => self.values.settings.features.has(Feature::HotCorners),
            Control::Update => !crate::update::busy(),
            _ => true,
        }
    }

    /// A slider's value as a fraction of its range, and back.
    fn fraction(&self, control: Control) -> f32 {
        let mut settings = self.values.settings;
        let (value, (low, high), _) = slider(&mut settings, control);
        ((*value - low) / (high - low)).clamp(0.0, 1.0)
    }

    fn set_fraction(&mut self, control: Control, fraction: f32) {
        let (value, (low, high), steps) = slider(&mut self.values.settings, control);
        let exact = low + (high - low) * fraction.clamp(0.0, 1.0);
        *value = (exact * steps).round() / steps;
    }

    fn switched_on(&self, control: Control) -> bool {
        match control {
            Control::Magnify => self.values.settings.magnify,
            Control::DockHides => self.values.dock_hides,
            Control::BarHides => self.values.settings.hide_menu_bar,
            Control::MaximizedHides => self.values.settings.hide_over_maximized,
            Control::Login => self.values.settings.start_at_login,
            Control::Feature(feature) => self.values.settings.features.has(feature),
            _ => false,
        }
    }

    fn flip(&mut self, control: Control) {
        let v = &mut self.values;
        match control {
            Control::Magnify => v.settings.magnify = !v.settings.magnify,
            Control::DockHides => v.dock_hides = !v.dock_hides,
            Control::BarHides => v.settings.hide_menu_bar = !v.settings.hide_menu_bar,
            Control::MaximizedHides => {
                v.settings.hide_over_maximized = !v.settings.hide_over_maximized
            }
            Control::Login => v.settings.start_at_login = !v.settings.start_at_login,
            Control::Feature(feature) => v
                .settings
                .features
                .set(feature, !v.settings.features.has(feature)),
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
        if hit.control.is_choice() {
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
        let mut paint = Paint::default();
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
                crate::render::blit(
                    canvas,
                    &glyphs,
                    x,
                    mid - glyphs.height() as f32 / 2.0,
                    opacity,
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
                canvas.fill_shape(&panel, &paint);
                paint.set_color(Color::from_rgba8(255, 255, 255, 18));
                canvas.stroke_shape(&panel, &paint, &Stroke::default());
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
                    let label = self.values.settings.corners[corner].label();
                    self.draw_choice(&mut canvas, p.target, label, dim);
                } else if row.control == Control::DownloadsView {
                    let label = self.values.settings.downloads_view.label();
                    self.draw_choice(&mut canvas, p.target, label, dim);
                } else if row.control == Control::WinKey {
                    let label = self.values.settings.win_key.label();
                    self.draw_choice(&mut canvas, p.target, label, dim);
                } else if row.control == Control::Uninstall {
                    self.draw_button(&mut canvas, p.target, "Uninstall…", dim);
                } else if row.control == Control::Update {
                    self.draw_button(&mut canvas, p.target, crate::update::button(), dim);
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
        let mut paint = Paint::default();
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
                let mut paint = Paint::default();
                paint.set_color(Color::from_rgba8(color.0, color.1, color.2, alpha));
                canvas.fill_shape(&track, &paint);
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
                canvas.fill_shape(&knob, &paint);
            }
        }
    }

    fn draw_switch(&self, canvas: &mut Pixmap, area: Rect, on: bool, opacity: f32) {
        let s = self.scale;
        let mut paint = Paint::default();
        if let Some(pill) = rounded_rect(
            area.left(),
            area.top(),
            area.width(),
            area.height(),
            area.height() / 2.0,
        ) {
            let (r, g, b) = if on { BLUE } else { TRACK };
            paint.set_color(Color::from_rgba8(r, g, b, (opacity * 255.0) as u8));
            canvas.fill_shape(&pill, &paint);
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
            canvas.fill_shape(&knob, &paint);
        }
    }

    /// A plain button with `text` centred in it.
    fn draw_button(&self, canvas: &mut Pixmap, area: Rect, text: &str, opacity: f32) {
        let s = self.scale;
        let (x, y, w, h) = (area.left(), area.top(), area.width(), area.height());
        let color = Color::from_rgba8(TRACK.0, TRACK.1, TRACK.2, (opacity * 255.0) as u8);
        crate::render::fill_rounded(canvas, x, y, w, h, 6.0 * s, color);
        let style = text::Style {
            size: 13.0 * s,
            bold: false,
        };
        if let Some((glyphs, used)) = text::render(text, &style, w as u32) {
            let (tx, ty) = (
                x + (w - used as f32) / 2.0,
                y + (h - glyphs.height() as f32) / 2.0,
            );
            crate::render::blit(canvas, &glyphs, tx, ty, opacity);
        }
    }

    /// A pop-up button showing `text`, with a chevron, as macOS draws menus to choose from.
    fn draw_choice(&self, canvas: &mut Pixmap, area: Rect, text: &str, opacity: f32) {
        let s = self.scale;
        let alpha = (opacity * 255.0) as u8;
        let mut paint = Paint::default();
        if let Some(button) = rounded_rect(
            area.left(),
            area.top(),
            area.width(),
            area.height(),
            6.0 * s,
        ) {
            paint.set_color(Color::from_rgba8(TRACK.0, TRACK.1, TRACK.2, alpha));
            canvas.fill_shape(&button, &paint);
        }
        let style = text::Style {
            size: 13.0 * s,
            bold: false,
        };
        if let Some((glyphs, _)) = text::render(text, &style, (area.width() - 34.0 * s) as u32) {
            let mid = (area.top() + area.bottom()) / 2.0;
            crate::render::blit(
                canvas,
                &glyphs,
                area.left() + 10.0 * s,
                mid - glyphs.height() as f32 / 2.0,
                opacity,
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
            canvas.stroke_shape(&chevron, &paint, &stroke);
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
                    let mut paint = Paint::default();
                    paint.set_color(Color::from_rgba8(255, 255, 255, 70));
                    canvas.fill_shape(&bar, &paint);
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
                Some((Control::Corner(corner), below)) => choose(
                    hwnd,
                    below,
                    &Action::ALL,
                    Action::label,
                    |s| &mut s.corners[corner],
                    Some(Action::Nothing),
                ),
                Some((Control::DownloadsView, below)) => choose(
                    hwnd,
                    below,
                    &crate::stack::View::ALL,
                    crate::stack::View::label,
                    |s| &mut s.downloads_view,
                    None,
                ),
                Some((Control::WinKey, below)) => choose(
                    hwnd,
                    below,
                    &crate::settings::WinTap::ALL,
                    crate::settings::WinTap::label,
                    |s| &mut s.win_key,
                    None,
                ),
                Some((Control::Uninstall, _)) => {
                    crate::setup::start_uninstall();
                    None
                }
                Some((Control::Update, _)) => {
                    let update = WINDOW.with_borrow(|w| w.as_ref().map(|w| w.host.update));
                    if let Some(update) = update {
                        update();
                    }
                    redraw();
                    None
                }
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

/// The setting slider `control` moves, its range, and how many steps a unit it snaps to:
/// whole pixels, twentieths of a second, hundredths of magnification.
fn slider(settings: &mut Settings, control: Control) -> (&mut f32, (f32, f32), f32) {
    match control {
        Control::Size => (&mut settings.icon_size, SIZE_RANGE, 1.0),
        Control::RevealDelay => (&mut settings.reveal_delay, DELAY_RANGE, 20.0),
        Control::RevealSpeed => (&mut settings.reveal_seconds, SLIDE_RANGE, 20.0),
        _ => (&mut settings.magnification, MAGNIFY_RANGE, 100.0),
    }
}

/// Shows the choices `all` in a menu below `below`, the one in `field` of the settings
/// ticked, with a line after `line_after`; returns the values to apply if one was chosen.
fn choose<T: Copy + PartialEq>(
    hwnd: HWND,
    below: POINT,
    all: &[T],
    label: fn(T) -> &'static str,
    field: impl Fn(&mut Settings) -> &mut T,
    line_after: Option<T>,
) -> Option<(Values, bool)> {
    let mut settings = WINDOW.with_borrow(|w| w.as_ref().map(|w| w.values.settings))?;
    let current = *field(&mut settings);
    let mut menu = crate::menu::Menu::new();
    for (i, &choice) in all.iter().enumerate() {
        menu.add(i + 1, label(choice)).checked(choice == current);
        if Some(choice) == line_after {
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
    let choice = *all.get(chosen.checked_sub(1)?)?;
    WINDOW.with_borrow_mut(|w| {
        let w = w.as_mut()?;
        *field(&mut w.values.settings) = choice;
        w.redraw();
        Some((w.values, true))
    })
}

/// Limani's own icon, built into the exe, at the size of system metric `size`.
fn app_icon(
    size: windows::Win32::UI::WindowsAndMessaging::SYSTEM_METRICS_INDEX,
) -> windows::Win32::UI::WindowsAndMessaging::HICON {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, HICON, IMAGE_ICON, LR_DEFAULTCOLOR, LoadImageW,
    };
    let side = unsafe { GetSystemMetrics(size) };
    // Id 1 in limani.rc.
    let id = windows::core::PCWSTR(1 as *const u16);
    let Ok(instance) = (unsafe { GetModuleHandleW(None) }) else {
        return HICON::default();
    };
    unsafe {
        LoadImageW(
            Some(instance.into()),
            id,
            IMAGE_ICON,
            side,
            side,
            LR_DEFAULTCOLOR,
        )
    }
    .map(|handle| HICON(handle.0))
    .unwrap_or_default()
}

fn register_class() {
    crate::win::register(WNDCLASSEXW {
        hIcon: app_icon(SM_CXICON),
        hIconSm: app_icon(SM_CXSMICON),
        ..crate::win::class(w!("LimaniSettings"), settings_proc)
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
                update: || {},
            },
            values: Values {
                settings: Settings::default(),
                dock_hides: false,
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
        assert_eq!(w.values.settings.icon_size, SIZE_RANGE.0);
        w.set_fraction(Control::Size, 2.0);
        assert_eq!(w.values.settings.icon_size, SIZE_RANGE.1);
        w.set_fraction(Control::Amount, 0.5);
        assert!((w.fraction(Control::Amount) - 0.5).abs() < 0.01);
    }

    #[test]
    fn switches_flip_and_magnification_off_greys_its_slider() {
        let mut w = window();
        w.flip(Control::Magnify);
        assert!(!w.values.settings.magnify);
        assert!(!w.enabled(Control::Amount));
        w.flip(Control::Login);
        assert!(!w.values.settings.start_at_login);
        w.flip(Control::Feature(Feature::ShowMenuBar));
        assert!(!w.values.settings.features.has(Feature::ShowMenuBar));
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
