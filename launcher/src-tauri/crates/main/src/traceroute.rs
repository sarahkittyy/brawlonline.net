use crate::error::MainError;
use crate::js_regex::{D, NOT_S, S};
use crate::node_net::is_ip;
use ppo_common::js::string_to_number;
use ppo_common::node_error::code_of;
use ppo_common::node_spawn::{self, NodeSpawnOptions, NodeStdio};
use ppo_core::Platform;
use regex::Regex;
use std::collections::HashSet;
use std::sync::{Arc, OnceLock};
use tokio::io::AsyncReadExt;

/// A route tracing program and how to read a hop from its output.
#[derive(Clone)]
pub struct TraceCommand {
    pub command: String,
    pub args: Arc<dyn Fn(&str) -> Vec<String> + Send + Sync>,
    /// The hop number a line of its output reports, or `None`.
    pub hop_of: Arc<dyn Fn(&str) -> Option<f64> + Send + Sync>,
}

impl PartialEq for TraceCommand {
    /// The same program read the same way (the constants below are compared by what they are).
    fn eq(&self, other: &Self) -> bool {
        self.command == other.command && Arc::ptr_eq(&self.args, &other.args) && Arc::ptr_eq(&self.hop_of, &other.hop_of)
    }
}

impl std::fmt::Debug for TraceCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TraceCommand").field("command", &self.command).finish()
    }
}

/// `Number(m[1])` of a run of digits.
fn hop_number(digits: &str) -> f64 {
    string_to_number(digits)
}

fn traceroute_hop_of(line: &str) -> Option<f64> {
    // /^\s*(\d+)\s+(?:\S+\s+[0-9.]+\s+ms|\*)/
    static REGEX: OnceLock<Regex> = OnceLock::new();
    let regex = REGEX.get_or_init(|| Regex::new(&format!(r"^{S}*({D}+){S}+(?:{NOT_S}+{S}+[0-9.]+{S}+ms|\*)")).expect("a pattern"));
    regex.captures(line).map(|m| hop_number(&m[1]))
}

fn tracert_hop_of(line: &str) -> Option<f64> {
    // /^\s*(\d+)\s+(?:<?\d+\s+ms|\*)/
    static REGEX: OnceLock<Regex> = OnceLock::new();
    let regex = REGEX.get_or_init(|| Regex::new(&format!(r"^{S}*({D}+){S}+(?:<?{D}+{S}+ms|\*)")).expect("a pattern"));
    regex.captures(line).map(|m| hop_number(&m[1]))
}

fn tracepath_hop_of(line: &str) -> Option<f64> {
    // /^\s*(\d+)\??:\s+(?!\[LOCALHOST\])\S/: the white space is taken whole (what follows less of it
    // is white space, not \S), then something follows that does not start with [LOCALHOST].
    static REGEX: OnceLock<Regex> = OnceLock::new();
    let regex = REGEX.get_or_init(|| Regex::new(&format!(r"^{S}*({D}+)\??:{S}+")).expect("a pattern"));
    let m = regex.captures(line)?;
    let rest = &line[m.get(0).expect("the match").end()..];
    (!rest.is_empty() && !rest.starts_with("[LOCALHOST]")).then(|| hop_number(&m[1]))
}

fn constant(
    cell: &'static OnceLock<TraceCommand>,
    command: &str,
    args: fn(&str) -> Vec<String>,
    hop_of: fn(&str) -> Option<f64>,
) -> TraceCommand {
    cell.get_or_init(|| TraceCommand { command: command.to_string(), args: Arc::new(args), hop_of: Arc::new(hop_of) }).clone()
}

/// `traceroute -q 1 -n`: " 1  192.168.1.1  0.512 ms" or " 2  *".
pub fn traceroute() -> TraceCommand {
    static CELL: OnceLock<TraceCommand> = OnceLock::new();
    constant(
        &CELL,
        "traceroute",
        |address| ["-q", "1", "-z", "0", "-n", address].map(String::from).to_vec(),
        traceroute_hop_of,
    )
}

/// `tracert -d`: "  1    <1 ms    <1 ms    <1 ms  192.168.1.1" or "  2     *        *        *     Request timed out."
pub fn tracert() -> TraceCommand {
    static CELL: OnceLock<TraceCommand> = OnceLock::new();
    constant(&CELL, "tracert", |address| ["-d", address].map(String::from).to_vec(), tracert_hop_of)
}

/// `tracepath -n` (iputils, installed where traceroute is not): " 1:  192.168.1.1  0.512ms", not " 1?: [LOCALHOST]  pmtu 1500".
pub fn tracepath() -> TraceCommand {
    static CELL: OnceLock<TraceCommand> = OnceLock::new();
    constant(&CELL, "tracepath", |address| ["-n", address].map(String::from).to_vec(), tracepath_hop_of)
}

/// What to try, in order: the first one that is installed is used.
pub fn trace_commands(platform: Platform) -> Vec<TraceCommand> {
    if platform == Platform::Windows {
        return vec![tracert()];
    }
    vec![traceroute(), tracepath()]
}

/// `countHops`'s answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hops {
    pub hops: usize,
    pub finished: bool,
}

enum TraceError {
    NotInstalled,
    Other(MainError),
}

/// The lines of a child's output as Node's readline gives them: ended by `\n`, `\r\n` or a lone `\r`.
#[derive(Default)]
struct Lines {
    pending: Vec<u8>,
}

impl Lines {
    /// Adds what was read and hands out the lines that are complete (`end`: also the last one).
    fn push(&mut self, bytes: &[u8], end: bool, mut line: impl FnMut(&str)) {
        self.pending.extend_from_slice(bytes);
        let mut start = 0;
        let mut i = 0;
        while i < self.pending.len() {
            let b = self.pending[i];
            if b == b'\n' {
                line(&String::from_utf8_lossy(&self.pending[start..i]));
                start = i + 1;
            } else if b == b'\r' {
                // A `\r` at the very end may be the first half of `\r\n`.
                if i + 1 == self.pending.len() && !end {
                    break;
                }
                line(&String::from_utf8_lossy(&self.pending[start..i]));
                if self.pending.get(i + 1) == Some(&b'\n') {
                    i += 1;
                }
                start = i + 1;
            }
            i += 1;
        }
        self.pending.drain(..start);
        if end && !self.pending.is_empty() {
            line(&String::from_utf8_lossy(&self.pending));
            self.pending.clear();
        }
    }
}

async fn run_trace(trace: &TraceCommand, address: &str, timeout_ms: f64) -> Result<Hops, TraceError> {
    let mut hops: HashSet<u64> = HashSet::new();
    // spawn(trace.command, trace.args(address), { stdio: ["ignore", "pipe", "ignore"], windowsHide: true }): the
    // launcher has no console, so without it each tracert opened a window of its own (bug report #843).
    let options = NodeSpawnOptions { stdio: [NodeStdio::Ignore, NodeStdio::Pipe, NodeStdio::Ignore], windows_hide: true, ..Default::default() };
    let mut child = match node_spawn::spawn(&trace.command, &(trace.args)(address), &options) {
        Ok(child) => child,
        // Without this a missing program would be an error of the whole check (spawn ... ENOENT).
        Err(err) => {
            let code = code_of(&err);
            return Err(if code == "ENOENT" {
                TraceError::NotInstalled
            } else if node_spawn::spawn_error_is_emitted(code) {
                TraceError::Other(MainError::with_code(code, format!("spawn {} {code}", trace.command)))
            } else {
                // (Thrown from spawn itself, a batch file's EINVAL: the promise rejects with it.)
                TraceError::Other(MainError::with_code(code, format!("spawn {code}")))
            });
        }
    };
    let killer = child.killer();
    let mut stdout = child.stdout.take().expect("a piped stdout");
    let hop_of = trace.hop_of.clone();
    let mut note = |line: &str| {
        // (readline also ends a line at U+2028 and U+2029.)
        for line in line.split(['\u{2028}', '\u{2029}']) {
            if let Some(hop) = hop_of(line) {
                if hop > 0.0 {
                    hops.insert(hop.to_bits());
                }
            }
        }
    };
    let timer = tokio::time::sleep(ppo_common::js::timeout_duration(timeout_ms));
    tokio::pin!(timer);
    let status = {
        let run = async {
            let mut lines = Lines::default();
            let mut buffer = [0u8; 8192];
            loop {
                match stdout.read(&mut buffer).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => lines.push(&buffer[..n], false, &mut note),
                }
            }
            lines.push(&[], true, &mut note);
            child.wait_exit().await
        };
        tokio::pin!(run);
        let status = tokio::select! {
            status = &mut run => Some(status),
            _ = &mut timer => None,
        };
        if status.is_none() {
            // child.kill() (TerminateProcess on Windows, SIGTERM elsewhere); its exit is not waited for.
            killer.kill();
        }
        status
    };
    match status {
        Some(Ok(exit)) if exit.code == Some(0) => Ok(Hops { hops: hops.len(), finished: true }),
        Some(exit) => {
            // (Ended by a signal: Node's exit code is null.)
            let code = exit.ok().and_then(|exit| exit.code).map_or("null".to_string(), |code| code.to_string());
            Err(TraceError::Other(MainError::new(format!("{} exited with {code}", trace.command))))
        }
        None => Ok(Hops { hops: hops.len(), finished: false }),
    }
}

/// `countHops`'s options: `commands` (default [`trace_commands`] of this system) and `timeoutMs` (default 9000).
#[derive(Clone, Default)]
pub struct CountHopsOptions {
    pub commands: Option<Vec<TraceCommand>>,
    pub timeout_ms: Option<f64>,
}

/// Traces the route to `address` (an IP address) with the first of `commands` that is installed,
/// and returns how many hops it saw. A trace that runs past `timeoutMs` is stopped and counts what
/// it saw by then. Rejects when none is installed, the trace fails, or it saw no hop.
pub async fn count_hops(address: &str, options: CountHopsOptions) -> Result<Hops, MainError> {
    let commands = options.commands.unwrap_or_else(|| trace_commands(Platform::current()));
    let timeout_ms = options.timeout_ms.unwrap_or(9000.0);
    if is_ip(address) == 0 {
        return Err(MainError::new(format!("Not an IP address: {address}")));
    }
    for trace in &commands {
        match run_trace(trace, address, timeout_ms).await {
            Ok(result) => {
                if result.hops == 0 {
                    return Err(MainError::new(format!("{} saw no hop", trace.command)));
                }
                return Ok(result);
            }
            Err(TraceError::NotInstalled) => {}
            Err(TraceError::Other(err)) => return Err(err),
        }
    }
    Err(MainError::new(format!(
        "None of {} is installed",
        commands.iter().map(|c| c.command.as_str()).collect::<Vec<_>>().join(", ")
    )))
}

/// The lines of `text` as [`count_hops`] reads a program's output, for tests of the line endings.
pub fn output_lines(chunks: &[&[u8]]) -> Vec<String> {
    let mut lines = Lines::default();
    let mut out = Vec::new();
    for chunk in chunks {
        lines.push(chunk, false, |line| out.push(line.to_string()));
    }
    lines.push(&[], true, |line| out.push(line.to_string()));
    out
}
