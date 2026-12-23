import type { LibrarySkin } from "@skins/types";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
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
  const replaceSlots = vi.fn(async () => [0, 1, 2, 3].map((no) => ({ no, online: true })));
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

it("marks an offline costume once while the menu is closed", async () => {
  const replaceSlots = vi.fn(async () => [0, 7].map((no) => ({ no, online: false })));
  (window as any).launcher = { skins: { replaceSlots } };
  const mine = skin("a", 11, { "cobalt-x": 7 });
  const { container } = render(<ReplacedCostume skin={mine} skins={[mine]} build="cobalt-x" no={7} onPick={vi.fn()} />);
  await screen.findByTestId("skin-offline-only");
  expect(container.querySelectorAll('[data-testid="skin-offline-only"], [data-testid="WifiOffIcon"]')).toHaveLength(1);
  expect(screen.getByRole("combobox").textContent).toBe("07");
});
