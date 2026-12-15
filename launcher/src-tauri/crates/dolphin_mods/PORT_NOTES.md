# ppo-dolphin-mods: port notes

The port of `launcher/src/dolphin/mods/`: every file, the manager (`mods_manager.ts`) and its
endpoints (`setup.ts`, `ipc.ts`) included. `api.ts` is the page's side of the channels and stays
TypeScript. One Rust module per TypeScript file, with its name (`mods_manager` is a folder of four
files by area). Kept current with every commit.

## Order

1. `types`, then what Emissary, Brawlback and games need first: `plus_family`, `controllers`,
   `online_release`. (done)
2. Hashing: `build_hash_text`, `build_hash`, `code_keys`, `sd_hash`, `wad`. (done)
3. Leaves of files: `save_import`, `gc_save`, `template_saves`, `room_save`, `room_files`. (done)
4. Codes: `code_rules`, `codes` (+ `dolphin_codes.json`, `recommended_codes.json`, read from
   `src/` with `include_str!`), `card_codes`. (done)
5. Cards: `netplay_menu`, `netplay_stages`, `room_stage`, `stage_substages`, `sd_listing`,
   `one_card`, `mod_textures`. (done)
6. The rest: `known_builds`, `search_room`, `disc_info`, `folder_import`, `room_match`, `mods_args`. (done)
7. The manager: `mods_manager`, then `ipc` and `setup`. (done)

`dolphin_codes_cli.ts` is a development tool (it makes `dolphin_codes.json`); the launcher never
runs it. Not to be ported.

## Ported

| TypeScript | Rust | Tests ported / total | Golden cases (`tests/golden/leaves.json` unless named) |
| --- | --- | --- | --- |
| `types.ts` | `src/types.rs` | none in the original (2 unit tests of the port: absent/null/value fields, `isVirtualConsole`, `defaultController`) | 352 `isVirtualConsole` / `defaultController` cases |
| `plus_family.ts` | `src/plus_family.rs` | 13 / 13 | the builds list; 47 `gameKey`; 9 `codeFolders`; 112 `plainBuildName`; 87 replays (29 game builds by 3 releases: `replayModBuild`, `replayModName`, `replayPlaysOn`); 8 releases; 4 plugin/card paths; 56 `plusFamilyGameSettings`; 11 cards made from file lists: 216 `cardKey`, 156 `identifyPlusFamilyCard` with mm's table and with each build given the card's key (594 more) |
| `controllers.ts` | `src/controllers.rs` | 4 / 4 | 26 `deviceLabel` (Kelvin sign, full-width digits, unsafe integers); 80 User folders of random `Dolphin.ini`, `GCPadNew.ini`, `WiimoteNew.ini` |
| `online_release.ts` | `src/online_release.rs` | 4 / 4 | 240 `onNewestRelease`, one `catalogGamesFirst` of 12 |
| `build_hash_text.ts` | `src/build_hash_text.rs` | none in the original | `hashes.json`: 120 `combineBuildHash` (codes absent, null, empty, non-ASCII), 4 `cardCodesPart` |
| `build_hash.ts` | `src/build_hash.rs` | 5 / 5 | `hashes.json`: 192 `buildHashKey` / `sdHashKey` over files with set times (fractional ms, missing files: Node's ENOENT text), 72 `computeBuildParts` with 6 scripted digests (the parts or the error, every progress call), 5 `shortHash` |
| `code_keys.ts` | `src/code_keys.rs` | 3 / 3 | `hashes.json`: 40 `codeKey`, 60 `roomCodesFromLists` |
| `sd_hash.ts` | `src/sd_hash.rs` | none in the original | `hashes.json`: 17 progress lines. `spawn.json` (`tests/spawn.rs`): `sdCardRoot` (and a failure), `readSdListing` and `compareSdListing` run by the original with ppo-common's stand-in as DolphinTool: the command line, environment, working folder, start-up flags, handles, console and job it saw, and the result |
| `wad.ts` | `src/wad.rs` | 5 / 5 | `hashes.json`: 182 WADs (7 kinds, cut short, header and TMD bytes patched): the TMD's SHA-256, the identity or the error; a missing file and a folder (Node's texts); 8 TMDs of any length to `wadIdentityOfTmd` (Node's buffer range errors); 12 `isWadPath` |
| `save_import.ts` | `src/save_import.rs` | 14 / 14 | `saves.json`: 90 data.bins (banner sizes, names that leave the save, cut short, patched; title and each entry's SHA-256, or the error), 4 too short; 25 NAND names escaped; 12 title IDs (game ID, data folder, errors); 6 `titleIdHex`; 4 store folders; 56 `findNandSave` over 8 folder layouts; 14 imports in a row into one store (data.bins, NAND folders, another game's, empty, missing), each with its result and the whole store's tree with SHA-256s |
| `search_room.ts` | `src/search_room.rs` | 4 / 4 | `rooms.json`: 80 `searchMoveTarget` (non-ASCII codes: UTF-16 order), 14 `roomIsExact`, 12 `isLoneSearchRoom`, 60 `searchRoomSlotsToClose` |
| `known_builds.ts` | `src/known_builds.rs` | none in the original | `rooms.json`: 9 names |
| `gc_save.ts` | `src/gc_save.rs` | 9 / 9 | `gc_saves.json`: 60 `.gci` files (cut short, patched, blocks added), 60 card images of 6 to 2048 blocks (cut short, directory and block map bytes patched), a card too big, 27 `gciFileName`; 232 `readGcSaves` over 5 folder layouts (GCI folders, region folders, raw cards, damaged files; Node's ENOENT text); 10 imports in a row into one store (cards, `.gci` files, another game's, damaged, two saves whose names differ in case), each with its result and the whole tree with SHA-256s |
| `room_save.ts` | `src/room_save.rs` | 10 / 10 | `room_saves.json`: 74 save folders packed (Wii and GameCube, names upper case, non-ASCII, too long, sub-folders, empty folders, too deep, 33 and 128 files, 129 files, a pack past 4 MB; the key of every pack, so its raw deflate bytes), 17 packs unpacked, 49 damaged or cut short, 27 hand-made headers (reserved names, case clashes, sizes that do not add up, trailing bytes); 12 start saves written with the tree after each, the clears; 6 `emptyCollectVff`; 10 `isBrawlTitle` |
| `room_files.ts` | `src/room_files.rs` | 5 / 5 (the fifth tests `mods_manager.ts`' `normalizeRoomCode`) | `room_saves.json`: the 9 requests' text, 17 status files (BOM, repeated keys, index keys, invalid UTF-8), 14 dates' freshness with local times in New York |
| `template_saves.ts` | `src/template_saves.rs` | 2 / 2 | `gc_saves.json`: 5 `Saves` layouts, each cleared twice (the stores cleared, the log lines, the tree, the marker's text) |
| `code_rules.ts` | `src/code_rules.rs` | none in the original | `codes.json.gz`: 60 `normalizeLine` per kind, 60 pasted texts (`parsePastedCode`, `looksLikeActionReplay`), 148 code lists (`fitsRoom`, `geckoLines`, `isRunnable`; 111 fit), `roomCodes` of none and of one |
| `codes.ts` | `src/codes.rs` | 13 / 13 | `codes.json.gz`: `gameIniNames` (revisions, non-BMP ids), 150 ini texts (`parseIniCodes`), every game of `dolphin_codes.json` (964, compared by SHA-256 of the result's JSON) and 6 short ids, `recommendedCodes` of the real and 2 made tables with `recommendedKey`, 5 `ownDolphinCodes` over two User folders (an ini of invalid UTF-8), 101 database texts, 80 combinations (`codeLists`, `startingCodes`, `updateRecommended` against 5 tables, 320 changed lists), 60 `cleanCodes` |
| `card_codes.ts` | `src/card_codes.rs` | 6 / 6 (2 of them call `mods_manager.ts`' `withCardCodes`) | `codes.json.gz`: 7 FAT32 cards (upper and lower case names, mod folders with and without gc.txt, empty folders): `findCardCodesets`, `readCardCodesets` for two games, 24 extractions (the files' SHA-256 or the error and what is left), a missing card (Node's text), `isCardCodesGame`, `sameCardCodeset`, `activeCardCodes` / `cardCodesKey` of builds |
| `netplay_menu.ts` | `src/netplay_menu.rs` | 8 / 8 | `menus.json`: 312 menu files (lines of random sizes, types, text offsets, pages, latin-1 text, no terminator; cut short and patched; first addresses below the base: `addonTable`'s RangeError text): `codeMenuEntries`, `addonTable`; 200 pairs of builds (`lineMap`, 800 `remapIndex`); 26 FAT32 cards over 36 folders (`netplayMenuFix`: the files' bytes and the log lines; add-ons a folder up, hidden, loose files, a folder named idx.dat, lower-case names), a missing card, a card that is not FAT and a folder; since 269397231 each card's folders played alone too (`activationOnly`), 17 cards more with Code Menu Activation lines (Combo Mode's layout, add-ons and the activation together, the activation only, already Default, random ones, lines cut short), and 430 pairs of menus to `activationAsOffline` (repeated, mis-cased and longer line texts, typed lines, random values and defaults, damaged and cut-short menus) |
| `netplay_stages.ts` | `src/netplay_stages.rs` | 15 / 15 (the `gameStagePages` case runs ppo-common's `game_stages`) | `stages.json`: 250 switch files (v3.2 design files of random pages, short ones, patched: `switchFilePages`, `withoutStages`, `randomSwitch`); 60 FAT32 cards (every game whose pages the launcher knows, and P+, PEX, none and an unknown id: the casual list written, Cobalt 1.35's Switch00 present, missing, reordered, longer, of the old design or P+'s, Combo Mode's The Pit taken off SwitchFF and the presets matching `/^Switch.*\.rss$/i`, pages reversed, patched) with each run's file bytes and log lines; a missing card and one that is not FAT |
| `fighter_relocs.ts` (main's 7518f791f) | `src/fighter_relocs.rs` | 4 / 4 | `fighter_relocs.json`: 506 fighter files (the test's two, short ones, 500 random movesets of collision events of 1 to 33 arguments with every argument type, gotos and other events, repeated, misaligned and out-of-table relocations, sections and externals, costumes and other indexes; 30% cut short or with header fields and bytes patched): `isMovesetHead` of their first 0x43, 0x44, 0x48 or all bytes, `strayCollisionRelocs`, `withoutRelocs` of those and of two random entry lists each (out-of-range and repeated entries; the same buffer back as `"same"`); 18 FAT32 cards over 21 folders (`fighterRelocFix`: pf/Fighter, pf/fighter and PF/FIGHTER, costume `NN.pac`, motion and non-`Fit` files, `Fit.pac`, lower and upper case `.PAC`, a costume ARC, a file shorter than the ARC header, an empty file, a folder named like a moveset, a hidden and a non-ASCII folder, a fragmented file, a `pf` or `fighter` that is a file, `fighter2` beside `Fighter`, random fighters) with the files' bytes and log lines; a missing card, one that is not FAT and a folder |
| `room_stage.ts` | `src/room_stage.rs` | 4 / 4 | `room_stages.json`: 204 ASL files (names past the end, repeated, empty, latin-1, cut short, patched: `aslNames`), 253 STEX params (`stexStageFile`); 22 FAT32 cards over 3 folders (`roomStageFix`: Raturdays' card, R+'s Online Training with and without its file, the Training Room's file in other cases, as a substage, as a folder or without its dot, no stand-in, no ASL, no room param, the disc's room, a damaged param or ASL, latin-1 names whose upper case grows) with the file bytes and log lines; a missing card and one that is not FAT |
| `stage_substages.ts` | `src/stage_substages.rs` | 4 / 4 | `room_stages.json`: the 253 STEX params (`stexSubstages`); 34 FAT32 cards over 3 folders (`substageFix`: Shadow Moses with each variant missing, mixed case names, ranges, flags and types, params sorted, two params sharing files, disc stems, names in both cases on one card, empty and non-ASCII suffixes, 15 random stages) with the file bytes and log lines; a missing card and one that is not FAT |
| `sd_listing.ts` | `src/sd_listing.rs` | 6 / 6 | `sd_listing.json`: 108 sdcompare answers (`parseSdCompare`: wrong types, non-strings among the names, more than 50, repeated keys, BOM and other white space, trailing text); 144 `checkRoomCard` cases (roots, the listing missing, fetched or failing, the compare differing, empty or failing: the answer, the calls and the log lines); `readSdListing` 7 ways and `compareSdListing` 15 ways against a stand-in DolphinTool (`fake_dolphin_tool.js`, run as `node` with NODE_OPTIONS: the arguments, the listing file written and read, the root, errors from stderr, stdout or the exit code, cut at 200 characters, unreadable answers), a tool that is not there, and no scratch file left |
| `one_card.ts` | `src/one_card.rs` | none in the original | `one_card.json`: 7 scenarios on disk: 25 netplay folders of card copies (finished or not, manifests of other versions, types, BOM, `0`, `[1]`, `null`, a card gone, changed in size, time or variant, a copy not whole, a game's card, the player's own card with and without its launcher, one the player added, paths with `..`, files and folders that are no copies), the TypeErrors and ERR_INVALID_ARG_TYPE a damaged manifest or installed.json throws, `releaseOwnGames` over 16 installed.json files (key order, index keys, `__proto__`, numbers, own values of every type in the log) and `adoptOwnGame` 13 ways (records that are strings with non-BMP characters, arrays, numbers, `false`; launcher names and paths of the wrong type or missing); the plan, steps, log lines and every file left |
| `mod_textures.ts` | `src/mod_textures.rs` | 6 / 6 | `textures.json`: 44 `textureGameIds` (launchers without, with several or a leading dot, UNC, roots); 35 GFX.ini texts (`readHiresTexturesSetting`, `readCacheHiresTexturesSetting`: case, spacing, BOM, no-break spaces, repeated keys, sections that almost match, lone CR, U+2028, quotes, invalid UTF-8, no file); 120 `hasTexturePack` over 15 folders (ID folders, short IDs, marker files deep down or in other case, a marker that is a folder, launcher IDs); 22 `findModTextures` over mods' Dolphin folders (launcher and SD card, up to three folders up, `user` in lower case, custom textures off, the netplay User folder's own in either case, relative and root paths) |
| `disc_info.ts` | `src/disc_info.rs` | 6 / 6 | `discs.json`: 99 `DolphinTool header -j` texts to `parseHeaderJson` (damaged JSON, every field's wrong types, title IDs past 2^53, negatives, duplicate keys, a BOM); 18 files to `isPlainDiscImage` (each magic, short, split parts, a folder and a missing file with Node's texts); 10 `verify -a sha1` outputs and a failed spawn with the call DolphinTool gets; 6 header reads; 4 hashes with progress; 13 `discIdentity` cases (Brawl Rev 1/Rev 2 game data, other, null, empty, read failing, WADs); 9 `isBrawlGameId` |
| `folder_import.ts` | `src/folder_import.rs` | 5 / 5 | `folders.json`: 111 folder names to `cleanFolderName` (dashes, `(Dolphin)`, any case, every JS white space, slashes, 64 UTF-16 units cutting a pair); 51 file lists to `pickLauncher`; 17 folder trees (nested archives, two folders, lower-case and upper-case folders as NTFS has them, cards as folders, a missing folder), each from its folder, its `User` and a missing one, to `findModParts` |
| `room_match.ts` | `src/room_match.rs` | 16 / 16 | `room_match.json.gz`: 1500 rooms (no disc, an empty disc, each disc with or without a card, labels of every shape) against 0 to 5 builds (cards, empty and null SD paths, parts null or absent or without a card, built-in or not, game IDs, revisions), with or without a disc-alone table and a chosen ID (absent, empty, gone, each build): the build, every field and the choices; 400 `discLabel` |
| `mods_args.ts` | `src/mods_args.rs` | 10 / 10 | `mods_args.json.gz`: 600 command lines: discs, launchers and SD cards (absolute, relative, UNC, `..`, non-ASCII, empty, with `=`), textures, card codes and their config (null, empty, with `=`), host and join rooms with every optional key (names with quotes, control characters, U+2028, codes), offline NAND or GameCube card, test mode on or off with and without a harness port (0 too); the arguments or the error (265 refusals); each room's JSON checked to be the original's text |
| `mods_manager.ts` | `src/mods_manager/` (`mod.rs`: state, events, controllers, the code database, `normalizeRoomCode`; `builds.rs`: the built-in P+ and Brawl, catalog and own games, hashing, the hash again at start, the plugin game check, the files check, `withCardCodes`; `rooms.rs`: join by code, Joins with cards, host, join, lobbies and their saves, offline play, launching, closing, Play's search room; `codes_saves.rs`: codes and saves) | 56 / 56, and the 2 `withCardCodes` cases of `card_codes.test.ts` and the `normalizeRoomCode` case of `room_files.test.ts` | `manager.json` (`tests/golden_manager.rs`, a binary of its own: it captures the log): 45 steps of the real class with stand-ins (settings, Dolphin manager, no DolphinTool, disc checks, room lookup, SD card root, the accounts stores, the code database): a folder looked into, added, hashed; a missing disc, a GameCube game, a second copy, rename, an unknown id; the built-in P+ and Brawl; the files check; codes listed, from the database, set; host and a second host refused; a request; join by code (no code, no room, a room of the mod, a room with another card answered and joined); offline play; saves; Joins with cards; the room game; the controller; removals. Each step's answer or error, events in order, log lines and Dolphins launched (the two built-in games hashed at once: lines compared game by game) |
| `ipc.ts`, `setup.ts` | `src/ipc.rs`, `src/setup.rs` | none in the original | `endpoints.json` (`tests/golden_endpoints.rs`, a binary of its own): 59 steps of the real `setup.ts` through all 29 channels with stand-ins for Electron, the settings, the Dolphin manager, the accounts manager and the disc checks: the answers as the bridge sends them, the events, the managers' calls and the log lines |
| `setup.ts` and the manager's methods with payloads of any shape | `src/payload.rs`, `src/setup.rs` and the `_js` methods of `src/mods_manager/` | none in the original | `payload.json` (`tests/golden_payload.rs`, a binary of its own): 1105 steps, every one of the 29 channels given no payload, null, a number, a text, a list, a boolean, a BigInt, a Date, `{}`, an extra field and an extra BigInt, then each field (39 of them) missing, null, a number, -1.5, NaN, texts, booleans, lists, objects, a BigInt or a Date, and a list's elements of 9 kinds (`buildIds`, `codes.on`), on two games and a room, a Dolphin started closed and the settings put back after each: the answer as the bridge sends it or the rejection's text, the events, the managers' calls and the log lines. Then (steps 1105 on) tools/golden/payload_cases.ts' kinds the script's lists lack, for every channel: the whole payload NaN, 0n, a Map, a RegExp, the wrapper objects and an object that contains itself, each field undefined, 0, 0n and those odd ones; and `mods_join`'s `sdSync` of every kind: 1,796 steps, all compared (10 of the 664 added by payload_cases.ts differed before: a String object's text for a name, a room code and `buildIds`; a wrapper, a BigInt object and a cycle as a room's `public`; a stored controller that contains itself in the state event) |

Helpers: `src/hash.rs` (hex digests), `src/serde_js.rs` (`x?: T | null` as `Option<Option<T>>`).

File calls are ppo-common's Node-style ones, run on the crate's blocking threads: renames
`node_fs::rename_sync` (libuv's MoveFileExW; this crate's `node_rename.rs`, removed), the
`fs/promises` `rm(p, { recursive: true, force: true })` of gc_save, save_import (the staging
folder, the store replaced, the backups pruned), room_save and template_saves `node_fs::rm_blocking`
(the promise version's steps; Rust's delete freed a held file's name at once, so a store with a file
another program holds open shared for delete was deleted where the original fails with ENOTEMPTY
and keeps it), copies `node_fs::copy_file_sync`, and the unlinks of room_files and sd_listing
`node_fs::unlink_sync` / `unlink_path`. `delete_errors.json` (`tests/golden/delete_errors.golden.ts`):
clearTemplateSeededSaves with a read-only file and a file held each way in a store (the answer or
`String(err)` and code, the log, the Saves folder while held and after); with the old delete the
held-for-delete case failed. The other deletes are the same calls, proved in ppo-common
(`node_fs_calls.json`) and ppo-dolphin-base (`node_rm.json`).

Golden files are made from `launcher/` with
`node src-tauri/tools/golden/run.js src-tauri/crates/dolphin_mods/tests/golden/<name>.golden.ts > src-tauri/crates/dolphin_mods/tests/golden/<name>.json`
(set `TMP`/`TEMP` to the scratch folder: the scripts make SD card images). Windows paths.

## Fixes of main ported after the port

main was merged into the branch at c0144e387; these fixes of the TypeScript came with it and are ported here.

- `2d79005db` (bug report #725, a GameCube game hosted with others never saved): `hostSave` gives
  `{ key: null, dir: null, store: true }` when no save was found anywhere, with its new log line
  (`... starts with no save (none yet): the host's game keeps what it writes`), and the host's `--mods-room` then has
  `start_save_is_store: true` without `start_save` (`mods_manager/rooms.rs` `HostSave` with `Option` key and dir;
  `mods_args.rs`' doc comment). Tests: the new `keep_a_gamecube_hosts_first_save_when_its_card_has_none_yet` and the
  changed `start_with_none_when_the_save_cannot_go_whole` (the store is not kept over). `payload.json` made again with
  the merged TypeScript: its only changes are the 44 host steps' log line and `start_save_is_store` in their
  Dolphin's argument; `manager.json` and `endpoints.json` made again came out the same (their hosts are not signed in
  or have a save), and their `.darwin`/`.linux` variants hold no such host, so they are unchanged.

- `269397231` (bug report #705, Combo Mode's and vBrawl's Code Menu never opened offline): `netplayMenuFix` also
  gives dnet.cmnu data.cmnu's Code Menu Activation (`activation_as_offline`: that line's value and default only, with
  its log line), checks the two menus before looking for add-ons, and with `activationOnly` looks for none
  (`netplay_menu_fix_with`). The 4 new cases of netplay_menu.test.ts are ported; `menus.json` made again with the
  script extended (its earlier menus, pairs, cards' runs and errors came out the same). The caller of the
  activation-only fix is manager.ts' `_offlineCodeMenuFix`, ppo-dolphin's.
- `7518f791f` (bug reports #664, #692 and the other Master Chief up-tilt desyncs): the new `fighter_relocs.ts` is
  `src/fighter_relocs.rs`, with its 4 test cases and a golden file (`fighter_relocs.json`). Its caller (manager.ts'
  card files, `fighterRelocFix` beside the other card fixes) is ppo-dolphin's.

## What is left

Nothing of the crate. Next step (the app's, not this crate's): call `setup::setup(registry, events, ModsSetup { .. })`
where the original's `main` calls `setupMods`, with the app's `SettingsManager` (it implements `ModsSettings`), the
Dolphin manager's implementations of `ModsDolphin` and `ModsDolphinSetup`, the accounts manager's of `ModsAccounts`
and `shell.openPath`; and hand the returned `ModsManager` to dolphin/games' setup as its `GamesMods`.

## Needs from others

- `@accounts/types`' `PublicModRoom` (in `ModsJoinByCodeResult`'s `no-game`): not in
  `ppo-accounts`; here a `serde_json::Value` passed along.
- The Dolphin manager (`ppo-dolphin`), through `mods_manager::ModsDolphin`: `netplayUserFolder`,
  `netplayOnlineDir`, `isNetplayRunning`, `closeNetplayForOtherGame`, `netplayOpenMessage`,
  `configureDolphin(NETPLAY, { extraArgs, onClose })` (`configure_netplay_dolphin`), `launchModsDolphin`,
  `isDownloadedCard`, `getInstallation().netplayLauncherDol` (`netplay_launcher_dol`); and through
  `setup::ModsDolphinSetup`: `bundledDolphinReady`, `dolphinToolPath`, the `modBuilds` setter (`set_mod_builds`,
  the downloaded games for replays) and `launchPlusFamilyDolphin`.
- The accounts manager (`ppo-accounts`), through `setup::ModsAccounts`: `modRoom`, `uploadSdListing`, `sdListing`,
  `uploadRoomSave`, `roomSave`, `rooms`; a failure is an `AccountsFailure { code, status, message }` (setup turns a
  404 into none as the original does).
- Electron's `shell.openPath`: `ModsSetup.open_path`.
- `OnlineGameLaunchResult`, `PlusFamilyLaunchResult` are `ppo-dolphin-base::types`' (re-exported
  from `types`).

## How other crates use this

- Numbers: every `f64` field that is serialized carries `#[serde(with = "crate::serde_js::number")]` (or
  `opt_number`), which writes it as `JSON.stringify` does (`ppo_dolphin_base::js::JsNumber`: `1`, not serde_json's
  `1.0`); numbers the manager puts into its JSON objects go through `mods_manager::num`. A new `f64` field needs the
  same. The goldens compare the JSON text, so a `1.0` fails them.
- `types`: `x?: T` is `Option<T>` left out when `None`; `x?: T | null` is `Option<Option<T>>`
  (`None` absent, `Some(None)` null). Unions of strings that only pass through (a room status'
  `kind`, `state`, `step`) are `String`. Numbers Dolphin writes are `f64`. `ModsState.status` is
  the status as Dolphin wrote it (`serde_json::Value`); records (`hashing`, `discAlone`,
  `roomGames`) are `serde_json::Map` in insertion order. Struct fields are in the type's order:
  the manager writes builds in its own literals' order (`{ ...build, x }`), so where a build's key
  order reaches the page or settings.json the manager should keep builds as JSON objects or write
  them in that order. `isVirtualConsole(build)` / `defaultController(build)` are
  `types::is_virtual_console(game_id, title_id)` / `default_controller(game_id, platform, title_id)`
  and the `ModBuild` methods of the same names. `ModsService` is the manager's to define.
- `plus_family`: `PLUS_FAMILY_BUILDS` is `plus_family_builds()` (a `&'static` slice, built once
  from `server/config/games.json`); `plainBuildName(build)` is `plain_build_name(name, catalog_id)`;
  `identifyPlusFamilyCard(game, boot)` takes a `PlusFamilyGame { sd_path, launcher_path }`;
  `identify_plus_family_card_in(builds, ...)` is the same against another list (the tests change a
  build's codes, which the original does in place); `card_key` is async (blocking thread),
  `card_key_sync` the same on the caller's thread; `replayPlaysOn(meta, current)` is
  `replay_plays_on(game_build, pplus_release, current)` returning `ReplayPlaysOn { release, is_mod }`
  (serialised `mod`).
- `controllers`: `read_dolphin_controllers(user_folder).await`.
- Errors of files are `ppo_common::node_error::NodeError` (Node's `code` and `message`; a plain
  `new Error(text)` has code ""). `ByteProgress` is `build_hash::Progress`
  (`Arc<dyn Fn(f64, f64)>`, JavaScript numbers).
- `build_hash`: `Pick<ModBuild, paths>` is `BuildPaths` (`BuildPaths::of(&build)`); `DiscDigest`
  is an `Arc` closure returning a boxed future; `sd_hash_key(sd_path)`.
- `code_keys`: `code_key(kind, lines)`, `code_key_of(&ModCode)`; `room_codes_from_lists` takes
  `(kind, lines)` pairs, `room_codes_from_codes` `ModCode`s.
- `sd_hash`: `SdHashFn` is an `Arc` closure; `sd_card_root_fn()` is `sdCardRoot`.
- `save_import`: every async function has a `_sync` twin; `ImportSaveOptions.now` is milliseconds;
  `own_dolphin_user_folders(platform, home, env)` takes Node's platform text and a variable
  lookup; `title_id_hex` takes the JSON number and returns `Result` (BigInt's RangeError text);
  `title_game_id` and `title_data_dir` return `Result` (the original throws for a bad title ID).
- `save_import`: `summarize_save`, `find_dolphin_save_near` and `find_own_dolphin_save` return
  `Result` (a file gone between a folder's listing and its `stat` rejects, as in the original).
- `gc_save`: `GciSave.modified` is the entry's u32; `gci_file_name(maker, game_code, file_name)`;
  `import_gc_save` returns `save_import::ImportSaveResult`; `ImportGcSaveOptions.now` is milliseconds.
- `template_saves`: `clear_template_seeded_saves(user_folder, log)` (the original's default `log`
  does nothing: pass `|_| {}`).
- `room_save`: what the original throws is `RoomSaveFailure` (`RoomSave(message)` for
  `RoomSaveError`, `Other(NodeError)` for a file that cannot be read); `pack_room_save(dir, kind)`
  (the original's default kind is `RoomSaveKind::Wii`); `empty_collect_vff(user, expected)` (its
  default is `EMPTY_COLLECT_VFF_SHA256`); `RoomSaveStore` is a trait (`NoRoomSaves` is `noRoomSaves`)
  whose errors are `NodeError`s. The deflate is `ppo_brawl_assets::deflate`'s (Chromium's zlib),
  the zlib stream's header and Adler-32 cut off.
- `room_files`: `read_mod_room_status` gives the `JsValue` `JSON.parse` gives (key order, numbers
  and fields as written); `is_fresh_status(updated_at, now, tz)` takes the zone `Date.parse` reads
  local times in (`js_date::local_zone()` in the app); `write_mod_room_request` takes the typed
  `ModRoomRequest` and writes `op` and its fields in the enum's order (the TypeScript literals'
  order in mods_manager.ts: check at the manager's port).
- `wad`: `wad_identity_of_tmd` returns `Result` (Node's RangeError text for a short TMD);
  `read_wad_tmd_sync` reads on the caller's thread.
- `code_rules`: the functions over codes take any `CodeParts` (`ModCode`, `ModOnCode`,
  `codes::IniCode`); `parse_pasted_code` gives `Option<PastedCode>`.
- `codes`: `own_dolphin_codes(folders, game_id, revision)` (async, `_sync` twin) returns `OwnCodes`;
  `recommended_codes(game_id, table)` takes the table as JSON (`recommended_table()` is the
  shipped one); `update_recommended` returns `None` where the original returns the same object
  (the manager then keeps what it has); `IniCode` serialises in the original's key order.
- `card_codes`: `read_card_codesets` / `extract_card_codes` errors are
  `ppo_brawl_assets::js::Error` (the FAT32 reader's); `active_card_codes(launcher, sd, codes)` and
  `active_card_codes_of(&build)`; `withCardCodes` is the manager's.
- `netplay_menu`: `CodeMenuEntries.at` is the Map as `(offset, text)` pairs in walk order;
  `line_map` gives a `BTreeMap` (the original's insertion order is ascending too); `addon_table`
  returns `Result` (Node's RangeError text where the original reads before the file);
  `netplay_menu_fix(image, folder, log)` takes an optional `Arc` log, `_sync` a `&dyn Fn(&str)`; the original's
  fourth argument `activationOnly` (Other Games' Play offline, bug report #705) is `netplay_menu_fix_with(image,
  folder, log, activation_only)` / `netplay_menu_fix_sync_with`. `activation_as_offline(dnet, data)` returns `Result`
  (Node's RangeError where the original would read or write past the end; a walked line always holds its value and
  default, so it never happens). `CardFile` is the original's exported `CardFile`.
- `netplay_stages`: stage ids are `u32` (ppo-common's `game_stages`); `netplay_stage_switch_fix(image, folder, game, log)`
  like `netplay_menu_fix`, giving `netplay_menu::CardFile`s.
- `fighter_relocs`: `fighter_reloc_fix(image, folder, log)` like `netplay_menu_fix` (`_sync` twin), giving
  `netplay_menu::CardFile`s; `without_relocs` gives a `Cow` (`Borrowed` where the original returns the same Buffer);
  entries are `u32` indices. It reads each file's ARC header with ppo-brawl-assets' `FatImage::read_file_head`.
- `room_stage`, `stage_substages`: `room_stage_fix` / `substage_fix(image, folder, log)` like `netplay_menu_fix`;
  `stex_substages` gives `StexSubstages { file, random, range, substages }`.
- `sd_listing`: `SdListingStore` is a trait like `RoomSaveStore` (`NoListings` is `noListings`); `read_sd_listing`
  gives `SdListing { root, listing }`; `parse_sd_compare` and the compare give `ModSdCardCheck::Differs`;
  `check_room_card(own_root, room_root, fetch_listing, compare, log)` takes the two closures.
- `one_card`: `plan_card_copies` returns `Result` (what the original throws on a damaged file);
  `CardCopy::to_json()` is the original's object; the manifest's written files and the own game's launcher path are
  `JsValue`s as the files have them; `release_own_games` / `adopt_own_game` take the log closure.
- `mod_textures`: `find_mod_textures(launcher_path, sd_path, game_id, netplay_user_folder)` takes the build's three
  fields; the settings readers give `Option<bool>`.
- `disc_info`: `disc_identity(tool, disc, progress, read, content_sha1)` and `read_disc_info` / `disc_content_sha1` take
  the DolphinTool runner as an `Option` (`None` = the real ones, `read_game_data_fn()`, `disc_content_sha1_fn()`); errors are
  `NodeError`s with DolphinTool's message and code.
- `folder_import`: `find_mod_parts(folder)` (`_sync` on the caller's thread); its error is a `NodeError` with the original's text.
- `room_match`: `match_room(room, &builds, disc_alone, chosen_id)` gives a `RoomMatch<'_>` whose `build` and `choices`
  borrow from `builds`; it serializes as the original's object (`discOnly` absent unless true).
- `mods_args`: `build_mods_dolphin_args(&ModsArgsInput { .. })` returns `Result` (the `=` refusal); `ModsRoomArg` is
  `Host` / `Join`, each struct's fields in the order `ModsManager` builds the object (a host's `lobby` before `codes`),
  so `--mods-room` is the original's text when the manager fills the same fields. `code_rules::RoomCode` is now
  `code_keys::RoomCode` (one type).
- `online_release`: `catalog_games_first(builds, |b| catalog_id)` for any item type,
  `catalog_builds_first(&[ModBuild])`; `on_newest_release(&build, catalog_id, Option<&CatalogNewest>)`.
- `mods_manager`: `ModsManager::new(settings, dolphin, ModsManagerOptions { .. })` (the options are the class's
  optional constructor arguments: servers, clock, disc checks, stores, with the original's defaults); a cheap
  `Clone` (`Arc`). Builds are kept as the stored JavaScript objects (`serde_json::Map`, insertion order), so
  settings.json and the page get keys in the original's order. Errors are `ModsError { name, message }`, displayed
  `Error: <message>`. It implements `ppo_dolphin_games::setup::GamesMods`.
- `setup`: `setup(registry, events, ModsSetup { settings, dolphin, dolphin_setup, accounts, open_path, base })`
  registers the 29 channels of `ipc` and sends `mods:event`; `base` passes test options to the manager.

## Looks wrong in the original

- `save_import.importSave`: the backup folder is named by the millisecond; two imports of one
  build in the same millisecond (or with the same `now`) fail with EPERM on the rename onto the
  first one's backup, after the new save was staged (the golden file has such cases).
- `mods_manager.doRefreshCatalogGames` writes the builds list from a read made before its disc reads
  (`readDiscInfo` is awaited in between), so a build added or changed meanwhile is lost. Ported as it is.
- `mods_manager.host` saves the room's save on the build it read at the start, not the current one.
- A host refused because a Dolphin is already open still logs that the room starts with no save before the refusal.

## Deviations

- `known_builds`: `knownDiscName` / `knownModName` look a key up as an object property, so
  "constructor", "toString", "__proto__" and the other names of `Object.prototype` answer a
  function or an object there; here `None` (the callers only get hashes).

- `sd_hash`: DolphinTool's output is decoded line by line (stderr) and whole (stdout); Node
  decodes each chunk, so a multi-byte character split between two chunks would read as U+FFFD
  there and whole here.
- `sd_hash` and `sd_listing` start DolphinTool with `ppo_common::node_spawn` (`spawn(tool, args,
  { windowsHide: true })` as libuv starts it). With tokio's Command before, the tool got the two
  Windows-hidden `=` variables (`=C:` and the like) that Node's `process.env` leaves out: spawn.json's 4
  cases all failed on that.
- `codes`: `gameIniNames` of an id whose first or third UTF-16 unit is half of a pair gives
  U+FFFD there (a Rust string cannot hold half a pair; the original gives the lone surrogate).
  Game ids are disc ids of ASCII, so no caller reaches it. The golden test reads the original's
  lone surrogates as U+FFFD. `recommendedCodes` / `dolphinCodes` look ids up in their tables with
  `?.[id]` too, but only through the game ids of builds (six ASCII characters), so the
  `Object.prototype` names cannot come there.
- `sd_listing`: DolphinTool's output is decoded whole (as `sd_hash`). An error in the log is written
  `Error: <message>`, as `${err}` writes an Error (the closures cannot throw anything else here).
- `one_card`: the TypeError of a manifest whose `files` is no array is the text ts-node's run of the original
  gives; the launcher's bundle may word it otherwise (its code is compiled).
- `room_match`: the pick is left out of `choices` by address; the original by object, so the same object listed
  twice in `builds` would be left out twice there (the builds are distinct objects in every caller).
- `save_import`: a failed recursive `mkdir` reports the path asked for; Node's names the first
  folder it could not make.
- `setup`: each handler takes the page's value as it is (`Registry::handle_wire`: a null payload is null, an
  `undefined` in a list undefined, as in the original; tests/golden_payload.rs compares those steps with the
  original's own, 26 differed before) and reads it as setup.ts and the manager do (payload.rs), with V8's and
  Node's texts; what still differs:
  - a uid that is no text goes to the accounts manager as its text (`[]` as "", which is truthy as the
    original's `[]`: `ModsHostOptions::uid` and `ModsJoinOptions::uid` are `None` only for a falsy uid), and
    `mods_joinByCode`'s always does ("undefined" for none), where the original hands the value itself on;
  - a disc path that is no text reaches DolphinTool as its text (`readDiscInfo`, after `assertFile` let a falsy
    one through), and a falsy one of another type than text and null (0, false, NaN) is not kept in the new build
    (JSON leaves an undefined out; the original keeps 0 and false);
  - `mods_request` to a running room with a request of another shape than `ModRoomRequest` is refused with the
    old registry text; with no room open it fails as the original does;
  - `mods_setCodes`: past the reads that throw (`n.yours.map`, `n.on.map`, `Array.from(c.name)`, `a.lines.map`), a
    code whose lines are not all texts or whose `source` is no `ModCodeSource` is refused with the registry text;
  - `mods_updateBuild`'s `cardCodes` that is no codeset reads as null;
  - `mods_setController` keeps any value as the setting and the state shows it as it is; a running room is told
    only a controller this port knows (`gc`, `wiimote`), and a Dolphin started meanwhile gets the default one;
  - a Date's text names its zone by the IANA name where V8 writes ICU's long name;
  - texts that name a variable are those of the launcher's bundle (release/app/dist/main/app.js): `n.trim`,
    `e.buildIds`, `n.yours.map`, `n.on.map`, `a.lines.map`; ts-node's run of the TypeScript names them `code`,
    `options`, `codes`, `c`.
- `mods_manager`: a stored build field of the wrong type is read leniently (as absent); the original would carry
  the value on and may throw later. An unknown `modsController` value counts as the default controller when a Dolphin is started (`controller()`); the state shows it as stored.
- `mods_manager`: a room status from Dolphin is read field by field; a field of the wrong type is absent, as the
  original's optional reads give.
- `mods_manager`: the log lines of work running at once (the built-in P+ and Brawl hashed together) can come in
  another interleaving than Node's; each task's own lines are in the original's order.
## Odd payloads still read differently: how to remove each

- `mods_request` with a request of another shape: `ModsManager::request` should take the page's value
  (`JsValue`), read `op`, `choice` the way the original does (`request.op === "sd-sync" &&
  request.choice === "overwrite" && builtIn`), and `room_files::request_body` should write it with
  `ppo_common::js_json::stringify` (undefined fields left out, a BigInt throwing in the manager as
  JSON.stringify does) in place of serde's `ModRoomRequest`. The port's own requests (controller,
  configure) stay typed and are turned into a `JsValue` before writing. Golden: add to
  tests/golden_payload.rs's mods_request steps a running room (the manager golden's stand-in Dolphin)
  and compare the request file's text.
- `mods_setCodes`: same as above for a code's `lines` and `source`: keep the page's values in the stored
  codes (`ModBuildCodes` with `JsValue` fields, written with `js_json::stringify`), so the store holds
  what the original's holds.
- a stored build field or room status field of the wrong type: read the stored JSON as `JsValue` and
  keep the value where the original carries it on; needs a manager golden whose store has such a
  build (none of the page's calls can write one, so only a hand-edited store shows it).

- (2026-12-14) `payload::string_of` and `received` of a RegExp, a wrapper object or a cycle's place are ppo-common's
  (`js_payload`); the payload golden now gives every field payload_cases.ts' `ODD_KINDS` (above).
