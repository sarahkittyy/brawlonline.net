import type { GameAssetManifest, GameAssetsState } from "@game_assets/types";
import { GAME_ASSET_BASE_URL } from "@game_assets/types";
import type { LauncherFont } from "@settings/types";
import log from "electron-log";
import { create } from "zustand";

import type { FrameCss, ThemeFrames, ThemePalette } from "./theme";
import { fallbackPalette } from "./theme";
import { gradientFromThemeColor, paletteFromThemeColor } from "./theme_color";
import { SYSTEM_FONT_STACK } from "./with_font";

/**
 * Builds the launcher's look from the game assets the user's own disc and SD
 * card provided (src/game_assets). Nothing here draws or invents graphics:
 *
 * - Fonts are Brawl's RFNT menu/title fonts converted to TrueType.
 * - Brawl's menu frames are greyscale masks the game tints at runtime. We tint
 *   them the same way (multiply) with colours sampled from P+'s own menu
 *   background gradient texture, so every colour also comes from the game.
 * - The page background is the gradient's dark middle colour with P+'s grid
 *   tile over it; the gradient itself is not drawn.
 *
 * Without a manifest the plain fallback from _variables.scss / theme.ts stays.
 *
 * A theme colour the player chose (Settings > Appearance > Theme Color, styles/theme_color.ts) replaces the
 * gradient's colours, with or without a manifest: without one only the colours change (no frames or fonts).
 */

export const assetUrl = (file: string) => `${GAME_ASSET_BASE_URL}${file.split("/").map(encodeURIComponent).join("/")}`;

const STYLE_ELEMENT_ID = "game-theme";
const MENU_FONT_FAMILY = "GameMenuFont";
const TITLE_FONT_FAMILY = "GameTitleFont";
const FRAME_KEYS = ["button", "buttonHover", "panel", "selected"] as const;
type FrameKey = (typeof FRAME_KEYS)[number];

/**
 * Manifest texture each frame is cut from. The hover frame is a brighter tint of the button plate. `selected` is the
 * character select's selected entry (MenSelchrEntryW01b), tinted like the hover plate: the sidebar's current page
 * (docs/design/launcher-redesign.md).
 */
const FRAME_TEXTURE: Record<FrameKey, string> = {
  button: "button",
  buttonHover: "button",
  panel: "panel",
  selected: "buttonSelected",
};

/**
 * CSS pixels per texel for each frame. MenCmn00 is the plate of Brawl's notice window
 * (MenCmnNotice0000_TopN), where its corners take about a tenth of the window's height. Drawn 1:1 on a
 * 36-45 px button its 7-texel black rim and 16-texel corners swamp the button, so buttons show it at
 * half size (a 3.5 px rim). The name-entry panel frame has thin insets and stays 1:1.
 */
export const FRAME_SCALE: Record<FrameKey, number> = { button: 0.5, buttonHover: 0.5, panel: 1, selected: 1 };

type RGB = [number, number, number];

/**
 * Button tint without P+'s gradient (a disc-only extraction, or the gradient failed to load): a neutral grey as
 * bright as P+'s teal (luminance ~0.49). The button mask's face is near white, and untinted it would leave the
 * light label unreadable.
 */
const NEUTRAL_FRAME_TINT: RGB = [125, 125, 125];

export const useGameAssets = create<{ state: GameAssetsState | null; setState: (s: GameAssetsState) => void }>(
  (set) => ({
    state: null,
    setState: (state) => set({ state }),
  }),
);

/** Stock icon URL for a character key from the manifest (e.g. "mario"), if extracted. */
export function useStockIconUrl(character: string | undefined): string | undefined {
  const manifest = useGameAssets((s) => s.state?.manifest);
  if (!character || !manifest) {
    return undefined;
  }
  const stock = manifest.stocks[character];
  return stock ? assetUrl(stock.file) : undefined;
}

/** Image URLs (tinted copies where needed) and colours derived from the manifest. */
export type PreparedTheme = {
  palette: ThemePalette | null;
  images: Partial<Record<string, string>>;
  /** Shade over the part of a framed Play button that is not filled yet (P+'s dark gradient middle). */
  progressTrack?: string;
};

export function frameCss(manifest: GameAssetManifest, key: FrameKey, imageUrl?: string): FrameCss | undefined {
  const tex = manifest.textures[FRAME_TEXTURE[key]];
  if (!tex) {
    return undefined;
  }
  const s = tex.slice ?? { top: 0, right: 0, bottom: 0, left: 0 };
  const px = (v: number) => `${Math.round(v * FRAME_SCALE[key] * 100) / 100}px`;
  return {
    source: `url("${imageUrl ?? assetUrl(tex.file)}")`,
    slice: `${s.top} ${s.right} ${s.bottom} ${s.left} fill`,
    width: `${px(s.top)} ${px(s.right)} ${px(s.bottom)} ${px(s.left)}`,
  };
}

/** A frame of a prepared theme, or none when its tinted image could not be made (never the untinted mask). */
function preparedFrameCss(manifest: GameAssetManifest, key: FrameKey, prepared?: PreparedTheme) {
  if (prepared && !prepared.images[key]) {
    return undefined;
  }
  return frameCss(manifest, key, prepared?.images[key]);
}

export function framesFromManifest(manifest: GameAssetManifest, prepared?: PreparedTheme): ThemeFrames {
  return {
    button: preparedFrameCss(manifest, "button", prepared),
    buttonHover: preparedFrameCss(manifest, "buttonHover", prepared),
    panel: preparedFrameCss(manifest, "panel", prepared),
    selected: preparedFrameCss(manifest, "selected", prepared),
  };
}

const FAMILY_PREFIX = "family:";

/** TF2 Build, carried by the launcher (styles/fonts.scss): the theme picker's third font. */
const TF2_FONT_FAMILY = "TF2 Build";

/** The stored font as one of its kinds (anything else is Brawl's own). */
export function launcherFontOf(value: unknown): LauncherFont {
  if (value === "system" || value === "tf2") {
    return value;
  }
  if (typeof value === "string" && value.startsWith(FAMILY_PREFIX) && customFontFamily(value as LauncherFont)) {
    return value as LauncherFont;
  }
  return "game";
}

/** The setting for an installed font the player picked (Pick Your Own). */
export const customLauncherFont = (family: string): LauncherFont => `${FAMILY_PREFIX}${family}`;

/** The installed font's family name of a Pick Your Own choice, else null. */
export function customFontFamily(font: LauncherFont): string | null {
  return font.startsWith(FAMILY_PREFIX) ? font.slice(FAMILY_PREFIX.length).trim() || null : null;
}

/** A family name as a CSS string: quoted, its quotes and backslashes escaped, control characters dropped. */
const cssFamily = (family: string) =>
  `"${family
    .replace(/\p{Cc}/gu, "")
    .replace(/\\/g, "\\\\")
    .replace(/"/g, '\\"')}"`;

/** The font a theme picker choice shows its sample ("Aa") in. */
export function launcherFontFamily(font: LauncherFont): string {
  const custom = customFontFamily(font);
  if (custom) {
    return `${cssFamily(custom)}, ${SYSTEM_FONT_STACK}`;
  }
  if (font === "tf2") {
    return `"${TF2_FONT_FAMILY}", ${SYSTEM_FONT_STACK}`;
  }
  return font === "game" ? `"${MENU_FONT_FAMILY}", ${SYSTEM_FONT_STACK}` : SYSTEM_FONT_STACK;
}

/**
 * The body and title font variables. The body follows the player's font (the theme picker's Aa choices): Game is
 * Brawl's menu font when the extraction has it, System none (with_font.ts), TF2 Build the launcher's copy of it, Pick
 * Your Own the installed font. The
 * titles (the sidebar's Brawl Online, page names, the changelog's versions: with_font.ts titleFont) are styled on
 * purpose and keep Brawl's title font whatever the player picks.
 */
function fontVars(font: LauncherFont, manifest: GameAssetManifest | null): string[] {
  const vars: string[] = [];
  const menuFont = manifest?.fonts.menuFont;
  const custom = customFontFamily(font);
  if (custom || font === "tf2") {
    vars.push(`--font-body: ${launcherFontFamily(font)};`);
  } else if (font === "game" && menuFont) {
    vars.push(`--font-body: "${MENU_FONT_FAMILY}", ${SYSTEM_FONT_STACK};`);
  }
  if (manifest?.fonts.titleFont ?? menuFont) {
    vars.push(`--font-title: "${TITLE_FONT_FAMILY}", ${SYSTEM_FONT_STACK};`);
  }
  return vars;
}

/**
 * CSS for fonts and asset variables; applied on :root. Brawl's fonts are declared whatever the player's font (the
 * picker's Game sample is drawn in the menu font); `font` decides the body text's font (fontVars).
 */
export function buildThemeCss(
  manifest: GameAssetManifest,
  prepared: PreparedTheme | null,
  font: LauncherFont = "game",
): string {
  const lines: string[] = [];
  const menuFont = manifest.fonts.menuFont;
  const titleFont = manifest.fonts.titleFont ?? menuFont;
  if (menuFont) {
    lines.push(`@font-face { font-family: "${MENU_FONT_FAMILY}"; src: url("${assetUrl(menuFont.file)}"); }`);
  }
  if (titleFont) {
    lines.push(`@font-face { font-family: "${TITLE_FONT_FAMILY}"; src: url("${assetUrl(titleFont.file)}"); }`);
  }

  const vars = fontVars(font, manifest);

  if (prepared) {
    // The gradient itself is not drawn (it hid controls at its bright top): the tile goes over the flat page colour.
    if (prepared.images.backgroundTile) {
      vars.push(`--theme-background: url("${prepared.images.backgroundTile}") repeat top left / 32px 32px;`);
    }
    for (const key of FRAME_KEYS) {
      const frame = preparedFrameCss(manifest, key, prepared);
      if (frame) {
        vars.push(`--theme-${key}-source: ${frame.source};`);
        vars.push(`--theme-${key}-slice: ${frame.slice};`);
        vars.push(`--theme-${key}-width: ${frame.width};`);
      }
    }
    if (prepared.images.buttonHover) {
      vars.push(`--theme-play-hover-opacity: 1;`);
    }
    if (prepared.images.cursor) {
      vars.push(`--theme-cursor-image: url("${prepared.images.cursor}");`);
    }
    if (prepared.progressTrack) {
      vars.push(`--theme-progress-track: ${prepared.progressTrack};`);
    }
    if (prepared.palette) {
      vars.push(...paletteVars(prepared.palette));
    }
  }
  lines.push(`:root { ${vars.join(" ")} }`);
  return lines.join("\n");
}

/** The CSS variables a palette sets (over _variables.scss's plain ones). */
export function paletteVars(p: ThemePalette): string[] {
  return [
    `--accent-primary: ${p.primary};`,
    `--accent-primary-bright: ${p.primary};`,
    `--accent-primary-dark: ${p.secondary};`,
    `--accent-primary-darker: ${p.secondary};`,
    `--accent-secondary: ${p.secondary};`,
    `--surface-0: ${p.backgroundPaper};`,
    `--surface-1: ${p.backgroundPaper};`,
    `--surface-2: ${p.backgroundDefault};`,
    `--surface-3: ${p.secondary};`,
    `--surface-4: ${p.primary};`,
    `--theme-page-background: ${p.backgroundDefault};`,
  ];
}

/** CSS for a theme colour without game assets: the plain look in its colours (and the player's font). */
export const buildPlainThemeCss = (palette: ThemePalette, font: LauncherFont = "game") =>
  `:root { ${[...paletteVars(palette), ...fontVars(font, null)].join(" ")} }`;

export function applyCss(css: string | null) {
  // The sidebar's current page wears the selected-entry frame only when the theme has one (sidebar.module.css).
  document.documentElement.toggleAttribute("data-game-frames", css?.includes("--theme-selected-source") ?? false);
  let el = document.getElementById(STYLE_ELEMENT_ID) as HTMLStyleElement | null;
  if (!css) {
    el?.remove();
    return;
  }
  if (!el) {
    el = document.createElement("style");
    el.id = STYLE_ELEMENT_ID;
    document.head.appendChild(el);
  }
  el.textContent = css;
}

/** Decoded textures' pixels by URL, read once: the theme colour picker re-tints the same few on every move. */
const decoded = new Map<string, Promise<ImageData | null>>();

/** A texture's pixels (shared: copy before changing them). */
function loadPixels(url: string): Promise<ImageData | null> {
  let pixels = decoded.get(url);
  if (!pixels) {
    pixels = (async () => {
      try {
        const img = new Image();
        img.crossOrigin = "anonymous";
        img.src = url;
        await img.decode();
        const canvas = document.createElement("canvas");
        canvas.width = img.naturalWidth;
        canvas.height = img.naturalHeight;
        const ctx = canvas.getContext("2d", { willReadFrequently: true });
        if (!ctx) {
          throw new Error("no 2d context");
        }
        ctx.drawImage(img, 0, 0);
        return ctx.getImageData(0, 0, canvas.width, canvas.height);
      } catch (err) {
        log.warn(`Could not load ${url}`, err);
        decoded.delete(url);
        return null;
      }
    })();
    decoded.set(url, pixels);
  }
  return pixels;
}

/** Tinted images by texture, colour and alpha: the cursor and grid tile are the same for every theme colour. */
const tinted = new Map<string, Promise<string | undefined>>();
const MAX_TINTED = 64;

/**
 * Multiplies a greyscale mask by a colour, as Brawl's TEV stage does for menu
 * frames. `alpha` scales the result's opacity.
 */
function tint(url: string, rgb: RGB, alpha = 1): Promise<string | undefined> {
  const key = `${url}|${rgb.join(",")}|${alpha}`;
  let image = tinted.get(key);
  if (!image) {
    image = tintUncached(url, rgb, alpha);
    if (tinted.size >= MAX_TINTED) {
      tinted.clear();
    }
    tinted.set(key, image);
    const forget = () => tinted.get(key) === image && tinted.delete(key);
    image.then((result) => result === undefined && forget()).catch(forget);
  }
  return image;
}

async function tintUncached(url: string, [r, g, b]: RGB, alpha: number): Promise<string | undefined> {
  const source = await loadPixels(url);
  if (!source) {
    return undefined;
  }
  const data = new ImageData(new Uint8ClampedArray(source.data), source.width, source.height);
  const px = data.data;
  for (let i = 0; i < px.length; i += 4) {
    px[i] = (px[i] * r) / 255;
    px[i + 1] = (px[i + 1] * g) / 255;
    px[i + 2] = (px[i + 2] * b) / 255;
    px[i + 3] = px[i + 3] * alpha;
  }
  const canvas = document.createElement("canvas");
  canvas.width = data.width;
  canvas.height = data.height;
  // Not on the GPU: it is only encoded, and a GPU canvas reads back for that.
  const ctx = canvas.getContext("2d", { willReadFrequently: true });
  if (!ctx) {
    return undefined;
  }
  ctx.putImageData(data, 0, 0);
  return canvas.toDataURL("image/png");
}

const clamp = (v: number) => Math.max(0, Math.min(255, Math.round(v)));
const hex = ([r, g, b]: RGB) => "#" + [r, g, b].map((v) => clamp(v).toString(16).padStart(2, "0")).join("");
const luminance = ([r, g, b]: RGB) => (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255;
/** Scales a colour so its luminance reaches `target` (keeps the hue; only for legibility). */
const toLuminance = (c: RGB, target: number): RGB => {
  const f = target / Math.max(luminance(c), 0.01);
  return [c[0] * f, c[1] * f, c[2] * f];
};

/** A modest lift for the highlighted plate: the light label must stay readable on it. */
const hoverTintOf = (c: RGB): RGB => toLuminance(c, Math.min(0.85, luminance(c) * 1.2));

/** Colours at the top, middle and bottom of the vertical gradient texture. */
async function sampleGradient(url: string): Promise<{ top: RGB; middle: RGB; bottom: RGB } | null> {
  const data = await loadPixels(url);
  if (!data) {
    return null;
  }
  const at = (y: number): RGB => {
    const i = (Math.min(data.height - 1, Math.max(0, y)) * data.width + Math.floor(data.width / 2)) * 4;
    return [data.data[i], data.data[i + 1], data.data[i + 2]];
  };
  return { top: at(0), middle: at(Math.floor(data.height / 2)), bottom: at(data.height - 1) };
}

/**
 * Palette from P+'s menu background gradient (teal, dark, blue in P+ 3.x): the
 * accent is its top colour, the secondary its bottom colour, the surfaces its
 * dark middle. A disc-only extraction has no gradient and keeps the neutral palette, with the button
 * frames tinted a neutral grey. A theme colour stands in for the gradient (theme_color.ts) with its own
 * palette, card or no card.
 */
export async function prepareTheme(
  manifest: GameAssetManifest,
  themeColor: string | null = null,
): Promise<PreparedTheme> {
  const images: PreparedTheme["images"] = {};
  const background = manifest.textures.background;
  const gradient = themeColor
    ? gradientFromThemeColor(themeColor)
    : background
    ? await sampleGradient(assetUrl(background.file))
    : null;

  let palette: ThemePalette | null = null;
  let frameTint = NEUTRAL_FRAME_TINT;
  let hoverTint = hoverTintOf(NEUTRAL_FRAME_TINT);
  let panelTint: RGB = [255, 255, 255];
  let progressTrack: string | undefined;
  if (gradient) {
    const accent = toLuminance(gradient.top, Math.max(luminance(gradient.top), 0.45));
    const secondary = toLuminance(gradient.bottom, Math.max(luminance(gradient.bottom), 0.4));
    palette = themeColor
      ? paletteFromThemeColor(themeColor)
      : {
          ...fallbackPalette,
          primary: hex(accent),
          secondary: hex(secondary),
          backgroundDefault: hex(gradient.middle),
          backgroundPaper: hex(toLuminance(gradient.middle, luminance(gradient.middle) * 0.7)),
        };
    frameTint = gradient.top;
    hoverTint = hoverTintOf(gradient.top);
    panelTint = gradient.bottom;
    const [r, g, b] = gradient.middle.map(clamp);
    progressTrack = `rgba(${r}, ${g}, ${b}, 0.7)`;
  }

  // [image key, manifest texture, tint, alpha]
  const tinted: Array<[string, string, RGB, number]> = [
    ["button", "button", frameTint, 1],
    ["buttonHover", "button", hoverTint, 1],
    ["panel", "panel", panelTint, 1],
    ["selected", "buttonSelected", hoverTint, 1],
    ["backgroundTile", "backgroundTile", [255, 255, 255], 0.12],
    ["cursor", "cursor", [255, 255, 255], 1],
  ];
  for (const [key, texture, color, alpha] of tinted) {
    const tex = manifest.textures[texture];
    if (tex) {
      // An untinted frame mask is a near-white plate under light text: better no frame than that.
      const isFrame = (FRAME_KEYS as readonly string[]).includes(key);
      images[key] = (await tint(assetUrl(tex.file), color, alpha)) ?? (isFrame ? undefined : assetUrl(tex.file));
    }
  }
  return { palette, images, progressTrack };
}
