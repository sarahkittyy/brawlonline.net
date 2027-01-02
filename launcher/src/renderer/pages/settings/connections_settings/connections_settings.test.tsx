import type { Links } from "@accounts/tournament_types";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render as renderBare, waitFor } from "@testing-library/react";
import type React from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { useTournaments } from "@/lib/tournaments/use_tournaments";

import { SettingsSearchContext } from "../settings_kit";
import { ConnectionsGroup } from "./connections_settings";

const NO_LINKS: Links = { available: ["startgg"], links: [], requests: [], declined: 0 };
const state = {
  links: NO_LINKS,
  load: vi.fn(async () => undefined),
  ask: vi.fn(),
  unlink: vi.fn(async () => undefined),
  resetDeclined: vi.fn(),
  linkStartgg: vi.fn(async () => undefined),
};
vi.mock("@/lib/connections/use_connections", () => ({
  useConnections: (select: (s: typeof state) => unknown) => select(state),
  platformName: (platform: string) => platform,
}));
vi.mock("@/lib/hooks/use_toasts", () => ({ useToasts: () => ({ showError: () => undefined }) }));
vi.mock("@/components/connections/link_requests", () => ({ LinkRequestDialog: () => null }));

// settings_kit.module.css hides a group with no shown [data-setting-row] in it.
const shownRows = (group: HTMLElement) => group.querySelectorAll("[data-setting-row]:not([hidden])");

const render = (ui: React.ReactElement) =>
  renderBare(<QueryClientProvider client={new QueryClient()}>{ui}</QueryClientProvider>);

describe("ConnectionsGroup", () => {
  const tournaments = (visible: boolean) =>
    useTournaments.setState({ list: { visible, canCreate: false, mine: [], featured: [], others: [] } });
  beforeEach(() => {
    tournaments(true);
    state.links = NO_LINKS;
  });
  afterEach(cleanup);

  it("has start.gg alone for a player outside the tournaments' beta", () => {
    tournaments(false);
    const view = render(<ConnectionsGroup />);
    expect(shownRows(view.container)).toHaveLength(1);
    expect(view.getByTestId("link-startgg")).toBeTruthy();
    expect(view.queryByTestId("link-parry-how")).toBeNull();
  });

  it("has no start.gg row while the server can't connect one", () => {
    state.links = { ...NO_LINKS, available: [] };
    const view = render(<ConnectionsGroup />);
    expect(view.queryByTestId("connection-startgg")).toBeNull();
    expect(shownRows(view.container)).toHaveLength(1);
  });

  it("connects start.gg, then shows the account and asks before it is unlinked", async () => {
    const view = render(<ConnectionsGroup />);
    const connect = view.getByTestId("link-startgg") as HTMLButtonElement;
    expect(connect.textContent).toBe("Connect account");
    fireEvent.click(connect);
    await waitFor(() => expect(state.linkStartgg).toHaveBeenCalled());
    await waitFor(() => expect(connect.disabled).toBe(true));
    const linked = {
      platform: "startgg",
      id: "1",
      name: "Sarah",
      slug: "user/1",
      url: "",
      manage: false,
      linkedAt: "",
    };
    state.links = { ...NO_LINKS, links: [linked as Links["links"][number]] };
    view.unmount();
    const again = render(<ConnectionsGroup />);
    expect(again.getByTestId("connection-startgg").textContent).toContain("Sarah");
    fireEvent.click(again.getByTestId("unlink-startgg"));
    expect(state.unlink).not.toHaveBeenCalled();
    fireEvent.click(again.getByTestId("unlink-confirm"));
    await waitFor(() => expect(state.unlink).toHaveBeenCalledWith("startgg"));
  });

  it("is a group the settings page shows, with start.gg's button in a row", () => {
    const view = render(<ConnectionsGroup />);
    const rows = shownRows(view.container);
    expect(rows).toHaveLength(2);
    expect(rows[0].contains(view.getByTestId("link-startgg"))).toBe(true);
  });

  it("is found by the settings' search", () => {
    const search = (query: string) =>
      render(
        <SettingsSearchContext.Provider value={{ query, showAll: false }}>
          <ConnectionsGroup />
        </SettingsSearchContext.Provider>,
      );
    // The group is `whole`: a word of one row shows all of it.
    const found = search("start.gg");
    expect(shownRows(found.container)).toHaveLength(2);
    found.unmount();
    expect(shownRows(search("no such setting").container)).toHaveLength(0);
  });
});
