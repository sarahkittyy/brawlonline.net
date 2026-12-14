# ppo-dolphin-mods: port notes

The port of `launcher/src/dolphin/mods/`, without `mods_manager.ts`, `setup.ts`, `ipc.ts` and
`api.ts` (the manager and its endpoints: the next package, in this same crate). One Rust module
per TypeScript file, with its name. Kept current with every commit.

## Order

1. `types`, then what Emissary, Brawlback and games need first: `plus_family`, `controllers`,
   `online_release`. (done)
2. Hashing: `build_hash_text`, `build_hash`, `code_keys`, `sd_hash`, `wad`. (done)
3. Leaves of files: `save_import`, `gc_save`, `template_saves`, `room_save`, `room_files`. (done)
4. Codes: `code_rules`, `codes` (+ `dolphin_codes.json`, `recommended_codes.json`, read from
   `src/` with `include_str!`), `card_codes`. (done)
5. Cards: `netplay_menu`, `netplay_stages`, `room_stage`, `stage_substages`, `sd_listing`,
   `one_card`, `mod_textures`.
6. The rest: `disc_info`, `folder_import`, `room_match`, `mods_args` (`known_builds`, `search_room` done).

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
| `sd_hash.ts` | `src/sd_hash.rs` | none in the original | `hashes.json`: 17 progress lines. `sdCardRoot` itself (it runs DolphinTool) has no golden case |
| `wad.ts` | `src/wad.rs` | 4 / 5 (the fifth calls `disc_info`: with its port) | `hashes.json`: 182 WADs (7 kinds, cut short, header and TMD bytes patched): the TMD's SHA-256, the identity or the error; a missing file and a folder (Node's texts); 8 TMDs of any length to `wadIdentityOfTmd` (Node's buffer range errors); 12 `isWadPath` |
| `save_import.ts` | `src/save_import.rs` | 14 / 14 | `saves.json`: 90 data.bins (banner sizes, names that leave the save, cut short, patched; title and each entry's SHA-256, or the error), 4 too short; 25 NAND names escaped; 12 title IDs (game ID, data folder, errors); 6 `titleIdHex`; 4 store folders; 56 `findNandSave` over 8 folder layouts; 14 imports in a row into one store (data.bins, NAND folders, another game's, empty, missing), each with its result and the whole store's tree with SHA-256s |
| `search_room.ts` | `src/search_room.rs` | 4 / 4 | `rooms.json`: 80 `searchMoveTarget` (non-ASCII codes: UTF-16 order), 14 `roomIsExact`, 12 `isLoneSearchRoom`, 60 `searchRoomSlotsToClose` |
| `known_builds.ts` | `src/known_builds.rs` | none in the original | `rooms.json`: 9 names |
| `gc_save.ts` | `src/gc_save.rs` | 9 / 9 | `gc_saves.json`: 60 `.gci` files (cut short, patched, blocks added), 60 card images of 6 to 2048 blocks (cut short, directory and block map bytes patched), a card too big, 27 `gciFileName`; 232 `readGcSaves` over 5 folder layouts (GCI folders, region folders, raw cards, damaged files; Node's ENOENT text); 10 imports in a row into one store (cards, `.gci` files, another game's, damaged, two saves whose names differ in case), each with its result and the whole tree with SHA-256s |
| `room_save.ts` | `src/room_save.rs` | 10 / 10 | `room_saves.json`: 74 save folders packed (Wii and GameCube, names upper case, non-ASCII, too long, sub-folders, empty folders, too deep, 33 and 128 files, 129 files, a pack past 4 MB; the key of every pack, so its raw deflate bytes), 17 packs unpacked, 49 damaged or cut short, 27 hand-made headers (reserved names, case clashes, sizes that do not add up, trailing bytes); 12 start saves written with the tree after each, the clears; 6 `emptyCollectVff`; 10 `isBrawlTitle` |
| `room_files.ts` | `src/room_files.rs` | 4 / 5 (the fifth, `normalizeRoomCode`, is `mods_manager.ts`'s: with the manager) | `room_saves.json`: the 9 requests' text, 17 status files (BOM, repeated keys, index keys, invalid UTF-8), 14 dates' freshness with local times in New York |
| `template_saves.ts` | `src/template_saves.rs` | 2 / 2 | `gc_saves.json`: 5 `Saves` layouts, each cleared twice (the stores cleared, the log lines, the tree, the marker's text) |
| `code_rules.ts` | `src/code_rules.rs` | none in the original | `codes.json.gz`: 60 `normalizeLine` per kind, 60 pasted texts (`parsePastedCode`, `looksLikeActionReplay`), 148 code lists (`fitsRoom`, `geckoLines`, `isRunnable`; 111 fit), `roomCodes` of none and of one |
| `codes.ts` | `src/codes.rs` | 13 / 13 | `codes.json.gz`: `gameIniNames` (revisions, non-BMP ids), 150 ini texts (`parseIniCodes`), every game of `dolphin_codes.json` (964, compared by SHA-256 of the result's JSON) and 6 short ids, `recommendedCodes` of the real and 2 made tables with `recommendedKey`, 5 `ownDolphinCodes` over two User folders (an ini of invalid UTF-8), 101 database texts, 80 combinations (`codeLists`, `startingCodes`, `updateRecommended` against 5 tables, 320 changed lists), 60 `cleanCodes` |
| `card_codes.ts` | `src/card_codes.rs` | 4 / 6 whole; the other 2 call `mods_manager.ts`' `withCardCodes` (their `activeCardCodes` lines are here, the rest with the manager) | `codes.json.gz`: 7 FAT32 cards (upper and lower case names, mod folders with and without gc.txt, empty folders): `findCardCodesets`, `readCardCodesets` for two games, 24 extractions (the files' SHA-256 or the error and what is left), a missing card (Node's text), `isCardCodesGame`, `sameCardCodeset`, `activeCardCodes` / `cardCodesKey` of builds |
