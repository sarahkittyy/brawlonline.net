import { PPLUS_ONLINE_GAME } from "@common/online_games";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { useGameChips } from "@/lib/home_games/use_game_chips";
import type { HomeGame } from "@/lib/home_games/use_home_games";
import type { GameItem } from "@/pages/home/mods/game_items";

import { HomeLaunchButton } from "./launch_button";

const { play, setGame, chips } = vi.hoisted(() => ({
  play: vi.fn(async () => true),
  setGame: vi.fn(async () => undefined),
  chips: [] as HomeGame[],
}));
vi.mock("@/lib/dolphin/use_play", () => ({ usePlay: () => play }));
vi.mock("@/lib/hooks/use_online_game", () => ({
  useOnlineGame: () => ({ game: { id: PPLUS_ONLINE_GAME }, ranked: undefined, setGame }),
}));
vi.mock("@/lib/hooks/use_settings", () => ({ useLaunchGameOnPlay: () => [true] }));
vi.mock("@/lib/hooks/use_toasts", () => ({ useToasts: () => ({ showError: vi.fn() }) }));
vi.mock("@/lib/social/use_room_list", () => ({ useRoomList: () => ({ uid: undefined, query: {} }) }));
vi.mock("@/lib/home_games/use_home_games", () => ({
  useHomeGames: () => ({ library: { items: [], coversUrl: null }, chips }),
}));
vi.mock("./game_chips/game_chips", () => ({ useChipDownloads: () => ({}) }));
vi.mock("@/services", () => ({
  useServices: () => ({ dolphinService: { prepareSearchGames: async () => undefined } }),
}));
vi.mock("react-router-dom", () => ({ useNavigate: () => vi.fn() }));

const chip = (over: Partial<GameItem>): HomeGame => ({
  item: { pplus: false, inQueue: 0, inGame: 0, starred: false, ...over } as GameItem,
  label: over.name!,
  caps: {} as HomeGame["caps"],
});

beforeEach(() => {
  vi.clearAllMocks();
  chips.splice(
    0,
    chips.length,
    chip({ key: "pplus", name: "Project+", pplus: true }),
    chip({ key: "catalog:rex", name: "REX", entry: { game: { id: "rex" } } as GameItem["entry"] }),
  );
  useGameChips.setState({ launchGame: null });
});
afterEach(cleanup);

describe("Home's launch button on another page", () => {
  it("starts Project+ until another game is picked", async () => {
    render(<HomeLaunchButton />);
    fireEvent.click(screen.getByTestId("launch-game"));
    await waitFor(() => expect(play).toHaveBeenCalledWith({}));
    expect(setGame).not.toHaveBeenCalled();
  });

  it("starts the game picked on Home", async () => {
    useGameChips.setState({ launchGame: "catalog:rex" });
    render(<HomeLaunchButton />);
    fireEvent.click(screen.getByTestId("launch-game"));
    await waitFor(() => expect(play).toHaveBeenCalledWith({}));
    expect(setGame).toHaveBeenCalledWith("rex-0.5");
  });
});
