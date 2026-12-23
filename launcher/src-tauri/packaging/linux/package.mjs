// The launcher packaged for Linux: an AppImage per architecture (packaging/linux/README.md).
//
// electron-builder is the packaging tool: its own AppImage target (its AppRun, desktop entry, icons,
// runtime and embedded block map) around the folder this script lays out, which makes
// Brawl-Online-<version>-x86_64.AppImage / -arm64.AppImage and latest-linux.yml /
// latest-linux-arm64.yml. The folder holds the program behind the Steam wrapper
// (.erb/scripts/linux-steam-wrapper.js), the page in resources/dist and app-update.yml.
//
//   node src-tauri/packaging/linux/package.mjs [--build] [--folder | --appimage] [options]
//
//   --build               first build the page, its bridge and the program (production, packaged)
//   --folder              only make <out>/linux-unpacked (linux-arm64-unpacked)
//   --appimage            only make the AppImage and the feed file from an existing folder
//   --arch <x64|arm64>    default: this machine's
//   --out <dir>           default release/build/tauri-linux (git-ignored)
//   --exe <file>          the program; default <CARGO_TARGET_DIR or src-tauri/target>/release/brawl-online
//   --dist <dir>          the page's build (renderer/, tauri/bridge.js); default <out>/dist with --build,
//                         else release/app/dist
//   --dolphin <dir>       the bundled Dolphin; default release/dolphin (electron-builder.json)
//   --plugins <dir>       default release/plugins
//   --version <v>         the version (default release/app/package.json's, as electron-builder reads it)
//   --no-webkit-bundle    leave out the copy of WebKitGTK (the system's only)
//
// The bundled Dolphin must be the launcher's release (bundled_dolphin.rs refuses another): CI stamps
// both (stamp-version.sh). A version other than the Dolphin's dolphin.json is reported, not refused
// (a test of the feed or the update does not play).
//
// WebKitGTK (README.md, "WebKitGTK"): the program links libwebkit2gtk-4.1.so.0. The system's is used
// when it has one; the AppImage carries a copy of the build machine's (with GTK, GStreamer's audio and
// what they need) for a system without (SteamOS, many KDE systems), which the wrapper picks then.
// The build machine must have the packages of README.md's "Building" (Ubuntu 24.04: CI's image).
//
// Run from launcher/ with Node on Linux (mksquashfs, the AppImage runtime and electron-builder's
// toolset are Linux programs). Nothing here signs: electron-builder does not sign AppImages either.

import { execFileSync } from "node:child_process";
import fs from "node:fs";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const launcherDir = path.resolve(here, "..", "..", "..");
const require = createRequire(path.join(launcherDir, "package.json"));

function parseArgs(argv) {
  const flags = new Set(["--build", "--folder", "--appimage", "--no-webkit-bundle"]);
  const args = {};
  for (let i = 0; i < argv.length; i++) {
    const name = argv[i];
    if (flags.has(name)) {
      args[name.slice(2).replace(/-(.)/g, (_, c) => c.toUpperCase())] = true;
    } else if (name.startsWith("--") && i + 1 < argv.length) {
      args[name.slice(2)] = argv[++i];
    } else {
      throw new Error(`unknown argument ${name}`);
    }
  }
  return args;
}

const args = parseArgs(process.argv.slice(2));
const arch = args.arch ?? (process.arch === "arm64" ? "arm64" : "x64");
if (!["x64", "arm64"].includes(arch)) {
  throw new Error(`--arch ${arch}: x64 or arm64`);
}
const out = path.resolve(launcherDir, args.out ?? path.join("release", "build", "tauri-linux"));
// electron-builder's own folder names (LinuxPackager: "linux-unpacked", "linux-arm64-unpacked").
const unpacked = path.join(out, arch === "x64" ? "linux-unpacked" : `linux-${arch}-unpacked`);
const baseConfig = JSON.parse(fs.readFileSync(path.join(launcherDir, "electron-builder.json"), "utf8"));
const appPackage = JSON.parse(fs.readFileSync(path.join(launcherDir, baseConfig.directories.app, "package.json"), "utf8"));
const version = args.version ?? appPackage.version;
const targetDir = process.env.CARGO_TARGET_DIR || path.join(launcherDir, "src-tauri", "target");
const exe = path.resolve(args.exe ?? path.join(targetDir, "release", "brawl-online"));
const dist = path.resolve(launcherDir, args.dist ?? (args.build ? path.join(out, "dist") : path.join("release", "app", "dist")));
const dolphinDir = path.resolve(launcherDir, args.dolphin ?? path.join("release", "dolphin"));
// The system's library folder (Debian's and Ubuntu's multiarch names) and ldconfig's word for the
// architecture.
const TRIPLET = arch === "x64" ? "x86_64-linux-gnu" : "aarch64-linux-gnu";
const LDCONFIG_ARCH = arch === "x64" ? "x86-64" : "AArch64";
// electron-builder's executable name on Linux (the package's name): AppRun starts it.
const EXECUTABLE = appPackage.name;
const REAL_SUFFIX = ".bin";

function log(text) {
  console.log(`[package] ${text}`);
}

function run(program, programArgs, env = {}) {
  log(`${program} ${programArgs.join(" ")}`);
  execFileSync(program, programArgs, { cwd: launcherDir, stdio: "inherit", env: { ...process.env, ...env } });
}

// --build: the page (production, as `npm run build:renderer` and `tauri:build:bridge`, into <out>/dist so
// the checkout's release/app/dist is left alone) and the program (release, PPO_PACKAGED=1: env.rs).
async function build() {
  const webpack = path.join(launcherDir, "node_modules", "webpack", "bin", "webpack.js");
  const env = { NODE_ENV: "production", TS_NODE_TRANSPILE_ONLY: "true" };
  const stamped = version === appPackage.version;
  for (const [name, output] of [
    ["webpack.config.tauri.bridge.ts", path.join(dist, "tauri")],
    ["webpack.config.renderer.prod.ts", path.join(dist, "renderer")],
  ]) {
    const file = path.join(launcherDir, ".erb", "configs", name);
    if (stamped) {
      run(process.execPath, [webpack, "--config", file, "--output-path", output], env);
    } else {
      run(process.execPath, [webpack, "--config", path.join(here, "webpack.versioned.ts"), "--output-path", output], {
        ...env,
        PPO_WEBPACK_CONFIG: file,
        PPO_PACKAGE_VERSION: version,
      });
    }
  }
  const autoKeys = path.join(launcherDir, "node_modules", "i18next-auto-keys", "package.json");
  const bin = JSON.parse(fs.readFileSync(autoKeys, "utf8")).bin;
  const cli = path.join(path.dirname(autoKeys), typeof bin === "string" ? bin : bin["i18next-auto-keys"]);
  run(process.execPath, [cli, "convert", "--batch", "--output", path.join(dist, "renderer", "i18n")]);
  const tauriConfig = stamped ? {} : { TAURI_CONFIG: JSON.stringify({ version }) };
  const jobs = process.env.CARGO_BUILD_JOBS ? [] : ["-j", String(Math.max(1, Math.min(4, (await import("node:os")).availableParallelism())))];
  run("cargo", ["build", "--release", ...jobs, "-p", "brawl-online-launcher", "--manifest-path", path.join("src-tauri", "Cargo.toml")], {
    PPO_PACKAGED: "1",
    NODE_ENV: "production",
    ...tauriConfig,
  });
}

function copyTree(from, to, keep = () => true) {
  for (const entry of fs.readdirSync(from, { withFileTypes: true })) {
    const source = path.join(from, entry.name);
    const target = path.join(to, entry.name);
    if (!keep(source, entry)) {
      continue;
    }
    if (entry.isDirectory()) {
      fs.mkdirSync(target, { recursive: true });
      copyTree(source, target, keep);
    } else if (entry.isSymbolicLink()) {
      fs.mkdirSync(to, { recursive: true });
      fs.symlinkSync(fs.readlinkSync(source), target);
    } else {
      fs.mkdirSync(to, { recursive: true });
      fs.copyFileSync(source, target);
      fs.chmodSync(target, fs.statSync(source).mode & 0o777);
    }
  }
}

function emptyFolder(dir) {
  if (!path.resolve(dir).startsWith(out + path.sep)) {
    throw new Error(`refusing to empty ${dir}: not inside ${out}`);
  }
  fs.rmSync(dir, { recursive: true, force: true });
  fs.mkdirSync(dir, { recursive: true });
}

// electron-builder.json's extraResources, as electron-builder copies them (packaging/win/package.mjs
// does the same): "LICENSE", "NOTICE" and {from, to, filter}.
function copyExtraResources(resources) {
  const sources = { dolphin: dolphinDir, plugins: args.plugins };
  for (const item of baseConfig.extraResources) {
    const { from, to, filter } = typeof item === "string" ? { from: item, to: item } : item;
    const source = path.resolve(launcherDir, sources[to] ?? from);
    const target = path.join(resources, to);
    if (!fs.existsSync(source)) {
      throw new Error(`extraResources: ${source} is missing (electron-builder.json "${from}")`);
    }
    if (fs.statSync(source).isFile()) {
      fs.mkdirSync(path.dirname(target), { recursive: true });
      fs.copyFileSync(source, target);
      continue;
    }
    const names = (filter ?? ["**/*"]).filter((f) => !f.startsWith("!") && f !== "**/*");
    const excludesMd = (filter ?? []).includes("!**/*.md");
    fs.mkdirSync(target, { recursive: true });
    copyTree(source, target, (file, entry) => {
      if (names.length > 0) {
        return entry.isFile() && names.includes(entry.name);
      }
      return !(excludesMd && entry.isFile() && entry.name.toLowerCase().endsWith(".md"));
    });
  }
}

// The page and its bridge, where env.rs looks for them in a packaged build: resources/dist.
function copyPage(resources) {
  const keep = (file, entry) => !(entry.isFile() && /\.(map|md)$/i.test(entry.name));
  const renderer = path.join(dist, "renderer");
  const bridge = path.join(dist, "tauri", "bridge.js");
  for (const needed of [path.join(renderer, "index.html"), path.join(renderer, "i18n", "en.json"), bridge]) {
    if (!fs.existsSync(needed)) {
      throw new Error(`the page's build is incomplete: ${needed} is missing`);
    }
  }
  copyTree(renderer, path.join(resources, "dist", "renderer"), keep);
  fs.mkdirSync(path.join(resources, "dist", "tauri"), { recursive: true });
  fs.copyFileSync(bridge, path.join(resources, "dist", "tauri", "bridge.js"));
}

// What comes before the Steam wrapper's last line (the one that starts the program), since the loader
// would stop the program before it could say anything and a player starting it from a menu or Steam
// would see nothing:
// - glibc: older than the program's or the bundled Dolphin's newest symbol version (`glibcMinor`,
//   from objdump), a message instead (a dialog where there is a program for one).
// - which WebKitGTK the program loads: the system's when ldconfig lists one for this architecture;
//   else the AppImage's copy (bundleWebKit), with the environment that copy needs; PPO_WEBKIT=system or
//   =bundled decides instead. Neither: a message.
function wrapperSelect(glibcMinor) {
  return `# Brawl Online: what the program needs of the system (packaging/linux/README.md, "WebKitGTK").
case $ppo_dir in
/*) ;;
*) ppo_dir=$PWD/$ppo_dir ;;
esac
ppo_fail() {
  echo "$1" >&2
  if [ -x /usr/bin/zenity ]; then
    LD_LIBRARY_PATH= zenity --error --title="Brawl Online" --text="$1" 2>/dev/null
  elif [ -x /usr/bin/kdialog ]; then
    LD_LIBRARY_PATH= kdialog --title "Brawl Online" --error "$1" 2>/dev/null
  elif [ -x /usr/bin/notify-send ]; then
    LD_LIBRARY_PATH= notify-send "Brawl Online" "$1" 2>/dev/null
  fi
  exit 127
}
ppo_glibc=$(getconf GNU_LIBC_VERSION 2>/dev/null | sed -n 's/^glibc 2\\.\\([0-9][0-9]*\\).*/\\1/p')
if [ -n "$ppo_glibc" ] && [ "$ppo_glibc" -lt ${glibcMinor} ]; then
  ppo_fail "Brawl Online needs glibc 2.${glibcMinor} or later (Ubuntu 24.04, Fedora 40, SteamOS 3.6 or later). This system has glibc 2.$ppo_glibc."
fi
ppo_webkit=libwebkit2gtk-4.1.so.0
ppo_bundle=$ppo_dir/usr/lib/${TRIPLET}
case \${PPO_WEBKIT-} in
system) ppo_use_bundle= ;;
bundled) ppo_use_bundle=1 ;;
*)
  ppo_use_bundle=1
  if PATH="$PATH:/sbin:/usr/sbin" ldconfig -p 2>/dev/null | grep -F "$ppo_webkit (" | grep -q "${LDCONFIG_ARCH}"; then ppo_use_bundle=; fi
  ;;
esac
if [ -n "$ppo_use_bundle" ] && [ -e "$ppo_bundle/$ppo_webkit" ]; then
  # The copy's fallbacks (FALLBACK): each one's folder, last, only when the system has no such library
  # (asked before LD_LIBRARY_PATH names the copy, whose libraries grep would load).
  ppo_fallback=
  ppo_ldconfig=$(PATH="$PATH:/sbin:/usr/sbin" ldconfig -p 2>/dev/null)
  for ppo_lib in "$ppo_bundle"/fallback/*; do
    [ -d "$ppo_lib" ] || continue
    ppo_name=\${ppo_lib##*/}
    if printf '%s\\n' "$ppo_ldconfig" | grep -F "$ppo_name (" | grep -q "${LDCONFIG_ARCH}"; then continue; fi
    ppo_found=
    for ppo_sys in /lib/${TRIPLET} /usr/lib/${TRIPLET} /lib64 /usr/lib64 /usr/lib; do
      if [ -e "$ppo_sys/$ppo_name" ]; then ppo_found=1; break; fi
    done
    [ -n "$ppo_found" ] || ppo_fallback=$ppo_fallback:$ppo_lib
  done
  unset ppo_ldconfig ppo_lib ppo_name ppo_found ppo_sys
  LD_LIBRARY_PATH=$ppo_bundle:$ppo_bundle/gdk-pixbuf-2.0/2.10.0/loaders\${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}$ppo_fallback
  GIO_MODULE_DIR=$ppo_bundle/gio/modules
  GDK_PIXBUF_MODULE_FILE=$ppo_bundle/gdk-pixbuf-2.0/2.10.0/loaders.cache
  GSETTINGS_SCHEMA_DIR=$ppo_bundle/glib-2.0/schemas\${GSETTINGS_SCHEMA_DIR:+:$GSETTINGS_SCHEMA_DIR}
  GST_PLUGIN_SYSTEM_PATH_1_0=$ppo_bundle/gstreamer-1.0
  GST_PLUGIN_SCANNER_1_0=$ppo_bundle/gstreamer1.0/gstreamer-1.0/gst-plugin-scanner
  GST_REGISTRY_1_0=\${XDG_CACHE_HOME:-$HOME/.cache}/brawl-online-launcher/gstreamer-registry-${arch}.bin
  PPO_WEBKIT_BUNDLE=$ppo_bundle
  PPO_START_DIR=$PWD
  export LD_LIBRARY_PATH GIO_MODULE_DIR GDK_PIXBUF_MODULE_FILE GSETTINGS_SCHEMA_DIR GST_PLUGIN_SYSTEM_PATH_1_0 \\
    GST_PLUGIN_SCANNER_1_0 GST_REGISTRY_1_0 PPO_WEBKIT_BUNDLE PPO_START_DIR
  # The copy starts its helper programs from ./lib/${TRIPLET}/webkit2gtk-4.1 (bundleWebKit): from here.
  cd "$ppo_dir/usr" || exit 1
elif [ -n "$ppo_use_bundle" ]; then
  ppo_fail "Brawl Online needs WebKitGTK 4.1 ($ppo_webkit), which this system does not have. Install it with your system's package manager: libwebkit2gtk-4.1-0 (Ubuntu, Debian), webkit2gtk4.1 (Fedora), webkit2gtk-4.1 (Arch)."
fi
unset ppo_glibc ppo_webkit ppo_bundle ppo_use_bundle ppo_fallback
`;
}

// The newest glibc symbol version (its minor number) the program and the bundled Dolphin's programs
// need: the oldest glibc they start on.
function glibcMinor() {
  const files = [exe];
  const dolphinBin = path.join(dolphinDir, "usr", "bin");
  if (fs.existsSync(dolphinBin)) {
    const isProgram = (file) => {
      if (!fs.statSync(file).isFile()) {
        return false;
      }
      const head = Buffer.alloc(4);
      const fd = fs.openSync(file, "r");
      fs.readSync(fd, head, 0, 4, 0);
      fs.closeSync(fd);
      return head.equals(Buffer.from([0x7f, 0x45, 0x4c, 0x46]));
    };
    files.push(...fs.readdirSync(dolphinBin).map((name) => path.join(dolphinBin, name)).filter(isProgram));
  }
  let newest = 17;
  for (const file of files) {
    const symbols = execFileSync("objdump", ["-T", file], { encoding: "utf8", maxBuffer: 256 * 1024 * 1024 });
    for (const match of symbols.matchAll(/GLIBC_2\.(\d+)/g)) {
      newest = Math.max(newest, Number(match[1]));
    }
  }
  log(`glibc 2.${newest} or later`);
  return newest;
}

// The system libraries the copy of WebKitGTK leaves to the system: the AppImage project's excludelist
// (glibc, the GL and X11 and Wayland client libraries, ALSA, fontconfig, freetype, harfbuzz, libstdc++
// and the rest every system has and that must match its drivers), and the libraries the system's Mesa
// or NVIDIA driver loads with them (LLVM, xcb's DRI, GLX, Present, Sync, XFixes and RandR libraries, zstd,
// elf, the DRM helpers), which an older copy would break, and libudev, libsystemd and libdbus-1 (the system's
// daemons). Cairo's xcb-render and xcb-shm and Wayland's server library (WebKit's own) are copied: a system
// without GTK may lack them (Ubuntu 24.04 and Debian 13 containers did); Wayland's libraries keep their ABI.
const EXCLUDED = new Set(
  `ld-linux.so.2 ld-linux-x86-64.so.2 ld-linux-aarch64.so.1 libanl.so.1 libBrokenLocale.so.1 libcidn.so.1 libc.so.6
  libdl.so.2 libm.so.6 libmvec.so.1 libnss_compat.so.2 libnss_dns.so.2 libnss_files.so.2 libnss_hesiod.so.2
  libnss_nisplus.so.2 libnss_nis.so.2 libpthread.so.0 libresolv.so.2 librt.so.1 libthread_db.so.1 libutil.so.1
  libstdc++.so.6 libGL.so.1 libEGL.so.1 libGLdispatch.so.0 libGLX.so.0 libOpenGL.so.0 libdrm.so.2 libglapi.so.0
  libgbm.so.1 libxcb.so.1 libX11.so.6 libX11-xcb.so.1 libwayland-client.so.0 libasound.so.2 libfontconfig.so.1
  libfreetype.so.6 libharfbuzz.so.0 libcom_err.so.2 libexpat.so.1 libgcc_s.so.1 libgpg-error.so.0 libICE.so.6
  libSM.so.6 libusb-1.0.so.0 libuuid.so.1 libz.so.1 libjack.so.0 libpipewire-0.3.so.0 libfribidi.so.0
  libgmp.so.10 libzstd.so.1 libelf.so.1 libxshmfence.so.1 libsensors.so.5 libvulkan.so.1 libudev.so.1
  libsystemd.so.0 libdbus-1.so.3`.split(/\s+/),
);
const EXCLUDED_PATTERNS = [/^libxcb-(dri2|dri3|glx|present|sync|xfixes|randr)\.so/, /^libLLVM/, /^libdrm_/, /^libnvidia/, /^libgallium/, /^libEGL_/, /^libGLX_/];
// Of those, the ones the copy needs (elf: libdw, which GStreamer needs; zstd: libdw, libtiff and libsystemd;
// systemd: WebKit and JavaScriptCore, which log to its journal, and PulseAudio's client) that a system can
// still lack: NixOS's appimage-run has neither of the first two (nixpkgs' build-support/appimage library list;
// "libelf.so.1: cannot open shared object file" at start, launcher 0.2.57), and a system with another init
// (Void, Artix, Gentoo with OpenRC) has no libsystemd (GitHub issue #105, launcher 0.2.64). They are copied
// too, each in fallback/<name>/, a folder the wrapper adds after everything else in LD_LIBRARY_PATH only when
// the system has no such library (ldconfig, else the usual folders): a system that has one keeps its own (its
// Mesa's, its running systemd's).
const FALLBACK = new Set(["libelf.so.1", "libzstd.so.1", "libsystemd.so.0"]);

// The GStreamer plugins WebKit plays the page's sounds with (the chat and invite sounds are WAV files,
// played by <audio>, and Web Audio): playbin and its decoders, the audio sinks (PulseAudio, which
// PipeWire's systems serve too, and ALSA) and the common audio formats. Video (the blog's MP4s) needs
// the system's WebKitGTK and codecs.
// The first line's are needed (a build without them fails); the rest are left out with a warning when
// the build machine lacks them (gstreamer1.0-alsa, gstreamer1.0-plugins-good).
const GST_PLUGINS = `coreelements playback typefindfunctions app audioconvert audioresample volume autodetect pulseaudio wavparse`.split(/\s+/);
const GST_PLUGINS_OPTIONAL = `alsa audiorate audiomixer ogg vorbis opus audioparsers isomp4 id3demux mpg123 interleave level gio`.split(/\s+/);

function excluded(name) {
  return EXCLUDED.has(name) || EXCLUDED_PATTERNS.some((pattern) => pattern.test(name));
}

// The shared libraries a program or library needs (ldd: the whole tree, as the system resolves it).
function neededLibraries(file) {
  const text = execFileSync("ldd", [file], { encoding: "utf8", env: { ...process.env, LD_LIBRARY_PATH: "" } });
  const found = [];
  for (const line of text.split("\n")) {
    const match = /^\s*(\S+) => (\S+|not found)/.exec(line);
    if (!match) {
      continue;
    }
    if (match[2] === "not found") {
      throw new Error(`${file} needs ${match[1]}, which this machine does not have`);
    }
    found.push({ name: match[1], file: match[2] });
  }
  return found;
}

// The copy of WebKitGTK in <unpacked>/usr/lib/<triplet>, the AppImage's $APPDIR/usr/lib/<triplet> (not
// usr/lib, which electron-builder's AppRun puts in LD_LIBRARY_PATH for every start): the libraries the
// program and WebKit's helper programs need that a system may lack, the helper programs, the GIO
// modules (TLS for the network process; dconf), GDK-Pixbuf's loaders (SVG icons), GTK's settings
// schemas and the GStreamer plugins above, as Tauri's own AppImage carries them (linuxdeploy's GTK
// and GStreamer plugins). WebKit finds its helpers at the path it was built with
// (/usr/lib/<triplet>/webkit2gtk-4.1): in the copy that path is rewritten to ././/lib/<triplet>/..., a
// path of the same length relative to the working folder, which the wrapper makes $APPDIR/usr, as
// Tauri's AppImage does (its AppRun changes to $APPDIR/usr, linuxdeploy-plugin-gtk rewrites "/usr").
function bundleWebKit() {
  const system = `/usr/lib/${TRIPLET}`;
  const target = path.join(unpacked, "usr", "lib", TRIPLET);
  const webkitDir = path.join(system, "webkit2gtk-4.1");
  const webkit = path.join(system, "libwebkit2gtk-4.1.so.0");
  if (!fs.existsSync(webkit)) {
    throw new Error(`${webkit} is missing: install libwebkit2gtk-4.1-dev (README.md, "Building"), or --no-webkit-bundle`);
  }
  fs.mkdirSync(target, { recursive: true });
  const roots = [exe, webkit];
  const copyInto = (from, relative) => {
    const to = path.join(target, relative);
    fs.mkdirSync(path.dirname(to), { recursive: true });
    fs.copyFileSync(fs.realpathSync(from), to);
    fs.chmodSync(to, fs.statSync(from).mode & 0o777);
    roots.push(from);
  };
  // WebKit's helper programs and the web process's injected bundle (not MiniBrowser).
  for (const name of fs.readdirSync(webkitDir)) {
    if (name.startsWith("WebKit")) {
      copyInto(path.join(webkitDir, name), path.join("webkit2gtk-4.1", name));
    }
  }
  copyInto(path.join(webkitDir, "injected-bundle", "libwebkit2gtkinjectedbundle.so"), path.join("webkit2gtk-4.1", "injected-bundle", "libwebkit2gtkinjectedbundle.so"));
  // GIO: TLS (glib-networking) and the dconf settings backend.
  for (const name of ["libgiognutls.so", "libdconfsettings.so"]) {
    const from = path.join(system, "gio", "modules", name);
    if (fs.existsSync(from)) {
      copyInto(from, path.join("gio", "modules", name));
    } else {
      log(`WARNING: ${from} is missing`);
    }
  }
  // GDK-Pixbuf's loaders, and their list with bare file names (found through LD_LIBRARY_PATH, which the
  // wrapper gives their folder).
  const loaders = path.join(system, "gdk-pixbuf-2.0", "2.10.0");
  for (const name of fs.readdirSync(path.join(loaders, "loaders"))) {
    if (name.endsWith(".so")) {
      copyInto(path.join(loaders, "loaders", name), path.join("gdk-pixbuf-2.0", "2.10.0", "loaders", name));
    }
  }
  const cache = fs.readFileSync(path.join(loaders, "loaders.cache"), "utf8").split(`${path.join(loaders, "loaders")}/`).join("");
  fs.writeFileSync(path.join(target, "gdk-pixbuf-2.0", "2.10.0", "loaders.cache"), cache);
  // GStreamer: the plugins and the scanner that reads them.
  for (const name of [...GST_PLUGINS, ...GST_PLUGINS_OPTIONAL]) {
    const from = path.join(system, "gstreamer-1.0", `libgst${name}.so`);
    if (!fs.existsSync(from) && GST_PLUGINS_OPTIONAL.includes(name)) {
      log(`WARNING: ${from} is missing: left out (README.md, "Building")`);
      continue;
    }
    if (!fs.existsSync(from)) {
      throw new Error(`${from} is missing (README.md, "Building")`);
    }
    copyInto(from, path.join("gstreamer-1.0", `libgst${name}.so`));
  }
  copyInto(path.join(system, "gstreamer1.0", "gstreamer-1.0", "gst-plugin-scanner"), path.join("gstreamer1.0", "gstreamer-1.0", "gst-plugin-scanner"));
  // GTK's settings schemas (the file chooser's, which GTK stops without), compiled.
  const schemas = path.join(target, "glib-2.0", "schemas");
  fs.mkdirSync(schemas, { recursive: true });
  for (const name of fs.readdirSync("/usr/share/glib-2.0/schemas")) {
    if (/^org\.gtk\.Settings\..*\.gschema\.xml$/.test(name)) {
      fs.copyFileSync(path.join("/usr/share/glib-2.0/schemas", name), path.join(schemas, name));
    }
  }
  execFileSync("glib-compile-schemas", [schemas]);
  for (const name of fs.readdirSync(schemas)) {
    if (name.endsWith(".xml")) {
      fs.rmSync(path.join(schemas, name));
    }
  }
  // The libraries all of them need.
  const libraries = new Map();
  const fallbacks = new Map();
  for (const root of roots) {
    for (const { name, file } of neededLibraries(root)) {
      if (!excluded(name)) {
        libraries.set(name, libraries.get(name) ?? file);
      } else if (FALLBACK.has(name)) {
        fallbacks.set(name, fallbacks.get(name) ?? file);
      }
    }
  }
  for (const [name, file] of libraries) {
    fs.copyFileSync(fs.realpathSync(file), path.join(target, name));
  }
  for (const [name, file] of fallbacks) {
    fs.mkdirSync(path.join(target, "fallback", name), { recursive: true });
    fs.copyFileSync(fs.realpathSync(file), path.join(target, "fallback", name, name));
    log(`fallback: ${name}`);
  }
  // The helper programs' folder, rewritten in every copied file that names it.
  const from = Buffer.from(`/usr/lib/${TRIPLET}/webkit2gtk-4.1`);
  const to = Buffer.from(`././/lib/${TRIPLET}/webkit2gtk-4.1`);
  let rewritten = 0;
  for (const name of fs.readdirSync(target)) {
    const file = path.join(target, name);
    if (!fs.statSync(file).isFile()) {
      continue;
    }
    const bytes = fs.readFileSync(file);
    let at = bytes.indexOf(from);
    if (at < 0) {
      continue;
    }
    for (; at >= 0; at = bytes.indexOf(from, at + to.length)) {
      to.copy(bytes, at);
      rewritten++;
    }
    fs.writeFileSync(file, bytes);
    log(`rewrote the helpers' folder in ${name}`);
  }
  if (rewritten === 0) {
    throw new Error(`no copied library names /usr/lib/${TRIPLET}/webkit2gtk-4.1: this WebKitGTK finds its helpers elsewhere`);
  }
  log(`WebKitGTK copy: ${libraries.size} libraries in ${target}`);
}

// The program behind electron-builder's executable name: the Steam wrapper (linux-steam-wrapper.js's
// own text, unchanged) with wrapperSelect's lines before its last line.
function writeProgram() {
  const realName = EXECUTABLE + REAL_SUFFIX;
  const { wrapperScript } = require(path.join(launcherDir, ".erb", "scripts", "linux-steam-wrapper.js"));
  const steam = wrapperScript(realName);
  const execLine = `exec "$ppo_dir/${realName}" "$@"\n`;
  if (!steam.endsWith(execLine)) {
    throw new Error("linux-steam-wrapper.js's script no longer ends with its exec line: update package.mjs");
  }
  const wrapper = steam.slice(0, -execLine.length) + wrapperSelect(glibcMinor()) + execLine;
  fs.copyFileSync(exe, path.join(unpacked, realName));
  fs.chmodSync(path.join(unpacked, realName), 0o755);
  fs.writeFileSync(path.join(unpacked, EXECUTABLE), wrapper, { mode: 0o755 });
  fs.chmodSync(path.join(unpacked, EXECUTABLE), 0o755);
}

// app-update.yml as electron-builder's PublishManager writes it after packing (a prepackaged folder is
// not packed, so it is written here, as packaging/win/package.mjs does): the publish configuration
// and the updater's cache folder.
function writeAppUpdateYml(resources) {
  const { serializeToYaml } = require("builder-util");
  const config = { ...baseConfig.publish, updaterCacheDirName: `${appPackage.name}-updater` };
  fs.writeFileSync(path.join(resources, "app-update.yml"), serializeToYaml(config));
}

function checkDolphinVersion() {
  const manifest = path.join(dolphinDir, "dolphin.json");
  if (!fs.existsSync(manifest)) {
    log(`${manifest} is missing`);
    return;
  }
  const dolphin = JSON.parse(fs.readFileSync(manifest, "utf8")).version;
  if (String(dolphin).split(/[-+]/)[0] !== String(version).split(/[-+]/)[0]) {
    log(`WARNING: version ${version}, but the bundled Dolphin is ${dolphin}: such a launcher refuses its Dolphin (a test package only)`);
  }
}

async function makeFolder() {
  if (!fs.existsSync(exe)) {
    throw new Error(`the program ${exe} is missing: build it (--build, or cargo build --release with PPO_PACKAGED=1)`);
  }
  checkDolphinVersion();
  emptyFolder(unpacked);
  writeProgram();
  const resources = path.join(unpacked, "resources");
  copyExtraResources(resources);
  copyPage(resources);
  writeAppUpdateYml(resources);
  if (!args.noWebkitBundle) {
    bundleWebKit();
  }
  log(`folder: ${unpacked}`);
}

// The AppImage and its feed file, by electron-builder's AppImage target around the prepackaged folder
// (as the Windows package's NSIS installer): its AppRun (which honours APPIMAGE_EXIT_AFTER_INSTALL, as
// the update engine's install on quit needs), desktop entry (StartupWMClass, the brawlonline scheme),
// icons, the static runtime of toolset 1.0.3, the embedded block map, and latest-linux.yml / latest-linux-arm64.yml.
async function makeAppImage() {
  if (!fs.existsSync(path.join(unpacked, EXECUTABLE + REAL_SUFFIX))) {
    throw new Error(`${unpacked} has no program: run with --folder first`);
  }
  const { build: electronBuilder, Platform, Arch } = require("electron-builder");
  // Only what differs from electron-builder.json, which electron-builder reads itself and merges this
  // into (arrays are joined: the whole file given again would list the brawlonline scheme twice in the
  // desktop entry).
  const config = {
    extraMetadata: { version },
    // The packing step's hooks: the Steam wrapper is already in the folder (writeProgram), and a
    // prepackaged folder is not packed.
    afterPack: null,
    afterSign: null,
    directories: { output: out },
  };
  const artifacts = await electronBuilder({
    projectDir: launcherDir,
    prepackaged: unpacked,
    targets: Platform.LINUX.createTarget(["AppImage"], Arch[arch]),
    publish: "never",
    config,
  });
  for (const artifact of artifacts) {
    log(`made ${artifact}`);
  }
}

const both = !args.folder && !args.appimage;
if (args.build) {
  await build();
}
if (args.folder || both) {
  await makeFolder();
}
if (args.appimage || both) {
  await makeAppImage();
}
