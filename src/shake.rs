//! Shaking the mouse makes the pointer big for a moment, to find it, as on macOS. It's the real
//! pointer that grows, so it keeps up with the mouse: Windows' own pointers are swapped for big
//! arrows, and loaded again from the user's settings afterwards.
//!
//! A thread of its own does the watching. While the mouse rests it sleeps until Windows reports
//! mouse input; then it stops those reports, which a mouse can send a thousand times a second,
//! and looks where the pointer is now and then until it rests again.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread::Thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
};
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON,
};
use windows::Win32::UI::Input::{
    RAWINPUTDEVICE, RIDEV_INPUTSINK, RIDEV_REMOVE, RegisterRawInputDevices,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CopyIcon, CreateWindowExW, DefWindowProcW, DestroyCursor, DispatchMessageW,
    GetForegroundWindow, GetMessageW, HCURSOR, HICON, HWND_MESSAGE, IMAGE_CURSOR, LR_LOADFROMFILE,
    LoadImageW, MSG, OCR_APPSTARTING, OCR_CROSS, OCR_HAND, OCR_IBEAM, OCR_NORMAL, OCR_SIZEALL,
    OCR_SIZENESW, OCR_SIZENS, OCR_SIZENWSE, OCR_SIZEWE, PM_REMOVE, PeekMessageW, SPI_SETCURSORS,
    SYSTEM_CURSOR_ID, SetSystemCursor, SystemParametersInfoW, WM_INPUT,
};
use windows::core::{PCWSTR, w};

use crate::{running, win};

/// How often a moving pointer is looked at.
const LOOK: Duration = Duration::from_millis(16);
/// A pointer that hasn't moved for this long is at rest.
const REST: Duration = Duration::from_millis(400);
/// How long the pointer stays big after the last stroke of a shake.
const STAY: Duration = Duration::from_millis(600);
/// How often to see whether a full-screen game or video is still in front.
const FULLSCREEN_CHECK: Duration = Duration::from_secs(3);

/// A shake is this many strokes to and fro, each at least this many pixels, in this many
/// milliseconds.
const STROKES: usize = 4;
const STROKE: i32 = 120;
const SHAKE_MS: u64 = 800;

/// How many times its usual size the pointer is at each step of growing.
const SIZES: [f32; 6] = [1.4, 2.0, 2.7, 3.3, 3.7, 4.0];
/// The biggest pointer Windows takes.
const MAX_SIZE: f32 = 256.0;

/// The pointers that turn into the big arrow.
const POINTERS: [SYSTEM_CURSOR_ID; 10] = [
    OCR_NORMAL,
    OCR_IBEAM,
    OCR_HAND,
    OCR_APPSTARTING,
    OCR_CROSS,
    OCR_SIZEALL,
    OCR_SIZENESW,
    OCR_SIZENS,
    OCR_SIZENWSE,
    OCR_SIZEWE,
];

static ON: AtomicBool = AtomicBool::new(false);
/// Whether the pointer is big. Held while changing it, so that turning this off always has the
/// last word.
static BIG: Mutex<bool> = Mutex::new(false);
static WATCHER: OnceLock<Thread> = OnceLock::new();

/// Starts or stops looking out for shakes.
pub fn set_on(on: bool) {
    ON.store(on, Ordering::Release);
    if on {
        WATCHER
            .get_or_init(|| std::thread::spawn(watch).thread().clone())
            .unpark();
    } else {
        shrink();
    }
}

/// Puts the pointers the user chose back.
pub fn restore_pointers() {
    unsafe {
        let _ = SystemParametersInfoW(SPI_SETCURSORS, 0, None, Default::default());
    }
}

fn shrink() {
    let mut big = BIG.lock().unwrap_or_else(|e| e.into_inner());
    if std::mem::take(&mut *big) {
        restore_pointers();
    }
}

/// Shows the pointer at `size` times its usual size.
fn grow(size: f32) {
    let mut big = BIG.lock().unwrap_or_else(|e| e.into_inner());
    if !ON.load(Ordering::Acquire) {
        return;
    }
    let Some(arrow) = arrow(size) else { return };
    *big = true;
    unsafe {
        for pointer in POINTERS {
            // Windows takes over the one it's given.
            if let Ok(copy) = CopyIcon(HICON(arrow.0)) {
                let _ = SetSystemCursor(HCURSOR(copy.0), pointer);
            }
        }
        let _ = DestroyCursor(arrow);
    }
}

/// The user's own arrow, at `size` times its usual size.
fn arrow(size: f32) -> Option<HCURSOR> {
    let key = w!(r"Control Panel\Cursors");
    let mut path = [0u16; 520];
    let mut base = 32u32;
    unsafe {
        let mut len = size_of_val(&path) as u32;
        let read = RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            w!("Arrow"),
            RRF_RT_REG_SZ,
            None,
            Some(path.as_mut_ptr().cast()),
            Some(&mut len),
        );
        let mut len = size_of_val(&base) as u32;
        let _ = RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            w!("CursorBaseSize"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut base).cast()),
            Some(&mut len),
        );
        let usual = base.clamp(16, 256) as f32 * GetDpiForSystem() as f32 / 96.0;
        let side = (usual * size).min(MAX_SIZE).round() as i32;
        let from_file = |file: PCWSTR| {
            let image = LoadImageW(None, file, IMAGE_CURSOR, side, side, LR_LOADFROMFILE).ok()?;
            Some(HCURSOR(image.0))
        };
        let own = if read.is_ok() && path[0] != 0 {
            from_file(PCWSTR(path.as_ptr()))
        } else {
            None
        };
        // Without one of their own, the arrow is built into Windows, small: this is the same one.
        own.or_else(|| from_file(w!(r"C:\Windows\Cursors\aero_arrow.cur")))
    }
}

/// How long to wait before asking Windows again after it wouldn't do what was asked. The
/// thread is started once and never again, so giving up would end shaking for the session.
const RETRY: Duration = Duration::from_secs(5);

fn watch() {
    let mut window = None;
    loop {
        while !ON.load(Ordering::Acquire) {
            std::thread::park();
        }
        let Some(window) = *window.get_or_insert_with(create_window) else {
            window = None;
            std::thread::sleep(RETRY);
            continue;
        };
        if !wait_for_mouse(window) {
            std::thread::sleep(RETRY);
            continue;
        }
        if running::is_fullscreen(unsafe { GetForegroundWindow() }) {
            std::thread::sleep(FULLSCREEN_CHECK);
        } else {
            follow();
        }
    }
}

/// The window mouse input is reported to: one that only gets messages, as it doesn't answer
/// them while this thread is busy.
fn create_window() -> Option<HWND> {
    unsafe extern "system" fn procedure(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        unsafe { DefWindowProcW(h, m, w, l) }
    }
    win::register(win::bare_class(w!("LimaniShake"), procedure));
    unsafe {
        CreateWindowExW(
            Default::default(),
            w!("LimaniShake"),
            None,
            Default::default(),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            GetModuleHandleW(None).ok().map(Into::into),
            None,
        )
        .ok()
    }
}

/// Sleeps until the mouse is used. Returns false if Windows won't say when.
fn wait_for_mouse(window: HWND) -> bool {
    // The mouse, as USB numbers kinds of devices.
    let mut mouse = RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: 2,
        dwFlags: RIDEV_INPUTSINK,
        hwndTarget: window,
    };
    let size = size_of::<RAWINPUTDEVICE>() as u32;
    let mut message = MSG::default();
    unsafe {
        if RegisterRawInputDevices(&[mouse], size).is_err() {
            return false;
        }
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            DispatchMessageW(&message);
            if message.message == WM_INPUT {
                break;
            }
        }
        mouse.dwFlags = RIDEV_REMOVE;
        mouse.hwndTarget = HWND::default();
        let _ = RegisterRawInputDevices(&[mouse], size);
        while PeekMessageW(&mut message, None, WM_INPUT, WM_INPUT, PM_REMOVE).as_bool() {
            DispatchMessageW(&message);
        }
    }
    true
}

/// Follows the pointer until it rests, growing it while it's shaken.
fn follow() {
    let start = Instant::now();
    let mut shake = Shake::default();
    let mut last = win::cursor();
    let mut moved = start;
    let mut big_until = start;
    // How many steps of `SIZES` the pointer has grown.
    let mut step = 0;
    loop {
        std::thread::sleep(LOOK);
        let now = Instant::now();
        let pointer = win::cursor();
        if pointer != last {
            last = pointer;
            moved = now;
        }
        let on = ON.load(Ordering::Acquire);
        if button_down() {
            // Drawing or selecting.
            shake = Shake::default();
        } else if shake.moved_to(pointer, (now - start).as_millis() as u64) {
            big_until = now + STAY;
        }
        if on && now < big_until {
            if step < SIZES.len() {
                grow(SIZES[step]);
                step += 1;
            }
        } else if step > 0 {
            step -= 1;
            if step > 0 {
                grow(SIZES[step - 1]);
            } else {
                shrink();
            }
        } else if !on || now - moved > REST {
            return;
        }
    }
}

fn button_down() -> bool {
    [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON]
        .iter()
        .any(|key| unsafe { GetAsyncKeyState(key.0 as i32) } < 0)
}

/// The pointer's way along one axis.
#[derive(Default)]
struct Axis {
    at: Option<i32>,
    /// Where it last turned round.
    turn: i32,
    forward: Option<bool>,
}

impl Axis {
    /// Returns whether the pointer, now `at`, has just turned round after a long enough stroke.
    fn moved_to(&mut self, at: i32) -> bool {
        let Some(before) = self.at.replace(at) else {
            self.turn = at;
            return false;
        };
        if at == before {
            return false;
        }
        let forward = at > before;
        if self.forward.replace(forward).is_none_or(|f| f == forward) {
            return false;
        }
        let stroke = (before - self.turn).abs();
        self.turn = before;
        stroke >= STROKE
    }
}

#[derive(Default)]
struct Shake {
    x: Axis,
    y: Axis,
    /// When the latest strokes along each axis ended, in milliseconds.
    strokes: [VecDeque<u64>; 2],
}

impl Shake {
    /// Returns whether the pointer, now at `at`, has just finished a stroke of a shake.
    fn moved_to(&mut self, at: POINT, now: u64) -> bool {
        let turned = [self.x.moved_to(at.x), self.y.moved_to(at.y)];
        let mut shaken = false;
        for (strokes, turned) in self.strokes.iter_mut().zip(turned) {
            if turned {
                strokes.push_back(now);
                strokes.retain(|&end| now - end <= SHAKE_MS);
                shaken |= strokes.len() >= STROKES;
            }
        }
        shaken
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether a pointer going to and fro `strokes` times, `length` pixels each time in `ms`
    /// milliseconds, counts as shaken.
    fn shaken(strokes: i32, length: i32, ms: i32, vertical: bool) -> bool {
        let mut shake = Shake::default();
        (0..=strokes * ms).step_by(16).any(|t| {
            let (stroke, part) = (t / ms, (t % ms) * length / ms);
            let way = 500 + if stroke % 2 == 0 { part } else { length - part };
            let (x, y) = if vertical { (300, way) } else { (way, 300) };
            shake.moved_to(POINT { x, y }, t as u64)
        })
    }

    #[test]
    fn a_quick_shake_counts_either_way() {
        assert!(shaken(6, 300, 100, false));
        assert!(shaken(6, 300, 100, true));
    }

    #[test]
    fn ordinary_movement_does_not() {
        // Straight across, there and back, slowly to and fro, and a small wobble.
        assert!(!shaken(1, 1900, 200, false));
        assert!(!shaken(2, 800, 150, false));
        assert!(!shaken(10, 300, 400, false));
        assert!(!shaken(20, 40, 60, false));
    }
}
