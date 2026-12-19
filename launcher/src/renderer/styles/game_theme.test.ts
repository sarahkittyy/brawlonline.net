import type { GameAssetManifest } from "@game_assets/types";
import { describe, expect, it } from "vitest";

import {
  buildPlainThemeCss,
  buildThemeCss,
  customFontFamily,
  customLauncherFont,
  FRAME_SCALE,
  frameCss,
  framesFromManifest,
  launcherFontFamily,
  launcherFontOf,
} from "./game_theme";
import { createAppTheme, fallbackPalette } from "./theme";
import { paletteFromThemeColor } from "./theme_color";
import { SYSTEM_FONT_STACK } from "./with_font";

const texture = (file: string, width: number, height: number, inset: number) => ({
  file,
  width,
  height,
  origin: "sd",
  archive: "menu2/mu_menumain.pac",
  entry: "MiscData[4]",
  format: "IA4",
  greyscale: true,
  slice: { top: inset, right: inset, bottom: inset, left: inset },
});

// Shaped like the real extraction (MenCmn00 48x48 with 16-texel insets, MenSelchrEntryW01b 40x32 with 7).
const manifest: GameAssetManifest = {
  schemaVersion: 1,
  extractedAt: "2026-10-08T00:00:00.000Z",
  sources: { disc: "/disc" },
  textures: {
    button: texture("textures/button.png", 48, 48, 16),
    buttonSelected: texture("textures/buttonSelected.png", 40, 32, 7),
    panel: texture("textures/panel.png", 32, 24, 7),
  },
  fonts: {},
  stocks: {},
  missing: [],
};

const prepared = {
  palette: null,
  images: { button: "data:button", buttonHover: "data:buttonHover", panel: "data:panel" },
  progressTrack: "rgba(5, 32, 30, 0.7)",
};

describe("game theme frames", () => {
  it("slices in texels and sizes the border by the frame's display scale", () => {
    expect(FRAME_SCALE.button).toBe(0.5);
    expect(frameCss(manifest, "button")).toEqual({
      source: 'url("game-asset://cache/textures/button.png")',
      slice: "16 16 16 16 fill",
      width: "8px 8px 8px 8px",
    });
    expect(frameCss(manifest, "panel")?.width).toBe("7px 7px 7px 7px");
  });

  it("cuts the hover frame from the button plate, so only the image changes on hover", () => {
    const frames = framesFromManifest(manifest, prepared);
    expect(frames.buttonHover).toEqual({ ...frames.button, source: 'url("data:buttonHover")' });
    expect(frames.button?.source).toBe('url("data:button")');
  });

  it("emits matching CSS variables for the Play button and its hover", () => {
    const css = buildThemeCss(manifest, prepared);
    expect(css).toContain("--theme-button-width: 8px 8px 8px 8px;");
    expect(css).toContain("--theme-buttonHover-width: 8px 8px 8px 8px;");
    expect(css).toContain("--theme-buttonHover-slice: 16 16 16 16 fill;");
    expect(css).toContain('--theme-buttonHover-source: url("data:buttonHover");');
    expect(css).toContain("--theme-progress-track: rgba(5, 32, 30, 0.7);");
    expect(css).toContain("--theme-play-hover-opacity: 1;");
    expect(css).not.toContain("buttonSelected");
  });

  it("keeps a framed contained button the same size when hovered", () => {
    const frames = framesFromManifest(manifest, prepared);
    const theme = createAppTheme(fallbackPalette, frames);
    const contained = theme.components?.MuiButton?.styleOverrides?.contained as Record<string, any>;
    expect(contained.borderWidth).toBe("8px 8px 8px 8px");
    expect(contained.borderImageWidth).toBe("8px 8px 8px 8px");
    expect(contained.borderImageSource).toBe('var(--theme-button-source, url("data:button"))');
    expect(contained["&:hover"]).toEqual({
      borderImageSource: 'var(--theme-buttonHover-source, url("data:buttonHover"))',
      backgroundColor: "transparent",
      boxShadow: "none",
    });
  });

  it("draws no frame whose tinted image could not be made, rather than the untinted near-white mask", () => {
    const failed = { palette: null, images: { panel: "data:panel" } };
    expect(framesFromManifest(manifest, failed)).toEqual({
      button: undefined,
      buttonHover: undefined,
      panel: frameCss(manifest, "panel", "data:panel"),
    });
    const css = buildThemeCss(manifest, failed);
    expect(css).not.toContain("--theme-button-source");
    expect(css).not.toContain("--theme-play-hover-opacity");
    expect(css).toContain('--theme-panel-source: url("data:panel");');
  });

  it("puts the player's font (Brawl's, the system's or one they picked) on the body, never the titles", () => {
    const font = (file: string) => ({ file, family: file, sheets: [], metrics: "", origin: "disc" });
    const withFonts = { ...manifest, fonts: { menuFont: font("fonts/menu.ttf"), titleFont: font("fonts/title.ttf") } };
    const menuFace = '@font-face { font-family: "GameMenuFont"; src: url("game-asset://cache/fonts/menu.ttf"); }';
    const game = buildThemeCss(withFonts, prepared);
    expect(game).toContain(menuFace);
    expect(game).toContain('--font-body: "GameMenuFont", ');
    expect(game).toContain('--font-title: "GameTitleFont", ');
    // Brawl's fonts stay declared (the picker's Game sample is drawn in the menu font), and the titles keep
    // Brawl's title font: only the body changes.
    const system = buildThemeCss(withFonts, prepared, "system");
    expect(system).toContain(menuFace);
    expect(system).not.toContain("--font-body");
    expect(system).toContain('--font-title: "GameTitleFont", ');
    expect(system).toContain('--theme-buttonHover-source: url("data:buttonHover");');
    const own = buildThemeCss(withFonts, prepared, customLauncherFont("Comic Sans MS"));
    expect(own).toContain('--font-body: "Comic Sans MS", system-ui');
    expect(own).toContain('--font-title: "GameTitleFont", ');
    // Without a disc: Game and System are the system font, a picked font still applies.
    const palette = paletteFromThemeColor("#d33c3c");
    expect(buildPlainThemeCss(palette, "game")).not.toContain("--font-body");
    expect(buildPlainThemeCss(palette, customLauncherFont("Bahnschrift"))).toContain('--font-body: "Bahnschrift", ');
    // TF2 Build is the launcher's own: with or without a disc, for the body; titles keep Brawl's.
    expect(buildPlainThemeCss(palette, "tf2")).toContain('--font-body: "TF2 Build", ');
    const tf2 = buildThemeCss(withFonts, prepared, "tf2");
    expect(tf2).toContain('--font-body: "TF2 Build", ');
    expect(tf2).toContain('--font-title: "GameTitleFont", ');
    // A name cannot end the CSS string or rule it is put in.
    expect(launcherFontFamily(customLauncherFont('A"; } body { color: red \\'))).toMatch(
      /^"A\\"; } body { color: red \\\\", system-ui/,
    );
    expect(launcherFontFamily("game")).toMatch(/^"GameMenuFont", /);
    expect(launcherFontFamily("system")).toBe(SYSTEM_FONT_STACK);
    expect(launcherFontFamily("tf2")).toMatch(/^"TF2 Build", /);
    expect(launcherFontOf("tf2")).toBe("tf2");
    expect(launcherFontOf("family:Bahnschrift")).toBe("family:Bahnschrift");
    expect(launcherFontOf("family:  ")).toBe("game");
    expect(launcherFontOf("atkinson")).toBe("game");
    expect(launcherFontOf(undefined)).toBe("game");
    expect(customFontFamily(customLauncherFont("Segoe UI"))).toBe("Segoe UI");
  });

  it("puts a theme colour's palette on before the frames are tinted, and without a disc", () => {
    const palette = paletteFromThemeColor("#d33c3c");
    const css = buildThemeCss(manifest, { palette, images: {} });
    expect(css).toContain(`--accent-primary: ${palette.primary};`);
    expect(css).toContain(`--theme-page-background: ${palette.backgroundDefault};`);
    expect(css).not.toContain("--theme-button-source");
    expect(buildPlainThemeCss(palette)).toBe(
      `:root { --accent-primary: ${palette.primary}; --accent-primary-bright: ${palette.primary}; ` +
        `--accent-primary-dark: ${palette.secondary}; --accent-primary-darker: ${palette.secondary}; ` +
        `--accent-secondary: ${palette.secondary}; --surface-0: ${palette.backgroundPaper}; ` +
        `--surface-1: ${palette.backgroundPaper}; --surface-2: ${palette.backgroundDefault}; ` +
        `--surface-3: ${palette.secondary}; --surface-4: ${palette.primary}; ` +
        `--theme-page-background: ${palette.backgroundDefault}; }`,
    );
  });

  it("leaves contained buttons alone without game frames", () => {
    const theme = createAppTheme(fallbackPalette, {});
    const contained = theme.components?.MuiButton?.styleOverrides?.contained as Record<string, any>;
    expect(contained.borderImageSource).toBeUndefined();
    expect(contained.borderRadius).toBe("10px");
  });
});
