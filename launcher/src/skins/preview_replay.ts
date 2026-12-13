// The skin preview's replay (docs/design/skins.md §3): a made-up .brep that the render Dolphin plays
// with the comm file's `"preview": true` (Dolphin's ReplayPlayback.h). The game itself loads the
// fighter, so its props, effects and flat or outlined looks (Game & Watch) are the game's own.
//
// It is a three-player time match on one stage: port 1 is the previewed fighter, walking along a
// tape (stand, walk right, stand, walk left, stand); ports 2 and 3 carry the "gone" marker from the
// first frame, so the plugin takes them out of the match as it does a player who left (3-4 player
// matches only, so three ports), and a time match goes on with one fighter left. A preview has no
// recording's state: Dolphin's preview mode plays the local game's own (its init block, task order
// and sync block) and never compares checksums, so only SETP's session is read.
import { crc32 } from "@replays/replay_format";
import { deflateSync } from "zlib";

/** The SESSION block (game-code/PPOnline/include/ppom.h, v13 size): what PlaybackSession reads. */
const SESSION_SIZE = 0x640;
const S_MODE = 0x05;
const S_GAME = 0x06;
const S_LAST_WINNER = 0x07;
const S_STAGE = 0x08;
const S_NUM_PLAYERS = 0x0b;
const S_PLAYERS = 0x0c;
const SP_SIZE = 0x80;
const SP_PRESENT = 0;
const SP_KIND = 1;
const SP_COSTUME = 2;
const SP_TEAM = 3;
const S_TEAMS = 0x210;
const S_RULES = 0x220;
const RU_VALID = 0;
const RU_STYLE = 1;
const RU_STOCKS = 2;
const RU_TIME = 3;
const RU_DAMAGE = 4;
const RU_TEAM_ATTACK = 5;
const RU_PAUSE = 6;
const NO_TEAM = 0xff;
const MODE_DIRECT = 2;
const STYLE_TIME = 0;

const PAD_SIZE = 0x40;
const PAD_STICK_X = 0x30;
/** gfPadStatus +0x39: "GON", the player left (Session::GONE_MARKER). */
const PAD_GONE = 0x39;
const PLAYERS = 3;
const FRAMES_PER_CHUNK = 60;
/** SETP start_frame: the frame of the session its first match frame is (120 in every recording). */
const START_FRAME = 120;

const MAGIC = Buffer.from([0x89, 0x42, 0x52, 0x50, 0x0d, 0x0a, 0x1a, 0x0a]);
const FLAG_DEFLATE = 1;
const FLAG_CRITICAL = 2;

/**
 * Where the tape walks: [first frame, last frame + 1, stick X (s8)]. Port 1 of a three-player match
 * starts at the right of the stages a preview plays on (PREVIEW_STAGES), facing the middle: it walks
 * left, then back as far, so it ends where it started and never walks off the stage (walking goes
 * over an edge), then turns to face left again, as it started, so that the video loops.
 */
const WALK: readonly [number, number, number][] = [
  [165, 245, -0x50],
  [275, 355, 0x50],
  [381, 384, -0x30],
]; /** The tape's length (frames). */
export const PREVIEW_FRAMES = 400;
/** The part a preview video shows: from after GO! (gone by frame 155) to the end. */
export const PREVIEW_CLIP = { startFrame: 155, endFrame: PREVIEW_FRAMES - 2 } as const;
/** The stages a preview plays on (P+ ids): port 1 starts on the right of each, on the ground. */
export const PREVIEW_STAGES: readonly number[] = [0x21];

export type PreviewSetup = {
  /** gmCharacterKind (common/game_characters.ts). */
  kind: number;
  /** The CSS costume index (Masquerade's / BrawlEx's slot). */
  costume: number;
  /** The game's stage id (common/stages.ts). */
  stage: number;
};

/** P1's stick on tape frame `f`: a short ramp into each walk, so it starts as a walk, not a dash. */
export function walkStickX(f: number): number {
  for (const [from, to, x] of WALK) {
    if (f >= from && f < to) {
      const ramp = Math.min(Math.abs(x), (f - from + 1) * 0x10);
      return x < 0 ? -ramp : ramp;
    }
  }
  return 0;
}

function walkPad(f: number): Buffer {
  const pad = Buffer.alloc(PAD_SIZE);
  pad.writeInt8(walkStickX(f), PAD_STICK_X);
  return pad;
}

function gonePad(): Buffer {
  const pad = Buffer.alloc(PAD_SIZE);
  pad.write("GON", PAD_GONE, "latin1");
  return pad;
}

/** The SESSION block of the preview's match (PlaybackSession checks every byte it takes). */
export function previewSession({ kind, costume, stage }: PreviewSetup): Buffer {
  const s = Buffer.alloc(SESSION_SIZE);
  s[S_MODE] = MODE_DIRECT;
  s[S_GAME] = 1;
  s[S_LAST_WINNER] = 0xff;
  s.writeUInt16BE(stage, S_STAGE);
  s[S_NUM_PLAYERS] = PLAYERS;
  for (let i = 0; i < 4; i++) {
    const p = S_PLAYERS + i * SP_SIZE;
    s[p + SP_PRESENT] = i < PLAYERS ? 1 : 0;
    // The others are the same fighter: nothing more to load, and they leave before the first frame.
    s[p + SP_KIND] = i < PLAYERS ? kind : 0xff;
    s[p + SP_COSTUME] = i < PLAYERS ? costume : 0;
    s[p + SP_TEAM] = NO_TEAM;
  }
  s[S_TEAMS] = 0;
  s[S_RULES + RU_VALID] = 1;
  s[S_RULES + RU_STYLE] = STYLE_TIME;
  s[S_RULES + RU_STOCKS] = 3;
  s[S_RULES + RU_TIME] = 5;
  s[S_RULES + RU_DAMAGE] = 10;
  s[S_RULES + RU_TEAM_ATTACK] = 1;
  s[S_RULES + RU_PAUSE] = 1;
  return s;
}

function chunk(type: string, raw: Buffer, { deflate, critical }: { deflate: boolean; critical: boolean }): Buffer {
  const stored = deflate ? deflateSync(raw) : raw;
  const head = Buffer.alloc(20);
  head.write(type, 0, "latin1");
  head.writeUInt32LE((deflate ? FLAG_DEFLATE : 0) | (critical ? FLAG_CRITICAL : 0), 4);
  head.writeUInt32LE(stored.length, 8);
  head.writeUInt32LE(raw.length, 12);
  head.writeUInt32LE(crc32(stored), 16);
  return Buffer.concat([head, stored]);
}

/** One FRMS chunk: its header, each port's pads (each XORed with the one before), zero checksums, no parts. */
function framesChunk(first: number, count: number, padOf: (port: number, f: number) => Buffer): Buffer {
  const head = Buffer.alloc(8);
  head.writeUInt32LE(first, 0);
  head.writeUInt16LE(count, 4);
  head[6] = (1 << PLAYERS) - 1;
  const parts: Buffer[] = [head];
  for (let port = 0; port < PLAYERS; port++) {
    let prev: Buffer = Buffer.alloc(PAD_SIZE);
    for (let f = first; f < first + count; f++) {
      const cur = padOf(port, f);
      const out = Buffer.alloc(PAD_SIZE);
      for (let i = 0; i < PAD_SIZE; i++) {
        out[i] = f === first ? cur[i] : cur[i] ^ prev[i];
      }
      parts.push(out);
      prev = cur;
    }
  }
  parts.push(Buffer.alloc(4 * count), Buffer.alloc(2));
  return chunk("FRMS", Buffer.concat(parts), { deflate: true, critical: true });
}

/** The preview's .brep. */
export function buildPreviewReplay(setup: PreviewSetup): Buffer {
  const header = Buffer.alloc(32);
  MAGIC.copy(header, 0);
  header.writeUInt16LE(1, 8); // format 1.0
  header.writeUInt16LE(0, 10);
  header.writeUInt32LE(32, 12);
  // (The uid: the same setup makes the same file, so a cached video's key is the file's bytes.)
  header.write(`skin${setup.kind}.${setup.costume}.${setup.stage}`.padEnd(16, "."), 16, 16, "latin1");
  const info = {
    v: 1,
    mode: "preview",
    stageId: setup.stage,
    players: [{ port: 1, displayName: "", characterId: setup.kind, costume: setup.costume }],
  };
  const setp = {
    v: 1,
    start_frame: START_FRAME,
    match_index: 0,
    seed: 0x5eed,
    ports: (1 << PLAYERS) - 1,
    local_slot: 0,
    host_slot: 0,
    session: previewSession(setup).toString("hex"),
    sync_task_order: false,
    holds: [0, 0, 0, 0],
  };
  const out: Buffer[] = [
    header,
    chunk("INFO", Buffer.from(JSON.stringify(info)), { deflate: false, critical: false }),
    chunk("SETP", Buffer.from(JSON.stringify(setp)), { deflate: false, critical: true }),
  ];
  const gone = gonePad();
  for (let first = 0; first < PREVIEW_FRAMES; first += FRAMES_PER_CHUNK) {
    const count = Math.min(FRAMES_PER_CHUNK, PREVIEW_FRAMES - first);
    out.push(framesChunk(first, count, (port, f) => (port === 0 ? walkPad(f) : gone)));
  }
  return Buffer.concat(out);
}
