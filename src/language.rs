//! The keyboard language, for the menu bar's input menu, as macOS shows the input source:
//! which language the app in front types in, and switching to another.

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Globalization::{
    GetLocaleInfoEx, LCIDToLocaleName, LOCALE_ALLOW_NEUTRAL_NAMES, LOCALE_SLOCALIZEDDISPLAYNAME,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, GetKeyboardLayoutList, HKL};
use windows::Win32::UI::WindowsAndMessaging::{
    GUITHREADINFO, GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId, PostMessageW,
    WM_INPUTLANGCHANGEREQUEST,
};
use windows::core::PCWSTR;

/// The window inside `window` that has the keyboard, which in some apps belongs to another
/// thread than the frame around it; `window` itself where none says.
pub fn typing(window: HWND) -> HWND {
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    let thread = unsafe { GetWindowThreadProcessId(window, None) };
    let found = thread != 0 && unsafe { GetGUIThreadInfo(thread, &mut info) }.is_ok();
    if found && !info.hwndFocus.is_invalid() {
        info.hwndFocus
    } else {
        window
    }
}

/// The keyboard layout typing into `window` uses.
pub fn of(window: HWND) -> HKL {
    unsafe { GetKeyboardLayout(GetWindowThreadProcessId(typing(window), None)) }
}

/// The keyboard layout of the window in front.
pub fn current() -> HKL {
    of(unsafe { GetForegroundWindow() })
}

/// Every keyboard layout the user has added, in Windows' order.
pub fn installed() -> Vec<HKL> {
    unsafe {
        let count = GetKeyboardLayoutList(None);
        let mut layouts = vec![HKL::default(); count.max(0) as usize];
        let got = GetKeyboardLayoutList(Some(&mut layouts));
        layouts.truncate(got.max(0) as usize);
        layouts
    }
}

/// A layout's language as a locale name, like "el-GR".
fn locale_name(layout: HKL) -> Option<Vec<u16>> {
    let language = (layout.0 as usize & 0xFFFF) as u32;
    let mut name = [0u16; 85];
    let length = unsafe { LCIDToLocaleName(language, Some(&mut name), LOCALE_ALLOW_NEUTRAL_NAMES) };
    (length > 1).then(|| name[..length as usize].to_vec())
}

/// The two-letter code the menu bar shows for `layout`, like "EN" or "EL".
pub fn code(layout: HKL) -> String {
    locale_name(layout)
        .map(|name| short_code(&String::from_utf16_lossy(&name[..name.len() - 1])))
        .unwrap_or_default()
}

/// "el-GR" becomes "EL".
fn short_code(locale: &str) -> String {
    locale.split('-').next().unwrap_or_default().to_uppercase()
}

/// The language's full name in the user's own language, like "Greek (Greece)".
pub fn name(layout: HKL) -> String {
    let Some(locale) = locale_name(layout) else {
        return String::new();
    };
    let mut text = [0u16; 128];
    let length = unsafe {
        GetLocaleInfoEx(
            PCWSTR(locale.as_ptr()),
            LOCALE_SLOCALIZEDDISPLAYNAME,
            Some(&mut text),
        )
    };
    if length <= 1 {
        return String::new();
    }
    String::from_utf16_lossy(&text[..length as usize - 1])
}

/// Asks `window` to type in `layout` from now on; with Windows' default of one language for
/// every app, that switches it everywhere. It has to be in front: asked from behind, the change
/// is lost when the app comes forward again.
pub fn switch(window: HWND, layout: HKL) {
    unsafe {
        let _ = PostMessageW(
            Some(window),
            WM_INPUTLANGCHANGEREQUEST,
            WPARAM(0),
            LPARAM(layout.0 as isize),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_the_language_part_in_capitals() {
        assert_eq!(short_code("el-GR"), "EL");
        assert_eq!(short_code("en-US"), "EN");
        assert_eq!(short_code("sr-Latn-RS"), "SR");
    }
}
