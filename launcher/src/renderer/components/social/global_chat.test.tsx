import type { GlobalChatLine, SocialPlayer, SocialState } from "@social/types";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { CONTROLLER_SCROLL } from "@/lib/controller/controller_nav";
import { useAccount } from "@/lib/hooks/use_account";
import { useGlobalChatSeen } from "@/lib/social/global_chat_seen";
import { useSocial } from "@/lib/social/use_social";
import type * as MainSlotModule from "@/pages/home/overview/online_players/main_slot";
import { createServiceProvider } from "@/services";
import type { Services } from "@/services/types";

import { CHAT_STEP, GlobalChat, timeOf } from "./global_chat";

// Each line's main: drawn by the real one, counted.
const mainDraws = vi.hoisted(() => ({ n: 0 }));
vi.mock("@/pages/home/overview/online_players/main_slot", async (importOriginal) => {
  const real = await importOriginal<typeof MainSlotModule>();
  const RealMainSlot = real.MainSlot;
  return {
    ...real,
    MainSlot: (props: React.ComponentProps<typeof RealMainSlot>) => {
      mainDraws.n++;
      return <RealMainSlot {...props} />;
    },
  };
});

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
  (window as any).launcher = { ...(window as any).launcher, social };
  useGlobalChatSeen.setState({ seenId: null });
  toasts.showError.mockClear();
});

afterEach(() => {
  cleanup();
  localStorage.clear();
});

/** The player's wheel takes the view up to `top` from the bottom. */
const wheelUpTo = (view: HTMLElement, top: number) => {
  view.scrollTop = view.scrollHeight;
  fireEvent.scroll(view);
  fireEvent.wheel(view, { deltaY: -100 });
  view.scrollTop = top;
  fireEvent.scroll(view);
};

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
    Object.defineProperty(view, "scrollHeight", { configurable: true, value: 3000 });
    Object.defineProperty(view, "clientHeight", { configurable: true, value: 200 });
    social.loadOlderGlobal.mockClear();
    wheelUpTo(view, 1000);
    // The browser keeps the rows in place only then (its scroll anchoring took the view a row up at the bottom).
    expect(screen.getByTestId("global-chat-lines").dataset.following).toBe("false");
    expect(screen.getByTestId("global-chat-to-bottom").textContent).toBe("Back to bottom");
    expect(social.loadOlderGlobal).not.toHaveBeenCalled();
    // Within 800 px of the top: they are read well before the view gets there (bug reports #600, #611).
    view.scrollTop = 700;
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
    expect(screen.getByTestId("global-chat-lines").dataset.following).toBe("true");
    expect(screen.queryByTestId("global-chat-to-bottom")).toBeNull();
    expect(view.scrollTop).toBe(3000);
  });

  it("asks two screens ahead in a tall view", () => {
    setChat([line(5, BOB, "five")], true);
    renderChat();
    const view = screen.getByTestId("global-chat-lines");
    Object.defineProperty(view, "scrollHeight", { configurable: true, value: 5000 });
    Object.defineProperty(view, "clientHeight", { configurable: true, value: 600 });
    social.loadOlderGlobal.mockClear();
    wheelUpTo(view, 1300);
    expect(social.loadOlderGlobal).not.toHaveBeenCalled();
    view.scrollTop = 1100;
    fireEvent.scroll(view);
    expect(social.loadOlderGlobal).toHaveBeenCalled();
  });

  it("keeps the line in view where it was when older lines go in above at the top", () => {
    // jsdom lays nothing out: each line is 40 px down from the one before it.
    const tops = vi.spyOn(HTMLElement.prototype, "offsetTop", "get").mockImplementation(function (this: HTMLElement) {
      return Array.from(this.parentElement?.children ?? []).indexOf(this) * 40;
    });
    try {
      setChat([line(5, BOB, "five"), line(6, BOB, "six")], true);
      renderChat();
      const view = screen.getByTestId("global-chat-lines");
      Object.defineProperty(view, "scrollHeight", { configurable: true, value: 1000 });
      Object.defineProperty(view, "clientHeight", { configurable: true, value: 200 });
      wheelUpTo(view, 0);
      act(() =>
        setChat([line(3, BOB, "three"), line(4, BOB, "four"), line(5, BOB, "five"), line(6, BOB, "six")], true),
      );
      // No scroll anchoring in jsdom, as in Chromium at the very top: the view moves down by the two lines.
      expect(view.scrollTop).toBe(80);
    } finally {
      tops.mockRestore();
    }
  });

  it("redraws no line on a social update that isn't about the chat", () => {
    const lines = [line(5, BOB, "five"), line(6, BOB, "six")];
    setChat(lines);
    renderChat();
    mainDraws.n = 0;
    // The app sends the whole state on every change: the same lines as new objects.
    act(() => setChat(structuredClone(lines)));
    expect(mainDraws.n).toBe(0);
    // Older lines going in draw only themselves; a changed line is drawn again.
    act(() => setChat([line(4, BOB, "four"), line(5, BOB, "five"), line(6, BOB, "six (edited)")]));
    expect(mainDraws.n).toBe(2);
    expect(texts()[2]).toContain("six (edited)");
  });

  it("draws the newest lines, more as the view nears their top, and only the newest again back at the bottom", () => {
    // A full view, 3000 px of lines in 200, each line 40 px down from the one before it (jsdom lays nothing out).
    const height = vi.spyOn(HTMLElement.prototype, "scrollHeight", "get").mockReturnValue(3000);
    const client = vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(200);
    const tops = vi.spyOn(HTMLElement.prototype, "offsetTop", "get").mockImplementation(function (this: HTMLElement) {
      return Array.from(this.parentElement?.children ?? []).indexOf(this) * 40;
    });
    try {
      const many = Array.from({ length: CHAT_STEP * 2 + 30 }, (_, i) => line(i + 1, BOB, `l${i + 1}`));
      setChat(many);
      renderChat();
      const view = screen.getByTestId("global-chat-lines");
      expect(texts()).toHaveLength(CHAT_STEP);
      expect(texts().at(-1)).toContain(`l${many.length}`);
      // Scrolled up, not yet near the top: the same lines; a new line goes in under them.
      wheelUpTo(view, 1500);
      expect(texts()).toHaveLength(CHAT_STEP);
      const more = [...many, line(many.length + 1, BOB, "new")];
      act(() => setChat(more));
      expect(texts()).toHaveLength(CHAT_STEP + 1);
      // Near the top: the lines before them are drawn (before any is read from the server), the view moved down by them.
      view.scrollTop = 500;
      fireEvent.scroll(view);
      expect(texts()).toHaveLength(CHAT_STEP * 2 + 1);
      expect(view.scrollTop).toBe(500 + CHAT_STEP * 40);
      view.scrollTop = 400;
      fireEvent.scroll(view);
      expect(texts()).toHaveLength(more.length);
      expect(social.loadOlderGlobal).not.toHaveBeenCalled();
      // Back at the bottom: the newest lines only.
      view.scrollTop = 2800;
      fireEvent.scroll(view);
      expect(texts()).toHaveLength(CHAT_STEP);
      expect(texts().at(-1)).toContain("new");
    } finally {
      height.mockRestore();
      client.mockRestore();
      tops.mockRestore();
    }
  });

  describe("in WebKit, whose wheel scroll runs on to where the bottom was (bug report #963)", () => {
    const lineTops = () => {
      // jsdom lays nothing out: 40 px a line, 200 px of them in view.
      const spies = [
        vi.spyOn(navigator, "userAgent", "get").mockReturnValue("X11; Linux AppleWebKit/605.1.15 Version/60.5 Safari"),
        vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(200),
        vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(40),
        vi.spyOn(HTMLElement.prototype, "scrollHeight", "get").mockImplementation(function (this: HTMLElement) {
          return this.children.length * 40;
        }),
        vi.spyOn(HTMLElement.prototype, "offsetTop", "get").mockImplementation(function (this: HTMLElement) {
          const at = Array.from(this.parentElement?.children ?? []).indexOf(this);
          return this.dataset.testid === "global-chat-line" ? at * 40 : 0;
        }),
      ];
      return () => spies.forEach((s) => s.mockRestore());
    };
    const many = Array.from({ length: CHAT_STEP * 2 }, (_, i) => line(i + 1, BOB, `l${i + 1}`));

    it("still follows when a line comes during a scroll down to the bottom", () => {
      const restore = lineTops();
      vi.useFakeTimers();
      try {
        const few = many.slice(0, 30);
        setChat(few);
        renderChat();
        const view = screen.getByTestId("global-chat-lines");
        wheelUpTo(view, 900);
        fireEvent.wheel(view, { deltaY: 100 });
        fireEvent.scroll(view);
        expect(screen.getByTestId("global-chat-to-bottom")).toBeTruthy();
        act(() => setChat([...few, line(31, BOB, "new")]));
        // The scroll ends where the bottom was when the wheel turned: a line short of it now.
        view.scrollTop = 1000;
        fireEvent.scroll(view);
        expect(screen.queryByTestId("global-chat-to-bottom")).toBeNull();
        act(() => void vi.advanceTimersByTime(1000));
        expect(view.scrollTop).toBe(31 * 40);
      } finally {
        vi.useRealTimers();
        restore();
      }
    });

    it.each([false, true])("keeps up with a busy chat after a scroll down (Back to bottom clicked: %s)", (click) => {
      const restore = lineTops();
      vi.useFakeTimers();
      try {
        setChat(many.slice(0, 30));
        renderChat();
        const view = screen.getByTestId("global-chat-lines");
        view.scrollTo = vi.fn() as any;
        wheelUpTo(view, 500);
        fireEvent.wheel(view, { deltaY: 100 });
        view.scrollTop = click ? 600 : 1000;
        fireEvent.scroll(view);
        if (click) {
          fireEvent.click(screen.getByTestId("global-chat-to-bottom"));
        }
        // A line every 200 ms, each with a scroll event of its own: the scroll never seems to end.
        for (let n = 31; n <= 45; n++) {
          act(() => setChat(many.slice(0, n)));
          if (click) {
            expect(view.scrollTop).toBe(n * 40);
          }
          fireEvent.scroll(view);
          act(() => void vi.advanceTimersByTime(200));
        }
        expect(view.scrollTop).toBe(45 * 40);
      } finally {
        vi.useRealTimers();
        restore();
      }
    });

    it("draws older lines only once the scroll has ended", () => {
      const restore = lineTops();
      vi.useFakeTimers();
      try {
        setChat(many);
        renderChat();
        const view = screen.getByTestId("global-chat-lines");
        act(() => void vi.advanceTimersByTime(1000));
        fireEvent.wheel(view, { deltaY: -100 });
        view.scrollTop = 500;
        fireEvent.scroll(view);
        expect(texts()).toHaveLength(CHAT_STEP);
        act(() => void vi.advanceTimersByTime(1000));
        expect(texts()).toHaveLength(CHAT_STEP * 2);
        expect(view.scrollTop).toBe(500 + CHAT_STEP * 40);
      } finally {
        vi.useRealTimers();
        restore();
      }
    });
  });

  describe("on its way to the bottom (board card 2465)", () => {
    // jsdom lays nothing out: 40 px a line, 200 px of them in view, and scrollTo is a smooth scroll the test moves.
    const few = Array.from({ length: 30 }, (_, i) => line(i + 1, BOB, `l${i + 1}`));
    let restore = () => {};
    beforeEach(() => {
      const spies = [
        vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(200),
        vi.spyOn(HTMLElement.prototype, "scrollHeight", "get").mockImplementation(function (this: HTMLElement) {
          return this.children.length * 40;
        }),
      ];
      restore = () => spies.forEach((s) => s.mockRestore());
      vi.useFakeTimers();
    });
    afterEach(() => {
      vi.useRealTimers();
      restore();
    });
    const scrolledUp = () => {
      setChat(few);
      renderChat();
      const view = screen.getByTestId("global-chat-lines");
      view.scrollTo = vi.fn() as any;
      wheelUpTo(view, 500);
      return view;
    };
    const shown = () => screen.queryByTestId("global-chat-to-bottom") !== null;

    it("Back to bottom gets there and follows when a line comes during its scroll", () => {
      const view = scrolledUp();
      fireEvent.click(screen.getByTestId("global-chat-to-bottom"));
      view.scrollTop = 800;
      fireEvent.scroll(view);
      expect(shown()).toBe(false);
      act(() => setChat([...few, line(31, BOB, "new")]));
      // The scroll ends where the bottom was at the click: a line short of it now.
      view.scrollTop = 1000;
      fireEvent.scroll(view);
      act(() => void vi.advanceTimersByTime(1000));
      expect(view.scrollTop).toBe(31 * 40);
      expect(shown()).toBe(false);
      act(() => setChat([...few, line(31, BOB, "new"), line(32, BOB, "newer")]));
      expect(view.scrollTop).toBe(32 * 40);
    });

    it("a sent message is followed through what is left of a scroll, and through the server's answer", async () => {
      const view = scrolledUp();
      const input = screen.getByTestId("global-chat-input");
      fireEvent.change(input, { target: { value: "mine" } });
      await act(async () => {
        fireEvent.keyDown(input, { key: "Enter" });
      });
      act(() => setChat([...few, line(1, ME, "mine", true)]));
      view.scrollTop = 1000;
      fireEvent.scroll(view);
      expect(shown()).toBe(false);
      act(() => setChat([...few, line(31, ME, "mine")]));
      act(() => void vi.advanceTimersByTime(1000));
      expect(view.scrollTop).toBe(31 * 40);
      expect(shown()).toBe(false);
    });

    it("stops when the player scrolls up", () => {
      const view = scrolledUp();
      fireEvent.click(screen.getByTestId("global-chat-to-bottom"));
      view.scrollTop = 800;
      fireEvent.scroll(view);
      act(() => void vi.advanceTimersByTime(300));
      fireEvent.wheel(view, { deltaY: -100 });
      view.scrollTop = 700;
      fireEvent.scroll(view);
      act(() => void vi.advanceTimersByTime(1000));
      expect(view.scrollTop).toBe(700);
      expect(shown()).toBe(true);
    });

    it("a view moved off the bottom by anything but the player follows on and goes back (board card 2498)", () => {
      const view = scrolledUp();
      fireEvent.click(screen.getByTestId("global-chat-to-bottom"));
      view.scrollTop = 1200;
      fireEvent.scroll(view);
      act(() => void vi.advanceTimersByTime(5000));
      // Long after the click, at rest: the view ends up a message or two short. A finger rests on the trackpad.
      fireEvent.wheel(view, { deltaY: -4 });
      view.scrollTop = 940;
      fireEvent.scroll(view);
      expect(shown()).toBe(false);
      act(() => setChat([...few, line(31, BOB, "new")]));
      expect(view.scrollTop).toBe(31 * 40);
      view.scrollTop = 940;
      fireEvent.scroll(view);
      act(() => void vi.advanceTimersByTime(1000));
      expect(view.scrollTop).toBe(31 * 40);
      expect(shown()).toBe(false);
    });

    it("what is left of a swipe up doesn't undo Back to bottom, a new swipe does (board card 2498)", () => {
      const view = scrolledUp();
      fireEvent.click(screen.getByTestId("global-chat-to-bottom"));
      let top = 900;
      const turn = (deltaY: number) => {
        act(() => void vi.advanceTimersByTime(16));
        fireEvent.wheel(view, { deltaY });
        view.scrollTop = top += deltaY;
        fireEvent.scroll(view);
      };
      view.scrollTop = top;
      fireEvent.scroll(view);
      [-60, -50, -40, -30, -20, -10, -5, -2].forEach(turn);
      expect(shown()).toBe(false);
      act(() => void vi.advanceTimersByTime(400));
      expect(view.scrollTop).toBe(1200);
      top = 1000;
      [-10, -30, -60].forEach(turn);
      expect(shown()).toBe(true);
    });

    it("holds the view on the player's own line under what is left of a swipe up, however uneven (board card 2673)", () => {
      const view = scrolledUp();
      const turn = (deltaY: number, ms = 16) => {
        act(() => void vi.advanceTimersByTime(ms));
        fireEvent.wheel(view, { deltaY });
        // As the browser: a view held still isn't moved by the wheel.
        if (view.style.overflowY !== "hidden") {
          view.scrollTop += deltaY;
          fireEvent.scroll(view);
        }
      };
      [-30, -29, -28, -27, -26, -25].forEach((d) => turn(d));
      const input = screen.getByTestId("global-chat-input");
      fireEvent.change(input, { target: { value: "mine" } });
      fireEvent.keyDown(input, { key: "Enter" });
      act(() => setChat([...few, line(1, ME, "mine", true)]));
      const bottom = view.scrollTop;
      expect(bottom).toBe(31 * 40);
      [-20, -4, -26, -3, -13, -2, -10, -1, -6].forEach((d) => {
        turn(d, 25);
        expect(view.scrollTop).toBe(bottom);
      });
      expect(shown()).toBe(false);
      // The glide is over: the wheel moves the view again.
      act(() => void vi.advanceTimersByTime(200));
      expect(view.style.overflowY).toBe("");
      [-60, -120, -180].forEach((d) => turn(d));
      expect(view.scrollTop).toBe(bottom - 360);
      expect(shown()).toBe(true);
    });

    it("lets go of the view at a new swipe up during what is left of the last one", () => {
      const view = scrolledUp();
      act(() => void vi.advanceTimersByTime(500));
      fireEvent.wheel(view, { deltaY: -20 });
      fireEvent.click(screen.getByTestId("global-chat-to-bottom"));
      expect(view.style.overflowY).toBe("hidden");
      act(() => void vi.advanceTimersByTime(50));
      fireEvent.wheel(view, { deltaY: -5 });
      expect(view.style.overflowY).toBe("hidden");
      act(() => void vi.advanceTimersByTime(50));
      fireEvent.wheel(view, { deltaY: -90 });
      expect(view.style.overflowY).toBe("");
    });

    it.each([
      ["the scrollbar", (view: HTMLElement) => fireEvent.pointerDown(view)],
      ["a key", () => fireEvent.keyDown(document.body, { key: "PageUp" })],
      ["the controller", (view: HTMLElement) => fireEvent(view, new Event(CONTROLLER_SCROLL))],
    ])("stops following when the player scrolls up by %s", (_, by) => {
      setChat(few);
      renderChat();
      const view = screen.getByTestId("global-chat-lines");
      by(view);
      view.scrollTop = 700;
      fireEvent.scroll(view);
      expect(shown()).toBe(true);
      act(() => setChat([...few, line(31, BOB, "new")]));
      expect(view.scrollTop).toBe(700);
    });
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
