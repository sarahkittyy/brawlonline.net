// Settings > Game > Skins (docs/design/skins-sync.md): whether catalog skins are fetched and shown, how much the
// launcher keeps of them, and emptying that.
import CheckroomOutlinedIcon from "@mui/icons-material/CheckroomOutlined";
import StorageOutlinedIcon from "@mui/icons-material/StorageOutlined";
import React, { useCallback, useEffect, useState } from "react";

import { CreateAppMessages } from "@/app/create.messages";
import { useDolphinStore } from "@/lib/dolphin/use_dolphin_store";
import { useShowOthersSkins, useSkinsCacheMb } from "@/lib/hooks/use_settings";

import { ModsMessages } from "../../home/mods/mods.messages";
import { GameSettingsMessages } from "../game_settings/game_settings.messages";
import { SettingButton, SettingGroup, SettingRow, SettingSlider, SettingToggle } from "../settings_kit";
import { SkinsSettingsMessages as Messages } from "./skins_settings.messages";

const MIN_MB = 50;
const MAX_MB = 2000;
const STEP_MB = 50;
const MB = 1024 * 1024;

/** Skins: Show Skins, the cache's size (what is used of it) and Clear. */
export const SkinsGroup = React.memo(function SkinsGroup() {
  const [show, setShow] = useShowOthersSkins();
  const [cacheMb, setCacheMb] = useSkinsCacheMb();
  const [dragging, setDragging] = useState(cacheMb);
  const [used, setUsed] = useState(0);
  const [clearing, setClearing] = useState(false);
  const netplayDolphinOpen = useDolphinStore((store) => store.netplayOpened);
  useEffect(() => setDragging(cacheMb), [cacheMb]);

  const refresh = useCallback(() => {
    void window.launcher.skins.cacheState().then((s) => setUsed(s.used));
  }, []);
  useEffect(() => {
    refresh();
    const timer = window.setInterval(refresh, 5000);
    return () => window.clearInterval(timer);
  }, [refresh]);

  const clear = () => {
    setClearing(true);
    void window.launcher.skins
      .clearCache()
      .then((s) => setUsed(s.used))
      .finally(() => setClearing(false));
  };

  return (
    <SettingGroup title={CreateAppMessages.skins()}>
      <SettingToggle
        value={show}
        onChange={(checked) => void setShow(checked)}
        icon={<CheckroomOutlinedIcon />}
        label={Messages.showSkins()}
      />
      <SettingRow icon={<StorageOutlinedIcon />} label={Messages.skinCache()}>
        <SettingSlider
          text={`${Math.round(used / MB)} / ${dragging} MB`}
          aria-label={Messages.skinCache()}
          value={dragging}
          min={MIN_MB}
          max={MAX_MB}
          step={STEP_MB}
          onChange={(_, v) => setDragging(v as number)}
          onChangeCommitted={(_, v) => void setCacheMb(v as number)}
        />
        <SettingButton
          busy={clearing}
          disabled={clearing || netplayDolphinOpen || used === 0}
          title={netplayDolphinOpen ? GameSettingsMessages.closeDolphinToChange() : undefined}
          onClick={clear}
        >
          {ModsMessages.clear()}
        </SettingButton>
      </SettingRow>
    </SettingGroup>
  );
});
