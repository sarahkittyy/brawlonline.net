//! pack.test.ts: "httpRangeFetch", against a server on 127.0.0.1 through Node's fetch (reqwest).

use ppo_dolphin_games::abort::Controller;
use ppo_dolphin_games::pack::http_range_fetch;
use ppo_dolphin_games::GamesError;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

fn file() -> Vec<u8> {
    (0..64 * 1024usize).map(|i| ((i * 7) & 0xff) as u8).collect()
}

#[derive(Clone, Copy, PartialEq)]
enum Hang {
    Headers,
    Body,
}

async fn read_head(socket: &mut TcpStream) -> String {
    let mut head = Vec::new();
    let mut buf = [0u8; 4096];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = socket.read(&mut buf).await.unwrap_or(0);
        if n == 0 {
            break;
        }
        head.extend_from_slice(&buf[..n]);
    }
    String::from_utf8_lossy(&head).to_lowercase()
}

/// A server of FILE by byte ranges; `hang(n)` says how its n-th request (from 0) goes silent.
async fn serve(hang: impl Fn(usize) -> Option<Hang> + Send + Sync + 'static) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let count = Arc::new(AtomicUsize::new(0));
    let c = count.clone();
    let hang = Arc::new(hang);
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else { return };
            let c = c.clone();
            let hang = hang.clone();
            tokio::spawn(async move {
                let head = read_head(&mut socket).await;
                let how = hang(c.fetch_add(1, Ordering::SeqCst));
                if how == Some(Hang::Headers) {
                    tokio::time::sleep(Duration::from_secs(120)).await;
                    return;
                }
                let range = head.split("range: bytes=").nth(1).unwrap().split("\r\n").next().unwrap().to_owned();
                let (first, last) = range.split_once('-').unwrap();
                let (first, last): (usize, usize) = (first.parse().unwrap(), last.parse().unwrap());
                let f = file();
                let data = &f[first..=last];
                let top = format!("HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {first}-{last}/{}\r\nConnection: close\r\n\r\n", data.len(), f.len());
                socket.write_all(top.as_bytes()).await.unwrap();
                if how == Some(Hang::Body) {
                    socket.write_all(&data[..1000]).await.unwrap();
                    tokio::time::sleep(Duration::from_secs(120)).await;
                    return;
                }
                socket.write_all(data).await.unwrap();
                let _ = socket.shutdown().await;
            });
        }
    });
    (format!("http://127.0.0.1:{port}/card.pack.000"), count)
}

// Real sockets on 127.0.0.1: a loaded PC can take seconds to answer one.
#[tokio::test]
async fn asks_again_when_the_answer_stops_on_the_way_a_connection_that_died_under_it() {
    let (url, requests) = serve(|n| (n == 0).then_some(Hang::Body)).await;
    let data = http_range_fetch(None, None, 200)(url, 100, 40_099, None).await.unwrap();
    assert_eq!(data, file()[100..40_100]);
    assert_eq!(requests.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn asks_again_when_no_answer_comes() {
    let (url, requests) = serve(|n| (n == 0).then_some(Hang::Headers)).await;
    let data = http_range_fetch(None, None, 200)(url, 0, 999, None).await.unwrap();
    assert_eq!(data, file()[0..1000]);
    assert_eq!(requests.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn keeps_an_answer_that_is_slow_but_coming() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        read_head(&mut socket).await;
        socket.write_all(b"HTTP/1.1 206 Partial Content\r\nContent-Length: 4000\r\nConnection: close\r\n\r\n").await.unwrap();
        let f = file();
        for k in 0..4 {
            tokio::time::sleep(Duration::from_millis(120)).await;
            socket.write_all(&f[k * 1000..(k + 1) * 1000]).await.unwrap();
        }
        let _ = socket.shutdown().await;
    });
    // 480 ms in all, never 200 ms without a byte.
    let data = http_range_fetch(None, None, 200)(format!("http://127.0.0.1:{port}/x"), 0, 3999, None).await.unwrap();
    assert_eq!(data, file()[0..4000]);
}

#[tokio::test]
async fn stops_at_once_on_a_cancel_a_stalled_request_too() {
    let (url, _) = serve(|_| Some(Hang::Body)).await;
    let abort = Controller::new();
    let signal = abort.signal();
    let run = http_range_fetch(None, None, 60_000)(url, 0, 9999, Some(signal));
    let a = abort.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        a.abort(Some(GamesError::error("cancelled")));
    });
    let err = tokio::time::timeout(Duration::from_secs(60), run).await.expect("stopped").unwrap_err();
    assert!(err.message.contains("cancelled"), "{err}");
}
