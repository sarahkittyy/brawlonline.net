import type { Tournament } from "@accounts/tournament_types";
import type { LiveGameEntry } from "@spectate/types";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { setRoomJoiner } from "@/lib/social/join_room";

import { tournamentApi } from "./api";
import { liveGameOf, playSet } from "./play";
import { useTournaments } from "./use_tournaments";

const view = (room: string | null) =>
  ({
    code: "BCDFGH",
    now: 0,
    events: [{ event: 1, settings: {}, you: { set: { id: 3, room } } }],
  } as unknown as Tournament);

describe("Play on a called set", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.spyOn(tournamentApi, "set").mockResolvedValue(view("KLMN"));
  });
  afterEach(() => {
    setRoomJoiner(undefined);
    useTournaments.getState().clear();
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it("counts as being there once the game took the room, not before", async () => {
    useTournaments.getState().put(view("KLMN"));
    setRoomJoiner(async () => false);
    expect(await playSet("BCDFGH", 1, 3)).toBe(false);
    expect(tournamentApi.set).not.toHaveBeenCalled();
    setRoomJoiner(async (code) => code === "KLMN");
    expect(await playSet("BCDFGH", 1, 3)).toBe(true);
    expect(tournamentApi.set).toHaveBeenCalledWith("BCDFGH", 1, 3, { do: "answer" });
  });

  it("says so when the set gets no room", async () => {
    vi.spyOn(tournamentApi, "get").mockResolvedValue(view(null));
    useTournaments.getState().put(view(null));
    const played = expect(playSet("BCDFGH", 1, 3)).rejects.toThrow("Can't reach the server right now.");
    await vi.advanceTimersByTimeAsync(10_000);
    await played;
    expect(tournamentApi.set).not.toHaveBeenCalled();
  });
});

describe("a set's game on the Spectate list", () => {
  const listed = (tournament?: { code: string; event: number; set: number }) =>
    [{ game: { state: "playing" }, players: [{ uid: "a" }, { uid: "b" }], tournament }] as unknown as LiveGameEntry[];

  it("is the one listed as that set's, not another its two players are in", () => {
    const of = { code: "ABCDEF", event: 1, set: 0 };
    expect(liveGameOf(listed(of), ["a", "b"], of)).toBeDefined();
    expect(liveGameOf(listed(of), ["a", "b"], { ...of, event: 2 })).toBeUndefined();
    // An older server does not say whose it is.
    expect(liveGameOf(listed(), ["a", "b"], of)).toBeDefined();
    expect(liveGameOf(listed(), ["a", "c"], of)).toBeUndefined();
  });
});
