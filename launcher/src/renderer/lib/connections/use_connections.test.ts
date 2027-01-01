import type { LinkRequest, Links } from "@accounts/tournament_types";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { useAccount } from "@/lib/hooks/use_account";

import { onLinksChanged, platformName, shownRequests, useConnections } from "./use_connections";

// A new request plays a sound, loaded when first needed: on a busy PC it was still loading when the tests had ended,
// which fails the whole run.
vi.mock("@/lib/social/sounds", () => ({ playSound: vi.fn() }));

const request = (id: number, name: string): LinkRequest => ({
  id,
  platform: "parry",
  userId: `p-${id}`,
  name,
  url: `https://parry.gg/profile/p-${id}`,
  tournament: { code: "ABCDEF", name: "Weekly" },
  at: "2026-11-19T00:00:00Z",
});

const links = (over: Partial<Links> = {}): Links => ({
  available: ["startgg"],
  links: [],
  requests: [],
  declined: 0,
  ...over,
});

describe("connections", () => {
  const tournament = vi.fn();
  beforeEach(() => {
    tournament.mockReset();
    (window as any).launcher = { accounts: { tournament }, shell: { openExternal: vi.fn(async () => undefined) } };
    useAccount.setState({ user: { uid: "me" } as any, userData: { playKey: { connectCode: "SARA#1" } } as any });
    useConnections.setState({ links: null, hidden: [], asking: null });
    onLinksChanged(() => undefined);
  });
  afterEach(() => useAccount.setState({ user: null as any, userData: null as any }));

  // (Which paths the call reaches is the app's check: src-tauri/crates/accounts/tests/tournament_path.rs.)
  it("names the platforms", () => {
    expect([platformName("startgg"), platformName("parry")]).toEqual(["start.gg", "parry.gg"]);
  });

  it("reads the links, and takes a server from before the requests", async () => {
    tournament.mockResolvedValueOnce({ available: [], links: [] });
    await useConnections.getState().load();
    expect(tournament).toHaveBeenCalledWith("me", "GET", "/v1/me/links", undefined);
    expect(useConnections.getState().links).toEqual({ available: [], links: [], requests: [], declined: 0 });
    // Logged out: nothing to show, and nothing asked.
    useAccount.setState({ user: null as any });
    await useConnections.getState().load();
    expect(useConnections.getState().links).toBeNull();
    expect(tournament).toHaveBeenCalledTimes(1);
  });

  it("puts a request's card away until the next start, and answers it", async () => {
    const changed = vi.fn();
    onLinksChanged(changed);
    tournament.mockResolvedValueOnce(links({ requests: [request(1, "sarah_pg"), request(2, "not_sarah")] }));
    await useConnections.getState().load();
    const shown = () => shownRequests(useConnections.getState().links, useConnections.getState().hidden);
    expect(shown().map((r) => r.id)).toEqual([1, 2]);
    // The X: gone from the corner, still a request (Settings > Connections lists it).
    useConnections.getState().hide(2);
    expect(shown().map((r) => r.id)).toEqual([1]);
    expect(useConnections.getState().links?.requests).toHaveLength(2);
    // No to one of them.
    useConnections.getState().ask(2);
    tournament.mockResolvedValueOnce(links({ requests: [request(1, "sarah_pg")], declined: 1 }));
    await useConnections.getState().answer(2, false);
    expect(tournament).toHaveBeenLastCalledWith("me", "POST", "/v1/me/links/requests/2", { yes: false });
    expect(useConnections.getState().asking).toBeNull();
    expect(useConnections.getState().links?.declined).toBe(1);
    // Asked again: their cards come back too.
    tournament.mockResolvedValueOnce(links({ requests: [request(1, "sarah_pg"), request(2, "not_sarah")] }));
    await useConnections.getState().resetDeclined();
    expect(tournament).toHaveBeenLastCalledWith("me", "POST", "/v1/me/links/parry/reset", undefined);
    expect(shown().map((r) => r.id)).toEqual([1, 2]);
    // Every change tells the tournaments that are read.
    expect(changed).toHaveBeenCalledTimes(3);
  });

  it("unlinks, and opens start.gg's page in the browser to link", async () => {
    tournament.mockResolvedValueOnce(links());
    await useConnections.getState().unlink("parry");
    expect(tournament).toHaveBeenLastCalledWith("me", "DELETE", "/v1/me/links/parry", undefined);
    tournament.mockResolvedValueOnce({ url: "https://brawlonline.net/v1/link/startgg/start?t=abc" });
    await useConnections.getState().linkStartgg(true);
    expect(tournament).toHaveBeenLastCalledWith("me", "POST", "/v1/me/links/startgg", { manage: true });
    expect((window as any).launcher.shell.openExternal).toHaveBeenCalledWith(
      "https://brawlonline.net/v1/link/startgg/start?t=abc",
    );
  });
});
