import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import React from "react";
import { afterEach, describe, expect, it } from "vitest";

import { type EdgeSizes, clampWidth, dragWidth, FOLD_BUFFER, ResizeEdge } from "./resize_edge";

const sizes: EdgeSizes = { min: 216, max: 360, folded: 61 };

afterEach(cleanup);

describe("dragWidth", () => {
  it("widens up to the widest", () => {
    expect(dragWidth(216, 50, sizes)).toBe(266);
    expect(dragWidth(216, 500, sizes)).toBe(360);
  });

  it("stays at the least open width through the buffer, then folds", () => {
    expect(dragWidth(216, 0, sizes)).toBe(216);
    expect(dragWidth(216, -1, sizes)).toBe(216);
    expect(dragWidth(300, -84 - FOLD_BUFFER, sizes)).toBe(216);
    expect(dragWidth(300, -85 - FOLD_BUFFER, sizes)).toBeNull();
  });

  it("opens a folded column at the least width once dragged out into the buffer", () => {
    expect(dragWidth(61, 154 - FOLD_BUFFER, sizes)).toBeNull();
    expect(dragWidth(61, 155 - FOLD_BUFFER, sizes)).toBe(216);
    expect(dragWidth(61, 155, sizes)).toBe(216);
  });

  it("holds at the least open width until dragged past foldSnap", () => {
    const soft: EdgeSizes = { ...sizes, foldSnap: 60 };
    expect(dragWidth(216, -20, soft)).toBe(216);
    expect(dragWidth(216, -60, soft)).toBe(216);
    expect(dragWidth(216, -61, soft)).toBeNull();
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
  it("drags the sidebar's right edge wider, holds its least width, then snaps it folded", () => {
    render(<Column side="left" start={216} />);
    drag(216, 260, 300);
    expect(state()).toBe("300");
    drag(300, 250, 180);
    expect(state()).toBe("216");
    drag(216, 180, 140);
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
