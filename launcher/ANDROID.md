# The launcher on Android

Goal: the Android app opens on Brawl Online's launcher, as the desktop does, with the same UI and as many of its
features as a phone can have. Playing starts EmissaryRecomp (the Android port, github.com/KittenBrix/EmissaryRecomp
branch `android`); quitting the game from its menu returns to the launcher.

## Shape

The desktop launcher is Electron: a React renderer that reaches the main process only through `window.electron`
(`src/main/preload.ts`), whose modules call typed IPC endpoints (`src/utils/ipc.ts`): `ipcRenderer.invoke(name,
payload)` answered with `{ result, payloadHash }`, and main-to-renderer events through `ipcRenderer.on(name, ...)`.
About 180 endpoints in all (accounts 50, dolphin 30, mods 22, common 19, social 17, replays 14, the rest small).

On Android:

- **Renderer**: the same React UI, bundled for the web (a webpack config of its own, `.erb/configs/
  webpack.config.android.ts`) together with the preload modules, and served to an Android `WebView` from the APK's
  assets (an https origin the app serves itself).
- **Electron shim** (`src/android/electron_shim.ts`, aliased as `electron` in that bundle): `ipcRenderer.invoke` /
  `on` / `send` / `sendSync`, `contextBridge.exposeInMainWorld`, `shell` and `webUtils`, forwarding to the app's
  `AndroidLauncherBridge` (a `@JavascriptInterface`): `invoke(callId, name, payloadJson)`, answered by
  `window.__androidBridge.resolve(callId, resultJson)` or `reject`; events by `window.__androidBridge.emit(name,
  payloadJson)`. Node modules the preload imports (`fs-extra`, `path`, `crypto`, `electron-log`) get browser stand-ins.
- **Main process on Android** (Java, in the EmissaryRecomp app): a dispatcher keyed by endpoint name. An endpoint
  with no handler answers an error and is logged, so the ones a screen needs are found by using it.
- **Accounts**: the accounts server sends no CORS headers, so every request goes through Java (the desktop's are the
  main process's too); the session token and settings live in the app's storage.
- **Playing**: the launcher's Dolphin/Emissary launch endpoints start `GameActivity` in its own process
  (`android:process=":game"`); the comm files (join-room.json, replay comm) are the ones the desktop writes.
  The game's process ends when the game quits, and the launcher activity, in the main process, is shown again.
- **Not on a phone** (hidden or answered as unavailable): Dolphin installs and updates, the launcher's own updater,
  mods folders, Discord presence, file drag and drop, opening folders.

## Where it stands (2026-11-28, Galaxy S24 Ultra)

Working, through the desktop's own code where it needs only files and HTTP (`src/android/main.ts` runs it in the
page; `utils/ipc.ts` lets its handlers register there), the app answering the rest (EmissaryRecomp's
`LauncherBridge` and friends):

- **Sign-in and accounts** (accounts/setup.ts in the page; HTTP to `*.brawlonline.net` through the app, streamed),
  the quick start, the play key in the game's `Online/user.json`.
- **Play**: Launch Project+, queues and rooms (`join-room.json`, dolphin/room_handoff.ts), the game in its own
  process; quitting it shows the launcher again (the netplay CLOSED event).
- **Social** (social/setup.ts: friends, chat, invites; the stream read as it comes), **spectating**
  (spectate/setup.ts; the live game file played by the app's game through `BRAWL_ONLINE_REPLAY_COMM`),
  **replays** (`src/android/replays.ts`: the folder's `.brep` headers in memory instead of SQLite; stats, play,
  delete, the match history's replays), **highlights** (`src/android/highlights.ts`: the desktop's detector run in
  the page one replay at a time, kept in the launcher folder's `highlights.json` instead of SQLite; played by the
  app's game as the desktop's playHighlights), **bug reports** and Download logs (the phone's logs zipped by the app),
  **settings** (kept by the app; the game's Dolphin.ini `[Online]` written as the desktop's `setOnlineSettings`).
- The page is laid out at the desktop's size (720 CSS pixels tall, `src/android/viewport.ts`), scaled by
  Interface zoom.

Not yet: saving highlights as videos (the desktop's render Dolphin), the seek bar's stars for a replay's highlights,
Other Games (Dolphin's mods rooms: other discs), Project Punch (a Syriinge plugin on its own card, booted by Dolphin),
Discord, the launcher's updater (the APK is updated as a whole), choosing a disc from the
launcher (the app's setup screen does it: Settings > Game shows the imported one). Project+ itself the app's setup
screen downloads from P+'s release, as the desktop's first Play does, with the game plugin the APK carries (a staged
`release/plugins`, `npm run stage:plugin`). Endpoints without a handler are
logged by the app (`files/launcher-unhandled.txt`).

Testing: a debuggable build's page can be driven over the DevTools protocol (EmissaryRecomp's
`tools/android/launcher_eval.mjs`); `window.__androidLauncher` has `callApp` and `ipcRenderer`.

## Order

1. The bundle builds for Android and loads in the WebView with the shim (unhandled endpoints logged).
2. Bootstrap, settings and accounts: sign in, the home screen, the account's user.json for the game.
3. Play: start Emissary for each mode the launcher offers; return to the launcher on quit.
4. Bug reports (logs and replays of the phone), replays (list, play back), spectating.
5. The rest of the endpoints, toward the desktop's feature set.
