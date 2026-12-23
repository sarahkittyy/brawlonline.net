import AutoFixHighIcon from "@mui/icons-material/AutoFixHigh";
import CheckIcon from "@mui/icons-material/Check";
import CloseIcon from "@mui/icons-material/Close";
import IconButton from "@mui/material/IconButton";
import Switch from "@mui/material/Switch";
import Tooltip from "@mui/material/Tooltip";
import type { LibrarySkin } from "@skins/types";
import { clsx } from "clsx";
import { useEffect, useState } from "react";

import { ProgressRing } from "@/components/progress_ring/progress_ring";

import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";
import type { PictureArt } from "./use_auto_art";
import { missingArt } from "./use_picture_art";

/** How long the button says that no art is missing. */
const TICK_MS = 1500;

/**
 * Downloaded's button that makes the art `listed` came without, or cancels it, and the switch that does it by itself.
 * With none missing a click answers with a tick.
 */
export const GenerateArt = ({ listed, art }: { listed: LibrarySkin[]; art: PictureArt }) => {
  const [ticked, setTicked] = useState(false);
  useEffect(() => {
    const timer = ticked ? setTimeout(() => setTicked(false), TICK_MS) : undefined;
    return () => clearTimeout(timer);
  }, [ticked]);

  const making = art.progress !== undefined && listed.some((s) => art.making[s.sha256]);
  const percent = making ? Math.floor((art.progress ?? 0) * 100) : 0;
  const click = () => {
    if (making) {
      art.cancelAll();
      return;
    }
    const without = listed.filter((s) => !art.making[s.sha256] && missingArt(s).length > 0);
    art.makeMissing(without);
    setTicked(without.length === 0);
  };
  return (
    <span className={styles.art}>
      <Tooltip title={making ? `${Messages.generateMissing()} ${percent}%` : Messages.generateMissing()}>
        <IconButton
          size="small"
          className={clsx(styles.filterIcon, styles.artButton, making && styles.artMaking)}
          aria-label={making ? Messages.cancel() : Messages.generateMissing()}
          onClick={click}
          data-testid="skins-generate"
        >
          {/* (It turns until the first is made: the game has to start.) */}
          {making && <ProgressRing value={percent || undefined} size="100%" />}
          {making ? (
            <CloseIcon fontSize="small" />
          ) : ticked ? (
            <CheckIcon fontSize="small" color="success" data-testid="skins-generate-none" />
          ) : (
            <AutoFixHighIcon fontSize="small" />
          )}
        </IconButton>
      </Tooltip>
      <Tooltip title={Messages.autoGenerate()}>
        <label className={styles.artAuto}>
          {Messages.auto()}
          <Switch
            size="small"
            checked={art.auto}
            onChange={(_, on) => art.setAuto(on)}
            inputProps={{ "aria-label": Messages.autoGenerate() }}
            data-testid="skins-generate-auto"
          />
        </label>
      </Tooltip>
    </span>
  );
};
