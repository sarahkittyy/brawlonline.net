//! An HTTP/1.x answer read as llhttp (the parser of undici and of Node's `http`) reads it, with its error
//! codes and reasons for what it refuses (`HPE_INVALID_CONSTANT` "Expected HTTP/", ...).

use std::io;
use tokio::io::{AsyncRead, AsyncReadExt};

/// What llhttp refuses: its code and reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refused {
    pub code: &'static str,
    pub reason: &'static str,
}

#[derive(Debug)]
pub enum ReadError {
    /// The answer is not HTTP as llhttp reads it.
    Refused(Refused),
    /// The connection ended (cleanly) before the head was whole.
    Closed,
    Io(io::Error),
}

impl From<io::Error> for ReadError {
    fn from(err: io::Error) -> Self {
        ReadError::Io(err)
    }
}

const fn refused(code: &'static str, reason: &'static str) -> ReadError {
    ReadError::Refused(Refused { code, reason })
}

/// An answer's head as it came.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Head {
    pub major: u8,
    pub minor: u8,
    pub status: u16,
    /// The words after the status, as bytes (latin1).
    pub reason: Vec<u8>,
    /// Names and values as sent (a value without the white space around it).
    pub headers: Vec<(Vec<u8>, Vec<u8>)>,
}

impl Head {
    /// The values of a header, by name in any case.
    pub fn values<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a [u8]> + 'a {
        self.headers.iter().filter(move |(n, _)| n.eq_ignore_ascii_case(name.as_bytes())).map(|(_, v)| v.as_slice())
    }

    pub fn has_token(&self, name: &str, token: &str) -> bool {
        self.values(name).any(|v| v.split(|b| *b == b',').any(|t| t.trim_ascii().eq_ignore_ascii_case(token.as_bytes())))
    }

    /// Whether the connection can carry another request after this answer (llhttp's `shouldKeepAlive`).
    pub fn keep_alive(&self) -> bool {
        if self.major == 1 && self.minor == 0 {
            self.has_token("connection", "keep-alive")
        } else {
            !self.has_token("connection", "close")
        }
    }
}

/// How the body is delimited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Framing {
    None,
    Length(u64),
    Chunked,
    Close,
}

pub fn is_token(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte)
}

/// A buffered reader of answers on one connection.
pub struct Reader<S> {
    pub stream: S,
    pub buf: Vec<u8>,
}

impl<S: AsyncRead + Unpin> Reader<S> {
    pub fn new(stream: S) -> Self {
        Reader { stream, buf: Vec::new() }
    }

    /// Reads more into the buffer; false at the end of the stream.
    async fn fill(&mut self) -> io::Result<bool> {
        let mut piece = [0u8; 16384];
        let n = self.stream.read(&mut piece).await?;
        self.buf.extend_from_slice(&piece[..n]);
        Ok(n > 0)
    }

    /// The next line (without its end), lenient on a bare LF only where `lf_ok`.
    async fn line(&mut self) -> Result<(Vec<u8>, bool), ReadError> {
        loop {
            if let Some(at) = self.buf.iter().position(|b| *b == b'\n') {
                let mut line: Vec<u8> = self.buf.drain(..=at).collect();
                line.pop();
                let crlf = line.last() == Some(&b'\r');
                if crlf {
                    line.pop();
                }
                return Ok((line, crlf));
            }
            if !self.fill().await? {
                return Err(ReadError::Closed);
            }
        }
    }

    /// The next answer's head.
    pub async fn head(&mut self) -> Result<Head, ReadError> {
        // The status line, checked as far as it has come (a server that sends garbage and waits is refused at once).
        let (status_line, _) = loop {
            if !self.buf.is_empty() && !b"HTTP/".starts_with(&self.buf[..self.buf.len().min(5)]) {
                return Err(refused("HPE_INVALID_CONSTANT", "Expected HTTP/"));
            }
            if self.buf.contains(&b'\n') {
                break self.line().await?;
            }
            if !self.fill().await? {
                return Err(ReadError::Closed);
            }
        };
        let rest = &status_line[5..];
        if rest.len() < 3 || !rest[0].is_ascii_digit() || rest[1] != b'.' || !rest[2].is_ascii_digit() {
            return Err(refused("HPE_INVALID_VERSION", "Invalid major version"));
        }
        let (major, minor) = (rest[0] - b'0', rest[2] - b'0');
        let rest = &rest[3..];
        if rest.first() != Some(&b' ') {
            return Err(refused("HPE_INVALID_VERSION", "Expected space after version"));
        }
        let rest = &rest[1..];
        if rest.len() < 3 || !rest[..3].iter().all(u8::is_ascii_digit) {
            return Err(refused("HPE_INVALID_STATUS", "Invalid response status"));
        }
        let status = (rest[0] - b'0') as u16 * 100 + (rest[1] - b'0') as u16 * 10 + (rest[2] - b'0') as u16;
        let reason = match rest.get(3) {
            None => Vec::new(),
            Some(b' ') => rest[4..].to_vec(),
            Some(_) => return Err(refused("HPE_INVALID_STATUS", "Invalid response status")),
        };
        let mut headers = Vec::new();
        loop {
            let (line, crlf) = self.line().await?;
            if line.is_empty() {
                break;
            }
            let Some(colon) = line.iter().position(|b| *b == b':') else {
                return Err(refused("HPE_INVALID_HEADER_TOKEN", "Invalid header token"));
            };
            let name = &line[..colon];
            if name.is_empty() || !name.iter().all(|b| is_token(*b)) {
                return Err(refused("HPE_INVALID_HEADER_TOKEN", "Invalid header token"));
            }
            if !crlf {
                return Err(refused("HPE_INVALID_HEADER_TOKEN", "Invalid header value char"));
            }
            let value = line[colon + 1..].trim_ascii();
            if value.iter().any(|b| *b == b'\r' || *b == 0) {
                return Err(refused("HPE_INVALID_HEADER_TOKEN", "Invalid header value char"));
            }
            headers.push((name.to_vec(), value.to_vec()));
        }
        Ok(Head { major, minor, status, reason, headers })
    }

    /// How the body after `head` is delimited, for a request of `method`.
    pub fn framing(head: &Head, method: &str) -> Result<Framing, ReadError> {
        if method == "HEAD" || head.status < 200 || head.status == 204 || head.status == 304 {
            return Ok(Framing::None);
        }
        let mut length: Option<u64> = None;
        for value in head.values("content-length") {
            if value.is_empty() || !value.iter().all(u8::is_ascii_digit) {
                return Err(refused("HPE_INVALID_CONTENT_LENGTH", "Invalid character in Content-Length"));
            }
            if length.is_some() {
                return Err(refused("HPE_UNEXPECTED_CONTENT_LENGTH", "Duplicate Content-Length"));
            }
            length = Some(std::str::from_utf8(value).unwrap_or("0").parse().unwrap_or(u64::MAX));
        }
        let chunked = head
            .values("transfer-encoding")
            .last()
            .is_some_and(|v| v.split(|b| *b == b',').next_back().is_some_and(|t| t.trim_ascii().eq_ignore_ascii_case(b"chunked")));
        Ok(if chunked {
            Framing::Chunked
        } else if let Some(n) = length {
            Framing::Length(n)
        } else {
            Framing::Close
        })
    }

    /// The body's next piece as it comes off the wire, None at its end. `left` is the state of the framing
    /// (bytes left of a length or of the current chunk).
    pub async fn piece(&mut self, framing: Framing, state: &mut BodyState) -> Result<Option<Vec<u8>>, BodyError> {
        if state.done {
            return Ok(None);
        }
        match framing {
            Framing::None => {
                state.done = true;
                Ok(None)
            }
            Framing::Length(n) => {
                if state.read >= n {
                    state.done = true;
                    return Ok(None);
                }
                if self.buf.is_empty() && !self.fill().await.map_err(BodyError::Io)? {
                    return Err(BodyError::LengthMismatch);
                }
                let take = (n - state.read).min(self.buf.len() as u64) as usize;
                state.read += take as u64;
                if state.read >= n {
                    state.done = true;
                }
                Ok(Some(self.buf.drain(..take).collect()))
            }
            Framing::Close => {
                if self.buf.is_empty() && !self.fill().await.map_err(BodyError::Io)? {
                    state.done = true;
                    return Ok(None);
                }
                Ok(Some(std::mem::take(&mut self.buf)))
            }
            Framing::Chunked => loop {
                if state.chunk_left > 0 {
                    if self.buf.is_empty() && !self.fill().await.map_err(BodyError::Io)? {
                        return Err(BodyError::Closed);
                    }
                    let take = state.chunk_left.min(self.buf.len() as u64) as usize;
                    state.chunk_left -= take as u64;
                    return Ok(Some(self.buf.drain(..take).collect()));
                }
                if state.after_chunk {
                    let (line, _) = self.line().await.map_err(BodyError::from_read)?;
                    if !line.is_empty() {
                        return Err(BodyError::Refused(Refused { code: "HPE_STRICT", reason: "Expected LF after chunk data" }));
                    }
                    state.after_chunk = false;
                }
                let (line, _) = self.line().await.map_err(BodyError::from_read)?;
                let digits: Vec<u8> = line.iter().take_while(|b| b.is_ascii_hexdigit()).copied().collect();
                let after = &line[digits.len()..];
                if digits.is_empty() || !(after.is_empty() || after[0] == b';' || after[0] == b' ' || after[0] == b'\t') {
                    return Err(BodyError::Refused(Refused { code: "HPE_INVALID_CHUNK_SIZE", reason: "Invalid character in chunk size" }));
                }
                let size = u64::from_str_radix(std::str::from_utf8(&digits).unwrap_or("0"), 16).unwrap_or(u64::MAX);
                if size == 0 {
                    // Trailers, up to an empty line.
                    loop {
                        let (line, _) = self.line().await.map_err(BodyError::from_read)?;
                        if line.is_empty() {
                            break;
                        }
                    }
                    state.done = true;
                    return Ok(None);
                }
                state.chunk_left = size;
                state.after_chunk = true;
            },
        }
    }
}

#[derive(Debug, Default, Clone)]
pub struct BodyState {
    pub read: u64,
    pub chunk_left: u64,
    pub after_chunk: bool,
    pub done: bool,
}

/// Why a body could not be read to its end.
#[derive(Debug)]
pub enum BodyError {
    /// The connection ended before `content-length` bytes.
    LengthMismatch,
    /// The connection ended inside a chunked body.
    Closed,
    Refused(Refused),
    Io(io::Error),
}

impl BodyError {
    fn from_read(err: ReadError) -> Self {
        match err {
            ReadError::Refused(r) => BodyError::Refused(r),
            ReadError::Closed => BodyError::Closed,
            ReadError::Io(e) => BodyError::Io(e),
        }
    }
}
