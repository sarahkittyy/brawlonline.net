//! The network check of Help > Network Diagnostics and of a bug
//! report. The NAT type from two STUN servers, UPnP and NAT-PMP at the router, and a traceroute to
//! the PC's own public address for a NAT above the router.

use crate::error::MainError;
use crate::net::default_gateway::{v4_default_gateway, NodeSpawner, Spawner};
use crate::net::nat_api::{NatTargets, PmpClient, UpnpClient};
use crate::net::stun;
use crate::network_report::{NetworkDiagnostics, PartialNetworkDiagnostics};
use crate::traceroute::{count_hops, CountHopsOptions, Hops};
use futures::future::BoxFuture;
use ppo_common::types::{NatType, PortMapping, Presence};
use ppo_core::Platform;
use serde_json::Value;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::UdpSocket;

// Two different machines: a router that gives every destination its own port shows it only toward
// two addresses. stun1 and stun2.l.google.com are one (74.125.250.129:19302), so every router
// passed as "normal" (bug reports #169 and #174, 2026-10-27: a port-changing router reported so).
pub const STUN_SERVER1: (&str, u16) = ("stun.l.google.com", 19302);
pub const STUN_SERVER2: (&str, u16) = ("stun.cloudflare.com", 3478);

/// The library's UPnP timeout, which the NAT-PMP request is given too.
const NATPMP_TIMEOUT_MS: u64 = 1800;

/// What the check reaches. `Default` is the real network; a test gives stand-ins on this PC.
#[derive(Clone)]
pub struct NetworkEnv {
    pub stun_servers: [(String, u16); 2],
    /// The matchmaking server, for the manual port's check (port_check.rs).
    pub matchmaking: (String, u16),
    /// `(await lookup(host, { family: 4 })).address`.
    pub lookup: Arc<dyn Fn(String) -> BoxFuture<'static, std::io::Result<Ipv4Addr>> + Send + Sync>,
    pub nat_targets: NatTargets,
    pub platform: Platform,
    /// How the default gateway's programs are run.
    pub spawner: Arc<dyn Spawner>,
    /// This PC's IPv4 addresses that are not internal: one search goes out from each.
    pub addresses: Arc<dyn Fn() -> Vec<Ipv4Addr> + Send + Sync>,
    /// `countHops(address)`.
    pub count_hops: Arc<dyn Fn(String) -> BoxFuture<'static, Result<Hops, MainError>> + Send + Sync>,
}

impl Default for NetworkEnv {
    fn default() -> Self {
        Self {
            stun_servers: [(STUN_SERVER1.0.to_string(), STUN_SERVER1.1), (STUN_SERVER2.0.to_string(), STUN_SERVER2.1)],
            matchmaking: (ppo_common::product::default_service_urls().matchmaking_host, crate::port_check::MATCHMAKING_PORT),
            lookup: Arc::new(|host| Box::pin(lookup_v4(host))),
            nat_targets: NatTargets::default(),
            platform: Platform::current(),
            spawner: Arc::new(NodeSpawner),
            addresses: Arc::new(external_v4_addresses),
            count_hops: Arc::new(|address| Box::pin(async move { count_hops(&address, CountHopsOptions::default()).await })),
        }
    }
}

/// The addresses `createUpnpClient()` binds a socket to, of those a search leaves from: every IPv4
/// address of `os.networkInterfaces()` that is not internal.
pub fn external_v4_addresses() -> Vec<Ipv4Addr> {
    crate::node_os::network_interfaces()
        .into_iter()
        .flat_map(|(_name, addresses)| addresses)
        .filter(|info| info.family == "IPv4" && !info.internal)
        .filter_map(|info| info.address.parse().ok())
        .collect()
}

/// `dns.lookup(host, { family: 4 })`: the system's resolver asked for IPv4 addresses only; the first.
pub async fn lookup_v4(host: String) -> std::io::Result<Ipv4Addr> {
    if let Ok(address) = host.parse::<Ipv4Addr>() {
        return Ok(address);
    }
    tokio::task::spawn_blocking(move || resolver::first_v4(&host)).await.map_err(std::io::Error::other)?
}

#[cfg(windows)]
mod resolver {
    use std::net::Ipv4Addr;
    use windows_sys::Win32::Networking::WinSock::{
        FreeAddrInfoW, GetAddrInfoW, WSAGetLastError, WSAStartup, ADDRINFOW, AF_INET, SOCKADDR_IN, SOCK_STREAM, WSADATA,
    };

    pub fn first_v4(host: &str) -> std::io::Result<Ipv4Addr> {
        let name: Vec<u16> = host.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: plain calls of the system's resolver; the list it gives is read while it lives
        // and freed once.
        unsafe {
            let mut data: WSADATA = std::mem::zeroed();
            WSAStartup(0x0202, &mut data);
            let mut hints: ADDRINFOW = std::mem::zeroed();
            hints.ai_family = i32::from(AF_INET);
            hints.ai_socktype = SOCK_STREAM;
            let mut list: *mut ADDRINFOW = std::ptr::null_mut();
            if GetAddrInfoW(name.as_ptr(), std::ptr::null(), &hints, &mut list) != 0 {
                return Err(std::io::Error::from_raw_os_error(WSAGetLastError()));
            }
            let mut found = None;
            let mut entry = list;
            while !entry.is_null() {
                if (*entry).ai_family == i32::from(AF_INET) && !(*entry).ai_addr.is_null() {
                    let address = &*((*entry).ai_addr as *const SOCKADDR_IN);
                    found = Some(Ipv4Addr::from(address.sin_addr.S_un.S_addr.to_ne_bytes()));
                    break;
                }
                entry = (*entry).ai_next;
            }
            FreeAddrInfoW(list);
            found.ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "ENOTFOUND"))
        }
    }
}

#[cfg(unix)]
mod resolver {
    use std::net::Ipv4Addr;

    pub fn first_v4(host: &str) -> std::io::Result<Ipv4Addr> {
        let name = std::ffi::CString::new(host).map_err(std::io::Error::other)?;
        // SAFETY: plain calls of the system's resolver; the list it gives is read while it lives
        // and freed once.
        unsafe {
            let mut hints: libc::addrinfo = std::mem::zeroed();
            hints.ai_family = libc::AF_INET;
            hints.ai_socktype = libc::SOCK_STREAM;
            let mut list: *mut libc::addrinfo = std::ptr::null_mut();
            if libc::getaddrinfo(name.as_ptr(), std::ptr::null(), &hints, &mut list) != 0 {
                return Err(std::io::Error::new(std::io::ErrorKind::NotFound, "ENOTFOUND"));
            }
            let mut found = None;
            let mut entry = list;
            while !entry.is_null() {
                if (*entry).ai_family == libc::AF_INET && !(*entry).ai_addr.is_null() {
                    let address = &*((*entry).ai_addr as *const libc::sockaddr_in);
                    found = Some(Ipv4Addr::from(address.sin_addr.s_addr.to_ne_bytes()));
                    break;
                }
                entry = (*entry).ai_next;
            }
            libc::freeaddrinfo(list);
            found.ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "ENOTFOUND"))
        }
    }
}

/// The network check. `found` gets each finding as soon as it is known, so a caller that stops
/// waiting (a bug report) still has the NAT type when the traceroute runs long.
pub async fn get_network_diagnostics(env: &NetworkEnv, found: Arc<Mutex<PartialNetworkDiagnostics>>) -> NetworkDiagnostics {
    let nat_and_cgnat = async {
        let (address, nat_type) = get_nat_type(env).await.unwrap_or((String::new(), NatType::Failed));
        {
            let mut found = found.lock().unwrap();
            found.address = Some(address.clone());
            found.nat_type = Some(nat_type);
        }
        // The traceroute (up to 9 s) runs while the router is asked for UPnP and NAT-PMP.
        let cgnat = if address.is_empty() { Presence::Failed } else { get_cgnat_presence(env, &address).await.unwrap_or(Presence::Failed) };
        found.lock().unwrap().cgnat = Some(cgnat);
        (address, nat_type, cgnat)
    };
    let port_mapping = async {
        let port_mapping =
            get_port_mapping_presence(env).await.unwrap_or(PortMapping { upnp: Presence::Failed, natpmp: Presence::Failed });
        found.lock().unwrap().port_mapping = Some(port_mapping);
        port_mapping
    };
    let ((address, nat_type, cgnat), port_mapping) = tokio::join!(nat_and_cgnat, port_mapping);
    NetworkDiagnostics { address, cgnat, nat_type, port_mapping }
}

async fn get_nat_type(env: &NetworkEnv) -> Result<(String, NatType), ()> {
    let [(host1, port1), (host2, port2)] = env.stun_servers.clone();
    let (ip1, ip2) = tokio::join!((env.lookup)(host1), (env.lookup)(host2));
    let (ip1, ip2) = (ip1.map_err(drop)?, ip2.map_err(drop)?);
    // createServer({ type: "udp4" }): one socket for both requests.
    let socket = UdpSocket::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0)).await.map_err(drop)?;
    let response1 = stun::request(&socket, SocketAddr::new(IpAddr::V4(ip1), port1)).await.map_err(drop)?;
    let response2 = stun::request(&socket, SocketAddr::new(IpAddr::V4(ip2), port2)).await.map_err(drop)?;
    // `mapped1.address` of an answer without the attribute throws.
    let mapped1 = response1.get_xor_address().ok_or(())?;
    let mapped2 = response2.get_xor_address().ok_or(())?;
    let nat_type = nat_type_of(
        &StunSeen { server: ip1.to_string(), address: mapped1.address.clone(), port: mapped1.port },
        &StunSeen { server: ip2.to_string(), address: mapped2.address.clone(), port: mapped2.port },
    );
    Ok((mapped1.address.clone(), nat_type))
}

/// One socket's public address and port as a STUN server saw them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StunSeen {
    pub server: String,
    pub address: String,
    pub port: u16,
}

/// The NAT type from one socket's public address and port as two STUN servers saw them: the same
/// toward both is a normal NAT, another address or port per destination a symmetric one (its
/// players are sent where the server saw it, so the strict routers' answers miss). Two answers from
/// one server address tell nothing.
pub fn nat_type_of(a: &StunSeen, b: &StunSeen) -> NatType {
    if a.server == b.server {
        return NatType::Unknown;
    }
    if a.address == b.address && a.port == b.port {
        NatType::Normal
    } else {
        NatType::Symmetric
    }
}

/// Where Node's dgram sends for the gateway the package found: nothing, null and "" are this PC;
/// `Err` for what Node refuses (not a string) and for a name (which Node would look up; no
/// gateway is one).
fn pmp_gateway(gateway: Option<&Value>) -> Result<Ipv4Addr, ()> {
    match gateway {
        None | Some(Value::Null) => Ok(Ipv4Addr::LOCALHOST),
        Some(Value::String(text)) if text.is_empty() => Ok(Ipv4Addr::LOCALHOST),
        Some(Value::String(text)) if crate::node_net::is_ipv4(text) => text.parse().map_err(drop),
        _ => Err(()),
    }
}

async fn get_port_mapping_presence(env: &NetworkEnv) -> Result<PortMapping, ()> {
    let upnp_client = UpnpClient::create(&(env.addresses)(), env.nat_targets.clone()).await;
    // The search leaves now; its answer is waited for beside the rest.
    let upnp = tokio::spawn(upnp_client.external_ip());

    let gateway = v4_default_gateway(env.platform, env.spawner.as_ref()).await.map_err(drop)?;
    let pmp_client = PmpClient::create(&env.nat_targets).await.map_err(drop)?;
    // library does not use a timeout for NAT-PMP, so we do it ourselves.
    let pmp = async {
        let Ok(gateway) = pmp_gateway(gateway.as_ref()) else { return Presence::Absent };
        match tokio::time::timeout(Duration::from_millis(NATPMP_TIMEOUT_MS), pmp_client.external_ip(gateway)).await {
            Ok(Ok(_)) => Presence::Present,
            _ => Presence::Absent,
        }
    };
    let (upnp, natpmp) = tokio::join!(upnp, pmp);
    let upnp = match upnp {
        Ok(Ok(())) => Presence::Present,
        _ => Presence::Absent,
    };
    Ok(PortMapping { upnp, natpmp })
}

/// One hop to our own public address: the router has it. More: another NAT above the router (CGNAT).
async fn get_cgnat_presence(env: &NetworkEnv, address: &str) -> Result<Presence, ()> {
    let Hops { hops, finished } = (env.count_hops)(address.to_string()).await.map_err(drop)?;
    if !finished && hops <= 1 {
        return Err(());
    }
    Ok(if hops == 1 { Presence::Absent } else { Presence::Present })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn google() -> StunSeen {
        StunSeen { server: "74.125.250.129".into(), address: "109.55.79.131".into(), port: 12113 }
    }

    #[test]
    fn is_normal_with_the_same_public_address_and_port_toward_two_servers() {
        assert_eq!(nat_type_of(&google(), &StunSeen { server: "162.159.207.0".into(), ..google() }), NatType::Normal);
    }

    #[test]
    fn is_symmetric_with_another_port_or_another_address_toward_the_second_server() {
        assert_eq!(nat_type_of(&google(), &StunSeen { server: "162.159.207.0".into(), port: 12114, ..google() }), NatType::Symmetric);
        assert_eq!(
            nat_type_of(&google(), &StunSeen { server: "162.159.207.0".into(), address: "109.55.77.185".into(), ..google() }),
            NatType::Symmetric
        );
    }

    #[test]
    fn tells_nothing_from_one_server_address_stun1_and_stun2_l_google_com_bug_report_169() {
        assert_eq!(nat_type_of(&google(), &google()), NatType::Unknown);
    }
}
