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
import { deflateSync } from "zlib";

import { answer, answerAsync, chunk, chunkOf, header, rng, trailer, write } from "./_lib";

type Rng = ReturnType<typeof rng>;

// ---- the fighter memory's layout ----
type Block = { name: string; offset: number; size: number };
type Layout = { blocks: Block[]; block: number };
/** The least size of each block that holds the fields read from it. */
const SIZES: [string, number][] = [
  ["entry", 8],
  ["owner", 0x38],
  ["status", 0x38],
  ["damage", 0x8c],
  ["motion", 0x5c],
  ["posture", 0x14],
  ["fighter", 0x114],
  ["lCancel", 8],
  ["stop", 0x20],
  ["collisionHit", 0x68],
];

function layout(r: Rng, o: { without?: string[]; shuffle?: boolean; roomy?: boolean } = {}): Layout {
  let names = SIZES.filter(([name]) => !(o.without ?? []).includes(name));
  if (o.shuffle) {
    names = names
      .map((x) => ({ x, k: r.next() }))
      .sort((a, b) => a.k - b.k)
      .map(({ x }) => x);
  }
  let offset = 0;
  const blocks: Block[] = [];
  for (const [name, least] of names) {
    offset += o.roomy ? r.int(12) : 0;
    const size = least + (o.roomy ? r.int(20) : 0);
    blocks.push({ name, offset, size });
    offset += size;
  }
  return { blocks, block: offset + (o.roomy ? r.int(16) : 0) };
}

// ---- a game ----
type Fighter = {
  entry: number;
  damage: number;
  stocks: number;
  status: number;
  attacker: number;
  anim: number;
  motion: number;
  x: number;
  y: number;
  kind: number;
  landings: number;
  lCancels: number;
  hit: number[]; // stop +0x10, +0x1c, collisionHit +0x50.. (6 words), damage +0x64.. (8 words, not the attacker's)
  blank: boolean;
};
type Pad = { buttons: number; stick: [number, number]; c: [number, number]; l: number; r: number };
type Game = { n: number; fighters: Fighter[][]; pads: Pad[][] };

const IDLE = [0, 1, 0x0e, 0x16];
const DEAD = 189;
function someStatus(r: Rng): number {
  const k = r.int(20);
  if (k < 5) {
    return r.pick(IDLE);
  }
  if (k < 9) {
    return 0x24 + r.int(0x15); // attacks and grabs
  }
  if (k < 10) {
    return r.pick([0x3a, 0x3c, 0x53, 0x76, 0x8f, 0x18, 0x33, 0x33]);
  }
  if (k < 13) {
    return 0x112 + r.int(6); // specials
  }
  if (k < 16) {
    return 0x3d + r.int(0x28); // captured, hitstun, down, techs
  }
  if (k < 17) {
    return r.pick([0x6e, 0x70, 0xcc, 0xeb, 267, 0x65, 0x71]);
  }
  if (k < 18) {
    return 0x34 + r.int(5); // grabs
  }
  return r.pick([-1, 0x7fffffff, 0x400 + 0x45, 0x200 + DEAD, 1023, 1024, 511, 512, -2147483648]);
}

type Sim = {
  /** How wild: 0 a quiet game, 1 the usual, 2 values no game writes (NaN, negative stocks). */
  wild?: number;
  /** The players' entry ids. */
  entries?: number[];
  kinds?: number[];
  /** Animation frames stand still (a long game stays small). */
  still?: boolean;
};

function simulate(r: Rng, n: number, frames: number, o: Sim = {}): Game {
  const wild = o.wild ?? 1;
  const entries = o.entries ?? [0x10001, 0x10102, 0x20203, 0x30304];
  const state: Fighter[] = Array.from({ length: n }, (_, p) => ({
    entry: entries[p],
    damage: 0,
    stocks: 3,
    status: 0,
    attacker: 0,
    anim: 0,
    motion: 0,
    x: (p - 1) * 30,
    y: 0,
    kind: o.kinds?.[p] ?? 5 + p,
    landings: 0,
    lCancels: 0,
    hit: Array.from({ length: 16 }, () => 0),
    blank: false,
  }));
  const pad: Pad[] = Array.from({ length: n }, () => ({ buttons: 0, stick: [0, 0], c: [0, 0], l: 0, r: 0 }));
  const game: Game = { n, fighters: [], pads: [] };
  // A string: `by` hits `on` every few frames until `until`; then perhaps a KO.
  let string: { by: number; on: number; until: number; next: number; ko: boolean } | null = null;
  const dying = new Map<number, number>(); // player -> the frame the stock goes
  const away = new Map<number, number>(); // player -> not read until this frame
  const lrz = new Map<number, number>(); // player -> hotkey down until this frame
  const hotkey = r.pick([0x70, 0x70, 0x0160, 0x1004]);
  for (let f = 0; f < frames; f++) {
    if (!string && n > 1 && r.chance(wild ? 1 / 70 : 1 / 400)) {
      const by = r.int(n);
      const on = (by + 1 + r.int(n - 1)) % n;
      string = { by, on, until: f + 20 + r.int(160), next: f + r.int(8), ko: r.chance(0.5) };
    }
    for (let p = 0; p < n; p++) {
      const s = state[p];
      if (!o.still) {
        s.anim += r.chance(0.9) ? 1 : r.pick([0.5, 0.25, 0, -0.25, -0.5, -0.75, 2]);
      }
      if (r.chance(1 / 16)) {
        const before = s.status;
        s.status = someStatus(r);
        if (r.chance(0.85) || before === s.status) {
          s.motion = r.int(12);
          s.anim = 0;
        }
      } else if (r.chance(1 / 45)) {
        s.motion = r.int(12);
      } else if (r.chance(1 / 50)) {
        s.anim = 0;
      }
      if (r.chance(1 / 30)) {
        s.x += r.pick([-3.5, 2.25, 10, -20]);
        s.y = r.pick([0, 12.5, 40, -5]);
      }
      if (r.chance(1 / 90)) {
        s.landings += 1;
        s.lCancels += r.chance(0.6) ? 1 : 0;
      }
      if (o.kinds && r.chance(1 / 120)) {
        s.kind = r.pick([0x0d, 0x0e, 0x0d, 0x0e, 0x21]);
      }
      // Hits.
      const stringHit = string && string.on === p && f >= string.next;
      if (stringHit || r.chance(wild ? 1 / 150 : 1 / 900)) {
        const by = stringHit && string ? string.by : (p + 1 + r.int(Math.max(n - 1, 1))) % n;
        s.damage += r.pick([0.03, 0.05, 0.0625, 1, 1, 2.5, 3, 7, 9.5, 13.25, 20]);
        s.attacker = r.chance(0.08) ? r.pick([0, 0xdead, entries[p]]) : entries[by];
        if (r.chance(0.85)) {
          s.status = 0x3d + r.int(0x28);
          s.anim = 0;
        }
        s.hit[r.int(16)] = r.int(0x10000);
        if (stringHit && string) {
          string.next = f + 4 + r.int(r.chance(0.2) ? 70 : 24);
        }
      } else if (string && string.on === p && r.chance(0.7) && !dying.has(p)) {
        // Held in hitstun between the hits.
        if (!(s.status >= 0x3d && s.status < 0x65)) {
          s.status = 0x45;
        }
      }
      if (r.chance(1 / 400)) {
        s.damage += 1; // from no one: the hit words stay
      }
      if (wild === 2 && r.chance(1 / 60)) {
        const what = r.int(8);
        if (what === 0) {
          s.damage = r.pick([NaN, Infinity, -Infinity, -5, 1e30, -0]);
        } else if (what === 1) {
          s.stocks = r.pick([-1, 0, 5, 0x7fffffff, 3]);
        } else if (what === 2) {
          s.anim = r.pick([NaN, Infinity, -Infinity, 1e20]);
        } else if (what === 3) {
          s.entry = r.pick([0, entries[p], entries[(p + 1) % n], 0x10000 | (entries[p] & 0xffff), 0xffffffff]);
        } else if (what === 4) {
          s.attacker = r.pick([0xffffffff, 0, 1, entries[r.int(n)]]);
        } else {
          s.damage = Math.max(0, s.damage - 3);
        }
      }
      // KOs: Status_Dead, then the stock a frame or two seconds later, then some frames not read.
      if (string && string.on === p && f >= string.until) {
        if (string.ko && !dying.has(p)) {
          s.status = DEAD;
          dying.set(p, f + r.pick([1, 1, 130, 220]));
        }
        string = null;
      }
      if (!dying.has(p) && r.chance(wild ? 1 / 700 : 1 / 3000)) {
        s.status = r.pick([DEAD, 267, 0]);
        dying.set(p, f + r.pick([0, 1, 130]));
      }
      if (dying.get(p) === f) {
        dying.delete(p);
        s.stocks -= 1;
        s.damage = 0;
        if (r.chance(0.7)) {
          away.set(p, f + 1 + r.int(60));
        }
      }
      s.blank = (away.get(p) ?? -1) > f || r.chance(1 / 500);
      // The pad.
      const b = pad[p];
      if (r.chance(wild ? 1 / 5 : 1 / 40)) {
        b.buttons = (b.buttons ^ (1 << r.pick([0, 1, 2, 3, 8, 9, 10, 11, 12, 4, 5, 6, r.int(32)]))) >>> 0;
      }
      if (r.chance(wild ? 1 / 4 : 1 / 30)) {
        b.stick = r.pick([
          [0, 0],
          [127, 0],
          [-127, 0],
          [0, 127],
          [0, -127],
          [90, 90],
          [-90, 90],
          [28, 28],
          [40, 0],
          [41, 0],
          [24, 32],
          [-128, -128],
          [r.int(256) - 128, r.int(256) - 128],
        ]) as [number, number];
      }
      if (r.chance(1 / 25)) {
        b.c = r.pick([
          [0, 0],
          [0, 0],
          [100, 0],
          [0, -100],
          [-70, 70],
        ]) as [number, number];
      }
      if (r.chance(1 / 30)) {
        b.l = r.pick([0, 0, 0x50, 0x51, 0xff]);
        b.r = r.pick([0, 0, 0x30, 0x51]);
      }
      if (r.chance(wild ? 1 / 220 : 1 / 2000)) {
        lrz.set(p, f + 1 + r.int(14));
      }
      const down = (lrz.get(p) ?? -1) > f ? hotkey : 0;
      game.fighters[f] = game.fighters[f] ?? [];
      game.pads[f] = game.pads[f] ?? [];
      game.fighters[f][p] = { ...s, hit: [...s.hit] };
      game.pads[f][p] = { ...b, buttons: (b.buttons | down) >>> 0, stick: [...b.stick], c: [...b.c] };
    }
  }
  return game;
}

function fighterRow(l: Layout, s: Fighter): Buffer {
  const row = Buffer.alloc(l.block);
  if (s.blank) {
    return row;
  }
  const at = new Map(l.blocks.map((b) => [b.name, b] as const));
  const put = (name: string, offset: number, write: (at: number) => void) => {
    const b = at.get(name);
    if (b && offset + 4 <= b.size && b.offset + offset + 4 <= l.block) {
      write(b.offset + offset);
    }
  };
  put("entry", 0x04, (o) => row.writeUInt32BE(s.entry >>> 0, o));
  put("owner", 0x24, (o) => row.writeFloatBE(s.damage, o));
  put("owner", 0x34, (o) => row.writeInt32BE(s.stocks | 0, o));
  put("status", 0x34, (o) => row.writeInt32BE(s.status | 0, o));
  put("motion", 0x40, (o) => row.writeFloatBE(s.anim, o));
  put("motion", 0x58, (o) => row.writeInt32BE(s.motion | 0, o));
  put("posture", 0x0c, (o) => row.writeFloatBE(s.x, o));
  put("posture", 0x10, (o) => row.writeFloatBE(s.y, o));
  put("fighter", 0x110, (o) => row.writeUInt32BE(s.kind >>> 0, o));
  put("lCancel", 0x0, (o) => row.writeFloatBE(s.landings, o));
  put("lCancel", 0x4, (o) => row.writeFloatBE(s.lCancels, o));
  put("stop", 0x10, (o) => row.writeUInt32BE(s.hit[0], o));
  put("stop", 0x1c, (o) => row.writeUInt32BE(s.hit[1], o));
  for (let i = 0; i < 6; i++) {
    put("collisionHit", 0x50 + 4 * i, (o) => row.writeUInt32BE(s.hit[2 + i], o));
  }
  for (let i = 0; i < 8; i++) {
    put("damage", 0x64 + 4 * i, (o) => row.writeUInt32BE(s.hit[8 + i], o));
  }
  put("damage", 0x84, (o) => row.writeUInt32BE(s.attacker >>> 0, o));
  return row;
}

function padRow(p: Pad): Buffer {
  const row = Buffer.alloc(0x40);
  row.writeUInt32BE(p.buttons >>> 0, 0);
  row.writeInt8(p.stick[0], 0x30);
  row.writeInt8(p.stick[1], 0x31);
  row.writeInt8(p.c[0], 0x32);
  row.writeInt8(p.c[1], 0x33);
  row[0x34] = p.l;
  row[0x35] = p.r;
  row[0x10] = p.buttons & 0xff; // bytes that are not read
  return row;
}

/** Rows XORed with the row before. */
function deltas(rows: Buffer[]): Buffer {
  const out = Buffer.concat(rows);
  for (let i = rows.length - 1; i > 0; i--) {
    for (let k = 0; k < rows[i].length; k++) {
      out[i * rows[i].length + k] ^= rows[i - 1][k];
    }
  }
  return out;
}

const portsOf = (mask: number) => [0, 1, 2, 3].filter((p) => (mask >> p) & 1);

type Part = { type: string; raw: Buffer; deflate: boolean; flags?: number; rawLength?: number };
type Build = {
  layout: Layout;
  info?: unknown;
  /** The ports with fighter memory (the game's players, in order) and with pads. */
  fighterPorts?: number;
  padPorts?: number;
  perChunk?: number;
  firstFrame?: number;
  deflate?: boolean;
  /** Frames of pads left out at the end. */
  padsShort?: number;
};

const PORT_MASKS = [0, 0x1, 0x3, 0x7, 0xf];

function info(r: Rng, mask: number, o: { characters?: number[] } = {}): unknown {
  const ports = portsOf(mask);
  const names = ["Alice", "Bob", "Çağla", "デデデ", "A very long name of more than thirty-two letters"];
  return {
    players: ports.map((p, i) => ({
      port: p + 1,
      displayName: r.chance(0.1) ? "" : names[(p + r.int(2)) % names.length],
      connectCode: r.chance(0.1) ? undefined : `P${p}#${100 + p}`,
      characterId: o.characters?.[i] ?? r.pick([2, 0x0e, 0x0f, 22, 0x27, 255, 256]),
      costume: r.int(6),
      teamId: r.pick([null, null, 0, 1, 2, 3]),
    })),
    recorder: r.chance(0.9) ? { port: r.chance(0.85) ? r.pick(ports) + 1 : r.pick([0, 5, 1.5, "1"]) } : undefined,
    isTeams: r.pick([false, false, true, 1]),
    stageId: r.pick([2, 0x21, 0xffff, 0x10000, -1, null]),
    build: r.pick([
      undefined,
      {},
      { gameBuild: "pplus:0123456789abcdef0123456789abcdef" },
      { gameBuild: "pplus:0123456789ABCDEF0123456789abcdef" },
      { gameBuild: "legacy te:0123456789abcdef0123456789abcdef" },
    ]),
  };
}

function parts(g: Game, b: Build): Part[] {
  const fighterPorts = b.fighterPorts ?? PORT_MASKS[g.n];
  const padPorts = b.padPorts ?? fighterPorts;
  const perChunk = b.perChunk ?? 60;
  const deflate = b.deflate ?? true;
  const frames = g.fighters.length;
  const out: Part[] = [
    { type: "INFO", raw: Buffer.from(JSON.stringify(b.info ?? {})), deflate: false },
    {
      type: "FTSP",
      raw: Buffer.from(JSON.stringify({ bytes: b.layout.block, blocks: b.layout.blocks })),
      deflate: false,
    },
  ];
  const players = portsOf(fighterPorts);
  for (let first = 0; first < frames; first += perChunk) {
    const n = Math.min(perChunk, frames - first);
    const padCount = Math.max(0, Math.min(n, frames - (b.padsShort ?? 0) - first));
    const padHead = Buffer.alloc(8);
    padHead.writeUInt32LE(((b.firstFrame ?? 0) + first) >>> 0, 0);
    padHead.writeUInt16LE(padCount, 4);
    padHead[6] = padPorts;
    const padRows = portsOf(padPorts).map((port) => {
      const index = players.indexOf(port);
      return deltas(
        Array.from({ length: padCount }, (_, f) =>
          padRow(index >= 0 ? g.pads[first + f][index] : { buttons: 0x70, stick: [1, 1], c: [0, 0], l: 0, r: 0 }),
        ),
      );
    });
    // (After the pads: the frames' checksums and a count, which the launcher does not read.)
    out.push({ type: "FRMS", raw: Buffer.concat([padHead, ...padRows, Buffer.alloc(4 * padCount + 2, 7)]), deflate });
    const head = Buffer.alloc(16);
    head.writeUInt32LE(((b.firstFrame ?? 0) + first) >>> 0, 0);
    head.writeUInt32LE(n, 4);
    head[8] = fighterPorts;
    head.writeUInt32LE(b.layout.block, 12);
    const rows = players.map((_, index) =>
      deltas(Array.from({ length: n }, (_x, f) => fighterRow(b.layout, g.fighters[first + f][index]))),
    );
    out.push({ type: "FTRM", raw: Buffer.concat([head, ...rows]), deflate });
  }
  return out;
}

function file(list: Part[], o: { head?: Buffer; tail?: Buffer } = {}): Buffer {
  return Buffer.concat([
    o.head ?? header(),
    ...list.map((p) =>
      chunkOf(
        p.type,
        p.flags ?? (p.deflate ? 1 : 0),
        p.deflate ? deflateSync(p.raw) : p.raw,
        p.rawLength ?? p.raw.length,
      ),
    ),
    ...(o.tail ? [o.tail] : []),
  ]);
}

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
