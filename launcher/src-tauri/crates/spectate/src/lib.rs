//! Watching live games: the list of live games, a live game's stream written as growing replay
//! files for the playback Dolphin, and the spectator chat (the page's contract is
//! launcher/src/spectate/ipc.ts).
//!
//! - [`setup::setup`] takes the accounts manager's `sessionToken(uid)` (called with `String(uid)`)
//!   and the accounts API as closures, the Dolphin manager as [`setup::SpectateDolphin`] (the
//!   playback id is always "playback"; a mod's release is `mod:<build>`), and the settings as
//!   [`setup::SpectateSettings`]. ppo-social's `shared_files::write_hidden` answers Node's error,
//!   which the chat logs as `spectator chat: <message>`. When `spectateDir()` fails at the start, no
//!   endpoint is registered and `setup` answers that error.
//! - The requests (the list, the watch stream, the chat's) go through ppo-http's Node-fetch client
//!   (`ppo_common::node_fetch::global()`, or the `Fetch` given to `setup_with_http` and the deps): the
//!   head is Node's fetch's (`host, connection, Authorization, User-Agent, accept, accept-language,
//!   sec-fetch-mode, accept-encoding`, names in that case); what fetch throws and a body cut short
//!   (`terminated`) are its messages; the stream's `AbortController` is aborted by a stop, the idle
//!   timer and the end.
//! - The `uid` of `spectate_list` and `spectate_watch` is kept as the value the page sent
//!   ([`uid`]): the session store gets `String(uid)`, it is compared with `===` with the players'
//!   uids, and it is `you` in the chat file (left out when `undefined`; a BigInt is written as the
//!   bridge's tagged value, and the call rejects at the end with the IPC hash's error). A Date `uid`
//!   is its local-time text with the zone named by its IANA name. A payload of `null` throws V8's
//!   "of 'object null' as it is null."; no payload, the destructuring's TypeError.
//!   `setAutoPlayGames` goes through any iterable (a Set, a Map, a typed array); one that is not
//!   iterable rejects with "e is not iterable", the variable's name in the minified handler of
//!   earlier launcher versions.
//! - A watch stopped while its session token was asked for still opens its stream.
//! - `spectate_watch`'s failure is logged as `String(err)` (`Error: <message>`), with no stack.
//! - At a watch's first welcome the playback request comes before the chat file is written: the
//!   chat's ignore list read is held ([`chain::Gate`], `SpectatorChat::hold_disk`) until the request
//!   is made, so the file is written once, to an open Dolphin (tests/ordering.rs).
//! - Auto play watches the game it picked from the list it read, without reading the list again
//!   (decided 2026-12-15, board card).
//!
//! On Windows the tests' servers listen on a named pipe (`tests/common`): connections to 127.0.0.1
//! on a busy PC fail at times.

pub mod chain;
pub mod ipc;
pub mod js;
pub mod live_game_file;
pub mod multiview;
pub mod setup;
pub mod spectate_client;
pub mod spectator_chat;
pub mod types;
pub mod uid;
