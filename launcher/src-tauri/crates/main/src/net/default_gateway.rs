//! `network-default-gateway` 2.0.2's `v4DefaultGateway()`, of which network_diagnostics.rs
//! reads `gateway`: the programs it runs on each OS and what it makes of their output
//! (dist/src/platforms/*, dist/src/runtimes/node.js).

use futures::future::BoxFuture;
use ppo_common::js;
use ppo_common::node_spawn::{self, NodeSpawnOptions, NodeStdio};
use ppo_core::Platform;
use serde_json::{Map, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Why there is no gateway: the package's error message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GatewayError(pub String);

fn err<T>(message: &str) -> Result<T, GatewayError> {
    Err(GatewayError(message.to_string()))
}

/// The package's `spawnCommand(cmds, processInput)`: the program's output, trimmed.
pub trait Spawner: Send + Sync {
    fn spawn(&self, cmds: Vec<String>, input: Option<String>) -> BoxFuture<'_, Result<String, GatewayError>>;
}

/// `NodeRuntime.spawnCommand`.
pub struct NodeSpawner;

impl Spawner for NodeSpawner {
    fn spawn(&self, cmds: Vec<String>, input: Option<String>) -> BoxFuture<'_, Result<String, GatewayError>> {
        Box::pin(async move {
            let failed = || GatewayError("Error while parsing node command".into());
            // spawn(cmds[0], cmds.slice(1), { stdio: ["pipe", "pipe", "ignore"], windowsHide: true }): the
            // launcher has no console, so without it powershell.exe opened a window of its own (bug report #843).
            let options =
                NodeSpawnOptions { stdio: [NodeStdio::Pipe, NodeStdio::Pipe, NodeStdio::Ignore], windows_hide: true, ..Default::default() };
            let mut child = node_spawn::spawn(&cmds[0], &cmds[1..], &options).map_err(|_| failed())?;
            let mut stdin = child.stdin.take();
            // Input that is not empty is written and the pipe closed (`end()`); else the pipe stays
            // open until the program has ended.
            if let Some(input) = input.filter(|input| !input.is_empty()) {
                if let Some(pipe) = stdin.take() {
                    if let Ok(mut writer) = pipe.into_writer() {
                        let _ = writer.write_all(input.as_bytes()).await;
                    }
                }
            }
            let mut output = Vec::new();
            if let Some(mut stdout) = child.stdout.take() {
                let _ = stdout.read_to_end(&mut output).await;
            }
            let exit = child.wait_exit().await.map_err(|_| failed())?;
            drop(stdin);
            if exit.code != Some(0) {
                return Err(failed());
            }
            Ok(js::trim(&String::from_utf8_lossy(&output)).to_string())
        })
    }
}

/// `String(value)` of a parsed JSON value (`undefined` is `None`).
fn js_string(value: Option<&Value>) -> String {
    match value {
        None => "undefined".into(),
        Some(Value::Null) => "null".into(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Number(n)) => js::number_to_string(n.as_f64().unwrap_or(f64::NAN)),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(items)) => array_join(items.iter().map(Some)),
        Some(Value::Object(_)) => "[object Object]".into(),
    }
}

/// `array.join(",")`: null and undefined are empty.
fn array_join<'a>(items: impl Iterator<Item = Option<&'a Value>>) -> String {
    items
        .map(|item| match item {
            None | Some(Value::Null) => String::new(),
            other => js_string(other),
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// `a === b` of two parsed JSON values: objects and arrays are never the same one.
fn strict_equals(a: Option<&Value>, b: Option<&Value>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(Value::Null), Some(Value::Null)) => true,
        (Some(Value::Bool(a)), Some(Value::Bool(b))) => a == b,
        (Some(Value::Number(a)), Some(Value::Number(b))) => a.as_f64() == b.as_f64(),
        (Some(Value::String(a)), Some(Value::String(b))) => a == b,
        _ => false,
    }
}

fn to_number(value: Option<&Value>) -> f64 {
    match value {
        None => f64::NAN,
        Some(Value::Null) => 0.0,
        Some(Value::Bool(b)) => f64::from(u8::from(*b)),
        Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
        Some(Value::String(s)) => js::string_to_number(s),
        Some(other) => js::string_to_number(&js_string(Some(other))),
    }
}

/// `a < b`.
fn less_than(a: Option<&Value>, b: Option<&Value>) -> bool {
    let text = |value: Option<&Value>| match value {
        Some(Value::String(s)) => Some(s.clone()),
        Some(v @ (Value::Array(_) | Value::Object(_))) => Some(js_string(Some(v))),
        _ => None,
    };
    match (text(a), text(b)) {
        (Some(a), Some(b)) => js::compare(&a, &b) == std::cmp::Ordering::Less,
        _ => to_number(a) < to_number(b),
    }
}

/// `value.key`, which throws for null and undefined.
fn member<'a>(value: &'a Value, key: &str) -> Result<Option<&'a Value>, GatewayError> {
    match value {
        Value::Null => err(&format!("Cannot read properties of null (reading '{key}')")),
        Value::Object(map) => Ok(map.get(key)),
        _ => Ok(None),
    }
}

/// `{ ...a, ...b }` of parsed JSON values (a string's or an array's indexes are not copied: no
/// key the package reads is one).
fn spread(target: &mut Map<String, Value>, source: &Value) {
    if let Value::Object(map) = source {
        for (key, value) in map {
            target.insert(key.clone(), value.clone());
        }
    }
}

/// `array.reduce((prev, curr) => (prev[key] < curr[key] ? prev : curr))`.
fn lowest<'a>(items: &'a [Map<String, Value>], key: &str) -> &'a Map<String, Value> {
    let mut best = &items[0];
    for item in &items[1..] {
        if !less_than(best.get(key), item.get(key)) {
            best = item;
        }
    }
    best
}

fn strings(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|part| part.to_string()).collect()
}

pub fn net_route_command() -> Vec<String> {
    strings(&[
        "powershell",
        "-NoProfile",
        "-Command",
        "Get-NetRoute | Where-Object { $_.DestinationPrefix -eq \"0.0.0.0/0\" } | Select-Object -Property ifIndex, NextHop, InterfaceMetric | ConvertTo-Json",
    ])
}

pub fn net_ip_address_command(ids: &str) -> Vec<String> {
    vec![
        "powershell".into(),
        "-NoProfile".into(),
        "-Command".into(),
        format!("Get-NetIPAddress | Where-Object {{ @({ids}) -contains $_.InterfaceIndex }} | Select-Object -Property ifIndex, IPAddress, InterfaceAlias, AddressFamily, PrefixLength, AddressState | ConvertTo-Json"),
    ]
}

async fn windows_parse(spawner: &dyn Spawner, cmds: Vec<String>) -> Result<Vec<Value>, GatewayError> {
    let raw = spawner.spawn(cmds, None).await?;
    if raw.is_empty() {
        return err("Default gateway not available");
    }
    match serde_json::from_str::<Value>(&raw) {
        Ok(Value::Array(items)) => Ok(items),
        Ok(other) => Ok(vec![other]),
        Err(_) => err("Failed to parse command output as JSON"),
    }
}

/// `WindowsPlatform.defaultGateway(IPv4).gateway`.
async fn windows_gateway(spawner: &dyn Spawner) -> Result<Option<Value>, GatewayError> {
    let routes = windows_parse(spawner, net_route_command()).await?;
    let mut ids = Vec::new();
    for route in &routes {
        ids.push(member(route, "ifIndex")?);
    }
    let addresses = windows_parse(spawner, net_ip_address_command(&array_join(ids.into_iter()))).await?;
    let mut interfaces = Vec::new();
    for route in &routes {
        for address in &addresses {
            if strict_equals(member(address, "ifIndex")?, member(route, "ifIndex")?) {
                let mut merged = Map::new();
                spread(&mut merged, route);
                spread(&mut merged, address);
                interfaces.push(merged);
            }
        }
    }
    let number = |value: Option<&Value>, wanted: f64| matches!(value, Some(Value::Number(n)) if n.as_f64() == Some(wanted));
    // WindowsAddressFamily.IPv4
    interfaces.retain(|interface| number(interface.get("AddressFamily"), 2.0));
    if interfaces.is_empty() {
        return err("Default interface not found");
    }
    // WindowsAddressState.Preferred
    interfaces.retain(|interface| number(interface.get("AddressState"), 4.0));
    if interfaces.is_empty() {
        return err("Device has no available network");
    }
    Ok(lowest(&interfaces, "InterfaceMetric").get("NextHop").cloned())
}

async fn linux_parse(spawner: &dyn Spawner, cmds: Vec<String>) -> Result<Value, GatewayError> {
    let raw = spawner.spawn(cmds, None).await?;
    serde_json::from_str::<Value>(&raw).or_else(|_| err("Failed to parse command output as JSON"))
}

/// `LinuxPlatform.defaultGateway(IPv4).gateway`.
async fn linux_gateway(spawner: &dyn Spawner) -> Result<Option<Value>, GatewayError> {
    let routes = linux_parse(spawner, strings(&["ip", "-4", "-j", "route", "show", "default"])).await?;
    let routes = match routes {
        Value::Array(routes) if routes.is_empty() => return err("Default gateway not available"),
        Value::Array(routes) => routes,
        Value::Null => return err("Cannot read properties of null (reading 'length')"),
        Value::String(text) if text.is_empty() => return err("Default gateway not available"),
        _ => return err("ipRoutes.map is not a function"),
    };
    // (The package starts these together; one after another here, in the same order.)
    let mut commands = Vec::new();
    for route in &routes {
        let dev = js_string(member(route, "dev")?);
        commands.push(strings(&["ip", "-j", "addr", "show", &dev]));
    }
    let mut addresses = Vec::new();
    let mut failure = None;
    for command in commands {
        match linux_parse(spawner, command).await {
            Ok(Value::Array(items)) => addresses.extend(items),
            Ok(other) => addresses.push(other),
            Err(error) => failure = failure.or(Some(error)),
        }
    }
    if let Some(error) = failure {
        return Err(error);
    }
    let mut interfaces = Vec::new();
    for route in &routes {
        for address in &addresses {
            if !strict_equals(member(address, "ifname")?, member(route, "dev")?) {
                continue;
            }
            let Some(Value::Array(infos)) = member(address, "addr_info")? else {
                return err("ipAddr.addr_info.map is not a function");
            };
            for info in infos {
                let mut merged = Map::new();
                spread(&mut merged, route);
                spread(&mut merged, info);
                // (`operstate: undefined` is a key without a value: the same to every reader here.)
                match member(address, "operstate")? {
                    Some(value) => merged.insert("operstate".into(), value.clone()),
                    None => merged.remove("operstate"),
                };
                match member(address, "ifname")? {
                    Some(value) => merged.insert("ifname".into(), value.clone()),
                    None => merged.remove("ifname"),
                };
                interfaces.push(merged);
            }
        }
    }
    let text = |value: Option<&Value>, wanted: &str| matches!(value, Some(Value::String(s)) if s == wanted);
    interfaces.retain(|interface| text(interface.get("family"), "inet") && text(interface.get("operstate"), "UP"));
    if interfaces.is_empty() {
        return err("Default interface not found");
    }
    Ok(lowest(&interfaces, "metric").get("gateway").cloned())
}

/// `parseInt(text, 16)`.
fn parse_int_16(text: &str) -> f64 {
    let mut rest = js::trim_start(text);
    let mut sign = 1.0;
    if let Some(after) = rest.strip_prefix('-') {
        sign = -1.0;
        rest = after;
    } else if let Some(after) = rest.strip_prefix('+') {
        rest = after;
    }
    if let Some(after) = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X")) {
        rest = after;
    }
    let digits: Vec<u32> = rest.chars().map_while(|c| c.to_digit(16)).collect();
    if digits.is_empty() {
        return f64::NAN;
    }
    sign * digits.iter().fold(0.0, |n, digit| n * 16.0 + f64::from(*digit))
}

/// `netmaskToPrefixLength`: the ones of the number in binary.
fn netmask_to_prefix_length(netmask: &str) -> Result<u32, GatewayError> {
    let n = parse_int_16(netmask).abs();
    let ones = if n.is_finite() && n >= 1.0 {
        // The number's digits in binary are its mantissa's, then zeros.
        ((n.to_bits() & ((1u64 << 52) - 1)) | (1u64 << 52)).count_ones()
    } else {
        // "0", "NaN", "Infinity".
        0
    };
    if ones > 32 {
        return err("Prefix length not valid");
    }
    Ok(ones)
}

/// `valueFromKey`: the word after `key`.
fn value_from_key<'a>(input: &'a str, key: &str) -> Option<&'a str> {
    // input.split(/\s+/)
    let mut parts = Vec::new();
    let mut start = 0;
    let mut in_space = false;
    for (index, c) in input.char_indices() {
        if js::is_white_space(c) {
            if !in_space {
                parts.push(&input[start..index]);
                in_space = true;
            }
            start = index + c.len_utf8();
        } else {
            in_space = false;
        }
    }
    parts.push(&input[start..]);
    let index = parts.iter().position(|part| *part == key)?;
    parts.get(index + 1).copied()
}

async fn value_from_row_key(spawner: &dyn Spawner, input: &str, key: &str) -> Result<String, GatewayError> {
    let output = spawner.spawn(strings(&["grep", key]), Some(input.to_string())).await?;
    spawner.spawn(strings(&["awk", "{print $2}"]), Some(output)).await
}

/// `MacOSPlatform.defaultGateway(IPv4).gateway`.
async fn macos_gateway(spawner: &dyn Spawner) -> Result<Option<Value>, GatewayError> {
    let route = spawner.spawn(strings(&["route", "-n", "get", "-inet", "default"]), None).await?;
    if route.is_empty() {
        return err("Default gateway not available");
    }
    let gateway = value_from_row_key(spawner, &route, "gateway").await?;
    let interface = value_from_row_key(spawner, &route, "interface").await?;
    let details = spawner.spawn(strings(&["ifconfig", &interface]), None).await?;
    let status = value_from_row_key(spawner, &details, "status").await?;
    if status != "active" {
        return err("Default interface not found");
    }
    let addresses = spawner.spawn(strings(&["grep", "inet "]), Some(details)).await?;
    if value_from_key(&addresses, "inet").is_none_or(str::is_empty) {
        return err("Default ip not found");
    }
    let Some(netmask) = value_from_key(&addresses, "netmask").filter(|netmask| !netmask.is_empty()) else {
        return err("Netmask not found");
    };
    netmask_to_prefix_length(netmask)?;
    Ok(Some(Value::String(gateway)))
}

/// `(await v4DefaultGateway()).gateway` on `platform`: the value as the package has it, which is
/// `None` where JavaScript has undefined.
pub async fn v4_default_gateway(platform: Platform, spawner: &dyn Spawner) -> Result<Option<Value>, GatewayError> {
    match platform {
        Platform::Windows => windows_gateway(spawner).await,
        Platform::Linux => linux_gateway(spawner).await,
        Platform::Mac => macos_gateway(spawner).await,
    }
}
