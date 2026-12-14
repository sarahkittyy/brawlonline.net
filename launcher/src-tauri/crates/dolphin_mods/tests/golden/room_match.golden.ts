/* eslint-disable */
// room_match.ts: which of the player's games plays a room, and a disc's label.
import { emit, pick, rng } from "./_support";

import { BRAWL_NTSC_U_DISC } from "../../../../../src/dolphin/brawl_disc";
import { discLabel, matchRoom } from "../../../../../src/dolphin/mods/room_match";

const random = rng(67);

const DISCS = ["d".repeat(40), "e".repeat(40), BRAWL_NTSC_U_DISC];
const CARDS = ["5".repeat(64), "6".repeat(64), "7".repeat(64)];
const HASHES = ["h".repeat(64), "a".repeat(64), "b".repeat(64), "c".repeat(64)];
const GAMES = ["RSBE01", "RSBJ01", "RZDE01", "", null];

function makeBuild(i: number): any {
  const b: any = {
    id: `b${i}`,
    name: `Build ${i}`,
    discPath: `/games/${i}.iso`,
    launcherPath: pick(random, [null, `/games/${i}.dol`]),
    sdPath: pick(random, [null, null, "", `/games/${i}.raw`, `/games/${i}.raw`, `/games/${i}.raw`]),
    hash: pick(random, [...HASHES, null, `x${i}`.padEnd(64, "0"), `y${i}`.padEnd(64, "0")]),
    hashKey: "k",
  };
  const parts = random();
  if (parts < 0.85) {
    b.parts = { disc: pick(random, DISCS), launcher: pick(random, [null, "l".repeat(64)]), sd: random() < 0.5 };
    const card = random();
    if (card < 0.7) b.parts.sdCard = pick(random, CARDS);
    else if (card < 0.85) b.parts.sdCard = null;
  } else if (parts < 0.92) {
    b.parts = null;
  }
  const game = random();
  if (game < 0.85) b.gameId = pick(random, GAMES);
  const rev = random();
  if (rev < 0.6) b.revision = pick(random, [0, 1, 2]);
  else if (rev < 0.7) b.revision = null;
  const builtIn = random();
  if (builtIn < 0.25) b.builtIn = true;
  else if (builtIn < 0.3) b.builtIn = false;
  return b;
}

function makeRoom(): any {
  const room: any = { hash: pick(random, [...HASHES, "x1".padEnd(64, "0"), "y2".padEnd(64, "0")]), name: "Room" };
  const d = random();
  if (d < 0.8) room.disc = pick(random, DISCS);
  else if (d < 0.9) room.disc = "";
  const l = random();
  if (l < 0.85) room.discLabel = pick(random, ["RSBE01 Rev 1", "RSBE01", "RZDE01 Rev 0", "RSBJ01 Rev 2", "", " RSBE01", "RSBE01  Rev 1"]);
  const s = random();
  if (s < 0.75) room.sd = pick(random, CARDS);
  else if (s < 0.95) room.sd = "";
  return room;
}

const view = (m: ReturnType<typeof matchRoom>) => ({
  build: m.build ? m.build.id : null,
  joinable: m.joinable,
  disc: m.disc,
  sd: m.sd,
  hasParts: m.hasParts,
  discOnly: m.discOnly ?? "absent",
  choices: m.choices.map((b) => b.id),
  sure: m.sure,
});

const cases: unknown[] = [];
for (let i = 0; i < 1500; i++) {
  const n = Math.floor(random() * 6);
  const builds = Array.from({ length: n }, (_, j) => makeBuild(j));
  const room = makeRoom();
  const alone = random();
  // discAlone: absent, or a disc's hash (some discs only).
  const map: Record<string, string> | null = alone < 0.4 ? null : {};
  if (map) {
    for (const d of DISCS) if (random() < 0.7) map[d] = pick(random, [room.hash, ...HASHES]);
  }
  const chosenId = pick(random, [undefined, undefined, null, "", "gone", ...builds.map((b) => b.id)]);
  const m = matchRoom(room, builds, map ? (disc: string) => map[disc] : undefined, chosenId);
  cases.push({ room, builds, discAlone: map, chosenId: chosenId ?? null, match: view(m) });
}

const labels = cases.flatMap((c: any) => c.builds.map((b: any) => ({ build: b, label: discLabel(b) }))).slice(0, 400);
emit({ cases, labels });
