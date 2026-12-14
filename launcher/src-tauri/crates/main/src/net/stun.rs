//! The `stun` package (2.1.0) as main/network_diagnostics.ts uses it: a binding request sent from
//! one UDP socket with the package's retries, and the answer's XOR-MAPPED-ADDRESS. The request's
//! bytes, the resend times and which answers are taken, refused or passed over are the package's.

use crate::node_net::{is_ip, is_ipv4, is_ipv6};
use std::net::SocketAddr;
use std::time::Duration;
use tokio::net::UdpSocket;

pub const K_STUN_MAGIC_COOKIE: u32 = 0x2112_a442;
pub const K_STUN_TYPE_MASK: u16 = 0x0110;
pub const BINDING_REQUEST: u16 = 0x0001;

pub const MAPPED_ADDRESS: u16 = 0x0001;
pub const ERROR_CODE: u16 = 0x0009;
pub const XOR_MAPPED_ADDRESS: u16 = 0x0020;

/// A new message of `type` with no attributes, as `createMessage(type, transaction).toBuffer()` writes it.
pub fn encode_request(message_type: u16, transaction: &[u8; 12]) -> Vec<u8> {
    let mut out = Vec::with_capacity(20);
    out.extend_from_slice(&message_type.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&K_STUN_MAGIC_COOKIE.to_be_bytes());
    out.extend_from_slice(transaction);
    out
}

/// An address attribute's value: `{ port, family, address }`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddressValue {
    pub port: u16,
    /// "IPv4" or "IPv6".
    pub family: &'static str,
    pub address: String,
}

/// What the package keeps of an attribute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttributeValue {
    Address(AddressValue),
    XorAddress(AddressValue),
    UInt32(u32),
    ByteString(Vec<u8>),
    ErrorCode { code: u32, reason: String },
    UInt16List(Vec<u16>),
    UInt16(u16),
    Unknown(Vec<u8>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attribute {
    pub attribute_type: u16,
    pub value: AttributeValue,
}

/// A decoded message (`StunResponse`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StunResponse {
    pub message_type: u16,
    pub cookie: u32,
    pub transaction_id: [u8; 12],
    pub attributes: Vec<Attribute>,
}

impl StunResponse {
    /// `getAttribute(type)`: the first of that type.
    pub fn get_attribute(&self, attribute_type: u16) -> Option<&Attribute> {
        self.attributes.iter().find(|a| a.attribute_type == attribute_type)
    }

    /// `getXorAddress()`: the XOR-MAPPED-ADDRESS attribute's value, or `None` (undefined).
    pub fn get_xor_address(&self) -> Option<&AddressValue> {
        match &self.get_attribute(XOR_MAPPED_ADDRESS)?.value {
            AttributeValue::XorAddress(value) | AttributeValue::Address(value) => Some(value),
            _ => None,
        }
    }
}

/// The message could not be decoded (the package's `StunMessageError`, "Invalid message").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidMessage;

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], InvalidMessage> {
        let end = self.at.checked_add(n).filter(|end| *end <= self.bytes.len()).ok_or(InvalidMessage)?;
        let out = &self.bytes[self.at..end];
        self.at = end;
        Ok(out)
    }

    fn u8(&mut self) -> Result<u8, InvalidMessage> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, InvalidMessage> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Result<u32, InvalidMessage> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
}

/// The `ip` package's `toString(buffer)` for 4 and 16 bytes.
pub fn ip_to_string(bytes: &[u8]) -> String {
    if bytes.len() == 4 {
        return bytes.iter().map(u8::to_string).collect::<Vec<_>>().join(".");
    }
    let groups: Vec<String> = bytes.chunks(2).map(|pair| format!("{:x}", u16::from_be_bytes([pair[0], pair[1]]))).collect();
    let text = groups.join(":");
    // result.replace(/(^|:)0(:0)*:0(:|$)/, '$1::$3'): the first run of two or more zero groups.
    let text = match first_zero_run(&text) {
        Some((start, end, before, after)) => format!("{}{before}::{after}{}", &text[..start], &text[end..]),
        None => text,
    };
    // result.replace(/:{3,4}/, '::')
    match text.find(":::") {
        Some(at) => {
            let colons = if text[at..].starts_with("::::") { 4 } else { 3 };
            format!("{}::{}", &text[..at], &text[at + colons..])
        }
        None => text,
    }
}

/// Where `/(^|:)0(:0)*:0(:|$)/` first matches: its start and end, and what `$1` and `$3` were.
fn first_zero_run(text: &str) -> Option<(usize, usize, &'static str, &'static str)> {
    let groups: Vec<&str> = text.split(':').collect();
    let mut offset = 0;
    for (i, group) in groups.iter().enumerate() {
        if *group == "0" && groups.get(i + 1) == Some(&"0") {
            let mut last = i + 1;
            while groups.get(last + 1) == Some(&"0") {
                last += 1;
            }
            let before = if i == 0 { "" } else { ":" };
            let after = if last + 1 == groups.len() { "" } else { ":" };
            let start = offset - before.len();
            let end = offset + (last - i + 1) * 2 - 1 + after.len();
            return Some((start, end, before, after));
        }
        offset += group.len() + 1;
    }
    None
}

fn decode_address(value: &[u8]) -> Result<(u16, &[u8]), InvalidMessage> {
    let mut reader = Reader { bytes: value, at: 0 };
    reader.u8()?;
    let family = reader.u8()?;
    let port = reader.u16()?;
    let address = reader.take(if family == 1 { 4 } else { 16 })?;
    Ok((port, address))
}

fn family_of(address: &str) -> &'static str {
    if is_ipv4(address) {
        "IPv4"
    } else {
        "IPv6"
    }
}

fn parse_attribute(attribute_type: u16, value: &[u8], transaction: &[u8; 12]) -> Result<AttributeValue, InvalidMessage> {
    match attribute_type {
        // MAPPED_ADDRESS, ALTERNATE_SERVER, RESPONSE_ORIGIN, OTHER_ADDRESS
        0x0001 | 0x8023 | 0x802b | 0x802c => {
            let (port, address) = decode_address(value)?;
            let ipaddr = ip_to_string(address);
            // assert(isPort(port)); assert(net.isIP(ipaddr));
            if port == 0 || is_ip(&ipaddr) == 0 {
                return Err(InvalidMessage);
            }
            Ok(AttributeValue::Address(AddressValue { port, family: family_of(&ipaddr), address: ipaddr }))
        }
        // XOR_MAPPED_ADDRESS, XOR_PEER_ADDRESS, XOR_RELAYED_ADDRESS
        0x0020 | 0x0012 | 0x0016 => {
            let (port, address) = decode_address(value)?;
            let port = port ^ (K_STUN_MAGIC_COOKIE >> 16) as u16;
            let text = ip_to_string(address);
            let cookie = K_STUN_MAGIC_COOKIE.to_be_bytes();
            let xored: Vec<u8> = if is_ipv4(&text) {
                address.iter().zip(cookie).map(|(a, b)| a ^ b).collect()
            } else if is_ipv6(&text) {
                address.iter().zip(cookie.iter().chain(transaction)).map(|(a, b)| a ^ b).collect()
            } else {
                return Err(InvalidMessage);
            };
            let address = ip_to_string(&xored);
            // (setPort keeps 0 for a port that is none; setAddress takes any IP address.)
            if is_ip(&address) == 0 {
                return Err(InvalidMessage);
            }
            Ok(AttributeValue::XorAddress(AddressValue { port, family: family_of(&address), address }))
        }
        // FINGERPRINT, RETRANSMIT_COUNT, PRIORITY, NETWORK_INFO, NOMINATION, CHANNEL_NUMBER, LIFETIME,
        // REQUESTED_TRANSPORT, CHANGE_REQUEST
        0x8028 | 0xff00 | 0x0024 | 0xc057 | 0xc001 | 0x000c | 0x000d | 0x0019 | 0x0003 => {
            Ok(AttributeValue::UInt32(Reader { bytes: value, at: 0 }.u32()?))
        }
        // USERNAME, MESSAGE_INTEGRITY, REALM, NONCE, SOFTWARE, ORIGIN, DATA, EVEN_PORT, RESERVATION_TOKEN,
        // DONT_FRAGMENT, PADDING, USE_CANDIDATE, ICE_CONTROLLED, ICE_CONTROLLING
        0x0006 | 0x0008 | 0x0014 | 0x0015 | 0x8022 | 0x802f | 0x0013 | 0x0018 | 0x0022 | 0x001a | 0x0026 | 0x0025
        | 0x8029 | 0x802a => Ok(AttributeValue::ByteString(value.to_vec())),
        ERROR_CODE => {
            let mut reader = Reader { bytes: value, at: 0 };
            reader.take(2)?;
            let class = reader.u8()? as u32;
            let code = reader.u8()? as u32;
            // string(length - 4), "ascii": each byte's low 7 bits.
            let reason: String = value[4..].iter().map(|b| (b & 0x7f) as char).collect();
            Ok(AttributeValue::ErrorCode {
                code: class * (code + 100),
                reason: if reason.len() < 128 { reason } else { String::new() },
            })
        }
        // UNKNOWN_ATTRIBUTES
        0x000a => {
            if value.len() % 2 != 0 {
                return Err(InvalidMessage);
            }
            let mut list: Vec<u16> = Vec::new();
            for pair in value.chunks(2) {
                let item = u16::from_be_bytes([pair[0], pair[1]]);
                if !list.contains(&item) {
                    list.push(item);
                }
            }
            Ok(AttributeValue::UInt16List(list))
        }
        // RESPONSE_PORT
        0x0027 => Ok(AttributeValue::UInt16(Reader { bytes: value, at: 0 }.u16()?)),
        _ => Ok(AttributeValue::Unknown(value.to_vec())),
    }
}

/// `decode(message)`: the header and every attribute the header's length covers.
pub fn decode(message: &[u8]) -> Result<StunResponse, InvalidMessage> {
    let mut reader = Reader { bytes: message, at: 0 };
    let message_type = reader.u16()?;
    let length = reader.u16()? as usize;
    let cookie = reader.u32()?;
    let transaction_id: [u8; 12] = reader.take(12)?.try_into().expect("12 bytes");
    let start = reader.at;
    let mut packets: Vec<(u16, &[u8])> = Vec::new();
    while reader.at - start < length {
        let attribute_type = reader.u16()?;
        let size = reader.u16()? as usize;
        let value = reader.take(size)?;
        reader.take((4 - size % 4) % 4)?;
        packets.push((attribute_type, value));
    }
    if reader.at - start > length {
        return Err(InvalidMessage);
    }
    let mut attributes = Vec::with_capacity(packets.len());
    for (attribute_type, value) in packets {
        attributes.push(Attribute { attribute_type, value: parse_attribute(attribute_type, value, &transaction_id)? });
    }
    Ok(StunResponse { message_type, cookie, transaction_id, attributes })
}

/// `is-stun`: the first byte of a STUN message is 0 to 3.
pub fn is_stun(packet: &[u8]) -> bool {
    packet.first().is_some_and(|b| *b <= 3)
}

/// What the package does with a datagram that arrives while a request waits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Arrival {
    /// The answer to the request.
    Response(StunResponse),
    /// The request fails: a message that cannot be decoded, or an error response (to any request).
    Failure,
    /// Not STUN, a request or an indication, or the answer to another request: passed over.
    Skipped,
}

/// The package's `StunServer.process` and the request's `onResponse` for one datagram.
pub fn arrival(datagram: &[u8], transaction: &[u8; 12]) -> Arrival {
    if !is_stun(datagram) {
        return Arrival::Skipped;
    }
    let Ok(message) = decode(datagram) else { return Arrival::Failure };
    match message.message_type & K_STUN_TYPE_MASK {
        0x100 if message.transaction_id == *transaction => Arrival::Response(message),
        0x110 => Arrival::Failure,
        _ => Arrival::Skipped,
    }
}

/// `defaultRetryOptions`.
pub const RETRIES: u32 = 6;
pub const TIMEOUT_MS: u64 = 500;

/// The waits between the sends of one request and the last wait before it gives up:
/// 500, 1000, 2000, 4000, 8000, 16000 and 32000 ms.
pub fn retry_delays_ms() -> Vec<u64> {
    (0..=RETRIES).map(|retries| TIMEOUT_MS << retries).collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StunError {
    /// No answer after every resend ("timeout").
    Timeout,
    /// An answer that cannot be read, or an error response.
    Message,
    /// The socket failed.
    Socket(String),
}

/// `crypto.randomBytes(12)`.
pub fn create_transaction() -> [u8; 12] {
    let mut id = [0u8; 12];
    getrandom::fill(&mut id).expect("the system's random numbers");
    id
}

/// `request("<ip>:<port>", { server })`: sends a binding request from `socket`, again after each of
/// [`retry_delays_ms`] but the last, and takes the first answer to it.
pub async fn request(socket: &UdpSocket, target: SocketAddr) -> Result<StunResponse, StunError> {
    request_with(socket, target, create_transaction()).await
}

pub async fn request_with(socket: &UdpSocket, target: SocketAddr, transaction: [u8; 12]) -> Result<StunResponse, StunError> {
    let message = encode_request(BINDING_REQUEST, &transaction);
    let delays = retry_delays_ms();
    let mut buffer = vec![0u8; 65536];
    for (count, delay) in delays.iter().enumerate() {
        socket.send_to(&message, target).await.map_err(|err| StunError::Socket(err.to_string()))?;
        let wait = tokio::time::sleep(Duration::from_millis(*delay));
        tokio::pin!(wait);
        loop {
            tokio::select! {
                _ = &mut wait => break,
                received = socket.recv_from(&mut buffer) => {
                    match received {
                        Ok((size, _from)) => match arrival(&buffer[..size], &transaction) {
                            Arrival::Response(response) => return Ok(response),
                            Arrival::Failure => return Err(StunError::Message),
                            Arrival::Skipped => {}
                        },
                        // (Windows reports an ICMP "port unreachable" for an earlier send as a failed
                        // read; Node's dgram passes over it.)
                        Err(err) if err.kind() == std::io::ErrorKind::ConnectionReset => {}
                        Err(err) => return Err(StunError::Socket(err.to_string())),
                    }
                }
            }
        }
        let _ = count;
    }
    Err(StunError::Timeout)
}
