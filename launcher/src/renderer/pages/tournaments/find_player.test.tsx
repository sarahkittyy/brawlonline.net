import type { BracketSet, Entry, Tournament, TournamentEvent } from "@accounts/tournament_types";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { tournamentPlayers } from "@/lib/tournaments/find_player";

import { FindPlayer } from "./find_player";
import { PlayerPanel } from "./player_panel";
import type { EventContext } from "./shared";

const entry = (id: number, uids: string[], over: Partial<Entry> = {}): Entry => ({
  id,
  seed: id,
  whole: true,
  checkedIn: true,
  place: null,
  out: false,
  members: uids.map((uid) => ({ uid, displayName: uid, connectCode: `${uid.toUpperCase()}#1`, checkedIn: true })),
  ...over,
});
const set = (id: number, entries: BracketSet["entries"], over: Partial<BracketSet>): BracketSet => ({
  id,
  side: "winners",
  round: id,
  from: [{ seed: 1 }, { seed: 2 }],
  top: 0,
  bestOf: 3,
  status: "waiting",
  entries,
  result: null,
  games: null,
  held: false,
  endedAt: null,
  objection: null,
  live: null,
  ...over,
});
const settings = { players: 1, format: { type: "single-elimination", thirdPlace: false } };
const singles = {
  event: 1,
  name: "Singles",
  state: "running",
  settings,
  entries: [entry(1, ["amy"]), entry(2, ["bo"], { place: 3 }), entry(3, ["cat"], { out: true })],
  bracket: {
    sets: [
      set(1, [2, 1], { status: "done", endedAt: 5, result: { winner: 1, score: [1, 2], how: "played" } }),
      set(2, [3, 1], { status: "done", endedAt: 9, result: { winner: 1, score: [0, 0], how: "forfeit" } }),
      set(3, [1, null], { from: [{ winnerOf: 2 }, { winnerOf: 0 }] }),
    ],
  },
} as unknown as TournamentEvent;
const doubles = {
  ...singles,
  event: 2,
  name: "Doubles",
  settings: { ...settings, players: 2 },
  entries: [entry(1, ["amy", "dee"], { place: 1 })],
  bracket: null,
} as unknown as TournamentEvent;
const tournament = { code: "BCDFGH", events: [singles, doubles] } as unknown as Tournament;

afterEach(cleanup);

describe("finding a player", () => {
  const list = () => screen.getAllByRole("option").map((o) => o.textContent);

  it("opens on everyone with where they are, and a pick closes it", async () => {
    const onPick = vi.fn();
    render(<FindPlayer tournament={tournament} event={1} onPick={onPick} />);
    fireEvent.click(screen.getByTestId("find-player"));
    expect(list()).toEqual(["amyAMY#1Final", "boBO#13rd", "catCAT#1DQ", "deeDEE#1Doubles1st"]);
    fireEvent.change(screen.getByTestId("find-player-text"), { target: { value: "d" } });
    expect(list()).toEqual(["deeDEE#1Doubles1st"]);
    fireEvent.click(screen.getByTestId("find-player-dee"));
    expect(onPick.mock.calls[0][0].key).toBe("dee");
    await waitFor(() => expect(screen.queryByTestId("find-player-text")).toBeNull());
  });

  it("opens with Ctrl+F and picks with the keys", () => {
    const onPick = vi.fn();
    render(<FindPlayer tournament={tournament} event={1} onPick={onPick} />);
    fireEvent.keyDown(window, { key: "f", ctrlKey: true });
    const text = screen.getByTestId("find-player-text");
    fireEvent.keyDown(text, { key: "ArrowDown" });
    fireEvent.keyDown(text, { key: "ArrowDown" });
    fireEvent.keyDown(text, { key: "ArrowUp" });
    fireEvent.keyDown(text, { key: "Enter" });
    expect(onPick.mock.calls[0][0].key).toBe("bo");
  });

  it("picks nobody when nobody is found", () => {
    const onPick = vi.fn();
    render(<FindPlayer tournament={tournament} event={1} onPick={onPick} />);
    fireEvent.click(screen.getByTestId("find-player"));
    const text = screen.getByTestId("find-player-text");
    fireEvent.change(text, { target: { value: "zzz" } });
    fireEvent.keyDown(text, { key: "Enter" });
    expect(screen.queryAllByRole("option")).toEqual([]);
    expect(onPick).not.toHaveBeenCalled();
  });
});

describe("a player's panel", () => {
  const show = (uid: string) => {
    const on = { onOpen: vi.fn(), onPlayer: vi.fn(), onClose: vi.fn(), onWatch: vi.fn() };
    const player = tournamentPlayers(tournament).find((p) => p.key === uid)!;
    const ctx = { tournament, event: singles, canModerate: false } as unknown as EventContext;
    render(<PlayerPanel ctx={ctx} player={player} live={new Map()} {...on} />);
    return on;
  };

  it("has the next set, then the finished ones, the newest first and the player's score first", () => {
    const on = show("amy");
    const part = within(screen.getByTestId("player-event-1"));
    expect(part.getByTestId("player-now").textContent).toBe("FinalBo3vsWinner of A");
    expect(part.getAllByRole("listitem").map((row) => row.textContent)).toEqual([
      "SemifinalvscatForfeit",
      "Quarterfinalvsbo2–1",
    ]);
    fireEvent.click(part.getByTestId("player-set-1-1"));
    expect(on.onOpen).toHaveBeenCalledWith(1, 1);
  });

  it("has every event they are in, the one shown first, and a partner opens theirs", () => {
    const on = show("amy");
    const parts = screen.getAllByTestId(/^player-event-/).map((p) => p.dataset.testid);
    expect(parts).toEqual(["player-event-1", "player-event-2"]);
    expect(within(screen.getByTestId("player-event-2")).getByText("1st")).toBeTruthy();
    fireEvent.click(screen.getByText("dee"));
    expect(on.onPlayer).toHaveBeenCalledWith("dee");
  });

  it("closes with Escape", () => {
    const on = show("bo");
    expect(screen.getByText("3rd")).toBeTruthy();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(on.onClose).toHaveBeenCalled();
  });
});
