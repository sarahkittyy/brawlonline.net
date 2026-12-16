# CI/CD

GitHub Actions in the monorepo (`sarahkittyy/brawlonline.net`, `.github/workflows/`). Every
workflow runs only on a push to `main` or by hand (`workflow_dispatch`), never on pull requests:
some of the runners are self-hosted. The repository is public, so GitHub-hosted runners (Windows,
arm64 Linux) cost nothing. Nothing here ships: docs
are excluded from every package.

| Workflow | Paths | Runs on | Does |
|---|---|---|---|
| `server.yml` | `server/**` except `server/deploy/**` and `*.md` | sarahvps2 | `cargo build --release` (nice 19, idle IO, `-j 2`, target dir kept in `~/ci-cache/server-target`, cleared above 3 GB), then `sudo pp-release deploy <binaries> <yyyymmdd>-<sha10>`: installs, backs up the database, switches, restarts `pp-accounts`/`pp-mm`, health-checks, rolls back by itself on failure, keeps 3 releases. Binaries equal to the active release's are not redeployed (nothing restarts). |
| `website.yml` | `website/**` except `README.md` | sarahvps2 | Stages `website/` without `*.md`, adds `?v=<sha>` to `script.js`, `style.css` and the video in `index.html` (Cloudflare and browsers cache those for 4 h; `index.html` is not cached), `sudo pp-release website <dir>`, then checks https://brawlonline.net/ serves it. |
| `client.yml` | `dolphin/**`, `launcher/**`, `game-code/**`, `tools/gamecode/**`, `NOTICE`, `.github/scripts/**` | Namespace Linux, Sarah's Mac or Namespace macOS, GitHub-hosted Windows and arm64 Linux (builds), sarahvps2 (publish) | Version `0.2.<run number - 142>` (`0.1.<run number>` up to run 141). Plugin, Dolphin (Linux x86_64 and arm64, Windows, macOS), launcher tests and packages, then `sudo pp-release client <dir>`. |

## client.yml

1. `plugin` (Linux client runner): `tools/gamecode/setup_toolchain.py` (toolchain kept in `$CI_CACHE/toolchains`), `game-code/build.sh` → artifact `plugin`.
2. `linux` (Linux client runner): `stamp-version.sh` (an annotated tag `v<version>` in the CI checkout, so Dolphin reports `Project+ Dolphin v<version>`; Dolphin's `Online::APP_VERSION`; `launcher/release/app/package.json`), `build-dolphin-linux.sh` (ccache and the build tree in `$CI_CACHE`; linuxdeploy + its Qt plugin, pinned by sha256, make an AppDir with the libraries), launcher `npm ci`, `typecheck` and the page's build, the launcher crates' tests (`cargo test --workspace`), `launcher/src-tauri/packaging/linux/package.mjs --build` (the program, its folder and the AppImage, made by electron-builder's AppImage target), `check-package.sh` → artifact `launcher-linux` (`latest-linux.yml`, `*.AppImage`).
3. `windows` (GitHub-hosted `windows-latest`): same stamping, `build-dolphin-windows.ps1` (MSVC, the `ninja-release-x64` preset, ccache 4.14.1 pinned by sha256 with its cache in the Actions cache; the toolset's Visual C++ runtime DLLs that the bundle imports (6 of the 10) are copied beside Dolphin.exe, as Windows doesn't come with them), `launcher/src-tauri/packaging/win/package.mjs` (`--build --folder`: the page, the program and its folder; `--installer`: the NSIS installer, electron-builder's), `check-package.sh`, the crates' tests → artifact `launcher-windows` (`latest.yml`, `*.exe`, `*.exe.blockmap`).
4. `macos` (Apple silicon: Sarah's Mac when it answers, otherwise Namespace `namespace-profile-brawlonline-mac`; `mac-runner` picks, see "Sarah's Mac" below; the repository variable `DISABLE_MACOS` = `true` skips it): the same stamping, `build-dolphin-macos.sh` (native build, Qt from aqtinstall, `macdeployqt`, Developer ID `codesign`) and `launcher/src-tauri/packaging/mac/package.sh` (Developer ID signed, notarized and stapled app; signed and notarized DMG; updater zip; `latest-mac.yml`) → artifact `launcher-mac`. See "macOS" below. A failed or skipped macOS build does not hold back the Linux and Windows release.
5. `publish` (sarahvps2), after `linux` and `windows`: downloads `launcher-linux` and `launcher-windows`, `sudo pp-release client <dir>`, checks `latest.yml` and `latest-linux.yml` on https://brawlonline.net, deletes those two artifacts (they also expire after a day). It does not wait for `macos`.
6. `publish-mac` (sarahvps2), after `macos`: the same for `launcher-mac` (`latest-mac.yml`, the DMG), whenever Apple's notary service is done; then deletes `launcher-mac` and `plugin`. Apple usually answers in minutes, but sometimes holds submissions for hours, so the macOS release can trail the others or be skipped (a notarization still waiting after 40 minutes fails the job).
7. `linux-arm64` (GitHub-hosted `ubuntu-24.04-arm`; the repository variable `CLIENT_LINUX_ARM64_RUNNER` overrides it, `DISABLE_LINUX_ARM64` = `true` skips it): the `linux` job's steps on the arm64 runner. `build-dolphin-linux.sh` takes linuxdeploy and its Qt plugin for the machine's CPU (`uname -m`, each pinned by sha256), Dolphin runs JitArm64 as on macOS and reports platform `linux-arm64`; ccache is in the Actions cache. `package.mjs --build --arch arm64` makes `Brawl-Online-<version>-arm64.AppImage` and `latest-linux-arm64.yml`, which an arm64 launcher's updater reads instead of `latest-linux.yml` → artifact `launcher-linux-arm64`.
8. `publish-linux-arm64` (sarahvps2), after `linux-arm64` only: `sudo pp-release client <dir>` with that one feed, unless the site's `latest-linux-arm64.yml` already names a newer version; checks it and `/downloads/BrawlOnline-arm64.AppImage`, deletes the artifact. Like macOS it never holds back the other platforms nor waits for them: arm64 launchers see an update only once their own build is out, and mm holds arm64 games to that feed (`linux-arm64` in `server/crates/mm/src/versions.rs`).

Concurrency is per job (`client-plugin`, `client-linux`, …, never cancelled while running), not per run: a newer push's builds start as soon as the previous push's same job is done, also while that run's `macos` job still waits for Apple. Each platform's feed is still published in push order. As with any GitHub concurrency group, a job waiting for its turn is replaced (cancelled) by a newer push's, and a run whose `linux` or `windows` job was replaced publishes nothing for Linux and Windows.

The Linux client runner is written in the `plugin` and `linux` jobs; the optional repository variable `CLIENT_LINUX_RUNNER` (a JSON list of labels) overrides both. The default is the Namespace profile `namespace-profile-brawlonline`. On a Namespace runner (runner name `nsc-runner-*`) the jobs install Dolphin's build packages with apt and keep `$CI_CACHE` on the profile's cache volume; on GitHub-hosted `ubuntu-24.04` they install the packages and keep ccache (`linux-ccache-*`) and the game-code toolchain in the Actions cache; on one of our own self-hosted runners they use its image and `$CI_CACHE`.

Namespace bills its runners per minute, a macOS minute at 10 times a Linux one (12 vCPU Mac: $0.18 a minute). Its invoice for 2026-10-09..11-09 was $140.69: about $101 macOS (some $44 of it Oct 9-11, when the job still waited ~45 min for Apple's notary service), $15 Linux and plugin, $15.60 for the two 50 GB cache volumes; after that about $0.80 per macOS build. So macOS builds on Sarah's Mac when it is there (below). GitHub-hosted runners (Windows, arm64 Linux) are free on the public repository; Linux went to Namespace on 2026-10-09 while the repository was private, and GitHub-hosted Linux was as quick then (median 5.1 min for `linux` against Namespace's 4.4; the release waits for Windows, ~10.5 min, either way). Everything only runs when the client paths change, and ccache plus the npm and Cargo caches keep a rebuild short.

`check-package.sh` fails the build if a package contains any `.md`, game files (`.iso`, `.raw`, `.dol`, ...) or `Sys/NetplaySave`, or lacks `LICENSE`, `NOTICE`, the plugin, the Dolphin bundle or Dolphin's `COPYING`.

### What a release contains

- The launcher with `resources/dolphin/` (our Dolphin: Windows `Dolphin.exe` + DLLs + `Sys/`; Linux an AppDir `usr/bin/project-plus-dolphin` with `usr/lib/` and `usr/bin/Sys/`), `resources/plugins/PPOnline.{rel,json}`, `LICENSE`, `NOTICE`.
- No Brawl or P+ files: the launcher downloads P+'s pinned official release at setup and takes the SD card, the launcher DOLs and `Sys/NetplaySave` from it (`launcher/src-tauri/crates/dolphin_install/src/pplus_release.rs`, PPLUS_PORTING.md section 3).

### Updates

The launcher's update feed is electron-builder's generic provider layout at https://brawlonline.net/updates/launcher (`latest.yml`, `latest-linux.yml`, `latest-linux-arm64.yml`, `latest-mac.yml`, the installers and blockmaps). `pp-release client` checks every file a feed names against the feed's size and sha512, installs the files first and the feeds last, keeps the newest 3 versions, and hard-links the current ones to the stable names the website uses: `/downloads/BrawlOnline-Setup.exe`, `/downloads/BrawlOnline.AppImage`, `/downloads/BrawlOnline-arm64.AppImage`, `/downloads/BrawlOnline.dmg`. Installed launchers find the update at start-up (Slippi's flow: download, "restart to update", or install on quit). The bundled Dolphin and plugin update with the launcher: on the next start the launcher reinstalls the newer Dolphin into `<userData>/netplay`. It first checks the bundle against its own `dolphin.json` (files and bytes, as `dolphin-manifest.sh` counted them; more is fine, macOS signing adds some): a bundle short of either (an update that did not finish, bug report #111) is never installed, and Play says to install the launcher again from the website. A complete install of the same version keeps playing.

Cloudflare caches `.exe` (not `.yml` or `.AppImage`) for up to a few hours, so `/downloads/BrawlOnline-Setup.exe` may serve the previous version for a while after a release. That is harmless: the installed launcher updates itself on its first start. The versioned files the feed names are never cached stale (new names each version).

Versions: `0.2.<run number of client.yml - VERSION_FIRST_RUN>` (`VERSION_MINOR` and `VERSION_FIRST_RUN` at the top of `client.yml`: 0.2.0 is run 142; up to run 141 `0.1.<run number>`). A new minor version: set both, `VERSION_FIRST_RUN` to the next run's number. Don't go to 1.x or higher without changing `launcher/src-tauri/crates/dolphin_base/src/brawl_online_build.rs` and `launcher/src/dolphin/brawl_online_build.ts`: they take a Dolphin printing a 0.x version for ours (Project+'s and Slippi's are 2.x/3.x). mm follows the releases by itself: `MM_UPDATE_FEED_DIR` in `mm.env` (the feed folder `pp-release client` publishes to) holds every game to its platform's newest published build, so a game older than that cannot search or ready in a room ("Close Dolphin and update to 0.1.43" in red on the CSS; `docs/rooms-protocol.md`, `hello`). `LATEST_VERSION` in `/etc/ppserver/accounts.env` (written into `user.json`; a Dolphin older than it shows Slippi's "update required") and `MM_MIN_APP_VERSION` in `mm.env` are not touched by CI.

## Runners

### sarahvps2 (production box): server builds and publishing only

Runner `sarahvps2-brawlonline`, labels `self-hosted, linux, x64, sarahvps2, brawlonline`, service `actions.runner.sarahkittyy-brawlonline.net.sarahvps2-brawlonline`, user `brawlrunner` (unprivileged; home `/home/brawlrunner`, runner in `~/actions-runner`). It runs `server.yml`, `website.yml` and `client.yml`'s `publish`, `publish-linux-arm64` and `publish-mac` jobs. Its only sudo rule is `/etc/sudoers.d/brawlrunner` (copy in `server/deploy/sarahvps2/sudoers.d-brawlrunner`):

```
brawlrunner ALL=(root) NOPASSWD: /usr/local/sbin/pp-release
```

`pp-release` (`server/deploy/sarahvps2/pp-release`) only takes source folders under `/home/brawlrunner/actions-runner/_work` (or `/home/debian` for manual use), reads them with the caller's own permissions (`runuser`), validates everything in a root-only staging folder (`/var/tmp/pp-release`) and serialises on `/run/pp-release.lock`. It only restarts `pp-accounts` and `pp-mm`.

Each workflow checks out into its own folder of the shared runner workspace (`srv/`, `web/`). Kept between runs: `/home/brawlrunner/ci-cache/server-target` (cleared above 3 GB), `~brawlrunner/.cargo` and `~brawlrunner/.rustup` (rustup stable, installed by the first server run). About 18 GB of disk were free after setup; check with `df -h /`.

It is the production box (6 cores, little free disk), so the client builds stay on GitHub-hosted runners; don't point `CLIENT_LINUX_RUNNER` at it.

### Namespace (Linux and macOS builds)

Two runner profiles in the Namespace dashboard (https://cloud.namespace.so), each a fresh VM per job, registered with GitHub as self-hosted runners (`runner.environment` is `self-hosted`, the runner name `nsc-runner-<id>`):

| Profile | Machine (2026-10-09) | Used by |
|---|---|---|
| `namespace-profile-brawlonline` | Ubuntu 24.04 x64 (GitHub's runner image: Node, CMake, passwordless sudo), 16 vCPU, 32 GB | `plugin`, `linux` |
| `namespace-profile-brawlonline-mac` | macOS 26 arm64, Xcode 26.4.1 by default, Homebrew, 12 vCPU, 28 GB | `macos` |

Each profile has a 50 GB cache volume (`$NSC_CACHE_PATH`: `/cache` on Linux, `/Volumes/cache` on macOS) that outlives the job; the jobs set `CI_CACHE=$NSC_CACHE_PATH/ci-cache`, so the Dolphin build tree, ccache (5 GB), the game-code toolchain and (macOS) Qt carry over and a rebuild is incremental. The volume is a cache: a job may start with an empty or older one, which only makes it a cold build. The Actions cache works on these runners as well.

### Sarah's Mac (macOS builds)

Runner `sarah-mac` (labels `self-hosted, macOS, ARM64, brawlmac`) on Sarah's MacBook Pro (M4 Max, 14 cores, 36 GB; the Mac in `docs/` test notes), as her own user, in `~/runners/brawlonline` (GitHub's actions-runner; it updates itself). Set up 2026-11-26 with `tools/ci/mac-runner/setup.sh`, which copies `ci`, `supervise.sh` and itself to `~/runners`, links cmake, ninja, ccache and gpg from Homebrew into `~/runners/bin` (jobs get only that and the system's folders on PATH, so Dolphin's CMake doesn't find the rest of Homebrew), writes each runner's `.env` (`CI_CACHE=<runner>/ci-cache`) and `.path`, and loads the LaunchAgent `net.brawlonline.runners` (runs `supervise.sh` while she is logged in).

`~/runners/ci`:

- `ci status`: on or off, at home or not, each runner (running, building) and its disk use.
- `ci on` / `ci off`: the runners run only while on and at home. `off` stops them at once; a job they were running fails (and its signing keychain is deleted).
- At home = the default gateway's MAC address is in `~/runners/state/home-routers` (the network setup ran on; `ci home` adds the current one). On any other network the runners stop by themselves within 10 s, so a Mac away from home never takes a build.
- `ci awake on|off` (default on): `caffeinate -s` while the runners run, so the Mac doesn't sleep on AC power (on battery it sleeps as usual). A sleeping Mac doesn't answer and the build goes to Namespace.
- `ci add <owner/repo> <registration token>`: another repository's runner in `~/runners/<repo name>`, same labels and name, a copy of the runner program only. A personal repository's runners can only be added with a token from its owner, valid one hour. EmissaryRecomp's (`kalomaze/EmissaryRecomp`, token from kalomaze) is `~/runners/emissaryrecomp` since 2026-11-26; its `release.yml` has the same `mac-runner` question with GitHub's `macos-15` as the fallback, takes Python from the Mac (python/python3 in `~/runners/bin` = Homebrew's 3.14), and keeps its build folder in that runner's `ci-cache` (one per SDK and compiler) instead of the encrypted Actions cache.
- `ci log`: `~/runners/supervise.log`; each runner logs to `<runner>/runner.log`.

Fallback: `client.yml`'s `mac-runner` job (GitHub-hosted, free) starts `mac-ping.yml`, whose one job asks for the Mac's labels, and waits up to 90 s for it to start; if it doesn't, it cancels that run and the `macos` job goes to Namespace. GITHUB_TOKEN can't read runner status (that needs admin), hence the ping. The Mac already running an earlier run's job counts as there. `CLIENT_MAC_RUNNER` (JSON labels) skips the question, e.g. `["namespace-profile-brawlonline-mac"]` to keep the Mac out.

Safety: the repository is public, and a self-hosted runner runs whatever a workflow asks of its labels. Every workflow here runs only on pushes to `main` and by hand; a pull request from a fork could still bring a workflow of its own, so Actions requires approval for every outside contributor's runs (`fork-pr-contributor-approval` = `all_external_contributors`, set 2026-11-26). Never approve a fork's run that touches `.github/`. The signing step makes a throwaway keychain and puts it first in her user's search list for the job, then deletes it.

Homebrew stays out of the builds: CMake's `Platform/Darwin.cmake` puts `brew --prefix` (or, without brew, `/opt/homebrew`) first in every `find_*`, and her Homebrew has FFmpeg, which Dolphin linked for frame dumps (the bundle check in `build-dolphin-macos.sh` failed the build: Homebrew paths, macOS 26/27 minimums). Namespace's Mac has no FFmpeg, so no release has it. `~/runners/bin/brew` answers `--prefix` with the empty `~/runners/no-homebrew` and passes everything else to Homebrew; CMake and Ninja come from PyPI (`~/runners/tools`). `python` and `python3` are Homebrew's (3.12+, for the recomp); macOS's own is 3.9.

The Mac builds with a newer SDK than Namespace's (macOS 27.2 against Xcode 26.4.1's 26.4). A library's configure check can find a function that is new in that SDK: the check links it weakly for the macOS 12 deployment target, so it is there on macOS 27 and null on older macOS. libusb's `pipe2` (macOS 27) went into 0.2.12, the first release built on the Mac, and Dolphin crashed at start (SIGSEGV in `libusb_init`) on macOS 26 and older (bug report #366, an M1 on 26.5.1). libusb's CMakeLists now sets `HAVE_PIPE2` off on Apple, and the bundle check fails a build whose Dolphin or dolphin-tool weakly imports anything from libSystem besides `futimens` (macOS 10.13; weak in mGBA).

Measured on the Mac 2026-11-26 (the job's steps by hand in the runner's folders, ad-hoc signed, no notarization): checkout, `npm ci` and the launcher build 25 s, Dolphin 76 s (new build tree, ccache warm), package 21 s; about 2 min against Namespace's median 3.2 min for the whole job. Disk: about 9 GB (Qt 4.8 GB, the checkout with node_modules 2.3 GB, `~/.npm` 0.8 GB, the runner 0.4 GB, the build tree 0.4 GB, other caches 0.2 GB) plus ccache up to its 5 GB. Each release uploads `launcher-mac` (DMG and zip, ~300 MB) from her connection.

### Linux

The Linux Dolphin is built against Ubuntu 24.04's glibc (2.39) either way: it runs on distributions at least that new (SteamOS 3.6+, Ubuntu 24.04+, Debian 13, Fedora 40+, Arch).

### macOS

Namespace `namespace-profile-brawlonline-mac` (Apple silicon), a native build.

- **Dolphin** (`build-dolphin-macos.sh`): Qt 6.6.3 for macOS from Qt's online repository via aqtinstall (the last Qt that runs on macOS 11; 6.7 and later need 12, and Dolphin built with 6.8.3 died at load on Big Sur, bug report #497; deployment target 11.0, Dolphin's own; kept on the cache volume; its `FindWrapOpenGL.cmake` would link the AGL framework, which the macOS 26 SDK no longer has, so `WrapOpenGL_AGL` is preset to OpenGL.framework), Ninja and ccache from Homebrew, Release, `-DENABLE_VULKAN=OFF` (Metal and OpenGL remain; MoltenVK can come later), `-DMACOS_CODE_SIGNING=OFF`. The bundle is renamed to what the launcher runs (`Dolphin.app/Contents/MacOS/Dolphin`, with `dolphin-tool` next to it), `macdeployqt` deploys Qt's frameworks and plugins, and Dolphin's own `Tools/mac-codesign.sh` signs it with the Developer ID (hardened runtime, secure timestamp, Dolphin's entitlements).
- **Launcher** (`launcher/src-tauri/packaging/mac/package.sh`, which runs `package.mjs --build`; its README.md): the app bundle (the release program, `Info.plist`, the resources and `app-update.yml`), then `codesign` signs it inside out (Developer ID, hardened runtime, secure timestamp, `assets/entitlements.mac.plist`); Dolphin.app inside keeps its own signature and entitlements. The app is notarized (`notarytool`, an App Store Connect API key, at most 40 minutes per submission; the log shows the submission ID right after the upload and Apple's status every 30 seconds, so `notarytool info <id>` can look up a slow one) and stapled, `spctl` must accept it, then `--prepackaged` makes the DMG (signed by electron-builder), the updater zip and `latest-mac.yml` from that app. The DMG is notarized too but not stapled (stapling would change it after `latest-mac.yml` recorded its sha512; the app inside carries its own ticket). `pp-release` accepts these names and links the DMG as `/downloads/BrawlOnline.dmg`.
- **Signing in CI.** The step "Signing keychain" decodes `MACOS_SIGNING_P12` into a throwaway keychain (random password, unlocked for the job, first in the search list), exports the identity's SHA-1 as `MAC_SIGN_IDENTITY` and writes the API key to `$RUNNER_TEMP`; the last steps delete both. It runs after `npm ci` and the launcher build. Without the secrets the job fails: the launcher updates itself in place on macOS (`MAC_SELF_UPDATE` in `launcher/src/common/product.ts`; the updater installs a new version only when its signature meets the running app's designated requirement, as Squirrel.Mac does: `launcher/src-tauri/crates/main/src/update_engine/mac.rs`), so an ad-hoc build must never reach the feed. Without `MAC_SIGN_IDENTITY` the two scripts still sign ad-hoc, for local test builds.
- **For players.** Gatekeeper opens the app without a prompt (notarized, Developer ID "Sarah Ohlin"), and the launcher updates itself like on Windows and Linux.
- **Not yet:** Intel Macs (a universal build; Namespace has no Intel Macs), Vulkan via MoltenVK.
- Dolphin also builds when cross-compiled from Linux with osxcross (the fixes are in Dolphin: `ScmRevGen.cmake`, `DolphinInjectVersionInfo.cmake` without PlistBuddy, the hidapi rename), but CI doesn't use that.

### Windows

GitHub-hosted `windows-latest` (Visual Studio 18). It stays on GitHub: Windows runners need a paid Namespace plan, and GitHub's larger (16-core) runners need an organization account. Caches: `.ccache` (key `win-ccache-<run id>`, saved right after the Dolphin build), `node_modules`, Cargo's registry and target folder. Dolphin is configured with `DOLPHIN_MSVC_PCH=OFF` (our option in `dolphin/Source/PCH/CMakeLists.txt`, default ON): `pch.h` is still force-included (`/FI`) into the 746 `use_pch` compiles, but as an ordinary header, without `/Yu`, which ccache cannot cache. With Dolphin's precompiled header a rebuild took about 35 minutes even with ccache hitting 99.9% of what it could cache, since those 746 of ~2,000 compiles always ran. Now all of them are cacheable; a build from a cold cache (or after a change to a header most files include) is slower than with the precompiled header.

## Verified end to end (2026-10-08)

- Server: run `server #1` deployed `20261008-618d212ddc` (backup, switch, restart, health check); `server #2` built the same binaries and changed nothing. Later pushes deployed by themselves.
- Client `#12` published 0.1.12, `#13` 0.1.13 (Linux and Windows, feeds checked by `pp-release` against sha512). The NSIS installer and the AppImage contain no `.md`, no game files, `LICENSE`, `NOTICE`, the plugin and the Dolphin bundle (Qt libraries bundled on Linux).
- On a Windows PC: 0.1.12 installed silently (`/S`, per user), started with a temporary profile (`PPO_TEST_MODE=1`, `PPO_USER_DATA_DIR`); it installed its Dolphin into the profile, downloaded P+ v3.2.0 (1.86 GB, sha256 verified, 2.5 min), extracted the SD card, both launcher DOLs (identical to a local P+ install's) and the 12 files of `Sys/NetplaySave`, deleted the zip, and showed the progress on Slippi's Play button. After 0.1.13 was published, its update check downloaded `Brawl-Online-Setup-0.1.13.exe`, "install update" ran the installer and restarted the launcher; the next start logged `Auto-update succeeded: version 0.1.13`, replaced the profile's Dolphin 0.1.12 with 0.1.13, put the save template back into `Sys/` and kept the P+ files. Then uninstalled (`/S /currentuser`).

- Namespace (2026-10-09, a test copy of `client.yml` on a throwaway branch, no publishing): `plugin` 1.5 min and `linux` (cold cache) 5.5 min on `namespace-profile-brawlonline`; `macos` built Dolphin in 4 min (cold) and signed it on `namespace-profile-brawlonline-mac`, but Apple's notary service hadn't answered after 40 minutes, so its package was not finished. macOS CI has not notarized a build end to end yet.

## Secrets and settings

### Windows signing

The Windows build is unsigned until the repository variable `WIN_SIGN_ACCOUNT` is set; then the windows job signs it with Azure Artifact Signing (formerly Trusted Signing) through electron-builder's `win.azureSignOptions`, passed on the command line from the variables below (`launcher/electron-builder.json` stays unchanged, so local and staging builds stay unsigned). Signed: `Brawl Online.exe` and every `.exe` under `resources` (`Dolphin.exe`, `DolphinTool.exe`) by the step "Sign the package's programs" (electron-builder does not sign a prepackaged folder's programs; the same account, profile and `TrustedSigning` module), then `elevate.exe`, the installer and its uninstaller by electron-builder; not the DLLs (`win.signExts` would add them, one signing call each). `gc-driver-install.exe` already carries Slippi's signature. "Check the signatures" fails the job when any of those exes is not validly signed by `WIN_SIGN_PUBLISHER`. Unsigned builds were flagged by Windows Defender's cloud model as `Trojan:Win32/Bearfoos.A!ml` on 2026-11-26, the day of launcher 0.2.11 and EmissaryRecomp 0.7.0-0.7.2 (Discord #general and #support; which file was not reported); an unsigned file with a new hash every release has no reputation of its own.

| Kind | Name | Value |
| --- | --- | --- |
| variable | `WIN_SIGN_ACCOUNT` | the Artifact Signing account's name (turns signing on) |
| variable | `WIN_SIGN_ENDPOINT` | the account's regional endpoint, e.g. `https://eus.codesigning.azure.net/` (East US) |
| variable | `WIN_SIGN_PROFILE` | the Public Trust certificate profile's name |
| variable | `WIN_SIGN_PUBLISHER` | the certificate's subject CN exactly (for an individual's identity validation, the person's legal name) |
| secret | `AZURE_TENANT_ID`, `AZURE_CLIENT_ID`, `AZURE_CLIENT_SECRET` | an Entra app registration with the "Artifact Signing Certificate Profile Signer" role (formerly "Trusted Signing Certificate Profile Signer") on the account |

Setting it up, once (Microsoft's quickstart: https://learn.microsoft.com/en-us/azure/artifact-signing/quickstart). An individual developer must be in the United States or Canada; free, trial and sponsored Azure subscriptions don't work (pay-as-you-go does). Basic is $9.99 a month per account (5,000 signatures; each launcher release signs under 10 files, each recomp release about 8), billed in full from the day the account is made, so make it when you are ready to verify.

1. **Azure account and billing.** At https://portal.azure.com, sign in and make a pay-as-you-go subscription. Cost Management + Billing > the billing account must be of type **Individual**, with your legal name and address exactly as on your ID: the identity validation copies them from there (read-only), and the certificate shows your name and your city, state and country.
2. **Resource provider.** Subscriptions > your subscription > Settings > Resource providers > `Microsoft.CodeSigning` > Register (until it says Registered).
3. **Account.** Search for **Artifact Signing Accounts** > Create: a new resource group (e.g. `brawlonline-signing`), an account name (3-24 letters and digits, globally unique, starting with a letter; this is `WIN_SIGN_ACCOUNT`), a region (East US's endpoint is `https://eus.codesigning.azure.net`: `WIN_SIGN_ENDPOINT`; the endpoint must be the account's region's, or signing fails with 403), pricing **Basic**.
4. **The role to verify yourself.** The account > Access control (IAM) > Add role assignment > **Artifact Signing Identity Verifier**, to your own user (you also need at least Reader on the subscription, which an owner has). Without it New identity is greyed out.
5. **Identity validation.** The account > Identity validations > switch Organization to **Individual** > New identity > **Public**. Check the prefilled name and address and the **Certificate subject preview**, then Create. The status goes In Progress, then **Action Required**: click your name, open the link under "Please complete your verification here", sign in with the same email, choose the trusted ID verifier (AU10TIX): an email PIN, your phone number, then a QR code that takes your phone through photos of your ID (passport, driver's licence or state ID) and a face check. Then add the Verified ID to **Microsoft Authenticator** (install it on your phone first), scan the "Present your Verified ID" QR code and Share. After "Verification Successful" the status becomes **Completed**, usually within minutes (organizations take 1-30 business days). Proof of address (a utility bill or bank statement from the last 3 months) may be asked for. A validation expires: renew it from 60 days before (1-20 business days), or certificates stop renewing.
6. **Certificate profile.** The account > Certificate profiles > Create > **Public Trust**: a name (5-100 characters; `WIN_SIGN_PROFILE`), Verified CN and O = your completed validation. Its subject's CN (your validated legal name) is `WIN_SIGN_PUBLISHER`, exactly.
7. **The signer for CI.** Microsoft Entra ID > App registrations > New registration (`brawlonline-ci-signing`; account type single tenant; no redirect URI). Its Overview gives the Application (client) ID (`AZURE_CLIENT_ID`) and Directory (tenant) ID (`AZURE_TENANT_ID`); Certificates & secrets > New client secret (up to 24 months; its Value is `AZURE_CLIENT_SECRET`, shown once). Then the signing account > Access control (IAM) > Add role assignment > **Artifact Signing Certificate Profile Signer** > the app registration. Owner or Contributor can't sign; only this role can. A second app registration for kalomaze/EmissaryRecomp (below), so either secret can be revoked alone.
8. **GitHub.** sarahkittyy/brawlonline.net > Settings > Secrets and variables > Actions: the three secrets, then the four variables (`WIN_SIGN_ACCOUNT` last: it turns signing on). The next push signs; check the windows job's "Check the signatures" lines.

Certificates are valid 72 hours and renewed daily; signatures carry Microsoft's timestamp (`http://timestamp.acs.microsoft.com`), so a signed file stays valid after its certificate expires. The subject (from the validation) stays the same, which is what the updater compares. electron-builder signs through Microsoft's older `TrustedSigning` PowerShell module (0.5.8, still on the PowerShell Gallery); the recomp's workflow uses its successor `ArtifactSigning` (`Invoke-ArtifactSigning`). Client secrets expire: make a new one and replace `AZURE_CLIENT_SECRET` before then, or the job fails.

Once one signed launcher is out, keep signing on: `package.mjs` writes `publisherName` into `app-update.yml` and the launcher's updater installs only updates signed by that publisher, so an unsigned release afterwards would not install for anyone on a signed build (the job fails rather than build without one of the settings). Changing the publisher name means a release signed with both is needed first (`publisherName` takes a list).

A `.pfx` certificate works instead of Azure: repository secrets `WIN_CSC_LINK` (base64 of the `.pfx`, or an https URL) and `WIN_CSC_KEY_PASSWORD`, which the job passes as `CSC_LINK`/`CSC_KEY_PASSWORD` (`"signAndEditExecutable"` is already `true` in `launcher/electron-builder.json`).

EmissaryRecomp's Windows zip is built and released by the recomp's own CI (kalomaze/EmissaryRecomp `.github/workflows/release.yml`, step "Sign (Windows)", recomp 435d0a0; its `docs/releases.md` "Signing"): with the same four variables and its own app registration's three secrets there, it signs `WiiCompiled.exe` and every unsigned DLL of the download (`engine_usa.dll`, `engine_usa_v2.dll`, `SDL3.dll`, ...) before `manifest.json` takes their SHA-256s. Only that repository's owner (kalo) can add secrets and variables, and anyone with write access there could then sign files as you. Unset, the recomp stays unsigned; the launcher doesn't check its signature, so turning it off later breaks nothing.

macOS (Apple Developer Program, the `macos` job):

| Secret | Value |
|---|---|
| `MACOS_SIGNING_P12` | base64 of a `.p12` with the Developer ID Application certificate, its private key and Apple's Developer ID intermediate |
| `MACOS_SIGNING_P12_PASSWORD` | the `.p12`'s password |
| `APPLE_API_KEY_P8` | the text of the App Store Connect API key (`AuthKey_<id>.p8`, Developer role) |
| `APPLE_API_KEY_ID` | its key ID |
| `APPLE_API_ISSUER` | the issuer ID shown above the team keys |

The certificate's private key was made on the Mac and lives in its login keychain (`codesign --sign "Developer ID Application: …"` works there for any app; `xcrun notarytool … --keychain-profile notary` uses the stored API key). The certificate (team `CNM6N64AS4`, issued by Apple's G2 Developer ID CA) expires on 2031-09-17: make a new one from a new CSR, import it on the Mac, and replace `MACOS_SIGNING_P12` and its password. Revoking the API key in App Store Connect only stops notarization; make a new key and replace the three `APPLE_API_*` secrets.

Repository variables (optional, none set): `CLIENT_LINUX_RUNNER` (JSON list of labels, overrides the default in `client.yml`), `DISABLE_MACOS` (`true` skips the macOS job).

Artifacts: the account's free Actions storage is 500 MB and shared with other repositories; the client artifacts (~400 MB per run) live at most a day and are deleted by `publish` and `publish-mac` right after use.
