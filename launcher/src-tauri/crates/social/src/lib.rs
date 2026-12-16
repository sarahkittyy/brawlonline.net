//! The launcher's social features: the stream from the accounts server, the chat crypto, history and
//! shared files, and the Discord activity. README.md has how the app sets it up, how the endpoints
//! read their payloads, the requests' heads and the behaviours to know.

pub mod chat_text;
pub mod crypto;
pub mod discord;
pub mod chat_history;
pub mod js;
pub mod payload;
pub mod shared_files;
pub mod types;
pub mod feeds;
pub mod search_found;
pub mod ipc;
pub mod setup;
pub mod state_changes;
pub mod social_client;

pub use setup::{setup, setup_with_http, SocialSetup};
