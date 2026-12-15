# ppo-game-assets: port notes

`launcher/src/game_assets` in Rust. Status and open points; kept current with the code.

## Ported

| TypeScript | Rust | Tests ported / total | Golden cases |
|---|---|---|---|
| `game_assets_manager.ts` | `src/game_assets_manager.rs` | 3 / 3 (game_assets.test.ts) | `service.json`, the manager by itself: 13 cases, 80 steps (the stamp of an image, of a card image and of a card folder, a card that is not there, no disc, manifests of every odd shape and what is missing in them, an extraction that throws, the fill with the launcher's rule and the manager's own, no fill, calls that overlap, stamps and manifests that do not read); and all of `setup.ts`'s runs below |
| `protocol.ts` | `src/protocol.rs`, `src/net_fetch.rs` | 2 / 2 (game_assets.test.ts) | `protocol.json` (Electron 34.5.8 on Windows, the real handler over a made-up cache folder of 287 files): 610 addresses asked from a page of the scheme and from the main process, 1223 answers compared (status, status text, every header, the body's length and SHA-256) and 8 that never reached the handler; 11 files whose whole path is 254 to 264 characters; 1982 `resolveSchemePath` cases over 10 ways of naming the folder (file, null, `URIError`, `TypeError`), 4 of them skipped where the test's folders are on other drives than the script's |
| `extractor.ts` | `src/extractor.rs` | - (no test of its own) | through `service.json` (real extractions of a made-up disc folder and SD card images) |
| `game_stage_icons.ts` | `src/game_stage_icons.rs` | - (no test of its own) | through `service.json` (22 calls of `gameAssets_getGameStageIcons`: Project+, unknown games, odd payloads, a missing card, a real card image read, read again after its time changes, card.json changed by hand in 6 ways, another folder, a card that is no FAT image, after an extraction emptied the folder) |
| `ipc.ts` | `src/ipc.rs` | - | through `service.json` |
| `setup.ts` | `src/setup.rs` | - | `service.json`: the real `setupGameAssetsIpc` with stand-ins for Electron, the settings manager and the Dolphin manager. 11 runs: 8 places of the cache (`PPO_ASSET_CACHE` set, blank, relative, padded; `PPO_USER_DATA_DIR` set and blank; packaged or not; a failing `ensureUserFolder`), one over a made-up disc folder and SD card (100 steps), one with the disc as an image (12), one in development with the repository's disc copy (2). Each step's answer or rejection, the events in order with their states (819 events, 769 of them progress), the log's lines, what the managers were asked, the cache folder's files after it |
| `types.ts` | `src/types.rs` | - | - |
| `api.ts` | not ported: the page's half | - | - |

`src/net_fetch.rs` is not a file of the TypeScript: what Electron's `net.fetch` of a file answers (Chromium's loader
of file addresses, its type lists and its sniffer). `src/js.rs` is not one either: `JSON.parse` with JavaScript's key
order, truthiness, `fs.stat`'s numbers (a folder's size 0, as libuv says on Windows), Node's error texts for the file
calls. What `ppo-common::js` has (`Number(text)`, `trim`, number to text, `toFixed`, `Date.now()`) is taken from there.

Checked: `cargo test -p ppo-game-assets`: 9 unit tests, 5 ported tests, 5 golden tests (one more, the registry's file
types, is ignored: it reads this PC's registry). `service.json` was made again from the TypeScript and came out byte
for byte the same. `a_stamps_numbers_are_nodes` compares the stamp's `size` and `mtimeMs` with the launcher's own
Node for a file between two milliseconds, an old file and folders (skipped where `launcher/node_modules/electron` is
missing).

## Left

Nothing of the module. Not proved here: macOS and Linux (the golden files are Windows', their tests `#[cfg(windows)]`;
`net_fetch` has no system type lookup off Windows).

## How other crates use this

`ppo_game_assets::setup(&mut registry, events, GameAssetsSetup { .. }) -> GameAssets`, inside the tokio runtime. It
registers `gameAssets_getState`, `gameAssets_extract`, `gameAssets_getGameStageIcons`, emits `gameAssets_stateChanged`,
and starts the first look at the cache once `when_ready` resolves. What `setup.ts` hung on the other managers are
methods of the returned `GameAssets`; the wiring calls them:

| What setup.ts did | Who calls what on `GameAssets` |
|---|---|
| `settingsManager.onSettingChange("isoPath", listener)` | the settings crate's subscriber of `isoPath`: `on_iso_path_changed()` (start it; nobody awaited it in the original) |
| `dolphinManager.events.subscribe(listener)` | the Dolphin manager's event subscribers: `on_dolphin_event(&event)` |
| `dolphinManager.projectPlusLook = { keep, refresh }` | the Dolphin manager (mods' Project+ removal): `project_plus_look_keep(card)`, `project_plus_look_refresh()` |
| `handleGameAssetProtocol(() => cacheDir)` | the app's protocol handler: `handle_game_asset_protocol(url)` (below) |
| `return { gameAssetsManager }` | `game_assets.game_assets_manager` (`get_state`, `on_state_change`, `refresh`, `idle`) |

### The app's `game-asset://` handler

`app/src/protocols.rs` `serve` answers `game-asset://` itself today (its own resolve, its own type table, the cache root
from `app/src/env.rs`). Once this crate is switched, the app should instead, for every request whose scheme is
`game-asset` (any host, any method):

1. call `game_assets.handle_game_asset_protocol(&uri)` with the request's whole URL as the web view gives it
   (`args.Request().Uri()` in `webview_windows.rs`, `request.uri().to_string()` in `protocols::game_asset`): host,
   path *and* query, not yet decoded. On a blocking thread (it reads the file).
2. `Answer::Response(r)`: status `r.status`, reason `r.status_text`, the headers `r.headers` as given (names in small
   letters), body `r.body`. Add `Access-Control-Allow-Origin: *` as `protocols.rs` does now (Electron's `corsEnabled`
   privilege, which a web view does not have). The method and `Range` are ignored, as Electron's handler ignored them:
   HEAD, POST and a range all get the whole file with 200.
3. `Answer::Failed(net::ERR_UNEXPECTED)`: the handler threw (an address `new URL` refuses, a path `decodeURIComponent`
   refuses: `game-asset://cache/%`). The request must fail as a network error, not get a response (the page's
   `fetch` rejects with "TypeError: Failed to fetch", a picture fires `error`). WebView2 has no call to fail a request
   with a given error: set no response, so that the custom scheme has nobody to answer it. Not tried here: the
   window's owner checks it with `tools/parity/probes/game_asset.js`.

The cache root must be `setup.ts`'s `cacheRoot()`, which `GameAssets::cache_dir()` has (with `theme`): `env.rs` lacks
the development case (`<cwd>/.asset-cache` when not packaged and `PPO_USER_DATA_DIR` is unset) and does not trim
`PPO_ASSET_CACHE`. The sidecar must be given the same root while it runs.

## Needs from others

| Rust | TypeScript call it stands for | From |
|---|---|---|
| `GameAssetsSetup::iso_path` | `settingsManager.get().settings.isoPath` | ppo-settings |
| `DolphinManagerForGameAssets::netplay_sd_card_image` | `dolphinManager.getInstallation(DolphinLaunchType.NETPLAY).sdCardImage` | ppo-dolphin |
| `DolphinManagerForGameAssets::ensure_netplay_user_folder` | `dolphinManager.getInstallation(DolphinLaunchType.NETPLAY).ensureUserFolder()` | ppo-dolphin |
| `DolphinManagerForGameAssets::bundled_dolphin_ready` | `dolphinManager.bundledDolphinReady()` | ppo-dolphin |
| `DolphinManagerForGameAssets::dolphin_tool_path` | `dolphinManager.dolphinToolPath()` | ppo-dolphin |
| `GameAssetsSetup::check_iso` | `checkIso(isoPath)` = main/install_modules.ts `(isoPath) => checkIso(isoPath, isoGameData)` | ppo-main |
| `GameAssetsSetup::find_game_card` | `findGameCard(game)` of main/install_modules.ts (the first build of `mods.builds()` whose card `identifyPlusFamilyCard` says is that game) | ppo-dolphin-mods |
| `GameAssetsSetup::{is_packaged, cwd, user_data, env, when_ready}` | `app.isPackaged`, `process.cwd()`, `app.getPath("userData")`, `process.env[name]`, `app.whenReady()` | app / ppo-platform |
| the listeners above (`on_iso_path_changed`, `on_dolphin_event`, `project_plus_look_*`) | `onSettingChange`, `events.subscribe`, `projectPlusLook` | ppo-settings, ppo-dolphin |

## Looks wrong in the original (ported as it is)

- `findGameCard` and the stage icon reader trust `game` as a folder name only through `knowsGameStages`; a payload
  without `game` counts as Project+'s table there (`tableOf(undefined)`), so `findGameCard(undefined)` is asked for.
- `refresh()` while one runs answers that one, even when the second asks `force` and the first did not: a
  `gameAssets_extract` during a start's refresh does not extract again.
- `_loadCached` compares the stamps as JSON texts, so a sources.json with the same values in another key order is not
  current, and makes a full extraction.
- A cache of a folder disc (`PPO_DISC_FOLDER`) has no size or time in its stamp: a changed folder is not seen.
- `idle()` waits for the refresh that runs when it is called, not for one started while it waits.
- The `isoPath` listener's and `onReady`'s failures (a failing `bundledDolphinReady`) were unhandled rejections or a
  bare `log.error`; the state the page is told stays what it was.

## Deviations

- (Removed: `gameAssets_getGameStageIcons` with a `game` that is no text answered without asking `findGameCard`.
  `FindCard` now takes the game as the page sent it (a `serde_json::Value`; the app's closure compares a card's id
  with `===`, so a value that is no text finds none), and the handler takes the bridge's value
  (`Registry::handle_wire`): a game that is null or a number whose text is no table's is answered at once, one
  that is falsy (absent included: Project+'s table) or whose text is a table's name or a name every object has
  (`["rex-0.5"]`, `"constructor"`) is asked for, then answered null; no payload and null reject with V8's
  destructuring texts. The service golden compares the calls of those steps too: two differed before.)
- (Removed: `gameAssets_getState` and `gameAssets_extract` refused a payload that is not an object with the
  registry's text, none of the three rejected for a BigInt in the payload (utils/ipc.ts's hash), and a truthy game
  whose text is "" (`[]`) asked `findGameCard` as Project+'s. tests/golden_payload.rs (payload.golden.ts,
  tools/golden/payload_cases.ts): the 3 channels given 64 odd payloads; 19 differed before.)
- The scheme's privileges (`GAME_ASSET_SCHEME_PRIVILEGES`) are the web view's to give: not in this crate.
- The values the payload goldens lacked (tools/golden/payload_cases.ts `ODD_KINDS`: a RegExp, the wrapper objects,
  an object that contains itself) and `new String("pplus")` for `game`: 7 steps more (the same file twice, the diff only
  adds them). `String(game)` of a RegExp, a wrapper or a cycle's place is ppo-common's (`js_payload::string_of`), where it
  was `[object <tag>]`: a String object naming a game is that game's key (one step differed before).
