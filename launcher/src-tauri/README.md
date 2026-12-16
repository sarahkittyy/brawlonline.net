# The launcher app (Rust, Tauri)

Everything the launcher does outside its page: the window, the page's endpoints, the services
behind them, and the packages. The page itself is `../src/renderer` (React); see `../README.md`
for building and running.

## How it fits together

```
launcher/
  src/renderer/         the page (React)
  src/main/preload.ts   the API the page calls (window.launcher)
  src/*/ipc.ts          the endpoints' names and payloads: the contract between page and app
  src/*/api.ts          the page's half of each endpoint
  src/tauri/bridge/     the script run in the page before its own: preload.ts over Tauri's IPC
  src/tauri/codec.ts    values JSON cannot carry (undefined, Date, bytes), both ways
  src-tauri/
    app/                the app: window, app:// and game-asset:// pages, call routing, the
                        services the crates ask of the app (app/src/host/)
    crates/ipc/         Registry (handlers), Events (to the page), js (undefined, dates, bytes)
    crates/core/        AppInfo (name, version, folders), Scope (the log)
    crates/<module>/    one crate per module: accounts, settings, dolphin*, replays, social,
                        spectate, emissary, project_punch, brawlback, game_assets, main, ...
    packaging/          the installers per platform (win, mac, linux)
```

Every call from the page (`ipcRenderer.invoke(channel, payload)` in the bridge) reaches
`app/src/host.rs`, which gives it to the endpoint's handler in the `Registry`; events go to the
page through `Events`. Each crate registers its handlers in its `setup`, and
`app/src/install_modules.rs` makes the modules in order and hands the managers from one to the
next (the settings and the Dolphin manager are shared). What a crate needs from the app (dialogs,
notifications, the window, processes) it asks through a trait that `app/src/host/services.rs`
implements, so every crate builds and is tested without Tauri.

`app/src/main.rs` is the start: the first steps (`ppo_platform::startup`: profile folder, log,
single instance), the modules, then the app and its window (`window.rs`). `life.rs` holds what
happens once the app is ready and at quit; `shutdown.rs` runs the quit's steps in order.

### Data from earlier launchers

Launchers before this one stored the profile in the formats of their own stack, and installed
launchers update into this one in place, so it reads and keeps those formats: the Settings file
(`crates/settings`), the stored logins (`crates/accounts`, encrypted with the system's key store
as before), the page's localStorage (`app/src/legacy_storage.rs` and `leveldb.rs` read the old
LevelDB once), and the same profile folders and update feeds.

## Building and testing

All from `launcher/`:

```
npm run build                    # the page and the bridge (again after changing src/)
cargo build --manifest-path src-tauri/Cargo.toml -p brawl-online-launcher
cargo test  --manifest-path src-tauri/Cargo.toml --workspace     # or -p <crate>
```

The debug build is `target/debug/brawl-online(.exe)`. Run it with a scratch profile and the page
open to a debugger:

```
PPO_USER_DATA_DIR=<scratch folder> PPO_REMOTE_DEBUGGING_PORT=9333 target/debug/brawl-online.exe
```

For anything that logs in or writes, use the local staging servers (`tools/staging/staging.py`),
never production. The harness drives the built launcher too (`harness/ppharness/e2e_launcher.py`,
`PPO_LAUNCHER_EXE`).

Crates are tested on their own: unit tests, and golden files under `crates/<crate>/tests/` that
fix answers, file formats and request bytes the servers and the game depend on.

## Packaging

- Windows: `packaging/win/package.mjs` (`--build` the app, `--folder` the unpacked app,
  `--installer` the NSIS installer and `latest.yml`). `packaging/win/RELEASE_TESTS.md` lists the
  checks of an update on a second PC.
- macOS: `packaging/mac/package.sh` in CI (Developer ID signed and notarized DMG and zip, arm64),
  `packaging/mac/package.mjs` for a local `.app`. See `packaging/mac/README.md`.
- Linux: `packaging/linux/package.mjs`, an AppImage (x64 and arm64) with the system's WebKitGTK
  4.1 when present, else its bundled copy. See `packaging/linux/README.md`.

`.github/workflows/client.yml` builds all of them; `.github/scripts/check-package.sh` checks each
package before it is published. Its `preview` input (and `tools/ci/preview.py`) builds every
platform's package of a commit (Windows, macOS, Linux x64 and arm64) as a dry run, to try before a
release.
