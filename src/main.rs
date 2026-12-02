#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod icons;
mod pins;
mod render;
mod shell;

use std::cell::{Cell, RefCell};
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
use windows::Win32::UI::Shell::{ABN_FULLSCREENAPP, ABN_STATECHANGE, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetMessageW, IDC_ARROW, KillTimer, LoadCursorW, MF_STRING, MSG,
    PostQuitMessage, RegisterClassExW, RegisterWindowMessageW, SW_HIDE, SW_SHOWNOACTIVATE,
    SW_SHOWNORMAL, SetForegroundWindow, SetTimer, ShowWindow, TPM_BOTTOMALIGN, TPM_RETURNCMD,
    TrackPopupMenu, TranslateMessage, ULW_ALPHA, USER_TIMER_MINIMUM, UpdateLayeredWindow, WM_APP,
    WM_DESTROY, WM_DISPLAYCHANGE, WM_LBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONUP, WM_SETTINGCHANGE,
    WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP,
};
use windows::core::{HSTRING, PCWSTR, w};

const MENU_QUIT: usize = 1;
const ANIMATION_TIMER: usize = 1;
const STARTUP_HIDE_TIMER: usize = 2;
const CHECK_TIMER: usize = 3;
/// Shell and settings notifications come in bursts and Explorer applies its own work area a
/// moment after announcing changes, so the dock looks once things have gone quiet.
const CHECK_MS: u32 = 500;
/// If something keeps undoing the dock's work area, it stops after this many tries in a row
/// rather than fighting forever.
const MAX_WORK_AREA_RETRIES: u32 = 4;
const SETTLE_TIMER: usize = 4;
/// After the taskbar setting changes, Explorer slides its taskbar into the new place. Hiding
/// it mid-move makes Explorer retry, resetting the work area each time and fighting the
/// dock, so the taskbar is left alone until that settles.
const SETTLE_MS: u32 = 600;
/// With auto-hide on, how long the dock stays up after launch so you can see it started.
const STARTUP_HIDE_MS: u32 = 1500;
/// Defined in Win32_UI_Controls in the windows crate; declared here to avoid that feature.
const WM_MOUSELEAVE: u32 = 0x02A3;
/// The shell's app bar notifications arrive as this message.
const WM_APPBAR: u32 = WM_APP + 1;

struct Dock {
    pins: Vec<pins::Pin>,
    layout: render::Layout,
    icons: Vec<render::Icon>,
    canvas: Pixmap,
    surface: Surface,
    position: POINT,
    frame: render::Frame,
    cursor: f32,
    tracking: bool,
    /// How magnified the icons around the cursor are.
    magnify: Animated,
    /// How far the dock has slid into view: 1 is fully shown, 0 is out of sight.
    reveal: Animated,
    animating: bool,
    last_tick: Instant,
    /// Follows the user's "Automatically hide the taskbar" setting.
    autohide: bool,
    /// Whether the dock has taken the bottom of the work area for itself.
    reserving: bool,
    /// Times in a row the dock has had to set the work area, and when it last did.
    work_area_retries: u32,
    last_work_area_set: Instant,
}

/// A value easing towards a target. The animation timer only runs while some value is still
/// moving, so the dock is back to sleeping as soon as an animation finishes.
struct Animated {
    value: f32,
    target: f32,
    up_seconds: f32,
    down_seconds: f32,
}

impl Animated {
    fn new(value: f32, up_seconds: f32, down_seconds: f32) -> Self {
        Self {
            value,
            target: value,
            up_seconds,
            down_seconds,
        }
    }

    fn settled(&self) -> bool {
        self.value == self.target
    }

    fn step(&mut self, elapsed: f32) {
        self.value = if self.target > self.value {
            (self.value + elapsed / self.up_seconds).min(self.target)
        } else {
            (self.value - elapsed / self.down_seconds).max(self.target)
        };
    }

    fn eased(&self) -> f32 {
        let t = self.value;
        t * t * (3.0 - 2.0 * t)
    }
}

impl Dock {
    fn settled(&self) -> bool {
        self.magnify.settled() && self.reveal.settled()
    }

    fn shown(&self) -> bool {
        self.reveal.value == 1.0
    }

    fn redraw(&mut self, hwnd: HWND) {
        self.frame = self.layout.frame(self.cursor, self.magnify.eased());
        let drop = (1.0 - self.reveal.eased()) * self.layout.hidden_drop();
        render::draw(
            &mut self.canvas,
            &self.layout,
            &self.frame,
            &self.icons,
            drop,
            self.autohide,
        );
        self.surface.present(hwnd, &self.canvas, self.position);
    }

    fn start_animating(&mut self, hwnd: HWND) {
        if !self.animating && !self.settled() {
            self.animating = true;
            self.last_tick = Instant::now();
            unsafe { SetTimer(Some(hwnd), ANIMATION_TIMER, USER_TIMER_MINIMUM, None) };
        }
    }

    fn tick(&mut self, hwnd: HWND) {
        let now = Instant::now();
        let elapsed = now.duration_since(self.last_tick).as_secs_f32();
        self.last_tick = now;
        self.magnify.step(elapsed);
        self.reveal.step(elapsed);
        if self.settled() {
            self.animating = false;
            unsafe {
                let _ = KillTimer(Some(hwnd), ANIMATION_TIMER);
            }
        }
        self.redraw(hwnd);
    }

    fn pointer_entered(&mut self, hwnd: HWND, x: i32) {
        self.cursor = x as f32;
        self.magnify.target = 1.0;
        self.reveal.target = 1.0;
        self.start_animating(hwnd);
        self.redraw(hwnd);
    }

    fn pointer_left(&mut self, hwnd: HWND) {
        self.tracking = false;
        self.magnify.target = 0.0;
        if self.autohide {
            self.reveal.target = 0.0;
        }
        self.start_animating(hwnd);
    }
}

thread_local! {
    static DOCK: RefCell<Option<Dock>> = const { RefCell::new(None) };
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
}

/// Runs `f` on the dock if it exists and isn't already in use further up the stack. Some
/// Win32 calls send messages straight back into the window procedure, so a nested message
/// is skipped rather than allowed to panic on a double borrow.
fn with_dock<R>(f: impl FnOnce(&mut Dock) -> R) -> Option<R> {
    DOCK.with(|cell| {
        let mut dock = cell.try_borrow_mut().ok()?;
        dock.as_mut().map(f)
    })
}

fn main() -> windows::core::Result<()> {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        shell::show_taskbar_now();
        default_hook(info);
    }));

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
        let canvas =
            Pixmap::new(layout.width(), layout.window_height()).expect("dock size is valid");
        let frame = layout.rest();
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
        TASKBAR_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));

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

        DOCK.with_borrow_mut(|dock| {
            *dock = Some(Dock {
                pins,
                layout,
                icons,
                canvas,
                surface,
                position: POINT::default(),
                frame,
                cursor: 0.0,
                tracking: false,
                magnify: Animated::new(0.0, 0.15, 0.2),
                reveal: Animated::new(1.0, 0.2, 0.25),
                animating: false,
                last_tick: Instant::now(),
                autohide: shell::taskbar_autohides(),
                reserving: false,
                work_area_retries: 0,
                last_work_area_set: Instant::now(),
            })
        });

        shell::register_appbar(hwnd, WM_APPBAR);
        shell::hide_taskbar();
        fit_to_screen(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetTimer(Some(hwnd), STARTUP_HIDE_TIMER, STARTUP_HIDE_MS, None);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

/// Places the dock on the primary screen and follows the taskbar auto-hide setting. With
/// auto-hide off, the hidden taskbar still holds its strip of the work area, so the dock
/// claims the bottom of the screen for itself instead and maximized windows stop above it.
fn fit_to_screen(hwnd: HWND) {
    let autohide = shell::taskbar_autohides();
    let screen = shell::primary_screen();
    let Some((reserved, width, height, reserving, retries)) = with_dock(|d| {
        if d.last_work_area_set.elapsed().as_secs() >= 5 {
            d.work_area_retries = 0;
        }
        (
            d.layout.reserved() as i32,
            d.layout.width() as i32,
            d.layout.window_height() as i32,
            d.reserving,
            d.work_area_retries,
        )
    }) else {
        return;
    };

    let wanted_bottom = if autohide {
        screen.monitor.bottom
    } else {
        screen.monitor.bottom - reserved
    };
    // With auto-hide on, the shell manages the work area; only undo what the dock took.
    if (!autohide || reserving)
        && screen.work.bottom != wanted_bottom
        && retries < MAX_WORK_AREA_RETRIES
    {
        with_dock(|d| {
            d.work_area_retries += 1;
            d.last_work_area_set = Instant::now();
        });
        shell::set_work_area(RECT {
            bottom: wanted_bottom,
            ..screen.work
        });
    }

    with_dock(|d| {
        let switched = d.autohide != autohide;
        d.autohide = autohide;
        d.reserving = !autohide;
        d.position = POINT {
            x: screen.work.left + (screen.work.right - screen.work.left - width) / 2,
            y: screen.monitor.bottom - height,
        };
        if switched {
            d.reveal.target = if autohide && !d.tracking { 0.0 } else { 1.0 };
            d.start_animating(hwnd);
        }
        d.redraw(hwnd);
    });
}

/// Looks at the screen once the current burst of notifications has gone quiet. Setting the
/// timer again pushes the check back.
fn check_soon(hwnd: HWND) {
    unsafe { SetTimer(Some(hwnd), CHECK_TIMER, CHECK_MS, None) };
}

fn check(hwnd: HWND) {
    let switched = with_dock(|d| d.autohide != shell::taskbar_autohides()).unwrap_or(false);
    if switched {
        // Let Explorer finish moving its taskbar for the new setting before hiding it again.
        shell::restore_taskbar();
        unsafe { SetTimer(Some(hwnd), SETTLE_TIMER, SETTLE_MS, None) };
    } else {
        fit_to_screen(hwnd);
    }
}

fn shut_down(hwnd: HWND) {
    shell::restore_taskbar();
    shell::unregister_appbar(hwnd);
    if with_dock(|d| d.reserving).unwrap_or(false) {
        // Hand back exactly the area the shell itself would leave free.
        let screen = shell::primary_screen();
        let bottom = shell::taskbar_top().unwrap_or(screen.monitor.bottom);
        shell::set_work_area(RECT {
            bottom,
            ..screen.work
        });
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
    let path = with_dock(|d| d.pins.get(index).map(|pin| pin.path.clone())).flatten();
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
                with_dock(|d| d.shown().then(|| d.layout.hit(&d.frame, x, y)).flatten()).flatten();
            if let Some(index) = hit {
                launch(index);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, _) = cursor_from(lparam);
            let start_tracking = with_dock(|d| {
                d.pointer_entered(hwnd, x);
                !std::mem::replace(&mut d.tracking, true)
            })
            .unwrap_or(false);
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
            with_dock(|d| d.pointer_left(hwnd));
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == ANIMATION_TIMER => {
            with_dock(|d| d.tick(hwnd));
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == STARTUP_HIDE_TIMER => {
            unsafe {
                let _ = KillTimer(Some(hwnd), STARTUP_HIDE_TIMER);
            }
            with_dock(|d| {
                if d.autohide && !d.tracking {
                    d.reveal.target = 0.0;
                    d.start_animating(hwnd);
                }
            });
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == SETTLE_TIMER => {
            unsafe {
                let _ = KillTimer(Some(hwnd), SETTLE_TIMER);
            }
            shell::hide_taskbar();
            with_dock(|d| d.work_area_retries = 0);
            fit_to_screen(hwnd);
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == CHECK_TIMER => {
            unsafe {
                let _ = KillTimer(Some(hwnd), CHECK_TIMER);
            }
            check(hwnd);
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            show_menu(hwnd);
            LRESULT(0)
        }
        WM_APPBAR => {
            match wparam.0 as u32 {
                ABN_STATECHANGE => check_soon(hwnd),
                ABN_FULLSCREENAPP => unsafe {
                    let fullscreen = lparam.0 != 0;
                    let _ = ShowWindow(
                        hwnd,
                        if fullscreen {
                            SW_HIDE
                        } else {
                            SW_SHOWNOACTIVATE
                        },
                    );
                },
                _ => {}
            }
            LRESULT(0)
        }
        // Explorer doesn't always say what changed when it recalculates the work area, so
        // every settings change gets a look; when nothing differs this does nothing.
        WM_SETTINGCHANGE => {
            check_soon(hwnd);
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            check_soon(hwnd);
            LRESULT(0)
        }
        message if message == TASKBAR_CREATED.get() => {
            // Explorer restarted: it has a new taskbar to hide and has forgotten the app bar.
            shell::register_appbar(hwnd, WM_APPBAR);
            shell::hide_taskbar();
            fit_to_screen(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            shut_down(hwnd);
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}
