import type { TournamentChatLine, TournamentUnread } from "@accounts/tournament_types";
import { beforeEach, describe, expect, it, vi } from "vitest";

const { api, playSound } = vi.hoisted(() => ({
  api: {
    unread: vi.fn(),
    chat: vi.fn(),
    thread: vi.fn(),
    threads: vi.fn(),
    setChat: vi.fn(),
    markRead: vi.fn(),
  },
  playSound: vi.fn(),
}));
vi.mock("./api", () => ({ tournamentApi: api, errorText: String }));
vi.mock("@/lib/social/sounds", () => ({ playSound }));

import type { ChatPage } from "./chat";
import {
  chatTabs,
  clearChats,
  closeChat,
  homeTabs,
  onChatNotice,
  openSetChat,
  openStaffThread,
  refreshUnread,
  setChatPage,
  unreadOf,
  unreadThreads,
  useTournamentChat,
} from "./chat";

const state = () => useTournamentChat.getState();
const line = (id: number, uid: string) => ({ id, from: { uid }, text: "gg" } as unknown as TournamentChatLine);
const waits = (over: Partial<TournamentUnread>): TournamentUnread => ({
  code: "ABCDEF",
  name: "Weekly",
  chats: [],
  needs: [],
  ...over,
});
const page = (over: Partial<ChatPage>): ChatPage => ({
  code: "ABCDEF",
  name: "Weekly",
  uid: "me",
  staff: false,
  entered: true,
  canPost: true,
  ...over,
});
const says = async (...tournaments: TournamentUnread[]) => {
  api.unread.mockResolvedValue({ tournaments });
  await refreshUnread();
};

beforeEach(() => {
  setChatPage(null);
  clearChats();
  for (const call of Object.values(api)) {
    call.mockReset().mockResolvedValue({ messages: [], threads: [], tournaments: [] });
  }
  playSound.mockClear();
  vi.spyOn(document, "hasFocus").mockReturnValue(true);
});

describe("a tournament's tab outside its page", () => {
  it("is there while something waits, one a tournament, with the count of all of it", async () => {
    await says(
      waits({
        chats: [
          { chat: "@p1", unread: 2, last: 10 },
          { chat: "1/7", unread: 1, last: 12 },
        ],
        needs: [{ why: "disputed", event: 2, set: 4 }],
      }),
      waits({ code: "GHJKLM", name: "Monthly", chats: [{ chat: "1/3", unread: 1, last: 5 }] }),
      waits({ code: "NOTHNG", name: "Quiet" }),
    );
    expect(homeTabs(state())).toEqual([
      { code: "ABCDEF", name: "Weekly", count: 4, event: 2 },
      { code: "GHJKLM", name: "Monthly", count: 1, event: 1 },
    ]);
  });

  it("goes when the tournament is opened, and comes back with something new alone", async () => {
    const chats = [{ chat: "@p1", unread: 1, last: 10 }];
    await says(waits({ chats }));
    setChatPage(page({ staff: true }));
    expect(homeTabs(state())).toEqual([]);
    // Still unread on the page, and in the Staff tab's count.
    expect(unreadOf(state(), "ABCDEF:@p1")).toBe(1);
    expect(unreadThreads(state())).toBe(1);

    setChatPage(null);
    expect(homeTabs(state())).toEqual([]);
    await says(waits({ chats: [{ chat: "@p1", unread: 2, last: 11 }] }));
    expect(homeTabs(state()).map((t) => t.count)).toEqual([2]);
  });

  it("stays while the page shows in a window nobody looks at", async () => {
    vi.mocked(document.hasFocus).mockReturnValue(false);
    await says(waits({ needs: [{ why: "absent", event: 1, set: 2 }] }));
    setChatPage(page({ staff: true }));
    setChatPage(null);
    expect(homeTabs(state())).toHaveLength(1);
  });

  it("sounds for a new line and an absent player, not for what waited at the start or has a card", async () => {
    const chats = [{ chat: "1/7", unread: 1, last: 12 }];
    await says(waits({ chats }));
    await says(waits({ chats, needs: [{ why: "disputed", event: 1, set: 4 }] }));
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(playSound).not.toHaveBeenCalled();
    await says(waits({ chats: [{ chat: "1/7", unread: 2, last: 13 }] }));
    await vi.waitFor(() => expect(playSound).toHaveBeenCalledTimes(1));
    await says(waits({ needs: [{ why: "absent", event: 1, set: 4 }] }));
    await vi.waitFor(() => expect(playSound).toHaveBeenCalledTimes(2));
  });
});

describe("the chats of a tournament's page", () => {
  const chats = () => chatTabs(state()).map((t) => t.chat);

  it("has Ask TOs for its entrants, and for who wrote to the staff before", () => {
    setChatPage(page({}));
    expect(chats()).toEqual(["room", "@me"]);
    setChatPage(page({ entered: false }));
    expect(chats()).toEqual(["room"]);
    useTournamentChat.setState({ lines: { "ABCDEF:@me": [line(1, "me")] } });
    expect(chats()).toEqual(["room", "@me"]);
    setChatPage(page({ staff: true }));
    expect(chats()).toEqual(["room"]);
  });

  it("adds a tab for a chat something came in, which stays away once closed until the next line", async () => {
    setChatPage(page({}));
    await says(waits({ chats: [{ chat: "1/7", unread: 1, last: 12 }] }));
    const tab = chatTabs(state())[2]!;
    expect([tab.chat, tab.set]).toEqual(["1/7", { event: 1, set: 7 }]);

    useTournamentChat.setState({ lines: { [tab.key]: [line(12, "p1")] } });
    closeChat(tab);
    await says(waits({ chats: [{ chat: "1/7", unread: 1, last: 12 }] }));
    expect(chats()).toEqual(["room", "@me"]);
    await says(waits({ chats: [{ chat: "1/7", unread: 2, last: 13 }] }));
    expect(chats()).toEqual(["room", "@me", "1/7"]);
  });

  it("names a player's thread that comes in before the list of them was read", async () => {
    setChatPage(page({ staff: true }));
    api.threads.mockResolvedValue({ threads: [{ uid: "p1", displayName: "Nyx", last: line(10, "p1") }] });
    await says(waits({ chats: [{ chat: "@p1", unread: 1, last: 10 }] }));
    await vi.waitFor(() => expect(chatTabs(state())[1]?.title).toBe("Nyx"));
  });

  it("opens one window at a time, and what it shows is read", async () => {
    api.setChat.mockResolvedValue({ messages: [line(3, "p1"), line(4, "p1")], read: 3 });
    setChatPage(page({}));
    await says(waits({ chats: [{ chat: "1/7", unread: 1, last: 4 }] }));
    openSetChat("ABCDEF", 1, 7);
    await vi.waitFor(() => expect(state().open).toBe("ABCDEF:1/7"));
    // It opens at the line that was new.
    expect(state().openedAt).toBe(3);
    await vi.waitFor(() => expect(api.markRead).toHaveBeenCalledWith("ABCDEF", "1/7", 4));
    expect(unreadOf(state(), "ABCDEF:1/7")).toBe(0);

    openStaffThread("ABCDEF", "me");
    await vi.waitFor(() => expect(state().open).toBe("ABCDEF:@me"));
  });

  it("counts the room for who talks in it, and takes a line down", () => {
    setChatPage(page({}));
    useTournamentChat.setState({ lines: { "ABCDEF:room": [line(1, "a"), line(2, "me")] } });
    onChatNotice({ code: "ABCDEF", change: "chat", chat: "room", message: line(3, "b") });
    expect(unreadOf(state(), "ABCDEF:room")).toBe(2);
    onChatNotice({ code: "ABCDEF", change: "chat", chat: "room", removed: 1 });
    expect(unreadOf(state(), "ABCDEF:room")).toBe(1);
    setChatPage(page({ canPost: false }));
    expect(unreadOf(state(), "ABCDEF:room")).toBe(0);
  });
});
