import type { RulesetView } from "@accounts/types";
import { ONLINE_GAMES, onlineGame, PPLUS_ONLINE_GAME } from "@common/online_games";
import { newRuleset } from "@common/rulesets";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";

import { rememberedRulesetKey, rulesetForGame } from "@/lib/rulesets/use_remembered_ruleset";
import { RulesetBoxMessages } from "@/pages/home/overview/public_rooms/ruleset_box.messages";

import { roomRulesName, RulesetChip } from "./ruleset_chip";

const mod = ONLINE_GAMES.find((g) => g.id !== PPLUS_ONLINE_GAME)!;
const view = (game?: string): RulesetView => ({
  code: "BCDFGH",
  ruleset: { ...newRuleset(), name: "Weekly", version: 3, by: "sarah", ...(game ? { game } : {}) },
  hash: "",
  createdAt: "",
  newer: null,
  link: "",
  games: 0,
});

let remembered: RulesetView | null = null;
vi.mock("@/services", () => ({
  useServices: () => ({ backendService: { fetchRememberedRuleset: async () => remembered } }),
}));
vi.mock("@/lib/hooks/use_account", () => ({
  useAccount: (select: (s: { user: { uid: string } }) => unknown) => select({ user: { uid: "me" } }),
}));

const chip = async (game: string) => {
  const client = new QueryClient();
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <RulesetChip game={onlineGame(game)} />
      </MemoryRouter>
    </QueryClientProvider>,
  );
  // Until the remembered ruleset has loaded the chip shows the default.
  await waitFor(() => expect(client.getQueryState(rememberedRulesetKey("me"))?.status).toBe("success"));
  return screen.getByTestId("room-ruleset").textContent;
};

afterEach(cleanup);

describe("Home's ruleset chip", () => {
  it("shows the remembered ruleset for a room of its game", async () => {
    remembered = view();
    expect(await chip(PPLUS_ONLINE_GAME)).toBe("Weekly v3");
  });

  it("shows the room's game's default when the remembered ruleset is another game's", async () => {
    remembered = view();
    expect(await chip(mod.id)).toBe(RulesetBoxMessages.defaultRules(mod.name));
  });

  it("shows P+ default for a P+ room when the remembered ruleset is a mod's", async () => {
    remembered = view(mod.id);
    expect(await chip(PPLUS_ONLINE_GAME)).toBe(RulesetBoxMessages.defaultRules("P+"));
  });
});

describe("rulesetForGame", () => {
  it("keeps a ruleset only for its own game", () => {
    expect(rulesetForGame(view(), PPLUS_ONLINE_GAME)?.code).toBe("BCDFGH");
    expect(rulesetForGame(view(), mod.id)).toBeNull();
    expect(rulesetForGame(view(mod.id), mod.id)?.code).toBe("BCDFGH");
    expect(rulesetForGame(view(mod.id), PPLUS_ONLINE_GAME)).toBeNull();
    expect(rulesetForGame(null, PPLUS_ONLINE_GAME)).toBeNull();
  });
});

describe("roomRulesName", () => {
  it("names the remembered ruleset for its own game and the game's default for the others", () => {
    expect(roomRulesName(view(), onlineGame(PPLUS_ONLINE_GAME))).toBe("Weekly v3");
    expect(roomRulesName(view(), mod)).toBe(RulesetBoxMessages.defaultRules(mod.name));
    expect(roomRulesName(view(mod.id), mod)).toBe("Weekly v3");
    expect(roomRulesName(null, onlineGame(PPLUS_ONLINE_GAME))).toBe(RulesetBoxMessages.defaultRules("P+"));
  });
});
