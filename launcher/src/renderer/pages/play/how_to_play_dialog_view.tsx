import CheckBoxOutlineBlankRoundedIcon from "@mui/icons-material/CheckBoxOutlineBlankRounded";
import CheckBoxRoundedIcon from "@mui/icons-material/CheckBoxRounded";
import RadioButtonCheckedRoundedIcon from "@mui/icons-material/RadioButtonCheckedRounded";
import RadioButtonUncheckedRoundedIcon from "@mui/icons-material/RadioButtonUncheckedRounded";
import Button from "@mui/material/Button";
import Dialog from "@mui/material/Dialog";
import DialogActions from "@mui/material/DialogActions";
import DialogContent from "@mui/material/DialogContent";
import DialogTitle from "@mui/material/DialogTitle";
import { clsx } from "clsx";
import { useState } from "react";

import { GameSettingsMessages as Messages } from "@/pages/settings/game_settings/game_settings.messages";

import styles from "./how_to_play_dialog.module.css";

export type Way = "lowest" | "offline";

export const HowToPlayDialogView = ({
  open,
  initial = "lowest",
  initialOffline = true,
  onDone,
}: {
  open: boolean;
  initial?: Way;
  /** "Same delay offline" checked at first (the offline input delay's switch, on by default). */
  initialOffline?: boolean;
  onDone: (way: Way, offline: boolean) => void;
}) => {
  const [way, setWay] = useState<Way>(initial);
  const [offline, setOffline] = useState(initialOffline);
  const choice = (w: Way, label: string, tag?: string) => (
    <button
      type="button"
      role="radio"
      aria-checked={way === w}
      className={clsx(styles.choice, way === w && styles.on)}
      onClick={() => setWay(w)}
      data-testid={`how-to-play-${w}`}
    >
      {way === w ? (
        <RadioButtonCheckedRoundedIcon className={styles.radioOn} />
      ) : (
        <RadioButtonUncheckedRoundedIcon className={styles.radio} />
      )}
      <span className={styles.label}>{label}</span>
      {tag && <span className={styles.tag}>{tag}</span>}
    </button>
  );
  return (
    <Dialog open={open} maxWidth="xs" fullWidth={true} data-testid="how-to-play">
      <DialogTitle>{Messages.howToPlay()}</DialogTitle>
      <DialogContent>
        <div className={styles.choices} role="radiogroup">
          {choice("lowest", Messages.howToPlayLowest(), Messages.howToPlayRecommended())}
          {choice("offline", Messages.howToPlayOffline())}
        </div>
        <button
          type="button"
          role="checkbox"
          aria-checked={offline}
          className={clsx(styles.offline, offline && styles.offlineOn)}
          onClick={() => setOffline(!offline)}
          data-testid="how-to-play-offline-too"
        >
          {offline ? (
            <CheckBoxRoundedIcon className={styles.radioOn} />
          ) : (
            <CheckBoxOutlineBlankRoundedIcon className={styles.radio} />
          )}
          <span className={styles.label}>{Messages.howToPlayOfflineToo()}</span>
        </button>
      </DialogContent>
      <DialogActions className={styles.actions}>
        <span className={styles.later}>{Messages.howToPlayLater()}</span>
        <Button variant="contained" onClick={() => onDone(way, offline)} data-testid="how-to-play-ok">
          {Messages.howToPlayOk()}
        </Button>
      </DialogActions>
    </Dialog>
  );
};
