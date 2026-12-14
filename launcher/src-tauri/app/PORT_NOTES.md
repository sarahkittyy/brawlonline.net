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
| `src/host.rs` | routing; `sidecar_call`, `open_replay_file`, `app_settings` |
| `src/env.rs` | development, START_MINIMIZED, the folders |
| `src/tauri/bridge/zoom_wheel.ts` | Ctrl + wheel, told to the shell |
| `tools/parity/probes/webview.js`, `game_asset.js` | page-side probes |
| `tools/parity/input.mjs`, `dialog.mjs`, `drop.mjs`, `drag.mjs`, `winput.ps1` | checks with real keys, the real mouse and system windows |

Channels the shell answers: `showOpenDialog`, `openInNewBrowserWindow`, `onDragStart`,
`takeLegacyLocalStorage`, and three of the bridge's own: `ppo:zoomWheel`, `ppo:filePath`,
`ppo:filePathPosted`. Two calls were added to the sidecar (`src/tauri/sidecar/main.ts`):
`sidecar:openReplayFile` and `sidecar:beforeQuit`.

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
  `file://`; `shell.rs` answers it, with nothing for now.
- On disk: Electron keeps it in `<userData>/Local Storage/leveldb`; WebView2 in
  `<userData>/webview/EBWebView/Default/Local Storage/leveldb`. The windows of
  `openInNewBrowserWindow` keep nothing between runs in Electron; here each site has a folder
  `<userData>/webview-external/<host>`, opened in private mode.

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

## Not verified

- **macOS and Linux: everything.** The code for them was written from Tauri's, tao's and muda's
  documentation and never compiled: `menu.rs`'s macOS menu, the overlay title bar, `Reopen`, the
  stay-open-after-close of macOS, the Linux icon, `rfd` dialogs, the 300 ms end-of-move rule. On
  those systems the page is still served by Tauri's own scheme handling (WKWebView and WebKitGTK
  keep `app://` and `game-asset://` as they are); none of section 1's WebView2 settings has a
  counterpart written.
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
- **Work package 21 (life of the app)**, not done here: the single-instance lock, `argv`,
  `open-file`, `open-url` and `second-instance`, `brawlonline://` links, the updater's timers,
  `clearTempFolder` at start, the hang watch (WebView2 has no `unresponsive` event with a call
  stack; `ProcessFailed` is the nearest).
- **Packaging (23)**: `NODE_ENV`, `DEBUG_PROD` and `START_MINIMIZED` are read with `option_env!`
  when the build is packaged, so the build has to set them as webpack's EnvironmentPlugin does.
  The WebView2 runtime has to be on the PC (Windows 11 has it; Windows 10 needs the bootstrapper).
- **`Cargo.lock`** is changed by this package's dependencies (`windows-core`, `rfd`, the windows
  crate's features) and was left uncommitted, as the contract says.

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
- The page's `takeBrawlLinks` call has no handler in the sidecar ("No handler registered").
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
