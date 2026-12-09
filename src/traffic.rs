//! macOS's traffic-light buttons, for Limani's own windows: close, minimize and zoom, as three
//! small coloured circles at the top left that show their signs while the pointer is over them.

use tiny_skia::{Color, LineCap, Paint, PathBuilder, Pixmap, Stroke, Transform};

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
        let lit = look.active && (light != Light::Zoom || look.zoom);
        let pressed = look.pressed == Some(light);
        let (r, g, b) = match (light, lit, pressed) {
            (_, false, _) => (77, 77, 80),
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
