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

fn system_power() -> Option<SYSTEM_POWER_STATUS> {
    let mut power = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut power) }.ok()?;
    Some(power)
}

fn battery() -> Option<Battery> {
    let power = system_power()?;
    battery_of(power.BatteryFlag, power.BatteryLifePercent)
}

/// What the battery menu says, read as it opens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Power {
    pub battery: Battery,
    /// Whether the power adapter is plugged in; None where Windows can't tell.
    pub plugged_in: Option<bool>,
    /// The seconds of charge left, where Windows has an estimate.
    pub seconds_left: Option<u32>,
}

impl Power {
    /// The battery menu's lines under the percentage. What Windows doesn't say is left out.
    pub fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        if let Some(plugged_in) = self.plugged_in {
            let source = if plugged_in {
                "Power Adapter"
            } else {
                "Battery"
            };
            lines.push(format!("Power Source: {source}"));
        }
        let plugged_in = self.plugged_in == Some(true);
        if self.battery.charging {
            lines.push("Charging".to_owned());
        } else if plugged_in {
            let state = if self.battery.percent >= 100 {
                "Fully Charged"
            } else {
                "Not Charging"
            };
            lines.push(state.to_owned());
        }
        // An estimate of the time left only means something while the battery runs down.
        if !plugged_in
            && !self.battery.charging
            && let Some(seconds) = self.seconds_left
        {
            lines.push(time_left(seconds));
        }
        lines
    }
}

/// The time left, saying its unit: hours and minutes from an hour up, minutes alone under it.
fn time_left(seconds: u32) -> String {
    match seconds / 60 {
        1 => "1 minute remaining".to_owned(),
        minutes @ ..60 => format!("{minutes} minutes remaining"),
        minutes => format!("{}:{:02} hours remaining", minutes / 60, minutes % 60),
    }
}

pub fn power() -> Option<Power> {
    let power = system_power()?;
    power_of(
        power.ACLineStatus,
        power.BatteryFlag,
        power.BatteryLifePercent,
        power.BatteryLifeTime,
    )
}

/// The same from what Windows says of the adapter, the battery and the seconds it has left.
fn power_of(line: u8, flag: u8, percent: u8, seconds: u32) -> Option<Power> {
    Some(Power {
        battery: battery_of(flag, percent)?,
        // 0: unplugged; 1: plugged in; 255: unknown.
        plugged_in: match line {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        },
        // All ones: unknown. Under a minute would only read as 0:00.
        seconds_left: (seconds != u32::MAX && seconds >= 60).then_some(seconds),
    })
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
        assert!(power_of(1, 128, 255, u32::MAX).is_none());
    }

    #[test]
    fn on_the_battery_the_menu_says_how_long_is_left() {
        let power = power_of(0, 0, 62, 2 * 3600 + 5 * 60 + 59).unwrap();
        assert_eq!(
            power.lines(),
            ["Power Source: Battery", "2:05 hours remaining"]
        );
        let power = power_of(0, 2, 9, 45 * 60).unwrap();
        assert_eq!(
            power.lines(),
            ["Power Source: Battery", "45 minutes remaining"]
        );
    }

    #[test]
    fn a_time_windows_does_not_know_is_left_out() {
        for seconds in [u32::MAX, 59, 0] {
            let power = power_of(0, 0, 62, seconds).unwrap();
            assert_eq!(power.seconds_left, None);
            assert_eq!(power.lines(), ["Power Source: Battery"]);
        }
        assert_eq!(time_left(3600), "1:00 hours remaining");
        assert_eq!(time_left(60), "1 minute remaining");
    }

    #[test]
    fn on_the_adapter_the_menu_says_whether_it_charges() {
        let lines = |flag, percent, seconds| power_of(1, flag, percent, seconds).unwrap().lines();
        let source = "Power Source: Power Adapter";
        assert_eq!(lines(8, 60, u32::MAX), [source, "Charging"]);
        assert_eq!(lines(0, 100, u32::MAX), [source, "Fully Charged"]);
        // Held back to spare the battery.
        assert_eq!(lines(0, 80, u32::MAX), [source, "Not Charging"]);
        // No time left is told while plugged in, whatever Windows says.
        assert_eq!(lines(8, 60, 3600), [source, "Charging"]);
        assert_eq!(lines(0, 80, 3600), [source, "Not Charging"]);
    }

    #[test]
    fn an_unknown_power_source_is_not_named() {
        assert!(power_of(255, 0, 50, u32::MAX).unwrap().lines().is_empty());
        assert_eq!(
            power_of(255, 8, 50, u32::MAX).unwrap().lines(),
            ["Charging"]
        );
    }
}
