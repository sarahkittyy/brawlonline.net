import { isBrawlOnlineDolphinVersion } from "@dolphin/brawl_online_build";
import { DolphinLaunchType } from "@dolphin/types";
import React from "react";

import { ConfirmationModal } from "@/components/confirmation_modal/confirmation_modal";
import { useDolphinActions } from "@/lib/dolphin/use_dolphin_actions";
import { DolphinStatus, useDolphinStore } from "@/lib/dolphin/use_dolphin_store";
import { useCloseDolphinAfterSpectating, useDolphinPath } from "@/lib/hooks/use_settings";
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

export const DolphinGroup = ({ dolphinType }: { dolphinType: DolphinLaunchType }) => {
  const dolphinStatus = useDolphinStore((store) =>
    dolphinType === DolphinLaunchType.PLAYBACK ? store.playbackStatus : store.netplayStatus,
  );
  const dolphinIsOpen = useDolphinStore((store) =>
    dolphinType === DolphinLaunchType.NETPLAY ? store.netplayOpened : store.playbackOpened,
  );
  const dolphinVersion = useDolphinStore((store) =>
    dolphinType === DolphinLaunchType.NETPLAY ? store.netplayDolphinVersion : store.playbackDolphinVersion,
  );
  const [dolphinPath, setDolphinPath] = useDolphinPath(dolphinType);
  const [defaultPath, setDefaultPath] = React.useState<string>("");
  const [resetModalOpen, setResetModalOpen] = React.useState(false);
  const [isResetType, setResetType] = React.useState<ResetType | undefined>();
  const { dolphinService } = useServices();
  const { openConfigureDolphin, hardResetDolphin, softResetDolphin } = useDolphinActions(dolphinService);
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

  const openDolphinDirectoryHandler = React.useCallback(async () => {
    await dolphinService.openDolphinSettingsFolder(dolphinType);
  }, [dolphinService, dolphinType]);

  const configureDolphinHandler = async () => {
    void openConfigureDolphin(dolphinType);
  };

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

  const dolphinTypeName = getDolphinTypeName(dolphinType);
  const netplay = dolphinType === DolphinLaunchType.NETPLAY;
  return (
    <SettingGroup
      id={netplay ? SETTINGS_GROUP.netplayDolphin : SETTINGS_GROUP.playbackDolphin}
      title={dolphinTypeName}
      hint={Messages.version(versionString)}
    >
      <SettingRow
        label={Messages.configureDolphin(dolphinTypeName)}
        description={netplay ? Messages.configureNetplayDescription() : Messages.configurePlaybackDescription()}
      >
        <SettingButton onClick={() => void openDolphinDirectoryHandler()}>
          {Messages.openSettingsFolderButton()}
        </SettingButton>
        <SettingButton kind="main" onClick={() => void configureDolphinHandler()} disabled={!dolphinIsReady}>
          {Messages.configureDolphinButton()}
        </SettingButton>
      </SettingRow>
      <SettingRow
        label={Messages.dolphinExecutable(dolphinTypeName)}
        description={Messages.dolphinExecutableDescription()}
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
      <SettingRow label={Messages.resetDolphin(dolphinTypeName)}>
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
      {!netplay && <CloseAfterSpectatingSetting />}
    </SettingGroup>
  );
};

/** The Replay Dolphin stays open or not after a game watched on the Spectate tab. */
const CloseAfterSpectatingSetting = () => {
  const [closeAfterSpectating, setCloseAfterSpectating] = useCloseDolphinAfterSpectating();
  return (
    <SettingToggle
      value={closeAfterSpectating}
      onChange={(checked) => void setCloseAfterSpectating(checked)}
      label={GameSettingsMessages.closeDolphinAfterSpectating()}
      description={GameSettingsMessages.closeDolphinAfterSpectatingDescription()}
    />
  );
};
