import type { LibrarySkin, ReplaceSlot } from "@skins/types";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { PPLUS, turnOn } from "./builds";
import { CostumePicker } from "./costume_picker";

const skin = (sha256: string, over: Partial<LibrarySkin> = {}): LibrarySkin => ({
  sha256,
  size: 1,
  build: "pplus",
  fighter: 18,
  kind: 0x14,
  baseSlot: 0,
  enabled: false,
  name: `Skin ${sha256}`,
  source: { kind: "file" },
  addedAt: 1,
  checks: { bones: "same", unpacked: 1, fits: true, verdict: "safe" },
  hasCsp: false,
  hasStc: false,
  hasBp: false,
  ...over,
});

const SLOTS: ReplaceSlot[] = [
  { no: 0, online: true, css: [0, 1, 2], portraits: ["data:a", "data:b", "data:c"] },
  { no: 1, online: true, css: [3], portraits: ["data:d"] },
  { no: 2, online: false, css: [4], portraits: ["data:e"] },
];

const open = (mine: LibrarySkin, skins: LibrarySkin[]) => {
  (window as any).launcher = { skins: { replaceSlots: vi.fn(async () => SLOTS) } };
  const [onExtra, onReplace] = [vi.fn(), vi.fn()];
  const shown = { thumbs: {}, pictures: {}, want: vi.fn() };
  render(
    <CostumePicker skin={mine} skins={skins} shown={shown} onClose={vi.fn()} onExtra={onExtra} onReplace={onReplace} />,
  );
  return { onExtra, onReplace };
};

afterEach(cleanup);

describe("the costume picker", () => {
  it("has no extra place left for a full fighter, but his costumes'", async () => {
    const mine = skin("c", { room: 0 });
    const { onReplace } = open(mine, [skin("a", { enabled: true }), skin("b", { enabled: true }), mine]);
    expect(screen.getByTestId("place-extra")).toHaveProperty("disabled", true);
    expect(screen.getByTestId("place-extra").textContent).toBe("2 / 2");
    // Its tooltip shows even so.
    fireEvent.mouseOver(screen.getByTestId("place-extra").parentElement!);
    expect((await screen.findByRole("tooltip")).textContent).toBe("New Costume");
    // Costumes that share a file are one choice.
    const group = await screen.findByTestId("place-0");
    expect(group.querySelectorAll("img")).toHaveLength(3);
    fireEvent.click(group);
    expect(onReplace).toHaveBeenCalledWith(0);
  });

  it("offers neither a costume another skin has nor one the skin can't replace online", async () => {
    const other = skin("a", { enabled: true, replaces: { pplus: 1 } });
    const mine = skin("b", { enabled: true, replaces: { pplus: 0 }, room: 2 });
    const { onExtra } = open(mine, [other, mine]);
    const taken = await screen.findByTestId("place-1");
    expect(taken).toHaveProperty("disabled", true);
    expect(taken.textContent).toBe("Skin a");
    expect(screen.getByTestId("place-2")).toHaveProperty("disabled", true);
    expect(screen.getByTestId("skin-offline-only")).toBeTruthy();
    expect(screen.getByTestId("place-0").getAttribute("aria-pressed")).toBe("true");
    expect(screen.getByTestId("place-extra").textContent).toBe("0 / 2");
    fireEvent.click(screen.getByTestId("place-extra"));
    expect(onExtra).toHaveBeenCalled();
  });
});

describe("turnOn", () => {
  const [a, b] = [skin("a", { room: 1 }), skin("b", { room: 1 })];
  it("counts a fighter's room, and offers a costume's place to a single skin", () => {
    expect(turnOn([a], [a, b], PPLUS.id)).toBe("yes");
    expect(turnOn([a, b], [a, b], PPLUS.id)).toBe("no");
    expect(turnOn([{ ...a, room: 0 }], [a, b], PPLUS.id)).toBe("replace");
    // Elsewhere a skin always replaces a costume; without the card the room isn't known.
    expect(turnOn([{ ...a, room: 0 }], [a, b], "rex")).toBe("yes");
    expect(turnOn([skin("c"), skin("d")], [], PPLUS.id)).toBe("yes");
  });
  it("stops at what a game can have", () => {
    const on = Array.from({ length: 64 }, (_, i) => skin(`x${i}`, { enabled: true }));
    expect(turnOn([{ ...a, room: 0 }], [a, ...on], PPLUS.id)).toBe("no");
  });
});
