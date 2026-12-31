import type { SocialPlayer, SocialState } from "@social/types";
import { afterEach, describe, expect, it } from "vitest";

import { installSavedTabs, parseSavedTabs } from "./saved_tabs";
import { useSocial } from "./use_social";

const player = (uid: string, displayName: string): SocialPlayer => ({ uid, displayName, connectCode: "ABCD#1" });

const state = (you: string | undefined, online: SocialPlayer[] = []): SocialState => ({
  status: you ? "online" : "off",
  you,
  online,
  room: null,
  ignored: [],
  conversations: {},
  invites: [],
  friends: { loaded: true, friends: [], incoming: [], outgoing: [] },
  requestPopups: [],
});

class MemoryStorage implements Storage {
  private m = new Map<string, string>();
  get length() {
    return this.m.size;
  }
  clear() {
    this.m.clear();
  }
  getItem(k: string) {
    return this.m.get(k) ?? null;
  }
  key(i: number) {
    return [...this.m.keys()][i] ?? null;
  }
  removeItem(k: string) {
    this.m.delete(k);
  }
  setItem(k: string, v: string) {
    this.m.set(k, v);
  }
}

let stop: (() => void) | undefined;
afterEach(() => {
  stop?.();
  stop = undefined;
});

/** A launcher start: nothing up, no account yet, then the saved tabs follow the social state. */
function start(storage: Storage) {
  stop?.();
  useSocial.setState({ state: state(undefined), tabs: [] });
  stop = installSavedTabs(storage);
}

describe("saved chat tabs", () => {
  it("reopens the account's tabs after a restart, open or minimized as they were", () => {
    const storage = new MemoryStorage();
    start(storage);
    const amy = player("amy", "Amy");
    useSocial.getState().setState(state("me", [amy]));
    const social = useSocial.getState();
    social.openTab("amy", true);
    // Bob is offline: only the tab remembers who he is.
    social.openTab("bob", false, player("bob", "Bob"));

    start(storage);
    expect(useSocial.getState().tabs).toEqual([]);
    useSocial.getState().setState(state("me"));
    const tabs = useSocial.getState().tabs;
    expect(tabs.map((t) => [t.uid, t.open, t.player?.displayName])).toEqual([
      ["amy", true, "Amy"],
      ["bob", false, "Bob"],
    ]);
    // Nothing was sent to Amy, so her window's minus still closes the tab.
    expect(tabs.map((t) => t.fresh === true)).toEqual([true, false]);

    // Closed stays closed.
    useSocial.getState().closeTab("amy");
    start(storage);
    useSocial.getState().setState(state("me"));
    expect(useSocial.getState().tabs.map((t) => t.uid)).toEqual(["bob"]);
  });

  it("keeps each account's tabs apart, and a tab a message opened first", () => {
    const storage = new MemoryStorage();
    start(storage);
    useSocial.getState().setState(state("me"));
    useSocial.getState().openTab("amy", true, player("amy", "Amy"));

    // Another account: its own (none), not mine.
    useSocial.getState().setState(state("other"));
    expect(useSocial.getState().tabs).toEqual([]);
    useSocial.getState().openTab("cat", true, player("cat", "Cat"));

    // Next start, a message opened Dan's tab before the account was known: it stays, after mine.
    start(storage);
    useSocial.getState().openTab("dan", false, player("dan", "Dan"));
    useSocial.getState().setState(state("me"));
    expect(useSocial.getState().tabs.map((t) => t.uid)).toEqual(["amy", "dan"]);
  });

  it("skips what doesn't parse", () => {
    expect(parseSavedTabs(null)).toEqual([]);
    expect(parseSavedTabs("{")).toEqual([]);
    expect(parseSavedTabs('{"uid":"a"}')).toEqual([]);
    expect(
      parseSavedTabs(
        JSON.stringify([
          { uid: "a", open: true, z: 2, player: { uid: "b", displayName: "B", connectCode: "X#1" } },
          { uid: "a", open: false, z: 3 },
          { uid: 5 },
          null,
          { uid: "c", open: "yes", z: "x" },
        ]),
      ),
    ).toEqual([
      { uid: "a", open: true, z: 2 },
      { uid: "c", open: false, z: 0 },
    ]);
  });
});
