import type { LibrarySkin } from "@skins/types";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";

import { ReplacedCostume } from "./replaced_costume";

const skin = (sha256: string, fighter: number, replaces: Record<string, number>): LibrarySkin => ({
  sha256,
  size: 1,
  build: "pplus",
  fighter,
  kind: fighter,
  baseSlot: 0,
  enabled: true,
  name: `Skin ${sha256}`,
  source: { kind: "file" },
  addedAt: 1,
  checks: { bones: "same", unpacked: 1, fits: true },
  hasCsp: false,
  hasStc: false,
  hasBp: false,
  replaces,
});

afterEach(cleanup);

it("offers no costume another skin of the fighter has in that game", async () => {
  const replaceSlots = vi.fn(async () => [0, 1, 2, 3].map((no) => ({ no, online: true, css: [no] })));
  (window as any).launcher = { skins: { replaceSlots } };
  const mine = skin("a", 11, { "cobalt-x": 1 });
  const skins = [
    mine,
    skin("b", 11, { "cobalt-x": 0 }),
    // Another game's, and another fighter's.
    skin("c", 11, { rex: 2 }),
    skin("d", 7, { "cobalt-x": 3 }),
  ];
  const onPick = vi.fn();
  render(<ReplacedCostume skin={mine} skins={skins} build="cobalt-x" no={1} onPick={onPick} />);
  fireEvent.mouseDown(screen.getByRole("combobox"));
  const list = within(await screen.findByRole("listbox"));
  await list.findByText("03");
  const options = list.getAllByRole("option");
  expect(options.map((o) => [o.textContent, o.getAttribute("aria-disabled") === "true"])).toEqual([
    ["00Skin b", true],
    ["01", false],
    ["02", false],
    ["03", false],
  ]);
  fireEvent.click(options[2]);
  expect(onPick).toHaveBeenCalledWith(2);
});

it("names costumes by their place on the character select, not by their files' numbers", async () => {
  // Ganondorf in Brawl: the red one is his fifth costume and FitGanon01.pac; FitGanon04.pac is the second.
  const files = [0, 4, 3, 2, 1, 5];
  const replaceSlots = vi.fn(async () => [
    ...files.map((no, css) => ({ no, online: true, css: [css], portraits: [`data:costume-${css}`] })),
    { no: 61, online: true, css: [], portraits: [] },
  ]);
  (window as any).launcher = { skins: { replaceSlots } };
  const mine = skin("a", 20, { rex: 4 });
  const onPick = vi.fn();
  render(<ReplacedCostume skin={mine} skins={[mine]} build="rex" no={4} onPick={onPick} />);
  const box = screen.getByRole("combobox");
  // No number until the game's order is known.
  expect(box.textContent).not.toContain("04");
  await waitFor(() => expect(box.textContent).toBe("01"));
  expect(box.querySelector("img")?.getAttribute("src")).toBe("data:costume-1");
  fireEvent.mouseDown(box);
  const options = within(await screen.findByRole("listbox")).getAllByRole("option");
  expect(options.map((o) => o.textContent)).toEqual(["00", "01", "02", "03", "04", "05", "61.pac"]);
  expect(options[4].querySelector("img")?.getAttribute("src")).toBe("data:costume-4");
  fireEvent.click(options[4]);
  expect(onPick).toHaveBeenCalledWith(1);
});

it("marks an offline costume once while the menu is closed", async () => {
  const replaceSlots = vi.fn(async () => [0, 7].map((no) => ({ no, online: false, css: [no] })));
  (window as any).launcher = { skins: { replaceSlots } };
  const mine = skin("a", 11, { "cobalt-x": 7 });
  const { container } = render(<ReplacedCostume skin={mine} skins={[mine]} build="cobalt-x" no={7} onPick={vi.fn()} />);
  await screen.findByTestId("skin-offline-only");
  expect(container.querySelectorAll('[data-testid="skin-offline-only"], [data-testid="WifiOffIcon"]')).toHaveLength(1);
  expect(screen.getByRole("combobox").textContent).toBe("07");
});
