import React, { useRef } from "react";

import styles from "./resize_edge.module.css";

export type EdgeSizes = {
  /** The open width it starts at, and the least: dragged FOLD_BUFFER narrower than this, the column folds. */
  min: number;
  max: number;
  /** The folded column's width (where a drag from folded starts). */
  folded: number;
};

/** How far past its least open width a drag goes before the column folds: until then it stays at that width. */
export const FOLD_BUFFER = 60;

/** A stored width, within the column's sizes (an old or hand-edited value comes back in range). */
export const clampWidth = (width: number, sizes: EdgeSizes) =>
  Number.isFinite(width) ? Math.round(Math.min(sizes.max, Math.max(sizes.min, width))) : sizes.min;

/**
 * The width a drag gives the column: `null` folds it (more than FOLD_BUFFER narrower than its least open width),
 * otherwise the open width, from its least to its widest. `delta` is how far the edge moved outwards (away from the
 * column's side of the window).
 */
export const dragWidth = (startWidth: number, delta: number, sizes: EdgeSizes): number | null => {
  const width = startWidth + delta;
  return width < sizes.min - FOLD_BUFFER ? null : clampWidth(width, sizes);
};

/**
 * The drag edge between a side column and the page (the sidebar's right edge, the players rail's left): dragging it
 * makes the column wider, down to the width it opens at; it stays at that width for FOLD_BUFFER more, then snaps
 * folded, and dragging a folded column's edge back out past the same point opens it again. A double click puts the
 * open width back. It is a sibling of the column (zero width in the row, its grip over both sides of the line), so the
 * column's scrolling never moves it and it stays mounted while the column swaps between its folded and open forms.
 */
export const ResizeEdge = ({
  side,
  width,
  folded,
  sizes,
  onChange,
  testId,
}: {
  /** The column's side of the window. */
  side: "left" | "right";
  /** The open width (also kept while folded: opening by dragging starts again from the least). */
  width: number;
  folded: boolean;
  sizes: EdgeSizes;
  /** `null`: folded; a number: open at that width. */
  onChange: (width: number | null) => void;
  testId?: string;
}) => {
  const drag = useRef<{ pointer: number; x: number; start: number } | null>(null);
  const [dragging, setDragging] = React.useState(false);
  const outwards = side === "left" ? 1 : -1;

  const end = (e: React.PointerEvent) => {
    if (drag.current?.pointer !== e.pointerId) {
      return;
    }
    drag.current = null;
    setDragging(false);
    document.documentElement.removeAttribute("data-col-resize");
  };

  return (
    <div className={styles.slot} data-side={side}>
      <div
        className={styles.grip}
        role="separator"
        aria-orientation="vertical"
        data-dragging={dragging ? "" : undefined}
        data-testid={testId}
        onPointerDown={(e) => {
          if (e.button !== 0) {
            return;
          }
          e.preventDefault();
          e.currentTarget.setPointerCapture?.(e.pointerId);
          drag.current = {
            pointer: e.pointerId,
            x: e.clientX,
            start: folded ? sizes.folded : width,
          };
          setDragging(true);
          // The resize cursor everywhere while dragging, and no text selected under it (styles.scss).
          document.documentElement.setAttribute("data-col-resize", "");
        }}
        onPointerMove={(e) => {
          const d = drag.current;
          if (!d || d.pointer !== e.pointerId) {
            return;
          }
          onChange(dragWidth(d.start, (e.clientX - d.x) * outwards, sizes));
        }}
        onPointerUp={end}
        onPointerCancel={end}
        onLostPointerCapture={end}
        onDoubleClick={() => onChange(sizes.min)}
      />
    </div>
  );
};
