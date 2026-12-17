//! Notification Center's widgets, as macOS's: the system (processor and memory), storage, the
//! month's calendar, a big clock and a note, each a square on a card of its own. Everything is
//! read from this PC; the note is a text file beside the settings. `s` is the screen's scale.

use std::io::Read;
use std::path::PathBuf;

use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LinearGradient, Paint, PathBuilder, Pixmap, Point,
    SpreadMode, Stroke, Transform,
};
use windows::Win32::Foundation::FILETIME;
use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_IFIRSTDAYOFWEEK};
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;
use windows::core::{HSTRING, PCWSTR};

use crate::arrangement::{Arrangement, Item};
use crate::render::{blit, blit_text, blit_text_on, circle, rounded_rect, tinted};
use crate::text;

/// A widget's side, in points: two fit across Notification Center.
pub const SIDE: f32 = 173.0;

const RED: (u8, u8, u8) = (255, 69, 58);
const GREEN: (u8, u8, u8) = (48, 209, 88);
const ORANGE: (u8, u8, u8) = (255, 159, 10);
const GB: f64 = 1024.0 * 1024.0 * 1024.0;

/// A widget Notification Center can show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Widget {
    System,
    Storage,
    Calendar,
    Clock,
    Notes,
}

impl Widget {
    /// Its name where it's offered for adding.
    pub fn name(self) -> &'static str {
        match self {
            Widget::System => "System",
            Widget::Storage => "Storage",
            Widget::Calendar => "Calendar",
            Widget::Clock => "Clock",
            Widget::Notes => "Notes",
        }
    }
}

impl Item for Widget {
    const ALL: &'static [Self] = &[
        Widget::System,
        Widget::Storage,
        Widget::Calendar,
        Widget::Clock,
        Widget::Notes,
    ];

    fn key(self) -> &'static str {
        match self {
            Widget::System => "system",
            Widget::Storage => "storage",
            Widget::Calendar => "calendar",
            Widget::Clock => "clock",
            Widget::Notes => "notes",
        }
    }
}

/// The widgets shown, in order.
pub type Widgets = Arrangement<Widget, 5>;

/// The system and storage above, the calendar and clock below; Edit Widgets offers Notes.
pub fn default_widgets() -> Widgets {
    Widgets::of(&Widget::ALL[..4])
}

/// How much of the note's file is read, and how many of its lines the widget has room for.
const NOTE_BYTES: u64 = 4096;
const NOTE_LINES: usize = 6;

/// The note's file, beside the settings.
pub fn note_path() -> Option<PathBuf> {
    Some(crate::settings::path()?.with_file_name("notes.txt"))
}

/// The lines of the note that the widget shows; none while there is no note.
pub fn read_note() -> Vec<String> {
    let mut bytes = Vec::new();
    let file = note_path().and_then(|path| std::fs::File::open(path).ok());
    if let Some(file) = file {
        let _ = file.take(NOTE_BYTES).read_to_end(&mut bytes);
    }
    note_lines(&bytes)
}

/// Reads `bytes` as Notepad saves them, UTF-8 or with a mark UTF-16, from the first line that
/// says something.
fn note_lines(bytes: &[u8]) -> Vec<String> {
    let wide = |rest: &[u8], unit: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = rest.chunks_exact(2).map(|p| unit([p[0], p[1]])).collect();
        String::from_utf16_lossy(&units)
    };
    let text = match bytes {
        [0xFF, 0xFE, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => wide(rest, u16::from_be_bytes),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    };
    text.lines()
        .map(|line| {
            line.replace(|c: char| c.is_control(), " ")
                .trim_end()
                .to_owned()
        })
        .skip_while(String::is_empty)
        .take(NOTE_LINES)
        .collect()
}

/// The note under a yellow band, as macOS's widget: its first line bold, then what follows.
pub fn notes(canvas: &mut Pixmap, x: f32, y: f32, s: f32, lines: &[String]) {
    let side = SIDE * s;
    let (band, r) = (38.0 * s, 18.0 * s);
    let mut path = PathBuilder::new();
    path.move_to(x, y + band);
    path.line_to(x, y + r);
    path.quad_to(x, y, x + r, y);
    path.line_to(x + side - r, y);
    path.quad_to(x + side, y, x + side, y + r);
    path.line_to(x + side, y + band);
    path.close();
    let yellow = LinearGradient::new(
        Point::from_xy(x, y),
        Point::from_xy(x, y + band),
        vec![
            GradientStop::new(0.0, Color::from_rgba8(255, 209, 48, 255)),
            GradientStop::new(1.0, Color::from_rgba8(250, 170, 12, 255)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    );
    if let (Some(path), Some(shader)) = (path.finish(), yellow) {
        let paint = Paint {
            shader,
            anti_alias: true,
            ..Paint::default()
        };
        canvas.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    if let Some((glyphs, _)) = text::render("Notes", &style(13.0, true, s), canvas.width()) {
        blit(
            canvas,
            &tinted(&glyphs, (60, 40, 0)),
            x + 14.0 * s,
            y + (band - glyphs.height() as f32) / 2.0,
            1.0,
        );
    }
    // The dotted line under the band.
    let mut across = 8.0;
    while across < SIDE - 6.0 {
        let dot = crate::theme::ink(70);
        circle(canvas, x + across * s, y + band + 6.0 * s, 1.0 * s, dot);
        across += 5.0;
    }
    let left = x + 14.0 * s;
    let room = (side - 28.0 * s) as u32;
    let top = y + band + 14.0 * s;
    if lines.is_empty() {
        if let Some((glyphs, _)) =
            text::render("Click to write a note", &style(12.0, false, s), room)
        {
            blit_text(canvas, &glyphs, left, top, 0.5);
        }
        return;
    }
    for (i, line) in lines.iter().enumerate() {
        if line.is_empty() {
            continue;
        }
        if let Some((glyphs, _)) = text::render(line, &style(12.0, i == 0, s), room) {
            let y = top + 18.0 * s * i as f32;
            blit_text(canvas, &glyphs, left, y, if i == 0 { 1.0 } else { 0.8 });
        }
    }
}

/// How long the processor has been idle and how long it has run at all, since Windows started.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CpuTimes {
    idle: u64,
    total: u64,
}

/// The processor's times now.
pub fn cpu_times() -> Option<CpuTimes> {
    let (mut idle, mut kernel, mut user) = Default::default();
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
    let whole = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    // Windows counts idle time as part of the kernel's.
    Some(CpuTimes {
        idle: whole(idle),
        total: whole(kernel) + whole(user),
    })
}

/// How busy the processor was from `earlier` to `later`, from 0 to 1.
pub fn busy(earlier: CpuTimes, later: CpuTimes) -> Option<f32> {
    let total = later.total.checked_sub(earlier.total).filter(|&t| t > 0)?;
    let idle = later.idle.saturating_sub(earlier.idle).min(total);
    Some((total - idle) as f32 / total as f32)
}

/// What the System and Storage widgets show. Each is None while it isn't known.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    /// How busy the processor is, from 0 to 1.
    pub cpu: Option<f32>,
    /// Memory in use and in all, in bytes.
    pub memory: Option<(u64, u64)>,
    /// The system drive's free space and size, in bytes.
    pub disk: Option<(u64, u64)>,
}

impl Stats {
    /// Reads memory and the system drive again; the processor needs two looks, so it's set by
    /// whoever takes them.
    pub fn read(&mut self) {
        let mut memory = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        self.memory = unsafe { GlobalMemoryStatusEx(&mut memory) }.ok().map(|()| {
            (
                memory.ullTotalPhys - memory.ullAvailPhys,
                memory.ullTotalPhys,
            )
        });
        // Only the drive Windows is on: asking others can wake a sleeping disk or hang on a
        // network share.
        let root = HSTRING::from(format!("{}\\", system_drive()));
        let (mut free, mut size) = (0u64, 0u64);
        self.disk = unsafe {
            GetDiskFreeSpaceExW(
                PCWSTR(root.as_ptr()),
                Some(&mut free),
                Some(&mut size),
                None,
            )
        }
        .ok()
        .map(|()| (free, size));
    }
}

fn system_drive() -> String {
    std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_owned())
}

/// The weekday the week starts on in the user's region: 0 is Sunday.
pub fn week_start() -> u16 {
    let mut buffer = [0u16; 4];
    let len = unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_IFIRSTDAYOFWEEK, Some(&mut buffer)) };
    // Windows counts from Monday as 0.
    match buffer.first() {
        Some(&digit) if len > 0 && (b'0'..=b'6').contains(&(digit as u8)) => {
            (digit - u16::from(b'0') + 1) % 7
        }
        _ => 0,
    }
}

/// The column and row of day `day` in a month grid starting on `start`, for a month whose 1st
/// falls on weekday `first` (0 Sunday for both).
pub fn slot(day: u16, first: u16, start: u16) -> (u16, u16) {
    let at = (first + 7 - start) % 7 + day - 1;
    (at % 7, at / 7)
}

fn style(points: f32, bold: bool, s: f32) -> text::Style {
    text::Style {
        size: points * s,
        bold,
    }
}

fn solid((r, g, b): (u8, u8, u8), alpha: u8) -> Paint<'static> {
    let mut paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    paint.set_color(Color::from_rgba8(r, g, b, alpha));
    paint
}

/// Writes `words` at `(x, y)` in the colour of text and returns how wide they came out.
fn write(
    canvas: &mut Pixmap,
    words: &str,
    style: &text::Style,
    x: f32,
    y: f32,
    opacity: f32,
) -> f32 {
    let Some((glyphs, used)) = text::render(words, style, canvas.width()) else {
        return 0.0;
    };
    blit_text(canvas, &glyphs, x, y, opacity);
    used as f32
}

/// A ring `share` full, clockwise from the top, around `(cx, cy)`.
fn ring(canvas: &mut Pixmap, cx: f32, cy: f32, radius: f32, width: f32, share: f32) {
    let line = Stroke {
        width,
        line_cap: LineCap::Round,
        ..Stroke::default()
    };
    let mut track = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    track.set_color(crate::theme::ink(36));
    if let Some(whole) = PathBuilder::from_circle(cx, cy, radius) {
        canvas.stroke_path(&whole, &track, &line, Transform::identity(), None);
    }
    let share = share.clamp(0.0, 1.0);
    if share <= 0.0 {
        return;
    }
    let colour = match share {
        s if s > 0.9 => RED,
        s if s > 0.75 => ORANGE,
        _ => GREEN,
    };
    let mut path = PathBuilder::new();
    crate::render::arc(&mut path, cx, cy, radius, 90.0, 90.0 - 360.0 * share, 48);
    if let Some(path) = path.finish() {
        canvas.stroke_path(
            &path,
            &solid(colour, 255),
            &line,
            Transform::identity(),
            None,
        );
    }
}

/// The processor and memory, a ring and a figure each.
pub fn system(canvas: &mut Pixmap, x: f32, y: f32, s: f32, stats: &Stats) {
    let memory = stats
        .memory
        .filter(|&(_, all)| all > 0)
        .map(|(used, all)| (used as f32 / all as f32, used, all));
    let rows = [
        ("CPU", stats.cpu, None),
        (
            "Memory",
            memory.map(|m| m.0),
            memory.map(|(_, used, all)| {
                format!("{:.1} of {:.0} GB", used as f64 / GB, all as f64 / GB)
            }),
        ),
    ];
    for (i, (name, share, detail)) in rows.into_iter().enumerate() {
        let top = y + (14.0 + 79.0 * i as f32) * s;
        ring(
            canvas,
            x + 40.0 * s,
            top + 33.0 * s,
            23.0 * s,
            6.0 * s,
            share.unwrap_or(0.0),
        );
        let left = x + 76.0 * s;
        write(
            canvas,
            name,
            &style(11.0, true, s),
            left,
            top + 8.0 * s,
            0.6,
        );
        let figure = share.map_or("—".to_owned(), |v| format!("{:.0}%", v * 100.0));
        write(
            canvas,
            &figure,
            &style(24.0, true, s),
            left,
            top + 22.0 * s,
            1.0,
        );
        if let Some(detail) = detail {
            write(
                canvas,
                &detail,
                &style(10.0, false, s),
                left,
                top + 52.0 * s,
                0.6,
            );
        }
    }
}

/// The system drive: a ring of how full it is, and what's free.
pub fn storage(canvas: &mut Pixmap, x: f32, y: f32, s: f32, stats: &Stats) {
    let disk = stats.disk.filter(|&(_, size)| size > 0);
    let used = disk.map_or(0.0, |(free, size)| 1.0 - free as f32 / size as f32);
    let (cx, cy) = (x + 49.0 * s, y + 50.0 * s);
    ring(canvas, cx, cy, 31.0 * s, 7.0 * s, used);
    // A drive: a flat box with a light on it.
    let line = Stroke {
        width: 2.0 * s,
        ..Stroke::default()
    };
    let mut ink = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    ink.set_color(crate::theme::ink(230));
    if let Some(drive) = rounded_rect(cx - 14.0 * s, cy - 8.0 * s, 28.0 * s, 16.0 * s, 4.0 * s) {
        canvas.stroke_path(&drive, &ink, &line, Transform::identity(), None);
    }
    circle(
        canvas,
        cx + 7.0 * s,
        cy + 2.0 * s,
        2.0 * s,
        crate::theme::ink(230),
    );

    let left = x + 14.0 * s;
    let figure = disk.map_or("—".to_owned(), |(free, _)| {
        format!("{:.0} GB", free as f64 / GB)
    });
    write(
        canvas,
        &figure,
        &style(30.0, true, s),
        left,
        y + 98.0 * s,
        1.0,
    );
    let detail = disk.map_or("Reading…".to_owned(), |(_, size)| {
        format!("free of {:.0} GB on {}", size as f64 / GB, system_drive())
    });
    write(
        canvas,
        &detail,
        &style(11.0, false, s),
        left,
        y + 142.0 * s,
        0.6,
    );
}

/// Today's month: its name in the accent, the weekdays from the region's first, weekends dimmer, and
/// today circled. `first` is the weekday of the 1st, 0 Sunday.
#[allow(clippy::too_many_arguments)]
pub fn calendar(
    canvas: &mut Pixmap,
    x: f32,
    y: f32,
    s: f32,
    month: &str,
    days: u16,
    first: u16,
    today: u16,
) {
    let start = week_start();
    let left = x + 11.0 * s;
    let cell_w = (SIDE - 22.0) * s / 7.0;
    let cell_h = 20.0 * s;
    if let Some((glyphs, _)) = text::render(month, &style(11.0, true, s), canvas.width()) {
        blit(
            canvas,
            &tinted(&glyphs, crate::theme::accent_text_rgb()),
            left + 3.0 * s,
            y + 11.0 * s,
            1.0,
        );
    }
    let letters = ["S", "M", "T", "W", "T", "F", "S"];
    let weekend = |weekday: u16| weekday == 0 || weekday == 6;
    for column in 0..7u16 {
        let weekday = (start + column) % 7;
        if let Some((glyphs, used)) =
            text::render(letters[weekday as usize], &style(10.0, true, s), 40)
        {
            let cx = left + cell_w * (f32::from(column) + 0.5);
            let opacity = if weekend(weekday) { 0.45 } else { 0.7 };
            blit_text(
                canvas,
                &glyphs,
                cx - used as f32 / 2.0,
                y + 29.0 * s,
                opacity,
            );
        }
    }
    let top = y + 45.0 * s;
    for day in 1..=days {
        let (column, row) = slot(day, first, start);
        let cx = left + cell_w * (f32::from(column) + 0.5);
        let cy = top + cell_h * (f32::from(row) + 0.5);
        if day == today {
            circle(canvas, cx, cy, 10.0 * s, crate::theme::accent(255));
        }
        if let Some((glyphs, used)) = text::render(&day.to_string(), &style(11.0, true, s), 40) {
            let dim = weekend((start + column) % 7) && day != today;
            blit_text_on(
                canvas,
                &glyphs,
                cx - used as f32 / 2.0,
                cy - glyphs.height() as f32 / 2.0,
                if dim { 0.55 } else { 1.0 },
                day == today,
            );
        }
    }
}

/// The time in tall black figures on a white face ringed with ticks that count the seconds, as
/// macOS's clock widget. `time` is the figures alone: AM or PM would crowd the face.
pub fn clock(canvas: &mut Pixmap, x: f32, y: f32, s: f32, time: &str, second: u16) {
    let side = SIDE * s;
    if let Some(face) = rounded_rect(x, y, side, side, 18.0 * s) {
        canvas.fill_path(
            &face,
            &solid((244, 244, 246), 245),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    let (cx, cy) = (x + side / 2.0, y + side / 2.0);
    let line = Stroke {
        width: 1.8 * s,
        line_cap: LineCap::Round,
        ..Stroke::default()
    };
    for tick in 0..60 {
        let angle = (f32::from(tick) * 6.0).to_radians();
        let (dx, dy) = (angle.sin(), -angle.cos());
        let outer = rim(dx, dy, side / 2.0 - 8.0 * s, 17.0 * s);
        let inner = outer - 5.0 * s;
        let mut path = PathBuilder::new();
        path.move_to(cx + dx * inner, cy + dy * inner);
        path.line_to(cx + dx * outer, cy + dy * outer);
        if let Some(path) = path.finish() {
            canvas.stroke_path(
                &path,
                &solid((28, 28, 30), tick_alpha(tick, second)),
                &line,
                Transform::identity(),
                None,
            );
        }
    }
    let ink = solid((28, 28, 30), 255);
    crate::figures::draw(canvas, time, (cx, cy), 138.0 * s, s, &ink);
}

/// How dark `tick` is at `second`: the second's own is black and those counted before it fade,
/// so the next to be counted is the faintest.
fn tick_alpha(tick: u16, second: u16) -> u8 {
    let age = (second + 60 - tick) % 60;
    255 - (u32::from(age) * 217 / 59) as u8
}

/// How far from the centre the way `(dx, dy)`, of length 1, meets a square of half side `half`
/// whose corners are rounded by `radius`.
fn rim(dx: f32, dy: f32, half: f32, radius: f32) -> f32 {
    let (ax, ay) = (dx.abs(), dy.abs());
    let straight = half / ax.max(ay);
    // Where the corner's circle has its centre, both ways from the square's.
    let centre = half - radius;
    if straight * ax.min(ay) <= centre {
        return straight;
    }
    let along = centre * (ax + ay);
    along + (along * along - 2.0 * centre * centre + radius * radius).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grid_starts_on_the_regions_first_weekday() {
        // December 2026 starts on a Tuesday (2).
        assert_eq!(slot(1, 2, 0), (2, 0));
        assert_eq!(slot(1, 2, 1), (1, 0));
        assert_eq!(slot(7, 2, 1), (0, 1));
        // A 31-day month starting on the last column needs a sixth row.
        assert_eq!(slot(31, 0, 1), (1, 5));
    }

    #[test]
    fn a_note_reads_however_notepad_saved_it() {
        let plain = note_lines(b"\n\nShopping\n\nmilk\teggs  \n");
        assert_eq!(plain, ["Shopping", "", "milk eggs"]);
        assert_eq!(note_lines(b"\xEF\xBB\xBFHi"), ["Hi"]);
        assert_eq!(note_lines(b"\xFF\xFEH\0i\0"), ["Hi"]);
        assert!(note_lines(b"").is_empty());
        assert_eq!(note_lines("a\n".repeat(20).as_bytes()).len(), NOTE_LINES);
    }

    #[test]
    fn the_clocks_ticks_darken_up_to_the_second_and_fade_behind_it() {
        assert_eq!(tick_alpha(20, 20), 255);
        assert_eq!(tick_alpha(21, 20), 38);
        assert!(tick_alpha(19, 20) > tick_alpha(18, 20));
        // Across the minute's turn.
        assert_eq!(tick_alpha(59, 0), tick_alpha(19, 20));
    }

    #[test]
    fn the_clocks_ticks_follow_the_rounded_face() {
        assert_eq!(rim(1.0, 0.0, 80.0, 16.0), 80.0);
        let d = std::f32::consts::FRAC_1_SQRT_2;
        // The corner's circle, centred 64 both ways.
        assert!((rim(d, d, 80.0, 16.0) - (64.0 / d + 16.0)).abs() < 0.001);
    }

    #[test]
    fn busy_is_the_share_of_time_not_idle() {
        let at = |idle, total| CpuTimes { idle, total };
        assert_eq!(busy(at(10, 100), at(35, 200)), Some(0.75));
        assert_eq!(busy(at(10, 100), at(10, 100)), None);
    }
}
