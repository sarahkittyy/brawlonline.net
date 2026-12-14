# ppo-dolphin-mods: port notes

The port of `launcher/src/dolphin/mods/`, without `mods_manager.ts`, `setup.ts`, `ipc.ts` and
`api.ts` (the manager and its endpoints: the next package, in this same crate). One Rust module
per TypeScript file, with its name. Kept current with every commit.

## Order

1. `types`, then what Emissary, Brawlback and games need first: `plus_family`, `controllers`,
   `online_release`. (done)
2. Hashing: `build_hash_text`, `build_hash`, `code_keys`, `sd_hash`.
3. Leaves of files: `wad`, `save_import`, `gc_save`, `template_saves`, `room_save`, `room_files`.
4. Codes: `code_rules`, `codes` (+ `dolphin_codes.json`, `recommended_codes.json`, read from
   `src/` with `include_str!`), `card_codes`.
5. Cards: `netplay_menu`, `netplay_stages`, `room_stage`, `stage_substages`, `sd_listing`,
   `one_card`, `mod_textures`.
6. The rest: `disc_info`, `folder_import`, `known_builds`, `room_match`, `search_room`, `mods_args`.

`dolphin_codes_cli.ts` is a development tool (it makes `dolphin_codes.json`); the launcher never
runs it. Not to be ported.

## Ported

| TypeScript | Rust | Tests ported / total | Golden cases (`tests/golden/leaves.json`) |
| --- | --- | --- | --- |
| `types.ts` | `src/types.rs` | none in the original (2 unit tests of the port: absent/null/value fields, `isVirtualConsole`, `defaultController`) | 352 `isVirtualConsole` / `defaultController` cases |
| `plus_family.ts` | `src/plus_family.rs` | 13 / 13 | the builds list; 47 `gameKey`; 9 `codeFolders`; 112 `plainBuildName`; 87 replays (29 game builds by 3 releases: `replayModBuild`, `replayModName`, `replayPlaysOn`); 8 releases; 4 plugin/card paths; 56 `plusFamilyGameSettings`; 11 cards made from file lists: 216 `cardKey`, 156 `identifyPlusFamilyCard` with mm's table and with each build given the card's key (594 more) |
| `controllers.ts` | `src/controllers.rs` | 4 / 4 | 26 `deviceLabel` (Kelvin sign, full-width digits, unsafe integers); 80 User folders of random `Dolphin.ini`, `GCPadNew.ini`, `WiimoteNew.ini` |
| `online_release.ts` | `src/online_release.rs` | 4 / 4 | 240 `onNewestRelease`, one `catalogGamesFirst` of 12 |

Helpers: `src/hash.rs` (hex digests), `src/serde_js.rs` (`x?: T | null` as `Option<Option<T>>`).

Golden files are made from `launcher/` with
`node src-tauri/tools/golden/run.js src-tauri/crates/dolphin_mods/tests/golden/<name>.golden.ts > src-tauri/crates/dolphin_mods/tests/golden/<name>.json`
(set `TMP`/`TEMP` to the scratch folder: the scripts make SD card images). Windows paths.

## What is left

Steps 2 to 6 above: `build_hash_text`, `build_hash`, `card_codes`, `code_keys`, `code_rules`,
`codes`, `disc_info`, `folder_import`, `gc_save`, `known_builds`, `mod_textures`, `mods_args`,
`netplay_menu`, `netplay_stages`, `one_card`, `room_files`, `room_match`, `room_save`,
`room_stage`, `save_import`, `sd_hash`, `sd_listing`, `search_room`, `stage_substages`,
`template_saves`, `wad`, with their tests and golden files.

## Needs from others

- `@accounts/types`' `PublicModRoom` (in `ModsJoinByCodeResult`'s `no-game`): not in
  `ppo-accounts`; here a `serde_json::Value` passed along.
- `OnlineGameLaunchResult`, `PlusFamilyLaunchResult` are `ppo-dolphin-base::types`' (re-exported
  from `types`).

## How other crates use this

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
- `online_release`: `catalog_games_first(builds, |b| catalog_id)` for any item type,
  `catalog_builds_first(&[ModBuild])`; `on_newest_release(&build, catalog_id, Option<&CatalogNewest>)`.

## Looks wrong in the original

Nothing so far.

## Deviations

None.
