// Settings > Game > "Play Project+ with" (play_project_plus_with_setting.tsx), the view only: no
// settings or store reads at import, so stories can show it. While EmissaryRecomp is the pick and Unranked also
// searches Brawlback, its option says under it that Brawlback's matches don't use it
// (docs/design/brawlback-crossplay.md).
import type { EmissaryState } from "@dolphin/emissary/types";
import MemoryOutlinedIcon from "@mui/icons-material/MemoryOutlined";
import Link from "@mui/material/Link";
import React from "react";

import { BrawlbackEmissaryNotice } from "@/components/brawlback/brawlback_emissary_notice";

import { AddonsSettingsMessages } from "../addons_settings/addons_settings.messages";
import { SettingBlock, SettingRow, SettingSegmented } from "../settings_kit";
import { GameSettingsMessages as Messages } from "./game_settings.messages";

export type PlayProjectPlusWithViewProps = {
  value: "dolphin" | "emissary";
  emissary: EmissaryState | null;
  disabled?: boolean;
  disabledReason?: string;
  /** Unranked also searches Brawlback: its matches are played in Brawlback's Dolphin, whichever is picked here. */
  brawlback?: boolean;
  onChange: (value: "dolphin" | "emissary") => void;
  onSetUp: () => void;
};

/** EmissaryRecomp can play (or is playing): picking it needs nothing more. */
export const emissaryUsable = (s: EmissaryState | null) =>
  s != null &&
  s.installed?.playsOnline === true &&
  (s.status === "ready" || s.status === "updateAvailable" || s.status === "running");

export const PlayProjectPlusWithView = ({
  value,
  emissary,
  disabled,
  disabledReason,
  brawlback,
  onChange,
  onSetUp,
}: PlayProjectPlusWithViewProps) => {
  const usable = emissaryUsable(emissary);
  const unavailable = emissary?.status === "unavailable" || emissary?.status === "needsNewerCpu";
  const status =
    emissary && !usable && emissary.status !== "ready" ? (
      <span style={{ fontSize: 12, opacity: 0.7 }} data-testid="emissary-choice-status">
        {AddonsSettingsMessages.statusText(emissary.status)}{" "}
        {!unavailable && (
          <Link
            component="button"
            underline="hover"
            style={{ verticalAlign: "baseline", fontSize: "inherit" }}
            onClick={(e: React.MouseEvent) => {
              e.preventDefault();
              onSetUp();
            }}
          >
            {Messages.emissarySetUp()}
          </Link>
        )}
      </span>
    ) : emissary && emissary.installed && !emissary.installed.playsOnline && emissary.status === "ready" ? (
      <span style={{ fontSize: 12, opacity: 0.7 }} data-testid="emissary-choice-status">
        {AddonsSettingsMessages.noOnline()}{" "}
        {!unavailable && (
          <Link
            component="button"
            underline="hover"
            style={{ verticalAlign: "baseline", fontSize: "inherit" }}
            onClick={(e: React.MouseEvent) => {
              e.preventDefault();
              onSetUp();
            }}
          >
            {Messages.emissarySetUp()}
          </Link>
        )}
      </span>
    ) : null;
  return (
    <SettingRow
      icon={<MemoryOutlinedIcon />}
      label={Messages.playProjectPlusWith()}
      tooltip={disabled ? disabledReason : undefined}
      below={
        // Under the choice, the panel's width: where EmissaryRecomp stands while it can't play yet, and, while it is
        // the pick, that Brawlback's matches don't use it.
        (status || (brawlback && value === "emissary")) && (
          <SettingBlock>
            {status}
            {brawlback && value === "emissary" && (
              <div style={{ fontSize: 13 }}>
                <BrawlbackEmissaryNotice />
              </div>
            )}
          </SettingBlock>
        )
      }
    >
      <SettingSegmented
        aria-label={Messages.playProjectPlusWith()}
        value={value}
        disabled={disabled}
        onChange={(next) => {
          onChange(next);
          if (next === "emissary" && !usable) {
            onSetUp();
          }
        }}
        options={[
          { value: "dolphin", label: Messages.playWithDolphin() },
          {
            value: "emissary",
            disabled: unavailable,
            label: Messages.playWithEmissary(),
          },
        ]}
      />
    </SettingRow>
  );
};
