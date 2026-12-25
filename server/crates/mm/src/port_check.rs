//! mm's side of the port check (`common::port_check`): the ENet socket with the check's requests
//! taken out before ENet reads them.

use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use common::net::{ip_key, EnetSocket};
use common::port_check;
use rusty_enet::{PacketReceived, Socket, SocketOptions, MTU_MAX};

/// Requests taken per address in a [`WINDOW`]: a check sends up to 3.
const PER_WINDOW: u32 = 30;
const WINDOW: Duration = Duration::from_secs(10);
/// Requests handled per read, so a flood of them cannot starve ENet.
const READS: usize = 64;

pub struct MmSocket {
    enet: EnetSocket,
    /// Sends the probes: a port the player's router has never seen (`common::port_check`).
    prober: UdpSocket,
    counts: HashMap<IpAddr, (u32, Instant)>,
}

impl MmSocket {
    pub fn bind(addr: SocketAddr) -> io::Result<Self> {
        let prober = UdpSocket::bind(SocketAddr::new(addr.ip(), 0))?;
        prober.set_nonblocking(true)?;
        Ok(MmSocket { enet: EnetSocket::bind(addr)?, prober, counts: HashMap::new() })
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.enet.local_addr()
    }

    fn allow(&mut self, ip: IpAddr, now: Instant) -> bool {
        if self.counts.len() > 10_000 {
            self.counts.retain(|_, (_, since)| now.duration_since(*since) < WINDOW);
        }
        let e = self.counts.entry(ip_key(ip)).or_insert((0, now));
        if now.duration_since(e.1) >= WINDOW {
            *e = (0, now);
        }
        e.0 += 1;
        e.0 <= PER_WINDOW
    }

    fn check(&mut self, from: SocketAddr, data: &[u8]) {
        let Some((port, token)) = port_check::parse_request(data) else { return };
        if !self.allow(from.ip(), Instant::now()) {
            return;
        }
        // Only ever to the address that asked. A lost datagram is asked for again.
        let _ = self.prober.send_to(&port_check::probe(token), SocketAddr::new(from.ip(), port));
        let _ = self.enet.0.send_to(&port_check::answer(token), from);
    }
}

impl Socket for MmSocket {
    type Address = SocketAddr;
    type Error = io::Error;

    fn init(&mut self, opts: SocketOptions) -> Result<(), io::Error> {
        self.enet.init(opts)
    }

    fn send(&mut self, address: SocketAddr, buffer: &[u8]) -> Result<usize, io::Error> {
        self.enet.send(address, buffer)
    }

    fn receive(&mut self, buffer: &mut [u8; MTU_MAX]) -> Result<Option<(SocketAddr, PacketReceived)>, io::Error> {
        for _ in 0..READS {
            match self.enet.receive(buffer)? {
                Some((from, PacketReceived::Complete(n))) if port_check::is_ours(&buffer[..n]) => {
                    self.check(from, &buffer[..n]);
                }
                other => return Ok(other),
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "0123456789abcdef0123456789abcdef";

    fn socket() -> UdpSocket {
        let s = UdpSocket::bind("127.0.0.1:0").unwrap();
        s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        s
    }

    /// Reads as ENet does until `n` datagrams that are ENet's came, or a second passed.
    fn pump(mm: &mut MmSocket, n: usize) -> Vec<Vec<u8>> {
        let (mut got, mut buf) = (Vec::new(), [0u8; MTU_MAX]);
        let until = Instant::now() + Duration::from_secs(1);
        while got.len() < n && Instant::now() < until {
            if let Some((_, PacketReceived::Complete(n))) = mm.receive(&mut buf).unwrap() {
                got.push(buf[..n].to_vec());
            }
        }
        got
    }

    #[test]
    fn a_request_is_answered_and_the_port_probed_from_another_port() {
        let mut mm = MmSocket::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        mm.enet.0.set_nonblocking(true).unwrap();
        let to = mm.local_addr().unwrap();
        let (asks, forwarded) = (socket(), socket());
        let port = forwarded.local_addr().unwrap().port();
        asks.send_to(&port_check::request(port, TOKEN), to).unwrap();
        asks.send_to(b"BOPCjunk", to).unwrap();
        asks.send_to(b"enet's own", to).unwrap();
        assert_eq!(pump(&mut mm, 1), vec![b"enet's own".to_vec()], "ENet sees only its own");
        let mut buf = [0u8; 256];
        let (n, from) = forwarded.recv_from(&mut buf).unwrap();
        assert_eq!(&buf[..n], port_check::probe(TOKEN));
        assert_ne!(from.port(), to.port(), "a router lets mm's own port in after a search");
        let (n, from) = asks.recv_from(&mut buf).unwrap();
        assert_eq!((&buf[..n], from), (&port_check::answer(TOKEN)[..], to));
    }

    #[test]
    fn a_flood_is_cut_off() {
        let mut mm = MmSocket::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let (a, b): (IpAddr, IpAddr) = ("203.0.113.1".parse().unwrap(), "203.0.113.2".parse().unwrap());
        let now = Instant::now();
        assert_eq!((0..100).filter(|_| mm.allow(a, now)).count(), PER_WINDOW as usize);
        assert!(mm.allow(b, now), "another address has its own count");
        assert!(mm.allow(a, now + WINDOW), "again in the next window");
    }
}
