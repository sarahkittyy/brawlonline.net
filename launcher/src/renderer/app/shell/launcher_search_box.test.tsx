import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { HomeGame } from "@/lib/home_games/use_home_games";
import { searchableGames } from "@/lib/queue/use_launcher_search";
import type { GameItem } from "@/pages/home/mods/game_items";

import { LauncherSearchBoxView } from "./queue_box";

const game = (key: string, online: boolean): HomeGame => ({
  // On this computer (a build), so a search covers it.
  item: { key, name: key, pplus: false, inQueue: 0, inGame: 0, starred: true, lastPlayed: 0, build: {} } as GameItem,
  label: key,
  caps: {
    online: online ? ({ id: key } as NonNullable<HomeGame["caps"]["online"]>) : null,
    unranked: true,
    ranked: online,
    twos: false,
    rooms: online ? "pplus" : "lobby",
  },
});

describe("a search of several games from the launcher (every-game.md §6)", () => {
  afterEach(cleanup);

  it("covers the plugin games only", () => {
    expect(searchableGames([game("rex", true), game("kart", false), game("cobalt", true)]).map((g) => g.label)).toEqual(
      ["rex", "cobalt"],
    );
  });

  it("shows the mode, the wait and each game's picture, and cancels", () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date("2026-12-07T12:00:05Z"));
    const onCancel = vi.fn();
    const { container, getByTestId } = render(
      <LauncherSearchBoxView
        search={{
          mode: "ranked",
          games: [game("rex", true), game("cobalt", true)],
          since: Date.parse("2026-12-07T12:00:00Z"),
          coversUrl: null,
        }}
        onCancel={onCancel}
      />,
    );
    vi.useRealTimers();
    expect(getByTestId("queue-box").getAttribute("data-matchmaking")).toBe("launcher");
    expect(container.textContent).toContain("Ranked");
    expect(container.textContent).toContain("Searching · 0:05");
    fireEvent.click(getByTestId("launcher-search-cancel"));
    expect(onCancel).toHaveBeenCalledOnce();
  });
});
