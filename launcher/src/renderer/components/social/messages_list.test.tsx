import type { ConversationSummary, SocialPlayer, SocialState } from "@social/types";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";

import { useAccount } from "@/lib/hooks/use_account";
import { useSocial } from "@/lib/social/use_social";
import { IgnoredUsers } from "@/pages/settings/social_settings/ignored_users";
import { createServiceProvider } from "@/services";
import type { Services } from "@/services/types";

import { ChatDock } from "./chat_dock";

const toasts = { showError: () => {}, showInfo: () => {}, showWarning: () => {}, showSuccess: () => {} };
const { ServiceProvider } = createServiceProvider({
  services: { notificationService: toasts } as unknown as Services,
});

const BOB = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
const LEE = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";
const SORA = "dddddddd-dddd-4ddd-8ddd-dddddddddddd";
const player = (uid: string, displayName: string, connectCode: string): SocialPlayer => ({
  uid,
  displayName,
  connectCode,
});
const bob = player(BOB, "Bob", "BOB#1");
const lee = player(LEE, "Lee", "LEE#7");
const sora = player(SORA, "Sora", "SORA#14");

const conversations: ConversationSummary[] = [
  { player: bob, last: { id: "b", own: false, text: "one more?", at: Date.now() - 60_000 } },
  { player: lee, last: { id: "l", own: true, text: "ggs", at: Date.now() - 3_600_000 } },
  { player: sora, last: { id: "s", own: false, text: "secret", at: Date.now() - 7_200_000 } },
];

function setUp(over: Partial<SocialState> = {}) {
  useAccount.setState({ user: { uid: "me" }, userData: { playKey: {} } } as any);
  const unignored: string[] = [];
  (window as any).electron = {
    ...(window as any).electron,
    social: {
      conversations: async () => conversations,
      ignoredPlayers: async () => [sora, lee],
      setIgnored: async (uid: string) => {
        unignored.push(uid);
        useSocial.setState((s) => ({ state: { ...s.state, ignored: s.state.ignored.filter((u) => u !== uid) } }));
      },
      markRead: async () => {},
      history: async () => ({ lines: [], before: null }),
    },
  };
  const state: SocialState = {
    status: "online",
    you: "me",
    online: [bob],
    room: null,
    ignored: [SORA],
    invites: [],
    friends: { loaded: true, friends: [], incoming: [], outgoing: [] },
    requestPopups: [],
    conversations: { [BOB]: { player: bob, lines: [conversations[0].last], unread: 2, online: true } },
    ...over,
  };
  useSocial.setState({ state, tabs: [] } as any);
  return { unignored };
}

const wrap = (children: React.ReactNode) =>
  render(
    <QueryClientProvider client={new QueryClient()}>
      <ServiceProvider>{children}</ServiceProvider>
    </QueryClientProvider>,
  );

afterEach(() => {
  cleanup();
});

describe("messages list", () => {
  it("the pinned button counts unread and opens the list; a row opens its chat and closes the list", async () => {
    setUp();
    wrap(<ChatDock />);
    expect(screen.getByTestId("chat-messages-unread").textContent).toBe("2");
    fireEvent.click(screen.getByTestId("chat-messages-button"));
    await waitFor(() => expect(screen.getByTestId(`chat-messages-row-${LEE}`)).toBeTruthy());
    const rows = screen.getByTestId("chat-messages-list").querySelectorAll("li");
    expect(rows).toHaveLength(3);
    expect(rows[0].textContent).toContain("one more?");
    // An ignored player's line stays hidden.
    expect(screen.getByTestId(`chat-messages-row-${SORA}`).textContent).not.toContain("secret");

    fireEvent.click(screen.getByTestId(`chat-messages-row-${LEE}`));
    expect(screen.queryByTestId("chat-messages-window")).toBeNull();
    expect(useSocial.getState().tabs).toMatchObject([{ uid: LEE, open: true, player: lee }]);
  });

  it("searches by name or code", async () => {
    setUp();
    wrap(<ChatDock />);
    fireEvent.click(screen.getByTestId("chat-messages-button"));
    await waitFor(() => expect(screen.getByTestId(`chat-messages-row-${LEE}`)).toBeTruthy());
    fireEvent.click(screen.getByLabelText("Search messages"));
    fireEvent.change(screen.getByTestId("chat-messages-search"), { target: { value: "lee#" } });
    expect(screen.getByTestId("chat-messages-list").querySelectorAll("li")).toHaveLength(1);
  });

  it("counts no unread from an ignored player", () => {
    setUp({
      conversations: { [SORA]: { player: sora, lines: [conversations[2].last], unread: 4, online: false } },
    });
    wrap(<ChatDock />);
    expect(screen.queryByTestId("chat-messages-unread")).toBeNull();
  });
});

describe("Ignored Users", () => {
  it("is folded, opens to the ignored players, and unignores one", async () => {
    const { unignored } = setUp({ ignored: [SORA, LEE] });
    wrap(<IgnoredUsers />);
    expect(screen.getByTestId("ignored-users-count").textContent).toBe("2");
    expect(screen.queryByTestId("ignored-users-list")).toBeNull();
    fireEvent.click(screen.getByTestId("ignored-users-toggle"));
    await waitFor(() => expect(screen.getByTestId(`ignored-${LEE}`)).toBeTruthy());
    fireEvent.click(screen.getByTestId(`ignored-${LEE}`).querySelector("button")!);
    await waitFor(() => expect(screen.queryByTestId(`ignored-${LEE}`)).toBeNull());
    expect(unignored).toEqual([LEE]);
    expect(screen.getByTestId("ignored-users-count").textContent).toBe("1");
  });

  it("with nobody ignored, shows 0 and doesn't open", () => {
    setUp({ ignored: [] });
    wrap(<IgnoredUsers />);
    expect(screen.getByTestId("ignored-users-count").textContent).toBe("0");
    expect((screen.getByTestId("ignored-users-toggle") as HTMLButtonElement).disabled).toBe(true);
  });
});
