import type { SocialPlayer, SocialState } from "@social/types";
import type { LiveGameEntry } from "@spectate/types";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { useAccount } from "@/lib/hooks/use_account";
import { ROWS_STEP } from "@/lib/hooks/use_rows_shown";
import { useSocial } from "@/lib/social/use_social";
import { createServiceProvider } from "@/services";
import type { Services } from "@/services/types";
import { useGameAssets } from "@/styles/game_theme";

import { OnlinePlayers } from "./online_players";

const players: SocialPlayer[] = [
  { uid: "a", displayName: "Lucas", connectCode: "LUCA#5", country: "se", main: "marth" },
  { uid: "b", displayName: "Ness", connectCode: "NESS#44" },
  { uid: "c", displayName: "Dice", connectCode: "DICE#1", main: "random" },
  // A character the disc's card has no stock icon for.
  { uid: "d", displayName: "Odd", connectCode: "ODD#2", main: "unknown_char" },
];

const toasts = { showError: () => {}, showInfo: () => {}, showWarning: () => {}, showSuccess: () => {} };
const { ServiceProvider } = createServiceProvider({
  services: { notificationService: toasts } as unknown as Services,
});

function renderList(disc: boolean, friends: SocialState["friends"]["friends"] = [], online: SocialPlayer[] = players) {
  useGameAssets
    .getState()
    .setState({ manifest: { stocks: disc ? { marth: { file: "theme/stocks/marth.png" } } : {} } } as any);
  useAccount.setState({ user: { uid: "me" }, userData: { playKey: {} } } as any);
  const state: SocialState = {
    status: "online",
    online,
    room: null,
    ignored: [],
    invites: [],
    friends: { loaded: true, friends, incoming: [], outgoing: [] },
    requestPopups: [],
    conversations: {},
  };
  useSocial.setState({ state, tabs: [] } as any);
  render(
    <QueryClientProvider client={new QueryClient()}>
      <ServiceProvider>
        <OnlinePlayers />
      </ServiceProvider>
    </QueryClientProvider>,
  );
}

const rowOf = (name: string) => screen.getByText(name).closest("[role=button]") as HTMLElement;

afterEach(() => {
  vi.restoreAllMocks();
  cleanup();
  // The open tab is remembered (the Friends tab test).
  localStorage.clear();
  useGameAssets.setState({ state: null });
});

describe("OnlinePlayers mains", () => {
  it("puts each main before the name, and a dot for players without one", () => {
    renderList(true);
    expect(within(rowOf("Lucas")).getByTestId("stock-marth")).toBeTruthy();
    expect(within(rowOf("Dice")).getByTestId("stock-random")).toBeTruthy();
    for (const name of ["Ness", "Odd"]) {
      const slot = within(rowOf(name)).getByTestId("online-main");
      expect(slot.querySelector("img, svg")).toBeNull();
      // Never the character's name tag (too wide for the slot).
      expect(slot.textContent).toBe("");
    }
    // The slot comes first, before the name.
    expect(rowOf("Lucas").firstElementChild?.getAttribute("data-testid")).toBe("online-main");
  });

  it("has no main column without a disc (no stock icons)", () => {
    renderList(false);
    expect(screen.queryAllByTestId("online-main")).toHaveLength(0);
    expect(rowOf("Lucas")).toBeTruthy();
  });
});

describe("OnlinePlayers flags", () => {
  const flagOf = (row: HTMLElement) => row.querySelector("[class*=flag] img, [class*=flag] svg, [class*=flag] [title]");

  it("shows a flagged player's flag before the invite, however narrow the list", () => {
    // A 220 px row whose name and code in full would take 400 (the rail is 272 px; the old rule hid every flag then).
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
      const width = this.closest("ul")?.className.includes("measure") ? 400 : 220;
      return { width, height: 30, top: 0, left: 0, right: width, bottom: 30, x: 0, y: 0 } as DOMRect;
    });
    renderList(true);
    const row = rowOf("Lucas");
    expect(flagOf(row)).toBeTruthy();
    expect(within(row).getByRole("button", { name: /invite/i })).toBeTruthy();
    expect(flagOf(rowOf("Ness"))).toBeNull();
  });

  it("shows online and offline friends' flags in the Friends tab", () => {
    renderList(true, [
      { uid: "a", displayName: "Lucas", connectCode: "LUCA#5", country: "se" },
      { uid: "z", displayName: "Away", connectCode: "AWAY#3", country: "fi" },
    ] as SocialState["friends"]["friends"]);
    fireEvent.click(screen.getByRole("tab", { name: /friends/i }));
    expect(flagOf(screen.getByTestId("friend-online-a"))).toBeTruthy();
    expect(within(screen.getByTestId("friend-online-a")).getByRole("button", { name: /invite/i })).toBeTruthy();
    expect(flagOf(screen.getByTestId("friend-offline-z"))).toBeTruthy();
  });
});

describe("OnlinePlayers country filter (bug report #1285)", () => {
  const online: SocialPlayer[] = [
    { uid: "a", displayName: "Lucas", connectCode: "LUCA#5", country: "se" },
    { uid: "b", displayName: "Ness", connectCode: "NESS#44" },
    { uid: "h", displayName: "Hana", connectCode: "HANA#1", country: "jp" },
    { uid: "k", displayName: "Kenji", connectCode: "KENJ#2", country: "jp" },
  ];
  const names = () => ["Lucas", "Ness", "Hana", "Kenji", "Aki", "Zed"].filter((n) => screen.queryByText(n));
  const openMenu = () => {
    if (!screen.queryByTestId("online-search")) {
      fireEvent.click(screen.getByTestId("online-search-toggle"));
    }
    fireEvent.click(screen.getByTestId("country-filter"));
  };
  const rows = () => screen.getAllByRole("menuitemradio").map((r) => r.textContent);

  it("lists the countries online by name with their players, and shows only the picked one's", () => {
    renderList(false, [], online);
    openMenu();
    expect(rows()).toEqual(["Japan2", "Sweden1"]);
    fireEvent.click(screen.getByTestId("country-filter-jp"));
    expect(names()).toEqual(["Hana", "Kenji"]);
    // On top of the typed name.
    fireEvent.change(screen.getByTestId("online-search"), { target: { value: "ken" } });
    expect(names()).toEqual(["Kenji"]);
    fireEvent.change(screen.getByTestId("online-search"), { target: { value: "lucas" } });
    expect(screen.getByText('Nobody online matches "lucas, Japan".')).toBeTruthy();
  });

  it("lists everyone again after Reset, the same country again, or closing the search", () => {
    renderList(false, [], online);
    for (const undo of [
      () => (openMenu(), fireEvent.click(screen.getByTestId("country-reset"))),
      () => (openMenu(), fireEvent.click(screen.getByTestId("country-filter-se"))),
      () => fireEvent.click(screen.getByTestId("online-search-toggle")),
    ]) {
      openMenu();
      fireEvent.click(screen.getByTestId("country-filter-se"));
      expect(names()).toEqual(["Lucas"]);
      undo();
      expect(names()).toEqual(["Lucas", "Ness", "Hana", "Kenji"]);
    }
  });

  it("keeps the search open with no name typed while the flag or its menu has the focus", () => {
    renderList(false, [], online);
    fireEvent.click(screen.getByTestId("online-search-toggle"));
    fireEvent.blur(screen.getByTestId("online-search"), { relatedTarget: screen.getByTestId("country-filter") });
    openMenu();
    fireEvent.blur(screen.getByTestId("online-search"), { relatedTarget: screen.getByTestId("country-filter-jp") });
    fireEvent.click(screen.getByTestId("country-filter-jp"));
    fireEvent.blur(screen.getByTestId("online-search"));
    expect(screen.getByTestId("online-search")).toBeTruthy();
    expect(names()).toEqual(["Hana", "Kenji"]);
  });

  it("filters the Friends tab too, offline friends with it", () => {
    renderList(
      false,
      [
        { uid: "a", displayName: "Lucas", connectCode: "LUCA#5", country: "se" },
        { uid: "h", displayName: "Hana", connectCode: "HANA#1", country: "jp" },
        { uid: "y", displayName: "Aki", connectCode: "AKI#7", country: "jp" },
        { uid: "z", displayName: "Zed", connectCode: "ZED#9" },
      ] as SocialState["friends"]["friends"],
      online,
    );
    fireEvent.click(screen.getByRole("tab", { name: /friends/i }));
    openMenu();
    expect(rows()).toEqual(["Japan2", "Sweden1"]);
    fireEvent.click(screen.getByTestId("country-filter-jp"));
    expect(names()).toEqual(["Hana", "Aki"]);
    // A friend's code the flag leaves out: no friend request is offered for it.
    fireEvent.change(screen.getByTestId("online-search"), { target: { value: "zed#9" } });
    expect(screen.getByTestId("friends-no-match")).toBeTruthy();
    expect(screen.queryByTestId("friends-search-request")).toBeNull();
  });
});

describe("OnlinePlayers on an admin account", () => {
  const offline = [
    { uid: "a", displayName: "Lucas", connectCode: "LUCA#5", banned: false },
    { uid: "me", displayName: "Me", connectCode: "ME#1", banned: false },
    { uid: "x", displayName: "Sleepy", connectCode: "SLEP#9", country: "se", banned: false },
    { uid: "y", displayName: "Cheater", connectCode: "CHET#66", banned: true },
  ];

  function renderAdmin(admin: boolean) {
    const adminPlayers = vi.fn(async (q?: string) =>
      offline.filter((p) => !q || p.displayName.toLowerCase().includes(q) || p.connectCode.toLowerCase().includes(q)),
    );
    const { ServiceProvider: Provider } = createServiceProvider({
      services: { notificationService: toasts, backendService: { adminPlayers } } as unknown as Services,
    });
    useGameAssets.getState().setState({ manifest: { stocks: {} } } as any);
    useAccount.setState({ user: { uid: "me" }, userData: { playKey: {}, admin } } as any);
    const state: SocialState = {
      status: "online",
      online: players,
      room: null,
      ignored: [],
      invites: [],
      friends: { loaded: true, friends: [], incoming: [], outgoing: [] },
      requestPopups: [],
      conversations: {},
    };
    useSocial.setState({ state, tabs: [] } as any);
    render(
      <QueryClientProvider client={new QueryClient()}>
        <Provider>
          <OnlinePlayers />
        </Provider>
      </QueryClientProvider>,
    );
    return adminPlayers;
  }

  it("lists offline players after the online ones (not the admin, not anyone online), dimmed, without the envelope", async () => {
    renderAdmin(true);
    await screen.findByText("Sleepy");
    const rows = Array.from(screen.getByTestId("online-players").querySelectorAll("[role=button]"));
    const names = rows.map((r) => r.textContent ?? "");
    expect(names.map((n) => n.replace(/#.*/, "").replace(/[A-Z]+$/, ""))).toHaveLength(players.length + 2);
    expect(names.slice(0, players.length).every((n) => !n.includes("Sleepy"))).toBe(true);
    expect(names[players.length]).toContain("Sleepy");
    expect(names[players.length + 1]).toContain("Cheater");
    expect(screen.queryByText("Me")).toBeNull();
    expect(screen.getByTestId("online-offline-header").textContent).toBe("Offline");
    const sleepy = rowOf("Sleepy");
    expect(sleepy.className).toMatch(/offline/);
    expect(within(sleepy).queryByRole("button", { name: /invite/i })).toBeNull();
    expect(rowOf("Cheater").className).toMatch(/banned/);
  });

  it("searches offline players on the server too", async () => {
    const adminPlayers = renderAdmin(true);
    await screen.findByText("Sleepy");
    fireEvent.click(screen.getByTestId("online-search-toggle"));
    fireEvent.change(screen.getByTestId("online-search"), { target: { value: "chet" } });
    await waitFor(() => expect(adminPlayers).toHaveBeenLastCalledWith("chet"));
    await waitFor(() => expect(screen.queryByText("Sleepy")).toBeNull());
    expect(rowOf("Cheater")).toBeTruthy();
    expect(screen.queryByText("Lucas")).toBeNull();
  });

  it("shows only online players to anyone else, and never asks for the rest", async () => {
    const adminPlayers = renderAdmin(false);
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 20));
    });
    expect(adminPlayers).not.toHaveBeenCalled();
    expect(screen.queryByTestId("online-offline-header")).toBeNull();
  });
});

describe("OnlinePlayers friends (docs/design/friends.md)", () => {
  const since = "2026-11-14T00:00:00Z";
  const friend = (p: SocialPlayer) => ({ ...p, since });
  const sendFriendRequest = vi.fn();
  const watch = vi.fn(async () => ({ ok: true }));

  function renderFriends(
    opts: { disc?: boolean; tab?: "online" | "friends"; fullRoom?: boolean; live?: LiveGameEntry[] } = {},
  ) {
    localStorage.setItem("ONLINE_PANEL_TAB", JSON.stringify(opts.tab ?? "online"));
    useGameAssets.getState().setState({
      manifest: { stocks: opts.disc === false ? {} : { marth: { file: "theme/stocks/marth.png" } } },
    } as any);
    useAccount.setState({ user: { uid: "me" }, userData: { playKey: {} } } as any);
    (window as any).launcher = {
      ...(window as any).launcher,
      social: { sendFriendRequest, acceptFriend: vi.fn(), declineFriend: vi.fn(), cancelFriendRequest: vi.fn() },
      spectate: { list: async () => ({ games: opts.live ?? [] }), watch },
    };
    const state: SocialState = {
      status: "online",
      you: "me",
      online: players,
      room: null,
      ignored: [],
      invites: [],
      friends: {
        loaded: true,
        // Lucas (a main) and Ness (none) online, Zed offline.
        friends: [
          friend(players[0]),
          friend(players[1]),
          { uid: "z", displayName: "Zed", connectCode: "ZED#9", since },
        ],
        incoming: [{ uid: "r", displayName: "Rae", connectCode: "RAE#3", since }],
        outgoing: [{ uid: "o", displayName: "Oli", connectCode: "OLI#4", since }],
      },
      requestPopups: [],
      conversations: {},
    };
    useSocial.setState({ state, tabs: [] } as any);
    const room = {
      code: "KFQB",
      host: "Lucas",
      players: opts.fullRoom ? 2 : 1,
      openSlots: 2,
      mode: "1v1",
      status: opts.fullRoom ? "playing" : "waiting",
      names: opts.fullRoom ? ["Lucas", "Xan"] : ["Lucas"],
      uids: opts.fullRoom ? ["a", "x"] : ["a"],
      joinable: !opts.fullRoom,
      name: "friday netplay",
      friends: true,
    };
    const { ServiceProvider: Provider } = createServiceProvider({
      services: {
        notificationService: toasts,
        backendService: { fetchRooms: async () => ({ online: 3, rooms: [room], updatedAt: "" }) },
      } as unknown as Services,
    });
    render(
      <QueryClientProvider client={new QueryClient()}>
        <Provider>
          <OnlinePlayers />
        </Provider>
      </QueryClientProvider>,
    );
  }

  it("puts friends first in Online, marked on their main or in the dot's place", () => {
    renderFriends();
    const rows = Array.from(screen.getByTestId("online-players").querySelectorAll("[role=button]"));
    const names = ["Lucas", "Ness", "Dice", "Odd"];
    expect(rows.map((r) => names.find((n) => r.textContent?.includes(n)))).toEqual(names);
    expect(within(rowOf("Lucas")).getByTestId("stock-marth")).toBeTruthy();
    expect(within(rowOf("Lucas")).getByTestId("online-friend")).toBeTruthy();
    expect(within(rowOf("Ness")).getByTestId("online-friend")).toBeTruthy();
    expect(within(rowOf("Dice")).queryByTestId("online-friend")).toBeNull();
    // The tabs: everyone online, friends online, and the requests waiting.
    expect(screen.getByTestId("online-tab-online").textContent).toBe("Online4");
    expect(screen.getByTestId("online-tab-friends").textContent).toBe("Friends21");
    expect(screen.getByTestId("friends-requests-badge").textContent).toBe("1");
  });

  it("marks a friend after the code without a disc", () => {
    renderFriends({ disc: false });
    expect(within(rowOf("Ness")).getByTestId("online-friend")).toBeTruthy();
    expect(screen.queryAllByTestId("online-main")).toHaveLength(0);
  });

  it("lists requests, friends online with what they do, offline friends and sent requests", async () => {
    renderFriends({ tab: "friends" });
    expect(within(screen.getByTestId("friend-incoming-r")).getByText("wants to be friends")).toBeTruthy();
    // Lucas is in a friends-only room the player can join.
    await screen.findByText("friday netplay · 1/2");
    expect(screen.getByTestId("friend-join-KFQB").textContent).toBe("JOIN");
    expect(within(screen.getByTestId("friend-online-b")).getByText("In the launcher")).toBeTruthy();
    expect(screen.getByTestId("friend-offline-z")).toBeTruthy();
    expect(within(screen.getByTestId("friend-outgoing-o")).getByText("Cancel")).toBeTruthy();
    // The offline ones fold.
    fireEvent.click(screen.getByTestId("friends-offline-toggle"));
    expect(screen.queryByTestId("friend-offline-z")).toBeNull();
  });

  it("offers WATCH, not FULL, for a full room's live game", async () => {
    const game: LiveGameEntry = {
      id: "room-KFQB-1",
      mode: "room",
      room: "KFQB",
      isTeams: false,
      startedAt: since,
      game: { number: 1, startedAt: since, stageId: 1, state: "playing" },
      players: ["a", "x"].map((uid) => ({
        uid,
        displayName: uid,
        connectCode: `${uid}#1`,
        characterId: 0,
        costume: 0,
        teamId: null,
        wins: 0,
      })),
    };
    renderFriends({ tab: "friends", fullRoom: true, live: [game] });
    await screen.findByText("friday netplay · 2/2");
    const pill = await screen.findByTestId("friend-watch-room-KFQB-1");
    expect(pill.textContent).toBe("WATCH");
    expect(screen.queryByTestId("friend-join-KFQB")).toBeNull();
    fireEvent.click(pill);
    expect(watch).toHaveBeenCalledWith("me", "room-KFQB-1");
  });

  it("says FULL for a full room with no game to watch", async () => {
    renderFriends({ tab: "friends", fullRoom: true });
    await screen.findByText("friday netplay · 2/2");
    expect(screen.getByTestId("friend-join-KFQB").textContent).toBe("FULL");
  });

  it("sends a request from the code box, says what happened, and closes", async () => {
    sendFriendRequest.mockResolvedValue({
      ok: true,
      status: "sent",
      player: { uid: "q", displayName: "Quin", connectCode: "QUIN#1", since },
    });
    renderFriends({ tab: "friends" });
    fireEvent.click(screen.getByTestId("friends-add-toggle"));
    fireEvent.change(screen.getByTestId("friends-add-code"), { target: { value: "quin#1" } });
    fireEvent.click(screen.getByTestId("friends-add-send"));
    await waitFor(() =>
      expect(screen.getByTestId("friends-add-result").textContent).toBe("Request sent to Quin (QUIN#1)."),
    );
    expect(sendFriendRequest).toHaveBeenCalledWith("quin#1");
    fireEvent.click(screen.getByRole("button", { name: "Close" }));
    expect(screen.queryByTestId("friends-add-box")).toBeNull();
  });

  it("offers a request for a searched code that is no friend's", async () => {
    renderFriends({ tab: "friends" });
    fireEvent.click(screen.getByTestId("online-search-toggle"));
    fireEvent.change(screen.getByTestId("online-search"), { target: { value: "abc#12" } });
    expect((await screen.findByTestId("friends-search-request")).textContent).toBe("Send a friend request to ABC#12");
  });
});

describe("OnlinePlayers long lists", () => {
  /** IntersectionObserver as the page has it; `near()` tells the last one watched that its marker came near the view. */
  function stubObserver() {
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
    return {
      near: () =>
        act(() => {
          const o = observers.filter((x) => x.on).at(-1)!;
          o.cb([{ isIntersecting: true } as IntersectionObserverEntry], {} as IntersectionObserver);
        }),
      watching: () => observers.some((x) => x.on),
    };
  }
  const many = (n: number, prefix: string): SocialPlayer[] =>
    Array.from({ length: n }, (_, i) => ({
      uid: `${prefix}${i}`,
      displayName: `${prefix}${i}`,
      connectCode: `P#${i}`,
    }));

  afterEach(() => vi.unstubAllGlobals());

  it("draws the online list a step at a time as it is scrolled down, from the top again for a search", () => {
    const io = stubObserver();
    const online = many(ROWS_STEP * 2 + 5, "p");
    renderList(false, [], online);
    const rows = () => within(screen.getByTestId("online-players")).queryAllByRole("button", { name: /^p\d+/ }).length;
    expect(rows()).toBe(ROWS_STEP);
    io.near();
    expect(rows()).toBe(ROWS_STEP * 2);
    io.near();
    expect(rows()).toBe(online.length);
    // Every row drawn: nothing left to watch for.
    expect(io.watching()).toBe(false);
    fireEvent.click(screen.getByTestId("online-search-toggle"));
    fireEvent.change(screen.getByTestId("online-search"), { target: { value: "p" } });
    expect(rows()).toBe(ROWS_STEP);
  });

  it("draws the Friends tab a step at a time, its sections in order", () => {
    const io = stubObserver();
    const friends = many(ROWS_STEP + 10, "f");
    renderList(false, friends as SocialState["friends"]["friends"], []);
    fireEvent.click(screen.getByRole("tab", { name: /friends/i }));
    const offline = () => screen.queryAllByTestId(/^friend-offline-/).length;
    expect(offline()).toBe(ROWS_STEP);
    expect(screen.getByTestId("friends-offline-toggle")).toBeTruthy();
    io.near();
    expect(offline()).toBe(friends.length);
    expect(io.watching()).toBe(false);
  });
});
