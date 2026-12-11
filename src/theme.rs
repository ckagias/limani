//! Light or dark: how Limani's own Dock, menu bar and windows look. Followed from Windows'
//! mode for the taskbar and Start (which Limani stands in for), or chosen in Settings.
//!
//! Everything was first drawn dark, so most of it is white at some alpha over a dark glass:
//! `ink` gives that white in dark and a near-black in light, and `pick` the rest.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};

use tiny_skia::Color;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::core::w;

use crate::settings::Appearance;

static DARK: AtomicBool = AtomicBool::new(true);

/// Whether Limani looks dark now.
pub fn dark() -> bool {
    LOOK.get().unwrap_or_else(own_dark)
}

/// The look Limani is set to.
fn own_dark() -> bool {
    // Previews drawn by tests can be asked for in light.
    #[cfg(test)]
    if std::env::var_os("LIMANI_LIGHT").is_some() {
        return false;
    }
    DARK.load(Ordering::Relaxed)
}

thread_local! {
    /// What `dark` answers on this thread while something is drawn in a look of its own.
    static LOOK: Cell<Option<bool>> = const { Cell::new(None) };
}

/// Draws with `draw` in the dark look or the light one, whatever Limani's is.
pub fn in_look<R>(dark: bool, draw: impl FnOnce() -> R) -> R {
    let before = LOOK.replace(Some(dark));
    let drawn = draw();
    LOOK.set(before);
    drawn
}

/// Looks light or dark as `appearance` says, Windows' mode deciding for `Auto`. Returns
/// whether that changed anything, so everything showing is drawn again.
pub fn apply(appearance: Appearance) -> bool {
    let dark = match appearance {
        Appearance::Auto => windows_dark(),
        Appearance::Light => false,
        Appearance::Dark => true,
    };
    DARK.swap(dark, Ordering::Relaxed) != dark
}

/// Sets the look straight away, for the previews drawn by tests.
#[cfg(test)]
pub fn set_dark(dark: bool) {
    DARK.store(dark, Ordering::Relaxed);
}

/// Whether Windows' taskbar and Start are dark. Dark if it can't be read, as before there was
/// a choice.
pub fn windows_dark() -> bool {
    let mut light = 0u32;
    let mut size = size_of::<u32>() as u32;
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut light).cast()),
            Some(&mut size),
        )
    };
    read.is_err() || light == 0
}

/// `dark` while Limani looks dark, otherwise `light`.
pub fn pick<T>(dark: T, light: T) -> T {
    if self::dark() { dark } else { light }
}

/// The colour of text, lines and symbols at `alpha`: white in dark, a near-black in light.
pub fn ink(alpha: u8) -> Color {
    let (r, g, b) = ink_rgb();
    Color::from_rgba8(r, g, b, alpha)
}

/// The colour of text, lines and symbols, without alpha.
pub fn ink_rgb() -> (u8, u8, u8) {
    pick((255, 255, 255), (28, 28, 30))
}

/// `dark` while Limani looks dark, otherwise `light`, each red, green, blue and alpha.
pub fn rgba(dark: [u8; 4], light: [u8; 4]) -> Color {
    let [r, g, b, a] = pick(dark, light);
    Color::from_rgba8(r, g, b, a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chosen_look_is_kept_and_auto_follows_windows() {
        apply(Appearance::Light);
        assert!(!dark());
        assert_eq!(ink_rgb(), (28, 28, 30));
        assert!(!apply(Appearance::Light), "nothing changed");
        assert!(apply(Appearance::Dark));
        assert!(dark());
        assert_eq!(ink(128), Color::from_rgba8(255, 255, 255, 128));
        apply(Appearance::Auto);
        assert_eq!(dark(), windows_dark());
        set_dark(true);
    }
}
