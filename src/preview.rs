//! The panel of live window previews that appears above a hovered dock icon. Thumbnails are
//! drawn by the desktop compositor straight from each window, like the taskbar's previews, so
//! they stay live without the dock doing any work; the panel itself is redrawn only when what
//! it shows or what's hovered changes.

use crate::settings::DockSide;
use tiny_skia::{
    FilterQuality, LineCap, Paint, PathBuilder, Pixmap, PixmapPaint, Rect, Stroke, Transform,
};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_RECTDESTINATION, DWM_TNP_SOURCECLIENTAREAONLY,
    DWM_TNP_VISIBLE, DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail,
    DwmUpdateThumbnailProperties,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowTextW, IsIconic, SW_HIDE, SW_SHOWNOACTIVATE, ShowWindow,
};

use crate::render::Canvas;
use crate::render::rounded_rect;
use crate::surface::Surface;
use crate::text;

pub struct Preview {
    pub hwnd: HWND,
    scale: f32,
    /// The dock icon the panel belongs to, while it's showing.
    pub app: Option<usize>,
    cards: Vec<Card>,
    hovered: Option<usize>,
    position: POINT,
    size: (u32, u32),
    surface: Option<Surface>,
    glass: std::cell::RefCell<crate::glass::Glass>,
    /// The strip of screen above the Dock as the panel opened, which its edge bends.
    behind: Option<crate::lens::Picture>,
}

/// One window in the panel.
struct Card {
    window: HWND,
    title: Option<Pixmap>,
    /// Area holding the thumbnail, in panel coordinates.
    image: Rect,
    /// Where the thumbnail is drawn within `image`, keeping the window's shape.
    fitted: Rect,
    close: (f32, f32),
    thumbnail: Option<isize>,
}

pub enum Hit {
    Window(HWND),
    Close(HWND),
}

struct Metrics {
    pad: f32,
    gap: f32,
    title: f32,
    title_gap: f32,
    width: f32,
    height: f32,
    radius: f32,
    close: f32,
}

impl Metrics {
    fn new(scale: f32) -> Self {
        Self {
            pad: 12.0 * scale,
            gap: 12.0 * scale,
            title: 20.0 * scale,
            title_gap: 6.0 * scale,
            width: 200.0 * scale,
            height: 124.0 * scale,
            radius: 14.0 * scale,
            close: 9.0 * scale,
        }
    }
}

impl Preview {
    pub fn new(hwnd: HWND, scale: f32) -> Self {
        Self {
            hwnd,
            scale,
            app: None,
            cards: Vec::new(),
            hovered: None,
            position: POINT::default(),
            size: (0, 0),
            surface: None,
            behind: None,
            glass: std::cell::RefCell::new(crate::glass::Glass::new(crate::glass::PANEL)),
        }
    }

    pub fn set_scale(&mut self, scale: f32) {
        self.scale = scale;
    }

    pub fn visible(&self) -> bool {
        self.app.is_some()
    }

    /// Shows previews of `windows` for dock icon `app`, above `anchor` or beside it going by
    /// the Dock's `side`, kept within `screen`. `icon` stands in for minimized windows, which
    /// have no live picture.
    pub fn show(
        &mut self,
        app: usize,
        windows: &[HWND],
        icon: Option<&Pixmap>,
        anchor: POINT,
        side: DockSide,
        screen: &RECT,
    ) {
        self.release_thumbnails();
        if windows.is_empty() {
            self.hide();
            return;
        }
        let mut m = Metrics::new(self.scale);
        let count = windows.len() as f32;
        // Shrink the cards if a row of them wouldn't fit across the screen.
        let across = match side {
            DockSide::Bottom => screen.right - screen.left,
            DockSide::Left => screen.right - anchor.x,
            DockSide::Right => anchor.x - screen.left,
        };
        let room = across as f32 - 2.0 * m.gap;
        let wanted = count * m.width + (count - 1.0) * m.gap + 2.0 * m.pad;
        if wanted > room {
            let shrink =
                ((room - 2.0 * m.pad - (count - 1.0) * m.gap) / (count * m.width)).max(0.3);
            m.width *= shrink;
            m.height *= shrink;
        }
        let width = (count * m.width + (count - 1.0) * m.gap + 2.0 * m.pad).ceil() as u32;
        let height = (2.0 * m.pad + m.title + m.title_gap + m.height).ceil() as u32;

        let centred = |middle: i32, size: u32, from: i32, to: i32| {
            // Not `clamp`, which panics for a panel wider than the screen.
            (middle - size as i32 / 2)
                .min(to - m.gap as i32 - size as i32)
                .max(from + m.gap as i32)
        };
        let (left, top) = match side {
            DockSide::Bottom => (
                centred(anchor.x, width, screen.left, screen.right),
                anchor.y - height as i32,
            ),
            DockSide::Left => (
                anchor.x,
                centred(anchor.y, height, screen.top, screen.bottom),
            ),
            DockSide::Right => (
                anchor.x - width as i32,
                centred(anchor.y, height, screen.top, screen.bottom),
            ),
        };
        let bottom = top + height as i32;
        self.position = POINT { x: left, y: top };
        self.size = (width, height);
        // As the panel opens, before anything of it shows. It then slides from icon to icon,
        // so the picture takes the screen's whole width, and the height of full-size cards.
        if self.app.is_none() && crate::lens::on() {
            let flat = crate::lens::over_app(windows::Win32::Foundation::RECT {
                left,
                top: self.position.y,
                right: left + width as i32,
                bottom,
            });
            self.glass.borrow_mut().set_flat(flat);
            let full = Metrics::new(self.scale);
            let tallest = (2.0 * full.pad + full.title + full.title_gap + full.height).ceil();
            // Down a side the panel slides up and down, not across.
            let area = crate::lens::widened(if side.vertical() {
                let widest = width.max((5.0 * full.width) as u32) as i32;
                let (left, right) = match side {
                    DockSide::Right => (anchor.x - widest, anchor.x),
                    _ => (anchor.x, anchor.x + widest),
                };
                windows::Win32::Foundation::RECT {
                    left: left.max(screen.left),
                    top: screen.top,
                    right: right.min(screen.right),
                    bottom: screen.bottom,
                }
            } else {
                windows::Win32::Foundation::RECT {
                    left: screen.left,
                    top: bottom - tallest as i32,
                    right: screen.right,
                    bottom,
                }
            });
            self.behind = if flat {
                None
            } else {
                crate::lens::behind_over_dock(area)
            };
        }
        self.app = Some(app);
        self.hovered = None;

        let style = text::Style {
            size: 12.5 * self.scale,
            bold: false,
        };
        self.cards = windows
            .iter()
            .enumerate()
            .map(|(i, &window)| {
                let x = m.pad + i as f32 * (m.width + m.gap);
                let image_top = m.pad + m.title + m.title_gap;
                let image = Rect::from_xywh(x, image_top, m.width, m.height).expect("card size");
                let title_width = (m.width - 2.5 * m.close).max(1.0) as u32;
                Card {
                    window,
                    title: text::render(&window_title(window), &style, title_width).map(|(p, _)| p),
                    fitted: image,
                    image,
                    close: (x + m.width - m.close, m.pad + m.title / 2.0),
                    thumbnail: None,
                }
            })
            .collect();

        if self
            .surface
            .as_ref()
            .is_none_or(|s| s.size() != (width, height))
        {
            self.surface = Surface::new(width, height);
        }
        self.attach_thumbnails();
        self.draw(icon);
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
    }

    pub fn hide(&mut self) {
        self.release_thumbnails();
        self.cards.clear();
        self.app = None;
        self.hovered = None;
        self.behind = None;
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        self.glass.borrow_mut().hide();
    }

    /// Highlights the card under the pointer; true if that changed.
    pub fn hover(&mut self, x: i32, y: i32, icon: Option<&Pixmap>) -> bool {
        let hovered = self.card_at(x as f32, y as f32);
        if hovered == self.hovered {
            return false;
        }
        self.hovered = hovered;
        self.draw(icon);
        true
    }

    /// The window whose card is under the pointer.
    pub fn hovered_window(&self) -> Option<HWND> {
        self.cards.get(self.hovered?).map(|card| card.window)
    }

    pub fn unhover(&mut self, icon: Option<&Pixmap>) {
        if self.hovered.take().is_some() && self.visible() {
            self.draw(icon);
        }
    }

    pub fn hit(&self, x: i32, y: i32) -> Option<Hit> {
        let (x, y) = (x as f32, y as f32);
        let index = self.card_at(x, y)?;
        let card = &self.cards[index];
        let radius = Metrics::new(self.scale).close;
        let (cx, cy) = card.close;
        if (x - cx).powi(2) + (y - cy).powi(2) <= (radius * 1.4).powi(2) {
            Some(Hit::Close(card.window))
        } else {
            Some(Hit::Window(card.window))
        }
    }

    fn card_at(&self, x: f32, y: f32) -> Option<usize> {
        let m = Metrics::new(self.scale);
        self.cards.iter().position(|card| {
            x >= card.image.left() - m.gap / 2.0
                && x < card.image.right() + m.gap / 2.0
                && y >= m.pad / 2.0
                && y < card.image.bottom() + m.pad / 2.0
        })
    }

    fn attach_thumbnails(&mut self) {
        for card in &mut self.cards {
            if unsafe { IsIconic(card.window).as_bool() } {
                continue;
            }
            let Ok(thumbnail) = (unsafe { DwmRegisterThumbnail(self.hwnd, card.window) }) else {
                continue;
            };
            let source = unsafe { DwmQueryThumbnailSourceSize(thumbnail) }.unwrap_or_default();
            if source.cx > 0 && source.cy > 0 {
                let fit = (card.image.width() / source.cx as f32)
                    .min(card.image.height() / source.cy as f32);
                let (w, h) = (source.cx as f32 * fit, source.cy as f32 * fit);
                if let Some(fitted) = Rect::from_xywh(
                    card.image.left() + (card.image.width() - w) / 2.0,
                    card.image.top() + (card.image.height() - h) / 2.0,
                    w,
                    h,
                ) {
                    card.fitted = fitted;
                }
            }
            let properties = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_SOURCECLIENTAREAONLY,
                rcDestination: RECT {
                    left: card.fitted.left().round() as i32,
                    top: card.fitted.top().round() as i32,
                    right: card.fitted.right().round() as i32,
                    bottom: card.fitted.bottom().round() as i32,
                },
                fVisible: true.into(),
                fSourceClientAreaOnly: false.into(),
                ..Default::default()
            };
            unsafe {
                let _ = DwmUpdateThumbnailProperties(thumbnail, &properties);
            }
            card.thumbnail = Some(thumbnail);
        }
    }

    fn release_thumbnails(&mut self) {
        for card in &mut self.cards {
            if let Some(thumbnail) = card.thumbnail.take() {
                unsafe {
                    let _ = DwmUnregisterThumbnail(thumbnail);
                }
            }
        }
    }

    fn draw(&self, icon: Option<&Pixmap>) {
        let (width, height) = self.size;
        let (Some(surface), Some(mut canvas)) = (&self.surface, Pixmap::new(width, height)) else {
            return;
        };
        let m = Metrics::new(self.scale);
        let mut paint = Paint::default();

        let glass = self.glass.borrow().shows();
        if let Some(panel) =
            rounded_rect(0.5, 0.5, width as f32 - 1.0, height as f32 - 1.0, m.radius)
            && glass
        {
            // Over glass, which draws the panel and its edge, it's only kept clickable.
            paint.set_color(tiny_skia::Color::from_rgba8(0, 0, 0, 1));
            canvas.fill_shape(&panel, &paint);
        } else if let Some(panel) =
            rounded_rect(0.5, 0.5, width as f32 - 1.0, height as f32 - 1.0, m.radius)
        {
            paint.set_color(crate::theme::rgba([30, 30, 34, 232], [242, 242, 244, 232]));
            canvas.fill_shape(&panel, &paint);
            paint.set_color(crate::theme::ink(40));
            let stroke = Stroke {
                width: 1.0,
                ..Stroke::default()
            };
            canvas.stroke_shape(&panel, &paint, &stroke);
        }

        for (i, card) in self.cards.iter().enumerate() {
            let hovered = self.hovered == Some(i);
            if hovered {
                let inset = m.gap / 2.0;
                if let Some(highlight) = rounded_rect(
                    card.image.left() - inset,
                    m.pad / 2.0,
                    card.image.width() + 2.0 * inset,
                    card.image.bottom() + inset - m.pad / 2.0,
                    m.radius * 0.7,
                ) {
                    paint.set_color(crate::theme::ink(28));
                    canvas.fill_shape(&highlight, &paint);
                }
            }

            // A faint backing so letterboxed thumbnails sit on something.
            if let Some(backing) = rounded_rect(
                card.image.left(),
                card.image.top(),
                card.image.width(),
                card.image.height(),
                4.0 * self.scale,
            ) {
                paint.set_color(crate::theme::ink(10));
                canvas.fill_shape(&backing, &paint);
            }

            if card.thumbnail.is_none()
                && let Some(icon) = icon
            {
                let side = (card.image.height() * 0.5).min(icon.height() as f32);
                let scale = side / icon.height() as f32;
                let x =
                    card.image.left() + (card.image.width() - icon.width() as f32 * scale) / 2.0;
                let y =
                    card.image.top() + (card.image.height() - icon.height() as f32 * scale) / 2.0;
                canvas.draw_pixmap(
                    0,
                    0,
                    icon.as_ref(),
                    &PixmapPaint {
                        quality: FilterQuality::Bicubic,
                        ..PixmapPaint::default()
                    },
                    Transform::from_row(scale, 0.0, 0.0, scale, x, y),
                    None,
                );
            }

            if let Some(title) = &card.title {
                let y = m.pad + (m.title - title.height() as f32) / 2.0;
                crate::render::blit_text(
                    &mut canvas,
                    &title,
                    card.image.left(),
                    y,
                    if hovered { 1.0 } else { 0.85 },
                );
            }

            if hovered {
                let (cx, cy) = card.close;
                if let Some(circle) = PathBuilder::from_circle(cx, cy, m.close) {
                    paint.set_color(crate::theme::ink(46));
                    canvas.fill_shape(&circle, &paint);
                }
                let arm = m.close * 0.42;
                let mut cross = PathBuilder::new();
                cross.move_to(cx - arm, cy - arm);
                cross.line_to(cx + arm, cy + arm);
                cross.move_to(cx + arm, cy - arm);
                cross.line_to(cx - arm, cy + arm);
                if let Some(cross) = cross.finish() {
                    paint.set_color(crate::theme::ink(220));
                    let stroke = Stroke {
                        width: 1.5 * self.scale,
                        line_cap: LineCap::Round,
                        ..Stroke::default()
                    };
                    canvas.stroke_shape(&cross, &paint, &stroke);
                }
            }
        }
        let bar = crate::glass::Bar {
            left: 0.0,
            top: 0.0,
            width: width as f32,
            height: height as f32,
            radius: m.radius,
        };
        if let Some(behind) = &self.behind {
            let style = crate::lens::PANEL;
            crate::lens::paint(&mut canvas, behind, self.position, &bar, style, self.scale);
        }
        surface.present(self.hwnd, &canvas, self.position);
        self.glass
            .borrow_mut()
            .sync_panel(self.hwnd, self.position, (width, height), bar);
    }
}

pub fn window_title(window: HWND) -> String {
    let mut buffer = [0u16; 256];
    let len = unsafe { GetWindowTextW(window, &mut buffer) };
    String::from_utf16_lossy(&buffer[..len.max(0) as usize])
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, RegisterClassExW, WNDCLASSEXW, WS_EX_LAYERED,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    };
    use windows::core::w;

    unsafe extern "system" fn plain_window(
        hwnd: HWND,
        message: u32,
        wparam: windows::Win32::Foundation::WPARAM,
        lparam: windows::Win32::Foundation::LPARAM,
    ) -> windows::Win32::Foundation::LRESULT {
        unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
    }

    /// Opens the previews of the first app with several windows in the middle of the screen
    /// for a few seconds, to look at: `cargo test preview_demo -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn preview_demo() {
        unsafe {
            crate::win::register(crate::win::bare_class(
                w!("LimaniPreviewDemo"),
                plain_window,
            ));
            let hwnd = crate::win::popup(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                w!("LimaniPreviewDemo"),
                w!("demo"),
            )
            .unwrap();
            let windows = crate::running::taskbar_windows(false);
            let wanted = std::env::var("LIMANI_DEMO_EXE").unwrap_or_else(|_| "code.exe".into());
            let mine: Vec<HWND> = windows
                .iter()
                .filter(|w| w.exe_name.as_deref() == Some(wanted.as_str()))
                .map(|w| w.hwnd)
                .collect();
            println!("showing {} windows of {wanted}", mine.len());
            let screen = crate::shell::primary_screen().monitor;
            let mut preview = Preview::new(hwnd, 1.0);
            let anchor = POINT { x: 960, y: 700 };
            preview.show(0, &mine, None, anchor, DockSide::Bottom, &screen);
            preview.hover(30, 60, None);
            std::thread::sleep(std::time::Duration::from_secs(4));
            preview.hide();
        }
    }
}
