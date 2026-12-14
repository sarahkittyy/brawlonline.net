//! main/netplay_networks.ts.

use crate::node_os::{network_interfaces, NetworkInterfaceInfo};
use serde::Serialize;

/// One of the PC's IPv4 addresses, for Settings' "Network for online games".
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NetplayNetwork {
    /// The adapter's name ("ZeroTier One [8056c2e21c000001]", "Ethernet", "ztks54inm2").
    pub name: String,
    /// "a.b.c.d/prefix": the value the setting keeps (Dolphin's `[Online] LanIP`).
    pub cidr: String,
}

/// The PC's IPv4 addresses other than loopback, in the OS's order.
pub fn list_netplay_networks() -> Vec<NetplayNetwork> {
    list_netplay_networks_of(&network_interfaces())
}

/// `listNetplayNetworks(interfaces)`.
pub fn list_netplay_networks_of(interfaces: &[(String, Vec<NetworkInterfaceInfo>)]) -> Vec<NetplayNetwork> {
    let mut networks = Vec::new();
    for (name, infos) in interfaces {
        for info in infos {
            // (Node 18.0-18.3 gave the family as a number; `NetworkInterfaceInfo` has the one form.)
            let ipv4 = info.family == "IPv4";
            if let Some(cidr) = info.cidr.as_deref().filter(|cidr| !cidr.is_empty()) {
                if ipv4 && !info.internal && !info.address.starts_with("169.254.") {
                    networks.push(NetplayNetwork { name: name.clone(), cidr: cidr.to_string() });
                }
            }
        }
    }
    networks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(address: &str, cidr: Option<&str>) -> NetworkInterfaceInfo {
        NetworkInterfaceInfo {
            address: address.into(),
            cidr: cidr.map(String::from),
            family: "IPv4",
            internal: false,
            netmask: Some(String::new()),
        }
    }

    #[test]
    fn lists_the_ipv4_addresses_with_their_prefix_not_loopback_ipv6_or_link_local_ones() {
        let networks = list_netplay_networks_of(&[
            (
                "Ethernet".into(),
                vec![
                    info("192.168.1.20", Some("192.168.1.20/24")),
                    NetworkInterfaceInfo { family: "IPv6", ..info("fe80::1", Some("fe80::1/64")) },
                ],
            ),
            ("ZeroTier One [8056c2e21c000001]".into(), vec![info("10.147.17.5", Some("10.147.17.5/24"))]),
            (
                "Loopback Pseudo-Interface 1".into(),
                vec![NetworkInterfaceInfo { internal: true, ..info("127.0.0.1", Some("127.0.0.1/8")) }],
            ),
            ("Ethernet 2".into(), vec![info("169.254.10.3", Some("169.254.10.3/16"))]),
            ("Tailscale".into(), vec![info("100.101.2.3", Some("100.101.2.3/32")), info("100.101.2.4", None)]),
        ]);
        assert_eq!(
            networks,
            vec![
                NetplayNetwork { name: "Ethernet".into(), cidr: "192.168.1.20/24".into() },
                NetplayNetwork { name: "ZeroTier One [8056c2e21c000001]".into(), cidr: "10.147.17.5/24".into() },
                NetplayNetwork { name: "Tailscale".into(), cidr: "100.101.2.3/32".into() },
            ]
        );
    }
}
