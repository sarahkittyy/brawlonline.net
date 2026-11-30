import type { FileHandle } from "fs/promises";
import { open } from "fs/promises";
import { inflateSync } from "zlib";

/**
 * An Other Games room's machine stream as it arrives (docs/design/machine-spectating.md): the
 * magic, then each chunk as mm relays it. The spectator's Dolphin (`--machine-watch`) follows the
 * file and checks every chunk; here only the header's game is read, to pick the player's copy.
 */
export const MACHINE_STREAM_MAGIC = Buffer.from("BMSTRM\x01\n", "latin1");

export type MachineStreamHeader = { gameId: string; build: string };

export class MachineStreamFile {
  private header: MachineStreamHeader | null = null;
  private constructor(private readonly handle: FileHandle) {}

  static async create(path: string): Promise<MachineStreamFile> {
    const handle = await open(path, "w");
    await handle.write(MACHINE_STREAM_MAGIC);
    return new MachineStreamFile(handle);
  }

  /** Appends a chunk as relayed; returns the stream's header when this chunk was its MHDR. */
  async append(chunk: Buffer): Promise<MachineStreamHeader | null> {
    if (chunk.length < 20 || chunk.readUInt32LE(8) !== chunk.length - 20) {
      throw new Error("not a chunk");
    }
    await this.handle.write(chunk);
    if (this.header || chunk.toString("latin1", 0, 4) !== "MHDR") {
      return null;
    }
    const stored = chunk.subarray(20);
    const raw = chunk.readUInt32LE(4) & 1 ? inflateSync(stored, { maxOutputLength: 256 * 1024 }) : stored;
    const json = JSON.parse(raw.toString("utf8"));
    this.header = { gameId: String(json?.gameId ?? "").slice(0, 16), build: String(json?.build ?? "") };
    return this.header;
  }

  async close(): Promise<void> {
    await this.handle.close().catch(() => undefined);
  }
}
