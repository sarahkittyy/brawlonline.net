import { act, cleanup, render, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { OnlineGameSync } from "./online_game_sync";

const downloadDolphin = vi.fn(async () => undefined);
const hasOnlineGame = vi.fn(async (_id: string) => false);
const services = { dolphinService: { downloadDolphin }, modsService: { hasOnlineGame } };
vi.mock("@/services", () => ({ useServices: () => services }));

const setting = vi.hoisted(() => ({ id: "pplus" }));
vi.mock("./use_settings", () => ({ useOnlineGameSetting: () => [setting.id] }));

const games = vi.hoisted(() => ({
  state: null as { games: { game: { id: string }; status: string }[] } | null,
  installGame: vi.fn(async (_id: string) => true),
}));
vi.mock("@/lib/games/use_games", () => ({
  installGame: games.installGame,
  refreshGames: vi.fn(async () => undefined),
  watchGames: vi.fn(),
  useGames: { getState: () => ({ state: games.state }) },
}));

const COBALT = "cobalt-1.35.2";
const cobaltIs = (status: string) => (games.state = { games: [{ game: { id: "cobalt-x" }, status }] });

/** Past everything the effect awaits after it asked whether the game is here. */
const settled = async () => {
  await waitFor(() => expect(hasOnlineGame).toHaveBeenCalled());
  await act(async () => void (await new Promise((resolve) => setTimeout(resolve, 0))));
};

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
  setting.id = "pplus";
});

describe("OnlineGameSync", () => {
  it("does not download a mod that is not here as the launcher starts (#1171)", async () => {
    setting.id = COBALT;
    cobaltIs("notInstalled");
    render(<OnlineGameSync />);
    await settled();
    expect(games.installGame).not.toHaveBeenCalled();
  });

  it("does not download a mod that is not here as the client switches to it", async () => {
    cobaltIs("notInstalled");
    const { rerender } = render(<OnlineGameSync />);
    setting.id = COBALT;
    rerender(<OnlineGameSync />);
    await settled();
    expect(games.installGame).not.toHaveBeenCalled();
  });

  it("updates a mod that is here in an older release", async () => {
    setting.id = COBALT;
    cobaltIs("update");
    render(<OnlineGameSync />);
    await waitFor(() => expect(games.installGame).toHaveBeenCalledWith("cobalt-x"));
  });
});
