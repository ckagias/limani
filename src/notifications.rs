//! Notification Center, as on macOS Tahoe: clicking the clock shows the notifications waiting
//! in Windows as cards down the right of the main screen, newest first, and a calendar of the
//! month below them. Hovering a card shows a ✕ that clears it, Clear All clears them all, and
//! clicking a card brings its app forward and clears it. Esc or a click elsewhere closes it.
//!
//! Windows lets other programs read and clear notifications once the user allows it (Privacy
//! & security > Notifications); until then a card says how. Windows doesn't let anyone else
//! press a notification's own buttons or open the exact thing it's about, so a click can only
//! bring its app forward.

use std::cell::RefCell;
use std::sync::Mutex;

use tiny_skia::{Color, Paint, Pixmap, PixmapPaint, Stroke, Transform};
use windows::UI::Notifications::KnownNotificationBindings;
use windows::UI::Notifications::Management::{
    UserNotificationListener, UserNotificationListenerAccessStatus,
};
use windows::UI::Notifications::NotificationKinds;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, PostMessageW, SWP_SHOWWINDOW, SetForegroundWindow, WA_INACTIVE,
    WM_ACTIVATE, WM_APP, WM_CAPTURECHANGED, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_RBUTTONDOWN, WM_TIMER, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};
use windows::core::w;

use crate::render::Canvas;
use crate::render::rounded_rect;
use crate::surface::Surface;
use crate::text;

/// Posted to the panel when the notifications have been read again.
const WM_READ: u32 = WM_APP + 1;
/// Reads again while open, as new notifications arrive.
const REFRESH_TIMER: usize = 1;
const REFRESH_MS: u32 = 3000;

/// Sizes in points.
const WIDTH: f32 = 356.0;
const GAP: f32 = 10.0;
const CARD_PAD: f32 = 14.0;
const HEADER: f32 = 30.0;
const CALENDAR: f32 = 196.0;
const MARGIN: f32 = 24.0;
const RED: (u8, u8, u8) = (255, 69, 58);

/// A notification waiting in Windows.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    id: u32,
    app: String,
    aumid: String,
    title: String,
    body: String,
    /// When it arrived, in seconds since 1970.
    time: i64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Access {
    Unknown,
    Allowed,
    Denied,
}

/// What the last read found.
static READ: Mutex<(Access, Vec<Note>)> = Mutex::new((Access::Unknown, Vec::new()));

/// What one of Windows' notification calls should do, on a thread of its own.
enum Job {
    Read,
    Remove(u32),
    ClearAll,
}

/// Does `job` on a background thread, then reads the notifications again and tells `notify`.
fn run(job: Job, notify: HWND) {
    let notify = notify.0 as usize;
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let Ok(listener) = UserNotificationListener::Current() else {
            return;
        };
        let allowed =
            listener.GetAccessStatus().ok() == Some(UserNotificationListenerAccessStatus::Allowed);
        if allowed {
            match job {
                Job::Read => {}
                Job::Remove(id) => {
                    let _ = listener.RemoveNotification(id);
                }
                Job::ClearAll => {
                    let _ = listener.ClearNotifications();
                }
            }
        }
        let notes = if allowed {
            read(&listener).unwrap_or_default()
        } else {
            Vec::new()
        };
        if let Ok(mut state) = READ.lock() {
            *state = (
                if allowed {
                    Access::Allowed
                } else {
                    Access::Denied
                },
                notes,
            );
        }
        unsafe {
            let _ = PostMessageW(Some(HWND(notify as *mut _)), WM_READ, WPARAM(0), LPARAM(0));
        }
    });
}

/// Every toast waiting, newest first.
fn read(listener: &UserNotificationListener) -> Option<Vec<Note>> {
    let found = listener
        .GetNotificationsAsync(NotificationKinds::Toast)
        .ok()?
        .join()
        .ok()?;
    let generic = KnownNotificationBindings::ToastGeneric().ok()?;
    let mut notes = Vec::new();
    for notification in found {
        let texts: Vec<String> = notification
            .Notification()
            .and_then(|n| n.Visual())
            .and_then(|v| v.GetBinding(&generic))
            .and_then(|b| b.GetTextElements())
            .map(|elements| {
                elements
                    .into_iter()
                    .filter_map(|e| e.Text().ok())
                    .map(|t| t.to_string_lossy())
                    .filter(|t| !t.trim().is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let app = notification.AppInfo().ok();
        let name = app
            .as_ref()
            .and_then(|a| a.DisplayInfo().ok())
            .and_then(|d| d.DisplayName().ok())
            .map(|n| n.to_string_lossy())
            .unwrap_or_default();
        let aumid = app
            .as_ref()
            .and_then(|a| a.AppUserModelId().ok())
            .map(|n| n.to_string_lossy())
            .unwrap_or_default();
        let ticks = notification
            .CreationTime()
            .map(|t| t.universal_time)
            .unwrap_or(0);
        notes.push(Note {
            id: notification.Id().unwrap_or(0),
            app: name,
            aumid,
            title: texts.first().cloned().unwrap_or_default(),
            body: texts
                .get(1..)
                .map(|rest| rest.join(" "))
                .unwrap_or_default(),
            time: ticks / 10_000_000 - 11_644_473_600,
        });
    }
    notes.sort_by(|a, b| b.time.cmp(&a.time));
    Some(notes)
}

/// How long ago `time` was, as macOS puts it: "now", "5m ago", "2h ago", "Yesterday", or the
/// date. `now` is in the same seconds, `days_ago` how many calendar days back it fell.
fn ago(time: i64, now: i64, days_ago: i64) -> String {
    let seconds = (now - time).max(0);
    match (seconds, days_ago) {
        (0..60, _) => "now".to_owned(),
        (60..3600, _) => format!("{}m ago", seconds / 60),
        (_, 0) => format!("{}h ago", seconds / 3600),
        (_, 1) => "Yesterday".to_owned(),
        _ => format!("{}d ago", days_ago),
    }
}

/// What a point on the panel is over.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Target {
    Card(usize),
    Close(usize),
    ClearAll,
    Access,
    /// Opens Windows' own calendar and notifications.
    Calendar,
}

struct State {
    hwnd: HWND,
    scale: f32,
    surface: Option<Surface>,
    position: POINT,
    size: (i32, i32),
    access: Access,
    notes: Vec<Note>,
    /// How many cards are scrolled past.
    skip: usize,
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
}

enum After {
    Open(String),
    Settings,
    WindowsPanel,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Shows Notification Center hanging below the menu bar at the right of the screen around
/// `anchor`, until it's put away. Runs its own loop, so nothing may be borrowed.
pub fn show(anchor: POINT) {
    if STATE.with_borrow(|s| s.is_some()) {
        return;
    }
    register_class();
    let scale = unsafe { GetDpiForSystem() } as f32 / 96.0;
    let Ok(hwnd) = crate::win::popup(
        WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
        w!("LimaniNotifications"),
        w!("Notification Center"),
    ) else {
        return;
    };
    let monitor = crate::shell::screen_at(anchor).work;
    let (access, notes) = READ
        .lock()
        .map(|r| r.clone())
        .unwrap_or((Access::Unknown, Vec::new()));
    let mut state = State {
        hwnd,
        scale,
        surface: None,
        position: POINT::default(),
        size: (0, 0),
        access,
        notes,
        skip: 0,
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
    };
    // Before anything of the panel shows: the whole column the cards may stand in.
    if crate::lens::on() {
        let right = monitor.right - (8.0 * scale) as i32;
        let top = anchor.y + (8.0 * scale) as i32;
        state.flat = crate::lens::over_app(RECT {
            left: right - (WIDTH * scale) as i32,
            top,
            right,
            bottom: top + state.fit().0 as i32,
        });
        let area = crate::lens::widened(RECT {
            left: right - (WIDTH * scale) as i32,
            top: anchor.y,
            right,
            bottom: monitor.bottom,
        });
        state.behind = if state.flat {
            None
        } else {
            crate::lens::behind(area, crate::lens::CARD)
        };
    }
    state.draw();
    crate::win::raise(hwnd, SWP_SHOWWINDOW);
    for glass in &state.glasses {
        glass.restack(hwnd);
    }
    STATE.with_borrow_mut(|s| *s = Some(state));
    run(Job::Read, hwnd);
    unsafe {
        let _ = SetForegroundWindow(hwnd);
        // Every click comes here, so one outside the panel puts it away.
        SetCapture(hwnd);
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
        Some(After::Open(aumid)) => open_app(&aumid),
        Some(After::Settings) => crate::shell::open(w!("ms-settings:privacy-notifications")),
        Some(After::WindowsPanel) => crate::shell::press_win_key(b'N'),
        None => {}
    }
}

/// Brings app `aumid` forward, starting it if it isn't running.
fn open_app(aumid: &str) {
    if aumid.is_empty() {
        return;
    }
    let lower = aumid.to_lowercase();
    let window = crate::running::taskbar_windows()
        .into_iter()
        .find(|w| w.aumid.as_deref() == Some(lower.as_str()));
    match window {
        Some(window) => crate::running::activate(window.hwnd),
        None => {
            crate::shell::open_path(format!(r"shell:AppsFolder\{aumid}"));
        }
    }
}

/// Seconds since 1970, and today's date.
fn now() -> (i64, (u16, u16, u16, u16)) {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let local = unsafe { GetLocalTime() };
    (
        seconds,
        (local.wYear, local.wMonth, local.wDay, local.wDayOfWeek),
    )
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

    /// How tall a notification's card is.
    fn card_height(&self) -> f32 {
        self.px(CARD_PAD * 2.0 + 16.0 + 18.0 + 32.0)
    }

    /// The panel's full height for what it shows now, and how many cards fit.
    fn fit(&self) -> (f32, usize) {
        let room = (self.monitor.bottom - self.anchor.y) as f32 - self.px(16.0 + 2.0 * MARGIN);
        let fixed = self.px(HEADER + GAP + CALENDAR);
        let card = self.card_height() + self.px(GAP);
        let wanted = match self.access {
            Access::Allowed => self.notes.len().max(1),
            _ => 1,
        };
        let fits = (((room - fixed) / card).floor().max(1.0) as usize).min(wanted);
        (fixed + fits as f32 * card, fits)
    }

    fn draw(&mut self) {
        let (height, fits) = self.fit();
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
        self.skip = self.skip.min(self.notes.len().saturating_sub(fits));
        let Some(mut canvas) = self.paint(sw, sh, fits) else {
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

    fn paint(&mut self, sw: u32, sh: u32, fits: usize) -> Option<Pixmap> {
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

        // The heading, with Clear All at the right while there's something to clear.
        let mut y = m;
        if let Some((glyphs, _)) =
            text::render("Notifications", &self.style(15.0, true), width as u32)
        {
            let (x, ty) = (
                m + self.px(6.0),
                y + (self.px(HEADER) - glyphs.height() as f32) / 2.0,
            );
            // It sits on the wallpaper: a soft dark shadow keeps it readable on a light one.
            let mut shadow = glyphs.clone();
            for pixel in shadow.pixels_mut() {
                *pixel = tiny_skia::PremultipliedColorU8::from_rgba(0, 0, 0, pixel.alpha())
                    .unwrap_or(*pixel);
            }
            for (dx, dy) in [
                (0.0, 1.0),
                (1.0, 1.0),
                (-1.0, 1.0),
                (0.0, 2.0),
                (1.0, 0.0),
                (-1.0, 0.0),
            ] {
                crate::render::blit(
                    &mut canvas,
                    &shadow,
                    x + dx * self.scale,
                    ty + dy * self.scale,
                    0.22,
                );
            }
            crate::render::blit(&mut canvas, &glyphs, x, ty, 1.0);
        }
        if self.access == Access::Allowed && !self.notes.is_empty() {
            let lit = self.hovered == Some(Target::ClearAll);
            if let Some((glyphs, used)) =
                text::render("Clear All", &self.style(12.0, false), width as u32)
            {
                let (bw, bh) = (used as f32 + self.px(20.0), self.px(24.0));
                let (bx, by) = (m + width - bw, y + (self.px(HEADER) - bh) / 2.0);
                let mut paint = Paint::default();
                paint.set_color(crate::theme::rgba(
                    [58, 58, 62, if lit { 245 } else { 215 }],
                    [236, 236, 240, if lit { 250 } else { 225 }],
                ));
                if let Some(shape) = rounded_rect(bx, by, bw, bh, bh / 2.0) {
                    canvas.fill_shape(&shape, &paint);
                }
                crate::render::blit_text(
                    &mut canvas,
                    &glyphs,
                    bx + self.px(10.0),
                    by + (bh - glyphs.height() as f32) / 2.0,
                    1.0,
                );
                self.targets.push((Target::ClearAll, [bx, by, bw, bh]));
            }
        }
        y += self.px(HEADER + GAP);

        // The cards, or a card saying there's nothing, or how to allow reading them.
        let h = self.card_height();
        let (now_s, (year, month, day, weekday)) = now();
        let inner = (width - self.px(CARD_PAD * 2.0)) as u32;
        match self.access {
            Access::Allowed if !self.notes.is_empty() => {
                let shown: Vec<(usize, Note)> = self
                    .notes
                    .iter()
                    .cloned()
                    .enumerate()
                    .skip(self.skip)
                    .take(fits)
                    .collect();
                for (i, note) in shown {
                    let lit =
                        matches!(self.hovered, Some(Target::Card(n) | Target::Close(n)) if n == i);
                    card(&mut canvas, m, y, width, h, lit);
                    self.targets.push((Target::Card(i), [m, y, width, h]));
                    let x = m + self.px(CARD_PAD);
                    let mut ty = y + self.px(CARD_PAD);
                    let days_ago = (now_s / 86_400) - (note.time / 86_400);
                    let when = ago(note.time, now_s, days_ago);
                    let small = self.style(11.0, false);
                    if let Some((glyphs, used)) = text::render(&when, &small, inner) {
                        crate::render::blit_text(
                            &mut canvas,
                            &glyphs,
                            m + width - self.px(CARD_PAD) - used as f32,
                            ty,
                            0.55,
                        );
                    }
                    let app = if note.app.is_empty() {
                        "Notification".to_owned()
                    } else {
                        note.app.to_uppercase()
                    };
                    if let Some((glyphs, _)) =
                        text::render(&app, &small, inner - self.px(70.0) as u32)
                    {
                        crate::render::blit_text(&mut canvas, &glyphs, x, ty, 0.55);
                    }
                    ty += self.px(18.0);
                    if let Some((glyphs, _)) =
                        text::render(&note.title, &self.style(13.0, true), inner)
                    {
                        crate::render::blit_text(&mut canvas, &glyphs, x, ty, 1.0);
                    }
                    ty += self.px(18.0);
                    let lines = crate::dialog::wrap(&note.body, &self.style(12.5, false), inner);
                    for (n, line) in lines.iter().take(2).enumerate() {
                        let line = if n == 1 && lines.len() > 2 {
                            format!("{line}…")
                        } else {
                            line.clone()
                        };
                        if let Some((glyphs, _)) =
                            text::render(&line, &self.style(12.5, false), inner)
                        {
                            crate::render::blit_text(&mut canvas, &glyphs, x, ty, 0.85);
                        }
                        ty += self.px(16.0);
                    }
                    // The clear button at the card's top-left corner, on hover.
                    if lit {
                        let r = self.px(10.0);
                        let (cx, cy) = (m + self.px(2.0), y + self.px(2.0));
                        let close_lit = self.hovered == Some(Target::Close(i));
                        let mut paint = Paint::default();
                        let shade = match (crate::theme::dark(), close_lit) {
                            (true, true) => 110,
                            (true, false) => 80,
                            (false, true) => 170,
                            (false, false) => 200,
                        };
                        paint.set_color(Color::from_rgba8(shade, shade, shade, 255));
                        if let Some(dot) =
                            tiny_skia::PathBuilder::from_circle(cx + r / 2.0, cy + r / 2.0, r)
                        {
                            canvas.fill_shape(&dot, &paint);
                        }
                        let mut cross = tiny_skia::PathBuilder::new();
                        let (ox, oy, k) = (cx + r / 2.0, cy + r / 2.0, r * 0.4);
                        cross.move_to(ox - k, oy - k);
                        cross.line_to(ox + k, oy + k);
                        cross.move_to(ox + k, oy - k);
                        cross.line_to(ox - k, oy + k);
                        if let Some(cross) = cross.finish() {
                            paint.set_color(crate::theme::ink(255));
                            canvas.stroke_shape(
                                &cross,
                                &paint,
                                &Stroke {
                                    width: 1.6 * s,
                                    line_cap: tiny_skia::LineCap::Round,
                                    ..Stroke::default()
                                },
                            );
                        }
                        self.targets.insert(
                            0,
                            (
                                Target::Close(i),
                                [cx - r / 2.0, cy - r / 2.0, 2.0 * r, 2.0 * r],
                            ),
                        );
                    }
                    y += h + self.px(GAP);
                }
                if self.notes.len() > fits {
                    let more = format!(
                        "{} of {} · scroll for more",
                        self.skip + fits,
                        self.notes.len()
                    );
                    if let Some((glyphs, used)) =
                        text::render(&more, &self.style(11.0, false), width as u32)
                    {
                        crate::render::blit(
                            &mut canvas,
                            &glyphs,
                            m + (width - used as f32) / 2.0,
                            y - self.px(GAP) + self.px(1.0),
                            0.5,
                        );
                    }
                }
            }
            access => {
                let denied = access == Access::Denied;
                card(
                    &mut canvas,
                    m,
                    y,
                    width,
                    h,
                    self.hovered == Some(Target::Access),
                );
                let (title, body) = if denied {
                    (
                        "Allow Limani to read notifications",
                        "Click to open Privacy & security > Notifications, and turn on access for apps.",
                    )
                } else if access == Access::Unknown {
                    ("Reading notifications…", "")
                } else {
                    ("No Notifications", "New ones from your apps show here.")
                };
                if denied {
                    self.targets.push((Target::Access, [m, y, width, h]));
                }
                let x = m + self.px(CARD_PAD);
                let mut ty = y + self.px(CARD_PAD + 8.0);
                if let Some((glyphs, _)) = text::render(title, &self.style(13.0, true), inner) {
                    crate::render::blit_text(&mut canvas, &glyphs, x, ty, 1.0);
                }
                ty += self.px(20.0);
                for line in crate::dialog::wrap(body, &self.style(12.5, false), inner)
                    .iter()
                    .take(2)
                {
                    if let Some((glyphs, _)) = text::render(line, &self.style(12.5, false), inner) {
                        crate::render::blit_text(&mut canvas, &glyphs, x, ty, 0.7);
                    }
                    ty += self.px(16.0);
                }
                y += h + self.px(GAP);
            }
        }

        // The calendar: the month's name in red, the weekdays, and the days, today circled.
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
        let title = format!(
            "{} {year}",
            names.get(month as usize - 1).copied().unwrap_or("")
        );
        let x0 = m + self.px(CARD_PAD);
        let mut ty = y + self.px(CARD_PAD - 2.0);
        if let Some((glyphs, _)) = text::render(&title, &self.style(12.0, true), inner) {
            let mut red = Pixmap::new(glyphs.width(), glyphs.height())?;
            // Tinted red: the text's own shape, filled with the colour.
            let mut paint = Paint::default();
            paint.set_color(Color::from_rgba8(RED.0, RED.1, RED.2, 255));
            red.fill_rect(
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
            red.draw_pixmap(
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
            crate::render::blit(&mut canvas, &red, x0, ty, 1.0);
        }
        ty += self.px(24.0);
        let cell_w = (width - self.px(CARD_PAD * 2.0)) / 7.0;
        let cell_h = self.px(22.0);
        for (i, letter) in ["S", "M", "T", "W", "T", "F", "S"].iter().enumerate() {
            if let Some((glyphs, used)) = text::render(letter, &self.style(10.5, true), 40) {
                crate::render::blit_text(
                    &mut canvas,
                    &glyphs,
                    x0 + cell_w * i as f32 + (cell_w - used as f32) / 2.0,
                    ty,
                    0.5,
                );
            }
        }
        ty += self.px(20.0);
        let first = first_weekday(day, weekday);
        for d in 1..=days_in(year, month) {
            let slot = first + d - 1;
            let (col, row) = ((slot % 7) as f32, (slot / 7) as f32);
            let cx = x0 + cell_w * col + cell_w / 2.0;
            let cy = ty + cell_h * row + cell_h / 2.0;
            if d == day {
                let mut paint = Paint::default();
                paint.set_color(Color::from_rgba8(RED.0, RED.1, RED.2, 255));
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
        WM_READ => {
            if let Ok(read) = READ.lock() {
                let (access, notes) = read.clone();
                with(|s| {
                    s.access = access;
                    s.notes = notes;
                    s.draw();
                });
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == REFRESH_TIMER => {
            run(Job::Read, hwnd);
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
        WM_MOUSEWHEEL => {
            let notches = (wparam.0 >> 16) as i16 as i32 / 120;
            with(|s| {
                s.skip = (s.skip as i32 - notches).max(0) as usize;
                s.draw();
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
            let job = with(|s| match s.target_at(x, y) {
                Some(Target::Close(i)) => s.notes.get(i).map(|n| Job::Remove(n.id)),
                Some(Target::ClearAll) => Some(Job::ClearAll),
                Some(Target::Card(i)) => {
                    let note = s.notes.get(i)?;
                    s.after = Some(After::Open(note.aumid.clone()));
                    s.done = true;
                    Some(Job::Remove(note.id))
                }
                Some(Target::Access) => {
                    s.after = Some(After::Settings);
                    s.done = true;
                    None
                }
                Some(Target::Calendar) => {
                    s.after = Some(After::WindowsPanel);
                    s.done = true;
                    None
                }
                None => None,
            })
            .flatten();
            if let Some(job) = job {
                run(job, hwnd);
            }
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
    fn times_read_as_macos_puts_them() {
        assert_eq!(ago(1000, 1030, 0), "now");
        assert_eq!(ago(1000, 1000 + 5 * 60, 0), "5m ago");
        assert_eq!(ago(0, 3 * 3600, 0), "3h ago");
        assert_eq!(ago(0, 20 * 3600, 1), "Yesterday");
        assert_eq!(ago(0, 80 * 3600, 3), "3d ago");
    }

    #[test]
    fn the_calendar_knows_month_lengths_and_where_the_1st_falls() {
        assert_eq!(days_in(2024, 2), 29);
        assert_eq!(days_in(2026, 2), 28);
        assert_eq!(days_in(2026, 12), 31);
        // 5 December 2026 is a Saturday (6): the 1st was a Tuesday (2).
        assert_eq!(first_weekday(5, 6), 2);
    }

    #[test]
    #[ignore = "writes notifications.png from this PC's notifications"]
    fn preview_notifications() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let listener = UserNotificationListener::Current().unwrap();
        let allowed =
            listener.GetAccessStatus().ok() == Some(UserNotificationListenerAccessStatus::Allowed);
        let notes = if allowed {
            read(&listener).unwrap_or_default()
        } else {
            Vec::new()
        };
        println!("allowed {allowed}, {} notes", notes.len());
        let mut state = State {
            hwnd: HWND::default(),
            scale: 1.0,
            surface: None,
            position: POINT::default(),
            size: (0, 0),
            access: if allowed {
                Access::Allowed
            } else {
                Access::Denied
            },
            notes,
            skip: 0,
            hovered: Some(Target::Card(0)),
            targets: Vec::new(),
            anchor: POINT { x: 1920, y: 30 },
            monitor: RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
            done: false,
            after: None,
            cards: Vec::new(),
            glasses: Vec::new(),
            flat: false,
            behind: None,
        };
        let (height, fits) = state.fit();
        let m = state.px(MARGIN);
        let canvas = state
            .paint(
                (state.px(WIDTH) + 2.0 * m) as u32,
                (height + 2.0 * m) as u32,
                fits,
            )
            .unwrap();
        canvas.save_png("notifications.png").unwrap();
    }
}
