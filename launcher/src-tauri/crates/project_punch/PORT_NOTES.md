# ppo-project-punch: port notes

The port of `launcher/src/dolphin/project_punch/` (Project Punch: its release from GitHub, its own
SD card, the endpoints). One Rust module per TypeScript file, with its name. Kept current with
every commit.

`error.rs` is not a file of the TypeScript: `ProjectPunchError`, `ProjectPunchCancelled` and what
comes from below, with `String(err)`. `api.ts` is the page's half: not ported.

## Ported

| TypeScript | Rust | Tests ported / total | Golden cases |
| --- | --- | --- | --- |
| `types.ts` | `src/types.rs` | (no tests) | - |
| `project_punch.ts` | `src/project_punch.rs` | 12 / 12 (`tests/project_punch.rs`: "helpers" 4, "ProjectPunch" 8) | none |
| `ipc.ts` | `src/ipc.rs` | (channel names) | - |
| `setup.ts` | `src/setup.rs` | no TS tests; no Rust test of its own | no golden of the real setup.ts |

## What is left

- A test of the endpoints through the registry, and a golden running the real setup.ts.

## Needs from others

- `setup::PunchDolphin` (the Dolphin manager): `netplayFolder()`, `plainSdCardImage()`,
  `pplusReleaseVersion()`, `removeCardWithEmissaryLinks(card, () => pp.remove())`,
  `launchProjectPunch(card, onClosed)` (its answer `{ emissaryFallback? }` passed on as a
  `serde_json::Value`: `EmissaryFallback` is ppo-emissary's).
- `PunchSetup::env` / `is_packaged`: `process.env` and `app.isPackaged` for `readTestMode` and
  `PPO_PROJECT_PUNCH_TAG`.

## How other crates use this

- `setup::setup(registry, events, PunchSetup)` gives a `PunchHandle`; `project_punch()` is the store
  of the netplay folder now.

## Looks wrong in the original

- Nothing found.

## Deviations

- The fetch is ppo-common's `Transport` (Node's fetch); an abort is a select on the request and on
  each piece of the body, where the original hands the signal to fetch.
- `await res.json()` of a body that is not JSON: the error text in `latestError` is serde_json's,
  not V8's `SyntaxError` text.
- The zip is read with ppo-dolphin-install's `StreamZip` (node-stream-zip's port); entries are in
  central directory order (`Object.values` of node-stream-zip's map would put names that are
  array indexes first; a release has none).
- The progress throttle (150 ms) is kept inside `ProjectPunch` (`progress`), not a
  `throttleProgress` closure.
