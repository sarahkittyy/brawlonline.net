# ppo-main: port notes

The main module's services (`launcher/src/main`), apart from what the app itself has (the window,
the app's life) and what `ppo-platform` has. Work in progress: see "What is left".

## What is ported

| TypeScript | Rust | Tests ported / total | Golden cases and other checks |
| --- | --- | --- | --- |
| `main/verify_iso.ts` | `verify_iso.rs` | 11 / 11 (2 of them only run with a real disc image, as in the original) | `verify_iso.json`: 68 headers described, 7 MD5s, 10 game data judged, 18 files each checked 7 ways (no DolphinTool, 4 answers of it, 2 failures) with their progress reports, 2 missing files, 33 cache files each read for 2 images in 2 ways (the answer and the cache file as it is left) |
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
| `stun` 2.1.0 (package) | `net/stun.rs` | - | `network.json`: the binding request's bytes; 328 messages through `decode` and `getXorAddress` (175 the package rejects): IPv4 and IPv6 addresses, other attributes, wrong lengths, cut short, single bytes replaced |
| `@xmcl/nat-api` 0.4.3 (package) | `net/nat_api.rs`, `net/xml.rs`, `net/http1.rs` | - | `network.json`, with the package's sockets replaced and a router on 127.0.0.1: the search datagram and where it goes; 82 routers (answers to the search, descriptions, SOAP answers) with the outcome (found, the package's error text, or never answered) and the bytes of the GET and POST requests; the NAT-PMP request, its socket's options and port, and 98 answers to it |
| `network-default-gateway` 2.0.2 (package) | `net/default_gateway.rs` | - | `network.json`: 97 runs of the package's Windows, Linux and macOS classes with given program outputs: every program it starts with its arguments and input, and the gateway or that it failed |

## What is left

- electron-updater itself: the `UpdateEngine` of `app_updater.rs` has no implementation yet. It is
  the feed's check (`latest.yml` and its like from `launcherUpdates`, the version comparison),
  the download to electron-updater's folder with the SHA-512 check and the progress events, the
  system notification, and the install (the `Installer` step). Until it exists the app can give
  `AppUpdater` an engine that finds nothing.
- `app_updater.rs` has no golden file (its 24 tests are ported).
- `systemInfo` and `logFiles` of setup.ts are not exported, so no golden file was made of them:
  the Rust is checked by its own tests only.

## Endpoints left to the app

`showOpenDialog`, `openInNewBrowserWindow`, `onDragStart` (the window's) and `takeBrawlLinks`,
`getAppBootstrapSync` (the app's life) are not registered by `setup` (`setup::LEFT_TO_THE_APP`).
`getAppBootstrapSync` answers with `appUpdater.getUpdateState()`: `AppUpdater::get_update_state`.
The events `brawlLink_arrived` is the app's too.

## The install step (electron-updater 6.8.9, read from `launcher/node_modules/electron-updater/out`)

This is what an `UpdateEngine` and its `Installer` have to do to be the same launcher. None of it
is ported yet.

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
  `ERR_UPDATER_CHANNEL_FILE_NOT_FOUND`. `ECONNREFUSED` is tried again up to three times, after 0,
  1 and 2 seconds. The answer is read with js-yaml.
- The version must be a semver version (else `ERR_UPDATER_INVALID_VERSION`). Equal to the running
  one: no update. `minimumSystemVersion` above `os.release()`: no update. `stagingPercentage`
  (parseInt, of 100) against bytes 12 to 15 of the staging id as a big-endian number over
  0xffffffff: no update when the id's share is not below it. Then newer by semver: an update
  (older never: `allowDowngrade` is off). "update-not-available" or "update-available" is
  emitted, and with `autoDownload` the download starts and its promise and cancellation token are
  in the check's answer; a check during a download gets the same promise.
- `checkForUpdatesAndNotify`: once the download's promise resolves, a system notification with
  the title "A new update is ready to install" and the body "<app name> version <version> has
  been downloaded and will be automatically installed on exit".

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
- macOS (`MacUpdater`, only when `MAC_SELF_UPDATE` is on; today the mode is "download" and
  nothing is downloaded): the downloaded file is the zip (`.zip` of the feed, the arm64 one on
  Apple silicon when the feed has one). After the download an HTTP server on `127.0.0.1`, port 0,
  is started: `/` with the Basic credentials `autoupdater:<64 random bytes as base64 with / and +
  replaced by _ and ->` answers `{ "url": "http://127.0.0.1:<port>/<128 hex digits>.zip" }`, and
  that path answers the zip. Electron's own autoUpdater (Squirrel.Mac) is given that server as
  its feed with the headers `Cache-Control: no-cache` and `Authorization`, "update-downloaded"
  is emitted, and with `autoInstallOnAppQuit` Squirrel is told to check at once so it has the
  update staged. `quitAndInstall()` calls Squirrel's `quitAndInstall()` when it has it, else
  waits for Squirrel's "update-downloaded" (asking it to check if it was not asked yet) and calls
  it then. Squirrel.Mac replaces the app bundle and restarts; there is no `install()`, which is
  why `marksInstalls` is false there. WKWebView has no Squirrel: a Tauri macOS build needs its
  own replacement of the bundle (unzip beside the bundle, swap, relaunch).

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

## Differences from the original

- ISO cache: a cached entry whose `valid` is none of the validity names is checked again (the
  original returns the stored value as it is). `serde_json` refuses a number such as `1e999` and
  very deep nesting where `JSON.parse` does not: such a cache file counts as damaged.
- UPnP search: the package also binds a socket to each IPv6 address of the PC. Node sends nothing
  from those (the search's address is an IPv4 one), so they are not made here.
- UPnP description: an `https` location is refused before the description is fetched (the package
  fetches it with TLS and Node then refuses the SOAP call unless the control URL is `http`). The
  outcome is the same unless the control URL is an absolute `http` one.
- UPnP description: a device named by host name is connected to one address after another (Node
  tries the next address after 250 ms). Routers give an IP address.
- NAT-PMP: a gateway that is a name and not an address is not looked up (Node would): no gateway
  is one. It counts as absent.
- `os.networkInterfaces()`: an IPv6 address's netmask and CIDR are not read (nothing uses them).
- A logs zip's compressed bytes are a raw deflate stream (level 6) from `flate2`, not the bytes of
  the zlib in Electron's Node. Every reader gets the same data; the records around the data are
  yazl's, byte for byte.
- A logs zip that would need the ZIP64 format (an entry or the whole past 4 GiB, 65535 entries) is
  an error here; yazl writes ZIP64. Each file is cut to 50 MiB before it is compressed.
- Programs are found as Rust's `Command` finds them. Node (libuv) on Windows looks in the current
  folder before `PATH`.
- A traceroute's output is read as UTF-8 a chunk at a time, as Node's readline does, but a
  character split across two chunks is read whole here.
- `execFile`'s `maxBuffer` is counted in bytes here; Node counts characters once the output is
  text (the same for ASCII output).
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
