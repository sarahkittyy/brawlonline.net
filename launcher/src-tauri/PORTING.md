# The launcher in Rust (Tauri)

Branch `tauri-launcher`. The goal: the same launcher, in every way a player or the servers can tell,
with its main process written in Rust and its window a Tauri one. Nothing is "close enough": a
difference from the Electron launcher is a bug of the port, unless it is listed under
[Differences that are decided](#differences-that-are-decided).

## How it fits together

```
launcher/
  src/renderer/         the page: React, unchanged, one build for both launchers
  src/main/preload.ts   what the page calls (window.electron): unchanged
  src/*/ipc.ts          the endpoints' names and payloads: unchanged, the contract
  src/*/api.ts          the page's half of each endpoint: unchanged
  src/tauri/bridge/     the preload built for the Tauri page ("electron" is a stand-in there)
  src/tauri/codec.ts    values JSON cannot carry (undefined, Date, bytes), both ways
  src/tauri/sidecar/    TEMPORARY: the old main process without a window
  src-tauri/
    app/                the Tauri app: window, app:// and game-asset:// pages, call routing
    crates/ipc/         Registry (handlers), Events (to the page), js (undefined, dates, bytes)
    crates/core/        AppInfo (name, version, folders), Scope (the log)
    crates/<module>/    one crate per module of the old main process
    tools/parity/       compares the two launchers while both run
    tools/golden/       makes reference answers from the TypeScript
```

The page does not know which launcher it is in. Under Electron its preload talks to the main process
over Electron's IPC. Under Tauri the same preload code is the "bridge", and every call
(`ipcRenderer.invoke(channel, payload)`) reaches `app/src/host.rs`, which gives it to the endpoint's
Rust handler if one is registered, and otherwise to the **sidecar**: the launcher's Electron main
process started hidden, with all of its modules, answering over a local socket. So the Tauri
launcher works in full today, and each endpoint moves to Rust when its handler is registered. When
the last one has moved, the sidecar and `src/tauri/sidecar` are deleted.

`PPO_BACKEND` picks the routing: `rust` (the default, and always in a packaged build: no sidecar),
`node` (the sidecar for everything it has) and `mixed` (the sidecar's modules, with the channels the
app registers itself answered in Rust); `node` and `mixed` are kept as comparison tools until the
sidecar is deleted.

A module is switched to Rust **whole**: the modules share state inside one process (the settings,
the Dolphin manager), so half a module in each process would have two copies of it. Until a module's
crate is complete and every crate it depends on is switched, its handlers are not registered in
`app/src/main.rs` and the sidecar keeps answering. A finished crate is still proved on its own, by
its tests and golden files.

## Building and running

All from `launcher/`. Rust builds go to `E:\brawl-online-testing\tauri-launcher\target`: set
`CARGO_TARGET_DIR=E:/brawl-online-testing/tauri-launcher/target` in every shell (D: is nearly full).

```
npm run tauri:build          # bridge + sidecar + page (run again after changing src/)
npm run build:main           # the Electron launcher's main process, for the reference launcher
cargo build --manifest-path src-tauri/Cargo.toml -p brawl-online-launcher
cargo test  --manifest-path src-tauri/Cargo.toml -p <your crate>
```

(`npx`/`npm run` fail in sessions with a very long PATH: run the tools with node (or
`.\node_modules\.bin\eslint.cmd`), e.g.
`NODE_ENV=production TS_NODE_TRANSPILE_ONLY=true node node_modules/webpack/bin/webpack.js --config ./.erb/configs/webpack.config.tauri.bridge.ts`,
`node node_modules/eslint/bin/eslint.js <files>`, and vitest as
`ELECTRON_RUN_AS_NODE=true node_modules/electron/dist/electron.exe ./node_modules/vitest/vitest.mjs --run <path>` with `NODE_ENV` unset.)

The two launchers side by side, each with its own scratch profile (never the real ones):

```
# Tauri (debug build; Rust alone unless PPO_BACKEND=node|mixed), page debugging on 9333
PPO_USER_DATA_DIR='E:\brawl-online-testing\tauri-launcher\<you>-t' PPO_REMOTE_DEBUGGING_PORT=9333 \
  E:/brawl-online-testing/tauri-launcher/target/debug/brawl-online.exe
# Electron (the reference), page debugging on 9334
NODE_ENV=production PPO_USER_DATA_DIR='E:\brawl-online-testing\tauri-launcher\<you>-e' PPO_REMOTE_DEBUGGING_PORT=9334 \
  node_modules/electron/dist/electron.exe release/app
```

(A bridge change needs the app restarted, not the page reloaded: the bridge is read once when the
window is made. Tools that connect to the debugging ports need
`NODE_OPTIONS=--no-network-family-autoselection` on this PC. Electron's `NODE_ENV`, `DEBUG_PROD`
and `START_MINIMIZED` are build-time constants of a production build: the Tauri app reads them at
build time too, `app/src/env.rs`.)

Pick your own ports and profile folders (`PARITY_TAURI_PORT`, `PARITY_ELECTRON_PORT`) so two people
testing at once do not meet. Stop what you started, by the PID you started, when you are done.
Servers: use the local staging servers (`tools/staging/staging.py`, see its `--help`) for anything
that logs in or writes; never production.

## Proving a port is the same

Three kinds of proof. A work package is done when all that apply are in the repo and pass.

1. **The module's own tests, ported.** Every `*.test.ts` case of the module has a Rust test of the
   same name (snake_case) asserting the same values. Port the test before the code it tests. A case
   that cannot be ported is listed in the crate's `PORT_NOTES.md` with the reason.

2. **Golden files** for anything that turns an input into an output (parsers, formatters, file
   writers, argument builders): a TypeScript script calls the real function on many inputs (the
   tests' own, edge cases, random ones from a fixed seed) and prints JSON; the Rust test reads the
   file and must match exactly. `node src-tauri/tools/golden/run.js <script.ts> > crates/<crate>/tests/golden/<name>.json`
   (see `tools/golden/example.ts`). Keep the script beside the JSON as `<name>.golden.ts` so the
   file can be made again. (What needs Electron's main process itself, `app` or `dialog`, is a
   script run as `node_modules/electron/dist/electron.exe <script.js>`: see
   `crates/platform/tests/golden`. The pre-commit hook reformats committed scripts with prettier.
   A script that opens a socket to 127.0.0.1 calls `net.setDefaultAutoSelectFamily(false)` first:
   on this PC Node otherwise gives the connection up after 250 ms. Run `eslint --fix` on a golden
   script before committing it, or lint-staged leaves the tree changed; eslint refuses number
   literals that lose precision and a literal U+2028 in a string. A golden file cannot hold a lone
   surrogate: write `toWellFormed()` text. Code that logs or starts a worker needs `electron-log`,
   `threads` and `utils/register_worker` replaced before it is imported: see
   `crates/replays/tests/golden/_mocks.ts` and `crates/database/tests/golden/support.ts`; a script
   whose code leaves a timer running must exit by itself. Code that reads local time: the ported
   function takes the time zone and the script sets `process.env.TZ`. Answers that depend on the
   file system's case rules are Windows answers: the Rust test is `#[cfg(windows)]`. Node's zlib
   in Electron is Chromium's: no Rust deflate crate writes the same bytes, `ppo_brawl_assets`'
   `deflate.rs` is a port of it. `TextDecoder("shift_jis")` and `encoding_rs` differ at lead byte
   0xF9. `serde_json` refuses `1e999`, a lone surrogate escape and nesting past 128 levels, which
   `JSON.parse` takes. After `commit.ps1`, a reformatted golden script can be left `MM`: `git add`
   that path again. The hook also runs prettier on staged scripts, so the committed file can differ from the written one. A golden file made with `gzip -n -9` has the same bytes every run. The first golden test run after a build can take minutes (the script's compile); run again it takes seconds. A large golden file may be committed gzipped (`<name>.json.gz`, read with
   `flate2` as a dev-dependency). `src-tauri/.gitattributes` marks `*.gz`, `*.zip`, `*.sqlite` and `*.dat` as bytes; a fixture of bytes under another ending needs a line there, or git commits it with its CR LF pairs made LF while the working copy stays whole (check: `git cat-file blob HEAD:<path>` has the file's hash). The log sink is one per process: tests that read the log share a
   lock; `sqlite::capture_statements` is per thread. A script that loads `utils/ipc` sets
   `process.type = "browser"` first. Files made in the same millisecond have no order by file
   time on Windows: wait between them and mask the times. libuv says a folder's size is 0 on
   Windows, Rust's `metadata.len()` 4096. Close a database before its `TempDir` is dropped. A fetch to a port the system chose (30000 and up) can time out on this PC: a script's raw server binds the first free port from a fixed number. Windows holds an acknowledgement back for about 200 ms on loopback: answers that must arrive in an order are spaced 600 ms apart. Connections to 127.0.0.1 at times
   stop getting through on this PC for seconds to minutes (every program's, to any address of this
   computer, to a listener open for an hour as to one just opened: warming a listener does not
   help; a few thousand connections to 127.0.0.1 within seconds, by any process, start such a
   stretch of 20 to 25 s, and churn going on keeps it going: `crates/common/PORT_NOTES.md`): a test's fake server is better behind a named pipe on Windows, as
   `crates/social/tests/common/mod.rs` does (the Rust client gets `ppo_http::undici::Fetch::with_socket_path`).
   Where it cannot be (the code under test reaches its server through `ppo_http::node_http` or
   Electron's `net`, which have no socketPath, or TCP is what is tested), the test stays on TCP and
   runs a failed case again only when `ppo_common::testing::loopback`'s watcher saw a connection not
   get through while it ran (at most 3 times, each printed; `crates/common/PORT_NOTES.md`), and
   `tools/golden/run.js` runs a script that names 127.0.0.1 again on the same word; and a test's waits give up
   after a minute, not seconds (a client that takes a base URL over TCP keeps 127.0.0.1 and
   tries a connection again when it is not made; a golden script reaches a pipe by replacing
   `globalThis.fetch` with one on an undici dispatcher with `socketPath`: `fetchOver` in
   `crates/spectate/tests/golden`). A golden script whose only live handle is an `unref()`ed timer
   exits with code 0 and an empty file. Write U+2028 and U+FEFF in a script as `\u` escapes. A script that measures time (pings, timers) gives counts that differ by one or two between runs on Windows (the 15.6 ms timer tick): compare those with a tolerance. Source files in this checkout have CRLF line ends (`core.autocrlf`), so a scripted replace of text with a line break in it finds nothing.) Files the launcher writes (settings, ini, sqlite, SD card images, zips)
   are compared byte for byte, or field by field where bytes hold a time.

   **Numbers in text.** JavaScript writes a whole number as `1`; serde_json writes an `f64` 1 as
   `1.0` (a server that reads an integer refuses it), -0 as `-0.0` and 0.000005 as `5e-6`; Rust's
   `{}` writes 1e21 in full, 1e-7 as `0.0000001`, an infinity as `inf` and some halfway doubles
   with another last digit, and `{:?}` writes `1.0`. A number that reaches a file, a request body or
   URL, a log line or a child's command line is written with `ppo_common::js_number` (`JsNumber`,
   `#[serde(with = "ppo_common::js_number")]`), with `js_json::stringify_value` /
   `stringify_value_pretty` when it is in a `serde_json::Value`, or with `js::number_to_string` in
   text; and a number JavaScript keeps with a fraction (a time in ms, a ratio) is not held in an
   integer. A golden test of such output compares the numbers' text: the text itself, or the parsed
   value with `==` (serde_json keeps `1` and `1.0` apart; never compare numbers by `as_f64()`)
   together with `js_json::is_stringify_text(text, indent)`, which a text that JSON.stringify would
   not have written fails. Answers and events to the page are free of this: the bridge parses them.

   **Key order.** serde_json keeps an object's keys in order here (`preserve_order`), but
   `Value == Value` and `assert_eq!` on values compare objects without it, so a golden test
   compared that way does not see a key out of place. Compare with `ppo_common::assert_json_eq!`
   (as `assert_eq!`, for values and `Option`s and lists of them) or `ppo_common::testing`'s
   `same_json` / `json_difference`, and text written to a file, body or log with
   `testing::assert_json_text` (order and JavaScript's numbers). Take a key out of a golden's
   record with `shift_remove`: `Map::remove` moves the last key into its place. A part whose
   order the original does not fix (headers as a set, a Map nobody iterates) goes through
   `testing::without_key_order` on both sides, with a comment saying why.

   **Undefined keys.** `JSON.stringify` drops a key whose value is `undefined`; Electron's clone
   keeps it (`'k' in answer`, `Object.keys`). So a golden script records what the page receives (an
   answer, an event's payload) in the bridge's form, with `src/tauri/codec.ts`' `encode`, which
   also keeps array holes, NaN, -0, Dates, bytes, Map and Set; and the Rust test compares the
   port's wire value (what `Registry::invoke` answers, what `Events` emits) with
   `ppo_common::assert_page_eq!` or `testing::page_difference` (key order and undefined count, how a
   number is written does not). Files, request bodies and log lines go through `JSON.stringify` in
   the original too: record those as they are.

3. **Parity probes** for endpoints, once the module is switched: `tools/parity/probes/<module>.js`
   calls the endpoints through `window.electron` in both running launchers and `parity.mjs probe`
   compares the answers, key order included. `parity.mjs shot` compares screenshots of a page.
   A probe file starts with `/* eslint-disable */` (it is one expression, not a module).

## Rules of the port

**The TypeScript is the specification.** Port what the code does, including what looks odd. Do not
fix, tidy or improve behaviour in passing: note it in `PORT_NOTES.md` under "Looks wrong in the
original" and port it as it is. Keep the original's comments that explain *why* (the bug reports,
the measurements): they move with the code.

**Names.** One crate per module: `crates/<module>` named `ppo-<module>` (`ppo-settings`,
`ppo-dolphin-install`). Files and functions keep the TypeScript's names in snake_case, so
`mods/room_save.ts` `readRoomSave` is `room_save.rs` `read_room_save`. Each crate that has
endpoints exposes `pub fn setup(registry: &mut Registry, events: Events, ...) -> ...` mirroring the
module's `setup.ts`, taking what `setup.ts` takes.

**Endpoints.** Channel names and payload shapes are those of `ipc.ts`, exactly.

```rust
registry.handle("checkValidIso", move |input: CheckValidIso| { let this = this.clone(); async move {
    Ok(IsoAnswer { path: input.path, valid: this.check(&input.path).await? })
}});
events.emit("isoVerificationProgress", Progress { path, current, total });
```

- Field names are the TypeScript's: `#[serde(rename_all = "camelCase")]`.
- Key order reaches the page (`Object.keys`, lists made from maps): declare struct fields in the
  order the TypeScript object literal writes them; for maps use `serde_json::Map` or `indexmap`
  in insertion order, never `HashMap`/`BTreeMap`.
- `null`, `undefined` and absent are three things to the page. An `Option` is `null` by default.
  Field left out by the original: `#[serde(skip_serializing_if = "Option::is_none")]`. Field
  written with value `undefined`: `#[serde(serialize_with = "ppo_ipc::js::undefined_if_none")]`.
  A payload's `undefined` fields arrive absent. Dates and bytes: `ppo_ipc::js::{JsDate, JsBytes}`.
  A number that can be `NaN`, an infinity or `-0` (the bridge sends those tagged, and a plain
  `f64` field refuses them): `#[serde(with = "ppo_ipc::js::number")]`.
- Listeners and callbacks are called with no lock of the module held: the original's callbacks
  call back into the module that called them.
- Numbers: JavaScript has one number type (a double). Keep the original's arithmetic where a
  result is shown or stored: integer division, rounding (`Math.round` rounds half up, also for
  negatives), `toFixed`, bit operations on 32 bits, sums that pass 2^53. JSON has no `NaN` or
  `Infinity`: `JSON.stringify` writes `null` for them, the page's bridge writes a tag (codec.ts).
- Errors: a handler's `Err(IpcError::new(msg))` reaches the page as Electron's
  `Error invoking remote method '<channel>': Error: <msg>`. A TypeScript error class that sets
  `name` needs `IpcError::named(name, msg)`. The page often shows `message` to the player: the
  text must be the original's, character for character.
- Strings shown to the player or written to logs and files are copied exactly. JavaScript strings
  are UTF-16: `length`, `slice`, `padEnd`, sorting (`localeCompare`, default `sort()`) and
  `toLowerCase` differ from Rust's on non-ASCII text. Where the original's result depends on it,
  do it the JavaScript way and test it with non-ASCII input.
- Sorting: `Array.prototype.sort` is stable, and so is `slice::sort_by`. Default `sort()` compares
  UTF-16 code units.
- Time: `Date.now()` is milliseconds; timers and timeouts keep their values.
- Files on disk keep their formats, names and places: a player goes from the Electron launcher to
  this one (and back) with the same profile folder.
- HTTP: the same requests (method, path, headers, body bytes where a server could tell), the same
  timeouts and retries. Use `reqwest` (rustls). The `User-Agent` and other headers the old code
  sent are part of the contract. Where the original used `fetch`, start from
  `ppo_common::node_fetch` (Node's fetch behaviour and error texts); reqwest adds a `Referer` on
  redirects that Node does not (`.referer(false)`).
- JavaScript's own behaviour (number to text, `toFixed`, `Math.round`, `Number(text)`, UTF-16
  length and slice, default sort order, Node's `path` and fs error texts) is in `ppo_common::js`,
  `node_path`, `node_fs`, `node_error`: use those, do not write another.
- JSON that the main process only passes along (a ruleset from the page to the server) stays a
  `serde_json::Value`, so key order and fields this version does not know survive.
- Logging: `const LOG: Scope = Scope::new("accounts");` with the original's scope name and the
  original's text. Bug reports are read by their log lines.
- Child processes: the same executable, arguments, environment, working folder and stdio.

**What a crate may depend on.** `ppo-ipc`, `ppo-core`, and crates of modules its TypeScript
imports that are already in `crates/`. If the original imports something that is not ported yet, or
that would make two crates depend on each other, take it as a parameter: a trait or a closure
defined in your crate, as `setup.ts` already passes managers and callbacks around. Say so in
`PORT_NOTES.md` ("Needs from others") so the wiring is done when the other side exists. Do not port
another package's files to get unblocked.

**Third-party crates.** Declare them in your crate's `Cargo.toml` (not the workspace's); other
crates of the port by path (`ppo-common = { path = "../common" }`). Do not commit `Cargo.lock`:
the coordinator does. Prefer the
ones already used in the workspace (`cargo tree`), pure Rust, no C toolchain needs beyond what
`rusqlite` (bundled) has. `tokio` for async, `reqwest` for HTTP, `rusqlite` for SQLite,
`tokio-tungstenite` for WebSockets, `zip`/`flate2` for archives, RustCrypto crates for hashes and
ciphers.

## Working in this checkout

Several agents work in this worktree at the same time.

- One checkout: do not make another worktree or copy of the repo that builds into the shared
  `CARGO_TARGET_DIR` (cargo builds a workspace crate under the same name whatever folder it is
  in, and the two overwrite each other's builds). An edit to a crate others depend on must build
  at every save, as a new crate must: if the tree does not build because of someone else's
  half-made edit, wait a few minutes and try again.
- A test's own scratch may be in the system temp folder through `tempfile` (the original's tests
  use `os.tmpdir()`), and must leave nothing there.
- Touch only your crate (`src-tauri/crates/<yours>/`), your probe and golden files. Not the
  workspace `Cargo.toml` (members are `crates/*`: a new crate is picked up), not `app/`, not other
  crates, not `src/` (the TypeScript is read-only for the port), not this file: put status and
  questions in your crate's `PORT_NOTES.md` and in your final report.
- `cargo test -p <your crate>` only. The build folder is shared: cargo waits for another build to
  finish ("Blocking waiting for file lock"), sometimes for minutes; that is normal. A new crate must
  have its `Cargo.toml` and `src/lib.rs` from its first moment on disk: a half-made member stops
  every other agent's cargo. Do not `cargo clean`, do not
  `cargo build` the whole workspace, do not run more than one cargo at a time yourself.
- Commit locally, never push. Commit only your own files, by path, with the script that gives the
  repo's hooks a PATH they can run with (a plain `git commit` from an agent's shell fails with
  "'husky-run' is not recognized"; never use `--no-verify`):
  `powershell -NoProfile -File launcher/src-tauri/tools/commit.ps1 -MessageFile <message file> <path> [<path> ...]`
  (paths relative to the worktree's root; it adds and commits exactly those paths). Never
  `git add -A`, `git commit -a`, `git stash`, `git reset --hard`, `git checkout -- .` or anything
  else that touches files that are not yours. Commits are authored as the repo's user with no
  co-author or tool trailer.
- Commit messages say what the launcher does now and how it was checked, in full sentences, like
  the rest of `git log`. No quotes of anyone's messages.
- Do not start helper agents. Every wait has a timeout (10 minutes at most) and checks that what it
  waits for is alive.
- Stop only processes you started, by PID. Never by name or window title: other launchers,
  Dolphins and servers on this PC belong to other people's work.
- Scratch files go under `E:\brawl-online-testing\tauri-launcher\<your package>\` only; delete them
  when done. Nothing in `E:\` root, nothing in the real profile folders
  (`%APPDATA%\Brawl Online`, `Brawl Online-dev`).
- No production writes of any kind. Reading the public site is fine.
- The worktree has junctions (`launcher/node_modules`, `launcher/src/node_modules`,
  `launcher/release/app/node_modules`): never delete folders recursively above them.

## Differences that are decided

- Game switch snapshots made ahead (owner's decision, 2026-12-15): the 30 s look first takes a
  cheap fingerprint (file sizes and times, the launcher's settings, the held Dolphin.ini and
  GFX.ini settings, the Brawl save's files) and sets the games' cards up again only when it, a
  target's card, boot file or snapshot files, or the record changed, a maker's wait ended, a look
  failed or 10 minutes have passed; the Electron launcher sets every card up on every look. A
  snapshot is made exactly when the Electron launcher would make it. `ppo-dolphin-base`'s and
  `ppo-dolphin`'s `PORT_NOTES.md` have the detail.
- Polls and fetches done once, or only when something changed (board card, 2026-12-15). Rust side:
  `game-status.json` is read again only when its size or modified time moved
  (`room_handoff::read_game_status`, which every loop that reads it goes through); the games
  catalog is asked for with the last answer's ETag and Last-Modified (a 304 keeps it) and
  `catalog.json` is written only when it holds something else; Spectate's watch looks the game up in
  the social stream's live games feed and auto play reads that feed, fetching `/v1/live` only
  without it or for a game it has not, and auto play's pick is not looked up a second time; a kept
  spectated game's copy (`manual_clips`) gets what came appended instead of the whole file written
  again every 5 s. The bridge answers a native call with an empty `payloadHash` (nothing reads it;
  the Electron launcher's is a SHA-1 of the payload). The page (shared with the Electron launcher on
  this branch): one poll per list however many parts read it (`lib/shared_poll.ts`: the room list,
  the live games, which the Friends tab now reads under Spectate's key, and Twitch's streams); the
  game switch question (`gameSwitchRequest`) only around a search and while the social stream is
  down; Rulesets and Match history read their first page again on focus, not every page loaded,
  and Match history looks replays up a page of matches at a time; an unchanged games state is not
  stored again.

Other candidates found so far are in [Open questions](#open-questions).

## Deviations to remove

Places where a ported crate knowingly does not do what the original does. Each is a bug of the port
until it is fixed or moved to the list above. (Each crate's `PORT_NOTES.md` has the detail.)

- `ppo-common`: a surrogate pair cut in half becomes U+FFFD (a `String` cannot hold half a pair;
  nothing differs on screen).
- `ppo-platform`: a Rust error's log line has no JavaScript stack (the original's names its
  minified bundle's positions, which change with every build).
- `ppo-replays`: a kept game's name cut inside a surrogate pair is the same file on disk
  (Node writes U+FFFD too) but the clip's path in the settings file and the path the page gets
  have U+FFFD where the original keeps the half pair; the three "failed to create worker / pool /
  manager" lines are ported but nothing can make them appear on either side.
- `ppo-dolphin-base` (the full list is in its `PORT_NOTES.md`, "Where the port differs"): `game_data` and `dolphin_tool` decode a
  child's output whole (Node: each piece the pipe gave it, so the original itself varies where a
  read cuts a multi-byte character); `mp4_concat` fails as the original past V8's argument
  limit, taken as 124,850 samples a track where the original's own limit moved between 124,850
  and 124,882 from run to run.
- `ppo-settings`: a stored value of the wrong type read through the typed `get()` is the default
  (the original hands back what is stored; `get_value()`, the file and the messages are exact);
  two subscribers of one change may write Dolphin.ini in the other order; the atomic write's temp
  file name has another number than write-file-atomic's; an unhandled rejection's log line has no
  stack; `updateSettings` (42 odd payloads as the original, the not-iterable text the shipped
  bundle's `e is not iterable`) does not model a value with a "ref" to the update or list around
  it.
- `ppo-game-assets`: the app's
  `protocols.rs` still gives its own `game-asset://` answer and `env.rs` its own cache root
  (no development case, `PPO_ASSET_CACHE` not trimmed): the switch-over calls
  `GameAssets::handle_game_asset_protocol` and `cache_dir()` instead.
- `ppo-accounts`: a "v10" value of 3 to 14 bytes logs a warning and asks for a login (it ends
  Electron's process with 0xC0000409 at every start, checked: cannot be ported as it is); KWallet
  is not ported, so on KDE tokens are stored plain and Electron's "v11" tokens are not read (those
  players log in once more); a logged error has no JavaScript stack.
- `ppo-spectate`: a `uid` that is a Date or a BigInt; at a stream's end the chat file may be
  written after the last playback request (in the original the two wait for the disk with nothing
  ordering them); `MOD_RELEASE_PREFIX` is a copy of `mods/plus_family.ts`'s; error stacks.
- `ppo-dolphin-install` (full list in its `PORT_NOTES.md`, each with what an outsider could tell):
  a Dolphin.ini that cannot be saved always names `open` of Dolphin.ini (the original names the
  call that failed: `ppo-dolphin-base`'s `IniFile::save` should answer a `NodeError`); a damaged Deflate64 entry's error text; numbers in
  progress and log lines for a hand-edited `dolphin.json` or a hosted manifest with odd sizes;
  sockets and FIFOs are copied as files by the config import on macOS and Linux; an absolute
  link target on Windows has no `\\?\` prefix in its raw data. `rebase_settings` still leaves a
  manual clip that is null or has no text path alone: `ppo-dolphin`'s `rebase_paths` is to call
  `try_rebase_settings` and treat its error as the original treats the throw.
- `ppo-dolphin-mods` (its `PORT_NOTES.md`, "Deviations"): `sd_hash` and `sd_listing` decode
  DolphinTool's output whole (Node: per chunk), and `sd_listing` logs an error as `Error: msg`;
  `save_import` skips a file that vanishes mid-check (the original fails) and names the asked
  path in a folder creation error (Node: the first folder it could not make); `known_builds`
  answers none for a name that is a key of `Object.prototype`; `codes` reads a lone surrogate as
  U+FFFD; `one_card`'s TypeError text is ts-node's (the bundled build may word it otherwise);
  `room_match` leaves the pick out of the choices by address, not by object; `mods_request`
  to a running room and `mods_setCodes` past the reads that throw still answer a payload of
  another shape with the registry's text, `mods_join`'s `sdSync` is none when it is not a known
  answer, a uid that is truthy but has no text counts as none, a stored build field or a room
  status field of the wrong type reads as absent, and two tasks' log lines can interleave
  differently. At the switch-over the app calls `setup::setup` with the Dolphin
  manager's `ModsDolphin` and `ModsDolphinSetup`, the accounts manager's `ModsAccounts` and
  `shell.openPath`, and hands the `ModsManager` to the games' setup as its `GamesMods`.
- `ppo-dolphin` (its `PORT_NOTES.md`, "Deviations"): logged errors have no stack;
  `configureDolphin`'s error listener logs where the original throws an uncaught exception in
  the main process; a mod build that does
  not parse as `ModBuild` fails with a TypeError; the snapshot maker's NAND copy is Node 20's
  `fs.cp` (links made as links), with the EPERM a PC without the right to make links would give
  unproved (this PC has it); replays are resolved all at once with one shared cache as the
  original's, but no golden counts the file reads. EmissaryRecomp's start and close branches have golden steps
  but four (a close asked for and made in time: the stand-in has no window to close; a replay
  in EmissaryRecomp; a program that cannot start; an update downloaded before Play). Not proved
  by a golden: a card of another real Project+ release or a
  supported mod (their check is the sha256 of the release's real files).
- `ppo-ipc` and the bridge: a value the page passes reaches a handler as Electron's structured
  clone gives it (67 kinds of value recorded from Electron: undefined, null, holes, NaN, -0,
  BigInt, Date, Map, Set, bytes, RegExp, wrapper objects, an object that contains itself, what
  cannot be cloned); a shared object that is no cycle is sent twice (only `===` could tell), and
  a property read through a cycle is undefined on the Rust side. Odd payloads are proved channel
  by channel against the real `setup.ts` for replays, mods, games, Project Punch, settings,
  emissary, spectate, game assets, social, main, Brawlback, accounts (whole payloads and field
  by field, 3,300 steps), the
  Dolphin manager's (1,492 payloads; preparePPlusRelease, getProjectPlus and
  replaceProjectPlusCard not swept: they download) and the app's own channels; mods (1,796) and
  games (386) with tools/golden/payload_cases.ts' kinds too; being done: Discord's two channels;
  left in mods: `mods_request` and `mods_setCodes` values of other shapes and stored fields of
  the wrong type (`crates/dolphin_mods/PORT_NOTES.md`).
- The app (`app/PORT_NOTES.md`, "Closing (22d)"): a lone surrogate in a stored key or value
  arrives as U+FFFD, and what the Electron launcher stores after the first start is not carried
  again; Tauri's own names on `window` (`__TAURI_INTERNALS__`, `__TAURI_EVENT_PLUGIN_INTERNALS__`,
  `ipc`, `isTauri`) and `chrome.webview` cannot be taken away, and a replaced function shows its
  source as text, not "[native code]"; the window shows 0.1-0.5 s after load (Electron: 6-16 ms);
  a web-page window that failed is closed, not hidden; a download's file-type list and saving to
  the chosen file were not compared; a second start logs the original's 13 entries in its order
  (ten runs each) and leaves the same files but Chromium's `Preferences`, which only Electron's
  rewrites; it lives 0.17-2.0 s (Electron: 2.3-4.7 s), its lines carry no stack, and how its
  lines fall among the first launcher's depends on timing in both. On a profile with an ISO and a
  Dolphin it stops where Electron's does (no ISO check, no "Bundled Dolphin" line, no Settings
  save: `install_modules::Start::Second`; 12 lines in 10 of 10 runs in both).
- File calls: deletes, renames, copies and the atomic write are libuv's in every crate
  (`ppo_common::node_fs`, proved against the launcher's Node by 164 + 112 golden cases on plain,
  read-only and held files, folders in the way, links); `node_fs::rename`'s error names the
  paths as given where Node makes them absolute; `ppo-social`'s `.bad` rename and `ppo-accounts`'
  session store keep their own MoveFileExW; `ppo-game-assets`' refresh, `ppo-spectate` and the
  app were switched without a held-file test; macOS and Linux have no golden for these.
- Child processes: every program the main process starts on Windows is started as Node's
  `spawn`/`execFile` start it (`ppo_common::node_spawn`, `node_exec`: the command line's
  quoting, the environment without Windows' hidden names, flags, pipes, `maxBuffer`, `timeout`,
  the error's fields; 35 golden starts and one from Electron, plus a golden per caller). Left:
  a `.bat`/`.cmd` given as the Dolphin (Node throws; the port answers an error); the update
  installer's fallback opens the folder with `explorer` (the original: `shell.openPath`); the
  Unix side is tokio's spawn (differences from libuv listed in `crates/common/PORT_NOTES.md`).
- `ppo-main` update engine (its `PORT_NOTES.md`, "Differences from the original"): its
  requests are Electron's `net`'s, line for line; no Chromium proxy discovery (and no proxy
  from the environment any more); js-yaml's error texts lack its `(line:col)` and
  snippet; a cancelled download's temp file is deleted at once (Chromium keeps it delete-pending
  for an unknown time).
- `ppo-emissary`: `compareTags` falls back to UTF-16 order where the original uses
  `localeCompare` (differs where a capital meets another letter); a wrong-typed field of
  current/staged/game.json reads as absent (the original passes it through);
  `parseRelease` refuses an asset of size NaN.
- `ppo-dolphin-games`, `ppo-project-punch`: a catalog game whose id is `constructor` gets the
  catalog's name (the original: the text of the `Object` function); a damaged save's log line
  always says "unexpected end of file" (Node names the damage); an old launcher file that is a
  folder gives an error without Node's code, errno and syscall; with test mode on and a malformed
  test switch the port takes test mode as off (the original's setup throws, or its endpoints
  reject); a zip that cannot be opened is closed (node-stream-zip leaves it open, so Remove fails
  with EPERM until the launcher restarts: listed as wrong in the original). At the switch-over the
  app calls `GamesHandle::when_ready()` (the original's `app.whenReady()`).
- `ppo-brawlback` (its `PORT_NOTES.md`, "Deviations"): the sign-in listener is the port's own
  HTTP server (Node's 300 s request timeout, chunked request bodies and `Expect: 100-continue` are
  not there; a failure to listen has Rust's text); a cancel during the card build ends with
  card_build's AbortError text, not "Cancelled"; the release-page request goes through its own
  client; a child is killed with SIGKILL on Unix (Node: SIGTERM), and `execFile`'s timeout and
  spawn error texts are not compared; an IPv6 zone that is not a number is sent with scope 0;
  card_build drops its other downloads when one fails for good; TLS error texts are rustls';
  a failure to read the test mode at setup carries on (setup.ts throws); `watchRooms` reads
  `watching` as a boolean only; an account file that cannot be deleted gives Rust's error text;
  an `outdated` state's error is always text. At the switch-over the app gives `setup` the
  hand-over windows, userData, `isPackaged`, `whenReady`, safeStorage as a `Cipher`,
  `openExternal`, the environment and the platform, and calls `quit()` at will-quit; the
  Dolphin manager implements `BrawlbackDolphin` (eight calls).
- `ppo-http` (its `PORT_NOTES.md`, "Deviations"): the TLS ClientHello is rustls' (a server that
  fingerprints TLS can tell it from Node's OpenSSL or Chromium's BoringSSL), and TLS error texts
  are rustls'; only a name's first
  address is tried (Node and Chromium race IPv4 and IPv6); no proxy discovery, no HTTP cache, and
  `net`'s cookies are kept in memory, not in the profile; undici's 300 s header and body limits
  are ported (`timeouts.json`, run against Node and Electron, whose `net` has no such limit) but
  each fast timer's first tick is taken as half a tick (undici's clock is shared by the process),
  and the body limit counts from the last piece read, not the last that arrived; Electron's `net`
  was not run against a 1xx before the answer or a 205 with a body (its golden starts Electron as an
  app; the port hands a 1xx on as the answer); a server that never
  accepts the TCP connection could not be made on this PC (the listed stall cases accept and then
  say nothing).
- Copies to fold into one: `ppo-brawl-assets`' `node_path.rs` (`join`, `dirname`, `os.tmpdir()`,
  `mkdtemp`: `ppo-common` lacks them); `ppo-dolphin-base`'s `from_others.rs` and its own Node path, errno,
  tmpdir, number and date helpers (belong in `ppo-common`); `ppo-replays` has private `js`, `js_date`, `node_path`, `node_fs`,
  `zlib` and a `pplus_releases` piece (belong in `ppo-common`), `FolderMove` and `safeFileName`
  (belong to the dolphin crates); `ppo-social` has a private `js`. `ppo-dolphin-base`'s
  `PlaybackMark` writes its keys in another order than `replay_marks.ts`, and its `SavedClip`
  duplicates `ppo-replays`'.

## Open questions

For the owner to decide. The window's are detailed, with choices and costs, in `app/PORT_NOTES.md`.

- **The page's engine.** Tauri uses the system's web view: WebView2 on Windows (Chromium, but the
  installed version, 158 on this PC, not Electron 34's Chromium 132), WKWebView on macOS, WebKitGTK
  on Linux. On Windows every page lays out the same; with two Chromium features turned off
  (`UseGammaContrastRegistrySettings`, `SkiaGraphite`) 0.2 to 6 % of a page's pixels still differ,
  by at most 6/255 in a channel (text edges, translucent fills one step apart): rounding between
  the two Chromium versions. The choices: accept it, ship a fixed WebView2 runtime of a chosen
  version, or use Tauri 3's Chromium (CEF) runtime (alpha), which would also make macOS and Linux
  the same engine. macOS and Linux are untested and their web view settings unwritten.
- **WebView2's own connections.** Its component updater asked edge.microsoft.com for Edge
  components at every start (Electron has none); turned off with Chromium's
  `--disable-component-update`, which is not on Microsoft's list of WebView2 flags, so a later
  runtime may ignore it (no documented option stops it; tracking prevention off does not). Left
  in both launchers alike: proxy auto-detection's `wpad` lookups and the IPv6 reachability check
  (a UDP socket that sends nothing). `app/PORT_NOTES.md`, "Closing (22d)" section 7.
- **User agent**: now frozen to the Electron launcher's strings (the servers see the same); or
  name the real engine.
- **The Windows menu bar** is the system's (20 px high, system-look menus) where Electron draws
  its own (26 px); a menu key fires even if the page prevents it.
- **Small things the page could see**: permission queries say "prompt" before being asked
  (Electron: "granted"; requests are granted in both); `window` has Tauri's and WebView2's extra
  names; `outerWidth/outerHeight` are the page's size; a fetch of `game-asset://` has
  `Response.type` "cors" (Electron: "basic"); downloads would show Edge's bubble (the page never
  downloads).
- **The window shows** when the page has loaded, not at its first paint.
- **Web page windows** leave a `webview-external/<host>` folder each; quitting waits at most 60 s
  for the sidecar.
- **A second start** (a link clicked while the launcher runs) installs every module and writes
  their lines into the running launcher's main.log before it exits, in the original; ported so
  (it costs a sidecar start now). Keep, or hand over and end at once.
- **A bad test switch** leaves a windowless process after its error box, in the original; ported
  so. Keep, or exit.
- **Updating.** A Tauri installer now exists that the Electron launcher's updater takes as its
  own (same NSIS script, folder, registry key, switches, `app-update.yml`, `elevate.exe`), but only
  when CI signs it with the same certificate: an installed launcher refuses an unsigned one. To
  decide or do: the wording of the message when the WebView2 runtime is missing and cannot be
  installed (the port's own text); whether the launcher shows an error box when its window cannot
  open (today nothing is shown); whether the program's manifest declares DPI awareness as
  Electron's does; the tests on another machine (package 23). On macOS electron-updater hands the
  zip to Squirrel.Mac, which a Tauri app has not: Squirrel's framework, Tauri's updater plugin, or
  an own bundle swap.
- **The legacy profile folder move never happens** in the Electron launcher (asking Electron for
  the userData path creates the folder, so main/legacy_user_data.ts always finds the new one
  there). Ported as it is.
- **The profile's web storage** is carried over at the first start (package 24). Two things to
  decide (`app/PORT_NOTES.md`, open decisions 14 and 15): after an old file:// profile was moved,
  `rendererStorageMoved` is set as the Electron launcher sets it, so going back to that Electron
  launcher shows empty page storage (the entries are in WebView2 only); the other choice is a
  marker of the Tauri launcher's own, with Settings differing. And whether the extra log line at
  the first start stays.

## Before and at the switch (owner's requirements, 2026-12-15)

The port stays on this branch; main and every other piece of work keep using the Electron launcher
until the owner decides to switch.

- **The point of the switch is a lighter, faster launcher** (start time, RAM, smoothness), not
  sameness alone: measure both launchers as shipped before deciding. First numbers (this PC, both
  packaged, staging profile on the Play page, 2026-12-15, one run each so far): page settled 0.8 s
  after start against 2.8 s; launcher processes' private memory about 165 MB after 45-105 s against
  about 320 MB; installer 43 MB against 105 MB, installed 158 MB against 387 MB (87 MB of each is
  Dolphin). The first close (WM_CLOSE) of the Tauri launcher was once ignored and the second
  closed it in 215 ms: most likely a close delayed, not lost, while the main thread waited on
  main.log's synchronous write during a disk stall (`crates/platform/src/log/file.rs`; 5 of 6
  later runs closed at once, the sixth after a 69 s stretch with no log line from any thread;
  scripts in `E:\brawl-online-testing\tauri-release\ci\wmclose`). A log writer thread of its own
  would take the disk off every thread that logs: left for the optimizing work. The page engine
  is the system's on every platform (WebView2, WKWebView, WebKitGTK; no CEF). On Linux without a
  GPU it may use (VMs, WSL) WebKitGTK paints with Skia's CPU path: the Settings page scrolls at
  about 47 fps there against Electron's 60 (13.5 with WebKit's defaults), the page's box-shadows
  and drop-shadow filters being the cost; real GPUs not measured.
- **CI builds every package the Electron launcher ships**: Windows x64 (NSIS), Linux x64 and arm64
  (AppImage, Steam wrapper), macOS arm64 (DMG and zip, Developer ID signed and notarized), with
  the same feeds. Run it first as a dry run that builds, signs and submits to Apple's notary but
  publishes nothing, on this branch, before any release depends on it.
  Status 2026-12-15: `client.yml` on this branch packages the Tauri launcher in every job
  (`packaging/win/package.mjs`, `packaging/linux/package.mjs`, `packaging/mac/package.sh`, checked
  by `.github/scripts/check-package-tauri.sh`), and any run on a ref other than main is a dry run
  (no publish job, no sarahvps2 job, artifacts `<name>-dry-run` kept 7 days; it uses up a run
  number, so the next release skips one version). Only pushes to main start the workflow, so the
  dry run is started by hand once the branch is on GitHub:
  `gh workflow run client.yml --ref tauri-launcher`. Never run on a GitHub runner yet: the
  Windows signing of the Tauri folder, cold cargo times and caches, Linux packaging on the x64
  image and the real Developer ID + notarization are unproved until that run.
- **Taking over from the installed launcher** (each tested with a local feed, 2026-12-15):
  Windows, the same NSIS installer and feed (`packaging/win/RELEASE_TESTS.md`: the five checks on
  a second PC, not yet done); macOS, the Electron launcher's Squirrel.Mac installs the Tauri zip
  and restarts into it, and the Tauri launcher updates itself (`crates/main` update engine, macOS
  install step); Linux, the Electron AppImage replaces itself with the Tauri one and the Tauri one
  updates itself (the AppImage uses the system's WebKitGTK 4.1 when present, else its bundled copy;
  glibc 2.39: Ubuntu 24.04+, Debian 13, Fedora 40+, current SteamOS/Arch). Details: `UNIX_BUILD.md`
  "macOS, round four" and "Linux, round four", `packaging/{mac,linux}/README.md`. Not yet tried:
  Steam Deck, real Linux GPUs, Wayland/KDE desktops, and what needs a person at the screen (drag
  out, the hand-over window, dialogs, notifications) on macOS and Linux.
- **At the switch, every trace of the Electron launcher goes**: its main process and the sidecar,
  electron-builder's config and CI steps, Electron-named stand-ins, and the docs and notes that
  describe the launcher by comparison with Electron (this file and the `PORT_NOTES.md` files
  included, rewritten or removed). Afterwards the repo describes one launcher, as if there had
  never been another.

## Work packages

"Windows" in a status means the crate was written and proved on Windows. `UNIX_BUILD.md` has what
each crate does on macOS (arm64) and Linux (arm64, Docker). In the third round (2026-12-14)
every crate and the app compiled on both and no test failed: 2,073 passed on macOS and 2,075 on
Linux, one ignored on each (round two: 18 failed on each). Where the original itself answers by
platform (path separators, D3D against Vulkan, a crash code, the quoted program, listing order,
error codes, case-sensitive names) the golden scripts were run on each system and the tests read
that system's file (`*.darwin.json`, `*.linux.json`). The app started once on the Mac and its
page loaded; on Linux it was built and unit-tested only. What the app still lacks to run there as
on Windows is listed in `UNIX_BUILD.md` (fifteen items: web view settings, per-profile web
storage, drag and drop, the hand-over window, dialogs and downloads, notifications, system
values, links and file types, single instance, packaging and updates, the Keychain and Secret
Service never run); the first of them waits for the owner's choice of page engine (open
questions). Also left there: `ppo-brawlback`'s endpoints golden runs only its start on arm64
Linux (no package for it), and two golden tests pass only in the time zone the golden files
were made in (America/New_York): `ppo-dolphin-base`'s date parse and `ppo-dolphin-install`'s FAT
card bytes; they are to set the zone themselves.

Windows, 2026-12-14, the whole workspace one package at a time on an idle PC: 2,171 tests
passed, none failed, 5 ignored. Six of them (in `ppo-brawlback`: three sign-in listener tests,
the manager golden, the stand-in server's own test, the WebSocket golden) failed in some runs
and passed when run again: each waits for a TCP connection to 127.0.0.1 (plain Python then: 2 of 40 new listeners timed
out after 21 s, one took 2 s; minutes later 0 of 750). Measured later the same day, these are
stretches in which no connection of this computer to itself gets through, for minutes (22:26:51
to 22:34:21 every connect given 0.5 s failed, to 127.0.0.1, ::1, 127.0.0.2 and the PC's own
address, to a listener open for an hour as to one just opened), while named pipes kept working.
Since then the stand-in servers of `ppo-accounts` (except for its wire, endpoints and payload goldens),
`ppo-dolphin-games`' pack tests and `ppo-dolphin-install`'s ported pplus_release tests listen on a
named pipe on Windows (as `ppo-social`'s and `ppo-spectate`'s already did); the tests whose code
under test can only reach TCP (`ppo-brawlback`'s, `ppo-main`'s network and live update engine
tests, `ppo-dolphin`'s launch golden, `ppo-accounts`' wire, endpoints and payload goldens, the
app's update feed test) run a failed case again only when `ppo_common::testing::loopback`'s
watcher saw a connection not get through while it ran. Off Windows they stay on TCP.

Windows, 2026-12-15, after the last packages (the 300 s request limits, the tests off TCP
loopback, the odd payloads' leftovers, the request order of the start's two account requests,
1xx and 205 answers, and the seven differences a last run of both launchers through the real
flows found): the whole workspace again, one package at a time: 2,186 tests passed, none
failed, 6 ignored. Twenty-two packages passed in the first run; `ppo-brawlback` (16 manager
tests) and `ppo-http` (the Electron HTTP/2 golden) ran into a stretch of more than ten minutes
in which no connection to 127.0.0.1 got through, and passed whole when run again alone (160
with no case run again; 13). A likely source of these stretches, found the same day and not
removed (the processes are another session's): an old staging instance of 2026-11-25
(`run\staging-emissary` in the main checkout: `accounts.exe` and `mm.exe`) whose database is
gone; both have tried to connect to its closed port, 127.0.0.1:54839, every three seconds
since, and a loop of connects to a closed port is one of the two things measured to start a
stretch.

| # | Package | TypeScript | Crate | Status |
|---|---------|------------|-------|--------|
| 0 | Foundation: shell, bridge, sidecar, ipc, core, parity tools | - | `app`, `ppo-ipc`, `ppo-core` | done |
| 1 | common + utils | `common/`, `utils/` (main side) | `ppo-common` | ported (Windows) |
| 2 | brawl_assets | `brawl_assets/` | `ppo-brawl-assets` | ported (Windows) |
| 3 | database | `database/` | `ppo-database` | ported (Windows) |
| 4 | dolphin base | `dolphin/types.ts`, `config/`, leaf files | `ppo-dolphin-base` | ported (Windows) |
| 5 | platform | start of `main/main.ts`, electron-log, url scheme, bootstrap | `ppo-platform` | ported (Windows; macOS/Linux system code never built) |
| 6 | the window | window, web view behaviour, menus, dialogs, drag and drop | `app`, `src/tauri/bridge` | done (Windows; macOS/Linux never built) |
| 7 | social | `social/`, `social/discord/` | `ppo-social` | ported (Windows) |
| 8 | replays 1: the files | `replays/` format, stats, highlights | `ppo-replays` | ported (Windows) |
| 9 | settings | `settings/` | `ppo-settings` | ported (Windows) |
| 10 | accounts | `accounts/` | `ppo-accounts` | ported (Windows; macOS/Linux keyring code never built) |
| 11 | game_assets | `game_assets/` | `ppo-game-assets` | ported (Windows) |
| 12 | replays 2: the list | provider, indexing pool, folder services, endpoints | `ppo-replays` | ported (Windows) |
| 13 | spectate | `spectate/` | `ppo-spectate` | ported (Windows) |
| 14 | dolphin install | `dolphin/install/`, `brawlback/remote_zip.ts` | `ppo-dolphin-install` | ported (Windows; the development tool `pplus_builds_cli.ts` is not ported) |
| 15 | dolphin mods: the files | `dolphin/mods/` except the manager | `ppo-dolphin-mods` | ported (Windows) |
| 15b | dolphin mods: the manager | `mods_manager.ts`, `setup.ts`, `ipc.ts` | `ppo-dolphin-mods` | ported (Windows) |
| 16 | games, Project Punch | `dolphin/games/`, `dolphin/project_punch/` | `ppo-dolphin-games`, `ppo-project-punch` | ported (Windows; progress states between a step's first and last, clock values and the FAT images' bytes are not compared: they differ between two runs of the original) |
| 17 | emissary | `dolphin/emissary/` | `ppo-emissary` | ported (Windows; the probe, extract and engine child processes are tested with doubles only) |
| 18 | brawlback | `dolphin/brawlback/` (without `remote_zip`) | `ppo-brawlback`, `ppo-brawlback-inflate64` | ported (Windows; the whole set-up with a real release zip is proved by the manager's golden run, not the endpoints'; `brawlback.e2e.test.ts`, which needs Brawlback's real release and two Dolphins, is not ported) |
| 19 | dolphin core A | `instance.ts`; the manager's state, closing, paths, moving folders, bundled Dolphin, settings | `ppo-dolphin` | ported (Windows; not proved by a golden run: three move refusals that need something else running, a replays move that fails half-way, `importConfig`, `installDolphin` with Project+ or a disc image, EmissaryRecomp's closing branches) |
| 19b | dolphin core B | the manager's launching (playback, render, netplay, Emissary, mods, Project Punch, plus-family), Project+ files, saves, releases, cards | `ppo-dolphin` | ported (Windows). Proved by golden steps: an Other Games game offline, Project Punch without a disc, mods of Project+ refused, the search list, Remove on Project+, the refusals. NOT yet proved by a golden run, because they need Project+'s files in place: Play, a replay with a disc set, the render Dolphin, EmissaryRecomp's launch and close paths, `_repairBundledDolphin` (planned with 19c, with a made-up installed Project+) |
| 19c | dolphin core C | the card migration, the snapshot makers' methods, `setup.ts` + `ipc.ts`, the traits other crates wait for | `ppo-dolphin` | ported (Windows; the endpoints golden runs the real setup.ts through 50 payloads but leaves out the channels that would download Project+; the snapshot makers running a game are not proved) |
| 19d | dolphin core D | golden steps for the launch paths with a made-up installed Project+, the endpoints left out, needs in other crates | `ppo-dolphin` | done (Windows): a launch golden of 32 steps (Play with and without a disc and its closes, a crash code above 2^31, replays queued and played anyway, renders, EmissaryRecomp's fallbacks, the refusals, the bundled Dolphin's repair) and an endpoints golden of 64 steps, all as the original's. Not proved by a golden: a Project+ build other than the launcher's and a supported P+ mod (they need real fingerprints in the card), EmissaryRecomp starting and its close branches, a playback without a commandId (the real runs of 22c cover these in part) |
| 19e | dolphin crates: findings | what the real games found (two key orders, a log line's place at quit, the program path's quotes in a command line, `DolphinError`'s name) and the listed deviations of `ppo-dolphin-base` and `ppo-dolphin` | `ppo-dolphin-base`, `ppo-dolphin` | done (Windows) as far as it can be: Dolphin and its tools are started through `node_spawn`; key orders, the log line's place and `DolphinError`'s name are the original's; any `dolphinType` is carried; file-call failures have Node's text and code (a 21-call golden); `queue_of` (111 codes), a status file of any shape, `file:` URLs (94), the play-key parse text, a render with no first name, `mp4_concat`'s limit, `DiskSpaceError`'s name in settings and game assets: each with a golden case seen failing before. Shown not to be differences: the `commandId` copy, the texture warnings, `pplus_release_version` (it cannot fail in a running launcher). Left: listed under the two crates' deviations |
| 20 | main services | ISO check, network diagnostics, logs archive, GPU events, hang watch, updater's rules, `main/setup.ts` | `ppo-main` | ported (Windows) |
| 21 | life of the app | single instance, links (`takeBrawlLinks`), opened files, quitting, what `main.ts` starts | `app` | done (Windows; the table and what each crate registers at the switch-over are in `app/PORT_NOTES.md` section 7) |
| 22a | switch-over: host services | what the crates' setups need in place of Electron (shell, safeStorage, dialogs, the hand-over window, message boxes, pictures, system values) | `app` (`src/host/`) | done (Windows; compared window by window with Electron 34; not run against Electron: `openExternal`, a save-dialog pick, `showItemInFolder`, the toast; differs: a search picture's PNG bytes, GPU info in system.txt) |
| 22b | switch-over: wiring | every crate's `setup` called from the app in `install_modules.ts`' order, `PPO_BACKEND=rust` with no sidecar, probes and screenshots per module against the Electron launcher | `app` | done (Windows): with `PPO_BACKEND=rust` the launcher starts with no sidecar and every endpoint the page calls is answered in Rust; probes of settings, accounts (signed out and in on staging), replays, the Dolphin manager's queries, mods, games, main give the same answers as the Electron launcher but for two error texts of payloads the page never sends; 22 page and dialog screenshots differ by the engine's rounding only; main.log has the same lines (`app/PORT_NOTES.md`, "Switch-over (22b)"). `mixed` is still the default and the sidecar is still there |
| 22c | switch-over: real games | every flow that starts a game, a Dolphin, an install or a render, run in both launchers against staging and compared (command lines, files, events, logs) | `app` | done (Windows; `app/PORT_NOTES.md`, "Real games (22c)", with how to repeat it). The same in the Tauri launcher on Rust and the Electron launcher: the Project+ install (file for file), Configure, a replay and highlights played, a render and its cancel, Play offline, Unranked matches on staging between the two launchers (each way round; a three-game soak, no desync), rooms hosted by each and joined by the other, the live games list, an Other Games game installed and played, EmissaryRecomp installed and played, Brawlback against the stand-in server, quit with a game open, a second start with a replay and with a link. Differences found: two key orders, one log line's place and the program path's quotes (package 19e); an error's text when a server stalls (being settled in `ppo-http`). Not run: Project Punch's install (its feed is fixed to GitHub), the bug report (its handler also asks public STUN servers and the router), network diagnostics, File > Open's dialog, an app update (package 23) |
| 22d | switch-over: the end | `rust` the default backend of the unpackaged build, electron-log's ipc transport connected, the app's own listed differences, the second start's end; the sidecar stays in the tree as a comparison tool until the owner has looked | `app` | done (Windows): with no `PPO_BACKEND` the launcher runs on Rust with no sidecar (`node` and `mixed` still start it, as comparison tools); electron-log's ipc transport is connected; menu keys the page stops, permissions, the window's position and size values, the game-asset fetch's `Response.type`, the names on `window`, showing at first paint and the save dialog of a download are Electron's, each compared; a second start logs the original's lines in its order and ends where Electron's does (the database's driver is never started, the log is flushed); the final probes give the same answers and three screenshots differ by at most 6 of 255. Since the end-to-end run of 2026-12-15 (`app/PORT_NOTES.md`, "Closing (22d)" sections 6 and 7): a second start on a profile with an ISO and a Dolphin stops where Electron's does, WebView2's processes end before the launcher's, its component updater no longer calls Microsoft, an endpoint's rejected object is logged as Electron logs it. Left for the owner: the differences that cannot be taken away (deviations, "The app"), then deleting the sidecar |
| 23 | packaging | installers, file association, update feed, CI, staging builds | `app`, `packaging/win` | Windows: done as far as this PC allows (`app/PORT_NOTES.md`, "Packaging (23)"): `npm run tauri:package:win` makes electron-builder's own NSIS installer from the unchanged `electron-builder.json` around a folder with the Tauri program (`--prepackaged`), plus a WebView2 step; unpacked next to the released Electron installer, the install script differs by that step only and the uninstaller's not at all; the packaged program runs on Rust alone; the ported update engine finds, downloads and verifies it from a local feed and refuses it unsigned when a publisher is named. Not done: signing and the CI job (a draft is in the notes), and everything that needs a real install on another machine (over an Electron install, the Electron launcher updating itself into it, uninstall, a PC without WebView2). macOS and Linux: nothing |
| 24 | carrying a profile over | web storage, stored sessions (Electron safeStorage) | `app` | done (Windows: the page's localStorage is read from the Electron profile's LevelDB at the first start, and an old file:// profile's as `app_scheme.ts` does; sessions are read by `ppo-accounts`; KWallet, macOS Keychain and Secret Service unverified) |
| 26 | update engine | what electron-updater does: feed check, download, signature, starting the installer | `ppo-main` (`update_engine`) | ported (Windows, compared with Electron 34 running electron-updater; Linux by golden only; macOS install not ported: open question) |
| 27 | requests byte for byte | one HTTP client in `ppo-common` that writes a request as Node's fetch (undici) or Electron's `net` writes it: header names' case and order, no header of the Rust client's own; every crate's requests through it; `ppo-main`'s helper copies moved to `ppo-common` | `ppo-http` (new crate, so that no shared crate is edited while others build against it), then every crate that makes requests | the client: done (Windows) for the three stacks in use, each byte for byte against the real stack by golden runs: Node's fetch and Node's http (188 cases), Electron's net over HTTP/1.1 (109) and HTTP/2 (131), a server that stalls (6: the 10 s connect timeout covers the TLS handshake, as undici's; and 14 more at once for 640 s: undici's 300 s header and body limits, 304 s on Windows, and its 600 s keep-alive cap, which Node's http and Electron's net do not have), the ports each stack refuses before connecting; a golden case is run again only when this PC's loopback held the connection up (the test says how often). The crates' switch: `ppo-common`'s `node_fetch` is this client, and with it `ppo-emissary`, `ppo-dolphin-games`, `ppo-project-punch`, `ppo-brawlback` (the warm-up try through Node's http), `ppo-dolphin-mods` and `ppo-dolphin-install`, whose goldens now compare each request's lines exactly. Then `ppo-social`, `ppo-accounts`, `ppo-spectate` (Node's fetch), `ppo-main`'s update engine and the game-art search (Electron's net) and `ppo-brawlback`'s WebSocket handshake (Node's http): no crate sends a request through reqwest or hyper any more. Before the switch social, spectate and the update engine sent header names lower-cased in another order (the update feed also an extra `accept` and no zstd); accounts and the handshake already matched. Left: `ppo-brawlback`'s `PageFetch` is still a trait of its own (structure only), and `ppo-spectate`'s endpoints golden records four headers lower-cased |
| 25 | one copy of each helper | the ported crates' private `js`, `node_path`, `node_fs`, date and JSON helpers moved into `ppo-common` | `ppo-common` and the ported crates | done for replays, dolphin_base, brawl_assets, social, settings; left: `ppo-main`'s copies, the four JSON writers, V8's sort past 64 items, `parseFloat`, `path.parse`, the type duplicates (`crates/common/PORT_NOTES.md`); the number writers of social, spectate, accounts and replays that only feed the page (the shared one is `ppo_common::js_number`); whether a sqlite REAL column read as a serde float is ever written to a file; `ppo-brawlback`'s tests reach their stand-in server over 127.0.0.1 (the WebSocket and the sign-in go through `ppo_http::node_http`, which has no socketPath) and run a failed case again only on `testing::loopback`'s word: a named pipe, as `ppo-social`'s, once `node_http` can take one; the golden tests that need the golden files' time zone; key order and undefined keys: every crate's tests compare what the page receives with key order and with the keys the original sends as undefined (`ppo_common::testing`); the passes found four real differences (a download-progress event's `phase`, a play answer's `skippedRelease`, a closed event's `replaced`, the ISO check's `path`) and every page-facing `Serialize` type was matched to a golden or read against the TypeScript; tests that failed at times are repaired (stand-in servers behind named pipes, the Project Punch install making the original's file calls in order, accounts' wire test closing its connections); left: `ppo-brawlback`'s auth tests still use 127.0.0.1 |
