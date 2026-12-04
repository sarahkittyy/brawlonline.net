// Settings > Add-ons' Brawlback card (addons_settings.tsx), below EmissaryRecomp's and in its shape: the player's
// Brawlback account with Disconnect, what is installed, the set-up that follows the sign-in by itself (Brawlback's
// Dolphin, Project+'s unchanged SD card, the disc's check) as EmissaryRecomp's download shows (what runs, its bytes, a
// bar and Cancel), and once it is done the "Unranked also searches Brawlback" switch and Open folder
// (docs/design/brawlback-crossplay.md). One thing to do at a time: Retry only after an error stopped the set-up (Set
// up after Cancel did), Choose disc image only when the disc is what stops it, Remove only once the account is
// disconnected (what was downloaded stays then). While Play Project+ with says EmissaryRecomp and the switch is on, the card says that
// Brawlback's matches don't use it. "outdated" (Brawlback's latest Dolphin refuses this launcher's tickets) is a state
// of its own: the account, that Dolphin's own words, and Retry; no switch. A newer Brawlback release installing
// itself is "Updating Brawlback" and its bar. Once set up, the match settings of Brawlback's own client (Delay, Buffer
// frames, Max ping) stand in a column at the right, under Disconnect. A pure view of BrawlbackState.
import { formatBytes } from "@common/disk_space";
import type { BrawlbackJob, BrawlbackLatency, BrawlbackState } from "@dolphin/brawlback/types";
import {
  BRAWLBACK_BUFFER_CHOICES,
  BRAWLBACK_DELAY_CHOICES,
  BRAWLBACK_MAX_PING_CHOICES,
  BRAWLBACK_NAME,
  BRAWLBACK_SITE_URL,
} from "@dolphin/brawlback/types";
import DeleteOutlineRoundedIcon from "@mui/icons-material/DeleteOutlineRounded";
import FolderOpenRoundedIcon from "@mui/icons-material/FolderOpenRounded";
import Button from "@mui/material/Button";
import CircularProgress from "@mui/material/CircularProgress";
import LinearProgress from "@mui/material/LinearProgress";
import Link from "@mui/material/Link";
import { clsx } from "clsx";
import { useEffect, useRef, useState } from "react";

import { PlayButtonMessages } from "@/app/header/play_button/play_button.messages";
import { BrawlbackEmissaryNotice } from "@/components/brawlback/brawlback_emissary_notice";
import { BrawlbackMark } from "@/components/brawlback/brawlback_mark";
import { Dropdown } from "@/components/form/dropdown";
import { Toggle } from "@/components/form/toggle";
import { PagedListStatusMessages } from "@/components/paged_list_status/paged_list_status.messages";
import { TwitchMessages } from "@/components/twitch/twitch.messages";
import { brawlbackInSetUp, brawlbackJobPercent, brawlbackSearchesToo } from "@/lib/brawlback/use_brawlback";
import { ModsMessages } from "@/pages/home/mods/mods.messages";

import { GameSettingsMessages } from "../game_settings/game_settings.messages";
import { SettingItem } from "../setting_item_section";
import { AddonsSettingsMessages } from "./addons_settings.messages";
import { BrawlbackMessages as Messages } from "./brawlback.messages";
import styles from "./brawlback_setting.module.css";

export type BrawlbackSettingViewProps = {
  /** null: not read yet (or no main: Storybook, the mocked dev page); the card is not shown. */
  state: BrawlbackState | null;
  /** Settings `brawlbackCrossplay`: Unranked also searches Brawlback. */
  crossplay: boolean;
  /** Settings `playProjectPlusWith` says EmissaryRecomp: Brawlback's matches are not played in it. */
  emissary?: boolean;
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
  /** Settings `hideBrawlbackOnHome`: Home shows nothing of Brawlback. */
  hideOnHome: boolean;
  onHideOnHome: (value: boolean) => void;
  /** Settings `brawlbackDelay`, `brawlbackBuffer`, `brawlbackMaxPing`: shown once set up, under Disconnect. */
  latency: BrawlbackLatency;
  onLatency: (value: BrawlbackLatency) => void;
  /** Home's Brawlback button brought the player here: the card is scrolled to and flashes (while true). */
  flash?: boolean;
};

// Brawlback's own client's choices (types.ts); "Automatic" = their Dolphin's own pick from the ping. Built at render:
// messages are not there yet at module load in release builds.
const framesOptions = (choices: readonly number[]): { value: number | null; label: string }[] => [
  { value: null, label: GameSettingsMessages.inputDelayAutomatic() },
  ...choices.map((frames) => ({ value: frames, label: GameSettingsMessages.inputDelayFrames(frames) })),
];
const MAX_PING_OPTIONS = BRAWLBACK_MAX_PING_CHOICES.map((ms) => ({ value: ms, label: `${ms} ms` }));

/**
 * What the running job does, in the launcher's words for it; nothing where it has none.
 * A room's game ("game") downloads and verifies as the card does.
 */
export const brawlbackJobText = (job: BrawlbackJob): string => {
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

/**
 * The running job on one line (this card, and Other Games' Brawlback section): what it is for where its words don't
 * say (Brawlback's Dolphin, the SD card), what it does, and its bytes. "SD card · Downloading 730 MB / 1.9 GB".
 */
export const brawlbackJobLine = (job: BrawlbackJob): string => {
  if (job.kind === "update") {
    // An update is those two words and its bar.
    return Messages.updating();
  }
  const what = job.kind === "dolphin" ? Messages.dolphin() : job.kind === "card" ? ModsMessages.sdPart() : "";
  const does = [brawlbackJobText(job), job.total > 0 ? `${formatBytes(job.current)} / ${formatBytes(job.total)}` : ""]
    .filter(Boolean)
    .join(" ");
  return [what, does].filter(Boolean).join(" · ");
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
  emissary,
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
  hideOnHome,
  onHideOnHome,
  latency,
  onLatency,
  flash = false,
}: BrawlbackSettingViewProps) => {
  const cardRef = useRef<HTMLDivElement>(null);
  const shown = state != null && state.status !== "unsupported";
  useEffect(() => {
    if (flash && shown) {
      cardRef.current?.scrollIntoView?.({ block: "nearest", behavior: "smooth" });
    }
  }, [flash, shown]);
  if (!state || state.status === "unsupported") {
    return null;
  }
  const { status, account, job } = state;
  const installed = state.dolphin.installed;
  const signedIn = account != null && status !== "signedOut" && status !== "signingIn";
  const setUp = brawlbackInSetUp(state);
  const done = status === "off" || status === "ready";
  const outdated = status === "outdated";
  // The disc is what stops the set-up: the way on is another disc (its check follows by itself), not Retry.
  const needsDisc = (status === "needsDisc" && state.disc.status === "none") || status === "discUnlisted";
  // Disconnect keeps what was downloaded: Remove deletes it, once the account is disconnected.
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
      <div
        ref={cardRef}
        className={clsx(styles.card, flash && styles.flash)}
        data-testid="brawlback-card"
        data-status={status}
      >
        {signedIn ? (
          <>
            <div className={styles.account} data-testid="brawlback-account">
              <Avatar url={account.avatarUrl} />
              <span className={styles.accountName}>{account.displayName}</span>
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
          </>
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

        {/* The card's own settings at the left; the match settings in a column at the right, under Disconnect
            (Sarah's board, 2026-12-04: "let's add the delay, buffer frames, and max ping from the original brawlback
            launcher here, on the right, under disconnect."). */}
        <div className={styles.body}>
          <div className={styles.main}>
            {signedIn && (
              <div className={styles.row}>
                <span className={styles.rowLabel}>{AddonsSettingsMessages.installed()}</span>
                <span className={installed ? styles.rowValue : undefined} data-testid="brawlback-installed">
                  {installed ? installed.version : AddonsSettingsMessages.notInstalled()}
                </span>
              </div>
            )}
            {!job && status === "needsDisc" && state.disc.status === "none" && (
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
            {!job && outdated && state.error && (
              <div className={styles.note} data-testid="brawlback-note">
                {state.error}
              </div>
            )}
            {state.error && !job && !outdated && (
              <div className={styles.error} data-testid="brawlback-error">
                {state.error}
              </div>
            )}

            {/* The card's switches together, above its buttons (Sarah's board, 2026-12-02: "put these switches next to
            eachother instead of the button being in the middle"). */}
            {done && (
              <div className={styles.toggle} data-testid="brawlback-crossplay">
                <Toggle value={crossplay} onChange={onCrossplay} label={Messages.crossplay()} />
              </div>
            )}
            {/* In every state: Home's button shows before an account is connected too (Sarah's board, 2026-12-02: "add a
            switch on the addons to hide the brawlback button. "Hide Brawlback on homepage.", default off."). */}
            <div className={styles.toggle} data-testid="brawlback-hide-home">
              <Toggle value={hideOnHome} onChange={onHideOnHome} label={Messages.hideOnHome()} />
            </div>
            {/* Under the switches, and only while Unranked also searches Brawlback (and not while outdated): no match of
            Brawlback's is played otherwise. */}
            {emissary && brawlbackSearchesToo(state) && <BrawlbackEmissaryNotice className={styles.emissary} />}
          </div>
          {signedIn && done && (
            <div className={styles.latency} data-testid="brawlback-latency">
              <label className={styles.latencyRow}>
                <span>{Messages.delay()}</span>
                <Dropdown
                  value={latency.delay}
                  options={framesOptions(BRAWLBACK_DELAY_CHOICES)}
                  onChange={(delay) => onLatency({ ...latency, delay })}
                />
              </label>
              <label className={styles.latencyRow}>
                <span>{Messages.buffer()}</span>
                <Dropdown
                  value={latency.buffer}
                  options={framesOptions(BRAWLBACK_BUFFER_CHOICES)}
                  onChange={(buffer) => onLatency({ ...latency, buffer })}
                />
              </label>
              <label className={styles.latencyRow}>
                <span>{Messages.maxPing()}</span>
                <Dropdown
                  value={latency.maxPing}
                  options={MAX_PING_OPTIONS}
                  onChange={(maxPing) => onLatency({ ...latency, maxPing })}
                />
              </label>
            </div>
          )}
        </div>

        {job ? (
          <div className={styles.job} data-testid="brawlback-job">
            <div className={styles.jobText}>{brawlbackJobLine(job)}</div>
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
            {setUp && needsDisc && (
              <Button size="small" variant="contained" color="secondary" onClick={onChooseDisc}>
                {AddonsSettingsMessages.chooseDisc()}
              </Button>
            )}
            {/* The set-up again: Retry after an error stopped it, Set up after Cancel did (nothing failed). While
                outdated Retry only looks again (the way on is a launcher update), so it is not the card's framed
                button. */}
            {((setUp && !needsDisc) || outdated) && (
              <Button
                size="small"
                variant={outdated ? "outlined" : "contained"}
                color="secondary"
                disabled={busy}
                onClick={onRetry}
                data-testid="brawlback-retry"
              >
                {state.error || outdated ? PagedListStatusMessages.retry() : GameSettingsMessages.emissarySetUp()}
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
            {status === "signedOut" && onDisk && (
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
