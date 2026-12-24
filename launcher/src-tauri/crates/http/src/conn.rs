//! Connections: TCP, or TLS over it with the ALPN list each stack offers, and a pool of idle connections
//! kept for as long as that stack keeps them.

use crate::parse::Reader;
use futures::stream::{FuturesUnordered, StreamExt};
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::ClientConfig;
use std::collections::HashMap;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;

/// Which certificates a stack trusts.
#[derive(Clone, Debug)]
pub enum Trust {
    /// Node's: its bundled copy of Mozilla's root list (`tls.rootCertificates`), here webpki-roots, plus
    /// `extra` (what `NODE_EXTRA_CA_CERTS` adds; the tests' own certificate).
    Mozilla { extra: Vec<CertificateDer<'static>> },
    /// Chromium's: the system's store and its rules.
    System { extra: Vec<CertificateDer<'static>> },
}

impl Default for Trust {
    fn default() -> Self {
        Trust::Mozilla { extra: Vec::new() }
    }
}

/// The key exchanges each stack offers come closest with: Node 20's OpenSSL 3.0 offers no post-quantum group
/// (ring's provider has none), Chromium 132 offers X25519MLKEM768 first (aws-lc-rs' provider does).
fn provider_for(trust: &Trust) -> Arc<rustls::crypto::CryptoProvider> {
    match trust {
        #[allow(deprecated)]
        Trust::Mozilla { .. } => Arc::new(rustls::crypto::ring::default_provider()),
        Trust::System { .. } => Arc::new(rustls::crypto::aws_lc_rs::default_provider()),
    }
}

/// A TLS client configuration offering `alpn` (none when empty).
pub fn tls_config(trust: &Trust, alpn: &[&[u8]]) -> Arc<ClientConfig> {
    let provider = || provider_for(trust);
    let builder = ClientConfig::builder_with_provider(provider()).with_safe_default_protocol_versions().expect("TLS versions");
    let mozilla = |extra: &[CertificateDer<'static>]| {
        let mut roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
        for cert in extra {
            let _ = roots.add(cert.clone());
        }
        roots
    };
    let mut config = match trust {
        Trust::Mozilla { extra } => builder.with_root_certificates(mozilla(extra)).with_no_client_auth(),
        Trust::System { extra } => {
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            let verifier = if extra.is_empty() {
                rustls_platform_verifier::Verifier::new(provider())
            } else {
                rustls_platform_verifier::Verifier::new_with_extra_roots(extra.iter().cloned(), provider())
            };
            #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
            let verifier = rustls_platform_verifier::Verifier::new(provider());
            match verifier {
                Ok(verifier) => builder.dangerous().with_custom_certificate_verifier(Arc::new(verifier)).with_no_client_auth(),
                // A system without a certificate store (a Linux with no CA certificates installed): the
                // Mozilla roots, as Chromium's own root store keeps its requests working there,
                // rather than failing every request (or, as before, panicking at the first).
                Err(_) => builder.with_root_certificates(mozilla(extra)).with_no_client_auth(),
            }
        }
    };
    config.alpn_protocols = alpn.iter().map(|p| p.to_vec()).collect();
    Arc::new(config)
}

/// A connection's byte stream.
pub enum Stream {
    Tcp(TcpStream),
    Tls(Box<tokio_rustls::client::TlsStream<TcpStream>>),
    /// A named pipe (undici's `connect: { socketPath }`): what the other crates' tests reach their stand-in
    /// servers through, as connections to 127.0.0.1 are held up at times on this PC.
    #[cfg(windows)]
    Pipe(tokio::net::windows::named_pipe::NamedPipeClient),
    #[cfg(unix)]
    Unix(tokio::net::UnixStream),
}

impl AsyncRead for Stream {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Stream::Tcp(s) => Pin::new(s).poll_read(cx, buf),
            Stream::Tls(s) => Pin::new(s.as_mut()).poll_read(cx, buf),
            #[cfg(windows)]
            Stream::Pipe(s) => Pin::new(s).poll_read(cx, buf),
            #[cfg(unix)]
            Stream::Unix(s) => Pin::new(s).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for Stream {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        match self.get_mut() {
            Stream::Tcp(s) => Pin::new(s).poll_write(cx, buf),
            Stream::Tls(s) => Pin::new(s.as_mut()).poll_write(cx, buf),
            #[cfg(windows)]
            Stream::Pipe(s) => Pin::new(s).poll_write(cx, buf),
            #[cfg(unix)]
            Stream::Unix(s) => Pin::new(s).poll_write(cx, buf),
        }
    }
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Stream::Tcp(s) => Pin::new(s).poll_flush(cx),
            Stream::Tls(s) => Pin::new(s.as_mut()).poll_flush(cx),
            #[cfg(windows)]
            Stream::Pipe(s) => Pin::new(s).poll_flush(cx),
            #[cfg(unix)]
            Stream::Unix(s) => Pin::new(s).poll_flush(cx),
        }
    }
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Stream::Tcp(s) => Pin::new(s).poll_shutdown(cx),
            Stream::Tls(s) => Pin::new(s.as_mut()).poll_shutdown(cx),
            #[cfg(windows)]
            Stream::Pipe(s) => Pin::new(s).poll_shutdown(cx),
            #[cfg(unix)]
            Stream::Unix(s) => Pin::new(s).poll_shutdown(cx),
        }
    }
}

/// A connection to the local socket `path` (a named pipe on Windows, a Unix socket elsewhere), as Node's
/// `socketPath` makes one: a busy pipe is waited for (libuv waits up to 30 s), and a failure is
/// `ConnectError::Path`.
pub async fn connect_path(path: &str, timeout: Duration) -> Result<Stream, ConnectError> {
    let failed = |err: io::Error| ConnectError::Path(path.to_owned(), err);
    #[cfg(windows)]
    {
        use tokio::net::windows::named_pipe::ClientOptions;
        const ERROR_PIPE_BUSY: i32 = 231;
        let deadline = tokio::time::Instant::now() + timeout.min(Duration::from_secs(30));
        loop {
            match ClientOptions::new().open(path) {
                Ok(pipe) => {
                    // libuv reports a pipe it opened at once (CreateFile) through its loop, as a pending
                    // request, and the request is written in that callback: the connection is taken up in
                    // the order of what the loop has to report, after a connection reported before it. Here
                    // the wait is for mio's first event of the pipe (writable), which the driver hands on in
                    // the order the pipes were opened.
                    pipe.writable().await.map_err(failed)?;
                    return Ok(Stream::Pipe(pipe));
                }
                Err(err) if err.raw_os_error() == Some(ERROR_PIPE_BUSY) && tokio::time::Instant::now() < deadline => {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                Err(err) => return Err(failed(err)),
            }
        }
    }
    #[cfg(unix)]
    {
        let _ = timeout;
        tokio::net::UnixStream::connect(path).await.map(Stream::Unix).map_err(failed)
    }
}

/// Ports of 127.0.0.1 that are a test's own (the `testing` feature; no launcher build has it): a plain connection to
/// one goes to the test's local socket, or is refused, without TCP. For code under test that makes its requests with
/// the process's shared fetch, which takes no `socketPath`, or that talks to more than one stand-in server.
#[cfg(feature = "testing")]
pub mod test_ports {
    use super::{connect_path, ConnectError, Stream};
    use std::collections::HashMap;
    use std::io;
    use std::sync::Mutex;
    use std::time::Duration;

    static PORTS: Mutex<Option<HashMap<u16, Option<String>>>> = Mutex::new(None);

    /// From now on `http://127.0.0.1:<port>` is the local socket `path`; with None nothing listens there.
    pub fn set(port: u16, path: Option<String>) {
        PORTS.lock().unwrap().get_or_insert_default().insert(port, path);
    }

    /// The connection when `origin` is one of the test's ports.
    pub(crate) async fn connect(origin: &crate::exchange::Origin, timeout: Duration) -> Option<Result<Stream, ConnectError>> {
        if origin.secure || origin.host != "127.0.0.1" {
            return None;
        }
        let path = PORTS.lock().unwrap().as_ref()?.get(&origin.port)?.clone();
        Some(match path {
            Some(path) => connect_path(&path, timeout).await,
            None => Err(ConnectError::Connect(([127, 0, 0, 1], origin.port).into(), io::ErrorKind::ConnectionRefused.into())),
        })
    }
}

/// Why a connection was not made.
#[derive(Debug)]
pub enum ConnectError {
    /// The name has no address (`getaddrinfo ENOTFOUND`).
    NotFound,
    /// The TCP connection failed: the address tried and the error.
    Connect(std::net::SocketAddr, io::Error),
    /// The time was up. `attempted` names what was tried as undici's ConnectTimeoutError does: "attempted address:
    /// <host>:<port>" for an address or a name with one address (the name as written), "attempted addresses:
    /// <ip>:<port>, <ip>:<port>" for a name with more, each that was tried.
    Timeout { attempted: String },
    Tls(io::Error),
    /// The local socket (`socketPath`) could not be opened: its path and the error.
    Path(String, io::Error),
}

/// The address Node names in a connection's error: an IP literal as the caller wrote it (net.connect skips
/// the lookup; a URL's host is already normalized, `[::ffff:127.0.0.1]` to `::ffff:7f00:1`), else the address
/// the lookup gave.
pub fn connected_host(host: &str, address: &std::net::SocketAddr) -> String {
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    if bare.parse::<std::net::IpAddr>().is_ok() {
        bare.to_owned()
    } else {
        address.ip().to_string()
    }
}

/// Whose TCP connect a connection is: it decides how fast a refused connection to this computer fails on
/// Windows (tests/golden/refused_connect.json).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Connector {
    /// libuv's (Node's `net`, undici, `http`): see [`libuv_tcp_connect`].
    Libuv,
    /// Chromium's: a plain connect, so Windows sends the SYN again after a refusal, also to
    /// this computer (about 2 s; Chromium 132 sets nothing: its first refused request to 127.0.0.1 took 2.1 s).
    Chromium,
}

/// A TCP connection to `address` as `connector` makes it.
pub async fn tcp_connect(address: std::net::SocketAddr, connector: Connector) -> io::Result<TcpStream> {
    match connector {
        Connector::Libuv => libuv_tcp_connect(address).await,
        Connector::Chromium => TcpStream::connect(address).await,
    }
}

/// libuv 1.46's TCP connect (Node 20.19.1). On Windows (`src/win/tcp.c`, `uv__tcp_try_connect`) it first
/// makes an unspecified address this computer's (`uv__convert_to_localhost_if_unspecified`: 0.0.0.0 is
/// 127.0.0.1, :: is ::1), and to a loopback address (`uv__is_loopback`: 127.0.0.0/8, or ::1 exactly, not an
/// IPv4-mapped 127.x) on Windows 10.0.16299 and later (`uv__is_fast_loopback_fail_supported`) it tells the
/// socket, before the connect, to send no SYN again (`SIO_TCP_INITIAL_RTO` with `Rtt` and
/// `MaxSynRetransmissions` set to `TCP_INITIAL_RTO_NO_SYN_RETRANSMISSIONS`, its failure ignored): a refused
/// connection to this computer fails at once (Node: 0.1-17 ms) instead of after Windows' retries (2 s).
/// Elsewhere libuv's connect is the system's.
pub async fn libuv_tcp_connect(address: std::net::SocketAddr) -> io::Result<TcpStream> {
    #[cfg(windows)]
    {
        let address = libuv::convert_to_localhost_if_unspecified(address);
        let socket = if address.is_ipv4() { tokio::net::TcpSocket::new_v4()? } else { tokio::net::TcpSocket::new_v6()? };
        if address.is_ipv6() {
            libuv::dual_stack(&socket);
        }
        if libuv::is_fast_loopback_fail_supported() && libuv::is_loopback(&address) {
            libuv::no_syn_retransmissions(&socket);
        }
        socket.connect(address).await
    }
    #[cfg(not(windows))]
    {
        TcpStream::connect(address).await
    }
}

/// libuv's rules of `uv__tcp_try_connect` on Windows, by their names there.
pub mod libuv {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

    /// `uv__convert_to_localhost_if_unspecified`.
    pub fn convert_to_localhost_if_unspecified(address: SocketAddr) -> SocketAddr {
        match address.ip() {
            IpAddr::V4(ip) if ip == Ipv4Addr::UNSPECIFIED => SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), address.port()),
            IpAddr::V6(ip) if ip == Ipv6Addr::UNSPECIFIED => {
                let mut converted = address;
                converted.set_ip(IpAddr::V6(Ipv6Addr::LOCALHOST));
                converted
            }
            _ => address,
        }
    }

    /// `uv__is_loopback`: an IPv4 address whose first byte is 127, or the IPv6 address ::1 (its first seven
    /// 16-bit words 0, the last 1).
    pub fn is_loopback(address: &SocketAddr) -> bool {
        match address.ip() {
            IpAddr::V4(ip) => ip.octets()[0] == 127,
            IpAddr::V6(ip) => ip.segments() == [0, 0, 0, 0, 0, 0, 0, 1],
        }
    }

    /// `uv__is_fast_loopback_fail_supported`: Windows 10.0.16299 or later, by `RtlGetVersion`.
    #[cfg(windows)]
    pub fn is_fast_loopback_fail_supported() -> bool {
        use std::sync::OnceLock;
        static SUPPORTED: OnceLock<bool> = OnceLock::new();
        *SUPPORTED.get_or_init(|| {
            use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;
            let mut info: OSVERSIONINFOW = unsafe { std::mem::zeroed() };
            info.dwOSVersionInfoSize = std::mem::size_of::<OSVERSIONINFOW>() as u32;
            // SAFETY: `info` is a valid, sized OSVERSIONINFOW for the call to fill.
            unsafe { windows_sys::Wdk::System::SystemServices::RtlGetVersion(&mut info) };
            version_supports_fast_loopback_fail(info.dwMajorVersion, info.dwMinorVersion, info.dwBuildNumber)
        })
    }

    /// The version test of `uv__is_fast_loopback_fail_supported`.
    pub fn version_supports_fast_loopback_fail(major: u32, minor: u32, build: u32) -> bool {
        if major < 10 {
            return false;
        }
        if major > 10 {
            return true;
        }
        if minor > 0 {
            return true;
        }
        build >= 16299
    }

    /// `uv__tcp_bind`'s `IPV6_V6ONLY` off (libuv binds a socket that connects without being bound, with no
    /// UV_TCP_IPV6ONLY): an IPv6 socket of libuv's also reaches an IPv4-mapped address. Its failure is ignored.
    #[cfg(windows)]
    pub fn dual_stack(socket: &tokio::net::TcpSocket) {
        use std::os::windows::io::AsRawSocket;
        use windows_sys::Win32::Networking::WinSock::{setsockopt, IPPROTO_IPV6, IPV6_V6ONLY, SOCKET};
        let off: u32 = 0;
        // SAFETY: a socket this process owns and a 4-byte option value.
        unsafe {
            setsockopt(socket.as_raw_socket() as SOCKET, IPPROTO_IPV6, IPV6_V6ONLY, &off as *const u32 as *const u8, std::mem::size_of::<u32>() as i32);
        }
    }

    /// The `WSAIoctl(SIO_TCP_INITIAL_RTO)` of `uv__tcp_try_connect`: no SYN sent again. Its failure is
    /// ignored, as libuv ignores it.
    #[cfg(windows)]
    pub fn no_syn_retransmissions(socket: &tokio::net::TcpSocket) {
        use std::os::windows::io::AsRawSocket;
        use windows_sys::Win32::Networking::WinSock::{WSAIoctl, SIO_TCP_INITIAL_RTO, SOCKET, TCP_INITIAL_RTO_NO_SYN_RETRANSMISSIONS, TCP_INITIAL_RTO_PARAMETERS};
        // (`MaxSynRetransmissions` is a UCHAR: libuv's assignment of the USHORT constant keeps its low byte.)
        let parameters = TCP_INITIAL_RTO_PARAMETERS {
            Rtt: TCP_INITIAL_RTO_NO_SYN_RETRANSMISSIONS,
            MaxSynRetransmissions: TCP_INITIAL_RTO_NO_SYN_RETRANSMISSIONS as u8,
        };
        let mut bytes: u32 = 0;
        // SAFETY: a socket this process owns, an input buffer of the size given, no output buffer, no overlap.
        unsafe {
            WSAIoctl(
                socket.as_raw_socket() as SOCKET,
                SIO_TCP_INITIAL_RTO,
                &parameters as *const TCP_INITIAL_RTO_PARAMETERS as *const core::ffi::c_void,
                std::mem::size_of::<TCP_INITIAL_RTO_PARAMETERS>() as u32,
                std::ptr::null_mut(),
                0,
                &mut bytes,
                std::ptr::null_mut(),
                None,
            );
        }
    }
}

/// How long an address has before the next one is tried beside it (Node's `autoSelectFamilyAttemptTimeout`).
const NEXT_ADDRESS_AFTER: Duration = Duration::from_millis(250);

/// The addresses in the order they are tried: the resolver's, the two families in turns (as Node's
/// `autoSelectFamily` sorts them).
fn in_turns(addresses: &[std::net::SocketAddr]) -> Vec<std::net::SocketAddr> {
    let Some(first) = addresses.first() else {
        return Vec::new();
    };
    let (same, other): (Vec<_>, Vec<_>) = addresses.iter().copied().partition(|a| a.is_ipv4() == first.is_ipv4());
    let (mut same, mut other) = (same.into_iter(), other.into_iter());
    let mut order = Vec::with_capacity(addresses.len());
    loop {
        let (a, b) = (same.next(), other.next());
        if a.is_none() && b.is_none() {
            return order;
        }
        order.extend(a.into_iter().chain(b));
    }
}

/// The first connection made to any of `addresses`: the next is tried once the one before has failed, or beside it
/// after [`NEXT_ADDRESS_AFTER`]. (Node gives the one before up then; here a slow one may still win.) Fails with
/// the first address's error when every one failed, with None at `deadline`. `tried` is told each address tried.
///
/// The attempts run in the caller's task, not in tasks of their own: the first connect has been called once this
/// is first polled, so of two requests started one after the other the first connects first
/// (`AccountsManager::prefetch_at_start` in ppo-accounts counts on it).
async fn first_to_connect<T, F, Fut>(
    addresses: &[std::net::SocketAddr],
    deadline: tokio::time::Instant,
    tried: &mut Vec<std::net::SocketAddr>,
    attempt: F,
) -> Result<T, Option<(std::net::SocketAddr, io::Error)>>
where
    F: Fn(std::net::SocketAddr) -> Fut,
    Fut: std::future::Future<Output = io::Result<T>>,
{
    let mut waiting = in_turns(addresses).into_iter();
    // (The attempts still running end when this is dropped.)
    let mut running = FuturesUnordered::new();
    let mut failed: Vec<(std::net::SocketAddr, io::Error)> = Vec::new();
    loop {
        if let Some(address) = waiting.next() {
            tried.push(address);
            let connecting = attempt(address);
            running.push(async move { (address, connecting.await) });
        }
        let until = if waiting.len() > 0 { deadline.min(tokio::time::Instant::now() + NEXT_ADDRESS_AFTER) } else { deadline };
        match tokio::time::timeout_at(until, running.next()).await {
            Ok(Some((_, Ok(made)))) => return Ok(made),
            Ok(Some((address, Err(err)))) => failed.push((address, err)),
            Ok(None) => {
                let first = failed.iter().position(|(a, _)| Some(a) == tried.first()).unwrap_or(0);
                return Err((!failed.is_empty()).then(|| failed.swap_remove(first)));
            }
            Err(_) if until == deadline => return Err(None),
            Err(_) => {}
        }
    }
}

/// A TCP connection (and TLS over it when `tls` is given) to `host`:`port`, made by `connector`. `timeout` is on
/// the TCP connection, and also on the TLS handshake when `tls_in_timeout` (undici's connect timeout ends at
/// `secureConnect`).
pub async fn connect(host: &str, port: u16, tls: Option<&Arc<ClientConfig>>, timeout: Duration, tls_in_timeout: bool, connector: Connector) -> Result<Stream, ConnectError> {
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    let addresses: Vec<std::net::SocketAddr> = match tokio::net::lookup_host((bare, port)).await {
        Ok(found) => found.collect(),
        Err(_) => return Err(ConnectError::NotFound),
    };
    if addresses.is_empty() {
        return Err(ConnectError::NotFound);
    }
    let alone = addresses.len() == 1;
    let deadline = tokio::time::Instant::now() + timeout;
    let mut tried = Vec::new();
    let first = first_to_connect(&addresses, deadline, &mut tried, |address| tcp_connect(address, connector)).await;
    let attempted = if alone {
        format!("attempted address: {host}:{port}")
    } else {
        format!("attempted addresses: {}", tried.iter().map(|a| format!("{}:{}", a.ip(), a.port())).collect::<Vec<_>>().join(", "))
    };
    let tcp = match first {
        Ok(tcp) => tcp,
        Err(None) => return Err(ConnectError::Timeout { attempted }),
        Err(Some((address, err))) => return Err(ConnectError::Connect(address, err)),
    };
    let _ = tcp.set_nodelay(true);
    let Some(config) = tls else {
        return Ok(Stream::Tcp(tcp));
    };
    let name = ServerName::try_from(bare.to_owned()).map_err(|err| ConnectError::Tls(io::Error::new(io::ErrorKind::InvalidInput, err)))?;
    let connector = tokio_rustls::TlsConnector::from(config.clone());
    let handshake = connector.connect(name, tcp);
    let shaken = if tls_in_timeout {
        match tokio::time::timeout_at(deadline, handshake).await {
            Err(_) => return Err(ConnectError::Timeout { attempted }),
            Ok(shaken) => shaken,
        }
    } else {
        handshake.await
    };
    match shaken {
        Ok(stream) => Ok(Stream::Tls(Box::new(stream))),
        Err(err) => Err(ConnectError::Tls(err)),
    }
}

/// A connection with what has been read from it.
pub type Conn = Reader<Stream>;

/// Whether an idle connection has neither ended nor sent anything.
fn still_open(conn: &mut Conn) -> bool {
    if !conn.buf.is_empty() {
        return false;
    }
    let mut piece = [0u8; 1];
    let mut buf = ReadBuf::new(&mut piece);
    let mut cx = Context::from_waker(std::task::Waker::noop());
    matches!(Pin::new(&mut conn.stream).poll_read(&mut cx, &mut buf), Poll::Pending)
}

/// Idle connections by origin (`scheme://host:port`), each until its time is up.
#[derive(Default)]
pub struct Pool {
    idle: Mutex<HashMap<String, Vec<Idle>>>,
    /// How long after its answer a connection is first free again. undici's client tells its pool it can take
    /// a request a tick after the answer ended, so a request made at once gets a new connection
    /// (tests/golden/node_stacks.json, "kept alive: two requests, one connection").
    pub settle: Duration,
}

struct Idle {
    conn: Conn,
    from: Instant,
    until: Instant,
}

impl Pool {
    pub fn with_settle(settle: Duration) -> Self {
        Pool { idle: Mutex::default(), settle }
    }

    /// The most recently used idle connection to `origin` (Node's agents pick last in, first out).
    pub fn take(&self, origin: &str) -> Option<Conn> {
        let mut idle = self.idle.lock().unwrap();
        let list = idle.get_mut(origin)?;
        let now = Instant::now();
        list.retain(|idle| idle.until > now);
        // A connection the server has closed meanwhile is dropped, as undici and Chromium drop it when they hear
        // the end.
        while let Some(at) = list.iter().rposition(|idle| idle.from <= now) {
            let mut idle = list.remove(at);
            if still_open(&mut idle.conn) {
                return Some(idle.conn);
            }
        }
        None
    }

    pub fn put(&self, origin: &str, conn: Conn, keep: Duration) {
        if keep.is_zero() {
            return;
        }
        let now = Instant::now();
        self.idle.lock().unwrap().entry(origin.to_owned()).or_default().push(Idle { conn, from: now + self.settle, until: now + keep });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::Future;
    use std::net::SocketAddr;

    fn addresses(list: &[&str]) -> Vec<SocketAddr> {
        list.iter().map(|a| a.parse().unwrap()).collect()
    }

    const NAMES: [&str; 4] = ["[2606::1]:443", "[2606::2]:443", "1.0.0.1:443", "1.0.0.2:443"];

    fn refused() -> io::Error {
        io::Error::from(io::ErrorKind::ConnectionRefused)
    }

    #[test]
    fn the_families_take_turns() {
        assert_eq!(in_turns(&addresses(&NAMES)), addresses(&["[2606::1]:443", "1.0.0.1:443", "[2606::2]:443", "1.0.0.2:443"]));
        assert_eq!(in_turns(&addresses(&NAMES[2..])), addresses(&NAMES[2..]));
    }

    /// IPv6 that goes nowhere (its connections are never answered) costs a moment, not the whole request.
    #[tokio::test(start_paused = true)]
    async fn an_address_that_never_answers_is_passed_by() {
        let start = tokio::time::Instant::now();
        let mut tried = Vec::new();
        let got = first_to_connect(&addresses(&NAMES), start + Duration::from_secs(10), &mut tried, |a| async move {
            if a.is_ipv6() {
                std::future::pending::<()>().await;
            }
            Ok(a)
        })
        .await;
        assert_eq!(got.unwrap(), "1.0.0.1:443".parse().unwrap());
        assert_eq!(start.elapsed(), NEXT_ADDRESS_AFTER);
        assert_eq!(tried.len(), 2);
    }

    /// The first connect is called at the first poll, not later by a task of its own: two requests started one
    /// after the other connect in that order.
    #[tokio::test(start_paused = true)]
    async fn the_first_connect_is_called_at_once() {
        let called = std::cell::Cell::new(false);
        let (list, mut tried) = (addresses(&NAMES), Vec::new());
        let end = tokio::time::Instant::now() + Duration::from_secs(10);
        let mut connecting = Box::pin(first_to_connect::<(), _, _>(&list, end, &mut tried, |_| async {
            called.set(true);
            std::future::pending().await
        }));
        assert!(connecting.as_mut().poll(&mut Context::from_waker(std::task::Waker::noop())).is_pending());
        assert!(called.get());
    }

    #[tokio::test(start_paused = true)]
    async fn a_slow_first_address_still_wins() {
        let start = tokio::time::Instant::now();
        let got = first_to_connect(&addresses(&NAMES), start + Duration::from_secs(10), &mut Vec::new(), |a| async move {
            tokio::time::sleep(Duration::from_millis(if a.is_ipv6() { 400 } else { 5000 })).await;
            Ok(a)
        })
        .await;
        assert_eq!(got.unwrap(), "[2606::1]:443".parse().unwrap());
    }

    #[tokio::test(start_paused = true)]
    async fn when_none_connects() {
        let start = tokio::time::Instant::now();
        let end = start + Duration::from_secs(10);
        // Every one refused: the next is tried at once, and the first one's error is told.
        let mut tried = Vec::new();
        let err = first_to_connect::<(), _, _>(&addresses(&NAMES), end, &mut tried, |_| async { Err(refused()) }).await.unwrap_err();
        assert_eq!(err.unwrap().0, "[2606::1]:443".parse().unwrap());
        assert_eq!((start.elapsed(), tried.len()), (Duration::ZERO, 4));
        // None answers: the time is up.
        let err = first_to_connect::<(), _, _>(&addresses(&NAMES), end, &mut Vec::new(), |_| std::future::pending()).await.unwrap_err();
        assert!(err.is_none());
        assert_eq!(start.elapsed(), Duration::from_secs(10));
    }
}
