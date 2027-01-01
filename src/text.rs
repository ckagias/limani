//! Text for the dock's own drawings, rendered by DirectWrite, Windows' modern text engine (GDI
//! if that can't start). Each text is drawn in the colour it will be shown in, white in dark
//! and a near-black in light, so its edges are shaped for that; its coverage then becomes the
//! alpha of a white image that can be laid over anything and tinted.

use tiny_skia::{IntSize, Pixmap};
use windows::Win32::Foundation::COLORREF;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CLIP_DEFAULT_PRECIS,
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DEFAULT_CHARSET, DIB_RGB_COLORS,
    DT_CALCRECT, DT_END_ELLIPSIS, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject,
    DrawTextW, FW_NORMAL, FW_SEMIBOLD, HGDIOBJ, OUT_DEFAULT_PRECIS, SelectObject, SetBkMode,
    SetTextColor, TRANSPARENT,
};
use windows::core::{PCWSTR, w};

pub struct Style {
    /// Text height in pixels.
    pub size: f32,
    pub bold: bool,
}

/// Text as `render` gives it: the picture and the width the text takes, None if it has none.
pub type Rendered = Option<(Pixmap, u32)>;

/// Renders `text` on one line no wider than `max_width`, shortened with an ellipsis if needed.
/// The image is exactly `max_width` wide and as tall as the line; the text sits at its left.
/// Returns the image and the width the text actually takes.
pub fn render(text: &str, style: &Style, max_width: u32) -> Option<(Pixmap, u32)> {
    draw(text, style, max_width, false, w!("Segoe UI Variable Text"))
}

/// Renders `text` as [`render`] does, in the serif of Limani's name on General.
pub fn render_serif(text: &str, style: &Style, max_width: u32) -> Option<(Pixmap, u32)> {
    draw(text, style, max_width, false, w!("Sitka Display"))
}

/// Renders `text` as [`render`] does, in a font whose letters are all one width, for code.
pub fn render_mono(text: &str, style: &Style, max_width: u32) -> Option<(Pixmap, u32)> {
    draw(text, style, max_width, false, w!("Consolas"))
}

/// Renders `text` as [`render`] does, but when it's too long it keeps the end and cuts the
/// start off at the left edge, with no ellipsis: what a text field shows while typing.
pub fn render_end(text: &str, style: &Style, max_width: u32) -> Option<(Pixmap, u32)> {
    draw(text, style, max_width, true, w!("Segoe UI Variable Text"))
}

fn draw(
    text: &str,
    style: &Style,
    max_width: u32,
    keep_end: bool,
    face: PCWSTR,
) -> Option<(Pixmap, u32)> {
    let height = (style.size * 1.45).ceil() as i32;
    let width = max_width as i32;
    if width <= 0 || height <= 0 {
        return None;
    }
    // Windows reads the first letter even of empty text, which crashes: there isn't one.
    if text.is_empty() {
        return Some((Pixmap::new(width as u32, height as u32)?, 0));
    }
    unsafe {
        let memory = CreateCompatibleDC(None);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let Ok(bitmap) = CreateDIBSection(Some(memory), &info, DIB_RGB_COLORS, &mut bits, None, 0)
        else {
            let _ = DeleteDC(memory);
            return None;
        };
        let font = CreateFontW(
            -(style.size.round() as i32),
            0,
            0,
            0,
            if style.bold {
                FW_SEMIBOLD.0
            } else {
                FW_NORMAL.0
            } as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            0,
            face,
        );
        let old_bitmap = SelectObject(memory, HGDIOBJ(bitmap.0));
        let old_font = SelectObject(memory, HGDIOBJ(font.0));
        // DirectWrite first; the font made above is only for GDI, if that fails.
        if let Some(used) = direct::draw(memory, width, height, text, style, keep_end, face) {
            let len = (width * height * 4) as usize;
            let source = std::slice::from_raw_parts(bits.cast::<u8>(), len);
            let mut rgba = Vec::with_capacity(len);
            for px in source.chunks_exact(4) {
                // Premultiplied: the alpha is the coverage, whatever the colour.
                let coverage = px[3];
                rgba.extend_from_slice(&[coverage, coverage, coverage, coverage]);
            }
            SelectObject(memory, old_font);
            SelectObject(memory, old_bitmap);
            let _ = DeleteObject(HGDIOBJ(font.0));
            let _ = DeleteObject(HGDIOBJ(bitmap.0));
            let _ = DeleteDC(memory);
            let pixmap = Pixmap::from_vec(rgba, IntSize::from_wh(width as u32, height as u32)?)?;
            return Some((pixmap, used));
        }
        SetBkMode(memory, TRANSPARENT);
        SetTextColor(memory, COLORREF(0x00FF_FFFF));

        let mut wide: Vec<u16> = text.encode_utf16().collect();
        let mut measure = RECT {
            right: width,
            bottom: height,
            ..Default::default()
        };
        DrawTextW(
            memory,
            &mut wide,
            &mut measure,
            DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS | DT_VCENTER | DT_CALCRECT,
        );
        let mut used = measure.right.clamp(0, width) as u32;
        let mut area = RECT {
            right: width,
            bottom: height,
            ..Default::default()
        };
        let mut format = DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS | DT_VCENTER;
        if keep_end {
            // Its whole width, unshortened; when that's too wide, start it left of the image
            // so its end lands at the right edge.
            let mut whole = RECT {
                right: i32::MAX / 2,
                bottom: height,
                ..Default::default()
            };
            DrawTextW(
                memory,
                &mut wide,
                &mut whole,
                DT_SINGLELINE | DT_NOPREFIX | DT_VCENTER | DT_CALCRECT,
            );
            if whole.right > width {
                area.left = width - whole.right;
                format = DT_SINGLELINE | DT_NOPREFIX | DT_VCENTER;
                used = width as u32;
            }
        }
        DrawTextW(memory, &mut wide, &mut area, format);

        let len = (width * height * 4) as usize;
        let source = std::slice::from_raw_parts(bits.cast::<u8>(), len);
        let mut rgba = Vec::with_capacity(len);
        for px in source.chunks_exact(4) {
            let coverage = px[0].max(px[1]).max(px[2]);
            rgba.extend_from_slice(&[coverage, coverage, coverage, coverage]);
        }

        SelectObject(memory, old_font);
        SelectObject(memory, old_bitmap);
        let _ = DeleteObject(HGDIOBJ(font.0));
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        let _ = DeleteDC(memory);

        let pixmap = Pixmap::from_vec(rgba, IntSize::from_wh(width as u32, height as u32)?)?;
        Some((pixmap, used))
    }
}

/// Drawing with DirectWrite through a Direct2D target bound to the bitmap's device context.
mod direct {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Direct2D::Common::{
        D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
    };
    use windows::Win32::Graphics::Direct2D::{
        D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
        D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE,
        D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory,
    };
    use windows::Win32::Graphics::DirectWrite::{
        DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
        DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        DWRITE_TEXT_METRICS, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
        DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory, IDWriteFactory,
    };
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
    use windows::Win32::Graphics::Gdi::HDC;
    use windows::core::{PCWSTR, w};

    struct Engine {
        write: IDWriteFactory,
        target: ID2D1DCRenderTarget,
    }

    thread_local! {
        /// Made once per thread on first use; None if DirectWrite or Direct2D can't start.
        /// Never let go: a thread's own values are dropped as it exits, while Windows holds
        /// its loader lock, and releasing these then hangs the thread for good.
        static ENGINE: std::mem::ManuallyDrop<Option<Engine>> =
            std::mem::ManuallyDrop::new(start());
    }

    fn start() -> Option<Engine> {
        unsafe {
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
            let factory: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).ok()?;
            // In software: small text needs no graphics card, whose driver would cost tens of
            // megabytes and many threads. 96 DPI: one unit is one pixel, as the sizes given
            // are already in pixels.
            let target = factory
                .CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                    r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    ..Default::default()
                })
                .ok()?;
            Some(Engine { write, target })
        }
    }

    /// Draws `text` into the bitmap selected into `dc`, `width` by `height`, as `super::draw`
    /// describes. Returns the width it takes, or None if it couldn't be drawn this way.
    pub(super) fn draw(
        dc: HDC,
        width: i32,
        height: i32,
        text: &str,
        style: &super::Style,
        keep_end: bool,
        face: PCWSTR,
    ) -> Option<u32> {
        ENGINE.with(|engine| {
            let engine = engine.as_ref()?;
            unsafe { engine.draw(dc, width, height, text, style, keep_end, face) }
        })
    }

    impl Engine {
        #[allow(clippy::too_many_arguments)]
        unsafe fn draw(
            &self,
            dc: HDC,
            width: i32,
            height: i32,
            text: &str,
            style: &super::Style,
            keep_end: bool,
            face: PCWSTR,
        ) -> Option<u32> {
            unsafe {
                let weight = if style.bold {
                    DWRITE_FONT_WEIGHT_SEMI_BOLD
                } else {
                    DWRITE_FONT_WEIGHT_NORMAL
                };
                let format = self
                    .write
                    .CreateTextFormat(
                        face,
                        None,
                        weight,
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        style.size,
                        w!(""),
                    )
                    .ok()?;
                format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP).ok()?;
                format
                    .SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)
                    .ok()?;
                let wide: Vec<u16> = text.encode_utf16().collect();
                let (w, h) = (width as f32, height as f32);
                // Kept to its end: laid out whole, and moved left when it's too wide.
                let room = if keep_end { 1.0e6 } else { w };
                let layout = self.write.CreateTextLayout(&wide, &format, room, h).ok()?;
                if !keep_end {
                    let sign = self.write.CreateEllipsisTrimmingSign(&format).ok()?;
                    let trimming = DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        ..Default::default()
                    };
                    layout.SetTrimming(&trimming, &sign).ok()?;
                }
                let mut metrics = DWRITE_TEXT_METRICS::default();
                layout.GetMetrics(&mut metrics).ok()?;
                let whole = metrics.widthIncludingTrailingWhitespace;
                let (x, used) = if keep_end && whole > w {
                    (w - whole, width as u32)
                } else {
                    (0.0, (whole.ceil() as i32).clamp(0, width) as u32)
                };

                let area = RECT {
                    left: 0,
                    top: 0,
                    right: width,
                    bottom: height,
                };
                self.target.BindDC(dc, &area).ok()?;
                let (r, g, b) = crate::theme::ink_rgb();
                let ink = D2D1_COLOR_F {
                    r: f32::from(r) / 255.0,
                    g: f32::from(g) / 255.0,
                    b: f32::from(b) / 255.0,
                    a: 1.0,
                };
                let brush = self.target.CreateSolidColorBrush(&ink, None).ok()?;
                self.target.BeginDraw();
                self.target.Clear(Some(&D2D1_COLOR_F::default()));
                self.target
                    .SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
                self.target.DrawTextLayout(
                    windows_numerics::Vector2 { x, y: 0.0 },
                    &layout,
                    &brush,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
                self.target.EndDraw(None, None).ok()?;
                Some(used)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_text_is_a_blank_image() {
        let style = Style {
            size: 13.0,
            bold: false,
        };
        for draw in [render, render_end] {
            let (image, used) = draw("", &style, 100).unwrap();
            assert_eq!((image.width(), used), (100, 0));
            assert!(image.data().iter().all(|b| *b == 0));
        }
    }

    #[test]
    fn a_long_field_shows_its_end_and_a_short_one_stays_as_it_was() {
        let style = Style {
            size: 22.0,
            bold: false,
        };
        let short = "visual studio";
        let (a, used_a) = render(short, &style, 600).unwrap();
        let (b, used_b) = render_end(short, &style, 600).unwrap();
        assert_eq!((used_a, a.data()), (used_b, b.data()));

        // Too long: it fills the room, and its last letters sit at the right edge, where an
        // ellipsis would be otherwise.
        let long = "a much longer search ".repeat(6) + "end";
        let (cut, used) = render_end(&long, &style, 300).unwrap();
        assert_eq!(used, 300);
        let (ending, end_width) = render("end", &style, 300).unwrap();
        let column = |p: &Pixmap, x: u32| -> u32 {
            (0..p.height())
                .map(|y| p.pixel(x, y).unwrap().alpha() as u32)
                .sum()
        };
        let lit = |p: &Pixmap, from: u32, to: u32| (from..to).map(|x| column(p, x)).sum::<u32>();
        assert_eq!(lit(&cut, 300 - end_width, 300), lit(&ending, 0, end_width));
    }
}
