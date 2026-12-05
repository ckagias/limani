//! Alerts drawn the way macOS draws them, for questions like "Are you sure you want to shut
//! down your computer now?": a dark rounded panel near the top of the main screen with an
//! icon, a bold question, a line of detail and two buttons side by side, the one that acts in
//! blue. Return chooses it, Esc cancels. With a countdown, as on macOS, it acts by itself
//! once the time runs out.

use std::cell::RefCell;
use std::sync::Once;

use tiny_skia::{
    Color, FillRule, LineCap, Paint, PathBuilder, Pixmap, PixmapPaint, Stroke, Transform,
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, SetFocus, VK_ESCAPE, VK_RETURN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, HWND_TOPMOST,
    IDC_ARROW, KillTimer, LoadCursorW, MSG, PostQuitMessage, RegisterClassExW, SWP_NOMOVE,
    SWP_NOSIZE, SWP_SHOWWINDOW, SetForegroundWindow, SetTimer, SetWindowPos, TranslateMessage,
    WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::w;

use crate::render::rounded_rect;
use crate::surface::Surface;
use crate::text;

/// What an alert asks.
pub struct Alert {
    pub title: String,
    /// The line under the title, given the seconds left when there's a countdown.
    pub message: fn(Option<u32>) -> String,
    /// The blue button's name, as "Shut Down".
    pub confirm: &'static str,
    /// Seconds until the alert acts by itself.
    pub countdown: Option<u32>,
    /// The picture at the top: an app's icon, or the power symbol if None.
    pub icon: Option<Pixmap>,
}

#[derive(Clone, Copy, PartialEq)]
enum Button {
    Cancel,
    Confirm,
}

struct State {
    hwnd: HWND,
    alert: Alert,
    surface: Option<Surface>,
    scale: f32,
    position: POINT,
    seconds: Option<u32>,
    hovered: Option<Button>,
    pressed: Option<Button>,
    answer: Option<bool>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Panel width, in points.
const WIDTH: f32 = 272.0;
/// Room around the panel for its shadow, in points.
const MARGIN: f32 = 24.0;
const ICON: f32 = 44.0;
const BUTTON_HEIGHT: f32 = 28.0;
const TIMER: usize = 1;

/// Shows `alert` until it's answered, keeping the rest of the app running meanwhile. Returns
/// whether its action was chosen (or its countdown ran out).
pub fn ask(alert: Alert) -> bool {
    if STATE.with_borrow(|s| s.is_some()) {
        return false;
    }
    register_class();
    let scale = unsafe { GetDpiForSystem() } as f32 / 96.0;
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            w!("LimaniAlert"),
            w!("Limani"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            GetModuleHandleW(None).ok().map(Into::into),
            None,
        )
    }) else {
        return false;
    };
    let seconds = alert.countdown;
    let mut state = State {
        hwnd,
        alert,
        surface: None,
        scale,
        position: POINT::default(),
        seconds,
        hovered: None,
        pressed: None,
        answer: None,
    };
    let (width, height) = state.size();
    let margin = state.px(MARGIN);
    state.surface = Surface::new((width + 2 * margin) as u32, (height + 2 * margin) as u32);
    // Centred across the main screen, a third of the way down, as macOS places its alerts.
    let screen = unsafe {
        let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(monitor, &mut info);
        info.rcWork
    };
    state.position = POINT {
        x: (screen.left + screen.right) / 2 - width / 2 - margin,
        y: screen.top + (screen.bottom - screen.top) / 4 - margin,
    };
    state.draw();
    STATE.with_borrow_mut(|s| *s = Some(state));
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
        );
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
        if seconds.is_some() {
            SetTimer(Some(hwnd), TIMER, 1000, None);
        }
    }
    let answer = loop {
        if let Some(answer) = STATE.with_borrow(|s| s.as_ref().and_then(|s| s.answer)) {
            break answer;
        }
        let mut msg = MSG::default();
        let got = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if got.0 <= 0 {
            // Leave the quit for the app's own loop.
            unsafe { PostQuitMessage(msg.wParam.0 as i32) };
            break false;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    };
    // Take the state away first: destroying the window sends it messages.
    STATE.with_borrow_mut(|s| *s = None);
    unsafe {
        let _ = KillTimer(Some(hwnd), TIMER);
        let _ = DestroyWindow(hwnd);
    }
    answer
}

impl State {
    fn px(&self, v: f32) -> i32 {
        (v * self.scale).round() as i32
    }

    fn title_lines(&self) -> Vec<String> {
        wrap(&self.alert.title, &self.title_style(), self.text_width())
    }

    fn message_lines(&self) -> Vec<String> {
        wrap(
            &(self.alert.message)(self.seconds),
            &self.message_style(),
            self.text_width(),
        )
    }

    fn title_style(&self) -> text::Style {
        text::Style {
            size: 13.0 * self.scale,
            bold: true,
        }
    }

    fn message_style(&self) -> text::Style {
        text::Style {
            size: 11.5 * self.scale,
            bold: false,
        }
    }

    fn text_width(&self) -> u32 {
        self.px(WIDTH - 40.0) as u32
    }

    fn line_height(style: &text::Style) -> i32 {
        (style.size * 1.45).ceil() as i32
    }

    /// Where the buttons start, from the panel's top.
    fn buttons_top(&self) -> i32 {
        let title = self.title_lines().len().max(1) as i32 * Self::line_height(&self.title_style());
        // Room for a message one line longer than now, so the countdown never resizes it.
        let message =
            (self.message_lines().len() as i32).max(2) * Self::line_height(&self.message_style());
        self.px(20.0 + ICON + 14.0) + title + self.px(6.0) + message + self.px(18.0)
    }

    /// Panel size in pixels.
    fn size(&self) -> (i32, i32) {
        (
            self.px(WIDTH),
            self.buttons_top() + self.px(BUTTON_HEIGHT + 16.0),
        )
    }

    /// Each button's left edge and width, from the panel's left.
    fn button_spans(&self) -> [(Button, i32, i32); 2] {
        let (width, _) = self.size();
        let (side, gap) = (self.px(16.0), self.px(8.0));
        let each = (width - 2 * side - gap) / 2;
        [
            (Button::Cancel, side, each),
            (Button::Confirm, side + each + gap, each),
        ]
    }

    /// The button at a point in the window.
    fn button_at(&self, x: i32, y: i32) -> Option<Button> {
        let margin = self.px(MARGIN);
        let (x, y) = (x - margin, y - margin);
        let top = self.buttons_top();
        if y < top || y >= top + self.px(BUTTON_HEIGHT) {
            return None;
        }
        self.button_spans()
            .into_iter()
            .find(|&(_, left, width)| x >= left && x < left + width)
            .map(|(button, _, _)| button)
    }

    fn draw(&self) {
        let Some(surface) = &self.surface else { return };
        let (sw, sh) = surface.size();
        let Some(mut canvas) = Pixmap::new(sw, sh) else {
            return;
        };
        let s = self.scale;
        let m = self.px(MARGIN) as f32;
        let (width, height) = self.size();
        let (width, height) = (width as f32, height as f32);
        let id = Transform::identity();
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };

        // A soft shadow, a little below the panel.
        for i in 0..10 {
            let grow = (10 - i) as f32 * 2.0 * s;
            if let Some(shape) = rounded_rect(
                m - grow,
                m - grow + 6.0 * s,
                width + 2.0 * grow,
                height + 2.0 * grow,
                12.0 * s + grow,
            ) {
                paint.set_color(Color::from_rgba8(0, 0, 0, 10));
                canvas.fill_path(&shape, &paint, FillRule::Winding, id, None);
            }
        }
        let Some(panel) = rounded_rect(m + 0.5, m + 0.5, width - 1.0, height - 1.0, 12.0 * s)
        else {
            return;
        };
        paint.set_color(Color::from_rgba8(40, 40, 44, 245));
        canvas.fill_path(&panel, &paint, FillRule::Winding, id, None);
        paint.set_color(Color::from_rgba8(255, 255, 255, 40));
        canvas.stroke_path(
            &panel,
            &paint,
            &Stroke {
                width: 1.0,
                ..Stroke::default()
            },
            id,
            None,
        );

        match &self.alert.icon {
            Some(icon) => {
                let size = ICON * s;
                let scale = size / icon.width().max(icon.height()).max(1) as f32;
                let paint = PixmapPaint {
                    quality: tiny_skia::FilterQuality::Bicubic,
                    ..PixmapPaint::default()
                };
                canvas.draw_pixmap(
                    0,
                    0,
                    icon.as_ref(),
                    &paint,
                    Transform::from_scale(scale, scale)
                        .post_translate(m + (width - size) / 2.0, m + 20.0 * s),
                    None,
                );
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
                if let Some((text, used)) = text::render(&line, &style, self.text_width()) {
                    let x = m + (width - used as f32) / 2.0;
                    canvas.draw_pixmap(
                        x.round() as i32,
                        y.round() as i32,
                        text.as_ref(),
                        &PixmapPaint::default(),
                        id,
                        None,
                    );
                }
                y += Self::line_height(&style) as f32;
            }
            y += 6.0 * s;
        }

        let top = m + self.buttons_top() as f32;
        let label_style = text::Style {
            size: 13.0 * s,
            bold: false,
        };
        for (button, left, w) in self.button_spans() {
            let lit = self.hovered == Some(button);
            let down = lit && self.pressed == Some(button);
            let (r, g, b, a) = match (button, down, lit) {
                (Button::Confirm, true, _) => (0, 100, 210, 255),
                (Button::Confirm, _, true) => (40, 150, 255, 255),
                (Button::Confirm, _, _) => (10, 132, 255, 255),
                (Button::Cancel, true, _) => (255, 255, 255, 30),
                (Button::Cancel, _, true) => (255, 255, 255, 64),
                (Button::Cancel, _, _) => (255, 255, 255, 46),
            };
            let x = m + left as f32;
            if let Some(shape) = rounded_rect(x, top, w as f32, BUTTON_HEIGHT * s, 7.0 * s) {
                paint.set_color(Color::from_rgba8(r, g, b, a));
                canvas.fill_path(&shape, &paint, FillRule::Winding, id, None);
            }
            let label = match button {
                Button::Cancel => "Cancel",
                Button::Confirm => self.alert.confirm,
            };
            if let Some((text, used)) = text::render(label, &label_style, w as u32) {
                let tx = x + (w as f32 - used as f32) / 2.0;
                let ty = top + (BUTTON_HEIGHT * s - text.height() as f32) / 2.0;
                canvas.draw_pixmap(
                    tx.round() as i32,
                    ty.round() as i32,
                    text.as_ref(),
                    &PixmapPaint::default(),
                    id,
                    None,
                );
            }
        }
        surface.present(self.hwnd, &canvas, self.position);
    }
}

/// A power symbol: a ring open at the top, with a bar through the gap.
fn draw_power(canvas: &mut Pixmap, cx: f32, cy: f32, size: f32) {
    let mut paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    paint.set_color(Color::from_rgba8(255, 255, 255, 230));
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
        canvas.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

/// Breaks `text` into lines no wider than `width` in `style`.
pub fn wrap(text: &str, style: &text::Style, width: u32) -> Vec<String> {
    let fits =
        |line: &str| text::render(line, style, 4 * width).is_some_and(|(_, used)| used <= width);
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let longer = if line.is_empty() {
            word.to_owned()
        } else {
            format!("{line} {word}")
        };
        if line.is_empty() || fits(&longer) {
            line = longer;
        } else {
            lines.push(std::mem::replace(&mut line, word.to_owned()));
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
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
    let point = || {
        (
            (lparam.0 & 0xFFFF) as i16 as i32,
            ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
        )
    };
    match message {
        WM_KEYDOWN => {
            let key = wparam.0 as u16;
            if key == VK_RETURN.0 || key == VK_ESCAPE.0 {
                with(|s| s.answer = Some(key == VK_RETURN.0));
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = point();
            with(|s| {
                let hovered = s.button_at(x, y);
                if hovered != s.hovered {
                    s.hovered = hovered;
                    s.draw();
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = point();
            let on = with(|s| {
                s.pressed = s.button_at(x, y);
                s.hovered = s.pressed;
                s.draw();
                s.pressed.is_some()
            });
            if on == Some(true) {
                unsafe { SetCapture(hwnd) };
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = point();
            with(|s| {
                let pressed = s.pressed.take();
                if pressed.is_some() && pressed == s.button_at(x, y) {
                    s.answer = Some(pressed == Some(Button::Confirm));
                }
                s.draw();
            });
            unsafe {
                let _ = ReleaseCapture();
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == TIMER => {
            with(|s| match s.seconds {
                Some(left) if left > 1 => {
                    s.seconds = Some(left - 1);
                    s.draw();
                }
                Some(_) => s.answer = Some(true),
                None => {}
            });
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

fn register_class() {
    static REGISTER: Once = Once::new();
    REGISTER.call_once(|| unsafe {
        let Ok(instance) = GetModuleHandleW(None) else {
            return;
        };
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(alert_proc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: w!("LimaniAlert"),
            ..Default::default()
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_text_wraps_and_short_text_stays_whole() {
        let style = text::Style {
            size: 13.0,
            bold: true,
        };
        let lines = wrap(
            "Are you sure you want to shut down your computer now?",
            &style,
            232,
        );
        assert!(lines.len() >= 2, "{lines:?}");
        assert_eq!(
            lines.join(" "),
            "Are you sure you want to shut down your computer now?"
        );
        assert_eq!(wrap("Short", &style, 232), ["Short"]);
    }
}
