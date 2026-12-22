//! The Buddy: a small pixel character that lives on top of the Dock. Its pictures are drawn
//! once into a sheet built into the exe: a row of faces for each character (neutral, blink,
//! smile, happy, sleepy), which it swaps as it blinks, smiles, hops and naps. It rests, walks
//! along the bar and back, and reacts when the pointer comes over it or clicks it. It leaves
//! while the pointer is in the Dock and comes back, with a hop, once the Dock is left alone.
//! Nothing is kept in memory while it is off. Its window is left out of screenshots and takes
//! the pointer only where the picture isn't see-through.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::time::{Duration, Instant};

use tiny_skia::{FilterQuality, IntRect, Pixmap, PixmapPaint, Transform};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, HWND_TOPMOST, MA_NOACTIVATE, PostMessageW, SW_HIDE, SW_SHOWNOACTIVATE,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowDisplayAffinity, SetWindowPos,
    ShowWindow, WDA_EXCLUDEFROMCAPTURE, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE,
};

use crate::surface::Surface;

/// The characters on the sheet, top to bottom.
pub const NAMES: [&str; 13] = [
    "knight", "wizard", "santa", "elf", "gull", "cat", "turtle", "shiba", "bunny", "penguin",
    "ghost", "frog", "octopus",
];
mod art;

/// What its window tells the Dock, in the message's `wparam`.
pub const WM_BUDDY: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 24;
pub const HOVER: usize = 1;
pub const CLICK: usize = 2;
/// A new frame of the screen is due: see `pump`.
pub const FRAME: usize = 3;
/// The Dock's window, which the Buddy's window tells about the pointer.
static DOCK: AtomicIsize = AtomicIsize::new(0);
/// The Buddy's window is being tracked for the pointer leaving it.
static TRACKING: AtomicIsize = AtomicIsize::new(0);

/// The pictures on each row of the sheet, left to right: five faces, then the four steps of a walk.
const FACES: u32 = 9;
const NEUTRAL: u32 = 0;
const BLINK: u32 = 1;
const SMILE: u32 = 2;
const HAPPY: u32 = 3;
const SLEEPY: u32 = 4;
/// The first of the four walking pictures.
const WALK: u32 = 5;
const STEPS: u128 = 4;

const BLINK_FOR: Duration = Duration::from_millis(160);
const SMILE_FOR: Duration = Duration::from_millis(1000);
const HOP_FOR: Duration = Duration::from_millis(380);
const SLEEP_FOR: Duration = Duration::from_millis(3000);
/// How long after the Dock is left alone it comes back.
const COMES_BACK_AFTER: Duration = Duration::from_millis(1200);
/// How often it goes to the menu bar, and how soon the first time.
const TRIP_EVERY: Duration = Duration::from_secs(90);
const FIRST_TRIP: Duration = Duration::from_secs(20);
/// The characters seen from the side: they face the way they walk.
const SIDE_VIEW: [&str; 2] = ["gull", "turtle"];
/// Seen from the front at rest, but from the side while walking: only their walking pictures turn.
const SIDE_WALK: [&str; 4] = ["cat", "shiba", "bunny", "frog"];
/// A hover reacts at most this often.
const HOVER_AGAIN: Duration = Duration::from_millis(1500);
/// How fast it walks, in logical pixels a second.
const SPEED: f32 = 90.0;
/// How far it strolls along the menu bar, in logical pixels.
const BAR_WALK: f32 = 320.0;
/// How high a hop goes, in the art's own pixels.
const HOP_HIGH: f32 = 4.0;
/// The characters that hover: they never touch the Dock, and drift up and down as they stay.
const FLOATERS: [&str; 1] = ["ghost"];
/// How long one drift up and down takes.
const DRIFT_EVERY: Duration = Duration::from_millis(2600);
/// Each of the four walking pictures lasts this long.
const STEP_EVERY: Duration = Duration::from_millis(125);
/// The pace of its timer. While it moves, the screen's own frames drive it instead (see `pump`).
const WAITING_MS: u32 = 100;
/// Something moves, so a thread tells the Dock at each frame of the screen.
static MOVING: AtomicBool = AtomicBool::new(false);
/// That thread is running, and a frame it told about hasn't been drawn yet.
static PUMPING: AtomicBool = AtomicBool::new(false);
static PENDING: AtomicBool = AtomicBool::new(false);

/// Starts or stops telling the Dock at every frame of the screen, so that a walk moves at the
/// pace the screen shows it, not at the pace of a timer, which Windows runs in steps of 15 ms.
fn pump(moving: bool) {
    MOVING.store(moving, Ordering::Relaxed);
    if moving && !PUMPING.swap(true, Ordering::Relaxed) {
        let _ = std::thread::Builder::new()
            .name("buddy-frames".into())
            .spawn(|| {
                while MOVING.load(Ordering::Relaxed) {
                    // Waits for the screen's next frame.
                    if unsafe { DwmFlush() }.is_err() {
                        std::thread::sleep(Duration::from_millis(16));
                    }
                    if !PENDING.swap(true, Ordering::Relaxed) {
                        let dock = HWND(DOCK.load(Ordering::Relaxed) as *mut _);
                        unsafe {
                            let _ = PostMessageW(Some(dock), WM_BUDDY, WPARAM(FRAME), LPARAM(0));
                        }
                    }
                }
                PUMPING.store(false, Ordering::Relaxed);
            });
    }
}

/// A frame the thread told about has been taken.
pub fn frame_taken() {
    PENDING.store(false, Ordering::Relaxed);
}

/// Where it stands: the stretch of a bar it walks along, from its left end to its right end,
/// and the row its feet are on, on screen; `room` is how tall it may be there.
#[derive(Clone, Copy, PartialEq)]
pub struct Stand {
    pub left: i32,
    pub right: i32,
    pub top: i32,
    pub room: i32,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Poke {
    Hover,
    Click,
}

#[derive(Clone, Copy, PartialEq)]
enum Spot {
    Left,
    Right,
    Home,
}

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Rest(Duration),
    Blink,
    Smile,
    Hop(u32),
    Walk(Spot),
    Sleep,
    /// Leaves the Dock for the menu bar, if it is time and the bar has room.
    Trip,
    /// Leaves the menu bar for the Dock.
    Back,
}

/// A round of about half a minute on the Dock, as Muelle's companion does one: it waits, walks to
/// the left end and across to the right end, then home, blinks, smiles, hops and naps.
fn round() -> VecDeque<Act> {
    let secs = Duration::from_secs_f32;
    VecDeque::from([
        Act::Rest(secs(1.2)),
        Act::Walk(Spot::Left),
        Act::Smile,
        Act::Rest(secs(1.0)),
        Act::Hop(1),
        Act::Rest(secs(1.0)),
        Act::Walk(Spot::Right),
        Act::Rest(secs(1.2)),
        Act::Blink,
        Act::Rest(secs(1.0)),
        Act::Walk(Spot::Home),
        Act::Rest(secs(1.5)),
        Act::Sleep,
        Act::Rest(secs(1.0)),
        Act::Hop(2),
        Act::Rest(secs(1.0)),
        Act::Trip,
    ])
}

/// A visit to the menu bar: across its free stretch and back, then home to the Dock.
fn bar_round() -> VecDeque<Act> {
    let secs = Duration::from_secs_f32;
    VecDeque::from([
        Act::Rest(secs(0.5)),
        Act::Walk(Spot::Right),
        Act::Smile,
        Act::Rest(secs(0.8)),
        Act::Blink,
        Act::Rest(secs(0.6)),
        Act::Walk(Spot::Left),
        Act::Rest(secs(0.5)),
        Act::Hop(1),
        Act::Back,
    ])
}

/// The ends of its walk and its resting place, in pixels from the stretch's left end.
#[derive(Clone, Copy)]
struct Walkway {
    right: f32,
    home: f32,
}

pub struct Buddy {
    hwnd: HWND,
    sheet: Option<Pixmap>,
    picture: Option<(Pixmap, Surface)>,
    /// Which character, face, size, way round and crop the picture is of.
    drawn: Option<(usize, u32, u32, bool, u32)>,
    shown_at: Option<POINT>,
    script: VecDeque<Act>,
    act: Act,
    act_since: Instant,
    /// How far it is from the stretch's left end, in screen pixels, and the walk it is on.
    x: f32,
    walk: Option<(f32, f32)>,
    /// Where it was last drawn, which on a walk is between the two ends.
    at: f32,
    facing_left: bool,
    blink_at: Instant,
    blink_until: Instant,
    hover_ok_at: Instant,
    /// Away from where it stands, since when; None while it shows.
    away_since: Option<Instant>,
    /// It is in the menu bar, and when it next goes there.
    on_bar: bool,
    next_trip: Instant,
    timer_ms: u32,
    /// The picture in the window is not the one drawn: it is shown again at its place.
    stale: bool,
    seed: u32,
    born: Instant,
    /// The character shown floats (see `FLOATERS`).
    floats: bool,
}

impl Buddy {
    pub fn new(hwnd: HWND, dock: HWND) -> Self {
        DOCK.store(dock.0 as isize, Ordering::Relaxed);
        unsafe {
            let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        }
        let now = Instant::now();
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos())
            | 0x9E37_79B9;
        Self {
            hwnd,
            sheet: None,
            picture: None,
            drawn: None,
            shown_at: None,
            script: VecDeque::new(),
            act: Act::Rest(Duration::from_millis(600)),
            act_since: now,
            x: f32::NAN,
            walk: None,
            at: 0.0,
            facing_left: false,
            blink_at: now + Duration::from_millis(2500),
            blink_until: now,
            hover_ok_at: now,
            away_since: Some(now),
            on_bar: false,
            next_trip: now + FIRST_TRIP,
            timer_ms: WAITING_MS,
            stale: true,
            seed,
            born: now,
            floats: false,
        }
    }

    /// A number from `low` up to `high`.
    fn between(&mut self, low: u64, high: u64) -> u64 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        low + u64::from(self.seed) % (high - low).max(1)
    }

    /// The pointer came over it or clicked it.
    pub fn poke(&mut self, poke: Poke) {
        let now = Instant::now();
        if self.away_since.is_some() {
            return;
        }
        match poke {
            Poke::Hover => {
                // Only while it stands still, and not again at once.
                if now < self.hover_ok_at || self.walk.is_some() {
                    return;
                }
                self.hover_ok_at = now + HOVER_AGAIN;
                self.script.push_front(Act::Hop(1));
                self.begin(Act::Smile, now, None);
            }
            Poke::Click => {
                self.hover_ok_at = now + HOVER_AGAIN;
                // Clicked on a walk, it stops and hops where it is.
                if self.walk.take().is_some() {
                    self.x = self.at;
                }
                self.begin(Act::Hop(2), now, None);
            }
        }
    }

    fn begin(&mut self, act: Act, now: Instant, way: Option<Walkway>) {
        self.act = act;
        self.act_since = now;
        self.walk = match (act, way) {
            (Act::Walk(spot), Some(way)) => {
                let to = match spot {
                    Spot::Left => 0.0,
                    Spot::Right => way.right,
                    Spot::Home => way.home,
                };
                let from = if self.x.is_nan() { to } else { self.x };
                Some((from, to))
            }
            _ => None,
        };
    }

    /// How long the act it is on takes, with `speed` screen pixels a second for a walk.
    fn lasts(&self, speed: f32) -> Duration {
        match self.act {
            Act::Rest(d) => d,
            Act::Blink => BLINK_FOR,
            Act::Smile => SMILE_FOR,
            Act::Hop(n) => HOP_FOR * n,
            Act::Sleep => SLEEP_FOR,
            Act::Trip | Act::Back => Duration::ZERO,
            Act::Walk(_) => self.walk.map_or(Duration::ZERO, |(from, to)| {
                Duration::from_secs_f32((to - from).abs() / speed)
            }),
        }
    }

    /// Shows character number `character` (1 to the number of characters; 0 is off) standing
    /// on the Dock's `stand`, or in the menu bar's `bar` stretch on its visits there. It
    /// leaves while there is nowhere to stand or the Dock isn't `calm`. Returns the pace the
    /// Dock's timer should now keep, if that changed.
    pub fn update(
        &mut self,
        character: usize,
        stand: Option<Stand>,
        bar: Option<Stand>,
        calm: bool,
        scale: f32,
    ) -> Option<u32> {
        let index = match character.checked_sub(1) {
            Some(i) if i < NAMES.len() => i,
            _ => {
                self.clear();
                return self.pace(WAITING_MS);
            }
        };
        self.floats = FLOATERS.contains(&NAMES[index]);
        let now = Instant::now();
        // With the Dock out of sight and a visit due, it goes to the menu bar on its own. It
        // comes back to the Dock at once if the bar can't have it any more.
        if !self.on_bar && stand.is_none() && bar.is_some() && now >= self.next_trip {
            self.enter_bar(now);
        }
        if self.on_bar && bar.is_none() {
            self.leave_bar(now);
        }
        let place = if self.on_bar {
            bar
        } else {
            stand.filter(|_| calm)
        };
        let Some(stand) = place else {
            self.hide();
            self.away_since = Some(now);
            return self.pace(WAITING_MS);
        };
        self.load();
        let sheet = self.sheet.as_ref()?;
        let (width, height) = (sheet.width() / FACES, sheet.height() / NAMES.len() as u32);
        // Where its feet are in its frame, so it fits the room it has.
        let top_row = self.top_row(index, width, height);
        let figure = height - top_row;
        let dock_px = (2.0 * scale).round().max(1.0) as u32;
        // In the Dock every art pixel is a whole number of screen pixels. In the bar the figure is
        // scaled to fit the room under the screen's top edge, smaller than one pixel if it must.
        let (size, crop) = if self.on_bar {
            let fit = stand.room.max(0) as f32 / figure as f32;
            let size = if fit >= 1.0 {
                fit.floor().min(dock_px as f32)
            } else {
                fit.max(0.4)
            };
            (size, top_row)
        } else {
            (dock_px as f32, 0)
        };
        let px = size.to_bits();
        let body = width as f32 * size;
        let mut right = (((stand.right - stand.left) as f32) - body).max(0.0);
        if self.on_bar {
            // A visit to the bar is a short stroll, not the whole width of the screen.
            right = right.min(BAR_WALK * scale);
        }
        // A stretch hardly wider than it is (the top of a Dock down a side of the screen) is
        // somewhere to sit, not to walk: it stays in the middle of it.
        let mut stand = stand;
        let span = (stand.right - stand.left) as f32;
        if !self.on_bar && span < body * 1.5 {
            stand.left += ((span - body) / 2.0).round() as i32;
            right = 0.0;
        }
        let way = Walkway {
            right,
            home: if self.on_bar { 0.0 } else { right * 0.72 },
        };
        if let Some(since) = self.away_since {
            if now.duration_since(since) < COMES_BACK_AFTER {
                return self.pace(WAITING_MS);
            }
            // Back with a hop, at its resting place.
            self.away_since = None;
            self.x = way.home;
            self.script = if self.on_bar { bar_round() } else { round() };
            self.begin(Act::Hop(1), now, Some(way));
        }
        self.x = if self.x.is_nan() {
            way.home
        } else {
            self.x.clamp(0.0, way.right)
        };
        // On to the next act when this one is over.
        let speed = SPEED * scale;
        for _ in 0..4 {
            if now.duration_since(self.act_since) < self.lasts(speed) {
                break;
            }
            if let (Act::Walk(_), Some((_, to))) = (self.act, self.walk) {
                self.x = to;
            }
            match self.act {
                Act::Trip if bar.is_some() && now >= self.next_trip => {
                    self.enter_bar(now);
                    return self.pace(WAITING_MS);
                }
                Act::Back => {
                    self.leave_bar(now);
                    return self.pace(WAITING_MS);
                }
                _ => {}
            }
            let next = match self.script.pop_front() {
                Some(act) => act,
                None => {
                    self.script = if self.on_bar { bar_round() } else { round() };
                    self.script.pop_front().unwrap_or(Act::Blink)
                }
            };
            self.begin(next, now, Some(way));
        }
        let since = now.duration_since(self.act_since);
        // Where it is on its walk, and which way it faces.
        let mut at = self.x;
        if let (Act::Walk(_), Some((from, to))) = (self.act, self.walk) {
            let whole = self.lasts(speed).as_secs_f32().max(0.001);
            at = from + (to - from) * (since.as_secs_f32() / whole).min(1.0);
            self.facing_left = to < from;
        }
        self.at = at;
        // The face, and how far its hops and steps lift it, in the art's pixels.
        let resting = matches!(self.act, Act::Rest(_));
        if resting && now >= self.blink_at {
            self.blink_until = now + BLINK_FOR;
            self.blink_at = now + Duration::from_millis(self.between(2000, 5000));
        }
        let (face, lift) = match self.act {
            Act::Rest(_) if now < self.blink_until => (BLINK, 0.0),
            Act::Rest(_) | Act::Trip | Act::Back => (NEUTRAL, 0.0),
            Act::Blink => (BLINK, 0.0),
            Act::Smile => (SMILE, 0.0),
            Act::Sleep => (SLEEPY, 0.0),
            Act::Hop(_) => {
                let t = since.as_secs_f32() / HOP_FOR.as_secs_f32();
                let high = if self.on_bar { 1.0 } else { HOP_HIGH };
                (HAPPY, (t.fract() * std::f32::consts::PI).sin() * high)
            }
            // A floater glides: it keeps its resting picture and just slides along.
            Act::Walk(_) if FLOATERS.contains(&NAMES[index]) => (NEUTRAL, 0.0),
            Act::Walk(_) => {
                let step = (since.as_millis() / STEP_EVERY.as_millis()) % STEPS;
                (WALK + step as u32, 0.0)
            }
        };
        // A floater hangs above the Dock and drifts: 1 to 3 art pixels up (0 to 1 on the bar).
        let lift = if self.floats {
            let t = now.duration_since(self.born).as_secs_f32() / DRIFT_EVERY.as_secs_f32();
            let wave = (t * std::f32::consts::TAU).sin();
            let (base, sway) = if self.on_bar { (0.5, 0.5) } else { (2.0, 1.0) };
            let high = base + sway * wave;
            // While it glides it moves in whole art pixels, so a step is a clean pixel-art
            // beat and not a one-screen-pixel stair that jitters against the slide.
            lift + if matches!(self.act, Act::Walk(_)) {
                high.round()
            } else {
                high
            }
        } else {
            lift
        };
        // The side views look the way they walk; the others look straight out.
        let flip = self.facing_left
            && (SIDE_VIEW.contains(&NAMES[index])
                || (face >= WALK && SIDE_WALK.contains(&NAMES[index])));
        if self.drawn != Some((index, face, px, flip, crop)) {
            self.picture = self.draw(index, face, px, flip, crop);
            self.drawn = Some((index, face, px, flip, crop));
            self.stale = true;
        }
        let Some((pixmap, surface)) = &self.picture else {
            self.hide();
            return self.pace(WAITING_MS);
        };
        let target = POINT {
            x: stand.left + at.round() as i32,
            y: stand.top - pixmap.height() as i32 - (lift * size).round() as i32,
        };
        if self.stale || self.shown_at.is_none() {
            let first = self.shown_at.is_none();
            surface.present(self.hwnd, pixmap, target);
            if first {
                unsafe {
                    let _ = SetWindowPos(
                        self.hwnd,
                        Some(HWND_TOPMOST),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                    let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                }
            }
            self.stale = false;
            self.shown_at = Some(target);
        } else if self.shown_at != Some(target) {
            // Only moved: the picture stays as it is, so nothing is drawn again.
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    None,
                    target.x,
                    target.y,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            self.shown_at = Some(target);
        }
        pump(matches!(self.act, Act::Walk(_) | Act::Hop(_)));
        self.pace(WAITING_MS)
    }

    /// Goes to the menu bar for a round there.
    fn enter_bar(&mut self, now: Instant) {
        self.hide();
        self.on_bar = true;
        self.script = bar_round();
        self.x = f32::NAN;
        self.walk = None;
        self.act = Act::Rest(Duration::ZERO);
        self.act_since = now;
        self.away_since = Some(now - COMES_BACK_AFTER);
    }

    /// Goes back to the Dock, and not to the menu bar again for a while.
    fn leave_bar(&mut self, now: Instant) {
        self.hide();
        self.on_bar = false;
        self.next_trip = now + TRIP_EVERY;
        self.script = round();
        self.x = f32::NAN;
        self.walk = None;
        self.act = Act::Rest(Duration::ZERO);
        self.act_since = now;
        self.away_since = Some(now - COMES_BACK_AFTER);
    }

    /// The first row of character `index` that has a picture in it, over all its faces.
    fn top_row(&self, index: usize, width: u32, height: u32) -> u32 {
        let Some(sheet) = self.sheet.as_ref() else {
            return 0;
        };
        let data = sheet.data();
        let stride = sheet.width() as usize * 4;
        for y in 0..height {
            let row = (index as u32 * height + y) as usize * stride;
            let any = (0..width * FACES)
                .any(|x| data.get(row + x as usize * 4 + 3).is_some_and(|a| *a > 0));
            if any {
                return y;
            }
        }
        0
    }

    /// The pace its timer should keep, if that isn't the one it has.
    fn pace(&mut self, ms: u32) -> Option<u32> {
        (std::mem::replace(&mut self.timer_ms, ms) != ms).then_some(ms)
    }

    fn hide(&mut self) {
        pump(false);
        if self.shown_at.take().is_some() {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
        self.stale = true;
    }

    /// Hides it and lets go of everything it holds.
    fn clear(&mut self) {
        self.hide();
        self.sheet = None;
        self.picture = None;
        self.drawn = None;
        self.script.clear();
        self.walk = None;
        self.on_bar = false;
        self.x = f32::NAN;
        self.away_since = Some(Instant::now());
    }

    fn load(&mut self) {
        if self.sheet.is_none() {
            self.sheet = art::sheet();
        }
    }

    /// Character `index` with face `face`, each of its pixels `size` (the bits of an f32) screen
    /// pixels wide, turned to face left if `flip`, without its top `crop` rows.
    fn draw(
        &mut self,
        index: usize,
        face: u32,
        size: u32,
        flip: bool,
        crop: u32,
    ) -> Option<(Pixmap, Surface)> {
        let size = f32::from_bits(size);
        self.load();
        let sheet = self.sheet.as_ref()?;
        let width = sheet.width() / FACES;
        let height = sheet.height() / NAMES.len() as u32;
        let frame = sheet.clone_rect(IntRect::from_xywh(
            (face * width) as i32,
            (index as u32 * height + crop) as i32,
            width,
            height - crop,
        )?)?;
        let across = (width as f32 * size).round();
        let mut pixmap = Pixmap::new(
            across as u32,
            ((height - crop) as f32 * size).round() as u32,
        )?;
        let turn = if flip {
            Transform::from_row(-size, 0.0, 0.0, size, across, 0.0)
        } else {
            Transform::from_scale(size, size)
        };
        // Whole-number sizes stay crisp; a smaller one is smoothed so that no row of the art vanishes.
        let quality = if size.fract() == 0.0 {
            FilterQuality::Nearest
        } else {
            FilterQuality::Bicubic
        };
        pixmap.draw_pixmap(
            0,
            0,
            frame.as_ref(),
            &PixmapPaint {
                quality,
                ..PixmapPaint::default()
            },
            turn,
            None,
        );
        let surface = Surface::new(pixmap.width(), pixmap.height())?;
        Some((pixmap, surface))
    }
}

/// Character `index`'s neutral face, each of its pixels `px` screen pixels wide, for the
/// picture in Settings.
pub fn portrait(index: usize, px: u32) -> Option<Pixmap> {
    let sheet = art::sheet()?;
    let width = sheet.width() / FACES;
    let height = sheet.height() / NAMES.len() as u32;
    let frame = sheet.clone_rect(IntRect::from_xywh(
        0,
        (index as u32 * height) as i32,
        width,
        height,
    )?)?;
    let mut pixmap = Pixmap::new(width * px, height * px)?;
    pixmap.draw_pixmap(
        0,
        0,
        frame.as_ref(),
        &PixmapPaint {
            quality: FilterQuality::Nearest,
            ..PixmapPaint::default()
        },
        Transform::from_scale(px as f32, px as f32),
        None,
    );
    Some(pixmap)
}

/// The Buddy's window: it takes the pointer where the picture isn't see-through, and tells
/// the Dock when it comes over it or clicks it.
pub unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let tell = |what: usize| {
        let dock = HWND(DOCK.load(Ordering::Relaxed) as *mut _);
        unsafe {
            let _ = PostMessageW(Some(dock), WM_BUDDY, WPARAM(what), LPARAM(0));
        }
    };
    match message {
        // It never takes the focus from the app in front.
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            if TRACKING.swap(hwnd.0 as isize, Ordering::Relaxed) != hwnd.0 as isize {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                unsafe {
                    let _ = TrackMouseEvent(&mut track);
                }
                tell(HOVER);
            }
            LRESULT(0)
        }
        // WM_MOUSELEAVE
        0x02A3 => {
            TRACKING.store(0, Ordering::Relaxed);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            tell(CLICK);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}
