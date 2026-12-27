// The launcher packaged for macOS: the app bundle, signed, then the DMG, the updater zip and
// latest-mac.yml (packaging/mac/README.md).
//
// What the player and the update feed get: `Brawl Online.app` with the bundle id net.brawlonline.launcher, the brawlonline: scheme and the .brep
// document type, Resources laid out as electron-builder.json's extraResources (LICENSE, NOTICE,
// assets, dolphin/Dolphin.app with its own signature, plugins) plus the page in Resources/dist and
// app-update.yml, and the stand-in for Squirrel.Mac's ShipIt that opens the app after an installed
// launcher's update installed it (README.md); signed inside out with the hardened runtime, a secure
// timestamp and the launcher's entitlements; then electron-builder, the packaging tool
// (`--prepackaged`, electron-builder.json), makes Brawl-Online-<version>-<arch>.dmg,
// Brawl-Online-<version>-<arch>-mac.zip, their blockmaps and latest-mac.yml from the signed bundle.
//
//   node src-tauri/packaging/mac/package.mjs [--build] [--app-only] [options]
//
//   --build               first build the page, its bridge and the program (production, packaged)
//   --app-only            stop after the signed (and, with an identity, notarized) app bundle
//   --out <dir>           default release/build/tauri-mac (git-ignored)
//   --arch <arm64|x64>    default arm64; x64 (Intel Macs) names its feed file latest-mac-x64.yml
//   --exe <file>          the program; default <CARGO_TARGET_DIR or src-tauri/target>/[<triple>/]release/brawl-online
//   --dist <dir>          the page's build (renderer/, tauri/bridge.js); default <out>/dist with --build,
//                         else release/app/dist
//   --dolphin <dir>       the bundled Dolphin (holding Dolphin.app); default release/dolphin
//   --plugins <dir>       default release/plugins
//   --version <v>         default release/app/package.json's (CI's stamp-version.sh writes it)
//   --staging-env <file>  put this JSON into Resources/staging-env.json (staging and test builds only:
//                         the PPO_ variables a packaged launcher then reads as if set; never in a release)
//   --updater-cache-dir <name>
//                         app-update.yml's updaterCacheDirName (test builds only, so that a test's
//                         downloads stay out of ~/Library/Caches/brawl-online-launcher-updater)
//   --no-notarize         sign with the identity but do not notarize (local update tests only: CI
//                         never passes it, and a Developer ID build that is not notarized is refused
//                         by Gatekeeper on a player's Mac)
//
// The environment of today's script, with the same meaning:
//   MAC_SIGN_IDENTITY     Developer ID Application identity (name or SHA-1); unset: ad-hoc signature
//   MAC_SIGN_KEYCHAIN     the keychain that holds it (optional)
//   APPLE_API_KEY_PATH, APPLE_API_KEY_ID, APPLE_API_ISSUER
//                         App Store Connect API key for notarytool (required with an identity)
//   MAC_NOTARY_SUBMIT     <file>: don't wait for Apple; submit the DMG once and write {id, version, file}
//
// Run from launcher/ with node, on macOS.

import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import { createRequire } from "node:module";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const launcherDir = path.resolve(here, "..", "..", "..");
const require = createRequire(path.join(launcherDir, "package.json"));

function parseArgs(argv) {
  const flags = new Set(["--build", "--app-only", "--no-notarize"]);
  const args = {};
  for (let i = 0; i < argv.length; i++) {
    const name = argv[i];
    if (flags.has(name)) {
      args[name.slice(2)] = true;
    } else if (name.startsWith("--") && i + 1 < argv.length) {
      args[name.slice(2)] = argv[++i];
    } else {
      throw new Error(`unknown argument ${name}`);
    }
  }
  return args;
}

const args = parseArgs(process.argv.slice(2));
if (process.platform !== "darwin") {
  throw new Error("the macOS package is made on macOS (codesign, ditto, hdiutil)");
}
const arch = args.arch ?? "arm64";
const TRIPLES = { arm64: "aarch64-apple-darwin", x64: "x86_64-apple-darwin" };
if (!TRIPLES[arch]) {
  throw new Error(`unknown arch ${arch}`);
}
const hostArch = process.arch === "arm64" ? "arm64" : "x64";
const out = path.resolve(launcherDir, args.out ?? path.join("release", "build", "tauri-mac"));
const baseConfig = JSON.parse(fs.readFileSync(path.join(launcherDir, "electron-builder.json"), "utf8"));
const appPackage = JSON.parse(
  fs.readFileSync(path.join(launcherDir, baseConfig.directories.app, "package.json"), "utf8")
);
const version = args.version ?? appPackage.version;
const productName = baseConfig.productName;
const targetDir = process.env.CARGO_TARGET_DIR || path.join(launcherDir, "src-tauri", "target");
const crossTarget = arch !== hostArch ? TRIPLES[arch] : null;
const exe = path.resolve(
  args.exe ?? path.join(targetDir, ...(crossTarget ? [crossTarget] : []), "release", "brawl-online")
);
const dist = path.resolve(
  launcherDir,
  args.dist ?? (args.build ? path.join(out, "dist") : path.join("release", "app", "dist"))
);
const dolphinDir = path.resolve(launcherDir, args.dolphin ?? path.join("release", "dolphin"));
// electron-builder's mac dir target names the folder mac-arm64 (mac for x64): check-package.sh and
// CI read it there.
const appDir = path.join(out, arch === "arm64" ? "mac-arm64" : "mac");
const app = path.join(appDir, `${productName}.app`);
const entitlements = path.join(launcherDir, baseConfig.mac.entitlements);
const identity = process.env.MAC_SIGN_IDENTITY || "-";
const keychain = process.env.MAC_SIGN_KEYCHAIN || "";
const submitTo = process.env.MAC_NOTARY_SUBMIT || "";
const notarizing = identity !== "-" && !args["no-notarize"];

function log(text) {
  console.log(`[package] ${text}`);
}

function run(program, programArgs, options = {}) {
  log(`${program} ${programArgs.join(" ")}`);
  return execFileSync(program, programArgs, {
    cwd: launcherDir,
    stdio: "inherit",
    ...options,
    env: { ...process.env, ...(options.env ?? {}) },
  });
}

function output(program, programArgs) {
  // codesign -d writes to stderr.
  return execFileSync(program, programArgs, {
    cwd: launcherDir,
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
  });
}

function outputAll(program, programArgs) {
  // What it printed on both streams, whether it succeeded or not (codesign -d prints to stderr).
  const result = spawnSync(program, programArgs, {
    cwd: launcherDir,
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
  });
  return `${result.stdout ?? ""}${result.stderr ?? ""}`;
}

// --build: the page (production, as the Windows script builds it, into <out>/dist) and the program
// (release, PPO_PACKAGED=1: env.rs), for macOS 11 as electron-builder.json's minimumSystemVersion.
function build() {
  const webpack = path.join(launcherDir, "node_modules", "webpack", "bin", "webpack.js");
  const env = { NODE_ENV: "production", TS_NODE_TRANSPILE_ONLY: "true" };
  run(
    process.execPath,
    [webpack, "--config", "./.erb/configs/webpack.config.tauri.bridge.ts", "--output-path", path.join(dist, "tauri")],
    { env }
  );
  run(
    process.execPath,
    [
      webpack,
      "--config",
      "./.erb/configs/webpack.config.renderer.prod.ts",
      "--output-path",
      path.join(dist, "renderer"),
    ],
    { env }
  );
  const autoKeys = path.join(launcherDir, "node_modules", "i18next-auto-keys", "package.json");
  const bin = JSON.parse(fs.readFileSync(autoKeys, "utf8")).bin;
  const cli = path.join(path.dirname(autoKeys), typeof bin === "string" ? bin : bin["i18next-auto-keys"]);
  run(process.execPath, [cli, "convert", "--batch", "--output", path.join(dist, "renderer", "i18n")]);
  const tauriConfig = args.version ? { TAURI_CONFIG: JSON.stringify({ version }) } : {};
  const cargoArgs = [
    "build",
    "--release",
    "-p",
    "brawl-online-launcher",
    "--manifest-path",
    path.join("src-tauri", "Cargo.toml"),
  ];
  if (crossTarget) {
    cargoArgs.push("--target", crossTarget);
  }
  run("cargo", cargoArgs, {
    env: {
      PPO_PACKAGED: "1",
      NODE_ENV: "production",
      MACOSX_DEPLOYMENT_TARGET: baseConfig.mac.minimumSystemVersion,
      ...tauriConfig,
    },
  });
}

function copyTree(from, to, keep = () => true) {
  fs.mkdirSync(to, { recursive: true });
  for (const entry of fs.readdirSync(from, { withFileTypes: true })) {
    const source = path.join(from, entry.name);
    const target = path.join(to, entry.name);
    if (!keep(source, entry)) {
      continue;
    }
    if (entry.isSymbolicLink()) {
      fs.symlinkSync(fs.readlinkSync(source), target);
    } else if (entry.isDirectory()) {
      copyTree(source, target, keep);
    } else {
      fs.copyFileSync(source, target);
      fs.chmodSync(target, fs.statSync(source).mode);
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

// electron-builder.json's extraResources, as electron-builder copies them on macOS (into
// Contents/Resources). The bundled Dolphin.app is copied with ditto, which keeps its signature,
// symlinks and extended attributes as they are: it is never signed again here.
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
    for (const entry of fs.readdirSync(source, { withFileTypes: true })) {
      const from1 = path.join(source, entry.name);
      if (names.length > 0) {
        if (entry.isFile() && names.includes(entry.name)) {
          fs.copyFileSync(from1, path.join(target, entry.name));
        }
        continue;
      }
      if (entry.isDirectory() && entry.name.endsWith(".app")) {
        // A signed bundle: whole, as it is (the md filter must not reach inside it: its signature
        // would break).
        run("ditto", [from1, path.join(target, entry.name)]);
      } else if (entry.isDirectory()) {
        copyTree(
          from1,
          path.join(target, entry.name),
          (file, e) => !(excludesMd && e.isFile() && e.name.toLowerCase().endsWith(".md"))
        );
      } else if (!(excludesMd && entry.name.toLowerCase().endsWith(".md"))) {
        fs.copyFileSync(from1, path.join(target, entry.name));
      }
    }
  }
}

// The page and its bridge, where env.rs looks for them in a packaged build: Resources/dist.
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

// app-update.yml: the publish configuration and the updater's cache folder (no publisherName on
// macOS: the code signature is what Squirrel.Mac and the launcher's own install step check).
function writeAppUpdateYml(resources) {
  const text = `provider: ${baseConfig.publish.provider}\nurl: ${baseConfig.publish.url}\nupdaterCacheDirName: ${
    args["updater-cache-dir"] ?? `${appPackage.name}-updater`
  }\n`;
  fs.writeFileSync(path.join(resources, "app-update.yml"), text);
}

// The app's Info.plist, with the keys an app bundle made by electron-builder has that mean
// something to macOS (electronMac.js, applyCommonInfo and configureLocalhostAts): its names and
// version, the brawlonline: scheme and the .brep document types (both of electron-builder.json's
// entries: the top-level association as Editor, the mac one as Viewer), the category, the minimum
// system, App Transport Security, the copyright. The keys electron-builder adds for an Electron
// runtime are left out (ElectronAsarIntegrity, NSPrincipalClass AtomApplication, NSMainNibFile, MallocNanoZone).
function infoPlist() {
  const fileAssociations = [baseConfig.fileAssociations, baseConfig.mac.fileAssociations].flat().filter(Boolean);
  const companyName = appPackage.author?.name ?? null;
  const allowHttp = {
    NSIncludesSubdomains: false,
    NSTemporaryExceptionAllowsInsecureHTTPLoads: true,
    NSTemporaryExceptionAllowsInsecureHTTPSLoads: false,
    NSTemporaryExceptionMinimumTLSVersion: "1.0",
    NSTemporaryExceptionRequiresForwardSecrecy: false,
  };
  const plist = {
    CFBundleDisplayName: productName,
    CFBundleDocumentTypes: fileAssociations.map((association) => {
      const ext = String(association.ext).replace(/^\./, "");
      return {
        CFBundleTypeExtensions: [ext],
        CFBundleTypeIconFile: "icon.icns",
        CFBundleTypeName: association.name || ext,
        CFBundleTypeRole: association.role || "Editor",
        LSHandlerRank: association.rank || "Default",
      };
    }),
    CFBundleExecutable: productName,
    CFBundleIconFile: "icon.icns",
    CFBundleIdentifier: baseConfig.appId,
    CFBundleInfoDictionaryVersion: "6.0",
    CFBundleName: productName,
    CFBundlePackageType: "APPL",
    CFBundleShortVersionString: version,
    CFBundleURLTypes: baseConfig.protocols.map((protocol) => ({
      CFBundleTypeRole: protocol.role || "Editor",
      CFBundleURLName: protocol.name,
      CFBundleURLSchemes: [protocol.schemes].flat(),
    })),
    CFBundleVersion: version,
    LSApplicationCategoryType: baseConfig.mac.category,
    LSMinimumSystemVersion: baseConfig.mac.minimumSystemVersion,
    NSAppTransportSecurity: {
      ...baseConfig.mac.extendInfo.NSAppTransportSecurity,
      NSAllowsLocalNetworking: true,
      NSAllowsArbitraryLoads: true,
      NSExceptionDomains: { "127.0.0.1": allowHttp, localhost: allowHttp },
    },
    // The page may ask for the camera or microphone (getUserMedia): the system asks the player with
    // these texts.
    NSBluetoothAlwaysUsageDescription: "This app needs access to Bluetooth",
    NSBluetoothPeripheralUsageDescription: "This app needs access to Bluetooth",
    NSCameraUsageDescription: "This app needs access to the camera",
    NSHighResolutionCapable: true,
    NSHumanReadableCopyright:
      baseConfig.copyright ?? `Copyright © ${new Date().getFullYear()} ${companyName || productName}`,
    NSMicrophoneUsageDescription: "This app needs access to the microphone",
    NSPrefersDisplaySafeAreaCompatibilityMode: false,
    NSQuitAlwaysKeepsWindows: false,
    NSRequiresAquaSystemAppearance: false,
    NSSupportsAutomaticGraphicsSwitching: true,
  };
  for (const [key, value] of Object.entries(baseConfig.mac.extendInfo)) {
    if (key !== "NSAppTransportSecurity") {
      plist[key] = value;
    }
  }
  return require("plist").build(plist);
}

// An installed launcher's Squirrel.Mac installs this bundle in its place and then, on macOS 11 and
// later, has its ShipIt start "<app>/Contents/Frameworks/Squirrel.framework/Resources/ShipIt
// ___launch___ <app's file URL>" to open the app it installed: the path of its own program in the
// bundle it has just replaced. Without a file there the update is installed and the launcher never
// comes back ("posix_spawn: No such file or directory" in ShipIt_stderr.log; README.md, "Taking
// over from an installed launcher"). This is that file, in a framework of resources only (no code
// of its own), signed before the app as nested code is: it opens the app, nothing else.
const SHIPIT_SHIM = `#!/bin/sh
# Squirrel.Mac's ShipIt (an installed launcher's updater) starts this to open the app it installed.
if [ "$1" = "___launch___" ] && [ -n "$2" ]; then
  echo "Opening $2"
  exec /usr/bin/open "$2"
fi
echo "ShipIt stand-in: nothing to do for $*" >&2
exit 1
`;

function shimFramework() {
  return path.join(app, "Contents", "Frameworks", "Squirrel.framework");
}

function makeShipItShim() {
  const framework = shimFramework();
  const resources = path.join(framework, "Versions", "A", "Resources");
  fs.mkdirSync(resources, { recursive: true });
  fs.writeFileSync(path.join(resources, "ShipIt"), SHIPIT_SHIM, {
    mode: 0o755,
  });
  fs.writeFileSync(
    path.join(resources, "Info.plist"),
    require("plist").build({
      CFBundleIdentifier: `${baseConfig.appId}.shipit-shim`,
      CFBundleInfoDictionaryVersion: "6.0",
      CFBundleName: "Squirrel",
      CFBundlePackageType: "FMWK",
      CFBundleShortVersionString: version,
      CFBundleVersion: version,
    })
  );
  fs.symlinkSync("A", path.join(framework, "Versions", "Current"));
  fs.symlinkSync(path.join("Versions", "Current", "Resources"), path.join(framework, "Resources"));
}

function makeApp() {
  if (!fs.existsSync(exe)) {
    throw new Error(`the program ${exe} is missing: build it (--build, or cargo build --release with PPO_PACKAGED=1)`);
  }
  if (!fs.existsSync(path.join(dolphinDir, "Dolphin.app", "Contents", "MacOS", "Dolphin"))) {
    throw new Error(`${dolphinDir} has no macOS Dolphin (build-dolphin-macos.sh)`);
  }
  emptyFolder(appDir);
  const contents = path.join(app, "Contents");
  fs.mkdirSync(path.join(contents, "MacOS"), { recursive: true });
  fs.copyFileSync(exe, path.join(contents, "MacOS", productName));
  fs.chmodSync(path.join(contents, "MacOS", productName), 0o755);
  fs.writeFileSync(path.join(contents, "Info.plist"), infoPlist());
  fs.writeFileSync(path.join(contents, "PkgInfo"), "APPL????");
  const resources = path.join(contents, "Resources");
  fs.mkdirSync(resources, { recursive: true });
  fs.copyFileSync(
    path.join(launcherDir, baseConfig.directories.buildResources, "icon.icns"),
    path.join(resources, "icon.icns")
  );
  copyExtraResources(resources);
  copyPage(resources);
  makeShipItShim();
  writeAppUpdateYml(resources);
  if (args["staging-env"]) {
    fs.copyFileSync(path.resolve(args["staging-env"]), path.join(resources, "staging-env.json"));
    log(`staging-env.json put in from ${args["staging-env"]} (not for release)`);
  }
  // As electron-builder does (#840): the bundle's time is now, so Finder and LaunchServices see it new.
  const now = Date.now() / 1000;
  fs.utimesSync(app, now, now);
  log(`app: ${app}`);
}

function notary(subArgs) {
  return output("xcrun", [
    "notarytool",
    ...subArgs,
    "--key",
    process.env.APPLE_API_KEY_PATH,
    "--key-id",
    process.env.APPLE_API_KEY_ID,
    "--issuer",
    process.env.APPLE_API_ISSUER,
  ]);
}

function sleep(ms) {
  Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);
}

// Today's script's notarize(): submit, log the id, ask every 30 s for at most 40 minutes, fail with
// Apple's log unless Accepted.
function notarize(file) {
  const name = path.basename(file);
  const start = Date.now();
  log(`notarization: uploading ${name} (${Math.round(fs.statSync(file).size / 1048576)}M)`);
  const submitted = JSON.parse(notary(["submit", file, "--output-format", "json"]));
  const id = submitted.id;
  if (!id) {
    throw new Error(`notarytool submit gave no submission ID: ${JSON.stringify(submitted)}`);
  }
  log(`notarization: ${name} uploaded in ${Math.round((Date.now() - start) / 1000)}s, submission ${id}`);
  let status = "";
  for (;;) {
    sleep(30_000);
    const t = Math.round((Date.now() - start) / 1000);
    try {
      status = JSON.parse(notary(["info", id, "--output-format", "json"])).status ?? "";
      log(`notarization: ${name} ${Math.floor(t / 60)}m${t % 60}s: ${status || "unknown"}`);
    } catch (err) {
      log(`notarization: ${name} ${Math.floor(t / 60)}m${t % 60}s: notarytool info failed, retrying: ${err.message}`);
    }
    if (["Accepted", "Invalid", "Rejected"].includes(status)) {
      break;
    }
    if (t >= 2400) {
      throw new Error(`notarization of ${name}: no answer from Apple after 40 minutes (submission ${id})`);
    }
  }
  if (status !== "Accepted") {
    try {
      console.error(notary(["log", id]));
    } catch {
      // the log is a help only
    }
    throw new Error(`notarization of ${name} failed: ${status} (submission ${id})`);
  }
}

function codesign(target, extra) {
  const keychainArgs = keychain ? ["--keychain", keychain] : [];
  run("codesign", ["--force", "--sign", identity, ...keychainArgs, ...extra, target]);
}

// Inside out. The bundle's only own code is its program (one Mach-O file: no helpers or native
// modules) and the ShipIt stand-in's framework, signed first; Resources/dolphin/
// Dolphin.app is skipped and keeps the signature and entitlements build-dolphin-macos.sh gave it.
// The program is signed as part of the bundle (its Info.plist and resources sealed with it).
function sign() {
  const dolphinApp = path.join(app, "Contents", "Resources", "dolphin", "Dolphin.app");
  if (identity === "-") {
    // As today's ad-hoc path: no hardened runtime, the launcher's entitlements.
    codesign(shimFramework(), []);
    codesign(app, ["--entitlements", entitlements]);
  } else {
    if (notarizing) {
      for (const v of ["APPLE_API_KEY_PATH", "APPLE_API_KEY_ID", "APPLE_API_ISSUER"]) {
        if (!process.env[v]) {
          throw new Error(`${v} is not set: a Developer ID build must be notarized`);
        }
      }
      if (!fs.existsSync(process.env.APPLE_API_KEY_PATH)) {
        throw new Error("no API key at APPLE_API_KEY_PATH");
      }
    } else {
      log("--no-notarize: signed with the identity, not notarized (a local test build)");
    }
    if (!outputAll("codesign", ["-dvv", dolphinApp]).includes("Authority=Developer ID Application:")) {
      throw new Error("the bundled Dolphin.app is not Developer ID signed");
    }
    codesign(shimFramework(), ["--timestamp"]);
    codesign(app, ["--options", "runtime", "--timestamp", "--entitlements", entitlements]);
  }
  run("codesign", ["--verify", "--deep", "--strict", "--verbose=2", app]);
  const details = outputAll("codesign", ["-dvv", app]);
  for (const line of details.split("\n")) {
    if (/^(Identifier|Authority|TeamIdentifier|Timestamp|CodeDirectory)/.test(line)) {
      log(line);
    }
  }
  log(outputAll("codesign", ["-d", "-r-", app]).trim().split("\n").pop());
  if (notarizing && !submitTo) {
    const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "ppo-notarize-"));
    try {
      const zip = path.join(tmp, "app.zip");
      run("ditto", ["-c", "-k", "--keepParent", app, zip]);
      notarize(zip);
    } finally {
      fs.rmSync(tmp, { recursive: true, force: true });
    }
    run("xcrun", ["stapler", "staple", app]);
    run("xcrun", ["stapler", "validate", app]);
    run("spctl", ["--assess", "--type", "execute", "-vv", app]);
  } else if (notarizing) {
    log("notarization: the DMG is submitted after packaging, without waiting (MAC_NOTARY_SUBMIT)");
  }
}

// The DMG, the zip and latest-mac.yml: electron-builder with electron-builder.json as it is, around
// the signed bundle (--prepackaged: it packs nothing and signs nothing of the app), as the second
// step of today's script. With an identity electron-builder signs the DMG (dmg.sign) before
// latest-mac.yml records its sha512.
async function makeDistributables() {
  const { build: electronBuilder, Platform, Arch } = require("electron-builder");
  process.env.CSC_IDENTITY_AUTO_DISCOVERY = "false";
  const signing = identity === "-" ? { identity: null } : { identity, hardenedRuntime: false };
  const config = {
    ...baseConfig,
    extraMetadata: { ...baseConfig.extraMetadata, version },
    // electron-builder.json's packing hooks (Linux's Steam wrapper, macOS notarizing): nothing is packed.
    afterPack: undefined,
    afterSign: undefined,
    directories: { ...baseConfig.directories, output: out },
    mac: {
      ...baseConfig.mac,
      ...signing,
      hardenedRuntime: false,
      notarize: false,
    },
    dmg: { ...baseConfig.dmg, ...(identity === "-" ? {} : { sign: true }) },
  };
  if (keychain) {
    process.env.CSC_KEYCHAIN = keychain;
  }
  const artifacts = await electronBuilder({
    projectDir: launcherDir,
    prepackaged: app,
    targets: Platform.MAC.createTarget(["dmg", "zip"], arch === "arm64" ? Arch.arm64 : Arch.x64),
    publish: "never",
    config,
  });
  for (const artifact of artifacts) {
    log(`made ${artifact}`);
  }
  if (arch === "x64") {
    // electron-builder names the feed file the same for every architecture; an Intel launcher reads
    // its own (update_engine/rules.rs, channel_name).
    fs.renameSync(path.join(out, "latest-mac.yml"), path.join(out, "latest-mac-x64.yml"));
  }
  const dmgs = fs.readdirSync(out).filter((name) => name.endsWith(".dmg"));
  if (identity !== "-") {
    for (const name of dmgs) {
      const dmg = path.join(out, name);
      run("codesign", ["--verify", "--strict", dmg]);
      if (!outputAll("codesign", ["-dvv", dmg]).includes("Timestamp=")) {
        throw new Error(`${dmg} has no secure timestamp`);
      }
      if (notarizing && !submitTo) {
        notarize(dmg);
      }
    }
    if (notarizing && submitTo) {
      if (dmgs.length !== 1) {
        throw new Error(`MAC_NOTARY_SUBMIT expects one DMG, found ${dmgs.length}`);
      }
      const dmg = path.join(out, dmgs[0]);
      log(`notarization: uploading ${dmgs[0]}, not waiting for Apple`);
      const id = JSON.parse(notary(["submit", dmg, "--output-format", "json"])).id;
      if (!id) {
        throw new Error("notarytool submit gave no submission ID");
      }
      fs.mkdirSync(path.dirname(submitTo), { recursive: true });
      fs.writeFileSync(submitTo, `${JSON.stringify({ id, version, file: dmgs[0] })}\n`);
      log(`notarization: submitted ${dmgs[0]} as ${id} (version ${version}); written to ${submitTo}`);
    }
  }
}

if (args.build) {
  build();
}
makeApp();
sign();
if (!args["app-only"]) {
  await makeDistributables();
}
