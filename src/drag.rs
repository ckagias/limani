//! An icon being dragged out of the dock: it floats under the pointer in a window of its own
//! that the pointer passes through, and goes up in a puff when it's dropped to be removed.

use std::time::Instant;

use tiny_skia::{Pixmap, PixmapPaint, Transform};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::WindowsAndMessaging::{
    SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, ShowWindow,
};

use crate::surface::Surface;

/// How long the puff of a removed icon lasts, in seconds.
const POOF_SECONDS: f32 = 0.3;
/// How much bigger the icon grows as it vanishes.
const POOF_GROWTH: f32 = 0.6;

pub struct Floating {
    hwnd: HWND,
    picture: Option<Pixmap>,
    surface: Option<Surface>,
    /// The picture's top-left on screen while it follows the pointer.
    at: Option<POINT>,
    poof: Option<Instant>,
}

impl Floating {
    pub fn new(hwnd: HWND) -> Self {
        Self {
            hwnd,
            picture: None,
            surface: None,
            at: None,
            poof: None,
        }
    }

    /// Starts showing `picture` with its top-left at `at`.
    pub fn show(&mut self, picture: Pixmap, at: POINT) {
        self.poof = None;
        self.surface = Surface::new(picture.width(), picture.height());
        self.picture = Some(picture);
        self.at = None;
        self.move_to(at);
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
        // Over the Dock, whose bar would hide it.
        crate::win::raise(self.hwnd, SWP_NOACTIVATE);
    }

    pub fn move_to(&mut self, at: POINT) {
        if self.at == Some(at) {
            return;
        }
        if let (Some(picture), Some(surface)) = (&self.picture, &self.surface) {
            surface.present(self.hwnd, picture, at);
        }
        self.at = Some(at);
    }

    pub fn hide(&mut self) {
        self.poof = None;
        self.picture = None;
        self.surface = None;
        self.at = None;
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    /// Makes the icon go up in a puff where it is, if it's showing.
    pub fn poof(&mut self) {
        let (Some(picture), Some(at)) = (&self.picture, self.at) else {
            return;
        };
        // Room for the icon to grow around its centre.
        let grown = |v: u32| (v as f32 * (1.0 + POOF_GROWTH)).ceil() as u32;
        let (width, height) = (grown(picture.width()), grown(picture.height()));
        self.surface = Surface::new(width, height);
        self.at = Some(POINT {
            x: at.x - (width - picture.width()) as i32 / 2,
            y: at.y - (height - picture.height()) as i32 / 2,
        });
        self.poof = Some(Instant::now());
        self.step(Instant::now());
    }

    pub fn poofing(&self) -> bool {
        self.poof.is_some()
    }

    /// Draws the puff as it is at `now`, and hides the window once it's over.
    pub fn step(&mut self, now: Instant) {
        let Some(started) = self.poof else { return };
        let t = now.duration_since(started).as_secs_f32() / POOF_SECONDS;
        if t >= 1.0 {
            self.hide();
            return;
        }
        let (Some(picture), Some(surface), Some(at)) = (&self.picture, &self.surface, self.at)
        else {
            self.hide();
            return;
        };
        let (width, height) = surface.size();
        let Some(mut canvas) = Pixmap::new(width, height) else {
            return;
        };
        let scale = 1.0 + POOF_GROWTH * t;
        let x = (width as f32 - picture.width() as f32 * scale) / 2.0;
        let y = (height as f32 - picture.height() as f32 * scale) / 2.0;
        let paint = PixmapPaint {
            opacity: 1.0 - t,
            quality: tiny_skia::FilterQuality::Bilinear,
            ..PixmapPaint::default()
        };
        canvas.draw_pixmap(
            0,
            0,
            picture.as_ref(),
            &paint,
            Transform::from_scale(scale, scale).post_translate(x, y),
            None,
        );
        surface.present(self.hwnd, &canvas, at);
    }
}

/// Where an icon dropped at `x` goes among icons centred at `centres` (left to right): the
/// number of them left of it.
pub fn insertion(centres: &[f32], x: f32) -> usize {
    centres.iter().filter(|&&c| c < x).count()
}

/// Moves the item at `from` to `to`, shifting the ones between.
pub fn move_item<T>(items: &mut Vec<T>, from: usize, to: usize) {
    if from >= items.len() || to >= items.len() || from == to {
        return;
    }
    let item = items.remove(from);
    items.insert(to, item);
}

/// Where what was at `at` is once the item at `from` has been moved to `to`, as `move_item`
/// does: the moved item goes to `to`, and those it passed step one place the other way.
pub fn after_move(at: usize, from: usize, to: usize) -> usize {
    if at == from {
        to
    } else if from < at && at <= to {
        at - 1
    } else if to <= at && at < from {
        at + 1
    } else {
        at
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn things_kept_by_place_follow_a_move() {
        let size = 6;
        for from in 0..size {
            for to in 0..size {
                let mut items: Vec<usize> = (0..size).collect();
                move_item(&mut items, from, to);
                for at in 0..size {
                    let now = items.iter().position(|&i| i == at).unwrap();
                    assert_eq!(after_move(at, from, to), now, "{at} {from}->{to}");
                }
            }
        }
    }

    #[test]
    fn drops_between_the_icons_either_side() {
        let centres = [10.0, 30.0, 50.0];
        assert_eq!(insertion(&centres, 0.0), 0);
        assert_eq!(insertion(&centres, 20.0), 1);
        assert_eq!(insertion(&centres, 49.0), 2);
        assert_eq!(insertion(&centres, 99.0), 3);
        assert_eq!(insertion(&[], 5.0), 0);
    }

    #[test]
    fn moving_shifts_the_others() {
        let mut v = vec!['a', 'b', 'c', 'd'];
        move_item(&mut v, 0, 2);
        assert_eq!(v, vec!['b', 'c', 'a', 'd']);
        move_item(&mut v, 3, 0);
        assert_eq!(v, vec!['d', 'b', 'c', 'a']);
        move_item(&mut v, 1, 1);
        assert_eq!(v, vec!['d', 'b', 'c', 'a']);
        move_item(&mut v, 9, 0);
        assert_eq!(v, vec!['d', 'b', 'c', 'a']);
    }
}
