# The launcher's macOS package

`package.mjs` makes the macOS app bundle, the DMG the website offers, the updater zip and
`latest-mac.yml`, with the names, layout and feed file an installed launcher updates from.
`package.sh <out dir> [arm64|x64]` is CI's entry (it runs `package.mjs --build`).

## What it makes

`<out>/mac-arm64/Brawl Online.app`, then in `<out>`: `Brawl-Online-<v>-arm64.dmg`,
`Brawl-Online-<v>-arm64-mac.zip`, their `.blockmap`s and `latest-mac.yml`. For Intel Macs
(`--arch x64`): `<out>/mac/Brawl Online.app`, the same names with `x64`, and `latest-mac-x64.yml`,
the feed an Intel launcher reads.

The app bundle:

- `Contents/MacOS/Brawl Online`: the release program (`cargo build --release -p
  brawl-online-launcher`, `PPO_PACKAGED=1`, `MACOSX_DEPLOYMENT_TARGET=11.0`).
- `Contents/Info.plist`: bundle id `net.brawlonline.launcher`, the version, `CFBundleURLTypes`
  (the `brawlonline:` scheme), `CFBundleDocumentTypes` (`.brep`, as electron-builder.json's two
  entries), `icon.icns`, `LSMinimumSystemVersion` 11.0, `LSApplicationCategoryType`,
  `NSAppTransportSecurity` with `NSAllowsArbitraryLoads` (electron-builder.json's `extendInfo`),
  the camera, microphone and Bluetooth texts.
- `Contents/Resources`: electron-builder.json's extraResources (LICENSE, NOTICE, `assets`,
  `dolphin` with `Dolphin.app` copied by `ditto` and keeping its own signature, `plugins`), the
  page in `dist/renderer` and its bridge in `dist/tauri/bridge.js` (where `ppo-platform` and
  env.rs look in a packaged build), `app-update.yml` (generic feed
  `https://brawlonline.net/updates/launcher`, `updaterCacheDirName: brawl-online-launcher-updater`),
  `icon.icns`.
- `Contents/Frameworks/Squirrel.framework`: a framework of resources only holding
  `Resources/ShipIt`, a shell script. See "Taking over from an installed launcher".

Signed inside out: the stand-in framework, then the app with the hardened runtime, a secure
timestamp and `assets/entitlements.mac.plist`; `Dolphin.app` is not signed again (it must already
carry a Developer ID signature, from build-dolphin-macos.sh). Then `codesign --verify --deep
--strict`, and the designated requirement is logged: for the Developer ID build it is the installed
launcher's own (`identifier "net.brawlonline.launcher" and anchor apple generic and ...
certificate leaf[subject.OU] = CNM6N64AS4`), which is what lets Squirrel.Mac accept the update.

The DMG, the zip, their blockmaps and `latest-mac.yml` are made by electron-builder, the packaging
tool: `build({ prepackaged: <the signed app>, targets: dmg + zip })` with electron-builder.json's
own settings (`artifactName`, `dmg`, `publish`), `mac.identity` null (electron-builder signs nothing
of the app) and `dmg.sign` with the identity.

Notarization: with an identity and no `--no-notarize`, the app (zipped with `ditto`) is notarized
and stapled, then the DMG notarized; with `MAC_NOTARY_SUBMIT=<file>` the DMG is only submitted and
`{id, version, file}` written (CI; client-mac-publish.yml waits for Apple).

## Building

On a Mac (arm64 for the arm64 package; the x64 one builds on either) with Xcode's command line tools (`codesign`, `ditto`,
`xcrun notarytool`), Rust from rustup, Node and `npm ci` in `launcher/`, the rank badges
(`tools/rank-badges/fetch_badges.sh`) and the plugin (`npm run stage:plugin`) as for every launcher
build, and the Dolphin bundle in `launcher/release/dolphin` (build-dolphin-macos.sh, signed with the
same identity).

Running the crates' tests on a Mac: `ulimit -n 10240` first (macOS's default of 256 open files makes
`ppo-brawlback`'s tests fail with TooManyOpenFiles), and `TZ=America/New_York` (some tests read
local time: ppo-dolphin-base's date parsing, ppo-dolphin-install's FAT dates). A copy made with
macOS's `tar` needs `COPYFILE_DISABLE=1`, else its `._name` files reach the build (`ppo-ipc`'s build
script read `._ipc_invoke.toml` as a channel table). Tests whose recorded reference answers differ
by system read `<name>.darwin.json` (`ppo_common::testing::platform_golden`).

## Environment and options

`MAC_SIGN_IDENTITY` (unset: an ad-hoc signature, which never updates itself), `MAC_SIGN_KEYCHAIN`,
`APPLE_API_KEY_PATH`, `APPLE_API_KEY_ID`, `APPLE_API_ISSUER`, `MAC_NOTARY_SUBMIT`.

Options (`node src-tauri/packaging/mac/package.mjs ...` from `launcher/`): `--build`,
`--app-only`, `--out`, `--arch`, `--exe`, `--dist`, `--dolphin`, `--plugins`, `--version`; for test
builds only: `--staging-env <file>` (Resources/staging-env.json: the `PPO_` variables a packaged
launcher reads as if set, so that a launcher started again by LaunchServices stays in test mode),
`--updater-cache-dir <name>` (another `updaterCacheDirName`) and `--no-notarize` (signed with the
identity, not notarized: Gatekeeper refuses it on a player's Mac).

## Taking over from an installed launcher

An installed launcher of an earlier version updates to this one through Squirrel.Mac: its updater
picks the zip from `latest-mac.yml`, Squirrel checks the new app against the running app's
designated requirement (the same Team ID and bundle id), and its ShipIt swaps the bundles once the
launcher has quit.

On macOS 11 and later ShipIt then opens the new app by starting
`<app>/Contents/Frameworks/Squirrel.framework/Resources/ShipIt ___launch___ <app path>`: its own
program's path, in the bundle it has just replaced. A bundle without that file is installed and
never started ("posix_spawn: No such file or directory" in ShipIt_stderr.log). The stand-in at
that path opens the app it is given (`/usr/bin/open`) and does nothing else. It is kept in every
build: an installed launcher of any earlier version may be the one that installs the version a
player gets next.

## The launcher's own updates

`ppo-main`'s update engine (`crates/main/src/update_engine/mac.rs`) does Squirrel's part itself:
the downloaded zip (sha512 checked) is unpacked with `ditto` into `<updater cache>/installing`,
its one app must pass `codesign --verify --deep --strict -R=<the running app's designated
requirement>`, and a detached `/bin/sh` waits for the launcher's process to end, moves the old
bundle aside, moves the new one in, puts the old one back if that fails, and opens the new app for
a restart (`<updater cache>/install.log`). A launcher running from the DMG or from App
Translocation is refused with Squirrel's message.

## The macOS parts of the program

`app/src/mac/` (the shared files only call into it): the web view's settings (a data store per
profile on macOS 14 and later, the context menu emptied, dropped files' paths), message boxes
(NSAlert), notifications (UNUserNotificationCenter: the system asks the player once, and a
development build run from `target/` has none), files dragged out, the hand-over window,
system.txt's values, the window dragged by the page's empty space (`data-window-drag`, as there is
no title bar and WebKit has no `-webkit-app-region`) and WebKit's typing substitutions off (smart
quotes and dashes, text replacement, spelling correction: bug report #778). Each module's docs say what it does and why.

## Checked (2026-12-15, the Mac: M4 Max, macOS 27.2.1)

Test builds 0.2.90 and 0.2.91 (Developer ID, not notarized, `--staging-env` with test mode, the
installed launcher's profile and the feed at `http://127.0.0.1:18431/b`), a local feed
(`python3 -m http.server`), a copy of an installed launcher 0.2.46 started with test mode, a scratch
profile, its HOME (and so its updater and ShipIt caches) in scratch and its feed at `/a`:

- `latest-mac.yml` has the production feed's fields and order (version, files with url, sha512
  and size for the zip then the DMG, path, sha512, releaseDate); the zip is 72 MB. CI's
  `check-package.sh` passes on the unpacked zip.
- 0.2.46 downloaded 0.2.90, installed it by itself after 15 s ("nothing is running"), ShipIt
  swapped the bundles and the stand-in opened the new app 2 s after the old one quit; it logged
  "Auto-update succeeded: version 0.2.90" on the same profile. Quitting with the update downloaded
  installs it without a restart.
- 0.2.90 found 0.2.91, staged it (1 s for the signature check), installed it after its quit and
  opened it 3 s after the download ("Auto-update succeeded: version 0.2.91").
- In test mode with a scratch profile and every server at a closed port: `brawlonline://` links
  ("Received open-url event") and `.brep` files ("Received open-file event") reach the launcher; a
  second start (`open -n`) ends at once and the running launcher logs "Second instance
  detected..." with its arguments, while a plain `open` brings the running one forward; the page's
  localStorage carried over from an older profile with its values intact; the page's
  microphone and camera are granted without a prompt, an `Audio` element plays without a click,
  there is no pinch zoom and no swipe navigation; the stored session's keychain item ("<name> Safe
  Storage" / "<name> Key", a password made when there is none) on a scratch keychain.

## Open gaps

- Not seen in a run: the emptied context menu (no right click over SSH), the interface zoom keys
  (Cmd = and Cmd -) while the page has the keyboard, files dragged out and dropped (need a mouse),
  the hand-over window (needs a game), the window dragged by the page and typing without smart
  quotes (bug report #778; SSH may not post mouse or key events), the message boxes, the screens' values, notifications (the
  permission belongs to the bundle id; asking would change an installed launcher's setting on the
  test Mac), the session against a player's login keychain.
- Downloads started by the page are not handled on macOS; open and save dialogs are `rfd`'s
  (NSOpenPanel, NSSavePanel).
- A new `AudioContext` starts "suspended" in WKWebView and `resume()` runs it without a click.
- The Edit menu's predefined items send the standard selectors (`undo:`, `redo:`, `cut:`, `copy:`,
  `paste:`, `selectAll:`), but muda matches a key's position, not its character: on a non-QWERTY
  layout Cmd+Z is another key.
- `shell::golden::path_exists_is_false_for_any_value_that_is_not_a_path_there` fails on macOS at its
  last line (`remove_dir_all` of its scratch folder: not found).
- `ppo_common::node_fs::copy_file_sync` answers ENOTSUP for `COPYFILE_FICLONE_FORCE` off Windows;
  macOS should answer ENOSYS (as `ppo-common`'s copy_file does).
- Brawlback has a platform package only for win32/x64 and linux/x64: on Apple silicon its state is
  "unsupported", so its steps past the start never run.
- Some tests compare a Windows-only case (`#[cfg(windows)]`, e.g. ppo-dolphin-mods' folders.rs and
  textures.rs) against the Windows answer only.
