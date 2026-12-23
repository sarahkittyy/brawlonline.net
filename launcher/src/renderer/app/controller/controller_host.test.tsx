import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import type { ControllerState } from "main/types";
import { MemoryRouter } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { NO_CONTROLLERS, useControllerMode } from "@/lib/controller/use_controller_mode";

import { ControllerHints } from "./controller_hints";
import { ControllerHost } from "./controller_host";
import { ControllerToggle } from "./controller_toggle";

let tell: ((state: ControllerState) => void) | null = null;
const setControllerMode = vi.fn(async (_on: boolean) => NO_CONTROLLERS);
const getGamepads = vi.fn((): Gamepad[] => []);

beforeEach(() => {
  localStorage.clear();
  setControllerMode.mockClear();
  getGamepads.mockClear();
  getGamepads.mockReturnValue([]);
  (navigator as any).getGamepads = getGamepads;
  (window as any).launcher = {
    common: {
      setControllerMode,
      onControllerState: (handle: typeof tell) => {
        tell = handle;
        return () => (tell = null);
      },
    },
  };
  vi.spyOn(document, "hasFocus").mockReturnValue(true);
  useControllerMode.setState({ on: false, state: NO_CONTROLLERS, pad: null });
  render(
    <MemoryRouter>
      <ControllerToggle />
      <ControllerHints />
      <ControllerHost />
    </MemoryRouter>,
  );
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const toggle = () => screen.getByTestId("controller-mode");
const say = (state: Partial<ControllerState>) => act(async () => tell?.({ ...NO_CONTROLLERS, ...state }));

describe("controller mode", () => {
  it("is off until the player turns it on, and does nothing at all then", () => {
    expect(toggle().dataset.status).toBe("off");
    expect(setControllerMode).not.toHaveBeenCalled();
    expect(getGamepads).not.toHaveBeenCalled();
  });

  it("is remembered, and off again it lets go", async () => {
    await act(async () => fireEvent.click(toggle()));
    expect(localStorage.getItem("CONTROLLER_MODE")).toBe("true");
    expect(setControllerMode).toHaveBeenLastCalledWith(true);
    expect(toggle().dataset.status).toBe("waiting");
    await act(async () => fireEvent.click(toggle()));
    expect(setControllerMode).toHaveBeenLastCalledWith(false);
    expect(tell).toBeNull();
    expect(toggle().dataset.status).toBe("off");
  });

  it("shows what it does with the adapter, and the hints only with a controller in it", async () => {
    await act(async () => fireEvent.click(toggle()));
    await say({ adapter: "reading" });
    expect(toggle().dataset.status).toBe("adapter");
    expect(screen.queryByTestId("controller-hints")).toBeNull();
    await say({ adapter: "reading", controllers: 1 });
    expect(screen.queryByTestId("controller-hints")).not.toBeNull();
    await say({ adapter: "inUse" });
    expect(toggle().dataset.status).toBe("inUse");
    await say({ gameOpen: true });
    expect(toggle().dataset.status).toBe("paused");
    expect(screen.queryByTestId("controller-hints")).toBeNull();
  });

  it("moves by the adapter's buttons, and not while a game is open", async () => {
    await act(async () => fireEvent.click(toggle()));
    const clicked = vi.fn();
    toggle().addEventListener("click", clicked);
    toggle().focus();
    await say({ adapter: "reading", controllers: 1 });
    await say({ gameOpen: true });
    await say({ gameOpen: true, buttons: 0x0100 });
    // The game closed with A still held: that press was the game's.
    await say({ adapter: "reading", controllers: 1, buttons: 0x0100 });
    expect(clicked).not.toHaveBeenCalled();
    await say({ adapter: "reading", controllers: 1 });
    await say({ adapter: "reading", controllers: 1, buttons: 0x0100 });
    expect(clicked).toHaveBeenCalledOnce();
  });
});
