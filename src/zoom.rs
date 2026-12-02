//! The dock's own minimize and restore effect: a live picture of the window shrinks into its
//! dock icon, or grows out of it to where the window will be, as the taskbar's animations do
//! for its buttons. The picture is drawn by the desktop compositor onto a small window that
//! follows the animated rectangle frame by frame, so nothing but that rectangle is covered.

use std::time::Instant;

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION,
    DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE, DwmQueryThumbnailSourceSize,
    DwmRegisterThumbnail, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SW_HIDE, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetWindowPos, ShowWindow,
};

/// How long the window takes to grow out of or shrink into its icon.
const SECONDS: f32 = 0.28;
/// Frames the picture stays up after a restore, while the real window draws itself under it.
const HANDOVER_FRAMES: u32 = 2;

pub enum Direction {
    /// From the icon to the window, which is restored at the end.
    Restore,
    /// From the window, already minimized, into the icon.
    Minimize,
}

pub struct Zoom {
    hwnd: HWND,
    run: Option<Run>,
}

struct Run {
    window: HWND,
    direction: Direction,
    thumbnail: isize,
    from: [f32; 4],
    to: [f32; 4],
    started: Instant,
    /// Set once the animation reached its end: frames left before the picture goes.
    handover: Option<u32>,
}

impl Zoom {
    pub fn new(hwnd: HWND) -> Self {
        Self { hwnd, run: None }
    }

    pub fn active(&self) -> bool {
        self.run.is_some()
    }

    /// Starts moving `window`'s picture between `icon` and `place` (its rectangle on screen,
    /// including the invisible resize borders). Kept below `below`, the dock. Returns false,
    /// doing nothing, if Windows has no picture of the window to show.
    pub fn start(
        &mut self,
        window: HWND,
        direction: Direction,
        icon: RECT,
        place: RECT,
        below: HWND,
    ) -> bool {
        self.stop();
        let Ok(thumbnail) = (unsafe { DwmRegisterThumbnail(self.hwnd, window) }) else {
            return false;
        };
        let source = unsafe { DwmQueryThumbnailSourceSize(thumbnail) }.unwrap_or_default();
        let (width, height) = (place.right - place.left, place.bottom - place.top);
        // A minimized window's own rectangle is a tiny strip off screen; with nothing
        // sensible to show, skip the effect.
        if source.cx < 100 || source.cy < 60 || width <= 0 || height <= 0 {
            unsafe {
                let _ = DwmUnregisterThumbnail(thumbnail);
            }
            return false;
        }
        let place = to_floats(place);
        let icon = fit_into(icon, width as f32 / height as f32);
        let (from, to) = match direction {
            Direction::Restore => (icon, place),
            Direction::Minimize => (place, icon),
        };
        self.run = Some(Run {
            window,
            direction,
            thumbnail,
            from,
            to,
            started: Instant::now(),
            handover: None,
        });
        self.show_frame(0.0, Some(below));
        true
    }

    /// Moves the picture to where it should be now. Returns the window to restore when a
    /// restore animation reaches the end; the caller does that outside any borrow, since
    /// activating a window can send messages back.
    pub fn step(&mut self, now: Instant) -> Option<HWND> {
        let run = self.run.as_mut()?;
        if let Some(frames) = run.handover {
            if frames == 0 {
                self.stop();
            } else {
                run.handover = Some(frames - 1);
            }
            return None;
        }
        let t = (now.duration_since(run.started).as_secs_f32() / SECONDS).min(1.0);
        if t < 1.0 {
            self.show_frame(ease(t), None);
            return None;
        }
        self.show_frame(1.0, None);
        let run = self.run.as_mut()?;
        match run.direction {
            Direction::Restore => {
                run.handover = Some(HANDOVER_FRAMES);
                Some(run.window)
            }
            Direction::Minimize => {
                self.stop();
                None
            }
        }
    }

    pub fn stop(&mut self) {
        if let Some(run) = self.run.take() {
            unsafe {
                let _ = DwmUnregisterThumbnail(run.thumbnail);
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }

    fn show_frame(&self, t: f32, below: Option<HWND>) {
        let Some(run) = &self.run else { return };
        let r: Vec<f32> = (0..4)
            .map(|i| run.from[i] + (run.to[i] - run.from[i]) * t)
            .collect();
        let (x, y) = (r[0].round() as i32, r[1].round() as i32);
        let (w, h) = (
            ((r[2] - r[0]).round() as i32).max(1),
            ((r[3] - r[1]).round() as i32).max(1),
        );
        let properties = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION
                | DWM_TNP_VISIBLE
                | DWM_TNP_OPACITY
                | DWM_TNP_SOURCECLIENTAREAONLY,
            rcDestination: RECT {
                left: 0,
                top: 0,
                right: w,
                bottom: h,
            },
            opacity: 255,
            fVisible: true.into(),
            fSourceClientAreaOnly: false.into(),
            ..Default::default()
        };
        unsafe {
            let _ = DwmUpdateThumbnailProperties(run.thumbnail, &properties);
            let mut flags = SWP_NOACTIVATE | SWP_SHOWWINDOW;
            if below.is_none() {
                flags |= windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER;
            }
            let _ = SetWindowPos(self.hwnd, below, x, y, w, h, flags);
        }
    }
}

/// Fast at first and gentle at the end, like a window settling into place.
fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

fn to_floats(rect: RECT) -> [f32; 4] {
    [
        rect.left as f32,
        rect.top as f32,
        rect.right as f32,
        rect.bottom as f32,
    ]
}

/// The largest rectangle with `aspect` (width / height) that fits in `rect`, centred in it,
/// so the picture keeps the window's shape all the way.
fn fit_into(rect: RECT, aspect: f32) -> [f32; 4] {
    let [left, top, right, bottom] = to_floats(rect);
    let (w, h) = (right - left, bottom - top);
    let (fw, fh) = if w / h > aspect {
        (h * aspect, h)
    } else {
        (w, w / aspect)
    };
    let (cx, cy) = ((left + right) / 2.0, (top + bottom) / 2.0);
    [cx - fw / 2.0, cy - fh / 2.0, cx + fw / 2.0, cy + fh / 2.0]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fitted_rect_keeps_the_window_shape_inside_the_icon() {
        let icon = RECT {
            left: 100,
            top: 900,
            right: 148,
            bottom: 948,
        };
        let [l, t, r, b] = fit_into(icon, 16.0 / 9.0);
        assert!((r - l - 48.0).abs() < 0.01);
        assert!(((r - l) / (b - t) - 16.0 / 9.0).abs() < 0.01);
        assert!((t + b) / 2.0 - 924.0 < 0.01);
    }

    #[test]
    fn easing_starts_and_ends_in_place() {
        assert_eq!(ease(0.0), 0.0);
        assert_eq!(ease(1.0), 1.0);
        assert!(ease(0.5) > 0.5);
    }
}
