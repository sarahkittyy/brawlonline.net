import type { EventYou, Tournament, TournamentEvent } from "@accounts/tournament_types";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { tournamentApi } from "@/lib/tournaments/api";
import type { GameNeed } from "@/lib/tournaments/game_ready";

import { lineOf } from "./game_needed";
import type { EventContext } from "./shared";
import { YouStrip } from "./you_strip";

vi.mock("@/lib/tournaments/game_ready", () => ({ useGameNeed: () => null }));
vi.mock("@/lib/dolphin/use_play", () => ({ usePlayDialogs: () => vi.fn() }));
vi.mock("@/lib/games/use_games", () => ({ installGame: vi.fn() }));
vi.mock("@/lib/tournaments/other_games", () => ({ useEventStanding: () => ({ mods: null, checked: false }) }));
vi.mock("@/lib/tournaments/play", () => ({ playSet: vi.fn(), useInSetRoom: () => false }));
vi.mock("./player_picker", () => ({
  PlayerPicker: ({ onPick }: { onPick: (p: { uid: string }) => void }) => (
    <button type="button" onClick={() => onPick({ uid: "zed" })}>
      pick zed
    </button>
  ),
}));
vi.mock("./event_game", () => ({ EventGameChips: () => null }));

const member = (uid: string) => ({ uid, displayName: uid, connectCode: `${uid.toUpperCase()}#1`, checkedIn: false });
const strip = (over: Partial<TournamentEvent>, you: Partial<EventYou>, whole = true) => {
  const entry = { id: 1, seed: 1, whole, checkedIn: false, place: null, out: false, members: [member("amy")] };
  const alone = { ...entry, id: 2, whole: false, members: [member("bo")] };
  const event = {
    event: 1,
    name: "Singles",
    state: "registration",
    settings: { players: 1, format: { type: "single-elimination", thirdPlace: false } },
    entries: [entry, alone],
    bracket: null,
    you: { entry: 1, checkedIn: false, set: null, next: null, askedBy: [], asking: [], note: null, ...you },
    ...over,
  } as unknown as TournamentEvent;
  const tournament = { code: "BCDFGH", events: [event], you: null } as unknown as Tournament;
  const ctx = { tournament, event, uid: "amy", skew: 0, role: null, entryById: new Map([[1, entry]]) };
  render(<YouStrip ctx={ctx as unknown as EventContext} onOpen={vi.fn()} onEntrants={vi.fn()} />);
};

describe("a player's strip", () => {
  beforeEach(() => {
    vi.spyOn(tournamentApi, "player").mockResolvedValue({ code: "BCDFGH", now: 0, events: [] } as never);
  });
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it("tells entered from checked in during check-in, and that check-in is needed", () => {
    strip({ state: "check-in" }, {});
    expect(screen.queryByText("Entered")).toBeNull();
    expect(screen.getByText("Not checked in")).toBeTruthy();
    expect(screen.getByText("You're out at the start if you don't.")).toBeTruthy();
    fireEvent.click(screen.getByTestId("strip-check-in"));
    expect(tournamentApi.player).toHaveBeenCalledWith("BCDFGH", 1, "amy", { do: "check-in" });
    cleanup();
    strip({ state: "check-in" }, { checkedIn: true });
    expect(screen.getByText("Checked in")).toBeTruthy();
    expect(screen.queryByTestId("strip-check-in")).toBeNull();
  });

  it("asks before leaving", async () => {
    strip({}, {});
    fireEvent.click(screen.getByText("Leave"));
    expect(tournamentApi.player).not.toHaveBeenCalled();
    expect(screen.getByText("Leave Singles?")).toBeTruthy();
    expect(screen.queryByText("You'll be disqualified.")).toBeNull();
    fireEvent.click(screen.getAllByText("Leave").pop()!);
    await waitFor(() => expect(tournamentApi.player).toHaveBeenCalledWith("BCDFGH", 1, "amy", { do: "leave" }));
  });

  it("lets a player out of a running event, saying what it does, and not once they are out", () => {
    const set = { id: 0, side: "winners", round: 1, from: [{ seed: 1 }, { seed: 2 }], entries: [1, null] };
    const running = { state: "running", bracket: { sets: [set] } } as unknown as Partial<TournamentEvent>;
    strip(running, { next: { id: 0, slot: 0, waitsFor: [] } });
    fireEvent.click(screen.getByText("Leave"));
    expect(screen.getByText("You'll be disqualified.")).toBeTruthy();
    cleanup();
    strip(running, {});
    expect(screen.queryByText("Leave")).toBeNull();
  });

  it("says a doubles player needs a partner, and asks anyone or one who has none", () => {
    strip(
      { settings: { players: 2, format: { type: "single-elimination", thirdPlace: false } } as never },
      { asked: [{ uid: "cy", displayName: "cy" }], asking: ["cy"] },
      false,
    );
    expect(screen.getByText("You're out at the start without one.")).toBeTruthy();
    fireEvent.click(screen.getByText("Find a partner"));
    // Asked before they entered: still listed by name.
    expect(screen.getByText("cy")).toBeTruthy();
    fireEvent.click(screen.getByText("pick zed"));
    expect(tournamentApi.player).toHaveBeenLastCalledWith("BCDFGH", 1, "amy", { do: "enter", partner: "zed" });
  });
});

describe("what is missing to play an event", () => {
  const says = (need: GameNeed) => {
    const { text, act } = lineOf(need);
    return [text, act];
  };
  it("names it, with the way to get it", () => {
    expect(says({ kind: "disc", chosen: false })).toEqual([
      "No Brawl disc image set. Choose one in Settings > Game.",
      "Settings",
    ]);
    const cobalt = { kind: "download", name: "Cobalt", catalogId: "cobalt-x" } as const;
    expect(says({ ...cobalt, download: { kind: "needed", bytes: 1 } })).toEqual(["Download Cobalt?", "Download"]);
    expect(says({ ...cobalt, download: { kind: "running", fill: 0.426 } })).toEqual(["Cobalt: 42%", undefined]);
    expect(says({ kind: "other", name: "REX 0.5", hash: "abcd1234" })).toEqual([
      "You don't have this game: REX 0.5 (abcd1234).",
      "Manage Other Games",
    ]);
  });
});
