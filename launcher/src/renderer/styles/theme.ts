import Fade from "@mui/material/Fade";
import type { Theme } from "@mui/material/styles";
import { createTheme } from "@mui/material/styles";

import { bodyFont, titleFont } from "./with_font";

/**
 * Colours the MUI theme needs as real values (it computes contrast and hover
 * shades from them). The fallback is neutral grey; with game assets loaded the
 * values are sampled from the extracted Brawl menu textures (game_theme.ts).
 */
export type ThemePalette = {
  primary: string;
  secondary: string;
  backgroundDefault: string;
  backgroundPaper: string;
  textPrimary: string;
  textSecondary: string;
};

export const fallbackPalette: ThemePalette = {
  primary: "#d0d0d0",
  secondary: "#bdbdbd",
  backgroundDefault: "#262626",
  backgroundPaper: "#1f1f1f",
  textPrimary: "#e9e9e9",
  textSecondary: "#b4b4b4",
};

/** Nine-slice frames from the game, as CSS values ready for `border-image`. */
export type ThemeFrames = {
  button?: FrameCss;
  /** The same plate as `button`, tinted brighter: Brawl highlights a menu plate by recolouring it. */
  buttonHover?: FrameCss;
  panel?: FrameCss;
  /** The sidebar's current page (MenSelchrEntryW01b), tinted like `buttonHover`. */
  selected?: FrameCss;
};

export type FrameCss = {
  /** `url("game-asset://cache/...")` */
  source: string;
  /** `border-image-slice` in source pixels, e.g. "12 20 12 20 fill" */
  slice: string;
  /**
   * `border-width` / `border-image-width` in CSS pixels, e.g. "6px 10px 6px 10px" (the slice times the
   * frame's display scale). Both must be equal: a thinner border lets the padding-box background show
   * through the frame's transparent corners, a different width between states makes the element jump.
   */
  width: string;
};

/**
 * A frame's image as the `--theme-<key>-source` variable game_theme.tsx sets, this theme's image if unset: the
 * theme colour picker re-tints the frames through the variable as it moves and rebuilds this theme only when
 * it stops (game_theme_provider.tsx), so framed buttons and dialogs follow the wheel without a re-render.
 */
const frameSource = (key: keyof ThemeFrames, frame: FrameCss) => `var(--theme-${key}-source, ${frame.source})`;

const frameStyles = (key: keyof ThemeFrames, frame: FrameCss) => ({
  borderStyle: "solid",
  borderColor: "transparent",
  borderWidth: frame.width,
  borderImageSource: frameSource(key, frame),
  borderImageSlice: frame.slice,
  borderImageWidth: frame.width,
  borderImageRepeat: "stretch",
  backgroundColor: "transparent",
  backgroundClip: "padding-box",
});

export function createAppTheme(palette: ThemePalette = fallbackPalette, frames: ThemeFrames = {}): Theme {
  const theme = createTheme({
    palette: {
      mode: "dark",
      text: {
        primary: palette.textPrimary,
        secondary: palette.textSecondary,
      },
      primary: {
        main: palette.primary,
      },
      secondary: {
        main: palette.secondary,
      },
      divider: "rgba(255,255,255)",
      background: {
        paper: palette.backgroundPaper,
        default: palette.backgroundDefault,
      },
    },
    typography: {
      fontFamily: bodyFont,
      fontSize: 16,
      h1: { fontFamily: titleFont },
      h2: { fontFamily: titleFont },
      h3: { fontFamily: titleFont },
      h4: { fontFamily: titleFont },
      h5: { fontFamily: titleFont },
      h6: { fontFamily: titleFont },
      caption: {
        opacity: 0.6,
      },
    },
  });
  return addOverrides(theme, palette, frames);
}

const addOverrides = (theme: Theme, palette: ThemePalette, frames: ThemeFrames) => {
  // The frame's border replaces MUI's vertical padding, so a framed button keeps about MUI's height.
  const containedButton = frames.button
    ? {
        ...frameStyles("button", frames.button),
        borderRadius: 0,
        boxShadow: "none",
        padding: "0 8px",
        color: palette.textPrimary,
        textShadow: "0 1px 0 rgba(0, 0, 0, 0.6)",
        // Hover only swaps the image: same slice and width, so the button keeps its size.
        "&:hover": {
          borderImageSource: frames.buttonHover
            ? frameSource("buttonHover", frames.buttonHover)
            : frameSource("button", frames.button),
          backgroundColor: "transparent",
          boxShadow: "none",
        },
        "&.Mui-disabled": { opacity: 0.5, color: palette.textSecondary },
      }
    : {};
  const panelPaper = frames.panel ? { ...frameStyles("panel", frames.panel), borderRadius: 0 } : {};

  return createTheme({
    ...theme,
    components: {
      MuiTooltip: {
        defaultProps: {
          arrow: true,
          // A tooltip closes as the pointer leaves its button and lets the pointer through: kept open under the
          // pointer, it covered the next row of a list. One with something to click sets this to false (a mod's
          // credits, a profile card's stream).
          disableInteractive: true,
          disableFocusListener: true,
          TransitionComponent: Fade,
          TransitionProps: {
            timeout: { enter: 150, exit: 80 },
            easing: {
              enter: "cubic-bezier(0.22, 0.61, 0.36, 1)",
              exit: "cubic-bezier(0.3, 0, 0.8, 0.15)",
            },
          },
        },
        styleOverrides: {
          arrow: {
            color: palette.textPrimary,
          },
          tooltip: {
            backgroundColor: palette.textPrimary,
            color: palette.backgroundPaper,
            boxShadow: theme.shadows[1],
            fontSize: 13,
          },
        },
      },
      MuiTextField: {
        defaultProps: {
          variant: "filled",
          fullWidth: true,
          size: "small",
        },
      },
      MuiRadio: {
        defaultProps: {
          color: "primary",
        },
      },
      // Overlays float over the page (docs/design/depth-and-motion.md, level 3).
      MuiPopover: {
        styleOverrides: {
          paper: { boxShadow: "var(--overlay-shadow)" },
        },
      },
      MuiMenu: {
        styleOverrides: {
          paper: { boxShadow: "var(--overlay-shadow)" },
        },
      },
      MuiIconButton: {
        styleOverrides: {
          root: {
            transition: [
              "background-color var(--dur-hover) var(--ease-standard)",
              "color var(--dur-hover) var(--ease-standard)",
              "transform var(--dur-press) var(--ease-standard)",
            ].join(", "),
            // Pressed, it gives a little.
            "&:active:not(.Mui-disabled)": { transform: "scale(0.97)" },
          },
        },
      },
      MuiPaper: {
        styleOverrides: {
          root: {
            borderStyle: "solid",
            borderWidth: "1px",
            borderColor: "transparent",
          },
          rounded: {
            borderRadius: "10px",
            overflow: "hidden",
          },
        },
      },
      MuiDialog: {
        styleOverrides: {
          paper: panelPaper,
        },
      },
      MuiTableCell: {
        styleOverrides: {
          root: {
            borderBottomColor: "#1E1F25",
          },
        },
      },
      MuiInputLabel: {
        styleOverrides: {
          root: {
            color: "#dddddd",
            "&.Mui-focused": {
              color: "#ffffff",
            },
          },
        },
      },
      MuiListItemIcon: {
        styleOverrides: {
          root: {
            minWidth: "initial",
          },
        },
      },
      MuiMenuItem: {
        styleOverrides: {
          root: {
            "&.Mui-selected": {
              backgroundColor: "rgba(255, 255, 255, 0.16)",
            },
            "&.Mui-selected:hover": {
              backgroundColor: "rgba(255, 255, 255, 0.16)",
            },
          },
        },
      },
      MuiListItem: {
        styleOverrides: {
          root: {
            "&.Mui-selected": {
              backgroundColor: "rgba(255, 255, 255, 0.16)",
            },
            "&.Mui-selected:hover": {
              backgroundColor: "rgba(255, 255, 255, 0.16)",
            },
          },
        },
      },
      MuiButtonBase: {
        styleOverrides: {
          root: {
            fontFamily: bodyFont,
          },
        },
      },
      MuiButton: {
        styleOverrides: {
          root: {
            borderRadius: "10px",
            // Pressed buttons give a little (styles/_depth_motion.scss); MUI's own colour fades keep running.
            transition: [
              "background-color var(--dur-hover) var(--ease-standard)",
              "border-color var(--dur-hover) var(--ease-standard)",
              "color var(--dur-hover) var(--ease-standard)",
              "filter var(--dur-hover) var(--ease-standard)",
              "transform var(--dur-press) var(--ease-standard)",
            ].join(", "),
            // Pressed, it gives a little.
            "&:active:not(.Mui-disabled)": { transform: "scale(0.97)" },
          },
          contained: {
            fontWeight: 700,
            textTransform: "initial",
            borderRadius: "10px",
            ...containedButton,
          },
          // With game frames, labels are light like Brawl's menu keys (MUI would pick contrast text).
          containedPrimary: frames.button ? { color: palette.textPrimary, "&:hover": { color: "#ffffff" } } : {},
          containedSecondary: frames.button ? { color: palette.textPrimary, "&:hover": { color: "#ffffff" } } : {},
          outlined: {
            textTransform: "initial",
            borderRadius: "10px",
          },
        },
      },
    },
  });
};

/** The fallback theme, used before the game assets load and when there are none. */
export const fallbackTheme = createAppTheme();
