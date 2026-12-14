/* eslint-disable no-console, no-bitwise */
/**
 * Golden answers of the highlights' readers and finders (replay_frames.ts, detect_highlights.ts,
 * lrz_clips.ts, analyze_replay.ts, match_frames.ts) over replays made here from a seed: games of 2
 * to 4 fighters with strings of hits, KOs, frames not read, pads and clip presses, in several
 * layouts of the fighter memory; the same cut short, with chunks that do not fit each other, and
 * files that are not replays.
 *
 *   node src-tauri/tools/golden/run.js src-tauri/crates/replays/tests/golden/highlights.golden.ts \
 *     > src-tauri/crates/replays/tests/golden/highlights.json
 */
import { analyzeReplay, analyzeTimeline } from "@replays/highlights/analyze_replay";
import { findConversions, moveStarts } from "@replays/highlights/detect_highlights";
import { findLrzClips, longestLrzHold } from "@replays/highlights/lrz_clips";
import { matchFrames } from "@replays/highlights/match_frames";
import type { Timeline } from "@replays/highlights/replay_frames";
import { decodeTimeline, PAD_KEPT, readTimeline } from "@replays/highlights/replay_frames";
import { crc32 } from "@replays/replay_format";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import os from "os";
import path from "path";

import type { Part } from "./_games";
import { file, info, layout, parts, portsOf, simulate, SIZES } from "./_games";
import { answer, answerAsync, chunk, header, rng, trailer, write } from "./_lib";

// ---- what is compared ----
const BUTTONS = [undefined, 0x0010, 0x0160, 0x1004, 0];

function crcOf(a: Float32Array | Int32Array | Uint32Array | Uint16Array | Uint8Array, length = a.length): number {
  let copy = a.slice();
  if (copy instanceof Float32Array) {
    // (One NaN for all: which NaN a number is does not survive a JavaScript number.)
    for (let i = 0; i < copy.length; i++) {
      if (Number.isNaN(copy[i])) {
        copy[i] = NaN;
      }
    }
  }
  if (copy.length !== length) {
    // (A port without pads in a long game: its readers take what is past the end as 0.)
    const whole = new Uint8Array(length);
    whole.set(copy.subarray(0, length) as Uint8Array);
    copy = whole;
  }
  return crc32(Buffer.from(copy.buffer, copy.byteOffset, copy.byteLength));
}

function timelineSummary(t: Timeline) {
  return {
    firstFrame: t.firstFrame,
    frames: t.frames,
    players: t.players,
    recorderPort: t.recorderPort,
    isTeams: t.isTeams,
    stageId: t.stageId,
    gameBuild: t.gameBuild,
    damage: t.damage.map((c) => crcOf(c)),
    stocks: t.stocks.map((c) => crcOf(c)),
    status: t.status.map((c) => crcOf(c)),
    attacker: t.attacker.map((c) => crcOf(c)),
    anim: t.anim.map((c) => crcOf(c)),
    motion: t.motion.map((c) => crcOf(c)),
    x: t.x.map((c) => crcOf(c)),
    y: t.y.map((c) => crcOf(c)),
    kind: t.kind.map((c) => crcOf(c)),
    aerialLandings: t.aerialLandings.map((c) => crcOf(c)),
    lCancels: t.lCancels.map((c) => crcOf(c)),
    hitRecord: t.hitRecord ? t.hitRecord.map((c) => crcOf(c)) : null,
    pads: t.pads.map((c) => crcOf(c, t.frames * PAD_KEPT)),
    after: t.after ? { port: t.after.port, frames: t.after.buttons.length, buttons: crcOf(t.after.buttons) } : null,
  };
}

function summary(data: Buffer) {
  const t = decodeTimeline(data);
  const everyone = t.players.map((p) => p.index);
  return {
    timeline: timelineSummary(t),
    moveStarts: everyone.map((i) => crcOf(moveStarts(t, i))),
    conversions: findConversions(t),
    scoresWithoutVariety: findConversions(t, { noVariety: true }).map((c) => c.score),
    holds: everyone.map((i) => longestLrzHold(t, i)),
    clips: BUTTONS.map((buttons) => findLrzClips(t, everyone, buttons)),
    analyzed: [
      analyzeTimeline(t, { highlights: true, clips: true, clipPlayers: "local" }),
      analyzeTimeline(t, { highlights: true, clips: true, clipPlayers: "all", clipButtons: 0x0160 }),
      analyzeTimeline(t, { highlights: false, clips: true, clipPlayers: "all" }),
      analyzeTimeline(t, { highlights: true, clips: false, clipPlayers: "local" }),
    ],
  };
}

const cases: { name: string; bytes: string; output: unknown }[] = [];
const add = (name: string, bytes: Buffer) => {
  cases.push({ name, bytes: bytes.toString("base64"), output: answer(() => summary(bytes)) });
};

// ---- games ----
for (let i = 0; i < 30; i++) {
  const r = rng(1000 + i);
  const n = r.pick([2, 2, 2, 3, 4]);
  const zelda = i % 5 === 0;
  const characters = zelda ? Array.from({ length: n }, () => r.pick([0x0e, 0x0f, 0x0e, 2])) : undefined;
  const mask = n === 2 ? r.pick([0x3, 0x3, 0x5, 0xa, 0xc]) : n === 3 ? r.pick([0x7, 0xd, 0xe]) : 0xf;
  // (A game stored as it is, not deflated, is a short one: the file of answers stays small.)
  const stored = i % 10 === 9;
  const g = simulate(r, n, stored ? 40 + r.int(40) : 200 + r.int(600), {
    wild: i % 7 === 6 ? 2 : 1,
    kinds: zelda ? Array.from({ length: n }, () => r.pick([0x0d, 0x0e])) : undefined,
    entries: i % 9 === 8 ? [0x10001, 0x20001, 0x10001, 0x30304] : undefined,
  });
  const without = r.pick([[], [], [], ["lCancel"], ["stop"], ["collisionHit"], ["lCancel", "stop", "collisionHit"]]);
  const l = layout(r, { without, shuffle: r.chance(0.6), roomy: r.chance(0.5) });
  const list = parts(g, {
    layout: l,
    info: info(r, mask, { characters }),
    fighterPorts: mask,
    perChunk: r.pick([60, 60, 60, 1, 7, 59, 61, 200]),
    firstFrame: r.pick([0, 0, 120, 0xfffffe00]),
    deflate: !stored,
  });
  if (r.chance(0.5)) {
    // The recording player's buttons after the end.
    const frames = 1 + r.int(200);
    const buttons: [number, number][] = [];
    for (let at = r.int(4); at < frames && buttons.length < 8; at += 1 + r.int(60)) {
      buttons.push([at, r.pick([0, 0x70, 0x100, 0x170, 0x1004, 0xffff])]);
    }
    const port = r.pick([...portsOf(mask), ...portsOf(mask), 0]) + 1;
    list.push({ type: "AFTR", raw: Buffer.from(JSON.stringify({ port, pad: 0, frames, buttons })), deflate: false });
  }
  add(`game ${i}`, file(list, { tail: r.chance(0.5) ? trailer(0, 600) : undefined }));
}

// A quiet game long enough for a column to grow twice, one of its players without pads; and a
// game of one fighter.
{
  const r = rng(77);
  const g = simulate(r, 2, 8200, { wild: 0, still: true });
  const l = layout(r);
  add("long game", file(parts(g, { layout: l, info: info(r, 0x3), fighterPorts: 0x3, perChunk: 600 })));
  add(
    "long game, a fighter without pads",
    file(parts(g, { layout: l, info: info(r, 0x3), fighterPorts: 0x3, padPorts: 0x1, perChunk: 600 })),
  );
  const alone = simulate(r, 1, 300);
  add("one fighter", file(parts(alone, { layout: l, info: info(r, 0x4), fighterPorts: 0x4 })));
}

// ---- chunks that do not fit ----
{
  const r = rng(5);
  const PER = 30;
  const g = simulate(r, 2, 3 * PER);
  const l = layout(r);
  const base = (): Part[] => parts(g, { layout: l, info: info(rng(6), 0x3), fighterPorts: 0x3, perChunk: PER });
  const variant = (name: string, change: (list: Part[]) => Part[] | void, o: { head?: Buffer; tail?: Buffer } = {}) => {
    const list = base();
    add(name, file(change(list) ?? list, o));
  };
  const nth = (list: Part[], type: string, n: number) => list.filter((p) => p.type === type)[n];
  const json = (type: string, value: unknown): Part => ({
    type,
    raw: Buffer.from(JSON.stringify(value)),
    deflate: false,
  });

  variant("as it is", () => undefined);
  variant("with a trailer", () => undefined, { tail: trailer(0) });
  variant("with a trailer whose CRC is wrong", () => undefined, {
    tail: Buffer.concat([trailer(0).subarray(0, 12), Buffer.alloc(4)]),
  });
  variant("a header of 64 bytes", () => undefined, { head: header(0xab, 1, 64) });
  variant("a header longer than the file", (list) => list.slice(0, 1), { head: header(0xab, 1, 4096).subarray(0, 32) });
  variant("a header size of 31", () => undefined, { head: header(0xab, 1, 31) });
  variant("a header size of 4097", () => undefined, { head: header(0xab, 1, 4097) });
  variant("format 2", () => undefined, { head: header(0xab, 2) });
  variant("format 1.7", () => undefined, { head: header(0xab, 1, 32, 7) });
  variant("no chunks", () => []);
  variant("no FTSP", (list) => list.filter((p) => p.type !== "FTSP"));
  variant("no INFO", (list) => list.filter((p) => p.type !== "INFO"));
  variant("no FRMS", (list) => list.filter((p) => p.type !== "FRMS"));
  variant("no FTRM", (list) => list.filter((p) => p.type !== "FTRM"));
  variant("FTRM before FRMS", (list) => {
    const out = list.filter((p) => p.type !== "FRMS" && p.type !== "FTRM");
    for (let i = 2; i + 1 < list.length; i += 2) {
      out.push(list[i + 1], list[i]);
    }
    return out;
  });
  variant("FTSP after the frames", (list) => [...list.filter((p) => p.type !== "FTSP"), nth(list, "FTSP", 0)]);
  variant("INFO twice", (list) => [
    ...list,
    json("INFO", { players: [{ port: 2, displayName: "Later" }], stageId: 7 }),
  ]);
  variant("INFO that is not JSON", (list) => [
    { type: "INFO", raw: Buffer.from("{nope"), deflate: false },
    ...list.slice(1),
  ]);
  variant("INFO that is an array", (list) => [json("INFO", [1, 2]), ...list.slice(1)]);
  variant("INFO over 64 KB", (list) => [
    ...list,
    json("INFO", { stageId: 9, pad: "x".repeat(70_000), players: [{ port: 1, displayName: "Big" }] }),
  ]);
  variant("INFO of exactly 64 KB", (list) => {
    const text = JSON.stringify({ stageId: 9, pad: "" });
    return [...list, json("INFO", { stageId: 9, pad: "x".repeat(64 * 1024 - text.length) })];
  });
  variant("INFO players twice the same port, a fifth, odd fields", (list) => [
    json("INFO", {
      players: [
        { port: 1, displayName: "First", characterId: 300, costume: -1, teamId: 2 },
        { port: 1, displayName: "Second", connectCode: "0123456789abcdefXYZ", characterId: 1.5, teamId: 3 },
        { port: 2, displayName: 5, connectCode: ["x"], characterId: "2", costume: 255 },
        "three",
        { port: 2, displayName: "Fourth 😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀" },
        { port: 2, displayName: "Fifth" },
      ],
      recorder: [1],
      isTeams: "true",
      stageId: 2.5,
      build: { gameBuild: 5 },
    }),
    ...list.slice(1),
  ]);
  variant("INFO players that is an object", (list) => [
    json("INFO", { players: { 0: { port: 1 } }, recorder: null }),
    ...list.slice(1),
  ]);
  variant("deflated INFO and FTSP", (list) =>
    list.map((p) => (p.type === "INFO" || p.type === "FTSP" ? { ...p, deflate: true } : p)),
  );
  variant("unknown chunks between", (list) =>
    list.flatMap((p) => [p, { type: "XXXX", raw: Buffer.from("anything"), deflate: false }]),
  );
  variant("a critical flag", (list) => list.map((p) => ({ ...p, flags: (p.deflate ? 1 : 0) | 2 })));
  variant("an unknown flag on the third FTRM", (list) => {
    nth(list, "FTRM", 2).flags = 1 | 4;
  });
  variant("a deflated chunk of no bytes", (list) => [
    list[0],
    { type: "XXXX", raw: Buffer.alloc(0), deflate: true },
    ...list.slice(1),
  ]);
  variant("a stored chunk of no bytes", (list) => [
    list[0],
    { type: "XXXX", raw: Buffer.alloc(0), deflate: false },
    ...list.slice(1),
  ]);
  variant("a raw length one more than it inflates to", (list) => {
    const p = nth(list, "FTRM", 1);
    p.rawLength = p.raw.length + 1;
  });
  variant("a raw length one less than it inflates to", (list) => {
    const p = nth(list, "FTRM", 1);
    p.rawLength = p.raw.length - 1;
  });
  variant("a raw length over 4 MB", (list) => {
    nth(list, "FTRM", 1).rawLength = 4 * 1024 * 1024 + 1;
  });
  variant("FRMS of 7 bytes", (list) => {
    nth(list, "FRMS", 1).raw = Buffer.alloc(7);
  });
  variant("FTRM of 15 bytes", (list) => {
    nth(list, "FTRM", 1).raw = Buffer.alloc(15);
  });
  variant("FRMS without its last pad byte", (list) => {
    const p = nth(list, "FRMS", 1);
    p.raw = p.raw.subarray(0, 8 + 2 * PER * 0x40 - 1);
  });
  variant("FRMS with just its pads", (list) => {
    const p = nth(list, "FRMS", 1);
    p.raw = p.raw.subarray(0, 8 + 2 * PER * 0x40);
  });
  variant("FTRM without its last byte", (list) => {
    const p = nth(list, "FTRM", 1);
    p.raw = p.raw.subarray(0, p.raw.length - 1);
  });
  variant("FTRM with a byte more", (list) => {
    const p = nth(list, "FTRM", 1);
    p.raw = Buffer.concat([p.raw, Buffer.alloc(1)]);
  });
  const edit = (type: string, n: number, change: (raw: Buffer) => void) => (list: Part[]) => {
    const p = nth(list, type, n);
    p.raw = Buffer.from(p.raw);
    change(p.raw);
  };
  variant(
    "the second FRMS starts a frame late",
    edit("FRMS", 1, (raw) => raw.writeUInt32LE(PER + 1, 0)),
  );
  variant(
    "the second FTRM starts a frame late",
    edit("FTRM", 1, (raw) => raw.writeUInt32LE(PER + 1, 0)),
  );
  variant(
    "the second FRMS has other ports",
    edit("FRMS", 1, (raw) => (raw[6] = 0x5)),
  );
  variant(
    "the second FTRM has other ports",
    edit("FTRM", 1, (raw) => (raw[8] = 0x5)),
  );
  variant("ports with high bits set", (list) => {
    for (const p of list) {
      if (p.type === "FRMS") {
        p.raw = Buffer.from(p.raw);
        p.raw[6] |= 0xf0;
      } else if (p.type === "FTRM") {
        p.raw = Buffer.from(p.raw);
        p.raw[8] |= 0xa0;
      }
    }
  });
  variant(
    "the second FTRM has another block size",
    edit("FTRM", 1, (raw) => raw.writeUInt32LE(l.block - 4, 12)),
  );
  variant(
    "the second FTRM counts more frames than it has",
    edit("FTRM", 1, (raw) => raw.writeUInt32LE(PER + 1, 4)),
  );
  variant(
    "the second FTRM counts 4 billion frames",
    edit("FTRM", 1, (raw) => raw.writeUInt32LE(0xffffffff, 4)),
  );
  variant(
    "the second FTRM counts over two hours",
    edit("FTRM", 1, (raw) => raw.writeUInt32LE(432_000, 4)),
  );
  variant(
    "the second FRMS counts more frames than it has",
    edit("FRMS", 1, (raw) => raw.writeUInt16LE(PER + 1, 4)),
  );
  variant(
    "the first FRMS has no frames",
    edit("FRMS", 0, (raw) => raw.writeUInt16LE(0, 4)),
  );
  variant(
    "the first FTRM has no frames",
    edit("FTRM", 0, (raw) => raw.writeUInt32LE(0, 4)),
  );
  variant("a FRMS of no frames first, from another frame", (list) => {
    const head = Buffer.alloc(8);
    head.writeUInt32LE(999, 0);
    head[6] = 0xf;
    return [list[0], list[1], { type: "FRMS", raw: head, deflate: false }, ...list.slice(2)];
  });
  variant("a FTRM of no frames and another block size first", (list) => {
    const head = Buffer.alloc(16);
    head[8] = 0xf;
    head.writeUInt32LE(12, 12);
    return [list[0], list[1], list[2], { type: "FTRM", raw: head, deflate: false }, ...list.slice(3)];
  });
  variant("fighter memory of no ports", (list) => {
    for (const p of list) {
      if (p.type === "FTRM") {
        p.raw = Buffer.from(p.raw);
        p.raw[8] = 0;
      }
    }
  });
  variant("pads for fewer frames than the fighters", (list) => list.filter((p, i) => p.type !== "FRMS" || i < 5));
  variant("fighter memory for fewer frames than the pads", (list) => list.filter((p, i) => p.type !== "FTRM" || i < 6));
  // The fighter memory's description.
  const ftsp = (name: string, value: unknown) =>
    variant(`FTSP ${name}`, (list) => [list[0], json("FTSP", value), ...list.slice(2)]);
  const without = (name: string) => l.blocks.filter((b) => b.name !== name);
  for (const [name] of SIZES) {
    ftsp(`without ${name}`, { blocks: without(name) });
  }
  ftsp("that is not an object", [1]);
  ftsp("without blocks", { bytes: l.block });
  ftsp("blocks that is an object", { blocks: { 0: l.blocks[0] } });
  ftsp("a block twice: the later one counts", { blocks: [...l.blocks, { name: "owner", offset: 4, size: 0x38 }] });
  ftsp("odd blocks among them", {
    blocks: [null, 5, "x", [], { name: 5 }, { name: "", offset: 0, size: 8 }, ...l.blocks],
  });
  ftsp("a block a field does not fit in", {
    blocks: l.blocks.map((b) => (b.name === "fighter" ? { ...b, size: 0x113 } : b)),
  });
  ftsp("a block that just holds its field", {
    blocks: l.blocks.map((b) => (b.name === "fighter" ? { ...b, size: 0x114 } : b)),
  });
  ftsp("an unneeded block a field does not fit in", {
    blocks: l.blocks.map((b) => (b.name === "lCancel" ? { ...b, size: 7 } : b)),
  });
  ftsp("a block past the end of the memory", {
    blocks: l.blocks.map((b) => (b.name === "status" ? { ...b, offset: l.block - 0x37 } : b)),
  });
  ftsp("a block that ends with the memory", {
    blocks: l.blocks.map((b) => (b.name === "status" ? { ...b, offset: l.block - 0x38 } : b)),
  });
  ftsp("an offset of 65536 and one of 65537", {
    blocks: [...l.blocks, { name: "stop", offset: 65536, size: 65536 }, { name: "lCancel", offset: 65537, size: 8 }],
  });
  ftsp("an offset that is not whole, a negative size", {
    blocks: l.blocks.map((b) =>
      b.name === "stop" ? { ...b, offset: 1.5 } : b.name === "lCancel" ? { ...b, size: -8 } : b,
    ),
  });
  ftsp("a block named as another's size", { blocks: [{ name: "owner.size", offset: 3, size: 4 }, ...l.blocks] });
  ftsp("a block named as another's size, after it", {
    blocks: [...l.blocks, { name: "owner.size", offset: 3, size: 4 }],
  });
  ftsp("a name of 40 letters", {
    blocks: [...without("entry"), { name: `entry${"y".repeat(35)}`, offset: 0, size: 8 }],
  });
  ftsp("names of the object's own", {
    blocks: [{ name: "__proto__", offset: 1, size: 2 }, { name: "constructor", offset: 1, size: 2 }, ...l.blocks],
  });
  // The buttons after the end.
  const aftr = (name: string, value: unknown) => variant(`AFTR ${name}`, (list) => [...list, json("AFTR", value)]);
  aftr("of three changes", {
    port: 1,
    frames: 180,
    buttons: [
      [0, 0x100],
      [30, 0x170],
      [34, 0],
    ],
  });
  aftr("before the frames", { port: 1, frames: 10, buttons: [[9, 0x70]] });
  aftr("from frame 0", { port: 2, frames: 1, buttons: [[0, 0x70]] });
  aftr("without changes", { port: 1, frames: 10, buttons: [] });
  aftr("a change at its last frame and one past it", {
    port: 1,
    frames: 10,
    buttons: [
      [9, 1],
      [10, 2],
    ],
  });
  aftr("changes out of order", {
    port: 1,
    frames: 10,
    buttons: [
      [5, 1],
      [5, 2],
    ],
  });
  aftr("a change that is not a pair", { port: 1, frames: 10, buttons: [[1, 1], 5] });
  aftr("a pair of one", { port: 1, frames: 10, buttons: [[1]] });
  aftr("buttons over 16 bits", { port: 1, frames: 10, buttons: [[1, 0x10000]] });
  aftr("port 5", { port: 5, frames: 10, buttons: [[1, 0x70]] });
  aftr("1800 frames", { port: 1, frames: 1800, buttons: [[1799, 0x70]] });
  aftr("1801 frames", { port: 1, frames: 1801, buttons: [[0, 0x70]] });
  aftr("no frames", { port: 1, frames: 0, buttons: [[0, 0x70]] });
  aftr("buttons that is an object", { port: 1, frames: 10, buttons: { 0: [0, 0x70] } });
  aftr("more changes than frames kept", {
    port: 1,
    frames: 1800,
    buttons: Array.from({ length: 1800 }, (_, i) => [i, i % 2 ? 0x70 : 0]),
  });
  aftr("a port without fighter memory", { port: 3, frames: 10, buttons: [[0, 0x70]] });
  variant("AFTR twice: the later one counts", (list) => [
    ...list,
    json("AFTR", { port: 1, frames: 10, buttons: [[0, 0x70]] }),
    json("AFTR", { port: 1, frames: 10, buttons: "none" }),
  ]);

  // Cut short and damaged.
  const whole = file(base(), { tail: trailer(0) });
  const cuts = rng(9);
  for (const at of [0, 8, 31, 32, 33, 51, 52, 53, whole.length - 1, whole.length - 16, whole.length - 17]) {
    add(`cut at ${at}`, whole.subarray(0, at));
  }
  for (let i = 0; i < 25; i++) {
    const at = cuts.int(whole.length);
    add(`cut at ${at} (random)`, whole.subarray(0, at));
  }
  for (let i = 0; i < 40; i++) {
    const damaged = Buffer.from(whole);
    const at = i < 12 ? 8 + cuts.int(24) : cuts.int(whole.length);
    damaged[at] ^= 1 << cuts.int(8);
    add(`bit flipped at ${at}`, damaged);
  }
  add("empty", Buffer.alloc(0));
  add("not a replay", Buffer.from("not a replay at all, not at all, not in the least"));
  add("the magic and nothing", Buffer.concat([header().subarray(0, 8), Buffer.alloc(24)]));
}

// ---- files ----
type FileCase = { name: string; bytes: string | null; folder?: boolean; output: unknown };

async function files(): Promise<FileCase[]> {
  const out: FileCase[] = [];
  const dir = await mkdtemp(path.join(os.tmpdir(), "golden-highlights-"));
  try {
    const r = rng(21);
    const g = simulate(r, 2, 400);
    const l = layout(r);
    const list = parts(g, { layout: l, info: info(r, 0x3), fighterPorts: 0x3, firstFrame: 100 });
    const endg = (value: unknown) => {
      const before = file(list);
      return Buffer.concat([before, chunk("ENDG", JSON.stringify(value)), trailer(before.length, 499)]);
    };
    const result = { endMethod: "game", firstFrame: 100, lastFrame: 499, finalFrame: 480, winnerPort: 1, players: [] };
    const named: [string, Buffer | null | "folder"][] = [
      ["a game in progress", file(list)],
      ["a whole game", endg(result)],
      ["a result without its frames", endg({ ...result, firstFrame: undefined, lastFrame: undefined })],
      ["a result whose last frame is before its first", endg({ ...result, firstFrame: 300, lastFrame: 200 })],
      ["a result of one frame", endg({ ...result, firstFrame: 300, lastFrame: 300 })],
      ["a result and no frames", Buffer.concat([header(), chunk("INFO", "{}"), chunk("ENDG", "{}"), trailer(32 + 22)])],
      ["no fighter memory", Buffer.concat([header(), chunk("INFO", "{}")])],
      ["not a replay", Buffer.from("not a replay at all, not at all, not in the least")],
      ["empty", Buffer.alloc(0)],
      ["missing", null],
      ["a folder", "folder"],
    ];
    for (const [name, bytes] of named) {
      const full = path.join(dir, `${out.length}.brep`);
      if (bytes === "folder") {
        await mkdir(full);
      } else if (bytes) {
        await writeFile(full, bytes);
      }
      // (The file's path, which is another at each run, is written as <path>.)
      const told = (value: unknown) =>
        JSON.parse(JSON.stringify(value).split(JSON.stringify(full).slice(1, -1)).join("<path>"));
      out.push({
        name,
        bytes: Buffer.isBuffer(bytes) ? bytes.toString("base64") : null,
        folder: bytes === "folder" ? true : undefined,
        output: told({
          timeline: await answerAsync(async () => timelineSummary(await readTimeline(full))),
          analyzed: await answerAsync(() => analyzeReplay(full, { highlights: true, clips: true, clipPlayers: "all" })),
          matchFrames: await answerAsync(() => matchFrames(full)),
        }),
      });
    }
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
  return out;
}

void files().then((fileCases) => write({ cases, files: fileCases }));
