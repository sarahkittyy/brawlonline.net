/**
 * What src/spectate picks: pickAutoPlay and startPlace on lists of live games, whole and damaged (with the error the
 * TypeScript throws), for crates/spectate (tests/golden.rs):
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/spectate/tests/golden/pick.golden.ts > src-tauri/crates/spectate/tests/golden/pick.json
 */
import { pickAutoPlay, startPlace } from "../../../../../src/spectate/spectate_client";
import { liveGameOf } from "../../../../../src/spectate/types";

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
const random = rng(77001);
const ME = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";

function entry(
  id: unknown,
  startedAt: unknown,
  patch: Record<string, unknown> = {},
  game: Record<string, unknown> = {},
) {
  return {
    id,
    mode: "direct",
    room: null,
    isTeams: false,
    startedAt,
    spectators: 0,
    game: { number: 1, place: 1, startedAt, stageId: 3, state: "playing", ...game },
    players: [
      { uid: "p1", displayName: "ann", connectCode: "ANN#1", characterId: 2, costume: 0, teamId: null, wins: 0 },
      { uid: "p2", displayName: "bob", connectCode: "BOB#2", characterId: 9, costume: 0, teamId: null, wins: 0 },
    ],
    ...patch,
  };
}

const said = (run: () => unknown) => {
  try {
    const v = run();
    return { result: v === undefined ? "undefined" : JSON.stringify(v), error: null };
  } catch (err) {
    return { result: null, error: `${(err as Error).name}: ${(err as Error).message}` };
  }
};

// ---------------------------------------------------------------- startPlace
const games: unknown[] = [
  { place: 1, state: "playing" },
  { place: 2, state: "between" },
  { place: 3, state: "over" },
  { state: "playing" },
  { state: "between" },
  { place: null, state: "between" },
  { place: 0, state: "playing" },
  { place: 0, state: "between" },
  { place: -1, state: "between" },
  { place: -0, state: "between" },
  { place: 1.5, state: "between" },
  { place: 1.5, state: "playing" },
  { place: 1e21, state: "between" },
  { place: 9007199254740991, state: "between" },
  { place: "2", state: "between" },
  { place: "2", state: "playing" },
  { place: "", state: "between" },
  { place: true, state: "between" },
  { place: true, state: "playing" },
  { place: false, state: "between" },
  { place: [2], state: "between" },
  { place: [], state: "between" },
  { place: [1, null, 2], state: "between" },
  { place: {}, state: "between" },
  { place: { a: 1 }, state: "playing" },
  { place: 2 },
  { place: 2, state: "Between" },
  { place: 2, state: null },
  { place: 2, state: 5 },
  {},
  null,
  "between",
  5,
  [],
  true,
];
const starts = [
  ...games.map((game) => ({ entry: { id: "x", game } as unknown })),
  { entry: { id: "x" } },
  { entry: {} },
  { entry: [] },
  { entry: "text" },
  { entry: 5 },
  { entry: null },
].map(({ entry: e }) => ({ entry: e, ...said(() => startPlace(e as never)) }));

// ---------------------------------------------------------------- pickAutoPlay
type Case = { name: string; list: unknown; skip: string | null; uid: string; games?: unknown[] };
const cases: Case[] = [];
const times = [
  "2026-10-14T01:00:00Z",
  "2026-10-14T01:05:00Z",
  "2026-10-14T01:05:00.000Z",
  "2026-10-14T03:05:00+02:00",
  "2026-10-14T01:09:00.123456Z",
  "2026-10-14",
  "2026-10-13T23:59:59Z",
  "2027-01-01T00:00:00Z",
];
// (Not a number such as 5: V8 reads "5" as a month of 2001 in the local time zone, one of its older formats.)
const badTimes: unknown[] = ["yesterday", "", null, undefined, {}, []];
const ids = "abcdefghijklmnopqrstuvwxyz".split("").map((c) => c.repeat(12));
const states = ["playing", "between", "over"];
for (let i = 0; i < 120; i++) {
  const n = i < 10 ? i % 4 : 1 + ((random() * (i < 100 ? 9 : 40)) | 0);
  const withBad = i >= 60;
  const list: unknown[] = [];
  for (let k = 0; k < n; k++) {
    const startedAt =
      withBad && random() < 0.3 ? badTimes[(random() * badTimes.length) | 0] : times[(random() * times.length) | 0];
    const state = states[random() < 0.6 ? 0 : (random() * 3) | 0];
    const patch: Record<string, unknown> = {};
    const r = random();
    if (r < 0.15) {
      patch.build = "rex-0.5";
    } else if (r < 0.25) {
      patch.build = "cobalt-1.34";
    } else if (r < 0.3) {
      patch.build = "";
    }
    if (random() < 0.12) {
      patch.players = [{ uid: ME, displayName: "me" }, { uid: "p9" }];
    }
    list.push(entry(ids[k % ids.length], startedAt, patch, { state }));
  }
  const filter = [undefined, [], ["pplus"], ["rex-0.5"], ["rex-0.5", "pplus"], ["cobalt-1.34"]][i % 6];
  cases.push({
    name: `list ${i}`,
    list: { games: list },
    skip: random() < 0.5 ? null : ids[(random() * Math.max(1, n)) | 0],
    uid: ME,
    games: filter,
  });
}
const good = entry(ids[0], times[0]);
const damaged: [string, unknown][] = [
  ["no list", null],
  ["a list that is a text", "games"],
  ["a list that is a number", 5],
  ["a list that is a list", [good]],
  ["nothing in it", {}],
  ["games: null", { games: null }],
  ["games: a text", { games: "abc" }],
  ["games: a number", { games: 5 }],
  ["games: an object", { games: { 0: good } }],
  ["games: true", { games: true }],
  ["a game that is null", { games: [good, null] }],
  ["a game that is a text", { games: ["x", good] }],
  ["a game that is a number", { games: [5] }],
  ["a game that is a list", { games: [[good]] }],
  ["a game with no game", { games: [{ id: "x", players: [] }] }],
  ["a game whose game is null", { games: [{ id: "x", game: null, players: [] }] }],
  ["a game whose game is a text", { games: [{ id: "x", game: "over", players: [] }] }],
  ["a game with no players", { games: [{ id: "x", game: { state: "playing" } }] }],
  ["a game whose players are null", { games: [{ id: "x", game: { state: "playing" }, players: null }] }],
  ["a game whose players are a text", { games: [{ id: "x", game: { state: "playing" }, players: "p1" }] }],
  ["a game whose players are an object", { games: [{ id: "x", game: { state: "playing" }, players: {} }] }],
  ["a player that is null", { games: [{ id: "x", game: { state: "playing" }, players: [null] }] }],
  ["a player that is a text", { games: [{ id: "x", game: { state: "playing" }, players: [ME, 5, []] }] }],
  ["an ended game with no players", { games: [{ id: "x", game: { state: "over" } }] }],
  ["the skipped game is null inside", { games: [{ id: ids[1], game: null }] }],
  ["an id that is null", { games: [entry(null, times[0])] }],
  ["an id that is a number", { games: [entry(5, times[0])] }],
  ["no id", { games: [{ game: { state: "playing" }, players: [] }] }],
  ["a build that is a number", { games: [entry(ids[0], times[0], { build: 5 }), entry(ids[2], times[1])] }],
  ["a build that is true", { games: [entry(ids[0], times[0], { build: true })] }],
  ["a build that is an object", { games: [entry(ids[0], times[0], { build: {} })] }],
  ["a build that is zero", { games: [entry(ids[0], times[0], { build: 0 })] }],
  ["times that are numbers", { games: [entry(ids[0], 2026), entry(ids[2], 2027), entry(ids[3], "2026")] }],
];
for (const [name, list] of damaged) {
  for (const skip of [null, ids[1]]) {
    for (const filter of [undefined, ["pplus"], [5, true, null, "rex-0.5"]]) {
      cases.push({
        name: `${name}, skipping ${skip}, of ${JSON.stringify(filter)}`,
        list,
        skip,
        uid: ME,
        games: filter,
      });
    }
  }
}

const picks = cases.map((c) => ({
  name: c.name,
  list: c.list === undefined ? null : c.list,
  skip: c.skip,
  uid: c.uid,
  games: c.games ?? null,
  ...said(() => pickAutoPlay(c.list as never, c.skip, c.uid, c.games as never)),
}));

const of = [good, entry("x", "t", { build: "rex-0.5" }), entry("x", "t", { build: "" }), entry("x", "t", { build: 0 })];
const out = {
  starts,
  picks,
  liveGameOf: of.map((e) => ({ entry: e, game: liveGameOf(e as never) })),
};
process.stdout.write(`${JSON.stringify(out)}\n`);
