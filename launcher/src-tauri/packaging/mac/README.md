# The Tauri launcher's macOS package

`package.mjs` makes what `.github/scripts/package-launcher-macos.sh` makes of the Electron
launcher, with the same names, layout and feed file, so that the shipped launcher updates into it
and the website's download is the same kind of file. `package.sh <out dir> [arm64|x64]` is CI's
entry (it runs `package.mjs --build`).

## What it makes

`<out>/mac-arm64/Brawl Online.app`, then in `<out>`: `Brawl-Online-<v>-arm64.dmg`,
`Brawl-Online-<v>-arm64-mac.zip`, their `.blockmap`s and `latest-mac.yml`.

The app bundle:

- `Contents/MacOS/Brawl Online`: the release program (`cargo build --release -p
  brawl-online-launcher`, `PPO_PACKAGED=1`, `MACOSX_DEPLOYMENT_TARGET=11.0`).
- `Contents/Info.plist`: bundle id `net.brawlonline.launcher`, the version, `CFBundleURLTypes`
  (the `brawlonline:` scheme), `CFBundleDocumentTypes` (`.brep`, as electron-builder.json's two
  entries), `icon.icns`, `LSMinimumSystemVersion` 11.0, `LSApplicationCategoryType`,
  `NSAppTransportSecurity` with `NSAllowsArbitraryLoads` (electron-builder.json's `extendInfo`),
  the camera, microphone and Bluetooth texts. Electron's own keys (`ElectronAsarIntegrity`,
  helper bundles) are left out.
- `Contents/Resources`: electron-builder.json's extraResources (LICENSE, NOTICE, `assets`,
  `dolphin` with `Dolphin.app` copied by `ditto` and keeping its own signature, `plugins`), the
  page in `dist/renderer` and its bridge in `dist/tauri/bridge.js` (where `ppo-platform` and
  env.rs look in a packaged build), `app-update.yml` (generic feed
  `https://brawlonline.net/updates/launcher`, `updaterCacheDirName: brawl-online-launcher-updater`),
  `icon.icns`.
- `Contents/Frameworks/Squirrel.framework`: a framework of resources only holding
  `Resources/ShipIt`, a shell script. See "Taking over from the Electron launcher".

Signed inside out: the stand-in framework, then the app with the hardened runtime, a secure
timestamp and `assets/entitlements.mac.plist`; `Dolphin.app` is not signed again (it must already
carry a Developer ID signature, from build-dolphin-macos.sh). Then `codesign --verify --deep
--strict`, and the designated requirement is logged: for the Developer ID build it is the
Electron app's own (`identifier "net.brawlonline.launcher" and anchor apple generic and ...
certificate leaf[subject.OU] = CNM6N64AS4`), which is what lets Squirrel.Mac accept the update.

The DMG, the zip, their blockmaps and `latest-mac.yml` are made by electron-builder, used only
as that tool: `build({ prepackaged: <the signed app>, targets: dmg + zip })` with
electron-builder.json's own settings (`artifactName`, `dmg`, `publish`), `mac.identity` null
(electron-builder signs nothing of the app) and `dmg.sign` with the identity. electron-builder is
already a dev dependency of the launcher; nothing of Electron goes into the package.

Notarization as today's script: with an identity and no `--no-notarize`, the app (zipped with
`ditto`) is notarized and stapled, then the DMG notarized; with `MAC_NOTARY_SUBMIT=<file>` the DMG
is only submitted and `{id, version, file}` written (CI; client-mac-publish.yml waits for Apple).

## Environment and options

The environment of today's script, with the same meaning: `MAC_SIGN_IDENTITY` (unset: an ad-hoc
signature, which never updates itself), `MAC_SIGN_KEYCHAIN`, `APPLE_API_KEY_PATH`,
`APPLE_API_KEY_ID`, `APPLE_API_ISSUER`, `MAC_NOTARY_SUBMIT`.

Options (`node src-tauri/packaging/mac/package.mjs ...` from `launcher/`): `--build`,
`--app-only`, `--out`, `--arch`, `--exe`, `--dist`, `--dolphin`, `--plugins`, `--version`; for test
builds only: `--staging-env <file>` (Resources/staging-env.json: the `PPO_` variables a packaged
launcher reads as if set, so that a launcher started again by LaunchServices stays in test mode),
`--updater-cache-dir <name>` (another `updaterCacheDirName`) and `--no-notarize` (signed with the
identity, not notarized: Gatekeeper refuses it on a player's Mac).

## Taking over from the Electron launcher

The installed Electron launcher (electron-updater's MacUpdater, then Squirrel.Mac) installs the
Tauri zip as any update: MacUpdater picks the zip from `latest-mac.yml`, Squirrel checks the new
app against the running app's designated requirement (the same Team ID and bundle id), and its
ShipIt swaps the bundles once the launcher has quit.

On macOS 11 and later ShipIt then opens the new app by starting
`<app>/Contents/Frameworks/Squirrel.framework/Resources/ShipIt ___launch___ <app path>`: its own
program's path, in the bundle it has just replaced. A bundle without that file is installed and
never started ("posix_spawn: No such file or directory" in ShipIt_stderr.log; seen with the first
test build). The stand-in at that path opens the app it is given (`/usr/bin/open`) and does
nothing else. It is kept in every build: an Electron launcher of any version may be the one that
installs the first Tauri version a player gets.

## The Tauri launcher's own updates

`ppo-main`'s update engine (`crates/main/src/update_engine/mac.rs`) does Squirrel's part itself:
the downloaded zip (sha512 checked) is unpacked with `ditto` into `<updater cache>/installing`,
its one app must pass `codesign --verify --deep --strict -R=<the running app's designated
requirement>`, and a detached `/bin/sh` waits for the launcher's process to end, moves the old
bundle aside, moves the new one in, puts the old one back if that fails, and opens the new app for
a restart (`<updater cache>/install.log`). A launcher running from the DMG or from App
Translocation is refused with Squirrel's message.

## Checked (2026-12-15, the Mac: M4 Max, macOS 27.2.1)

Test builds 0.2.90 and 0.2.91 (Developer ID, not notarized, `--staging-env` with test mode, the
Electron copy's profile and the feed at `http://127.0.0.1:18431/b`), a local feed
(`python3 -m http.server`), a copy of the installed Electron launcher 0.2.46 started with test
mode, a scratch profile, its HOME (and so its updater and ShipIt caches) in scratch and its feed
at `/a`:

- `latest-mac.yml` has the production feed's fields and order (version, files with url, sha512
  and size for the zip then the DMG, path, sha512, releaseDate); the zip is 72 MB (the Electron
  one 149 MB). CI's `check-package-tauri.sh` passes on the unpacked zip.
- Electron 0.2.46 downloaded 0.2.90, installed it by itself after 15 s ("nothing is running"),
  ShipIt swapped the bundles and the stand-in opened the Tauri app 2 s after Electron quit; it
  logged "Auto-update succeeded: version 0.2.90" on the same profile. Quitting Electron with the
  update downloaded installs it without a restart, as before.
- The Tauri 0.2.90 found 0.2.91, staged it (1 s for the signature check), installed it after its
  quit and opened it 3 s after the download ("Auto-update succeeded: version 0.2.91").
