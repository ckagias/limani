//! Light or dark: how Limani's own Dock, menu bar and windows look. Followed from Windows'
//! mode for the taskbar and Start (which Limani stands in for), or chosen in Settings.
//!
//! Everything was first drawn dark, so most of it is white at some alpha over a dark glass:
//! `ink` gives that white in dark and a near-black in light, and `pick` the rest.
//!
//! The accent colour is kept here too, in the shades its uses need: see `Shades`.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use tiny_skia::Color;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::core::w;

use crate::settings::{Accent, Appearance};

static DARK: AtomicBool = AtomicBool::new(true);

/// Limani's own accent, macOS's blue: the default.
pub const BLUE: (u8, u8, u8) = (10, 132, 255);

/// The accent chosen, as 0xRRGGBB.
static ACCENT: AtomicU32 = AtomicU32::new(pack(BLUE));

/// The colour chosen behind selected text, as 0xRRGGBB, or `NONE` to follow the accent.
static HIGHLIGHT: AtomicU32 = AtomicU32::new(NONE);
/// The wallpaper's colour, taken on by the settings window, or `NONE`.
static TINT: AtomicU32 = AtomicU32::new(NONE);
const NONE: u32 = u32::MAX;
/// How much of the wallpaper's hue a tinted background takes.
const TINT_STRENGTH: f32 = 0.14;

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

/// Looks light or dark as `appearance` says, Windows' mode deciding for `Auto`, with
/// `accent`'s colour and `highlight`'s behind selected text. Returns whether that changed
/// anything, so everything showing is drawn again.
pub fn apply(appearance: Appearance, accent: Accent, highlight: Option<Accent>) -> bool {
    let dark = match appearance {
        Appearance::Auto => windows_dark(),
        Appearance::Light => false,
        Appearance::Dark => true,
    };
    let colour = pack(accent.colour().unwrap_or_else(windows_accent));
    let looked = DARK.swap(dark, Ordering::Relaxed) != dark;
    let tinted = ACCENT.swap(colour, Ordering::Relaxed) != colour;
    let marked = highlight.map_or(NONE, |h| pack(h.colour().unwrap_or_else(windows_accent)));
    let marked = HIGHLIGHT.swap(marked, Ordering::Relaxed) != marked;
    looked || tinted || marked
}

/// Behind selected text.
pub fn highlight(alpha: u8) -> Color {
    match HIGHLIGHT.load(Ordering::Relaxed) {
        NONE => accent_row(alpha),
        chosen => with_alpha(shades(unpack(chosen)).row, alpha),
    }
}

/// Takes `colour`, the wallpaper's, into the settings window's background, or none of it.
/// Returns whether that changed.
pub fn set_tint(colour: Option<(u8, u8, u8)>) -> bool {
    let colour = colour.map_or(NONE, pack);
    TINT.swap(colour, Ordering::Relaxed) != colour
}

pub fn has_tint() -> bool {
    TINT.load(Ordering::Relaxed) != NONE
}

/// `base`, a window's background, with the hue of the wallpaper's colour in it and its own
/// lightness kept, so text reads as before.
pub fn window(base: (u8, u8, u8)) -> (u8, u8, u8) {
    match TINT.load(Ordering::Relaxed) {
        NONE => base,
        tint => tinted(base, unpack(tint)),
    }
}

fn tinted(base: (u8, u8, u8), (r, g, b): (u8, u8, u8)) -> (u8, u8, u8) {
    let gray = 0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b);
    let mix = |own: u8, wall: u8| {
        (f32::from(own) + (f32::from(wall) - gray) * TINT_STRENGTH).clamp(0.0, 255.0) as u8
    };
    (mix(base.0, r), mix(base.1, g), mix(base.2, b))
}

const fn pack((r, g, b): (u8, u8, u8)) -> u32 {
    (r as u32) << 16 | (g as u32) << 8 | b as u32
}

fn unpack(colour: u32) -> (u8, u8, u8) {
    ((colour >> 16) as u8, (colour >> 8) as u8, colour as u8)
}

/// Windows' own accent colour, or Limani's blue if it can't be read.
fn windows_accent() -> (u8, u8, u8) {
    let mut abgr = 0u32;
    let mut size = size_of::<u32>() as u32;
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\DWM"),
            w!("AccentColor"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut abgr).cast()),
            Some(&mut size),
        )
    };
    if read.is_err() {
        return BLUE;
    }
    let [r, g, b, _] = abgr.to_le_bytes();
    (r, g, b)
}

/// The accent in each shade its uses need. Those that white text or symbols are drawn on are
/// darkened until the white reads, however light the colour chosen.
struct Shades {
    /// Switches, whose white knob needs less to stand out.
    bright: (u8, u8, u8),
    /// Default buttons, chosen pages and rows of lists.
    base: (u8, u8, u8),
    /// The row under the pointer and other selections.
    row: (u8, u8, u8),
    hover: (u8, u8, u8),
    pressed: (u8, u8, u8),
}

fn shades(colour: (u8, u8, u8)) -> Shades {
    // Blue as macOS has it, the shades Limani was drawn with.
    if colour == BLUE {
        return Shades {
            bright: BLUE,
            base: BLUE,
            row: (10, 98, 230),
            hover: (40, 150, 255),
            pressed: (0, 100, 210),
        };
    }
    let base = darkened(colour, 3.0);
    Shades {
        bright: darkened(colour, 1.5),
        base,
        row: darkened(scaled(base, 0.85), 4.5),
        hover: lightened(base, 0.12),
        pressed: scaled(base, 0.8),
    }
}

fn scaled((r, g, b): (u8, u8, u8), by: f32) -> (u8, u8, u8) {
    let scale = |c: u8| (c as f32 * by) as u8;
    (scale(r), scale(g), scale(b))
}

/// `colour` mixed `by` of the way to white.
fn lightened((r, g, b): (u8, u8, u8), by: f32) -> (u8, u8, u8) {
    let lighten = |c: u8| (c as f32 + (255 - c) as f32 * by) as u8;
    (lighten(r), lighten(g), lighten(b))
}

/// How far white stands out from `colour`, as WCAG's contrast ratio (1 to 21).
fn contrast_with_white((r, g, b): (u8, u8, u8)) -> f32 {
    let linear = |c: u8| {
        let c = c as f32 / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    1.05 / (0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b) + 0.05)
}

/// `colour`, darkened as far as it takes for white to stand out `least` times on it.
fn darkened(mut colour: (u8, u8, u8), least: f32) -> (u8, u8, u8) {
    while contrast_with_white(colour) < least {
        colour = scaled(colour, 0.96);
    }
    colour
}

/// `colour`, lightened as far as it takes to read as text on a dark panel. Blue is left as it is.
fn readable_on_dark(mut colour: (u8, u8, u8)) -> (u8, u8, u8) {
    while contrast_with_white(colour) > 4.3 {
        colour = lightened(colour, 0.05);
    }
    colour
}

fn current() -> Shades {
    // Previews drawn by tests can be asked for in another accent.
    #[cfg(test)]
    if let Some(colour) = std::env::var("LIMANI_ACCENT")
        .ok()
        .and_then(|key| Accent::from_key(&key))
        .and_then(Accent::colour)
    {
        return shades(colour);
    }
    shades(unpack(ACCENT.load(Ordering::Relaxed)))
}

fn with_alpha((r, g, b): (u8, u8, u8), alpha: u8) -> Color {
    Color::from_rgba8(r, g, b, alpha)
}

/// The accent behind white text or symbols: default buttons and chosen items.
pub fn accent(alpha: u8) -> Color {
    with_alpha(current().base, alpha)
}

/// The red, green and blue of `accent`, for what's painted without tiny-skia.
pub fn accent_rgb() -> (u8, u8, u8) {
    current().base
}

/// The accent of a switch that's on or a slider's filled part.
pub fn accent_switch(alpha: u8) -> Color {
    with_alpha(current().bright, alpha)
}

/// The accent of coloured text on a panel: lightened on dark until it reads, the darker shade
/// on light.
pub fn accent_text_rgb() -> (u8, u8, u8) {
    let shades = current();
    pick(readable_on_dark(shades.bright), shades.base)
}

/// The accent behind the row under the pointer and other selections.
pub fn accent_row(alpha: u8) -> Color {
    with_alpha(current().row, alpha)
}

/// The accent of a default button under the pointer.
pub fn accent_hover(alpha: u8) -> Color {
    with_alpha(current().hover, alpha)
}

/// The accent of a default button held down.
pub fn accent_pressed(alpha: u8) -> Color {
    with_alpha(current().pressed, alpha)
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
    #[test]
    fn text_on_a_dark_panel_is_lightened_only_when_dark() {
        use super::{BLUE, contrast_with_white, readable_on_dark};
        assert_eq!(readable_on_dark(BLUE), BLUE);
        for dark in [(0, 63, 146), (149, 61, 150), (0, 0, 0)] {
            assert!(contrast_with_white(readable_on_dark(dark)) <= 4.3);
        }
    }

    use super::*;

    #[test]
    fn a_chosen_look_is_kept_and_auto_follows_windows() {
        let blue = Accent::Blue;
        apply(Appearance::Light, blue, None);
        assert!(!dark());
        assert_eq!(ink_rgb(), (28, 28, 30));
        assert!(!apply(Appearance::Light, blue, None), "nothing changed");
        assert!(apply(Appearance::Dark, blue, None));
        assert!(dark());
        assert_eq!(ink(128), Color::from_rgba8(255, 255, 255, 128));
        apply(Appearance::Auto, blue, None);
        assert_eq!(dark(), windows_dark());
        assert!(
            apply(Appearance::Auto, Accent::Red, None),
            "a new accent alone"
        );
        apply(Appearance::Auto, blue, None);
        set_dark(true);
    }

    #[test]
    fn a_tinted_background_takes_the_hue_and_keeps_its_lightness() {
        assert_eq!(tinted((30, 30, 32), (128, 128, 128)), (30, 30, 32));
        let (r, g, b) = tinted((30, 30, 32), (20, 60, 200));
        assert!(b > 32 && r < 30, "{r} {g} {b}");
        let light = |(r, g, b): (u8, u8, u8)| {
            0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b)
        };
        assert!((light((r, g, b)) - light((30, 30, 32))).abs() < 4.0);
    }

    #[test]
    fn white_reads_on_every_accent() {
        let extremes = [(255, 255, 255), (255, 255, 0), (0, 0, 0), (0, 255, 255)];
        let chosen = Accent::ALL.into_iter().filter_map(Accent::colour);
        for colour in chosen.chain(extremes) {
            let shades = shades(colour);
            assert!(contrast_with_white(shades.base) >= 3.0, "{colour:?}");
            assert!(contrast_with_white(shades.row) >= 4.4, "{colour:?}");
        }
    }
}
