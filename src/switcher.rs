//! The app switcher, as macOS's Cmd-Tab: while Alt is held after Tab, a panel in the middle
//! of the screen shows one icon per running app, the most recently used first. Tab moves on,
//! Shift+Tab back, and letting go of Alt switches to the chosen app; Esc cancels. Q quits the
//! chosen app and H hides it, as on macOS. The pointer can choose too. Down lists the chosen
//! app's windows by title under its icon, as Down shows them in App Exposé on macOS: Up and
//! Down move through them, and letting go of Alt brings just that window forward.
//!
//! The keyboard hook does the listening (Alt stays with the app in front, so the panel never
//! takes the keyboard); this module keeps the panel and its choice. A quick Alt+Tab switches
//! before the panel has had time to show, so it never flashes.

use std::cell::RefCell;
use std::sync::Once;

use tiny_skia::{Color, FillRule, Paint, Pixmap, PixmapPaint, Stroke, Transform};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetForegroundWindow, HWND_TOPMOST, IDC_ARROW, IsIconic,
    KillTimer, LoadCursorW, MA_NOACTIVATE, PostMessageW, RegisterClassExW, SW_HIDE, SW_MINIMIZE,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SetTimer, SetWindowPos, ShowWindow,
    WM_CLOSE, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::w;

use crate::render::rounded_rect;
use crate::surface::Surface;
use crate::text;

/// A running app, as the switcher shows it.
pub struct Entry {
    pub name: String,
    pub icon: Option<Pixmap>,
    /// Its windows, front to back.
    pub windows: Vec<HWND>,
}

/// What the keyboard asks of an open switcher.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    Next,
    Previous,
    /// Alt let go, or Enter: switch to the chosen app.
    Finish,
    Cancel,
    /// Close the chosen app's windows.
    Quit,
    /// Minimize the chosen app's windows.
    Hide,
    /// List the chosen app's windows, or move down the list.
    Down,
    /// Move up the list of windows, or close it from its top.
    Up,
}

impl Command {
    /// The command a posted message's wParam stands for.
    pub fn from_code(code: usize) -> Option<Command> {
        [
            Command::Next,
            Command::Previous,
            Command::Finish,
            Command::Cancel,
            Command::Quit,
            Command::Hide,
            Command::Down,
            Command::Up,
        ]
        .get(code)
        .copied()
    }

    pub fn code(self) -> usize {
        self as usize
    }
}

/// How long Alt must stay held before the panel shows.
const SHOW_DELAY_MS: u32 = 120;
const SHOW_TIMER: usize = 1;
/// Icon size, the room around and between icons, and room for the shadow, at 100% scaling.
const ICON: f32 = 96.0;
const GAP: f32 = 14.0;
const PAD: f32 = 16.0;
const NAME_H: f32 = 30.0;
const MARGIN: f32 = 24.0;
/// The list of an app's windows: each row's height, the most rows shown at once, and the
/// list's width at least.
const ROW_H: f32 = 28.0;
const MOST_ROWS: usize = 8;
const LIST_W: f32 = 420.0;

/// The chosen app's windows, listed under its icon.
struct WindowList {
    titles: Vec<String>,
    minimized: Vec<bool>,
    chosen: usize,
}

impl WindowList {
    /// The first row shown, so the chosen one is always in view.
    fn first(&self) -> usize {
        (self.chosen + 1).saturating_sub(MOST_ROWS)
    }
}

struct State {
    hwnd: HWND,
    entries: Vec<Entry>,
    selected: usize,
    shown: bool,
    scale: f32,
    /// Icon size for this opening: smaller when many apps would overflow the screen.
    icon: f32,
    screen: RECT,
    surface: Option<Surface>,
    position: POINT,
    size: (i32, i32),
    /// Where the row of icons starts, centring it when the window list is wider.
    icons_left: f32,
    list: Option<WindowList>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    static WINDOW: RefCell<Option<HWND>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok()?.as_mut().map(f))
}

/// Whether the switcher is open (even before its panel shows).
pub fn active() -> bool {
    STATE.with(|s| s.try_borrow().is_ok_and(|s| s.is_some()))
}

/// Opens the switcher on `entries`, most recent first. The app after the one in front is
/// chosen to start with, or with `backwards` the last.
pub fn start(entries: Vec<Entry>, backwards: bool) {
    if entries.is_empty() || active() {
        return;
    }
    let Some(hwnd) = window() else { return };
    let selected = if backwards {
        entries.len() - 1
    } else {
        1.min(entries.len() - 1)
    };
    let scale = unsafe { GetDpiForSystem() } as f32 / 96.0;
    let screen = unsafe {
        let monitor = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(monitor, &mut info);
        info.rcMonitor
    };
    let mut state = State {
        hwnd,
        entries,
        selected,
        shown: false,
        scale,
        icon: ICON * scale,
        screen,
        surface: None,
        position: POINT::default(),
        size: (0, 0),
        icons_left: 0.0,
        list: None,
    };
    state.lay_out();
    STATE.with_borrow_mut(|s| *s = Some(state));
    unsafe { SetTimer(Some(hwnd), SHOW_TIMER, SHOW_DELAY_MS, None) };
}

/// Carries out a command from the keyboard.
pub fn command(command: Command) {
    match command {
        Command::Next | Command::Previous => {
            with(|s| {
                s.close_list();
                let n = s.entries.len();
                s.selected = if command == Command::Next {
                    (s.selected + 1) % n
                } else {
                    (s.selected + n - 1) % n
                };
                s.draw();
            });
        }
        Command::Finish => finish(),
        Command::Cancel => close(),
        Command::Down | Command::Up => {
            with(|s| {
                s.move_in_list(command == Command::Down);
                s.draw();
            });
        }
        Command::Quit | Command::Hide => {
            with(|s| s.close_list());
            let windows = with(|s| s.entries.get(s.selected).map(|e| e.windows.clone()))
                .flatten()
                .unwrap_or_default();
            for window in windows {
                unsafe {
                    if command == Command::Quit {
                        let _ = PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0));
                    } else {
                        let _ = ShowWindow(window, SW_MINIMIZE);
                    }
                }
            }
            // A quit app leaves the switcher; a hidden one stays, as on macOS.
            if command == Command::Quit {
                let empty = with(|s| {
                    s.entries.remove(s.selected);
                    if s.entries.is_empty() {
                        return true;
                    }
                    s.selected = s.selected.min(s.entries.len() - 1);
                    s.lay_out();
                    s.draw();
                    false
                })
                .unwrap_or(true);
                if empty {
                    close();
                }
            }
        }
    }
}

/// Switches to the chosen app and closes the switcher.
fn finish() {
    let (windows, chosen) = with(|s| {
        let windows = s
            .entries
            .get(s.selected)
            .map(|e| e.windows.clone())
            .unwrap_or_default();
        (windows, s.list.as_ref().map(|l| l.chosen))
    })
    .unwrap_or_default();
    close();
    match chosen.and_then(|i| windows.get(i)) {
        // A window chosen from the list comes forward on its own.
        Some(&window) => crate::running::activate(window),
        // Every window of the app comes forward, as on macOS, not just the last one used.
        None => crate::running::activate_app(&windows),
    }
}

fn close() {
    let Some(state) = STATE.with_borrow_mut(|s| s.take()) else {
        return;
    };
    unsafe {
        let _ = KillTimer(Some(state.hwnd), SHOW_TIMER);
        let _ = ShowWindow(state.hwnd, SW_HIDE);
    }
}

impl State {
    fn px(&self, v: f32) -> f32 {
        v * self.scale
    }

    /// Sizes the panel for its icons and centres it on the screen, shrinking the icons if
    /// there are too many to fit.
    fn lay_out(&mut self) {
        let n = self.entries.len().max(1) as f32;
        let room = (self.screen.right - self.screen.left) as f32 * 0.9;
        let (gap, pad, m) = (self.px(GAP), self.px(PAD), self.px(MARGIN));
        let fits = (room - 2.0 * pad - (n - 1.0) * gap) / n;
        self.icon = self.px(ICON).min(fits).max(self.px(24.0));
        let icons = n * self.icon + (n - 1.0) * gap;
        let mut width = 2.0 * pad + icons;
        let mut height = pad + self.icon + self.px(NAME_H) + pad * 0.5;
        if let Some(list) = &self.list {
            width = width.max(self.px(LIST_W).min(room));
            height += list.titles.len().min(MOST_ROWS) as f32 * self.px(ROW_H) + pad * 0.5;
        }
        self.icons_left = m + (width - icons) / 2.0;
        self.size = (
            (width + 2.0 * m).round() as i32,
            (height + 2.0 * m).round() as i32,
        );
        let s = self.screen;
        self.position = POINT {
            x: (s.left + s.right) / 2 - self.size.0 / 2,
            y: (s.top + s.bottom) / 2 - self.size.1 / 2,
        };
        let size = (self.size.0 as u32, self.size.1 as u32);
        if self.surface.as_ref().is_none_or(|sf| sf.size() != size) {
            self.surface = Surface::new(size.0, size.1);
        }
    }

    /// Where icon `i` sits in the window.
    fn icon_rect(&self, i: usize) -> RECT {
        let (gap, pad, m) = (self.px(GAP), self.px(PAD), self.px(MARGIN));
        let left = self.icons_left + i as f32 * (self.icon + gap);
        let top = m + pad;
        RECT {
            left: left.round() as i32,
            top: top.round() as i32,
            right: (left + self.icon).round() as i32,
            bottom: (top + self.icon).round() as i32,
        }
    }

    /// The icon under window point `(x, y)`, counting the gaps around it.
    fn icon_at(&self, x: i32, y: i32) -> Option<usize> {
        let half_gap = (self.px(GAP) / 2.0).round() as i32;
        (0..self.entries.len()).find(|&i| {
            let r = self.icon_rect(i);
            x >= r.left - half_gap
                && x < r.right + half_gap
                && y >= r.top - half_gap
                && y < r.bottom + self.px(NAME_H) as i32
        })
    }

    /// Row `i` of the window list (counting from the first row shown) in the window.
    fn row_rect(&self, i: usize) -> RECT {
        let (pad, m) = (self.px(PAD), self.px(MARGIN));
        let top = m + pad + self.icon + self.px(NAME_H) + i as f32 * self.px(ROW_H);
        RECT {
            left: (m + pad * 0.5).round() as i32,
            top: top.round() as i32,
            right: (self.size.0 as f32 - m - pad * 0.5).round() as i32,
            bottom: (top + self.px(ROW_H)).round() as i32,
        }
    }

    /// The listed window under window point `(x, y)`.
    fn row_at(&self, x: i32, y: i32) -> Option<usize> {
        let list = self.list.as_ref()?;
        let shown = list.titles.len().min(MOST_ROWS);
        (0..shown)
            .find(|&i| {
                let r = self.row_rect(i);
                x >= r.left && x < r.right && y >= r.top && y < r.bottom
            })
            .map(|i| list.first() + i)
    }

    /// Down opens the chosen app's window list, then moves down it; Up moves up it, closing
    /// it from its top row.
    fn move_in_list(&mut self, down: bool) {
        match &mut self.list {
            Some(list) if down => list.chosen = (list.chosen + 1).min(list.titles.len() - 1),
            Some(list) if list.chosen > 0 => list.chosen -= 1,
            Some(_) => self.close_list(),
            None if down => {
                let Some(entry) = self.entries.get(self.selected) else {
                    return;
                };
                if entry.windows.is_empty() {
                    return;
                }
                let titles = entry
                    .windows
                    .iter()
                    .map(|&w| {
                        let title = crate::preview::window_title(w);
                        if title.trim().is_empty() {
                            entry.name.clone()
                        } else {
                            title
                        }
                    })
                    .collect();
                let minimized = entry
                    .windows
                    .iter()
                    .map(|&w| unsafe { IsIconic(w) }.as_bool())
                    .collect();
                self.list = Some(WindowList {
                    titles,
                    minimized,
                    chosen: 0,
                });
                self.lay_out();
            }
            None => {}
        }
    }

    fn close_list(&mut self) {
        if self.list.take().is_some() {
            self.lay_out();
        }
    }

    fn show(&mut self) {
        if self.shown {
            return;
        }
        self.shown = true;
        self.draw();
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }

    fn draw(&self) {
        if !self.shown {
            return;
        }
        let (Some(surface), Some(canvas)) = (&self.surface, self.render()) else {
            return;
        };
        surface.present(self.hwnd, &canvas, self.position);
    }

    fn render(&self) -> Option<Pixmap> {
        let mut canvas = Pixmap::new(self.size.0 as u32, self.size.1 as u32)?;
        let s = self.scale;
        let m = self.px(MARGIN);
        let (w, h) = (self.size.0 as f32 - 2.0 * m, self.size.1 as f32 - 2.0 * m);
        let radius = 18.0 * s;
        for i in 0..10 {
            let grow = (10 - i) as f32 * 1.8 * s;
            fill(
                &mut canvas,
                m - grow,
                m - grow + 6.0 * s,
                w + 2.0 * grow,
                h + 2.0 * grow,
                radius + grow,
                Color::from_rgba8(0, 0, 0, 9),
            );
        }
        fill(
            &mut canvas,
            m,
            m,
            w,
            h,
            radius,
            Color::from_rgba8(34, 34, 38, 232),
        );
        if let Some(edge) = rounded_rect(m + 0.5, m + 0.5, w - 1.0, h - 1.0, radius) {
            let mut paint = Paint {
                anti_alias: true,
                ..Paint::default()
            };
            paint.set_color(Color::from_rgba8(255, 255, 255, 40));
            canvas.stroke_path(
                &edge,
                &paint,
                &Stroke {
                    width: 1.0,
                    ..Stroke::default()
                },
                Transform::identity(),
                None,
            );
        }
        for (i, entry) in self.entries.iter().enumerate() {
            let r = self.icon_rect(i);
            if i == self.selected {
                let grow = 7.0 * s;
                fill(
                    &mut canvas,
                    r.left as f32 - grow,
                    r.top as f32 - grow,
                    self.icon + 2.0 * grow,
                    self.icon + 2.0 * grow,
                    14.0 * s,
                    Color::from_rgba8(255, 255, 255, 46),
                );
            }
            if let Some(icon) = &entry.icon {
                let k = self.icon / icon.width().max(icon.height()) as f32;
                let transform = Transform::from_row(k, 0.0, 0.0, k, r.left as f32, r.top as f32);
                canvas.draw_pixmap(
                    0,
                    0,
                    icon.as_ref(),
                    &PixmapPaint {
                        quality: tiny_skia::FilterQuality::Bicubic,
                        ..PixmapPaint::default()
                    },
                    transform,
                    None,
                );
            }
        }
        // The chosen app's name, under its icon, kept inside the panel.
        if let Some(entry) = self.entries.get(self.selected) {
            let style = text::Style {
                size: 14.0 * s,
                bold: false,
            };
            if let Some((name, used)) = text::render(&entry.name, &style, (w - 20.0 * s) as u32) {
                let r = self.icon_rect(self.selected);
                let centre = (r.left + r.right) as f32 / 2.0;
                let x = (centre - used as f32 / 2.0)
                    .clamp(m + 10.0 * s, m + w - 10.0 * s - used as f32);
                canvas.draw_pixmap(
                    x.round() as i32,
                    (r.bottom as f32 + 8.0 * s).round() as i32,
                    name.as_ref(),
                    &PixmapPaint::default(),
                    Transform::identity(),
                    None,
                );
            }
        }
        if let Some(list) = &self.list {
            let style = text::Style {
                size: 13.0 * s,
                bold: false,
            };
            let first = list.first();
            for (row, i) in (first..list.titles.len()).take(MOST_ROWS).enumerate() {
                let r = self.row_rect(row);
                let (x, y) = (r.left as f32, r.top as f32);
                let (rw, rh) = ((r.right - r.left) as f32, (r.bottom - r.top) as f32);
                if i == list.chosen {
                    fill(
                        &mut canvas,
                        x,
                        y + 1.0 * s,
                        rw,
                        rh - 2.0 * s,
                        6.0 * s,
                        Color::from_rgba8(10, 100, 220, 235),
                    );
                }
                let room = (rw - 24.0 * s).max(1.0) as u32;
                if let Some((title, _)) = text::render(&list.titles[i], &style, room) {
                    // Minimized windows are dimmed, as on macOS.
                    let opacity = if list.minimized[i] { 0.55 } else { 1.0 };
                    canvas.draw_pixmap(
                        (x + 12.0 * s).round() as i32,
                        (y + (rh - title.height() as f32) / 2.0).round() as i32,
                        title.as_ref(),
                        &PixmapPaint {
                            opacity,
                            ..PixmapPaint::default()
                        },
                        Transform::identity(),
                        None,
                    );
                }
            }
        }
        Some(canvas)
    }
}

fn fill(canvas: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, colour: Color) {
    if let Some(shape) = rounded_rect(x, y, w, h, r) {
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        paint.set_color(colour);
        canvas.fill_path(
            &shape,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

/// The panel's window, made the first time it's needed.
fn window() -> Option<HWND> {
    if let Some(hwnd) = WINDOW.with_borrow(|w| *w) {
        return Some(hwnd);
    }
    static REGISTER: Once = Once::new();
    let instance = unsafe { GetModuleHandleW(None) }.ok()?;
    REGISTER.call_once(|| unsafe {
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(switcher_proc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: w!("LimaniSwitcher"),
            ..Default::default()
        });
    });
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            w!("LimaniSwitcher"),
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
    }
    .ok()?;
    WINDOW.with_borrow_mut(|w| *w = Some(hwnd));
    Some(hwnd)
}

unsafe extern "system" fn switcher_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let point = || {
        (
            (lparam.0 & 0xFFFF) as i16 as i32,
            ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
        )
    };
    match message {
        WM_TIMER if wparam.0 == SHOW_TIMER => {
            unsafe {
                let _ = KillTimer(Some(hwnd), SHOW_TIMER);
            }
            with(|s| s.show());
            LRESULT(0)
        }
        // The panel never takes the keyboard from the app in front.
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            let (x, y) = point();
            with(|s| {
                if let Some(row) = s.row_at(x, y) {
                    if let Some(list) = &mut s.list
                        && list.chosen != row
                    {
                        list.chosen = row;
                        s.draw();
                    }
                } else if let Some(i) = s.icon_at(x, y)
                    && i != s.selected
                {
                    s.selected = i;
                    s.close_list();
                    s.draw();
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = point();
            let chosen = with(|s| {
                if let Some(row) = s.row_at(x, y) {
                    s.list.as_mut()?.chosen = row;
                    return Some(());
                }
                let i = s.icon_at(x, y)?;
                s.selected = i;
                s.list = None;
                Some(())
            })
            .flatten();
            if chosen.is_some() {
                finish();
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(count: usize, screen_width: i32) -> State {
        let mut state = State {
            hwnd: HWND::default(),
            entries: (0..count)
                .map(|i| Entry {
                    name: format!("App {i}"),
                    icon: None,
                    windows: Vec::new(),
                })
                .collect(),
            selected: 0,
            shown: false,
            scale: 1.0,
            icon: ICON,
            screen: RECT {
                left: 0,
                top: 0,
                right: screen_width,
                bottom: 1080,
            },
            surface: None,
            position: POINT::default(),
            size: (0, 0),
            icons_left: 0.0,
            list: None,
        };
        state.lay_out();
        state
    }

    #[test]
    fn the_panel_is_centred_and_icons_shrink_to_fit() {
        let few = state(4, 1920);
        assert_eq!(few.icon, ICON);
        assert_eq!(few.position.x + few.size.0 / 2, 960);
        let many = state(30, 1920);
        assert!(many.icon < ICON);
        assert!(many.size.0 as f32 <= 1920.0 * 0.9 + 2.0 * MARGIN + 1.0);
    }

    #[test]
    fn the_pointer_finds_the_icon_under_it() {
        let s = state(3, 1920);
        let r = s.icon_rect(1);
        assert_eq!(s.icon_at((r.left + r.right) / 2, r.top + 5), Some(1));
        assert_eq!(s.icon_at(0, 0), None);
    }

    #[test]
    fn commands_survive_the_trip_through_a_message() {
        for code in 0..8 {
            assert_eq!(Command::from_code(code).map(Command::code), Some(code));
        }
        assert_eq!(Command::from_code(8), None);
    }

    #[test]
    fn the_window_list_widens_the_panel_and_finds_its_rows() {
        let mut s = state(2, 1920);
        let (width, height) = s.size;
        s.list = Some(WindowList {
            titles: (0..12).map(|i| format!("Window {i}")).collect(),
            minimized: vec![false; 12],
            chosen: 0,
        });
        s.lay_out();
        assert!(s.size.0 > width && s.size.1 > height);
        // Only MOST_ROWS rows show, and the icons stay centred over them.
        assert_eq!(s.position.x + s.size.0 / 2, 960);
        let r = s.row_rect(2);
        assert_eq!(s.row_at(r.left + 5, r.top + 5), Some(2));
        // Moving past the last row shown scrolls the list.
        s.list.as_mut().unwrap().chosen = 10;
        assert_eq!(s.row_at(r.left + 5, r.top + 5), Some(5));
    }
}
