import type { ReactNode } from "react";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";

import styles from "./skins_page.module.css";

/** Drawn beyond what is in view, above and below, px. */
const OVERSCAN = 500;
/** Without a measured size (a test's DOM): this many items are drawn. */
const UNMEASURED = 24;
const HEAD_HEIGHT = 44;

export type GridSection<T> = {
  key: string | number;
  /** Absent: the items alone. */
  head?: ReactNode;
  items: T[];
};

type Props<T> = {
  sections: GridSection<T>[];
  /** The least width of an item: as many fit in a row as can, and share its whole width. 0: one to a row. */
  minWidth: number;
  /** Fixed number of items per row; overrides `minWidth` when set. */
  columns?: number;
  /** An item's height, by its width. */
  height: (width: number) => number;
  gap: number;
  itemKey: (item: T) => string | number;
  render: (item: T) => ReactNode;
  /** The items drawn now (first, end; counted through the sections), as they change: what the page loads for. */
  onShown?: (first: number, end: number) => void;
  /** The item to scroll to, once it is among them (`itemKey`). */
  reveal?: string | number;
  onRevealed?: () => void;
};

type Line<T> = { top: number; key: string; head?: ReactNode; items: T[]; first: number };

/**
 * Only the items in view (and a little around) are in the DOM: a library or a list of hundreds of skins scrolls as
 * one of a dozen.
 */
export const VirtualGrid = <T,>({
  sections,
  minWidth,
  columns: fixedColumns,
  height,
  gap,
  itemKey,
  render,
  onShown,
  reveal,
  onRevealed,
}: Props<T>) => {
  const box = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ width: 0, height: 0 });
  const [top, setTop] = useState(0);

  useLayoutEffect(() => {
    const el = box.current;
    if (!el) {
      return;
    }
    const measure = () => {
      const style = getComputedStyle(el);
      const padding = (parseFloat(style.paddingLeft) || 0) + (parseFloat(style.paddingRight) || 0);
      setSize({ width: el.clientWidth - padding, height: el.clientHeight });
    };
    measure();
    const observer = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(measure);
    observer?.observe(el);
    return () => observer?.disconnect();
  }, []);

  const measured = size.width > 0 && size.height > 0;
  const columns =
    fixedColumns !== undefined && fixedColumns > 0
      ? Math.max(1, Math.round(fixedColumns))
      : minWidth > 0 && measured
      ? Math.max(1, Math.floor((size.width + gap) / (minWidth + gap)))
      : 1;
  const width = (size.width - gap * (columns - 1)) / columns;
  const itemHeight = Math.round(height(width));

  const { lines, total, count } = useMemo(() => {
    const out: Line<T>[] = [];
    let y = 0;
    let at = 0;
    for (const section of sections) {
      if (section.head !== undefined) {
        out.push({ top: y, key: `head-${section.key}`, head: section.head, items: [], first: at });
        y += HEAD_HEIGHT;
      }
      for (let i = 0; i < section.items.length; i += columns) {
        const items = section.items.slice(i, i + columns);
        out.push({ top: y, key: `${section.key}-${i}`, items, first: at });
        at += items.length;
        y += itemHeight + gap;
      }
    }
    return { lines: out, total: Math.max(0, y - gap), count: at };
  }, [sections, columns, itemHeight, gap]);

  const shown = measured
    ? lines.filter((l) => l.top + itemHeight > top - OVERSCAN && l.top < top + size.height + OVERSCAN)
    : lines.filter((l) => l.first < UNMEASURED);
  const first = shown[0]?.first ?? 0;
  const last = shown.at(-1);
  const end = last ? Math.min(count, last.first + last.items.length) : 0;

  useEffect(() => {
    onShown?.(first, end);
  }, [first, end, sections, onShown]);

  const revealed =
    measured && reveal !== undefined ? lines.find((l) => l.items.some((i) => itemKey(i) === reveal)) : undefined;
  useLayoutEffect(() => {
    if (box.current && revealed) {
      // (In the middle of the view.)
      box.current.scrollTop = Math.max(0, revealed.top - (size.height - itemHeight) / 2);
      onRevealed?.();
    }
  }, [revealed, size.height, itemHeight, onRevealed]);

  return (
    <div ref={box} className={styles.virtual} onScroll={(e) => setTop(e.currentTarget.scrollTop)}>
      <div style={{ position: "relative", height: total }}>
        {shown.flatMap((line) =>
          line.head !== undefined
            ? [
                <div key={line.key} className={styles.sectionHead} style={{ top: line.top, height: HEAD_HEIGHT }}>
                  {line.head}
                </div>,
              ]
            : line.items.map((item, i) => (
                <div
                  key={itemKey(item)}
                  className={styles.cell}
                  style={{
                    top: line.top,
                    left: measured ? i * (width + gap) : 0,
                    width: measured ? width : "100%",
                    height: itemHeight,
                  }}
                >
                  {render(item)}
                </div>
              )),
        )}
      </div>
    </div>
  );
};
