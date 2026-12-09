//! Text for the dock's own drawings, rendered by Windows' font engine. White text is drawn on
//! black and its brightness becomes the alpha of a white image that can be laid over anything.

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

/// Renders `text` on one line no wider than `max_width`, shortened with an ellipsis if needed.
/// The image is exactly `max_width` wide and as tall as the line; the text sits at its left.
/// Returns the image and the width the text actually takes.
pub fn render(text: &str, style: &Style, max_width: u32) -> Option<(Pixmap, u32)> {
    draw(text, style, max_width, false, w!("Segoe UI Variable Text"))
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
