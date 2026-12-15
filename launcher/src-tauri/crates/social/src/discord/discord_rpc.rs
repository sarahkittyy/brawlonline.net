//! social/discord/discord_rpc.ts.
//!
//! The Discord app's local RPC (its IPC socket: a named pipe on Windows, a Unix socket elsewhere):
//! a handshake with the application id, then SET_ACTIVITY frames. Each frame is a little-endian
//! opcode and length, then JSON. Nothing goes over the network: the Discord app on this computer
//! shows the activity on the player's profile. Without a Discord app running, nothing happens; the
//! client tries again every RETRY_MS while there is an activity to show.

use crate::js::json_stringify;
use ppo_common::js_payload;
use ppo_common::js_value::{JsObject, JsValue};
use ppo_ipc::IpcError;
use futures::future::BoxFuture;
use ppo_common::js::timeout_duration;
use ppo_core::Scope;
use serde_json::{json, Value};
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

/// `path.posix.join(...parts)`: ppo-common's.
fn posix_join(parts: &[&str]) -> String {
    ppo_common::node_path::Flavor::Posix.join(parts)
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
/// A value that is not text (nor null or undefined) throws as `s.trim()` does, with the shipped
/// bundle's name for `s` (`n`: the minifier's).
fn text(s: &JsValue, max: usize) -> Result<Option<String>, IpcError> {
    let s = match s {
        JsValue::Undefined | JsValue::Null => return Ok(None),
        JsValue::String(s) => s,
        _ => return Err(js_payload::type_error("n.trim is not a function")),
    };
    let chars: Vec<char> = ppo_common::js::trim(s).chars().collect();
    if chars.len() < 2 {
        return Ok(None);
    }
    Ok(Some(if chars.len() > max { chars[..max - 1].iter().collect::<String>() + "…" } else { chars.into_iter().collect() }))
}

/// The SET_ACTIVITY `activity` for an activity (Discord's field names and limits), for any value
/// the page gave (a truthy one: the caller checks): its fields read as JavaScript reads them, the
/// values passed on where wireActivity passes them on, and its TypeErrors.
pub fn wire_activity(a: &JsValue) -> Result<JsValue, IpcError> {
    let get = |key: &str| js_payload::prop(a, key);
    let mut assets = JsObject::new();
    assets.set("large_image", get("largeImage"));
    if let Some(large_text) = text(&get("largeText"), 128)? {
        assets.set("large_text", JsValue::String(large_text));
    }
    let small_image = get("smallImage");
    if js_payload::truthy(&small_image) {
        assets.set("small_image", small_image);
        if let Some(small_text) = text(&get("smallText"), 128)? {
            assets.set("small_text", JsValue::String(small_text));
        }
    }
    let mut out = JsObject::new();
    out.set("type", JsValue::Number(0.0));
    // The member list says the details ("Playing Ranked · vs Peachy"), not the app's name.
    out.set("status_display_type", JsValue::Number(2.0));
    out.set("assets", JsValue::Object(assets));
    out.set("instance", JsValue::Bool(false));
    if let Some(details) = text(&get("details"), 128)? {
        out.set("details", JsValue::String(details));
    }
    if let Some(state) = text(&get("state"), 128)? {
        out.set("state", JsValue::String(state));
    }
    if let JsValue::Number(started_at) = get("startedAt") {
        if started_at.is_finite() {
            let mut timestamps = JsObject::new();
            timestamps.set("start", JsValue::Number((started_at / 1000.0).floor()));
            out.set("timestamps", JsValue::Object(timestamps));
        }
    }
    let party = get("party");
    if js_payload::truthy(&party) {
        let (size, max) = (js_payload::prop(&party, "size"), js_payload::prop(&party, "max"));
        if js_compare::greater(&size, &JsValue::Number(0.0)) && js_compare::greater_or_equal(&max, &size) {
            let mut wire = JsObject::new();
            wire.set("id", JsValue::String("brawl-online".into()));
            wire.set("size", JsValue::Array(vec![size, max]));
            out.set("party", JsValue::Object(wire));
        }
    }
    // `(a.buttons ?? []).map(...)`: only a list has `map` here (a typed array's is not ported).
    let buttons = match get("buttons") {
        JsValue::Undefined | JsValue::Null => Vec::new(),
        JsValue::Array(items) => items,
        _ => return Err(js_payload::type_error("(n.buttons ?? []).map is not a function")),
    };
    let mut kept = Vec::new();
    // (map and filter skip a list's holes; the bridge sends a hole as undefined, which throws here.)
    for b in &buttons {
        let label = text(&js_payload::read(b, "label")?, 32)?;
        let url = js_payload::prop(b, "url");
        // `/^https:\/\//.test(b.url) && b.url.length <= 512`: the test reads String(url); a list's length
        // is its items', a text's its UTF-16 length, anything else's undefined (never <= 512).
        let length = match &url {
            JsValue::String(s) => Some(ppo_common::js::length(s) as f64),
            JsValue::Array(items) => Some(items.len() as f64),
            _ => None,
        };
        if let Some(label) = label {
            if js_payload::string_of(&url).starts_with("https://") && length.is_some_and(|n| n <= 512.0) {
                let mut button = JsObject::new();
                button.set("label", JsValue::String(label));
                button.set("url", url);
                kept.push(JsValue::Object(button));
            }
        }
    }
    kept.truncate(2);
    if !kept.is_empty() {
        out.set("buttons", JsValue::Array(kept));
    }
    Ok(JsValue::Object(out))
}

/// JavaScript's `>` and `>=` (IsLessThan, with ToPrimitive's number hint) for the values a payload
/// carries: two texts compare by UTF-16 code units, a BigInt with a text through StringToBigInt,
/// the rest as numbers (a BigInt exactly against a number), NaN never.
mod js_compare {
    use ppo_common::js_payload;
    use ppo_common::js_value::JsValue;
    use std::cmp::Ordering;

    enum Prim {
        Num(f64),
        Str(String),
        Big(i128),
    }

    fn primitive(v: &JsValue) -> Prim {
        if let Some(inner) = js_payload::wrapped(v) {
            return primitive(&inner);
        }
        match v {
            JsValue::Undefined => Prim::Num(f64::NAN),
            JsValue::Null => Prim::Num(0.0),
            JsValue::Bool(b) => Prim::Num(if *b { 1.0 } else { 0.0 }),
            JsValue::Number(n) => Prim::Num(*n),
            JsValue::String(s) => Prim::Str(s.clone()),
            JsValue::Date(ms) => Prim::Num(*ms),
            _ if js_payload::is_bigint(v) => Prim::Big(js_payload::string_of(v).parse().unwrap_or(0)),
            other => Prim::Str(js_payload::string_of(other)),
        }
    }

    /// StringToBigInt: decimal with a sign, or 0x / 0o / 0b; spaces around; "" is 0.
    fn string_to_bigint(s: &str) -> Option<i128> {
        let s = ppo_common::js::trim(s);
        if s.is_empty() {
            return Some(0);
        }
        let lower = s.get(..2).map(str::to_ascii_lowercase);
        let radix = match lower.as_deref() {
            Some("0x") => 16,
            Some("0o") => 8,
            Some("0b") => 2,
            _ => 10,
        };
        if radix == 10 {
            let digits = s.strip_prefix(['+', '-']).unwrap_or(s);
            return (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().ok()).flatten();
        }
        let digits = &s[2..];
        (!digits.is_empty()).then(|| i128::from_str_radix(digits, radix).ok()).flatten()
    }

    fn number(p: Prim) -> Prim {
        match p {
            Prim::Str(s) => Prim::Num(ppo_common::js::string_to_number(&s)),
            other => other,
        }
    }

    fn big_vs_number(big: i128, n: f64) -> Option<Ordering> {
        if n.is_nan() {
            return None;
        }
        if n.is_infinite() {
            return Some(if n > 0.0 { Ordering::Less } else { Ordering::Greater });
        }
        let floor = n.floor();
        match (big as f64).partial_cmp(&floor)? {
            Ordering::Equal if (floor as i128) == big => Some(if n > floor { Ordering::Less } else { Ordering::Equal }),
            other => Some(other),
        }
    }

    /// The order of `a` against `b`; None where IsLessThan is undefined.
    fn order(a: &JsValue, b: &JsValue) -> Option<Ordering> {
        match (primitive(a), primitive(b)) {
            (Prim::Str(x), Prim::Str(y)) => Some(x.encode_utf16().cmp(y.encode_utf16())),
            (Prim::Big(x), Prim::Str(y)) => Some(x.cmp(&string_to_bigint(&y)?)),
            (Prim::Str(x), Prim::Big(y)) => Some(string_to_bigint(&x)?.cmp(&y)),
            (x, y) => match (number(x), number(y)) {
                (Prim::Num(x), Prim::Num(y)) => x.partial_cmp(&y),
                (Prim::Big(x), Prim::Num(y)) => big_vs_number(x, y),
                (Prim::Num(x), Prim::Big(y)) => big_vs_number(y, x).map(Ordering::reverse),
                (Prim::Big(x), Prim::Big(y)) => Some(x.cmp(&y)),
                _ => None,
            },
        }
    }

    /// `a > b`
    pub fn greater(a: &JsValue, b: &JsValue) -> bool {
        order(a, b) == Some(Ordering::Greater)
    }

    /// `a >= b`
    pub fn greater_or_equal(a: &JsValue, b: &JsValue) -> bool {
        matches!(order(a, b), Some(Ordering::Greater | Ordering::Equal))
    }
}

/// `JSON.stringify(value)` of a value made by wire_activity: V8's TypeError for a BigInt in it.
fn stringify(value: &JsValue) -> Result<String, IpcError> {
    match js_payload::json_failure(value) {
        Some(err) => Err(err),
        None => Ok(ppo_common::js_json::stringify(value).unwrap_or_default()),
    }
}

/// An error nothing catches (thrown in a timer): electron-log's handler writes it on the unscoped
/// log (and shows its error box, which is the app's: not shown here).
fn uncaught(err: &IpcError) {
    Scope::new("").error(format!("Unhandled {}", err.js_string()));
}

pub fn encode_frame(op: u32, payload: &Value) -> Vec<u8> {
    encode_frame_text(op, &json_stringify(payload))
}

/// A frame of a body already written as JSON.
fn encode_frame_text(op: u32, body: &str) -> Vec<u8> {
    let body = body.as_bytes();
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
    /// What should show, as the page gave it (none: undefined; a falsy value is nothing).
    wanted: Option<JsValue>,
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

    /// Shows `activity` on the player's Discord profile (a falsy value, null: clears it). Any value
    /// the page gave is kept as it came; what it makes is wireActivity's when it is sent.
    pub fn set_activity(&self, activity: JsValue) {
        let mut st = self.shared.state.lock().unwrap();
        if st.closed {
            return;
        }
        let some = js_payload::truthy(&activity);
        st.wanted = Some(activity);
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
        // Thrown in the original's timer, with nothing to catch it: the send is not made.
        let sent = (|| {
            let activity = match st.wanted.as_ref().filter(|wanted| js_payload::truthy(wanted)) {
                Some(wanted) => Some(wire_activity(wanted)?),
                None => None,
            };
            let json = match &activity {
                Some(activity) => stringify(activity)?,
                None => String::new(),
            };
            if json == st.sent {
                return Ok(None);
            }
            let mut args = JsObject::new();
            args.set("pid", JsValue::Number(f64::from(self.shared.opts.pid.unwrap_or_else(std::process::id))));
            if let Some(activity) = activity {
                args.set("activity", activity);
            }
            let mut frame = JsObject::new();
            frame.set("cmd", JsValue::String("SET_ACTIVITY".into()));
            frame.set("nonce", JsValue::String((st.nonce + 1).to_string()));
            frame.set("args", JsValue::Object(args));
            Ok::<_, IpcError>(Some((json, encode_frame_text(OP_FRAME, &stringify(&JsValue::Object(frame))?))))
        })();
        match sent {
            Ok(Some((json, frame))) => {
                st.nonce += 1;
                let _ = conn.write.send(frame);
                st.sent = json;
                st.last_send_at = self.now();
            }
            Ok(None) => {}
            Err(err) => uncaught(&err),
        }
    }

    fn schedule_retry(&self, st: &mut State) {
        if st.closed || st.retry_timer.is_some() || !st.wanted.as_ref().is_some_and(js_payload::truthy) {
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
