//! The panel under the menu bar's Now Playing item: the song's picture and name, the app
//! playing it, how far along it is, and buttons to skip, play and pause. A click on the
//! progress bar, or a drag along it, goes there in apps that allow it. An app that doesn't
//! say how far along it is has no progress bar.
//!
//! It runs its own message loop until it's put away, and looks again twice a second to move
//! the progress bar on; closed, it costs nothing.

use std::cell::RefCell;

use tiny_skia::{Color, Pixmap};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, VK_ESCAPE};
use windows::Win32::UI::Shell::{SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, SWP_SHOWWINDOW, SetForegroundWindow, WA_INACTIVE, WM_ACTIVATE,
    WM_CAPTURECHANGED, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONDOWN,
    WM_TIMER, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};
use windows::core::{HSTRING, w};

use crate::media::{self, Command, NowPlaying, Timeline};
use crate::render::{circle, fill_rounded, rounded_picture, rounded_rect};
use crate::surface::Surface;
use crate::text;

const WIDTH: f32 = 300.0;
/// With a progress bar, and without.
const TALL: f32 = 160.0;
const SHORT: f32 = 132.0;
/// The room around the panel for its shadow.
const MARGIN: f32 = 20.0;
const RADIUS: f32 = 18.0;
/// The room between the menu bar and the panel, and at the screen's sides.
const GAP: f32 = 6.0;
/// The progress bar: its left edge, top and width.
const BAR: (f32, f32, f32) = (14.0, 88.0, 272.0);
const TIMER: usize = 1;
const TIMER_MS: u32 = 500;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Target {
    Button(Command),
    Progress,
}

struct State {
    hwnd: HWND,
    scale: f32,
    /// Where the panel hangs from: the middle of the item, at the bar's bottom edge.
    anchor: POINT,
    position: POINT,
    surface: Option<Surface>,
    now: NowPlaying,
    /// What was last heard of what's playing. `now` runs ahead of it after a click, until
    /// the app answers.
    heard: NowPlaying,
    /// The playing app's name; empty if Windows gives none.
    app: String,
    timeline: Option<Timeline>,
    /// The second the progress bar was last drawn at.
    second: i64,
    hovered: Option<Target>,
    pressed: Option<Target>,
    /// How far along the progress bar is being dragged, from 0 to 1.
    dragging: Option<f32>,
    done: bool,
    glass: crate::glass::Glass,
    /// It opened over an app: its glass is flat.
    flat: bool,
    /// What was on the screen where the panel opened, which its glass bends.
    behind: Option<crate::lens::Picture>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Shows the panel under `anchor` until it's put away. Does nothing while nothing plays.
pub fn show(anchor: POINT) {
    if STATE.with_borrow(|s| s.is_some()) {
        return;
    }
    let Some(now) = media::now_playing() else {
        return;
    };
    crate::win::register(crate::win::class(w!("LimaniPlayer"), player_proc));
    let Ok(hwnd) = crate::win::popup(
        WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
        w!("LimaniPlayer"),
        w!("Now Playing"),
    ) else {
        return;
    };
    let mut state = State {
        hwnd,
        scale: unsafe { GetDpiForSystem() } as f32 / 96.0,
        anchor,
        position: POINT::default(),
        surface: None,
        app: app_name(&now.app),
        heard: now.clone(),
        now,
        timeline: media::timeline(),
        second: 0,
        hovered: None,
        pressed: None,
        dragging: None,
        done: false,
        glass: crate::glass::Glass::new(crate::glass::PANEL),
        flat: false,
        behind: None,
    };
    state.lay_out();
    // Before anything of the panel shows.
    if crate::lens::on() {
        state.flat = crate::lens::over_app(state.outline());
        if !state.flat {
            let area = crate::lens::widened(state.outline());
            state.behind = crate::lens::behind(area, crate::lens::PANEL);
        }
    }
    state.draw();
    crate::win::raise(hwnd, SWP_SHOWWINDOW);
    state.glass.restack(hwnd);
    STATE.with_borrow_mut(|s| *s = Some(state));
    unsafe {
        let _ = SetForegroundWindow(hwnd);
        // Every click comes here, so one outside the panel puts it away.
        SetCapture(hwnd);
        crate::win::start_timer(hwnd, TIMER, TIMER_MS);
    }
    while !STATE.with_borrow(|s| s.as_ref().is_none_or(|s| s.done)) {
        if !crate::win::pump() {
            break;
        }
    }
    // Take the state away first: destroying the window sends it messages.
    let state = STATE.with_borrow_mut(|s| s.take());
    unsafe {
        let _ = ReleaseCapture();
        let _ = DestroyWindow(hwnd);
    }
    drop(state);
}

/// The name of the app with the ID `id`, as the Start menu has it.
fn app_name(id: &str) -> String {
    if id.is_empty() {
        return String::new();
    }
    let name = HSTRING::from(format!(r"shell:AppsFolder\{id}"));
    unsafe { SHCreateItemFromParsingName(&name, None) }
        .ok()
        .and_then(|item| crate::apps::display_name(&item, SIGDN_NORMALDISPLAY))
        .unwrap_or_else(|| name_from_id(id))
}

/// A name read out of an app ID the Start menu doesn't list, or nothing for one that says
/// nothing, as a browser's row of digits.
fn name_from_id(id: &str) -> String {
    // A packaged app: `Publisher.Name_hash!Entry`.
    let id = match id.split_once('!') {
        Some((package, _)) => package.split('_').next().unwrap_or(package),
        None => id,
    };
    let id = if id.to_lowercase().ends_with(".exe") {
        &id[..id.len() - 4]
    } else {
        id.rsplit('.').next().unwrap_or(id)
    };
    if id.len() >= 8 && id.chars().all(|c| c.is_ascii_hexdigit()) {
        return String::new();
    }
    id.to_owned()
}

/// Seconds as a clock reads them: 1:18, or 1:02:03 from an hour on.
fn clock(seconds: i64) -> String {
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

impl State {
    fn px(&self, v: f32) -> f32 {
        v * self.scale
    }

    fn height(&self) -> f32 {
        if self.timeline.is_some() { TALL } else { SHORT }
    }

    /// The panel itself on the screen, without the room for its shadow.
    fn outline(&self) -> RECT {
        let m = self.px(MARGIN).round() as i32;
        let left = self.position.x + m;
        let top = self.position.y + m;
        RECT {
            left,
            top,
            right: left + self.px(WIDTH).round() as i32,
            bottom: top + self.px(self.height()).round() as i32,
        }
    }

    /// Sizes the window and hangs it under the anchor, kept on the anchor's screen.
    fn lay_out(&mut self) {
        let m = self.px(MARGIN);
        let (w, h) = (self.px(WIDTH), self.px(self.height()));
        let screen = crate::shell::screen_at(self.anchor).monitor;
        let least = screen.left as f32 + self.px(GAP);
        let most = (screen.right as f32 - self.px(GAP) - w).max(least);
        let left = (self.anchor.x as f32 - w / 2.0).clamp(least, most);
        self.position = POINT {
            x: (left - m).round() as i32,
            y: (self.anchor.y as f32 + self.px(GAP) - m).round() as i32,
        };
        let size = ((w + 2.0 * m).round() as u32, (h + 2.0 * m).round() as u32);
        if self.surface.as_ref().is_none_or(|s| s.size() != size) {
            self.surface = Surface::new(size.0, size.1);
        }
    }

    /// The buttons' middles, from the panel's top left.
    fn buttons(&self) -> [(Command, f32, f32); 3] {
        let y = if self.timeline.is_some() {
            132.0
        } else {
            104.0
        };
        [
            (Command::Previous, WIDTH / 2.0 - 54.0, y),
            (Command::PlayPause, WIDTH / 2.0, y),
            (Command::Next, WIDTH / 2.0 + 54.0, y),
        ]
    }

    /// A point of the window from the panel's top left, at 100%.
    fn on_panel_at(&self, x: i32, y: i32) -> (f32, f32) {
        (
            x as f32 / self.scale - MARGIN,
            y as f32 / self.scale - MARGIN,
        )
    }

    fn on_panel(&self, x: i32, y: i32) -> bool {
        let (x, y) = self.on_panel_at(x, y);
        (0.0..WIDTH).contains(&x) && (0.0..self.height()).contains(&y)
    }

    fn target_at(&self, x: i32, y: i32) -> Option<Target> {
        let (x, y) = self.on_panel_at(x, y);
        if let Some(timeline) = self.timeline
            && timeline.can_seek
            && (BAR.0 - 6.0..BAR.0 + BAR.2 + 6.0).contains(&x)
            && (BAR.1 - 8.0..BAR.1 + 13.0).contains(&y)
        {
            return Some(Target::Progress);
        }
        self.buttons()
            .into_iter()
            .find(|&(_, cx, cy)| (x - cx).hypot(y - cy) <= 19.0)
            .map(|(command, ..)| Target::Button(command))
    }

    /// How far along the progress bar the window's `x` is, from 0 to 1.
    fn fraction_at(&self, x: i32) -> f32 {
        let (x, _) = self.on_panel_at(x, 0);
        ((x - BAR.0) / BAR.2).clamp(0.0, 1.0)
    }

    /// Seconds into the song to show: where it's dragged to, or where it is.
    fn elapsed(&self) -> f64 {
        let Some(timeline) = self.timeline else {
            return 0.0;
        };
        match self.dragging {
            Some(fraction) => f64::from(fraction) * timeline.length,
            None => timeline.position_at(media::ticks()),
        }
    }

    fn click(&mut self, command: Command) {
        media::send(command);
        // Shown at once; the app says so itself a moment later.
        if command == Command::PlayPause {
            self.now.playing = !self.now.playing;
        }
        self.draw();
    }

    /// Looks at what's playing again and draws what changed.
    fn refresh(&mut self) {
        let Some(heard) = media::now_playing() else {
            self.done = true;
            return;
        };
        let mut changed = false;
        if heard != self.heard {
            if heard.app != self.heard.app {
                self.app = app_name(&heard.app);
            }
            self.now = heard.clone();
            self.heard = heard;
            changed = true;
        }
        let timeline = media::timeline();
        if timeline != self.timeline {
            let grew = timeline.is_some() != self.timeline.is_some();
            self.timeline = timeline;
            changed = true;
            if grew {
                self.dragging = None;
                self.lay_out();
            }
        }
        if changed || self.elapsed() as i64 != self.second {
            self.draw();
        }
    }

    fn draw(&mut self) {
        self.second = self.elapsed() as i64;
        let Some(mut canvas) = self.render() else {
            return;
        };
        let Some(surface) = &self.surface else { return };
        let bar = crate::glass::Bar {
            left: self.px(MARGIN),
            top: self.px(MARGIN),
            width: self.px(WIDTH),
            height: self.px(self.height()),
            radius: self.px(RADIUS),
        };
        if let Some(behind) = &self.behind {
            let style = crate::lens::PANEL;
            crate::lens::paint(&mut canvas, behind, self.position, &bar, style, self.scale);
        }
        surface.present(self.hwnd, &canvas, self.position);
        let size = (canvas.width(), canvas.height());
        self.glass.set_flat(self.flat);
        self.glass.sync_panel(self.hwnd, self.position, size, bar);
    }

    fn render(&self) -> Option<Pixmap> {
        let m = self.px(MARGIN);
        let (w, h) = (self.px(WIDTH), self.px(self.height()));
        let mut canvas = Pixmap::new((w + 2.0 * m).round() as u32, (h + 2.0 * m).round() as u32)?;
        let radius = self.px(RADIUS);
        // Over glass, which draws the background, the panel is only kept clickable.
        if crate::glass::on() {
            let clear = Color::from_rgba8(0, 0, 0, 1);
            fill_rounded(&mut canvas, m, m, w, h, radius, clear);
        } else {
            let shadow = crate::render::Shadow {
                steps: 8,
                spread: self.px(1.5),
                drop: self.px(4.0),
                alpha: 9,
            };
            crate::render::shadow(&mut canvas, m, m, w, h, radius, shadow);
            let fill = crate::theme::rgba([34, 34, 38, 242], [246, 246, 248, 242]);
            fill_rounded(&mut canvas, m, m, w, h, radius, fill);
            if let Some(edge) = rounded_rect(m + 0.5, m + 0.5, w - 1.0, h - 1.0, radius) {
                crate::render::edge(&mut canvas, &edge, 40);
            }
        }

        let (left, top, side) = (m + self.px(14.0), m + self.px(14.0), self.px(60.0));
        match &self.now.art {
            Some(art) => rounded_picture(&mut canvas, art, left, top, side, self.px(9.0)),
            None => {
                let faint = crate::theme::ink(28);
                fill_rounded(&mut canvas, left, top, side, side, self.px(9.0), faint);
            }
        }
        let room = self.px(WIDTH - 88.0 - 14.0);
        for (words, size, bold, y, opacity) in [
            (&self.now.title, 13.5, true, 17.0, 1.0),
            (&self.now.artist, 12.0, false, 36.0, 0.65),
            (&self.app, 11.0, false, 54.0, 0.45),
        ] {
            let style = text::Style {
                size: self.px(size),
                bold,
            };
            if !words.is_empty()
                && let Some((image, _)) = text::render(words, &style, room as u32)
            {
                let (x, y) = (m + self.px(88.0), m + self.px(y));
                crate::render::blit_text(&mut canvas, &image, x.round(), y.round(), opacity);
            }
        }

        if let Some(timeline) = self.timeline {
            self.draw_progress(&mut canvas, timeline);
        }

        for (command, cx, cy) in self.buttons() {
            let (cx, cy) = (m + self.px(cx), m + self.px(cy));
            if self.hovered == Some(Target::Button(command)) {
                circle(&mut canvas, cx, cy, self.px(19.0), crate::theme::ink(30));
            }
            crate::control::draw_media_button(
                &mut canvas,
                cx,
                cy,
                self.px(1.1),
                command,
                self.now.playing,
                crate::theme::ink(235),
            );
        }
        Some(canvas)
    }

    /// The progress bar, with the time gone and the time left under it.
    fn draw_progress(&self, canvas: &mut Pixmap, timeline: Timeline) {
        let m = self.px(MARGIN);
        let (x, y, w) = (m + self.px(BAR.0), m + self.px(BAR.1), self.px(BAR.2));
        let held = self.dragging.is_some() || self.hovered == Some(Target::Progress);
        let thick = self.px(if held { 7.0 } else { 5.0 });
        let top = y + (self.px(5.0) - thick) / 2.0;
        fill_rounded(canvas, x, top, w, thick, thick / 2.0, crate::theme::ink(45));
        let elapsed = self.elapsed();
        let done = w * (elapsed / timeline.length) as f32;
        if done > 0.0 {
            let done = done.max(thick);
            fill_rounded(
                canvas,
                x,
                top,
                done,
                thick,
                thick / 2.0,
                crate::theme::ink(210),
            );
        }
        let style = text::Style {
            size: self.px(10.5),
            bold: false,
        };
        let gone = elapsed as i64;
        let left = format!("-{}", clock((timeline.length as i64 - gone).max(0)));
        for (words, end) in [(clock(gone), false), (left, true)] {
            if let Some((image, used)) = text::render(&words, &style, w as u32) {
                let at = if end { x + w - used as f32 } else { x };
                crate::render::blit_text(canvas, &image, at.round(), y + self.px(9.0), 0.55);
            }
        }
    }
}

fn with(run: impl FnOnce(&mut State)) {
    STATE.with(|state| {
        // A message that comes while the panel is busy drawing is left be.
        if let Ok(mut state) = state.try_borrow_mut()
            && let Some(state) = state.as_mut()
        {
            run(state);
        }
    });
}

unsafe extern "system" fn player_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let point = || crate::win::point(lparam);
    match message {
        WM_MOUSEMOVE => {
            let (x, y) = point();
            with(|s| {
                if s.dragging.is_some() {
                    s.dragging = Some(s.fraction_at(x));
                    s.draw();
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
        // A press off the panel puts it away; on the progress bar it starts a drag.
        WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
            let (x, y) = point();
            with(|s| {
                if !s.on_panel(x, y) {
                    if message == WM_LBUTTONDOWN {
                        crate::win::pressed_outside(crate::win::cursor());
                    }
                    s.done = true;
                    return;
                }
                if message == WM_LBUTTONDOWN {
                    s.pressed = s.target_at(x, y);
                    if s.pressed == Some(Target::Progress) {
                        s.dragging = Some(s.fraction_at(x));
                        s.draw();
                    }
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = point();
            with(|s| {
                let pressed = s.pressed.take();
                if let Some(fraction) = s.dragging.take() {
                    if let Some(timeline) = s.timeline {
                        media::seek(f64::from(fraction) * timeline.length);
                        s.timeline = media::timeline();
                    }
                    s.draw();
                    return;
                }
                if let Some(Target::Button(command)) = s.target_at(x, y)
                    && pressed == Some(Target::Button(command))
                {
                    s.click(command);
                }
            });
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == TIMER => {
            with(State::refresh);
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 => {
            with(|s| s.done = true);
            LRESULT(0)
        }
        WM_ACTIVATE if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE => {
            with(|s| s.done = true);
            LRESULT(0)
        }
        // Something else took the mouse (a menu, a switch of apps): put the panel away.
        WM_CAPTURECHANGED if lparam.0 as isize != hwnd.0 as isize => {
            with(|s| s.done = true);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_read_as_a_clock() {
        assert_eq!(clock(0), "0:00");
        assert_eq!(clock(78), "1:18");
        assert_eq!(clock(3723), "1:02:03");
    }

    #[test]
    fn an_app_the_start_menu_lacks_is_named_from_its_id() {
        assert_eq!(name_from_id("Spotify.exe"), "Spotify");
        assert_eq!(
            name_from_id("SpotifyAB.SpotifyMusic_zpd!Spotify"),
            "SpotifyMusic"
        );
        assert_eq!(name_from_id("com.squirrel.Discord.Discord"), "Discord");
        assert_eq!(name_from_id("Brave"), "Brave");
        assert_eq!(name_from_id("308046B0AF4A39CB"), "");
    }
}
