# ppo-accounts: the port of `launcher/src/accounts`

Status: ported (Windows). macOS and Linux system code is written but has never been compiled or
run (see [What is left](#what-is-left)).

`cargo test -p ppo-accounts`: 44 tests pass (15 unit tests, 17 of accounts.test.ts, 6 wire, 1
endpoints, 3 beside the real Electron, 1 prefetch order, 1 session race).

## What is ported

| TypeScript | Rust | Notes |
|---|---|---|
| `types.ts` | `src/types.rs` | `Js` (a value that may be `undefined`), `AccountsErrorBody`, `AccountsResult` and `result_value` (the page's shape, `undefined` tagged as the bridge sends it), `BugReportSent`, `LauncherSearchStatus`, the four query structs. Everything else in types.ts is a type the main process only passes along: kept as `serde_json::Value` (key order and unknown fields survive). `AccountsError`, `SESSION_EXPIRED_CODES` and the `AccountsApi` interface are the page's (api.ts, renderer): not ported. |
| `config.ts` | `src/config.rs` | `resolve_service_urls(env)`; `service_urls_value` writes the keys in resolveServiceUrls' order (not `defaultServiceUrls`'). |
| `client.ts` | `src/client.rs`, `src/fetch.rs` | Every method (paths, query strings via URLSearchParams' encoding, bodies' key order, `rulesetForServer`), the error codes, `retryAfter`, the 15 s and 5 min limits. fetch.rs is Node's fetch as the client uses it: the headers it adds and their order, the URLs and header values it refuses with their texts, redirects, the two meanings of the timeout. The request itself goes through `ppo-http`'s undici (`ppo_common::node_fetch::global()`, Node's global dispatcher, unless `Client::with_http` gives another): the head, pooling, TLS and errors are Node's as that crate writes them, no longer reqwest made to look like it. |
| `session_store.ts` | `src/session_store.rs` | `sessions.json` in the profile folder, same name, format and bytes (`JSON.stringify(_, null, 2)`, JavaScript's key order for numeric uids), written through `sessions.json.tmp` with mode 0600, read synchronously at start; `enc:`/`plain:` and every decoding error's log line. |
| Electron's `safeStorage` | `src/safe_storage/{mod,os_crypt,windows,mac,linux}.rs` | `SafeStorage` with safeStorage's checks and error texts over an `OsCrypt` per system (below). |
| `accounts_manager.ts` | `src/accounts_manager.rs` | All 55 methods, `prefetchAtStart` with `START_ANSWER_MS`, the 401 that forgets a session, what a call does before its first `await` done when it is called. |
| `ipc.ts` | `src/ipc.rs` | The 50 channel names. |
| `setup.ts` | `src/setup.rs` | `setup(registry, events, AccountsSetup) -> Accounts`. |
| `api.ts` | - | The page's half: read for how answers are used, not ported. |

### Tests and golden files

- `accounts.test.ts`: 17 of 17 cases, in `tests/accounts.rs` under the same names (snake_case),
  against a real HTTP server in place of the fake `fetch` (on Windows behind a named pipe, the
  client given a fetch with `socketPath`: `tests/common/mod.rs`; elsewhere on 127.0.0.1), with the
  test's reversible cipher.
- `tests/golden/wire.golden.ts` -> `wire.json`, replayed by `tests/wire.rs`: the TypeScript
  manager and client with Node's fetch against a raw TCP server. 109 calls (all 56 manager methods
  and `client.userJson`, with odd and missing arguments) send the same request line, headers in
  the same order and body bytes, and give the same result and sessions file; 78 answers (statuses,
  non-JSON, other shapes, error bodies, 429 waits, compressed and chunked bodies) read by 25
  methods = 1950 readings; 53 failures (no listener, connections closed or cut, URLs and tokens
  fetch refuses, redirects; 4 of them wait for the 15 s limit). `every_endpoint_is_its_method`
  sends the 91 of those calls that have an endpoint through the endpoint instead (49 endpoints).
  The former reqwest client already sent these heads byte for byte; after the move to `ppo-http`
  one case failed ("308 on an upload of nothing": Node sends an empty PUT body again, ppo-http
  refused it as a detached buffer) until ppo-http was fixed.
- `tests/golden/endpoints.golden.ts` -> `endpoints.json`, replayed by `tests/endpoints.rs`: the
  real `setupAccountsIpc` with Electron and electron-log stood in for. 9 groups (environment,
  platform, test mode, sessions.json of every kind), 107 steps through all 50 channels, payloads
  with keys in other orders, missing, extra and of other types. Compared per step: the requests,
  the answer as the bridge writes it, the log lines, sessions.json; per group: the setup's log line
  and the returned service URLs.
- `tests/electron_live.rs` with `tests/golden/safe_storage.probe.js`, run by the launcher's own
  Electron 34 (`node_modules/electron/dist/electron.exe`, `app.setPath("userData", <scratch>)`),
  Windows only; skipped with a line on stderr when that Electron is not installed.
- `tests/golden/payload.golden.ts` -> `payload.json`, replayed by `tests/golden_payload.rs`:
  3,300 steps over the 50 channels, no player signed in, a server answering 503. The whole
  payload of every odd shape (no payload or null is V8's destructuring TypeError naming the
  handler's first field, a BigInt or a cycle anywhere is utils/ipc.ts's `JSON.stringify` error
  after the work), then each field given every kind of tools/golden/payload_cases.ts (KINDS and
  ODD_KINDS) with the others as the base: `String()` of a Date, RegExp, wrapper, NaN or BigInt in
  a path or query, `undefined` and NaN left out of a query or `game`, a request body's
  `JSON.stringify` throwing for a BigInt or a cycle before any request is made, and
  `undefined.email` for signUp's `req`. `Js` reads the bridge's tags as the values they stand
  for (`Js::js`). Before: 183 of the 3,300 differed. Its Dates are compared without the zone's
  name (V8 writes ICU's long name, the port the IANA name), in the request lines' encodings too.
- `tests/prefetch_order.rs`: `prefetch_at_start` 20 times on a 4-thread runtime against the same
  stand-in (a named pipe on Windows); the public user's request is accepted and read before `me`'s every time.
  `tests/golden/prefetch_order.probe.ts` (not a golden: it prints a tally) runs the original the
  same way: 40 runs of 40 in that order. The stand-in server runs on a thread of its own with a
  one-thread runtime (as the probe's Node server on its one loop), so it records requests in the order
  their bytes came; on the test's 4-thread runtime it recorded the second connection's request first
  in about 1 round of 30 (28 of 800; 20 of 40 runs failed), with the first's bytes written before the second
  connection was made. The two requests run as one task taking each up in the order of what it waited
  for (the event loop's order), `me` first with the session's `await` as a turn (`SessionStore::get`),
  and a pipe connection is taken up through the driver (libuv reports it as a pending request): with
  the two requests as two tasks of the runtime, or the pipe taken as connected at once, `me`'s request
  went first in 2 of 40 to 60 runs.
- On TCP, and why: `tests/wire.rs` (its cases reach two servers and a port nothing listens on, and
  its endpoint cases, like `tests/endpoints.rs` and `tests/golden_payload.rs`, go through setup.ts'
  client, which takes the process's fetch). Connections of the PC these tests are developed on to
  itself stop getting through for minutes at a time: `wire.rs` runs a case that differs again only
  when `ppo_common::testing::loopback`'s watcher saw a connection not get through while it ran or
  fewer requests arrived than the TypeScript's sent (at most 3 times, each printed with its reason;
  until 2026-12-14 any case that took 2 s or more was run again, up to 30 times); `endpoints.rs` and
  `golden_payload.rs` run whole again only on the watcher's word. In a run during such a stretch 4
  of wire.rs' cases were run again once and then passed.
- `tests/session_race.rs`: `set` and `delete` at once, 200 times: every run ends as one of the
  original's outcomes (tests/golden/session_race.probe.ts, run 400 times), and a failed rename
  does come (with the former one-save-at-a-time lock it never did: 2000 runs, the test failed).
- Unit tests: os_crypt's arithmetic (Windows AES-GCM, the CBC forms, Chromium's two fixed Linux
  keys), DPAPI, Local State's JSON and base64 as Chromium writes and reads them, Linux's desktop
  detection (28 environments), keyring choice and v10/v11 values, the session file's key order,
  version check and base64 as Node reads it, the client's query strings and `Retry-After`.

## The stored sessions

- **Windows** (verified): Chromium's os_crypt as Electron 34 has it: a 32-byte key kept in the
  profile's `Local State` as `os_crypt.encrypted_key` = base64("DPAPI" + CryptProtectData blob),
  values "v10" + 12-byte nonce + AES-256-GCM. `WindowsOsCrypt::init` reads the key and, when the
  profile has none (or one this Windows user's DPAPI does not open), makes one and writes
  `Local State` as Chromium writes it. Proved with the real Electron in scratch profiles
  (tests/electron_live.rs): 8 sessions Electron stored are read here and 8 stored here are read by
  Electron; in a profile this made first, Electron reads the sessions, leaves `Local State` byte
  for byte and what it stores next is read here; the DPAPI blob has Chromium's flag and
  description; safeStorage's messages for bytes that are not its own are the same; 16 states of
  `Local State` (no file, a key with and without `audit_enabled`, keys DPAPI does not open or of
  another kind, other settings beside the key, JSON that is no object, text that is no JSON) give
  the same availability, readable token and files as Electron.
- **macOS** (NOT VERIFIED, never compiled): `mac.rs`, key = PBKDF2-SHA1(Keychain password,
  "saltysalt", 1003 rounds), AES-128-CBC, "v10"; Keychain item service "<app name> Safe Storage",
  account "<app name> Key", a new random password stored when there is none.
- **macOS in test mode**: tokens kept as `plain:` (setup.ts's mock keychain rule), checked by the
  endpoints golden.
- **Linux**: `linux.rs`. Desktop detection, keyring choice (`--password-store`, else the desktop),
  "v11" under PBKDF2 (1 round) of the keyring's password, "v10" ("peanuts") read, no prefix = clear
  text: tested. The Secret Service keyring (the `secret-service` crate over D-Bus: attribute
  `application` = the app's name, a new random password stored with label "Chromium Safe
  Storage") is NOT VERIFIED, never compiled. KWallet is not ported (see Deviations).
- **`isEncryptionAvailable()` false** (no key on Windows, no keyring on Linux, a refused Keychain):
  tokens are stored `plain:`, an `enc:` one is not read (warn line, no session), as in the original.

## What is left

- Run `mac.rs` and the Secret Service half of `linux.rs` on a Mac and a Linux desktop beside the
  launcher's Electron in a scratch profile: each reads the other's tokens, whoever starts first.
  Both may not even compile yet (cross-checking was not possible here: `ring` needs a C
  toolchain for the target).
- KWallet (KDE) on Linux.
- A parity probe (`tools/parity/probes/accounts.js`), once the module is switched.
- Payloads, with a player signed in: tests/golden_payload.rs has no player signed in, so the
  endpoints that need a session stop there whatever their other fields hold; those fields' odd
  values are read only as endpoints.golden.ts's cases read them.

## Needs from others

The crate needs no other module's code: settings, Dolphin and the window are not used by
`src/accounts`. The app (package 22, `main/install_modules.ts`) wires it:

- `const { accountsManager, serviceUrls } = setupAccountsIpc();` ->
  `let accounts = ppo_accounts::setup(&mut registry, events, AccountsSetup { app, env, test_mode_active })`
  with `app` = the `AppInfo` (`app.getName()`, `process.platform`, `app.getPath("userData")`),
  `env` = `process.env` lookups, `test_mode_active` = `readTestMode(process.env, app.isPackaged).active`
  (when `readTestMode` throws `TestModeError`, `setupAccountsIpc` throws: the app's start has read
  the test mode before and failed already). On Windows `setup` reads or makes the profile's key in
  `Local State`: it must run before an Electron (the sidecar) starts on the same profile, or that
  Electron may write its own key over it as it quits.
- `void app.whenReady().then(() => { const uid = settingsManager.get().accounts.activeId; if (uid) accountsManager.prefetchAtStart(uid); })`
  -> after the window's app is ready, `if let Some(uid) = active_id { accounts.accounts_manager.prefetch_at_start(&uid) }`,
  called inside the tokio runtime (it spawns the two requests). The active account is read by the
  app from `ppo-settings` (`accounts.activeId`), not by this crate, as in the original.
- `ppo_common::constants::app_version()` for the user agent `brawl-online-launcher/<version>`
  (`${PRODUCT_SLUG}-launcher/${appVersion}`).

## How other crates use this

- `ppo-social` and `ppo-spectate`: `session_token` = `accountsManager.sessionToken(uid)` ->
  `{ let m = accounts.accounts_manager.clone(); move |uid: String| { let m = m.clone(); async move { m.session_token(&uid).await } } }`;
  `accounts_api` = `serviceUrls.accountsApi` -> `accounts.service_urls.accounts_api.clone()`.
- `ppo-main`'s `setup::AccountsForMain::send_bug_report(uid, req, logs)` =
  `accountsManager.sendBugReport(uid, req, logs)`: implement it in the app over
  `AccountsManager::send_bug_report(&uid_js, &req_js, logs)` with `uid_js` = `Js::of(uid)` or
  `Js::UNDEFINED` when the page sent none, `req_js` = the request as JSON in main/setup.ts's key
  order (`description`, `launcherVersion`, `platform`), `logs` = a closure whose error is the thrown
  error's message, and answer `result_value(&sent)`.
- `ppo-dolphin-mods` (dolphin/mods/setup.ts): `mod_room`, `upload_sd_listing`, `sd_listing`,
  `upload_room_save`, `room_save`, `rooms` on `accounts.accounts_manager`.
- `ppo-brawlback` (dolphin/brawlback/setup.ts makes its own store):
  `new SessionStore(path.join(userData, "brawlback-session.json"), mockKeychain ? null : safeStorage)` ->
  `SessionStore::new(user_data.join("brawlback-session.json"), (!mock_keychain).then(|| Arc::new(SafeStorage::for_app(name, user_data)) as Arc<dyn Cipher>))`
  (a second `SafeStorage::for_app` on the same profile reads the key the first one wrote).
- `ppo-main`'s updater (main/app_updater.ts imports `resolveServiceUrls`):
  `ppo_accounts::config::resolve_service_urls(env)`.

## Looks wrong in the original (ported as is)

- A service URL variable of only slashes (`PPO_UPDATES_URL=/`) resolves to `""`: `read()` checks
  for emptiness before it strips the slashes, and `??` keeps `""`. `PPO_ACCOUNTS_URL=/` gives an
  accounts API of `""` while the website falls back to the default host (`read()`'s `""` is falsy
  there).
- `void` endpoints answer `{ ok: true, value: undefined }` (`dismissCooldownNotice`,
  `twitchDisconnect`, `startSearch`, `cancelSearch`) where the others of the kind answer `null`
  (`resendVerification`, `setRulesetHidden`, `deleteRulesetDraft`, `logout`,
  `requestPasswordReset`). `twitchStreams` answers `undefined` (no list) when the server's body has
  no `streams`, `setRoomName` and `adminRenameRoom` `undefined` when it has no `name`.
- Two writes of `sessions.json` at once (a login while another account's 401 is forgotten) share
  the one `sessions.json.tmp`: the second rename can fail (ENOENT, `rename '<tmp>' -> '<file>'`)
  and that call answers an internal error; the file holds both changes. The port's saves are the
  same unsynchronized steps (mkdir, writeFile, rename, each on a worker thread, the text made after
  the mkdir). Which call fails, if one does, is the threads' race in both: 200 runs in a folder on
  E: gave both answered 166, `set` failed 16, `delete` 18 with the original
  (tests/golden/session_race.probe.ts) and 169, 11, 20 here (tests/session_race.rs).
- A stored token the session store cannot read (an `enc:` one where there is no cipher, as on a
  Mac in test mode after a run without it, an unknown encoding, a value that is no text) is kept in
  the file forever and logs a warning at every call for that account. An empty token (`plain:`)
  counts as no session and stays too.
- `accounts_requestPasswordReset` and `accounts_initNetplay`'s handlers return the promise
  without `await` (no difference to the page).

## Deviations

Each is a bug of the port until fixed or decided.

- Windows: a stored `enc:` value whose bytes are "v10" and 0 to 11 bytes more (3 to 14 in all:
  shorter than "v10" and the 12-byte nonce) ends the Electron process when it is decrypted; here it
  is a value that does not decrypt (the warning line, no session). Cannot be removed: the original
  does not answer, it crashes. Run with the launcher's Electron 34 in a scratch profile, one
  process per length (0, 1, 2, 3, 8, 9, 10, 11 bytes after "v10", 3 runs each): every run wrote
  `out_of_range was thrown in -fno-exceptions mode with message "basic_string"` on stderr and ended
  with exit code -1073740791 (0xC0000409) before `decryptString` returned; 12 to 16, 28 and 29
  bytes after it (3 runs each) threw "Error while decrypting the ciphertext provided to
  safeStorage.decryptString." and the process went on. What an outsider could tell: with such a
  token in `sessions.json` (only a hand-edited or damaged file has one) the original launcher
  closes with no log line the moment that account's session is read (at start, by
  `prefetchAtStart`, if it is the active account) and again at every start; the port starts, logs
  "Could not decrypt the stored session for <uid>; it will need a new login" and asks for a login.
- Linux on KDE (KWallet): Electron encrypts with KWallet's password; the port has no KWallet
  keyring, so it stores `plain:` tokens (Electron reads them) and cannot read the "v11" tokens
  Electron stored (the player logs in again once).
- A JavaScript `Error` in a log line is written `Error: <message>` without its stack (as
  `ppo-platform`'s log does for every crate). Not removed: the stack's lines (`    at ...`) name
  the original's bundled JavaScript files, lines and columns, which the port has none of.
