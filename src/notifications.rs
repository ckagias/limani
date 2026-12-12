//! Notification Center, hanging from the clock at the right of the main screen: widgets (see
//! `widgets`), or with those off a calendar of the month. Windows' notifications aren't shown
//! or read. Esc or a click elsewhere closes it.

use std::cell::RefCell;

use tiny_skia::{Color, Paint, Pixmap, PixmapPaint, Transform};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, SWP_SHOWWINDOW, SetForegroundWindow, WA_INACTIVE, WM_ACTIVATE,
    WM_CAPTURECHANGED, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONDOWN,
    WM_TIMER, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};
use windows::core::{PCWSTR, w};

use crate::render::Canvas;
use crate::render::rounded_rect;
use crate::surface::Surface;
use crate::text;
use crate::widgets;

/// Looks at the processor, memory and the drive again while open.
const REFRESH_TIMER: usize = 1;
const REFRESH_MS: u32 = 3000;
/// Draws again as the minute turns, so the clock widget keeps up with the menu bar's.
const CLOCK_TIMER: usize = 2;
/// The second look at the processor, soon after the first, which gives its first figure.
const SAMPLE_TIMER: usize = 3;
const SAMPLE_MS: u32 = 700;

/// Sizes in points.
const WIDTH: f32 = 356.0;
const GAP: f32 = 10.0;
const CARD_PAD: f32 = 14.0;
const CALENDAR: f32 = 196.0;
const MARGIN: f32 = 24.0;

/// What a point on the panel is over.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Target {
    /// Opens Windows' own calendar.
    Calendar,
    /// The widgets that open what they show.
    System,
    Storage,
    Clock,
}

/// What Notification Center shows.
#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
    /// Widgets rather than the calendar alone.
    pub widgets: bool,
    /// The clock widget reads as the menu bar's does.
    pub hour24: bool,
}

struct State {
    hwnd: HWND,
    scale: f32,
    surface: Option<Surface>,
    position: POINT,
    size: (i32, i32),
    hovered: Option<Target>,
    targets: Vec<(Target, [f32; 4])>,
    /// The screen's right edge and the menu bar's bottom, where the panel hangs from.
    anchor: POINT,
    monitor: RECT,
    done: bool,
    /// What to do once the panel is gone.
    after: Option<After>,
    /// Each card's place in the window, as last drawn, and the glass under each.
    cards: Vec<[f32; 4]>,
    glasses: Vec<crate::glass::Glass>,
    /// It opened over an app: every card's glass is flat.
    flat: bool,
    /// What was on the screen where the panel opened, which its cards bend.
    behind: Option<crate::lens::Picture>,
    options: Options,
    stats: widgets::Stats,
    /// The processor's times at the last look.
    cpu_before: Option<widgets::CpuTimes>,
}

impl State {
    /// How many rows of widgets there are: the clock and calendar alone where a screen has no
    /// room for both rows.
    fn widget_rows(&self) -> usize {
        let room = (self.monitor.bottom - self.anchor.y) as f32 - self.px(16.0);
        let both = self.px(2.0 * widgets::SIDE + GAP);
        if room >= both { 2 } else { 1 }
    }

    /// The panel's height.
    fn height(&self) -> f32 {
        if !self.options.widgets {
            return self.px(CALENDAR);
        }
        let rows = self.widget_rows() as f32;
        self.px(rows * widgets::SIDE + (rows - 1.0) * GAP)
    }

    /// Takes another look at the processor, memory and the drive.
    fn sample(&mut self) {
        let now = widgets::cpu_times();
        if let (Some(before), Some(now)) = (self.cpu_before, now) {
            self.stats.cpu = widgets::busy(before, now).or(self.stats.cpu);
        }
        self.cpu_before = now;
        self.stats.read();
    }
}

enum After {
    Run(PCWSTR),
    WindowsPanel,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Shows Notification Center hanging below the menu bar at the right of the screen around
/// `anchor`, until it's put away. Runs its own loop, so nothing may be borrowed.
/// Returns whether something was opened from it.
pub fn show(anchor: POINT, options: Options) -> bool {
    if STATE.with_borrow(|s| s.is_some()) {
        return false;
    }
    register_class();
    let scale = unsafe { GetDpiForSystem() } as f32 / 96.0;
    let Ok(hwnd) = crate::win::popup(
        WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
        w!("LimaniNotifications"),
        w!("Notification Center"),
    ) else {
        return false;
    };
    let monitor = crate::shell::screen_at(anchor).work;
    let mut state = State {
        hwnd,
        scale,
        surface: None,
        position: POINT::default(),
        size: (0, 0),
        hovered: None,
        targets: Vec::new(),
        anchor,
        monitor,
        done: false,
        after: None,
        cards: Vec::new(),
        glasses: Vec::new(),
        flat: false,
        behind: None,
        options,
        stats: widgets::Stats::default(),
        cpu_before: None,
    };
    if options.widgets {
        state.sample();
    }
    // Before anything of the panel shows: what's behind it.
    if crate::lens::on() {
        let right = monitor.right - (8.0 * scale) as i32;
        let top = anchor.y + (8.0 * scale) as i32;
        let panel = RECT {
            left: right - (WIDTH * scale) as i32,
            top,
            right,
            bottom: top + state.height() as i32,
        };
        state.flat = crate::lens::over_app(panel);
        state.behind = if state.flat {
            None
        } else {
            crate::lens::behind(crate::lens::widened(panel), crate::lens::CARD)
        };
    }
    state.draw();
    crate::win::raise(hwnd, SWP_SHOWWINDOW);
    for glass in &state.glasses {
        glass.restack(hwnd);
    }
    STATE.with_borrow_mut(|s| *s = Some(state));
    unsafe {
        let _ = SetForegroundWindow(hwnd);
        // Every click comes here, so one outside the panel puts it away.
        SetCapture(hwnd);
        crate::win::start_timer(hwnd, CLOCK_TIMER, ms_to_next_minute());
    }
    if options.widgets {
        crate::win::start_timer(hwnd, SAMPLE_TIMER, SAMPLE_MS);
        crate::win::start_timer(hwnd, REFRESH_TIMER, REFRESH_MS);
    }
    loop {
        if STATE.with_borrow(|s| s.as_ref().is_none_or(|s| s.done)) {
            break;
        }
        if !crate::win::pump() {
            break;
        }
    }
    let after = STATE.with_borrow_mut(|s| s.take().and_then(|s| s.after));
    unsafe {
        let _ = ReleaseCapture();
        let _ = DestroyWindow(hwnd);
    }
    match after {
        Some(After::WindowsPanel) => crate::shell::press_win_key(b'N'),
        Some(After::Run(target)) => crate::shell::open(target),
        None => return false,
    }
    true
}

fn ms_to_next_minute() -> u32 {
    let now = unsafe { GetLocalTime() };
    let into = u32::from(now.wSecond) * 1000 + u32::from(now.wMilliseconds);
    60_020 - into.min(59_999)
}

/// Days in `month` of `year`.
fn days_in(year: u16, month: u16) -> u16 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        _ => 28,
    }
}

/// The weekday (0 Sunday) of the 1st, given today's day of the month and weekday.
fn first_weekday(day: u16, weekday: u16) -> u16 {
    ((weekday as i32 - (day as i32 - 1)).rem_euclid(7)) as u16
}

impl State {
    fn px(&self, v: f32) -> f32 {
        v * self.scale
    }

    fn style(&self, size: f32, bold: bool) -> text::Style {
        text::Style {
            size: size * self.scale,
            bold,
        }
    }

    fn draw(&mut self) {
        let height = self.height();
        let m = self.px(MARGIN);
        let width = self.px(WIDTH);
        let (sw, sh) = ((width + 2.0 * m) as u32, (height + 2.0 * m) as u32);
        if self.surface.as_ref().map(Surface::size) != Some((sw, sh)) {
            self.surface = Surface::new(sw, sh);
        }
        self.size = (sw as i32, sh as i32);
        self.position = POINT {
            x: self.monitor.right - self.px(8.0) as i32 - sw as i32 + m as i32,
            y: self.anchor.y + self.px(8.0) as i32 - m as i32,
        };
        let Some(mut canvas) = self.paint(sw, sh) else {
            return;
        };
        if let Some(behind) = &self.behind {
            for &[left, top, width, height] in &self.cards {
                let bar = crate::glass::Bar {
                    left,
                    top,
                    width,
                    height,
                    radius: 18.0 * self.scale,
                };
                let style = crate::lens::CARD;
                crate::lens::paint(&mut canvas, behind, self.position, &bar, style, self.scale);
            }
        }
        if let Some(surface) = &self.surface {
            surface.present(self.hwnd, &canvas, self.position);
        }
        // A glass under each card; those left over hide.
        let radius = 18.0 * self.scale;
        while self.glasses.len() < self.cards.len() {
            self.glasses
                .push(crate::glass::Glass::new(crate::glass::CARD));
        }
        for (i, glass) in self.glasses.iter_mut().enumerate() {
            match self.cards.get(i) {
                Some(&[left, top, width, height]) => {
                    let bar = crate::glass::Bar {
                        left,
                        top,
                        width,
                        height,
                        radius,
                    };
                    glass.set_flat(self.flat);
                    glass.sync_panel(self.hwnd, self.position, (sw, sh), bar);
                }
                None => glass.hide(),
            }
        }
    }

    fn paint(&mut self, sw: u32, sh: u32) -> Option<Pixmap> {
        let mut canvas = Pixmap::new(sw, sh)?;
        let s = self.scale;
        let m = self.px(MARGIN);
        let width = self.px(WIDTH);
        let id = Transform::identity();
        self.targets.clear();
        // Over glass, which draws each card's shadow, background and edge, a card is only
        // kept clickable, and lit a little while the pointer is on it.
        let glass = crate::glass::on();
        let cards = RefCell::new(Vec::new());
        let card = |canvas: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, lit: bool| {
            let mut paint = Paint::default();
            if glass {
                cards.borrow_mut().push([x, y, w, h]);
                if let Some(shape) = rounded_rect(x, y, w, h, 18.0 * s) {
                    paint.set_color(crate::theme::ink(if lit { 18 } else { 1 }));
                    canvas.fill_shape(&shape, &paint);
                }
                return;
            }
            crate::render::shadow(
                canvas,
                x,
                y,
                w,
                h,
                18.0 * s,
                crate::render::Shadow {
                    steps: 6,
                    spread: 1.5 * s,
                    drop: 3.0 * s,
                    alpha: 9,
                },
            );
            if let Some(shape) = rounded_rect(x, y, w, h, 18.0 * s) {
                let shade = match (crate::theme::dark(), lit) {
                    (true, true) => 62,
                    (true, false) => 46,
                    (false, true) => 236,
                    (false, false) => 248,
                };
                paint.set_color(Color::from_rgba8(shade, shade, shade + 4, 242));
                canvas.fill_shape(&shape, &paint);
                crate::render::edge(canvas, &shape, 36);
            }
        };

        let y = m;
        let today = unsafe { GetLocalTime() };
        let (year, month, day, weekday) = (today.wYear, today.wMonth, today.wDay, today.wDayOfWeek);

        let names = [
            "JANUARY",
            "FEBRUARY",
            "MARCH",
            "APRIL",
            "MAY",
            "JUNE",
            "JULY",
            "AUGUST",
            "SEPTEMBER",
            "OCTOBER",
            "NOVEMBER",
            "DECEMBER",
        ];
        let month_name = names.get(month as usize - 1).copied().unwrap_or("");

        if self.options.widgets {
            // As your Mac's: the system and storage above, the calendar and clock below.
            let side = self.px(widgets::SIDE);
            let gap = self.px(GAP);
            let two = self.widget_rows() == 2;
            let grid: &[Target] = if two {
                &[
                    Target::System,
                    Target::Storage,
                    Target::Calendar,
                    Target::Clock,
                ]
            } else {
                &[Target::Calendar, Target::Clock]
            };
            for (i, &widget) in grid.iter().enumerate() {
                let x = m + (i % 2) as f32 * (side + gap);
                let top = y + (i / 2) as f32 * (side + gap);
                card(
                    &mut canvas,
                    x,
                    top,
                    side,
                    side,
                    self.hovered == Some(widget),
                );
                self.targets.push((widget, [x, top, side, side]));
                match widget {
                    Target::System => widgets::system(&mut canvas, x, top, s, &self.stats),
                    Target::Storage => widgets::storage(&mut canvas, x, top, s, &self.stats),
                    Target::Clock => {
                        let time = crate::menubar::time_text(self.options.hour24);
                        widgets::clock(&mut canvas, x, top, s, &time);
                    }
                    _ => widgets::calendar(
                        &mut canvas,
                        x,
                        top,
                        s,
                        month_name,
                        days_in(year, month),
                        first_weekday(day, weekday),
                        day,
                    ),
                }
            }
            self.cards = cards.into_inner();
            return Some(canvas);
        }

        // The calendar: the month's name in the accent, the weekdays, and the days, today circled.
        let cal_h = self.px(CALENDAR);
        card(
            &mut canvas,
            m,
            y,
            width,
            cal_h,
            self.hovered == Some(Target::Calendar),
        );
        self.targets.push((Target::Calendar, [m, y, width, cal_h]));
        let title = format!("{month_name} {year}");
        let x0 = m + self.px(CARD_PAD);
        let mut ty = y + self.px(CARD_PAD - 2.0);
        let inner = (width - self.px(CARD_PAD * 2.0)) as u32;
        if let Some((glyphs, _)) = text::render(&title, &self.style(12.0, true), inner) {
            let mut tinted = Pixmap::new(glyphs.width(), glyphs.height())?;
            // Tinted: the text's own shape, filled with the colour.
            let mut paint = Paint::default();
            let (r, g, b) = crate::theme::accent_text_rgb();
            paint.set_color(Color::from_rgba8(r, g, b, 255));
            tinted.fill_rect(
                tiny_skia::Rect::from_xywh(
                    0.0,
                    0.0,
                    glyphs.width() as f32,
                    glyphs.height() as f32,
                )?,
                &paint,
                id,
                None,
            );
            tinted.draw_pixmap(
                0,
                0,
                glyphs.as_ref(),
                &PixmapPaint {
                    blend_mode: tiny_skia::BlendMode::DestinationIn,
                    ..PixmapPaint::default()
                },
                id,
                None,
            );
            crate::render::blit(&mut canvas, &tinted, x0, ty, 1.0);
        }
        ty += self.px(24.0);
        let cell_w = (width - self.px(CARD_PAD * 2.0)) / 7.0;
        let cell_h = self.px(22.0);
        let start = widgets::week_start();
        let letters = ["S", "M", "T", "W", "T", "F", "S"];
        for i in 0..7 {
            let letter = letters[usize::from(start + i) % 7];
            if let Some((glyphs, used)) = text::render(letter, &self.style(10.5, true), 40) {
                crate::render::blit_text(
                    &mut canvas,
                    &glyphs,
                    x0 + cell_w * f32::from(i) + (cell_w - used as f32) / 2.0,
                    ty,
                    0.5,
                );
            }
        }
        ty += self.px(20.0);
        let first = first_weekday(day, weekday);
        for d in 1..=days_in(year, month) {
            let (col, row) = widgets::slot(d, first, start);
            let (col, row) = (f32::from(col), f32::from(row));
            let cx = x0 + cell_w * col + cell_w / 2.0;
            let cy = ty + cell_h * row + cell_h / 2.0;
            if d == day {
                let mut paint = Paint::default();
                paint.set_color(crate::theme::accent(255));
                if let Some(dot) = tiny_skia::PathBuilder::from_circle(cx, cy, self.px(10.5)) {
                    canvas.fill_shape(&dot, &paint);
                }
            }
            let label = d.to_string();
            if let Some((glyphs, used)) = text::render(&label, &self.style(11.5, d == day), 40) {
                crate::render::blit_text_on(
                    &mut canvas,
                    &glyphs,
                    cx - used as f32 / 2.0,
                    cy - glyphs.height() as f32 / 2.0,
                    1.0,
                    d == day,
                );
            }
        }
        self.cards = cards.into_inner();
        Some(canvas)
    }

    fn target_at(&self, x: i32, y: i32) -> Option<Target> {
        let (x, y) = (x as f32, y as f32);
        self.targets
            .iter()
            .find(|(_, [l, t, w, h])| x >= *l && x < l + w && y >= *t && y < t + h)
            .map(|(target, _)| *target)
    }

    /// Whether window point `(x, y)` is on one of the cards.
    fn inside(&self, x: i32, y: i32) -> bool {
        let m = self.px(MARGIN) as i32;
        x >= m && x < self.size.0 - m && y >= m && y < self.size.1 - m
    }
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok()?.as_mut().map(f))
}

unsafe extern "system" fn notifications_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let point = || crate::win::point(lparam);
    match message {
        WM_TIMER if wparam.0 == SAMPLE_TIMER => {
            crate::win::stop_timer(hwnd, SAMPLE_TIMER);
            with(|s| {
                s.sample();
                s.draw();
            });
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == CLOCK_TIMER => {
            crate::win::start_timer(hwnd, CLOCK_TIMER, ms_to_next_minute());
            with(|s| s.draw());
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == REFRESH_TIMER => {
            with(|s| {
                s.sample();
                s.draw();
            });
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 => {
            with(|s| s.done = true);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = point();
            with(|s| {
                let hovered = s.target_at(x, y);
                if hovered != s.hovered {
                    s.hovered = hovered;
                    s.draw();
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
            let (x, y) = point();
            // A click outside the cards puts the panel away; it was captured, so it came here.
            with(|s| {
                if !s.inside(x, y) {
                    if message == WM_LBUTTONDOWN {
                        crate::win::pressed_outside(crate::win::cursor());
                    }
                    s.done = true;
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = point();
            with(|s| {
                let after = match s.target_at(x, y) {
                    Some(Target::Calendar) => After::WindowsPanel,
                    Some(Target::System) => After::Run(w!("taskmgr.exe")),
                    Some(Target::Storage) => After::Run(w!("ms-settings:storagesense")),
                    Some(Target::Clock) => After::Run(w!("ms-settings:dateandtime")),
                    None => return,
                };
                s.after = Some(after);
                s.done = true;
            });
            LRESULT(0)
        }
        // Another window took the mouse (a menu, or Windows itself): put the panel away.
        WM_CAPTURECHANGED if lparam.0 != hwnd.0 as isize => {
            with(|s| s.done = true);
            LRESULT(0)
        }
        WM_ACTIVATE if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE => {
            with(|s| s.done = true);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

fn register_class() {
    crate::win::register(crate::win::class(
        w!("LimaniNotifications"),
        notifications_proc,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_calendar_knows_month_lengths_and_where_the_1st_falls() {
        assert_eq!(days_in(2024, 2), 29);
        assert_eq!(days_in(2026, 2), 28);
        assert_eq!(days_in(2026, 12), 31);
        // 5 December 2026 is a Saturday (6): the 1st was a Tuesday (2).
        assert_eq!(first_weekday(5, 6), 2);
    }
}
