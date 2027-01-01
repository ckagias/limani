//! Draws the Dock: where each icon sits and how big it is as the pointer passes (the
//! magnification), and each frame of the icons, dots, dividers and bounces into a picture.

use std::rc::Rc;

use tiny_skia::{
    Color, FillRule, FilterQuality, Paint, Path, PathBuilder, Pixmap, PixmapPaint,
    PremultipliedColorU8, Rect, Stroke, Transform,
};

use crate::badges::{Badge, Progress, State};
use crate::settings::DockSide;

/// How far the magnification reaches either side of the cursor, in icon slots.
const REACH: f32 = 2.5;

/// Everything here is worked out as for a Dock along the bottom: `x` runs along the Dock and
/// `y` down towards the screen's edge. [`Layout::to_window`] and [`Layout::to_row`] turn that
/// into the window of a Dock at another edge and back.
pub struct Layout {
    pub side: DockSide,
    pub icon: u32,
    pub big: u32,
    /// Size of the icon right under the cursor, relative to its resting size.
    magnify: f32,
    pub gap: u32,
    pub pad: u32,
    /// Space between the bar and the bottom of the screen.
    pub margin: u32,
    pub count: u32,
    /// Icons with a divider just before them, separating the dock's sections.
    breaks: Vec<usize>,
    /// Extra space a divider takes, on top of the usual gap.
    divider: u32,
    /// Window x of the first icon's left edge when the dock is at rest.
    origin: u32,
    /// How wide each slot is, as a part of an icon's width: 1 for icons, less for a small
    /// spacer. Slots past the end of the list are icons.
    widths: Vec<f32>,
}

/// How wide a small spacer is, as a part of an icon.
pub const SMALL_SPACER: f32 = 0.5;

/// Where each icon sits and how big it is for one moment of the animation.
pub struct Frame {
    pub lefts: Vec<f32>,
    /// How tall each icon is drawn.
    pub sizes: Vec<f32>,
    /// How much room across each slot takes: its size, or less for a small spacer.
    pub widths: Vec<f32>,
}

impl Frame {
    fn right(&self) -> f32 {
        let last = self.lefts.len() - 1;
        self.lefts[last] + self.widths[last]
    }

    fn tallest(&self) -> f32 {
        self.sizes.iter().copied().fold(0.0, f32::max)
    }
}

impl Layout {
    /// `icon_size` is the resting icon size at 100% scaling, and `magnify` the size of the
    /// icon under the cursor relative to it. A divider goes just before each icon in `breaks`.
    pub fn new(count: usize, scale: f32, icon_size: f32, magnify: f32, breaks: &[usize]) -> Self {
        let px = |v: f32| (v * scale).round() as u32;
        let icon = px(icon_size);
        let count = count.max(1);
        let mut breaks: Vec<usize> = breaks
            .iter()
            .copied()
            .filter(|&b| b > 0 && b < count)
            .collect();
        breaks.sort_unstable();
        breaks.dedup();
        let mut layout = Self {
            side: DockSide::Bottom,
            icon,
            big: (icon as f32 * magnify).round() as u32,
            magnify,
            // Spacing keeps the proportions it has around a 48 px icon.
            gap: px(icon_size * 10.0 / 48.0),
            pad: px(icon_size * 10.0 / 48.0),
            margin: px(8.0),
            count: count as u32,
            breaks,
            divider: px(icon_size * 10.0 / 48.0),
            origin: 0,
            widths: Vec::new(),
        };
        layout.origin = layout.widest_reach().ceil() as u32 + 1;
        layout
    }

    /// The same layout for a Dock along `side`.
    pub fn on(mut self, side: DockSide) -> Self {
        self.side = side;
        self
    }

    /// The same layout with slot `i` `widths[i]` of an icon wide, for small spacers.
    pub fn with_widths(mut self, widths: Vec<f32>) -> Self {
        self.widths = widths;
        self.origin = self.widest_reach().ceil() as u32 + 1;
        self
    }

    /// Moves slot `from`'s width to `to`, as the icon in that slot is moved there, so a small
    /// spacer stays narrow wherever it is put.
    pub fn move_slot(&mut self, from: usize, to: usize) {
        if from.max(to) >= self.widths.len() || from == to {
            return;
        }
        let width = self.widths.remove(from);
        self.widths.insert(to, width);
        self.origin = self.widest_reach().ceil() as u32 + 1;
    }

    /// Slot `i`'s width as a part of an icon's.
    fn part(&self, i: usize) -> f32 {
        self.widths.get(i).copied().unwrap_or(1.0)
    }

    fn base(&self) -> f32 {
        self.icon as f32
    }

    fn slot(&self) -> f32 {
        (self.icon + self.gap) as f32
    }

    /// Row x of icon `i`'s left edge at rest.
    fn rest_left(&self, i: usize) -> f32 {
        let dividers = self.breaks.iter().filter(|&&b| b <= i).count();
        let narrowed: f32 = (0..i).map(|j| 1.0 - self.part(j)).sum();
        i as f32 * self.slot() - narrowed * self.base() + dividers as f32 * self.divider as f32
    }

    /// Width of the icon row at rest, first icon's left edge to last icon's right edge.
    fn row(&self) -> f32 {
        let last = self.count as usize - 1;
        self.rest_left(last) + self.base() * self.part(last)
    }

    /// Window x of the middle of each divider in `frame`.
    pub fn dividers(&self, frame: &Frame) -> Vec<f32> {
        self.breaks
            .iter()
            .filter_map(|&b| {
                let left_end = frame.lefts.get(b - 1)? + frame.widths.get(b - 1)?;
                Some((left_end + frame.lefts.get(b)?) / 2.0)
            })
            .collect()
    }

    /// The furthest the bar can reach past either end of the resting row, so the window has
    /// room for it. Dividers can make one side reach further; the window keeps the same room
    /// on both sides so the bar stays centred.
    fn widest_reach(&self) -> f32 {
        let pad = self.pad as f32;
        let row = self.row();
        let mut reach: f32 = pad;
        let mut u = -pad;
        while u <= row + pad {
            let frame = self.frame_at(u, 1.0);
            reach = reach
                .max(pad - frame.lefts[0])
                .max(frame.right() + pad - row);
            u += 1.0;
        }
        reach
    }

    /// How long the window is, along the Dock.
    pub fn length(&self) -> u32 {
        2 * self.origin + self.row() as u32
    }

    /// The bar's length at rest: all of the window that has to be on the screen.
    pub fn bar_length(&self) -> u32 {
        self.row() as u32 + 2 * self.pad
    }

    /// Depth of the dock itself: the bar plus room beyond it for magnified icons.
    pub fn thickness(&self) -> u32 {
        self.big + 2 * self.pad
    }

    /// The window reaches to the screen edge, so the dock can slide out of sight.
    pub fn depth(&self) -> u32 {
        self.thickness() + self.margin
    }

    /// The window's width and height.
    pub fn size(&self) -> (u32, u32) {
        if self.side.vertical() {
            (self.depth(), self.length())
        } else {
            (self.length(), self.depth())
        }
    }

    /// The window rectangle, as left, top, right and bottom, of the one from `(x0, y0)` to
    /// `(x1, y1)` as along the bottom.
    pub fn to_window(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> (f32, f32, f32, f32) {
        let depth = self.depth() as f32;
        match self.side {
            DockSide::Bottom => (x0, y0, x1, y1),
            DockSide::Left => (depth - y1, x0, depth - y0, x1),
            DockSide::Right => (y0, x0, y1, x1),
        }
    }

    /// Where the window's pixel `(x, y)` is, as along the bottom.
    pub fn to_row(&self, x: i32, y: i32) -> (i32, i32) {
        match self.side {
            DockSide::Bottom => (x, y),
            DockSide::Left => (y, self.depth() as i32 - 1 - x),
            DockSide::Right => (y, x),
        }
    }

    /// Space maximized windows must leave free at the Dock's edge of the screen for the bar.
    pub fn reserved(&self) -> u32 {
        self.icon + 2 * self.pad + self.margin
    }

    /// How far the dock moves towards the edge to be completely out of sight.
    pub fn hidden_drop(&self) -> f32 {
        self.depth() as f32
    }

    pub fn rest(&self) -> Frame {
        self.frame(0.0, 0.0)
    }

    /// The frame for a cursor at window x `cursor`, with magnification `amount` from 0 to 1.
    pub fn frame(&self, cursor: f32, amount: f32) -> Frame {
        let mut frame = self.frame_at(cursor - self.origin as f32, amount);
        for left in &mut frame.lefts {
            *left += self.origin as f32;
        }
        frame
    }

    /// Lays the icons out relative to the resting row, with the cursor at row x `u`.
    /// The point under the cursor stays under it, so icons never slide away from the pointer.
    fn frame_at(&self, u: f32, amount: f32) -> Frame {
        let (base, slot, row) = (self.base(), self.slot(), self.row());
        let pad = self.pad as f32;
        let u = u.clamp(-pad, row + pad);
        let reach = REACH * slot;
        let n = self.count as usize;

        let sizes: Vec<f32> = (0..n)
            .map(|i| {
                let distance = (u - (self.rest_left(i) + base * self.part(i) / 2.0)).abs();
                let weight = if distance < reach {
                    (1.0 + (std::f32::consts::PI * distance / reach).cos()) / 2.0
                } else {
                    0.0
                };
                base * (1.0 + (self.magnify - 1.0) * amount * weight)
            })
            .collect();

        let widths: Vec<f32> = sizes
            .iter()
            .enumerate()
            .map(|(i, size)| size * self.part(i))
            .collect();
        let gap = self.gap as f32;
        let mut lefts = Vec::with_capacity(n);
        let mut x = 0.0;
        for (i, width) in widths.iter().enumerate() {
            if self.breaks.contains(&i) {
                x += self.divider as f32;
            }
            lefts.push(x);
            x += width + gap;
        }
        let end = lefts[n - 1] + widths[n - 1];

        let mapped = if u <= 0.0 {
            u
        } else if u >= row {
            end + (u - row)
        } else {
            let k = (0..n).rev().find(|&i| self.rest_left(i) <= u).unwrap_or(0);
            let (from, to) = if k == n - 1 {
                (self.rest_left(k), row)
            } else {
                (self.rest_left(k), self.rest_left(k + 1))
            };
            let (start, stop) = if k == n - 1 {
                (lefts[k], end)
            } else {
                (lefts[k], lefts[k + 1])
            };
            start + (u - from) / (to - from) * (stop - start)
        };
        let shift = u - mapped;
        for left in &mut lefts {
            *left += shift;
        }
        Frame {
            lefts,
            sizes,
            widths,
        }
    }

    /// The radius of the bar's corners.
    pub fn radius(&self) -> f32 {
        self.pad as f32 * 1.6
    }

    /// The bar's left, top, right and bottom edges as along the bottom, when fully shown.
    pub fn bar_bounds(&self, frame: &Frame) -> (f32, f32, f32, f32) {
        let pad = self.pad as f32;
        let bottom = self.thickness() as f32;
        (
            frame.lefts[0] - pad,
            bottom - self.base() - 2.0 * pad,
            frame.right() + pad,
            bottom,
        )
    }

    /// The bar's left, top, right and bottom edges in the window, when fully shown.
    pub fn bar_window(&self, frame: &Frame) -> (f32, f32, f32, f32) {
        let (left, top, right, bottom) = self.bar_bounds(frame);
        self.to_window(left, top, right, bottom)
    }

    /// The icon at the window's pixel `(x, y)`, or above it: between an icon and the screen's
    /// edge is that icon too, so a pointer pushed against the edge can click it.
    pub fn hit(&self, frame: &Frame, x: i32, y: i32) -> Option<usize> {
        let (x, y) = self.to_row(x, y);
        let (x, y) = (x as f32, y as f32);
        let bottom = (self.thickness() - self.pad) as f32;
        let edge = self.depth() as f32;
        frame
            .lefts
            .iter()
            .zip(frame.sizes.iter().zip(&frame.widths))
            .position(|(&left, (&size, &width))| {
                x >= left && x < left + width && y >= bottom - size && y < edge
            })
    }
}

pub struct Icon {
    /// Rendered at the resting size, drawn pixel-for-pixel when an icon isn't magnified.
    pub small: Option<Pixmap>,
    /// Rendered at the fully magnified size, scaled down for the sizes in between.
    pub large: Option<Pixmap>,
}

/// What one frame of the dock shows, besides where the icons sit.
pub struct Scene<'a> {
    pub icons: &'a [Rc<Icon>],
    /// Which apps have windows open, marked with a dot.
    pub running: &'a [bool],
    /// How far each app's dot has stretched into the bar marking the app in front, 0 to 1.
    pub active: &'a [f32],
    /// How far each icon is lifted by a launch bounce, in pixels.
    pub lifts: &'a [f32],
    /// The badge on each app's icon.
    pub badges: &'a [Option<Rc<Badge>>],
    /// The progress bar on each app's icon.
    pub progress: &'a [Option<Progress>],
    /// How far busy progress bars are through their sweep, from 0 to 1.
    pub sweep: f32,
    /// How far the dock has slid down out of sight, in pixels.
    pub drop: f32,
    /// Keep the strip under the bar hit-testable, for revealing a hidden dock.
    pub edge_strip: bool,
    /// The icon being dragged, whose place is left empty.
    pub hidden: Option<usize>,
    /// The bar's glass is drawn under the Dock, so the bar itself is only kept clickable.
    pub glass: bool,
}

/// How big a badge is, and how far it reaches past its icon's top right corner, for an icon of
/// size 1.
const BADGE: f32 = 0.42;
const BADGE_OVERHANG: f32 = 0.06;

pub fn draw(canvas: &mut Pixmap, layout: &Layout, frame: &Frame, scene: &Scene) {
    let Scene {
        icons,
        running,
        active,
        lifts,
        badges,
        progress,
        sweep,
        drop,
        edge_strip,
        hidden,
        glass,
    } = *scene;
    canvas.fill(Color::TRANSPARENT);
    let height = layout.thickness() as f32 + drop;
    let pad = layout.pad as f32;
    let bar_left = frame.lefts[0] - pad;
    let bar_right = frame.right() + pad;
    let bar_top = height - layout.base() - 2.0 * pad;

    let mut paint = Paint::default();
    let area = |x0: f32, y0: f32, x1: f32, y1: f32| {
        let (left, top, right, bottom) = layout.to_window(x0, y0, x1, y1);
        Rect::from_ltrb(left, top, right, bottom)
    };

    if edge_strip {
        let bottom = layout.depth() as f32;
        let top = height.min(bottom - 1.0);
        if let Some(area) = area(bar_left, top, bar_right, bottom) {
            paint.set_color(Color::from_rgba8(0, 0, 0, 1));
            canvas.fill_rect(area, &paint, Transform::identity(), None);
        }
    }

    // While icons stand above the bar, cover that area with a barely-there fill so the
    // pointer doesn't fall through to the desktop between icons and end the hover.
    let reach_top = height - pad - frame.tallest();
    if reach_top < bar_top
        && let Some(area) = area(bar_left, reach_top, bar_right, bar_top + pad)
    {
        paint.set_color(Color::from_rgba8(0, 0, 0, 1));
        canvas.fill_rect(area, &paint, Transform::identity(), None);
    }

    let inset = 0.5;
    let (left, top, right, bottom) = layout.to_window(
        bar_left + inset,
        bar_top + inset,
        bar_right - inset,
        height - inset,
    );
    if let Some(shape) = rounded_rect(left, top, right - left, bottom - top, layout.radius()) {
        if glass {
            paint.set_color(Color::from_rgba8(0, 0, 0, 1));
            canvas.fill_shape(&shape, &paint);
        } else {
            paint.set_color(crate::theme::rgba([28, 28, 32, 170], [246, 246, 248, 180]));
            canvas.fill_shape(&shape, &paint);
            paint.set_color(crate::theme::rgba([255, 255, 255, 40], [0, 0, 0, 30]));
            let stroke = Stroke {
                width: 1.0,
                ..Stroke::default()
            };
            canvas.stroke_shape(&shape, &paint, &stroke);
        }
    }

    // A thin line between the dock's sections.
    paint.set_color(crate::theme::ink(crate::theme::pick(70, 50)));
    for x in layout.dividers(frame) {
        let x = x.round() + 0.5;
        if let Some(line) = area(x - 0.5, bar_top + pad * 0.6, x + 0.5, height - pad * 0.6) {
            canvas.fill_rect(line, &paint, Transform::identity(), None);
        }
    }

    // A dot under each running app; the app in front gets a wider, brighter bar.
    let dot_radius = (pad / 5.0).max(1.0);
    let dot_y = height - pad * 0.4;
    for (i, ((&is_running, &left), &size)) in running
        .iter()
        .zip(&frame.lefts)
        .zip(&frame.sizes)
        .enumerate()
    {
        let front = active.get(i).copied().unwrap_or(0.0);
        if (!is_running && front <= 0.0) || hidden == Some(i) {
            continue;
        }
        let width = 2.0 * dot_radius * (1.0 + 2.5 * front);
        let alpha = 160.0 + 95.0 * front;
        paint.set_color(crate::theme::ink(alpha.round() as u8));
        let centre = left + size / 2.0;
        let (left, top, right, bottom) = layout.to_window(
            centre - width / 2.0,
            dot_y - dot_radius,
            centre + width / 2.0,
            dot_y + dot_radius,
        );
        if let Some(mark) = rounded_rect(left, top, right - left, bottom - top, dot_radius) {
            canvas.fill_shape(&mark, &paint);
        }
    }

    let bottom = height - pad;
    // Where each icon is, for its badge: drawn after them all, so that no icon covers one.
    let mut placed = Vec::with_capacity(icons.len());
    for (i, ((icon, &left), &size)) in icons.iter().zip(&frame.lefts).zip(&frame.sizes).enumerate()
    {
        if hidden == Some(i) {
            continue;
        }
        // A bouncing icon rises at most to the top of the dock's window.
        let lift = lifts
            .get(i)
            .copied()
            .unwrap_or(0.0)
            .min(bottom - size)
            .max(0.0);
        let top = bottom - size - lift;
        // The icon stays upright; only where it goes turns with the Dock.
        let (left, top, ..) = layout.to_window(left, top, left + size, top + size);
        placed.push((i, left, top, size));
        if (size - layout.base()).abs() < 0.01 {
            let Some(small) = &icon.small else { continue };
            let x = left.round() as i32 + (layout.icon as i32 - small.width() as i32) / 2;
            let y = top.round() as i32 + (layout.icon as i32 - small.height() as i32) / 2;
            canvas.draw_pixmap(
                x,
                y,
                small.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        } else {
            let Some(large) = &icon.large else { continue };
            let scale = size / layout.big as f32;
            let x = left + (size - large.width() as f32 * scale) / 2.0;
            let y = top + (size - large.height() as f32 * scale) / 2.0;
            let paint = PixmapPaint {
                quality: FilterQuality::Bicubic,
                ..PixmapPaint::default()
            };
            canvas.draw_pixmap(
                0,
                0,
                large.as_ref(),
                &paint,
                Transform::from_row(scale, 0.0, 0.0, scale, x, y),
                None,
            );
        }
    }
    for (i, left, top, size) in placed {
        if let Some(Some(progress)) = progress.get(i) {
            draw_progress(canvas, progress, sweep, left, top, size);
        }
        if let Some(Some(badge)) = badges.get(i) {
            let side = size * BADGE;
            let x = left + size * (1.0 + BADGE_OVERHANG) - side;
            let y = (top - size * BADGE_OVERHANG).max(0.0);
            draw_scaled(canvas, &badge.picture, x, y, side, 1.0);
        }
    }
}

/// Draws a progress bar across the bottom of the icon of `size` at `(left, top)`.
fn draw_progress(
    canvas: &mut Pixmap,
    progress: &Progress,
    sweep: f32,
    left: f32,
    top: f32,
    size: f32,
) {
    let busy = progress.state == State::Busy;
    // Some apps set it back to nothing rather than take it away.
    if !busy && progress.done <= 0.0 {
        return;
    }
    let (w, h) = (size * 0.84, (size * 0.17).max(6.0));
    let (x, y) = (left + (size - w) / 2.0, top + size * 0.94 - h);
    if let Some(track) = rounded_rect(x, y, w, h, h / 2.0) {
        canvas.fill_shape(&track, &paint(Color::from_rgba8(72, 72, 76, 245)));
        // Stands out on dark icons too.
        edge(canvas, &track, 110);
    }
    let inset = (h * 0.18).max(1.0);
    let (x, y, w, h) = (x + inset, y + inset, w - 2.0 * inset, h - 2.0 * inset);
    let colour = match progress.state {
        State::Busy | State::Normal => Color::from_rgba8(255, 255, 255, 255),
        State::Failed => Color::from_rgba8(255, 69, 58, 255),
        State::Paused => Color::from_rgba8(255, 214, 10, 255),
    };
    let (from, to) = if busy {
        // A third of the bar, in from one end and out at the other.
        let start = sweep * 1.33 - 0.33;
        (start.max(0.0), (start + 0.33).min(1.0))
    } else {
        (0.0, progress.done)
    };
    // Never narrower than it's tall, so its ends stay round.
    let width = ((to - from) * w).max(h);
    let start = (x + from * w).min(x + w - width);
    fill_rounded(canvas, start, y, width, h, h / 2.0, colour);
}

/// Filling and stroking without the arguments every picture here passes the same way: the
/// winding rule, no transform and no mask.
pub trait Canvas {
    fn fill_shape(&mut self, path: &Path, paint: &Paint);
    fn stroke_shape(&mut self, path: &Path, paint: &Paint, stroke: &Stroke);
}

impl Canvas for Pixmap {
    fn fill_shape(&mut self, path: &Path, paint: &Paint) {
        self.fill_path(path, paint, FillRule::Winding, Transform::identity(), None);
    }

    fn stroke_shape(&mut self, path: &Path, paint: &Paint, stroke: &Stroke) {
        self.stroke_path(path, paint, stroke, Transform::identity(), None);
    }
}

/// A plain paint of one colour.
pub fn paint(colour: Color) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color(colour);
    paint
}

/// Fills a rounded rectangle with one colour.
pub fn fill_rounded(canvas: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, colour: Color) {
    if let Some(shape) = rounded_rect(x, y, w, h, r) {
        canvas.fill_shape(&shape, &paint(colour));
    }
}

/// Fills a circle with one colour.
pub fn circle(canvas: &mut Pixmap, cx: f32, cy: f32, r: f32, colour: Color) {
    if let Some(shape) = PathBuilder::from_circle(cx, cy, r) {
        canvas.fill_shape(&shape, &paint(colour));
    }
}

/// Draws `image` with its top left at `(x, y)`, rounded to whole pixels. Done here and not by
/// tiny-skia, whose picture drawing takes some 10 ms for a window's worth of pixels.
pub fn blit(canvas: &mut Pixmap, image: &Pixmap, x: f32, y: f32, opacity: f32) {
    let (x, y) = (x.round() as i32, y.round() as i32);
    let alpha = (opacity.clamp(0.0, 1.0) * 255.0).round() as u32;
    let (across, down) = (canvas.width() as i32, canvas.height() as i32);
    let (wide, high) = (image.width() as i32, image.height() as i32);
    let (left, right) = (x.max(0), x.saturating_add(wide).min(across));
    let (top, bottom) = (y.max(0), y.saturating_add(high).min(down));
    if alpha == 0 || left >= right || top >= bottom {
        return;
    }
    let count = (right - left) as usize * 4;
    let from = image.data();
    let to = canvas.data_mut();
    // A share of 255, rounded to the nearest.
    let part = |value: u8, of: u32| (u32::from(value) * of + 127) / 255;
    for row in top..bottom {
        let source = ((row - y) * wide + left - x) as usize * 4;
        let target = (row * across + left) as usize * 4;
        let (source, _) = from[source..source + count].as_chunks::<4>();
        let (target, _) = to[target..target + count].as_chunks_mut::<4>();
        for (new, old) in source.iter().zip(target) {
            // Premultiplied, so a clear pixel adds nothing and a solid one hides what's there.
            if new[3] == 0 {
                continue;
            }
            if new[3] == 255 && alpha == 255 {
                *old = *new;
                continue;
            }
            let under = 255 - part(new[3], alpha);
            for (old, &new) in old.iter_mut().zip(new) {
                *old = (part(new, alpha) + part(*old, under)) as u8;
            }
        }
    }
}

/// Draws text from `crate::text` (white, its alpha the letters) with its top left at `(x, y)`,
/// in the colour of text for the look: as it is in dark, a near-black in light.
pub fn blit_text(canvas: &mut Pixmap, text: &Pixmap, x: f32, y: f32, opacity: f32) {
    if crate::theme::dark() {
        // A faint shadow, so white words still read on clear glass over something white.
        if crate::glass::on() {
            let shade = tinted(text, (0, 0, 0));
            for dx in [-1.0, 0.0, 1.0] {
                blit(canvas, &shade, x + dx, y + 1.0, 0.18 * opacity);
            }
        }
        blit(canvas, text, x, y, opacity);
    } else {
        blit(
            canvas,
            &tinted(text, crate::theme::ink_rgb()),
            x,
            y,
            opacity,
        );
    }
}

/// Draws text as `blit_text` does, but in white while `selected`, on the accent of a chosen row.
pub fn blit_text_on(
    canvas: &mut Pixmap,
    text: &Pixmap,
    x: f32,
    y: f32,
    opacity: f32,
    selected: bool,
) {
    if selected {
        blit(canvas, text, x, y, opacity);
    } else {
        blit_text(canvas, text, x, y, opacity);
    }
}

/// White text from `crate::text` in colour `(r, g, b)` instead.
pub fn tinted(text: &Pixmap, (r, g, b): (u8, u8, u8)) -> Pixmap {
    let mut out = text.clone();
    for px in out.pixels_mut() {
        let a = px.alpha();
        // Premultiplied: each colour scaled by the letter's coverage.
        let scale = |c: u8| ((u16::from(c) * u16::from(a) + 127) / 255) as u8;
        if let Some(p) = tiny_skia::PremultipliedColorU8::from_rgba(scale(r), scale(g), scale(b), a)
        {
            *px = p;
        }
    }
    out
}

/// Draws `image` scaled smoothly to fit a square `side` pixels wide, top left at `(x, y)`.
pub fn draw_scaled(canvas: &mut Pixmap, image: &Pixmap, x: f32, y: f32, side: f32, opacity: f32) {
    let k = side / image.width().max(image.height()).max(1) as f32;
    canvas.draw_pixmap(
        0,
        0,
        image.as_ref(),
        &PixmapPaint {
            opacity,
            quality: FilterQuality::Bicubic,
            ..PixmapPaint::default()
        },
        Transform::from_scale(k, k).post_translate(x, y),
        None,
    );
}

/// Adds an arc around `(cx, cy)` from angle `from` to `to` (degrees, anticlockwise from 3
/// o'clock) to `path`, as `steps` straight pieces.
pub fn arc(path: &mut PathBuilder, cx: f32, cy: f32, radius: f32, from: f32, to: f32, steps: u32) {
    for i in 0..=steps {
        let angle = (from + (to - from) * i as f32 / steps as f32).to_radians();
        let (x, y) = (cx + radius * angle.cos(), cy - radius * angle.sin());
        if i == 0 {
            path.move_to(x, y);
        } else {
            path.line_to(x, y);
        }
    }
}

/// How a panel's soft shadow looks: `steps` rounded rectangles, each `spread` pixels bigger
/// all round than the one inside it, all moved `drop` pixels down, each this see-through.
pub struct Shadow {
    pub steps: u32,
    pub spread: f32,
    pub drop: f32,
    pub alpha: u8,
}

/// The soft shadow under a rounded rectangle at `(x, y)`, `w` by `h`, with corners `radius`.
pub fn shadow(canvas: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, radius: f32, look: Shadow) {
    let colour = paint(Color::from_rgba8(0, 0, 0, look.alpha));
    for i in 0..look.steps {
        let grow = (look.steps - i) as f32 * look.spread;
        if let Some(shape) = rounded_rect(
            x - grow,
            y - grow + look.drop,
            w + 2.0 * grow,
            h + 2.0 * grow,
            radius + grow,
        ) {
            canvas.fill_shape(&shape, &colour);
        }
    }
}

/// A panel's fine edge along `shape`: light at `alpha` in dark, a fainter dark line in light.
pub fn edge(canvas: &mut Pixmap, shape: &Path, alpha: u8) {
    let stroke = Stroke {
        width: 1.0,
        ..Stroke::default()
    };
    let colour = crate::theme::rgba([255, 255, 255, alpha], [0, 0, 0, alpha / 2]);
    canvas.stroke_shape(shape, &paint(colour), &stroke);
}

pub fn rounded_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    let r = r.min(w / 2.0).min(h / 2.0);
    let k = r * 0.552_284_8;
    let (right, bottom) = (x + w, y + h);
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(right - r, y);
    pb.cubic_to(right - r + k, y, right, y + r - k, right, y + r);
    pb.line_to(right, bottom - r);
    pb.cubic_to(
        right,
        bottom - r + k,
        right - r + k,
        bottom,
        right - r,
        bottom,
    );
    pb.line_to(x + r, bottom);
    pb.cubic_to(x + r - k, bottom, x, bottom - r + k, x, bottom - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

/// `picture` at `width` by `height`, each new pixel the average of the part of the old
/// picture it covers, so fine lines don't break up as they would from a few samples.
pub fn shrink(picture: &Pixmap, width: u32, height: u32) -> Option<Pixmap> {
    let mut small = Pixmap::new(width, height)?;
    let (from_w, from_h) = (picture.width(), picture.height());
    let (step_x, step_y) = (from_w as f32 / width as f32, from_h as f32 / height as f32);
    let source = picture.pixels();
    for (i, pixel) in small.pixels_mut().iter_mut().enumerate() {
        let (x, y) = (i as u32 % width, i as u32 / width);
        let (x0, y0) = (x as f32 * step_x, y as f32 * step_y);
        let (x1, y1) = (x0 + step_x, y0 + step_y);
        let mut sum = [0.0f32; 4];
        let mut area = 0.0;
        for sy in y0 as u32..(y1.ceil() as u32).min(from_h) {
            let tall = y1.min(sy as f32 + 1.0) - y0.max(sy as f32);
            for sx in x0 as u32..(x1.ceil() as u32).min(from_w) {
                let part = tall * (x1.min(sx as f32 + 1.0) - x0.max(sx as f32));
                let p = source[(sy * from_w + sx) as usize];
                for (sum, v) in sum
                    .iter_mut()
                    .zip([p.red(), p.green(), p.blue(), p.alpha()])
                {
                    *sum += v as f32 * part;
                }
                area += part;
            }
        }
        let [r, g, b, a] = sum.map(|v| (v / area).round() as u8);
        *pixel = PremultipliedColorU8::from_rgba(r.min(a), g.min(a), b.min(a), a)?;
    }
    Some(small)
}

/// `picture`, a square one, `side` pixels across at (`x`, `y`) with corners of `radius`.
pub fn rounded_picture(
    canvas: &mut Pixmap,
    picture: &Pixmap,
    x: f32,
    y: f32,
    side: f32,
    radius: f32,
) {
    let (x, y, side) = (x.round(), y.round(), side.round());
    let Some(small) = shrink(picture, side as u32, side as u32) else {
        return;
    };
    let paint = tiny_skia::Paint {
        shader: tiny_skia::Pattern::new(
            small.as_ref(),
            tiny_skia::SpreadMode::Pad,
            tiny_skia::FilterQuality::Nearest,
            1.0,
            Transform::from_translate(x, y),
        ),
        anti_alias: true,
        ..Default::default()
    };
    if let Some(shape) = rounded_rect(x, y, side, side, radius) {
        canvas.fill_path(
            &shape,
            &paint,
            tiny_skia::FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blit_draws_as_tiny_skia_does() {
        // See-through, solid and clear pixels, over an edge of the canvas on every side.
        let mut image = Pixmap::new(12, 12).unwrap();
        for (i, pixel) in image.pixels_mut().iter_mut().enumerate() {
            let alpha = [0, 90, 255][i % 3];
            let part = |k: usize| ((i * k) % (alpha as usize + 1)) as u8;
            *pixel = PremultipliedColorU8::from_rgba(part(7), part(11), part(13), alpha).unwrap();
        }
        for opacity in [1.0, 0.55, 0.0] {
            for (x, y) in [(-5, -3), (4, 2), (15, 13), (40, 40)] {
                let mut ours = Pixmap::new(20, 18).unwrap();
                ours.fill(Color::from_rgba8(40, 120, 200, 180));
                let mut theirs = ours.clone();
                blit(&mut ours, &image, x as f32, y as f32, opacity);
                let paint = PixmapPaint {
                    opacity,
                    ..PixmapPaint::default()
                };
                theirs.draw_pixmap(x, y, image.as_ref(), &paint, Transform::identity(), None);
                let far = ours.data().iter().zip(theirs.data());
                let off = far.filter(|(a, b)| a.abs_diff(**b) > 2).count();
                assert_eq!(off, 0, "at {x},{y}, opacity {opacity}");
            }
        }
    }

    #[test]
    #[ignore = "timing, not a check: run with --nocapture"]
    fn time_a_magnified_frame() {
        let count = 13;
        let layout = Layout::new(count, 1.0, 40.0, 1.75, &[9, 11]);
        let filled = |side: u32| {
            let mut p = Pixmap::new(side, side).unwrap();
            p.fill(tiny_skia::Color::from_rgba8(200, 80, 40, 255));
            p
        };
        let icon = Rc::new(Icon {
            small: Some(filled(40)),
            large: Some(filled(70)),
        });
        let icons = vec![icon; count];
        let flags = vec![true; count];
        let zeros = vec![0.0; count];
        let scene = Scene {
            icons: &icons,
            running: &flags,
            active: &zeros,
            lifts: &zeros,
            badges: &[],
            progress: &[],
            sweep: 0.0,
            drop: 0.0,
            edge_strip: false,
            hidden: None,
            glass: false,
        };
        let mut canvas = Pixmap::new(layout.length(), layout.depth()).unwrap();
        let frames = 300;
        let start = std::time::Instant::now();
        for i in 0..frames {
            let cursor = layout.length() as f32 * (i as f32 / frames as f32);
            let frame = layout.frame(cursor, 1.0);
            draw(&mut canvas, &layout, &frame, &scene);
        }
        let each = start.elapsed().as_secs_f64() * 1000.0 / frames as f64;
        println!(
            "canvas {}x{}: {each:.3} ms a frame, {:.1}% of a 60 Hz frame",
            canvas.width(),
            canvas.height(),
            each / 16.67 * 100.0
        );
    }

    const MAGNIFY: f32 = 1.75;

    fn layout(count: usize) -> Layout {
        Layout::new(count, 1.0, 48.0, MAGNIFY, &[])
    }

    /// Layouts of `count` icons without dividers, and with dividers in a few places.
    fn layouts(count: usize) -> Vec<Layout> {
        let mut all = vec![layout(count)];
        if count >= 2 {
            all.push(Layout::new(count, 1.0, 48.0, MAGNIFY, &[1]));
            all.push(Layout::new(count, 1.0, 48.0, MAGNIFY, &[count - 1]));
        }
        if count >= 4 {
            all.push(Layout::new(count, 1.0, 48.0, MAGNIFY, &[2, count - 1]));
        }
        all
    }

    #[test]
    fn a_small_spacer_stays_narrow_when_it_is_moved() {
        let mut moved = layout(4).with_widths(vec![1.0, SMALL_SPACER, 1.0, 1.0]);
        moved.move_slot(1, 3);
        let built = layout(4).with_widths(vec![1.0, 1.0, 1.0, SMALL_SPACER]);
        let (a, b) = (moved.rest(), built.rest());
        assert_eq!(a.widths, b.widths);
        assert_eq!(a.lefts, b.lefts);
        assert_eq!(moved.origin, built.origin);
        // A move that names no slot changes nothing.
        moved.move_slot(0, 9);
        assert_eq!(moved.rest().widths, b.widths);
    }

    #[test]
    fn a_small_spacer_takes_half_a_slot_and_never_steals_a_click() {
        let plain = layout(4);
        let narrow = layout(4).with_widths(vec![1.0, SMALL_SPACER, 1.0, 1.0]);
        let (a, b) = (plain.rest(), narrow.rest());
        assert!((b.widths[1] - 24.0).abs() < 0.01);
        let row = |f: &Frame| f.right() - f.lefts[0];
        assert!(
            (row(&a) - row(&b) - 24.0).abs() < 0.01,
            "the row is half an icon shorter"
        );
        let gap = narrow.gap as f32;
        assert!((b.lefts[2] - (b.lefts[1] + 24.0 + gap)).abs() < 0.01);
        // Just past the spacer is the next icon, not the spacer.
        let y = (narrow.thickness() - narrow.pad) as i32 - 5;
        assert_eq!(narrow.hit(&b, (b.lefts[2] + 2.0) as i32, y), Some(2));
        assert_eq!(narrow.hit(&b, (b.lefts[1] + 2.0) as i32, y), Some(1));
        // Magnified, icons still never overlap.
        for x in (0..narrow.length()).step_by(7) {
            let f = narrow.frame(x as f32, 1.0);
            for i in 1..4 {
                assert!(f.lefts[i] >= f.lefts[i - 1] + f.widths[i - 1] - 0.01);
            }
        }
    }

    #[test]
    fn rest_frame_is_centred_and_unscaled() {
        for l in layouts(4) {
            let f = l.rest();
            assert!(f.sizes.iter().all(|&s| s == 48.0));
            let left = f.lefts[0] - l.pad as f32;
            let right = f.right() + l.pad as f32;
            assert!((left - (l.length() as f32 - right)).abs() < 0.01);
        }
    }

    #[test]
    fn dividers_add_space_between_sections() {
        let plain = layout(4).rest();
        let l = Layout::new(4, 1.0, 48.0, MAGNIFY, &[2]);
        let f = l.rest();
        let between = |f: &Frame, i: usize| f.lefts[i] - (f.lefts[i - 1] + f.sizes[i - 1]);
        assert!((between(&f, 1) - between(&plain, 1)).abs() < 0.01);
        assert!((between(&f, 2) - between(&plain, 2) - l.divider as f32).abs() < 0.01);
        let dividers = l.dividers(&f);
        assert_eq!(dividers.len(), 1);
        assert!(dividers[0] > f.lefts[1] + f.sizes[1] && dividers[0] < f.lefts[2]);
    }

    #[test]
    fn breaks_outside_the_row_are_ignored() {
        let l = Layout::new(3, 1.0, 48.0, MAGNIFY, &[0, 3, 7, 1, 1]);
        assert_eq!(l.breaks, vec![1]);
    }

    #[test]
    fn magnified_bar_always_fits_the_window() {
        for count in 1..=12 {
            for l in layouts(count) {
                for x in -50..(l.length() as i32 + 50) {
                    let f = l.frame(x as f32, 1.0);
                    assert!(f.lefts[0] - l.pad as f32 >= 0.0, "count {count} x {x}");
                    assert!(
                        f.right() + l.pad as f32 <= l.length() as f32,
                        "count {count} x {x}"
                    );
                }
            }
        }
    }

    #[test]
    fn icon_under_cursor_stays_under_cursor() {
        for l in layouts(6) {
            let rest = l.rest();
            for i in 0..6 {
                let centre = rest.lefts[i] + 24.0;
                let f = l.frame(centre, 1.0);
                let y = l.thickness() as i32 - l.pad as i32 - 1;
                assert_eq!(l.hit(&f, centre as i32, y), Some(i));
                assert!((f.sizes[i] - 48.0 * MAGNIFY).abs() < 0.01);
            }
        }
    }

    #[test]
    fn a_side_dock_is_the_bottom_one_turned() {
        for side in [DockSide::Left, DockSide::Right] {
            let l = layout(4).on(side);
            assert_eq!(l.size(), (l.depth(), l.length()));
            let f = l.rest();
            for i in 0..4 {
                let bottom = (l.thickness() - l.pad) as f32;
                let (left, top, right, under) =
                    l.to_window(f.lefts[i], bottom - f.sizes[i], f.lefts[i] + 48.0, bottom);
                assert!((top - f.lefts[i]).abs() < 0.01 && (under - top - 48.0).abs() < 0.01);
                // Every pixel of the icon's square is that icon, as is all between it and the
                // screen's edge, and none on its other side.
                let (x0, x1) = (left.round() as i32, right.round() as i32);
                let y = top.ceil() as i32 + 1;
                let left_dock = side == DockSide::Left;
                assert_eq!(l.hit(&f, x0, y), Some(i));
                assert_eq!(l.hit(&f, x1 - 1, y), Some(i));
                assert_eq!(l.hit(&f, x0 - 1, y), left_dock.then_some(i));
                assert_eq!(l.hit(&f, x1, y), (!left_dock).then_some(i));
            }
            // The margin is on the screen's side.
            let (left, _, right, _) = l.bar_window(&f);
            let gap = if side == DockSide::Left {
                left
            } else {
                l.depth() as f32 - right
            };
            assert!((gap - l.margin as f32).abs() < 0.01);
        }
    }

    #[test]
    fn an_icon_reaches_to_the_screen_edge() {
        for side in [DockSide::Bottom, DockSide::Left, DockSide::Right] {
            let l = layout(4).on(side);
            let f = l.rest();
            let middle = (f.lefts[1] + f.widths[1] / 2.0) as i32;
            let against = l.depth() as i32 - 1;
            let (x, y) = match side {
                DockSide::Bottom => (middle, against),
                DockSide::Left => (0, middle),
                DockSide::Right => (against, middle),
            };
            assert_eq!(l.hit(&f, x, y), Some(1), "{side:?}");
        }
    }

    #[test]
    fn layout_moves_smoothly_with_the_cursor() {
        for l in layouts(5) {
            let mut previous = l.frame(0.0, 1.0);
            let mut x = 0.0;
            while x < l.length() as f32 {
                x += 0.25;
                let f = l.frame(x, 1.0);
                for i in 0..5 {
                    assert!(
                        (f.lefts[i] - previous.lefts[i]).abs() < 1.0,
                        "jump at x {x}"
                    );
                    assert!(
                        (f.sizes[i] - previous.sizes[i]).abs() < 1.0,
                        "jump at x {x}"
                    );
                }
                previous = f;
            }
        }
    }
}
