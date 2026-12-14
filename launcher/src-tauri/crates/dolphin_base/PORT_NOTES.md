# ppo-dolphin-base: port notes

The port of `launcher/src/dolphin/types.ts`, `dolphin/config/` and the leaf
files directly in `launcher/src/dolphin/` (the ones that stand on `common/`,
`utils/`, Node built-ins and each other). The rest of `dolphin/` (`manager.ts`,
`instance.ts`, `setup.ts`, `ipc.ts`, `api.ts`, `install/`, `mods/`, ...) is the
dolphin core package's.

This file is kept current with every commit of the crate.

## Ported

| TypeScript | Rust | Tests ported / total | Golden cases |
| --- | --- | --- | --- |
| `dolphin/config/ini_file.ts` | `src/config/ini_file.rs` | 13 / 13 (`ini_file.test.ts`; the LF and CRLF halves of one `it.each` are two tests) | `ini_file.json`: 152 INI texts, each loaded, saved, reloaded and put through 7 lists of edits; one file of bytes that are not UTF-8; 240 lines for `splitInterleavedLine` |
| `dolphin/config/config.ts` | `src/config/config.rs` | 15 / 15 (`config.test.ts`) | `config.json`: 95 files, 2-5 writes each (`setOnlineSettings`, `addGamePath`, `setDefaultIso`, `setChatKey`), the file after each write, `getOnlineSettings` and `getChatKey` of the result |
| `dolphin/types.ts` | `src/types.rs` | none in the original | not yet |
| `dolphin/hand_off_target.ts` | `src/hand_off_target.rs` | 2 / 2 | `leaves.json`: 111 codes |
| `dolphin/room_handoff.ts` | `src/room_handoff.rs` | 17 / 17 | `leaves.json`: 1665 `writeRoomRequest` calls (file text or error), 21 status files |
| `dolphin/input_delay_handoff.ts` | `src/input_delay_handoff.rs` | 5 / 5 | `leaves.json`: 196 requests (file text or error) |
| `dolphin/quit_if_idle.ts` | `src/quit_if_idle.rs` | 11 / 11 | `leaves.json`: 3 requests (file text, log lines) |
| `dolphin/last_online_delay.ts` | `src/last_online_delay.rs` | 2 / 2 | `leaves.json`: 19 statuses |
| `dolphin/crash_log.ts` | `src/crash_log.rs` | 4 / 4 | `leaves.json`: 8 exits |
| `dolphin/netplay_args.ts` | `src/netplay_args.rs` | 13 / 13 | `leaves.json`: 180 netplay and playback command lines, 10 render ones |
| `dolphin/playback_textures.ts` | `src/playback_textures.rs` | 5 / 5 | none |
| `dolphin/spawn_refused.ts` | `src/spawn_refused.rs` | 5 / 5 | `leaves.json`: 72 failures |
| `dolphin/brawl_online_build.ts` | `src/brawl_online_build.rs` | 6 / 6 | `leaves.json`: 32 versions, each under 8 launcher versions, with both messages |
| `dolphin/brawl_disc.ts` | `src/brawl_disc.rs` | none in the original | none (two constants) |
| `dolphin/setup_progress.ts` | `src/setup_progress.rs` | 5 / 5 | none |
| `dolphin/repeat_play.ts` | `src/repeat_play.rs` | 5 / 5 | `leaves.json`: 7 `repeatsStart` calls |
| `dolphin/missing_dlls.ts` | `src/missing_dlls.rs` | 5 / 5 | `tools.json`: 473 PE files (whole, cut short, damaged): the imports, or Node's out-of-range error text |
| `dolphin/dolphin_tool.ts` | `src/dolphin_tool.rs` | none in the original | none |
| `dolphin/game_data.ts` | `src/game_data.rs` | 5 / 5 | `tools.json`: 63 `gamedata` answers (parsed, described, or the error), 24 progress lines, 18 file headers, 301 numbers in base 16 |
| `dolphin/playkey.ts` | `src/playkey.rs` | none in the original | `tools.json`: 4 `user.json` files |
| `dolphin/room_watch_files.ts` | `src/room_watch_files.rs` | 4 / 4 | `misc.json`: 73 clips files, 6 overlay files byte for byte |
| `dolphin/app_image_env/app_image_env.ts` | `src/app_image_env/app_image_env.rs` | 12 / 12 | `misc.json`: 200 environments (Linux, macOS, Windows) |
| `dolphin/rosetta/install_rosetta.ts` | `src/rosetta/install_rosetta.rs` | none in the original | none (it runs macOS's osascript) |
| `dolphin/snapshot_makers.ts` | `src/snapshot_makers.rs` | 19 / 19 (and one of the record file's text) | `snapshot.json`: 54 settings files (the held settings, their stamp, or the TypeError), 6 save folders with file times (file, folder, save and target stamps), 8 file names, 40 orders |
| `dolphin/mp4_concat.ts` | `src/mp4_concat.rs` | 3 / 3 | `mp4.json`: 87 files described; 203 joins (150 files by SHA-256, size and tracks; 53 errors with what was left of the output); 522 damaged files, each described and joined three ways (1566 joins: 921 files, 645 errors of 28 kinds) |

Helpers the port stands on, written here until `ppo-common` has them:

| What | Rust | Golden cases |
| --- | --- | --- |
| Node's `path` (win32 and posix: join, normalize, resolve, dirname, basename, relative, isAbsolute) | `src/node_path.rs` | `node_path.json`: over 1500 calls per flavour |
| JavaScript's `String(number)`, `Number(string)`, `trim`, `Math.round`, `Date.parse`, `toISOString`, `JSON.stringify` of numbers | `src/js.rs` | `js.json`: number and string cases |
| libuv's error codes (`err.code`) for a `std::io::Error` | `src/node_errors.rs` | 2 unit tests |

## Not ported yet

`render_queue.ts`, `search_game_art.ts`.

## Needs from others

See `src/from_others.rs`: every item there is a private copy of a piece of
another package, each marked `// TODO(port): use ...`.

## Looks wrong in the original

Nothing recorded yet.
