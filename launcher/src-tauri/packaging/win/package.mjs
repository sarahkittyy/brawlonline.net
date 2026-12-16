// The launcher packaged for Windows: the install folder (<out>\win-unpacked), the NSIS installer
// around it and latest.yml.
//
// electron-builder is the packaging tool: it makes the installer from its own NSIS template,
// electron-builder.json and .erb/scripts/installer.nsh (with installer.nsh here, which adds the
// WebView2 runtime check), around the folder this script lays out (`prepackaged`): Brawl Online.exe,
// and in resources\ the page (dist\renderer), its bridge (dist\tauri\bridge.js), electron-builder.json's
// extraResources (LICENSE, NOTICE, the icons, the bundled Dolphin, the plugin) and app-update.yml.
// The installer installs per user by default (all users on request) into
// %LOCALAPPDATA%\Programs\Brawl Online, registers .brep files and makes the shortcuts; brawlonline:
// links are registered by the launcher when it runs. latest.yml has the update feed's fields
// (version, files, path, sha512, releaseDate; no blockmap: nsis.differentialPackage is false).
//
//   node src-tauri/packaging/win/package.mjs [--build] [--folder | --installer] [options]
//
//   --build               first build the page, its bridge and the program (production, packaged)
//   --folder              only make <out>\win-unpacked (to sign its programs before --installer)
//   --installer           only make the installer and latest.yml from an existing <out>\win-unpacked
//   --out <dir>           default release\build\tauri (git-ignored)
//   --exe <file>          the program; default <CARGO_TARGET_DIR or src-tauri\target>\release\brawl-online.exe
//   --dist <dir>          the page's build (renderer\, tauri\bridge.js); default <out>\dist with --build,
//                         else release\app\dist
//   --dolphin <dir>       the bundled Dolphin; default release\dolphin (electron-builder.json)
//   --plugins <dir>       default release\plugins
//   --version <v>         the version; default release\app\package.json's (as electron-builder reads it),
//                         or the bundled Dolphin's when that file's is another (below)
//   --any-dolphin         package a bundled Dolphin of another version than the launcher's (a test of
//                         the installer or the update feed only: such a launcher refuses its Dolphin)
//   --webview2 <file>     the WebView2 Evergreen bootstrapper; default: downloaded from Microsoft into
//                         <out>\cache once
//
// Signing (CI only): with WIN_SIGN_ACCOUNT, WIN_SIGN_ENDPOINT, WIN_SIGN_PROFILE and WIN_SIGN_PUBLISHER
// set, as CI's packaging step sets them, electron-builder signs the installer, its uninstaller and
// elevate.exe, and app-update.yml names the publisher. The programs of the folder (Brawl Online.exe,
// resources\**\*.exe) are not signed by electron-builder for a prepackaged folder: sign them between
// --folder and --installer. An installed signed launcher refuses an update whose installer is not
// signed by that publisher ("not signed by the application owner"): the certificate's subject CN
// must be exactly WIN_SIGN_PUBLISHER, and an unsigned local build is for installing by hand only.
// (The signature check runs Windows PowerShell's Get-AuthenticodeSignature through cmd.exe; through
// a very long PATH cmd.exe finds neither chcp nor powershell.exe and the check is skipped.)
//
// The version: the launcher refuses a bundled Dolphin of another release (bundled_dolphin.rs, "The
// bundled Dolphin (...) is X, not the launcher's Y"). CI stamps the same version into
// release\app\package.json and the Dolphin it builds (stamp-version.sh, dolphin.json). A local
// build usually carries a released Dolphin (--dolphin) and an unstamped package.json (0.1.0), so
// without --version the package takes the bundled Dolphin's version (dolphin.json) for the page, the
// program and the installer; --version of another release than the Dolphin's is refused unless
// --any-dolphin. The checkout's files are not changed: the page gets the version through
// webpack.versioned.ts, the program through TAURI_CONFIG.
//
// Run from launcher\ with node (npm run tauri:package:win).

import { execFileSync } from "node:child_process";
import fs from "node:fs";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const launcherDir = path.resolve(here, "..", "..", "..");
const require = createRequire(path.join(launcherDir, "package.json"));

const WEBVIEW2_BOOTSTRAPPER_URL = "https://go.microsoft.com/fwlink/p/?LinkId=2124703";
const WEBVIEW2_FILE = "MicrosoftEdgeWebview2Setup.exe";

function parseArgs(argv) {
  const flags = new Set(["--build", "--folder", "--installer", "--any-dolphin"]);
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
const out = path.resolve(launcherDir, args.out ?? path.join("release", "build", "tauri"));
const unpacked = path.join(out, "win-unpacked");
const baseConfig = JSON.parse(fs.readFileSync(path.join(launcherDir, "electron-builder.json"), "utf8"));
const appPackage = JSON.parse(fs.readFileSync(path.join(launcherDir, baseConfig.directories.app, "package.json"), "utf8"));
const dolphinDir = path.resolve(launcherDir, args.dolphin ?? path.join("release", "dolphin"));
const version = packageVersion();
const targetDir = process.env.CARGO_TARGET_DIR || path.join(launcherDir, "src-tauri", "target");
const exe = path.resolve(args.exe ?? path.join(targetDir, "release", "brawl-online.exe"));
const dist = path.resolve(launcherDir, args.dist ?? (args.build ? path.join(out, "dist") : path.join("release", "app", "dist")));
const signing = process.env.WIN_SIGN_ACCOUNT
  ? {
      codeSigningAccountName: process.env.WIN_SIGN_ACCOUNT,
      endpoint: process.env.WIN_SIGN_ENDPOINT,
      certificateProfileName: process.env.WIN_SIGN_PROFILE,
      publisherName: process.env.WIN_SIGN_PUBLISHER,
    }
  : null;

function log(text) {
  console.log(`[package] ${text}`);
}

// The release part of a version, as bundled_dolphin.rs `release_of` compares them.
function releaseOf(v) {
  return String(v).trim().split(/[-+]/)[0];
}

// The package's version (the header above): --version, else release\app\package.json's, else (when
// that is another release than the bundled Dolphin's) the Dolphin's. Only --installer of an existing
// folder skips the Dolphin's check (the folder was checked when it was made).
function packageVersion() {
  const manifest = path.join(dolphinDir, "dolphin.json");
  const installerOnly = args.installer && !args.folder && !args.build;
  let dolphin = null;
  if (fs.existsSync(manifest)) {
    dolphin = JSON.parse(fs.readFileSync(manifest, "utf8")).version ?? null;
  }
  if (args.version) {
    if (dolphin && releaseOf(dolphin) !== releaseOf(args.version) && !args.anyDolphin && !installerOnly) {
      throw new Error(
        `--version ${args.version}, but the bundled Dolphin (${dolphinDir}) is ${dolphin}: the launcher would refuse it. ` +
          `Pass --version ${dolphin}, a Dolphin built as ${args.version} (build-dolphin-windows.ps1 -Version), or --any-dolphin for a package whose Dolphin does not matter`,
      );
    }
    return args.version;
  }
  if (dolphin && releaseOf(dolphin) !== releaseOf(appPackage.version) && !args.anyDolphin) {
    console.log(`[package] version ${dolphin}: the bundled Dolphin's (release\\app\\package.json says ${appPackage.version})`);
    return dolphin;
  }
  if (!dolphin && !installerOnly) {
    console.log(`[package] ${manifest} is missing: version ${appPackage.version} (release\\app\\package.json)`);
  }
  return appPackage.version;
}

function run(program, programArgs, env = {}) {
  log(`${program} ${programArgs.join(" ")}`);
  execFileSync(program, programArgs, { cwd: launcherDir, stdio: "inherit", env: { ...process.env, ...env } });
}

// --build: the page (production, as `npm run build:renderer` and `tauri:build:bridge`, into <out>\dist so
// the checkout's release\app\dist is left alone) and the program (release, PPO_PACKAGED=1: env.rs).
function build() {
  const webpack = path.join(launcherDir, "node_modules", "webpack", "bin", "webpack.js");
  const env = { NODE_ENV: "production", TS_NODE_TRANSPILE_ONLY: "true" };
  // The page's __VERSION__ is release\app\package.json's unless the package has another version.
  const stamped = version === appPackage.version;
  const packageJson = path.join(out, "cache", "package.json");
  if (!stamped) {
    fs.mkdirSync(path.dirname(packageJson), { recursive: true });
    fs.writeFileSync(packageJson, JSON.stringify({ ...appPackage, version }, null, 2) + "\n");
  }
  const webpackConfig = (name) => {
    const file = path.join(launcherDir, ".erb", "configs", name);
    return stamped
      ? { config: file, env }
      : {
          config: path.join(here, "webpack.versioned.ts"),
          env: { ...env, PPO_WEBPACK_CONFIG: file, PPO_PACKAGE_VERSION: version, PPO_PACKAGE_JSON: packageJson },
        };
  };
  for (const [name, output] of [
    ["webpack.config.tauri.bridge.ts", path.join(dist, "tauri")],
    ["webpack.config.renderer.prod.ts", path.join(dist, "renderer")],
  ]) {
    const which = webpackConfig(name);
    run(process.execPath, [webpack, "--config", which.config, "--output-path", output], which.env);
  }
  const autoKeys = path.join(launcherDir, "node_modules", "i18next-auto-keys", "package.json");
  const bin = JSON.parse(fs.readFileSync(autoKeys, "utf8")).bin;
  const cli = path.join(path.dirname(autoKeys), typeof bin === "string" ? bin : bin["i18next-auto-keys"]);
  run(process.execPath, [cli, "convert", "--batch", "--output", path.join(dist, "renderer", "i18n")]);
  // The version the program reports (tauri.conf.json reads release\app\package.json) is the package's.
  const tauriConfig = version !== appPackage.version ? { TAURI_CONFIG: JSON.stringify({ version }) } : {};
  run("cargo", ["build", "--release", "-p", "brawl-online-launcher", "--manifest-path", path.join("src-tauri", "Cargo.toml")], {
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
    } else {
      fs.mkdirSync(to, { recursive: true });
      fs.copyFileSync(source, target);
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

// electron-builder.json's extraResources, as electron-builder copies them: "LICENSE", "NOTICE" and
// {from, to, filter} with the two kinds of filter it has ("**/*" with "!**/*.md", or file names).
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

// The page and its bridge, where env.rs looks for them in a packaged build: resources\dist. As
// electron-builder.json's "files", without source maps and .md files.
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

// app-update.yml as electron-builder's PublishManager writes it after packing (a prepackaged
// folder is not packed, so it is written here): the publish configuration, the updater's cache
// folder and, for a signed build, the publisher the old launcher checks the next installer against.
function writeAppUpdateYml(resources) {
  const { serializeToYaml } = require("builder-util");
  const config = { ...baseConfig.publish, updaterCacheDirName: `${appPackage.name}-updater` };
  if (signing) {
    config.publisherName = [signing.publisherName];
  }
  fs.writeFileSync(path.join(resources, "app-update.yml"), serializeToYaml(config));
}

// The program's application manifest. No <dpiAware>: the program makes itself per-monitor (v2)
// aware as it starts, which a manifest's setting would prevent. The rest: run as the invoker,
// Windows 10 and 11 known (supportedOS: GetVersionEx and other version-dependent behaviour), common
// controls 6, no window filtering.
const APP_MANIFEST =
  '<?xml version="1.0" encoding="UTF-8"?>\n<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">\n' +
  '<asmv3:application xmlns:asmv3="urn:schemas-microsoft-com:asm.v3"><asmv3:windowsSettings xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">' +
  '<disableWindowFiltering xmlns="http://schemas.microsoft.com/SMI/2011/WindowsSettings">true</disableWindowFiltering></asmv3:windowsSettings></asmv3:application>' +
  '<trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges><requestedExecutionLevel level="asInvoker" uiAccess="false"/></requestedPrivileges></security></trustInfo>' +
  '<dependency><dependentAssembly><assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/></dependentAssembly></dependency>' +
  '<compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application><supportedOS Id="{e2011457-1546-43c5-a5fe-008deee3d3f0}"/><supportedOS Id="{35138b9a-5d96-4fbd-8e2d-a2440225f93a}"/>' +
  '<supportedOS Id="{4a2f28e3-53b9-4441-ba9c-d69d4a4a6e38}"/><supportedOS Id="{1f676c76-80e1-4239-95bb-83d0f6d0da78}"/><supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>' +
  '<maxversiontested Id="10.0.18362.0"/></application></compatibility></assembly>\n';
const EN_US = 1033;
const RT_ICON = 3;
const RT_GROUP_ICON = 14;
const RT_VERSION = 16;
const RT_MANIFEST = 24;

// Readies the program's resources for electron-builder's edit: the version resource in English
// (United States) with nothing in it yet, the manifest above, and no icon (tauri-build's icon group
// 32512, which nothing loads: the window's icon comes from resources\assets\icon.ico), so the edit
// below gives icon group 1 and its icons and the version strings, all in en-US.
function prepareResources(file) {
  const resedit = require("resedit");
  const executable = resedit.NtExecutable.from(fs.readFileSync(file));
  const res = resedit.NtExecutableResource.from(executable);
  const old = resedit.Resource.VersionInfo.fromEntries(res.entries)[0];
  res.entries = res.entries.filter((e) => ![RT_ICON, RT_GROUP_ICON, RT_VERSION, RT_MANIFEST].includes(e.type));
  const vi = resedit.Resource.VersionInfo.create(EN_US, old ? old.fixedInfo : {}, [{ lang: EN_US, codepage: 1200, values: {} }]);
  vi.outputToResourceEntries(res.entries);
  const manifest = Buffer.from(APP_MANIFEST, "utf8");
  res.entries.push({ type: RT_MANIFEST, id: 1, lang: EN_US, codepage: 0, bin: manifest.buffer.slice(manifest.byteOffset, manifest.byteOffset + manifest.byteLength) });
  res.outputResource(executable);
  fs.writeFileSync(file, Buffer.from(executable.generate()));
}

// The program's version resource and icon, written by electron-builder's own code
// (WinPackager.signAndEditResources' strings, the same resedit calls).
async function editExecutable(file) {
  prepareResources(file);
  const { editWindowsResources } = require("app-builder-lib/out/util/resEdit");
  const productName = baseConfig.productName;
  const companyName = appPackage.author?.name ?? null;
  // AppInfo's buildVersion and getVersionInWeirdWindowsForm().
  const [major, minor, patch] = version.split(".").map((part) => parseInt(part, 10));
  const e = process.env;
  const buildNumber =
    baseConfig.buildNumber || e.BUILD_NUMBER || e.TRAVIS_BUILD_NUMBER || e.APPVEYOR_BUILD_NUMBER || e.CIRCLE_BUILD_NUM || e.BUILD_BUILDNUMBER || e.CI_PIPELINE_IID;
  const fileVersion = baseConfig.buildVersion ?? (buildNumber && buildNumber.trim() ? `${version}.${buildNumber}` : version);
  const versionStrings = {
    FileDescription: productName,
    ProductName: productName,
    LegalCopyright: baseConfig.copyright ?? `Copyright © ${new Date().getFullYear()} ${companyName || productName}`,
    InternalName: productName,
    OriginalFilename: "",
  };
  if (companyName != null) {
    versionStrings.CompanyName = companyName;
  }
  await editWindowsResources({
    file,
    versionStrings,
    fileVersion,
    productVersion: `${major}.${minor ?? 0}.${patch ?? 0}.${buildNumber && /^\d+$/.test(buildNumber) ? buildNumber : "0"}`,
    requestedExecutionLevel: baseConfig.win?.requestedExecutionLevel,
    iconPath: path.join(launcherDir, baseConfig.directories.buildResources, "icon.ico"),
  });
}

async function makeFolder() {
  if (!fs.existsSync(exe)) {
    throw new Error(`the program ${exe} is missing: build it (--build, or cargo build --release with PPO_PACKAGED=1)`);
  }
  emptyFolder(unpacked);
  const exeName = `${baseConfig.productName}.exe`;
  fs.copyFileSync(exe, path.join(unpacked, exeName));
  const resources = path.join(unpacked, "resources");
  copyExtraResources(resources);
  copyPage(resources);
  writeAppUpdateYml(resources);
  await editExecutable(path.join(unpacked, exeName));
  log(`folder: ${unpacked}`);
}

// The WebView2 Evergreen bootstrapper the installer carries (installer.nsh): Microsoft's, checked
// to be signed by Microsoft before it is used.
async function webView2Bootstrapper() {
  let file = args.webview2 && path.resolve(args.webview2);
  if (!file) {
    file = path.join(out, "cache", WEBVIEW2_FILE);
    if (!fs.existsSync(file)) {
      log(`downloading ${WEBVIEW2_BOOTSTRAPPER_URL}`);
      const response = await fetch(WEBVIEW2_BOOTSTRAPPER_URL, { redirect: "follow" });
      if (!response.ok) {
        throw new Error(`the WebView2 bootstrapper: ${response.status} ${response.statusText}`);
      }
      fs.mkdirSync(path.dirname(file), { recursive: true });
      fs.writeFileSync(file, Buffer.from(await response.arrayBuffer()));
    }
  }
  const check = execFileSync(
    "powershell.exe",
    ["-NoProfile", "-NonInteractive", "-Command", "$s = Get-AuthenticodeSignature -LiteralPath $env:PPO_SIGNED_FILE; \"$($s.Status)|$($s.SignerCertificate.Subject)\""],
    // Without PSModulePath: one inherited from PowerShell 7 keeps Windows PowerShell from loading its
    // own Security module.
    { encoding: "utf8", env: { ...process.env, PSModulePath: undefined, PPO_SIGNED_FILE: file } },
  ).trim();
  const [status, subject] = check.split("|");
  if (status !== "Valid" || !/(^|,\s*)O=Microsoft Corporation(,|$)/.test(subject)) {
    throw new Error(`the WebView2 bootstrapper ${file} is not signed by Microsoft: ${check}`);
  }
  log(`WebView2 bootstrapper: ${file} (${status}, ${subject})`);
  return file;
}

async function makeInstaller() {
  if (!fs.existsSync(path.join(unpacked, `${baseConfig.productName}.exe`))) {
    throw new Error(`${unpacked} has no program: run with --folder first`);
  }
  const bootstrapper = await webView2Bootstrapper();
  const { build: electronBuilder, Platform } = require("electron-builder");
  // Only what differs from electron-builder.json: electron-builder loads that file from projectDir
  // itself and deep-merges this object into it, concatenating arrays (so passing the whole file
  // again listed every protocol and extraResources entry twice).
  const config = {
    extraMetadata: { version },
    // electron-builder.json's packing hooks (Linux's Steam wrapper, macOS notarizing): a
    // prepackaged folder is not packed. null, not undefined: the merge skips undefined values.
    afterPack: null,
    afterSign: null,
    directories: { output: out },
    // .erb/scripts/installer.nsh, plus the WebView2 runtime check (installer.nsh here).
    nsis: { include: path.relative(launcherDir, path.join(here, "installer.nsh")) },
    ...(signing && {
      win: {
        azureSignOptions: {
          codeSigningAccountName: signing.codeSigningAccountName,
          endpoint: signing.endpoint,
          certificateProfileName: signing.certificateProfileName,
          publisherName: signing.publisherName,
        },
      },
    }),
  };
  // makensis reads the bootstrapper's path from its environment (installer.nsh).
  process.env.PPO_WEBVIEW2_BOOTSTRAPPER = bootstrapper;
  const artifacts = await electronBuilder({
    projectDir: launcherDir,
    prepackaged: unpacked,
    targets: Platform.WINDOWS.createTarget(["nsis"]),
    publish: "never",
    config,
  });
  for (const artifact of artifacts) {
    log(`made ${artifact}`);
  }
}

const both = !args.folder && !args.installer;
if (args.build) {
  build();
}
if (args.folder || both) {
  await makeFolder();
}
if (args.installer || both) {
  await makeInstaller();
}
