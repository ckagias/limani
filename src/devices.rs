//! What the menu bar's Bluetooth and Screen Mirroring items show: the paired Bluetooth
//! devices and which are connected, and whether the screens show the same picture.

use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, OnceLock};

use crate::focus::State;
use windows::Devices::Bluetooth::{BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::{DeviceInformation, DeviceInformationKind};
use windows::Devices::Radios::{Radio, RadioKind, RadioState};
use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_TOPOLOGY_CLONE, DISPLAYCONFIG_TOPOLOGY_ID, GetDisplayConfigBufferSizes,
    QDC_DATABASE_CURRENT, QueryDisplayConfig, SDC_APPLY, SDC_TOPOLOGY_CLONE, SDC_TOPOLOGY_EXTEND,
    SetDisplayConfig,
};
use windows::Win32::Foundation::{ERROR_SUCCESS, HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, PostMessageW, SM_CMONITORS};
use windows::core::{HSTRING, IInspectable, Interface};

/// Asked of Windows about each paired device.
const CONNECTED: &str = "System.Devices.Aep.IsConnected";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bluetooth {
    /// Whether the radio is on; None on a computer without one.
    pub on: Option<bool>,
    /// The paired devices by name, and whether each is connected.
    pub devices: Vec<(String, bool)>,
}

/// What to read: only what an item in the bar asks for.
#[derive(Clone, Copy, Debug, Default)]
pub struct Wanted {
    pub bluetooth: bool,
    pub mirroring: bool,
    pub focus: bool,
}

/// What was last read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seen {
    pub bluetooth: Bluetooth,
    /// The screens show the same picture.
    pub duplicating: bool,
    /// Do Not Disturb; None until read, or where Windows won't say.
    pub focus: Option<State>,
}

static SEEN: Mutex<Option<Seen>> = Mutex::new(None);
static WORKER: OnceLock<Sender<Request>> = OnceLock::new();

enum Request {
    /// What to read, and where to post which message if it changed; 0 to post none.
    Read(Wanted, isize, u32),
    /// Switch Do Not Disturb.
    Focus(bool),
}

pub fn seen() -> Seen {
    let kept = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    kept.clone().unwrap_or_default()
}

/// Switches Do Not Disturb, and takes it to have worked until it's next read.
pub fn set_focus(on: bool) {
    let mut kept = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let state = if on { State::On } else { State::Off };
    kept.get_or_insert_default().focus = Some(state);
    drop(kept);
    let _ = worker().send(Request::Focus(on));
}

/// Reads what's `wanted` on a thread of its own, as Windows can take a while to answer, and
/// posts `message` to `notify` if anything changed.
pub fn refresh(wanted: Wanted, notify: HWND, message: u32) {
    if wanted.bluetooth || wanted.mirroring || wanted.focus {
        let _ = worker().send(Request::Read(wanted, notify.0 as isize, message));
    }
}

/// The thread that asks Windows: nothing it waits for holds up the Dock or the menu bar.
fn worker() -> &'static Sender<Request> {
    WORKER.get_or_init(|| {
        let (send, asked) = channel::<Request>();
        std::thread::spawn(move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            while let Ok(first) = asked.recv() {
                // Whatever has piled up is read once.
                let mut wanted = Wanted::default();
                let (mut notify, mut message) = (0, 0);
                for request in std::iter::once(first).chain(asked.try_iter()) {
                    match request {
                        Request::Focus(on) => {
                            crate::focus::set(on);
                        }
                        Request::Read(more, to, what) => {
                            wanted.bluetooth |= more.bluetooth;
                            wanted.mirroring |= more.mirroring;
                            wanted.focus |= more.focus;
                            if to != 0 {
                                (notify, message) = (to, what);
                            }
                        }
                    }
                }
                let mut found = seen();
                if wanted.bluetooth {
                    found.bluetooth = look();
                }
                if wanted.mirroring {
                    found.duplicating = duplicating();
                }
                if wanted.focus {
                    found.focus = crate::focus::state();
                }
                if found != seen() {
                    *SEEN.lock().unwrap_or_else(|e| e.into_inner()) = Some(found);
                    if notify != 0 {
                        let notify = HWND(notify as *mut _);
                        let _ =
                            unsafe { PostMessageW(Some(notify), message, WPARAM(0), LPARAM(0)) };
                    }
                }
            }
        });
        send
    })
}

fn look() -> Bluetooth {
    let on = Radio::GetRadiosAsync()
        .and_then(|op| op.join())
        .ok()
        .and_then(|radios| {
            (0..radios.Size().unwrap_or(0))
                .filter_map(|i| radios.GetAt(i).ok())
                .filter(|r| r.Kind().is_ok_and(|k| k == RadioKind::Bluetooth))
                .map(|r| r.State().is_ok_and(|state| state == RadioState::On))
                .reduce(|a, b| a || b)
        });
    let mut devices: Vec<(String, bool)> = Vec::new();
    // Older devices and Low Energy ones are listed apart; some are both.
    for selector in [
        BluetoothDevice::GetDeviceSelectorFromPairingState(true),
        BluetoothLEDevice::GetDeviceSelectorFromPairingState(true),
    ] {
        for (name, connected) in selector.ok().and_then(paired).unwrap_or_default() {
            match devices.iter_mut().find(|(n, _)| *n == name) {
                Some(device) => device.1 |= connected,
                None => devices.push((name, connected)),
            }
        }
    }
    // Connected ones first, then by name, as macOS lists them.
    devices.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    Bluetooth { on, devices }
}

fn paired(selector: HSTRING) -> Option<Vec<(String, bool)>> {
    let wanted =
        windows::Foundation::Collections::IVector::<HSTRING>::from(vec![HSTRING::from(CONNECTED)]);
    let found = DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(
        &selector,
        &wanted,
        DeviceInformationKind::AssociationEndpoint,
    )
    .and_then(|op| op.join())
    .ok()?;
    Some(
        (0..found.Size().unwrap_or(0))
            .filter_map(|i| found.GetAt(i).ok())
            .filter_map(|device| {
                let name = device.Name().ok()?.to_string_lossy();
                let connected = device
                    .Properties()
                    .and_then(|p| p.Lookup(&HSTRING::from(CONNECTED)))
                    .ok()
                    .is_some_and(|value| boolean(&value));
                (!name.is_empty()).then_some((name, connected))
            })
            .collect(),
    )
}

fn boolean(value: &IInspectable) -> bool {
    value
        .cast::<windows::Foundation::IReference<bool>>()
        .and_then(|v| v.Value())
        .unwrap_or(false)
}

/// How many screens make up the desktop. Screens showing the same picture count once.
pub fn screens() -> i32 {
    unsafe { GetSystemMetrics(SM_CMONITORS) }
}

/// Whether the screens show the same picture, as Windows' "Duplicate" has them.
pub fn duplicating() -> bool {
    let (mut paths, mut modes) = (0, 0);
    let flags = QDC_DATABASE_CURRENT;
    if unsafe { GetDisplayConfigBufferSizes(flags, &mut paths, &mut modes) } != ERROR_SUCCESS {
        return false;
    }
    let mut path_list = vec![Default::default(); paths as usize];
    let mut mode_list = vec![Default::default(); modes as usize];
    let mut topology = DISPLAYCONFIG_TOPOLOGY_ID::default();
    let asked = unsafe {
        QueryDisplayConfig(
            flags,
            &mut paths,
            path_list.as_mut_ptr(),
            &mut modes,
            mode_list.as_mut_ptr(),
            Some(&mut topology),
        )
    };
    asked == ERROR_SUCCESS && topology == DISPLAYCONFIG_TOPOLOGY_CLONE
}

/// Shows the same picture on the screens, or one desktop across them, as Win+P does.
pub fn set_duplicating(duplicate: bool) {
    let topology = if duplicate {
        SDC_TOPOLOGY_CLONE
    } else {
        SDC_TOPOLOGY_EXTEND
    };
    // Windows takes a moment over it.
    std::thread::spawn(move || unsafe {
        SetDisplayConfig(None, None, SDC_APPLY | topology);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "reads this PC's Bluetooth and screens"]
    fn on_this_pc() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let found = look();
        println!(
            "radio {:?}, {} paired, {} connected; screens {}, duplicating {}",
            found.on,
            found.devices.len(),
            found.devices.iter().filter(|d| d.1).count(),
            screens(),
            duplicating()
        );
    }
}
