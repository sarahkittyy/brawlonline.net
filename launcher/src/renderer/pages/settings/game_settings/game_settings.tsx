import { IsoValidity } from "@common/types";
import { css } from "@emotion/react";
import styled from "@emotion/styled";
import CheckCircleIcon from "@mui/icons-material/CheckCircle";
import ErrorIcon from "@mui/icons-material/Error";
import Help from "@mui/icons-material/Help";
import CircularProgress from "@mui/material/CircularProgress";
import Tooltip from "@mui/material/Tooltip";
import React from "react";

import { Toggle } from "@/components/form/toggle";
import { PathInput } from "@/components/path_input/path_input";
import { useDolphinStore } from "@/lib/dolphin/use_dolphin_store";
import { useIsoVerification, useIsoVerificationFraction } from "@/lib/hooks/use_iso_verification";
import {
  useCloseDolphinAfterSpectating,
  useDisableScreenShake,
  useEnableMusic,
  useEnableStreamGames,
  useIsoPath,
  usePotatoMode,
} from "@/lib/hooks/use_settings";

import { DISC_IMAGE_EXTENSIONS } from "../../quick_start/steps/iso_selection_step/iso_file";
import { SettingItem } from "../setting_item_section";
import { ChatKeySetting } from "./chat_key_setting";
import { GameSettingsMessages as Messages } from "./game_settings.messages";
import { InputDelaySetting } from "./input_delay_setting";
import { InputDisplaySetting } from "./input_display_setting";
import { NetplayNetworkSetting } from "./netplay_network_setting";
import { PlayProjectPlusWithSetting } from "./play_project_plus_with_setting";

const renderValidityStatus = (isoValidity: IsoValidity) => {
  switch (isoValidity) {
    case IsoValidity.VALID: {
      return <CheckCircleIcon />;
    }
    case IsoValidity.UNKNOWN: {
      return <Help />;
    }
    case IsoValidity.INVALID:
    case IsoValidity.UNVALIDATED: {
      return <ErrorIcon />;
    }
  }
};

const renderValidityText = (isoValidity: IsoValidity) => {
  switch (isoValidity) {
    case IsoValidity.VALID: {
      return Messages.valid();
    }
    case IsoValidity.UNKNOWN: {
      return Messages.unknown();
    }
    case IsoValidity.INVALID:
      return Messages.invalid();
    case IsoValidity.UNVALIDATED: {
      return Messages.unvalidated();
    }
  }
};

export const GameSettings = React.memo(() => {
  const verifying = useIsoVerification((state) => state.isValidating);
  const isoValidity = useIsoVerification((state) => state.validity);
  const [isoPath, setIsoPath] = useIsoPath();
  const verifyFraction = useIsoVerificationFraction(verifying ? isoPath : null);
  const [enableMusic, setEnableMusic] = useEnableMusic();
  const [potatoMode, setPotatoMode] = usePotatoMode();
  const [disableScreenShake, setDisableScreenShake] = useDisableScreenShake();
  const [enableStreamGames, setEnableStreamGames] = useEnableStreamGames();
  const [closeAfterSpectating, setCloseAfterSpectating] = useCloseDolphinAfterSpectating();
  const netplayDolphinOpen = useDolphinStore((store) => store.netplayOpened);
  const playbackDolphinOpen = useDolphinStore((store) => store.playbackOpened);

  return (
    <div>
      <SettingItem name={Messages.meleeIsoFile()} description={Messages.meleeIsoFileDescription()}>
        <PathInput
          tooltipText={netplayDolphinOpen || playbackDolphinOpen ? Messages.closeDolphinToChange() : ""}
          value={isoPath || ""}
          onSelect={setIsoPath}
          placeholder={Messages.noFileSet()}
          disabled={verifying || netplayDolphinOpen || playbackDolphinOpen}
          options={{
            filters: [{ name: "Brawl disc image", extensions: [...DISC_IMAGE_EXTENSIONS] }],
          }}
          endAdornment={
            <ValidationContainer className={verifying ? undefined : isoValidity.toLowerCase()}>
              <span
                css={css`
                  text-transform: capitalize;
                  margin-right: 5px;
                  font-weight: 500;
                `}
              >
                {verifying
                  ? verifyFraction !== null
                    ? `${Messages.verifying()} ${Math.floor(verifyFraction * 100)}%`
                    : Messages.verifying()
                  : renderValidityText(isoValidity)}
              </span>
              {verifying ? (
                // The same spinner, filling up as the image is hashed (~25 s the first time).
                <CircularProgress
                  size={25}
                  color="inherit"
                  {...(verifyFraction !== null ? { variant: "determinate", value: verifyFraction * 100 } : {})}
                />
              ) : (
                renderValidityStatus(isoValidity)
              )}
            </ValidationContainer>
          }
        />
      </SettingItem>
      <PlayProjectPlusWithSetting disabled={netplayDolphinOpen} />
      <InputDelaySetting />
      <SettingItem>
        <Tooltip title={netplayDolphinOpen ? Messages.closeDolphinToChange() : ""} placement="bottom-start">
          <div>
            <Toggle
              value={enableMusic}
              onChange={(checked) => setEnableMusic(checked)}
              label={Messages.enableMusic()}
              description={Messages.enableMusicDescription()}
              disabled={netplayDolphinOpen}
            />
          </div>
        </Tooltip>
      </SettingItem>
      <SettingItem>
        <Tooltip title={netplayDolphinOpen ? Messages.closeDolphinToChange() : ""} placement="bottom-start">
          <div>
            <Toggle
              value={potatoMode}
              onChange={(checked) => setPotatoMode(checked)}
              label={Messages.potatoMode()}
              description={Messages.potatoModeDescription()}
              disabled={netplayDolphinOpen}
            />
          </div>
        </Tooltip>
      </SettingItem>
      <SettingItem>
        <Tooltip
          title={netplayDolphinOpen || playbackDolphinOpen ? Messages.closeDolphinToChange() : ""}
          placement="bottom-start"
        >
          <div>
            <Toggle
              value={disableScreenShake}
              onChange={(checked) => setDisableScreenShake(checked)}
              label={Messages.disableScreenShake()}
              description={Messages.disableScreenShakeDescription()}
              disabled={netplayDolphinOpen || playbackDolphinOpen}
            />
          </div>
        </Tooltip>
      </SettingItem>
      <SettingItem>
        <Tooltip title={netplayDolphinOpen ? Messages.closeDolphinToChange() : ""} placement="bottom-start">
          <div>
            <Toggle
              value={enableStreamGames}
              onChange={(checked) => setEnableStreamGames(checked)}
              label={Messages.enableStreamGames()}
              description={Messages.enableStreamGamesDescription()}
              disabled={netplayDolphinOpen}
            />
          </div>
        </Tooltip>
      </SettingItem>
      <NetplayNetworkSetting />
      <SettingItem>
        <Toggle
          value={closeAfterSpectating}
          onChange={(checked) => setCloseAfterSpectating(checked)}
          label={Messages.closeDolphinAfterSpectating()}
          description={Messages.closeDolphinAfterSpectatingDescription()}
        />
      </SettingItem>
      <ChatKeySetting />
      <InputDisplaySetting />
    </div>
  );
});

const ValidationContainer = styled.div`
  display: flex;
  align-items: center;
  margin-right: 10px;
  color: var(--off-white);
  &.invalid {
    color: ${({ theme }) => theme.palette.error.main};
  }
  &.valid {
    color: ${({ theme }) => theme.palette.success.main};
  }
`;
