//! The bar along the top of the screen, as on macOS: a system menu and the name of the app in
//! front on the left; status icons and the clock on the right.

use tiny_skia::{
    Color, ColorU8, IntRect, LineCap, Paint, PathBuilder, Pixmap, PixmapPaint, Rect, Stroke,
    Transform,
};
use windows::Win32::Foundation::{HWND, POINT, RECT, SYSTEMTIME};
use windows::Win32::Globalization::{
    GetDateFormatEx, GetTimeFormatEx, TIME_NOSECONDS, TIME_NOTIMEMARKER,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOWNOACTIVATE, ShowWindow};
use windows::core::{PCWSTR, w};

use crate::devices::Kind;
use crate::render::Canvas;
use crate::render::rounded_rect;
use crate::settings::Extra;
use crate::stats::{Usage, speed_text};
use crate::status::{Battery, Network, Status, Volume};
use crate::surface::Surface;
use crate::text;

/// Bar height at 100% display scaling.
const HEIGHT: f32 = 28.0;
/// The room between what one item at the bar's right draws and what the next does, as even
/// as on macOS. Every item there takes its place through `slot`, which keeps it so.
const SPACING: f32 = 16.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Item {
    /// The system menu, under the mark at the far left.
    System,
    /// The name of the app in front.
    App,
    Battery,
    /// The Wi-Fi icon, opening the Wi-Fi menu.
    Wifi,
    /// The cable's icon, or the only network icon.
    Network,
    /// The speaker, opening the Sound menu.
    Sound,
    /// An app's tray icon, by its place among the icons shown.
    Tray(usize),
    /// The arrow the tray icons are tucked behind.
    TrayArrow,
    Clock,
    /// What's playing, with a play or pause mark.
    NowPlaying,
    /// The orange and green dots for an app using the microphone or camera.
    Privacy,
    /// Two switches, opening Control Center.
    ControlCenter,
    /// How busy the processor, memory and network are.
    Stats,
    /// The charge of a Bluetooth device, opening the Bluetooth menu.
    Charge(Kind),
    /// The magnifying glass, opening Spotlight.
    Spotlight,
    /// The keyboard language, like "EN", opening the input menu.
    Language,
    /// One of the items shown always or only while active, such as Bluetooth.
    Extra(Extra),
}

/// How one of the extra items looks just now.
#[derive(Clone, Debug, PartialEq)]
pub struct ExtraLook {
    pub extra: Extra,
    /// Off items, such as Bluetooth switched off, are drawn faint.
    pub on: bool,
    /// Written beside the sign: the time left on the timer.
    pub text: Option<String>,
}

/// The menu bars: the primary screen's first, then one for every other screen when that's
/// asked for. They show the same things, but each slides, hides and takes clicks on its own.
pub struct MenuBars {
    bars: Vec<MenuBar>,
    /// How many are on a screen. The rest wait, put away, for one to be plugged in again.
    used: usize,
    /// The one the pointer was last on: hits and menus are about it.
    current: usize,
}

impl MenuBars {
    pub fn new(main: MenuBar) -> Self {
        Self {
            bars: vec![main],
            used: 1,
            current: 0,
        }
    }

    /// The primary screen's bar, whose window runs the bars' timers and gets their messages.
    pub fn main(&self) -> &MenuBar {
        &self.bars[0]
    }

    pub fn current(&self) -> &MenuBar {
        &self.bars[self.current]
    }

    pub fn current_mut(&mut self) -> &mut MenuBar {
        &mut self.bars[self.current]
    }

    /// The bar with window `hwnd`.
    pub fn at(&mut self, hwnd: HWND) -> Option<&mut MenuBar> {
        self.all_mut().find(|bar| bar.hwnd == hwnd)
    }

    /// Makes the bar with window `hwnd` the current one.
    pub fn point_at(&mut self, hwnd: HWND) {
        let found = self.all().position(|bar| bar.hwnd == hwnd);
        if let Some(i) = found {
            self.current = i;
        }
    }

    /// The bars on a screen.
    pub fn all(&self) -> impl Iterator<Item = &MenuBar> {
        self.bars[..self.used].iter()
    }

    pub fn all_mut(&mut self) -> impl Iterator<Item = &mut MenuBar> {
        self.bars[..self.used].iter_mut()
    }

    /// Every bar made so far, on a screen or not.
    pub fn made(&self) -> usize {
        self.bars.len()
    }

    /// Gives every bar the same mark, those on no screen too.
    pub fn set_mark(&mut self, mark: Option<Mark>) {
        for bar in &mut self.bars {
            bar.set_mark(mark.clone());
        }
    }

    pub fn add(&mut self, mut bar: MenuBar) {
        bar.mirror(&self.bars[0]);
        self.bars.push(bar);
    }

    /// Lays the bars on `screens`, the primary one first, each with its display scale.
    pub fn lay(&mut self, screens: &[(RECT, f32)]) {
        self.used = screens.len().clamp(1, self.bars.len());
        if self.current >= self.used {
            self.current = 0;
        }
        let off = self.bars[0].off;
        for (i, bar) in self.bars.iter_mut().enumerate() {
            match screens.get(i) {
                Some((monitor, scale)) => {
                    bar.set_scale(*scale);
                    bar.place(monitor);
                    bar.set_off(off);
                }
                None => bar.put_away(),
            }
        }
    }
}

pub struct MenuBar {
    pub hwnd: HWND,
    scale: f32,
    monitor: RECT,
    canvas: Option<(Pixmap, Surface)>,
    /// The front app's name, in bold after the system menu.
    app_name: String,
    status: Option<Status>,
    /// The extra items showing now, right to left.
    extras: Vec<ExtraLook>,
    /// The apps' tray icons, in the order shown.
    tray: Vec<Pixmap>,
    /// Each tray icon's tooltip, in the same order.
    tips: Vec<String>,
    /// Tucked tray icons are out, until the arrow is clicked again.
    tray_open: bool,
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
    /// How high the music visualizer's four bars are, each from 0 to `EQ_STEPS`.
    bars: [u8; 4],
    /// The processor, memory and network, while they're shown.
    usage: Option<Usage>,
    /// The charges of Bluetooth devices by kind, right to left.
    charges: Vec<(Kind, u8)>,
    privacy: crate::privacy::InUse,
    /// The user's own picture in place of the mark.
    mark: Option<Mark>,
    /// Show only while the pointer is at the top of the screen.
    auto_hide: bool,
    /// A maximized app is in front on the bar's screen and the bar should give it the room.
    over_maximized: bool,
    /// The pointer reached the top of the screen and hasn't left the bar since.
    pointer_near: bool,
    /// How far the bar has slid into view, 0 to 1.
    shown: f32,
    last_step: std::time::Instant,
    window_visible: bool,
    /// The clear bar's text is white rather than black, once the wallpaper has said.
    white_text: Option<bool>,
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
            extras: Vec::new(),
            tray: Vec::new(),
            tips: Vec::new(),
            tray_open: false,
            clock: clock_text(true, ClockFormat::default()),
            items: Vec::new(),
            open: None,
            hovered: None,
            hidden: false,
            off: false,
            parts: Parts::default(),
            language: String::new(),
            now_playing: None,
            bars: [0; 4],
            usage: None,
            charges: Vec::new(),
            privacy: crate::privacy::InUse::default(),
            mark: None,
            auto_hide: false,
            over_maximized: false,
            pointer_near: false,
            shown: 1.0,
            last_step: std::time::Instant::now(),
            // Its window is made out of sight, until `appear`.
            window_visible: false,
            white_text: None,
            glass: crate::glass::Glass::new(crate::glass::MENU_BAR),
            lens: crate::lens::Lens::new(crate::lens::MENU_BAR),
        }
    }

    /// A bar for another screen: out of sight until it's laid on one.
    pub fn extra(hwnd: HWND, scale: f32) -> Self {
        Self {
            off: true,
            ..Self::new(hwnd, scale)
        }
    }

    /// Takes on what `from` shows, leaving how it sits on its own screen alone.
    fn mirror(&mut self, from: &MenuBar) {
        self.app_name = from.app_name.clone();
        self.status = from.status;
        self.extras = from.extras.clone();
        self.tray = from.tray.clone();
        self.tips = from.tips.clone();
        self.tray_open = from.tray_open;
        self.clock = from.clock.clone();
        self.parts = from.parts;
        self.language = from.language.clone();
        self.now_playing = from.now_playing.clone();
        self.bars = from.bars;
        self.usage = from.usage;
        self.charges = from.charges.clone();
        self.privacy = from.privacy.clone();
        self.mark = from.mark.clone();
        self.auto_hide = from.auto_hide;
    }

    /// Lets go of what a bar on no screen needs none of.
    fn put_away(&mut self) {
        self.off = true;
        self.update_window();
        self.canvas = None;
        self.monitor = RECT::default();
        self.pointer_near = false;
        self.open = None;
        self.hovered = None;
        self.glass.put_away();
        self.lens.stop();
    }

    fn set_scale(&mut self, scale: f32) {
        if scale != self.scale {
            self.scale = scale;
            self.draw();
        }
    }

    /// Where the bar is on the screen when fully shown.
    fn place_on_screen(&self) -> RECT {
        RECT {
            bottom: self.monitor.top + self.height(),
            ..self.monitor
        }
    }

    /// Notices windows over the bar while there's bent glass to show, and says whether it's
    /// time to read the wallpaper behind it.
    pub fn watch_lens(&mut self) -> Option<crate::lens::Tick> {
        if !self.window_visible || !self.glass.shows() || !crate::lens::on() {
            return None;
        }
        let place = self.place_on_screen();
        let (redraw, tick) = self.lens.watch(place, place, false);
        if redraw {
            self.draw();
        }
        Some(tick)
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

    /// Puts the bar on the screen as Limani starts, unless it has reason to stay away.
    pub fn appear(&mut self) {
        self.update_window();
        self.draw();
    }

    /// Hides the bar while a full-screen app is in front.
    pub fn set_hidden(&mut self, hidden: bool) {
        if hidden == self.hidden {
            return;
        }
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
            // Switching the arrow on starts with the icons behind it.
            self.tray_open &= parts.tray_arrow == self.parts.tray_arrow;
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

    /// Whether the bar stays away until the pointer reaches the top of the screen, as
    /// macOS's "Automatically hide and show the menu bar: Always".
    pub fn set_auto_hide(&mut self, auto_hide: bool) {
        self.auto_hide = auto_hide;
    }

    /// A maximized app is in front and the bar slides away for it, whatever the auto-hide
    /// setting.
    pub fn set_over_maximized(&mut self, over_maximized: bool) {
        self.over_maximized = over_maximized;
    }

    /// Whether the bar stays out of the way unless the pointer brings it down.
    fn keeps_away(&self) -> bool {
        self.auto_hide || self.over_maximized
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
        // Screens may stand one above another.
        let over_screen =
            cursor.x >= m.left && cursor.x < m.right && cursor.y >= m.top && cursor.y < m.bottom;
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

    /// Draws `mark` at the far left in place of Limani's own, or that one again for None.
    pub fn set_mark(&mut self, mark: Option<Mark>) {
        if mark != self.mark {
            self.mark = mark;
            self.draw();
        }
    }

    pub fn control_center(&self) -> bool {
        self.parts.control_center
    }

    /// Something is playing, and the Now Playing item shows it.
    pub fn playing(&self) -> bool {
        self.parts.now_playing && self.music_playing()
    }

    /// Something is playing, whether or not the bar has an item for it.
    pub fn music_playing(&self) -> bool {
        self.now_playing.as_ref().is_some_and(|now| now.playing)
    }

    /// The play or pause mark after the title, or with the visualizer the four bars while it plays.
    fn paint_mark(
        &self,
        canvas: &mut Pixmap,
        x: f32,
        mid: f32,
        room: f32,
        mark: f32,
        playing: bool,
    ) {
        if self.parts.visualizer && playing {
            draw_equalizer(canvas, x, mid, room / EQ_WIDTH, &self.bars);
        } else {
            draw_play_mark(canvas, x + (room - mark) / 2.0, mid, mark, playing);
        }
    }

    /// The bar is on the screen at the moment, not hidden away.
    pub fn showing(&self) -> bool {
        self.can_show() && !self.waiting()
    }

    /// The visualizer's bars have moved: draws them if they are showing.
    pub fn set_bars(&mut self, bars: [u8; 4]) {
        if bars != self.bars {
            self.bars = bars;
            if self.parts.visualizer && self.playing() {
                self.draw();
            }
        }
    }

    pub fn set_now_playing(&mut self, now: Option<crate::media::NowPlaying>) {
        if now != self.now_playing {
            self.now_playing = now;
            self.draw();
        }
    }

    pub fn set_usage(&mut self, usage: Option<Usage>) {
        let reads = |usage: Option<Usage>| usage.map(|u| readout(&u));
        let changed = reads(usage) != reads(self.usage);
        self.usage = usage;
        if changed {
            self.draw();
        }
    }

    pub fn usage(&self) -> Option<Usage> {
        self.usage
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

    pub fn set_extras(&mut self, extras: Vec<ExtraLook>) {
        if self.extras != extras {
            self.extras = extras;
            self.draw();
        }
    }

    pub fn set_charges(&mut self, charges: Vec<(Kind, u8)>) {
        if self.charges != charges {
            self.charges = charges;
            self.draw();
        }
    }

    pub fn set_status(&mut self, status: Status) {
        if self.status != Some(status) {
            self.status = Some(status);
            self.draw();
        }
    }

    /// Whether the network icon stands for a cable. Beside Wi-Fi's own icon it always does.
    pub fn shows_cable(&self) -> bool {
        self.status
            .is_some_and(|s| self.wifi_icon(&s) || s.network == Network::Wired)
    }

    /// Whether Wi-Fi has an icon of its own, as on macOS.
    fn wifi_icon(&self, status: &Status) -> bool {
        self.parts.wifi && status.wifi.is_some()
    }

    /// The speaker's volume changed.
    pub fn set_volume(&mut self, volume: Option<Volume>) {
        if let Some(status) = self.status {
            self.set_status(Status { volume, ..status });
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

    /// Brings the tucked tray icons out, or puts them back.
    pub fn toggle_tray(&mut self) {
        self.tray_open = !self.tray_open;
        self.draw();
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

    /// Where the Buddy can walk in the bar: from the app's menus at the left to the first thing
    /// to their right, with its feet near the bar's bottom edge. None unless the bar is fully
    /// shown with nothing open and the stretch is wide enough.
    pub fn walkway(&self) -> Option<crate::buddy::Stand> {
        if self.off
            || self.hidden
            || self.shown < 1.0
            || !self.window_visible
            || self.open.is_some()
            || self.items.is_empty()
        {
            return None;
        }
        let width = (self.monitor.right - self.monitor.left) as f32;
        let (from, to) = free_stretch(&self.items, width - 8.0 * self.scale);
        // Items at the right have room of their own around what they draw, so a hair more
        // is enough to keep the Buddy off them.
        let margin = 2.0 * self.scale;
        if to - from < 120.0 * self.scale {
            return None;
        }
        let height = self.height();
        Some(crate::buddy::Stand {
            left: self.monitor.left + (from + margin).round() as i32,
            right: self.monitor.left + (to - margin).round() as i32,
            top: self.monitor.top + height - (2.0 * self.scale).round() as i32,
            room: height - (4.0 * self.scale).round() as i32,
        })
    }

    /// The bottom-left corner of `item` on screen, where its menu opens.
    pub fn menu_point(&self, item: Item) -> POINT {
        self.below(self.span(item).0)
    }

    /// The bottom-right corner of `item` on screen.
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
        // Clear, there's no glass under the bar: the wallpaper itself shows.
        let clear = self.clear();
        if clear {
            self.white_text = white_text(self.white_text, self.lens.light());
            let white = self.white_text.unwrap_or_else(crate::theme::dark);
            crate::theme::in_look(white, || self.paint(&mut pixmap));
        } else {
            self.paint(&mut pixmap);
        }
        let glass = self.glass.shows() && !self.lens.solid() && !clear;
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

    /// Whether the bar is see-through: over the wallpaper, with glass on and the background
    /// off.
    fn clear(&self) -> bool {
        !self.parts.background && self.glass.shows() && !self.lens.solid()
    }

    fn paint(&mut self, canvas: &mut Pixmap) {
        let (width, height) = (canvas.width() as f32, canvas.height() as f32);
        canvas.fill(Color::TRANSPARENT);
        let mut paint = Paint::default();
        if self.clear() {
            shade(canvas);
        } else {
            // Over glass the bar is only kept clickable; the glass under it is its background.
            if self.glass.shows() && !self.lens.solid() {
                paint.set_color(Color::from_rgba8(0, 0, 0, 1));
            } else {
                paint.set_color(crate::theme::rgba([22, 22, 26, 200], [246, 246, 248, 205]));
            }
            if let Some(bar) = Rect::from_xywh(0.0, 0.0, width, height) {
                canvas.fill_rect(bar, &paint, Transform::identity(), None);
            }
        }

        self.items.clear();
        let s = self.scale;
        let pad = 10.0 * s;
        let edge = 8.0 * s;

        // Left: the system mark, then the app name.
        let mark = 14.0 * s;
        let mut x = edge;
        self.add_item(canvas, Item::System, x, x + mark + 2.0 * pad);
        // The mark has a little of the room beside it, over the same middle.
        let middle = x + pad + mark / 2.0;
        match &self.mark {
            Some(own) => own.draw(canvas, middle, height / 2.0, PICTURE * s),
            None => crate::glyphs::anchor(
                canvas,
                middle,
                height / 2.0,
                PICTURE * s,
                crate::theme::ink(235),
            ),
        }
        x += mark + 2.0 * pad;
        if let Some((text, used)) = self.text(&self.app_name.clone(), true) {
            self.add_item(canvas, Item::App, x, x + used + 2.0 * pad);
            draw_text(canvas, &text, x + pad, height);
        }

        // Right: the clock, then the status icons to its left.
        let mut right = width - edge;
        let mid = height / 2.0;
        let spacing = SPACING * s;
        if let Some((text, used)) = self.text(&self.clock.clone(), false) {
            let x = self.slot(canvas, Item::Clock, &mut right, used);
            draw_text(canvas, &text, x, height);
        }
        // An orange dot while an app uses the microphone, a green one for the camera.
        let (mic, camera) = (
            !self.privacy.microphone.is_empty(),
            !self.privacy.camera.is_empty(),
        );
        if mic || camera {
            let r = 3.5 * s;
            let dots: Vec<(u8, u8, u8)> = [(camera, (48, 209, 88)), (mic, (255, 159, 10))]
                .into_iter()
                .filter(|(on, _)| *on)
                .map(|(_, colour)| colour)
                .collect();
            let wide = dots.len() as f32 * (2.0 * r) + (dots.len() as f32 - 1.0) * 4.0 * s;
            let mut x = self.slot(canvas, Item::Privacy, &mut right, wide) + r;
            for (red, green, blue) in dots {
                if let Some(dot) = PathBuilder::from_circle(x, mid, r) {
                    let mut paint = ink(255);
                    paint.set_color(Color::from_rgba8(red, green, blue, 255));
                    canvas.fill_shape(&dot, &paint);
                }
                x += 2.0 * r + 4.0 * s;
            }
        }
        // Control Center, left of the clock and its dots as on macOS.
        if self.parts.control_center {
            let wide = crate::glyphs::SWITCHES * s;
            let x = self.slot(canvas, Item::ControlCenter, &mut right, wide);
            let ink = crate::theme::ink(235);
            crate::glyphs::switches(canvas, x + wide / 2.0, mid, s, ink);
        }
        if self.parts.spotlight {
            let wide = crate::glyphs::MAGNIFIER * s;
            let x = self.slot(canvas, Item::Spotlight, &mut right, wide);
            let ink = crate::theme::ink(235);
            crate::glyphs::magnifier(canvas, x + wide / 2.0, mid, s, ink);
        }
        if let Some(status) = self.status.filter(|_| self.parts.status) {
            if let Some(volume) = status.volume.filter(|_| self.parts.volume) {
                // Headphones take the speaker's place while sound plays on them.
                let headphones = status.headphones;
                let wide = s * if headphones {
                    crate::glyphs::HEADPHONES
                } else {
                    crate::glyphs::SPEAKER
                };
                let x = self.slot(canvas, Item::Sound, &mut right, wide);
                if headphones {
                    let ink = crate::theme::ink(235);
                    let cx = x + wide / 2.0;
                    crate::glyphs::headphones(canvas, cx, mid, s, ink, silent(volume));
                } else {
                    draw_volume(canvas, x, mid, s, volume);
                }
            }
            // Wi-Fi has its own icon, and the cable's shows beside it while one's plugged in.
            let wifi = self.wifi_icon(&status);
            let mut networks = Vec::new();
            if self.parts.network && (!wifi || status.wired) {
                let shown = if wifi { Network::Wired } else { status.network };
                networks.push((Item::Network, shown));
            }
            if self.parts.network && wifi {
                let shown = match status.wifi {
                    Some(Some(quality)) => Network::WiFi(quality),
                    _ => Network::Offline,
                };
                networks.push((Item::Wifi, shown));
            }
            for (item, shown) in networks {
                let wide = s * match shown {
                    Network::Wired => crate::glyphs::WIRED,
                    _ => crate::glyphs::WIFI,
                };
                let x = self.slot(canvas, item, &mut right, wide);
                draw_network(canvas, x + wide / 2.0, mid, s, shown);
            }
            if let Some(battery) = status.battery.filter(|_| self.parts.battery) {
                self.paint_battery(canvas, &mut right, battery);
            }
        }

        // The charges stand beside the Bluetooth item, or where it would be.
        let bluetooth = self.extras.iter().any(|e| e.extra == Extra::Bluetooth);
        if !bluetooth {
            self.paint_charges(canvas, &mut right);
        }
        for look in self.extras.clone() {
            self.paint_extra(canvas, &mut right, &look);
            if look.extra == Extra::Bluetooth {
                self.paint_charges(canvas, &mut right);
            }
        }

        // The keyboard language, as macOS's input menu: a letter cut out of a box.
        if self.parts.language
            && !self.language.is_empty()
            && let Some((letter, used)) = self.text(input_letter(&self.language.clone()), true)
        {
            let wide = crate::glyphs::input_box_width(used, s);
            let x = self.slot(canvas, Item::Language, &mut right, wide);
            let ink = crate::theme::ink(235);
            crate::glyphs::input_box(canvas, x, s, ink, &letter, used);
        }
        if let Some(usage) = self.usage.filter(|_| self.parts.stats) {
            self.paint_stats(canvas, &mut right, usage);
        }

        // What's playing, in a capsule: its picture, the title, cut short if it's long, and a
        // play or pause mark. An app that gives no picture has the mark before the title.
        // It leaves the tray icons their room, with a shorter title or none of it: with the
        // taskbar hidden they're nowhere else.
        let kept = self.tray_room();
        if let Some(now) = self.now_playing.clone().filter(|_| self.parts.now_playing) {
            for letters in [32, 20, 12] {
                let title = shorten(&now.title, letters);
                let Some((text, used)) = self.text(&title, false) else {
                    break;
                };
                let (mark, side) = (9.0 * s, 18.0 * s);
                // With the visualizer the room after the title is the bars' even when paused,
                // so the capsule keeps its width as the music stops and starts.
                let room = if self.parts.visualizer {
                    EQ_WIDTH * s
                } else {
                    mark
                };
                let wide = match now.art {
                    Some(_) => 2.0 * s + side + 7.0 * s + used + 9.0 * s + room + 10.0 * s,
                    None => 10.0 * s + room + 6.0 * s + used + 11.0 * s,
                };
                if right - wide - spacing - kept <= width / 2.0 {
                    continue;
                }
                let left = self.capsule(canvas, Item::NowPlaying, &mut right, wide);
                match &now.art {
                    Some(art) => {
                        let (x, y) = (left + 2.0 * s, mid - side / 2.0);
                        crate::render::rounded_picture(canvas, art, x, y, side, side / 2.0);
                        let x = x + side + 7.0 * s;
                        draw_text(canvas, &text, x, height);
                        let at = x + used + 9.0 * s;
                        self.paint_mark(canvas, at, mid, room, mark, now.playing);
                    }
                    None => {
                        let x = left + 10.0 * s;
                        self.paint_mark(canvas, x, mid, room, mark, now.playing);
                        draw_text(canvas, &text, x + room + 6.0 * s, height);
                    }
                }
                break;
            }
        }

        // The apps' tray icons, right to left so the first added sits nearest the status.
        let size = self.tray_icon_size() as f32;
        let tray = std::mem::take(&mut self.tray);
        let mut shown = if self.parts.tray { tray.len() } else { 0 };
        // The arrow stands right of the icons, so it stays put as they come and go.
        if self.parts.tray_arrow && shown > 0 {
            let wide = crate::glyphs::CHEVRON * s;
            let x = self.slot(canvas, Item::TrayArrow, &mut right, wide);
            let ink = crate::theme::ink(235);
            crate::glyphs::chevron(canvas, x + wide / 2.0, mid, s, ink, !self.tray_open);
            if !self.tray_open {
                shown = 0;
            }
        }
        for (i, picture) in tray.iter().take(shown).enumerate() {
            if right - size - spacing < width / 2.0 {
                break;
            }
            let x = self.slot(canvas, Item::Tray(i), &mut right, size);
            crate::render::blit(canvas, picture, x, (height - size) / 2.0, 1.0);
        }
        self.tray = tray;
    }

    /// The room the tray icons and their arrow take as they stand.
    fn tray_room(&self) -> f32 {
        if !self.parts.tray || self.tray.is_empty() {
            return 0.0;
        }
        let spacing = SPACING * self.scale;
        let arrow = self.parts.tray_arrow;
        let icons = if arrow && !self.tray_open {
            0
        } else {
            self.tray.len()
        };
        let arrow = if arrow {
            crate::glyphs::CHEVRON * self.scale + spacing
        } else {
            0.0
        };
        arrow + icons as f32 * (self.tray_icon_size() as f32 + spacing)
    }

    /// The charge: the battery, with the percentage inside it if that's asked for.
    fn paint_battery(&mut self, canvas: &mut Pixmap, right: &mut f32, battery: Battery) {
        let s = self.scale;
        let height = canvas.height() as f32;
        if self.parts.battery_percent {
            let number = self.text_at(&battery.percent.to_string(), 10.0, true);
            let Some((number, used)) = number else {
                return;
            };
            let wide = crate::glyphs::BATTERY * s;
            let x = self.slot(canvas, Item::Battery, right, wide);
            let level = battery.percent as f32 / 100.0;
            let colours = (charge_colour(battery), crate::theme::ink(110));
            crate::glyphs::battery(canvas, x, s, level, colours, (&number, used));
        } else {
            let x = self.slot(canvas, Item::Battery, right, 24.0 * s);
            draw_battery(canvas, x, height / 2.0, s, battery);
        }
    }

    /// The processor, memory and network, each as two small lines: its name over its share,
    /// and the speed up over the speed down. The columns keep the width of their widest
    /// reading, so nothing beside them moves as the numbers change.
    fn paint_stats(&mut self, canvas: &mut Pixmap, right: &mut f32, usage: Usage) {
        let s = self.scale;
        let mid = canvas.height() as f32 / 2.0;
        let [cpu, memory, up, down] = readout(&usage);
        let widest = |text: &str| self.text_at(text, STATS_SIZE, true).map_or(0.0, |t| t.1);
        let share = widest("100%");
        let speed = widest("↓ 888 MB/s");
        let gap = 9.0 * s;
        let wide = 2.0 * share + speed + 2.0 * gap;
        // The same limit as for what's playing: the right never runs into the left's half.
        if *right - wide - SPACING * s < canvas.width() as f32 / 2.0 {
            return;
        }
        let x = self.slot(canvas, Item::Stats, right, wide);
        let columns = [
            (x, share, "CPU", cpu),
            (x + share + gap, share, "MEM", memory),
        ];
        for (x, column, name, value) in columns {
            for (text, size, bold, line) in [
                (name, 8.0, false, -5.0),
                (value.as_str(), STATS_SIZE, true, 5.0),
            ] {
                if let Some((picture, used)) = self.text_at(text, size, bold) {
                    let x = x + (column - used) / 2.0;
                    draw_text(canvas, &picture, x, 2.0 * (mid + line * s));
                }
            }
        }
        for (text, line) in [(up, -5.5), (down, 5.5)] {
            if let Some((picture, used)) = self.text_at(&text, STATS_SIZE, false) {
                let x = x + wide - used;
                draw_text(canvas, &picture, x, 2.0 * (mid + line * s));
            }
        }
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

    /// Takes room left of `right` for an item at the bar's right that draws `width` pixels
    /// wide, with half the spacing on either side, and moves `right` past it. Returns where to
    /// draw it from.
    fn slot(&mut self, canvas: &mut Pixmap, item: Item, right: &mut f32, width: f32) -> f32 {
        let half = SPACING * self.scale / 2.0;
        let left = *right - width - 2.0 * half;
        self.add_item(canvas, item, left, *right);
        *right = left;
        left + half
    }

    /// As `slot`, for an item with a capsule of its own always behind it, which lights up
    /// in the highlight's place. Returns the capsule's left edge.
    fn capsule(&mut self, canvas: &mut Pixmap, item: Item, right: &mut f32, width: f32) -> f32 {
        let s = self.scale;
        let half = SPACING * s / 2.0;
        let edge = *right - half;
        let left = edge - width;
        self.items.push((item, left, edge));
        *right = left - half;
        let (dark, light) = if self.open == Some(item) {
            (70, 52)
        } else if self.hovered == Some(item) {
            (52, 38)
        } else {
            (34, 24)
        };
        let (top, tall) = (3.0 * s, canvas.height() as f32 - 6.0 * s);
        if let Some(shape) = rounded_rect(left, top, width, tall, tall / 2.0) {
            canvas.fill_shape(&shape, &ink(crate::theme::pick(dark, light)));
        }
        left
    }

    fn paint_extra(&mut self, canvas: &mut Pixmap, right: &mut f32, look: &ExtraLook) {
        let s = self.scale;
        let mid = canvas.height() as f32 / 2.0;
        let sign = s * match look.extra {
            Extra::Focus => 12.4,
            Extra::Bluetooth => 8.0,
            Extra::Display => crate::glyphs::DISPLAY,
            Extra::Mirroring => 15.6,
            Extra::Timer => crate::glyphs::TIMER,
        };
        let text = look.text.as_deref().and_then(|t| self.text(t, false));
        let wide = sign + text.as_ref().map_or(0.0, |(_, used)| 5.0 * s + used);
        let x = self.slot(canvas, Item::Extra(look.extra), right, wide);
        let ink = crate::theme::ink(if look.on { 235 } else { 90 });
        let cx = x + sign / 2.0;
        match look.extra {
            Extra::Focus => crate::control::draw_moon(canvas, cx, mid, 0.95 * s, ink),
            Extra::Bluetooth => crate::control::draw_bluetooth(canvas, cx, mid, 0.9 * s, ink),
            Extra::Display => crate::glyphs::display(canvas, cx, mid, s, ink),
            Extra::Mirroring => crate::control::draw_mirroring(canvas, cx, mid, 0.92 * s, ink),
            Extra::Timer => crate::glyphs::timer(canvas, cx, mid, s, ink),
        }
        if let Some((picture, _)) = text {
            draw_text(canvas, &picture, x + sign + 5.0 * s, canvas.height() as f32);
        }
    }

    /// The sign of each kind of Bluetooth device, with its charge beside it.
    fn paint_charges(&mut self, canvas: &mut Pixmap, right: &mut f32) {
        let s = self.scale;
        let mid = canvas.height() as f32 / 2.0;
        for (kind, percent) in self.charges.clone() {
            let Some((number, used)) = self.text(&format!("{percent}%"), false) else {
                continue;
            };
            let sign = s * crate::glyphs::device_width(kind);
            let x = self.slot(canvas, Item::Charge(kind), right, sign + 5.0 * s + used);
            let (cx, ink) = (x + sign / 2.0, crate::theme::ink(235));
            crate::glyphs::device(canvas, kind, cx, mid, s, ink);
            draw_text(canvas, &number, x + sign + 5.0 * s, canvas.height() as f32);
        }
    }

    fn text(&self, text: &str, bold: bool) -> Option<(Pixmap, f32)> {
        self.text_at(text, 13.0, bold)
    }

    /// `text` at `size`, as measured on a screen at 100%.
    fn text_at(&self, text: &str, size: f32, bold: bool) -> Option<(Pixmap, f32)> {
        if text.is_empty() {
            return None;
        }
        let style = text::Style {
            size: size * self.scale,
            bold,
        };
        let (pixmap, used) = text::render(text, &style, (400.0 * self.scale) as u32)?;
        Some((pixmap, used as f32))
    }
}

/// The room between the left-hand items (the mark and the app's name) and whichever other
/// item comes first after them, or `end` with none there.
fn free_stretch(items: &[(Item, f32, f32)], end: f32) -> (f32, f32) {
    let (mut from, mut to) = (0.0_f32, end);
    for &(item, left, right) in items {
        if matches!(item, Item::System | Item::App) {
            from = from.max(right);
        } else {
            to = to.min(left);
        }
    }
    (from, to)
}

/// The text size of the processor, memory and network readout.
const STATS_SIZE: f32 = 10.0;

/// The readout's four texts: processor, memory, upload and download.
fn readout(usage: &Usage) -> [String; 4] {
    [
        format!("{}%", usage.cpu),
        format!("{}%", usage.memory()),
        format!("↑ {}", speed_text(usage.up)),
        format!("↓ {}", speed_text(usage.down)),
    ]
}

/// `text` cut to `most` characters, with an ellipsis if it was longer.
fn shorten(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_owned();
    }
    let cut: String = text.chars().take(most - 1).collect();
    format!("{}…", cut.trim_end())
}

/// How many steps high the visualizer's bars go, and how wide the four are together, in
/// points.
pub const EQ_STEPS: u8 = 12;
pub const EQ_WIDTH: f32 = 14.0;

/// The visualizer's four bars, standing on the line through `mid`, in `ink`.
pub fn draw_equalizer(canvas: &mut Pixmap, x: f32, mid: f32, s: f32, bars: &[u8; 4]) {
    let (width, gap) = (2.0 * s, 2.0 * s);
    for (i, &step) in bars.iter().enumerate() {
        let high = (2.4 + 9.6 * f32::from(step.min(EQ_STEPS)) / f32::from(EQ_STEPS)) * s;
        let left = x + i as f32 * (width + gap);
        crate::render::fill_rounded(
            canvas,
            left,
            mid - high / 2.0,
            width,
            high,
            width / 2.0,
            crate::theme::ink(225),
        );
    }
}

/// Two bars while something plays (click to pause), a triangle while it's paused.
pub fn draw_play_mark(canvas: &mut Pixmap, x: f32, mid: f32, size: f32, playing: bool) {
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

/// A soft shade down the clear bar, away from the text's colour, gone by its lower edge. It
/// never quite reaches nothing, as a clear pixel would let clicks through.
fn shade(canvas: &mut Pixmap) {
    let (width, height) = (canvas.width() as usize, canvas.height());
    let towards = if crate::theme::dark() { 0.0 } else { 1.0 };
    let rows = canvas.pixels_mut().chunks_exact_mut(width);
    for (row, pixels) in rows.enumerate() {
        let strength = 0.34 * (1.0 - (row as f32 + 0.5) / height as f32);
        let alpha = (strength * 255.0).round().max(1.0);
        let colour = (alpha * towards) as u8;
        if let Some(shade) =
            tiny_skia::PremultipliedColorU8::from_rgba(colour, colour, colour, alpha as u8)
        {
            pixels.fill(shade);
        }
    }
}

/// Whether the clear bar's text is white, after a look at a wallpaper `light` bright, 0 to
/// 255, or none. It was `before`, and one close to the line doesn't change it.
fn white_text(before: Option<bool>, light: Option<f32>) -> Option<bool> {
    let Some(light) = light else {
        return before;
    };
    let most = match before {
        Some(true) => 160.0,
        Some(false) => 140.0,
        None => 150.0,
    };
    Some(light < most)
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

/// The height and width the mark, or a picture in its place, is fitted into, before scaling.
const PICTURE: f32 = 16.0;

/// The size a picture is loaded at, well above what any screen draws it at.
const MARK_SOURCE: u32 = 128;

/// The user's picture for the far left of the bar.
#[derive(Clone, PartialEq)]
pub struct Mark {
    /// Cut down to what it shows.
    picture: Pixmap,
    /// A black or white shape on nothing, which takes the colour of the bar's text, as
    /// macOS's template pictures do.
    template: bool,
}

impl Mark {
    /// The picture the user chose, if any.
    pub fn load() -> Option<Self> {
        let picture = crate::custom_icons::load(crate::custom_icons::MENU_BAR_MARK, MARK_SOURCE)?;
        Self::new(&picture)
    }

    /// None for a picture with nothing to see in it.
    fn new(picture: &Pixmap) -> Option<Self> {
        let (width, height) = (picture.width(), picture.height());
        let (mut left, mut top, mut right, mut bottom) = (width, height, 0, 0);
        let (mut dark, mut light, mut coloured) = (false, false, false);
        for (i, pixel) in picture.pixels().iter().enumerate() {
            let (x, y) = (i as u32 % width, i as u32 / width);
            if pixel.alpha() <= 8 {
                continue;
            }
            (left, top) = (left.min(x), top.min(y));
            (right, bottom) = (right.max(x + 1), bottom.max(y + 1));
            // Faint edge pixels say too little about the colour.
            if pixel.alpha() >= 128 {
                let c = pixel.demultiply();
                let (low, high) = (
                    c.red().min(c.green()).min(c.blue()),
                    c.red().max(c.green()).max(c.blue()),
                );
                if high <= 64 {
                    dark = true;
                } else if low >= 192 && high - low <= 24 {
                    light = true;
                } else {
                    coloured = true;
                }
            }
        }
        let shown = IntRect::from_ltrb(left as i32, top as i32, right as i32, bottom as i32)?;
        let picture = picture.clone_rect(shown)?;
        // Room around it on every side, or holes within. Room on two sides only is what
        // squares a wide or tall picture, and doesn't make it a shape.
        let around = (left > 0 || right < width) && (top > 0 || bottom < height);
        let holes = around || picture.pixels().iter().any(|p| p.alpha() <= 8);
        Some(Self {
            picture,
            template: holes && !coloured && (dark != light),
        })
    }

    /// Draws it as large as fits a square of `size` pixels around (`cx`, `cy`).
    fn draw(&self, canvas: &mut Pixmap, cx: f32, cy: f32, size: f32) {
        let (w, h) = (self.picture.width() as f32, self.picture.height() as f32);
        let k = size / w.max(h);
        let (w, h) = ((w * k).round().max(1.0), (h * k).round().max(1.0));
        let Some(mut small) = crate::render::shrink(&self.picture, w as u32, h as u32) else {
            return;
        };
        if self.template {
            let (r, g, b) = crate::theme::ink_rgb();
            for pixel in small.pixels_mut() {
                let alpha = (pixel.alpha() as u32 * 235 / 255) as u8;
                *pixel = ColorU8::from_rgba(r, g, b, alpha).premultiply();
            }
        }
        canvas.draw_pixmap(
            (cx - w / 2.0).round() as i32,
            (cy - h / 2.0).round() as i32,
            small.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
    }
}

fn stroke(width: f32) -> Stroke {
    Stroke {
        width,
        line_cap: LineCap::Round,
        ..Stroke::default()
    }
}

/// What stands for a keyboard language in its box: macOS's own letter for English and Greek,
/// and the language's code for the rest.
fn input_letter(code: &str) -> &str {
    match code {
        "EN" => "A",
        "EL" => "\u{3bb}",
        other => other,
    }
}

/// How many of the Wi-Fi mark's three bars a signal from 0 to 100 lights.
pub fn wifi_bars(quality: u32) -> usize {
    match quality {
        67.. => 3,
        34.. => 2,
        _ => 1,
    }
}

/// Wi-Fi lit by signal strength, or the mark for a cable; all dimmed when offline.
fn draw_network(canvas: &mut Pixmap, cx: f32, mid: f32, s: f32, network: Network) {
    let (lit, dim) = (crate::theme::ink(235), crate::theme::ink(70));
    let bars = match network {
        Network::Wired => return crate::glyphs::wired(canvas, cx, mid, s, lit),
        Network::WiFi(q) => wifi_bars(q),
        _ => 0,
    };
    crate::glyphs::wifi(canvas, cx, mid, s, bars, lit, dim);
}

/// No sound comes out: muted, or all the way down.
fn silent(volume: Volume) -> bool {
    volume.muted || volume.level <= 0.001
}

/// A speaker with more of its waves lit the louder it is, the rest dim as Wi-Fi's bars are,
/// so it stays as wide; struck through when silent.
fn draw_volume(canvas: &mut Pixmap, left: f32, mid: f32, s: f32, volume: Volume) {
    let waves = match volume.level {
        l if l > 0.66 => 3,
        l if l > 0.33 => 2,
        _ => 1,
    };
    let ink = crate::theme::ink(235);
    if silent(volume) {
        // The struck speaker is narrower: in the middle of the same room.
        crate::glyphs::speaker(canvas, left + 2.0 * s, mid, s, ink, 0, true);
        return;
    }
    crate::glyphs::speaker(canvas, left, mid, s, crate::theme::ink(70), 3, false);
    crate::glyphs::speaker(canvas, left, mid, s, ink, waves, false);
}

/// Green while charging, red when nearly empty, otherwise the colour of text.
fn charge_colour(battery: Battery) -> Color {
    if battery.charging {
        Color::from_rgba8(90, 210, 110, 255)
    } else if battery.percent <= 20 {
        Color::from_rgba8(255, 85, 75, 255)
    } else {
        crate::theme::ink(235)
    }
}

/// A battery outline filled to the charge, in `charge_colour`.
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
    paint.set_color(charge_colour(battery));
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
    /// The battery, network and volume icons; each also has its own part below.
    pub status: bool,
    pub volume: bool,
    /// The cable's and Wi-Fi's icons.
    pub network: bool,
    pub battery: bool,
    /// The battery's percentage, inside its icon.
    pub battery_percent: bool,
    /// An icon for Wi-Fi beside the cable's.
    pub wifi: bool,
    /// The apps' tray icons.
    pub tray: bool,
    /// An arrow the tray icons are tucked behind.
    pub tray_arrow: bool,
    /// The date by the clock.
    pub date: bool,
    pub clock: ClockFormat,
    pub now_playing: bool,
    /// Four bars beside the title that move to the music.
    pub visualizer: bool,
    /// The processor, memory and network.
    pub stats: bool,
    /// The Control Center item; with it, the network icon opens Control Center too.
    pub control_center: bool,
    /// The magnifying glass that opens Spotlight.
    pub spotlight: bool,
    /// The keyboard language.
    pub language: bool,
    /// A blurred background under the bar; without it the bar is see-through.
    pub background: bool,
}

impl Default for Parts {
    fn default() -> Self {
        Self {
            status: true,
            volume: true,
            network: true,
            battery: true,
            battery_percent: true,
            wifi: true,
            tray: true,
            tray_arrow: false,
            date: true,
            clock: ClockFormat::default(),
            now_playing: true,
            visualizer: false,
            stats: false,
            control_center: true,
            spotlight: true,
            language: true,
            background: false,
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

/// The figures of the time, to the minute, as the bar writes them but without a 12-hour
/// clock's AM or PM.
pub fn time_text(hour24: bool) -> String {
    let now = unsafe { GetLocalTime() };
    let format = if hour24 { w!("HH:mm") } else { PCWSTR::null() };
    let flags = TIME_NOSECONDS | TIME_NOTIMEMARKER;
    let time = format_with(|buffer| unsafe {
        GetTimeFormatEx(PCWSTR::null(), flags, Some(&now), format, buffer)
    });
    time.trim().to_owned()
}

/// The date and time in the user's own format, like "Wed 2 Dec  18:49".
pub fn clock_text(with_date: bool, clock: ClockFormat) -> String {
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

    /// A 20 by 20 picture with `rgba` filling the rows and columns in `inked`.
    fn picture(rgba: [u8; 4], inked: std::ops::Range<u32>) -> Pixmap {
        let mut picture = Pixmap::new(20, 20).unwrap();
        let [r, g, b, a] = rgba;
        for (i, pixel) in picture.pixels_mut().iter_mut().enumerate() {
            let (x, y) = (i as u32 % 20, i as u32 / 20);
            if inked.contains(&x) && inked.contains(&y) {
                *pixel = ColorU8::from_rgba(r, g, b, a).premultiply();
            }
        }
        picture
    }

    #[test]
    fn music_leaves_the_tray_icons_their_room() {
        let mut bar = MenuBar::new(HWND::default(), 1.0);
        bar.parts.tray = true;
        bar.parts.now_playing = true;
        bar.tray = vec![Pixmap::new(16, 16).unwrap(); 8];
        bar.tray_open = true;
        let music = crate::media::NowPlaying {
            title: "A long title that takes much of the bar".to_owned(),
            artist: String::new(),
            app: String::new(),
            playing: true,
            art: None,
        };
        let shown = |bar: &mut MenuBar, width| {
            bar.items.clear();
            bar.paint(&mut Pixmap::new(width, 24).unwrap());
            let tray = bar.items.iter().filter(|i| matches!(i.0, Item::Tray(_)));
            tray.count()
        };
        // However narrow the bar, music takes no icon's place.
        for width in (700..1700).step_by(20) {
            bar.now_playing = None;
            let without = shown(&mut bar, width);
            bar.now_playing = Some(music.clone());
            assert_eq!(shown(&mut bar, width), without, "{width}");
        }
        // On a wide bar there is room for both.
        assert_eq!(shown(&mut bar, 1600), 8);
        assert!(bar.items.iter().any(|i| i.0 == Item::NowPlaying));
    }

    #[test]
    fn the_primary_bar_takes_on_a_new_scale() {
        let mut bars = MenuBars::new(MenuBar::new(HWND::default(), 1.0));
        let before = bars.main().height();
        bars.lay(&[(RECT::default(), 2.0)]);
        assert_eq!(bars.main().height(), 2 * before);
    }

    #[test]
    fn a_bar_told_of_a_full_screen_app_before_it_appears_stays_away() {
        let mut bar = MenuBar::new(HWND::default(), 1.0);
        bar.set_hidden(true);
        bar.appear();
        assert!(!bar.window_visible);
        bar.set_hidden(false);
        assert!(bar.window_visible);
    }

    #[test]
    fn a_picture_for_the_mark_loses_its_empty_margins() {
        let mark = Mark::new(&picture([200, 30, 30, 255], 5..15)).unwrap();
        assert_eq!((mark.picture.width(), mark.picture.height()), (10, 10));
        assert!(Mark::new(&picture([0, 0, 0, 0], 0..20)).is_none());
    }

    #[test]
    fn only_a_black_or_white_shape_takes_the_text_colour() {
        let template = |rgba, inked| Mark::new(&picture(rgba, inked)).unwrap().template;
        assert!(template([0, 0, 0, 255], 5..15));
        assert!(template([255, 255, 255, 255], 5..15));
        assert!(!template([200, 30, 30, 255], 5..15));
        // Filling its square, it's a picture of black, not a shape.
        assert!(!template([0, 0, 0, 255], 0..20));
        // Nor is a wide one that fills all but the margins squaring it.
        let mut wide = picture([0, 0, 0, 255], 0..20);
        for pixel in wide.pixels_mut().iter_mut().take(20 * 5) {
            *pixel = ColorU8::from_rgba(0, 0, 0, 0).premultiply();
        }
        assert!(!Mark::new(&wide).unwrap().template);
    }

    #[test]
    fn shrinking_a_picture_averages_what_each_pixel_covers() {
        let small = crate::render::shrink(&picture([255, 255, 255, 255], 0..10), 2, 2).unwrap();
        assert_eq!(small.pixels()[0].alpha(), 255);
        assert_eq!(small.pixels()[3].alpha(), 0);
        let one = crate::render::shrink(&picture([255, 255, 255, 255], 0..10), 1, 1).unwrap();
        assert_eq!(one.pixels()[0].alpha(), 64);
    }

    #[test]
    fn every_item_at_the_right_stands_the_same_distance_from_its_neighbours() {
        even_spacing(false);
        even_spacing(true);
    }

    fn even_spacing(headphones: bool) {
        let scale = 2.0;
        let mut bar = MenuBar::new(HWND::default(), scale);
        bar.status = Some(Status {
            network: Network::WiFi(90),
            wifi: Some(Some(90)),
            wired: true,
            volume: Some(Volume {
                level: 0.5,
                muted: false,
            }),
            headphones,
            battery: Some(Battery {
                percent: 50,
                charging: false,
            }),
        });
        bar.language = "EN".to_owned();
        bar.clock = "Fri 4 Dec 23:45".to_owned();
        bar.charges = Kind::ALL.map(|kind| (kind, 82)).to_vec();
        bar.privacy.microphone = vec!["App".to_owned()];
        let size = bar.tray_icon_size();
        let mut icon = Pixmap::new(size, size).unwrap();
        icon.fill(Color::WHITE);
        bar.tray = vec![icon.clone(), icon];
        bar.extras = Extra::ALL
            .into_iter()
            .map(|extra| ExtraLook {
                extra,
                on: true,
                text: (extra == Extra::Timer).then(|| "4:59".to_owned()),
            })
            .collect();
        bar.parts.tray_arrow = true;
        bar.tray_open = true;
        let mut canvas = Pixmap::new(4800, (HEIGHT * scale) as u32).unwrap();
        bar.paint(&mut canvas);

        let background = canvas.pixel(1600, 0).unwrap();
        let drawn = |x: u32| (0..canvas.height()).any(|y| canvas.pixel(x, y) != Some(background));
        let half = SPACING * scale / 2.0;
        let right_of_app: Vec<_> = bar
            .items
            .iter()
            .filter(|(item, ..)| !matches!(item, Item::System | Item::App))
            .collect();
        assert_eq!(right_of_app.len(), 24);
        for &&(item, left, right) in &right_of_app {
            let columns = left.ceil() as u32..right.floor() as u32;
            let first = columns.clone().find(|&x| drawn(x)).unwrap();
            let last = columns.rev().find(|&x| drawn(x)).unwrap();
            let (before, after) = (first as f32 - left, right - (last + 1) as f32);
            assert!(
                (before - half).abs() <= 3.0 && (after - half).abs() <= 3.0,
                "{item:?}: {before} before and {after} after, for {half}"
            );
        }
    }

    #[test]
    fn tucked_tray_icons_come_out_when_the_arrow_is_clicked() {
        let scale = 2.0;
        let mut bar = MenuBar::new(HWND::default(), scale);
        bar.parts.tray_arrow = true;
        let shown = |bar: &mut MenuBar| {
            bar.paint(&mut Pixmap::new(1200, (HEIGHT * scale) as u32).unwrap());
            let of = |wanted: Item| bar.items.iter().find(|&&(i, ..)| i == wanted).copied();
            (of(Item::TrayArrow), of(Item::Tray(0)))
        };
        // No icons, nothing to tuck away.
        assert_eq!(shown(&mut bar), (None, None));
        let size = bar.tray_icon_size();
        bar.tray = vec![Pixmap::new(size, size).unwrap()];
        let (Some(arrow), None) = shown(&mut bar) else {
            panic!("the icon should be tucked behind the arrow");
        };
        bar.toggle_tray();
        let (Some(open), Some(icon)) = shown(&mut bar) else {
            panic!("the icon should be out");
        };
        assert_eq!(open, arrow);
        assert_eq!(icon.2, arrow.1);
        // Switched off and on again, they're tucked once more.
        let parts = bar.parts;
        bar.set_parts(Parts {
            tray_arrow: false,
            ..parts
        });
        bar.set_parts(parts);
        assert!(matches!(shown(&mut bar), (Some(_), None)));
    }

    #[test]
    fn the_clear_bars_text_follows_the_wallpaper_without_flickering() {
        assert_eq!(white_text(None, None), None);
        assert_eq!(white_text(None, Some(60.0)), Some(true));
        assert_eq!(white_text(None, Some(220.0)), Some(false));
        // Near the line it stays as it was.
        assert_eq!(white_text(Some(true), Some(155.0)), Some(true));
        assert_eq!(white_text(Some(false), Some(145.0)), Some(false));
        assert_eq!(white_text(Some(true), Some(170.0)), Some(false));
        assert_eq!(white_text(Some(false), Some(130.0)), Some(true));
        // Nothing to go by keeps the colour.
        assert_eq!(white_text(Some(false), None), Some(false));
    }

    #[test]
    fn each_status_icon_can_be_left_out() {
        let status = Status {
            network: Network::WiFi(90),
            wifi: Some(Some(90)),
            wired: true,
            volume: Some(crate::status::Volume {
                level: 0.5,
                muted: false,
            }),
            headphones: false,
            battery: Some(Battery {
                percent: 50,
                charging: false,
            }),
        };
        let shown = |parts: Parts| {
            let mut bar = MenuBar::new(HWND::default(), 1.0);
            bar.status = Some(status);
            bar.parts = parts;
            bar.paint(&mut Pixmap::new(600, 28).unwrap());
            [Item::Sound, Item::Network, Item::Wifi, Item::Battery]
                .map(|item| bar.items.iter().any(|&(i, ..)| i == item))
        };
        let parts = Parts::default();
        assert_eq!(shown(parts), [true, true, true, true]);
        let without = Parts {
            volume: false,
            ..parts
        };
        assert_eq!(shown(without), [false, true, true, true]);
        let without = Parts {
            network: false,
            ..parts
        };
        assert_eq!(shown(without), [true, false, false, true]);
        let without = Parts {
            battery: false,
            ..parts
        };
        assert_eq!(shown(without), [true, true, true, false]);
    }

    #[test]
    fn the_percentage_goes_inside_the_battery_or_is_left_out() {
        let scale = 2.0;
        let mut bar = MenuBar::new(HWND::default(), scale);
        let wide = |bar: &mut MenuBar| {
            bar.paint(&mut Pixmap::new(1200, (HEIGHT * scale) as u32).unwrap());
            let found = bar.items.iter().find(|&&(i, ..)| i == Item::Battery);
            found.map(|&(_, left, right)| right - left).unwrap()
        };
        bar.status = Some(Status {
            network: Network::Offline,
            wifi: None,
            wired: false,
            volume: None,
            headphones: false,
            battery: Some(Battery {
                percent: 100,
                charging: false,
            }),
        });
        let inside = wide(&mut bar);
        assert_eq!(inside, (crate::glyphs::BATTERY + SPACING) * scale);
        bar.parts.battery_percent = false;
        assert_eq!(wide(&mut bar), (24.0 + SPACING) * scale);
    }

    /// Draws the battery at several charges, at 100% and 200% in the dark and light looks, to
    /// see that the number reads.
    #[test]
    #[ignore = "writes menubar-battery-<n>.png"]
    fn preview_battery() {
        let charges = [
            (5, false),
            (20, false),
            (50, false),
            (97, false),
            (100, false),
            (62, true),
        ];
        for (n, (scale, dark)) in [(1.0, true), (1.0, false), (2.0, true), (2.0, false)]
            .into_iter()
            .enumerate()
        {
            let (width, height) = (360 * scale as u32, (HEIGHT * scale) as u32);
            let mut sheet = Pixmap::new(width, height * charges.len() as u32).unwrap();
            for (row, (percent, charging)) in charges.into_iter().enumerate() {
                let mut bar = MenuBar::new(HWND::default(), scale);
                bar.status = Some(Status {
                    network: Network::Wired,
                    wifi: None,
                    wired: true,
                    volume: None,
                    headphones: false,
                    battery: Some(Battery { percent, charging }),
                });
                bar.clock = "Fri 4 Dec 23:45".to_owned();
                let mut canvas = Pixmap::new(width, height).unwrap();
                crate::theme::in_look(dark, || bar.paint(&mut canvas));
                sheet.draw_pixmap(
                    0,
                    (row as u32 * height) as i32,
                    canvas.as_ref(),
                    &PixmapPaint::default(),
                    Transform::identity(),
                    None,
                );
            }
            sheet.save_png(format!("menubar-battery-{n}.png")).unwrap();
        }
    }

    /// Draws the readout in both looks at 100% and 200%, quiet and busy.
    #[test]
    #[ignore = "writes menubar-stats-<n>.png"]
    fn preview_stats() {
        for (n, (scale, dark)) in [(1.0, true), (1.0, false), (2.0, true), (2.0, false)]
            .into_iter()
            .enumerate()
        {
            let (width, height) = (760 * scale as u32, (HEIGHT * scale) as u32);
            let mut sheet = Pixmap::new(width, height * 2).unwrap();
            for (row, (cpu, used, down, up)) in
                [(3, 9 << 30, 0, 0), (100, 31 << 30, 125_000_000, 999_000)]
                    .into_iter()
                    .enumerate()
            {
                let mut bar = MenuBar::new(HWND::default(), scale);
                bar.parts.stats = true;
                bar.usage = Some(Usage {
                    cpu,
                    used,
                    total: 32 << 30,
                    down,
                    up,
                });
                bar.clock = "Fri 4 Dec 23:45".to_owned();
                let mut canvas = Pixmap::new(width, height).unwrap();
                crate::theme::in_look(dark, || bar.paint(&mut canvas));
                sheet.draw_pixmap(
                    0,
                    (row as u32 * height) as i32,
                    canvas.as_ref(),
                    &PixmapPaint::default(),
                    Transform::identity(),
                    None,
                );
            }
            sheet.save_png(format!("menubar-stats-{n}.png")).unwrap();
        }
    }

    /// Draws the bar's right end four times, with nothing, the status icons, the language and
    /// Control Center hovered, one under the other, to check each item's background.
    #[test]
    #[ignore = "writes menubar-items.png"]
    fn preview_items() {
        let (width, height) = (420u32, 28u32);
        let mut sheet = Pixmap::new(width, height * 4).unwrap();
        for (row, hovered) in [
            None,
            Some(Item::Sound),
            Some(Item::Language),
            Some(Item::ControlCenter),
        ]
        .into_iter()
        .enumerate()
        {
            let mut bar = MenuBar::new(HWND::default(), 1.0);
            use crate::status::Network;
            let network = [
                Network::Wired,
                Network::WiFi(90),
                Network::WiFi(40),
                Network::Offline,
            ];
            bar.status = Some(Status {
                network: network[row],
                wifi: None,
                wired: false,
                volume: Some(crate::status::Volume {
                    level: [1.0, 0.6, 0.2, 0.5][row],
                    muted: row == 3,
                }),
                headphones: false,
                battery: None,
            });
            bar.language = ["EN", "EL", "FIL", "EN"][row].to_owned();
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

    fn area(left: i32, top: i32, width: i32, height: i32) -> RECT {
        RECT {
            left,
            top,
            right: left + width,
            bottom: top + height,
        }
    }

    #[test]
    fn the_buddys_stroll_runs_from_the_apps_menus_to_the_first_thing_right_of_them() {
        let scale = 1.0;
        let mut bar = MenuBar::new(HWND::default(), scale);
        bar.monitor = area(100, 0, 1920, 1080);
        bar.window_visible = true;
        bar.app_name = "Notes".to_owned();
        bar.clock = "Fri 4 Dec 23:45".to_owned();
        let stroll = |bar: &mut MenuBar| {
            bar.paint(&mut Pixmap::new(1920, HEIGHT as u32).unwrap());
            let stand = bar.walkway().unwrap();
            let (from, to) = (stand.left - 100, stand.right - 100);
            let of = |wanted: Item| bar.items.iter().find(|&&(i, ..)| i == wanted).copied();
            assert_eq!(from, (of(Item::App).unwrap().2 + 2.0).round() as i32);
            // Nothing lies under the stretch, and it ends right at the first thing there.
            for &(item, left, right) in &bar.items {
                assert!(
                    right <= from as f32 || left >= to as f32,
                    "{item:?} is under the stretch"
                );
            }
            let first = bar
                .items
                .iter()
                .filter(|(item, ..)| !matches!(item, Item::System | Item::App))
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .copied()
                .unwrap();
            assert_eq!(to, (first.1 - 2.0).round() as i32);
            first.0
        };
        assert_eq!(stroll(&mut bar), Item::Spotlight);
        (bar.parts.control_center, bar.parts.spotlight) = (false, false);
        assert_eq!(stroll(&mut bar), Item::Clock);
        let size = bar.tray_icon_size();
        bar.tray = vec![Pixmap::new(size, size).unwrap(); 2];
        assert_eq!(stroll(&mut bar), Item::Tray(1), "the leftmost tray icon");
        bar.parts.tray_arrow = true;
        assert_eq!(stroll(&mut bar), Item::TrayArrow);
        bar.now_playing = Some(crate::media::NowPlaying {
            title: "A Song".to_owned(),
            artist: String::new(),
            app: String::new(),
            playing: true,
            art: None,
        });
        bar.tray.clear();
        assert_eq!(stroll(&mut bar), Item::NowPlaying);
    }

    #[test]
    fn with_nothing_at_the_right_the_stretch_runs_to_the_end() {
        let items = [(Item::System, 8.0, 42.0), (Item::App, 42.0, 100.0)];
        assert_eq!(free_stretch(&items, 1912.0), (100.0, 1912.0));
        assert_eq!(free_stretch(&[], 1912.0), (0.0, 1912.0));
        // A gap between two things at the right is not part of it.
        let items = [
            (Item::App, 42.0, 100.0),
            (Item::NowPlaying, 300.0, 400.0),
            (Item::Clock, 1800.0, 1912.0),
        ];
        assert_eq!(free_stretch(&items, 1912.0), (100.0, 300.0));
    }

    #[test]
    fn music_is_known_without_an_item_for_it() {
        let mut bar = MenuBar::new(HWND::default(), 1.0);
        bar.parts.now_playing = false;
        assert!(!bar.music_playing());
        bar.set_now_playing(Some(crate::media::NowPlaying {
            title: "A Song".to_owned(),
            artist: String::new(),
            app: String::new(),
            playing: true,
            art: None,
        }));
        assert!(bar.music_playing() && !bar.playing());
    }

    #[test]
    fn a_screen_unplugged_puts_its_bar_away_until_it_is_back() {
        let main = area(0, 0, 1920, 1080);
        let side = area(-1080, -674, 1080, 1920);
        let mut bars = MenuBars::new(MenuBar::new(HWND::default(), 1.0));
        bars.current_mut().app_name = "Notes".to_owned();
        bars.add(MenuBar::extra(HWND::default(), 1.0));
        assert_eq!(bars.bars[1].app_name, "Notes", "a new bar shows the same");

        bars.lay(&[(main, 1.0), (side, 1.5)]);
        assert_eq!(bars.all().count(), 2);
        assert_eq!(bars.bars[1].monitor(), side);
        assert_eq!(bars.bars[1].height(), 42, "at its own screen's scale");
        assert!(bars.bars[1].can_show());

        bars.current = 1;
        bars.lay(&[(main, 1.0)]);
        assert_eq!(bars.all().count(), 1);
        assert_eq!(bars.current, 0);
        assert!(!bars.bars[1].can_show());
        assert!(bars.bars[1].canvas.is_none());

        bars.lay(&[(main, 1.0), (side, 1.0)]);
        assert!(bars.bars[1].can_show());
        assert_eq!(bars.made(), 2);
    }

    #[test]
    fn a_screen_above_doesnt_bring_down_the_bar_of_the_one_below() {
        let mut bar = MenuBar::new(HWND::default(), 1.0);
        bar.monitor = area(0, 0, 1920, 1080);
        bar.set_auto_hide(true);
        settle(&mut bar, 500, 500);
        assert_eq!(bar.shown, 0.0);
        settle(&mut bar, 500, -200);
        assert_eq!(bar.shown, 0.0);
    }

    #[test]
    fn auto_hide_shows_the_bar_only_when_the_pointer_is_at_the_top() {
        let mut bar = MenuBar::new(HWND::default(), 1.0);
        bar.monitor = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        bar.set_auto_hide(true);
        settle(&mut bar, 500, 500);
        assert_eq!(bar.shown, 0.0, "it keeps away, the desktop or an app");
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
