import { useCallback, useEffect, useRef } from "react";

const MARK = "openOverList";
const marked = () => Boolean((window.history.state as Record<string, unknown> | null)?.[MARK]);

/**
 * Back (a mouse's back button, Alt+Left) closes what is open over a page's list, instead of leaving for the page
 * before it: while it is open, the history has an entry of its own for it, at the same address. The entry keeps the
 * router's state, so to the router it is the same place.
 */
export const useBackCloses = (open: boolean, close: () => void) => {
  const now = useRef({ open, close });
  now.current = { open, close };
  const here = useRef(window.location.href);
  /** Our own step back has yet to arrive. */
  const leaving = useRef(false);

  const sync = useCallback(() => {
    // (Another page's entry is not ours to change: this one may render once more on its way out.)
    if (leaving.current || window.location.href !== here.current) {
      return;
    }
    if (now.current.open && !marked()) {
      window.history.pushState({ ...window.history.state, [MARK]: true }, "");
    } else if (!now.current.open && marked()) {
      // Closed another way, or come back to from another page: its entry goes too.
      leaving.current = true;
      window.history.back();
    }
  }, []);

  useEffect(() => {
    const onPop = () => {
      if (!leaving.current && now.current.open && !marked()) {
        now.current.close();
        return;
      }
      leaving.current = false;
      sync();
    };
    window.addEventListener("popstate", onPop);
    return () => window.removeEventListener("popstate", onPop);
  }, [sync]);

  // (Every render: the sidebar's own link to this page replaces the entry.)
  useEffect(sync);
};
