// Settings > Add-ons' EmissaryRecomp card (addons_settings.tsx): what is installed and the latest,
// Download / Update / Prepare game files / Remove, the "Play Project+ with: Dolphin | EmissaryRecomp" choice
// (Settings > Game's choice, mirrored; only once it is installed) and the auto-update switch, those two
// over the buttons (docs/design/brawl-recompiled.md §4.1). Its words are Sarah's (board, 2026-11-24).
import { formatBytes } from "@common/disk_space";
import type { EmissaryState } from "@dolphin/emissary/types";
import { EMISSARY_AUTHOR } from "@dolphin/emissary/types";
import DeleteOutlineRoundedIcon from "@mui/icons-material/DeleteOutlineRounded";
import DownloadRoundedIcon from "@mui/icons-material/DownloadRounded";
import FolderOpenRoundedIcon from "@mui/icons-material/FolderOpenRounded";
import GitHubIcon from "@mui/icons-material/GitHub";
import Link from "@mui/material/Link";
import React from "react";

import hintStyles from "@/lib/emissary/emissary_hint.module.css";
import { emissaryAction, emissaryJobPercent } from "@/lib/emissary/use_emissary";

import { GameSettingsMessages } from "../game_settings/game_settings.messages";
import {
  SettingActions,
  SettingBlock,
  SettingButton,
  SettingFacts,
  SettingGroup,
  SettingNote,
  SettingProgress,
  SettingRow,
  SettingSegmented,
  SettingTag,
  SettingToggle,
} from "../settings_kit";
import { AddonsSettingsMessages as Messages } from "./addons_settings.messages";

export type EmissarySettingViewProps = {
  state: EmissaryState | null;
  autoUpdate: boolean;
  busy?: boolean;
  onGet: () => void;
  onCancel: () => void;
  onRemove: () => void;
  onOpenFolder: () => void;
  onOpenRepo: () => void;
  onChooseDisc: () => void;
  onAutoUpdate: (value: boolean) => void;
  /** Settings > Game's "Play Project+ with" is EmissaryRecomp. */
  playWithEmissary: boolean;
  /** The game is open: the engine can't change ("Close Dolphin to change this setting"). */
  playWithDisabledReason?: string;
  onPlayWithEmissary: (on: boolean) => void;
  /** The first visit since it came (use_emissary_hint.ts): the card glows. */
  glow?: boolean;
  /** The card's panel (addons_settings.tsx watches for it coming into view). */
  cardRef?: React.Ref<HTMLDivElement>;
};

const jobText = (job: NonNullable<EmissaryState["job"]>) =>
  job.phase === "download"
    ? Messages.jobDownload()
    : job.phase === "unpack"
    ? Messages.jobUnpack()
    : Messages.jobGameFiles();

export const EmissarySettingView = ({
  state,
  autoUpdate,
  busy,
  onGet,
  onCancel,
  onRemove,
  onOpenFolder,
  onOpenRepo,
  onChooseDisc,
  onAutoUpdate,
  playWithEmissary,
  playWithDisabledReason,
  onPlayWithEmissary,
  glow,
  cardRef,
}: EmissarySettingViewProps) => {
  const installed = state?.installed ?? null;
  const job = state?.job ?? null;
  const action = emissaryAction(state);
  const running = state?.running ?? false;
  const supported = state?.supported !== false && state?.status !== "unavailable";
  // A line only where the Installed row and the buttons don't already say it.
  const note = !state
    ? null
    : state.status === "unavailable" ||
      state.status === "needsNewerCpu" ||
      state.status === "needsDisc" ||
      state.status === "needsFiles"
    ? Messages.statusText(state.status)
    : installed && !installed.playsOnline && state.status === "ready"
    ? Messages.noOnline()
    : null;
  return (
    <SettingGroup
      title={
        <>
          {Messages.emissary()}
          <SettingTag>{Messages.beta()}</SettingTag>
        </>
      }
      titleText={Messages.emissary()}
      whole={true}
      panelRef={cardRef}
      panelClassName={glow ? hintStyles.glow : undefined}
      panelProps={{ "data-testid": "emissary-card" }}
    >
      <SettingBlock stack={true}>
        <SettingNote>
          {Messages.emissaryDescription()} {Messages.madeBy()}{" "}
          <Link
            component="button"
            onClick={onOpenRepo}
            underline="hover"
            style={{ verticalAlign: "baseline", fontSize: "inherit", fontWeight: 600 }}
          >
            <GitHubIcon style={{ fontSize: "1em", verticalAlign: "-0.12em", marginRight: 4 }} />
            {EMISSARY_AUTHOR}
          </Link>
        </SettingNote>
        <SettingFacts
          facts={[
            {
              label: Messages.installed(),
              value: installed ? installed.version : Messages.notInstalled(),
              strong: installed != null,
              testId: "emissary-installed",
            },
            { label: Messages.latest(), value: state?.latest?.version ?? Messages.unknown() },
          ]}
        />
        {note && <SettingNote testId="emissary-status">{note}</SettingNote>}
        {state?.staged && <SettingNote>{Messages.staged(state.staged)}</SettingNote>}
        {state?.error && !job && <SettingNote error={true}>{state.error}</SettingNote>}
      </SettingBlock>

      {/* "Play Project+ with" Dolphin | EmissaryRecomp and auto-update, over the buttons (Sarah's board, card 797).
          The choice only once it is installed: before that a player came to turn it on, and a bare
          "Dolphin | Emissary" next to Download read as a choice to make first (a player: "which one do i
          select to enable it? What does it mean to have "dolphin" selected when downloading emissary?").
          Its first download turns it on (addons_settings.tsx). */}
      {supported && installed && (
        <SettingRow
          testId="emissary-play-with"
          label={GameSettingsMessages.playProjectPlusWith()}
          tooltip={playWithDisabledReason}
        >
          <SettingSegmented
            aria-label={GameSettingsMessages.playProjectPlusWith()}
            value={playWithEmissary ? "emissary" : "dolphin"}
            disabled={playWithDisabledReason != null}
            onChange={(next) => onPlayWithEmissary(next === "emissary")}
            options={[
              { value: "dolphin", label: Messages.playWithEmissaryOff() },
              { value: "emissary", label: Messages.playWithEmissaryOn() },
            ]}
          />
        </SettingRow>
      )}
      {supported && (
        <SettingToggle
          testId="emissary-auto-update"
          value={autoUpdate}
          onChange={onAutoUpdate}
          label={Messages.autoUpdate()}
        />
      )}

      {job ? (
        <SettingProgress
          text={
            <>
              {jobText(job)}
              {job.phase === "download" && job.total > 0
                ? ` ${formatBytes(job.current)} / ${formatBytes(job.total)}`
                : job.phase === "gameFiles"
                ? ` ${Math.round(emissaryJobPercent(job))}%`
                : ""}
            </>
          }
          percent={job.total > 0 ? emissaryJobPercent(job) : undefined}
          cancel={<SettingButton onClick={onCancel}>{Messages.cancel()}</SettingButton>}
        />
      ) : (
        <SettingActions
          end={
            installed && (
              <SettingButton
                kind="danger"
                startIcon={<DeleteOutlineRoundedIcon />}
                disabled={busy || running}
                onClick={onRemove}
              >
                {Messages.remove()}
              </SettingButton>
            )
          }
        >
          {state?.status === "needsDisc" && (
            <SettingButton kind="main" onClick={onChooseDisc}>
              {Messages.chooseDisc()}
            </SettingButton>
          )}
          {action && (
            <SettingButton kind="main" startIcon={<DownloadRoundedIcon />} disabled={busy || running} onClick={onGet}>
              {action === "download"
                ? Messages.download(formatBytes(state!.downloadBytes), formatBytes(state!.diskBytes))
                : action === "update"
                ? Messages.update(formatBytes(state!.downloadBytes))
                : Messages.prepare(formatBytes(state!.diskBytes))}
            </SettingButton>
          )}
          {installed && (
            <SettingButton startIcon={<FolderOpenRoundedIcon />} onClick={onOpenFolder}>
              {Messages.openFolder()}
            </SettingButton>
          )}
        </SettingActions>
      )}
    </SettingGroup>
  );
};
