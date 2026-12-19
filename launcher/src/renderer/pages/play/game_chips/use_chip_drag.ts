import type React from "react";
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";

import { animationsOff } from "@/lib/motion/animations_off";

/** How far the pointer goes, held down on a chip, before it is a drag and not a click. */
const DRAG_START_PX = 5;
/** The chips that make room for the dragged one slide there in this long. */
const SLIDE_MS = 160;

type Drag = { key: string; order: string[] };
type Point = { x: number; y: number };

const chipEls = (row: HTMLElement) => Array.from(row.querySelectorAll<HTMLElement>("[data-chip]"));

/**
 * Where a chip is laid out on the screen, without the transform a slide or the drag gives it. The row must be the
 * chips' offsetParent (positioned), or this is off by wherever that parent is.
 */
function laidOut(row: HTMLElement, el: HTMLElement) {
  const r = row.getBoundingClientRect();
  return { left: r.left + el.offsetLeft, top: r.top + el.offsetTop, width: el.offsetWidth, height: el.offsetHeight };
}

/**
 * Home's chips dragged into the order the player likes (board card 1408): held and moved, a chip follows the pointer
 * inside the row, and over another chip's left half it goes before that chip, over its right half after it; the chips
 * between slide to their new places. Let go, the order is the row's (`onReorder`); Escape puts it back.
 *
 * `keys` is the row's order; the hook's `order` is the order to draw while a chip is dragged (null: `keys`).
 * A drag's own click (on letting go) is not a tick: the chip's click asks `consumeClick` first.
 * `axis` "y": a list (Customize's), where over another item's top half the dragged one goes before it.
 */
export function useChipDrag(
  rowRef: React.RefObject<HTMLDivElement | null>,
  keys: readonly string[],
  onReorder: ((keys: string[]) => void) | undefined,
  onStart: () => void,
  axis: "x" | "y" = "x",
) {
  const [drag, setDrag] = useState<Drag | null>(null);
  /** The pointer, and where on the dragged chip it holds it. */
  const pointer = useRef<{ at: Point; grab: Point } | null>(null);
  /** Each chip's place on the screen before the order changed: where its slide starts. */
  const before = useRef<Map<string, DOMRect> | null>(null);
  const slides = useRef(new Map<string, Animation>());
  const justDragged = useRef(false);
  const keysRef = useRef(keys);
  keysRef.current = keys;
  const stopRef = useRef<(() => void) | null>(null);
  useEffect(() => () => stopRef.current?.(), []);

  /** The dragged chip under the pointer, kept inside the row. */
  const place = useCallback(
    (key: string) => {
      const row = rowRef.current;
      const p = pointer.current;
      const el = row && chipEls(row).find((e) => e.dataset.chip === key);
      if (!row || !p || !el) {
        return;
      }
      const at = laidOut(row, el);
      const r = row.getBoundingClientRect();
      const x = Math.min(Math.max(p.at.x - p.grab.x, r.left), r.left + Math.max(0, row.clientWidth - at.width));
      const y = Math.min(Math.max(p.at.y - p.grab.y, r.top), r.top + Math.max(0, row.clientHeight - at.height));
      el.style.transform = `translate(${x - at.left}px, ${y - at.top}px)`;
    },
    [rowRef],
  );

  useLayoutEffect(() => {
    const row = rowRef.current;
    const from = before.current;
    before.current = null;
    if (row && from) {
      for (const el of chipEls(row)) {
        const key = el.dataset.chip as string;
        const was = from.get(key);
        if (!was || key === drag?.key || typeof el.animate !== "function" || animationsOff()) {
          continue;
        }
        slides.current.get(key)?.cancel();
        const now = laidOut(row, el);
        const dx = was.left - now.left;
        const dy = was.top - now.top;
        if (dx !== 0 || dy !== 0) {
          const slide = el.animate([{ transform: `translate(${dx}px, ${dy}px)` }, { transform: "translate(0, 0)" }], {
            duration: SLIDE_MS,
            easing: "ease-out",
          });
          slides.current.set(key, slide);
        }
      }
    }
    if (drag) {
      place(drag.key);
    }
  }, [drag, keys, rowRef, place]);

  const onPointerDown = (e: React.PointerEvent<HTMLElement>, key: string) => {
    justDragged.current = false;
    if (e.button !== 0 || !onReorder) {
      return;
    }
    stopRef.current?.();
    const id = e.pointerId;
    const start = { x: e.clientX, y: e.clientY };
    const rect = e.currentTarget.getBoundingClientRect();
    const grab = { x: start.x - rect.left, y: start.y - rect.top };
    let order: string[] | null = null;
    const snapshot = (row: HTMLElement) =>
      new Map(chipEls(row).map((el) => [el.dataset.chip as string, el.getBoundingClientRect()]));

    const move = (ev: PointerEvent) => {
      if (ev.pointerId !== id) {
        return;
      }
      if (!order) {
        if (Math.hypot(ev.clientX - start.x, ev.clientY - start.y) < DRAG_START_PX) {
          return;
        }
        order = [...keysRef.current];
        slides.current.get(key)?.cancel();
        onStart();
        setDrag({ key, order });
      }
      ev.preventDefault();
      pointer.current = { at: { x: ev.clientX, y: ev.clientY }, grab };
      const row = rowRef.current;
      if (!row) {
        return;
      }
      const over = chipEls(row).find((el) => {
        if (el.dataset.chip === key) {
          return false;
        }
        const r = laidOut(row, el);
        return (
          ev.clientX >= r.left && ev.clientX < r.left + r.width && ev.clientY >= r.top && ev.clientY < r.top + r.height
        );
      });
      if (over) {
        const r = laidOut(row, over);
        const rest = order.filter((k) => k !== key);
        const past = axis === "y" ? ev.clientY >= r.top + r.height / 2 : ev.clientX >= r.left + r.width / 2;
        const at = rest.indexOf(over.dataset.chip as string) + (past ? 1 : 0);
        const next = [...rest.slice(0, at), key, ...rest.slice(at)];
        if (next.some((k, i) => k !== order?.[i])) {
          before.current = snapshot(row);
          order = next;
          setDrag({ key, order });
          return;
        }
      }
      place(key);
    };

    const finish = (keep: boolean) => {
      stopRef.current?.();
      if (!order) {
        return;
      }
      justDragged.current = true;
      const row = rowRef.current;
      if (row) {
        // The dragged chip slides from under the pointer to its place too.
        before.current = snapshot(row);
        const el = chipEls(row).find((e) => e.dataset.chip === key);
        if (el) {
          el.style.transform = "";
        }
      }
      pointer.current = null;
      if (keep && order.some((k, i) => k !== keysRef.current[i])) {
        onReorder(order);
      }
      setDrag(null);
    };
    const up = (ev: PointerEvent) => ev.pointerId === id && finish(true);
    const cancel = (ev: PointerEvent) => ev.pointerId === id && finish(false);
    const key_ = (ev: KeyboardEvent) => {
      if (ev.key === "Escape") {
        ev.preventDefault();
        finish(false);
      }
    };
    const blur = () => finish(false);
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", cancel);
    window.addEventListener("keydown", key_, true);
    window.addEventListener("blur", blur);
    stopRef.current = () => {
      stopRef.current = null;
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", cancel);
      window.removeEventListener("keydown", key_, true);
      window.removeEventListener("blur", blur);
    };
  };

  /** Whether this click ends a drag (and so is not the chip's click). */
  const consumeClick = () => {
    const was = justDragged.current;
    justDragged.current = false;
    return was;
  };

  return { dragging: drag?.key ?? null, order: drag?.order ?? null, onPointerDown, consumeClick };
}
