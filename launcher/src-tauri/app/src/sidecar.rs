//! The launcher's old main process (Electron, no window), run beside this one while the port is
//! under way: launcher/src/tauri/sidecar/main.ts. It answers every endpoint that Rust does not have
//! yet. One JSON message per line over a local socket.

use crate::env::AppEnv;
use anyhow::{anyhow, Context, Result};
use interprocess::local_socket::tokio::prelude::*;
use interprocess::local_socket::{GenericFilePath, ListenerOptions};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot, watch};

/// How long a call waits for the old main process to come up (it loads 2 MB of JavaScript first).
const READY_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Deserialize)]
pub struct Ready {
    pub channels: HashSet<String>,
    #[serde(rename = "sendChannels")]
    pub send_channels: HashSet<String>,
    pub version: String,
}

type Reply = Result<Value, String>;

pub struct Sidecar {
    outgoing: mpsc::UnboundedSender<String>,
    pending: Mutex<HashMap<u64, oneshot::Sender<Reply>>>,
    next_id: AtomicU64,
    ready: watch::Receiver<Option<Arc<Ready>>>,
    /// True once the process has ended.
    gone: watch::Receiver<bool>,
}

/// What the old main process tells this one besides its answers.
pub enum Told {
    /// An event for the page's windows.
    Event(String, Vec<Value>),
    /// It is quitting by itself (`app.quit()` from one of its modules: the updater's install).
    Quitting { for_update: bool },
}

/// One of this process's log lines, for the old main process to write (applog.rs).
#[derive(serde::Serialize)]
pub struct StartLine {
    pub level: &'static str,
    pub text: String,
}

fn socket_path() -> String {
    let id = std::process::id();
    if cfg!(windows) {
        format!(r"\\.\pipe\ppo-sidecar-{id}")
    } else {
        std::env::temp_dir().join(format!("ppo-sidecar-{id}.sock")).to_string_lossy().into_owned()
    }
}

/// The old main process's command line, environment and folder.
fn command(env: &AppEnv, start_lines: &[StartLine]) -> std::process::Command {
    let mut command = std::process::Command::new(&env.electron);
    command
        .arg(&env.sidecar_dir)
        .current_dir(&env.launcher_dir)
        .env("PPO_SIDECAR_USER_DATA", &env.user_data_dir)
        .env("PPO_ASSET_CACHE", &env.asset_cache_root)
        // main.ts: `log.transports.file.level`, and the lines it logs about its first steps.
        .env("PPO_SIDECAR_LOG_LEVEL", env.file_log_level)
        .env("PPO_SIDECAR_START_LINES", serde_json::to_string(start_lines).unwrap_or_default())
        .env("NODE_ENV", "production")
        .env_remove("ELECTRON_RUN_AS_NODE");
    command
}

/// How long a second start waits for its old main process to install the modules and end.
const SECOND_INSTANCE_WAIT: Duration = Duration::from_secs(60);

/// A second start of the launcher, which has handed its command line to the first: main.ts goes on
/// after its `app.quit()` and installs the modules before the quit ends the process (they log their
/// first lines to main.log, the Hardware Acceleration warning among them). The old main process does
/// that here, in its "second instance" mode, and is waited for.
pub fn run_second_instance(env: &AppEnv, start_lines: &[StartLine]) {
    let mut command = command(env, start_lines);
    command.env("PPO_SIDECAR_SECOND_INSTANCE", "1");
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(err) => {
            log::error!("The launcher's main process did not start: {err}");
            return;
        }
    };
    let started = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) | Err(_) => return,
            Ok(None) if started.elapsed() > SECOND_INSTANCE_WAIT => {
                log::error!("The launcher's main process did not end: stopping it");
                let _ = child.kill();
                let _ = child.wait();
                return;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

impl Sidecar {
    /// Starts the process. `on_told` gets each event it sends to the page's windows, and the news
    /// that it quits. `start_lines`: the lines main.ts logs once its modules are installed, which
    /// the process writes at that place.
    pub fn start(env: &AppEnv, start_lines: Vec<StartLine>, on_told: impl Fn(Told) + Send + Sync + 'static) -> Arc<Self> {
        let (outgoing, mut to_write) = mpsc::unbounded_channel::<String>();
        let (ready_tx, ready) = watch::channel(None);
        let (gone_tx, gone) = watch::channel(false);
        let sidecar = Arc::new(Self { outgoing, pending: Mutex::new(HashMap::new()), next_id: AtomicU64::new(1), ready, gone });

        let this = sidecar.clone();
        let env = env.clone();
        tauri::async_runtime::spawn(async move {
            // (The socket and the process belong to the async runtime: made here, inside it.)
            let path = socket_path();
            let started = (|| -> Result<_> {
                #[cfg(unix)]
                let _ = std::fs::remove_file(&path);
                let name = path.as_str().to_fs_name::<GenericFilePath>()?;
                let listener = ListenerOptions::new().name(name).create_tokio().context("the sidecar's socket")?;
                let mut command = tokio::process::Command::from(command(&env, &start_lines));
                command.env("PPO_SIDECAR_PIPE", &path).kill_on_drop(true);
                let child = command.spawn().with_context(|| format!("starting {}", env.electron.display()))?;
                Ok((listener, child))
            })();
            let (listener, mut child) = match started {
                Ok(started) => started,
                Err(err) => {
                    log::error!("The launcher's main process did not start: {err:#}");
                    let _ = gone_tx.send(true);
                    return;
                }
            };
            let connection = tokio::select! {
                connection = listener.accept() => connection,
                status = child.wait() => {
                    log::error!("The sidecar ended before it connected: {status:?}");
                    let _ = gone_tx.send(true);
                    return;
                }
            };
            let connection = match connection {
                Ok(connection) => connection,
                Err(err) => {
                    log::error!("The sidecar did not connect: {err}");
                    let _ = child.start_kill();
                    let _ = child.wait().await;
                    let _ = gone_tx.send(true);
                    return;
                }
            };
            let (reader, mut writer) = connection.split();
            tauri::async_runtime::spawn(async move {
                while let Some(line) = to_write.recv().await {
                    if writer.write_all(line.as_bytes()).await.is_err() || writer.write_all(b"\n").await.is_err() {
                        break;
                    }
                }
            });
            let mut lines = BufReader::new(reader).lines();
            loop {
                tokio::select! {
                    line = lines.next_line() => match line {
                        Ok(Some(line)) => this.on_line(&line, &ready_tx, &on_told),
                        _ => break,
                    },
                    _ = child.wait() => break,
                }
            }
            // Calls still waiting fail now instead of never.
            for (_, waiter) in this.pending.lock().unwrap().drain() {
                let _ = waiter.send(Err("Error: the launcher's main process stopped".into()));
            }
            let _ = ready_tx.send(None);
            // Its line closed: the process is ending (its `quit` listeners still run), or has ended.
            match tokio::time::timeout(Duration::from_secs(30), child.wait()).await {
                Ok(status) => log::info!("The sidecar is gone: {status:?}"),
                Err(_) => {
                    log::error!("The sidecar closed its line and did not end: stopping it");
                    let _ = child.start_kill();
                    let _ = child.wait().await;
                }
            }
            let _ = gone_tx.send(true);
        });
        sidecar
    }

    fn on_line(&self, line: &str, ready_tx: &watch::Sender<Option<Arc<Ready>>>, on_told: &(impl Fn(Told) + ?Sized)) {
        let Ok(mut message) = serde_json::from_str::<Value>(line) else {
            log::warn!("The sidecar sent a line that is not JSON: {line:.200}");
            return;
        };
        match message.get("type").and_then(Value::as_str) {
            Some("ready") => match serde_json::from_value::<Ready>(message) {
                Ok(ready) => {
                    log::info!("The sidecar is ready: launcher {}, {} endpoints", ready.version, ready.channels.len());
                    let _ = ready_tx.send(Some(Arc::new(ready)));
                }
                Err(err) => log::error!("The sidecar's ready message: {err}"),
            },
            Some("event") => {
                let channel = message.get("channel").and_then(Value::as_str).unwrap_or_default().to_string();
                let args = match message.get_mut("args").map(Value::take) {
                    Some(Value::Array(args)) => args,
                    _ => Vec::new(),
                };
                on_told(Told::Event(channel, args));
            }
            Some("quitting") => {
                on_told(Told::Quitting { for_update: message.get("forUpdate").and_then(Value::as_bool) == Some(true) });
            }
            _ => {
                let Some(id) = message.get("id").and_then(Value::as_u64) else { return };
                let Some(waiter) = self.pending.lock().unwrap().remove(&id) else { return };
                let reply = if message.get("ok").and_then(Value::as_bool) == Some(true) {
                    Ok(message.get_mut("value").map(Value::take).unwrap_or(Value::Null))
                } else {
                    Err(message.get("error").and_then(Value::as_str).unwrap_or("Error").to_string())
                };
                let _ = waiter.send(reply);
            }
        }
    }

    /// What the process has handlers for, once it is up.
    pub async fn ready(&self) -> Result<Arc<Ready>> {
        let mut ready = self.ready.clone();
        let wait = async {
            loop {
                if let Some(ready) = ready.borrow_and_update().clone() {
                    return Ok(ready);
                }
                if ready.changed().await.is_err() {
                    return Err(anyhow!("the launcher's main process stopped"));
                }
            }
        };
        tokio::time::timeout(READY_TIMEOUT, wait).await.map_err(|_| anyhow!("the launcher's main process did not start"))?
    }

    async fn request(&self, mut message: Value) -> Reply {
        self.ready().await.map_err(|err| format!("Error: {err}"))?;
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        message["id"] = json!(id);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(id, tx);
        if self.outgoing.send(message.to_string()).is_err() {
            self.pending.lock().unwrap().remove(&id);
            return Err("Error: the launcher's main process stopped".into());
        }
        rx.await.unwrap_or_else(|_| Err("Error: the launcher's main process stopped".into()))
    }

    /// `ipcRenderer.invoke`: the handler's answer (already `{ result, payloadHash }`), or the thrown
    /// value's text.
    pub async fn invoke(&self, channel: &str, payload: Value) -> Reply {
        self.request(json!({ "type": "invoke", "channel": channel, "payload": payload })).await
    }

    pub async fn send_sync(&self, channel: &str, args: Vec<Value>) -> Reply {
        self.request(json!({ "type": "sendSync", "channel": channel, "args": args })).await
    }

    pub fn send(&self, channel: &str, args: Vec<Value>) {
        let _ = self.outgoing.send(json!({ "type": "send", "channel": channel, "args": args }).to_string());
    }

    /// One of this process's log lines, for the process's main.log (applog.rs). It waits in the
    /// line until the process has connected.
    pub fn log_line(&self, level: &str, scope: &str, text: &str) {
        let _ = self.outgoing.send(json!({ "type": "log", "level": level, "scope": scope, "text": text }).to_string());
    }

    /// Has the process quit as `app.quit()` does (its `before-quit`, `will-quit` and `quit`
    /// listeners run). Asked again while it quits, it is Electron's second `app.quit()`.
    pub fn quit(&self) {
        let _ = self.outgoing.send(json!({ "type": "quit" }).to_string());
    }

    pub fn is_gone(&self) -> bool {
        *self.gone.borrow()
    }

    /// Until the process has ended.
    pub async fn gone(&self) {
        let mut gone = self.gone.clone();
        while !*gone.borrow_and_update() {
            if gone.changed().await.is_err() {
                return;
            }
        }
    }
}
