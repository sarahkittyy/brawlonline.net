//! Node's `os.networkInterfaces()` (libuv's `uv_interface_addresses` and lib/os.js), as far as the
//! main module reads it: each address's interface name, family, `internal` and, for IPv4, its
//! netmask and `cidr`. Not a file of the TypeScript.

/// One address of `os.networkInterfaces()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkInterfaceInfo {
    pub address: String,
    /// "IPv4" or "IPv6".
    pub family: &'static str,
    pub internal: bool,
    /// IPv4 only here: the netmask as text.
    pub netmask: Option<String>,
    /// IPv4 only here: `address/prefix`, or `None` (null) for a netmask with holes.
    pub cidr: Option<String>,
}

/// lib/os.js `getCIDR(address, netmask, "IPv4")`: the number of ones, octet by octet as Node counts
/// them, or `None` when an octet has a zero before a one.
pub fn get_cidr_v4(address: &str, netmask: [u8; 4]) -> Option<String> {
    let mut ones = 0;
    let mut has_zeros = false;
    for part in netmask {
        if has_zeros {
            if part != 0 {
                return None;
            }
        } else {
            let binary_ones = part.count_ones();
            ones += binary_ones;
            if binary_ones != 8 {
                // `binary.toString(2)` has no leading zeros: "01" is a zero after the first one.
                if format!("{part:b}").contains("01") {
                    return None;
                }
                has_zeros = true;
            }
        }
    }
    Some(format!("{address}/{ones}"))
}

fn v4_info(address: [u8; 4], netmask: [u8; 4], internal: bool) -> NetworkInterfaceInfo {
    let text = std::net::Ipv4Addr::from(address).to_string();
    NetworkInterfaceInfo {
        cidr: get_cidr_v4(&text, netmask),
        netmask: Some(std::net::Ipv4Addr::from(netmask).to_string()),
        address: text,
        family: "IPv4",
        internal,
    }
}

fn v6_info(address: [u8; 16], internal: bool) -> NetworkInterfaceInfo {
    NetworkInterfaceInfo {
        address: std::net::Ipv6Addr::from(address).to_string(),
        family: "IPv6",
        internal,
        netmask: None,
        cidr: None,
    }
}

/// The object's entries in `Object.entries` order: a name's addresses together, names in the order
/// the system first gave them (a name that is a whole number first, as JavaScript orders keys).
fn grouped(addresses: Vec<(String, NetworkInterfaceInfo)>) -> Vec<(String, Vec<NetworkInterfaceInfo>)> {
    let mut out: Vec<(String, Vec<NetworkInterfaceInfo>)> = Vec::new();
    for (name, info) in addresses {
        match out.iter_mut().find(|(n, _)| *n == name) {
            Some((_, infos)) => infos.push(info),
            None => out.push((name, vec![info])),
        }
    }
    let index = |name: &str| -> Option<u32> {
        if name.is_empty() || (name.len() > 1 && name.starts_with('0')) || !name.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        name.parse::<u32>().ok().filter(|n| *n != u32::MAX)
    };
    let (mut numbered, named): (Vec<_>, Vec<_>) = out.into_iter().partition(|(name, _)| index(name).is_some());
    numbered.sort_by_key(|(name, _)| index(name));
    numbered.into_iter().chain(named).collect()
}

/// `os.networkInterfaces()`. Empty when the system's call fails (Node throws there).
pub fn network_interfaces() -> Vec<(String, Vec<NetworkInterfaceInfo>)> {
    grouped(system::addresses())
}

#[cfg(windows)]
mod system {
    use super::{v4_info, v6_info, NetworkInterfaceInfo};
    use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_SUCCESS};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetAdaptersAddresses, GAA_FLAG_INCLUDE_PREFIX, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
        GAA_FLAG_SKIP_MULTICAST, IF_TYPE_SOFTWARE_LOOPBACK, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN, SOCKADDR_IN6};

    pub fn addresses() -> Vec<(String, NetworkInterfaceInfo)> {
        let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER | GAA_FLAG_INCLUDE_PREFIX;
        let mut size: u32 = 16 * 1024;
        let mut buffer: Vec<u64> = Vec::new();
        // The list can grow between two calls: asked again while the buffer is too small.
        for _ in 0..8 {
            buffer = vec![0u64; (size as usize).div_ceil(8)];
            let result = unsafe {
                GetAdaptersAddresses(AF_UNSPEC as u32, flags, std::ptr::null(), buffer.as_mut_ptr().cast(), &mut size)
            };
            if result == ERROR_SUCCESS {
                break;
            }
            if result != ERROR_BUFFER_OVERFLOW {
                return Vec::new();
            }
        }
        let mut out = Vec::new();
        let mut adapter = buffer.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        while !adapter.is_null() {
            let a = unsafe { &*adapter };
            adapter = a.Next;
            if a.OperStatus != IfOperStatusUp || a.FirstUnicastAddress.is_null() {
                continue;
            }
            let name = unsafe {
                let mut len = 0;
                while *a.FriendlyName.add(len) != 0 {
                    len += 1;
                }
                String::from_utf16_lossy(std::slice::from_raw_parts(a.FriendlyName, len))
            };
            let internal = a.IfType == IF_TYPE_SOFTWARE_LOOPBACK;
            let mut unicast = a.FirstUnicastAddress;
            while !unicast.is_null() {
                let u = unsafe { &*unicast };
                unicast = u.Next;
                let sockaddr = u.Address.lpSockaddr;
                if sockaddr.is_null() {
                    continue;
                }
                let prefix = u.OnLinkPrefixLength as u32;
                let family = unsafe { (*sockaddr).sa_family };
                if family == AF_INET6 {
                    let v6 = unsafe { &*sockaddr.cast::<SOCKADDR_IN6>() };
                    out.push((name.clone(), v6_info(unsafe { v6.sin6_addr.u.Byte }, internal)));
                } else if family == AF_INET {
                    let v4 = unsafe { &*sockaddr.cast::<SOCKADDR_IN>() };
                    let address = unsafe { v4.sin_addr.S_un.S_addr }.to_ne_bytes();
                    // libuv: (prefix_len > 0) ? htonl(0xffffffff << (32 - prefix_len)) : 0
                    let mask: u32 = if prefix > 0 { 0xffff_ffffu32.checked_shl(32 - prefix.min(32)).unwrap_or(0) } else { 0 };
                    out.push((name.clone(), v4_info(address, mask.to_be_bytes(), internal)));
                }
            }
        }
        out
    }
}

#[cfg(unix)]
mod system {
    use super::{v4_info, v6_info, NetworkInterfaceInfo};

    pub fn addresses() -> Vec<(String, NetworkInterfaceInfo)> {
        let mut out = Vec::new();
        let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
        if unsafe { libc::getifaddrs(&mut list) } != 0 {
            return out;
        }
        let mut entry = list;
        while !entry.is_null() {
            let e = unsafe { &*entry };
            entry = e.ifa_next;
            let flags = e.ifa_flags as i32;
            if flags & libc::IFF_UP == 0 || flags & libc::IFF_RUNNING == 0 || e.ifa_addr.is_null() {
                continue;
            }
            let family = unsafe { (*e.ifa_addr).sa_family } as i32;
            let name = unsafe { std::ffi::CStr::from_ptr(e.ifa_name) }.to_string_lossy().into_owned();
            let internal = flags & libc::IFF_LOOPBACK != 0;
            if family == libc::AF_INET {
                let address = unsafe { (*e.ifa_addr.cast::<libc::sockaddr_in>()).sin_addr.s_addr }.to_ne_bytes();
                let netmask = if e.ifa_netmask.is_null() {
                    [0; 4]
                } else {
                    unsafe { (*e.ifa_netmask.cast::<libc::sockaddr_in>()).sin_addr.s_addr }.to_ne_bytes()
                };
                out.push((name, v4_info(address, netmask, internal)));
            } else if family == libc::AF_INET6 {
                let address = unsafe { (*e.ifa_addr.cast::<libc::sockaddr_in6>()).sin6_addr.s6_addr };
                out.push((name, v6_info(address, internal)));
            }
            // (The raw device entries, AF_PACKET and AF_LINK, are not addresses to Node.)
        }
        unsafe { libc::freeifaddrs(list) };
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_prefix_is_counted_as_node_counts_it() {
        assert_eq!(get_cidr_v4("192.168.1.20", [255, 255, 255, 0]).as_deref(), Some("192.168.1.20/24"));
        assert_eq!(get_cidr_v4("10.0.0.1", [255, 255, 255, 255]).as_deref(), Some("10.0.0.1/32"));
        assert_eq!(get_cidr_v4("10.0.0.1", [0, 0, 0, 0]).as_deref(), Some("10.0.0.1/0"));
        assert_eq!(get_cidr_v4("10.0.0.1", [255, 254, 0, 0]).as_deref(), Some("10.0.0.1/15"));
        // A zero before a one inside an octet, or a one after a short octet: no prefix.
        assert_eq!(get_cidr_v4("10.0.0.1", [255, 253, 0, 0]), None);
        assert_eq!(get_cidr_v4("10.0.0.1", [255, 0, 255, 0]), None);
        // Node reads an octet's digits without its leading zeros: 15 is "1111", four ones and no hole.
        assert_eq!(get_cidr_v4("10.0.0.1", [255, 15, 0, 0]).as_deref(), Some("10.0.0.1/12"));
    }

    #[test]
    fn a_names_addresses_are_together_and_number_names_first() {
        let info = |a: u8| v4_info([10, 0, 0, a], [255, 0, 0, 0], false);
        let entries = grouped(vec![("b".into(), info(1)), ("7".into(), info(2)), ("b".into(), info(3)), ("3".into(), info(4))]);
        let shape: Vec<(String, Vec<String>)> =
            entries.into_iter().map(|(n, infos)| (n, infos.into_iter().map(|i| i.address).collect())).collect();
        assert_eq!(
            shape,
            vec![
                ("3".to_string(), vec!["10.0.0.4".to_string()]),
                ("7".to_string(), vec!["10.0.0.2".to_string()]),
                ("b".to_string(), vec!["10.0.0.1".to_string(), "10.0.0.3".to_string()]),
            ]
        );
    }
}
