//! The clock widget's tall, heavy figures, drawn as shapes of their own: no font that comes
//! with Windows is as narrow and as bold as macOS's.

use tiny_skia::{FillRule, Paint, Path, PathBuilder, Pixmap, Stroke, Transform};

/// The figures' height, their stroke and the room between them, in points.
const HEIGHT: f32 = 66.0;
const WEIGHT: f32 = 10.0;
const APART: f32 = 4.5;

/// How wide a digit or the colon is, in points.
fn width(figure: char) -> f32 {
    match figure {
        ':' => 12.0,
        '1' => 20.0,
        _ => 29.0,
    }
}

/// The hours and minutes of `time` with a colon between them, whatever stands there in the
/// region's own format.
fn figures(time: &str) -> String {
    let numbers: Vec<&str> = time
        .split(|c: char| !c.is_ascii_digit())
        .filter(|number| !number.is_empty())
        .take(2)
        .collect();
    numbers.join(":")
}

fn length(figures: &str) -> f32 {
    let gaps = figures.len().saturating_sub(1) as f32;
    figures.chars().map(width).sum::<f32>() + gaps * APART
}

/// Draws `time` centred on `(cx, cy)`, made narrower if it would be wider than `room`, both in
/// pixels. `s` is the screen's scale.
pub fn draw(
    canvas: &mut Pixmap,
    time: &str,
    (cx, cy): (f32, f32),
    room: f32,
    s: f32,
    paint: &Paint,
) {
    let figures = figures(time);
    let length = length(&figures);
    let narrow = (room / (length * s).max(1.0)).min(1.0);
    let mut left = cx - length * s * narrow / 2.0;
    for figure in figures.chars() {
        let place = Transform::from_row(s * narrow, 0.0, 0.0, s, left, cy - HEIGHT * s / 2.0);
        draw_one(canvas, figure, place, paint);
        left += (width(figure) + APART) * s * narrow;
    }
}

/// Draws one figure in a box of its width and [`HEIGHT`], which `place` puts on the canvas.
fn draw_one(canvas: &mut Pixmap, figure: char, place: Transform, paint: &Paint) {
    let mut solid = PathBuilder::new();
    let mut lines = PathBuilder::new();
    match figure {
        '0' => stadium(&mut lines, 5.0, 5.0, 24.0, 61.0),
        '1' => polygon(
            &mut solid,
            &[
                (0.0, 8.5),
                (10.5, 0.0),
                (20.0, 0.0),
                (20.0, 66.0),
                (10.0, 66.0),
                (10.0, 12.0),
                (0.0, 18.5),
            ],
        ),
        '2' => {
            lines.move_to(5.0, 22.0);
            lines.line_to(5.0, 14.5);
            arch(&mut lines);
            lines.line_to(24.0, 19.0);
            lines.cubic_to(24.0, 33.0, 5.0, 45.0, 5.0, 57.0);
            polygon(
                &mut solid,
                &[(0.0, 56.5), (29.0, 56.5), (29.0, 66.0), (0.0, 66.0)],
            );
        }
        '3' => {
            lines.move_to(5.0, 21.0);
            lines.line_to(5.0, 14.5);
            arch(&mut lines);
            lines.line_to(24.0, 22.5);
            lines.cubic_to(24.0, 29.0, 20.0, 32.5, 13.0, 32.5);
            lines.line_to(10.0, 32.5);
            lines.move_to(13.0, 32.5);
            lines.cubic_to(20.0, 32.5, 24.0, 36.5, 24.0, 43.0);
            lines.line_to(24.0, 51.5);
            cup(&mut lines);
            lines.line_to(5.0, 45.0);
        }
        '4' => {
            polygon(
                &mut solid,
                &[
                    (14.0, 0.0),
                    (25.0, 0.0),
                    (25.0, 44.0),
                    (29.0, 44.0),
                    (29.0, 53.5),
                    (25.0, 53.5),
                    (25.0, 66.0),
                    (15.0, 66.0),
                    (15.0, 53.5),
                    (0.0, 53.5),
                    (0.0, 44.0),
                ],
            );
            // The hole, left empty by filling every other layer.
            polygon(&mut solid, &[(15.0, 18.0), (15.0, 44.0), (8.5, 44.0)]);
        }
        '5' => {
            polygon(
                &mut solid,
                &[
                    (2.0, 0.0),
                    (27.0, 0.0),
                    (27.0, 9.5),
                    (11.3, 9.5),
                    (10.5, 36.0),
                    (10.5, 39.0),
                    (0.5, 39.0),
                    (0.5, 36.0),
                ],
            );
            // The bowl grows out of the stem's side, starting inside it.
            lines.move_to(5.5, 36.0);
            lines.cubic_to(5.5, 31.0, 10.0, 27.0, 15.5, 27.0);
            lines.cubic_to(21.0, 27.0, 24.0, 31.0, 24.0, 37.0);
            lines.line_to(24.0, 51.5);
            cup(&mut lines);
            lines.line_to(5.0, 45.0);
        }
        '6' => six(&mut lines),
        '7' => polygon(
            &mut solid,
            &[
                (0.0, 0.0),
                (29.0, 0.0),
                (29.0, 9.5),
                (16.0, 66.0),
                (5.5, 66.0),
                (18.0, 9.5),
                (0.0, 9.5),
            ],
        ),
        '8' => {
            stadium(&mut lines, 5.5, 5.0, 23.5, 32.5);
            stadium(&mut lines, 5.0, 32.5, 24.0, 61.0);
        }
        // A six turned upside down.
        '9' => {
            six(&mut lines);
            let turned = place.pre_concat(Transform::from_row(-1.0, 0.0, 0.0, -1.0, 29.0, HEIGHT));
            stroke(canvas, lines.finish(), turned, paint);
            return;
        }
        ':' => {
            solid.push_circle(6.0, 17.0, 6.0);
            solid.push_circle(6.0, 50.0, 6.0);
        }
        _ => {}
    }
    if let Some(solid) = solid.finish() {
        canvas.fill_path(&solid, paint, FillRule::EvenOdd, place, None);
    }
    stroke(canvas, lines.finish(), place, paint);
}

fn stroke(canvas: &mut Pixmap, path: Option<Path>, place: Transform, paint: &Paint) {
    let line = Stroke {
        width: WEIGHT,
        ..Stroke::default()
    };
    if let Some(path) = path {
        canvas.stroke_path(&path, paint, &line, place, None);
    }
}

fn polygon(path: &mut PathBuilder, points: &[(f32, f32)]) {
    for (i, &(x, y)) in points.iter().enumerate() {
        if i == 0 {
            path.move_to(x, y);
        } else {
            path.line_to(x, y);
        }
    }
    path.close();
}

/// How far a curve's handles reach to draw a quarter of a circle, for each point of radius.
const ROUND: f32 = 0.5523;

/// The round top of a figure, from `(5, 14.5)` over to `(24, 14.5)`.
fn arch(path: &mut PathBuilder) {
    let k = 9.5 * ROUND;
    path.cubic_to(5.0, 14.5 - k, 14.5 - k, 5.0, 14.5, 5.0);
    path.cubic_to(14.5 + k, 5.0, 24.0, 14.5 - k, 24.0, 14.5);
}

/// The round bottom of a figure, from `(24, 51.5)` under to `(5, 51.5)`.
fn cup(path: &mut PathBuilder) {
    let k = 9.5 * ROUND;
    path.cubic_to(24.0, 51.5 + k, 14.5 + k, 61.0, 14.5, 61.0);
    path.cubic_to(14.5 - k, 61.0, 5.0, 51.5 + k, 5.0, 51.5);
}

/// An upright ring with half circles for its ends, along the line its stroke follows.
fn stadium(path: &mut PathBuilder, left: f32, top: f32, right: f32, bottom: f32) {
    let r = (right - left) / 2.0;
    let (x, k) = (left + r, r * ROUND);
    path.move_to(left, top + r);
    path.cubic_to(left, top + r - k, x - k, top, x, top);
    path.cubic_to(x + k, top, right, top + r - k, right, top + r);
    path.line_to(right, bottom - r);
    path.cubic_to(right, bottom - r + k, x + k, bottom, x, bottom);
    path.cubic_to(x - k, bottom, left, bottom - r + k, left, bottom - r);
    path.close();
}

fn six(path: &mut PathBuilder) {
    path.move_to(24.0, 21.0);
    path.line_to(24.0, 14.5);
    let k = 9.5 * ROUND;
    path.cubic_to(24.0, 14.5 - k, 14.5 + k, 5.0, 14.5, 5.0);
    path.cubic_to(14.5 - k, 5.0, 5.0, 14.5 - k, 5.0, 14.5);
    path.line_to(5.0, 51.5);
    path.cubic_to(5.0, 51.5 + k, 14.5 - k, 61.0, 14.5, 61.0);
    path.cubic_to(14.5 + k, 61.0, 24.0, 51.5 + k, 24.0, 51.5);
    path.line_to(24.0, 41.0);
    path.cubic_to(24.0, 35.0, 20.0, 31.0, 14.5, 31.0);
    path.cubic_to(9.5, 31.0, 5.0, 35.0, 5.0, 41.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_figure_fills_its_box_and_stays_in_it() {
        let mut paint = Paint::default();
        paint.set_color_rgba8(0, 0, 0, 255);
        for figure in "0123456789:".chars() {
            let mut canvas = Pixmap::new(50, 90).unwrap();
            draw_one(
                &mut canvas,
                figure,
                Transform::from_translate(10.0, 10.0),
                &paint,
            );
            let inked: Vec<(u32, u32)> = (0..50 * 90)
                .filter(|i| canvas.pixels()[*i as usize].alpha() > 128)
                .map(|i| (i % 50, i / 50))
                .collect();
            let across = inked.iter().map(|p| p.0);
            let down = inked.iter().map(|p| p.1);
            let right = 10 + width(figure) as u32;
            assert!(across.clone().min().unwrap() >= 10, "{figure}");
            assert!(across.clone().max().unwrap() < right, "{figure}");
            assert!(down.clone().min().unwrap() >= 10, "{figure}");
            assert!(down.clone().max().unwrap() < 10 + HEIGHT as u32, "{figure}");
        }
    }

    #[test]
    fn a_colon_stands_between_hours_and_minutes_in_any_format() {
        assert_eq!(figures("21:35"), "21:35");
        assert_eq!(figures("9.05"), "9:05");
        assert_eq!(figures("21 h 35"), "21:35");
    }
}
