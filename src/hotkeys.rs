//! Keyboard shortcuts the dock takes over from the taskbar: Win+1…9 and Win+0 open the dock's
//! first ten apps (Win+Shift+number a new window of one), as the taskbar's do for its buttons.
//! A low-level keyboard hook catches the number before Windows does; the hook only notes the
//! key and posts a message, so typing never waits on the dock.

use std::cell::Cell;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
    VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, HHOOK, KBDLLHOOKSTRUCT, PostMessageW, SetWindowsHookExW, WH_KEYBOARD_LL,
    WM_KEYDOWN, WM_SYSKEYDOWN,
};

/// A key no keyboard has. Pressed while Win is down, it makes Windows treat Win as part of a
/// shortcut, so letting Win go doesn't open the Start menu.
const MASK_KEY: u16 = 0xE8;

thread_local! {
    static TARGET: Cell<Option<(HWND, u32)>> = const { Cell::new(None) };
    static HOOK: Cell<Option<HHOOK>> = const { Cell::new(None) };
    /// A Windows key is held.
    static WIN_DOWN: Cell<bool> = const { Cell::new(false) };
    /// The number key being held as part of a shortcut, so its repeats and release are
    /// swallowed too.
    static HELD: Cell<Option<u32>> = const { Cell::new(None) };
}

/// Starts watching the keyboard. Each shortcut posts `message` to `hwnd` with the app's place
/// in the dock (0 for Win+1) as wParam, and 1 as lParam if Shift was held.
pub fn install(hwnd: HWND, message: u32) -> bool {
    TARGET.set(Some((hwnd, message)));
    let instance = unsafe { GetModuleHandleW(None) }.ok();
    let hook =
        unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), instance.map(Into::into), 0) };
    match hook {
        Ok(hook) => {
            HOOK.set(Some(hook));
            true
        }
        Err(_) => false,
    }
}

/// The dock place a number key stands for: 1 is the first app, 0 the tenth.
fn place(vk: u32) -> Option<usize> {
    match vk {
        0x31..=0x39 => Some((vk - 0x31) as usize),
        0x30 => Some(9),
        _ => None,
    }
}

fn held(key: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(key.0 as i32) as u16 & 0x8000 != 0 }
}

/// Taps the mask key, so Windows treats the held Win key as used.
fn mask_win() {
    let key = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(MASK_KEY),
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    let inputs = [key(Default::default()), key(KEYEVENTF_KEYUP)];
    unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let next = || unsafe { CallNextHookEx(HOOK.get(), code, wparam, lparam) };
    if code < 0 {
        return next();
    }
    let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
    let vk = info.vkCode;
    let down = matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
    if vk == MASK_KEY as u32 {
        return next();
    }
    if vk == VK_LWIN.0 as u32 || vk == VK_RWIN.0 as u32 {
        WIN_DOWN.set(down);
        return next();
    }
    if HELD.get() == Some(vk) {
        // A repeat or the release of a number already used for a shortcut.
        if !down {
            HELD.set(None);
        }
        return LRESULT(1);
    }
    let Some(place) = place(vk) else {
        return next();
    };
    // Win with Ctrl or Alt and a number are other shortcuts of Windows': leave them be.
    // Windows is asked too, in case a release went unseen (as behind Ctrl+Alt+Del), so
    // numbers are never swallowed while typing.
    let win = WIN_DOWN.get() && (held(VK_LWIN) || held(VK_RWIN));
    if !down || !win || held(VK_CONTROL) || held(VK_MENU) {
        return next();
    }
    HELD.set(Some(vk));
    mask_win();
    if let Some((hwnd, message)) = TARGET.get() {
        let shift = held(VK_SHIFT);
        unsafe {
            let _ = PostMessageW(Some(hwnd), message, WPARAM(place), LPARAM(shift as isize));
        }
    }
    LRESULT(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_map_to_dock_places_like_the_taskbar() {
        assert_eq!(place(0x31), Some(0));
        assert_eq!(place(0x39), Some(8));
        assert_eq!(place(0x30), Some(9));
        assert_eq!(place(0x41), None);
    }
}
