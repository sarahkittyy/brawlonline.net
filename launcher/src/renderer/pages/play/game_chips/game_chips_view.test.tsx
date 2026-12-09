import { act, cleanup, fireEvent, render } from "@testing-library/react";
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

const view = (over: Partial<Parameters<typeof GameChipsView>[0]> = {}) => {
  const props = {
    chips: [
      { item: pplus, label: "Project+" },
      { item: rex, label: "REX", color: "#7b55bc" },
    ],
    ticked: ["game:pplus"],
    coversUrl: null,
    onTick: vi.fn(),
    onOpenGames: vi.fn(),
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

  it("opens the Games page from the +", () => {
    const { getByTestId, props } = view();
    fireEvent.click(getByTestId("game-chips-add"));
    expect(props.onOpenGames).toHaveBeenCalled();
  });

  it("fills a ticked chip without a colour of its own with the accent, as the coloured ones are", () => {
    const { getByTestId } = view({ chips: [{ item: pplus, label: "Brawl" }], ticked: ["game:pplus"] });
    const chip = getByTestId("game-chip-game:pplus");
    expect(chip.style.backgroundColor).toBe("var(--accent-primary)");
  });

  it("shows a download's percent on its chip", () => {
    const cobalt = item("catalog:cobalt-x", "Cobalt X");
    const { getByTestId } = view({
      chips: [
        { item: pplus, label: "Project+" },
        { item: cobalt, label: "Cobalt X", color: "#058eaf" },
      ],
      downloads: { "catalog:cobalt-x": { kind: "running", fill: 0.42 } },
    });
    expect(getByTestId("game-chip-catalog:cobalt-x").textContent).toBe("Cobalt X42%");
  });

  it("asks on a chip of a game not here too, and its click does not tick it", () => {
    const onDownload = vi.fn();
    const { getByTestId, props } = view({ downloads: { "catalog:rex": { kind: "needed", bytes: null } }, onDownload });
    const chip = getByTestId("game-chip-catalog:rex");
    // Its "Download?" is a layer over it, so the chip keeps its own width (and its name, unseen under it).
    expect(chip.textContent).toBe("REXDownload?");
    expect(chip.lastElementChild?.getAttribute("aria-hidden")).toBe("true");
    fireEvent.click(chip);
    expect(chip.lastElementChild?.getAttribute("aria-hidden")).toBe("false");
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

  it("drags a chip to another place, the click that ends the drag not ticking it", () => {
    const onReorder = vi.fn();
    const cobalt = item("catalog:cobalt-x", "Cobalt X");
    const { getByTestId, props } = view({
      chips: [
        { item: pplus, label: "Project+" },
        { item: rex, label: "REX" },
        { item: cobalt, label: "Cobalt X" },
      ],
      onReorder,
    });
    // (jsdom has no layout: each chip 100 px wide on one line, 10 px apart)
    ["game:pplus", "catalog:rex", "catalog:cobalt-x"].forEach((key, i) => {
      const el = getByTestId(`game-chip-${key}`);
      Object.defineProperty(el, "offsetLeft", { value: 40 + i * 110 });
      Object.defineProperty(el, "offsetWidth", { value: 100 });
      Object.defineProperty(el, "offsetHeight", { value: 32 });
    });
    const pointer = (type: string, x: number) => {
      const ev = new MouseEvent(type, { clientX: x, clientY: 10, bubbles: true });
      Object.defineProperty(ev, "pointerId", { value: 1 });
      return ev;
    };
    const chip = getByTestId("game-chip-game:pplus");
    fireEvent.pointerDown(chip, { button: 0, pointerId: 1, clientX: 90, clientY: 10 });
    // Over REX's left half: still before it; over Cobalt X's right half: after it.
    act(() => void window.dispatchEvent(pointer("pointermove", 170)));
    act(() => void window.dispatchEvent(pointer("pointermove", 340)));
    const order = () =>
      Array.from(getByTestId("game-chips").querySelectorAll("[data-chip]")).map((e) => e.getAttribute("data-chip"));
    expect(order()).toEqual(["catalog:rex", "catalog:cobalt-x", "game:pplus"]);
    act(() => void window.dispatchEvent(pointer("pointerup", 340)));
    expect(onReorder).toHaveBeenCalledWith(["catalog:rex", "catalog:cobalt-x", "game:pplus"]);
    fireEvent.click(chip);
    expect(props.onTick).not.toHaveBeenCalled();
    // A click alone still ticks.
    fireEvent.pointerDown(chip, { button: 0, pointerId: 1, clientX: 90, clientY: 10 });
    act(() => void window.dispatchEvent(pointer("pointerup", 90)));
    fireEvent.click(chip);
    expect(props.onTick).toHaveBeenCalledWith("game:pplus");
  });

  it("puts the chips back when Escape ends the drag", () => {
    const onReorder = vi.fn();
    const { getByTestId } = view({ onReorder });
    ["game:pplus", "catalog:rex"].forEach((key, i) => {
      const el = getByTestId(`game-chip-${key}`);
      Object.defineProperty(el, "offsetLeft", { value: 40 + i * 110 });
      Object.defineProperty(el, "offsetWidth", { value: 100 });
      Object.defineProperty(el, "offsetHeight", { value: 32 });
    });
    const move = new MouseEvent("pointermove", { clientX: 200, clientY: 10 });
    Object.defineProperty(move, "pointerId", { value: 1 });
    fireEvent.pointerDown(getByTestId("game-chip-game:pplus"), { button: 0, pointerId: 1, clientX: 90, clientY: 10 });
    act(() => void window.dispatchEvent(move));
    act(() => void window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" })));
    const order = Array.from(getByTestId("game-chips").querySelectorAll("[data-chip]")).map((e) =>
      e.getAttribute("data-chip"),
    );
    expect(order).toEqual(["game:pplus", "catalog:rex"]);
    expect(onReorder).not.toHaveBeenCalled();
  });
});
