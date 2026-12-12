import FolderOpenOutlinedIcon from "@mui/icons-material/FolderOpenOutlined";
import VideoLibraryOutlinedIcon from "@mui/icons-material/VideoLibraryOutlined";
import Tooltip from "@mui/material/Tooltip";
import React from "react";

import { useDolphinStore } from "@/lib/dolphin/use_dolphin_store";
import { useExtraSlpPaths, useRootSlpPath } from "@/lib/hooks/use_settings";

import { SettingsCreateMessages } from "../create.messages";
import { SettingActions, SettingButton, SettingGroup, SettingPath, SettingRow } from "../settings_kit";
import { ExtraReplayFolders } from "./extra_replay_folders";
import { NetplayReplayToggles } from "./netplay_replay_toggle";
import { ReplaySettingsMessages as Messages } from "./replay_settings.messages";

/**
 * Settings > Replays > Replays: whether online games are saved, and a button that opens the folder they are saved in
 * (its path on hover). Which folder that is is set under Folders.
 */
export const ReplaysGroup = React.memo(() => {
  const [localReplayDir] = useRootSlpPath();
  return (
    <SettingGroup title={SettingsCreateMessages.replays()}>
      <NetplayReplayToggles />
      {localReplayDir && (
        <SettingActions>
          <Tooltip title={localReplayDir}>
            <SettingButton
              startIcon={<FolderOpenOutlinedIcon />}
              onClick={() => void window.electron.shell.openPath(localReplayDir)}
            >
              {Messages.openFolder()}
            </SettingButton>
          </Tooltip>
        </SettingActions>
      )}
    </SettingGroup>
  );
});

/** Settings > App Settings > Folders: the folder replays are saved to. */
export const ReplayFolderSetting = () => {
  const [localReplayDir, setLocalReplayDir] = useRootSlpPath();
  const netplayDolphinOpen = useDolphinStore((store) => store.netplayOpened);
  return (
    <SettingRow icon={<VideoLibraryOutlinedIcon />} label={Messages.rootSlpFolder()}>
      <SettingPath
        disabled={netplayDolphinOpen}
        tooltip={netplayDolphinOpen ? Messages.closeDolphinToChangeSetting() : ""}
        value={localReplayDir}
        onSelect={setLocalReplayDir}
        options={{
          properties: ["openDirectory"],
        }}
        placeholder={Messages.noFolderSet()}
      />
    </SettingRow>
  );
};

/** Settings > App Settings > Folders: the other folders the replay browser lists. */
export const ExtraReplayFoldersSetting = () => {
  const [replayDirs, setReplayDirs] = useExtraSlpPaths();
  return (
    <ExtraReplayFolders
      paths={replayDirs}
      updatePaths={setReplayDirs}
      options={{
        properties: ["openDirectory"],
      }}
    />
  );
};
