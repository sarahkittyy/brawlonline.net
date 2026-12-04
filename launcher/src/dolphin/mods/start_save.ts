/**
 * The save a lobby's game starts from (docs/design/room-lobby.md, "Saves"). A lobby's starters boot the game each on
 * their own machine, so none can take the host's save; with no save at all a Brawl game makes one with Brawl's own
 * rules, items on, in every room (bug report #461, TREV#867: "Still forced to toggle items off every time I boot up a
 * room"). A game whose save is ours to give starts from it instead: a catalog game's makers' save (their rules, items
 * off), from our store, and the built-in P+'s from P+'s own release (`NetplaySave`). Every starter must start from the
 * very same files, so the host's room lists the save's key and a member starts with the host only with the same key.
 */

import { createHash } from "crypto";
import { readdir, readFile, stat } from "fs/promises";
import path from "path";

/** A Wii title's save is at most 16 MB; Dolphin reads at most 32 MB of a start save (WiiRoot.cpp). */
const MAX_SAVE_BYTES = 32 * 1024 * 1024;

/** A lobby's start save: the folder of its files (a title's `data` folder) and their key. */
export type StartSave = { dir: string; key: string };

/**
 * The key of a folder of save files: SHA-256 (64 hex digits) of each file's name, size and bytes, in name order, as
 * Dolphin copies them (its folders are left out). Null without files, or one that can't be read.
 */
export async function startSaveKey(dir: string): Promise<string | null> {
  const entries = await readdir(dir, { withFileTypes: true }).catch(() => null);
  const names = (entries ?? [])
    .filter((e) => e.isFile())
    .map((e) => e.name)
    .sort((a, b) => (a < b ? -1 : a > b ? 1 : 0));
  if (names.length === 0) {
    return null;
  }
  const hash = createHash("sha256");
  let total = 0;
  for (const name of names) {
    const bytes = await readFile(path.join(dir, name)).catch(() => null);
    total += bytes?.length ?? 0;
    if (!bytes || total > MAX_SAVE_BYTES) {
      return null;
    }
    hash.update(`${name}\0${bytes.length}\0`, "utf8").update(bytes);
  }
  return hash.digest("hex");
}

/** Each folder's last key, with its files' names, sizes and times then: P+'s save is 16 MB, read for every lobby. */
const keys = new Map<string, { stamp: string; key: string | null }>();

async function stamp(dir: string): Promise<string | null> {
  const entries = await readdir(dir, { withFileTypes: true }).catch(() => null);
  if (!entries) {
    return null;
  }
  const parts: string[] = [];
  for (const e of entries.filter((e) => e.isFile())) {
    const s = await stat(path.join(dir, e.name)).catch(() => null);
    parts.push(`${e.name}:${s?.size ?? -1}:${s?.mtimeMs ?? -1}`);
  }
  return parts.sort().join("/");
}

/** `dir` as a lobby's start save, or null when it has no save files. */
export async function startSave(dir: string | null | undefined): Promise<StartSave | null> {
  if (!dir) {
    return null;
  }
  const now = await stamp(dir);
  const known = keys.get(dir);
  const key = now !== null && known?.stamp === now ? known.key : await startSaveKey(dir);
  if (now !== null) {
    keys.set(dir, { stamp: now, key });
  }
  return key ? { dir, key } : null;
}
