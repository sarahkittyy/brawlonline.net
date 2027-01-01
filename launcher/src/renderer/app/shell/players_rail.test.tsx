import type { SocialState } from "@social/types";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { afterEach, describe, expect, it } from "vitest";

import { useAccount } from "@/lib/hooks/use_account";
import { useGlobalChatSeen } from "@/lib/social/global_chat_seen";
import { useSocial } from "@/lib/social/use_social";
import { createServiceProvider } from "@/services";
import type { Services } from "@/services/types";

import { PlayersRail } from "./players_rail";

const toasts = { showError: () => {}, showInfo: () => {}, showWarning: () => {}, showSuccess: () => {} };
const { ServiceProvider } = createServiceProvider({
  services: {
    notificationService: toasts,
    backendService: { fetchRooms: async () => ({ online: 0, rooms: [], updatedAt: "" }) },
  } as unknown as Services,
});

function renderFolded(tab: "online" | "friends") {
  localStorage.setItem("PLAYERS_RAIL", JSON.stringify("folded"));
  localStorage.setItem("ONLINE_PANEL_TAB", JSON.stringify(tab));
  useAccount.setState({ user: { uid: "me" }, userData: { playKey: {} } } as any);
  (window as any).launcher = { ...(window as any).launcher, spectate: { list: async () => ({ games: [] }) } };
  const state: SocialState = {
    status: "online",
    you: "me",
    online: [],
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
      <ServiceProvider>
        {/* The rail asks the router whether a tournament's page shows (then it is the tournament's). */}
        <MemoryRouter initialEntries={["/main/play"]}>
          <PlayersRail />
        </MemoryRouter>
      </ServiceProvider>
    </QueryClientProvider>,
  );
}

const selected = (tab: string) => screen.getByTestId(`online-tab-${tab}`).getAttribute("aria-selected");

afterEach(() => {
  cleanup();
  localStorage.clear();
  useGlobalChatSeen.setState({ seenId: null });
});

describe("PlayersRail folded", () => {
  it("opens on the Friends tab from the friends button", () => {
    renderFolded("online");
    fireEvent.click(screen.getByTestId("rail-open-friends"));
    expect(screen.getByTestId("players-rail")).toBeTruthy();
    expect(selected("friends")).toBe("true");
  });

  it("counts new global chat lines on its chat button, which opens the rail with the chat unfolded", () => {
    localStorage.setItem("GLOBAL_CHAT_FOLDED", JSON.stringify(true));
    renderFolded("online");
    const at = Date.UTC(2026, 11, 2);
    const bob = { uid: "bob", displayName: "Bob", connectCode: "BOB#2" };
    const chat = (n: number) => ({
      lines: Array.from({ length: n }, (_, i) => ({ key: `g${i + 1}`, id: i + 1, author: bob, text: `line ${i}`, at })),
      more: false,
      loadingOlder: false,
    });
    act(() => useSocial.setState((s) => ({ state: { ...s.state, globalChat: chat(1) } })));
    expect(screen.getByTestId("rail-open-chat").textContent).toBe("");
    act(() => useSocial.setState((s) => ({ state: { ...s.state, globalChat: chat(3) } })));
    expect(screen.getByTestId("rail-open-chat").textContent).toBe("2");
    fireEvent.click(screen.getByTestId("rail-open-chat"));
    expect(screen.getByTestId("global-chat-lines")).toBeTruthy();
  });

  it("opens on the tab it had from the arrows", () => {
    renderFolded("online");
    fireEvent.click(screen.getByTestId("rail-open"));
    expect(selected("online")).toBe("true");
  });
});
