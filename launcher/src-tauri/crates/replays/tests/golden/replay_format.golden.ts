/* eslint-disable no-console, no-bitwise */
/**
 * replay_format.ts's answers for replays made here: whole, cut short, damaged, hostile, and with
 * every field of INFO and ENDG at and past its limits.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/replays/tests/golden/replay_format.golden.ts > src-tauri/crates/replays/tests/golden/replay_format.json
 */
import {
  crc32,
  isReplayFileName,
  parseReplayHeader,
  readReplayFileInfo,
  readReplayHeader,
  toSlippiShapes,
} from "@replays/replay_format";
import { mkdtempSync, rmSync, writeFileSync } from "fs";
import os from "os";
import path from "path";
import { deflateSync } from "zlib";

import { answer, answerAsync, chunk, chunkOf, encode, header, rng, trailer, write } from "./_lib";

const INFO = {
  v: 1,
  startTime: "2026-10-12T18:03:12.345Z",
  mode: "ranked",
  matchId: "mode.ranked-2026-10-12T18:02:55.120Z-1a",
  gameIndex: 2,
  isTeams: false,
  stageId: 2,
  players: [
    { port: 2, uid: "u2", displayName: "Bob", connectCode: "BOB#2", characterId: 0x13, costume: 1, teamId: null },
    { port: 1, uid: "u1", displayName: "Alice\u202e", connectCode: "ALIC#1", characterId: 7, costume: 0, teamId: null },
  ],
  rules: { stocks: 4, timeMinutes: 8 },
  recorder: { port: 1, role: "host" },
  build: { dolphin: "test", sim: 1, game: "RSBE01" },
  session: { startFrame: 120 },
};
const ENDG = {
  endMethod: "game",
  firstFrame: 0,
  lastFrame: 5000,
  finalFrame: 4992,
  winnerPort: 1,
  players: [
    { port: 1, stocks: 2, damage: 40.5, isWinner: true },
    { port: 2, stocks: 0, damage: 0, isWinner: false },
  ],
};

type Options = {
  info?: Buffer | string;
  infoChunk?: Buffer;
  endg?: Buffer | string | false;
  endgChunk?: Buffer;
  head?: Buffer;
  /** Bytes between the ENDG chunk and the trailer. */
  gap?: Buffer;
  endgOffset?: (real: number) => number;
};

function replay(o: Options = {}): Buffer {
  const parts = [
    o.head ?? header(),
    o.infoChunk ?? chunk("INFO", o.info ?? JSON.stringify(INFO)),
    chunk("SETP", "{}"),
    chunk("FRMS", Buffer.alloc(300, 1), true),
  ];
  if (o.endg !== false) {
    const offset = parts.reduce((n, p) => n + p.length, 0);
    parts.push(o.endgChunk ?? chunk("ENDG", o.endg ?? JSON.stringify(ENDG)));
    if (o.gap) {
      parts.push(o.gap);
    }
    parts.push(trailer(o.endgOffset ? o.endgOffset(offset) : offset));
  }
  return Buffer.concat(parts);
}

const parse = (b: Buffer) =>
  answer(() => {
    const h = parseReplayHeader(b, b, b.length);
    return { header: h, slippi: toSlippiShapes(h) };
  });

const parseCases: { name: string; bytes: string; output: unknown }[] = [];
const add = (name: string, bytes: Buffer) => {
  parseCases.push({ name, bytes: bytes.toString("base64"), output: parse(bytes) });
};
const info = (name: string, value: unknown) => add(`info ${name}`, replay({ info: JSON.stringify(value) }));
const infoText = (name: string, text: Buffer | string) => add(`info text ${name}`, replay({ info: text }));
const endg = (name: string, value: unknown) => add(`endg ${name}`, replay({ endg: JSON.stringify(value) }));

// ---- whole, in progress, cut short, damaged ----
add("whole", replay());
add("no result", replay({ endg: false }));
{
  const whole = replay();
  const open = replay({ endg: false });
  const r = rng(1);
  const cuts = new Set<number>([
    0,
    1,
    8,
    31,
    32,
    33,
    51,
    52,
    53,
    whole.length - 1,
    whole.length - 15,
    whole.length - 16,
    whole.length - 17,
  ]);
  for (let i = 0; i < 40; i++) {
    cuts.add(r.int(whole.length));
  }
  for (const at of [...cuts].sort((a, b) => a - b)) {
    add(`whole cut at ${at}`, whole.subarray(0, at));
  }
  for (let i = 0; i < 12; i++) {
    const at = r.int(open.length);
    add(`no result cut at ${at}`, open.subarray(0, at));
  }
  for (let i = 0; i < 100; i++) {
    const b = Buffer.from(whole);
    const at = r.int(b.length);
    b[at] ^= 1 << r.int(8);
    add(`whole with a bit flipped at ${at}`, b);
  }
  for (let i = 0; i < 30; i++) {
    const b = Buffer.from(whole);
    const at = r.int(b.length - 8);
    for (let k = 0; k < 8; k++) {
      b[at + k] = r.int(256);
    }
    add(`whole with 8 random bytes at ${at}`, b);
  }
}
add("not a replay", Buffer.from("not a replay at all, not even close..."));
add("empty", Buffer.alloc(0));
add("zeros", Buffer.alloc(42));

// ---- the header ----
for (const major of [0, 2, 258, 65535]) {
  add(`format ${major}`, replay({ head: header(0xab, major) }));
}
add("minor 7", replay({ head: header(0xab, 1, 32, 7) }));
for (const size of [0, 31, 33, 64, 4096, 4097, 0xffffffff]) {
  add(`header size ${size}`, replay({ head: header(0x01, 1, size) }));
}
{
  const head = header();
  head[0] = 0x88;
  add("another magic", replay({ head }));
  const uid = header();
  for (let i = 0; i < 16; i++) {
    uid[16 + i] = (i * 37 + 5) & 0xff;
  }
  add("a uid", replay({ head: uid }));
}

// ---- the INFO chunk ----
{
  const json = Buffer.from(JSON.stringify(INFO));
  add("INFO deflated", replay({ infoChunk: chunk("INFO", json, true) }));
  add("INFO critical", replay({ infoChunk: chunkOf("INFO", 2, json, json.length) }));
  add("INFO deflated and critical", replay({ infoChunk: chunkOf("INFO", 3, deflateSync(json), json.length) }));
  for (const flags of [4, 8, 0x80000000, 0xffffffff, 5]) {
    add(`INFO flags ${flags}`, replay({ infoChunk: chunkOf("INFO", flags, json, json.length) }));
  }
  add("INFO raw length one more", replay({ infoChunk: chunkOf("INFO", 0, json, json.length + 1) }));
  add(
    "INFO deflated, raw length one less",
    replay({ infoChunk: chunkOf("INFO", 1, deflateSync(json), json.length - 1) }),
  );
  add(
    "INFO deflated, raw length one more",
    replay({ infoChunk: chunkOf("INFO", 1, deflateSync(json), json.length + 1) }),
  );
  add("INFO bad crc", replay({ infoChunk: chunkOf("INFO", 0, json, json.length, 12345) }));
  add("INFO not deflate", replay({ infoChunk: chunkOf("INFO", 1, json, json.length) }));
  const deflated = deflateSync(json);
  add(
    "INFO deflate cut",
    replay({ infoChunk: chunkOf("INFO", 1, deflated.subarray(0, deflated.length - 4), json.length) }),
  );
  add(
    "INFO deflate with bytes after it",
    replay({ infoChunk: chunkOf("INFO", 1, Buffer.concat([deflated, Buffer.from("more")]), json.length) }),
  );
  add("INFO empty", replay({ infoChunk: chunkOf("INFO", 0, Buffer.alloc(0), 0) }));
  add("INFO deflated empty", replay({ infoChunk: chunkOf("INFO", 1, deflateSync(Buffer.alloc(0)), 0) }));
  add("INFO deflated, no stored bytes", replay({ infoChunk: chunkOf("INFO", 1, Buffer.alloc(0), 0) }));
  add("first chunk is not INFO", replay({ infoChunk: chunk("SETP", json) }));
  add("first chunk is ENDG", replay({ infoChunk: chunk("ENDG", json) }));
  // At the limit and past it (64 KiB of JSON).
  const pad = (n: number) => Buffer.from(JSON.stringify({ ...INFO, pad: "x".repeat(n - json.length - 9) }));
  const atLimit = pad(64 * 1024);
  add(`INFO of ${atLimit.length} bytes`, replay({ infoChunk: chunk("INFO", atLimit, true) }));
  const past = pad(64 * 1024 + 1);
  add(`INFO of ${past.length} bytes`, replay({ infoChunk: chunk("INFO", past, true) }));
  add("INFO says 10 MiB", replay({ infoChunk: chunkOf("INFO", 0, json, 10 * 1024 * 1024) }));
  add(
    "INFO stored length past the file",
    Buffer.concat([header(), chunkOf("INFO", 0, json, json.length).subarray(0, 20 + 10)]),
  );
  add(
    "a deflate bomb for ENDG",
    Buffer.concat([replay({ endg: false }), chunk("ENDG", Buffer.alloc(1 << 20, 0x20), true)]),
  );
}

// ---- INFO's text ----
infoText("an array", "[]");
infoText("null", "null");
infoText("a string", '"x"');
infoText("a number", "1");
infoText("nothing", "");
infoText("an open brace", "{");
infoText("an empty object", "{}");
infoText("white space around", ` \t\r\n${JSON.stringify(INFO)}\n `);
infoText("a BOM first", `\ufeff${JSON.stringify(INFO)}`);
infoText("something after", `${JSON.stringify(INFO)}x`);
infoText("a comma after", `${JSON.stringify(INFO)},`);
infoText("a key twice", '{"mode":"ranked","mode":"direct","gameIndex":3,"gameIndex":"x","stageId":"x","stageId":4}');
infoText("single quotes", "{'mode':'ranked'}");
infoText("a trailing comma", '{"mode":"ranked",}');
infoText("a comment", '{"mode":"ranked"/*x*/}');
infoText("NaN", '{"gameIndex":NaN}');
infoText("a leading zero", '{"gameIndex":01}');
infoText("a plus", '{"gameIndex":+1}');
infoText("hex", '{"gameIndex":0x10}');
infoText("a dot without digits", '{"gameIndex":1.}');
infoText(
  "numbers written oddly",
  '{"gameIndex":2.0,"stageId":3e1,"rules":{"stocks":0.4E1,"timeMinutes":80e-1},"session":{"startFrame":1.2e2},"build":{"sim":4294967295.0}}',
);
infoText("numbers too large", '{"gameIndex":1e400,"stageId":-1e400,"build":{"sim":4294967296},"rules":{"stocks":1e2}}');
infoText("minus zero", '{"gameIndex":-0,"stageId":-0,"rules":{"timeMinutes":-0.0},"session":{"startFrame":-0}}');
infoText(
  "a number with many digits",
  '{"gameIndex":2.00000000000000000000000000000000001,"stageId":1.9999999999999999999999}',
);
infoText("a control character in a string", '{"mode":"ran\tked"}');
infoText("an escape that is not one", '{"mode":"ran\\xked"}');
infoText("a short unicode escape", '{"mode":"ran\\u12"}');
infoText(
  "escapes",
  '{"mode":"\\u0072\\u0041\\n\\t\\"\\\\\\/x","matchId":"\\ud83d\\ude00\\u00e9\\u202e\\u2066x\\u007f\\u0085\\u009f\\u00a0"}',
);
infoText("a lone surrogate at the end", '{"mode":"ab\\ud83d"}');
infoText("deep in an unused key", `{"x":${"[".repeat(5000)}${"]".repeat(5000)},"mode":"direct"}`);
infoText("deep objects in an unused key", `{"x":${'{"a":'.repeat(3000)}1${"}".repeat(3000)},"mode":"direct"}`);
infoText("deep in players", `{"players":[{"port":1,"uid":${"[".repeat(2000)}${"]".repeat(2000)}}],"mode":"direct"}`);
infoText("deep and unbalanced", `{"x":${"[".repeat(5000)}${"]".repeat(4999)},"mode":"direct"}`);
infoText("deep with a bad value", `{"x":${"[".repeat(500)}01${"]".repeat(500)},"mode":"direct"}`);
// Bytes that are not UTF-8, in a name: each broken part is one U+FFFD.
for (const [name, bytes] of [
  ["a lone continuation", [0x80]],
  ["a cut two-byte", [0xc3]],
  ["a cut three-byte", [0xe2, 0x82]],
  ["a cut four-byte", [0xf0, 0x9f, 0x98]],
  ["an overlong", [0xc0, 0xaf]],
  ["an encoded surrogate", [0xed, 0xa0, 0x80]],
  ["past U+10FFFF", [0xf4, 0x90, 0x80, 0x80]],
  ["0xff", [0xff, 0xfe]],
  ["a cut three-byte then ascii", [0xe2, 0x41]],
] as const) {
  const text = JSON.stringify({ ...INFO, mode: "M", matchId: "abcXYZdef" });
  const at = text.indexOf("XYZ");
  infoText(
    `not UTF-8: ${name}`,
    Buffer.concat([Buffer.from(text.slice(0, at)), Buffer.from(bytes), Buffer.from(text.slice(at + 3))]),
  );
}

// ---- INFO's fields ----
info("nothing in it", {});
for (const players of [
  null,
  "x",
  { 0: { port: 1 } },
  [],
  [null, 1, "x", [], { port: 1 }],
  [{ port: 0 }, { port: 5 }, { port: 1.5 }, { port: "2" }],
  [{ port: 1, uid: "a" }, { port: 1, uid: "b" }, { port: 3 }, { port: 2 }, { port: 4 }],
  [{ port: 4 }, { port: 3 }, { port: 2 }, { port: 1 }],
  [
    { port: 3, characterId: 255, costume: 255, teamId: 2 },
    { port: 2, characterId: 256, costume: 256, teamId: 3 },
  ],
  [
    { port: 1, characterId: -1, costume: -1, teamId: -1 },
    { port: 2, characterId: 1.5, costume: "1", teamId: 0 },
  ],
  [{ port: 1, uid: 5, displayName: null, connectCode: ["x"] }],
  [{ port: 1, uid: "u".repeat(200), displayName: "d".repeat(40), connectCode: "c".repeat(20) }],
  [{ port: 1, uid: "😀".repeat(130), displayName: "😀".repeat(33), connectCode: "é😀".repeat(9) }],
  [{ port: 1, displayName: "\u0000a\u001fb\u007fc\u0080d\u009fe\u00a0f\u202ag\u202eh\u2066i\u2069j\u2065k\u202fl" }],
  [{ port: 1, displayName: `${"\u202e".repeat(40)}after the controls` }],
]) {
  info(`players ${JSON.stringify(players).slice(0, 60)}`, { ...INFO, players });
}
for (const startTime of [
  "2026-10-12T18:03:12.345Z",
  "2026-10-12T18:03:12Z",
  "2026-10-12T18:03Z",
  "2026-10-12",
  "2026-10",
  "2026",
  "2026-10-12T18:03:12.345+02:00",
  "2026-10-12T18:03:12.345+0200",
  "2026-10-12T18:03:12",
  "2026-10-12 18:03:12",
  "2026-10-12T24:00:00Z",
  "2026-10-12T24:00:01Z",
  "2026-13-12T18:03:12Z",
  "2026-02-31T00:00:00Z",
  "2026-10-12T18:03:12.3456789Z",
  "+002026-10-12T18:03:12Z",
  "-000000-01-01T00:00:00Z",
  "20261012",
  "10/12/2026",
  "12 Oct 2026 18:03",
  "Mon, 12 Oct 2026 18:03:12 GMT",
  "October 12, 2026",
  "Oct 12",
  "tomorrow",
  "0",
  "1",
  "32",
  "2026-10-12T18:03:12.345Z ",
  " 2026-10-12T18:03:12.345Z",
  "2026-10-12T18:03:12.345Z" + "x".repeat(20),
  "12:30",
  "",
  " ",
  "x".repeat(41),
  "2026-10-12T18:03:12.345Z\u202e",
  "\u00002026-10-12",
]) {
  info(`startTime ${JSON.stringify(startTime)}`, { ...INFO, startTime });
}
info("startTime a number", { ...INFO, startTime: 1791828192345 });
for (const [key, values] of Object.entries({
  mode: ["", "x".repeat(17), 5, null, "twos", "ROOM", "ran\u0000ked"],
  matchId: ["", "m".repeat(129), 7, "\u202e"],
  gameIndex: [0, 1, 255, 256, -1, 1.5, "2", null, true],
  isTeams: [true, false, 1, "true", null],
  stageId: [0, 65535, 65536, -1, 2.5, "2", null],
  rules: [
    null,
    [],
    { stocks: 0, timeMinutes: -1 },
    { stocks: 1, timeMinutes: 0 },
    { stocks: 99, timeMinutes: 99 },
    { stocks: 100, timeMinutes: 100 },
    { stocks: "4", timeMinutes: 8.5 },
  ],
  recorder: [null, 1, { port: 0 }, { port: 4 }, { port: 5 }, { port: "1" }, [{ port: 1 }]],
  session: [
    null,
    { startFrame: 0 },
    { startFrame: 1000 },
    { startFrame: 1001 },
    { startFrame: -1 },
    { startFrame: 60.5 },
  ],
})) {
  for (const value of values) {
    info(`${key} ${JSON.stringify(value)}`, { ...INFO, [key]: value });
  }
}
const HASH = "0123456789abcdef0123456789abcdef";
for (const build of [
  null,
  "x",
  { sim: 0 },
  { sim: 4294967295 },
  { sim: 4294967296 },
  { sim: -1 },
  { sim: 1.5 },
  { game: "RSBE01234", dolphin: "d".repeat(70) },
  { game: 5, dolphin: null },
  ...[
    "v3.2.1",
    "v3.2",
    "3.2.1",
    "v3.2.1b",
    "v3.2.1beta12345",
    "v3.2.1beta123456",
    "v1234.1",
    "v123.123.123",
    "v3.2.1.",
    "V3.2.1",
    "v3.2.1-rc",
    "v3..1",
    "v3.2b",
    "v3.2.B",
    "v3.2.1 ",
    "v٣.2.1",
    "v3.2.1b2c3",
    "",
  ].map((pplus) => ({ pplus, dolphin: "v0.1.80" })),
  ...[
    "v0.1.89",
    "v0.1.90",
    "v0.1.0",
    "v0.1.089",
    "v0.1.123456",
    "v0.1.1234567",
    "v0.1.",
    "v0.1.9a",
    "v0.2.89",
    "0.1.89",
    "v0.1.89 ",
    "abcdef0",
    "v0.1.٨٩",
  ].map((dolphin) => ({ dolphin })),
  { pplus: 3, dolphin: "v0.1.5" },
  ...[
    `Project+:${HASH}`,
    `Project+:${HASH.toUpperCase()}`,
    `Project+:${HASH.slice(1)}`,
    `Project+:${HASH}0`,
    `:${HASH}`,
    `Pro ject:${HASH}`,
    `Pro\u00a0ject:${HASH}`,
    `Pro\ufeffject:${HASH}`,
    `Pro\u0085ject:${HASH}`,
    `Pro\u0001ject:${HASH}`,
    `Pro:ject:${HASH}`,
    `${"a".repeat(48)}:${HASH}`,
    `${"a".repeat(49)}:${HASH}`,
    `${"😀".repeat(24)}:${HASH}`,
    `${"😀".repeat(25)}:${HASH}`,
    `${"é".repeat(48)}:${HASH}`,
    `Project+:${HASH}\n`,
    `Project+:${HASH.slice(0, 31)}g`,
    HASH,
    "",
  ].map((gameBuild) => ({ gameBuild, dolphin: "x" })),
  { gameBuild: 5 },
]) {
  info(`build ${JSON.stringify(build).slice(0, 70)}`, { ...INFO, build });
}

// ---- ENDG ----
for (const winnerPort of [1, 2, 4, 0, 5, "draw", "Draw", null, 1.5, "1", true]) {
  endg(`winnerPort ${JSON.stringify(winnerPort)}`, { ...ENDG, winnerPort });
}
for (const players of [
  null,
  "x",
  [],
  [null, 5, { port: 0 }, { port: 5 }, { port: 2 }],
  [{ port: 1 }, { port: 1 }, { port: 1 }, { port: 1 }, { port: 2 }],
  [
    { port: 1, stocks: -1000, damage: -0, place: 1, isWinner: 1 },
    { port: 2, stocks: 1000, damage: 999.25, place: 4, isWinner: "true" },
  ],
  [
    { port: 1, stocks: -1001, damage: "5", place: 0 },
    { port: 2, stocks: 1001, damage: null, place: 5 },
    { port: 3, stocks: 1.5, damage: 0.1, place: 2.5 },
  ],
]) {
  endg(`players ${JSON.stringify(players).slice(0, 60)}`, { ...ENDG, players });
}
add("endg damage minus zero", replay({ endg: '{"players":[{"port":1,"damage":-0},{"port":2,"damage":-0.0e5}]}' }));
add(
  "endg damage too large",
  replay({
    endg: '{"players":[{"port":1,"damage":1e400},{"port":2,"damage":-1e400},{"port":3,"damage":1e308},{"port":4,"damage":5e-324}]}',
  }),
);
for (const frames of [
  { firstFrame: -1, lastFrame: -1, finalFrame: -1 },
  { firstFrame: -2, lastFrame: -2, finalFrame: -2 },
  { firstFrame: 1000000, lastFrame: 1000000, finalFrame: 1000000 },
  { firstFrame: 1000001, lastFrame: 1000001, finalFrame: 1000001 },
  { firstFrame: 0.5, lastFrame: "9", finalFrame: null },
  { lastFrame: 0 },
  {},
]) {
  endg(`frames ${JSON.stringify(frames)}`, { ...frames, endMethod: "game", winnerPort: 2 });
}
for (const endMethod of ["", "quit", "x".repeat(17), 5, null, "de\u0000sync"]) {
  endg(`endMethod ${JSON.stringify(endMethod)}`, { ...ENDG, endMethod });
}
add("endg an array", replay({ endg: "[]" }));
add("endg not JSON", replay({ endg: "{" }));
add("endg nothing", replay({ endg: "" }));
add("endg deflated", replay({ endgChunk: chunk("ENDG", JSON.stringify(ENDG), true) }));
add("endg of another type", replay({ endgChunk: chunk("EVNT", JSON.stringify(ENDG)) }));
add("endg flags 4", replay({ endgChunk: chunkOf("ENDG", 4, Buffer.from("{}"), 2) }));
add("endg bad crc", replay({ endgChunk: chunkOf("ENDG", 0, Buffer.from("{}"), 2, 1) }));
{
  const big = JSON.stringify({ ...ENDG, pad: "x".repeat(16 * 1024) }).slice(0, 16 * 1024 - 2) + '"}';
  add(`endg of ${big.length} bytes`, replay({ endg: big }));
  add(`endg of ${big.length + 1} bytes`, replay({ endg: `${big} ` }));
}
add("bytes between the result and the trailer", replay({ gap: Buffer.alloc(4) }));
add("the trailer points at INFO", replay({ endgOffset: () => 32 }));
add("the trailer points one before", replay({ endgOffset: (n) => n - 1 }));
add("the trailer points one after", replay({ endgOffset: (n) => n + 1 }));
add("the trailer points at itself", replay({ endgOffset: (n) => n + 20 + JSON.stringify(ENDG).length }));
add("the trailer points past the file", replay({ endgOffset: () => 0xfffffff0 }));
add("the trailer points at 0", replay({ endgOffset: () => 0 }));
// Teams: every player on the winner's team won.
for (const [name, teams, winnerPort] of [
  ["2v2, port 3 wins", [0, 1, 0, 1], 3],
  ["2v2, port 2 wins", [0, 1, 0, 1], 2],
  ["teams without team ids", [null, null, null, null], 2],
  ["the winner has no team", [0, null, 0, 1], 2],
  ["the winner is not a player", [0, 1, undefined, 1], 3],
  ["three teams", [0, 1, 2, 2], 4],
] as const) {
  for (const isTeams of [true, false]) {
    const players = teams
      .map((teamId, i) => (teamId === undefined ? null : { port: i + 1, uid: `u${i}`, characterId: i, teamId }))
      .filter(Boolean);
    add(
      `${name}${isTeams ? "" : " (not a teams game)"}`,
      replay({ info: JSON.stringify({ ...INFO, isTeams, players }), endg: JSON.stringify({ ...ENDG, winnerPort }) }),
    );
  }
}
add("the result without a last frame", replay({ endg: JSON.stringify({ ...ENDG, lastFrame: -1 }) }));
add(
  "no minutes, no stocks, no sim, no match id",
  replay({ info: JSON.stringify({ ...INFO, rules: {}, build: {}, matchId: "", stageId: null, startTime: null }) }),
);
add("zero minutes", replay({ info: JSON.stringify({ ...INFO, rules: { timeMinutes: 0, stocks: 3 } }) }));

// ---- any INFO and ENDG from a fixed seed ----
{
  const r = rng(20261213);
  const anything = () =>
    r.pick<unknown>([
      null,
      true,
      false,
      0,
      1,
      2,
      3,
      4,
      5,
      -1,
      0.5,
      120,
      255,
      256,
      65535,
      65536,
      1e9,
      4294967295,
      4294967296,
      "",
      "x",
      "ranked",
      "draw",
      "1",
      [],
      {},
      [1],
      { port: 1 },
      "2026-10-12T18:03:12.345Z",
      "😀é\u202e\u0007z",
    ]);
  const maybe = <T>(value: () => T) => (r.chance(0.6) ? value() : anything());
  const player = () =>
    maybe(() => ({
      port: maybe(() => 1 + r.int(4)),
      uid: maybe(() => `u${r.int(1000)}`),
      displayName: maybe(() => r.pick(["Alice", "Bob", "", "😀".repeat(r.int(40)), "x".repeat(r.int(40))])),
      connectCode: maybe(() => r.pick(["ALIC#1", "BOB#22", "", "LONGCODE#1234567890"])),
      characterId: maybe(() => r.int(300) - 10),
      costume: maybe(() => r.int(300) - 10),
      teamId: maybe(() => r.pick([null, 0, 1, 2, 3])),
    }));
  for (let i = 0; i < 200; i++) {
    const anInfo = {
      startTime: maybe(() =>
        r.pick(["2026-10-12T18:03:12.345Z", "2026-11-01", "soon", "2026-10-12T18:03:12", "Oct 12 2026"]),
      ),
      mode: maybe(() => r.pick(["ranked", "unranked", "direct", "teams", "room", "twos"])),
      matchId: maybe(() => `m-${r.int(1e6)}`),
      gameIndex: maybe(() => r.int(300) - 20),
      isTeams: maybe(() => r.chance(0.5)),
      stageId: maybe(() => r.int(70000) - 100),
      players: maybe(() => Array.from({ length: r.int(6) }, player)),
      rules: maybe(() => ({ stocks: maybe(() => r.int(110) - 5), timeMinutes: maybe(() => r.int(110) - 5) })),
      recorder: maybe(() => ({ port: maybe(() => r.int(6)) })),
      build: maybe(() => ({
        dolphin: maybe(() => r.pick(["v0.1.50", "v0.1.200", "abc1234", "v0.1.89"])),
        sim: maybe(() => r.int(10)),
        game: maybe(() => r.pick(["RSBE01", "RSBJ01", "toolongname"])),
        pplus: maybe(() => r.pick(["v3.2.0", "v3.2.1", "v3.3", "v10.0.0a", "nope"])),
        gameBuild: maybe(() => r.pick([`Project+:${HASH}`, `Cobalt:${HASH}`, "Project+", `P M:${HASH}`])),
      })),
      session: maybe(() => ({ startFrame: maybe(() => r.int(1100) - 50) })),
    };
    const anEnd = maybe(() => ({
      endMethod: maybe(() => r.pick(["game", "quit", "desync", "disconnect", "time"])),
      firstFrame: maybe(() => r.int(100) - 5),
      lastFrame: maybe(() => r.int(1100000) - 5),
      finalFrame: maybe(() => r.int(30000) - 5),
      winnerPort: maybe(() => r.pick([1, 2, 3, 4, "draw", null])),
      players: maybe(() =>
        Array.from({ length: r.int(6) }, () =>
          maybe(() => ({
            port: maybe(() => 1 + r.int(4)),
            stocks: maybe(() => r.int(8) - 1),
            damage: maybe(() => Math.round(r.next() * 30000) / 100),
            place: maybe(() => r.int(6)),
            isWinner: maybe(() => r.chance(0.5)),
          })),
        ),
      ),
    }));
    add(`seeded ${i}`, replay({ info: JSON.stringify(anInfo), endg: r.chance(0.2) ? false : JSON.stringify(anEnd) }));
  }
}

// ---- the head and the tail given apart ----
const windows: { name: string; head: string; tail: string; size: number; output: unknown }[] = [];
{
  const whole = replay();
  const window = (name: string, head: Buffer, tail: Buffer, size: number) =>
    windows.push({
      name,
      head: head.toString("base64"),
      tail: tail.toString("base64"),
      size,
      output: answer(() => {
        const h = parseReplayHeader(head, tail, size);
        return { header: h, slippi: toSlippiShapes(h) };
      }),
    });
  const endgLength = 20 + JSON.stringify(ENDG).length;
  window("the whole file twice", whole, whole, whole.length);
  window("a tail of the trailer alone", whole, whole.subarray(whole.length - 16), whole.length);
  window("a tail of 15 bytes", whole, whole.subarray(whole.length - 15), whole.length);
  window("a tail of the result and the trailer", whole, whole.subarray(whole.length - 16 - endgLength), whole.length);
  window("a tail one byte short of the result", whole, whole.subarray(whole.length - 15 - endgLength), whole.length);
  window("a tail one byte more than the result", whole, whole.subarray(whole.length - 17 - endgLength), whole.length);
  window("no tail", whole, Buffer.alloc(0), whole.length);
  window("a head of the header alone", whole.subarray(0, 32), whole, whole.length);
  window("a head of 31 bytes", whole.subarray(0, 31), whole, whole.length);
  window("a head cut in INFO", whole.subarray(0, 100), whole, whole.length);
  window("a size too large", whole, whole, 64 * 1024 * 1024 + 1);
  window("a size at the limit", whole, whole, 64 * 1024 * 1024);
  window("a size of 47", whole, whole, 47);
  window("a size of 48", whole, whole, 48);
  window("a size smaller than the file", whole, whole, whole.length - 1);
  window("a size larger than the file", whole, whole, whole.length + 1);
  window("a size of 0", whole, whole, 0);
  window("too large and not a replay", Buffer.from("x"), Buffer.from("x"), 1e12);
}

// ---- files ----
type Part = string | [number, number];
async function main() {
  const dir = mkdtempSync(path.join(os.tmpdir(), "ppo-brep-golden-"));
  const files: { name: string; parts: Part[]; output: unknown; info: unknown }[] = [];
  const file = async (name: string, pieces: (Buffer | [number, number])[]) => {
    const bytes = Buffer.concat(pieces.map((p) => (Buffer.isBuffer(p) ? p : Buffer.alloc(p[1], p[0]))));
    writeFileSync(path.join(dir, "case.brep"), bytes);
    const fileInfo = (await readReplayFileInfo(dir, "case.brep")) as Record<string, unknown>;
    if (typeof fileInfo.birthTime !== "string") {
      throw new Error("no birthTime");
    }
    fileInfo.birthTime = "-";
    files.push({
      name,
      parts: pieces.map((p) => (Buffer.isBuffer(p) ? p.toString("base64") : p)),
      output: await answerAsync(async () => {
        const h = await readReplayHeader(path.join(dir, "case.brep"));
        return { header: h, slippi: toSlippiShapes(h) };
      }),
      info: encode(fileInfo),
    });
  };
  try {
    await file("whole", [replay()]);
    await file("no result", [replay({ endg: false })]);
    await file("empty", []);
    await file("zeros", [[0, 42]]);
    await file("the header alone", [header()]);
    await file("a newer format", [replay({ head: header(0xab, 3) })]);
    // A long game: the result is past the first 64 KiB, the metadata before the last 16 KiB.
    const start = Buffer.concat([header(), chunk("INFO", JSON.stringify(INFO)), chunk("SETP", "{}")]);
    for (const filler of [1000, 16 * 1024, 65536, 300000]) {
      const offset = start.length + filler;
      await file(`${filler} bytes of frames`, [
        start,
        [7, filler],
        chunk("ENDG", JSON.stringify(ENDG)),
        trailer(offset),
      ]);
      await file(`${filler} bytes of frames, a wrong offset`, [
        start,
        [7, filler],
        chunk("ENDG", JSON.stringify(ENDG)),
        trailer(offset - 1),
      ]);
    }
    // The largest result: its chunk and the trailer are exactly the tail that is read.
    const largest = `${JSON.stringify({ ...ENDG, pad: "x".repeat(16 * 1024) }).slice(0, 16 * 1024 - 2)}"}`;
    await file("the largest result", [start, [7, 100000], chunk("ENDG", largest), trailer(start.length + 100000)]);
    await file("a result one byte too large", [
      start,
      [7, 100000],
      chunk("ENDG", `${largest} `),
      trailer(start.length + 100000),
    ]);
    // The largest metadata: the head that is read ends with it.
    const json = Buffer.from(JSON.stringify(INFO));
    const largestInfo = Buffer.from(JSON.stringify({ ...INFO, pad: "x".repeat(64 * 1024 - json.length - 9) }));
    await file("the largest metadata", [
      header(),
      chunk("INFO", largestInfo),
      [7, 50000],
      chunk("ENDG", JSON.stringify(ENDG)),
      trailer(32 + 20 + largestInfo.length + 50000),
    ]);
    await file("the largest metadata after a longer header", [
      header(0xab, 1, 64),
      chunk("INFO", largestInfo),
      [7, 50000],
    ]);

    const missing = {
      info: encode(await readReplayFileInfo(dir, "none.brep")),
      error: await readReplayHeader(path.join(dir, "none.brep")).then(
        () => "",
        (err: Error) => err.message.replace(path.join(dir, "none.brep"), "<path>"),
      ),
    };

    write({
      names: [
        "2026-10-12 1403 Ranked G2 - Alice (Fox) vs Bob (Marth).brep",
        "a.BREP",
        "a.Brep",
        "Game_20231030T2041.slp",
        "old.rep",
        ".brep",
        "a.brep.txt",
        "a.brep/",
        "a.brep\\",
        "folder.brep/b.txt",
        "C:\\r\\a.brep",
        "a..brep",
        "..brep",
        "a.brep ",
        "a.BREP\u0130",
        "brep",
        "",
        "é.brep",
      ].map((input) => ({ input, output: isReplayFileName(input) })),
      crc32: [Buffer.alloc(0), Buffer.from("123456789"), Buffer.alloc(1000, 0xff), replay()].map((b) => ({
        input: b.toString("base64"),
        output: crc32(b),
      })),
      parse: parseCases,
      windows,
      files,
      missing,
    });
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

void main();
