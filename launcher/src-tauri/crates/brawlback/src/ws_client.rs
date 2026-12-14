//! ws_client.ts: a small WebSocket client (RFC 6455) for Brawlback's server: text messages both
//! ways, pings answered, nothing else. The handshake is the request Node's `http.request` writes
//! with the original's headers; wss:// is TLS with the system's certificates (Node has its own
//! list: see PORT_NOTES.md).

use base64::Engine;
use sha1::{Digest, Sha1};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;

const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
/// The server's messages are small JSON; one this long is not ours to buffer.
pub const MAX_MESSAGE_BYTES: usize = 4 * 1024 * 1024;

pub const OP_CONTINUATION: u8 = 0x0;
pub const OP_TEXT: u8 = 0x1;
pub const OP_BINARY: u8 = 0x2;
pub const OP_CLOSE: u8 = 0x8;
pub const OP_PING: u8 = 0x9;
pub const OP_PONG: u8 = 0xa;

/// `encodeFrame(opcode, payload, mask)`: one frame to send. Clients mask every frame (`mask` true).
pub fn encode_frame(opcode: u8, payload: &[u8], mask: bool) -> Vec<u8> {
    let mut key = [0u8; 4];
    if mask {
        getrandom::fill(&mut key).expect("random bytes");
    }
    encode_frame_with_key(opcode, payload, mask.then_some(key))
}

/// [`encode_frame`] with this masking key (none: not masked).
pub fn encode_frame_with_key(opcode: u8, payload: &[u8], key: Option<[u8; 4]>) -> Vec<u8> {
    let length = payload.len();
    let mut frame = Vec::with_capacity(length + 14);
    frame.push(0x80 | opcode);
    let mask_bit = if key.is_some() { 0x80 } else { 0 };
    if length < 126 {
        frame.push(mask_bit | length as u8);
    } else if length < 65536 {
        frame.push(mask_bit | 126);
        frame.extend_from_slice(&(length as u16).to_be_bytes());
    } else {
        frame.push(mask_bit | 127);
        frame.extend_from_slice(&(length as u64).to_be_bytes());
    }
    match key {
        None => frame.extend_from_slice(payload),
        Some(key) => {
            frame.extend_from_slice(&key);
            frame.extend(payload.iter().enumerate().map(|(i, b)| b ^ key[i & 3]));
        }
    }
    frame
}

/// `Frame`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub fin: bool,
    pub opcode: u8,
    pub payload: Vec<u8>,
}

/// "WebSocket frame too long".
pub const FRAME_TOO_LONG: &str = "WebSocket frame too long";

/// `decodeFrames(buffer, maxBytes)`: whole frames off the front of `buffer`, and the length of what
/// is left (a partial frame, at the end of `buffer`). Fails on a frame longer than `max_bytes`.
pub fn decode_frames(buffer: &[u8], max_bytes: usize) -> Result<(Vec<Frame>, usize), &'static str> {
    let mut frames = Vec::new();
    let mut offset = 0;
    loop {
        if buffer.len() - offset < 2 {
            break;
        }
        let first = buffer[offset];
        let second = buffer[offset + 1];
        let masked = second & 0x80 != 0;
        let mut length = (second & 0x7f) as u64;
        let mut header = 2;
        if length == 126 {
            if buffer.len() - offset < 4 {
                break;
            }
            length = u16::from_be_bytes([buffer[offset + 2], buffer[offset + 3]]) as u64;
            header = 4;
        } else if length == 127 {
            if buffer.len() - offset < 10 {
                break;
            }
            let big = u64::from_be_bytes(buffer[offset + 2..offset + 10].try_into().unwrap());
            if big > max_bytes as u64 {
                return Err(FRAME_TOO_LONG);
            }
            length = big;
            header = 10;
        }
        if length > max_bytes as u64 {
            return Err(FRAME_TOO_LONG);
        }
        let length = length as usize;
        let key_bytes = if masked { 4 } else { 0 };
        let total = header + key_bytes + length;
        if buffer.len() - offset < total {
            break;
        }
        let payload = &buffer[offset + header + key_bytes..offset + total];
        let payload = if masked {
            let key = &buffer[offset + header..offset + header + 4];
            payload.iter().enumerate().map(|(i, b)| b ^ key[i & 3]).collect()
        } else {
            payload.to_vec()
        };
        frames.push(Frame { fin: first & 0x80 != 0, opcode: first & 0x0f, payload });
        offset += total;
    }
    Ok((frames, buffer.len() - offset))
}

/// `WsHandlers`.
#[derive(Clone)]
pub struct WsHandlers {
    pub on_message: Arc<dyn Fn(String) + Send + Sync>,
    /// Once, when the connection is gone (closed by either side, or failed after it opened).
    pub on_close: Arc<dyn Fn(String) + Send + Sync>,
}

/// `WsConnection`.
pub struct WsConnection {
    shared: Arc<Shared>,
}

struct Shared {
    closed: AtomicBool,
    out: mpsc::UnboundedSender<Out>,
    on_close: Arc<dyn Fn(String) + Send + Sync>,
}

enum Out {
    Frame(Vec<u8>),
    /// Destroy the socket.
    End,
}

impl Shared {
    /// `write(opcode, payload)`.
    fn write(&self, opcode: u8, payload: &[u8]) -> bool {
        if self.closed.load(Ordering::SeqCst) {
            return false;
        }
        self.out.send(Out::Frame(encode_frame(opcode, payload, true))).is_ok()
    }

    /// `finish(reason)`.
    fn finish(&self, reason: &str) {
        if self.closed.swap(true, Ordering::SeqCst) {
            return;
        }
        let _ = self.out.send(Out::End);
        (self.on_close)(reason.to_owned());
    }
}

impl WsConnection {
    /// `send(text)`.
    pub fn send(&self, text: &str) -> bool {
        self.shared.write(OP_TEXT, text.as_bytes())
    }

    /// `close()`.
    pub fn close(&self) {
        self.shared.write(OP_CLOSE, &[]);
        self.shared.finish("closed");
    }
}

trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}

async fn connect(secure: bool, host: &str, port: u16) -> Result<Box<dyn Stream>, String> {
    let tcp = tokio::net::TcpStream::connect((host.trim_start_matches('[').trim_end_matches(']'), port)).await.map_err(|err| connect_error(&err, host, port))?;
    let _ = tcp.set_nodelay(true);
    if !secure {
        return Ok(Box::new(tcp));
    }
    // Node checks a server's certificate against its own bundled roots (Mozilla's list), not the
    // system's: webpki-roots is the same list.
    use tokio_rustls::rustls;
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .map_err(|err| err.to_string())?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let name = tokio_rustls::rustls::pki_types::ServerName::try_from(host.trim_start_matches('[').trim_end_matches(']').to_owned()).map_err(|err| err.to_string())?;
    let tls = tokio_rustls::TlsConnector::from(Arc::new(config)).connect(name, tcp).await.map_err(|err| err.to_string())?;
    Ok(Box::new(tls))
}

/// Node's error text of a connection that failed (`connect ECONNREFUSED 127.0.0.1:1`).
fn connect_error(err: &std::io::Error, host: &str, port: u16) -> String {
    let code = ppo_common::node_error::code_of(err);
    if code.is_empty() || code == "UNKNOWN" {
        err.to_string()
    } else {
        format!("connect {code} {host}:{port}")
    }
}

/// Node's text of a socket's error after it opened (`read ECONNRESET`).
fn read_error(err: &std::io::Error) -> String {
    let code = ppo_common::node_error::code_of(err);
    if code.is_empty() || code == "UNKNOWN" {
        err.to_string()
    } else {
        format!("read {code}")
    }
}

/// Reads the answer's head: its status, its headers (names in lower case) and the bytes behind it.
async fn read_head(stream: &mut Box<dyn Stream>) -> Result<(u16, Vec<(String, String)>, Vec<u8>), String> {
    let mut buffer = Vec::new();
    let mut piece = [0u8; 4096];
    loop {
        if let Some(end) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buffer[..end]).into_owned();
            let rest = buffer[end + 4..].to_vec();
            let mut lines = head.split("\r\n");
            let status_line = lines.next().unwrap_or("");
            let status = status_line.split(' ').nth(1).and_then(|s| s.parse().ok()).ok_or("Parse Error: Invalid response status")?;
            let headers = lines
                .filter_map(|line| line.split_once(':'))
                .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
                .collect();
            return Ok((status, headers, rest));
        }
        let n = stream.read(&mut piece).await.map_err(|err| err.to_string())?;
        if n == 0 {
            return Err("socket hang up".into());
        }
        buffer.extend_from_slice(&piece[..n]);
    }
}

/// `openWebSocket(url, handlers, timeoutMs = 15_000)`: opens `url` (ws:// or wss://). Answers once
/// the server accepted the upgrade; fails when it does not (the HTTP status, a network error, or
/// the timeout), with the original's message.
pub async fn open_web_socket(url: &str, handlers: WsHandlers, timeout_ms: Option<u64>) -> Result<WsConnection, String> {
    let target = url::Url::parse(url).map_err(|_| "Invalid URL".to_owned())?;
    let secure = target.scheme() == "wss";
    if !secure && target.scheme() != "ws" {
        return Err(format!("Not a WebSocket address: {}:", target.scheme()));
    }
    let mut raw_key = [0u8; 16];
    getrandom::fill(&mut raw_key).expect("random bytes");
    let key = base64::engine::general_purpose::STANDARD.encode(raw_key);
    let host = target.host_str().unwrap_or("").to_owned();
    let default_port = if secure { 443 } else { 80 };
    let port = target.port().unwrap_or(default_port);
    let path = match target.query() {
        Some(query) => format!("{}?{query}", target.path()),
        None => target.path().to_owned(),
    };
    let host_header = if port == default_port { host.clone() } else { format!("{host}:{port}") };
    let request = format!(
        "GET {path} HTTP/1.1\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\nHost: {host_header}\r\n\r\n"
    );
    // `timeout`: the socket's idle time while connecting and waiting for the answer.
    let timeout = std::time::Duration::from_millis(timeout_ms.unwrap_or(15_000));
    let handshake = async {
        let mut stream = connect(secure, &host, port).await?;
        stream.write_all(request.as_bytes()).await.map_err(|err| err.to_string())?;
        let (status, headers, rest) = read_head(&mut stream).await?;
        Ok::<_, String>((stream, status, headers, rest))
    };
    let (stream, status, headers, head) = match tokio::time::timeout(timeout, handshake).await {
        Err(_) => return Err("Connecting timed out".into()),
        Ok(answer) => answer?,
    };
    if status != 101 {
        return Err(format!("The server answered HTTP {status} instead of opening the connection"));
    }
    let accept = base64::engine::general_purpose::STANDARD.encode(Sha1::digest(format!("{key}{GUID}").as_bytes()));
    let given = headers.iter().find(|(name, _)| name == "sec-websocket-accept").map(|(_, value)| value.as_str());
    if given != Some(accept.as_str()) {
        return Err("The server's WebSocket handshake is not valid".into());
    }
    let (out, mut outgoing) = mpsc::unbounded_channel();
    let shared = Arc::new(Shared { closed: AtomicBool::new(false), out, on_close: handlers.on_close.clone() });
    let (mut reader, mut writer) = tokio::io::split(stream);
    tokio::spawn(async move {
        while let Some(out) = outgoing.recv().await {
            match out {
                Out::Frame(frame) => {
                    if writer.write_all(&frame).await.is_err() {
                        break;
                    }
                }
                Out::End => break,
            }
        }
        let _ = writer.shutdown().await;
    });
    let reading = shared.clone();
    let on_message = handlers.on_message.clone();
    tokio::spawn(async move {
        // What the server sent right behind its handshake is handled once the caller has the connection.
        tokio::task::yield_now().await;
        let mut buffered: Vec<u8> = Vec::new();
        let mut message: Vec<u8> = Vec::new();
        let mut chunk = head;
        let mut piece = vec![0u8; 64 * 1024];
        loop {
            if reading.closed.load(Ordering::SeqCst) {
                return;
            }
            if !chunk.is_empty() {
                buffered.extend_from_slice(&chunk);
                let frames = match decode_frames(&buffered, MAX_MESSAGE_BYTES) {
                    Ok((frames, rest)) => {
                        buffered.drain(..buffered.len() - rest);
                        frames
                    }
                    Err(err) => return reading.finish(err),
                };
                for frame in frames {
                    match frame.opcode {
                        OP_PING => {
                            reading.write(OP_PONG, &frame.payload);
                        }
                        OP_CLOSE => {
                            reading.write(OP_CLOSE, &frame.payload[..frame.payload.len().min(2)]);
                            return reading.finish("closed by the server");
                        }
                        OP_TEXT | OP_BINARY | OP_CONTINUATION => {
                            if message.len() + frame.payload.len() > MAX_MESSAGE_BYTES {
                                return reading.finish("WebSocket message too long");
                            }
                            message.extend_from_slice(&frame.payload);
                            if frame.fin {
                                let text = String::from_utf8_lossy(&std::mem::take(&mut message)).into_owned();
                                // A handler's failure is its own; the connection goes on.
                                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| on_message(text)));
                            }
                        }
                        _ => {}
                    }
                    if reading.closed.load(Ordering::SeqCst) {
                        return;
                    }
                }
            }
            chunk = match reader.read(&mut piece).await {
                Ok(0) => return reading.finish("connection lost"),
                Ok(n) => piece[..n].to_vec(),
                Err(err) => return reading.finish(&read_error(&err)),
            };
        }
    });
    Ok(WsConnection { shared })
}
