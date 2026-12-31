//! The wired and Wi-Fi connections, for the menu bar's icons and their menus.

use std::net::Ipv4Addr;

use windows::Networking::Connectivity::{ConnectionProfile, NetworkInformation};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::NetworkManagement::IpHelper::{
    GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
    GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses, GetBestInterface, IF_TYPE_ETHERNET_CSMACD,
    IP_ADAPTER_ADDRESSES_LH,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::NetworkManagement::WiFi::{
    WLAN_AVAILABLE_NETWORK_CONNECTED, WLAN_AVAILABLE_NETWORK_HAS_PROFILE,
    WLAN_AVAILABLE_NETWORK_LIST, WLAN_CONNECTION_PARAMETERS, WLAN_INTERFACE_INFO_LIST,
    WLAN_PROFILE_INFO_LIST, WlanConnect, WlanEnumInterfaces, WlanFreeMemory,
    WlanGetAvailableNetworkList, WlanGetProfile, WlanGetProfileList, WlanScan, dot11_BSS_type_any,
    wlan_connection_mode_profile, wlan_interface_state_connected,
};
use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
use windows::core::{GUID, HSTRING, PCWSTR, PWSTR};

/// The most networks the menu lists.
const MOST: usize = 12;

/// A Wi-Fi adapter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Adapter {
    pub id: GUID,
    pub connected: bool,
}

/// A network in range.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Station {
    pub name: String,
    /// From 0 to 100.
    pub signal: u32,
    pub secured: bool,
    /// The saved profile that joins it, for one used before.
    pub profile: Option<String>,
    pub connected: bool,
}

/// What can be known of the networks around.
#[derive(Debug, PartialEq)]
pub enum Nearby {
    /// The connected network first, then those used before, then the rest, strongest first.
    Listed(Vec<Station>),
    /// Windows wouldn't say: the saved networks, the one in use first, and whether that's
    /// because Location is off, which it needs to name those around.
    Saved(Vec<Station>, bool),
}

/// The first Wi-Fi adapter, a connected one if any.
pub fn adapter(wlan: HANDLE) -> Option<Adapter> {
    let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
    if unsafe { WlanEnumInterfaces(wlan, None, &mut list) } != 0 || list.is_null() {
        return None;
    }
    let all = unsafe {
        let count = (*list).dwNumberOfItems as usize;
        std::slice::from_raw_parts((*list).InterfaceInfo.as_ptr(), count)
    };
    let adapters: Vec<Adapter> = all
        .iter()
        .map(|i| Adapter {
            id: i.InterfaceGuid,
            connected: i.isState == wlan_interface_state_connected,
        })
        .collect();
    unsafe { WlanFreeMemory(list as *const _) };
    adapters
        .iter()
        .find(|a| a.connected)
        .or(adapters.first())
        .copied()
}

/// A name Windows keeps in a fixed run of characters.
fn fixed(text: &[u16]) -> String {
    let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
    String::from_utf16_lossy(&text[..end])
}

/// The names of the networks saved on this PC.
fn profiles(wlan: HANDLE, id: GUID) -> Vec<String> {
    let mut list: *mut WLAN_PROFILE_INFO_LIST = std::ptr::null_mut();
    if unsafe { WlanGetProfileList(wlan, &id, None, &mut list) } != 0 || list.is_null() {
        return Vec::new();
    }
    let names = unsafe {
        let count = (*list).dwNumberOfItems as usize;
        std::slice::from_raw_parts((*list).ProfileInfo.as_ptr(), count)
    }
    .iter()
    .map(|p| fixed(&p.strProfileName))
    .collect();
    unsafe { WlanFreeMemory(list as *const _) };
    names
}

/// The networks around, from Windows' last look, which is quick.
pub fn nearby(wlan: HANDLE, id: GUID) -> Nearby {
    let mut list: *mut WLAN_AVAILABLE_NETWORK_LIST = std::ptr::null_mut();
    let read = unsafe { WlanGetAvailableNetworkList(wlan, &id, 0, None, &mut list) };
    if read != 0 || list.is_null() {
        // ERROR_ACCESS_DENIED
        let mut stations = saved(profiles(wlan, id), joined(id));
        for station in &mut stations {
            let profile = profile_xml(wlan, id, &station.name);
            station.secured = profile.is_some_and(|xml| needs_password(&xml));
        }
        return Nearby::Saved(stations, read == 5);
    }
    let found = unsafe {
        let count = (*list).dwNumberOfItems as usize;
        std::slice::from_raw_parts((*list).Network.as_ptr(), count)
    }
    .iter()
    .map(|n| {
        let length = (n.dot11Ssid.uSSIDLength as usize).min(n.dot11Ssid.ucSSID.len());
        let known = n.dwFlags & WLAN_AVAILABLE_NETWORK_HAS_PROFILE != 0;
        Station {
            name: String::from_utf8_lossy(&n.dot11Ssid.ucSSID[..length]).into_owned(),
            signal: n.wlanSignalQuality,
            secured: n.bSecurityEnabled.as_bool(),
            profile: known.then(|| fixed(&n.strProfileName)),
            connected: n.dwFlags & WLAN_AVAILABLE_NETWORK_CONNECTED != 0,
        }
    })
    .collect();
    unsafe { WlanFreeMemory(list as *const _) };
    Nearby::Listed(tidy(found))
}

/// What's saved of the network with profile `name`, its password left encrypted. Windows
/// gives this out with Location off.
fn profile_xml(wlan: HANDLE, id: GUID, name: &str) -> Option<String> {
    let name = HSTRING::from(name);
    let mut xml = PWSTR::null();
    let name = PCWSTR(name.as_ptr());
    let read = unsafe { WlanGetProfile(wlan, &id, name, None, &mut xml, None, None) };
    if read != 0 || xml.is_null() {
        return None;
    }
    let text = unsafe { xml.to_string() }.ok();
    unsafe { WlanFreeMemory(xml.0 as *const _) };
    text
}

/// Whether joining the network saved as `xml` takes a password or a sign-in.
fn needs_password(xml: &str) -> bool {
    // OWE encrypts an open network without asking for anything.
    !xml.contains("<encryption>none</encryption>")
        && !xml.contains("<authentication>OWE</authentication>")
}

/// The network Wi-Fi adapter `id` is on, and its signal from 0 to 100. Windows answers this
/// with Location off too, when the Wi-Fi service refuses to.
pub fn joined(id: GUID) -> Option<(String, u32)> {
    let read = |profile: ConnectionProfile| {
        // A saved network that isn't in use has no adapter.
        if profile.NetworkAdapter().ok()?.NetworkAdapterId().ok()? != id {
            return None;
        }
        let details = profile.WlanConnectionProfileDetails().ok()?;
        let name = details.GetConnectedSsid().ok()?.to_string_lossy();
        // Windows counts five bars.
        let bars = profile.GetSignalBars().and_then(|bars| bars.Value());
        let signal = bars.map_or(100, |bars| u32::from(bars) * 20);
        (!name.is_empty()).then_some((name, signal))
    };
    // The connection the internet goes by is quick to get; listing them all takes longer, and
    // is only needed while that's a cable.
    let internet = NetworkInformation::GetInternetConnectionProfile();
    internet.ok().and_then(read).or_else(|| {
        let all = NetworkInformation::GetConnectionProfiles().ok()?;
        all.into_iter().find_map(read)
    })
}

/// The saved networks `names` as the menu lists them, the one `joined` first.
fn saved(names: Vec<String>, joined: Option<(String, u32)>) -> Vec<Station> {
    let mut stations: Vec<Station> = names
        .into_iter()
        .map(|name| {
            let signal = joined.as_ref().filter(|j| j.0 == name).map(|j| j.1);
            Station {
                connected: signal.is_some(),
                // Nothing tells how strong the others are, or whether they're in range.
                signal: signal.unwrap_or(0),
                profile: Some(name.clone()),
                secured: false,
                name,
            }
        })
        .collect();
    stations.sort_by_key(|s| !s.connected);
    stations.truncate(MOST);
    stations
}

/// One entry a name, leaving out unnamed networks, in the order the menu lists them.
fn tidy(mut found: Vec<Station>) -> Vec<Station> {
    found.retain(|s| !s.name.trim().is_empty());
    // Windows lists a network once for its profile and again without: keep the better entry.
    let rank = |s: &Station| (s.connected, s.profile.is_some(), s.signal);
    found.sort_by(|a, b| rank(b).cmp(&rank(a)).then_with(|| a.name.cmp(&b.name)));
    let mut seen = std::collections::HashSet::new();
    found.retain(|s| seen.insert(s.name.clone()));
    found.truncate(MOST);
    found
}

/// Asks Windows to look around again, for the next opening; it doesn't wait.
pub fn scan(wlan: HANDLE, id: GUID) {
    unsafe { WlanScan(wlan, &id, None, None, None) };
}

/// Joins the network saved as `profile`. Returns whether Windows set about it.
pub fn connect(wlan: HANDLE, id: GUID, profile: &str) -> bool {
    let profile = HSTRING::from(profile);
    let parameters = WLAN_CONNECTION_PARAMETERS {
        wlanConnectionMode: wlan_connection_mode_profile,
        strProfile: PCWSTR(profile.as_ptr()),
        dot11BssType: dot11_BSS_type_any,
        ..Default::default()
    };
    unsafe { WlanConnect(wlan, &id, &parameters, None) == 0 }
}

/// A cable that's plugged in and leads somewhere.
#[derive(Clone, Debug, PartialEq)]
pub struct Wired {
    /// How fast the link is, in bits a second, where the adapter says.
    pub speed: Option<u64>,
    pub ipv4: Option<Ipv4Addr>,
    /// Traffic goes this way rather than over another connection.
    pub preferred: bool,
}

/// The wired connection, if there is one. A cable counts when it has a gateway, which keeps
/// out the adapters of virtual machines.
pub fn wired() -> Option<Wired> {
    // Which interface the default route leaves by; nothing is sent.
    let mut best = 0;
    if unsafe { GetBestInterface(0, &mut best) } != 0 {
        best = 0;
    }
    let flags = GAA_FLAG_INCLUDE_GATEWAYS
        | GAA_FLAG_SKIP_ANYCAST
        | GAA_FLAG_SKIP_MULTICAST
        | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size = 16 * 1024u32;
    let mut buffer: Vec<u64> = Vec::new();
    // The list can grow between asking its size and reading it, so try more than once.
    for _ in 0..3 {
        buffer.resize(size as usize / 8 + 1, 0);
        let first = buffer.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        match unsafe { GetAdaptersAddresses(0, flags, None, Some(first), &mut size) } {
            0 => return pick(first, best),
            // ERROR_BUFFER_OVERFLOW
            111 => {}
            _ => return None,
        }
    }
    None
}

/// The wired connection among the adapters listed from `first`, the preferred one if several.
fn pick(first: *const IP_ADAPTER_ADDRESSES_LH, best: u32) -> Option<Wired> {
    let mut found: Option<Wired> = None;
    let mut at = first;
    // Each entry points to the next, all inside the buffer `GetAdaptersAddresses` filled.
    while let Some(adapter) = unsafe { at.as_ref() } {
        at = adapter.Next;
        if adapter.IfType != IF_TYPE_ETHERNET_CSMACD
            || adapter.OperStatus != IfOperStatusUp
            || adapter.FirstGatewayAddress.is_null()
        {
            continue;
        }
        let mut ipv4 = None;
        let mut address = adapter.FirstUnicastAddress;
        while let Some(unicast) = unsafe { address.as_ref() } {
            address = unicast.Next;
            let socket = unicast.Address.lpSockaddr;
            if let Some(family) = unsafe { socket.as_ref() }.map(|s| s.sa_family)
                && family == AF_INET
            {
                let socket = unsafe { &*socket.cast::<SOCKADDR_IN>() };
                let bytes = unsafe { socket.sin_addr.S_un.S_addr }.to_ne_bytes();
                ipv4 = Some(Ipv4Addr::from(bytes));
                break;
            }
        }
        let preferred = best != 0 && unsafe { adapter.Anonymous1.Anonymous.IfIndex } == best;
        let wired = Wired {
            speed: Some(adapter.TransmitLinkSpeed).filter(|&s| s > 0 && s < u64::MAX),
            ipv4,
            preferred,
        };
        if preferred {
            return Some(wired);
        }
        found.get_or_insert(wired);
    }
    found
}

/// A link's speed as it's usually said: "1 Gbps", "2.5 Gbps", "100 Mbps".
pub fn speed_text(bits: u64) -> String {
    if bits >= 1_000_000_000 {
        let tenths = (bits + 50_000_000) / 100_000_000;
        match tenths % 10 {
            0 => format!("{} Gbps", tenths / 10),
            rest => format!("{}.{rest} Gbps", tenths / 10),
        }
    } else {
        format!("{} Mbps", (bits + 500_000) / 1_000_000)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_speeds_read_as_people_say_them() {
        assert_eq!(speed_text(1_000_000_000), "1 Gbps");
        assert_eq!(speed_text(2_500_000_000), "2.5 Gbps");
        assert_eq!(speed_text(100_000_000), "100 Mbps");
        assert_eq!(speed_text(866_700_000), "867 Mbps");
    }

    #[test]
    fn each_network_is_listed_once_the_ones_that_matter_first() {
        let station = |name: &str, signal, known: bool, connected| Station {
            name: name.to_owned(),
            signal,
            secured: true,
            profile: known.then(|| name.to_owned()),
            connected,
        };
        let found = vec![
            station("Library", 40, false, false),
            station("", 90, false, false),
            station("Home", 55, false, false),
            station("Cafe", 80, false, false),
            station("Home", 55, true, true),
            station("Office", 30, true, false),
        ];
        let names: Vec<(String, bool)> = tidy(found)
            .into_iter()
            .map(|s| (s.name, s.profile.is_some()))
            .collect();
        let expected = [
            ("Home", true),
            ("Office", true),
            ("Cafe", false),
            ("Library", false),
        ];
        assert_eq!(names, expected.map(|(n, k)| (n.to_owned(), k)));
    }

    #[test]
    fn the_saved_network_in_use_comes_first_however_many_there_are() {
        let names: Vec<String> = (0..MOST + 3).map(|i| format!("Net {i}")).collect();
        let last = names.last().unwrap().clone();
        let listed = saved(names, Some((last.clone(), 40)));
        assert_eq!(listed.len(), MOST);
        assert_eq!((&listed[0].name, listed[0].signal), (&last, 40));
        assert!(listed[0].connected && listed[1..].iter().all(|s| !s.connected));
        assert_eq!(listed[1].name, "Net 0");
        // Not the full strength of one close by: nothing is known of it.
        assert_eq!(listed[1].signal, 0);
    }

    #[test]
    fn open_networks_need_no_password() {
        let profile = |authentication: &str, encryption: &str| {
            format!(
                "<authEncryption><authentication>{authentication}</authentication>\
                 <encryption>{encryption}</encryption></authEncryption>"
            )
        };
        assert!(needs_password(&profile("WPA2PSK", "AES")));
        assert!(needs_password(&profile("WPA3SAE", "AES")));
        // WEP calls its authentication open, and still has a key.
        assert!(needs_password(&profile("open", "WEP")));
        assert!(!needs_password(&profile("open", "none")));
        assert!(!needs_password(&profile("OWE", "AES")));
    }

    #[test]
    #[ignore = "asks Windows for this PC's Wi-Fi network over and over, watching memory"]
    fn joined_on_this_pc() {
        use windows::Win32::System::ProcessStatus::{
            K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
        };
        use windows::Win32::System::Threading::GetCurrentProcess;
        let private = || {
            let mut counters = PROCESS_MEMORY_COUNTERS::default();
            let size = std::mem::size_of_val(&counters) as u32;
            let _ = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size) };
            counters.PagefileUsage / 1024
        };
        let reader = crate::status::Reader::new();
        let id = adapter(reader.wlan().unwrap()).unwrap().id;
        println!("before {} KB", private());
        for round in 0..5 {
            let started = std::time::Instant::now();
            let mut found = None;
            for _ in 0..200 {
                found = joined(id);
            }
            let found = found.map(|(name, signal)| (name.len(), signal));
            let each = started.elapsed() / 200;
            println!("round {round}: {found:?} {each:?} a call, {} KB", private());
            // The saved networks as the menu gets them; their names stay unprinted.
            let mut listed = nearby(reader.wlan().unwrap(), id);
            for _ in 0..100 {
                listed = nearby(reader.wlan().unwrap(), id);
            }
            if let Nearby::Saved(stations, _) = listed {
                let locks: Vec<bool> = stations.iter().map(|s| s.secured).collect();
                println!("saved, locked: {locks:?}, {} KB", private());
            }
        }
    }

    #[test]
    #[ignore = "prints this PC's wired connection"]
    fn on_this_pc() {
        println!("{:?}", wired());
    }
}
