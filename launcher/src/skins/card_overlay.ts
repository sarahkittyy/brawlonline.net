// A skin preview's SD card changes (docs/design/skins.md §3): the costume files a preview shows,
// written into the game's card as the game would read them, but only into an overlay file. The
// render Dolphin reads the card through it (`-C Dolphin.Core.WiiSDCardOverlay=<file>`, Dolphin's
// SDCardOverlayStorage): the card itself is never written, so a preview can't damage it, and the
// Play Dolphin may have it open meanwhile.
//
// Overlay file (Dolphin's SDCardStorage.h, little-endian): "BOSDOVL1", u32 range count, u32 0, then
// per range u64 offset, u32 length, u32 0 and its bytes; ranges sorted, apart, inside the card.
import { Fat32Volume } from "@brawl_assets/fat32_writer";
import type fs from "fs";
import { open, writeFile } from "fs/promises";

const SECTOR = 512;
const MAGIC = "BOSDOVL1";
/** Dolphin's limit of an overlay's bytes. */
export const MAX_OVERLAY_BYTES = 256 * 1024 * 1024;

/**
 * A card image read from disk, whose writes stay in memory (by sector): the FileHandle methods
 * Fat32Volume uses (read, write, sync, close).
 */
export class OverlayHandle {
  private readonly sectors = new Map<number, Buffer>();

  private constructor(private readonly base: fs.promises.FileHandle, readonly size: number) {}

  static async open(cardPath: string): Promise<OverlayHandle> {
    const base = await open(cardPath, "r");
    try {
      return new OverlayHandle(base, (await base.stat()).size);
    } catch (err) {
      await base.close();
      throw err;
    }
  }

  private async readBase(buf: Buffer, offset: number, length: number, position: number): Promise<number> {
    let done = 0;
    while (done < length) {
      const { bytesRead } = await this.base.read(buf, offset + done, length - done, position + done);
      if (bytesRead === 0) {
        break;
      }
      done += bytesRead;
    }
    return done;
  }

  private async sector(index: number): Promise<Buffer> {
    let s = this.sectors.get(index);
    if (!s) {
      s = Buffer.alloc(SECTOR);
      await this.readBase(s, 0, SECTOR, index * SECTOR);
      this.sectors.set(index, s);
    }
    return s;
  }

  async read(
    buf: Buffer,
    offset: number,
    length: number,
    position: number,
  ): Promise<{ bytesRead: number; buffer: Buffer }> {
    const n = Math.max(0, Math.min(length, this.size - position));
    await this.readBase(buf, offset, n, position);
    for (let i = Math.floor(position / SECTOR); i * SECTOR < position + n; i++) {
      const s = this.sectors.get(i);
      if (s) {
        const from = Math.max(position, i * SECTOR);
        const to = Math.min(position + n, (i + 1) * SECTOR);
        s.copy(buf, offset + from - position, from - i * SECTOR, to - i * SECTOR);
      }
    }
    return { bytesRead: n, buffer: buf };
  }

  async write(
    buf: Buffer,
    offset: number,
    length: number,
    position: number,
  ): Promise<{ bytesWritten: number; buffer: Buffer }> {
    if (position < 0 || position + length > this.size) {
      throw new Error("write outside the card");
    }
    for (let i = Math.floor(position / SECTOR); i * SECTOR < position + length; i++) {
      const s = await this.sector(i);
      const from = Math.max(position, i * SECTOR);
      const to = Math.min(position + length, (i + 1) * SECTOR);
      buf.copy(s, from - i * SECTOR, offset + from - position, offset + to - position);
    }
    return { bytesWritten: length, buffer: buf };
  }

  async sync(): Promise<void> {}

  async close(): Promise<void> {
    await this.base.close();
  }

  /** The written sectors as the overlay file. */
  overlay(): Buffer {
    const indices = [...this.sectors.keys()].sort((a, b) => a - b);
    const ranges: { offset: number; data: Buffer[] }[] = [];
    let last = -2;
    for (const i of indices) {
      if (i === last + 1) {
        ranges[ranges.length - 1].data.push(this.sectors.get(i)!);
      } else {
        ranges.push({ offset: i * SECTOR, data: [this.sectors.get(i)!] });
      }
      last = i;
    }
    const total = indices.length * SECTOR;
    if (total > MAX_OVERLAY_BYTES) {
      throw new Error("the skin's files are too large to preview");
    }
    const out: Buffer[] = [];
    const head = Buffer.alloc(16);
    head.write(MAGIC, 0, "latin1");
    head.writeUInt32LE(ranges.length, 8);
    out.push(head);
    for (const r of ranges) {
      const rh = Buffer.alloc(16);
      rh.writeBigUInt64LE(BigInt(r.offset), 0);
      rh.writeUInt32LE(r.data.length * SECTOR, 8);
      out.push(rh, ...r.data);
    }
    return Buffer.concat(out);
  }
}

/** One file the card should have: its path on the card ("/Project+/pf/fighter/mario/FitMario00.pac") and bytes. */
export type CardFile = { path: string; data: Buffer };

/** Writes `files` into `cardPath` as an overlay at `outPath` (the card is only read). */
export async function writeCardOverlay(cardPath: string, files: readonly CardFile[], outPath: string): Promise<void> {
  const handle = await OverlayHandle.open(cardPath);
  // (Closing the volume flushes its FAT into the overlay, and closes the card.)
  const volume = await Fat32Volume.openHandle(handle as unknown as fs.promises.FileHandle, true);
  try {
    for (const f of files) {
      await volume.writeFile(f.path, f.data);
    }
    await volume.flush();
  } finally {
    await volume.close();
  }
  await writeFile(outPath, handle.overlay());
}
