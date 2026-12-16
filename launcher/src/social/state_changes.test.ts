import { describe, expect, it } from "vitest";

import { sameValue, stateChanges } from "./state_changes";
import type { SocialPlayer, SocialState } from "./types";

const player = (uid: string): SocialPlayer => ({ uid, displayName: uid, connectCode: "ABCD#1" });

const state = (online: SocialPlayer[]): SocialState => ({
  status: "online",
  you: "me",
  online,
  room: null,
  ignored: [],
  conversations: {},
  invites: [],
  friends: { loaded: true, friends: [], incoming: [], outgoing: [] },
  requestPopups: [],
});

describe("sameValue", () => {
  it("compares lists and plain objects by what they hold", () => {
    expect(sameValue({ a: [1, { b: "x" }] }, { a: [1, { b: "x" }] })).toBe(true);
    expect(sameValue({ a: [1, { b: "x" }] }, { a: [1, { b: "y" }] })).toBe(false);
    expect(sameValue([1, 2], [1, 2, 3])).toBe(false);
    expect(sameValue({ a: 1 }, { a: 1, b: undefined })).toBe(false);
    expect(sameValue({ a: undefined }, { b: undefined })).toBe(false);
    expect(sameValue(null, {})).toBe(false);
    expect(sameValue([], {})).toBe(false);
    expect(sameValue("1", 1)).toBe(false);
  });
});

describe("stateChanges", () => {
  it("is the whole state when nothing was sent yet", () => {
    const s = state([player("a")]);
    expect(stateChanges(null, s)).toEqual(s);
  });

  it("is only the parts whose value changed, though the client made new lists around the same entries", () => {
    const a = player("a");
    const before = state([a]);
    // As the social crate's social_client.rs `sync_online` makes it on a player's coming: a new online list, and new conversations and
    // invites around the same entries.
    const now = {
      ...before,
      online: [a, player("b")],
      conversations: { ...before.conversations },
      invites: [...before.invites],
    };
    expect(stateChanges(before, now)).toEqual({ online: [a, player("b")] });
    expect(stateChanges(now, { ...now })).toEqual({});
  });

  it("has a part that is gone as undefined", () => {
    const before = { ...state([]), modsRoom: null };
    const { modsRoom: _, ...now } = before;
    const changes = stateChanges(before, now);
    expect(Object.keys(changes)).toEqual(["modsRoom"]);
    expect(changes.modsRoom).toBeUndefined();
  });
});
