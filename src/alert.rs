//! Alerts drawn the way macOS draws them, for questions like "Are you sure you want to shut
//! down your computer now?": a dark rounded panel near the top of the main screen with an
//! icon, a bold question, a line of detail and its buttons side by side, the one that acts in
//! in the accent colour. Return chooses it, Esc cancels. With a countdown, as on macOS, it acts by itself
//! once the time runs out.

use std::cell::RefCell;

use tiny_skia::{LineCap, Paint, PathBuilder, Pixmap, Stroke};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, IDC_ARROW, IDC_HAND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_SETCURSOR, WM_TIMER,
};
use windows::core::w;

use crate::dialog::{Buttons, Dialog, Look, MARGIN, line_height};
use crate::render::Canvas;
use crate::text;

/// What an alert asks.
pub struct Alert {
    pub title: String,
    /// The line under the title, given the seconds left when there's a countdown.
    pub message: Box<dyn Fn(Option<u32>) -> String>,
    /// The accent button's name, as "Shut Down".
    pub confirm: &'static str,
    /// The grey button's name, as "Cancel"; None when there's nothing to cancel.
    pub cancel: Option<&'static str>,
    /// A second thing to do, on a button of its own below the others.
    pub other: Option<&'static str>,
    /// Seconds until the alert acts by itself.
    pub countdown: Option<u32>,
    /// The picture at the top: an app's icon, or the power symbol if None.
    pub icon: Option<Pixmap>,
}

/// How an alert was answered: the button chosen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Answer {
    Cancel,
    Confirm,
    Other,
}

struct State {
    d: Dialog,
    alert: Alert,
    seconds: Option<u32>,
    buttons: Buttons<Answer>,
    answer: Option<Answer>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Panel width, in points.
const WIDTH: f32 = 272.0;
const ICON: f32 = 44.0;
const BUTTON_HEIGHT: f32 = 28.0;
const TIMER: usize = 1;
/// Keeps the Dock moving while the alert's loop runs in place of the main one.
const FRAME_TIMER: usize = 2;
const FRAME_MS: u32 = 15;

/// Whether an alert is on the screen. Only one shows at a time.
pub fn is_open() -> bool {
    STATE.with_borrow(|s| s.is_some())
}

/// Shows `alert` until it's answered, keeping the rest of the app running meanwhile. Returns
/// whether its action was chosen (or its countdown ran out).
pub fn ask(alert: Alert) -> bool {
    choose(alert) == Answer::Confirm
}

/// As `ask`, but says which button was chosen.
pub fn choose(alert: Alert) -> Answer {
    if STATE.with_borrow(|s| s.is_some()) {
        return Answer::Cancel;
    }
    crate::win::register(crate::win::class(w!("LimaniAlert"), alert_proc));
    let Some(d) = Dialog::new(w!("LimaniAlert"), w!("Limani")) else {
        return Answer::Cancel;
    };
    let hwnd = d.hwnd;
    let seconds = alert.countdown;
    let mut state = State {
        d,
        alert,
        seconds,
        buttons: Buttons::default(),
        answer: None,
    };
    state.d.place(state.size(), 4);
    state.draw();
    STATE.with_borrow_mut(|s| *s = Some(state));
    crate::dialog::show(hwnd);
    crate::win::start_timer(hwnd, FRAME_TIMER, FRAME_MS);
    if seconds.is_some() {
        crate::win::start_timer(hwnd, TIMER, 1000);
    }
    let mut answer = None;
    crate::dialog::run(|| {
        answer = STATE.with_borrow(|s| s.as_ref().and_then(|s| s.answer));
        answer.is_some()
    });
    STATE.with_borrow_mut(|s| *s = None);
    crate::dialog::close(hwnd);
    answer.unwrap_or(Answer::Cancel)
}

impl State {
    fn px(&self, v: f32) -> i32 {
        self.d.px(v)
    }

    fn title_lines(&self) -> Vec<String> {
        crate::dialog::wrap(&self.alert.title, &self.title_style(), self.text_width())
    }

    fn message_lines(&self) -> Vec<String> {
        crate::dialog::wrap(
            &(self.alert.message)(self.seconds),
            &self.message_style(),
            self.text_width(),
        )
    }

    fn title_style(&self) -> text::Style {
        text::Style {
            size: 13.0 * self.d.scale,
            bold: true,
        }
    }

    fn message_style(&self) -> text::Style {
        text::Style {
            size: 11.5 * self.d.scale,
            bold: false,
        }
    }

    fn text_width(&self) -> u32 {
        self.px(WIDTH - 40.0) as u32
    }

    /// Where the buttons start, from the panel's top.
    fn buttons_top(&self) -> i32 {
        let title = self.title_lines().len().max(1) as i32 * line_height(&self.title_style());
        // Room for a message one line longer than now, so the countdown never resizes it.
        let message =
            (self.message_lines().len() as i32).max(2) * line_height(&self.message_style());
        self.px(20.0 + ICON + 14.0) + title + self.px(6.0) + message + self.px(18.0)
    }

    /// Panel size in pixels.
    fn size(&self) -> (i32, i32) {
        let other = match self.alert.other {
            Some(_) => self.px(BUTTON_HEIGHT + 8.0),
            None => 0,
        };
        (
            self.px(WIDTH),
            self.buttons_top() + self.px(BUTTON_HEIGHT + 16.0) + other,
        )
    }

    /// Each button with its name, left edge, top and width, from the panel's top left.
    fn button_spans(&self) -> Vec<(Answer, &'static str, i32, i32, i32)> {
        let (side, gap) = (self.px(16.0), self.px(8.0));
        let whole = self.px(WIDTH) - 2 * side;
        let each = (whole - gap) / 2;
        let top = self.buttons_top();
        let confirm = self.alert.confirm;
        let mut spans = match self.alert.cancel {
            Some(cancel) => vec![
                (Answer::Cancel, cancel, side, top, each),
                (Answer::Confirm, confirm, side + each + gap, top, each),
            ],
            None => vec![(Answer::Confirm, confirm, side, top, whole)],
        };
        if let Some(other) = self.alert.other {
            let below = top + self.px(BUTTON_HEIGHT + 8.0);
            spans.push((Answer::Other, other, side, below, whole));
        }
        spans
    }

    /// The button at a point in the window.
    fn button_at(&self, x: i32, y: i32) -> Option<Answer> {
        let margin = self.px(MARGIN);
        let (x, y) = (x - margin, y - margin);
        let height = self.px(BUTTON_HEIGHT);
        self.button_spans()
            .into_iter()
            .find(|&(_, _, left, top, width)| {
                x >= left && x < left + width && y >= top && y < top + height
            })
            .map(|(button, ..)| button)
    }

    fn draw(&self) {
        self.d.present(|sw, sh| self.paint(sw, sh));
    }

    fn paint(&self, sw: u32, sh: u32) -> Option<Pixmap> {
        let size = self.size();
        let mut canvas = self.d.panel((sw, sh), size, 12.0)?;
        let s = self.d.scale;
        let m = self.px(MARGIN) as f32;
        let width = size.0 as f32;

        match &self.alert.icon {
            Some(icon) => {
                let size = ICON * s;
                let x = m + (width - size) / 2.0;
                crate::render::draw_scaled(&mut canvas, icon, x, m + 20.0 * s, size, 1.0);
            }
            None => draw_power(
                &mut canvas,
                m + width / 2.0,
                m + (20.0 + ICON / 2.0) * s,
                ICON * s,
            ),
        }

        // The question, then the detail, each line centred.
        let mut y = m + (20.0 + ICON + 14.0) * s;
        for (lines, style) in [
            (self.title_lines(), self.title_style()),
            (self.message_lines(), self.message_style()),
        ] {
            for line in lines {
                let room = self.text_width();
                crate::dialog::centred(&mut canvas, &line, &style, room, m + width / 2.0, y, 1.0);
                y += line_height(&style) as f32;
            }
            y += 6.0 * s;
        }

        for (button, label, left, top, w) in self.button_spans() {
            let shown = self.buttons.shown(button);
            let look = match button {
                Answer::Confirm => Look::Accent(shown),
                _ => Look::Grey(shown),
            };
            let at = (m + left as f32, m + top as f32, w as f32, BUTTON_HEIGHT * s);
            self.d.button(&mut canvas, at, label, look);
        }
        Some(canvas)
    }
}

/// A power symbol: a ring open at the top, with a bar through the gap.
fn draw_power(canvas: &mut Pixmap, cx: f32, cy: f32, size: f32) {
    let mut paint = Paint::default();
    paint.set_color(crate::theme::ink(230));
    let stroke = Stroke {
        width: size * 0.09,
        line_cap: LineCap::Round,
        ..Stroke::default()
    };
    let r = size * 0.38;
    let mut ring = PathBuilder::new();
    let (from, to) = (-90.0f32 + 40.0, 270.0f32 - 40.0);
    let steps = 48;
    for i in 0..=steps {
        let angle = (from + (to - from) * i as f32 / steps as f32).to_radians();
        let (x, y) = (cx + r * angle.cos(), cy + r * angle.sin());
        if i == 0 {
            ring.move_to(x, y);
        } else {
            ring.line_to(x, y);
        }
    }
    ring.move_to(cx, cy - r * 1.18);
    ring.line_to(cx, cy - r * 0.2);
    if let Some(path) = ring.finish() {
        canvas.stroke_shape(&path, &paint, &stroke);
    }
}

/// Runs `f` on the alert's state, if it's showing; never while it's already borrowed.
fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok()?.as_mut().map(f))
}

unsafe extern "system" fn alert_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let point = || crate::win::point(lparam);
    match message {
        WM_KEYDOWN => {
            let key = wparam.0 as u16;
            if key == VK_RETURN.0 || key == VK_ESCAPE.0 {
                let answer = if key == VK_RETURN.0 {
                    Answer::Confirm
                } else {
                    Answer::Cancel
                };
                with(|s| s.answer = Some(answer));
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = point();
            with(|s| {
                if s.buttons.hover(s.button_at(x, y)) {
                    s.draw();
                }
            });
            LRESULT(0)
        }
        // A hand over what can be clicked, as in the rest of Limani.
        WM_SETCURSOR if crate::win::over_inside(lparam) => {
            let (x, y) = crate::win::cursor_in(hwnd);
            let over = with(|s| s.button_at(x, y).is_some()).unwrap_or(false);
            crate::win::show_pointer(if over { IDC_HAND } else { IDC_ARROW })
        }
        WM_LBUTTONDOWN => {
            let (x, y) = point();
            with(|s| {
                s.buttons.press(hwnd, s.button_at(x, y));
                s.draw();
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = point();
            with(|s| {
                if let Some(button) = s.buttons.release(s.button_at(x, y)) {
                    s.answer = Some(button);
                }
                s.draw();
            });
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == FRAME_TIMER => {
            crate::step_frame();
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == TIMER => {
            with(|s| match s.seconds {
                Some(left) if left > 1 => {
                    s.seconds = Some(left - 1);
                    s.draw();
                }
                Some(_) => s.answer = Some(Answer::Confirm),
                None => {}
            });
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "writes alert.png and alert-icon.png"]
    fn preview_alert() {
        for (file, icon, hovered, other) in [
            ("alert.png", None, Some(Answer::Confirm), None),
            (
                "alert-icon.png",
                Pixmap::load_png("assets/limani.png").ok(),
                Some(Answer::Cancel),
                Some("Uninstall Limani"),
            ),
        ] {
            let mut state = State {
                d: Dialog::offscreen(),
                alert: Alert {
                    title: "Are you sure you want to shut down your computer now?".to_owned(),
                    message: Box::new(|left| {
                        format!(
                            "If you do nothing, the computer will shut down in {} seconds.",
                            left.unwrap_or(0)
                        )
                    }),
                    confirm: "Shut Down",
                    cancel: Some("Cancel"),
                    other,
                    countdown: Some(60),
                    icon,
                },
                seconds: Some(42),
                buttons: Buttons::default(),
                answer: None,
            };
            state.buttons.hover(hovered);
            let (sw, sh) = state.d.window_size(state.size());
            let canvas = state.paint(sw, sh).unwrap();
            canvas.save_png(file).unwrap();
        }
    }
}
