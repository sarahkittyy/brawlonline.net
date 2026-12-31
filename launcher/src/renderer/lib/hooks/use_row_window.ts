import { useCallback, useLayoutEffect, useRef, useState } from "react";

import { scrollParent } from "./use_rows_shown";

/** The drawn rows start and end at a multiple of this, so a scroll draws again only once every so many rows. */
const STEP = 10;
/** Rows drawn above and below the view, so a scroll finds them there already. */
export const EXTRA_ROWS = 20;
/** Until there is a row to measure. */
const DEFAULT_ROW_HEIGHT = 56;

type Window = { from: number; to: number; stuck: "top" | "bottom" | null; rowHeight: number };

/**
 * Which rows of a long table to draw: those in its scrolled view and {@link EXTRA_ROWS} on either side. The table (its
 * `ref`) starts at the top of the box it scrolls in, its head is sticky, and its rows (`tr[data-row]`) are all as tall
 * as each other; the caller keeps the room of the rows it leaves out, `rowHeight` (measured) each. `update` tells how many rows there are, and the
 * one that is sticky, whose `stuck` says which edge it is held at (null in its own place).
 */
export function useRowWindow() {
  const [table, ref] = useState<HTMLTableElement | null>(null);
  const [shown, setShown] = useState<Window>({
    from: 0,
    to: 2 * EXTRA_ROWS,
    stuck: null,
    rowHeight: DEFAULT_ROW_HEIGHT,
  });
  const list = useRef<{ count: number; sticky?: number }>({ count: 0 });
  const sizes = useRef({ row: DEFAULT_ROW_HEIGHT, head: 0 });
  const scroller = useRef<HTMLElement | null>(null);

  const place = useCallback(() => {
    const box = scroller.current;
    if (!box) {
      return;
    }
    const { count, sticky } = list.current;
    const { row, head } = sizes.current;
    const top = box.scrollTop;
    const bottom = top + box.clientHeight;
    const first = Math.min(Math.floor(top / row), Math.max(0, count - 1));
    const last = Math.ceil((bottom - head) / row);
    const from = Math.max(0, Math.floor(first / STEP) * STEP - EXTRA_ROWS);
    const to = Math.max(Math.ceil(last / STEP) * STEP + EXTRA_ROWS, from + 2 * EXTRA_ROWS);
    let stuck: Window["stuck"] = null;
    if (sticky != null) {
      stuck = sticky * row < top - 0.5 ? "top" : head + (sticky + 1) * row > bottom + 0.5 ? "bottom" : null;
    }
    setShown((w) =>
      w.from === from && w.to === to && w.stuck === stuck && w.rowHeight === row
        ? w
        : { from, to, stuck, rowHeight: row },
    );
  }, []);

  const measure = useCallback(() => {
    if (!table) {
      return;
    }
    const row = table.querySelector<HTMLElement>("tr[data-row]")?.offsetHeight;
    const head = table.tHead?.getBoundingClientRect().height ?? 0;
    sizes.current = { row: row || sizes.current.row, head };
    table.style.setProperty("--leaderboard-head", `${head}px`);
    place();
  }, [table, place]);

  useLayoutEffect(() => {
    const box = table ? scrollParent(table) : null;
    scroller.current = box;
    if (!table || !box) {
      return;
    }
    measure();
    box.addEventListener("scroll", place, { passive: true });
    const resized = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(measure);
    resized?.observe(box);
    return () => {
      box.removeEventListener("scroll", place);
      resized?.disconnect();
      scroller.current = null;
    };
  }, [table, measure, place]);

  const update = useCallback(
    (count: number, sticky?: number) => {
      list.current = { count, sticky };
      measure();
    },
    [measure],
  );

  /** Scrolls a row to the middle of the view. */
  const scrollToRow = useCallback(
    (index: number) => {
      const box = scroller.current;
      if (box) {
        const { row, head } = sizes.current;
        box.scrollTop = Math.max(0, index * row - (box.clientHeight - head - row) / 2);
        place();
      }
    },
    [place],
  );

  return { ref, ...shown, update, scrollToRow };
}
