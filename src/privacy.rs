//! Which apps are using the microphone or camera right now, for the menu bar's privacy dots
//! (orange for the microphone, green for the camera, as on macOS). Windows records each
//! app's use under CapabilityAccessManager\ConsentStore: an app whose last use has started
//! but not stopped is using it now. A registry watch says when that changes.

use windows::Win32::Foundation::{HANDLE, WIN32_ERROR};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_NOTIFY, KEY_READ, REG_NOTIFY_CHANGE_LAST_SET,
    REG_NOTIFY_CHANGE_NAME, RRF_RT_REG_QWORD, RegCloseKey, RegEnumKeyExW, RegGetValueW,
    RegNotifyChangeKeyValue, RegOpenKeyExW,
};
use windows::Win32::System::Threading::CreateEventW;
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

const STORE: PCWSTR =
    w!(r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore");

/// The apps using the microphone and the camera, by name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InUse {
    pub microphone: Vec<String>,
    pub camera: Vec<String>,
}

pub fn in_use() -> InUse {
    InUse {
        microphone: users(r"microphone"),
        camera: users(r"webcam"),
    }
}

fn open(path: &str) -> Option<HKEY> {
    let mut key = HKEY::default();
    let path = HSTRING::from(path);
    unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, &path, None, KEY_READ, &mut key) }
        .ok()
        .ok()?;
    Some(key)
}

/// The subkeys of `key`.
fn subkeys(key: HKEY) -> Vec<String> {
    let mut names = Vec::new();
    for index in 0.. {
        let mut buffer = [0u16; 512];
        let mut len = buffer.len() as u32;
        let result = unsafe {
            RegEnumKeyExW(
                key,
                index,
                Some(PWSTR(buffer.as_mut_ptr())),
                &mut len,
                None,
                None,
                None,
                None,
            )
        };
        if result != WIN32_ERROR(0) {
            break;
        }
        names.push(String::from_utf16_lossy(&buffer[..len as usize]));
    }
    names
}

/// Whether the app under `key`\`name` is using the device now.
fn using(key: HKEY, name: &str) -> bool {
    let read = |value: PCWSTR| {
        let mut data = 0u64;
        let mut size = size_of::<u64>() as u32;
        let found = unsafe {
            RegGetValueW(
                key,
                &HSTRING::from(name),
                value,
                RRF_RT_REG_QWORD,
                None,
                Some((&raw mut data).cast()),
                Some(&mut size),
            )
        };
        (found == WIN32_ERROR(0)).then_some(data)
    };
    read(w!("LastUsedTimeStart")).is_some_and(|start| start != 0)
        && read(w!("LastUsedTimeStop")) == Some(0)
}

/// The names of the apps using `device` (the ConsentStore's name for it) now.
fn users(device: &str) -> Vec<String> {
    let base = format!(
        r"{}\{device}",
        unsafe { STORE.to_string() }.unwrap_or_default()
    );
    let mut names = Vec::new();
    if let Some(key) = open(&base) {
        // Store apps, by package family name.
        for app in subkeys(key) {
            if app != "NonPackaged" && using(key, &app) {
                names.push(packaged_name(&app));
            }
        }
        unsafe {
            let _ = RegCloseKey(key);
        }
    }
    if let Some(key) = open(&format!(r"{base}\NonPackaged")) {
        // Desktop apps, by their path with # for each \.
        for app in subkeys(key) {
            if using(key, &app) {
                names.push(desktop_name(&app));
            }
        }
        unsafe {
            let _ = RegCloseKey(key);
        }
    }
    names.sort();
    names.dedup();
    names
}

/// "Microsoft.WindowsCamera_8wekyb3d8bbwe" reads as "WindowsCamera".
fn packaged_name(family: &str) -> String {
    let name = family.split('_').next().unwrap_or(family);
    name.rsplit('.').next().unwrap_or(name).to_owned()
}

/// "C:#Program Files#Discord#Discord.exe" reads as the program's own name, or "Discord".
fn desktop_name(key: &str) -> String {
    let path = key.replace('#', r"\");
    crate::apps::program_description(&path).unwrap_or_else(|| {
        let file = path.rsplit('\\').next().unwrap_or(&path);
        file.strip_suffix(".exe")
            .or_else(|| file.strip_suffix(".EXE"))
            .unwrap_or(file)
            .to_owned()
    })
}

/// Signals an event whenever an app starts or stops using the microphone or camera.
pub struct Watch {
    pub event: HANDLE,
    key: HKEY,
}

impl Watch {
    pub fn new() -> Option<Self> {
        let mut key = HKEY::default();
        unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, STORE, None, KEY_NOTIFY, &mut key) }
            .ok()
            .ok()?;
        let event = unsafe { CreateEventW(None, false, false, None) }.ok()?;
        let watch = Self { event, key };
        watch.arm();
        Some(watch)
    }

    /// Asks for the next change; each notification fires once.
    pub fn arm(&self) {
        unsafe {
            let _ = RegNotifyChangeKeyValue(
                self.key,
                true,
                REG_NOTIFY_CHANGE_LAST_SET | REG_NOTIFY_CHANGE_NAME,
                Some(self.event),
                true,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_apps_read_by_their_short_name() {
        assert_eq!(
            packaged_name("Microsoft.WindowsCamera_8wekyb3d8bbwe"),
            "WindowsCamera"
        );
        assert_eq!(packaged_name("Zoom"), "Zoom");
    }

    #[test]
    #[ignore = "reads this PC's registry"]
    fn show_who_uses_the_microphone_and_camera() {
        println!("{:?}", in_use());
    }
}
