import type { RulesetDraft, RulesetView } from "@accounts/types";
import { buildName, PPLUS_ONLINE_GAME } from "@common/online_games";
import type { Ruleset } from "@common/rulesets";
import { newRuleset } from "@common/rulesets";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { useOnlineGameStore } from "@/lib/hooks/use_online_game";
import { useRulesetToOpen } from "@/lib/rulesets/open_ruleset";

import { RulesetsPage } from "./rulesets_page";

const named = (name: string, game?: string): Ruleset => ({ ...newRuleset(game), name, version: 1, by: "ann" });
const view = (code: string, ruleset: Ruleset): RulesetView => ({
  code,
  ruleset,
  hash: "0".repeat(64),
  createdAt: "2026-12-01T00:00:00Z",
  newer: null,
  link: `https://brawlonline.net/r/${code}`,
  games: 0,
  hidden: false,
});
const draft = (id: string, ruleset: Ruleset): RulesetDraft => ({
  id,
  basedOn: null,
  ruleset,
  problem: null,
  createdAt: "2026-12-01T00:00:00Z",
  updatedAt: "2026-12-01T00:00:00Z",
});

const mine = {
  drafts: [draft("d1", named("P+ draft")), draft("d2", named("REX draft", "rex-0.5"))],
  published: [view("BCDFGH", named("P+ weekly")), view("BCDFGJ", named("REX weekly", "rex-0.5"))],
};
// An older server: every game's, whatever `game` asks.
const everyPublic = [view("BCDFGK", named("P+ public")), view("BCDFGL", named("REX public", "rex-0.5"))];
const fetchPublicRulesets = vi.fn(async (_q: string, _after?: string, _game?: string) => ({
  rulesets: everyPublic,
  next: null,
}));

let remembered: RulesetView | null = null;
const setRememberedRuleset = vi.fn(async (_code: string | null) => null);
const fetchRuleset = vi.fn(async (code: string) => view(code, named("Linked", "rex-0.5")));

vi.mock("@/services", () => ({
  useServices: () => ({
    backendService: {
      fetchMyRulesets: async () => mine,
      fetchPublicRulesets,
      fetchRememberedRuleset: async () => remembered,
      setRememberedRuleset,
      fetchRuleset,
    },
  }),
}));
vi.mock("@/lib/hooks/use_toasts", () => ({ useToasts: () => ({ showError: vi.fn(), showSuccess: vi.fn() }) }));
vi.mock("@/lib/hooks/use_account", () => ({
  useAccount: (select: (s: { user: { uid: string } }) => unknown) => select({ user: { uid: "u1" } }),
}));
// Home's chips: Project+, REX, and a game that is not a plugin game (no tab).
const chip = (key: string, name: string, pplus: boolean, online: string | null) => ({
  item: { key, name, pplus, inQueue: 0, inGame: 0, starred: false },
  label: name,
  caps: { online: online ? { id: online } : null, unranked: true, ranked: true, twos: true, rooms: "pplus" },
});
vi.mock("@/lib/home_games/use_home_games", () => ({
  useHomeGames: () => ({
    library: { coversUrl: null },
    chips: [
      chip("pplus", "Project+", true, PPLUS_ONLINE_GAME),
      chip("rex", "REX", false, "rex-0.5"),
      chip("minus", "Brawl Minus", false, null),
    ],
  }),
}));

function renderPage() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, refetchOnWindowFocus: false } } });
  return render(
    <QueryClientProvider client={client}>
      <RulesetsPage />
    </QueryClientProvider>,
  );
}

const rowNames = (container: HTMLElement) =>
  Array.from(container.querySelectorAll("[data-draft], [data-ruleset], [data-public]")).map(
    (el) => el.querySelector("button span")?.textContent?.replace(/ v1.*$/, "") ?? "",
  );

describe("RulesetsPage game tabs", () => {
  afterEach(cleanup);

  it("shows one game's rulesets at a time, the client's game first, and makes new ones for the tab's game", async () => {
    useOnlineGameStore.setState({ id: PPLUS_ONLINE_GAME });
    const { container, getByTestId, queryByTestId } = renderPage();

    // Tabs for the plugin games only; Project+ first (the client's game).
    await waitFor(() => expect(rowNames(container)).toEqual(["P+ draft", "P+ weekly", "P+ public"]));
    expect(getByTestId("game-chip-pick-pplus").getAttribute("aria-selected")).toBe("true");
    expect(queryByTestId("game-chip-pick-minus")).toBeNull();
    expect(fetchPublicRulesets).toHaveBeenLastCalledWith("", undefined, PPLUS_ONLINE_GAME);

    fireEvent.click(getByTestId("game-chip-pick-rex"));
    await waitFor(() => expect(rowNames(container)).toEqual(["REX draft", "REX weekly", "REX public"]));
    expect(fetchPublicRulesets).toHaveBeenLastCalledWith("", undefined, "rex-0.5");

    // New ruleset: REX's, its stage ids (the editor's title names the game).
    fireEvent.click(getByTestId("new-ruleset"));
    expect(getByTestId("ruleset-editor").textContent).toContain(`· ${buildName("rex-0.5")}`);
  });

  it("starts on the client's game", async () => {
    useOnlineGameStore.setState({ id: "rex-0.5" });
    const { container, getByTestId } = renderPage();
    await waitFor(() => expect(rowNames(container)).toEqual(["REX draft", "REX weekly", "REX public"]));
    expect(getByTestId("game-chip-pick-rex").getAttribute("aria-selected")).toBe("true");
  });
});

describe("RulesetsPage's open ruleset", () => {
  afterEach(cleanup);

  it("goes back to the default rules from the ruleset in use", async () => {
    useOnlineGameStore.setState({ id: PPLUS_ONLINE_GAME });
    remembered = everyPublic[0];
    const { findByTestId } = renderPage();
    fireEvent.click(await findByTestId("stop-using-ruleset"));
    await waitFor(() => expect(setRememberedRuleset).toHaveBeenCalledWith(null));
    remembered = null;
  });

  it("opens the ruleset a link asked for, under its game's tab, and closes it with the back arrow", async () => {
    useOnlineGameStore.setState({ id: PPLUS_ONLINE_GAME });
    useRulesetToOpen.setState({ code: "BCDFGM" });
    const { findByTestId, getByTestId, queryByTestId } = renderPage();
    expect((await findByTestId("ruleset-view")).textContent).toContain("Linked v1 by ann");
    expect(fetchRuleset).toHaveBeenCalledWith("BCDFGM");
    expect(getByTestId("game-chip-pick-rex").getAttribute("aria-selected")).toBe("true");
    expect(useRulesetToOpen.getState().code).toBeNull();
    fireEvent.click(getByTestId("ruleset-back"));
    expect(queryByTestId("ruleset-view")).toBeNull();
  });
});
