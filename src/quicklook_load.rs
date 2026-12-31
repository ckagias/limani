//! What Quick Look shows of a file Windows has no preview handler for, worked out away from
//! the window's thread: pictures read whole by Windows' own image decoders (every frame of a
//! GIF, turned the way the camera held them), SVGs drawn by Direct2D, text and code read as
//! text, and for anything else what macOS shows: the file's kind, size and date.

use std::io::Read;

use tiny_skia::{IntSize, Pixmap, PixmapPaint, Transform};
use windows::Win32::Foundation::{FILETIME, GENERIC_READ};
use windows::Win32::Globalization::{
    CP_ACP, CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatGif, GUID_ContainerFormatIco,
    GUID_WICPixelFormat32bppPRGBA, IWICBitmapFrameDecode, IWICBitmapSource, IWICImagingFactory,
    WICBitmapInterpolationModeHighQualityCubic, WICBitmapTransformFlipHorizontal,
    WICBitmapTransformFlipVertical, WICBitmapTransformOptions, WICBitmapTransformRotate0,
    WICBitmapTransformRotate90, WICBitmapTransformRotate180, WICBitmapTransformRotate270,
    WICConvertBitmapSource, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
use windows::Win32::System::Com::StructuredStorage::{
    PROPVARIANT, PropVariantClear, PropVariantToUInt32,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::{
    SFBS_FLAGS_ROUND_TO_NEAREST_DISPLAYED_DIGIT, SHFILEINFOW, SHFormatDateTimeW, SHGFI_TYPENAME,
    SHGFI_USEFILEATTRIBUTES, SHGetFileInfoW, StrFormatByteSizeEx,
};
use windows::core::{HSTRING, Interface, PCWSTR, w};

/// The longest side a picture is kept at; bigger ones are scaled down as they're read.
const LARGEST: u32 = 4096;
/// The most pixels a GIF's canvas, or one of its frames, may have: a file can claim a screen
/// 65,535 pixels on a side, which no memory holds.
/// The most bytes all the frames of a moving GIF take before they are kept smaller.
const GIF_BUDGET: usize = 96 << 20;
const MOST_GIF_PIXELS: u64 = (LARGEST as u64) * (LARGEST as u64);

fn gif_fits(width: u32, height: u32) -> bool {
    width as u64 * height as u64 <= MOST_GIF_PIXELS
}

/// The most frames kept of an animated GIF, and the most bytes all of them may take.
const MOST_FRAMES: u32 = 500;
const MOST_FRAME_BYTES: usize = 384 << 20;
/// How much of a text file is read, its most lines, and the longest line kept.
const MOST_TEXT_BYTES: u64 = 2 << 20;
const MOST_LINES: usize = 50_000;
const LONGEST_LINE: usize = 10_000;

/// What Quick Look shows of a file.
pub enum Loaded {
    /// A PDF's pages, top to bottom.
    Pages(crate::quicklook::Pdf),
    Picture(Vec<Frame>),
    /// The lines of a text file.
    Text(Vec<String>),
    Info(Info),
}

/// One frame of a picture: the picture itself first, then smaller and smaller halves of it,
/// so it can be drawn small without the shimmer of skipped pixels.
pub struct Frame {
    pub sizes: Vec<Pixmap>,
    /// How long it stays, for a moving picture.
    pub delay_ms: u32,
    /// How much bigger than its pixels it is meant to show: a long GIF's frames are kept
    /// smaller to save memory.
    pub upscale: f32,
}

impl Frame {
    fn new(picture: Pixmap, delay_ms: u32) -> Frame {
        let mut sizes = vec![picture];
        while let Some(half) = sizes.last().and_then(halve) {
            sizes.push(half);
        }
        Frame {
            sizes,
            delay_ms,
            upscale: 1.0,
        }
    }

    /// The smallest of its sizes still at least `width` pixels wide.
    pub fn at_least(&self, width: f32) -> &Pixmap {
        self.sizes
            .iter()
            .rev()
            .find(|p| p.width() as f32 >= width)
            .unwrap_or(&self.sizes[0])
    }
}

/// The file's details, as macOS shows them for a file it can't preview.
#[derive(Default)]
pub struct Info {
    /// Windows' name for its kind, as File Explorer gives it.
    pub kind: String,
    /// Its size (or, for a folder, how many items it holds) and when it last changed.
    pub details: Vec<String>,
}

/// Works out what to show of the file or folder at `path`.
pub fn load(path: &str) -> Loaded {
    if let Some(frames) = picture(path) {
        return Loaded::Picture(frames);
    }
    if extension(path) == "zip"
        && let Some(lines) = zip_listing(path)
    {
        return Loaded::Text(lines);
    }
    if let Some(lines) = text(path) {
        return Loaded::Text(lines);
    }
    Loaded::Info(info(path))
}

fn extension(path: &str) -> String {
    std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_lowercase()
}

/// The picture at `path`, every frame of it if it moves.
pub fn picture(path: &str) -> Option<Vec<Frame>> {
    if std::path::Path::new(path).is_dir() {
        return None;
    }
    match extension(path).as_str() {
        "svg" => svg(path).map(|p| vec![Frame::new(p, 0)]),
        _ => decoded(path).ok().flatten(),
    }
}

/// An SVG drawn by Windows' own renderer, Direct2D's: shapes, paths, gradients and pictures,
/// but no text (Direct2D leaves `<text>` out).
fn svg(path: &str) -> Option<Pixmap> {
    // Its own size, from the first reading; drawn big, as it can be drawn at any size.
    let (width, height) = svg_drawn(path, None)?.1;
    let longest = width.max(height);
    if longest <= 0.0 {
        return None;
    }
    let scale = longest.clamp(1024.0, 2048.0) / longest;
    let size = (
        (width * scale).ceil().max(1.0) as u32,
        (height * scale).ceil().max(1.0) as u32,
    );
    svg_drawn(path, Some(size))?.0
}

/// Reads the SVG at `path` and, given a `size`, draws it that big. Also says the size it
/// gives itself: its width and height, else its viewBox's, else a browser's default.
fn svg_drawn(path: &str, size: Option<(u32, u32)>) -> Option<(Option<Pixmap>, (f32, f32))> {
    use windows::Win32::Graphics::Direct2D::Common::{
        D2D_SIZE_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
    };
    use windows::Win32::Graphics::Direct2D::{
        D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_RENDER_TARGET_PROPERTIES,
        D2D1_SVG_ATTRIBUTE_POD_TYPE_LENGTH, D2D1_SVG_ATTRIBUTE_POD_TYPE_VIEWBOX, D2D1_SVG_LENGTH,
        D2D1_SVG_LENGTH_UNITS_NUMBER, D2D1_SVG_LENGTH_UNITS_PERCENTAGE, D2D1_SVG_VIEWBOX,
        D2D1CreateFactory, ID2D1DeviceContext5, ID2D1Factory1,
    };
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
    use windows::Win32::Graphics::Imaging::{GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad};
    use windows::Win32::UI::Shell::SHCreateStreamOnFileEx;
    unsafe {
        let stream =
            SHCreateStreamOnFileEx(&HSTRING::from(path), 0x40 /* share */, 0, false, None).ok()?;
        let factory: ID2D1Factory1 =
            D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).ok()?;
        let images: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let (w, h) = size.unwrap_or((1, 1));
        let bitmap = images
            .CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)
            .ok()?;
        let target = factory
            .CreateWicBitmapRenderTarget(
                &bitmap,
                &D2D1_RENDER_TARGET_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    ..Default::default()
                },
            )
            .ok()?;
        let context: ID2D1DeviceContext5 = target.cast().ok()?;
        let viewport = D2D_SIZE_F {
            width: w as f32,
            height: h as f32,
        };
        let document = context.CreateSvgDocument(&stream, viewport).ok()?;
        let root = document.GetRoot().ok()?;
        let length = |name| {
            let mut length = D2D1_SVG_LENGTH::default();
            root.GetAttributeValue2(
                name,
                D2D1_SVG_ATTRIBUTE_POD_TYPE_LENGTH,
                (&raw mut length).cast(),
                size_of::<D2D1_SVG_LENGTH>() as u32,
            )
            .ok()
            .filter(|_| length.units == D2D1_SVG_LENGTH_UNITS_NUMBER && length.value > 0.0)
            .map(|_| length.value)
        };
        let mut view_box = D2D1_SVG_VIEWBOX::default();
        let has_view_box = root
            .GetAttributeValue2(
                w!("viewBox"),
                D2D1_SVG_ATTRIBUTE_POD_TYPE_VIEWBOX,
                (&raw mut view_box).cast(),
                size_of::<D2D1_SVG_VIEWBOX>() as u32,
            )
            .is_ok()
            && view_box.width > 0.0
            && view_box.height > 0.0;
        let own = match (length(w!("width")), length(w!("height"))) {
            (Some(width), Some(height)) => (width, height),
            _ if has_view_box => (view_box.width, view_box.height),
            _ => (300.0, 150.0),
        };
        let Some((w, h)) = size else {
            return Some((None, own));
        };
        // Stretched to the bitmap: a viewBox of its own size if it has none, and the root
        // filling the viewport.
        if !has_view_box {
            let whole = D2D1_SVG_VIEWBOX {
                x: 0.0,
                y: 0.0,
                width: own.0,
                height: own.1,
            };
            let _ = root.SetAttributeValue2(
                w!("viewBox"),
                D2D1_SVG_ATTRIBUTE_POD_TYPE_VIEWBOX,
                (&raw const whole).cast(),
                size_of::<D2D1_SVG_VIEWBOX>() as u32,
            );
        }
        let full = D2D1_SVG_LENGTH {
            value: 100.0,
            units: D2D1_SVG_LENGTH_UNITS_PERCENTAGE,
        };
        for name in [w!("width"), w!("height")] {
            let _ = root.SetAttributeValue2(
                name,
                D2D1_SVG_ATTRIBUTE_POD_TYPE_LENGTH,
                (&raw const full).cast(),
                size_of::<D2D1_SVG_LENGTH>() as u32,
            );
        }
        context.BeginDraw();
        context.DrawSvgDocument(&document);
        context.EndDraw(None, None).ok()?;
        let mut pixels = vec![0u8; w as usize * h as usize * 4];
        bitmap
            .CopyPixels(std::ptr::null(), w * 4, &mut pixels)
            .ok()?;
        for pixel in pixels.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        Some((Pixmap::from_vec(pixels, IntSize::from_wh(w, h)?), own))
    }
}

/// A picture read by Windows' image decoders: those for JPEG, PNG, GIF, BMP, TIFF and icons
/// come with it, and the Store's extensions add HEIC, WebP, AVIF, JPEG XL and camera RAW.
fn decoded(path: &str) -> windows::core::Result<Option<Vec<Frame>>> {
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let decoder = factory.CreateDecoderFromFilename(
            &HSTRING::from(path),
            None,
            GENERIC_READ,
            WICDecodeMetadataCacheOnDemand,
        )?;
        let container = decoder.GetContainerFormat()?;
        let count = decoder.GetFrameCount()?;
        if count == 0 {
            return Ok(None);
        }
        if container == GUID_ContainerFormatGif && count > 1 {
            return Ok(gif(&factory, &decoder, count));
        }
        // An icon file holds the same picture at several sizes: the largest is shown.
        let index = if container == GUID_ContainerFormatIco {
            (0..count)
                .max_by_key(|&i| {
                    decoder
                        .GetFrame(i)
                        .ok()
                        .and_then(|f| f.cast::<IWICBitmapSource>().ok())
                        .map_or(0, |f| size_of_source(&f).0)
                })
                .unwrap_or(0)
        } else {
            0
        };
        let frame = decoder.GetFrame(index)?;
        let turn = orientation(&frame);
        Ok(to_pixmap(&factory, &frame.cast()?, still_longest(), turn)
            .map(|p| vec![Frame::new(p, 0)]))
    }
}

/// The longest side a still picture is kept at: what the largest screen can show of it in
/// full screen, not the 4096 pixels a camera's photo has to give. A 12000
/// by 9000 photo kept whole cost 65 MB for as long as it was shown.
fn still_longest() -> u32 {
    let longest = crate::shell::screens()
        .iter()
        .map(|s| s.monitor)
        .map(|m| (m.right - m.left).max(m.bottom - m.top))
        .max()
        .unwrap_or(0);
    (longest as u32).clamp(1280, LARGEST)
}

fn size_of_source(source: &IWICBitmapSource) -> (u32, u32) {
    let (mut w, mut h) = (0, 0);
    unsafe {
        let _ = source.GetSize(&mut w, &mut h);
    }
    (w, h)
}

/// How a photo has to be turned to stand the way it was taken, from its EXIF orientation.
fn orientation(frame: &IWICBitmapFrameDecode) -> WICBitmapTransformOptions {
    let value = unsafe { frame.GetMetadataQueryReader() }
        .ok()
        .and_then(|reader| number(&reader, w!("System.Photo.Orientation")));
    match value {
        Some(2) => WICBitmapTransformFlipHorizontal,
        Some(3) => WICBitmapTransformRotate180,
        Some(4) => WICBitmapTransformFlipVertical,
        Some(5) => WICBitmapTransformOptions(
            WICBitmapTransformRotate90.0 | WICBitmapTransformFlipHorizontal.0,
        ),
        Some(6) => WICBitmapTransformRotate90,
        Some(7) => WICBitmapTransformOptions(
            WICBitmapTransformRotate270.0 | WICBitmapTransformFlipHorizontal.0,
        ),
        Some(8) => WICBitmapTransformRotate270,
        _ => WICBitmapTransformRotate0,
    }
}

/// `source` as a picture no longer than `longest` on either side, turned by `turn`.
fn to_pixmap(
    factory: &IWICImagingFactory,
    source: &IWICBitmapSource,
    longest: u32,
    turn: WICBitmapTransformOptions,
) -> Option<Pixmap> {
    unsafe {
        let mut source = source.clone();
        let (w, h) = size_of_source(&source);
        if w == 0 || h == 0 {
            return None;
        }
        if w.max(h) > longest {
            let k = longest as f32 / w.max(h) as f32;
            let scaler = factory.CreateBitmapScaler().ok()?;
            scaler
                .Initialize(
                    &source,
                    ((w as f32 * k).round() as u32).max(1),
                    ((h as f32 * k).round() as u32).max(1),
                    WICBitmapInterpolationModeHighQualityCubic,
                )
                .ok()?;
            source = scaler.cast().ok()?;
        }
        if turn != WICBitmapTransformRotate0 {
            let turner = factory.CreateBitmapFlipRotator().ok()?;
            turner.Initialize(&source, turn).ok()?;
            source = turner.cast().ok()?;
        }
        let converted = WICConvertBitmapSource(&GUID_WICPixelFormat32bppPRGBA, &source).ok()?;
        let (w, h) = size_of_source(&converted);
        let mut pixels = vec![0u8; w as usize * h as usize * 4];
        converted
            .CopyPixels(std::ptr::null(), w * 4, &mut pixels)
            .ok()?;
        Pixmap::from_vec(pixels, IntSize::from_wh(w, h)?)
    }
}

/// A number from a picture's metadata.
fn number(
    reader: &windows::Win32::Graphics::Imaging::IWICMetadataQueryReader,
    name: PCWSTR,
) -> Option<u32> {
    let mut value = PROPVARIANT::default();
    unsafe {
        reader.GetMetadataByName(name, &mut value).ok()?;
        let number = PropVariantToUInt32(&value).ok();
        let _ = PropVariantClear(&mut value);
        number
    }
}

/// Every frame of a moving GIF, each laid over what the frames before it left behind, as a
/// browser plays them.
fn gif(
    factory: &IWICImagingFactory,
    decoder: &windows::Win32::Graphics::Imaging::IWICBitmapDecoder,
    count: u32,
) -> Option<Vec<Frame>> {
    let screen = unsafe { decoder.GetMetadataQueryReader() }.ok()?;
    let width = number(&screen, w!("/logscrdesc/Width"))?;
    let height = number(&screen, w!("/logscrdesc/Height"))?;
    if !gif_fits(width, height) {
        return None;
    }
    let mut canvas = Pixmap::new(width, height)?;
    let mut frames = Vec::new();
    let mut bytes = 0;
    // A long GIF kept whole is hundreds of megabytes (300 frames of 640 by 480 took 370 MB):
    // past a budget the frames are kept smaller, which a moving picture shows well enough.
    let wanted = count.min(MOST_FRAMES) as f64 * width as f64 * height as f64 * 4.0;
    let keep = (GIF_BUDGET as f64 / wanted).sqrt().min(1.0) as f32;
    for index in 0..count.min(MOST_FRAMES) {
        let Ok(frame) = (unsafe { decoder.GetFrame(index) }) else {
            break;
        };
        let Ok(reader) = (unsafe { frame.GetMetadataQueryReader() }) else {
            break;
        };
        let left = number(&reader, w!("/imgdesc/Left")).unwrap_or(0);
        let top = number(&reader, w!("/imgdesc/Top")).unwrap_or(0);
        // In hundredths of a second; browsers slow anything quicker than 20 ms to 100 ms.
        let delay = number(&reader, w!("/grctlext/Delay")).unwrap_or(0) * 10;
        let disposal = number(&reader, w!("/grctlext/Disposal")).unwrap_or(0);
        let Some(source) = frame.cast().ok() else {
            break;
        };
        let (frame_width, frame_height) = size_of_source(&source);
        if !gif_fits(frame_width, frame_height) {
            break;
        }
        let Some(image) = to_pixmap(factory, &source, u32::MAX, WICBitmapTransformRotate0) else {
            break;
        };
        let before = (disposal == 3).then(|| canvas.clone());
        canvas.draw_pixmap(
            left as i32,
            top as i32,
            image.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
        let kept = shrunk(&canvas, keep);
        let kept_width = kept.width();
        bytes += kept.data().len();
        frames.push(Frame {
            sizes: vec![kept],
            delay_ms: if delay < 20 { 100 } else { delay },
            upscale: width as f32 / kept_width as f32,
        });
        if bytes > MOST_FRAME_BYTES {
            break;
        }
        match disposal {
            // Back to nothing where the frame was.
            2 => clear(&mut canvas, left, top, image.width(), image.height()),
            // Back to what was there before it.
            3 => {
                if let Some(before) = before {
                    canvas = before;
                }
            }
            _ => {}
        }
    }
    (!frames.is_empty()).then_some(frames)
}

/// `picture` at `keep` of its size (a copy of it when that is 1).
fn shrunk(picture: &Pixmap, keep: f32) -> Pixmap {
    if keep >= 1.0 {
        return picture.clone();
    }
    let (w, h) = (
        ((picture.width() as f32 * keep).round() as u32).max(1),
        ((picture.height() as f32 * keep).round() as u32).max(1),
    );
    let Some(mut small) = Pixmap::new(w, h) else {
        return picture.clone();
    };
    small.draw_pixmap(
        0,
        0,
        picture.as_ref(),
        &PixmapPaint {
            quality: tiny_skia::FilterQuality::Bilinear,
            ..PixmapPaint::default()
        },
        Transform::from_scale(
            w as f32 / picture.width() as f32,
            h as f32 / picture.height() as f32,
        ),
        None,
    );
    small
}

/// Makes a rectangle of `canvas` see-through.
fn clear(canvas: &mut Pixmap, left: u32, top: u32, width: u32, height: u32) {
    let stride = canvas.width() as usize * 4;
    let (cw, ch) = (canvas.width(), canvas.height());
    let data = canvas.data_mut();
    for y in top.min(ch)..(top + height).min(ch) {
        let row = y as usize * stride;
        data[row + left.min(cw) as usize * 4..row + (left + width).min(cw) as usize * 4].fill(0);
    }
}

/// `picture` at half its size, each pixel the average of four; none once it's small.
fn halve(picture: &Pixmap) -> Option<Pixmap> {
    let (w, h) = (picture.width() / 2, picture.height() / 2);
    if w < 64 || h < 64 {
        return None;
    }
    let mut half = Pixmap::new(w, h)?;
    let source = picture.data();
    let stride = picture.width() as usize * 4;
    let target = half.data_mut();
    for y in 0..h as usize {
        for x in 0..w as usize {
            let at = 2 * y * stride + 2 * x * 4;
            for c in 0..4 {
                let sum = source[at + c] as u32
                    + source[at + 4 + c] as u32
                    + source[at + stride + c] as u32
                    + source[at + stride + 4 + c] as u32;
                target[(y * w as usize + x) * 4 + c] = ((sum + 2) / 4) as u8;
            }
        }
    }
    Some(half)
}

/// The most a zip's table of what it holds is read.
const MOST_ZIP_TABLE: u64 = 16 << 20;

/// What's in the zip archive at `path`, one line each, by name: its size and name.
fn zip_listing(path: &str) -> Option<Vec<String>> {
    let mut entries = zip_entries(path)?;
    entries.sort_by_key(|(name, _)| name.to_lowercase());
    let files = entries
        .iter()
        .filter(|(name, _)| !name.ends_with('/'))
        .count();
    let total: u64 = entries.iter().map(|(_, size)| size).sum();
    let mut lines = vec![
        format!(
            "{files} {}, {} uncompressed",
            if files == 1 { "file" } else { "files" },
            byte_size(total)
        ),
        String::new(),
    ];
    for (name, size) in entries.iter().take(MOST_LINES) {
        if name.ends_with('/') {
            lines.push(format!("{:>10}  {name}", ""));
        } else {
            lines.push(format!("{:>10}  {name}", byte_size(*size)));
        }
    }
    Some(lines)
}

/// The name and unpacked size of everything in the zip archive at `path`, from the table at
/// its end; large archives' (ZIP64) too.
fn zip_entries(path: &str) -> Option<Vec<(String, u64)>> {
    use std::io::{Seek, SeekFrom};
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    // The end record is in the last 22 bytes, or before a comment of up to 64 KB.
    let tail_len = len.min(22 + 65_535);
    file.seek(SeekFrom::Start(len - tail_len)).ok()?;
    let mut tail = vec![0; tail_len as usize];
    file.read_exact(&mut tail).ok()?;
    let end = (0..tail.len().saturating_sub(21))
        .rev()
        .find(|&at| tail[at..at + 4] == [0x50, 0x4B, 0x05, 0x06])?;
    let u16_at = |b: &[u8], at: usize| u16::from_le_bytes([b[at], b[at + 1]]) as u64;
    let u32_at = |b: &[u8], at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as u64;
    let u64_at = |b: &[u8], at: usize| u64::from_le_bytes(b[at..at + 8].try_into().unwrap());
    let (mut size, mut offset) = (u32_at(&tail, end + 12), u32_at(&tail, end + 16));
    if (offset == 0xFFFF_FFFF || size == 0xFFFF_FFFF) && end >= 20 {
        // ZIP64: a locator just before the end record says where the larger one is.
        let locator = &tail[end - 20..end];
        if locator[..4] == [0x50, 0x4B, 0x06, 0x07] {
            let mut record = [0; 56];
            file.seek(SeekFrom::Start(u64_at(locator, 8))).ok()?;
            file.read_exact(&mut record).ok()?;
            if record[..4] == [0x50, 0x4B, 0x06, 0x06] {
                size = u64_at(&record, 40);
                offset = u64_at(&record, 48);
            }
        }
    }
    if size > MOST_ZIP_TABLE || offset + size > len {
        return None;
    }
    let mut table = vec![0; size as usize];
    file.seek(SeekFrom::Start(offset)).ok()?;
    file.read_exact(&mut table).ok()?;
    let mut entries = Vec::new();
    let mut at = 0;
    while at + 46 <= table.len() && table[at..at + 4] == [0x50, 0x4B, 0x01, 0x02] {
        let flags = u16_at(&table, at + 8);
        let mut unpacked = u32_at(&table, at + 24);
        let name_len = u16_at(&table, at + 28) as usize;
        let extra_len = u16_at(&table, at + 30) as usize;
        let comment_len = u16_at(&table, at + 32) as usize;
        let name = table.get(at + 46..at + 46 + name_len)?;
        let extra = table.get(at + 46 + name_len..at + 46 + name_len + extra_len)?;
        if unpacked == 0xFFFF_FFFF {
            // The real size is in the ZIP64 extra field.
            let mut field = 0;
            while field + 4 <= extra.len() {
                let (id, field_len) = (u16_at(extra, field), u16_at(extra, field + 2) as usize);
                if id == 1 && field_len >= 8 && field + 12 <= extra.len() {
                    unpacked = u64_at(extra, field + 4);
                    break;
                }
                field += 4 + field_len;
            }
        }
        let name = zip_name(name, flags, CP_OEMCP)?;
        entries.push((name.replace('\\', "/"), unpacked));
        at += 46 + name_len + extra_len + comment_len;
    }
    (!entries.is_empty()).then_some(entries)
}

/// An entry's name. It's UTF-8 when flagged so, or often without the flag; else it's in the
/// DOS code page of the PC that made the zip, taken to be this one's, as Explorer takes it.
fn zip_name(name: &[u8], flags: u64, page: u32) -> Option<String> {
    if flags & 0x800 != 0 {
        return Some(String::from_utf8_lossy(name).into_owned());
    }
    std::str::from_utf8(name)
        .map(str::to_owned)
        .ok()
        .or_else(|| code_page(name, page))
}

/// A size as File Explorer writes it, such as "2.21 MB".
fn byte_size(bytes: u64) -> String {
    let mut buffer = [0u16; 64];
    match unsafe {
        StrFormatByteSizeEx(
            bytes,
            SFBS_FLAGS_ROUND_TO_NEAREST_DISPLAYED_DIGIT,
            &mut buffer,
        )
    } {
        Ok(()) => until_nul(&buffer),
        Err(_) => format!("{bytes} bytes"),
    }
}

/// Whether the file at `path` reads as text.
pub fn is_text(path: &str) -> bool {
    let mut head = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(8192).read_to_end(&mut head))
        .is_ok()
        && decode(&head, true).is_some()
}

/// The lines of the text file at `path`, if it is one.
pub fn text(path: &str) -> Option<Vec<String>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(MOST_TEXT_BYTES)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.is_empty() {
        return None;
    }
    let cut = std::fs::metadata(path).is_ok_and(|m| m.len() > MOST_TEXT_BYTES);
    let text = decode(&bytes, cut)?;
    let mut lines: Vec<String> = text
        .split('\n')
        .take(MOST_LINES)
        .map(|line| {
            let line = line.trim_end_matches('\r').replace('\t', "    ");
            match line.char_indices().nth(LONGEST_LINE) {
                Some((at, _)) => format!("{}…", &line[..at]),
                None => line,
            }
        })
        .collect();
    if cut {
        lines.push("…".into());
    }
    Some(lines)
}

/// `bytes` as text: UTF-8, UTF-16 with its byte order mark, or Windows' own code page; none
/// if they hold what text doesn't. `cut` says they may end partway through a letter.
fn decode(bytes: &[u8], cut: bool) -> Option<String> {
    let text = if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        String::from_utf8_lossy(rest).into_owned()
    } else if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let units: Vec<u16> = rest
            .chunks_exact(2)
            .map(|p| u16::from_le_bytes([p[0], p[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let units: Vec<u16> = rest
            .chunks_exact(2)
            .map(|p| u16::from_be_bytes([p[0], p[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        if bytes.contains(&0) {
            return None;
        }
        match std::str::from_utf8(bytes) {
            Ok(text) => text.to_owned(),
            // Only the last letter, cut in two.
            Err(e) if cut && e.error_len().is_none() => {
                String::from_utf8_lossy(&bytes[..e.valid_up_to()]).into_owned()
            }
            Err(_) => code_page(bytes, CP_ACP)?,
        }
    };
    let odd = text
        .chars()
        .filter(|&c| c.is_control() && !matches!(c, '\n' | '\r' | '\t' | '\x0c' | '\x1b'))
        .count();
    (odd * 100 <= text.chars().count()).then_some(text)
}

/// `bytes` read in the code page `page`: `CP_ACP` is Windows' own for the language it's set to.
pub fn code_page(bytes: &[u8], page: u32) -> Option<String> {
    let flags = MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0);
    let len = unsafe { MultiByteToWideChar(page, flags, bytes, None) };
    if len <= 0 {
        return None;
    }
    let mut wide = vec![0u16; len as usize];
    unsafe { MultiByteToWideChar(page, flags, bytes, Some(&mut wide)) };
    Some(String::from_utf16_lossy(&wide))
}

/// Whether the file at `path` came from the internet, as Windows marks downloads.
pub fn downloaded(path: &str) -> bool {
    std::fs::read_to_string(format!("{path}:Zone.Identifier")).is_ok_and(|mark| {
        mark.lines()
            .any(|line| matches!(line.trim(), "ZoneId=3" | "ZoneId=4"))
    })
}

/// The kind, size and date of the file or folder at `path`.
pub fn info(path: &str) -> Info {
    let mut info = Info {
        kind: kind(path),
        details: Vec::new(),
    };
    let Ok(meta) = std::fs::metadata(path) else {
        return info;
    };
    if meta.is_dir() {
        if let Ok(entries) = std::fs::read_dir(path) {
            let count = entries.take(100_000).count();
            info.details.push(match count {
                1 => "1 item".into(),
                n => format!("{n} items"),
            });
        }
    } else {
        info.details.push(byte_size(meta.len()));
    }
    if let Ok(modified) = meta.modified() {
        info.details.push(format!("Modified {}", date(modified)));
    }
    info
}

/// Windows' name for what the file at `path` is, such as "Compressed (zipped) Folder".
fn kind(path: &str) -> String {
    let mut file = SHFILEINFOW::default();
    let wide = HSTRING::from(path);
    let found = unsafe {
        SHGetFileInfoW(
            &wide,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut file),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_TYPENAME,
        )
    };
    if found != 0 && file.szTypeName[0] != 0 {
        return until_nul(&file.szTypeName);
    }
    // A file that can't be opened still has its type's name.
    let found = unsafe {
        SHGetFileInfoW(
            &wide,
            FILE_FLAGS_AND_ATTRIBUTES(0x80),
            Some(&mut file),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_TYPENAME | SHGFI_USEFILEATTRIBUTES,
        )
    };
    if found != 0 {
        until_nul(&file.szTypeName)
    } else {
        String::new()
    }
}

/// `time` as Windows writes a date and time in the language it's set to.
fn date(time: std::time::SystemTime) -> String {
    // Windows counts 100 ns steps from 1601; Rust seconds from 1970.
    const FROM_1601: u64 = 11_644_473_600;
    let since = time
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let ticks = (since.as_secs() + FROM_1601) * 10_000_000 + since.subsec_nanos() as u64 / 100;
    let file_time = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    // FDTF_SHORTTIME | FDTF_LONGDATE | FDTF_RELATIVE: "Today, 4:20 PM" as macOS says it.
    let mut flags = 0x1u32 | 0x4 | 0x10;
    let mut buffer = [0u16; 128];
    let len = unsafe { SHFormatDateTimeW(&file_time, Some(&mut flags), &mut buffer) };
    if len > 0 {
        // Windows marks the reading direction with invisible letters.
        until_nul(&buffer)
            .chars()
            .filter(|c| !matches!(c, '\u{200E}' | '\u{200F}'))
            .collect()
    } else {
        String::new()
    }
}

fn until_nul(wide: &[u16]) -> String {
    let len = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
    String::from_utf16_lossy(&wide[..len])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gif_claiming_a_huge_screen_is_not_opened() {
        assert!(gif_fits(1920, 1080));
        assert!(gif_fits(4096, 4096));
        assert!(!gif_fits(65535, 65535));
        assert!(!gif_fits(65535, 5000));
    }

    #[test]
    fn text_is_told_from_binary() {
        assert_eq!(
            decode(b"fn main() {}\n", false).as_deref(),
            Some("fn main() {}\n")
        );
        assert!(decode(b"MZ\x90\x00\x03\x00", false).is_none(), "a program");
        assert!(
            decode(b"\x01\x02\x03\x04abc", false).is_none(),
            "control bytes"
        );
        let utf16: Vec<u8> = [0xFF, 0xFE, b'h', 0, b'i', 0].into();
        assert_eq!(decode(&utf16, false).as_deref(), Some("hi"));
        // "é" cut in half at the end of what was read.
        assert_eq!(decode(b"caf\xC3", true).as_deref(), Some("caf"));
    }

    #[test]
    fn halving_averages_four_pixels() {
        let mut picture = Pixmap::new(128, 128).unwrap();
        picture.fill(tiny_skia::Color::from_rgba8(200, 100, 0, 255));
        let half = halve(&picture).unwrap();
        assert_eq!((half.width(), half.height()), (64, 64));
        assert_eq!(&half.data()[0..4], &[200, 100, 0, 255]);
        assert!(halve(&half).is_none(), "small enough");
    }

    #[test]
    fn a_frame_offers_the_smallest_size_big_enough() {
        let frame = Frame::new(Pixmap::new(1024, 512).unwrap(), 0);
        assert_eq!(frame.sizes.len(), 4);
        assert_eq!(frame.at_least(300.0).width(), 512);
        assert_eq!(frame.at_least(2000.0).width(), 1024);
    }

    #[test]
    fn a_zip_name_without_the_utf8_flag_is_in_the_dos_code_page() {
        // "αβγ.txt" in code page 737, the Greek one.
        let greek = [0x98, 0x99, 0x9A, b'.', b't', b'x', b't'];
        assert_eq!(zip_name(&greek, 0, 737).as_deref(), Some("αβγ.txt"));
        assert_eq!(
            zip_name("é.txt".as_bytes(), 0, 737).as_deref(),
            Some("é.txt")
        );
    }

    #[test]
    fn a_zip_lists_what_it_holds() {
        // Only the table at the end is read: two entries, then the end record.
        let mut zip = vec![0u8; 10];
        let offset = zip.len() as u32;
        let entry = |name: &str, size: u32, flags: u16| {
            let mut e = vec![0x50, 0x4B, 0x01, 0x02];
            e.extend([0; 4]);
            e.extend(flags.to_le_bytes());
            e.extend([0; 14]);
            e.extend(size.to_le_bytes());
            e.extend((name.len() as u16).to_le_bytes());
            e.extend([0; 16]);
            e.extend(name.as_bytes());
            e
        };
        let mut table = entry("docs/", 0, 0);
        table.extend(entry("docs/καλημέρα.txt", 1500, 0x800));
        zip.extend(&table);
        zip.extend([0x50, 0x4B, 0x05, 0x06, 0, 0, 0, 0, 2, 0, 2, 0]);
        zip.extend((table.len() as u32).to_le_bytes());
        zip.extend(offset.to_le_bytes());
        zip.extend([0, 0]);
        let path = std::env::temp_dir().join("limani-test.zip");
        std::fs::write(&path, zip).unwrap();
        let entries = zip_entries(path.to_str().unwrap()).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(
            entries,
            [("docs/".into(), 0), ("docs/καλημέρα.txt".into(), 1500)]
        );
    }

    #[test]
    #[ignore = "reads the file given in LIMANI_FILE"]
    fn probe_file() {
        let _ = unsafe {
            windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            )
        };
        let path = std::env::var("LIMANI_FILE").unwrap();
        let started = std::time::Instant::now();
        match load(&path) {
            Loaded::Picture(frames) => {
                let first = &frames[0].sizes[0];
                println!(
                    "picture {}x{}, {} frames",
                    first.width(),
                    first.height(),
                    frames.len()
                );
                first.save_png("quicklook-picture.png").unwrap();
            }
            Loaded::Text(lines) => println!(
                "text, {} lines: {:?}",
                lines.len(),
                &lines[..lines.len().min(3)]
            ),
            Loaded::Info(info) => println!("info: {} {:?}", info.kind, info.details),
            Loaded::Pages(_) => {}
        }
        println!("in {:?}", started.elapsed());
    }
}
