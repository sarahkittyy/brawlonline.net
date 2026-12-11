import type { GlobalChatLine, SocialPlayer, SocialState } from "@social/types";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { useAccount } from "@/lib/hooks/use_account";
import { useGlobalChatSeen } from "@/lib/social/global_chat_seen";
import { useSocial } from "@/lib/social/use_social";
import { createServiceProvider } from "@/services";
import type { Services } from "@/services/types";

import { GlobalChat, timeOf } from "./global_chat";

const fetchProfile = vi.fn();
const toasts = { showError: vi.fn(), showInfo: () => {}, showWarning: () => {}, showSuccess: () => {} };
const { ServiceProvider } = createServiceProvider({
  services: {
    notificationService: toasts,
    backendService: {
      adminUser: async () => ({ uid: "bob", muted: false, banned: false, admin: false }),
      // The hover card's read: never answered, so the card shows its spinner.
      fetchProfile: (...args: unknown[]) => {
        fetchProfile(...args);
        return new Promise(() => {});
      },
      fetchTwitchStreams: async () => [],
    },
  } as unknown as Services,
});

const ME: SocialPlayer = { uid: "me", displayName: "Orange", connectCode: "ORAN#1" };
const BOB: SocialPlayer = { uid: "bob", displayName: "Bob", connectCode: "BOB#2" };
const TROLL: SocialPlayer = { uid: "troll", displayName: "Troll", connectCode: "TRL#3" };

const line = (id: number, author: SocialPlayer, text: string, pending = false): GlobalChatLine => ({
  key: pending ? `p${id}` : `g${id}`,
  id: pending ? 0 : id,
  author,
  text,
  at: Date.UTC(2026, 11, 2, 20, id),
  ...(pending && { pending }),
});

function setChat(lines: GlobalChatLine[], more = false) {
  const state: SocialState = {
    status: "online",
    you: "me",
    online: [BOB],
    room: null,
    ignored: ["troll"],
    invites: [],
    friends: { loaded: true, friends: [], incoming: [], outgoing: [] },
    requestPopups: [],
    conversations: {},
    globalChat: { lines, more, loadingOlder: false },
  };
  useSocial.setState({ state, tabs: [] } as any);
}

let social: Record<string, ReturnType<typeof vi.fn>>;

function renderChat(admin = false) {
  useAccount.setState({ user: { uid: "me" }, userData: { playKey: {}, admin } } as any);
  render(
    <QueryClientProvider client={new QueryClient()}>
      <ServiceProvider>
        <div style={{ height: 600, display: "flex", flexDirection: "column" }}>
          <GlobalChat />
        </div>
      </ServiceProvider>
    </QueryClientProvider>,
  );
}

const texts = () => screen.queryAllByTestId("global-chat-line").map((l) => l.textContent);

beforeEach(() => {
  social = {
    sendGlobal: vi.fn(async () => ({ ok: true })),
    deleteGlobal: vi.fn(async () => ({ ok: true })),
    reportGlobal: vi.fn(async () => ({ ok: true })),
    loadOlderGlobal: vi.fn(async () => undefined),
  };
  (window as any).electron = { ...(window as any).electron, social };
  useGlobalChatSeen.setState({ seenId: null });
  toasts.showError.mockClear();
});

afterEach(() => {
  cleanup();
  localStorage.clear();
});

describe("GlobalChat", () => {
  it("shows each author and line, hides ignored players and dims the player's own line until it is sent", () => {
    setChat([line(1, BOB, "hi all"), line(2, TROLL, "spam"), line(3, ME, "hey bob", true)]);
    renderChat();
    expect(texts()).toEqual(["Bobhi all", "Orangehey bob"]);
    expect(screen.getAllByTestId("global-chat-line")[1].className).toMatch(/pending/);
    // Plain text: no link to click.
    expect(screen.getByTestId("global-chat-lines").querySelector("a")).toBeNull();
  });

  it("opens the player's menu from a name, not from the player's own", async () => {
    setChat([line(1, BOB, "hi all"), line(2, ME, "hey")]);
    renderChat();
    const [bob, me] = screen.getAllByTestId("global-chat-author");
    fireEvent.click(me);
    expect(screen.queryByRole("menu")).toBeNull();
    fireEvent.click(bob);
    expect(await screen.findByText("View Profile")).toBeTruthy();
  });

  it("shows the player's hover card over a name and the line's time over its text", async () => {
    setChat([line(1, BOB, "hi all")]);
    renderChat();
    fireEvent.mouseOver(screen.getByTestId("global-chat-text"));
    expect((await screen.findByRole("tooltip")).textContent).toBe(timeOf(Date.UTC(2026, 11, 2, 20, 1)));
    fireEvent.mouseLeave(screen.getByTestId("global-chat-text"));
    fireEvent.mouseOver(screen.getByTestId("global-chat-author"));
    await waitFor(() => expect(fetchProfile).toHaveBeenCalledWith("bob"), { timeout: 2000 });
  });

  it("puts the day before the time of a line from an earlier day", () => {
    const at = new Date(2026, 11, 2, 20, 5).getTime();
    expect(timeOf(at, new Date(2026, 11, 2, 23, 0).getTime())).not.toMatch(/Dec/);
    expect(timeOf(at, new Date(2026, 11, 3, 9, 0).getTime())).toMatch(/Dec/);
  });

  it("reports a line from a right click on its name or its text", async () => {
    setChat([line(1, BOB, "hi all"), line(2, BOB, "rude"), line(3, ME, "hey")]);
    renderChat();
    fireEvent.contextMenu(screen.getByText("rude"));
    await act(async () => {
      fireEvent.click(await screen.findByText("Report message"));
    });
    expect(social.reportGlobal).toHaveBeenCalledWith(2);
    fireEvent.contextMenu(screen.getAllByTestId("global-chat-author")[0]);
    await act(async () => {
      fireEvent.click(await screen.findByText("Report message"));
    });
    expect(social.reportGlobal).toHaveBeenLastCalledWith(1);
    // Not the player's own.
    fireEvent.contextMenu(screen.getByText("hey"));
    expect(screen.queryByText("Report message")).toBeNull();
  });

  it("sends the typed line with Enter and clears the box", async () => {
    setChat([]);
    renderChat();
    const input = screen.getByTestId("global-chat-input") as HTMLInputElement;
    fireEvent.change(input, { target: { value: "  hello there " } });
    await act(async () => {
      fireEvent.keyDown(input, { key: "Enter" });
    });
    expect(social.sendGlobal).toHaveBeenCalledWith("hello there");
    expect(input.value).toBe("");
  });

  it("shows the server's reason when a line isn't sent", async () => {
    social.sendGlobal.mockResolvedValueOnce({ ok: false, message: "You're sending messages too fast." });
    setChat([]);
    renderChat();
    const input = screen.getByTestId("global-chat-input");
    fireEvent.change(input, { target: { value: "again" } });
    await act(async () => {
      fireEvent.keyDown(input, { key: "Enter" });
    });
    expect(toasts.showError).toHaveBeenCalledWith("You're sending messages too fast.");
  });

  it("gives an admin a delete button on every sent line", async () => {
    setChat([line(1, BOB, "hi all"), line(2, ME, "mine", true)]);
    renderChat(true);
    const buttons = screen.getAllByTestId("global-chat-delete");
    expect(buttons).toHaveLength(1);
    await act(async () => {
      fireEvent.click(buttons[0]);
    });
    expect(social.deleteGlobal).toHaveBeenCalledWith(1);
  });

  it("has no delete button for anyone else", () => {
    setChat([line(1, BOB, "hi all")]);
    renderChat(false);
    expect(screen.queryByTestId("global-chat-delete")).toBeNull();
  });

  it("reads older lines near the top and shows Back to bottom while scrolled up", () => {
    setChat([line(5, BOB, "five"), line(6, BOB, "six")], true);
    renderChat();
    const view = screen.getByTestId("global-chat-lines");
    Object.defineProperty(view, "scrollHeight", { configurable: true, value: 1000 });
    Object.defineProperty(view, "clientHeight", { configurable: true, value: 200 });
    social.loadOlderGlobal.mockClear();
    view.scrollTop = 500;
    fireEvent.scroll(view);
    expect(screen.getByTestId("global-chat-to-bottom").textContent).toBe("Back to bottom");
    expect(social.loadOlderGlobal).not.toHaveBeenCalled();
    // Within a screen (200 px) of the top: they are read before the view gets there (bug report #600).
    view.scrollTop = 150;
    fireEvent.scroll(view);
    expect(social.loadOlderGlobal).toHaveBeenCalled();
    social.loadOlderGlobal.mockClear();
    view.scrollTop = 20;
    fireEvent.scroll(view);
    expect(social.loadOlderGlobal).toHaveBeenCalled();
    // A new line doesn't move a view that was scrolled up.
    act(() => setChat([line(5, BOB, "five"), line(6, BOB, "six"), line(7, BOB, "seven")], true));
    expect(view.scrollTop).toBe(20);
    fireEvent.click(screen.getByTestId("global-chat-to-bottom"));
    expect(screen.queryByTestId("global-chat-to-bottom")).toBeNull();
    expect(view.scrollTop).toBe(1000);
  });

  it("follows new lines at the bottom", () => {
    setChat([line(1, BOB, "one")]);
    renderChat();
    const view = screen.getByTestId("global-chat-lines");
    Object.defineProperty(view, "scrollHeight", { configurable: true, value: 800 });
    act(() => setChat([line(1, BOB, "one"), line(2, BOB, "two")]));
    expect(view.scrollTop).toBe(800);
    expect(screen.queryByTestId("global-chat-to-bottom")).toBeNull();
  });

  it("starts open, folds to its header and counts lines that came meanwhile", () => {
    setChat([line(1, BOB, "one")]);
    renderChat();
    expect(screen.getByTestId("global-chat-lines")).toBeTruthy();
    fireEvent.click(screen.getByTestId("global-chat-fold"));
    expect(screen.queryByTestId("global-chat-lines")).toBeNull();
    expect(screen.queryByTestId("global-chat-unread")).toBeNull();
    act(() => setChat([line(1, BOB, "one"), line(2, BOB, "two"), line(3, TROLL, "x"), line(4, ME, "mine")]));
    expect(screen.getByTestId("global-chat-unread").textContent).toBe("1");
    expect(JSON.parse(localStorage.getItem("GLOBAL_CHAT_FOLDED")!)).toBe(true);
    fireEvent.click(screen.getByTestId("global-chat-header"));
    expect(screen.getByTestId("global-chat-lines")).toBeTruthy();
    expect(screen.queryByTestId("global-chat-unread")).toBeNull();
  });
});
