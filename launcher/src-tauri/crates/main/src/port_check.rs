//! Settings' check of the "Manual Port Forward" port: whether a packet of the matchmaking server gets through to it
//! (server/crates/common/src/port_check.rs). The game does the same before each search
//! (core/src/Online/PortCheck.cpp), and its own answer is the one it plays by.

use crate::network_diagnostics::NetworkEnv;
use serde::Serialize;
use std::io::ErrorKind;
use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;
use tokio::net::UdpSocket;
use tokio::time::{sleep_until, Instant};

/// mm's UDP port (Dolphin.ini `[Online] MatchmakingPort`'s default).
pub const MATCHMAKING_PORT: u16 = 43113;

const REQUEST_LEN: usize = 128;
/// When the server is asked, after the start: again in case a datagram is lost.
const ASK_AT_MS: [u64; 4] = [0, 250, 500, 1000];
/// No answer from the server by then: unknown.
const ANSWER_WAIT: Duration = Duration::from_millis(2000);
/// The probe leaves with the answer: not here this long after the first one, it is not coming.
const PROBE_WAIT: Duration = Duration::from_millis(900);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ManualPortStatus {
    Open,
    Closed,
    /// Another program has the port.
    InUse,
    /// The server did not answer (or is from before the check): nothing is known.
    Unknown,
}

fn request(port: u16, token: &str) -> Vec<u8> {
    let mut v = b"BOPC\x01".to_vec();
    v.extend_from_slice(&port.to_be_bytes());
    v.push(token.len() as u8);
    v.extend_from_slice(token.as_bytes());
    v.resize(REQUEST_LEN, 0);
    v
}

/// Returns once `want` came to the socket.
async fn came(socket: &UdpSocket, want: &[u8]) {
    let mut buf = [0u8; 256];
    loop {
        match socket.recv_from(&mut buf).await {
            Ok((n, _)) if &buf[..n] == want => return,
            Ok(_) => {}
            // Windows: an ICMP answer to an earlier datagram.
            Err(_) => tokio::time::sleep(Duration::from_millis(5)).await,
        }
    }
}

/// `check_manual_port_from` the address of "Network for online games" (`a.b.c.d/prefix`, "" for Automatic), as the game
/// sends from that adapter if it leads to the server; else (a friends' network such as ZeroTier's, or an adapter that
/// is not connected) as the system routes it.
pub async fn check_manual_port(env: &NetworkEnv, port: u16, chosen_network: &str) -> ManualPortStatus {
    if let Some(address) = chosen_network.split_once('/').and_then(|(address, _)| address.parse().ok()) {
        let status = check_manual_port_from(env, port, address).await;
        if status != ManualPortStatus::Unknown {
            return status;
        }
    }
    check_manual_port_from(env, port, Ipv4Addr::UNSPECIFIED).await
}

/// Listens on `port`, sending nothing from it, while the server is asked from another one, bound to `from`.
async fn check_manual_port_from(env: &NetworkEnv, port: u16, from: Ipv4Addr) -> ManualPortStatus {
    use ManualPortStatus::*;
    let forwarded = match UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port)).await {
        Ok(socket) => socket,
        // PermissionDenied: Windows keeps the port for itself (Hyper-V's reserved ranges).
        Err(err) if matches!(err.kind(), ErrorKind::AddrInUse | ErrorKind::PermissionDenied) => return InUse,
        Err(_) => return Unknown,
    };
    let (host, server_port) = env.matchmaking.clone();
    let Ok(address) = (env.lookup)(host).await else { return Unknown };
    let Ok(asks) = UdpSocket::bind((from, 0)).await else { return Unknown };

    let mut random = [0u8; 16];
    getrandom::fill(&mut random).expect("the system's random numbers");
    let token: String = random.iter().map(|b| format!("{b:02x}")).collect();
    let probe = [b"BOPC\x82", token.as_bytes()].concat();
    let answer = [b"BOPC\x81", &token.as_bytes()[..16]].concat();

    let start = Instant::now();
    let ask = async {
        for at in ASK_AT_MS {
            sleep_until(start + Duration::from_millis(at)).await;
            let _ = asks.send_to(&request(port, &token), SocketAddr::from((address, server_port))).await;
        }
        std::future::pending::<()>().await
    };
    let gave_up = async {
        match tokio::time::timeout_at(start + ANSWER_WAIT, came(&asks, &answer)).await {
            Ok(()) => {
                tokio::time::sleep(PROBE_WAIT).await;
                Closed
            }
            Err(_) => Unknown,
        }
    };
    tokio::select! {
        () = came(&forwarded, &probe) => Open,
        status = gave_up => status,
        () = ask => unreachable!("asking never ends by itself"),
    }
}
