/* eslint-disable no-console, no-bitwise */
/**
 * Golden answers of the replay stats (stats/brawl_stats.ts with slippi-js's generateOverallStats)
 * over replays made here from a seed (_games.ts): games of two fighters who hit each other, are
 * KO'd, wavedash, dash dance, roll, land aerials and use named moves and specials; with and without
 * the hit record and the L-cancel counters; teams; games of 1, 3 and 4 fighters; values no game
 * writes; and files read from disk.
 *
 *   node src-tauri/tools/golden/run.js src-tauri/crates/replays/tests/golden/stats.golden.ts \
 *     > src-tauri/crates/replays/tests/golden/stats.json
 */
import { decodeTimeline } from "@replays/highlights/replay_frames";
import { computeStats, readStats } from "@replays/stats/brawl_stats";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import os from "os";
import path from "path";

import { file, info, layout, parts, simulate } from "./_games";
import { answer, answerAsync, chunk, header, rng, trailer, write } from "./_lib";

const cases: { name: string; complete: boolean; bytes: string; output: unknown }[] = [];
const add = (name: string, bytes: Buffer, complete: boolean) => {
  cases.push({
    name,
    complete,
    bytes: bytes.toString("base64"),
    output: answer(() => computeStats(decodeTimeline(bytes), complete)),
  });
};

for (let i = 0; i < 44; i++) {
  const r = rng(3000 + i);
  // Singles mostly: the stats are for two fighters.
  const n = i % 11 === 10 ? r.pick([1, 3, 4]) : 2;
  const mask = n === 2 ? r.pick([0x3, 0x3, 0x5, 0xa, 0xc]) : n === 1 ? 0x2 : n === 3 ? 0xd : 0xf;
  const zelda = i % 6 === 5;
  const g = simulate(r, n, 150 + r.int(500), {
    wild: i % 9 === 8 ? 2 : 1,
    kinds: zelda ? Array.from({ length: n }, () => r.pick([0x0d, 0x0e])) : undefined,
    scripts: true,
  });
  const without = r.pick([[], [], [], ["lCancel"], ["stop"], ["collisionHit"], ["lCancel", "stop", "collisionHit"]]);
  const l = layout(r, { without, shuffle: r.chance(0.5) });
  const list = parts(g, {
    layout: l,
    info: info(r, mask),
    fighterPorts: mask,
    firstFrame: r.pick([0, 0, 120, 0xfffffe00]),
  });
  add(`game ${i}`, file(list), i % 2 === 0);
}
{
  // A quiet game: few openings, ratios without a total.
  const r = rng(88);
  const l = layout(r);
  add(
    "quiet game",
    file(parts(simulate(r, 2, 400, { wild: 0, still: true }), { layout: l, info: info(r, 0x3) })),
    true,
  );
  add("one frame", file(parts(simulate(r, 2, 1), { layout: l, info: info(r, 0x3) })), false);
  add("two frames", file(parts(simulate(r, 2, 2, { scripts: true }), { layout: l, info: info(r, 0x3) })), false);
  // Teams of two fighters: on one team, on two, and without teams.
  const g = simulate(r, 2, 500, { scripts: true });
  const players = (a: number | null, b: number | null) => [
    { port: 1, displayName: "A", teamId: a },
    { port: 2, displayName: "B", teamId: b },
  ];
  for (const [name, isTeams, a, b] of [
    ["teams, one team", true, 1, 1],
    ["teams, two teams", true, 0, 1],
    ["teams, no team ids", true, null, null],
    ["teams, one team id", true, 1, null],
    ["no teams, one team", false, 1, 1],
  ] as const) {
    add(name, file(parts(g, { layout: l, info: { isTeams, players: players(a, b) } })), true);
  }
  // Trades: both are hit on one frame, for more, for less, for the same, and one of them is KO'd.
  for (const [name, hits] of [
    ["a trade", [[100, 12, 5, -1]]],
    [
      "trades",
      [
        [100, 12, 5, -1],
        [220, 3, 9, -1],
        [340, 7, 7, -1],
      ],
    ],
    [
      "trades with a KO",
      [
        [100, 12, 5, 0],
        [260, 3, 9, 1],
        [400, 2, 2, 0],
      ],
    ],
  ] as const) {
    const quiet = simulate(rng(89), 2, 520, { wild: 0, still: true });
    for (const [at, first, second, lost] of hits) {
      quiet.fighters.forEach((row, f) => {
        row.forEach((s, p) => {
          if (f >= at) {
            s.damage += p === 0 ? first : second;
            if (p === lost && f >= at + 10) {
              s.stocks -= 1;
              s.damage = 0;
            }
          }
          if (f >= at && f < at + 20 && !(p === lost && f >= at + 10)) {
            s.status = 0x45;
            s.blank = false;
          }
        });
      });
    }
    add(name, file(parts(quiet, { layout: l, info: info(rng(90), 0x3) })), true);
  }
  add("not a replay", Buffer.from("not a replay at all, not at all, not in the least"), true);
}

async function files() {
  const out: { name: string; bytes: string | null; output: unknown }[] = [];
  const dir = await mkdtemp(path.join(os.tmpdir(), "golden-stats-"));
  try {
    const r = rng(31);
    const list = parts(simulate(r, 2, 300, { scripts: true }), { layout: layout(r), info: info(r, 0x3) });
    const whole = (endg: string) => {
      const before = file(list);
      return Buffer.concat([before, chunk("ENDG", endg), trailer(before.length, 299)]);
    };
    const named: [string, Buffer | null][] = [
      ["a game in progress", file(list)],
      ["a whole game", whole(JSON.stringify({ endMethod: "game", firstFrame: 0, lastFrame: 299 }))],
      ["a result that is not JSON", whole("{nope")],
      ["a result without its trailer", Buffer.concat([file(list), chunk("ENDG", "{}")])],
      ["no fighter memory", Buffer.concat([header(), chunk("INFO", "{}")])],
      ["missing", null],
    ];
    for (const [name, bytes] of named) {
      const full = path.join(dir, `${out.length}.brep`);
      if (bytes) {
        await writeFile(full, bytes);
      }
      // (The file's path, which is another at each run, is written as <path>.)
      const told = (value: unknown) =>
        JSON.parse(JSON.stringify(value).split(JSON.stringify(full).slice(1, -1)).join("<path>"));
      out.push({
        name,
        bytes: bytes ? bytes.toString("base64") : null,
        output: told(await answerAsync(() => readStats(full))),
      });
    }
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
  return out;
}

void files().then((fileCases) => write({ cases, files: fileCases }));
