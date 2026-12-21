//! Choices in Settings that are shown as small pictures of the screen: where the Dock stands,
//! how a window goes into it, when hovering an app shows its windows, and when the Dock and
//! the menu bar keep out of the way. Each picture is a wallpaper with a menu bar, a Dock and
//! whatever the choice changes, drawn here and not kept; the wallpaper is the user's own while
//! Settings is open.

use tiny_skia::{
    Color, GradientStop, LinearGradient, Paint, PathBuilder, Pixmap, Point, SpreadMode, Stroke,
    Transform,
};

use crate::render::{Canvas, circle, fill_rounded, paint, rounded_rect};
use crate::settings::{DockOn, DockSide, Hiding, MinimizeEffect, PreviewWhen, Settings};

/// A picture's size and its cell's width, in logical pixels.
pub const PICTURE: (f32, f32) = (108.0, 66.0);
pub const CELL: f32 = 120.0;

/// What a row of pictures chooses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scene {
    /// Which edge of the screen the Dock stands on.
    DockSide,
    /// How a window goes into the Dock.
    Minimize,
    /// When pointing at an app shows its windows.
    Previews,
    /// When the Dock keeps out of the way.
    DockHiding,
    /// When the menu bar keeps out of the way.
    BarHiding,
    /// Which screens the Dock stands on.
    DockScreen,
}

impl Scene {
    pub const COUNT: usize = 3;

    pub fn label(self, i: usize) -> &'static str {
        match self {
            Scene::DockSide => DockSide::ALL[i].label(),
            Scene::Minimize => MinimizeEffect::ALL[i].label(),
            Scene::Previews => PreviewWhen::ALL[i].label(),
            Scene::DockHiding | Scene::BarHiding => Hiding::ALL[i].label(),
            Scene::DockScreen => ["Follows the Pointer", "Every Screen", "One Screen"][i],
        }
    }

    /// The picture that is chosen now. `dock_hides` is Windows' taskbar setting, which hides
    /// the Dock always.
    pub fn picked(self, settings: &Settings, dock_hides: bool) -> usize {
        match self {
            Scene::DockSide => DockSide::ALL.iter().position(|s| *s == settings.dock_side),
            Scene::Minimize => {
                let now = MinimizeEffect::of(&settings.features);
                MinimizeEffect::ALL.iter().position(|e| *e == now)
            }
            Scene::Previews => {
                let now = PreviewWhen::of(&settings.features);
                PreviewWhen::ALL.iter().position(|p| *p == now)
            }
            Scene::DockHiding => {
                let now = Hiding::of(dock_hides, settings.hide_over_maximized);
                Hiding::ALL.iter().position(|h| *h == now)
            }
            Scene::BarHiding => {
                let now = Hiding::of(settings.hide_menu_bar, settings.bar_over_maximized);
                Hiding::ALL.iter().position(|h| *h == now)
            }
            Scene::DockScreen => Some(match settings.dock_on {
                DockOn::Pointer => 0,
                DockOn::Every => 1,
                _ => 2,
            }),
        }
        .unwrap_or(0)
    }

    pub fn set(self, settings: &mut Settings, dock_hides: &mut bool, i: usize) {
        match self {
            Scene::DockSide => settings.dock_side = DockSide::ALL[i],
            Scene::Minimize => MinimizeEffect::ALL[i].set(&mut settings.features),
            Scene::Previews => PreviewWhen::ALL[i].set(&mut settings.features),
            Scene::DockHiding => {
                (*dock_hides, settings.hide_over_maximized) = Hiding::ALL[i].switches();
            }
            Scene::BarHiding => {
                (settings.hide_menu_bar, settings.bar_over_maximized) = Hiding::ALL[i].switches();
            }
            Scene::DockScreen => {
                settings.dock_on = match i {
                    0 => DockOn::Pointer,
                    1 => DockOn::Every,
                    // Staying on one screen keeps the one it stays on already.
                    _ if settings.dock_on.fixed().is_some() => settings.dock_on,
                    _ => DockOn::Main,
                };
            }
        }
    }
}

/// The colours the Dock's icons wear in every picture.
const ICONS: [(u8, u8, u8); 5] = [
    (66, 133, 244),
    (245, 180, 60),
    (160, 120, 220),
    (90, 190, 140),
    (235, 100, 130),
];

fn grey(v: u8, alpha: u8) -> Color {
    Color::from_rgba8(v, v, v, alpha)
}

/// Picture `i` of `scene`, `s` times the logical size, light or dark.
pub fn picture(s: f32, scene: Scene, i: usize, dark: bool) -> Option<Pixmap> {
    let (w, h) = PICTURE;
    let mut canvas = Pixmap::new((w * s).round() as u32, (h * s).round() as u32)?;
    wallpaper(&mut canvas, s, dark)?;
    if scene == Scene::DockScreen {
        screens(&mut canvas, s, i, dark);
        return Some(canvas);
    }
    if matches!(scene, Scene::DockHiding | Scene::BarHiding) {
        hiding(
            &mut canvas,
            s,
            scene == Scene::BarHiding,
            Hiding::ALL[i],
            dark,
        );
        return Some(canvas);
    }
    let fill = |canvas: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, c: Color| {
        fill_rounded(canvas, x * s, y * s, w * s, h * s, r * s, c);
    };
    // The menu bar, a short bar and two dots.
    let bar = if dark { grey(20, 170) } else { grey(255, 190) };
    fill(&mut canvas, 4.0, 3.0, 26.0, 3.0, 1.5, bar);
    fill(&mut canvas, w - 16.0, 3.0, 3.0, 3.0, 1.5, bar);
    fill(&mut canvas, w - 11.0, 3.0, 7.0, 3.0, 1.5, bar);
    let window = if dark { grey(66, 255) } else { grey(252, 255) };
    let line = if dark { grey(255, 60) } else { grey(0, 45) };
    let side = match scene {
        Scene::DockSide => DockSide::ALL[i],
        _ => DockSide::Bottom,
    };
    // A window, with its three lights and a couple of lines in it.
    let (wx, wy, ww, wh) = match side {
        DockSide::Left => (22.0, 12.0, 62.0, 34.0),
        DockSide::Bottom => (22.0, 10.0, 64.0, 28.0),
        DockSide::Right => (24.0, 12.0, 62.0, 34.0),
    };
    let draw_window = |canvas: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, alpha: f32| {
        let mut c = window;
        c.apply_opacity(alpha);
        fill(canvas, x, y, w, h, 3.0, c);
        if w > 40.0 {
            for (k, light) in [(255, 95, 87), (254, 188, 46), (40, 200, 64)]
                .into_iter()
                .enumerate()
            {
                let mut c = Color::from_rgba8(light.0, light.1, light.2, 255);
                c.apply_opacity(alpha);
                circle(
                    canvas,
                    (x + 5.0 + 4.0 * k as f32) * s,
                    (y + 4.5) * s,
                    1.4 * s,
                    c,
                );
            }
            let mut l = line;
            l.apply_opacity(alpha);
            fill(canvas, x + 5.0, y + 11.0, w * 0.6, 2.0, 1.0, l);
            fill(canvas, x + 5.0, y + 16.0, w * 0.4, 2.0, 1.0, l);
        }
    };
    // The Dock and the middle icon, which the choice is about.
    let dock = dock(&mut canvas, s, side, dark);
    match scene {
        Scene::DockSide => draw_window(&mut canvas, wx, wy, ww, wh, 1.0),
        Scene::Minimize => {
            let (tx, ty) = dock.middle;
            match MinimizeEffect::ALL[i] {
                MinimizeEffect::Genie => {
                    // The window pinches into the icon: wide at the top, narrow at the foot.
                    let (x0, x1, y0) = (wx, wx + ww, wy);
                    let mut p = PathBuilder::new();
                    p.move_to(x0 * s, y0 * s);
                    p.line_to(x1 * s, y0 * s);
                    p.cubic_to(
                        x1 * s,
                        (y0 + 24.0) * s,
                        (tx + 4.0) * s,
                        (ty - 22.0) * s,
                        (tx + 3.0) * s,
                        ty * s,
                    );
                    p.line_to((tx - 3.0) * s, ty * s);
                    p.cubic_to(
                        (tx - 4.0) * s,
                        (ty - 22.0) * s,
                        x0 * s,
                        (y0 + 24.0) * s,
                        x0 * s,
                        y0 * s,
                    );
                    p.close();
                    if let Some(shape) = p.finish() {
                        let mut c = window;
                        c.apply_opacity(0.92);
                        canvas.fill_shape(&shape, &paint(c));
                    }
                    for k in 0..3 {
                        circle(
                            &mut canvas,
                            (wx + 5.0 + 4.0 * k as f32) * s,
                            (wy + 4.5) * s,
                            1.4 * s,
                            Color::from_rgba8(
                                [255, 254, 40][k],
                                [95, 188, 200][k],
                                [87, 46, 64][k],
                                255,
                            ),
                        );
                    }
                }
                MinimizeEffect::Scale => {
                    // Where it was, faint, and the smaller one on its way to the icon.
                    if let Some(shape) = rounded_rect(wx * s, wy * s, ww * s, wh * s, 3.0 * s) {
                        let stroke = Stroke {
                            width: 1.0 * s,
                            dash: tiny_skia::StrokeDash::new(vec![2.5 * s, 2.0 * s], 0.0),
                            ..Stroke::default()
                        };
                        canvas.stroke_shape(
                            &shape,
                            &paint(if dark { grey(255, 90) } else { grey(255, 200) }),
                            &stroke,
                        );
                    }
                    draw_window(&mut canvas, tx - 17.0, ty - 25.0, 34.0, 17.0, 0.95);
                }
                MinimizeEffect::Off => {
                    // The window stays as it is: nothing moves.
                    draw_window(&mut canvas, wx, wy, ww, wh, 0.55);
                    let mut slash = PathBuilder::new();
                    slash.move_to((wx + ww * 0.3) * s, (wy + wh * 0.8) * s);
                    slash.line_to((wx + ww * 0.7) * s, (wy + wh * 0.2) * s);
                    if let Some(slash) = slash.finish() {
                        let stroke = Stroke {
                            width: 1.8 * s,
                            line_cap: tiny_skia::LineCap::Round,
                            ..Stroke::default()
                        };
                        canvas.stroke_shape(
                            &slash,
                            &paint(if dark { grey(255, 190) } else { grey(20, 150) }),
                            &stroke,
                        );
                    }
                }
            }
        }
        Scene::Previews => {
            let (tx, ty) = dock.middle;
            let thumb = |canvas: &mut Pixmap, x: f32| {
                fill(canvas, x, ty - 25.0, 26.0, 18.0, 3.0, window);
                fill(canvas, x + 4.0, ty - 20.0, 18.0, 2.0, 1.0, line);
                fill(canvas, x + 4.0, ty - 15.0, 12.0, 2.0, 1.0, line);
            };
            match PreviewWhen::ALL[i] {
                PreviewWhen::Every => thumb(&mut canvas, tx - 13.0),
                PreviewWhen::Several => {
                    thumb(&mut canvas, tx - 28.0);
                    thumb(&mut canvas, tx + 2.0);
                }
                PreviewWhen::Never => {
                    // Only the app's name.
                    fill(&mut canvas, tx - 13.0, ty - 16.0, 26.0, 8.0, 4.0, window);
                    fill(&mut canvas, tx - 8.0, ty - 13.0, 16.0, 2.0, 1.0, line);
                }
            }
            pointer(&mut canvas, s, tx + 1.0, ty + 3.0);
        }
        // Drawn above, whole.
        Scene::DockHiding | Scene::BarHiding | Scene::DockScreen => {}
    }
    Some(canvas)
}

/// A picture of when the Dock, or with `bar` the menu bar, keeps out of the way: always in
/// view, slid away until the pointer reaches its edge, or away only over a maximized window,
/// where a dashed outline marks the place it comes back to.
fn hiding(canvas: &mut Pixmap, s: f32, bar: bool, when: Hiding, dark: bool) {
    let (w, h) = PICTURE;
    let fill = |canvas: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, c: Color| {
        fill_rounded(canvas, x * s, y * s, w * s, h * s, r * s, c);
    };
    let strip = if dark { grey(20, 170) } else { grey(255, 190) };
    // The full bar is drawn darker, to stay seen where it lies over a window.
    let full = if dark { grey(8, 200) } else { grey(30, 150) };
    let window = if dark { grey(66, 255) } else { grey(252, 255) };
    let line = if dark { grey(255, 60) } else { grey(0, 45) };
    let outline = if dark { grey(255, 170) } else { grey(0, 120) };
    let dashed = |canvas: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32| {
        if let Some(shape) = rounded_rect(x * s, y * s, w * s, h * s, r * s) {
            let stroke = Stroke {
                width: 1.0 * s,
                dash: tiny_skia::StrokeDash::new(vec![2.5 * s, 2.0 * s], 0.0),
                ..Stroke::default()
            };
            canvas.stroke_shape(&shape, &paint(outline), &stroke);
        }
    };
    // A window with its three lights and a couple of lines in it.
    let draw_window = |canvas: &mut Pixmap, x: f32, y: f32, w: f32, h: f32| {
        fill(canvas, x, y, w, h, 3.0, window);
        for (k, light) in [(255, 95, 87), (254, 188, 46), (40, 200, 64)]
            .into_iter()
            .enumerate()
        {
            let c = Color::from_rgba8(light.0, light.1, light.2, 255);
            circle(
                canvas,
                (x + 5.0 + 4.0 * k as f32) * s,
                (y + 4.5) * s,
                1.4 * s,
                c,
            );
        }
        fill(canvas, x + 5.0, y + 11.0, w * 0.6, 2.0, 1.0, line);
        fill(canvas, x + 5.0, y + 16.0, w * 0.4, 2.0, 1.0, line);
    };
    let (bar_y, bar_h) = (2.5, 6.0);
    let tip_x = w / 2.0 + 8.0;
    if bar {
        // The window below the bar, or, where the bar keeps out of the way, filling the screen.
        match when {
            Hiding::Never => draw_window(canvas, 14.0, 12.0, 80.0, 38.0),
            Hiding::Automatic => draw_window(canvas, 6.0, 4.0, w - 12.0, 46.0),
            Hiding::OverMaximized => draw_window(canvas, 2.0, 3.0, w - 4.0, 52.0),
        }
        dock(canvas, s, DockSide::Bottom, dark);
        match when {
            Hiding::Never => fill(canvas, 3.0, bar_y, w - 6.0, bar_h, 3.0, full),
            Hiding::Automatic => {
                // It has slid down over the window to meet the pointer.
                fill(canvas, 3.0, bar_y, w - 6.0, bar_h, 3.0, full);
                pointer(canvas, s, tip_x, bar_y + 2.0);
            }
            Hiding::OverMaximized => dashed(canvas, 3.0, 1.2, w - 6.0, 4.6, 2.3),
        }
    } else {
        // The small menu bar of the other pictures, then the window.
        fill(canvas, 4.0, 3.0, 26.0, 3.0, 1.5, strip);
        fill(canvas, w - 16.0, 3.0, 3.0, 3.0, 1.5, strip);
        fill(canvas, w - 11.0, 3.0, 7.0, 3.0, 1.5, strip);
        match when {
            Hiding::Never => {
                draw_window(canvas, 22.0, 10.0, 64.0, 28.0);
                dock(canvas, s, DockSide::Bottom, dark);
            }
            Hiding::Automatic => {
                draw_window(canvas, 8.0, 9.0, w - 16.0, 46.0);
                // Only a sliver of it shows at the foot of the screen, and the pointer is there.
                dock_down(canvas, s, DockSide::Bottom, dark, 7.5);
                pointer(canvas, s, tip_x, h - 17.0);
            }
            Hiding::OverMaximized => {
                draw_window(canvas, 2.0, 9.0, w - 4.0, h - 11.0);
                dashed(canvas, (w - 50.0) / 2.0, h - 12.0, 50.0, 9.0, 4.5);
            }
        }
    }
}

/// A picture of which screens the Dock stands on, as two screens side by side: on the one the
/// pointer is at, on both, or on one of them only.
fn screens(canvas: &mut Pixmap, s: f32, which: usize, dark: bool) {
    let (w, _) = PICTURE;
    let panel = grey(10, if dark { 140 } else { 90 });
    let edge = grey(255, if dark { 70 } else { 120 });
    let pill = grey(255, if dark { 130 } else { 215 });
    let faint = grey(255, if dark { 110 } else { 170 });
    let (sw, sh, gap, top) = (46.0, 32.0, 6.0, 13.0);
    let left = (w - 2.0 * sw - gap) / 2.0;
    let dashed = |canvas: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, c: Color| {
        if let Some(shape) = rounded_rect(x * s, y * s, w * s, h * s, r * s) {
            let stroke = Stroke {
                width: 0.9 * s,
                dash: tiny_skia::StrokeDash::new(vec![2.0 * s, 1.6 * s], 0.0),
                ..Stroke::default()
            };
            canvas.stroke_shape(&shape, &paint(c), &stroke);
        }
    };
    // Where each Dock goes: the foot of its screen.
    let (dw, dh) = (28.0, 6.0);
    for n in 0..2 {
        let x = left + n as f32 * (sw + gap);
        fill_rounded(canvas, x * s, top * s, sw * s, sh * s, 3.0 * s, panel);
        if let Some(shape) = rounded_rect(x * s, top * s, sw * s, sh * s, 3.0 * s) {
            let stroke = Stroke {
                width: 0.9 * s,
                ..Stroke::default()
            };
            canvas.stroke_shape(&shape, &paint(edge), &stroke);
        }
        // Its stand.
        fill_rounded(
            canvas,
            (x + sw / 2.0 - 1.5) * s,
            (top + sh) * s,
            3.0 * s,
            3.0 * s,
            0.5 * s,
            edge,
        );
        fill_rounded(
            canvas,
            (x + sw / 2.0 - 7.0) * s,
            (top + sh + 3.0) * s,
            14.0 * s,
            1.8 * s,
            0.9 * s,
            edge,
        );
        let (dx, dy) = (x + (sw - dw) / 2.0, top + sh - dh - 2.5);
        let has = match which {
            0 => n == 1,
            1 => true,
            _ => n == 0,
        };
        if has {
            fill_rounded(canvas, dx * s, dy * s, dw * s, dh * s, 3.0 * s, pill);
            for (k, c) in ICONS.iter().enumerate() {
                fill_rounded(
                    canvas,
                    (dx + 2.2 + 5.1 * k as f32) * s,
                    (dy + 1.2) * s,
                    3.6 * s,
                    3.6 * s,
                    1.0 * s,
                    Color::from_rgba8(c.0, c.1, c.2, 255),
                );
            }
        } else if which == 0 {
            // It could be here, if the pointer went to this screen's edge.
            dashed(canvas, dx, dy, dw, dh, 3.0, faint);
        }
    }
    if which == 0 {
        pointer(
            canvas,
            s,
            left + sw + gap + sw / 2.0 + 4.0,
            top + sh - dh - 2.5 - 10.0,
        );
    }
}

/// The user's own wallpaper, cropped to fill a picture of `width` by `height` pixels. It is
/// read while Settings is open, again when the wallpaper changes, and let go when it closes.
struct Sky {
    width: u32,
    height: u32,
    /// Which wallpaper it is, as of `checked`.
    stamp: Stamp,
    checked: std::time::Instant,
    picture: Option<Pixmap>,
}

/// What says the wallpaper is the same one: its file and when that changed, and when
/// Windows' own copy of it did.
type Stamp = (
    Option<std::path::PathBuf>,
    Option<std::time::SystemTime>,
    Option<std::time::SystemTime>,
);

/// How often the wallpaper is looked at again while pictures are drawn.
const LOOK_AGAIN: std::time::Duration = std::time::Duration::from_secs(1);

thread_local! {
    static SKY: std::cell::RefCell<Option<Sky>> = const { std::cell::RefCell::new(None) };
    /// Tests keep to the drawn sky, so the pictures made for the docs hold nobody's wallpaper.
    #[cfg(test)]
    static REAL_SKY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether the pictures made by a test hold this PC's wallpaper, which they don't by default.
#[cfg(test)]
pub fn show_real_wallpaper(on: bool) {
    REAL_SKY.set(on);
    forget();
}

/// Lets the wallpaper go; the next picture reads it again.
pub fn forget() {
    SKY.with_borrow_mut(|sky| *sky = None);
}

/// The file Windows shows as the wallpaper, if it names one.
fn wallpaper_file() -> Option<std::path::PathBuf> {
    use windows::Win32::UI::WindowsAndMessaging::{
        SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    };
    let mut path = [0u16; 260];
    unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            path.len() as u32,
            Some(path.as_mut_ptr().cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .ok()?;
    let end = path.iter().position(|c| *c == 0)?;
    (end > 0).then(|| String::from_utf16_lossy(&path[..end]).into())
}

/// Windows' own copy of the wallpaper, which has no extension and is there for a slideshow,
/// Windows Spotlight and a wallpaper whose file has moved.
fn transcoded_wallpaper() -> Option<std::path::PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    Some(std::path::PathBuf::from(appdata).join(r"Microsoft\Windows\Themes\TranscodedWallpaper"))
}

fn stamp() -> Stamp {
    let changed = |path: &std::path::Path| std::fs::metadata(path).and_then(|m| m.modified()).ok();
    let file = wallpaper_file();
    let first = file.as_deref().and_then(changed);
    let second = transcoded_wallpaper().as_deref().and_then(changed);
    (file, first, second)
}

/// The wallpaper scaled to cover `width` by `height`, its middle kept. Not for the Dock
/// itself to call: what it loads would stay (see `sky_helper`).
pub fn read_sky(width: u32, height: u32) -> Option<Pixmap> {
    // By what is in the file, not its name: Windows' own copy has none.
    let whole = [wallpaper_file(), transcoded_wallpaper()]
        .into_iter()
        .flatten()
        .find_map(|file| {
            let frames = crate::quicklook_load::picture(file.to_str()?)?;
            Some(frames.first()?.at_least(width as f32 * 2.0).clone())
        })?;
    let (w, h) = (whole.width() as f32, whole.height() as f32);
    let scale = (width as f32 / w).max(height as f32 / h);
    let mut sky = Pixmap::new(width, height)?;
    sky.draw_pixmap(
        0,
        0,
        whole.as_ref(),
        &tiny_skia::PixmapPaint {
            quality: tiny_skia::FilterQuality::Bicubic,
            ..tiny_skia::PixmapPaint::default()
        },
        Transform::from_scale(scale, scale).post_translate(
            (width as f32 - w * scale) / 2.0,
            (height as f32 - h * scale) / 2.0,
        ),
        None,
    );
    Some(sky)
}

/// The wallpaper at this size, read by a helper so that what Windows loads for it goes too.
fn load_sky(width: u32, height: u32) -> Option<Pixmap> {
    #[cfg(test)]
    {
        read_sky(width, height)
    }
    #[cfg(not(test))]
    {
        crate::sky_helper::ask(width, height)
    }
}

/// The user's wallpaper in a rounded picture, or None where there's none to show.
fn real_wallpaper(canvas: &mut Pixmap, s: f32) -> Option<()> {
    #[cfg(test)]
    if !REAL_SKY.get() {
        return None;
    }
    let (w, h) = (canvas.width(), canvas.height());
    SKY.with_borrow_mut(|sky| {
        // A wallpaper changed while Settings is open is read again, within a second.
        let stale = sky.as_mut().is_some_and(|k| {
            let due = k.checked.elapsed() >= LOOK_AGAIN;
            if due {
                k.checked = std::time::Instant::now();
            }
            due && stamp() != k.stamp
        });
        if stale || sky.as_ref().is_none_or(|k| (k.width, k.height) != (w, h)) {
            *sky = Some(Sky {
                width: w,
                height: h,
                stamp: stamp(),
                checked: std::time::Instant::now(),
                picture: load_sky(w, h),
            });
        }
        let picture = sky.as_ref()?.picture.as_ref()?;
        let paint = Paint {
            shader: tiny_skia::Pattern::new(
                picture.as_ref(),
                SpreadMode::Pad,
                tiny_skia::FilterQuality::Nearest,
                1.0,
                Transform::identity(),
            ),
            ..Paint::default()
        };
        canvas.fill_shape(
            &rounded_rect(0.0, 0.0, w as f32, h as f32, 6.0 * s)?,
            &paint,
        );
        Some(())
    })
}

/// The sky: the user's wallpaper, or else a gradient from one corner to the other.
fn wallpaper(canvas: &mut Pixmap, s: f32, dark: bool) -> Option<()> {
    if real_wallpaper(canvas, s).is_some() {
        return Some(());
    }
    let (w, h) = (canvas.width() as f32, canvas.height() as f32);
    let (top, bottom) = if dark {
        ((70, 58, 170), (20, 26, 72))
    } else {
        ((110, 170, 255), (190, 150, 230))
    };
    let shader = LinearGradient::new(
        Point::from_xy(0.0, 0.0),
        Point::from_xy(w, h),
        vec![
            GradientStop::new(0.0, Color::from_rgba8(top.0, top.1, top.2, 255)),
            GradientStop::new(1.0, Color::from_rgba8(bottom.0, bottom.1, bottom.2, 255)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    )?;
    canvas.fill_shape(
        &rounded_rect(0.0, 0.0, w, h, 6.0 * s)?,
        &Paint {
            shader,
            ..Paint::default()
        },
    );
    Some(())
}

/// Where the Dock's middle icon is, in logical pixels.
struct Dock {
    middle: (f32, f32),
}

/// A Dock of five icons on `side`; its middle icon's top (or, at the side, its edge) is `middle`.
fn dock(canvas: &mut Pixmap, s: f32, side: DockSide, dark: bool) -> Dock {
    dock_down(canvas, s, side, dark, 0.0)
}

/// The same Dock, `down` pixels further out of the bottom of the picture.
fn dock_down(canvas: &mut Pixmap, s: f32, side: DockSide, dark: bool, down: f32) -> Dock {
    let (w, h) = PICTURE;
    let pill = if dark { grey(20, 190) } else { grey(255, 205) };
    let (long, short) = (50.0, 9.0);
    let step = 9.4;
    match side {
        DockSide::Bottom => {
            let (x, y) = ((w - long) / 2.0, h - short - 3.0 + down);
            fill_rounded(canvas, x * s, y * s, long * s, short * s, 4.5 * s, pill);
            for (k, c) in ICONS.iter().enumerate() {
                let (ix, iy) = (x + 3.0 + step * k as f32, y + 1.5);
                fill_rounded(
                    canvas,
                    ix * s,
                    iy * s,
                    6.0 * s,
                    6.0 * s,
                    1.7 * s,
                    Color::from_rgba8(c.0, c.1, c.2, 255),
                );
            }
            Dock {
                middle: (x + 3.0 + step * 2.0 + 3.0, y + 1.5),
            }
        }
        DockSide::Left | DockSide::Right => {
            let x = if side == DockSide::Left {
                3.0
            } else {
                w - short - 3.0
            };
            let y = (h - long) / 2.0 + 3.0;
            fill_rounded(canvas, x * s, y * s, short * s, long * s, 4.5 * s, pill);
            for (k, c) in ICONS.iter().enumerate() {
                let (ix, iy) = (x + 1.5, y + 3.0 + step * k as f32);
                fill_rounded(
                    canvas,
                    ix * s,
                    iy * s,
                    6.0 * s,
                    6.0 * s,
                    1.7 * s,
                    Color::from_rgba8(c.0, c.1, c.2, 255),
                );
            }
            Dock {
                middle: (x + 4.5, y + 3.0 + step * 2.0 + 3.0),
            }
        }
    }
}

/// A small pointer arrow with its tip at `(x, y)`.
fn pointer(canvas: &mut Pixmap, s: f32, x: f32, y: f32) {
    let mut p = PathBuilder::new();
    for (k, (dx, dy)) in [
        (0.0, 0.0),
        (0.0, 9.0),
        (2.3, 7.0),
        (3.8, 10.4),
        (5.3, 9.8),
        (3.8, 6.5),
        (6.6, 6.4),
    ]
    .into_iter()
    .enumerate()
    {
        let (px, py) = ((x + dx * 0.9) * s, (y + dy * 0.9) * s);
        if k == 0 {
            p.move_to(px, py);
        } else {
            p.line_to(px, py);
        }
    }
    p.close();
    if let Some(shape) = p.finish() {
        canvas.fill_shape(&shape, &paint(Color::from_rgba8(255, 255, 255, 255)));
        let stroke = Stroke {
            width: 0.9 * s,
            ..Stroke::default()
        };
        canvas.stroke_shape(&shape, &paint(Color::from_rgba8(20, 20, 30, 255)), &stroke);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Scene; 6] = [
        Scene::DockSide,
        Scene::Minimize,
        Scene::Previews,
        Scene::DockHiding,
        Scene::BarHiding,
        Scene::DockScreen,
    ];

    #[test]
    fn every_picture_draws_in_light_and_dark() {
        for scene in ALL {
            for i in 0..Scene::COUNT {
                for dark in [false, true] {
                    let picture = picture(1.5, scene, i, dark).unwrap();
                    assert_eq!(picture.width(), (PICTURE.0 * 1.5).round() as u32);
                    // Something is drawn, not an empty square.
                    assert!(picture.pixels().iter().any(|p| p.alpha() > 0));
                }
            }
        }
    }

    #[test]
    fn a_choice_reads_back_as_it_was_set() {
        let mut settings = Settings::default();
        for scene in ALL {
            for i in 0..Scene::COUNT {
                let mut dock_hides = false;
                scene.set(&mut settings, &mut dock_hides, i);
                assert_eq!(scene.picked(&settings, dock_hides), i, "{scene:?} {i}");
            }
        }
    }

    #[test]
    fn one_screen_keeps_the_screen_it_was_on() {
        let mut settings = Settings::default();
        let mut dock_hides = false;
        Scene::DockScreen.set(&mut settings, &mut dock_hides, 2);
        assert_eq!(settings.dock_on, DockOn::Main);
        settings.dock_on = DockOn::Second;
        Scene::DockScreen.set(&mut settings, &mut dock_hides, 2);
        assert_eq!(settings.dock_on, DockOn::Second);
        assert_eq!(Scene::DockScreen.picked(&settings, dock_hides), 2);
    }

    #[test]
    fn the_pictures_differ_from_one_another() {
        for scene in ALL {
            let all: Vec<_> = (0..Scene::COUNT)
                .map(|i| picture(1.0, scene, i, false).unwrap().data().to_vec())
                .collect();
            assert!(
                all[0] != all[1] && all[1] != all[2] && all[0] != all[2],
                "{scene:?}"
            );
        }
    }
}
