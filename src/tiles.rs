//! Minimized windows as tiles of their own in the Dock, past the divider, as macOS shows them
//! unless "Minimize windows into application icon" is on. Each tile shows the window's own
//! picture, which the desktop compositor keeps for minimized windows: a compositor thumbnail
//! of it is placed over the tile's slot on a window with no surface of its own, which lets
//! clicks through to the Dock underneath. The thumbnails follow the slots as the Dock
//! magnifies, slides and moves.

use windows::Win32::Foundation::{HWND, RECT, SIZE};
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_VISIBLE,
    DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail,
    DwmUpdateThumbnailProperties,
};
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_TOPMOST, SW_HIDE, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetWindowPos, ShowWindow,
};

pub struct Tiles {
    /// The surfaceless window the thumbnails are drawn on.
    host: HWND,
    thumbs: Vec<Thumb>,
    /// Where the host is on screen, and whether it's showing.
    placed: Option<RECT>,
}

struct Thumb {
    window: HWND,
    id: isize,
    source: SIZE,
}

impl Tiles {
    pub fn new(host: HWND) -> Self {
        Self {
            host,
            thumbs: Vec::new(),
            placed: None,
        }
    }

    /// Shows each window of `tiles` over its slot (screen rectangles), the host covering
    /// `area`; with `shown` false, or no tiles, nothing shows.
    pub fn sync(&mut self, tiles: &[(HWND, RECT)], area: RECT, shown: bool) {
        // Thumbnails for windows no longer tiles go.
        self.thumbs.retain(|thumb| {
            let keep = tiles.iter().any(|(w, _)| *w == thumb.window);
            if !keep {
                unsafe {
                    let _ = DwmUnregisterThumbnail(thumb.id);
                }
            }
            keep
        });
        for &(window, _) in tiles {
            if self.thumbs.iter().any(|t| t.window == window) {
                continue;
            }
            if let Ok(id) = unsafe { DwmRegisterThumbnail(self.host, window) } {
                let source = unsafe { DwmQueryThumbnailSourceSize(id) }.unwrap_or_default();
                self.thumbs.push(Thumb { window, id, source });
            }
        }
        if !shown || self.thumbs.is_empty() {
            self.hide();
            return;
        }
        if self.placed != Some(area) {
            self.placed = Some(area);
            unsafe {
                let _ = SetWindowPos(
                    self.host,
                    Some(HWND_TOPMOST),
                    area.left,
                    area.top,
                    area.right - area.left,
                    area.bottom - area.top,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
        }
        for thumb in &self.thumbs {
            let Some(&(_, slot)) = tiles.iter().find(|(w, _)| *w == thumb.window) else {
                continue;
            };
            let place = fit(slot, thumb.source);
            let props = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY,
                rcDestination: RECT {
                    left: place.left - area.left,
                    top: place.top - area.top,
                    right: place.right - area.left,
                    bottom: place.bottom - area.top,
                },
                fVisible: true.into(),
                opacity: 255,
                ..Default::default()
            };
            unsafe {
                let _ = DwmUpdateThumbnailProperties(thumb.id, &props);
            }
        }
    }

    /// Puts the tiles above the Dock again, after the Dock was raised.
    pub fn raise(&mut self) {
        if self.placed.is_some() {
            unsafe {
                let _ = SetWindowPos(
                    self.host,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE
                        | windows::Win32::UI::WindowsAndMessaging::SWP_NOMOVE
                        | windows::Win32::UI::WindowsAndMessaging::SWP_NOSIZE,
                );
            }
        }
    }

    fn hide(&mut self) {
        if self.placed.take().is_some() {
            unsafe {
                let _ = ShowWindow(self.host, SW_HIDE);
            }
        }
    }

    /// Lets every thumbnail go, as Limani quits.
    pub fn clear(&mut self) {
        for thumb in self.thumbs.drain(..) {
            unsafe {
                let _ = DwmUnregisterThumbnail(thumb.id);
            }
        }
        self.hide();
    }
}

/// The largest rectangle with the window's shape that fits a little inside `slot`, centred,
/// as macOS shows a window in its tile.
pub fn fit(slot: RECT, source: SIZE) -> RECT {
    let (sw, sh) = (
        (slot.right - slot.left) as f32,
        (slot.bottom - slot.top) as f32,
    );
    let inset = sw.min(sh) * 0.06;
    let (room_w, room_h) = (sw - 2.0 * inset, sh - 2.0 * inset);
    let (w, h) = if source.cx > 0 && source.cy > 0 {
        let scale = (room_w / source.cx as f32).min(room_h / source.cy as f32);
        (source.cx as f32 * scale, source.cy as f32 * scale)
    } else {
        (room_w, room_h)
    };
    let left = slot.left as f32 + (sw - w) / 2.0;
    // Sitting on the Dock, as the icons do, rather than floating in the middle.
    let top = slot.bottom as f32 - inset - h;
    RECT {
        left: left.round() as i32,
        top: top.round() as i32,
        right: (left + w).round() as i32,
        bottom: (top + h).round() as i32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wide_window_fits_its_tile_keeping_its_shape() {
        let slot = RECT {
            left: 0,
            top: 0,
            right: 100,
            bottom: 100,
        };
        let place = fit(slot, SIZE { cx: 1600, cy: 900 });
        let (w, h) = (place.right - place.left, place.bottom - place.top);
        assert!(w <= 100 && w >= 85, "{w}");
        assert!((w as f32 / h as f32 - 16.0 / 9.0).abs() < 0.1);
        assert_eq!(place.left, 100 - place.right, "centred");
        assert_eq!(place.bottom, 94, "on the Dock");
    }
}
