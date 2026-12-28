# Brawl Online Launcher

Desktop launcher for Brawl Online, rollback netplay for Super Smash Bros. Brawl and its mods: log in, get a connect code, press Play to start our Dolphin build with Project+, play Ranked and Unranked, rooms, tournaments and other games, watch live games, browse replays, and change settings.

The product is called Brawl Online (it was "PlusOnline" while the name was a placeholder). The names and the service hosts are configuration in `src-tauri/crates/common/src/product.rs` (`brawlonline.net` by default: website, accounts API and update feed on the apex, matchmaking on `mm.brawlonline.net`).

The page began as a fork of the [Slippi Launcher](https://github.com/project-slippi/slippi-launcher) by Project Slippi, with its git history kept. See [NOTICE](NOTICE) for attribution and [PPLUS_PORTING.md](PPLUS_PORTING.md) for what changed and why.

## How it is built

- `src-tauri/`: the app, in Rust on [Tauri](https://tauri.app). The window is the system's web view (WebView2 on Windows, WKWebView on macOS, WebKitGTK on Linux). Every service the page uses (accounts, Dolphin, replays, settings, the social stream, the launcher's own update) is a crate under `src-tauri/crates/`. See [src-tauri/README.md](src-tauri/README.md).
- `src/renderer/`: the page, React and TypeScript.
- `src/tauri/bridge/`: the script that runs in the page before its own and gives it `window.launcher`, the API the page calls (`src/main/preload.ts`); every call goes to the app's Rust handlers. `src/*/ipc.ts` and `src/*/api.ts` name the endpoints and their payloads.

## Game assets are never bundled

The launcher's look comes from the player's own copy of Super Smash Bros. Brawl and Project+ SD card. At first run, after a disc is chosen, it extracts menu frames, fonts, stock icons and two sound effects into a local cache (`src-tauri/crates/brawl_assets`, `src-tauri/crates/game_assets`). Until then it shows a plain, unstyled fallback. Nothing from the game is committed or distributed; `.asset-cache/` is gitignored.

## Development

Needs Node 20+, Git and Rust (stable, through rustup). On Linux also WebKitGTK 4.1 and its build dependencies (see `src-tauri/packaging/linux/README.md`).

```sh
npm ci
npm run build          # the bridge, the page and the translations (needed before running the app or the tests)
npm start              # npm run build, then the app in development mode (cargo run)
npm run typecheck
npm run lint
npm test               # the page's tests (vitest)
cargo test --manifest-path src-tauri/Cargo.toml --workspace
npm run storybook      # the page's components
```

A change in `src/` needs `npm run build` again; the app reads the built page from `release/app/dist/renderer` and the bridge once, when its window is made.

Development profiles live in `<appData>/Brawl Online-dev` (`%APPDATA%\Brawl Online-dev` on Windows); an installed launcher uses `<appData>/Brawl Online`. On start, a folder left from the placeholder name (`PlusOnline-dev`, or `PlusOnline` when installed) is renamed to the new one if the new one does not exist yet. `PPO_USER_DATA_DIR` picks another profile folder (use a scratch one for tests), and `PPO_REMOTE_DEBUGGING_PORT` opens the page to a debugger.

Development defaults (all overridable, see `.env.example`):

| What | Default in development | Override |
|---|---|---|
| Accounts API | `https://brawlonline.net` | `PPO_ACCOUNTS_URL` (e.g. `http://127.0.0.1:8080` for `server/`, or the local staging servers of `tools/staging/staging.py`) |
| Dolphin executable | `../dolphin/build/release/x64/Binaries/Dolphin.exe` | Settings > Dolphin, or `PPO_DOLPHIN_PATH` |
| Dolphin User folder seed (P+ launcher DOLs, `Wii/sd.raw`) | `../run/template-user` | `PPO_DOLPHIN_USER_TEMPLATE` |
| Disc files for asset extraction | `../game/rev1-extract/DATA/files` if present, else the chosen ISO via DolphinTool | `PPO_DISC_FOLDER` |
| Asset cache | `./.asset-cache` | `PPO_ASSET_CACHE` |

## Packaging

`src-tauri/packaging/<platform>/` makes the installers: an NSIS installer on Windows, a signed and notarized DMG and zip on macOS (arm64 and x64), and an AppImage on Linux (x64 and arm64). electron-builder (`electron-builder.json`) packs the app's folder into them, so installed launchers find their updates in the same feed format (`latest.yml`, `latest-mac.yml`, `latest-linux.yml`). CI (`.github/workflows/client.yml`) builds and publishes them on every push to main; a run started by hand on another branch is a dry run that publishes nothing.

```sh
npm run package:win:folder     # Windows: the unpacked app in release/build/tauri/win-unpacked
npm run package:win            # Windows: the installer
```

To try a build on your own machines against the production servers before players get it, `tools/ci/preview.py` builds the Windows installer, the macOS DMG and the Linux AppImages (x64, arm64) of main in CI without publishing them.

## License

GPL-3.0, like the Slippi Launcher. See [LICENSE](LICENSE).
