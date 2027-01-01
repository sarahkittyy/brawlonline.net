//! Types for the accounts API (server/crates/accounts, `src/api.rs`; the page's types are in
//! launcher/src/accounts/types.ts).
//!
//! The launcher talks to it from Rust, not the page (no CORS, and the session tokens never reach the
//! renderer's storage). Endpoint names mirror the Slippi operations they replace: `createUserNew` ->
//! signup, `signInWithEmailAndPassword` -> login, `getUser` -> me, `userInitNetplay` -> netplay,
//! `userRename` -> rename.
//!
//! The server's answers (`AccountsMe`, `PlayerProfile`, `RoomList`, ... in the page's types) are
//! JSON the launcher only passes along, so they have no struct here: an answer stays the [`Js`]
//! value the server sent, with its keys in their order and the fields this version does not know.
//! What the launcher makes itself has a type: [`AccountsErrorBody`],
//! [`AccountsResult`], [`BugReportSent`], [`LauncherSearchStatus`].

use ppo_common::js_payload;
use ppo_common::js_value::JsValue;
use ppo_social::types::SearchFound;
use serde::ser::{SerializeMap, Serializer};
use serde::Serialize;
use serde_json::{Map, Value};

/// A JavaScript value the launcher only passes along: what JSON can carry, or `undefined`
/// (`Js(None)`), which the page can tell from `null`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Js(pub Option<Value>);

impl Js {
    pub const UNDEFINED: Js = Js(None);

    pub fn null() -> Js {
        Js(Some(Value::Null))
    }

    pub fn of(value: impl Into<Value>) -> Js {
        Js(Some(value.into()))
    }

    /// `payload[key]` of an endpoint's payload, as the bridge carries it (src/tauri/codec.ts): the
    /// field, or `undefined` when it is not there, is `undefined`, or the payload has no such own
    /// property (a primitive, a Date, a RegExp, a wrapper).
    pub fn field(payload: &Value, key: &str) -> Js {
        Js::from_js(js_payload::prop(&JsValue::from_wire(payload), key))
    }

    /// A value of the bridge's: `undefined` is `Js(None)`, anything else its wire form.
    fn from_js(value: JsValue) -> Js {
        if value.is_undefined() {
            Js::UNDEFINED
        } else {
            Js(Some(value.to_wire()))
        }
    }

    /// The value as JavaScript has it: the bridge's tags (`undefined`, NaN, a BigInt, a Date, a
    /// wrapper, a cycle, ...) read as what they stand for.
    pub fn js(&self) -> JsValue {
        self.0.as_ref().map_or(JsValue::Undefined, JsValue::from_wire)
    }

    pub fn is_undefined(&self) -> bool {
        self.js().is_undefined()
    }

    /// `value == null`: null or undefined.
    pub fn is_nullish(&self) -> bool {
        self.js().is_nullish()
    }

    /// `Boolean(value)` (NaN and 0n are false, a wrapper of false is true).
    pub fn truthy(&self) -> bool {
        js_payload::truthy(&self.js())
    }

    /// `String(value)`, which is also what a template string and a property key make of it.
    pub fn to_js_string(&self) -> String {
        js_payload::string_of(&self.js())
    }

    pub fn as_str(&self) -> Option<&str> {
        self.0.as_ref().and_then(Value::as_str)
    }

    /// `value[key]` where a field of an answer is read: the field of an object,
    /// `undefined` of any other value that has properties, and for `null` and `undefined` the
    /// TypeError's message.
    pub fn get(&self, key: &str) -> Result<Js, String> {
        match self.js() {
            JsValue::Undefined => Err(format!("Cannot read properties of undefined (reading '{key}')")),
            JsValue::Null => Err(format!("Cannot read properties of null (reading '{key}')")),
            value => Ok(Js::from_js(js_payload::prop(&value, key))),
        }
    }

    /// `const { key, ... } = value`: as [`Js::get`], with the message of a destructuring.
    pub fn destructure(&self, first_key: &str) -> Result<&Js, String> {
        match &self.0 {
            None => Err(format!("Cannot destructure property '{first_key}' of '(intermediate value)' as it is undefined.")),
            Some(Value::Null) => Err(format!("Cannot destructure property '{first_key}' of '(intermediate value)' as it is null.")),
            Some(_) => Ok(self),
        }
    }
}

impl From<Value> for Js {
    fn from(value: Value) -> Self {
        Js(Some(value))
    }
}

impl From<Option<Value>> for Js {
    fn from(value: Option<Value>) -> Self {
        Js(value)
    }
}

impl From<&str> for Js {
    fn from(value: &str) -> Self {
        Js(Some(Value::String(value.to_owned())))
    }
}

impl Serialize for Js {
    /// As the page's bridge writes it (src/tauri/codec.ts): `undefined` is `{ "$ppo": "undefined" }`.
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match &self.0 {
            Some(value) => value.serialize(serializer),
            None => ppo_ipc::js::undefined().serialize(serializer),
        }
    }
}

/// `void`: a result's `value` that is `undefined`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Undefined;

impl Serialize for Undefined {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        ppo_ipc::js::undefined().serialize(serializer)
    }
}

/// Error body: `{"error": {"code": "...", "message": "..."}}`.
#[derive(Debug, Clone, PartialEq)]
pub struct AccountsErrorBody {
    pub code: String,
    pub message: String,
    /// The `status` key: `None` when the object has none (an `internal` error), `Some(None)` when
    /// it is there and `undefined` (a request that got no answer), else the HTTP status.
    pub status: Option<Option<u16>>,
    /// Seconds to wait, from a 429's `Retry-After`.
    pub retry_after: Option<f64>,
}

impl AccountsErrorBody {
    /// `{ code: "internal", message }`: something other than the server's answer went wrong.
    pub fn internal(message: impl Into<String>) -> Self {
        Self { code: "internal".to_owned(), message: message.into(), status: None, retry_after: None }
    }

    /// `error.status`.
    pub fn http_status(&self) -> Option<u16> {
        self.status.flatten()
    }
}

impl Serialize for AccountsErrorBody {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("code", &self.code)?;
        map.serialize_entry("message", &self.message)?;
        match self.status {
            None => {}
            Some(None) => map.serialize_entry("status", &Undefined)?,
            Some(Some(status)) => map.serialize_entry("status", &status)?,
        }
        if let Some(retry_after) = self.retry_after {
            map.serialize_entry("retryAfter", &JsNumber(retry_after))?;
        }
        map.end()
    }
}

/// A number as JSON.stringify writes it (`17`, not `17.0`).
struct JsNumber(f64);

impl Serialize for JsNumber {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        ppo_ipc::js::number::serialize(&self.0, serializer)
    }
}

/// Results cross the IPC boundary as values, not thrown errors, so the renderer can show the
/// server's message as it is:
/// `{ ok: true; value: T } | { ok: false; error: AccountsErrorBody }`.
pub type AccountsResult<T = Js> = Result<T, AccountsErrorBody>;

/// An [`AccountsResult`] as the page gets it.
pub struct ResultPayload<'a, T>(pub &'a AccountsResult<T>);

impl<T: Serialize> Serialize for ResultPayload<'_, T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(2))?;
        match self.0 {
            Ok(value) => {
                map.serialize_entry("ok", &true)?;
                map.serialize_entry("value", value)?;
            }
            Err(error) => {
                map.serialize_entry("ok", &false)?;
                map.serialize_entry("error", error)?;
            }
        }
        map.end()
    }
}

/// An [`AccountsResult`] as the page gets it, as a value.
pub fn result_value<T: Serialize>(result: &AccountsResult<T>) -> Value {
    serde_json::to_value(ResultPayload(result)).expect("a result is JSON")
}

/// What a bug report got to the server: its id, and whether the logs zip went too (else why not).
#[derive(Debug, Clone, PartialEq)]
pub struct BugReportSent {
    /// As the server answered it (a number).
    pub id: Js,
    pub logs_sent: bool,
    pub logs_error: Option<String>,
}

impl Serialize for BugReportSent {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("id", &self.id)?;
        map.serialize_entry("logsSent", &self.logs_sent)?;
        if let Some(error) = &self.logs_error {
            map.serialize_entry("logsError", error)?;
        }
        map.end()
    }
}

/// `LauncherSearchStatus` (launcher/src/social/types.ts): the launcher's search as the server has it.
#[derive(Debug, Clone, PartialEq)]
pub enum LauncherSearchStatus {
    Searching,
    Found(SearchFound),
    None,
}

impl Serialize for LauncherSearchStatus {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = Map::new();
        match self {
            LauncherSearchStatus::Searching => {
                map.insert("state".into(), "searching".into());
            }
            LauncherSearchStatus::Found(found) => {
                map.insert("state".into(), "found".into());
                map.insert("found".into(), search_found_value(found));
            }
            LauncherSearchStatus::None => {
                map.insert("state".into(), "none".into());
            }
        }
        map.serialize(serializer)
    }
}

/// A `SearchFound` as `parseSearchFound` writes it: `type` first, `pair` only when there is one.
fn search_found_value(found: &SearchFound) -> Value {
    let mut out = Map::new();
    out.insert("type".into(), "search-found".into());
    if let Some(pair) = &found.pair {
        out.insert("pair".into(), Value::Number(pair.clone()));
    }
    out.insert("mode".into(), found.mode.clone().into());
    out.insert("game".into(), found.game.clone().into());
    let mut opponent = Map::new();
    opponent.insert("uid".into(), found.opponent.uid.clone().into());
    opponent.insert("displayName".into(), found.opponent.display_name.clone().into());
    opponent.insert("connectCode".into(), found.opponent.connect_code.clone().into());
    out.insert("opponent".into(), Value::Object(opponent));
    Value::Object(out)
}

/// `GET /v1/ranked/leaderboard`'s query, in the order `accounts_leaderboard`'s handler writes it.
#[derive(Debug, Clone, Default)]
pub struct LeaderboardQuery {
    pub limit: Js,
    pub after: Js,
    /// The position (1-based) the page starts at, instead of `after`.
    pub from: Js,
    pub q: Js,
    pub game: Js,
}

/// `GET /v1/me/matches`'s query. `mode` is a `MatchHistoryFilter`: "all", "ranked", "unranked"
/// (Unranked and Direct), "rooms" (rooms' games), "tournaments" (tournaments' sets) or "twos".
#[derive(Debug, Clone, Default)]
pub struct MatchHistoryQuery {
    pub mode: Js,
    pub limit: Js,
    pub before: Js,
    pub opponent: Js,
    pub matches: Js,
}

/// `GET /v1/changelogs`: `before` (ISO) leaves out the launcher's published after it; ignored with
/// `after`. `emissary`: EmissaryRecomp's patch notes too (Play plays with it), whatever `before` says.
#[derive(Debug, Clone, Default)]
pub struct ChangelogPageQuery {
    pub limit: Js,
    pub before: Js,
    pub after: Js,
    pub emissary: Js,
}

/// `GET /v1/rulesets`'s query.
#[derive(Debug, Clone, Default)]
pub struct BrowseRulesetsQuery {
    pub q: Js,
    pub game: Js,
    pub limit: Js,
    pub after: Js,
}

/// Codes that mean the stored session is gone and the user has to log in again.
pub const SESSION_EXPIRED_CODES: [&str; 2] = ["unauthorized", "no_session"];
