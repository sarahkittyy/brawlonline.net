// Settings > Game > Input Delay (input_delay_setting.tsx), the view only: no settings reads, so tests and stories can
// show it. One block, top to bottom, every part on the page's left text edge and its switches' right edge:
// - the two ways to play as two equal tiles, radio-like, as the first start's question shows them, each saying what
//   it sets (Automatic · Normal, Fixed · 2 frames); a delay set by hand lights neither. Match Offline shows its 2
//   frames everywhere here, also where EmissaryRecomp interpolates and the game gets 1 (Interpolate's own frame makes
//   up the other: common/input_delay.ts `matchOfflineFrames`);
// - one panel for the delay itself: Automatic | Fixed as a segmented control (Match history's), the delay it is now at
//   the right, then the slider, its labels inside its ends;
// - "Same delay offline" as the page's other switches are: the words at the left, the switch at the right, and while
//   on the frames offline plays like.
import {
  INPUT_DELAY_AGGRESSIVE,
  INPUT_DELAY_FRAMES,
  INPUT_DELAY_MATCH_OFFLINE,
  INPUT_DELAY_NORMAL,
  INPUT_DELAY_PROFILES,
  INPUT_DELAY_SMOOTH,
  inputDelayFrames,
  inputDelayFromFrames,
  isInputDelayProfile,
  MATCH_OFFLINE_FRAMES,
} from "@common/input_delay";
import { css } from "@emotion/react";
import RadioButtonCheckedRoundedIcon from "@mui/icons-material/RadioButtonCheckedRounded";
import RadioButtonUncheckedRoundedIcon from "@mui/icons-material/RadioButtonUncheckedRounded";
import WifiOffOutlinedIcon from "@mui/icons-material/WifiOffOutlined";
import Slider from "@mui/material/Slider";
import ToggleButton from "@mui/material/ToggleButton";
import ToggleButtonGroup from "@mui/material/ToggleButtonGroup";
import Typography from "@mui/material/Typography";
import React from "react";

import { SettingBlock, SettingGroup, SettingNote, SettingToggle, SettingValue } from "../settings_kit";
import { GameSettingsMessages as Messages } from "./game_settings.messages";

// The number of frames Fixed starts at, before the player picked one.
const DEFAULT_FIXED_FRAMES = 2;

export const profileLabel = (profile: number) =>
  profile === INPUT_DELAY_AGGRESSIVE
    ? Messages.inputDelayAggressive()
    : profile === INPUT_DELAY_SMOOTH
    ? Messages.inputDelaySmooth()
    : Messages.inputDelayNormal();

export type InputDelaySettingViewProps = {
  /** The setting (common/input_delay.ts): a profile, a number of frames or Match Offline, normalized. */
  value: number;
  /** "Same delay offline" (settings `offlineInputDelay`). */
  offline: boolean;
  /** The frames offline plays like while it is on (common/input_delay.ts `onlineFramesToMatch`). */
  offlineFrames: number;
  onChange: (setting: number) => void;
  onOfflineChange: (on: boolean) => void;
};

export const InputDelaySettingView = ({
  value,
  offline,
  offlineFrames,
  onChange,
  onOfflineChange,
}: InputDelaySettingViewProps) => {
  const automatic = isInputDelayProfile(value);
  // The frames Fixed plays (Match Offline's 2 as felt, whatever the game gets); null on Automatic.
  const frames = inputDelayFrames(value);

  // Each side's last pick, so going back and forth between Automatic and Fixed comes back to it.
  const lastProfile = React.useRef(automatic ? value : INPUT_DELAY_NORMAL);
  const lastFrames = React.useRef(frames ?? DEFAULT_FIXED_FRAMES);
  React.useEffect(() => {
    if (automatic) {
      lastProfile.current = value;
    } else {
      lastFrames.current = frames ?? DEFAULT_FIXED_FRAMES;
    }
  }, [automatic, value, frames]);

  const commit = (setting: number) => {
    if (setting !== value) {
      onChange(setting);
    }
  };
  const matchOffline = value === INPUT_DELAY_MATCH_OFFLINE;

  return (
    <SettingGroup title={Messages.inputDelay()}>
      <SettingBlock>
        <SettingNote>{Messages.inputDelayDescription()}</SettingNote>
        <div
          role="radiogroup"
          aria-label={Messages.inputDelay()}
          css={css`
            display: grid;
            /* Side by side, or one over the other where the panel is narrow. */
            grid-template-columns: repeat(auto-fit, minmax(min(230px, 100%), 1fr));
            gap: 10px;
            margin-top: 9px;
          `}
        >
          <WayTile
            on={value === INPUT_DELAY_NORMAL}
            label={Messages.inputDelayLowest()}
            tag={Messages.howToPlayRecommended()}
            detail={`${Messages.inputDelayAutomatic()} · ${Messages.inputDelayNormal()}`}
            onClick={() => commit(INPUT_DELAY_NORMAL)}
            testId="input-delay-lowest"
          />
          <WayTile
            on={matchOffline}
            label={Messages.inputDelayMatchOffline()}
            detail={`${Messages.inputDelayFixed()} · ${Messages.inputDelayFrames(MATCH_OFFLINE_FRAMES)}`}
            onClick={() => commit(INPUT_DELAY_MATCH_OFFLINE)}
            testId="input-delay-offline"
          />
        </div>

        <div
          css={css`
            margin-top: 10px;
            padding: 12px 18px 10px;
            border-radius: 10px;
            border: 1px solid var(--line-soft);
          `}
        >
          <div
            css={css`
              display: flex;
              align-items: center;
              justify-content: space-between;
              gap: 12px;
            `}
          >
            <ToggleButtonGroup
              size="small"
              exclusive={true}
              css={css`
                padding: 3px;
                border-radius: 9px;
                background-color: var(--raised);
                & .MuiToggleButton-root {
                  text-transform: none;
                  padding: 3px 14px;
                  line-height: 1.4;
                  border: none;
                  border-radius: 7px !important;
                  color: var(--text-secondary);
                }
                & .MuiToggleButton-root.Mui-selected {
                  color: var(--text-primary);
                  background-color: var(--raised-hover);
                  box-shadow: inset 0 0 0 1px var(--accent-primary);
                }
              `}
              value={automatic ? "automatic" : "fixed"}
              onChange={(_, mode: "automatic" | "fixed" | null) => {
                if (mode === "automatic" && !automatic) {
                  onChange(lastProfile.current);
                } else if (mode === "fixed" && automatic) {
                  onChange(inputDelayFromFrames(lastFrames.current));
                }
              }}
            >
              <ToggleButton value="automatic" data-testid="input-delay-automatic">
                {Messages.inputDelayAutomatic()}
              </ToggleButton>
              <ToggleButton value="fixed" data-testid="input-delay-fixed">
                {Messages.inputDelayFixed()}
              </ToggleButton>
            </ToggleButtonGroup>
            <Typography
              data-testid="input-delay-value"
              css={css`
                font-weight: 600;
                color: var(--text-primary);
              `}
            >
              {frames === null ? profileLabel(value) : Messages.inputDelayFrames(frames)}
            </Typography>
          </div>
          {automatic ? (
            // A slider for each side, so the thumb does not slide across from the other side's position.
            <DelaySlider
              key="automatic"
              position={INPUT_DELAY_PROFILES.indexOf(value)}
              labels={INPUT_DELAY_PROFILES.map(profileLabel)}
              onCommit={(at) => commit(INPUT_DELAY_PROFILES[at])}
            />
          ) : (
            <DelaySlider
              key="fixed"
              position={frames ?? DEFAULT_FIXED_FRAMES}
              labels={INPUT_DELAY_FRAMES.map(String)}
              // Match Offline's own frames let go of where they were stay Match Offline.
              onCommit={(at) =>
                matchOffline && INPUT_DELAY_FRAMES[at] === frames
                  ? undefined
                  : commit(inputDelayFromFrames(INPUT_DELAY_FRAMES[at]))
              }
            />
          )}
        </div>
      </SettingBlock>
      <SettingToggle
        id="input-delay-same-offline"
        icon={<WifiOffOutlinedIcon />}
        switchTestId="input-delay-same-offline"
        label={Messages.howToPlayOfflineToo()}
        value={offline}
        onChange={onOfflineChange}
        extra={
          offline && (
            <SettingValue testId="input-delay-offline-frames">{Messages.inputDelayFrames(offlineFrames)}</SettingValue>
          )
        }
      />
    </SettingGroup>
  );
};

/** One of the two ways to play: a tile, its radio lit while the setting is that way. */
const WayTile = ({
  on,
  label,
  tag,
  detail,
  onClick,
  testId,
}: {
  on: boolean;
  label: string;
  /** A small tag after the label ("Recommended"). */
  tag?: string;
  /** What it sets, under the label. */
  detail: string;
  onClick: () => void;
  testId: string;
}) => (
  <button
    type="button"
    role="radio"
    aria-checked={on}
    onClick={onClick}
    data-testid={testId}
    css={css`
      all: unset;
      box-sizing: border-box;
      display: flex;
      align-items: center;
      gap: 12px;
      padding: 12px 14px;
      border-radius: 10px;
      border: 2px solid ${on ? "var(--accent-primary)" : "transparent"};
      background-color: ${on ? "var(--raised-hover)" : "var(--raised)"};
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
    {on ? (
      <RadioButtonCheckedRoundedIcon
        css={css`
          color: var(--accent-primary);
        `}
      />
    ) : (
      <RadioButtonUncheckedRoundedIcon
        css={css`
          color: var(--text-very-dim);
        `}
      />
    )}
    <span
      css={css`
        display: flex;
        flex-direction: column;
        gap: 2px;
        min-width: 0;
      `}
    >
      <span
        css={css`
          font-size: 15px;
          /* Wraps, never cut off: with a big font "Lowest Recommended Delay" is wider than the tile. */
          overflow-wrap: break-word;
          color: ${on ? "var(--text-primary)" : "var(--text-secondary)"};
        `}
      >
        {label}
      </span>
      <span
        css={css`
          display: flex;
          flex-wrap: wrap;
          align-items: center;
          gap: 2px 8px;
          font-size: 12px;
          color: var(--text-dim);
        `}
      >
        {detail}
        {tag && (
          <span
            css={css`
              padding: 1px 8px;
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
      </span>
    </span>
  </button>
);

/**
 * A slider that stops at each label (positions 0 to the last); `onCommit` when it is let go. The labels sit under
 * their stops, the first and last inside the track's ends; the current one is lit.
 */
const DelaySlider = ({
  position,
  labels,
  onCommit,
}: {
  position: number;
  labels: string[];
  onCommit: (at: number) => void;
}) => {
  // The position while it is dragged; the setting moves it too.
  const [dragging, setDragging] = React.useState(position);
  const scopeRef = React.useRef<HTMLDivElement>(null);
  React.useEffect(() => setDragging(position), [position]);
  const last = labels.length - 1;
  React.useEffect(() => {
    const node = scopeRef.current;
    if (!node) {
      return;
    }
    const onStep = (e: Event) => {
      const delta = (e as CustomEvent<number>).detail;
      if (delta !== 1 && delta !== -1) {
        return;
      }
      const next = Math.max(0, Math.min(last, position + delta));
      if (next !== position) {
        setDragging(next);
        onCommit(next);
      }
    };
    node.addEventListener("ppo-slider-step", onStep);
    return () => node.removeEventListener("ppo-slider-step", onStep);
  }, [last, onCommit, position]);
  return (
    <div
      ref={scopeRef}
      data-focus-scope="slider"
      css={css`
        margin-top: 6px;
        padding: 4px 10px 6px;
        border-radius: 10px;
      `}
    >
      <Slider
        aria-label={Messages.inputDelay()}
        value={dragging}
        min={0}
        max={last}
        step={null}
        marks={labels.map((_, i) => ({ value: i }))}
        onChange={(_, v) => setDragging(v as number)}
        onChangeCommitted={(_, v) => onCommit(v as number)}
        css={css`
          display: block;
          padding: 10px 0;
        `}
      />
      <div
        css={css`
          position: relative;
          height: 20px;
        `}
      >
        {labels.map((label, i) => (
          <button
            key={label}
            type="button"
            tabIndex={-1}
            onClick={() => onCommit(i)}
            css={css`
              all: unset;
              position: absolute;
              top: 0;
              left: ${(i / last) * 100}%;
              transform: translateX(${i === 0 ? "0" : i === last ? "-100%" : "-50%"});
              font-size: 13px;
              white-space: nowrap;
              cursor: pointer;
              color: ${i === dragging ? "var(--text-primary)" : "var(--text-dim)"};
              font-weight: ${i === dragging ? 600 : 400};
            `}
          >
            {label}
          </button>
        ))}
      </div>
    </div>
  );
};
