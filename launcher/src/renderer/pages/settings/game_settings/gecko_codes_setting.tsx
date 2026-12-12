import FlareOutlinedIcon from "@mui/icons-material/FlareOutlined";
import VibrationOutlinedIcon from "@mui/icons-material/VibrationOutlined";
import React from "react";

import { useDolphinStore } from "@/lib/dolphin/use_dolphin_store";
import { useDisableScreenShake, useRedFlashLCancel } from "@/lib/hooks/use_settings";

import { SettingGroup, SettingToggle } from "../settings_kit";
import { GameSettingsMessages as Messages } from "./game_settings.messages";

/**
 * Settings > Game > Gecko Codes (Sarah's board, 2026-11-30): a group of switches, each a change to
 * what this player's game shows, off by default. Internally each is a plugin feature behind one bit
 * of LOCAL.codes, not a code line (docs/game-code.md, Gecko Codes): a player with any of them on
 * plays online against anyone. Each is off to change while a Dolphin that reads it is open (the game
 * reads it as it starts).
 */
export const GeckoCodesGroup = React.memo(() => {
  const [disableScreenShake, setDisableScreenShake] = useDisableScreenShake();
  const [redFlashLCancel, setRedFlashLCancel] = useRedFlashLCancel();
  const netplayDolphinOpen = useDolphinStore((store) => store.netplayOpened);
  const playbackDolphinOpen = useDolphinStore((store) => store.playbackOpened);
  const locked = netplayDolphinOpen || playbackDolphinOpen;

  return (
    <SettingGroup title={Messages.geckoCodes()}>
      <SettingToggle
        icon={<VibrationOutlinedIcon />}
        label={Messages.disableScreenShake()}
        value={disableScreenShake}
        onChange={(checked) => void setDisableScreenShake(checked)}
        disabled={locked}
        tooltip={locked ? Messages.closeDolphinToChange() : undefined}
      />
      {/* Only the netplay Dolphin's games flash: the playback Dolphin never reads it. */}
      <SettingToggle
        icon={<FlareOutlinedIcon />}
        label={Messages.redFlashLCancel()}
        value={redFlashLCancel}
        onChange={(checked) => void setRedFlashLCancel(checked)}
        disabled={netplayDolphinOpen}
        tooltip={netplayDolphinOpen ? Messages.closeDolphinToChange() : undefined}
      />
    </SettingGroup>
  );
});
