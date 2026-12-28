import { PPLUS_ONLINE_GAME } from "@common/online_games";
import { render } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import type { HomeGame, HomeGames } from "@/lib/home_games/use_home_games";
import type { GameItem } from "@/pages/home/mods/game_items";
import { OTHER_GAMES_PATH } from "@/pages/home/mods/paths";

import { GameChips } from "./game_chips";

const play = vi.fn(async (_options?: { offlineOnly?: boolean; bootGame?: boolean }) => true);
vi.mock("@/lib/dolphin/use_play", () => ({ usePlay: () => play }));

let onlineId = PPLUS_ONLINE_GAME;
const setGame = vi.fn(async (id: string) => {
  onlineId = id;
});
vi.mock("@/lib/hooks/use_online_game", () => ({
  useOnlineGame: () => ({ game: { id: onlineId }, ranked: undefined, setGame }),
}));

/** The store's ticks, as a download's end reads them. */
let storeTicked: string[] = [];
const setTicked = vi.fn((keys: string[]) => {
  storeTicked = keys;
});
vi.mock("@/lib/home_games/use_game_chips", () => {
  const store = { order: [], setOrder: () => {}, on: [], off: [], setOnLine: () => {}, resetLine: () => {} };
  const useGameChips = (pick: (s: Record<string, unknown>) => unknown) =>
    pick({ ...store, setTicked, seen: [], setSeen: () => {} });
  return {
    useGameChips: Object.assign(useGameChips, { getState: () => ({ ticked: storeTicked }) }),
    inSavedOrder: (chips: unknown[]) => chips,
    lineChips: (chips: unknown[]) => ({ line: chips, rest: [] }),
    orderAfterMove: (all: string[]) => all,
    chipOrderKey: (item: { key: string }) => item.key,
    tickedAfter: (_keys: string[], ticked: string[], key: string) => [...ticked, key],
  };
});

const navigate = vi.fn();
vi.mock("react-router-dom", () => ({ useNavigate: () => navigate }));

/** Ends the download started last: whole, or not (cancelled or failed). */
let endDownload: ((whole: boolean) => void) | null = null;
vi.mock("@/lib/games/use_games", () => ({
  installGame: () => new Promise<boolean>((resolve) => (endDownload = resolve)),
  refreshGames: vi.fn(),
  removeGame: vi.fn(),
  useGames: (pick: (s: { state: null }) => unknown) => pick({ state: null }),
}));
vi.mock("@/services", () => ({ useServices: () => ({ modsService: {} }) }));
vi.mock("@/lib/hooks/use_toasts", () => ({ useToasts: () => ({ showError: vi.fn() }) }));
vi.mock("@/lib/social/use_room_list", () => ({ useRoomList: () => ({ uid: undefined, query: {} }) }));

// The menu's Play offline, as its click calls it.
let menuPlayOffline: ((item: GameItem) => void) | null = null;
let chipDownload: ((item: GameItem) => void) | null = null;
vi.mock("./game_chips_view", () => ({
  GameChipsView: (p: { onDownload: (item: GameItem) => void }) => {
    chipDownload = p.onDownload;
    return null;
  },
}));
vi.mock("./game_chip_menu", () => ({
  GameChipMenu: (p: { onPlayOffline: (item: GameItem) => void }) => {
    menuPlayOffline = p.onPlayOffline;
    return null;
  },
}));

const item = (over: Partial<GameItem>): GameItem =>
  ({ key: "x", name: "x", pplus: false, inQueue: 0, inGame: 0, starred: false, ...over } as GameItem);
const pplus = item({ key: "pplus", name: "Project+", pplus: true });
// REX's chip, not on this computer: the catalog's entry alone.
const rex = item({ key: "catalog:rex", name: "REX", entry: { game: { id: "rex" } } as GameItem["entry"] });

const home = (items: GameItem[]): HomeGames => {
  const chips = items.map((i): HomeGame => ({ item: i, label: i.name, caps: {} as HomeGame["caps"] }));
  return {
    library: { items, coversUrl: null } as unknown as HomeGames["library"],
    chips,
    ticked: [items[0].key],
    tickedGames: [chips[0]],
    focus: chips[0],
  };
};

const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

beforeEach(() => {
  vi.clearAllMocks();
  onlineId = PPLUS_ONLINE_GAME;
  menuPlayOffline = null;
  chipDownload = null;
  endDownload = null;
  storeTicked = [];
});

// Bug report #1142: a cancelled download left its game ticked, in the queues.
describe("GameChips download", () => {
  it("unticks the chip it ticked when it is cancelled, and leaves the other ticks as they are by then", async () => {
    render(<GameChips home={home([pplus, rex])} />);
    chipDownload!(rex);
    expect(storeTicked).toEqual(["pplus", "catalog:rex"]);
    storeTicked = ["pplus", "catalog:rex", "catalog:cobalt-x"];
    endDownload!(false);
    await flush();
    expect(storeTicked).toEqual(["pplus", "catalog:cobalt-x"]);
  });

  it("keeps the chip ticked once the game is here", async () => {
    render(<GameChips home={home([pplus, rex])} />);
    chipDownload!(rex);
    endDownload!(true);
    await flush();
    expect(storeTicked).toEqual(["pplus", "catalog:rex"]);
  });

  it("leaves a chip that was ticked before the download ticked", async () => {
    render(<GameChips home={home([rex, pplus])} />);
    storeTicked = ["catalog:rex"];
    chipDownload!(rex);
    endDownload!(false);
    await flush();
    expect(setTicked).not.toHaveBeenCalled();
  });
});

describe("GameChips Play offline", () => {
  // Sarah's board, 2026-12-08: a mod chip's Play offline went to the Games page and played the game alone in Dolphin,
  // never in EmissaryRecomp. It now plays from Home, as Play does (whose mod start honours Play Project+ with).
  it("plays a mod from Home, switched to it, without going to the Games page", async () => {
    render(<GameChips home={home([pplus, rex])} />);
    menuPlayOffline!(rex);
    await flush();

    expect(navigate).not.toHaveBeenCalled();
    // The ticked chips are Home's filter: Play offline leaves them as they were.
    expect(setTicked).not.toHaveBeenCalled();
    expect(setGame).toHaveBeenCalledWith("rex-0.5");
    expect(play).toHaveBeenCalledWith({ offlineOnly: true, bootGame: true });
    expect(setGame.mock.invocationCallOrder[0]).toBeLessThan(play.mock.invocationCallOrder[0]);
  });

  it("switches back to Project+ for its chip while on a mod", async () => {
    onlineId = "rex-0.5";
    render(<GameChips home={home([rex, pplus])} />);
    menuPlayOffline!(pplus);
    await flush();

    expect(setTicked).not.toHaveBeenCalled();
    expect(setGame).toHaveBeenCalledWith(PPLUS_ONLINE_GAME);
    expect(play).toHaveBeenCalledWith({ offlineOnly: true, bootGame: true });
  });

  it("does not switch when the client is already on the game", async () => {
    onlineId = "rex-0.5";
    render(<GameChips home={home([rex])} />);
    menuPlayOffline!(rex);
    await flush();

    expect(setGame).not.toHaveBeenCalled();
    expect(setTicked).not.toHaveBeenCalled();
    expect(play).toHaveBeenCalledWith({ offlineOnly: true, bootGame: true });
  });

  it("sends a machine game to the Games page", async () => {
    const minus = item({ key: "minus", name: "Brawl Minus" });
    render(<GameChips home={home([pplus, minus])} />);
    menuPlayOffline!(minus);
    await flush();

    expect(navigate).toHaveBeenCalledWith(OTHER_GAMES_PATH, { state: { game: "minus", play: "offline" } });
    expect(play).not.toHaveBeenCalled();
  });
});
