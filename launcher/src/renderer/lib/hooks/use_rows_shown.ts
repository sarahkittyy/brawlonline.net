import { useEffect, useState } from "react";

/** How many rows a list shows at first, and adds each time it is scrolled near its end. */
export const ROWS_STEP = 40;

/** The nearest box around `el` that scrolls up and down, or null when the window does. */
export function scrollParent(el: HTMLElement): HTMLElement | null {
  for (let p = el.parentElement; p; p = p.parentElement) {
    const overflow = getComputedStyle(p).overflowY;
    if (overflow === "auto" || overflow === "scroll") {
      return p;
    }
  }
  return null;
}

/**
 * How many of a list's `total` rows to show: `step`, and `step` more each time the marker after the last shown row
 * comes within a screen of the list's scrolled view (`marker`, to be rendered after the rows while some are left out).
 * A long list then draws only what has been scrolled near, as an infinite scroll loads its pages: the online list
 * (up to 5000 players) drew every player on every page, and each social update took ~180 ms with them all drawn
 * against ~6 with the first 40. Scrolled back to the very top, or when `reset` changes (another search or tab), the
 * list draws one step again.
 */
export function useRowsShown(
  total: number,
  { step = ROWS_STEP, reset }: { step?: number; reset?: unknown } = {},
): { shown: number; marker: (el: HTMLElement | null) => void } {
  const [shown, setShown] = useState(step);
  const [el, marker] = useState<HTMLElement | null>(null);
  // The box the list scrolls in, kept once the marker found it (the marker goes once every row is drawn).
  const [scroller, setScroller] = useState<HTMLElement | null>(null);
  const [lastReset, setLastReset] = useState(reset);
  if (reset !== lastReset) {
    setLastReset(reset);
    setShown(step);
  }
  useEffect(() => {
    // (Once every row is drawn, the marker has left the page before the ref lets go of it.)
    if (!el?.isConnected || typeof IntersectionObserver === "undefined") {
      return;
    }
    const root = scrollParent(el);
    setScroller(root);
    // The list scrolls inside its own box: the margin has to be the scroller's (on the window it would be clipped away).
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) {
          setShown((n) => n + step);
        }
      },
      { root, rootMargin: "100% 0px" },
    );
    observer.observe(el);
    return () => observer.disconnect();
    // Observed again after each step (a new observer reports at once): still in view, the next step comes.
  }, [el, shown, step]);
  // At the very top only: there the rows left out are all below the view (and a scroll event comes only as the view
  // gets there, so the marker's next step, when a step doesn't fill the view, can't make this go round).
  useEffect(() => {
    if (!scroller) {
      return;
    }
    const onScroll = () => {
      if (scroller.scrollTop <= 0) {
        setShown(step);
      }
    };
    scroller.addEventListener("scroll", onScroll, { passive: true });
    return () => scroller.removeEventListener("scroll", onScroll);
  }, [scroller, step]);
  // Without IntersectionObserver (tests) every row shows.
  return { shown: typeof IntersectionObserver === "undefined" ? total : Math.min(shown, total), marker };
}
