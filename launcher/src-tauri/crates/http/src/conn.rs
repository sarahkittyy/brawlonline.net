//! Connections: TCP, or TLS over it with the ALPN list the original stack offers, and a pool of idle
//! connections kept for as long as the original keeps them.

use crate::parse::Reader;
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
    let mut config = match trust {
        Trust::Mozilla { extra } => {
            let mut roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
            for cert in extra {
                let _ = roots.add(cert.clone());
            }
            builder.with_root_certificates(roots).with_no_client_auth()
        }
        Trust::System { extra } => {
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            let verifier = if extra.is_empty() {
                rustls_platform_verifier::Verifier::new(provider())
            } else {
                rustls_platform_verifier::Verifier::new_with_extra_roots(extra.iter().cloned(), provider())
            };
            #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
            let verifier = rustls_platform_verifier::Verifier::new(provider());
            builder.dangerous().with_custom_certificate_verifier(Arc::new(verifier.expect("the system's certificate verifier"))).with_no_client_auth()
        }
    };
    config.alpn_protocols = alpn.iter().map(|p| p.to_vec()).collect();
    Arc::new(config)
}

/// A connection's byte stream.
pub enum Stream {
    Tcp(TcpStream),
    Tls(Box<tokio_rustls::client::TlsStream<TcpStream>>),
    /// A named pipe (undici's `connect: { socketPath }`): what the ported crates' tests reach their stand-in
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

/// Why a connection was not made.
#[derive(Debug)]
pub enum ConnectError {
    /// The name has no address (`getaddrinfo ENOTFOUND`).
    NotFound,
    /// The TCP connection failed: the address tried and the error.
    Connect(std::net::SocketAddr, io::Error),
    /// The time was up. `attempted` names what was tried as undici's ConnectTimeoutError does: "attempted address:
    /// <host>:<port>" for an address or a name with one address (the name as written), "attempted addresses:
    /// <ip>:<port>" for a name with more (Node's socket lists each it tried; only the first is tried here).
    Timeout { attempted: String },
    Tls(io::Error),
    /// The local socket (`socketPath`) could not be opened: its path and the error.
    Path(String, io::Error),
}

/// A TCP connection (and TLS over it when `tls` is given) to `host`:`port`. `timeout` is on the TCP connection,
/// and also on the TLS handshake when `tls_in_timeout` (undici's connect timeout ends at `secureConnect`).
pub async fn connect(host: &str, port: u16, tls: Option<&Arc<ClientConfig>>, timeout: Duration, tls_in_timeout: bool) -> Result<Stream, ConnectError> {
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    let addresses: Vec<std::net::SocketAddr> = match tokio::net::lookup_host((bare, port)).await {
        Ok(found) => found.collect(),
        Err(_) => return Err(ConnectError::NotFound),
    };
    // Node 20 tries the addresses in the resolver's order (autoSelectFamily is turned off by the launcher's
    // callers' tests only); the first is taken here.
    let Some(address) = addresses.first().copied() else {
        return Err(ConnectError::NotFound);
    };
    let literal = bare.parse::<std::net::IpAddr>().is_ok();
    let attempted = if literal || addresses.len() == 1 {
        format!("attempted address: {host}:{port}")
    } else {
        format!("attempted addresses: {}:{}", address.ip(), address.port())
    };
    let deadline = tokio::time::Instant::now() + timeout;
    let tcp = match tokio::time::timeout_at(deadline, TcpStream::connect(address)).await {
        Err(_) => return Err(ConnectError::Timeout { attempted }),
        Ok(Err(err)) => return Err(ConnectError::Connect(address, err)),
        Ok(Ok(tcp)) => tcp,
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
        // A connection the server has closed meanwhile is dropped, as the original drops it when it hears the end.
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
