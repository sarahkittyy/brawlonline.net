import { useTheme } from "@mui/material/styles";
import { act, cleanup, render } from "@testing-library/react";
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

import { useSettingsStore } from "@/lib/hooks/use_settings";
import { animationsOff } from "@/lib/motion/animations_off";

import { GameThemeProvider, useThemeColorDraft } from "./game_theme_provider";
import { DEFAULT_THEME_COLOR, paletteFromThemeColor } from "./theme_color";

let muiPrimary = "";
const Probe = () => {
  muiPrimary = useTheme().palette.primary.main;
  return null;
};

const cssPrimary = () =>
  /--accent-primary: (#[0-9a-f]{6});/.exec(document.getElementById("game-theme")?.textContent ?? "")?.[1];

const RED = "#d33c3c";
const BLUE = "#3c64d3";

describe("GameThemeProvider and the theme colour picker", () => {
  afterEach(() => {
    cleanup();
    vi.useRealTimers();
  });

  beforeEach(() => {
    vi.useFakeTimers();
    act(() => useSettingsStore.getState().applyUpdates([{ key: "themeColor", value: null }]));
    useThemeColorDraft.setState({ draft: undefined });
  });

  it("moves the CSS with every pick and the MUI theme only once the colour rests", () => {
    render(
      <GameThemeProvider>
        <Probe />
      </GameThemeProvider>,
    );
    // No colour chosen: PM's blue, without the disc too.
    expect(muiPrimary).toBe(paletteFromThemeColor(DEFAULT_THEME_COLOR).primary);
    expect(cssPrimary()).toBe(paletteFromThemeColor(DEFAULT_THEME_COLOR).primary);

    act(() => useThemeColorDraft.setState({ draft: RED }));
    expect(cssPrimary()).toBe(paletteFromThemeColor(RED).primary);
    expect(muiPrimary).toBe(paletteFromThemeColor(DEFAULT_THEME_COLOR).primary);

    act(() => {
      vi.advanceTimersByTime(100);
    });
    act(() => useThemeColorDraft.setState({ draft: BLUE }));
    expect(cssPrimary()).toBe(paletteFromThemeColor(BLUE).primary);
    act(() => {
      vi.advanceTimersByTime(100);
    });
    // Still moving: red never reached the MUI theme.
    expect(muiPrimary).toBe(paletteFromThemeColor(DEFAULT_THEME_COLOR).primary);

    act(() => {
      vi.advanceTimersByTime(60);
    });
    expect(muiPrimary).toBe(paletteFromThemeColor(BLUE).primary);
  });

  it("follows the setting at once when the picker closes", () => {
    render(
      <GameThemeProvider>
        <Probe />
      </GameThemeProvider>,
    );
    act(() => useThemeColorDraft.setState({ draft: BLUE }));
    act(() => {
      useSettingsStore.getState().applyUpdates([{ key: "themeColor", value: RED }]);
      useThemeColorDraft.setState({ draft: undefined });
    });
    expect(cssPrimary()).toBe(paletteFromThemeColor(RED).primary);
    expect(muiPrimary).toBe(paletteFromThemeColor(RED).primary);
  });

  it("marks the page's root while Disable Animations is on, from the first render", () => {
    act(() => useSettingsStore.getState().applyUpdates([{ key: "disableAnimations", value: true }]));
    render(
      <GameThemeProvider>
        <Probe />
      </GameThemeProvider>,
    );
    expect(document.documentElement.hasAttribute("data-animations-off")).toBe(true);
    expect(animationsOff()).toBe(true);

    act(() => useSettingsStore.getState().applyUpdates([{ key: "disableAnimations", value: false }]));
    expect(document.documentElement.hasAttribute("data-animations-off")).toBe(false);
    expect(animationsOff()).toBe(false);
  });
});
