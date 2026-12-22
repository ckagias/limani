//! What Alert, Force Quit and About This PC share: a dark rounded panel with a soft shadow,
//! centred across the main screen and kept open by its own message loop, its centred and
//! wrapped text, and buttons that light up under the pointer and act when let go over them.

use tiny_skia::{Color, Pixmap};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, SWP_SHOWWINDOW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};
use windows::core::PCWSTR;

use crate::surface::Surface;
use crate::text;

/// Room around the panel for its shadow, in points.
pub const MARGIN: f32 = 24.0;
const BUTTON_TEXT: f32 = 13.0;

/// A dialog's window: where it is, how big, and what it's drawn on.
pub struct Dialog {
    pub hwnd: HWND,
    pub scale: f32,
    surface: Option<Surface>,
    position: POINT,
    /// The glass under the panel, and where the panel was last drawn.
    glass: std::cell::RefCell<crate::glass::Glass>,
    shape: std::cell::Cell<Option<crate::glass::Bar>>,
}

impl Dialog {
    /// A hidden window of `class`, which the caller has registered.
    pub fn new(class: PCWSTR, title: PCWSTR) -> Option<Self> {
        let hwnd = crate::win::popup(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            class,
            title,
        )
        .ok()?;
        Some(Self {
            hwnd,
            scale: unsafe { GetDpiForSystem() } as f32 / 96.0,
            surface: None,
            position: POINT::default(),
            glass: std::cell::RefCell::new(crate::glass::Glass::new(crate::glass::PANEL)),
            shape: std::cell::Cell::new(None),
        })
    }

    /// One with no window, for drawing previews.
    #[cfg(test)]
    pub fn offscreen() -> Self {
        Self {
            hwnd: HWND::default(),
            scale: 1.0,
            surface: None,
            position: POINT::default(),
            glass: std::cell::RefCell::new(crate::glass::Glass::new(crate::glass::PANEL)),
            shape: std::cell::Cell::new(None),
        }
    }

    pub fn px(&self, v: f32) -> i32 {
        (v * self.scale).round() as i32
    }

    /// The window's size for a panel `size` pixels big, with room for the shadow.
    pub fn window_size(&self, (width, height): (i32, i32)) -> (u32, u32) {
        let margin = self.px(MARGIN);
        ((width + 2 * margin) as u32, (height + 2 * margin) as u32)
    }

    /// Makes room for a panel `size` pixels big, centred across the main screen with its top
    /// `1 / down` of the way down, as macOS places its alerts.
    pub fn place(&mut self, size: (i32, i32), down: i32) {
        let (sw, sh) = self.window_size(size);
        self.surface = Surface::new(sw, sh);
        let margin = self.px(MARGIN);
        let screen = crate::shell::primary_screen().work;
        self.position = POINT {
            x: (screen.left + screen.right) / 2 - size.0 / 2 - margin,
            y: screen.top + (screen.bottom - screen.top) / down - margin,
        };
    }

    /// Puts what `paint` draws, at the window's size, on the screen.
    pub fn present(&self, paint: impl FnOnce(u32, u32) -> Option<Pixmap>) {
        let Some(surface) = &self.surface else { return };
        let (sw, sh) = surface.size();
        if let Some(canvas) = paint(sw, sh) {
            surface.present(self.hwnd, &canvas, self.position);
            if let Some(shape) = self.shape.get() {
                self.glass
                    .borrow_mut()
                    .sync_panel(self.hwnd, self.position, (sw, sh), shape);
            }
        }
    }

    /// A fresh picture the window's size: the shadow, then the panel, `size` pixels big with
    /// corners of `radius` points. Draw the rest from (margin, margin).
    pub fn panel(&self, (sw, sh): (u32, u32), size: (i32, i32), radius: f32) -> Option<Pixmap> {
        let mut canvas = Pixmap::new(sw, sh)?;
        let s = self.scale;
        let m = self.px(MARGIN) as f32;
        let (width, height) = (size.0 as f32, size.1 as f32);
        self.shape.set(Some(crate::glass::Bar {
            left: m,
            top: m,
            width,
            height,
            radius: radius * s,
        }));
        let panel =
            crate::render::rounded_rect(m + 0.5, m + 0.5, width - 1.0, height - 1.0, radius * s)?;
        let mut paint = tiny_skia::Paint::default();
        // Over glass, which draws the shadow, the panel and its edge, it's only kept clickable.
        if self.glass.borrow().shows() {
            paint.set_color(Color::from_rgba8(0, 0, 0, 1));
            crate::render::Canvas::fill_shape(&mut canvas, &panel, &paint);
            return Some(canvas);
        }
        crate::render::shadow(
            &mut canvas,
            m,
            m,
            width,
            height,
            radius * s,
            crate::render::Shadow {
                steps: 10,
                spread: 2.0 * s,
                drop: 6.0 * s,
                alpha: 10,
            },
        );
        paint.set_color(crate::theme::rgba([40, 40, 44, 245], [252, 252, 254, 245]));
        crate::render::Canvas::fill_shape(&mut canvas, &panel, &paint);
        crate::render::edge(&mut canvas, &panel, 40);
        Some(canvas)
    }

    /// A button: a rounded box with its label centred in it, at (x, y), `w` by `h` pixels.
    pub fn button(&self, canvas: &mut Pixmap, at: (f32, f32, f32, f32), label: &str, look: Look) {
        let (x, y, w, h) = at;
        let s = self.scale;
        let fill = match look {
            Look::Accent(Shown::Off) | Look::Grey(Shown::Pressed) => crate::theme::ink(30),
            Look::Accent(Shown::Pressed) => crate::theme::accent_pressed(255),
            Look::Accent(Shown::Hovered) => crate::theme::accent_hover(255),
            Look::Accent(Shown::Idle) => crate::theme::accent(255),
            Look::Grey(Shown::Hovered) => crate::theme::ink(64),
            Look::Grey(_) => crate::theme::ink(46),
        };
        crate::render::fill_rounded(canvas, x, y, w, h, 7.0 * s, fill);
        let style = text::Style {
            size: BUTTON_TEXT * s,
            bold: false,
        };
        if let Some((text, used)) = text::render(label, &style, w as u32) {
            let tx = x + (w - used as f32) / 2.0;
            let ty = y + (h - text.height() as f32) / 2.0;
            let opacity = if look == Look::Accent(Shown::Off) {
                0.4
            } else {
                1.0
            };
            // White on the accent, otherwise in ink.
            let accented = matches!(look, Look::Accent(shown) if shown != Shown::Off);
            crate::render::blit_text_on(canvas, &text, tx, ty, opacity, accented);
        }
    }
}

/// Shows a dialog's window in front of everything, with the keyboard. Call it with nothing
/// borrowed: the window hears about it at once.
pub fn show(hwnd: HWND) {
    // A menu or panel open underneath holds the mouse, and would take the clicks meant for
    // the dialog: it lets go, and closes.
    unsafe {
        let _ = ReleaseCapture();
    }
    crate::win::raise(hwnd, SWP_SHOWWINDOW);
    crate::running::activate(hwnd);
    unsafe {
        let _ = SetFocus(Some(hwnd));
    }
}

/// Destroys a dialog's window. Take its state away first: destroying it sends it messages.
pub fn close(hwnd: HWND) {
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

/// How a button looks: the accent for the one that acts, grey for the others.
#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    Accent(Shown),
    Grey(Shown),
}

/// A button's state as drawn.
#[derive(Clone, Copy, PartialEq)]
pub enum Shown {
    Idle,
    Hovered,
    Pressed,
    /// Can't be used now (accent buttons only).
    Off,
}

/// Which of a dialog's buttons is under the pointer and which is held down.
pub struct Buttons<T> {
    hovered: Option<T>,
    pressed: Option<T>,
}

impl<T: Copy + PartialEq> Default for Buttons<T> {
    fn default() -> Self {
        Self {
            hovered: None,
            pressed: None,
        }
    }
}

impl<T: Copy + PartialEq> Buttons<T> {
    /// How `button` is shown: pressed only while the pointer is still over it, as on macOS.
    pub fn shown(&self, button: T) -> Shown {
        match (self.hovered == Some(button), self.pressed == Some(button)) {
            (true, true) => Shown::Pressed,
            (true, false) => Shown::Hovered,
            _ => Shown::Idle,
        }
    }

    /// The pointer moved over `hit`; true if that changes what's lit.
    pub fn hover(&mut self, hit: Option<T>) -> bool {
        std::mem::replace(&mut self.hovered, hit) != hit
    }

    /// The mouse button went down over `hit`: holds it, keeping the mouse until it's let go.
    pub fn press(&mut self, hwnd: HWND, hit: Option<T>) {
        self.pressed = hit;
        self.hovered = hit;
        if hit.is_some() {
            unsafe { SetCapture(hwnd) };
        }
    }

    /// The mouse button came up over `hit`: the button chosen, if it's the one held.
    pub fn release(&mut self, hit: Option<T>) -> Option<T> {
        unsafe {
            let _ = ReleaseCapture();
        }
        self.pressed.take().filter(|&held| Some(held) == hit)
    }
}

/// Handles this thread's messages until `done` says so or the app quits; false if it quit.
pub fn run(mut done: impl FnMut() -> bool) -> bool {
    loop {
        if done() {
            return true;
        }
        if !crate::win::pump() {
            return false;
        }
    }
}

/// The distance from one line of `style` to the next.
pub fn line_height(style: &text::Style) -> i32 {
    (style.size * 1.45).ceil() as i32
}

/// Draws `line` with its middle at `cx`, at most `room` wide.
pub fn centred(
    canvas: &mut Pixmap,
    line: &str,
    style: &text::Style,
    room: u32,
    cx: f32,
    y: f32,
    opacity: f32,
) {
    if let Some((text, used)) = text::render(line, style, room) {
        crate::render::blit_text(canvas, &text, cx - used as f32 / 2.0, y, opacity);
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

    #[test]
    fn a_button_acts_only_when_let_go_over_it() {
        let mut buttons = Buttons::default();
        buttons.press(HWND::default(), Some(1));
        assert!(buttons.shown(1) == Shown::Pressed);
        assert!(buttons.hover(Some(2)));
        assert!(buttons.shown(1) == Shown::Idle);
        assert_eq!(buttons.release(Some(2)), None);
        buttons.press(HWND::default(), Some(1));
        assert_eq!(buttons.release(Some(1)), Some(1));
        assert!(!buttons.hover(Some(1)));
    }
}
