//! Node's `child_process.execFile(file, args, options, callback)` as the main module uses it: the
//! program's output as text, and the error Node makes of a failed start, an exit code, the time
//! limit and too much output. Not a file of the TypeScript: ppo-common's `node_exec` (execFile as
//! Node 20 runs it, started through `node_spawn` as libuv starts a program), checked there against
//! Node and here (tests/spawn.rs) against the main module's own calls.

pub use ppo_common::node_exec::{exec_file, exec_shell, ExecOptions, ExecOutcome};
