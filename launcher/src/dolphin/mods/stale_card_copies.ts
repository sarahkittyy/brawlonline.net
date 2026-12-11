// The launcher's copies of a mod's card (`<netplay>/pponline-sd-<id>`, plus_family.ts) that no Play will use again.
//
// A copy is a whole card (Cobalt X and REX: 8 GB each), made from the game's card on the first Play of each release.
// Nothing deleted one: a game updated to a new release (Cobalt X 1.34 to 1.35) or deleted locally left its last
// copy behind for good, and the folder grew by a card each time.

import fs from "fs";
import path from "path";

import { type PatchedSdManifest, PATCHED_SD_IMAGE_NAME, PATCHED_SD_MANIFEST_NAME } from "../install/sd_card";

/** The folder name prefix of a mod's card copy (P+'s own copy is `pponline-sd` alone, never stale here). */
export const MOD_CARD_COPY_PREFIX = "pponline-sd-";

export type StaleCardCopy = {
  /** The copy's folder. */
  dir: string;
  /** Why it goes, for the log. */
  why: string;
};

function inside(root: string, file: string): boolean {
  const rel = path.relative(path.resolve(root), path.resolve(file));
  return rel !== "" && !rel.startsWith("..") && !path.isAbsolute(rel);
}

/**
 * The mod card copies in `netplayDir` that Play would make again from scratch or never use, and so only take room:
 *
 * - no finished copy (no manifest: a copy that stopped half way leaves its `.partial` and none);
 * - the card it was made from is not the same file any more (size or time changed: the game's next release was
 *   written over it, or the player's card was changed), as `installPluginOnSdCard` would copy it again anyway;
 * - the card it was made from is gone and was the launcher's own (under `ownedRoots`, the games folder): the game
 *   or its kept release was deleted. A card of the player's own elsewhere that is missing is kept: an unplugged
 *   drive comes back.
 *
 * Only reads.
 */
export async function findStaleCardCopies(netplayDir: string, ownedRoots: readonly string[]): Promise<StaleCardCopy[]> {
  let entries: fs.Dirent[];
  try {
    entries = await fs.promises.readdir(netplayDir, { withFileTypes: true });
  } catch {
    return [];
  }
  const out: StaleCardCopy[] = [];
  for (const entry of entries) {
    if (!entry.isDirectory() || !entry.name.startsWith(MOD_CARD_COPY_PREFIX)) {
      continue;
    }
    const dir = path.join(netplayDir, entry.name);
    let manifest: PatchedSdManifest | null = null;
    try {
      const m = JSON.parse(await fs.promises.readFile(path.join(dir, PATCHED_SD_MANIFEST_NAME), "utf8"));
      if (m && m.version === 1 && m.source && typeof m.source.path === "string") {
        manifest = m as PatchedSdManifest;
      }
    } catch {
      // none, or unreadable
    }
    if (!manifest) {
      out.push({ dir, why: "no finished copy" });
      continue;
    }
    const source = manifest.source;
    const st = await fs.promises.stat(source.path).catch(() => null);
    if (!st) {
      if (ownedRoots.some((root) => inside(root, source.path))) {
        out.push({ dir, why: `its card ${source.path} was deleted` });
      }
      continue;
    }
    if (st.size !== source.size || st.mtimeMs !== source.mtimeMs) {
      out.push({ dir, why: `its card ${source.path} changed since (another release)` });
    }
  }
  return out;
}

/** The copy's card image (`<dir>/sd.raw`). */
export function cardCopyImage(dir: string): string {
  return path.join(dir, PATCHED_SD_IMAGE_NAME);
}
