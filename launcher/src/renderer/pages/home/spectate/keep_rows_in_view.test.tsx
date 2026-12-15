import { cleanup, render } from "@testing-library/react";
import { useRef } from "react";
import { afterEach, describe, expect, it } from "vitest";

import { KeepRowsInView, listShift } from "./keep_rows_in_view";

describe("listShift", () => {
  it("is the move the rows in view share, not a row's that moved alone", () => {
    const before = [
      { id: "a", top: 100 },
      { id: "b", top: 142 },
      { id: "c", top: 184 },
    ];
    // A new game came in above: every row one down.
    expect(
      listShift(
        before,
        new Map([
          ["a", 142],
          ["b", 184],
          ["c", 226],
        ]),
      ),
    ).toBe(42);
    // "a"'s set started its next game and went to the top; the others went up into its place.
    expect(
      listShift(
        before,
        new Map([
          ["a", -900],
          ["b", 100],
          ["c", 142],
        ]),
      ),
    ).toBe(-42);
    // Nothing moved; none of them is left.
    expect(
      listShift(
        before,
        new Map([
          ["a", 100],
          ["b", 142],
          ["c", 184],
        ]),
      ),
    ).toBe(0);
    expect(listShift(before, new Map())).toBe(0);
    // A tie: the topmost row's move.
    expect(
      listShift(
        before.slice(0, 2),
        new Map([
          ["a", 0],
          ["b", 184],
        ]),
      ),
    ).toBe(-100);
  });
});

/**
 * jsdom lays nothing out: the rows' tops are the list's order times ROW from the scroller's content top, less its
 * scrollTop, as Chromium would put them; the bar is stuck at the scroller's top, BAR high.
 */
const ROW = 42;
const BAR = 40;
const VIEW = 200;
const LIST_TOP = 300;

function lay(scroller: HTMLElement, bar: HTMLElement, list: HTMLElement) {
  scroller.getBoundingClientRect = () => ({ top: 0, bottom: VIEW } as DOMRect);
  bar.getBoundingClientRect = () => ({ top: 0, bottom: BAR } as DOMRect);
  Array.from(list.children).forEach((li) => {
    (li as HTMLElement).getBoundingClientRect = () => {
      const index = Array.from(list.children).indexOf(li);
      const top = LIST_TOP + index * ROW - scroller.scrollTop;
      return { top, bottom: top + ROW } as DOMRect;
    };
  });
}

const Page = ({ ids, listKey = "" }: { ids: string[]; listKey?: string }) => {
  const listRef = useRef<HTMLUListElement>(null);
  const barRef = useRef<HTMLDivElement>(null);
  return (
    <div data-testid="scroller" style={{ overflowY: "auto" }}>
      <KeepRowsInView listRef={listRef} barRef={barRef} listKey={listKey} />
      <div ref={barRef} data-testid="bar" />
      <ul ref={listRef} data-testid="list">
        {ids.map((id) => (
          <li key={id} data-game-id={id}>
            {id}
          </li>
        ))}
      </ul>
    </div>
  );
};

describe("KeepRowsInView", () => {
  afterEach(cleanup);

  const ids = Array.from({ length: 30 }, (_, i) => `g${i}`);

  function setup(scrollTop: number) {
    const view = render(<Page ids={ids} />);
    const scroller = view.getByTestId("scroller");
    const relay = () => lay(scroller, view.getByTestId("bar"), view.getByTestId("list"));
    relay();
    scroller.scrollTop = scrollTop;
    const rerender = (next: string[], listKey = "") => {
      view.rerender(<Page ids={next} listKey={listKey} />);
      relay();
    };
    // React measures before its change with the old rows' boxes, and after it with the new ones'.
    return { scroller, rerender, relayBefore: relay };
  }

  it("keeps the rows in view where they were when a game comes in above them (bug report #733)", () => {
    const { scroller, rerender } = setup(600);
    // Rendered again, the new li gets its box only after React's change: lay() runs on the old rows first.
    rerender(["new", ...ids]);
    // The new row went in above the view: the page scrolled by its height.
    expect(scroller.scrollTop).toBe(600 + ROW);
  });

  it("follows the list, not the one row that went to the top", () => {
    const { scroller, rerender } = setup(600);
    // Rows in view: LIST_TOP + i * ROW - 600 between BAR and VIEW, so g8..g11. g9's set started its next game.
    rerender(["g9", ...ids.filter((id) => id !== "g9")]);
    // The rows above g9 went one down, those after it stayed: g8 moved down, g10 and g11 did not. Most in view stayed.
    expect(scroller.scrollTop).toBe(600);
  });

  it("does nothing at the page's top, so a new game shows there", () => {
    const { scroller, rerender } = setup(0);
    rerender(["new", ...ids]);
    expect(scroller.scrollTop).toBe(0);
  });

  it("does nothing when the sort, search or filter changed", () => {
    const { scroller, rerender } = setup(600);
    rerender(["new", ...ids], "elo");
    expect(scroller.scrollTop).toBe(600);
  });
});
