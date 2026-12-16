//! EmissaryRecomp: Brawl as a native PC program, an add-on the launcher downloads, keeps up to date
//! and plays Project+ with instead of Dolphin (the page's contract is
//! launcher/src/dolphin/emissary/ipc.ts).
//!
//! # Using it
//!
//! - [`types::EmissaryFallback`] (used by Project Punch and the Dolphin manager) serializes as the
//!   page's union: `{ "reason": "status", "status": "needsDisc" }`, `{ "reason": "noOnline" }`,
//!   `{ "reason": "noMods" }`, `{ "reason": "updateFailed", "message": "..." }`. Numbers the page
//!   reads as JavaScript numbers (sizes, progress, the protocol) are `f64` written by [`js_number`]
//!   (a whole number without `.0`, as `JSON.stringify`).
//! - `EmissaryRecomp` takes from the Dolphin manager and the settings only closures
//!   (`EmissaryOptions`: `iso_path`, `iso_valid`, `check_disc`, `dolphin_tool`, `missing_cpu`).
//!   [`setup::setup`] takes the Dolphin manager as [`setup::EmissaryDolphin`] and the settings as
//!   [`setup::EmissarySettings`] (implemented here for ppo-settings' `SettingsManager`); `check_iso`
//!   answers whether the image is VALID; `testing` and `under_arm64_translation` come from the app.
//!   It returns an `EmissaryHandle`, which the Dolphin manager's launch and close code takes the
//!   add-on from. [`launch`] takes ppo-dolphin-mods' `plus_family::code_folders` as
//!   [`launch::CodeFolders`].
//! - setup.rs' timers are Tokio tasks on the runtime `setup` is called on; the update watch's 2 s
//!   interval skips ticks while one runs.
//!
//! # Behaviours to know
//!
//! - Programs (tar, the game's engine question and disc probe, DolphinTool's extract, `close.rs`'
//!   taskkill) start through `ppo_common::node_spawn` and `node_exec`, as Node's `spawn` and
//!   `execFile` start them: libuv's command line (no quotes added around the program), Node's
//!   environment without the Windows-hidden `=` names, the handles each `stdio` gives (a pipe the
//!   launcher reads, never NUL), `windowsHide`, the cwd, the program ended on abort or time-out, and
//!   taskkill looked for in PATH. tests/spawn.rs checks each start against recorded starts.
//! - File deletes, renames and copies are libuv's (ppo-common's `node_fs`): removeTree and moveTree
//!   are `remove_tree_node(_with)` and `move_tree_node`, the program link's and the download's
//!   renames `node_fs::rename` (MoveFileExW: EPERM on a held or read-only target), copies
//!   `node_fs::copy_file`, `fsx::unlink`, the card link's unlink and Config.toml's temporary file
//!   `node_fs::unlink_path`, `rm(file, { force: true })` `node_fs::rm`. A file another program holds
//!   open shared for delete is left delete-pending with its name taken (bug report #540: current.json
//!   held open as the game closes is not replaced).
//! - Every request, the HEAD to the latest-release page with `redirect: "manual"` included, goes
//!   through `ppo_common::node_fetch` (ppo-http's Node-fetch client) and fails with its texts; a
//!   GET's final URL is the address after redirects.
//! - current.json, staged.json and game.json are kept as the JSON object read (every key written back
//!   as it was), but a field of the wrong type (`programBytes: "x"`, `installedAt: 5`) reads as absent
//!   (0, ""). Only a hand-edited file has one.
//! - `compareTags` of two tags with the same numbers ends with UTF-16 order (`ppo_common::js::compare`),
//!   not ICU's `localeCompare`: tags are `[\w.+-]` and differ only where a capital letter meets
//!   another letter (`v1a` / `v1B`).
//! - `parseRelease` refuses an asset of size NaN.
//! - `readManifest`: a manifest.json that answers 404 is read as `JSON.parse("")`, so the log says
//!   `(Unexpected end of JSON input)` before the line with the HTTP status.
//! - Off Windows, `close_emissary`'s default `ask` (`kill(pid, SIGTERM)`) failing (the process already
//!   gone: ESRCH) returns `Err(CloseError)` instead of logging "could not ask it to close".
//! - `prepare_for_play` fails only when a staged version can't be switched to.

pub mod abort;
pub mod close;
pub mod emissary;
pub mod error;
pub mod fetch;
mod fsx;
pub mod host_cpu;
pub mod ipc;
pub mod js_number;
pub mod launch;
pub mod setup;
pub mod types;
pub mod update_watch;

#[doc(hidden)]
pub mod test_support;
