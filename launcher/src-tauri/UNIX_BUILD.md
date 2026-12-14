# The port on macOS and Linux

What the port's crates and the app do when built and tested off Windows. Round two, run on
2026-12-14: every crate of the workspace and the app. The full test runs are of commit 9be842763;
the Mac's copy was then brought to f7d5c50b7 (one test change, below) for the app's build and start.

## How it was run

- **macOS**: Apple M4 Max, macOS 27.2 (arm64), Rust 1.98.1, native, on the Mac's own copy
  (`git -c core.autocrlf=false archive HEAD launcher server/config .github/workflows`, the real
  workspace `Cargo.toml`, nothing excluded). `cargo test --workspace --no-fail-fast` with
  `ulimit -n 10240` (macOS's default of 256 open files makes `ppo-brawlback`'s tests fail with
  TooManyOpenFiles; Windows has no such limit) and `TZ=America/New_York`.
- **Linux**: Debian bookworm arm64 in Docker Desktop on the same Mac, as user 1000, the source in a
  volume. The image is `tauriport-linux:bookworm`: `rust:1-bookworm` (Rust 1.100.1) plus what Tauri
  needs to build on Linux (`libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev
  libjavascriptcoregtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev`,
  and `xvfb xauth dbus-x11`, unused so far). `cargo test --workspace --no-fail-fast -j 4`: with
  the default 14 jobs the 7.7 GB Docker VM ran out of memory compiling gtk (rustc killed).
- **Node stand-in**: the launcher's `node_modules` is not installed there. Tests that run the
  launcher's Electron as Node find Node 22 at the Electron path (macOS: a link at
  `node_modules/electron/dist/Electron.app/Contents/MacOS/Electron` to nvm's v22.21.1; Linux: the
  `tauriport-node` volume, `node:22-bookworm`'s v22.24.0).
- The copy into the Linux volume is made with `COPYFILE_DISABLE=1`: macOS's tar otherwise adds
  `._name` files, and `ppo-ipc`'s build script read `._ipc_invoke.toml` as a channel table.

## The table

Tests: passed / failed / ignored of the crate's whole `cargo test`, after the fixes below.

| crate | macOS builds | macOS tests | Linux builds | Linux tests |
|---|---|---|---|---|
| brawl-online-launcher (app) | yes | 83 / 0 / 0 | yes | 84 / 0 / 0 (one Linux-only test) |
| ppo-accounts | yes | 38 / 0 / 0 | yes | 38 / 0 / 0 |
| ppo-brawl-assets | yes | 96 / 0 / 0 | yes | 96 / 0 / 0 |
| ppo-brawlback | yes | 152 / 5 / 0 | yes | 152 / 5 / 0 |
| ppo-brawlback-inflate64 | yes | 7 / 0 / 0 | yes | 7 / 0 / 0 |
| ppo-common | yes | 195 / 0 / 0 | yes | 195 / 0 / 0 |
| ppo-core | yes | 1 / 0 / 0 | yes | 1 / 0 / 0 |
| ppo-database | yes | 97 / 0 / 1 | yes | 97 / 0 / 1 |
| ppo-dolphin | yes | 28 / 3 / 0 | yes | 28 / 3 / 0 |
| ppo-dolphin-base | yes | 208 / 0 / 0 | yes | 208 / 0 / 0 |
| ppo-dolphin-games | yes | 73 / 1 / 0 | yes | 73 / 1 / 0 |
| ppo-dolphin-install | yes | 185 / 0 / 0 | yes | 185 / 0 / 0 |
| ppo-dolphin-mods | yes | 254 / 7 / 0 | yes | 254 / 7 / 0 |
| ppo-emissary | yes (after a test fix) | 99 / 0 / 0 | yes (after a test fix) | 99 / 0 / 0 |
| ppo-game-assets | yes | 13 / 0 / 0 | yes | 13 / 0 / 0 |
| ppo-http | yes | 7 / 0 / 0 (after a test fix) | yes | 7 / 0 / 0 |
| ppo-ipc | yes | 11 / 0 / 0 | yes | 11 / 0 / 0 |
| ppo-main | yes | 141 / 0 / 0 | yes | 141 / 0 / 0 |
| ppo-platform | yes | 88 / 0 / 0 | yes | 88 / 0 / 0 |
| ppo-project-punch | yes | 14 / 1 / 0 | yes | 14 / 1 / 0 |
| ppo-replays | yes | 100 / 1 / 0 | yes | 100 / 1 / 0 |
| ppo-settings | yes | 30 / 0 / 0 | yes | 30 / 0 / 0 |
| ppo-social | yes | 87 / 0 / 0 | yes | 87 / 0 / 0 |
| ppo-spectate | yes | 30 / 0 / 0 | yes | 30 / 0 / 0 |

Totals: macOS 2037 passed, 18 failed, 1 ignored; Linux 2038 passed, 18 failed, 1 ignored. The app
builds with warnings only (an unused `Menu`/`Submenu` import in browser_windows.rs,
`show_download_dialog` unused off Windows, interprocess's deprecated split in sidecar.rs, unused
`Body` and `Served.reason`); Windows-only tests leave unused imports in `ppo-dolphin-base`,
`ppo-dolphin-install`, `ppo-dolphin-mods`, `ppo-replays`, `ppo-main`.

The table of round one (which tests are `#[cfg(windows)]`, which golden cases a runner lets
through as "not compared on this system (Windows' answer)") still holds for its 19 crates.

## The 18 failures

Each is a golden file made by running the TypeScript on Windows, compared without a "not
compared" let-through. Every difference read in them is an answer the original gives from a
Windows branch or with Windows' paths; none showed a port fault except the one fixed below
(mod_textures). They are the same 18 on both systems:

| crate | test | what differs |
|---|---|---|
| ppo-brawlback | card_build_golden `builds_as_the_original` | an error text names `<dir>/release.raw` (golden: `<dir>\release.raw`) |
| ppo-brawlback | install_golden (2) | separators; the bundled Dolphin's path and size (`usr/bin/project-plus-dolphin` on Linux, `Dolphin.app/Contents/MacOS/Dolphin` on macOS); video backend Vulkan where Windows' is D3D (brawlback.ts, match.ts) |
| ppo-brawlback | manager_golden | the same, plus a crash's exit code 5 where Windows' is 3221225477 (0xC0000005) |
| ppo-brawlback | endpoints_golden | "Timed out waiting for signedOut" at "the start ends the stored session", on both systems; not found (the test passes platform "win32"); the crate is being edited by others, so not looked into further |
| ppo-dolphin | golden_endpoints, golden_launch, golden_manager | separators; `launcherInstallFolder` is null off Windows, so the install-folder refusal steps differ; the Windows command line quotes the program (`-e "<...Launcher.dol>"`) |
| ppo-dolphin-games | golden_payload | separators |
| ppo-dolphin-mods | golden/main: folders, discs, mods_args, textures, hashes | Windows-style inputs given to POSIX path functions (`x\y\z - Dolphin\`, `C:\a\b.elf`, `C:\a=b\sd.raw`); separators |
| ppo-dolphin-mods | golden_endpoints, golden_manager | separators; `fs.readdir` order (libuv's byte order: `User` before `pplus`); ENOTDIR where Windows says ENOENT under a file; Linux's case rules (`user` and `User` are two folders); and refreshBuiltIn's log saying "Hashing Project+" before "Hashing Super Smash Bros. Brawl" (golden: Brawl first), on both systems: two hashings run at once and their order here is timing; what the original does on macOS/Linux is not known |
| ppo-project-punch | golden_payload | separators |
| ppo-replays | highlights_worker | separators (`<dir>/0.brep`) |

What it takes to make them pass: the runners' "not compared" let-through as round one gave the
others, or better, the scripts run on macOS and Linux (next steps). The brawlback and
dolphin_games payload tests were being changed by others during this run and were not touched.

## Fixes (commits)

1. **636aba7f7** `ppo-emissary`: a `#[cfg(unix)]` test compared a file mode with `assert_json_eq!`
   (a number, not JSON) and did not compile off Windows.
2. **a9e94bcbd** app: the host's shell calls off Windows as Electron 34's platform_util does them.
   macOS: `openPath` = NSWorkspace `openURL:` of the file URL ("Failed to open path"),
   `openExternal` = NSWorkspace `openURL:` ("Invalid URL" / "Failed to open URL"), `trashItem` =
   NSFileManager `trashItemAtURL:` (its error's localizedDescription), `showItemInFolder` =
   `selectFile:inFileViewerRootedAtPath:` (objc2-foundation / objc2-app-kit, macOS-only
   dependencies). Linux: xdg-open with `MM_NOTTTY=1` in the parent folder, waited, its exit code
   told as Electron tells it; `openExternal` xdg-email for mailto, not waited; `trashItem` with
   `ELECTRON_TRASH` or the desktop's program (kioclient5 / kioclient / trash-put / gvfs-trash /
   `gio trash`), as Chromium picks the desktop (tested). The bridge's `ppo:shell.*` calls and the
   menu's "open the settings folder" now use these calls on every system (before: the `open`
   crate, explorer.exe). **On Windows this changed too**: see "Found on Windows".
3. **965f149ea** `ppo-dolphin-mods`: `mod_textures` looked for `User\Load` with a backslash on every
   system, so off Windows a mod's textures were never found (now `User/Load` there); and libuv's
   readdir order (`sort_as_readdir`) in save_import, folder_import, one_card (folder names and the
   card copy plan) and template_saves.
4. **c2eee3005** `ppo-replays` batch_error test: files written in one clock tick got the same time
   on macOS (3 failures in 5 runs); 20 ms between writes.
5. **9be842763** `ppo-http` tests: the stand-in server's certificate was refused on macOS
   (ERR_CERT_AUTHORITY_INVALID): Apple wants a server certificate to say serverAuth and to last at
   most 825 days, even under an added root. It now has the serverAuth key use and lasts 800 days
   from yesterday. Windows' golden_electron passed after it.
6. **f7d5c50b7** `ppo-dolphin` golden_endpoints: its host made the real `installRosetta` call on
   macOS, which runs `osascript` to ask for an administrator's password and then
   `softwareupdate --install-rosetta`. **It ran on the Mac in both full macOS runs** (osascript
   ended with 1 from SSH, nothing was installed; no process was left). On macOS the test's host
   now answers 0, the golden's answer; elsewhere unchanged. Rerun on the Mac: the installRosetta
   step matches; the test still fails on separators only.

## The app on the Mac

Built (`cargo build -p brawl-online-launcher`) at f7d5c50b7 and started once in the Mac's logged-in
console session (from SSH with `open -n` on a minimal `.app` wrapper under the tauri-port folder,
`PPO_TEST_MODE=1`, `PPO_BACKEND=rust`, a scratch `PPO_USER_DATA_DIR`, the accounts, website,
updates, P+ versions, games catalog and Brawlback servers at `127.0.0.1:9`, `PPO_MM_HOST=127.0.0.1`,
an empty `PPO_EMISSARY_RELEASES` folder, the renderer and bridge copied from a Windows build into
`release/app/dist`). The page loaded in WKWebView: the log has the page's own lines (i18next
initialized, "Initializing app...", its replay search, its downloadDolphin and checkForUpdate calls
answered with errors), the database migrations ran and the replay index filled. Stopped by its PID
after about 20 seconds. Linux: built and unit-tested only (no display in the container).

Two things that run did that a probe must not:

- **It downloaded from GitHub.** On a profile without the P+ files the Dolphin manager fetches
  the pinned P+ release (`Project+.v3.2.1.Netplay.Windows.zip`) at once; `PPO_PPLUS_RELEASE` was
  not set. 147 MB came in before the stop; the part file was deleted. A next run must set
  `PPO_PPLUS_RELEASE` to a dead local URL, as PORT_NOTES' Windows runs do.
- It read the Mac's real replay folder (`~/Brawl Online`, the default off Windows) into the scratch
  database (read only, 6 replays). A next run should set `rootSlpPath` in the scratch `Settings`.

Also seen: `net::ERR_UNSAFE_PORT` for port 9 (blocked by the fetch, so a closed port that is not on
the unsafe list, e.g. 39, tells more); the playback Dolphin looked for at
`/dolphin/build/Binaries/Dolphin.app/...` (no bundled Dolphin given); "Dolphin User template not
found: /run/template-user".

## What is missing for macOS and Linux to run as Windows does

Each: what the original (Electron) does, and the next step.

1. **Web view settings.** Electron's webPreferences and session handlers (context menu, the keys
   it blocks such as reload, user agent, permission requests, autoplay, DevTools) have WebView2
   counterparts only. Next: the same settings through wry's WKWebView / WebKitGTK handles.
2. **Profile storage.** Electron keeps localStorage and the rest under the profile; WKWebView
   ignores Tauri's `data_directory`, so every profile would share WebKit's storage (needs
   `data_store_identifier`, macOS 14+); the legacy file:// localStorage carry-over has no source
   or target there. Next: per-profile data store on macOS, `data_directory` on Linux, and the
   carry-over read from Electron's LevelDB on both.
3. **Dragging files out and dropped files' paths.** `webContents.startDrag` and
   `webUtils.getPathForFile`: file_drag.rs answers an error off Windows, `getFilePath` gives "".
   Next: NSDraggingSession / GTK drag source, and the drop handler's paths.
4. **The hand-over window** (hand_over.rs): Electron places it and shows it without focus;
   off Windows `place()` does nothing and `show_inactive` is `show()`. Next: NSWindow
   `orderFront` and frame, GTK move and `set_focus_on_map(false)`.
5. **Dialogs and downloads.** message boxes via rfd map Electron's button labels onto Ok/Cancel;
   the save dialog is rfd's; downloads started by the page are not handled off Windows
   (`show_download_dialog` unused). Next: NSAlert / GtkMessageDialog with the labels; the
   download handler off Windows.
6. **Notifications.** Electron's `Notification`: notification.rs answers an error off Windows.
   Next: UNUserNotificationCenter (needs the bundle) / libnotify.
7. **system.txt values.** cpus' model is None, total memory 0, the zone name comes from `TZ`
   (Electron: ICU's long name), displays None. libuv reads `machdep.cpu.brand_string` and
   `hw.memsize` on macOS, `/proc/cpuinfo` and `/proc/meminfo` on Linux. Next: those reads; the
   zone name from ICU's data; displays from the windowing system. GPU info is null too.
8. **Linux showItemInFolder.** Electron asks D-Bus `org.freedesktop.FileManager1.ShowItems`,
   then the portal's `OpenDirectory`, then opens the folder; the port only opens the folder.
   Next: the two D-Bus calls (zbus).
9. **macOS Edit menu.** menu.ts gives roles with `selector`s; the port uses Tauri's predefined
   items; whether they behave the same is not checked. Next: compare in a run.
10. **Links and opened files.** `brawlonline://` links (`open-url`) and `.brep` files
    (`open-file`) need the bundle's Info.plist (CFBundleURLTypes, the document type) on macOS
    and a `.desktop` file with `MimeType=x-scheme-handler/brawlonline` on Linux. Next: with
    packaging.
11. **Single instance.** Electron uses Chromium's SingletonLock in the profile; the port a unix
    socket in the temp folder, and on macOS a second start goes through LaunchServices. Next:
    check both cases in a packaged run.
12. **Packaging and updates.** electron-builder's dmg/zip (signing, notarization), AppImage, the
    Steam wrapper, the update feed files, and the update install (Squirrel.Mac on macOS, AppImage
    replacement on Linux): none built. Next: packaging scripts per system.
13. **Credentials.** Keychain (macOS) and Secret Service (Linux) reads of `ppo-accounts` compile
    and were never run (a test would touch the real keychain); Electron's `use-mock-keychain` has
    no counterpart. Next: a run on a scratch keychain.
14. **Per-platform goldens.** The failures above and round one's "not compared" cases need the
    scripts run on macOS and Linux (Node 20 + the launcher's node_modules, `tools/golden/run.js`),
    committed as `<name>.macos.json` / `<name>.linux.json`. Not done: the launcher's
    `node_modules` is not installed on the Mac.
15. **Linux start.** Never started (no display in the container). Next: `xvfb-run` in the image,
    then a desktop session.

## Found on Windows

- The bridge's `ppo:shell.openPath` / `openExternal` / `showItemInFolder` used the `open` crate and
  explorer.exe, not the host's Electron-like calls (shell_ops.rs) that the rest of the app uses;
  the menu's settings-folder item too. Changed in a9e94bcbd on every system.
- `ppo-dolphin`'s golden_endpoints would have asked for an administrator's password on any Mac
  that ran it (fixed in f7d5c50b7).

## Next steps

1. Per-platform golden files (item 14), which removes the 18 failures.
2. The brawlback endpoints_golden "signedOut" time-out on macOS and Linux: find which wait the
   Windows run does not need.
3. The items above, in that order for a first start that behaves: 1, 2, 5, 7, then the rest.
4. Round one's local-time dependency (dolphin_base js date parse, dolphin_install FAT dates fail
   outside New York) still stands.

## Reproducing

On the Mac, `~/code/brawlonline.net/tauri-port/`: `src/` (the copy, `src/COMMIT` its commit),
`target/` (macOS build). `./mac.sh <cargo args>` (PATH, `ulimit -n 10240`, TZ, caffeinate) and
`./linux.sh <command>` (copies `src/` into the Docker volume `tauriport-src` and runs the command
in `tauriport-linux:bookworm` with the volumes `tauriport-cargo`, `tauriport-target`,
`tauriport-node`; the image from `linux-image/Dockerfile`). `summarize.py <log>` counts a run per
crate. `runapp.sh` starts the app as above (add `PPO_PPLUS_RELEASE` and a scratch `rootSlpPath`
first). Full runs: `./mac.sh test --workspace --no-fail-fast` and
`./linux.sh cargo test --workspace --no-fail-fast -j 4`.
