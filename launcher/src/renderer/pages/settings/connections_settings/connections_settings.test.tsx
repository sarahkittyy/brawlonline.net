import { cleanup, render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { useTournaments } from "@/lib/tournaments/use_tournaments";

import { SettingsSearchContext } from "../settings_kit";
import { ConnectionsGroup } from "./connections_settings";

const state = {
  links: { available: ["startgg"], links: [], requests: [], declined: 0 },
  load: vi.fn(async () => undefined),
  ask: vi.fn(),
  unlink: vi.fn(),
  resetDeclined: vi.fn(),
  linkStartgg: vi.fn(),
};
vi.mock("@/lib/connections/use_connections", () => ({
  useConnections: (select: (s: typeof state) => unknown) => select(state),
  platformName: (platform: string) => platform,
}));
vi.mock("@/lib/hooks/use_toasts", () => ({ useToasts: () => ({ showError: () => undefined }) }));
vi.mock("@/components/connections/link_requests", () => ({ LinkRequestDialog: () => null }));

// settings_kit.module.css hides a group with no shown [data-setting-row] in it.
const shownRows = (group: HTMLElement) => group.querySelectorAll("[data-setting-row]:not([hidden])");

describe("ConnectionsGroup", () => {
  const tournaments = (visible: boolean) =>
    useTournaments.setState({ list: { visible, canCreate: false, mine: [], featured: [], others: [] } });
  beforeEach(() => tournaments(true));
  afterEach(cleanup);

  it("has start.gg alone for a player outside the tournaments' beta", () => {
    tournaments(false);
    const view = render(<ConnectionsGroup />);
    expect(shownRows(view.container)).toHaveLength(1);
    expect(view.getByTestId("link-startgg")).toBeTruthy();
    expect(view.queryByTestId("link-parry-how")).toBeNull();
  });

  it("is a group the settings page shows, with start.gg's Link in a row", () => {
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
