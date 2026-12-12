//! Draws Limani's icon, a glass anchor standing in water after the icons of macOS Tahoe, and
//! writes it to `assets/limani.ico` at every size Windows asks for. Run with
//! `cargo run --release --example make_icon` after changing the drawing.

use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Mask, Paint, Path,
    PathBuilder, Pixmap, PixmapPaint, Point, Shader, SpreadMode, Stroke, Transform,
};

const SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];

/// Everything is drawn in a 1024 square.
const UNITS: f32 = 1024.0;
const MARGIN: f32 = 31.0;
const SIDE: f32 = UNITS - 2.0 * MARGIN;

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

fn draw(size: u32) -> Pixmap {
    let mut canvas = Canvas::new(size);
    // Everything is painted past the tile's edges and cut to its shape once, at the end, so
    // that edge stays clean.
    let tile = squircle(MARGIN, SIDE);
    canvas.fill(
        &build(|p| {
            p.push_rect(tiny_skia::Rect::from_xywh(0.0, 0.0, UNITS, UNITS).expect("rect"));
        }),
        linear(
            (0.0, MARGIN),
            (0.0, UNITS - MARGIN),
            &[(0.0, rgb(0x57d0f5)), (1.0, rgb(0x0e58cf))],
        ),
    );
    // The smallest sizes have no room for the water: the anchor alone, heavier.
    let small = size <= 24;
    let (scale, lift, weight) = if small {
        (1.1, 0.0, 1.3)
    } else {
        (0.96, -38.0, 1.0)
    };
    canvas.slab(
        Glass {
            top: 0xffffff,
            low: 0xdcebff,
            from: 180.0,
            to: 850.0,
            opacity: 0.97,
            bevel: 30.0,
            shadow: 0.28,
        },
        |c| {
            let before = c.at;
            c.at = before
                .pre_translate(512.0, 512.0 + lift)
                .pre_scale(scale, scale)
                .pre_translate(-512.0, -512.0);
            anchor(c, weight);
            c.at = before;
        },
    );
    if !small {
        canvas.slab(
            Glass {
                top: 0x7fe3ff,
                low: 0x0a48b8,
                from: 650.0,
                to: 1000.0,
                opacity: 0.5,
                bevel: 26.0,
                shadow: 0.3,
            },
            |c| c.fill(&water(690.0, 66.0, 520.0, 20.0), black()),
        );
    }
    // The light along the tile's edge.
    canvas.line(
        &tile,
        15.0,
        linear(
            (MARGIN, MARGIN),
            (UNITS - MARGIN, UNITS - MARGIN),
            &[
                (0.0, rgba(0xffffff, 0.55)),
                (0.3, rgba(0xffffff, 0.06)),
                (0.7, rgba(0xffffff, 0.06)),
                (1.0, rgba(0xffffff, 0.3)),
            ],
        ),
    );
    canvas.cut_to(&tile);
    canvas.shrunk(size)
}

/// The anchor, its strokes `weight` times their usual width.
fn anchor(c: &mut Canvas, weight: f32) {
    c.line(&circle(512.0, 256.0, 62.0), 54.0 * weight, black());
    c.line(
        &segment((512.0, 330.0), (512.0, 788.0)),
        72.0 * weight,
        black(),
    );
    c.line(
        &segment((390.0, 418.0), (634.0, 418.0)),
        70.0 * weight,
        black(),
    );
    let arms = build(|p| {
        p.move_to(248.0, 586.0);
        p.cubic_to(264.0, 718.0, 382.0, 794.0, 512.0, 794.0);
        p.cubic_to(642.0, 794.0, 760.0, 718.0, 776.0, 586.0);
    });
    c.line(&arms, 72.0 * weight, black());
    for (tip, side) in [(248.0_f32, -1.0_f32), (776.0, 1.0)] {
        let barb = build(|p| {
            p.move_to(tip - side * 4.0, 538.0);
            p.line_to(tip + side * 66.0, 636.0);
            p.line_to(tip - side * 78.0, 636.0);
            p.close();
        });
        c.fill(&barb, black());
        c.line(&barb, 44.0 * weight, black());
    }
}

/// A slab of glass: what's behind shows through, blurred and tinted from `top` at height
/// `from` to `low` at `to`, and its rounded edge catches the light from the top left.
struct Glass {
    top: u32,
    low: u32,
    from: f32,
    to: f32,
    opacity: f32,
    bevel: f32,
    shadow: f32,
}

struct Canvas {
    map: Pixmap,
    at: Transform,
    /// Pixels to a unit.
    scale: f32,
}

impl Canvas {
    /// A canvas about 1024 pixels wide, a whole number of times the size wanted.
    fn new(size: u32) -> Self {
        let side = size * (UNITS as u32 / size);
        let scale = side as f32 / UNITS;
        Canvas {
            map: Pixmap::new(side, side).expect("size"),
            at: Transform::from_scale(scale, scale),
            scale,
        }
    }

    /// Keeps only what's inside `path`.
    fn cut_to(&mut self, path: &Path) {
        let mut mask = Mask::new(self.map.width(), self.map.height()).expect("mask");
        mask.fill_path(path, FillRule::Winding, true, self.at);
        self.map.apply_mask(&mask);
    }

    fn fill(&mut self, path: &Path, shader: Shader<'static>) {
        let paint = Paint {
            shader,
            anti_alias: true,
            ..Paint::default()
        };
        self.map
            .fill_path(path, &paint, FillRule::Winding, self.at, None);
    }

    fn line(&mut self, path: &Path, width: f32, shader: Shader<'static>) {
        let paint = Paint {
            shader,
            anti_alias: true,
            ..Paint::default()
        };
        let stroke = Stroke {
            width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        self.map.stroke_path(path, &paint, &stroke, self.at, None);
    }

    /// Lays a slab of glass in the shape `shape` draws.
    fn slab(&mut self, glass: Glass, shape: impl Fn(&mut Canvas)) {
        let (w, h) = (self.map.width() as usize, self.map.height() as usize);
        let blank = Pixmap::new(w as u32, h as u32).expect("shape");
        let under = std::mem::replace(&mut self.map, blank);
        shape(self);
        let mask = std::mem::replace(&mut self.map, under);

        // Its shadow on what's below.
        let mut shade = mask.clone();
        for px in shade.data_mut().chunks_exact_mut(4) {
            let a = px[3] as f32 * glass.shadow;
            px.copy_from_slice(&[0, 0, (a * 0.16) as u8, a as u8]);
        }
        blur(&mut shade, (30.0 * self.scale) as usize);
        self.map.draw_pixmap(
            0,
            (20.0 * self.scale) as i32,
            shade.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );

        let mut behind = self.map.clone();
        blur(&mut behind, (16.0 * self.scale) as usize);
        // The shape softened: how far in from its edge each pixel is.
        let mut height = mask.clone();
        let soften = ((glass.bevel * self.scale) as usize).max(2);
        blur(&mut height, soften / 2);
        let step = (soften / 3).max(1);

        let (mask, behind, height) = (mask.data(), behind.data(), height.data());
        let channel = |v: u32, shift: u32| ((v >> shift) & 0xff) as f32;
        let out = self.map.data_mut();
        for y in 0..h {
            let t =
                ((y as f32 / self.scale - glass.from) / (glass.to - glass.from)).clamp(0.0, 1.0);
            for x in 0..w {
                let at = (y * w + x) * 4;
                let a = mask[at + 3] as f32 / 255.0;
                if a == 0.0 {
                    continue;
                }
                let tall =
                    |x: usize, y: usize| height[(y.min(h - 1) * w + x.min(w - 1)) * 4 + 3] as f32;
                let gx = tall(x + step, y) - tall(x.saturating_sub(step), y);
                let gy = tall(x, y + step) - tall(x, y.saturating_sub(step));
                let length = (gx * gx + gy * gy).sqrt();
                // Outwards is where the height falls.
                let (nx, ny) = if length > 0.5 {
                    (-gx / length, -gy / length)
                } else {
                    (0.0, 0.0)
                };
                let edge = ((1.0 - tall(x, y) / 255.0) * 2.0).clamp(0.0, 1.0);
                let facing = nx * -0.6 + ny * -0.8;
                let light = edge.powf(1.6)
                    * (facing.max(0.0).powi(2) + 0.75 * (-facing).max(0.0).powi(3))
                    + edge.powi(6) * 0.25;
                let dim = edge * (-facing).max(0.0) * (1.0 - edge) * 0.3;
                for (i, shift) in [16, 8, 0].into_iter().enumerate() {
                    let top = channel(glass.top, shift);
                    let tint = top + (channel(glass.low, shift) - top) * t;
                    let back = behind[at + i] as f32;
                    let base = back + (tint - back) * glass.opacity;
                    let lit = base * (1.0 - dim) + (255.0 - base) * light.min(1.0) * 0.95;
                    out[at + i] = (lit * a + out[at + i] as f32 * (1.0 - a)) as u8;
                }
            }
        }
    }

    /// The picture at `size`, each of its pixels the mean of the canvas's.
    fn shrunk(self, size: u32) -> Pixmap {
        let mut out = Pixmap::new(size, size).expect("size");
        let wide = self.map.width() as usize;
        let over = wide / size as usize;
        let from = self.map.data();
        for (i, px) in out.data_mut().chunks_exact_mut(4).enumerate() {
            let (x, y) = (i % size as usize, i / size as usize);
            let mut sum = [0u32; 4];
            for dy in 0..over {
                for dx in 0..over {
                    let at = ((y * over + dy) * wide + x * over + dx) * 4;
                    for c in 0..4 {
                        sum[c] += from[at + c] as u32;
                    }
                }
            }
            for c in 0..4 {
                px[c] = (sum[c] / (over * over) as u32) as u8;
            }
        }
        out
    }
}

/// Three box blurs, near enough a Gaussian one.
fn blur(map: &mut Pixmap, radius: usize) {
    if radius == 0 {
        return;
    }
    let (w, h) = (map.width() as usize, map.height() as usize);
    let data = map.data_mut();
    let mut line = Vec::new();
    for _ in 0..3 {
        // Every row, then every column.
        for (count, len, step, next) in [(h, w, 1, w), (w, h, w, 1)] {
            for i in 0..count {
                line.clear();
                line.extend((0..len).map(|j| {
                    let at = (i * next + j * step) * 4;
                    [data[at], data[at + 1], data[at + 2], data[at + 3]]
                }));
                let mut sum = [0u32; 4];
                for px in &line[..=radius.min(len - 1)] {
                    for c in 0..4 {
                        sum[c] += px[c] as u32;
                    }
                }
                for j in 0..len {
                    let at = (i * next + j * step) * 4;
                    for c in 0..4 {
                        data[at + c] = (sum[c] / (2 * radius as u32 + 1)) as u8;
                        if j + radius + 1 < len {
                            sum[c] += line[j + radius + 1][c] as u32;
                        }
                        if j >= radius {
                            sum[c] -= line[j - radius][c] as u32;
                        }
                    }
                }
            }
        }
    }
}

fn rgb(c: u32) -> Color {
    rgba(c, 1.0)
}

fn rgba(c: u32, a: f32) -> Color {
    Color::from_rgba8((c >> 16) as u8, (c >> 8) as u8, c as u8, (a * 255.0) as u8)
}

/// What a glass shape is drawn in: only where it is matters.
fn black() -> Shader<'static> {
    Shader::SolidColor(rgb(0x000000))
}

fn linear(from: (f32, f32), to: (f32, f32), stops: &[(f32, Color)]) -> Shader<'static> {
    LinearGradient::new(
        Point::from_xy(from.0, from.1),
        Point::from_xy(to.0, to.1),
        stops
            .iter()
            .map(|&(p, c)| GradientStop::new(p, c))
            .collect(),
        SpreadMode::Pad,
        Transform::identity(),
    )
    .expect("gradient")
}

fn build(f: impl FnOnce(&mut PathBuilder)) -> Path {
    let mut p = PathBuilder::new();
    f(&mut p);
    p.finish().expect("path")
}

fn circle(x: f32, y: f32, r: f32) -> Path {
    PathBuilder::from_circle(x, y, r).expect("circle")
}

fn segment(a: (f32, f32), b: (f32, f32)) -> Path {
    build(|p| {
        p.move_to(a.0, a.1);
        p.line_to(b.0, b.1);
    })
}

/// The tile: a square whose corners ease into its sides, as macOS's icons do.
fn squircle(x: f32, side: f32) -> Path {
    let r = side * 0.36;
    let n = 3.27_f32;
    let steps = 40;
    let (near, far) = (x + r, x + side - r);
    // Each corner's centre and which way it bulges, clockwise from the top right.
    let corners = [
        (far, near, 1.0, -1.0, true),
        (far, far, 1.0, 1.0, false),
        (near, far, -1.0, 1.0, true),
        (near, near, -1.0, -1.0, false),
    ];
    build(|p| {
        for (corner, (cx, cy, sx, sy, backwards)) in corners.into_iter().enumerate() {
            for i in 0..=steps {
                let i_ = if backwards { steps - i } else { i };
                let t = i_ as f32 / steps as f32 * std::f32::consts::FRAC_PI_2;
                let px = cx + sx * r * t.cos().max(0.0).powf(2.0 / n);
                let py = cy + sy * r * t.sin().max(0.0).powf(2.0 / n);
                if corner == 0 && i == 0 {
                    p.move_to(px, py);
                } else {
                    p.line_to(px, py);
                }
            }
        }
        p.close();
    })
}

/// Water from `y` down, its surface rippled.
fn water(y: f32, height: f32, length: f32, shift: f32) -> Path {
    build(|p| {
        let mut x = -length + shift;
        p.move_to(x, y);
        while x < UNITS {
            p.cubic_to(
                x + length * 0.3,
                y - height,
                x + length * 0.7,
                y + height,
                x + length,
                y,
            );
            x += length;
        }
        p.line_to(x, UNITS + 100.0);
        p.line_to(-length, UNITS + 100.0);
        p.close();
    })
}
