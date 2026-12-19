import { ThemeProvider } from "@emotion/react";
import type { GameAssetManifest } from "@game_assets/types";
import type { Theme } from "@mui/material/styles";
import { ThemeProvider as MuiThemeProvider } from "@mui/material/styles";
import type { LauncherFont } from "@settings/types";
import log from "electron-log";
import React from "react";
import { create } from "zustand";

import { useDisableAnimations, useLauncherFont, useThemeColor } from "@/lib/hooks/use_settings";
import { setAnimationsOff } from "@/lib/motion/animations_off";

import {
  applyCss,
  buildPlainThemeCss,
  buildThemeCss,
  framesFromManifest,
  launcherFontOf,
  prepareTheme,
  useGameAssets,
} from "./game_theme";
import { createAppTheme, fallbackPalette } from "./theme";
import { DEFAULT_THEME_COLOR, normalizeThemeColor, paletteFromThemeColor } from "./theme_color";

/**
 * The theme colour picker's colour and font while it is open (components/theme_color_picker): the launcher shows
 * them before they are applied. `undefined` = not open or not touched yet (the current look stays).
 */
export const useThemeColorDraft = create<{ draft: string | undefined; font: LauncherFont | undefined }>(() => ({
  draft: undefined,
  font: undefined,
}));

/**
 * The colour shown while the player has chosen none: PM's blue, whichever game is picked (a game no longer changes
 * the launcher's colour; its colour is its chip's alone).
 */
export function useDefaultThemeColor(): string {
  return DEFAULT_THEME_COLOR;
}

/** The theme colour the launcher shows: the picker's draft, else the setting, else the default (the game's). */
export function useShownThemeColor(): string {
  const [setting] = useThemeColor();
  const draft = useThemeColorDraft((s) => s.draft);
  const fallback = useDefaultThemeColor();
  return normalizeThemeColor(draft ?? setting) ?? fallback;
}

/** The font the launcher shows: the picker's draft, else the setting (Brawl's own by default). */
export function useShownLauncherFont(): LauncherFont {
  const [setting] = useLauncherFont();
  const draft = useThemeColorDraft((s) => s.font);
  return launcherFontOf(draft ?? setting);
}

/** How long the picker's colour rests before the MUI theme takes it (game_theme_provider's second effect). */
const DRAFT_SETTLE_MS = 150;

/** `value` once it has stayed the same for `delayMs` (at once with 0). */
function useSettled<T>(value: T, delayMs: number): T {
  const [settled, setSettled] = React.useState(value);
  React.useEffect(() => {
    if (delayMs <= 0) {
      setSettled(value);
      return;
    }
    const timer = setTimeout(() => setSettled(value), delayMs);
    return () => clearTimeout(timer);
  }, [value, delayMs]);
  return delayMs <= 0 ? value : settled;
}

/**
 * Provides the MUI/emotion theme and keeps it in sync with the extracted game assets and the theme colour
 * (the player's, or PM's blue while none is chosen: card or no card, P+'s own gradient colours are not used).
 */
export const GameThemeProvider = ({ children }: React.PropsWithChildren) => {
  const [theme, setTheme] = React.useState<Theme>(() => createAppTheme(paletteFromThemeColor(DEFAULT_THEME_COLOR)));
  const assetsState = useGameAssets((s) => s.state);
  const themeColor = useShownThemeColor();

  React.useEffect(() => {
    const api = window.launcher?.gameAssets;
    if (!api) {
      return;
    }
    const setState = useGameAssets.getState().setState;
    void api.getState().then(setState).catch(log.error);
    return api.onStateChange(setState);
  }, []);

  // Disable Animations (lib/motion/animations_off.ts): on the page's root before the first paint, and at once when it changes.
  const [animationsOff] = useDisableAnimations();
  React.useLayoutEffect(() => setAnimationsOff(Boolean(animationsOff)), [animationsOff]);

  const manifest = assetsState?.manifest ?? null;
  const font = useShownLauncherFont();

  // While the picker's colour moves, only the CSS follows it (palette variables and tinted frames, both cheap);
  // the MUI theme waits until it rests. Each new MUI theme re-renders the whole launcher and adds new emotion
  // rules for every styled element (thousands per second of dragging, never removed): the wheel lagged.
  const draftActive = useThemeColorDraft((s) => s.draft !== undefined);
  const settledColor = useSettled(themeColor, draftActive ? DRAFT_SETTLE_MS : 0);

  // Fonts go on once per manifest and font, before the frames are tinted (with a theme colour's
  // palette, which needs no textures: no grey moment); the rest also follows the theme colour, which the picker
  // changes as it moves.
  const fontsApplied = React.useRef<{ manifest: GameAssetManifest; font: LauncherFont } | null>(null);
  React.useEffect(() => {
    let cancelled = false;
    const palette = paletteFromThemeColor(themeColor);
    if (!manifest) {
      fontsApplied.current = null;
      applyCss(buildPlainThemeCss(palette, font));
      return;
    }
    const applied = fontsApplied.current;
    if (applied?.manifest !== manifest || applied.font !== font) {
      fontsApplied.current = { manifest, font };
      applyCss(buildThemeCss(manifest, { palette, images: {} }, font));
    }
    void prepareTheme(manifest, themeColor)
      .then((prepared) => {
        if (!cancelled) {
          applyCss(buildThemeCss(manifest, prepared, font));
        }
      })
      .catch(log.error);
    return () => {
      cancelled = true;
    };
  }, [manifest, themeColor, font]);

  React.useEffect(() => {
    let cancelled = false;
    if (!manifest) {
      setTheme(createAppTheme(paletteFromThemeColor(settledColor)));
      return;
    }
    void prepareTheme(manifest, settledColor)
      .then((prepared) => {
        if (!cancelled) {
          setTheme(createAppTheme(prepared.palette ?? fallbackPalette, framesFromManifest(manifest, prepared)));
        }
      })
      .catch(log.error);
    return () => {
      cancelled = true;
    };
  }, [manifest, settledColor]);

  return (
    <MuiThemeProvider theme={theme}>
      <ThemeProvider theme={theme as any}>{children}</ThemeProvider>
    </MuiThemeProvider>
  );
};
