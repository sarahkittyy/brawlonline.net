//! `undici::Fetch::with_socket_path` (undici's `connect: { socketPath }`): the request goes to the local socket with
//! the bytes it would have had over TCP, and a socket that is not there is `fetch failed`, cause `connect ENOENT`.

#![cfg(windows)]

use ppo_http::undici::{Fetch, HeadersInit, RequestInit};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::windows::named_pipe::ServerOptions;

#[tokio::test]
async fn a_request_over_a_named_pipe() {
    let pipe = format!(r"\\.\pipe\ppo-http-socket-path-{}", std::process::id());
    let mut server = ServerOptions::new().first_pipe_instance(true).create(&pipe).unwrap();
    let serving = tokio::spawn(async move {
        server.connect().await.unwrap();
        let mut head = Vec::new();
        let mut piece = [0u8; 1024];
        while !head.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = server.read(&mut piece).await.unwrap();
            assert!(n > 0);
            head.extend_from_slice(&piece[..n]);
        }
        server.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok").await.unwrap();
        String::from_utf8(head).unwrap()
    });
    let fetch = Fetch::with_socket_path(pipe.clone());
    let init = RequestInit { headers: HeadersInit::List(vec![("User-Agent".into(), "x".into())]), ..RequestInit::default() };
    let mut response = fetch.fetch("http://127.0.0.1:23001/a?b", init).await.unwrap();
    assert_eq!((response.status, response.text().await.unwrap().as_str()), (200, "ok"));
    assert_eq!(
        serving.await.unwrap(),
        "GET /a?b HTTP/1.1\r\nhost: 127.0.0.1:23001\r\nconnection: keep-alive\r\nUser-Agent: x\r\naccept: */*\r\naccept-language: *\r\nsec-fetch-mode: cors\r\naccept-encoding: gzip, deflate\r\n\r\n"
    );

    let missing = format!(r"\\.\pipe\ppo-http-socket-path-none-{}", std::process::id());
    let err = Fetch::with_socket_path(missing.clone()).fetch("http://127.0.0.1:23001/", RequestInit::default()).await.err().unwrap();
    assert_eq!(err.message, "fetch failed");
    let cause = err.cause.unwrap();
    assert_eq!((cause.message.as_str(), cause.code_text()), (format!("connect ENOENT {missing}").as_str(), Some("ENOENT")));
}
