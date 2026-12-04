/**
 * The save a lobby's game starts from (docs/design/room-lobby.md, decision 5). A lobby's starters boot the game each
 * on their own machine; with no save a Brawl game makes one with Brawl's own rules, items on, and no name tags, in
 * every room (bug report #461, TREV#867: "Still forced to toggle items off every time I boot up a room"). Sarah's
 * board, 2026-12-04: "let's just go back to sending the host's save on room start, with no warning", and "no
 * collect.vff" for every Brawl mod.
 *
 * So the host's launcher packs the host's Brawl save without collect.vff (Stage Builder stages, replays and
 * snapshots: a crafted stage runs code, Smash Stack) and puts it on the accounts server under its SHA-256, which the
 * room lists (`build.save`). Every starter's launcher, the host's too, unpacks that very pack into a folder of its
 * own and adds the empty collect.vff of P+'s own save (`NetplaySave`, the same file in every P+ release; checked by
 * its hash): without one Brawl stops at its boot screen on a save error. Dolphin starts the game from that folder.
 *
 * A pack (accounts `room_saves.rs` checks the header): `BOSV`, version 1, a file count, then per file a name length,
 * the name and its size (u32 LE), then the files' bytes one after another, raw-deflated.
 */

import { createHash } from "crypto";
import { copyFile, mkdir, readdir, readFile, rm, stat, writeFile } from "fs/promises";
import path from "path";
import zlib from "zlib";

import { BRAWL_SAVE_DIR } from "../install/brawl_save";
import { NETPLAY_SAVE_DIR } from "../install/pplus_release";

/** Brawl's Stage Builder stages, replays and snapshots: never sent, every machine has the same empty one. */
export const COLLECT_VFF = "collect.vff";
/** SHA-256 of the empty collect.vff in P+'s NetplaySave (14,630,912 bytes; the same in every P+ release so far). */
export const EMPTY_COLLECT_VFF_SHA256 = "49fa237403dc0208c06a98ea482f27244556e196b506aaf327e7775096d25b65";

/** The accounts server's limits (room_saves.rs). */
const MAX_PACK_BYTES = 4 * 1024 * 1024;
const MAX_FILES = 32;
const MAX_NAME = 12;
const MAX_TOTAL_SIZE = 32 * 1024 * 1024;
const NAME = /^[a-z0-9._-]{1,12}$/;
const MAGIC = Buffer.from("BOSV", "ascii");

/** Brawl's title, any region (RSBE, RSBP, RSBJ, RSBK): its saves are what lobbies send. */
export function isBrawlTitle(titleId: string | null | undefined): boolean {
  return !!titleId && /^00010000525342[0-9a-f]{2}$/i.test(titleId);
}

/** A packed save and its key (SHA-256 of the pack, 64 hex digits). */
export type RoomSavePack = { pack: Buffer; key: string };

export class RoomSaveError extends Error {}

/**
 * The save files of a title's `data` folder as a pack, collect.vff and anything that is not a plain file with a NAND
 * name left out. Null without such files.
 */
export async function packRoomSave(dir: string): Promise<RoomSavePack | null> {
  const entries = await readdir(dir, { withFileTypes: true }).catch(() => null);
  const names = (entries ?? [])
    .filter((e) => e.isFile() && NAME.test(e.name) && e.name !== COLLECT_VFF)
    .map((e) => e.name)
    .sort((a, b) => (a < b ? -1 : a > b ? 1 : 0))
    .slice(0, MAX_FILES);
  if (names.length === 0) {
    return null;
  }
  const header: Buffer[] = [MAGIC, Buffer.from([1, names.length])];
  const bodies: Buffer[] = [];
  let total = 0;
  for (const name of names) {
    const bytes = await readFile(path.join(dir, name));
    total += bytes.length;
    const size = Buffer.alloc(4);
    size.writeUInt32LE(bytes.length);
    header.push(Buffer.from([name.length]), Buffer.from(name, "ascii"), size);
    bodies.push(bytes);
  }
  if (total === 0 || total > MAX_TOTAL_SIZE) {
    return null;
  }
  const pack = Buffer.concat([...header, zlib.deflateRawSync(Buffer.concat(bodies), { level: 9 })]);
  if (pack.length > MAX_PACK_BYTES) {
    return null;
  }
  return { pack, key: createHash("sha256").update(pack).digest("hex") };
}

/** A pack's files (name and bytes); throws `RoomSaveError` for one that is not a pack, or not `key`'s. */
export function unpackRoomSave(pack: Uint8Array, key: string): { name: string; bytes: Buffer }[] {
  const buf = Buffer.from(pack);
  if (createHash("sha256").update(buf).digest("hex") !== key) {
    throw new RoomSaveError("the room's save is not the one the room names");
  }
  const bad = () => new RoomSaveError("the room's save is not valid");
  if (buf.length < 6 || !buf.subarray(0, 4).equals(MAGIC) || buf[4] !== 1) {
    throw bad();
  }
  const count = buf[5];
  if (count === 0 || count > MAX_FILES) {
    throw bad();
  }
  let pos = 6;
  const files: { name: string; size: number }[] = [];
  for (let i = 0; i < count; i++) {
    const len = buf[pos];
    if (!len || len > MAX_NAME || pos + 1 + len + 4 > buf.length) {
      throw bad();
    }
    const name = buf.subarray(pos + 1, pos + 1 + len).toString("ascii");
    pos += 1 + len;
    const size = buf.readUInt32LE(pos);
    pos += 4;
    if (!NAME.test(name) || name === COLLECT_VFF || files.some((f) => f.name === name)) {
      throw bad();
    }
    files.push({ name, size });
  }
  const total = files.reduce((n, f) => n + f.size, 0);
  if (total === 0 || total > MAX_TOTAL_SIZE || pos >= buf.length) {
    throw bad();
  }
  let raw: Buffer;
  try {
    raw = zlib.inflateRawSync(buf.subarray(pos), { maxOutputLength: total });
  } catch {
    throw bad();
  }
  if (raw.length !== total) {
    throw bad();
  }
  let at = 0;
  return files.map((f) => {
    const bytes = raw.subarray(at, at + f.size);
    at += f.size;
    return { name: f.name, bytes };
  });
}

/** P+'s empty collect.vff in the netplay User folder (`NetplaySave`), the last one checked by its size and time. */
let checkedVff: { file: string; stamp: string } | null = null;

/**
 * The empty collect.vff every machine of a lobby adds to the room's save: P+'s own (NetplaySave), when it is the one
 * every player has (`EMPTY_COLLECT_VFF_SHA256`). Null otherwise: this player's game cannot start with the others.
 */
export async function emptyCollectVff(
  userFolder: string,
  expected: string = EMPTY_COLLECT_VFF_SHA256,
): Promise<string | null> {
  const file = path.join(userFolder, NETPLAY_SAVE_DIR, ...BRAWL_SAVE_DIR, COLLECT_VFF);
  const s = await stat(file).catch(() => null);
  if (!s?.isFile()) {
    return null;
  }
  const stamp = `${expected}:${s.size}:${s.mtimeMs}`;
  if (checkedVff?.file === file && checkedVff.stamp === stamp) {
    return file;
  }
  const hash = createHash("sha256")
    .update(await readFile(file))
    .digest("hex");
  if (hash !== expected) {
    return null;
  }
  checkedVff = { file, stamp };
  return file;
}

/** Where lobbies' start saves are unpacked, one folder per save (`writeStartSave`). */
function startSavesDir(userFolder: string): string {
  return path.join(userFolder, "Online", "room-saves");
}

/**
 * The folder a lobby's game starts from (`start_save` for Dolphin): `<User>/Online/room-saves/<key's first 16>`,
 * emptied, with the pack's files and the empty collect.vff. Throws `RoomSaveError` for a pack that is not `key`'s.
 */
export async function writeStartSave(userFolder: string, pack: Uint8Array, key: string, vff: string): Promise<string> {
  const files = unpackRoomSave(pack, key);
  const dir = path.join(startSavesDir(userFolder), key.slice(0, 16));
  await rm(dir, { recursive: true, force: true });
  await mkdir(dir, { recursive: true });
  for (const f of files) {
    await writeFile(path.join(dir, f.name), f.bytes);
  }
  await copyFile(vff, path.join(dir, COLLECT_VFF));
  return dir;
}

/** Deletes the start saves other than `keep` (Dolphin is closed: none of them is in use). */
export async function clearStartSaves(userFolder: string, keep: string | null): Promise<void> {
  const root = startSavesDir(userFolder);
  for (const name of await readdir(root).catch(() => [] as string[])) {
    const dir = path.join(root, name);
    if (!keep || path.resolve(dir) !== path.resolve(keep)) {
      await rm(dir, { recursive: true, force: true }).catch(() => undefined);
    }
  }
}

/** Where a lobby's save is kept between its host's launcher and its starters' (accounts `room_saves.rs`). */
export type RoomSaveStore = {
  /** Stores the pack under its key (the server keeps one per key). */
  upload(uid: string, key: string, pack: Uint8Array<ArrayBuffer>): Promise<void>;
  /** The pack of `key`, or null when the server has none. */
  fetch(uid: string, key: string): Promise<Uint8Array | null>;
};

export const noRoomSaves: RoomSaveStore = {
  upload: async () => {
    throw new Error("no server for room saves");
  },
  fetch: async () => null,
};
