import React from "react";

import { animationsOff } from "./animations_off";

/*
 * Motion for a live list (docs/design/depth-and-motion.md §3 Motion 5-6): give its element this ref and
 * - the first rows it shows rise in one after another (the first eight, 30 ms apart);
 * - a row added later drops into place while the rows under it slide down to make room;
 * - a row taken out fades where it was while the rows under it slide up;
 * - a row that changes place slides to its new one.
 * Nothing replays when the list is re-rendered with the same rows. It reads the DOM only (MutationObserver plus each
 * row's offset in the list), so any keyed list works unchanged. With reduced motion, rows only fade; with Disable
 * Animations (animations_off.ts), and where the engine has no Web Animations (tests), nothing happens.
 */

const STAGGER_MS = 30;
const STAGGER_MAX = 8;
const ENTER_MS = 320;
const MOVE_MS = 240;
const EXIT_MS = 180;
const NEW_GLOW_MS = 1600;
const EASE_ENTER = "cubic-bezier(0.22, 0.61, 0.36, 1)";
const EASE_STANDARD = "cubic-bezier(0.2, 0, 0, 1)";
const EASE_EXIT = "cubic-bezier(0.3, 0, 0.8, 0.15)";

type Box = { top: number; left: number; width: number; height: number };

const reducedMotion = () =>
  typeof window.matchMedia === "function" && window.matchMedia("(prefers-reduced-motion: reduce)").matches;

const boxOf = (el: HTMLElement): Box => ({
  top: el.offsetTop,
  left: el.offsetLeft,
  width: el.offsetWidth,
  height: el.offsetHeight,
});

const isRow = (n: Node): n is HTMLElement => n instanceof HTMLElement && !n.hasAttribute("data-list-ghost");

export function attachListMotion(list: HTMLElement): () => void {
  if (typeof list.animate !== "function") {
    return () => undefined;
  }
  if (getComputedStyle(list).position === "static") {
    list.style.position = "relative";
  }
  let boxes = new Map<HTMLElement, Box>();
  let shown = false;
  const measure = () => {
    const next = new Map<HTMLElement, Box>();
    for (const child of Array.from(list.children)) {
      if (isRow(child)) {
        next.set(child, boxOf(child));
      }
    }
    boxes = next;
  };

  const firstShow = () => {
    const rows = Array.from(list.children).filter(isRow);
    if (rows.length === 0) {
      return;
    }
    shown = true;
    if (animationsOff()) {
      return;
    }
    const still = reducedMotion();
    rows.forEach((row, i) => {
      row.animate(
        [
          { opacity: 0, transform: still ? "none" : "translateY(10px)" },
          { opacity: 1, transform: "none" },
        ],
        { duration: ENTER_MS, easing: EASE_ENTER, delay: Math.min(i, STAGGER_MAX) * STAGGER_MS, fill: "backwards" },
      );
    });
  };

  const onChange = (records: MutationRecord[]) => {
    if (!shown) {
      firstShow();
      measure();
      return;
    }
    if (animationsOff()) {
      measure();
      return;
    }
    const still = reducedMotion();
    const added = new Set<HTMLElement>();
    for (const record of records) {
      record.addedNodes.forEach((n) => isRow(n) && added.add(n));
      record.removedNodes.forEach((n) => {
        if (!isRow(n) || added.has(n)) {
          return;
        }
        const was = boxes.get(n);
        if (!was || n.isConnected) {
          return;
        }
        // The row that left, put back over its old place while it fades (outside React's rows: never re-measured).
        const ghost = n.cloneNode(true) as HTMLElement;
        ghost.setAttribute("data-list-ghost", "");
        ghost.setAttribute("aria-hidden", "true");
        Object.assign(ghost.style, {
          position: "absolute",
          top: `${was.top}px`,
          left: `${was.left}px`,
          width: `${was.width}px`,
          height: `${was.height}px`,
          margin: "0",
          pointerEvents: "none",
          boxSizing: "border-box",
        });
        list.appendChild(ghost);
        const out = ghost.animate(
          [
            { opacity: 1, transform: "none" },
            { opacity: 0, transform: still ? "none" : "scale(0.97)" },
          ],
          { duration: EXIT_MS, easing: EASE_EXIT, fill: "forwards" },
        );
        out.onfinish = () => ghost.remove();
      });
    }
    for (const child of Array.from(list.children)) {
      if (!isRow(child)) {
        continue;
      }
      if (added.has(child) || !boxes.has(child)) {
        child.animate(
          [
            { opacity: 0, transform: still ? "none" : "translateY(-8px) scale(0.98)" },
            { opacity: 1, transform: "none" },
          ],
          { duration: ENTER_MS, easing: EASE_ENTER, delay: still ? 0 : 60, fill: "backwards" },
        );
        // A new row glows in the theme's colour for a moment, so it is seen arriving.
        child.animate(
          [
            { backgroundColor: "color-mix(in oklab, var(--accent-primary) 22%, transparent)", borderRadius: "8px" },
            { backgroundColor: "transparent", borderRadius: "8px" },
          ],
          { duration: NEW_GLOW_MS, easing: "ease-out" },
        );
        continue;
      }
      const was = boxes.get(child)!;
      const now = boxOf(child);
      const dy = was.top - now.top;
      const dx = was.left - now.left;
      if (!still && (Math.abs(dy) > 1 || Math.abs(dx) > 1)) {
        child.animate([{ transform: `translate(${dx}px, ${dy}px)` }, { transform: "none" }], {
          duration: MOVE_MS,
          easing: EASE_STANDARD,
        });
      }
    }
    measure();
  };

  const mutations = new MutationObserver(onChange);
  mutations.observe(list, { childList: true });
  // Rows that change size without being added or removed (text, a wrap) move the ones under them: keep the places
  // current so the next change starts from where they are.
  const sizes = typeof ResizeObserver === "function" ? new ResizeObserver(() => measure()) : null;
  sizes?.observe(list);
  if (list.children.length > 0) {
    firstShow();
  }
  measure();
  return () => {
    mutations.disconnect();
    sizes?.disconnect();
  };
}

/** A ref for a list element: see attachListMotion. */
export function useListMotion<T extends HTMLElement>(): React.RefCallback<T> {
  const detach = React.useRef<(() => void) | null>(null);
  return React.useCallback((el: T | null) => {
    detach.current?.();
    detach.current = el ? attachListMotion(el) : null;
  }, []);
}
