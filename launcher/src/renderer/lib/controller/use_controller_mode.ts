import type { ControllerState } from "main/types";
import { create } from "zustand";

import type { PadKind } from "./controller_pads";

/** The player's choice, remembered on this computer. Off until they turn it on (the sidebar's button). */
const STORAGE_KEY = "CONTROLLER_MODE";

const loadOn = (): boolean => {
  try {
    return localStorage.getItem(STORAGE_KEY) === "true";
  } catch {
    return false;
  }
};

export const NO_CONTROLLERS: ControllerState = {
  gameOpen: false,
  adapter: "none",
  controllers: 0,
  buttons: 0,
  stickX: 0,
  stickY: 0,
};

type ControllerMode = {
  on: boolean;
  /** What the app says: a game is open, and the GameCube adapter (app/controller/controller_host.tsx keeps it). */
  state: ControllerState;
  /** The controller the browser reads that was used last (every kind but the GameCube adapter), while one is there. */
  pad: PadKind | null;
  setOn: (on: boolean) => void;
};

/** Controller mode: the launcher's menus moved with a controller. */
export const useControllerMode = create<ControllerMode>((set) => ({
  on: loadOn(),
  state: NO_CONTROLLERS,
  pad: null,
  setOn: (on) => {
    try {
      localStorage.setItem(STORAGE_KEY, String(on));
    } catch {
      // On for this run only.
    }
    set({ on });
  },
}));

/**
 * What the sidebar's button shows: `paused` while a game the launcher started is open, `adapter` or `pad` while a
 * controller is read, `inUse` when another program has the GameCube adapter, `waiting` with none there.
 */
export type ControllerStatus = "off" | "paused" | "adapter" | "pad" | "inUse" | "waiting";

export const controllerStatus = ({
  on,
  state,
  pad,
}: Pick<ControllerMode, "on" | "state" | "pad">): ControllerStatus => {
  if (!on) {
    return "off";
  }
  if (state.gameOpen) {
    return "paused";
  }
  if (state.adapter === "reading") {
    return "adapter";
  }
  if (pad != null) {
    return "pad";
  }
  return state.adapter === "inUse" ? "inUse" : "waiting";
};

/** The buttons to name in the hints: the controller that can move the launcher now, or null. */
export const shownPad = (mode: Pick<ControllerMode, "on" | "state" | "pad">): PadKind | null => {
  const status = controllerStatus(mode);
  if (status === "adapter" && mode.state.controllers > 0) {
    return mode.pad ?? "gamecube";
  }
  return status === "adapter" || status === "pad" ? mode.pad : null;
};
