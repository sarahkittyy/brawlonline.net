import type { BrawlLink } from "@common/brawl_link";
import { newRuleset } from "@common/rulesets";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, render, waitFor } from "@testing-library/react";
import { MemoryRouter, useLocation } from "react-router-dom";
import { describe, expect, it, vi } from "vitest";

import { useAccount } from "@/lib/hooks/use_account";
import { useLoginModal } from "@/lib/hooks/use_login_modal";
import { useSkinsView } from "@/pages/skins/skins_store";

import { useRulesetToOpen } from "./open_ruleset";
import { useBrawlLinks } from "./use_brawl_links";

const setRememberedRuleset = vi.fn(async (code: string) => ({
  code,
  ruleset: { ...newRuleset(), name: "Weekly", version: 3, by: "ann" },
}));
const showInfo = vi.fn();
vi.mock("@/services", () => ({ useServices: () => ({ backendService: { setRememberedRuleset } }) }));
vi.mock("@/lib/hooks/use_toasts", () => ({ useToasts: () => ({ showInfo }) }));
vi.mock("@/lib/social/use_create_room", () => ({ useCreateRoom: () => ({ create: vi.fn() }) }));
vi.mock("@/lib/dolphin/use_play", () => ({ usePlay: () => vi.fn() }));

describe("useBrawlLinks", () => {
  it("opens a mod's page on the Skins page, also for someone who isn't logged in", async () => {
    let waiting: BrawlLink[] = [{ kind: "mod", id: "247084" }];
    let arrived: () => void = () => undefined;
    (window as any).launcher = {
      common: {
        takeBrawlLinks: async () => waiting.splice(0),
        onBrawlLink: (handle: () => void) => {
          arrived = handle;
          return () => undefined;
        },
      },
    };
    let at = "";
    const App = () => {
      useBrawlLinks();
      at = useLocation().pathname;
      return null;
    };
    render(
      <QueryClientProvider client={new QueryClient()}>
        <MemoryRouter initialEntries={["/main/play"]}>
          <App />
        </MemoryRouter>
      </QueryClientProvider>,
    );
    // The one the launcher was started with, then one while it runs.
    await waitFor(() => expect(at).toBe("/main/skins"));
    expect(useSkinsView.getState().openMod).toBe("247084");
    waiting = [{ kind: "mod", id: "5" }];
    await act(async () => arrived());
    await waitFor(() => expect(useSkinsView.getState().openMod).toBe("5"));
    expect(useLoginModal.getState().open).toBe(false);
  });

  it("makes the website's ruleset the account's and shows it, once logged in", async () => {
    let waiting: BrawlLink[] = [{ kind: "use-ruleset", code: "BCDFGH" }];
    let arrived: () => void = () => undefined;
    (window as any).launcher = {
      common: {
        takeBrawlLinks: async () => waiting.splice(0),
        onBrawlLink: (handle: () => void) => {
          arrived = handle;
          return () => undefined;
        },
      },
    };
    let at = "";
    const App = () => {
      useBrawlLinks();
      at = useLocation().pathname;
      return null;
    };
    render(
      <QueryClientProvider client={new QueryClient()}>
        <MemoryRouter initialEntries={["/main/play"]}>
          <App />
        </MemoryRouter>
      </QueryClientProvider>,
    );
    await waitFor(() => expect(useLoginModal.getState().open).toBe(true));
    expect(setRememberedRuleset).not.toHaveBeenCalled();
    act(() => useAccount.setState({ user: { uid: "u1" } as any }));
    waiting = [{ kind: "use-ruleset", code: "BCDFGH" }];
    await act(async () => arrived());
    await waitFor(() => expect(at).toBe("/main/rulesets"));
    expect(setRememberedRuleset).toHaveBeenCalledWith("BCDFGH");
    expect(useRulesetToOpen.getState().code).toBe("BCDFGH");
    expect(showInfo).toHaveBeenCalledWith("New rooms now use Weekly v3 by ann.");
  });
});
