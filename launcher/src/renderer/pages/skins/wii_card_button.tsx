import SdCardOutlinedIcon from "@mui/icons-material/SdCardOutlined";
import Alert from "@mui/material/Alert";
import Button from "@mui/material/Button";
import Dialog from "@mui/material/Dialog";
import DialogActions from "@mui/material/DialogActions";
import DialogContent from "@mui/material/DialogContent";
import DialogTitle from "@mui/material/DialogTitle";
import LinearProgress from "@mui/material/LinearProgress";
import Switch from "@mui/material/Switch";
import type { WiiCardAbout, WiiCardMade } from "@wii_card/types";
import { useEffect, useState } from "react";

import { errorText } from "./refusal";
import { SkinsPageMessages as Messages } from "./skins_page.messages";
import page from "./skins_page.module.css";
import styles from "./wii_card_button.module.css";

type RowProps = { label: string; note?: string; on: boolean; disabled: boolean; onChange: (on: boolean) => void };

const Row = ({ label, note, on, disabled, onChange }: RowProps) => (
  <label className={styles.row}>
    <span>
      {label}
      {note && <span className={styles.note}>{note}</span>}
    </span>
    <Switch checked={on} disabled={disabled} onChange={(e) => onChange(e.target.checked)} />
  </label>
);

/**
 * Makes a Project+ SD card for a real Wii (docs/wii.md) with the player's skins, stages and music: with Brawl Online
 * or without, with less input lag or Project+'s own.
 */
export const WiiCardButton = () => {
  const [open, setOpen] = useState(false);
  const [about, setAbout] = useState<WiiCardAbout | null>(null);
  const [online, setOnline] = useState(true);
  const [lessLag, setLessLag] = useState(true);
  /** 0 to 1 while one is being made. */
  const [progress, setProgress] = useState<number | null>(null);
  const [made, setMade] = useState<WiiCardMade | null>(null);
  const [error, setError] = useState<string | null>(null);
  const making = progress !== null;
  const available = Boolean(about?.version);

  useEffect(() => window.launcher.wiiCard.onProgress((now) => setProgress((was) => (was === null ? was : now))), []);

  const show = () => {
    setOpen(true);
    if (!making) {
      setMade(null);
      setError(null);
      void window.launcher.wiiCard.about().then(setAbout, () => setAbout({ version: null, code: null }));
    }
  };

  const make = async () => {
    const picked = await window.launcher.common.showOpenDialog({ properties: ["openDirectory"] });
    if (picked.canceled) {
      return;
    }
    setMade(null);
    setError(null);
    setProgress(0);
    try {
      const options = { online: online && available, lessLag, folder: picked.filePaths[0] };
      setMade(await window.launcher.wiiCard.make(options));
    } catch (e) {
      setError(errorText(e as Error));
    } finally {
      setProgress(null);
    }
  };

  const onlineNote = !about ? undefined : !available ? Messages.wiiSoon() : about.code ?? undefined;
  return (
    <>
      <Button
        size="small"
        variant="outlined"
        className={page.headButton}
        startIcon={<SdCardOutlinedIcon />}
        onClick={show}
        data-testid="wii-card"
      >
        {Messages.wiiCard()}
      </Button>
      <Dialog open={open} onClose={() => setOpen(false)} fullWidth={true} maxWidth="xs">
        <DialogTitle>{Messages.wiiCard()}</DialogTitle>
        <DialogContent>
          <p className={styles.text}>{Messages.wiiAbout()}</p>
          <Row
            label={Messages.wiiOnline()}
            note={onlineNote}
            on={online && available}
            disabled={making || !available}
            onChange={setOnline}
          />
          <Row label={Messages.wiiLessLag()} on={lessLag} disabled={making} onChange={setLessLag} />
          {making && <LinearProgress variant="determinate" value={progress * 100} className={styles.progress} />}
          {error && <Alert severity="warning">{error}</Alert>}
          {made && (
            <Alert
              severity="success"
              action={
                <Button color="inherit" size="small" onClick={() => void window.launcher.shell.openPath(made.folder)}>
                  {Messages.openFolder()}
                </Button>
              }
            >
              {Messages.wiiMade(made.skins)}
              {made.leftOut.length > 0 && <div>{Messages.wiiLeftOut(made.leftOut)}</div>}
            </Alert>
          )}
        </DialogContent>
        <DialogActions>
          {making ? (
            <Button color="secondary" onClick={() => void window.launcher.wiiCard.cancel()}>
              {Messages.cancel()}
            </Button>
          ) : (
            <Button disabled={!about} onClick={() => void make()}>
              {Messages.wiiChoose()}
            </Button>
          )}
        </DialogActions>
      </Dialog>
    </>
  );
};
