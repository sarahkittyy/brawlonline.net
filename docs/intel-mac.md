# Intel Macs (x86_64)

What it takes to ship the launcher, its Dolphin and EmissaryRecomp to Intel Macs beside the Apple silicon builds.
"Today" is the state before this work: launcher 0.2.77, EmissaryRecomp v0.7.40 (2026-12-27).

## What was found

| Part | Today | Apple silicon only because of |
| --- | --- | --- |
| Launcher program (`launcher/src-tauri`) | `package.mjs --arch arm64` | only CI's argument: `package.mjs` and `package.sh` already take `x64` (`x86_64-apple-darwin`), and the crates have no arm64-only code on macOS |
| Bundled Dolphin | `build-dolphin-macos.sh <version> <out> arm64` | only CI's argument: the script takes `x86_64`, Qt 6.6.3's macOS package is universal, and x86_64 uses Dolphin's Jit64, as on Windows and Linux |
| EmissaryRecomp | `tools/release-macos.sh`, one arm64 program | a check for an arm64 host. The runtime's CMake already has `MKW_PLATFORM_MACOS_X86_64`, and `tools/build.py` knows the `osx-x64` .NET SDK |
| CI | `client.yml` job `macos`; EmissaryRecomp's `release.yml` matrix entry `macos` | one job, on arm64 runners (Sarah's Mac, or Namespace; `macos-15` for EmissaryRecomp) |
| Publishing | `client-mac-publish.yml`, `mac_publish.py`: artifacts `mac-notary` and `launcher-mac`, feed `latest-mac.yml` | the names are constants |
| Production publisher | `pp-release client` | its `FEED_RE` refuses any other feed name (its `ART_RE` takes `-x64` files) |
| Updater | `rules::channel_name("darwin", *)` is `latest-mac` | every Mac reads the one feed; an Intel Mac filters the arm64 files out and finds nothing |
| Launcher's EmissaryRecomp download | `asset_pattern("darwin", "x64")` is `None` | an explicit arm64 check: "no release for this computer" |
| mm (`versions.rs`), core (`User.h`) | platform `mac` for every Mac | the feed a game is held to would be the other architecture's |
| Website | "macOS", noted "Apple Silicon" | no Intel link; a browser's user agent says "Intel" on every Mac |

Signing and notarization do not depend on the architecture: the same Developer ID, entitlements, hardened runtime and
App Store Connect key. Minimum macOS stays 11.0 for the launcher and Dolphin, 12.0 for EmissaryRecomp.


## Design

Separate x86_64 builds, not universal ones, as arm64 Linux is separate from x86_64 Linux:

- Apple silicon downloads keep their size, names and feed, and never wait for the Intel build (nor for its notarization).
- EmissaryRecomp cannot be universal without a second full build anyway: its CMake takes one architecture per folder.

| | Apple silicon (unchanged) | Intel |
| --- | --- | --- |
| DMG | `Brawl-Online-<v>-arm64.dmg` | `Brawl-Online-<v>-x64.dmg` |
| Update zip | `Brawl-Online-<v>-arm64-mac.zip` | `Brawl-Online-<v>-x64-mac.zip` |
| Feed | `latest-mac.yml` | `latest-mac-x64.yml` |
| Website's stable name | `BrawlOnline.dmg` | `BrawlOnline-x64.dmg` |
| Actions artifacts | `launcher-mac`, `mac-notary` | `launcher-mac-x64`, `mac-notary-x64` |
| Platform told to mm | `mac` | `mac-x64` |
| EmissaryRecomp | `EmissaryRecomp-<tag>-macOS.tar.gz` | `EmissaryRecomp-<tag>-macOS-x64.tar.gz` |
| Its `manifest.json` key | `macos` | `macos-x64` |

electron-builder calls the feed `latest-mac.yml` whatever the architecture; `package.mjs` renames the Intel one.
The EmissaryRecomp name must not end in `-macOS.tar.gz`: released launchers and mm find the arm64 download by that ending.

An x64 launcher running under Rosetta reads `latest-mac.yml`, so its next update is the native one.

EmissaryRecomp on x86_64 needs x86-64-v3 (AVX2: Haswell, 2013). Nearly every Mac that runs macOS 12 has it; the 2013 Mac
Pro does not. The launcher checks the processor and offers Dolphin there, as on Linux.

Dolphin's x86_64 build leaves out FFmpeg (`ENCODE_FRAMEDUMPS=OFF`; no macOS release has it): on an Intel Mac Homebrew is
in `/usr/local`, where CMake always looks, and its FFmpeg would be linked by a path other Macs don't have.

In EmissaryRecomp's release the package job waits for the Intel build (its matrix entry), but releases without the Intel
download when that build fails. If it proves slow, `DISABLE_MACOS_X64` = `true` there leaves it out.

## CI runners

GitHub-hosted, checked 2026-12-27 in GitHub's runner reference: `macos-15-intel` and `macos-26-intel` (4 cores, 14 GB of
memory, 14 GB of disk, free for public repositories). `macos-13` is gone. GitHub has said x86_64 macOS runners end in
autumn 2027.

| Runner | For | Against |
| --- | --- | --- |
| `macos-26-intel` (the default here) | free, native, clean, no one's machine, runs what it builds | slow without a warm ccache; 14 GB of disk; ends in 2027 |
| A self-hosted Intel Mac | keeps its build tree; can play a match | must be on; signing secrets and, for EmissaryRecomp, the game's code reach it |
| Cross-build on the Apple silicon Mac | fast; works after 2027 | Namespace bills it; holds the Mac's queue; cannot run the result without Rosetta |

`CLIENT_MAC_X64_RUNNER` (JSON labels) overrides the default and `DISABLE_MACOS_X64` = `true` skips the job, as
`CLIENT_LINUX_ARM64_RUNNER` and `DISABLE_LINUX_ARM64` do. When GitHub's Intel runners end, the job can move to an Apple
silicon one: `build-dolphin-macos.sh` and `package.mjs` take the architecture as an argument.

## Order of a first release

1. Install the new `server/deploy/sarahvps2/pp-release` on sarahvps2. The old one refuses `latest-mac-x64.yml`: until then
   the Intel publish fails (the Apple silicon one does not) and the build waits in its artifacts.
2. Deploy mm with `mac-x64` in its feeds. An older mm treats it as a platform it does not know, held to the oldest feed.
3. Merge the launcher and CI change; the next client run builds both.
4. Release EmissaryRecomp with its Intel download. Until then an Intel launcher says the release has no download for this
   computer and plays with Dolphin.
5. Publish the website's Intel link once `/downloads/BrawlOnline-x64.dmg` exists.

EmissaryRecomp sends `mac` from an Intel Mac until its `brawl_online.lock` names a core with `mac-x64`.

## Mobile work this must not clash with

- `User.h`: iOS is tested before macOS, so an x86_64 Simulator build still reports `ios`. EmissaryRecomp's
  `tools/ios/brawl-online-core-ios.patch` patches the core: check that it still applies when the lock moves.
- `asset_pattern` and the update feed are shared code, but iOS never downloads the engine and Android is `android`.
- The mobile workflows do not use `client.yml`, `client-mac-publish.yml` or the names above.

## Tried on an Intel Mac (2026-12-27)

A 4-core i5-1038NG7 with Iris Plus graphics, macOS 26.6, Xcode 26.4, everything signed ad hoc:

- `build-dolphin-macos.sh … x86_64`: 25 to 32 minutes without ccache. The bundle passed the script's checks.
- `package.mjs --arch x64`: DMG and zip of about 80 MB each, and `latest-mac-x64.yml`.
- EmissaryRecomp's `release-macos.sh`: 24 to 40 minutes from nothing. The download is 77 MB.
- The packaged launcher, in test mode with a profile of its own and no account:
  - It installed its bundled Dolphin and started Project+ v3.2.1 in it. A Versus match against a CPU held 59.9 frames per
    second.
  - It installed EmissaryRecomp from a local folder (`PPO_EMISSARY_RELEASES`) and started Project+ in it. A match on
    Battlefield ran at 58.7 frames per second.
  - It updated itself from 0.2.90 to 0.2.91 from a local server (`PPO_UPDATES_URL`), started again and installed the new
    version's Dolphin. An ad hoc signature never accepts another build as its update, so both test builds were signed
    with the bundle id as their designated requirement.

EmissaryRecomp needs its commit "Low graphics preset on a first start with an Intel Mac's own graphics": before it, a
first start took High, and a match ran at 38 frames per second.

Both games leave a draw out while its shader is compiled, on every platform. Metal on Intel graphics compiles slowly, so
a new install shows it longest:

- EmissaryRecomp (0.6 s for a pipeline, 6 at a time): the first character select has no icons for about a second. From
  the second start nothing is missing.
- Dolphin compiled one shader at a time: the first match had no stage or fighters for 5 to 10 seconds. On Intel graphics
  the default is now by the processor's threads (4 of them on this Mac), and both are there when the countdown ends. A
  number set in `GFX.ini` (`ShaderCompilerThreads`) is kept, and every other GPU keeps one. A dual-core Mac (4 threads)
  still gets one.

Metal stays Dolphin's default: with its shaders cached the worst frames of two 46-second stretches were 53 and 34 ms, and
223 and 123 ms with OpenGL. Both held 60 frames per second. Fullscreen did too.

Emissary matches that stayed on the stage select's fade came from a test hook, `BRAWL_QUICK_MATCH`, which replaces the
stage once the match has begun: with Lylat Cruise selected it froze 7 of 7 times, and 0 of 5 without the hook. With other
stages it never froze, with or without the hook.

Minimum macOS in the built files (`otool -l`): 11.0 in Dolphin, its tool and its Qt; 12.0 in EmissaryRecomp and libpng.

Not tried: the workflows, Developer ID signing and notarization, an online match, a Mac without AVX2 (the message has
unit tests), an Intel Mac with AMD graphics, Rosetta, macOS older than 26.
