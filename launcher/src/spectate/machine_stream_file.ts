import type { FileHandle } from "fs/promises";
import { open } from "fs/promises";
import { inflateSync } from "zlib";

/**
 * An Other Games room's machine stream written as it arrives (docs/design/machine-spectating.md
 * §3.1): the file magic, then each chunk exactly as mm relays it (the 20-byte chunk header and the
 * stored bytes). The spectator's Dolphin follows the file as it grows (`--machine-watch`) and
 * checks every chunk itself (Rollback/MachineStream.cpp), so nothing here is trusted beyond the
 * chunk's length and, for the header, enough of its JSON to pick the player's copy of the game.
 */

export const MACHINE_STREAM_MAGIC = Buffer.from([0x42, 0x4d, 0x53, 0x54, 0x52, 0x4d, 0x01, 0x0a]); // "BMSTRM\x01\n"
const CHUNK_HEADER_SIZE = 20;
const FLAG_DEFLATE = 1;
/** MachineStream.h's MAX_HEADER: a raw MHDR is no larger. */
const MAX_HEADER = 256 * 1024;

/** What the spectator's Dolphin needs the player's own copy of. */
export type MachineStreamHeader = { gameId: string; build: string };

export class MachineStreamFile {
  private done = false;
  private header: MachineStreamHeader | null = null;

  private constructor(private readonly handle: FileHandle, readonly path: string) {}

  static async create(path: string): Promise<MachineStreamFile> {
    const handle = await open(path, "w");
    await handle.write(MACHINE_STREAM_MAGIC);
    return new MachineStreamFile(handle, path);
  }

  get ended(): boolean {
    return this.done;
  }

  /** The stream's header, once its MHDR came. */
  get streamHeader(): MachineStreamHeader | null {
    return this.header;
  }

  /** Appends one chunk as relayed. Returns the header when this chunk was the stream's MHDR. */
  async append(chunk: Buffer): Promise<MachineStreamHeader | null> {
    if (this.done) {
      throw new Error("the stream has ended");
    }
    if (chunk.length < CHUNK_HEADER_SIZE || chunk.readUInt32LE(8) !== chunk.length - CHUNK_HEADER_SIZE) {
      throw new Error("not a chunk");
    }
    await this.handle.write(chunk);
    if (this.header || chunk.toString("latin1", 0, 4) !== "MHDR") {
      return null;
    }
    const raw = chunk.readUInt32LE(12);
    if (raw > MAX_HEADER) {
      throw new Error("MHDR too large");
    }
    const stored = chunk.subarray(CHUNK_HEADER_SIZE);
    const bytes = chunk.readUInt32LE(4) & FLAG_DEFLATE ? inflateSync(stored, { maxOutputLength: raw }) : stored;
    const json = JSON.parse(bytes.toString("utf8"));
    this.header = {
      gameId: typeof json?.gameId === "string" ? json.gameId.slice(0, 16) : "",
      build: typeof json?.build === "string" && /^[0-9a-f]{64}$/.test(json.build) ? json.build : "",
    };
    return this.header;
  }

  async close(): Promise<void> {
    if (this.done) {
      return;
    }
    this.done = true;
    await this.handle.close();
  }
}
