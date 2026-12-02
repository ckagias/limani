//! Draws Limani's icon, a gear after macOS's System Settings, and writes it to
//! `assets/limani.ico` at every size Windows asks for. Run with
//! `cargo run --release --example make_icon` after changing the drawing.

use std::f32::consts::TAU;

use tiny_skia::{
    Color, FillRule, GradientStop, LinearGradient, Paint, PathBuilder, Pixmap, Point, Shader,
    SpreadMode, Transform,
};

const SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];

fn main() {
    let pngs: Vec<Vec<u8>> = SIZES
        .iter()
        .map(|&size| draw(size).encode_png().expect("png"))
        .collect();
    // An .ico file: a header, a directory entry per size, then each picture as a PNG.
    let mut ico = Vec::new();
    ico.extend_from_slice(&[0, 0, 1, 0]);
    ico.extend_from_slice(&(SIZES.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * SIZES.len() as u32;
    for (&size, png) in SIZES.iter().zip(&pngs) {
        let side = if size >= 256 { 0 } else { size as u8 };
        ico.extend_from_slice(&[side, side, 0, 0]);
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&32u16.to_le_bytes());
        ico.extend_from_slice(&(png.len() as u32).to_le_bytes());
        ico.extend_from_slice(&offset.to_le_bytes());
        offset += png.len() as u32;
    }
    for png in &pngs {
        ico.extend_from_slice(png);
    }
    std::fs::write("assets/limani.ico", ico).expect("write icon");
    std::fs::write("assets/limani.png", &pngs[SIZES.len() - 1]).expect("write preview");
    println!("wrote assets/limani.ico");
}

fn gradient(top: f32, bottom: f32, from: Color, to: Color) -> Shader<'static> {
    LinearGradient::new(
        Point::from_xy(0.0, top),
        Point::from_xy(0.0, bottom),
        vec![GradientStop::new(0.0, from), GradientStop::new(1.0, to)],
        SpreadMode::Pad,
        Transform::identity(),
    )
    .expect("gradient")
}

fn rounded_square(x: f32, y: f32, side: f32, r: f32) -> tiny_skia::Path {
    let k = r * 0.552_284_8;
    let mut p = PathBuilder::new();
    let (l, t, rt, b) = (x, y, x + side, y + side);
    p.move_to(l + r, t);
    p.line_to(rt - r, t);
    p.cubic_to(rt - r + k, t, rt, t + r - k, rt, t + r);
    p.line_to(rt, b - r);
    p.cubic_to(rt, b - r + k, rt - r + k, b, rt - r, b);
    p.line_to(l + r, b);
    p.cubic_to(l + r - k, b, l, b - r + k, l, b - r);
    p.line_to(l, t + r);
    p.cubic_to(l, t + r - k, l + r - k, t, l + r, t);
    p.close();
    p.finish().expect("square")
}

/// A gear with `teeth` teeth around `(cx, cy)`, between radii `inner` and `outer`.
fn gear(cx: f32, cy: f32, inner: f32, outer: f32, teeth: usize) -> tiny_skia::Path {
    let pitch = TAU / teeth as f32;
    let at = |angle: f32, r: f32| (cx + r * angle.cos(), cy + r * angle.sin());
    let mut p = PathBuilder::new();
    for i in 0..teeth {
        let a = i as f32 * pitch - TAU / 4.0;
        let points = [
            at(a - pitch * 0.30, inner),
            at(a - pitch * 0.17, outer),
            at(a + pitch * 0.17, outer),
            at(a + pitch * 0.30, inner),
        ];
        for (j, (x, y)) in points.into_iter().enumerate() {
            if i == 0 && j == 0 {
                p.move_to(x, y);
            } else {
                p.line_to(x, y);
            }
        }
        // Along the gear's body to the next tooth.
        let steps = 4;
        for k in 1..=steps {
            let t = a + pitch * 0.30 + pitch * 0.40 * k as f32 / steps as f32;
            let (x, y) = at(t, inner);
            p.line_to(x, y);
        }
    }
    p.close();
    p.finish().expect("gear")
}

fn circle(cx: f32, cy: f32, r: f32) -> tiny_skia::Path {
    PathBuilder::from_circle(cx, cy, r).expect("circle")
}

fn draw(size: u32) -> Pixmap {
    let mut pixmap = Pixmap::new(size, size).expect("size");
    let s = size as f32;
    let id = Transform::identity();
    let mut paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    let fill = |pixmap: &mut Pixmap, path: &tiny_skia::Path, paint: &Paint| {
        pixmap.fill_path(path, paint, FillRule::EvenOdd, id, None);
    };
    let rgb = |r, g, b| Color::from_rgba8(r, g, b, 255);

    // The grey tile, lit from above.
    let margin = s * 0.03;
    let side = s - 2.0 * margin;
    let tile = rounded_square(margin, margin, side, side * 0.225);
    paint.shader = gradient(margin, margin + side, rgb(160, 160, 167), rgb(88, 88, 94));
    fill(&mut pixmap, &tile, &paint);

    let (cx, cy) = (s / 2.0, s / 2.0);
    // A dark well the gear sits in.
    paint.shader = gradient(
        cy - s * 0.38,
        cy + s * 0.38,
        rgb(36, 36, 40),
        rgb(62, 62, 68),
    );
    fill(&mut pixmap, &circle(cx, cy, s * 0.385), &paint);

    // The gear: bright metal, teeth outward, with a hole in the middle.
    let teeth = if size <= 24 { 8 } else { 12 };
    let mut body = PathBuilder::new();
    body.push_path(&gear(cx, cy, s * 0.255, s * 0.335, teeth));
    body.push_circle(cx, cy, s * 0.105);
    let body = body.finish().expect("body");
    paint.shader = gradient(
        cy - s * 0.34,
        cy + s * 0.34,
        rgb(240, 240, 244),
        rgb(168, 168, 176),
    );
    fill(&mut pixmap, &body, &paint);

    // A small hub inside the hole, as on macOS's gear.
    if size >= 32 {
        paint.shader = gradient(
            cy - s * 0.06,
            cy + s * 0.06,
            rgb(210, 210, 216),
            rgb(140, 140, 148),
        );
        let mut hub = PathBuilder::new();
        hub.push_circle(cx, cy, s * 0.065);
        hub.push_circle(cx, cy, s * 0.035);
        fill(&mut pixmap, &hub.finish().expect("hub"), &paint);
    }
    pixmap
}
