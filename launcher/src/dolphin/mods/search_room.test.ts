import { describe, expect, it } from "vitest";

import type { SearchRoom } from "./search_room";
import { isLoneSearchRoom, roomIsExact, searchMoveTarget } from "./search_room";

const DISC = "d".repeat(40);
const HASH = "a".repeat(64);
const room = (code: string, players: number, open: number, sd = "card", hash = HASH): SearchRoom => ({
  code,
  build: { hash, disc: DISC, sd },
  players,
  open,
});

describe("a search's rooms", () => {
  it("match only the very same build and card", () => {
    expect(roomIsExact({ hash: HASH, disc: DISC, sd: "card" }, { hash: HASH, sd: "card" })).toBe(true);
    expect(roomIsExact({ hash: HASH, disc: DISC, sd: "other" }, { hash: HASH, sd: "card" })).toBe(false);
    expect(roomIsExact({ hash: "b".repeat(64), disc: DISC, sd: "card" }, { hash: HASH, sd: "card" })).toBe(false);
    expect(roomIsExact({ hash: HASH, disc: DISC, sd: "" }, { hash: HASH, sd: "" })).toBe(true);
    // A room from a launcher that does not say its parts.
    expect(roomIsExact({ hash: HASH }, { hash: HASH, sd: "" })).toBe(false);
  });

  it("are the rooms for two a player waits in alone", () => {
    expect(isLoneSearchRoom({ players: 1, open: 2 })).toBe(true);
    expect(isLoneSearchRoom({ players: 2, open: 2 })).toBe(false);
    // A room someone created (four seats), or one still closing its slots.
    expect(isLoneSearchRoom({ players: 1, open: 4 })).toBe(false);
    expect(isLoneSearchRoom({ players: 1, open: 3 })).toBe(false);
  });

  it("make two searches waiting alone one room: the one with the later code moves", () => {
    const a = room("AAAA", 1, 2);
    const b = room("BBBB", 1, 2);
    expect(searchMoveTarget(b, [a, b])?.code).toBe("AAAA");
    expect(searchMoveTarget(a, [a, b])).toBeNull();
    // Of several, the first by code: every later one goes to the same room.
    const c = room("CCCC", 1, 2);
    expect(searchMoveTarget(c, [b, c, a])?.code).toBe("AAAA");
  });

  it("move only to another search's room of exactly their game, waiting alone", () => {
    const own = room("ZZZZ", 1, 2);
    expect(searchMoveTarget(own, [room("AAAA", 1, 2, "another-card")])).toBeNull();
    expect(searchMoveTarget(own, [room("AAAA", 1, 2, "card", "b".repeat(64))])).toBeNull();
    expect(searchMoveTarget(own, [room("AAAA", 2, 2)])).toBeNull();
    // A room someone created stays theirs: no search moves into it by itself.
    expect(searchMoveTarget(own, [room("AAAA", 1, 4)])).toBeNull();
    // Not while this room is not alone, or still has its other slots open.
    expect(searchMoveTarget(room("ZZZZ", 2, 2), [room("AAAA", 1, 2)])).toBeNull();
    expect(searchMoveTarget(room("ZZZZ", 1, 4), [room("AAAA", 1, 2)])).toBeNull();
  });
});
