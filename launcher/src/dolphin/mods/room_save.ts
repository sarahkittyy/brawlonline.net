/**
 * The save a lobby's game starts from (docs/design/room-lobby.md, decision 5). A lobby's starters boot the game each
 * on their own machine, so they need the same save; with none a Brawl game makes one with Brawl's own rules, items
 * on, and no name tags, in every room (bug report #461, TREV#867: "Still forced to toggle items off every time I boot
 * up a room"), and every other game starts from nothing (bug report #485, TAY#4: "save files in other games are being
 * ignored"). Sarah's board, 2026-12-04: "let's just go back to sending the host's save on room start, with no
 * warning", and "no collect.vff" for every Brawl mod; 2026-12-05: "games other than brawl should also send the save to
 * everyone. like, nsmbwii and stuff."
 *
 * So the host's launcher packs the host's save of the game and puts it on the accounts server under its SHA-256, which
 * the room lists (`build.save`). A Wii game's save is its title's `data` folder, sub-folders included; a GameCube
 * game's is the .gci files of its build's memory card folder. Brawl's goes without collect.vff (Stage Builder stages,
 * replays and snapshots: a crafted stage runs code, Smash Stack). Every starter's launcher, the host's too, unpacks
 * that very pack into a folder of its own (a Brawl game's with the empty collect.vff of P+'s own save, `NetplaySave`,
 * the same file in every P+ release, checked by its hash: without one Brawl stops at its boot screen on a save error).
 * Dolphin starts the game from that folder. A save that cannot go whole (too large, a name no machine can write) is
 * not sent: the game starts with none.
 *
 * A pack (accounts `room_saves.rs` checks the header): `BOSV`, a version, a file count, then per file a name length,
 * the name and its size (u32 LE), then the files' bytes one after another, raw-deflated.
 * - Version 1 (every launcher reads it; written whenever a save fits it): at most 32 files, each a NAND file name of
 *   the folder itself (lowercase letters, digits, `.`, `_`, `-`; at most 12 characters).
 * - Version 2: at most 128 entries, each a path below the folder (`/` between its parts, at most 200 characters; a
 *   part is printable ASCII without `\ / : * ? " < > |`, at most 80 characters, as Dolphin writes NAND names on the
 *   disk, escaped); a path ending in `/` is an empty folder (size 0). No two paths differ only in case.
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
const MAX_FILES_V1 = 32;
const MAX_FILES_V2 = 128;
const MAX_NAME_V1 = 12;
const MAX_PATH_V2 = 200;
const MAX_PART_V2 = 80;
const MAX_DEPTH = 8;
const MAX_TOTAL_SIZE = 32 * 1024 * 1024;
const NAME_V1 = /^[a-z0-9._-]{1,12}$/;
// Printable ASCII but what no file name on Windows may hold.
const PART_V2 = /^[\x20-\x7e]+$/;
const ILLEGAL_V2 = /[\\/:*?"<>|]/;
// Names no file on Windows may have (CON, NUL, COM1 ... with any extension), in every version.
const RESERVED_V2 = /^(con|prn|aux|nul|com[0-9]|lpt[0-9])(\..*)?$/i;
const MAGIC = Buffer.from("BOSV", "ascii");

/** Brawl's title, any region (RSBE, RSBP, RSBJ, RSBK): its saves go without collect.vff. */
export function isBrawlTitle(titleId: string | null | undefined): boolean {
  return !!titleId && /^00010000525342[0-9a-f]{2}$/i.test(titleId);
}

/** What a save is: a Wii title's `data` folder, or a GameCube game's memory card folder (its .gci files). */
export type RoomSaveKind = "wii" | "gamecube";

/** A packed save and its key (SHA-256 of the pack, 64 hex digits). */
export type RoomSavePack = { pack: Buffer; key: string };

/** A pack's entry: a file's path below the save folder and its bytes, or an empty folder (`dir`, no bytes). */
export type RoomSaveEntry = { name: string; bytes: Buffer; dir?: boolean };

export class RoomSaveError extends Error {}

/** A path part a version 2 pack may hold. */
function validPart(part: string): boolean {
  return (
    part.length > 0 &&
    part.length <= MAX_PART_V2 &&
    PART_V2.test(part) &&
    !ILLEGAL_V2.test(part) &&
    !RESERVED_V2.test(part) &&
    part !== "." &&
    part !== ".." &&
    !part.startsWith(" ") &&
    !part.endsWith(" ") &&
    !part.endsWith(".")
  );
}

/** A version 2 entry's name (a folder's ends in `/`). */
function validPath(name: string, dir: boolean): boolean {
  const body = dir ? name.slice(0, -1) : name;
  const parts = body.split("/");
  return (
    name.length <= MAX_PATH_V2 &&
    (!dir || name.endsWith("/")) &&
    parts.length <= MAX_DEPTH &&
    parts.every(validPart) &&
    !(parts.length === 1 && !dir && body === COLLECT_VFF)
  );
}

/** The entries of a save folder, in path order; throws `RoomSaveError` for one that cannot go whole. */
async function saveEntries(dir: string, kind: RoomSaveKind): Promise<{ name: string; file?: string; dir?: true }[]> {
  const out: { name: string; file?: string; dir?: true }[] = [];
  const walk = async (folder: string, prefix: string, depth: number): Promise<void> => {
    const entries = await readdir(folder, { withFileTypes: true }).catch(() => null);
    if (!entries) {
      if (depth === 0) {
        return;
      }
      throw new RoomSaveError(`${prefix} cannot be read`);
    }
    if (depth > 0 && entries.length === 0) {
      out.push({ name: prefix, dir: true });
    }
    for (const e of entries) {
      const name = prefix + e.name;
      if (kind === "gamecube") {
        // The card is its .gci files (gc_save.ts); anything else in the folder is not on it.
        if (e.isFile() && e.name.toLowerCase().endsWith(".gci")) {
          out.push({ name, file: path.join(folder, e.name) });
        }
        continue;
      }
      if (depth === 0 && e.name === COLLECT_VFF) {
        continue;
      }
      if (e.isFile()) {
        out.push({ name, file: path.join(folder, e.name) });
      } else if (e.isDirectory() && depth + 1 < MAX_DEPTH) {
        await walk(path.join(folder, e.name), `${name}/`, depth + 1);
      } else {
        throw new RoomSaveError(`${name} is not a file the save can send`);
      }
    }
  };
  await walk(dir, "", 0);
  return out.sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0));
}

/** Throws `RoomSaveError` when two names are one file on a disk that ignores case (Windows, macOS). */
function checkCaseClashes(names: string[]): void {
  const seen = new Set<string>();
  for (const name of names) {
    const folded = name.toLowerCase();
    if (seen.has(folded)) {
      throw new RoomSaveError(`${name} is there twice`);
    }
    seen.add(folded);
  }
}

/**
 * A save folder as a pack (version 1 when it fits, else 2); null without a save in it. Throws `RoomSaveError` for a
 * save that cannot go whole: too large, too many files, or a name another machine could not write.
 */
export async function packRoomSave(dir: string, kind: RoomSaveKind = "wii"): Promise<RoomSavePack | null> {
  const entries = await saveEntries(dir, kind);
  if (!entries.some((e) => e.file)) {
    return null;
  }
  const reserved = entries.find((e) => e.name.split("/").some((part) => RESERVED_V2.test(part)));
  if (reserved) {
    throw new RoomSaveError(`${JSON.stringify(reserved.name)} is not a name every player's disk can hold`);
  }
  const v1 =
    entries.length <= MAX_FILES_V1 &&
    entries.every((e) => e.file && NAME_V1.test(e.name) && e.name.length <= MAX_NAME_V1);
  if (!v1) {
    if (entries.length > MAX_FILES_V2) {
      throw new RoomSaveError(`${entries.length} files, more than a room's save holds (${MAX_FILES_V2})`);
    }
    const bad = entries.find((e) => !validPath(e.name, !!e.dir));
    if (bad) {
      throw new RoomSaveError(`${JSON.stringify(bad.name)} is not a name every player's disk can hold`);
    }
    checkCaseClashes(entries.map((e) => (e.dir ? e.name.slice(0, -1) : e.name)));
  }
  const header: Buffer[] = [MAGIC, Buffer.from([v1 ? 1 : 2, entries.length])];
  const bodies: Buffer[] = [];
  let total = 0;
  for (const e of entries) {
    const bytes = e.file ? await readFile(e.file) : Buffer.alloc(0);
    total += bytes.length;
    if (total > MAX_TOTAL_SIZE) {
      throw new RoomSaveError(`more than ${MAX_TOTAL_SIZE >> 20} MB`);
    }
    const size = Buffer.alloc(4);
    size.writeUInt32LE(bytes.length);
    header.push(Buffer.from([e.name.length]), Buffer.from(e.name, "ascii"), size);
    bodies.push(bytes);
  }
  if (total === 0) {
    return null;
  }
  const pack = Buffer.concat([...header, zlib.deflateRawSync(Buffer.concat(bodies), { level: 9 })]);
  if (pack.length > MAX_PACK_BYTES) {
    throw new RoomSaveError(`${pack.length} bytes packed, more than a room's save holds (${MAX_PACK_BYTES})`);
  }
  return { pack, key: createHash("sha256").update(pack).digest("hex") };
}

/** A pack's entries; throws `RoomSaveError` for one that is not a pack, or not `key`'s. */
export function unpackRoomSave(pack: Uint8Array, key: string): RoomSaveEntry[] {
  const buf = Buffer.from(pack);
  if (createHash("sha256").update(buf).digest("hex") !== key) {
    throw new RoomSaveError("the room's save is not the one the room names");
  }
  const bad = () => new RoomSaveError("the room's save is not valid");
  const version = buf[4];
  if (buf.length < 6 || !buf.subarray(0, 4).equals(MAGIC) || (version !== 1 && version !== 2)) {
    throw bad();
  }
  const count = buf[5];
  if (count === 0 || count > (version === 1 ? MAX_FILES_V1 : MAX_FILES_V2)) {
    throw bad();
  }
  let pos = 6;
  const files: { name: string; size: number; dir: boolean }[] = [];
  for (let i = 0; i < count; i++) {
    const len = buf[pos];
    if (!len || len > (version === 1 ? MAX_NAME_V1 : MAX_PATH_V2) || pos + 1 + len + 4 > buf.length) {
      throw bad();
    }
    const name = buf.subarray(pos + 1, pos + 1 + len).toString("latin1");
    pos += 1 + len;
    const size = buf.readUInt32LE(pos);
    pos += 4;
    const dir = version === 2 && name.endsWith("/");
    const valid =
      version === 1 ? NAME_V1.test(name) && name !== COLLECT_VFF && !RESERVED_V2.test(name) : validPath(name, dir);
    if (!valid || (dir && size !== 0) || files.some((f) => f.name === name)) {
      throw bad();
    }
    files.push({ name, size, dir });
  }
  try {
    checkCaseClashes(files.map((f) => (f.dir ? f.name.slice(0, -1) : f.name)));
  } catch {
    throw bad();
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
    return f.dir ? { name: f.name.slice(0, -1), bytes, dir: true } : { name: f.name, bytes };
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
 * emptied, with the pack's files (and folders), and for a Brawl game the empty collect.vff (`vff`). Throws
 * `RoomSaveError` for a pack that is not `key`'s.
 */
export async function writeStartSave(
  userFolder: string,
  pack: Uint8Array,
  key: string,
  vff: string | null,
): Promise<string> {
  const files = unpackRoomSave(pack, key);
  const dir = path.join(startSavesDir(userFolder), key.slice(0, 16));
  await rm(dir, { recursive: true, force: true });
  await mkdir(dir, { recursive: true });
  const root = path.resolve(dir);
  for (const f of files) {
    const dest = path.resolve(root, ...f.name.split("/"));
    if (!dest.startsWith(root + path.sep)) {
      throw new RoomSaveError("the room's save is not valid");
    }
    if (f.dir) {
      await mkdir(dest, { recursive: true });
    } else {
      await mkdir(path.dirname(dest), { recursive: true });
      await writeFile(dest, f.bytes);
    }
  }
  if (vff) {
    await copyFile(vff, path.join(dir, COLLECT_VFF));
  }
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
