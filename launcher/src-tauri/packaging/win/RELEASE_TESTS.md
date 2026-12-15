# The Windows package on another machine, before a release

The five checks of `app/PORT_NOTES.md` "Packaging (23)", "To test on another machine", as steps.
None of them may run on the build PC (nothing is installed there). Use a second Windows PC or a VM
you can throw away; check 4 needs a Windows 10 VM without the WebView2 runtime.

Write down for every step: passed / failed, and on failure what was seen (a screenshot, the log
lines). Keep the logs named below.

## What you need

- **The Electron launcher's installer**: the release now on the site,
  `https://brawlonline.net/downloads/BrawlOnline-Setup.exe` (signed, CN "Sarah Ohlin").
- **Two signed Tauri installers** with versions above it, from two CI dry runs of the branch
  (`gh run download <run id> -n launcher-windows-dry-run`; each holds
  `Brawl-Online-Setup-<version>.exe` and `latest.yml`). Call them T1 (lower) and T2 (higher). An
  unsigned local build (`npm run tauri:package:win`) is refused by every installed launcher as an
  update ("not signed by the application owner") and serves only check 1, 3 and 4.
- **A local feed** for check 2: a folder served over HTTP on the test machine, e.g.
  `py -m http.server 8765 --directory C:\feed` (Python from python.org), so
  `http://127.0.0.1:8765/latest.yml` answers.
- A `.brep` replay file and a `brawlonline://` link to try (any replay from the Replays page; a
  room link copied from the launcher).
- Logs: the launcher's `%APPDATA%\Brawl Online\logs\main.log`, the installer's
  `%TEMP%\Brawl Online update.log`.

## 1. Install the Tauri build over the Electron launcher

1. Install the Electron launcher with its installer, "Only for me", default folder
   (`%LOCALAPPDATA%\Programs\Brawl Online`). Start it, sign in, change two settings (e.g. the
   interface zoom and a controller setting), open Replays so the replay list is filled, open a
   room link once so `brawlonline://` is registered. Put a file of your own in the install folder
   (e.g. `mine.txt`). Close the launcher.
2. Note: the Desktop and Start menu shortcuts (target, "Start in"), `Settings > Apps > Installed
   apps` entry (name "Brawl Online <version>", publisher), and with `regedit`
   `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\0001c8fc-61b6-580f-8a5e-931bc8a44cf5`.
3. Run T1's installer by double-click. Expect: the same wizard, the same folder offered, no
   WebView2 window (the runtime is there on Windows 11 and an updated Windows 10).
4. Check after it:
   - the folder holds `Brawl Online.exe` and `resources\dist\renderer\`, and no `resources\app.asar`;
     `mine.txt` is still there;
   - the shortcuts and the Apps entry are the same, with T1's version;
   - the launcher starts **signed in**, with the two settings as set, the replay list as before;
   - double-clicking a `.brep` opens it in the launcher; a `brawlonline://` link (paste it in the
     Run box, Win+R) opens the launcher on the room;
   - Play: the bundled Dolphin installs and starts (main.log has no "The bundled Dolphin ... is
     X, not the launcher's Y").
5. Task Manager while it runs: `Brawl Online.exe` with `msedgewebview2.exe` children, no
   Electron processes.

## 2. Updates: Electron to Tauri, then Tauri to Tauri

The launcher reads its feed from `PPO_UPDATES_URL` when that is set.

1. Start over: uninstall (check 3 can be this), install the Electron launcher again.
2. Put T1's `latest.yml` and `Brawl-Online-Setup-<T1>.exe` in `C:\feed`, start the server.
3. In a command prompt: `set PPO_UPDATES_URL=http://127.0.0.1:8765` then
   `"%LOCALAPPDATA%\Programs\Brawl Online\Brawl Online.exe"`.
4. Expect the update bar; choose **Restart to update**. Expect: the "Updating Brawl Online..."
   banner, then the **Tauri** launcher starts by itself (`--updated --force-run`), on T1's version
   (the version in the sidebar's corner). `%TEMP%\Brawl Online update.log` ends without an error;
   main.log of the Electron launcher has the update's lines.
5. Again from the Electron launcher (reinstall it), this time **quit** with the update downloaded
   instead of restarting (`--updated /S` on quit): the update installs silently; the next start is
   T1.
6. Tauri to Tauri: replace the feed's files with T2's, start the T1 launcher with
   `PPO_UPDATES_URL` set as in 3, take the update both ways (restart, and quit). Expect T2 to start,
   the same log lines.
7. A refused update: an **unsigned** installer in the feed, a local build of a version above the
   installed one (`node src-tauri/packaging/win/package.mjs --build --version <v> --any-dolphin`
   on the build PC; its own `latest.yml` and installer into `C:\feed`). Expect the T2 launcher to
   refuse it: main.log "not signed by the application owner", no install.

## 3. Uninstall

1. `Settings > Apps > Installed apps > Brawl Online > Uninstall`. Answer **No** to deleting the
   launcher's data.
2. Expect: the install folder gone (note whether your own `mine.txt` stays, and compare with the
   Electron launcher's uninstaller: they are the same script), both shortcuts gone, the Uninstall key and `HKCU\Software\0001c8fc-61b6-580f-8a5e-931bc8a44cf5`
   gone, `.brep` no longer opening with Brawl Online; `%APPDATA%\Brawl Online` still there.
3. Install T1 again, uninstall again answering **Yes**: `%APPDATA%\Brawl Online` gone too.

## 4. Windows 10 without WebView2

On a fresh Windows 10 VM (22H2, not updated, so WebView2 is not there: check that
`HKLM\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}` has
no `pv`). Snapshot the VM before each case.

1. **Online, for me**: run T1's installer. Expect Microsoft's WebView2 installer window first,
   then the wizard; the launcher starts and shows its page. `%TEMP%\Brawl Online update.log` has
   "the WebView2 runtime ... was missing: installed ...".
2. **Offline**: restore the snapshot, disconnect the network, run the installer. Expect the
   message that the WebView2 runtime is missing, the installer stops (exit code 2), nothing is
   installed (no folder, no Apps entry). Note the message's exact wording for the owner.
3. **Offline, as an update**: restore, install the Electron launcher while online, then
   disconnect and run the update to T1 from a local feed (check 2, steps 2-4). Expect the Electron
   launcher back on its old version, and main.log holding the update log's "WebView2 ... missing"
   line.
4. **All users**: restore, online, run the installer and choose "Anyone who uses this computer"
   (it asks for admin). Expect the runtime installed (per user: the bootstrapper runs unelevated)
   and the launcher starting for that user; log in as a second user and start it: note what
   happens (a second user without the runtime is not handled by the installer).

## 5. Screens and scale

1. One screen at 150 % (Settings > Display > Scale): start the launcher. Expect it sharp (not
   blurred), 1280 x 750 at 100 % interface zoom scaled to the screen, centred.
2. Two screens, 100 % and 150 %: drag the window from one to the other and back, slowly and
   quickly; maximise on each. Expect it to stay sharp and sized to each screen (the Electron
   launcher declares per-monitor v1, the Tauri program sets per-monitor v2 itself: compare both
   launchers side by side and note any difference).
3. Change the scale while the launcher runs. Expect the window to follow.
