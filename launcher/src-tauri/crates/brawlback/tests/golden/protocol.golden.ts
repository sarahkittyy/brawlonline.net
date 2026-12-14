/**
 * What protocol.ts makes of many inputs: server messages (every type, every field of a match_found and a
 * match_probe made wrong in turn, odd values: arrays, numbers, null, -0, 1.5, long and non-ASCII text), status
 * files, game configs (valid and refused), game hashes, session fingerprints and launch tickets.
 *
 *   node src-tauri/tools/golden/run.js src-tauri/crates/brawlback/tests/golden/protocol.golden.ts > src-tauri/crates/brawlback/tests/golden/protocol.json
 */
import type { MatchFound } from "../../../../../src/dolphin/brawlback/protocol";
import {
  codesHashing,
  discInGameHash,
  gameHashes,
  launchTicket,
  parseDolphinStatus,
  parseGameConfig,
  parsePPlusGameConfig,
  parseServerEvent,
  queueJoinRequest,
} from "../../../../../src/dolphin/brawlback/protocol";

const attempt = (run: () => unknown) => {
  try {
    return { ok: run() ?? null };
  } catch (err) {
    return { error: (err as Error).message };
  }
};

const match = {
  type: "match_found",
  contract_version: 1,
  match_id: "match-1",
  player_id: "p1",
  seat: 1,
  players: [
    {
      player_id: "p1",
      display_name: "Ünï One",
      seat: 1,
      controller_type: "gamecube",
      controller_tag: "ＢＯｔａｇ",
      controller_profile: "abc",
    },
    {
      player_id: "p2",
      display_name: "Two",
      seat: 2,
      controller_type: "wiimote",
      controller_tag: "",
      controller_profile: "",
    },
  ],
  rendezvous_addr: "1.2.3.4:5",
  rendezvous_token: "tok",
  expires_at: "2026-12-03T00:00:00Z",
  test_solo: false,
  game: "project-plus",
  input_delay_mode: "normal",
  frame_boundary: 3,
  extra_field: { kept: [1, 2] },
};
const odd = [undefined, null, true, 0, -0, 1, 1.5, 2, 4, 5, 11, "", "x", "safe", ["safe"], [], {}, "a".repeat(513)];

const messages: unknown[] = [match, "hello", null, [], 5, { type: 5 }, { notype: 1 }];
for (const field of Object.keys(match)) {
  for (const value of odd) {
    messages.push({ ...match, [field]: value });
  }
}
messages.push({ ...match, rollback_window_override: 10 }, { ...match, rollback_window_override: 0 });
messages.push({ ...match, players: [match.players[0]], test_solo: true });
messages.push({ ...match, players: [match.players[0], match.players[0]] });
messages.push({ ...match, players: [match.players[1], match.players[0]] });
messages.push({ ...match, players: [match.players[0], { ...match.players[1], seat: 3 }] });
messages.push({ ...match, players: [match.players[0], match.players[1], null] });
for (const key of Object.keys(match.players[1])) {
  for (const value of [undefined, null, 3, "", "keyboard"]) {
    messages.push({ ...match, players: [match.players[0], { ...match.players[1], [key]: value }] });
  }
}
const probe = {
  type: "match_probe",
  candidate_id: "c",
  ping_probe_id: "i",
  ping_probe_token: "t",
  ping_probe_secret: "s",
  ping_rendezvous_addr: "1.2.3.4:5",
  ping_player_id: "pp",
  expires_at: "e",
  more: 1,
};
messages.push(probe);
for (const field of Object.keys(probe)) {
  for (const value of [undefined, "", 7, "b".repeat(512), "b".repeat(513), "€".repeat(300)]) {
    messages.push({ ...probe, [field]: value });
  }
}
const users = [
  { id: "u1", username: "sara", display_name: "Sara", avatar_url: "https://a" },
  { id: "u1", username: "" },
  { id: "", username: "x" },
  { id: "u1" },
  { id: "u1", username: "u", display_name: "", avatar_url: "" },
  null,
  "u",
];
for (const user of users) {
  for (const count of [undefined, 0, -0, 12, 1.5, 10_000_001, "3", -1]) {
    messages.push({ type: "hello", user, online_count: count });
  }
}
for (const count of [undefined, 0, 9_999_999, 10_000_000, 3.25]) {
  messages.push({ type: "presence_summary", online_count: count });
}
for (const state of ["idle", "searching", "checking", "matched", 1, null]) {
  messages.push({ type: "queue", state });
}
for (const value of [undefined, null, "m", 5, -0, 1e21, true, [1, [2, null]], { a: 1 }]) {
  messages.push({ type: "match_cancelled", match_id: value, reason: value });
  messages.push({ type: "game_lobby_closed", lobby_id: value, reason: value });
  messages.push({ type: "error", error: value });
  messages.push({ type: "moderation_notice", command: value, reason: value, expires_at: value });
}
messages.push({ type: "moderation_notice", command: "ban", reason: "r", expires_at: "2027" });
const lobbies = [
  {
    id: "l1",
    name: "n".repeat(70),
    game: "g",
    game_name: "€".repeat(130),
    players: 3,
    max_players: 3,
    password_protected: true,
  },
  { id: "l2", game: "g", players: 5, max_players: 5, password_protected: "yes" },
  { id: "l3", name: 5, game: "g", players: 1.5, max_players: 1 },
  { id: "", game: "g" },
  { id: "l4", game: "" },
  { id: "l5", name: "😀".repeat(40), game: "g" },
  null,
  [],
];
messages.push({ type: "game_lobby_list", lobbies });
messages.push({ type: "game_lobby_list", lobbies: {} });
messages.push({
  type: "game_lobby_list",
  lobbies: Array.from({ length: 510 }, (_, i) => ({ id: `l${i}`, game: "g" })),
});
for (const lobby of lobbies) {
  messages.push({ type: "game_lobby_snapshot", lobby, host_id: "u1", members: users.slice(0, 2) });
}
messages.push({
  type: "game_lobby_snapshot",
  lobby: lobbies[0],
  host_id: "u1",
  members: [users[0], users[0], users[0], users[0], null],
});
messages.push({ type: "game_lobby_snapshot", lobby: lobbies[0], host_id: "u1", members: [users[0], null] });
messages.push({ type: "game_lobby_snapshot", lobby: lobbies[0], host_id: "", members: [] });
messages.push({ type: "game_lobby_left" }, { type: "chat" }, { type: "" });

const events = messages.map((message) => ({
  message: message === undefined ? null : JSON.stringify(message),
  result: attempt(() => parseServerEvent(message)),
}));

const statusBase = {
  schemaVersion: 1,
  matchId: "m1",
  sequence: 3,
  state: "started",
  reason: "r",
  errorCode: "e",
  processId: 4242,
};
const statuses = [
  JSON.stringify(statusBase),
  "",
  "{",
  "[]",
  "null",
  '{"schemaVersion":1,"matchId":"m1","sequence":1,"state":"connecting","schemaVersion":1}',
  '{"schemaVersion":1,"matchId":"m1","sequence":1e0,"state":["started"]}',
  '{"schemaVersion":1.0,"matchId":"m1","sequence":9007199254740991,"state":"stopped","processId":4294967295}',
  '{"schemaVersion":1,"matchId":"m1","sequence":9007199254740992,"state":"stopped"}',
];
for (const [key, values] of Object.entries({
  schemaVersion: [2, "1", null],
  matchId: ["m2", null],
  sequence: [0, 1.5, "3", -1],
  state: ["dancing", "", null, ["failed"]],
  reason: [5, null, undefined],
  errorCode: ["", 5, undefined],
  processId: [0, 1.5, 4294967296, "1"],
})) {
  for (const value of values) {
    statuses.push(JSON.stringify({ ...statusBase, [key]: value }));
  }
}
const statusResults = statuses.map((text) => ({ text, result: parseDolphinStatus(text, "m1") }));

const pplus = {
  type: "brawl_mod",
  key: "project-plus",
  game_id: "ID-Project+ Netplay Launcher",
  frame_boundary: "vi_begin_field",
  gecko_codes: "codes.ini",
  known_good_hashes: [
    "d18726e6dfdc8bdbdad540b561051087",
    "D18726E6DFDC8BDBDAD540B561051087",
    5,
    "52ce7160ced2505ad5e397477d0ea4fe",
  ],
};
const vbrawl = {
  type: "brawl_mod",
  name: "Super Smash Bros. Brawl",
  key: "brawl",
  game_id: "ID-vBrawl Netplay Launcher",
  launcher: { bundled: "vBrawl Netplay Launcher.dol" },
  base_disc: ["RSBE01", "rsbe01", "RSBE0", 5, "RSBP01"],
  frame_boundary: "brawl_hook",
  sd_card: "cards/vBrawl.raw",
  gecko_codes: "codes.ini",
  save: { type: "wii_nand", path: "nand" },
  controller_tags: true,
  known_good_hashes: ["d18726e6dfdc8bdbdad540b561051087"],
  replay_folder: "Brawl",
};
const configs: string[] = ["", "{", "[]", "null", '"x"', JSON.stringify(pplus), JSON.stringify(vbrawl)];
for (const [key, values] of Object.entries({
  type: ["game", undefined],
  key: ["", "brawl", 5],
  game_id: ["ID-vBrawl Netplay Launcher", "ID-Project+ Netplay Launcher", ""],
  name: ["", 5, undefined],
  launcher: [
    { bundled: "x.dol" },
    { bundled: "a/b.dol" },
    { bundled: "C:x.dol" },
    { bundled: "" },
    "x.dol",
    null,
    { bundled: "vBrawl Netplay Launcher" },
  ],
  frame_boundary: ["vi_pre_si_poll", "vi_mid_field", null, 1, undefined],
  sd_card: [
    { user_file: "project_plus_sd" },
    { user_file: "other" },
    "a//b.raw",
    "/abs",
    "x/../y",
    "./x.raw",
    5,
    null,
    undefined,
  ],
  save: [{ type: "wii_nand", path: "../n" }, { type: "wii_nand" }, "nand", null, undefined],
  gecko_codes: ["", "c:\\x", 5, null, undefined, "sub\\codes.ini"],
  replay_folder: ["", 5, undefined],
  controller_tags: ["true", 1, false],
  known_good_hashes: [null, "x", []],
  base_disc: [null, "RSBE01"],
})) {
  for (const value of values) {
    configs.push(JSON.stringify({ ...vbrawl, [key]: value }));
    configs.push(JSON.stringify({ ...pplus, [key]: value }));
  }
}
configs.push(
  JSON.stringify({
    ...vbrawl,
    launcher: { bundled: "Project+ Netplay Launcher.dol" },
    game_id: "ID-Project+ Netplay Launcher",
  }),
);
configs.push(JSON.stringify({ ...vbrawl, launcher: { bundled: "a.b.c" }, game_id: "ID-a.b" }));
configs.push(JSON.stringify({ ...vbrawl, launcher: { bundled: "a." }, game_id: "ID-a." }));
const configResults = configs.map((text) => ({
  text,
  game: attempt(() => parseGameConfig(text)),
  pplus: attempt(() => parsePPlusGameConfig(text)),
}));

const hashes = [
  { launcher: "launcher code", cardSha256: "ab".repeat(32), discMd5: null, knownGoodDiscs: ["00".repeat(16)] },
  { launcher: "", cardSha256: "", discMd5: "00112233445566778899aabbccddeeff", knownGoodDiscs: [] },
  {
    launcher: "x",
    cardSha256: "zz12",
    discMd5: "0g",
    knownGoodDiscs: ["1", "123", "ffeeddccbbaa99887766554433221100"],
  },
].map((input) => ({
  input,
  result: gameHashes({ ...input, launcher: Buffer.from(input.launcher) }),
}));

const releases = [undefined, "", "v1.0.0", "1.0.0", "v1.0.0-beta", "vv1.0.0", "v1.0.1", "V1.0.0", "v1.0.0\n"];
const releaseResults = releases.map((release) => ({
  release: release ?? null,
  disc: discInGameHash(release),
  codes: codesHashing(release),
}));

const queueJoins = [
  queueJoinRequest("project-plus", { gameHash: "a", acceptedGameHashes: [] }, 2, {
    input_delay_mode: "safe",
    rollback_window_override: 4,
    frame_boundary: 1,
    controller_type: "wiimote",
    controller_tag: "tag",
    controller_profile: "p",
  }),
  queueJoinRequest("brawl", { gameHash: "b", acceptedGameHashes: ["c", "d"] }, 4, {
    input_delay_mode: "safe",
    frame_boundary: 5,
    controller_type: "gamecube",
    controller_tag: "",
    controller_profile: "",
  }),
].map((request) => JSON.stringify(request));

const paths = {
  geckoCodes: "C:\\c.ini",
  card: "C:\\sd.raw",
  launcher: "C:\\l.dol",
  disc: "D:\\b.iso",
  nand: "C:\\nand",
  status: "C:\\s.json",
  replays: "C:\\r",
};
const ticketInputs = [
  {
    match,
    codes: "[Gecko]\r\nA\r\n",
    hashing: "lf" as const,
    saveReplays: true,
    music: undefined,
    delay: undefined,
    game: undefined,
    video: { backend: "D3D" as const, internalResolution: 1, aspectRatio: 5, fullscreen: false },
  },
  {
    match: { ...match, rollback_window_override: 7, input_delay_mode: ["aggressive"] },
    codes: null,
    hashing: "windows-1.0.0" as const,
    saveReplays: false,
    music: false,
    delay: 3,
    game: { gameId: "ID-x", replayName: "X", cardBytes: null, cardSha256: null },
    video: { backend: "Vulkan" as const, internalResolution: 2.5, aspectRatio: 0, fullscreen: true },
  },
  {
    match: { ...match, players: [match.players[0]], test_solo: true },
    codes: "",
    hashing: "windows-1.0.0" as const,
    saveReplays: true,
    music: true,
    delay: 0,
    game: undefined,
    video: { backend: "OGL" as const, internalResolution: 3, aspectRatio: 1, fullscreen: false },
  },
  {
    match,
    codes: "a\rb\r\n\r\r\n",
    hashing: "windows-1.0.0" as const,
    saveReplays: true,
    music: undefined,
    delay: null,
    game: { gameId: "ID-y", replayName: "Ünï", cardBytes: 702545920, cardSha256: "ff" },
    video: { backend: "D3D12" as const, internalResolution: 1, aspectRatio: 5, fullscreen: false },
  },
];
const tickets = ticketInputs.map((input) =>
  launchTicket({
    match: input.match as unknown as MatchFound,
    paths,
    video: input.video,
    geckoCodes: input.codes === null ? null : Buffer.from(input.codes, "latin1"),
    codesHashing: input.hashing,
    saveReplays: input.saveReplays,
    music: input.music,
    delay: input.delay,
    game: input.game,
  }),
);

// eslint-disable-next-line no-console
console.log(
  JSON.stringify(
    { events, statusResults, configResults, hashes, releaseResults, queueJoins, ticketInputs, paths, tickets },
    null,
    1,
  ),
);
