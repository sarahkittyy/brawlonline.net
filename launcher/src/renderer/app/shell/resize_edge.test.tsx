import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import React from "react";
import { afterEach, describe, expect, it } from "vitest";

import { type EdgeSizes, clampWidth, dragWidth, ResizeEdge } from "./resize_edge";

const sizes: EdgeSizes = { min: 216, max: 360, folded: 61 };

afterEach(cleanup);

describe("dragWidth", () => {
  it("widens up to the widest", () => {
    expect(dragWidth(216, 50, sizes)).toBe(266);
    expect(dragWidth(216, 500, sizes)).toBe(360);
  });

  it("folds narrower than the least open width", () => {
    expect(dragWidth(216, 0, sizes)).toBe(216);
    expect(dragWidth(216, -1, sizes)).toBeNull();
    expect(dragWidth(300, -85, sizes)).toBeNull();
  });

  it("opens a folded column once dragged out past the least open width", () => {
    expect(dragWidth(61, 100, sizes)).toBeNull();
    expect(dragWidth(61, 155, sizes)).toBe(216);
  });

  it("holds at the least open width until dragged past foldSnap", () => {
    const soft: EdgeSizes = { ...sizes, foldSnap: 80 };
    expect(dragWidth(216, -20, soft)).toBe(216);
    expect(dragWidth(216, -80, soft)).toBe(216);
    expect(dragWidth(216, -81, soft)).toBeNull();
    // Already folded still requires reaching `min` to reopen.
    expect(dragWidth(61, 100, soft)).toBeNull();
    expect(dragWidth(61, 155, soft)).toBe(216);
  });
});

describe("clampWidth", () => {
  it("brings a stored width back in range", () => {
    expect(clampWidth(100, sizes)).toBe(216);
    expect(clampWidth(999, sizes)).toBe(360);
    expect(clampWidth(Number.NaN, sizes)).toBe(216);
  });
});

/** The column's state as the sidebar keeps it: folded, or open at a width. */
const Column = ({ side, start }: { side: "left" | "right"; start: number | null }) => {
  const [width, setWidth] = React.useState(start ?? sizes.min);
  const [folded, setFolded] = React.useState(start === null);
  return (
    <>
      <span data-testid="state">{folded ? "folded" : width}</span>
      <ResizeEdge
        side={side}
        width={width}
        folded={folded}
        sizes={sizes}
        testId="edge"
        onChange={(next) => {
          setFolded(next === null);
          if (next !== null) {
            setWidth(next);
          }
        }}
      />
    </>
  );
};

const drag = (from: number, ...to: number[]) => {
  const edge = screen.getByTestId("edge");
  fireEvent.pointerDown(edge, { button: 0, pointerId: 1, clientX: from });
  for (const x of to) {
    fireEvent.pointerMove(edge, { pointerId: 1, clientX: x });
  }
  fireEvent.pointerUp(edge, { pointerId: 1, clientX: to[to.length - 1] });
};

const state = () => screen.getByTestId("state").textContent;

describe("ResizeEdge", () => {
  it("drags the sidebar's right edge wider, then snaps it folded below its least width", () => {
    render(<Column side="left" start={216} />);
    drag(216, 260, 300);
    expect(state()).toBe("300");
    drag(300, 250, 200);
    expect(state()).toBe("folded");
    expect(document.documentElement.hasAttribute("data-col-resize")).toBe(false);
  });

  it("drags the rail's left edge leftwards to widen it", () => {
    render(<Column side="right" start={216} />);
    drag(1000, 950);
    expect(state()).toBe("266");
    drag(950, 1100);
    expect(state()).toBe("folded");
  });

  it("opens a folded column dragged out, and keeps following within the same drag", () => {
    render(<Column side="left" start={null} />);
    drag(61, 150, 216, 280, 100);
    expect(state()).toBe("folded");
    drag(61, 150, 216, 280);
    expect(state()).toBe("280");
  });

  it("puts the least width back on a double click", () => {
    render(<Column side="left" start={320} />);
    fireEvent.doubleClick(screen.getByTestId("edge"));
    expect(state()).toBe("216");
  });
});
