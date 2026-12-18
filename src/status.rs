//! What the menu bar's status icons show: the network connection, the speaker volume and the
//! battery. Each is read on demand; the menu bar looks again every few seconds.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender};
use windows::Win32::NetworkManagement::WiFi::{
    WLAN_CONNECTION_ATTRIBUTES, WLAN_INTERFACE_INFO_LIST, WlanCloseHandle, WlanEnumInterfaces,
    WlanFreeMemory, WlanOpenHandle, WlanQueryInterface, wlan_interface_state_connected,
    wlan_intf_opcode_current_connection,
};
use windows::Win32::Networking::NetworkListManager::{
    INetworkListManager, NLM_CONNECTIVITY_DISCONNECTED, NetworkListManager,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::core::GUID;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Network {
    /// Connected over Wi-Fi, with the signal quality from 0 to 100.
    WiFi(u32),
    /// Connected some other way, such as a cable.
    Wired,
    Offline,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Volume {
    /// From 0 to 1.
    pub level: f32,
    pub muted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Battery {
    pub percent: u8,
    pub charging: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Status {
    pub network: Network,
    /// The Wi-Fi adapter, if the PC has one: its signal while connected.
    pub wifi: Option<Option<u32>>,
    /// A cable is plugged in; only looked for where there's Wi-Fi too.
    pub wired: bool,
    /// None when there's no speaker to show.
    pub volume: Option<Volume>,
    /// Sound plays on headphones or a headset.
    pub headphones: bool,
    /// None on a computer without a battery.
    pub battery: Option<Battery>,
}

/// Reads the status, keeping the Wi-Fi service connection open between looks.
pub struct Reader {
    wlan: Option<HANDLE>,
    /// What [`crate::network::joined`] last said of an adapter, and when.
    joined: RefCell<Option<Joined>>,
}

/// An adapter, its network's name and signal, and when they were read.
type Joined = (GUID, Option<(String, u32)>, Instant);

/// How long that stands: asking is slow enough to be felt at every tick.
const JOINED_STANDS: Duration = Duration::from_secs(15);

impl Reader {
    pub fn new() -> Self {
        let mut version = 0;
        let mut handle = HANDLE::default();
        let opened = unsafe { WlanOpenHandle(2, None, &mut version, &mut handle) } == 0;
        Self {
            wlan: opened.then_some(handle),
            joined: RefCell::new(None),
        }
    }

    pub fn read(&self) -> Status {
        let network = self.network();
        let wifi = self
            .wlan
            .and_then(crate::network::adapter)
            .map(|a| match network {
                Network::WiFi(quality) if a.connected => Some(quality),
                _ => None,
            });
        Status {
            network,
            wifi,
            wired: wifi.is_some() && crate::network::wired().is_some(),
            volume: volume(),
            headphones: crate::sound::on_headphones(),
            battery: battery(),
        }
    }

    fn network(&self) -> Network {
        if let Some((quality, _)) = self.wifi() {
            return Network::WiFi(quality);
        }
        let connected = unsafe {
            CoCreateInstance::<_, INetworkListManager>(&NetworkListManager, None, CLSCTX_ALL)
                .and_then(|manager| manager.GetConnectivity())
        }
        .is_ok_and(|connectivity| connectivity != NLM_CONNECTIVITY_DISCONNECTED);
        if connected {
            Network::Wired
        } else {
            Network::Offline
        }
    }

    /// The connection to Windows' Wi-Fi service, where there is one.
    pub fn wlan(&self) -> Option<HANDLE> {
        self.wlan
    }

    /// The name of the Wi-Fi network the computer is on, if any.
    pub fn wifi_name(&self) -> Option<String> {
        self.wifi().map(|(_, name)| name).filter(|n| !n.is_empty())
    }

    /// The network adapter `id` is on, as last read, or read anew once that's old.
    fn joined(&self, id: GUID) -> Option<(String, u32)> {
        if let Some((kept, joined, at)) = &*self.joined.borrow()
            && *kept == id
            && at.elapsed() < JOINED_STANDS
        {
            return joined.clone();
        }
        // Nothing stays borrowed while Windows is asked.
        let joined = crate::network::joined(id);
        *self.joined.borrow_mut() = Some((id, joined.clone(), Instant::now()));
        joined
    }

    /// The signal quality and network name of the first connected Wi-Fi adapter, if any; full
    /// signal and no name stand in where Windows won't say.
    fn wifi(&self) -> Option<(u32, String)> {
        let wlan = self.wlan?;
        unsafe {
            let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
            if WlanEnumInterfaces(wlan, None, &mut list) != 0 || list.is_null() {
                return None;
            }
            let count = (*list).dwNumberOfItems as usize;
            let interfaces = std::slice::from_raw_parts((*list).InterfaceInfo.as_ptr(), count);
            let mut quality = None;
            for interface in interfaces {
                if interface.isState != wlan_interface_state_connected {
                    continue;
                }
                let mut size = 0;
                let mut data = std::ptr::null_mut();
                let found = WlanQueryInterface(
                    wlan,
                    &interface.InterfaceGuid,
                    wlan_intf_opcode_current_connection,
                    None,
                    &mut size,
                    &mut data,
                    None,
                ) == 0;
                if found && !data.is_null() {
                    let attributes = &*(data as *const WLAN_CONNECTION_ATTRIBUTES);
                    let association = &attributes.wlanAssociationAttributes;
                    let ssid = &association.dot11Ssid;
                    let length = (ssid.uSSIDLength as usize).min(ssid.ucSSID.len());
                    let name = String::from_utf8_lossy(&ssid.ucSSID[..length]).into_owned();
                    quality = Some((association.wlanSignalQuality, name));
                    WlanFreeMemory(data);
                    break;
                }
                // Refused with Location off, though Windows still tells it another way.
                match self.joined(interface.InterfaceGuid) {
                    Some((name, signal)) => {
                        quality = Some((signal, name));
                        break;
                    }
                    None => quality = Some((100, String::new())),
                }
            }
            WlanFreeMemory(list as *const _);
            quality
        }
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        if let Some(wlan) = self.wlan {
            unsafe { WlanCloseHandle(wlan, None) };
        }
    }
}

/// The default speaker's volume control.
pub fn speaker() -> Option<IAudioEndpointVolume> {
    unsafe {
        let devices: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let speaker = devices.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        speaker.Activate(CLSCTX_ALL, None).ok()
    }
}

/// Sets the speaker's volume, from 0 to 1, unmuting it unless the volume is 0.
pub fn set_volume(level: f32) {
    if let Some(volume) = speaker() {
        set_level(&volume, level);
    }
}

/// The same for a speaker already at hand, as a dragged slider keeps one.
pub fn set_level(volume: &IAudioEndpointVolume, level: f32) {
    let level = level.clamp(0.0, 1.0);
    unsafe {
        let _ = volume.SetMasterVolumeLevelScalar(level, std::ptr::null());
        let _ = volume.SetMute(level <= 0.0, std::ptr::null());
    }
}

pub fn volume() -> Option<Volume> {
    volume_of(&speaker()?)
}

pub fn volume_of(volume: &IAudioEndpointVolume) -> Option<Volume> {
    unsafe {
        Some(Volume {
            level: volume.GetMasterVolumeLevelScalar().ok()?,
            muted: volume.GetMute().ok()?.as_bool(),
        })
    }
}

fn battery() -> Option<Battery> {
    let mut power = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut power) }.ok()?;
    battery_of(power.BatteryFlag, power.BatteryLifePercent)
}

/// The battery as Windows describes it by its flags and percent.
fn battery_of(flag: u8, percent: u8) -> Option<Battery> {
    // 128: no battery; 255: unknown.
    if flag & 128 != 0 || percent > 100 {
        return None;
    }
    Some(Battery {
        percent,
        // 8: charging. Plugged in alone isn't: a full battery, or one held back to spare
        // it, isn't taking any charge.
        charging: flag & 8 != 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_battery_is_charging_only_when_windows_says_it_charges() {
        // Plugged in and charging: flag 8.
        let charging = battery_of(8, 60).unwrap();
        assert!(charging.charging && charging.percent == 60);
        // Plugged in and full, or held back: the flag isn't set, so it isn't charging.
        assert!(!battery_of(1, 100).unwrap().charging);
        assert!(!battery_of(0, 80).unwrap().charging);
        // High, low or critical with charging, whatever else the flags say.
        assert!(battery_of(8 | 2, 30).unwrap().charging);
    }

    #[test]
    fn no_battery_or_an_unknown_one_shows_nothing() {
        assert!(battery_of(128, 0).is_none());
        assert!(battery_of(255, 255).is_none());
        assert!(battery_of(0, 255).is_none());
    }
}
