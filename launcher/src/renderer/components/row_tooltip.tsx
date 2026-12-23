import type { TooltipProps } from "@mui/material/Tooltip";
import Tooltip from "@mui/material/Tooltip";
import { useEffect, useRef, useState } from "react";

/** Marks an element in a row whose own tooltip shows instead of the row's. */
export const OWN_TOOLTIP = { "data-own-tooltip": true };

/**
 * A tooltip for a row of a scrolled list, closed when anything scrolls (Spectate, bug reports #179/#180; Play's public
 * rooms, a board card): the tooltip lives in the body and follows its row, so a wheel over the list carried it over
 * the header and past the window's edge, and the row's mouseleave did not always come (the list scrolled under a
 * still mouse, or a row passed by too fast), leaving it shown over other rows. It also closes when the mouse moves
 * over anything but its row, for a mouseleave that never came (a row moved in the list as it refreshed). Hovering
 * again opens it for the row under the cursor.
 *
 * Not shown while the mouse is on something in the row with a tooltip of its own (OWN_TOOLTIP: a character's icon and
 * its name), which would be under it.
 */
export function RowTooltip(props: Omit<TooltipProps, "open" | "onOpen" | "onClose">) {
  const [open, setOpen] = useState(false);
  const anchor = useRef<HTMLElement>(null);
  useEffect(() => {
    if (!open) {
      return;
    }
    // Scroll events don't bubble: caught on the way down, any scrolled element (the list's or the page's) closes it.
    const close = () => setOpen(false);
    const moved = (e: PointerEvent) => {
      const inner = e.target instanceof Element ? e.target.closest("[data-own-tooltip]") : null;
      if (
        !(e.target instanceof Node) ||
        !anchor.current?.contains(e.target) ||
        (inner && inner !== anchor.current && anchor.current.contains(inner))
      ) {
        setOpen(false);
      }
    };
    window.addEventListener("scroll", close, { capture: true, passive: true });
    document.addEventListener("pointermove", moved, { passive: true });
    return () => {
      window.removeEventListener("scroll", close, { capture: true });
      document.removeEventListener("pointermove", moved);
    };
  }, [open]);
  const onOpen = () => {
    // (After the tooltip's delay: where the mouse is now.)
    if (!anchor.current?.querySelector("[data-own-tooltip]:hover")) {
      setOpen(true);
    }
  };
  return <Tooltip {...props} ref={anchor} open={open} onOpen={onOpen} onClose={() => setOpen(false)} />;
}
