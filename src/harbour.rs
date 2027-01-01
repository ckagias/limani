//! The harbor Limani is named for, drawn in whole pixels for Settings: houses and a chapel on
//! the left, a lighthouse on its breakwater on the right, a fishing boat, and along the bottom
//! the quay that a Dock stands on. Dusk in dark, day in light. It's drawn small and enlarged,
//! so its pixels are the size of a Buddy's.

use tiny_skia::Pixmap;

/// What to draw.
pub struct View {
    pub dark: bool,
    /// Time in milliseconds, for the water, the stars and the boat.
    pub ms: u64,
    /// Whether there's a sky; without one the harbor stands on whatever is under it.
    pub sky: bool,
    /// Where the boat's left end is, in the scene's pixels.
    pub boat: i32,
}

/// The scene `width` by `height` pixels on screen, each of its own pixels `pixel` of them. Its
/// bottom stands on the picture's, and what's over the top is cut off.
pub fn picture(width: u32, height: u32, pixel: u32, view: &View) -> Option<Pixmap> {
    let pixel = pixel.max(1);
    let (w, h) = (width.div_ceil(pixel), height.div_ceil(pixel));
    let small = scene(w, h, view)?;
    let mut large = Pixmap::new(width, height)?;
    enlarge(&small, pixel as usize, &mut large);
    Some(large)
}

/// Fills `large` with `small`, each of its pixels `pixel` wide, their bottoms level. Rows are
/// copied, as the Buddy's stage does this many times a second.
fn enlarge(small: &Pixmap, pixel: usize, large: &mut Pixmap) {
    let (width, height) = (large.width() as usize, large.height() as usize);
    let (from, across) = (small.data(), small.width() as usize);
    let above = small.height() as usize * pixel - height;
    let line = width * 4;
    let data = large.data_mut();
    for y in 0..height {
        let row = (y + above) / pixel;
        // The same row of the small picture as the line before: that line again.
        if y > 0 && (y - 1 + above) / pixel == row {
            data.copy_within((y - 1) * line..y * line, y * line);
            continue;
        }
        let from = &from[row * across * 4..][..across * 4];
        for (x, to) in data[y * line..][..line]
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .enumerate()
        {
            to.copy_from_slice(&from[x / pixel * 4..][..4]);
        }
    }
}

struct Brush {
    canvas: Pixmap,
}

impl Brush {
    /// Fills a rectangle with `rgb` at `alpha` over what's there.
    fn wash(&mut self, x: i32, y: i32, w: i32, h: i32, rgb: u32, alpha: u8) {
        let (width, height) = (self.canvas.width() as i32, self.canvas.height() as i32);
        let a = u32::from(alpha);
        let from = [rgb >> 16 & 255, rgb >> 8 & 255, rgb & 255, 255];
        let data = self.canvas.data_mut();
        for row in y.max(0)..(y + h).min(height) {
            for column in x.max(0)..(x + w).min(width) {
                let at = ((row * width + column) * 4) as usize;
                for (i, &c) in from.iter().enumerate() {
                    // Premultiplied, so the same sum does for the colors and the alpha.
                    let under = u32::from(data[at + i]);
                    data[at + i] = ((c * a + under * (255 - a) + 127) / 255) as u8;
                }
            }
        }
    }

    fn fill(&mut self, x: i32, y: i32, w: i32, h: i32, rgb: u32) {
        self.wash(x, y, w, h, rgb, 255);
    }
}

/// The scene at one of its own pixels to one of the picture's.
fn scene(w: u32, h: u32, view: &View) -> Option<Pixmap> {
    let mut brush = Brush {
        canvas: Pixmap::new(w, h)?,
    };
    let b = &mut brush;
    let (w, h) = (w as i32, h as i32);
    let light = !view.dark;
    let t = view.ms;
    let pick = |day: u32, dusk: u32| if light { day } else { dusk };
    let (quay, sea) = (h - 9, h - 24);

    // The sky, in bands with a ragged edge between them, then what hangs in it.
    let moon = w * 66 / 100;
    if view.sky {
        let sky = if light {
            [0x5f9fe0, 0x7cb5ea, 0x9ccbf0, 0xc4e0f4, 0xeadfd0]
        } else {
            [0x141a36, 0x1e2550, 0x33305e, 0x594070, 0xa45f72]
        };
        let band = (sea.max(1) + 4) / 5;
        for (i, &color) in sky.iter().enumerate() {
            let i = i as i32;
            // The first one reaches up over whatever is left.
            let top = if i == 0 { 0 } else { i * band };
            b.fill(0, top, w, band, color);
            if i > 0 {
                for x in (0..w).step_by(2) {
                    b.fill(x + i % 2, i * band - 1, 1, 1, color);
                    if x % 6 == 0 {
                        b.fill(x, i * band - 3, 1, 1, color);
                    }
                }
            }
        }
        if !light {
            const STARS: [(i32, i32); 12] = [
                (12, 4),
                (31, 11),
                (58, 3),
                (77, 14),
                (96, 6),
                (121, 10),
                (139, 3),
                (163, 15),
                (188, 5),
                (199, 18),
                (45, 19),
                (108, 19),
            ];
            for across in (0..w).step_by(204) {
                for (i, &(x, y)) in STARS.iter().enumerate() {
                    if y < sea - 6 {
                        let dim = (t / 700 + i as u64).is_multiple_of(7);
                        b.fill(across + x, y, 1, 1, if dim { 0x8f8fc0 } else { 0xf1ecd8 });
                    }
                }
            }
        }
        let disc = pick(0xffe9a8, 0xf3ecd2);
        b.fill(moon + 1, 7, 4, 6, disc);
        b.fill(moon, 8, 6, 4, disc);
        if !light {
            // A bite out of it: a crescent.
            b.fill(moon + 3, 8, 2, 2, 0x141a36);
            b.fill(moon + 4, 7, 1, 1, 0x141a36);
        }
    }

    // The island across the water.
    let isle = pick(0x7d93b8, 0x3a3560);
    for x in w * 28 / 100..w * 78 / 100 {
        let u = (x as f32 / w as f32 - 0.28) / 0.5;
        let high = (u * std::f32::consts::PI).sin() * 8.0
            + (u * 17.0).sin() * 1.2
            + (u * 41.0).sin() * 0.6;
        let high = high.round() as i32;
        if high > 0 {
            b.fill(x, sea - high, 1, high, isle);
        }
    }

    // The water, darker towards the quay, with what the light leaves on it.
    let water = if light {
        [0x3f86b8, 0x35749f, 0x2d6388]
    } else {
        [0x25406a, 0x1c335a, 0x162848]
    };
    b.fill(0, sea, w, 6, water[0]);
    b.fill(0, sea + 6, w, 5, water[1]);
    b.fill(0, sea + 11, w, quay - sea - 11, water[2]);
    b.fill(0, sea, w, 1, pick(0xa8d4e8, 0x8c6a8a));
    let glint = pick(0xbfe3f2, 0xd9a878);
    let drift = (t / 260) as i32;
    for i in 0..26 * (w / 204 + 1) {
        let y = sea + 2 + (i * 5) % (quay - sea - 3).max(1);
        let x = (i * 37 + (drift + i) % 3).rem_euclid(w);
        b.fill(
            x,
            y,
            2 + i % 3,
            1,
            if i % 4 != 0 { water[0] } else { glint },
        );
    }
    let ripple = (t / 400) as i32;
    for y in (sea + 1..quay).step_by(2) {
        b.fill(moon + (y + ripple) % 3, y, 5 - (y - sea) % 3, 1, glint);
    }

    // The village on its hill, left.
    let rock = pick(0x8a8a72, 0x2c2a45);
    for (x, high) in [(0, 16), (8, 13), (16, 10), (24, 7), (31, 4), (36, 2)] {
        b.fill(x, sea + 3 - high, 9, high, rock);
    }
    let wall = pick(0xf4efe4, 0xd8d2c8);
    let shade = pick(0xcfc8bb, 0xa59fa6);
    let roof = pick(0xffffff, 0xf3ecdd);
    let window = pick(0x35679a, 0xffd27a);
    let blue = 0x3d6fb0;
    // Left, top, width, height, wall, its shaded side, and whether it has a door.
    let houses = [
        (1, sea - 19, 9, 8, wall, shade, false),
        (12, sea - 14, 11, 9, 0xe4b9a0, 0xb98d82, false),
        (2, sea - 9, 12, 12, wall, shade, true),
        (16, sea - 5, 10, 8, 0xd9c48f, 0xab9670, true),
        (27, sea - 6, 9, 9, wall, shade, true),
    ];
    for (x, y, across, high, color, side, door) in houses {
        b.fill(x, y, across, high, color);
        b.fill(x + across - 2, y, 2, high, side);
        b.fill(x, y, across, 1, roof);
        b.fill(x + 2, y + 2, 2, 2, window);
        if across > 8 {
            b.fill(x + 6, y + 2, 2, 2, window);
        }
        if door {
            b.fill(x + across / 2 - 1, y + high - 4, 2, 4, blue);
        }
    }
    // The chapel with its blue dome.
    b.fill(25, sea - 13, 9, 7, wall);
    b.fill(32, sea - 13, 2, 7, shade);
    b.fill(27, sea - 16, 5, 1, 0x4f86c9);
    b.fill(26, sea - 15, 7, 2, blue);
    b.fill(29, sea - 18, 1, 2, wall);
    b.fill(28, sea - 17, 3, 1, wall);
    b.fill(29, sea - 10, 1, 2, blue);
    // Bougainvillea.
    let flowers = [
        (0, 11),
        (1, 10),
        (2, 11),
        (3, 10),
        (1, 12),
        (14, 6),
        (15, 5),
        (15, 7),
        (14, 4),
        (0, 9),
    ];
    for (i, (x, up)) in flowers.into_iter().enumerate() {
        let color = if i % 3 != 0 { 0xc2497e } else { 0xe2709d };
        b.fill(x, sea - up, 2, 1, color);
    }

    // The breakwater and its lighthouse, right.
    let lx = w - 22;
    for (back, high) in [(34, 3), (29, 5), (24, 6), (16, 6), (9, 4)] {
        b.fill(w - back, sea + 6 - high, 9, high, rock);
        b.fill(w - back + 1, sea + 6 - high, 4, 1, pick(0xa4a48c, 0x474368));
    }
    // Every part an odd width about `lx`, so it stands straight: 5 pixels wide, 7 lower down.
    for i in 0..18 {
        let y = sea - 18 + i;
        let half = if i < 10 { 2 } else { 3 };
        let red = (3..7).contains(&i) || (12..16).contains(&i);
        b.fill(
            lx - half,
            y,
            2 * half + 1,
            1,
            if red { 0xc8503f } else { wall },
        );
        b.fill(lx + half, y, 1, 1, if red { 0x943a38 } else { shade });
    }
    let iron = 0x2a2438;
    b.fill(lx - 4, sea - 19, 9, 1, iron);
    b.fill(lx - 2, sea - 23, 5, 4, 0xffe39a);
    b.fill(lx, sea - 23, 1, 4, 0xd9a441);
    b.fill(lx - 3, sea - 25, 7, 2, iron);
    b.fill(lx - 1, sea - 26, 3, 1, iron);
    b.fill(lx - 1, sea - 2, 3, 4, iron);
    if !light {
        // The lamp's glow.
        b.wash(lx - 4, sea - 23, 2, 4, 0xffe39a, 56);
        b.wash(lx + 3, sea - 23, 2, 4, 0xffe39a, 56);
        b.wash(lx - 7, sea - 22, 3, 2, 0xffe39a, 26);
        b.wash(lx + 5, sea - 22, 3, 2, 0xffe39a, 26);
    }

    // A fishing boat, bobbing.
    let (bx, by) = (view.boat, sea + 3 + (t / 900 % 2) as i32);
    b.fill(bx + 7, by - 11, 1, 10, iron);
    b.fill(bx + 8, by - 10, 1, 1, 0xc8503f);
    b.fill(bx + 9, by - 10, 3, 2, 0xc8503f);
    b.fill(bx, by - 2, 2, 1, 0xb5443a);
    b.fill(bx + 15, by - 2, 2, 1, 0xb5443a);
    b.fill(bx + 1, by - 1, 15, 1, 0xf3ecdd);
    b.fill(bx + 2, by, 13, 2, 0xb5443a);
    b.fill(bx + 3, by + 2, 11, 1, 0x274d7a);

    // The quay.
    b.fill(0, quay, w, 9, pick(0xa39c93, 0x55506a));
    b.fill(0, quay, w, 1, pick(0xd4cec4, 0x8b84a0));
    b.fill(0, quay + 1, w, 1, pick(0xbbb4aa, 0x6c6684));
    let mortar = pick(0x857e76, 0x403c55);
    b.fill(0, quay + 5, w, 1, mortar);
    for x in (3..w).step_by(13) {
        b.fill(x, quay + 2, 1, 3, mortar);
    }
    for x in (9..w).step_by(13) {
        b.fill(x, quay + 6, 1, 3, mortar);
    }
    Some(brush.canvas)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(dark: bool, ms: u64, sky: bool) -> View {
        View {
            dark,
            ms,
            sky,
            boat: 20,
        }
    }

    #[test]
    fn it_draws_at_any_size_and_fills_its_picture() {
        for (w, h, pixel) in [
            (1, 1, 1),
            (7, 3, 4),
            (250, 104, 2),
            (765, 240, 4),
            (1600, 250, 5),
        ] {
            for dark in [true, false] {
                let drawn = picture(w, h, pixel, &view(dark, 0, true)).unwrap();
                assert_eq!((drawn.width(), drawn.height()), (w, h));
                assert!(drawn.pixels().iter().all(|p| p.alpha() == 255));
            }
        }
    }

    #[test]
    fn without_a_sky_what_is_under_it_shows() {
        let drawn = picture(250, 104, 2, &view(true, 0, false)).unwrap();
        assert_eq!(drawn.pixel(125, 0).unwrap().alpha(), 0);
        assert_eq!(drawn.pixel(125, 103).unwrap().alpha(), 255);
    }

    #[test]
    fn the_water_moves_and_day_differs_from_dusk() {
        let at = |dark, ms| picture(600, 192, 3, &view(dark, ms, true)).unwrap();
        assert!(at(true, 0).data() != at(true, 900).data());
        assert!(at(true, 0).data() != at(false, 0).data());
    }
}
