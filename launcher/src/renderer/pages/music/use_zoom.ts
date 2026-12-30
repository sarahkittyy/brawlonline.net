import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";

/** The least of a song that is shown, in seconds. */
const CLOSEST = 1;

/** The part of a song that is shown: `from` (0-1 of the song) and a `zoom`th of it. */
type View = { zoom: number; from: number };

/**
 * Zooms in on a song of `seconds`: `frame` is as wide as the page has room for and scrolls, and its only child is the
 * whole song, `zoom` times as wide. Ctrl and the wheel (or a pinch on a touchpad) zoom in on where the mouse is.
 */
export const useZoom = (seconds: number) => {
  const frame = useRef<HTMLDivElement>(null);
  const most = Math.max(1, seconds / CLOSEST);
  const [view, setView] = useState<View>({ zoom: 1, from: 0 });
  const now = useRef(view);
  now.current = view;

  /** `at` (0-1 of the song) stays where it is on the screen. */
  const zoomBy = useCallback(
    (by: number, at: number) =>
      setView((v) => {
        const zoom = Math.min(most, Math.max(1, v.zoom * by));
        const from = at - ((at - v.from) * v.zoom) / zoom;
        return { zoom, from: Math.min(1 - 1 / zoom, Math.max(0, from)) };
      }),
    [most],
  );

  const place = () => {
    const el = frame.current;
    if (el) {
      el.scrollLeft = now.current.from * el.scrollWidth;
    }
  };
  // (Not after a scroll, which has it in its place.)
  useLayoutEffect(place, [view.zoom]);

  useEffect(() => {
    const el = frame.current!;
    const wheel = (e: WheelEvent) => {
      if (e.ctrlKey || e.metaKey) {
        e.preventDefault();
        const r = el.firstElementChild!.getBoundingClientRect();
        zoomBy(Math.exp(-e.deltaY * 0.004), Math.min(1, Math.max(0, (e.clientX - r.left) / r.width)));
      }
    };
    const scroll = () => {
      const from = el.scrollLeft / el.scrollWidth;
      setView((v) => (v.zoom === 1 || v.from === from ? v : { ...v, from }));
    };
    // (React's own wheel listener can't keep the page from scrolling.)
    el.addEventListener("wheel", wheel, { passive: false });
    el.addEventListener("scroll", scroll);
    const resized = typeof ResizeObserver === "function" ? new ResizeObserver(place) : null;
    resized?.observe(el);
    return () => {
      el.removeEventListener("wheel", wheel);
      el.removeEventListener("scroll", scroll);
      resized?.disconnect();
    };
  }, [zoomBy]);

  return { frame, ...view, most, zoomBy };
};
