import {
  INPUT_DELAY_AGGRESSIVE,
  INPUT_DELAY_FRAMES,
  INPUT_DELAY_NORMAL,
  INPUT_DELAY_PROFILES,
  INPUT_DELAY_SMOOTH,
  inputDelayFrames,
  inputDelayFromFrames,
  isInputDelayProfile,
  MATCH_OFFLINE_FRAMES,
  normalizeInputDelay,
} from "@common/input_delay";
import { css } from "@emotion/react";
import Slider from "@mui/material/Slider";
import Switch from "@mui/material/Switch";
import Typography from "@mui/material/Typography";
import React from "react";

import { useInputDelay } from "@/lib/hooks/use_settings";

import { SettingItem } from "../setting_item_section";
import { GameSettingsMessages as Messages } from "./game_settings.messages";

// The number of frames the switch turns to Fixed with, before the player picked one.
const DEFAULT_FIXED_FRAMES = 2;

const profileLabel = (profile: number) =>
  profile === INPUT_DELAY_AGGRESSIVE
    ? Messages.inputDelayAggressive()
    : profile === INPUT_DELAY_SMOOTH
    ? Messages.inputDelaySmooth()
    : Messages.inputDelayNormal();

// Automatic's slider stops at its three profiles, least delay first (its positions 0-2); Fixed's
// at each number of frames. The profile names are read at render: a release build's messages are
// i18next lookups, empty until i18next has loaded, after this module.
const profileMarks = () => INPUT_DELAY_PROFILES.map((profile, i) => ({ value: i, label: profileLabel(profile) }));
const FRAME_MARKS = INPUT_DELAY_FRAMES.map((frames) => ({ value: frames, label: String(frames) }));

const SideLabel = ({ active, children }: { active: boolean; children: React.ReactNode }) => (
  <Typography
    css={css`
      font-weight: ${active ? 600 : 400};
      opacity: ${active ? 1 : 0.5};
    `}
  >
    {children}
  </Typography>
);

/** A slider that stops at its marks (0 to the last); `onCommit` when it is let go. */
const DelaySlider = ({
  position,
  marks,
  valueLabel,
  onCommit,
}: {
  position: number;
  marks: { value: number; label: string }[];
  valueLabel?: (at: number) => string;
  onCommit: (at: number) => void;
}) => {
  // The position while it is dragged; the setting moves it too.
  const [dragging, setDragging] = React.useState(position);
  React.useEffect(() => setDragging(position), [position]);
  return (
    <div
      css={css`
        max-width: 360px;
        padding: 0 24px;
      `}
    >
      <Slider
        aria-label={Messages.inputDelay()}
        value={dragging}
        min={0}
        max={marks[marks.length - 1].value}
        step={null}
        marks={marks}
        valueLabelDisplay={valueLabel ? "auto" : "off"}
        valueLabelFormat={valueLabel}
        onChange={(_, v) => setDragging(v as number)}
        onChangeCommitted={(_, v) => onCommit(v as number)}
      />
    </div>
  );
};

/**
 * "Input Delay": an Automatic <-> Fixed switch, then a slider: Automatic's profiles (Aggressive,
 * Normal, Smooth; picked from the ping at each game's start) or Fixed's 0-8 frames. Both apply in
 * every mode and right away, mid-game included (input-delay.json), when the slider is let go.
 */
export const InputDelaySetting = () => {
  const [inputDelay, setInputDelay] = useInputDelay();
  const value = normalizeInputDelay(inputDelay);
  const automatic = isInputDelayProfile(value);

  // Each side's last pick, so switching back and forth comes back to it.
  const lastProfile = React.useRef(automatic ? value : INPUT_DELAY_NORMAL);
  const lastFrames = React.useRef(inputDelayFrames(value) ?? DEFAULT_FIXED_FRAMES);
  React.useEffect(() => {
    if (isInputDelayProfile(value)) {
      lastProfile.current = value;
    } else {
      lastFrames.current = inputDelayFrames(value) ?? DEFAULT_FIXED_FRAMES;
    }
  }, [value]);

  const commit = (setting: number) => {
    if (setting !== value) {
      void setInputDelay(setting);
    }
  };

  // The two ways to play (Sarah's board, 2026-12-06: "the buttons in settings should update the slider below them"):
  // Lowest is Automatic, Normal; Match Offline is Fixed at MATCH_OFFLINE_FRAMES. A slider moved anywhere else is the
  // player's own: neither lit.
  const offline = inputDelayFromFrames(MATCH_OFFLINE_FRAMES);
  return (
    <SettingItem name={Messages.inputDelay()} description={Messages.inputDelayDescription()}>
      <div
        css={css`
          display: flex;
          gap: 10px;
          margin: 4px 0 12px;
        `}
      >
        <WayButton
          on={value === INPUT_DELAY_NORMAL}
          tag={Messages.howToPlayRecommended()}
          onClick={() => commit(INPUT_DELAY_NORMAL)}
          testId="input-delay-lowest"
        >
          {Messages.inputDelayLowest()}
        </WayButton>
        <WayButton on={value === offline} onClick={() => commit(offline)} testId="input-delay-offline">
          {Messages.inputDelayMatchOffline()}
        </WayButton>
      </div>
      <div
        css={css`
          display: flex;
          align-items: center;
          gap: 4px;
          margin-bottom: 4px;
        `}
      >
        <SideLabel active={automatic}>{Messages.inputDelayAutomatic()}</SideLabel>
        <Switch
          checked={!automatic}
          onChange={(e) =>
            void setInputDelay(e.target.checked ? inputDelayFromFrames(lastFrames.current) : lastProfile.current)
          }
          color="primary"
        />
        <SideLabel active={!automatic}>{Messages.inputDelayFixed()}</SideLabel>
      </div>
      {automatic ? (
        // A slider for each side, so the thumb does not slide across from the other side's position.
        <DelaySlider
          key="automatic"
          position={INPUT_DELAY_PROFILES.indexOf(value)}
          marks={profileMarks()}
          onCommit={(at) => commit(INPUT_DELAY_PROFILES[at])}
        />
      ) : (
        <DelaySlider
          key="fixed"
          position={inputDelayFrames(value) ?? DEFAULT_FIXED_FRAMES}
          marks={FRAME_MARKS}
          valueLabel={Messages.inputDelayFrames}
          onCommit={(frames) => commit(inputDelayFromFrames(frames))}
        />
      )}
    </SettingItem>
  );
};

/** One of the two ways to play: a big toggle, lit when the setting is that way. */
export const WayButton = ({
  on,
  tag,
  onClick,
  testId,
  children,
}: {
  on: boolean;
  /** A small tag after the label ("Recommended"). */
  tag?: string;
  onClick: () => void;
  testId?: string;
  children: React.ReactNode;
}) => (
  <button
    type="button"
    aria-pressed={on}
    onClick={onClick}
    data-testid={testId}
    css={css`
      all: unset;
      box-sizing: border-box;
      display: inline-flex;
      align-items: center;
      gap: 10px;
      padding: 10px 16px;
      border-radius: 10px;
      border: 2px solid ${on ? "var(--accent-primary)" : "transparent"};
      background-color: ${on ? "var(--raised-hover)" : "var(--raised)"};
      color: ${on ? "var(--text-primary)" : "var(--text-secondary)"};
      font-size: 15px;
      cursor: pointer;
      &:hover {
        background-color: var(--raised-hover);
      }
      &:focus-visible {
        outline: 2px solid var(--accent-primary-bright);
        outline-offset: 2px;
      }
    `}
  >
    {children}
    {tag && (
      <span
        css={css`
          padding: 2px 8px;
          border-radius: 10px;
          font-size: 11px;
          color: var(--text-primary);
          background-color: var(--accent-primary-darker);
          white-space: nowrap;
        `}
      >
        {tag}
      </span>
    )}
  </button>
);
