//! Text for the dock's own drawings, rendered by Windows' font engine. White text is drawn on
//! black and its brightness becomes the alpha of a white image that can be laid over anything.

use tiny_skia::{IntSize, Pixmap};
use windows::Win32::Foundation::COLORREF;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CLIP_DEFAULT_PRECIS,
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DEFAULT_CHARSET, DIB_RGB_COLORS,
    DT_END_ELLIPSIS, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject, DrawTextW,
    FW_NORMAL, FW_SEMIBOLD, HGDIOBJ, OUT_DEFAULT_PRECIS, SelectObject, SetBkMode, SetTextColor,
    TRANSPARENT,
};
use windows::core::w;

pub struct Style {
    /// Text height in pixels.
    pub size: f32,
    pub bold: bool,
}

/// Renders `text` on one line no wider than `max_width`, shortened with an ellipsis if needed.
/// The image is exactly `max_width` wide and as tall as the line; the text sits at its left.
/// Returns the image and the width the text actually takes.
pub fn render(text: &str, style: &Style, max_width: u32) -> Option<(Pixmap, u32)> {
    let height = (style.size * 1.45).ceil() as i32;
    let width = max_width as i32;
    if width <= 0 || height <= 0 {
        return None;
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
            w!("Segoe UI Variable Text"),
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
            DT_SINGLELINE
                | DT_NOPREFIX
                | DT_END_ELLIPSIS
                | DT_VCENTER
                | windows::Win32::Graphics::Gdi::DT_CALCRECT,
        );
        let used = measure.right.clamp(0, width) as u32;
        let mut area = RECT {
            right: width,
            bottom: height,
            ..Default::default()
        };
        DrawTextW(
            memory,
            &mut wide,
            &mut area,
            DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS | DT_VCENTER,
        );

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
