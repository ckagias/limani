//! Quick Look, as on macOS: Space in File Explorer's file list previews the selected file in a
//! window of its own, and Space or Esc closes it. File Explorer keeps the keyboard, so the
//! arrow keys still move through the files and the preview follows the selection.
//!
//! The preview is Windows' own preview handler for the file, the one File Explorer's preview
//! pane uses (pictures, PDFs, text, Office files...), always run in Windows' preview host
//! process so a faulty one can't take Limani down. Files with none show Windows' large
//! thumbnail of them, or their icon.
//!
//! The window draws its own title bar, as macOS's does: the traffic lights at the left (close,
//! and full screen with Windows 11's snap layouts while the pointer rests on it) and the
//! file's name in the middle. Quick Look has no minimize, as on macOS.

use std::cell::RefCell;

use tiny_skia::{Color, Pixmap, PixmapPaint, Transform};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, DIB_RGB_COLORS, EndPaint, InvalidateRect,
    PAINTSTRUCT, ScreenToClient, SetDIBitsToDevice,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, CLSCTX_LOCAL_SERVER, CLSIDFromString, CoCreateInstance, IServiceProvider,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::Shell::PropertiesSystem::{IInitializeWithFile, IInitializeWithStream};
use windows::Win32::UI::Shell::{
    ASSOCF_INIT_DEFAULTTOSTAR, ASSOCSTR_SHELLEXTENSION, AssocQueryStringW, IFolderView2,
    IInitializeWithItem, IPreviewHandler, IPreviewHandlerVisuals, IShellBrowser, IShellItem,
    IShellWindows, SHCreateStreamOnFileEx, SID_STopLevelBrowser, SIGDN_DESKTOPABSOLUTEPARSING,
    SIGDN_FILESYSPATH, SIGDN_NORMALDISPLAY, ShellWindows,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GA_ROOT, GUI_INMENUMODE, GUITHREADINFO,
    GetAncestor, GetClassNameW, GetClientRect, GetForegroundWindow, GetGUIThreadInfo, GetParent,
    GetWindowThreadProcessId, HWND_TOPMOST, IsWindow, SW_SHOWNOACTIVATE, SWP_NOACTIVATE,
    SetWindowPos, SetWindowTextW, ShowWindow, WM_CLOSE, WM_ERASEBKGND, WM_MOUSEWHEEL, WM_PAINT,
    WM_SIZE, WM_TIMER, WS_CAPTION, WS_CLIPCHILDREN, WS_EX_NOACTIVATE, WS_EX_TOPMOST,
    WS_MAXIMIZEBOX, WS_SYSMENU, WS_THICKFRAME,
};
use windows::Win32::UI::WindowsAndMessaging::{
    HTCAPTION, HTCLIENT, HTMAXBUTTON, IsZoomed, MINMAXINFO, WM_GETMINMAXINFO, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCACTIVATE, WM_NCCALCSIZE, WM_NCHITTEST, WM_NCLBUTTONDBLCLK,
    WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSEMOVE,
};
use windows::core::{GUID, HSTRING, Interface, PCWSTR, w};

use crate::traffic::{self, Light};

/// Follows the selection and the front window this often.
const FOLLOW_TIMER: usize = 1;
const FOLLOW_MS: u32 = 250;
/// The background, as macOS's dark Quick Look.
const BACKGROUND: (u8, u8, u8) = (30, 30, 32);
/// The preview handler category, under a file type's shell extensions.
const PREVIEW_HANDLER: &str = "{8895b1c6-b41f-4c1c-a562-0d564250836f}";
const STGM_READ: u32 = 0;
const STGM_SHARE_DENY_NONE: u32 = 0x40;
/// Posted when a PDF's pages are drawn.
const WM_PAGES: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 1;
/// The most pages drawn of a PDF.
const MOST_PAGES: u32 = 60;
/// Space around and between a PDF's pages, in pixels.
const PAGE_GAP: f32 = 12.0;
/// The title bar's height, at 100%.
const BAR: f32 = 40.0;
/// The margin left around the preview at the sides and bottom, at 100%, where the pointer
/// can still reach the window's edges to resize it.
const MARGIN: f32 = 6.0;
/// Where the traffic lights' top left is, at 100%.
const LIGHTS: (f32, f32) = (14.0, 14.0);
/// The smallest the window can be made, at 100%.
const MIN_SIZE: (f32, f32) = (320.0, 240.0);
/// Sent when the pointer leaves, once asked for with `TrackMouseEvent`; and the same for the
/// part Windows treats as the frame, here the green light.
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_NCMOUSELEAVE: u32 = 0x02A2;

/// A PDF's drawn pages, by the key of the item they're of, until the window takes them.
static PAGES: std::sync::Mutex<Option<(String, Vec<Pixmap>)>> = std::sync::Mutex::new(None);

/// Draws the PDF at `path` on a thread of its own, its pages `width` pixels wide, and tells
/// `hwnd` once they're done.
fn render_pdf(path: String, key: String, width: u32, hwnd: HWND) {
    let notify = hwnd.0 as usize;
    std::thread::spawn(move || {
        let _ = unsafe {
            windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            )
        };
        let pages = pdf_pages(&path, width).unwrap_or_default();
        if let Ok(mut slot) = PAGES.lock() {
            *slot = Some((key, pages));
        }
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                Some(HWND(notify as *mut _)),
                WM_PAGES,
                WPARAM(0),
                LPARAM(0),
            );
        }
    });
}

fn pdf_pages(path: &str, width: u32) -> windows::core::Result<Vec<Pixmap>> {
    use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
    use windows::Storage::StorageFile;
    use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};
    // Windows' BMP encoder: a format simple enough to read here.
    const BMP: GUID = GUID::from_u128(0x69be8bb4_d66d_47c8_865a_ed1589433782);
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path))?.join()?;
    let document = PdfDocument::LoadFromFileAsync(&file)?.join()?;
    let mut pages = Vec::new();
    for index in 0..document.PageCount()?.min(MOST_PAGES) {
        let page = document.GetPage(index)?;
        let options = PdfPageRenderOptions::new()?;
        options.SetDestinationWidth(width)?;
        options.SetBitmapEncoderId(BMP)?;
        let stream = InMemoryRandomAccessStream::new()?;
        page.RenderWithOptionsToStreamAsync(&stream, &options)?
            .join()?;
        let size = stream.Size()? as u32;
        let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
        reader.LoadAsync(size)?.join()?;
        let mut bytes = vec![0u8; size as usize];
        reader.ReadBytes(&mut bytes)?;
        pages.push(
            read_bmp(&bytes)
                .ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?,
        );
    }
    Ok(pages)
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

/// How a page is scaled to fill the window's width, less the gaps.
fn page_scale(page: &Pixmap, width: f32) -> f32 {
    (width - 2.0 * PAGE_GAP).max(1.0) / page.width() as f32
}

/// The height of every page stacked, with the gaps.
fn pages_height(pages: &[Pixmap], width: f32) -> f32 {
    pages
        .iter()
        .map(|p| p.height() as f32 * page_scale(p, width) + PAGE_GAP)
        .sum::<f32>()
        + PAGE_GAP
}

/// Draws the pages down the canvas, scrolled by `scroll`.
fn draw_pages(canvas: &mut Pixmap, pages: &[Pixmap], scroll: f32) {
    let width = canvas.width() as f32;
    let mut top = PAGE_GAP - scroll;
    for page in pages {
        let scale = page_scale(page, width);
        let height = page.height() as f32 * scale;
        if top + height > 0.0 && top < canvas.height() as f32 {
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
        top += height + PAGE_GAP;
    }
}

struct Look {
    hwnd: HWND,
    /// The File Explorer window (or desktop) whose selection is shown.
    explorer: HWND,
    view: IFolderView2,
    /// The shown item's full parsing name, to notice when the selection moves.
    key: String,
    handler: Option<IPreviewHandler>,
    /// What's drawn when there's no preview handler.
    picture: Option<Pixmap>,
    /// A call to the preview host is under way: the timer waits.
    busy: bool,
    /// A PDF's pages, drawn by Windows' own PDF renderer, top to bottom.
    pages: Vec<Pixmap>,
    /// How far down the pages are scrolled, in pixels.
    scroll: f32,
    /// The file's name, shown in the title bar.
    title: String,
    /// The pointer is over the traffic lights, so they show their signs.
    over_lights: bool,
    /// The traffic light being pressed.
    pressed: Option<Light>,
    /// Whether Windows will say when the pointer leaves the inside, and the green light.
    tracking: bool,
    frame_tracking: bool,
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

/// What `(x, y)` in the window is to Windows: an edge that resizes it, the title bar that
/// drags it, the green light (where Windows 11 offers its snap layouts), or the inside.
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
    match traffic::hit(LIGHTS.0 * s, LIGHTS.1 * s, s, x, y) {
        Some(Light::Zoom) => HTMAXBUTTON,
        Some(_) => HTCLIENT,
        None if y < BAR * s => HTCAPTION,
        None => HTCLIENT,
    }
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
    class_of(focus) == "DirectUIHWND"
        && unsafe { GetParent(focus) }.is_ok_and(|parent| class_of(parent) == "SHELLDLL_DefView")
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
    LOOK.with_borrow_mut(|l| {
        *l = Some(Look {
            hwnd,
            explorer,
            view,
            key: String::new(),
            handler: None,
            picture: None,
            busy: false,
            pages: Vec::new(),
            scroll: 0.0,
            title: String::new(),
            over_lights: false,
            pressed: None,
            tracking: false,
            frame_tracking: false,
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

fn close() {
    crate::hotkeys::set_quick_look_open(false);
    let Some(look) = LOOK.with_borrow_mut(Option::take) else {
        return;
    };
    unsafe {
        crate::win::stop_timer(look.hwnd, FOLLOW_TIMER);
        if let Some(handler) = &look.handler {
            let _ = handler.Unload();
        }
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
            WS_CAPTION | WS_SYSMENU | WS_THICKFRAME | WS_MAXIMIZEBOX | WS_CLIPCHILDREN,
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
        let dark = 1i32;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const dark).cast(),
            size_of::<i32>() as u32,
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

/// Shows `item`, letting the last preview go.
fn show(item: &IShellItem) {
    let key = name(item, SIGDN_DESKTOPABSOLUTEPARSING).unwrap_or_default();
    let Some((hwnd, old)) = with(|l| {
        l.busy = true;
        l.key = key.clone();
        l.picture = None;
        l.pages.clear();
        l.scroll = 0.0;
        (l.hwnd, l.handler.take())
    }) else {
        return;
    };
    if let Some(old) = old {
        unsafe {
            let _ = old.Unload();
        }
    }
    let title = name(item, SIGDN_NORMALDISPLAY).unwrap_or_default();
    unsafe {
        let _ = SetWindowTextW(hwnd, &HSTRING::from(title.as_str()));
    }
    with(|l| l.title = title);
    let path = name(item, SIGDN_FILESYSPATH);
    let handler = path.as_deref().and_then(|path| preview(item, path, hwnd));
    // Without a previewer (none comes with Windows), a PDF's pages are drawn by Windows' own
    // PDF renderer, away from this thread: they come by `WM_PAGES`.
    let pdf = handler.is_none()
        && path
            .as_deref()
            .is_some_and(|p| p.to_lowercase().ends_with(".pdf"));
    if pdf && let Some(path) = path.clone() {
        let area = content_rect(hwnd);
        render_pdf(
            path,
            key.clone(),
            (area.right - area.left).clamp(600, 1600) as u32,
            hwnd,
        );
    }
    let picture = if handler.is_none() && !pdf {
        let area = content_rect(hwnd);
        let side = ((area.right - area.left).min(area.bottom - area.top) as f32 * 0.8)
            .clamp(64.0, 1024.0) as u32;
        crate::icons::thumbnail(item, side)
    } else {
        None
    };
    // The window may have gone meanwhile: the preview host is asked and answers in turn.
    let kept = with(|l| {
        l.handler = handler.clone();
        l.picture = picture;
        l.busy = false;
    });
    if kept.is_none()
        && let Some(handler) = handler
    {
        unsafe {
            let _ = handler.Unload();
        }
    }
    unsafe {
        let _ = InvalidateRect(Some(hwnd), None, true);
    }
}

/// The file's preview handler, showing it in `host`, if it has one.
fn preview(item: &IShellItem, path: &str, host: HWND) -> Option<IPreviewHandler> {
    let extension = std::path::Path::new(path).extension()?.to_str()?;
    let mut buffer = [0u16; 64];
    let mut len = buffer.len() as u32;
    unsafe {
        AssocQueryStringW(
            ASSOCF_INIT_DEFAULTTOSTAR,
            ASSOCSTR_SHELLEXTENSION,
            &HSTRING::from(format!(".{extension}")),
            &HSTRING::from(PREVIEW_HANDLER),
            Some(windows::core::PWSTR(buffer.as_mut_ptr())),
            &mut len,
        )
        .ok()
        .ok()?;
    }
    let clsid: GUID = unsafe { CLSIDFromString(PCWSTR(buffer.as_ptr())) }.ok()?;
    unsafe {
        // Only ever in another process: a handler that crashes takes the preview host down,
        // not Limani.
        let handler: IPreviewHandler = CoCreateInstance(&clsid, None, CLSCTX_LOCAL_SERVER).ok()?;
        let initialized = if let Ok(init) = handler.cast::<IInitializeWithItem>() {
            init.Initialize(item, STGM_READ).is_ok()
        } else if let Ok(init) = handler.cast::<IInitializeWithFile>() {
            init.Initialize(&HSTRING::from(path), STGM_READ).is_ok()
        } else if let Ok(init) = handler.cast::<IInitializeWithStream>() {
            SHCreateStreamOnFileEx(
                &HSTRING::from(path),
                STGM_READ | STGM_SHARE_DENY_NONE,
                0,
                false,
                None,
            )
            .and_then(|stream| init.Initialize(&stream, STGM_READ))
            .is_ok()
        } else {
            false
        };
        if !initialized {
            return None;
        }
        if let Ok(visuals) = handler.cast::<IPreviewHandlerVisuals>() {
            let (r, g, b) = BACKGROUND;
            let _ =
                visuals.SetBackgroundColor(COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16));
            let _ = visuals.SetTextColor(COLORREF(0x00F0F0F0));
        }
        handler.SetWindow(host, &content_rect(host)).ok()?;
        if handler.DoPreview().is_err() {
            let _ = handler.Unload();
            return None;
        }
        Some(handler)
    }
}

/// Follows File Explorer: the preview changes with the selection, and goes when File
/// Explorer goes, leaves the front, or nothing is selected.
fn follow() {
    let Some((hwnd, explorer, view, key)) =
        with(|l| (!l.busy).then(|| (l.hwnd, l.explorer, l.view.clone(), l.key.clone()))).flatten()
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
        let (r, g, b) = BACKGROUND;
        canvas.fill(Color::from_rgba8(r, g, b, 255));
        content.fill(Color::from_rgba8(r, g, b, 255));
        let bar = with(|l| {
            draw_pages(&mut content, &l.pages, l.scroll);
            if let Some(picture) = &l.picture {
                // Fitted inside, never enlarged past its own size.
                let scale = (cw as f32 * 0.9 / picture.width() as f32)
                    .min(ch as f32 * 0.9 / picture.height() as f32)
                    .min(1.0);
                let (pw, ph) = (
                    picture.width() as f32 * scale,
                    picture.height() as f32 * scale,
                );
                content.draw_pixmap(
                    0,
                    0,
                    picture.as_ref(),
                    &PixmapPaint {
                        quality: tiny_skia::FilterQuality::Bicubic,
                        ..PixmapPaint::default()
                    },
                    Transform::from_scale(scale, scale)
                        .post_translate((cw as f32 - pw) / 2.0, (ch as f32 - ph) / 2.0),
                    None,
                );
            }
            (l.title.clone(), l.over_lights, l.pressed)
        });
        crate::render::blit(
            &mut canvas,
            &content,
            area.left as f32,
            area.top as f32,
            1.0,
        );
        let (title, over_lights, pressed) = bar.unwrap_or_default();
        // The title bar: the file's name in the middle, clear of the lights.
        let style = crate::text::Style {
            size: 13.0 * s,
            bold: true,
        };
        let room = (w as f32 - 2.0 * (LIGHTS.0 * s + 60.0 * s)).max(1.0) as u32;
        if let Some((glyphs, used)) = crate::text::render(&title, &style, room) {
            crate::render::blit(
                &mut canvas,
                &glyphs,
                ((w as f32 - used as f32) / 2.0).max(LIGHTS.0 * s + 60.0 * s),
                (BAR * s - glyphs.height() as f32) / 2.0,
                0.85,
            );
        }
        traffic::draw(
            &mut canvas,
            LIGHTS.0 * s,
            LIGHTS.1 * s,
            s,
            traffic::Look {
                // Quick Look never takes the front from File Explorer, but is in use.
                active: true,
                hovered: over_lights,
                pressed,
                zoom: true,
                minimize: false,
            },
        );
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

fn set_over_lights(hwnd: HWND, over: bool) {
    let changed = with(|l| {
        let changed = l.over_lights != over;
        l.over_lights = over;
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

fn light_at(hwnd: HWND, lparam: LPARAM) -> Option<Light> {
    let s = scale_of(hwnd);
    let (x, y) = point(lparam);
    traffic::hit(LIGHTS.0 * s, LIGHTS.1 * s, s, x, y)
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
            let handler = with(|l| l.handler.clone()).flatten();
            unsafe {
                if let Some(handler) = handler {
                    let _ = handler.SetRect(&content_rect(hwnd));
                }
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_PAGES => {
            let pages = PAGES.lock().ok().and_then(|mut p| p.take());
            if let Some((key, pages)) = pages {
                with(|l| {
                    if l.key == key {
                        l.pages = pages;
                    }
                });
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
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
                let most = (pages_height(&l.pages, cw) - ch).max(0.0);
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
            let over = light_at(hwnd, lparam).is_some();
            set_over_lights(hwnd, over || with(|l| l.pressed.is_some()).unwrap_or(false));
            let start = with(|l| !std::mem::replace(&mut l.tracking, true)).unwrap_or(false);
            if start {
                track(hwnd, false);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            with(|l| l.tracking = false);
            if with(|l| l.pressed.is_none()).unwrap_or(true) {
                set_over_lights(hwnd, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if light_at(hwnd, lparam) == Some(Light::Close) {
                with(|l| l.pressed = Some(Light::Close));
                unsafe { SetCapture(hwnd) };
                redraw(hwnd);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let pressed = with(|l| l.pressed.take()).flatten();
            if pressed.is_some() {
                unsafe {
                    let _ = ReleaseCapture();
                }
                redraw(hwnd);
            }
            if pressed == Some(Light::Close) && light_at(hwnd, lparam) == Some(Light::Close) {
                close();
            }
            LRESULT(0)
        }
        // The green light: Windows offers its snap layouts while the pointer rests on it; a
        // click goes full screen, so Windows mustn't maximize the window itself.
        WM_NCMOUSEMOVE => {
            if wparam.0 as u32 == HTMAXBUTTON {
                set_over_lights(hwnd, true);
                let start =
                    with(|l| !std::mem::replace(&mut l.frame_tracking, true)).unwrap_or(false);
                if start {
                    track(hwnd, true);
                }
            }
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        WM_NCMOUSELEAVE => {
            with(|l| {
                l.frame_tracking = false;
                if l.pressed == Some(Light::Zoom) {
                    l.pressed = None;
                }
            });
            set_over_lights(hwnd, false);
            redraw(hwnd);
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if wparam.0 as u32 == HTMAXBUTTON => {
            with(|l| l.pressed = Some(Light::Zoom));
            redraw(hwnd);
            LRESULT(0)
        }
        WM_NCLBUTTONUP if wparam.0 as u32 == HTMAXBUTTON => {
            let pressed = with(|l| l.pressed.take()).flatten();
            redraw(hwnd);
            if pressed == Some(Light::Zoom) {
                toggle_full_screen(hwnd);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

fn register_class() {
    crate::win::register(crate::win::class(w!("LimaniQuickLook"), quick_look_proc));
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let pages = pdf_pages(&path, 800).unwrap();
        println!(
            "{} pages, first {}x{}",
            pages.len(),
            pages[0].width(),
            pages[0].height()
        );
        pages[0].save_png("pdf-page.png").unwrap();
    }
}
