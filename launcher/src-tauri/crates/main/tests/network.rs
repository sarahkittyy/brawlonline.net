//! The network check against tests/golden/network.json (recorded from the network check and the
//! packages it follows), and against stand-ins on this PC for the STUN servers and the router.
//! Nothing here leaves the PC.

mod common;

use futures::future::BoxFuture;
use ppo_common::testing::loopback;
use ppo_common::types::{NatType, PortMapping, Presence};
use ppo_core::Platform;
use ppo_main::net::default_gateway::{v4_default_gateway, GatewayError, Spawner};
use ppo_main::net::nat_api::{self, NatTargets, PmpAnswer, PmpClient, UpnpClient};
use ppo_main::net::stun;
use ppo_main::network_diagnostics::{get_network_diagnostics, NetworkEnv};
use ppo_main::network_report::{network_report_text, NetworkDiagnostics, PartialNetworkDiagnostics};
use ppo_main::traceroute::{trace_commands, tracepath, traceroute, tracert, Hops};
use serde_json::Value;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, UdpSocket};

fn unhex(hex: &str) -> Vec<u8> {
    (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap()).collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn golden_hop_lines() {
    let golden = common::golden("network");
    let lines = golden["traceroute"]["lines"].as_array().unwrap();
    assert!(lines.len() > 400);
    for case in lines {
        let line = case[0].as_str().unwrap();
        for (index, trace) in [traceroute(), tracert(), tracepath()].iter().enumerate() {
            assert_eq!((trace.hop_of)(line), case[index + 1].as_f64(), "{} on {line:?}", trace.command);
        }
    }
}

#[test]
fn golden_trace_programs() {
    let golden = common::golden("network");
    for (trace, expected) in [traceroute(), tracert(), tracepath()].iter().zip(golden["traceroute"]["args"].as_array().unwrap()) {
        assert_eq!(trace.command, expected["command"].as_str().unwrap());
        ppo_common::assert_json_eq!(serde_json::json!((trace.args)("203.0.113.7")), expected["args"]);
    }
    for (name, platform) in [("linux", Platform::Linux), ("darwin", Platform::Mac), ("win32", Platform::Windows)] {
        let commands: Vec<String> = trace_commands(platform).into_iter().map(|t| t.command).collect();
        ppo_common::assert_json_eq!(serde_json::json!(commands), golden["traceroute"]["commands"][name]);
    }
    for case in golden["traceroute"]["isIp"].as_array().unwrap() {
        let address = case[0].as_str().unwrap();
        assert_eq!(u64::from(ppo_main::node_net::is_ip(address)), case[1].as_u64().unwrap(), "{address:?}");
    }
}

fn presence(value: &Value) -> Option<Presence> {
    value.as_str().map(|_| serde_json::from_value(value.clone()).unwrap())
}

#[test]
fn golden_report_text() {
    let golden = common::golden("network");
    let cases = golden["report"].as_array().unwrap();
    assert!(cases.len() > 300);
    for case in cases {
        let d = &case["diagnostics"];
        let diagnostics = d.as_object().map(|_| PartialNetworkDiagnostics {
            address: d["address"].as_str().map(String::from),
            cgnat: presence(&d["cgnat"]),
            nat_type: d["natType"].as_str().map(|_| serde_json::from_value::<NatType>(d["natType"].clone()).unwrap()),
            port_mapping: d["portMapping"].as_object().map(|_| PortMapping {
                upnp: presence(&d["portMapping"]["upnp"]).unwrap(),
                natpmp: presence(&d["portMapping"]["natpmp"]).unwrap(),
            }),
        });
        assert_eq!(network_report_text(diagnostics.as_ref(), case["error"].as_str()), case["text"].as_str().unwrap(), "{case}");
    }
}

#[test]
fn golden_stun_messages() {
    let golden = common::golden("network");
    let request = &golden["stun"]["request"];
    let transaction: [u8; 12] = unhex(request["transaction"].as_str().unwrap()).try_into().unwrap();
    assert_eq!(hex(&stun::encode_request(stun::BINDING_REQUEST, &transaction)), request["bytes"].as_str().unwrap());
    let cases = golden["stun"]["decode"].as_array().unwrap();
    assert!(cases.len() > 300);
    let mut decoded = 0;
    for case in cases {
        let bytes = unhex(case["hex"].as_str().unwrap());
        match stun::decode(&bytes) {
            Err(_) => assert_eq!(case["error"], true, "{case}"),
            Ok(message) => {
                decoded += 1;
                assert!(case["error"].is_null(), "decoded what the package rejects: {case}");
                assert_eq!(u64::from(message.message_type), case["type"].as_u64().unwrap(), "{case}");
                assert_eq!(hex(&message.transaction_id), case["transaction"].as_str().unwrap(), "{case}");
                let xor = match message.get_xor_address() {
                    None => Value::Null,
                    Some(a) => serde_json::json!({ "port": a.port, "family": a.family, "address": a.address }),
                };
                ppo_common::assert_json_eq!(xor, case["xor"], "{case}");
            }
        }
    }
    assert!(decoded > 100);
}

/// The golden file's calls, given back in order to the network check, which has to make the same ones.
struct Replay {
    calls: Mutex<std::collections::VecDeque<Value>>,
}

impl Spawner for Replay {
    fn spawn(&self, cmds: Vec<String>, input: Option<String>) -> BoxFuture<'_, Result<String, GatewayError>> {
        Box::pin(async move {
            let call = self.calls.lock().unwrap().pop_front().unwrap_or_else(|| panic!("a call the package does not make: {cmds:?}"));
            ppo_common::assert_json_eq!(serde_json::json!(cmds), call["cmds"]);
            ppo_common::assert_json_eq!(serde_json::json!(input), call["input"], "{cmds:?}");
            match call["output"].as_str() {
                Some(output) => Ok(output.to_string()),
                None => Err(GatewayError("Error while parsing node command".into())),
            }
        })
    }
}

#[tokio::test]
async fn golden_default_gateway() {
    let golden = common::golden("network");
    let cases = golden["gateway"].as_array().unwrap();
    assert!(cases.len() > 90);
    for case in cases {
        let platform = match case["platform"].as_str().unwrap() {
            "win32" => Platform::Windows,
            "linux" => Platform::Linux,
            _ => Platform::Mac,
        };
        let replay = Replay { calls: Mutex::new(case["calls"].as_array().unwrap().iter().cloned().collect()) };
        let result = v4_default_gateway(platform, &replay).await;
        match &result {
            Err(_) => assert_eq!(case["error"], true, "{result:?} for {case}"),
            Ok(gateway) => {
                assert!(case["error"].is_null(), "{result:?} for {case}");
                assert_eq!(gateway.is_some(), case["has"].as_bool().unwrap(), "{case}");
                ppo_common::assert_json_eq!(gateway.clone().unwrap_or(Value::Null), case["gateway"], "{case}");
            }
        }
        assert!(replay.calls.lock().unwrap().is_empty(), "fewer calls than the package makes: {case}");
    }
}

#[test]
fn golden_nat_pmp() {
    let golden = common::golden("network");
    let request = &golden["pmp"]["request"];
    ppo_common::assert_json_eq!(request["options"], serde_json::json!({ "type": "udp4", "reuseAddr": true }));
    assert_eq!(request["bound"]["port"], nat_api::PMP_CLIENT_PORT);
    assert_eq!(request["sent"][0]["hex"], hex(&nat_api::PMP_EXTERNAL_IP_REQUEST));
    assert_eq!(request["sent"][0]["port"], nat_api::PMP_SERVER_PORT);
    let cases = golden["pmp"]["answers"].as_array().unwrap();
    assert!(cases.len() > 90);
    for case in cases {
        let expected = match nat_api::pmp_answer(&unhex(case["hex"].as_str().unwrap())) {
            PmpAnswer::Resolved(ip) => format!("resolved {}", Ipv4Addr::from(ip)),
            PmpAnswer::Rejected => "rejected".to_string(),
            PmpAnswer::Unanswered => "pending".to_string(),
        };
        assert_eq!(expected, case["outcome"].as_str().unwrap(), "{case}");
    }
}

/// Whether a router case's run that did not get its answer is run again: when a connection of this
/// computer to itself did not get through while it ran (ppo_common::testing::loopback's watcher), or
/// fewer requests reached the router than the case's record has. Connections of the PC these tests are
/// developed on to itself stop getting through for minutes at a time (the recording's own
/// connections met the same). Says why, and waits until connections get through.
async fn again(what: &str, began: std::time::Instant, arrived: usize, want: usize, again: usize) -> bool {
    if again >= loopback::AGAIN {
        return false;
    }
    let held = tokio::task::spawn_blocking(move || loopback::held_up_since(began)).await.unwrap();
    let reason = if held {
        format!("a connection of this computer to itself did not get through while it ran ({arrived} of {want} requests arrived)")
    } else if arrived < want {
        format!("{arrived} of {want} requests reached the router (a connection that was not made)")
    } else {
        return false;
    };
    loopback::say(&format!("{what}: no answer from the router, {reason}; running it again once connections get through ({} of {})", again + 1, loopback::AGAIN));
    tokio::task::spawn_blocking(|| loopback::wait_until_through(loopback::WAIT)).await.unwrap();
    true
}

/// A router on 127.0.0.1 that answers the description and the SOAP call with the case's texts,
/// and writes down what it was asked.
async fn router(get: Option<String>, post: Option<String>) -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = loop {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        // (The texts have a placeholder as long as a port of five digits.)
        if listener.local_addr().unwrap().port() >= 10000 {
            break listener;
        }
    };
    let port = listener.local_addr().unwrap().port();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let seen = requests.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else { return };
            let (get, post, seen) = (get.clone(), post.clone(), seen.clone());
            tokio::spawn(async move {
                let mut data: Vec<u8> = Vec::new();
                let mut buffer = [0u8; 4096];
                loop {
                    let request = loop {
                        if let Some(end) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                            let head = String::from_utf8_lossy(&data[..end + 4]).to_lowercase();
                            let length: usize = head
                                .split("\r\n")
                                .find_map(|line| line.strip_prefix("content-length: "))
                                .map_or(0, |n| n.parse().unwrap());
                            if data.len() >= end + 4 + length {
                                break data.drain(..end + 4 + length).collect::<Vec<u8>>();
                            }
                        }
                        match stream.read(&mut buffer).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => data.extend_from_slice(&buffer[..n]),
                        }
                    };
                    let text: String = request.iter().map(|b| *b as char).collect();
                    seen.lock().unwrap().push(text.replace(&port.to_string(), "%PRT%"));
                    let is_get = text.starts_with("GET");
                    let Some(reply) = (if is_get { get.clone() } else { post.clone() }) else { return };
                    let reply = reply.replace("%PRT%", &port.to_string());
                    let _ = stream.write_all(reply.as_bytes()).await;
                    if !is_get || reply.to_lowercase().contains("connection: close") {
                        let _ = stream.shutdown().await;
                        return;
                    }
                }
            });
        }
    });
    (port, requests)
}

/// The UDP side of the router: answers the first search with `answers`. Returns where it listens
/// and, later, the search it got.
async fn ssdp(answers: Vec<String>) -> (SocketAddr, tokio::task::JoinHandle<Vec<u8>>) {
    let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let address = socket.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let mut buffer = [0u8; 2048];
        let (size, from) = socket.recv_from(&mut buffer).await.unwrap();
        for answer in answers {
            socket.send_to(answer.as_bytes(), from).await.unwrap();
        }
        buffer[..size].to_vec()
    });
    (address, task)
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
async fn golden_upnp() {
    let golden = common::golden("network");
    let cases = golden["upnp"].as_array().unwrap();
    assert!(cases.len() > 80);
    // The search as the package sends it: from the PC's one address that is not internal, to the multicast address.
    let search = &cases[0]["searches"];
    assert_eq!(search.as_array().unwrap().len(), 1);
    ppo_common::assert_json_eq!(search[0]["bound"], serde_json::json!({ "port": 0, "address": "192.0.2.10" }));
    let real = NatTargets::default();
    ppo_common::assert_json_eq!(search[0]["sent"], serde_json::json!([{ "hex": hex(&nat_api::search_query(real.ssdp, nat_api::GATEWAY_DEVICE)), "port": 1900, "address": "239.255.255.250" }]));

    let run = |case: &Value| {
        let case = case.clone();
        async move {
            let name = case["name"].as_str().unwrap();
            let expected = case["outcome"].as_str().unwrap();
            let text = |key: &str| case[key].as_str().map(String::from);
            // (An answer that did not come is asked for again when a connection did not get through: see `again`.)
            let mut tries = 0;
            let (outcome, requests) = loop {
                let began = loopback::start();
                let (port, requests) = router(text("get"), text("post")).await;
                let answers = case["ssdp"].as_array().unwrap().iter().map(|a| a.as_str().unwrap().replace("%PRT%", &port.to_string())).collect();
                let (ssdp_address, searched) = ssdp(answers).await;
                let targets = NatTargets { ssdp: ssdp_address, ..NatTargets::default() };
                let client = UpnpClient::create(&[Ipv4Addr::LOCALHOST], targets.clone()).await;
                // (Longer than the recording waited: a name with an IPv6 address that nothing
                // listens on takes Windows 2 s to give up on.)
                let outcome = match tokio::time::timeout(Duration::from_millis(6000), client.external_ip()).await {
                    Err(_) => "pending".to_string(),
                    Ok(Ok(())) => "resolved".to_string(),
                    Ok(Err(err)) => format!("rejected: {}", err.0),
                };
                assert_eq!(searched.await.unwrap(), nat_api::search_query(ssdp_address, nat_api::GATEWAY_DEVICE));
                let arrived = requests.lock().unwrap().len();
                let want = case["requests"].as_array().map_or(0, Vec::len);
                if outcome.split(':').next() != expected.split(':').next() && again(name, began, arrived, want, tries).await {
                    tries += 1;
                    continue;
                }
                break (outcome, requests);
            };
            // Which of the three it is, and the package's own messages; an error's text from
            // inside Node (a TypeError, a refused protocol) is Node's.
            assert_eq!(outcome.split(':').next(), expected.split(':').next(), "{name}: {outcome}");
            if !expected.contains("Cannot read properties") {
                assert_eq!(outcome, expected, "{name}");
            }
            ppo_common::assert_json_eq!(serde_json::json!(*requests.lock().unwrap()), case["requests"], "{name}");
        }
    };
    for batch in cases.chunks(16) {
        futures::future::join_all(batch.iter().map(run)).await;
    }
}

#[tokio::test]
async fn nat_pmp_asks_the_gateway_and_reads_its_first_answer() {
    let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let targets = NatTargets { pmp_client_port: 0, pmp_server_port: server.local_addr().unwrap().port(), ..NatTargets::default() };
    let client = PmpClient::create(&targets).await.unwrap();
    let answering = tokio::spawn(async move {
        let mut buffer = [0u8; 64];
        let (size, from) = server.recv_from(&mut buffer).await.unwrap();
        server.send_to(&unhex("00800000000012346d374f83"), from).await.unwrap();
        buffer[..size].to_vec()
    });
    assert_eq!(client.external_ip(Ipv4Addr::LOCALHOST).await.unwrap(), [109, 55, 79, 131]);
    assert_eq!(answering.await.unwrap(), [0, 0]);
}

/// A STUN server on `address` that tells every asker it is seen as `seen`.
async fn stun_server(address: &str, seen: (Ipv4Addr, u16)) -> u16 {
    let socket = UdpSocket::bind((address, 0)).await.unwrap();
    let port = socket.local_addr().unwrap().port();
    tokio::spawn(async move {
        let mut buffer = [0u8; 256];
        loop {
            let Ok((size, from)) = socket.recv_from(&mut buffer).await else { return };
            assert_eq!(size, 20);
            assert_eq!(&buffer[..8], [0, 1, 0, 0, 0x21, 0x12, 0xa4, 0x42]);
            let mut answer = vec![1, 1, 0, 12, 0x21, 0x12, 0xa4, 0x42];
            answer.extend_from_slice(&buffer[8..20]);
            answer.extend_from_slice(&[0, 0x20, 0, 8, 0, 1]);
            answer.extend_from_slice(&(seen.1 ^ 0x2112).to_be_bytes());
            answer.extend_from_slice(&(u32::from(seen.0) ^ 0x2112_a442).to_be_bytes());
            let _ = socket.send_to(&answer, from).await;
        }
    });
    port
}

struct WindowsGateway(&'static str);

impl Spawner for WindowsGateway {
    fn spawn(&self, cmds: Vec<String>, _input: Option<String>) -> BoxFuture<'_, Result<String, GatewayError>> {
        Box::pin(async move {
            Ok(if cmds[3].starts_with("Get-NetRoute") {
                format!(r#"{{"ifIndex":12,"NextHop":"{}","InterfaceMetric":25}}"#, self.0)
            } else {
                r#"{"ifIndex":12,"IPAddress":"127.0.0.1","InterfaceAlias":"Ethernet","AddressFamily":2,"PrefixLength":24,"AddressState":4}"#.to_string()
            })
        })
    }
}

struct NoGateway;

impl Spawner for NoGateway {
    fn spawn(&self, _cmds: Vec<String>, _input: Option<String>) -> BoxFuture<'_, Result<String, GatewayError>> {
        Box::pin(async { Err(GatewayError("Error while parsing node command".into())) })
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_check_finds_a_normal_nat_a_router_with_upnp_and_nat_pmp_and_no_nat_above_it() {
    let golden = common::golden("network");
    let case = &golden["upnp"][0];
    // (Asked again when the router's answer did not come and a connection did not get through: see `again`.)
    let mut tries = 0;
    let (result, expected, found, traced, requests) = loop {
        let began = loopback::start();
        let seen = (Ipv4Addr::new(109, 55, 79, 131), 12113);
        // Two servers at two addresses (macOS has only 127.0.0.1: there the names stand for the two).
        let second = if cfg!(target_os = "macos") { "127.0.0.1" } else { "127.0.0.2" };
        let stun1 = stun_server("127.0.0.1", seen).await;
        let stun2 = stun_server(second, seen).await;
        let (port, requests) = router(case["get"].as_str().map(String::from), case["post"].as_str().map(String::from)).await;
        let (ssdp_address, _searched) = ssdp(vec![case["ssdp"][0].as_str().unwrap().replace("%PRT%", &port.to_string())]).await;
        let pmp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let pmp_port = pmp.local_addr().unwrap().port();
        tokio::spawn(async move {
            let mut buffer = [0u8; 64];
            let (_, from) = pmp.recv_from(&mut buffer).await.unwrap();
            pmp.send_to(&unhex("00800000000012346d374f83"), from).await.unwrap();
        });
        let traced = Arc::new(Mutex::new(Vec::new()));
        let traced_by = traced.clone();
        let env = NetworkEnv {
            matchmaking: ("mm.test".to_string(), 1),
            stun_servers: [("stun-a.test".to_string(), stun1), ("stun-b.test".to_string(), stun2)],
            lookup: Arc::new(move |host| {
                Box::pin(async move { Ok(if host == "stun-a.test" { Ipv4Addr::LOCALHOST } else { second.parse().unwrap() }) })
            }),
            nat_targets: NatTargets { ssdp: ssdp_address, pmp_client_port: 0, pmp_server_port: pmp_port },
            platform: Platform::Windows,
            spawner: Arc::new(WindowsGateway("127.0.0.1")),
            addresses: Arc::new(|| vec![Ipv4Addr::LOCALHOST]),
            count_hops: Arc::new(move |address| {
                traced_by.lock().unwrap().push(address);
                Box::pin(async { Ok(Hops { hops: 1, finished: true }) })
            }),
        };
        let found = Arc::new(Mutex::new(PartialNetworkDiagnostics::default()));
        let result = get_network_diagnostics(&env, found.clone()).await;
        let expected = NetworkDiagnostics {
            address: "109.55.79.131".into(),
            cgnat: Presence::Absent,
            nat_type: if cfg!(target_os = "macos") { NatType::Unknown } else { NatType::Normal },
            port_mapping: PortMapping { upnp: Presence::Present, natpmp: Presence::Present },
        };
        let arrived = requests.lock().unwrap().len();
        let want = case["requests"].as_array().map_or(0, Vec::len);
        if result.port_mapping.upnp != Presence::Present && again("the check's router", began, arrived, want, tries).await {
            tries += 1;
            continue;
        }
        break (result, expected, found, traced, requests);
    };
    assert_eq!(result, expected);
    assert_eq!(*found.lock().unwrap(), PartialNetworkDiagnostics::from(expected.clone()));
    assert_eq!(*traced.lock().unwrap(), ["109.55.79.131"]);
    ppo_common::assert_json_eq!(serde_json::json!(*requests.lock().unwrap()), case["requests"]);
    assert_eq!(
        serde_json::to_string(&result).unwrap(),
        r#"{"address":"109.55.79.131","cgnat":"ABSENT","natType":"NORMAL","portMapping":{"upnp":"PRESENT","natpmp":"PRESENT"}}"#
            .replace("NORMAL", if cfg!(target_os = "macos") { "UNKNOWN" } else { "NORMAL" })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_check_says_failed_for_what_it_could_not_ask() {
    // No name resolves and the gateway's programs fail: no address, so no traceroute either.
    let env = NetworkEnv {
        matchmaking: ("mm.test".to_string(), 1),
        stun_servers: [("stun-a.test".to_string(), 1), ("stun-b.test".to_string(), 1)],
        lookup: Arc::new(|_| Box::pin(async { Err(std::io::Error::other("ENOTFOUND")) })),
        nat_targets: NatTargets { ssdp: "127.0.0.1:9".parse().unwrap(), pmp_client_port: 0, pmp_server_port: 9 },
        platform: Platform::Linux,
        spawner: Arc::new(NoGateway),
        addresses: Arc::new(Vec::new),
        count_hops: Arc::new(|_| panic!("no address to trace")),
    };
    let found = Arc::new(Mutex::new(PartialNetworkDiagnostics::default()));
    let result = get_network_diagnostics(&env, found.clone()).await;
    let expected = NetworkDiagnostics {
        address: String::new(),
        cgnat: Presence::Failed,
        nat_type: NatType::Failed,
        port_mapping: PortMapping { upnp: Presence::Failed, natpmp: Presence::Failed },
    };
    assert_eq!(result, expected);
    assert_eq!(*found.lock().unwrap(), PartialNetworkDiagnostics::from(expected));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_port_changing_router_is_symmetric_and_more_hops_are_a_nat_above_the_router() {
    if cfg!(target_os = "macos") {
        return;
    }
    let stun1 = stun_server("127.0.0.1", (Ipv4Addr::new(109, 55, 79, 131), 12113)).await;
    let stun2 = stun_server("127.0.0.2", (Ipv4Addr::new(109, 55, 79, 131), 12114)).await;
    let silent = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let env = NetworkEnv {
        matchmaking: ("mm.test".to_string(), 1),
        stun_servers: [("a".to_string(), stun1), ("b".to_string(), stun2)],
        lookup: Arc::new(|host| Box::pin(async move { Ok(if host == "a" { Ipv4Addr::LOCALHOST } else { Ipv4Addr::new(127, 0, 0, 2) }) })),
        // A router that answers neither the search nor NAT-PMP.
        nat_targets: NatTargets { ssdp: silent.local_addr().unwrap(), pmp_client_port: 0, pmp_server_port: silent.local_addr().unwrap().port() },
        platform: Platform::Windows,
        spawner: Arc::new(WindowsGateway("127.0.0.1")),
        addresses: Arc::new(|| vec![Ipv4Addr::LOCALHOST]),
        count_hops: Arc::new(|_| Box::pin(async { Ok(Hops { hops: 3, finished: false }) })),
    };
    let result = get_network_diagnostics(&env, Arc::default()).await;
    assert_eq!(
        result,
        NetworkDiagnostics {
            address: "109.55.79.131".into(),
            cgnat: Presence::Present,
            nat_type: NatType::Symmetric,
            port_mapping: PortMapping { upnp: Presence::Absent, natpmp: Presence::Absent },
        }
    );
}

#[test]
fn the_pcs_addresses_are_what_node_lists() {
    // os.networkInterfaces() of the launcher's own Node, on this PC.
    let Some(output) = common::node_eval("process.stdout.write(JSON.stringify(require('os').networkInterfaces()))", &[]) else {
        return;
    };
    let node: Value = serde_json::from_str(&output).unwrap();
    let mut expected = Vec::new();
    for (name, infos) in node.as_object().unwrap() {
        for info in infos.as_array().unwrap() {
            // (An IPv6 address's netmask and prefix are not read here: nothing the launcher does uses them.)
            let v4 = info["family"] == "IPv4";
            let (netmask, cidr) = if v4 { (info["netmask"].clone(), info["cidr"].clone()) } else { (Value::Null, Value::Null) };
            expected.push(serde_json::json!([name, info["address"], info["family"], info["internal"], netmask, cidr]));
        }
    }
    let mut ours = Vec::new();
    for (name, infos) in ppo_main::node_os::network_interfaces() {
        for info in infos {
            ours.push(serde_json::json!([name, info.address, info.family, info.internal, info.netmask, info.cidr]));
        }
    }
    ppo_common::assert_json_eq!(serde_json::json!(ours), serde_json::json!(expected));
}

/// A stand-in for mm's side of the port check: `probes` whether its packet gets through.
async fn port_check_server(answers: bool, probes: bool) -> u16 {
    let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let port = socket.local_addr().unwrap().port();
    tokio::spawn(async move {
        let mut buf = [0u8; 256];
        while let Ok((n, from)) = socket.recv_from(&mut buf).await {
            assert_eq!((n, &buf[..5]), (128, &b"BOPC\x01"[..]));
            let forwarded = u16::from_be_bytes([buf[5], buf[6]]);
            let token = buf[8..8 + buf[7] as usize].to_vec();
            if probes {
                socket.send_to(&[b"BOPC\x82", &token[..]].concat(), ("127.0.0.1", forwarded)).await.unwrap();
            }
            if answers {
                socket.send_to(&[b"BOPC\x81", &token[..16]].concat(), from).await.unwrap();
            }
        }
    });
    port
}

#[tokio::test(flavor = "multi_thread")]
async fn the_manual_port_is_open_when_the_servers_packet_arrives() {
    use ppo_main::port_check::{check_manual_port, ManualPortStatus::*};
    let env = |port| NetworkEnv { matchmaking: ("127.0.0.1".to_string(), port), ..NetworkEnv::default() };
    let free = || std::net::UdpSocket::bind("0.0.0.0:0").unwrap().local_addr().unwrap().port();
    let (open, closed, old) =
        (env(port_check_server(true, true).await), env(port_check_server(true, false).await), env(port_check_server(false, false).await));
    let (a, b, c) = (free(), free(), free());
    // (Together: the last two wait their time out.)
    let results = tokio::join!(check_manual_port(&open, a, ""), check_manual_port(&closed, b, ""), check_manual_port(&old, c, ""));
    assert_eq!(results, (Open, Closed, Unknown));

    // "Network for online games": asked from that adapter; from the system's when it is not connected.
    let (a, b) = (free(), free());
    let results = tokio::join!(check_manual_port(&open, a, "127.0.0.1/8"), check_manual_port(&open, b, "203.0.113.77/24"));
    assert_eq!(results, (Open, Open));

    let taken = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
    assert_eq!(check_manual_port(&open, taken.local_addr().unwrap().port(), "").await, InUse);
}
