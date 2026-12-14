//! What the original's stacks throw, as far as a caller can read it: `name`, `message`, `code` (a text such
//! as `ECONNREFUSED`, or a DOMException's number) and `cause`, each text the original's.
//!
//! `ppo_common::fetch_error::JsError` (what the ported crates read) is made from one by `ppo-common` when it
//! is built on this crate: the class is TypeError when `name` is "TypeError", else Error; `message`, a text
//! `code` and `cause` carry over (PORT_NOTES.md, "How each client switches").

use std::fmt;

/// An error's `code`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Code {
    Text(String),
    /// A DOMException's legacy code (`AbortError` 20, `TimeoutError` 23).
    Number(u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpError {
    pub name: String,
    pub message: String,
    pub code: Option<Code>,
    pub cause: Option<Box<HttpError>>,
}

/// `AbortSignal.timeout`'s reason.
pub const TIMEOUT_MESSAGE: &str = "The operation was aborted due to timeout";
/// `AbortController.abort()`'s reason.
pub const ABORT_MESSAGE: &str = "This operation was aborted";

impl HttpError {
    pub fn new(name: &str, message: impl Into<String>) -> Self {
        HttpError { name: name.to_owned(), message: message.into(), code: None, cause: None }
    }

    pub fn error(message: impl Into<String>) -> Self {
        Self::new("Error", message)
    }

    pub fn type_error(message: impl Into<String>) -> Self {
        Self::new("TypeError", message)
    }

    /// `TypeError: fetch failed` with its cause.
    pub fn fetch_failed(cause: HttpError) -> Self {
        Self::type_error("fetch failed").with_cause(cause)
    }

    /// `TypeError: terminated`: a body that could not be read to its end.
    pub fn terminated(cause: HttpError) -> Self {
        Self::type_error("terminated").with_cause(cause)
    }

    /// The DOMException of `AbortSignal.timeout`.
    pub fn timeout() -> Self {
        Self::new("TimeoutError", TIMEOUT_MESSAGE).with_number(23)
    }

    /// The DOMException of `AbortController.abort()`.
    pub fn abort() -> Self {
        Self::new("AbortError", ABORT_MESSAGE).with_number(20)
    }

    pub fn with_code(mut self, code: impl Into<String>) -> Self {
        self.code = Some(Code::Text(code.into()));
        self
    }

    pub fn with_number(mut self, code: u32) -> Self {
        self.code = Some(Code::Number(code));
        self
    }

    pub fn with_cause(mut self, cause: HttpError) -> Self {
        self.cause = Some(Box::new(cause));
        self
    }

    /// `code` when it is a text.
    pub fn code_text(&self) -> Option<&str> {
        match &self.code {
            Some(Code::Text(code)) => Some(code),
            _ => None,
        }
    }

    /// Whether this is `fetch failed` (no answer at all).
    pub fn is_fetch_failed(&self) -> bool {
        self.name == "TypeError" && self.message == "fetch failed"
    }

    pub fn is_abort(&self) -> bool {
        matches!(self.name.as_str(), "AbortError" | "TimeoutError")
    }
}

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for HttpError {}
