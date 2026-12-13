// A downloaded game's one SD card, made ready in place: our plugin and the game's online files (a mod's netplay
// fixes) are written into the card itself, and the card's own files they replace are kept beside it, a few KB, so
// the card can be put back as it came (Other Games' Play offline). No copy of the card: a mod's card is 8 GB.
//
// Beside `<card>` (`games/<id>/sd.raw`): `<card>.online/state.json` (what is written, what was there) and
// `<card>.online/originals/<n>.bin` (the card's own files). A new card put in the card's place (an update) makes
// them stale: `forgetCardInPlace` then, by whoever put it there. And a file is only ever put back when the card
// still has what we wrote there, so a stale record never writes an older release's file into a newer card.
//
// SPDX-License-Identifier: GPL-3.0-or-later

import { FatImage } from "@brawl_assets/fat32";
import { Fat32Volume } from "@brawl_assets/fat32_writer";
import fs from "fs";
import path from "path";

import { pruneGameReplays, SdCardError, SdCardInUseError, sha256 } from "./sd_card";

const STATE_DIR_SUFFIX = ".online";
const STATE_NAME = "state.json";
const ORIGINALS = "originals";

/** One of the card's own files we wrote over: where its bytes are kept (`null`: the card had no such file). */
type Original = { sdPath: string; file: string | null };

export type InPlaceState = {
  version: 1;
  /** What the card has of ours now, each with the SHA-256 written. */
  written: { sdPath: string; sha256: string }[];
  originals: Original[];
  updatedAt: string;
};

export type InPlaceAction = "written" | "restored" | "unchanged";

export type InPlaceOptions = {
  /** The game's card (`games/<id>/sd.raw`). */
  image: string;
  /** What the card must have of ours: the plugin and the game's online files. Empty: the card as it came. */
  files: { sdPath: string; data: Buffer }[];
  /** Another of our engines has the card open: nothing is written, and a card that needs a change is refused. */
  inUse?: boolean;
  log?: (message: string) => void;
  /** P+'s replays pruned on a nearly full card (`pruneGameReplays`); tests set the sizes. */
  prune?: { lowFreeBytes: number; targetFreeBytes: number } | false;
};

/** How long a card another program holds without sharing it (Windows) is waited for, and how often it is tried. */
export const CARD_BUSY_WAIT_MS = 30_000;
const CARD_BUSY_RETRY_MS = 500;

/**
 * Resolves once `image` can be opened. Windows: a program that opened it without sharing (an antivirus reading a card
 * the moment its download finished; bug report #670, EBUSY 2 s after REX's 8 GB card was written) keeps every other
 * open out for a while; it is tried again until `waitMs` has gone by, then the last error is thrown.
 */
export async function waitForCard(
  image: string,
  opts: { waitMs?: number; retryMs?: number; log?: (message: string) => void } = {},
): Promise<void> {
  const waitMs = opts.waitMs ?? CARD_BUSY_WAIT_MS;
  const retryMs = opts.retryMs ?? CARD_BUSY_RETRY_MS;
  const started = Date.now();
  let said = false;
  for (;;) {
    try {
      await (await fs.promises.open(image, "r")).close();
      if (said) {
        opts.log?.(`${image} could be opened after ${Date.now() - started} ms`);
      }
      return;
    } catch (err) {
      const code = (err as NodeJS.ErrnoException).code;
      if (code !== "EBUSY" || Date.now() - started >= waitMs) {
        throw err;
      }
      if (!said) {
        said = true;
        opts.log?.(`${image} is open in another program (${code}): waiting for it`);
      }
      await new Promise((resolve) => setTimeout(resolve, retryMs));
    }
  }
}

/** `<card>.online`, the folder beside the card. */
export function inPlaceStateDir(image: string): string {
  return `${image}${STATE_DIR_SUFFIX}`;
}

const key = (sdPath: string) => sdPath.toLowerCase();

export async function readInPlaceState(image: string): Promise<InPlaceState | null> {
  try {
    const v = JSON.parse(await fs.promises.readFile(path.join(inPlaceStateDir(image), STATE_NAME), "utf8"));
    if (v && v.version === 1 && Array.isArray(v.written) && Array.isArray(v.originals)) {
      return v as InPlaceState;
    }
  } catch {
    // none
  }
  return null;
}

async function writeState(image: string, state: InPlaceState): Promise<void> {
  const dir = inPlaceStateDir(image);
  await fs.promises.mkdir(dir, { recursive: true });
  const file = path.join(dir, STATE_NAME);
  const tmp = `${file}.tmp`;
  const handle = await fs.promises.open(tmp, "w");
  try {
    await handle.writeFile(JSON.stringify({ ...state, updatedAt: new Date().toISOString() }, null, 2) + "\n");
    await handle.sync();
  } finally {
    await handle.close();
  }
  await fs.promises.rename(tmp, file);
}

/** A new card is in the card's place (an update, a download): what we knew of the one before goes. */
export async function forgetCardInPlace(image: string): Promise<void> {
  await fs.promises.rm(inPlaceStateDir(image), { recursive: true, force: true });
}

/** Keeps the card's own file at `sdPath` (its bytes, or that it has none) before we write over it. */
async function keepOriginal(image: string, state: InPlaceState, sdPath: string, data: Buffer | null): Promise<void> {
  let file: string | null = null;
  if (data) {
    const dir = path.join(inPlaceStateDir(image), ORIGINALS);
    await fs.promises.mkdir(dir, { recursive: true });
    const used = new Set(state.originals.map((o) => o.file));
    let n = 0;
    while (used.has(`${n}.bin`)) {
      n++;
    }
    file = `${n}.bin`;
    const handle = await fs.promises.open(path.join(dir, file), "w");
    try {
      await handle.writeFile(data);
      await handle.sync();
    } finally {
      await handle.close();
    }
  }
  state.originals.push({ sdPath, file });
}

async function readOriginal(image: string, original: Original): Promise<Buffer | null> {
  return original.file ? fs.promises.readFile(path.join(inPlaceStateDir(image), ORIGINALS, original.file)) : null;
}

/** The file at `sdPath` on the card, or null. */
async function readCardFile(fat: FatImage, sdPath: string): Promise<Buffer | null> {
  const entry = await fat.stat(sdPath);
  return entry && !entry.isDirectory ? fat.readFile(sdPath) : null;
}

/**
 * Writes (`data`) and deletes (`null`) files on the card in one go, then checks it: the FAT check finds nothing new and
 * every file reads back as written through the other reader.
 */
async function applyToCard(image: string, changes: { sdPath: string; data: Buffer | null }[]): Promise<void> {
  const vol = await Fat32Volume.open(image, { writable: true });
  let before: string[];
  let after: string[];
  try {
    before = await vol.check();
    for (const c of changes) {
      if (c.data) {
        await vol.writeFile(c.sdPath, c.data);
      } else {
        await vol.delete(c.sdPath);
      }
    }
    await vol.flush();
    after = await vol.check();
  } finally {
    await vol.close();
  }
  const known = new Set(before);
  const added = after.filter((p) => !known.has(p));
  if (added.length > 0) {
    throw new SdCardError(`FAT check failed after writing ${image}: ${added.slice(0, 5).join("; ")}`);
  }
  const fat = await FatImage.open(image);
  try {
    for (const c of changes) {
      const has = await readCardFile(fat, c.sdPath);
      if ((has ? sha256(has) : null) !== (c.data ? sha256(c.data) : null)) {
        throw new SdCardError(`${c.sdPath} does not read back as written on ${image}`);
      }
    }
  } finally {
    await fat.close();
  }
}

/**
 * Makes the card have exactly `files` of ours: each written over the card's own (kept first), and each one written
 * before and no longer listed put back as the card had it. With `files` empty, the card is as it came. Checked each
 * time (the files are read back, the FAT walked): what is already right is not written again.
 */
export async function prepareCardInPlace(opts: InPlaceOptions): Promise<{ image: string; action: InPlaceAction }> {
  const { image } = opts;
  const log = opts.log ?? (() => undefined);
  if (!(await fs.promises.stat(image).catch(() => null))?.isFile()) {
    throw new SdCardError(`The game's SD card was not found at ${image}.`);
  }
  await waitForCard(image, { log });
  const state: InPlaceState = (await readInPlaceState(image)) ?? {
    version: 1,
    written: [],
    originals: [],
    updatedAt: "",
  };
  const wanted = new Map(opts.files.map((f) => [key(f.sdPath), f]));
  // A card the game fills with P+'s replays (offline P+ writes one a match) loses the oldest first, as the copy did
  // on each Play (bug report #48): only read when there is room.
  if (!opts.inUse && opts.prune !== false && opts.files.length > 0) {
    await pruneGameReplays(image, { ...(opts.prune || {}), log }).catch((err) =>
      log(`Could not delete P+'s old replays on ${image}: ${err instanceof Error ? err.message : String(err)}`),
    );
  }

  // What the card has now at each path we wrote or will write.
  const paths = new Map<string, string>();
  for (const w of state.written) {
    paths.set(key(w.sdPath), w.sdPath);
  }
  for (const f of opts.files) {
    paths.set(key(f.sdPath), f.sdPath);
  }
  const current = new Map<string, Buffer | null>();
  const fat = await FatImage.open(image);
  try {
    for (const [k, sdPath] of paths) {
      current.set(k, await readCardFile(fat, sdPath));
    }
  } finally {
    await fat.close();
  }
  const hashOf = (k: string) => {
    const data = current.get(k);
    return data ? sha256(data) : null;
  };

  const writes: { sdPath: string; data: Buffer | null }[] = [];
  const toKeep: { sdPath: string; data: Buffer | null }[] = [];
  // Ours that go: the card's own back, where the card still has what we wrote.
  for (const w of state.written) {
    const k = key(w.sdPath);
    if (wanted.has(k)) {
      continue;
    }
    const original = state.originals.find((o) => key(o.sdPath) === k);
    if (hashOf(k) !== w.sha256 || !original) {
      log(`${w.sdPath} on ${image} is not what was written there: left as it is`);
      continue;
    }
    writes.push({ sdPath: w.sdPath, data: await readOriginal(image, original) });
  }
  // Ours that must be there.
  for (const f of opts.files) {
    const k = key(f.sdPath);
    if (hashOf(k) === sha256(f.data)) {
      continue;
    }
    if (!state.originals.some((o) => key(o.sdPath) === k)) {
      toKeep.push({ sdPath: f.sdPath, data: current.get(k) ?? null });
    }
    writes.push({ sdPath: f.sdPath, data: f.data });
  }
  const recorded = (): InPlaceState["written"] => opts.files.map((f) => ({ sdPath: f.sdPath, sha256: sha256(f.data) }));
  const sameRecord = JSON.stringify(recorded()) === JSON.stringify(state.written);

  // The card's own files that are its again (or that we no longer have there) go from the record, their bytes too.
  const dropOriginals = async () => {
    for (const o of state.originals.filter((x) => !wanted.has(key(x.sdPath)))) {
      if (o.file) {
        await fs.promises.rm(path.join(inPlaceStateDir(image), ORIGINALS, o.file), { force: true });
      }
    }
    state.originals = state.originals.filter((o) => wanted.has(key(o.sdPath)));
  };

  if (writes.length === 0) {
    if (!sameRecord) {
      // Already as wanted, with another record (files of ours the card no longer has): only the record changes.
      state.written = recorded();
      await dropOriginals();
      await writeState(image, state);
    }
    return { image, action: "unchanged" };
  }
  if (opts.inUse) {
    throw new SdCardInUseError(`The SD card ${image} needs a change, but another of our games has it open.`);
  }
  // The card's own files are kept (on disk, synced) before anything is written over them.
  for (const k of toKeep) {
    await keepOriginal(image, state, k.sdPath, k.data);
  }
  // Written as "ours" before the card is touched: a write cut short still finds them ours to put back.
  const pending = new Map(state.written.map((w) => [key(w.sdPath), w]));
  for (const f of opts.files) {
    pending.set(key(f.sdPath), { sdPath: f.sdPath, sha256: sha256(f.data) });
  }
  state.written = [...pending.values()];
  await writeState(image, state);
  await applyToCard(image, writes);
  state.written = recorded();
  await dropOriginals();
  await writeState(image, state);
  const action: InPlaceAction = opts.files.length === 0 ? "restored" : "written";
  log(`SD card ${image}: ${writes.map((w) => `${w.data ? "wrote" : "deleted"} ${w.sdPath}`).join(", ")} (${action})`);
  return { image, action };
}

/**
 * A card that already has `written` of ours on it (our copy of the card, which takes the card's place once, at the
 * first start of a launcher with one card per game): records them as ours, with the card's own files from
 * `original` (the card as it came) kept, so they can be put back. Call before the copy takes the card's place.
 */
export async function recordCardInPlace(
  image: string,
  original: string,
  written: { sdPath: string; sha256: string }[],
): Promise<void> {
  const state: InPlaceState = { version: 1, written: [], originals: [], updatedAt: "" };
  await forgetCardInPlace(image);
  const fat = await FatImage.open(original);
  try {
    for (const w of written) {
      await keepOriginal(image, state, w.sdPath, await readCardFile(fat, w.sdPath));
    }
  } finally {
    await fat.close();
  }
  state.written = written;
  await writeState(image, state);
}

const ONLINE_FILES = "files";
const ONLINE_FILES_RECORD = "files.json";

/**
 * The game's online files (a mod's netplay fixes: netplay_menu.ts and the others), kept beside the card: they are made
 * from the card's own files, which the card no longer has once they are written into it. Made again when `cacheKey`
 * changes (another launcher: its fixes can differ), from the card as it came: the card is put back first (needs
 * `inUse` false then, else `SdCardInUseError`).
 */
export async function cardOnlineFiles(
  image: string,
  cacheKey: string,
  make: () => Promise<{ sdPath: string; data: Buffer }[]>,
  opts: { inUse?: boolean; log?: (message: string) => void } = {},
): Promise<{ sdPath: string; data: Buffer }[]> {
  const dir = path.join(inPlaceStateDir(image), ONLINE_FILES);
  const recordFile = path.join(inPlaceStateDir(image), ONLINE_FILES_RECORD);
  try {
    const record = JSON.parse(await fs.promises.readFile(recordFile, "utf8")) as {
      key: string;
      files: { sdPath: string; file: string; sha256: string }[];
    };
    if (record.key === cacheKey && Array.isArray(record.files)) {
      const files: { sdPath: string; data: Buffer }[] = [];
      for (const f of record.files) {
        const data = await fs.promises.readFile(path.join(dir, f.file));
        if (sha256(data) !== f.sha256) {
          throw new Error(`${f.file} changed`);
        }
        files.push({ sdPath: f.sdPath, data });
      }
      return files;
    }
  } catch {
    // none kept, or not whole: made again
  }
  // From the card's own files: ours come off first.
  await prepareCardInPlace({ image, files: [], inUse: opts.inUse, log: opts.log, prune: false });
  const files = await make();
  await fs.promises.rm(recordFile, { force: true });
  await fs.promises.rm(dir, { recursive: true, force: true });
  await fs.promises.mkdir(dir, { recursive: true });
  const record = { key: cacheKey, files: [] as { sdPath: string; file: string; sha256: string }[] };
  for (const [n, f] of files.entries()) {
    await fs.promises.writeFile(path.join(dir, `${n}.bin`), f.data);
    record.files.push({ sdPath: f.sdPath, file: `${n}.bin`, sha256: sha256(f.data) });
  }
  await fs.promises.writeFile(`${recordFile}.tmp`, `${JSON.stringify(record, null, 2)}\n`);
  await fs.promises.rename(`${recordFile}.tmp`, recordFile);
  return files;
}
