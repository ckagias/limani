#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod apps;
mod dock_list;
mod drag;
mod drop;
mod icons;
mod label;
mod menubar;
mod preview;
mod render;
mod running;
mod settings;
mod status;
mod shell;
mod surface;
mod tray;
mod text;
mod zoom;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use surface::Surface;
use tiny_skia::{Color, Pixmap};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{BLACK_BRUSH, GetStockObject, HBRUSH, ScreenToClient};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::System::Com::IDataObject;
use windows::Win32::System::Ole::{OleInitialize, RegisterDragDrop, RevokeDragDrop};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::INFINITE;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::Shell::{ABN_FULLSCREENAPP, ABN_STATECHANGE, IShellItem, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetWindowRect, HWND_TOPMOST, IDC_ARROW, IDC_HAND, IsIconic, KillTimer,
    HMENU, LoadCursorW, MF_CHECKED, MF_ENABLED, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG, MsgWaitForMultipleObjects, PM_REMOVE, PeekMessageW, PostMessageW,
    PostQuitMessage, QS_ALLINPUT, RegisterClassExW, RegisterWindowMessageW, SW_HIDE,
    SW_SHOWNOACTIVATE, SW_SHOWNORMAL, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetCursor, SetForegroundWindow, SetTimer,
    SetWindowPos, ShowWindow, TPM_BOTTOMALIGN, TPM_CENTERALIGN, TPM_LEFTALIGN, TPM_RETURNCMD, TPM_TOPALIGN, TrackPopupMenu, TranslateMessage,
    CS_DBLCLKS, WM_APP, WM_CLOSE, WM_DESTROY, WM_CAPTURECHANGED, WM_DISPLAYCHANGE, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONUP, WM_MOUSEMOVE,
    WM_QUIT, WM_RBUTTONDBLCLK, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETCURSOR, WM_SETTINGCHANGE, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_CHILD, WS_EX_TRANSPARENT, WS_POPUP, WindowFromPoint,
};
use windows::core::{HSTRING, PCWSTR, w};

const MENU_QUIT: usize = 1;
/// Set in a mouse message's wParam while Shift is held.
const MK_SHIFT: usize = 0x0004;
const STARTUP_HIDE_TIMER: usize = 2;
const CHECK_TIMER: usize = 3;
/// Shell and settings notifications come in bursts and Explorer applies its own work area a
/// moment after announcing changes, so the dock looks once things have gone quiet.
const CHECK_MS: u32 = 500;
/// If something keeps undoing the dock's work area, it stops after this many tries in a row
/// rather than fighting forever.
const MAX_WORK_AREA_RETRIES: u32 = 4;
const SETTLE_TIMER: usize = 4;
/// After the taskbar setting changes, Explorer slides its taskbar into the new place. Hiding
/// it mid-move makes Explorer retry, resetting the work area each time and fighting the
/// dock, so the taskbar is left alone until that settles.
const SETTLE_MS: u32 = 600;
/// With auto-hide on, how long the dock stays up after launch so you can see it started.
const STARTUP_HIDE_MS: u32 = 1500;
const APPS_TIMER: usize = 5;
/// Window and pin changes come in bursts (an app opening can show and hide several windows),
/// so the dock looks once the burst has passed.
const APPS_MS: u32 = 150;
const PREVIEW_SHOW_TIMER: usize = 6;
/// How long the pointer rests on an icon before its window previews appear.
const PREVIEW_SHOW_MS: u32 = 400;
const PREVIEW_HIDE_TIMER: usize = 7;
/// Grace period after the pointer leaves the dock or the previews, long enough to travel
/// between the two without the previews closing.
const PREVIEW_HIDE_MS: u32 = 300;
/// Defined in Win32_UI_Controls in the windows crate; declared here to avoid that feature.
const SETTINGS_TIMER: usize = 8;
/// Editors often save in several steps, so the file is read once they've finished.
const SETTINGS_MS: u32 = 200;
const MENU_AUTOHIDE: usize = 2;
const MENU_EDIT_SETTINGS: usize = 3;
/// Menu ids of the icon size presets, in the order of `settings::ICON_SIZES`.
const MENU_SIZE: usize = 100;
/// Menu ids of the magnification presets, in the order of `settings::MAGNIFICATIONS`.
const MENU_MAGNIFY: usize = 200;
const CLOCK_TIMER: usize = 20;
const STATUS_TIMER: usize = 21;
const TOOLTIP_TIMER: usize = 22;
const ANIMATIONS_TIMER: usize = 23;
/// How long a window's own animations stay off after the dock zoomed it, so the restore or
/// minimize it set off has long finished.
const ANIMATIONS_OFF_MS: u32 = 600;
/// How long the pointer rests on a tray icon before its tooltip shows.
const TOOLTIP_MS: u32 = 500;
/// How often the menu bar looks at the network, volume and battery again.
const STATUS_MS: u32 = 3000;
const MENU_ABOUT: usize = 1;
const MENU_SETTINGS: usize = 2;
const MENU_TASK_MANAGER: usize = 3;
const MENU_SLEEP: usize = 4;
const MENU_RESTART: usize = 5;
const MENU_SHUT_DOWN: usize = 6;
const MENU_LOCK: usize = 7;
const MENU_LOG_OUT: usize = 8;
const MENU_HIDE_APP: usize = 1;
const MENU_QUIT_APP: usize = 2;
const WM_MOUSELEAVE: u32 = 0x02A3;
/// The shell's app bar notifications arrive as this message.
const WM_APPBAR: u32 = WM_APP + 1;
/// Posted when windows anywhere appear, disappear, or are cloaked or uncloaked.
const WM_WINDOWS_CHANGED: u32 = WM_APP + 2;
const WM_FOCUS_CHANGED: u32 = WM_APP + 3;
/// Sent to the menu bar when the apps' tray icons change.
const WM_TRAY_CHANGED: u32 = WM_APP + 4;
const FOCUS_TIMER: usize = 9;
/// Focus changes come in small bursts (minimizing hands the front to another window), so the
/// dock looks once they've settled; short enough to feel immediate.
const FOCUS_MS: u32 = 30;

struct Dock {
    hwnd: HWND,
    /// The invisible strip along the bottom edge of the screen that reveals a hidden dock.
    edge: HWND,
    /// Live previews of the hovered app's windows.
    preview: preview::Preview,
    /// The icon under the pointer, if any.
    hovered_icon: Option<usize>,
    /// The hovered app's name, above its icon.
    label: label::Label,
    /// How far each icon is lifted by a launch bounce in the frame last drawn.
    lifts: Vec<f32>,
    /// The pointer is over the previews.
    tracking_preview: bool,
    scale: f32,
    settings: settings::Settings,
    /// The taskbar's pinned apps, reloaded when the pin list changes.
    pins: Vec<apps::App>,
    /// Pins, then running apps that aren't pinned, then the Downloads folder and the Recycle
    /// Bin: what the dock shows.
    apps: Vec<apps::App>,
    /// Downloads and the Recycle Bin.
    folders: Vec<apps::App>,
    /// Where each section after the first starts, marked by a divider.
    breaks: Vec<usize>,
    /// The dock's own order, kept apps and removed pins.
    list: dock_list::DockList,
    /// How many apps lead the dock as kept in it, before the running ones.
    docked_end: usize,
    /// Whether the Recycle Bin had anything in it, last time the dock looked.
    recycle_bin_full: bool,
    /// Keys of running, unpinned apps in the order they first appeared.
    unpinned_order: Vec<String>,
    /// Taskbar windows, front to back, as of the last look.
    windows: Vec<running::Window>,
    icons: Vec<Rc<render::Icon>>,
    icon_cache: HashMap<String, Rc<render::Icon>>,
    /// Whether each app has a window open.
    running: Vec<bool>,
    /// How strongly each app's indicator shows it's the app in front, from 0 to 1.
    active: Vec<Animated>,
    /// The app whose window is in front, if it's in the dock.
    front: Option<usize>,
    menubar: menubar::MenuBar,
    /// A tray icon's tooltip, under the menu bar.
    tooltip: label::Label,
    status: status::Reader,
    layout: render::Layout,
    canvas: Pixmap,
    surface: Surface,
    position: POINT,
    frame: render::Frame,
    cursor: f32,
    tracking: bool,
    /// How magnified the icons around the cursor are.
    magnify: Animated,
    /// How far the dock has slid into view: 1 is fully shown, 0 is out of sight.
    reveal: Animated,
    animating: bool,
    /// A window shrinking into or growing out of its icon.
    zoom: zoom::Zoom,
    /// Windows whose own animations are off while the dock's zoom stands in for them.
    quiet_windows: Vec<HWND>,
    /// Windows' minimize animation was on before the dock turned it off for a zoom.
    animation_was_on: bool,
    /// Where the left button went down on an icon (its index and the window point), until it
    /// comes up or the press turns into a drag.
    press: Option<(usize, i32, i32)>,
    drag: Option<Drag>,
    /// The dragged icon, floating under the pointer.
    floating: drag::Floating,
    /// A refresh came while dragging; it runs once the icon is dropped. True if the pins
    /// need reading again too.
    refresh_waiting: Option<bool>,
    /// Apps that were just launched from the dock, bouncing until their window appears,
    /// by app key.
    launches: HashMap<String, Launch>,
    /// The pointer moved since the last frame was drawn.
    dirty: bool,
    last_tick: Instant,
    /// Follows the user's "Automatically hide the taskbar" setting.
    autohide: bool,
    /// A full-screen app is in front, so the dock stays out of the way.
    fullscreen: bool,
    /// Whether the dock has taken the bottom of the work area for itself.
    reserving: bool,
    /// Times in a row the dock has had to set the work area, and when it last did.
    work_area_retries: u32,
    last_work_area_set: Instant,
}

/// An icon being dragged.
struct Drag {
    /// Where it is in the dock now; kept apps move aside for it as it goes.
    index: usize,
    /// It started among the apps kept in the dock, rather than the running ones.
    from_docked: bool,
    /// Where on the icon it was picked up, as a fraction of its size.
    grab: (f32, f32),
    /// It's far enough above the dock to be removed when dropped.
    out: bool,
}

/// What dropping a dragged icon does, carried out once the dock is no longer borrowed.
enum DropAction {
    /// Take the app out of the dock.
    Remove(apps::App),
    /// Keep a running app in the dock, at this place among the kept ones.
    Keep(apps::App, usize),
    /// The kept apps are in a new order.
    Reorder,
    /// Nothing changes; put everything back.
    Cancel,
}

/// A value easing towards a target. The animation timer only runs while some value is still
/// moving, so the dock is back to sleeping as soon as an animation finishes.
struct Animated {
    value: f32,
    target: f32,
    up_seconds: f32,
    down_seconds: f32,
}

impl Animated {
    fn new(value: f32, up_seconds: f32, down_seconds: f32) -> Self {
        Self {
            value,
            target: value,
            up_seconds,
            down_seconds,
        }
    }

    fn settled(&self) -> bool {
        self.value == self.target
    }

    fn step(&mut self, elapsed: f32) {
        self.value = if self.target > self.value {
            (self.value + elapsed / self.up_seconds).min(self.target)
        } else {
            (self.value - elapsed / self.down_seconds).max(self.target)
        };
    }

    fn eased(&self) -> f32 {
        let t = self.value;
        t * t * (3.0 - 2.0 * t)
    }
}

/// One bounce of a launching app's icon, up and back down.
const BOUNCE_SECONDS: f32 = 0.6;
/// How high a bounce lifts the icon, as a share of its size.
const BOUNCE_HEIGHT: f32 = 0.5;
/// Apps that take longer than this to show a window stop bouncing anyway.
const BOUNCE_GIVE_UP_SECONDS: f32 = 10.0;

/// An app launched from the dock, bouncing until a new window of it appears.
struct Launch {
    started: Instant,
    /// How many windows the app had when launched, to notice a new one.
    windows_before: usize,
    /// Seconds after `started` when the icon comes to rest: the end of the bounce in
    /// progress when the window appeared, so it lands rather than drops.
    ends: Option<f32>,
}

impl Launch {
    fn seconds(&self, now: Instant) -> f32 {
        now.duration_since(self.started).as_secs_f32()
    }

    /// Lets the bounce in progress finish, and no more.
    fn land(&mut self, now: Instant) {
        if self.ends.is_none() {
            self.ends = Some(end_of_bounce(self.seconds(now)));
        }
    }

    /// How far up the icon is now, from 0 (resting) to 1 (top of a bounce), or None once
    /// it has come to rest.
    fn height(&self, now: Instant) -> Option<f32> {
        let t = self.seconds(now);
        let ends = self
            .ends
            .unwrap_or_else(|| end_of_bounce(BOUNCE_GIVE_UP_SECONDS));
        if t >= ends {
            return None;
        }
        let phase = (t / BOUNCE_SECONDS).fract();
        // A thrown ball: quick up, slowing at the top, quick down.
        Some(4.0 * phase * (1.0 - phase))
    }
}

/// When the bounce under way at `t` seconds lands; at least one whole bounce is shown.
fn end_of_bounce(t: f32) -> f32 {
    (t / BOUNCE_SECONDS).ceil().max(1.0) * BOUNCE_SECONDS
}

/// What a click on an app icon does, worked out while the dock is borrowed and carried out
/// after, since launching and activating can send messages back to the dock.
enum Click {
    Launch(apps::App),
    /// A folder at the end of the dock: opened, with no bounce.
    Open(apps::App),
    Activate(HWND),
    Minimize(HWND),
}

impl Dock {
    /// Nothing is moving and nothing is waiting to be drawn.
    fn settled(&self) -> bool {
        self.magnify.settled()
            && self.reveal.settled()
            && self.active.iter().all(Animated::settled)
            && !self.dirty
            && self.launches.is_empty()
            && !self.zoom.active()
            && !self.floating.poofing()
    }

    /// Whether the dock is growing, shrinking or sliding, which a pause would show as a stutter.
    fn moving(&self) -> bool {
        self.animating && !(self.magnify.settled() && self.reveal.settled())
    }

    /// How high each icon is lifted by a launch bounce, in pixels; finished bounces are dropped.
    fn lifts(&mut self) -> Vec<f32> {
        let now = Instant::now();
        self.launches
            .retain(|_, launch| launch.height(now).is_some());
        self.apps
            .iter()
            .zip(&self.frame.sizes)
            .map(|(app, &size)| {
                self.launches
                    .get(&app.key())
                    .and_then(|launch| launch.height(now))
                    .map_or(0.0, |h| h * size * BOUNCE_HEIGHT)
            })
            .collect()
    }

    /// Starts icon `index` bouncing while its app starts up.
    fn bounce(&mut self, index: usize) {
        let Some(app) = self.apps.get(index) else {
            return;
        };
        let windows_before = self.windows.iter().filter(|w| app.owns(w)).count();
        self.launches.insert(
            app.key(),
            Launch {
                started: Instant::now(),
                windows_before,
                ends: None,
            },
        );
        self.start_animating();
    }

    /// Where icon `index` is on screen right now.
    fn icon_rect(&self, index: usize) -> Option<RECT> {
        let left = *self.frame.lefts.get(index)?;
        let size = *self.frame.sizes.get(index)?;
        let drop = (1.0 - self.reveal.eased()) * self.layout.hidden_drop();
        let bottom = self.layout.height() as f32 + drop - self.layout.pad as f32;
        Some(RECT {
            left: self.position.x + left.round() as i32,
            top: self.position.y + (bottom - size).round() as i32,
            right: self.position.x + (left + size).round() as i32,
            bottom: self.position.y + bottom.round() as i32,
        })
    }

    /// Grows minimized `window` out of icon `index` to its place, restoring it at the end.
    /// Returns false if there's no picture to animate, for the caller to restore it directly.
    fn zoom_restore(&mut self, index: usize, window: HWND) -> bool {
        match self.icon_rect(index) {
            Some(icon) => self.zoom_restore_from(icon, window),
            None => false,
        }
    }

    /// Grows minimized `window` out of `from` on screen to its place, restoring it at the end.
    /// Returns false if there's no picture to animate, for the caller to restore it directly.
    fn zoom_restore_from(&mut self, from: RECT, window: HWND) -> bool {
        let Some(place) = running::restored_rect(window) else {
            return false;
        };
        let started = self
            .zoom
            .start(window, zoom::Direction::Restore, from, place, self.hwnd);
        if started {
            self.start_animating();
        }
        started
    }

    /// Shrinks `window` into icon `index`; the caller minimizes it right after.
    fn zoom_minimize(&mut self, index: usize, window: HWND) {
        let mut place = RECT::default();
        if unsafe { GetWindowRect(window, &mut place) }.is_err() {
            return;
        }
        let Some(icon) = self.icon_rect(index) else {
            return;
        };
        if self
            .zoom
            .start(window, zoom::Direction::Minimize, icon, place, self.hwnd)
        {
            self.quiet(window);
            self.start_animating();
        }
    }

    /// The left button went down at window point `(x, y)`. Returns whether it's on an icon,
    /// so the dock holds on to the pointer in case this becomes a drag.
    fn press_icon(&mut self, x: i32, y: i32) -> bool {
        let index = self.shown().then(|| self.layout.hit(&self.frame, x, y)).flatten();
        self.press = index.map(|i| (i, x, y));
        index.is_some()
    }

    /// The pointer moved to window point `(x, y)` with the button down: once it's gone a few
    /// pixels from where it was pressed, the icon comes away with it.
    fn drag_to(&mut self, x: i32, y: i32) {
        if self.drag.is_none() {
            let Some((index, px, py)) = self.press else {
                return;
            };
            let moved = (((x - px).pow(2) + (y - py).pow(2)) as f32).sqrt();
            if moved < 6.0 * self.scale {
                return;
            }
            // The folders stay where they are.
            if self.apps.get(index).is_none_or(|app| app.kind != apps::Kind::App) {
                return;
            }
            self.start_drag(index, px, py);
        }
        self.move_drag(x, y);
    }

    fn start_drag(&mut self, index: usize, px: i32, py: i32) {
        let (Some(&left), Some(&size)) = (self.frame.lefts.get(index), self.frame.sizes.get(index))
        else {
            return;
        };
        let icon_bottom = (self.layout.height() - self.layout.pad) as f32;
        let top = icon_bottom - size;
        let grab = (
            ((px as f32 - left) / size).clamp(0.0, 1.0),
            ((py as f32 - top) / size).clamp(0.0, 1.0),
        );
        self.press = None;
        self.hide_preview();
        self.hovered_icon = None;
        self.label.hide();
        self.drag = Some(Drag {
            index,
            from_docked: index < self.docked_end,
            grab,
            out: false,
        });
        if let Some(picture) = self.icons.get(index).and_then(|icon| icon.small.clone()) {
            self.floating.show(picture, POINT::default());
        }
    }

    /// Where the floating icon goes for the pointer at window point `(x, y)`.
    fn floating_at(&self, drag: &Drag, x: i32, y: i32) -> POINT {
        let size = self.layout.icon as f32;
        POINT {
            x: self.position.x + x - (drag.grab.0 * size).round() as i32,
            y: self.position.y + y - (drag.grab.1 * size).round() as i32,
        }
    }

    /// Window x of the middle of each kept app, leaving out `skip`.
    fn docked_centres(&self, skip: Option<usize>) -> Vec<f32> {
        (0..self.docked_end.min(self.frame.lefts.len()))
            .filter(|&i| Some(i) != skip)
            .map(|i| self.frame.lefts[i] + self.frame.sizes[i] / 2.0)
            .collect()
    }

    fn move_drag(&mut self, x: i32, y: i32) {
        let Some(drag) = self.drag.as_ref() else {
            return;
        };
        let at = self.floating_at(drag, x, y);
        self.floating.move_to(at);
        // Well above the bar, a kept app is taken out when dropped.
        let bar_top = (self.layout.height() - self.layout.icon - 2 * self.layout.pad) as i32;
        let out = y < bar_top - self.layout.icon as i32;
        let (index, from_docked) = (drag.index, drag.from_docked);
        if from_docked && !out {
            let to = drag::insertion(&self.docked_centres(Some(index)), x as f32);
            if to != index && to < self.docked_end {
                drag::move_item(&mut self.apps, index, to);
                drag::move_item(&mut self.icons, index, to);
                drag::move_item(&mut self.running, index, to);
                drag::move_item(&mut self.active, index, to);
            }
            if let Some(drag) = self.drag.as_mut() {
                drag.index = to.min(self.docked_end.saturating_sub(1));
            }
        }
        if let Some(drag) = self.drag.as_mut() {
            drag.out = out;
        }
        if out && from_docked {
            let gap = (8.0 * self.scale).round() as i32;
            let centre = at.x + self.layout.icon as i32 / 2;
            let screen = shell::primary_screen().monitor;
            // Above the icon, or below it when there's no room left at the top.
            let room = (32.0 * self.scale).round() as i32;
            if at.y - gap - room < screen.top {
                let below = at.y + self.layout.icon as i32 + gap;
                self.label.show_below("Remove", centre, below, &screen);
            } else {
                self.label.show("Remove", centre, at.y - gap, &screen);
            }
        } else {
            self.label.hide();
        }
        self.dirty = true;
        self.start_animating();
    }

    /// The icon was let go at window point `(x, y)`.
    fn drop_icon(&mut self, x: i32, y: i32) -> DropAction {
        let Some(drag) = self.drag.take() else {
            return DropAction::Cancel;
        };
        self.label.hide();
        let app = self.apps.get(drag.index).cloned();
        let action = match app {
            Some(app) if drag.from_docked && drag.out => DropAction::Remove(app),
            Some(_) if drag.from_docked => DropAction::Reorder,
            Some(app) => {
                // A running app let go over the kept ones joins them there.
                let kept_end = match self.docked_end {
                    0 => self.frame.lefts.first().copied().unwrap_or(0.0),
                    end => {
                        let last = end - 1;
                        let next = self.frame.lefts.get(end).copied().unwrap_or(f32::MAX);
                        (self.frame.lefts[last] + self.frame.sizes[last] + next) / 2.0
                    }
                };
                if !drag.out && (x as f32) < kept_end {
                    let to = drag::insertion(&self.docked_centres(None), x as f32);
                    DropAction::Keep(app, to)
                } else {
                    DropAction::Cancel
                }
            }
            None => DropAction::Cancel,
        };
        let _ = y;
        if matches!(action, DropAction::Remove(_)) {
            self.floating.poof();
            self.start_animating();
        } else {
            self.floating.hide();
        }
        self.dirty = true;
        self.start_animating();
        action
    }

    /// The press or drag ended without a drop, such as when another window took the pointer.
    fn cancel_drag(&mut self) {
        self.press = None;
        if self.drag.take().is_some() {
            self.floating.hide();
            self.label.hide();
            self.refresh_waiting.get_or_insert(false);
        }
    }

    /// Runs the refresh that waited for a drag to end, if any. Returns whether the dock
    /// changed size.
    fn refresh_after_drag(&mut self) -> bool {
        match self.refresh_waiting.take() {
            Some(reload_pins) => self.refresh(reload_pins),
            None => false,
        }
    }

    /// Turns off `window`'s own minimize and restore animations for a moment: the dock's
    /// zoom already shows the change, and a second animation looks like it opening twice.
    fn quiet(&mut self, window: HWND) {
        running::set_animations(window, false);
        if self.quiet_windows.is_empty() {
            self.animation_was_on = running::set_minimize_animation(false);
        }
        if !self.quiet_windows.contains(&window) {
            self.quiet_windows.push(window);
        }
        self.start_timer(ANIMATIONS_TIMER, ANIMATIONS_OFF_MS);
    }

    /// Gives every quieted window its own animations back.
    fn restore_animations(&mut self) {
        if self.quiet_windows.is_empty() {
            return;
        }
        for window in self.quiet_windows.drain(..) {
            running::set_animations(window, true);
        }
        if self.animation_was_on {
            running::set_minimize_animation(true);
        }
    }

    fn shown(&self) -> bool {
        self.reveal.value == 1.0
    }

    fn redraw(&mut self) {
        self.dirty = false;
        self.frame = self.layout.frame(self.cursor, self.magnify.eased());
        let drop = (1.0 - self.reveal.eased()) * self.layout.hidden_drop();
        let lifts = self.lifts();
        let active: Vec<f32> = self.active.iter().map(Animated::eased).collect();
        let scene = render::Scene {
            icons: &self.icons,
            running: &self.running,
            active: &active,
            lifts: &lifts,
            drop,
            edge_strip: self.autohide,
            hidden: self.drag.as_ref().map(|drag| drag.index),
        };
        render::draw(&mut self.canvas, &self.layout, &self.frame, &scene);
        self.surface.present(self.hwnd, &self.canvas, self.position);
        self.lifts = lifts;
        self.update_label();
    }

    /// Marks the app whose window is in front. A newly built dock shows it straight away;
    /// otherwise the indicator moves smoothly from one app to the next.
    fn update_active(&mut self) {
        let front = running::foreground_window()
            .and_then(|hwnd| self.windows.iter().find(|window| window.hwnd == hwnd))
            .and_then(|window| self.apps.iter().position(|app| app.owns(window)));
        self.front = front;
        let name = front.map_or("Desktop", |i| self.apps[i].name.as_str()).to_owned();
        self.menubar.set_app_name(&name);
        let rebuilt = self.active.len() != self.apps.len();
        if rebuilt {
            self.active = (0..self.apps.len())
                .map(|_| Animated::new(0.0, 0.15, 0.15))
                .collect();
        }
        for (i, active) in self.active.iter_mut().enumerate() {
            active.target = if Some(i) == front { 1.0 } else { 0.0 };
            if rebuilt {
                active.value = active.target;
            }
        }
        if rebuilt {
            self.redraw();
        } else {
            self.start_animating();
        }
    }

    /// Shows the hovered app's name above its icon, following the icon as it grows and
    /// bounces. The previews show the names of the windows instead, so they replace it.
    fn update_label(&mut self) {
        let hovered = self
            .hovered_icon
            .filter(|_| self.shown() && !self.preview.visible());
        let placed = hovered.and_then(|i| {
            Some((
                self.apps.get(i)?,
                *self.frame.lefts.get(i)?,
                *self.frame.sizes.get(i)?,
                self.lifts.get(i).copied().unwrap_or(0.0),
            ))
        });
        let Some((app, left, size, lift)) = placed else {
            self.label.hide();
            return;
        };
        let icon_bottom = (self.layout.height() - self.layout.pad) as f32;
        let icon_top = (icon_bottom - size - lift.min(icon_bottom - size).max(0.0)).round();
        let gap = (8.0 * self.scale).round() as i32;
        let center_x = self.position.x + (left + size / 2.0).round() as i32;
        let bottom = self.position.y + icon_top as i32 - gap;
        let screen = shell::primary_screen().monitor;
        let name = app.name.clone();
        self.label.show(&name, center_x, bottom, &screen);
    }

    fn start_animating(&mut self) {
        if !self.animating && !self.settled() {
            self.animating = true;
            self.last_tick = Instant::now();
        }
    }

    /// Draws the next frame. Returns a window whose restore animation just finished, for the
    /// caller to restore once the dock is no longer borrowed.
    fn tick(&mut self) -> Option<HWND> {
        let now = Instant::now();
        let elapsed = now.duration_since(self.last_tick).as_secs_f32();
        self.last_tick = now;
        self.magnify.step(elapsed);
        self.reveal.step(elapsed);
        for active in &mut self.active {
            active.step(elapsed);
        }
        self.redraw();
        self.floating.step(now);
        let restore = self.zoom.step(now);
        if self.settled() {
            self.animating = false;
        }
        restore
    }

    /// Looks at the taskbar's pins and the open windows again, rebuilding the dock if the set
    /// of apps changed. Returns true when the dock changed size and needs placing again.
    fn refresh(&mut self, reload_pins: bool) -> bool {
        // The dock is being rearranged by hand: look again once the icon is dropped.
        if self.drag.is_some() {
            self.refresh_waiting = Some(self.refresh_waiting.unwrap_or(false) || reload_pins);
            return false;
        }
        if reload_pins {
            self.pins = apps::pinned();
            // A pin taken out of the dock and then unpinned from the taskbar is forgotten, so
            // pinning it again brings it back. An empty list may be a failed read: keep all.
            if !self.pins.is_empty() {
                let pins = &self.pins;
                let before = self.list.removed.len();
                self.list
                    .removed
                    .retain(|key| pins.iter().any(|pin| pin.key() == *key));
                if self.list.removed.len() != before {
                    self.list.save();
                }
            }
        }
        let kept: Vec<apps::App> = self.list.kept.iter().map(apps::App::from_kept).collect();
        let docked = dock_list::docked(self.pins.clone(), kept, &self.list, apps::App::key);
        self.windows = running::taskbar_windows();
        let mut apps = apps::arrange(&docked, &self.windows, &mut self.unpinned_order);
        let (pinned, running_end) = (docked.len(), apps.len());
        apps.extend(self.folders.iter().cloned());
        let breaks = section_breaks(pinned, running_end);
        // A launched app whose new window has appeared stops bouncing.
        let now = Instant::now();
        for (key, launch) in &mut self.launches {
            let Some(app) = apps.iter().find(|app| app.key() == *key) else {
                continue;
            };
            let count = self.windows.iter().filter(|w| app.owns(w)).count();
            if count > launch.windows_before {
                launch.land(now);
            }
        }
        let running: Vec<bool> = apps
            .iter()
            .map(|app| self.windows.iter().any(|window| app.owns(window)))
            .collect();

        let keys: Vec<String> = apps.iter().map(apps::App::key).collect();
        let same_apps = keys == self.apps.iter().map(apps::App::key).collect::<Vec<_>>()
            && breaks == self.breaks;
        if let Some(index) = self.preview.app {
            if same_apps {
                self.show_preview(index);
            } else {
                self.hide_preview();
            }
        }
        if same_apps && running == self.running {
            return false;
        }
        self.running = running;
        if same_apps {
            self.redraw();
            return false;
        }

        self.icon_cache.retain(|key, _| keys.contains(key));
        self.icons = apps
            .iter()
            .map(|app| {
                let (layout, cache) = (&self.layout, &mut self.icon_cache);
                cache
                    .entry(app.key())
                    .or_insert_with(|| Rc::new(load_icon(app, layout)))
                    .clone()
            })
            .collect();
        let resized = apps.len() != self.apps.len() || breaks != self.breaks;
        self.apps = apps;
        self.breaks = breaks;
        self.docked_end = pinned;
        if resized {
            self.rebuild_layout();
        }
        self.redraw();
        resized
    }

    fn rebuild_layout(&mut self) {
        self.layout = new_layout(self.apps.len(), self.scale, &self.settings, &self.breaks);
        self.canvas = Pixmap::new(self.layout.width(), self.layout.window_height())
            .expect("dock size is valid");
        if let Some(surface) = Surface::new(self.canvas.width(), self.canvas.height()) {
            self.surface = surface;
        }
        self.frame = self.layout.frame(self.cursor, self.magnify.eased());
    }

    /// Looks whether the Recycle Bin filled up or emptied, and if so redraws its icon.
    fn check_recycle_bin(&mut self) {
        let full = apps::recycle_bin_full();
        if full == self.recycle_bin_full {
            return;
        }
        self.recycle_bin_full = full;
        let Some(index) = self
            .apps
            .iter()
            .position(|app| app.kind == apps::Kind::RecycleBin)
        else {
            return;
        };
        let icon = Rc::new(load_icon(&self.apps[index], &self.layout));
        self.icon_cache.insert(self.apps[index].key(), icon.clone());
        self.icons[index] = icon;
        self.redraw();
    }

    /// Takes on new settings. Returns whether the dock changed size, so it needs placing again.
    fn apply_settings(&mut self, settings: settings::Settings) -> bool {
        if settings == self.settings {
            return false;
        }
        self.settings = settings;
        self.hide_preview();
        self.rebuild_layout();
        // Icons are drawn from pictures loaded at the old size.
        self.icon_cache.clear();
        let layout = &self.layout;
        self.icons = self
            .apps
            .iter()
            .map(|app| {
                let icon = Rc::new(load_icon(app, layout));
                self.icon_cache.insert(app.key(), icon.clone());
                icon
            })
            .collect();
        self.redraw();
        true
    }

    /// Clicking an icon works like the taskbar: start the app if it isn't running, bring its
    /// window to the front, minimize it if it's already in front, and with several windows
    /// step through them. `new_window` (shift- or middle-click) always starts another one.
    fn click(&self, index: usize, new_window: bool) -> Option<Click> {
        let app = self.apps.get(index)?;
        if app.kind != apps::Kind::App {
            return Some(Click::Open(app.clone()));
        }
        let mut windows: Vec<HWND> = self
            .windows
            .iter()
            .filter(|window| app.owns(window))
            .map(|window| window.hwnd)
            .collect();
        if new_window || windows.is_empty() {
            return Some(Click::Launch(app.clone()));
        }
        if windows.len() == 1 {
            let only = windows[0];
            return Some(if running::is_in_front(only) {
                Click::Minimize(only)
            } else {
                Click::Activate(only)
            });
        }
        // A fixed order, so repeated clicks visit every window instead of bouncing between
        // the two most recent.
        let most_recent = windows[0];
        windows.sort_by_key(|hwnd| hwnd.0 as usize);
        let in_front = windows.iter().position(|&hwnd| running::is_in_front(hwnd));
        Some(Click::Activate(match in_front {
            Some(i) => windows[(i + 1) % windows.len()],
            None => most_recent,
        }))
    }

    /// Mice can report movement far more often than the screen refreshes, so a move only
    /// records where the pointer is; the next animation frame draws it.
    fn pointer_entered(&mut self, x: i32, y: i32) {
        self.cursor = x as f32;
        self.hover_icon(self.layout.hit(&self.frame, x, y));
        self.magnify.target = 1.0;
        self.reveal.target = 1.0;
        self.dirty = true;
        self.start_animating();
    }

    /// The pointer reached the bottom edge of the screen away from the dock: show it without
    /// magnifying anything.
    fn edge_reached(&mut self) {
        self.reveal.target = 1.0;
        self.start_animating();
    }

    /// The pointer left the dock. Windows also says this while the pointer is still over it
    /// (when a menu opens, or the dock changes size), so the magnification always resets and
    /// tracking starts afresh with the next mouse move; if the pointer is still there, that
    /// move magnifies again straight away.
    fn pointer_left_dock(&mut self) {
        self.tracking = false;
        // While a button is down the dock holds the pointer; it looks again on release.
        if self.press.is_some() || self.drag.is_some() {
            return;
        }
        self.magnify.target = 0.0;
        self.hovered_icon = None;
        self.label.hide();
        self.stop_timer(PREVIEW_SHOW_TIMER);
        if self.preview.visible() {
            self.start_timer(PREVIEW_HIDE_TIMER, PREVIEW_HIDE_MS);
        }
        self.hide_unless_pointer_near();
    }

    fn start_timer(&self, id: usize, ms: u32) {
        unsafe { SetTimer(Some(self.hwnd), id, ms, None) };
    }

    fn stop_timer(&self, id: usize) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), id);
        }
    }

    /// The pointer moved onto icon `index` (or between icons). With previews already open
    /// they follow straight away; otherwise they appear once the pointer has rested a moment.
    fn hover_icon(&mut self, index: Option<usize>) {
        if self.drag.is_some() {
            return;
        }
        self.stop_timer(PREVIEW_HIDE_TIMER);
        let Some(index) = index else { return };
        if self.hovered_icon == Some(index) {
            return;
        }
        self.hovered_icon = Some(index);
        if self.preview.visible() {
            self.show_preview(index);
        } else {
            self.start_timer(PREVIEW_SHOW_TIMER, PREVIEW_SHOW_MS);
        }
        self.update_label();
    }

    /// Opens the previews for icon `index` above it, or closes them if it has no windows.
    fn show_preview(&mut self, index: usize) {
        let windows = self.app_windows(index);
        if windows.is_empty() || !self.shown() {
            self.preview.hide();
            return;
        }
        let (Some(&left), Some(&size)) = (self.frame.lefts.get(index), self.frame.sizes.get(index))
        else {
            return;
        };
        let anchor_x = self.position.x + (left + size / 2.0).round() as i32;
        // Just above where a fully magnified icon reaches, so the two never overlap.
        let icon_top = self.layout.height() - self.layout.pad - self.layout.big;
        let gap = (6.0 * self.scale).round() as i32;
        let bottom = self.position.y + icon_top as i32 - gap;
        let screen = shell::primary_screen().monitor;
        let icon = self.icons.get(index).and_then(|icon| icon.large.clone());
        self.preview
            .show(index, &windows, icon.as_ref(), anchor_x, bottom, &screen);
        self.update_label();
    }

    fn hide_preview(&mut self) {
        self.stop_timer(PREVIEW_SHOW_TIMER);
        self.stop_timer(PREVIEW_HIDE_TIMER);
        self.preview.hide();
        self.tracking_preview = false;
        self.update_label();
    }

    /// The windows of icon `index`, front to back.
    fn app_windows(&self, index: usize) -> Vec<HWND> {
        let Some(app) = self.apps.get(index) else {
            return Vec::new();
        };
        self.windows
            .iter()
            .filter(|window| app.owns(window))
            .map(|window| window.hwnd)
            .collect()
    }

    fn preview_icon(&self) -> Option<Pixmap> {
        let index = self.preview.app?;
        self.icons.get(index).and_then(|icon| icon.large.clone())
    }

    /// The pointer left the bottom edge strip: stay up if it went onto the dock.
    fn pointer_left_edge(&mut self) {
        if !self.tracking {
            self.hide_unless_pointer_near();
        }
    }

    /// With auto-hide on, slides the dock away unless the pointer is over the bar or on the
    /// bottom row of the screen. Decided by position, since asking Windows which window is
    /// under the pointer can name the dock for its transparent parts too.
    fn hide_unless_pointer_near(&mut self) {
        if self.autohide && !self.preview.visible() {
            let mut cursor = POINT::default();
            unsafe {
                let _ = GetCursorPos(&mut cursor);
            }
            let (x, y) = (
                (cursor.x - self.position.x) as f32,
                (cursor.y - self.position.y) as f32,
            );
            let (left, top, right, bottom) = self.layout.bar_bounds(&self.frame);
            let over_bar = x >= left && x < right && y >= top && y < bottom;
            let on_bottom_row =
                cursor.y >= self.position.y + self.layout.window_height() as i32 - 1;
            if !over_bar && !on_bottom_row {
                self.reveal.target = 0.0;
            }
        }
        self.start_animating();
    }
}

fn new_layout(
    count: usize,
    scale: f32,
    settings: &settings::Settings,
    breaks: &[usize],
) -> render::Layout {
    render::Layout::new(
        count,
        scale,
        settings.icon_size,
        settings.magnification,
        breaks,
    )
}

/// Dividers between the sections: the pinned apps (the first `pinned`), the running apps that
/// aren't pinned (up to `running_end`), and the folders. An empty section gets no divider.
fn section_breaks(pinned: usize, running_end: usize) -> Vec<usize> {
    let mut breaks = Vec::new();
    if pinned > 0 && running_end > pinned {
        breaks.push(pinned);
    }
    if running_end > 0 {
        breaks.push(running_end);
    }
    breaks
}

fn load_icon(app: &apps::App, layout: &render::Layout) -> render::Icon {
    let item = app.shell_item();
    render::Icon {
        small: item
            .as_ref()
            .and_then(|item| icons::load(item, layout.icon)),
        large: item.as_ref().and_then(|item| icons::load(item, layout.big)),
    }
}

thread_local! {
    static DOCK: RefCell<Option<Dock>> = const { RefCell::new(None) };
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
}

/// Runs `f` on the dock if it exists and isn't already in use further up the stack. Some
/// Win32 calls send messages straight back into the window procedure, so a nested message
/// is skipped rather than allowed to panic on a double borrow.
fn with_dock<R>(f: impl FnOnce(&mut Dock) -> R) -> Option<R> {
    DOCK.with(|cell| {
        let mut dock = cell.try_borrow_mut().ok()?;
        dock.as_mut().map(f)
    })
}

fn main() -> windows::core::Result<()> {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        shell::show_taskbar_now();
        default_hook(info);
    }));

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // OLE rather than plain COM, so files can be dragged onto the dock.
        OleInitialize(None)?;

        let instance = GetModuleHandleW(None)?;
        let cursor = LoadCursorW(None, IDC_ARROW)?;
        for (name, procedure) in [
            (w!("LimaniDock"), window_proc as WindowProc),
            (w!("LimaniEdge"), edge_proc as WindowProc),
            (w!("LimaniPreview"), preview_proc as WindowProc),
        ] {
            RegisterClassExW(&WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(procedure),
                hInstance: instance.into(),
                hCursor: cursor,
                lpszClassName: name,
                ..Default::default()
            });
        }
        TASKBAR_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));

        let style = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE;
        let create = |class: PCWSTR| {
            CreateWindowExW(
                style,
                class,
                w!("Limani"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance.into()),
                None,
            )
        };
        // An ordinary window, not a layered one: the window picture fills it completely.
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(plain_proc),
            hInstance: instance.into(),
            hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
            lpszClassName: w!("LimaniZoom"),
            ..Default::default()
        });
        let zoom_window = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            w!("LimaniZoom"),
            w!("Limani"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        // The pointer passes straight through the label to whatever is below.
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(plain_proc),
            hInstance: instance.into(),
            lpszClassName: w!("LimaniLabel"),
            ..Default::default()
        });
        let label_window = || {
            CreateWindowExW(
                style | WS_EX_TRANSPARENT,
                w!("LimaniLabel"),
                w!("Limani"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance.into()),
                None,
            )
        };
        let tooltip_window = label_window()?;
        let floating_window = label_window()?;
        let label_window = label_window()?;
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(menubar_proc),
            hInstance: instance.into(),
            hCursor: cursor,
            lpszClassName: w!("LimaniMenuBar"),
            ..Default::default()
        });
        let menubar_window = create(w!("LimaniMenuBar"))?;
        // Named like the taskbar, so apps hand the dock their tray icons. Never shown.
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(tray::tray_proc),
            hInstance: instance.into(),
            lpszClassName: w!("Shell_TrayWnd"),
            ..Default::default()
        });
        let tray_window = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            w!("Shell_TrayWnd"),
            w!(""),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        // Explorer's taskbar holds its tray in a child window of this class; some apps look
        // for it.
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(tray::tray_proc),
            hInstance: instance.into(),
            lpszClassName: w!("TrayNotifyWnd"),
            ..Default::default()
        });
        let _ = CreateWindowExW(
            Default::default(),
            w!("TrayNotifyWnd"),
            None,
            WS_CHILD,
            0,
            0,
            0,
            0,
            Some(tray_window),
            None,
            Some(instance.into()),
            None,
        );
        let edge = create(w!("LimaniEdge"))?;
        let preview_window = create(w!("LimaniPreview"))?;
        let hwnd = create(w!("LimaniDock"))?;

        let scale = GetDpiForSystem() as f32 / 96.0;
        let preview = preview::Preview::new(preview_window, scale);
        let settings = settings::Settings::load();
        let layout = new_layout(0, scale, &settings, &[]);
        let canvas =
            Pixmap::new(layout.width(), layout.window_height()).expect("dock size is valid");
        let surface = Surface::new(canvas.width(), canvas.height()).expect("drawing surface");
        DOCK.with_borrow_mut(|dock| {
            *dock = Some(Dock {
                hwnd,
                edge,
                preview,
                hovered_icon: None,
                label: label::Label::new(label_window, scale),
                lifts: Vec::new(),
                tracking_preview: false,
                scale,
                settings,
                pins: Vec::new(),
                apps: Vec::new(),
                folders: apps::folders(),
                breaks: Vec::new(),
                list: dock_list::DockList::load(),
                docked_end: 0,
                recycle_bin_full: apps::recycle_bin_full(),
                unpinned_order: Vec::new(),
                windows: Vec::new(),
                icons: Vec::new(),
                icon_cache: HashMap::new(),
                running: Vec::new(),
                active: Vec::new(),
                front: None,
                menubar: menubar::MenuBar::new(menubar_window, scale),
                tooltip: label::Label::new(tooltip_window, scale),
                status: status::Reader::new(),
                frame: layout.rest(),
                layout,
                canvas,
                surface,
                position: POINT::default(),
                cursor: 0.0,
                tracking: false,
                magnify: Animated::new(0.0, 0.15, 0.2),
                reveal: Animated::new(1.0, 0.2, 0.25),
                animating: false,
                launches: HashMap::new(),
                zoom: zoom::Zoom::new(zoom_window),
                quiet_windows: Vec::new(),
                animation_was_on: false,
                press: None,
                drag: None,
                floating: drag::Floating::new(floating_window),
                refresh_waiting: None,
                dirty: false,
                last_tick: Instant::now(),
                autohide: shell::taskbar_autohides(),
                fullscreen: false,
                reserving: false,
                work_area_retries: 0,
                last_work_area_set: Instant::now(),
            })
        });

        with_dock(|d| {
            d.refresh(true);
            d.update_active();
        });
        shell::register_appbar(hwnd, WM_APPBAR);
        running::watch(hwnd, WM_WINDOWS_CHANGED, WM_FOCUS_CHANGED);
        shell::hide_taskbar();
        fit_to_screen(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        with_dock(|d| {
            let status = d.status.read();
            d.menubar.set_status(status);
        });
        let _ = ShowWindow(menubar_window, SW_SHOWNOACTIVATE);
        SetTimer(
            Some(menubar_window),
            CLOCK_TIMER,
            menubar::ms_to_next_minute(),
            None,
        );
        SetTimer(Some(menubar_window), STATUS_TIMER, STATUS_MS, None);
        let icon_size = with_dock(|d| d.menubar.tray_icon_size()).unwrap_or(16);
        tray::start(tray_window, menubar_window, WM_TRAY_CHANGED, icon_size);
        SetTimer(Some(hwnd), STARTUP_HIDE_TIMER, STARTUP_HIDE_MS, None);

        let _ = RegisterDragDrop(
            hwnd,
            &drop::DockDrop::new(drop::Host {
                over: files_over,
                leave: files_left,
                open: files_open,
            }),
        );
        run_message_loop(hwnd);
    }
    Ok(())
}

type WindowProc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

/// The usual message loop, but also woken by the pin-list watcher so the dock follows pins
/// and unpins as they happen. Both wait without using any CPU.
fn run_message_loop(hwnd: HWND) {
    let pins = apps::PinWatch::new();
    let settings_watch = settings::SettingsWatch::new();
    let events: Vec<_> = pins
        .iter()
        .map(|watch| watch.event)
        .chain(settings_watch.iter().map(|watch| watch.event))
        .collect();
    let mut msg = MSG::default();
    loop {
        // While something moves, draw one frame per screen refresh: wait for the compositor's
        // next frame, take in whatever input arrived meanwhile, then draw. At rest, sleep until
        // a message or a pin change arrives.
        let animating = with_dock(|d| d.animating).unwrap_or(false);
        if animating {
            unsafe {
                let _ = DwmFlush();
            }
        }
        let wait = if animating { 0 } else { INFINITE };
        let woke = unsafe { MsgWaitForMultipleObjects(Some(&events), false, wait, QS_ALLINPUT) };
        let signalled = (woke.0 - WAIT_OBJECT_0.0) as usize;
        if signalled < events.len() {
            let event = events[signalled];
            if let Some(watch) = pins.as_ref().filter(|watch| watch.event == event) {
                watch.arm();
                schedule_refresh(hwnd, true);
            } else if let Some(watch) = &settings_watch {
                watch.arm();
                unsafe { SetTimer(Some(hwnd), SETTINGS_TIMER, SETTINGS_MS, None) };
            }
            continue;
        }
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    return;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        let restore = with_dock(|d| if d.animating { d.tick() } else { None }).flatten();
        if let Some(window) = restore {
            with_dock(|d| d.quiet(window));
            running::activate(window);
        }
    }
}

thread_local! {
    static PINS_DIRTY: Cell<bool> = const { Cell::new(false) };
}

/// Looks at apps and windows again once the current burst of changes has passed.
fn schedule_refresh(hwnd: HWND, pins_changed: bool) {
    if pins_changed {
        PINS_DIRTY.set(true);
    }
    unsafe { SetTimer(Some(hwnd), APPS_TIMER, APPS_MS, None) };
}

fn refresh(hwnd: HWND) {
    let reload_pins = PINS_DIRTY.replace(false);
    let resized = with_dock(|d| {
        let resized = d.refresh(reload_pins);
        d.update_active();
        resized
    });
    if resized.unwrap_or(false) {
        fit_to_screen(hwnd);
    }
}

/// Places the dock on the primary screen and follows the taskbar auto-hide setting. With
/// auto-hide off, the hidden taskbar still holds its strip of the work area, so the dock
/// claims the bottom of the screen for itself instead and maximized windows stop above it.
fn fit_to_screen(hwnd: HWND) {
    let autohide = shell::taskbar_autohides();
    let screen = shell::primary_screen();
    let Some((reserved, top_reserved, width, height, reserving, retries, edge, fullscreen)) = with_dock(|d| {
        if d.last_work_area_set.elapsed().as_secs() >= 5 {
            d.work_area_retries = 0;
        }
        (
            d.layout.reserved() as i32,
            d.menubar.height(),
            d.layout.width() as i32,
            d.layout.window_height() as i32,
            d.reserving,
            d.work_area_retries,
            d.edge,
            d.fullscreen,
        )
    }) else {
        return;
    };

    // The menu bar always takes the top of the screen. With auto-hide on, the shell manages
    // the bottom of the work area; only undo what the dock took.
    let wanted_top = screen.monitor.top + top_reserved;
    let wanted_bottom = if autohide && !reserving {
        screen.work.bottom
    } else if autohide {
        screen.monitor.bottom
    } else {
        screen.monitor.bottom - reserved
    };
    if (screen.work.top != wanted_top || screen.work.bottom != wanted_bottom)
        && retries < MAX_WORK_AREA_RETRIES
    {
        with_dock(|d| {
            d.work_area_retries += 1;
            d.last_work_area_set = Instant::now();
        });
        shell::set_work_area(RECT {
            top: wanted_top,
            bottom: wanted_bottom,
            ..screen.work
        });
    }

    place_edge(edge, &screen.monitor, autohide && !fullscreen);

    with_dock(|d| {
        d.menubar.place(&screen.monitor);
        let switched = d.autohide != autohide;
        d.autohide = autohide;
        d.reserving = !autohide;
        d.position = POINT {
            x: screen.work.left + (screen.work.right - screen.work.left - width) / 2,
            y: screen.monitor.bottom - height,
        };
        if switched {
            d.reveal.target = if autohide && !d.tracking { 0.0 } else { 1.0 };
            d.start_animating();
        }
        d.redraw();
    });
    // Keep the dock above the edge strip where they overlap.
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

/// Lays the edge strip along the whole bottom row of the screen. It's drawn with the faintest
/// possible alpha: invisible, but solid enough for the pointer to land on.
fn place_edge(edge: HWND, monitor: &RECT, visible: bool) {
    unsafe {
        if !visible {
            let _ = ShowWindow(edge, SW_HIDE);
            return;
        }
        let width = (monitor.right - monitor.left) as u32;
        if let (Some(mut strip), Some(surface)) = (Pixmap::new(width, 1), Surface::new(width, 1)) {
            strip.fill(Color::from_rgba8(0, 0, 0, 1));
            let position = POINT {
                x: monitor.left,
                y: monitor.bottom - 1,
            };
            surface.present(edge, &strip, position);
        }
        let _ = ShowWindow(edge, SW_SHOWNOACTIVATE);
    }
}

/// Looks at the screen once the current burst of notifications has gone quiet. Setting the
/// timer again pushes the check back.
fn check_soon(hwnd: HWND) {
    unsafe { SetTimer(Some(hwnd), CHECK_TIMER, CHECK_MS, None) };
}

fn check(hwnd: HWND) {
    let switched = with_dock(|d| d.autohide != shell::taskbar_autohides()).unwrap_or(false);
    if switched {
        // Let Explorer finish moving its taskbar for the new setting before hiding it again.
        shell::restore_taskbar();
        unsafe { SetTimer(Some(hwnd), SETTLE_TIMER, SETTLE_MS, None) };
    } else {
        fit_to_screen(hwnd);
    }
}

fn shut_down(hwnd: HWND) {
    with_dock(|d| d.restore_animations());
    unsafe {
        let _ = RevokeDragDrop(hwnd);
    }
    shell::restore_taskbar();
    shell::unregister_appbar(hwnd);
    // Hand back exactly the area the shell itself would leave free: the menu bar's strip at
    // the top, and the dock's at the bottom if it took one.
    let screen = shell::primary_screen();
    let bottom = if with_dock(|d| d.reserving).unwrap_or(false) {
        shell::taskbar_top().unwrap_or(screen.monitor.bottom)
    } else {
        screen.work.bottom
    };
    shell::set_work_area(RECT {
        top: screen.monitor.top,
        bottom,
        ..screen.work
    });
}

/// Reads the settings file again and takes on whatever changed.
fn reload_settings(hwnd: HWND) {
    let settings = settings::Settings::load();
    if with_dock(|d| d.apply_settings(settings)).unwrap_or(false) {
        fit_to_screen(hwnd);
    }
}

/// Saves the settings and applies them straight away, without waiting for the file watcher.
fn change_settings(hwnd: HWND, change: impl FnOnce(&mut settings::Settings)) {
    let Some(mut settings) = with_dock(|d| d.settings) else {
        return;
    };
    change(&mut settings);
    settings.save();
    if with_dock(|d| d.apply_settings(settings)).unwrap_or(false) {
        fit_to_screen(hwnd);
    }
}

/// A submenu of presets, the one matching `current` ticked.
unsafe fn preset_menu(presets: &[(&str, f32)], first_id: usize, current: f32) -> Option<HMENU> {
    let menu = unsafe { CreatePopupMenu() }.ok()?;
    for (i, (name, value)) in presets.iter().enumerate() {
        let checked = if (value - current).abs() < 0.001 {
            MF_CHECKED
        } else {
            MF_UNCHECKED
        };
        let name = HSTRING::from(*name);
        unsafe {
            let _ = AppendMenuW(menu, MF_STRING | checked, first_id + i, &name);
        }
    }
    Some(menu)
}

fn show_menu(hwnd: HWND) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let current = with_dock(|d| d.settings).unwrap_or_default();
        if let Some(sizes) = preset_menu(&settings::ICON_SIZES, MENU_SIZE, current.icon_size) {
            let _ = AppendMenuW(menu, MF_POPUP, sizes.0 as usize, w!("Icon size"));
        }
        if let Some(magnify) = preset_menu(
            &settings::MAGNIFICATIONS,
            MENU_MAGNIFY,
            current.magnification,
        ) {
            let _ = AppendMenuW(menu, MF_POPUP, magnify.0 as usize, w!("Magnification"));
        }
        let autohide = if shell::taskbar_autohides() {
            MF_CHECKED
        } else {
            MF_UNCHECKED
        };
        let _ = AppendMenuW(
            menu,
            MF_STRING | autohide,
            MENU_AUTOHIDE,
            w!("Automatically hide"),
        );
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            MENU_EDIT_SETTINGS,
            w!("Open settings file"),
        );
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, MENU_QUIT, w!("Quit Limani"));
        let mut cursor = POINT::default();
        let _ = GetCursorPos(&mut cursor);
        let _ = SetForegroundWindow(hwnd);
        let choice = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_BOTTOMALIGN,
            cursor.x,
            cursor.y,
            None,
            hwnd,
            None,
        );
        // Destroying the menu destroys its submenus too.
        let _ = DestroyMenu(menu);
        let choice = choice.0 as usize;
        let preset = |first: usize, presets: &[(&str, f32)]| {
            choice
                .checked_sub(first)
                .and_then(|i| presets.get(i))
                .map(|(_, value)| *value)
        };
        if choice == MENU_QUIT {
            let _ = DestroyWindow(hwnd);
        } else if choice == MENU_AUTOHIDE {
            shell::set_taskbar_autohide(!shell::taskbar_autohides());
        } else if choice == MENU_EDIT_SETTINGS {
            if let Some(path) = settings::path() {
                // Make sure there's a file to open.
                let _ = settings::Settings::load();
                ShellExecuteW(
                    None,
                    w!("open"),
                    &HSTRING::from(path.as_path()),
                    None,
                    None,
                    SW_SHOWNORMAL,
                );
            }
        } else if let Some(size) = preset(MENU_SIZE, &settings::ICON_SIZES) {
            change_settings(hwnd, |s| s.icon_size = size);
        } else if let Some(magnify) = preset(MENU_MAGNIFY, &settings::MAGNIFICATIONS) {
            change_settings(hwnd, |s| s.magnification = magnify);
        }
    }
}

fn cursor_from(lparam: LPARAM) -> (i32, i32) {
    let x = (lparam.0 & 0xFFFF) as u16 as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
    (x, y)
}

/// A leave that arrives while the dock is busy further up the stack (loading an icon can let
/// messages through) is queued again rather than lost, so the dock never stays magnified or
/// shown waiting for a leave that already happened.
fn retry_later(hwnd: HWND, message: u32) {
    unsafe {
        let _ = PostMessageW(Some(hwnd), message, WPARAM(0), LPARAM(0));
    }
}

fn track_leave(hwnd: HWND) {
    let mut track = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    unsafe {
        let _ = TrackMouseEvent(&mut track);
    }
}

fn click_icon(lparam: LPARAM, new_window: bool) {
    let (x, y) = cursor_from(lparam);
    let mut stack = None;
    let action = with_dock(|d| {
        d.hide_preview();
        let index = d.shown().then(|| d.layout.hit(&d.frame, x, y)).flatten()?;
        // Downloads opens as a stack of its newest files, as on macOS.
        if d.apps[index].kind == apps::Kind::Downloads {
            stack = Some((d.hwnd, index));
            return None;
        }
        let action = d.click(index, new_window);
        match action {
            Some(Click::Launch(_)) => d.bounce(index),
            // A minimized window grows out of its icon, and is restored when it arrives.
            Some(Click::Activate(window))
                if unsafe { IsIconic(window).as_bool() } && d.zoom_restore(index, window) =>
            {
                return None;
            }
            Some(Click::Minimize(window)) => d.zoom_minimize(index, window),
            _ => {}
        }
        action
    })
    .flatten();
    if let Some((hwnd, index)) = stack {
        icon_menu(hwnd, index);
        return;
    }
    match action {
        Some(Click::Launch(app)) | Some(Click::Open(app)) => app.launch(),
        Some(Click::Activate(window)) => running::activate(window),
        Some(Click::Minimize(window)) => running::minimize(window),
        None => {}
    }
}

const ICON_OPEN: usize = 1;
const ICON_KEEP: usize = 2;
const ICON_SHOW_FILE: usize = 3;
const ICON_HIDE: usize = 4;
const ICON_QUIT: usize = 5;
const ICON_OPEN_FOLDER: usize = 6;
const ICON_EMPTY_BIN: usize = 7;
/// Menu ids of the app's windows, in the order listed.
const ICON_WINDOW: usize = 100;
/// Menu ids of the newest downloads, in the order listed.
const ICON_FILE: usize = 200;
/// How many windows or downloads a dock menu lists.
const MENU_ITEMS: usize = 12;

/// What a dock icon's menu needs, read while the dock is borrowed.
struct IconMenu {
    app: apps::App,
    windows: Vec<HWND>,
    /// Kept in the dock, rather than shown only while running.
    docked: bool,
    /// Where the menu opens: centred above the icon.
    at: POINT,
}

/// Menu text that shows `&` as itself, shortened to a sensible length.
fn menu_text(text: &str) -> HSTRING {
    const LONGEST: usize = 60;
    let mut short: String = text.chars().take(LONGEST).collect();
    if text.chars().count() > LONGEST {
        short.pop();
        short.push('…');
    }
    HSTRING::from(short.replace('&', "&&"))
}

/// The newest files in a folder, newest first, leaving out hidden ones like desktop.ini.
fn newest_files(folder: &str, count: usize) -> Vec<std::path::PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut files: Vec<(std::time::SystemTime, std::path::PathBuf)> = entries
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if name.starts_with('.') || name == "desktop.ini" || name.ends_with(".crdownload")
                || name.ends_with(".part") || name.ends_with(".tmp")
            {
                return None;
            }
            let modified = entry.metadata().ok()?.modified().ok()?;
            Some((modified, entry.path()))
        })
        .collect();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    files.into_iter().take(count).map(|(_, path)| path).collect()
}

/// The menu of dock icon `index`, as on macOS: an app's windows, opening it, keeping it in the
/// dock, showing it in File Explorer, hiding and quitting; a folder's contents.
fn icon_menu(hwnd: HWND, index: usize) {
    let Some(info) = with_dock(|d| {
        let app = d.apps.get(index)?.clone();
        let icon = d.icon_rect(index)?;
        let gap = (8.0 * d.scale).round() as i32;
        Some(IconMenu {
            windows: d.app_windows(index),
            docked: index < d.docked_end,
            at: POINT {
                x: (icon.left + icon.right) / 2,
                y: icon.top - gap,
            },
            app,
        })
    })
    .flatten() else {
        return;
    };
    let IconMenu {
        app,
        windows,
        docked,
        at,
    } = info;
    let files = match &app.target {
        apps::Target::Parsing(folder) if app.kind == apps::Kind::Downloads => {
            newest_files(folder, MENU_ITEMS)
        }
        _ => Vec::new(),
    };

    let choice = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let separator = |menu| {
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        };
        match app.kind {
            apps::Kind::App => {
                let front = running::foreground_window();
                for (i, &window) in windows.iter().take(MENU_ITEMS).enumerate() {
                    let title = preview::window_title(window);
                    let title = if title.trim().is_empty() { app.name.clone() } else { title };
                    let checked = if Some(window) == front { MF_CHECKED } else { MF_UNCHECKED };
                    let _ = AppendMenuW(menu, MF_STRING | checked, ICON_WINDOW + i, &menu_text(&title));
                }
                if !windows.is_empty() {
                    separator(menu);
                }
                let open = if windows.is_empty() { w!("Open") } else { w!("New Window") };
                let _ = AppendMenuW(menu, MF_STRING, ICON_OPEN, open);
                separator(menu);
                if let Ok(options) = CreatePopupMenu() {
                    let keep = if docked { MF_CHECKED } else { MF_UNCHECKED };
                    let _ = AppendMenuW(options, MF_STRING | keep, ICON_KEEP, w!("Keep in Dock"));
                    let show = if app.file().is_some() { MF_ENABLED } else { MF_GRAYED };
                    let _ = AppendMenuW(
                        options,
                        MF_STRING | show,
                        ICON_SHOW_FILE,
                        w!("Show in File Explorer"),
                    );
                    let _ = AppendMenuW(menu, MF_POPUP, options.0 as usize, w!("Options"));
                }
                if !windows.is_empty() {
                    separator(menu);
                    let _ = AppendMenuW(menu, MF_STRING, ICON_HIDE, w!("Hide"));
                    let _ = AppendMenuW(menu, MF_STRING, ICON_QUIT, w!("Quit"));
                }
            }
            apps::Kind::Downloads => {
                for (i, file) in files.iter().enumerate() {
                    let name = file
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let _ = AppendMenuW(menu, MF_STRING, ICON_FILE + i, &menu_text(&name));
                }
                if files.is_empty() {
                    let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, w!("No downloads"));
                }
                separator(menu);
                let _ = AppendMenuW(menu, MF_STRING, ICON_OPEN_FOLDER, w!("Open in File Explorer"));
            }
            apps::Kind::RecycleBin => {
                let _ = AppendMenuW(menu, MF_STRING, ICON_OPEN, w!("Open"));
                separator(menu);
                let empty = if apps::recycle_bin_full() { MF_ENABLED } else { MF_GRAYED };
                let _ = AppendMenuW(
                    menu,
                    MF_STRING | empty,
                    ICON_EMPTY_BIN,
                    w!("Empty Recycle Bin"),
                );
            }
        }
        let _ = SetForegroundWindow(hwnd);
        let choice = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_BOTTOMALIGN | TPM_CENTERALIGN,
            at.x,
            at.y,
            None,
            hwnd,
            None,
        );
        // Destroying the menu destroys its submenu too.
        let _ = DestroyMenu(menu);
        choice.0 as usize
    };

    match choice {
        0 => {}
        ICON_OPEN => {
            if app.kind == apps::Kind::App && windows.is_empty() {
                with_dock(|d| d.bounce(index));
            }
            app.launch();
        }
        ICON_KEEP => keep_in_dock(hwnd, &app, !docked),
        ICON_SHOW_FILE => {
            if let Some(file) = app.file() {
                shell::show_in_explorer(&file);
            }
        }
        ICON_HIDE => windows.iter().for_each(|&window| running::minimize(window)),
        ICON_QUIT => windows.iter().for_each(|&window| unsafe {
            let _ = PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0));
        }),
        ICON_OPEN_FOLDER => app.launch(),
        ICON_EMPTY_BIN => shell::empty_recycle_bin(hwnd),
        id if (ICON_WINDOW..ICON_WINDOW + MENU_ITEMS).contains(&id) => {
            if let Some(&window) = windows.get(id - ICON_WINDOW) {
                running::activate(window);
            }
        }
        id if (ICON_FILE..ICON_FILE + MENU_ITEMS).contains(&id) => {
            if let Some(file) = files.get(id - ICON_FILE) {
                let file = HSTRING::from(file.as_path());
                shell::open(PCWSTR(file.as_ptr()));
            }
        }
        _ => {}
    }
}

/// Files being dragged are at screen point `at`: the dock magnifies under them as under the
/// pointer, and names the icon they'd be dropped on.
fn files_over(at: POINT) -> Option<(usize, Option<IShellItem>)> {
    with_dock(|d| {
        let (x, y) = (at.x - d.position.x, at.y - d.position.y);
        if !d.tracking {
            d.reveal.target = 1.0;
        }
        d.cursor = x as f32;
        d.magnify.target = 1.0;
        d.dirty = true;
        d.start_animating();
        let index = d.shown().then(|| d.layout.hit(&d.frame, x, y)).flatten()?;
        if d.hovered_icon != Some(index) {
            d.hovered_icon = Some(index);
            d.update_label();
        }
        let app = d.apps.get(index)?;
        // The folders hand the files to the shell; apps are given them by the dock.
        let folder = match app.kind {
            apps::Kind::App => None,
            _ => Some(app.shell_item()?),
        };
        Some((index, folder))
    })
    .flatten()
}

/// The dragged files left the dock, or were dropped.
fn files_left() {
    with_dock(|d| {
        d.hovered_icon = None;
        d.update_label();
        d.pointer_left_dock();
    });
}

/// Files were dropped on app icon `index`: it opens them, bouncing if it has to start up.
fn files_open(index: usize, data: &IDataObject) -> bool {
    let Some((app, running)) = with_dock(|d| {
        let app = d.apps.get(index)?.clone();
        Some((app, d.running.get(index).copied().unwrap_or(false)))
    })
    .flatten() else {
        return false;
    };
    let opened = app.open_files(data);
    if opened && !running {
        with_dock(|d| d.bounce(index));
    }
    opened
}

/// Carries out a drop, then lets the dock catch up with whatever changed while dragging.
fn finish_drop(hwnd: HWND, action: DropAction) {
    match action {
        DropAction::Remove(app) => keep_in_dock(hwnd, &app, false),
        DropAction::Keep(app, to) => {
            keep_in_dock(hwnd, &app, true);
            // It joined at the end of the kept apps; move it to where it was dropped.
            let resized = with_dock(|d| {
                let key = app.key();
                let mut order: Vec<String> =
                    d.apps[..d.docked_end].iter().map(apps::App::key).collect();
                if let Some(from) = order.iter().position(|k| *k == key) {
                    let to = to.min(order.len() - 1);
                    drag::move_item(&mut order, from, to);
                }
                d.list.order = order;
                d.list.save();
                d.refresh(false)
            })
            .unwrap_or(false);
            if resized {
                fit_to_screen(hwnd);
            }
        }
        DropAction::Reorder => {
            with_dock(|d| {
                d.list.order = d.apps[..d.docked_end].iter().map(apps::App::key).collect();
                d.list.save();
            });
        }
        DropAction::Cancel => {
            // Put back anything that moved aside while dragging.
            with_dock(|d| {
                d.refresh_waiting.get_or_insert(false);
            });
        }
    }
    let resized = with_dock(|d| {
        let resized = d.refresh_after_drag();
        // The pointer may have been let go anywhere: look where it is now.
        d.pointer_left_dock();
        resized
    })
    .unwrap_or(false);
    if resized {
        fit_to_screen(hwnd);
    }
}

/// Keeps `app` in the dock, or takes it out: a taskbar pin is only hidden from the dock, an
/// app kept by the dock is forgotten. A running app stays until it closes, as on macOS.
fn keep_in_dock(hwnd: HWND, app: &apps::App, keep: bool) {
    let resized = with_dock(|d| {
        let key = app.key();
        if keep {
            d.list.removed.retain(|k| *k != key);
            let pinned = d.pins.iter().any(|pin| pin.key() == key);
            if !pinned && !d.list.kept.iter().any(|k| apps::App::from_kept(k).key() == key) {
                let Some(kept) = app.to_kept() else {
                    return false;
                };
                d.list.kept.push(kept);
            }
        } else {
            d.list.kept.retain(|k| apps::App::from_kept(k).key() != key);
            if d.pins.iter().any(|pin| pin.key() == key) && !d.list.removed.contains(&key) {
                d.list.removed.push(key.clone());
            }
            d.list.order.retain(|k| *k != key);
        }
        d.list.save();
        d.refresh(false)
    })
    .unwrap_or(false);
    if resized {
        fit_to_screen(hwnd);
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_LBUTTONDOWN => {
            let (x, y) = cursor_from(lparam);
            if with_dock(|d| d.press_icon(x, y)).unwrap_or(false) {
                // Keep getting the pointer's moves even outside the dock, for dragging.
                unsafe { SetCapture(hwnd) };
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = cursor_from(lparam);
            let dropped = with_dock(|d| {
                d.press = None;
                d.drag.is_some().then(|| d.drop_icon(x, y))
            })
            .flatten();
            unsafe {
                let _ = ReleaseCapture();
            }
            match dropped {
                Some(action) => finish_drop(hwnd, action),
                None => {
                    let shift = wparam.0 & MK_SHIFT != 0;
                    click_icon(lparam, shift);
                }
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            let cancelled = with_dock(|d| {
                let dragging = d.drag.is_some();
                d.cancel_drag();
                dragging
            })
            .unwrap_or(false);
            if cancelled {
                finish_drop(hwnd, DropAction::Cancel);
            }
            LRESULT(0)
        }
        WM_MBUTTONUP => {
            click_icon(lparam, true);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = cursor_from(lparam);
            let start_tracking = with_dock(|d| {
                d.drag_to(x, y);
                d.pointer_entered(x, y);
                !std::mem::replace(&mut d.tracking, true)
            })
            .unwrap_or(false);
            if start_tracking {
                track_leave(hwnd);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            if with_dock(|d| d.pointer_left_dock()).is_none() {
                retry_later(hwnd, message);
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == STARTUP_HIDE_TIMER => {
            unsafe {
                let _ = KillTimer(Some(hwnd), STARTUP_HIDE_TIMER);
            }
            with_dock(|d| {
                if d.autohide && !d.tracking {
                    d.reveal.target = 0.0;
                    d.start_animating();
                }
            });
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == SETTLE_TIMER => {
            unsafe {
                let _ = KillTimer(Some(hwnd), SETTLE_TIMER);
            }
            shell::hide_taskbar();
            with_dock(|d| d.work_area_retries = 0);
            fit_to_screen(hwnd);
            LRESULT(0)
        }
        WM_WINDOWS_CHANGED => {
            schedule_refresh(hwnd, false);
            LRESULT(0)
        }
        WM_FOCUS_CHANGED => {
            unsafe { SetTimer(Some(hwnd), FOCUS_TIMER, FOCUS_MS, None) };
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == ANIMATIONS_TIMER => {
            unsafe {
                let _ = KillTimer(Some(hwnd), ANIMATIONS_TIMER);
            }
            if with_dock(|d| d.restore_animations()).is_none() {
                // Busy further up the stack: try again shortly.
                unsafe { SetTimer(Some(hwnd), ANIMATIONS_TIMER, ANIMATIONS_OFF_MS, None) };
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == FOCUS_TIMER => {
            unsafe {
                let _ = KillTimer(Some(hwnd), FOCUS_TIMER);
            }
            with_dock(|d| d.update_active());
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == APPS_TIMER => {
            // Loading a new app's icon takes a few frames' time, so wait for the dock to stop
            // growing or sliding rather than stutter it; the timer keeps running until then.
            // A launch bounce doesn't wait, since this is what notices the app's window.
            if !with_dock(|d| d.moving()).unwrap_or(true) {
                unsafe {
                    let _ = KillTimer(Some(hwnd), APPS_TIMER);
                }
                refresh(hwnd);
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == PREVIEW_SHOW_TIMER => {
            with_dock(|d| {
                d.stop_timer(PREVIEW_SHOW_TIMER);
                if let (true, Some(index)) = (d.tracking, d.hovered_icon) {
                    d.show_preview(index);
                }
            });
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == PREVIEW_HIDE_TIMER => {
            with_dock(|d| {
                d.stop_timer(PREVIEW_HIDE_TIMER);
                if !d.tracking && !d.tracking_preview {
                    d.hide_preview();
                    d.hide_unless_pointer_near();
                }
            });
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == SETTINGS_TIMER => {
            unsafe {
                let _ = KillTimer(Some(hwnd), SETTINGS_TIMER);
            }
            reload_settings(hwnd);
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == CHECK_TIMER => {
            unsafe {
                let _ = KillTimer(Some(hwnd), CHECK_TIMER);
            }
            check(hwnd);
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let (x, y) = cursor_from(lparam);
            let index = with_dock(|d| {
                d.hide_preview();
                d.shown().then(|| d.layout.hit(&d.frame, x, y)).flatten()
            })
            .flatten();
            match index {
                Some(index) => icon_menu(hwnd, index),
                None => show_menu(hwnd),
            }
            LRESULT(0)
        }
        WM_APPBAR => {
            match wparam.0 as u32 {
                ABN_STATECHANGE => check_soon(hwnd),
                ABN_FULLSCREENAPP => {
                    let fullscreen = lparam.0 != 0;
                    with_dock(|d| {
                        d.fullscreen = fullscreen;
                        d.hide_preview();
                        d.menubar.set_hidden(fullscreen);
                    });
                    unsafe {
                        let _ = ShowWindow(
                            hwnd,
                            if fullscreen {
                                SW_HIDE
                            } else {
                                SW_SHOWNOACTIVATE
                            },
                        );
                    }
                    fit_to_screen(hwnd);
                }
                _ => {}
            }
            LRESULT(0)
        }
        // Explorer doesn't always say what changed when it recalculates the work area, so
        // every settings change gets a look; when nothing differs this does nothing.
        WM_SETTINGCHANGE => {
            check_soon(hwnd);
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            check_soon(hwnd);
            LRESULT(0)
        }
        // The dock's own announcement, asking apps for their tray icons: nothing to redo.
        message if message == TASKBAR_CREATED.get() && tray::announcing() => LRESULT(0),
        message if message == TASKBAR_CREATED.get() => {
            // Explorer restarted: it has a new taskbar to hide and has forgotten the app bar.
            tray::take_front();
            shell::register_appbar(hwnd, WM_APPBAR);
            shell::hide_taskbar();
            schedule_refresh(hwnd, true);
            fit_to_screen(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            shut_down(hwnd);
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

/// The edge strip only reveals the dock; the dock itself handles everything else.
unsafe extern "system" fn edge_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_MOUSEMOVE => {
            if with_dock(|d| d.edge_reached()).is_some() {
                track_leave(hwnd);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            if with_dock(|d| d.pointer_left_edge()).is_none() {
                retry_later(hwnd, message);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

/// The previews: highlight the window under the pointer, switch to it on click, or close it
/// with its close button.
unsafe extern "system" fn preview_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_MOUSEMOVE => {
            let (x, y) = cursor_from(lparam);
            let start_tracking = with_dock(|d| {
                d.stop_timer(PREVIEW_HIDE_TIMER);
                let icon = d.preview_icon();
                d.preview.hover(x, y, icon.as_ref());
                !std::mem::replace(&mut d.tracking_preview, true)
            })
            .unwrap_or(false);
            if start_tracking {
                track_leave(hwnd);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            // Windows also reports a leave when the windows around the pointer change; if the
            // pointer is in fact still on the previews, keep going as if nothing happened.
            let still_here = unsafe {
                let mut cursor = POINT::default();
                let _ = GetCursorPos(&mut cursor);
                WindowFromPoint(cursor) == hwnd
            };
            if still_here {
                track_leave(hwnd);
                return LRESULT(0);
            }
            let handled = with_dock(|d| {
                d.tracking_preview = false;
                let icon = d.preview_icon();
                d.preview.unhover(icon.as_ref());
                if d.preview.visible() {
                    d.start_timer(PREVIEW_HIDE_TIMER, PREVIEW_HIDE_MS);
                }
            });
            if handled.is_none() {
                retry_later(hwnd, message);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = cursor_from(lparam);
            let hit = with_dock(|d| d.preview.hit(x, y)).flatten();
            match hit {
                Some(preview::Hit::Window(window)) => {
                    // A minimized window grows out of its card, and is restored when it
                    // arrives.
                    let zoomed = with_dock(|d| {
                        let card = d.preview.card_rect(window);
                        d.hide_preview();
                        let minimized = unsafe { IsIconic(window).as_bool() };
                        minimized && card.is_some_and(|card| d.zoom_restore_from(card, window))
                    })
                    .unwrap_or(false);
                    if !zoomed {
                        running::activate(window);
                    }
                }
                Some(preview::Hit::Close(window)) => unsafe {
                    let _ = PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0));
                },
                None => {}
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

unsafe extern "system" fn menubar_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_RBUTTONUP
        | WM_RBUTTONDBLCLK => {
            let (x, _) = cursor_from(lparam);
            let hit = with_dock(|d| {
                d.tooltip.hide();
                let item = d.menubar.hit(x)?;
                let anchor = match item {
                    menubar::Item::Tray(index) => Some(d.menubar.tray_anchor(index)),
                    _ => None,
                };
                Some((item, anchor))
            })
            .flatten();
            match hit {
                // Tray icons get every press, as the taskbar passes them on.
                Some((menubar::Item::Tray(index), Some(at))) => {
                    let (button, press) = match message {
                        WM_LBUTTONDOWN => (tray::Button::Left, tray::Press::Down),
                        WM_LBUTTONUP => (tray::Button::Left, tray::Press::Up),
                        WM_LBUTTONDBLCLK => (tray::Button::Left, tray::Press::Double),
                        WM_RBUTTONDOWN => (tray::Button::Right, tray::Press::Down),
                        WM_RBUTTONUP => (tray::Button::Right, tray::Press::Up),
                        _ => (tray::Button::Right, tray::Press::Double),
                    };
                    tray::press(index, button, press, at.x, at.y);
                }
                // The bar's own menus open on press.
                Some((item, _)) if message == WM_LBUTTONDOWN => menubar_click(hwnd, item),
                _ => {}
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, _) = cursor_from(lparam);
            let entered = with_dock(|d| {
                let entered = d.menubar.hovered().is_none();
                let item = d.menubar.hit(x);
                if d.menubar.set_hovered(item) {
                    d.tooltip.hide();
                    if matches!(item, Some(menubar::Item::Tray(_))) {
                        unsafe { SetTimer(Some(hwnd), TOOLTIP_TIMER, TOOLTIP_MS, None) };
                    }
                }
                entered
            })
            .unwrap_or(false);
            if entered {
                track_leave(hwnd);
            }
            LRESULT(0)
        }
        // A hand over anything that can be clicked, the arrow elsewhere.
        WM_SETCURSOR => {
            let mut point = POINT::default();
            let over_item = unsafe {
                let _ = GetCursorPos(&mut point);
                let _ = ScreenToClient(hwnd, &mut point);
                with_dock(|d| d.menubar.hit(point.x).is_some()).unwrap_or(false)
            };
            let shape = if over_item { IDC_HAND } else { IDC_ARROW };
            unsafe {
                if let Ok(cursor) = LoadCursorW(None, shape) {
                    SetCursor(Some(cursor));
                }
            }
            LRESULT(1)
        }
        WM_MOUSELEAVE => {
            let handled = with_dock(|d| {
                d.menubar.set_hovered(None);
                d.tooltip.hide();
            });
            if handled.is_none() {
                retry_later(hwnd, message);
            }
            unsafe {
                let _ = KillTimer(Some(hwnd), TOOLTIP_TIMER);
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == TOOLTIP_TIMER => {
            unsafe {
                let _ = KillTimer(Some(hwnd), TOOLTIP_TIMER);
            }
            with_dock(|d| {
                let Some(menubar::Item::Tray(index)) = d.menubar.hovered() else {
                    return;
                };
                let Some(tip) = d.menubar.tray_tip(index).map(str::to_owned) else {
                    return;
                };
                let at = d.menubar.tray_anchor(index);
                let gap = (6.0 * d.scale).round() as i32;
                let screen = shell::primary_screen().monitor;
                d.tooltip.show_below(&tip, at.x, at.y + gap, &screen);
            });
            LRESULT(0)
        }
        WM_TRAY_CHANGED => {
            refresh_tray();
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == CLOCK_TIMER => {
            with_dock(|d| d.menubar.tick_clock());
            unsafe { SetTimer(Some(hwnd), CLOCK_TIMER, menubar::ms_to_next_minute(), None) };
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == STATUS_TIMER => {
            with_dock(|d| {
                let status = d.status.read();
                d.menubar.set_status(status);
                d.check_recycle_bin();
            });
            tray::prune();
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

/// Shows the tray icons as they are now.
fn refresh_tray() {
    let pictures = tray::with_icons(|icons| {
        icons
            .iter()
            .filter(|icon| icon.visible())
            .filter_map(|icon| Some((icon.picture.clone()?, icon.tip.clone())))
            .collect::<Vec<_>>()
    })
    .unwrap_or_default();
    with_dock(|d| d.menubar.set_tray(pictures));
}

fn menubar_click(hwnd: HWND, item: menubar::Item) {
    match item {
        menubar::Item::System => system_menu(hwnd),
        menubar::Item::App => app_menu(hwnd),
        // Windows' own panels, as the taskbar's clock and status icons open them.
        menubar::Item::Status => shell::press_win_key(b'A'),
        menubar::Item::Clock => shell::press_win_key(b'N'),
        menubar::Item::Tray(_) => {}
    }
}

/// Opens a menu under menu bar item `item`, highlighting the item meanwhile, and returns the
/// chosen id. The dock isn't borrowed while the menu is open, so it keeps animating.
fn menubar_menu(hwnd: HWND, item: menubar::Item, menu: HMENU) -> usize {
    let Some(at) = with_dock(|d| {
        d.menubar.set_open(Some(item));
        d.menubar.menu_point(item)
    }) else {
        return 0;
    };
    let choice = unsafe {
        let _ = SetForegroundWindow(hwnd);
        let choice = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_LEFTALIGN | TPM_TOPALIGN,
            at.x,
            at.y,
            None,
            hwnd,
            None,
        );
        let _ = DestroyMenu(menu);
        choice.0 as usize
    };
    with_dock(|d| d.menubar.set_open(None));
    choice
}

fn system_menu(hwnd: HWND) {
    let menu = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let items: [(usize, PCWSTR); 10] = [
            (MENU_ABOUT, w!("About This PC")),
            (0, PCWSTR::null()),
            (MENU_SETTINGS, w!("System Settings…")),
            (MENU_TASK_MANAGER, w!("Task Manager…")),
            (0, PCWSTR::null()),
            (MENU_SLEEP, w!("Sleep")),
            (MENU_RESTART, w!("Restart…")),
            (MENU_SHUT_DOWN, w!("Shut Down…")),
            (0, PCWSTR::null()),
            (MENU_LOCK, w!("Lock Screen")),
        ];
        for (id, name) in items {
            if id == 0 {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            } else {
                let _ = AppendMenuW(menu, MF_STRING, id, name);
            }
        }
        let _ = AppendMenuW(menu, MF_STRING, MENU_LOG_OUT, w!("Log Out…"));
        menu
    };
    match menubar_menu(hwnd, menubar::Item::System, menu) {
        MENU_ABOUT => shell::open(w!("ms-settings:about")),
        MENU_SETTINGS => shell::open(w!("ms-settings:")),
        MENU_TASK_MANAGER => shell::open(w!("taskmgr.exe")),
        MENU_SLEEP => shell::sleep(),
        MENU_RESTART => {
            if shell::confirm(hwnd, w!("Are you sure you want to restart your computer now?")) {
                shell::run_hidden(w!("shutdown.exe"), w!("/r /t 0"));
            }
        }
        MENU_SHUT_DOWN => {
            if shell::confirm(hwnd, w!("Are you sure you want to shut down your computer now?")) {
                shell::run_hidden(w!("shutdown.exe"), w!("/s /t 0"));
            }
        }
        MENU_LOCK => shell::lock(),
        MENU_LOG_OUT => {
            if shell::confirm(hwnd, w!("Are you sure you want to log out now?")) {
                shell::log_out();
            }
        }
        _ => {}
    }
}

/// The front app's menu: hide or quit it.
fn app_menu(hwnd: HWND) {
    let Some((name, windows)) = with_dock(|d| {
        let index = d.front?;
        Some((d.apps[index].name.clone(), d.app_windows(index)))
    })
    .flatten() else {
        return;
    };
    let menu = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let hide = HSTRING::from(format!("Hide {name}"));
        let quit = HSTRING::from(format!("Quit {name}"));
        let _ = AppendMenuW(menu, MF_STRING, MENU_HIDE_APP, &hide);
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, MENU_QUIT_APP, &quit);
        menu
    };
    match menubar_menu(hwnd, menubar::Item::App, menu) {
        MENU_HIDE_APP => {
            for window in windows {
                running::minimize(window);
            }
        }
        MENU_QUIT_APP => {
            for window in windows {
                unsafe {
                    let _ = PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
        }
        _ => {}
    }
}

/// A window that only shows what's drawn onto it.
unsafe extern "system" fn plain_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn launch(ends: Option<f32>) -> (Launch, Instant) {
        let started = Instant::now();
        let launch = Launch {
            started,
            windows_before: 0,
            ends,
        };
        (launch, started)
    }

    fn at(started: Instant, seconds: f32) -> Instant {
        started + Duration::from_secs_f32(seconds)
    }

    #[test]
    fn menu_text_shows_ampersands_and_stays_short() {
        assert_eq!(menu_text("Tom & Jerry").to_string_lossy(), "Tom && Jerry");
        let long = "x".repeat(80);
        let shown = menu_text(&long).to_string_lossy();
        assert_eq!(shown.chars().count(), 60);
        assert!(shown.ends_with('…'));
        assert_eq!(menu_text(&"y".repeat(60)).to_string_lossy(), "y".repeat(60));
    }

    #[test]
    fn dividers_only_between_sections_that_have_apps() {
        // Pinned, running and folders all present.
        assert_eq!(section_breaks(3, 5), vec![3, 5]);
        // Nothing running that isn't pinned: one divider before the folders.
        assert_eq!(section_breaks(3, 3), vec![3]);
        // No pins: running apps, then the folders.
        assert_eq!(section_breaks(0, 2), vec![2]);
        // Only the folders.
        assert_eq!(section_breaks(0, 0), Vec::<usize>::new());
    }

    #[test]
    fn bounce_rises_and_falls_back() {
        let (launch, started) = launch(None);
        assert_eq!(launch.height(started), Some(0.0));
        let top = launch.height(at(started, BOUNCE_SECONDS / 2.0)).unwrap();
        assert!((top - 1.0).abs() < 1e-3);
        let late = launch.height(at(started, BOUNCE_SECONDS * 0.95)).unwrap();
        assert!(late < 0.25);
    }

    #[test]
    fn landing_finishes_the_bounce_in_progress() {
        let (mut launch, started) = launch(None);
        launch.land(at(started, BOUNCE_SECONDS * 1.3));
        assert!(launch.height(at(started, BOUNCE_SECONDS * 1.9)).is_some());
        assert!(launch.height(at(started, BOUNCE_SECONDS * 2.0)).is_none());
    }

    #[test]
    fn an_instant_window_still_gets_one_bounce() {
        let (mut launch, started) = launch(None);
        launch.land(started);
        assert!(launch.height(at(started, BOUNCE_SECONDS * 0.5)).is_some());
        assert!(launch.height(at(started, BOUNCE_SECONDS)).is_none());
    }

    #[test]
    fn slow_apps_stop_bouncing_eventually() {
        let (launch, started) = launch(None);
        assert!(
            launch
                .height(at(started, BOUNCE_GIVE_UP_SECONDS + BOUNCE_SECONDS))
                .is_none()
        );
    }
}
