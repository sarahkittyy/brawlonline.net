import VolumeOffIcon from "@mui/icons-material/VolumeOff";
import VolumeUpIcon from "@mui/icons-material/VolumeUp";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";

import { SkinsPageMessages as Messages } from "./skins_page.messages";

type Props = {
  muted: boolean;
  disabled: boolean;
  onClick: () => void;
};

export const VoiceButton = ({ muted, disabled, onClick }: Props) => {
  const label = muted ? Messages.enableVoice() : Messages.disableVoice();
  return (
    <Tooltip title={disabled ? Messages.voicePplusOnly() : label}>
      <span>
        <IconButton size="small" aria-label={label} disabled={disabled} onClick={onClick}>
          {muted ? <VolumeOffIcon fontSize="small" /> : <VolumeUpIcon fontSize="small" />}
        </IconButton>
      </span>
    </Tooltip>
  );
};
