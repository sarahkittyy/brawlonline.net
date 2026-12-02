// Reads chosen files out of a zip on a web server without downloading the whole archive: the
// central directory first (one Range request for the file's end), then one Range request per run
// of wanted entries. Brawlback's release zip is ~570 MB, most of it debug symbols and another
// game's SD card; its Dolphin is a fraction of that. Project+'s release zip is read the same way
// for its sd.raw alone.

import fs from "fs";
import path from "path";
import type { Readable, Transform } from "stream";
import zlib from "zlib";

import { createInflate64 } from "./inflate64";

export type ZipEntry = {
  name: string;
  /** 0 stored, 8 deflate, 9 Deflate64. */
  method: number;
  crc32: number;
  compressedSize: number;
  size: number;
  /** Where its local header starts in the archive. */
  offset: number;
};

export type RemoteZip = {
  url: string;
  /** The archive's size in bytes. */
  size: number;
  entries: ZipEntry[];
};

type Fetch = typeof fetch;

const EOCD_SIGNATURE = 0x06054b50;
const EOCD64_LOCATOR_SIGNATURE = 0x07064b50;
const EOCD64_SIGNATURE = 0x06064b50;
const CENTRAL_SIGNATURE = 0x02014b50;
const LOCAL_SIGNATURE = 0x04034b50;
/** The end record, its longest comment and the zip64 locator in front of it. */
const TAIL_BYTES = 22 + 65535 + 20;
/** Wanted entries this close together (in the archive) come in one request, the gap read and dropped. */
const MAX_GAP_BYTES = 2 * 1024 * 1024;
/** A central directory longer than this is not an archive of ours. */
const MAX_DIRECTORY_BYTES = 64 * 1024 * 1024;

const CRC_TABLE = (() => {
  const table = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) {
      c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    }
    table[n] = c >>> 0;
  }
  return table;
})();

/** CRC-32 of `data`, continuing `crc` (0 to start). */
export function crc32(data: Uint8Array, crc = 0): number {
  const native = (zlib as unknown as { crc32?: (data: Uint8Array, value?: number) => number }).crc32;
  if (native) {
    return native(data, crc);
  }
  let c = ~crc >>> 0;
  for (let i = 0; i < data.length; i++) {
    c = CRC_TABLE[(c ^ data[i]) & 0xff] ^ (c >>> 8);
  }
  return ~c >>> 0;
}

/** Whether this launcher unpacks entries packed with `method`: stored, deflate, Deflate64. */
export function readableMethod(method: number): boolean {
  return method === 0 || method === 8 || method === 9;
}

/** The stream that unpacks an entry packed with `method` (8 or 9). */
function unpacker(method: number): Transform {
  return method === 9 ? createInflate64() : zlib.createInflateRaw();
}

async function fetchRange(fetchFn: Fetch, url: string, range: string, signal?: AbortSignal): Promise<Response> {
  const response = await fetchFn(url, { headers: { Range: `bytes=${range}` }, signal });
  if (response.status !== 206) {
    await response.body?.cancel().catch(() => undefined);
    throw new Error(`Could not read ${url}: HTTP ${response.status} (the server must answer byte ranges)`);
  }
  return response;
}

/** Sizes and offsets a zip64 archive keeps in an entry's extra field, in the order they are missing. */
function zip64Values(extra: Buffer, want: { size: boolean; compressed: boolean; offset: boolean }) {
  const out: { size?: number; compressed?: number; offset?: number } = {};
  let at = 0;
  while (at + 4 <= extra.length) {
    const id = extra.readUInt16LE(at);
    const length = extra.readUInt16LE(at + 2);
    if (id === 0x0001) {
      let field = at + 4;
      const next = () => {
        const value = Number(extra.readBigUInt64LE(field));
        field += 8;
        return value;
      };
      if (want.size && field + 8 <= at + 4 + length) {
        out.size = next();
      }
      if (want.compressed && field + 8 <= at + 4 + length) {
        out.compressed = next();
      }
      if (want.offset && field + 8 <= at + 4 + length) {
        out.offset = next();
      }
      break;
    }
    at += 4 + length;
  }
  return out;
}

/** The entries of a zip's central directory (`directory`: its bytes). */
export function parseCentralDirectory(directory: Buffer, count: number): ZipEntry[] {
  const entries: ZipEntry[] = [];
  let at = 0;
  for (let i = 0; i < count; i++) {
    if (at + 46 > directory.length || directory.readUInt32LE(at) !== CENTRAL_SIGNATURE) {
      throw new Error("The archive's file list is damaged");
    }
    const method = directory.readUInt16LE(at + 10);
    const crc = directory.readUInt32LE(at + 16);
    let compressedSize = directory.readUInt32LE(at + 20);
    let size = directory.readUInt32LE(at + 24);
    const nameLength = directory.readUInt16LE(at + 28);
    const extraLength = directory.readUInt16LE(at + 30);
    const commentLength = directory.readUInt16LE(at + 32);
    let offset = directory.readUInt32LE(at + 42);
    const end = at + 46 + nameLength + extraLength + commentLength;
    if (end > directory.length) {
      throw new Error("The archive's file list is damaged");
    }
    const name = directory.toString("utf8", at + 46, at + 46 + nameLength);
    const extra = directory.subarray(at + 46 + nameLength, at + 46 + nameLength + extraLength);
    const big = zip64Values(extra, {
      size: size === 0xffffffff,
      compressed: compressedSize === 0xffffffff,
      offset: offset === 0xffffffff,
    });
    size = big.size ?? size;
    compressedSize = big.compressed ?? compressedSize;
    offset = big.offset ?? offset;
    entries.push({ name, method, crc32: crc, compressedSize, size, offset });
    at = end;
  }
  return entries;
}

/** Reads the file list of the zip at `url`. */
export async function openRemoteZip(
  url: string,
  opts: { fetch?: Fetch; signal?: AbortSignal } = {},
): Promise<RemoteZip> {
  const fetchFn = opts.fetch ?? fetch;
  // How long the file is, from its first byte: GitHub's release downloads refuse "the last N bytes"
  // (`bytes=-N`: HTTP 501 "Unsupported client range"), so the end is asked for by its offsets.
  const firstResponse = await fetchRange(fetchFn, url, "0-0", opts.signal);
  const total = Number(/\/(\d+)$/.exec(firstResponse.headers.get("content-range") ?? "")?.[1]);
  // A release download redirects to a signed address: the next requests go straight there.
  const resolved = firstResponse.url || url;
  await firstResponse.body?.cancel().catch(() => undefined);
  if (!Number.isFinite(total) || total < 22) {
    throw new Error(`Could not read ${url}: the server did not say how long the file is`);
  }
  const tailResponse = await fetchRange(
    fetchFn,
    resolved,
    `${Math.max(0, total - TAIL_BYTES)}-${total - 1}`,
    opts.signal,
  );
  const tail = Buffer.from(await tailResponse.arrayBuffer());
  let eocd = -1;
  for (let i = tail.length - 22; i >= 0; i--) {
    if (tail.readUInt32LE(i) === EOCD_SIGNATURE && i + 22 + tail.readUInt16LE(i + 20) === tail.length) {
      eocd = i;
      break;
    }
  }
  if (eocd < 0) {
    throw new Error(`${url} is not a zip archive`);
  }
  let count = tail.readUInt16LE(eocd + 10);
  let directorySize = tail.readUInt32LE(eocd + 12);
  let directoryOffset = tail.readUInt32LE(eocd + 16);
  if (count === 0xffff || directorySize === 0xffffffff || directoryOffset === 0xffffffff) {
    const locator = eocd - 20;
    if (locator < 0 || tail.readUInt32LE(locator) !== EOCD64_LOCATOR_SIGNATURE) {
      throw new Error(`${url}: the archive's end record is damaged`);
    }
    const recordOffset = Number(tail.readBigUInt64LE(locator + 8));
    const recordResponse = await fetchRange(fetchFn, resolved, `${recordOffset}-${recordOffset + 55}`, opts.signal);
    const record = Buffer.from(await recordResponse.arrayBuffer());
    if (record.length < 56 || record.readUInt32LE(0) !== EOCD64_SIGNATURE) {
      throw new Error(`${url}: the archive's end record is damaged`);
    }
    count = Number(record.readBigUInt64LE(32));
    directorySize = Number(record.readBigUInt64LE(40));
    directoryOffset = Number(record.readBigUInt64LE(48));
  }
  if (directorySize > MAX_DIRECTORY_BYTES || directoryOffset + directorySize > total) {
    throw new Error(`${url}: the archive's file list is damaged`);
  }
  // The tail usually holds the whole directory already.
  const tailStart = total - tail.length;
  let directory: Buffer;
  if (directoryOffset >= tailStart) {
    directory = tail.subarray(directoryOffset - tailStart, directoryOffset - tailStart + directorySize);
  } else {
    const response = await fetchRange(
      fetchFn,
      resolved,
      `${directoryOffset}-${directoryOffset + directorySize - 1}`,
      opts.signal,
    );
    directory = Buffer.from(await response.arrayBuffer());
  }
  return { url: resolved, size: total, entries: parseCentralDirectory(directory, count) };
}

/** Reads a response's bytes in order: exact counts, skips, and runs handed to a consumer. */
class ByteReader {
  private chunk: Uint8Array = new Uint8Array(0);
  private at = 0;

  constructor(private readonly reader: ReadableStreamDefaultReader<Uint8Array>) {}

  private async fill(): Promise<boolean> {
    if (this.at < this.chunk.length) {
      return true;
    }
    const { done, value } = await this.reader.read();
    if (done || !value) {
      return false;
    }
    this.chunk = value;
    this.at = 0;
    return true;
  }

  /** The next `count` bytes, in pieces, to `sink`. */
  async consume(count: number, sink: (piece: Uint8Array) => void | Promise<void>): Promise<void> {
    let left = count;
    while (left > 0) {
      if (!(await this.fill())) {
        throw new Error("The download ended early");
      }
      const take = Math.min(left, this.chunk.length - this.at);
      await sink(this.chunk.subarray(this.at, this.at + take));
      this.at += take;
      left -= take;
    }
  }

  async read(count: number): Promise<Buffer> {
    const parts: Uint8Array[] = [];
    await this.consume(count, (piece) => {
      parts.push(Uint8Array.from(piece));
    });
    return Buffer.concat(parts);
  }

  async skip(count: number): Promise<void> {
    await this.consume(count, () => undefined);
  }

  async cancel(): Promise<void> {
    await this.reader.cancel().catch(() => undefined);
  }
}

function writeAll(stream: NodeJS.WritableStream, piece: Uint8Array): Promise<void> | void {
  if (!stream.write(piece)) {
    return new Promise((resolve) => stream.once("drain", resolve));
  }
}

function finished(stream: NodeJS.WritableStream): Promise<void> {
  return new Promise((resolve, reject) => {
    stream.once("error", reject);
    stream.once("finish", resolve);
  });
}

/** Whether `file` already is `entry`'s content (its size and CRC-32). */
async function alreadyExtracted(file: string, entry: ZipEntry): Promise<boolean> {
  const stat = await fs.promises.stat(file).catch(() => null);
  if (!stat?.isFile() || stat.size !== entry.size) {
    return false;
  }
  let crc = 0;
  for await (const piece of fs.createReadStream(file)) {
    crc = crc32(piece as Buffer, crc);
  }
  return crc === entry.crc32;
}

/**
 * One entry's data from `reader` (positioned at its local header) into `file`, checked. Returns how
 * many bytes the entry took in the archive (its header and its packed data).
 */
async function extractEntry(
  reader: ByteReader,
  entry: ZipEntry,
  file: string,
  onBytes: (n: number) => void,
): Promise<number> {
  const header = await reader.read(30);
  if (header.readUInt32LE(0) !== LOCAL_SIGNATURE) {
    throw new Error(`The archive is damaged at ${entry.name}`);
  }
  const headerBytes = 30 + header.readUInt16LE(26) + header.readUInt16LE(28);
  await reader.skip(headerBytes - 30);
  if (!readableMethod(entry.method)) {
    throw new Error(`${entry.name} is packed in a way this launcher can't read (method ${entry.method})`);
  }
  await fs.promises.mkdir(path.dirname(file), { recursive: true });
  const partial = `${file}.part`;
  const out = fs.createWriteStream(partial);
  const done = finished(out);
  // A failed write must not become an unhandled rejection while the download is still awaited.
  done.catch(() => undefined);
  let crc = 0;
  let written = 0;
  try {
    if (entry.method === 0) {
      await reader.consume(entry.compressedSize, (piece) => {
        crc = crc32(piece, crc);
        written += piece.length;
        onBytes(piece.length);
        return writeAll(out, piece);
      });
      out.end();
    } else {
      const inflate = unpacker(entry.method);
      inflate.on("data", (piece: Buffer) => {
        crc = crc32(piece, crc);
        written += piece.length;
      });
      inflate.pipe(out);
      const inflateFailed = new Promise<never>((_resolve, reject) => inflate.once("error", reject));
      inflateFailed.catch(() => undefined);
      await Promise.race([
        reader.consume(entry.compressedSize, (piece) => {
          onBytes(piece.length);
          return writeAll(inflate, piece);
        }),
        inflateFailed,
      ]);
      inflate.end();
    }
    await done;
    if (written !== entry.size || crc !== entry.crc32) {
      throw new Error(`${entry.name} did not arrive whole`);
    }
    await fs.promises.rename(partial, file);
    return headerBytes + entry.compressedSize;
  } catch (err) {
    out.destroy();
    await fs.promises.rm(partial, { force: true }).catch(() => undefined);
    throw err;
  }
}

export type ExtractItem = { entry: ZipEntry; file: string };

/** The bytes `extractRemoteEntries` downloads for `items`: their packed sizes. */
export function downloadBytes(items: readonly ExtractItem[]): number {
  return items.reduce((sum, item) => sum + item.entry.compressedSize, 0);
}

/**
 * Downloads `items` out of `zip`, each entry into its file, CRC-checked. Entries that are already
 * there (same size and CRC) are not downloaded again, so a failed run continues where it stopped.
 * `onProgress` counts packed bytes of all items, done ones included.
 */
export async function extractRemoteEntries(
  zip: RemoteZip,
  items: readonly ExtractItem[],
  opts: { fetch?: Fetch; signal?: AbortSignal; onProgress?: (current: number, total: number) => void } = {},
): Promise<void> {
  const fetchFn = opts.fetch ?? fetch;
  const total = downloadBytes(items);
  let current = 0;
  const progress = (bytes: number) => {
    current += bytes;
    opts.onProgress?.(current, total);
  };
  const wanted: ExtractItem[] = [];
  for (const item of [...items].sort((a, b) => a.entry.offset - b.entry.offset)) {
    opts.signal?.throwIfAborted();
    if (item.entry.size === 0) {
      await fs.promises.mkdir(path.dirname(item.file), { recursive: true });
      await fs.promises.writeFile(item.file, "");
      continue;
    }
    if (await alreadyExtracted(item.file, item.entry)) {
      progress(item.entry.compressedSize);
    } else {
      wanted.push(item);
    }
  }
  // The longest local header: 30 bytes, a name and an extra field.
  const span = (item: ExtractItem) => item.entry.offset + 30 + 2 * 65535 + item.entry.compressedSize;
  let index = 0;
  while (index < wanted.length) {
    let last = index;
    while (last + 1 < wanted.length && wanted[last + 1].entry.offset - span(wanted[last]) < MAX_GAP_BYTES) {
      last++;
    }
    const start = wanted[index].entry.offset;
    const end = Math.min(zip.size, span(wanted[last])) - 1;
    const response = await fetchRange(fetchFn, zip.url, `${start}-${end}`, opts.signal);
    if (!response.body) {
      throw new Error(`Could not read ${zip.url}: empty answer`);
    }
    const reader = new ByteReader(response.body.getReader());
    try {
      let position = start;
      for (let i = index; i <= last; i++) {
        opts.signal?.throwIfAborted();
        const { entry, file } = wanted[i];
        await reader.skip(entry.offset - position);
        const before = current;
        position = entry.offset + (await extractEntry(reader, entry, file, progress));
        // Progress counts packed data only, whatever the header took.
        current = before + entry.compressedSize;
        opts.onProgress?.(current, total);
      }
    } finally {
      await reader.cancel();
    }
    index = last + 1;
  }
}

/**
 * One large entry, in two steps a failed download can continue from: its packed bytes into
 * `packedFile` (a Range request from where that file ends), then unpacked into `file`. The CRC is
 * not checked here: the caller verifies the result its own way (the card's SHA-256).
 * `onProgress` counts packed bytes while downloading, then unpacked bytes (`phase`).
 */
export async function extractLargeEntry(
  zip: RemoteZip,
  entry: ZipEntry,
  file: string,
  packedFile: string,
  opts: {
    fetch?: Fetch;
    signal?: AbortSignal;
    onProgress?: (phase: "download" | "unpack", current: number, total: number) => void;
    /** Check the unpacked data against the archive's CRC-32 (for a file nothing else verifies). */
    verifyCrc?: boolean;
  } = {},
): Promise<void> {
  const fetchFn = opts.fetch ?? fetch;
  if (!readableMethod(entry.method)) {
    throw new Error(`${entry.name} is packed in a way this launcher can't read (method ${entry.method})`);
  }
  await fs.promises.mkdir(path.dirname(packedFile), { recursive: true });
  let have = await fs.promises.stat(packedFile).then(
    (stat) => stat.size,
    () => 0,
  );
  if (have > entry.compressedSize) {
    await fs.promises.rm(packedFile, { force: true });
    have = 0;
  }
  if (have < entry.compressedSize) {
    const headerResponse = await fetchRange(fetchFn, zip.url, `${entry.offset}-${entry.offset + 29}`, opts.signal);
    const header = Buffer.from(await headerResponse.arrayBuffer());
    if (header.length < 30 || header.readUInt32LE(0) !== LOCAL_SIGNATURE) {
      throw new Error(`The archive is damaged at ${entry.name}`);
    }
    const data = entry.offset + 30 + header.readUInt16LE(26) + header.readUInt16LE(28);
    const response = await fetchRange(
      fetchFn,
      zip.url,
      `${data + have}-${data + entry.compressedSize - 1}`,
      opts.signal,
    );
    if (!response.body) {
      throw new Error(`Could not read ${zip.url}: empty answer`);
    }
    const out = fs.createWriteStream(packedFile, { flags: "a" });
    const done = finished(out);
    done.catch(() => undefined);
    const reader = new ByteReader(response.body.getReader());
    try {
      await reader.consume(entry.compressedSize - have, (piece) => {
        have += piece.length;
        opts.onProgress?.("download", have, entry.compressedSize);
        return writeAll(out, piece);
      });
      out.end();
      await done;
    } catch (err) {
      // What arrived stays for the next attempt.
      out.destroy();
      throw err;
    } finally {
      await reader.cancel();
    }
  }
  opts.signal?.throwIfAborted();
  await fs.promises.mkdir(path.dirname(file), { recursive: true });
  const partial = `${file}.part`;
  const source = fs.createReadStream(packedFile);
  const out = fs.createWriteStream(partial);
  let written = 0;
  let crc = 0;
  try {
    await new Promise<void>((resolve, reject) => {
      const abort = () => source.destroy(new Error("Cancelled"));
      opts.signal?.addEventListener("abort", abort, { once: true });
      const stage: Readable = entry.method === 0 ? source : source.pipe(unpacker(entry.method));
      stage.on("data", (piece: Buffer) => {
        written += piece.length;
        if (opts.verifyCrc) {
          crc = crc32(piece, crc);
        }
        opts.onProgress?.("unpack", written, entry.size);
      });
      source.once("error", reject);
      stage.once("error", reject);
      out.once("error", reject);
      out.once("finish", () => {
        opts.signal?.removeEventListener("abort", abort);
        resolve();
      });
      stage.pipe(out);
    });
    opts.signal?.throwIfAborted();
    if (written !== entry.size || (opts.verifyCrc && crc !== entry.crc32)) {
      throw new Error(`${entry.name} did not arrive whole`);
    }
    await fs.promises.rename(partial, file);
    await fs.promises.rm(packedFile, { force: true });
  } catch (err) {
    source.destroy();
    out.destroy();
    await fs.promises.rm(partial, { force: true }).catch(() => undefined);
    // Packed bytes that do not unpack are not worth continuing from.
    if (!opts.signal?.aborted) {
      await fs.promises.rm(packedFile, { force: true }).catch(() => undefined);
    }
    throw err;
  }
}
