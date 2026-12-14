/**
 * common/badges.ts, for src/badges.rs:
 *   node src-tauri/tools/golden/run.js src-tauri/crates/common/tests/golden/badges.golden.ts > src-tauri/crates/common/tests/golden/badges.json
 *
 * No label here is cut through a surrogate pair at 60: a Rust string cannot hold half of one.
 */
import { BADGE_PLACES, badgesFor, isIconId, MAX_BADGES, parseBadges } from "@common/badges";

import { printGolden, seededRandom } from "./_lines";

const random = seededRandom(0xbad9e5);
const pick = <T>(items: readonly T[]): T => items[Math.floor(random() * items.length)];

const ID = "0123456789abcdef0123";
const ID2 = "ffffffffffffffffffff";

const ICONS: unknown[] = [
  ID,
  ID2,
  "00000000000000000000",
  ID.toUpperCase(),
  "0123456789abcdef012",
  "0123456789abcdef01234",
  "0123456789abcdef012g",
  `${ID}\n`,
  `\n${ID}`,
  ` ${ID}`,
  "../../v1/me00000000",
  "٠١٢٣٤٥٦٧٨٩٠١٢٣٤٥٦٧٨٩",
  "０１２３４５６７８９０１２３４５６７８９",
  "",
  "nope",
  null,
  0,
  1e19,
  true,
  [ID],
  { id: ID },
  [],
  {},
];

const LABELS: unknown[] = [
  "Dev",
  "",
  " ",
  "Tournament organiser",
  "a".repeat(59),
  "a".repeat(60),
  "a".repeat(61),
  "a".repeat(200),
  "ね".repeat(70),
  "😀".repeat(30),
  "😀".repeat(31),
  `${"é".repeat(58)}😀😀`,
  0,
  1,
  true,
  null,
  ["Dev"],
  { text: "Dev" },
];

const PLACES: unknown[] = [
  [],
  ["chat"],
  ["chat", "spectate"],
  ["spectate"],
  [...BADGE_PLACES],
  [...BADGE_PLACES].reverse(),
  ["chat", "chat", "rooms"],
  ["Chat", "CHAT", " chat", "chat "],
  ["profile", 0, null, true, ["chat"], { place: "chat" }, "hover"],
  "chat",
  { 0: "chat", length: 1 },
  null,
  0,
  true,
];

function randomBadge(): unknown {
  const roll = random();
  if (roll < 0.12) {
    return pick<unknown>([null, 0, 7, "", ID, true, false, [], [ID], [{ icon: ID }], {}]);
  }
  const badge: Record<string, unknown> = {};
  // The server's key order is not the launcher's: the checked badge has its own.
  const keys = pick([
    ["icon", "label", "places"],
    ["places", "label", "icon"],
    ["label", "icon"],
    ["icon"],
    ["icon", "places"],
    ["label", "places"],
    ["icon", "label", "places", "extra"],
  ]);
  for (const key of keys) {
    if (key === "icon") {
      badge.icon = random() < 0.8 ? pick([ID, ID2]) : pick(ICONS);
    } else if (key === "label") {
      badge.label = pick(LABELS);
    } else if (key === "places") {
      badge.places = pick(PLACES);
    } else {
      badge.extra = "kept out";
    }
  }
  return badge;
}

const LISTS: unknown[] = [
  null,
  0,
  "",
  ID,
  {},
  { icon: ID },
  { 0: { icon: ID }, length: 1 },
  [],
  [null],
  [{ icon: "nope" }],
  [{ icon: ID, label: "Dev", places: ["chat", "spectate"] }, { icon: "x" }, null, { icon: ID }],
  Array.from({ length: 20 }, () => ({ icon: ID })),
  // Eight bad ones use up the eight places.
  [...Array.from({ length: 8 }, () => ({ icon: "x" })), { icon: ID }],
  [...Array.from({ length: 7 }, () => ({ icon: "x" })), { icon: ID }, { icon: ID2 }],
  ...ICONS.map((icon) => [{ icon }]),
  ...LABELS.map((label) => [{ icon: ID, label }]),
  ...PLACES.map((places) => [{ icon: ID, places }]),
];
while (LISTS.length < 260) {
  const length = Math.floor(random() * 12);
  LISTS.push(Array.from({ length }, randomBadge));
}

printGolden({
  constants: [{ BADGE_PLACES, MAX_BADGES }],
  isIconId: ICONS.map((v) => ({ v, out: isIconId(v) })),
  parseBadges: LISTS.map((v) => {
    const out = parseBadges(v);
    return {
      v,
      out: out ?? null,
      badgesFor: Object.fromEntries(BADGE_PLACES.map((place) => [place, badgesFor(out, place)])),
    };
  }),
});
