//! The launcher's HTTP client. Each request is written exactly as one of three client stacks writes it:
//! Node's global `fetch` (undici), Node's `http`/`https` modules, and Chromium's network stack (`net.fetch`
//! and `net.request`). Each stack's request line and headers (names' case, order, the defaults it adds), body
//! framing, redirects, content codings, connection reuse and error texts are its own, compared byte for byte
//! with recordings of the real stacks in tests/golden (README.md).
//!
//! The request is written by hand over tokio's TCP and rustls rather than through hyper or reqwest: both
//! lower-case header names, put them in their own order and add headers of their own (reqwest's
//! `accept: */*`), which a server can see.

pub mod conn;
pub mod decode;
pub mod chromium_net;
pub mod errno;
pub mod error;
pub mod exchange;
pub mod h2;
pub mod hpack;
pub mod huffman;
pub mod node_http;
pub mod parse;
pub mod signal;
pub mod testing;
pub mod undici;

pub use conn::Trust;
pub use error::{Code, HttpError};
pub use signal::{AbortController, Signal};
