// Our Dolphin build ships inside the launcher package (`<resources>/dolphin`, electron-builder
// extraResources) and updates with it. Like Slippi, which installs its Dolphin download into
// `<userData>/netplay`, the launcher copies the bundled build there on first start and after
// each launcher update, so Dolphin's Sys folder is writable (the Brawl save template goes there)
// and the build outlives the read-only AppImage mount and the NSIS reinstall of an update.
//
// The bundle carries `dolphin.json` ({version, executable, entries, files, size}), written by
// .github/scripts/dolphin-manifest.sh. The installed copy keeps it, so a matching version means
// nothing to do, as long as every file of the bundle is still there with its size: an install
// that lost a file afterwards (prod 2026-10-13: Sys/Rollback/gp-v22.json gone, so every session
// that player started failed) is installed again. The bundle itself is checked against its own
// manifest's file count and size first: a launcher update that did not finish can leave it short
// of files (bug report #111: no Sys/Rollback/gp-v23.json, so every match ended in "Could not start
// the game"), and copying it would install the same gap, which the check above cannot see. When
// the file the bundle lacks is Dolphin's executable, an antivirus took it (bug report #205: copying
// Dolphin.exe failed with UNKNOWN, Windows' answer for a file it calls a virus, then the bundle had
// 1069 of 1070 files, short by Dolphin.exe's 24.8 MB, and installing the launcher again did not help):
// the error says so instead of only telling the player to reinstall. A bundle of another version
// than the launcher's is refused too (bug report #326: launcher 0.2.8 installed in a OneDrive
// folder kept the bundle of 0.1.129, whose Dolphin the matchmaking server turns away). The manifest
// can be new while Dolphin.exe is not (bug report #448), which only the executable's own
// `--version` tells: the launcher checks it after the set-up (isOtherReleaseDolphin).
//
// SPDX-License-Identifier: GPL-3.0-or-later

import { BASE_DOMAIN, PRODUCT_NAME } from "@common/product";
import fs from "fs";
import path from "path";
import { removeTree } from "utils/remove_tree";

import type { FreeBytes } from "./disk_space";
import { ensureFreeSpace, freeDiskBytes } from "./disk_space";

export const BUNDLED_DOLPHIN_DIR = "dolphin";
export const DOLPHIN_MANIFEST_NAME = "dolphin.json";
/** What one file counts for in the install progress, on top of its size. */
export const PROGRESS_BYTES_PER_FILE = 128 * 1024;

/** Entries of the install folder that belong to the user or the launcher, never replaced. */
export const PROTECTED_ENTRIES = new Set([
  "User",
  "pponline-sd",
  "pplus",
  // Older Project+ releases' files and cards for replays (pplus_versions.ts).
  "pplus-versions",
  // Project Punch's own SD card (project_punch/project_punch.ts).
  "project-punch",
  // EmissaryRecomp: its program, the disc's files and its settings (emissary/emissary.ts).
  "emissary-recomp",
  // Brawlback crossplay: Brawlback's Dolphin, Project+'s unchanged card (brawlback/install.ts).
  "brawlback",
  "downloads",
  // The catalog's games the launcher downloaded (games/games.ts).
  "games",
  DOLPHIN_MANIFEST_NAME,
]);
/** Where an install moves the old build before deleting it (see moveAside). */
export const OLD_DOLPHIN_DIR = ".old-dolphin";

export type DolphinBundleManifest = {
  version: string;
  /** The Dolphin executable, relative to the bundle (e.g. `Dolphin.exe`, `usr/bin/project-plus-dolphin`). */
  executable: string;
  /** Top-level entries of the bundle. */
  entries: string[];
  files: number;
  size: number;
};

export async function readDolphinManifest(dir: string): Promise<DolphinBundleManifest | null> {
  try {
    const m = JSON.parse(await fs.promises.readFile(path.join(dir, DOLPHIN_MANIFEST_NAME), "utf8"));
    if (typeof m.version !== "string" || typeof m.executable !== "string" || !Array.isArray(m.entries)) {
      return null;
    }
    return m as DolphinBundleManifest;
  } catch {
    return null;
  }
}

/**
 * The bundled Dolphin to install: `PPO_BUNDLED_DOLPHIN` if set, else `<resources>/dolphin` in a
 * packaged launcher, else none (development uses the build next to the repository).
 */
export function bundledDolphinSource(ctx: {
  env: Record<string, string | undefined>;
  isPackaged: boolean;
  resourcesPath: string;
}): string | null {
  const fromEnv = ctx.env.PPO_BUNDLED_DOLPHIN;
  if (fromEnv && fromEnv.trim() !== "") {
    return fromEnv.trim();
  }
  return ctx.isPackaged ? path.join(ctx.resourcesPath, BUNDLED_DOLPHIN_DIR) : null;
}

function checkEntryName(name: string) {
  if (
    !name ||
    name.includes("/") ||
    name.includes("\\") ||
    name === "." ||
    name === ".." ||
    name === OLD_DOLPHIN_DIR ||
    PROTECTED_ENTRIES.has(name)
  ) {
    throw new Error(`Bad entry in the bundled Dolphin's manifest: ${name}`);
  }
}

/**
 * The first file of the bundle (relative path) that `destDir` lacks or holds with another size,
 * or null when every one is in place. Symbolic links only need to exist.
 */
export async function firstMissingFile(sourceDir: string, destDir: string, entries: string[]): Promise<string | null> {
  const check = async (rel: string): Promise<string | null> => {
    const st = await fs.promises.lstat(path.join(sourceDir, rel));
    const got = await fs.promises.lstat(path.join(destDir, rel)).catch(() => null);
    if (!got) {
      return rel;
    }
    if (st.isDirectory()) {
      if (!got.isDirectory()) {
        return rel;
      }
      for (const child of await fs.promises.readdir(path.join(sourceDir, rel))) {
        const missing = await check(path.join(rel, child));
        if (missing) {
          return missing;
        }
      }
    } else if (!st.isSymbolicLink() && (!got.isFile() || got.size !== st.size)) {
      return rel;
    }
    return null;
  };
  for (const name of entries) {
    const missing = await check(name);
    if (missing) {
      return missing;
    }
  }
  return null;
}

/**
 * The files and bytes under `entries` of `dir`, counted as dolphin-manifest.sh counts them: every
 * entry that is not a directory is a file (a symbolic link too), its size that of what it points to.
 */
export async function bundleTotals(dir: string, entries: string[]): Promise<{ files: number; size: number }> {
  let files = 0;
  let size = 0;
  const count = async (p: string, isDirectory: boolean) => {
    if (isDirectory) {
      for (const child of await fs.promises.readdir(p, { withFileTypes: true })) {
        await count(path.join(p, child.name), child.isDirectory());
      }
      return;
    }
    files += 1;
    size += (await fs.promises.stat(p).catch(() => fs.promises.lstat(p))).size;
  };
  for (const name of entries) {
    const st = await fs.promises.lstat(path.join(dir, name)).catch(() => null);
    if (st) {
      await count(path.join(dir, name), st.isDirectory());
    }
  }
  return { files, size };
}

/**
 * Whether `totals` fall short of the manifest's. Only short: signing on macOS may add to a bundle
 * after its manifest is written, never take away. A manifest without totals is not checked.
 */
function shortOf(manifest: DolphinBundleManifest, totals: { files: number; size: number }): boolean {
  return manifest.files > 0 && (totals.files < manifest.files || totals.size < (manifest.size || 0));
}

function incompleteBundleMessage(files: number, manifest: DolphinBundleManifest): string {
  return (
    `The launcher's copy of Dolphin ${manifest.version} is incomplete (${files} of its ${manifest.files} ` +
    `files): its last update or install did not finish. Download ${PRODUCT_NAME} again from ` +
    `https://${BASE_DOMAIN} and install it over this one; your settings, games and save are kept.`
  );
}

/** "0.2.8" of "0.2.8" and of "0.2.8-staging.abc" (a staging build's Dolphin, tools/staging). */
function releaseOf(version: string): string {
  return version.trim().split(/[-+]/)[0];
}

/**
 * Whether the installed Dolphin's own version (LocalInstallation.getDolphinVersion, `--version`'s
 * semver) is another release than the launcher's. The manifest's version cannot tell: an update
 * whose installer could not replace a file in use falls back to an extract that ignores errors
 * (electron-builder's extractUsing7za), so the bundle can hold the new dolphin.json beside the old
 * Dolphin.exe (bug report #448: launcher 0.2.30 whose Dolphin printed 0.2.26, and every search
 * ended in "Close Dolphin and update to 0.2.30"). Only a semver is judged (a local build prints a
 * commit).
 */
export function isOtherReleaseDolphin(dolphinVersion: string | undefined, launcherVersion: string): boolean {
  const semver = dolphinVersion?.match(/\d+\.\d+\.\d+/)?.[0];
  return semver != null && semver !== releaseOf(launcherVersion);
}

/** Why Play does not start a bundled Dolphin of another release than the launcher (bug report #448). */
export function otherReleaseDolphinMessage(sourceDir: string, dolphinVersion: string, launcherVersion: string): string {
  // <install folder>/resources/dolphin
  const installFolder = path.dirname(path.dirname(sourceDir));
  const oneDrive = inOneDriveFolder(sourceDir)
    ? ` Choose a folder outside OneDrive: ${installFolder} is in one, and OneDrive can keep old files there.`
    : "";
  return (
    `${PRODUCT_NAME}'s Dolphin is still version ${dolphinVersion}, not ${releaseOf(launcherVersion)}: the ` +
    `launcher's last update could not replace it, so the server turns it away. Restart your computer, then ` +
    `download ${PRODUCT_NAME} again from https://${BASE_DOMAIN} and install it over this one ` +
    `(${installFolder}); your settings, games and save are kept.${oneDrive}`
  );
}

/** Whether `dir` is in a folder OneDrive syncs ("OneDrive", or "OneDrive - <organization>"). */
export function inOneDriveFolder(dir: string): boolean {
  return dir.split(/[\\/]/).some((part) => /^OneDrive( - .+)?$/i.test(part));
}

/** The error for a bundle from another version than the launcher's (bug report #326). */
function otherVersionBundleMessage(
  sourceDir: string,
  manifest: DolphinBundleManifest,
  launcherVersion: string,
): string {
  // <install folder>/resources/dolphin
  const installFolder = path.dirname(path.dirname(sourceDir));
  const oneDrive = inOneDriveFolder(sourceDir)
    ? ` Choose a folder outside OneDrive: ${installFolder} is in one, and OneDrive can keep old files there.`
    : "";
  return (
    `The launcher's copy of Dolphin is from version ${manifest.version}, not ${launcherVersion}: its last ` +
    `update did not replace every file. Download ${PRODUCT_NAME} again from https://${BASE_DOMAIN} and ` +
    `install it over this one; your settings, games and save are kept.${oneDrive}`
  );
}

/** The error for a bundle whose Dolphin executable is gone: an antivirus quarantined it. */
function quarantinedExecutableMessage(
  sourceDir: string,
  destDir: string,
  manifest: DolphinBundleManifest,
  platform: NodeJS.Platform,
): string {
  const name = path.basename(manifest.executable);
  const where =
    platform === "win32"
      ? " (Windows Security: Virus & threat protection > Protection history, or your own antivirus)"
      : "";
  return (
    `Your antivirus removed ${name} from the launcher's copy of Dolphin ${manifest.version}: it mistakes it ` +
    `for a threat. Restore ${name} from its quarantine${where}, add ${sourceDir} and ${destDir} to its ` +
    `exclusions, then start the launcher again. Installing ${PRODUCT_NAME} again only helps once ` +
    `the antivirus allows it.`
  );
}

/** A copy refused because Windows (or the antivirus hooked into it) calls the file a virus. */
function copyRefusedError(err: unknown, from: string, platform: NodeJS.Platform): Error {
  if (platform === "win32" && (err as NodeJS.ErrnoException).code === "UNKNOWN") {
    return new Error(
      `Windows refused to copy ${from}: an antivirus is probably blocking it as a false positive. ` +
        `Allow Brawl Online in it (restore ${path.basename(from)} if it was quarantined), then try again. ` +
        `(${(err as Error).message})`,
    );
  }
  return err as Error;
}

/**
 * Takes an old entry of the build out of the way of the new one. On Windows, a file that another
 * program has open (an antivirus scan, an overlay or recorder) is only marked for deletion: its name
 * stays taken until that program lets go, so copying the new file fails and so does every later
 * install, with EPERM even on lstat (prod 2026-10-13: "Dolphin stops working after every update"
 * until the player restarted the PC). A running executable cannot be deleted at all. Both can be
 * renamed, so the entry moves into the old-build folder first and is deleted from there.
 */
async function moveAside(from: string, to: string, log: (message: string) => void): Promise<void> {
  try {
    await fs.promises.mkdir(path.dirname(to), { recursive: true });
    await fs.promises.rename(from, to);
    return;
  } catch (err) {
    if ((err as NodeJS.ErrnoException).code === "ENOENT") {
      return;
    }
    log(`Could not move ${from} aside (${(err as Error).message}): deleting it in place`);
  }
  try {
    // A DolphinTool run that is ending gets about 10 s (linear backoff) before the install gives up.
    await removeTree(from);
  } catch (err) {
    const code = (err as NodeJS.ErrnoException).code;
    if (code === "EPERM" || code === "EBUSY" || code === "EACCES") {
      throw new Error(
        `Could not replace ${from}: another program still has the old Dolphin open (Dolphin itself, ` +
          `an antivirus scan, or an overlay or recorder). Close it or restart your computer, then ` +
          `start the launcher again. (${(err as Error).message})`,
      );
    }
    throw err;
  }
}

/** Deletes the old builds moved aside; what another program still holds goes on a later start. */
async function removeOldBuilds(destDir: string, log: (message: string) => void): Promise<void> {
  await fs.promises.rm(path.join(destDir, OLD_DOLPHIN_DIR), { recursive: true, force: true }).catch((err) => {
    log(`Some of the old Dolphin is still in use and stays until a later start: ${(err as Error).message}`);
  });
}

/**
 * Installs (or updates) the bundled Dolphin from `sourceDir` into `destDir`. Entries listed by
 * the previously installed manifest and by the new one are replaced; the User folder, the
 * patched SD card and other launcher data in `destDir` are left alone.
 */
export async function installBundledDolphin({
  sourceDir,
  destDir,
  onProgress,
  log = () => undefined,
  freeBytes = freeDiskBytes,
  platform = process.platform,
  launcherVersion,
}: {
  sourceDir: string;
  destDir: string;
  /**
   * The launcher's own version, which a release's bundle always carries (stamp-version.sh, the
   * Dolphin build scripts). A bundle of another version is never installed: an update that left
   * the old one's files in place (bug report #326: launcher 0.2.8 with the Dolphin of 0.1.129,
   * which the matchmaking server refuses) would install a Dolphin that cannot play online.
   */
  launcherVersion?: string;
  onProgress?: (current: number, total: number) => void;
  log?: (message: string) => void;
  /** Test hook: the free space on the disk of `destDir`. */
  freeBytes?: FreeBytes;
  /** Test hook: the platform the errors are worded for. */
  platform?: NodeJS.Platform;
}): Promise<{ action: "unchanged" | "installed"; manifest: DolphinBundleManifest }> {
  const manifest = await readDolphinManifest(sourceDir);
  if (!manifest) {
    throw new Error(
      `The bundled Dolphin (${sourceDir}) has no valid ${DOLPHIN_MANIFEST_NAME}. Reinstall the launcher.`,
    );
  }
  manifest.entries.forEach(checkEntryName);
  await removeOldBuilds(destDir, log);
  const installed = await readDolphinManifest(destDir);
  const sameVersion =
    installed !== null &&
    installed.version === manifest.version &&
    installed.size === manifest.size &&
    (await fs.promises.access(path.join(destDir, manifest.executable)).then(
      () => true,
      () => false,
    ));
  if (launcherVersion && releaseOf(manifest.version) !== releaseOf(launcherVersion)) {
    log(
      `The bundled Dolphin (${sourceDir}) is ${manifest.version}, not the launcher's ${launcherVersion}: ` +
        `the launcher's last update did not replace every file`,
    );
    // An install of the launcher's own version that is whole still plays.
    if (
      installed !== null &&
      releaseOf(installed.version) === releaseOf(launcherVersion) &&
      (await fs.promises.access(path.join(destDir, installed.executable)).then(
        () => true,
        () => false,
      )) &&
      !shortOf(installed, await bundleTotals(destDir, installed.entries))
    ) {
      log(`The installed Dolphin ${installed.version} is the launcher's own and complete: keeping it`);
      return { action: "unchanged", manifest: installed };
    }
    throw new Error(otherVersionBundleMessage(sourceDir, manifest, launcherVersion));
  }
  const bundled = await bundleTotals(sourceDir, manifest.entries);
  if (shortOf(manifest, bundled)) {
    // A complete install of this version (the bundle lost a file since) still plays.
    if (sameVersion && !shortOf(manifest, await bundleTotals(destDir, manifest.entries))) {
      log(
        `The bundled Dolphin ${manifest.version} has ${bundled.files} of ${manifest.files} files; the installed one is complete`,
      );
      return { action: "unchanged", manifest };
    }
    log(
      `The bundled Dolphin ${manifest.version} (${sourceDir}) has ${bundled.files} of ${manifest.files} files, ` +
        `${bundled.size} of ${manifest.size} bytes: not installing it`,
    );
    const executableThere = await fs.promises.lstat(path.join(sourceDir, manifest.executable)).then(
      () => true,
      () => false,
    );
    if (!executableThere) {
      log(`The bundled Dolphin lacks ${manifest.executable}: an antivirus most likely quarantined it`);
      throw new Error(quarantinedExecutableMessage(sourceDir, destDir, manifest, platform));
    }
    throw new Error(incompleteBundleMessage(bundled.files, manifest));
  }
  if (sameVersion) {
    const missing = await firstMissingFile(sourceDir, destDir, manifest.entries);
    if (!missing) {
      return { action: "unchanged", manifest };
    }
    log(`The installed Dolphin ${manifest.version} lacks ${missing} (or has another size): installing it again`);
  }
  log(`Installing Dolphin ${manifest.version} from ${sourceDir} into ${destDir} (was ${installed?.version ?? "none"})`);

  await fs.promises.mkdir(destDir, { recursive: true });
  // The manifest goes first (removed) and last (written): an interrupted install is redone.
  await fs.promises.rm(path.join(destDir, DOLPHIN_MANIFEST_NAME), { force: true });
  const old = new Set([...(installed?.entries ?? []), ...manifest.entries]);
  const trash = path.join(destDir, OLD_DOLPHIN_DIR, String(Date.now()));
  for (const name of old) {
    if (
      !PROTECTED_ENTRIES.has(name) &&
      name !== OLD_DOLPHIN_DIR &&
      !name.includes("/") &&
      !name.includes("\\") &&
      name !== "." &&
      name !== ".."
    ) {
      await moveAside(path.join(destDir, name), path.join(trash, name), log);
    }
  }
  await removeOldBuilds(destDir, log);
  // The old build is gone by now: the new one needs its whole size.
  await ensureFreeSpace(destDir, manifest.size || 0, "Dolphin", freeBytes);

  // Progress counts each file as its bytes plus a fixed cost: most of the bundle's ~1000 files are
  // small, and creating them takes longer than copying their bytes (by bytes alone the last 7 %
  // took most of the time).
  const total = Math.max(1, (manifest.size || 0) + (manifest.files || 0) * PROGRESS_BYTES_PER_FILE);
  let done = 0;
  onProgress?.(0, total);
  const copy = async (from: string, to: string) => {
    const st = await fs.promises.lstat(from);
    if (st.isDirectory()) {
      await fs.promises.mkdir(to, { recursive: true });
      for (const child of await fs.promises.readdir(from)) {
        await copy(path.join(from, child), path.join(to, child));
      }
    } else if (st.isSymbolicLink()) {
      await fs.promises.symlink(await fs.promises.readlink(from), to);
    } else {
      await fs.promises.copyFile(from, to).catch((err) => {
        throw copyRefusedError(err, from, platform);
      });
      await fs.promises.chmod(to, st.mode & 0o777);
      done += st.size + PROGRESS_BYTES_PER_FILE;
      onProgress?.(Math.min(done, total), total);
    }
  };
  for (const name of manifest.entries) {
    await copy(path.join(sourceDir, name), path.join(destDir, name));
  }
  if (done < total) {
    onProgress?.(total, total);
  }
  await fs.promises.writeFile(path.join(destDir, DOLPHIN_MANIFEST_NAME), JSON.stringify(manifest, null, 2) + "\n");
  log(`Dolphin ${manifest.version} installed (${manifest.files} files)`);
  return { action: "installed", manifest };
}
