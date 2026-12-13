//! Notification Center, hanging from the clock at the right of the main screen: widgets (see
//! `widgets`), or with those off a calendar of the month. Edit Widgets, under the widgets,
//! adds, removes and moves them. Windows' notifications aren't shown or read. Esc or a click
//! elsewhere closes it.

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
use crate::widgets::{self, Widget, Widgets, default_widgets};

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
/// The height of the buttons of editing, and a remove badge's radius.
const BUTTON_H: f32 = 30.0;
const BADGE: f32 = 9.0;
/// A card's corner radius.
const RADIUS: f32 = 18.0;

/// What a point on the panel is over.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Target {
    /// Opens Windows' own calendar.
    Calendar,
    /// The widgets that open what they show.
    System,
    Storage,
    Clock,
    Notes,
    /// The button under the widgets that starts editing.
    Edit,
    /// The buttons that end it, and put the widgets back as they came.
    Done,
    Reset,
    /// A widget's remove badge, and the button that adds a removed one back.
    Remove(Widget),
    Add(Widget),
    /// Says, in the add buttons' place, that there's no room for another widget.
    Full,
}

impl Target {
    /// Whether it's one of the buttons of editing, which are all that answer while editing.
    fn edits(self) -> bool {
        matches!(
            self,
            Target::Done | Target::Reset | Target::Remove(_) | Target::Add(_)
        )
    }
}

/// A card to draw: where it is, and its corners' radius.
type Card = ([f32; 4], f32);

/// Where everything goes, in the window.
struct Plan {
    widgets: Vec<(Widget, [f32; 4])>,
    buttons: Vec<(Target, [f32; 4])>,
    /// From the top of the first card to the bottom of the last.
    height: f32,
}

/// What Notification Center shows.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// Widgets rather than the calendar alone.
    pub widgets: bool,
    /// The clock widget reads as the menu bar's does.
    pub hour24: bool,
    /// The widgets to show, in order.
    pub order: Widgets,
    /// The Edit Widgets button shows.
    pub can_edit: bool,
}

struct State {
    hwnd: HWND,
    scale: f32,
    surface: Option<Surface>,
    position: POINT,
    size: (i32, i32),
    hovered: Option<Target>,
    /// What the button went down on: it's clicked only if let go there too.
    pressed: Option<Target>,
    targets: Vec<(Target, [f32; 4])>,
    /// The screen's right edge and the menu bar's bottom, where the panel hangs from.
    anchor: POINT,
    monitor: RECT,
    done: bool,
    /// What to do once the panel is gone.
    after: Option<After>,
    /// Each card, as last drawn, and the glass under each.
    cards: Vec<Card>,
    glasses: Vec<crate::glass::Glass>,
    /// It opened over an app: every card's glass is flat.
    flat: bool,
    /// What was on the screen where the panel opened, which its cards bend.
    behind: Option<crate::lens::Picture>,
    options: Options,
    stats: widgets::Stats,
    /// The note's first lines.
    note: Vec<String>,
    /// The processor's times at the last look.
    cpu_before: Option<widgets::CpuTimes>,
    /// Where each widget shown is, in the window, as last drawn.
    placed: Vec<(Widget, [f32; 4])>,
    /// The widgets are being added, removed and moved.
    editing: bool,
    /// The widget being dragged to another place.
    moving: Option<Widget>,
    /// The widget it last changed places with, until the pointer is off it: without this
    /// they would swap back and forth.
    swapped: Option<Widget>,
}

impl State {
    /// How many rows of widgets the screen has room for.
    fn room_for_rows(&self) -> usize {
        let mut room = (self.monitor.bottom - self.anchor.y) as f32 - self.px(16.0);
        // The buttons under them need room too: Edit Widgets, and while editing two rows.
        if self.options.can_edit {
            room -= 2.0 * self.px(BUTTON_H + GAP);
        }
        let row = self.px(widgets::SIDE + GAP);
        (((room + self.px(GAP)) / row) as usize).max(1)
    }

    /// Where the widgets and the buttons under them go: two widgets across, then while
    /// editing those that can be added and Reset and Done, otherwise Edit Widgets.
    fn plan(&self) -> Plan {
        let mut plan = Plan {
            widgets: Vec::new(),
            buttons: Vec::new(),
            height: self.px(CALENDAR),
        };
        if !self.options.widgets {
            return plan;
        }
        let m = self.px(MARGIN);
        let (side, gap) = (self.px(widgets::SIDE), self.px(GAP));
        let button = self.px(BUTTON_H);
        let across = |i: usize| m + (i % 2) as f32 * (side + gap);
        let shown = self.options.order.shown();
        for (i, &widget) in shown.iter().take(2 * self.room_for_rows()).enumerate() {
            let top = m + (i / 2) as f32 * (side + gap);
            plan.widgets.push((widget, [across(i), top, side, side]));
        }
        // Where the next thing under the widgets starts.
        let mut top = m + plan.widgets.len().div_ceil(2) as f32 * (side + gap);
        if self.editing {
            let mut hidden = self.options.order.hidden();
            if !hidden.is_empty() && shown.len() >= 2 * self.room_for_rows() {
                let area = [m, top, self.px(WIDTH), button];
                plan.buttons.push((Target::Full, area));
                top += button + gap;
                hidden.clear();
            }
            for pair in hidden.chunks(2) {
                for (i, &widget) in pair.iter().enumerate() {
                    let area = [across(i), top, side, button];
                    plan.buttons.push((Target::Add(widget), area));
                }
                top += button + gap;
            }
            for (i, target) in [Target::Reset, Target::Done].into_iter().enumerate() {
                plan.buttons.push((target, [across(i), top, side, button]));
            }
            top += button + gap;
        } else if self.options.can_edit {
            let narrow = crate::control::edit_width("Edit Widgets", self.scale);
            let low = self.px(crate::control::EDIT_H);
            let left = (m + (self.px(WIDTH) - narrow) / 2.0).round();
            plan.buttons.push((Target::Edit, [left, top, narrow, low]));
            top += low + gap;
        }
        plan.height = (top - gap - m).max(0.0);
        plan
    }

    /// The panel's height.
    fn height(&self) -> f32 {
        self.plan().height
    }

    /// The widget under `(x, y)`.
    fn widget_at(&self, x: i32, y: i32) -> Option<Widget> {
        let (x, y) = (x as f32, y as f32);
        self.placed
            .iter()
            .find(|(_, [l, t, w, h])| x >= *l && x < l + w && y >= *t && y < t + h)
            .map(|(widget, _)| *widget)
    }

    /// Takes hold of the widget under `(x, y)`, to move it.
    fn start_moving(&mut self, x: i32, y: i32) {
        self.moving = self.widget_at(x, y);
        self.swapped = None;
    }

    /// Moves the held widget to the place under `(x, y)`; below them all, to the end.
    /// Returns whether anything moved.
    fn move_over(&mut self, x: i32, y: i32) -> bool {
        let Some(moving) = self.moving else {
            return false;
        };
        let before = self.options.order;
        match self.widget_at(x, y) {
            Some(over) if over == moving => self.swapped = None,
            Some(over) if self.swapped != Some(over) => {
                self.options.order.move_to(moving, over);
                self.swapped = Some(over);
            }
            Some(_) => {}
            None => {
                let bottom = self
                    .placed
                    .iter()
                    .map(|(_, a)| a[1] + a[3])
                    .fold(0.0, f32::max);
                if y as f32 >= bottom {
                    self.options.order.move_to_end(moving);
                }
            }
        }
        self.options.order != before
    }

    /// Starts or ends editing.
    fn set_editing(&mut self, editing: bool) {
        self.editing = editing;
        self.moving = None;
        self.hovered = None;
    }

    /// Does what a click on `target` does: for editing's buttons here, and for a widget or
    /// the calendar once the panel is put away.
    fn click(&mut self, target: Target) {
        let after = match target {
            Target::Full => return,
            Target::Edit => return self.set_editing(true),
            Target::Done => return self.set_editing(false),
            Target::Reset => return self.options.order = default_widgets(),
            Target::Remove(widget) => return self.options.order.remove(widget),
            Target::Add(widget) => return self.options.order.add(widget),
            Target::Calendar => After::WindowsPanel,
            Target::System => After::Run(w!("taskmgr.exe")),
            Target::Storage => After::Run(w!("ms-settings:storagesense")),
            Target::Clock => After::Run(w!("ms-settings:dateandtime")),
            Target::Notes => After::Note,
        };
        self.after = Some(after);
        self.done = true;
    }

    /// Takes another look at the processor, memory, the drive and the note.
    fn sample(&mut self) {
        let now = widgets::cpu_times();
        if let (Some(before), Some(now)) = (self.cpu_before, now) {
            self.stats.cpu = widgets::busy(before, now).or(self.stats.cpu);
        }
        self.cpu_before = now;
        self.stats.read();
        self.note = widgets::read_note();
    }
}

enum After {
    Run(PCWSTR),
    WindowsPanel,
    /// The note, in Notepad.
    Note,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Shows Notification Center hanging below the menu bar at the right of the screen around
/// `anchor`, until it's put away. Runs its own loop, so nothing may be borrowed.
/// Returns whether something was opened from it, and which widgets it has then.
pub fn show(anchor: POINT, options: Options) -> (bool, Widgets) {
    let mut order = options.order;
    if STATE.with_borrow(|s| s.is_some()) {
        return (false, order);
    }
    register_class();
    let scale = unsafe { GetDpiForSystem() } as f32 / 96.0;
    let Ok(hwnd) = crate::win::popup(
        WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
        w!("LimaniNotifications"),
        w!("Notification Center"),
    ) else {
        return (false, order);
    };
    let monitor = crate::shell::screen_at(anchor).work;
    let mut state = State {
        hwnd,
        scale,
        surface: None,
        position: POINT::default(),
        size: (0, 0),
        hovered: None,
        pressed: None,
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
        note: Vec::new(),
        cpu_before: None,
        placed: Vec::new(),
        editing: false,
        moving: None,
        swapped: None,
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
        // It grows while widgets are edited, so the picture reaches the screen's bottom.
        let behind = RECT {
            bottom: crate::shell::screen_at(anchor).monitor.bottom,
            ..panel
        };
        state.flat = crate::lens::over_app(panel);
        state.behind = if state.flat {
            None
        } else {
            crate::lens::behind(crate::lens::widened(behind), crate::lens::CARD)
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
    let after = STATE.with_borrow_mut(|s| {
        s.take().and_then(|s| {
            order = s.options.order;
            s.after
        })
    });
    unsafe {
        let _ = ReleaseCapture();
        let _ = DestroyWindow(hwnd);
    }
    match after {
        Some(After::WindowsPanel) => crate::shell::press_win_key(b'N'),
        Some(After::Run(target)) => crate::shell::open(target),
        Some(After::Note) => open_note(),
        None => return (false, order),
    }
    (true, order)
}

/// Opens the note in Notepad, making an empty one first where there's none.
fn open_note() {
    let Some(path) = widgets::note_path() else {
        return;
    };
    if let Some(folder) = path.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    let _ = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path);
    crate::shell::edit_in_notepad(&path);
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
            for &([left, top, width, height], radius) in &self.cards {
                let bar = crate::glass::Bar {
                    left,
                    top,
                    width,
                    height,
                    radius,
                };
                let style = crate::lens::CARD;
                crate::lens::paint(&mut canvas, behind, self.position, &bar, style, self.scale);
            }
        }
        if let Some(surface) = &self.surface {
            surface.present(self.hwnd, &canvas, self.position);
        }
        // A glass under each card; those left over hide.
        while self.glasses.len() < self.cards.len() {
            self.glasses
                .push(crate::glass::Glass::new(crate::glass::CARD));
        }
        for (i, glass) in self.glasses.iter_mut().enumerate() {
            match self.cards.get(i) {
                Some(&([left, top, width, height], radius)) => {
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
        let card = |canvas: &mut Pixmap, [x, y, w, h]: [f32; 4], radius: f32, lit: bool| {
            let mut paint = Paint::default();
            if glass {
                cards.borrow_mut().push(([x, y, w, h], radius));
                if let Some(shape) = rounded_rect(x, y, w, h, radius) {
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
                radius,
                crate::render::Shadow {
                    steps: 6,
                    spread: 1.5 * s,
                    drop: 3.0 * s,
                    alpha: 9,
                },
            );
            if let Some(shape) = rounded_rect(x, y, w, h, radius) {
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
            let plan = self.plan();
            for &(widget, area) in &plan.widgets {
                let [x, top, ..] = area;
                let target = match widget {
                    Widget::System => Target::System,
                    Widget::Storage => Target::Storage,
                    Widget::Calendar => Target::Calendar,
                    Widget::Clock => Target::Clock,
                    Widget::Notes => Target::Notes,
                };
                let lit = if self.editing {
                    self.moving == Some(widget)
                } else {
                    self.hovered == Some(target)
                };
                card(&mut canvas, area, RADIUS * s, lit);
                self.targets.push((target, area));
                match widget {
                    Widget::System => widgets::system(&mut canvas, x, top, s, &self.stats),
                    Widget::Storage => widgets::storage(&mut canvas, x, top, s, &self.stats),
                    Widget::Clock => {
                        let time = crate::menubar::time_text(self.options.hour24);
                        widgets::clock(&mut canvas, x, top, s, &time);
                    }
                    Widget::Notes => widgets::notes(&mut canvas, x, top, s, &self.note),
                    Widget::Calendar => widgets::calendar(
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
            for &(target, area) in &plan.buttons {
                let [x, top, w, h] = area;
                card(&mut canvas, area, h / 2.0, self.hovered == Some(target));
                self.targets.push((target, area));
                let words = match target {
                    Target::Edit => "Edit Widgets".to_owned(),
                    Target::Done => "Done".to_owned(),
                    Target::Reset => "Reset".to_owned(),
                    Target::Add(widget) => format!("+  {}", widget.name()),
                    Target::Full => "Remove a widget to make room".to_owned(),
                    _ => continue,
                };
                let size = if target == Target::Edit {
                    crate::control::EDIT_TEXT
                } else {
                    12.0
                };
                if let Some((glyphs, used)) =
                    text::render(&words, &self.style(size, true), w as u32)
                {
                    crate::render::blit_text(
                        &mut canvas,
                        &glyphs,
                        (x + (w - used as f32) / 2.0).round(),
                        (top + (h - glyphs.height() as f32) / 2.0).round(),
                        1.0,
                    );
                }
            }
            if self.editing {
                for &(widget, [x, top, ..]) in &plan.widgets {
                    let r = BADGE * s;
                    let (cx, cy) = (x + r / 2.0, top + r / 2.0);
                    let target = Target::Remove(widget);
                    // A little past the badge, so it's easy to press, and found before the
                    // widget it sits on.
                    let reach = r + 3.0 * s;
                    let area = [cx - reach, cy - reach, 2.0 * reach, 2.0 * reach];
                    self.targets.insert(0, (target, area));
                    badge(&mut canvas, cx, cy, s, self.hovered == Some(target));
                }
            }
            self.placed = plan.widgets;
            self.cards = cards.into_inner();
            return Some(canvas);
        }

        // The calendar: the month's name in the accent, the weekdays, and the days, today circled.
        let cal_h = self.px(CALENDAR);
        card(
            &mut canvas,
            [m, y, width, cal_h],
            RADIUS * s,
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
            .filter(|(target, _)| !self.editing || target.edits())
            .find(|(_, [l, t, w, h])| x >= *l && x < l + w && y >= *t && y < t + h)
            .map(|(target, _)| *target)
    }

    /// Whether window point `(x, y)` is on one of the cards.
    fn inside(&self, x: i32, y: i32) -> bool {
        let m = self.px(MARGIN) as i32;
        x >= m && x < self.size.0 - m && y >= m && y < self.size.1 - m
    }
}

/// The grey disc with a minus on it that removes a widget.
fn badge(canvas: &mut Pixmap, cx: f32, cy: f32, s: f32, lit: bool) {
    let grey = if lit { 232 } else { 190 };
    let disc = Color::from_rgba8(grey, grey, grey + 6, 255);
    crate::render::circle(canvas, cx, cy, BADGE * s, disc);
    let minus = Color::from_rgba8(40, 40, 44, 255);
    crate::render::fill_rounded(canvas, cx - 4.5 * s, cy - s, 9.0 * s, 2.0 * s, s, minus);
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
            with(|s| {
                if s.editing {
                    s.set_editing(false);
                    s.draw();
                } else {
                    s.done = true;
                }
            });
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = point();
            with(|s| {
                if s.moving.is_some() {
                    if s.move_over(x, y) {
                        s.draw();
                    }
                    return;
                }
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
                if message == WM_LBUTTONDOWN {
                    s.pressed = s.target_at(x, y);
                }
                // A badge reaches a little past its card, so a press there counts too.
                if !s.inside(x, y) && s.target_at(x, y).is_none() {
                    if message == WM_LBUTTONDOWN {
                        crate::win::pressed_outside(crate::win::cursor());
                    }
                    s.done = true;
                } else if s.editing && message == WM_LBUTTONDOWN && s.target_at(x, y).is_none() {
                    s.start_moving(x, y);
                    s.draw();
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = point();
            with(|s| {
                let pressed = s.pressed.take();
                if s.moving.take().is_some() {
                    s.draw();
                    return;
                }
                if let Some(target) = s.target_at(x, y)
                    && pressed == Some(target)
                {
                    s.click(target);
                    if !s.done {
                        s.draw();
                    }
                }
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
    use crate::arrangement::Item;

    fn panel() -> State {
        State {
            hwnd: HWND::default(),
            scale: 1.0,
            surface: None,
            position: POINT::default(),
            size: (0, 0),
            hovered: None,
            pressed: None,
            targets: Vec::new(),
            anchor: POINT { x: 1900, y: 28 },
            monitor: RECT {
                left: 0,
                top: 28,
                right: 1920,
                bottom: 1080,
            },
            done: false,
            after: None,
            cards: Vec::new(),
            glasses: Vec::new(),
            flat: false,
            behind: None,
            options: Options {
                widgets: true,
                hour24: true,
                order: default_widgets(),
                can_edit: true,
            },
            stats: widgets::Stats::default(),
            note: Vec::new(),
            cpu_before: None,
            placed: Vec::new(),
            editing: false,
            moving: None,
            swapped: None,
        }
    }

    /// Draws the panel, which also finds where everything is.
    fn painted(state: &mut State) -> Pixmap {
        let (width, height) = (WIDTH + 2.0 * MARGIN, state.height() + 2.0 * MARGIN);
        state.size = (width as i32, height as i32);
        state.paint(width as u32, height as u32).unwrap()
    }

    fn middle(state: &State, wanted: Target) -> (i32, i32) {
        let found = state.targets.iter().find(|(target, _)| *target == wanted);
        let [x, y, w, h] = found.unwrap().1;
        ((x + w / 2.0) as i32, (y + h / 2.0) as i32)
    }

    #[test]
    fn editing_removes_adds_and_moves_widgets() {
        let mut state = panel();
        painted(&mut state);
        let bare = state.height();
        let (x, y) = middle(&state, Target::Edit);
        assert_eq!(state.target_at(x, y), Some(Target::Edit));
        state.click(Target::Edit);
        painted(&mut state);
        // Widgets don't open anything while editing; their badges answer.
        let (x, y) = middle(&state, Target::Storage);
        assert_eq!(state.target_at(x, y), None);
        assert_eq!(state.widget_at(x, y), Some(Widget::Storage));
        let (x, y) = middle(&state, Target::Remove(Widget::Storage));
        assert_eq!(state.target_at(x, y), Some(Target::Remove(Widget::Storage)));
        state.click(Target::Remove(Widget::Storage));
        painted(&mut state);
        assert_eq!(state.placed.len(), 3);
        assert_eq!(
            state.options.order.hidden(),
            [Widget::Storage, Widget::Notes]
        );
        state.click(Target::Add(Widget::Storage));
        painted(&mut state);
        assert_eq!(state.options.order.shown().last(), Some(&Widget::Storage));
        // The clock, dragged onto the system widget, takes its place.
        let from = middle(&state, Target::Clock);
        let to = middle(&state, Target::System);
        state.start_moving(from.0, from.1);
        assert!(state.move_over(to.0, to.1));
        painted(&mut state);
        assert!(!state.move_over(to.0, to.1), "it doesn't swap back");
        assert_eq!(state.options.order.shown()[0], Widget::Clock);
        state.moving = None;
        state.click(Target::Reset);
        assert_eq!(state.options.order, default_widgets());
        state.click(Target::Done);
        painted(&mut state);
        assert_eq!(state.height(), bare);
        assert!(!state.done);
    }

    #[test]
    fn a_full_screen_says_so_instead_of_offering_more() {
        let mut state = panel();
        // Room for two rows and the buttons, not for a third.
        state.monitor.bottom = 560;
        state.click(Target::Edit);
        painted(&mut state);
        assert_eq!(state.placed.len(), 4);
        middle(&state, Target::Full);
        assert!(
            !state
                .targets
                .iter()
                .any(|(t, _)| matches!(t, Target::Add(_)))
        );
        let done = middle(&state, Target::Done);
        assert!(done.1 - (MARGIN as i32) < 560 - 28);
        state.click(Target::Remove(Widget::Clock));
        painted(&mut state);
        middle(&state, Target::Add(Widget::Notes));
    }

    #[test]
    fn with_every_widget_removed_the_button_still_offers_them_back() {
        let mut state = panel();
        state.options.order = Widgets::of(&[]);
        painted(&mut state);
        assert!(state.placed.is_empty());
        state.click(Target::Edit);
        painted(&mut state);
        for &widget in Widget::ALL {
            middle(&state, Target::Add(widget));
        }
        middle(&state, Target::Done);
    }

    /// Draws the panel as it opens and while editing, on a plain backdrop, for a look.
    #[test]
    #[ignore = "writes widgets.png"]
    fn preview() {
        let mut plain = panel();
        plain.stats.read();
        plain.stats.cpu = Some(0.3);
        let mut editing = panel();
        editing.stats = plain.stats;
        editing.click(Target::Edit);
        editing.click(Target::Remove(Widget::Storage));
        editing.click(Target::Add(Widget::Notes));
        editing.note = [
            "Shopping",
            "milk and eggs",
            "",
            "call the plumber about the sink",
        ]
        .map(str::to_owned)
        .to_vec();
        let images = [painted(&mut plain), painted(&mut editing)];
        let w = images[0].width();
        let h = images.iter().map(Pixmap::height).max().unwrap();
        let mut sheet = Pixmap::new(2 * w, h).unwrap();
        sheet.fill(Color::from_rgba8(70, 90, 120, 255));
        for (i, image) in images.iter().enumerate() {
            crate::render::blit(&mut sheet, image, i as f32 * w as f32, 0.0, 1.0);
        }
        sheet.save_png("widgets.png").unwrap();
    }

    #[test]
    fn the_calendar_knows_month_lengths_and_where_the_1st_falls() {
        assert_eq!(days_in(2024, 2), 29);
        assert_eq!(days_in(2026, 2), 28);
        assert_eq!(days_in(2026, 12), 31);
        // 5 December 2026 is a Saturday (6): the 1st was a Tuesday (2).
        assert_eq!(first_weekday(5, 6), 2);
    }
}
