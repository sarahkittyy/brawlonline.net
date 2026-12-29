import React from "react";

import { useControllerCursor } from "./use_controller_cursor";

/**
 * The control a page opened with a controller starts at: it has the focus once it is there and `ready`, unless
 * something else has it. Nothing happens with the mouse or the keyboard.
 */
export function useControllerStart<T extends HTMLElement>(ready = true): React.RefObject<T> {
  const ref = React.useRef<T>(null);
  React.useEffect(() => {
    const { activeElement } = document;
    if (ready && useControllerCursor.getState().visible && (!activeElement || activeElement === document.body)) {
      ref.current?.focus({ preventScroll: true });
    }
  }, [ready]);
  return ref;
}
