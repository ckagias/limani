//! The Buddy: a small pixel character that lives on top of the Dock. Its pictures are drawn
//! once into a sheet built into the exe: a row of faces for each character (neutral, blink,
//! smile, happy, sleepy), which it swaps as it blinks, smiles, hops and naps. It rests, walks
//! along the bar and back, and reacts when the pointer comes over it or clicks it, and to what
//! the Dock tells it of (`Event`, `Mood`). On the Dock a small picture over its head goes with
//! a reaction: a heart for a click, stars when clicked too much, and so on. It leaves
//! while the pointer is in the Dock and comes back, with a hop, once the Dock is left alone.
//! Nothing is kept in memory while it is off. Its window is left out of screenshots and takes
//! the pointer only where the picture isn't see-through.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::time::{Duration, Instant};

use tiny_skia::{FilterQuality, IntRect, Pixmap, PixmapPaint, Transform};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, HWND_TOPMOST, MA_NOACTIVATE, PostMessageW, SW_HIDE, SW_SHOWNOACTIVATE,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowDisplayAffinity, SetWindowPos,
    ShowWindow, WDA_EXCLUDEFROMCAPTURE, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE,
};

use crate::settings::Accent;
use crate::surface::Surface;
use art::Emote;

/// The characters on the sheet, top to bottom.
pub const NAMES: [&str; 27] = [
    "knight",
    "wizard",
    "santa",
    "elf",
    "gull",
    "cat",
    "turtle",
    "capybara",
    "bunny",
    "penguin",
    "ghost",
    "frog",
    "octopus",
    "dracula",
    "redhood",
    "otter",
    "axolotl",
    "robot",
    "dragon",
    "statue",
    "mimic",
    "cerberus",
    "anglerfish",
    "reaper",
    "diver",
    "raven",
    "headless",
];
mod art;
/// How many of its own pixels wide and high a Buddy's picture is.
pub use art::SIDE;
mod looks;

/// Something a Buddy can wear, in the order of `looks::WORN`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wear {
    Crown,
    Cap,
    Sunglasses,
    Headphones,
    Scarf,
    Bow,
}

impl Wear {
    pub const ALL: [Wear; 6] = [
        Wear::Crown,
        Wear::Cap,
        Wear::Sunglasses,
        Wear::Headphones,
        Wear::Scarf,
        Wear::Bow,
    ];

    /// Its name in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            Wear::Crown => "crown",
            Wear::Cap => "cap",
            Wear::Sunglasses => "sunglasses",
            Wear::Headphones => "headphones",
            Wear::Scarf => "scarf",
            Wear::Bow => "bow",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Wear::Crown => "Crown",
            Wear::Cap => "Cap",
            Wear::Sunglasses => "Sunglasses",
            Wear::Headphones => "Headphones",
            Wear::Scarf => "Scarf",
            Wear::Bow => "Bow",
        }
    }

    pub fn from_key(key: &str) -> Option<Wear> {
        Wear::ALL.into_iter().find(|w| w.key() == key)
    }

    /// Whether character `index` can wear it: one with a hat of its own has no room for another.
    pub fn fits(self, index: usize) -> bool {
        looks::WORN
            .get(index)
            .is_some_and(|worn| worn[self as usize].is_some())
    }
}

/// How the Buddy has been made one's own.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Look {
    /// The colour of its outfit or fur; none is its own.
    pub colour: Option<Accent>,
    pub wear: Option<Wear>,
}

/// The colours it can be given, its own first.
pub const COLOURS: [Option<Accent>; 9] = [
    None,
    Some(Accent::Blue),
    Some(Accent::Purple),
    Some(Accent::Pink),
    Some(Accent::Red),
    Some(Accent::Orange),
    Some(Accent::Yellow),
    Some(Accent::Green),
    Some(Accent::Graphite),
];

/// Character `index`'s nine pictures side by side, in `look`.
fn strip(index: usize, look: Look) -> Option<Pixmap> {
    art::strip(
        index,
        look.colour.and_then(Accent::colour),
        look.wear.map(|wear| wear as usize),
    )
}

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
pub const WALK: u32 = 5;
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
const SIDE_VIEW: [&str; 5] = ["gull", "turtle", "anglerfish", "capybara", "raven"];
/// Seen from the front at rest, but from the side while walking: only their walking pictures turn.
const SIDE_WALK: [&str; 6] = ["cat", "bunny", "frog", "otter", "axolotl", "dragon"];
/// How long the heart of a click or the bolt of the charger shows, and how far a picture over
/// its head rises at most, in the art's pixels.
const HEART_FOR: Duration = Duration::from_millis(1400);
const EMOTE_RISE: u32 = 4;
/// Such a picture's side, the small one it pops up and goes as, and the gap above the head.
const EMOTE_SIDE: u32 = 9;
#[cfg(test)]
const SMALL_SIDE: u32 = 7;
const EMOTE_GAP: u32 = 1;
/// The '!' of a timer that ended, and of an app that wants attention.
const ALARM_FOR: Duration = Duration::from_millis(1800);
const NOTICE_FOR: Duration = Duration::from_millis(1400);
/// An app wants attention once: asked again sooner than this after the last time, it is the
/// same asking, however long it goes on.
const ATTENTION_QUIET: Duration = Duration::from_secs(10);
/// Something that happened this short a while before it comes back is still answered.
const STILL_NEWS: Duration = Duration::from_millis(1200);
/// A jump, for a timer that ended: longer and higher than a hop.
const JUMP_FOR: Duration = Duration::from_millis(480);
const JUMP_HIGH: f32 = 7.0;
/// Low on battery, it looks worn and sweats for a while: this long after it starts, and then
/// every so often (seconds).
const TIRED_FOR: Duration = Duration::from_millis(2400);
const TIRED_FIRST: Duration = Duration::from_secs(3);
const TIRED_EVERY: (u64, u64) = (25, 40);
/// With music playing it bops for a few beats, in the same way.
const BEAT: Duration = Duration::from_millis(500);
const BOP_BEATS: u32 = 4;
const BOP_FIRST: Duration = Duration::from_secs(2);
const BOP_EVERY: (u64, u64) = (12, 20);
/// One 'z' after another over a nap.
const SNORE_EVERY: Duration = Duration::from_millis(1500);
/// Late at night it naps longer, and more often.
const NIGHT_NAP: Duration = Duration::from_millis(6000);
/// Clicked this many times within `TAPS_WITHIN`, it gets dizzy for `DIZZY_FOR`.
const TAPS: usize = 5;
const TAPS_WITHIN: Duration = Duration::from_millis(2500);
const DIZZY_FOR: Duration = Duration::from_millis(3500);
/// The stars over a dizzy one move on this often.
const STAR_STEP: Duration = Duration::from_millis(150);
/// A hover reacts at most this often.
const HOVER_AGAIN: Duration = Duration::from_millis(1500);
/// How fast it walks, in logical pixels a second.
const SPEED: f32 = 90.0;
/// How high a hop goes, in the art's own pixels.
const HOP_HIGH: f32 = 4.0;
/// The characters that hover: they never touch the Dock, and drift up and down as they stay.
const FLOATERS: [&str; 4] = ["ghost", "statue", "anglerfish", "reaper"];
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

/// Something that happened, which it answers once.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Event {
    /// The charger was plugged in.
    Charger,
    /// An app wants attention.
    Attention,
    /// A timer ended.
    TimerEnd,
}

/// How things stand, which shows in what it does now and then for as long as they last.
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub struct Mood {
    pub low_battery: bool,
    pub music: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Spot {
    Left,
    Right,
    Home,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    Rest(Duration),
    Blink,
    Smile,
    Hop(u32),
    Jump(u32),
    Walk(Spot),
    Sleep(Duration),
    /// Looks worn, on a low battery.
    Tired,
    /// Bops to the music.
    Bop,
    Dizzy,
    /// Leaves the Dock for the menu bar, if it is time and the bar has room.
    Trip,
    /// Leaves the menu bar for the Dock.
    Back,
}

/// The picture over its head at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Frame {
    emote: Emote,
    /// How far above where it started, in the art's pixels.
    rise: u32,
    small: bool,
    /// Which of its pictures, for one that changes as it shows.
    step: u8,
}

impl Frame {
    /// How far right of the middle it is, in the art's pixels.
    fn aside(self) -> i32 {
        match self.emote {
            Emote::Sweat => 7,
            Emote::Zzz => 5,
            // The note sways from beat to beat.
            Emote::Note => 4 + 2 * i32::from(self.step),
            Emote::Heart | Emote::Bolt | Emote::Alarm | Emote::Notice | Emote::Stars => 0,
        }
    }
}

/// Picture `emote` `since` it began, or None once it's gone. It moves in whole art pixels.
fn emote_at(emote: Emote, since: Duration) -> Option<Frame> {
    let lasts = match emote {
        Emote::Heart | Emote::Bolt => HEART_FOR,
        Emote::Alarm => ALARM_FOR,
        Emote::Notice => NOTICE_FOR,
        Emote::Sweat => TIRED_FOR,
        Emote::Note => BEAT * BOP_BEATS,
        Emote::Stars => DIZZY_FOR,
        // For as long as the nap, which ends it.
        Emote::Zzz => Duration::MAX,
    };
    if since >= lasts {
        return None;
    }
    let t = since.as_secs_f32() / lasts.as_secs_f32();
    let up = |steps: u32| ((t * (steps + 1) as f32) as u32).min(steps);
    let (rise, small, step) = match emote {
        Emote::Heart | Emote::Bolt => (up(EMOTE_RISE), !(0.08..0.82).contains(&t), 0),
        // Up at once, and it stays there to be read.
        Emote::Alarm | Emote::Notice => (((t * 12.0) as u32).min(2), !(0.06..0.9).contains(&t), 0),
        // A drop runs down.
        Emote::Sweat => (EMOTE_RISE - up(EMOTE_RISE), !(0.08..0.9).contains(&t), 0),
        Emote::Note => {
            let beat = (since.as_millis() / BEAT.as_millis()) as u32;
            (beat.min(3), !(0.05..0.92).contains(&t), (beat % 2) as u8)
        }
        // A small 'z', then a bigger one with it, drifting up, again and again.
        Emote::Zzz => {
            let into = (since.as_millis() % SNORE_EVERY.as_millis()) as u32;
            match into {
                0..400 => (0, true, 0),
                400..950 => (1, false, 0),
                _ => (2, false, 0),
            }
        }
        Emote::Stars => (
            0,
            since < STAR_STEP || since + STAR_STEP >= lasts,
            (since.as_millis() / STAR_STEP.as_millis() % 4) as u8,
        ),
    };
    Some(Frame {
        emote,
        rise,
        small,
        step,
    })
}

/// The picture to show while on `act`, `in_act` into it, with `told` the one a click or
/// something that happened put up and how long ago. One at a time: the stars of a dizzy one,
/// then that, then what goes with the act itself.
fn showing(act: Act, in_act: Duration, told: Option<(Emote, Duration)>) -> Option<Frame> {
    if act == Act::Dizzy {
        return emote_at(Emote::Stars, in_act);
    }
    if let Some(frame) = told.and_then(|(emote, since)| emote_at(emote, since)) {
        return Some(frame);
    }
    let own = match act {
        Act::Sleep(_) => Emote::Zzz,
        Act::Tired => Emote::Sweat,
        Act::Bop => Emote::Note,
        _ => return None,
    };
    emote_at(own, in_act)
}

/// How many rows the picture grows at the top so that what goes over its head fits, over a
/// figure with `headroom` empty rows above it. The same for every picture and its whole life,
/// so the Buddy's picture keeps its size.
fn emote_room(headroom: u32) -> u32 {
    (EMOTE_SIDE + EMOTE_GAP + EMOTE_RISE).saturating_sub(headroom)
}

/// The last clicks on it, oldest first.
#[derive(Default)]
struct Taps([Option<Instant>; TAPS - 1]);

impl Taps {
    /// Counts a click at `now`; true if that makes too many at once, which starts over.
    fn tap(&mut self, now: Instant) -> bool {
        if self.0[0].is_some_and(|first| now.duration_since(first) <= TAPS_WITHIN) {
            *self = Self::default();
            return true;
        }
        self.0.rotate_left(1);
        self.0[TAPS - 2] = Some(now);
        false
    }
}

/// Late at night: from 11 in the evening to 6 in the morning.
fn is_night(hour: u16) -> bool {
    !(6..23).contains(&hour)
}

/// A round of about half a minute on the Dock: it waits, walks to
/// the left end and across to the right end, then home, blinks, smiles, hops and naps. At
/// `night` it also naps at each end, and every nap is longer.
fn round(night: bool) -> VecDeque<Act> {
    let secs = Duration::from_secs_f32;
    let nap = Act::Sleep(if night { NIGHT_NAP } else { SLEEP_FOR });
    let mut acts = VecDeque::from([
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
        nap,
        Act::Rest(secs(1.0)),
        Act::Hop(2),
        Act::Rest(secs(1.0)),
        Act::Trip,
    ]);
    if night {
        for i in (0..acts.len()).rev() {
            if matches!(acts[i], Act::Walk(Spot::Left | Spot::Right)) {
                acts.insert(i + 1, nap);
            }
        }
    }
    acts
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

impl Walkway {
    fn end(self, spot: Spot) -> f32 {
        match spot {
            Spot::Left => 0.0,
            Spot::Right => self.right,
            Spot::Home => self.home,
        }
    }
}

pub struct Buddy {
    hwnd: HWND,
    /// The pictures of the character in `of`, side by side.
    sheet: Option<Pixmap>,
    /// Which character it is, and the look picked for it.
    of: (usize, Look),
    look: Look,
    picture: Option<(Pixmap, Surface)>,
    /// Which character, face, size, way round, crop and picture overhead the picture is of.
    drawn: Option<(usize, u32, u32, bool, u32, Option<Frame>)>,
    /// What a click or something that happened put over its head, and when, while it shows.
    emote: Option<(Emote, Instant)>,
    /// Something that happened while it was away, and when.
    pending: Option<(Event, Instant)>,
    /// When an app last wanted attention.
    attention_at: Option<Instant>,
    taps: Taps,
    mood: Mood,
    /// When it next looks worn, and next bops; None while there is no cause.
    tired_at: Option<Instant>,
    bop_at: Option<Instant>,
    /// Where the menu bar's stretch began when last seen, on screen.
    bar_left: Option<i32>,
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
            of: (0, Look::default()),
            look: Look::default(),
            picture: None,
            drawn: None,
            emote: None,
            pending: None,
            attention_at: None,
            taps: Taps::default(),
            mood: Mood::default(),
            tired_at: None,
            bop_at: None,
            bar_left: None,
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

    /// The colour and accessory to show it with, told before each `update`.
    pub fn set_look(&mut self, look: Look) {
        self.look = look;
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
        // A dizzy one takes no notice until it has recovered.
        if self.away_since.is_some() || self.act == Act::Dizzy {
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
                if self.taps.tap(now) {
                    self.interrupt(Act::Dizzy, now);
                    self.emote = None;
                    self.script.push_front(Act::Blink);
                    return;
                }
                self.interrupt(Act::Hop(2), now);
                // No room for a heart under the screen's top edge, so only on the Dock. It
                // stays pleased while the heart is still up after its hops.
                if !self.on_bar {
                    if self.script.front() != Some(&Act::Smile) {
                        self.script.push_front(Act::Smile);
                    }
                    self.emote = Some((Emote::Heart, now));
                }
            }
        }
    }

    /// Something happened. While it is away this is dropped, unless it is back within a moment.
    pub fn react(&mut self, event: Event) {
        // It is off, or has never shown: nothing to keep.
        if self.sheet.is_none() {
            return;
        }
        let now = Instant::now();
        if event == Event::Attention {
            let last = self.attention_at.replace(now);
            if last.is_some_and(|last| now.duration_since(last) < ATTENTION_QUIET) {
                return;
            }
        }
        if self.away_since.is_none() {
            self.answer(event, now);
        } else if event == Event::TimerEnd
            || !matches!(self.pending, Some((Event::TimerEnd, at))
                if now.duration_since(at) <= STILL_NEWS)
        {
            self.pending = Some((event, now));
        }
    }

    /// How things stand, told before each `update`.
    pub fn set_mood(&mut self, mood: Mood) {
        let now = Instant::now();
        let arm = |on: bool, at: &mut Option<Instant>, first: Duration| {
            *at = on.then(|| at.unwrap_or(now + first));
        };
        arm(mood.low_battery, &mut self.tired_at, TIRED_FIRST);
        arm(mood.music, &mut self.bop_at, BOP_FIRST);
        self.mood = mood;
    }

    /// Answers `event` with a hop or a jump, and on the Dock with its picture overhead.
    fn answer(&mut self, event: Event, now: Instant) {
        // Only a timer that ended cuts short a dizzy spell, or the '!' of another timer.
        let busy = self.act == Act::Dizzy
            || self.emote.is_some_and(|(emote, since)| {
                emote == Emote::Alarm && now.duration_since(since) < ALARM_FOR
            });
        if busy && event != Event::TimerEnd {
            return;
        }
        let (act, emote) = match event {
            Event::Charger => (Act::Hop(2), Emote::Bolt),
            Event::Attention => (Act::Hop(2), Emote::Notice),
            Event::TimerEnd => (Act::Jump(3), Emote::Alarm),
        };
        self.interrupt(act, now);
        self.hover_ok_at = now + HOVER_AGAIN;
        if self.script.front() != Some(&Act::Smile) {
            self.script.push_front(Act::Smile);
        }
        self.emote = (!self.on_bar).then_some((emote, now));
    }

    /// Drops what it is doing for `act`. A walk stops where it is; in the menu bar it goes on
    /// afterwards, so that the stroll is still finished.
    fn interrupt(&mut self, act: Act, now: Instant) {
        if self.walk.take().is_some() {
            self.x = self.at;
            if self.on_bar {
                self.script.push_front(self.act);
            }
        } else if matches!(self.act, Act::Trip | Act::Back) {
            self.script.push_front(self.act);
        }
        self.begin(act, now, None);
    }

    /// What the mood has it do now, if something is due.
    fn now_and_then(&mut self, now: Instant) -> Option<Act> {
        let due = |at: Option<Instant>| at.is_some_and(|at| now >= at);
        if self.mood.low_battery && due(self.tired_at) {
            let wait = self.between(TIRED_EVERY.0, TIRED_EVERY.1);
            self.tired_at = Some(now + Duration::from_secs(wait));
            Some(Act::Tired)
        } else if self.mood.music && due(self.bop_at) {
            let wait = self.between(BOP_EVERY.0, BOP_EVERY.1);
            self.bop_at = Some(now + Duration::from_secs(wait));
            Some(Act::Bop)
        } else {
            None
        }
    }

    /// The menu bar's stretch may change under it, as the app in front or the music changes.
    /// It keeps its place on the screen, and walks to the new ends rather than jumping there.
    fn follow_bar(&mut self, left: i32, way: Walkway, now: Instant) {
        if let Some(was) = self.bar_left.replace(left) {
            let shift = (was - left) as f32;
            self.x += shift;
            self.at += shift;
            self.walk = self.walk.map(|(from, to)| (from + shift, to + shift));
        }
        match (self.act, self.walk) {
            (Act::Walk(spot), Some((_, to))) if (to - way.end(spot)).abs() > 0.5 => {
                self.walk = Some((self.at, way.end(spot)));
                self.act_since = now;
            }
            // Standing where something else now is: it steps out of the way.
            (Act::Rest(_) | Act::Blink | Act::Smile, _)
                if self.x < -0.5 || self.x > way.right + 0.5 =>
            {
                let spot = if self.x < 0.0 {
                    Spot::Left
                } else {
                    Spot::Right
                };
                self.begin(Act::Walk(spot), now, Some(way));
            }
            _ => {}
        }
    }

    /// A new round of where it is.
    fn next_round(&self) -> VecDeque<Act> {
        if self.on_bar {
            bar_round()
        } else {
            round(is_night(unsafe { GetLocalTime() }.wHour))
        }
    }

    fn begin(&mut self, act: Act, now: Instant, way: Option<Walkway>) {
        self.act = act;
        self.act_since = now;
        self.walk = match (act, way) {
            (Act::Walk(spot), Some(way)) => {
                let to = way.end(spot);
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
            Act::Sleep(d) => d,
            Act::Jump(n) => JUMP_FOR * n,
            Act::Tired => TIRED_FOR,
            Act::Bop => BEAT * BOP_BEATS,
            Act::Dizzy => DIZZY_FOR,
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
        if self.of != (index, self.look) {
            self.of = (index, self.look);
            self.drawn = None;
            // Drawn again at once, so that what happens while it is away isn't dropped.
            if self.sheet.take().is_some() {
                self.load();
            }
        }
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
        let (width, height) = (sheet.width() / FACES, sheet.height());
        // Where its feet are in its frame, so it fits the room it has.
        let top_row = self.top_row(width, height);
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
            self.bar_left = None;
            self.script = self.next_round();
            self.begin(Act::Hop(1), now, Some(way));
            if let Some((event, at)) = self.pending.take()
                && now.duration_since(at) <= STILL_NEWS
            {
                self.answer(event, now);
            }
        }
        if self.x.is_nan() {
            self.x = way.home;
        }
        if self.on_bar {
            self.follow_bar(stand.left, way, now);
        } else {
            self.x = self.x.clamp(0.0, way.right);
        }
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
                    self.script = self.next_round();
                    self.script.pop_front().unwrap_or(Act::Blink)
                }
            };
            self.begin(next, now, Some(way));
        }
        // What the mood asks for takes the place of a rest, so the walks still happen.
        if matches!(self.act, Act::Rest(_))
            && self.emote.is_none()
            && let Some(act) = self.now_and_then(now)
        {
            self.begin(act, now, None);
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
        let high = |dock: f32| if self.on_bar { 1.0 } else { dock };
        let (face, lift) = match self.act {
            Act::Rest(_) if now < self.blink_until => (BLINK, 0.0),
            Act::Rest(_) | Act::Trip | Act::Back => (NEUTRAL, 0.0),
            Act::Blink => (BLINK, 0.0),
            Act::Smile => (SMILE, 0.0),
            Act::Sleep(_) | Act::Tired | Act::Dizzy => (SLEEPY, 0.0),
            Act::Hop(_) => (HAPPY, arc(since, HOP_FOR) * high(HOP_HIGH)),
            Act::Jump(_) => (HAPPY, arc(since, JUMP_FOR) * high(JUMP_HIGH)),
            Act::Bop => (SMILE, arc(since, BEAT) * high(2.0)),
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
        let flip = self.facing_left && turns(index, face >= WALK);
        // No room for a picture overhead under the screen's top edge: none on the menu bar.
        let gone = |(emote, at)| emote_at(emote, now.duration_since(at)).is_none();
        if self.on_bar || self.emote.is_some_and(gone) {
            self.emote = None;
        }
        let told = self
            .emote
            .map(|(emote, at)| (emote, now.duration_since(at)));
        let frame = showing(self.act, since, told).filter(|_| !self.on_bar);
        // A dizzy one sways from side to side, less as it recovers.
        let sway = if self.act == Act::Dizzy {
            let left = DIZZY_FOR.saturating_sub(since).as_secs_f32();
            (since.as_secs_f32() * 2.5 * std::f32::consts::TAU).sin() * 1.5 * left.min(1.0)
        } else {
            0.0
        };
        if self.drawn != Some((index, face, px, flip, crop, frame)) {
            let over = frame.map(|frame| (frame, top_row));
            self.picture = self.draw(face, px, flip, crop, over);
            self.drawn = Some((index, face, px, flip, crop, frame));
            self.stale = true;
        }
        let Some((pixmap, surface)) = &self.picture else {
            self.hide();
            return self.pace(WAITING_MS);
        };
        let target = POINT {
            x: stand.left + (at + sway * size).round() as i32,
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
        pump(matches!(
            self.act,
            Act::Walk(_) | Act::Hop(_) | Act::Jump(_) | Act::Bop | Act::Dizzy
        ));
        self.pace(WAITING_MS)
    }

    /// Goes to the menu bar for a round there.
    fn enter_bar(&mut self, now: Instant) {
        self.hide();
        self.on_bar = true;
        self.script = bar_round();
        self.bar_left = None;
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
        self.script = self.next_round();
        self.bar_left = None;
        self.x = f32::NAN;
        self.walk = None;
        self.act = Act::Rest(Duration::ZERO);
        self.act_since = now;
        self.away_since = Some(now - COMES_BACK_AFTER);
    }

    /// The first row that has a picture in it, over all its faces.
    fn top_row(&self, width: u32, height: u32) -> u32 {
        let Some(sheet) = self.sheet.as_ref() else {
            return 0;
        };
        let data = sheet.data();
        let stride = sheet.width() as usize * 4;
        for y in 0..height {
            let row = y as usize * stride;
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
        self.emote = None;
        self.pending = None;
        self.attention_at = None;
        self.taps = Taps::default();
        self.mood = Mood::default();
        self.tired_at = None;
        self.bop_at = None;
        self.bar_left = None;
        self.act = Act::Rest(Duration::ZERO);
        self.script.clear();
        self.walk = None;
        self.on_bar = false;
        self.x = f32::NAN;
        self.away_since = Some(Instant::now());
    }

    fn load(&mut self) {
        if self.sheet.is_none() {
            self.sheet = strip(self.of.0, self.of.1);
        }
    }

    /// Character `index` with face `face`, each of its pixels `size` (the bits of an f32) screen
    /// pixels wide, turned to face left if `flip`, without its top `crop` rows. `over` is a
    /// picture and the figure's first row, which that goes above; the whole grows upwards
    /// for it, and its bottom stays where it is.
    fn draw(
        &mut self,
        face: u32,
        size: u32,
        flip: bool,
        crop: u32,
        over: Option<(Frame, u32)>,
    ) -> Option<(Pixmap, Surface)> {
        let size = f32::from_bits(size);
        self.load();
        let sheet = self.sheet.as_ref()?;
        let width = sheet.width() / FACES;
        let height = sheet.height();
        let frame = sheet.clone_rect(IntRect::from_xywh(
            (face * width) as i32,
            crop as i32,
            width,
            height - crop,
        )?)?;
        let across = (width as f32 * size).round();
        // The rows above the figure, and those added to them for what goes there.
        let headroom = over.map_or(0, |(_, top)| top.saturating_sub(crop));
        let extra = over.map_or(0, |_| emote_room(headroom));
        let down = extra as f32 * size;
        let mut pixmap = Pixmap::new(
            across as u32,
            ((height - crop + extra) as f32 * size).round() as u32,
        )?;
        let turn = if flip {
            Transform::from_row(-size, 0.0, 0.0, size, across, down)
        } else {
            Transform::from_row(size, 0.0, 0.0, size, 0.0, down)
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
        if let Some((above, _)) = over {
            let picture = art::emote(above.emote, above.small, above.step)?;
            let inset = (EMOTE_SIDE - picture.width()) / 2;
            let x = ((width - EMOTE_SIDE) / 2 + inset) as i32 + above.aside();
            let y = extra + headroom - EMOTE_GAP - EMOTE_SIDE - above.rise + inset;
            pixmap.draw_pixmap(
                0,
                0,
                picture.as_ref(),
                &PixmapPaint {
                    quality,
                    ..PixmapPaint::default()
                },
                Transform::from_row(size, 0.0, 0.0, size, x as f32 * size, y as f32 * size),
                None,
            );
        }
        let surface = Surface::new(pixmap.width(), pixmap.height())?;
        Some((pixmap, surface))
    }
}

/// How high in one up and down, 0 to 1, `since` the first of them began, `each` long.
fn arc(since: Duration, each: Duration) -> f32 {
    let t = since.as_secs_f32() / each.as_secs_f32();
    (t.fract() * std::f32::consts::PI).sin()
}

/// Character `index`'s picture number `face` in `look`, each of its pixels `px` screen pixels
/// wide, for Settings.
pub fn picture(index: usize, face: u32, look: Look, px: u32) -> Option<Pixmap> {
    let strip = strip(index, look)?;
    let side = strip.height();
    let frame = strip.clone_rect(IntRect::from_xywh((face * side) as i32, 0, side, side)?)?;
    enlarged(&frame, px)
}

/// An accessory on its own, for where the Buddy picked can't wear it.
pub fn accessory(wear: Wear, px: u32) -> Option<Pixmap> {
    let cat = NAMES.iter().position(|&name| name == "cat")?;
    enlarged(&art::accessory(cat, wear as usize)?, px)
}

/// The colour character `index`'s main part has to begin with.
pub fn own_colour(index: usize) -> Option<(u8, u8, u8)> {
    art::own_colour(index)
}

/// `picture` with each of its pixels `px` wide.
fn enlarged(picture: &Pixmap, px: u32) -> Option<Pixmap> {
    let mut large = Pixmap::new(picture.width() * px, picture.height() * px)?;
    large.draw_pixmap(
        0,
        0,
        picture.as_ref(),
        &PixmapPaint {
            quality: FilterQuality::Nearest,
            ..PixmapPaint::default()
        },
        Transform::from_scale(px as f32, px as f32),
        None,
    );
    Some(large)
}

/// Whether character `index`'s picture is drawn turned round while it faces left, `walking`
/// or standing.
pub fn turns(index: usize, walking: bool) -> bool {
    SIDE_VIEW.contains(&NAMES[index]) || (walking && SIDE_WALK.contains(&NAMES[index]))
}

/// Whether character `index` hovers off the ground.
pub fn floats(index: usize) -> bool {
    FLOATERS.contains(&NAMES[index])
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

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    /// One that is showing on the Dock, with no window of its own.
    fn on_the_dock() -> Buddy {
        let mut buddy = Buddy::new(HWND::default(), HWND::default());
        buddy.load();
        buddy.away_since = None;
        buddy
    }

    fn frame(emote: Emote, rise: u32, small: bool, step: u8) -> Option<Frame> {
        Some(Frame {
            emote,
            rise,
            small,
            step,
        })
    }

    #[test]
    fn a_clicks_heart_pops_up_rises_and_goes() {
        let at = |t| emote_at(Emote::Heart, ms(t));
        assert_eq!(at(0), frame(Emote::Heart, 0, true, 0));
        assert_eq!(at(700), frame(Emote::Heart, 2, false, 0));
        assert_eq!(at(1300), frame(Emote::Heart, EMOTE_RISE, true, 0));
        assert_eq!(at(1400), None);
    }

    #[test]
    fn the_other_pictures_move_and_end() {
        assert_eq!(
            emote_at(Emote::Alarm, ms(900)),
            frame(Emote::Alarm, 2, false, 0)
        );
        assert_eq!(emote_at(Emote::Alarm, ALARM_FOR), None);
        assert_eq!(emote_at(Emote::Notice, NOTICE_FOR), None);
        // The drop runs down.
        assert_eq!(
            emote_at(Emote::Sweat, ms(100)),
            frame(Emote::Sweat, 4, true, 0)
        );
        assert_eq!(
            emote_at(Emote::Sweat, ms(2300)),
            frame(Emote::Sweat, 0, true, 0)
        );
        assert_eq!(
            emote_at(Emote::Note, ms(700)),
            frame(Emote::Note, 1, false, 1)
        );
        assert_eq!(emote_at(Emote::Note, BEAT * BOP_BEATS), None);
        // The Zs come round again for as long as the nap.
        assert_eq!(
            emote_at(Emote::Zzz, ms(100)),
            emote_at(Emote::Zzz, ms(1600))
        );
        assert_eq!(
            emote_at(Emote::Zzz, ms(5000)),
            frame(Emote::Zzz, 1, false, 0)
        );
        assert_eq!(
            emote_at(Emote::Stars, ms(470)),
            frame(Emote::Stars, 0, false, 3)
        );
        assert_eq!(emote_at(Emote::Stars, DIZZY_FOR), None);
    }

    #[test]
    fn one_picture_at_a_time_shows() {
        let heart = Some((Emote::Heart, ms(700)));
        let emote = |act, told| showing(act, ms(700), told).map(|f| f.emote);
        assert_eq!(emote(Act::Dizzy, heart), Some(Emote::Stars));
        assert_eq!(emote(Act::Sleep(SLEEP_FOR), heart), Some(Emote::Heart));
        assert_eq!(emote(Act::Sleep(SLEEP_FOR), None), Some(Emote::Zzz));
        assert_eq!(emote(Act::Tired, None), Some(Emote::Sweat));
        assert_eq!(emote(Act::Bop, None), Some(Emote::Note));
        assert_eq!(emote(Act::Rest(ms(1000)), None), None);
        // One that has gone leaves the act's own to show.
        let gone = Some((Emote::Heart, HEART_FOR));
        assert_eq!(emote(Act::Sleep(SLEEP_FOR), gone), Some(Emote::Zzz));
    }

    #[test]
    fn the_picture_grows_only_as_far_as_what_is_over_it_needs() {
        assert_eq!(emote_room(0), EMOTE_SIDE + EMOTE_GAP + EMOTE_RISE);
        assert_eq!(emote_room(6), 8);
        assert_eq!(emote_room(20), 0);
        for small in [false, true] {
            let side = art::emote(Emote::Heart, small, 0).unwrap().width();
            assert_eq!(side, if small { SMALL_SIDE } else { EMOTE_SIDE });
        }
    }

    /// One that shows, with no window of its own.
    fn shown() -> Buddy {
        let mut buddy = Buddy::new(HWND::default(), HWND::default());
        buddy.away_since = None;
        buddy.load();
        buddy
    }

    #[test]
    fn a_tap_during_the_last_ones_smile_still_ends_in_a_smile() {
        let mut buddy = shown();
        buddy.poke(Poke::Click);
        // Its hops are over and the smile is on.
        assert!(buddy.script.pop_front() == Some(Act::Smile));
        buddy.act = Act::Smile;
        buddy.poke(Poke::Click);
        assert!(buddy.script.front() == Some(&Act::Smile));
    }

    #[test]
    fn the_pointer_does_not_cut_a_reaction_short() {
        let mut buddy = shown();
        buddy.react(Event::TimerEnd);
        buddy.poke(Poke::Hover);
        assert!(buddy.act == Act::Jump(3));
    }

    #[test]
    fn five_quick_taps_are_too_many() {
        let start = Instant::now();
        let mut taps = Taps::default();
        for t in [0, 400, 800, 1200] {
            assert!(!taps.tap(start + ms(t)));
        }
        assert!(taps.tap(start + ms(2400)));
        // It starts over after that.
        assert!(!taps.tap(start + ms(2500)));
        // Slow ones never add up.
        let mut taps = Taps::default();
        assert!((0..20).all(|n| !taps.tap(start + ms(700 * n))));
    }

    #[test]
    fn a_dizzy_one_takes_no_more_taps() {
        let mut buddy = on_the_dock();
        for _ in 0..TAPS {
            buddy.poke(Poke::Click);
        }
        assert_eq!(buddy.act, Act::Dizzy);
        assert_eq!(buddy.emote, None);
        let began = buddy.act_since;
        for _ in 0..TAPS * 2 {
            buddy.poke(Poke::Click);
            buddy.poke(Poke::Hover);
        }
        buddy.react(Event::Charger);
        assert_eq!((buddy.act, buddy.act_since), (Act::Dizzy, began));
    }

    #[test]
    fn a_tap_sends_up_a_heart_and_leaves_it_pleased() {
        let mut buddy = on_the_dock();
        buddy.poke(Poke::Click);
        buddy.poke(Poke::Click);
        assert_eq!(buddy.act, Act::Hop(2));
        assert!(matches!(buddy.emote, Some((Emote::Heart, _))));
        assert_eq!(buddy.script, [Act::Smile]);
    }

    #[test]
    fn an_app_asking_again_and_again_is_answered_once() {
        let mut buddy = on_the_dock();
        buddy.react(Event::Attention);
        assert!(matches!(buddy.emote, Some((Emote::Notice, _))));
        buddy.begin(Act::Blink, Instant::now(), None);
        for _ in 0..50 {
            buddy.react(Event::Attention);
        }
        assert_eq!(buddy.act, Act::Blink);
    }

    #[test]
    fn a_timers_end_is_not_talked_over() {
        let mut buddy = on_the_dock();
        buddy.react(Event::TimerEnd);
        buddy.react(Event::Attention);
        buddy.react(Event::Charger);
        assert_eq!(buddy.act, Act::Jump(3));
        assert!(matches!(buddy.emote, Some((Emote::Alarm, _))));
    }

    #[test]
    fn nothing_is_kept_of_what_happens_while_off() {
        let mut buddy = Buddy::new(HWND::default(), HWND::default());
        buddy.react(Event::TimerEnd);
        buddy.react(Event::Attention);
        assert_eq!(buddy.pending, None);
        assert_eq!(buddy.attention_at, None);
        // Away, only the latest is held, and a timer's end over the others.
        buddy.load();
        buddy.react(Event::TimerEnd);
        buddy.react(Event::Charger);
        assert!(matches!(buddy.pending, Some((Event::TimerEnd, _))));
    }

    #[test]
    fn on_the_menu_bar_it_only_hops() {
        let mut buddy = on_the_dock();
        buddy.on_bar = true;
        let way = Walkway {
            right: 900.0,
            home: 0.0,
        };
        buddy.x = 0.0;
        buddy.begin(Act::Walk(Spot::Right), Instant::now(), Some(way));
        buddy.at = 500.0;
        buddy.react(Event::Charger);
        assert_eq!((buddy.act, buddy.emote), (Act::Hop(2), None));
        // The stroll goes on from where it stopped.
        assert_eq!(buddy.x, 500.0);
        assert_eq!(buddy.script, [Act::Smile, Act::Walk(Spot::Right)]);
    }

    #[test]
    fn a_change_in_the_menu_bar_never_makes_it_jump() {
        let now = Instant::now();
        let mut buddy = on_the_dock();
        buddy.on_bar = true;
        let way = |right| Walkway { right, home: 0.0 };
        buddy.x = 0.0;
        buddy.follow_bar(200, way(900.0), now);
        buddy.begin(Act::Walk(Spot::Right), now, Some(way(900.0)));
        buddy.at = 600.0;
        // Something appears in front of it: it turns back to the new end.
        buddy.follow_bar(200, way(400.0), now);
        assert_eq!(buddy.walk, Some((600.0, 400.0)));
        // The menus on the left widen: it stays where it is on the screen.
        buddy.follow_bar(250, way(350.0), now);
        assert_eq!(buddy.walk, Some((550.0, 350.0)));
        // Standing where something now is, it walks out of the way.
        buddy.begin(Act::Rest(ms(500)), now, None);
        buddy.x = 350.0;
        buddy.follow_bar(250, way(200.0), now);
        assert_eq!(buddy.act, Act::Walk(Spot::Right));
        assert_eq!(buddy.walk, Some((350.0, 200.0)));
    }

    #[test]
    fn a_mood_shows_soon_and_then_now_and_then() {
        let mut buddy = on_the_dock();
        buddy.set_mood(Mood {
            low_battery: true,
            music: true,
        });
        let now = Instant::now();
        assert_eq!(buddy.now_and_then(now), None);
        assert_eq!(buddy.now_and_then(now + BOP_FIRST), Some(Act::Bop));
        assert_eq!(buddy.now_and_then(now + TIRED_FIRST), Some(Act::Tired));
        assert_eq!(buddy.now_and_then(now + TIRED_FIRST), None);
        let later = now + TIRED_FIRST + Duration::from_secs(TIRED_EVERY.1);
        assert_eq!(buddy.now_and_then(later), Some(Act::Tired));
        buddy.set_mood(Mood::default());
        assert_eq!(buddy.now_and_then(later + Duration::from_secs(60)), None);
    }

    #[test]
    fn a_hat_of_its_own_leaves_room_for_sunglasses_and_a_scarf() {
        for (index, name) in NAMES.iter().enumerate() {
            let hatted = [
                "knight", "wizard", "santa", "elf", "gull", "redhood", "statue", "reaper", "diver",
                "headless",
            ]
            .contains(name);
            for wear in Wear::ALL {
                let fits = !hatted || matches!(wear, Wear::Sunglasses | Wear::Scarf);
                assert_eq!(wear.fits(index), fits, "{name} {}", wear.key());
                assert_eq!(Wear::from_key(wear.key()), Some(wear));
                assert!(accessory(wear, 1).is_some());
            }
        }
    }

    #[test]
    fn a_new_look_redraws_the_one_that_is_showing() {
        let mut buddy = on_the_dock();
        let plain = buddy.sheet.clone().unwrap();
        buddy.set_look(Look {
            colour: Some(Accent::Blue),
            wear: Some(Wear::Scarf),
        });
        buddy.update(1, None, None, true, 1.0);
        assert!(
            buddy
                .sheet
                .is_some_and(|sheet| sheet.data() != plain.data())
        );
    }

    #[test]
    fn night_is_from_eleven_to_six() {
        for hour in [23, 0, 3, 5] {
            assert!(is_night(hour), "{hour}");
        }
        for hour in [6, 12, 18, 22] {
            assert!(!is_night(hour), "{hour}");
        }
    }

    #[test]
    fn at_night_it_naps_more_and_longer() {
        let naps = |night| -> Vec<Duration> {
            round(night)
                .into_iter()
                .filter_map(|act| match act {
                    Act::Sleep(d) => Some(d),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(naps(false), [SLEEP_FOR]);
        assert_eq!(naps(true), [NIGHT_NAP; 3]);
    }
}
