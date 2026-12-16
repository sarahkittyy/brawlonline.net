//! One HTTP/1.1 request written byte for byte and its answer read, over a plain TCP connection:
//! what `@xmcl/nat-api` sends a router through undici (the description) and Node's `http` (the
//! SOAP call). A router sees the request's bytes, so they are written here rather than left to an
//! HTTP library with its own header names and order.

use std::io;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    /// Names as the server wrote them.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    /// The first header of that name (any case).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str())
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}

struct Reading<'a> {
    stream: &'a mut TcpStream,
    buffer: Vec<u8>,
}

impl Reading<'_> {
    /// Reads more; false at the end of the stream.
    async fn more(&mut self) -> io::Result<bool> {
        let mut chunk = [0u8; 16 * 1024];
        let n = self.stream.read(&mut chunk).await?;
        self.buffer.extend_from_slice(&chunk[..n]);
        Ok(n > 0)
    }

    async fn line(&mut self) -> io::Result<String> {
        loop {
            if let Some(at) = self.buffer.iter().position(|b| *b == b'\n') {
                let mut line: Vec<u8> = self.buffer.drain(..=at).collect();
                line.pop();
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                return Ok(String::from_utf8_lossy(&line).into_owned());
            }
            if !self.more().await? {
                return Err(invalid("the connection closed inside the answer's head"));
            }
        }
    }

    async fn exactly(&mut self, n: usize) -> io::Result<Vec<u8>> {
        while self.buffer.len() < n {
            if !self.more().await? {
                return Err(invalid("the connection closed inside the answer's body"));
            }
        }
        Ok(self.buffer.drain(..n).collect())
    }
}

/// Reads one answer from `stream` (answers with a 1xx status before it are passed over).
/// `has_body`: false for the answer to a HEAD.
pub async fn read_response(stream: &mut TcpStream) -> io::Result<Response> {
    let mut reading = Reading { stream, buffer: Vec::new() };
    loop {
        let status_line = reading.line().await?;
        let mut parts = status_line.splitn(3, ' ');
        let version = parts.next().unwrap_or("");
        if !version.starts_with("HTTP/1.") {
            return Err(invalid("not an HTTP/1 answer"));
        }
        let status: u16 = parts.next().and_then(|s| s.parse().ok()).ok_or_else(|| invalid("no status code"))?;
        let mut headers = Vec::new();
        loop {
            let line = reading.line().await?;
            if line.is_empty() {
                break;
            }
            let (name, value) = line.split_once(':').ok_or_else(|| invalid("a header line without a colon"))?;
            headers.push((name.to_string(), value.trim_matches([' ', '\t']).to_string()));
        }
        if (100..200).contains(&status) && status != 101 {
            continue;
        }
        let find = |name: &str| headers.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str());
        let chunked = find("transfer-encoding").is_some_and(|v| v.to_ascii_lowercase().contains("chunked"));
        let body = if status == 204 || status == 304 {
            Vec::new()
        } else if chunked {
            let mut body = Vec::new();
            loop {
                let size_line = reading.line().await?;
                let size_text = size_line.split(';').next().unwrap_or("").trim();
                let size = usize::from_str_radix(size_text, 16).map_err(|_| invalid("a chunk without its size"))?;
                if size == 0 {
                    // The trailers, up to the empty line.
                    while !reading.line().await?.is_empty() {}
                    break;
                }
                body.extend(reading.exactly(size).await?);
                reading.line().await?;
            }
            body
        } else if let Some(length) = find("content-length") {
            let length: usize = length.trim().parse().map_err(|_| invalid("a content length that is no number"))?;
            reading.exactly(length).await?
        } else {
            while reading.more().await? {}
            std::mem::take(&mut reading.buffer)
        };
        return Ok(Response { status, headers, body });
    }
}

/// Connects to `host:port`, writes `request` and reads the answer. The connection is handed back
/// with the answer: the caller decides how long it stays open.
///
/// The connect is libuv's (undici and Node's http both connect through it): a refused connect to
/// this computer fails at once on Windows, as there, where a plain connect takes 2 s.
pub async fn exchange(host: &str, port: u16, request: &[u8]) -> io::Result<(Response, TcpStream)> {
    let mut stream = connect(host, port).await?;
    stream.write_all(request).await?;
    let response = read_response(&mut stream).await?;
    Ok((response, stream))
}

/// Each address of `host` in turn through libuv's connect; the last address's error if none connects.
async fn connect(host: &str, port: u16) -> io::Result<TcpStream> {
    let mut last = None;
    for address in tokio::net::lookup_host((host, port)).await? {
        match ppo_http::conn::libuv_tcp_connect(address).await {
            Ok(stream) => return Ok(stream),
            Err(err) => last = Some(err),
        }
    }
    Err(last.unwrap_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "could not resolve to any address")))
}
