//! social/discord/discord_rpc.ts.
//!
//! The Discord app's local RPC (its IPC socket: a named pipe on Windows, a Unix socket elsewhere):
//! a handshake with the application id, then SET_ACTIVITY frames. Each frame is a little-endian
//! opcode and length, then JSON. Nothing goes over the network: the Discord app on this computer
//! shows the activity on the player's profile. Without a Discord app running, nothing happens; the
//! client tries again every RETRY_MS while there is an activity to show.

use super::types::DiscordActivity;
use crate::js::json_stringify;
use futures::future::BoxFuture;
use ppo_common::js::timeout_duration;
use ppo_core::Scope;
use serde_json::{json, Map, Value};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{mpsc, oneshot};

const LOG: Scope = Scope::new("discord");

const OP_HANDSHAKE: u32 = 0;
const OP_FRAME: u32 = 1;
const OP_CLOSE: u32 = 2;
const OP_PING: u32 = 3;
const OP_PONG: u32 = 4;

/// Between connection attempts while an activity waits to be shown.
pub const RETRY_MS: f64 = 15_000.0;
/// Discord takes 5 activity updates per 20 s: one every 4 s at most, the newest one after the wait.
pub const MIN_SEND_GAP_MS: f64 = 4_000.0;
const READY_TIMEOUT_MS: f64 = 5_000.0;
const MAX_FRAME: usize = 1024 * 1024;

/// `path.posix.join(...parts)`: the parts that are not empty joined with `/`, then normalized.
// TODO(port): use ppo_common::node_path::posix::join once it has one.
fn posix_join(parts: &[&str]) -> String {
    let joined = parts.iter().filter(|p| !p.is_empty()).copied().collect::<Vec<_>>().join("/");
    if joined.is_empty() {
        return ".".into();
    }
    let absolute = joined.starts_with('/');
    let trailing = joined.ends_with('/');
    let mut out: Vec<&str> = Vec::new();
    for part in joined.split('/') {
        match part {
            "" | "." => {}
            ".." => match out.last() {
                Some(&last) if last != ".." => {
                    out.pop();
                }
                _ if absolute => {}
                _ => out.push(".."),
            },
            part => out.push(part),
        }
    }
    let mut path = out.join("/");
    if path.is_empty() && !absolute {
        path.push('.');
    }
    if !path.is_empty() && trailing {
        path.push('/');
    }
    if absolute {
        format!("/{path}")
    } else {
        path
    }
}

/// Where the Discord app listens: discord-ipc-0..9 (Windows pipes; Unix sockets, Flatpak and Snap too).
/// `platform`: Node's name for it (`win32`, `linux`, `darwin`); `env`: the environment's value of a name.
pub fn ipc_paths(platform: &str, env: &dyn Fn(&str) -> Option<String>) -> Vec<String> {
    if platform == "win32" {
        return (0..10).map(|i| format!("\\\\?\\pipe\\discord-ipc-{i}")).collect();
    }
    let mut roots: Vec<String> = Vec::new();
    for root in ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"].iter().map(|name| env(name)).chain([Some("/tmp".to_owned())]) {
        if let Some(root) = root.filter(|r| !r.is_empty()) {
            if !roots.contains(&root) {
                roots.push(root);
            }
        }
    }
    let subs = ["", "app/com.discordapp.Discord", "snap.discord", ".flatpak/dev.vencord.Vesktop/xdg-run"];
    let mut out = Vec::new();
    for i in 0..10 {
        for root in &roots {
            for sub in subs {
                out.push(posix_join(&[root, sub, &format!("discord-ipc-{i}")]));
            }
        }
    }
    out
}

/// `ipcPaths()` for this computer.
fn own_ipc_paths() -> Vec<String> {
    ipc_paths(ppo_core::Platform::current().node_name(), &|name| std::env::var(name).ok())
}

/// Discord refuses texts under 2 characters and cuts nothing itself: over 128 it refuses the activity.
fn text(s: Option<&str>, max: usize) -> Option<String> {
    let chars: Vec<char> = ppo_common::js::trim(s?).chars().collect();
    if chars.len() < 2 {
        return None;
    }
    Some(if chars.len() > max {
        chars[..max - 1].iter().collect::<String>() + "…"
    } else {
        chars.into_iter().collect()
    })
}

/// A number as `JSON.stringify` writes it: a whole one without a fraction, one that is not finite as `null`.
fn number(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() <= 9_007_199_254_740_991.0 {
        json!(n as i64)
    } else if n.is_finite() {
        json!(n)
    } else {
        Value::Null
    }
}

/// The SET_ACTIVITY `activity` for an activity (Discord's field names and limits).
pub fn wire_activity(a: &DiscordActivity) -> Map<String, Value> {
    let mut assets = Map::new();
    if let Some(large_image) = &a.large_image {
        assets.insert("large_image".into(), json!(large_image));
    }
    if let Some(large_text) = text(a.large_text.as_deref(), 128) {
        assets.insert("large_text".into(), json!(large_text));
    }
    if let Some(small_image) = a.small_image.as_ref().filter(|s| !s.is_empty()) {
        assets.insert("small_image".into(), json!(small_image));
        if let Some(small_text) = text(a.small_text.as_deref(), 128) {
            assets.insert("small_text".into(), json!(small_text));
        }
    }
    let mut out = Map::new();
    out.insert("type".into(), json!(0));
    // The member list says the details ("Playing Ranked · vs Peachy"), not the app's name.
    out.insert("status_display_type".into(), json!(2));
    out.insert("assets".into(), Value::Object(assets));
    out.insert("instance".into(), json!(false));
    if let Some(details) = text(a.details.as_deref(), 128) {
        out.insert("details".into(), json!(details));
    }
    if let Some(state) = text(a.state.as_deref(), 128) {
        out.insert("state".into(), json!(state));
    }
    if let Some(started_at) = a.started_at.filter(|at| at.is_finite()) {
        out.insert("timestamps".into(), json!({ "start": number((started_at / 1000.0).floor()) }));
    }
    if let Some(party) = a.party.filter(|p| p.size > 0.0 && p.max >= p.size) {
        out.insert("party".into(), json!({ "id": "brawl-online", "size": [number(party.size), number(party.max)] }));
    }
    let buttons: Vec<Value> = a
        .buttons
        .iter()
        .flatten()
        .filter_map(|b| {
            let label = text(Some(&b.label), 32)?;
            (b.url.starts_with("https://") && ppo_common::js::length(&b.url) <= 512).then(|| json!({ "label": label, "url": b.url }))
        })
        .take(2)
        .collect();
    if !buttons.is_empty() {
        out.insert("buttons".into(), Value::Array(buttons));
    }
    out
}

pub fn encode_frame(op: u32, payload: &Value) -> Vec<u8> {
    let body = json_stringify(payload).into_bytes();
    let mut frame = Vec::with_capacity(8 + body.len());
    frame.extend_from_slice(&op.to_le_bytes());
    frame.extend_from_slice(&(body.len() as u32).to_le_bytes());
    frame.extend_from_slice(&body);
    frame
}

#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub op: u32,
    pub data: Value,
}

/// Splits whole frames off the front of `buf`; returns them and how many bytes they were (the rest
/// is what is left). The error is the TypeScript's message for a frame that is too long.
pub fn decode_frames(buf: &[u8]) -> Result<(Vec<Frame>, usize), String> {
    let mut frames = Vec::new();
    let mut at = 0;
    while buf.len() - at >= 8 {
        let op = u32::from_le_bytes(buf[at..at + 4].try_into().expect("four bytes"));
        let len = u32::from_le_bytes(buf[at + 4..at + 8].try_into().expect("four bytes")) as usize;
        if len > MAX_FRAME {
            return Err(format!("Discord sent a {len}-byte frame"));
        }
        if buf.len() - at < 8 + len {
            break;
        }
        let text = String::from_utf8_lossy(&buf[at + 8..at + 8 + len]);
        frames.push(Frame { op, data: serde_json::from_str(&text).unwrap_or(Value::Null) });
        at += 8 + len;
    }
    Ok((frames, at))
}

/// A connection to a Discord app: what `net.connect(path)` gave once it had connected.
pub trait Socket: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Socket for T {}

pub type Connect = Arc<dyn Fn(String) -> BoxFuture<'static, std::io::Result<Box<dyn Socket>>> + Send + Sync>;

#[derive(Clone, Default)]
pub struct DiscordRpcOptions {
    pub connect: Option<Connect>,
    pub paths: Option<Arc<dyn Fn() -> Vec<String> + Send + Sync>>,
    pub pid: Option<u32>,
    pub now: Option<Arc<dyn Fn() -> f64 + Send + Sync>>,
}

/// `net.connect(path)`: a named pipe on Windows, a Unix socket elsewhere.
async fn net_connect(path: String) -> std::io::Result<Box<dyn Socket>> {
    #[cfg(windows)]
    {
        use tokio::net::windows::named_pipe::ClientOptions;
        // Every instance of the pipe is taken (ERROR_PIPE_BUSY): Node waited for one, up to 30 s.
        const PIPE_BUSY: i32 = 231;
        let started = std::time::Instant::now();
        loop {
            match ClientOptions::new().open(&path) {
                Ok(pipe) => return Ok(Box::new(pipe)),
                Err(err) if err.raw_os_error() == Some(PIPE_BUSY) && started.elapsed().as_secs() < 30 => {
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                }
                Err(err) => return Err(err),
            }
        }
    }
    #[cfg(unix)]
    {
        Ok(Box::new(tokio::net::UnixStream::connect(path).await?))
    }
}

/// A socket the client has: what is written goes to its task; dropping `destroy` ends it.
struct Conn {
    id: u64,
    write: mpsc::UnboundedSender<Vec<u8>>,
    destroy: Arc<tokio::sync::Notify>,
}

#[derive(Default)]
struct State {
    socket: Option<Conn>,
    ready: bool,
    connecting: bool,
    /// What should show (none: nothing).
    wanted: Option<DiscordActivity>,
    /// The last activity JSON Discord got ("" none yet / cleared).
    sent: String,
    last_send_at: f64,
    /// The timers, by their numbers (none: not set).
    send_timer: Option<u64>,
    retry_timer: Option<u64>,
    next_timer: u64,
    next_conn: u64,
    nonce: u64,
    closed: bool,
}

struct Shared {
    client_id: String,
    opts: DiscordRpcOptions,
    state: Mutex<State>,
}

#[derive(Clone)]
pub struct DiscordRpc {
    shared: Arc<Shared>,
}

impl DiscordRpc {
    pub fn new(client_id: &str, opts: DiscordRpcOptions) -> Self {
        Self { shared: Arc::new(Shared { client_id: client_id.to_owned(), opts, state: Mutex::default() }) }
    }

    /// Shows `activity` on the player's Discord profile (none: clears it).
    pub fn set_activity(&self, activity: Option<DiscordActivity>) {
        let mut st = self.shared.state.lock().unwrap();
        if st.closed {
            return;
        }
        let some = activity.is_some();
        st.wanted = activity;
        if st.ready {
            self.schedule_send(&mut st);
        } else if some {
            self.ensure_connected(&mut st);
        }
    }

    /// Disconnects for good (the app quits); Discord clears the activity when the connection goes.
    pub fn close(&self) {
        let mut st = self.shared.state.lock().unwrap();
        st.closed = true;
        st.send_timer = None;
        st.retry_timer = None;
        if let Some(conn) = st.socket.take() {
            conn.destroy.notify_one();
        }
        st.ready = false;
    }

    fn now(&self) -> f64 {
        self.shared.opts.now.as_ref().map(|f| f()).unwrap_or_else(crate::js::date_now)
    }

    fn schedule_send(&self, st: &mut State) {
        if st.send_timer.is_some() {
            return;
        }
        let wait = (st.last_send_at + MIN_SEND_GAP_MS - self.now()).max(0.0);
        st.next_timer += 1;
        let timer = st.next_timer;
        st.send_timer = Some(timer);
        let rpc = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(timeout_duration(wait)).await;
            let mut st = rpc.shared.state.lock().unwrap();
            if st.send_timer == Some(timer) {
                st.send_timer = None;
                rpc.send_now(&mut st);
            }
        });
    }

    fn send_now(&self, st: &mut State) {
        let (true, Some(conn)) = (st.ready, &st.socket) else {
            return;
        };
        let activity = st.wanted.as_ref().map(wire_activity);
        let json = activity.as_ref().map(|a| json_stringify(&Value::Object(a.clone()))).unwrap_or_default();
        if json == st.sent {
            return;
        }
        let mut args = Map::new();
        args.insert("pid".into(), json!(self.shared.opts.pid.unwrap_or_else(std::process::id)));
        if let Some(activity) = activity {
            args.insert("activity".into(), Value::Object(activity));
        }
        st.nonce += 1;
        let frame = json!({ "cmd": "SET_ACTIVITY", "nonce": st.nonce.to_string(), "args": args });
        let _ = conn.write.send(encode_frame(OP_FRAME, &frame));
        st.sent = json;
        st.last_send_at = self.now();
    }

    fn schedule_retry(&self, st: &mut State) {
        if st.closed || st.retry_timer.is_some() || st.wanted.is_none() {
            return;
        }
        st.next_timer += 1;
        let timer = st.next_timer;
        st.retry_timer = Some(timer);
        let rpc = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(timeout_duration(RETRY_MS)).await;
            let mut st = rpc.shared.state.lock().unwrap();
            if st.retry_timer == Some(timer) {
                st.retry_timer = None;
                rpc.ensure_connected(&mut st);
            }
        });
    }

    fn ensure_connected(&self, st: &mut State) {
        if st.closed || st.ready || st.connecting {
            return;
        }
        st.connecting = true;
        let rpc = self.clone();
        tokio::spawn(async move {
            let connected = rpc.connect().await;
            let mut st = rpc.shared.state.lock().unwrap();
            if connected == Some(false) {
                rpc.schedule_retry(&mut st);
            }
            st.connecting = false;
        });
    }

    /// Tries the paths in order. `Some(true)`: connected; `Some(false)`: nowhere; `None`: closed meanwhile.
    async fn connect(&self) -> Option<bool> {
        let paths = self.shared.opts.paths.as_ref().map(|f| f()).unwrap_or_else(own_ipc_paths);
        for path in paths {
            if self.shared.state.lock().unwrap().closed {
                return None;
            }
            let open = match &self.shared.opts.connect {
                Some(connect) => connect(path).await,
                None => net_connect(path).await,
            };
            let Ok(socket) = open else {
                continue;
            };
            if self.handshake(socket).await {
                return Some(true);
            }
        }
        Some(false)
    }

    /// Says hello and waits for Discord's READY (true), or for the socket to close or READY_TIMEOUT_MS
    /// to pass (false). The socket lives on in its task after the answer.
    async fn handshake(&self, socket: Box<dyn Socket>) -> bool {
        let (write, outgoing) = mpsc::unbounded_channel();
        let destroy = Arc::new(tokio::sync::Notify::new());
        let (settle, settled) = oneshot::channel();
        let id = {
            let mut st = self.shared.state.lock().unwrap();
            st.next_conn += 1;
            st.next_conn
        };
        let conn = Conn { id, write: write.clone(), destroy: destroy.clone() };
        let _ = write.send(encode_frame(OP_HANDSHAKE, &json!({ "v": 1, "client_id": self.shared.client_id })));
        tokio::spawn(self.clone().run_socket(socket, conn, outgoing, settle));
        settled.await.unwrap_or(false)
    }

    async fn run_socket(
        self,
        mut socket: Box<dyn Socket>,
        conn: Conn,
        mut outgoing: mpsc::UnboundedReceiver<Vec<u8>>,
        settle: oneshot::Sender<bool>,
    ) {
        let id = conn.id;
        let write = conn.write.clone();
        let mut conn = Some(conn);
        let mut settle = Some(settle);
        let mut buf: Vec<u8> = Vec::new();
        let mut chunk = vec![0u8; 16 * 1024];
        let ready_timeout = tokio::time::sleep(timeout_duration(READY_TIMEOUT_MS));
        tokio::pin!(ready_timeout);
        let destroy = conn.as_ref().expect("just made").destroy.clone();
        'socket: loop {
            tokio::select! {
                _ = destroy.notified() => break,
                _ = &mut ready_timeout, if settle.is_some() => break,
                frame = outgoing.recv() => {
                    // This task has a writer of its own: there is always a next one.
                    let Some(frame) = frame else { break };
                    if let Err(err) = socket.write_all(&frame).await {
                        if settle.is_none() {
                            LOG.info(format!("Discord connection error: {err}"));
                        }
                        break;
                    }
                }
                read = socket.read(&mut chunk) => {
                    let n = match read {
                        Ok(0) => break,
                        Ok(n) => n,
                        Err(err) => {
                            if settle.is_none() {
                                LOG.info(format!("Discord connection error: {err}"));
                            }
                            break;
                        }
                    };
                    buf.extend_from_slice(&chunk[..n]);
                    let (frames, used) = match decode_frames(&buf) {
                        Ok(decoded) => decoded,
                        Err(message) => {
                            LOG.warn(format!("Error: {message}"));
                            break;
                        }
                    };
                    buf.drain(..used);
                    for f in frames {
                        if !self.on_frame(&mut conn, &write, &f, &mut settle) {
                            break 'socket;
                        }
                    }
                }
            }
        }
        // The socket's "close".
        drop(socket);
        if let Some(settle) = settle.take() {
            let _ = settle.send(false);
        }
        let mut st = self.shared.state.lock().unwrap();
        if st.socket.as_ref().is_some_and(|c| c.id == id) {
            st.socket = None;
            st.ready = false;
            st.sent.clear();
            st.send_timer = None;
            LOG.info("Discord connection closed");
            self.schedule_retry(&mut st);
        }
    }

    /// False: the socket is to be destroyed.
    fn on_frame(
        &self,
        conn: &mut Option<Conn>,
        write: &mpsc::UnboundedSender<Vec<u8>>,
        f: &Frame,
        settle: &mut Option<oneshot::Sender<bool>>,
    ) -> bool {
        if f.op == OP_PING {
            let _ = write.send(encode_frame(OP_PONG, &f.data));
            return true;
        }
        if f.op == OP_CLOSE {
            LOG.info(format!("Discord closed the connection: {}", json_stringify(&f.data)));
            return false;
        }
        if f.op != OP_FRAME {
            return true;
        }
        let data = &f.data;
        let (cmd, evt) = (data.get("cmd"), data.get("evt"));
        if cmd.and_then(Value::as_str) == Some("DISPATCH") && evt.and_then(Value::as_str) == Some("READY") {
            let mut st = self.shared.state.lock().unwrap();
            if st.closed {
                // settle(false): the socket is destroyed.
                return false;
            }
            if let Some(conn) = conn.take() {
                st.socket = Some(conn);
            }
            st.ready = true;
            st.sent.clear();
            LOG.info("Connected to Discord");
            if let Some(settle) = settle.take() {
                let _ = settle.send(true);
            }
            self.schedule_send(&mut st);
            return true;
        }
        if evt.and_then(Value::as_str) == Some("ERROR") {
            let command = match cmd {
                None | Some(Value::Null) => "a command".to_owned(),
                Some(cmd) => crate::js::string_of(cmd),
            };
            let message = match data.get("data").and_then(|d| d.get("message")) {
                None | Some(Value::Null) => json_stringify(&f.data),
                Some(message) => crate::js::string_of(message),
            };
            LOG.warn(format!("Discord refused {command}: {message}"));
        }
        true
    }
}
