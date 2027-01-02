import Tooltip from "@mui/material/Tooltip";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

// The settings store reads the app's settings when it loads (use_settings.ts). No game assets.
vi.hoisted(() => {
  (window as any).launcher = {
    settings: {
      getAppSettingsSync: () => ({ previousVersion: null, settings: { themeColor: null, disableAnimations: false } }),
      updateSettings: async () => undefined,
    },
  };
});

import { GameThemeProvider } from "./game_theme_provider";

/** Opens the button's tooltip, then moves the pointer from the button onto the tooltip. */
const moveOntoTooltip = (interactive?: boolean) => {
  render(
    <GameThemeProvider>
      <Tooltip title="Remove" {...(interactive ? { disableInteractive: false } : {})}>
        <button>x</button>
      </Tooltip>
    </GameThemeProvider>,
  );
  const button = screen.getByRole("button");
  fireEvent.mouseOver(button);
  act(() => void vi.advanceTimersByTime(1000));
  const tip = screen.getByRole("tooltip");
  fireEvent.mouseLeave(button);
  fireEvent.mouseOver(tip);
  act(() => void vi.advanceTimersByTime(1000));
  // (Its fade out, which starts once it closes.)
  act(() => void vi.advanceTimersByTime(1000));
};

describe("tooltips in the launcher's theme", () => {
  beforeEach(() => void vi.useFakeTimers());
  afterEach(() => {
    cleanup();
    vi.useRealTimers();
  });

  it("close when the pointer moves onto them", () => {
    moveOntoTooltip();
    expect(screen.queryByRole("tooltip")).toBeNull();
  });

  it("stay when they hold something to click", () => {
    moveOntoTooltip(true);
    expect(screen.queryByRole("tooltip")).not.toBeNull();
  });
});
