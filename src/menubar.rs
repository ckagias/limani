//! The bar along the top of the screen, as on macOS: a system menu and the name of the app in
//! front on the left; status icons and the clock on the right.

use tiny_skia::{Color, LineCap, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform};
use windows::Win32::Foundation::{HWND, POINT, RECT, SYSTEMTIME};
use windows::Win32::Globalization::{GetDateFormatEx, GetTimeFormatEx, TIME_NOSECONDS};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOWNOACTIVATE, ShowWindow};
use windows::core::{PCWSTR, w};

use crate::render::Canvas;
use crate::render::rounded_rect;
use crate::status::{Battery, Network, Status, Volume};
use crate::surface::Surface;
use crate::text;

/// Bar height at 100% display scaling.
const HEIGHT: f32 = 28.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Item {
    /// The system menu, under the mark at the far left.
    System,
    /// The name of the app in front.
    App,
    /// Network, volume and battery.
    Status,
    /// An app's tray icon, by its place among the icons shown.
    Tray(usize),
    Clock,
    /// What's playing, with a play or pause mark.
    NowPlaying,
    /// The orange and green dots for an app using the microphone or camera.
    Privacy,
    /// Two switches, opening Control Center.
    ControlCenter,
    /// The keyboard language, like "EN", opening the input menu.
    Language,
}

pub struct MenuBar {
    pub hwnd: HWND,
    scale: f32,
    monitor: RECT,
    canvas: Option<(Pixmap, Surface)>,
    /// The front app's name, in bold after the system menu.
    app_name: String,
    status: Option<Status>,
    /// The apps' tray icons, in the order shown.
    tray: Vec<Pixmap>,
    /// Each tray icon's tooltip, in the same order.
    tips: Vec<String>,
    clock: String,
    /// Each item's left and right edge, as last drawn.
    items: Vec<(Item, f32, f32)>,
    /// The item whose menu is open, drawn highlighted.
    open: Option<Item>,
    /// The item under the pointer, drawn lightly highlighted.
    hovered: Option<Item>,
    /// A full-screen app is in front.
    hidden: bool,
    /// Turned off in the settings.
    off: bool,
    /// Which parts show, and how the clock reads.
    parts: Parts,
    /// The keyboard language's two-letter code, like "EN".
    language: String,
    now_playing: Option<crate::media::NowPlaying>,
    privacy: crate::privacy::InUse,
    /// Show only on the desktop, or while the pointer is at the top of the screen.
    auto_hide: bool,
    on_desktop: bool,
    /// A maximized app is in front on the bar's screen and the bar should give it the room.
    over_maximized: bool,
    /// The pointer reached the top of the screen and hasn't left the bar since.
    pointer_near: bool,
    /// How far the bar has slid into view, 0 to 1.
    shown: f32,
    last_step: std::time::Instant,
    window_visible: bool,
    /// The glass under the bar.
    glass: crate::glass::Glass,
    /// That glass bent at its lower edge, over a wallpaper that holds still.
    pub lens: crate::lens::Lens,
}

impl MenuBar {
    pub fn new(hwnd: HWND, scale: f32) -> Self {
        Self {
            hwnd,
            scale,
            monitor: RECT::default(),
            canvas: None,
            app_name: String::new(),
            status: None,
            tray: Vec::new(),
            tips: Vec::new(),
            clock: clock_text(true, ClockFormat::default()),
            items: Vec::new(),
            open: None,
            hovered: None,
            hidden: false,
            off: false,
            parts: Parts::default(),
            language: String::new(),
            now_playing: None,
            privacy: crate::privacy::InUse::default(),
            auto_hide: false,
            on_desktop: true,
            over_maximized: false,
            pointer_near: false,
            shown: 1.0,
            last_step: std::time::Instant::now(),
            window_visible: true,
            glass: crate::glass::Glass::new(crate::glass::MENU_BAR),
            lens: crate::lens::Lens::new(crate::lens::MENU_BAR),
        }
    }

    /// Where the bar is on the screen when fully shown.
    fn place_on_screen(&self) -> RECT {
        RECT {
            bottom: self.monitor.top + self.height(),
            ..self.monitor
        }
    }

    /// Notices windows over the bar and reads the wallpaper behind it when it's time, while
    /// there's bent glass to show. `message` is posted to `notify` once it's read.
    pub fn watch_lens(&mut self, notify: HWND, message: u32) {
        if !self.window_visible {
            return;
        }
        if !self.glass.shows() || !crate::lens::on() {
            return;
        }
        let place = self.place_on_screen();
        if self.lens.watch(notify, message, place, place, false) {
            self.draw();
        }
    }

    /// Looks again at what's under the bar, when the last look may be out of date: none is
    /// taken while there's no glass.
    pub fn look_under_bar(&mut self) {
        let place = self.place_on_screen();
        self.lens.look(place, false);
    }

    pub fn lens_received(&mut self) {
        if self.lens.receive() {
            self.draw();
        }
    }

    /// Bar height in pixels: what it takes from the top of the screen.
    pub fn height(&self) -> i32 {
        (HEIGHT * self.scale).round() as i32
    }

    /// Lays the bar along the top of `monitor`.
    pub fn place(&mut self, monitor: &RECT) {
        if *monitor != self.monitor {
            self.monitor = *monitor;
            self.draw();
        }
    }

    /// Hides the bar while a full-screen app is in front.
    pub fn set_hidden(&mut self, hidden: bool) {
        self.hidden = hidden;
        self.update_window();
        if !hidden {
            self.draw();
        }
    }

    /// Turns the bar off altogether, or back on.
    pub fn set_off(&mut self, off: bool) {
        if off != self.off {
            self.off = off;
            self.update_window();
            self.draw();
        }
    }

    /// Which parts of the bar show, and how the clock reads.
    pub fn set_parts(&mut self, parts: Parts) {
        if parts != self.parts {
            self.parts = parts;
            self.clock = clock_text(parts.date, parts.clock);
            self.draw();
        }
    }

    /// Milliseconds until the clock next changes: the next second if it shows seconds,
    /// otherwise the next minute.
    pub fn ms_to_next_tick(&self) -> u32 {
        let now: SYSTEMTIME = unsafe { GetLocalTime() };
        if self.parts.clock.seconds {
            1000 - (now.wMilliseconds as u32).min(999)
        } else {
            let into_minute = now.wSecond as u32 * 1000 + now.wMilliseconds as u32;
            60_000 - into_minute.min(59_999)
        }
    }

    /// Whether the bar keeps out of the way of apps, as macOS's "Automatically hide and show
    /// the menu bar: On desktop only".
    pub fn set_auto_hide(&mut self, auto_hide: bool) {
        self.auto_hide = auto_hide;
    }

    /// The desktop is in front, rather than an app.
    pub fn set_on_desktop(&mut self, on_desktop: bool) {
        self.on_desktop = on_desktop;
    }

    /// A maximized app is in front and the bar slides away for it, whatever the auto-hide
    /// setting.
    pub fn set_over_maximized(&mut self, over_maximized: bool) {
        self.over_maximized = over_maximized;
    }

    /// Whether the bar stays out of the way unless the pointer brings it down.
    fn keeps_away(&self) -> bool {
        (self.auto_hide && !self.on_desktop) || self.over_maximized
    }

    fn wants_shown(&self) -> bool {
        !self.keeps_away() || self.pointer_near || self.open.is_some()
    }

    /// Whether the bar needs `step` called: it's watching for the pointer or sliding.
    pub fn needs_steps(&self) -> bool {
        !self.off && (self.keeps_away() || self.sliding())
    }

    /// Hidden and at rest, only waiting for the pointer to reach the top of the screen: an
    /// edge strip can watch for that, so no steps are needed until it does.
    pub fn waiting(&self) -> bool {
        self.needs_steps()
            && self.shown == 0.0
            && !self.pointer_near
            && self.open.is_none()
            && !self.sliding()
    }

    /// Whether the bar can show at all: it isn't off, nor hidden for a full-screen app.
    pub fn can_show(&self) -> bool {
        !self.off && !self.hidden
    }

    pub fn monitor(&self) -> RECT {
        self.monitor
    }

    pub fn sliding(&self) -> bool {
        self.shown != if self.wants_shown() { 1.0 } else { 0.0 }
    }

    /// Follows the pointer at `cursor` and slides the bar in or out. Returns whether it needs
    /// more steps.
    pub fn step(&mut self, cursor: POINT) -> bool {
        let m = self.monitor;
        let over_screen = cursor.x >= m.left && cursor.x < m.right;
        if !over_screen || cursor.y >= m.top + self.height() {
            self.pointer_near = false;
        } else if cursor.y <= m.top {
            self.pointer_near = true;
        }
        let now = std::time::Instant::now();
        let target = if self.wants_shown() { 1.0 } else { 0.0 };
        // A slide starting from rest moves one frame's worth, not the time since the last
        // slide, which would make it jump.
        let at_rest = self.shown == 0.0 || self.shown == 1.0;
        let dt = if at_rest {
            1.0 / 60.0
        } else {
            now.duration_since(self.last_step).as_secs_f32().min(0.05)
        };
        self.last_step = now;
        if self.shown != target {
            // A full slide takes about 0.15 s.
            let change = dt / 0.15;
            self.shown = if target > self.shown {
                (self.shown + change).min(1.0)
            } else {
                (self.shown - change).max(0.0)
            };
            self.update_window();
            self.draw();
        }
        self.needs_steps()
    }

    /// Shows the bar's window when there's something of it to see.
    fn update_window(&mut self) {
        let visible = !self.hidden && !self.off && self.shown > 0.0;
        if !visible {
            self.glass.hide();
        }
        if visible != self.window_visible {
            self.window_visible = visible;
            unsafe {
                let _ = ShowWindow(self.hwnd, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
            }
        }
    }

    pub fn set_app_name(&mut self, name: &str) {
        if name != self.app_name {
            self.app_name = name.to_owned();
            self.draw();
        }
    }

    /// The keyboard language's two-letter code, like "EN".
    pub fn set_language(&mut self, code: &str) {
        if code != self.language {
            self.language = code.to_owned();
            self.draw();
        }
    }

    pub fn control_center(&self) -> bool {
        self.parts.control_center
    }

    pub fn set_now_playing(&mut self, now: Option<crate::media::NowPlaying>) {
        if now != self.now_playing {
            self.now_playing = now;
            self.draw();
        }
    }

    pub fn now_playing(&self) -> Option<&crate::media::NowPlaying> {
        self.now_playing.as_ref()
    }

    pub fn set_privacy(&mut self, in_use: crate::privacy::InUse) {
        if in_use != self.privacy {
            self.privacy = in_use;
            self.draw();
        }
    }

    pub fn privacy(&self) -> &crate::privacy::InUse {
        &self.privacy
    }

    pub fn set_status(&mut self, status: Status) {
        if self.status != Some(status) {
            self.status = Some(status);
            self.draw();
        }
    }

    /// Size of a tray icon in pixels.
    pub fn tray_icon_size(&self) -> u32 {
        (16.0 * self.scale).round() as u32
    }

    pub fn set_tray(&mut self, icons: Vec<(Pixmap, String)>) {
        (self.tray, self.tips) = icons.into_iter().unzip();
        self.draw();
    }

    /// Where an app should open things for tray icon `index`: centred under it, at the
    /// bottom of the bar.
    pub fn tray_anchor(&self, index: usize) -> POINT {
        let (left, right) = self.span(Item::Tray(index));
        self.below((left + right) / 2.0)
    }

    /// Reads the clock again; redraws only when the text changed.
    pub fn tick_clock(&mut self) {
        let clock = clock_text(self.parts.date, self.parts.clock);
        if clock != self.clock {
            self.clock = clock;
            self.draw();
        }
    }

    pub fn set_open(&mut self, item: Option<Item>) {
        self.open = item;
        self.draw();
    }

    /// Highlights `item` as the one under the pointer. Returns whether that changed.
    pub fn set_hovered(&mut self, item: Option<Item>) -> bool {
        if item == self.hovered {
            return false;
        }
        self.hovered = item;
        self.draw();
        true
    }

    pub fn hovered(&self) -> Option<Item> {
        self.hovered
    }

    /// The tooltip of tray icon `index`, if it has one.
    pub fn tray_tip(&self, index: usize) -> Option<&str> {
        self.tips
            .get(index)
            .map(String::as_str)
            .filter(|tip| !tip.trim().is_empty())
    }

    pub fn hit(&self, x: i32) -> Option<Item> {
        let x = x as f32;
        self.items
            .iter()
            .find(|(_, left, right)| x >= *left && x < *right)
            .map(|(item, _, _)| *item)
    }

    /// The bottom-left corner of `item` on screen, where its menu opens.
    pub fn menu_point(&self, item: Item) -> POINT {
        self.below(self.span(item).0)
    }

    /// The bottom-right corner of `item` on screen, where Control Center hangs from.
    pub fn menu_point_right(&self, item: Item) -> POINT {
        self.below(self.span(item).1)
    }

    /// `item`'s left and right edge in the bar, as last drawn; (0, 0) if it isn't showing.
    fn span(&self, item: Item) -> (f32, f32) {
        self.items
            .iter()
            .find(|(i, _, _)| *i == item)
            .map_or((0.0, 0.0), |&(_, left, right)| (left, right))
    }

    /// The screen point at bar position `x`, along the bar's bottom edge.
    fn below(&self, x: f32) -> POINT {
        POINT {
            x: self.monitor.left + x.round() as i32,
            y: self.monitor.top + self.height(),
        }
    }

    pub fn draw(&mut self) {
        let width = (self.monitor.right - self.monitor.left).max(0) as u32;
        let height = self.height() as u32;
        if width == 0 || height == 0 || self.hidden || self.off || self.shown == 0.0 {
            return;
        }
        let resized = self
            .canvas
            .as_ref()
            .is_none_or(|(pixmap, _)| pixmap.width() != width || pixmap.height() != height);
        if resized {
            let (Some(pixmap), Some(surface)) =
                (Pixmap::new(width, height), Surface::new(width, height))
            else {
                return;
            };
            self.canvas = Some((pixmap, surface));
        }
        let Some((mut pixmap, surface)) = self.canvas.take() else {
            return;
        };
        // Sliding in or out: what's over the bar is looked at right away.
        if self.glass.shows() && crate::lens::on() && self.shown < 1.0 {
            let place = self.place_on_screen();
            self.lens.look(place, false);
        }
        let glass = self.glass.shows() && !self.lens.solid();
        self.paint(&mut pixmap);
        // Sliding in from above: fast at first, gentle at the end.
        let eased = 1.0 - (1.0 - self.shown).powi(3);
        let position = POINT {
            x: self.monitor.left,
            y: self.monitor.top - ((1.0 - eased) * height as f32).round() as i32,
        };
        if glass && crate::lens::on() {
            // Past the screen on three sides, so only the lower edge bends.
            let past = crate::lens::MARGIN as f32;
            let bar = crate::glass::Bar {
                left: -past,
                top: -past,
                width: width as f32 + 2.0 * past,
                height: height as f32 + past,
                radius: 0.0,
            };
            self.lens.paint(&mut pixmap, position, &bar, self.scale);
        }
        let area = RECT {
            left: position.x,
            top: position.y,
            right: position.x + width as i32,
            bottom: position.y + height as i32,
        };
        let under = crate::glass::Bar {
            left: 0.0,
            top: 0.0,
            width: width as f32,
            height: height as f32,
            radius: 0.0,
        };
        // Coming back from solid: the glass is there before the bar turns see-through.
        if glass && !self.glass.placed() {
            self.glass.sync(self.hwnd, Some(area), under);
        }
        surface.present(self.hwnd, &pixmap, position);
        self.glass.sync(self.hwnd, glass.then_some(area), under);
        self.canvas = Some((pixmap, surface));
    }

    fn paint(&mut self, canvas: &mut Pixmap) {
        let s = self.scale;
        let (width, height) = (canvas.width() as f32, canvas.height() as f32);
        canvas.fill(Color::TRANSPARENT);
        let mut paint = Paint::default();
        // Over glass the bar is only kept clickable; the glass under it is its background.
        if self.glass.shows() && !self.lens.solid() {
            paint.set_color(Color::from_rgba8(0, 0, 0, 1));
        } else {
            paint.set_color(crate::theme::rgba([22, 22, 26, 200], [246, 246, 248, 205]));
        }
        if let Some(bar) = Rect::from_xywh(0.0, 0.0, width, height) {
            canvas.fill_rect(bar, &paint, Transform::identity(), None);
        }

        self.items.clear();
        let pad = 10.0 * s;
        let edge = 8.0 * s;

        // Left: the system mark, then the app name.
        let mark = 14.0 * s;
        let mut x = edge;
        self.add_item(canvas, Item::System, x, x + mark + 2.0 * pad);
        draw_mark(canvas, x + pad, (height - mark) / 2.0, mark);
        x += mark + 2.0 * pad;
        if let Some((text, used)) = self.text(&self.app_name.clone(), true) {
            self.add_item(canvas, Item::App, x, x + used + 2.0 * pad);
            draw_text(canvas, &text, x + pad, height);
        }

        // Right: the clock, then the status icons to its left.
        let mut right = width - edge;
        if let Some((text, used)) = self.text(&self.clock.clone(), false) {
            let left = right - used - 2.0 * pad;
            self.add_item(canvas, Item::Clock, left, right);
            draw_text(canvas, &text, left + pad, height);
            right = left;
        }
        // Control Center, just left of the clock as on macOS.
        if self.parts.control_center {
            let icon = 16.0 * s;
            let left = right - icon - 2.0 * pad;
            self.add_item(canvas, Item::ControlCenter, left, right);
            draw_switches(canvas, left + pad + icon / 2.0, height / 2.0, s);
            right = left;
        }
        // An orange dot while an app uses the microphone, a green one for the camera.
        let (mic, camera) = (
            !self.privacy.microphone.is_empty(),
            !self.privacy.camera.is_empty(),
        );
        if self.parts.privacy && (mic || camera) {
            let r = 3.5 * s;
            let dots: Vec<(u8, u8, u8)> = [(camera, (48, 209, 88)), (mic, (255, 159, 10))]
                .into_iter()
                .filter(|(on, _)| *on)
                .map(|(_, colour)| colour)
                .collect();
            let width = dots.len() as f32 * (2.0 * r) + (dots.len() as f32 - 1.0) * 4.0 * s;
            let left = right - width - 2.0 * pad;
            self.add_item(canvas, Item::Privacy, left, right);
            let mut x = left + pad + r;
            for (red, green, blue) in dots {
                if let Some(dot) = PathBuilder::from_circle(x, height / 2.0, r) {
                    let mut paint = ink(255);
                    paint.set_color(Color::from_rgba8(red, green, blue, 255));
                    canvas.fill_shape(&dot, &paint);
                }
                x += 2.0 * r + 4.0 * s;
            }
            right = left;
        }
        // The keyboard language, as plain text on the same line as the clock.
        if self.parts.language
            && let Some((text, used)) = self.text(&self.language.clone(), false)
        {
            let left = right - used - 2.0 * pad;
            self.add_item(canvas, Item::Language, left, right);
            draw_text(canvas, &text, left + pad, height);
            right = left;
        }
        if let Some(status) = self.status.filter(|_| self.parts.status) {
            let gap = 12.0 * s;
            let icon = 18.0 * s;
            let battery_text = status
                .battery
                .and_then(|b| self.text(&format!("{}%", b.percent), false));
            let battery_width = battery_text
                .as_ref()
                .map_or(0.0, |(_, used)| used + 6.0 * s + 24.0 * s + gap);
            let volume_width = if status.volume.is_some() {
                icon + gap
            } else {
                0.0
            };
            // The battery's width ends with its gap, and the volume's starts with one.
            let total = battery_width + icon + volume_width + 2.0 * pad;
            let left = right - total;
            self.add_item(canvas, Item::Status, left, right);
            let mid = height / 2.0;
            let mut x = left + pad;
            if let (Some(battery), Some((text, used))) = (status.battery, battery_text) {
                draw_text(canvas, &text, x, height);
                x += used + 6.0 * s;
                draw_battery(canvas, x, mid, s, battery);
                x += 24.0 * s + gap;
            }
            draw_network(canvas, x + icon / 2.0, mid, s, status.network);
            x += icon + gap;
            if let Some(volume) = status.volume {
                draw_volume(canvas, x + icon / 2.0, mid, s, volume);
            }
            right = left;
        }

        // What's playing: a play or pause mark, then the title, cut short if it's long.
        if let Some(now) = self.now_playing.clone().filter(|_| self.parts.now_playing) {
            let title = shorten(&now.title, 32);
            if let Some((text, used)) = self.text(&title, false) {
                let mark = 9.0 * s;
                let left = right - used - mark - 6.0 * s - 2.0 * pad;
                if left > width / 2.0 {
                    self.add_item(canvas, Item::NowPlaying, left, right);
                    draw_play_mark(canvas, left + pad, height / 2.0, mark, now.playing);
                    draw_text(canvas, &text, left + pad + mark + 6.0 * s, height);
                    right = left;
                }
            }
        }

        // The apps' tray icons, right to left so the first added sits nearest the status.
        let size = self.tray_icon_size() as f32;
        let slot = size + 10.0 * s;
        let tray = std::mem::take(&mut self.tray);
        let shown = if self.parts.tray { tray.len() } else { 0 };
        for (i, picture) in tray.iter().take(shown).enumerate() {
            let left = right - slot;
            if left < width / 2.0 {
                break;
            }
            self.add_item(canvas, Item::Tray(i), left, right);
            crate::render::blit(
                canvas,
                &picture,
                left + (slot - size) / 2.0,
                (height - size) / 2.0,
                1.0,
            );
            right = left;
        }
        self.tray = tray;
    }

    /// Records `item`'s place and highlights it if its menu is open.
    fn add_item(&mut self, canvas: &mut Pixmap, item: Item, left: f32, right: f32) {
        self.items.push((item, left, right));
        let alpha = if self.open == Some(item) {
            50
        } else if self.hovered == Some(item) {
            28
        } else {
            return;
        };
        let inset = 3.0 * self.scale;
        let height = canvas.height() as f32;
        if let Some(shape) = rounded_rect(
            left,
            inset,
            right - left,
            height - 2.0 * inset,
            5.0 * self.scale,
        ) {
            let mut paint = Paint::default();
            paint.set_color(crate::theme::ink(crate::theme::pick(alpha, alpha * 3 / 4)));
            canvas.fill_shape(&shape, &paint);
        }
    }

    fn text(&self, text: &str, bold: bool) -> Option<(Pixmap, f32)> {
        if text.is_empty() {
            return None;
        }
        let style = text::Style {
            size: 13.0 * self.scale,
            bold,
        };
        let (pixmap, used) = text::render(text, &style, (400.0 * self.scale) as u32)?;
        Some((pixmap, used as f32))
    }
}

/// `text` cut to `most` characters, with an ellipsis if it was longer.
fn shorten(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_owned();
    }
    let cut: String = text.chars().take(most - 1).collect();
    format!("{}…", cut.trim_end())
}

/// Two bars while something plays (click to pause), a triangle while it's paused.
fn draw_play_mark(canvas: &mut Pixmap, x: f32, mid: f32, size: f32, playing: bool) {
    let paint = ink(230);
    let top = mid - size / 2.0;
    let mut path = PathBuilder::new();
    if playing {
        let bar = size * 0.32;
        for left in [x + size * 0.08, x + size * 0.6] {
            if let Some(rect) = Rect::from_xywh(left, top, bar, size) {
                path.push_rect(rect);
            }
        }
    } else {
        path.move_to(x + size * 0.1, top);
        path.line_to(x + size, mid);
        path.line_to(x + size * 0.1, top + size);
        path.close();
    }
    if let Some(path) = path.finish() {
        canvas.fill_shape(&path, &paint);
    }
}

/// Draws a line of text centred on the bar. The line keeps room below for the tails of
/// letters like g and y, so an odd pixel left over goes above rather than below: that puts
/// the letters themselves in line with the icons' middle.
fn draw_text(canvas: &mut Pixmap, text: &Pixmap, x: f32, bar_height: f32) {
    let y = ((bar_height - text.height() as f32) / 2.0).floor();
    crate::render::blit_text(canvas, text, x.round(), y, 1.0);
}

/// A paint in the colour of text at `alpha`: white in dark, a near-black in light.
fn ink(alpha: u8) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color(crate::theme::ink(alpha));
    paint
}

/// Limani's mark: four rounded squares, like windows on a screen.
fn draw_mark(canvas: &mut Pixmap, x: f32, y: f32, size: f32) {
    let gap = size * 0.14;
    let cell = (size - gap) / 2.0;
    let paint = ink(235);
    for (col, row) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
        if let Some(square) = rounded_rect(
            x + col * (cell + gap),
            y + row * (cell + gap),
            cell,
            cell,
            cell * 0.3,
        ) {
            canvas.fill_shape(&square, &paint);
        }
    }
}

/// An arc around `(cx, cy)` from angle `from` to `to`, in degrees counter-clockwise from the
/// right, with y pointing down on screen.
fn arc(cx: f32, cy: f32, radius: f32, from: f32, to: f32) -> Option<tiny_skia::Path> {
    let mut path = PathBuilder::new();
    crate::render::arc(&mut path, cx, cy, radius, from, to, 16);
    path.finish()
}

fn stroke(width: f32) -> Stroke {
    Stroke {
        width,
        line_cap: LineCap::Round,
        ..Stroke::default()
    }
}

/// Wi-Fi as a dot and three arcs, lit by signal strength; a small screen for a cable; all
/// dimmed when offline.
fn draw_network(canvas: &mut Pixmap, cx: f32, mid: f32, s: f32, network: Network) {
    let lit = ink(235);
    let dim = ink(70);
    if network == Network::Wired {
        if let Some(screen) = rounded_rect(cx - 7.0 * s, mid - 6.0 * s, 14.0 * s, 9.5 * s, 1.5 * s)
        {
            canvas.stroke_shape(&screen, &lit, &stroke(1.5 * s));
        }
        let mut stand = PathBuilder::new();
        stand.move_to(cx - 3.5 * s, mid + 6.0 * s);
        stand.line_to(cx + 3.5 * s, mid + 6.0 * s);
        if let Some(stand) = stand.finish() {
            canvas.stroke_shape(&stand, &lit, &stroke(1.5 * s));
        }
        return;
    }
    let bars = match network {
        Network::WiFi(q) if q >= 67 => 3,
        Network::WiFi(q) if q >= 34 => 2,
        Network::WiFi(_) => 1,
        _ => 0,
    };
    let base = mid + 6.0 * s;
    let dot_paint = if bars > 0 { &lit } else { &dim };
    if let Some(dot) = PathBuilder::from_circle(cx, base - 1.0 * s, 1.6 * s) {
        canvas.fill_shape(&dot, dot_paint);
    }
    for (i, radius) in [5.0, 8.5, 12.0].into_iter().enumerate() {
        let paint = if i < bars { &lit } else { &dim };
        if let Some(path) = arc(cx, base - 1.0 * s, radius * s, 45.0, 135.0) {
            canvas.stroke_shape(&path, paint, &stroke(1.8 * s));
        }
    }
}

/// Two small switches, one on and one off, for Control Center.
fn draw_switches(canvas: &mut Pixmap, cx: f32, mid: f32, s: f32) {
    let (w, h) = (15.0 * s, 6.5 * s);
    for (dy, knob_right) in [(-4.0 * s, true), (4.0 * s, false)] {
        let top = mid + dy - h / 2.0;
        if let Some(pill) = rounded_rect(cx - w / 2.0, top, w, h, h / 2.0) {
            canvas.stroke_shape(&pill, &ink(235), &stroke(1.3 * s));
        }
        let r = h / 2.0 - 1.3 * s;
        let x = if knob_right {
            cx + w / 2.0 - h / 2.0
        } else {
            cx - w / 2.0 + h / 2.0
        };
        if let Some(knob) = PathBuilder::from_circle(x, mid + dy, r) {
            canvas.fill_shape(&knob, &ink(235));
        }
    }
}

/// A speaker with up to two sound waves, or a cross when muted.
fn draw_volume(canvas: &mut Pixmap, cx: f32, mid: f32, s: f32, volume: Volume) {
    let lit = ink(235);
    let left = cx - 7.0 * s;
    let mut body = PathBuilder::new();
    body.move_to(left, mid - 2.5 * s);
    body.line_to(left + 3.5 * s, mid - 2.5 * s);
    body.line_to(left + 7.5 * s, mid - 6.0 * s);
    body.line_to(left + 7.5 * s, mid + 6.0 * s);
    body.line_to(left + 3.5 * s, mid + 2.5 * s);
    body.line_to(left, mid + 2.5 * s);
    body.close();
    if let Some(body) = body.finish() {
        canvas.fill_shape(&body, &lit);
    }
    let wave_x = left + 7.5 * s;
    if volume.muted || volume.level <= 0.001 {
        let (x, r) = (wave_x + 5.0 * s, 2.5 * s);
        let mut cross = PathBuilder::new();
        cross.move_to(x - r, mid - r);
        cross.line_to(x + r, mid + r);
        cross.move_to(x + r, mid - r);
        cross.line_to(x - r, mid + r);
        if let Some(cross) = cross.finish() {
            canvas.stroke_shape(&cross, &lit, &stroke(1.5 * s));
        }
        return;
    }
    let waves = if volume.level > 0.5 { 2 } else { 1 };
    for radius in [3.5, 7.0].into_iter().take(waves) {
        if let Some(path) = arc(wave_x, mid, radius * s, -50.0, 50.0) {
            canvas.stroke_shape(&path, &lit, &stroke(1.5 * s));
        }
    }
}

/// A battery outline filled to the charge: green while charging, red when nearly empty.
fn draw_battery(canvas: &mut Pixmap, x: f32, mid: f32, s: f32, battery: Battery) {
    let (width, height) = (21.0 * s, 11.0 * s);
    let top = mid - height / 2.0;
    if let Some(body) = rounded_rect(x, top, width, height, 3.0 * s) {
        canvas.stroke_shape(&body, &ink(150), &stroke(1.2 * s));
    }
    if let Some(nub) = rounded_rect(
        x + width + 1.0 * s,
        mid - 2.0 * s,
        1.8 * s,
        4.0 * s,
        0.8 * s,
    ) {
        canvas.fill_shape(&nub, &ink(150));
    }
    let inset = 2.0 * s;
    let level = (battery.percent as f32 / 100.0).clamp(0.05, 1.0);
    let mut paint = ink(235);
    if battery.charging {
        paint.set_color(Color::from_rgba8(90, 210, 110, 255));
    } else if battery.percent <= 20 {
        paint.set_color(Color::from_rgba8(255, 85, 75, 255));
    }
    if let Some(fill) = rounded_rect(
        x + inset,
        top + inset,
        (width - 2.0 * inset) * level,
        height - 2.0 * inset,
        1.5 * s,
    ) {
        canvas.fill_shape(&fill, &paint);
    }
}

/// Which parts of the bar show, and how the clock reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Parts {
    /// The battery, network and volume icons.
    pub status: bool,
    /// The apps' tray icons.
    pub tray: bool,
    /// The date by the clock.
    pub date: bool,
    pub clock: ClockFormat,
    pub now_playing: bool,
    /// The dots for a microphone or camera in use.
    pub privacy: bool,
    /// The Control Center item; with it, the status icons open Control Center too.
    pub control_center: bool,
    /// The keyboard language.
    pub language: bool,
}

impl Default for Parts {
    fn default() -> Self {
        Self {
            status: true,
            tray: true,
            date: true,
            clock: ClockFormat::default(),
            now_playing: true,
            privacy: true,
            control_center: true,
            language: true,
        }
    }
}

/// How the clock reads, as macOS's Clock options.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClockFormat {
    /// The day of the week before the date.
    pub weekday: bool,
    pub seconds: bool,
    /// A 24-hour clock, whatever Windows' own format says.
    pub hour24: bool,
}

impl Default for ClockFormat {
    fn default() -> Self {
        Self {
            weekday: true,
            seconds: false,
            hour24: false,
        }
    }
}

/// The date and time in the user's own format, like "Wed 2 Dec  18:49".
fn clock_text(with_date: bool, clock: ClockFormat) -> String {
    let now = unsafe { GetLocalTime() };
    let date_format = if clock.weekday {
        w!("ddd d MMM")
    } else {
        w!("d MMM")
    };
    let date = format_with(|buffer| unsafe {
        GetDateFormatEx(
            PCWSTR::null(),
            Default::default(),
            Some(&now),
            date_format,
            buffer,
            PCWSTR::null(),
        )
    });
    // Windows' own time format, unless a 24-hour clock is asked for.
    let time_format = match (clock.hour24, clock.seconds) {
        (true, true) => w!("HH:mm:ss"),
        (true, false) => w!("HH:mm"),
        (false, _) => PCWSTR::null(),
    };
    let flags = if clock.seconds {
        Default::default()
    } else {
        TIME_NOSECONDS
    };
    let time = format_with(|buffer| unsafe {
        GetTimeFormatEx(PCWSTR::null(), flags, Some(&now), time_format, buffer)
    });
    if with_date {
        format!("{date}   {time}")
    } else {
        time
    }
}

fn format_with(format: impl FnOnce(Option<&mut [u16]>) -> i32) -> String {
    let mut buffer = [0u16; 64];
    let written = format(Some(&mut buffer));
    let len = (written.max(1) - 1) as usize;
    String::from_utf16_lossy(&buffer[..len.min(buffer.len())])
}

#[cfg(test)]
mod hiding_tests {
    use super::*;
    use tiny_skia::PixmapPaint;

    /// Draws the bar's right end four times, with nothing, the status icons, the language and
    /// Control Center hovered, one under the other, to check each item's background.
    #[test]
    #[ignore = "writes menubar-items.png"]
    fn preview_items() {
        let (width, height) = (420u32, 28u32);
        let mut sheet = Pixmap::new(width, height * 4).unwrap();
        for (row, hovered) in [
            None,
            Some(Item::Status),
            Some(Item::Language),
            Some(Item::ControlCenter),
        ]
        .into_iter()
        .enumerate()
        {
            let mut bar = MenuBar::new(HWND::default(), 1.0);
            bar.status = Some(Status {
                network: crate::status::Network::Wired,
                volume: Some(crate::status::Volume {
                    level: 0.6,
                    muted: false,
                }),
                battery: None,
            });
            bar.language = "EN".to_owned();
            bar.clock = "Fri 4 Dec 23:45".to_owned();
            bar.hovered = hovered;
            let mut canvas = Pixmap::new(width, height).unwrap();
            bar.paint(&mut canvas);
            sheet.draw_pixmap(
                0,
                (row as u32 * height) as i32,
                canvas.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
        sheet.save_png("menubar-items.png").unwrap();
    }

    /// Steps the bar with the pointer at `(x, y)` until it stops sliding.
    fn settle(bar: &mut MenuBar, x: i32, y: i32) {
        for _ in 0..40 {
            bar.step(POINT { x, y });
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[test]
    fn shows_on_the_desktop_and_over_apps_only_when_the_pointer_is_at_the_top() {
        let mut bar = MenuBar::new(HWND::default(), 1.0);
        bar.monitor = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        bar.set_auto_hide(true);
        bar.set_on_desktop(true);
        settle(&mut bar, 500, 500);
        assert_eq!(bar.shown, 1.0, "the desktop shows the bar");

        bar.set_on_desktop(false);
        settle(&mut bar, 500, 500);
        assert_eq!(bar.shown, 0.0, "an app hides it");
        assert!(bar.needs_steps(), "it keeps watching for the pointer");

        settle(&mut bar, 500, 10);
        assert_eq!(bar.shown, 0.0, "near the top isn't enough");
        settle(&mut bar, 500, 0);
        assert_eq!(bar.shown, 1.0, "the top edge brings it down");
        settle(&mut bar, 900, 20);
        assert_eq!(bar.shown, 1.0, "it stays while the pointer is on it");
        settle(&mut bar, 900, 200);
        assert_eq!(bar.shown, 0.0, "and goes once the pointer leaves");

        bar.open = Some(Item::System);
        settle(&mut bar, 900, 200);
        assert_eq!(bar.shown, 1.0, "an open menu keeps it");
        bar.open = None;

        bar.set_auto_hide(false);
        settle(&mut bar, 900, 200);
        assert_eq!(bar.shown, 1.0, "with hiding off it always shows");
        assert!(!bar.needs_steps());

        bar.set_over_maximized(true);
        settle(&mut bar, 900, 200);
        assert_eq!(bar.shown, 0.0, "a maximized app hides it even so");
        settle(&mut bar, 900, 0);
        assert_eq!(bar.shown, 1.0, "and the top edge still brings it down");
    }
}
