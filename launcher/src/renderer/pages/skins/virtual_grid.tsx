import type { ReactNode } from "react";
import { useEffect, useLayoutEffect, useRef, useState } from "react";

import styles from "./skins_page.module.css";

/** Rows drawn beyond the visible ones, above and below. */
const OVERSCAN = 2;
/** Without a measured size (a test's DOM): this many items are drawn. */
const UNMEASURED = 24;

type Props<T> = {
  items: T[];
  /** An item's size: tiles a fixed width, a list's rows the whole width (`width` 0). */
  width: number;
  height: number;
  gap: number;
  itemKey: (item: T) => string | number;
  render: (item: T) => ReactNode;
  /** The items drawn now (first, end), as they change: what the page loads pictures for. */
  onShown?: (first: number, end: number) => void;
};

/**
 * Only the items in view (and a little around) are in the DOM: a library or a list of hundreds of skins scrolls as
 * one of a dozen.
 */
export const VirtualGrid = <T,>({ items, width, height, gap, itemKey, render, onShown }: Props<T>) => {
  const box = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ width: 0, height: 0 });
  const [top, setTop] = useState(0);

  useLayoutEffect(() => {
    const el = box.current;
    if (!el) {
      return;
    }
    const measure = () => setSize({ width: el.clientWidth, height: el.clientHeight });
    measure();
    const observer = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(measure);
    observer?.observe(el);
    return () => observer?.disconnect();
  }, []);

  const measured = size.width > 0 && size.height > 0;
  const columns = width > 0 && measured ? Math.max(1, Math.floor((size.width + gap) / (width + gap))) : 1;
  const rowHeight = height + gap;
  const rows = Math.ceil(items.length / columns);
  const firstRow = measured ? Math.max(0, Math.floor(top / rowHeight) - OVERSCAN) : 0;
  const endRow = measured ? Math.min(rows, Math.ceil((top + size.height) / rowHeight) + OVERSCAN) : rows;
  const first = firstRow * columns;
  const end = measured ? Math.min(items.length, endRow * columns) : Math.min(items.length, UNMEASURED);

  useEffect(() => {
    onShown?.(first, end);
  }, [first, end, items, onShown]);

  return (
    <div ref={box} className={styles.virtual} onScroll={(e) => setTop(e.currentTarget.scrollTop)}>
      <div style={{ position: "relative", height: Math.max(0, rows * rowHeight - gap) }}>
        {items.slice(first, end).map((item, i) => {
          const at = first + i;
          return (
            <div
              key={itemKey(item)}
              style={{
                position: "absolute",
                top: Math.floor(at / columns) * rowHeight,
                left: width > 0 ? (at % columns) * (width + gap) : 0,
                width: width > 0 ? width : "100%",
                height,
              }}
            >
              {render(item)}
            </div>
          );
        })}
      </div>
    </div>
  );
};
