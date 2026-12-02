#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod apps;
mod icons;
mod preview;
mod render;
mod running;
mod shell;
mod surface;
mod text;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use surface::Surface;
use tiny_skia::{Color, Pixmap};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::INFINITE;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::Shell::{ABN_FULLSCREENAPP, ABN_STATECHANGE};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetCursorPos, HWND_TOPMOST, IDC_ARROW, KillTimer, LoadCursorW, MF_STRING,
    MSG, MsgWaitForMultipleObjects, PM_REMOVE, PeekMessageW, PostMessageW, PostQuitMessage,
    QS_ALLINPUT, RegisterClassExW, RegisterWindowMessageW, SW_HIDE, SW_SHOWNOACTIVATE,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetForegroundWindow, SetTimer, SetWindowPos,
    ShowWindow, TPM_BOTTOMALIGN, TPM_RETURNCMD, TrackPopupMenu, TranslateMessage, WM_APP, WM_CLOSE,
    WM_DESTROY, WM_DISPLAYCHANGE, WM_LBUTTONUP, WM_MBUTTONUP, WM_MOUSEMOVE, WM_QUIT, WM_RBUTTONUP,
    WM_SETTINGCHANGE, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP, WindowFromPoint,
};
use windows::core::{PCWSTR, w};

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
const WM_MOUSELEAVE: u32 = 0x02A3;
/// The shell's app bar notifications arrive as this message.
const WM_APPBAR: u32 = WM_APP + 1;
/// Posted when windows anywhere appear, disappear, or are cloaked or uncloaked.
const WM_WINDOWS_CHANGED: u32 = WM_APP + 2;

struct Dock {
    hwnd: HWND,
    /// The invisible strip along the bottom edge of the screen that reveals a hidden dock.
    edge: HWND,
    /// Live previews of the hovered app's windows.
    preview: preview::Preview,
    /// The icon under the pointer, if any.
    hovered_icon: Option<usize>,
    /// The pointer is over the previews.
    tracking_preview: bool,
    scale: f32,
    /// The taskbar's pinned apps, reloaded when the pin list changes.
    pins: Vec<apps::App>,
    /// Pins followed by running apps that aren't pinned: what the dock shows.
    apps: Vec<apps::App>,
    /// Keys of running, unpinned apps in the order they first appeared.
    unpinned_order: Vec<String>,
    /// Taskbar windows, front to back, as of the last look.
    windows: Vec<running::Window>,
    icons: Vec<Rc<render::Icon>>,
    icon_cache: HashMap<String, Rc<render::Icon>>,
    /// Whether each app has a window open.
    running: Vec<bool>,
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

/// What a click on an app icon does, worked out while the dock is borrowed and carried out
/// after, since launching and activating can send messages back to the dock.
enum Click {
    Launch(apps::App),
    Activate(HWND),
    Minimize(HWND),
}

impl Dock {
    /// Nothing is moving and nothing is waiting to be drawn.
    fn settled(&self) -> bool {
        self.magnify.settled() && self.reveal.settled() && !self.dirty
    }

    fn shown(&self) -> bool {
        self.reveal.value == 1.0
    }

    fn redraw(&mut self) {
        self.dirty = false;
        self.frame = self.layout.frame(self.cursor, self.magnify.eased());
        let drop = (1.0 - self.reveal.eased()) * self.layout.hidden_drop();
        render::draw(
            &mut self.canvas,
            &self.layout,
            &self.frame,
            &self.icons,
            &self.running,
            drop,
            self.autohide,
        );
        self.surface.present(self.hwnd, &self.canvas, self.position);
    }

    fn start_animating(&mut self) {
        if !self.animating && !self.settled() {
            self.animating = true;
            self.last_tick = Instant::now();
        }
    }

    fn tick(&mut self) {
        let now = Instant::now();
        let elapsed = now.duration_since(self.last_tick).as_secs_f32();
        self.last_tick = now;
        self.magnify.step(elapsed);
        self.reveal.step(elapsed);
        self.redraw();
        if self.settled() {
            self.animating = false;
        }
    }

    /// Looks at the taskbar's pins and the open windows again, rebuilding the dock if the set
    /// of apps changed. Returns true when the dock changed size and needs placing again.
    fn refresh(&mut self, reload_pins: bool) -> bool {
        if reload_pins {
            self.pins = apps::pinned();
        }
        self.windows = running::taskbar_windows();
        let apps = apps::arrange(&self.pins, &self.windows, &mut self.unpinned_order);
        let running: Vec<bool> = apps
            .iter()
            .map(|app| self.windows.iter().any(|window| app.owns(window)))
            .collect();

        let keys: Vec<String> = apps.iter().map(apps::App::key).collect();
        let same_apps = keys == self.apps.iter().map(apps::App::key).collect::<Vec<_>>();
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
        let resized = apps.len() != self.apps.len();
        self.apps = apps;
        if resized {
            self.layout = render::Layout::new(self.apps.len(), self.scale);
            self.canvas = Pixmap::new(self.layout.width(), self.layout.window_height())
                .expect("dock size is valid");
            if let Some(surface) = Surface::new(self.canvas.width(), self.canvas.height()) {
                self.surface = surface;
            }
        }
        self.redraw();
        resized
    }

    /// Clicking an icon works like the taskbar: start the app if it isn't running, bring its
    /// window to the front, minimize it if it's already in front, and with several windows
    /// step through them. `new_window` (shift- or middle-click) always starts another one.
    fn click(&self, index: usize, new_window: bool) -> Option<Click> {
        let app = self.apps.get(index)?;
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
        self.magnify.target = 0.0;
        self.hovered_icon = None;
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
    }

    fn hide_preview(&mut self) {
        self.stop_timer(PREVIEW_SHOW_TIMER);
        self.stop_timer(PREVIEW_HIDE_TIMER);
        self.preview.hide();
        self.tracking_preview = false;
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
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;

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
        let edge = create(w!("LimaniEdge"))?;
        let preview_window = create(w!("LimaniPreview"))?;
        let hwnd = create(w!("LimaniDock"))?;

        let scale = GetDpiForSystem() as f32 / 96.0;
        let preview = preview::Preview::new(preview_window, scale);
        let layout = render::Layout::new(0, scale);
        let canvas =
            Pixmap::new(layout.width(), layout.window_height()).expect("dock size is valid");
        let surface = Surface::new(canvas.width(), canvas.height()).expect("drawing surface");
        DOCK.with_borrow_mut(|dock| {
            *dock = Some(Dock {
                hwnd,
                edge,
                preview,
                hovered_icon: None,
                tracking_preview: false,
                scale,
                pins: Vec::new(),
                apps: Vec::new(),
                unpinned_order: Vec::new(),
                windows: Vec::new(),
                icons: Vec::new(),
                icon_cache: HashMap::new(),
                running: Vec::new(),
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
                dirty: false,
                last_tick: Instant::now(),
                autohide: shell::taskbar_autohides(),
                fullscreen: false,
                reserving: false,
                work_area_retries: 0,
                last_work_area_set: Instant::now(),
            })
        });

        with_dock(|d| d.refresh(true));
        shell::register_appbar(hwnd, WM_APPBAR);
        running::watch(hwnd, WM_WINDOWS_CHANGED);
        shell::hide_taskbar();
        fit_to_screen(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetTimer(Some(hwnd), STARTUP_HIDE_TIMER, STARTUP_HIDE_MS, None);

        run_message_loop(hwnd);
    }
    Ok(())
}

type WindowProc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

/// The usual message loop, but also woken by the pin-list watcher so the dock follows pins
/// and unpins as they happen. Both wait without using any CPU.
fn run_message_loop(hwnd: HWND) {
    let pins = apps::PinWatch::new();
    let events: Vec<_> = pins.iter().map(|watch| watch.event).collect();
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
        if woke == WAIT_OBJECT_0 && !events.is_empty() {
            if let Some(watch) = &pins {
                watch.arm();
            }
            schedule_refresh(hwnd, true);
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
        with_dock(|d| {
            if d.animating {
                d.tick();
            }
        });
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
    if with_dock(|d| d.refresh(reload_pins)).unwrap_or(false) {
        fit_to_screen(hwnd);
    }
}

/// Places the dock on the primary screen and follows the taskbar auto-hide setting. With
/// auto-hide off, the hidden taskbar still holds its strip of the work area, so the dock
/// claims the bottom of the screen for itself instead and maximized windows stop above it.
fn fit_to_screen(hwnd: HWND) {
    let autohide = shell::taskbar_autohides();
    let screen = shell::primary_screen();
    let Some((reserved, width, height, reserving, retries, edge, fullscreen)) = with_dock(|d| {
        if d.last_work_area_set.elapsed().as_secs() >= 5 {
            d.work_area_retries = 0;
        }
        (
            d.layout.reserved() as i32,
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

    let wanted_bottom = if autohide {
        screen.monitor.bottom
    } else {
        screen.monitor.bottom - reserved
    };
    // With auto-hide on, the shell manages the work area; only undo what the dock took.
    if (!autohide || reserving)
        && screen.work.bottom != wanted_bottom
        && retries < MAX_WORK_AREA_RETRIES
    {
        with_dock(|d| {
            d.work_area_retries += 1;
            d.last_work_area_set = Instant::now();
        });
        shell::set_work_area(RECT {
            bottom: wanted_bottom,
            ..screen.work
        });
    }

    place_edge(edge, &screen.monitor, autohide && !fullscreen);

    with_dock(|d| {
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
    shell::restore_taskbar();
    shell::unregister_appbar(hwnd);
    if with_dock(|d| d.reserving).unwrap_or(false) {
        // Hand back exactly the area the shell itself would leave free.
        let screen = shell::primary_screen();
        let bottom = shell::taskbar_top().unwrap_or(screen.monitor.bottom);
        shell::set_work_area(RECT {
            bottom,
            ..screen.work
        });
    }
}

fn show_menu(hwnd: HWND) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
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
        let _ = DestroyMenu(menu);
        if choice.0 as usize == MENU_QUIT {
            let _ = DestroyWindow(hwnd);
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
    let action = with_dock(|d| {
        d.hide_preview();
        let index = d.shown().then(|| d.layout.hit(&d.frame, x, y)).flatten()?;
        d.click(index, new_window)
    })
    .flatten();
    match action {
        Some(Click::Launch(app)) => app.launch(),
        Some(Click::Activate(window)) => running::activate(window),
        Some(Click::Minimize(window)) => running::minimize(window),
        None => {}
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_LBUTTONUP => {
            let shift = wparam.0 & MK_SHIFT != 0;
            click_icon(lparam, shift);
            LRESULT(0)
        }
        WM_MBUTTONUP => {
            click_icon(lparam, true);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = cursor_from(lparam);
            let start_tracking = with_dock(|d| {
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
        WM_TIMER if wparam.0 == APPS_TIMER => {
            // Loading a new app's icon takes a few frames' time, so wait for any animation to
            // finish rather than stutter it; the timer keeps running until then.
            if !with_dock(|d| d.animating).unwrap_or(true) {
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
        WM_TIMER if wparam.0 == CHECK_TIMER => {
            unsafe {
                let _ = KillTimer(Some(hwnd), CHECK_TIMER);
            }
            check(hwnd);
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            with_dock(|d| d.hide_preview());
            show_menu(hwnd);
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
        message if message == TASKBAR_CREATED.get() => {
            // Explorer restarted: it has a new taskbar to hide and has forgotten the app bar.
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
                    with_dock(|d| d.hide_preview());
                    running::activate(window);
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
