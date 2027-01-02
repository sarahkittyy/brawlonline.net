//! Project Punch (https://github.com/WispSSBM/ProjectPunch), the Training mode plugin for Project+:
//! its release from GitHub, its own SD card made from Project+'s, and the endpoints (the page's
//! contract is launcher/src/dolphin/project_punch/ipc.ts).
//!
//! * File deletes and renames are libuv's (ppo-common's `node_fs`): `rm` (with force, and
//!   recursive) is `node_fs::rm`, the manifest's and the card's renames `node_fs::rename`
//!   (MoveFileExW: EPERM on a held or read-only target). A card another program holds open shared
//!   for delete is left delete-pending, so Remove fails until it is closed.
//! * A zip that cannot be opened is closed again, so its download folder can be deleted and
//!   Project Punch removed afterwards.
//! * The release API and download requests go through ppo-common's `Transport` (ppo-http's
//!   Node-fetch client: `Accept` and `User-Agent` in their case and order); a cancel is a select on
//!   the request and on each piece of the body.
//! * Progress reaches the page at most every 150 ms (`ProjectPunch`'s `progress`).
//! * A malformed test switch (`PPO_HARNESS_PORT=x` with test mode on) is taken as test mode off.
//! * The endpoints take any payload (`Registry::handle_wire`): getState destructures `refresh` (no
//!   payload is V8's TypeError, null "of 'object null' as it is null.", a primitive's is undefined)
//!   and takes its truthiness; after a handler answered, a BigInt anywhere in the payload rejects
//!   with "Do not know how to serialize a BigInt", once what the handler did is done.

pub mod error;
pub mod ipc;
pub mod project_punch;
pub mod setup;
pub mod types;
pub mod without_pauses;

pub use error::{PpError, PpResult};
