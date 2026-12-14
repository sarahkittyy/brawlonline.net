/* eslint-disable no-bitwise */
/**
 * Replays made from a seed, for this crate's golden scripts: a game's frames (fighters with strings
 * of hits, KOs, frames not read, pads, clip presses, and what the stats count), the fighter
 * memory's layout, and the file's chunks as a list that a case can change before it is written.
 */
import { deflateSync } from "zlib";

import type { rng } from "./_lib";
import { chunkOf, header } from "./_lib";

export type Rng = ReturnType<typeof rng>;

// ---- the fighter memory's layout ----
export type Block = { name: string; offset: number; size: number };
export type Layout = { blocks: Block[]; block: number };
/** The least size of each block that holds the fields read from it. */
export const SIZES: [string, number][] = [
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

export function layout(r: Rng, o: { without?: string[]; shuffle?: boolean; roomy?: boolean } = {}): Layout {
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
export type Fighter = {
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
export type Pad = { buttons: number; stick: [number, number]; c: [number, number]; l: number; r: number };
export type Game = { n: number; fighters: Fighter[][]; pads: Pad[][] };

export const IDLE = [0, 1, 0x0e, 0x16];
export const DEAD = 189;
export function someStatus(r: Rng): number {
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

export type Sim = {
  /** How wild: 0 a quiet game, 1 the usual, 2 values no game writes (NaN, negative stocks). */
  wild?: number;
  /** The players' entry ids. */
  entries?: number[];
  kinds?: number[];
  /** Animation frames stand still (a long game stays small). */
  still?: boolean;
  /** Now and then a fighter does what the stats count: a wavedash, a dash dance, a named move. */
  scripts?: boolean;
};

type Step = { status: number; motion?: number; frames: number; rise?: number };
/** What a fighter does over some frames, and the pad's B and stick on its first frame. */
type Script = { steps: Step[]; buttons?: number; stick?: [number, number]; c?: [number, number] };

function someScript(r: Rng): Script {
  const k = r.int(16);
  const some = (n: number) => 1 + r.int(n);
  if (k === 0) {
    // A wavedash: the jump squat, a moment in the air, the dodge, the landing.
    return {
      steps: [
        { status: 0x0a, frames: some(4) },
        { status: 0x0b, frames: some(7), rise: r.pick([0, 0, 0.05, 3]) },
        { status: 0x21, frames: some(3) },
        { status: 0x19, frames: 10 },
      ],
    };
  }
  if (k === 1) {
    // A waveland, or a late air dodge.
    return {
      steps: [
        { status: r.pick([0x0e, 0x0f, 0x0b, 0x0c]), frames: r.pick([0, 0, 3, 20]), rise: 1 },
        { status: 0x21, frames: r.pick([1, 2, 14, 15, 16, 30]) },
        { status: 0x19, frames: 10 },
      ],
    };
  }
  if (k === 2) {
    // A landing from a jump squat without a dodge.
    return {
      steps: [
        { status: 0x0a, frames: some(3) },
        { status: 0x0b, frames: some(12), rise: 0.5 },
        { status: 0x19, frames: 6 },
      ],
    };
  }
  if (k === 3) {
    // Dash dances (a Turn_Dash of one frame between two dashes), and what is not one.
    const turn = r.pick([0x07, 0x07, 0x07, 0x06]);
    return {
      steps: [
        { status: 0x03, frames: some(8) },
        { status: turn, frames: r.pick([1, 1, 1, 2]) },
        { status: 0x03, frames: some(8) },
        { status: turn, frames: 1 },
        { status: 0x03, frames: some(8) },
      ],
    };
  }
  if (k === 4) {
    return { steps: [{ status: r.pick([0x1e, 0x1f, 0x20, 0x21, 0x74]), frames: some(25) }] };
  }
  if (k === 5) {
    return { steps: [{ status: 0x24, motion: r.pick([0x48, 0x49, 0x4a, 0x47, 0x4b]), frames: some(12) }] };
  }
  if (k === 6) {
    // An aerial into its landing.
    return {
      steps: [
        { status: 0x33, motion: 0x61 + r.int(7), frames: some(25) },
        { status: 0x18, motion: 0x68, frames: r.int(8) },
      ],
    };
  }
  if (k === 7) {
    // A grab, a pummel, a throw.
    return {
      steps: [
        { status: 0x34 + r.int(5), frames: some(10) },
        { status: 0x3a, frames: r.int(6) },
        { status: 0x3c, motion: r.pick([0x72, 0x73, 0x74, 0x75, 0x76]), frames: some(20) },
      ],
    };
  }
  if (k === 8) {
    return { steps: [{ status: 0x76, motion: r.pick([0xd7, 0xdc, 0xd8]), frames: some(20) }] };
  }
  if (k === 9) {
    return { steps: [{ status: r.pick([0x25, 0x26, 0x27, 0x28, 0x29, 0x53, 0x8f, 0x39]), frames: some(20) }] };
  }
  if (k === 10) {
    // A smash: its start, its hold, the attack.
    const first = r.pick([0x2a, 0x2d, 0x30]);
    return {
      steps: [
        { status: first, frames: some(5) },
        { status: first + 1, frames: r.int(20) },
        { status: first + 2, frames: some(20) },
      ],
    };
  }
  if (k === 11) {
    return {
      steps: [{ status: r.pick([0x10b, 0xcc, 0xdb, 0xe6, 0xee, 0x102, 0x109, 0x10a, 0x54, 0x6f]), frames: some(30) }],
    };
  }
  // A special: B with the stick somewhere, or the C-stick; its chain of states.
  const stick = r.pick([
    [0, 0],
    [0, 127],
    [0, -127],
    [127, 0],
    [-90, 20],
    [26, 26],
    [25, 26],
    [60, 60],
    [60, -61],
    [36, 6],
    [37, 0],
  ]) as [number, number];
  return {
    steps: [
      { status: 0x112 + r.int(6), frames: some(15) },
      { status: 0x112 + r.int(6), frames: r.int(15) },
    ],
    buttons: r.chance(0.75) ? 0x200 : 0,
    stick,
    c: r.chance(0.3)
      ? (r.pick([
          [100, 0],
          [0, 100],
          [0, -100],
          [20, 20],
        ]) as [number, number])
      : undefined,
  };
}

export function simulate(r: Rng, n: number, frames: number, o: Sim = {}): Game {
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
  const doing = new Map<number, { script: Script; step: number; left: number }>();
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
      // What the stats count, a step at a time.
      let pressed: Script | null = null;
      if (o.scripts && !doing.has(p) && r.chance(1 / 45)) {
        const script = someScript(r);
        doing.set(p, { script, step: -1, left: 0 });
        // (The press comes with the move, or up to some frames before it: a buffered one.)
        pressed = script;
      }
      const now = doing.get(p);
      if (now) {
        while (now.left === 0 && now.step + 1 < now.script.steps.length) {
          now.step += 1;
          now.left = now.script.steps[now.step].frames;
          if (now.left > 0) {
            s.anim = 0;
          }
        }
        if (now.left === 0) {
          doing.delete(p);
          s.status = 0;
          s.motion = 0;
        } else {
          const step = now.script.steps[now.step];
          now.left -= 1;
          s.status = step.status;
          s.motion = step.motion ?? s.motion;
          s.y += step.rise ?? 0;
        }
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
          doing.delete(p);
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
      if (pressed) {
        // B and the stick for this frame; the frame before had no B.
        b.buttons = (b.buttons & ~0x200) >>> 0;
        if (f > 0 && game.pads[f - 1][p]) {
          game.pads[f - 1][p].buttons = (game.pads[f - 1][p].buttons & ~0x200) >>> 0;
        }
        b.buttons = (b.buttons | (pressed.buttons ?? 0)) >>> 0;
        b.stick = pressed.stick ?? b.stick;
        b.c = pressed.c ?? b.c;
      }
      game.pads[f][p] = { ...b, buttons: (b.buttons | down) >>> 0, stick: [...b.stick], c: [...b.c] };
    }
  }
  return game;
}

export function fighterRow(l: Layout, s: Fighter): Buffer {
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

export function padRow(p: Pad): Buffer {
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
export function deltas(rows: Buffer[]): Buffer {
  const out = Buffer.concat(rows);
  for (let i = rows.length - 1; i > 0; i--) {
    for (let k = 0; k < rows[i].length; k++) {
      out[i * rows[i].length + k] ^= rows[i - 1][k];
    }
  }
  return out;
}

export const portsOf = (mask: number) => [0, 1, 2, 3].filter((p) => (mask >> p) & 1);

export type Part = { type: string; raw: Buffer; deflate: boolean; flags?: number; rawLength?: number };
export type Build = {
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

export const PORT_MASKS = [0, 0x1, 0x3, 0x7, 0xf];

export function info(r: Rng, mask: number, o: { characters?: number[] } = {}): unknown {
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

export function parts(g: Game, b: Build): Part[] {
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

export function file(list: Part[], o: { head?: Buffer; tail?: Buffer } = {}): Buffer {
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
