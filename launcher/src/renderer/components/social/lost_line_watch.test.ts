import type { GlobalChatLine } from "@social/types";
import log from "electron-log";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { LostLineWatch, resetLostLineWatch } from "./lost_line_watch";

const ROW = 28;
const VIEW = 280;

const line = (id: number, text = `line ${id}`, uid = "bob"): GlobalChatLine => ({
  key: id ? `g${id}` : `p-${text}`,
  id,
  author: { uid, displayName: "Bob", connectCode: "BOB#2" },
  text,
  at: id,
  ...(id === 0 && { pending: true }),
});

describe("LostLineWatch", () => {
  let warn: ReturnType<typeof vi.spyOn>;
  let view: HTMLElement;
  let up = 0;
  let following = true;
  let watch: LostLineWatch;

  const draw = (lines: GlobalChatLine[]) => {
    view.replaceChildren(
      ...lines.map((_, i) => {
        const row = document.createElement("div");
        row.getBoundingClientRect = () => ({ bottom: VIEW - (lines.length - 1 - i) * ROW + up } as DOMRect);
        return row;
      }),
    );
    watch.drew(lines);
  };
  const pass = (ms: number) => vi.advanceTimersByTime(ms);
  const said = () => warn.mock.calls.map((c: unknown[]) => String(c[0]));

  beforeEach(() => {
    vi.useFakeTimers();
    resetLostLineWatch();
    warn = vi.spyOn(log, "warn").mockImplementation(() => undefined);
    view = document.createElement("div");
    view.getBoundingClientRect = () => ({ bottom: VIEW } as DOMRect);
    [up, following] = [0, true];
    watch = new LostLineWatch(
      () => view,
      () => following,
    );
  });
  afterEach(() => {
    watch.closed();
    warn.mockRestore();
    vi.useRealTimers();
  });

  it("says nothing of lines that come and stay, the player's own taking the server's place", () => {
    draw([line(1)]);
    pass(200);
    draw([line(1), line(0, "secret", "me")]);
    pass(200);
    draw([line(1), line(2, "secret", "me")]);
    pass(200);
    draw([line(1), line(2, "secret", "me"), line(3)]);
    pass(9000);
    expect(said()).toEqual([]);
  });

  it("says when the newest line left the list and came back, without its text", () => {
    draw([line(1), line(2, "secret")]);
    pass(500);
    draw([line(1)]);
    pass(1000);
    draw([line(1), line(2, "secret")]);
    pass(100);
    expect(said()).toHaveLength(1);
    expect(said()[0]).toMatch(/line 2 left the list for \d+ ms by itself/);
    expect(said()[0]).not.toContain("secret");
  });

  it("says when the view was off the newest line for a while, not when the player scrolled up", () => {
    draw([line(1), line(2)]);
    pass(500);
    up = 28;
    watch.scrolled();
    pass(1000);
    up = 0;
    watch.scrolled();
    pass(100);
    expect(said()).toHaveLength(1);
    expect(said()[0]).toMatch(/line 2 was 28 px under the view for \d+ ms/);
    [up, following] = [28, false];
    watch.scrolled();
    pass(1000);
    [up, following] = [0, true];
    watch.scrolled();
    pass(100);
    expect(said()).toHaveLength(1);
  });

  it("says nothing of a deleted line", () => {
    draw([line(1), line(2)]);
    pass(500);
    draw([line(1)]);
    pass(9000);
    draw([line(1), line(3)]);
    pass(9000);
    expect(said()).toEqual([]);
  });

  it("looks at the next lines after a deleted one in a chat that goes on", () => {
    draw([line(1), line(2)]);
    pass(500);
    const lines = [line(1)];
    for (let id = 3; id < 12; id++) {
      lines.push(line(id));
      draw(lines.slice());
      pass(1000);
    }
    expect(said()).toEqual([]);
    draw(lines.slice(0, -1));
    pass(1000);
    draw(lines);
    pass(100);
    expect(said()).toHaveLength(1);
    expect(said()[0]).toContain("line 11 left the list");
  });

  it("says when the whole chat was drawn anew", () => {
    watch.opened();
    watch.closed();
    pass(1000);
    watch.opened();
    expect(said()).toEqual(["Global chat: drawn anew 1000 ms after it went"]);
  });
});
