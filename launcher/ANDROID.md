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
  assets (WebViewAssetLoader, an https origin).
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

## Order

1. The bundle builds for Android and loads in the WebView with the shim (unhandled endpoints logged).
2. Bootstrap, settings and accounts: sign in, the home screen, the account's user.json for the game.
3. Play: start Emissary for each mode the launcher offers; return to the launcher on quit.
4. Bug reports (logs and replays of the phone), replays (list, play back), spectating.
5. The rest of the endpoints, toward the desktop's feature set.
