//! The network check shows no console windows (bug report #843: a bug report opened a cmd window for
//! each server's tracert and a PowerShell one for the default gateway). The launcher has no console,
//! so the test lets go of its own first and then runs the trace and the gateway lookup with the
//! stand-in program (ppo-common's node_probe, built as this crate's `ppo-main-probe`) as tracert.exe
//! and powershell.exe in a folder put first in PATH: the consoles they end up in have no window. One
//! test in its own binary: it leaves its console and changes PATH.

#![cfg(windows)]

use ppo_common::node_probe;
use ppo_main::net::default_gateway::{v4_default_gateway, NodeSpawner};
use ppo_main::traceroute::{count_hops, CountHopsOptions};
use std::path::{Path, PathBuf};

#[link(name = "kernel32")]
extern "system" {
    fn FreeConsole() -> i32;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_network_check_shows_no_console_windows() {
    let base = std::env::var("PPO_SPAWN_SCRATCH").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
    let dir = base.join(format!("main-network-console-{}", std::process::id()));
    let bin = dir.join("bin");
    let probe = Path::new(env!("CARGO_BIN_EXE_ppo-main-probe"));
    let tracert = bin.join("tracert.exe");
    let trace_out = r"\r\nTracing route to 192.0.2.1\r\n\r\n  1    <1 ms    <1 ms    <1 ms  192.168.1.1\r\n  2    12 ms    11 ms    12 ms  192.0.2.1\r\n\r\nTrace complete.\r\n";
    node_probe::install(probe, &tracert, &[("stdout", trace_out)]);
    let powershell = bin.join("powershell.exe");
    let gateway_out = r#"[{"ifIndex":5,"NextHop":"192.168.1.1","InterfaceMetric":25,"IPAddress":"192.168.1.20","InterfaceAlias":"Ethernet","AddressFamily":2,"PrefixLength":24,"AddressState":4}]"#;
    node_probe::install(probe, &powershell, &[("stdout", gateway_out)]);
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    std::env::set_var("PATH", format!("{};{root}\\System32;{root}", bin.to_string_lossy()));
    // As an installed launcher: no console of its own for the programs to share.
    // SAFETY: no arguments; the test's output goes on through its handles or is dropped.
    unsafe { FreeConsole() };
    let hops = count_hops("192.0.2.1", CountHopsOptions { timeout_ms: Some(9000.0), ..Default::default() }).await;
    let gateway = v4_default_gateway(ppo_core::Platform::Windows, &NodeSpawner).await;
    let traced = node_probe::take_seen(&tracert);
    let looked_up = node_probe::take_seen(&powershell);
    let _ = std::fs::remove_dir_all(&dir);
    let hops = hops.map(|h| (h.hops, h.finished)).map_err(|e| e.message);
    assert_eq!(hops, Ok((2, true)));
    assert_eq!(gateway.map_err(|e| e.0), Ok(Some(serde_json::json!("192.168.1.1"))));
    // (`window`, not `visible`: where Windows Terminal hosts new consoles, a console's own window is
    // a hidden stand-in and the one shown is Terminal's.)
    assert_eq!(traced["console"]["window"], false, "tracert: {}", traced["console"]);
    assert_eq!(looked_up["console"]["window"], false, "powershell: {}", looked_up["console"]);
}
