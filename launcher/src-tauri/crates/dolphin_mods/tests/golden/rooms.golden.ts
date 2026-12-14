/* eslint-disable */
// search_room.ts and known_builds.ts: which room a search moves to, the slots a search's room
// closes, and the names of known discs and mods.
import { emit, pick, rng } from "./_support";

import { KNOWN_DISCS, KNOWN_MODS, knownDiscName, knownModName } from "../../../../../src/dolphin/mods/known_builds";
import { isLoneSearchRoom, roomIsExact, searchMoveTarget, searchRoomSlotsToClose } from "../../../../../src/dolphin/mods/search_room";

const random = rng(3);
const out: Record<string, unknown> = {};

const codes = ["AAAA", "BBBB", "CCCC", "aaaa", "ZZZZ", "Ä", "😀", "", "AAAB", "ÿ", "Ａ"];
const builds = [
  { hash: "h1", disc: "d", sd: "card" },
  { hash: "h1", disc: "d", sd: "" },
  { hash: "h1", disc: "", sd: "card" },
  { hash: "h1", sd: "card" },
  { hash: "h1", disc: "d" },
  { hash: "h2", disc: "d", sd: "card" },
  { hash: "h1", disc: "d", sd: "other" },
];
const rooms = Array.from({ length: 30 }, () => ({
  code: pick(random, codes),
  build: random() < 0.6 ? builds[0] : pick(random, builds),
  players: pick(random, [1, 1, 1, 2, 0]),
  open: pick(random, [2, 2, 2, 4, 3]),
}));
const moves = [];
for (let i = 0; i < 80; i++) {
  const own = pick(random, rooms);
  const list = rooms.filter(() => random() < 0.4);
  const target = searchMoveTarget(own, list);
  moves.push({ own, list, target: target ? list.indexOf(target) : null });
}
out.moves = moves;
out.exact = builds.flatMap((b) => [{ hash: "h1", sd: "card" }, { hash: "h1", sd: "" }].map((id) => ({ build: b, id, exact: roomIsExact(b, id) })));
out.lone = [0, 1, 2, 3].flatMap((p) => [1, 2, 4].map((o) => ({ players: p, open: o, lone: isLoneSearchRoom({ players: p, open: o }) })));
const slotCases = [];
for (let i = 0; i < 60; i++) {
  const n = 1 + Math.floor(random() * 4);
  const order = [1, 2, 3, 4].sort(() => random() - 0.5).slice(0, n);
  const slots = order.map((slot) => ({
    slot,
    open: random() < 0.7,
    ...(random() < 0.3 ? { player: { displayName: "p", connectCode: "X#1", controller: "gc", connected: true } } : {}),
  }));
  const room = { host: pick(random, [1, 2, 3]), you: pick(random, [1, 2]), slots };
  slotCases.push({ room, close: searchRoomSlotsToClose(room) });
}
out.slots = slotCases;
out.known = [...Object.keys(KNOWN_DISCS), ...Object.keys(KNOWN_MODS), "", "x", "0".repeat(40)].map((k) => ({ key: k, disc: knownDiscName(k), mod: knownModName(k) }));
out.knownNull = [knownDiscName(null), knownModName(undefined)];
emit(out);
