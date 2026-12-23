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
const PADDING = 3;
/** Lists move what has the focus without telling (a player comes online): the ring looks again this often. */
const LOOK_AGAIN_MS = 100;

/** Scrolled out of its list: the ring would stand on what is over or under the list. */
function isScrolledOut(el: Element, rect: DOMRect): boolean {
  for (let up = el.parentElement; up && up !== document.body; up = up.parentElement) {
    if (/auto|scroll/.test(getComputedStyle(up).overflowY)) {
      const list = up.getBoundingClientRect();
      if (rect.bottom <= list.top || rect.top >= list.bottom) {
        return true;
      }
    }
  }
  return false;
}

function ringAround(): RingRect | null {
  const focused = document.activeElement;
  if (
    !(focused instanceof HTMLElement) ||
    focused === document.body ||
    (focused.tabIndex < 0 && !focused.getAttribute("role"))
  ) {
    return null;
  }
  const el = boxOf(focused);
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
    return null;
  }
  const style = getComputedStyle(el);
  // Brawl's buttons are frames drawn as a border image: the ring goes right on their edge.
  const framed = style.borderImageSource !== "" && style.borderImageSource !== "none";
  const pad = framed ? 0 : PADDING;
  const radius = style.borderTopLeftRadius;
  return {
    top: Math.round(rect.top - pad),
    left: Math.round(rect.left - pad),
    width: Math.round(rect.width + pad * 2),
    height: Math.round(rect.height + pad * 2),
    borderRadius: framed ? "4px" : radius.endsWith("%") ? radius : `${Math.round((parseFloat(radius) || 5) + pad)}px`,
    grabbed: el.hasAttribute("data-controller-grabbed"),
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
    if (!visible) {
      setRing(null);
      return;
    }
    let frame = 0;
    const look = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => {
        const now = ringAround();
        setRing((before) => (same(before, now) ? before : now));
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
    const timer = window.setInterval(look, LOOK_AGAIN_MS);
    document.addEventListener("focusin", look, true);
    window.addEventListener("scroll", onScroll, true);
    window.addEventListener("resize", look);
    window.addEventListener("pointerdown", byHand, true);
    window.addEventListener("wheel", byHand, { capture: true, passive: true });
    window.addEventListener("keydown", byHand, true);
    return () => {
      cancelAnimationFrame(frame);
      window.clearInterval(timer);
      window.clearTimeout(scrolled);
      setScrolling(false);
      document.removeEventListener("focusin", look, true);
      window.removeEventListener("scroll", onScroll, true);
      window.removeEventListener("resize", look);
      window.removeEventListener("pointerdown", byHand, true);
      window.removeEventListener("wheel", byHand, true);
      window.removeEventListener("keydown", byHand, true);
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
