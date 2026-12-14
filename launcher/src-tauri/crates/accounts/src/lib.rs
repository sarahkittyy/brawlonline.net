//! The launcher's accounts (launcher/src/accounts): the HTTP client of the accounts API, the stored
//! login sessions and the accounts manager with its endpoints. One module per TypeScript file, with
//! the file's name; see PORT_NOTES.md.

pub mod accounts_manager;
pub mod client;
pub mod config;
pub mod fetch;
pub mod safe_storage;
pub mod session_store;
pub mod types;

pub use accounts_manager::AccountsManager;
pub use types::{AccountsErrorBody, AccountsResult, Js};
