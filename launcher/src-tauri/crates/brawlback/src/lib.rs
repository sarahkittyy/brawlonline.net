//! The launcher's support for Brawlback: another rollback build of the game with its own emulator,
//! matchmaking server and SD card (docs/design/brawlback-crossplay.md). The page's side is
//! launcher/src/dolphin/brawlback (ipc.ts, api.ts, types.ts).
//!
//! The modules: [`brawlback`] is the manager (the account, the set-up, the search on Brawlback's side);
//! [`setup`] its endpoints and its links to the rest of the launcher; [`install`] what a match needs on
//! disk; [`card_build`] Brawlback's SD card made from the player's own; [`r#match`] one match in
//! Brawlback's Dolphin; [`protocol`], [`server_api`], [`ws_client`], [`auth`] and [`peer_ping`] the
//! talk with Brawlback's server; [`controls`], [`sdl_mapping`], [`ini_text`] and [`qt_geometry`] the
//! Dolphin files carried over; [`transition_window`] and [`transition_page`] the hand-over window;
//! [`testing`] a stand-in for Brawlback's server, for tests.
//!
//! Messages and files are read with `ppo_settings::js_json::parse` (V8's `JSON.parse`) into `JsValue`;
//! a `match_found` / `match_probe` stays the server's own object (`MatchFound(JsObject)`,
//! `MatchProbe(JsObject)`) with typed accessors, and is handed on with every field kept.
//!
//! # Wiring
//!
//! The app calls [`setup::setup`] with the Dolphin manager, the settings manager and the social client
//! behind the traits `BrawlbackDolphin`, `BrawlbackSettings` and `BrawlbackSocial`, and the hand-over
//! window behind `transition_window::HandOverWindows`, and calls `BrawlbackHandle::quit()` as the app
//! quits. The netplay game's `CLOSED` events reach `on_netplay_closed`'s listener, whose work runs a
//! turn later.
//!
//! # Decided behaviours
//!
//! - The sign-in listener's warm-up stops at its next tick once the listener is closed. `ready` given a
//!   signal that is aborted already waits its whole `max_ms`.
//! - `disc_md5` replaces the whole `discs` map of state.json with the one disc it read, so a second disc
//!   forgets the first.
//! - `input_delay_mode` of a `match_found` and `state` of a status file are checked with `String(value)`,
//!   so `["safe"]` passes and the array goes on into the ticket and the session fingerprint
//!   (`["started"]` passes, then never equals "started").
//! - A stream cut inside a dynamic Deflate64 block can make the decoder unpack the zero bytes it puts in
//!   past the end as literals for ever, until memory runs out.
//! - `evdev_device_names` answers one name per node, in the nodes' order.
//! - A save's tag name is read from UTF-16 units with `from_utf16_lossy`: a lone surrogate becomes
//!   U+FFFD, so a tag named "\u{FFFD}" would match such a save.
//! - Cancelling during the card build from the player's card ends with card_build's `AbortError` ("This
//!   operation was aborted"); `ensure_card` rethrows it as a cancel. `BrawlbackCancelled` is an
//!   `InstallError` with code "BrawlbackCancelled" (message "Cancelled"), told apart by `is_cancelled`.
//! - When one range request of the card build fails for good, the other workers are dropped
//!   (`try_join_all`): the answer, the error and the deleted output are as if they had gone on.
//! - The Dolphin is started with ppo-common's `node_spawn` (libuv's command line, environment, NUL
//!   handles, `SW_SHOWDEFAULT`, its job); `kill` is SIGTERM, and on Windows the exit is then `{ code:
//!   null, signal: "SIGTERM" }`; a Windows exit code is read unsigned. A batch file as the Dolphin is the
//!   `error` event with `spawn EINVAL`, and `validate_ticket` answers false with that text. The status
//!   file is read one poll at a time.
//! - The sign-in listener is an HTTP/1.1 server of this crate that answers as Node's `http.createServer`
//!   (`headersTimeout` 60 s with its 408 answer; no `requestTimeout`; chunked request bodies taken as
//!   none). A failure to listen has Rust's error text.
//! - An IPv6 peer with a zone that is not a number is sent to with scope 0.
//! - A test mode that is on with a bad value counts as on. `watchRooms`' payload is kept as it came and
//!   compared with the next by `===`, read by its truthiness where it is used; `joinRoom` without an
//!   `id` sends "undefined", a password that is no text is sent as its `String`. The settings manager's
//!   listeners are never taken off. The 5 s start and the 6 h update look are tokio tasks.
//! - An `outdated` state's error is `String(reason)` of the compat file's reason.
//! - `NodeHttp` without a timeout gives the request a deadline of 2^31-1 ms. It reads a DELETE's answer
//!   to its end, so a connection that breaks while that body comes in fails `delete_session` (the
//!   callers ignore its failure).
//! - After the WebSocket handshake a connection error is reported as `read <CODE>`. A message handler
//!   that panics is caught.
//! - File deletes and renames are libuv's (ppo-common's `node_fs`): Rust's own delete frees at once the
//!   name of a file another program holds open shared for delete, where libuv leaves it pending
//!   (tests/remove_all_held.rs).
//!
//! # Tests on TCP
//!
//! The sign-in listener is a TCP listener, the WebSocket client connects with ppo-http's `node_http`
//! (which has no `socketPath`), and the stand-in server ([`testing::FakeBrawlback`]) is reached by both,
//! so auth.rs, auth_golden.rs, brawlback.rs, testing.rs, manager_golden.rs, endpoints_golden.rs and
//! wire_golden.rs stay on TCP. Connections of a PC to itself can stop getting through for minutes at a
//! time; each of these runs a failed case again only when `ppo_common::testing::loopback`'s watcher saw
//! a connection not get through while it ran (at most 3 times, printed on stderr with the failure).

/// Deflate64, in its own crate (ppo-dolphin-install's remote_zip needs it, and this crate depends on that one).
pub use ppo_brawlback_inflate64 as inflate64;

pub mod auth;
pub mod brawlback;
pub mod card_build;
pub mod controls;
pub mod ini_text;
pub mod install;
pub mod ipc;
pub mod jsv;
pub mod r#match;
pub mod peer_ping;
pub mod pplus_card_blocks;
pub mod protocol;
pub mod qt_geometry;
pub mod sdl_mapping;
pub mod server_api;
pub mod setup;
pub mod testing;
pub mod text;
pub mod transition_page;
pub mod transition_window;
pub mod types;
pub mod ws_client;

pub use server_api::BoxFuture;
