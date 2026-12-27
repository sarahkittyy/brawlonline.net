# ppo-main

The main module's services: the disc image check (`verify_iso.rs`, `check_iso.rs`), network
diagnostics (`network_diagnostics.rs`, `network_report.rs`, `traceroute.rs`, `netplay_networks.rs`,
and `net/` for the STUN, UPnP/NAT-PMP and default gateway packages it follows), the logs zip
(`logs_archive.rs`), the watchers (`gpu_driver_events.rs`, `hang_watch.rs`, `drawing_info.rs`), the
launcher's own update (`app_updater.rs`, `update_signature.rs`, `update_engine/`) and the module's
endpoints (`setup.rs`). The window and the app's life are the app's; who and where the app is and the
log are `ppo-platform`'s.

## Endpoints left to the app

`showOpenDialog`, `openInNewBrowserWindow`, `onDragStart` (the window's) and `takeBrawlLinks`,
`getAppBootstrapSync` (the app's life) are not registered by `setup` (`setup::LEFT_TO_THE_APP`).
`getAppBootstrapSync` answers with `AppUpdater::get_update_state`. The event `brawlLink_arrived` is
the app's too.

## What the app must feed

- `IsoChecker::new(user_data, events)`: the userData folder and the page's event sender. The Dolphin
  manager implements `check_iso::GameDataDolphin` (`bundledDolphinReady()`, `dolphinToolPath()`).
- Network diagnostics need nothing: `NetworkEnv::default()` is the real network. Whoever races
  `get_network_diagnostics` against a timeout (the bug report) spawns it as a task, so it runs on.
- The freeze watch (`hang_watch.rs`): one `watch_window(window, log, now, STACK_WAIT_MS)` for the main
  window (`window` implements `WatchedWindow`; `log` writes a warn line to main.log; `now` is
  `js::date_now`). The app calls `unresponsive()`, `responsive()` and `render_process_gone(details)`
  as the web view reports them, the answer of `watch_child_processes(log)` for every other process
  of the web view that ended, and `watch_main_loop(log, MainLoopOptions::default())` once, inside the
  runtime whose being held up should be seen, and `watch_window_thread(log, post, WindowThreadOptions::default())`
  once beside it (`post` runs the work on the window thread: Tauri's `run_on_main_thread`, false once the app
  quits; every call from the page and every event to it go through that thread). What the web views give:
  - WebView2 (Windows): `ProcessFailed` (page process exited with a reason and exit code, page
    unresponsive, GPU and utility processes ending). No event for the page answering again (it needs
    a message from the page) and no call for a frozen page's JavaScript stack: the stack is `None`
    and the log says it could not be read. `JS_CALL_STACKS_FEATURE` and `JS_CALL_STACKS_POLICY` serve
    only a Chromium-based view that has such a call.
  - WKWebView (macOS): `webViewWebContentProcessDidTerminate` only (no reason, no exit code).
  - WebKitGTK (Linux): `is-web-process-responsive` both ways and `web-process-terminated` with a
    reason, no exit code (app/src/linux/webview.rs `watch_process`, which also loads the page again
    after its process ended, three times a run at most: else the window stays grey).
- system.txt's drawing lines (`drawing_info.rs`): `describe_gpu_status` takes Chromium's GPU feature
  status as JSON or `None` ("unknown"); `describe_display_session` takes the environment and a
  command line switch's value ("" when there is none); `describe_displays` takes the screens and the
  one the window is on.
- `setup(registry, events, MainSetup)`: the app implements `setup::AppForMain` (paths, version,
  platform and arch as Node names them, the bootstrap's OS name, `new Date().toString()` through
  `setup::js_date_string`, the web view's version, CPU, memory, GPU, environment, switches, screens,
  the save dialog and "show in folder"); the Dolphin manager `setup::DolphinManagerForMain`; the
  settings `setup::SettingsForMain` and `app_updater::UpdaterSettings`; the accounts manager
  `setup::AccountsForMain`. `setup` gives back `UpdateEvents`, the engine's listener: it tells the
  `AppUpdater` first, then the page.
- `AppUpdater::new(engine, settings, UpdaterEnv)` before `setup`; then `verify_pending_update()`,
  `check_for_updates(true)` at the start and `start_periodic_checks()`. `DolphinManager.isBusy` goes
  to `AppUpdater::set_busy_check`, and the Dolphin manager's launch gate calls
  `AppUpdater::assert_up_to_date` (`LauncherUpdateRequiredError`).
- The update engine, `update_engine::AutoUpdater::new(env, app, ops, None)`:
  - `EngineApp`: `before_quit_for_update`, `quit` and `show_notification(title, body)`;
  - `EngineEnv`: platform and arch as Node names them, the version, the product name ("Brawl
    Online"), whether it is packaged, userData (`.updaterId`), the cache folder
    (`update_engine::app_cache_dir`), `app-update.yml`'s path (`<resources>/app-update.yml`;
    `dev-app-update.yml` beside the app when unpackaged), the resources folder (elevate.exe),
    `os.release()`, the web view's Accept-Language ("en-US"), the clock, random bytes and the log;
  - the app's "quit" event with its exit code to `AutoUpdater::on_app_quit(code)` (the install on
    quit), after the app's own quit steps;
  - `set_listener(UpdateEvents)`, `set_install_hook(|| app_updater.mark_install_started())`, and the
    `autoUpdateLauncher` setting to `set_auto_install_on_app_quit`;
  - `install::SystemOps` opens a missing installer with `explorer` / `open` / `xdg-open`; the app may
    give its own `InstallOps`.

## The update engine

The engine follows electron-updater 6.8.9 (with builder-util-runtime 9.7.0, semver 7.7.4 and the
js-yaml it bundles), so earlier launchers and this one share the feed, the cache folder, `.updaterId`
and the installers.

The check:

- Nothing is asked unless the app is packaged or `forceDevUpdateConfig` is set. A check while one
  runs gets the running one.
- The feed is `launcherUpdates` with a `/` added at its end if missing. The file is `latest.yml`
  (Windows), `latest-mac.yml` (macOS), `latest-mac-x64.yml` (Intel Macs), `latest-linux.yml` (Linux x64) or
  `latest-linux-<arch>.yml`.
  The URL is `new URL(file, base)`; the base's query is kept, else `noCache=<Date.now() in base 32>`
  is added. The header `x-user-staging-id` carries `<userData>/.updaterId` (made at the first check: a
  UUID v5 of 4096 random bytes).
- The requests go through ppo-http's Chromium net (`NetSession` for the session "electron-updater",
  no cache), headers in this order: `Host`, `Connection: keep-alive`, `x-user-staging-id` (the feed)
  or `accept: */*` (the download), `User-Agent: electron-builder`, `Cache-Control: no-cache`,
  `Sec-Fetch-Site: none`, `Sec-Fetch-Mode: no-cors`, `Sec-Fetch-Dest: empty`,
  `Accept-Encoding: gzip, deflate, br, zstd`, `Accept-Language: en-US`. The feed's redirects are
  followed by the session; the download's are taken by hand (a new request, no limit). No time limit.
- A 404 is `Cannot find channel "<file>" update info: ...` (`ERR_UPDATER_CHANNEL_FILE_NOT_FOUND`). A
  refused connection is not tried again (Chromium's errors have no `ECONNREFUSED` code). A download
  error says `Cannot download "<url without the port>", status <code>: <message>`.
- The version must be semver (`ERR_UPDATER_INVALID_VERSION`). Equal: no update.
  `minimumSystemVersion` above `os.release()`: no update. `stagingPercentage` against bytes 12 to 15
  of the staging id (big-endian, over 0xffffffff): no update unless the share is below it. Then newer
  by semver is an update (never a downgrade). With `autoDownload` the download starts; a check during
  a download gets the same download.
- `checkForUpdatesAndNotify`: when the download resolves, a notification "A new update is ready to
  install" / "<app name> version <version> has been downloaded and will be automatically installed
  on exit". A failed download is an unhandled rejection for each such call: the engine logs
  `Unhandled rejection <error>` (unscoped, error) once app_updater.rs' watcher of that download has
  logged its own line (`UpdateEngine::report_unhandled_rejections`). A check that joins a download
  between its end and its watcher's reaction logs nothing for it.

The download:

- The folder is `<cache>/<updaterCacheDirName of app-update.yml, else the app's name>/pending`;
  `<cache>` is `%LOCALAPPDATA%` (or `~/AppData/Local`), `~/Library/Caches` or `$XDG_CACHE_HOME` (or
  `~/.cache`).
- The file is downloaded as `temp-<name>` and renamed (EBUSY tried again every 500 ms, 60 times);
  `update-info.json` beside it names the file and its SHA-512. A file already there with the feed's
  SHA-512 is used again. The SHA-512 is checked as it comes in; on Windows the installer's signature
  is then checked (`update_signature.rs`, with `publisherName`) before the rename.
- "download-progress" (total, delta, transferred, percent, bytesPerSecond, at most one a second),
  then "update-downloaded" and the quit handler: a quit with exit code 0 and
  `autoInstallOnAppQuit` runs `install(true, false)`. A cancelled download emits "update-cancelled",
  stops at once and deletes its files at once.

The install step: `quitAndInstall(isSilent, isForceRunAfter)` logs "Install on explicit
quitAndInstall", calls `install(isSilent, isSilent ? isForceRunAfter : autoRunAppAfterInstall)` and,
if that answers true, emits `before-quit-for-update` and quits in the next turn. The launcher calls
`quitAndInstall(false, true)`. There is no 5 s timer raced against it (it could never fire first).
`install` runs once ("install call ignored: quitAndInstallCalled is set to true"), fails with "No
update filepath provided, can't quit and install" when nothing was downloaded, logs
`Install: isSilent: <b>, isForceRunAfter: <b>`, and the AppUpdater's mark file is written first.

- Windows (`install.rs`): the installer starts detached, output ignored, from the launcher's working
  folder with its environment plus `ORIGINAL_XDG_CURRENT_DESKTOP=undefined` (`child_process_env`), as
  `<pending>\<Setup>.exe --updated [/S] [--force-run]` (`/S` on the install on quit, `--force-run`
  with `isForceRunAfter`), logged first as `Executing: <file> with args: <args joined with commas>`.
  `isAdminRightsRequired`, or a start failing with `UNKNOWN` or `EACCES`, runs the same through
  `<resources>\elevate.exe`; `ENOENT` opens the installer with the shell; other failures are the
  "error" event, after electron-updater's `Cannot run installer: ...` line. The answer is true as soon
  as the start was asked for. An installer that does not start logs and emits its error before the
  quit steps.
- Linux: `APPIMAGE` must be absolute (`ERR_UPDATER_OLD_FILE_NOT_FOUND`). `keep_appimage_name` renames
  the download inside `pending` to the running AppImage's name (warns and goes on if that fails) and
  logs `Installing the update as <APPIMAGE>`. The running AppImage is deleted and `mv -f` moves the
  download to its path, or, when the names differ and the running one holds a `d.d.d` version, to
  the download's name in that folder ("appimage-filename-updated"). With `isForceRunAfter` it starts
  detached with `APPIMAGE_SILENT_INSTALL=true`, else it is run and waited for with
  `APPIMAGE_EXIT_AFTER_INSTALL=true` as well.
- macOS (`mac.rs`, only with `MAC_SELF_UPDATE`; otherwise the mode is "download" and nothing is
  downloaded): the feed's `.zip` (arm64 first on arm64). A bundle swap of the launcher's own (not
  Tauri's updater plugin, whose feed and signature differ): the zip is staged at once with
  `autoInstallOnAppQuit`, else at `quitAndInstall`; refused from a read-only place (the DMG, App
  Translocation) with Squirrel's message; `ditto -x -k` into `<updater cache>/installing`, one app
  bundle in it, `codesign --verify --deep --strict -R=<the running app's designated requirement>`
  (an ad-hoc build never updates itself). A failed staging is an updater error. A detached `/bin/sh`
  waits for the launcher to end, swaps the bundles (the old one put back on failure), opens the new
  app for `quitAndInstall`, and logs to `<updater cache>/install.log`. `has_install()` stays false.
  Tested in `tests/mac_install.rs` and end to end on a Mac (packaging/mac/README.md).

Not done, as the launcher never reaches them: differential downloads (`disableDifferentialDownload`),
the web installer (refused with its error), deb/rpm/pacman, providers other than `generic`,
prereleases, channels and downgrades.

electron-updater quirks the engine keeps: the download's redirects have no limit; the download error
drops the port; the `minimumSystemVersion` line prints the OS version twice; "Update has already been
downloaded to <path>)." has a stray parenthesis; a hex `sha512` downloads again at every check; only
a `null` `fileName` in update-info.json is a damaged entry; a file URL starting with `/` drops the
feed's path; `installUpdate` answers `{ success: true }` as soon as the installer was asked to run.

## What packaging must keep

- `<resources>/app-update.yml` with `provider: generic`, `url:` the feed, `updaterCacheDirName:
  brawl-online-launcher-updater` (without it the app's name is used and the old folder is left
  behind) and, when the installer is signed, `publisherName:` (the signature check runs only then; a
  missing file skips it, other read errors fail the download).
- `<resources>/elevate.exe`.
- The Windows installer takes `--updated` (silent when updated), `/S`, `--force-run`, reads
  `BRAWL_ONLINE_UPDATE_DIR`, and closes a running launcher itself.
- The feed: `latest.yml`, `latest-linux.yml`, `latest-linux-arm64.yml`, `latest-mac.yml`, `latest-mac-x64.yml`, each with
  `version`, `files` (`url` relative or absolute, `sha512` base64, `size`, optional
  `isAdminRightsRequired`), the old `path`/`sha512` form, `releaseDate`, optional
  `minimumSystemVersion` and `stagingPercentage`. Files: `Brawl-Online-Setup-<version>.exe`,
  `Brawl-Online-<version>-<arch>.AppImage` (`x86_64`/`arm64`), `Brawl-Online-<version>-<arch>-mac.zip`.
  A file with `packages` (a web installer) is refused.
- Linux runs as an AppImage with `APPIMAGE` set (else no check: "APPIMAGE env is not defined").
- macOS: the zip next to the dmg, signed with the same Developer ID (Team ID and bundle id).
- Earlier launchers update into this one through the same feed when the Windows installer is NSIS
  taking the switches above, installs into the same folder, the feed entry has its SHA-512 and, if
  their `app-update.yml` has a `publisherName`, the installer is signed by that name. Linux needs an
  AppImage again; on macOS Squirrel.Mac installs the zip (same Team ID and bundle id), and the bundle
  carries a stand-in for ShipIt's relaunch (packaging/mac/README.md). userData must stay the same
  folder (`.updaterId`).

## Files and programs

File deletes, renames and copies are libuv's (ppo-common's `node_fs`): the start's `clearTempFolder`
(`rm_blocking`), the install-started mark, the logs zip's rename and `.partial` unlink, and the
engine's unlinks, renames (EPERM or EBUSY on a held or read-only target) and cache emptying. A file
another program holds open shared for delete is left pending, so clearing the temp folder fails with
ENOTEMPTY (`tests/clear_temp_held.rs`).

wevtutil, journalctl and dmesg, cmd.exe with PowerShell, the traceroute, the default gateway's
programs and the installer start through ppo-common's `node_exec` and `node_spawn`: libuv's search
(the current folder, then `PATH`, not System32 first), command line, environment block without the
Windows-hidden `=` names, handles, flags and job; `maxBuffer` counted and cut as Node does.
Every one of them starts with `windowsHide` (no console window: the launcher has none, so a console
program would open one of its own; bug reports #786 and #843).

## Behaviours to know

- Endpoints take the bridge's value as it came, with V8's destructuring errors and the endpoint wrapper's
  BigInt error after the work. `checkValidIso` with a path that is no text answers "UNVALIDATED"; a
  relative path's error names the resolved path. `sendBugReport` hands uid and description on as they
  came (`AccountsForMain::send_bug_report_values`).
- ISO cache: an entry whose `valid` is none of the validity names is checked again; a cache file
  `serde_json` refuses (`1e999`, very deep nesting) counts as damaged. Opening a folder fails at the
  read: `EISDIR: illegal operation on a directory, read`, no path.
- UPnP (`net/nat_api.rs`, after `@xmcl/nat-api` 0.4.3): the search goes from IPv4 sockets only; an
  `https` location is refused before the description is fetched; a host name's addresses are tried
  one after another; the SOAP answer is read only under the prefix `s:`; a router whose search answer
  has no usable `location` makes the check never settle (the bug report's 12 s limit still applies);
  the device's address is printed on standard output on every check; `fast-xml-parser` turns a
  control URL such as `0123` into 123, and `0`, `0.0` and `false` are no URL.
- NAT-PMP: a gateway that is a name is not looked up (no gateway); only one datagram is read, and one
  shorter than 12 bytes counts as no answer.
- `os.networkInterfaces()`: an IPv6 address's netmask and CIDR are not read.
- `getCgnatPresence`: a traceroute stopped after two or more hops says "present".
- Logs zip: raw deflate (level 6) from `flate2`, yazl's records byte for byte; anything that would
  need ZIP64 (an entry or the whole past 4 GiB, 65535 entries) is an error; each file is cut to
  50 MiB first.
- A traceroute's output is read as UTF-8 a chunk at a time; a character split across chunks is read
  whole.
- Driver event times are read in ECMAScript's own format (what the event log writes); other
  spellings are shown as written. A hexadecimal character reference stays as written, and a decimal
  one above 65535 keeps 16 bits.
- `localeCompare` (GPU feature names) is ICU's for printable ASCII; other names sort after, by code.
- The main-loop watch is a task of the async runtime: it sees that runtime held up, not a blocked UI
  thread. The page's stack is asked for when `unresponsive()` is called and its line logged from a
  task, so the caller must be inside the tokio runtime.
- A log line that ends with an error has the error's first line (`Error: <message>`); error stacks
  have no JavaScript frames, in the log, the "error" event and texts built from a stack.
- js-yaml's errors keep the code and the reason but not ` (<line>:<column>)` and the snippet. A YAML
  date shows as ISO text (the feeds quote `releaseDate`).

## Tests

The golden files in `tests/golden/` were recorded from earlier launcher builds and the packages this
crate follows; the tests hold this crate to them:

- `verify_iso.json`, `verify_iso_unreadable.json` (Windows): headers, MD5s, game data, the checks
  with their progress and cache files, unreadable images and their errors.
- `network.json`: traceroute hop readers, report texts, the STUN messages, 82 UPnP routers and 98
  NAT-PMP answers with the bytes sent, 97 default gateway runs, `net.isIP`.
- `logs_archive.json`: Dolphin.ini texts, folder listings, six zips byte for byte (with the recorded
  compressed bytes) and the refused names.
- `watchers.json`: wevtutil outputs and kernel logs, GPU statuses, sessions, screens, hang watch runs.
- `update_signature.json`: distinguished names through `parseDn` and 141 checks with given PowerShell
  answers.
- `update_engine.json`: electron-updater's own rules (semver, js-yaml, staging, decisions, URLs,
  files, progress, errors, notification texts, NSIS and AppImage installs).
- `update_engine_live.json`: electron-updater 6.8.9 in an earlier launcher against a raw server on
  127.0.0.1: 46 scenarios with every request's head, the events, the log, the cache folder and
  update-info.json's bytes, and 4 install runs with `examples/installer_stand_in.rs`.
  `tests/update_engine_live.rs` runs the engine against the same server; the throttled progress
  count, stack frames and a cancelled download's temporary file are compared loosely.
- `spawn.json` (Windows): what started programs see (command line, environment, folder, flags,
  handles, console, job), with ppo-common's probe standing in for each program.
- `payload.json`: the endpoints given every odd payload (`tests/golden_payload.rs`).

Some tests compare with Node itself when `node` is on PATH (file times, local time fields, `readdir`
order, `execFile` through the shell) and are skipped otherwise.

`tests/network.rs`' router and `tests/update_engine_live.rs`' feed use TCP on 127.0.0.1. Connections
of this PC to itself sometimes stop getting through for minutes: a case is run again (at most 3
times, with the reason printed) only when `ppo_common::testing::loopback`'s watcher saw a connection
held up while it ran, or fewer requests reached the router than its record has.
