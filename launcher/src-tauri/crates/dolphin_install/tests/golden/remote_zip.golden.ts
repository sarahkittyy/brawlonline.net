/* eslint-disable no-console */
// The golden file of remote_zip: the TypeScript reads archives through brawlback/local_fetch.ts (file: addresses
// answered with byte ranges; no network) and this prints what it asked for, what it reported and what it left.
//
//   cd launcher
//   node src-tauri/tools/golden/run.js src-tauri/crates/dolphin_install/tests/golden/remote_zip.golden.ts <scratch folder> > <scratch folder>.json
//   (then gzip it to src-tauri/crates/dolphin_install/tests/golden/remote_zip.json.gz)
import { createHash } from "crypto";
import fs from "fs";
import path from "path";
import { pathToFileURL } from "url";
import zlib from "zlib";

import { withLocalFiles } from "../../../../../src/dolphin/brawlback/local_fetch";
import type { RemoteZip, ZipEntry } from "../../../../../src/dolphin/brawlback/remote_zip";
import {
  downloadBytes,
  extractLargeEntry,
  extractRemoteEntries,
  openRemoteZip,
} from "../../../../../src/dolphin/brawlback/remote_zip";
import type { ZipSource } from "../../../../../src/dolphin/brawlback/testing";
import { makeZip } from "../../../../../src/dolphin/brawlback/testing";

const scratch = path.resolve(process.argv[2]);
fs.rmSync(scratch, { recursive: true, force: true });
fs.mkdirSync(scratch, { recursive: true });

/** A seeded generator (mulberry32). */
function rng(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** `blocks` blocks of 1500 bytes, each one of 16 made from the seed: data that packs well, in the file and in this JSON. */
function data(blocks: number, seed: number): Buffer {
  const random = rng(seed);
  const kinds = Array.from({ length: 16 }, () => Buffer.from(Array.from({ length: 1500 }, () => (random() * 256) | 0)));
  return Buffer.concat(Array.from({ length: blocks }, () => kinds[(random() * 16) | 0]));
}

const sha256 = (buffer: Buffer) => createHash("sha256").update(buffer).digest("hex");

const big = data(60, 1);
const stored = data(48, 2);
const skipped = data(1700, 3);
const plain64 = data(45, 4);
const files: ZipSource[] = [
  { name: "Top/a/big.txt", data: big },
  { name: "Top/a/stored.bin", data: stored, store: true },
  { name: "Top/a/empty.txt", data: Buffer.alloc(0), store: true },
  { name: "Top/skipped.bin", data: skipped, store: true },
  { name: "Top/b/small.json", data: Buffer.from('{"key":"project-plus"}') },
  // Stored blocks only: a stream Deflate64 reads as deflate does.
  { name: "Top/b/deflate64.bin", data: plain64, packed: zlib.deflateRawSync(plain64, { level: 0 }), method: 9 },
  { name: "Top/b/method12.bin", data: Buffer.from("bzip2"), packed: Buffer.from("bzip2"), method: 12 },
];

const plain = (text: string) =>
  text
    .split(pathToFileURL(scratch).toString())
    .join("<url>")
    .split(scratch)
    .join("<dir>")
    .split(scratch.replace(/\\/g, "/"))
    .join("<dir>");

let requests: string[] = [];
const local = withLocalFiles(fetch);
const fetchFn = ((input: Parameters<typeof fetch>[0], init?: Parameters<typeof fetch>[1]) => {
  requests.push(new Headers(init?.headers).get("range") ?? "");
  return local(input, init);
}) as typeof fetch;

type Outcome = { ok: true } | { hang: true } | { error: { name: string; message: string; code?: string } };

/** How `work` ended; a promise that never settles is a hang. */
async function outcome(work: () => Promise<unknown>): Promise<Outcome> {
  let timer: NodeJS.Timeout | undefined;
  const hang = new Promise<Outcome>((resolve) => {
    timer = setTimeout(() => resolve({ hang: true }), 3000);
  });
  const ran = work().then(
    (): Outcome => ({ ok: true }),
    (err: Error & { code?: unknown }): Outcome => ({
      error: {
        name: err.name,
        message: plain(err.message),
        ...(typeof err.code === "string" ? { code: err.code } : {}),
      },
    }),
  );
  const how = await Promise.race([ran, hang]);
  clearTimeout(timer);
  return how;
}

/** Every file under `dir`: its path with "/" and its SHA-256. */
function tree(dir: string): Record<string, string> {
  const out: Record<string, string> = {};
  const walk = (at: string, rel: string) => {
    for (const name of fs.readdirSync(at).sort()) {
      const full = path.join(at, name);
      if (fs.statSync(full).isDirectory()) {
        walk(full, `${rel}${name}/`);
      } else {
        out[`${rel}${name}`] = sha256(fs.readFileSync(full));
      }
    }
  };
  if (fs.existsSync(dir)) {
    walk(dir, "");
  }
  return out;
}

type Step = Record<string, unknown>;

const bigPacked = zlib.deflateRawSync(big);

async function main() {
  const archive = makeZip(files);
  const zipFile = path.join(scratch, "release.zip");
  fs.writeFileSync(zipFile, archive);
  const url = pathToFileURL(zipFile).toString();
  const steps: Step[] = [];
  const out = path.join(scratch, "out");
  const items = (zip: RemoteZip, skip: (entry: ZipEntry) => boolean) =>
    zip.entries
      .filter((entry) => !skip(entry))
      .map((entry) => ({ entry, file: path.join(out, ...entry.name.split("/").slice(1)) }));

  // The archive's list.
  requests = [];
  const zip = await openRemoteZip(url, { fetch: fetchFn });
  steps.push({ step: "open", url: plain(zip.url), size: zip.size, entries: zip.entries, requests });

  const extract = async (step: string, zipOf: RemoteZip, wanted: ReturnType<typeof items>) => {
    requests = [];
    const progress: [number, number][] = [];
    const result = await outcome(() =>
      extractRemoteEntries(zipOf, wanted, { fetch: fetchFn, onProgress: (c, t) => progress.push([c, t]) }),
    );
    steps.push({ step, result, requests, progress, total: downloadBytes(wanted), tree: tree(out) });
  };
  const wanted = items(zip, (entry) => entry.name.endsWith("skipped.bin") || entry.name.endsWith("method12.bin"));
  await extract("extract", zip, wanted);
  fs.writeFileSync(path.join(out, "b", "small.json"), '{"key":"project-minus"}');
  fs.rmSync(path.join(out, "a", "big.txt"));
  await extract("extract what is damaged or gone", zip, wanted);
  await extract("extract nothing", zip, wanted);
  await extract(
    "extract an entry of a method that is not read",
    zip,
    items(zip, (entry) => !entry.name.endsWith("method12.bin") && !entry.name.endsWith("small.json")),
  );

  const large = async (
    step: string,
    zipOf: RemoteZip,
    name: string,
    // The packed file left by an earlier run: so many bytes of big.txt's packed bytes, twice over; or made data.
    before: { packedBytes: number } | { dataSeed: number; length: number } | null,
    opts: { verifyCrc?: boolean; abort?: boolean } = {},
  ) => {
    const dir = path.join(scratch, "large");
    fs.rmSync(dir, { recursive: true, force: true });
    fs.mkdirSync(dir, { recursive: true });
    const packed = path.join(dir, "entry.packed");
    if (before && "packedBytes" in before) {
      fs.writeFileSync(packed, Buffer.concat([bigPacked, bigPacked]).subarray(0, before.packedBytes));
    } else if (before) {
      fs.writeFileSync(packed, data(1, before.dataSeed).subarray(0, before.length));
    }
    requests = [];
    const progress: [string, number, number][] = [];
    const entry = zipOf.entries.find((e) => e.name === name)!;
    const controller = new AbortController();
    if (opts.abort) {
      controller.abort();
    }
    const result = await outcome(() =>
      extractLargeEntry(zipOf, entry, path.join(dir, "entry.bin"), packed, {
        fetch: fetchFn,
        verifyCrc: opts.verifyCrc,
        signal: controller.signal,
        onProgress: (phase, c, t) => progress.push([phase, c, t]),
      }),
    );
    steps.push({
      step,
      name,
      before,
      opts,
      result,
      requests,
      progress,
      tree: tree(dir),
    });
  };
  await large("large: from nothing", zip, "Top/a/big.txt", null);
  await large("large: continued", zip, "Top/a/big.txt", { packedBytes: 1000 }, { verifyCrc: true });
  await large("large: all packed bytes there", zip, "Top/a/big.txt", { packedBytes: bigPacked.length });
  await large("large: more packed bytes than the entry has", zip, "Top/a/big.txt", {
    packedBytes: bigPacked.length + 5,
  });
  await large("large: stored", zip, "Top/a/stored.bin", null, { verifyCrc: true });
  await large("large: Deflate64", zip, "Top/b/deflate64.bin", null, { verifyCrc: true });
  await large("large: packed bytes that do not unpack", zip, "Top/a/big.txt", { dataSeed: 9, length: 1200 });
  await large("large: a method that is not read", zip, "Top/b/method12.bin", null);
  await large("large: cancelled before", zip, "Top/a/big.txt", null, { abort: true });
  await large("large: empty", zip, "Top/a/empty.txt", null);

  // Archives that are damaged, each from the whole one with some bytes changed.
  const entryAt = (name: string) => zip.entries.find((e) => e.name === name)!;
  const dataAt = (name: string) => entryAt(name).offset + 30 + Buffer.byteLength(name) + 6;
  const damaged: { name: string; change: (b: Buffer) => Buffer; entry: string }[] = [
    {
      name: "a byte of packed data changed",
      entry: "Top/a/big.txt",
      change: (b) => {
        b[dataAt("Top/a/big.txt") + 100] ^= 0xff;
        return b;
      },
    },
    {
      name: "a byte of stored data changed",
      entry: "Top/a/stored.bin",
      change: (b) => {
        b[dataAt("Top/a/stored.bin") + 100] ^= 0xff;
        return b;
      },
    },
    {
      name: "a packed stream that ends early",
      entry: "Top/b/small.json",
      change: (b) => {
        // The last block's bit taken away: the stream wants another block.
        b[dataAt("Top/b/small.json")] &= 0xfe;
        return b;
      },
    },
    {
      name: "a local header that is not one",
      entry: "Top/a/big.txt",
      change: (b) => {
        b[entryAt("Top/a/big.txt").offset] = 0;
        return b;
      },
    },
    {
      name: "a Deflate64 stream that is damaged",
      entry: "Top/b/deflate64.bin",
      change: (b) => {
        // The stored block's length no longer matches its complement.
        b[dataAt("Top/b/deflate64.bin") + 1] ^= 0xff;
        return b;
      },
    },
  ];
  for (const d of damaged) {
    const file = path.join(scratch, "damaged.zip");
    const bytes = d.change(Buffer.from(archive));
    fs.writeFileSync(file, bytes);
    const changed: [number, number][] = [];
    bytes.forEach((byte, i) => {
      if (byte !== archive[i]) {
        changed.push([i, byte]);
      }
    });
    requests = [];
    const damagedZip = await openRemoteZip(pathToFileURL(file).toString(), { fetch: fetchFn });
    // A folder of its own: an extraction that never ends keeps its file open.
    const outOf = path.join(scratch, `damaged-${damaged.indexOf(d)}`);
    const one = damagedZip.entries
      .filter((entry) => entry.name === d.entry)
      .map((entry) => ({ entry, file: path.join(outOf, "one.bin") }));
    const result = await outcome(() => extractRemoteEntries(damagedZip, one, { fetch: fetchFn }));
    const dir = path.join(scratch, `damaged-large-${damaged.indexOf(d)}`);
    const largeResult = await outcome(() =>
      extractLargeEntry(damagedZip, one[0].entry, path.join(dir, "entry.bin"), path.join(dir, "entry.packed"), {
        fetch: fetchFn,
        verifyCrc: true,
      }),
    );
    steps.push({
      step: `damaged: ${d.name}`,
      entry: d.entry,
      changed,
      result,
      tree: tree(outOf),
      largeResult,
      largeTree: tree(dir),
    });
  }

  // Files that are no archive.
  const others: [string, Buffer | null][] = [
    ["not a zip", data(1, 5)],
    ["shorter than an end record", Buffer.from("short")],
    [
      "an end record with a directory past the file",
      Buffer.concat([archive.subarray(0, 100), archive.subarray(archive.length - 22)]),
    ],
    ["no file", null],
  ];
  for (const [name, bytes] of others) {
    const file = path.join(scratch, "other.zip");
    fs.rmSync(file, { force: true });
    if (bytes) {
      fs.writeFileSync(file, bytes);
    }
    requests = [];
    const result = await outcome(() => openRemoteZip(pathToFileURL(file).toString(), { fetch: fetchFn }));
    steps.push({ step: `open: ${name}`, bytes: bytes?.toString("base64") ?? null, result, requests });
  }

  // Cancelled before it starts.
  const controller = new AbortController();
  controller.abort();
  const cancelled = await outcome(() =>
    extractRemoteEntries(zip, wanted, { fetch: fetchFn, signal: controller.signal }),
  );
  steps.push({ step: "extract: cancelled before", result: cancelled });

  try {
    fs.rmSync(scratch, { recursive: true, force: true });
  } catch {
    // (a file an extraction that never ended still has open: the folder is removed after this run)
  }
  // The archive is made again by the test from the same data; of it, only what zlib packed is here.
  const packed: Record<string, string> = {
    "Top/a/big.txt": bigPacked.toString("base64"),
    "Top/b/small.json": zlib.deflateRawSync(files[4].data).toString("base64"),
    "Top/b/deflate64.bin": files[5].packed!.toString("base64"),
  };
  console.log(JSON.stringify({ packed, archiveSha256: sha256(archive), steps }));
}

main()
  .then(() => process.exit(0))
  .catch((err) => {
    console.error(err);
    process.exit(1);
  });
