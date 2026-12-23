import React from "react";

import { useControllerFocus } from "./use_controller_focus";

export type GamepadDirection = "up" | "down" | "left" | "right";
export type GamepadKind = "standard" | "gamecube" | "switch";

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
  onFriends?: () => void;
  onMenu?: () => void;
};

type NativeGcPort = {
  port: number;
  connected: boolean;
  dir: GamepadDirection | null;
  cDir?: GamepadDirection | null;
  stickX?: number;
  stickY?: number;
  confirm: boolean;
  back: boolean;
  friends: boolean;
  menu: boolean;
  prevTab: boolean;
  nextTab: boolean;
};

type NativeGcState = {
  connected: boolean;
  ports: NativeGcPort[];
};

const DEADZONE = 0.5;
const SWITCH_STICK_DEADZONE = 0.38;
const INITIAL_REPEAT_MS = 320;
const REPEAT_MS = 120;
const RIGHT_STICK_SCROLL_PX = 14;
let lastScrollFrameAt = 0;

function findScrollContainer(dir: GamepadDirection): HTMLElement | null {
  const vertical = dir === "up" || dir === "down";
  const active = document.activeElement instanceof HTMLElement ? document.activeElement : null;

  // Inside the Global Chat pane, right stick always scrolls the chat message history (even while focused on the input).
  if (vertical && active?.closest('[data-testid="global-chat-input"], [data-nav-row]')) {
    const chatLines = active
      .closest(".MuiDrawer-paper")
      ?.querySelector<HTMLElement>('[data-testid="global-chat-lines"]');
    if (chatLines && chatLines.scrollHeight > chatLines.clientHeight + 1) {
      return chatLines;
    }
  }

  // Otherwise walk up from the focused element to the nearest scrollable container.
  for (let p: HTMLElement | null = active; p && p !== document.body; p = p.parentElement) {
    const cs = getComputedStyle(p);
    if (vertical) {
      if ((cs.overflowY === "auto" || cs.overflowY === "scroll") && p.scrollHeight > p.clientHeight + 1) {
        return p;
      }
    } else if ((cs.overflowX === "auto" || cs.overflowX === "scroll") && p.scrollWidth > p.clientWidth + 1) {
      return p;
    }
  }

  if (vertical) {
    const drawerChat = document.querySelector<HTMLElement>('.MuiDrawer-paper [data-testid="global-chat-lines"]');
    if (drawerChat && drawerChat.scrollHeight > drawerChat.clientHeight + 1) {
      return drawerChat;
    }
    const main = document.querySelector<HTMLElement>("main");
    if (main && main.scrollHeight > main.clientHeight + 1) {
      return main;
    }
  }
  return null;
}

function applyRightStickScroll(dir: GamepadDirection, now: number) {
  if (now - lastScrollFrameAt < 12) {
    return;
  }
  lastScrollFrameAt = now;
  const target = findScrollContainer(dir);
  if (!target) {
    return;
  }
  if (dir === "up") {
    target.scrollTop -= RIGHT_STICK_SCROLL_PX;
  } else if (dir === "down") {
    target.scrollTop += RIGHT_STICK_SCROLL_PX;
  } else if (dir === "left") {
    target.scrollLeft -= RIGHT_STICK_SCROLL_PX;
  } else {
    target.scrollLeft += RIGHT_STICK_SCROLL_PX;
  }
}

// Matches Mayflash (0079:1843/1844/1846), official Nintendo WUP-028 (057e:0337), and generic GC adapters in PC/DInput mode.
const GAMECUBE_ID_RE =
  /gamecube|gc\s*adapter|smash\s*adapter|wup-028|mayflash|0079[:-]1843|0079[:-]1844|0079[:-]1846|057e[:-]0337/i;

// Matches Nintendo Switch Pro Controller / Joy-Cons over Bluetooth or USB (057e:2009/2006/2007).
const SWITCH_ID_RE = /pro\s*controller|joy-?con|nintendo.*(gamepad|controller)|057e[:-]2009|057e[:-]2006|057e[:-]2007/i;

const isGamecubePad = (pad: Gamepad): boolean => GAMECUBE_ID_RE.test(pad.id);
const isSwitchPad = (pad: Gamepad): boolean => SWITCH_ID_RE.test(pad.id);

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
 * Reads a DirectInput hat-switch axis (commonly axes[9] on Mayflash GC & Switch Pro Bluetooth):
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
  scrollDir: GamepadDirection | null;
  confirm: boolean;
  back: boolean;
  friends: boolean;
  menu: boolean;
  prevTab: boolean;
  nextTab: boolean;
  hasActivity: boolean;
};

const emptySnapshot: PadSnapshot = {
  dir: null,
  scrollDir: null,
  confirm: false,
  back: false,
  friends: false,
  menu: false,
  prevTab: false,
  nextTab: false,
  hasActivity: false,
};

const readWebPad = (pad: Gamepad): PadSnapshot => {
  const gc = isGamecubePad(pad);
  const sw = isSwitchPad(pad);
  const nonStandard = pad.mapping !== "standard";
  const deadzone = sw ? SWITCH_STICK_DEADZONE : DEADZONE;

  const stickX = pad.axes[0] ?? 0;
  const stickY = pad.axes[1] ?? 0;

  let dir: GamepadDirection | null = null;
  let scrollDir: GamepadDirection | null = null;
  if (stickY < -deadzone) {
    dir = "up";
  } else if (stickY > deadzone) {
    dir = "down";
  } else if (stickX < -deadzone) {
    dir = "left";
  } else if (stickX > deadzone) {
    dir = "right";
  }

  // Right stick (C-stick) scrolls menus and chat directly.
  const rightX = gc && nonStandard ? pad.axes[5] ?? 0 : pad.axes[2] ?? 0;
  const rightY = gc && nonStandard ? pad.axes[2] ?? 0 : pad.axes[3] ?? 0;
  if (rightY < -deadzone) {
    scrollDir = "up";
  } else if (rightY > deadzone) {
    scrollDir = "down";
  } else if (rightX < -deadzone) {
    scrollDir = "left";
  } else if (rightX > deadzone) {
    scrollDir = "right";
  }

  // Hat switch (axes[9]) applies to Mayflash GC PC mode, Switch Pro Bluetooth, and most DirectInput pads.
  if (!dir && nonStandard) {
    dir = hatDirection(pad.axes[9]);
  }

  // Mayflash / PC GameCube adapter (DirectInput).
  if (gc && nonStandard) {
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
    const confirm = Boolean(pad.buttons[1]?.pressed);
    const back = Boolean(pad.buttons[2]?.pressed);
    const friends = Boolean(pad.buttons[3]?.pressed);
    const menu = Boolean(pad.buttons[9]?.pressed);
    const prevTab = Boolean(pad.buttons[4]?.pressed);
    const nextTab = Boolean(pad.buttons[5]?.pressed || pad.buttons[7]?.pressed);
    return {
      dir,
      scrollDir,
      confirm,
      back,
      friends,
      menu,
      prevTab,
      nextTab,
      hasActivity: dir !== null || scrollDir !== null || confirm || back || friends || menu || prevTab || nextTab,
    };
  }

  // Nintendo Switch Pro Controller / Joy-Con (Bluetooth & USB, standard or DirectInput).
  if (sw) {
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
    // Physical Nintendo layout: right button (1) = A confirm, bottom (0) = B back, Y/Minus = friends, Plus = Settings menu.
    const confirm = Boolean(pad.buttons[1]?.pressed);
    const back = Boolean(pad.buttons[0]?.pressed);
    const friends = Boolean(pad.buttons[2]?.pressed || pad.buttons[8]?.pressed);
    const menu = Boolean(pad.buttons[9]?.pressed);
    const prevTab = Boolean(pad.buttons[4]?.pressed || pad.buttons[6]?.pressed);
    const nextTab = Boolean(pad.buttons[5]?.pressed || pad.buttons[7]?.pressed);
    return {
      dir,
      scrollDir,
      confirm,
      back,
      friends,
      menu,
      prevTab,
      nextTab,
      hasActivity: dir !== null || scrollDir !== null || confirm || back || friends || menu || prevTab || nextTab,
    };
  }

  // Standard mapping (Xbox, PlayStation, Steam Input, BetterJoy, GBros/XInput wrappers).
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
  const friends = Boolean(pad.buttons[3]?.pressed || pad.buttons[8]?.pressed);
  const menu = Boolean(pad.buttons[9]?.pressed);
  const prevTab = Boolean(pad.buttons[4]?.pressed);
  const nextTab = Boolean(pad.buttons[5]?.pressed);
  return {
    dir,
    scrollDir,
    confirm,
    back,
    friends,
    menu,
    prevTab,
    nextTab,
    hasActivity: dir !== null || scrollDir !== null || confirm || back || friends || menu || prevTab || nextTab,
  };
};

const readActiveSnapshot = (): PadSnapshot => {
  if (latestNativeGc.connected) {
    for (const port of latestNativeGc.ports) {
      const scrollDir = port.cDir ?? null;
      const hasActivity =
        port.dir !== null ||
        scrollDir !== null ||
        port.confirm ||
        port.back ||
        port.friends ||
        port.menu ||
        port.prevTab ||
        port.nextTab;
      if (hasActivity) {
        return {
          dir: port.dir,
          scrollDir,
          confirm: port.confirm,
          back: port.back,
          friends: Boolean(port.friends),
          menu: Boolean(port.menu),
          prevTab: port.prevTab,
          nextTab: port.nextTab,
          hasActivity: true,
        };
      }
    }
  }

  const pads = readGamepads();
  for (const pad of pads) {
    const snap = readWebPad(pad);
    if (snap.hasActivity) {
      return snap;
    }
  }
  return emptySnapshot;
};

/**
 * Reads continuous 2D left-stick input (x right, y up, range -1..1) with a smooth radial deadzone
 * for buttery analog controls like the Theme Color wheel. Falls back to D-pad direction if pressed.
 */
export const readControllerStick = (): { x: number; y: number } => {
  const applyRadialDeadzone = (rawX: number, rawY: number, dz: number): { x: number; y: number } => {
    const mag = Math.hypot(rawX, rawY);
    if (mag <= dz) {
      return { x: 0, y: 0 };
    }
    const scaled = Math.min(1, (mag - dz) / (1 - dz));
    const factor = scaled / mag;
    return { x: rawX * factor, y: rawY * factor };
  };

  if (latestNativeGc.connected) {
    for (const port of latestNativeGc.ports) {
      const analog = applyRadialDeadzone((port.stickX ?? 0) / 100, (port.stickY ?? 0) / 100, 0.14);
      if (analog.x !== 0 || analog.y !== 0) {
        return analog;
      }
      if (port.dir === "left") {
        return { x: -0.85, y: 0 };
      }
      if (port.dir === "right") {
        return { x: 0.85, y: 0 };
      }
      if (port.dir === "up") {
        return { x: 0, y: 0.85 };
      }
      if (port.dir === "down") {
        return { x: 0, y: -0.85 };
      }
    }
  }

  for (const pad of readGamepads()) {
    const analog = applyRadialDeadzone(pad.axes[0] ?? 0, -(pad.axes[1] ?? 0), 0.16);
    if (analog.x !== 0 || analog.y !== 0) {
      return analog;
    }
    const hat = pad.mapping !== "standard" ? hatDirection(pad.axes[9]) : null;
    if (pad.buttons[12]?.pressed || hat === "up") {
      return { x: 0, y: 0.85 };
    }
    if (pad.buttons[13]?.pressed || hat === "down") {
      return { x: 0, y: -0.85 };
    }
    if (pad.buttons[14]?.pressed || hat === "left") {
      return { x: -0.85, y: 0 };
    }
    if (pad.buttons[15]?.pressed || hat === "right") {
      return { x: 0.85, y: 0 };
    }
  }

  return { x: 0, y: 0 };
};

const currentNavState = (): GamepadNavState => {
  const webPads = readGamepads();
  const connected = webPads.length > 0 || latestNativeGc.connected;
  let kind: GamepadKind = "standard";
  if (latestNativeGc.connected || webPads.some(isGamecubePad)) {
    kind = "gamecube";
  } else if (webPads.some(isSwitchPad)) {
    kind = "switch";
  }
  return { connected, kind };
};

/**
 * Unified controller navigation hook supporting:
 * - Standard XInput controllers (Xbox, PlayStation, Steam Input, BetterJoy, GBros)
 * - Nintendo Switch Pro Controller / Joy-Cons (Bluetooth & USB, hat-switch D-pad, Nintendo A/B layout)
 * - GameCube adapters in PC / DirectInput mode (Mayflash 0079:1843/1844/1846)
 * - GameCube adapters in native Wii U / Switch mode (WUP-028 057e:0337 via Rust nusb reader)
 */
export function useGamepadNav(options: UseGamepadNavOptions): GamepadNavState {
  const callbacks = React.useRef(options);
  callbacks.current = options;

  const [state, setState] = React.useState<GamepadNavState>(currentNavState);

  React.useEffect(() => {
    const onConnect = (event: Event) => {
      const pad = (event as GamepadEvent).gamepad;
      if (pad) {
        // eslint-disable-next-line no-console
        console.info(
          `[gamepad] connected: "${pad.id}" mapping="${pad.mapping}" buttons=${pad.buttons.length} axes=${pad.axes.length}`,
        );
      }
      const next = currentNavState();
      setState((prev) => (prev.connected === next.connected && prev.kind === next.kind ? prev : next));
    };
    const sync = () => {
      const next = currentNavState();
      setState((prev) => (prev.connected === next.connected && prev.kind === next.kind ? prev : next));
    };
    sync();
    window.addEventListener("gamepadconnected", onConnect);
    window.addEventListener("gamepaddisconnected", sync);
    window.addEventListener("ppo-gamecube-adapter", sync);
    return () => {
      window.removeEventListener("gamepadconnected", onConnect);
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
    let ignoreUntil = 0;
    let lastConfirmAt = 0;
    let wasFocused = document.hasFocus();
    let prevConfirm = false;
    let prevBack = false;
    let prevFriends = false;
    let prevMenu = false;
    let prevLb = false;
    let prevRb = false;

    const resetInputs = () => {
      lastDir = null;
      nextRepeatAt = 0;
      prevConfirm = false;
      prevBack = false;
      prevFriends = false;
      prevMenu = false;
      prevLb = false;
      prevRb = false;
    };

    const onBlur = () => {
      wasFocused = false;
      resetInputs();
    };

    const onFocus = () => {
      wasFocused = true;
      resetInputs();
      // Ignore buttons still held while switching back from Dolphin/Emissary.
      ignoreUntil = performance.now() + 250;
    };

    window.addEventListener("blur", onBlur);
    window.addEventListener("focus", onFocus);

    const tick = (now: number) => {
      rafId = requestAnimationFrame(tick);
      const focused = !document.hidden && document.hasFocus();
      if (!focused) {
        if (wasFocused) {
          wasFocused = false;
          resetInputs();
        }
        return;
      }
      if (!wasFocused) {
        wasFocused = true;
        resetInputs();
        ignoreUntil = now + 250;
        return;
      }
      if (now < ignoreUntil) {
        // Track currently held buttons so releasing them won't fire a synthetic press after the grace window.
        const held = readActiveSnapshot();
        prevConfirm = held.confirm;
        prevBack = held.back;
        prevFriends = held.friends;
        prevMenu = held.menu;
        prevLb = held.prevTab;
        prevRb = held.nextTab;
        lastDir = held.dir;
        return;
      }

      const snap = readActiveSnapshot();

      if (snap.scrollDir !== null) {
        applyRightStickScroll(snap.scrollDir, now);
      }

      const moveAndSync = (d: GamepadDirection) => {
        useControllerFocus.getState().show();
        callbacks.current.onDirection(d);
        if (document.activeElement instanceof HTMLElement && document.activeElement !== document.body) {
          document.activeElement.scrollIntoView({ block: "nearest", inline: "nearest", behavior: "auto" });
        }
      };

      const editingWheel =
        document.activeElement instanceof HTMLElement && document.activeElement.hasAttribute("data-wheel-editing");

      if (editingWheel) {
        lastDir = snap.dir;
      } else if (snap.dir !== lastDir) {
        lastDir = snap.dir;
        if (snap.dir !== null) {
          moveAndSync(snap.dir);
          nextRepeatAt = now + INITIAL_REPEAT_MS;
        }
      } else if (snap.dir !== null && now >= nextRepeatAt) {
        moveAndSync(snap.dir);
        nextRepeatAt = now + REPEAT_MS;
      }

      if (snap.confirm && !prevConfirm && now - lastConfirmAt >= 180) {
        lastConfirmAt = now;
        useControllerFocus.getState().show();
        callbacks.current.onConfirm();
      }
      if (snap.back && !prevBack) {
        useControllerFocus.getState().show();
        callbacks.current.onBack();
      }
      if (snap.friends && !prevFriends) {
        useControllerFocus.getState().show();
        callbacks.current.onFriends?.();
      }
      if (snap.menu && !prevMenu) {
        useControllerFocus.getState().show();
        callbacks.current.onMenu?.();
      }
      if (snap.prevTab && !prevLb) {
        useControllerFocus.getState().show();
        callbacks.current.onPrevTab();
      }
      if (snap.nextTab && !prevRb) {
        useControllerFocus.getState().show();
        callbacks.current.onNextTab();
      }

      prevConfirm = snap.confirm;
      prevBack = snap.back;
      prevFriends = snap.friends;
      prevMenu = snap.menu;
      prevLb = snap.prevTab;
      prevRb = snap.nextTab;
    };

    rafId = requestAnimationFrame(tick);
    return () => {
      cancelAnimationFrame(rafId);
      window.removeEventListener("blur", onBlur);
      window.removeEventListener("focus", onFocus);
    };
  }, [state.connected]);

  return state;
}
