import type React from "react";
import { useLayoutEffect, useRef } from "react";

import { animationsOff } from "@/lib/motion/animations_off";

const reducedMotion = () =>
  typeof window.matchMedia === "function" && window.matchMedia("(prefers-reduced-motion: reduce)").matches;

/**
 * A side column (the sidebar, the players rail) slides between its folded and open widths instead of jumping. Only the
 * fold itself moves: dragging the edge, a window that gets smaller and the column at rest are as without it. While it
 * opens, what is in it has its full width from the start (`data-opening`, `--open-content` in the column's CSS), so
 * nothing wraps or is measured at a width it only has for a moment.
 */
export const useFoldMotion = (
  ref: React.RefObject<HTMLElement>,
  folded: boolean,
  widths: { open: number; folded: number },
) => {
  const before = useRef(folded);
  const running = useRef<{ animation: Animation; from: number; to: number } | null>(null);

  // (On every render: only a changed `folded` does something, with the widths of now.)
  useLayoutEffect(() => {
    if (before.current === folded) {
      return;
    }
    before.current = folded;
    let from = folded ? widths.open : widths.folded;
    const to = folded ? widths.folded : widths.open;
    const last = running.current;
    if (last) {
      // Turned round on its way: on from the width it has.
      from = last.from + (last.to - last.from) * (last.animation.effect?.getComputedTiming().progress ?? 1);
      last.animation.cancel();
      running.current = null;
    }
    const column = ref.current;
    if (!column || typeof column.animate !== "function" || animationsOff() || reducedMotion()) {
      return;
    }
    if (!folded) {
      const { paddingLeft, paddingRight } = getComputedStyle(column);
      const content = column.clientWidth - parseFloat(paddingLeft) - parseFloat(paddingRight);
      column.style.setProperty("--open-content", `${content}px`);
      column.setAttribute("data-opening", "");
    }
    // To the width it has at rest, whatever a drag makes of that meanwhile (no end keyframe).
    const animation = column.animate([{ width: `${from}px`, offset: 0 }], {
      duration: 200,
      easing: "cubic-bezier(0.2, 0, 0, 1)",
    });
    const moving = { animation, from, to };
    running.current = moving;
    const end = () => {
      column.removeAttribute("data-opening");
      column.style.removeProperty("--open-content");
      if (running.current === moving) {
        running.current = null;
      }
    };
    animation.onfinish = end;
    animation.oncancel = end;
  });
};
