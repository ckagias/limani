//! Quick Look, as on macOS: Space in File Explorer's file list previews the selected file in a
//! window of its own, and Space or Esc closes it. File Explorer keeps the keyboard, so the
//! arrow keys still move through the files and the preview follows the selection.
//!
//! The preview is Windows' own preview handler for the file, the one File Explorer's preview
//! pane uses (Office files, audio and video, fonts...), run apart from the Dock (see
//! `quicklook_host`). For files with none, Limani draws what it can itself (see
//! `quicklook_load`): PDFs, pictures (GIFs move), SVGs, text and what's in a zip; anything
//! else shows its icon with its kind, size and date, as on macOS.
//!
//! The window is drawn by Limani edge to edge, with rounded corners and a slim strip on top that
//! holds the file's name; a close button shows in it only while the pointer is over the window.
//! It opens at a size that suits what it shows (a picture at its own proportions, a page's
//! height, a small card for a file with nothing to preview), centred on the screen, until the
//! user sizes it themselves. Dragging the strip moves it, double-clicking it goes full screen.

use std::cell::RefCell;

use tiny_skia::{Color, Pixmap, PixmapPaint, Transform};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWM_WINDOW_CORNER_PREFERENCE, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, DIB_RGB_COLORS, EndPaint, InvalidateRect,
    PAINTSTRUCT, ScreenToClient, SetDIBitsToDevice,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, IServiceProvider};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::Shell::{
    IFolderView2, IShellBrowser, IShellItem, IShellWindows, SID_STopLevelBrowser,
    SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_FILESYSPATH, SIGDN_NORMALDISPLAY, ShellWindows,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GA_ROOT, GUI_INMENUMODE, GUITHREADINFO,
    GetAncestor, GetClassNameW, GetClientRect, GetForegroundWindow, GetGUIThreadInfo, GetParent,
    GetWindowThreadProcessId, HWND_TOPMOST, IsWindow, SW_SHOWNOACTIVATE, SWP_NOACTIVATE,
    SetWindowPos, SetWindowTextW, ShowWindow, WM_CLOSE, WM_ERASEBKGND, WM_MOUSEWHEEL, WM_PAINT,
    WM_SIZE, WM_TIMER, WS_CAPTION, WS_CLIPCHILDREN, WS_EX_NOACTIVATE, WS_EX_TOPMOST,
    WS_MAXIMIZEBOX, WS_THICKFRAME,
};
use windows::Win32::UI::WindowsAndMessaging::{
    HTCAPTION, HTCLIENT, IsZoomed, MINMAXINFO, WM_GETMINMAXINFO, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_NCACTIVATE, WM_NCCALCSIZE, WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_NCMOUSEMOVE,
};
use windows::core::{GUID, HSTRING, Interface, w};

use crate::quicklook_load::{Frame, Info, Loaded};
use crate::traffic;

/// Follows the selection and the front window this often.
const FOLLOW_TIMER: usize = 1;
const FOLLOW_MS: u32 = 250;
/// The background, as macOS's Quick Look: dark, or nearly white in light.
pub fn background() -> (u8, u8, u8) {
    crate::theme::pick((30, 30, 32), (246, 246, 248))
}
/// Posted when what's shown of a file without a preview handler is ready.
const WM_LOADED: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 1;
/// Moves a GIF on to its next frame.
const ANIMATE_TIMER: usize = 2;
/// A text file's letters and the space round them, at 100%.
const TEXT_SIZE: f32 = 13.0;
const TEXT_PAD: f32 = 14.0;
/// The largest an icon is drawn on the details shown of a file, at 100%.
const ICON: f32 = 256.0;
/// The most pages of a PDF that can be scrolled through. Only the pages in view, and one
/// either side, are ever drawn at a time: a page is several megabytes of pixels.
/// draws each page at its own width, which adds up quickly.
const MOST_PAGES: u32 = 400;
/// Space around and between a PDF's pages, in pixels.
const PAGE_GAP: f32 = 12.0;
/// The title strip's height, at 100%.
const BAR: f32 = 34.0;
/// The margin left around the preview at the sides and bottom, at 100%, where the pointer
/// can still reach the window's edges to resize it.
const MARGIN: f32 = 6.0;
/// The close button's centre from the window's top left corner, and its radius, at 100%.
const CLOSE: (f32, f32, f32) = (18.0, BAR / 2.0, 9.0);
/// The smallest the window can be made, at 100%.
const MIN_SIZE: (f32, f32) = (320.0, 240.0);
/// Sent when the pointer leaves, once asked for with `TrackMouseEvent`; and the same for the
/// part Windows treats as the frame, here the title strip.
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_NCMOUSELEAVE: u32 = 0x02A2;
/// Sent while the user drags the window's edges, and not when Limani sizes it.
const WM_SIZING: u32 = 0x0214;
const WM_MOVING: u32 = 0x0216;
/// Posted by the preview handler's thread once a handler draws the file.
pub const WM_HANDLED: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 3;

/// What's shown of files without a preview handler, by the key of the item each is of, until
/// the window takes it. A file picked and then another before the first is ready has both
/// ready here, so one finishing late never writes over one the window hasn't taken yet.
static LOADED: std::sync::Mutex<Vec<(String, Loaded)>> = std::sync::Mutex::new(Vec::new());

/// The key of the file shown, so a load that finishes for another is let go at once, not kept
/// among the newest where it could crowd out the one that is shown.
static SHOWN_KEY: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// How many results wait to be taken: the newest two, as a file picked, and then another, is
/// what can be in flight. A PDF's pages are big, so more must not pile up.
const MOST_WAITING: usize = 2;

/// Drops the oldest of `results` until no more than `most` are left.
fn keep_newest<T>(results: &mut Vec<T>, most: usize) {
    let extra = results.len().saturating_sub(most);
    results.drain(..extra);
}

/// The result for `key` among `results`, which are all taken: the newest if there are several,
/// and none if the file shown has moved on.
fn result_for<T>(results: Vec<(String, T)>, key: &str) -> Option<T> {
    results
        .into_iter()
        .rev()
        .find_map(|(k, result)| (k == key).then_some(result))
}

/// Works out what to show of the file at `path` on a thread of its own, a PDF's pages `width`
/// pixels wide, and tells `hwnd` once it's ready. `refused` says the file's preview handler
/// wouldn't show it.
pub fn load(path: String, key: String, width: u32, hwnd: HWND, refused: bool) {
    let notify = hwnd.0 as usize;
    std::thread::spawn(move || {
        let _ = unsafe {
            windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            )
        };
        let pdf = path.to_lowercase().ends_with(".pdf");
        let mut loaded = match pdf.then(|| open_pdf(&path, width)) {
            Some(Some(pdf)) if !pdf.sizes.is_empty() => Loaded::Pages(pdf),
            Some(_) => Loaded::Info(crate::quicklook_load::info(&path)),
            None => crate::quicklook_load::load(&path),
        };
        // Office won't preview a file downloaded from the internet, nor will File Explorer.
        if let Loaded::Info(info) = &mut loaded
            && refused
            && crate::quicklook_load::downloaded(&path)
        {
            info.details
                .push("Downloaded from the internet, so Windows won't preview it".into());
        }
        let current = SHOWN_KEY.lock().is_ok_and(|shown| *shown == key);
        if current && let Ok(mut results) = LOADED.lock() {
            results.push((key.clone(), loaded));
            keep_newest(&mut results, MOST_WAITING);
        }
        let told = unsafe {
            windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                Some(HWND(notify as *mut _)),
                WM_LOADED,
                WPARAM(0),
                LPARAM(0),
            )
        };
        // The window is gone: nobody will take what was loaded for it. What waits for
        // another window, one opened since, stays.
        if told.is_err()
            && let Ok(mut results) = LOADED.lock()
        {
            results.retain(|(of, _)| *of != key);
        }
    });
}

/// A PDF opened, with how big each page comes out drawn `width` pixels wide. The pages
/// themselves are drawn as they come into view, by a helper that ends with the preview.
pub struct Pdf {
    session: std::sync::Arc<crate::pdf_helper::Session>,
    /// Each page's size in pixels, as it is drawn.
    sizes: Vec<(u32, u32)>,
}

impl Drop for Pdf {
    fn drop(&mut self) {
        // Even while a page is being drawn: nothing is waited for.
        self.session.stop();
    }
}

fn open_pdf(path: &str, width: u32) -> Option<Pdf> {
    let (session, sizes) = crate::pdf_helper::open(path, width)?;
    Some(Pdf { session, sizes })
}

/// The PDF at `path`, opened. Only the helper that draws pages does this.
pub fn open_document(path: &str) -> windows::core::Result<windows::Data::Pdf::PdfDocument> {
    use windows::Data::Pdf::PdfDocument;
    use windows::Storage::StorageFile;
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path))?.join()?;
    PdfDocument::LoadFromFileAsync(&file)?.join()
}

/// How big each page of `document` is, in pixels, drawn `width` across.
pub fn page_sizes(
    document: &windows::Data::Pdf::PdfDocument,
    width: u32,
) -> windows::core::Result<Vec<(u32, u32)>> {
    let mut sizes = Vec::new();
    for index in 0..document.PageCount()?.min(MOST_PAGES) {
        let size = document.GetPage(index)?.Size()?;
        let (w, h) = (size.Width.max(1.0), size.Height.max(1.0));
        let across = page_width(width, w, h);
        sizes.push((across, (across as f32 * h / w).round().max(1.0) as u32));
    }
    Ok(sizes)
}

/// The most pixels a page is drawn with: only a very long page, a receipt or a saved web page,
/// is drawn narrower than asked, so it doesn't take hundreds of megabytes.
const PAGE_MOST_PIXELS: f32 = 6_000_000.0;

/// How many pixels across a page `w` by `h` is drawn when asked for `width`.
fn page_width(width: u32, w: f32, h: f32) -> u32 {
    (PAGE_MOST_PIXELS * w / h)
        .sqrt()
        .min(width as f32)
        .round()
        .max(1.0) as u32
}

/// Page `index` drawn by Windows' own PDF renderer, `width` pixels across.
pub fn render_page(
    document: &windows::Data::Pdf::PdfDocument,
    index: u32,
    width: u32,
) -> windows::core::Result<Pixmap> {
    use windows::Data::Pdf::PdfPageRenderOptions;
    use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};
    // Windows' BMP encoder: a format simple enough to read here.
    const BMP: GUID = GUID::from_u128(0x69be8bb4_d66d_47c8_865a_ed1589433782);
    let page = document.GetPage(index)?;
    let size = page.Size()?;
    let options = PdfPageRenderOptions::new()?;
    options.SetDestinationWidth(page_width(width, size.Width.max(1.0), size.Height.max(1.0)))?;
    options.SetBitmapEncoderId(BMP)?;
    let stream = InMemoryRandomAccessStream::new()?;
    page.RenderWithOptionsToStreamAsync(&stream, &options)?
        .join()?;
    let size = stream.Size()? as u32;
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
    reader.LoadAsync(size)?.join()?;
    let mut bytes = vec![0u8; size as usize];
    reader.ReadBytes(&mut bytes)?;
    read_bmp(&bytes).ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))
}

/// A 24- or 32-bit BMP file's picture, made opaque.
fn read_bmp(bytes: &[u8]) -> Option<Pixmap> {
    let u32_at = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    let offset = u32_at(10)? as usize;
    let width = u32_at(18)? as i32;
    let height = u32_at(22)? as i32;
    let bits = u16::from_le_bytes(bytes.get(28..30)?.try_into().ok()?);
    if width <= 0 || height == 0 || !(bits == 24 || bits == 32) {
        return None;
    }
    let (w, h) = (width as usize, height.unsigned_abs() as usize);
    let step = bits as usize / 8;
    let row = (w * step).div_ceil(4) * 4;
    let mut pixmap = Pixmap::new(w as u32, h as u32)?;
    let data = pixmap.data_mut();
    for y in 0..h {
        // Rows run bottom to top unless the height is negative.
        let source = if height > 0 { h - 1 - y } else { y };
        let line = bytes.get(offset + source * row..offset + source * row + w * step)?;
        for x in 0..w {
            let (b, g, r) = (line[x * step], line[x * step + 1], line[x * step + 2]);
            data[(y * w + x) * 4..(y * w + x) * 4 + 4].copy_from_slice(&[r, g, b, 255]);
        }
    }
    Some(pixmap)
}

/// How a page `drawn` pixels across is scaled to fill the window's width, less the gaps.
fn page_scale(drawn: u32, width: f32) -> f32 {
    (width - 2.0 * PAGE_GAP).max(1.0) / drawn.max(1) as f32
}

/// Where each page sits in a window `width` pixels wide, with the pages' top and height, and
/// the height of them all stacked.
fn page_places(sizes: &[(u32, u32)], width: f32) -> (Vec<(f32, f32)>, f32) {
    let mut top = PAGE_GAP;
    let places = sizes
        .iter()
        .map(|&(w, h)| {
            let height = h as f32 * page_scale(w, width);
            let place = (top, height);
            top += height + PAGE_GAP;
            place
        })
        .collect();
    (places, top)
}

/// The pages of `places` that show in a window `height` tall scrolled by `scroll`, as a range
/// of their numbers; empty when none do.
fn pages_in_view(places: &[(f32, f32)], height: f32, scroll: f32) -> std::ops::Range<usize> {
    let seen = |&(top, h): &(f32, f32)| top + h > scroll && top < scroll + height;
    let Some(first) = places.iter().position(seen) else {
        return 0..0;
    };
    let last = places.iter().rposition(seen).unwrap_or(first);
    first..last + 1
}

/// What of a PDF is held: each page, drawn only while it's in view or beside what is.
struct PdfView {
    pdf: Pdf,
    pages: Vec<Page>,
}

enum Page {
    /// Not drawn.
    Empty,
    /// Being drawn on a thread of its own.
    Busy,
    Ready(Pixmap),
    /// Windows couldn't draw it.
    Failed,
}

impl PdfView {
    fn new(pdf: Pdf) -> Self {
        let pages = pdf.sizes.iter().map(|_| Page::Empty).collect();
        PdfView { pdf, pages }
    }
}

/// Draws the pages down the canvas, scrolled by `scroll`; a page not drawn yet shows blank.
fn draw_pages(canvas: &mut Pixmap, view: &PdfView, scroll: f32) {
    let width = canvas.width() as f32;
    let (places, _) = page_places(&view.pdf.sizes, width);
    let seen = pages_in_view(&places, canvas.height() as f32, scroll);
    for index in seen {
        let (top, height) = places[index];
        let top = top - scroll;
        match &view.pages[index] {
            Page::Ready(page) => {
                let scale = page_scale(page.width(), width);
                canvas.draw_pixmap(
                    0,
                    0,
                    page.as_ref(),
                    &PixmapPaint {
                        quality: tiny_skia::FilterQuality::Bicubic,
                        ..PixmapPaint::default()
                    },
                    Transform::from_scale(scale, scale).post_translate(PAGE_GAP, top),
                    None,
                );
            }
            _ => {
                let across = width - 2.0 * PAGE_GAP;
                if let Some(rect) = tiny_skia::Rect::from_xywh(PAGE_GAP, top, across, height) {
                    let mut paint = tiny_skia::Paint::default();
                    paint.set_color_rgba8(255, 255, 255, 255);
                    canvas.fill_rect(rect, &paint, Transform::identity(), None);
                }
            }
        }
    }
}

/// Drawn pages, by the key of the file each is of and its number, until the window takes
/// them; None for one Windows couldn't draw.
static DRAWN: std::sync::Mutex<Vec<(String, usize, Option<Pixmap>)>> =
    std::sync::Mutex::new(Vec::new());

const WM_PAGE: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 2;

/// Lets go of the pages of a PDF that are well out of view, and starts drawing the next one
/// in view or beside it, if none is being drawn already. `cw` and `ch` are the content's size.
fn draw_next_page(hwnd: HWND, cw: f32, ch: f32) {
    let job = with(|l| {
        let (key, scroll) = (l.key.clone(), l.scroll);
        let Shown::Pages(view) = &mut l.shown else {
            return None;
        };
        let (places, _) = page_places(&view.pdf.sizes, cw);
        let seen = pages_in_view(&places, ch, scroll);
        let near = seen.start.saturating_sub(1)..(seen.end + 1).min(places.len());
        for (index, page) in view.pages.iter_mut().enumerate() {
            if !near.contains(&index) && matches!(page, Page::Ready(_)) {
                *page = Page::Empty;
            }
        }
        if view.pages.iter().any(|page| matches!(page, Page::Busy)) {
            return None;
        }
        // The ones in view first.
        let next = seen
            .clone()
            .chain(near)
            .find(|&index| matches!(view.pages[index], Page::Empty))?;
        view.pages[next] = Page::Busy;
        Some((key, view.pdf.session.clone(), next))
    })
    .flatten();
    let Some((key, session, index)) = job else {
        return;
    };
    let notify = hwnd.0 as usize;
    std::thread::spawn(move || {
        let page = session.page(index);
        drop(session);
        if let Ok(mut drawn) = DRAWN.lock() {
            drawn.push((key.clone(), index, page));
        }
        let told = unsafe {
            windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                Some(HWND(notify as *mut _)),
                WM_PAGE,
                WPARAM(0),
                LPARAM(0),
            )
        };
        // The window is gone: nobody will take what was drawn for it.
        if told.is_err()
            && let Ok(mut drawn) = DRAWN.lock()
        {
            drawn.retain(|(of, at, _)| !(of == &key && *at == index));
        }
    });
}

/// Takes the pages drawn for the PDF that's shown.
fn pages_drawn(hwnd: HWND) {
    let drawn = DRAWN
        .lock()
        .ok()
        .map(|mut drawn| std::mem::take(&mut *drawn))
        .unwrap_or_default();
    with(|l| {
        let key = l.key.clone();
        let Shown::Pages(view) = &mut l.shown else {
            return;
        };
        for (of, index, page) in drawn {
            // As wide as this page was said to be: a long one is narrower than the others.
            let width = view.pdf.sizes.get(index).map(|size| size.0);
            if of != key {
                continue;
            }
            if let Some(slot) = view.pages.get_mut(index) {
                *slot = match page {
                    Some(page) if Some(page.width()) == width => Page::Ready(page),
                    _ => Page::Failed,
                };
            }
        }
    });
    unsafe {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

/// What Limani draws itself of a file Windows has no preview handler for.
enum Shown {
    /// Not ready yet, or a preview handler shows the file.
    Nothing,
    /// A PDF's pages, drawn by Windows' own PDF renderer, top to bottom.
    Pages(PdfView),
    /// A picture, and which of its frames is showing.
    Picture(Vec<Frame>, usize),
    Text(Vec<String>),
    /// The file's icon (or Windows' thumbnail of it) with its details.
    Info(Option<Pixmap>, Info),
}

struct Look {
    hwnd: HWND,
    /// The window a preview handler draws in, over the content area, so it can't cover the
    /// title bar whatever size it makes itself (Office's do). Shown only while one draws.
    pane: HWND,
    /// The File Explorer window (or desktop) whose selection is shown.
    explorer: HWND,
    view: IFolderView2,
    /// The shown item's full parsing name, to notice when the selection moves.
    key: String,
    /// The shown item, for its icon.
    item: Option<IShellItem>,
    /// What's drawn when there's no preview handler.
    shown: Shown,
    /// How far down the pages or text are scrolled, in pixels.
    scroll: f32,
    /// The file's name, shown in the title bar.
    title: String,
    /// The pointer is over the window, so the close button shows.
    inside: bool,
    /// The pointer is on the close button.
    over_close: bool,
    /// The close button is being pressed.
    pressed: bool,
    /// A preview handler may have drawn in `pane`: it is replaced before the next file, as Word
    /// only ends once the window it drew in is gone.
    pane_used: bool,
    /// Whether Windows will say when the pointer leaves the inside, and the title strip.
    tracking: bool,
    frame_tracking: bool,
    /// The user has sized the window: it stays that size from file to file.
    user_sized: bool,
    /// The middle of where the user last moved the window, which it keeps from then on.
    put: Option<(i32, i32)>,
    /// Where the window was before it went full screen, while it is.
    full: Option<RECT>,
}

thread_local! {
    static LOOK: RefCell<Option<Look>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Look) -> R) -> Option<R> {
    LOOK.with(|l| l.try_borrow_mut().ok()?.as_mut().map(f))
}

/// The window's display scale.
fn scale_of(hwnd: HWND) -> f32 {
    (unsafe { GetDpiForWindow(hwnd) }.max(96)) as f32 / 96.0
}

/// Where the preview goes: below the title bar, inside a thin margin.
fn content_rect(hwnd: HWND) -> RECT {
    let s = scale_of(hwnd);
    let mut client = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut client);
    }
    let margin = (MARGIN * s).round() as i32;
    RECT {
        left: margin,
        top: (BAR * s).round() as i32,
        right: (client.right - margin).max(margin + 1),
        bottom: (client.bottom - margin).max((BAR * s).round() as i32 + 1),
    }
}

/// What `(x, y)` in the window is to Windows: an edge that resizes it, the title strip that
/// drags it, or the inside.
fn hit_test(hwnd: HWND, x: f32, y: f32, resizable: bool) -> u32 {
    let s = scale_of(hwnd);
    let mut client = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut client);
    }
    if resizable
        && let Some(edge) = traffic::edge_at(x, y, client.right as f32, client.bottom as f32, s)
    {
        return edge;
    }
    if on_close(s, x, y) {
        HTCLIENT
    } else if y < BAR * s {
        HTCAPTION
    } else {
        HTCLIENT
    }
}

/// Whether `(x, y)` in the window is on the close button, a little generously.
fn on_close(s: f32, x: f32, y: f32) -> bool {
    let (cx, cy, r) = (CLOSE.0 * s, CLOSE.1 * s, (CLOSE.2 + 5.0) * s);
    (x - cx).hypot(y - cy) <= r
}

fn redraw(hwnd: HWND) {
    unsafe {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

fn class_of(hwnd: HWND) -> String {
    let mut buffer = [0u16; 64];
    let len = unsafe { GetClassNameW(hwnd, &mut buffer) };
    String::from_utf16_lossy(&buffer[..len.max(0) as usize])
}

/// The window with the keyboard focus in `front`'s thread, unless it's in a menu or has a
/// text caret.
fn focus_of(front: HWND) -> Option<HWND> {
    let thread = unsafe { GetWindowThreadProcessId(front, None) };
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetGUIThreadInfo(thread, &mut info) }.ok()?;
    let typing = !info.hwndCaret.is_invalid() || (info.flags & GUI_INMENUMODE).0 != 0;
    (!typing && !info.hwndFocus.is_invalid()).then_some(info.hwndFocus)
}

/// The window class of the window in front, for the keyboard hook to ask whose keys these are.
pub fn front_class() -> String {
    class_of(unsafe { GetForegroundWindow() })
}

/// Whether the keyboard is in File Explorer's (or the desktop's) list of files, and not in a
/// name being typed, the address bar or the search box: only then is Space Quick Look's.
/// Called from the keyboard hook, so it only asks a few quick questions.
pub fn file_list_focused() -> bool {
    let front = unsafe { GetForegroundWindow() };
    if !matches!(
        class_of(front).as_str(),
        "CabinetWClass" | "Progman" | "WorkerW"
    ) {
        return false;
    }
    let Some(focus) = focus_of(front) else {
        return false;
    };
    unsafe { GetParent(focus) }
        .is_ok_and(|parent| is_file_list(&class_of(focus), &class_of(parent)))
}

/// Whether a window of `class` in one of `parent` is a list of files: File Explorer draws its
/// own, and the desktop's is a plain list view.
fn is_file_list(class: &str, parent: &str) -> bool {
    matches!(class, "DirectUIHWND" | "SysListView32") && parent == "SHELLDLL_DefView"
}

/// Opens Quick Look on File Explorer's selection, or closes it.
pub fn toggle() {
    if LOOK.with_borrow(Option::is_some) {
        close();
        return;
    }
    let Some((explorer, view)) = front_view() else {
        return;
    };
    let Some(item) = selected(&view) else {
        return;
    };
    let Some(hwnd) = create(explorer) else {
        return;
    };
    let Some(pane) = create_pane(hwnd) else {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        return;
    };
    LOOK.with_borrow_mut(|l| {
        *l = Some(Look {
            hwnd,
            pane,
            explorer,
            view,
            key: String::new(),
            item: None,
            shown: Shown::Nothing,
            scroll: 0.0,
            title: String::new(),
            inside: false,
            over_close: false,
            pressed: false,
            tracking: false,
            frame_tracking: false,
            user_sized: false,
            put: None,
            pane_used: false,
            full: None,
        })
    });
    crate::hotkeys::set_quick_look_open(true);
    show(&item);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        crate::win::start_timer(hwnd, FOLLOW_TIMER, FOLLOW_MS);
    }
}

/// Closes Quick Look for good as Limani quits, and waits a moment for its preview handler to end.
pub fn shut_down() {
    if LOOK.with_borrow(Option::is_some) {
        close();
    }
    crate::quicklook_host::finish();
}

fn close() {
    crate::hotkeys::set_quick_look_open(false);
    // Loads still under way finish for a window that's gone.
    if let Ok(mut results) = LOADED.lock() {
        results.clear();
    }
    if let Ok(mut drawn) = DRAWN.lock() {
        drawn.clear();
    }
    if let Ok(mut shown) = SHOWN_KEY.lock() {
        shown.clear();
    }
    let Some(look) = LOOK.with_borrow_mut(Option::take) else {
        return;
    };
    unsafe {
        crate::win::stop_timer(look.hwnd, FOLLOW_TIMER);
        crate::quicklook_host::unload();
        let _ = DestroyWindow(look.hwnd);
    }
}

/// The front File Explorer window's file view: the tab with the keyboard, when it has tabs.
fn front_view() -> Option<(HWND, IFolderView2)> {
    let front = unsafe { GetForegroundWindow() };
    let tab = focus_of(front).and_then(|mut w| {
        // The tab holding the file list, if File Explorer has tabs.
        loop {
            if class_of(w) == "ShellTabWindowClass" {
                return Some(w);
            }
            w = unsafe { GetParent(w) }.ok()?;
        }
    });
    let desktop = matches!(class_of(front).as_str(), "Progman" | "WorkerW");
    unsafe {
        let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL).ok()?;
        let browsers: Vec<IShellBrowser> = if desktop {
            const CSIDL_DESKTOP: i32 = 0;
            const SWC_DESKTOP: i32 = 8;
            const SWFO_NEEDDISPATCH: i32 = 1;
            let mut hwnd = 0;
            let found = windows
                .FindWindowSW(
                    &VARIANT::from(CSIDL_DESKTOP),
                    &VARIANT::default(),
                    windows::Win32::UI::Shell::ShellWindowTypeConstants(SWC_DESKTOP),
                    &mut hwnd,
                    windows::Win32::UI::Shell::ShellWindowFindWindowOptions(SWFO_NEEDDISPATCH),
                )
                .ok()?;
            let provider: IServiceProvider = found.cast().ok()?;
            vec![provider.QueryService(&SID_STopLevelBrowser).ok()?]
        } else {
            let count = windows.Count().unwrap_or(0);
            let mut matching = Vec::new();
            for i in 0..count {
                let Ok(found) = windows.Item(&VARIANT::from(i)) else {
                    continue;
                };
                let Ok(provider) = found.cast::<IServiceProvider>() else {
                    continue;
                };
                let Ok(browser) = provider.QueryService::<IShellBrowser>(&SID_STopLevelBrowser)
                else {
                    continue;
                };
                let Ok(window) = browser.GetWindow() else {
                    continue;
                };
                if tab == Some(window) {
                    matching.insert(0, browser);
                } else if window == front || GetAncestor(window, GA_ROOT) == front {
                    matching.push(browser);
                }
            }
            matching
        };
        let view: IFolderView2 = browsers.first()?.QueryActiveShellView().ok()?.cast().ok()?;
        Some((front, view))
    }
}

/// The first selected item.
fn selected(view: &IFolderView2) -> Option<IShellItem> {
    unsafe { view.GetSelection(false).ok()?.GetItemAt(0).ok() }
}

fn name(item: &IShellItem, kind: windows::Win32::UI::Shell::SIGDN) -> Option<String> {
    unsafe {
        let name = item.GetDisplayName(kind).ok()?;
        let text = name.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(name.0 as *const _));
        text
    }
}

fn create(explorer: HWND) -> Option<HWND> {
    register_class();
    // Half the screen's width and most of its height, centred on File Explorer's screen.
    let work = crate::shell::screen_of(explorer).work;
    let (ww, wh) = (work.right - work.left, work.bottom - work.top);
    let (w, h) = ((ww as f32 * 0.5) as i32, (wh as f32 * 0.72) as i32);
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            w!("LimaniQuickLook"),
            w!("Quick Look"),
            // No system menu: over glass, Windows draws its buttons behind the title strip.
            WS_CAPTION | WS_THICKFRAME | WS_MAXIMIZEBOX | WS_CLIPCHILDREN,
            work.left + (ww - w) / 2,
            work.top + (wh - h) / 2,
            w,
            h,
            None,
            None,
            GetModuleHandleW(None).ok().map(Into::into),
            None,
        )
        .ok()?
    };
    unsafe {
        let dark = i32::from(crate::theme::dark());
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const dark).cast(),
            size_of::<i32>() as u32,
        );
        let round: DWM_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const round).cast(),
            size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
        );
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE
                | windows::Win32::UI::WindowsAndMessaging::SWP_NOMOVE
                | windows::Win32::UI::WindowsAndMessaging::SWP_NOSIZE,
        );
    }
    Some(hwnd)
}

/// Gives the next preview a new pane if a handler drew in the last one: destroying the window
/// it drew in is what lets an app like Word end (it stayed running when only unloaded).
fn renew_pane() {
    let Some((hwnd, old)) = with(|l| l.pane_used.then_some((l.hwnd, l.pane))).flatten() else {
        return;
    };
    // The handler is let go by the thread that runs it, asked for before the next file.
    crate::quicklook_host::unload();
    unsafe {
        let _ = DestroyWindow(old);
    }
    if let Some(pane) = create_pane(hwnd) {
        with(|l| {
            l.pane = pane;
            l.pane_used = false;
        });
    }
}

/// Shows `item`, letting the last preview go.
fn show(item: &IShellItem) {
    renew_pane();
    let key = name(item, SIGDN_DESKTOPABSOLUTEPARSING).unwrap_or_default();
    let Some((hwnd, pane)) = with(|l| {
        l.key = key.clone();
        if let Ok(mut shown) = SHOWN_KEY.lock() {
            shown.clone_from(&key);
        }
        l.item = Some(item.clone());
        l.shown = Shown::Nothing;
        l.scroll = 0.0;
        (l.hwnd, l.pane)
    }) else {
        return;
    };
    crate::win::stop_timer(hwnd, ANIMATE_TIMER);
    let title = name(item, SIGDN_NORMALDISPLAY).unwrap_or_default();
    unsafe {
        let _ = SetWindowTextW(hwnd, &HSTRING::from(title.as_str()));
    }
    with(|l| l.title = title);
    // A file goes to its preview handler, away from this thread; without one, what Limani
    // draws itself comes by `WM_LOADED`. An item that isn't a file (This PC, a library) shows
    // its icon at once.
    match name(item, SIGDN_FILESYSPATH) {
        Some(path) => {
            let width = widest_page(hwnd).clamp(600, 1600) as u32;
            // Whether a handler draws in the pane is only known later, and a slow one may start
            // after the next file is asked for: the pane is replaced whatever came of it.
            with(|l| l.pane_used = true);
            crate::quicklook_host::show(key, path, hwnd, pane, pane_rect(hwnd), width);
        }
        None => {
            crate::quicklook_host::unload();
            let icon = icon_of(item, hwnd);
            with(|l| l.shown = Shown::Info(icon, Info::default()));
            fit_window(hwnd, Want::Card);
        }
    }
    unsafe {
        let _ = InvalidateRect(Some(hwnd), None, true);
    }
}

/// The item's icon, or Windows' thumbnail of it, as big as the details show it.
fn icon_of(item: &IShellItem, hwnd: HWND) -> Option<Pixmap> {
    crate::icons::thumbnail(item, (ICON * scale_of(hwnd)).round().min(768.0) as u32)
}

/// Takes what was worked out of the shown file, if it's still the one shown.
fn loaded(hwnd: HWND) {
    let Some(results) = LOADED
        .lock()
        .ok()
        .map(|mut results| std::mem::take(&mut *results))
    else {
        return;
    };
    // Results for files no longer shown are let go here, their pictures with them.
    let Some(shown_key) = with(|l| l.key.clone()) else {
        return;
    };
    let Some(loaded) = result_for(results, &shown_key) else {
        return;
    };
    let Some(item) = with(|l| l.item.clone()).flatten() else {
        return;
    };
    let shown = match loaded {
        Loaded::Pages(pdf) => Shown::Pages(PdfView::new(pdf)),
        Loaded::Picture(frames) => {
            if frames.len() > 1 {
                crate::win::start_timer(hwnd, ANIMATE_TIMER, frames[0].delay_ms);
            }
            Shown::Picture(frames, 0)
        }
        Loaded::Text(lines) => Shown::Text(lines),
        Loaded::Info(info) => Shown::Info(icon_of(&item, hwnd), info),
    };
    let want = want_of(&shown);
    with(|l| l.shown = shown);
    fit_window(hwnd, want);
    redraw(hwnd);
}

/// What the window is sized for.
enum Want {
    /// A picture of this many pixels across and down.
    Picture(f32, f32),
    /// A PDF whose first page is this much wider than tall.
    Page(f32),
    Text,
    /// A file's details, in a small card.
    Card,
    /// A document a preview handler draws, or one still loading.
    Document,
}

fn want_of(shown: &Shown) -> Want {
    match shown {
        Shown::Picture(frames, _) => {
            let full = &frames[0].sizes[0];
            let up = frames[0].upscale;
            Want::Picture(full.width() as f32 * up, full.height() as f32 * up)
        }
        Shown::Pages(view) => {
            let (w, h) = view.pdf.sizes.first().copied().unwrap_or((1, 1));
            Want::Page(w as f32 / h.max(1) as f32)
        }
        Shown::Text(_) => Want::Text,
        Shown::Info(..) => Want::Card,
        Shown::Nothing => Want::Document,
    }
}

/// The widest a PDF's page may show: what the window can grow to when it is fitted to the
/// file, or what it is now once the user has sized it or made it full screen.
fn widest_page(hwnd: HWND) -> i32 {
    let area = content_rect(hwnd);
    let now = area.right - area.left;
    match with(|l| (l.explorer, l.user_sized || l.full.is_some())) {
        Some((explorer, false)) => {
            let work = crate::shell::screen_of(explorer).work;
            now.max(((work.right - work.left) as f32 * 0.92) as i32)
        }
        _ => now,
    }
}

/// The top left of a window `w` by `h`: in the middle of `work`, or with `put`, centred there
/// as far as it stays on the screen.
fn origin(work: RECT, (w, h): (i32, i32), put: Option<(i32, i32)>) -> (i32, i32) {
    match put {
        None => (
            work.left + (work.right - work.left - w) / 2,
            work.top + (work.bottom - work.top - h) / 2,
        ),
        Some((x, y)) => (
            (x - w / 2).min(work.right - w).max(work.left),
            (y - h / 2).min(work.bottom - h).max(work.top),
        ),
    }
}

/// Sizes the window to suit what it shows and centres it on File Explorer's screen, or where
/// the user moved it, unless the user has sized it, or it is full screen.
fn fit_window(hwnd: HWND, want: Want) {
    let Some((explorer, put, locked)) =
        with(|l| (l.explorer, l.put, l.user_sized || l.full.is_some()))
    else {
        return;
    };
    if locked || unsafe { IsZoomed(hwnd) }.as_bool() {
        return;
    }
    let s = scale_of(hwnd);
    // A window that was moved may be on another screen than File Explorer.
    let work = crate::shell::screen_of(if put.is_some() { hwnd } else { explorer }).work;
    let (ww, wh) = (
        (work.right - work.left) as f32,
        (work.bottom - work.top) as f32,
    );
    let margin = (MARGIN * s).round();
    let (bar, widest, tallest) = ((BAR * s).round(), ww * 0.92, wh * 0.92);
    let (w, h) = match want {
        Want::Picture(iw, ih) => {
            let room = (ww * 0.8 - 2.0 * margin, wh * 0.85 - bar - margin);
            let fit = (room.0 / iw.max(1.0)).min(room.1 / ih.max(1.0)).min(1.0);
            (iw * fit + 2.0 * margin, ih * fit + bar + margin)
        }
        Want::Page(aspect) => {
            let h = wh * 0.88;
            let page = (h - bar - margin) * aspect;
            (page + 2.0 * (PAGE_GAP * s + margin), h)
        }
        Want::Text => ((ww * 0.42).max(560.0 * s), wh * 0.72),
        Want::Card => (440.0 * s, 400.0 * s),
        Want::Document => (ww * 0.55, wh * 0.78),
    };
    let (w, h) = (
        w.clamp(MIN_SIZE.0 * s, widest.max(MIN_SIZE.0 * s)).round() as i32,
        h.clamp(MIN_SIZE.1 * s, tallest.max(MIN_SIZE.1 * s)).round() as i32,
    );
    let (x, y) = origin(work, (w, h), put);
    let mut now = RECT::default();
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd, &mut now);
    }
    if (
        now.left,
        now.top,
        now.right - now.left,
        now.bottom - now.top,
    ) == (x, y, w, h)
    {
        return;
    }
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            None,
            x,
            y,
            w,
            h,
            SWP_NOACTIVATE | windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER,
        );
    }
}

/// Moves a GIF on to its next frame.
fn animate(hwnd: HWND) {
    let delay = with(|l| match &mut l.shown {
        Shown::Picture(frames, at) if frames.len() > 1 => {
            *at = (*at + 1) % frames.len();
            Some(frames[*at].delay_ms)
        }
        _ => None,
    })
    .flatten();
    match delay {
        Some(delay) => {
            crate::win::start_timer(hwnd, ANIMATE_TIMER, delay);
            redraw(hwnd);
        }
        None => crate::win::stop_timer(hwnd, ANIMATE_TIMER),
    }
}

/// The text's line height, in pixels.
fn line_height(s: f32) -> f32 {
    (TEXT_SIZE * s * 1.45).ceil()
}

/// How tall what's shown is, scrolled through a window `width` pixels wide.
fn content_height(shown: &Shown, width: f32, s: f32) -> f32 {
    match shown {
        Shown::Pages(view) => page_places(&view.pdf.sizes, width).1,
        Shown::Text(lines) => {
            let columns = columns(width, s);
            let rows: usize = lines.iter().map(|line| wrap(line, columns).count()).sum();
            rows as f32 * line_height(s) + 2.0 * TEXT_PAD * s
        }
        _ => 0.0,
    }
}

/// Follows File Explorer: the preview changes with the selection, and goes when File
/// Explorer goes, leaves the front, or nothing is selected.
fn follow() {
    let Some((hwnd, explorer, view, key)) =
        with(|l| (l.hwnd, l.explorer, l.view.clone(), l.key.clone()))
    else {
        return;
    };
    let front = unsafe { GetForegroundWindow() };
    let in_front = front == explorer
        || front == hwnd
        || unsafe { GetAncestor(front, GA_ROOT) } == hwnd
        || unsafe { GetWindowThreadProcessId(front, None) }
            == unsafe { GetWindowThreadProcessId(hwnd, None) };
    if !unsafe { IsWindow(Some(explorer)) }.as_bool() || !in_front {
        close();
        return;
    }
    match selected(&view) {
        None => close(),
        Some(item) => {
            if name(&item, SIGDN_DESKTOPABSOLUTEPARSING).unwrap_or_default() != key {
                show(&item);
            }
        }
    }
}

/// Draws a picture fitted inside the canvas, never enlarged past its own size.
fn draw_picture(canvas: &mut Pixmap, frame: &Frame) {
    let (cw, ch) = (canvas.width() as f32, canvas.height() as f32);
    let full = &frame.sizes[0];
    let (fw, fh) = (
        full.width() as f32 * frame.upscale,
        full.height() as f32 * frame.upscale,
    );
    let fit = (cw / fw).min(ch / fh).min(1.0);
    let (pw, ph) = (fw * fit, fh * fit);
    let picture = frame.at_least(pw);
    let scale = pw / picture.width() as f32;
    canvas.draw_pixmap(
        0,
        0,
        picture.as_ref(),
        &PixmapPaint {
            quality: if scale == 1.0 {
                tiny_skia::FilterQuality::Nearest
            } else {
                tiny_skia::FilterQuality::Bicubic
            },
            ..PixmapPaint::default()
        },
        Transform::from_scale(scale, scale).post_translate((cw - pw) / 2.0, (ch - ph) / 2.0),
        None,
    );
}

/// Draws the lines of a text file down the canvas, scrolled by `scroll`.
fn draw_text(canvas: &mut Pixmap, lines: &[String], scroll: f32, s: f32) {
    let style = text_style(s);
    let (pad, step) = (TEXT_PAD * s, line_height(s));
    let room = (canvas.width() as f32 - 2.0 * pad).max(1.0) as u32;
    let columns = columns(canvas.width() as f32, s);
    let mut y = pad - scroll;
    for row in lines.iter().flat_map(|line| wrap(line, columns)) {
        if y > canvas.height() as f32 {
            break;
        }
        if y + step > 0.0
            && !row.is_empty()
            && let Some((glyphs, _)) = crate::text::render_mono(row, &style, room)
        {
            crate::render::blit_text(canvas, &glyphs, pad, y, 0.9);
        }
        y += step;
    }
}

fn text_style(s: f32) -> crate::text::Style {
    crate::text::Style {
        size: TEXT_SIZE * s,
        bold: false,
    }
}

/// How many letters of the text's font fit across a window `width` pixels wide.
fn columns(width: f32, s: f32) -> usize {
    let hundred = "0".repeat(100);
    let letter = crate::text::render_mono(&hundred, &text_style(s), 10_000)
        .map_or(TEXT_SIZE * s * 0.55, |(_, used)| used as f32 / 100.0);
    let room = width - 2.0 * TEXT_PAD * s - 2.0;
    (room / letter.max(1.0)).max(1.0) as usize
}

/// `line` in rows of at most `columns` letters, broken after a space where there is one. A
/// wide letter, as in Chinese, takes two.
fn wrap(line: &str, columns: usize) -> impl Iterator<Item = &str> {
    let mut rest = Some(line);
    std::iter::from_fn(move || {
        let line = rest?;
        let (mut width, mut after_space) = (0, None);
        for (at, c) in line.char_indices() {
            width += if is_wide(c) { 2 } else { 1 };
            if width > columns && at > 0 {
                // A space that doesn't fit is the break itself.
                let (end, next) = match after_space {
                    _ if c == ' ' => (at, at + 1),
                    Some(space) => (space, space),
                    None => (at, at),
                };
                rest = (next < line.len()).then(|| &line[next..]);
                return Some(&line[..end]);
            }
            // Not after the indentation alone, which would leave a row of nothing.
            if c == ' ' && !line[..at].trim().is_empty() {
                after_space = Some(at + 1);
            }
        }
        rest = None;
        Some(line)
    })
}

/// Whether `c` is drawn twice as wide as a Latin letter.
fn is_wide(c: char) -> bool {
    matches!(u32::from(c),
        0x1100..=0x115F
        | 0x2E80..=0xA4CF
        | 0xAC00..=0xD7A3
        | 0xF900..=0xFAFF
        | 0xFF00..=0xFF60
        | 0xFFE0..=0xFFE6
        | 0x1F300..=0x1FAFF
        | 0x20000..=0x3FFFD)
}

/// Draws what macOS shows of a file it can't preview: its icon, with its name, kind, size and
/// date below, all centred.
fn draw_info(canvas: &mut Pixmap, icon: Option<&Pixmap>, name: &str, info: &Info, s: f32) {
    let (cw, ch) = (canvas.width() as f32, canvas.height() as f32);
    let side = (ICON * s * 0.6).min(ch * 0.45).min(cw * 0.5);
    let gap = 18.0 * s;
    let room = (cw - 4.0 * TEXT_PAD * s).max(1.0) as u32;
    let title = crate::text::Style {
        size: 17.0 * s,
        bold: true,
    };
    let body = crate::text::Style {
        size: 12.5 * s,
        bold: false,
    };
    let mut lines = Vec::new();
    lines.extend(crate::text::render(name, &title, room).map(|l| (l, 0.95)));
    for detail in std::iter::once(&info.kind).chain(&info.details) {
        if !detail.is_empty() {
            lines.extend(crate::text::render(detail, &body, room).map(|l| (l, 0.6)));
        }
    }
    let space = 4.0 * s;
    let tall = lines
        .iter()
        .map(|((g, _), _)| g.height() as f32)
        .sum::<f32>()
        + space * lines.len().saturating_sub(1) as f32;
    let total = side + gap + tall;
    let top = ((ch - total) / 2.0).max(0.0);
    if let Some(icon) = icon {
        crate::render::draw_scaled(canvas, icon, (cw - side) / 2.0, top, side, 1.0);
    }
    let mut y = top + side + gap;
    for ((glyphs, used), opacity) in &lines {
        crate::render::blit_text(canvas, glyphs, (cw - *used as f32) / 2.0, y, *opacity);
        y += glyphs.height() as f32 + space;
    }
}

/// The close button: a round disc with a cross, darker under the pointer.
fn draw_close(canvas: &mut Pixmap, s: f32, hovered: bool, pressed: bool) {
    let (cx, cy, r) = (CLOSE.0 * s, CLOSE.1 * s, CLOSE.2 * s);
    let disc = match (pressed, hovered) {
        (true, _) => crate::theme::pick((120, 120, 126), (170, 170, 176)),
        (_, true) => crate::theme::pick((86, 86, 92), (196, 196, 202)),
        _ => crate::theme::pick((62, 62, 66), (216, 216, 220)),
    };
    crate::render::circle(
        canvas,
        cx,
        cy,
        r,
        Color::from_rgba8(disc.0, disc.1, disc.2, 255),
    );
    let arm = r * 0.36;
    let mut path = tiny_skia::PathBuilder::new();
    path.move_to(cx - arm, cy - arm);
    path.line_to(cx + arm, cy + arm);
    path.move_to(cx + arm, cy - arm);
    path.line_to(cx - arm, cy + arm);
    if let Some(path) = path.finish() {
        let mark = crate::theme::pick((235, 235, 240), (60, 60, 64));
        let mut paint = tiny_skia::Paint {
            anti_alias: true,
            ..tiny_skia::Paint::default()
        };
        paint.set_color(Color::from_rgba8(mark.0, mark.1, mark.2, 255));
        let stroke = tiny_skia::Stroke {
            width: 1.4 * s,
            line_cap: tiny_skia::LineCap::Round,
            ..tiny_skia::Stroke::default()
        };
        canvas.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

thread_local! {
    /// The window, and whether Windows' acrylic is behind it and for dark, as last set.
    static BACKDROP: std::cell::Cell<Option<(HWND, bool, bool)>> =
        const { std::cell::Cell::new(None) };
}

fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let dc = unsafe { BeginPaint(hwnd, &mut ps) };
    let mut client = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut client);
    }
    let s = scale_of(hwnd);
    let (w, h) = (client.right.max(1) as u32, client.bottom.max(1) as u32);
    let area = content_rect(hwnd);
    let (cw, ch) = (
        (area.right - area.left).max(1) as u32,
        (area.bottom - area.top).max(1) as u32,
    );
    if let Some(mut canvas) = Pixmap::new(w, h)
        && let Some(mut content) = Pixmap::new(cw, ch)
    {
        let (r, g, b) = background();
        draw_next_page(hwnd, cw as f32, ch as f32);
        // With glass, Windows' acrylic shows through the title bar and around a picture or a
        // file's details, as macOS's Quick Look is see-through; pages and text stay solid.
        let glass = crate::glass::on();
        if BACKDROP.get() != Some((hwnd, glass, crate::theme::dark())) {
            BACKDROP.set(Some((hwnd, glass, crate::theme::dark())));
            crate::glass::backdrop(hwnd, glass);
        }
        let see_through = glass
            && with(|l| matches!(l.shown, Shown::Picture(..) | Shown::Info(..))).unwrap_or(false);
        canvas.fill(Color::from_rgba8(r, g, b, if glass { 150 } else { 255 }));
        // See-through content leaves the window's own fill to show, not one over another.
        if !see_through {
            content.fill(Color::from_rgba8(r, g, b, 255));
        }
        // A wider or narrower window wraps its text anew, which may then end above where it
        // was scrolled to.
        with(|l| {
            if matches!(l.shown, Shown::Text(_)) {
                let (width, height) = (content.width() as f32, content.height() as f32);
                let most = (content_height(&l.shown, width, s) - height).max(0.0);
                l.scroll = l.scroll.min(most);
            }
        });
        let bar = with(|l| {
            match &l.shown {
                Shown::Nothing => {}
                Shown::Pages(view) => draw_pages(&mut content, view, l.scroll),
                Shown::Picture(frames, at) => draw_picture(&mut content, &frames[*at]),
                Shown::Text(lines) => draw_text(&mut content, lines, l.scroll, s),
                Shown::Info(icon, info) => {
                    draw_info(&mut content, icon.as_ref(), &l.title, info, s);
                }
            }
            (l.title.clone(), l.inside, l.over_close, l.pressed)
        });
        crate::render::blit(
            &mut canvas,
            &content,
            area.left as f32,
            area.top as f32,
            1.0,
        );
        let (title, inside, over_close, pressed) = bar.unwrap_or_default();
        // The title strip: the file's name in the middle, clear of the close button.
        let style = crate::text::Style {
            size: 12.5 * s,
            bold: true,
        };
        let clear = 2.0 * (CLOSE.0 + CLOSE.2 + 14.0) * s;
        let room = (w as f32 - clear).max(1.0) as u32;
        if let Some((glyphs, used)) = crate::text::render(&title, &style, room) {
            crate::render::blit_text(
                &mut canvas,
                &glyphs,
                ((w as f32 - used as f32) / 2.0).max(clear / 2.0),
                (BAR * s - glyphs.height() as f32) / 2.0,
                0.8,
            );
        }
        if inside {
            draw_close(&mut canvas, s, over_close, pressed);
        }
        let mut bits = canvas.data().to_vec();
        for pixel in bits.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            SetDIBitsToDevice(
                dc,
                0,
                0,
                w,
                h,
                0,
                0,
                0,
                h,
                bits.as_ptr().cast(),
                &info,
                DIB_RGB_COLORS,
            );
        }
    }
    unsafe {
        let _ = EndPaint(hwnd, &ps);
    }
}

/// The pointer moved over the window: the lights show their signs while it's on them.
fn track(hwnd: HWND, frame: bool) {
    let flags = if frame {
        TME_LEAVE | TME_NONCLIENT
    } else {
        TME_LEAVE
    };
    let mut request = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: flags,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    let _ = unsafe { TrackMouseEvent(&mut request) };
}

/// Notes whether the pointer is over the window and the close button, redrawing if that changed.
fn set_pointer(hwnd: HWND, inside: bool, over_close: bool) {
    let changed = with(|l| {
        let changed = l.inside != inside || l.over_close != over_close;
        l.inside = inside;
        l.over_close = over_close;
        changed
    });
    if changed == Some(true) {
        redraw(hwnd);
    }
}

fn point(lparam: LPARAM) -> (f32, f32) {
    (
        (lparam.0 & 0xFFFF) as u16 as i16 as f32,
        ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as f32,
    )
}

fn close_at(hwnd: HWND, lparam: LPARAM) -> bool {
    let (x, y) = point(lparam);
    on_close(scale_of(hwnd), x, y)
}

fn toggle_full_screen(hwnd: HWND) {
    let Some(saved) = with(|l| l.full.take()) else {
        return;
    };
    let full = traffic::full_screen(hwnd, saved);
    with(|l| l.full = full);
}

unsafe extern "system" fn quick_look_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_SIZE => {
            if let Some(pane) = with(|l| l.pane) {
                let area = content_rect(hwnd);
                unsafe {
                    let _ = SetWindowPos(
                        pane,
                        None,
                        area.left,
                        area.top,
                        area.right - area.left,
                        area.bottom - area.top,
                        SWP_NOACTIVATE | windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER,
                    );
                }
            }
            crate::quicklook_host::resize(pane_rect(hwnd));
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_LOADED => {
            loaded(hwnd);
            LRESULT(0)
        }
        WM_PAGE => {
            pages_drawn(hwnd);
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == ANIMATE_TIMER => {
            animate(hwnd);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let notches = (wparam.0 >> 16) as i16 as f32 / 120.0;
            let area = content_rect(hwnd);
            let (cw, ch) = (
                (area.right - area.left) as f32,
                (area.bottom - area.top) as f32,
            );
            let moved = with(|l| {
                let most = (content_height(&l.shown, cw, scale_of(hwnd)) - ch).max(0.0);
                let before = l.scroll;
                l.scroll = (l.scroll - notches * 120.0).clamp(0.0, most);
                l.scroll != before
            });
            if moved == Some(true) {
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == FOLLOW_TIMER => {
            follow();
            LRESULT(0)
        }
        WM_CLOSE => {
            close();
            LRESULT(0)
        }
        // The whole window is Limani's to draw: no title bar or frame from Windows.
        WM_NCCALCSIZE => {
            unsafe { traffic::fit_maximized(hwnd, wparam, lparam) };
            LRESULT(0)
        }
        WM_NCACTIVATE => unsafe { DefWindowProcW(hwnd, message, wparam, LPARAM(-1)) },
        WM_NCHITTEST => {
            let (x, y) = point(lparam);
            let mut at = POINT {
                x: x as i32,
                y: y as i32,
            };
            unsafe {
                let _ = ScreenToClient(hwnd, &mut at);
            }
            let full = with(|l| l.full.is_some()).unwrap_or(false);
            let resizable = !full && !unsafe { IsZoomed(hwnd) }.as_bool();
            LRESULT(hit_test(hwnd, at.x as f32, at.y as f32, resizable) as isize)
        }
        WM_GETMINMAXINFO => {
            let s = scale_of(hwnd);
            let info = lparam.0 as *mut MINMAXINFO;
            unsafe {
                (*info).ptMinTrackSize = POINT {
                    x: (MIN_SIZE.0 * s) as i32,
                    y: (MIN_SIZE.1 * s) as i32,
                };
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let over = close_at(hwnd, lparam);
            set_pointer(hwnd, true, over);
            let start = with(|l| !std::mem::replace(&mut l.tracking, true)).unwrap_or(false);
            if start {
                track(hwnd, false);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            with(|l| l.tracking = false);
            if with(|l| !l.pressed).unwrap_or(true) {
                set_pointer(hwnd, false, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if close_at(hwnd, lparam) {
                with(|l| l.pressed = true);
                unsafe { SetCapture(hwnd) };
                redraw(hwnd);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let pressed = with(|l| std::mem::take(&mut l.pressed)).unwrap_or(false);
            if pressed {
                unsafe {
                    let _ = ReleaseCapture();
                }
                redraw(hwnd);
                if close_at(hwnd, lparam) {
                    close();
                }
            }
            LRESULT(0)
        }
        // The title strip is Windows' to treat as a caption (dragging moves the window), so
        // the pointer over it comes as non-client messages.
        WM_NCMOUSEMOVE => {
            set_pointer(hwnd, true, false);
            let start = with(|l| !std::mem::replace(&mut l.frame_tracking, true)).unwrap_or(false);
            if start {
                track(hwnd, true);
            }
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        WM_NCMOUSELEAVE => {
            with(|l| l.frame_tracking = false);
            // Moving from the strip onto the inside is a leave of the strip only.
            let mut at = POINT::default();
            let outside = unsafe {
                windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut at).is_ok()
                    && windows::Win32::UI::WindowsAndMessaging::WindowFromPoint(at) != hwnd
            };
            if outside {
                set_pointer(hwnd, false, false);
            }
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        // Double-clicking the strip goes full screen, and back.
        WM_NCLBUTTONDBLCLK if wparam.0 as u32 == HTCAPTION => {
            toggle_full_screen(hwnd);
            LRESULT(0)
        }
        // The user moving the window: from now on it stays around where they leave it.
        WM_MOVING => {
            let to = unsafe { *(lparam.0 as *const RECT) };
            with(|l| l.put = Some(((to.left + to.right) / 2, (to.top + to.bottom) / 2)));
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        // The user dragging an edge: from now on the window keeps their size.
        WM_SIZING => {
            with(|l| l.user_sized = true);
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        // A preview handler is drawing the file: a document's size suits it.
        WM_HANDLED => {
            // 1: the handler failed, and Limani draws the file itself.
            if wparam.0 == 0 && with(|l| matches!(l.shown, Shown::Nothing)).unwrap_or(false) {
                fit_window(hwnd, Want::Document);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

fn register_class() {
    crate::win::register(crate::win::class(w!("LimaniQuickLook"), quick_look_proc));
    crate::win::register(crate::win::class(w!("LimaniQuickLookPane"), pane_proc));
}

/// The content area, as the pane sees it: from its own top left.
fn pane_rect(hwnd: HWND) -> RECT {
    let area = content_rect(hwnd);
    RECT {
        left: 0,
        top: 0,
        right: area.right - area.left,
        bottom: area.bottom - area.top,
    }
}

/// The pane for preview handlers, hidden until one draws in it.
fn create_pane(hwnd: HWND) -> Option<HWND> {
    let area = content_rect(hwnd);
    unsafe {
        CreateWindowExW(
            Default::default(),
            w!("LimaniQuickLookPane"),
            None,
            windows::Win32::UI::WindowsAndMessaging::WS_CHILD | WS_CLIPCHILDREN,
            area.left,
            area.top,
            area.right - area.left,
            area.bottom - area.top,
            Some(hwnd),
            None,
            GetModuleHandleW(None).ok().map(Into::into),
            None,
        )
        .ok()
    }
}

/// Fills the pane with Quick Look's background until the handler draws over it.
unsafe extern "system" fn pane_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    use windows::Win32::Graphics::Gdi::{CreateSolidBrush, DeleteObject, FillRect, HDC};
    if message == WM_ERASEBKGND {
        let (r, g, b) = background();
        let mut area = RECT::default();
        unsafe {
            let _ = GetClientRect(hwnd, &mut area);
            let brush = CreateSolidBrush(windows::Win32::Foundation::COLORREF(
                r as u32 | (g as u32) << 8 | (b as u32) << 16,
            ));
            FillRect(HDC(wparam.0 as *mut _), &area, brush);
            let _ = DeleteObject(brush.into());
        }
        return LRESULT(1);
    }
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_lines_wrap_rather_than_end() {
        let rows = |line, columns| wrap(line, columns).collect::<Vec<_>>();
        assert_eq!(rows("", 10), [""]);
        assert_eq!(rows("short", 10), ["short"]);
        assert_eq!(rows("one two three", 8), ["one two ", "three"]);
        assert_eq!(rows("one two", 3), ["one", "two"]);
        assert_eq!(rows("abcdefgh", 3), ["abc", "def", "gh"]);
        // Indented: the indentation isn't a row of its own.
        assert_eq!(rows("    abcdef", 6), ["    ab", "cdef"]);
        // Chinese letters are twice as wide.
        assert_eq!(
            rows("\u{4e2d}\u{6587}\u{4e2d}", 4),
            ["\u{4e2d}\u{6587}", "\u{4e2d}"]
        );
        // A window narrower than a letter still gets through the line.
        assert_eq!(rows("\u{4e2d}\u{6587}", 1), ["\u{4e2d}", "\u{6587}"]);
    }

    #[test]
    fn a_moved_window_stays_around_where_it_was_put() {
        let work = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        assert_eq!(origin(work, (800, 600), None), (560, 220));
        assert_eq!(origin(work, (800, 600), Some((500, 400))), (100, 100));
        // A bigger file near an edge stays on the screen.
        assert_eq!(origin(work, (800, 600), Some((1900, 20))), (1120, 0));
    }

    #[test]
    fn the_desktops_list_of_files_is_one_too() {
        assert!(is_file_list("DirectUIHWND", "SHELLDLL_DefView"));
        assert!(is_file_list("SysListView32", "SHELLDLL_DefView"));
        // A name being typed, and a list that isn't of files.
        assert!(!is_file_list("Edit", "SysListView32"));
        assert!(!is_file_list("SysListView32", "#32770"));
    }

    #[test]
    fn only_the_newest_results_are_kept_waiting() {
        let mut results = vec![1, 2, 3, 4];
        keep_newest(&mut results, 2);
        assert_eq!(results, [3, 4]);
        keep_newest(&mut results, 2);
        assert_eq!(results, [3, 4]);
        let mut none: Vec<i32> = Vec::new();
        keep_newest(&mut none, 2);
        assert!(none.is_empty());
    }

    #[test]
    fn a_result_that_finished_late_does_not_replace_the_one_for_the_shown_file() {
        let results = vec![("b".to_owned(), 2), ("a".to_owned(), 1)];
        assert_eq!(result_for(results, "b"), Some(2));
        let results = vec![("a".to_owned(), 1), ("b".to_owned(), 2)];
        assert_eq!(result_for(results, "a"), Some(1));
        // The file shown has moved on from all of them.
        let results = vec![("a".to_owned(), 1)];
        assert_eq!(result_for(results, "c"), None);
        // The same file loaded twice shows the newer.
        let results = vec![("a".to_owned(), 1), ("a".to_owned(), 3)];
        assert_eq!(result_for(results, "a"), Some(3));
    }

    #[test]
    fn a_bottom_up_24_bit_bmp_reads_the_right_way_up() {
        // 1x2: the bottom row (first in the file) blue, the top row red.
        let mut bmp = vec![0u8; 54];
        bmp[10] = 54;
        bmp[18] = 1;
        bmp[22] = 2;
        bmp[28] = 24;
        bmp.extend_from_slice(&[255, 0, 0, 0]);
        bmp.extend_from_slice(&[0, 0, 255, 0]);
        let picture = read_bmp(&bmp).unwrap();
        assert_eq!(&picture.data()[0..4], &[255, 0, 0, 255], "top row red");
        assert_eq!(&picture.data()[4..8], &[0, 0, 255, 255], "bottom row blue");
    }

    #[test]
    #[ignore = "draws a PDF given in LIMANI_PDF"]
    fn probe_pdf() {
        let _ = unsafe {
            windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            )
        };
        let path = std::env::var("LIMANI_PDF").unwrap();
        let pdf = open_pdf(&path, 800).unwrap();
        println!("{} pages, first {:?}", pdf.sizes.len(), pdf.sizes[0]);
        let first = pdf.session.page(0).unwrap();
        first.save_png("pdf-page.png").unwrap();
    }

    #[test]
    fn only_the_pages_in_the_window_are_in_view() {
        // Ten pages 100 tall, in a window 1000 across: scale 1 less the gaps.
        let sizes = vec![(1000 - 2 * PAGE_GAP as u32, 100u32); 10];
        let (places, total) = page_places(&sizes, 1000.0);
        assert_eq!(places.len(), 10);
        assert_eq!(total, PAGE_GAP + 10.0 * (100.0 + PAGE_GAP));
        // The top of a window 250 tall shows the first two pages and a bit of the third.
        assert_eq!(pages_in_view(&places, 250.0, 0.0), 0..3);
        // Scrolled to the end, the last page shows and none after it.
        let end = pages_in_view(&places, 250.0, total - 250.0);
        assert_eq!(end.end, 10);
        assert!(end.start >= 7);
        // Nothing in view in a window with no height to see through.
        assert!(pages_in_view(&[], 250.0, 0.0).is_empty());
    }

    #[test]
    fn a_page_is_drawn_at_the_scale_of_its_width() {
        assert_eq!(page_scale(800, 800.0 + 2.0 * PAGE_GAP), 1.0);
        assert_eq!(page_scale(400, 400.0 + 2.0 * PAGE_GAP), 1.0);
    }
}

#[cfg(test)]
mod page_width_tests {
    use super::page_width;

    #[test]
    fn only_a_very_long_page_is_drawn_narrower_than_asked() {
        // A4 upright and a slide are drawn as wide as asked.
        assert_eq!(page_width(1600, 595.0, 842.0), 1600);
        assert_eq!(page_width(1600, 960.0, 540.0), 1600);
        // A page ten times as tall as it is wide is held to the most pixels.
        assert_eq!(page_width(1600, 100.0, 1000.0), 775);
    }
}
