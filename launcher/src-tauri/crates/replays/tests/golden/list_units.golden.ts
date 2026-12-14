/* eslint-disable no-console, simple-import-sort/imports, import/first */
/**
 * The small pieces of the replay list (database_replay_provider/): continuation tokens, a game's
 * start time, a row as the page's FileResult, a game's ending; and what they take from JavaScript
 * and Node (`parseInt`, `path.dirname`, the order of an object's keys).
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/replays/tests/golden/list_units.golden.ts > src-tauri/crates/replays/tests/golden/list_units.json
 */
// (First: it replaces Electron's modules for src/database, then the log.)
import "../../../database/tests/golden/support";
import "./_mocks";

import { Continuation } from "@replays/database_replay_provider/continuation";
import { gameEndingOf } from "@replays/database_replay_provider/database_replay_provider";
import { inferStartTime } from "@replays/database_replay_provider/infer_start_time";
import { mapGameRecordToFileResult } from "@replays/database_replay_provider/record_mapper";
import path from "path";

import { answer, encode, rng, write } from "./_lib";

const b64 = (text: string) => Buffer.from(text).toString("base64");

function continuationCases() {
  const tokens = [
    "",
    b64("2026-10-12T21:14:00.000Z,12"),
    b64("null,3"),
    b64("5000,0"),
    b64("-123,7"),
    b64(",7"),
    b64("7"),
    b64("a,b,c"),
    b64("x,-1"),
    b64("x,1.9"),
    b64("x, 12"),
    b64("x,12abc"),
    b64("x,abc"),
    b64("x,"),
    b64("x,1e3"),
    b64("x,+4"),
    b64("x,0x10"),
    b64("x,9007199254740993"),
    b64("x,123456789012345678901234567890"),
    b64("x,Infinity"),
    b64("x,\t\n 8"),
    b64("x,\u00a09"),
    b64("x,\ufeff10"),
    b64("x,-0"),
    b64("\u{1F3AE} caf\u00e9,5"),
    b64("x,5").replace(/=+$/, ""),
    `${b64("x,5")}====`,
    ` ${b64("x,5")} `,
    b64("x,5").split("").join("\n"),
    b64("x?>,5").replace(/\+/g, "-").replace(/\//g, "_"),
    Buffer.from("x\u00ff\u00fe,5", "latin1").toString("base64"),
    Buffer.from([0xff, 0xfe, 0x2c, 0x35]).toString("base64"),
    Buffer.from([0xf0, 0x9f, 0x2c, 0x36]).toString("base64"),
    "!!!!",
    "not base64 at all",
    "eCw1!junk",
    "eCw1=junk",
    "eCw=1",
    "e",
    "eC",
    "eCw",
    "====",
    "\u00e9\u00e9\u00e9\u00e9",
    "eCw1\u{1F3AE}",
  ];
  const r = rng(11);
  const alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/-_= ,.\n";
  for (let i = 0; i < 80; i++) {
    tokens.push(Array.from({ length: r.int(14) }, () => alphabet[r.int(alphabet.length)]).join(""));
  }
  for (let i = 0; i < 40; i++) {
    const text = `${r.pick(["null", "2026-01-02T03:04:05.000Z", "77", "", "x y"])},${r.pick([
      "0",
      "1",
      "42",
      "4294967296",
      "-3",
      "1.5",
      "",
      "z",
    ])}`;
    tokens.push(b64(text));
  }
  return tokens.map((token) => {
    const c = Continuation.fromString(token);
    return { token, parsed: c ? { value: c.getValue(), nextIdInclusive: encode(c.getNextIdInclusive()) } : null };
  });
}

function truncateCases() {
  const records = (n: number) => Array.from({ length: n }, (_, i) => ({ value: `v${i}`, id: i * 3 }));
  const out: unknown[] = [];
  for (const [n, limit] of [
    [0, 0],
    [0, 1],
    [1, 1],
    [2, 1],
    [3, 1],
    [5, 5],
    [6, 5],
    [7, 5],
    [3, 2.5],
    [3, 2],
    [1, 0],
    [0, -1],
    [4, 3],
  ] as [number, number][]) {
    out.push({
      n,
      limit,
      result: answer(() => {
        const [kept, token] = Continuation.truncate(records(n), limit, (item) => ({
          value: item.value,
          nextIdInclusive: item.id,
        }));
        return { kept: kept.map((k) => k.id), token };
      }),
    });
  }
  for (const [value, id] of [
    ["2026-10-12T21:14:00.000Z", 12],
    ["null", 0],
    ["5000", 4294967296],
    ["-123", 9007199254740992],
    ["\u{1F3AE} caf\u00e9", 1],
    ["", 2],
    ["a,b", 3],
    ["x", 1e21],
    ["x", 1.5],
    ["x", -2],
  ] as [string, number][]) {
    const [, token] = Continuation.truncate([{ value, id }], 0, (item) => ({
      value: item.value,
      nextIdInclusive: item.id,
    }));
    out.push({ value, id, token });
  }
  return out;
}

function parseIntCases() {
  const texts = [
    "",
    "0",
    "12",
    " 12",
    "12 ",
    "\t\n\r 12",
    "\u00a012",
    "\ufeff12",
    "\u200b12",
    "+12",
    "-12",
    "--12",
    "+-12",
    "- 12",
    "12abc",
    "abc",
    "1.9",
    ".9",
    "1e3",
    "0x10",
    "010",
    "-0",
    "9007199254740992",
    "9007199254740993",
    "18446744073709551616",
    "123456789012345678901234567890",
    "999999999999999999999",
    "Infinity",
    "NaN",
    "null",
    "1_000",
    "1,000",
    "\u0661\u0662",
    "\uff11\uff12",
    "4294967295",
    "4294967296",
    "-9223372036854775809",
    "00000000000000000000000000000000000000000012",
  ];
  return texts.map((text) => ({ text, value: encode(parseInt(text, 10)) }));
}

const ZONES = ["UTC", "Europe/Stockholm", "America/Sao_Paulo", "Pacific/Apia", "Asia/Tehran", "America/St_Johns"];

function startTimeCases() {
  const stamps = [
    "20261012T211400",
    "20260329T023000", // Stockholm: the hour that is not
    "20261025T023000", // Stockholm: the hour that is twice
    "20181104T000000", // São Paulo: no midnight
    "20181104T003000",
    "20180218T233000", // São Paulo: 23:30 twice
    "20111230T120000", // Apia: the day that is not
    "20111229T235959",
    "20220322T000000", // Tehran: no midnight
    "20220322T003000",
    "20210314T020000", // St. John's
    "20211107T013000",
    "20240229T000000",
    "20230229T000000", // no such day
    "20261301T000000",
    "20260001T000000",
    "20260100T000000",
    "20260132T000000",
    "20260431T000000",
    "20260101T240000",
    "20260101T236000",
    "20260101T235960",
    "20260101T235959",
    "00010101T000000",
    "00000101T000000",
    "00990101T000000",
    "99991231T235959",
    "19700101T000000",
    "19691231T235959",
    "15821015T000000",
    "21000229T000000",
    "20000229T120000",
  ];
  const names = [
    ...stamps.map((s) => `Game_${s}.brep`),
    "2026-10-12 2314 Ranked G1 - A (Zelda) vs B (Lucas).brep",
    "Game_20261012T2114.brep",
    "Game_2026101T211400.brep",
    "x20261012T2114005.brep",
    "120261012T211400.brep",
    "Game_20261012t211400.brep",
    "a 20261301T000000 b 20261012T211400.brep",
    "20261012T211400 20250101T000000.brep",
    "\u0662\u0660\u0662\u0666\u0661\u0660\u0661\u0662T\u0662\u0661\u0661\u0664\u0660\u0660.brep",
    "",
  ];
  const starts: (string | null)[] = [
    null,
    "2026-12-01T10:00:00.000Z",
    "2026-12-01T10:00:00Z",
    "2026-12-01T10:00:00",
    "2026-12-01",
    "2026-12-01T10:00:00+02:00",
    "Tue Dec 01 2026 10:00:00",
    "12",
    "the other day",
    "",
    "275760-09-13T00:00:00.000Z",
    "+275760-09-13T00:00:00.001Z",
    "-000001-01-01T00:00:00.000Z",
    "0000-01-01T00:00:00.000Z",
    "2026-03-29T02:30:00",
    "2018-11-04T00:00:00",
  ];
  const births: (string | null)[] = [null, "2026-11-30T09:08:07.654Z", "nonsense", ""];
  const cases: unknown[] = [];
  for (const zone of ZONES) {
    process.env.TZ = zone;
    for (const name of names) {
      for (const birth of births.slice(0, name.includes("T") ? 2 : 4)) {
        cases.push({
          zone,
          start: null,
          name,
          birth,
          result: answer(() => inferStartTime(null, name, birth)),
        });
      }
    }
    for (const start of starts) {
      cases.push({
        zone,
        start,
        name: "Game_20261012T211400.brep",
        birth: "2026-11-30T09:08:07.654Z",
        result: answer(() => inferStartTime(start, "Game_20261012T211400.brep", "2026-11-30T09:08:07.654Z")),
      });
    }
    // Any time of the years 1900 to 2100, in a name.
    const r = rng(77);
    const two = (n: number) => String(n).padStart(2, "0");
    for (let i = 0; i < 300; i++) {
      const stamp = `${1900 + r.int(201)}${two(1 + r.int(12))}${two(1 + r.int(31))}T${two(r.int(24))}${two(
        r.int(60),
      )}${two(r.int(60))}`;
      cases.push({
        zone,
        start: null,
        name: stamp,
        birth: null,
        result: answer(() => inferStartTime(null, stamp, null)),
      });
    }
  }
  process.env.TZ = "UTC";
  return cases;
}

function mapperCases() {
  const cwd = process.cwd();
  const told = (value: unknown) =>
    JSON.parse(JSON.stringify(value).split(JSON.stringify(cwd).slice(1, -1)).join("<cwd>"));
  const r = rng(5);
  const root = path.resolve(path.sep);
  const cases: unknown[] = [];
  const game = (i: number) => ({
    _id: 100 + i,
    folder: r.pick([path.join(root, "replays"), path.join(root, "replays", "2026-10"), "folder", "", "."]),
    name: r.pick(["a.brep", "\u{1F3AE}.brep", "b.slp", "x/y.brep"]),
    size_bytes: r.int(100000),
    birth_time: r.pick([null, "2026-11-30T09:08:07.654Z"]),
    file_id: r.pick([i, 0, 4294967296, 9007199254740992]),
    is_ranked: r.int(2),
    is_teams: r.pick([0, 1, 2]),
    stage: r.pick([null, 0, 31]),
    start_time: r.pick([null, "2026-12-01T10:00:00.000Z", ""]),
    platform: r.pick([null, "brawlonline", ""]),
    console_nickname: r.pick([null, "nick", ""]),
    mode: r.pick([null, 0, 8]),
    last_frame: r.pick([null, 0, -123, 5000]),
    timer_type: r.pick([null, 0, 2]),
    starting_timer_secs: r.pick([null, 0, 480]),
    session_id: r.pick([null, "mode.ranked-1"]),
    game_number: 1,
    tiebreak_number: 0,
    pplus_release: r.pick([null, "3.1.5", ""]),
    game_build: r.pick([null, "Project+:0123", ""]),
  });
  const player = (gameId: number, port: number) => ({
    _id: gameId * 10 + port,
    game_id: gameId,
    port,
    type: r.pick([null, 0, 1]),
    character_id: r.pick([null, 0, 14]),
    character_color: r.pick([null, 0, 3]),
    team_id: r.pick([null, 0, 1]),
    is_winner: r.pick([null, 0, 1, 2]),
    start_stocks: r.pick([null, 0, 3]),
    connect_code: r.pick([null, "", "ABC#123"]),
    display_name: r.pick([null, "", "Sarah \u{1F3AE}"]),
    tag: r.pick([null, "", "TAG"]),
    user_id: r.pick([null, "uid"]),
  });
  for (let i = 0; i < 60; i++) {
    const g = game(i);
    const players = Array.from({ length: r.int(5) }, (_, p) => player(g._id, r.pick([0, 1, 2, 3, 4, p + 1])));
    cases.push({
      game: told(g),
      players,
      result: told(encode(mapGameRecordToFileResult(g as never, players as never))),
    });
  }
  return { sep: path.sep, cases };
}

function endingCases() {
  const end = (endMethod: string, winnerPort: number | null, draw: boolean) => ({
    endMethod,
    firstFrame: 0,
    lastFrame: 100,
    finalFrame: 100,
    winnerPort,
    draw,
    players: [],
  });
  const cases: unknown[] = [{ end: null, ending: gameEndingOf(null) }];
  for (const method of [
    "game",
    "quit",
    "quit-left",
    "runback",
    "desync",
    "disconnect",
    "stopped",
    "",
    "Quit",
    "time",
  ]) {
    for (const winner of [null, 0, 1, 4]) {
      for (const draw of [false, true]) {
        const e = end(method, winner, draw);
        cases.push({ end: e, ending: gameEndingOf(e) });
      }
    }
  }
  return cases;
}

function dirnameCases() {
  const paths = [
    "",
    ".",
    "..",
    "a",
    "a/b",
    "a/b/",
    "a//b//",
    "/",
    "//",
    "///",
    "/a",
    "/a/",
    "/a/b",
    "//a",
    "//a/b",
    "//a/b/",
    "//a/b/c",
    "//a/b/c/d",
    "\\",
    "\\\\",
    "\\a",
    "\\\\a",
    "\\\\a\\b",
    "\\\\a\\b\\",
    "\\\\a\\b\\c",
    "\\\\a\\b\\c\\",
    "\\\\?\\C:\\a\\b",
    "\\\\.\\pipe\\x",
    "C:",
    "C:a",
    "C:a\\b",
    "C:\\",
    "C:\\a",
    "C:\\a\\",
    "C:\\a\\b",
    "C:\\a\\b\\",
    "C:/a/b/c.brep",
    "c:\\a/b\\c.brep",
    "1:\\a",
    "\u00e9:\\a",
    "C:\\Users\\Sarah \u{1F3AE}\\Replays\\2026-10\\Game.brep",
    "a\\b",
    "a\\b\\",
    "a\\\\b\\\\",
    ".\\a",
    "..\\a",
    "a\\..",
    "x.brep",
    "/x.brep",
    "\\x.brep",
    "replays/2026-10/x.brep",
    " ",
    "a b/c d",
    "/a/b/c/../d",
    "C:\\a\\..\\b\\c",
  ];
  return paths.map((p) => ({ path: p, win32: path.win32.dirname(p), posix: path.posix.dirname(p) }));
}

/** The keys of an object the keys were set on in this order (findReplaysForMatches' answer). */
function keyOrderCases() {
  const lists = [
    ["b", "a", "c"],
    ["10", "9", "a", "1"],
    ["a", "2", "b", "1", "01", "1.0", "-1", "4294967294", "4294967295", "4294967296", "0"],
    ["x", "x", "y", "x"],
    ["__proto__", "a"],
    ["constructor", "toString", "a"],
    ["mode.ranked-12", "12", "mode.ranked-3", "3", "1e3", " 4", "5 "],
    ["\u{1F3AE}", "\u00e9", "e"],
  ];
  return lists.map((keys) => {
    const found: Record<string, number> = {};
    for (const key of keys) {
      found[key] = 1;
    }
    return { keys, order: Object.keys(found) };
  });
}

write({
  continuation: continuationCases(),
  truncate: truncateCases(),
  parseInt: parseIntCases(),
  startTime: startTimeCases(),
  mapper: mapperCases(),
  ending: endingCases(),
  dirname: dirnameCases(),
  keyOrder: keyOrderCases(),
});
