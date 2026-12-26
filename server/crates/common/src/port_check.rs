//! The port check: whether a player's manually forwarded UDP port (the launcher's "Manual Port
//! Forward") can be reached from the internet.
//!
//! The game (or the launcher's setting) listens on the forwarded port, sends nothing from it, and
//! asks from another socket: [`request`], to mm's ENet address. mm answers the asking socket
//! ([`answer`]: it knows the check, so no probe means a closed port) and sends [`probe`], with the
//! request's token, to the forwarded port of the address that asked, from a socket of its own. A
//! router that remembers an earlier search from the forwarded port toward mm's ENet port must not
//! let the probe in because of it, so that port never sends one. The token arriving is the proof.
//!
//! Only the address that asked is ever sent to, and an answer and a probe together are smaller
//! than a request: nothing is amplified.
//!
//! Also written in the core (`Online/PortCheck.cpp`) and the launcher (`port_check.rs`).

use crate::probe6::valid_token;

pub const MAGIC: &[u8; 4] = b"BOPC";
pub const VERSION: u8 = 1;
const ANSWER_KIND: u8 = 0x81;
const PROBE_KIND: u8 = 0x82;
pub const REQUEST_LEN: usize = 128;
/// Lower ports are the system's: a player's game never uses one.
pub const PORT_MIN: u16 = 1024;

/// Whether a datagram is one of the check's at all: ENet never sees it.
pub fn is_ours(data: &[u8]) -> bool {
    data.starts_with(MAGIC)
}

/// `BOPC`, version 1, the port (big endian), the token's length, the token, zeros to [`REQUEST_LEN`].
pub fn request(port: u16, token: &str) -> Vec<u8> {
    let mut v = Vec::with_capacity(REQUEST_LEN);
    v.extend_from_slice(MAGIC);
    v.push(VERSION);
    v.extend_from_slice(&port.to_be_bytes());
    v.push(token.len().min(255) as u8);
    v.extend_from_slice(token.as_bytes());
    v.resize(v.len().max(REQUEST_LEN), 0);
    v
}

/// The port to check and the token, if `data` is a request.
pub fn parse_request(data: &[u8]) -> Option<(u16, &str)> {
    if data.len() < REQUEST_LEN || !is_ours(data) || data[4] != VERSION {
        return None;
    }
    let port = u16::from_be_bytes([data[5], data[6]]);
    let token = std::str::from_utf8(data.get(8..8 + data[7] as usize)?).ok()?;
    (port >= PORT_MIN && valid_token(token)).then_some((port, token))
}

fn tagged(kind: u8, token: &str) -> Vec<u8> {
    [MAGIC.as_slice(), &[kind], token.as_bytes()].concat()
}

/// To the socket that asked: the check is on its way.
pub fn answer(token: &str) -> Vec<u8> {
    let short = &token[..token.len().min(16)];
    tagged(ANSWER_KIND, short)
}

/// To the forwarded port.
pub fn probe(token: &str) -> Vec<u8> {
    tagged(PROBE_KIND, token)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn requests_round_trip() {
        assert_eq!(parse_request(&request(41000, TOKEN)), Some((41000, TOKEN)));
        assert_eq!(probe("tokenAAAA0001"), b"BOPC\x82tokenAAAA0001");
        assert_eq!(answer(TOKEN), b"BOPC\x810123456789abcdef");
    }

    #[test]
    fn bad_requests_are_refused() {
        let good = request(41000, TOKEN);
        assert_eq!(parse_request(&good[..REQUEST_LEN - 1]), None, "too short");
        for (i, b) in [(0, b'X'), (4, 2), (7, 255)] {
            let mut v = good.clone();
            v[i] = b;
            assert_eq!(parse_request(&v), None, "byte {i}");
        }
        assert_eq!(parse_request(&request(1023, TOKEN)), None, "a system port");
        assert_eq!(parse_request(&request(0, TOKEN)), None);
        assert_eq!(parse_request(&request(41000, "short")), None);
        assert_eq!(parse_request(&request(41000, "has space in it")), None);
    }

    #[test]
    fn nothing_is_amplified() {
        let longest = "x".repeat(crate::probe6::TOKEN_MAX);
        assert!(parse_request(&request(41000, &longest)).is_some());
        assert!(answer(&longest).len() + probe(&longest).len() < REQUEST_LEN);
    }
}
