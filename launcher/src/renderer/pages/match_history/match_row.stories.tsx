import type { MatchHistoryItem, MatchHistoryPlayer } from "@/services/backend/types";

import { MatchRow } from "./match_history_page";
import type { MatchSet } from "./match_sets";
import { condenseRoomRuns } from "./room_runs";

/** A server set with none of its games here. */
const setOf = (item: MatchHistoryItem): MatchSet => ({
  key: item.matchId,
  time: Date.parse(item.createdAt),
  item,
  games: [],
  replays: null,
});

export default {
  title: "pages/MatchHistory/MatchRow",
  argTypes: {},
};

const ME = "me";
const none = { ratingBefore: null, ratingAfter: null, ratingChange: null };
const p = (uid: string, name: string, code: string, extra: Partial<MatchHistoryPlayer> = {}): MatchHistoryPlayer => ({
  uid,
  displayName: name,
  connectCode: code,
  wins: 0,
  ...none,
  ...extra,
});
const base = { createdAt: "2026-10-11T02:00:00Z", status: "ASSIGNED", winner: null, endReason: null };

/**
 * Every kind of row: a ranked set, a Direct match and a room's 1v1, free-for-all and team battle. Each name
 * has the player's rank then before it (none: placing or never played Ranked) and opens their profile.
 */
const rows: MatchHistoryItem[] = [
  {
    ...base,
    matchId: "ranked",
    mode: "ranked",
    status: "COMPLETE",
    ranked: true,
    winner: ME,
    players: [
      p(ME, "Sarah", "SARA#123", {
        rank: { tier: "gold", division: 2 },
        wins: 2,
        ratingBefore: 1512.4,
        ratingAfter: 1528.1,
        ratingChange: 15.7,
      }),
      p("o", "Knuckles", "KNUX#9", {
        rank: { tier: "emerald", division: 3 },
        wins: 1,
        ratingBefore: 1540,
        ratingAfter: 1524.3,
        ratingChange: -15.7,
      }),
    ],
  },
  {
    ...base,
    matchId: "direct",
    mode: "direct",
    ranked: false,
    players: [
      p(ME, "Sarah", "SARA#123", { rank: { tier: "gold", division: 2 }, wins: 3 }),
      p("o", "Drsmsh", "DRSM#41", { wins: 2 }),
    ],
  },
  {
    ...base,
    matchId: "room-1v1",
    mode: "room",
    ranked: false,
    room: { code: "KFQB", mode: "1v1" },
    players: [
      p(ME, "Sarah", "SARA#123", { rank: { tier: "gold", division: 2 }, wins: 1, port: 1, place: 1 }),
      p("o", "Wario Fan", "WARI#7", { rank: { tier: "silver", division: 1 }, port: 3, place: 2 }),
    ],
  },
  {
    ...base,
    matchId: "room-ffa",
    mode: "room",
    ranked: false,
    room: { code: "TRZM", mode: "ffa" },
    players: [
      p("a", "Wario Fan", "WARI#7", { rank: { tier: "silver", division: 1 }, port: 1, place: 3 }),
      p(ME, "Sarah", "SARA#123", { rank: { tier: "gold", division: 2 }, port: 2, place: 2 }),
      p("b", "Ness", "NESS#12", { rank: { tier: "diamond", division: 3 }, wins: 1, port: 3, place: 1 }),
      p("c", "ネス", "NESU#3", { port: 4, place: null }),
    ],
  },
  {
    ...base,
    matchId: "room-teams",
    mode: "room",
    ranked: false,
    room: { code: "PLNX", mode: "teams" },
    players: [
      p("a", "Wario Fan", "WARI#7", { rank: { tier: "silver", division: 1 }, port: 1, team: 0, place: 2 }),
      p(ME, "Sarah", "SARA#123", { rank: { tier: "gold", division: 2 }, wins: 1, port: 2, team: 1, place: 1 }),
      p("b", "Ness", "NESS#12", { rank: { tier: "diamond", division: 3 }, port: 3, team: 0, place: 2 }),
      p("c", "Lucas", "LUCA#5", { rank: { tier: "legendary", division: null }, wins: 1, port: 4, team: 1, place: 1 }),
    ],
  },
];

export const AllModes = () => (
  <div style={{ width: 720 }}>
    {rows.map((m) => (
      <MatchRow key={m.matchId} set={setOf(m)} me={{ uid: ME }} myUid={ME} />
    ))}
  </div>
);

/** A narrow page (the container query under 700 px): the tiles go under the row and the names have the room. */
export const Narrow = () => (
  <div style={{ width: 420, containerType: "inline-size" }}>
    {rows.map((m) => (
      <MatchRow key={m.matchId} set={setOf(m)} me={{ uid: ME }} myUid={ME} />
    ))}
  </div>
);

/** A room's games in a row with the same players, as one row each (bug report #387): a 1v1 run and a free-for-all run. */
const runs = condenseRoomRuns(
  [5, 4, 3, 2, 1]
    .flatMap((n): MatchHistoryItem[] => [
      {
        ...base,
        createdAt: `2026-11-27T05:${10 + n * 3}:00Z`,
        matchId: `duel-${n}`,
        mode: "room",
        ranked: false,
        room: { code: "FXDC", mode: "1v1" },
        players: [
          p("o", "tvet", "TVET#618", { rank: { tier: "gold", division: 2 }, wins: n === 2 ? 0 : 1, port: 1 }),
          p(ME, "Sarah", "SARA#123", { rank: { tier: "gold", division: 2 }, wins: n === 2 ? 1 : 0, port: 2 }),
        ],
      },
    ])
    .concat(
      [3, 2, 1].map((n) => ({
        ...base,
        createdAt: `2026-11-26T22:${10 + n * 4}:00Z`,
        matchId: `ffa-${n}`,
        mode: "room",
        ranked: false,
        room: { code: "TRZM", mode: "ffa" },
        players: [
          p("a", "Wario Fan", "WARI#7", { wins: n === 3 ? 1 : 0, port: 1, place: n === 3 ? 1 : 2 }),
          p(ME, "Sarah", "SARA#123", { wins: n === 3 ? 0 : 1, port: 2, place: n === 3 ? 2 : 1 }),
          p("b", "Ness", "NESS#12", { port: 3, place: 3 }),
        ],
      })),
    ),
);

export const RoomRuns = () => (
  <div style={{ width: 720 }}>
    {runs.map((m) => (
      <MatchRow key={m.matchId} set={setOf(m)} me={{ uid: ME }} myUid={ME} />
    ))}
  </div>
);

/** A room with random teams: the same four game after game, one row with everyone's wins. */
const randomTeams = condenseRoomRuns(
  [
    ["a", "b"],
    [ME, "c"],
    ["a", "c"],
    [ME, "a"],
  ].map((winners, i): MatchHistoryItem => {
    const player = (uid: string, name: string, code: string, port: number) => {
      const won = winners.includes(uid);
      return p(uid, name, code, { wins: won ? 1 : 0, port, team: won ? 0 : 1, place: won ? 1 : 2 });
    };
    return {
      ...base,
      createdAt: `2026-12-30T23:${40 - i * 4}:00Z`,
      matchId: `random-${i}`,
      mode: "room",
      ranked: false,
      room: { code: "PLNX", mode: "teams" },
      players: [
        player("a", "Wario Fan", "WARI#7", 1),
        player(ME, "Sarah", "SARA#123", 2),
        player("b", "Ness", "NESS#12", 3),
        player("c", "Lucas", "LUCA#5", 4),
      ],
    };
  }),
);

export const RandomTeams = () => (
  <div style={{ width: 720 }}>
    {randomTeams.map((m) => (
      <MatchRow key={m.matchId} set={setOf(m)} me={{ uid: ME }} myUid={ME} />
    ))}
  </div>
);
