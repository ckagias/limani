//! Icons and thumbnails of files and apps, from the Windows shell, as pictures to draw.

use tiny_skia::{IntSize, Pixmap};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
    GetObjectW, HBITMAP, HGDIOBJ, ReleaseDC,
};
use windows::Win32::UI::Shell::{
    IShellItem, IShellItemImageFactory, SIIGBF, SIIGBF_ICONONLY, SIIGBF_RESIZETOFIT,
};
use windows::core::Interface;

pub fn load(item: &IShellItem, size: u32) -> Option<Pixmap> {
    image(item, size, SIIGBF_ICONONLY)
}

/// A preview of the file's contents where Windows has one (a picture, a video, a PDF), or
/// else its icon.
pub fn thumbnail(item: &IShellItem, size: u32) -> Option<Pixmap> {
    image(item, size, SIIGBF_RESIZETOFIT)
}

fn image(item: &IShellItem, size: u32, flags: SIIGBF) -> Option<Pixmap> {
    unsafe {
        let factory: IShellItemImageFactory = item.cast().ok()?;
        let side = size as i32;
        let bitmap = factory.GetImage(SIZE { cx: side, cy: side }, flags).ok()?;
        let pixmap = bitmap_to_pixmap(bitmap);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        pixmap
    }
}

unsafe fn bitmap_to_pixmap(bitmap: HBITMAP) -> Option<Pixmap> {
    let mut info = BITMAP::default();
    let read = unsafe {
        GetObjectW(
            HGDIOBJ(bitmap.0),
            size_of::<BITMAP>() as i32,
            Some((&raw mut info).cast()),
        )
    };
    if read == 0 || info.bmWidth <= 0 || info.bmHeight <= 0 {
        return None;
    }
    let (width, height) = (info.bmWidth, info.bmHeight);

    let mut header = BITMAPINFO {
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
    let mut bgra = vec![0u8; (width * height * 4) as usize];
    let screen = unsafe { GetDC(None) };
    let lines = unsafe {
        GetDIBits(
            screen,
            bitmap,
            0,
            height as u32,
            Some(bgra.as_mut_ptr().cast()),
            &mut header,
            DIB_RGB_COLORS,
        )
    };
    unsafe { ReleaseDC(None, screen) };
    if lines == 0 {
        return None;
    }

    let has_alpha = bgra.chunks_exact(4).any(|px| px[3] != 0);
    let premultiplied = bgra
        .chunks_exact(4)
        .all(|px| px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3]);

    let mut rgba = Vec::with_capacity(bgra.len());
    for px in bgra.chunks_exact(4) {
        let (b, g, r) = (px[0], px[1], px[2]);
        let a = if has_alpha { px[3] } else { 255 };
        if premultiplied || a == 255 {
            rgba.extend_from_slice(&[r, g, b, a]);
        } else {
            let scale = |c: u8| ((c as u16 * a as u16 + 127) / 255) as u8;
            rgba.extend_from_slice(&[scale(r), scale(g), scale(b), a]);
        }
    }
    Pixmap::from_vec(rgba, IntSize::from_wh(width as u32, height as u32)?)
}
