import React from "react";

/** Where a row of the list was on the screen: its game and its top edge (px from the window's top). */
export type RowAt = { id: string; top: number };

/**
 * By how much the rows that were in view moved: the move most of them share (a row that moved alone, a set's next
 * game going to the top of the newest-first list or a game whose players' rating moved it, is not the list moving),
 * the topmost row's on a tie; 0 when none of them is left.
 */
export function listShift(before: readonly RowAt[], after: ReadonlyMap<string, number>): number {
  const counts = new Map<number, number>();
  let best = 0;
  let bestCount = 0;
  for (const row of before) {
    const top = after.get(row.id);
    if (top === undefined) {
      continue;
    }
    const shift = Math.round((top - row.top) * 100) / 100;
    const count = (counts.get(shift) ?? 0) + 1;
    counts.set(shift, count);
    if (count > bestCount) {
      best = shift;
      bestCount = count;
    }
  }
  return best;
}

type Props = {
  /** The list (its rows are its `li`s with a data-game-id). */
  listRef: React.RefObject<HTMLElement | null>;
  /** The bar stuck at the scrolled view's top, whose bottom is the view's top for the rows. */
  barRef: React.RefObject<HTMLElement | null>;
  /** The list's sort, search and game filter: when it changes, the list is another list and nothing is kept. */
  listKey: string;
};

type Snapshot = { scroller: HTMLElement; rows: RowAt[] } | null;

/**
 * Keeps the rows in view where they are while the page is scrolled down (bug report #733: looking down the list for a
 * game to watch, every game that started above pushed the list down a row). The live games feed changes the list
 * every 2 s: a new game comes in above, a set's next game goes to the top of the newest-first list, a new featured
 * game puts the last one back in the list. Chromium's own scroll anchoring missed most of these (React moves the rows
 * that come before a row it moves up, and a moved row is no anchor), so the page's scroller has it off (.page,
 * overflow-anchor: none) and this measures the rows in view before React's change and scrolls by as much as they
 * moved after it. At the page's top nothing is kept: a new game shows at the top there. It draws nothing: put beside
 * the list in the same component, it updates in the same commit, and React takes every snapshot before it changes
 * the page.
 */
export class KeepRowsInView extends React.Component<Props> {
  getSnapshotBeforeUpdate(prev: Props): Snapshot {
    const list = this.props.listRef.current;
    if (!list || prev.listKey !== this.props.listKey) {
      return null;
    }
    const scroller = scrollParent(list);
    if (!scroller || scroller.scrollTop <= 0) {
      return null;
    }
    const box = scroller.getBoundingClientRect();
    const viewTop = this.props.barRef.current?.getBoundingClientRect().bottom ?? box.top;
    const rows: RowAt[] = [];
    for (const li of rowsOf(list)) {
      const rect = li.getBoundingClientRect();
      if (rect.top >= box.bottom) {
        break;
      }
      if (rect.bottom > viewTop) {
        rows.push({ id: li.dataset.gameId!, top: rect.top });
      }
    }
    return rows.length > 0 ? { scroller, rows } : null;
  }

  componentDidUpdate(_prev: Props, _state: unknown, snapshot: Snapshot) {
    const list = this.props.listRef.current;
    if (!snapshot || !list) {
      return;
    }
    const wanted = new Set(snapshot.rows.map((r) => r.id));
    const after = new Map<string, number>();
    for (const li of rowsOf(list)) {
      if (wanted.has(li.dataset.gameId!)) {
        after.set(li.dataset.gameId!, li.getBoundingClientRect().top);
      }
    }
    const shift = listShift(snapshot.rows, after);
    if (shift !== 0) {
      snapshot.scroller.scrollTop += shift;
    }
  }

  render() {
    return null;
  }
}

function rowsOf(list: HTMLElement): HTMLElement[] {
  return Array.from(list.children).filter((el): el is HTMLElement => el instanceof HTMLElement && !!el.dataset.gameId);
}

/** The nearest ancestor that scrolls up and down; null for the window. */
export function scrollParent(el: HTMLElement): HTMLElement | null {
  for (let p = el.parentElement; p; p = p.parentElement) {
    const overflow = getComputedStyle(p).overflowY;
    if (overflow === "auto" || overflow === "scroll") {
      return p;
    }
  }
  return null;
}
