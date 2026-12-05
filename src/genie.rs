//! The genie effect, as macOS minimizes windows: the window's bottom is drawn down into its
//! Dock icon like a funnel, then the rest pours in after it. Restoring a window from the Dock
//! plays it backwards, the window flowing out of its icon.
//!
//! Windows can only scale a window's live picture, not bend it, so the picture is cut into
//! thin horizontal strips. Each strip is its own picture from the desktop compositor, placed
//! frame by frame where that slice of the funnel is; the compositor does all the drawing, so
//! the effect costs next to nothing. The strips sit on a window with no surface of its own,
//! so everything around them stays see-through.

use std::time::Instant;

use windows::Win32::Foundation::{HWND, RECT, SIZE};
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_RECTSOURCE,
    DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE, DwmQueryThumbnailSourceSize,
    DwmRegisterThumbnail, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SW_HIDE, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetWindowPos, ShowWindow,
};

/// How long the window takes to pour into its icon.
const SECONDS: f32 = 0.5;
/// Roughly how tall each strip is, in pixels, and how many there may be.
const STRIP: f32 = 14.0;
const STRIPS: (usize, usize) = (20, 72);

pub struct Genie {
    hwnd: HWND,
    run: Option<Run>,
    /// A window whose picture has flowed out of its icon, to be restored now.
    restore: Option<HWND>,
}

struct Run {
    /// The window being minimized or restored.
    target: HWND,
    /// Flowing out of the icon rather than into it.
    reverse: bool,
    /// A reverse run has handed its window over to be restored, and ends on the next step.
    handed_over: bool,
    /// One picture of the window per strip, top to bottom.
    strips: Vec<isize>,
    source: SIZE,
    window: [f32; 4],
    icon: [f32; 4],
    /// The host window's top-left corner on screen: strips are placed relative to it.
    origin: (i32, i32),
    started: Instant,
}

impl Genie {
    pub fn new(hwnd: HWND) -> Self {
        Self {
            hwnd,
            run: None,
            restore: None,
        }
    }

    /// The window a reverse run is restoring, if one is.
    pub fn restoring(&self) -> Option<HWND> {
        self.run
            .as_ref()
            .filter(|run| run.reverse)
            .map(|run| run.target)
    }

    /// The window to restore now, once its picture has flowed out of its icon (or the run
    /// was cut short). The caller restores it with nothing borrowed.
    pub fn take_restore(&mut self) -> Option<HWND> {
        self.restore.take()
    }

    /// The window the genie is pouring, either way.
    pub fn target(&self) -> Option<HWND> {
        self.run.as_ref().map(|run| run.target)
    }

    pub fn active(&self) -> bool {
        self.run.is_some()
    }

    /// Starts pouring `window`'s picture from `place` (its rectangle on screen, including the
    /// invisible resize borders) into `icon`, or with `reverse` out of `icon` into `place`.
    /// Kept below `below`, the Dock. Returns false, doing nothing, if Windows has no picture
    /// of the window to show.
    pub fn start(
        &mut self,
        window: HWND,
        icon: RECT,
        place: RECT,
        below: HWND,
        reverse: bool,
    ) -> bool {
        self.stop();
        let (width, height) = (place.right - place.left, place.bottom - place.top);
        if width <= 0 || height <= 0 {
            return false;
        }
        let count = strip_count(height as f32);
        let mut strips = Vec::with_capacity(count);
        for _ in 0..count {
            match unsafe { DwmRegisterThumbnail(self.hwnd, window) } {
                Ok(strip) => strips.push(strip),
                Err(_) => break,
            }
        }
        let source = strips
            .first()
            .and_then(|s| unsafe { DwmQueryThumbnailSourceSize(*s) }.ok())
            .unwrap_or_default();
        if strips.len() < count || source.cx < 100 || source.cy < 60 {
            for strip in strips {
                unsafe {
                    let _ = DwmUnregisterThumbnail(strip);
                }
            }
            return false;
        }
        // A maximized window's picture is a little bigger than the work area it fills, its
        // invisible borders hanging over the edges: centre the picture on it.
        let place = centred(place, source);
        // The host covers both the window and the icon, for the whole run.
        let host = RECT {
            left: place.left.min(icon.left),
            top: place.top.min(icon.top),
            right: place.right.max(icon.right),
            bottom: place.bottom.max(icon.bottom),
        };
        self.run = Some(Run {
            target: window,
            reverse,
            handed_over: false,
            strips,
            source,
            window: to_floats(place),
            icon: to_floats(icon),
            origin: (host.left, host.top),
            started: Instant::now(),
        });
        self.show_frame(if reverse { 1.0 } else { 0.0 });
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(below),
                host.left,
                host.top,
                host.right - host.left,
                host.bottom - host.top,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
        true
    }

    /// Places the strips where they should be now, and takes them away at the end.
    pub fn step(&mut self, now: Instant) {
        let Some(run) = &mut self.run else { return };
        let t = now.duration_since(run.started).as_secs_f32() / SECONDS;
        if t < 1.0 {
            let t = if run.reverse { 1.0 - t } else { t };
            self.show_frame(t);
        } else if run.reverse && !run.handed_over {
            // The picture stays whole over the window for one more frame while the window is
            // restored underneath it, so there's no blink between the two.
            run.handed_over = true;
            self.restore = Some(run.target);
            self.show_frame(0.0);
        } else {
            self.stop();
        }
    }

    pub fn stop(&mut self) {
        if let Some(run) = self.run.take() {
            // A window cut short on its way out of the Dock is still restored.
            if run.reverse && !run.handed_over {
                self.restore = Some(run.target);
            }
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
                for strip in run.strips {
                    let _ = DwmUnregisterThumbnail(strip);
                }
            }
        }
    }

    fn show_frame(&self, t: f32) {
        let Some(run) = &self.run else { return };
        let count = run.strips.len();
        let shapes = frame(run.window, run.icon, count, t);
        // Fade out over the last moments, as the window settles into the icon.
        let opacity = (255.0 * (1.0 - ((t - 0.85) / 0.15).clamp(0.0, 1.0) * 0.6)) as u8;
        for (i, (&strip, shape)) in run.strips.iter().zip(shapes).enumerate() {
            let top = (run.source.cy as f32 * i as f32 / count as f32).round() as i32;
            let bottom = (run.source.cy as f32 * (i + 1) as f32 / count as f32).round() as i32;
            let destination = RECT {
                left: shape[0].round() as i32 - run.origin.0,
                top: shape[1].round() as i32 - run.origin.1,
                right: shape[2].round() as i32 - run.origin.0,
                bottom: shape[3].round() as i32 - run.origin.1,
            };
            // A strip squeezed to nothing is hidden rather than drawn a pixel high.
            let visible =
                destination.right > destination.left && destination.bottom > destination.top;
            let properties = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_RECTDESTINATION
                    | DWM_TNP_RECTSOURCE
                    | DWM_TNP_VISIBLE
                    | DWM_TNP_OPACITY
                    | DWM_TNP_SOURCECLIENTAREAONLY,
                rcDestination: destination,
                rcSource: RECT {
                    left: 0,
                    top,
                    right: run.source.cx,
                    bottom,
                },
                opacity,
                fVisible: visible.into(),
                fSourceClientAreaOnly: false.into(),
            };
            unsafe {
                let _ = DwmUpdateThumbnailProperties(strip, &properties);
            }
        }
    }
}

/// `place` with its size swapped for `size`'s, around the same centre.
fn centred(place: RECT, size: SIZE) -> RECT {
    let (width, height) = (place.right - place.left, place.bottom - place.top);
    if (width, height) == (size.cx, size.cy) {
        return place;
    }
    let left = place.left + (width - size.cx) / 2;
    let top = place.top + (height - size.cy) / 2;
    RECT {
        left,
        top,
        right: left + size.cx,
        bottom: top + size.cy,
    }
}

/// How many strips a window `height` pixels tall is cut into.
fn strip_count(height: f32) -> usize {
    ((height / STRIP).round() as usize).clamp(STRIPS.0, STRIPS.1)
}

fn to_floats(rect: RECT) -> [f32; 4] {
    [
        rect.left as f32,
        rect.top as f32,
        rect.right as f32,
        rect.bottom as f32,
    ]
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Where each of `count` strips of `window` (left, top, right, bottom) is on screen at time
/// `t` (0 to 1) of pouring into `icon`.
///
/// Two things happen, overlapping: first the window's bottom is drawn down to the icon while
/// its sides bend into a funnel that narrows to the icon's width; then the top follows it
/// down through the funnel, so the window is squeezed into the icon.
fn frame(window: [f32; 4], icon: [f32; 4], count: usize, t: f32) -> Vec<[f32; 4]> {
    let [left, top, right, bottom] = window;
    let [icon_left, icon_top, icon_right, icon_bottom] = icon;
    // How far the funnel has formed and the bottom has come down, and how far the top has
    // followed.
    let bend = smoothstep(t / 0.45);
    let pour = smoothstep((t - 0.25) / 0.75);
    let bottom_now = lerp(bottom, icon_bottom, bend);
    let top_now = lerp(top, icon_top, pour);
    let funnel_height = icon_top - top;
    // How narrow the funnel is at screen height `y`: 0 at the window's top, 1 at the icon.
    let narrowing = |y: f32| {
        let u = if funnel_height > 1.0 {
            smoothstep((y - top) / funnel_height)
        } else {
            1.0
        };
        u * bend
    };
    let row = |i: usize| lerp(top_now, bottom_now, i as f32 / count as f32);
    (0..count)
        .map(|i| {
            let (y0, y1) = (row(i), row(i + 1));
            let w = narrowing((y0 + y1) / 2.0);
            [lerp(left, icon_left, w), y0, lerp(right, icon_right, w), y1]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: [f32; 4] = [200.0, 100.0, 1200.0, 800.0];
    const ICON: [f32; 4] = [600.0, 1000.0, 648.0, 1048.0];

    #[test]
    fn it_starts_as_the_window_and_ends_as_the_icon() {
        let start = frame(WINDOW, ICON, 40, 0.0);
        assert_eq!(start[0][..2], [200.0, 100.0]);
        assert_eq!(start[39][2..], [1200.0, 800.0]);
        assert!(start.iter().all(|s| s[0] == 200.0 && s[2] == 1200.0));
        let end = frame(WINDOW, ICON, 40, 1.0);
        for strip in &end {
            assert!((strip[0] - 600.0).abs() < 0.01 && (strip[2] - 648.0).abs() < 0.01);
            assert!(strip[1] >= 1000.0 - 0.01 && strip[3] <= 1048.0 + 0.01);
        }
    }

    #[test]
    fn strips_meet_with_no_gaps_and_the_funnel_narrows_downwards() {
        for t in [0.1, 0.3, 0.5, 0.7, 0.9] {
            let strips = frame(WINDOW, ICON, 40, t);
            for pair in strips.windows(2) {
                assert!((pair[0][3] - pair[1][1]).abs() < 0.001, "no gap at t={t}");
                let (upper, lower) = (pair[0][2] - pair[0][0], pair[1][2] - pair[1][0]);
                assert!(lower <= upper + 0.001, "narrower further down at t={t}");
            }
        }
    }

    #[test]
    fn the_bottom_reaches_the_icon_before_the_top() {
        let mid = frame(WINDOW, ICON, 40, 0.45);
        assert!((mid[39][3] - 1048.0).abs() < 0.5, "bottom is at the icon");
        assert!(mid[0][1] < 900.0, "top is still on its way");
    }

    /// Draws the strips at five moments side by side, each window a gradient, for a look.
    #[test]
    #[ignore = "writes genie.png"]
    fn preview() {
        use tiny_skia::{Color, Paint, Pixmap, Rect, Transform};
        let (w, h) = (700u32, 600u32);
        let window = [100.0, 40.0, 600.0, 380.0];
        let icon = [326.0, 540.0, 374.0, 588.0];
        let moments = [0.0, 0.2, 0.4, 0.6, 0.8];
        let mut sheet = Pixmap::new(w * moments.len() as u32, h).unwrap();
        sheet.fill(Color::from_rgba8(40, 44, 52, 255));
        for (n, t) in moments.into_iter().enumerate() {
            let dx = (n as u32 * w) as f32;
            let strips = frame(window, icon, 30, t);
            for (i, s) in strips.iter().enumerate() {
                let shade = (90 + i * 5) as u8;
                let mut paint = Paint::default();
                paint.set_color(Color::from_rgba8(shade, 140, 230, 255));
                if let Some(r) = Rect::from_ltrb(s[0] + dx, s[1], s[2] + dx, s[3]) {
                    sheet.fill_rect(r, &paint, Transform::identity(), None);
                }
            }
            let mut paint = Paint::default();
            paint.set_color(Color::from_rgba8(255, 255, 255, 120));
            let r = Rect::from_ltrb(icon[0] + dx, icon[1], icon[2] + dx, icon[3]).unwrap();
            sheet.fill_rect(r, &paint, Transform::identity(), None);
        }
        sheet.save_png("genie.png").unwrap();
    }

    #[test]
    fn a_bigger_picture_is_centred_on_its_place() {
        let work = RECT {
            left: 0,
            top: 28,
            right: 1920,
            bottom: 1040,
        };
        let picture = centred(work, SIZE { cx: 1936, cy: 1028 });
        assert_eq!(
            (picture.left, picture.top, picture.right, picture.bottom),
            (-8, 20, 1928, 1048)
        );
        let same = centred(work, SIZE { cx: 1920, cy: 1012 });
        assert_eq!((same.left, same.top), (0, 28));
    }

    #[test]
    fn tall_windows_get_more_strips_within_limits() {
        assert_eq!(strip_count(100.0), STRIPS.0);
        assert_eq!(strip_count(700.0), 50);
        assert_eq!(strip_count(5000.0), STRIPS.1);
    }
}
