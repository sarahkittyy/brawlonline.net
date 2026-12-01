import { css } from "@emotion/react";
import Button from "@mui/material/Button";
import Dialog from "@mui/material/Dialog";
import DialogActions from "@mui/material/DialogActions";
import DialogContent from "@mui/material/DialogContent";
import DialogTitle from "@mui/material/DialogTitle";
import Tooltip from "@mui/material/Tooltip";
import Typography from "@mui/material/Typography";
import React from "react";

import { Toggle } from "@/components/form/toggle";
import { useDolphinStore } from "@/lib/dolphin/use_dolphin_store";
import { useDisableScreenShake, useRedFlashLCancel } from "@/lib/hooks/use_settings";

import { SettingItem } from "../setting_item_section";
import { GameSettingsMessages as Messages } from "./game_settings.messages";

/** One switch of the list: off to change while a Dolphin that plays or watches games is open (the
 * game reads it as it starts). */
const CodeToggle = ({
  label,
  description,
  value,
  onChange,
  locked,
}: {
  label: string;
  description: string;
  value: boolean;
  onChange: (value: boolean) => void;
  locked: boolean;
}) => (
  <Tooltip title={locked ? Messages.closeDolphinToChange() : ""} placement="bottom-start">
    <div
      css={css`
        padding: 8px 0;
      `}
    >
      <Toggle value={value} onChange={onChange} label={label} description={description} disabled={locked} />
    </div>
  </Tooltip>
);

/**
 * Settings > Game > Gecko Codes (Sarah's board, 2026-11-30): a list of switches, each a change to
 * what this player's game shows, off by default. Internally each is a plugin feature behind one bit
 * of LOCAL.codes, not a code line (docs/game-code.md, Gecko Codes): a player with any of them on
 * plays online against anyone.
 */
export const GeckoCodesSetting = () => {
  const [open, setOpen] = React.useState(false);
  const [disableScreenShake, setDisableScreenShake] = useDisableScreenShake();
  const [redFlashLCancel, setRedFlashLCancel] = useRedFlashLCancel();
  const netplayDolphinOpen = useDolphinStore((store) => store.netplayOpened);
  const playbackDolphinOpen = useDolphinStore((store) => store.playbackOpened);
  const locked = netplayDolphinOpen || playbackDolphinOpen;

  return (
    <SettingItem>
      {/* Laid out like Input Display: the name on the left, the button on the right. */}
      <div
        css={css`
          display: flex;
          align-items: center;
          justify-content: space-between;
          gap: 10px;
        `}
      >
        <Typography>{Messages.geckoCodes()}</Typography>
        <Button
          variant="outlined"
          color="secondary"
          onClick={() => setOpen(true)}
          css={css`
            min-width: 140px;
            margin-right: 12px;
            text-transform: none;
          `}
        >
          {Messages.inputDisplayCustomize()}
        </Button>
      </div>
      <Dialog open={open} onClose={() => setOpen(false)} maxWidth="sm" fullWidth={true}>
        <DialogTitle>{Messages.geckoCodes()}</DialogTitle>
        <DialogContent>
          <CodeToggle
            label={Messages.disableScreenShake()}
            description={Messages.disableScreenShakeDescription()}
            value={disableScreenShake}
            onChange={(checked) => setDisableScreenShake(checked)}
            locked={locked}
          />
          {/* Only the netplay Dolphin's games flash: the playback Dolphin never reads it. */}
          <CodeToggle
            label={Messages.redFlashLCancel()}
            description={Messages.redFlashLCancelDescription()}
            value={redFlashLCancel}
            onChange={(checked) => setRedFlashLCancel(checked)}
            locked={netplayDolphinOpen}
          />
        </DialogContent>
        <DialogActions>
          <Button onClick={() => setOpen(false)} color="secondary">
            {Messages.geckoCodesClose()}
          </Button>
        </DialogActions>
      </Dialog>
    </SettingItem>
  );
};
