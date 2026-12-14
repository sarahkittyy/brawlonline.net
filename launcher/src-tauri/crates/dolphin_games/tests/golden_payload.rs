//! The endpoints given payloads of every wrong shape (tests/golden/payload.rs). A binary of its own:
//! it collects the process's log and sets TZ.

#[path = "common/mod.rs"]
#[allow(dead_code)]
mod common;
#[path = "golden/payload.rs"]
mod payload;
