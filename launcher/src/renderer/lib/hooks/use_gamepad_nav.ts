import React from "react";

export type GamepadDirection = "up" | "down" | "left" | "right";
export type GamepadKind = "standard" | "gamecube";

export type GamepadNavState = {
  connected: boolean;
  kind: GamepadKind;
};

type UseGamepadNavOptions = {
  onDirection: (dir: GamepadDirection) => void;
  onConfirm: () => void;
  onBack: () => void;
  onPrevTab: () => void;
  onNextTab: () => void;
};

type NativeGcPort = {
  port: number;
  connected: boolean;
  dir: GamepadDirection | null;
  confirm: boolean;
  back: boolean;
  prevTab: boolean;
  nextTab: boolean;
};

type NativeGcState = {
  connected: boolean;
  ports: NativeGcPort[];
};

const DEADZONE = 0.5;
const INITIAL_REPEAT_MS = 320;
const REPEAT_MS = 120;

// Matches Mayflash (0079:1843/1844/1846), official Nintendo WUP-028 (057e:0337), and generic GC adapters in PC/DInput mode.
const GAMECUBE_ID_RE =
  /gamecube|gc\s*adapter|smash\s*adapter|wup-028|mayflash|0079[:-]1843|0079[:-]1844|0079[:-]1846|057e[:-]0337/i;

const isGamecubePad = (pad: Gamepad): boolean => GAMECUBE_ID_RE.test(pad.id);

const readGamepads = (): Gamepad[] => {
  if (typeof navigator === "undefined" || typeof navigator.getGamepads !== "function") {
    return [];
  }
  return Array.from(navigator.getGamepads()).filter((g): g is Gamepad => g !== null && g.connected);
};

// Shared latest state from the Rust Wii U / Switch GameCube adapter reader (057e:0337).
let latestNativeGc: NativeGcState = { connected: false, ports: [] };
if (typeof window !== "undefined") {
  window.addEventListener("ppo-gamecube-adapter", (event) => {
    const detail = (event as CustomEvent<NativeGcState>).detail;
    if (detail && Array.isArray(detail.ports)) {
      latestNativeGc = detail;
    }
  });
}

/**
 * Reads a DirectInput hat-switch axis (commonly axes[9] on Mayflash GC adapters in PC mode):
 * -1.0 = Up, -0.71 = Up-Right, -0.43 = Right, -0.14 = Down-Right,
 * +0.14 = Down, +0.43 = Down-Left, +0.71 = Left, +1.0 = Up-Left, > 1.2 = Neutral.
 */
const hatDirection = (axis: number | undefined): GamepadDirection | null => {
  if (axis === undefined || Number.isNaN(axis) || axis > 1.2 || axis < -1.2) {
    return null;
  }
  if (axis <= -0.85) {
    return "up";
  }
  if (axis >= -0.58 && axis <= -0.28) {
    return "right";
  }
  if (axis >= -0.02 && axis <= 0.28) {
    return "down";
  }
  if (axis >= 0.56 && axis <= 0.86) {
    return "left";
  }
  return null;
};

type PadSnapshot = {
  dir: GamepadDirection | null;
  confirm: boolean;
  back: boolean;
  prevTab: boolean;
  nextTab: boolean;
  hasActivity: boolean;
};

const emptySnapshot: PadSnapshot = {
  dir: null,
  confirm: false,
  back: false,
  prevTab: false,
  nextTab: false,
  hasActivity: false,
};

const readWebPad = (pad: Gamepad): PadSnapshot => {
  const gcDinput = pad.mapping !== "standard" && isGamecubePad(pad);
  const stickX = pad.axes[0] ?? 0;
  const stickY = pad.axes[1] ?? 0;

  let dir: GamepadDirection | null = null;
  if (stickY < -DEADZONE) {
    dir = "up";
  } else if (stickY > DEADZONE) {
    dir = "down";
  } else if (stickX < -DEADZONE) {
    dir = "left";
  } else if (stickX > DEADZONE) {
    dir = "right";
  }

  if (gcDinput) {
    if (!dir) {
      dir = hatDirection(pad.axes[9]);
    }
    if (!dir) {
      if (pad.buttons[12]?.pressed) {
        dir = "up";
      } else if (pad.buttons[13]?.pressed) {
        dir = "right";
      } else if (pad.buttons[14]?.pressed) {
        dir = "down";
      } else if (pad.buttons[15]?.pressed) {
        dir = "left";
      }
    }
    // Mayflash PC mode buttons: 0=X, 1=A, 2=B, 3=Y, 4=L, 5=R, 7=Z, 9=Start.
    const confirm = Boolean(pad.buttons[1]?.pressed || pad.buttons[9]?.pressed);
    const back = Boolean(pad.buttons[2]?.pressed);
    const prevTab = Boolean(pad.buttons[4]?.pressed);
    const nextTab = Boolean(pad.buttons[5]?.pressed || pad.buttons[7]?.pressed);
    return {
      dir,
      confirm,
      back,
      prevTab,
      nextTab,
      hasActivity: dir !== null || confirm || back || prevTab || nextTab,
    };
  }

  // Standard mapping (Xbox, PlayStation, Steam Input, BetterJoy, GBros/XInput GameCube wrappers).
  if (!dir) {
    if (pad.buttons[12]?.pressed) {
      dir = "up";
    } else if (pad.buttons[13]?.pressed) {
      dir = "down";
    } else if (pad.buttons[14]?.pressed) {
      dir = "left";
    } else if (pad.buttons[15]?.pressed) {
      dir = "right";
    }
  }
  const confirm = Boolean(pad.buttons[0]?.pressed);
  const back = Boolean(pad.buttons[1]?.pressed);
  const prevTab = Boolean(pad.buttons[4]?.pressed);
  const nextTab = Boolean(pad.buttons[5]?.pressed);
  return {
    dir,
    confirm,
    back,
    prevTab,
    nextTab,
    hasActivity: dir !== null || confirm || back || prevTab || nextTab,
  };
};

const readActiveSnapshot = (): PadSnapshot => {
  // Prefer whichever native Wii U port (057e:0337) has activity first.
  if (latestNativeGc.connected) {
    for (const port of latestNativeGc.ports) {
      const hasActivity = port.dir !== null || port.confirm || port.back || port.prevTab || port.nextTab;
      if (hasActivity) {
        return {
          dir: port.dir,
          confirm: port.confirm,
          back: port.back,
          prevTab: port.prevTab,
          nextTab: port.nextTab,
          hasActivity: true,
        };
      }
    }
  }

  // Then check all Web Gamepad API slots (PC/DirectInput Mayflash, XInput, etc.).
  const pads = readGamepads();
  for (const pad of pads) {
    const snap = readWebPad(pad);
    if (snap.hasActivity) {
      return snap;
    }
  }
  return emptySnapshot;
};

const currentNavState = (): GamepadNavState => {
  const webPads = readGamepads();
  const connected = webPads.length > 0 || latestNativeGc.connected;
  const kind: GamepadKind = latestNativeGc.connected || webPads.some(isGamecubePad) ? "gamecube" : "standard";
  return { connected, kind };
};

/**
 * Unified controller navigation hook supporting:
 * - Standard XInput controllers (Xbox, PlayStation, Steam Input, GBros)
 * - GameCube adapters in PC / DirectInput mode (Mayflash 0079:1843/1844/1846)
 * - GameCube adapters in native Wii U / Switch mode (WUP-028 057e:0337 via Rust nusb reader)
 */
export function useGamepadNav(options: UseGamepadNavOptions): GamepadNavState {
  const callbacks = React.useRef(options);
  callbacks.current = options;

  const [state, setState] = React.useState<GamepadNavState>(currentNavState);

  React.useEffect(() => {
    const sync = () => {
      const next = currentNavState();
      setState((prev) => (prev.connected === next.connected && prev.kind === next.kind ? prev : next));
    };
    sync();
    window.addEventListener("gamepadconnected", sync);
    window.addEventListener("gamepaddisconnected", sync);
    window.addEventListener("ppo-gamecube-adapter", sync);
    return () => {
      window.removeEventListener("gamepadconnected", sync);
      window.removeEventListener("gamepaddisconnected", sync);
      window.removeEventListener("ppo-gamecube-adapter", sync);
    };
  }, []);

  React.useEffect(() => {
    if (!state.connected) {
      return;
    }

    let rafId = 0;
    let lastDir: GamepadDirection | null = null;
    let nextRepeatAt = 0;
    let prevConfirm = false;
    let prevBack = false;
    let prevLb = false;
    let prevRb = false;

    const tick = (now: number) => {
      rafId = requestAnimationFrame(tick);
      if (document.hidden) {
        return;
      }

      const snap = readActiveSnapshot();

      if (snap.dir !== lastDir) {
        lastDir = snap.dir;
        if (snap.dir !== null) {
          callbacks.current.onDirection(snap.dir);
          nextRepeatAt = now + INITIAL_REPEAT_MS;
        }
      } else if (snap.dir !== null && now >= nextRepeatAt) {
        callbacks.current.onDirection(snap.dir);
        nextRepeatAt = now + REPEAT_MS;
      }

      if (snap.confirm && !prevConfirm) {
        callbacks.current.onConfirm();
      }
      if (snap.back && !prevBack) {
        callbacks.current.onBack();
      }
      if (snap.prevTab && !prevLb) {
        callbacks.current.onPrevTab();
      }
      if (snap.nextTab && !prevRb) {
        callbacks.current.onNextTab();
      }

      prevConfirm = snap.confirm;
      prevBack = snap.back;
      prevLb = snap.prevTab;
      prevRb = snap.nextTab;
    };

    rafId = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(rafId);
  }, [state.connected]);

  return state;
}
