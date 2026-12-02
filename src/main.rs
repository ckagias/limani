#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod icons;
mod pins;
mod render;

use std::cell::RefCell;
use std::time::Instant;

use tiny_skia::Pixmap;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, HBITMAP,
    HDC, HGDIOBJ, ReleaseDC, SelectObject,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetMessageW, IDC_ARROW, KillTimer, LoadCursorW, MF_STRING, MSG,
    PostQuitMessage, RegisterClassExW, SPI_GETWORKAREA, SW_SHOWNOACTIVATE, SW_SHOWNORMAL,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetForegroundWindow, SetTimer, ShowWindow,
    SystemParametersInfoW, TPM_BOTTOMALIGN, TPM_RETURNCMD, TrackPopupMenu, TranslateMessage,
    ULW_ALPHA, USER_TIMER_MINIMUM, UpdateLayeredWindow, WM_DESTROY, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_RBUTTONUP, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{HSTRING, PCWSTR, w};

const MENU_QUIT: usize = 1;
const ANIMATION_TIMER: usize = 1;
/// Defined in Win32_UI_Controls in the windows crate; declared here to avoid that feature.
const WM_MOUSELEAVE: u32 = 0x02A3;
const GROW_SECONDS: f32 = 0.15;
const SHRINK_SECONDS: f32 = 0.2;

struct Dock {
    pins: Vec<pins::Pin>,
    layout: render::Layout,
    icons: Vec<render::Icon>,
    canvas: Pixmap,
    surface: Surface,
    position: POINT,
    frame: render::Frame,
    hover: Hover,
}

/// Magnification state. The timer only runs while `amount` is moving towards `target`,
/// so the dock is back to sleeping as soon as an animation finishes.
struct Hover {
    cursor: f32,
    amount: f32,
    target: f32,
    tracking: bool,
    animating: bool,
    last_tick: Instant,
}

impl Dock {
    fn redraw(&mut self, hwnd: HWND) {
        let amount = smoothstep(self.hover.amount);
        self.frame = self.layout.frame(self.hover.cursor, amount);
        render::draw(&mut self.canvas, &self.layout, &self.frame, &self.icons);
        self.surface.present(hwnd, &self.canvas, self.position);
    }

    fn animate_towards(&mut self, hwnd: HWND, target: f32) {
        self.hover.target = target;
        if self.hover.amount != target && !self.hover.animating {
            self.hover.animating = true;
            self.hover.last_tick = Instant::now();
            unsafe { SetTimer(Some(hwnd), ANIMATION_TIMER, USER_TIMER_MINIMUM, None) };
        }
    }

    fn tick(&mut self, hwnd: HWND) {
        let now = Instant::now();
        let elapsed = now.duration_since(self.hover.last_tick).as_secs_f32();
        self.hover.last_tick = now;
        let hover = &mut self.hover;
        hover.amount = if hover.target > hover.amount {
            (hover.amount + elapsed / GROW_SECONDS).min(hover.target)
        } else {
            (hover.amount - elapsed / SHRINK_SECONDS).max(hover.target)
        };
        if hover.amount == hover.target {
            hover.animating = false;
            unsafe {
                let _ = KillTimer(Some(hwnd), ANIMATION_TIMER);
            }
        }
        self.redraw(hwnd);
    }
}

fn smoothstep(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

thread_local! {
    static DOCK: RefCell<Option<Dock>> = const { RefCell::new(None) };
}

fn main() -> windows::core::Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;

        let scale = GetDpiForSystem() as f32 / 96.0;
        let pins = pins::taskbar_pins();
        let layout = render::Layout::new(pins.len(), scale);
        let icons: Vec<render::Icon> = pins
            .iter()
            .map(|pin| render::Icon {
                small: icons::load(&pin.path, layout.icon),
                large: icons::load(&pin.path, layout.big),
            })
            .collect();
        let mut canvas = Pixmap::new(layout.width(), layout.height()).expect("dock size is valid");
        let frame = layout.rest();
        render::draw(&mut canvas, &layout, &frame, &icons);
        let surface = Surface::new(canvas.width(), canvas.height()).expect("drawing surface");

        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(window_proc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: w!("LimaniDock"),
            ..Default::default()
        };
        RegisterClassExW(&class);

        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            w!("LimaniDock"),
            w!("Limani"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )?;

        let position = dock_position(&layout, scale);
        surface.present(hwnd, &canvas, position);
        DOCK.with_borrow_mut(|dock| {
            *dock = Some(Dock {
                pins,
                layout,
                icons,
                canvas,
                surface,
                position,
                frame,
                hover: Hover {
                    cursor: 0.0,
                    amount: 0.0,
                    target: 0.0,
                    tracking: false,
                    animating: false,
                    last_tick: Instant::now(),
                },
            })
        });
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

fn dock_position(layout: &render::Layout, scale: f32) -> POINT {
    let mut work = RECT::default();
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some((&raw mut work).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    let margin = (8.0 * scale).round() as i32;
    POINT {
        x: work.left + (work.right - work.left - layout.width() as i32) / 2,
        y: work.bottom - layout.height() as i32 - margin,
    }
}

/// A memory DC holding a DIB section the size of the window, made once and reused for every
/// frame so hovering doesn't allocate GDI objects on each mouse move.
struct Surface {
    memory: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut u8,
    width: i32,
    height: i32,
}

impl Surface {
    fn new(width: u32, height: u32) -> Option<Self> {
        let (width, height) = (width as i32, height as i32);
        unsafe {
            let screen = GetDC(None);
            let memory = CreateCompatibleDC(Some(screen));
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
            let Ok(bitmap) =
                CreateDIBSection(Some(memory), &info, DIB_RGB_COLORS, &mut bits, None, 0)
            else {
                let _ = DeleteDC(memory);
                return None;
            };
            let previous = SelectObject(memory, HGDIOBJ(bitmap.0));
            Some(Self {
                memory,
                bitmap,
                previous,
                bits: bits.cast(),
                width,
                height,
            })
        }
    }

    fn present(&self, hwnd: HWND, canvas: &Pixmap, position: POINT) {
        let len = (self.width * self.height * 4) as usize;
        let target = unsafe { std::slice::from_raw_parts_mut(self.bits, len) };
        for (dst, src) in target
            .chunks_exact_mut(4)
            .zip(canvas.data().chunks_exact(4))
        {
            dst.copy_from_slice(&[src[2], src[1], src[0], src[3]]);
        }

        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let size = SIZE {
            cx: self.width,
            cy: self.height,
        };
        let source = POINT::default();
        unsafe {
            let screen = GetDC(None);
            let _ = UpdateLayeredWindow(
                hwnd,
                Some(screen),
                Some(&position),
                Some(&size),
                Some(self.memory),
                Some(&source),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
            ReleaseDC(None, screen);
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.memory, self.previous);
            let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
            let _ = DeleteDC(self.memory);
        }
    }
}

fn launch(index: usize) {
    let path = DOCK.with_borrow(|dock| {
        dock.as_ref()
            .and_then(|dock| dock.pins.get(index))
            .map(|pin| pin.path.clone())
    });
    if let Some(path) = path {
        unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                &HSTRING::from(path.as_os_str()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            );
        }
    }
}

fn show_menu(hwnd: HWND) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(menu, MF_STRING, MENU_QUIT, w!("Quit Limani"));
        let mut cursor = POINT::default();
        let _ = GetCursorPos(&mut cursor);
        let _ = SetForegroundWindow(hwnd);
        let choice = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_BOTTOMALIGN,
            cursor.x,
            cursor.y,
            None,
            hwnd,
            None,
        );
        let _ = DestroyMenu(menu);
        if choice.0 as usize == MENU_QUIT {
            let _ = DestroyWindow(hwnd);
        }
    }
}

fn cursor_from(lparam: LPARAM) -> (i32, i32) {
    let x = (lparam.0 & 0xFFFF) as u16 as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
    (x, y)
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_LBUTTONUP => {
            let (x, y) = cursor_from(lparam);
            let hit =
                DOCK.with_borrow(|dock| dock.as_ref().and_then(|d| d.layout.hit(&d.frame, x, y)));
            if let Some(index) = hit {
                launch(index);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, _) = cursor_from(lparam);
            let start_tracking = DOCK.with_borrow_mut(|dock| {
                let Some(dock) = dock.as_mut() else {
                    return false;
                };
                dock.hover.cursor = x as f32;
                dock.animate_towards(hwnd, 1.0);
                dock.redraw(hwnd);
                !std::mem::replace(&mut dock.hover.tracking, true)
            });
            if start_tracking {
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
            DOCK.with_borrow_mut(|dock| {
                if let Some(dock) = dock.as_mut() {
                    dock.hover.tracking = false;
                    dock.animate_towards(hwnd, 0.0);
                }
            });
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == ANIMATION_TIMER => {
            DOCK.with_borrow_mut(|dock| {
                if let Some(dock) = dock.as_mut() {
                    dock.tick(hwnd);
                }
            });
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            show_menu(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}
