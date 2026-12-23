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

const PADDING = 2;
const BEVEL_PADDING = 2;

function isBeveledElement(el: HTMLElement): boolean {
  const cs = getComputedStyle(el);
  return Boolean(cs.borderImageSource && cs.borderImageSource !== "none");
}

function getRingTarget(el: HTMLElement): { target: HTMLElement; isScope: boolean } {
  const scope = el.closest<HTMLElement>("[data-focus-scope]");
  if (scope) {
    return { target: scope, isScope: true };
  }
  if (el.getAttribute("role") === "combobox") {
    const inputRoot = el.closest<HTMLElement>('[class*="MuiInputBase-root"]');
    if (inputRoot) {
      return { target: inputRoot, isScope: true };
    }
  }
  if (el instanceof HTMLInputElement && (el.type === "checkbox" || el.type === "radio" || el.type === "range")) {
    const muiControl = el.closest<HTMLElement>(
      '[class*="MuiSwitch-root"], [class*="MuiCheckbox-root"], [class*="MuiRadio-root"], [class*="MuiSlider-root"]',
    );
    if (muiControl) {
      return { target: muiControl, isScope: false };
    }
  }
  return { target: el, isScope: false };
}

function isClippedByScroller(el: HTMLElement, rect: DOMRect): boolean {
  for (let p = el.parentElement; p && p !== document.body; p = p.parentElement) {
    const oy = getComputedStyle(p).overflowY;
    if (oy === "auto" || oy === "scroll") {
      const sr = p.getBoundingClientRect();
      if (rect.bottom <= sr.top || rect.top >= sr.bottom || rect.right <= sr.left || rect.left >= sr.right) {
        return true;
      }
    }
  }
  return false;
}

function computeBorderRadius(el: HTMLElement, isScope: boolean): string {
  if (!isScope && isBeveledElement(el)) {
    return "8px";
  }
  const cs = getComputedStyle(el);
  const raw = cs.borderTopLeftRadius || "";
  if (raw.endsWith("%")) {
    return raw;
  }
  const px = parseFloat(raw);
  if (Number.isNaN(px) || px <= 0) {
    return isScope ? "8px" : "10px";
  }
  if (px >= 100) {
    return "999px";
  }
  return `${Math.round(isScope ? px : px + PADDING)}px`;
}

function measureTarget(): { rect: RingRect | null; target: HTMLElement | null } {
  const el = document.activeElement;
  if (
    !(el instanceof HTMLElement) ||
    el === document.body ||
    el === document.documentElement ||
    el.matches('.MuiDrawer-paper, .MuiDialog-paper, [role="dialog"], [role="presentation"]')
  ) {
    return { rect: null, target: null };
  }
  const { target, isScope } = getRingTarget(el);
  const rect = target.getBoundingClientRect();
  if (rect.width <= 0 || rect.height <= 0) {
    return { rect: null, target };
  }
  // Hide when scrolled completely outside the viewport or its scroll container so no stray box remains.
  if (
    rect.bottom <= 0 ||
    rect.top >= window.innerHeight ||
    rect.right <= 0 ||
    rect.left >= window.innerWidth ||
    isClippedByScroller(target, rect)
  ) {
    return { rect: null, target };
  }
  const pad = isScope ? 0 : isBeveledElement(target) ? BEVEL_PADDING : PADDING;
  return {
    rect: {
      top: Math.round(rect.top - pad),
      left: Math.round(rect.left - pad),
      width: Math.round(rect.width + pad * 2),
      height: Math.round(rect.height + pad * 2),
      borderRadius: computeBorderRadius(target, isScope),
    },
    target,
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
  const [instant, setInstant] = useState(false);
  const [editing, setEditing] = useState(false);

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
    let instantTimer = 0;
    let observed: HTMLElement | null = null;
    const observer = typeof ResizeObserver !== "undefined" ? new ResizeObserver(() => sync(false)) : null;
    const sync = (isScroll = false) => {
      if (isScroll) {
        setInstant(true);
        window.clearTimeout(instantTimer);
        instantTimer = window.setTimeout(() => setInstant(false), 90);
      }
      cancelAnimationFrame(raf);
      raf = requestAnimationFrame(() => {
        const next = measureTarget();
        setRect(next.rect);
        const activeEl = document.activeElement instanceof HTMLElement ? document.activeElement : null;
        setEditing(
          Boolean(
            activeEl?.getAttribute("data-slider-editing") === "true" ||
              next.target?.getAttribute("data-slider-editing") === "true" ||
              next.target?.querySelector('[data-slider-editing="true"]'),
          ),
        );
        if (observer && next.target !== observed) {
          if (observed) {
            observer.unobserve(observed);
          }
          observed = next.target;
          if (observed) {
            observer.observe(observed);
          }
        }
      });
    };

    const onScroll = () => sync(true);
    const onFocusOrLayout = () => sync(false);

    sync(false);
    // Follow scroll-into-view animations right after focus changes.
    const settle = window.setTimeout(() => sync(false), 140);

    document.addEventListener("focusin", onFocusOrLayout, true);
    document.addEventListener("focusout", onFocusOrLayout, true);
    document.addEventListener("transitionend", onFocusOrLayout, true);
    document.addEventListener("ppo-slider-edit-change", onFocusOrLayout);
    window.addEventListener("scroll", onScroll, true);
    window.addEventListener("resize", onFocusOrLayout);

    return () => {
      cancelAnimationFrame(raf);
      window.clearTimeout(settle);
      window.clearTimeout(instantTimer);
      document.removeEventListener("focusin", onFocusOrLayout, true);
      document.removeEventListener("focusout", onFocusOrLayout, true);
      document.removeEventListener("transitionend", onFocusOrLayout, true);
      document.removeEventListener("ppo-slider-edit-change", onFocusOrLayout);
      window.removeEventListener("scroll", onScroll, true);
      window.removeEventListener("resize", onFocusOrLayout);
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
      data-instant={instant ? "true" : undefined}
      data-editing={editing ? "true" : undefined}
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
