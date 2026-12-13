// One-click Project+ HD textures (docs/design/skins.md §4): the P+ team's HD texture pack, from
// their GitHub release, unpacked into the netplay User folder's `Load/Textures/RSBE01/Project+ HD`
// with Dolphin's custom textures turned on (GFX.ini `[Settings] HiresTextures`, Graphics > Advanced >
// Load Custom Textures). Replays and renders read the same folder (playback_textures.ts).
//
// The archive is never downloaded whole: only its texture entries are read out of it (Range
// requests, remote_zip.ts), each CRC-checked, so a stopped install continues where it was. The
// archive's size and its file list (names, CRCs and sizes) are pinned, so a changed upload is refused.
import { setIniValues } from "@dolphin/brawlback/ini_text";
import type { ExtractItem, RemoteZip, ZipEntry } from "@dolphin/brawlback/remote_zip";
import { extractRemoteEntries, openRemoteZip } from "@dolphin/brawlback/remote_zip";
import { readHiresTexturesSetting } from "@dolphin/mods/mod_textures";
import { createHash } from "crypto";
import { mkdir, readFile, rename, rm, stat, writeFile } from "fs/promises";
import path from "path";

export const PPLUS_HD_PACK = {
  /** Project+ v3.2.1b's (also v3.2.0's and v3.2.1's: the same archive). */
  url: "https://github.com/Project-Plus-Development-Team/Project-Plus-Dolphin/releases/download/v3.2.1b/Project%2B.v3.2.1b.HD.Textures.zip",
  size: 270_342_223,
  /** Where the textures are in it. */
  prefix: "Project+ v3.2 HD Textures For Dolphin/Load/Textures/RSBE01/",
  /** SHA-256 of its files under `prefix` as sorted "<name>\t<crc32>\t<size>" lines. */
  listing: "990440b3e01592bda81e65f4ba9264440376d0638cb608c7322068d4ca48afac",
  /** The folder it goes in, in `Load/Textures/RSBE01`. */
  folder: "Project+ HD",
} as const;

/** Written in the pack's folder once every texture is there. */
const DONE_FILE = "brawlonline-pack.json";

export type HdTexturesState = {
  installed: boolean;
  /** Dolphin's custom textures are on (they show in game). */
  enabled: boolean;
};

export function packFolder(netplayUser: string): string {
  return path.join(netplayUser, "Load", "Textures", "RSBE01", PPLUS_HD_PACK.folder);
}

/** The hash `listing` is of. */
export function listingHash(entries: readonly ZipEntry[], prefix: string): string {
  const lines = entries
    .filter((e) => e.name.startsWith(prefix) && !e.name.endsWith("/"))
    .map((e) => `${e.name.slice(prefix.length)}\t${e.crc32 >>> 0}\t${e.size}`)
    .sort();
  return createHash("sha256").update(lines.join("\n")).digest("hex");
}

/** The pack's textures (.dds) and where each goes in `dest`; a name that would leave `dest` is refused. */
export function packItems(zip: RemoteZip, prefix: string, dest: string): ExtractItem[] {
  const base = path.resolve(dest);
  const items: ExtractItem[] = [];
  for (const entry of zip.entries) {
    if (!entry.name.startsWith(prefix) || !entry.name.toLowerCase().endsWith(".dds")) {
      continue;
    }
    const rel = entry.name.slice(prefix.length);
    const file = path.resolve(base, rel);
    if (
      rel.includes("\\") ||
      rel.split("/").some((part) => part === ".." || part === "") ||
      !file.startsWith(base + path.sep)
    ) {
      throw new Error(`The texture pack has a file it should not: ${entry.name}`);
    }
    items.push({ entry, file });
  }
  return items;
}

export async function hdTexturesState(netplayUser: string): Promise<HdTexturesState> {
  const installed = await stat(path.join(packFolder(netplayUser), DONE_FILE)).then(
    () => true,
    () => false,
  );
  return { installed, enabled: (await readHiresTexturesSetting(netplayUser)) === true };
}

/** Turns Dolphin's custom textures on or off (the netplay User folder's GFX.ini). */
export async function setCustomTextures(netplayUser: string, on: boolean): Promise<void> {
  const file = path.join(netplayUser, "Config", "GFX.ini");
  const text = await readFile(file, "utf8").catch(() => "");
  await mkdir(path.dirname(file), { recursive: true });
  const tmp = `${file}.tmp`;
  await writeFile(tmp, setIniValues(text, { Settings: { HiresTextures: on ? "True" : "False" } }));
  await rename(tmp, file);
}

/**
 * Downloads and unpacks the pack, then turns custom textures on. `onProgress`: bytes of the
 * archive read so far, of `total`.
 */
export async function installHdTextures(
  netplayUser: string,
  opts: { fetch?: typeof fetch; signal?: AbortSignal; onProgress?: (current: number, total: number) => void } = {},
): Promise<void> {
  const pack = PPLUS_HD_PACK;
  const zip = await openRemoteZip(pack.url, { fetch: opts.fetch, signal: opts.signal });
  if (zip.size !== pack.size || listingHash(zip.entries, pack.prefix) !== pack.listing) {
    throw new Error("The Project+ HD texture pack on GitHub is not the one this launcher knows.");
  }
  const dest = packFolder(netplayUser);
  await mkdir(dest, { recursive: true });
  await extractRemoteEntries(zip, packItems(zip, pack.prefix, dest), opts);
  await writeFile(
    path.join(dest, DONE_FILE),
    JSON.stringify({ url: pack.url, listing: pack.listing, at: new Date().toISOString() }),
  );
  await setCustomTextures(netplayUser, true);
}

/** Deletes the pack (only its folder; another pack the player put in `Load/Textures` stays). */
export async function removeHdTextures(netplayUser: string): Promise<void> {
  await rm(packFolder(netplayUser), { recursive: true, force: true });
}
