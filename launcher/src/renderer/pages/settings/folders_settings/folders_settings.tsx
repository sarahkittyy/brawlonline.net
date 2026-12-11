import React from "react";

import { ClipsFolderSetting } from "../clips_settings/clips_settings";
import { SettingsCreateMessages } from "../create.messages";
import { MainFolder } from "../dolphin_settings/main_folder";
import { ExtraReplayFoldersSetting, ReplayFolderSetting } from "../replay_settings/replay_settings";
import { SettingGroup } from "../settings_kit";

/**
 * Settings > App Settings > Folders: every folder the launcher keeps things in, in one place (the game's files, the
 * replays, the other replay folders it lists, the rendered videos).
 */
export const FoldersGroup = React.memo(() => (
  <SettingGroup title={SettingsCreateMessages.folders()}>
    <MainFolder />
    <ReplayFolderSetting />
    <ExtraReplayFoldersSetting />
    <ClipsFolderSetting />
  </SettingGroup>
));
