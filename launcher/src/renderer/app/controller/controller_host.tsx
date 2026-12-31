import React from "react";

import { act, move, scroll } from "@/lib/controller/controller_nav";
import type { Held, PadKind } from "@/lib/controller/controller_pads";
import { browserPads, isHeld, padKind, PadPresses, readAdapter, readPad } from "@/lib/controller/controller_pads";
import { TrackpadSwipe } from "@/lib/controller/trackpad_swipe";
import { useControllerCursor } from "@/lib/controller/use_controller_cursor";
import { NO_CONTROLLERS, useControllerMode } from "@/lib/controller/use_controller_mode";
import { useSettingsModal } from "@/lib/hooks/use_settings_modal";

import { ControllerFocusRing } from "./controller_focus_ring";

/** How often the browser's controllers are read: it tells of no press by itself. */
const READ_MS = 16;

/** Controller mode, while it is on (the sidebar's button): nothing of it runs otherwise. */
export const ControllerHost = () => {
  const on = useControllerMode((s) => s.on);
  return on ? <Controllers /> : null;
};

const Controllers = () => {
  const { open } = useSettingsModal();
  const openSettings = React.useRef(open);
  openSettings.current = open;

  React.useEffect(() => {
    const cursor = useControllerCursor.getState();
    const presses = new PadPresses({
      move: (dir) => {
        cursor.show();
        move(dir);
      },
      scroll,
      act: (action) => {
        cursor.show();
        act(action, () => openSettings.current());
      },
    });
    let timer: number | undefined;
    let pads = 0;
    let ended = false;

    const setPad = (pad: PadKind | null) => {
      if (useControllerMode.getState().pad !== pad) {
        useControllerMode.setState({ pad });
      }
    };

    /** Reads every controller once, and again soon while there is something to follow. */
    const read = () => {
      window.clearTimeout(timer);
      timer = undefined;
      const { state } = useControllerMode.getState();
      if (ended || state.gameOpen || !document.hasFocus()) {
        // (A game opened or closed, or the window's focus, comes here again.)
        presses.ignoreHeld();
        return;
      }
      let held: Held = readAdapter(state.buttons);
      if (isHeld(held)) {
        setPad(pads > 0 ? "gamecube" : null);
      } else if (pads > 0) {
        for (const pad of browserPads()) {
          const now = readPad(pad);
          if (isHeld(now)) {
            held = now;
            setPad(padKind(pad.id));
            break;
          }
        }
      }
      // (First, so that an error in what a press does ends that press alone.)
      if (pads > 0 || isHeld(held)) {
        timer = window.setTimeout(read, READ_MS);
      }
      presses.update(held, performance.now());
    };

    const count = () => {
      const all = browserPads();
      pads = all.length;
      const { pad } = useControllerMode.getState();
      if (pads === 0) {
        setPad(null);
      } else if (pad === null || (pad !== "gamecube" && !all.some((p) => padKind(p.id) === pad))) {
        setPad(padKind(all[0].id));
      }
      read();
    };

    const { common } = window.launcher;
    const onState = (state: typeof NO_CONTROLLERS) => {
      if (!ended) {
        useControllerMode.setState({ state });
        read();
      }
    };
    const stopListening = common.onControllerState(onState);
    void common.setControllerMode(true).then(onState);
    const swipe = new TrackpadSwipe((step) => act(step > 0 ? "nextPage" : "prevPage", () => openSettings.current()));
    window.addEventListener("wheel", swipe.onWheel, { passive: true });
    window.addEventListener("gamepadconnected", count);
    window.addEventListener("gamepaddisconnected", count);
    window.addEventListener("focus", read);
    window.addEventListener("blur", read);
    count();
    return () => {
      ended = true;
      window.clearTimeout(timer);
      window.removeEventListener("wheel", swipe.onWheel);
      window.removeEventListener("gamepadconnected", count);
      window.removeEventListener("gamepaddisconnected", count);
      window.removeEventListener("focus", read);
      window.removeEventListener("blur", read);
      stopListening();
      void common.setControllerMode(false);
      useControllerMode.setState({ state: NO_CONTROLLERS, pad: null });
      cursor.hide();
    };
  }, []);

  return <ControllerFocusRing />;
};
