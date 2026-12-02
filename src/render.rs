use tiny_skia::{
    Color, FillRule, Paint, Path, PathBuilder, Pixmap, PixmapPaint, Stroke, Transform,
};

pub struct Layout {
    pub icon: u32,
    pub gap: u32,
    pub pad: u32,
    pub count: u32,
}

impl Layout {
    pub fn new(count: usize, scale: f32) -> Self {
        let px = |v: f32| (v * scale).round() as u32;
        Self {
            icon: px(48.0),
            gap: px(10.0),
            pad: px(10.0),
            count: count.max(1) as u32,
        }
    }

    pub fn width(&self) -> u32 {
        self.count * self.icon + (self.count - 1) * self.gap + 2 * self.pad
    }

    pub fn height(&self) -> u32 {
        self.icon + 2 * self.pad
    }

    pub fn icon_x(&self, index: u32) -> u32 {
        self.pad + index * (self.icon + self.gap)
    }

    pub fn hit(&self, x: i32, y: i32) -> Option<usize> {
        let (x, y) = (x.checked_sub(self.pad as i32)?, y - self.pad as i32);
        if y < 0 || y >= self.icon as i32 || x < 0 {
            return None;
        }
        let slot = self.icon + self.gap;
        let index = x as u32 / slot;
        (index < self.count && x as u32 % slot < self.icon).then_some(index as usize)
    }
}

pub fn draw(layout: &Layout, icons: &[Option<Pixmap>]) -> Option<Pixmap> {
    let (width, height) = (layout.width(), layout.height());
    let mut canvas = Pixmap::new(width, height)?;

    let radius = layout.pad as f32 * 1.6;
    let inset = 0.5;
    let shape = rounded_rect(
        inset,
        inset,
        width as f32 - 2.0 * inset,
        height as f32 - 2.0 * inset,
        radius,
    )?;

    let mut paint = Paint::default();
    paint.anti_alias = true;
    paint.set_color(Color::from_rgba8(28, 28, 32, 170));
    canvas.fill_path(&shape, &paint, FillRule::Winding, Transform::identity(), None);

    paint.set_color(Color::from_rgba8(255, 255, 255, 40));
    let stroke = Stroke {
        width: 1.0,
        ..Stroke::default()
    };
    canvas.stroke_path(&shape, &paint, &stroke, Transform::identity(), None);

    for (index, icon) in icons.iter().enumerate() {
        let Some(icon) = icon else { continue };
        let x = layout.icon_x(index as u32) as i32
            + (layout.icon as i32 - icon.width() as i32) / 2;
        let y = layout.pad as i32 + (layout.icon as i32 - icon.height() as i32) / 2;
        canvas.draw_pixmap(
            x,
            y,
            icon.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
    }
    Some(canvas)
}

fn rounded_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    let r = r.min(w / 2.0).min(h / 2.0);
    let k = r * 0.552_284_8;
    let (right, bottom) = (x + w, y + h);
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(right - r, y);
    pb.cubic_to(right - r + k, y, right, y + r - k, right, y + r);
    pb.line_to(right, bottom - r);
    pb.cubic_to(right, bottom - r + k, right - r + k, bottom, right - r, bottom);
    pb.line_to(x + r, bottom);
    pb.cubic_to(x + r - k, bottom, x, bottom - r + k, x, bottom - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}
