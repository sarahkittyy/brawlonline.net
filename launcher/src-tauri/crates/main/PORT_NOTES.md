# ppo-main: port notes

The main module's services (`launcher/src/main`), apart from what the app itself has (the window,
the app's life) and what `ppo-platform` has. Work in progress: see "What is left".

## What is ported

| TypeScript | Rust | Tests ported / total | Golden cases and other checks |
| --- | --- | --- | --- |
| `main/verify_iso.ts` | `verify_iso.rs` | 11 / 11 (2 of them only run with a real disc image, as in the original) | `verify_iso.json`: 68 headers described, 7 MD5s, 10 game data judged, 18 files each checked 7 ways (no DolphinTool, 4 answers of it, 2 failures) with their progress reports, 2 missing files, 33 cache files each read for 2 images in 2 ways (the answer and the cache file as it is left); `verify_iso_unreadable.json` (Windows): a folder, a missing file and a file held with no sharing, each through `checkIsoHeader`, `verifyIsoDetailed` and `verifyIsoCached`, the error's message, code, errno, syscall and path. Node opens a folder (libuv's FILE_FLAG_BACKUP_SEMANTICS) and fails its read: `EISDIR: illegal operation on a directory, read`, no path; until 2026-12-15 the port failed the open (`... open '<folder>'`, the ISO check's log line in the end-to-end run). Errno is not carried (no caller reads it) |
| `main/check_iso.ts` | `check_iso.rs` | no test file | 1 test: two callers share one check, the progress events, the cache file's place, the four log lines |
| (Node's `fs.Stats`) | `node_stat.rs` | - | `mtimeMs` and `mtime` of 10 files compared with the launcher's Node (skipped where Electron is not installed) |
| `main/traceroute.ts` | `traceroute.rs` (`node_net.rs` for `net.isIP`, `js_regex.rs`) | 9 / 9 (`tests/traceroute.rs`; the stand-in program is the launcher's Electron run as Node, as the original's is Node) | `network.json`: 446 lines of output through the three programs' hop readers (each OS's real lines, lines with other white space and digits, 400 made from the pieces of such lines), the three programs' arguments, the programs per OS, `net.isIP` of 23 texts |
| `main/network_report.ts` | `network_report.rs` | 4 / 4 (in the file) | `network.json`: 321 report texts (every NAT type by every finding, 60 checks cut short, the failure texts) |
| `main/netplay_networks.ts` | `netplay_networks.rs` (`node_os.rs` for `os.networkInterfaces()`) | 1 / 1 (in the file) | this PC's addresses compared with the launcher's Node: names, order, address, family, internal, and an IPv4 address's netmask and CIDR |
| `main/network_diagnostics.ts` | `network_diagnostics.rs` | 3 / 3 (in the file) | 3 tests with stand-ins on 127.0.0.1 for the two STUN servers, the router's search answer, description, SOAP answer and NAT-PMP answer, the gateway's programs and the traceroute: a normal NAT with everything present (also the answer as JSON and what `found` holds), nothing reachable, a symmetric NAT with a NAT above the router |
| `main/logs_archive.ts` (with yazl 3.3.1's zip records) | `logs_archive.rs` | 6 / 6 (`tests/logs_archive.rs`) | `logs_archive.json`: 305 Dolphin.ini texts without the analytics ID; 24 seeded folder trees (logs, configs, EmissaryRecomp runs and dumps, macOS crash reports, with file and folder times) through `folderFiles`, `dolphinUserFiles`, `emissaryFiles` and `macCrashReports` (573 files listed, in order); 6 zips made with the clock stopped (texts, files cut to their end, an empty file, a missing file, a folder, names with a backslash and outside ASCII, times before 1980 and after 2038): byte for byte the same when each entry is compressed to the bytes zlib gave the script, and with this crate's own compressor the same entries, fields and data; the zip on disk the same as in memory, no `.partial` left; 6 refused names with yazl's messages. A time's local fields compared with the launcher's Node |
| `main/gpu_driver_events.ts` | `gpu_driver_events.rs` (`node_exec.rs` for `child_process.execFile`) | 6 / 6 (`tests/watchers.rs`) | `watchers.json`: 157 wevtutil outputs (368 lines: times with 7 and 9 fraction digits, offsets, the two hours around a clock change, bad times, entities, missing parts) with the script's time zone recorded beside them; 45 kernel logs (392 lines kept: every driver name by every event word, letters and spaces outside ASCII); the query. The two texts of gpu-driver-events.txt with given program answers (2 tests). An event's time beside the launcher's Node in this PC's zone (11 spellings); `execFile`'s error message, stdout and stderr beside Node's for 8 runs (exit codes, too much output on either pipe, no such program, the time limit) |
| `main/drawing_info.ts` | `drawing_info.rs` | 3 / 3 (in the file) | `watchers.json`: 96 GPU feature statuses (Chromium's names, every printable ASCII character as a name in `localeCompare`'s order, 60 sets of made names, values that are no text); 60 sessions (variables and switches set, empty, absent); 80 screen lists (the window's own first, in the list or not, rates rounded or absent) |
| `main/hang_watch.ts` | `hang_watch.rs` | 5 / 5 (`tests/watchers.rs`) | `watchers.json`: 40 runs of 3 to 11 events on one window (frozen, answering, process ended, the window's state, the clock, stacks that come at once, late, never, empty, rejected or with no call to ask; 110 lines); 40 child processes ended; 30 main-loop watches of 8 turns each (162 lines) |
| `main/update_signature.ts` (with builder-util-runtime's `parseDn`) | `update_signature.rs` (`node_exec.rs` for `execFile` with `shell: true`) | 7 / 7 (`tests/update_signature.rs`) | `update_signature.json`: 322 distinguished names through `parseDn` (as UTF-16 units); 141 checks with given PowerShell answers (our signature by CN and by DN, other signers and statuses, another path and the same path spelled otherwise, answers that are no object or no JSON with `JSON.parse`'s message, a failed check with PowerShell working and not, how long it took, quotes in the path): the verdict or the error's message, both commands with their time limits, and the log lines. A command run through the shell beside the launcher's Node (4 commands: output, error message) |
| `main/app_updater.ts` | `app_updater.rs` | 24 / 24 (`tests/app_updater.rs`; electron-updater is a stand-in whose checks the tests answer, as in the original, and the clock is tokio's, stopped) | no golden file yet: the log lines of a failed, a stalled and a crawling download and what the constructor sets the engine up with are asserted in the tests |
| `main/setup.ts`, `main/ipc.ts`, `main/util.ts` (`clearTempFolder`) | `setup.rs` | no test file | 10 tests (`tests/setup.rs`) with stand-ins for the managers, the app and the network: the 9 endpoints registered and the app's 5 left; system.txt's lines in order; the update's events to the page, the version kept and the install once idle; `installUpdate`, `checkForUpdate`, `requiredLauncherUpdate`; the temporary folder emptied; no disc image path; the networks and a failed check as JSON; the logs zip saved where chosen and shown, or cancelled; a bug report with its request, logs and network.txt. `new Date().toString()` beside the launcher's Node |
| `electron-updater` 6.8.9 (package: `AppUpdater`, `BaseUpdater`, `NsisUpdater`, `AppImageUpdater`, `DownloadedUpdateHelper`, `GenericProvider`, `Provider`, `util`, the notification) as app_updater.ts sets it up, with builder-util-runtime 9.7.0 (`HttpExecutor`, `ProgressCallbackTransform`, `DigestTransform`, `CancellationToken`, `UUID`, `newError`, `safeStringifyJson`) | `update_engine/mod.rs` (`AutoUpdater`: the `UpdateEngine`), `update_engine/install.rs` (the install step), `update_engine/http.rs` (Electron's `net` as builder-util-runtime uses it), `update_engine/rules.rs` (URLs, files, staging, errors, progress), `update_engine/js_value.rs` | no test file of its own | `update_engine.json` (electron-updater's own code run as Node in Electron): 79 versions and their 2,916 comparisons, 52 `semver.lt`, 12 staging id checks, 6 shares and 6 UUID v5, 299 update decisions with their log lines, 12 channel files, the feed URLs of 110 bases, 11 feeds' file lists, 195 file choices, 40 progress runs, 4 HTTP error texts, 3 `safeStringifyJson`, 4 notification texts, 12 NSIS and 18 AppImage installs with their commands, logs and errors (`tests/update_engine.rs`, 9 tests). `update_engine_live.json` (the launcher's Electron 34.5.8 with electron-updater against a raw server on 127.0.0.1): 46 scenarios with every request's head, the events, the log, the cache folder, update-info.json's bytes and the staging id file, and 4 install runs with a stand-in installer (`examples/installer_stand_in.rs`): its command line, working folder and environment, the log, the errors and the quit steps (`tests/update_engine_live.rs`, the Rust engine against the same server); an installer that cannot start logs and emits its error before the quit steps, as `tests/golden/install_order.probe.js` saw Electron do (the spawn's error in the next tick, the quit in a setImmediate; 4 runs of 4 for a missing installer and for a missing elevate.exe). An unpackaged launcher asks nothing (1 test) |
| `semver` 7.7.4 (package, what electron-updater uses) | `update_engine/semver.rs` | - | in `update_engine.json` (above) |
| `js-yaml` 4.x as electron-updater bundles it (`load`, the default schema) | `update_engine/yaml.rs` | - | `update_engine.json`: 86 documents (block and flow collections, scalars of every kind of the default schema, anchors, merge keys, dates, errors): the same value, or an error for an error |
| `main/appimage_name.ts` | `update_engine/install.rs` (`keep_appimage_name`) | 4 / 4 (`tests/appimage_name.rs`) | the AppImage installs of `update_engine.json` |
| `stun` 2.1.0 (package) | `net/stun.rs` | - | `network.json`: the binding request's bytes; 328 messages through `decode` and `getXorAddress` (175 the package rejects): IPv4 and IPv6 addresses, other attributes, wrong lengths, cut short, single bytes replaced |
| `@xmcl/nat-api` 0.4.3 (package) | `net/nat_api.rs`, `net/xml.rs`, `net/http1.rs` | - | `network.json`, with the package's sockets replaced and a router on 127.0.0.1: the search datagram and where it goes; 82 routers (answers to the search, descriptions, SOAP answers) with the outcome (found, the package's error text, or never answered) and the bytes of the GET and POST requests; the NAT-PMP request, its socket's options and port, and 98 answers to it |
| `network-default-gateway` 2.0.2 (package) | `net/default_gateway.rs` | - | `network.json`: 97 runs of the package's Windows, Linux and macOS classes with given program outputs: every program it starts with its arguments and input, and the gateway or that it failed |

File deletes, renames and copies are libuv's (ppo-common's `node_fs`): the start's clearTempFolder
(`rm_blocking`, recursive and force), the install-started file's rmSync (`rm_sync`, force), the logs archive's
rename and `.partial` unlink, and the update engine's (electron-updater's) unlinks, renames (`rename_sync`,
MoveFileExW: EPERM or EBUSY where Rust's POSIX rename replaced a held or read-only target), the cache folder's
emptying (each entry `rm_blocking`, failures ignored as before) and current.blockmap's copy (`copy_file_sync`).
Rust's delete freed at once the name of a file another program holds open shared for delete, where libuv leaves
it pending: `tests/clear_temp_held.rs` (not in the original's tests) failed with it. electron-updater's fs-extra
`emptyDir` is read as its entries' `rm`; no golden of it.

Tests on TCP to 127.0.0.1, and why: `tests/network.rs`' router (the UPnP client connects to the address the
search answer names) and `tests/update_engine_live.rs`' feed (Electron's `net`, which has no `socketPath`).
Connections of the PC these are developed on to itself stop getting through for minutes at a time. A router case
whose answer did not come is asked again only when `ppo_common::testing::loopback`'s watcher saw a connection
not get through while it ran, or fewer requests reached the router than its record has (until 2026-12-14 any
pending case was asked again, up to 5 times, without a word; the warm-up before each router is gone: it did not
help, as the stretches hit old listeners too). The update engine's golden runs whole again only on the watcher's
word. Each at most 3 times, printed with the reason. One run met such a stretch: the live golden's first run
failed with `net::ERR_CONNECTION_RESET` while the watcher saw connections not get through, and passed run again.

## What is left

- The update engine on macOS is ported with an install step of its own in place of Squirrel.Mac
  (see "The install step", macOS): no local server for Squirrel and none of its log lines; the
  install writes `<updater cache>/install.log` instead.
- Not ported because the launcher never reaches them: the differential download (blockmaps;
  `disableDifferentialDownload` is set), the web installer (`disableWebInstaller` is set: its
  error is ported), the deb, rpm and pacman updaters (the launcher ships an AppImage only),
  other providers than `generic`, `allowPrerelease`/`channel`/`allowDowngrade` other than their
  defaults, and electron-updater's `isUpdaterActive` for Snap beyond its log line.
- `UpdateEngine` is implemented by `update_engine::AutoUpdater`; nothing implements the separate
  `Installer` trait of `app_updater.rs`: the engine runs the install step itself (as
  electron-updater does) and calls `AppUpdater::mark_install_started` first through
  `set_install_hook`.
- `app_updater.rs` has no golden file (its 24 tests are ported).
- `systemInfo` and `logFiles` of setup.ts are not exported, so no golden file was made of them:
  the Rust is checked by its own tests only.

## Endpoints left to the app

`showOpenDialog`, `openInNewBrowserWindow`, `onDragStart` (the window's) and `takeBrawlLinks`,
`getAppBootstrapSync` (the app's life) are not registered by `setup` (`setup::LEFT_TO_THE_APP`).
`getAppBootstrapSync` answers with `appUpdater.getUpdateState()`: `AppUpdater::get_update_state`.
The events `brawlLink_arrived` is the app's too.

## The install step (electron-updater 6.8.9, read from `launcher/node_modules/electron-updater/out`)

This is what `update_engine` does, as electron-updater does it; all of it is ported, the macOS
install as a step of the launcher's own (the last item).

The check (`AppUpdater.js`, `providers/GenericProvider.js`, `providers/Provider.js`, `util.js`):

- Nothing is asked unless the app is packaged or `forceDevUpdateConfig` is set (the answer is
  null). A check while one runs gets the running one's promise.
- The feed is `launcherUpdates` with a `/` added to its path if it has none at its end. The file
  asked for is `latest.yml` on Windows, `latest-mac.yml` on macOS, `latest-linux.yml` on Linux
  x64 and `latest-linux-<arch>.yml` on other Linux (`process.arch`, e.g. `arm64`). The URL is
  `new URL(file, base)`; the base's query, if it has one, is kept, else `noCache=<Date.now() in
  base 32>` is added (`isAddNoCacheQuery`: always, as the launcher sets no request headers). The request carries the header
  `x-user-staging-id` with the id of `<userData>/.updaterId` (made at the first check: a UUID v5
  of 4096 random bytes) and is sent through Electron's `net` in the session partition
  `electron-updater` (no cache).
- A 404 is the error `Cannot find channel "<file>" update info: ...` with the code
  `ERR_UPDATER_CHANNEL_FILE_NOT_FOUND`. The code tries `ECONNREFUSED` again up to three times,
  but Electron's `net` rejects with `net::ERR_CONNECTION_REFUSED` and no code, so nothing is tried
  again (seen in Electron; the port does the same). The feed's redirects are followed by Chromium
  with the same headers; there is no time limit on either request. The answer is read with
  js-yaml.
- The headers Electron's `net` sends (captured from Electron 34 over HTTP/1.1, in this order):
  `Host`, `Connection: keep-alive`, `x-user-staging-id` (the feed) or `accept: */*` (the
  download), `User-Agent: electron-builder`, `Cache-Control: no-cache`, `Sec-Fetch-Site: none`,
  `Sec-Fetch-Mode: no-cors`, `Sec-Fetch-Dest: empty`, `Accept-Encoding: gzip, deflate, br, zstd`,
  `Accept-Language: en-US`. The download's redirects are taken by hand (a new request with the
  same headers, no limit on their number). A download error says
  `Cannot download "<url without the port>", status <code>: <message>`.
- The version must be a semver version (else `ERR_UPDATER_INVALID_VERSION`). Equal to the running
  one: no update. `minimumSystemVersion` above `os.release()`: no update. `stagingPercentage`
  (parseInt, of 100) against bytes 12 to 15 of the staging id as a big-endian number over
  0xffffffff: no update when the id's share is not below it. Then newer by semver: an update
  (older never: `allowDowngrade` is off). "update-not-available" or "update-available" is
  emitted, and with `autoDownload` the download starts and its promise and cancellation token are
  in the check's answer; a check during a download gets the same promise.
- `checkForUpdatesAndNotify`: once the download's promise resolves, a system notification with
  the title "A new update is ready to install" and the body "<app name> version <version> has
  been downloaded and will be automatically installed on exit". Its `void it.downloadPromise.then(...)`
  has no handler for a rejection: when the download fails, each such call is an unhandled
  rejection, which electron-log's `errorHandler.startCatching()` (main.ts) logs unscoped at error as
  `Unhandled rejection <the error's stack>`, after the reactions queued with the rejection
  (app_updater.ts' watchDownload `.catch`, so after its "Launcher update download failed ..." line).
  The engine keeps each such call's download and logs the line when app_updater.rs' watcher of that
  download has reacted (`UpdateEngine::report_unhandled_rejections`). Until 2026-12-15 the port
  dropped the error, though this file said the line was kept (Electron logged it 5 times in the
  end-to-end run, the Tauri launcher never). Test: `update_engine_live.rs`'
  `a_download_that_fails_after_a_check_with_the_notification_is_an_unhandled_rejection` (the lines
  of that run's Electron main.log; fails without the report). Left: a check that joins a download
  in the moment between the download's end and its watcher's reaction logs nothing for it.

The download (`AppUpdater.executeDownload`, `DownloadedUpdateHelper.js`):

- The folder is `<cache>/<updaterCacheDirName of app-update.yml, else the app's name>/pending`,
  where `<cache>` is `%LOCALAPPDATA%` (or `~/AppData/Local`) on Windows, `~/Library/Caches` on
  macOS and `$XDG_CACHE_HOME` (or `~/.cache`) on Linux.
- The file's name is the last part of the feed file's URL path. It is downloaded as
  `temp-<name>` and renamed to `<name>` (a rename that fails with EBUSY is tried again every
  500 ms, up to 60 times); `update-info.json` beside it then names the file and its SHA-512. A
  file already there with the feed's SHA-512 is used again without a download. The SHA-512 of the
  feed is checked as the file comes in; on Windows the installer's signature is then checked
  (`update_signature.rs`, with `publisherName` of app-update.yml) before the rename.
- "download-progress" carries total, delta, transferred, percent and bytesPerSecond;
  "update-downloaded" follows, and the quit handler is added: when the app quits with exit code
  0 and `autoInstallOnAppQuit` is on, `install(true, false)` runs. A cancelled download emits
  "update-cancelled" and removes its files.

`quitAndInstall(isSilent, isForceRunAfter)` logs "Install on explicit quitAndInstall", calls
`install(isSilent, isSilent ? isForceRunAfter : autoRunAppAfterInstall)` and, if that answers
true, emits `before-quit-for-update` on Electron's autoUpdater and calls `app.quit()` in the next
turn of the loop. The launcher calls `quitAndInstall(false, true)`, so `isForceRunAfter` is
`autoRunAppAfterInstall` (true by default). `install` does nothing a second time ("install call
ignored: quitAndInstallCalled is set to true"), fails with "No update filepath provided, can't
quit and install" when nothing was downloaded, logs `Install: isSilent: <b>, isForceRunAfter: <b>`
and calls `doInstall`. `app_updater.ts` wraps `install` so the mark file is written first.

- Windows (`NsisUpdater.doInstall`): the downloaded installer is started detached, with its
  output ignored and the launcher's environment (so `BRAWL_ONLINE_UPDATE_DIR`), as
  `<pending>\<Setup>.exe --updated [/S] [--force-run] [/D=<installDirectory>]
  [--package-file=<file>]`: `/S` when silent (the install on quit), `--force-run` when
  `isForceRunAfter`; the launcher sets no install directory and has no package file. Logged first:
  `Executing: <file> with args: <args joined with commas>`. When the feed's file says
  `isAdminRightsRequired`, or the start fails with `UNKNOWN` or `EACCES`, the same command line is
  given to `<resources>\elevate.exe`; `ENOENT` opens the installer with `shell.openPath`; another
  failure is the "error" event. Logged then: `Cannot run installer: error code: <code>, error
  message: "<message>", will be executed again using elevate if EACCES, and will try to use
  electron.shell.openItem if ENOENT`. The answer is true as soon as the start was asked for.
  The installer's working folder is the launcher's, and its environment is the launcher's plus
  `ORIGINAL_XDG_CURRENT_DESKTOP=undefined` (Electron adds that to every child; the port adds it
  too). Seen in Electron with the stand-in: `--updated,--force-run` on `quitAndInstall`, then
  `before-quit-for-update` and the quit; `--updated,/S` on the quit with exit code 0 and
  `autoInstallOnAppQuit` on.
- Linux (`AppImageUpdater.doInstall`, with `appimage_name.ts` around it): `APPIMAGE` must be an
  absolute path (else `ERR_UPDATER_OLD_FILE_NOT_FOUND`). `appimage_name.ts` first renames the
  downloaded file, inside `pending`, to the running AppImage's file name (on failure it warns and
  goes on) and logs `Installing the update as <APPIMAGE>`. Then the running AppImage is deleted
  (`unlinkSync`), and `mv -f <downloaded> <destination>` is run, where the destination is the
  AppImage's own path when the two names are the same or the AppImage's name holds no `d.d.d`
  version, else the downloaded file's name in the AppImage's folder (then
  "appimage-filename-updated" is emitted). With `isForceRunAfter` the destination is started
  detached with the environment plus `APPIMAGE_SILENT_INSTALL=true`; without it, it is run and
  waited for with `APPIMAGE_EXIT_AFTER_INSTALL=true` as well.
- macOS (`MacUpdater`, only when `MAC_SELF_UPDATE` is on, as it is in product.ts; else the mode
  is "download" and nothing is downloaded): the downloaded file is the zip (`.zip` of the feed, the arm64 one on
  Apple silicon when the feed has one). After the download an HTTP server on `127.0.0.1`, port 0,
  is started: `/` with the Basic credentials `autoupdater:<64 random bytes as base64 with / and +
  replaced by _ and ->` answers `{ "url": "http://127.0.0.1:<port>/<128 hex digits>.zip" }`, and
  that path answers the zip. Electron's own autoUpdater (Squirrel.Mac) is given that server as
  its feed with the headers `Cache-Control: no-cache` and `Authorization`, "update-downloaded"
  is emitted, and with `autoInstallOnAppQuit` Squirrel is told to check at once so it has the
  update staged. `quitAndInstall()` calls Squirrel's `quitAndInstall()` when it has it, else
  waits for Squirrel's "update-downloaded" (asking it to check if it was not asked yet) and calls
  it then. Squirrel.Mac replaces the app bundle and restarts; there is no `install()`, which is
  why `marksInstalls` is false there. The Tauri launcher has no Squirrel; `update_engine/mac.rs`
  does its part (decided: a bundle swap of our own, not Tauri's updater plugin, which has another
  feed format and signature): the feed, the decision with `minimumSystemVersion` against
  `os.release()` and the file choice (the `.zip`, arm64 first on arm64, MacUpdater's log lines)
  are electron-updater's; after the download (sha512 checked) the zip is staged at once with
  `autoInstallOnAppQuit`, else at `quitAndInstall`: refused from a read-only place (the DMG, App
  Translocation) with Squirrel's message, `ditto -x -k` into `<updater cache>/installing`, one app
  bundle in it, `codesign --verify --deep --strict -R=<the running app's designated requirement>`
  (Squirrel's check: an ad-hoc build's requirement is its own hash, so it never updates itself).
  A failed staging is an updater error, as Squirrel's. The install is a detached `/bin/sh` that
  waits for the launcher's process to end, moves the old bundle aside and the new one in, puts the
  old one back if that fails, removes the old one and, for `quitAndInstall`, opens the new app; it
  logs to `<updater cache>/install.log`. Quitting with a staged update installs it without a
  restart, as Squirrel does. `has_install()` stays false (`marksInstalls` as on Electron).
  Tested in `tests/mac_install.rs` and end to end on a Mac (packaging/mac/README.md).

## Needs from others

- `ppo-common`: Node's file times (`node_stat.rs` here is marked `TODO(port)`); `net.isIP`
  (`node_net.rs`); `os.networkInterfaces()` (`node_os.rs`); JavaScript's regular expression classes
  (`js_regex.rs`). They are private copies until the common crate has them.
- From `ppo-dolphin-base` this crate uses `js::to_iso_string`, `js::json_stringify_value_pretty` and
  `node_path`, which belong in `ppo-common` too.
- `ppo-settings`: `js_json::parse` (`JSON.parse` with V8's messages) is used from there; it
  belongs in `ppo-common`.
- For `setup(registry, events, MainSetup)`:
  - the Dolphin manager as `setup::DolphinManagerForMain`: the two User folders, Brawlback's User
    folder (`BrawlbackFiles(...).user`), EmissaryRecomp's two UserData folders (`EMISSARY_FOLDER`,
    `EMISSARY_PLAYBACK_FOLDER`), the render Dolphin's User folder, the executable's path and
    cached version per launch type, and `describeSdCard` of the netplay card;
  - the settings as `setup::SettingsForMain` (four values for system.txt and
    `updateSetting("pendingUpdateVersion", version)`) and as `app_updater::UpdaterSettings`
    (`autoUpdateLauncher`, `pendingUpdateVersion` and clearing it);
  - the accounts manager as `setup::AccountsForMain`: `sendBugReport(uid, req, logs)` with the
    answer as the JSON the page gets;
  - `DolphinManager.isBusy` for `AppUpdater::set_busy_check`, and the Dolphin manager's launch
    gate calls `AppUpdater::assert_up_to_date` (its error is `LauncherUpdateRequiredError`);
  - `settings/setup.rs`'s `set_auto_install_on_app_quit` goes to the engine.
- The Dolphin manager: an implementation of `check_iso::GameDataDolphin` (`bundledDolphinReady()`,
  `dolphinToolPath()`).
- The app, for the update engine (`update_engine::AutoUpdater::new(env, app, ops, None)`):
  - `EngineApp`: `before_quit_for_update` (main.ts's listener on Electron's autoUpdater), `quit`
    (`app.quit()`) and `show_notification(title, body)` (a system notification; showing it is
    the app's job);
  - `EngineEnv`: platform and arch as Node names them, the version, the product name ("Brawl
    Online"), whether it is packaged, the userData folder (`.updaterId`), the cache folder
    (`update_engine::app_cache_dir`), the path of `app-update.yml` (`<resources>/app-update.yml`;
    `dev-app-update.yml` beside the app when unpackaged), the resources folder (elevate.exe),
    `os.release()`, the web view's Accept-Language ("en-US"), the clock, random bytes and the
    log (`UpdaterLog` of app_updater.rs);
  - the app's "quit" event with its exit code goes to `AutoUpdater::on_app_quit(code)` (the
    install on quit), after the app's own quit steps;
  - `set_listener(UpdateEvents)` (setup.rs's, already an `EngineListener`),
    `set_install_hook(|| app_updater.mark_install_started())`, and settings/setup's
    `autoUpdateLauncher` to `set_auto_install_on_app_quit`;
  - `install::SystemOps` opens a missing installer with `explorer` / `open` / `xdg-open` in
    place of `shell.openPath`; the app may give its own `InstallOps` to use the shell plugin.

## What the app must feed

- `IsoChecker::new(user_data, events)`: the userData folder and the page's event sender.
- Network diagnostics need nothing from the app: `NetworkEnv::default()` is the real network.
  `get_network_diagnostics` should be spawned as a task by whoever races it against a timeout (the
  bug report), so that it runs on as the original's promise does.

- The freeze watch (`hang_watch.rs`). The app makes one `watch_window(window, log, now, STACK_WAIT_MS)`
  for the main window, where `window` implements `WatchedWindow` (`is_visible`, `is_minimized`,
  `is_focused`, and the page's running JavaScript stack), `log` writes a warn line to main.log and
  `now` is `js::date_now`. It then calls `unresponsive()` when the web view says the page stopped
  answering, `responsive()` when it answers again and `render_process_gone(details)` when the
  page's process ended; the answer of `watch_child_processes(log)` for every other process of the
  web view that ended; and `watch_main_loop(log, MainLoopOptions::default())` once, inside the
  runtime whose being held up should be seen. What the web views have of this:
  - WebView2 (Windows): `ProcessFailed` gives a page process that exited (`RenderProcessExited`,
    with a reason and exit code), one that stopped answering (`RenderProcessUnresponsive`), and the
    GPU and utility processes ending (`GpuProcessExited`, `UtilityProcessExited` and others, with
    the process's description). There is no event for the page answering again (the app can only
    see it from the page's next message), so "responds again after N s" needs a message from the
    page. There is no call for a frozen page's JavaScript stack: `collect_javascript_call_stack`
    returns `None` there and the log says the stack could not be read. The Chromium feature
    `DocumentPolicyIncludeJSCallStacksInCrashReports` (`JS_CALL_STACKS_FEATURE`) and the
    `Document-Policy` header (`JS_CALL_STACKS_POLICY`) serve Electron's call only.
  - WKWebView (macOS): `webViewWebContentProcessDidTerminate` only (no reason, no exit code); no
    unresponsive or responsive event, no stack, no child process events.
  - WebKitGTK (Linux): the `is-web-process-responsive` property changes both ways, and
    `web-process-terminated` gives a reason (crashed, exceeded memory, terminated by API) without
    an exit code; no stack, no child process events.
- system.txt's drawing lines (`drawing_info.rs`): `describe_gpu_status` takes
  `app.getGPUFeatureStatus()` as a JSON object (Chromium's own; WebView2 and the others have no
  such call, the app gives `None` and the line says "unknown"), `describe_display_session` takes
  the environment and the value of a command line switch (`app.commandLine.getSwitchValue`: "" when
  the web view has no such switch), `describe_displays` takes the screens (id, size in DIPs, scale
  factor, refresh rate) and the one the window is on.
- gpu-driver-events.txt (`gpu_driver_events.rs`) needs nothing from the app.
- `setup(registry, events, MainSetup)` (`setup.rs`): the app implements `setup::AppForMain`
  (paths, version, platform and arch as Node names them, the OS name of the bootstrap,
  `new Date().toString()` for which `setup::js_date_string` takes the zone's long name, the web
  view's version in place of Electron's, CPU model and count, total memory, the GPU device and
  feature status where the web view tells them, the environment, command line switches, the
  screens, the save dialog and "show in folder"). `setup` gives back `UpdateEvents`: the update
  engine calls `update_available`, `update_not_available`, `download_progress` and
  `update_downloaded` on it (they tell the `AppUpdater` first, as its listeners come first in the
  original), and `UpdateEvents::failed_event(events)` is `UpdaterEnv::failed_event`.
- `AppUpdater::new(engine, settings, UpdaterEnv)` before `setup`; then, as main.ts does,
  `verify_pending_update()`, `check_for_updates(true)` at the start and `start_periodic_checks()`.
  The engine calls `AppUpdater::mark_install_started()` first thing in its install (also the one
  on quit), and its log lines go through `UpdaterLog::engine_info`.

## What packaging must keep

What the update engine assumes of the shipped files and the feed (electron-builder makes all of
it for the Electron launcher; a Tauri build must make the same):

- `<resources>/app-update.yml` (YAML) with `provider: generic`, `url:` the feed
  (`https://brawlonline.net/updates/launcher`; the app passes `launcherUpdates` as the feed URL,
  so only the next fields are read from the file), `updaterCacheDirName:
  brawl-online-launcher-updater` (the pending folder's name; without it the app's name is used,
  so a new name would leave the old folder behind) and, when the installer is signed,
  `publisherName:` (one name or a list: the Windows signature check runs only when it is there;
  electron-builder writes it from the signing certificate). A missing file is no error for the
  signature check (it is skipped); any other read error fails the download.
- `<resources>/elevate.exe` (electron-builder's) for a feed file with `isAdminRightsRequired` or
  an installer start that fails with EACCES or UNKNOWN.
- The Windows installer accepts `--updated` (installer.nsh: silent when updated), `/S` (silent:
  the install on quit), `--force-run` (start the launcher after) and reads
  `BRAWL_ONLINE_UPDATE_DIR` from the environment it inherits; it is started from the pending
  folder and detached, and must close a running launcher itself.
- The feed: `latest.yml` (Windows), `latest-linux.yml` (Linux x64), `latest-linux-arm64.yml`
  (Linux arm64), `latest-mac.yml` (macOS), each with `version` (semver), `files` (each `url`
  relative to the feed or absolute, `sha512` as base64, `size`, optional
  `isAdminRightsRequired`), optional `path`/`sha512` (old form, used when `files` is missing),
  `releaseDate`, optional `minimumSystemVersion` and `stagingPercentage`. The Windows file's name
  ends in `.exe` (`Brawl-Online-Setup-<version>.exe`), the Linux one in `.AppImage`
  (`Brawl-Online-<version>-<arch>.AppImage`, arch as `x86_64`/`arm64`), the macOS one is the
  `.zip` (`Brawl-Online-<version>-<arch>-mac.zip`). A file with `packages` (a web installer) is
  refused.
- Linux: the launcher runs as an AppImage and `APPIMAGE` holds its absolute path (else no check
  at all: "APPIMAGE env is not defined").
- macOS: the zip next to the dmg in the feed, signed with the same Developer ID (Team ID and bundle
  id) as the running launcher.
- An Electron-era launcher updates into a Tauri-built one through the same feed if the Tauri
  build's Windows installer is an NSIS installer that takes the three switches above (or ignores
  them and still installs silently with `/S`), installs into the same folder (or closes and
  replaces the Electron one), and the feed entry has its SHA-512; and, if the Electron launcher's
  `app-update.yml` has a `publisherName`, the Tauri installer is signed by that same name (the
  old launcher checks it with update_signature.ts). On Linux the new file must again be an
  AppImage; on macOS Squirrel.Mac installs the Tauri zip (same Team ID and bundle id), and the
  Tauri bundle carries a stand-in for ShipIt's relaunch (packaging/mac/README.md). The Tauri
  launcher then reads the same feed,
  the same `.updaterId` (userData must stay the same folder) and the same pending folder.

## Differences from the original

- Payloads (tests/golden_payload.rs, 183 steps from tests/golden/payload.golden.ts: the 9
  endpoints given every odd payload and field kind): the endpoints take the bridge's value as it
  came, with V8's destructuring errors, `checkValidIso`'s path that is no text (Node's
  ERR_INVALID_ARG_TYPE, logged, invalid) and the `JSON.stringify` BigInt error after the work. A
  relative ISO path's `fs` error names the resolved path, as Node does on Windows. `sendBugReport`
  hands the uid and description to the accounts manager as they came
  (`AccountsForMain::send_bug_report_values`); its default turns a uid that is no text into none
  and a description into its `String`, as the typed call needs. The accounts manager is to take
  them as they are. downloadLogs, installUpdate, checkForUpdate, requiredLauncherUpdate,
  runNetworkDiagnostics and listNetplayNetworks are compared on whether they answered and the
  rejection's text only: their work is the dialog's, the updater's or the network's, stand-ins on
  both sides.
- ISO cache: a cached entry whose `valid` is none of the validity names is checked again (the
  original returns the stored value as it is). `serde_json` refuses a number such as `1e999` and
  very deep nesting where `JSON.parse` does not: such a cache file counts as damaged.
- UPnP search: the package also binds a socket to each IPv6 address of the PC. Node sends nothing
  from those (the search's address is an IPv4 one), so they are not made here.
- UPnP description: an `https` location is refused before the description is fetched (the package
  fetches it with TLS and Node then refuses the SOAP call unless the control URL is `http`). The
  outcome is the same unless the control URL is an absolute `http` one.
- UPnP description: a device named by host name is connected to one address after another (Node
  tries the next address after 250 ms). Routers give an IP address. Each connect is libuv's
  (`ppo_http::conn::libuv_tcp_connect`: a refused one to this computer fails at once on Windows, as
  in Node; ppo-http's PORT_NOTES.md, "A refused connect to this computer", has the test).
- NAT-PMP: a gateway that is a name and not an address is not looked up (Node would): no gateway
  is one. It counts as absent.
- `os.networkInterfaces()`: an IPv6 address's netmask and CIDR are not read (nothing uses them).
- A logs zip's compressed bytes are a raw deflate stream (level 6) from `flate2`, not the bytes of
  the zlib in Electron's Node. Every reader gets the same data; the records around the data are
  yazl's, byte for byte.
- A logs zip that would need the ZIP64 format (an entry or the whole past 4 GiB, 65535 entries) is
  an error here; yazl writes ZIP64. Each file is cut to 50 MiB before it is compressed.
- wevtutil, journalctl and dmesg (`gpu_driver_events`), cmd.exe with PowerShell (`update_signature`),
  the traceroute and the update's installer (`update_engine/install.rs`, electron-updater's detached
  `spawnLog`) start through ppo-common's `node_exec` and `node_spawn` (`node_exec.rs` is ppo-common's):
  libuv's search (the current folder, then `PATH`), command line, environment block without the
  Windows-hidden `=` names, handles, flags and job; execFile's `maxBuffer` counted and cut as Node does.
  spawn.json (`tests/golden/spawn.golden.ts`, Windows): `driverEventsText`, `verifyUpdateSignature` with
  its own runner, `countHops` (also stopped at its time limit) and `spawn(installer, args, { stdio:
  "ignore", detached: true })` from Electron's main process, with ppo-common's stand-in as wevtutil.exe,
  powershell.exe, tracert.exe and the installer; `tests/spawn.rs` compares what the program saw and
  each answer. With Rust's `Command` before, all 8 differed: Rust looks in System32 before `PATH`, so the
  real wevtutil and tracert ran in place of the ones `PATH` names (in that run, a read-only query of the
  System log and a trace towards 192.0.2.1, a documentation address, that reached the local router);
  the PowerShell runs got std's unnamed pipes where libuv gives named ones; the installer got the hidden
  variables. `tests/update_engine_live.rs` now compares the installer's environment with
  `process_env()` (Electron's `process.env`), not std's list with the hidden names.
- The default gateway's programs (`net/default_gateway.rs`, network-default-gateway's `spawnCommand`:
  `spawn(cmds[0], cmds.slice(1), { stdio: ["pipe", "pipe", "ignore"] })`, input written and ended) start
  through `node_spawn` too; spawn.json has `v4DefaultGateway` with the stand-in as powershell.exe (an
  answer, a failure). With tokio's `Command` before, both differed: the program's name was quoted on the
  command line. Its output is read whole here, where the package adds `data.toString()` piece by piece.
- A traceroute's output is read as UTF-8 a chunk at a time, as Node's readline does, but a
  character split across two chunks is read whole here.
- A driver event's time is read in ECMAScript's own format, which is what the event log writes. V8
  reads other spellings too ("Nov 26 2026 13:25"); such a time is shown as it was written here.
- `localeCompare` (the order of the GPU feature names) is ICU's for printable ASCII; a name with
  other characters sorts after those, by code.
- The main-loop watch is a task of the async runtime, so it sees that runtime held up, not a
  blocked UI thread; the app may run it on the runtime its endpoints answer from.
- The page's stack is asked for as `unresponsive()` is called, and the line about it is logged from
  a task: the caller must be inside the tokio runtime.
- A log line that ends with an error object (`log.error("...", err)`) has the error's first line
  (`Error: <message>`), not electron-log's stack with JavaScript frames.
- `quitAndInstall`'s 5 second timer is not made: it can never win in the original either
  (`_installUpdate` has settled before the race starts).
- `checkValidIso` with a path that is no text answers "UNVALIDATED" (the original would hand it
  to the check).
- The update engine's requests go through ppo-http's Electron `net` (`NetSession`, one for the
  session "electron-updater", `net.request` with electron-updater's `setHeader` order; the feed's
  redirects followed by it, the download's handed back as the `redirect` event and asked again by
  hand), so they leave as Chromium writes them: `tests/update_engine_live.rs` compares every
  request of `update_engine_live.json` (heads Electron 34 sent to the script's raw server) line
  by line, names in their case and order, and they are the same. On reqwest that test failed:
  every name was lower-case and in hyper's order (`connection`, the given headers, ...,
  `host` last), the feed's request had an extra `accept: */*` (reqwest's), and `Accept-Encoding`
  lacked zstd; a restricted port was tried where Chromium answers `net::ERR_UNSAFE_PORT` (now
  refused before connecting, ppo-http's `RESTRICTED_PORTS`; no golden case of the engine has
  one). Chromium's error names (`net::ERR_...`) are ppo-http's. What ppo-http's net does not do
  as Chromium is in its PORT_NOTES ("Deviations"): no system proxy discovery (the old client read
  the proxy variables; this one uses none), no HTTP cache (the requests say `no-cache` anyway),
  cookies in memory (`net.request` sends and keeps none here), the TLS ClientHello.
  `closeAllConnections` starts a new session (the origins that asked for HTTP/1.1 are forgotten
  with it).
- A cancelled download stops at once and its temporary file is deleted at once (Electron's is
  delete pending until its stream closes; seen as EPERM on stat). Not removed: when Chromium closes
  that file is not known. In the golden's one cancel (a server that stalls after two pieces), the
  file `pending/temp-<installer>` was still listed 1 s after the cancel, and `stat` of it failed
  with EPERM; when it goes after that was not measured. What an outsider could tell: for that
  while the original leaves a name in the pending folder that cannot be opened or stat'ed; the
  port's folder has none.
- Progress events are throttled to one a second as electron-updater does; their number for a slow
  download depends on the timing in both.
- js-yaml's error messages are not ported whole: a feed that is no YAML fails the same way with
  the same code and js-yaml's reason, but without its ` (<line>:<column>)` and the snippet of the
  lines after it. Not done in this pass: the positions are those of js-yaml's reader at the throw,
  which this parser (built otherwise) does not track.
- Error stacks have no JavaScript frames (`Error: <message>` only), in the log line, in the
  "error" event's text and in texts built from a stack.
- A date in a feed (a YAML timestamp) shows as ISO text where JavaScript's `String(date)` would
  give the local long form; the launcher's feeds quote `releaseDate`, so it is text in both.

## Looks wrong in the original

- `tracert` and the default gateway's `powershell` are started without `windowsHide`: each opens a
  console window for as long as it runs (up to 9 s for the traceroute) when the launcher runs
  without a console. The port keeps this.
- `@xmcl/nat-api`: a router whose answer to the search has no `location`, or one that is not an
  `http(s)` address, makes `externalIp()` never settle (the error is thrown inside a promise's
  `then` whose result nobody holds). `getPortMappingPresence` then never returns, and with it
  Help > Network Diagnostics never answers. The port keeps this; the 12 s limit of a bug report
  still applies.
- `@xmcl/nat-api` prints the device's address with `console.log` on every check (kept as a line
  on standard output).
- `@xmcl/nat-api` reads the SOAP answer only under the prefix `s:`; a router that names its
  envelope `SOAP-ENV:` counts as having no UPnP.
- `@xmcl/nat-api`'s NAT-PMP client listens to one datagram only, and a datagram shorter than 12
  bytes throws inside Node's event handler (an uncaught exception in the main process). The port
  counts such an answer as none.
- `fast-xml-parser` turns a control URL such as `0123` into the number 123, and `0`, `0.0` and
  `false` count as no URL at all. The port does the same.
- `fs.utimes` of the launcher's Node on Windows cannot set a time past 2106 (it wraps at 2^32
  seconds); only the golden script met this.
- `getCgnatPresence`: a traceroute that was stopped after seeing two or more hops says "present",
  although it did not reach the address.
- `driverEventLines` leaves a hexadecimal character reference (`&#x41;`) as written, and a
  decimal one above 65535 becomes another character (`String.fromCharCode` keeps 16 bits). The
  port does the same.
- `AppUpdater.quitAndInstall` races the install against a 5 s timeout that cannot fire first, so
  "Timed out after 5s trying to install update." is never the answer; and its timer is left
  running.
- `installUpdate` answers `{ success: true }` as soon as the installer was asked to run, whatever
  becomes of it.
- `update_signature.ts` runs PowerShell through `execFile` without `windowsHide`, as
  electron-updater does.
- electron-updater (all kept by the port):
  - `ECONNREFUSED` is meant to be tried again three times, but under Electron's `net` the error
    has no code, so a refused feed fails at once.
  - The download's redirect count is never increased, so its redirects have no limit.
  - The download error text drops the port: `Cannot download "http://127.0.0.1/s/..."`.
  - The `minimumSystemVersion` log line prints the OS version twice ("Current OS version
    10.0.22631 is less than the minimum OS version required 99.0.0 for version 10.0.22631"), not
    the update's version.
  - "Update has already been downloaded to <path>)." has a stray parenthesis.
  - A feed whose `sha512` is hex (not base64) downloads, but the cached file never matches it, so
    it is downloaded again at every check.
  - Only a `null` `fileName` in update-info.json counts as a damaged cache entry; another wrong
    type is used as a file name.
  - A file URL starting with `/` is taken relative to the feed's host, dropping its path.
  - `checkForUpdatesAndNotify` leaves the download's promise without a handler for its
    rejection (an unhandled rejection when the download fails; logged as the original logs it
    since 2026-12-15, see "checkForUpdatesAndNotify" above).
  - After a missing installer is opened with `shell.openPath`, Electron quit (exit code 0 in its
    "quit" event) but its process did not end in the test run; it had to be stopped.
