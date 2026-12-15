# The Tauri launcher's Linux package

`package.mjs` makes what electron-builder makes of the Electron launcher on Linux: one AppImage per
architecture with the same name, desktop entry, update files and Steam wrapper, so that an installed
launcher updates itself into it and the website's download stays the same kind of file.

    cd launcher
    node src-tauri/packaging/linux/package.mjs --build --arch x64     # or arm64, on an arm64 machine

`--build` builds the page and its bridge (webpack, production, into `<out>/dist`) and the program
(`cargo build --release -p brawl-online-launcher`, `PPO_PACKAGED=1`), then makes the folder and the
AppImage. `--folder` and `--appimage` do one half. `--version` stamps another version (the page, the
program and the feed file); the bundled Dolphin must be of the launcher's version for a release
(`bundled_dolphin.rs`), so CI stamps both as it does today. The other options are listed at the top
of the script.

## What it makes

In `<out>` (default `release/build/tauri-linux`): `linux-unpacked/` (`linux-arm64-unpacked/`),
`Brawl-Online-<v>-x86_64.AppImage` (`-arm64.AppImage`) and `latest-linux.yml`
(`latest-linux-arm64.yml`), the feed file in electron-builder's format (version, files with url,
sha512, size and blockMapSize, path, sha512, releaseDate).

The AppImage is electron-builder's own AppImage target run on the prepackaged folder: its runtime,
its `AppRun` (which honours `APPIMAGE_EXIT_AFTER_INSTALL`, as electron-updater's install on quit
needs), the embedded block map, `brawl-online-launcher.desktop` from electron-builder.json
(`Name=Brawl Online`, `StartupWMClass=Brawl Online`, `MimeType=x-scheme-handler/brawlonline;`,
`Categories=Game;`), the icons and `.DirIcon`. Inside:

- `brawl-online-launcher`: the Steam wrapper, linux-steam-wrapper.js's own text, with the glibc check
  and the choice of WebKitGTK (below) before its last line. `brawl-online-launcher.bin`: the program.
- `resources/`: electron-builder.json's extraResources (LICENSE, NOTICE, `assets`, `dolphin`,
  `plugins`), the page in `dist/renderer` and its bridge in `dist/tauri/bridge.js` (where env.rs and
  `ppo-platform` look in a packaged build), and `app-update.yml` (generic feed
  `https://brawlonline.net/updates/launcher`, `updaterCacheDirName: brawl-online-launcher-updater`).
- `usr/lib/<x86_64|aarch64>-linux-gnu/`: the copy of WebKitGTK (below).

electron-builder is given only what differs from electron-builder.json (it reads the file itself and
joins arrays, so the file given again would list the scheme twice in the desktop entry).

## WebKitGTK

The program's window is WebKitGTK 4.1 (`libwebkit2gtk-4.1.so.0`), which a Linux system may or may not
have:

| System | glibc | WebKitGTK 4.1 by default |
| --- | --- | --- |
| Ubuntu 24.04 desktop | 2.39 | yes (2.48 at release, kept updated) |
| Ubuntu 22.04 | 2.35 | no (4.0 only); and the bundled Dolphin needs glibc 2.38, so 22.04 does not run today's launcher either (see glibc below) |
| Fedora Workstation 41/42 | 2.40/2.41 | not on every edition; `webkit2gtk4.1` in the repositories |
| Arch | current | only when some installed package needs it (`webkit2gtk-4.1`) |
| SteamOS 3.x (Steam Deck) | 2.39+ | no, and a package added with pacman is removed by the next SteamOS update |

So the AppImage carries a copy and uses it only when the system has none: the wrapper asks
`ldconfig -p` for `libwebkit2gtk-4.1.so.0` of the AppImage's architecture. With the system's, nothing
changes (it matches the system's GTK, drivers and theme and gets the system's security updates).
Without, the wrapper puts the copy first (`LD_LIBRARY_PATH`, GIO's modules, GDK-Pixbuf's loaders,
GTK's schemas, GStreamer's plugins and scanner, a GStreamer registry of its own in
`~/.cache/brawl-online-launcher`), and starts the program in `$APPDIR/usr`: WebKit starts its helper
programs from the folder it was built for, `/usr/lib/<triplet>/webkit2gtk-4.1`, which the copy names
`././/lib/<triplet>/webkit2gtk-4.1` (the same length; Tauri's own AppImage does the same through
linuxdeploy-plugin-gtk). `PPO_WEBKIT=system` or `PPO_WEBKIT=bundled` decides instead (to try one or
the other, or to go back when one fails on a player's system).

The copy is the build machine's WebKitGTK (CI: Ubuntu 24.04) with what it needs, except what every
system has and must be its own: the AppImage project's excludelist (glibc, libstdc++, GL, EGL, X11,
libxcb, Wayland's client, ALSA, fontconfig, freetype, harfbuzz, ...) and what the system's Mesa or
NVIDIA driver loads (LLVM, xcb's DRI, GLX, Present, Sync, XFixes and RandR libraries, zstd, elf,
the DRM helpers), plus libudev, libsystemd and libdbus-1. Cairo's xcb-render and xcb-shm and
Wayland's server, cursor and EGL libraries are copied (containers without GTK lacked them). Bare
containers also lack excludelist libraries every desktop has (libgpg-error, libcom_err, libGLESv2);
the tests below install them. About 220 MB unpacked, 117 libraries (WebKit 98 MB, JavaScriptCore 31 MB, ICU's data
31 MB); the AppImage grows from 125 MB to 200 MB (arm64) / 210 MB (x64). It
carries GTK 3, GStreamer with the plugins for the page's sounds (WAV through `<audio>` and Web
Audio; PulseAudio and ALSA output, which PipeWire systems serve), glib-networking (TLS) and the
dconf settings backend. Not: video codecs (the blog's MP4s need the system's WebKitGTK).

The launcher's children do not get the copy: `linux::host_command` starts xdg-open, xdg-email and
the trash programs without its variables and in the folder the launcher was started from (else the
home folder), and Dolphin's environment drops the AppImage's folders from `LD_LIBRARY_PATH`
(ppo-dolphin-base's app_image_env). Dolphin still inherits `GIO_MODULE_DIR`, `GDK_PIXBUF_MODULE_FILE`
and the GStreamer variables, which only matter to a program that loads GIO modules, GDK-Pixbuf or
GStreamer (Dolphin does not); app_image_env could drop them too.

Without a copy (`--no-webkit-bundle`) and without the system's, the wrapper says what to install (a
zenity or kdialog dialog, else a notification) and ends with 127.

## glibc

Built on Ubuntu 24.04, the program needs glibc 2.39 and the bundled Dolphin 2.38 (the shipped
Electron launcher's Dolphin already needs 2.38). `package.mjs` reads the newest `GLIBC_2.x` the
program and Dolphin's programs ask for (`objdump -T`) and the wrapper compares it with
`getconf GNU_LIBC_VERSION`: on an older system (Ubuntu 22.04, Debian 12) it says which systems run
the launcher, the same way as the WebKitGTK message, and ends with 127, where the loader's
"GLIBC_2.39 not found" would otherwise be all there is. The two messages are new text a player sees
and are not translated.

The renderer: WebKitGTK draws through DMA-BUF buffers since 2.42, which leaves the window blank or
crashes on NVIDIA's own driver; with that driver loaded the program sets
`WEBKIT_DISABLE_DMABUF_RENDERER=1` (`linux::prepare`). Without a GPU it may use (no DRM render node
it can open: a VM, WSL, a container) Mesa's llvmpipe paints, and WebKit's Skia GPU painting of the
page's shadows through it is slow (Settings scrolled at 14 to 24 frames a second in WSLg, Electron
at 60); there the program sets `WEBKIT_SKIA_ENABLE_CPU_RENDERING=1` (about 53). GTK is asked for X11 first (Electron 34 draws
through XWayland too), Wayland when there is no X server; `GDK_BACKEND` set by the player wins.

## Building

Ubuntu 24.04 (x64, or arm64 for the arm64 AppImage), with:

    sudo apt-get install -y --no-install-recommends build-essential curl git pkg-config file \
      libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev libjavascriptcoregtk-4.1-dev \
      libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev \
      glib-networking gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-alsa \
      librsvg2-common dconf-gsettings-backend libglib2.0-bin squashfs-tools libfuse2t64

(`objdump`, for the glibc check, comes with build-essential's binutils.) Node 24 and `npm ci` in `launcher/` (`--ignore-scripts` is enough: nothing native is built), Rust
from rustup. The rank badges (`tools/rank-badges/fetch_badges.sh`) as for every launcher build.

## Updates

The program's update engine (crates/main `update_engine`) is electron-updater's AppImageUpdater:
it downloads the feed's AppImage into the updater's cache, checks its sha512, and on quit (or at once
for "Restart and update") moves it over `$APPIMAGE` and starts it with `APPIMAGE_SILENT_INSTALL` (and
`APPIMAGE_EXIT_AFTER_INSTALL` for the install on quit, which electron-builder's AppRun answers by not
starting the program). The Electron launcher installs this AppImage the same way: nothing in it is
specific to Electron. The file keeps the installed file's name (`appimage_name.ts`'s
keepAppImageName), so a `Brawl-Online-0.2.48-x86_64.AppImage` holds 0.2.49 after the update, as it
does with the Electron launcher today.

The restart starts the new AppImage while the old launcher is still quitting. Chromium's single
instance lock lets it through (a quitting browser answers a later start with "shutting down"); the
port's lock does the same on Linux (`single_instance.rs`, set from `life::quit`), else the new
launcher handed its command line to the quitting one and ended, and nothing was left running.

## Tested (2026-12-15)

arm64 AppImage (built in Ubuntu 24.04 in Docker on a Mac) under Xvfb in containers, the page probe
reading the page, sound decoding, TLS and WebGL: Ubuntu 24.04 with WebKitGTK (the system's used) and
without WebKitGTK or GTK (the copy), Debian 13 and Fedora 42 without (the copy), Fedora 42 with
`webkit2gtk4.1` (the system's): the page loaded in all five. Ubuntu 22.04: the glibc message, exit 127.
x64 AppImage in WSLg (Ubuntu 24.04): the page, sign-in carried both ways between Electron 0.2.48 and
the Tauri launcher through the Secret Service, the localStorage carry-over, second starts with a link
and a `.brep`, the file manager's ShowItems, and both updates (Electron 0.2.48 to Tauri 0.2.49, Tauri
0.2.51 to 0.2.52) from a local feed. Details: UNIX_BUILD.md, "Linux, round four". Not tried: a Steam
Deck, a real GPU (NVIDIA or Mesa), a Wayland desktop, KDE.
