//! One request and its answer's head on a connection (an idle one of the pool, or a new one), and the
//! answer's body as it comes off the wire; the connection goes back to the pool when the body has ended
//! and both sides keep it.

use crate::conn::{connect, connect_path, Conn, ConnectError, Connector, Pool};
use crate::parse::{BodyError, BodyState, Framing, Head, ReadError, Reader};
use rustls::ClientConfig;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

/// Where a request goes.
#[derive(Clone, Debug)]
pub struct Origin {
    pub secure: bool,
    pub host: String,
    pub port: u16,
}

impl Origin {
    pub fn of(url: &url::Url) -> Origin {
        Origin {
            secure: url.scheme() == "https",
            host: url.host_str().unwrap_or("").to_owned(),
            port: url.port_or_known_default().unwrap_or(80),
        }
    }

    pub fn key(&self) -> String {
        format!("{}://{}:{}", if self.secure { "https" } else { "http" }, self.host, self.port)
    }
}

/// A request body as it goes on the wire after the head.
pub enum Wire {
    None,
    Bytes(Vec<u8>),
    /// Each piece as a chunk of `transfer-encoding: chunked`.
    Chunked(Vec<Vec<u8>>),
}

#[derive(Debug)]
pub enum SendError {
    Connect(ConnectError),
    /// Writing failed, or the answer could not be read.
    Read(ReadError),
}

/// A connection's way to the server, as one stack makes them.
pub struct Dialer {
    pub pool: Arc<Pool>,
    pub tls: Arc<ClientConfig>,
    pub connect_timeout: Duration,
    /// Whether `connect_timeout` also covers the TLS handshake (undici's does).
    pub tls_in_connect_timeout: bool,
    /// undici's `connect: { socketPath }`: every connection goes to this local socket (the URL's host and port
    /// are still what the request says). Plain connections only.
    pub socket_path: Option<String>,
    /// Whose TCP connect it is (how fast a refused connection to this computer fails).
    pub connector: Connector,
}

/// Sends `head` (and the body) and reads the answer's head. `reuse`: whether an idle connection may carry it.
pub async fn send(dialer: &Dialer, origin: &Origin, head: &[u8], body: &Wire, reuse: bool) -> Result<(Conn, Head), SendError> {
    let conn = open(dialer, origin, reuse).await?;
    send_on(conn, head, body).await
}

/// An idle connection of the pool (when `reuse`), or a new one.
pub async fn open(dialer: &Dialer, origin: &Origin, reuse: bool) -> Result<Conn, SendError> {
    let pooled = if reuse { dialer.pool.take(&origin.key()) } else { None };
    Ok(match pooled {
        Some(conn) => conn,
        None if dialer.socket_path.is_some() && !origin.secure => {
            let path = dialer.socket_path.as_deref().unwrap_or_default();
            Reader::new(connect_path(path, dialer.connect_timeout).await.map_err(SendError::Connect)?)
        }
        None => {
            #[cfg(feature = "testing")]
            if let Some(connected) = crate::conn::test_ports::connect(origin, dialer.connect_timeout).await {
                return connected.map(Reader::new).map_err(SendError::Connect);
            }
            let tls = origin.secure.then_some(&dialer.tls);
            Reader::new(connect(&origin.host, origin.port, tls, dialer.connect_timeout, dialer.tls_in_connect_timeout, dialer.connector).await.map_err(SendError::Connect)?)
        }
    })
}

/// Sends `head` (and the body) on `conn` and reads the answer's head.
pub async fn send_on(mut conn: Conn, head: &[u8], body: &Wire) -> Result<(Conn, Head), SendError> {
    let mut bytes = head.to_vec();
    match body {
        Wire::None => {}
        Wire::Bytes(data) => bytes.extend_from_slice(data),
        Wire::Chunked(pieces) => {
            for piece in pieces.iter().filter(|p| !p.is_empty()) {
                bytes.extend_from_slice(format!("{:x}\r\n", piece.len()).as_bytes());
                bytes.extend_from_slice(piece);
                bytes.extend_from_slice(b"\r\n");
            }
            bytes.extend_from_slice(b"0\r\n\r\n");
        }
    }
    let written = async {
        conn.stream.write_all(&bytes).await?;
        conn.stream.flush().await
    };
    if let Err(err) = written.await {
        return Err(SendError::Read(ReadError::Io(err)));
    }
    let head = conn.head().await.map_err(SendError::Read)?;
    Ok((conn, head))
}

/// An answer's body off the wire, before any content coding is undone.
pub struct RawBody {
    conn: Option<Conn>,
    framing: Framing,
    state: BodyState,
    pool: Arc<Pool>,
    origin: String,
    /// How long the connection is kept idle after the body, zero when it is not to be kept.
    keep: Duration,
}

impl RawBody {
    pub fn new(conn: Conn, framing: Framing, pool: Arc<Pool>, origin: &Origin, keep: Duration) -> Self {
        let keep = if framing == Framing::Close { Duration::ZERO } else { keep };
        let mut body = RawBody { conn: Some(conn), framing, state: BodyState::default(), pool, origin: origin.key(), keep };
        if framing == Framing::None || framing == Framing::Length(0) {
            body.state.done = true;
            body.release();
        }
        body
    }

    fn release(&mut self) {
        if let Some(conn) = self.conn.take() {
            self.pool.put(&self.origin, conn, self.keep);
        }
    }

    pub fn is_done(&self) -> bool {
        self.state.done
    }

    /// The next piece, None at the end.
    pub async fn next(&mut self) -> Result<Option<Vec<u8>>, BodyError> {
        if self.state.done {
            self.release();
            return Ok(None);
        }
        let Some(conn) = self.conn.as_mut() else {
            return Ok(None);
        };
        match conn.piece(self.framing, &mut self.state).await {
            Ok(piece) => {
                if self.state.done {
                    self.release();
                }
                match piece {
                    Some(piece) if piece.is_empty() => Box::pin(self.next()).await,
                    other => Ok(other),
                }
            }
            Err(err) => {
                self.conn = None;
                Err(err)
            }
        }
    }

    /// Reads the rest and drops it (an answer the stack does not hand on, a redirect's).
    pub async fn drain(&mut self) {
        while let Ok(Some(_)) = self.next().await {}
    }

    /// Reads what of the rest is there already, without waiting: true when more is to come (the connection is
    /// then still the body's).
    pub async fn drain_ready(&mut self) -> bool {
        loop {
            match tokio::time::timeout(Duration::ZERO, self.next()).await {
                Ok(Ok(Some(_))) => {}
                Ok(_) => return false,
                Err(_) => return true,
            }
        }
    }

    /// Closes the connection where it is (the body cannot be read on: the next piece is the end).
    pub fn abandon(&mut self) {
        self.conn = None;
        self.state.done = true;
    }
}
