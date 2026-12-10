//! The wired and Wi-Fi connections, for the menu bar's icons and their menus.

use std::net::Ipv4Addr;

use windows::Win32::NetworkManagement::IpHelper::{
    GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
    GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses, GetBestInterface, IF_TYPE_ETHERNET_CSMACD,
    IP_ADAPTER_ADDRESSES_LH,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};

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
    #[ignore = "prints this PC's wired connection"]
    fn on_this_pc() {
        println!("{:?}", wired());
    }
}
