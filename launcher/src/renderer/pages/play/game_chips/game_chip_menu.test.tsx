import type { ModBuild } from "@dolphin/mods/types";
import { cleanup, fireEvent, render, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { GameItem } from "@/pages/home/mods/game_items";

import { GameChipMenu } from "./game_chip_menu";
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

const build = (over: Partial<ModBuild>) => ({ id: "b1", name: "x", ...over } as ModBuild);

const pplus = item("game:pplus", "Project+ v3.2.1", { pplus: true, build: build({ id: "pplus", builtIn: true }) });
const rex = item("catalog:rex", "REX", { build: build({ id: "rex", builtIn: true, catalogId: "rex" }) });
const kart = item("game:kart", "Mario Kart Wii (USA)", { build: build({ id: "kart" }) });
const cobalt = item("catalog:cobalt", "Cobalt");

const menu = (at: GameItem | null, over: Partial<Parameters<typeof GameChipMenu>[0]> = {}) => {
  const props = {
    at: at && { item: at, x: 10, y: 10 },
    onClose: vi.fn(),
    onPlayOffline: vi.fn(),
    onDelete: vi.fn(),
    onRemove: vi.fn(),
    ...over,
  };
  return { props, ...render(<GameChipMenu {...props} />) };
};

afterEach(cleanup);

describe("GameChipMenu", () => {
  it("opens on a chip's right click with the chip's game", () => {
    const onChipMenu = vi.fn();
    const { getByTestId } = render(
      <GameChipsView
        chips={[{ item: pplus, label: "Project+" }]}
        ticked={["game:pplus"]}
        library={[pplus]}
        coversUrl={null}
        onTick={vi.fn()}
        onStar={vi.fn()}
        onChipMenu={onChipMenu}
        onAddFolder={vi.fn()}
        onAddGame={vi.fn()}
      />,
    );
    fireEvent.contextMenu(getByTestId("game-chip-game:pplus"), { clientX: 40, clientY: 50 });
    expect(onChipMenu).toHaveBeenCalledWith(pplus, 40, 50);
  });

  it("plays a game offline", () => {
    const { getByTestId, props } = menu(pplus);
    expect(within(getByTestId("game-chip-menu")).queryByTestId("game-chip-delete")).toBeNull();
    fireEvent.click(getByTestId("game-chip-play-offline"));
    expect(props.onClose).toHaveBeenCalled();
    expect(props.onPlayOffline).toHaveBeenCalledWith(pplus);
  });

  it("deletes a downloaded game after its Yes", () => {
    const { getByTestId, queryByTestId, getByText, props } = menu(rex);
    expect(queryByTestId("game-chip-remove")).toBeNull();
    fireEvent.click(getByTestId("game-chip-delete"));
    expect(getByText("Delete REX?")).toBeTruthy();
    expect(props.onDelete).not.toHaveBeenCalled();
    fireEvent.click(getByTestId("game-chip-delete-yes"));
    expect(props.onDelete).toHaveBeenCalledWith(rex);
  });

  it("removes a game the player added, and has nothing to delete for a game not here", () => {
    const added = menu(kart);
    expect(added.queryByTestId("game-chip-delete")).toBeNull();
    fireEvent.click(added.getByTestId("game-chip-remove"));
    expect(added.props.onRemove).toHaveBeenCalledWith(kart);
    cleanup();
    const absent = menu(cobalt, { offlineDisabled: () => true });
    expect(absent.queryByTestId("game-chip-delete")).toBeNull();
    expect(absent.queryByTestId("game-chip-remove")).toBeNull();
    expect(absent.getByTestId("game-chip-play-offline").getAttribute("aria-disabled")).toBe("true");
  });
});
