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
| `src/env.rs` | development, START_MINIMIZED, the folders |
| `src/life.rs`, `src/links.rs`, `src/single_instance.rs`, `src/shutdown.rs`, `src/applog.rs` | the life of the app (section 7) |
| `src/sidecar.rs`, `src/tauri/sidecar/` | the old main process while it runs beside this one |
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
| 18 | `remote-debugging-port` (test mode, 9222 in development) | web view browser argument (app) | run |
| 19 | `use-mock-keychain` (macOS, test mode) | **none** for the web view (WKWebView keeps no keys); `ppo-accounts` handles test mode's keys | code |
| 20 | start lines: GTK, legacy folder, test mode | `prepared.log_start_lines()`, written by the sidecar at main.ts's place while it runs | run (same place) |
| 21 | `installExtensions` (React DevTools, development) | **none**: WebView2 cannot load Chrome extensions this way | code |
| 22 | `createWindow`: `clearTempFolder` before the window, its failure logged | app `window.rs` | run (temp folder made); failure text code |
| 23 | `window-all-closed`: quit, except macOS (menu item offered) | app `main.rs` (`ExitRequested`) | run (WM_CLOSE, Ctrl+W, Alt+F4, posted SC_CLOSE: exit 0, nothing left) |
| 24 | `before-quit-for-update`, `before-quit` (game's Dolphin closes first) | `shutdown.rs` phase BeforeQuit; today the sidecar's `sidecar:beforeQuit`; an update's quit skips it | unit; run without a Dolphin |
| 25 | `will-quit`: settings save waited 5 s; a second quit goes on | `shutdown.rs` WillQuit; today the sidecar quits as main.ts did and is waited for (60 s); a second quit is passed on | unit |
| 26 | Electron's `quit` event listeners (replay workers, install on quit) | the sidecar runs them at the end of `will-quit` and waits for them (it has no window, so it ended before they logged) | run (last lines "Worker pool terminated" in both; Electron itself sometimes ends before it) |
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
| Ctrl+W (File > Close) | the same | the same | run |
| Alt+F4, taskbar Close (SC_CLOSE) | the same | the same; with the menu bar shown by Alt, Windows' menu mode swallowed SC_CLOSE: now ended first | run |
| File > Quit | none on Windows and Linux (menu.ts has no Quit there); macOS Cmd+Q | macOS item → `life::quit` | code |
| The updater's quit-and-install | electron-updater emits `before-quit-for-update`, then `app.quit()` | the sidecar posts `quitting` (`forUpdate`), the app runs its quit without the BeforeQuit phase and ends with the sidecar | code |
| A second quit while the first waits | before-quit: ignored while the Dolphin closes; will-quit: goes on without the settings | `Shutdown::begin` false; a step added with `add_ending_at_second_quit` stops waiting; the sidecar is told again | unit |

### What each crate registers at the switch-over

In `main.rs`, as main.ts's `installModules` order (each crate's step replaces the sidecar's):

- `ppo-dolphin`: BeforeQuit, "close the netplay Dolphin" (`isNetplayRunning` / `closeNetplayForQuit`,
  its failure logged as "Could not close the netplay Dolphin on quit:"); the snapshot makers 60 s
  after ready; `play_replay_and_show_stats`'s playing (`host.open_replay_file`).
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

## Differences that remain

Each of these is also under "Open decisions" where a choice is needed.

1. **Menu bar look (Windows).** The bar and its menus are Windows' own, not ones Chromium draws:
   the bar is 20 pixels high where Electron's is 26 (the page is 691 high against 685 while it
   shows), and the menus have the system's look. The keys, the items and when the bar shows and
   hides are the same.
2. **A menu accelerator the page stops.** Electron runs a menu item only when the page left the key
   alone; here the item runs whether or not the page called `preventDefault`. The page stops none
   of Ctrl+O, Ctrl+W, F11 today.
3. **Permission states asked ahead.** `navigator.permissions.query` and `Notification.permission`
   say "prompt"/"default" where Electron says "granted", and `navigator.storage.persisted()` is
   false: WebView2 cannot store a permission for a custom scheme. A request is still granted at
   once, without a prompt.
4. **Names.** `window` has `__PPO_IPC__`, `__TAURI_INTERNALS__` and
   `__TAURI_EVENT_PLUGIN_INTERNALS__` (not enumerable), and Edge's `chrome` object (with
   `webview`) and `external` are enumerable.
5. **`window.outerWidth/outerHeight`** are the web view's size (1264 x 711), not the window's
   (1280 x 750). The page does not read them.
6. **`fetch` of a game asset** answers with `Response.type` "cors" where Electron's says "basic":
   the web view reads the asset scheme as another origin that allows it. Status, headers and bytes
   are the same, and a canvas with an asset drawn on it can still be read (`game_asset.js`).
7. **Shown at load, not at first paint.** The window appears when the page's load has finished,
   which is slightly later than Electron's `ready-to-show`.
8. **Downloads.** Not handled: Edge's download bubble would show where Electron shows a save
   dialog. Nothing in the page starts a download.
9. **Developer tools** open in a window of their own (WebView2 has no docked tools), the right-click
   item reads "Inspect" in Edge's wording, and electron-debug's extras (tools opened at start) are
   not there. Development only.
10. **A web page window whose page fails to load** is closed; Electron leaves it hidden for the
    life of the launcher.
11. **Quitting** waits at most 60 s for the sidecar's `sidecar:beforeQuit`; Electron's `will-quit`
    has no limit of its own.
12. **Drag out of the page and the path of a dropped file are Windows only.** On macOS and Linux
    `onDragStart` logs that it is not built and `getFilePath` gives `""`.
13. **Pixels**: see section 2.
14. **Quit's own listeners are waited for**: the Electron launcher does not wait for its `quit`
    listeners and sometimes ends before "Worker pool terminated" is logged; this launcher always
    logs it. (The Rust quit steps will wait too.)
15. **Lines from this process while the sidecar runs** can come later among the module lines than
    in Electron (section 7, "main.log while the sidecar runs"). Gone at the switch-over.
16. **The page's storage, carried over** (section 8): its own log line at the first start, a
    lone surrogate in a stored key or value arrives as U+FFFD, and storage the Electron launcher
    writes after this launcher's first start on the profile is not carried again.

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
- **The coordinator (`PORTING.md`)**: work package 24 closes "The app: the first start does not move
  the old file:// localStorage" under "Deviations to remove" and the open question "The profile's
  web storage"; the new open decisions are 14 and 15 above. `PORTING.md` was not edited by the
  package.

### What `transition_window.ts` needs from the shell

Listed, not ported: a window with no frame, not resizable, not movable, not focusable, not in the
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
