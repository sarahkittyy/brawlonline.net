import type { LiveGameEntry } from "@spectate/types";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { ROWS_STEP } from "@/lib/hooks/use_rows_shown";
import { resetGameCharacterIcons } from "@/lib/utils";
import { useGameAssets } from "@/styles/game_theme";

import { SpectateMessages as Messages } from "./spectate.messages";
import type { SpectateListState } from "./spectate_view";
import { gameClock, pickedGamesOf, pickedModesOf, pickFeatured, setScore, SpectateView } from "./spectate_view";

const fetchProfile = vi.fn(async (uid: string) => ({
  uid,
  displayName: "bob",
  connectCode: "BOB#2",
  link: "https://brawlonline.net/profile/bob-2",
  ranked: {
    rank: null,
    rating: null,
    setsPlayed: 0,
    setsToPlace: 5,
    wins: 0,
    losses: 0,
    position: null,
    rankedPlayers: 6,
  },
  mains: [],
  country: "se",
  socials: [],
}));
vi.mock("@/services", () => ({ useServices: () => ({ backendService: { fetchProfile } }) }));
// Each row draws its players' characters: the calls count the rows drawn.
const { characterIcons } = vi.hoisted(() => ({ characterIcons: { calls: 0 } }));
vi.mock("@/lib/utils", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/utils")>();
  return {
    ...actual,
    getCharacterIcon: (...args: Parameters<typeof actual.getCharacterIcon>) => {
      characterIcons.calls += 1;
      return actual.getCharacterIcon(...args);
    },
    getGameCharacterIcon: (...args: Parameters<typeof actual.getGameCharacterIcon>) => {
      characterIcons.calls += 1;
      return actual.getGameCharacterIcon(...args);
    },
  };
});

const ME = "me";
const NOW = Date.parse("2026-10-14T02:10:00Z");

function game(id: string, startedAt: string, patch: Partial<LiveGameEntry> = {}): LiveGameEntry {
  return {
    id,
    mode: "ranked",
    room: null,
    isTeams: false,
    startedAt,
    spectators: 0,
    game: { number: 1, place: 1, startedAt, stageId: 0x02, state: "playing" },
    players: [
      { uid: `${id}-a`, displayName: "ann", connectCode: "ANN#1", characterId: 2, costume: 0, teamId: null, wins: 0 },
      { uid: `${id}-b`, displayName: "bob", connectCode: "BOB#2", characterId: 9, costume: 0, teamId: null, wins: 0 },
    ],
    ...patch,
  };
}

const games: LiveGameEntry[] = [
  game("aaaaaaaaaaaa", "2026-10-14T02:00:00Z", { spectators: 12 }),
  game("bbbbbbbbbbbb", "2026-10-14T02:06:00Z", {
    mode: "direct",
    game: { number: 2, place: 2, startedAt: "2026-10-14T02:08:55Z", stageId: 0x02, state: "playing" },
    players: [
      { uid: ME, displayName: "me", connectCode: "ME#1", characterId: 1, costume: 0, teamId: null, wins: 1 },
      { uid: "x", displayName: "cy", connectCode: "CY#3", characterId: 4, costume: 0, teamId: null, wins: 0 },
    ],
  }),
  game("cccccccccccc", "2026-10-14T02:04:00Z", {
    mode: "unranked",
    game: { number: 1, place: 1, startedAt: "2026-10-14T02:04:00Z", stageId: 0x02, state: "between" },
  }),
];

const view = (state: SpectateListState, props: Partial<Parameters<typeof SpectateView>[0]> = {}) =>
  render(
    <SpectateView
      state={state}
      uid={ME}
      autoPlay={false}
      onAutoPlayChange={vi.fn()}
      onWatch={vi.fn()}
      onRetry={vi.fn()}
      onLogIn={vi.fn()}
      now={NOW}
      {...props}
    />,
  );

describe("SpectateView", () => {
  // (Menus and tooltips render into the body: one view at a time.)
  afterEach(() => {
    cleanup();
    resetGameCharacterIcons();
  });

  const stream = (uid: string, viewers: number) => ({
    uid,
    displayName: uid,
    connectCode: null,
    main: null,
    login: `${uid}_tv`,
    twitchName: `${uid}_tv`,
    title: `${uid} title`,
    game: "Super Smash Bros. Brawl",
    viewers,
    thumbnail: "",
    startedAt: "2026-10-14T02:00:00Z",
  });

  it("has no Twitch row without streams or an action", () => {
    view({ kind: "ready", games }, { twitchAction: null });
    expect(screen.queryByTestId("twitch-row")).toBeNull();
  });

  it("shows the Twitch row's heading and its action without streams", () => {
    view({ kind: "ready", games }, { twitchAction: <button type="button">connect</button> });
    expect(screen.getByTestId("twitch-row").textContent).toBe("Twitchconnect");
    expect(screen.queryByTestId("twitch-count")).toBeNull();
    expect(screen.queryByTestId("twitch-card")).toBeNull();
  });

  it("lists the streams in the order given, with the action, and marks live players in the list", () => {
    view(
      { kind: "ready", games },
      {
        streams: [stream("aaaaaaaaaaaa-b", 40), stream("zed", 3)],
        twitchAction: <button type="button">connect</button>,
      },
    );
    const row = screen.getByTestId("twitch-row");
    expect(row.textContent).toContain("Twitch");
    expect(screen.getByTestId("twitch-count").textContent).toBe("2");
    expect(screen.getByText("connect")).toBeTruthy();
    const cards = screen.getAllByTestId("twitch-card-stream");
    expect(cards.map((c) => c.getAttribute("title"))).toEqual(["Twitch: @aaaaaaaaaaaa-b_tv", "Twitch: @zed_tv"]);
    // The player's name under a stream is a name as anywhere: it opens their profile.
    const names = document.querySelectorAll('[data-testid="twitch-card"] [data-profile-link]');
    expect(Array.from(names, (n) => n.getAttribute("data-profile-link"))).toEqual(["aaaaaaaaaaaa-b", "zed"]);
    // bob of the first game is live: one logo beside his name; nobody else's.
    const marks = document.querySelectorAll('[data-stream="aaaaaaaaaaaa"] [data-testid="twitch-live"]');
    expect(marks.length).toBe(1);
    expect(document.querySelectorAll('[data-stream="bbbbbbbbbbbb"] [data-testid="twitch-live"]').length).toBe(0);
  });

  it("collapses the Twitch row to its heading: no cards, no action", () => {
    const onCollapsed = vi.fn();
    view(
      { kind: "ready", games },
      {
        streams: [stream("zed", 3)],
        twitchAction: <button type="button">connect</button>,
        twitchCollapsed: true,
        onTwitchCollapsedChange: onCollapsed,
      },
    );
    // The heading keeps how many are live.
    expect(screen.getByTestId("twitch-row").textContent).toBe("Twitch1");
    expect(screen.queryByTestId("twitch-card")).toBeNull();
    expect(screen.queryByText("connect")).toBeNull();
    const fold = screen.getByTestId("twitch-fold");
    expect(fold.getAttribute("aria-expanded")).toBe("false");
    fireEvent.click(fold);
    expect(onCollapsed).toHaveBeenCalledWith(false);
  });

  it("shows the highest-rated game the player can watch above the list, and not in it", () => {
    const rated = [
      game("aaaaaaaaaaaa", "2026-10-14T02:00:00Z", {
        players: [
          {
            uid: "a1",
            displayName: "ann",
            connectCode: "ANN#1",
            characterId: 2,
            costume: 0,
            teamId: null,
            wins: 0,
            rating: 1500,
          },
          {
            uid: "a2",
            displayName: "bob",
            connectCode: "BOB#2",
            characterId: 9,
            costume: 0,
            teamId: null,
            wins: 0,
            rating: 1500,
          },
        ],
      }),
      game("dddddddddddd", "2026-10-14T02:01:00Z", {
        spectators: 14,
        players: [
          {
            uid: "d1",
            displayName: "sosa",
            connectCode: "SOSA#1",
            characterId: 2,
            costume: 0,
            teamId: null,
            wins: 1,
            rating: 2100,
          },
          {
            uid: "d2",
            displayName: "doc",
            connectCode: "DOC#2",
            characterId: 9,
            costume: 0,
            teamId: null,
            wins: 1,
            rating: 2100,
          },
        ],
      }),
    ];
    const onWatch = vi.fn();
    const { container, getByTestId } = view({ kind: "ready", games: rated }, { showFeatured: true, onWatch });
    expect(getByTestId("featured-game").getAttribute("data-stream")).toBe("dddddddddddd");
    expect(getByTestId("featured-game").textContent).toContain("sosa");
    expect(getByTestId("featured-game").textContent).toContain("14");
    const rows = Array.from(container.querySelectorAll("button[data-stream]"));
    expect(rows.map((r) => r.getAttribute("data-stream"))).toEqual(["aaaaaaaaaaaa"]);
    fireEvent.click(getByTestId("featured-watch"));
    expect(onWatch).toHaveBeenCalledWith(rated[1]);
  });

  it("watches the top game by a click on its picture too, once, and not again while it is watched", () => {
    const top = game("dddddddddddd", "2026-10-14T02:01:00Z");
    const onWatch = vi.fn();
    const options = { showFeatured: true, onWatch, streams: [stream("zed", 3)] };
    const { unmount } = view({ kind: "ready", games: [top] }, options);
    fireEvent.click(screen.getByTestId("featured-picture"));
    expect(onWatch).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByTestId("featured-watch"));
    expect(onWatch).toHaveBeenCalledTimes(2);
    unmount();
    view(
      { kind: "ready", games: [top] },
      { ...options, watching: { status: "watching", stream: top.id, waitingForGame: false } },
    );
    fireEvent.click(screen.getByTestId("featured-picture"));
    expect(onWatch).toHaveBeenCalledTimes(2);
  });

  it.each([
    ["the wide box", []],
    ["the card beside the streams", [stream("zed", 3)]],
  ])("watches the top game by a double click anywhere on it, once: %s", (_, streams) => {
    const top = game("dddddddddddd", "2026-10-14T02:01:00Z");
    const onWatch = vi.fn();
    const options = { showFeatured: true, onWatch, streams };
    const { unmount } = view({ kind: "ready", games: [top] }, options);
    fireEvent.click(screen.getByTestId("featured-players"));
    expect(onWatch).not.toHaveBeenCalled();
    fireEvent.doubleClick(screen.getByTestId("featured-players"));
    expect(onWatch).toHaveBeenCalledTimes(1);
    expect(onWatch).toHaveBeenCalledWith(top);
    // Watch watches by its click: the double click adds nothing.
    fireEvent.doubleClick(screen.getByTestId("featured-watch"));
    expect(onWatch).toHaveBeenCalledTimes(1);
    unmount();
    view(
      { kind: "ready", games: [top] },
      { ...options, watching: { status: "watching", stream: top.id, waitingForGame: false } },
    );
    fireEvent.doubleClick(screen.getByTestId("featured-players"));
    expect(onWatch).toHaveBeenCalledTimes(1);
  });

  it("shows the top game's ranks and characters, mirrored on one line and all alike when wrapped", () => {
    const top = game("dddddddddddd", "2026-10-14T02:01:00Z", {
      players: [
        { uid: "d1", displayName: "sosa", connectCode: "S#1", characterId: 2, costume: 0, teamId: null, wins: 0 },
        { uid: "d2", displayName: "doc", connectCode: "D#2", characterId: 9, costume: 0, teamId: null, wins: 0 },
      ].map((p) => ({ ...p, rating: 2100, rank: { tier: "gold", division: 2 } as never })),
    });
    // jsdom lays nothing out: the second side sits a line lower while `wrap` is set.
    let wrap = false;
    const top0 = vi.spyOn(HTMLElement.prototype, "offsetTop", "get").mockImplementation(function (this: HTMLElement) {
      const row = this.parentElement;
      return wrap && row?.dataset.testid === "featured-players" && this === row.lastElementChild ? 42 : 0;
    });
    const height = vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(32);
    try {
      const order = () =>
        Array.from(screen.getByTestId("featured-players").children)
          .filter((c) => c.tagName === "SPAN" && c.querySelector("img"))
          .map((side) =>
            Array.from(side.querySelectorAll<HTMLElement>("[data-tier], img, [class*=name]"))
              .filter((e) => e.dataset.tier || !e.closest("[data-tier]"))
              .map((e) => e.dataset.tier ?? (e.tagName === "IMG" ? "character" : e.textContent)),
          );
      const { unmount } = view({ kind: "ready", games: [top] }, { showFeatured: true });
      expect(screen.getByTestId("featured-players").hasAttribute("data-wrapped")).toBe(false);
      expect(order()).toEqual([
        ["gold", "character", "sosa"],
        ["doc", "character", "gold"],
      ]);
      unmount();
      wrap = true;
      view({ kind: "ready", games: [top] }, { showFeatured: true });
      expect(screen.getByTestId("featured-players").hasAttribute("data-wrapped")).toBe(true);
      expect(order()).toEqual([
        ["gold", "character", "sosa"],
        ["gold", "character", "doc"],
      ]);
    } finally {
      top0.mockRestore();
      height.mockRestore();
    }
  });

  it("puts a 1v1 on top before any 2v2 or free-for-all, even a higher-rated one", () => {
    const player = (uid: string, teamId: number | null, rating?: number) => ({
      uid,
      displayName: uid,
      connectCode: `${uid.toUpperCase()}#1`,
      characterId: 1,
      costume: 0,
      teamId,
      wins: 0,
      rating,
    });
    const twos = game("tttttttttttt", "2026-10-14T02:05:00Z", {
      mode: "twos",
      isTeams: true,
      players: [player("t1", 0, 2200), player("t2", 0, 2200), player("t3", 1, 2200), player("t4", 1, 2200)],
    });
    const ffa = game("ffffffffffff", "2026-10-14T02:05:00Z", {
      mode: "room",
      players: [player("f1", null, 2100), player("f2", null, 2100), player("f3", null, 2100)],
    });
    const low = game("llllllllllll", "2026-10-14T02:00:00Z", {
      players: [player("l1", null, 1200), player("l2", null, 1200)],
    });
    const high = game("hhhhhhhhhhhh", "2026-10-14T02:01:00Z", {
      mode: "unranked",
      players: [player("h1", null, 1600), player("h2", null)],
    });
    const unrated = game("uuuuuuuuuuuu", "2026-10-14T02:09:00Z", { mode: "direct" });
    expect(pickFeatured([twos, ffa, low, high, unrated], ME)?.id).toBe("hhhhhhhhhhhh");
    // An unrated 1v1 still beats the rated team games; without a 1v1 the highest-rated of the rest.
    expect(pickFeatured([twos, ffa, unrated], ME)?.id).toBe("uuuuuuuuuuuu");
    expect(pickFeatured([ffa, twos], ME)?.id).toBe("tttttttttttt");
    // A 1v1 the player is in, or one that is over, doesn't count.
    const mine = game("mmmmmmmmmmmm", "2026-10-14T02:01:00Z", { players: [player(ME, null, 2500), player("o", null)] });
    const over = game("oooooooooooo", "2026-10-14T02:01:00Z", {
      game: { number: 1, place: 1, startedAt: "2026-10-14T02:01:00Z", stageId: 0x02, state: "over" },
    });
    expect(pickFeatured([twos, mine, over], ME)?.id).toBe("tttttttttttt");
  });

  it("lists the live games newest first, with who plays, the game, its time and how many watch", () => {
    const { container } = view({ kind: "ready", games });
    const rows = Array.from(container.querySelectorAll("button[data-stream]"));
    expect(rows.map((r) => r.getAttribute("data-stream"))).toEqual(["bbbbbbbbbbbb", "aaaaaaaaaaaa", "cccccccccccc"]);
    const text = (id: string) => container.querySelector(`[data-stream="${id}"]`)!.textContent!;
    expect(text("aaaaaaaaaaaa")).toContain("ann");
    expect(text("aaaaaaaaaaaa")).toContain("bob");
    expect(text("aaaaaaaaaaaa")).toContain("Ranked");
    expect(text("aaaaaaaaaaaa")).toContain("10:00");
    // The stage is its picture's: no name (bug report #407).
    expect(text("aaaaaaaaaaaa")).not.toContain("Final Destination");
    const eye = container.querySelector('[data-stream="aaaaaaaaaaaa"] [data-testid="spectators"]')!;
    expect(eye.textContent).toBe("12");
    expect(text("bbbbbbbbbbbb")).toContain("Game 2 · 1-0");
    expect(text("bbbbbbbbbbbb")).toContain("1:05");
    expect(text("cccccccccccc")).toContain(Messages.betweenGames());
  });

  it("sorts by the game clock, not by when the set began", () => {
    // Production 2026-10-15: rows by set start showed clocks of 1:26, 2:27, 0:53, 0:37 ... 7:19.
    const later = game("dddddddddddd", "2026-10-14T01:50:00Z", {
      game: { number: 3, place: 3, startedAt: "2026-10-14T02:09:30Z", stageId: 0x02, state: "playing" },
    });
    const over = game("eeeeeeeeeeee", "2026-10-14T02:09:50Z", {
      game: { number: 1, place: 1, startedAt: "2026-10-14T02:09:50Z", stageId: 0x02, state: "over" },
    });
    const { container } = view({ kind: "ready", games: [over, ...games, later] });
    const rows = Array.from(container.querySelectorAll("button[data-stream]"));
    expect(rows.map((r) => r.getAttribute("data-stream"))).toEqual([
      "dddddddddddd",
      "bbbbbbbbbbbb",
      "aaaaaaaaaaaa",
      "cccccccccccc",
      "eeeeeeeeeeee",
    ]);
  });

  it("watches a game on a click, but not the player's own", () => {
    const onWatch = vi.fn();
    const { container } = view({ kind: "ready", games }, { onWatch });
    for (const id of ["aaaaaaaaaaaa", "bbbbbbbbbbbb", "cccccccccccc"]) {
      fireEvent.click(container.querySelector(`[data-stream="${id}"]`)!);
    }
    expect(onWatch.mock.calls.map((c) => c[0].id)).toEqual(["aaaaaaaaaaaa", "cccccccccccc"]);
    expect(container.querySelector('[data-stream="bbbbbbbbbbbb"]')!.textContent).toContain(Messages.yourGame());
  });

  it("closes a row's tooltip when the list scrolls", async () => {
    vi.useFakeTimers();
    try {
      const { container } = view({ kind: "ready", games });
      fireEvent.mouseOver(container.querySelector('[data-stream="aaaaaaaaaaaa"]')!);
      await act(async () => {
        await vi.advanceTimersByTimeAsync(1000);
      });
      expect(screen.getByRole("tooltip").textContent).toBe(Messages.watchTooltip());
      fireEvent.scroll(container.querySelector("ul")!);
      await act(async () => {
        await vi.advanceTimersByTimeAsync(1000);
      });
      expect(screen.queryByRole("tooltip")).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it("marks the game being watched, and waits for one watch at a time", () => {
    const onWatch = vi.fn();
    const { container } = view(
      { kind: "ready", games },
      {
        onWatch,
        watching: { status: "watching", stream: "aaaaaaaaaaaa", waitingForGame: false },
        startingId: "cccccccccccc",
      },
    );
    expect(container.querySelector('[data-stream="aaaaaaaaaaaa"]')!.textContent).toContain(Messages.watching());
    fireEvent.click(container.querySelector('[data-stream="aaaaaaaaaaaa"]')!);
    fireEvent.click(container.querySelector('[data-stream="cccccccccccc"]')!);
    expect(onWatch).not.toHaveBeenCalled();
  });

  it("turns Auto play on and off", () => {
    const onAutoPlayChange = vi.fn();
    const { container } = view({ kind: "ready", games }, { onAutoPlayChange });
    fireEvent.click(container.querySelector(`input[aria-label="${Messages.autoPlay()}"]`)!);
    expect(onAutoPlayChange).toHaveBeenCalledWith(true);
  });

  it("opens Multiview from its button, pressed while its window is open", () => {
    const onOpenMultiview = vi.fn();
    const v = view({ kind: "ready", games }, { onOpenMultiview });
    const button = v.getByTestId("open-multiview");
    expect(button.textContent).toBe(Messages.multiview());
    expect(button.className).toMatch(/outlined/i);
    fireEvent.click(button);
    expect(onOpenMultiview).toHaveBeenCalledTimes(1);
    cleanup();
    const open = view({ kind: "ready", games }, { onOpenMultiview, multiviewOpen: true });
    expect(open.getByTestId("open-multiview").className).toMatch(/contained/i);
    cleanup();
    // Without it (the list's own tests, the logged-out page): no button.
    expect(view({ kind: "ready", games }).queryByTestId("open-multiview")).toBeNull();
  });

  it("puts ended streams at the bottom with a red ENDED, still watchable", () => {
    const onWatch = vi.fn();
    const ended = game("dddddddddddd", "2026-10-14T02:09:00Z", {
      game: { number: 2, place: 2, startedAt: "2026-10-14T02:09:30Z", stageId: 0x02, state: "over" },
    });
    const { container } = view({ kind: "ready", games: [ended, ...games] }, { onWatch });
    const rows = Array.from(container.querySelectorAll("button[data-stream]"));
    expect(rows.map((r) => r.getAttribute("data-stream"))).toEqual([
      "bbbbbbbbbbbb",
      "aaaaaaaaaaaa",
      "cccccccccccc",
      "dddddddddddd",
    ]);
    const time = container.querySelector('[data-stream="dddddddddddd"] [data-testid="game-time"]')!;
    expect(time.textContent).toBe(Messages.ended());
    expect(time.className).toMatch(/ended/);
    fireEvent.click(container.querySelector('[data-stream="dddddddddddd"]')!);
    expect(onWatch.mock.calls.map((c) => c[0].id)).toEqual(["dddddddddddd"]);
  });

  it("sorts by Elo: the players' average, games without a placed player next, ended streams last", () => {
    const rated = (id: string, ratings: (number | undefined)[], patch: Partial<LiveGameEntry> = {}) => {
      const g = game(id, "2026-10-14T02:00:00Z", patch);
      return { ...g, players: g.players.map((p, i) => ({ ...p, rating: ratings[i] })) };
    };
    const list = [
      rated("aaaaaaaaaaaa", [1500, 1500]),
      rated("bbbbbbbbbbbb", [1900, 1300]),
      // The only placed player's rating: 1550.
      rated("cccccccccccc", [1550, undefined], {
        game: { number: 2, place: 2, startedAt: "2026-10-14T02:05:00Z", stageId: 0x02, state: "between" },
      }),
      rated("dddddddddddd", [undefined, undefined]),
      rated("eeeeeeeeeeee", [2400, 2400], {
        game: { number: 1, place: 1, startedAt: "2026-10-14T02:00:00Z", stageId: 0x02, state: "over" },
      }),
    ];
    const order = (c: HTMLElement) =>
      Array.from(c.querySelectorAll("button[data-stream]")).map((r) => r.getAttribute("data-stream"));
    const { container } = view({ kind: "ready", games: list }, { sort: "elo" });
    expect(order(container)).toEqual(["bbbbbbbbbbbb", "cccccccccccc", "aaaaaaaaaaaa", "dddddddddddd", "eeeeeeeeeeee"]);
    // The Elo isn't shown anywhere.
    expect(container.textContent).not.toMatch(/1600|1550|1500/);
  });

  it("changes the sort from the menu", () => {
    const onSortChange = vi.fn();
    const v = view({ kind: "ready", games }, { onSortChange });
    fireEvent.mouseDown(v.getByRole("combobox", { name: Messages.sort() }));
    fireEvent.click(v.getByRole("option", { name: Messages.sortElo() }));
    expect(onSortChange).toHaveBeenCalledWith("elo");
  });

  it("searches the players by name or connect code, in any case", () => {
    const v = view({ kind: "ready", games });
    const search = v.container.querySelector('input[data-testid="search"]')!;
    const order = () =>
      Array.from(v.container.querySelectorAll("button[data-stream]")).map((r) => r.getAttribute("data-stream"));
    fireEvent.change(search, { target: { value: "  CY " } });
    expect(order()).toEqual(["bbbbbbbbbbbb"]);
    fireEvent.change(search, { target: { value: "bob#" } });
    expect(order()).toEqual(["aaaaaaaaaaaa", "cccccccccccc"]);
    fireEvent.change(search, { target: { value: "zed" } });
    expect(order()).toEqual([]);
    expect(v.getByText(Messages.noMatch("zed"))).toBeTruthy();
    fireEvent.click(v.getByRole("button", { name: Messages.clearSearch() }));
    expect(order()).toHaveLength(3);
  });

  it("leaves the featured game and the Twitch row alone while searching, and lists the featured game if it matches", () => {
    const v = view(
      { kind: "ready", games },
      {
        showFeatured: true,
        streams: [stream("zed", 3)],
        twitchAction: <button type="button">connect</button>,
      },
    );
    const featuredId = v.getByTestId("featured-game").getAttribute("data-stream")!;
    const rows = () =>
      Array.from(v.container.querySelectorAll("button[data-stream]")).map((r) => r.getAttribute("data-stream"));
    expect(rows()).not.toContain(featuredId);
    // Beside the streams, the featured game is a card in one band with them.
    expect(v.getByTestId("featured-game").parentElement).toBe(v.getByTestId("twitch-row").parentElement);
    const search = v.container.querySelector('input[data-testid="search"]')!;
    fireEvent.change(search, { target: { value: "zzz-nobody" } });
    expect(v.getByTestId("featured-game").getAttribute("data-stream")).toBe(featuredId);
    expect(v.getAllByTestId("twitch-card")).toHaveLength(1);
    expect(v.getByText(Messages.noMatch("zzz-nobody"))).toBeTruthy();
    const name = games.find((g) => g.id === featuredId)!.players[0].displayName;
    fireEvent.change(search, { target: { value: name } });
    expect(rows()).toContain(featuredId);
  });

  it("puts the list's bar, Live games with the search and sort, under the featured game and the Twitch row", () => {
    const v = view({ kind: "ready", games }, { showFeatured: true, streams: [stream("aaaaaaaaaaaa-a", 5)] });
    const heading = v.getByRole("heading", { level: 2, name: Messages.liveGames() });
    const bar = heading.parentElement!;
    expect(bar.contains(v.getByTestId("search"))).toBe(true);
    expect(bar.contains(v.getByTestId("sort"))).toBe(true);
    const after = (a: Element, b: Element) => (a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING) !== 0;
    expect(after(v.getByTestId("featured-game"), bar)).toBe(true);
    expect(after(v.getByTestId("twitch-row"), bar)).toBe(true);
    expect(after(bar, v.getAllByRole("listitem")[0])).toBe(true);
    expect(v.getByRole("heading", { level: 1 }).parentElement!.contains(v.getByTestId("search"))).toBe(false);
  });

  it("filters the list by the games picked with the games' icons right of the heading, every game with none", () => {
    const rex = game("dddddddddddd", "2026-10-14T02:07:00Z", { build: "rex-0.5" });
    const cobalt = game("eeeeeeeeeeee", "2026-10-14T02:08:00Z", { build: "cobalt-1.35" });
    const v = view(
      { kind: "ready", games: [...games, rex, cobalt] },
      { gameArt: (g) => <i data-testid={`art-${g}`} /> },
    );
    const filter = v.getByTestId("live-game-filter");
    expect(v.getByRole("heading", { level: 2, name: Messages.liveGames() }).nextElementSibling).toBe(filter);
    expect(within(filter).getByTestId("art-pplus")).toBeTruthy();
    expect(within(filter).getByTestId("art-rex-0.5")).toBeTruthy();
    const pressed = () =>
      within(filter)
        .getAllByRole("button")
        .map((b) => b.getAttribute("aria-pressed"));
    // None picked as it opens, every game listed, and no Reset.
    expect(pressed()).toEqual(["false", "false", "false"]);
    expect(v.queryByTestId("live-game-filter-reset")).toBeNull();
    const shown = () =>
      v.getAllByRole("listitem").map((li) => li.querySelector("[data-stream]")!.getAttribute("data-stream"));
    expect(shown()).toHaveLength(5);
    // A click lists that game's games alone; another adds its game's.
    fireEvent.click(v.getByTestId("live-game-filter-rex-0.5"));
    expect(v.getByTestId("live-game-filter-rex-0.5").getAttribute("aria-pressed")).toBe("true");
    expect(shown()).toEqual(["dddddddddddd"]);
    fireEvent.click(v.getByTestId("live-game-filter-cobalt-1.35"));
    expect([...shown()].sort()).toEqual(["dddddddddddd", "eeeeeeeeeeee"]);
    // Reset unpicks them all.
    fireEvent.click(v.getByTestId("live-game-filter-reset"));
    expect(pressed()).toEqual(["false", "false", "false"]);
    expect(shown()).toHaveLength(5);
    expect(v.queryByTestId("live-game-filter-reset")).toBeNull();
    // Unpicking the last one picked lists every game again.
    fireEvent.click(v.getByTestId("live-game-filter-pplus"));
    expect(shown()).toHaveLength(3);
    fireEvent.click(v.getByTestId("live-game-filter-pplus"));
    expect(shown()).toHaveLength(5);
  });

  it("keeps a picked game's icon once its live games end, listing none", () => {
    const rex = game("dddddddddddd", "2026-10-14T02:07:00Z", { build: "rex-0.5" });
    const v = view({ kind: "ready", games: [...games, rex] });
    fireEvent.click(v.getByTestId("live-game-filter-rex-0.5"));
    v.rerender(
      <SpectateView
        state={{ kind: "ready", games }}
        uid={ME}
        autoPlay={false}
        onAutoPlayChange={vi.fn()}
        onWatch={vi.fn()}
        onRetry={vi.fn()}
        onLogIn={vi.fn()}
        now={NOW}
      />,
    );
    expect(v.getByTestId("live-game-filter-rex-0.5").getAttribute("aria-pressed")).toBe("true");
    expect(v.queryAllByRole("listitem")).toHaveLength(0);
    expect(v.getByText(Messages.noGames())).toBeTruthy();
    fireEvent.click(v.getByTestId("live-game-filter-reset"));
    expect(v.getAllByRole("listitem")).toHaveLength(3);
    expect(v.queryByTestId("live-game-filter")).toBeNull();
  });

  it("tells Auto play the games the filter picked, none as it opens", () => {
    const rex = game("dddddddddddd", "2026-10-14T02:07:00Z", { build: "rex-0.5" });
    const onPickedChange = vi.fn();
    const v = view({ kind: "ready", games: [...games, rex] }, { onPickedChange });
    expect(onPickedChange).toHaveBeenLastCalledWith([], []);
    fireEvent.click(v.getByTestId("live-game-filter-rex-0.5"));
    expect(onPickedChange).toHaveBeenLastCalledWith(["rex-0.5"], []);
    fireEvent.click(v.getByTestId("live-game-filter-rex-0.5"));
    expect(onPickedChange).toHaveBeenLastCalledWith([], []);
  });

  it("opens with the games the page remembered picked", () => {
    const rex = game("dddddddddddd", "2026-10-14T02:07:00Z", { build: "rex-0.5" });
    const onPickedChange = vi.fn();
    const v = view({ kind: "ready", games: [...games, rex] }, { initialPickedGames: ["rex-0.5"], onPickedChange });
    expect(v.getByTestId("live-game-filter-rex-0.5").getAttribute("aria-pressed")).toBe("true");
    expect(v.getAllByRole("listitem")).toHaveLength(1);
    expect(onPickedChange).toHaveBeenLastCalledWith(["rex-0.5"], []);
  });

  it("says so, with a Reset, when no picked game is live under another game's featured game", () => {
    const v = view({ kind: "ready", games }, { initialPickedGames: ["rex-0.5"], showFeatured: true });
    expect(v.getByTestId("featured-game")).toBeTruthy();
    expect(v.queryAllByRole("listitem")).toHaveLength(0);
    expect(v.getByText("No live games right now.")).toBeTruthy();
    fireEvent.click(v.getByTestId("live-games-empty-reset"));
    expect(v.getAllByRole("listitem").length).toBe(games.length - 1);
  });

  it("opens a remembered retired release as the game's release now, without games the table no longer has", () => {
    expect(pickedGamesOf(["cobalt-1.35", "cobalt-1.34", "rex-0.5", "pplus", "pex-1.8", "gone-1.0"])).toEqual([
      "cobalt-1.35.2",
      "rex-0.5",
      "pplus",
      "pex-1.8",
    ]);
    expect(pickedGamesOf({ a: 1 })).toEqual([]);
  });

  it("filters the list by the modes ticked in the filter's menu, every mode with none (bug report #1169)", () => {
    const rex = game("dddddddddddd", "2026-10-14T02:07:00Z", { build: "rex-0.5" });
    const onPickedChange = vi.fn();
    const v = view({ kind: "ready", games: [...games, rex] }, { onPickedChange });
    const shown = () =>
      Array.from(v.container.querySelectorAll("button[data-stream]")).map((r) => r.getAttribute("data-stream"));
    fireEvent.click(v.getByTestId("mode-filter"));
    const modes = () => screen.getAllByRole("menuitemcheckbox");
    const reset = () => screen.getByTestId("mode-filter-reset");
    // Each mode with its live games' number; none ticked as it opens, so nothing to reset.
    expect(modes().map((m) => m.textContent)).toEqual(["Ranked2", "Unranked1", "Direct1", "Room0", "2v20"]);
    expect(modes().every((m) => m.getAttribute("aria-checked") === "false")).toBe(true);
    expect(reset().getAttribute("aria-disabled")).toBe("true");
    expect(shown()).toHaveLength(4);
    // The menu stays open: several can be ticked.
    fireEvent.click(screen.getByTestId("mode-filter-direct"));
    expect(shown()).toEqual(["bbbbbbbbbbbb"]);
    fireEvent.click(screen.getByTestId("mode-filter-ranked"));
    expect([...shown()].sort()).toEqual(["aaaaaaaaaaaa", "bbbbbbbbbbbb", "dddddddddddd"]);
    expect(onPickedChange).toHaveBeenLastCalledWith([], ["direct", "ranked"]);
    // With a game picked too, a game of both; Reset clears the modes only.
    fireEvent.click(v.getByTestId("live-game-filter-rex-0.5"));
    expect(shown()).toEqual(["dddddddddddd"]);
    expect(modes()[1].textContent).toBe("Unranked0");
    fireEvent.click(reset());
    expect(onPickedChange).toHaveBeenLastCalledWith(["rex-0.5"], []);
    fireEvent.click(v.getByTestId("live-game-filter-rex-0.5"));
    expect(shown()).toHaveLength(4);
  });

  it("opens with the modes the page remembered, and an empty list's Reset clears them", () => {
    const v = view(
      { kind: "ready", games },
      { initialPickedModes: pickedModesOf(["room", "gone"]), showFeatured: true },
    );
    expect(v.queryAllByRole("listitem")).toHaveLength(0);
    expect(v.getByText(Messages.noGames())).toBeTruthy();
    fireEvent.click(v.getByTestId("live-games-empty-reset"));
    expect(v.getAllByRole("listitem").length).toBe(games.length - 1);
    expect(pickedModesOf("ranked")).toEqual([]);
  });

  it("has no game filter while every live game is one game's", () => {
    expect(view({ kind: "ready", games }).queryByTestId("live-game-filter")).toBeNull();
  });

  it("shows a mod's own fighter as its game's picture, and P+'s icon for a character P+ has", () => {
    const rex = game("dddddddddddd", "2026-10-14T02:07:00Z", {
      build: "rex-0.5",
      players: [
        // Cloud, a REX fighter, and Marth (a kind P+ has).
        { uid: "c", displayName: "cloud", connectCode: "CL#1", characterId: 0x4f, costume: 0, teamId: null, wins: 0 },
        { uid: "m", displayName: "marth", connectCode: "MA#1", characterId: 0x13, costume: 0, teamId: null, wins: 0 },
      ],
    });
    useGameAssets.setState({ state: { manifest: { stocks: { marth: { file: "stocks/marth.png" } } } } as never });
    const v = view({ kind: "ready", games: [rex] }, { gameArt: (g) => <i data-testid={`art-${g}`} /> });
    useGameAssets.setState({ state: null });
    const placeholders = v.getAllByTestId("stock-placeholder");
    expect(placeholders).toHaveLength(1);
    expect(within(placeholders[0]).getByTestId("art-rex-0.5")).toBeTruthy();
  });

  it("shows the game's picture on a tile of its colour where the player has no picture of the stage", () => {
    // No stage pictures here (none extracted): the game isn't on this computer.
    const vbrawl = [
      game("ffffffffffff", "2026-10-14T02:07:00Z", { build: "vbrawl-v4" }),
      game("gggggggggggg", "2026-10-14T02:06:00Z", { build: "vbrawl-v4" }),
    ];
    const v = view(
      { kind: "ready", games: vbrawl },
      { showFeatured: true, gameArt: (g, size) => <i data-testid={`art-${g}`} data-size={size} /> },
    );
    const tiles = v.getAllByTestId("stage-placeholder");
    // The featured game's and the other's row.
    expect(tiles).toHaveLength(2);
    expect(v.getByTestId("featured-game").contains(tiles[0])).toBe(true);
    for (const tile of tiles) {
      expect(within(tile).getByTestId("art-vbrawl-v4")).toBeTruthy();
      expect(tile.style.getPropertyValue("--game")).toBe("#b8343a");
    }
    expect(tiles.map((t) => within(t).getByTestId("art-vbrawl-v4").getAttribute("data-size"))).toEqual(["64", "36"]);
  });

  it("shows a landscape on the game's colour where the launcher has no picture of the game either", () => {
    const v = view({ kind: "ready", games: [game("ffffffffffff", "2026-10-14T02:07:00Z", { build: "rex-0.5" })] });
    const tile = v.getByTestId("stage-placeholder");
    expect(tile.querySelector("svg")).not.toBeNull();
    expect(tile.style.getPropertyValue("--game")).toBe("#7b55bc");
  });

  it("shows extracted character portraits and names from the player's mod card when available", async () => {
    resetGameCharacterIcons();
    const prevLauncher = window.launcher;
    const gameCharacterIcons = vi.fn(async (id: string) =>
      id === "rex-raturdays-1.2.0"
        ? {
            "79": { file: "games/rex-raturdays-1.2.0/characters/79.png", name: "Cloud" },
            "154": { file: "games/rex-raturdays-1.2.0/characters/154.png", name: "Excitebike" },
          }
        : null,
    );
    window.launcher = {
      ...prevLauncher,
      gameAssets: {
        ...(prevLauncher?.gameAssets ?? ({} as never)),
        gameStageIcons: vi.fn(async () => null),
        gameCharacterIcons,
      },
    };
    const raturdays = game("eeeeeeeeeeee", "2026-10-14T02:07:00Z", {
      build: "rex-raturdays-1.2.0",
      players: [
        { uid: "c", displayName: "cloud", connectCode: "CL#1", characterId: 79, costume: 0, teamId: null, wins: 0 },
        { uid: "e", displayName: "bike", connectCode: "EB#1", characterId: 154, costume: 0, teamId: null, wins: 0 },
      ],
    });
    try {
      useGameAssets.setState({
        state: { manifest: { extractedAt: "2026-12-09T00:00:00Z", stocks: {} } } as never,
      });
      const v = view({ kind: "ready", games: [raturdays] }, { gameArt: (g) => <i data-testid={`art-${g}`} /> });
      await act(async () => {
        await Promise.resolve();
      });
      expect(gameCharacterIcons).toHaveBeenCalledWith("rex-raturdays-1.2.0");
      expect(v.queryAllByTestId("stock-placeholder")).toHaveLength(0);
      const imgs = Array.from(v.container.querySelectorAll("img"));
      expect(
        imgs.map((img) => ({
          src: img.getAttribute("src"),
          name: img.getAttribute("aria-label"),
          alt: img.getAttribute("alt"),
        })),
      ).toEqual(
        expect.arrayContaining([
          { src: "game-asset://cache/games/rex-raturdays-1.2.0/characters/79.png", name: "Cloud", alt: "Cloud" },
          {
            src: "game-asset://cache/games/rex-raturdays-1.2.0/characters/154.png",
            name: "Excitebike",
            alt: "Excitebike",
          },
        ]),
      );
      // (Our tooltip, not the browser's.)
      expect(imgs.some((img) => img.hasAttribute("title"))).toBe(false);
      fireEvent.mouseOver(screen.getAllByAltText("Cloud")[0]);
      expect((await screen.findByRole("tooltip")).textContent).toBe("Cloud");
    } finally {
      window.launcher = prevLauncher;
      useGameAssets.setState({ state: null });
      resetGameCharacterIcons();
    }
  });

  it("ticks the games' clocks without drawing the rows again", () => {
    const onWatch = vi.fn();
    const v = view({ kind: "ready", games }, { onWatch });
    expect(v.getAllByTestId("game-time")[0].textContent).toBe("1:05");
    characterIcons.calls = 0;
    v.rerender(
      <SpectateView
        state={{ kind: "ready", games }}
        uid={ME}
        autoPlay={false}
        onAutoPlayChange={vi.fn()}
        onWatch={onWatch}
        onRetry={vi.fn()}
        onLogIn={vi.fn()}
        now={NOW + 2000}
      />,
    );
    expect(v.getAllByTestId("game-time")[0].textContent).toBe("1:07");
    expect(characterIcons.calls).toBe(0);
  });

  it("ticks the clocks by itself without a time given, without drawing the rows again", () => {
    vi.useFakeTimers({ now: NOW, toFake: ["Date", "setInterval", "clearInterval"] });
    try {
      const v = view({ kind: "ready", games }, { now: undefined });
      expect(v.getAllByTestId("game-time")[0].textContent).toBe("1:05");
      characterIcons.calls = 0;
      act(() => {
        vi.advanceTimersByTime(2000);
      });
      expect(v.getAllByTestId("game-time")[0].textContent).toBe("1:07");
      expect(characterIcons.calls).toBe(0);
    } finally {
      vi.useRealTimers();
    }
  });

  it("shows the first rows and adds the next ones each time the list's end comes near", () => {
    const observers: { cb: IntersectionObserverCallback; on: boolean }[] = [];
    vi.stubGlobal(
      "IntersectionObserver",
      class {
        o: { cb: IntersectionObserverCallback; on: boolean };
        constructor(cb: IntersectionObserverCallback) {
          this.o = { cb, on: false };
          observers.push(this.o);
        }
        observe() {
          this.o.on = true;
        }
        disconnect() {
          this.o.on = false;
        }
      },
    );
    try {
      const many = Array.from({ length: ROWS_STEP * 2 + 5 }, (_, i) =>
        game(`g${String(i).padStart(11, "0")}`, new Date(NOW - (i + 1) * 60_000).toISOString()),
      );
      const { container } = view({ kind: "ready", games: many });
      const rows = () => container.querySelectorAll("[data-stream]").length;
      const near = () =>
        act(() => {
          const o = observers.filter((x) => x.on).at(-1)!;
          o.cb([{ isIntersecting: true } as IntersectionObserverEntry], {} as IntersectionObserver);
        });
      expect(rows()).toBe(ROWS_STEP);
      // Newest first: the rows shown are the newest games.
      expect(container.querySelector("[data-stream]")!.getAttribute("data-stream")).toBe(many[0].id);
      near();
      expect(rows()).toBe(ROWS_STEP * 2);
      near();
      expect(rows()).toBe(many.length);
      // Every row shown: nothing left to watch for.
      expect(observers.some((x) => x.on)).toBe(false);
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it("shows the empty, logged-out and unreachable states", () => {
    expect(view({ kind: "ready", games: [] }).getByText(Messages.noGames())).toBeTruthy();
    expect(view({ kind: "logged-out" }).getByText(Messages.logIn())).toBeTruthy();
    expect(view({ kind: "unreachable" }).getByText(Messages.retry())).toBeTruthy();
  });

  it("shows a player's small profile card when their name is hovered, not a code tooltip", async () => {
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    const v = render(
      <QueryClientProvider client={client}>
        <SpectateView
          state={{ kind: "ready", games: [games[0]] }}
          uid={ME}
          autoPlay={false}
          onAutoPlayChange={vi.fn()}
          onWatch={vi.fn()}
          onRetry={vi.fn()}
          onLogIn={vi.fn()}
          now={NOW}
        />
      </QueryClientProvider>,
    );
    const name = v.getByText("bob");
    expect(name.closest("[title]")).toBeNull();
    fireEvent.mouseOver(name);
    const card = await v.findByTestId("mini-profile", undefined, { timeout: 3000 });
    expect(card.textContent).toContain("BOB#2");
    expect(card.textContent).toContain("Sweden");
    expect(fetchProfile).toHaveBeenCalledWith("aaaaaaaaaaaa-b");
  });

  it("keeps the small profile card while the cursor moves onto it, and its clicks don't watch the game", async () => {
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    const onWatch = vi.fn();
    const v = render(
      <QueryClientProvider client={client}>
        <SpectateView
          state={{ kind: "ready", games: [games[0]] }}
          uid={ME}
          autoPlay={false}
          onAutoPlayChange={vi.fn()}
          onWatch={onWatch}
          onRetry={vi.fn()}
          onLogIn={vi.fn()}
          now={NOW}
        />
      </QueryClientProvider>,
    );
    const name = v.getByText("bob");
    fireEvent.mouseOver(name);
    const card = await v.findByTestId("mini-profile", undefined, { timeout: 3000 });
    fireEvent.mouseLeave(name);
    fireEvent.mouseOver(card);
    await new Promise((resolve) => setTimeout(resolve, 400));
    expect(v.queryByTestId("mini-profile")).not.toBeNull();
    fireEvent.click(card);
    expect(onWatch).not.toHaveBeenCalled();
  });

  it("shows a player's flag before their name, and none for a player without one", () => {
    const flagged: LiveGameEntry = {
      ...games[0],
      players: [{ ...games[0].players[0], country: "jp" }, games[0].players[1]],
    };
    const { container } = view({ kind: "ready", games: [flagged] });
    const row = container.querySelector(`[data-stream="${flagged.id}"]`)!;
    const flags = Array.from(row.querySelectorAll("[title]")).map((f) => f.getAttribute("title"));
    expect(flags).toEqual(["Japan"]);
  });

  it("shows each player's rank before their name, and nothing for one without a rank (bug report #1044)", () => {
    const ranked: LiveGameEntry = {
      ...games[0],
      players: [
        { ...games[0].players[0], rank: { tier: "diamond", division: 2 } },
        { ...games[0].players[1], rank: null },
      ],
    };
    const shown = (entry: LiveGameEntry) => {
      const { container, unmount } = view({ kind: "ready", games: [entry] });
      const parts = container.querySelectorAll<HTMLElement>(
        '[data-testid="live-players"] [data-tier], [data-testid="live-players"] [class*=name]',
      );
      const result = Array.from(parts).map((e) => e.dataset.tier ?? e.textContent);
      unmount();
      return result;
    };
    expect(shown(ranked)).toEqual(["diamond", "ann", "bob"]);
    expect(shown(games[0])).toEqual(["ann", "bob"]);
  });

  it("counts the game's time and the set's score", () => {
    expect(gameClock("2026-10-14T02:05:55Z", NOW)).toBe("4:05");
    expect(gameClock("2026-10-14T02:15:00Z", NOW)).toBe("0:00");
    expect(setScore(games[0])).toBeNull();
    expect(setScore(games[1])).toBe("1-0");
    const teams = game("dddddddddddd", "2026-10-14T02:00:00Z", {
      isTeams: true,
      players: [
        { uid: "1", displayName: "a", connectCode: "A#1", characterId: 1, costume: 0, teamId: 0, wins: 2 },
        { uid: "2", displayName: "b", connectCode: "B#1", characterId: 1, costume: 0, teamId: 0, wins: 2 },
        { uid: "3", displayName: "c", connectCode: "C#1", characterId: 1, costume: 0, teamId: 1, wins: 1 },
        { uid: "4", displayName: "d", connectCode: "D#1", characterId: 1, costume: 0, teamId: 1, wins: 1 },
      ],
    });
    expect(setScore(teams)).toBe("2-1");
  });
});
