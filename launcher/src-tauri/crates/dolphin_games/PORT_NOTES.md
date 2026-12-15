# ppo-dolphin-games: port notes

The port of `launcher/src/dolphin/games/` (built-in games: the catalog, packs, card lists, installs,
endpoints). One Rust module per TypeScript file, with its name. Kept current with every commit.

## Order

1. `types`, `catalog`, `pack`, `card_files` (+ `card_files_testing`) with their tests.
2. `games` (the `Games` store) with games.test.ts's install cases.
3. `ipc`, `setup` and the endpoints' golden file.

Files that are not the TypeScript's: `error.rs` (GamesError, GamesCancelled, PackError and what
comes from below, with `String(err)`), `abort.rs` (AbortController with its reason), `file.rs`
(fs/promises file handles on blocking threads).

`api.ts` is the page's half: not ported. `games.store.e2e.test.ts` needs a published store and
downloads gigabytes; it is skipped in the normal run (no env) and not ported.

## Ported

| TypeScript | Rust | Tests ported / total | Golden cases |
| --- | --- | --- | --- |
| `types.ts` | `src/types.rs` | (no tests) | - |
| `catalog.ts` | `src/catalog.rs` | 11 / 11 ("the catalog" of games.test.ts) | `tests/golden/catalog.json.gz`: 6,226 texts (the published catalog of 2026-12-14 from 7 bases, every field of a game of each kind made wrong 18 to 23 ways, ids, names, discs, launcher names, 50 addresses, duplicates, `ahead` blocks, top levels and non-JSON, huge lists, saves, card codes, icons, home, 300 random damages) through all three parsers, and `catalogGameName` |
| `pack.ts` | `src/pack.rs` | 4 / 4 (pack.test.ts) + 7 / 7 ("a card from a pack" of games.test.ts) | `tests/golden/cards.json.gz`: `parseIndex` + `plainCardIndex` of 25 index files (6 cards, 18 damaged), `planRuns` 48 lists, `assembleCard` 24 runs (new, parts, updates, kept, cut, longer, copies from cards here, plain card file, damaged and short packs, short and refused answers, aborts) with progress, ranges and card bytes; `httpRangeFetch` only by pack.test.ts (`tests/pack.rs`: its server on Windows behind a named pipe, reached by the crate's `NodeFetch` steps on an undici with `socketPath`, as connections of this PC to itself stop getting through for minutes at a time; elsewhere on 127.0.0.1) |
| `card_files.ts` | `src/card_files.rs` | 8 / 8, each on FAT16 and FAT32 (16 runs) | `tests/golden/cards.json.gz`: `parseCardFiles` + `listDownloadBytes` of 34 lists (FAT16/FAT32, 24 damaged), `filePieceRuns` 40, `localPieces` 8, `assembleFromFiles` 28 runs |
| `card_files_testing.ts` | `src/card_files_testing.rs` | (helper) | - |
| `games.ts` | `src/games.rs` | 29 / 29 (games.test.ts: "the games on this computer" 13 in `tests/games_local.rs`; "a game from its makers' download" 7, "a game from its makers' card file" 3, "a game listed by its files" 6 in `tests/games_sources.rs`) | `tests/golden/games.json.gz`: 95 steps on one scratch folder through a fetch stand-in (fixed clock): installs from a pack list (with save), chunks in parts, a makers' zip, a card-only game, a makers' card file, an update over the release before, two installs at once, a cancel mid-download and the try after it, a launcher of the wrong sha, too little disk space, the catalog down, older releases for replays (reasons "replay", "download", another text and none, unknown releases), stray, damaged, `null` and partial folders beside the games and the releases, `installed`/`state`/`busy`/`releases`/`onDisk`/`newestRelease`, `fetchSaves`, `remove`/`removeRelease`, `adoptOwnCopies` with the player's own copies and cards; answers or errors, states sent, games told, log lines, requests and the tree on disk after each step |
| `ipc.ts` | `src/ipc.rs` | (channel names) | - |
| `setup.ts` | `src/setup.rs` | no TS tests; `tests/endpoints.rs` (every channel, the start, the event, the stand-ins' calls) | `tests/golden/endpoints.json.gz`: the real setup.ts with Electron, the two managers and `fetch` stood in for, 101 steps and 5 setups: every channel (`refresh` true, false and absent; installs refused while a room or a mod plays the game; installs, an update, unknown and bad ids; older releases with `reason` absent, "download", null, other texts, a number, an object, "", 0, true, an array; a kept release whose installed.json is null; `openPath` answering "" and an error; removals while the mods manager fails), both hooks given the managers, the start at `whenReady` (and its failure), a move of the game files' folder, the catalog down, test mode with `PPO_GAMES_CATALOG` and the cases where it does not apply; answers as the bridge sends them or the rejection's text, events, calls of the managers (arguments as the bridge would carry them), URLs fetched, folders opened, log lines and the tree on disk |
| `setup.ts` with payloads of any shape | `src/payload.rs`, `src/setup.rs` | none in the original | `tests/golden/payload.json` (`tests/golden_payload.rs`, a binary of its own: it collects the log and sets TZ): 241 steps, every one of the 8 channels given no payload, null, a number, a text, a list, a boolean, a BigInt, a Date, `{}`, an extra field and an extra BigInt, then each field (`refresh`, `id`, `release`, `reason`) missing, null, numbers, NaN, texts, booleans, lists, objects, a BigInt or a Date, with the catalog down and no game on disk: answers as the bridge sends them or the rejection's text, events, calls of the managers, URLs fetched, folders opened and log lines. Then (steps 241 on) tools/golden/payload_cases.ts' kinds its lists lack, for every channel: the whole payload NaN, 0n, a Map, a RegExp, the wrapper objects and an object that contains itself, each field undefined, 0, 0n and those odd ones: 386 steps, all compared (one differed before: an install id that contains itself is listed in `queued` one level deeper than the payload had it, so its cycle's ref moves by one). Made on Windows: payload.darwin.json and payload.linux.json still have the first 241 steps only |

File deletes, renames and copies are libuv's (ppo-common's `node_fs`): `rm` (with force, and recursive) is
`node_fs::rm`, the staging folder's and the card's renames `node_fs::rename` (MoveFileExW: EPERM on a held or
read-only target, where Rust's POSIX rename replaced it; "could not be replaced ... Close the game" is then the
original's), the own copy's card copy `node_fs::copy_file`. Rust's delete freed at once the name of a file another
program holds open shared for delete, where libuv leaves it pending: `tests/games_local.rs`'s
`does_not_remove_a_game_whose_card_another_program_holds_open` (not in the original's tests) failed with it.

## Needs from others

- `ppo_common::js_json::parse` recurses: a catalog of some thousands of nested brackets (V8 reads
  it) overflows the stack. The catalog golden runs on a 256 MiB stack until ppo-common's parser
  does not recurse.

- `CardCodeset` (mods/types.ts) is defined here (`types::CardCodeset`, same two fields): the mods
  manager imports this crate's `InstalledGame`, so this crate cannot depend on ppo-dolphin-mods.
  `games::CatalogNewest` (mods/online_release.ts) likewise.
- `setup::GamesDolphin` (the Dolphin manager): `netplayFolder()`, `runningCatalogId()`,
  `gameReleases = hook` (`set_game_releases`), `await startCardMigration()`.
- `setup::GamesMods` (the mods manager): `setCatalogGames(list, removed)`,
  `playerCardsOf({ cardRoot, launcherSha256 })`, `runningCatalogId()`, `catalogNewest = hook`
  (`set_catalog_newest`).
- The `gameReleases` hook answers `GamesResult<Vec<KeptRelease>>` (the original's `releases()`
  throws a TypeError for a release folder whose installed.json is `null`); `KeptRelease.reason`
  and `.at` are JSON values (whatever installed.json holds). The Dolphin manager's
  `GameReleasesFn` maps the error to its own.
- The app calls `GamesHandle::when_ready()` (the handle `setup` returns) once it is ready, as
  setup.ts's `app.whenReady().then(...)`: the card migration, the games told to the mods manager,
  the saves. Until then none of it runs.
- `GamesSetup::open_path`: Electron's `shell.openPath(path)` ("" or the error text).
- `GamesSetup::env` / `is_packaged`: `process.env` and `app.isPackaged` for `readTestMode` and
  `PPO_GAMES_CATALOG`.

## How other crates use this

- `types::InstalledGame` (the mods manager's `setCatalogGames`), `KeptRelease`, `CatalogGame`.
- Byte counts are `u64`; progress numbers are `f64` (JavaScript's arithmetic, kept for >2^53 sums).
- Requests (package 27): the catalog goes through `ppo_common::node_fetch` with `cache: "no-store"` itself
  (`games::NoStoreFetch`: undici writes `pragma` and `cache-control` after `user-agent`; a stand-in fetch is
  still handed the two headers), the pack ranges through `ppo_dolphin_install::fetch::NodeFetch` (`Range`,
  then `User-Agent`, as given): both ppo-http's undici, byte for byte as Node's fetch.
- `pack::RangeFetch` is `Arc<dyn Fn(url, first, last, Option<Signal>) -> BoxFuture<GamesResult<Vec<u8>>>>`.

## Timing the goldens leave out

- A state sent (`onChange`) takes the job, the error and the installed.json of a game being
  installed as they are when its disk reads end, while the download goes on: which progress a
  state shows is timing, and two runs of games.golden.ts differ there. games.rs checks the number
  of states sent, the rest of each (the queue too: which ids wait is not timing), and the last
  state of each step whole.
- setup.ts's store has the computer's clock: progress reaches the page at most every 200 ms, so
  how many states a download sends is timing too, and the times in installed.json, `at` and the
  log's seconds are the clock's. endpoints.rs checks each kind of state sent and the last one
  whole, with times written "<time>" and seconds "N s".

## Looks wrong in the original

- `parseCatalog` orders games by the raw `id` of `games`' entries but keys them by the trimmed id:
  an entry whose id has spaces around it goes after the others. Ported as it is.

## Deviations

- The endpoints take the page's value as it is (src/payload.rs): the destructuring's TypeError for
  no payload, `runningCatalogId() === id` (a null id is "Close the game first." while nothing
  runs), the id's test of its text (`/^[a-z0-9][a-z0-9-]*$/.test(5)` passes) before `path.join`
  refuses one that is no text (ERR_INVALID_ARG_TYPE), `removeRelease`'s read of null's `release`
  for an undefined id while no download runs, a release that is no text found in no folder, and
  utils/ipc.ts's hash failing for a BigInt after the answer. The handlers take the bridge's value
  (`Registry::handle_wire`), so a null payload is null as in the original ("of 'object null' as it
  is null."; the eight null steps are compared with the original's own, six differed before). What
  still differs: an id or release that is no text goes
  to the games manager as its text (its queue keeps the page's value, below); a Date's text names
  its zone by the IANA name.

- `catalogGameName(id, name)` is `SHOWN_NAMES[id] ?? name` on a plain object: for an id that is a
  property of `Object.prototype` the original answers that property. The only one a catalog game
  can have (`/^[a-z0-9][a-z0-9-]*$/`) is `constructor`, whose name becomes the function `Object`
  (JSON drops it; Electron cannot send the state to the page). The port answers the catalog's name.
  An outsider can tell only from a catalog that publishes a game with the id `constructor`.

- One download at a time: the original chains each install on a promise; here a fair tokio mutex
  is taken in the order asked. An outsider cannot tell: the same order and queue are shown (the
  games golden's two installs at once).
- `install`'s first state event (`Games::install_as`). In games.ts, `install` pushes the id, runs
  `void this.emit()` up to its first wait, and takes the id out of the queue in `go`, a microtask
  chained on `this.running`. `state()`'s first wait is `readCatalog`: with a fresh catalog it is
  one microtask, queued before `go`, so with a fresh catalog of no games (the catalog down: an
  empty list kept a minute) the state is made before the splice and lists the id; with games, the
  first `record` reads a file and `go` splices first. The port polls the emit once: when it is
  made in that poll the state lists the id, as there; otherwise the id is taken out before the
  emit goes on. When the turn is free it is taken at once, then the task yields once before the
  splice, as `go` waits for the microtasks of the calls made beside it (`Promise.all` of two
  installs: the second id is queued before the first emit's state is made). The queue keeps the
  value the page sent (`queued` is a list of wire values: 5, true, [], NaN, a BigInt or a Date as
  the bridge tags them), with `new Set`'s SameValueZero for the list shown, `indexOf`'s `===` for
  the splice (NaN is never found and `splice(-1, 1)` takes the last; an array or object only as
  itself) and `q !== this.job?.id` (undefined is left out while no download runs). payload.json's
  17 `games_install` steps with an id are compared (they were left out before this); the games
  and endpoints goldens compare `queued` in every state. The emit's state is made on another
  task after its first wait, so which disk reads end first is still timing (as in the original).
- The log line of a save whose deflated bytes are damaged says "unexpected end of file" for every
  damage, where Node names the damage ("invalid block type", ...). Only main.log can tell.
- `rm(path, { force: true })` of a folder (an old launcher file that is a folder) answers a
  SystemError with Node's EISDIR text; Node's error also carries `code`/`errno`/`syscall`, which
  nothing here reads. An outsider cannot tell.
- `readTestMode` throws on a malformed test switch (`PPO_HARNESS_PORT=x` with test mode on), which
  makes the original's `setupGamesIpc` throw; the port takes test mode as off. Only a developer's
  environment can tell.

- `card_files_testing` deflates with flate2, so its lists and packs are not Node's bytes (test
  helper only; what they hold is the same).

- (2026-12-14) `payload::string_of` and `received` of a RegExp, a wrapper object or a cycle's place are ppo-common's
  (`js_payload`); the payload golden now gives every field payload_cases.ts' `ODD_KINDS` (above).
