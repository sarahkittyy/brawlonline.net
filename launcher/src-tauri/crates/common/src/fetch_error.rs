//! utils/fetch_error.ts.
//!
//! Why a fetch() failed. Node's fetch throws a TypeError that says only "fetch failed" when there
//! is no answer at all (no connection, name lookup, timeout, a certificate it doesn't trust) and
//! keeps the reason in `cause`, e.g. "fetch failed: getaddrinfo ENOTFOUND api.github.com".
//!
//! The TypeScript reads JavaScript error values. Here such a value is a [`JsError`]: what these
//! functions read of it (whether it is an Error or a TypeError, `message`, `code`, `errors`,
//! `cause`). `node_fetch` makes one from a failed request, with Node's texts.

use crate::delay::delay;
use crate::js;
use crate::node_error::NodeError;
use ppo_ipc::IpcError;
use std::fmt;
use std::future::Future;

/// What kind of value was thrown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ErrorClass {
    /// A TypeError.
    TypeError,
    /// Any other Error (also an AggregateError).
    #[default]
    Error,
    /// An object that is not an Error.
    Object,
}

/// A thrown JavaScript value that is an object, as far as these functions read it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct JsError {
    pub class: ErrorClass,
    /// `message` when it is a text.
    pub message: Option<String>,
    /// `code` when it is a text.
    pub code: Option<String>,
    /// `errors` when it is a list (an AggregateError's).
    pub errors: Option<Vec<Cause>>,
    pub cause: Cause,
}

/// An error's `cause` (or one of its `errors`): any JavaScript value.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Cause {
    /// null or undefined.
    #[default]
    None,
    /// A value that is not an object, as `String(value)` writes it.
    Text(String),
    Object(Box<JsError>),
}

impl JsError {
    /// `new Error(message)`.
    pub fn error(message: impl Into<String>) -> Self {
        JsError { message: Some(message.into()), ..JsError::default() }
    }

    /// `new TypeError(message)`.
    pub fn type_error(message: impl Into<String>) -> Self {
        JsError { class: ErrorClass::TypeError, ..JsError::error(message) }
    }

    /// What Node's fetch throws when there is no answer: `new TypeError("fetch failed", { cause })`.
    pub fn fetch_failed(cause: JsError) -> Self {
        JsError::type_error("fetch failed").with_cause(cause)
    }

    /// `new AggregateError(errors)` (its message is empty).
    pub fn aggregate(errors: Vec<JsError>) -> Self {
        JsError { errors: Some(errors.into_iter().map(Cause::from).collect()), ..JsError::error("") }
    }

    pub fn with_code(mut self, code: impl Into<String>) -> Self {
        self.code = Some(code.into());
        self
    }

    pub fn with_cause(mut self, cause: impl Into<Cause>) -> Self {
        self.cause = cause.into();
        self
    }

    /// `err.message` of an Error.
    pub fn message(&self) -> &str {
        self.message.as_deref().unwrap_or("")
    }
}

impl From<JsError> for Cause {
    fn from(err: JsError) -> Self {
        Cause::Object(Box::new(err))
    }
}

impl fmt::Display for JsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for JsError {}

/// An error of the file system, as Node throws it (`message` and `code`).
impl From<NodeError> for JsError {
    fn from(err: NodeError) -> Self {
        let out = JsError::error(err.message);
        if err.code.is_empty() {
            out
        } else {
            out.with_code(err.code)
        }
    }
}

/// What ppo-http's stacks throw (crates/http/PORT_NOTES.md, "How each existing client switches"): a TypeError
/// when its `name` is "TypeError", else an Error; `message`, a text `code` (`ECONNREFUSED`, `UND_ERR_SOCKET`,
/// ...: the socket errors' names are ppo-http's `errno`, libuv's as `node_error`'s) and the `cause` carried
/// over. A DOMException's number (AbortError 20, TimeoutError 23) is not a text code and is left out.
impl From<ppo_http::HttpError> for JsError {
    fn from(err: ppo_http::HttpError) -> Self {
        let class = if err.name == "TypeError" { ErrorClass::TypeError } else { ErrorClass::Error };
        let code = err.code_text().map(str::to_owned);
        JsError { class, message: Some(err.message), code, errors: None, cause: err.cause.map_or(Cause::None, |cause| Cause::from(JsError::from(*cause))) }
    }
}

impl From<JsError> for IpcError {
    fn from(err: JsError) -> Self {
        let name = if err.class == ErrorClass::TypeError { "TypeError" } else { "Error" };
        IpcError::named(name, err.message())
    }
}

/// `fetchErrorMessage(err)` of a thrown object. (Of a thrown value that is not an object the
/// TypeScript gives `String(err)`; nothing in Rust throws one.)
pub fn fetch_error_message(err: &JsError) -> String {
    if err.class == ErrorClass::Object {
        // String(err) of an object that is not an Error.
        return "[object Object]".to_owned();
    }
    let message = err.message();
    match cause_text(&err.cause, 0) {
        Some(reason) if !reason.is_empty() && !message.contains(&reason) => format!("{message}: {reason}"),
        _ => message.to_owned(),
    }
}

/// What can say whether it is fetch()'s "no answer at all".
pub trait NoAnswer {
    fn is_no_answer(&self) -> bool;
}

impl NoAnswer for JsError {
    fn is_no_answer(&self) -> bool {
        is_no_answer(self)
    }
}

/// fetch() got no answer at all (as opposed to an HTTP error status or a body that can't be read).
pub fn is_no_answer(err: &JsError) -> bool {
    err.class == ErrorClass::TypeError && err.message() == "fetch failed"
}

/// How long to wait before asking again after no answer (a dropped connection, a slow name lookup).
pub const NO_ANSWER_RETRY_MS: [f64; 2] = [1000.0, 3000.0];

/// fetch(), asked again after NO_ANSWER_RETRY_MS while there is no answer at all; HTTP errors are answers.
///
/// `fetch_impl` is the request (the TypeScript's `fetchImpl(url, init)`: the closure holds the url
/// and what else it needs); `aborted` is `init.signal?.aborted` (`|| false` without a signal);
/// `on_retry` hears of each failure that is asked again.
pub async fn fetch_retrying<T, E, Fut>(
    mut fetch_impl: impl FnMut() -> Fut,
    aborted: impl Fn() -> bool,
    mut on_retry: impl FnMut(&E),
    delays_ms: &[f64],
) -> Result<T, E>
where
    E: NoAnswer,
    Fut: Future<Output = Result<T, E>>,
{
    let mut attempt = 0;
    loop {
        match fetch_impl().await {
            Ok(response) => return Ok(response),
            Err(err) => {
                if !err.is_no_answer() || attempt >= delays_ms.len() || aborted() {
                    return Err(err);
                }
                on_retry(&err);
                delay(delays_ms[attempt]).await;
                if aborted() {
                    return Err(err);
                }
            }
        }
        attempt += 1;
    }
}

fn cause_text(cause: &Cause, depth: u32) -> Option<String> {
    if depth > 3 {
        return None;
    }
    let cause = match cause {
        Cause::None => return None,
        Cause::Text(text) => return Some(text.clone()),
        Cause::Object(cause) => cause,
    };
    // Connecting to each of a name's addresses in turn: an AggregateError of each address's error.
    if let Some(errors) = cause.errors.as_ref().filter(|errors| !errors.is_empty()) {
        let mut each: Vec<String> = Vec::new();
        for text in errors.iter().filter_map(|e| cause_text(e, depth + 1)) {
            if !text.is_empty() && !each.contains(&text) {
                each.push(text);
            }
        }
        if !each.is_empty() {
            return Some(each.join("; "));
        }
    }
    let text = cause.message.as_deref().unwrap_or("");
    let code_text = cause.code.as_deref().unwrap_or("");
    if !text.is_empty() && !code_text.is_empty() && !text.contains(code_text) {
        return Some(format!("{text} ({code_text})"));
    }
    if !text.is_empty() {
        return Some(text.to_owned());
    }
    if !code_text.is_empty() {
        return Some(code_text.to_owned());
    }
    cause_text(&cause.cause, depth + 1)
}

/// A JSON number, boolean or text as `String(value)` writes it (for [`Cause::Text`]).
pub fn primitive_text(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::Bool(b) => Some(b.to_string()),
        serde_json::Value::Number(n) => n.as_f64().map(js::number_to_string),
        serde_json::Value::String(s) => Some(s.clone()),
        _ => None,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::{json, Value};
    use std::cell::{Cell, RefCell};

    // "says why Node's fetch got no answer instead of only 'fetch failed'" is node_fetch's test of the same name.

    #[test]
    fn names_the_failed_lookup() {
        let cause = JsError::error("getaddrinfo ENOTFOUND api.github.com").with_code("ENOTFOUND");
        let err = JsError::fetch_failed(cause);
        assert_eq!(fetch_error_message(&err), "fetch failed: getaddrinfo ENOTFOUND api.github.com");
    }

    #[test]
    fn keeps_a_certificate_errors_code() {
        let cause = JsError::error("unable to get local issuer certificate").with_code("UNABLE_TO_GET_ISSUER_CERT_LOCALLY");
        assert_eq!(
            fetch_error_message(&JsError::fetch_failed(cause)),
            "fetch failed: unable to get local issuer certificate (UNABLE_TO_GET_ISSUER_CERT_LOCALLY)"
        );
    }

    #[test]
    fn lists_each_addresss_error_when_every_address_failed() {
        let cause = JsError::aggregate(vec![
            JsError::error("connect ETIMEDOUT 140.82.112.6:443").with_code("ETIMEDOUT"),
            JsError::error("connect ENETUNREACH 2606:50c0::1:443").with_code("ENETUNREACH"),
        ])
        .with_code("ETIMEDOUT");
        assert_eq!(
            fetch_error_message(&JsError::fetch_failed(cause)),
            "fetch failed: connect ETIMEDOUT 140.82.112.6:443; connect ENETUNREACH 2606:50c0::1:443"
        );
    }

    #[test]
    fn leaves_other_errors_as_they_are() {
        assert_eq!(fetch_error_message(&JsError::error("GitHub answered HTTP 403")), "GitHub answered HTTP 403");
        // (`fetchErrorMessage("x")`, a thrown text, has no Rust form.)
    }

    fn no_answer() -> JsError {
        JsError::fetch_failed(JsError::error("read ECONNRESET"))
    }

    #[tokio::test]
    async fn asks_again_while_there_is_no_answer() {
        let calls = Cell::new(0);
        let retries = RefCell::new(Vec::new());
        let res = fetch_retrying(
            || async {
                calls.set(calls.get() + 1);
                if calls.get() < 3 {
                    return Err(no_answer());
                }
                Ok("ok")
            },
            || false,
            |err| retries.borrow_mut().push(fetch_error_message(err)),
            &[1.0, 1.0],
        )
        .await;
        assert_eq!(res, Ok("ok"));
        assert_eq!(calls.get(), 3);
        assert_eq!(*retries.borrow(), ["fetch failed: read ECONNRESET", "fetch failed: read ECONNRESET"]);
    }

    #[tokio::test]
    async fn gives_up_after_the_last_wait() {
        let calls = Cell::new(0);
        let err = fetch_retrying(
            || async {
                calls.set(calls.get() + 1);
                Err::<(), _>(no_answer())
            },
            || false,
            |_| {},
            &[1.0, 1.0],
        )
        .await
        .unwrap_err();
        assert!(is_no_answer(&err));
        assert_eq!(calls.get(), 3);
    }

    #[tokio::test]
    async fn doesnt_ask_again_for_other_errors_or_once_cancelled() {
        let calls = Cell::new(0);
        let err = fetch_retrying(
            || async {
                calls.set(calls.get() + 1);
                Err::<(), _>(JsError::error("offline"))
            },
            || false,
            |_| {},
            &[1.0, 1.0],
        )
        .await
        .unwrap_err();
        assert_eq!(err.message(), "offline");
        assert_eq!(calls.get(), 1);

        calls.set(0);
        let err = fetch_retrying(
            || async {
                calls.set(calls.get() + 1);
                Err::<(), _>(no_answer())
            },
            || true,
            |_| {},
            &[1.0, 1.0],
        )
        .await
        .unwrap_err();
        assert_eq!(err.message(), "fetch failed");
        assert_eq!(calls.get(), 1);
    }

    /// Not in the TypeScript's tests: cancelled during the wait, it does not ask again.
    #[tokio::test]
    async fn stops_when_cancelled_during_the_wait() {
        let calls = Cell::new(0);
        let aborted = Cell::new(false);
        let err = fetch_retrying(
            || async {
                calls.set(calls.get() + 1);
                Err::<(), _>(no_answer())
            },
            || aborted.get(),
            |_| aborted.set(true),
            &[1.0, 1.0],
        )
        .await
        .unwrap_err();
        assert!(is_no_answer(&err));
        assert_eq!(calls.get(), 1);
    }

    /// A value of the golden file: `{"class": ..., "message": ..., "code": ..., "errors": [...], "cause": ...}`
    /// is an object (a key's value counts only when it is of the kind the TypeScript reads), null is null, anything
    /// else a primitive.
    fn cause_of(v: &Value) -> Cause {
        match v {
            Value::Null => Cause::None,
            Value::Object(o) => {
                let class = match o["class"].as_str().unwrap() {
                    "TypeError" => ErrorClass::TypeError,
                    "Error" | "AggregateError" | "RangeError" => ErrorClass::Error,
                    "object" => ErrorClass::Object,
                    other => panic!("{other}"),
                };
                Cause::Object(Box::new(JsError {
                    class,
                    message: o.get("message").and_then(Value::as_str).map(str::to_owned),
                    code: o.get("code").and_then(Value::as_str).map(str::to_owned),
                    errors: o.get("errors").and_then(Value::as_array).map(|errors| errors.iter().map(cause_of).collect()),
                    cause: o.get("cause").map_or(Cause::None, cause_of),
                }))
            }
            other => Cause::Text(primitive_text(other).unwrap()),
        }
    }

    /// An error of a golden file's description.
    pub(crate) fn error_of(v: &Value) -> JsError {
        match cause_of(v) {
            Cause::Object(err) => *err,
            other => panic!("{other:?}"),
        }
    }

    /// tests/golden/fetch_error.json: error values of every shape (causes and lists of causes five deep, codes inside
    /// and outside the text, repeated texts, values that are not errors), built in JavaScript from the same descriptions.
    #[test]
    fn golden_fetch_error() {
        let golden: Value = serde_json::from_str(include_str!("../tests/golden/fetch_error.json")).unwrap();
        let errors = golden["errors"].as_array().unwrap();
        let mut with_reason = 0;
        for case in errors {
            let Cause::Object(err) = cause_of(&case["err"]) else {
                panic!("{case}");
            };
            let message = fetch_error_message(&err);
            with_reason += usize::from(message != err.message());
            crate::assert_json_eq!(json!(message), case["fetchErrorMessage"], "{case}");
            crate::assert_json_eq!(json!(is_no_answer(&err)), case["isNoAnswer"], "{case}");
        }
        let waits: Vec<f64> = golden["constants"][0]["NO_ANSWER_RETRY_MS"].as_array().unwrap().iter().map(|ms| ms.as_f64().unwrap()).collect();
        assert_eq!(waits, NO_ANSWER_RETRY_MS);
        assert!(errors.len() >= 600 && with_reason >= 200, "{} {with_reason}", errors.len());
    }
}
