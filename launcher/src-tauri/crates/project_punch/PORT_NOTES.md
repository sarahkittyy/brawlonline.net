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
| `project_punch.ts` | `src/project_punch.rs` | 15 / 15 (`tests/project_punch.rs`: "helpers" 6, "ProjectPunch" 9) | `tests/golden/project_punch.json.gz`: `parseRelease` of 45 GitHub answers (every field wrong in turn), `cardPathOf` of 27 names, `patchBootToTraining` and `addMenuPadCodes` of 23 codesets, MENU_PAD_CODES; and the steps below through the real setup.ts |
| `ipc.ts` | `src/ipc.rs` | (channel names) | - |
| `setup.ts` | `src/setup.rs` | no TS tests | `tests/golden/project_punch.json.gz`: the real setup.ts with Electron, the Dolphin manager and GitHub (`fetch`) stood in for, 118 steps on P+'s cards made by makeEmptyFat32Image and fat32_writer: every channel; GitHub answering 404, HTML, nothing, no release, an error, a BOM; a fresh card, a reinstall, an update keeping what the game wrote, Play (with EmissaryRecomp's fallback, failing, closed), installs refused while it plays, 19 zips (damaged in every way node-stream-zip reports, duplicates, index names, too many or too large files, stored), a wrong sha256 or size, the download failing or cancelled, a new P+ release, P+'s card missing or with codesets it cannot change, a move of the netplay folder, the tag in test mode and where it does not apply; answers as the bridge sends them, states sent, calls of the Dolphin manager, requests to GitHub, log lines, the folder (manifest.json as text) and every file on the card |
| `setup.ts` (payloads) | `src/setup.rs` | - | `tests/golden/payload.json` (`tests/golden_payload.rs`, a binary of its own): the real setup.ts on 72 payloads, GitHub answering 404 and no P+ card: every channel given no payload, null, a number, a text, a list, a boolean, a BigInt, a Date, `{}`, an extra field and an extra BigInt, and getState's `refresh` as each of 17 values; answers as the bridge sends them or the rejection's text, states sent, calls of the Dolphin manager, requests to GitHub, log lines |

File deletes and renames are libuv's (ppo-common's `node_fs`): `rm` (with force, and recursive) is `node_fs::rm`,
the manifest's and the card's renames `node_fs::rename` (MoveFileExW: EPERM on a held or read-only target, where
Rust's POSIX rename replaced it). Rust's delete freed at once the name of a file another program holds open shared
for delete, where libuv leaves it pending: `tests/project_punch.rs`'s
`does_not_remove_project_punch_while_another_program_holds_its_card_open` (not in the original's tests) failed with
it.

Main's 81f10c987 (bug report #727), ported after the port: MENU_PAD_CODES gained the button take-over on Training's
character select (`take_over_codes`, after #613's `first_port_codes`), `older_menu_pad_codes` (OLDER_MENU_PAD_CODES)
and `MAX_BOOST_CODESET`; `add_menu_pad_codes` replaces an older launcher's codes at the codeset's end and refuses a
codeset the codes would push past it; Play's warning has the new text. Its three new cases are ported, and both
goldens made again from the merged TypeScript: `project_punch.json.gz` differs from before only in the codes, the
cards' codesets that hold them and that warning; `payload.json` came out the same (no P+ card there), so the
`.darwin` / `.linux` copies stand.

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

## Timing the goldens leave out

- Progress reaches the page at most every 150 ms of the computer's clock: the golden checks each
  kind of state sent without its `job`, and the last state whole. Times are written "<time>".
- The bytes of P+'s card images: the FAT writers put the clock in the entries (their files are
  compared, and every file on Project Punch's card).
- The `signal` the original hands the download's fetch (the port's abort is a select).
- A state the install asks for without waiting (`void this.emit()`) reads `job` and `lastError`
  after its three file calls, so which values it carries depends on how many file calls the install
  makes meanwhile: none for a damaged download (the progress state carries the error), seven, one
  after the other, before a zip that cannot be read is recorded (the progress state has none). The
  port makes the same trips there (`write_file_in_three_calls`, and `read_zip` opens, asks the size
  of and closes the zip's file around the read); with two, the endpoints golden at times sent one
  kind of state fewer (steps 47, 61, 63).

## Looks wrong in the original

- node-stream-zip keeps the file of a zip it cannot open (Bad archive, a damaged central directory, a
  malicious name) open: the download folder cannot be deleted while the launcher runs, and a Remove
  afterwards fails with EPERM. The port closes it (see Deviations).

## Deviations

- The fetch is ppo-common's `Transport` (Node's fetch: since package 27 ppo-http's undici, so the release API
  and download requests leave byte for byte as the original's, `Accept` and `User-Agent` in their case and order); an abort is a select on the request and on
  each piece of the body, where the original hands the signal to fetch.
- A zip that cannot be opened is closed again (node-stream-zip leaves its file open): after such a
  download the original cannot delete its download folder or, from then on, Remove Project Punch
  (EPERM) until the launcher restarts; the port can. The goldens leave that folder out.
- `readTestMode` throws on a malformed test switch (`PPO_HARNESS_PORT=x` with test mode on): the
  original's endpoints then reject with that error; the port takes test mode as off. Only a
  developer's environment can tell.
- The progress throttle (150 ms) is kept inside `ProjectPunch` (`progress`), not a
  `throttleProgress` closure.
- The endpoints take any payload, as setup.ts's handlers did: getState destructures `refresh`
  (no payload is V8's TypeError, a primitive's is undefined) and takes its truthiness; after a
  handler answered, a BigInt anywhere in the payload rejects with utils/ipc.ts's "Do not know how
  to serialize a BigInt", once what the handler did is done. The handlers are registered with
  `Registry::handle_wire`, so a null payload is null, not undefined: getState given null rejects
  with the original's "of 'object null' as it is null." (tests/golden_payload.rs compares the
  five null steps with the original's own; before, step 1 differed).
