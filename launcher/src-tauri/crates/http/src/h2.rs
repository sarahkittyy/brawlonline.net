//! HTTP/2 as Chromium 132's `SpdySession` speaks it, written frame by frame (README.md, "Chromium net over HTTP/2"): the
//! connection preface with Chromium's SETTINGS and connection WINDOW_UPDATE, each request's HEADERS with its
//! priority, its body in DATA frames within the peer's windows, the answers' frames read back per stream, and
//! the connection's end (GOAWAY, a reset, the socket closing) handed to every stream it touches.
//!
//! One task per connection owns the socket's write half and the HPACK encoder, so header blocks are encoded
//! in the order they are written; a reader task hands it the frames.

use crate::conn::Stream;
use crate::hpack::{Decoder, Encoder};
use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt, ReadHalf, WriteHalf};
use tokio::sync::mpsc;

pub const PREFACE: &[u8] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";

const DATA: u8 = 0;
const HEADERS: u8 = 1;
const PRIORITY: u8 = 2;
const RST_STREAM: u8 = 3;
const SETTINGS: u8 = 4;
const PUSH_PROMISE: u8 = 5;
const PING: u8 = 6;
const GOAWAY: u8 = 7;
const WINDOW_UPDATE: u8 = 8;
const CONTINUATION: u8 = 9;

const END_STREAM: u8 = 0x1;
const ACK: u8 = 0x1;
const END_HEADERS: u8 = 0x4;
const PADDED: u8 = 0x8;
const PRIORITY_FLAG: u8 = 0x20;

/// Chromium's SETTINGS, in its order: HEADER_TABLE_SIZE, ENABLE_PUSH, INITIAL_WINDOW_SIZE, MAX_HEADER_LIST_SIZE.
pub const SETTINGS_SENT: [(u16, u32); 4] = [(1, 65536), (2, 0), (4, 6_291_456), (6, 262_144)];
/// The connection window Chromium asks for at once (15 MB in all with the 65535 of the start).
pub const CONNECTION_WINDOW_UPDATE: u32 = 15_663_105;
const STREAM_RECV_WINDOW: u32 = 6_291_456;
const SESSION_RECV_WINDOW: u32 = 65_535 + CONNECTION_WINDOW_UPDATE;

/// Error codes (RFC 9113, 7).
pub mod code {
    pub const NO_ERROR: u32 = 0;
    pub const PROTOCOL_ERROR: u32 = 1;
    pub const FLOW_CONTROL_ERROR: u32 = 3;
    pub const FRAME_SIZE_ERROR: u32 = 6;
    pub const REFUSED_STREAM: u32 = 7;
    pub const CANCEL: u32 = 8;
    pub const COMPRESSION_ERROR: u32 = 9;
    pub const HTTP_1_1_REQUIRED: u32 = 13;
}

pub fn frame(kind: u8, flags: u8, stream: u32, payload: &[u8]) -> Vec<u8> {
    let n = payload.len();
    let mut out = vec![(n >> 16) as u8, (n >> 8) as u8, n as u8, kind, flags];
    out.extend_from_slice(&stream.to_be_bytes());
    out.extend_from_slice(payload);
    out
}

/// A frame as it came.
#[derive(Debug, Clone)]
pub struct Frame {
    pub kind: u8,
    pub flags: u8,
    pub stream: u32,
    pub payload: Vec<u8>,
}

/// The next frame from `reader` (None at a clean end between frames); `max` is the largest payload taken.
pub async fn read_frame<R: AsyncRead + Unpin>(reader: &mut R, buf: &mut Vec<u8>, max: usize) -> Result<Option<Frame>, ReadFail> {
    loop {
        if buf.len() >= 9 {
            let length = (buf[0] as usize) << 16 | (buf[1] as usize) << 8 | buf[2] as usize;
            if length > max {
                return Err(ReadFail::TooBig);
            }
            if buf.len() >= 9 + length {
                let frame = Frame {
                    kind: buf[3],
                    flags: buf[4],
                    stream: u32::from_be_bytes([buf[5], buf[6], buf[7], buf[8]]) & 0x7fff_ffff,
                    payload: buf[9..9 + length].to_vec(),
                };
                buf.drain(..9 + length);
                return Ok(Some(frame));
            }
        }
        let mut piece = [0u8; 16384];
        let n = match reader.read(&mut piece).await {
            Ok(n) => n,
            // A TLS connection that ends without close_notify: BoringSSL reads it as the end, like a clean one.
            Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => 0,
            Err(err) => return Err(ReadFail::Io(err)),
        };
        if n == 0 {
            return if buf.is_empty() { Ok(None) } else { Err(ReadFail::Cut) };
        }
        buf.extend_from_slice(&piece[..n]);
    }
}

#[derive(Debug)]
pub enum ReadFail {
    TooBig,
    Cut,
    Io(io::Error),
}

/// How a stream ended other than with its END_STREAM.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// The server reset the stream with this code.
    Reset(u32),
    /// The stream was not taken by the server (GOAWAY naming an earlier stream, REFUSED_STREAM before an
    /// answer): Chromium sends the request again on a new connection.
    Retry,
    /// The server asked for HTTP/1.1 (HTTP_1_1_REQUIRED).
    Http11Required,
    /// The connection ended cleanly with the stream open.
    Closed,
    /// The connection failed (reset) with the stream open.
    ConnectionReset,
    /// The server broke the protocol; Chromium ended the connection with a GOAWAY of this code.
    Protocol(u32),
}

/// What happens on a stream, in order.
#[derive(Debug)]
pub enum Event {
    Head { status: u16, headers: Vec<(Vec<u8>, Vec<u8>)> },
    Data(Vec<u8>),
    End,
    Failed(Failure),
}

/// A request's priority as Chromium writes it in HEADERS: the weight (1..=256) and the urgency of its
/// `priority` header.
#[derive(Clone, Copy, Debug)]
pub struct Priority {
    pub weight: u16,
}

enum Command {
    Open { fields: Vec<(String, String)>, body: Option<Vec<u8>>, priority: Priority, events: mpsc::UnboundedSender<Event>, opened: tokio::sync::oneshot::Sender<Option<u32>> },
    Cancel(u32),
    /// The stream's body was read: its bytes count toward the window updates.
    Consumed(u32, usize),
}

struct Shared {
    /// No new stream may be opened (GOAWAY, closed, failed).
    closed: bool,
    open_streams: usize,
}

/// One HTTP/2 connection (Chromium's `SpdySession`).
#[derive(Clone)]
pub struct Connection {
    commands: mpsc::UnboundedSender<Command>,
    shared: Arc<Mutex<Shared>>,
}

/// An opened stream: its id and its events. Dropped before its end, it is cancelled (RST_STREAM CANCEL).
pub struct Opened {
    pub id: u32,
    pub events: mpsc::UnboundedReceiver<Event>,
    connection: Connection,
    done: bool,
}

impl Opened {
    pub async fn next(&mut self) -> Event {
        let event = self.events.recv().await.unwrap_or(Event::Failed(Failure::Closed));
        if matches!(event, Event::End | Event::Failed(_)) {
            self.done = true;
        }
        event
    }

    /// The application has read `n` bytes of the body.
    pub fn consumed(&self, n: usize) {
        let _ = self.connection.commands.send(Command::Consumed(self.id, n));
    }
}

impl Drop for Opened {
    fn drop(&mut self) {
        if !self.done {
            let _ = self.connection.commands.send(Command::Cancel(self.id));
        }
    }
}

impl Connection {
    /// Starts HTTP/2 on a TLS stream whose ALPN picked h2: the preface is written at once.
    pub fn start(stream: Stream) -> Connection {
        let (commands, receiver) = mpsc::unbounded_channel();
        let shared = Arc::new(Mutex::new(Shared { closed: false, open_streams: 0 }));
        let (read, write) = tokio::io::split(stream);
        tokio::spawn(run(read, write, receiver, shared.clone()));
        Connection { commands, shared }
    }

    /// Whether the two are the same connection.
    pub fn same(&self, other: &Connection) -> bool {
        Arc::ptr_eq(&self.shared, &other.shared)
    }

    /// Whether a new stream can be opened.
    pub fn usable(&self) -> bool {
        !self.shared.lock().unwrap().closed && !self.commands.is_closed()
    }

    /// Opens a stream for a request: `fields` are the header list (pseudo-headers first), `body` goes in DATA
    /// frames. None when the connection can no longer take a stream.
    pub async fn open(&self, fields: Vec<(String, String)>, body: Option<Vec<u8>>, priority: Priority) -> Option<Opened> {
        let (events, receiver) = mpsc::unbounded_channel();
        let (opened, id) = tokio::sync::oneshot::channel();
        self.commands.send(Command::Open { fields, body, priority, events, opened }).ok()?;
        let id = id.await.ok()??;
        Some(Opened { id, events: receiver, connection: self.clone(), done: false })
    }
}

struct StreamState {
    events: mpsc::UnboundedSender<Event>,
    /// The body still to send, and whether END_STREAM is still to be sent.
    pending: Vec<u8>,
    end_pending: bool,
    send_window: i64,
    /// Whether the final answer's head has come (so a HEADERS after it is trailers).
    headed: bool,
    /// Whether the server's side has ended.
    remote_done: bool,
    /// Body bytes read by the application and not yet given back in a WINDOW_UPDATE.
    unacked: usize,
    /// For the priority tree.
    weight: u16,
    /// What is left of the body piece being sent (Chromium reads the upload in pieces of UPLOAD_CHUNK and sends
    /// each in as many DATA frames as the windows make it).
    chunk_left: usize,
}

/// The size of Chromium's upload reads: a DATA frame of 16384 bytes less the frame head's 9
/// (tests/golden/chromium_h2.json, "POST of 100000 bytes": 16375 x 4, 35 when the window has 35 left, 16340).
const UPLOAD_CHUNK: usize = 16384 - 9;

struct Writer {
    write: WriteHalf<Stream>,
    out: Vec<u8>,
}

impl Writer {
    fn push(&mut self, bytes: Vec<u8>) {
        self.out.extend_from_slice(&bytes);
    }
    async fn flush(&mut self) -> io::Result<()> {
        if self.out.is_empty() {
            return Ok(());
        }
        let bytes = std::mem::take(&mut self.out);
        self.write.write_all(&bytes).await?;
        self.write.flush().await
    }
}

async fn reader(mut read: ReadHalf<Stream>, frames: mpsc::UnboundedSender<Result<Option<Frame>, ReadFail>>) {
    let mut buf = Vec::new();
    loop {
        let next = read_frame(&mut read, &mut buf, 16384).await;
        let stop = !matches!(next, Ok(Some(_)));
        if frames.send(next).is_err() || stop {
            return;
        }
    }
}

struct Session {
    writer: Writer,
    encoder: Encoder,
    decoder: Decoder,
    streams: HashMap<u32, StreamState>,
    /// Streams in the order they were opened (Chromium's priority dependencies: each new stream depends
    /// exclusively on the latest open stream of the same or a higher weight).
    order: Vec<u32>,
    next_id: u32,
    send_window: i64,
    peer_initial_window: i64,
    peer_max_frame: usize,
    /// A header block in pieces (HEADERS without END_HEADERS, then CONTINUATION): the stream, the bytes, and
    /// whether the HEADERS ended the stream.
    partial: Option<(u32, Vec<u8>, bool)>,
    session_unacked: usize,
    going_away: bool,
    /// The debug text of the GOAWAY this side sends when the server breaks the protocol.
    goaway_debug: &'static str,
    shared: Arc<Mutex<Shared>>,
}

async fn run(read: ReadHalf<Stream>, write: WriteHalf<Stream>, mut commands: mpsc::UnboundedReceiver<Command>, shared: Arc<Mutex<Shared>>) {
    let (frames_tx, mut frames) = mpsc::unbounded_channel();
    let reading = tokio::spawn(reader(read, frames_tx));
    let mut session = Session {
        writer: Writer { write, out: Vec::new() },
        encoder: Encoder::default(),
        decoder: Decoder::new(SETTINGS_SENT[0].1 as usize),
        streams: HashMap::new(),
        order: Vec::new(),
        next_id: 1,
        send_window: 65_535,
        peer_initial_window: 65_535,
        peer_max_frame: 16_384,
        partial: None,
        session_unacked: 0,
        going_away: false,
        goaway_debug: "",
        shared: shared.clone(),
    };
    let mut start = PREFACE.to_vec();
    let settings: Vec<u8> = SETTINGS_SENT.iter().flat_map(|(id, value)| [&id.to_be_bytes()[..], &value.to_be_bytes()[..]].concat()).collect();
    start.extend(frame(SETTINGS, 0, 0, &settings));
    start.extend(frame(WINDOW_UPDATE, 0, 0, &CONNECTION_WINDOW_UPDATE.to_be_bytes()));
    session.writer.push(start);
    let mut failed = session.writer.flush().await.is_err();
    while !failed {
        tokio::select! {
            command = commands.recv() => match command {
                None => break,
                Some(command) => session.command(command),
            },
            next = frames.recv() => failed = session.read(next),
        }
        // A body held up by the peer's window: Chromium reads only once its writes are done, so the window
        // updates the server sent meanwhile all count at once (tests/golden/chromium_h2.json, "POST of 100000
        // bytes"). Here the updates that come within 20 ms are taken together.
        if !failed && session.blocked() {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        // What else has come is taken before anything is written, as Chromium handles a read's frames (and
        // the requests made in one turn) before it writes: window updates that came together are one window,
        // and requests made together go out together.
        while !failed {
            if let Ok(command) = commands.try_recv() {
                session.command(command);
            } else if let Ok(next) = frames.try_recv() {
                failed = session.read(Some(next));
            } else {
                break;
            }
        }
        if failed {
            let _ = session.writer.flush().await;
        } else {
            session.send_bodies();
            failed = session.writer.flush().await.is_err();
            if failed {
                session.fail_all(Failure::Closed, u32::MAX);
            }
        }
        if session.going_away && session.streams.is_empty() {
            break;
        }
    }
    shared.lock().unwrap().closed = true;
    reading.abort();
    let _ = session.writer.write.shutdown().await;
}

impl Session {
    /// What the reader gave; true when the connection has ended.
    fn read(&mut self, next: Option<Result<Option<Frame>, ReadFail>>) -> bool {
        match next {
            Some(Ok(Some(frame))) => match self.frame(frame) {
                Ok(()) => false,
                Err(code) => {
                    self.fail_all(Failure::Protocol(code), code);
                    true
                }
            },
            Some(Ok(None)) | None | Some(Err(ReadFail::Cut)) => {
                self.fail_all(Failure::Closed, u32::MAX);
                true
            }
            Some(Err(ReadFail::Io(_))) => {
                self.fail_all(Failure::ConnectionReset, u32::MAX);
                true
            }
            Some(Err(ReadFail::TooBig)) => {
                // Chromium's framer takes a frame longer than its limit as an invalid control frame
                // (tests/golden/chromium_h2.json, "not HTTP/2").
                self.goaway_debug = "Framer error: 2 (INVALID_CONTROL_FRAME).";
                self.fail_all(Failure::Protocol(code::PROTOCOL_ERROR), code::PROTOCOL_ERROR);
                true
            }
        }
    }

    /// Whether a body waits for the peer's window.
    fn blocked(&self) -> bool {
        self.streams.values().any(|s| s.end_pending && !s.pending.is_empty())
    }

    fn update_shared(&self) {
        let mut shared = self.shared.lock().unwrap();
        shared.open_streams = self.streams.len();
        if self.going_away {
            shared.closed = true;
        }
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Open { fields, body, priority, events, opened } => {
                if self.going_away {
                    let _ = opened.send(None);
                    return;
                }
                let id = self.next_id;
                self.next_id += 2;
                // The latest open stream of the same or a higher weight is the parent, exclusively.
                let parent = self.order.iter().rev().find(|s| self.streams.get(s).is_some_and(|st| st.weight >= priority.weight)).copied().unwrap_or(0);
                let block = self.encoder.encode(&fields);
                let end = body.is_none();
                let mut payload = (0x8000_0000u32 | parent).to_be_bytes().to_vec();
                payload.push((priority.weight - 1) as u8);
                let room = self.peer_max_frame - payload.len();
                let flags_end = if end { END_STREAM } else { 0 };
                if block.len() <= room {
                    payload.extend_from_slice(&block);
                    self.writer.push(frame(HEADERS, flags_end | END_HEADERS | PRIORITY_FLAG, id, &payload));
                } else {
                    payload.extend_from_slice(&block[..room]);
                    self.writer.push(frame(HEADERS, flags_end | PRIORITY_FLAG, id, &payload));
                    let mut rest = &block[room..];
                    while !rest.is_empty() {
                        let n = rest.len().min(self.peer_max_frame);
                        let last = n == rest.len();
                        self.writer.push(frame(CONTINUATION, if last { END_HEADERS } else { 0 }, id, &rest[..n]));
                        rest = &rest[n..];
                    }
                }
                self.streams.insert(
                    id,
                    StreamState {
                        events,
                        pending: body.unwrap_or_default(),
                        end_pending: !end,
                        send_window: self.peer_initial_window,
                        headed: false,
                        remote_done: false,
                        unacked: 0,
                        weight: priority.weight,
                        chunk_left: 0,
                    },
                );
                self.order.push(id);
                self.update_shared();
                let _ = opened.send(Some(id));
            }
            Command::Cancel(id) => {
                if self.streams.remove(&id).is_some() {
                    self.writer.push(frame(RST_STREAM, 0, id, &code::CANCEL.to_be_bytes()));
                    self.order.retain(|s| *s != id);
                    self.update_shared();
                }
            }
            Command::Consumed(id, n) => {
                self.session_unacked += n;
                if self.session_unacked > SESSION_RECV_WINDOW as usize / 2 {
                    self.writer.push(frame(WINDOW_UPDATE, 0, 0, &(self.session_unacked as u32).to_be_bytes()));
                    self.session_unacked = 0;
                }
                if let Some(stream) = self.streams.get_mut(&id) {
                    stream.unacked += n;
                    if !stream.remote_done && stream.unacked > STREAM_RECV_WINDOW as usize / 2 {
                        self.writer.push(frame(WINDOW_UPDATE, 0, id, &(stream.unacked as u32).to_be_bytes()));
                        stream.unacked = 0;
                    }
                }
            }
        }
    }

    /// DATA for each stream's body as far as the windows allow.
    fn send_bodies(&mut self) {
        for id in self.order.clone() {
            let Some(stream) = self.streams.get_mut(&id) else { continue };
            while stream.end_pending {
                if stream.chunk_left == 0 {
                    stream.chunk_left = stream.pending.len().min(UPLOAD_CHUNK);
                }
                let n = stream.chunk_left.min(self.peer_max_frame).min(stream.send_window.max(0) as usize).min(self.send_window.max(0) as usize);
                if n == 0 && !stream.pending.is_empty() {
                    break;
                }
                let last = n == stream.pending.len();
                let piece: Vec<u8> = stream.pending.drain(..n).collect();
                self.writer.push(frame(DATA, if last { END_STREAM } else { 0 }, id, &piece));
                stream.chunk_left -= n;
                stream.send_window -= n as i64;
                self.send_window -= n as i64;
                if last {
                    stream.end_pending = false;
                }
            }
        }
    }

    /// Ends every stream and the connection: a GOAWAY with `goaway` (none when it is u32::MAX).
    fn fail_all(&mut self, failure: Failure, goaway: u32) {
        if goaway != u32::MAX {
            // The last stream taken from the server: it opens none (push is off).
            let last = 0u32;
            let mut payload = last.to_be_bytes().to_vec();
            payload.extend_from_slice(&goaway.to_be_bytes());
            payload.extend_from_slice(self.goaway_debug.as_bytes());
            self.writer.push(frame(GOAWAY, 0, 0, &payload));
        }
        for (_, stream) in self.streams.drain() {
            let _ = stream.events.send(Event::Failed(failure.clone()));
        }
        self.order.clear();
        self.going_away = true;
        self.update_shared();
    }

    fn close_stream(&mut self, id: u32) {
        self.streams.remove(&id);
        self.order.retain(|s| *s != id);
        self.update_shared();
    }

    fn frame(&mut self, frame: Frame) -> Result<(), u32> {
        if let Some((id, _, _)) = &self.partial {
            if frame.kind != CONTINUATION || frame.stream != *id {
                return Err(code::PROTOCOL_ERROR);
            }
        }
        match frame.kind {
            DATA => {
                let data = unpad(&frame)?;
                let Some(stream) = self.streams.get_mut(&frame.stream) else {
                    // A stream already closed (cancelled): its bytes still count for the connection's window.
                    self.session_unacked += frame.payload.len();
                    return Ok(());
                };
                if !stream.headed {
                    return Err(code::PROTOCOL_ERROR);
                }
                // Padding is given back at once, as read.
                let padding = frame.payload.len() - data.len();
                if padding > 0 {
                    stream.unacked += padding;
                    self.session_unacked += padding;
                }
                if !data.is_empty() {
                    let _ = stream.events.send(Event::Data(data.to_vec()));
                }
                if frame.flags & END_STREAM != 0 {
                    stream.remote_done = true;
                    let _ = stream.events.send(Event::End);
                    self.close_stream(frame.stream);
                }
            }
            HEADERS => {
                let mut payload = unpad(&frame)?;
                if frame.flags & PRIORITY_FLAG != 0 {
                    payload = payload.get(5..).ok_or(code::FRAME_SIZE_ERROR)?;
                }
                let end_stream = frame.flags & END_STREAM != 0;
                if frame.flags & END_HEADERS == 0 {
                    self.partial = Some((frame.stream, payload.to_vec(), end_stream));
                } else {
                    let block = payload.to_vec();
                    self.headers(frame.stream, &block, end_stream)?;
                }
            }
            CONTINUATION => {
                let Some((id, mut block, end_stream)) = self.partial.take() else {
                    return Err(code::PROTOCOL_ERROR);
                };
                block.extend_from_slice(&frame.payload);
                if frame.flags & END_HEADERS == 0 {
                    self.partial = Some((id, block, end_stream));
                } else {
                    self.headers(id, &block, end_stream)?;
                }
            }
            PRIORITY => {}
            RST_STREAM => {
                let code = u32::from_be_bytes(frame.payload.get(..4).ok_or(code::FRAME_SIZE_ERROR)?.try_into().unwrap());
                if let Some(stream) = self.streams.get(&frame.stream) {
                    let failure = match code {
                        code::REFUSED_STREAM if !stream.headed => Failure::Retry,
                        code::HTTP_1_1_REQUIRED => Failure::Http11Required,
                        other => Failure::Reset(other),
                    };
                    let _ = stream.events.send(Event::Failed(failure));
                    self.close_stream(frame.stream);
                }
            }
            SETTINGS => {
                if frame.flags & ACK == 0 {
                    for pair in frame.payload.chunks_exact(6) {
                        let id = u16::from_be_bytes([pair[0], pair[1]]);
                        let value = u32::from_be_bytes([pair[2], pair[3], pair[4], pair[5]]);
                        match id {
                            1 => self.encoder.set_max_size(value as usize),
                            4 => {
                                let delta = value as i64 - self.peer_initial_window;
                                self.peer_initial_window = value as i64;
                                for stream in self.streams.values_mut() {
                                    stream.send_window += delta;
                                }
                            }
                            5 => self.peer_max_frame = value as usize,
                            _ => {}
                        }
                    }
                    self.writer.push(frame_ack());
                }
            }
            PUSH_PROMISE => return Err(code::PROTOCOL_ERROR),
            PING => {
                if frame.flags & ACK == 0 {
                    self.writer.push(self::frame(PING, ACK, 0, &frame.payload));
                }
            }
            GOAWAY => {
                let last = u32::from_be_bytes(frame.payload.get(..4).ok_or(code::FRAME_SIZE_ERROR)?.try_into().unwrap()) & 0x7fff_ffff;
                self.going_away = true;
                self.update_shared();
                let refused: Vec<u32> = self.streams.keys().filter(|id| **id > last).copied().collect();
                for id in refused {
                    if let Some(stream) = self.streams.get(&id) {
                        let _ = stream.events.send(Event::Failed(Failure::Retry));
                    }
                    self.close_stream(id);
                }
                self.update_shared();
            }
            WINDOW_UPDATE => {
                let increment = u32::from_be_bytes(frame.payload.get(..4).ok_or(code::FRAME_SIZE_ERROR)?.try_into().unwrap()) & 0x7fff_ffff;
                if frame.stream == 0 {
                    self.send_window += increment as i64;
                } else if let Some(stream) = self.streams.get_mut(&frame.stream) {
                    stream.send_window += increment as i64;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn headers(&mut self, id: u32, block: &[u8], end_stream: bool) -> Result<(), u32> {
        let fields = self.decoder.decode(block).map_err(|_| code::COMPRESSION_ERROR)?;
        let Some(stream) = self.streams.get_mut(&id) else {
            return Ok(());
        };
        if !stream.headed {
            let status = fields
                .iter()
                .find(|(n, _)| n == b":status")
                .and_then(|(_, v)| std::str::from_utf8(v).ok()?.parse::<u16>().ok())
                .ok_or(code::PROTOCOL_ERROR)?;
            if (100..200).contains(&status) {
                return Ok(());
            }
            stream.headed = true;
            let headers = fields.into_iter().filter(|(n, _)| !n.starts_with(b":")).collect();
            let _ = stream.events.send(Event::Head { status, headers });
        }
        if end_stream {
            stream.remote_done = true;
            let _ = stream.events.send(Event::End);
            self.close_stream(id);
        }
        Ok(())
    }
}

fn frame_ack() -> Vec<u8> {
    frame(SETTINGS, ACK, 0, &[])
}

fn unpad(frame: &Frame) -> Result<&[u8], u32> {
    if frame.flags & PADDED == 0 {
        return Ok(&frame.payload);
    }
    let pad = *frame.payload.first().ok_or(code::FRAME_SIZE_ERROR)? as usize;
    if pad + 1 > frame.payload.len() {
        return Err(code::PROTOCOL_ERROR);
    }
    Ok(&frame.payload[1..frame.payload.len() - pad])
}
