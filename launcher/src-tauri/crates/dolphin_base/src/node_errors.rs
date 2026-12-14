//! Node's error codes (`err.code`: "ENOENT", "EPERM", "EBUSY" ...) for a Rust I/O error: ppo-common's
//! (`ppo_common::node_error::code_of`, libuv's uv_translate_sys_error on Windows), given on here.

use std::io;

/// `err.code` as Node would give it, or "UNKNOWN" (libuv's UV_UNKNOWN) for an error it has no name for.
pub fn node_error_code(err: &io::Error) -> &'static str {
    ppo_common::node_error::code_of(err)
}
