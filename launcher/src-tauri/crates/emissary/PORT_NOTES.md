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

## Left

`launch.ts`, `emissary.ts`, `ipc.ts`, `setup.ts`; golden files.

## How other crates use this

- `types::EmissaryFallback` (Project Punch's `ipc.ts` / `types.ts`, `dolphin/types.ts`), `EmissaryJob`,
  `EmissaryState`, `EmissaryStatus`, the constants (`EMISSARY_REPO_URL`, `EMISSARY_AUTHOR`).
  `EmissaryFallback` serializes as the TypeScript's union: `{ "reason": "status", "status": "needsDisc" }`,
  `{ "reason": "noOnline" }`, `{ "reason": "noMods" }`, `{ "reason": "updateFailed", "message": "..." }`.
- Numbers the TypeScript keeps as JavaScript numbers (sizes, progress, the protocol) are `f64`
  written by `js_number` (a whole number without `.0`, as `JSON.stringify`).

## Needs from others

(none yet)

## Looks wrong in the original

(none yet)

## Deviations

(none)
