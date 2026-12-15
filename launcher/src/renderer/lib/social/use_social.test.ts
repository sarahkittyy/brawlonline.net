import type { SocialPlayer, SocialState } from "@social/types";
import { afterEach, describe, expect, it } from "vitest";

import { quietNow } from "../launcher_quiet";
import { holdOnlineList, useSocial } from "./use_social";

const player = (uid: string, main?: string): SocialPlayer => ({ uid, displayName: uid, connectCode: "ABCD#1", main });

const state = (online: SocialPlayer[], invites: SocialState["invites"] = []): SocialState => ({
  status: "online",
  you: "me",
  online,
  room: null,
  ignored: [],
  conversations: {},
  invites,
  friends: { loaded: true, friends: [], incoming: [], outgoing: [] },
  requestPopups: [],
});

/** As the main process sends it: every object new. */
const sent = (s: SocialState) => useSocial.getState().setState(structuredClone(s));

afterEach(() => {
  holdOnlineList(false);
  useSocial.setState({ state: state([]), tabs: [] });
});

describe("the social state from the main process", () => {
  it("keeps the objects of what did not change, so only a changed player's row draws again", () => {
    sent(state([player("a", "fox"), player("b", "ike")]));
    const before = useSocial.getState().state.online;
    sent(state([player("a", "fox"), player("b", "wolf")]));
    const after = useSocial.getState().state.online;
    expect(after).not.toBe(before);
    expect(after[0]).toBe(before[0]);
    expect(after[1]).not.toBe(before[1]);
    expect(after[1].main).toBe("wolf");
    // Nothing changed at all: the same list.
    sent(state([player("a", "fox"), player("b", "wolf")]));
    expect(useSocial.getState().state.online).toBe(after);
  });

  it("holds the online list while the launcher is quiet, the rest coming in, and shows the latest list after", () => {
    sent(state([player("a")]));
    const shown = useSocial.getState().state.online;
    holdOnlineList(true);
    sent(state([player("a"), player("b")], [{ id: "i1" } as SocialState["invites"][number]]));
    expect(useSocial.getState().state.online).toBe(shown);
    expect(useSocial.getState().state.invites).toHaveLength(1);
    holdOnlineList(false);
    expect(useSocial.getState().state.online.map((p) => p.uid)).toEqual(["a", "b"]);
  });

  it("does not hold a list across a reconnect", () => {
    sent(state([player("a")]));
    holdOnlineList(true);
    sent({ ...state([]), status: "reconnecting" });
    expect(useSocial.getState().state.online).toEqual([]);
  });
});

describe("the parts of the social state that changed (social_stateChanged)", () => {
  it("go over the state shown, which keeps the objects of the parts that did not come", () => {
    sent(state([player("a")], []));
    const before = useSocial.getState().state;
    useSocial.getState().applyChanges(structuredClone({ online: [player("a"), player("b")] }));
    const after = useSocial.getState().state;
    expect(after.online.map((p) => p.uid)).toEqual(["a", "b"]);
    expect(after.online[0]).toBe(before.online[0]);
    expect(after.friends).toBe(before.friends);
    expect(after.conversations).toBe(before.conversations);
  });

  it("while the online list is held, go over the latest list, which shows once it is let go", () => {
    sent(state([player("a")]));
    holdOnlineList(true);
    useSocial.getState().applyChanges(structuredClone({ online: [player("a"), player("b")] }));
    expect(useSocial.getState().state.online.map((p) => p.uid)).toEqual(["a"]);
    // A change of another part keeps the held list, and the latest one under it.
    useSocial.getState().applyChanges(structuredClone({ ignored: ["x"] }));
    expect(useSocial.getState().state.ignored).toEqual(["x"]);
    expect(useSocial.getState().state.online.map((p) => p.uid)).toEqual(["a"]);
    holdOnlineList(false);
    expect(useSocial.getState().state.online.map((p) => p.uid)).toEqual(["a", "b"]);
  });
});

describe("the launcher's quiet", () => {
  it("is quiet with a game open and the window not focused, or the window hidden", () => {
    expect(quietNow(true, false, false)).toBe(true);
    expect(quietNow(true, true, false)).toBe(false);
    expect(quietNow(false, false, false)).toBe(false);
    expect(quietNow(false, true, true)).toBe(true);
  });
});
