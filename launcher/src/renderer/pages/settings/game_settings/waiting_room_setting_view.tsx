import { characterStockKeys } from "@common/game_characters";
import { characterName, CHARACTERS } from "@common/profile";
import SmartToyOutlinedIcon from "@mui/icons-material/SmartToyOutlined";
import Popover from "@mui/material/Popover";
import type { WaitingRoomSettings } from "@settings/types";
import { WAITING_ROOM_RANDOM, WAITING_ROOM_SAME } from "@settings/types";
import { clsx } from "clsx";
import React from "react";

import { CharacterIcon, useAllStockIcons, useHasStockIcons } from "@/components/profile/character_icon";
import profileStyles from "@/components/profile/profile.module.css";

import { SettingButton, SettingRow, SettingSegmented, SettingSlider } from "../settings_kit";
import kit from "../settings_kit.module.css";
import { GameSettingsMessages as Messages } from "./game_settings.messages";

/** Every Project+ character's first kind, in the profile picker's order. */
const KINDS = CHARACTERS.flatMap(({ key }) => {
  const kind = Object.keys(characterStockKeys)
    .map(Number)
    .sort((a, b) => a - b)
    .find((k) => characterStockKeys[k] === key);
  return kind === undefined ? [] : [{ kind, key }];
});
const KEYS = KINDS.map(({ key }) => key);

const nameOf = (character: number) => {
  if (character === WAITING_ROOM_SAME) {
    return Messages.waitingRoomSame();
  }
  const key = characterStockKeys[character];
  return (key && characterName(key)) ?? Messages.waitingRoomRandom();
};

/** The two that are no character, then the characters; a click picks one and closes. */
const CharacterPicker = ({ current, onPick }: { current: number; onPick: (character: number) => void }) => {
  const icons = useHasStockIcons();
  const allIcons = useAllStockIcons(KEYS);
  return (
    <div className={profileStyles.picker} data-testid="waiting-room-picker">
      <div>
        <SettingSegmented
          aria-label={Messages.waitingRoomCharacter()}
          value={current}
          onChange={onPick}
          options={[WAITING_ROOM_RANDOM, WAITING_ROOM_SAME].map((value) => ({ value, label: nameOf(value) }))}
        />
      </div>
      <div className={allIcons ? profileStyles.iconGrid : profileStyles.tagGrid}>
        {KINDS.map(({ kind, key }) => (
          <button
            key={key}
            type="button"
            className={clsx(profileStyles.choice, kind === current && profileStyles.selected)}
            aria-pressed={kind === current}
            aria-label={characterName(key)}
            onClick={() => onPick(kind)}
          >
            <CharacterIcon character={key} size={32} forceTag={!icons} />
          </button>
        ))}
      </div>
    </div>
  );
};

/** "Waiting Room": the Sandbag or a CPU, and under it, in one row, the CPU's level and character. */
export const WaitingRoomSettingView = ({
  value,
  onChange,
}: {
  value: WaitingRoomSettings;
  onChange: (value: WaitingRoomSettings) => void;
}) => {
  const [anchor, setAnchor] = React.useState<HTMLElement | null>(null);
  // While the slider is dragged: saved once it is let go.
  const [dragged, setDragged] = React.useState<number | null>(null);
  const level = dragged ?? value.level;
  const key = characterStockKeys[value.character];
  const icons = useHasStockIcons();
  return (
    <SettingRow
      icon={<SmartToyOutlinedIcon />}
      label={Messages.waitingRoom()}
      description={Messages.waitingRoomDescription()}
      testId="waiting-room"
      below={
        value.cpu && (
          <SettingRow sub={true} oneLine={true} label={Messages.waitingRoomCpu()}>
            <SettingSlider
              left={<span className={kit.value}>{Messages.waitingRoomLevel()}</span>}
              aria-label={Messages.waitingRoomLevel()}
              min={0}
              max={9}
              step={1}
              value={level}
              right={
                // One width for every digit: the slider keeps its length while it is dragged.
                <span className={kit.value} style={{ flex: "none", width: "1ch", textAlign: "center" }}>
                  {level}
                </span>
              }
              onChange={(_, next) => setDragged(next as number)}
              onChangeCommitted={(_, next) => {
                setDragged(null);
                onChange({ ...value, level: next as number });
              }}
            />
            {key && icons && <CharacterIcon character={key} size={24} />}
            <SettingButton onClick={(event) => setAnchor(event.currentTarget)}>{nameOf(value.character)}</SettingButton>
            <Popover
              open={anchor !== null}
              anchorEl={anchor}
              onClose={() => setAnchor(null)}
              anchorOrigin={{ vertical: "bottom", horizontal: "right" }}
              transformOrigin={{ vertical: "top", horizontal: "right" }}
            >
              <CharacterPicker
                current={value.character}
                onPick={(character) => {
                  setAnchor(null);
                  onChange({ ...value, character });
                }}
              />
            </Popover>
          </SettingRow>
        )
      }
    >
      <SettingSegmented
        aria-label={Messages.waitingRoom()}
        value={value.cpu ? "cpu" : "sandbag"}
        onChange={(next) => onChange({ ...value, cpu: next === "cpu" })}
        options={[
          { value: "sandbag", label: Messages.waitingRoomSandbag() },
          { value: "cpu", label: Messages.waitingRoomCpu() },
        ]}
      />
    </SettingRow>
  );
};
