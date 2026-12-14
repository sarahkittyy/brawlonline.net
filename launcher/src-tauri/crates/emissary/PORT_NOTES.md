# ppo-emissary: `src/dolphin/emissary`

EmissaryRecomp: the native build of the game the launcher offers beside the emulator. One Rust
module per TypeScript file, with the file's name. `api.ts` is the page's half and is not ported.

## Order of the work

1. `types.ts` -> `types.rs` (first: Project Punch's crate uses `EmissaryFallback`).
2. `host_cpu.ts`, `close.ts`, `update_watch.ts` (small, pure or with stand-ins).
3. `launch.ts` (config files, the card's codes, the Brawl save link).
4. `emissary.ts` (releases, downloads, unpacking, the program folders, state).
5. `ipc.ts` + `setup.ts` (endpoints, events, the auto-update and the update watch).
6. Golden files: the pure functions; the files the module writes; the endpoints.

## Ported

| TypeScript | Rust | Tests ported / total | Golden cases |
|---|---|---|---|
| `types.ts` | `types.rs` | no test file | - |
| (JSON.stringify's numbers) | `js_number.rs` | - | - |
| `host_cpu.ts` | `host_cpu.rs` | 4 / 4 | - |
| `close.ts` | `close.rs` | 6 / 6 | - |
| `update_watch.ts` | `update_watch.rs` | 7 / 7 | - |
| `launch.ts` | `launch.rs` (+ `fsx.rs`: junctions, unlink of a folder link, `mtimeMs`) | 9 / 9 of launch.test.ts, and 9 of emissary.test.ts that test it | - |
| (the errors thrown) | `error.rs` | - | - |

## Left

`emissary.ts`, `ipc.ts`, `setup.ts`; golden files.

## How other crates use this

- `types::EmissaryFallback` (Project Punch's `ipc.ts` / `types.ts`, `dolphin/types.ts`), `EmissaryJob`,
  `EmissaryState`, `EmissaryStatus`, the constants (`EMISSARY_REPO_URL`, `EMISSARY_AUTHOR`).
  `EmissaryFallback` serializes as the TypeScript's union: `{ "reason": "status", "status": "needsDisc" }`,
  `{ "reason": "noOnline" }`, `{ "reason": "noMods" }`, `{ "reason": "updateFailed", "message": "..." }`.
- Numbers the TypeScript keeps as JavaScript numbers (sizes, progress, the protocol) are `f64`
  written by `js_number` (a whole number without `.0`, as `JSON.stringify`).

## Needs from others

- `codeFolders(folder)` of `mods/plus_family.ts` (ppo-dolphin-mods, not committed yet): launch.rs takes it as
  `launch::CodeFolders` (`Arc<dyn Fn(&str) -> Vec<String>>`); pass `ppo_dolphin_mods::plus_family::code_folders`.

## Looks wrong in the original

- `close.ts` `closeEmissary` off Windows: the default `ask` is `Promise.resolve(void process.kill(p, "SIGTERM"))`,
  so a `kill` that throws (the process already gone: ESRCH) throws before the promise exists, past `.catch`,
  and `closeEmissary` rejects instead of logging "could not ask it to close". Ported as it is:
  `close_emissary` returns `Err(CloseError)` then.
- `launch.ts` `prepareEmissaryLaunch` copies the save template with `fs.cp(..., { recursive: true })`
  (force, no errorOnExist); the port uses `ppo_common::node_fs::cp_recursive` (errorOnExist, no force).
  The destination was removed just before, so nothing differs.

## Deviations

(none)
