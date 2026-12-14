/**
 * What src/spectate's LiveGameFile writes: the file's bytes after every step of fixed runs (create, append, end,
 * close), the errors it throws, and what frmsLastFrame reads from chunks whole, cut short and damaged, for
 * crates/spectate (tests/golden.rs):
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/spectate/tests/golden/files.golden.ts > src-tauri/crates/spectate/tests/golden/files.json
 */
import { mkdtemp, readFile, rm } from "fs/promises";
import os from "os";
import path from "path";
import { deflateRawSync, deflateSync, gzipSync } from "zlib";

import { crc32 } from "../../../../../src/replays/replay_format";
import { frmsLastFrame, LiveGameFile } from "../../../../../src/spectate/live_game_file";

const UID = "00112233445566778899aabbccddeeff";

/** mulberry32 */
function rng(seed: number) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function header(type: string, flags: number, storedLen: number, rawLen: number, crc: number): Buffer {
  const h = Buffer.alloc(20);
  h.write(type, 0, "latin1");
  h.writeUInt32LE(flags >>> 0, 4);
  h.writeUInt32LE(storedLen >>> 0, 8);
  h.writeUInt32LE(rawLen >>> 0, 12);
  h.writeUInt32LE(crc >>> 0, 16);
  return h;
}

/** A chunk as the replay writer stores it (ReplayFile EncodeChunk). */
function chunk(type: string, raw: Buffer, deflate = false): Buffer {
  const stored = deflate ? deflateSync(raw) : raw;
  return Buffer.concat([header(type, deflate ? 1 : 0, stored.length, raw.length, crc32(stored)), stored]);
}

function frmsRaw(first: number, count: number, more = 10): Buffer {
  const raw = Buffer.alloc(6 + more);
  raw.writeUInt32LE(first >>> 0, 0);
  raw.writeUInt16LE(count, 4);
  for (let i = 6; i < raw.length; i++) {
    raw[i] = (i * 37) & 0xff;
  }
  return raw;
}

const frms = (first: number, count: number, deflate = true) => chunk("FRMS", frmsRaw(first, count), deflate);

type Op = { op: "create"; file: string; uid: string } | { op: "append"; hex: string } | { op: "end" } | { op: "close" };

async function main() {
  const random = rng(20261213);
  const dir = await mkdtemp(path.join(os.tmpdir(), "golden-spectate-files-"));

  // ---------------------------------------------------------------- frmsLastFrame
  const frames: { name: string; hex: string }[] = [];
  const add = (name: string, b: Buffer) => frames.push({ name, hex: b.toString("hex") });
  add("the test's", frms(1200, 60));
  add("stored as it is", frms(1200, 60, false));
  add("no frames", frms(1200, 0));
  add("no frames, stored as it is", frms(1200, 0, false));
  add("one frame", frms(0, 1));
  add("the largest numbers", frms(0xffffffff, 0xffff));
  add("the largest numbers, stored as they are", frms(0xffffffff, 0xffff, false));
  add("frame 4294967295 alone", frms(0xffffffff, 1, false));
  const whole = frms(7000, 60);
  for (let n = 0; n <= 28; n++) {
    add(`the first ${n} bytes`, whole.subarray(0, n));
  }
  for (let n = 29; n < whole.length; n++) {
    add(`cut to ${n} bytes`, whole.subarray(0, n));
  }
  add("with more after the stream", Buffer.concat([whole, Buffer.from("more bytes after")]));
  add("with another stream after it", Buffer.concat([whole, deflateSync(frmsRaw(1, 1))]));
  const rawOnly = frmsRaw(7000, 60);
  for (const rawLen of [0, 7, 8, 16, (1 << 20) - 1, 1 << 20, (1 << 20) + 1, 0xffffffff]) {
    const stored = deflateSync(rawOnly);
    add(
      `says its raw length is ${rawLen}`,
      Buffer.concat([header("FRMS", 1, stored.length, rawLen, crc32(stored)), stored]),
    );
    add(
      `says its raw length is ${rawLen}, stored as it is`,
      Buffer.concat([header("FRMS", 0, rawOnly.length, rawLen, crc32(rawOnly)), rawOnly]),
    );
  }
  for (const flags of [0, 1, 2, 3, 0xfffffffe, 0xffffffff, 0x80000001]) {
    const stored = deflateSync(rawOnly);
    add(`flags ${flags}`, Buffer.concat([header("FRMS", flags, stored.length, rawOnly.length, 0), stored]));
  }
  for (const n of [0, 1, 5, 6, 7, 8, 9]) {
    const raw = frmsRaw(300, 5).subarray(0, n);
    add(`${n} raw bytes`, chunk("FRMS", raw, true));
    add(`${n} raw bytes, stored as they are`, chunk("FRMS", raw, false));
  }
  for (const size of [(1 << 20) - 1, 1 << 20, (1 << 20) + 1, 3 << 20]) {
    const raw = Buffer.alloc(size);
    raw.writeUInt32LE(100, 0);
    raw.writeUInt16LE(50, 4);
    const stored = deflateSync(raw);
    add(`${size} raw bytes`, Buffer.concat([header("FRMS", 1, stored.length, 1 << 20, crc32(stored)), stored]));
  }
  {
    const stored = deflateRawSync(rawOnly);
    add("deflate without zlib's wrapper", Buffer.concat([header("FRMS", 1, stored.length, 16, 0), stored]));
    const gz = gzipSync(rawOnly);
    add("gzip", Buffer.concat([header("FRMS", 1, gz.length, 16, 0), gz]));
    const withDict = Buffer.from(deflateSync(rawOnly));
    withDict[1] |= 0x20;
    withDict[1] += 31 - (withDict.readUInt16BE(0) % 31 || 31);
    add("asks for a dictionary", Buffer.concat([header("FRMS", 1, withDict.length, 16, 0), withDict]));
    for (const level of [0, 1, 9]) {
      const s = deflateSync(rawOnly, { level });
      add(`level ${level}`, Buffer.concat([header("FRMS", 1, s.length, 16, 0), s]));
    }
    for (const first of [0x08, 0x18, 0x28, 0x38, 0x48, 0x58, 0x68, 0x78, 0x88, 0x79, 0x77]) {
      const s = Buffer.from(deflateSync(rawOnly));
      s[0] = first;
      s[1] = (s[1] & 0xe0) | 0;
      s[1] += 31 - (s.readUInt16BE(0) % 31 || 31);
      add(`zlib's first byte ${first.toString(16)}`, Buffer.concat([header("FRMS", 1, s.length, 16, 0), s]));
    }
  }
  // Damaged: bytes changed anywhere in a chunk of some length.
  const big = chunk(
    "FRMS",
    Buffer.concat([frmsRaw(5000, 120, 0), Buffer.from(Array.from({ length: 600 }, () => (random() * 7) | 0))]),
    true,
  );
  for (let i = 0; i < 400; i++) {
    const b = Buffer.from(big);
    const changes = 1 + ((random() * 3) | 0);
    for (let c = 0; c < changes; c++) {
      const at = i < 60 ? 20 + ((random() * 12) | 0) : (random() * b.length) | 0;
      b[at] = (random() * 256) | 0;
    }
    add(`damaged ${i}`, b);
  }
  const lastFrames = frames.map((f) => ({ ...f, last: frmsLastFrame(Buffer.from(f.hex, "hex")) }));

  // ---------------------------------------------------------------- the file, step by step
  const info = chunk("INFO", Buffer.from("{}"));
  const endg = chunk("ENDG", Buffer.from('{"endMethod":"game"}'));
  const add1 = (b: Buffer): Op => ({ op: "append", hex: b.toString("hex") });
  const runs: { name: string; ops: Op[] }[] = [
    {
      name: "a whole game",
      ops: [
        { op: "create", file: "1.brep", uid: UID },
        add1(info),
        add1(frms(600, 60)),
        add1(frms(660, 23)),
        add1(endg),
        { op: "end" },
        { op: "end" },
        { op: "close" },
        add1(info),
      ],
    },
    {
      name: "a game that did not end",
      ops: [
        { op: "create", file: "2.brep", uid: UID.toUpperCase() },
        add1(frms(600, 60)),
        add1(Buffer.from("not a chunk at all, really")),
        add1(Buffer.alloc(19)),
        add1(Buffer.alloc(20)),
        add1(Buffer.concat([header("XXXX", 0, 5, 5, 0), Buffer.alloc(4)])),
        add1(Buffer.concat([header("XXXX", 0, 5, 5, 0), Buffer.alloc(6)])),
        add1(Buffer.concat([header("XXXX", 9, 5, 0, 0), Buffer.alloc(5)])),
        { op: "close" },
        { op: "close" },
        { op: "end" },
        add1(info),
      ],
    },
    {
      name: "bad game ids",
      ops: [
        { op: "create", file: "x.brep", uid: "../../etc" },
        { op: "create", file: "x.brep", uid: "" },
        { op: "create", file: "x.brep", uid: `${UID}0` },
        { op: "create", file: "x.brep", uid: UID.slice(1) },
        { op: "create", file: "x.brep", uid: `${UID.slice(0, 31)}g` },
        { op: "create", file: "x.brep", uid: `${UID}\n` },
        { op: "create", file: "x.brep", uid: ` ${UID.slice(1)}` },
        { op: "create", file: "x.brep", uid: `${UID.slice(0, 30)}é` },
        { op: "create", file: "x.brep", uid: `${UID.slice(0, 31)}١` },
      ],
    },
    { name: "a folder that is not there", ops: [{ op: "create", file: "none/1.brep", uid: UID }] },
    {
      name: "ended with no chunk",
      ops: [{ op: "create", file: "3.brep", uid: UID }, { op: "end" }],
    },
    {
      name: "ended with frames and no ENDG",
      ops: [{ op: "create", file: "4.brep", uid: UID }, add1(frms(1, 5)), { op: "end" }],
    },
    {
      name: "ended with an ENDG and no frames",
      ops: [{ op: "create", file: "5.brep", uid: UID }, add1(info), add1(endg), { op: "end" }],
    },
    {
      name: "ended with an ENDG and frames that did not read",
      ops: [{ op: "create", file: "6.brep", uid: UID }, add1(frms(1, 0)), add1(endg), { op: "end" }],
    },
    {
      name: "frames after the ENDG, two ENDGs, frames that do not read after ones that do",
      ops: [
        { op: "create", file: "7.brep", uid: UID },
        add1(frms(10, 10)),
        add1(endg),
        add1(frms(20, 10, false)),
        add1(endg),
        add1(frms(1, 0)),
        add1(chunk("FRMS", Buffer.from("abc"))),
        add1(chunk("frms", frmsRaw(900, 9))),
        add1(chunk("ENDg", Buffer.from("{}"))),
        { op: "end" },
      ],
    },
    {
      name: "a last frame that does not fit the trailer",
      ops: [
        { op: "create", file: "8.brep", uid: UID },
        add1(frms(0xffffffff, 0xffff, false)),
        add1(endg),
        { op: "end" },
        { op: "end" },
        { op: "close" },
      ],
    },
    {
      name: "the last frame 4294967295 fits",
      ops: [{ op: "create", file: "9.brep", uid: UID }, add1(frms(0xffffffff, 1)), add1(endg), { op: "end" }],
    },
    {
      name: "the same file made again",
      ops: [
        { op: "create", file: "10.brep", uid: UID },
        add1(info),
        add1(frms(600, 60)),
        { op: "create", file: "10.brep", uid: "ffeeddccbbaa99887766554433221100" },
        add1(info),
        { op: "close" },
      ],
    },
  ];
  // Random runs.
  for (let r = 0; r < 12; r++) {
    const ops: Op[] = [{ op: "create", file: `r${r}.brep`, uid: UID }];
    const n = 3 + ((random() * 10) | 0);
    for (let i = 0; i < n; i++) {
      const pick = random();
      if (pick < 0.45) {
        ops.push(add1(frms((random() * 100000) | 0, (random() * 4) | 0, random() < 0.7)));
      } else if (pick < 0.6) {
        ops.push(add1(chunk("INFO", Buffer.from(JSON.stringify({ n: i })), random() < 0.5)));
      } else if (pick < 0.75) {
        ops.push(add1(endg));
      } else if (pick < 0.85) {
        ops.push(add1(Buffer.alloc((random() * 40) | 0, 1)));
      } else if (pick < 0.93) {
        ops.push({ op: "end" });
      } else {
        ops.push({ op: "close" });
      }
    }
    ops.push({ op: random() < 0.7 ? "end" : "close" });
    runs.push({ name: `random ${r}`, ops });
  }

  const outRuns: unknown[] = [];
  for (const run of runs) {
    let f: LiveGameFile | undefined;
    let file = "";
    const steps: unknown[] = [];
    for (const op of run.ops) {
      let error: string | null = null;
      try {
        if (op.op === "create") {
          file = path.join(dir, op.file);
          f = await LiveGameFile.create(file, op.uid);
        } else if (op.op === "append") {
          await f!.append(Buffer.from(op.hex, "hex"));
        } else if (op.op === "end") {
          await f!.end();
        } else {
          await f!.close();
        }
      } catch (err) {
        const e = err as Error & { code?: string };
        error = `${e.name}: ${e.message.split(dir).join("<dir>")}`;
      }
      const bytes = file ? await readFile(file).catch(() => null) : null;
      steps.push({
        ...op,
        error,
        size: f ? f.size : null,
        ended: f ? f.ended : null,
        bytes: bytes ? bytes.toString("hex") : null,
      });
    }
    await f?.close().catch(() => undefined);
    outRuns.push({ name: run.name, steps });
  }
  // Two files are still open (the one made again, and the one whose trailer could not be made): on Windows their
  // folder goes only when this process has ended, so an empty folder may be left behind.
  await rm(dir, { recursive: true, force: true }).catch(() => undefined);
  process.stdout.write(`${JSON.stringify({ sep: path.sep, frames: lastFrames, runs: outRuns }, null, 1)}\n`);
  process.exit(0);
}

void main();
