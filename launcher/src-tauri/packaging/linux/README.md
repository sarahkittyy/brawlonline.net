# The launcher's Linux package

`package.mjs` makes one AppImage per architecture, with the file name, desktop entry, update files
and Steam wrapper an installed launcher updates from and the website offers.

    cd launcher
    node src-tauri/packaging/linux/package.mjs --build --arch x64     # or arm64, on an arm64 machine

`--build` builds the page and its bridge (webpack, production, into `<out>/dist`) and the program
(`cargo build --release -p brawl-online-launcher`, `PPO_PACKAGED=1`), then makes the folder and the
AppImage. `--folder` and `--appimage` do one half. `--version` stamps another version (the page, the
program and the feed file); the bundled Dolphin must be of the launcher's version for a release
(`bundled_dolphin.rs`), so CI stamps both. The other options are listed at the top of the script.

## What it makes

In `<out>` (default `release/build/tauri-linux`): `linux-unpacked/` (`linux-arm64-unpacked/`),
`Brawl-Online-<v>-x86_64.AppImage` (`-arm64.AppImage`) and `latest-linux.yml`
(`latest-linux-arm64.yml`), the feed file in electron-builder's format (version, files with url,
sha512, size and blockMapSize, path, sha512, releaseDate).

The AppImage is made by electron-builder, the packaging tool: its own AppImage target run on the
prepackaged folder, with its runtime, its `AppRun` (which honours `APPIMAGE_EXIT_AFTER_INSTALL`, as
the update engine's install on quit needs), the embedded block map, `brawl-online-launcher.desktop`
from electron-builder.json (`Name=Brawl Online`, `StartupWMClass=Brawl Online`,
`MimeType=x-scheme-handler/brawlonline;`, `Categories=Game;`), the icons and `.DirIcon`. Inside:

- `brawl-online-launcher`: the Steam wrapper, linux-steam-wrapper.js's own text, with the glibc check
  and the choice of WebKitGTK (below) before its last line. `brawl-online-launcher.bin`: the program.
- `resources/`: electron-builder.json's extraResources (LICENSE, NOTICE, `assets`, `dolphin`,
  `plugins`), the page in `dist/renderer` and its bridge in `dist/tauri/bridge.js` (where env.rs and
  `ppo-platform` look in a packaged build), and `app-update.yml` (generic feed
  `https://brawlonline.net/updates/launcher`, `updaterCacheDirName: brawl-online-launcher-updater`).
- `usr/lib/<x86_64|aarch64>-linux-gnu/`: the copy of WebKitGTK (below).

electron-builder is given only what differs from electron-builder.json (it reads the file itself and
joins arrays, so the file given again would list the scheme twice in the desktop entry). Nothing is
signed: electron-builder does not sign AppImages.

## WebKitGTK

The program's window is WebKitGTK 4.1 (`libwebkit2gtk-4.1.so.0`), which a Linux system may or may not
have:

| System | glibc | WebKitGTK 4.1 by default |
| --- | --- | --- |
| Ubuntu 24.04 desktop | 2.39 | yes (2.48 at release, kept updated) |
| Ubuntu 22.04 | 2.35 | no (4.0 only); and the bundled Dolphin needs glibc 2.38, so 22.04 cannot run the launcher anyway (see glibc below) |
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
the DRM helpers), plus libudev, libsystemd and libdbus-1. Of those, the copy needs libelf (libdw, which
GStreamer needs) and libzstd (libdw, libtiff), which NixOS's `appimage-run` lacks (its library list is
the excludelist's, which has neither); the launcher stopped there at start ("libelf.so.1: cannot open
shared object file", 0.2.57). It also needs libsystemd (WebKit and JavaScriptCore log to the journal
with it, PulseAudio's client links it), which a system with another init lacks (Void, Artix, Gentoo with
OpenRC; "libsystemd.so.0: cannot open shared object file", 0.2.64, GitHub issue #105); the library does
not need systemd to run. So the three are copied as well, each in `fallback/<name>/`, a folder the
wrapper adds at the end of `LD_LIBRARY_PATH` only when the system has no such library (`ldconfig -p`,
else `/lib/<triplet>`, `/usr/lib/<triplet>`, `/lib64`, `/usr/lib64`, `/usr/lib`); elsewhere the system's
are loaded, as its Mesa wants. Cairo's xcb-render and xcb-shm and
Wayland's server, cursor and EGL libraries are copied (containers without GTK lacked them). Bare
containers also lack excludelist libraries every desktop has (libgpg-error, libcom_err, libGLESv2,
CA certificates); the tests below install them. About 220 MB unpacked, 117 libraries (WebKit 98 MB,
JavaScriptCore 31 MB, ICU's data 31 MB); the AppImage grows from 125 MB to 200 MB (arm64) / 210 MB
(x64). It carries GTK 3, GStreamer with the plugins for the page's sounds (WAV through `<audio>` and
Web Audio; PulseAudio and ALSA output, which PipeWire systems serve), glib-networking (TLS) and the
dconf settings backend. Not: video codecs (the blog's MP4s need the system's WebKitGTK).

The launcher's children do not get the copy: `linux::host_command` starts xdg-open, xdg-email and
the trash programs without its variables and in the folder the launcher was started from (else the
home folder), and Dolphin's environment drops the AppImage's folders from `LD_LIBRARY_PATH`
(ppo-dolphin-base's app_image_env). Dolphin still inherits `GIO_MODULE_DIR`, `GDK_PIXBUF_MODULE_FILE`
and the GStreamer variables, which only matter to a program that loads GIO modules, GDK-Pixbuf or
GStreamer (Dolphin does not); app_image_env could drop them too.

Without a copy (`--no-webkit-bundle`) and without the system's, the wrapper says what to install (a
zenity or kdialog dialog, else a notification) and ends with 127.

With the system's WebKitGTK, sounds and videos play through the system's GStreamer, which may lack
gst-plugins-good (Arch does not install it with `webkit2gtk-4.1`). Without its autoaudiosink, WebKit's
page process crashes or freezes as soon as the page sets up a sound or a video (board card, 0.2.59
on Arch: the patch notes' video kept the launcher on its Home page's placeholders, then grey). The
program looks for `libgstautodetect.so` in GStreamer's plugin folders (`linux::audio_sink_installed`)
and, without it, turns the web view's media off and takes `Audio` away from the page
(`linux::webview::NO_AUDIO_SHIM`): no chat or invite sounds and no videos in the patch notes, and a
main.log line that says so. The Music tab's songs don't need it: the program plays them through
libpulse-simple (`app/src/song_player.rs`), and leaves them to the page only without that library or with
the copy of WebKitGTK, which has the plugins.

## glibc

Built on Ubuntu 24.04, the program needs glibc 2.39 and the bundled Dolphin 2.38. `package.mjs` reads
the newest `GLIBC_2.x` the program and Dolphin's programs ask for (`objdump -T`) and the wrapper
compares it with `getconf GNU_LIBC_VERSION`: on an older system (Ubuntu 22.04, Debian 12) it says
which systems run the launcher, the same way as the WebKitGTK message, and ends with 127, where the
loader's "GLIBC_2.39 not found" would otherwise be all there is. The two messages are text a player
sees and are not translated.

## Drawing

WebKitGTK draws through DMA-BUF buffers since 2.42, which leaves the window blank or crashes on
NVIDIA's own driver; with that driver loaded the program sets `WEBKIT_DMABUF_RENDERER_FORCE_SHM=1`
from WebKitGTK 2.52 (frames handed over in shared memory, compositing kept: what WebKit's own NVIDIA
patch does in 2.54, and in Ubuntu's 2.52.6 since 2026-09-28), on 2.52 with
`WEBKIT_FORCE_DMABUF_RENDERER=1` (that patch turned the renderer off there before; bug report #1117),
and `WEBKIT_DISABLE_DMABUF_RENDERER=1` before 2.52 (`linux::prepare`). From 2.52 to 2.54.3 it also
sets `WEBKIT_SKIA_ENABLE_CPU_RENDERING=1`: the page's tiles are painted on the CPU and put together on
the GPU, since NVIDIA's driver leaks file descriptors when WebKit waits for GPU-painted tiles, until
the page's process crashes (bug reports #1187 and #1190; WebKit avoids it from 2.54.4). From 2.54 it also sets
`WEBKIT_DISABLE_DMABUF_ATLAS=1`: WebKit's atlas of a repaint's pictures is then an ordinary GL texture
rather than a shared GPU buffer, the likely cause of pictures drawn as black boxes (bug report #1089;
not reproduced here). Since 2.44
`WEBKIT_DISABLE_DMABUF_RENDERER=1` means no compositing at all, the window painted on the CPU as with Hardware Acceleration
off (bug report #862). With Hardware Acceleration off (read from the Settings file before GTK
starts) NVIDIA gets `WEBKIT_DISABLE_DMABUF_RENDERER=1` at any version: on 2.54 the shared-memory
renderer with the web view's "never" policy left the window grey (bug report #920). Without a GPU it may use (no DRM render node it can open: a VM, WSL, a
container) Mesa's llvmpipe paints, and WebKit's Skia GPU painting of the page's shadows through it
is slow; there the program sets `WEBKIT_SKIA_ENABLE_CPU_RENDERING=1`. GTK is asked for X11 first
(XWayland in a Wayland session, where the hand-over window can be placed and kept above), Wayland
when there is no X server; `GDK_BACKEND` set by the player wins. `PPO_WEBKIT_RENDERER` forces a
choice in test mode (`linux::prepare` lists them).

Settings scrolled by 12 px a frame for 4 s, frames a second (WSLg, llvmpipe):

| | Settings | 3000-row list |
| --- | --- | --- |
| WebKit's defaults | 13.5 | 40 |
| no DMA-BUF / no compositing / LIBGL_ALWAYS_SOFTWARE | 14.8 / 14.8 / 15 | 55.5 / 56.3 / 56.3 |
| the AppImage's copy, defaults | 23.3 | 57.3 |
| Wayland (WSLg's) | 16.5 | 32 |
| Skia CPU painting (the default without a render node), system / copy | 46.7 / 46.3 | |

The cost is the page's 24 box-shadows (MUI switches' thumbs) and 2 `drop-shadow` filters painted by
Skia on the GPU path through llvmpipe: without them 59 to 61. With a real GPU this is untested. The
page's DOMContentLoaded takes 130 to 200 ms. The numbers were read with the page probe
(`PPO_TEST_PAGE_PROBE`, test mode: a script run in the page once loaded, its answer on stderr).

Blurred box-shadows are the page's biggest drawing cost here, also with hardware acceleration off
(bug #847): a full repaint of Play took about 30 ms at 1280 x 750 with the cards' and sidebars'
blurred shadows and 16 ms without, whatever the blur radius. On Linux the page's shadow tokens
have no blur (`data-blur-free-shadows`, docs/design/depth-and-motion.md section 11).

## Building

Ubuntu 24.04 (x64, or arm64 for the arm64 AppImage), with:

    sudo apt-get install -y --no-install-recommends build-essential curl git pkg-config file \
      libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev libjavascriptcoregtk-4.1-dev \
      libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev \
      glib-networking gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-alsa \
      librsvg2-common dconf-gsettings-backend libglib2.0-bin squashfs-tools libfuse2t64

(`objdump`, for the glibc check, comes with build-essential's binutils.) Node 24 and `npm ci` in
`launcher/` (`--ignore-scripts` is enough: nothing native is built), Rust from rustup. The rank
badges (`tools/rank-badges/fetch_badges.sh`) as for every launcher build.

Compiling gtk takes memory: in a 7.7 GB Docker VM the default number of jobs ran out of it (`-j 4`
did not). Tests whose recorded reference answers differ by system read `<name>.linux.json`
(`ppo_common::testing::platform_golden`). Without a session bus (WSL has none by default) the
launcher's start waits 14 s on GTK's accessibility bus: run it in `dbus-run-session`; a desktop
always has one.

## Updates

The program's update engine (crates/main `update_engine`) downloads the feed's AppImage into the
updater's cache, checks its sha512, and on quit (or at once for "Restart and update") moves it over
`$APPIMAGE` and starts it with `APPIMAGE_SILENT_INSTALL` (and `APPIMAGE_EXIT_AFTER_INSTALL` for the
install on quit, which electron-builder's AppRun answers by not starting the program). An installed
launcher of an earlier version updates to this one the same way. The file keeps the installed
file's name (ppo-platform's appimage_name), so a `Brawl-Online-0.2.48-x86_64.AppImage` holds 0.2.49
after the update.

The restart starts the new AppImage while the old launcher is still quitting. A quitting launcher
answers a later start with "shutting down" (`single_instance.rs`, set from `life::quit`) and the new
one takes the profile; else the new launcher would hand its command line to the quitting one and
end, and nothing would be left running.

## The Linux parts of the program

`app/src/linux/` (the shared files only call into it): the web view's settings (no context menu but
in development, permissions granted, downloads asked for with a save dialog, no pinch zoom, the
interface zoom keys, files dropped on the page, which WebKitGTK gives no page from 2.52 on:
`follow_drops` and src/tauri/bridge/file_drops.ts), the renderer's switches and the windows' class
(`linux::prepare`), GTK's message boxes and file dialogs (the desktop portal's chooser where the
portal has one, GTK's own elsewhere), notifications and "show in folder" over D-Bus, files dragged out, the hand-over window, and
system.txt's values. Each module's docs say what it does and why.

## Tested (2026-12-15)

arm64 AppImage (built in Ubuntu 24.04 in Docker on a Mac) under Xvfb in containers, the page probe
reading the page, sound decoding (4405 frames at 44100 Hz), TLS and WebGL: Ubuntu 24.04 with
WebKitGTK (the system's used) and without WebKitGTK or GTK (the copy), Debian 13 and Fedora 42
without (the copy), Fedora 42 with `webkit2gtk4.1` (the system's): the page loaded in all five.
Ubuntu 22.04: the glibc message, exit 127.

x64 AppImage in WSLg (Ubuntu 24.04, system WebKitGTK 2.52.6, Mesa's llvmpipe, each run in its own
`dbus-run-session`), test mode with scratch profiles and every server at a closed port except LAN
staging's accounts server where a sign-in was needed:

- the page in about 1.1 s from the test-mode line;
- the stored session carried both ways between an installed launcher and this one on the same
  profile through the Secret Service (`XDG_CURRENT_DESKTOP=GNOME`, scratch gnome-keyrings: the item
  "Chromium Safe Storage", application "Brawl Online");
- the localStorage carry-over (a mark set in an installed launcher's page read back on the same
  profile, `webview/electron-local-storage-moved` left);
- second starts with `brawlonline://watch/TESTCODE` and with a `.brep` path: each ended and the
  running launcher logged "Second instance detected..." with the command line;
- "show in folder" against a stand-in FileManager1 on the session bus
  (`ShowItems(['file:///.../game%201.brep'], '')`);
- updates from a local feed (`PPO_UPDATES_URL`): an installed 0.2.48 to 0.2.49 (the file name
  kept, its content the feed's; "Auto-update succeeded: version 0.2.49" 5 s later on the same
  profile), and 0.2.51 to 0.2.52 (the new launcher up 0.15 s after "Installing the update").

NixOS (2026-12-17, NixOS-WSL 2611.7.3, nixpkgs' `appimage-run`, test mode with the page probe): 0.2.57
as released stopped with "libelf.so.1: cannot open shared object file"; 0.2.57's program, page and
Dolphin packaged with the fallbacks loaded the page (the sign-in page, a WAV decoded) with both
fallbacks' folders in `LD_LIBRARY_PATH` and their libraries loaded. The same AppImage on Ubuntu 24.04
with `PPO_WEBKIT=bundled` added neither folder and loaded the system's libelf and libzstd.

Void Linux (2026-12-22, glibc, its root folder in bubblewrap on WSL, no libsystemd or WebKitGTK, Xvfb with
Mesa's llvmpipe, test mode with the page probe): 0.2.64 as released stopped with "libsystemd.so.0: cannot
open shared object file"; 0.2.64's program, page and Dolphin packaged with the libsystemd fallback loaded
the sign-in page (a WAV decoded, TLS, WebGL), the program and WebKit's processes with the fallback's
libsystemd and the system's libelf and libzstd. On Ubuntu 24.04 with `PPO_WEBKIT=bundled` the same package
added no fallback folder and resolved the system's libsystemd.

Not tried: a Steam Deck, a real GPU (NVIDIA or Mesa), a Wayland desktop, KDE.

## Open gaps

- Not seen in a run: the context menu, the zoom keys, a download (no input in WSLg from the test
  machine), files dragged out (need a mouse), the hand-over window (needs a game), the
  message boxes and the save dialog, notifications (the only caller is the "update downloaded"
  notification, and in the update runs the install came first), the scheme's registration at start
  (skipped in test mode).
- KWallet is not supported: on KDE the stored session is kept as `plain:` tokens.
- With no CA certificates on the system the launcher panics at start (`crates/http/src/conn.rs`:
  "No CA certificates were loaded from the system").
- Under `--appimage-extract-and-run` (containers without FUSE) Tauri logs "APPDIR or APPIMAGE env
  found but not detected as AppImage"; nothing else differs.
- The release build on Linux warns about ten Windows-only helpers in shared files (dead code).
- `exec_file_sync` (the AppImage update) has no output limit; its children print little.
- Brawlback's steps past the start run only on x64 (it has no arm64 Linux package); not tried on x64
  Linux.
- Some tests compare a Windows-only case (`#[cfg(windows)]`, e.g. ppo-dolphin-mods' folders.rs and
  textures.rs, or a path with Windows' separator in a recorded answer) against the Windows answer
  only, or print the case instead of failing.
