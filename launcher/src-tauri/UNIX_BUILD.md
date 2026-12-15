# The port on macOS and Linux

What the port's crates and the app do when built and tested off Windows. Round three, run on
2026-12-14: per-platform golden files, the fixes they showed, and every crate's tests again. The full
test runs are of commit a6767e931 on the Mac's copy; one test fix (7c678d0ba, below) came after and
was rerun alone. Round two's runs were of 9be842763.

## How it was run

- **macOS**: Apple M4 Max, macOS 27.2 (arm64), Rust 1.98.1, native, on the Mac's own copy
  (`git -c core.autocrlf=false archive HEAD launcher server/config .github/workflows
  tools/staging/fake_brawlback.mjs`, the real workspace `Cargo.toml`, nothing excluded; the
  brawlback golden scripts import `tools/staging/fake_brawlback.mjs`). `cargo test --workspace
  --no-fail-fast` with `ulimit -n 10240` (macOS's default of 256 open files makes
  `ppo-brawlback`'s tests fail with TooManyOpenFiles; Windows has no such limit) and
  `TZ=America/New_York`.
- **Linux**: Debian bookworm arm64 in Docker Desktop on the same Mac, as user 1000, the source in a
  volume. The image is `tauriport-linux:bookworm`: `rust:1-bookworm` (Rust 1.100.1) plus what Tauri
  needs to build on Linux (`libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev
  libjavascriptcoregtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev`,
  `xvfb xauth dbus-x11`, unused so far) and, new this round, `libnss3 libnspr4` (Electron 34 does
  not start without them; ppo-main's tests that run it as Node failed with 127). `cargo test
  --workspace --no-fail-fast -j 4`: with the default 14 jobs the 7.7 GB Docker VM ran out of memory
  compiling gtk.
- **Node**: the launcher's own `npm ci` this round, with Node 20 (the Electron 34 line), so the tests
  and the golden scripts run the launcher's real Electron as Node. macOS: nvm's v20.20.2 and
  `npm ci` in `npm/launcher` (Electron fetched by its postinstall; the postinstall's renderer dll
  build failed on `git rev-parse` with no repository there, which nothing here uses). Linux:
  `node:20-bookworm`'s Node and `npm ci` in the volume `tauriport-npm` (mounted at `/n`, its Node
  on PATH: `ppo-dolphin-install`'s small_files test runs `node`). Both copies' `node_modules` are
  links to these.
- **Golden scripts off Windows**: `node src-tauri/tools/golden/run.js <script>` with
  `PPO_GOLDEN_SCRATCH` (and the dolphin / mods scripts' own scratch variables) under the
  tauri-port folder, `PPO_STAND_IN` the built `ppo-dolphin-stand-in`. In the container their output
  goes to a file: written to a pipe, `process.exit` cut it at 64 KB.
- The copy into the Linux volume is made with `COPYFILE_DISABLE=1`: macOS's tar otherwise adds
  `._name` files, and `ppo-ipc`'s build script read `._ipc_invoke.toml` as a channel table.

## The table

Tests: passed / failed / ignored of the crate's whole `cargo test`; round two's in brackets where
they differ.

| crate | macOS tests | Linux tests |
|---|---|---|
| brawl-online-launcher (app) | 83 / 0 / 0 | 84 / 0 / 0 (one Linux-only test) |
| ppo-accounts | 38 / 0 / 0 | 38 / 0 / 0 |
| ppo-brawl-assets | 96 / 0 / 0 | 96 / 0 / 0 |
| ppo-brawlback | 157 / 0 / 0 (152 / 5 / 0) | 157 / 0 / 0 (152 / 5 / 0) |
| ppo-brawlback-inflate64 | 7 / 0 / 0 | 7 / 0 / 0 |
| ppo-common | 202 / 0 / 0 (195 / 0 / 0) | 202 / 0 / 0 (195 / 0 / 0) |
| ppo-core | 1 / 0 / 0 | 1 / 0 / 0 |
| ppo-database | 97 / 0 / 1 | 97 / 0 / 1 |
| ppo-dolphin | 31 / 0 / 0 (28 / 3 / 0) | 31 / 0 / 0 (28 / 3 / 0) |
| ppo-dolphin-base | 212 / 0 / 0 (208 / 0 / 0) | 213 / 0 / 0 (208 / 0 / 0) |
| ppo-dolphin-games | 75 / 0 / 0 (73 / 1 / 0) | 75 / 0 / 0 (73 / 1 / 0) |
| ppo-dolphin-install | 186 / 0 / 0 (185 / 0 / 0) | 186 / 0 / 0 (185 / 0 / 0) |
| ppo-dolphin-mods | 262 / 0 / 0 (254 / 7 / 0) | 262 / 0 / 0 (254 / 7 / 0) |
| ppo-emissary | 99 / 0 / 0 | 99 / 0 / 0 |
| ppo-game-assets | 13 / 0 / 0 | 13 / 0 / 0 |
| ppo-http | 7 / 0 / 0 | 7 / 0 / 0 |
| ppo-ipc | 11 / 0 / 0 | 11 / 0 / 0 |
| ppo-main | 142 / 0 / 0 (141 / 0 / 0) | 142 / 0 / 0 (141 / 0 / 0) |
| ppo-platform | 89 / 0 / 0 (88 / 0 / 0) | 89 / 0 / 0 (88 / 0 / 0) |
| ppo-project-punch | 16 / 0 / 0 (14 / 1 / 0) | 16 / 0 / 0 (14 / 1 / 0) |
| ppo-replays | 102 / 0 / 0 (100 / 1 / 0) | 102 / 0 / 0 (100 / 1 / 0) |
| ppo-settings | 30 / 0 / 0 | 30 / 0 / 0 |
| ppo-social | 87 / 0 / 0 | 87 / 0 / 0 |
| ppo-spectate | 30 / 0 / 0 | 30 / 0 / 0 |

Totals: macOS 2073 passed, 0 failed, 1 ignored (round two: 2037 / 18 / 1); Linux 2075 passed, 0
failed, 1 ignored (2038 / 18 / 1). As run in the full workspace runs, ppo-dolphin was 30 / 1 / 0 on
both: golden_launch, the stand-in's size (fixed in 7c678d0ba; that target was then rerun under a
workspace build on both and passed; the full runs were not repeated). The other higher counts are
new tests (the stand-in tests of the child processes below, the environment order test) and other
agents' tests added in between. The 1 ignored is in ppo-database, as before.

## The 18 failures of round two

All are gone. Each golden script was run with the original TypeScript on macOS and in arm64 Linux
and its answer stored next to the Windows file as `<name>.darwin.json` / `<name>.linux.json`
(`.json.gz` for mods_args); the tests pick theirs through `ppo_common::testing::platform_golden`
(on Windows the name is unchanged, so the Windows files and paths are as they were). Scripts that
wrote to a fixed `E:\` scratch folder now take `PPO_GOLDEN_SCRATCH` when it is set (on Windows it is
not, and the Windows output is unchanged).

| test | macOS golden | Linux golden | what it showed in the port |
|---|---|---|---|
| replays highlights_worker | yes | yes | nothing (separators) |
| project_punch golden_payload | yes | yes | nothing |
| dolphin_games golden_payload | yes | yes | nothing |
| brawlback card_build_golden | yes | yes | nothing |
| brawlback install_golden | yes | yes | nothing (the bundled Dolphin's paths; Vulkan) |
| brawlback manager_golden | yes | yes | nothing: a crash's exit code is 5 off Windows (3221225477 there). (Round three's b2ea23ac0 message calls it "a crash code of a signal"; it is an exit code.) |
| brawlback endpoints_golden | yes | yes | see "The brawlback endpoints time-out" |
| brawlback match | (no golden) | | a flaky empty ticket: fixed in ea5d52449 |
| dolphin golden_endpoints | yes | yes | the script ran the real `osascript`: see "Found on Windows" |
| dolphin golden_launch | yes | yes | a temp folder's /private/var on macOS (test, b2ea23ac0); the stand-in's size (test, 7c678d0ba) |
| dolphin golden_manager | yes | yes | nothing |
| dolphin_mods golden: folders, discs, mods_args, textures, hashes | yes | yes | nothing; Linux compares names case-sensitively |
| dolphin_mods golden_endpoints, golden_manager | yes | yes | macOS: copyUserFolder's progress (forced clone, e3da3cd1b); EmissaryRecomp's environment order (5a7acf228) |

## The brawlback endpoints time-out

Both systems are arm64, and Brawlback has a platform package only for win32/x64 and linux/x64
(brawlback.ts' `platformPackage`), so the manager's state is "unsupported" and its start returns at
once. The original's script then waits for a state that never comes and records "Timed out waiting
for ..." five times (60 s each, so the test takes about 5 minutes there); the Rust test stopped at
the first wait. It now records the same text and goes on as the script's catch does (8434854df).
On x64 Linux the package exists and the steps would run; not tried (no x64 Linux here).

## The Hashing order

refreshBuiltIn's log, "Hashing Super Smash Bros. Brawl" and "Hashing Project+": the original gave
Brawl first in 6 of 6 runs on macOS and 4 of 4 in Linux, the order Windows' golden has: the order
is fixed, so the port must match it. It does: every run of golden_manager this round compared it and
passed (4 alone and the full run on macOS; 1 alone and the full run in Linux). Why round two's port
gave Project+ first is not known (the crate changed in between); the test keeps comparing the order.

## Fixes (commits)

Round three, each checked on Windows (`cargo check -p <crate> --tests` and the crate's tests):

1. **77507b397** `ppo-dolphin-base` tests: `mod save_errors` (Windows-only) is `#[cfg(windows)]`;
   off Windows the test target did not compile.
2. **ea5d52449** `ppo-brawlback` match.rs: the ticket file is flushed before Dolphin starts, as
   match.ts' `fs.writeFile` has it whole; tokio's File could leave it empty (2 failures in 9 runs
   on the Mac; 5 of 5 after).
3. **578499c40**, **b2ea23ac0**: `platform_golden`, the scratch variable in four scripts, the macOS
   goldens; golden_launch reads its temp folder through its real path on Unix (macOS' /var is
   /private/var, which the child's cwd shows).
4. **e3da3cd1b** `ppo-common` copy_file: on macOS `COPYFILE_FICLONE_FORCE` fails with ENOSYS after
   opening and truncating the target and then removing it, as libuv 1.46's `uv_fs_copyfile` does
   (it has no clone on macOS); the port used clonefile. Linux keeps FICLONE.
5. **5a7acf228** `ppo-common` node_spawn: off Windows the child gets the environment in the order
   given, as libuv's `uv_spawn` passes `envPairs` (std's Command sorts it). Built before fork,
   installed in `pre_exec`.
6. **fc8155a25** dolphin endpoints script: on macOS its host answers installRosettaElevated with 0
   instead of running it.
7. **8434854df** brawlback endpoints test: as above.
8. **51f9692ef**, **15bfa6ea4**, **57cdc3716**, **38e57a32a**: the Unix-only child processes run
   through `ppo_common::node_exec` / `node_spawn` as the original's calls do, each with stand-in
   tests on Unix (none runs the real program):
   - install_rosetta.rs: rosetta/install_rosetta.ts' `execFile("/usr/bin/osascript", ["-e", ...])`;
   - extract_dmg.rs: the dmg package's `child_process.exec` (`/bin/sh -c`); Linux now runs the
     command instead of a made-up "hdiutil: not found";
   - url_scheme.rs: url_scheme.ts' `execFile("xdg-mime", ...)`;
   - main update_engine install.rs: electron-updater's AppImage `execFileSync` (errors as Node's
     spawnSync / checkExecSyncError; the child's stderr passed on).
9. **a6767e931** the Linux goldens.
10. **7c678d0ba** golden_launch off Windows: the stand-in's size from the golden's build (a workspace
    build links it with other features, a few hundred bytes off).

Round two's fixes: 636aba7f7 (emissary test), a9e94bcbd (shell calls), 965f149ea (mod textures,
readdir order), c2eee3005 (replays test timing), 9be842763 (http test certificate), f7d5c50b7
(the first rosetta guard).

## The app on the Mac (round two)

Not started in round three. Built (`cargo build -p brawl-online-launcher`) at f7d5c50b7 and started once in the Mac's logged-in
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
14. **Per-platform goldens.** Done this round for the 18 failures. Round one's "not compared on
    this system (Windows' answer)" cases (e.g. the `#[cfg(windows)]` cases of dolphin_mods'
    folders.rs / textures.rs) still let the Windows answer through. Next: compare them against the
    platform files, which already exist for those scripts.
15. **Linux start.** Never started (no display in the container). Next: `xvfb-run` in the image,
    then a desktop session.

## macOS, round four (2026-12-15)

The packaged app (`packaging/mac/`, Developer ID test builds, not notarized) run on the Mac (M4 Max,
macOS 27.2.1) in test mode with a scratch profile and every server at port 39. `src/mac/` holds the
macOS parts (`#[cfg(target_os = "macos")]`); the shared files only call into it. Per item above:

1. **Web view settings.** Done: WebKit's context menu is emptied before it opens (`willOpenMenu:` on
   wry's web view class; development builds keep "Inspect Element"), the inspector is on in
   development only (Tauri's `devtools` defaulted to on). As Electron already: the user agent, the
   microphone and camera granted without a prompt (the page's `permissions.query`: "granted"), a
   page's `Audio` plays without a click ("played"; the page's sounds are `Audio` elements), no
   pinch zoom, no swipe navigation. Differs: a new `AudioContext` starts "suspended" (Chromium:
   "running") and `resume()` runs it without a click. Not seen in a run: the emptied menu (no right
   click over SSH; the method was added without the warning it logs on failure). Left: the
   interface zoom keys (Cmd = and Cmd -) while the page has the keyboard.
2. **Profile storage.** Done: on macOS 14 and later the page's store is the profile's own
   (`profile_identifier`, a version 3 UUID of the profile's path:
   `~/Library/WebKit/net.brawlonline.launcher/WebsiteDataStore/<uuid>`); macOS 11 to 13 have the
   app's one store and the launcher logs that. The localStorage carry-over checked: two keys set in
   Electron 0.2.46's page (over its DevTools protocol) read back in the Tauri page, values intact
   ("from Electron 0.2.46", "café ✓").
3. **Dragging files out, dropped files' paths.** Written (`mac/drag.rs`: an AppKit dragging session
   as drag_util_mac.mm; `mac/webview.rs`: the drop's file URLs kept from `performDragOperation:`,
   the same bridge line as Linux). Compiled; not run (needs a mouse).
4. **The hand-over window.** Written: placed in DIPs, shown with `orderFrontRegardless` (Electron's
   `showInactive`). Compiled; not run (needs a game).
5. **Dialogs.** Message boxes are NSAlerts as message_box_mac.mm (buttons in order tagged with their
   index, `defaultId` on Return, `cancelId` on Escape, a sheet on the window). Compiled, the answer
   mapping unit-tested; not shown in a run. Open and save dialogs stay rfd's (NSOpenPanel,
   NSSavePanel). Left: downloads started by the page.
6. **Notifications.** UNUserNotificationCenter (shown while the launcher is active too). Not run on
   purpose: the permission belongs to the bundle id, and asking would change the installed
   launcher's notification setting on this Mac. Electron 34 used NSUserNotificationCenter, which
   asks nothing.
7. **system.txt values.** `machdep.cpu.brand_string` and `hw.ncpu`, `hw.memsize`, NSTimeZone's
   English long name, NSScreen's screens (size in points, scale, `maximumFramesPerSecond`), the
   WebKit version where Electron's stood. Unit tests (CPU, memory, "Eastern Standard Time" under
   TZ=America/New_York, the WebKit version); the screens not read in a run.
9. **Edit menu.** muda's predefined items send the same selectors as menu.ts's roles (`undo:`,
   `redo:`, `cut:`, `copy:`, `paste:`, `selectAll:`) with the same shortcuts, compared in muda
   0.22.2's source. One difference: muda matches the key's position, Electron the character, so
   on a non-QWERTY layout Cmd+Z is another key. Not pressed in a run.
10. **Links and opened files.** Checked: `open -a <app> brawlonline://join/TESTCODE` gave "Received
    open-url event", a `.brep` gave "Received open-file event" and its handling.
11. **Single instance.** Checked: a second start (`open -n`) ended at once and the running launcher
    logged "Second instance detected..." with its arguments; a plain `open` brings the running one
    forward (LaunchServices, `Reopen`).
12. **Packaging and updates.** Done for macOS: packaging/mac/README.md (the Electron launcher
    updates into the Tauri one and restarts into it; the Tauri one updates itself).
13. **Credentials.** Checked on a scratch keychain (`ppo-accounts` `safe_storage::mac` test): the
    item "<name> Safe Storage" / "<name> Key" (the suffixes are in Electron Framework's strings), a
    password made when there is none, a second instance opening the first one's tokens. Not run
    against a player's login Keychain.

Found: `shell::golden::path_exists_is_false_for_any_value_that_is_not_a_path_there` fails on macOS
at its last line (`remove_dir_all` of its scratch folder: not found); not touched here.

## Linux, round four (2026-12-15)

The packaged AppImage (`packaging/linux/`) run in test mode with scratch profiles, every server at
port 39 except where LAN staging's accounts server is named. x64: Ubuntu 24.04 in its own WSL2
distro on Windows 11, WSLg's X server (Mesa's llvmpipe, no DRM render node for the user), system
WebKitGTK 2.52.6, each run in its own `dbus-run-session`. arm64: Ubuntu 24.04 in Docker on the Mac
for the builds and unit tests, other systems in containers under Xvfb. `src/linux/` holds the Linux
parts (`#[cfg(target_os = "linux")]`); the shared files only call into it. A page probe
(`PPO_TEST_PAGE_PROBE`, test mode: a script run in the page once loaded, its answer on stderr) and,
for Electron 0.2.48, its DevTools port read the pages. Per item above:

1. **Web view settings.** Done (`linux/webview.rs`): no context menu (development keeps "Inspect
   Element"), every permission granted without a prompt, downloads asked for with a save dialog and
   cancelled with it, no pinch zoom, the interface zoom keys (Ctrl = - 0) kept from the page, the
   user agent as Electron's; GTK drawn through X11 first (Electron 34 uses XWayland too).
   `WEBKIT_DISABLE_DMABUF_RENDERER=1` with NVIDIA's driver; Skia's CPU painting where no render
   node can be opened (below). Seen in runs: the page loads, WAV "maybe", Web Audio decodes (4405
   frames at 44100 Hz), TLS, WebGL. Not seen: the menu, the zoom keys, a download (no input in WSLg
   from here).
2. **Profile storage.** Done: the page's data in the profile's `webview/`. The localStorage
   carry-over checked: a mark set in Electron 0.2.48's page read back in the Tauri page on the same
   profile; the update from Electron left `webview/electron-local-storage-moved`.
3. **Dragging files out, dropped files' paths.** Written (`linux/drag.rs`: a GTK drag with the
   `text/uri-list` files, started with the press the page's drag began with; `linux/webview.rs`:
   the drop's file list kept for `getPathForFile`). Compiled; not run (needs a mouse).
4. **The hand-over window.** Written: placed in DIPs, shown without focus. Compiled; not run (needs
   a game).
5. **Dialogs and downloads.** Message boxes are GtkMessageDialogs as message_box_gtk.cc (the
   buttons' labels, GTK's own for the common ones), file dialogs GtkFileChooserNative (the portal's
   chooser where one runs, GTK_USE_PORTAL=1), downloads ask where to save. Compiled, label mapping
   unit-tested; not shown in a run.
6. **Notifications.** libnotify's `Notify` call over D-Bus (the app's name, the
   `brawl-online-launcher` desktop entry, `append` when the server has it), else the portal's
   `AddNotification`. Not seen in a run: the only caller is the "update downloaded" notification of
   `checkForUpdatesAndNotify`, and in the update runs the install came first.
7. **system.txt values.** /proc/stat and /proc/cpuinfo (the model; "CPU part" on arm64),
   /proc/meminfo, the zone's English long name from CLDR's names, GDK's monitors, the WebKitGTK
   version. Unit tests; not read from a bug report zip in a run.
8. **showItemInFolder.** `FileManager1.ShowItems`, else the portal's `OpenDirectory`, else the
   folder opened (xdg-open, with the AppImage's variables removed: `linux::host_command`). Checked
   against a stand-in FileManager1 on the session bus: `ShowItems(['file:///home/builder/t/sf/replays/game%201.brep'], '')`.
10. **Links and opened files.** The AppImage's desktop entry has `MimeType=x-scheme-handler/brawlonline;`
    once and `StartupWMClass=Brawl Online`. Registering the scheme at start is skipped in test mode,
    so it was not run. Second starts checked (below).
11. **Single instance.** Checked: a second start with `brawlonline://watch/TESTCODE` and one with a
    `.brep` path ended, and the running launcher logged "Second instance detected..." with each
    command line, then "Ignoring link brawlonline://watch/TESTCODE" (no session) and the replay's
    path. Found and fixed (47ec7cb01): the update's restart starts the new AppImage
    while the old launcher quits; the new one handed its command line to the quitting one and ended.
    A quitting launcher now answers as Chromium's does on Linux ("shutting down") and the new one
    takes the profile.
13. **Credentials.** Checked both ways on scratch gnome-keyrings (`XDG_CURRENT_DESKTOP=GNOME`, as on
    a GNOME desktop; Chromium uses no keyring elsewhere): Electron 0.2.48 signed in to LAN staging
    (the item "Chromium Safe Storage", application "Brawl Online"), and the Tauri launcher on the same
    profile logged "Session restored for account"; then the Tauri launcher signed in first on a new
    keyring and profile, stored the same item, and Electron restored the session. KWallet is not
    ported (KDE: `plain:` tokens).
15. **Linux start.** Done: the page in about 1.1 s from the test-mode line in a D-Bus session.
    Without a session bus (WSL has none by default) the start waits 14 s on GTK's accessibility bus;
    a desktop always has one.

**Rendering.** Settings scrolled by 12 px a frame for 4 s, frames a second (WSLg, llvmpipe):

| | Settings | 3000-row list |
| --- | --- | --- |
| Electron 0.2.48 (SwiftShader) | 60 | 60 |
| Tauri, WebKit's defaults | 13.5 | 40 |
| no DMA-BUF / no compositing / LIBGL_ALWAYS_SOFTWARE | 14.8 / 14.8 / 15 | 55.5 / 56.3 / 56.3 |
| the AppImage's copy, defaults | 23.3 | 57.3 |
| Wayland (WSLg's) | 16.5 | 32 |
| Skia CPU painting (now the default without a render node), system / copy | 46.7 / 46.3 | |

The cost is the page's 24 box-shadows (MUI switches' thumbs) and 2 `drop-shadow` filters painted
by Skia on the GPU path through llvmpipe: without them 59 to 61. With a real GPU this is untested.
The page's DOMContentLoaded: 130 to 200 ms in WebKit, about 500 ms in Electron.

**Systems** (the arm64 AppImage, page probe as above): Ubuntu 24.04 with WebKitGTK (the system's)
and without WebKitGTK or GTK (the copy), Debian 13 without, Fedora 42 with and without: the page
loaded in all. Ubuntu 22.04: the wrapper's glibc message, exit 127. Containers had to be given
libraries every desktop has (libGLESv2, libgpg-error, libcom_err, CA certificates).

**Updates.** With a local feed (`PPO_UPDATES_URL`), x64: Electron 0.2.48 downloaded Tauri 0.2.49,
installed it over its own file (the name kept: `Brawl-Online-0.2.48-x86_64.AppImage`, its content
the feed's) and the Tauri launcher logged "Auto-update succeeded: version 0.2.49" 5 s later on the
Electron profile. Tauri 0.2.51 to 0.2.52: the same, the new launcher up 0.15 s after "Installing
the update" (with the fix of item 11; 0.2.49 to 0.2.50 without it left nothing running).

Found, not changed here:
- With no CA certificates on the system the launcher panics at start (`crates/http/src/conn.rs`:
  "No CA certificates were loaded from the system"); Electron starts and fails its requests.
- Under `--appimage-extract-and-run` (containers without FUSE) Tauri logs "APPDIR or APPIMAGE env
  found but not detected as AppImage"; nothing else differed.
- The release build on Linux warns about ten Windows-only helpers in shared files (dead code).
- Dolphin inherits the copy's `GIO_MODULE_DIR`, `GDK_PIXBUF_MODULE_FILE` and GStreamer variables
  (app_image_env removes only the `LD_LIBRARY_PATH` entries); harmless for Dolphin.

## Found on Windows

- Round three: nothing wrong in the Windows port. The Windows goldens, test paths and outputs of the
  changed scripts are unchanged (re-run here and compared).
- **The real `osascript` ran on the Mac once more this round.** Running the original's dolphin
  endpoints script on macOS to make its golden called the real installRosettaElevated (round two's
  guard was in the Rust test's host, not the script). osascript from SSH ended at once with 1: no
  dialog, nothing installed (Rosetta was already there), no process left. The script now answers 0
  itself on macOS (fc8155a25); the golden was made again with a guard that would have stopped any
  osascript call, and none came.
- Round two: the bridge's `ppo:shell.*` calls (a9e94bcbd) and the dolphin endpoints test's
  installRosetta call (f7d5c50b7).

## What is left

1. `ppo_common::node_fs::copy_file_sync` off Windows answers ENOTSUP for `COPYFILE_FICLONE_FORCE`;
   libuv 1.46 gives ENOSYS on macOS and tries FICLONE on Linux, as copy_file.rs now does. Not
   changed: node_fs.rs was being edited by another agent. Next: the same split there.
2. `exec_file_sync` (the AppImage update) keeps no 1 MiB maxBuffer (spawnSync's default; its
   children print little). Next: stop and fail as ENOBUFS past it, if wanted.
3. The brawlback endpoints steps past the start never run on arm64 (no package); x64 Linux would run
   them. Next: an x64 Linux run (another machine, or emulation).
4. Round one's "not compared" cases (item 14 above).
5. The launch goldens record the stand-in's size; the test now carries it over, but a golden made
   again should be made after `cargo test -p ppo-dolphin --no-run`.
6. The items under "What is missing", in this order for a first start that behaves: 1, 2, 5, 7,
   then the rest; and round one's local-time dependency (dolphin_base js date parse,
   dolphin_install FAT dates fail outside New York).

## Reproducing

On the Mac, `~/code/brawlonline.net/tauri-port/`: `src/` (the copy, `src/COMMIT` its commit),
`target/` (macOS build). `./mac.sh <cargo args>` (PATH, `ulimit -n 10240`, TZ, caffeinate) and
`./linux.sh <command>` (copies `src/` into the Docker volume `tauriport-src`, its `node_modules`
links to `/n/launcher`, and runs the command in `tauriport-linux:bookworm` with the volumes
`tauriport-cargo`, `tauriport-target`, `tauriport-npm`; the image from `linux-image/Dockerfile`).
`gold.sh <out> <script>` runs a golden script on macOS, `linux-gold.sh` in the container;
`order.sh <n> <mac|linux>` runs the mods manager script n times and prints its Hashing order.
`summarize.py <log>` counts a run per crate. `runapp.sh` starts the app as above (add `PPO_PPLUS_RELEASE` and a scratch `rootSlpPath`
first). Full runs: `./mac.sh test --workspace --no-fail-fast` and
`./linux.sh cargo test --workspace --no-fail-fast -j 4`.
