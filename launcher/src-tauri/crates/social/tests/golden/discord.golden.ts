/**
 * src/social/discord's answers, for crates/social (tests/discord.rs): the activity as Discord gets it, frames, the
 * places the Discord app listens at, and game-status.json's game as the page gets it.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/social/tests/golden/discord.golden.ts > src-tauri/crates/social/tests/golden/discord.json
 */
import { decodeFrames, encodeFrame, ipcPaths, wireActivity } from "../../../../../src/social/discord/discord_rpc";
import type { DiscordActivity } from "../../../../../src/social/discord/types";

// setup.ts imports Electron's `app`, which this run (Electron as Node) does not have: `readStatusGame` is taken from
// it with `electron` stubbed, as the main process (utils/ipc.ts asks which process it is in).
// eslint-disable-next-line @typescript-eslint/no-var-requires
const Module = require("module") as { _load: (request: string, ...rest: unknown[]) => unknown };
const load = Module._load;
(process as unknown as { type: string }).type = "browser";
Module._load = (request: string, ...rest: unknown[]) =>
  request === "electron"
    ? { app: { on: () => undefined, getPath: () => "" }, ipcMain: { handle: () => undefined } }
    : load(request, ...rest);
// eslint-disable-next-line @typescript-eslint/no-var-requires
const { readStatusGame } = require("../../../../../src/social/discord/setup") as {
  readStatusGame: (raw: unknown) => unknown;
};

const IMG = "https://brawlonline.net/assets/icon-512.png";
const activities: (Partial<DiscordActivity> & Record<string, unknown>)[] = [
  { largeImage: IMG },
  { details: "In the launcher", largeImage: IMG },
  {
    details: "Ranked · vs Peachy",
    state: "x",
    largeImage: IMG,
    largeText: "B".repeat(200),
    startedAt: 1_700_000_000_500,
  },
  { details: "  padded  ", state: "　ab﻿", largeImage: IMG, largeText: "ab", smallImage: IMG, smallText: "a" },
  { details: "a", state: "", largeImage: IMG, largeText: " ", smallImage: "", smallText: "never shown" },
  {
    details: "\u{1f600}".repeat(128),
    state: "\u{1f600}".repeat(129),
    largeImage: IMG,
    smallImage: "x",
    smallText: "é".repeat(500),
  },
  { details: "\u{1f600}", state: "\u{1f600}\u{1f600}", largeImage: IMG },
  {
    details: null,
    state: null,
    largeImage: IMG,
    largeText: null,
    smallImage: null,
    startedAt: null,
    party: null,
    buttons: null,
  },
  { largeImage: IMG, startedAt: 0 },
  { largeImage: IMG, startedAt: -1500 },
  { largeImage: IMG, startedAt: 1_700_000_000_999.9 },
  { largeImage: IMG, startedAt: 1e21 },
  { largeImage: IMG, party: { size: 3, max: 4 } },
  { largeImage: IMG, party: { size: 4, max: 4 } },
  { largeImage: IMG, party: { size: 5, max: 4 } },
  { largeImage: IMG, party: { size: 0, max: 4 } },
  { largeImage: IMG, party: { size: 1.5, max: 2.5 } },
  {
    largeImage: IMG,
    buttons: [
      { label: "Join their room", url: "https://brawlonline.net/?join=KFQB" },
      { label: "Bad", url: "brawlonline://room/join?code=KFQB" },
      { label: "x", url: "https://brawlonline.net/" },
      { label: "L".repeat(40), url: "https://brawlonline.net/long" },
      { label: "Third", url: "https://brawlonline.net/third" },
    ],
  },
  {
    largeImage: IMG,
    buttons: [
      { label: "Too long", url: `https://brawlonline.net/${"a".repeat(512)}` },
      { label: "Just fits", url: `https://brawlonline.net/${"a".repeat(488)}` },
      { label: "Upper", url: "HTTPS://brawlonline.net/" },
      { label: "Emoji", url: `https://brawlonline.net/${"\u{1f600}".repeat(245)}` },
    ],
  },
  { largeImage: IMG, buttons: [] },
  { largeImage: 'quote " and \\ and \u0007 and é', details: 'quote " and \\ and \u0007' },
  {
    details: "Unranked · vs Fox",
    state: "Game 2 · 1 - 0",
    startedAt: 1_765_000_000_000,
    largeImage: "https://brawlonline.net/assets/stages/1.png",
    largeText: "Final Destination",
    smallImage: "https://brawlonline.net/assets/characters/fox.png",
    smallText: "Fox",
    party: { size: 2, max: 2 },
    buttons: [{ label: "Watch", url: "https://brawlonline.net/watch/0123456789ab" }],
  },
];

const payloads: unknown[] = [
  { v: 1, client_id: "1574665391597162608" },
  { cmd: "SET_ACTIVITY", nonce: "1", args: { pid: 42 } },
  { x: "é \u{1f600}", n: [1, 1.5, -0, 1e21, 1e-7, 123456789012345680000] },
  null,
  "text",
  [],
];

const frame = (op: number, body: string | Buffer) => {
  const b = Buffer.from(body);
  const head = Buffer.alloc(8);
  head.writeUInt32LE(op, 0);
  head.writeUInt32LE(b.length, 4);
  return Buffer.concat([head, b]);
};
const buffers: Buffer[] = [
  Buffer.alloc(0),
  Buffer.from([1, 0, 0]),
  frame(1, '{"cmd":"DISPATCH","evt":"READY","data":{"v":1}}'),
  Buffer.concat([frame(3, '{"x":"é"}'), frame(1, "{not json"), frame(2, ""), frame(4, Buffer.from([0xff, 0xfe]))]),
  Buffer.concat([frame(1, '{"a":1}'), frame(1, '{"b":2}').subarray(0, 10)]),
  Buffer.concat([frame(1, '{"a":1.0,"b":1e3}'), Buffer.from([9, 0, 0, 0])]),
  frame(0xffffffff, "[]"),
  Buffer.concat([frame(1, "1"), Buffer.from([1, 0, 0, 0, 1, 0, 16, 0])]),
  Buffer.from([1, 0, 0, 0, 0, 0, 16, 0, 1, 2, 3]),
  Buffer.from([1, 0, 0, 0, 0xff, 0xff, 0xff, 0xff]),
];

const envs: Record<string, string>[] = [
  {},
  { XDG_RUNTIME_DIR: "/run/user/1000" },
  { XDG_RUNTIME_DIR: "/run/user/1000", TMPDIR: "/var/tmp/", TMP: "/run/user/1000", TEMP: "" },
  { TMPDIR: "/tmp", TMP: "/tmp/../tmp2//x/./", TEMP: "relative/dir" },
  { XDG_RUNTIME_DIR: "../up/../../two", TMPDIR: "/", TMP: ".", TEMP: "/a/b/../../.." },
];

const player = { port: 1, uid: "u", displayName: "Peachy", connectCode: "PE#1", characterId: 12, teamId: 0 };
const games: unknown[] = [
  undefined,
  null,
  5,
  "game",
  [],
  {},
  { players: "none" },
  { players: [] },
  {
    mode: "ranked",
    gameIndex: 2,
    stageId: 1,
    isTeams: true,
    startTime: "2026-12-02T20:00:00Z",
    players: [player, { ...player, port: 2, teamId: null }],
    recorder: { port: 2 },
    extra: 1,
  },
  {
    mode: 5,
    gameIndex: "2",
    stageId: null,
    isTeams: 1,
    startTime: 7,
    players: [{}, 5, "p", [], { port: "1", teamId: "0", characterId: 1.5 }],
    recorder: 5,
  },
  { players: [{ port: 1e21, characterId: -0, teamId: 1e-7 }], recorder: null },
  { players: [player, null] },
];

const hex = (b: Buffer) => b.toString("hex");
const out = {
  activities: activities.map((activity) => ({
    activity,
    wire: JSON.stringify(wireActivity(activity as DiscordActivity)),
  })),
  encoded: payloads.flatMap((payload, i) => [{ op: i, payload, frame: hex(encodeFrame(i, payload)) }]),
  decoded: buffers.map((b) => {
    try {
      const { frames, rest } = decodeFrames(b);
      return { buffer: hex(b), frames: JSON.stringify(frames), rest: rest.length };
    } catch (err) {
      return { buffer: hex(b), error: (err as Error).message };
    }
  }),
  paths: [
    { platform: "win32", env: {}, paths: ipcPaths("win32", {}) },
    ...(["linux", "darwin"] as const).flatMap((platform) =>
      envs.map((env) => ({ platform, env, paths: ipcPaths(platform, env) })),
    ),
  ],
  games: games.map((game) => {
    try {
      return { game: game === undefined ? { $ppo: "undefined" } : game, read: JSON.stringify(readStatusGame(game)) };
    } catch (err) {
      return { game, error: `${(err as Error).name}: ${(err as Error).message}` };
    }
  }),
};
process.stdout.write(`${JSON.stringify(out, null, 1)}\n`);
