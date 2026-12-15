# The window: port notes

Work package 6 of `PORTING.md`: the window, the web view's behaviour, menus, dialogs, drag and
drop, and the two URL schemes. The code is `app/src/` (the Tauri app) and `src/tauri/bridge/` (the
page's bridge). The original is `src/main/main.ts` (`createWindow`), `interface_zoom.ts`, `menu.ts`,
`app_scheme.ts`, `main/setup.ts` (dialog, drag), `browser_window_manager.ts`, `preload.ts` and
`game_assets/setup.ts` (the asset scheme).

Everything below was compared on one PC: Windows 11 (22631), one screen of 2560 x 1440 at 100 %,
WebView2 runtime 158, against the Electron launcher of this checkout (Electron 34.5.8, Chromium 132)
built for production, both running side by side with scratch profiles. **Nothing was compiled or
run on macOS or Linux.**

In the tables, "win" is `yes` when the row was compared with the running Electron launcher on
Windows, `code` when it rests on reading the code and documentation only. macOS and Linux are
`no` everywhere (see "Not verified").

## Where things are

| File | What |
|------|------|
| `src/window.rs` | `createWindow`: the main window, its size and place, when it shows, the zoom's wiring |
| `src/interface_zoom.rs` | `interface_zoom.ts`, with its 8 tests |
| `src/webview_windows.rs` | Windows: the WebView2 environment (schemes, browser arguments), the web view's settings and events, the menu bar's hiding, keys |
| `src/protocols.rs` | the answers of `app://launcher/` and `game-asset://cache/` |
| `src/menu.rs` | `menu.ts` |
| `src/dialog.rs` | `ipc_showOpenDialog` |
| `src/file_drag.rs` | `onDragStart` |
| `src/dropped_files.rs` | `window.electron.utils.getFilePath(file)` |
| `src/browser_windows.rs` | `browser_window_manager.ts` |
| `src/shell.rs` | the channels the shell answers itself (`shell::owns`) |
| `src/legacy_storage.rs`, `src/leveldb.rs` | `takeLegacyLocalStorage`: the Electron profile's localStorage carried over, and app_scheme.ts's file:// move (section 8) |
| `src/host.rs` | routing; `sidecar_call`, `open_replay_file`, `app_settings` |
| `src/env.rs` | development, START_MINIMIZED, the folders; a build for the installer (`PPO_PACKAGED=1`: Rust backend, page and icons in `resources`) |
| `../packaging/win/` | the Windows package and installer (section "Packaging (23)") |
| `tests/package_update_feed.rs` | the update engine against a made package's feed (ignored by default) |
| `src/life.rs`, `src/links.rs`, `src/single_instance.rs`, `src/shutdown.rs`, `src/applog.rs` | the life of the app (section 7) |
| `src/sidecar.rs`, `src/tauri/sidecar/` | the old main process while it runs beside this one |
| `src/host/` | what the crates' setups ask of the app (section 9): `services.rs` gathers them |
| `src/tauri/bridge/zoom_wheel.ts` | Ctrl + wheel, told to the shell |
| `tools/parity/probes/webview.js`, `game_asset.js` | page-side probes |
| `tools/parity/input.mjs`, `dialog.mjs`, `drop.mjs`, `drag.mjs`, `winput.ps1` | checks with real keys, the real mouse and system windows |

Channels the shell answers: `showOpenDialog`, `openInNewBrowserWindow`, `onDragStart`,
`takeLegacyLocalStorage`, and three of the bridge's own: `ppo:zoomWheel`, `ppo:filePath`,
`ppo:filePathPosted`, and main.ts's `takeBrawlLinks`. Calls added to the sidecar
(`src/tauri/sidecar/main.ts`): `sidecar:openReplayFile`, `sidecar:beforeQuit`,
`sidecar:windowCreated`, its `log` and `quit` messages, and its "second instance" mode.

## 1. The web view

| Behaviour | Electron does | Tauri did before | Tauri does now | How proved | win | mac | linux |
|---|---|---|---|---|---|---|---|
| Page address and origin | `app://launcher/index.html`, origin `app://launcher` | `http://app.localhost/` on Windows | `app://launcher/index.html` (own WebView2 environment registers the scheme) | `webview.js`: location, origin, `isSecureContext`, `crossOriginIsolated` same | yes | no | no |
| Right click | no menu; the page gets `contextmenu` | Edge's menu (Back, Reload, Save as, Print, Inspect) | no menu; the page gets `contextmenu` | `input.mjs`: no window appears, same events | yes | no | no |
| Right click, development | a menu with "Inspect element" only | Edge's menu | Edge's menu cut down to its "Inspect" item | by hand on Tauri; not against an Electron development build | code | no | no |
| F5, Ctrl+R, Ctrl+Shift+R | nothing (no Reload item outside development) | reload | nothing; the page sees the key | `input.mjs` | yes | no | no |
| Ctrl+P, Ctrl+F, F3, Ctrl+G, Ctrl+J, Ctrl+U, Ctrl+H, Ctrl+S, Ctrl+N, Ctrl+T, F7 | nothing | print, find, downloads, caret browsing... | nothing; the page sees the key | `input.mjs` | yes | no | no |
| F12, Ctrl+Shift+I, Ctrl+Shift+J, Ctrl+Shift+C | nothing outside development | developer tools | nothing outside development | `input.mjs` | yes | no | no |
| Alt+Left, Alt+Right, BrowserBack key | nothing | history back and forward | nothing | `input.mjs` | yes | no | no |
| Mouse back button | goes back in history | goes back | goes back | `input.mjs` (same in both; neither stops it) | yes | no | no |
| Ctrl with + = - _ 0, Ctrl + wheel | change the Interface Size setting (window grows, page keeps its room) | the browser's own zoom | the same setting, same sizes (1406 x 821 at 110 %, 1154 x 679 at 90 %, page 1264 x 711 throughout) | `input.mjs`; `interface_zoom.rs` tests | yes | no | no |
| Ctrl+Alt+=, Ctrl+Shift+0 | nothing | zoom | nothing | `input.mjs` | yes | no | no |
| Pinch zoom, swipe to go back | none | both | both switched off (`IsPinchZoomEnabled`, `IsSwipeNavigationEnabled`) | setting only: no touch device here | code | no | no |
| Status bar (link address at the window's edge) | none | shown | none | setting (`IsStatusBarEnabled`) | code | no | no |
| Autofill, "save password?" | none | both | none | settings | code | no | no |
| Spellcheck | inputs have `spellcheck` true, textarea and editable true | same | same | `webview.js` (`inputs.spellcheck`); the red lines themselves not compared | yes | no | no |
| Scrolling, scrollbars | overlay off, the page's `::-webkit-scrollbar` styles | same | same | `webview.js`: computed scrollbar styles, widths and `scrollbar-gutter` same; a wheel turn scrolls the same distance (`input.mjs`) | yes | no | no |
| `window.open`, `target=_blank` | the system browser opens it; no window | a web view window | `open_external` + deny | code path only (not run, so as not to open a browser on the PC in use) | code | no | no |
| Navigation away from the page | allowed (nothing in main.ts stops it) | allowed | allowed | `webview.js` does not navigate; code | code | no | no |
| Error page when a load fails | an empty window | Edge's error page | an empty window (`IsBuiltInErrorPageEnabled` off) | setting | code | no | no |
| Downloads | Electron's save dialog | Edge's download bubble | **Edge's download bubble** (not changed; the page never downloads) | listed below | - | no | no |
| Permission requests (notifications, clipboard, microphone, MIDI...) | granted without a prompt | a prompt | granted without a prompt (`PermissionRequested`) | `webview.js` asks and gets them; the states asked ahead differ (see Differences) | yes | no | no |
| Sound before the first click | plays | blocked | plays (`--autoplay-policy=no-user-gesture-required`) | `game_asset.js` plays a sound | yes | no | no |
| `window.close()` | closes the window (the launcher quits) | nothing | closes the window (`WindowCloseRequested`) | code; not run (the page never calls it) | code | no | no |
| Element made fullscreen (`requestFullscreen`) | fills the screen | stays in the window | fills the screen (`ContainsFullScreenElementChanged`) | code; the window's own full screen is F11, section 3 | code | no | no |
| Window title | the app's name; the page's `<title>` never changes it | the page's title | the app's name ("Brawl Online-dev" in a checkout run) | `input.mjs` window list | yes | no | no |
| `navigator.userAgent`, `userAgentData` brands, `Sec-CH-UA` | Chrome 132 with the launcher's name and Electron 34.5.8 | Edge 158 | Electron's strings (`Emulation.setUserAgentOverride`) | `webview.js` | yes | no | no |
| `navigator.language(s)`, `Accept-Language` | the system's language as Chromium names it | Edge's list | the same (the environment's language, and `acceptLanguage` of the user agent override) | `webview.js` on an en-US system; other languages by a table from Chromium's source, with a test | yes | no | no |
| `devicePixelRatio`, zoom, inner size | 1, 1264 x 711 | 1, 1280 x 750 of page | 1, 1264 x 711 | `webview.js` | yes | no | no |
| Focus ring, selection, caret | Chromium's | Chromium's | Chromium's (nothing set) | not compared on its own | code | no | no |
| IME | Chromium's | Chromium's | Chromium's (nothing set) | not exercised | code | no | no |
| SmartScreen | none | checks addresses | none (`IsReputationCheckingRequired` off, `msSmartScreenProtection` off) | setting | code | no | no |
| Hardware acceleration setting off | `app.disableHardwareAcceleration()` | ignored | `--disable-gpu` | code | code | no | no |
| Names on `window` | `electron` and the page's own | `__TAURI__...`, `__PPO_BRIDGE_START__` enumerable | Tauri's objects not enumerable, `__PPO_BRIDGE_START__` removed | `webview.js` `globals` (see Differences) | yes | no | no |

## 2. Text and pixels

The page uses `system-ui` (Segoe UI) only: no web font is loaded in either launcher
(`document.fonts` is empty in both; text widths measured on a canvas are the same).

Two Chromium features explain nearly all of the difference between Chromium 132 and 158, and are
now switched off in the web view's browser arguments (`--disable-features=`):

- `UseGammaContrastRegistrySettings`: newer Chromium reads the ClearType tuner's contrast and gamma
  from the registry; Chromium 132 uses fixed values.
- `SkiaGraphite`: newer Chromium draws with Graphite; Chromium 132 with Ganesh.

Screenshots of the page area (1264 x 711 = 898,704 pixels) of both launchers on the same data.
"Differ" counts pixels with any channel different; "worst" is the biggest difference of one
channel, of 255.

| Page | Before: differ, worst | Now: differ, worst |
|---|---|---|
| landing | 5,931, 51 | 1,655, 6 |
| main/play | 52,362, 36 | 33,518, 3 |
| main/other-games | 48,167, 76 | 35,669, 6 |
| main/spectate | 7,438, 74 | 2,244, 6 |
| main/matches | 7,346, 74 | 1,469, 6 |
| main/leaderboard | 38,429, 254 | 21,504, 6 |
| main/rulesets | 7,012, 58 | 1,767, 6 |
| settings/advanced-settings | 79,513, 71 | 52,650, 5 |
| settings/addons | 30,362, 114 | 13,177, 6 |

One flag at a time, on the landing page: `IncreaseWindowsTextContrast` and `msEnhanceTextContrast`
change nothing (5,931); `UseGammaContrastRegistrySettings` off gives 2,115; `SkiaGraphite` off
gives 5,588 (worst 20); both give 1,655 (worst 6).

What is left, and why: large flat areas with a translucent fill are off by exactly 1 of 255 in one
channel (for instance (16, 18, 26) against (15, 18, 26)): the two Chromium versions round a blend
differently; these make up the big counts on pages with panels. Edges of translucent or coloured
text differ by up to 6 of 255. Nothing is moved: shifting one screenshot by a pixel in any direction
makes every count worse. No argument found removes the rest; it would take the same Chromium
(see "Open decisions").

`main/replays` could not be compared: the Electron launcher listed the replays of the real
Documents folder and the Tauri launcher's sidecar listed none (see "Found on the way").

`PPO_WEBVIEW_DISABLE_FEATURES`, `PPO_WEBVIEW_ENABLE_FEATURES` and `PPO_WEBVIEW_ARGS` add to the
browser's arguments in a run from the checkout, for trials like these. An installed launcher does
not read them.

## 3. The window

| Behaviour | Electron does | Tauri did before | Tauri does now | How proved | win | mac | linux |
|---|---|---|---|---|---|---|---|
| Size at start | outer 1280 x 750 (page 1264 x 711 on Windows 11) | page 1280 x 750 | outer 1280 x 750 | window rectangles read from Windows: [640, 325, 1280, 750], client 1264 x 711 in both | yes | no | no |
| Place at start | middle of the primary screen's work area; nothing remembered between runs | Tauri's default place | the same middle | same rectangle | yes | no | no |
| Smallest size | 980 x 450 outer at 100 %, growing with the Interface Size; none in development | none | the same | both windows answer 980 x 450 as their smallest tracking size; a size of 300 x 300 set by another program becomes 980 x 450 in both; `interface_zoom.rs` tests | yes | no | no |
| Interface Size | `interface_zoom.ts`: the window grows around the same page room, the biggest level that fits the screen, applied after a load and after a move | none | port of the file; the setting read by `getAppSettingsSync`, followed by `settings_settingChanged`, changed by `updateSettings` | the file's 8 tests ported; `input.mjs` sizes | yes | no | no |
| Shown when | `ready-to-show` (first paint) | at once, white | when the page's load has finished | the window list of `input.mjs` shows one visible window once the page answers; the moment itself was not timed (see Differences) | code | no | no |
| START_MINIMIZED | minimized instead of shown (a build-time constant) | ignored | minimized, in the taskbar | Tauri run with the variable: window visible and minimized | code | no | no |
| Background colour | `#1B0B28` | white | `#1B0B28` (window and web view) | code; the window is hidden until the page has loaded, so it shows only while a later load runs | code | no | no |
| Icon | `assets/icon.ico` (Windows), `icon.png` (Linux), the bundle's (macOS) | Tauri's default | the same files (Windows: `WM_SETICON` with the .ico's small and big sizes) | code; not compared pixel by pixel | code | no | no |
| Maximise, restore, minimise | the system's | the system's | the system's | same rectangles after each in both (2576 x 1416 at -8, -8; back to 1280 x 750) | yes | no | no |
| Full screen (F11, the View menu) | whole screen | none | whole screen | `input.mjs` | yes | no | no |
| Menu bar | hidden; Alt shows it (`autoHideMenuBar`) | none | hidden; Alt shows it, it hides when the menu closes | `input.mjs` (see Differences for its height and look) | yes | - | no |
| Title bar on macOS | `hiddenInset`: none, the three buttons inset | the system's | Tauri's overlay title bar with a hidden title | not built | - | no | - |
| Closing the window | Windows and Linux: the launcher quits (the Dolphin of Launch Project+ closes, a settings save is waited for). macOS: the launcher stays, the Window menu offers the window again, the dock icon reopens it | the app quit at once | the same, through `sidecar:beforeQuit` | Ctrl+W on Windows: both launchers end, no process left behind | yes | no | no |
| Another screen, another DPI | the zoom is applied again after a move | - | applied at the end of a move (Windows: `WM_EXITSIZEMOVE`; elsewhere 300 ms after the last move) | one screen in use here: not exercised | code | no | no |
| `always on top` (Window menu) | the main window stays above others | - | the same | menu item by hand | code | no | no |

## 4. Menus

`menu.rs` builds what `menu.ts` builds: on Windows and Linux File (Open Ctrl+O, Close Ctrl+W), View
(Toggle Full Screen F11; in development Reload Ctrl+R and Toggle Developer Tools Alt+Ctrl+I) and
Window (Always on Top for Streams); on macOS the application menu, File, Edit, View, Window as the
original lists them. A test compares the accelerators with the ones written in `menu.ts`.

| Behaviour | Electron does | Tauri did before | Tauri does now | How proved | win | mac | linux |
|---|---|---|---|---|---|---|---|
| Accelerators while the page has the keyboard | work; the page sees the key first | none | work; the page sees the key | `input.mjs`: Ctrl+O, Ctrl+W, F11 | yes | no | no |
| Alt, Alt+F, Alt+V, Alt+W | show the bar, open the menu; the page sees the same keys | none | the same | `input.mjs` | yes | - | no |
| Alt twice; Alt, Right, Down, Escape, Escape | bar shown then hidden | none | the same | `input.mjs` | yes | - | no |
| F10 | nothing | - | nothing | `input.mjs` | yes | - | no |
| File > Open | the system's dialog; the picked replay plays and its stats page shows | none | the same: `Host::open_replay_file` asks the sidecar (`sidecar:openReplayFile`, a copy of main.ts `playReplayAndShowStats`), then tells the page `replays_showStatsPage` | the dialog opens in both (`input.mjs`); a file was not picked | yes | no | no |
| Development menu | Reload, Toggle Developer Tools, "Inspect element" | - | the same items | Tauri by hand; no Electron development build to compare | code | no | no |
| macOS application menu, Reopen, Window > the window again | as `menu.ts` | - | written from the code | not built | - | no | - |

## 5. Links, other windows, dialogs, drag and drop

| Behaviour | Electron does | Tauri did before | Tauri does now | How proved | win | mac | linux |
|---|---|---|---|---|---|---|---|
| `ipc_showOpenDialog` | `dialog.showOpenDialog` with no parent window | sidecar's dialog (an Electron window's) | the system's dialog, on Windows by the same calls as Electron's own code (`IFileOpenDialog`), elsewhere `rfd` | `dialog.mjs`: same window (title, 1200 x 720, not owned), same answer when closed, for a file dialog with title, button label and filters and for a folder dialog with a default path | yes | no | no |
| `onDragStart` (a file dragged out of the page) | `webContents.startDrag`: the file, copy or link | nothing | Windows: the system's drag of the file, copy or link, no picture under the pointer | `drag.mjs` with the real mouse, both directions: one File with its path, types `["Files"]`, `effectAllowed` "copyLink"; the page it left sees neither `mouseup` nor `dragend` in either | yes | **not built** | **not built** |
| A file dropped on the page | the page's own handlers get it; `getFilePath(file)` is its path | Tauri's handler took the drop | the page's handlers get it; the path comes from the web view | `drop.mjs`: two files dropped give the same events, Files and paths; a File made by the page gives `""`, a Blob `""`, a plain object throws the same error | yes | **not built** | **not built** |
| `ipc_openInNewBrowserWindow` | a window of 960 x 540 per address, its own session, title follows the page, "Always on Top" in its menu, links open in the browser | nothing | the same (`browser_windows.rs`) | code only: nothing in the page calls it | code | no | no |

## 6. `app://` and `game-asset://`

| Behaviour | Electron does | Tauri did before | Tauri does now | How proved | win | mac | linux |
|---|---|---|---|---|---|---|---|
| URLs | `app://launcher/...`, `game-asset://cache/...` | `http://app.localhost/`, `http://game-asset.localhost/` on Windows | unchanged URLs | `game_asset.js`, `webview.js` | yes | no | no |
| An asset as `<img>`, on a canvas, read back | loads, readable | - | the same | `game_asset.js` | yes | no | no |
| An asset in CSS `url()`, as a `FontFace`, as audio | loads | - | the same | `game_asset.js` | yes | no | no |
| `fetch` of an asset and of a page file | 200 with the file | - | 200 with the file, same bytes | `game_asset.js`, `webview.js` | yes | no | no |
| Headers | `Content-Type` by the file's name as Chromium gives it, `Last-Modified`; `Document-Policy` on the document; `Access-Control-Allow-Origin: *` on assets | Tauri's | the same | `webview.js` `served`, `game_asset.js` | yes | no | no |
| Missing file, path outside the folder | 404, body "Not found", `text/plain;charset=UTF-8` | - | the same | `game_asset.js`, `webview.js`; a Rust test for paths | yes | no | no |
| Caching | none asked for (no `Cache-Control`); a changed file is read again | - | the same headers | headers compared; reload after a change not timed | yes | no | no |

### What the page stores

For the job that carries a profile over (work package 24): read in both launchers after the same
use, the lists were the same.

- `localStorage` of `app://launcher`, the only storage in use. Keys seen: `EMISSARY_ADDONS_SEEN`,
  `HAS_CREATED_ROOM`, `HOME_GAMES_SEEN`, `MODS_HOST_PUBLIC`, `ONLINE_PANEL_TAB`,
  `OTHER_GAMES_ORDER`, `OTHER_GAMES_PICKED`, `OTHER_GAMES_RAIL`, `OTHER_GAMES_RECENT`,
  `OTHER_GAMES_STARRED`, `PLAYERS_RAIL`, `SIDEBAR`, `SPECTATE_AUTO_PLAY`, `SPECTATE_SORT`,
  `SPECTATE_TWITCH_COLLAPSED`. The source has more that this use did not write
  (`GLOBAL_CHAT_FOLDED` and the constants named `..._KEY` in `src/renderer`: search for
  `localStorage`).
- Nothing in `sessionStorage`, cookies, IndexedDB or the Cache API. No service worker
  (`getRegistrations()` throws `InvalidStateError` in both).
- The origin is the same in both launchers, so the values can be copied as they are. The hook is
  there: `preload.ts` (which the bridge runs unchanged) asks `takeLegacyLocalStorage` before the
  page starts and writes what it gets into an empty `localStorage`, as it did for the move from
  `file://`; `shell.rs` answers it with what `legacy_storage.rs` read (section 8).
- On disk: Electron keeps it in `<userData>/Local Storage/leveldb`; WebView2 in
  `<userData>/webview/EBWebView/Default/Local Storage/leveldb`. The windows of
  `openInNewBrowserWindow` keep nothing between runs in Electron; here each site has a folder
  `<userData>/webview-external/<host>`, opened in private mode.

## 7. Life of the app (work package 21)

Everything `src/main/main.ts` does apart from making the window (sections 1 to 6) and the modules'
own setup, in its order, with who does it in the Tauri launcher. Code: `main.rs` (the order),
`life.rs` (`takeBrawlLinks`, the page's log, after-ready, quit), `links.rs`, `single_instance.rs`,
`shutdown.rs`, `applog.rs` (main.log, error box), `sidecar.rs` and `src/tauri/sidecar/` (what still
runs in the old main process).

"Who": **app**, a **crate** (named), the **sidecar** (the old main process, until its module
moves), **none** (no counterpart possible; reason given). "Proof": **run** = compared with the
running Electron launcher on scratch profiles (main.log, the page's answers, exit codes, processes
left), **unit** = `cargo test -p brawl-online-launcher`, **code** = by reading only. Windows only;
macOS and Linux parts are `cfg`'d and never built (see "Not verified").

| # | main.ts | Who | Proof |
|---|---|---|---|
| 1 | stdout/stderr `error` turns the console transport off (EPIPE) | `ppo-platform` log (console off at the first failed write); this process's own stderr notes ignore failures; the sidecar has main.ts's handler | code |
| 2 | `app.setName("<product>-dev")` unpackaged | `ppo_platform::startup::start` | run (title, profile names) |
| 3 | `setAppUserModelId(APP_ID)` (Windows) | `startup::start` | code |
| 4 | GTK input method on SteamOS/gamescope (Linux) | `startup::start` sets `GTK_IM_MODULE` before any thread | unit (crate); Linux not run |
| 5 | staging-env.json from the resources folder (packaged) | `startup::start` | unit (crate) |
| 6 | `readTestMode`: userData, sessionData, logs folder; a bad value throws | `startup::start`; the web view's profile is `<userData>/webview` (section 6). A bad value: Electron's "Error" box, then the process stays with no window: the same (`main.rs`) | run (PPO_REMOTE_DEBUGGING_PORT=abc: a box in both that WM_CLOSE closes, both processes then stay) |
| 7 | legacy userData folder move | `startup::start` (never moves anything, as in Electron: PORTING.md open questions) | unit (crate) |
| 8 | `log.initialize()`, `errorHandler.startCatching()`, file level warn / info | `startup::start` and `applog.rs` (a panic is logged and shown in Electron's box) | run (levels: test mode info) ; panic box code |
| 9 | `requestSingleInstanceLock()`, `app.quit()` if not obtained | app `single_instance.rs`, packaged only, per userData folder. A second start hands over its command line, then goes on as main.ts did: the modules are installed (the sidecar in its "second instance" mode logs their lines, the Hardware Acceleration warning, the start lines) and it ends with 0 | run (packaged Electron copy vs `PPO_PRETEND_PACKAGED=1`: exit 0, same lines in the first's main.log, the second's module lines the same); unit (lock per folder) |
| 10 | `registerPrivilegedSchemes`, `handleAppScheme` | app (section 6) | run |
| 11 | `getConfigFlags()` | `startup` (`prepared.flags`); the sidecar has its own copy for its modules | code |
| 12 | `installModules(flags)` (and its two `whenReady` timers: accounts `prefetchAtStart`, Dolphin snapshot makers after 60 s) | sidecar, until each module's crate is switched | run (same module lines) |
| 13 | `LegacyLocalStorage` (reads file:// localStorage, logs "Moving N localStorage entries", sets `rendererStorageMoved`) | app `legacy_storage.rs` (work package 24, section 8): the file:// entries from the Electron profile's LevelDB, the same line and setting; and once per web view profile the Electron profile's app://launcher entries | run (section 8); unit |
| 14 | Hardware Acceleration off: `disableHardwareAcceleration()` and its warning | web view `--disable-gpu` (app, from the setting); the warning by the sidecar at main.ts's place | run (setting off in both: same line, same place; `--disable-gpu` on msedgewebview2) |
| 15 | `enable-features=DocumentPolicyIncludeJSCallStacksInCrashReports` | web view browser argument (app) | run (on the web view's command line) |
| 16 | `watchChildProcesses` (`child-process-gone`) | app: WebView2 `ProcessFailed` → `ppo_main::hang_watch` | run (GPU process killed: same line in both) |
| 17 | development: `electron-debug`, ipc transport off | app opens developer tools on the development menu (section 4); electron-debug's extras **none** (WebView2 has no docked tools) | code |
| 18 | `remote-debugging-port` (test mode, 9222 in development) | web view browser argument (app). Test mode's engine difference: Electron's Chromium writes `DevToolsActivePort` (the port and the browser's target path) into userData (and leaves it after quit); WebView2 writes none (none in the profile, `webview/` included, while a Tauri launcher ran with the port). Nothing in the repo reads that file (the tests and the parity tools are given the port), so left so | run |
| 19 | `use-mock-keychain` (macOS, test mode) | **none** for the web view (WKWebView keeps no keys); `ppo-accounts` handles test mode's keys | code |
| 20 | start lines: GTK, legacy folder, test mode | `prepared.log_start_lines()`, written by the sidecar at main.ts's place while it runs | run (same place) |
| 21 | `installExtensions` (React DevTools, development) | **none**: WebView2 cannot load Chrome extensions this way | code |
| 22 | `createWindow`: `clearTempFolder` before the window, its failure logged | app `window.rs` | run (temp folder made); failure text code |
| 23 | `window-all-closed`: quit, except macOS (menu item offered) | app `main.rs` (`ExitRequested`) | run (WM_CLOSE, Ctrl+W, Alt+F4, posted SC_CLOSE: exit 0, nothing left) |
| 24 | `before-quit-for-update`, `before-quit` (game's Dolphin closes first) | `shutdown.rs` phase BeforeQuit; today the sidecar's `sidecar:beforeQuit`; an update's quit skips it | unit; run without a Dolphin |
| 25 | `will-quit`: settings save waited 5 s; a second quit goes on | `shutdown.rs` WillQuit; today the sidecar quits as main.ts did and is waited for (60 s); a second quit is passed on | unit |
| 26 | Electron's `quit` event listeners (main.ts `killMakersNow`, replay workers, install on quit); `process.on("exit")` `killMakersNow` (62e1ff958) | the sidecar runs them at the end of `will-quit` and waits for them (it has no window, so it ended before they logged) | run (last lines "Worker pool terminated" in both; Electron itself sometimes ends before it) |
| 27 | `waitForMainWindow` (20 s, a wait of 10 s or more fails) | app `menu.rs` | code |
| 28 | `handleOpenFile`: switches dropped, missing file ignored, window restored and focused, `playReplayAndShowStats` | app `links.rs`; the playing is the sidecar's (`sidecar:openReplayFile`), the stats event (`replays_showStatsPage`) the app's | run (missing file, a switch, an existing replay with no Dolphin: same lines, frames included); the stats event code (playing needs a Dolphin) |
| 29 | `takeBrawlLinks`, `handleBrawlLink`, `brawlLink_arrived` | app `links.rs`, `life.rs` | run (link, bad link at start; link by a second start: same lines, the page takes the same list); unit (queue, JSON) |
| 30 | `open-url`, `open-file` (macOS) | app `RunEvent::Opened` | code (not built) |
| 31 | `second-instance`: argv logged, link, else last item | app `links.rs`; argv listed as Chromium lists it plus Electron's `--allow-file-access-from-files` | run (link; switches and arguments in mixed order); unit |
| 32 | `activate` (macOS) | app `RunEvent::Reopen` | code (not built) |
| 33 | `main()`: `whenReady`, `watchMainLoop` | app `life::after_ready`, `ppo_main::hang_watch` | code |
| 34 | `verifyPendingUpdate`, `noteLaunchVersion` before the window | sidecar before it says it is ready; then `ppo-main` `AppUpdater::verify_pending_update` and `ppo_platform::changelog_version` | run (lines in order) |
| 35 | `registerUrlScheme` (not waited for) | `ppo_platform::url_scheme` on a thread of its own after the sidecar is ready | run (its line; unpackaged and test mode only: registering would touch HKCU) |
| 36 | `startPeriodicChecks` after the window | sidecar (`sidecar:windowCreated`); then `ppo-main` | code |
| 37 | link or file from the first command line (`argv[1]`; `argv[2]` for `electron <folder>`) | app `links::at_start` | run (unpackaged and packaged) |
| 38 | `openPreferences` (macOS menu) | app `menu.rs` | code |
| 39 | `render-process-gone`, `unresponsive`/`responsive` (`watchWindow`) | app: `ProcessFailed` (WebView2 has no "responsive" event: a script's answer stands for it; no JS stack) | run (page process killed: same line) |
| 40 | `main().catch(log.error)` | each Rust step logs its own failure | code |

Nothing is left as "nobody" except what has no counterpart (rows 17, 19, 21). The sidecar does rows 12, 14 (warning), 24 to 26, 28 (playing), 34 and 36, each
because its module still lives there.

### Quitting, per path (Windows)

| Path | Electron | Tauri | Proof |
|---|---|---|---|
| X button / WM_CLOSE | window closes, `window-all-closed` → `app.quit()`: before-quit, will-quit, quit; exit 0 | `ExitRequested` → `life::quit`: the same phases; exit 0 | run |
| Every path's end | the children (GPU, renderers, network) end before the main process | `RunEvent::Exit` waits up to 5 s for WebView2's browser processes (the web views let go in `life::quit`), so they end first (Closing (22d) section 7) | run |
| Ctrl+W (File > Close) | the same | the same | run |
| Alt+F4, taskbar Close (SC_CLOSE) | the same | the same; with the menu bar shown by Alt, Windows' menu mode swallowed SC_CLOSE: now ended first | run |
| File > Quit | none on Windows and Linux (menu.ts has no Quit there); macOS Cmd+Q | macOS item → `life::quit` | code |
| The updater's quit-and-install | electron-updater emits `before-quit-for-update`, then `app.quit()` | the sidecar posts `quitting` (`forUpdate`), the app runs its quit without the BeforeQuit phase and ends with the sidecar | code |
| A second quit while the first waits | before-quit: ignored while the Dolphin closes; will-quit: goes on without the settings | `Shutdown::begin` false; a step added with `add_ending_at_second_quit` stops waiting; the sidecar is told again | unit |

### What each crate registers at the switch-over

In `main.rs`, as main.ts's `installModules` order (each crate's step replaces the sidecar's):

- `ppo-dolphin`: BeforeQuit, "close the netplay Dolphin" (`isNetplayRunning` / `closeNetplayForQuit`,
  its failure logged as "Could not close the netplay Dolphin on quit:"); the snapshot makers 60 s
  after ready; Quit, first, `maker_process::kill_makers_now` (main.ts's own `quit`
  listener, added at load), and again at `RunEvent::Exit` (main.ts `process.on("exit")`): wired; `play_replay_and_show_stats`'s playing (`host.open_replay_file`).
- `ppo-social` (Discord): WillQuit, `rpc.close()`.
- `ppo-brawlback`: WillQuit, `transition.close()` and `store.dispose()`; its timers are its own.
- `ppo-settings`: WillQuit with `add_ending_at_second_quit`, the save on its way (5 s at most);
  `LaunchVersionSettings` for `note_launch_version`; the window's `app_settings`.
- `ppo-replays`: Quit, the indexing pool's and the highlights worker's end (awaited).
- `ppo-main`: `AppUpdater::verify_pending_update()` before `note_launch_version`, `start_periodic_checks()`
  after the window (`life::after_ready`'s TODOs), the update engine's install on quit (Quit phase,
  exit code 0 only) and `quit_with_the_main_process`'s replacement (its quit-and-install calls
  `life::quit` with `for_update: true`); system.txt's drawing lines from the app (GPU status
  "unknown", the screens).
- `ppo-accounts`: `prefetch_at_start(active uid)` after ready.
- every crate's `setup` also runs in a second start before it ends (`main.rs`, `!lock_obtained`).
- `PPO_BACKEND=rust` then: `writes_log_file` true (this process writes main.log, the page's log
  goes to `Log::renderer_message`/`renderer_invoke`: `life::register`), the Hardware Acceleration
  warning before the start lines (`main.rs` TODO), `sidecar.rs` and `src/tauri/sidecar` deleted.

### main.log while the sidecar runs

One writer: the old main process. This process's lines are handed to it (`applog.rs`) and written
to the file alone; main.ts's start lines go at main.ts's place. Compared with the Electron
launcher for the same short sessions (start and close; with each argument above; second start;
Hardware Acceleration off): the same lines apart from times, the debugging port, the order of
lines from work that runs at the same time in both, stack frames' file names, and the localStorage
line of row 13 (missing then; written since work package 24, section 8). A line this process logs is written when the old main process's event loop is free,
so it can come after module lines it preceded in Electron (the "Link:" line after the database's
migrations, still before the page's first line).

## 8. Carrying a profile over (work package 24)

A player who started the Electron launcher on a profile folder and then starts this one on it sees
what they saw: the page's localStorage is carried over at this launcher's first start. Code:
`legacy_storage.rs` (the decision, the hand-over, Chromium's key layout) and `leveldb.rs` (the
files); the original is `main/app_scheme.ts` `LegacyLocalStorage` and `main/preload.ts`.

**How.** `window::create_window` calls `legacy_storage::start` before the window is made (main.ts
calls `legacyLocalStorage.start()` before `loadURL`); the preload, run unchanged by the bridge, asks
`takeLegacyLocalStorage` once at app://launcher and writes the pairs it gets into its localStorage
if that is empty. The answer is the original's shape: `null`, or an array of `[key, value]` text
pairs. It is given once per run: a reload, or another window, gets `null`.

**What is handed over, and when.** Two markers, each for one move:

| Move | Marker | Entries | Log line (scope `app_scheme`, info) |
|---|---|---|---|
| Electron profile's `app://launcher` to this web view | the file `<userData>/webview/electron-local-storage-moved` (empty), written when the answer is given | the Electron profile's app://launcher entries | `Moving N localStorage entries from the Electron launcher's profile` (this launcher's own; no original) |
| a launcher before app://'s `file://` storage (app_scheme.ts) | the Settings' root `rendererStorageMoved`, set to `true` after the answer through `updateSettings`, as `handOver` does | the file:// entries, when no app://launcher entries are handed over (the Electron launcher's preload writes them only into an empty app:// storage, so where Electron's app:// had entries, those are what it showed) | `Moving N localStorage entries from file:// to app://launcher/` (the original's, N = the file:// entries read) |

Both markers set: nothing is read. A read that fails (or takes more than 5 s, the original's
`LEGACY_STORAGE_TIMEOUT_MS`) hands over `null`, logs a warning (the original's
`Could not read the file:// page's localStorage: Error: ...` when the file:// move was due, else
`Could not read the Electron launcher's localStorage: Error: ...`) and still counts as done, as
`handOver` sets the setting after a `null`. The marker of the web view's move lives in the web
view's folder: a player who deletes `webview/` gets the Electron profile's entries again.

**The format read** (`leveldb.rs`). The Electron profile's `<userData>/Local Storage/leveldb`
(userData is also Electron's sessionData, main.ts), as files, never opened as a database: no lock
taken, nothing written; the Electron launcher may be running and hold `LOCK`. `CURRENT` names the
manifest; its version edits give the live tables and the oldest log to replay; tables (`.ldb`,
`.sst`) are read with their checksums, blocks raw or snappy (`snap`); the logs at or after the
manifest's log number are replayed in order (Chromium reuses its log across runs, so the newest
values are often only there), records over 32 KiB blocks put back together, a damaged or torn
record skipped as leveldb's recovery skips it; the highest sequence number wins per key and a
deletion removes it. The comparator (`leveldb.BytewiseComparator`, read in the fixtures'
manifests) does not matter: nothing is looked up by order. Chromium's layout: `VERSION`,
`META:<origin>`, `METAACCESS:<origin>` hold no entries; `_<origin>\0<key>` holds a value; key and
value each start with a byte giving their encoding, 0 = UTF-16LE, 1 = Latin-1. Origins:
`app://launcher` and `file://`. Leveldb's own reader was not used: it opens a database for
writing (lock, log turned into a table, new manifest), which would change the Electron profile.

**Proof.**

- Fixtures made by the launcher's Electron 34 itself (`tests/fixtures/electron_local_storage/`,
  `make_fixtures.js`, the app scheme registered as app_scheme.ts does): `clean` (a first run
  writes 18 app://launcher and 3 file:// keys and quits; a second overwrites, removes, re-adds and
  adds, and quits: a table and a log), `crashed` (the same, the second run ended without a quit
  after Chromium committed: the changes only in the log), `crashed_first` (one run ended without
  a quit: only a log, no table). Values: ASCII, Latin-1, CJK, emoji, empty value, empty key, a
  NUL inside, Cyrillic key, JSON, 70,001 Latin-1 characters and 34,000 UTF-16 units (both over
  64 KiB). `expected.json` is what the Electron page read back before the ending and again in a
  further run after it (the script fails if the two differ). The Rust read gives exactly those
  maps for both origins in all three (17 app://launcher + 2 file:// keys in `clean` and
  `crashed`, 18 + 3 in `crashed_first`). Made again, the fixtures need `git add -f` for their
  `.log` files (`launcher/.gitignore` has `*.log`); `src-tauri/.gitattributes` marks the LevelDB
  files as bytes.
- Unit tests besides: a log cut at every 997th byte reads and never gives a value that is neither
  the old nor the new one; a damaged log record is skipped; a missing or damaged table is an
  error; a leftover older log is not read; both encodings and a lone surrogate; the decision
  table above; the answer given once and the marker written.
- End to end (Windows 11, WebView2 158, servers pointed at a closed local port, scratch profiles):
  the real Electron launcher on an empty profile, its page given 15 keys of those kinds (one
  removed, one overwritten), closed by its PID; this launcher on that profile: its page's
  localStorage, read through `parity.mjs eval`, is the same JSON as the Electron page's, byte
  for byte; main.log has the line; the key `ascii` removed in the page, the launcher closed by
  its PID (its 11 processes all ended), started again: the same map without `ascii`, no line, no
  read. The Electron profile's LevelDB files kept their sizes and times. A profile of a launcher
  before app:// (file:// keys only, no Settings) with an Electron holding its LevelDB open
  (`LOCK` held): the page got the 3 file:// entries, main.log has both lines, Settings has
  `rendererStorageMoved: true`. The window opened at 640, 325, 1280 x 750 on the primary screen.

**Stored sessions** (Electron's `safeStorage`) are `ppo-accounts`' (its `PORT_NOTES.md`): on
Windows it reads the key Electron keeps in `Local State` (DPAPI) and the "v10" values of
`sessions.json` and `brawlback-session.json`, proved against Electron 34 both ways, so a player
stays logged in. Not carried over: on Linux with KWallet (KDE) the "v11" tokens (not ported: those
players log in once more); macOS Keychain and Linux Secret Service code is written but never
compiled or run. Today the sidecar (Electron) still holds the sessions, so nothing changes until
the accounts crate is switched; at the switch-over `ppo_accounts::setup` must run before the
sidecar's Electron starts on the profile (its notes).

**Not carried, and why.** Nothing else of the page is stored (section 6): no cookies, IndexedDB,
sessionStorage, caches. Chromium's code cache, GPU cache and `Preferences` of the Electron profile
are the engine's, not the player's.

## 9. Host services (work package 22a)

What the crates' `setup` functions ask of the app: the parts of Electron and Node the TypeScript
took from `app`, `process`, `shell`, `dialog`, `safeStorage`, `BrowserWindow`, `net`,
`nativeImage`, `os`, `screen` and `Notification`. Each is in `app/src/host/`, gathered by
`HostServices` (`host/services.rs`, made in `main.rs` and kept as `Host::services`; the app handle
is given in Tauri's setup, `whenReady` is set just before `life::after_ready`). Nothing here calls
a crate's `setup` yet (work package 22b, plan at the end of this section); the sidecar still
answers every module and `PPO_BACKEND=mixed` is unchanged.

Programs the crates start go through `ppo_common::node_spawn` / `node_exec` (as Node's
child_process starts them; crates/common/PORT_NOTES.md, "Starting programs"). `main.rs` calls
`ppo_common::node_spawn::init_electron_env()` first thing: Electron's main process sets
`ORIGINAL_XDG_CURRENT_DESKTOP` (`String(process.env.XDG_CURRENT_DESKTOP)`, "undefined" on
Windows) in its own environment, so every program it starts has it. Electron's own launches
(`shell.openPath`, `openExternal`, `showItemInFolder`: `host/shell_ops.rs`, ShellExecute and
SHOpenFolderAndSelectItems on Windows, xdg-open / xdg-email on Linux, NSWorkspace on macOS) are
Chromium's, not Node's, and are not started through node_spawn.

Measured against Electron 34.5.8 on this PC (Windows 11 22631, four screens, one of them at
150 %) with `app/tests/golden/host_services.probe.js` (`answers`, `message-box`, `hand-over`) and
`app/tests/fixtures/native_image/native_image.probe.js`, both run as
`node_modules/electron/dist/electron.exe <probe> <mode> <out folder>`.

"State": **done** (as Electron on Windows), **differs** (done, with what an outsider could tell
under "Differences that remain"), **22b** (needs the crates' own objects, so it is assembled where
the setups are called). "Proof": **unit** = `cargo test -p brawl-online-launcher`, **golden** =
compared with what the real Electron did, **run** = tried in the running Tauri launcher on a
scratch profile next to the Electron probe's result (`PPO_TRY_HOST_SERVICES`, below), **code** =
by reading only.

| # | What the setup takes | Crates | Electron / Node behind it | App code | State | Proof |
|---|---|---|---|---|---|---|
| 1 | `env: Fn(&str) -> Option<String>` | accounts, brawlback, dolphin (`DolphinHost::env`), dolphin_games, game_assets, project_punch, main (`AppForMain::env`) | `process.env[name]` | `process::process_env` | done | unit |
| 2 | `platform` (`"win32"`...; `ppo_core::Platform` for settings) | brawlback, main, settings | `process.platform` | `process::platform`, `AppInfo::platform` | done | unit |
| 3 | `arch`, `under_arm64_translation` | main, emissary | `process.arch`, `app.runningUnderARM64Translation` | `process::arch`, `running_under_arm64_translation` (IsWow64Process2; macOS `sysctl.proc_translated`, not built) | done | unit; run (x64, false, as Electron) |
| 4 | `AppInfo` (name, version, packaged, locale, userData, logs, downloads, home, temp, resources, cwd) and the `user_data` strings | accounts, settings (`SettingsManager::new`), dolphin (`DolphinManager::new`), brawlback, game_assets, social, replays | `app.getName/getVersion/isPackaged/getLocale/getPath`, `process.cwd()` | `env.rs` `AppEnv::app_info` (`ppo_platform::startup`), `HostServices::user_data/locale/cwd/is_packaged` | done | unit; run (locale `en-US` as Electron's) |
| 5 | `test_mode_active`, emissary's `testing` | accounts, emissary | `readTestMode(...).active`, `test.active \|\| !app.isPackaged` | `HostServices::test_mode_active`, `emissary_testing` | done | unit |
| 6 | `is_development` | replays | webpack's `NODE_ENV === "development"` | `HostServices::is_development` (env.rs's build setting) | done | code |
| 7 | `migrations_folder` | replays | the folder `createDatabase` runs (`resources/app.asar/dist/migrations` packaged, `release/app/dist/migrations` for a production build from the checkout, else `src/database/migrations`) | `process::migrations_folder` | done | unit |
| 8 | `when_ready` (`Fn -> BoxFuture`, or one `BoxFuture`) | brawlback, game_assets; the two `whenReady` timers of `installModules` | `app.whenReady()` | `ready.rs` `WhenReady` (`set` in Tauri's setup) | done | unit |
| 9 | `open_path: Fn(String) -> BoxFuture<String>` | dolphin_mods, dolphin_games, dolphin (`DolphinIpcHost::open_path`), main (`InstallOps::open_path`) | `shell.openPath` | `shell_ops::open_path`: ShellExecuteExW with SEE_MASK_NOASYNC, a folder with "explore" and itself as the folder, a file with its parent; "" or "Failed to open path" | done | unit (helpers); run (a missing file: Windows' own box titled with the path, OK button, no owner, 572 x 140, answer "Failed to open path", as Electron) |
| 10 | `open_external: OpenUrl` | brawlback | `shell.openExternal` | `shell_ops::open_external`: ShellExecuteW "open" of the quoted, escaped URL; "Failed to open: <system text>" | done | unit (escaping); code (it opens the browser) |
| 11 | `trash_item: TrashItem` | replays | `shell.trashItem` | `shell_ops::trash_item`: IFileOperation with Electron's flags and progress sink (an item that would be deleted for good stops it), Electron's error texts | done | unit (the texts Electron gave: "Failed to parse path" for a missing or relative path, "Failed to perform delete operation" for ""); an ignored test moves a real file to the Recycle Bin |
| 12 | `show_item_in_folder` | main (`AppForMain`) | `shell.showItemInFolder` | `shell_ops::show_item_in_folder`: SHOpenFolderAndSelectItems, ShellExecute "open" of the folder when the item is missing | done | code |
| 13 | `safe_storage: Option<Arc<dyn Cipher>>` | brawlback | `safeStorage` (none on macOS in test mode) | `HostServices::safe_storage` = `ppo_accounts::safe_storage::SafeStorage::for_app` | done | ppo-accounts' own tests; code |
| 14 | `windows: Arc<dyn HandOverWindows>` | brawlback (`TransitionWindow`) | `new BrowserWindow({...})`, `loadURL(data:)`, `showInactive`, `destroy`, `screen.getDisplayNearestPoint` | `hand_over.rs` | done | unit (DIP math, the failed-load text); run (below) |
| 15 | `DolphinHost::show_message_box` | dolphin | `dialog.showMessageBox([window,] options)` | `message_box.rs` (TaskDialogIndirect as Chromium's message_box_win.cc), `HostServices::show_message_box` | differs (which box has a window: row note) | unit (the plan of each box); run (below) |
| 16 | `DolphinHost::search_game_art_host` | dolphin (search game pictures) | `net.fetch`, `nativeImage.createFromBuffer`, `resize({quality: "best"})`, `toPNG()` | `art.rs`: `ppo-http`'s Electron net session; JPEG through libjpeg-turbo's decoder (mozjpeg-sys, C only), PNG through `image`/`png`, Chromium's fixed-point Lanczos3 convolver ported, skcms's unpremultiply | differs (PNG bytes) | golden: 25 inputs, every pixel of the 16 pictures equal to Electron's, scaled or not; empty for the other 9 as Electron |
| 17 | `AppForMain::show_save_dialog` | main | `dialog.showSaveDialog` | `save_dialog.rs`: IFileSaveDialog, FOS_FORCEFILESYSTEM \| FOS_PATHMUSTEXIST \| FOS_OVERWRITEPROMPT, filters, default name and folder | done | unit (filters); code (a pick needs a person) |
| 18 | `AppForMain` system values: `cpus`, `total_memory`, `date_string`, `displays`, `operating_system`, `temp_dir`, `home_dir`, `logs_path`, `downloads_path`, `version`, `is_packaged`, `user_data` | main (system.txt, logs archive) | `os.cpus()`, `os.totalmem()`, `Date#toString()`, `screen.getAllDisplays()`/`getDisplayMatching`, `os.release()`, `os.tmpdir()`, `app.getPath` | `system.rs`, `services.rs` `MainApp` | done | unit; an ignored test holds this PC's Electron answers (CPU model with its trailing spaces, 16 CPUs, memory, the four screens with size, frequency and scale, zone names) and passes when run by hand here (`-- --ignored`) |
| 19 | `AppForMain::gpu_device`, `gpu_feature_status`, `electron_version` | main | `app.getGPUInfo("basic")`, `app.getGPUFeatureStatus()`, `process.versions.electron` | `MainApp`: null, none, the WebView2 runtime's version | differs | code |
| 20 | `AppForMain::switch_value` | main | `app.commandLine.getSwitchValue` | `process::switch_value` (Chromium's parsing: last wins, stops at `--`, Windows `-`/`/` and any case) | done | unit |
| 21 | `EngineApp` (`before_quit_for_update`, `quit`, `show_notification`) | main (update engine) | electron-updater's `app.emit("before-quit-for-update")`, `app.quit()`, `new Notification({title, body}).show()` | `services.rs` `UpdaterApp` (`life::quit` with `for_update`), `notification.rs` (a WinRT toast, ToastText02, with the launcher's AppUserModelID) | done | unit (the update's quit, the toast XML); code (a toast was not shown) |
| 22 | `InstallOps` | main (update engine) | `child_process.spawn/execFileSync`, `fs.unlinkSync/renameSync`, `shell.openPath` | `services.rs` `AppInstallOps` (ppo-main's `SystemOps`, `shell_ops::open_path_now`) | done | code |
| 23 | `DolphinIpcHost` (`open_path`, `install_rosetta`) | dolphin (`setup`) | `shell.openPath`, `installRosettaElevated` | `dolphin_host.rs` (the crate's own `install_rosetta`) | done | code |
| 24 | the Hardware Acceleration warning | main.ts | `log.warn(...)` | `HostServices::log_hardware_acceleration` | done | code (the sidecar still writes it until 22b) |
| 25 | `EngineEnv`, `UpdaterEnv`, `NetworkEnv`, `IsoChecker` | main | `app`, `process`, `os`, `dns`, electron-updater's paths | assembled from rows 1 to 4 where `ppo_main::setup::setup` is called | 22b | — |
| 26 | the crates' traits over each other (`BrawlbackDolphin`, `GamesMods`, `SpectateSettings`, ...) | all | the TypeScript objects passed between `setup` calls | the 22b plan below | 22b | — |
| 27 | `game-asset://` answers and its cache folder | game_assets | `protocol.handle` in game_assets/setup.ts | `protocols.rs`, `env.rs` today; `GameAssets::handle_game_asset_protocol`, `cache_dir()` in 22b | 22b | — |

Row 15's note: `MessageBoxOptions` does not say whether the original passed a window.
`confirmAdoptGameFiles` passes the focused or first window, the replay's play-anyway question
none. `AppDolphinHost` tells them apart by the title (only the replay question has one) until the
crate says it (see "Needs from others").

### Tests and the end check

`cargo test -p brawl-online-launcher`: 75 pass, 2 ignored (this PC's answers, and moving a real
file to the Recycle Bin); with the first run by hand on this PC, 76 pass. The end check: the Tauri
launcher (debug build, `PPO_BACKEND` unset, so `mixed`) started once on a new scratch profile with
the servers at a closed local port and no `PPO_TRY_HOST_SERVICES`: the window showed with the
page, the sidecar (three electron.exe) and six msedgewebview2.exe ran under it, main.log had the
modules' usual lines (the closed port's and the missing Dolphin's errors among them, from the
sidecar); a WM_CLOSE to its window ended it within the 60 s waited for, main.log ending with
"Worker pool terminated", and none of its child processes was left.

### How the window-level services were checked

A run from the checkout with `PPO_TRY_HOST_SERVICES=message-box,hand-over,open-path`
(`host/try_services.rs`, never in a packaged build) shows each one after the window and logs each
answer to stderr. The run used a scratch profile (`PPO_USER_DATA_DIR` under
`E:\brawl-online-testing\tauri-launcher\host22a\`), the servers pointed at a closed local port
(`PPO_ACCOUNTS_URL`, `PPO_WEBSITE_URL`, `PPO_UPDATES_URL`, `PPO_PPLUS_VERSIONS_URL`,
`PPO_BRAWLBACK_SERVER` = `http://127.0.0.1:9`, `PPO_MM_HOST=127.0.0.1`), the main window on the
primary screen; the windows were listed with their class, owner, styles and size by a script
(EnumWindows, GetWindowLong, GetWindowRect), the boxes answered with a posted WM_COMMAND IDCANCEL,
and the launcher stopped by its PID (its sidecar and web view processes ended with it).

| Item | Electron 34 (probe) | Tauri (try run) |
|---|---|---|
| Adopt box (on the window) | `#32770` owned by the window, titled with the app name ("Brawl Online-dev" unpackaged), 366 x 207; "Use these files" a default command link (style 0x5000200F), Cancel 0x50000000; IDCANCEL answers 1 | the same: owned by the main window, same title, size, button styles; answer 1 |
| Replay box (no window) | `#32770`, no owner, titled "Replay", 366 x 237; "Play anyway" has the default style although `defaultId` is 1 (message_box_win.cc's quirk); IDCANCEL answers 1 | the same |
| Hand-over window | `Chrome_WidgetWin_1`, 340 x 92, style 0x14C00000, ex style 0x08000108 (NOACTIVATE, TOPMOST, WINDOWEDGE), not the foreground window, titled with the app name | Tauri's window class, 340 x 92 where `TransitionWindow` put it (the middle of the work area of the screen under the pointer: 1110, 654 on the primary screen), style 0x14C00000, ex style 0x08000108, not the foreground window, same title; the page drawn (logo ring, "Brawlback", "vs Player 2", "Starting Dolphin..."), then "Connecting..." and closed after 15 s; no load error logged |
| `shell.openPath` of a missing file | Windows' box titled with the path (OK only, no owner), then "Failed to open path" | the same box (572 x 140), then "Failed to open path" |

Found while checking: a screen's DIP size depends on where it is. Chromium scales the screen's
pixel rectangle in the virtual screen and encloses it, so the 1920 x 1080 screen at pixel
(3640, 139) at 150 % is 1281 x 721 DIPs, not 1280 x 720 (`system::dip_length`, used for the
displays and the hand-over window's work area). wry's page-load event never comes for the hand-over page, because WebView2
gives an empty `Source` for a data: URL that long and wry drops an event whose address does not
parse. `hand_over.rs` follows the navigation with WebView2's own NavigationStarting and
NavigationCompleted instead. tao also gives the window a system menu, WS_EX_APPWINDOW and
WS_EX_ACCEPTFILES, which Electron's has not; they are taken off.

## Differences that remain

As of "Closing (22d)". Each is something a player, a page script or another program could tell;
none is in what the launcher's page reads today.

1. **Menu bar look (Windows).** The bar and its menus are Windows' own, not ones Chromium draws:
   the bar is 20 pixels high where Electron's is 26 (the page is 691 high against 685 while it
   shows), and the menus have the system's look. The keys, the items and when the bar shows and
   hides are the same, including when the page stops the key (22d). Engine matter.
2. **Names on `window`.** `__TAURI_INTERNALS__`, `__TAURI_EVENT_PLUGIN_INTERNALS__`, `ipc` and
   `isTauri` (not enumerable, so only `Object.getOwnPropertyNames(window)` shows them), and `chrome`
   has `webview`. Cannot go: Tauri and wry define the first four with `Object.defineProperty`
   without `configurable` (they cannot be deleted or hidden), Tauri's Rust side runs
   `window.__TAURI_INTERNALS__.runCallback` for every answer and event, wry's `ipc.postMessage` and
   the bridge's dropped-file paths call `chrome.webview` when they run. (`__PPO_IPC__` is gone: the
   bridge's deliver function is a hidden field of `__TAURI_INTERNALS__`; Edge's `chrome.loadTimes`,
   `csi` and `app` are deleted.)
3. **Functions the bridge replaces to answer as Electron** (`fetch`, `Permissions.prototype.query`,
   the getters of `screenX/Y`, `screenLeft/Top`, `outerWidth/Height`, `Notification.permission`,
   `StorageManager.persisted/persist`) keep their names and lengths, but `String(fn)` is their
   source, not "[native code]", and `response.clone()` of a game asset's `fetch` gives "cors" again
   (the clone is made from the response's own state). Seen only by a script that looks.
4. **When the window shows.** At the page's first contentful paint as the page hears of it
   (`ppo:firstPaint`; at most 5 s after the load, then anyway): 0.1 to 0.5 s after the load
   (7 starts on scratch profiles: 0.10, 0.16, 0.26, 0.23, 0.36, 0.44, 0.23 s), never before
   something is painted. Electron shows at its first visually non-empty paint, 6 to 16 ms after the
   load (3 starts). WebView2 says nothing of a paint to the program; the page hears of it only once
   the frame is presented and its own work lets it.
5. **`screenX`, `outerWidth` and the others** are this launcher's window's at its last move or
   resize, the same numbers as Electron's (normal 640,325 1280x750, maximized the work area
   0,0 2560x1400, minimized -32000,-32000 160x28, full screen 0,0 2560x1440); Electron's sometimes
   keep the old ones for a few seconds after a restore.
6. **Downloads.** The save dialog Electron shows is shown (its title the download's address, over
   the window, which it disables, at the same place; cancelled: no file, nothing else shown). Not
   compared: its file type list, and a save to a chosen file (the test input could not type in the
   dialog). Nothing in the page starts a download.
7. **Developer tools** open in a window of their own (WebView2 has no docked tools), the right-click
   item reads "Inspect" in Edge's wording, and electron-debug's extras (tools opened at start) are
   not there. Development only.
8. **A web page window whose page fails to load** is closed; Electron leaves it hidden for the life
   of the launcher. Kept on purpose: the hidden window counts as an open one, so after the main
   window is closed Electron's launcher keeps running with nothing to see (`window-all-closed`
   never comes); a player would see a launcher that does not start again until it is ended in Task
   Manager. Seen otherwise: the menu's window list and `getAllWindows` have one window fewer.
9. **With `PPO_BACKEND=node` or `mixed` only** (comparison tools since 22d): quitting waits at most
   60 s for the sidecar's `sidecar:beforeQuit`, and this process's lines can come later among the
   module lines than in Electron (section 7, "main.log while the sidecar runs").
10. **Drag out of the page and the path of a dropped file are Windows only.** On macOS and Linux
    `onDragStart` logs that it is not built and `getFilePath` gives `""`. Not built.
11. **Pixels**: see section 2. Engine matter.
12. **The page's storage, carried over** (section 8): its own line at the first start, at debug
    level (never in main.log; on stdout and, unpackaged, the page's console), a lone surrogate in a
    stored key or value arrives as U+FFFD, and storage the Electron launcher writes after this
    launcher's first start on the profile is not carried again.
13. **The search game picture's file** (section 9, row 16): its pixels are Electron's, but the PNG
    is written by another encoder and zlib, so its bytes, and the 12 hex of their SHA-256 in its
    file name, differ; a picture read from a PNG with a gAMA chunk gets an sRGB chunk where
    Electron writes Skia's ICC profile. Cannot go without Skia's encoder and Chromium's zlib with
    their settings. Seen by whoever opens the file; the game draws the same banner.
14. **system.txt's GPU lines and "Electron" version** (row 19): there is no Chromium GPU process
    to ask, so the GPU device list is null and the feature status absent (as Electron writes them
    when `getGPUInfo` fails), and the version given where Electron's stood is the WebView2
    runtime's. Cannot go: WebView2 gives neither. Seen in a bug report's logs archive.
15. **A hand-over page that fails to load** rejects with Electron's ERR_FAILED (-2) text whatever
    the failure was: WebView2's error statuses are not Chromium's net errors and do not map one to
    one. The page is a data: URL that does not fail; a replaced load still gives ERR_ABORTED (-3), a
    closed window ERR_FAILED (-2), as Electron.
16. **Message box, save dialog and toast on macOS and Linux** are `rfd`'s and a no-op, not
    Chromium's (never built; see "Not verified").

Gone in 22d (see "Closing (22d)"): a menu key the page stops, permission states asked ahead,
`outerWidth/outerHeight`, a game asset's `Response.type`, `__PPO_IPC__` and Edge's `chrome` extras,
the window showing at load, downloads' Edge bubble, the quit listeners (both launchers wait for them
in every run seen), which message box has a window (`on_window`, 22c), and the sidecar-only
differences as defaults.

## Not verified

- **macOS and Linux: everything.** The code for them was written from Tauri's, tao's and muda's
  documentation and never compiled: `menu.rs`'s macOS menu, the overlay title bar, `Reopen`, the
  stay-open-after-close of macOS, the Linux icon, `rfd` dialogs, the 300 ms end-of-move rule. On
  those systems the page is still served by Tauri's own scheme handling (WKWebView and WebKitGTK
  keep `app://` and `game-asset://` as they are); none of section 1's WebView2 settings has a
  counterpart written.
- Section 7 on macOS and Linux: `open-url`, `open-file`, `activate`, the window offered again,
  the single instance socket outside Windows, and whether Electron adds
  `--allow-file-access-from-files` to a second start's list there (added on every system here).
- A replay opened from outside that does play (`replays_showStatsPage` reaching the page): no
  Dolphin may be started in these checks.
- The updater's quit-and-install and a quit while the game's Dolphin closes or a settings save is
  on its way: by unit tests of `shutdown.rs` and code only.
- A real file picked in the open dialog (the dialog was closed with Escape in both).
- `window.open` and `target=_blank` reaching the system browser.
- The windows of `openInNewBrowserWindow`.
- The development menu and keys against an Electron development build (Electron's
  `NODE_ENV`/`DEBUG_PROD` are build-time, and only the production build was at hand).
- Pinch, swipe, IME, the spellchecker's marks, autofill: by setting or default only.
- Two screens, a change of DPI, a system language other than en-US.
- START_MINIMIZED against Electron (it needs an Electron build made with the variable).
- Section 9 on macOS and Linux: every `cfg(not(windows))` part of `app/src/host/` (`open` for the
  shell calls, `rfd` boxes and save dialog, Tauri's screens for the hand-over window, no toast,
  `sysctl.proc_translated`) was written from documentation and never compiled.
- Section 9 rows not run against Electron: `openExternal` (it opens the browser), the save
  dialog (a person picks), `showItemInFolder`, the update toast, `InstallOps`; the system answers
  on another PC (the ignored test holds this PC's).

## Needs from others

- **ppo-platform**: `app.isPackaged` (`env.rs` has `packaged` fixed to false), `getAssetPath` for
  the icons, the log file. Marked `// TODO(port): from ppo-platform`.
- **ppo-settings**: `Host::app_settings` and `update_setting` ask the sidecar until the crate is
  switched.
- **ppo-common**: `interface_zoom.rs` has its own copy of the two zoom constants.
- **dolphin and replays**: `sidecar:openReplayFile` and `sidecar:beforeQuit` are copies of main.ts
  code in the sidecar; they become calls into those crates.
- **Work package 21 (life of the app)**: done, section 7; what the crates register at the
  switch-over is listed there.
- **Packaging (23)**: `NODE_ENV`, `DEBUG_PROD` and `START_MINIMIZED` are read with `option_env!`
  when the build is packaged, so the build has to set them as webpack's EnvironmentPlugin does.
  The WebView2 runtime has to be on the PC (Windows 11 has it; Windows 10 needs the bootstrapper).
- **`Cargo.lock`** is changed by this package's dependencies (`windows-core`, `rfd`, the windows
  crate's features; work package 24: `crc`, `snap`) and was left uncommitted, as the contract says.
- **ppo-dolphin (work package 22a)**: `manager::MessageBoxOptions` needs a field saying whether
  the box belongs to the launcher's window (`confirmAdoptGameFiles` passes one, the replay's
  play-anyway question none), e.g. `pub on_window: bool`; `AppDolphinHost` then reads it instead of
  the title. The crate's dolphin-side traits of other crates (listed in the 22b plan's open
  points) are not implemented for `DolphinManager` yet.
- **`Cargo.lock` (22a)**: `mozjpeg` 0.10 (`mozjpeg-sys` built from C, no NASM), `image` and `png`,
  and the windows crate's `Win32_System_Registry`, `Win32_System_SystemInformation`,
  `Win32_System_Threading`, `Win32_System_Time`, `Win32_UI_Controls`, `Data_Xml_Dom`,
  `UI_Notifications` features; left uncommitted.
- **The coordinator (`PORTING.md`)**: work package 24 closes "The app: the first start does not move
  the old file:// localStorage" under "Deviations to remove" and the open question "The profile's
  web storage"; the new open decisions are 14 and 15 above. `PORTING.md` was not edited by the
  package.

### What `transition_window.ts` needs from the shell

Ported in work package 22a (section 9, row 14, `app/src/host/hand_over.rs`). What was listed before: a window with no frame, not resizable, not movable, not focusable, not in the
taskbar, above everything (Electron's "screen-saver" level), placed on the work area of the screen
nearest the pointer, background `#171a2e`, JavaScript off, loading a `data:text/html` URL, shown
without taking the keyboard when ready, destroyed on request, and a 90 s timer that destroys it.
Tauri 2.13 has window options for most of these (`decorations`, `resizable`, `focusable`,
`skip_taskbar`, `always_on_top`, `background_color`, `disable_javascript`; a `data:` URL needs the
`webview-data-url` feature). To settle when it is ported: the "screen-saver" level (Tauri's
always-on-top is one level; on Windows Electron's level is `HWND_TOPMOST` too), showing without
activating (Windows: `ShowWindow(SW_SHOWNOACTIVATE)` by hand), "not movable" (a window with no
frame and no drag region cannot be moved by the player anyway), and the screen nearest the pointer
(`cursor_position` and `monitor_from_point`).

## Found on the way (not this package's)

- The sidecar's replay database fails to start: its log has "Error migrating database ... ENOENT
  ... release\app\dist\sidecar\dist\migrations". The Replays page of the Tauri launcher is empty.
- The page's `takeBrawlLinks` call had no handler in the sidecar ("No handler registered"): now
  answered by the app (section 7).
- The debugging ports of both launchers refuse or time out for seconds at a time on this PC while
  other work fills it. Tools that connect need
  `NODE_OPTIONS=--no-network-family-autoselection` and retries (`tools/parity/cdp.mjs` has
  neither).
- The bridge's start script is read when the app starts: a bridge change needs the app started
  again, not the page reloaded.
- tao answers `WM_WINDOWPOSCHANGING` itself, so Windows never holds a size set by another program
  to the window's minimum; `webview_windows.rs` does it. wry's `WebMessageReceived` handler fails
  on a message that is not a string and later handlers are not called; the dropped file's path is
  therefore carried by an ordinary Tauri call written as a string.
- WebView2 passes a lone Alt and F10 to the window as a `WM_SYSCOMMAND` it waits on: with a menu
  open, the page's calls and the debugging port stop until it closes. The window swallows that
  message and follows Alt itself.

## Looks wrong in the original

- `effectAllowed` of a drag out of Electron's page is "copyLink" although the launcher means a
  copy. Ported as it is.
- The open dialog has no parent window (`setup.ts` passes none), so it can go behind the launcher
  and the launcher stays usable while it is open. Ported as it is.
- The mouse's back button goes back in the page's history in the Electron launcher. Ported as it
  is.
- A second start of the launcher installs every module (settings, the replay database, the update
  checker's setup...) and logs their first lines into the running launcher's main.log before it
  ends: main.ts calls `app.quit()` when the lock is not obtained but goes on. Ported as it is.
- A bad `PPO_*` test switch leaves the launcher running with no window after its error box, until
  it is stopped from the Task Manager. Ported as it is.
- `waitForMainWindow` waits up to 20 s but fails after 10 s or more even when the page did load
  (`retryIdx >= 100`). Ported as it is.
- `LegacyLocalStorage` sets `rendererStorageMoved` even when the file:// page could not be read
  (`handOver` runs after a `null`): one failed or slow (over 5 s) first start loses the old
  storage for good. Ported as it is, and the web view's own move does the same.
- `second-instance`'s `argv.length === 1` is never true in Electron (it adds
  `--allow-file-access-from-files`); the switch, as last item, is then dropped by `handleOpenFile`.
  Same here.

## Open decisions for the owner

1. **The engine.** With the two features off, what is left of the pixel difference is rounding
   between Chromium 132 and 158. It cannot be removed while the page runs in the system's
   WebView2, and it will move again whenever Windows updates the runtime. The choices: accept it
   (no cost; a player cannot tell 1 of 255 in a flat fill); ship a fixed WebView2 runtime with the
   launcher (well over 100 MB more to download; the engine then only changes when we change it,
   and updating it becomes our job; it is still not Chromium 132 unless that old runtime is
   shipped, which no longer gets fixes); or wait for Tauri's Chromium runtime.
2. **The two features switched off.** `UseGammaContrastRegistrySettings` off means the ClearType
   tuner's contrast is not followed, as in Electron 34. `SkiaGraphite` off keeps the older
   renderer; a later runtime may drop the switch, and the text would then change by the amounts in
   the "before" column. Keep both off (as now), or follow the runtime's defaults.
3. **The user agent** is frozen to the Electron launcher's strings (Chrome 132, Electron 34.5.8)
   so that servers and logs see what they saw. It will drift from the real engine. Keep, or name
   the real engine and the new launcher.
4. **The menu bar on Windows.** Windows' own bar (as now: 6 pixels lower, system look), or a bar
   drawn by the page to look like Electron's (work in the page, which this port otherwise leaves
   alone), or no bar at all with the keys kept.
5. **Permissions asked ahead** say "prompt" (difference 3). If any page code starts to ask before
   requesting, the bridge would have to answer for `navigator.permissions.query`. Leave, or patch
   the query in the bridge now.
6. **Extra names on `window`** (difference 4): leave, or have the bridge delete `chrome.webview`
   and `external` (Tauri's own objects cannot go).
7. **Downloads** (difference 8): leave, or build Electron's save dialog on `DownloadStarting`
   before any page feature needs one.
8. **Shown at load** (difference 7): leave, or show on the first frame (a little more code on
   Windows; not possible the same way on macOS and Linux).
9. **Drag out and dropped paths on macOS and Linux** (difference 12): both need native code per
   system (NSDraggingSource and NSPasteboard; GTK drag and drop) and a Mac and a Linux PC to try
   them on. They block those systems' replays being dragged out and dropped in.
10. **The web page windows' folders** (`webview-external/<host>`): Electron keeps nothing on disk
    for them; here an empty profile folder per site stays. Leave, or delete them at quit.
11. **Quit's 60 s limit** (difference 11): keep, lengthen, or wait without limit as Electron does.
12. **A second start's module installation** ("Looks wrong in the original"): ported, so each
    `brawlonline://` link clicked while the launcher runs costs a start of the sidecar (later: the
    crates' setups) and its lines in main.log, as in Electron. Keep, or have a second start hand
    over and end at once (quicker; main.log loses those lines, the Hardware Acceleration warning
    among them).
13. **A bad test switch keeps a windowless process** (ported as is): keep, or end after the box.
14. **Going back to the Electron launcher after the storage move** (section 8). The Electron
    profile's LevelDB is never written, so the Electron launcher still shows its own storage as it
    was. Two consequences: (a) for a profile of a launcher before app://, this launcher sets
    `rendererStorageMoved` as the Electron launcher would; an Electron launcher started on it
    afterwards no longer moves its file:// entries and shows an empty app:// storage (the
    entries are now only in this launcher's web view); (b) what the Electron launcher stores after
    this launcher's first start is not carried over again (the web view's marker). Leave; or leave
    the setting to the Electron launcher and keep a marker of this launcher's own for the file://
    move too (Settings would then differ from what the Electron launcher writes at that start); or
    carry again when the Electron profile's storage is newer than the marker.
15. **This launcher's own log line** at the first start ("Moving N localStorage entries from the
    Electron launcher's profile", info level, so in main.log only in test mode and development):
    keep, or drop to keep main.log line for line the Electron launcher's.

## Plan for work package 22b: `installModules` in Rust

`src/main/install_modules.ts`, line by line, with the Rust call that replaces it, in the same
order, in one function of the app (`install_modules(host, registry, events) -> Modules`, called
from `main.rs` where the sidecar is started today, also in a second start). `s` is
`host.services` (section 9); `reg` the `Registry`, `ev` the `Events`. "Adapter" is a small
implementation of a crate's trait over another crate's object; where none exists yet it is named
under "Open points".

| Line | TypeScript | Rust | Host service | Crate trait implementations given |
|---|---|---|---|---|
| 26 | `new SettingsManager()` | `let settings = ppo_settings::SettingsManager::new(&s.app_info, ev.clone())?` | row 4 (`AppInfo`) | — |
| 27 | `new AppUpdater(settingsManager)` | `let engine = ppo_main::update_engine::AutoUpdater::new(EngineEnv{..}, s.engine_app(), s.install_ops(), signature); let updater = ppo_main::app_updater::AppUpdater::new(Arc::new(engine.clone()), updater_settings, UpdaterEnv{..})` | rows 1 to 4 (EngineEnv: platform, arch, version, app name, packaged, userData, `update_engine::app_cache_dir`, `<resources>/app-update.yml`, `os.release()`, the locale as Accept-Language, clock, random bytes, the log; UpdaterEnv: exec path, `os.tmpdir()`, `PPO_UPDATES_URL`), 21, 22 | `EngineApp` = `s.engine_app()`, `InstallOps` = `s.install_ops()`; `UpdaterSettings` for `SettingsManager`: adapter |
| 28 | `new DolphinManager(settingsManager)` | `let dolphin = ppo_dolphin::manager::DolphinManager::new(settings.clone(), s.app_info.clone(), Arc::new(AppDolphinHost(s.clone())))` | 1, 15, 16 | `DolphinHost` = `host/dolphin_host.rs` |
| 29 | `dolphinManager.setLaunchGate(() => appUpdater.assertUpToDate())` | `dolphin.set_launch_gate(Arc::new(move \|\| { let u = updater.clone(); async move { u.assert_up_to_date().await.map_err(..) }.boxed() }))` | — | the error turned into the manager's (`ManagerResult`) |
| 30 | `appUpdater.setBusyCheck(() => dolphinManager.isBusy())` | `updater.set_busy_check(move \|\| dolphin.is_busy())` | — | — |
| 31 | `setupDolphinIpc({ dolphinManager })` | `ppo_dolphin::setup::setup(&mut reg, ev.clone(), dolphin.clone(), Arc::new(AppDolphinHost(s.clone())))` | 9, 23 | `DolphinIpcHost` = `host/dolphin_host.rs` |
| 32 | `setupProjectPunchIpc({ dolphinManager })` | `ppo_project_punch::setup::setup(&mut reg, ev.clone(), PunchSetup{ dolphin, env: s.env(), is_packaged, fetch: None, other_pplus_build })` | 1, 4 | `PunchDolphin` for `DolphinManager`: adapter |
| 33 | `setupAccountsIpc()` | `let accounts = ppo_accounts::setup::setup(&mut reg, ev.clone(), AccountsSetup{ app: s.app_info.clone(), env: s.env(), test_mode_active: s.test_mode_active })` | 1, 4, 5 | — |
| 36-41 | `app.whenReady().then(prefetchAtStart(activeId))` | `spawn(s.ready.wait().then(move \|_\| if let Some(uid) = active_id(&settings) { accounts.accounts_manager.prefetch_at_start(&uid) }))` | 8 | — |
| 42 | `setupSocialIpc({...})` | `let social = ppo_social::setup::setup(&mut reg, ev.clone(), SocialSetup{ accounts_api, user_data, session_token, netplay_online_dir })` | 4 | `session_token` from the accounts manager, `netplay_online_dir` from the Dolphin manager: closures |
| 43 | `setupDiscordIpc({ dolphinManager })` | `let discord = ppo_social::discord::setup::setup(&mut reg, DiscordSetup{..})`; WillQuit step `discord.close()` | — | eight closures over the Dolphin manager and the replay reader |
| 44 | `setupSpectateIpc({...})` | `ppo_spectate::setup::setup(&mut reg, ev.clone(), SpectateSetup{ accounts_api, session_token, dolphin, settings })?` | — | `SpectateDolphin`, `SpectateSettings`: adapters |
| 45 | `setupReplaysIpc({...})` | `let replays = ppo_replays::setup::setup(&mut reg, ev.clone(), ReplaysSetup{ user_data, locale, is_development, migrations_folder, trash_item, highlight_settings, replay_folders, manual_clips, save_manual_clips, root_slp_path, spectate_dir, room_watch_dir })`; Quit step `replays.quit().await`; the Dolphin manager's replay path rebaser and playback status | 4, 6, 7, 11 | settings and Dolphin folders: closures |
| 46 | `setupSettingsIpc({...})` | `ppo_settings::setup::setup(&mut reg, SettingsSetup{ settings_manager, dolphin_manager, with_own_replay_folder, set_auto_install_on_app_quit: move \|v\| engine.set_auto_install_on_app_quit(v), platform })`; WillQuit step: the save on its way | 2 | `DolphinManagerForSettings` for `DolphinManager`: adapter |
| 47 | `setupModsIpc({...})` | `let mods = ppo_dolphin_mods::setup::setup(&mut reg, ev.clone(), ModsSetup{ settings, dolphin, dolphin_setup, accounts, open_path: s.open_path(), base: None })` | 9 | `ModsSettings` (exists for `SettingsManager`); `ModsDolphin`, `ModsDolphinSetup`, `ModsAccounts`: adapters |
| 48 | `setupGamesIpc({...})` | `let games = ppo_dolphin_games::setup::setup(&mut reg, ev.clone(), GamesSetup{ dolphin, mods, site: accounts_api, open_path: s.open_path(), env: s.env(), is_packaged, base: None })`; after ready `games.when_ready()` | 1, 4, 8, 9 | `GamesDolphin`, `GamesMods`: adapters |
| 50 | snapshot makers 60 s after ready | `spawn(s.ready.wait().then(\|_\| sleep(60 s)).then(move \|_\| dolphin.start_snapshot_makers()))` | 8 | — |
| 51 | `isoGameDataReader(dolphinManager)` | `let game_data = ppo_main::check_iso::iso_game_data_reader(dolphin_for_game_data); let iso_checker = Arc::new(IsoChecker::new(s.user_data(), ev.clone()))` | 4 | `GameDataDolphin`: adapter |
| 52-69 | `setupGameAssetsIpc({...})` | `let assets = ppo_game_assets::setup::setup(&mut reg, ev.clone(), GameAssetsSetup{ is_packaged, cwd: s.cwd(), user_data, env: s.env(), when_ready: s.ready.wait(), iso_path, dolphin_manager, check_iso: iso_checker.check_iso(path, game_data), find_game_card })`; `protocols.rs` answers `game-asset://` with `assets.handle_game_asset_protocol(url)`, `env.rs`'s cache folder is `assets.cache_dir()` | 1, 4, 8, 27 | `DolphinManagerForGameAssets`: adapter; `find_game_card` = `mods.builds()` and `ppo_dolphin_mods::plus_family::identify_plus_family_card(build, dolphin.netplay_launcher_dol())` |
| 70-74 | `setupEmissaryIpc({...})` | `let emissary = ppo_emissary::setup::setup(&mut reg, ev.clone(), EmissarySetup{ dolphin, settings, check_iso, testing: s.emissary_testing(), under_arm64_translation: s.under_arm64_translation() })` | 3, 5 | `EmissarySettings` (exists); `EmissaryDolphin`: adapter; `check_iso` maps `IsoValidity` to `bool` as setup.ts |
| 75 | `dolphinManager.setEmissary(emissary)` | `dolphin.set_emissary(Arc::new(move \|\| emissary.emissary()))` | — | — |
| 76 | `setupBrawlbackIpc({...})` | `let brawlback = ppo_brawlback::setup::setup(&mut reg, ev.clone(), BrawlbackSetup{ dolphin, settings, social, windows: s.hand_over_windows()?, user_data, is_packaged, when_ready: s.ready.as_fn(), safe_storage: s.safe_storage(), open_external: s.open_external(), env: s.env(), platform: s.platform() })`; WillQuit step `brawlback.quit()` | 1, 2, 4, 8, 10, 13, 14 | `BrawlbackSettings` (exists for `SettingsManager`), `BrawlbackSocial` (exists for `SocialClient`); `BrawlbackDolphin`: adapter |
| 77 | `new BrowserWindowManager()` | the app's `browser_windows.rs` (already) | — | — |
| 78 | `setupMainIpc({...})` | `let update_events = ppo_main::setup::setup(&mut reg, ev.clone(), MainSetup{ dolphin_manager, settings, accounts, app_updater: updater.clone(), app: s.app_for_main(), iso_checker, network: Arc::new(NetworkEnv{..}) })`; `engine.set_listener(..)` to `update_events`; `updater.verify_pending_update()` before `note_launch_version`, `start_periodic_checks()` after the window (section 7 rows 34, 36) | 17 to 20 | `DolphinManagerForMain`, `SettingsForMain`, `AccountsForMain`: adapters |

Then, as section 7's "What each crate registers at the switch-over" lists: the quit steps,
`s.log_hardware_acceleration(setting)` before the start lines, `writes_log_file` true, and the
sidecar removed once `PPO_BACKEND=rust` is the default.

### Open points

- **Adapters nobody has written yet**: `UpdaterSettings`, `PunchDolphin`, `SpectateDolphin`,
  `SpectateSettings`, `DolphinManagerForSettings` (only a test one in ppo-settings), `ModsDolphin`,
  `ModsDolphinSetup`, `ModsAccounts`, `GamesDolphin`, `GamesMods`, `GameDataDolphin`,
  `DolphinManagerForGameAssets`, `EmissaryDolphin`, `BrawlbackDolphin`, `DolphinManagerForMain`,
  `SettingsForMain`, `AccountsForMain`, and `LaunchVersionSettings` for `SettingsManager` (only a
  test one in ppo-platform). Most are over `ppo_dolphin::DolphinManager`, which is still being
  finished: either the crates that define them implement them for the real types (as
  ppo-brawlback did for `SettingsManager` and `SocialClient`), or 22b writes them in the app. The
  first keeps the app small and lets each crate test its own.
- **`NetworkEnv`** (STUN servers, DNS lookup, NAT targets, gateway programs, the PC's addresses,
  `countHops`) and the update engine's `SignatureCheck` (ppo-main's `update_signature`) and `UpdaterLog`: built from ppo-main's own
  parts; nothing of Electron is in them, but no code puts them together yet.
- **`MessageBoxOptions` has no window flag** (row 15): the title stands in until ppo-dolphin adds one.
- **`PunchSetup::other_pplus_build`**: the mods manager's lookup, a closure 22b writes.
- **Order at start**: setup.ts's `whenReady` work (games' `when_ready`, prefetch, snapshot makers)
  hangs on `s.ready`, which is set in Tauri's setup before `life::after_ready`, as Electron's ready
  comes before `createWindow`. The setups themselves run before the window, as `installModules`
  runs before `app.whenReady()` in main.ts.
- **One `Registry` and `Events`**: the crates register on the one the window's `Host` routes to;
  with `PPO_BACKEND=mixed` a channel answered by a crate must no longer go to the sidecar (the
  routing of `host.rs`).

## Switch-over (22b)

With `PPO_BACKEND=rust` the launcher runs with no sidecar: every module is set up by this process
and every endpoint the page calls is answered in Rust. `mixed` and `node` are unchanged: the old
main process still sets the modules up there. The sidecar is still in the tree. (Since 22d `rust`
is the default: "Closing (22d)".)

### What is wired

- `install_modules.rs` `install`: the plan's table above, row by row in install_modules.ts order
  (settings manager; update engine and AppUpdater with the installer's signature check and
  electron-updater's logger; Dolphin manager with its launch gate and the updater's busy check;
  Dolphin, Project Punch, accounts (`prefetchAtStart` once ready), social, Discord, spectate,
  replays (path rebaser, playback statuses' clips, room watch's clips, seek bar marks), settings,
  mods, games (`when_ready` once ready), snapshot makers a minute after ready, the ISO checker, game
  assets (`findGameCard`, the Project+ look, the isoPath and Dolphin event listeners), EmissaryRecomp
  (`set_emissary`), Brawlback, main). It also answers `getAppBootstrapSync` (ppo-main leaves it to
  the app): without it the preload's `sendSync` had no answer and the page stayed empty.
- `add_quit_steps`: BeforeQuit closes the netplay Dolphin; WillQuit closes Discord and Brawlback
  and waits for the settings save on its way (5 s, ended by a second quit); Quit ends the replay
  workers and runs the update's install on quit.
- `main.rs`: the Hardware Acceleration warning before the start lines; a second start installs every
  module, then ends. `life.rs`: `verifyPendingUpdate` and `noteLaunchVersion` before the window,
  `startPeriodicChecks` after it. `host.rs`: File > Open's replay is played by the Dolphin manager
  (`play_replay`); an endpoint's rejection is logged on the `ipc` scope as utils/ipc.ts does.
  `protocols.rs`: `game-asset://` is answered by ppo-game-assets.
- Adapters written in the app (`adapters.rs`, each with a test): `UpdaterSettingsOf`,
  `SettingsForMainOf`, `SpectateSettingsOf` (over `SettingsManager`), `ModsAccountsOf`,
  `AccountsForMainOf` (over `AccountsManager`), and the clip and mark conversions between the
  Dolphin manager and the replays module. The others in the open points above are implemented by
  their crates now.

### Endpoints Rust answers at start

Everything the page calls at start and in the flows below: `getAppBootstrapSync`,
`getAppSettingsSync`, `takeLegacyLocalStorage`, electron-log's channel, `downloadDolphin` (both
types), `checkForUpdate`, accounts' restore and changelog feed, the replays search, the social,
spectate, mods, games, Project Punch, EmissaryRecomp, Brawlback and game asset states. No call went
unanswered ("No handler registered" is in neither stderr nor main.log).

### How it was checked (2026-12-14)

Both launchers on scratch profiles under `E:\brawl-online-testing\tauri-launcher\switch22b\`, the
Tauri one with `PPO_BACKEND=rust` (port 9343), the Electron one (`electron release/app`, port 9344),
both `NODE_ENV=production` and started from `launcher\`; accounts at local staging
(`http://127.0.0.1:18080`, its test account Red for the signed-in probe); updates, P+ versions, the
games catalog and Brawlback's server at the closed port 39; `PPO_EMISSARY_RELEASES` a folder that is
not there; **`PPO_PPLUS_RELEASE` a zip at port 39**: without it the page's start (`initialize_app.ts`
calls `downloadDolphin` for both Dolphins) makes both launchers download the Project+ 3.2.1 netplay
zip from GitHub into the profile when there is no netplay Dolphin (seen in the first runs here; the
partial downloads were deleted).

main.log of both, line for line after taking out times: the same lines, apart from their order
(modules start at different speeds), the Electron stacks under `(ipc)` and other errors (a Rust
error has no JavaScript stack), and the known "Moving 0 localStorage entries from the Electron
launcher's profile" (open decision 15).

Probes (`tools/parity/probes/`, `node parity.mjs probe ...`):

| Probe | What it does | Result |
|---|---|---|
| `bridge.js`, `game_asset.js` | (earlier packages) | same |
| `webview.js` | (earlier packages) | the known differences 3 to 5 only |
| `settings.js` | start values, an update of three settings, the change events, refused updates, restore | one difference (crate, below) |
| `accounts_signed_out.js` | service URLs (refuses anything but 127.0.0.1), 15 reads with nobody signed in | same |
| `accounts_signed_in.js` | login to staging's Red, 15 reads, logout, reads after | same |
| `replays.js` | 17 replays in a scratch folder: tree, searches with paging and order, all paths, players, versions, stats, stadium stats, highlights, a missing file, all highlights, matches | same |
| `dolphin.js` | paths, play key, missing DLLs, P+ versions, Project+, render jobs, chat key, cancels | one difference (crate, below) |
| `mods.js` | state, folder inspection, builds that are not there, card codesets | same |
| `games.js` | games catalog, Project Punch, EmissaryRecomp, Brawlback, game assets, with refreshes | same |
| `main.js` | required update, update check error, ISO checks of non-discs, links, social, Discord, spectate | same |

Screenshots (`node parity.mjs shot`, now also writing `<name>-diff.png`): landing, Home with the
changelog, the how-to-play dialog, Home, Games (Other Games and its mods), Spectate, Match history,
Replays, Leaderboard, Rulesets, Settings and its eight sections, the theme colour, bug report, log in
and Friends dialogs. Every one differs by at most 6 of 255 (the engine's rounding, open decision 1)
except the theme colour dialog: up to 60 under its blurred backdrop (the same engine difference in
the blur). Once, the changelog and the how-to-play dialog opened in the other order (the changelog
waits for staging's answer); closed, they are the same.

Not done (would start a game, Dolphin or a download): `configureDolphin`, `viewSlpReplay`,
`playHighlights`, `renderHighlights`, `launchNetplayDolphin`, `joinRoomInGame`,
`prepareRoomLaunch`, `softResetDolphin`/`hardResetDolphin`, `preparePPlusRelease`,
`downloadDolphin` with a real release, `installAppUpdate`, `mods_playOffline`/`playOnline`/`host`/
`join`, `games_install`, `projectPunch_install`/`play`, `emissary_install`, `brawlback_setUp`/
`connect`, `gameAssets_extract`, `sendBugReport`, `runNetworkDiagnostics`, `spectate_watch`.

### Found at the switch-over

- **ppo-settings** `updateSettings` with a payload that is not a list: the original answers
  `Error invoking remote method 'updateSettings': TypeError: e is not iterable`, the port
  `... Error: updateSettings: the payload is not what the endpoint takes: invalid type: map,
  expected a sequence`. The page always sends a list.
- **ppo-dolphin** `getDolphinPaths("nonsense")`: the original answers the playback Dolphin's paths
  (any type that is not "netplay" is the playback one), the port rejects with `getDolphinPaths: the
  payload is not what the endpoint takes: unknown variant 'nonsense', expected 'netplay' or
  'playback'`. The page only sends the two.
- **ppo-main** update check against a closed port 9: Electron's net refuses the port itself
  (`net::ERR_UNSAFE_PORT`, Chromium's list of restricted ports), the Rust engine tries it and logs
  `net::ERR_CONNECTION_REFUSED`. Same on any other closed port.
- **The app (fixed in 22c)**: a second start ended right after the setups (`std::process::exit(0)`)
  and its setups' later lines were not in main.log. main.ts calls `app.quit()` at line 139, before
  any listener; Electron's `Browser::Shutdown` waits for the message loop, and once `ready` has been
  emitted (its `whenReady` waiters have run) `RunQuitClosure` posts the loop's end as a task. The
  port now does the same with Tauri: a second start builds a windowless app, sets `ready` in its
  `setup`, and ends on the next turn of the runtime (`main.rs`, `!lock_obtained`). What each second
  start logs before it ends is still a race of the setups' background tasks (see "Real games (22c)").
- The launch gate's `LauncherUpdateRequiredError` reached the Dolphin manager as an `InstallError`
  with its message only, so the page's rejection read `Error: ...`; fixed in 22c (`adapters.rs`
  `launch_gate_error`: `InstallError::named(LauncherUpdateRequiredError::NAME, ...)`, with a test).
  The Dolphin manager's message boxes take their window from `MessageBoxOptions::on_window`
  (`host/dolphin_host.rs`), not from the title. Manual clips that do not read as clips were
  dropped when handed to the replays module; fixed in 22c (`adapters.rs` `manual_clips`,
  `manual_clips_to_save`: such entries are read leniently as the original's object spread does, and a
  save keeps every stored entry it did not change as it was).

### Next step

Run the launcher with `PPO_BACKEND=rust` through the flows that start Dolphin (the list above) on a
PC with a netplay Dolphin and a disc, against staging; then decide the second start's end (above)
and make `rust` the default. (Done in 22c, below.)

## Real games (22c)

Run on 2026-12-14 with the debug build (`PPO_BACKEND=rust`) beside the Electron launcher
(`release/app`), each on its own scratch profile, against the local staging server (accounts and
matchmaking on the LAN address, the games store on port 18095, EmissaryRecomp's local releases).
Every flow was driven through the page's API with `parity.mjs eval` and the probes
`tools/parity/probes/games22c_*.js` (record the events, call, collect). For each flow: the answers
and events, main.log line by line (times masked), each child's command line, working folder and
environment additions (read from the process), the files written in the profile (tree with sizes,
hashes and the text of ini/json), and a screenshot of the game.

| Flow | Result |
|---|---|
| 1. Project+ install (`downloadDolphin`, both types; bundled Dolphin, P+ v3.2.1 from the kept zip) | same: 2812 files of the bundled Dolphin, P+ and the plugin identical file for file; differences are Chromium's own files, random ids, times, and 4 bytes of FAT time in `sd.raw` |
| 2. `configureDolphin` netplay and playback | same: window opens, closed by WM_CLOSE, CLOSED exitCode 0; command line differs only in the quoted program path (known, ppo-dolphin) |
| 3. `viewSlpReplay`, `playHighlights` | same answers, status events, marks and closes; two key orders differ (below) |
| 4. `renderHighlights` and its cancel | same: MP4 7.007 s in both (11.4 MB), cancel `cancelled` + CLOSED exitCode null |
| 5. `launchNetplayDolphin` offline | same: boots to the menu, CLOSED exitCode 0, main.log the same |
| 6. Online Unranked on staging (Tauri as Red, Electron as Blue) | same: both games reach the Unranked CSS, are matched with each other and play game 1; closed each way round (Tauri's game, then Electron's): the other game logs "the opponent disconnected in a match", saves the replay and goes back to the CSS; the launchers' calls, events and command lines are the same |
| 7. Other Games: `games.install('vbrawl')` from the store, `mods.playOffline` | same: 687 MB installed identically (the card differs by FAT times only), same state sequence, same command line (quote aside), boots to the save prompt |
| 8. EmissaryRecomp: `emissary.install()` from the local releases, play P+ with it | same: same install state, same program, working folder and environment (`BRAWL_ONLINE_*`), windowed 640x480, muted |
| 11a. Quit with a game open | same: "The launcher is quitting: closing the netplay Dolphin", exit 0, then the app quits |
| 11b. Second start with a replay path, with a `brawlonline://watch` link (packaged: Electron copy named `Brawl Online.exe` with `resources\app` a junction to `release\app`, against `PPO_PRETEND_PACKAGED=1`) | same in the first launcher: "Second instance detected", the replay plays (same events), the link reaches the page (`onBrawlLink`, the Spectate tab). The second process lived 2.6-3.4 s (Electron) and 0.5-1.3 s (Tauri); the lines it logs before it ends differ (below) |
| 11c. Unpackaged second start | same: neither takes the single-instance lock unpackaged (main.ts:137), so both open a second launcher on the same profile |

Not run (the room, the swapped accounts, Brawlback, spectating and a soak were run in the second
half, below):
- 6, a room (`mods.host`/`mods.join` or the page's rooms): the room is made in the game, which needs
  the pad driven through the room keypad; not done in the time. Swapping the accounts between the two
  launchers was also not done (each closed its game once instead).
- 9. Project Punch install/play: no local stand-in for its release feed. Brawlback
  (`brawlback.setUp`/`connect` against `tools/staging/fake_brawlback.mjs`): not run for time.
- 10. `sendBugReport`: not verified that it goes to the staging accounts server, so not run.
  `runNetworkDiagnostics`, `installAppUpdate`: not run, as asked.
- 11. File > Open's replay: it opens a native file dialog, which cannot be answered without taking
  the focus; not run.

Differences that remain (none is the app's; the crates' are listed under "Found with real games
(22c)"):
- The quoted program path in every Dolphin and EmissaryRecomp command line (known).
- The order of events and log lines of tasks that run at the same time (the 30 s plugin checks, the
  games and mods state events of an install, the first RENDER_PROGRESS against the first
  PLAYBACK_STATUS, "Worker pool terminated" at quit), and the number of progress events of a download
  (their 200 ms throttle over a different length of download).
- A second start: what it logs before it ends is whatever its background tasks reached. Electron's
  (alive until Chromium is ready, ~2.5 s) logs the game asset cache and the EmissaryRecomp source and
  not the database's migrations nor the ISO check; Tauri's (alive until its setup is done, ~0.5 s,
  the tasks running on other threads) logs the migrations and the ISO check, sometimes not the game
  asset cache, never the EmissaryRecomp source (the store is made lazily on its first use).

How to repeat it (scripts in `E:\brawl-online-testing\tauri-launcher\games22c\`, kept only while
the results are; the commands are what they ran):
- Build: from `launcher/src-tauri`, `CARGO_TARGET_DIR=E:/brawl-online-testing/tauri-launcher/target
  cargo build -p brawl-online-launcher`.
- Profiles: `<root>\t` and `<root>\e`, each with `Settings` `{"settings":{"isoPath":<disc>,
  "discordActivity":false,"rootSlpPath":<profile>\replays}}`, a base `Dolphin.ini` in
  `netplay|playback|render/User/Config` with `[Core] SIDevice0 = 6`, `SIDevice1..3 = 0`,
  `[DSP] Muted = True`, `Volume = 0`, `[Display] Fullscreen = False`, and
  `netplay/emissary-recomp/UserData/Config.toml` with `[audio] muted = true` and a `[video]`
  `display_mode = "windowed"`, 640x480. Sign-in: staging's login (`/v1/auth/login`) written into
  `Settings` `accounts` and `sessions.json` as `staging.py` does.
- Environment of both launchers (working folder `launcher/`): `NODE_ENV=production`,
  `PPO_TEST_MODE=1`, `PPO_USER_DATA_DIR=<profile>`, `PPO_REMOTE_DEBUGGING_PORT=9351|9352`,
  `PPO_ACCOUNTS_URL` and `PPO_WEBSITE_URL=http://<staging LAN>:18080`, `PPO_MM_HOST=<staging LAN>`,
  `PPO_UPDATES_URL=http://127.0.0.1:39/staging-no-updates`, `PPO_DOLPHIN_EXTRA_ARGS` (the
  matchmaking host and port 43213, the accounts URL, `UseDevServer=False`, `DSP.Muted=True`,
  `DSP.Volume=0` as `-C` pairs, plus `--harness-port 9411|9412` for the online flow),
  `PPO_GAMES_CATALOG=http://<staging LAN>:18095/catalog.json`,
  `PPO_EMISSARY_RELEASES=run\staging\emissary\releases`, `PPO_PPLUS_RELEASE` (v3.2.1, the kept
  zip's size and sha256, a dead URL: the zip copied into `netplay/pplus/downloads` is used),
  `PPO_PPLUS_VERSIONS_URL` dead, `PPO_BUNDLED_DOLPHIN=run\staging\win\app\resources\dolphin`,
  `PPO_DOLPHIN_PATH=<profile>\netplay\Dolphin.exe`,
  `PPO_PLUGIN_PATH=run\staging\win\app\resources\plugins\PPOnline.rel`,
  `PPO_BRAWLBACK_SERVER=ws://127.0.0.1:39`; Tauri `PPO_BACKEND=rust` (and `PPO_PRETEND_PACKAGED=1`
  for 11b).
- The online flow: `games22c_record.js`, then `games22c_online_start.js` in both; on each game's
  Unranked CSS the harness port picks (stick up 30 frames, A) and presses START
  (`HarnessClient.pad_script`, no window focus); both are matched within seconds.

### Second half (2026-12-14)

The same set-up (Tauri `PPO_BACKEND=rust` on debug port 9361 and harness 9431, Electron on 9362 and
9432, profiles under `E:\brawl-online-testing\tauri-launcher\games22e\`), both installing P+ v3.2.1
from the kept zip first. Rooms are made through the page's own call, `joinRoomInGame(code)`
(`prepareRoomLaunch` then `launchNetplayDolphin({bootGame: true})`; target `create` makes a room, a
code joins it, `unranked` goes to the queue); the games are then driven with the harness port only.

| Flow | Result |
|---|---|
| 1a. Room: Tauri (Red) hosts, Electron (Blue) joins; host leaves with B | same: calls and events (random mod build ids aside), command line (quote and harness port aside), working folder, environment additions (`=C:` only), the Online folder's files (`quick-chat.json`, `room-watch-overlay.json` identical, `user.json` same keys); the rooms list is the same in both pages, and after the host leaves the room passes to Blue in both; games closed by WM_CLOSE, CLOSED exitCode 0 in both |
| 1b. Room: Electron (Blue) hosts, Tauri (Red) joins; both leave | same: command line, working folder, environment; the rooms list the same, the room gone from both after both leave; main.log differs by timing only (below) |
| 1c. Unranked with the accounts swapped (Tauri as Blue, Electron as Red; both launchers quit by WM_CLOSE, signed in again, started again) | same: the play key written in both, matched, played to frame 2330 with 0 desyncs, Electron's game closed first; events, command line, working folder and environment the same |
| 2. `spectate.list` during a match (probe `games22e_spectate_list.js`) | same answers: the running game listed (Blue against Red, unranked) in both; a refused list for an unknown account the same |
| 3. Brawlback against `tools/staging/fake_brawlback.mjs` (probe `games22e_brawlback.js`): connect, `setUp`, rooms, disconnect | same: state sequence signedOut, signingIn, needsDolphin, download, needsCard, card verify, ready, connecting, online, off, signedOut in both; answers the same apart from the player (1 and 2); the rooms list empty in both (the stand-in has none); 1481 files identical, only `state.json`'s card `mtimeMs` differs; main.log the same apart from times; the stand-in logged the same messages for each player |
| 7. Soak: Unranked with harness inputs, three games, the hand-off of `unranked` to the running game | same: the hand-off accepted in both (and "busy" in both while the game was in single-player); game 1 to frame 4509, game 2 to 2776, game 3 to 6101, 0 desyncs in each (0-2 rollbacks); the replay list has the same 3 file names in both (the files' start times differ by ms: each game writes its own); match history has the same two new matches; events the same |

Screenshots (under `E:\brawl-online-testing\tauri-launcher\games22e\results\`): `1a-room\t-1.png`,
`t-joined.png`, `e-joined-w0.png`, `t-after-b.png`, `e-after-host-left-w0.png`; `1b-room\e-host.png`,
`t-joined.png`, `e-left.png`; `1c-swapped\t-match.png`, `e-match.png`; `7-soak\a-*.png`,
`b-9432.png`, `c|d|e|f-*.png`. Probe outputs and both main.logs (`logs\main-tauri.log`,
`logs\main-electron.log`) are beside them.

Not run:
- 4. Project Punch: its release feed is fixed to GitHub's `WispSSBM/ProjectPunch` releases (test
  mode only offers `PPO_PROJECT_PUNCH_TAG`), so it cannot be pointed at a local stand-in.
- 5. `sendBugReport`: the report and logs go to `PPO_ACCOUNTS_URL` (staging here) through
  `accountsManager.sendBugReport`, but the same handler (`main/setup.ts`, `bugReportNetworkText()`
  then `getNetworkDiagnostics`) makes DNS lookups, STUN requests to `stun.l.google.com:19302` and
  `stun.cloudflare.com:3478` and UPnP/NAT-PMP requests to the router, which leave this PC; not sent.
- 6. File > Open: not driven (a native dialog). Covered: Electron's `menu.ts` and Tauri's `menu.rs`
  `Action::OpenReplay` both call `show_open_dialog({openFile})` and then the same
  `open_replay_file`/`playReplayAndShowStats` that 11b ran (the replay plays, same events). Not
  covered: the dialog itself, its cancel, and the menu's error path (the original logs it as an
  unhandled rejection; the second start's path logs "Handling file encountered error").

Differences seen, none the app's:
- The catalog's failure line when the games store does not answer: "TypeError: fetch failed"
  (Electron) against "TimeoutError: The operation was aborted due to timeout" (Tauri) in 1a. A stall
  while connecting gives undici's 10 s connect error, a stall after it the 15 s AbortSignal; this
  PC's loopback stalls at random, so it is not shown to be a port difference (listed below).
- Timing: the cached ISO check logged at another moment (Tauri's install ended before the first
  extraction, so DOWNLOAD_COMPLETE's refresh joined the running one); the update check at launch
  skipped in Tauri in 1b (its 5-minute check had run 11 s before); the built-in P+ card hashed in one
  and not the other when the page's 5-minute games refresh came before or after its Dolphin started
  (hashing is skipped while Dolphin runs), so the card hash in 1c differs (634a8339 and 8a7aead4,
  hashed before and after the game wrote to the card; the build hash 4ca0ebf7 the same); at the third
  soak hand-off Electron logged "The open Dolphin did not answer and stayed open" and Tauri "is in a
  game" (Electron's game had a 334 ms emulation stall over the 4 s answer time; accepted in both).
- The update check's failure: ERR_CONNECTION_TIMED_OUT (Electron, a loopback stall) against
  ERR_CONNECTION_REFUSED (Tauri) on the same dead address.
- No Dolphin log names the GameCube adapter.

How to repeat (scripts kept in `games22e\results\scripts\`):
- `prep.py`: the profiles as above, plus in each `Dolphin.ini` `[Online]` the staging matchmaking
  host and port, `AccountsUrl`, `UseDevServer = False` and `UPnP = False`, which keeps the snapshot
  maker (which gets no extra args) off production; signs in staging's test accounts.
- `start.ps1 -Which t|e`: the environment of the first half with debug ports 9361/9362, harness ports
  9431/9432, `PPO_BRAWLBACK_SERVER=ws://127.0.0.1:18691` and `PPO_BRAWLBACK_TEST_PLAYER=1|2`.
- Brawlback: run `node tools/staging/fake_brawlback.mjs` on port 18691 and copy staging's unchanged
  P+ card (`run/staging/brawlback/sd.raw`, the sha256 `BRAWLBACK_PPLUS_CARD` names) into each
  profile's `netplay/brawlback/sd.raw` first: without it `ensureCard` builds the card from blocks
  fetched from GitHub. `setUp` does nothing signed out, so `connect` first.
- `h.py`: harness shots, presses and a mash that stops when `game-status.json`'s screen is not
  `match` (random B presses otherwise leave the set). A harness takes one client; connect once and
  retry, not with a client that keeps half-open sockets. `shotwin.ps1` (PrintWindow of every window
  of a PID) when a harness is held. `procinfo.py` (command line, working folder and environment from
  the process), `logdiff.py` (masked main.log), `tree.py` (file trees).
- This PC's loopback connections stall or reset at times: every tool retries its connect.

Next step: make `rust` the default backend; then, on a PC where nothing outside may be reached
except through a stand-in, `sendBugReport` with the network diagnostics pointed at local STUN and
UPnP stand-ins, and Project Punch once its feed can be set in test mode.

## Found with real games (22c)

Crates' differences (not edited here):
- **ppo-dolphin-base** `crates/dolphin_base/src/types.rs:145` `PlaybackMark`: the comm file's
  `marks` entries are written `{startFrame, endFrame, position, path}` (the flattened mark, then the
  path); the original writes `{path, startFrame, endFrame, position}`. Seen in `viewSlpReplay` and
  `playHighlights` with marks.
- **ppo-dolphin-base** `crates/dolphin_base/src/types.rs:831-843`: the CLOSED event of a playback or
  render Dolphin reaches the page as `{type, dolphinType, instanceId, exitCode}`; the original's
  (`manager.ts:1181`) is `{type, instanceId, dolphinType, exitCode}` (and it also sets `replaced:
  undefined`, which IPC drops). Seen at the close of highlights, a render and a render's cancel.
- **ppo-dolphin** `crates/dolphin/src/manager/netplay.rs:213-214` against `quit_if_idle.rs:133`: at a
  quit with a game open, "The open Dolphin had no game and closed" can come between "Dolphin exit
  code" and "Dolphin exit signal" (the exit handler clears the instance before its two lines, and
  the quit's check runs on another thread); in the original the two exit lines always come together.
- Both launchers' snapshot maker (a hidden `-b --render` Dolphin 60 s after start, without
  `PPO_DOLPHIN_EXTRA_ARGS`) looks up the production matchmaking name (`mm6.brawlonline.net`) and
  tries NAT-PMP: the original does the same; not a port difference, noted because test profiles reach
  for production there. Staging's addresses and `UPnP = False` under `[Online]` in the base
  `Dolphin.ini` keep it off production (second half).
- Open: **ppo-http**/**ppo-games** catalog fetch when the games store does not answer: Electron
  logged "TypeError: fetch failed", Tauri "TimeoutError: The operation was aborted due to timeout"
  (room flow 1a). ppo-http's undici has a 10 s connect timeout as Node's has; which error comes
  depends on whether the stall is in the connect or after it, and this PC's loopback stalls at
  random. To settle it: a stand-in that accepts and never answers, and one that never accepts, each
  against both launchers.

## Packaging (23)

Windows only. The installer is electron-builder's own NSIS installer, made from the same
`electron-builder.json` and `.erb/scripts/installer.nsh` as the Electron launcher's, around a
prepackaged folder that holds the Tauri program instead of Electron (`electron-builder --prepackaged`,
called from `packaging/win/package.mjs`). Nothing was installed or uninstalled on the PC it was made
on: the proof below is unpacking, comparing, running the folder in place and the update engine
against a local feed.

### What makes a packaged build

- `env.rs` `is_packaged_build()`: `PPO_PACKAGED=1` when the program is compiled (as before, it makes
  `app.isPackaged` true). New: such a build always routes to Rust (`backend()` answers `Rust` whatever
  `PPO_BACKEND` says: the sidecar is not shipped), and finds the page and its bridge in
  `<resources>\dist\renderer` and `<resources>\dist\tauri\bridge.js`, the window icons in
  `<resources>\assets` (util.ts `getAssetPath`). An unpackaged build (and `PPO_PRETEND_PACKAGED=1`)
  uses the checkout's `release\app\dist` and `assets`, and routes to Rust too unless `PPO_BACKEND`
  says `node` or `mixed` (22d).
- Also baked in at build time, as Electron's webpack does: `NODE_ENV=production` (package.mjs sets
  it), no `DEBUG_PROD`, no `START_MINIMIZED`. The version is `tauri.conf.json`'s, which reads
  `release\app\package.json` (CI's stamp-version.sh writes it); `--version` passes `TAURI_CONFIG`.

### How to build (exact commands)

From `launcher\` (PowerShell; `npm run` needs a short PATH on this PC, else call node directly):

```
$env:CARGO_TARGET_DIR = "E:/brawl-online-testing/tauri-launcher/target"   # this PC only
npm run tauri:package:win
#   = node src-tauri/packaging/win/package.mjs --build
#     [--out <dir>] [--dolphin <dir>] [--plugins <dir>] [--version <v>] [--webview2 <file>]
```

`--build` runs, in order: the bridge and the page (`webpack.config.tauri.bridge.ts` and
`webpack.config.renderer.prod.ts` with `--output-path <out>\dist\...`, so the checkout's
`release\app\dist` is not touched), `i18next-auto-keys convert` into `<out>\dist\renderer\i18n`, and
`cargo build --release -p brawl-online-launcher` with `PPO_PACKAGED=1 NODE_ENV=production`. Then the
folder (`<out>\win-unpacked`) and the installer. The output, default `release\build\tauri` (ignored
by git): `Brawl-Online-Setup-<version>.exe`, `latest.yml`, `builder-debug.yml`, `win-unpacked\`,
`dist\`, `cache\MicrosoftEdgeWebview2Setup.exe`. `--folder` / `--installer` do one half each (CI
signs the folder's programs between them). The bundled Dolphin and plugin come from
`release\dolphin` and `release\plugins` as for electron-builder, or `--dolphin`/`--plugins`.

What `package.mjs` does to the folder, step by step:
1. `brawl-online.exe` copied as `Brawl Online.exe`.
2. `resources\`: electron-builder.json's `extraResources` read from the file (LICENSE, NOTICE,
   `assets\icon.png`, `assets\icon.ico`, `dolphin\` without `*.md`, `plugins\PPOnline.rel` and
   `.json`); the page (`dist\renderer`, without `.map`/`.md`) and `dist\tauri\bridge.js`;
   `app-update.yml` (electron-builder's PublishManager writes it after packing, which a prepackaged
   folder skips: same YAML writer, `provider`, `url`, `updaterCacheDirName:
   brawl-online-launcher-updater`, and `publisherName` when signing is configured).
3. The program's resources: tauri-build's version resource, manifest and icon group 32512 are taken
   out; an empty en-US version resource and Electron 34's application manifest (without
   `<dpiAware>`, below) are put in (the `resedit` package); then electron-builder's own `editWindowsResources` (the code
   `signAndEditResources` runs on electron.exe) writes the icon and FileDescription, ProductName,
   LegalCopyright, InternalName, OriginalFilename (empty), CompanyName, FileVersion and
   ProductVersion as for the Electron program.
4. `elevate.exe` is copied by electron-builder itself (its NSIS target does it for the Electron
   framework, also for a prepackaged folder).

The installer: `electron-builder` (programmatic `build`, `prepackaged: <out>\win-unpacked`, target
nsis x64, `publish: "never"`) with electron-builder.json as it is plus: `extraMetadata.version`, no
`afterPack`/`afterSign` (packing hooks), `directories.output`, and `nsis.include` =
`packaging/win/installer.nsh`, which `!include`s `.erb/scripts/installer.nsh` unchanged and adds the
WebView2 step (below). electron-builder writes `latest.yml` itself (same fields as production's:
`version`, `files[url, sha512]`, `path`, `sha512`, `releaseDate`; no `size`, no blockmap:
`nsis.differentialPackage` is false, as for the Electron build).

### WebView2

Before anything is installed or removed (NSIS `preInit`, the outer installer only), the runtime's
`pv` is read as Microsoft documents (`HKLM` and `HKCU` `Software\Microsoft\EdgeUpdate\Clients\
{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}`, 32-bit view). If there is none, Microsoft's Evergreen
bootstrapper, **carried in the installer** (~2 MB), is run: `/install` with its own progress window
in a wizard install, `/silent /install` in a silent one (an update, under the "Updating Brawl
Online..." banner the update shows anyway). Carried, not downloaded by the installer: the bootstrapper
downloads the runtime itself, so the internet is needed either way, and carrying it needs no NSIS
download plugin and always starts the same Microsoft-signed file (package.mjs downloads it once from
`https://go.microsoft.com/fwlink/p/?LinkId=2124703` and refuses it unless Windows says its signature
is valid and from Microsoft Corporation). Without admin rights the bootstrapper installs the runtime
for the current user.

If the runtime is still missing afterwards (offline, a policy, a failed bootstrapper), the installer
writes "the WebView2 runtime is missing and its installer (exit code N) did not install it: stopped"
to `%TEMP%\Brawl Online update.log`, shows a message box (answered OK in silent mode), exits with
error level 2 and changes nothing: an Electron launcher updating itself comes back on its old version
(and copies that log into main.log, app_updater.ts); a fresh install installs nothing. The line found
or installed ("the WebView2 runtime 1xx is installed" / "...was missing: installed ...") is written to
the update's log after the files are unpacked (`customFiles_x64`). The message box's text is the
port's own: the owner should word it. If the runtime disappears later, the launcher cannot make its
window: `window.rs` logs "The main window did not open" to stderr only and exits with code 1, so the
player sees nothing (an error box there would be the app's own addition: open decision).

Not tested here: this PC has the runtime, and nothing may be installed on it. The script path that
finds the runtime was not run either (no installer was run).

### The package against the Electron build

Compared with the released 0.2.48 Electron installer (`%LOCALAPPDATA%\brawl-online-launcher-updater\
installer.exe`, copied read-only), both unpacked with 7-Zip 15.05 (the last version that writes
`[NSIS].nsi`; `7z x -tNsis`), the installed folder from `$PLUGINSDIR\app-64.7z`, the uninstaller
from `$R0`. The Tauri package was made with that release's own Dolphin and plugin
(`--dolphin`/`--plugins`) and `--version 0.2.49`.

| | Electron 0.2.48 | Tauri 0.2.49 (unsigned) |
|---|---|---|
| installer | 105,236,336 bytes | 43,042,030 bytes |
| installed folder | 3,805 files, 398,732,853 bytes | 3,145 files, 159,515,140 bytes |

- Identical files: 2,819 (88.5 MB: LICENSE, NOTICE, assets, the whole bundled Dolphin, the plugin).
- Different: `Brawl Online.exe` (the program; 190.7 MB against 64.9 MB), `resources\app-update.yml`
  (no `publisherName` in an unsigned build), `resources\elevate.exe` (the same file unsigned: the
  release's is signed).
- Gone: Chromium's and Electron's files (`chrome_100_percent.pak`, `chrome_200_percent.pak`,
  `d3dcompiler_47.dll`, `ffmpeg.dll`, `icudtl.dat`, `libEGL.dll`, `libGLESv2.dll`,
  `LICENSE.electron.txt`, `LICENSES.chromium.html`, `locales\` (55 files), `resources.pak`,
  `snapshot_blob.bin`, `v8_context_snapshot.bin`, `vk_swiftshader.dll`, `vk_swiftshader_icd.json`,
  `vulkan-1.dll`), `resources\app.asar` and `resources\app.asar.unpacked\` (912 files).
- New: `resources\dist\renderer\` (322 files, the page) and `resources\dist\tauri\bridge.js`. No
  WebView2Loader.dll (linked in). The web view's profile is under userData (`webview\`), not here.
- `Brawl Online.exe`'s resources: the same icon group 1 and seven icons (same sizes), the same
  version strings and fixed info (version aside), en-US, as Electron's. Left out: Electron's own
  `SquirrelAwareVersion` string, `INTEGRITY/ELECTRONASAR` and Electron's string and cursor tables.
  The order of the version strings differs (electron-builder's tool appends the ones it sets). The
  manifest is Electron's but for `<dpiAware>true/pm</dpiAware>`: tao (Tauri's windowing) sets its
  own DPI awareness at start, which a manifest setting would override, so the program keeps what it
  ran with during the port. Not compared on a second screen with another scale factor.
- The installer's `[NSIS].nsi` (7,807 lines against 7,572) and the uninstaller's: with the version,
  label, function and variable numbers made the same, the uninstaller's script is **identical**, and
  the installer's differs only by the WebView2 step in `.onInit` (one variable, the registry reads,
  the bootstrapper, its log and message lines) and its log line in the install section, plus the
  sizes (`AddSize` 102905 against 40316 KB, `SectionSetSize`, the length of one `WriteRegBin`). So the same: the uninstall key
  (`Software\Microsoft\Windows\CurrentVersion\Uninstall\0001c8fc-61b6-580f-8a5e-931bc8a44cf5`,
  electron-builder's GUID from the appId, and `Software\0001c8fc-...` with InstallLocation,
  KeepShortcuts, ShortcutName) and its values (DisplayName "Brawl Online <version>", DisplayVersion,
  DisplayIcon `<exe>,0`, Publisher, Comments, UninstallString, QuietUninstallString, NoModify,
  NoRepair, EstimatedSize), per-user by default with the all-users choice (oneClick false,
  allowElevation), the install folder (`%LOCALAPPDATA%\Programs\Brawl Online`), the `.brep`
  association (`brep`, "Brawl Online replay", "Open with Brawl Online", `"<exe>" "%1"`), the
  shortcuts (`$DESKTOP` and `$SMPROGRAMS\Brawl Online.lnk`, target and working folder the install
  folder, AppUserModelID `net.brawlonline.launcher`, no link tracking), the switches (`--updated`,
  `/S`, `--force-run`, `--keep-shortcuts`, `/NODESKTOPSHORTCUT`, `/NOSTARTMENUSHORTCUT`,
  `--delete-app-data`, `/D=`), installer.nsh's update behaviour (`BRAWL_ONLINE_UPDATE_DIR`, the
  player's files kept, closing the launcher, the update log), and the uninstaller (leaves the
  profile unless the player answers Yes; an update's never deletes it). `brawlonline:` links are not
  the installer's in either build: the launcher registers them when it runs (ppo-platform's
  url-scheme, as `setAsDefaultProtocolClient`; not run here: test mode does not register).
- The installers' own version resources: the same strings but for the version.
- Signatures: here nothing is signed (`NotSigned`: installer, uninstaller, program, elevate.exe);
  the release's installer is signed `CN=Sarah Ohlin`.

### The packaged program run in place

`out\win-unpacked\Brawl Online.exe` started from its folder (no install) with `PPO_TEST_MODE=1`, a
new `PPO_USER_DATA_DIR` under package23 (test mode's userData; the legacy profile move is skipped
with it), `PPO_BACKEND=node` (to see it ignored), every server at the closed port 39, port 9363 for
the page's debugging. Twice (the first build and the final one): the process's children were only
`msedgewebview2.exe`, no Electron and no Node; the page was `app://launcher/index.html#/landing`
(screenshot: the setup page); main.log was written by the program itself (no sidecar), with the
packaged paths: "Running migrations in <folder>\resources\app.asar\dist\migrations" (the original's
packaged line), "The bundled Dolphin (<folder>\resources\dolphin) is 0.2.48, not the launcher's"
(expected: the 0.2.48 release's Dolphin with a 0.2.49 program; CI stamps both), "Not registering
brawlonline:// links (unpackaged or test mode)". The page's corner said v0.1.0: the page's version
comes from its own build (`release\app\package.json`, not stamped here). Closed with `taskkill /PID`
(WM_CLOSE): it quit normally ("Worker pool terminated"), and none of its children was left.

### The update engine against the feed

`tests/package_update_feed.rs` (ignored by default; how to run it is in its header): a raw server on
127.0.0.1 serves `latest.yml` and the installer as `.../updates/launcher/`; the ported engine runs as
a packaged launcher of 0.2.48 (the Electron launcher's version) with autoDownload. It stays on TCP
(the engine's requests are Electron's `net`, which has no `socketPath`); as connections of the PC it
was made on to itself stop getting through for minutes at a time, it runs whole again (its scratch
folders emptied) only when `ppo_common::testing::loopback`'s watcher saw a connection not get through
while it ran, at most 3 times, printed (since 2026-12-14; compiled, not run since, as it needs a
package). Result:
- With the package's `app-update.yml` (unsigned: no publisherName): update-available 0.2.49, the
  installer downloaded into `<cache>\brawl-online-launcher-updater\pending\` with
  `update-info.json`, its SHA-512 checked as it came in, byte for byte the served file; the
  signature check is skipped (electron-updater skips it without a publisherName).
- With the installed Electron launcher's `app-update.yml` (`publisherName: [Sarah Ohlin]`): the
  download is refused as electron-updater refuses it: `ERR_UPDATER_INVALID_SIGNATURE`, "New version
  0.2.49 is not signed by the application owner: publisherNames: Sarah Ohlin, raw info:
  {"Status":2,...is not digitally signed...}", and the file is removed from pending. **So every
  installed (signed) launcher refuses an unsigned Tauri installer**: CI must sign it with the same
  certificate (subject CN exactly "Sarah Ohlin").
- Run with this PC's very long PATH, cmd.exe found neither `chcp` nor `powershell.exe` and the engine
  skipped the signature check ("as electron-updater does") and accepted the file: the same as electron-updater on such a PC (not a
  packaging matter; noted for bug reports). With PowerShell 7's PSModulePath inherited, Windows
  PowerShell cannot load Get-AuthenticodeSignature (the engine clears it, `set "PSModulePath="`).
- The install step was not run.

### What CI must do (a draft; `.github/workflows` is not edited)

The Windows job as today up to "Rank badges", then, in place of "Package (NSIS)":

```yaml
      - uses: dtolnay/rust-toolchain@stable
      - name: Package (Tauri, NSIS)
        working-directory: launcher
        shell: bash
        env:
          PPO_PLUGIN_PATH: ${{ runner.temp }}/plugin/PPOnline.rel
          AZURE_TENANT_ID: ${{ secrets.AZURE_TENANT_ID }}
          AZURE_CLIENT_ID: ${{ secrets.AZURE_CLIENT_ID }}
          AZURE_CLIENT_SECRET: ${{ secrets.AZURE_CLIENT_SECRET }}
        run: |
          npm run stage:plugin
          # the same WIN_SIGN_* checks as today's step, then:
          node src-tauri/packaging/win/package.mjs --build --folder
      - name: Sign the package's programs
        if: ${{ vars.WIN_SIGN_ACCOUNT != '' }}
        shell: pwsh
        run: |
          # What electron-builder signs in an Electron folder and does not in a prepackaged one:
          # Brawl Online.exe and every .exe under resources (Dolphin.exe, DolphinTool.exe; elevate.exe
          # is signed by electron-builder in the next step). The same Artifact Signing account and
          # profile, through the TrustedSigning module electron-builder uses.
          Install-Module -Name TrustedSigning -Force -Scope CurrentUser
          $files = @(Get-ChildItem "launcher\release\build\tauri\win-unpacked" -Recurse -File -Filter *.exe |
            Where-Object Name -ne "elevate.exe" | ForEach-Object FullName)
          Invoke-TrustedSigning -Endpoint $env:WIN_SIGN_ENDPOINT -CodeSigningAccountName $env:WIN_SIGN_ACCOUNT `
            -CertificateProfileName $env:WIN_SIGN_PROFILE -Files ($files -join ",") -FileDigest SHA256 `
            -TimestampRfc3161 http://timestamp.acs.microsoft.com -TimestampDigest SHA256
      - name: Installer (Tauri)
        working-directory: launcher
        shell: bash
        run: node src-tauri/packaging/win/package.mjs --installer   # signs elevate.exe, the uninstaller, the installer
      - name: Check the package
        working-directory: launcher/release/build/tauri
        run: |  # as today, with win-unpacked here; then latest.yml and the .exe to $RUNNER_TEMP/out-win
```

and "Check the signatures" over `release\build\tauri` (every .exe valid, CN exactly
`WIN_SIGN_PUBLISHER`). `package.mjs` reads `WIN_SIGN_ACCOUNT`, `WIN_SIGN_ENDPOINT`,
`WIN_SIGN_PROFILE`, `WIN_SIGN_PUBLISHER` itself (electron-builder's `azureSignOptions`, and
`publisherName` in app-update.yml). `.github/scripts/check-package.sh win-unpacked` expects
Electron's files; it needs a Tauri variant (the program, `resources\dist\renderer\index.html`,
`dist\tauri\bridge.js`, `app-update.yml`, `elevate.exe`, the Dolphin). Publishing is unchanged:
`latest.yml` and `Brawl-Online-Setup-<version>.exe` to the same feed. The Rust toolchain on the
runner (MSVC, as the Dolphin build has) and a Cargo cache are new. The `--folder` step's
`NODE_OPTIONS=--max-old-space-size=8192` is already in the job.

### To test on another machine before a release (none of it was done)

1. A real install of the Tauri installer by hand over an existing Electron install (same folder,
   shortcuts kept, the `.brep` association and `brawlonline:` links working, the profile carried
   over: login, settings, page storage, replays; the player's own files in the install folder kept).
2. The Electron launcher updating itself into the Tauri build through a staging feed (signed with
   the real certificate, or an Electron launcher whose app-update.yml has no publisherName):
   `--updated --force-run` from "Restart to update" and `--updated /S` on quit, the banner, the new
   launcher starting, `%TEMP%\Brawl Online update.log`; then the Tauri launcher updating itself to a
   later Tauri build the same way.
3. Uninstall from Settings > Apps: files, shortcuts, keys removed; the profile kept on No and removed
   on Yes.
4. A Windows 10 without the WebView2 runtime: online (the bootstrapper's window, then the launcher)
   and offline (the message, nothing installed; as an update: the old launcher back with the log
   line). A per-machine ("all users") install, where the bootstrapper runs unelevated (per user).
5. Large-scale display and a second screen with another scale factor (the manifest difference above).

### macOS and Linux

**macOS** (2026-12-15, `packaging/mac/`, README.md there): `package.mjs` (CI: `package.sh <out>
arm64`) makes `Brawl Online.app` with the Electron package's Info.plist keys (bundle id, the
`brawlonline` scheme, the `.brep` document types, icns, ATS, category, macOS 11), Resources laid out
where `ppo-platform` looks, `Dolphin.app` keeping its own signature, `app-update.yml`, a stand-in for
Squirrel.Mac's ShipIt relaunch; signs it inside out (hardened runtime, timestamp, entitlements; ad-hoc
without an identity), notarizes as today's script, and has electron-builder (as a tool only:
`--prepackaged`) make the DMG, the zip and `latest-mac.yml` with today's names and format. Updates:
the installed Electron launcher installs the Tauri zip through Squirrel.Mac and restarts into it; the
Tauri launcher installs its own updates (`crates/main/src/update_engine/mac.rs`). Both were run on the
Mac with Developer ID test builds and a local feed (README.md, "Checked"). Not done: a notarized
build (CI does it), the web view and window parts listed in UNIX_BUILD.md.
**Linux**: the original ships an AppImage per arch (x64 on GitHub's runners, arm64 on its own,
`latest-linux.yml` / `latest-linux-arm64.yml`, the Steam wrapper of `afterPack`) and the ported
engine updates it (`APPIMAGE`, `mv -f`). Missing for Tauri: any Linux build of the app (WebKitGTK,
never compiled), an AppImage with the same name and desktop entry (`StartupWMClass`, the scheme and
MIME type), `resources` beside the program inside the AppImage, the Steam wrapper, and the feed files.

### Next step

Run the five checks above on another Windows PC (a VM with Windows 10 without WebView2 for 4); then
the CI job (a branch of client.yml with the draft above, publishing to staging's feed only). Owner's
choices: the WebView2 message's wording, an error box when the window cannot be made, whether the
Tauri build should declare per-monitor v1 as Electron does.

## Closing (22d)

### 1. Rust is the default backend

`env.rs` `backend()`: `PPO_BACKEND` unset (or any value but `node` and `mixed`) is `Rust`, in an
unpackaged build too; a packaged build is `Rust` whatever it says (unchanged). `node` and `mixed` still
start the sidecar, as comparison tools: `node` sends it everything it has; `mixed` now means the
sidecar's modules (this process sets none up, as before) with the channels the app registers itself
(the window's, `takeBrawlLinks`, electron-log's) answered here: in practice `node` with those few
channels moved. `sidecar.rs` and `src/tauri/sidecar` are still in the tree (the owner deletes them).
`package.json`'s `tauri:start` sets no backend, so it now runs on Rust. A unit test
(`env::tests::rust_is_the_default_backend`) holds the table.

Checked (debug build, scratch profile with every server at the closed port 39, no `PPO_BACKEND` in
the environment): the launcher's children were `msedgewebview2.exe` (six) and the debug build's
`conhost.exe`, no `electron.exe` or Node; the page was `app://launcher/index.html#/landing` with the
setup page; main.log was written by this process (the modules' lines, then at WM_CLOSE "App quitting,
terminating worker pool..." to "Worker pool terminated"); every child ended with it. The same with
`PPO_BACKEND=node`: three `electron.exe` under it (the sidecar), all ended at its close.

### 2. electron-log's `ipc` transport

`main.rs`: when `prepared.log_ipc` (unpackaged and not development, as main.ts and electron-log's
`isDev` have it), `Log::set_ipc` gets a sender that hands each message to every page window on
`__ELECTRON_LOG_IPC__` (`Host::deliver`, which logs nothing to main.log). What the page does with it
in the Electron launcher, found by comparing: the main process's every line reaches the page
**twice** and each arrival is printed on the page's console **twice**, so each line shows four times.
Electron 34's page runs electron-log's preload twice (once as the session preload `log.initialize()`
registers, once because the launcher's preload imports `electron-log`, whose `index.js` requires
`electron-log-preload` in a renderer and runs its `initialize`; the second `exposeInMainWorld` throws
and is ignored), and the preload's own electron-log renderer logger listens to the page's messages as
the page's does. The bridge now does the same: `src/tauri/bridge/electron_log_preload.ts` (the
preload, run by `index.ts` and again by `electron_log.ts`), and `electron_log.ts` gives the preload
electron-log's real renderer logger. A line logged before the page exists reaches no page in either.
app_scheme's "Moving N localStorage entries from file://" is now logged when the page takes the
entries (`legacy_storage::take`), where Electron's hidden window's read ends while the page loads: its
place in main.log is the same (after the URL scheme line, before the page's first line) and the page
prints it twice, as Electron's does.

Checked with `tools/parity/probes/log_ipc.js` (new: a module's own lines from a replays search, then
messages of every level, deep data, no scope, own fields and the page's own message, each time the
arrivals in 1.5 s: keys, level, scope, data, variables, the date's type): **same**. And the page
consoles (`parity.mjs console`, times and request numbers masked): the probe's 44 printed lines
identical; at start the same lines the same number of times, except the update check's
ERR_CONNECTION_TIMED_OUT in Electron (this PC's loopback stall; ERR_CONNECTION_REFUSED in Tauri),
the Electron errors' stack lines (no JavaScript stack in Rust, known) and the debug line below.
`parity.mjs probe` replaces `switch22b` in a probe by `PARITY_SCRATCH` when set.

### The extra log line at a first start on an Electron profile (open decision 15)

Made a debug-level line. main.log is written at info (test mode, development) or warn (an installed
launcher), so it is never in main.log, which is now the Electron launcher's line for line at that
start too. The conservative choice: nothing a player or a bug report can see changes (an installed
launcher has the `ipc` transport off and nobody reads its stdout), and the line still says on the
console of a run from the checkout that the move happened, so the owner's decision (keep it, or
drop it) stays a one-line change. What remains: in a run from the checkout the page's console and
stdout show this debug line (twice on the page) at the first start on a profile; Electron has none.

### 3. The listed differences

What changed, and how each was compared with the Electron launcher (debug build, scratch profiles,
every server at the closed port 39):

- **A menu key the page stops.** Chromium hands Electron's window only a key the page did not
  `preventDefault` (root_view.cc `HandleKeyEvent`): Alt alone shows the menu bar, Alt with a menu's
  letter opens it, an accelerator runs its item. The bridge (`src/tauri/bridge/like_electron.ts`
  `menuKeysAfterThePage`) now tells the window (`ppo:menuKey`, `menu.rs` `PageKey`,
  `window.rs` `menu_key`) of each such key after the page's listeners, and `Chrome::key` leaves them
  to it in the launcher's page (electron-debug's F12, Ctrl+Shift+I and F5 still before the page; a
  page without the bridge as before). `tools/parity/input.mjs` has seven new steps, "... prevented",
  where the page prevents every keydown: F11, Ctrl+O, Ctrl+=, Ctrl+R, F5, F12, Alt+F are **same**
  (nothing happens but the zoom keys, which interface_zoom takes before the page in both), and F11,
  Ctrl+O, Alt, Alt+Alt, Alt+V, Alt+X, F10 and "Alt, Right, Down, Esc, Esc" without it **same** apart
  from the bar's look (difference 1).
- **Permission states.** The bridge answers `permissions.query` "granted", `Notification.permission`
  "granted", `storage.persisted()` and `persist()` true (`permissionsGranted`); WebView2 cannot store
  a state for app://. `webview.js`: same.
- **`outerWidth`/`outerHeight`** and `screenX/Y`, `screenLeft/Top`: the window's own bounds in
  DIPs (`ppo:windowRect`, sent at each move, resize and scale change; the work area when maximized).
  `webview.js` same; maximized, restored, minimized and full screen compared by hand: same.
- **`Response.type`** of a game asset's `fetch`: "basic" (`gameAssetFetchBasic`). `game_asset.js`:
  same.
- **Names**: `__PPO_IPC__` replaced by a hidden field of `__TAURI_INTERNALS__`; Edge's
  `chrome.loadTimes`, `csi`, `app` deleted. What is left cannot go (difference 2). `webview.js`: only
  `globals.shell` and `chrome`'s one key differ.
- **The window at first paint** (`ppo:firstPaint`, `window.rs` `first_paint`; at most 5 s after the
  load, with a warning). Measured: difference 4.
- **Downloads**: `webview_windows.rs` `save_downloads` and `host/save_dialog.rs`
  `show_download_dialog`; a blob download from each page: dialog title, owner, place and the
  cancelled result the same (difference 6).
- **Quit listeners.** Ten quits of the Electron launcher on scratch profiles with replays (closed
  after 0, 5 and 20 s): every one logged "App quitting", "Terminating worker pool..." and "Worker pool
  terminated", 1 ms to 2.8 s apart (one run had a 12 s stall line between). With a window open,
  Electron's `quit` is emitted and its message loop quits only when idle, so the pool's
  asynchronous end is logged; the earlier missing line was the sidecar (no window: the loop ends at
  once). When the pool has already ended itself (5 minutes idle) both log only "App quitting". This
  launcher always waits: the same as every run seen. Not a difference any more.
- **The other items**: written up in "Differences that remain" (failed web page window kept closed
  on purpose; PNG bytes, GPU lines, hand-over codes cannot go; sidecar-only items now only with
  `PPO_BACKEND=node|mixed`; macOS/Linux and development items unchanged).

`cargo test -p brawl-online-launcher`: 86 pass, 2 ignored; 1 ignored in `package_update_feed`.

### 4. The second start

What the original's second start waits for: main.ts:137 takes the lock (`requestSingleInstanceLock`,
packaged only), and when it is refused calls `app.quit()` at line 139, before any listener, and runs
on: `installModules` (its lines), the start lines ("Test mode: ..."), and whatever those started.
Chromium's hand-over has already returned, after the first launcher ran its `second-instance`
listener ("Second instance detected..." and the command line in main.log). The quit, asked before the
app was ready, ends the process only once Chromium is ready and `ready` has been emitted
(Browser::Shutdown, RunQuitClosure posted as a task): 2.3 to 3.0 s.

Ten second starts of the original, packaged-like (an Electron copy named `Brawl Online.exe`,
`resources\app` a junction to `release\app`, `PPO_TEST_MODE=1`, scratch profile, every server at
port 39), against a first launcher on the same profile: **the same 15 main.log lines every time**, in
the same order: the first launcher's "Second instance detected..." and the command line (5 lines),
then Accounts API, Replay indexing pool manager created, Using database at, Current database user
version is 2, Applying SQLite PRAGMA settings, Other Games: 0 game(s), Brawlback's server (warn),
Test mode, Game asset cache, EmissaryRecomp releases (warn). Never "Enabled WAL journal mode" or
anything after it (kysely's SQLite worker does not answer before the process ends), never the
migrations. Lifetime 2326 to 2986 ms, exit code 0.

This launcher, ten second starts before the change below: 15 to 21 lines, varying: the first
launcher's lines came after the second's first line in 4 of 10 runs; then the same lines as Electron
up to Test mode but with Other Games before Current database user version (the database is set up on
another thread); then "Enabled WAL journal mode" and on to "Successfully ran migrations" in most runs
(cut short anywhere when the process ended first); never Game asset cache in main.log (on stdout, the
process ends before the file has it); never the EmissaryRecomp line (the store is made on its first
use). Lifetime 140 to 800 ms.

Changed (app): the hand-over now returns to the later start once the first launcher has handled its
command line (`single_instance.rs` `serve` answers after `on_second_instance`, `main.rs` waits up to
2 s for `life.rs` to have run `links::second_instance`), as Chromium's does. Ten runs after it: the
first launcher's lines come first every time. The rest still varies as above (13 to 21 lines,
lifetime 145 ms to 2.1 s).

What the original's second start waits for, found with a probe (an app folder whose `main` hooks
`worker_threads.Worker`, the file calls of `fs/promises`, and `app`'s events, then loads the
launcher's `main.js`; three second starts): after `ready`, Electron's run loop is given its
QuitWhenIdleClosure (the quit was asked before ready), so the process ends at the first moment the
loop has nothing to run. By then the modules' `whenReady` waits have gone on: the game asset cache's
line, and the games' card migration (`lstat` of the games folder, `readdir` of the netplay folder,
then `this.emissary?.()`, whose first call makes the EmissaryRecomp store and logs where its releases
come from: that line is logged at the store's first use, in setup.ts's `emissary()`, not at setup).
Not the database: `createDatabase`'s first statement waits for kysely-generic-sqlite's driver, which
starts with `import('kysely')` (kysely's ES module build, 211 files read through the loop) and only
then makes kysely-sqlite-worker's thread. In each probed second start the 211 reads had begun and one
had answered when the process ended; no worker was ever made. So "Applying SQLite PRAGMA settings"
is the last database line, and the database file is not opened by a worker.

Changed (2026-12-14):
- `ppo-database` (`start.rs`): `create_database` lets a caller that asked (`expect_create`) go on
  once it has done what the original did before its first `await` (Using database at, the version,
  Applying..., or Backing up...); after that the backup's file calls wait at `MAIN_LOOP` and the
  driver's start (the connection, every statement) at `DRIVER`. The app holds both from its start
  (main.rs, before the modules), waits for the database's first steps around `setupReplaysIpc`
  (install_modules.rs: its lines now come before "Other Games", where they were in the Rust
  second start's runs only by chance), and releases both at `ready` in a first start (so there too
  the PRAGMA and migration lines come after `ready`, as in Electron's first start). A second start
  releases `MAIN_LOOP` at `ready` and never `DRIVER`.
- The second start's end (`life::end_when_idle`): no longer `ready` plus one yield, but the first
  moment the async runtime has nothing to run: every worker waiting (`worker_park_unpark_count`
  odd) with nothing run between four looks 5 ms apart (10 s at most); then `Log::end` (ppo-platform:
  every line begun is written to the console and the file, none begun after) and exit 0. So the
  game asset cache's line reaches main.log, and the card migration reaches the EmissaryRecomp store.
  `ppo-emissary` needed no change: it already logs the line at the store's first use, as setup.ts.
- electron-log's preload file: Electron writes `<userData>/electron-log-preload.js` at `ready` in
  every start (log.initialize()); the Tauri launcher never did. ppo-platform `log::preload` has its
  959 bytes; `life::write_log_preload` writes it at `ready` (first start with the Rust backend,
  and the second start).
- `links.rs`: a file from a second start logs "Handling file..." and its path before the hand-over
  returns (they come before `handleOpenFileAsync`'s first `await`); they came after the later
  start's first line before.

Checked (debug build, `PPO_PRETEND_PACKAGED=1`; the Electron reference packaged-like as above;
scratch profiles under `E:\brawl-online-testing\tauri-launcher\second`, replay folder in the
scratch, every server at port 39, `PPO_EMISSARY_RELEASES` a missing folder): ten second starts with
`brawlonline://watch?stream=0123456789ab` in each launcher. Electron: the same 17 text lines
(13 log entries; the command line is 5 lines) in all ten: Second instance detected..., the command
line, Link:, Accounts API, Replay indexing pool manager created, Using database at, Current database
user version is 2, Applying SQLite PRAGMA settings, Other Games: 0 game(s), Brawlback's server
(warn), Test mode, Game asset cache, EmissaryRecomp releases come from (warn); in one run the first
launcher's own EmissaryRecomp auto-update line (60 s after its start) fell among them. Tauri after
the change: the same lines in the same order in all ten (one run with the same auto-update line of
its first launcher); before it, 14 to 23 lines in five different orders. Exit code 0 in all. Lifetime
Electron 2.6 to 4.7 s, Tauri 0.26 to 2.0 s (no delay was added: open question). Three second starts
with a replay path (an existing `.brep` that is no replay; no Dolphin in the profile): the same lines
as sets in both (the first launcher's "Handling file...", the path, the bundled Dolphin's error,
"Handling file encountered error" among the later start's lines, in an order that depends on the
two processes' timing in both; the Rust error lines without the JavaScript stack).

Files a second start leaves in the profile (trees listed before the ten second starts and after):
- both: main.log appended; the `logs` folder's time;
- both now: `electron-log-preload.js` written again (same bytes: MD5 fbae3c73...);
- Electron only: Chromium's `Preferences` (57 bytes, the same size) written again by the second
  process's Chromium, which shares the profile folder as its `sessionData`. The Tauri second start
  makes no web view, and the Tauri launcher's own web view profile is `webview/`: not matched;
- neither: the database files (no connection opens them), the netplay folder, Settings.
What the first launcher does with it: the same lines (above); a link is queued for the page
(`takeBrawlLinks`, compared in 22c, not again here).

Still different: the lifetime; Chromium's `Preferences`; the order of the first launcher's lines
against the later start's when both log at once (timing in both); and, on the first start (seen
here, not changed): the migrations folder's name in "Running migrations in" for a build that only
pretends to be packaged (`resources\app.asar\dist\migrations`, Electron's copy here
`resources\app\dist\migrations`), and after the first launcher's close two WebView2 processes
of the Tauri launcher were still there 3 s later in two of five runs (stopped by their PIDs;
since section 7 the launcher's process ends after them).

### 5. The final comparison, default backend (2026-12-14)

Debug build, no `PPO_BACKEND` (the Tauri launcher's children: `msedgewebview2.exe` and the debug
build's `conhost.exe` only), the Electron launcher from `release/app`, fresh scratch profiles under
`E:\brawl-online-testing\tauri-launcher\close22d` (userData checked before each first start), every
server at the closed port 39 (accounts, website, updates, catalog, P+ release and versions,
Brawlback, matchmaking), EmissaryRecomp releases from a missing folder, `PARITY_SCRATCH=close22d`.

| Probe | Result |
|---|---|
| bridge.js | same |
| webview.js | different only in `globals.shell` (Tauri's `__TAURI_INTERNALS__`, `__TAURI_EVENT_PLUGIN_INTERNALS__`, `ipc`, `isTauri`) and `chrome` (`webview`): difference 2 |
| settings.js | same |
| accounts_signed_out.js | same |
| replays.js | same |
| dolphin.js | same |
| mods.js | same |
| games.js | same (one run before had Project Punch's latest release null in Tauri: GitHub's answer did not come; the next run same) |
| main.js | same |
| log_ipc.js | same |
| game_asset.js | same |
| shot landing | 1655 of 898704 pixels differ, at most by 6 of 255, none by more than 8 |
| shot main/play | 29742 differ, at most by 3, none by more than 8 |
| shot main/replays | 1817 differ, at most by 6, none by more than 8 |

Found on the way: Chromium throttles the timers of a page whose window is covered (both launchers
open at the same place, the other in front) after some minutes, and then log_ipc.js and
game_asset.js time out in the covered one; the two windows were placed side by side for every
probe but webview.js (which compares the windows' places). Also: `chrome.app` was back in some
starts after the bridge deleted it (Edge adds it once the document exists); the bridge deletes it
again at DOMContentLoaded and load (four starts checked: `chrome` has `webview` only).

### 6. Real flows end to end, default backend (2026-12-15)

Debug build of 73c7192ca against the Electron launcher, scratch profiles, local staging (results
in `E:\brawl-online-testing\tauri-launcher\final\results\results.md`). The same: the 22b probes
(settings' `notAnArray` included), signed-in social, global chat read, sign-in and sign-out through
the page, P+ install from the kept zip (3163 of 3186 profile files identical, the rest per-run),
settings that write Dolphin.ini, play offline, Unranked to game set Tauri against Electron and
Tauri against Tauri (0 desyncs), the Spectate list, a replay listed and played (the CLOSED event's
keys now in order), quit with a game open, the update check's requests to a stand-in feed, and
`brawlonline://` links into a running launcher. New differences: (1) `check_for_updates_and_notify`
drops the download's error (`crates/main/src/update_engine/mod.rs` about line 1055), so Electron's
`Unhandled rejection Error: ...` line is never logged, though crates/main/PORT_NOTES.md says it is
kept; (2) a refused connection to 127.0.0.1 fails after about 2 s in Rust, after a few ms in Node
(libuv's loopback fast fail), so every fetch to a closed local port is 2 s slower; (3) the ISO
check of a folder logs `EISDIR ... open '<folder>'` where Node says `... read`; (4) the `(ipc)` line
of a rejection with a plain object says `[object Object]` where electron-log prints the object;
(5) a second start on a profile with an ISO and a Dolphin logs more lines (a cached ISO check,
"Bundled Dolphin ...: unchanged") before it ends; (6) the WebView2 network service connects to
Microsoft (150.171.27.11/28.11:443) at start. After close the WebView2 processes outlive the
launcher in 11 of 12 closes, usually by 0.1-0.6 s, three times by 1.9-4.4 s, never left after
60 s; Electron's children end with its main process every time. (1), (3) and (4) were fixed in
the crates (fd7c0f934, acae12b95, bf8ce2636); (2) is the http crate's; (5), (6) and the WebView2
processes after close: section 7.

### 7. Second start, close, WebView2's connections (2026-12-15, fix7b)

Release build of this branch copied to the scratch, `PPO_PRETEND_PACKAGED=1`; the Electron reference
packaged-like (section 4); scratch profiles under `E:\brawl-online-testing\tauri-launcher\fix7b`
(replay folder inside, every server at the closed port 39 or 127.0.0.1:18080, P+ release at port 39);
results in `fix7b\results`.

**A second start on a profile with an ISO and a Dolphin.** Two kinds of profile, ten second starts
each against a first launcher on the same profile: "full" (ISO, P+ installed, the bundled Dolphin)
and "neither" (no ISO, `PPO_BUNDLED_DOLPHIN` a missing folder). What Electron's second start never
reaches, because Node handed it to libuv's thread pool and the process ends at the first idle moment
after `ready` before the answer (section 4): the ISO check's cached result (`check_iso.ts`: the
cache file's `readFile`; logged 2 of 10 times, only in a profile whose first launcher had not yet
settled), the mods manager's run of DolphinTool and the bundled Dolphin's check ("Bundled Dolphin
...: unchanged", never), and electron-settings' asynchronous `set` (the codes saved by the mods'
`buildCodes`: Electron's second start never writes Settings). The Rust modules run those on the
async runtime's threads and finished them, so this launcher logged the ISO check and "Bundled Dolphin
...: unchanged" 10 of 10, P+'s registration and hashing lines, and saved the codes to Settings.
Changed: `install_modules::Start` (main.rs gives `Second` when the lock was refused); a second start's
settings store passes reads and synchronous writes through and never ends `set`, its mods setup never
ends `bundled_dolphin_ready`, and its ISO check never ends. Measured after: "full", Electron the same
12 own lines in 10 of 10 (... Brawlback's server, Test mode, Game asset cache, EmissaryRecomp
releases), Tauri the same 12 in the same order 10 of 10; main.log chunks the same in 9 of 10, the
tenth had the first Tauri launcher's 30 s "Online plugin ... unchanged" line inside the window.
"neither": Electron's own spread, the EmissaryRecomp line in 8 of 10 (the process ended first in two);
Tauri 10 of 10 the common case; main.log chunks the same in 8 of 10 (the differences: Electron's
missing EmissaryRecomp line, and its first launcher's own lines in the window). Settings not written
by any second start (file times). Lifetimes: Electron 2.29-2.88 s, Tauri 0.17-0.46 s (open question
in section 4, unchanged). Again with the build of 99441acc6 (ppo-http's refused connect to this PC
fails at once, as libuv's): the second start then also logged "the list of games could not be
read from http://127.0.0.1:39/catalog.json" 10 of 10 (13 lines; the connect had taken 2 s before),
which Electron's never does (undici's socket answers through Node's loop; Chromium's idle check
does not wait for it). A second start's games store now gets a fetch that never answers
(`install_modules::Start`); after it, ten runs each: "full" the same 12 lines in Electron's order
10 of 10, "neither" the same 10 lines 10 of 10 (one run shows Brawlback's line and "Test mode" in
the other order in the merged stdout and stderr, both in the same millisecond; main.log has
Electron's order in all ten). Lifetime 77-135 ms.

**WebView2's processes after the launcher's close.** Electron's children end before its main
process; WebView2's browser process ended 0.1 to 4.4 s after the Tauri launcher's in 11 of 12
closes (section 6). Why: the browser process ends only once the app has closed every controller
and released every reference to its objects, and the app's handlers held some in cycles (the
AcceleratorKeyPressed handler holds the window's chrome and through it the controller, the
WebResourceRequested handler the environment), and the launcher's environment was kept in a
thread-local. Waiting at exit alone did not help (the 5 s limit was hit every time). Changed
(`webview_windows.rs`, `life.rs`, `main.rs`): each handler's removal is kept, and
`let_go_of_web_views` (in `life::quit`, right after the windows are destroyed, before the
will-quit and quit phases run, so the quit's own order is unchanged) removes the handlers, closes
every controller and drops the kept environments; at `RunEvent::Exit` (every quit's way) main.log
is ended (Electron logs nothing after its quit) and `wait_for_browser_processes` waits for every
browser process the app saw (opened by PID when its web view was made), pumping messages, at
most 5 s, then logs "The web view's browser process <pid> had not ended 5 s after the launcher's
quit" on stderr and ends. Measured (release build, scratch profiles, servers closed,
`fix7b\results\linger`): 12 closes, every process of the tree ended at or before the main
process 12 of 12 (main 321-496 ms after WM_CLOSE; Electron 106-122 ms, 12 of 12 the same); 6
starts each right after the previous launcher's process ended, packaged-like, same profile: each
page loaded (`location` and `readyState` through the debugging port), 6 of 6 ended with no
process after the main one (Electron the same); 3 closes with the netplay Dolphin open (P+
profile; Dolphin had booted, no match: the quit-if-idle request closed it in both launchers): main
0.88-1.26 s, nothing after it (Electron 0.66-1.42 s). Of 30 closes of the Tauri launcher after the
change (these, the network runs below and three net-log runs), one hit the limit: main ended at
6.6 s, two web view processes 0.1 and 0.3 s after it (`fix7b\results\net\tauri-after-close-2.json`;
cause not found); in one of the Electron launcher's network runs its main process took 3.8 s
(`electron-close-3.json`, its children with it).

**WebView2's connections to Microsoft.** What they were: a net-log of the web view
(`PPO_WEBVIEW_ARGS=--log-net-log=...`, unpackaged, 100 s) had one host outside this PC,
edge.microsoft.com (150.171.28.11 / 150.171.27.11 and 2603:1020:201:10::10f, port 443), 16
requests to `https://edge.microsoft.com/componentupdater/api/v1/update`: Edge's component updater,
asking for ten components (app ids in the request bodies with `--net-log-capture-mode=Everything`).
Electron's Chromium has no component updater. Turning off tracking prevention (the documented
`EnableTrackingPrevention` option) did not stop them; no flag on Microsoft's list of WebView2 browser
flags does. Changed: `browser_arguments` adds Chromium's `--disable-component-update` (every
environment: the launcher's and the web pages' windows). Measured: net-logs with it (two runs, 100 s
and about 3 min with the probes): no request to Microsoft. Five starts of each launcher on sealed
scratch profiles (servers at the closed port 39), every TCP remote address of every process of the
launcher's tree polled every 300 ms for 90 s (`fix7b\results\net`): Tauri 127.0.0.1:39 only (the
launcher's own requests, refused), Electron 127.0.0.1:39 only; before the change the run of
section 6 saw msedgewebview2's connections to 150.171.27.11/28.11:443 at start, and both net-logs
taken before it (the second with tracking prevention off) had the requests. Left, in both launchers
alike (net-logs of each): the proxy auto-detection's DNS lookups of `wpad` (system resolver, refused),
and the IPv6 reachability check, a UDP socket "connected" to a public address that sends no packet
(Electron's to 2001:4860:4860::8888, WebView2's to 2603:1020:201:10::10f). The page unchanged:
webview.js differs only as before (section 5), bridge.js, log_ipc.js, payload_values.js and
replays.js the same, the landing shot 1655 of 898704 pixels different by at most 6 (as section 5).
Not on Microsoft's list, so a WebView2 runtime may stop honouring the switch (PORTING.md, open
questions); the runtime's own updates (Edge Update) are not the web view's and were not seen.

**How each launcher stops its Dolphin (checked in the source, no change).** At quit:
`closeNetplayForQuit` (manager.ts) and `ManagerHandle::close_netplay_for_quit` (crates/dolphin
`manager/closing.rs`) are the same steps: the quit-if-idle request file in the Online folder
(`quit_if_idle.ts` / `quit_if_idle.rs`: 4 s for Dolphin's answer, 15 s for it to close, a look every
100 ms), then the process killed (Node `kill()`, Rust `TerminateProcess`), with the same lines. A
close on purpose (`_closeNetplayOnPurpose`, leaving a search) gives 1.5 s before the kill in both.
Both start Dolphin with three pipes and read its stderr (the Rust side drains stdout to the end,
Node reads it as it comes), and both put it in a job that kills it when the launcher's process ends
(libuv's global job with KILL_ON_JOB_CLOSE; `ppo_common::node_spawn`'s the same). In the run of
section 6, the Dolphins that ended with StallTracer's code 70 (exit 46) while searching after a
match were Dolphin's own stall report, and the windows were closed by the test script's WM_CLOSE
("Stopping the game: the main window was closed" in Dolphin's log), not by either launcher; the
launcher's quit with a game open took the same steps in both (section 6). Not repeated on staging.

**The "(ipc)" line of a rejection with an object.** `host.rs` `endpoint_error_line` now is
ppo-platform's `log::ipc_rejection_line` (bf8ce2636, proved there against utils/ipc.ts in
Electron). Checked: both launchers on scratch profiles, probes payload_values.js, log_ipc.js,
replays.js and bridge.js (all "same"); main.log's "(ipc)" lines of that session the same 14 lines
in the same order in both, `{ code: 'SQLITE_MISMATCH' }` twice where the Tauri launcher wrote
`[object Object]` before (`fix7b\results\ipc`). App test `host::tests`.

### Next step

The owner decides on the differences left ("Differences that remain") and on the second
start's lifetime and Chromium's `Preferences` (section 4 above); after that, delete
`sidecar.rs`, `src/tauri/sidecar` and the `node`/`mixed` backends, and run the packaged build's
checks of "Packaging (23)" on a second machine.

## Odd payloads of the app's own channels

Swept 2026-12-14 (the table below is what was read before; "Swept" after it is what was done).

What the app registers itself (`shell.rs`, `life.rs`, `install_modules.rs`) and the original's
handler of each, read 2026-12-14. Since the IPC values change (64854a104) the bridge runs
utils/ipc.ts's hash in the page after a Rust handler answered, so a BigInt or a cycle anywhere in
a payload rejects as in Electron for every channel below that is an `invoke`.

| Channel | Original | Odd payloads in the port |
|---|---|---|
| `takeBrawlLinks` (invoke) | main.ts: ignores the payload, `{ links: pending.splice(0) }` | the same (`handle` with a `Value`: any payload is taken) |
| `showOpenDialog` (invoke) | main/setup.ts: `dialog.showOpenDialog(options)`, `{ canceled, filePaths }` | typed `OpenDialogOptions`: a payload of another shape is refused with the registry's text. Electron's own checks (seen running Electron 34 with its dialog binding replaced, below): `null`/undefined is `{ title: "Open", properties: openFile }`; a number or a text is taken as no options (title ""); `properties` not a list is "TypeError: Properties must be an array"; `title` not text "TypeError: Title must be a string"; `defaultPath` not text "TypeError: Default path must be a string"; `filters: 5` is passed on to the native side as it is (what the native conversion then does is not known: it would open a dialog) |
| `openInNewBrowserWindow` (invoke) | main/setup.ts: `({ url })` destructured, `new URL(url)` in browser_window_manager.ts (V8's "Invalid URL" TypeError), `{ success: true }` | typed `UrlArg`: no payload, null and a url that is not text are refused with the registry's text instead of V8's destructuring and URL errors |
| `onDragStart` (send) | main/setup.ts: `event.sender.startDrag({ files, icon })` with the page's value as it came (what Electron does with files that are not a list of texts: not tried) | a list that does not parse is an empty drag, nothing logged |
| `getAppBootstrapSync`, `takeLegacyLocalStorage` (sendSync) | no payload read | the same |
| `__ELECTRON_LOG__` (send and invoke) | electron-log's main side | ppo-platform's `log::renderer` (its own tests) |
| `ppo:*` | the bridge's own (Electron's preload calls `shell` and `fs` itself) | `ppo:shell.*` and `ppo:fs.pathExists` take `{ path }`/`{ url }` typed: a value that is not text is refused here with the registry's text; what Electron's `shell` does with it (the preload passes the page's value on) was not compared |

The plan: an Electron-run golden as `crates/common/tests/golden/payload_clone.golden.js`, with
`process._linkedBinding("electron_browser_dialog").showOpenDialog` replaced by a recorder (the
object is not frozen; Electron's `dialog.showOpenDialog` hands it the settings it made: title,
buttonLabel, defaultPath, filters, message, securityScopedBookmarks, window, properties as a bit
set) and `BrowserWindow` creation recorded for `openInNewBrowserWindow` (the handler's two lines
copied, as setup.ts cannot run alone here), each channel given `tools/golden/payload_cases.ts`'s
matrix. On the Rust side `dialog.rs` split into `settings_of(payload: &JsValue) -> Result<Settings,
IpcError>` (Electron's checks, compared with the golden) and the platform's `show(&Settings)`; the
handlers on `handle_wire`. Not reachable without a real dialog: what Electron's native conversion
does with a field it passes on unchecked (`filters: 5` was seen passed on; `buttonLabel` and
`message` of another type were not tried).

### Swept

`tests/golden/own_channels.golden.js`, run as `electron.exe <script> <scratch>` (the same file
twice), writes `tests/golden/own_channels.json`; `shell.rs`' `golden` tests read it (3 tests, all
pass; the app's tests: 89 passed, 2 ignored). What it holds:

- **showOpenDialog**, 156 steps: main/setup.ts' real `setupMainIpc` under Electron 34 with its
  other managers stood in for, Electron's real `dialog` with the binding's `showOpenDialog`
  replaced by a recorder (no dialog opens). Every whole payload and every field
  (`title`, `defaultPath`, `buttonLabel`, `message`, `filters`, `properties`,
  `securityScopedBookmarks`) given the generator's values, five odd `properties` lists and four
  steps with several odd fields (which check is first). Electron's dialog.ts, as seen: a falsy
  payload (none, null, NaN, 0n) is no options, `{ title: "Open", properties: ["openFile"] }`, and
  becomes the settings' `window`; a truthy one is the options whatever its type (a number, text,
  Date, Map: every field at its default, title ""); `properties` not a list throws first, then
  title, button label, default path, message, each "<X> must be a string"; `properties` items are
  matched as property keys (`["openDirectory"]` inside the list counts, "constructor" does not);
  `filters` and `securityScopedBookmarks` are passed on as they came. The port: `dialog.rs`
  `settings_of` (these rules; the test compares its settings with the recorded ones field for
  field) and `DialogSettings::options` (what the native side reads: not comparable without a real
  dialog, see below); the handler is on `handle_wire`.
- **openInNewBrowserWindow**, 40 steps: the same setup with the real `BrowserWindowManager` and
  `BrowserWindow` replaced by a recorder (no window opens). V8's destructuring errors for no
  payload and null, Node's `TypeError: Invalid URL` for every value whose text is no address
  (every odd kind), a window with partition `temp:<hostname>` for addresses (IPv6, upper case,
  `about:blank`, `file:`, a %-escaped host, spaces around). The port: `shell.rs` `window_request`
  (destructure, `String(url)`, WHATWG parse); `browser_windows.rs` keys an open window by the url
  only when it is text (the Map's key; another value is never met again) and gives its failures
  as `IpcError` with the error's own name (it was `IpcError::new("TypeError: Invalid URL")`,
  which the page read as "Error: TypeError: Invalid URL").
- **pathExists** (the preload's `utils.pathExists`, fs-extra), 21 values: false for any value
  that is not a path that is there (fs.access' ERR_INVALID_ARG_TYPE is a rejection fs-extra turns
  into false). The port's `ppo:fs.pathExists` is on `handle_wire` and answers false for a value
  that is not text (it refused it with the registry's text).
- **shell** (`openPath`, `openExternal`, `showItemInFolder`), 45 calls: Electron's own functions
  exposed through contextBridge as preload.ts does, given every kind that is not text or null
  (nothing opens: Electron refuses them before it acts). Electron throws at once (not through the
  promise) `Error: Insufficient number of arguments.` with no argument and `Error: Error processing
  argument at index 0, conversion failure from ` with "undefined" after it for undefined and
  nothing for the rest. The bridge's `shell` (src/tauri/bridge/electron.ts) now throws the same
  before it calls the Rust side; the golden records the real bridge's answers beside Electron's
  ("bridge"), the same for all 45.

Before: the typed handlers refused with the registry's text every payload that did not parse as
their structs (every TypeError step above, whole payloads that are not objects, a `filters` or
`securityScopedBookmarks` of another type), the url failure had the wrong name, pathExists
refused non-text, and the shell calls resolved or rejected later instead of throwing.

Not compared (each would open a real dialog, window or program): what the native dialog does with
`filters` that are not a list of `{ name, extensions }` (the port: none, or "" / none per field);
`loadURL` given a value that is not text but whose text is an address (`["https://..."]`: the
manager passes the list on, the port loads its text); the shell calls with null (Electron takes
it as an empty path) or text (the port's own, compared in 22a); `pathExists` of bytes (Node takes a
Uint8Array as a path; the port answers false).
