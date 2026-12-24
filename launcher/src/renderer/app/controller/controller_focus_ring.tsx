import React from "react";

import { boxOf } from "@/lib/controller/spatial_nav";
import { useControllerCursor } from "@/lib/controller/use_controller_cursor";

import styles from "./controller_focus_ring.module.css";

type RingRect = {
  top: number;
  left: number;
  width: number;
  height: number;
  borderRadius: string;
  /** A slider A took hold of (controller_nav.ts). */
  grabbed: boolean;
};

/** How far around the control the ring is. */
const PADDING = 2;
const BEVEL_PADDING = 2;
/** Lists move what has the focus without telling (a player comes online): the ring looks again this often. */
const LOOK_AGAIN_MS = 100;

function isBeveledElement(style: CSSStyleDeclaration): boolean {
  return style.borderImageSource !== "" && style.borderImageSource !== "none";
}

function getRingTarget(focused: HTMLElement): { target: Element; isScope: boolean } {
  const scope = focused.closest<HTMLElement>("[data-focus-scope]");
  if (scope) {
    return { target: scope, isScope: true };
  }
  const el = boxOf(focused);
  const isScope = el !== focused && el.matches('[class*="MuiInputBase-root"]');
  return { target: el, isScope };
}

/** Scrolled out of its list: the ring would stand on what is over or under the list. */
function isScrolledOut(el: Element, rect: DOMRect): boolean {
  for (let up = el.parentElement; up && up !== document.body; up = up.parentElement) {
    if (/auto|scroll/.test(getComputedStyle(up).overflowY)) {
      const list = up.getBoundingClientRect();
      if (rect.bottom <= list.top || rect.top >= list.bottom || rect.right <= list.left || rect.left >= list.right) {
        return true;
      }
    }
  }
  return false;
}

function computeBorderRadius(style: CSSStyleDeclaration, isScope: boolean, pad: number): string {
  if (!isScope && isBeveledElement(style)) {
    return "8px";
  }
  const raw = style.borderTopLeftRadius || "";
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
  return `${Math.round(isScope ? px : px + pad)}px`;
}

function ringAround(): { ring: RingRect | null; target: Element | null } {
  const focused = document.activeElement;
  if (
    !(focused instanceof HTMLElement) ||
    focused === document.body ||
    focused === document.documentElement ||
    (focused.tabIndex < 0 && !focused.getAttribute("role")) ||
    focused.matches('.MuiDrawer-paper, .MuiDialog-paper, [role="dialog"], [role="presentation"]')
  ) {
    return { ring: null, target: null };
  }
  const { target: el, isScope } = getRingTarget(focused);
  const rect = el.getBoundingClientRect();
  const { innerWidth, innerHeight } = window;
  if (
    rect.width <= 0 ||
    rect.height <= 0 ||
    rect.bottom <= 0 ||
    rect.top >= innerHeight ||
    rect.right <= 0 ||
    rect.left >= innerWidth ||
    isScrolledOut(el, rect)
  ) {
    return { ring: null, target: el };
  }
  const style = getComputedStyle(el);
  // Scoped inputs match their container flush; beveled 9-slice buttons keep a crisp 2px halo.
  const pad = isScope ? 0 : isBeveledElement(style) ? BEVEL_PADDING : PADDING;
  return {
    ring: {
      top: Math.round(rect.top - pad),
      left: Math.round(rect.left - pad),
      width: Math.round(rect.width + pad * 2),
      height: Math.round(rect.height + pad * 2),
      borderRadius: computeBorderRadius(style, isScope, pad),
      grabbed: focused.hasAttribute("data-controller-grabbed") || el.hasAttribute("data-controller-grabbed"),
    },
    target: el,
  };
}

const same = (a: RingRect | null, b: RingRect | null) =>
  a === b ||
  (a !== null &&
    b !== null &&
    a.top === b.top &&
    a.left === b.left &&
    a.width === b.width &&
    a.height === b.height &&
    a.borderRadius === b.borderRadius &&
    a.grabbed === b.grabbed);

/** After a scroll the ring stays on its control, without its glide, for this long. */
const SCROLL_MS = 90;

/** The ring around what a controller's next press is for; gone once the mouse or the keyboard is used. */
export const ControllerFocusRing = () => {
  const visible = useControllerCursor((s) => s.visible);
  const hide = useControllerCursor((s) => s.hide);
  const [ring, setRing] = React.useState<RingRect | null>(null);
  const [scrolling, setScrolling] = React.useState(false);

  React.useEffect(() => {
    document.documentElement.toggleAttribute("data-controller-cursor", visible);
    return () => {
      document.documentElement.removeAttribute("data-controller-cursor");
    };
  }, [visible]);

  React.useEffect(() => {
    if (!visible) {
      setRing(null);
      return;
    }
    let frame = 0;
    let observed: Element | null = null;
    const observer = typeof ResizeObserver !== "undefined" ? new ResizeObserver(() => look()) : null;
    const look = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => {
        const next = ringAround();
        setRing((before) => (same(before, next.ring) ? before : next.ring));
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
    // (Not the presses controller_nav.ts makes itself.)
    const byHand = (event: Event) => {
      if (event.isTrusted) {
        hide();
      }
    };
    let scrolled = 0;
    const onScroll = () => {
      setScrolling(true);
      window.clearTimeout(scrolled);
      scrolled = window.setTimeout(() => setScrolling(false), SCROLL_MS);
      look();
    };
    look();
    // Follow scroll-into-view animations right after focus changes.
    const settle = window.setTimeout(look, 140);
    const timer = window.setInterval(look, LOOK_AGAIN_MS);
    document.addEventListener("focusin", look, true);
    document.addEventListener("focusout", look, true);
    document.addEventListener("transitionend", look, true);
    window.addEventListener("scroll", onScroll, true);
    window.addEventListener("resize", look);
    window.addEventListener("pointerdown", byHand, true);
    window.addEventListener("wheel", byHand, { capture: true, passive: true });
    window.addEventListener("keydown", byHand, true);
    return () => {
      cancelAnimationFrame(frame);
      window.clearTimeout(settle);
      window.clearInterval(timer);
      window.clearTimeout(scrolled);
      setScrolling(false);
      document.removeEventListener("focusin", look, true);
      document.removeEventListener("focusout", look, true);
      document.removeEventListener("transitionend", look, true);
      window.removeEventListener("scroll", onScroll, true);
      window.removeEventListener("resize", look);
      window.removeEventListener("pointerdown", byHand, true);
      window.removeEventListener("wheel", byHand, true);
      window.removeEventListener("keydown", byHand, true);
      observer?.disconnect();
    };
  }, [visible, hide]);

  if (ring === null) {
    return null;
  }
  const { grabbed, ...place } = ring;
  return (
    <div
      className={styles.ring}
      aria-hidden="true"
      data-testid="controller-focus-ring"
      data-scrolling={scrolling ? "" : undefined}
      data-grabbed={grabbed ? "" : undefined}
      style={place}
    />
  );
};
