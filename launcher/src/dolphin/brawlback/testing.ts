// Helpers for this folder's tests: a zip written by hand, and the stand-in for Brawlback's server
// (tools/staging/fake_brawlback.mjs, the one staging runs).

import path from "path";
import { pathToFileURL } from "url";
import zlib from "zlib";

import { crc32 } from "./remote_zip";

/** `packed` and `method`: the entry's bytes as some other tool packed them (Deflate64: 9). */
export type ZipSource = { name: string; data: Buffer; store?: boolean; packed?: Buffer; method?: number };

/** A plain zip of `files`, written by hand: local headers, data, the central directory, the end record. */
export function makeZip(files: ZipSource[]): Buffer {
  const parts: Buffer[] = [];
  const central: Buffer[] = [];
  let offset = 0;
  for (const file of files) {
    const name = Buffer.from(file.name, "utf8");
    const packed = file.packed ?? (file.store ? file.data : zlib.deflateRawSync(file.data));
    const method = file.method ?? (file.store ? 0 : 8);
    const crc = crc32(file.data);
    const local = Buffer.alloc(30);
    local.writeUInt32LE(0x04034b50, 0);
    local.writeUInt16LE(20, 4);
    local.writeUInt16LE(method, 8);
    local.writeUInt32LE(crc, 14);
    local.writeUInt32LE(packed.length, 18);
    local.writeUInt32LE(file.data.length, 22);
    local.writeUInt16LE(name.length, 26);
    // An extra field in the local header only: its length must come from the local header.
    const extra = Buffer.from([0x99, 0x99, 0x02, 0x00, 0xab, 0xcd]);
    local.writeUInt16LE(extra.length, 28);
    const header = Buffer.alloc(46);
    header.writeUInt32LE(0x02014b50, 0);
    header.writeUInt16LE(20, 4);
    header.writeUInt16LE(20, 6);
    header.writeUInt16LE(method, 10);
    header.writeUInt32LE(crc, 16);
    header.writeUInt32LE(packed.length, 20);
    header.writeUInt32LE(file.data.length, 24);
    header.writeUInt16LE(name.length, 28);
    header.writeUInt32LE(offset, 42);
    central.push(header, name);
    parts.push(local, name, extra, packed);
    offset += local.length + name.length + extra.length + packed.length;
  }
  const directory = Buffer.concat(central);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(files.length, 8);
  end.writeUInt16LE(files.length, 10);
  end.writeUInt32LE(directory.length, 12);
  end.writeUInt32LE(offset, 16);
  return Buffer.concat([...parts, directory, end]);
}

export type FakeBrawlback = {
  port: number;
  serverUrl: string;
  httpUrl: string;
  rendezvousAddr: string;
  events: Record<string, unknown>[];
  players: () => { id: string; queue: "idle" | "searching" | "checking"; match: string | null; availability: string }[];
  lobbies: () => { id: string; name: string; game: string; players: number; max_players: number }[];
  cancelMatch: (matchId: string, reason?: string) => void;
  close: () => Promise<void>;
};

/** Starts the stand-in on a free port. */
export async function startFakeBrawlback(): Promise<FakeBrawlback> {
  const file = path.resolve(__dirname, "../../../../tools/staging/fake_brawlback.mjs");
  const module = (await import(/* @vite-ignore */ pathToFileURL(file).href)) as {
    startFakeBrawlback: (opts?: { port?: number }) => Promise<FakeBrawlback>;
  };
  return await module.startFakeBrawlback({ port: 0 });
}

/** Waits until `check` holds (it is polled), or fails after `timeoutMs`. */
export async function until(check: () => boolean | Promise<boolean>, what: string, timeoutMs = 5000): Promise<void> {
  const end = Date.now() + timeoutMs;
  for (;;) {
    if (await check()) {
      return;
    }
    if (Date.now() > end) {
      throw new Error(`Timed out waiting for ${what}`);
    }
    await new Promise((resolve) => setTimeout(resolve, 10));
  }
}

/** A Brawl save's autosv0.bin with these name tags (name, rumble, tap jump), from the first record on. */
export function saveWithTags(tags: { name: string; rumble?: boolean; tapJump?: boolean }[], first = 0): Buffer {
  const save = Buffer.alloc(0xc680);
  tags.forEach((tag, i) => {
    const at = 0x3dd8 + (first + i) * 0x124;
    Array.from(tag.name).forEach((character, n) => save.writeUInt16BE(character.charCodeAt(0), at + n * 2));
    save[at + 0x0c] = tag.rumble ? 1 : 0;
    // GameCube: L R Z, the three taunts, A B C-stick Y X, then the flags (P+'s "controls set", tap jump).
    Buffer.from([3, 3, 4, 0x0a, 0x0b, 0x0c, 0, 1, 5, 2, 2, 0x70 | (tag.tapJump ? 0x80 : 0)]).copy(save, at + 0x14);
    // Wii Remote, Nunchuk, Classic Controller.
    Buffer.from([1, 0, 5, 9, 3, 4, 2, 4]).copy(save, at + 0x20);
    Buffer.from([0x0a, 0x0c, 0x0b, 0, 1, 4, 3, 2, 2, 4, 3, 0]).copy(save, at + 0x28);
    Buffer.from([3, 3, 4, 4, 0x0a, 0x0b, 0x0c, 0, 1, 5, 2, 2, 0]).copy(save, at + 0x34);
  });
  return save;
}
