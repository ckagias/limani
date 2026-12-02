//! What the menu bar's status icons show: the network connection, the speaker volume and the
//! battery. Each is read on demand; the menu bar looks again every few seconds.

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
    /// None when there's no speaker to show.
    pub volume: Option<Volume>,
    /// None on a computer without a battery.
    pub battery: Option<Battery>,
}

/// Reads the status, keeping the Wi-Fi service connection open between looks.
pub struct Reader {
    wlan: Option<HANDLE>,
}

impl Reader {
    pub fn new() -> Self {
        let mut version = 0;
        let mut handle = HANDLE::default();
        let opened = unsafe { WlanOpenHandle(2, None, &mut version, &mut handle) } == 0;
        Self {
            wlan: opened.then_some(handle),
        }
    }

    pub fn read(&self) -> Status {
        Status {
            network: self.network(),
            volume: volume(),
            battery: battery(),
        }
    }

    fn network(&self) -> Network {
        if let Some(quality) = self.wifi_quality() {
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

    /// The signal quality of the first connected Wi-Fi adapter, if any.
    fn wifi_quality(&self) -> Option<u32> {
        let wlan = self.wlan?;
        unsafe {
            let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
            if WlanEnumInterfaces(wlan, None, &mut list) != 0 || list.is_null() {
                return None;
            }
            let count = (*list).dwNumberOfItems as usize;
            let interfaces =
                std::slice::from_raw_parts((*list).InterfaceInfo.as_ptr(), count);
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
                    quality = Some(attributes.wlanAssociationAttributes.wlanSignalQuality);
                    WlanFreeMemory(data);
                    break;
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

fn volume() -> Option<Volume> {
    unsafe {
        let devices: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let speaker = devices.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        let volume: IAudioEndpointVolume = speaker.Activate(CLSCTX_ALL, None).ok()?;
        Some(Volume {
            level: volume.GetMasterVolumeLevelScalar().ok()?,
            muted: volume.GetMute().ok()?.as_bool(),
        })
    }
}

fn battery() -> Option<Battery> {
    let mut power = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut power) }.ok()?;
    // 128: no battery; 255: unknown.
    if power.BatteryFlag & 128 != 0 || power.BatteryLifePercent > 100 {
        return None;
    }
    Some(Battery {
        percent: power.BatteryLifePercent,
        charging: power.ACLineStatus == 1,
    })
}
