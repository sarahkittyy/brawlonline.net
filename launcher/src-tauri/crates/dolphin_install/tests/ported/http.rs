//! The tests' local HTTP server (pplus_release.test.ts's `http.createServer`): it stands in for
//! GitHub's release download on 127.0.0.1, answers `Range: bytes=N-`, and can drop a connection
//! after some bytes.
#![allow(dead_code)]

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

#[derive(Default)]
pub struct State {
    pub served: HashMap<String, Vec<u8>>,
    pub requests: Vec<String>,
    /// Each request's Range header ("" without one).
    pub ranges: Vec<String>,
    /// Like a server without range support: always the whole file.
    pub ignore_range: bool,
    /// The next responses send this many bytes of the body and then drop the connection.
    pub break_off_after: VecDeque<usize>,
}

pub struct Server {
    pub base_url: String,
    pub state: Arc<Mutex<State>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Server {
    /// Starts it on a free port, or `None` where this PC refuses connections to itself (then the
    /// test has nothing to run).
    pub async fn start() -> Option<Server> {
        let listener = TcpListener::bind("127.0.0.1:0").await.ok()?;
        let address = listener.local_addr().ok()?;
        let probe = tokio::time::timeout(Duration::from_secs(3), TcpStream::connect(address)).await;
        if !matches!(probe, Ok(Ok(_))) {
            eprintln!("SKIPPED: no connection to 127.0.0.1 can be made here");
            return None;
        }
        let _ = listener.accept().await;
        let state: Arc<Mutex<State>> = Arc::default();
        let shared = state.clone();
        let task = tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                tokio::spawn(connection(socket, shared.clone()));
            }
        });
        Some(Server { base_url: format!("http://{address}"), state, task })
    }

    pub fn requests(&self) -> Vec<String> {
        self.state.lock().unwrap().requests.clone()
    }

    pub fn ranges(&self) -> Vec<String> {
        self.state.lock().unwrap().ranges.clone()
    }

    pub fn clear(&self) {
        let mut state = self.state.lock().unwrap();
        state.requests.clear();
        state.ranges.clear();
    }
}

async fn connection(mut socket: TcpStream, state: Arc<Mutex<State>>) {
    let mut pending: Vec<u8> = Vec::new();
    loop {
        // One request's head.
        let head_end = loop {
            if let Some(at) = pending.windows(4).position(|w| w == b"\r\n\r\n") {
                break at + 4;
            }
            let mut buffer = [0u8; 4096];
            match socket.read(&mut buffer).await {
                Ok(0) | Err(_) => return,
                Ok(n) => pending.extend_from_slice(&buffer[..n]),
            }
        };
        let head = String::from_utf8_lossy(&pending[..head_end]).into_owned();
        pending.drain(..head_end);
        let mut lines = head.split("\r\n");
        let url = lines.next().and_then(|line| line.split(' ').nth(1)).unwrap_or("").to_owned();
        let range = lines
            .filter_map(|line| line.split_once(':'))
            .find(|(name, _)| name.eq_ignore_ascii_case("range"))
            .map_or(String::new(), |(_, value)| value.trim().to_owned());
        // What to answer.
        let (head, part, cut) = {
            let mut state = state.lock().unwrap();
            state.requests.push(url.clone());
            state.ranges.push(range.clone());
            match state.served.get(&url).cloned() {
                None => ("HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\n\r\n".to_owned(), b"not found".to_vec(), None),
                Some(body) => {
                    // /^bytes=(\d+)-$/
                    let from = range
                        .strip_prefix("bytes=")
                        .and_then(|rest| rest.strip_suffix('-'))
                        .filter(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
                        .and_then(|digits| digits.parse::<usize>().ok())
                        .filter(|_| !state.ignore_range);
                    match from {
                        Some(from) if from >= body.len() => {
                            (format!("HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{}\r\nContent-Length: 0\r\n\r\n", body.len()), Vec::new(), None)
                        }
                        Some(from) => {
                            let part = body[from..].to_vec();
                            let head = format!(
                                "HTTP/1.1 206 Partial Content\r\nContent-Type: application/zip\r\nContent-Length: {}\r\nContent-Range: bytes {from}-{}/{}\r\n\r\n",
                                part.len(),
                                body.len() - 1,
                                body.len()
                            );
                            (head, part, state.break_off_after.pop_front())
                        }
                        None => (
                            format!("HTTP/1.1 200 OK\r\nContent-Type: application/zip\r\nContent-Length: {}\r\n\r\n", body.len()),
                            body,
                            state.break_off_after.pop_front(),
                        ),
                    }
                }
            }
        };
        if socket.write_all(head.as_bytes()).await.is_err() {
            return;
        }
        if let Some(cut) = cut {
            let _ = socket.write_all(&part[..cut.min(part.len())]).await;
            let _ = socket.flush().await;
            tokio::time::sleep(Duration::from_millis(20)).await;
            return;
        }
        if socket.write_all(&part).await.is_err() {
            return;
        }
    }
}
