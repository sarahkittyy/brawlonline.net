import { act, cleanup, fireEvent, render, waitFor, within } from "@testing-library/react";
import React from "react";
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
  it("shows the line's chips with who plays each, the ticked ones pressed in their game's colour", () => {
    const { getByTestId, props } = view({ ticked: ["catalog:rex"] });
    const chip = getByTestId("game-chip-catalog:rex");
    expect(chip.getAttribute("aria-pressed")).toBe("true");
    expect(chip.style.backgroundColor).toBe("rgb(123, 85, 188)");
    expect(chip.textContent).toBe("REX6");
    expect(getByTestId("game-chip-game:pplus").getAttribute("aria-pressed")).toBe("false");
    // Nothing off the line: its end is Customize's icon alone (no "+N more").
    expect(getByTestId("game-chips").lastElementChild).toBe(getByTestId("game-chips-more"));
    expect(getByTestId("game-chips-more").getAttribute("aria-label")).toBe("Customize");
    fireEvent.click(getByTestId("game-chip-game:pplus"));
    expect(props.onTick).toHaveBeenCalledWith("game:pplus");
  });

  it("counts the games off the line in +N more, which opens Customize, and Games there opens the Games page", () => {
    const cobalt = item("catalog:cobalt-x", "Cobalt X", { inGame: 2 });
    const rplus = item("catalog:rplus", "R+", { inGame: 9 });
    const { getByTestId, queryByTestId, props } = view({
      rest: [
        { item: cobalt, label: "Cobalt X" },
        { item: rplus, label: "R+" },
      ],
    });
    const more = getByTestId("game-chips-more");
    expect(more.textContent).toBe("+2 more");
    expect(queryByTestId("game-chips-new")).toBeNull();
    fireEvent.click(more);
    const panel = getByTestId("customize-panel");
    // The line's games first, in its order, then the others by who plays them now.
    const rows = within(panel)
      .getAllByRole("menuitemcheckbox")
      .map((r) => [r.textContent, r.getAttribute("aria-checked")]);
    expect(rows).toEqual([
      ["Project+42", "true"],
      ["REX6", "true"],
      ["R+9", "false"],
      ["Cobalt X2", "false"],
    ]);
    fireEvent.click(getByTestId("customize-games"));
    expect(props.onOpenGames).toHaveBeenCalled();
  });

  it("puts a game on the line or off it from Customize, never the one ticked chip, and resets", () => {
    const cobalt = item("catalog:cobalt-x", "Cobalt X");
    const onToggleLine = vi.fn();
    const onResetLine = vi.fn();
    const onCustomize = vi.fn();
    const { getByTestId } = view({
      rest: [{ item: cobalt, label: "Cobalt X" }],
      onToggleLine,
      onResetLine,
      onCustomize,
    });
    fireEvent.click(getByTestId("game-chips-more"));
    expect(onCustomize).toHaveBeenCalled();
    fireEvent.click(getByTestId("customize-catalog:cobalt-x"));
    expect(onToggleLine).toHaveBeenLastCalledWith(cobalt);
    fireEvent.click(getByTestId("customize-catalog:rex"));
    expect(onToggleLine).toHaveBeenLastCalledWith(rex);
    // Project+ is the one ticked: its box stays.
    expect(getByTestId("customize-game:pplus").getAttribute("aria-disabled")).toBe("true");
    fireEvent.click(getByTestId("customize-game:pplus"));
    expect(onToggleLine).toHaveBeenCalledTimes(2);
    fireEvent.click(getByTestId("customize-reset"));
    expect(onResetLine).toHaveBeenCalled();
  });

  it("keeps Customize's rows where they are while it is open, as boxes are ticked and cleared", async () => {
    const cobalt = item("catalog:cobalt-x", "Cobalt X", { inGame: 2 });
    const rplus = item("catalog:rplus", "R+", { inGame: 9 });
    const all = [
      { item: pplus, label: "Project+" },
      { item: rex, label: "REX" },
      { item: cobalt, label: "Cobalt X" },
      { item: rplus, label: "R+" },
    ];
    // The container's part: a game toggled goes on the line (at its place in the order) or into "+N more".
    const Live = () => {
      const [on, setOn] = React.useState(["game:pplus", "catalog:rex"]);
      return (
        <GameChipsView
          chips={all.filter((c) => on.includes(c.item.key))}
          rest={all.filter((c) => !on.includes(c.item.key))}
          ticked={["game:pplus"]}
          coversUrl={null}
          onTick={vi.fn()}
          onOpenGames={vi.fn()}
          onToggleLine={(g) => setOn((o) => (o.includes(g.key) ? o.filter((k) => k !== g.key) : [...o, g.key]))}
        />
      );
    };
    const { getByTestId, queryByTestId } = render(<Live />);
    const rows = () =>
      within(getByTestId("customize-panel"))
        .getAllByRole("menuitemcheckbox")
        .map((r) => `${r.textContent}${r.getAttribute("aria-checked") === "true" ? " on" : ""}`);
    fireEvent.click(getByTestId("game-chips-more"));
    expect(rows()).toEqual(["Project+42 on", "REX6 on", "R+9", "Cobalt X2"]);
    fireEvent.click(getByTestId("customize-catalog:rex"));
    fireEvent.click(getByTestId("customize-catalog:cobalt-x"));
    // Only the boxes changed (the line did: REX is in "+N more", Cobalt X on it).
    expect(rows()).toEqual(["Project+42 on", "REX6", "R+9", "Cobalt X2 on"]);
    expect(getByTestId("game-chip-catalog:cobalt-x")).toBeTruthy();
    expect(queryByTestId("game-chip-catalog:rex")).toBeNull();
    // Opened again, each row is in its group.
    fireEvent.keyDown(getByTestId("customize-panel"), { key: "Escape" });
    await waitFor(() => expect(queryByTestId("customize-panel")).toBeNull());
    fireEvent.click(getByTestId("game-chips-more"));
    expect(rows()).toEqual(["Project+42 on", "Cobalt X2 on", "R+9", "REX6"]);
  });

  it("drags the line's games into another order in Customize", () => {
    const onReorder = vi.fn();
    const onToggleLine = vi.fn();
    const { getByTestId } = view({ onReorder, onToggleLine });
    fireEvent.click(getByTestId("game-chips-more"));
    // (jsdom has no layout: each row 36 px tall, one under the other)
    ["game:pplus", "catalog:rex"].forEach((key, i) => {
      const el = getByTestId(`customize-${key}`);
      Object.defineProperty(el, "offsetTop", { value: i * 36 });
      Object.defineProperty(el, "offsetWidth", { value: 300 });
      Object.defineProperty(el, "offsetHeight", { value: 36 });
    });
    const move = (type: string, y: number) => {
      const ev = new MouseEvent(type, { clientX: 50, clientY: y, bubbles: true });
      Object.defineProperty(ev, "pointerId", { value: 1 });
      return ev;
    };
    fireEvent.pointerDown(getByTestId("customize-game:pplus"), { button: 0, pointerId: 1, clientX: 50, clientY: 10 });
    // Past REX's middle: after it.
    act(() => void window.dispatchEvent(move("pointermove", 60)));
    act(() => void window.dispatchEvent(move("pointerup", 60)));
    expect(onReorder).toHaveBeenCalledWith(["catalog:rex", "game:pplus"]);
    // The click that ends the drag does not take the game off the line.
    fireEvent.click(getByTestId("customize-game:pplus"));
    expect(onToggleLine).not.toHaveBeenCalled();
  });

  it("marks +N more while a game in it is new, and the game in Customize", () => {
    const combo = item("catalog:combo-mode", "Combo Mode");
    const { getByTestId, queryByTestId } = view({
      rest: [{ item: combo, label: "Combo Mode" }],
      newKeys: ["catalog:combo-mode"],
    });
    expect(getByTestId("game-chips-new")).toBeTruthy();
    fireEvent.click(getByTestId("game-chips-more"));
    expect(getByTestId("customize-catalog:combo-mode").textContent).toContain("New");
    cleanup();
    // A new game on the line itself is seen there: no dot.
    view({ newKeys: ["catalog:rex"] });
    expect(queryByTestId("game-chips-new")).toBeNull();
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

  // Bug report #1142: a ticked game whose download was cancelled could not be unticked, its click only asked.
  it("unticks a ticked chip of a game not here, and asks on it when it is the only one ticked", () => {
    const onDownload = vi.fn();
    const downloads = { "catalog:rex": { kind: "needed" as const, bytes: null } };
    const { getByTestId, props, rerender } = view({
      ticked: ["game:pplus", "catalog:rex"],
      downloads,
      onDownload,
    });
    const chip = () => getByTestId("game-chip-catalog:rex");
    fireEvent.click(chip());
    expect(props.onTick).toHaveBeenCalledWith("catalog:rex");
    expect(chip().lastElementChild?.getAttribute("aria-hidden")).toBe("true");

    rerender(<GameChipsView {...props} ticked={["catalog:rex"]} />);
    fireEvent.click(chip());
    expect(chip().lastElementChild?.getAttribute("aria-hidden")).toBe("false");
    fireEvent.click(chip());
    expect(onDownload).toHaveBeenCalledWith(rex);
    expect(props.onTick).toHaveBeenCalledTimes(1);
  });

  it("downloads a game from its button in Customize, which is not a click on its row", () => {
    const onDownload = vi.fn();
    const onToggleLine = vi.fn();
    const cobalt = item("catalog:cobalt-x", "Cobalt X", { inGame: 2 });
    const rplus = item("catalog:rplus", "R+", { inGame: 9 });
    const { getByTestId, queryByTestId } = view({
      rest: [
        { item: cobalt, label: "Cobalt X" },
        { item: rplus, label: "R+" },
      ],
      downloads: {
        "catalog:rex": { kind: "needed", bytes: null },
        "catalog:cobalt-x": { kind: "running", fill: 0.42 },
        "catalog:rplus": { kind: "queued" },
      },
      onDownload,
      onToggleLine,
    });
    fireEvent.click(getByTestId("game-chips-more"));
    const button = getByTestId("customize-download-catalog:rex");
    fireEvent.keyDown(button, { key: "Enter" });
    fireEvent.click(button);
    expect(onDownload).toHaveBeenCalledTimes(1);
    expect(onDownload).toHaveBeenCalledWith(rex);
    expect(onToggleLine).not.toHaveBeenCalled();
    // One on its way has how far it is, and no button.
    expect(getByTestId("customize-catalog:cobalt-x").textContent).toBe("Cobalt X42%");
    expect(queryByTestId("customize-download-catalog:cobalt-x")).toBeNull();
    expect(queryByTestId("customize-download-catalog:rplus")).toBeNull();
    // The rest of the row is still its box.
    fireEvent.click(getByTestId("customize-catalog:rex"));
    expect(onToggleLine).toHaveBeenCalledWith(rex);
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
