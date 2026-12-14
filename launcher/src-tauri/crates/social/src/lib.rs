//! The launcher's social features (launcher/src/social): the stream from the accounts server, the
//! chat crypto, history and shared files, and the Discord activity. One module per TypeScript file,
//! with the file's name; see PORT_NOTES.md.

pub mod chat_text;
pub mod crypto;
pub mod chat_history;
mod common_port;
pub mod js;
pub mod shared_files;
pub mod types;
