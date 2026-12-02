import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { ShellMessages } from "@/app/shell/shell.messages";
import type { GameItem } from "@/pages/home/mods/game_items";

import { FEATURED_GAMES, OtherGamesBlockView } from "./other_games_block_view";

const item = (key: string, inGame = 0): GameItem => ({
  key,
  name: `Game ${key}`,
  pplus: false,
  inQueue: 0,
  inGame,
  starred: false,
  lastPlayed: 0,
});

describe("OtherGamesBlockView", () => {
  afterEach(cleanup);

  it("opens Other Games from its button, and with a game picked from that game's tile", () => {
    const onOpen = vi.fn();
    const onPick = vi.fn();
    const items = [item("a", 3), item("b")];
    const { getByText, getByLabelText } = render(
      <OtherGamesBlockView items={items} coversUrl={null} onOpen={onOpen} onPick={onPick} />,
    );
    fireEvent.click(getByText(ShellMessages.otherGames()));
    expect(onOpen).toHaveBeenCalled();
    // How many play a game is in its tile's corner; a game nobody plays has none.
    expect(getByLabelText("Game a").textContent).toBe("3");
    expect(getByLabelText("Game b").textContent).toBe("");
    fireEvent.click(getByLabelText("Game b"));
    expect(onPick).toHaveBeenCalledWith(items[1]);
  });

  it("features one row of four at most, and is the button alone with no games", () => {
    const many = Array.from({ length: 12 }, (_, i) => item(String(i)));
    const full = render(<OtherGamesBlockView items={many} coversUrl={null} onOpen={vi.fn()} onPick={vi.fn()} />);
    expect(full.container.querySelectorAll("[data-game]").length).toBe(4);
    expect(FEATURED_GAMES).toBe(4);
    full.unmount();
    const none = render(<OtherGamesBlockView items={[]} coversUrl={null} onOpen={vi.fn()} onPick={vi.fn()} />);
    expect(none.container.querySelectorAll("[data-game]").length).toBe(0);
    expect(none.getByTestId("play-other-games")).toBeTruthy();
  });
});
