import { useEffect, useState } from "react";

import { useControllerFocus } from "@/lib/hooks/use_controller_focus";

import styles from "./controller_focus_ring.module.css";

type RingRect = {
  top: number;
  left: number;
  width: number;
  height: number;
  borderRadius: string;
};

const PADDING = 3;
const BEVEL_PADDING = 0;

function isBeveledElement(el: HTMLElement): boolean {
  const cs = getComputedStyle(el);
  return Boolean(cs.borderImageSource && cs.borderImageSource !== "none");
}

function computeBorderRadius(el: HTMLElement): string {
  if (isBeveledElement(el)) {
    return "4px";
  }
  const cs = getComputedStyle(el);
  const raw = cs.borderTopLeftRadius || "8px";
  if (raw.endsWith("%")) {
    return raw;
  }
  const px = parseFloat(raw);
  if (Number.isNaN(px) || px <= 0) {
    return "8px";
  }
  if (px >= 100) {
    return "999px";
  }
  return `${Math.round(px + PADDING)}px`;
}

function measureActive(): RingRect | null {
  const el = document.activeElement;
  if (!(el instanceof HTMLElement) || el === document.body || el === document.documentElement) {
    return null;
  }
  const rect = el.getBoundingClientRect();
  if (rect.width <= 0 || rect.height <= 0) {
    return null;
  }
  // Hide when scrolled completely outside the viewport so no stray glow sliver remains at screen edges.
  if (rect.bottom <= 0 || rect.top >= window.innerHeight || rect.right <= 0 || rect.left >= window.innerWidth) {
    return null;
  }
  const pad = isBeveledElement(el) ? BEVEL_PADDING : PADDING;
  return {
    top: Math.round(rect.top - pad),
    left: Math.round(rect.left - pad),
    width: Math.round(rect.width + pad * 2),
    height: Math.round(rect.height + pad * 2),
    borderRadius: computeBorderRadius(el),
  };
}

/**
 * Floating fixed selection indicator synchronized to the currently focused element whenever controller
 * navigation is active, so selection stands out consistently across beveled frames, pills, and dialogs.
 */
export const ControllerFocusRing = () => {
  const visible = useControllerFocus((s) => s.visible);
  const revision = useControllerFocus((s) => s.revision);
  const hide = useControllerFocus((s) => s.hide);
  const [rect, setRect] = useState<RingRect | null>(null);

  useEffect(() => {
    document.documentElement.toggleAttribute("data-controller-cursor", visible);
    return () => {
      document.documentElement.removeAttribute("data-controller-cursor");
    };
  }, [visible]);

  useEffect(() => {
    const onPointerDown = (event: PointerEvent) => {
      if (event.pointerType === "mouse") {
        hide();
      }
    };
    window.addEventListener("pointerdown", onPointerDown, true);
    return () => window.removeEventListener("pointerdown", onPointerDown, true);
  }, [hide]);

  useEffect(() => {
    if (!visible) {
      setRect(null);
      return;
    }

    let raf = 0;
    const sync = () => {
      cancelAnimationFrame(raf);
      raf = requestAnimationFrame(() => {
        setRect(measureActive());
      });
    };

    sync();
    // Follow scroll-into-view animations right after focus changes.
    const settle = window.setTimeout(sync, 140);

    document.addEventListener("focusin", sync, true);
    document.addEventListener("focusout", sync, true);
    document.addEventListener("transitionend", sync, true);
    window.addEventListener("scroll", sync, true);
    window.addEventListener("resize", sync);

    const active = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const observer = active && typeof ResizeObserver !== "undefined" ? new ResizeObserver(sync) : null;
    if (active && observer) {
      observer.observe(active);
    }

    return () => {
      cancelAnimationFrame(raf);
      window.clearTimeout(settle);
      document.removeEventListener("focusin", sync, true);
      document.removeEventListener("focusout", sync, true);
      document.removeEventListener("transitionend", sync, true);
      window.removeEventListener("scroll", sync, true);
      window.removeEventListener("resize", sync);
      observer?.disconnect();
    };
  }, [visible, revision]);

  if (!visible || !rect) {
    return null;
  }

  return (
    <div
      className={styles.ring}
      aria-hidden="true"
      data-testid="controller-focus-ring"
      style={{
        top: rect.top,
        left: rect.left,
        width: rect.width,
        height: rect.height,
        borderRadius: rect.borderRadius,
      }}
    />
  );
};
