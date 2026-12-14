/* eslint-disable */
/**
 * What every repository function answers, over one seeded set of replays: the SQL kysely compiles
 * (text and parameters), the rows, their order and their types. The filters are tried one by one in
 * every shape, and in seeded random combinations.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/database/tests/golden/queries.golden.ts
 *
 * Writes here:
 *   queries.win32.json.gz, queries.posix.json.gz (680 KB of JSON each)   the folder separator is the one thing of the system's
 *     that the queries depend on (file_repository.ts inFolderTree: path.sep), so the whole run is
 *     made once with each. The posix one is made by setting path.sep to "/" for the run.
 *   filled.sqlite.gz   the win32 run's rows in a database file made by createDatabase.
 *
 * Shape: { sep, root, inserts: [{fn, args}], tables: {file, game, player: rows}, types: {table:
 * [first letter of typeof of each column, per row]}, calls: [{fn, args, sql, result | error}],
 * searches: [{folder, filters, options, sql, parameters, ids, count, pathFileIds}], pages: [walks],
 * after: {ids} }.
 */
import fs from "fs";
import path from "path";
import zlib from "zlib";

import {
  createDatabase,
  FileRepository,
  GameRepository,
  goldenDir,
  migrateToLatest,
  migrationNames,
  migrationsFolder,
  mulberry32,
  openLogged,
  PlayerRepository,
  providerOf,
  scratch,
  type Statement,
  writeGz,
} from "./support";

type Row = Record<string, unknown>;

function dataSet(sep: string) {
  const rnd = mulberry32(20261213);
  const pick = <T>(items: readonly T[]): T => items[Math.floor(rnd() * items.length)];
  const chance = (p: number) => rnd() < p;
  const int = (min: number, max: number) => min + Math.floor(rnd() * (max - min + 1));

  const root = sep === "\\" ? "C:\\replays\\Brawl Online" : "/replays/Brawl Online";
  const other = sep === "\\" ? "D:\\other" : "/other";
  const folders = [
    root,
    root,
    root,
    `${root}${sep}2026-10`,
    `${root}${sep}2026-10`,
    `${root}${sep}2026-10${sep}deeper`,
    `${root}${sep}2026-11`,
    `${root}${sep}100%_done`,
    `${root} 2`,
    `${root}0`,
    `${root}-old`,
    root.toLowerCase(),
    `${root.toLowerCase()}${sep}2026-10`,
    other,
    `${other}${sep}Élan`,
  ];
  const times = [
    "2026-10-01T10:00:00.000Z",
    "2026-10-01T10:00:00.000Z",
    "2026-10-12T18:02:55.120Z",
    "2026-10-31T23:59:59.999Z",
    "2026-11-01T00:00:00.000Z",
    "2026-11-01T10:00:00Z",
    "2026-11-02T10:00:00.000Z",
    "2026-11-15T07:30:00.000Z",
    "2026-12-07T04:00:00.000Z",
    "2025-01-01T00:00:00.000Z",
    "",
  ];
  const frames = [-123, 0, 100, 1676, 1677, 1678, 1800, 3000, 3600, 3600, 5000, 28800];
  const builds = [
    null,
    null,
    undefined,
    "",
    "Project+:0123456789abcdef0123456789abcdef",
    "Cobalt:fe22aaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    "Cobalt:00000000000000000000000000000000",
    "P+Ex:11111111111111111111111111111111",
    "rex_:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    "rex_:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
    "rexX:cccccccccccccccccccccccccccccccc",
    "cobalt:fe22aaaaaaaaaaaaaaaaaaaaaaaaaaaa",
  ];
  const sessions = [null, null, null, "mode.ranked-2026-10-12T18:02:55.120Z-1a", "mode.unranked-2026-11-01T10:00:00.000Z-2b", "room-7", ""];
  const codes = [null, "", "MANG#0", "MANG#0", "mang#0", "SARA#694", "SARA#694", "IMPY#5", "TST#67", "ZAIN#0", "PPMD#0", "100%#1", "A_B#22", "ÉLAN#3"];
  const names = [null, "", "Mango", "mango", "sarah", "sarah", "IMPOSSIBLE", "KoF_comatoast", "Zain", "100% real", "a_b", "Élan", "élan", "ÉLAN", "back\\slash", "it's"];
  const tags = [null, "", "", "C9", "EG", "GG", "aklo", "AKLO", "T_1", "50%", "é"];
  const users = [null, null, "user123", "user456", "u-É"];

  const files: Row[] = [];
  const games: Row[] = [];
  const players: Row[][] = [];
  const used = new Set<string>();
  for (let i = 0; i < 72; i++) {
    const folder = pick(folders);
    let name = i === 7 ? "tournament_finals.slp" : i === 11 ? "Game_100%.brep" : i === 13 ? "ÉCLAIR mango.brep" : `g${i}.brep`;
    if (i === 20) {
      name = "g19.brep"; // the same name in another folder, or the next free one
    }
    while (used.has(`${folder}\u0000${name}`)) {
      name = `x${name}`;
    }
    used.add(`${folder}\u0000${name}`);
    const file: Row = { folder, name };
    if (i !== 5) {
      file.size_bytes = i === 9 ? 3000000000 : i === 10 ? 0 : int(1000, 900000);
    }
    if (chance(0.7)) {
      file.birth_time = chance(0.3) ? null : pick(times);
    }
    files.push(file);

    // The file's game: sometimes with only what the tests' own inserts give.
    const game: Row = {};
    if (chance(0.9)) {
      if (chance(0.8)) {
        game.is_ranked = chance(0.3) ? 1 : 0;
      }
      game.is_teams = chance(0.2) ? 1 : 0;
      game.stage = chance(0.1) ? null : pick([1, 2, 3, 8, 28, 31, 31, 32, 33, 0]);
      game.start_time = chance(0.12) ? null : pick(times);
      game.platform = pick(["dolphin", "console", null]);
      game.console_nickname = pick(["Wii", null, ""]);
      game.mode = chance(0.08) ? null : pick([2, 2, 8, 8, 8, 15, 32, 1]);
      game.last_frame = chance(0.1) ? null : pick(frames);
      game.timer_type = pick([0, 1, null]);
      game.starting_timer_secs = pick([480, 0, null]);
      game.session_id = pick(sessions);
      if (chance(0.5)) {
        game.game_number = int(1, 5);
      }
      if (chance(0.3)) {
        game.tiebreak_number = int(0, 2);
      }
      const release = pick([null, undefined, "3.1.5", "3.2.1"]);
      if (release !== undefined) {
        game.pplus_release = release;
      }
      const build = pick(builds);
      if (build !== undefined) {
        game.game_build = build;
      }
    }
    games.push(game);

    const count = pick([0, 1, 2, 2, 2, 2, 3, 4]);
    const ports = [1, 2, 3, 4].sort(() => rnd() - 0.5).slice(0, count);
    const winner = chance(0.75) ? int(0, Math.max(0, count - 1)) : -1;
    players.push(
      ports.map((port, index) => {
        const player: Row = {
          port,
          type: pick([0, 0, 1, null]),
          character_id: chance(0.08) ? null : pick([2, 2, 9, 9, 13, 15, 18, 19, 20, 20, 22, 27, 0]),
          character_color: pick([0, 0, 1, 2, 3, null]),
          team_id: pick([0, 1, null]),
          is_winner: winner === -1 ? (chance(0.5) ? null : 0) : index === winner ? 1 : 0,
          start_stocks: pick([3, 4, null]),
          connect_code: pick(codes),
          display_name: pick(names),
          tag: pick(tags),
        };
        if (chance(0.8)) {
          player.user_id = pick(users);
        }
        return player;
      }),
    );
  }
  return { root, other, folders: [...new Set(folders)], files, games, players, times, frames, builds, sessions, codes, names, tags, users };
}

function filterLists(data: ReturnType<typeof dataSet>): any[][] {
  const fixed: any[][] = [
    [],
    // duration
    [{ type: "duration" }],
    [{ type: "duration", minFrames: 1800 }],
    [{ type: "duration", maxFrames: 1800 }],
    [{ type: "duration", minFrames: 1800, maxFrames: 3723 }],
    [{ type: "duration", minFrames: 1800.5 }],
    [{ type: "duration", minFrames: 0, maxFrames: 0 }],
    [{ type: "duration", minFrames: 1800, orWon: true }],
    [{ type: "duration", orWon: true }],
    [{ type: "duration", minFrames: 1800, orWon: false }],
    [{ type: "duration", negate: true }],
    [{ type: "duration", minFrames: 1800, negate: true }],
    [{ type: "duration", maxFrames: 3723, negate: true }],
    [{ type: "duration", minFrames: 1800, maxFrames: 3723, negate: true }],
    [{ type: "duration", minFrames: 1800, orWon: true, negate: true }],
    [{ type: "duration", minFrames: 3000000000 }],
    [{ type: "duration", minFrames: null, maxFrames: null, negate: false }],
    // player
    [{ type: "player" }],
    [{ type: "player", negate: true }],
    [{ type: "player", connectCode: "MANG#0" }],
    [{ type: "player", connectCode: "mang#0" }],
    [{ type: "player", connectCode: "" }],
    [{ type: "player", userId: "user123" }],
    [{ type: "player", displayName: "mango" }],
    [{ type: "player", displayName: "mango", displayNameExact: true }],
    [{ type: "player", displayName: "MAN" }],
    [{ type: "player", displayName: "élan" }],
    [{ type: "player", displayName: "ÉLAN", displayNameExact: true }],
    [{ type: "player", displayName: "%" }],
    [{ type: "player", displayName: "a_b" }],
    [{ type: "player", displayName: "_" }],
    [{ type: "player", displayName: "" }],
    [{ type: "player", displayName: "", displayNameExact: true }],
    [{ type: "player", displayName: "it's" }],
    [{ type: "player", displayName: "back\\slash" }],
    [{ type: "player", tag: "aklo" }],
    [{ type: "player", tag: "aklo", tagExact: true }],
    [{ type: "player", tag: "T_1", tagExact: false }],
    [{ type: "player", tag: "é" }],
    [{ type: "player", port: 1 }],
    [{ type: "player", port: 4, negate: true }],
    [{ type: "player", port: 0 }],
    [{ type: "player", characterIds: [2] }],
    [{ type: "player", characterIds: [2, 20] }],
    [{ type: "player", characterIds: [] }],
    [{ type: "player", characterIds: [9], negate: true }],
    [{ type: "player", mustBeWinner: true }],
    [{ type: "player", mustBeWinner: false }],
    [{ type: "player", characterIds: [2], mustBeWinner: true }],
    [{ type: "player", characterIds: [9], mustBeWinner: false }],
    [{ type: "player", connectCode: "MANG#0", characterIds: [2, 20], mustBeWinner: true }],
    [{ type: "player", connectCode: "SARA#694", userId: "user123", displayName: "sar", tag: "", port: 1, characterIds: [2, 9, 20], mustBeWinner: false, tagExact: true }],
    [{ type: "player", connectCode: "MANG#0" }, { type: "player", connectCode: "SARA#694" }],
    [{ type: "player", connectCode: "MANG#0", mustBeWinner: true }, { type: "player", connectCode: "ZAIN#0", characterIds: [9, 13] }],
    [{ type: "player", connectCode: null, userId: null, displayName: null, tag: null, port: null, characterIds: null, mustBeWinner: null }],
    // gameMode
    [{ type: "gameMode", modes: [8] }],
    [{ type: "gameMode", modes: [15, 32] }],
    [{ type: "gameMode", modes: [] }],
    [{ type: "gameMode", modes: [], negate: true }],
    [{ type: "gameMode", modes: [8], negate: true }],
    [{ type: "gameMode", modes: [2, 8, 99] }],
    // stage
    [{ type: "stage", stageIds: [31] }],
    [{ type: "stage", stageIds: [31, 32] }],
    [{ type: "stage", stageIds: [] }],
    [{ type: "stage", stageIds: [31], negate: true }],
    [{ type: "stage", stageIds: [0] }],
    // textSearch
    [{ type: "textSearch", query: "mango" }],
    [{ type: "textSearch", query: "MANG" }],
    [{ type: "textSearch", query: "" }],
    [{ type: "textSearch", query: "   " }],
    [{ type: "textSearch", query: " mango" }],
    [{ type: "textSearch", query: "g1" }],
    [{ type: "textSearch", query: "g1", searchFileNameOnly: true }],
    [{ type: "textSearch", query: "tournament" }],
    [{ type: "textSearch", query: "%" }],
    [{ type: "textSearch", query: "_100" }],
    [{ type: "textSearch", query: "é" }],
    [{ type: "textSearch", query: "É", searchFileNameOnly: true }],
    [{ type: "textSearch", query: "mango", negate: true }],
    [{ type: "textSearch", query: "brep", searchFileNameOnly: true, negate: true }],
    [{ type: "textSearch", query: "#" }],
    [{ type: "textSearch", query: "nonexistent" }],
    // matchup
    [{ type: "matchup", winnerCharIds: [2], loserCharIds: [9] }],
    [{ type: "matchup", winnerCharIds: [2, 20], loserCharIds: [9, 13, 2] }],
    [{ type: "matchup", winnerCharIds: [], loserCharIds: [9] }],
    [{ type: "matchup", winnerCharIds: [2], loserCharIds: [] }],
    [{ type: "matchup", winnerCharIds: [2], loserCharIds: [2] }],
    [{ type: "matchup", winnerCharIds: [2], loserCharIds: [9], negate: true }],
    [{ type: "matchup", winnerCharIds: [20], loserCharIds: [20], negate: false }],
    // date
    [{ type: "date" }],
    [{ type: "date", negate: true }],
    [{ type: "date", minDate: "2026-11-01T00:00:00.000Z" }],
    [{ type: "date", maxDate: "2026-11-01T00:00:00.000Z" }],
    [{ type: "date", maxDateExclusive: "2026-11-01T00:00:00.000Z" }],
    [{ type: "date", minDate: "2026-10-01T10:00:00.000Z", maxDate: "2026-11-01T10:00:00Z" }],
    [{ type: "date", minDate: "2026-10-12", maxDateExclusive: "2026-10-13" }],
    [{ type: "date", minDate: "2026-11-01T00:00:00.000Z", negate: true }],
    [{ type: "date", minDate: "2026-10-01T10:00:00.000Z", maxDate: "2026-11-02T10:00:00.000Z", maxDateExclusive: "2026-11-02T00:00:00.000Z", negate: true }],
    [{ type: "date", minDate: "" }],
    // ranked, teams
    [{ type: "ranked", isRanked: true }],
    [{ type: "ranked", isRanked: false }],
    [{ type: "ranked", isRanked: true, negate: true }],
    [{ type: "ranked", isRanked: false, negate: true }],
    [{ type: "teams", isTeams: true }],
    [{ type: "teams", isTeams: false }],
    [{ type: "teams", isTeams: true, negate: true }],
    [{ type: "teams", isTeams: false, negate: true }],
    // session
    [{ type: "session", sessionIds: ["mode.ranked-2026-10-12T18:02:55.120Z-1a"] }],
    [{ type: "session", sessionIds: ["room-7", "mode.unranked-2026-11-01T10:00:00.000Z-2b", "none"] }],
    [{ type: "session", sessionIds: [] }],
    [{ type: "session", sessionIds: [], negate: true }],
    [{ type: "session", sessionIds: ["room-7"], negate: true }],
    [{ type: "session", sessionIds: [""] }],
    // game
    [{ type: "game", pplus: true, builds: [], folders: [] }],
    [{ type: "game", pplus: false, builds: [], folders: [] }],
    [{ type: "game", pplus: false, builds: [], folders: [], negate: true }],
    [{ type: "game", pplus: false, builds: ["Cobalt:fe22aaaaaaaaaaaaaaaaaaaaaaaaaaaa"], folders: [] }],
    [{ type: "game", pplus: false, builds: ["Cobalt:fe22aaaaaaaaaaaaaaaaaaaaaaaaaaaa", "rex_:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"], folders: ["P+Ex"] }],
    [{ type: "game", pplus: false, builds: [], folders: ["Cobalt"] }],
    [{ type: "game", pplus: false, builds: [], folders: ["rex_"] }],
    [{ type: "game", pplus: false, builds: [], folders: ["rex_", "Cobalt"] }],
    [{ type: "game", pplus: true, builds: ["rex_:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"], folders: ["P+Ex"] }],
    [{ type: "game", pplus: true, builds: [], folders: [], negate: true }],
    [{ type: "game", pplus: false, builds: ["Cobalt:fe22aaaaaaaaaaaaaaaaaaaaaaaaaaaa"], folders: ["rex_"], negate: true }],
    [{ type: "game", pplus: false, builds: [""], folders: [""] }],
    [{ type: "game", pplus: false, builds: [], folders: ["É"] }],
    // together
    [{ type: "duration", minFrames: 1800 }, { type: "gameMode", modes: [8] }, { type: "player", connectCode: "MANG#0", mustBeWinner: true }],
    [{ type: "gameMode", modes: [8] }, { type: "duration", minFrames: 1800 }],
    [{ type: "matchup", winnerCharIds: [2], loserCharIds: [9] }, { type: "stage", stageIds: [28, 31] }],
    [{ type: "player", characterIds: [2] }, { type: "stage", stageIds: [31], negate: true }],
    [
      { type: "game", pplus: true, builds: [], folders: [] },
      { type: "duration", minFrames: 1800, orWon: true },
      { type: "textSearch", query: "sara" },
      { type: "date", minDate: "2026-10-01T00:00:00.000Z" },
      { type: "ranked", isRanked: false },
      { type: "teams", isTeams: false },
    ],
  ];

  // Seeded random lists of one to four filters.
  const rnd = mulberry32(8675309);
  const pick = <T>(items: readonly T[]): T => items[Math.floor(rnd() * items.length)];
  const chance = (p: number) => rnd() < p;
  const some = <T>(items: readonly T[], max: number): T[] => {
    const count = Math.floor(rnd() * (max + 1));
    return Array.from({ length: count }, () => pick(items));
  };
  const maybeNegate = (filter: any) => (chance(0.3) ? { ...filter, negate: true } : filter);
  const text = ["man", "sar", "g1", "é", "a", "0", "#", "brep", "_", "zain", "KOF"];
  const random = (): any => {
    switch (pick(["duration", "player", "player", "gameMode", "stage", "textSearch", "matchup", "date", "ranked", "teams", "session", "game"])) {
      case "duration": {
        const filter: any = { type: "duration" };
        if (chance(0.7)) filter.minFrames = pick([0, 123, 1800, 1801, 3723, 5123]);
        if (chance(0.5)) filter.maxFrames = pick([123, 1800, 3723, 5123, 30000]);
        if (chance(0.3)) filter.orWon = true;
        return maybeNegate(filter);
      }
      case "player": {
        const filter: any = { type: "player" };
        if (chance(0.4)) filter.connectCode = pick(data.codes.filter((c) => c != null));
        if (chance(0.15)) filter.userId = pick(["user123", "user456", "u-É"]);
        if (chance(0.3)) filter.displayName = pick(["man", "sarah", "Zain", "a", "é", "%"]);
        if (chance(0.3)) filter.displayNameExact = chance(0.5);
        if (chance(0.2)) filter.tag = pick(["aklo", "C9", "", "_"]);
        if (chance(0.2)) filter.tagExact = chance(0.5);
        if (chance(0.3)) filter.port = pick([1, 2, 3, 4]);
        if (chance(0.5)) filter.characterIds = some([2, 9, 13, 20, 22], 3);
        if (chance(0.5)) filter.mustBeWinner = chance(0.5);
        return maybeNegate(filter);
      }
      case "gameMode":
        return maybeNegate({ type: "gameMode", modes: some([2, 8, 15, 32, 1], 3) });
      case "stage":
        return maybeNegate({ type: "stage", stageIds: some([1, 2, 3, 8, 28, 31, 32, 33], 4) });
      case "textSearch": {
        const filter: any = { type: "textSearch", query: pick(text) };
        if (chance(0.3)) filter.searchFileNameOnly = true;
        return maybeNegate(filter);
      }
      case "matchup":
        return maybeNegate({ type: "matchup", winnerCharIds: some([2, 9, 20, 13], 2), loserCharIds: some([2, 9, 20, 13], 2) });
      case "date": {
        const filter: any = { type: "date" };
        if (chance(0.6)) filter.minDate = pick(data.times);
        if (chance(0.4)) filter.maxDate = pick(data.times);
        if (chance(0.3)) filter.maxDateExclusive = pick(data.times);
        return maybeNegate(filter);
      }
      case "ranked":
        return maybeNegate({ type: "ranked", isRanked: chance(0.5) });
      case "teams":
        return maybeNegate({ type: "teams", isTeams: chance(0.5) });
      case "session":
        return maybeNegate({ type: "session", sessionIds: some(data.sessions.filter((s) => s != null) as string[], 2) });
      default:
        return maybeNegate({
          type: "game",
          pplus: chance(0.5),
          builds: some(data.builds.filter((b) => b != null) as string[], 2),
          folders: some(["Cobalt", "rex_", "P+Ex", "Project+"], 2),
        });
    }
  };
  for (let i = 0; i < 140; i++) {
    const count = pick([1, 1, 2, 2, 3, 4]);
    fixed.push(Array.from({ length: count }, random));
  }
  return fixed;
}

const numbers = (value: unknown): unknown =>
  typeof value === "bigint"
    ? Number(value)
    : value instanceof Map
    ? [...value.entries()]
    : Array.isArray(value) && value.length > 0 && typeof value[0]?.numDeletedRows === "bigint"
    ? value.map((r) => ({ numDeletedRows: Number(r.numDeletedRows) }))
    : value === undefined
    ? null
    : value;

async function run(sep: "\\" | "/") {
  (path as any).sep = sep;
  const data = dataSet(sep);
  const statements: Statement[] = [];
  const { sqlite, db } = openLogged(":memory:", statements);
  await migrateToLatest(db, migrationsFolder, { customProvider: providerOf(migrationNames.length) });

  const out: any = { sep, root: data.root, inserts: [], tables: {}, types: {}, calls: [], searches: [], pages: [], after: {} };

  // The rows, through the repositories as the replay folder's reader adds them.
  for (let i = 0; i < data.files.length; i++) {
    const file = await FileRepository.insertFile(db, data.files[i]);
    out.inserts.push({ fn: "insertFile", args: [data.files[i]] });
    const newGame = { file_id: file._id, ...data.games[i] };
    const game = await GameRepository.insertGame(db, newGame);
    out.inserts.push({ fn: "insertGame", args: [newGame] });
    const newPlayers = data.players[i].map((player) => ({ game_id: game._id, ...player }));
    if (newPlayers.length > 0) {
      await PlayerRepository.insertPlayer(db, ...newPlayers);
      out.inserts.push({ fn: "insertPlayer", args: newPlayers });
    }
  }
  const dump = () => {
    const tables: Record<string, unknown[]> = {};
    for (const table of ["file", "game", "player"]) {
      tables[table] = sqlite.prepare(`select * from ${table} order by _id`).all();
    }
    return tables;
  };
  out.tables = dump();
  for (const table of ["file", "game", "player"]) {
    const columns = sqlite.prepare(`select name from pragma_table_info('${table}')`).all().map((r: any) => r.name);
    const expr = columns.map((c: string) => `substr(typeof("${c}"), 1, 1)`).join(" || ");
    out.types[table] = sqlite.prepare(`select ${expr} as t from ${table} order by _id`).all().map((r: any) => r.t);
  }

  const call = async (fn: string, ...args: unknown[]) => {
    const [repository, method] = fn.split(".");
    const target: any = { FileRepository, GameRepository, PlayerRepository }[repository];
    statements.length = 0;
    let result: unknown;
    let error: string | undefined;
    try {
      result = numbers(await target[method](db, ...args));
    } catch (err) {
      error = String(err);
    }
    const entry: any = { fn, args, sql: statements.map((s) => ({ sql: s.sql, parameters: [...s.parameters] })) };
    if (error !== undefined) {
      entry.error = error;
    } else {
      entry.result = result;
    }
    out.calls.push(entry);
    return result as any;
  };

  const { root } = data;
  const folderArgs = [...data.folders, `${root}${sep}`, `${root}${sep}nothing`, root.toUpperCase(), sep, ""];
  for (const folder of folderArgs) {
    await call("FileRepository.findAllFilesInFolder", folder);
    await call("FileRepository.findFoldersUnder", folder);
    await call("FileRepository.findTotalSizeByFolder", folder);
  }
  for (const fileId of [1, 2, 6, 10, 72, 73, 0, -1]) {
    await call("GameRepository.findGameByFileId", fileId);
  }
  for (const index of [0, 7, 11, 13, 19, 20, 71]) {
    await call("GameRepository.findGameByFolderAndFilename", data.files[index].folder, data.files[index].name);
  }
  await call("GameRepository.findGameByFolderAndFilename", root, "missing.brep");
  await call("GameRepository.findGameByFolderAndFilename", root.toUpperCase(), data.files[0].name);
  for (const folder of [null, "", root, `${root}${sep}`, `${root}${sep}2026-10`, `${root} 2`, data.other, `${root}${sep}nothing`, root.toLowerCase()]) {
    await call("GameRepository.gameBuilds", folder);
    await call("GameRepository.countGames", folder, []);
    await call("GameRepository.getAllFilePaths", folder, [], { field: "startTime", direction: "desc" });
    await call("GameRepository.getAllFilePaths", folder, [{ type: "duration", minFrames: 1800, orWon: true }], { field: "lastFrame", direction: "asc" });
  }
  await call("GameRepository.versionCounts");
  for (const query of ["", "man", "MAN", "mango", "#", "#0", "%", "_", "\\", "a_b", "A_B", "0%", "é", "É", "élan", "sara", "s", "kof_", "it's", "zzz", " "]) {
    await call("PlayerRepository.searchPlayers", query, 8);
  }
  for (const limit of [0, 1, 2, 3, 100, -1]) {
    await call("PlayerRepository.searchPlayers", "", limit);
    await call("PlayerRepository.searchPlayers", "a", limit);
  }
  await call("PlayerRepository.findAllPlayersByGame");
  await call("PlayerRepository.findAllPlayersByGame", 1);
  await call("PlayerRepository.findAllPlayersByGame", 3, 2, 1, 2, 999);
  // More than one batch of 500: a game of the second batch comes after every game of the first.
  await call("PlayerRepository.findAllPlayersByGame", ...Array.from({ length: 1100 }, (_, i) => ((i * 7) % 1100) - 500));

  // Every list of filters: the search's SQL, the ids in order, and the count.
  const orders: { field: "startTime" | "lastFrame"; direction: "asc" | "desc" }[] = [
    { field: "startTime", direction: "desc" },
    { field: "startTime", direction: "asc" },
    { field: "lastFrame", direction: "desc" },
    { field: "lastFrame", direction: "asc" },
  ];
  const search = async (folder: string | null, filters: any[], options: any) => {
    statements.length = 0;
    const entry: any = { folder, filters, options };
    try {
      const rows = await GameRepository.searchGames(db, folder, filters, options);
      entry.sql = statements[0].sql;
      entry.parameters = [...statements[0].parameters];
      entry.ids = rows.map((r: any) => r._id);
      entry.rowsFull = rows;
    } catch (err) {
      entry.error = String(err);
    }
    return entry;
  };
  const lists = filterLists(data);
  for (let i = 0; i < lists.length; i++) {
    const filters = lists[i];
    const folder = i % 5 === 3 ? root : i % 11 === 6 ? `${root}${sep}2026-10` : null;
    const entry = await search(folder, filters, { limit: i % 7 === 2 ? 5 : 1000, orderBy: orders[i % 4] });
    if (i !== 0) {
      delete entry.rowsFull; // every column once is enough (the first list is no filter: every game)
    }
    try {
      entry.count = await GameRepository.countGames(db, folder, filters);
      const paths = await GameRepository.getAllFilePaths(db, folder, filters, orders[i % 4]);
      const idOf = (row: any) => (out.tables.file as any[]).find((f) => f.folder === row.folder && f.name === row.name)._id;
      entry.pathFileIds = paths.map(idOf);
    } catch (err) {
      entry.countError = String(err);
    }
    out.searches.push(entry);
  }
  // countGames and getAllFilePaths as calls too, for their SQL.
  for (const index of [2, 20, 60, 90, 118, 131]) {
    await call("GameRepository.countGames", root, lists[index]);
    await call("GameRepository.getAllFilePaths", null, lists[index], orders[index % 4]);
  }

  // Pages, as database_replay_provider.ts asks for them: one row more than the page, whose order
  // value and id start the next page.
  for (const orderBy of orders) {
    for (const [folder, filters, limit] of [
      [null, [], 7],
      [root, [], 4],
      [null, [{ type: "duration", minFrames: 1800, orWon: true }], 5],
      [null, [{ type: "player", characterIds: [2, 20] }], 1],
    ] as [string | null, any[], number][]) {
      let continuationValue: string | number | null | undefined;
      let nextIdInclusive: number | undefined;
      const walk: any = { folder, filters, orderBy, limit, pages: [] };
      for (let page = 0; page < 200; page++) {
        const options: any = { limit: limit + 1, orderBy };
        if (nextIdInclusive !== undefined) {
          options.continuationValue = continuationValue;
          options.nextIdInclusive = nextIdInclusive;
        }
        const entry = await search(folder, filters, options);
        const rows = entry.rowsFull as any[];
        delete entry.rowsFull;
        delete entry.folder;
        delete entry.filters;
        walk.pages.push(entry);
        if (rows.length <= limit) {
          break;
        }
        const next = rows[limit];
        continuationValue = orderBy.field === "startTime" ? next.start_time : next.last_frame;
        nextIdInclusive = next._id;
      }
      out.pages.push(walk);
    }
  }
  // Continuations the page could also send.
  for (const options of [
    { limit: 10, orderBy: orders[0], continuationValue: undefined, nextIdInclusive: 30 },
    { limit: 10, orderBy: orders[1], continuationValue: null, nextIdInclusive: 30 },
    { limit: 10, orderBy: orders[0], continuationValue: "2026-11-01T00:00:00.000Z" },
    { limit: 10, orderBy: orders[2], continuationValue: 0, nextIdInclusive: 1 },
    { limit: 10, orderBy: orders[3], continuationValue: 3600.5, nextIdInclusive: 0 },
    { limit: 0, orderBy: orders[0] },
    { limit: -1, orderBy: orders[1] },
    { limit: 2.5, orderBy: orders[1] },
  ]) {
    const entry = await search(null, [], options);
    delete entry.rowsFull;
    out.searches.push(entry);
  }

  // Deleting files takes their games and players with them.
  await call("FileRepository.deleteFileById");
  await call("FileRepository.deleteFileById", 3, 5, 72, 999, 3);
  const after = dump();
  out.after.ids = Object.fromEntries(Object.entries(after).map(([table, rows]) => [table, (rows as any[]).map((r) => r._id)]));

  // What a second file, game or player of the same key answers.
  await call("FileRepository.insertFile", { folder: data.files[0].folder, name: data.files[0].name });
  await call("GameRepository.insertGame", { file_id: 1 });
  await call("GameRepository.insertGame", { file_id: 12345 });
  await call("PlayerRepository.insertPlayer", { game_id: 1, port: (data.players[0][0]?.port as number) ?? 1 });
  await db.destroy();
  return { out, data };
}

async function filled(data: ReturnType<typeof dataSet>) {
  const dir = scratch("queries-filled");
  const file = path.join(dir, "replays.sqlite");
  const db = await createDatabase(file);
  for (let i = 0; i < data.files.length; i++) {
    await db.transaction().execute(async (trx: any) => {
      const fileRecord = await FileRepository.insertFile(trx, data.files[i]);
      const game = await GameRepository.insertGame(trx, { file_id: fileRecord._id, ...data.games[i] });
      if (data.players[i].length > 0) {
        await PlayerRepository.insertPlayer(trx, ...data.players[i].map((player) => ({ game_id: game._id, ...player })));
      }
    });
  }
  // The highlights cache is written by src/replays; rows as it writes them (a file time has a fraction).
  await db
    .insertInto("highlight_cache")
    .values({ path: `${data.root}\\g0.brep`, size_bytes: 3000000000, mtime_ms: 1765600000123.4567, detector_version: 7, mode: "all", result: '{"highlights":[]}' })
    .execute();
  await db
    .insertInto("highlight_cache")
    .values({ path: `${data.root}\\g1.brep`, size_bytes: 1234, mtime_ms: 1765600000123, detector_version: 7, mode: "clips", result: "{}" })
    .execute();
  await db.destroy();
  writeGz(path.join(goldenDir, "filled.sqlite.gz"), file);
}

async function main() {
  const realSep = path.sep;
  const win32 = await run("\\");
  const posix = await run("/");
  (path as any).sep = realSep;
  for (const [name, { out }] of [
    ["win32", win32],
    ["posix", posix],
  ] as const) {
    const text = JSON.stringify(out);
    fs.writeFileSync(path.join(goldenDir, `queries.${name}.json.gz`), zlib.gzipSync(text, { level: 9 }));
    console.log(
      `queries.${name}.json.gz: ${text.length} bytes of JSON, ${out.inserts.length} inserts, ${out.calls.length} calls, ${out.searches.length} searches, ${out.pages.length} walks`,
    );
  }
  if (realSep !== "\\") {
    throw new Error("filled.sqlite.gz is made on Windows (its folders are the win32 run's)");
  }
  await filled(win32.data);
  process.exit(0);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
