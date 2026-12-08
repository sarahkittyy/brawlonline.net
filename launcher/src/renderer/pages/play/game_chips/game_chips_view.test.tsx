import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { GameItem } from "@/pages/home/mods/game_items";

import { GameChipsView } from "./game_chips_view";

const item = (key: string, name: string, over: Partial<GameItem> = {}): GameItem => ({
  key,
  name,
  pplus: false,
  inQueue: 0,
  inGame: 0,
  starred: true,
  lastPlayed: 0,
  ...over,
});

const pplus = item("game:pplus", "Project+ v3.2.1", { pplus: true, inGame: 40, inQueue: 2 });
const rex = item("catalog:rex", "REX", { inGame: 6 });
const kart = item("game:kart", "Mario Kart Wii (USA)", { starred: false, inGame: 3 });

const view = (over: Partial<Parameters<typeof GameChipsView>[0]> = {}) => {
  const props = {
    chips: [
      { item: pplus, label: "Project+" },
      { item: rex, label: "REX", color: "#7b55bc" },
    ],
    ticked: ["game:pplus"],
    library: [pplus, rex, kart],
    coversUrl: null,
    onTick: vi.fn(),
    onStar: vi.fn(),
    onAddFolder: vi.fn(),
    onAddGame: vi.fn(),
    ...over,
  };
  return { props, ...render(<GameChipsView {...props} />) };
};

afterEach(cleanup);

describe("GameChipsView", () => {
  it("shows the chips after the + with who plays each, the ticked ones pressed in their game's colour", () => {
    const { getByTestId, props } = view({ ticked: ["catalog:rex"] });
    const chip = getByTestId("game-chip-catalog:rex");
    expect(chip.getAttribute("aria-pressed")).toBe("true");
    expect(chip.style.backgroundColor).toBe("rgb(123, 85, 188)");
    expect(chip.textContent).toBe("REX6");
    expect(getByTestId("game-chip-game:pplus").getAttribute("aria-pressed")).toBe("false");
    expect(getByTestId("game-chips").firstElementChild).toBe(getByTestId("game-chips-add"));
    fireEvent.click(getByTestId("game-chip-game:pplus"));
    expect(props.onTick).toHaveBeenCalledWith("game:pplus");
  });

  it("opens the + into the library with stars, a search and the two Add buttons", () => {
    const { getByTestId, queryByTestId, getByRole, getByText, props } = view();
    expect(queryByTestId("game-chips-panel")).toBeNull();
    fireEvent.click(getByTestId("game-chips-add"));
    const panel = getByTestId("game-chips-panel");
    expect(panel.querySelectorAll("[data-testid^=game-chips-star-]")).toHaveLength(3);
    // A star adds or removes the chip.
    fireEvent.click(getByTestId("game-chips-star-game:kart"));
    expect(props.onStar).toHaveBeenCalledWith(kart);
    // The search narrows the list by name.
    fireEvent.change(getByRole("textbox"), { target: { value: "kart" } });
    expect(panel.querySelectorAll("[data-testid^=game-chips-star-]")).toHaveLength(1);
    fireEvent.click(getByText("Add mod folder"));
    expect(props.onAddFolder).toHaveBeenCalled();
    expect(queryByTestId("game-chips-panel")).toBeNull();
  });

  it("fills a ticked chip without a colour of its own with the accent, as the coloured ones are", () => {
    const { getByTestId } = view({ chips: [{ item: pplus, label: "Brawl" }], ticked: ["game:pplus"] });
    const chip = getByTestId("game-chip-game:pplus");
    expect(chip.style.backgroundColor).toBe("var(--accent-primary)");
  });

  it("asks before a game not here is downloaded, and shows a download's percent on its chip", () => {
    const onDownload = vi.fn();
    const cobalt = item("catalog:cobalt-x", "Cobalt X", { starred: false });
    const { getByTestId, props, rerender } = view({
      library: [pplus, rex, cobalt],
      downloads: { "catalog:cobalt-x": { kind: "needed", bytes: 7 * 1024 ** 3 } },
      onDownload,
    });
    fireEvent.click(getByTestId("game-chips-add"));
    const row = getByTestId("game-chips-star-catalog:cobalt-x");
    expect(row.textContent).toBe("Cobalt X7.0 GB");
    fireEvent.click(row);
    expect(row.textContent).toBe("Cobalt XDownload?");
    expect(onDownload).not.toHaveBeenCalled();
    fireEvent.click(row);
    expect(onDownload).toHaveBeenCalledWith(cobalt);
    // Its star stars it without a download.
    fireEvent.click(getByTestId("game-chips-staricon-catalog:cobalt-x"));
    expect(props.onStar).toHaveBeenCalledWith(cobalt);
    rerender(
      <GameChipsView
        {...props}
        chips={[...props.chips, { item: cobalt, label: "Cobalt X", color: "#058eaf" }]}
        library={[pplus, rex, cobalt]}
        downloads={{ "catalog:cobalt-x": { kind: "running", fill: 0.42 } }}
      />,
    );
    expect(getByTestId("game-chip-catalog:cobalt-x").textContent).toBe("Cobalt X42%");
  });

  it("asks on a chip of a game not here too, and its click does not tick it", () => {
    const onDownload = vi.fn();
    const { getByTestId, props } = view({ downloads: { "catalog:rex": { kind: "needed", bytes: null } }, onDownload });
    const chip = getByTestId("game-chip-catalog:rex");
    fireEvent.click(chip);
    expect(chip.textContent).toBe("Download?");
    expect(props.onTick).not.toHaveBeenCalled();
    fireEvent.click(chip);
    expect(onDownload).toHaveBeenCalledWith(rex);
  });

  it("folds into the chips' pictures alone once they would take more than a line", () => {
    const onFold = vi.fn();
    const { queryByTestId, getByTestId } = view({ folded: true, onFold });
    // (jsdom has no layout: nothing wraps, so the folded chips keep their names and the arrow unfolds)
    expect(getByTestId("game-chip-catalog:rex").textContent).toBe("REX6");
    fireEvent.click(getByTestId("game-chips-fold"));
    expect(onFold).toHaveBeenCalledWith(false);
    cleanup();
    view({ folded: false, onFold });
    expect(queryByTestId("game-chips-fold")).toBeNull();
  });
});
