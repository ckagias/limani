//! Bent glass, as macOS's: the edge of a piece of glass bends what's behind it.
//!
//! Windows hands the glass in `glass.rs` an already blurred backdrop, which can't be bent. So a
//! picture of what's behind is taken, only the piece needed is kept, and the glass is drawn
//! from it on the panel's own canvas, over the plain glass.
//!
//! The Dock and the menu bar stay up all day, so they take the wallpaper, read from the
//! desktop's own window: while a window is over them they're solid, as with glass off, and
//! while the wallpaper moves the plain glass shows instead. A panel that opens and closes takes
//! the screen as it is just before it shows. One that opens over an app takes none: as on macOS,
//! its glass is flat there and bends nothing.

use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use tiny_skia::{Pixmap, PremultipliedColorU8};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmFlush, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
    DeleteDC, DeleteObject, GdiFlush, GetDC, GetMonitorInfoW, HDC, MONITOR_DEFAULTTONEAREST,
    MONITORINFO, MonitorFromRect, PtInRect, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowW, GW_HWNDNEXT, GWL_EXSTYLE, GetForegroundWindow, GetWindow,
    GetWindowLongW, GetWindowRect, IsWindowVisible, PostMessageW, SetWindowDisplayAffinity,
    WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WS_EX_TRANSPARENT,
};
use windows::core::{BOOL, w};

use crate::glass::Bar;

/// How a piece of glass bends what's behind it.
#[derive(Clone, Copy, PartialEq)]
pub struct Style {
    /// The tint over the picture, as red, green, blue and alpha, in dark and in light.
    tint: ([u8; 4], [u8; 4]),
    /// How far the picture is blurred first, in pixels: more where there are words to read.
    blur: usize,
    /// How far inside the edge the bending reaches, and how far out the edge itself looks, in
    /// pixels at 100%.
    reach: f32,
    push: f32,
    /// The sheen along the top and the lit edge.
    lit: bool,
    /// Words stand on it: where what's behind is too near their colour, it's tinted more.
    words: bool,
}

/// The Dock: the clearest.
pub const DOCK: Style = Style {
    tint: ([40, 40, 44, 30], [255, 255, 255, 56]),
    blur: 1,
    reach: 22.0,
    push: 30.0,
    lit: true,
    words: false,
};

/// The menu bar, whose only edge is its lower one: no light along it, and a little darker so
/// its text reads.
pub const MENU_BAR: Style = Style {
    tint: ([20, 20, 24, 56], [255, 255, 255, 90]),
    blur: 4,
    reach: 12.0,
    push: 16.0,
    lit: false,
    words: true,
};

/// Control Center's tiles, which open over windows.
pub const TILE: Style = Style {
    tint: ([40, 40, 44, 52], [255, 255, 255, 80]),
    blur: 7,
    reach: 18.0,
    push: 22.0,
    lit: true,
    words: true,
};

/// Large panels: Spotlight, Apps, the app switcher, folder stacks and window previews.
pub const PANEL: Style = Style {
    tint: ([40, 40, 44, 80], [246, 246, 248, 112]),
    blur: 9,
    reach: 20.0,
    push: 26.0,
    lit: true,
    words: true,
};

/// Menus, which are smaller than a panel and full of words.
pub const MENU: Style = Style {
    reach: 14.0,
    push: 16.0,
    ..TILE
};

/// Notification Center's cards, full of words.
pub const CARD: Style = Style {
    tint: ([40, 40, 44, 88], [246, 246, 248, 112]),
    blur: 10,
    ..TILE
};

/// How much of the picture is kept round what's drawn, so the edge has something to look out
/// to.
pub const MARGIN: i32 = 40;
/// How long between looks at a wallpaper that holds still.
const STILL: Duration = Duration::from_secs(5);
/// How soon a wallpaper that changed is looked at again, and the longest that wait grows to
/// while it keeps changing.
const CONFIRM: Duration = Duration::from_millis(300);
const MOVING: Duration = Duration::from_secs(4);
/// How soon after another window comes to the front the wallpaper is looked at once more, as a
/// moving wallpaper may take that long to start again.
const AFTER_FOCUS: Duration = Duration::from_millis(700);

/// Whether glass should bend: whenever there's glass.
pub fn on() -> bool {
    crate::glass::on()
}

/// A piece of what's behind the glass, softened and tinted as the glass shows it.
pub struct Picture {
    /// Where on the screen it was taken from.
    area: RECT,
    dark: bool,
    /// Whether it was tinted as Tinted glass.
    tinted: bool,
    /// How many screen pixels each of `pixels` stands for, each way: a picture that's blurred
    /// heavily is kept at half size.
    shrink: usize,
    pixels: Vec<[u8; 3]>,
    /// How bright what it was taken of is, 0 to 255, inside the margin, before any tint.
    light: f32,
}

impl Picture {
    fn width(&self) -> usize {
        ((self.area.right - self.area.left) as usize).div_ceil(self.shrink)
    }

    fn height(&self) -> usize {
        ((self.area.bottom - self.area.top) as usize).div_ceil(self.shrink)
    }

    /// The colours along the screen's row `y`: `column` gives a pixel's place in it.
    fn row(&self, y: i32) -> &[[u8; 3]] {
        let width = self.width();
        let row = ((y - self.area.top).max(0) as usize >> self.shrink.trailing_zeros())
            .min(self.height() - 1);
        &self.pixels[row * width..][..width]
    }

    /// Whether `bar`, on a canvas at `origin` on the screen, is within what was taken.
    fn holds(&self, origin: POINT, bar: &Bar) -> bool {
        let (left, top) = (origin.x as f32 + bar.left, origin.y as f32 + bar.top);
        // Not asked of the bottom: the Dock slides off the screen as it hides.
        // Nor all of it of the top: the menu bar slides in from above the screen.
        left >= self.area.left as f32
            && top + bar.height >= self.area.top as f32
            && left + bar.width <= self.area.right as f32
            && top <= self.area.bottom as f32
    }

    /// Taken for the other of light and dark, or of Clear and Tinted, so it's no longer
    /// painted.
    pub fn outdated(&self) -> bool {
        self.dark != crate::theme::dark() || self.tinted != crate::glass::tinted()
    }

    /// The colour at `(x, y)` on the screen, between pixels.
    fn sample(&self, x: f32, y: f32) -> [f32; 3] {
        let (w, h) = (self.width(), self.height());
        let shrink = self.shrink as f32;
        let x = ((x - self.area.left as f32) / shrink - 0.5).clamp(0.0, w as f32 - 1.001);
        let y = ((y - self.area.top as f32) / shrink - 0.5).clamp(0.0, h as f32 - 1.001);
        let (x0, y0) = (x as usize, y as usize);
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let at = |x: usize, y: usize| self.pixels[y * w + x];
        let (a, b, c, d) = (
            at(x0, y0),
            at(x0 + 1, y0),
            at(x0, y0 + 1),
            at(x0 + 1, y0 + 1),
        );
        std::array::from_fn(|i| {
            let top = f32::from(a[i]) * (1.0 - fx) + f32::from(b[i]) * fx;
            let bottom = f32::from(c[i]) * (1.0 - fx) + f32::from(d[i]) * fx;
            top * (1.0 - fy) + bottom * fy
        })
    }

    /// The same picture of the same place, allowing for a little noise.
    fn same(&self, other: &Picture) -> bool {
        if self.area != other.area || self.dark != other.dark || self.tinted != other.tinted {
            return false;
        }
        let changed = self
            .pixels
            .iter()
            .zip(&other.pixels)
            .filter(|(a, b)| (0..3).map(|i| a[i].abs_diff(b[i]) as u32).sum::<u32>() > 6)
            .count();
        changed * 1000 <= self.pixels.len()
    }
}

/// A look at the wallpaper that a `Lens` asks for.
struct Look {
    area: RECT,
    style: Style,
    dark: bool,
    answer: Sender<Option<Picture>>,
}

/// The looks asked for at once: one read of the desktop serves them all.
struct Request {
    looks: Vec<Look>,
    /// The window to tell once they're answered, and with what message.
    notify: usize,
    message: u32,
}

/// The thread that reads the wallpaper, as a read takes a few frames' time. One serves every
/// lens, so only one picture of the whole desktop is held at a time.
fn reader() -> &'static Sender<Request> {
    static READER: OnceLock<Sender<Request>> = OnceLock::new();
    READER.get_or_init(|| {
        let (requests, asked) = channel::<Request>();
        std::thread::spawn(move || {
            while let Ok(request) = asked.recv() {
                let wanted: Vec<_> = request
                    .looks
                    .iter()
                    .map(|look| (look.area, look.style, look.dark))
                    .collect();
                let mut told = false;
                for (look, picture) in request.looks.into_iter().zip(read(&wanted)) {
                    told |= look.answer.send(picture).is_ok();
                }
                if told {
                    let notify = HWND(request.notify as *mut _);
                    unsafe {
                        let _ = PostMessageW(Some(notify), request.message, WPARAM(0), LPARAM(0));
                    }
                }
            }
        });
        requests
    })
}

/// What a `Lens` would have read at a tick of its timer, and whether it's time.
#[derive(Clone, Copy)]
pub struct Tick {
    area: RECT,
    dark: bool,
    due: bool,
}

/// Has the wallpaper read for the bars at `lenses`, if it's time for any of them: the others
/// come along, as the read is the cost and each piece of it next to nothing. That also keeps
/// their times together. `message` is posted to `notify` once it has.
pub fn ask<'a>(lenses: impl IntoIterator<Item = (&'a mut Lens, Tick)>, notify: HWND, message: u32) {
    let looks = due_together(lenses);
    if !looks.is_empty() {
        let _ = reader().send(Request {
            looks,
            notify: notify.0 as usize,
            message,
        });
    }
}

/// The looks to take now: of every bar that can be looked behind, once one of them is due.
fn due_together<'a>(lenses: impl IntoIterator<Item = (&'a mut Lens, Tick)>) -> Vec<Look> {
    let mut free: Vec<_> = lenses
        .into_iter()
        .filter(|(lens, _)| !lens.covered && lens.answers.is_none())
        .collect();
    if !free.iter().any(|(_, tick)| tick.due) {
        return Vec::new();
    }
    free.iter_mut()
        .map(|(lens, tick)| {
            let (answer, answers) = channel();
            lens.answers = Some(answers);
            Look {
                area: tick.area,
                style: lens.style,
                dark: tick.dark,
                answer,
            }
        })
        .collect()
}

/// Bent glass over the wallpaper, for the Dock or the menu bar: what it has read, and when to
/// look again.
pub struct Lens {
    style: Style,
    answers: Option<Receiver<Option<Picture>>>,
    /// The last look at the wallpaper, and whether the one before matched it.
    last: Option<Picture>,
    still: bool,
    /// A window is over the glass, where the wallpaper isn't what's behind: an app's, or one of
    /// Limani's moving under the Dock.
    covered: bool,
    /// An app's window lies over the glass.
    window_over: bool,
    /// How far from the bar the nearest window is on its left, top, right and bottom: the edge
    /// looks no further out than that, where the wallpaper isn't what shows.
    room: [i32; 4],
    front: isize,
    check_again: bool,
    wait: Duration,
    next: Option<Instant>,
}

impl Lens {
    pub fn new(style: Style) -> Self {
        Self {
            style,
            answers: None,
            last: None,
            still: false,
            covered: false,
            window_over: false,
            room: [FAR; 4],
            front: 0,
            check_again: false,
            wait: Duration::ZERO,
            next: None,
        }
    }

    /// Called a few times a second while the glass shows: notices windows over `bar` on the
    /// screen, and whether it's time to have the wallpaper behind the window at `window` read,
    /// which `ask` then does. Returns whether it needs drawing again, and that.
    pub fn watch(&mut self, window: RECT, bar: RECT, busy: bool) -> (bool, Tick) {
        let redraw = self.look(bar, busy);
        let front = unsafe { GetForegroundWindow() }.0 as isize;
        let now = Instant::now();
        if front != self.front {
            self.front = front;
            self.check_again = true;
            self.next = Some(now);
        }
        let area = widened(window);
        let dark = crate::theme::dark();
        let moved = self
            .last
            .as_ref()
            .is_some_and(|last| last.area != area || last.dark != dark || last.outdated());
        let due = moved || self.next.is_none_or(|next| now >= next);
        (redraw, Tick { area, dark, due })
    }

    /// Notices whether a window lies over `bar` on the screen, or `busy` says one of Limani's
    /// is moving under it, and how near the others come. Returns whether any of that changed.
    pub fn look(&mut self, bar: RECT, busy: bool) -> bool {
        let around = around(bar);
        let nearer = std::mem::replace(&mut self.room, around.room) != around.room;
        self.note(around.over, busy) || nearer
    }

    fn note(&mut self, window_over: bool, busy: bool) -> bool {
        let covered = busy || window_over;
        let was = (self.covered, self.window_over);
        (self.covered, self.window_over) = (covered, window_over);
        was != (covered, window_over)
    }

    /// How bright the wallpaper behind the bar is, 0 to 255, while it holds still.
    pub fn light(&self) -> Option<f32> {
        let picture = self.last.as_ref()?;
        (self.still && !self.covered).then_some(picture.light)
    }

    /// An app's window is over the bar, which then draws its own solid background rather
    /// than glass.
    pub fn solid(&self) -> bool {
        on() && self.window_over
    }

    /// Takes what was read, if it has been. Returns whether it needs drawing again.
    pub fn receive(&mut self) -> bool {
        let Some(answer) = self.answers.as_ref().and_then(|a| a.try_recv().ok()) else {
            return false;
        };
        self.answers = None;
        self.take(answer, Instant::now())
    }

    fn take(&mut self, picture: Option<Picture>, now: Instant) -> bool {
        let was = self.still;
        let same = matches!((&self.last, &picture), (Some(a), Some(b)) if a.same(b));
        // The Dock grew or moved: another piece of a wallpaper that was holding still, shown
        // at once and looked at again soon.
        let moved = was
            && matches!((&self.last, &picture),
                (Some(a), Some(b)) if a.area != b.area && a.dark == b.dark);
        self.wait = match (&picture, same) {
            (None, _) => STILL * 2,
            (Some(_), true) if std::mem::take(&mut self.check_again) => AFTER_FOCUS,
            (Some(_), true) => STILL,
            (Some(_), false) if was || self.last.is_none() => CONFIRM,
            (Some(_), false) => (self.wait.max(CONFIRM) * 2).min(MOVING),
        };
        self.still = same || moved;
        self.last = picture;
        if moved {
            self.wait = CONFIRM;
        }
        self.next = Some(now + self.wait);
        // A wallpaper that holds still looks the same as it did, so there's nothing to draw.
        was != self.still || moved
    }

    /// Lets go of the wallpaper.
    pub fn stop(&mut self) {
        *self = Self::new(self.style);
    }

    /// Draws the bent glass behind what's already on `canvas`, whose top left is at `origin`
    /// on the screen. Does nothing when the plain glass should show.
    pub fn paint(&self, canvas: &mut Pixmap, origin: POINT, bar: &Bar, scale: f32) {
        if on()
            && let Some(picture) = &self.last
            && self.still
            && !self.covered
        {
            let room = self.room.map(|gap| gap as f32);
            paint_within(canvas, picture, origin, bar, self.style, scale, room);
        }
    }
}

/// Whether a panel about to open at `panel` on the screen has an app under it. Its glass is
/// then flat, and no picture is taken for it. Asked of the panel's own outline, so one answer
/// serves both.
pub fn over_app(panel: RECT) -> bool {
    on() && around(panel).over
}

/// `area` with room round it for the edge to look out to.
pub fn widened(area: RECT) -> RECT {
    RECT {
        left: area.left - MARGIN,
        top: area.top - MARGIN,
        right: area.right + MARGIN,
        bottom: area.bottom + MARGIN,
    }
}

/// Reads the wallpaper in each `area` of the screen from the desktop's window, which has it
/// whatever lies over it. All of them come from one read.
fn read(wanted: &[(RECT, Style, bool)]) -> Vec<Option<Picture>> {
    let desktop = unsafe {
        FindWindowW(w!("Progman"), None).ok().and_then(|desktop| {
            let mut place = RECT::default();
            GetWindowRect(desktop, &mut place).ok()?;
            Some((desktop, place))
        })
    };
    let pictures = desktop.and_then(|(desktop, place)| {
        // PW_RENDERFULLCONTENT: also what's drawn by the graphics card, as live wallpapers are.
        let draw = |dc| unsafe { PrintWindow(desktop, dc, PRINT_WINDOW_FLAGS(2)).as_bool() };
        shoot(place, draw, |all| {
            wanted
                .iter()
                .map(|&(area, style, dark)| crop(all, place, area, style, dark))
                .collect()
        })
    });
    pictures.unwrap_or_else(|| wanted.iter().map(|_| None).collect())
}

/// Limani's panels that give way to one another: opening one puts the others away, so one that's
/// still on the screen doesn't belong in the next one's picture.
const PASSING: [&str; 9] = [
    "LimaniApps",
    "LimaniSpotlight",
    "LimaniControlCenter",
    "LimaniPlayer",
    "LimaniNotifications",
    "LimaniStack",
    "LimaniSwitcher",
    "LimaniPreview",
    "LimaniLabel",
];

/// Takes `area` of the screen as it looks now, windows and all: what a panel about to open
/// there will have behind it.
pub fn behind(area: RECT, style: Style) -> Option<Picture> {
    without(passing(None, &["LimaniMenu"]), || screen(area, style))
}

/// As `behind`, for a panel opening over a Dock icon, without the Dock: the icon is magnified
/// as the picture is taken, and would stay in the panel's edge once it has shrunk.
pub fn behind_over_dock(area: RECT) -> Option<Picture> {
    // The tiles of minimized windows are magnified with it, on a window of their own.
    let hidden = passing(None, &["LimaniMenu", "LimaniDock", "LimaniTiles"]);
    without(hidden, || screen(area, PANEL))
}

/// As `behind`, for a menu opening at `from`: it stays on top of the menu or the panel it
/// opens from, so those are in the picture.
pub fn behind_menu(area: RECT, from: POINT) -> Option<Picture> {
    without(passing(Some(from), &[]), || screen(area, MENU))
}

fn screen(area: RECT, style: Style) -> Option<Picture> {
    let draw = |dc| unsafe {
        let screen = GetDC(None);
        let copied = BitBlt(
            dc,
            0,
            0,
            area.right - area.left,
            area.bottom - area.top,
            Some(screen),
            area.left,
            area.top,
            SRCCOPY,
        );
        ReleaseDC(None, screen);
        copied.is_ok()
    };
    shoot(area, draw, |all| {
        crop(all, area, area, style, crate::theme::dark())
    })?
}

/// Takes a picture with `hidden` left out of it. They stay on the screen as they are.
fn without<T>(hidden: Vec<HWND>, picture: impl FnOnce() -> T) -> T {
    let leave_out = |affinity| {
        for &window in &hidden {
            let _ = unsafe { SetWindowDisplayAffinity(window, affinity) };
        }
    };
    leave_out(WDA_EXCLUDEFROMCAPTURE);
    // That, and any window just closed there, is on the screen after this.
    let _ = unsafe { DwmFlush() };
    let picture = picture();
    leave_out(WDA_NONE);
    picture
}

/// Limani's passing windows on the screen, and those of the classes `also`, each with the glass
/// under it, leaving out one that `from` is within.
fn passing(from: Option<POINT>, also: &'static [&'static str]) -> Vec<HWND> {
    struct Search {
        from: Option<POINT>,
        also: &'static [&'static str],
        found: Vec<HWND>,
    }
    unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let search = unsafe { &mut *(lparam.0 as *mut Search) };
        if !crate::running::is_own(hwnd) || !unsafe { IsWindowVisible(hwnd) }.as_bool() {
            return true.into();
        }
        let class = crate::running::class_name(hwnd);
        if !(PASSING.contains(&class.as_str()) || search.also.contains(&class.as_str())) {
            return true.into();
        }
        let mut place = RECT::default();
        let within = search.from.is_some_and(|point| {
            unsafe { GetWindowRect(hwnd, &mut place) }.is_ok()
                && unsafe { PtInRect(&place, point) }.as_bool()
        });
        if !within {
            search.found.push(hwnd);
            let mut next = unsafe { GetWindow(hwnd, GW_HWNDNEXT) };
            while let Ok(glass) = next
                && crate::running::class_name(glass) == "LimaniGlass"
            {
                search.found.push(glass);
                next = unsafe { GetWindow(glass, GW_HWNDNEXT) };
            }
        }
        true.into()
    }
    let mut search = Search {
        from,
        also,
        found: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM((&raw mut search) as isize));
    }
    search.found
}

/// Has `draw` fill a bitmap that stands for `place` on the screen, and hands its pixels to
/// `keep`.
fn shoot<T>(
    place: RECT,
    draw: impl FnOnce(HDC) -> bool,
    keep: impl FnOnce(&[[u8; 4]]) -> T,
) -> Option<T> {
    let (width, height) = (place.right - place.left, place.bottom - place.top);
    if width <= 0 || height <= 0 {
        return None;
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        let dc = CreateCompatibleDC(None);
        let mut bits = std::ptr::null_mut();
        let Ok(bitmap) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)
        else {
            let _ = DeleteDC(dc);
            return None;
        };
        let old = SelectObject(dc, bitmap.into());
        let drawn = draw(dc);
        let _ = GdiFlush();
        let kept = (drawn && !bits.is_null()).then(|| {
            let pixels = (width * height) as usize;
            keep(std::slice::from_raw_parts(bits.cast::<[u8; 4]>(), pixels))
        });
        SelectObject(dc, old);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        kept
    }
}

/// The wallpaper's average colour in `area` of the screen.
pub fn wallpaper_colour(area: RECT) -> Option<(u8, u8, u8)> {
    let desktop = unsafe { FindWindowW(w!("Progman"), None) }.ok()?;
    let mut place = RECT::default();
    unsafe { GetWindowRect(desktop, &mut place) }.ok()?;
    let draw = |dc| unsafe { PrintWindow(desktop, dc, PRINT_WINDOW_FLAGS(2)).as_bool() };
    shoot(place, draw, |all| {
        let width = (place.right - place.left) as usize;
        let mut sum = [0u64; 3];
        let mut count = 0;
        // Every eighth pixel each way says enough.
        for y in (area.top.max(place.top)..area.bottom.min(place.bottom)).step_by(8) {
            for x in (area.left.max(place.left)..area.right.min(place.right)).step_by(8) {
                let at = (y - place.top) as usize * width + (x - place.left) as usize;
                let [b, g, r, _] = all[at];
                for (sum, c) in sum.iter_mut().zip([r, g, b]) {
                    *sum += u64::from(c);
                }
                count += 1;
            }
        }
        let [r, g, b] = sum.map(|c| (c / count.max(1)) as u8);
        (count > 0).then_some((r, g, b))
    })
    .flatten()
}

/// Keeps `area` of `all`, the pixels of `place` on the screen, softened.
fn crop(all: &[[u8; 4]], place: RECT, area: RECT, style: Style, dark: bool) -> Option<Picture> {
    if area.right <= area.left || area.bottom <= area.top {
        return None;
    }
    let (width, height) = (place.right - place.left, place.bottom - place.top);
    // What the edge looks out to stops at the screen's own edge: past it, the desktop holds
    // other screens' wallpapers, or nothing.
    let mut screen = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let monitor = MonitorFromRect(&area, MONITOR_DEFAULTTONEAREST);
        let _ = GetMonitorInfoW(monitor, &mut screen);
    }
    let screen = screen.rcMonitor;
    let mut pixels = Vec::new();
    for y in area.top..area.bottom {
        let y = y.clamp(screen.top, screen.bottom - 1);
        let y = (y - place.top).clamp(0, height - 1);
        for x in area.left..area.right {
            let x = x.clamp(screen.left, screen.right - 1);
            let x = (x - place.left).clamp(0, width - 1);
            let [b, g, r, _] = all[(y * width + x) as usize];
            pixels.push([r, g, b]);
        }
    }
    let light = light_inside(&pixels, area);
    let mut picture = Picture {
        area,
        dark,
        tinted: crate::glass::tinted(),
        shrink: 1,
        pixels,
        light,
    };
    if style.blur >= 4 {
        halve(&mut picture);
    }
    soften(&mut picture, style);
    Some(picture)
}

/// How bright the pixels of `area` are on average inside the margin, 0 to 255.
fn light_inside(pixels: &[[u8; 3]], area: RECT) -> f32 {
    let width = (area.right - area.left) as usize;
    let height = (area.bottom - area.top) as usize;
    let inside = |length: usize| {
        let margin = (MARGIN as usize).min(length.saturating_sub(1) / 2);
        (margin..length - margin).step_by(3)
    };
    let (mut sum, mut count) = (0.0, 0.0);
    for y in inside(height) {
        for x in inside(width) {
            let [r, g, b] = pixels[y * width + x].map(f32::from);
            sum += 0.213 * r + 0.715 * g + 0.072 * b;
            count += 1.0;
        }
    }
    sum / f32::max(count, 1.0)
}

/// Keeps one pixel for each square of four, their average.
fn halve(picture: &mut Picture) {
    let (w, h) = (picture.width(), picture.height());
    let mut pixels = Vec::with_capacity(w.div_ceil(2) * h.div_ceil(2));
    for y in (0..h).step_by(2) {
        for x in (0..w).step_by(2) {
            let (right, below) = ((x + 1).min(w - 1), (y + 1).min(h - 1));
            let four = [
                picture.pixels[y * w + x],
                picture.pixels[y * w + right],
                picture.pixels[below * w + x],
                picture.pixels[below * w + right],
            ];
            pixels.push(std::array::from_fn(|k| {
                ((four.iter().map(|p| u16::from(p[k])).sum::<u16>() + 2) / 4) as u8
            }));
        }
    }
    picture.pixels = pixels;
    picture.shrink *= 2;
}

/// One pass of a box blur `radius` wide each way, along the rows or down the columns.
fn blur_pass(
    from: &[[u8; 3]],
    to: &mut [[u8; 3]],
    width: usize,
    height: usize,
    radius: usize,
    along: bool,
) {
    let (lines, length, step, next) = if along {
        (height, width, 1, width)
    } else {
        (width, height, width, 1)
    };
    let count = (2 * radius + 1) as u32;
    let reach = radius as isize;
    for line in 0..lines {
        let start = line * next;
        let at = |i: isize| from[start + (i.clamp(0, length as isize - 1) as usize) * step];
        let mut sum = [0u32; 3];
        for i in -reach..=reach {
            let pixel = at(i);
            for k in 0..3 {
                sum[k] += u32::from(pixel[k]);
            }
        }
        for i in 0..length as isize {
            to[start + i as usize * step] =
                std::array::from_fn(|k| ((sum[k] + count / 2) / count) as u8);
            let (enters, leaves) = (at(i + reach + 1), at(i - reach));
            for k in 0..3 {
                sum[k] = sum[k] + u32::from(enters[k]) - u32::from(leaves[k]);
            }
        }
    }
}

/// A blur, then the colours lifted and tinted: a clearer version of the plain glass.
fn soften(picture: &mut Picture, style: Style) {
    let (w, h) = (picture.width(), picture.height());
    let mut other = picture.pixels.clone();
    let radius = style.blur.div_ceil(picture.shrink);
    for _ in 0..3 {
        blur_pass(&picture.pixels, &mut other, w, h, radius, true);
        blur_pass(&other, &mut picture.pixels, w, h, radius, false);
    }
    let colour = if picture.dark {
        style.tint.0
    } else {
        style.tint.1
    };
    let [r, g, b, a] = crate::glass::tint(colour, picture.tinted);
    let (tint, share) = ([r, g, b].map(f32::from), f32::from(a) / 255.0);
    for pixel in &mut picture.pixels {
        let colour = pixel.map(f32::from);
        let grey = 0.213 * colour[0] + 0.715 * colour[1] + 0.072 * colour[2];
        // White words over something bright, or dark ones over something dark.
        let glare = if picture.dark {
            grey - 120.0
        } else {
            135.0 - grey
        };
        let more = if style.words {
            glare.max(0.0) / 135.0 * 0.5
        } else {
            0.0
        };
        let share = (share + more).min(0.8);
        *pixel = std::array::from_fn(|k| {
            let lifted = (grey + (colour[k] - grey) * 1.3).clamp(0.0, 255.0);
            (lifted + (tint[k] - lifted) * share) as u8
        });
    }
}

/// The glass, bent: each pixel near the edge looks further out than where it is. With it the
/// sheen and the lit edge, which the plain glass under it would have shown.
pub fn paint(
    canvas: &mut Pixmap,
    picture: &Picture,
    origin: POINT,
    bar: &Bar,
    style: Style,
    scale: f32,
) {
    let room = [f32::INFINITY; 4];
    paint_within(canvas, picture, origin, bar, style, scale, room);
}

/// As `paint`, with the edge looking no further out than `room` on the left, top, right and
/// bottom.
fn paint_within(
    canvas: &mut Pixmap,
    picture: &Picture,
    origin: POINT,
    bar: &Bar,
    style: Style,
    scale: f32,
    room: [f32; 4],
) {
    if picture.outdated() || !picture.holds(origin, bar) {
        return;
    }
    let (sheen, rim) = if picture.dark {
        (60.0, [220.0, 70.0, 20.0, 185.0])
    } else {
        (76.0, [245.0, 95.0, 25.0, 220.0])
    };
    let (reach, push) = (style.reach * scale, style.push * scale);
    let [left, top, right, bottom] = room.map(|gap| push.min(gap));
    let (hw, hh) = (bar.width / 2.0, bar.height / 2.0);
    let (cx, cy) = (bar.left + hw, bar.top + hh);
    let radius = bar.radius.min(hw).min(hh);
    let sheen_depth = (bar.height * 0.22).min(32.0);
    // The flat middle, where there's nothing to work out: most of a large panel.
    let inset = reach.max(8.0).max(radius);
    let above = if style.lit {
        inset.max(sheen_depth)
    } else {
        inset
    };
    let flat_x = bar.left + inset..bar.left + bar.width - inset;
    let flat_y = bar.top + above..bar.top + bar.height - inset;
    let columns = canvas.width() as usize;
    let xs = (bar.left.floor().max(0.0) as usize)..((bar.left + bar.width).ceil() as usize);
    let ys = (bar.top.floor().max(0.0) as usize)..((bar.top + bar.height).ceil() as usize);
    let (xs, ys) = (
        xs.start..xs.end.min(columns),
        ys.start..ys.end.min(canvas.height() as usize),
    );
    let pixels = canvas.pixels_mut();
    // A picture's shrink is a power of two.
    let shift = picture.shrink.trailing_zeros();
    for y in ys {
        let py = y as f32 + 0.5;
        let row = picture.row(origin.y + y as i32);
        for x in xs.clone() {
            let px = x as f32 + 0.5;
            if flat_x.contains(&px) && flat_y.contains(&py) {
                let under = pixels[y * columns + x];
                let column = (origin.x + x as i32 - picture.area.left).max(0) as usize >> shift;
                let colour = row[column.min(row.len() - 1)];
                let room = 255 - u32::from(under.alpha());
                let add =
                    |was: u8, new: u8| (u32::from(was) + (u32::from(new) * room + 127) / 255) as u8;
                if let Some(pixel) = PremultipliedColorU8::from_rgba(
                    add(under.red(), colour[0]),
                    add(under.green(), colour[1]),
                    add(under.blue(), colour[2]),
                    255,
                ) {
                    pixels[y * columns + x] = pixel;
                }
                continue;
            }
            // How far outside the rounded shape this pixel is; inside is below zero.
            let dx = (px - cx).abs() - (hw - radius);
            let dy = (py - cy).abs() - (hh - radius);
            let outside = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt();
            let distance = outside + dx.max(dy).min(0.0) - radius;
            let cover = (0.5 - distance).clamp(0.0, 1.0);
            let under = pixels[y * columns + x];
            if cover <= 0.0 || under.alpha() == 255 {
                continue;
            }
            // The way out from the edge here.
            let (mut nx, mut ny) = if dx > 0.0 && dy > 0.0 {
                let length = dx.hypot(dy);
                (dx / length, dy / length)
            } else if dx > dy {
                (1.0, 0.0)
            } else {
                (0.0, 1.0)
            };
            nx *= (px - cx).signum();
            ny *= (py - cy).signum();
            let depth = (-distance).max(0.0);
            let bend = (1.0 - depth / reach).max(0.0).powi(3);
            let (across, down) = (
                if nx < 0.0 { left } else { right },
                if ny < 0.0 { top } else { bottom },
            );
            let mut colour = picture.sample(
                origin.x as f32 + px + nx * bend * across,
                origin.y as f32 + py + ny * bend * down,
            );
            let mut light = 0.0;
            if style.lit {
                light = (1.0 - (py - bar.top) / sheen_depth).max(0.0) * sheen;
            }
            if style.lit && depth < 8.0 {
                // Bright at the top left and bottom right, faint between.
                let across = ((px - bar.left) / bar.width + (py - bar.top) / bar.height) / 2.0;
                let lit = if across < 0.35 {
                    rim[0] + (rim[1] - rim[0]) * across / 0.35
                } else if across < 0.65 {
                    rim[1] + (rim[2] - rim[1]) * (across - 0.35) / 0.3
                } else {
                    rim[2] + (rim[3] - rim[2]) * (across - 0.65) / 0.35
                };
                let share = match depth {
                    d if d < 1.3 => 1.0,
                    d if d < 3.0 => 0.34,
                    d if d < 5.0 => 0.16,
                    _ => 0.07,
                };
                light = f32::max(light, lit * share);
            }
            for c in &mut colour {
                *c += (255.0 - *c) * light / 255.0;
            }
            // Behind what's there already: the icons, words and lines stay on top.
            let room = 1.0 - f32::from(under.alpha()) / 255.0;
            let alpha = (f32::from(under.alpha()) + 255.0 * cover * room).round() as u8;
            let add = |was: u8, new: f32| {
                ((f32::from(was) + new * cover * room).round() as u8).min(alpha)
            };
            if let Some(pixel) = PremultipliedColorU8::from_rgba(
                add(under.red(), colour[0]),
                add(under.green(), colour[1]),
                add(under.blue(), colour[2]),
                alpha,
            ) {
                pixels[y * columns + x] = pixel;
            }
        }
    }
}

/// Further than any edge looks out.
const FAR: i32 = 200;

/// The apps' windows over and round a bar.
struct Around {
    /// One lies over it.
    over: bool,
    /// How far the nearest is on its left, top, right and bottom.
    room: [i32; 4],
}

/// Takes `window` into account for `bar`.
fn note_window(around: &mut Around, bar: RECT, window: RECT) {
    let across = window.left < bar.right && window.right > bar.left;
    let down = window.top < bar.bottom && window.bottom > bar.top;
    around.over |= across && down;
    let gaps = [
        (down, bar.left - window.right),
        (across, bar.top - window.bottom),
        (down, window.left - bar.right),
        (across, window.top - bar.bottom),
    ];
    for (room, (beside, gap)) in around.room.iter_mut().zip(gaps) {
        if beside && gap >= 0 {
            *room = gap.min(*room);
        }
    }
}

fn around(bar: RECT) -> Around {
    struct Search {
        bar: RECT,
        around: Around,
    }
    unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let search = unsafe { &mut *(lparam.0 as *mut Search) };
        let through =
            unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32 & WS_EX_TRANSPARENT.0 != 0;
        if through
            || !crate::running::is_taskbar_window(hwnd)
            || crate::running::is_minimized(hwnd)
            || (crate::running::is_own(hwnd)
                // Limani's own windows that are used as apps are.
                && !matches!(
                    crate::running::class_name(hwnd).as_str(),
                    "LimaniSettings" | "LimaniQuickLook"
                ))
        {
            return true.into();
        }
        // The window as it looks, without the unseen border it's resized by.
        let mut area = RECT::default();
        let framed = unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                (&raw mut area).cast(),
                size_of::<RECT>() as u32,
            )
        };
        if framed.is_err() && unsafe { GetWindowRect(hwnd, &mut area) }.is_err() {
            return true.into();
        }
        note_window(&mut search.around, search.bar, area);
        // One over the bar settles it.
        (!search.around.over).into()
    }
    let mut search = Search {
        bar,
        around: Around {
            over: false,
            room: [FAR; 4],
        },
    };
    unsafe {
        // An error here only says the search was stopped.
        let _ = EnumWindows(Some(each), LPARAM((&raw mut search) as isize));
    }
    search.around
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::LRESULT;

    #[test]
    fn only_a_window_over_the_bar_makes_it_solid() {
        let mut lens = Lens::new(DOCK);
        lens.note(false, true);
        assert!(
            lens.covered && !lens.window_over,
            "a minimizing window keeps the glass"
        );
        assert!(
            lens.note(true, false),
            "a window arriving needs drawing again"
        );
        assert!(lens.window_over);
        assert!(lens.note(false, false));
        assert!(!lens.covered && !lens.window_over);
    }

    #[test]
    fn a_window_near_the_bar_is_measured_on_its_side() {
        let bar = rect(100, 100, 300, 160);
        let mut around = Around {
            over: false,
            room: [FAR; 4],
        };
        note_window(&mut around, bar, rect(0, 0, 400, 90));
        note_window(&mut around, bar, rect(310, 120, 400, 400));
        // Diagonally off a corner, it's beside no edge.
        note_window(&mut around, bar, rect(0, 0, 100, 100));
        assert!(!around.over);
        assert_eq!(around.room, [FAR, 10, 10, FAR]);
        note_window(&mut around, bar, rect(0, 0, 150, 120));
        assert!(around.over);
    }

    #[test]
    fn the_edge_looks_no_further_than_a_window_beside_it() {
        let picture = gradient(rect(0, 0, 250, 136));
        let draw = |room| {
            let mut canvas = Pixmap::new(240, 100).unwrap();
            let origin = POINT::default();
            paint_within(&mut canvas, &picture, origin, &BAR, DOCK, 1.0, room);
            canvas.pixel(48, 68).unwrap().red()
        };
        assert!(draw([f32::INFINITY; 4]) < 44);
        assert!(draw([0.0; 4]).abs_diff(48) <= 1);
    }

    #[test]
    fn a_menu_bar_partway_through_its_slide_is_still_bent() {
        let mut canvas = Pixmap::new(200, 28).unwrap();
        let picture = gradient(rect(-40, -40, 240, 68));
        let bar = Bar {
            left: -40.0,
            top: -40.0,
            width: 280.0,
            height: 68.0,
            radius: 0.0,
        };
        let origin = POINT { x: 0, y: -14 };
        paint(&mut canvas, &picture, origin, &bar, MENU_BAR, 1.0);
        assert_eq!(canvas.pixel(100, 20).unwrap().alpha(), 255);
    }

    #[test]
    fn one_bar_being_due_takes_the_others_along() {
        let tick = |due| Tick {
            area: rect(0, 0, 8, 8),
            dark: true,
            due,
        };
        let (mut dock, mut menu) = (Lens::new(DOCK), Lens::new(MENU_BAR));
        let neither = due_together([(&mut dock, tick(false)), (&mut menu, tick(false))]);
        assert!(neither.is_empty());
        let both = due_together([(&mut dock, tick(true)), (&mut menu, tick(false))]);
        assert_eq!(both.len(), 2);
        // Neither is asked again while its answer is on the way.
        assert!(due_together([(&mut dock, tick(true)), (&mut menu, tick(true))]).is_empty());
        // One with a window over it is left out, and can't bring the other.
        dock.stop();
        menu.stop();
        dock.note(true, false);
        assert!(due_together([(&mut dock, tick(true)), (&mut menu, tick(false))]).is_empty());
        let one = due_together([(&mut dock, tick(true)), (&mut menu, tick(true))]);
        assert_eq!(one.len(), 1);
    }

    #[test]
    fn brightness_leaves_the_margin_out() {
        let area = rect(0, 0, 100, 100);
        let pixels: Vec<_> = (0..100 * 100)
            .map(|i| {
                let inside = (40..60).contains(&(i % 100)) && (40..60).contains(&(i / 100));
                if inside { [200; 3] } else { [0; 3] }
            })
            .collect();
        assert!((light_inside(&pixels, area) - 200.0).abs() < 1.0);
    }

    /// A picture whose red grows to the right and green downwards.
    fn gradient(area: RECT) -> Picture {
        let pixels = (area.top..area.bottom)
            .flat_map(|y| (area.left..area.right).map(move |x| [x as u8, y as u8, 0]))
            .collect();
        Picture {
            area,
            dark: crate::theme::dark(),
            tinted: false,
            shrink: 1,
            pixels,
            light: 0.0,
        }
    }

    const BAR: Bar = Bar {
        left: 40.0,
        top: 40.0,
        width: 160.0,
        height: 56.0,
        radius: 18.0,
    };

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn the_middle_is_straight_and_the_edge_looks_further_out() {
        let mut canvas = Pixmap::new(240, 100).unwrap();
        let picture = gradient(rect(0, 0, 250, 136));
        paint(&mut canvas, &picture, POINT::default(), &BAR, DOCK, 1.0);
        let at = |x: u32, y: u32| canvas.pixel(x, y).unwrap();
        // Deep inside, below the sheen, a pixel shows what's right behind it.
        assert!(at(120, 70).red().abs_diff(120) <= 1);
        assert!(at(120, 70).green().abs_diff(70) <= 1);
        // At the left edge it shows what's further left, past the sheen and out of the rim.
        assert!(at(48, 68).red() < 44, "{}", at(48, 68).red());
        // Outside the bar nothing is drawn.
        assert_eq!(at(20, 68).alpha(), 0);
        assert_eq!(at(41, 41).alpha(), 0);
    }

    #[test]
    fn a_bar_past_the_screen_on_three_sides_bends_only_at_the_fourth() {
        let mut canvas = Pixmap::new(200, 28).unwrap();
        let picture = gradient(rect(-40, -40, 240, 68));
        let bar = Bar {
            left: -40.0,
            top: -40.0,
            width: 280.0,
            height: 68.0,
            radius: 0.0,
        };
        paint(&mut canvas, &picture, POINT::default(), &bar, MENU_BAR, 1.0);
        let at = |x: u32, y: u32| canvas.pixel(x, y).unwrap();
        // Near the left end of the screen nothing is bent sideways.
        assert!(at(2, 10).red().abs_diff(2) <= 1);
        assert!(at(2, 10).green().abs_diff(10) <= 1);
        // The lower edge looks further down.
        assert!(at(100, 26).green() > 36, "{}", at(100, 26).green());
    }

    #[test]
    fn a_half_size_picture_stands_where_the_screen_was() {
        let mut picture = gradient(rect(0, 0, 250, 136));
        halve(&mut picture);
        assert_eq!((picture.width(), picture.height()), (125, 68));
        assert!(picture.row(70)[60][0].abs_diff(120) <= 1);
        let mut canvas = Pixmap::new(240, 100).unwrap();
        paint(&mut canvas, &picture, POINT::default(), &BAR, DOCK, 1.0);
        let middle = canvas.pixel(120, 70).unwrap();
        assert!(middle.red().abs_diff(120) <= 2 && middle.green().abs_diff(70) <= 2);
    }

    #[test]
    fn what_is_on_the_canvas_stays_on_top() {
        let mut canvas = Pixmap::new(240, 100).unwrap();
        canvas.pixels_mut()[70 * 240 + 120] =
            PremultipliedColorU8::from_rgba(0, 0, 255, 255).unwrap();
        let picture = gradient(rect(0, 0, 250, 250));
        paint(&mut canvas, &picture, POINT::default(), &BAR, DOCK, 1.0);
        assert_eq!(canvas.pixel(120, 70).unwrap().blue(), 255);
    }

    #[test]
    fn a_blur_keeps_a_flat_colour_and_spreads_a_dot() {
        let mut from = vec![[100u8; 3]; 49];
        let mut to = from.clone();
        blur_pass(&from, &mut to, 7, 7, 2, true);
        assert_eq!(to, from);
        from[24] = [255; 3];
        blur_pass(&from, &mut to, 7, 7, 1, false);
        assert_eq!(to[24], to[17]);
        assert!(to[17][0] > 100 && to[10][0] == 100);
    }

    #[test]
    fn a_wallpaper_is_bent_once_two_looks_agree_and_not_while_it_moves() {
        let area = rect(0, 0, 8, 8);
        let now = Instant::now();
        let mut lens = Lens::new(DOCK);
        assert!(!lens.take(Some(gradient(area)), now));
        assert_eq!(lens.wait, CONFIRM);
        assert!(lens.take(Some(gradient(area)), now));
        assert!(lens.still);
        assert_eq!(lens.wait, STILL);
        // It changes: looked at again soon, then less and less often while it keeps changing.
        let other = |shade: u8| {
            let mut picture = gradient(area);
            picture.pixels.fill([shade; 3]);
            Some(picture)
        };
        assert!(lens.take(other(50), now));
        assert!(!lens.still);
        assert_eq!(lens.wait, CONFIRM);
        lens.take(other(100), now);
        assert_eq!(lens.wait, CONFIRM * 2);
        for shade in [150, 200, 250, 20] {
            lens.take(other(shade), now);
        }
        assert_eq!(lens.wait, MOVING);
    }

    /// A window of one of the passing classes is left out of the next panel's picture.
    #[test]
    #[ignore = "shows a small red square for a moment"]
    fn another_panel_is_left_out_of_the_picture() {
        use windows::Win32::UI::WindowsAndMessaging::{
            DestroyWindow, SW_SHOWNOACTIVATE, ShowWindow, WS_EX_LAYERED, WS_EX_NOACTIVATE,
            WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
        };
        crate::win::register(crate::win::bare_class(w!("LimaniSpotlight"), plain));
        let hwnd = crate::win::popup(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            w!("LimaniSpotlight"),
            w!("Limani"),
        )
        .unwrap();
        let mut red = Pixmap::new(80, 80).unwrap();
        red.fill(tiny_skia::Color::from_rgba8(255, 0, 0, 255));
        let surface = crate::surface::Surface::new(80, 80).unwrap();
        surface.present(hwnd, &red, POINT { x: 4, y: 40 });
        let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
        std::thread::sleep(Duration::from_millis(200));
        let middle = rect(24, 60, 64, 100);
        let with_it = without(Vec::new(), || screen(middle, DOCK)).unwrap();
        let without_it = behind(middle, DOCK).unwrap();
        let again = without(Vec::new(), || screen(middle, DOCK)).unwrap();
        let _ = unsafe { DestroyWindow(hwnd) };
        let red = |picture: &Picture| {
            let [r, g, _] = picture.row(80)[20];
            r > 200 && g < 60
        };
        assert!(red(&with_it), "the square should be on the screen");
        assert!(!red(&without_it), "it should be left out");
        assert!(red(&again), "and it's still there afterwards");
    }

    unsafe extern "system" fn plain(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        unsafe { windows::Win32::UI::WindowsAndMessaging::DefWindowProcW(h, m, w, l) }
    }

    /// Reads this desktop's wallpaper behind the Dock and the screen where Control Center
    /// opens, times both, and saves the bent glass over the wallpaper.
    #[test]
    #[ignore = "reads this PC's screen; writes lens.png to the temp folder"]
    fn on_this_desktop() {
        unsafe {
            use windows::Win32::UI::HiDpi::{
                DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
            };
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        let dock = unsafe { FindWindowW(w!("LimaniDock"), None) }.unwrap();
        let mut window = RECT::default();
        unsafe { GetWindowRect(dock, &mut window) }.unwrap();
        let area = widened(window);
        let from = Instant::now();
        let picture = read(&[(area, DOCK, true)])
            .pop()
            .flatten()
            .expect("the desktop can't be read");
        println!("Dock {window:?}, read and softened in {:?}", from.elapsed());
        let from = Instant::now();
        behind(rect(1540, -12, 1960, 1080), TILE).expect("the screen can't be read");
        println!("Control Center's picture taken in {:?}", from.elapsed());
        let from = Instant::now();
        read(&[(rect(-40, -40, 1960, 68), MENU_BAR, true)])[0]
            .as_ref()
            .unwrap();
        println!("menu bar read and softened in {:?}", from.elapsed());
        let (w, h) = (
            (window.right - window.left) as u32,
            (window.bottom - window.top) as u32,
        );
        let bar = Bar {
            left: 20.5,
            top: h as f32 - 70.0,
            width: w as f32 - 41.0,
            height: 60.0,
            radius: 18.0,
        };
        let origin = POINT {
            x: window.left,
            y: window.top,
        };
        let mut canvas = Pixmap::new(w, h).unwrap();
        let from = Instant::now();
        for _ in 0..100 {
            canvas.fill(tiny_skia::Color::TRANSPARENT);
            paint(&mut canvas, &picture, origin, &bar, DOCK, 1.0);
        }
        println!("a frame takes {:?}", from.elapsed() / 100);
        // A panel the size of Apps: taking its picture, and drawing it.
        let panel = Bar {
            left: 40.0,
            top: 40.0,
            width: 900.0,
            height: 700.0,
            radius: 26.0,
        };
        let from = Instant::now();
        let big = behind(rect(470, 110, 1450, 890), PANEL).unwrap();
        println!("a large panel's picture taken in {:?}", from.elapsed());
        let mut large = Pixmap::new(980, 780).unwrap();
        let from = Instant::now();
        for _ in 0..20 {
            large.fill(tiny_skia::Color::TRANSPARENT);
            paint(
                &mut large,
                &big,
                POINT { x: 470, y: 110 },
                &panel,
                PANEL,
                1.0,
            );
        }
        println!("a large panel's frame takes {:?}", from.elapsed() / 20);
        // The wallpaper as it is, with the bar over it.
        let mut shot = Pixmap::new(picture.width() as u32, picture.height() as u32).unwrap();
        let wallpaper = read(&[(area, DOCK, true)]).pop().flatten().unwrap();
        for (out, [r, g, b]) in shot.pixels_mut().iter_mut().zip(&wallpaper.pixels) {
            *out = PremultipliedColorU8::from_rgba(*r, *g, *b, 255).unwrap();
        }
        crate::render::blit(&mut shot, &canvas, MARGIN as f32, MARGIN as f32, 1.0);
        shot.save_png(std::env::temp_dir().join("lens.png"))
            .unwrap();
        // Many reads in a row: nothing of Windows' is kept.
        let used = || unsafe {
            use windows::Win32::System::Threading::{
                GR_GDIOBJECTS, GetCurrentProcess, GetGuiResources,
            };
            GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS)
        };
        let before = used();
        for _ in 0..50 {
            let _ = read(&[(area, DOCK, true)]);
            let _ = behind(rect(1540, -12, 1960, 400), TILE);
        }
        println!("GDI objects before 100 reads {before}, after {}", used());
    }
}
