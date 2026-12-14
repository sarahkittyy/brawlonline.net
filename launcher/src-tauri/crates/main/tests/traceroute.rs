//! main/traceroute.test.ts, case by case.

mod common;

use ppo_core::Platform;
use ppo_main::traceroute::{count_hops, trace_commands, tracepath, traceroute, tracert, CountHopsOptions, Hops, TraceCommand};
use std::sync::Arc;

fn hops_in(trace: &TraceCommand, output: &str) -> Vec<f64> {
    output.split('\n').filter_map(|l| (trace.hop_of)(l)).collect()
}

/// A stand-in program: node printing `output` (and then waiting `wait_ms`), exiting with `code`.
fn fake(hop_of: &TraceCommand, output: &str, code: i32, wait_ms: u32) -> TraceCommand {
    // The launcher's Electron is Node when this is set (the TypeScript test runs in Node itself).
    std::env::set_var("ELECTRON_RUN_AS_NODE", "1");
    let exe = common::electron().expect("the launcher's Electron (npm install)");
    let script = format!(
        "process.stdout.write({}); setTimeout(() => process.exit({code}), {wait_ms});",
        serde_json::to_string(output).unwrap()
    );
    TraceCommand {
        command: exe.to_string_lossy().into_owned(),
        args: Arc::new(move |_| vec!["-e".to_string(), script.clone()]),
        hop_of: hop_of.hop_of.clone(),
    }
}

fn missing() -> TraceCommand {
    TraceCommand { command: "pponline-no-such-traceroute".into(), ..traceroute() }
}

fn with(commands: Vec<TraceCommand>) -> CountHopsOptions {
    CountHopsOptions { commands: Some(commands), timeout_ms: None }
}

// hop parsing

#[test]
fn reads_traceroute_n() {
    let out = [
        "traceroute to 203.0.113.7 (203.0.113.7), 30 hops max, 60 byte packets",
        " 1  192.168.1.1  0.512 ms",
        " 2  *",
        " 3  203.0.113.7  9.871 ms",
    ]
    .join("\n");
    assert_eq!(hops_in(&traceroute(), &out), [1.0, 2.0, 3.0]);
}

#[test]
fn reads_tracert_d() {
    let out = [
        "Tracing route to 203.0.113.7 over a maximum of 30 hops",
        "",
        "  1    <1 ms    <1 ms    <1 ms  192.168.1.1",
        "  2     *        *        *     Request timed out.",
        "  3    10 ms     9 ms     9 ms  203.0.113.7",
        "",
        "Trace complete.",
    ]
    .join("\n");
    assert_eq!(hops_in(&tracert(), &out), [1.0, 2.0, 3.0]);
}

#[test]
fn reads_tracepath_n_without_its_localhost_line() {
    let out = [
        " 1?: [LOCALHOST]                      pmtu 1500",
        " 1:  192.168.1.1                                           0.517ms",
        " 1:  192.168.1.1                                           0.402ms",
        " 2:  no reply",
        " 3:  203.0.113.7                                           9.112ms reached",
        "     Resume: pmtu 1500 hops 3 back 3",
    ]
    .join("\n");
    assert_eq!(hops_in(&tracepath(), &out), [1.0, 1.0, 2.0, 3.0]);
}

#[test]
fn tries_traceroute_then_tracepath_except_on_windows() {
    assert_eq!(trace_commands(Platform::Linux), [traceroute(), tracepath()]);
    assert_eq!(trace_commands(Platform::Mac), [traceroute(), tracepath()]);
    assert_eq!(trace_commands(Platform::Windows), [tracert()]);
}

// countHops

#[tokio::test]
async fn counts_each_hop_once() {
    let out = " 1?: [LOCALHOST] pmtu 1500\n 1:  192.168.1.1  0.5ms\n 1:  192.168.1.1  0.4ms\n 2:  203.0.113.7  9ms\n";
    assert_eq!(
        count_hops("203.0.113.7", with(vec![fake(&tracepath(), out, 0, 0)])).await.unwrap(),
        Hops { hops: 2, finished: true }
    );
}

#[tokio::test]
async fn goes_on_to_the_next_program_when_one_is_not_installed() {
    let tracepath = fake(&tracepath(), " 1:  203.0.113.7  0.5ms\n", 0, 0);
    assert_eq!(count_hops("203.0.113.7", with(vec![missing(), tracepath])).await.unwrap(), Hops { hops: 1, finished: true });
}

#[tokio::test]
async fn rejects_without_throwing_in_the_process_when_none_is_installed() {
    let err = count_hops(
        "203.0.113.7",
        with(vec![missing(), TraceCommand { command: "pponline-no-tracepath".into(), ..tracepath() }]),
    )
    .await
    .unwrap_err();
    assert!(err.message.contains("None of pponline-no-such-traceroute, pponline-no-tracepath is installed"), "{}", err.message);
}

#[tokio::test]
async fn stops_a_trace_that_runs_too_long_and_counts_what_it_saw() {
    let slow = fake(&traceroute(), " 1  192.168.1.1  0.5 ms\n 2  100.64.0.1  3.1 ms\n", 0, 30_000);
    let started = std::time::Instant::now();
    assert_eq!(
        count_hops("203.0.113.7", CountHopsOptions { commands: Some(vec![slow]), timeout_ms: Some(1500.0) }).await.unwrap(),
        Hops { hops: 2, finished: false }
    );
    assert!(started.elapsed().as_millis() < 10_000);
}

#[tokio::test]
async fn rejects_a_failed_trace_one_that_saw_no_hop_and_anything_but_an_ip_address() {
    let err = count_hops("203.0.113.7", with(vec![fake(&traceroute(), " 1  *\n", 1, 0)])).await.unwrap_err();
    assert!(err.message.contains("exited with 1"), "{}", err.message);
    let err = count_hops("203.0.113.7", with(vec![fake(&traceroute(), "nothing\n", 0, 0)])).await.unwrap_err();
    assert!(err.message.contains("saw no hop"), "{}", err.message);
    let err = count_hops("-f; rm", with(vec![missing()])).await.unwrap_err();
    assert!(err.message.contains("Not an IP address"), "{}", err.message);
}
