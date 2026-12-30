//! The app's name, shown above the icon under the pointer. It has a window of its own that
//! the pointer passes straight through, so it can be wider than the dock and never takes the
//! hover away from the icon below it.

use crate::settings::DockSide;
use tiny_skia::{Paint, Pixmap, Stroke};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOWNOACTIVATE, ShowWindow};

use crate::render::Canvas;
use crate::render::rounded_rect;
use crate::surface::Surface;
use crate::text;

/// Which edge of the label is pinned, and where.
enum Edge {
    Bottom(i32),
    Top(i32),
    /// Its left side at the point across, its middle at this height.
    Left(i32),
    /// Its right side at the point across, its middle at this height.
    Right(i32),
}

pub struct Label {
    hwnd: HWND,
    scale: f32,
    /// The text the current picture shows.
    text: String,
    picture: Option<(Pixmap, Surface)>,
    /// Where the label is on screen, if it's showing.
    shown_at: Option<POINT>,
    glass: crate::glass::Glass,
    /// Whether the current picture was drawn for glass.
    drawn_for_glass: bool,
}

impl Label {
    pub fn new(hwnd: HWND, scale: f32) -> Self {
        Self {
            hwnd,
            scale,
            text: String::new(),
            picture: None,
            shown_at: None,
            glass: crate::glass::Glass::new(crate::glass::LABEL),
            drawn_for_glass: false,
        }
    }

    pub fn set_scale(&mut self, scale: f32) {
        self.hide();
        self.scale = scale;
        self.text.clear();
        self.picture = None;
    }

    /// Shows `text` centred above `center_x`, its bottom edge at `bottom`, kept on `screen`.
    pub fn show(&mut self, text: &str, center_x: i32, bottom: i32, screen: &RECT) {
        self.place(text, center_x, Edge::Bottom(bottom), screen);
    }

    /// Shows `text` centred below `center_x`, its top edge at `top`, kept on `screen`.
    pub fn show_below(&mut self, text: &str, center_x: i32, top: i32, screen: &RECT) {
        self.place(text, center_x, Edge::Top(top), screen);
    }

    /// Shows `text` just off a Dock along `side`: above `point`, or beside it, level with it.
    pub fn show_off(&mut self, text: &str, point: POINT, side: DockSide, screen: &RECT) {
        match side {
            DockSide::Bottom => self.show(text, point.x, point.y, screen),
            DockSide::Left => self.place(text, point.x, Edge::Left(point.y), screen),
            DockSide::Right => self.place(text, point.x, Edge::Right(point.y), screen),
        }
    }

    fn place(&mut self, text: &str, center_x: i32, edge: Edge, screen: &RECT) {
        if text.is_empty() {
            self.hide();
            return;
        }
        let glass = self.glass.shows();
        let redrawn = text != self.text || self.picture.is_none() || glass != self.drawn_for_glass;
        if redrawn {
            self.text = text.to_owned();
            self.drawn_for_glass = glass;
            self.picture = self.draw(text, glass);
        }
        let Some((pixmap, surface)) = &self.picture else {
            self.hide();
            return;
        };
        let (width, height) = (pixmap.width() as i32, pixmap.height() as i32);
        let margin = (4.0 * self.scale).round() as i32;
        // Beside a point, `center_x` is the side of the label that touches it.
        let left = match edge {
            Edge::Left(_) => center_x,
            Edge::Right(_) => center_x - width,
            _ => center_x - width / 2,
        };
        let left = left
            .min(screen.right - margin - width)
            .max(screen.left + margin);
        let at = POINT {
            x: left,
            y: match edge {
                Edge::Bottom(bottom) => bottom - height,
                Edge::Top(top) => top,
                Edge::Left(middle) | Edge::Right(middle) => middle - height / 2,
            },
        };
        if redrawn || self.shown_at != Some(at) {
            surface.present(self.hwnd, pixmap, at);
            let bar = crate::glass::Bar {
                left: 0.5,
                top: 0.5,
                width: width as f32 - 1.0,
                height: height as f32 - 1.0,
                radius: 7.0 * self.scale,
            };
            let size = (width as u32, height as u32);
            self.glass.sync_panel(self.hwnd, at, size, bar);
        }
        if self.shown_at.is_none() {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            }
        }
        self.shown_at = Some(at);
    }

    pub fn hide(&mut self) {
        if self.shown_at.take().is_some() {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
        self.glass.hide();
    }

    /// The label's picture: over `glass`, which draws its background, only the text.
    fn draw(&self, text: &str, glass: bool) -> Option<(Pixmap, Surface)> {
        let px = |v: f32| v * self.scale;
        let style = text::Style {
            size: px(13.0),
            bold: false,
        };
        let (glyphs, used) = text::render(text, &style, px(320.0).round() as u32)?;
        let (pad_x, pad_y) = (px(10.0).round(), px(3.0).round());
        let width = used as f32 + 2.0 * pad_x;
        let height = glyphs.height() as f32 + 2.0 * pad_y;
        let mut pixmap = Pixmap::new(width.ceil() as u32, height.ceil() as u32)?;

        let mut paint = Paint::default();
        let inset = 0.5;
        let shape = rounded_rect(
            inset,
            inset,
            width - 2.0 * inset,
            height - 2.0 * inset,
            px(7.0),
        )?;
        // The same look as the bar, a little more solid so the text reads over anything.
        if !glass {
            paint.set_color(crate::theme::rgba([28, 28, 32, 215], [240, 240, 242, 215]));
            pixmap.fill_shape(&shape, &paint);
            paint.set_color(crate::theme::ink(40));
            let stroke = Stroke {
                width: 1.0,
                ..Stroke::default()
            };
            pixmap.stroke_shape(&shape, &paint, &stroke);
        }
        crate::render::blit_text(&mut pixmap, &glyphs, pad_x, pad_y, 1.0);

        let surface = Surface::new(pixmap.width(), pixmap.height())?;
        Some((pixmap, surface))
    }
}
