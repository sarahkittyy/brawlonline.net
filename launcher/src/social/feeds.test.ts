import { describe, expect, it } from "vitest";

import { applyFeedEvent, applyKeyed, applyPatch, diffFeed, diffKeyed as diffKeyedOfFeeds, roomListOf } from "./feeds";

const room = (code: string, players: number) => ({ code, players });

describe("feeds", () => {
  it("applies plain fields and gone ones", () => {
    const base = { online: 3, queues: { ranked: 1 }, yourRoom: { code: "AAAA" } };
    expect(applyPatch(base, { online: 4, yourRoom: null })).toEqual({ online: 4, queues: { ranked: 1 } });
    expect(base.online).toBe(3);
  });

  // The server's own patches (accounts feeds.rs tests).
  it("applies removes, updates and inserts by code", () => {
    const base = { rooms: [room("AAAA", 1), room("BBBB", 2), room("CCCC", 3)] };
    const patch = {
      rooms: { remove: ["BBBB"], update: [room("CCCC", 4)], insert: [{ at: 0, item: room("DDDD", 1) }] },
    };
    expect(applyPatch(base, patch).rooms).toEqual([room("DDDD", 1), room("AAAA", 1), room("CCCC", 4)]);
  });

  it("follows the order when one comes", () => {
    const base = { rooms: [room("AAAA", 1), room("BBBB", 2), room("CCCC", 3)] };
    const patch = {
      rooms: { remove: ["BBBB"], insert: [{ at: 1, item: room("EEEE", 0) }], order: ["CCCC", "EEEE", "AAAA"] },
    };
    expect(applyPatch(base, patch).rooms).toEqual([room("CCCC", 3), room("EEEE", 0), room("AAAA", 1)]);
  });

  it("takes a whole list", () => {
    expect(applyPatch({}, { modRooms: { all: [room("AAAA", 1)] } })).toEqual({ modRooms: [room("AAAA", 1)] });
  });

  /** A port of the server's diff_keyed, to check every kind of change applies back to the new list. */
  function diffKeyed(old: { id: string }[], next: { id: string }[]) {
    const oldAt = new Map(old.map((i, n) => [i.id, n]));
    const nextIds = new Set(next.map((i) => i.id));
    const d: Record<string, unknown[]> = {};
    const remove = old.filter((i) => !nextIds.has(i.id)).map((i) => i.id);
    const update: unknown[] = [];
    const insert: unknown[] = [];
    const kept: number[] = [];
    next.forEach((item, at) => {
      const j = oldAt.get(item.id);
      if (j === undefined) {
        insert.push({ at, item });
      } else {
        kept.push(j);
        if (JSON.stringify(old[j]) !== JSON.stringify(item)) {
          update.push(item);
        }
      }
    });
    if (remove.length) {
      d.remove = remove;
    }
    if (update.length) {
      d.update = update;
    }
    if (insert.length) {
      d.insert = insert;
    }
    if (kept.some((k, n) => n > 0 && kept[n - 1] > k)) {
      d.order = next.map((i) => i.id);
    }
    return d;
  }

  it("rebuilds many random lists", () => {
    let seed = 12345;
    const rand = (n: number) => {
      seed = (seed * 1103515245 + 12345) % 2 ** 31;
      return seed % n;
    };
    const make = () => {
      const ids = Array.from({ length: 16 }, (_, i) => String(i));
      for (let i = ids.length - 1; i > 0; i--) {
        const j = rand(i + 1);
        [ids[i], ids[j]] = [ids[j], ids[i]];
      }
      return ids.slice(0, rand(13)).map((id) => ({ id, v: rand(3) }));
    };
    for (let n = 0; n < 2000; n++) {
      const a = make();
      const b = make();
      expect(applyKeyed(a, diffKeyed(a, b), "id")).toEqual(b);
    }
  });

  it("makes the changes the server makes, which give the new list back", () => {
    // diff_keyed's own cases (accounts feeds.rs).
    const a = [room("AAAA", 1), room("BBBB", 2), room("CCCC", 3)];
    expect(
      diffKeyedOfFeeds(
        a,
        a.map((r) => ({ ...r })),
        "code",
      ),
    ).toBeUndefined();
    expect(diffKeyedOfFeeds(a, [room("DDDD", 1), room("AAAA", 1), room("CCCC", 4)], "code")).toEqual({
      remove: ["BBBB"],
      update: [room("CCCC", 4)],
      insert: [{ at: 0, item: room("DDDD", 1) }],
    });
    expect(diffKeyedOfFeeds(a, [room("CCCC", 3), room("AAAA", 1)], "code")).toEqual({
      remove: ["BBBB"],
      order: ["CCCC", "AAAA"],
    });
    expect(diffKeyedOfFeeds(a, [room("AAAA", 1), room("AAAA", 2)], "code")).toEqual({
      all: [room("AAAA", 1), room("AAAA", 2)],
    });

    // Whole lists: unchanged (a new copy, another updatedAt) is nothing; a field gone is null.
    const base = { online: 3, rooms: a, yourRoom: { code: "AAAA" }, updatedAt: "1" };
    expect(diffFeed(base, { ...base, rooms: a.map((r) => ({ ...r })), updatedAt: "2" })).toBeUndefined();
    expect(diffFeed(base, { online: 4, rooms: a, updatedAt: "1" })).toEqual({ online: 4, yourRoom: null });
    expect(diffFeed({ online: 1 }, { online: 1, games: [{ id: "x" }] })).toEqual({ games: { all: [{ id: "x" }] } });

    let seed = 777;
    const rand = (n: number) => {
      seed = (seed * 1103515245 + 12345) % 2 ** 31;
      return seed % n;
    };
    const make = () => {
      const list: Record<string, unknown> = { online: rand(4) };
      if (rand(2)) {
        list.yourRoom = { code: String(rand(3)) };
      }
      for (const [field, key] of [
        ["rooms", "code"],
        ["games", "id"],
      ]) {
        const ids = Array.from({ length: 12 }, (_, i) => String(i)).filter(() => rand(3) > 0);
        for (let i = ids.length - 1; i > 0; i--) {
          const j = rand(i + 1);
          [ids[i], ids[j]] = [ids[j], ids[i]];
        }
        list[field] = ids.map((id) => ({ [key]: id, v: rand(3) }));
      }
      return list;
    };
    for (let n = 0; n < 2000; n++) {
      const old = make();
      const next = make();
      const patch = diffFeed(old, next);
      expect(patch ? applyPatch(old, patch) : old).toEqual(next);
    }
  });

  it("reads full and patch events", () => {
    const full = applyFeedEvent(undefined, { type: "rooms", full: { online: 1, rooms: [] } });
    expect(full).toEqual({ online: 1, rooms: [] });
    expect(applyFeedEvent(undefined, { type: "rooms", patch: { online: 2 } })).toBeUndefined();
    expect(applyFeedEvent(full, { type: "rooms", patch: { online: 2 } })).toEqual({ online: 2, rooms: [] });
  });

  it("puts the friends' rooms first", () => {
    const list = roomListOf({ online: 2, rooms: [room("BBBB", 1)], friendRooms: [room("FFFF", 2)] });
    expect(list).toEqual({ online: 2, rooms: [room("FFFF", 2), room("BBBB", 1)] });
  });
});
