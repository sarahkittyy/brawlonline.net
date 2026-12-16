//! Other games the launcher downloads and keeps up to date by itself (launcher/src/dolphin/games,
//! docs/design/play-anything.md): the catalog read from the site, a game's card made from the
//! store's packs or its makers' downloads, the games on this computer and their older releases,
//! and the endpoints.
//!
//! - [`catalog`]: the catalog's parsers; [`types`]: what the page gets.
//! - [`pack`] and [`card_files`]: a game's card from the store's pack or from its files' pieces
//!   ([`card_files_testing`] makes lists and packs for the tests).
//! - [`games`]: the `Games` store (installs, updates, older releases, removals, saves).
//! - [`setup`], [`ipc`] and [`payload`]: the endpoints and the page's values of any shape.
//! - [`error`], [`abort`] and `file`: errors with their texts, cancels, file handles.
//!
//! # Wiring
//!
//! - `types::CardCodeset` and `games::CatalogNewest` are defined here, as the mods manager uses
//!   this crate's `InstalledGame` (the other way round would make the crates depend on each other).
//! - [`setup::GamesDolphin`] and [`setup::GamesMods`] are what the store needs of the Dolphin and
//!   mods managers. The `gameReleases` hook answers `GamesResult<Vec<KeptRelease>>` (it fails for
//!   a release folder whose installed.json is `null`); `KeptRelease.reason` and `.at` are
//!   installed.json's JSON values as they are. The Dolphin manager maps the error to its own.
//! - The app calls [`setup::GamesHandle::when_ready`] once it is ready: the card migration, the
//!   games told to the mods manager, the saves. Until then none of it runs.
//! - `GamesSetup::open_path` opens a folder in the system's file manager ("" or the error text);
//!   `env` and `is_packaged` decide test mode and whether `PPO_GAMES_CATALOG` applies.
//! - Byte counts are `u64`; progress numbers are `f64` (JavaScript's arithmetic, kept for sums
//!   past 2^53).
//! - Requests: the catalog goes through `ppo_common::node_fetch` with `cache: "no-store"`
//!   (`games::NoStoreFetch`: `pragma` and `cache-control` after `user-agent`; a stand-in fetch is
//!   still handed the two headers), the pack ranges through `ppo_dolphin_install::fetch::NodeFetch`
//!   (`Range`, then `User-Agent`): byte for byte the requests the store's servers have always had.
//! - File deletes, renames and copies are libuv's (ppo-common's `node_fs`): a rename onto a held or
//!   read-only target fails with EPERM (MoveFileExW), so "could not be replaced ... Close the game"
//!   is shown; a file another program holds open shared for delete leaves its name pending, so a
//!   game whose card is held open is not removed.
//!
//! # Decided behaviours
//!
//! - The catalog orders games by the raw `id` of `games`' entries but keys them by the trimmed id:
//!   an entry whose id has spaces around it goes after the others.
//! - A shown name is the catalog's for every id (`constructor` included).
//! - One download at a time, in the order asked; the queue shown is the page's values (`queued`:
//!   SameValueZero for the list, `===` to take one out, so NaN is never found and the last is
//!   taken). An install's first state lists its id when the state is made before its turn is taken
//!   (a fresh catalog of no games), otherwise the id is taken out first.
//! - A save whose deflated bytes are damaged logs "unexpected end of file" for every damage.
//! - `rm(path, { force: true })` of a folder answers Node's EISDIR text, without `code`/`errno`.
//! - A malformed test switch (`PPO_HARNESS_PORT=x` with test mode on) is test mode off.
//! - An id or release that is no text goes to the games manager as its text; a Date's text names
//!   its zone by the IANA name.
//!
//! # Tests
//!
//! The golden files under tests/golden were recorded from runs with a fetch stand-in and a fixed
//! clock: the catalog's parsers on 6,226 texts, the cards' indexes, lists and runs, 95 steps of the
//! games store on one folder, 101 steps and 5 setups of the endpoints, and every channel given
//! payloads of every shape (payload.json; payload.darwin.json and payload.linux.json have its
//! first 241 steps). What is timing is left out: which progress a state sent shows, how many states
//! a download sends (at most one every 200 ms), and the clock's times (written "<time>", seconds
//! "N s"); the number of states, the queue and the last state of each step are compared whole.
//! tests/pack.rs serves ranges behind a named pipe on Windows (loopback connections of a busy PC
//! can stop getting through for minutes), elsewhere on 127.0.0.1.

pub mod abort;
pub mod card_files;
pub mod card_files_testing;
pub mod catalog;
pub mod error;
pub mod games;
pub mod ipc;
mod file;
pub mod pack;
pub mod payload;
pub mod setup;
pub mod types;

pub use error::{GamesError, GamesResult};
