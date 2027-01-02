import { IsoValidity } from "@common/types";
import { DolphinLaunchType } from "@dolphin/types";
import styled from "@emotion/styled";
import AlbumOutlinedIcon from "@mui/icons-material/AlbumOutlined";
import CheckCircleIcon from "@mui/icons-material/CheckCircle";
import EmojiEventsOutlinedIcon from "@mui/icons-material/EmojiEventsOutlined";
import ErrorIcon from "@mui/icons-material/Error";
import Help from "@mui/icons-material/Help";
import MusicNoteOutlinedIcon from "@mui/icons-material/MusicNoteOutlined";
import PauseCircleOutlineIcon from "@mui/icons-material/PauseCircleOutline";
import SpeedOutlinedIcon from "@mui/icons-material/SpeedOutlined";
import VisibilityOffOutlinedIcon from "@mui/icons-material/VisibilityOffOutlined";
import VolumeUpOutlinedIcon from "@mui/icons-material/VolumeUpOutlined";
import CircularProgress from "@mui/material/CircularProgress";
import React from "react";

import { useDolphinStore } from "@/lib/dolphin/use_dolphin_store";
import { useIsoVerification, useIsoVerificationFraction } from "@/lib/hooks/use_iso_verification";
import {
  useBackgroundAudio,
  useEnableMusic,
  useHoldToPause,
  useIsoPath,
  usePotatoMode,
  useRankedOpponent,
  useResultsScreen,
} from "@/lib/hooks/use_settings";

import { DISC_IMAGE_EXTENSIONS } from "../../quick_start/steps/iso_selection_step/iso_file";
import { SettingsCreateMessages } from "../create.messages";
import { DolphinConfigureRow } from "../dolphin_settings/dolphin_settings";
import { SettingGroup, SettingPath, SettingRow, SettingSegmented, SettingToggle } from "../settings_kit";
import { GameSettingsMessages as Messages } from "./game_settings.messages";
import { InputDisplaySetting } from "./input_display_setting";
import { PlayProjectPlusWithSetting } from "./play_project_plus_with_setting";
import { WaitingRoomSetting } from "./waiting_room_setting";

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

/**
 * Settings > Game's first group: the disc image, the Game Dolphin's Configure (controllers, graphics), which engine
 * plays Project+, and what the game shows and plays (Music, Potato Mode, Input Display).
 */
export const GameGroup = React.memo(() => {
  const verifying = useIsoVerification((state) => state.isValidating);
  const isoValidity = useIsoVerification((state) => state.validity);
  const [isoPath, setIsoPath] = useIsoPath();
  const verifyFraction = useIsoVerificationFraction(verifying ? isoPath : null);
  const [enableMusic, setEnableMusic] = useEnableMusic();
  const [backgroundAudio, setBackgroundAudio] = useBackgroundAudio();
  const [potatoMode, setPotatoMode] = usePotatoMode();
  const [holdToPause, setHoldToPause] = useHoldToPause();
  const [rankedOpponent, setRankedOpponent] = useRankedOpponent();
  const [resultsScreen, setResultsScreen] = useResultsScreen();
  const netplayDolphinOpen = useDolphinStore((store) => store.netplayOpened);
  const playbackDolphinOpen = useDolphinStore((store) => store.playbackOpened);
  const closeDolphin = netplayDolphinOpen ? Messages.closeDolphinToChange() : undefined;

  return (
    <SettingGroup title={SettingsCreateMessages.game()}>
      <SettingRow
        icon={<AlbumOutlinedIcon />}
        label={Messages.meleeIsoFile()}
        description={Messages.meleeIsoFileDescription()}
      >
        <SettingPath
          tooltip={netplayDolphinOpen || playbackDolphinOpen ? Messages.closeDolphinToChange() : ""}
          value={isoPath}
          onSelect={setIsoPath}
          placeholder={Messages.noFileSet()}
          disabled={verifying || netplayDolphinOpen || playbackDolphinOpen}
          options={{
            filters: [{ name: "Brawl disc image", extensions: [...DISC_IMAGE_EXTENSIONS] }],
          }}
          end={
            <ValidationContainer className={verifying ? undefined : isoValidity.toLowerCase()}>
              <span>
                {verifying
                  ? verifyFraction !== null
                    ? `${Messages.verifying()} ${Math.floor(verifyFraction * 100)}%`
                    : Messages.verifying()
                  : renderValidityText(isoValidity)}
              </span>
              {verifying ? (
                // The same spinner, filling up as the image is hashed (~25 s the first time).
                <CircularProgress
                  size={14}
                  color="inherit"
                  {...(verifyFraction !== null ? { variant: "determinate", value: verifyFraction * 100 } : {})}
                />
              ) : (
                renderValidityStatus(isoValidity)
              )}
            </ValidationContainer>
          }
        />
      </SettingRow>
      {/* Controllers are set up here: first after the disc. */}
      <DolphinConfigureRow dolphinType={DolphinLaunchType.NETPLAY} />
      <PlayProjectPlusWithSetting disabled={netplayDolphinOpen} />
      <SettingToggle
        value={enableMusic}
        onChange={(checked) => void setEnableMusic(checked)}
        icon={<MusicNoteOutlinedIcon />}
        label={Messages.enableMusic()}
        disabled={netplayDolphinOpen}
        tooltip={closeDolphin}
      />
      <SettingToggle
        value={backgroundAudio}
        onChange={(checked) => void setBackgroundAudio(checked)}
        icon={<VolumeUpOutlinedIcon />}
        label={Messages.backgroundAudio()}
        disabled={netplayDolphinOpen}
        tooltip={closeDolphin}
      />
      <SettingToggle
        value={potatoMode}
        onChange={(checked) => void setPotatoMode(checked)}
        icon={<SpeedOutlinedIcon />}
        label={Messages.potatoMode()}
        description={Messages.potatoModeDescription()}
        disabled={netplayDolphinOpen}
        tooltip={closeDolphin}
      />
      {/* This player's START pauses held 50 frames or on a press, whatever the room's rule (docs/game-code.md). */}
      <SettingRow icon={<PauseCircleOutlineIcon />} label={Messages.pauseBehavior()} tooltip={closeDolphin}>
        <SettingSegmented
          aria-label={Messages.pauseBehavior()}
          value={holdToPause ? "hold" : "press"}
          disabled={netplayDolphinOpen}
          onChange={(next) => void setHoldToPause(next === "hold")}
          options={[
            { value: "hold", label: Messages.pauseBehaviorHold() },
            { value: "press", label: Messages.pauseBehaviorPress() },
          ]}
          testId="pause-behavior"
        />
      </SettingRow>
      {/* Brawl's results screen after this player's online matches (docs/game-code.md, Results screen). */}
      <SettingToggle
        value={resultsScreen}
        onChange={(checked) => void setResultsScreen(checked)}
        icon={<EmojiEventsOutlinedIcon />}
        label={Messages.resultsScreen()}
        disabled={netplayDolphinOpen}
        tooltip={closeDolphin}
      />
      {/* What a Ranked match shows of the opponent (card 2177); a running game takes it from its next stage select. */}
      <SettingRow icon={<VisibilityOffOutlinedIcon />} label={Messages.rankedOpponent()}>
        <SettingSegmented
          aria-label={Messages.rankedOpponent()}
          value={rankedOpponent}
          onChange={(next) => void setRankedOpponent(next)}
          options={[
            { value: "full", label: Messages.rankedOpponentFull() },
            { value: "nameOnly", label: Messages.rankedOpponentNameOnly() },
            { value: "blind", label: Messages.rankedOpponentBlind() },
          ]}
          testId="ranked-opponent"
        />
      </SettingRow>
      <WaitingRoomSetting />
      <InputDisplaySetting />
    </SettingGroup>
  );
});

const ValidationContainer = styled.span`
  display: inline-flex;
  align-items: center;
  gap: 4px;
  font-weight: 600;
  text-transform: capitalize;
  white-space: nowrap;
  color: var(--off-white);
  svg {
    font-size: 15px;
  }
  &.invalid {
    color: ${({ theme }) => theme.palette.error.main};
  }
  &.valid {
    color: ${({ theme }) => theme.palette.success.main};
  }
`;
