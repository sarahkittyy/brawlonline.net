import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, fireEvent, render, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { UserName } from "@/components/user_name/user_name";
import { useControllerCursor } from "@/lib/controller/use_controller_cursor";
import { useProfileView } from "@/lib/hooks/use_profile_view";
import type { PlayerProfile, ProfileRanked, ProfileUpdate } from "@/services/backend/types";

import { ProfileDialog } from "./profile_dialog";
import { ProfileGameContext, RANKED_GAMES } from "./ranked_games";

// Each game's Ranked as profiles show it (docs/design/profiles.md §11): Gold 2 on P+, Diamond 3 on Brawl, Silver 1 on
// Cobalt's ladder, none on REX.
const standing = (rank: ProfileRanked["rank"], rating: number | null, sets: number): ProfileRanked => ({
  rank,
  rating,
  setsPlayed: sets,
  setsToPlace: 0,
  wins: sets,
  losses: 0,
  position: rating ? 3 : null,
  rankedPlayers: 50,
});
const RANKED: Record<string, ProfileRanked> = {
  "": standing({ tier: "gold", division: 2 }, 1523, 20),
  "vbrawl-v4": standing({ tier: "diamond", division: 3 }, 1641, 31),
  "cobalt-1.34": standing({ tier: "silver", division: 1 }, 1262, 12),
};
const none = { ...standing(null, null, 0), setsToPlace: 5 };

let primaryGame = "vbrawl-v4";
const profileOf = (uid: string, game = ""): PlayerProfile => ({
  uid,
  displayName: uid === "me" ? "Sarah" : "Sonder",
  connectCode: uid === "me" ? "SARA#64" : "SOND#810",
  link: null,
  ranked: RANKED[game] ?? none,
  primaryGame,
  primaryRanked: RANKED[primaryGame] ?? none,
  mains: ["fox"],
});
const fetchProfile = vi.fn(async (uid: string, game?: string) => profileOf(uid, game));
const updateProfile = vi.fn(async (u: ProfileUpdate) => {
  if (u.primaryGame !== undefined) {
    primaryGame = u.primaryGame;
  }
  return profileOf("me");
});
vi.mock("@/services", () => ({
  useServices: () => ({
    backendService: {
      fetchProfile,
      updateProfile,
      fetchTwitchLink: async () => ({ available: false, linked: null, handle: null }),
      fetchTwitchStreams: async () => [],
      fetchDiscordLink: async () => ({ available: false, linked: null }),
    },
  }),
}));

const account = { user: { uid: "me" }, userData: { playKey: { connectCode: "SARA#64" } }, setDisplayName: vi.fn() };
vi.mock("@/lib/hooks/use_account", () => ({
  useAccount: (select: (s: typeof account) => unknown) => select(account),
}));
vi.mock("@/lib/hooks/use_toasts", () => ({
  useToasts: () => ({ showSuccess: () => undefined, showError: () => undefined, showInfo: () => undefined }),
}));
Object.assign(window, { launcher: { social: { setIgnored: vi.fn() }, shell: { openExternal: vi.fn() } } });

const client = () => new QueryClient({ defaultOptions: { queries: { retry: false } } });

function open(uid: string, game?: string) {
  const view = render(
    <QueryClientProvider client={client()}>
      <ProfileDialog />
    </QueryClientProvider>,
  );
  act(() => useProfileView.getState().open({ uid, ...(game != null ? { game } : {}) }));
  return view;
}

const pressed = (view: ReturnType<typeof render>) =>
  view
    .getAllByRole("button", { pressed: true })
    .map((b) => b.getAttribute("data-testid"))
    .filter((id) => id?.startsWith("profile-ranked-game-"));

describe("profiles per game", () => {
  beforeEach(() => {
    primaryGame = "vbrawl-v4";
    vi.clearAllMocks();
  });
  afterEach(() => {
    cleanup();
    useProfileView.setState({ target: null });
  });

  it("has Home's chip games that have Ranked, Project+ first", () => {
    expect(RANKED_GAMES.map((g) => g.ladder)).toEqual([
      "",
      "vbrawl-v4",
      "rex-0.5",
      "cobalt-1.34",
      "combo-1.2.1",
      "minus-5.1.5",
      "rex-raturdays-1.2.0",
    ]);
  });

  it("opens on the player's game; an icon shows another game's badge and numbers", async () => {
    const view = open("them");
    await waitFor(() => expect(view.getByTestId("profile-standing").textContent).toBe("Diamond 3"));
    expect(pressed(view)).toEqual(["profile-ranked-game-vbrawl-v4"]);
    expect(view.getByTestId("profile-ranked-games").children).toHaveLength(7);
    expect(fetchProfile).toHaveBeenCalledTimes(1);
    // Project+'s numbers come with the profile.
    fireEvent.click(view.getByTestId("profile-ranked-game-pplus"));
    expect(view.getByTestId("profile-standing").textContent).toBe("Gold 2");
    expect(view.getByText("1523.0")).toBeTruthy();
    expect(fetchProfile).toHaveBeenCalledTimes(1);
    // Another game's are asked for.
    fireEvent.click(view.getByTestId("profile-ranked-game-rex-0.5"));
    await waitFor(() => expect(view.getByTestId("profile-standing").textContent).toBe("Not ranked yet"));
    expect(fetchProfile).toHaveBeenLastCalledWith("them", "rex-0.5");
    expect(pressed(view)).toEqual(["profile-ranked-game-rex-0.5"]);
  });

  it("shows the highest rank held after the rank, for the game that has one above it", async () => {
    RANKED[""].peakRank = { tier: "emerald", division: 1 };
    try {
      const view = open("them", "");
      await waitFor(() => expect(view.getByTestId("profile-peak").textContent).toBe("(Peak:)"));
      expect(view.getByTestId("profile-peak").querySelector("img")?.alt).toBe("Emerald 1");
      fireEvent.click(view.getByTestId("profile-ranked-game-vbrawl-v4"));
      await waitFor(() => expect(view.getByTestId("profile-standing").textContent).toBe("Diamond 3"));
      expect(view.queryByTestId("profile-peak")).toBeNull();
    } finally {
      delete RANKED[""].peakRank;
    }
  });

  it("opens on the game it is opened for (the leaderboard's), whatever the player picked", async () => {
    const view = open("them", "");
    await waitFor(() => expect(view.getByTestId("profile-standing").textContent).toBe("Gold 2"));
    expect(pressed(view)).toEqual(["profile-ranked-game-pplus"]);
  });

  it("is Project+ for a player who never picked (and from an older server)", async () => {
    primaryGame = "";
    const view = open("them");
    await waitFor(() => expect(view.getByTestId("profile-standing").textContent).toBe("Gold 2"));
    expect(pressed(view)).toEqual(["profile-ranked-game-pplus"]);
  });

  it("picks the game the profile shows first in edit mode, starred", async () => {
    const view = open("me");
    fireEvent.click(await view.findByTestId("profile-edit"));
    expect(view.getByTestId("profile-ranked-game-vbrawl-v4").dataset.primary).toBe("true");
    fireEvent.click(view.getByTestId("profile-ranked-game-cobalt-1.35.2"));
    await waitFor(() => expect(updateProfile).toHaveBeenCalledWith({ primaryGame: "cobalt-1.34" }));
    await waitFor(() => expect(view.getByTestId("profile-ranked-game-cobalt-1.35.2").dataset.primary).toBe("true"));
    expect(view.getByTestId("profile-ranked-game-vbrawl-v4").dataset.primary).toBeUndefined();
    expect(view.getByTestId("profile-standing").textContent).toBe("Silver 1");
    // Out of edit mode an icon only shows a game.
    fireEvent.click(view.getByTestId("profile-edit"));
    fireEvent.click(view.getByTestId("profile-ranked-game-pplus"));
    expect(updateProfile).toHaveBeenCalledTimes(1);
  });

  it("hover card: the player's game, its picture at the bottom right; the leaderboard's game there", async () => {
    const hover = (game: string | null) => {
      const view = render(
        <QueryClientProvider client={client()}>
          <ProfileGameContext.Provider value={game}>
            <UserName user={{ uid: "them", displayName: "Sonder" }} />
          </ProfileGameContext.Provider>
        </QueryClientProvider>,
      );
      fireEvent.mouseOver(view.getByText("Sonder"));
      return view.findByTestId("mini-profile", undefined, { timeout: 3000 });
    };
    let card = await hover(null);
    await waitFor(() => expect(card.textContent).toContain("Diamond 3"));
    expect(card.querySelector("[data-testid=mini-ranked-game-vbrawl-v4]")).toBeTruthy();
    expect(fetchProfile).toHaveBeenLastCalledWith("them");
    cleanup();
    card = await hover("");
    await waitFor(() => expect(card.textContent).toContain("Gold 2"));
    expect(card.querySelector("[data-testid=mini-ranked-game-pplus]")).toBeTruthy();
    cleanup();
    card = await hover("cobalt-1.34");
    await waitFor(() => expect(card.textContent).toContain("Silver 1"));
    expect(card.querySelector('[data-testid="mini-ranked-game-cobalt-1.35.2"]')).toBeTruthy();
    expect(fetchProfile).toHaveBeenLastCalledWith("them", "cobalt-1.34");
  });

  it("hover card: the highest rank held after the rank", async () => {
    RANKED[""].peakRank = { tier: "emerald", division: 1 };
    try {
      const view = render(
        <QueryClientProvider client={client()}>
          <ProfileGameContext.Provider value="">
            <UserName user={{ uid: "them", displayName: "Sonder" }} />
          </ProfileGameContext.Provider>
        </QueryClientProvider>,
      );
      fireEvent.mouseOver(view.getByText("Sonder"));
      const peak = await view.findByTestId("profile-peak", undefined, { timeout: 3000 });
      expect(peak.textContent).toBe("(Peak:)");
      expect(peak.querySelector("img")?.alt).toBe("Emerald 1");
    } finally {
      delete RANKED[""].peakRank;
    }
  });

  it("hover card: opens for the keyboard's focus, not for the controller's ring", async () => {
    const view = render(
      <QueryClientProvider client={client()}>
        <UserName user={{ uid: "them", displayName: "Sonder" }} profileLink={true} />
      </QueryClientProvider>,
    );
    const name = view.container.querySelector<HTMLElement>("[data-profile-link]")!;
    // (jsdom never says :focus-visible.)
    const matches = name.matches.bind(name);
    name.matches = (selector: string) => selector === ":focus-visible" || matches(selector);
    act(() => useControllerCursor.getState().show());
    act(() => name.focus());
    await act(() => new Promise((resolve) => setTimeout(resolve, 600)));
    expect(view.queryByTestId("mini-profile")).toBeNull();
    act(() => name.blur());
    act(() => useControllerCursor.getState().hide());
    act(() => name.focus());
    expect(await view.findByTestId("mini-profile", undefined, { timeout: 3000 })).toBeTruthy();
  });
});
