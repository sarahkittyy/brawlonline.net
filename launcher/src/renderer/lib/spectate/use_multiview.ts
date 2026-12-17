import type { LiveGameEntry, MultiviewState } from "@spectate/types";
import type React from "react";
import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from "react";

/** How far the pointer moves with the button held before a row's press is a drag (CSS pixels). */
const DRAG_AFTER_PX = 6;

/** Multiview's window (docs/design/multiview.md): whether it is open. */
export const useMultiviewState = (): MultiviewState => {
  const [state, setState] = useState<MultiviewState>({ open: false });
  useEffect(() => {
    let alive = true;
    void window.launcher.spectate.getMultiviewState().then((s) => alive && setState(s));
    const off = window.launcher.spectate.onMultiviewStateChange((s) => setState(s));
    return () => {
      alive = false;
      off();
    };
  }, []);
  return state;
};

/**
 * A Spectate row's drag onto Multiview: the row's `onPointerDown`, and its click's check. The drag is the pointer
 * (held by the row while it lasts, also outside the launcher's window), not the system's drag and drop: the app
 * reads which of Multiview's cells is under it as it ends.
 */
export type MultiviewDrag = {
  onPointerDown: (e: React.PointerEvent<HTMLElement>, game: LiveGameEntry) => void;
  /** True once for the click that ends a drag: the row isn't watched in the playback window then. */
  endedDrag: () => boolean;
};

export const MultiviewDragContext = createContext<MultiviewDrag | null>(null);

export const useMultiviewDragContext = () => useContext(MultiviewDragContext);

/** The drag for the rows, while Multiview is open and the player is logged in (else none). */
export const useMultiviewDrag = (uid: string | undefined, open: boolean): MultiviewDrag | null => {
  const ended = useRef(false);
  const onPointerDown = useCallback(
    (e: React.PointerEvent<HTMLElement>, game: LiveGameEntry) => {
      if (!uid || e.button !== 0 || game.players.some((p) => p.uid === uid)) {
        return;
      }
      const el = e.currentTarget;
      const { pointerId, pointerType, clientX, clientY } = e;
      let dragging = false;
      // The browser's own drag of what was pressed (a row's stage, a character's icon, a flag: pictures drag by
      // default; selected text) takes the pointer from the page as it starts (pointercancel), before this one's
      // DRAG_AFTER_PX: the row was never dragged. None while the button is held.
      const noNativeDrag = (ev: DragEvent) => ev.preventDefault();
      const done = () => {
        window.removeEventListener("pointermove", move, true);
        window.removeEventListener("pointerup", up, true);
        window.removeEventListener("pointercancel", up, true);
        window.removeEventListener("dragstart", noNativeDrag, true);
        el.removeEventListener("lostpointercapture", up);
        if (dragging) {
          document.body.style.cursor = "";
          document.body.style.userSelect = "";
        }
      };
      const move = (ev: PointerEvent) => {
        if (dragging || ev.pointerId !== pointerId) {
          return;
        }
        if (Math.hypot(ev.clientX - clientX, ev.clientY - clientY) < DRAG_AFTER_PX) {
          return;
        }
        dragging = true;
        // Held by the row from here on: its moves and its release come here wherever the pointer goes. (Not from the
        // press: a click on a player's name in the row is still that name's.)
        try {
          el.setPointerCapture(pointerId);
        } catch {
          // (released already: its up ends the drag as it would)
        }
        el.addEventListener("lostpointercapture", up);
        document.body.style.cursor = "grabbing";
        document.body.style.userSelect = "none";
        window.getSelection()?.removeAllRanges();
        void window.launcher.spectate.multiviewDragStart(uid, game.id, pointerType === "mouse");
      };
      const up = (ev: PointerEvent) => {
        if (ev.pointerId !== pointerId) {
          return;
        }
        const wasDragging = dragging;
        done();
        if (!wasDragging) {
          return;
        }
        ended.current = true;
        // (the click that follows this up, if one does, comes in this task: after it, no click is skipped)
        setTimeout(() => (ended.current = false), 0);
        // Lost before its release (another window took the focus, a game's opening for one): the app drops it as
        // the mouse's button is let go, where it can read it.
        const drop = ev.type === "pointerup";
        void window.launcher.spectate.multiviewDragEnd(drop, !drop);
      };
      window.addEventListener("pointermove", move, true);
      window.addEventListener("pointerup", up, true);
      window.addEventListener("pointercancel", up, true);
      window.addEventListener("dragstart", noNativeDrag, true);
    },
    [uid],
  );
  const endedDrag = useCallback(() => {
    const was = ended.current;
    ended.current = false;
    return was;
  }, []);
  return useMemo(() => (open && uid ? { onPointerDown, endedDrag } : null), [open, uid, onPointerDown, endedDrag]);
};
