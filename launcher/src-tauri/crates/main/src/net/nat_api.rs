//! `@xmcl/nat-api` 0.4.3 as main/network_diagnostics.ts uses it: `createUpnpClient()` and its
//! `externalIp()` (SSDP search, the device's description, the GetExternalIPAddress SOAP call), and
//! `createPmpClient(gateway)` and its `externalIp()` (NAT-PMP). The datagrams, the HTTP requests
//! and what counts as an answer are the package's (lib/ssdp.ts, lib/device.ts, lib/upnp.ts, lib/pmp.ts).

use super::http1;
use super::xml::{self, Node};
use crate::js_regex::is_space;
use ppo_common::js::json_string;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::time::Duration;
use tokio::net::UdpSocket;
use url::Url;

pub const MULTICAST_IP_ADDRESS: Ipv4Addr = Ipv4Addr::new(239, 255, 255, 250);
pub const MULTICAST_PORT: u16 = 1900;
/// What `findGateway` searches for.
pub const GATEWAY_DEVICE: &str = "urn:schemas-upnp-org:device:InternetGatewayDevice:1";
/// `UpnpClient.timeout`: how long a gateway's answer to the search is waited for.
pub const UPNP_TIMEOUT_MS: u64 = 1800;
/// `Device.services`: the services whose GetExternalIPAddress is called, in this order of preference.
pub const WAN_SERVICES: [&str; 3] = [
    "urn:schemas-upnp-org:service:WANIPConnection:1",
    "urn:schemas-upnp-org:service:WANIPConnection:2",
    "urn:schemas-upnp-org:service:WANPPPConnection:1",
];

pub const PMP_CLIENT_PORT: u16 = 5350;
pub const PMP_SERVER_PORT: u16 = 5351;

/// Where the datagrams go: the package's constants, or a test's stand-ins on this PC.
#[derive(Debug, Clone)]
pub struct NatTargets {
    pub ssdp: SocketAddr,
    pub pmp_client_port: u16,
    pub pmp_server_port: u16,
}

impl Default for NatTargets {
    fn default() -> Self {
        Self {
            ssdp: SocketAddr::V4(SocketAddrV4::new(MULTICAST_IP_ADDRESS, MULTICAST_PORT)),
            pmp_client_port: PMP_CLIENT_PORT,
            pmp_server_port: PMP_SERVER_PORT,
        }
    }
}

/// The search datagram (`Ssdp.search(device)`).
pub fn search_query(target: SocketAddr, device: &str) -> Vec<u8> {
    format!("M-SEARCH * HTTP/1.1\r\nHOST: {}:{}\r\nMAN: \"ssdp:discover\"\r\nMX: 1\r\nST: {device}\r\n\r\n", target.ip(), target.port())
        .into_bytes()
}

fn is_line_terminator(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

/// `Ssdp._parseMimeHeader`: the headers of an answer, names in lower case; a name given twice keeps
/// its last value.
pub fn parse_mime_header(header: &str) -> Vec<(String, String)> {
    let mut headers: Vec<(String, String)> = Vec::new();
    for line in header.split("\r\n") {
        // /^([^:]*)\s*:\s*(.*)$/
        let Some((key, rest)) = line.split_once(':') else { continue };
        let value = rest.trim_start_matches(is_space);
        if value.contains(is_line_terminator) {
            continue;
        }
        let key = key.to_lowercase();
        match headers.iter_mut().find(|(k, _)| *k == key) {
            Some((_, existing)) => *existing = value.to_string(),
            None => headers.push((key, value.to_string())),
        }
    }
    headers
}

/// `Ssdp._parseResponse`: the headers of a datagram that is an answer or an announcement with an
/// `st`, else `None`.
pub fn parse_response(response: &str) -> Option<Vec<(String, String)>> {
    // /^(HTTP|NOTIFY)/m
    let starts = |line: &str| line.starts_with("HTTP") || line.starts_with("NOTIFY");
    if !response.split(is_line_terminator).any(starts) {
        return None;
    }
    let headers = parse_mime_header(response);
    let st = headers.iter().find(|(key, _)| key == "st").map(|(_, value)| value.as_str());
    if st.is_none_or(str::is_empty) {
        return None;
    }
    Some(headers)
}

fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
}

/// Why a UPnP call did not give an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NatError(pub String);

impl From<std::io::Error> for NatError {
    fn from(err: std::io::Error) -> Self {
        NatError(err.to_string())
    }
}

/// `getAllServicesDevices(device).services`: the services of a device and of the devices in it,
/// a device's own after those of the devices in it.
pub fn all_services(device: &Node) -> Vec<&Node> {
    fn traverse<'a>(device: &'a Node, services: &mut Vec<&'a Node>) {
        if !device.truthy() {
            return;
        }
        if let Some(devices) = device.get("deviceList").filter(|n| n.truthy()).and_then(|list| list.get("device")).filter(|n| n.truthy()) {
            for device in devices.to_array() {
                traverse(device, services);
            }
        }
        if let Some(found) = device.get("serviceList").filter(|n| n.truthy()).and_then(|list| list.get("service")).filter(|n| n.truthy()) {
            for service in found.to_array() {
                if service.truthy() {
                    services.push(service);
                }
            }
        }
    }
    let mut services = Vec::new();
    traverse(device, &mut services);
    services
}

/// `Device._getService`'s answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceInfo {
    pub service: String,
    pub scpd_url: String,
    pub control_url: String,
}

/// `Device._getService(types)` on a description already fetched from `device_url`.
pub fn get_service(description: &str, device_url: &str) -> Result<ServiceInfo, NatError> {
    let info = xml::parse(description, false).map_err(|err| NatError(err.0))?;
    // `info.root.device`: a TypeError without a root.
    let root = info.get("root").ok_or_else(|| NatError("Cannot read properties of undefined (reading 'device')".into()))?;
    let device = root
        .get("device")
        .filter(|device| device.truthy())
        .ok_or_else(|| NatError(format!("Invalid router device service! {description}")))?;
    let services = all_services(device);
    let wanted: Vec<&Node> = services
        .into_iter()
        .filter(|service| service.get("serviceType").and_then(Node::as_text).is_some_and(|t| WAN_SERVICES.contains(&t)))
        .collect();
    let first = wanted.first().ok_or_else(|| NatError("Service not found".into()))?;
    let (Some(control), Some(scpd)) =
        (first.get("controlURL").filter(|n| n.truthy()), first.get("SCPDURL").filter(|n| n.truthy()))
    else {
        return Err(NatError("Service not found".into()));
    };
    // (`info.baseUrl` is never there: the base is the description's own address.)
    let base = Url::parse(device_url).map_err(|err| NatError(err.to_string()))?;
    // The package's stray console.log.
    println!("{device_url}");
    let add_prefix = |u: &Node| -> Result<String, NatError> {
        let u = u.js_string();
        let uri = Url::parse(&u).or_else(|_| base.join(&u)).map_err(|err| NatError(err.to_string()))?;
        Ok(uri.to_string())
    };
    Ok(ServiceInfo {
        service: first.get("serviceType").and_then(Node::as_text).unwrap_or_default().to_string(),
        scpd_url: add_prefix(scpd)?,
        control_url: add_prefix(control)?,
    })
}

/// `hostname[:port]` as a URL has them: the port only when it is not the scheme's own.
fn host_with_port(url: &Url) -> String {
    match url.port() {
        Some(port) => format!("{}:{port}", url.host_str().unwrap_or("")),
        None => url.host_str().unwrap_or("").to_string(),
    }
}

/// The host to connect to: an IPv6 address without its brackets.
fn connect_host(url: &Url) -> String {
    match url.host() {
        Some(url::Host::Ipv6(address)) => address.to_string(),
        _ => url.host_str().unwrap_or("").to_string(),
    }
}

fn path_and_query(url: &Url) -> String {
    match url.query() {
        Some(query) => format!("{}?{query}", url.path()),
        None => url.path().to_string(),
    }
}

/// The description request as undici 6.0.1 writes it (`request(url, { method: "GET", dispatcher })`).
pub fn description_request(url: &Url) -> Vec<u8> {
    format!("GET {} HTTP/1.1\r\nhost: {}\r\nconnection: keep-alive\r\n\r\n", path_and_query(url), host_with_port(url)).into_bytes()
}

/// The body of `Device.run(action, {})`.
pub fn soap_body(service: &str, action: &str) -> String {
    format!(
        "<?xml version=\"1.0\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" \
         s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:{action} xmlns:u={}></u:{action}></s:Body></s:Envelope>",
        json_string(service)
    )
}

/// The SOAP call as Node's `http.request` writes it: the package's headers in its order with its
/// spelling, then Node's `Host`.
pub fn soap_request(control_url: &Url, service: &str, action: &str) -> Vec<u8> {
    let body = soap_body(service, action);
    let mut host = control_url.host_str().unwrap_or("").to_string();
    if let Some(port) = control_url.port().filter(|port| *port != 80) {
        host = format!("{host}:{port}");
    }
    format!(
        "POST {} HTTP/1.1\r\nContent-Type: text/xml; charset=\"utf-8\"\r\nContent-Length: {}\r\nconnection: close\r\nSOAPAction: {}\r\nHost: {host}\r\n\r\n{body}",
        path_and_query(control_url),
        body.len(),
        json_string(&format!("{service}#{action}")),
    )
    .into_bytes()
}

/// Whether the answer to GetExternalIPAddress is one (`UpnpClient.externalIp` finding its key).
pub fn is_external_ip_response(body: &str) -> Result<(), NatError> {
    let parsed = xml::parse(body, true).map_err(|err| NatError(err.0))?;
    let envelope = parsed
        .get("s:Envelope")
        .ok_or_else(|| NatError("Cannot read properties of undefined (reading 's:Body')".into()))?;
    // `Object.keys(parsedBody)`: a TypeError without a body; a text's or an array's keys are indexes.
    let soap_body = envelope.get("s:Body").ok_or_else(|| NatError("Cannot convert undefined or null to object".into()))?;
    let found = match soap_body {
        // /:GetExternalIPAddressResponse$/
        Node::Object(entries) => entries.iter().any(|(key, _)| key.ends_with(":GetExternalIPAddressResponse")),
        _ => false,
    };
    if found {
        Ok(())
    } else {
        Err(NatError("Incorrect response".into()))
    }
}

/// undici's defaults for the description request.
const CONNECT_TIMEOUT_MS: u64 = 10_000;
const HEADERS_AND_BODY_TIMEOUT_MS: u64 = 300_000;
const KEEP_ALIVE_DEFAULT_MS: u64 = 4_000;
const KEEP_ALIVE_MAX_MS: u64 = 600_000;
const KEEP_ALIVE_THRESHOLD_MS: u64 = 1_000;

/// How long undici keeps the description's connection open after the answer, or `None` to close it.
fn keep_alive_ms(response: &http1::Response) -> Option<u64> {
    if response.header("connection").is_some_and(|v| v.eq_ignore_ascii_case("close")) {
        return None;
    }
    // /timeout=(\d+)/
    let hint = response.header("keep-alive").and_then(|value| {
        let rest = &value[value.find("timeout=")? + "timeout=".len()..];
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        digits.parse::<u64>().ok()
    });
    match hint {
        Some(seconds) => {
            let timeout = (seconds * 1000).saturating_sub(KEEP_ALIVE_THRESHOLD_MS).min(KEEP_ALIVE_MAX_MS);
            (timeout > 0).then_some(timeout)
        }
        None => Some(KEEP_ALIVE_DEFAULT_MS),
    }
}

/// `Device.run("GetExternalIPAddress", {})` and `externalIp`'s reading of it, for the device at `location`.
async fn external_ip_of(location: &Url) -> Result<(), NatError> {
    if location.scheme() != "http" {
        // (https: undici would connect with TLS; Node's http then refuses the SOAP call's protocol.)
        return Err(NatError(format!("Protocol \"{}:\" not supported. Expected \"http:\"", location.scheme())));
    }
    let port = location.port_or_known_default().unwrap_or(80);
    let request = description_request(location);
    let host = connect_host(location);
    let fetch = async {
        let exchange = http1::exchange(&host, port, &request);
        // (The connection has 10 s to open; the answer's head and body 300 s.)
        tokio::time::timeout(Duration::from_millis(CONNECT_TIMEOUT_MS + HEADERS_AND_BODY_TIMEOUT_MS), exchange)
            .await
            .map_err(|_| NatError("Headers Timeout Error".into()))?
            .map_err(NatError::from)
    };
    let (response, stream) = fetch.await?;
    // undici keeps the connection for its next request (there is none) and closes it when idle.
    if let Some(hold) = keep_alive_ms(&response) {
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(hold)).await;
            drop(stream);
        });
    }
    if response.status != 200 {
        return Err(NatError(format!("Request failed: {}", response.status)));
    }
    let description = String::from_utf8_lossy(&response.body).into_owned();
    let info = get_service(&description, location.as_str())?;
    let control = Url::parse(&info.control_url).map_err(|err| NatError(err.to_string()))?;
    if control.scheme() != "http" {
        return Err(NatError(format!("Protocol \"{}:\" not supported. Expected \"http:\"", control.scheme())));
    }
    let action = "GetExternalIPAddress";
    let request = soap_request(&control, &info.service, action);
    let (response, _stream) = http1::exchange(&connect_host(&control), control.port_or_known_default().unwrap_or(80), &request).await?;
    if response.status != 200 {
        return Err(NatError(format!("Upnp action {}#{action} failed: {}", info.service, response.status)));
    }
    is_external_ip_response(&String::from_utf8_lossy(&response.body))
}

/// `createUpnpClient()`: one socket per address of this PC that is not internal, bound to it.
/// (The package also binds a socket to each IPv6 address; Node sends nothing from those, as the
/// search's address is an IPv4 one, so they are left out here.)
pub struct UpnpClient {
    sockets: Vec<std::net::UdpSocket>,
    targets: NatTargets,
}

impl UpnpClient {
    pub async fn create(addresses: &[Ipv4Addr], targets: NatTargets) -> Self {
        let mut sockets = Vec::new();
        for address in addresses {
            // A socket that cannot be bound is left out.
            if let Ok(socket) = std::net::UdpSocket::bind(SocketAddr::new(IpAddr::V4(*address), 0)) {
                if socket.set_nonblocking(true).is_ok() {
                    sockets.push(socket);
                }
            }
        }
        Self { sockets, targets }
    }

    /// `externalIp()`: `Ok` when the gateway answers GetExternalIPAddress. Sends the search at once;
    /// the future it returns waits for the answers.
    ///
    /// As in the package, an answer to the search whose `location` is not an http(s) address leaves
    /// the call unanswered for good (PORT_NOTES.md, "Looks wrong in the original").
    pub fn external_ip(self) -> impl std::future::Future<Output = Result<(), NatError>> + Send + 'static {
        let query = search_query(self.targets.ssdp, GATEWAY_DEVICE);
        for socket in &self.sockets {
            // (A failed send is not an error to Node's dgram without a callback.)
            let _ = socket.send_to(&query, self.targets.ssdp);
        }
        let sockets = self.sockets;
        async move {
            let (found, mut answers) = tokio::sync::mpsc::unbounded_channel::<Vec<(String, String)>>();
            let mut readers = Vec::new();
            for socket in sockets {
                let Ok(socket) = UdpSocket::from_std(socket) else { continue };
                let found = found.clone();
                readers.push(tokio::spawn(async move {
                    let mut buffer = vec![0u8; 65536];
                    loop {
                        match socket.recv_from(&mut buffer).await {
                            Ok((size, _from)) => {
                                if let Some(headers) = parse_response(&String::from_utf8_lossy(&buffer[..size])) {
                                    if found.send(headers).is_err() {
                                        return;
                                    }
                                }
                            }
                            Err(err) if err.kind() == std::io::ErrorKind::ConnectionReset => {}
                            Err(_) => return,
                        }
                    }
                }));
            }
            drop(found);
            let search = async {
                loop {
                    match answers.recv().await {
                        Some(headers) if header(&headers, "st") == Some(GATEWAY_DEVICE) => return headers,
                        Some(_) => {}
                        // No socket is left to answer: only the timeout ends the search.
                        None => std::future::pending::<()>().await,
                    }
                }
            };
            let result = match tokio::time::timeout(Duration::from_millis(UPNP_TIMEOUT_MS), search).await {
                Err(_) => Err(NatError("Fail to find gateway. Maybe your router does not support upnp!".into())),
                Ok(headers) => {
                    // `new Device(info.location)`: its failure is lost and the search never settles.
                    let location = header(&headers, "location")
                        .and_then(|location| Url::parse(location).ok())
                        .filter(|url| matches!(url.scheme(), "http" | "https") && url.host().is_some());
                    match location {
                        Some(location) => external_ip_of(&location).await,
                        None => std::future::pending().await,
                    }
                }
            };
            // `upnpClient.destroy()`: the sockets are closed.
            for reader in readers {
                reader.abort();
            }
            result
        }
    }
}

/// The NAT-PMP request for the external address: version 0, opcode 0.
pub const PMP_EXTERNAL_IP_REQUEST: [u8; 2] = [0, 0];

/// What `PmpClient._request(OP_EXTERNAL_IP)` makes of the first datagram that arrives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PmpAnswer {
    /// The gateway's external address.
    Resolved([u8; 4]),
    /// A version other than 0, or a result code other than 0.
    Rejected,
    /// Not an answer to this request, or too short to read: the package listens to one datagram
    /// only, so the request is then never answered (a datagram too short is an exception thrown in
    /// Node's event handler: PORT_NOTES.md).
    Unanswered,
}

pub fn pmp_answer(message: &[u8]) -> PmpAnswer {
    let (Some(&version), Some(&op)) = (message.first(), message.get(1)) else { return PmpAnswer::Unanswered };
    // parsedOp - SERVER_DELTA !== op
    if op != 128 {
        return PmpAnswer::Unanswered;
    }
    if version != 0 {
        return PmpAnswer::Rejected;
    }
    if message.len() < 8 {
        return PmpAnswer::Unanswered;
    }
    let result_code = u16::from_be_bytes([message[2], message[3]]);
    if result_code != 0 {
        return PmpAnswer::Rejected;
    }
    match message.get(8..12) {
        Some(ip) => PmpAnswer::Resolved([ip[0], ip[1], ip[2], ip[3]]),
        None => PmpAnswer::Unanswered,
    }
}

/// `createPmpClient(gateway)`: a UDP socket on port 5350 (shared, SO_REUSEADDR). The gateway is
/// given with the request, which is where the package first uses it.
pub struct PmpClient {
    socket: UdpSocket,
    server_port: u16,
}

impl PmpClient {
    pub async fn create(targets: &NatTargets) -> std::io::Result<Self> {
        let socket = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::DGRAM, Some(socket2::Protocol::UDP))?;
        socket.set_reuse_address(true)?;
        socket.set_nonblocking(true)?;
        socket.bind(&SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), targets.pmp_client_port).into())?;
        Ok(Self { socket: UdpSocket::from_std(socket.into())?, server_port: targets.pmp_server_port })
    }

    /// `externalIp()`: sends the request and reads the first datagram that arrives. Never settles
    /// when that one is not the answer (the caller has its own timeout).
    pub async fn external_ip(&self, gateway: Ipv4Addr) -> Result<[u8; 4], NatError> {
        self.socket.send_to(&PMP_EXTERNAL_IP_REQUEST, SocketAddr::new(IpAddr::V4(gateway), self.server_port)).await?;
        let mut buffer = vec![0u8; 65536];
        loop {
            match self.socket.recv_from(&mut buffer).await {
                Ok((size, _from)) => {
                    return match pmp_answer(&buffer[..size]) {
                        PmpAnswer::Resolved(ip) => Ok(ip),
                        PmpAnswer::Rejected => Err(NatError("NAT-PMP refused".into())),
                        PmpAnswer::Unanswered => std::future::pending().await,
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::ConnectionReset => {}
                Err(err) => return Err(err.into()),
            }
        }
    }
}
