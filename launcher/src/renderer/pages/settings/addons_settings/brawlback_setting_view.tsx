// Settings > Add-ons' Brawlback card (addons_settings.tsx), below EmissaryRecomp's: the player's Brawlback account,
// the set-up that follows the sign-in by itself (Brawlback's Dolphin, Project+'s unchanged SD card, the disc's check)
// as one row of three steps, and once it is done the link to Brawlback's server, the "Unranked also searches
// Brawlback" switch, Disconnect and Remove (docs/design/brawlback-crossplay.md). A pure view of BrawlbackState.
import { formatBytes } from "@common/disk_space";
import type { BrawlbackJob, BrawlbackState } from "@dolphin/brawlback/types";
import { BRAWLBACK_NAME, BRAWLBACK_SITE_URL } from "@dolphin/brawlback/types";
import CheckCircleRoundedIcon from "@mui/icons-material/CheckCircleRounded";
import DeleteOutlineRoundedIcon from "@mui/icons-material/DeleteOutlineRounded";
import ErrorOutlineRoundedIcon from "@mui/icons-material/ErrorOutlineRounded";
import FolderOpenRoundedIcon from "@mui/icons-material/FolderOpenRounded";
import RadioButtonUncheckedRoundedIcon from "@mui/icons-material/RadioButtonUncheckedRounded";
import Button from "@mui/material/Button";
import CircularProgress from "@mui/material/CircularProgress";
import LinearProgress from "@mui/material/LinearProgress";
import Link from "@mui/material/Link";
import React, { useState } from "react";

import { PlayButtonMessages } from "@/app/header/play_button/play_button.messages";
import { BrawlbackMark } from "@/components/brawlback/brawlback_mark";
import { Toggle } from "@/components/form/toggle";
import { PagedListStatusMessages } from "@/components/paged_list_status/paged_list_status.messages";
import { SocialMessages } from "@/components/social/social.messages";
import { TwitchMessages } from "@/components/twitch/twitch.messages";
import type { BrawlbackStep, BrawlbackStepState } from "@/lib/brawlback/use_brawlback";
import { BRAWLBACK_STEPS, brawlbackInSetUp, brawlbackJobPercent, brawlbackSteps } from "@/lib/brawlback/use_brawlback";
import { ModsMessages } from "@/pages/home/mods/mods.messages";
import { SpectateMessages } from "@/pages/home/spectate/spectate.messages";

import { SettingItem } from "../setting_item_section";
import { AddonsSettingsMessages } from "./addons_settings.messages";
import { BrawlbackMessages as Messages } from "./brawlback.messages";
import styles from "./brawlback_setting.module.css";

export type BrawlbackSettingViewProps = {
  /** null: not read yet (or no main: Storybook, the mocked dev page); the card is not shown. */
  state: BrawlbackState | null;
  /** Settings `brawlbackCrossplay`: Unranked also searches Brawlback. */
  crossplay: boolean;
  busy?: boolean;
  onConnect: () => void;
  onCancelConnect: () => void;
  onDisconnect: () => void;
  /** Runs the set-up again. */
  onRetry: () => void;
  onCancelJob: () => void;
  onRemove: () => void;
  onOpenFolder: () => void;
  onOpenSite: () => void;
  onChooseDisc: () => void;
  onCrossplay: (value: boolean) => void;
};

const stepName = (step: BrawlbackStep): string =>
  step === "dolphin" ? Messages.dolphin() : step === "card" ? ModsMessages.sdPart() : ModsMessages.disc();

const StepIcon = ({ state }: { state: BrawlbackStepState }) => {
  switch (state) {
    case "done":
      return <CheckCircleRoundedIcon />;
    case "running":
      return <CircularProgress size={14} thickness={5} color="inherit" />;
    case "failed":
      return <ErrorOutlineRoundedIcon />;
    case "pending":
      return <RadioButtonUncheckedRoundedIcon />;
  }
};

/** What the running job does, in the launcher's words for it; nothing where it has none (the step's name says it). */
const jobText = (job: BrawlbackJob): string => {
  switch (job.phase) {
    case "download":
      return AddonsSettingsMessages.jobDownload();
    case "unpack":
      return AddonsSettingsMessages.jobUnpack();
    case "copy":
      return PlayButtonMessages.copyingFiles();
    case "verify":
      return job.kind === "disc"
        ? ModsMessages.checkingDisc()
        : job.kind === "card"
        ? PlayButtonMessages.verifyingProjectPlus()
        : "";
  }
};

/** The link to Brawlback's server: a dot and its players online, or that it is (re)connecting. Nothing while off. */
const Connection = ({ state }: { state: BrawlbackState }) => {
  switch (state.connection) {
    case "online":
      return (
        <span className={styles.connection} data-testid="brawlback-connection" data-connection="online">
          <span className={styles.onlineDot} />
          {state.online != null ? SocialMessages.playersOnline(state.online) : SocialMessages.online()}
        </span>
      );
    case "connecting":
    case "retrying":
      return (
        <span className={styles.connection} data-testid="brawlback-connection" data-connection={state.connection}>
          <CircularProgress size={11} thickness={5} color="inherit" />
          {state.connection === "connecting" ? SocialMessages.connecting() : SpectateMessages.statusReconnecting()}
        </span>
      );
    case "off":
      return null;
  }
};

const Avatar = ({ url }: { url: string | null }) => {
  const [broken, setBroken] = useState(false);
  return url && !broken ? (
    <img
      className={styles.avatar}
      src={url}
      alt=""
      draggable={false}
      referrerPolicy="no-referrer"
      onError={() => setBroken(true)}
    />
  ) : null;
};

export const BrawlbackSettingView = ({
  state,
  crossplay,
  busy,
  onConnect,
  onCancelConnect,
  onDisconnect,
  onRetry,
  onCancelJob,
  onRemove,
  onOpenFolder,
  onOpenSite,
  onChooseDisc,
  onCrossplay,
}: BrawlbackSettingViewProps) => {
  if (!state || state.status === "unsupported") {
    return null;
  }
  const { status, account, job } = state;
  const installed = state.dolphin.installed;
  const signedIn = account != null && status !== "signedOut" && status !== "signingIn";
  const setUp = brawlbackInSetUp(state);
  const steps = brawlbackSteps(state);
  const done = status === "off" || status === "ready";
  const noDisc = status === "needsDisc" && state.disc.status === "none";
  // Something of Brawlback's is on disk: Remove deletes it, also after Disconnect (which keeps it).
  const onDisk = installed != null || state.cardReady;
  return (
    <SettingItem
      name={
        <span className={styles.name}>
          <BrawlbackMark size={17} />
          {BRAWLBACK_NAME}
        </span>
      }
    >
      <div className={styles.card} data-testid="brawlback-card" data-status={status}>
        {signedIn ? (
          <div className={styles.account} data-testid="brawlback-account">
            <Avatar url={account.avatarUrl} />
            <span className={styles.accountName}>{account.displayName}</span>
            {done && <Connection state={state} />}
            <Button
              className={styles.right}
              size="small"
              variant="outlined"
              color="secondary"
              disabled={busy}
              onClick={onDisconnect}
            >
              {TwitchMessages.disconnect()}
            </Button>
          </div>
        ) : (
          <div className={styles.description}>
            {Messages.crossplay()}
            {" · "}
            <Link
              component="button"
              onClick={onOpenSite}
              underline="hover"
              style={{ verticalAlign: "baseline", fontSize: "inherit", fontWeight: 600 }}
            >
              {new URL(BRAWLBACK_SITE_URL).host}
            </Link>
          </div>
        )}

        {installed && !setUp && (
          <div className={styles.row}>
            <span className={styles.rowLabel}>{AddonsSettingsMessages.installed()}</span>
            <span data-testid="brawlback-installed">
              {Messages.dolphin()} {installed.version}
            </span>
          </div>
        )}

        {setUp && (
          <div className={styles.steps} data-testid="brawlback-steps">
            {BRAWLBACK_STEPS.map((step, i) => (
              <React.Fragment key={step}>
                {i > 0 && <span className={styles.stepLine} />}
                <span className={styles.step} data-step={step} data-state={steps[step]}>
                  <span className={styles.stepIcon}>
                    <StepIcon state={steps[step]} />
                  </span>
                  {stepName(step)}
                </span>
              </React.Fragment>
            ))}
          </div>
        )}

        {!job && noDisc && (
          <div className={styles.note} data-testid="brawlback-note">
            {AddonsSettingsMessages.statusText("needsDisc")}
          </div>
        )}
        {!job && status === "discUnlisted" && (
          <div className={styles.note} data-testid="brawlback-note">
            {Messages.discUnlisted()}
            {state.disc.md5 && <div className={styles.md5}>{state.disc.md5}</div>}
          </div>
        )}
        {state.error && !job && (
          <div className={styles.error} data-testid="brawlback-error">
            {state.error}
          </div>
        )}

        {done && (
          <div className={styles.toggle} data-testid="brawlback-crossplay">
            <Toggle value={crossplay} onChange={onCrossplay} label={Messages.crossplay()} />
          </div>
        )}

        {job ? (
          <div className={styles.job} data-testid="brawlback-job">
            <div className={styles.jobText}>
              {[jobText(job), job.total > 0 ? `${formatBytes(job.current)} / ${formatBytes(job.total)}` : ""]
                .filter(Boolean)
                .join(" ")}
            </div>
            <div className={styles.jobBar}>
              <LinearProgress
                style={{ flex: 1, borderRadius: 2 }}
                variant={job.total > 0 ? "determinate" : "indeterminate"}
                value={brawlbackJobPercent(job)}
              />
              <Button size="small" variant="outlined" color="secondary" onClick={onCancelJob}>
                {AddonsSettingsMessages.cancel()}
              </Button>
            </div>
          </div>
        ) : (
          <div className={styles.buttons}>
            {status === "signedOut" && (
              <Button
                size="small"
                variant="contained"
                color="secondary"
                startIcon={<BrawlbackMark size={14} />}
                disabled={busy}
                onClick={onConnect}
                data-testid="brawlback-connect"
              >
                {TwitchMessages.connectAccount()}
              </Button>
            )}
            {status === "signingIn" && (
              <>
                <Button
                  size="small"
                  variant="contained"
                  color="secondary"
                  startIcon={<CircularProgress size={12} color="inherit" />}
                  disabled={true}
                  data-testid="brawlback-connect"
                >
                  {TwitchMessages.connectAccount()}
                </Button>
                <Button size="small" variant="outlined" color="secondary" onClick={onCancelConnect}>
                  {AddonsSettingsMessages.cancel()}
                </Button>
              </>
            )}
            {setUp && (noDisc || status === "discUnlisted") && (
              <Button size="small" variant="contained" color="secondary" onClick={onChooseDisc}>
                {AddonsSettingsMessages.chooseDisc()}
              </Button>
            )}
            {setUp && !noDisc && (
              <Button
                size="small"
                variant={status === "discUnlisted" ? "outlined" : "contained"}
                color="secondary"
                disabled={busy}
                onClick={onRetry}
                data-testid="brawlback-retry"
              >
                {PagedListStatusMessages.retry()}
              </Button>
            )}
            {done && (
              <Button
                size="small"
                variant="outlined"
                color="secondary"
                startIcon={<FolderOpenRoundedIcon />}
                onClick={onOpenFolder}
              >
                {AddonsSettingsMessages.openFolder()}
              </Button>
            )}
            {onDisk && status !== "signingIn" && (
              <Button
                className={styles.right}
                size="small"
                variant="outlined"
                color="secondary"
                startIcon={<DeleteOutlineRoundedIcon />}
                disabled={busy}
                onClick={onRemove}
                data-testid="brawlback-remove"
              >
                {AddonsSettingsMessages.remove()}
              </Button>
            )}
          </div>
        )}
      </div>
    </SettingItem>
  );
};
