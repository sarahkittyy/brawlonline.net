import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { LeaderboardEntry, LeaderboardPage as Page } from "@/services/backend/types";

import { LeaderboardPage } from "./leaderboard_page";
import { BOARD_PAGE } from "./use_board";

const entry = (position: number, displayName: string, connectCode: string): LeaderboardEntry => ({
  position,
  uid: `u${position}`,
  displayName,
  connectCode,
  rating: 2000 - position,
  setsPlayed: 10,
  wins: 5,
  losses: 5,
  setsToPlace: 0,
});
let everyone = [entry(1, "ann", "ANN#1"), entry(2, "bob", "BOB#2"), entry(3, "annie", "ANNI#3")];

const calls: { after?: string; search?: string }[] = [];
const fetchLeaderboard = vi.fn(async (after?: string, search?: string): Promise<Page> => {
  calls.push({ after, search });
  const q = search?.toLowerCase() ?? "";
  const entries = everyone.filter((e) => e.displayName.includes(q) || e.connectCode.toLowerCase().includes(q));
  return { entries, next: null, total: everyone.length };
});
const fetchLeaderboardFrom = vi.fn(
  async (from: number, limit: number, _game?: string): Promise<Page> => ({
    entries: everyone.slice(from - 1, from - 1 + limit),
    next: null,
    total: everyone.length,
  }),
);

vi.mock("@/services", () => ({
  useServices: () => ({ backendService: { fetchLeaderboard, fetchLeaderboardFrom, fetchFriendsLeaderboard: vi.fn() } }),
}));
// Logged out unless a test logs in as one of `everyone`.
let account: { user: { uid: string } | null; userData?: { playKey: { connectCode: string } } } = { user: null };
vi.mock("@/lib/hooks/use_account", () => ({
  useAccount: (select: (s: typeof account) => unknown) => select(account),
}));

function renderPage() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, refetchOnWindowFocus: false } } });
  return render(
    <QueryClientProvider client={client}>
      <LeaderboardPage />
    </QueryClientProvider>,
  );
}

const names = (container: HTMLElement) =>
  // The player cell holds the flag, the name and the code; the name is the button that opens the profile.
  Array.from(container.querySelectorAll("tbody tr[data-row]")).map(
    (tr) => tr.querySelectorAll("td")[2].querySelector("[data-profile-link]")?.textContent ?? "",
  );

describe("LeaderboardPage search", () => {
  it("searches the server as the player types, keeps the total, and says when nothing matches", async () => {
    const { container, getByTestId, findByText, getByLabelText } = renderPage();
    await waitFor(() => expect(names(container)).toEqual(["ann", "bob", "annie"]));
    expect(container.textContent).toContain("3 ranked players");
    const box = getByTestId("leaderboard-search");

    // Typed quickly: one search for the whole text, once the typing pauses.
    fireEvent.change(box, { target: { value: "a" } });
    fireEvent.change(box, { target: { value: "an" } });
    fireEvent.change(box, { target: { value: "ann " } });
    await waitFor(() => expect(names(container)).toEqual(["ann", "annie"]));
    expect(calls).toEqual([{ after: undefined, search: "ann" }]);
    expect(container.textContent).toContain("3 ranked players");

    fireEvent.change(box, { target: { value: "zed" } });
    await findByText('No ranked player matches "zed".', undefined, { timeout: 3000 });

    // Clearing shows the whole board again from what was loaded, with no request.
    fireEvent.click(getByLabelText("Clear search"));
    await waitFor(() => expect(names(container)).toEqual(["ann", "bob", "annie"]));
    expect(calls.map((c) => c.search)).toEqual(["ann", "zed"]);
    expect(fetchLeaderboardFrom).toHaveBeenCalledTimes(1);
  });
});

describe("LeaderboardPage with thousands of players", () => {
  const few = everyone;
  // (The list scrolls in its own box, as its CSS has it: the CSS modules are not loaded here.)
  const css = document.createElement("style");
  css.textContent = `[class*="_base_"] { overflow-y: auto; }`;
  beforeEach(() => {
    document.head.appendChild(css);
    everyone = Array.from({ length: 6163 }, (_, i) => entry(i + 1, `name${i + 1}`, `CODE#${i + 1}`));
    fetchLeaderboardFrom.mockClear();
  });
  afterEach(() => {
    css.remove();
    everyone = few;
    account = { user: null };
  });
  const spaces = (container: HTMLElement) =>
    Array.from(container.querySelectorAll("tr[data-spacer]")).map((tr) => Number(tr.getAttribute("data-spacer")));

  it("draws only the rows near the view, with the room of all the others", async () => {
    const { container } = renderPage();
    await waitFor(() => expect(names(container)[0]).toBe("name1"));
    const drawn = names(container).length;
    expect(drawn).toBeLessThan(100);
    expect(drawn + spaces(container).reduce((a, b) => a + b, 0)).toBe(6163);
  });

  it("goes to the place typed in the # head with one request, whatever is before it", async () => {
    const { container, getByTestId } = renderPage();
    await waitFor(() => expect(names(container)[0]).toBe("name1"));
    const box = getByTestId("leaderboard-place") as HTMLInputElement;
    // (Digits only; past the end is the end.)
    fireEvent.change(box, { target: { value: "#99999" } });
    expect(box.value).toBe("99999");
    fireEvent.keyDown(box, { key: "Enter" });
    await waitFor(() => expect(names(container)).toContain("name6163"));
    expect(container.querySelector("tr[data-marked]")?.textContent).toContain("name6163");
    expect(names(container).length).toBeLessThan(100);
    expect(fetchLeaderboardFrom.mock.calls.map((c) => c[0])).toEqual([1, 6101]);
    expect(fetchLeaderboardFrom.mock.calls[1][1]).toBe(BOARD_PAGE);
    fireEvent.blur(box);
    expect(box.value).toBe("");
  });

  it("keeps the player's own row on the page, at its place, before and after its page loads", async () => {
    account = { user: { uid: "u3000" }, userData: { playKey: { connectCode: "CODE#3000" } } };
    const { container, getByTestId } = renderPage();
    const mine = () => container.querySelectorAll("tr[data-me]");
    await waitFor(() => expect(mine().length).toBe(1));
    expect(mine()[0].textContent).toContain("name3000");
    // The last row drawn, with the rows left out on either side of it.
    expect(names(container).at(-1)).toBe("name3000");
    expect(spaces(container)).toEqual([2999 - (names(container).length - 1), 3163]);

    const box = getByTestId("leaderboard-place");
    fireEvent.change(box, { target: { value: "3005" } });
    fireEvent.keyDown(box, { key: "Enter" });
    await waitFor(() => expect(names(container)).toContain("name3005"));
    expect(mine().length).toBe(1);
    const all = names(container);
    expect(all[all.indexOf("name3000") + 1]).toBe("name3001");
  });
});

describe("LeaderboardPage per game", () => {
  it("shows the leaderboard of the game the client is switched to (the logo's menu), named under the title", async () => {
    const { useOnlineGameStore } = await import("@/lib/hooks/use_online_game");
    useOnlineGameStore.setState({ id: "cobalt-1.35.2" });
    try {
      fetchLeaderboardFrom.mockClear();
      const { container } = renderPage();
      await waitFor(() => expect(names(container)).toEqual(["ann", "bob", "annie"]));
      // Its ladder is its first release's (mm's `ladder`).
      expect(fetchLeaderboardFrom).toHaveBeenCalledWith(1, BOARD_PAGE, "cobalt-1.34");
      expect(container.querySelector("[data-testid=leaderboard-subtitle]")?.textContent).toContain("Cobalt 1.35.2");
    } finally {
      useOnlineGameStore.setState({ id: "pplus" });
    }
  });
});
