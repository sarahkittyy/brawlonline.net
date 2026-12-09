// Installs our game plugin (PPOnline.rel) into a launcher-managed copy of the user's P+ SD card,
// the way `tools/sdcard/patch_sd.py SRC DST --plugin PPOnline.rel` does. The user's own card and
// the template it was seeded from are only ever read.
//
// SPDX-License-Identifier: GPL-3.0-or-later

import { FatImage } from "@brawl_assets/fat32";
import { Fat32Volume } from "@brawl_assets/fat32_writer";
import { createHash } from "crypto";
import fs from "fs";
import path from "path";
import type { ByteProgress, CopyOptions } from "utils/copy_file";
import { copyFileWithProgress } from "utils/copy_file";

import type { FreeBytes } from "./disk_space";
import { asDiskSpaceError, ensureFreeSpace } from "./disk_space";
import type { PluginLocation } from "./paths";
import { PLUGIN_SD_PATH } from "./paths";

export const PATCHED_SD_IMAGE_NAME = "sd.raw";
export const PATCHED_SD_MANIFEST_NAME = "manifest.json";
const SD_COPY_SYNC_BYTES = 64 * 1024 * 1024;

/**
 * P+'s own replays: with its Code Menu's "Autosave Replays" ON (the netplay menu's default) the
 * game writes every match to `/Project+/rp/rp_YYMMDD_HHMM_SS.bin` (2-110 KB). P+'s card has
 * about 40 MB free, and the copy keeps what the game writes, so they filled it: on a full card
 * the write fails and P+ tries again for good, and the game never leaves the results screen (bug
 * report #48). The plugin turns autosave off online; offline games still write them.
 */
export const PPLUS_REPLAY_DIR = "/Project+/rp";
const PPLUS_REPLAY_NAME = /^rp_\d{6}_\d{4}_\d{2}\.bin$/i;
/** Below this much free space on the copy, P+'s oldest replays are deleted... */
export const SD_LOW_FREE_BYTES = 16 * 1024 * 1024;
/** ...until this much is free (or none is left). */
export const SD_PRUNED_FREE_BYTES = 32 * 1024 * 1024;

export type PluginBinary = {
  data: Buffer;
  sha256: string;
  /** Where it was read from. */
  source: string;
};

export type PluginManifest = { file?: string; size?: number; sha256: string; version?: string };

export type PatchedSdManifest = {
  version: 1;
  source: { path: string; size: number; mtimeMs: number };
  plugin: { sha256: string; size: number; sdPath: string; from: string };
  /** The copy's `variant` (another Project+ release's files on it, pplus_versions.ts); absent: none. */
  variant?: string;
  /** The files written over the card's own on the copy (`SdInstallOptions.files`); absent: none. */
  files?: { sdPath: string; sha256: string }[];
  updatedAt: string;
};

/**
 * - `copied`: the image was (re)created from the source card and patched.
 * - `replaced`: the plugin changed and was replaced inside the existing copy.
 * - `repaired`: the plugin in the copy did not match the manifest and was rewritten.
 * - `unchanged`: nothing was written.
 */
export type SdInstallAction = "copied" | "replaced" | "repaired" | "unchanged";

export type SdInstallResult = {
  image: string;
  manifest: string;
  action: SdInstallAction;
};

export type SdInstallOptions = {
  /** The user's P+ card (`<netplay User>/Wii/sd.raw`). Read only. */
  sourceImage: string;
  /** Folder of the managed copy (`patchedSdCardFolder(userData)`). */
  outputDir: string;
  plugin: PluginBinary;
  /** Path of the plugin on the card. */
  sdPath?: string;
  /** Files or folders that must never be written (the source card, the User template). */
  protectedPaths?: string[];
  log?: (message: string) => void;
  /**
   * Bytes of the card copied so far, while a fresh copy is made (the first Play: 2 GB). Not
   * called when the existing copy is only checked or patched (milliseconds).
   */
  onProgress?: ByteProgress;
  /** Test hook: the copy-on-write clone tried before the chunked copy. */
  clone?: CopyOptions["clone"];
  /** Test hook: the free bytes on the copy's disk, checked before a copy that is not a clone. */
  freeBytes?: FreeBytes;
  /** Test hook: the free space below which P+'s replays are pruned, and the space to prune to. */
  prune?: { lowFreeBytes: number; targetFreeBytes: number };
  /**
   * Another of our Dolphins has the copy open (spectating while a game or a queue runs, or Play
   * while a replay plays). The copy is then never written, removed or read back: one the manifest
   * says is up to date is used as it is, and one that would need any change is refused
   * (`SdCardInUseError`).
   */
  inUse?: boolean;
  /**
   * Changes made to a fresh copy before the plugin is patched on (another Project+ release's files
   * for replays, pplus_versions.ts). `id` names them: a copy made with another id is made again.
   */
  variant?: { id: string; apply: (image: string) => Promise<void> };
  /**
   * Files the copy has in place of the card's own (a mod's netplay Code Menu, netplay_menu.ts), written after the
   * plugin and read back like it. One the last install wrote and this one does not list gets the card's own back.
   */
  files?: { sdPath: string; data: Buffer }[];
};

export class SdCardError extends Error {}

/** The copy needs a change, but another of our Dolphins has it open. */
export class SdCardInUseError extends SdCardError {}

/** Windows: another process has the file open without sharing it. */
function isBusy(err: unknown): boolean {
  const code = (err as NodeJS.ErrnoException | undefined)?.code;
  return code === "EBUSY" || code === "EPERM";
}

export function sha256(data: Buffer): string {
  return createHash("sha256").update(data).digest("hex");
}

/**
 * Reads the plugin binary. When the location has a manifest (packaged builds), the binary must
 * match its sha256 (and size, if given).
 */
export async function loadPlugin(location: PluginLocation): Promise<PluginBinary> {
  let data: Buffer;
  try {
    data = await fs.promises.readFile(location.binary);
  } catch (err) {
    throw new SdCardError(
      `The online game plugin was not found at ${location.binary}` +
        (location.manifest ? ". Reinstall the launcher." : ". Build game-code/PPOnline or set PPO_PLUGIN_PATH."),
    );
  }
  const digest = sha256(data);
  if (location.manifest) {
    let manifest: PluginManifest;
    try {
      manifest = JSON.parse(await fs.promises.readFile(location.manifest, "utf8"));
    } catch (err) {
      throw new SdCardError(`The online game plugin's manifest (${location.manifest}) is missing or unreadable.`);
    }
    if (
      typeof manifest.sha256 !== "string" ||
      manifest.sha256.toLowerCase() !== digest ||
      (manifest.size !== undefined && manifest.size !== data.length)
    ) {
      throw new SdCardError(
        `The online game plugin (${location.binary}) does not match its manifest. Reinstall the launcher.`,
      );
    }
  }
  return { data, sha256: digest, source: location.binary };
}

function samePathOrInside(target: string, protectedPath: string): boolean {
  const norm = (p: string) => {
    const r = path.resolve(p);
    return process.platform === "win32" || process.platform === "darwin" ? r.toLowerCase() : r;
  };
  const t = norm(target);
  const p = norm(protectedPath);
  return t === p || t.startsWith(p.endsWith(path.sep) ? p : p + path.sep);
}

async function sameFile(a: string, b: string): Promise<boolean> {
  try {
    const [sa, sb] = await Promise.all([fs.promises.stat(a, { bigint: true }), fs.promises.stat(b, { bigint: true })]);
    return sa.ino !== BigInt(0) && sa.ino === sb.ino && sa.dev === sb.dev;
  } catch {
    return false;
  }
}

/** Throws if `target` is (or is inside) a protected path, or is the same file as one. */
export async function assertNotProtected(target: string, protectedPaths: string[]): Promise<void> {
  for (const p of protectedPaths) {
    if (samePathOrInside(target, p) || (await sameFile(target, p))) {
      throw new SdCardError(`Refusing to modify ${target}: it is the user's original SD card or template (${p}).`);
    }
  }
}

/** sha256 of a file on the card, or null if it is missing or the card cannot be read. */
export async function readFileHashFromImage(image: string, sdPath: string): Promise<string | null> {
  let fat: FatImage | null = null;
  try {
    fat = await FatImage.open(image);
    const entry = await fat.stat(sdPath);
    if (!entry || entry.isDirectory) {
      return null;
    }
    return sha256(await fat.readFile(sdPath));
  } catch {
    return null;
  } finally {
    await fat?.close().catch(() => undefined);
  }
}

/**
 * Writes `data` to `sdPath` inside `image`, then verifies: the file reads back identical through
 * the independent reader (`FatImage`), and the FAT check finds no new problem.
 */
export async function patchImage(
  image: string,
  data: Buffer,
  sdPath: string,
  opts: { protectedPaths?: string[]; removePaths?: string[]; log?: (m: string) => void } = {},
): Promise<void> {
  await assertNotProtected(image, opts.protectedPaths ?? []);
  const vol = await Fat32Volume.open(image, { writable: true });
  let before: string[];
  let after: string[];
  try {
    before = await vol.check();
    if (before.length > 0) {
      opts.log?.(`SD card ${image} already had FAT problems before patching: ${before.slice(0, 5).join("; ")}`);
    }
    for (const p of opts.removePaths ?? []) {
      await vol.delete(p);
    }
    await vol.writeFile(sdPath, data);
    await vol.flush();
    after = await vol.check();
  } finally {
    await vol.close();
  }
  const known = new Set(before);
  const added = after.filter((p) => !known.has(p));
  if (added.length > 0) {
    throw new SdCardError(`FAT check failed after writing ${sdPath}: ${added.slice(0, 5).join("; ")}`);
  }
  const readBack = await readFileHashFromImage(image, sdPath);
  if (readBack !== sha256(data)) {
    throw new SdCardError(`${sdPath} does not read back identical from ${image}`);
  }
}

export type PruneResult = { deleted: number; freeBytes: number };

/**
 * Deletes P+'s oldest replays (`PPLUS_REPLAY_DIR`, by the date and time in their names) from
 * `image` when it has less than `lowFreeBytes` free, until `targetFreeBytes` are free or none is
 * left. Nothing else on the card is touched, and with enough space the card is only read.
 */
export async function pruneGameReplays(
  image: string,
  opts: {
    lowFreeBytes?: number;
    targetFreeBytes?: number;
    protectedPaths?: string[];
    log?: (m: string) => void;
  } = {},
): Promise<PruneResult> {
  const low = opts.lowFreeBytes ?? SD_LOW_FREE_BYTES;
  const target = opts.targetFreeBytes ?? SD_PRUNED_FREE_BYTES;
  const reader = await Fat32Volume.open(image);
  let freeBytes: number;
  try {
    freeBytes = reader.freeClusters() * reader.clusterSize;
  } finally {
    await reader.close();
  }
  if (freeBytes >= low) {
    return { deleted: 0, freeBytes };
  }
  await assertNotProtected(image, opts.protectedPaths ?? []);
  const vol = await Fat32Volume.open(image, { writable: true });
  let deleted = 0;
  let before: string[];
  let after: string[];
  try {
    before = await vol.check();
    const dir = await vol.lookup(PPLUS_REPLAY_DIR);
    const replays =
      dir && dir.isDirectory
        ? (await vol.listDir(dir.firstCluster))
            .filter((e) => !e.isDirectory && PPLUS_REPLAY_NAME.test(e.name))
            .map((e) => e.name)
            .sort()
        : [];
    for (const name of replays) {
      if (freeBytes >= target) {
        break;
      }
      await vol.delete(`${PPLUS_REPLAY_DIR}/${name}`);
      deleted++;
      freeBytes = vol.freeClusters() * vol.clusterSize;
    }
    await vol.flush();
    after = await vol.check();
  } finally {
    await vol.close();
  }
  const known = new Set(before);
  const added = after.filter((p) => !known.has(p));
  if (added.length > 0) {
    throw new SdCardError(`FAT check failed after deleting P+ replays: ${added.slice(0, 5).join("; ")}`);
  }
  opts.log?.(
    `SD card ${image} had little free space: deleted ${deleted} of P+'s oldest replays, ` +
      `${(freeBytes / 1024 / 1024).toFixed(1)} MB free now`,
  );
  return { deleted, freeBytes };
}

async function readManifest(file: string): Promise<PatchedSdManifest | null> {
  try {
    const m = JSON.parse(await fs.promises.readFile(file, "utf8"));
    if (m && m.version === 1 && m.source && m.plugin && typeof m.plugin.sha256 === "string") {
      return m as PatchedSdManifest;
    }
  } catch {
    // missing or unreadable: start over
  }
  return null;
}

async function writeJsonAtomic(file: string, value: unknown): Promise<void> {
  const tmp = `${file}.tmp`;
  await fs.promises.writeFile(tmp, JSON.stringify(value, null, 2) + "\n");
  await fs.promises.rename(tmp, file);
}

async function exists(p: string): Promise<boolean> {
  try {
    await fs.promises.access(p);
    return true;
  } catch {
    return false;
  }
}

/**
 * Makes sure `<outputDir>/sd.raw` is the user's card with the current plugin installed.
 * Idempotent: when nothing changed only the plugin and the FAT are read back and nothing is written.
 *
 * - copy missing, manifest missing, source changed (path, size or mtime), or the copy's size is
 *   not the source's → fresh copy + patch;
 * - plugin changed → the plugin is replaced inside the existing copy (keeps what the game wrote);
 * - otherwise the plugin is read back and re-written only if its sha256 does not match.
 * If patching the existing copy fails, the copy is recreated from the source once.
 * Before the patch, a copy (or fresh copy) with little free space loses P+'s oldest replays
 * (`pruneGameReplays`).
 * The manifest is written last, after the image verified.
 */
export async function installPluginOnSdCard(opts: SdInstallOptions): Promise<SdInstallResult> {
  const sdPath = opts.sdPath ?? PLUGIN_SD_PATH;
  const log = opts.log ?? (() => undefined);
  const image = path.join(opts.outputDir, PATCHED_SD_IMAGE_NAME);
  const manifestFile = path.join(opts.outputDir, PATCHED_SD_MANIFEST_NAME);
  const protectedPaths = [opts.sourceImage, ...(opts.protectedPaths ?? [])];
  const plugin = opts.plugin;
  const files = opts.files ?? [];
  const filesKey = files.map((f) => ({ sdPath: f.sdPath, sha256: sha256(f.data) }));

  let srcStat: fs.Stats;
  try {
    srcStat = await fs.promises.stat(opts.sourceImage);
  } catch {
    throw new SdCardError(`The Project+ SD card was not found at ${opts.sourceImage}.`);
  }
  await assertNotProtected(image, protectedPaths);
  await assertNotProtected(manifestFile, protectedPaths);
  await fs.promises.mkdir(opts.outputDir, { recursive: true });

  const manifest = await readManifest(manifestFile);
  const imageExists = await exists(image);
  const source = { path: path.resolve(opts.sourceImage), size: srcStat.size, mtimeMs: srcStat.mtimeMs };
  const sourceChanged =
    !manifest ||
    manifest.source.path !== source.path ||
    manifest.source.size !== source.size ||
    manifest.source.mtimeMs !== source.mtimeMs ||
    manifest.variant !== opts.variant?.id;

  // A failed prune leaves the copy as it was (the FAT check after it found a problem the delete
  // made, or the card could not be read): Play goes on, as before pruning existed.
  const prune = async (img: string) => {
    try {
      await pruneGameReplays(img, {
        lowFreeBytes: opts.prune?.lowFreeBytes,
        targetFreeBytes: opts.prune?.targetFreeBytes,
        protectedPaths,
        log,
      });
    } catch (err) {
      if (isBusy(err)) {
        throw err;
      }
      log(`Could not delete P+'s old replays on ${img}: ${err instanceof Error ? err.message : String(err)}`);
    }
  };

  const finish = async (action: SdInstallAction): Promise<SdInstallResult> => {
    if (action !== "unchanged" || !manifest) {
      const next: PatchedSdManifest = {
        version: 1,
        source,
        plugin: { sha256: plugin.sha256, size: plugin.data.length, sdPath, from: plugin.source },
        ...(opts.variant ? { variant: opts.variant.id } : {}),
        ...(filesKey.length ? { files: filesKey } : {}),
        updatedAt: new Date().toISOString(),
      };
      await writeJsonAtomic(manifestFile, next);
    }
    return { image, manifest: manifestFile, action };
  };

  const sameFiles = JSON.stringify(manifest?.files ?? []) === JSON.stringify(filesKey);

  // The listed files, and the card's own back for one the copy had from an earlier install and no longer lists.
  const writeFiles = async (img: string, previous: { sdPath: string }[]) => {
    for (const f of files) {
      await patchImage(img, f.data, f.sdPath, { protectedPaths, log });
    }
    const listed = new Set(files.map((f) => f.sdPath.toLowerCase()));
    const dropped = previous.filter((f) => !listed.has(f.sdPath.toLowerCase()));
    if (dropped.length === 0) {
      return;
    }
    const card = await FatImage.open(opts.sourceImage);
    try {
      for (const f of dropped) {
        if (await card.exists(f.sdPath)) {
          await patchImage(img, await card.readFile(f.sdPath), f.sdPath, { protectedPaths, log });
          log(`SD card copy: ${f.sdPath} is the card's own again`);
        }
      }
    } finally {
      await card.close();
    }
  };

  const freshCopy = async (): Promise<SdInstallResult> => {
    // Drop the manifest first: an interrupted copy or patch must never look up to date.
    await fs.promises.rm(manifestFile, { force: true });
    await fs.promises.rm(image, { force: true });
    const partial = `${image}.partial`;
    await fs.promises.rm(partial, { force: true });
    const started = Date.now();
    log(`Copying the SD card ${opts.sourceImage} to ${image}`);
    let how: string;
    try {
      // A copy-on-write clone where the file system has one (instant), else a chunked copy
      // with progress. Either way into `.partial`, renamed only after the patch verified.
      // Flushed every 64 MB: the patch below syncs the file, and without this that sync would
      // write the whole card after the progress already said 100 %.
      how = await copyFileWithProgress(opts.sourceImage, partial, {
        onProgress: opts.onProgress,
        clone: opts.clone,
        // Checked before the bytes are copied, so a full disk says so at once, not after the 30 to 45 s it took to
        // fill it with most of a mod's 8.8 GB card (a staging Ranked click on Cobalt, 2026-12-08).
        beforeCopy: (bytes) => ensureFreeSpace(opts.outputDir, bytes, "the SD card copy", opts.freeBytes),
        syncEvery: SD_COPY_SYNC_BYTES,
      });
      const { size } = await fs.promises.stat(partial);
      if (size !== srcStat.size) {
        throw new SdCardError(`The SD card copy has ${size} bytes, the card ${srcStat.size}.`);
      }
      const copiedIn = ((Date.now() - started) / 1000).toFixed(1);
      await prune(partial);
      if (opts.variant) {
        await opts.variant.apply(partial);
      }
      await patchImage(partial, plugin.data, sdPath, { protectedPaths, log });
      await writeFiles(partial, []);
      how = `${how} in ${copiedIn} s`;
    } catch (err) {
      await fs.promises.rm(partial, { force: true }).catch(() => undefined);
      // Measured after the partial copy is gone (a disk that filled up during the copy anyway).
      throw await asDiskSpaceError(err, opts.outputDir, "the SD card copy", { needBytes: srcStat.size });
    }
    await fs.promises.rename(partial, image);
    log(`SD card ${how}, patched; ${((Date.now() - started) / 1000).toFixed(1)} s in all`);
    return finish("copied");
  };

  if (opts.inUse) {
    // Bug report #17 (2026-10-15): Spectate while the player's game ran read the copy back, could
    // not open it, took it for broken and removed it to copy it again, which failed (EBUSY) after
    // the manifest was already gone. Nothing to check here: the running Dolphin booted this copy.
    if (
      imageExists &&
      !sourceChanged &&
      manifest!.plugin.sha256 === plugin.sha256 &&
      manifest!.plugin.sdPath === sdPath &&
      sameFiles
    ) {
      return finish("unchanged");
    }
    throw new SdCardInUseError(
      `The SD card copy ${image} needs an update, but another Dolphin has it open ` +
        `(${
          !imageExists
            ? "no copy"
            : sourceChanged
            ? "the source card changed"
            : !sameFiles
            ? "its netplay files changed"
            : "the plugin changed"
        }).`,
    );
  }

  if (!imageExists || sourceChanged) {
    return freshCopy();
  }
  // A copy of another size than its card is not whole: the game reads nothing past its end, and
  // P+'s files there come from the disc instead (bug report #230: Brawl's own Fox, Falco and
  // Ganondorf, whose folders are in the card's last 60 MB). The checks below read only the FAT
  // and the plugin, both near the start.
  const imageSize = (await fs.promises.stat(image)).size;
  if (imageSize !== source.size) {
    log(`The SD card copy ${image} has ${imageSize} bytes, its card ${source.size}; copying it again`);
    return freshCopy();
  }
  await prune(image);

  const patchInPlace = async (action: "replaced" | "repaired"): Promise<SdInstallResult> => {
    await fs.promises.rm(manifestFile, { force: true });
    try {
      const removePaths = manifest && manifest.plugin.sdPath !== sdPath ? [manifest.plugin.sdPath] : [];
      await patchImage(image, plugin.data, sdPath, { protectedPaths, removePaths, log });
      await writeFiles(image, manifest?.files ?? []);
    } catch (err) {
      if (isBusy(err)) {
        // Open in another process: a fresh copy would fail to remove it the same way.
        throw err;
      }
      log(`Patching ${image} in place failed (${err instanceof Error ? err.message : String(err)}); recreating it`);
      return freshCopy();
    }
    log(`SD card plugin ${action}: ${sdPath} (${plugin.sha256.slice(0, 12)})`);
    return finish(action);
  };

  if (manifest!.plugin.sha256 !== plugin.sha256 || manifest!.plugin.sdPath !== sdPath || !sameFiles) {
    return patchInPlace("replaced");
  }
  const onCard = await readFileHashFromImage(image, sdPath);
  if (onCard !== plugin.sha256) {
    log(`The plugin on ${image} does not match (${onCard ?? "missing"}); rewriting it`);
    return patchInPlace("repaired");
  }
  for (const f of filesKey) {
    const has = await readFileHashFromImage(image, f.sdPath);
    if (has !== f.sha256) {
      log(`${f.sdPath} on ${image} does not match (${has ?? "missing"}); rewriting it`);
      return patchInPlace("repaired");
    }
  }
  return finish("unchanged");
}

/**
 * For a bug report's system.txt: the card's size, and the fighter folders the FAT reader cannot
 * read or finds empty (bug report #230: the game played Brawl's own Fox and Falco, and P+'s
 * Fox and Falco folders are in the card's last 60 MB).
 */
export async function describeSdCard(image: string): Promise<string> {
  let size: number;
  try {
    size = (await fs.promises.stat(image)).size;
  } catch {
    return "none";
  }
  let fat: FatImage | null = null;
  try {
    fat = await FatImage.open(image);
    const fighters = (await fat.readdir("/Project+/pf/fighter")).filter(
      (e) => e.isDirectory && !e.name.startsWith("."),
    );
    const bad: string[] = [];
    for (const f of fighters) {
      const entries = await fat.readdir(`/Project+/pf/fighter/${f.name}`).catch(() => []);
      if (!entries.some((e) => !e.name.startsWith("."))) {
        bad.push(f.name);
      }
    }
    return `${size} bytes, ${fighters.length} fighter folders${
      bad.length ? `, unreadable or empty: ${bad.join(" ")}` : ""
    }`;
  } catch (err) {
    return `${size} bytes, not readable: ${err instanceof Error ? err.message : String(err)}`;
  } finally {
    await fat?.close();
  }
}

export type SdSource = PatchedSdManifest["source"];

/** The source card's identity as the manifest records it, or null when it is missing. */
export async function statSdSource(sourceImage: string): Promise<SdSource | null> {
  try {
    const st = await fs.promises.stat(sourceImage);
    return { path: path.resolve(sourceImage), size: st.size, mtimeMs: st.mtimeMs };
  } catch {
    return null;
  }
}

/**
 * After the game files moved (move_game_files.ts), points the patched copy's manifest at the
 * card's new path, so the next Play does not copy 2 GB again. Only when the manifest was made
 * from `previous` (the card before the move); a copy made from another card is left to be redone.
 */
export async function relocatePatchedSdSource(
  outputDir: string,
  previous: SdSource,
  sourceImage: string,
): Promise<boolean> {
  const manifestFile = path.join(outputDir, PATCHED_SD_MANIFEST_NAME);
  const manifest = await readManifest(manifestFile);
  const current = await statSdSource(sourceImage);
  if (
    !manifest ||
    !current ||
    manifest.source.path !== previous.path ||
    manifest.source.size !== previous.size ||
    manifest.source.mtimeMs !== previous.mtimeMs ||
    current.size !== previous.size
  ) {
    return false;
  }
  await writeJsonAtomic(manifestFile, { ...manifest, source: current });
  return true;
}
