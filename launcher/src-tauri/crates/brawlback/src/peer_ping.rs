//! peer_ping.ts. The connection check Brawlback's matchmaking asks for before it makes a match
//! (`match_probe`): both candidates register one UDP socket with the server's rendezvous, learn each
//! other's address from its manifest, and ping each other directly. As Brawlback's client does it
//! (src-tauri/src/lib.rs run_peer_ping): ten pings 120 ms apart, the median round trip reported.

use crate::jsv;
use ppo_common::abort::AbortSignal;
use ppo_common::js;
use ppo_settings::js_json;
use ppo_settings::js_value::JsValue;
use serde::Serialize;
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::net::UdpSocket;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerPingRequest {
    pub probe_id: String,
    pub player_id: String,
    pub token: String,
    pub secret: String,
    pub rendezvous_addr: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum PeerPingResult {
    #[serde(rename_all = "camelCase")]
    Complete { ping_ms: f64, jitter_ms: f64, loss_percent: f64 },
    Unavailable { reason: String },
}

const REGISTRATION_MS: u64 = 4000;
const REGISTRATION_EVERY_MS: u64 = 200;
const MEASUREMENT_MS: u64 = 2200;
const PINGS: u32 = 10;
const PING_EVERY_MS: u64 = 120;

/// `host:port` or `[v6]:port` (`/^\[([^\]]+)\]:(\d+)$/`, else `/^([^:]+):(\d+)$/`).
pub fn split_host_port(address: &str) -> Option<(String, u16)> {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let parts = if let Some(rest) = address.strip_prefix('[') {
        rest.rsplit_once("]:")
            .filter(|(host, port)| !host.is_empty() && !host.contains(']') && digits(port))
            .or_else(|| plain_host_port(address, digits))
    } else {
        plain_host_port(address, digits)
    };
    let (host, port) = parts?;
    let port = js::string_to_number(port);
    (port > 0.0 && port < 65536.0).then(|| (host.to_string(), port as u16))
}

fn plain_host_port<'a>(address: &'a str, digits: impl Fn(&str) -> bool) -> Option<(&'a str, &'a str)> {
    let (host, port) = address.split_once(':')?;
    (!host.is_empty() && digits(port)).then_some((host, port))
}

/// `net.isIP(host)`: an IPv4 address in dotted quads or an IPv6 one (with a zone, as Node's check takes).
pub fn is_ip(host: &str) -> bool {
    if host.parse::<Ipv4Addr>().is_ok() {
        return true;
    }
    let (address, zone) = match host.split_once('%') {
        Some((address, zone)) => (address, Some(zone)),
        None => (host, None),
    };
    if let Some(zone) = zone {
        if zone.is_empty() || !zone.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | ':')) {
            return false;
        }
    }
    address.parse::<Ipv6Addr>().is_ok()
}

fn is_ipv6(host: &str) -> bool {
    is_ip(host) && host.parse::<Ipv4Addr>().is_err()
}

/// One round trip of `summarize`'s samples.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    pub nonce: f64,
    pub micros: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub ping_ms: f64,
    pub jitter_ms: f64,
    pub loss_percent: f64,
}

/// `Math.max(a, b)`: NaN when either is.
fn js_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.max(b)
    }
}

/// The round trips' median, their mean step (jitter) and the share lost, worst peer first. `samples`
/// are the Map's entries in its order.
pub fn summarize(samples: &[(String, Vec<Sample>)], sent: f64) -> Summary {
    let mut median = 0.0;
    let mut jitter = 0.0;
    let mut loss = 0.0;
    for (_, peer) in samples {
        let mut ordered = peer.clone();
        js::sort_by_number(&mut ordered, |a, b| a.nonce - b.nonce);
        let mut trips: Vec<f64> = ordered.iter().map(|s| s.micros).collect();
        js::sort_by_number(&mut trips, |a, b| a - b);
        // `trips[Math.floor(trips.length / 2)]`: undefined (NaN in Math.max) for no samples.
        median = js_max(median, trips.get(trips.len() / 2).copied().unwrap_or(f64::NAN));
        if ordered.len() > 1 {
            let mut steps = 0.0;
            for i in 1..ordered.len() {
                steps += (ordered[i].micros - ordered[i - 1].micros).abs();
            }
            jitter = js_max(jitter, (steps / (ordered.len() - 1) as f64).floor());
        }
        let count = js_max(1.0, sent);
        loss = js_max(loss, (((count - ordered.len() as f64) * 100.0 + (count / 2.0).floor()) / count).floor());
    }
    Summary {
        ping_ms: ((median + 500.0) / 1000.0).floor(),
        jitter_ms: ((jitter + 500.0) / 1000.0).floor(),
        loss_percent: loss,
    }
}

/// An unbound UDP socket of the family (`dgram.createSocket("udp4" | "udp6")`), bound to port 0 of
/// every address; Node's udp6 sockets take IPv4 too (`ipv6Only: false`).
fn udp_socket(family: u8) -> std::io::Result<UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    let (domain, any) = if family == 6 {
        (Domain::IPV6, SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0))
    } else {
        (Domain::IPV4, SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0))
    };
    let socket = Socket::new(domain, Type::DGRAM, Some(Protocol::UDP))?;
    if family == 6 {
        socket.set_only_v6(false)?;
    }
    socket.set_nonblocking(true)?;
    socket.bind(&any.into())?;
    UdpSocket::from_std(socket.into())
}

/// A socket address for `host` (an address, as Node's `send` takes it) and `port`.
fn socket_addr(host: &str, port: u16) -> Option<SocketAddr> {
    if let Ok(v4) = host.parse::<Ipv4Addr>() {
        return Some(SocketAddr::new(IpAddr::V4(v4), port));
    }
    let (address, zone) = host.split_once('%').map_or((host, None), |(a, z)| (a, Some(z)));
    let v6 = address.parse::<Ipv6Addr>().ok()?;
    let scope = zone.and_then(|z| z.parse::<u32>().ok()).unwrap_or(0);
    Some(SocketAddr::V6(std::net::SocketAddrV6::new(v6, port, 0, scope)))
}

/// The address this computer reaches `host` from (what the peers on the same network use).
async fn routed_address(host: &str, port: u16, family: u8) -> Option<String> {
    let probe = udp_socket(family).ok()?;
    probe.connect(socket_addr(host, port)?).await.ok()?;
    Some(probe.local_addr().ok()?.ip().to_string())
}

#[derive(Default)]
struct Shared {
    peers: Vec<(String, u16, String)>,
    sent_at: HashMap<String, Instant>,
    /// The Map's entries in its insertion order.
    samples: Vec<(String, Vec<Sample>)>,
}

impl Shared {
    fn set_samples(&mut self, key: &str) {
        match self.samples.iter_mut().find(|(k, _)| k == key) {
            Some(entry) => entry.1 = Vec::new(),
            None => self.samples.push((key.to_string(), Vec::new())),
        }
    }
}

/// `JSON.stringify` of an object of these text and number fields.
fn packet<const N: usize>(fields: [(&str, JsValue); N]) -> Vec<u8> {
    jsv::stringify(&jsv::object(fields)).unwrap_or_default().into_bytes()
}

fn equals_text(value: &JsValue, text: &str) -> bool {
    matches!(value, JsValue::String(s) if s == text)
}

/// Runs one connection check. Never fails: a check that can't be made is `Unavailable`.
pub async fn run_peer_ping(request: &PeerPingRequest, signal: Option<&AbortSignal>) -> PeerPingResult {
    let unavailable = |reason: &str| PeerPingResult::Unavailable { reason: reason.into() };
    let Some((target_host, target_port)) = split_host_port(&request.rendezvous_addr) else {
        return unavailable("rendezvous address is not valid");
    };
    let mut host = target_host.clone();
    let mut family: u8 = if is_ipv6(&host) { 6 } else { 4 };
    if !is_ip(&host) {
        match tokio::net::lookup_host((host.as_str(), 0)).await.ok().and_then(|mut found| found.next()) {
            Some(found) => {
                host = found.ip().to_string();
                family = if found.is_ipv6() { 6 } else { 4 };
            }
            None => return unavailable("rendezvous address could not be resolved"),
        }
    }
    let Some(local_ip) = routed_address(&host, target_port, family).await else {
        return unavailable("rendezvous route failed");
    };
    let Ok(socket) = udp_socket(family) else {
        return unavailable("measurement socket bind failed");
    };
    let socket = Arc::new(socket);
    let local_port = socket.local_addr().map(|a| a.port()).unwrap_or(0);
    let local_endpoint = if family == 6 { format!("[{local_ip}]:{local_port}") } else { format!("{local_ip}:{local_port}") };

    let shared = Arc::new(Mutex::new(Shared::default()));
    let send = {
        let socket = socket.clone();
        move |payload: Vec<u8>, port: u16, address: String| {
            // `socket.send(..., () => undefined)`: queued at once, errors dropped.
            if let Some(to) = socket_addr(&address, port) {
                let _ = socket.try_send_to(&payload, to);
            }
        }
    };

    let receiving = {
        let (socket, shared, send, request) = (socket.clone(), shared.clone(), send.clone(), request.clone());
        tokio::spawn(async move {
            let mut buffer = vec![0u8; 65_536];
            loop {
                let Ok((n, source)) = socket.recv_from(&mut buffer).await else { continue };
                let text = String::from_utf8_lossy(&buffer[..n]).into_owned();
                let Some(packet_value) = js_json::parse(&text).ok().filter(jsv::is_record) else { continue };
                let field = |key: &str| jsv::get(&packet_value, key);
                let mut state = shared.lock().unwrap();
                if equals_text(field("type"), "manifest") && equals_text(field("match_id"), &request.probe_id) && state.peers.is_empty() {
                    if let JsValue::Array(players) = field("players") {
                        for player in players {
                            if !jsv::is_record(player) || equals_text(jsv::get(player, "player_id"), &request.player_id) {
                                continue;
                            }
                            let Some(endpoint) = jsv::as_string(jsv::get(player, "endpoint")) else { continue };
                            // Only addresses, never names: the manifest is the server's word about the other player.
                            if let Some((peer_host, peer_port)) = split_host_port(endpoint) {
                                if is_ip(&peer_host) && state.peers.len() < 3 {
                                    let key = format!("{peer_host}:{peer_port}");
                                    state.peers.push((peer_host, peer_port, key.clone()));
                                    state.set_samples(&key);
                                }
                            }
                        }
                    }
                    continue;
                }
                if !equals_text(field("probe_id"), &request.probe_id) || !equals_text(field("secret"), &request.secret) {
                    continue;
                }
                let JsValue::Number(nonce) = *field("nonce") else { continue };
                if !js::is_integer(nonce) {
                    continue;
                }
                let source_address = source.ip().to_string();
                if equals_text(field("type"), "ping") {
                    drop(state);
                    send(
                        packet([
                            ("type", jsv::s("pong")),
                            ("probe_id", jsv::s(&request.probe_id)),
                            ("secret", jsv::s(&request.secret)),
                            ("nonce", jsv::n(nonce)),
                        ]),
                        source.port(),
                        source_address,
                    );
                } else if equals_text(field("type"), "pong") {
                    let key = format!("{source_address}:{}", source.port());
                    let sent_key = format!("{key}/{}", js::number_to_string(nonce));
                    let started = state.sent_at.get(&sent_key).copied();
                    let has_list = state.samples.iter().any(|(k, _)| *k == key);
                    if let (Some(started), true) = (started, has_list) {
                        state.sent_at.remove(&sent_key);
                        let micros = started.elapsed().as_micros() as f64;
                        if let Some((_, list)) = state.samples.iter_mut().find(|(k, _)| *k == key) {
                            list.push(Sample { nonce, micros });
                        }
                    }
                }
            }
        })
    };

    let sleep = |ms: u64| tokio::time::sleep(Duration::from_millis(ms));
    let aborted = || signal.is_some_and(|s| s.aborted());
    let result = async {
        let registration = packet([
            ("type", jsv::s("register")),
            ("match_id", jsv::s(&request.probe_id)),
            ("player_id", jsv::s(&request.player_id)),
            ("token", jsv::s(&request.token)),
            ("local_endpoint", jsv::s(&local_endpoint)),
        ]);
        let register_until = Instant::now() + Duration::from_millis(REGISTRATION_MS);
        while shared.lock().unwrap().peers.is_empty() {
            if aborted() {
                return unavailable("cancelled");
            }
            if Instant::now() >= register_until {
                return unavailable("rendezvous manifest timed out");
            }
            send(registration.clone(), target_port, host.clone());
            sleep(REGISTRATION_EVERY_MS).await;
        }
        let measure_until = Instant::now() + Duration::from_millis(MEASUREMENT_MS);
        let mut nonce = 0u32;
        while Instant::now() < measure_until {
            if aborted() {
                return unavailable("cancelled");
            }
            if nonce < PINGS {
                nonce += 1;
                let peers = shared.lock().unwrap().peers.clone();
                for (peer_host, peer_port, key) in peers {
                    shared.lock().unwrap().sent_at.insert(format!("{key}/{nonce}"), Instant::now());
                    send(
                        packet([
                            ("type", jsv::s("ping")),
                            ("probe_id", jsv::s(&request.probe_id)),
                            ("secret", jsv::s(&request.secret)),
                            ("nonce", jsv::n(f64::from(nonce))),
                        ]),
                        peer_port,
                        peer_host,
                    );
                }
            }
            sleep(PING_EVERY_MS).await;
        }
        let state = shared.lock().unwrap();
        if state.samples.iter().any(|(_, list)| list.is_empty()) {
            return unavailable("one or more peers returned no samples");
        }
        let summary = summarize(&state.samples, f64::from(nonce));
        PeerPingResult::Complete { ping_ms: summary.ping_ms, jitter_ms: summary.jitter_ms, loss_percent: summary.loss_percent }
    }
    .await;
    receiving.abort();
    result
}
