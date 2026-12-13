//! Peek: while the pointer rests on a window preview, Windows shows that window where it
//! stands, or would come back to if minimized, and turns the others to outlines, as on its
//! taskbar. The call is Windows' own but undocumented, so it's looked up as it's needed.

use std::ffi::c_void;
use std::sync::OnceLock;

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{DWMWA_EXCLUDED_FROM_PEEK, DwmSetWindowAttribute};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::UI::WindowsAndMessaging::{
    GW_HWNDNEXT, GWL_EXSTYLE, GetTopWindow, GetWindow, GetWindowLongW, WS_EX_TOPMOST,
};
use windows::core::{BOOL, HRESULT, PCSTR, w};

/// `DwmpActivateLivePreview`: on or off, the window to show, one more to leave as it is, what
/// asked for it, and a rectangle that isn't used.
type LivePreview = unsafe extern "system" fn(BOOL, HWND, HWND, i32, *const c_void) -> HRESULT;

/// What asked: a taskbar preview.
const FROM_PREVIEWS: i32 = 3;

fn live_preview() -> Option<LivePreview> {
    static FOUND: OnceLock<Option<LivePreview>> = OnceLock::new();
    *FOUND.get_or_init(|| unsafe {
        let library = LoadLibraryW(w!("dwmapi.dll")).ok()?;
        // It has no name, only a number.
        let found = GetProcAddress(library, PCSTR(113 as *const u8))?;
        Some(std::mem::transmute::<
            unsafe extern "system" fn() -> isize,
            LivePreview,
        >(found))
    })
}

#[derive(Default)]
pub struct Peek {
    /// The window on show.
    shown: Option<HWND>,
    /// The window to show once the pointer has rested on its preview.
    waiting: Option<HWND>,
}

impl Peek {
    pub fn showing(&self) -> bool {
        self.shown.is_some()
    }

    /// The pointer rests on `window`'s preview. Returns whether the wait for it starts now:
    /// the previews are drawn again whenever windows change, which mustn't start it over.
    pub fn wait_for(&mut self, window: HWND) -> bool {
        self.waiting.replace(window) != Some(window)
    }

    /// Shows `window` as it stands, leaving `previews` and Limani's other windows on top.
    pub fn show(&mut self, window: HWND, previews: HWND) {
        self.waiting = None;
        if self.shown == Some(window) {
            return;
        }
        let Some(live_preview) = live_preview() else {
            return;
        };
        keep_own_windows();
        let on = unsafe {
            live_preview(
                true.into(),
                window,
                previews,
                FROM_PREVIEWS,
                std::ptr::null(),
            )
        };
        if on.is_ok() {
            self.shown = Some(window);
        }
    }

    pub fn hide(&mut self) {
        self.waiting = None;
        if self.shown.take().is_some() {
            end();
        }
    }
}

/// Puts every window back as it was.
pub fn end() {
    if let Some(live_preview) = live_preview() {
        unsafe {
            let _ = live_preview(
                false.into(),
                HWND::default(),
                HWND::default(),
                FROM_PREVIEWS,
                std::ptr::null(),
            );
        }
    }
}

/// Keeps the Dock, the menu bar and Limani's panels as they are during a peek: all its
/// windows that are always on top.
fn keep_own_windows() {
    let mut next = unsafe { GetTopWindow(None) }.ok();
    while let Some(window) = next {
        let style = unsafe { GetWindowLongW(window, GWL_EXSTYLE) } as u32;
        if style & WS_EX_TOPMOST.0 != 0
            && crate::running::is_own(window)
            && crate::running::class_name(window).starts_with("Limani")
        {
            let keep = BOOL::from(true);
            unsafe {
                let _ = DwmSetWindowAttribute(
                    window,
                    DWMWA_EXCLUDED_FROM_PEEK,
                    (&raw const keep).cast(),
                    size_of::<BOOL>() as u32,
                );
            }
        }
        next = unsafe { GetWindow(window, GW_HWNDNEXT) }.ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::{COLORREF, LPARAM, LRESULT, WPARAM};
    use windows::Win32::Graphics::Dwm::DwmFlush;
    use windows::Win32::Graphics::Gdi::{CreateSolidBrush, GetDC, GetPixel, ReleaseDC};
    use windows::Win32::UI::WindowsAndMessaging::{
        DefWindowProcW, DestroyWindow, DispatchMessageW, IsIconic, MSG, PM_REMOVE, PeekMessageW,
        SW_MINIMIZE, SW_SHOWNOACTIVATE, ShowWindow, WINDOW_EX_STYLE, WNDCLASSEXW, WS_EX_APPWINDOW,
        WS_EX_TOOLWINDOW,
    };
    use windows::core::PCWSTR;

    unsafe extern "system" fn plain(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
    }

    /// Lets the windows paint and the compositor catch up.
    fn settle() {
        let start = std::time::Instant::now();
        while start.elapsed().as_millis() < 900 {
            let mut message = MSG::default();
            unsafe {
                while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&message);
                }
                let _ = DwmFlush();
            }
        }
    }

    /// A window filled with `colour` (0x00BBGGRR).
    fn block(style: WINDOW_EX_STYLE, class: PCWSTR, colour: u32, side: i32) -> HWND {
        crate::win::register(WNDCLASSEXW {
            hbrBackground: unsafe { CreateSolidBrush(COLORREF(colour)) },
            ..crate::win::bare_class(class, plain)
        });
        let window = crate::win::popup_at(style, class, class, 200, 200, side, side).unwrap();
        unsafe {
            let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
        }
        window
    }

    fn pixel(x: i32, y: i32) -> u32 {
        unsafe {
            let screen = GetDC(None);
            let colour = GetPixel(screen, x, y).0;
            ReleaseDC(None, screen);
            colour
        }
    }

    #[test]
    fn drawing_the_previews_again_leaves_the_wait_running() {
        let (one, other) = (HWND(1 as _), HWND(2 as _));
        let mut peek = Peek::default();
        assert!(peek.wait_for(one));
        assert!(!peek.wait_for(one));
        assert!(peek.wait_for(other));
        peek.hide();
        assert!(peek.wait_for(other));
    }

    /// Peeks at a red window, first covered by a blue one and then minimized behind it, and
    /// reads one pixel each time. The other windows turn to outlines for a moment.
    /// `cargo test peek_shows_covered_and_minimized_windows -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn peek_shows_covered_and_minimized_windows() {
        unsafe {
            let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
                windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
            );
        }
        let red = block(WS_EX_APPWINDOW, w!("PeekTestRed"), 0x0000FF, 300);
        // Always on top, so it stands over whatever is open.
        let style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
        let blue = block(style, w!("PeekTestBlue"), 0xFF0000, 600);
        settle();
        let mut peek = Peek::default();
        let mut look = |name: &str| {
            let before = pixel(350, 350);
            peek.show(red, HWND::default());
            let on = peek.showing();
            settle();
            let during = pixel(350, 350);
            peek.hide();
            settle();
            let after = pixel(350, 350);
            println!(
                "{name}: on {on}, before {before:06x}, during {during:06x}, after {after:06x}"
            );
            (during, after)
        };
        let covered = look("covered");
        unsafe {
            let _ = ShowWindow(red, SW_MINIMIZE);
        }
        settle();
        assert!(unsafe { IsIconic(red) }.as_bool());
        let minimized = look("minimized");
        unsafe {
            let _ = DestroyWindow(red);
            let _ = DestroyWindow(blue);
        }
        assert_eq!(covered, (0x0000FF, 0xFF0000), "covered");
        assert_eq!(minimized, (0x0000FF, 0xFF0000), "minimized");
    }
}
