//! The user's dock settings, kept in `%APPDATA%\Limani\settings.ini` as `key = value` lines.
//! The file can be edited by hand; the dock watches it and applies changes as they're saved.

use std::path::PathBuf;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FindCloseChangeNotification,
    FindFirstChangeNotificationW, FindNextChangeNotification,
};
use windows::core::HSTRING;

pub const ICON_SIZES: [(&str, f32); 3] = [("Small", 32.0), ("Medium", 40.0), ("Large", 52.0)];
pub const MAGNIFICATIONS: [(&str, f32); 3] = [("Off", 1.0), ("Low", 1.35), ("High", 1.75)];

const MIN_ICON: f32 = 16.0;
const MAX_ICON: f32 = 128.0;
const MIN_MAGNIFY: f32 = 1.0;
const MAX_MAGNIFY: f32 = 3.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// Resting icon size in pixels at 100% display scaling.
    pub icon_size: f32,
    /// Size of the icon under the pointer relative to its resting size; 1 turns it off.
    pub magnification: f32,
    /// The menu bar shows only on the desktop, sliding down over apps when the pointer
    /// reaches the top of the screen, and takes no room from them.
    pub hide_menu_bar: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            icon_size: 40.0,
            magnification: 1.75,
            hide_menu_bar: true,
        }
    }
}

impl Settings {
    /// Reads the settings file. Missing or unreadable values keep their defaults, and a
    /// missing file is created so there's something to open and edit.
    pub fn load() -> Self {
        let Some(path) = path() else {
            return Self::default();
        };
        match std::fs::read_to_string(&path) {
            Ok(text) => Self::parse(&text),
            Err(_) => {
                let settings = Self::default();
                settings.save();
                settings
            }
        }
    }

    fn parse(text: &str) -> Self {
        let mut settings = Self::default();
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with(['#', ';', '[']) {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let Ok(value) = value.trim().parse::<f32>() else {
                continue;
            };
            if !value.is_finite() {
                continue;
            }
            match key.trim() {
                "icon_size" => settings.icon_size = value.clamp(MIN_ICON, MAX_ICON),
                "magnification" => settings.magnification = value.clamp(MIN_MAGNIFY, MAX_MAGNIFY),
                "hide_menu_bar" => settings.hide_menu_bar = value != 0.0,
                _ => {}
            }
        }
        settings
    }

    fn to_text(self) -> String {
        format!(
            "# Limani dock settings. Changes apply as soon as the file is saved.\n\
             \n\
             # Resting icon size in pixels at 100% display scaling ({MIN_ICON}-{MAX_ICON}).\n\
             icon_size = {}\n\
             \n\
             # Size of the icon under the pointer relative to its resting size\n\
             # ({MIN_MAGNIFY}-{MAX_MAGNIFY}). 1 turns magnification off.\n\
             magnification = {}\n\
             \n\
             # 1: the menu bar shows on the desktop, and over apps only when the pointer\n\
             # reaches the top of the screen. 0: it always shows, and windows fit below it.\n\
             hide_menu_bar = {}\n",
            self.icon_size,
            self.magnification,
            u8::from(self.hide_menu_bar)
        )
    }

    pub fn save(self) {
        let Some(path) = path() else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, self.to_text());
    }
}

pub fn path() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    Some(PathBuf::from(appdata).join("Limani").join("settings.ini"))
}

/// Signals an event handle whenever something in the settings folder changes.
pub struct SettingsWatch {
    pub event: HANDLE,
}

impl SettingsWatch {
    pub fn new() -> Option<Self> {
        let dir = path()?.parent()?.to_path_buf();
        std::fs::create_dir_all(&dir).ok()?;
        let event = unsafe {
            FindFirstChangeNotificationW(
                &HSTRING::from(dir.as_path()),
                false,
                FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_FILE_NAME,
            )
        }
        .ok()?;
        Some(Self { event })
    }

    /// Asks for the next change. Each notification fires once, so this runs after every one.
    pub fn arm(&self) {
        unsafe {
            let _ = FindNextChangeNotification(self.event);
        }
    }
}

impl Drop for SettingsWatch {
    fn drop(&mut self) {
        unsafe {
            let _ = FindCloseChangeNotification(self.event);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_settings_read_back_the_same() {
        let settings = Settings {
            icon_size: 52.0,
            magnification: 1.35,
            hide_menu_bar: false,
        };
        assert_eq!(Settings::parse(&settings.to_text()), settings);
    }

    #[test]
    fn bad_values_fall_back_or_are_clamped() {
        let settings = Settings::parse("icon_size = huge\nmagnification = 9\nother = 1\n");
        assert_eq!(settings.icon_size, Settings::default().icon_size);
        assert_eq!(settings.magnification, MAX_MAGNIFY);
    }
}
