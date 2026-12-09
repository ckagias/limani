//! macOS's traffic-light buttons, for Limani's own windows: close, minimize and zoom, as three
//! small coloured circles at the top left that show their signs while the pointer is over them.
//!
//! Also what a window drawn edge to edge by Limani needs from its frame: edges that resize it,
//! full screen, and staying on the screen when maximized.

use tiny_skia::{Color, LineCap, Paint, PathBuilder, Pixmap, Stroke, Transform};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, GetWindowRect, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTLEFT, HTRIGHT, HTTOP,
    HTTOPLEFT, HTTOPRIGHT, HWND_TOP, IsZoomed, NCCALCSIZE_PARAMS, SM_CXFRAME, SM_CXPADDEDBORDER,
    SM_CYFRAME, SW_RESTORE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos,
    ShowWindow,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Light {
    Close,
    Minimize,
    Zoom,
}

const ALL: [Light; 3] = [Light::Close, Light::Minimize, Light::Zoom];

/// A light's diameter and the distance from one's centre to the next, at 100%.
const SIDE: f32 = 12.0;
const STEP: f32 = 20.0;

/// How the lights look right now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    /// The window is in front; behind, the lights are grey, as on macOS.
    pub active: bool,
    /// The pointer is over the lights, so they show their signs.
    pub hovered: bool,
    /// The light being pressed, drawn darker.
    pub pressed: Option<Light>,
    /// Whether the window can be zoomed; when it can't, the green light stays grey.
    pub zoom: bool,
    /// The same for minimizing and the yellow light.
    pub minimize: bool,
}

fn centre(light: Light, x: f32, y: f32, scale: f32) -> (f32, f32) {
    let i = ALL.iter().position(|&l| l == light).unwrap_or(0) as f32;
    (x + (SIDE / 2.0 + i * STEP) * scale, y + SIDE / 2.0 * scale)
}

/// The light at `(px, py)`, the lights' top left being at `(x, y)`.
pub fn hit(x: f32, y: f32, scale: f32, px: f32, py: f32) -> Option<Light> {
    // A little more than the circle, as macOS forgives near misses.
    let reach = (SIDE / 2.0 + 2.0) * scale;
    ALL.into_iter().find(|&light| {
        let (cx, cy) = centre(light, x, y, scale);
        (px - cx).powi(2) + (py - cy).powi(2) <= reach * reach
    })
}

/// Draws the lights with their top left at `(x, y)`.
pub fn draw(canvas: &mut Pixmap, x: f32, y: f32, scale: f32, look: Look) {
    let s = scale;
    for light in ALL {
        let (cx, cy) = centre(light, x, y, s);
        let lit = look.active
            && match light {
                Light::Close => true,
                Light::Minimize => look.minimize,
                Light::Zoom => look.zoom,
            };
        let pressed = look.pressed == Some(light);
        let (r, g, b) = match (light, lit, pressed) {
            // A window in the background: grey lights, as macOS's.
            (_, false, _) => crate::theme::pick((77, 77, 80), (206, 206, 210)),
            (Light::Close, _, false) => (255, 95, 87),
            (Light::Close, _, true) => (208, 67, 61),
            (Light::Minimize, _, false) => (254, 188, 46),
            (Light::Minimize, _, true) => (214, 151, 32),
            (Light::Zoom, _, false) => (40, 200, 64),
            (Light::Zoom, _, true) => (32, 158, 51),
        };
        crate::render::circle(
            canvas,
            cx,
            cy,
            SIDE / 2.0 * s,
            Color::from_rgba8(r, g, b, 255),
        );
        if !(look.hovered && lit) {
            continue;
        }
        // The sign, in a 12-point box around the centre.
        let at = |px: f32, py: f32| (cx + (px - 6.0) * s, cy + (py - 6.0) * s);
        let mut path = PathBuilder::new();
        let mut paint = Paint::default();
        paint.anti_alias = true;
        match light {
            Light::Close => {
                let (a, b) = (at(3.5, 3.5), at(8.5, 8.5));
                path.move_to(a.0, a.1);
                path.line_to(b.0, b.1);
                let (a, b) = (at(8.5, 3.5), at(3.5, 8.5));
                path.move_to(a.0, a.1);
                path.line_to(b.0, b.1);
                paint.set_color(Color::from_rgba8(76, 0, 2, 255));
                stroke(canvas, path, &paint, 1.2 * s);
            }
            Light::Minimize => {
                let (a, b) = (at(2.5, 6.0), at(9.5, 6.0));
                path.move_to(a.0, a.1);
                path.line_to(b.0, b.1);
                paint.set_color(Color::from_rgba8(153, 87, 0, 255));
                stroke(canvas, path, &paint, 1.3 * s);
            }
            Light::Zoom => {
                for points in [
                    [(9.5, 2.5), (9.5, 6.5), (5.5, 2.5)],
                    [(2.5, 9.5), (2.5, 5.5), (6.5, 9.5)],
                ] {
                    let first = at(points[0].0, points[0].1);
                    path.move_to(first.0, first.1);
                    for &(px, py) in &points[1..] {
                        let p = at(px, py);
                        path.line_to(p.0, p.1);
                    }
                    path.close();
                }
                paint.set_color(Color::from_rgba8(0, 101, 0, 255));
                if let Some(path) = path.finish() {
                    canvas.fill_path(
                        &path,
                        &paint,
                        tiny_skia::FillRule::Winding,
                        Transform::identity(),
                        None,
                    );
                }
            }
        }
    }
}

fn stroke(canvas: &mut Pixmap, path: PathBuilder, paint: &Paint, width: f32) {
    if let Some(path) = path.finish() {
        let stroke = Stroke {
            width,
            line_cap: LineCap::Round,
            ..Stroke::default()
        };
        canvas.stroke_path(&path, paint, &stroke, Transform::identity(), None);
    }
}

/// How near an edge the pointer can resize a window, at 100%.
const EDGE: f32 = 6.0;

/// The edge or corner of a `width` by `height` window that `(x, y)` resizes, if any.
pub fn edge_at(x: f32, y: f32, width: f32, height: f32, scale: f32) -> Option<u32> {
    let edge = EDGE * scale;
    let (l, r) = (x < edge, x >= width - edge);
    let (t, b) = (y < edge, y >= height - edge);
    Some(match (l, r, t, b) {
        (true, _, true, _) => HTTOPLEFT,
        (_, true, true, _) => HTTOPRIGHT,
        (true, _, _, true) => HTBOTTOMLEFT,
        (_, true, _, true) => HTBOTTOMRIGHT,
        (true, ..) => HTLEFT,
        (_, true, ..) => HTRIGHT,
        (_, _, true, _) => HTTOP,
        (_, _, _, true) => HTBOTTOM,
        _ => return None,
    })
}

/// For `WM_NCCALCSIZE` in a window drawn edge to edge: maximized, Windows hangs the frame
/// past the screen's edges, so the inside is kept on the screen.
///
/// # Safety
/// `wparam` and `lparam` must be those of a `WM_NCCALCSIZE` sent to `hwnd`.
pub unsafe fn fit_maximized(hwnd: HWND, wparam: WPARAM, lparam: LPARAM) {
    if wparam.0 == 0 || !unsafe { IsZoomed(hwnd) }.as_bool() {
        return;
    }
    let params = lparam.0 as *mut NCCALCSIZE_PARAMS;
    unsafe {
        let pad = GetSystemMetrics(SM_CXPADDEDBORDER);
        let (fx, fy) = (
            GetSystemMetrics(SM_CXFRAME) + pad,
            GetSystemMetrics(SM_CYFRAME) + pad,
        );
        let rect = &mut (*params).rgrc[0];
        rect.left += fx;
        rect.right -= fx;
        rect.top += fy;
        rect.bottom -= fy;
    }
}

/// Puts `hwnd` over its whole screen, as macOS's full screen does, or, given where it was
/// before (`saved`), back there. Returns where to go back to while it's full screen.
pub fn full_screen(hwnd: HWND, saved: Option<RECT>) -> Option<RECT> {
    unsafe {
        if let Some(back) = saved {
            let _ = SetWindowPos(
                hwnd,
                None,
                back.left,
                back.top,
                back.right - back.left,
                back.bottom - back.top,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
            return None;
        }
        if IsZoomed(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let mut now = RECT::default();
        GetWindowRect(hwnd, &mut now).ok()?;
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info).as_bool()
        {
            return None;
        }
        let screen = info.rcMonitor;
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOP),
            screen.left,
            screen.top,
            screen.right - screen.left,
            screen.bottom - screen.top,
            SWP_FRAMECHANGED | SWP_NOACTIVATE,
        );
        Some(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_light_is_hit_at_its_centre_and_not_between_far_away() {
        for light in ALL {
            let (cx, cy) = centre(light, 10.0, 10.0, 1.5);
            assert_eq!(hit(10.0, 10.0, 1.5, cx, cy), Some(light));
        }
        assert_eq!(hit(10.0, 10.0, 1.0, 200.0, 16.0), None);
        assert_eq!(hit(10.0, 10.0, 1.0, 16.0, 40.0), None);
    }
}
