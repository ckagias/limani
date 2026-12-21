//! Icons and thumbnails of files and apps, from the Windows shell, as pictures to draw.

use tiny_skia::{FilterQuality, IntSize, Pixmap, PixmapPaint, Transform};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
    GetObjectW, HBITMAP, HGDIOBJ, ReleaseDC,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    IShellItem, IShellItemImageFactory, SIGDN_FILESYSPATH, SIIGBF, SIIGBF_ICONONLY,
    SIIGBF_RESIZETOFIT, SIIGBF_THUMBNAILONLY,
};
use windows::core::Interface;

pub fn load(item: &IShellItem, size: u32) -> Option<Pixmap> {
    if is_own(item)
        && let Some(icon) = own(size)
    {
        return Some(icon);
    }
    image(item, size, SIIGBF_ICONONLY)
}

/// Whether `item` is the running program's own file.
fn is_own(item: &IShellItem) -> bool {
    let Ok(name) = (unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }) else {
        return false;
    };
    let path = unsafe { name.to_string() };
    unsafe { CoTaskMemFree(Some(name.0 as *const _)) };
    let (Ok(path), Ok(exe)) = (path, std::env::current_exe()) else {
        return false;
    };
    path.to_lowercase() == exe.to_string_lossy().to_lowercase()
}

/// Limani's own icon, from the copy built into the program: Windows caches an exe's icon by its
/// path, and can go on showing the old one after an update.
pub fn own(size: u32) -> Option<Pixmap> {
    let picture = Pixmap::decode_png(include_bytes!("../assets/limani.png")).ok()?;
    if size <= picture.width() {
        shrunk(&picture, size)
    } else {
        enlarged(&picture, size)
    }
}

/// A square picture made smaller, each pixel the mean of the part of `picture` it covers, so
/// no edge turns jagged however much smaller it is.
fn shrunk(picture: &Pixmap, size: u32) -> Option<Pixmap> {
    let mut out = Pixmap::new(size, size)?;
    let wide = picture.width() as usize;
    let step = picture.width() as f32 / size as f32;
    let from = picture.data();
    // How much of source pixel `i` lies between `low` and `high`.
    let part =
        |i: usize, low: f32, high: f32| (high.min(i as f32 + 1.0) - low.max(i as f32)).max(0.0);
    for (n, px) in out.data_mut().chunks_exact_mut(4).enumerate() {
        let left = (n % size as usize) as f32 * step;
        let top = (n / size as usize) as f32 * step;
        let (right, bottom) = (left + step, top + step);
        let mut sum = [0.0f32; 4];
        for y in top as usize..(bottom.ceil() as usize).min(wide) {
            for x in left as usize..(right.ceil() as usize).min(wide) {
                let weight = part(x, left, right) * part(y, top, bottom);
                for c in 0..4 {
                    sum[c] += from[(y * wide + x) * 4 + c] as f32 * weight;
                }
            }
        }
        for c in 0..4 {
            px[c] = (sum[c] / (step * step) + 0.5).min(255.0) as u8;
        }
    }
    Some(out)
}

fn enlarged(picture: &Pixmap, size: u32) -> Option<Pixmap> {
    let mut out = Pixmap::new(size, size)?;
    let scale = size as f32 / picture.width() as f32;
    let paint = PixmapPaint {
        quality: FilterQuality::Bicubic,
        ..PixmapPaint::default()
    };
    out.draw_pixmap(
        0,
        0,
        picture.as_ref(),
        &paint,
        Transform::from_scale(scale, scale),
        None,
    );
    Some(out)
}

/// A square picture at another `size`, smoothly; None for one that isn't square.
pub fn resized(picture: &Pixmap, size: u32) -> Option<Pixmap> {
    if picture.width() != picture.height() || size == 0 {
        return None;
    }
    if size <= picture.width() {
        shrunk(picture, size)
    } else {
        enlarged(picture, size)
    }
}

/// A preview of the file's contents where Windows has one (a picture, a video, a PDF), or
/// else its icon.
pub fn thumbnail(item: &IShellItem, size: u32) -> Option<Pixmap> {
    image(item, size, SIIGBF_RESIZETOFIT)
}

/// Whether Windows can show what's in the file, rather than only the icon of its kind.
pub fn has_thumbnail(item: &IShellItem) -> bool {
    image(item, 32, SIIGBF_THUMBNAILONLY).is_some()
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

#[cfg(test)]
mod tests {
    #[test]
    fn own_icon_comes_at_the_size_asked() {
        for size in [32, 40, 70, 128, 256, 300] {
            let icon = super::own(size).expect("the built-in icon");
            assert_eq!((icon.width(), icon.height()), (size, size));
            // The middle of the anchor's shank is white.
            let middle = icon.pixel(size / 2, size / 2).expect("a pixel");
            assert!(middle.red() > 180 && middle.alpha() == 255);
        }
    }

    #[test]
    fn a_square_picture_is_resized_and_another_shape_is_not() {
        let mut picture = tiny_skia::Pixmap::new(64, 64).unwrap();
        picture.fill(tiny_skia::Color::from_rgba8(200, 0, 0, 255));
        for size in [16, 40, 64, 90] {
            let made = super::resized(&picture, size).expect("a picture");
            assert_eq!((made.width(), made.height()), (size, size));
            let middle = made.pixel(size / 2, size / 2).expect("a pixel");
            assert!(middle.red() > 180 && middle.alpha() == 255);
        }
        assert!(super::resized(&tiny_skia::Pixmap::new(64, 32).unwrap(), 20).is_none());
        assert!(super::resized(&picture, 0).is_none());
    }
}
