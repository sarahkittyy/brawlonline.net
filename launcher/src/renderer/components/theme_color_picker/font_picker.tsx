import SearchRoundedIcon from "@mui/icons-material/SearchRounded";
import CircularProgress from "@mui/material/CircularProgress";
import InputAdornment from "@mui/material/InputAdornment";
import Popover from "@mui/material/Popover";
import TextField from "@mui/material/TextField";
import Tooltip from "@mui/material/Tooltip";
import type { LauncherFont } from "@settings/types";
import { clsx } from "clsx";
import log from "electron-log";
import React from "react";

import { customFontFamily, customLauncherFont, launcherFontFamily } from "@/styles/game_theme";

import { ThemeColorPickerMessages as Messages } from "./theme_color_picker.messages";
import styles from "./theme_color_picker.module.css";

/**
 * The installed fonts, asked for once (the app reads them once a run too). Any failure is an empty list, asked
 * again at the next open: a call that throws (an app without the endpoint, as a page newer than its app) must not
 * leave the list loading.
 */
let systemFonts: Promise<string[]> | null = null;
export function loadSystemFonts(): Promise<string[]> {
  if (!systemFonts) {
    systemFonts = Promise.resolve()
      .then(() => window.launcher.common.listSystemFonts())
      .then((families) => (Array.isArray(families) ? families : []))
      .catch((err: unknown) => {
        log.error("Could not list the installed fonts", err);
        systemFonts = null;
        return [];
      });
  }
  return systemFonts;
}

type PickYourOwnFontProps = {
  /** The font shown now (the picker's draft or the setting). */
  font: LauncherFont;
  onPick: (font: LauncherFont) => void;
  /** Told when the list opens and closes: Escape closes the list then, not the whole picker. */
  onOpenChange: (open: boolean) => void;
};

/**
 * The theme picker's third font button, Pick Your Own: an "Aa" in the installed font the player picked, which
 * opens a list of every installed font, each name drawn in its font, with a search box over it.
 */
export const PickYourOwnFont = ({ font, onPick, onOpenChange }: PickYourOwnFontProps) => {
  const [anchor, setAnchor] = React.useState<HTMLElement | null>(null);
  const [families, setFamilies] = React.useState<string[] | null>(null);
  const [query, setQuery] = React.useState("");
  const custom = customFontFamily(font);

  const open = (el: HTMLElement) => {
    setAnchor(el);
    setQuery("");
    onOpenChange(true);
    void loadSystemFonts().then(setFamilies);
  };
  const close = () => {
    setAnchor(null);
    onOpenChange(false);
  };

  const shown = React.useMemo(() => {
    const q = query.trim().toLowerCase();
    return (families ?? []).filter((f) => !q || f.toLowerCase().includes(q));
  }, [families, query]);

  // The picked font in view when the list opens.
  const selectedRef = React.useCallback((el: HTMLLIElement | null) => el?.scrollIntoView?.({ block: "center" }), []);

  return (
    <>
      <Tooltip title={custom ? `${Messages.pickYourOwn()}: ${custom}` : Messages.pickYourOwn()}>
        <button
          type="button"
          role="radio"
          aria-checked={custom !== null}
          aria-haspopup="listbox"
          aria-label={Messages.pickYourOwn()}
          className={clsx(styles.font, custom !== null && styles.fontOn)}
          style={{ fontFamily: launcherFontFamily(custom ? font : "system") }}
          onClick={(e) => open(e.currentTarget)}
        >
          Aa
        </button>
      </Tooltip>
      <Popover
        open={anchor !== null}
        anchorEl={anchor}
        onClose={close}
        anchorOrigin={{ vertical: "bottom", horizontal: "right" }}
        transformOrigin={{ vertical: "top", horizontal: "right" }}
        // Over the picker's backdrop (z-index 1400).
        sx={{ zIndex: 1500 }}
        slotProps={{ paper: { className: styles.fontMenu } }}
      >
        <TextField
          size="small"
          hiddenLabel={true}
          autoFocus={true}
          placeholder={Messages.search()}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          inputProps={{ spellCheck: false, autoComplete: "off", "aria-label": Messages.search() }}
          InputProps={{
            startAdornment: (
              <InputAdornment position="start">
                <SearchRoundedIcon fontSize="small" />
              </InputAdornment>
            ),
          }}
          onKeyDown={(e) => {
            if (e.key === "Enter" && shown.length > 0) {
              onPick(customLauncherFont(shown[0]));
              close();
            }
          }}
        />
        {families === null ? (
          <div className={styles.fontMenuLoading}>
            <CircularProgress size={24} />
          </div>
        ) : (
          <ul className={styles.fontList} role="listbox" aria-label={Messages.pickYourOwn()}>
            {shown.map((family) => (
              <li
                key={family}
                ref={family === custom ? selectedRef : undefined}
                role="option"
                aria-selected={family === custom}
                className={clsx(styles.fontOption, family === custom && styles.fontOptionOn)}
                style={{ fontFamily: launcherFontFamily(customLauncherFont(family)) }}
                onClick={() => {
                  onPick(customLauncherFont(family));
                  close();
                }}
              >
                {family}
              </li>
            ))}
          </ul>
        )}
      </Popover>
    </>
  );
};
