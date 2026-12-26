import { characterStockKeys } from "@common/game_characters";
import { PREVIEW_KINDS } from "@skins/kinds";
import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { useGameAssets } from "@/styles/game_theme";

import { FighterPicker } from "./fighter";
import styles from "./skins_page.module.css";

const MARIO = 0x00;
const ICE_CLIMBERS = 0x10;

const withStocks = (kinds: readonly number[]) => {
  const stocks = Object.fromEntries(
    kinds.map((k) => [characterStockKeys[k], { file: `stocks/${characterStockKeys[k]}.png`, origin: "sd" }]),
  );
  useGameAssets.setState({ state: { status: "READY" as any, manifest: { stocks } as any } });
};

afterEach(() => {
  cleanup();
  useGameAssets.setState({ state: undefined as any });
});

describe("FighterPicker", () => {
  const open = () => {
    const onChange = vi.fn();
    const page = render(<FighterPicker value={null} onChange={onChange} />);
    fireEvent.click(page.getByTestId("skins-fighter"));
    const choice = (kind: number) => page.getByTestId(`skin-fighter-${kind}`);
    return { onChange, choice, wide: () => choice(MARIO).parentElement!.classList.contains(styles.pickerNames) };
  };

  it("shows every fighter's icon close together", () => {
    withStocks(PREVIEW_KINDS);
    const { choice, wide } = open();
    expect(choice(ICE_CLIMBERS).querySelector("img")).not.toBeNull();
    expect(wide()).toBe(false);
  });

  it("has room for the names of fighters without an icon, beside the others' icons (bug report #1056)", () => {
    withStocks(PREVIEW_KINDS.filter((k) => k < ICE_CLIMBERS));
    const { onChange, choice, wide } = open();
    expect(choice(MARIO).querySelector("img")).not.toBeNull();
    expect(choice(ICE_CLIMBERS).querySelector("img")).toBeNull();
    expect(choice(ICE_CLIMBERS).textContent).toBe("Ice Climbers");
    expect(wide()).toBe(true);
    fireEvent.click(choice(ICE_CLIMBERS));
    expect(onChange).toHaveBeenCalledWith(ICE_CLIMBERS);
  });
});
