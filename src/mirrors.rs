//! Pictures of the Dock on the other screens, for when it's to be on every one. The Dock
//! itself is on one screen; a picture of it at rest stands on each of the rest, and the
//! pointer reaching one brings the Dock there.

use tiny_skia::Pixmap;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOWNOACTIVATE, ShowWindow};

use crate::surface::Surface;
use crate::{glass, lens, tiles};

pub struct Mirror {
    pub hwnd: HWND,
    /// The screen it's to stand on; None while it isn't wanted.
    pub monitor: Option<RECT>,
    position: POINT,
    /// The picture last shown, before the glass was bent into it.
    plain: Option<Pixmap>,
    surface: Option<Surface>,
    pub glass: glass::Glass,
    pub lens: lens::Lens,
    tiles: tiles::Tiles,
    /// The window and the bar on the screen, while it shows.
    shown: Option<(RECT, RECT)>,
}

impl Mirror {
    /// `tiles_host` is a window of its own for the minimized windows' pictures.
    pub fn new(hwnd: HWND, tiles_host: HWND) -> Self {
        Self {
            hwnd,
            monitor: None,
            position: POINT::default(),
            plain: None,
            surface: None,
            glass: glass::Glass::new(glass::DOCK),
            lens: lens::Lens::new(lens::DOCK),
            tiles: tiles::Tiles::new(tiles_host),
            shown: None,
        }
    }

    /// Where the window and its bar are on the screen, while it shows.
    pub fn shown(&self) -> Option<(RECT, RECT)> {
        self.shown
    }

    /// Makes the next `present` draw again, though the picture handed to it is the same.
    pub fn stale(&mut self) {
        self.plain = None;
    }

    /// Shows `plain` at `position`, with `bar` the bar's shape inside it and `slots` the
    /// screen places of the minimized windows' tiles.
    pub fn present(
        &mut self,
        position: POINT,
        plain: Pixmap,
        bar: glass::Bar,
        slots: &[(HWND, RECT)],
    ) {
        let (width, height) = (plain.width(), plain.height());
        let area = RECT {
            left: position.x,
            top: position.y,
            right: position.x + width as i32,
            bottom: position.y + height as i32,
        };
        let same = self.shown.is_some()
            && position == self.position
            && (self.plain.as_ref())
                .is_some_and(|last| last.width() == width && last.data() == plain.data());
        if !same {
            let resized = (self.plain.as_ref())
                .is_none_or(|last| last.width() != width || last.height() != height);
            if resized || self.surface.is_none() {
                self.surface = Surface::new(width, height);
            }
            let Some(surface) = &self.surface else {
                return;
            };
            let mut canvas = plain.clone();
            let glassy = self.glass.shows() && !self.lens.solid();
            if glassy && lens::on() {
                let scale = bar.radius / 18.0;
                self.lens.paint(&mut canvas, position, &bar, scale);
            }
            if glassy && !self.glass.placed() {
                self.glass.sync(self.hwnd, Some(area), bar);
            }
            surface.present(self.hwnd, &canvas, position);
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            }
            self.glass
                .sync(self.hwnd, (!self.lens.solid()).then_some(area), bar);
            self.position = position;
            self.plain = Some(plain);
        }
        let on_screen = RECT {
            left: position.x + bar.left as i32,
            top: position.y + bar.top as i32,
            right: position.x + (bar.left + bar.width) as i32,
            bottom: position.y + (bar.top + bar.height) as i32,
        };
        self.shown = Some((area, on_screen));
        self.tiles.sync(slots, area, true);
        if !same {
            self.tiles.raise();
        }
    }

    pub fn hide(&mut self) {
        if self.shown.take().is_none() {
            return;
        }
        self.tiles.sync(&[], RECT::default(), false);
        self.glass.put_away();
        self.lens.stop();
        self.plain = None;
        self.surface = None;
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }
}
