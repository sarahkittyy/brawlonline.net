//! How long a connection to a port nothing listens on takes to fail, against tests/golden/refused_connect.json
//! (made by refused_connect.golden.ts with the launcher's Node 20.19.1 and its Electron 34's `net` on Windows
//! 10.0.22631). Windows sends the SYN again after a refusal, about 2 s in all, unless the socket was told not to;
//! libuv tells it so for a loopback address (`conn::libuv_tcp_connect`), Chromium does not. So Node's fetch and
//! http fail at once (0.3-17 ms) at 127.0.0.0/8, ::1 and 0.0.0.0, and after 2 s at an IPv4-mapped 127.0.0.1;
//! Electron's `net` after about 2 s (its first request: the later ones share Chromium's pending connect jobs).
//!
//! A handful of connections only (thousands to closed ports hold this PC's loopback up), and a case is run again
//! only when a connection to a listener of the test's own did not get through around it (PORTING.md).
#![cfg(windows)]

mod common;

use common::describe;
use ppo_http::conn::libuv;
use ppo_http::electron_net::{Api, NetCall, NetSession};
use ppo_http::node_http::{Agent, NodeHttp, Options};
use ppo_http::undici::{Fetch, RequestInit};
use ppo_http::Trust;
use serde_json::Value;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::time::{Duration, Instant};

fn golden() -> Value {
    serde_json::from_str(include_str!("golden/refused_connect.json")).expect("refused_connect.json")
}

/// The golden's tries of `api` at `target`.
fn tries<'a>(golden: &'a Value, list: &str, api: &str, target: &str) -> &'a Vec<Value> {
    golden[list]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["api"] == api && c["target"] == target)
        .unwrap_or_else(|| panic!("{api} {target} in the golden"))["tries"]
        .as_array()
        .unwrap()
}

fn ms(t: &Value) -> f64 {
    t["ms"].as_f64().unwrap()
}

/// A port nothing listens on: a listener's, closed.
fn closed_port(host: &str) -> u16 {
    let listener = TcpListener::bind((host, 0)).unwrap();
    listener.local_addr().unwrap().port()
}

#[test]
fn libuvs_rules_of_its_connect_on_windows() {
    let at = |text: &str| -> SocketAddr { text.parse().unwrap() };
    for (address, loopback) in [
        ("127.0.0.1:1", true),
        ("127.0.0.2:1", true),
        ("127.255.255.254:1", true),
        ("128.0.0.1:1", false),
        ("126.255.255.255:1", false),
        ("192.168.0.2:1", false),
        ("[::1]:1", true),
        ("[::ffff:127.0.0.1]:1", false),
        ("[::2]:1", false),
        ("[1::1]:1", false),
        ("[fe80::1]:1", false),
    ] {
        assert_eq!(libuv::is_loopback(&at(address)), loopback, "{address}");
    }
    assert_eq!(libuv::convert_to_localhost_if_unspecified(at("0.0.0.0:7")), at("127.0.0.1:7"));
    assert_eq!(libuv::convert_to_localhost_if_unspecified(at("[::]:7")), at("[::1]:7"));
    assert_eq!(libuv::convert_to_localhost_if_unspecified(at("10.0.0.1:7")), at("10.0.0.1:7"));
    for (version, supported) in [((6, 3, 9600), false), ((10, 0, 16298), false), ((10, 0, 16299), true), ((10, 0, 22631), true), ((10, 1, 0), true), ((11, 0, 0), true)] {
        assert_eq!(libuv::version_supports_fast_loopback_fail(version.0, version.1, version.2), supported, "{version:?}");
    }
    // The golden machine is one of them, and its Node's net.connect agrees with the rules address by address.
    let golden = golden();
    assert!(libuv::is_fast_loopback_fail_supported());
    for (target, address) in [
        ("127.0.0.1", "127.0.0.1:1"),
        ("127.0.0.2", "127.0.0.2:1"),
        ("127.255.255.254", "127.255.255.254:1"),
        ("::1", "[::1]:1"),
        ("0.0.0.0", "0.0.0.0:1"),
        ("::ffff:127.0.0.1", "[::ffff:127.0.0.1]:1"),
    ] {
        let fast = tries(&golden, "nodeTries", "net.connect", target).iter().all(|t| ms(t) < 100.0);
        assert_eq!(libuv::is_loopback(&libuv::convert_to_localhost_if_unspecified(at(address))), fast, "{target}");
    }
}

/// Whether a connection to a listener of the test's own gets through within half a second.
fn gets_through(listener: &TcpListener) -> bool {
    TcpStream::connect_timeout(&listener.local_addr().unwrap(), Duration::from_millis(500)).is_ok()
}

/// One run of every case: what differs from the golden, each said.
async fn one_run() -> Vec<String> {
    let golden = golden();
    let mut differ = Vec::new();
    let v4 = closed_port("127.0.0.1");
    let v6 = closed_port("::1");
    let url = |target: &str| match target {
        "::1" => format!("http://[::1]:{v6}/"),
        "::ffff:127.0.0.1" => format!("http://[::ffff:127.0.0.1]:{v4}/"),
        other => format!("http://{other}:{v4}/"),
    };
    let unmasked = |text: &str| text.replace("<v4>", &v4.to_string()).replace("<v6>", &v6.to_string());
    // Node's fetch (undici) and http.get: the time is Node's own, give or take what a caller could notice.
    let fetch = Fetch::new(Trust::default());
    let http = NodeHttp::new(Trust::default());
    for target in ["127.0.0.1", "127.0.0.2", "::1", "0.0.0.0", "::ffff:127.0.0.1"] {
        for api in ["fetch", "http.get"] {
            let expected = tries(&golden, "nodeTries", api, target);
            for (i, theirs) in expected.iter().enumerate() {
                let began = Instant::now();
                let (error, message) = if api == "fetch" {
                    match fetch.fetch(&url(target), RequestInit::default()).await {
                        Ok(_) => ("answered".to_owned(), None),
                        Err(err) => {
                            let d = describe(&err);
                            (format!("{}: {}", d["message"].as_str().unwrap(), d["cause"]["code"].as_str().unwrap_or("")), d["cause"]["message"].as_str().map(str::to_owned))
                        }
                    }
                } else {
                    // (http.get(url) takes the URL's host, which writes ::ffff:127.0.0.1 as ::ffff:7f00:1)
                    let host = if target == "::ffff:127.0.0.1" { "::ffff:7f00:1".to_owned() } else { target.to_owned() };
                    let options = Options {
                        secure: false,
                        host,
                        port: Some(if target == "::1" { v6 } else { v4 }),
                        method: None,
                        path: "/".into(),
                        headers: Vec::new(),
                        agent: Agent::Global,
                        timeout: None,
                        body: None,
                        head_only: false,
                    };
                    match http.request(&options).await {
                        Ok(_) => ("answered".to_owned(), None),
                        Err(err) => {
                            let d = describe(&err);
                            (d["code"].as_str().unwrap_or("").to_owned(), Some(err.message.clone()))
                        }
                    }
                };
                let took = began.elapsed().as_secs_f64() * 1000.0;
                let what = format!("{api} {target} (try {})", i + 1);
                if error != theirs["error"].as_str().unwrap() {
                    differ.push(format!("{what}: {error} where Node had {}", theirs["error"]));
                }
                if message.as_deref() != theirs["message"].as_str().map(unmasked).as_deref() {
                    differ.push(format!("{what}: {message:?} where Node had {}", theirs["message"]));
                }
                let node = ms(theirs);
                if node < 100.0 {
                    // Node: 0.1 to 17 ms; the port before libuv's rule: 2 s.
                    if took > 250.0 {
                        differ.push(format!("{what}: {took:.1} ms where Node took {node} ms"));
                    }
                } else if !(node - 500.0..node + 1500.0).contains(&took) {
                    differ.push(format!("{what}: {took:.1} ms where Node took {node} ms"));
                }
            }
        }
    }
    // Electron's net: Chromium sends the SYN again (2.0-2.1 s for the first request).
    let net = NetSession::new("ua", "en-US", Trust::System { extra: Vec::new() });
    let theirs = &tries(&golden, "electronTries", "fetch", "127.0.0.1")[0];
    let began = Instant::now();
    let result = net.call(Api::Fetch, &url("127.0.0.1"), NetCall::default(), &mut Vec::new()).await;
    let took = began.elapsed().as_secs_f64() * 1000.0;
    match result {
        Err(err) if err.message == theirs["error"].as_str().unwrap() => {}
        Err(err) => differ.push(format!("net.fetch: {} where Electron had {}", err.message, theirs["error"])),
        Ok(_) => differ.push("net.fetch: answered".into()),
    }
    if !(ms(theirs) - 500.0..ms(theirs) + 1500.0).contains(&took) {
        differ.push(format!("net.fetch 127.0.0.1: {took:.1} ms where Electron took {} ms", ms(theirs)));
    }
    differ
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_connection_to_this_computer_fails_as_fast_as_in_the_original() {
    let own = TcpListener::bind("127.0.0.1:0").unwrap();
    std::thread::spawn({
        let own = own.try_clone().unwrap();
        move || {
            for connection in own.incoming() {
                drop(connection);
            }
        }
    });
    for run in 0..=3 {
        let before = gets_through(&own);
        let differ = one_run().await;
        if differ.is_empty() {
            return;
        }
        let after = gets_through(&own);
        if before && after || run == 3 {
            panic!("{} differ:\n{}", differ.len(), differ.join("\n"));
        }
        // (on stderr past the harness' capture: a passing run shows it too)
        use std::io::Write;
        let _ = writeln!(std::io::stderr(), "a connection to 127.0.0.1 did not get through around run {}, which differed: {differ:?}; running it again in 30 s", run + 1);
        tokio::time::sleep(Duration::from_secs(30)).await;
    }
}
