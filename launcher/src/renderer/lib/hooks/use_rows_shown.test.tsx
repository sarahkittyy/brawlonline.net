import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { useRowsShown } from "./use_rows_shown";

/** IntersectionObserver as the page has it: `near()` tells the one watching that its marker came near the view. */
let observers: { cb: IntersectionObserverCallback; on: boolean; root: Element | null }[] = [];
const near = () =>
  act(() => {
    const o = observers.filter((x) => x.on).at(-1)!;
    o.cb([{ isIntersecting: true } as IntersectionObserverEntry], {} as IntersectionObserver);
  });

beforeEach(() => {
  observers = [];
  vi.stubGlobal(
    "IntersectionObserver",
    class {
      o: { cb: IntersectionObserverCallback; on: boolean; root: Element | null };
      constructor(cb: IntersectionObserverCallback, init?: IntersectionObserverInit) {
        this.o = { cb, on: false, root: (init?.root as Element | null) ?? null };
        observers.push(this.o);
      }
      observe() {
        this.o.on = true;
      }
      disconnect() {
        this.o.on = false;
      }
    },
  );
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const List = ({ total, reset }: { total: number; reset?: string }) => {
  const rows = useRowsShown(total, { step: 10, reset });
  return (
    <div data-testid="scroller" style={{ overflowY: "auto", height: 100 }}>
      <ul>
        {Array.from({ length: rows.shown }, (_, i) => (
          <li key={i} data-testid="row" />
        ))}
        {rows.shown < total && <li ref={rows.marker} data-testid="marker" />}
      </ul>
    </div>
  );
};

const rows = () => screen.queryAllByTestId("row").length;

describe("useRowsShown", () => {
  it("draws a step, a step more each time the marker comes near, and no marker once every row is drawn", () => {
    render(<List total={25} />);
    expect(rows()).toBe(10);
    // Watched within the list's own scroller.
    expect(observers.at(-1)!.root).toBe(screen.getByTestId("scroller"));
    near();
    expect(rows()).toBe(20);
    near();
    expect(rows()).toBe(25);
    expect(screen.queryByTestId("marker")).toBeNull();
    expect(observers.some((o) => o.on)).toBe(false);
  });

  it("draws one step again for another search, and at the very top of its scroller", () => {
    const { rerender } = render(<List total={50} reset="a" />);
    near();
    near();
    expect(rows()).toBe(30);
    rerender(<List total={50} reset="b" />);
    expect(rows()).toBe(10);
    near();
    near();
    near();
    near();
    expect(rows()).toBe(50);
    // Every row drawn (no marker left): scrolling still brings the list back to a step at the top, not before.
    const scroller = screen.getByTestId("scroller");
    scroller.scrollTop = 40;
    fireEvent.scroll(scroller);
    expect(rows()).toBe(50);
    scroller.scrollTop = 0;
    fireEvent.scroll(scroller);
    expect(rows()).toBe(10);
  });

  it("draws every row without IntersectionObserver", () => {
    vi.unstubAllGlobals();
    vi.stubGlobal("IntersectionObserver", undefined);
    render(<List total={25} />);
    expect(rows()).toBe(25);
  });
});
