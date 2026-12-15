//! The launcher's IPC, as the page sees it through `window.electron` (launcher/src/utils/ipc.ts).
//!
//! * A **main endpoint** (`makeEndpoint.main(name, …)`) has one handler here; the page invokes it and
//!   waits for the answer. [`Registry::handle`] registers it.
//! * A **renderer endpoint** (`makeEndpoint.renderer(name, …)`) is an event sent to every window.
//!   [`Events::emit`] sends it.
//! * A few **sync** channels (`ipcRenderer.sendSync`) answer while the page waits.
//!   [`Registry::handle_sync`] registers them.
//!
//! Channel names and payload shapes are those of the TypeScript `ipc.ts` files, unchanged: the page is
//! the same bundle the Electron launcher runs.
//!
//! This crate has no Tauri in it, so the crates that hold the endpoints build and test without it.

pub mod js;

use futures::future::BoxFuture;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::sync::Arc;

/// A handler's failure, as Electron gives it to the page: `ipcRenderer.invoke` rejects with
/// `Error invoking remote method '<channel>': <name>: <message>`, where `<name>: <message>` is the
/// thrown value's `toString()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IpcError {
    /// The thrown error's `name`: "Error" unless the TypeScript class set its own.
    pub name: String,
    pub message: String,
    /// The thrown value when it is no Error but an object or an array (the database worker's
    /// `{ code }`), as JSON: utils/ipc.ts logs it with `log.error(err)`, which electron-log writes
    /// with `util.inspect` (`ppo_platform::log::ipc_rejection_line`), where the page gets its
    /// `String()` (`message`, "[object Object]").
    pub thrown: Option<Value>,
}

impl IpcError {
    pub fn new(message: impl Into<String>) -> Self {
        Self { name: "Error".into(), message: message.into(), thrown: None }
    }

    pub fn named(name: impl Into<String>, message: impl Into<String>) -> Self {
        Self { name: name.into(), message: message.into(), thrown: None }
    }

    /// A thrown value that is no Error (see [`IpcError::thrown`]): its `String()` is `message`.
    pub fn thrown_value(message: impl Into<String>, value: Value) -> Self {
        Self { name: String::new(), message: message.into(), thrown: Some(value) }
    }

    /// `String(err)` of the JavaScript error this stands for.
    pub fn js_string(&self) -> String {
        if self.message.is_empty() {
            self.name.clone()
        } else if self.name.is_empty() {
            self.message.clone()
        } else {
            format!("{}: {}", self.name, self.message)
        }
    }
}

impl fmt::Display for IpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.js_string())
    }
}

impl std::error::Error for IpcError {}

impl From<serde_json::Error> for IpcError {
    fn from(err: serde_json::Error) -> Self {
        IpcError::new(err.to_string())
    }
}

pub type IpcResult<T> = Result<T, IpcError>;

type Handler = Arc<dyn Fn(Value) -> BoxFuture<'static, IpcResult<Value>> + Send + Sync>;
type SyncHandler = Arc<dyn Fn() -> IpcResult<Value> + Send + Sync>;
type SendHandler = Arc<dyn Fn(Vec<Value>) + Send + Sync>;

/// Every endpoint handled in Rust. Built once at start, then shared.
#[derive(Default, Clone)]
pub struct Registry {
    handlers: HashMap<String, Handler>,
    sync_handlers: HashMap<String, SyncHandler>,
    send_handlers: HashMap<String, SendHandler>,
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }

    /// The handler of a main endpoint (`ipc_x.main!.handle(...)`). Panics on a second handler for
    /// the same channel: in TypeScript `makeEndpoint` throws on a duplicate name.
    pub fn handle<I, O, F, Fut>(&mut self, channel: &str, handler: F)
    where
        I: DeserializeOwned + Send + 'static,
        O: Serialize + 'static,
        F: Fn(I) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = IpcResult<O>> + Send + 'static,
    {
        let handler = Arc::new(handler);
        let name = channel.to_string();
        let boxed: Handler = Arc::new(move |payload: Value| {
            let handler = handler.clone();
            let name = name.clone();
            Box::pin(async move {
                let input: I = serde_json::from_value(js::plain(payload))
                    .map_err(|err| IpcError::new(format!("{name}: the payload is not what the endpoint takes: {err}")))?;
                let output = handler(input).await?;
                Ok(serde_json::to_value(output)?)
            })
        });
        self.insert(channel, boxed);
    }

    /// The handler of a main endpoint that takes its payload as JavaScript had it: the value as the
    /// bridge sent it, not made [`js::plain`]. `undefined` stays `{"$ppo":"undefined"}` at the top
    /// (no payload, or `undefined`), as an object's property and in a list, apart from `null`, as
    /// Electron's structured clone keeps them apart; read it with `ppo_common::js_value::JsValue::from_wire`.
    pub fn handle_wire<O, F, Fut>(&mut self, channel: &str, handler: F)
    where
        O: Serialize + 'static,
        F: Fn(Value) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = IpcResult<O>> + Send + 'static,
    {
        let handler = Arc::new(handler);
        let boxed: Handler = Arc::new(move |payload: Value| {
            let handler = handler.clone();
            Box::pin(async move {
                let output = handler(payload).await?;
                Ok(serde_json::to_value(output)?)
            })
        });
        self.insert(channel, boxed);
    }

    fn insert(&mut self, channel: &str, boxed: Handler) {
        if self.handlers.insert(channel.to_string(), boxed).is_some() {
            panic!("Attempt to register duplicate endpoint with name {channel}");
        }
    }

    /// The answer of an `ipcRenderer.sendSync(channel)`.
    pub fn handle_sync<O, F>(&mut self, channel: &str, handler: F)
    where
        O: Serialize,
        F: Fn() -> IpcResult<O> + Send + Sync + 'static,
    {
        let boxed: SyncHandler = Arc::new(move || Ok(serde_json::to_value(handler()?)?));
        if self.sync_handlers.insert(channel.to_string(), boxed).is_some() {
            panic!("Attempt to register duplicate sync endpoint with name {channel}");
        }
    }

    /// The listener of an `ipcRenderer.send(channel, ...args)`: nothing goes back.
    pub fn on_send<F>(&mut self, channel: &str, handler: F)
    where
        F: Fn(Vec<Value>) + Send + Sync + 'static,
    {
        if self.send_handlers.insert(channel.to_string(), Arc::new(handler)).is_some() {
            panic!("Attempt to register duplicate send listener with name {channel}");
        }
    }

    pub fn has(&self, channel: &str) -> bool {
        self.handlers.contains_key(channel)
    }

    pub fn has_sync(&self, channel: &str) -> bool {
        self.sync_handlers.contains_key(channel)
    }

    pub fn has_send(&self, channel: &str) -> bool {
        self.send_handlers.contains_key(channel)
    }

    /// The channels with a handler, sorted.
    pub fn channels(&self) -> Vec<String> {
        let mut names: Vec<String> = self.handlers.keys().cloned().collect();
        names.sort();
        names
    }

    /// Runs the channel's handler, or `None` when Rust has none for it.
    pub fn invoke(&self, channel: &str, payload: Value) -> Option<BoxFuture<'static, IpcResult<Value>>> {
        self.handlers.get(channel).map(|handler| handler(payload))
    }

    pub fn invoke_sync(&self, channel: &str) -> Option<IpcResult<Value>> {
        self.sync_handlers.get(channel).map(|handler| handler())
    }

    /// True when a listener took it.
    pub fn send(&self, channel: &str, args: Vec<Value>) -> bool {
        match self.send_handlers.get(channel) {
            Some(handler) => {
                handler(args);
                true
            }
            None => false,
        }
    }
}

/// Where events for the page go: every window (utils/ipc.ts `notifyAll`).
pub trait EventSink: Send + Sync {
    fn emit(&self, channel: &str, payload: Value);
}

/// The sender of renderer endpoints (`ipc_xEvent.main!.trigger(payload)`).
#[derive(Clone)]
pub struct Events(Arc<dyn EventSink>);

impl Events {
    pub fn new(sink: Arc<dyn EventSink>) -> Self {
        Self(sink)
    }

    pub fn emit<T: Serialize>(&self, channel: &str, payload: T) {
        match serde_json::to_value(payload) {
            Ok(value) => self.0.emit(channel, value),
            Err(err) => panic!("{channel}: the event's payload does not serialize: {err}"),
        }
    }
}

/// An [`EventSink`] that keeps what it was sent, for tests.
#[derive(Default)]
pub struct RecordedEvents(std::sync::Mutex<Vec<(String, Value)>>);

impl RecordedEvents {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn take(&self) -> Vec<(String, Value)> {
        std::mem::take(&mut self.0.lock().unwrap())
    }
}

impl EventSink for RecordedEvents {
    fn emit(&self, channel: &str, payload: Value) {
        self.0.lock().unwrap().push((channel.to_string(), payload));
    }
}

/// `{ success: true }` (utils/ipc.ts `SuccessPayload`).
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
pub struct Success {
    pub success: bool,
}

impl Success {
    pub const OK: Success = Success { success: true };
}

/// `{}` (utils/ipc.ts `EmptyPayload`), for an endpoint that takes or returns nothing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize, Serialize)]
pub struct Empty {}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use serde_json::json;

    #[derive(Deserialize)]
    struct In {
        path: String,
    }

    #[derive(Serialize)]
    struct Out {
        length: usize,
    }

    #[tokio::test]
    async fn a_handler_takes_and_returns_json() {
        let mut registry = Registry::new();
        registry.handle("length", |input: In| async move { Ok(Out { length: input.path.len() }) });
        let answer = registry.invoke("length", json!({ "path": "abc" })).unwrap().await.unwrap();
        assert_eq!(answer, json!({ "length": 3 }));
        assert!(registry.invoke("other", json!({})).is_none());
    }

    #[tokio::test]
    async fn a_failure_reads_as_the_javascript_error_would() {
        let mut registry = Registry::new();
        registry.handle("fails", |_: Empty| async move { Err::<Empty, _>(IpcError::new("no disc")) });
        registry.handle("named", |_: Empty| async move { Err::<Empty, _>(IpcError::named("GamesError", "gone")) });
        let err = registry.invoke("fails", json!({})).unwrap().await.unwrap_err();
        assert_eq!(err.js_string(), "Error: no disc");
        let err = registry.invoke("named", json!({})).unwrap().await.unwrap_err();
        assert_eq!(err.js_string(), "GamesError: gone");
    }

    #[test]
    fn events_reach_the_sink() {
        let recorded = RecordedEvents::new();
        let events = Events::new(recorded.clone());
        events.emit("progress", json!({ "percent": 40 }));
        assert_eq!(recorded.take(), vec![("progress".to_string(), json!({ "percent": 40 }))]);
    }

    #[tokio::test]
    async fn a_wire_handler_tells_undefined_from_null() {
        let mut registry = Registry::new();
        registry.handle_wire("wire", |payload: Value| async move { Ok(payload) });
        registry.handle("plain", |payload: Value| async move { Ok(payload) });
        let cases = [
            js::undefined(),
            Value::Null,
            json!({ "a": { "$ppo": "undefined" }, "b": null, "list": [{ "$ppo": "undefined" }, null] }),
            json!({ "$ppo": "object", "v": { "$ppo": "undefined" } }),
        ];
        for payload in cases {
            let wire = registry.invoke("wire", payload.clone()).unwrap().await.unwrap();
            assert_eq!(wire, payload);
            let plain = registry.invoke("plain", payload.clone()).unwrap().await.unwrap();
            assert_eq!(plain, js::plain(payload));
        }
        assert_eq!(registry.channels(), ["plain", "wire"]);
    }

    #[test]
    #[should_panic(expected = "duplicate endpoint")]
    fn a_second_wire_handler_for_a_channel_is_refused() {
        let mut registry = Registry::new();
        registry.handle("x", |_: Empty| async move { Ok(Empty {}) });
        registry.handle_wire("x", |_: Value| async move { Ok(Empty {}) });
    }

    #[test]
    #[should_panic(expected = "duplicate endpoint")]
    fn a_second_handler_for_a_channel_is_refused() {
        let mut registry = Registry::new();
        registry.handle("x", |_: Empty| async move { Ok(Empty {}) });
        registry.handle("x", |_: Empty| async move { Ok(Empty {}) });
    }
}
