// One SD card per downloaded game (install/sd_card_in_place.ts). Launchers before it played a mod online on a copy of
// its card with our plugin (`<netplay>/pponline-sd-<id>/sd.raw`, made by installPluginOnSdCard), 8 GB more for each
// of Cobalt X and REX, and never deleted one (a game's older release, a deleted game: its copy stayed for good).
//
// Once, at the start of a launcher with one card per game, each copy goes: one made from a downloaded game's card as
// it is now takes that card's place (a rename: no byte is copied, and the card keeps what the game wrote to it
// online), the card's own files it has ours in place of kept beside it; every other copy is deleted.

import fs from "fs";
import path from "path";

import { type PatchedSdManifest, PATCHED_SD_IMAGE_NAME, PATCHED_SD_MANIFEST_NAME } from "../install/sd_card";

/** The folder name prefix of a mod's card copy (P+'s own copy is `pponline-sd` alone, not one of these). */
export const MOD_CARD_COPY_PREFIX = "pponline-sd-";

const INSTALLED_NAME = "installed.json";

export type CardCopy = {
  /** The copy's folder. */
  dir: string;
  /** Its card (`<dir>/sd.raw`). */
  image: string;
  /**
   * The downloaded game's card it takes the place of, with what of ours it has and the card as it came to keep the
   * card's own files from; absent: the copy is deleted (`why`).
   */
  takes?: {
    card: string;
    original: string;
    written: { sdPath: string; sha256: string }[];
    /** A game whose files were the player's own copy (`own` in installed.json): it becomes the launcher's. */
    own?: { gameDir: string; launcherPath: string | null };
  };
  why: string;
};

function inside(root: string, file: string): boolean {
  const rel = path.relative(path.resolve(root), path.resolve(file));
  return rel !== "" && !rel.startsWith("..") && !path.isAbsolute(rel);
}

async function readJson<T>(file: string): Promise<T | null> {
  try {
    return JSON.parse(await fs.promises.readFile(file, "utf8")) as T;
  } catch {
    return null;
  }
}

/**
 * The downloaded game whose files were the player's own copy at `card` (`own.sdPath` in its installed.json): its
 * folder and the player's launcher file.
 */
async function ownGameOf(
  gamesDir: string,
  card: string,
): Promise<{ gameDir: string; launcherPath: string | null } | null> {
  let ids: string[];
  try {
    ids = (await fs.promises.readdir(gamesDir, { withFileTypes: true }))
      .filter((d) => d.isDirectory())
      .map((d) => d.name);
  } catch {
    return null;
  }
  for (const id of ids) {
    const gameDir = path.join(gamesDir, id);
    const record = await readJson<{ own?: { sdPath?: string; launcherPath?: string | null } }>(
      path.join(gameDir, INSTALLED_NAME),
    );
    if (record?.own?.sdPath && path.resolve(record.own.sdPath) === path.resolve(card)) {
      return { gameDir, launcherPath: record.own.launcherPath ?? null };
    }
  }
  return null;
}

/**
 * The mod card copies in `netplayDir` and what becomes of each (only read): a whole copy made from a card as it is now
 * takes its place when that card is a downloaded game's (under `gamesDir`, a release kept for replays too) or was a
 * downloaded game's own copy of the player's; every other copy (an older release's, a deleted game's, one that
 * stopped half way, one of a card the player added) is deleted.
 */
export async function planCardCopies(netplayDir: string, gamesDir: string): Promise<CardCopy[]> {
  let entries: fs.Dirent[];
  try {
    entries = await fs.promises.readdir(netplayDir, { withFileTypes: true });
  } catch {
    return [];
  }
  const out: CardCopy[] = [];
  for (const entry of entries) {
    if (!entry.isDirectory() || !entry.name.startsWith(MOD_CARD_COPY_PREFIX)) {
      continue;
    }
    const dir = path.join(netplayDir, entry.name);
    const image = path.join(dir, PATCHED_SD_IMAGE_NAME);
    const manifest = await readJson<PatchedSdManifest>(path.join(dir, PATCHED_SD_MANIFEST_NAME));
    if (!manifest || manifest.version !== 1 || typeof manifest.source?.path !== "string" || !manifest.plugin) {
      out.push({ dir, image, why: "no finished copy" });
      continue;
    }
    const source = manifest.source;
    const [src, copy] = await Promise.all([
      fs.promises.stat(source.path).catch(() => null),
      fs.promises.stat(image).catch(() => null),
    ]);
    if (!src) {
      out.push({ dir, image, why: `its card ${source.path} is gone` });
      continue;
    }
    if (src.size !== source.size || src.mtimeMs !== source.mtimeMs || manifest.variant) {
      out.push({ dir, image, why: `its card ${source.path} changed since (another release)` });
      continue;
    }
    if (!copy || copy.size !== src.size) {
      out.push({ dir, image, why: "the copy is not whole" });
      continue;
    }
    const written = [
      { sdPath: manifest.plugin.sdPath, sha256: manifest.plugin.sha256 },
      ...(manifest.files ?? []).map((f) => ({ sdPath: f.sdPath, sha256: f.sha256 })),
    ];
    if (inside(gamesDir, source.path)) {
      out.push({
        dir,
        image,
        takes: { card: source.path, original: source.path, written },
        why: `it is ${source.path} with the online files`,
      });
      continue;
    }
    const own = await ownGameOf(gamesDir, source.path);
    if (own) {
      out.push({
        dir,
        image,
        takes: { card: path.join(own.gameDir, PATCHED_SD_IMAGE_NAME), original: source.path, written, own },
        why: `it is the player's own ${source.path} with the online files, now the downloaded game's card`,
      });
      continue;
    }
    out.push({ dir, image, why: `its card ${source.path} is one the player added, not a downloaded game` });
  }
  return out;
}

/**
 * The downloaded games whose files were the player's own copy (`own`, games.ts adopt), none of whose copies took
 * their place: the game is marked not whole, so its next download makes the launcher's own card (copied from theirs,
 * not downloaded: their card is one of the cards the download takes pieces from). Their files are left as they are.
 */
export async function releaseOwnGames(gamesDir: string, log: (message: string) => void): Promise<void> {
  let ids: string[];
  try {
    ids = (await fs.promises.readdir(gamesDir, { withFileTypes: true }))
      .filter((d) => d.isDirectory())
      .map((d) => d.name);
  } catch {
    return;
  }
  for (const id of ids) {
    const file = path.join(gamesDir, id, INSTALLED_NAME);
    const record = await readJson<{ own?: { sdPath: string }; complete?: boolean }>(file);
    if (!record?.own || !record.complete) {
      continue;
    }
    await fs.promises.writeFile(file, JSON.stringify({ ...record, complete: false }, null, 2));
    log(
      `${id} was the player's own copy at ${record.own.sdPath}: the launcher makes its own card at its next download`,
    );
  }
}

/**
 * After a copy took the place of a game that was the player's own copy: the player's launcher file copied in, and
 * the game is the launcher's (no `own` in installed.json). Their files are left as they are.
 */
export async function adoptOwnGame(
  own: { gameDir: string; launcherPath: string | null },
  log: (message: string) => void,
): Promise<void> {
  const file = path.join(own.gameDir, INSTALLED_NAME);
  const record = await readJson<Record<string, unknown> & { launcherName?: string | null }>(file);
  if (!record) {
    return;
  }
  if (own.launcherPath && record.launcherName) {
    const target = path.join(own.gameDir, "launcher", record.launcherName);
    await fs.promises.mkdir(path.dirname(target), { recursive: true });
    await fs.promises.copyFile(own.launcherPath, target);
  }
  const { own: _own, ...rest } = record as Record<string, unknown>;
  await fs.promises.writeFile(file, JSON.stringify(rest, null, 2));
  log(`${path.basename(own.gameDir)}: its card is the launcher's now (it was the player's own copy)`);
}
