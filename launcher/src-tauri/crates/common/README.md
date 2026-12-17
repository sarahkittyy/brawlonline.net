# ppo-common

What the launcher's crates share.

- Product names and hosts, game data and settings' value rules: `product`, `constants`, `test_mode`,
  `online_games`, `game_stages`, `game_special`, `stages`, `items`, `rulesets`, `profile`, `badges`,
  `input_delay`, `input_display`, `chat_key`, `clip_hotkey`, `quick_chat`, `pplus_releases`, `brawl_link`, ...
  Where the page has the same rules (launcher/src/common/*.ts), the two are kept in step; the golden files
  check every row of the tables.
- Files and downloads: `copy_file`, `move_tree`, `remove_tree`, `download`, `fetch_error`, `file_exists`,
  `is_subdirectory`, `write_file_atomic`, `fs_stat` (a path's metadata, `exists`, `is_dir`, `is_file`,
  `create_dir_all` and an open file's length that also answer on Windows drives that refuse std's handle
  query with os error 87; clippy.toml refuses std's and tokio's versions elsewhere).
- JavaScript's behaviour where the launcher's results depend on it (the page, the files in the profile and
  the servers read them): `js` (UTF-16 strings, `trim`, default sort, `String(n)`, `toFixed`,
  `Math.round`, timers), `js_sort` (V8's TimSort), `js_date`, `js_json` (`JSON.parse` / `JSON.stringify`
  as V8 does them), `js_value`, `js_number`, `js_payload` (an endpoint's payload of any shape), `js_regex`,
  `intl` (ICU 74's collation and NFKC through ICU4X 1.4), `lodash` (`set`, `merge`).
- Node's behaviour where the same holds (error codes and texts, requests, how programs are started):
  `node_error`, `node_fs`, `node_fetch`, `node_spawn`, `node_exec`, `node_path`, `node_os`, `node_net`,
  `node_zlib`; `node_probe` (with `node_probe/main.rs`) for the tests of starting programs.
- `testing`: JSON compared key order included, for every crate's tests; `testing::loopback` for tests
  that need TCP to this computer.

## Conventions

- A function with a default argument has two forms where both are used:
  `get_launcher_update_mode(platform)` and `get_launcher_update_mode_with(platform, mac_self_update)`.
- A computed constant is a `const` where Rust can write it (with a test that it is what its rule gives),
  otherwise a function of the same name (`default_service_urls()`, `app_version()`).
- The environment is passed as a lookup: `read_test_mode(&test_mode::process_env, packaged)`.
- An error is a `Result` whose error type has the message the page shows and converts to
  `ppo_ipc::IpcError` (`PreconditionError`, `TestModeError`).
- File system errors are `node_error::NodeError`: `code` is Node's (`ENOENT`, `EBUSY`, `EPERM`, by libuv's
  table of Win32 errors on Windows, the errno's name elsewhere) and `message` Node's text (`ENOENT: no such
  file or directory, stat 'C:\x'`). `NodeError::from_io(&io_error, "open", path)` makes one.
- `copy_file`: a progress callback is `FnMut(u64, u64) -> Result<(), E>`; its `Err` stops the copy and is
  what the call returns. `remove_tree_with` / `move_tree` take options; the `_using` forms take the delete,
  rename and copy, for tests.
- A setting that can hold anything (the settings file, Dolphin.ini, a payload) is taken as
  `&serde_json::Value`: `normalize_input_delay(&Value)`, `normalize_input_display(&Value)`,
  `clip_buttons_at(&[Value], time)`. What comes out is typed.
- A game is `game_stages::GameRef`: `Id("cobalt-1.35")`, `Absent` (Project+) or `Unknown` (a game the
  launcher does not know).
- A ruleset is a `serde_json::Value`: rulesets pass between the page and the server as they are, with keys
  the launcher may not know and in the order they came.
- A JavaScript error value whose `message`, `code` or `cause` the launcher reads is a
  `fetch_error::JsError`. It converts from `NodeError` and `ppo_http::HttpError` and to `IpcError`.
- `node_fetch::NodeFetch` is the process's one fetch (a thin form of `ppo_http::undici::Fetch`): requests
  written as undici writes them, the caller's header names in their case and order.
- `app_version()` reads `release/app/package.json` with `include_str!` at build time.

## Decided behaviours

- `test_mode`: `PPO_PPLUS_RELEASE`'s `size` is a double written as an integer; a size that reads as
  infinity (`1e999`) rejects the whole value.
- A Rust string cannot hold half of a surrogate pair: where `badges::parse_badges` cuts a label at 60
  UTF-16 units inside a pair, the label ends with U+FFFD (drawn as the same replacement glyph).
- `brawl_link::parse_brawl_link` reads the link with the `url` crate (the WHATWG URL Standard).
  `brawlonline:play` and `brawlonline:room/create?ruleset=...` (no `//`) are acted on like the links with
  `//`.
- `items::with_item` with a bit outside 0-63 changes nothing.
- `game_stages` and `game_special` know no game or word named after an object's own members
  ("constructor", "toString").
- `ruleset_for_server` keeps keys that are whole numbers where they were (no ruleset has such keys).
- `compare_pplus_releases` falls back to `intl::locale_compare` with the system's language; release names
  use only characters every language orders the same way.
- `download`: the progress callback cannot fail. The file is opened before the first piece is written, and
  failing to open it is the call's error. With `overwrite` and without `resume`, a failed download deletes
  the file that was there before; a 206 answer to a request without `Range` whose range starts at 0 is taken
  as a continuation and appended. `DownloadProgress::total` is `Number()` of the header (NaN, a fraction, a
  negative number or infinity as written); `total_bytes` is the whole number.
- `node_fetch` is ppo-http's undici: its TLS ClientHello and TLS error texts are rustls', and only a name's
  first address is tried. `NODE_EXTRA_CA_CERTS` is not read.
- `node_fs::rm_recursive_force` deletes a folder's children one after the other: after a failure the error
  is the first in folder order. `node_fs::cp_recursive` does not walk up the destination's parents to see
  whether one is the source through a link, and does not copy a Windows folder's read-only attribute.
- `copy_file::force_clone` is ioctl FICLONE on Linux and clonefile on macOS; on Windows it always fails with
  ENOSYS and the chunked copy runs. A progress report that fails right after a successful clone is taken as
  a failed clone, and the file is copied again in chunks. The next chunk is read while the current one is
  written; a chunk's report comes after both. `hash_file_with_progress` knows "md5", "sha1" and "sha256";
  another name fails with "Digest method not supported".
- `move_tree` with `tries: 0` fails with the TypeError of reading the missing error's `message`.
- `node_spawn` (Windows) starts programs as libuv 1.46 does: the command line, the environment block in its
  order (without the names Windows hides, `=C:` and the like), the working folder, the start-up flags, the C
  runtime's descriptor table, the standard handles, the job. On macOS and Linux it is tokio's spawn, with
  `setsid()` for a detached child. The launcher's environment gets `ORIGINAL_XDG_CURRENT_DESKTOP`
  (`node_spawn::electron_env_additions`), which every program it starts has always seen. A child's output
  decoded piece by piece differs from a whole decode only where a piece ends inside a multi-byte character.
- `js_json::parse` recurses: a text of some ten thousand brackets would overflow the stack.

## Checked against Node 20.19 (Windows 11)

- `intl`: `localeCompare` and `normalize("NFKC")` with ICU4X 1.4, which has ICU 74's data (CLDR 44.1, Unicode
  15.1). Unicode 16 gave the outlined Latin capitals (U+1CCD6..U+1CCF9) compatibility forms, which Node 20
  does not normalize; rulesets.json has three such codes.
- `node_fetch`: the headers undici adds, its redirect limit and the statuses without a body, recorded from
  real requests (tests/golden/node_fetch.json); a failed name lookup's error (`getaddrinfo ENOTFOUND
  no-such-host.invalid`), a text that is no URL and a scheme fetch does not speak.
- File system errors: stat/open/rename of a missing path, rmdir of a folder with files, unlink of a folder,
  rm of a tree with a read-only file, rm / rename / unlink / open of a file another program holds without
  sharing, `copyFile(..., COPYFILE_FICLONE_FORCE)`, and `cp` onto an existing file, of a missing source, of
  a folder onto a file and into itself: the unit tests recreate them and assert the same codes and texts.
- Starting programs: `tests/node_exec.rs` starts the stand-in program (`node_probe/main.rs`, built as
  `ppo-node-probe`; it uses no crate so that any crate's tests can build it as a `[[bin]]` of their own) 35
  ways and compares what it saw with tests/golden/node_exec.json, key order included: the raw command line,
  the environment block, the working folder, the start-up flags and window state, the descriptor table, the
  standard handles, the console, the job (flags 0x3C00), a missing program or working folder (ENOENT,
  emitted), a batch file (EINVAL, thrown), `kill()`, and execFile's output, exit codes, `maxBuffer` cuts (in
  UTF-16 units of the decoded text), timeouts and AbortSignal. Off Windows nothing is compared.

## Tests that connect to this computer over TCP

On some PCs connections of the computer to itself stop getting through in stretches (to 127.0.0.1, ::1
and the PC's own address alike), started by a few thousand connections in a few seconds and lasting 20 to
25 s or longer while the churn goes on. A test's stand-in server is best behind a named pipe (ppo-http's
`socketPath`). Where the code under test must connect over TCP, `testing::loopback` runs a watcher in the
test process (a connect to its own listener every 200 ms), and `again_when_held_up` /
`checked_again_when_held_up` / `again_when_held_up_blocking` run a failed case again only if the watcher
saw a connection not get through while it ran, once connections have got through for 30 s, at most 3
times; each run again is printed on stderr with the failure it follows. A case that fails while
connections get through fails at once.
