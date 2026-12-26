import { isBrawlOnlineDolphinVersion } from "@dolphin/brawl_online_build";
import { DolphinLaunchType } from "@dolphin/types";
import ExitToAppOutlinedIcon from "@mui/icons-material/ExitToAppOutlined";
import RestartAltOutlinedIcon from "@mui/icons-material/RestartAltOutlined";
import SaveOutlinedIcon from "@mui/icons-material/SaveOutlined";
import SportsEsportsOutlinedIcon from "@mui/icons-material/SportsEsportsOutlined";
import TerminalOutlinedIcon from "@mui/icons-material/TerminalOutlined";
import TuneOutlinedIcon from "@mui/icons-material/TuneOutlined";
import React from "react";

import { ConfirmationModal } from "@/components/confirmation_modal/confirmation_modal";
import { useDolphinActions } from "@/lib/dolphin/use_dolphin_actions";
import { DolphinStatus, useDolphinStore } from "@/lib/dolphin/use_dolphin_store";
import { useCloseDolphinAfterSpectating, useDolphinPath, useSaveSpectatedGames } from "@/lib/hooks/use_settings";
import { useServices } from "@/services";

import { GameSettingsMessages } from "../game_settings/game_settings.messages";
import { SETTINGS_GROUP } from "../paths";
import {
  SettingBlock,
  SettingButton,
  SettingGroup,
  SettingNote,
  SettingPath,
  SettingRow,
  SettingToggle,
} from "../settings_kit";
import { DolphinSettingsMessages as Messages } from "./dolphin_settings.messages";

enum ResetType {
  SOFT,
  HARD,
}

const getDolphinTypeName = (dolphinType: DolphinLaunchType) => {
  switch (dolphinType) {
    case DolphinLaunchType.NETPLAY:
      return Messages.netplayDolphin();
    case DolphinLaunchType.PLAYBACK:
      return Messages.playbackDolphin();
  }
};

/** What a Dolphin's rows share: its state, and whether it can be configured or reset now. */
const useDolphinRowState = (dolphinType: DolphinLaunchType) => {
  const dolphinStatus = useDolphinStore((store) =>
    dolphinType === DolphinLaunchType.PLAYBACK ? store.playbackStatus : store.netplayStatus,
  );
  const dolphinIsOpen = useDolphinStore((store) =>
    dolphinType === DolphinLaunchType.NETPLAY ? store.netplayOpened : store.playbackOpened,
  );
  const dolphinVersion = useDolphinStore((store) =>
    dolphinType === DolphinLaunchType.NETPLAY ? store.netplayDolphinVersion : store.playbackDolphinVersion,
  );
  return { dolphinStatus, dolphinIsOpen, dolphinVersion, dolphinTypeName: getDolphinTypeName(dolphinType) };
};

/**
 * A Dolphin's Configure row (its graphics, controllers and hotkeys): Settings > Game's group for the Game Dolphin,
 * Settings > Replays' Replay Dolphin group for the other.
 */
export const DolphinConfigureRow = ({ dolphinType }: { dolphinType: DolphinLaunchType }) => {
  const { dolphinStatus, dolphinIsOpen, dolphinTypeName } = useDolphinRowState(dolphinType);
  const { dolphinService } = useServices();
  const { openConfigureDolphin } = useDolphinActions(dolphinService);
  const dolphinIsReady = dolphinStatus === DolphinStatus.READY && !dolphinIsOpen;
  const netplay = dolphinType === DolphinLaunchType.NETPLAY;
  return (
    <SettingRow
      icon={netplay ? <SportsEsportsOutlinedIcon /> : <TuneOutlinedIcon />}
      label={Messages.configureDolphin(dolphinTypeName)}
      description={netplay ? Messages.configureNetplayDescription() : Messages.configurePlaybackDescription()}
    >
      <SettingButton onClick={() => void dolphinService.openDolphinSettingsFolder(dolphinType)}>
        {Messages.openSettingsFolderButton()}
      </SettingButton>
      <SettingButton kind="main" onClick={() => void openConfigureDolphin(dolphinType)} disabled={!dolphinIsReady}>
        {Messages.configureDolphinButton()}
      </SettingButton>
    </SettingRow>
  );
};

/** Settings > Replays' Replay Dolphin group: Configure, and what happens after a spectated game. */
export const PlaybackDolphinGroup = () => (
  <SettingGroup id={SETTINGS_GROUP.playbackDolphin} title={Messages.playbackDolphin()}>
    <DolphinConfigureRow dolphinType={DolphinLaunchType.PLAYBACK} />
    <SaveSpectatedGamesSetting />
    <CloseAfterSpectatingSetting />
  </SettingGroup>
);

/**
 * Settings > App Settings: a Dolphin's group of what few change (its version, which build it launches, and its
 * resets), away from the Game and Replays sections.
 */
export const DolphinAdvancedGroup = ({ dolphinType }: { dolphinType: DolphinLaunchType }) => {
  const { dolphinStatus, dolphinIsOpen, dolphinVersion, dolphinTypeName } = useDolphinRowState(dolphinType);
  const [dolphinPath, setDolphinPath] = useDolphinPath(dolphinType);
  const [defaultPath, setDefaultPath] = React.useState<string>("");
  const [resetModalOpen, setResetModalOpen] = React.useState(false);
  const [isResetType, setResetType] = React.useState<ResetType | undefined>();
  const { dolphinService } = useServices();
  const { hardResetDolphin, softResetDolphin } = useDolphinActions(dolphinService);
  const dolphinIsReady = dolphinStatus === DolphinStatus.READY && !dolphinIsOpen && isResetType == null;
  const versionString: string =
    dolphinStatus === DolphinStatus.UNKNOWN
      ? Messages.notFound()
      : !dolphinVersion
      ? Messages.unknown()
      : dolphinVersion;

  React.useEffect(() => {
    void dolphinService.getDolphinPaths(dolphinType).then(({ executable }) => {
      if (!dolphinPath) {
        setDefaultPath(executable);
      }
    });
  }, [dolphinService, dolphinType, dolphinPath]);

  const softResetDolphinHandler = async () => {
    setResetType(ResetType.SOFT);
    await softResetDolphin(dolphinType);
    setResetType(undefined);
  };

  const hardResetDolphinHandler = async () => {
    setResetType(ResetType.HARD);
    await hardResetDolphin(dolphinType);
    setResetType(undefined);
  };

  return (
    <SettingGroup title={dolphinTypeName} hint={Messages.version(versionString)}>
      <SettingRow
        icon={<TerminalOutlinedIcon />}
        label={Messages.dolphinExecutable(dolphinTypeName)}
        below={
          !isBrawlOnlineDolphinVersion(dolphinVersion) && (
            <SettingBlock>
              <SettingNote error={true}>{Messages.notBrawlOnlineDolphin()}</SettingNote>
            </SettingBlock>
          )
        }
      >
        {/* Back to the bundled Dolphin: the box itself cannot be emptied (bug report #158). */}
        {dolphinPath && (
          <SettingButton kind="quiet" disabled={dolphinIsOpen} onClick={() => void setDolphinPath(null)}>
            {Messages.defaultDolphinButton()}
          </SettingButton>
        )}
        <SettingPath
          value={dolphinPath}
          placeholder={defaultPath}
          onSelect={(p) => void setDolphinPath(p)}
          disabled={dolphinIsOpen}
          tooltip={dolphinIsOpen ? Messages.closeDolphinToChange() : ""}
        />
      </SettingRow>
      <SettingRow icon={<RestartAltOutlinedIcon />} label={Messages.resetDolphin(dolphinTypeName)}>
        <SettingButton
          onClick={() => void softResetDolphinHandler()}
          disabled={!dolphinIsReady}
          busy={isResetType === ResetType.SOFT}
        >
          {Messages.softReset()}
        </SettingButton>
        <SettingButton
          kind="danger"
          onClick={() => setResetModalOpen(true)}
          disabled={!dolphinIsReady}
          busy={isResetType === ResetType.HARD}
        >
          {Messages.hardReset()}
        </SettingButton>
        <ConfirmationModal
          open={resetModalOpen}
          onClose={() => setResetModalOpen(false)}
          onSubmit={hardResetDolphinHandler}
          title={Messages.areYouSure()}
        >
          {Messages.thisWillRemoveAllYourDolphinSettings(dolphinTypeName)}
        </ConfirmationModal>
      </SettingRow>
    </SettingGroup>
  );
};

/** A spectated game watched to its end is kept in Replays > Spectated. */
const SaveSpectatedGamesSetting = () => {
  const [saveSpectatedGames, setSaveSpectatedGames] = useSaveSpectatedGames();
  return (
    <SettingToggle
      value={saveSpectatedGames}
      onChange={(checked) => void setSaveSpectatedGames(checked)}
      icon={<SaveOutlinedIcon />}
      label={GameSettingsMessages.saveSpectatedGames()}
    />
  );
};

/** The Replay Dolphin stays open or not after a game watched on the Spectate tab. */
const CloseAfterSpectatingSetting = () => {
  const [closeAfterSpectating, setCloseAfterSpectating] = useCloseDolphinAfterSpectating();
  return (
    <SettingToggle
      value={closeAfterSpectating}
      onChange={(checked) => void setCloseAfterSpectating(checked)}
      icon={<ExitToAppOutlinedIcon />}
      label={GameSettingsMessages.closeDolphinAfterSpectating()}
    />
  );
};
