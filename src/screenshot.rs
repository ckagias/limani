//! Screenshots as on macOS: Win+Shift+3 takes the screen under the pointer, Win+Shift+4 a
//! part of the screen dragged out with the crosshair (Space switches to taking the window
//! under the pointer), and Win+Shift+5 shows a toolbar to pick the screen, a window or a part.
//! With Ctrl held too, the picture goes to the clipboard instead of a file. Files are PNGs
//! named "Screenshot 2026-12-05 at 12.34.56.png", saved in Windows' own Screenshots folder
//! (Pictures\Screenshots), and a thumbnail of each slides in at the corner of the screen for
//! a few seconds: click it to open the picture, right-click for more.
//!
//! While choosing, the screen is frozen: it's captured first and shown in a window over every
//! screen, so what's taken is what was there when the keys were pressed.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Once;

use tiny_skia::{
    Color, FillRule, IntSize, LineCap, Paint, PathBuilder, Pixmap, PixmapPaint, Stroke, Transform,
};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, AlphaBlend, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    BeginPaint, BitBlt, CAPTUREBLT, CreateCompatibleDC, CreateDIBSection, CreateSolidBrush,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, EndPaint, FrameRect, GetDC, HBITMAP, HDC, HGDIOBJ,
    InvalidateRect, PAINTSTRUCT, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_ESCAPE,
    VK_RETURN, VK_SPACE,
};
use windows::Win32::UI::Shell::{FOLDERID_Screenshots, KF_FLAG_CREATE, SHGetKnownFolderPath};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, EnumWindows, GWL_EXSTYLE,
    GetClassNameW, GetCursorPos, GetMessageW, GetSystemMetrics, GetWindowLongW,
    GetWindowThreadProcessId, HWND_TOPMOST, IDC_ARROW, IDC_CROSS, IsIconic, IsWindowVisible,
    KillTimer, LoadCursorW, MSG, PostQuitMessage, RegisterClassExW, SM_CXVIRTUALSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_HIDE, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_SHOWWINDOW, SetCursor, SetTimer, SetWindowPos, ShowWindow, TranslateMessage,
    WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT,
    WM_RBUTTONUP, WM_SETCURSOR, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{BOOL, HSTRING, PCWSTR, w};

use crate::render::rounded_rect;
use crate::surface::Surface;
use crate::text;

/// What a shortcut asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Win+Shift+3: the screen under the pointer.
    Screen,
    /// Win+Shift+4: a part dragged out, or a window after Space.
    Area,
    /// Win+Shift+5: the toolbar.
    Toolbar,
}

/// Takes a screenshot of `kind`, to the clipboard if `clipboard`, else to a file with a
/// thumbnail. Choosing runs its own loop, so nothing may be borrowed.
pub fn take(kind: Kind, clipboard: bool) {
    if OVERLAY.with_borrow(|o| o.is_some()) {
        return;
    }
    // The last thumbnail would be in the picture.
    thumbnail_hide();
    let Some(frozen) = Frozen::capture() else {
        return;
    };
    let pointer = cursor();
    let rect = match kind {
        Kind::Screen => Some(crate::shell::screen_at(pointer).monitor),
        Kind::Area | Kind::Toolbar => choose(&frozen, kind == Kind::Toolbar),
    };
    let Some(rect) = rect else { return };
    let Some(picture) = frozen.crop(rect) else {
        return;
    };
    if clipboard {
        copy_picture(&picture);
        return;
    }
    if let Some(path) = save(&picture) {
        thumbnail_show(picture, path, rect);
    }
}

fn cursor() -> POINT {
    let mut point = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut point);
    }
    point
}

/// A GDI memory DC holding a top-down 32-bit DIB.
struct Dib {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut u8,
    width: i32,
    height: i32,
}

impl Dib {
    fn new(width: i32, height: i32) -> Option<Self> {
        if width <= 0 || height <= 0 {
            return None;
        }
        unsafe {
            let screen = GetDC(None);
            let dc = CreateCompatibleDC(Some(screen));
            ReleaseDC(None, screen);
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
            let Ok(bitmap) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)
            else {
                let _ = DeleteDC(dc);
                return None;
            };
            let previous = SelectObject(dc, HGDIOBJ(bitmap.0));
            Some(Self {
                dc,
                bitmap,
                previous,
                bits: bits.cast(),
                width,
                height,
            })
        }
    }

    /// A copy of `pixmap`, its colours in GDI's order, for blending onto a DC.
    fn from_pixmap(pixmap: &Pixmap) -> Option<Self> {
        let dib = Self::new(pixmap.width() as i32, pixmap.height() as i32)?;
        for (dst, src) in dib
            .bytes_mut()
            .chunks_exact_mut(4)
            .zip(pixmap.data().chunks_exact(4))
        {
            dst.copy_from_slice(&[src[2], src[1], src[0], src[3]]);
        }
        Some(dib)
    }

    fn bytes(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.bits, (self.width * self.height * 4) as usize) }
    }

    #[allow(clippy::mut_from_ref)]
    fn bytes_mut(&self) -> &mut [u8] {
        unsafe {
            std::slice::from_raw_parts_mut(self.bits, (self.width * self.height * 4) as usize)
        }
    }

    /// Blends this (premultiplied) picture onto `target` at `(x, y)`, stretched to `w` by `h`.
    fn blend_onto(&self, target: HDC, x: i32, y: i32, w: i32, h: i32) {
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        unsafe {
            let _ = AlphaBlend(
                target,
                x,
                y,
                w,
                h,
                self.dc,
                0,
                0,
                self.width,
                self.height,
                blend,
            );
        }
    }
}

impl Drop for Dib {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.previous);
            let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
            let _ = DeleteDC(self.dc);
        }
    }
}

/// Every screen as it was when the shortcut was pressed.
struct Frozen {
    dib: Dib,
    /// The top-left of all the screens together, on screen.
    origin: POINT,
}

impl Frozen {
    fn capture() -> Option<Self> {
        let (x, y, w, h) = unsafe {
            (
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_YVIRTUALSCREEN),
                GetSystemMetrics(SM_CXVIRTUALSCREEN),
                GetSystemMetrics(SM_CYVIRTUALSCREEN),
            )
        };
        let dib = Dib::new(w, h)?;
        unsafe {
            let screen = GetDC(None);
            let copied = BitBlt(dib.dc, 0, 0, w, h, Some(screen), x, y, SRCCOPY | CAPTUREBLT);
            ReleaseDC(None, screen);
            copied.ok()?;
        }
        // GDI leaves the alpha byte empty: the picture is opaque.
        for pixel in dib.bytes_mut().chunks_exact_mut(4) {
            pixel[3] = 255;
        }
        Some(Self {
            dib,
            origin: POINT { x, y },
        })
    }

    /// The part of the picture inside screen rectangle `rect`, as RGBA.
    fn crop(&self, rect: RECT) -> Option<Pixmap> {
        let left = (rect.left - self.origin.x).clamp(0, self.dib.width);
        let top = (rect.top - self.origin.y).clamp(0, self.dib.height);
        let right = (rect.right - self.origin.x).clamp(0, self.dib.width);
        let bottom = (rect.bottom - self.origin.y).clamp(0, self.dib.height);
        let (w, h) = (right - left, bottom - top);
        if w <= 0 || h <= 0 {
            return None;
        }
        let source = self.dib.bytes();
        let mut data = Vec::with_capacity((w * h * 4) as usize);
        for row in top..bottom {
            let start = ((row * self.dib.width + left) * 4) as usize;
            for px in source[start..start + (w * 4) as usize].chunks_exact(4) {
                data.extend_from_slice(&[px[2], px[1], px[0], 255]);
            }
        }
        Pixmap::from_vec(data, IntSize::from_wh(w as u32, h as u32)?)
    }
}

/// Saves `picture` in the Screenshots folder. Returns its path.
fn save(picture: &Pixmap) -> Option<PathBuf> {
    let folder = unsafe {
        SHGetKnownFolderPath(&FOLDERID_Screenshots, KF_FLAG_CREATE, None)
            .ok()
            .map(|path| {
                let folder = PathBuf::from(path.to_string().unwrap_or_default());
                windows::Win32::System::Com::CoTaskMemFree(Some(path.0 as _));
                folder
            })
    }
    .filter(|p| !p.as_os_str().is_empty())
    .or_else(|| {
        std::env::var_os("USERPROFILE")
            .map(|home| PathBuf::from(home).join(r"Pictures\Screenshots"))
    })?;
    let _ = std::fs::create_dir_all(&folder);
    let now = unsafe { GetLocalTime() };
    let name = format!(
        "Screenshot {:04}-{:02}-{:02} at {:02}.{:02}.{:02}",
        now.wYear, now.wMonth, now.wDay, now.wHour, now.wMinute, now.wSecond
    );
    let mut path = folder.join(format!("{name}.png"));
    let mut n = 2;
    while path.exists() {
        path = folder.join(format!("{name} ({n}).png"));
        n += 1;
    }
    picture.save_png(&path).ok()?;
    Some(path)
}

/// Puts `picture` on the clipboard, as a bitmap any app can paste.
fn copy_picture(picture: &Pixmap) {
    let (w, h) = (picture.width() as i32, picture.height() as i32);
    let header = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: w,
        // Bottom-up, which every app reads.
        biHeight: h,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        biSizeImage: (w * h * 4) as u32,
        ..Default::default()
    };
    let header_size = size_of::<BITMAPINFOHEADER>();
    let size = header_size + (w * h * 4) as usize;
    unsafe {
        let Some(hwnd) = OVERLAY_OWNER.with(|o| o.get()) else {
            return;
        };
        if OpenClipboard(Some(hwnd)).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        if let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, size) {
            let target = GlobalLock(memory).cast::<u8>();
            if !target.is_null() {
                std::ptr::copy_nonoverlapping(
                    (&raw const header).cast::<u8>(),
                    target,
                    header_size,
                );
                let pixels = picture.data();
                for row in 0..h {
                    let from = ((h - 1 - row) * w * 4) as usize;
                    let to = target.add(header_size + (row * w * 4) as usize);
                    for (i, px) in pixels[from..from + (w * 4) as usize]
                        .chunks_exact(4)
                        .enumerate()
                    {
                        let at = to.add(i * 4);
                        *at = px[2];
                        *at.add(1) = px[1];
                        *at.add(2) = px[0];
                        *at.add(3) = 255;
                    }
                }
                let _ = GlobalUnlock(memory);
                const CF_DIB: u32 = 8;
                let _ = SetClipboardData(CF_DIB, Some(HANDLE(memory.0)));
            }
        }
        let _ = CloseClipboard();
    }
}

thread_local! {
    static OVERLAY: RefCell<Option<Overlay>> = const { RefCell::new(None) };
    /// A window of Limani's to own the clipboard while a picture is put on it.
    static OVERLAY_OWNER: std::cell::Cell<Option<HWND>> = const { std::cell::Cell::new(None) };
    static THUMBNAIL: RefCell<Option<Thumbnail>> = const { RefCell::new(None) };
}

/// The window that owns the clipboard for pictures copied there.
pub fn set_clipboard_owner(hwnd: HWND) {
    OVERLAY_OWNER.set(Some(hwnd));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Screen,
    Window,
    Selection,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Button {
    Close,
    Mode(Mode),
    Capture,
}

struct Overlay {
    origin: POINT,
    /// The frozen screens, then what's drawn over them each time.
    buffer: Dib,
    frozen_dc: HDC,
    scale: f32,
    mode: Mode,
    toolbar: bool,
    /// Where a drag started, on screen.
    drag_from: Option<POINT>,
    selection: Option<RECT>,
    pointer: POINT,
    /// The windows on screen, front to back, as they were.
    windows: Vec<RECT>,
    hovered: Option<Button>,
    /// What was chosen: Some(None) to cancel.
    result: Option<Option<RECT>>,
}

/// Shows the frozen screens and lets a part, a window or a screen be chosen.
fn choose(frozen: &Frozen, toolbar: bool) -> Option<RECT> {
    register_classes();
    let windows = visible_windows();
    let (w, h) = (frozen.dib.width, frozen.dib.height);
    let buffer = Dib::new(w, h)?;
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            w!("LimaniCapture"),
            w!("Screenshot"),
            WS_POPUP,
            frozen.origin.x,
            frozen.origin.y,
            w,
            h,
            None,
            None,
            GetModuleHandleW(None).ok().map(Into::into),
            None,
        )
    }) else {
        return None;
    };
    let primary = crate::shell::primary_screen().monitor;
    let selection = toolbar.then(|| {
        // The toolbar starts with a part in the middle of the main screen, as macOS does.
        let (pw, ph) = (primary.right - primary.left, primary.bottom - primary.top);
        RECT {
            left: primary.left + pw / 4,
            top: primary.top + ph / 4,
            right: primary.right - pw / 4,
            bottom: primary.bottom - ph / 4,
        }
    });
    OVERLAY.set(Some(Overlay {
        origin: frozen.origin,
        buffer,
        frozen_dc: frozen.dib.dc,
        scale: unsafe { GetDpiForSystem() } as f32 / 96.0,
        mode: Mode::Selection,
        toolbar,
        drag_from: None,
        selection,
        pointer: cursor(),
        windows,
        hovered: None,
        result: None,
    }));
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
        );
        crate::running::activate(hwnd);
        let _ = SetFocus(Some(hwnd));
    }
    let result = loop {
        if let Some(result) = OVERLAY.with_borrow(|o| o.as_ref().and_then(|o| o.result)) {
            break result;
        }
        let mut msg = MSG::default();
        let got = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if got.0 <= 0 {
            unsafe { PostQuitMessage(msg.wParam.0 as i32) };
            break None;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    };
    OVERLAY.set(None);
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    result
}

/// The top-level windows showing, front to back, by the rectangles Windows draws them in.
fn visible_windows() -> Vec<RECT> {
    unsafe extern "system" fn add(hwnd: HWND, found: LPARAM) -> BOOL {
        let found = unsafe { &mut *(found.0 as *mut Vec<RECT>) };
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
                return true.into();
            }
            let mut cloaked = 0u32;
            let _ = DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED,
                (&raw mut cloaked).cast(),
                size_of::<u32>() as u32,
            );
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            // Click-through layers (overlays, shadows) are no one's window.
            let see_through = style & 0x20 != 0;
            let mut class = [0u16; 64];
            let len = GetClassNameW(hwnd, &mut class) as usize;
            let class = String::from_utf16_lossy(&class[..len]);
            let shell = matches!(class.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd");
            if cloaked != 0 || see_through || shell || pid == GetCurrentProcessId() {
                return true.into();
            }
            let mut rect = RECT::default();
            if DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                (&raw mut rect).cast(),
                size_of::<RECT>() as u32,
            )
            .is_ok()
                && rect.right - rect.left > 8
                && rect.bottom - rect.top > 8
            {
                found.push(rect);
            }
        }
        true.into()
    }
    let mut found: Vec<RECT> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(add), LPARAM((&raw mut found) as isize));
    }
    found
}

/// The rectangle from `a` to `b`, either way round.
fn span(a: POINT, b: POINT) -> RECT {
    RECT {
        left: a.x.min(b.x),
        top: a.y.min(b.y),
        right: a.x.max(b.x),
        bottom: a.y.max(b.y),
    }
}

fn contains(rect: &RECT, p: POINT) -> bool {
    p.x >= rect.left && p.x < rect.right && p.y >= rect.top && p.y < rect.bottom
}

impl Overlay {
    fn px(&self, v: f32) -> f32 {
        v * self.scale
    }

    /// The window under the pointer, in window mode.
    fn hovered_window(&self) -> Option<RECT> {
        self.windows
            .iter()
            .copied()
            .find(|r| contains(r, self.pointer))
    }

    /// The toolbar's buttons, each with its rectangle on screen.
    fn buttons(&self) -> Vec<(Button, RECT)> {
        if !self.toolbar {
            return Vec::new();
        }
        let primary = crate::shell::primary_screen().work;
        let (b, gap, capture_w) = (self.px(40.0), self.px(4.0), self.px(84.0));
        let pad = self.px(8.0);
        let width = pad * 2.0 + b * 4.0 + gap * 4.0 + self.px(10.0) + capture_w;
        let height = b + pad * 2.0;
        let left = (primary.left + primary.right) as f32 / 2.0 - width / 2.0;
        // Just above the Dock, as macOS keeps it clear of the Dock; it covers the bottom of
        // the screen without taking it from the work area.
        let bottom = dock_top(primary).unwrap_or(primary.bottom as f32) - self.px(14.0);
        let top = bottom - height;
        let mut x = left + pad;
        let mut buttons = Vec::new();
        let mut put = |button, w: f32, x: &mut f32| {
            buttons.push((
                button,
                RECT {
                    left: *x as i32,
                    top: (top + pad) as i32,
                    right: (*x + w) as i32,
                    bottom: (top + pad + b) as i32,
                },
            ));
            *x += w + gap;
        };
        put(Button::Close, b, &mut x);
        x += self.px(10.0);
        put(Button::Mode(Mode::Screen), b, &mut x);
        put(Button::Mode(Mode::Window), b, &mut x);
        put(Button::Mode(Mode::Selection), b, &mut x);
        x += self.px(6.0);
        put(Button::Capture, capture_w, &mut x);
        buttons
    }

    /// The toolbar's whole rectangle on screen.
    fn toolbar_rect(&self) -> Option<RECT> {
        let buttons = self.buttons();
        let pad = self.px(8.0) as i32;
        let first = buttons.first()?.1;
        let last = buttons.last()?.1;
        Some(RECT {
            left: first.left - pad,
            top: first.top - pad,
            right: last.right + pad,
            bottom: last.bottom + pad,
        })
    }

    fn button_at(&self, p: POINT) -> Option<Button> {
        self.buttons()
            .into_iter()
            .find(|(_, r)| contains(r, p))
            .map(|(b, _)| b)
    }

    /// What Capture (or Return) takes now.
    fn capture_now(&mut self) {
        let rect = match self.mode {
            Mode::Selection => self.selection,
            Mode::Window => self.hovered_window(),
            Mode::Screen => Some(crate::shell::screen_at(self.pointer).monitor),
        };
        if rect.is_some() {
            self.result = Some(rect);
        }
    }

    fn press(&mut self, p: POINT) {
        self.pointer = p;
        if let Some(button) = self.button_at(p) {
            match button {
                Button::Close => self.result = Some(None),
                Button::Mode(mode) => self.mode = mode,
                Button::Capture => self.capture_now(),
            }
            return;
        }
        match self.mode {
            Mode::Selection => self.drag_from = Some(p),
            Mode::Window => {
                if let Some(rect) = self.hovered_window() {
                    self.result = Some(Some(rect));
                }
            }
            Mode::Screen => self.result = Some(Some(crate::shell::screen_at(p).monitor)),
        }
    }

    fn release(&mut self, p: POINT) {
        let Some(from) = self.drag_from.take() else {
            return;
        };
        let rect = span(from, p);
        if rect.right - rect.left < 4 || rect.bottom - rect.top < 4 {
            return;
        }
        self.selection = Some(rect);
        // Win+Shift+4 takes the part as soon as it's let go; the toolbar waits for Capture.
        if !self.toolbar {
            self.result = Some(Some(rect));
        }
    }

    fn moved(&mut self, p: POINT) {
        self.pointer = p;
        if let Some(from) = self.drag_from {
            self.selection = Some(span(from, p));
        }
        self.hovered = self.button_at(p);
    }

    /// Draws the frozen screens and what's chosen over them into the buffer, then onto `dc`.
    fn paint(&self, dc: HDC) {
        let (w, h) = (self.buffer.width, self.buffer.height);
        let local = |r: RECT| RECT {
            left: r.left - self.origin.x,
            top: r.top - self.origin.y,
            right: r.right - self.origin.x,
            bottom: r.bottom - self.origin.y,
        };
        unsafe {
            let _ = BitBlt(
                self.buffer.dc,
                0,
                0,
                w,
                h,
                Some(self.frozen_dc),
                0,
                0,
                SRCCOPY,
            );
            let shade = |rect: RECT, color: (u8, u8, u8, u8)| {
                if let Some(dib) = Dib::new(1, 1) {
                    let a = color.3 as u32;
                    let pre = |c: u8| (c as u32 * a / 255) as u8;
                    dib.bytes_mut().copy_from_slice(&[
                        pre(color.2),
                        pre(color.1),
                        pre(color.0),
                        color.3,
                    ]);
                    dib.blend_onto(
                        self.buffer.dc,
                        rect.left,
                        rect.top,
                        rect.right - rect.left,
                        rect.bottom - rect.top,
                    );
                }
            };
            let frame = |rect: RECT| {
                let brush = CreateSolidBrush(windows::Win32::Foundation::COLORREF(0x00FFFFFF));
                FrameRect(self.buffer.dc, &rect, brush);
                let _ = DeleteObject(HGDIOBJ(brush.0));
            };
            match self.mode {
                Mode::Selection => {
                    if let Some(sel) = self.selection {
                        let sel = local(sel);
                        shade(sel, (255, 255, 255, 46));
                        frame(sel);
                    }
                }
                Mode::Window => {
                    if let Some(window) = self.hovered_window() {
                        shade(local(window), (40, 130, 255, 90));
                    }
                }
                Mode::Screen => {
                    let screen = local(crate::shell::screen_at(self.pointer).monitor);
                    shade(screen, (40, 130, 255, 50));
                }
            }
            // The size of the part being dragged, or where the crosshair is, beside it.
            if self.mode == Mode::Selection {
                // While dragging, or with the toolbar's selection kept, its size beside its
                // corner; otherwise where the crosshair is on its own screen.
                let gap = self.px(14.0) as i32;
                let (label, corner) = match (self.drag_from, self.selection) {
                    (Some(_), Some(sel)) => (
                        format!("{}  {}", sel.right - sel.left, sel.bottom - sel.top),
                        POINT {
                            x: self.pointer.x + gap,
                            y: self.pointer.y + gap,
                        },
                    ),
                    (None, Some(sel)) if self.toolbar => (
                        format!("{}  {}", sel.right - sel.left, sel.bottom - sel.top),
                        POINT {
                            x: sel.right - self.px(70.0) as i32,
                            y: sel.bottom + self.px(6.0) as i32,
                        },
                    ),
                    _ => {
                        let screen = crate::shell::screen_at(self.pointer).monitor;
                        (
                            format!(
                                "{}  {}",
                                self.pointer.x - screen.left,
                                self.pointer.y - screen.top
                            ),
                            POINT {
                                x: self.pointer.x + gap,
                                y: self.pointer.y + gap,
                            },
                        )
                    }
                };
                if let Some(pixmap) = self.label(&label)
                    && let Some(dib) = Dib::from_pixmap(&pixmap)
                {
                    let at = local(RECT {
                        left: corner.x,
                        top: corner.y,
                        right: 0,
                        bottom: 0,
                    });
                    dib.blend_onto(self.buffer.dc, at.left, at.top, dib.width, dib.height);
                }
            }
            if let Some(bar) = self.toolbar_rect()
                && let Some(pixmap) = self.toolbar_picture(bar)
                && let Some(dib) = Dib::from_pixmap(&pixmap)
            {
                let at = local(bar);
                dib.blend_onto(self.buffer.dc, at.left, at.top, dib.width, dib.height);
            }
            let _ = BitBlt(dc, 0, 0, w, h, Some(self.buffer.dc), 0, 0, SRCCOPY);
        }
    }

    /// A small dark tag with `text` in it.
    fn label(&self, text: &str) -> Option<Pixmap> {
        let style = text::Style {
            size: 11.0 * self.scale,
            bold: false,
        };
        let (glyphs, used) = text::render(text, &style, self.px(200.0) as u32)?;
        let pad = self.px(5.0);
        let (w, h) = (used as f32 + 2.0 * pad, glyphs.height() as f32 + pad);
        let mut canvas = Pixmap::new(w.ceil() as u32, h.ceil() as u32)?;
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        paint.set_color(Color::from_rgba8(0, 0, 0, 170));
        if let Some(shape) = rounded_rect(0.0, 0.0, w, h, self.px(4.0)) {
            canvas.fill_path(
                &shape,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
        canvas.draw_pixmap(
            pad as i32,
            (pad / 2.0) as i32,
            glyphs.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
        Some(canvas)
    }

    /// The toolbar, drawn to fill `bar`.
    fn toolbar_picture(&self, bar: RECT) -> Option<Pixmap> {
        let s = self.scale;
        let (w, h) = ((bar.right - bar.left) as f32, (bar.bottom - bar.top) as f32);
        let mut canvas = Pixmap::new(w as u32, h as u32)?;
        let id = Transform::identity();
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        if let Some(shape) = rounded_rect(0.5, 0.5, w - 1.0, h - 1.0, 12.0 * s) {
            paint.set_color(Color::from_rgba8(36, 36, 40, 240));
            canvas.fill_path(&shape, &paint, FillRule::Winding, id, None);
            paint.set_color(Color::from_rgba8(255, 255, 255, 40));
            canvas.stroke_path(
                &shape,
                &paint,
                &Stroke {
                    width: 1.0,
                    ..Stroke::default()
                },
                id,
                None,
            );
        }
        let white = |alpha: u8| {
            let mut p = Paint {
                anti_alias: true,
                ..Paint::default()
            };
            p.set_color(Color::from_rgba8(255, 255, 255, alpha));
            p
        };
        let pen = Stroke {
            width: 1.5 * s,
            line_cap: LineCap::Round,
            ..Stroke::default()
        };
        for (button, rect) in self.buttons() {
            let x = (rect.left - bar.left) as f32;
            let y = (rect.top - bar.top) as f32;
            let (bw, bh) = (
                (rect.right - rect.left) as f32,
                (rect.bottom - rect.top) as f32,
            );
            let chosen = button == Button::Mode(self.mode);
            let lit = self.hovered == Some(button);
            if button == Button::Capture {
                let color = if lit {
                    Color::from_rgba8(40, 150, 255, 255)
                } else {
                    Color::from_rgba8(10, 132, 255, 255)
                };
                paint.set_color(color);
                if let Some(shape) = rounded_rect(x, y + 4.0 * s, bw, bh - 8.0 * s, 7.0 * s) {
                    canvas.fill_path(&shape, &paint, FillRule::Winding, id, None);
                }
                let style = text::Style {
                    size: 13.0 * s,
                    bold: false,
                };
                if let Some((glyphs, used)) = text::render("Capture", &style, bw as u32) {
                    canvas.draw_pixmap(
                        (x + (bw - used as f32) / 2.0) as i32,
                        (y + (bh - glyphs.height() as f32) / 2.0) as i32,
                        glyphs.as_ref(),
                        &PixmapPaint::default(),
                        id,
                        None,
                    );
                }
                continue;
            }
            if (chosen || lit)
                && let Some(shape) = rounded_rect(x, y, bw, bh, 8.0 * s)
            {
                canvas.fill_path(
                    &shape,
                    &white(if chosen { 50 } else { 25 }),
                    FillRule::Winding,
                    id,
                    None,
                );
            }
            let (cx, cy) = (x + bw / 2.0, y + bh / 2.0);
            let mut path = PathBuilder::new();
            match button {
                Button::Close => {
                    let r = 5.0 * s;
                    path.move_to(cx - r, cy - r);
                    path.line_to(cx + r, cy + r);
                    path.move_to(cx + r, cy - r);
                    path.line_to(cx - r, cy + r);
                }
                Button::Mode(Mode::Screen) => {
                    if let Some(r) =
                        rounded_rect(cx - 10.0 * s, cy - 7.0 * s, 20.0 * s, 14.0 * s, 2.0 * s)
                    {
                        path.push_path(&r);
                    }
                }
                Button::Mode(Mode::Window) => {
                    if let Some(r) =
                        rounded_rect(cx - 9.0 * s, cy - 7.0 * s, 18.0 * s, 14.0 * s, 2.0 * s)
                    {
                        path.push_path(&r);
                    }
                    path.move_to(cx - 9.0 * s, cy - 3.0 * s);
                    path.line_to(cx + 9.0 * s, cy - 3.0 * s);
                }
                Button::Mode(Mode::Selection) => {
                    // A dashed frame.
                    let (l, t, r, b) = (cx - 9.0 * s, cy - 7.0 * s, cx + 9.0 * s, cy + 7.0 * s);
                    let dash = 3.0 * s;
                    let mut along = |x0: f32, y0: f32, x1: f32, y1: f32| {
                        let len = ((x1 - x0).powi(2) + (y1 - y0).powi(2)).sqrt();
                        let steps = (len / (dash * 2.0)).floor() as i32;
                        for i in 0..=steps {
                            let a = (i as f32 * dash * 2.0) / len;
                            let b2 = ((i as f32 * dash * 2.0 + dash) / len).min(1.0);
                            path.move_to(x0 + (x1 - x0) * a, y0 + (y1 - y0) * a);
                            path.line_to(x0 + (x1 - x0) * b2, y0 + (y1 - y0) * b2);
                        }
                    };
                    along(l, t, r, t);
                    along(r, t, r, b);
                    along(r, b, l, b);
                    along(l, b, l, t);
                }
                Button::Capture => {}
            }
            if let Some(path) = path.finish() {
                canvas.stroke_path(&path, &white(230), &pen, id, None);
            }
        }
        Some(canvas)
    }
}

fn with_overlay<R>(f: impl FnOnce(&mut Overlay) -> R) -> Option<R> {
    OVERLAY.with(|o| o.try_borrow_mut().ok()?.as_mut().map(f))
}

unsafe extern "system" fn capture_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // On screen, from the window's own coordinates.
    let point = || {
        let origin = with_overlay(|o| o.origin).unwrap_or_default();
        POINT {
            x: (lparam.0 & 0xFFFF) as i16 as i32 + origin.x,
            y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32 + origin.y,
        }
    };
    let redraw = || unsafe {
        let _ = InvalidateRect(Some(hwnd), None, false);
    };
    match message {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = unsafe { BeginPaint(hwnd, &mut ps) };
            with_overlay(|o| o.paint(dc));
            unsafe {
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_SETCURSOR => {
            let cross =
                with_overlay(|o| o.mode == Mode::Selection && o.hovered.is_none()).unwrap_or(true);
            unsafe {
                SetCursor(LoadCursorW(None, if cross { IDC_CROSS } else { IDC_ARROW }).ok());
            }
            LRESULT(1)
        }
        WM_MOUSEMOVE => {
            let p = point();
            with_overlay(|o| o.moved(p));
            redraw();
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let p = point();
            with_overlay(|o| o.press(p));
            unsafe { SetCapture(hwnd) };
            redraw();
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let p = point();
            with_overlay(|o| o.release(p));
            unsafe {
                let _ = ReleaseCapture();
            }
            redraw();
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            with_overlay(|o| o.result = Some(None));
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let key = wparam.0 as u16;
            with_overlay(|o| {
                if key == VK_ESCAPE.0 {
                    o.result = Some(None);
                } else if key == VK_SPACE.0 && o.drag_from.is_none() {
                    // Space switches between a part and the window under the pointer.
                    o.mode = if o.mode == Mode::Window {
                        Mode::Selection
                    } else {
                        Mode::Window
                    };
                } else if key == VK_RETURN.0 && o.toolbar {
                    o.capture_now();
                }
            });
            redraw();
            LRESULT(0)
        }
        // Spanning screens of different scales, the window keeps its size as it is.
        WM_DPICHANGED => LRESULT(0),
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

/// The thumbnail that slides in after a screenshot is saved.
struct Thumbnail {
    hwnd: HWND,
    surface: Option<Surface>,
    path: PathBuf,
    position: POINT,
    /// Mouse is over it: it stays.
    hovered: bool,
}

/// Not in the windows crate's list: sent once the pointer leaves after `TrackMouseEvent`.
const WM_MOUSELEAVE: u32 = 0x02A3;
const THUMBNAIL_TIMER: usize = 1;
/// How long the thumbnail stays, as on macOS.
const THUMBNAIL_MS: u32 = 5000;
/// The thumbnail's longer side, in points.
const THUMBNAIL_SIZE: f32 = 180.0;

fn thumbnail_show(picture: Pixmap, path: PathBuf, taken: RECT) {
    thumbnail_hide();
    register_classes();
    let scale = unsafe { GetDpiForSystem() } as f32 / 96.0;
    let longest = picture.width().max(picture.height()).max(1) as f32;
    let fit = (THUMBNAIL_SIZE * scale / longest).min(1.0);
    let (iw, ih) = (
        (picture.width() as f32 * fit).max(1.0),
        (picture.height() as f32 * fit).max(1.0),
    );
    let margin = 16.0 * scale;
    let (cw, ch) = (iw + 2.0 * margin, ih + 2.0 * margin);
    let Some(mut canvas) = Pixmap::new(cw.ceil() as u32, ch.ceil() as u32) else {
        return;
    };
    let id = Transform::identity();
    let mut paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    for i in 0..8 {
        let grow = (8 - i) as f32 * 1.5 * scale;
        if let Some(shape) = rounded_rect(
            margin - grow,
            margin - grow + 3.0 * scale,
            iw + 2.0 * grow,
            ih + 2.0 * grow,
            6.0 * scale + grow,
        ) {
            paint.set_color(Color::from_rgba8(0, 0, 0, 12));
            canvas.fill_path(&shape, &paint, FillRule::Winding, id, None);
        }
    }
    // The picture with rounded corners: drawn through a rounded mask.
    if let Some(shape) = rounded_rect(margin, margin, iw, ih, 6.0 * scale)
        && let Some(mut mask) = tiny_skia::Mask::new(canvas.width(), canvas.height())
    {
        mask.fill_path(&shape, FillRule::Winding, true, id);
        canvas.draw_pixmap(
            0,
            0,
            picture.as_ref(),
            &PixmapPaint {
                quality: tiny_skia::FilterQuality::Bicubic,
                ..PixmapPaint::default()
            },
            Transform::from_scale(fit, fit).post_translate(margin, margin),
            Some(&mask),
        );
        paint.set_color(Color::from_rgba8(255, 255, 255, 120));
        canvas.stroke_path(
            &shape,
            &paint,
            &Stroke {
                width: 1.0,
                ..Stroke::default()
            },
            id,
            None,
        );
    }
    let work = crate::shell::screen_at(crate::shell::centre(&taken)).work;
    let position = POINT {
        x: work.right - cw as i32 - (8.0 * scale) as i32,
        y: work.bottom - ch as i32 - (8.0 * scale) as i32,
    };
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            w!("LimaniScreenshotThumbnail"),
            w!("Screenshot"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            GetModuleHandleW(None).ok().map(Into::into),
            None,
        )
    }) else {
        return;
    };
    let surface = Surface::new(canvas.width(), canvas.height());
    if let Some(surface) = &surface {
        surface.present(hwnd, &canvas, position);
    }
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        SetTimer(Some(hwnd), THUMBNAIL_TIMER, THUMBNAIL_MS, None);
    }
    THUMBNAIL.set(Some(Thumbnail {
        hwnd,
        surface,
        path,
        position,
        hovered: false,
    }));
}

fn thumbnail_hide() {
    if let Some(thumbnail) = THUMBNAIL.take() {
        unsafe {
            let _ = KillTimer(Some(thumbnail.hwnd), THUMBNAIL_TIMER);
            let _ = ShowWindow(thumbnail.hwnd, SW_HIDE);
            let _ = DestroyWindow(thumbnail.hwnd);
        }
        drop(thumbnail.surface);
    }
}

const MENU_OPEN: usize = 1;
const MENU_SHOW: usize = 2;
const MENU_DELETE: usize = 3;

unsafe extern "system" fn thumbnail_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let path = || THUMBNAIL.with_borrow(|t| t.as_ref().map(|t| t.path.clone()));
    match message {
        WM_TIMER if wparam.0 == THUMBNAIL_TIMER => {
            // Stays while the pointer rests on it.
            let hovered = THUMBNAIL.with_borrow(|t| t.as_ref().is_some_and(|t| t.hovered));
            if !hovered {
                thumbnail_hide();
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let start = THUMBNAIL
                .with_borrow_mut(|t| t.as_mut().map(|t| !std::mem::replace(&mut t.hovered, true)));
            if start == Some(true) {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                unsafe {
                    let _ = TrackMouseEvent(&mut track);
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            THUMBNAIL.with_borrow_mut(|t| {
                if let Some(t) = t.as_mut() {
                    t.hovered = false;
                }
            });
            // A little longer, now the pointer has left.
            unsafe { SetTimer(Some(hwnd), THUMBNAIL_TIMER, 2000, None) };
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if let Some(path) = path() {
                thumbnail_hide();
                crate::shell::open(PCWSTR(HSTRING::from(path.as_os_str()).as_ptr()));
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let Some(path) = path() else {
                return LRESULT(0);
            };
            let at = THUMBNAIL
                .with_borrow(|t| t.as_ref().map(|t| t.position))
                .unwrap_or_default();
            let mut menu = crate::menu::Menu::new();
            menu.add(MENU_OPEN, "Open");
            menu.add(MENU_SHOW, "Show in File Explorer");
            menu.separator();
            menu.add(MENU_DELETE, "Delete");
            THUMBNAIL.with_borrow_mut(|t| {
                if let Some(t) = t.as_mut() {
                    t.hovered = true;
                }
            });
            let choice = crate::menu::show(
                hwnd,
                &menu,
                crate::menu::Anchor {
                    point: at,
                    align: crate::menu::Align::Left,
                    edge: crate::menu::Edge::Bottom,
                },
            );
            thumbnail_hide();
            match choice {
                MENU_OPEN => crate::shell::open(PCWSTR(HSTRING::from(path.as_os_str()).as_ptr())),
                MENU_SHOW => crate::shell::show_in_explorer(&path.to_string_lossy()),
                MENU_DELETE => {
                    let _ = std::fs::remove_file(&path);
                }
                _ => {}
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

fn register_classes() {
    static REGISTER: Once = Once::new();
    REGISTER.call_once(|| unsafe {
        let Ok(instance) = GetModuleHandleW(None) else {
            return;
        };
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(capture_proc),
            hInstance: instance.into(),
            lpszClassName: w!("LimaniCapture"),
            ..Default::default()
        });
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(thumbnail_proc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: w!("LimaniScreenshotThumbnail"),
            ..Default::default()
        });
    });
}

/// The top of the Dock's icons on the main screen, if the Dock is showing there.
fn dock_top(primary: RECT) -> Option<f32> {
    let icon = crate::with_dock(|d| d.icon_rect(0)).flatten()?;
    let on_primary = icon.left >= primary.left
        && icon.right <= primary.right
        && icon.top < primary.bottom
        && icon.top > primary.bottom - 400;
    on_primary.then_some(icon.top as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "writes screenshot-toolbar.png"]
    fn preview_toolbar() {
        let overlay = Overlay {
            origin: POINT::default(),
            buffer: Dib::new(1, 1).unwrap(),
            frozen_dc: HDC::default(),
            scale: 1.0,
            mode: Mode::Selection,
            toolbar: true,
            drag_from: None,
            selection: None,
            pointer: POINT::default(),
            windows: Vec::new(),
            hovered: Some(Button::Mode(Mode::Window)),
            result: None,
        };
        let bar = overlay.toolbar_rect().unwrap();
        overlay
            .toolbar_picture(bar)
            .unwrap()
            .save_png("screenshot-toolbar.png")
            .unwrap();
        overlay
            .label("1280  720")
            .unwrap()
            .save_png("screenshot-label.png")
            .unwrap();
    }

    #[test]
    fn a_drag_makes_the_same_part_whichever_way_it_goes() {
        let a = POINT { x: 10, y: 50 };
        let b = POINT { x: 40, y: 20 };
        let rect = span(a, b);
        assert_eq!(
            (rect.left, rect.top, rect.right, rect.bottom),
            (10, 20, 40, 50)
        );
        assert_eq!(rect, span(b, a));
        assert!(contains(&rect, POINT { x: 10, y: 20 }));
        assert!(!contains(&rect, POINT { x: 40, y: 20 }));
    }
}
