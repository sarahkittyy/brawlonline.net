// Settings > Game > "Play Project+ with" (play_project_plus_with_setting.tsx), the view only: no
// settings or store reads at import, so stories can show it. While EmissaryRecomp is the pick and Unranked also
// searches Brawlback, its option says under it that Brawlback's matches don't use it
// (docs/design/brawlback-crossplay.md).
import type { EmissaryState } from "@dolphin/emissary/types";
import FormControlLabel from "@mui/material/FormControlLabel";
import Link from "@mui/material/Link";
import Radio from "@mui/material/Radio";
import RadioGroup from "@mui/material/RadioGroup";
import Tooltip from "@mui/material/Tooltip";
import React from "react";

import { BrawlbackEmissaryNotice } from "@/components/brawlback/brawlback_emissary_notice";

import { AddonsSettingsMessages } from "../addons_settings/addons_settings.messages";
import { SettingItem } from "../setting_item_section";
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
  return (
    <SettingItem name={Messages.playProjectPlusWith()} description={Messages.playProjectPlusWithDescription()}>
      <Tooltip title={disabled ? disabledReason ?? "" : ""} placement="bottom-start">
        <RadioGroup
          value={value}
          onChange={(_event, v) => {
            const next = v === "emissary" ? "emissary" : "dolphin";
            onChange(next);
            if (next === "emissary" && !usable) {
              onSetUp();
            }
          }}
        >
          <FormControlLabel
            value="dolphin"
            label={Messages.playWithDolphin()}
            control={<Radio />}
            disabled={disabled}
          />
          <FormControlLabel
            value="emissary"
            disabled={disabled || unavailable}
            control={<Radio />}
            label={
              <span style={{ display: "inline-flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
                {Messages.playWithEmissary()}
                <span
                  style={{
                    fontSize: 11,
                    fontWeight: 700,
                    padding: "1px 6px",
                    borderRadius: 4,
                    border: "1px solid currentColor",
                  }}
                >
                  {Messages.beta()}
                </span>
                {emissary && !usable && (
                  <span style={{ fontSize: 13, opacity: 0.7 }} data-testid="emissary-choice-status">
                    {emissary.installed && !emissary.installed.playsOnline && emissary.status === "ready"
                      ? AddonsSettingsMessages.noOnline()
                      : AddonsSettingsMessages.statusText(emissary.status)}{" "}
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
                )}
              </span>
            }
          />
          {/* Under EmissaryRecomp's label (in line with its text, after the radio), while it is the pick. */}
          {brawlback && value === "emissary" && (
            <div style={{ marginLeft: 35, marginBottom: 4, fontSize: 13 }}>
              <BrawlbackEmissaryNotice />
            </div>
          )}
        </RadioGroup>
      </Tooltip>
    </SettingItem>
  );
};
