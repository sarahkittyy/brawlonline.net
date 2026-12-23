//! The launcher's look comes from the player's own copy of Brawl and the Project+ SD card: menu
//! frames, panels, fonts, stock icons and sounds are extracted at first run into a local cache, and
//! the page loads them from game-asset://cache/.
//!
//! [`game_assets_manager`] (when the cache is made again and what the page is told), [`extractor`]
//! (the extraction itself, ppo-brawl-assets), [`game_stage_icons`] (the other plugin games' stage
//! icons), [`protocol`] (the answer for a `game-asset://` address), [`ipc`] and [`setup`] (the
//! endpoints). [`net_fetch`] answers for a file as Chromium's file loader does; [`js`] has the
//! JavaScript and Node behaviour the module keeps (`JSON.parse`'s key order, truthiness, `fs.stat`'s
//! numbers, Node's error texts).
//!
//! # Using it
//!
//! `ppo_game_assets::setup(&mut registry, events, GameAssetsSetup { .. }) -> GameAssets`, inside the
//! tokio runtime. It registers `gameAssets_getState`, `gameAssets_extract`,
//! `gameAssets_getGameStageIcons`, emits `gameAssets_stateChanged`, and starts the first look at the
//! cache once `when_ready` resolves. The caller hands on the methods of the returned `GameAssets`:
//! `on_iso_path_changed()` to the settings' `isoPath` subscriber (start it; nobody awaits it),
//! `on_dolphin_event(&event)` to the Dolphin manager's event subscribers,
//! `project_plus_look_keep(card)` / `project_plus_look_refresh()` to the Dolphin manager (mods'
//! Project+ removal), and `handle_game_asset_protocol(url)` to the `game-asset://` scheme's handler.
//!
//! # The `game-asset://` scheme
//!
//! `handle_game_asset_protocol` takes the request's whole URL as the web view gives it (host, path and
//! query, not yet decoded), on a blocking thread (it reads the file). The method and `Range` are
//! ignored: HEAD, POST and a range all get the whole file with 200. `Answer::Failed` (an address
//! `new URL` refuses, a path `decodeURIComponent` refuses: `game-asset://cache/%`) must fail the
//! request as a network error, not as a response (the page's `fetch` rejects with "TypeError: Failed
//! to fetch", a picture fires `error`). The scheme's privileges (standard, secure, fetch, CORS,
//! streams) are the web view's to give. The cache root is `GameAssets::cache_dir()` without its
//! `theme`: `PPO_ASSET_CACHE` (trimmed), else `<cwd>/.asset-cache` in development when
//! `PPO_USER_DATA_DIR` is unset, else in the profile folder.
//!
//! # Behaviours to know
//!
//! - `findGameCard` and the stage icon reader trust `game` as a folder name only through
//!   `knowsGameStages`; a payload without `game` counts as Project+'s table there, so the card of no
//!   game is asked for. The handler takes the bridge's value (`Registry::handle_wire`): a game that is
//!   null or a number whose text is no table's is answered at once; one that is falsy (absent
//!   included: Project+'s table) or whose text is a table's name or a name every object has
//!   (`["rex-0.5"]`, `"constructor"`) is asked for, then answered null; no payload and null reject with
//!   V8's destructuring texts. `String(game)` of a RegExp or a wrapper object is ppo-common's
//!   `js_payload::string_of`: a String object naming a game is that game's key.
//! - `refresh()` while one runs answers that one, even when the second asks `force` and the first did
//!   not: a `gameAssets_extract` during a start's refresh does not extract again.
//! - The cached stamps are compared as JSON texts, so a sources.json with the same values in another
//!   key order is not current, and makes a full extraction.
//! - A cache of a folder disc (`PPO_DISC_FOLDER`) has no size or time in its stamp: a changed folder
//!   is not seen.
//! - `idle()` waits for the refresh that runs when it is called, not for one started while it waits.
//! - A failure of the `isoPath` listener or of the start (a failing `bundledDolphinReady`) is only
//!   logged; the state the page is told stays what it was.
//!
//! The golden tests are Windows' (their paths and error texts); `net_fetch` has no system type lookup
//! off Windows.

pub mod extractor;
pub mod game_assets_manager;
pub mod game_character_icons;
pub mod game_stage_icons;
pub mod ipc;
pub mod js;
pub mod net_fetch;
pub mod protocol;
pub mod setup;
pub mod types;

pub use setup::{setup, GameAssets, GameAssetsSetup};
