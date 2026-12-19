// Settings > Add-ons' Brawlback card (addons_settings.tsx), beside EmissaryRecomp's and in its shape: the player's
// Brawlback account with Disconnect, what is installed, the set-up that follows the sign-in by itself (Brawlback's
// Dolphin, Project+'s unchanged SD card, the disc's check) as EmissaryRecomp's download shows (what runs, its bytes, a
// bar and Cancel), and once it is done the "Unranked also searches Brawlback" switch and Open folder
// (docs/design/brawlback-crossplay.md). One thing to do at a time: Retry only after an error stopped the set-up (Set
// up after Cancel did), Choose disc image only when the disc is what stops it, Remove only once the account is
// disconnected (what was downloaded stays then). While Play Project+ with says EmissaryRecomp and the switch is on, the card says that
// Brawlback's matches don't use it. "outdated" (Brawlback's latest Dolphin refuses this launcher's tickets) is a state
// of its own: the account, that Dolphin's own words, and Retry; no switch. A newer Brawlback release installing
// itself is "Updating Brawlback" and its bar. Once set up, the match settings of Brawlback's own client (Delay, Buffer
// frames, Max ping) are rows under its switches. A pure view of BrawlbackState.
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
import Link from "@mui/material/Link";
import { clsx } from "clsx";
import { useEffect, useRef, useState } from "react";

import { PlayButtonMessages } from "@/app/header/play_button/play_button.messages";
import { BrawlbackEmissaryNotice } from "@/components/brawlback/brawlback_emissary_notice";
import { BrawlbackMark } from "@/components/brawlback/brawlback_mark";
import { Dropdown } from "@/components/form/dropdown";
import { PagedListStatusMessages } from "@/components/paged_list_status/paged_list_status.messages";
import { TwitchMessages } from "@/components/twitch/twitch.messages";
import { brawlbackInSetUp, brawlbackJobPercent, brawlbackSearchesToo } from "@/lib/brawlback/use_brawlback";
import { scrollBehavior } from "@/lib/motion/animations_off";
import { ModsMessages } from "@/pages/home/mods/mods.messages";

import { GameSettingsMessages } from "../game_settings/game_settings.messages";
import { SETTINGS_GROUP } from "../paths";
import {
  SettingActions,
  SettingBlock,
  SettingButton,
  SettingFacts,
  SettingGroup,
  SettingNote,
  SettingProgress,
  SettingRow,
  SettingToggle,
} from "../settings_kit";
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
      cardRef.current?.scrollIntoView?.({ block: "nearest", behavior: scrollBehavior() });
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
  const note =
    !job && status === "needsDisc" && state.disc.status === "none" ? (
      AddonsSettingsMessages.statusText("needsDisc")
    ) : !job && status === "discUnlisted" ? (
      <>
        {Messages.discUnlisted()}
        {state.disc.md5 && <div className={styles.md5}>{state.disc.md5}</div>}
      </>
    ) : !job && outdated && state.error ? (
      state.error
    ) : null;
  const error = state.error && !job && !outdated ? state.error : null;
  return (
    <SettingGroup
      id={SETTINGS_GROUP.brawlback}
      title={
        <>
          <BrawlbackMark size={15} />
          {BRAWLBACK_NAME}
        </>
      }
      titleText={BRAWLBACK_NAME}
      whole={true}
      panelRef={cardRef}
      panelClassName={clsx(flash && styles.flash)}
      panelProps={{ "data-testid": "brawlback-card", "data-status": status }}
    >
      {signedIn ? (
        <SettingRow
          testId="brawlback-account"
          label={
            <span className={styles.account}>
              <Avatar url={account.avatarUrl} />
              <span className={styles.accountName}>{account.displayName}</span>
            </span>
          }
        >
          <SettingButton disabled={busy} onClick={onDisconnect}>
            {TwitchMessages.disconnect()}
          </SettingButton>
        </SettingRow>
      ) : (
        <SettingBlock>
          <SettingNote>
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
          </SettingNote>
        </SettingBlock>
      )}

      {(signedIn || note || error) && (
        <SettingBlock stack={true}>
          {signedIn && (
            <SettingFacts
              facts={[
                {
                  label: AddonsSettingsMessages.installed(),
                  value: installed ? installed.version : AddonsSettingsMessages.notInstalled(),
                  strong: installed != null,
                  testId: "brawlback-installed",
                },
              ]}
            />
          )}
          {note && <SettingNote testId="brawlback-note">{note}</SettingNote>}
          {error && (
            <SettingNote error={true} testId="brawlback-error">
              {error}
            </SettingNote>
          )}
        </SettingBlock>
      )}

      {/* The card's switches together, above its buttons (Sarah's board, 2026-12-02). Under the first, and only
          while Unranked also searches Brawlback (and not while outdated): that EmissaryRecomp is not used for its
          matches; no match of Brawlback's is played otherwise. */}
      {done && (
        <SettingToggle
          testId="brawlback-crossplay"
          value={crossplay}
          onChange={onCrossplay}
          label={Messages.crossplay()}
          below={
            emissary &&
            brawlbackSearchesToo(state) && (
              <SettingBlock>
                <BrawlbackEmissaryNotice className={styles.emissary} />
              </SettingBlock>
            )
          }
        />
      )}
      {!done && emissary && brawlbackSearchesToo(state) && (
        <SettingBlock>
          <BrawlbackEmissaryNotice className={styles.emissary} />
        </SettingBlock>
      )}
      {/* In every state: Home's button shows before an account is connected too, unless the card's
          "Hide Brawlback on homepage." switch (default off) hides it (Sarah's board, 2026-12-02). */}
      <SettingToggle
        testId="brawlback-hide-home"
        value={hideOnHome}
        onChange={onHideOnHome}
        label={Messages.hideOnHome()}
      />

      {/* The match settings of Brawlback's own launcher (Sarah's board, 2026-12-04): its delay, buffer frames and
          max ping, a row each once it is set up. */}
      {signedIn && done && (
        <>
          <SettingRow label={Messages.delay()}>
            <Dropdown
              value={latency.delay}
              options={framesOptions(BRAWLBACK_DELAY_CHOICES)}
              onChange={(delay) => onLatency({ ...latency, delay })}
            />
          </SettingRow>
          <SettingRow label={Messages.buffer()}>
            <Dropdown
              value={latency.buffer}
              options={framesOptions(BRAWLBACK_BUFFER_CHOICES)}
              onChange={(buffer) => onLatency({ ...latency, buffer })}
            />
          </SettingRow>
          <SettingRow label={Messages.maxPing()}>
            <Dropdown
              value={latency.maxPing}
              options={MAX_PING_OPTIONS}
              onChange={(maxPing) => onLatency({ ...latency, maxPing })}
            />
          </SettingRow>
        </>
      )}

      {job ? (
        <SettingProgress
          testId="brawlback-job"
          text={brawlbackJobLine(job)}
          percent={job.total > 0 ? brawlbackJobPercent(job) : undefined}
          cancel={<SettingButton onClick={onCancelJob}>{AddonsSettingsMessages.cancel()}</SettingButton>}
        />
      ) : (
        <SettingActions
          end={
            status === "signedOut" &&
            onDisk && (
              <SettingButton
                kind="danger"
                startIcon={<DeleteOutlineRoundedIcon />}
                disabled={busy}
                onClick={onRemove}
                data-testid="brawlback-remove"
              >
                {AddonsSettingsMessages.remove()}
              </SettingButton>
            )
          }
        >
          {status === "signedOut" && (
            <SettingButton kind="main" disabled={busy} onClick={onConnect} data-testid="brawlback-connect">
              {TwitchMessages.connectAccount()}
            </SettingButton>
          )}
          {status === "signingIn" && (
            <>
              <SettingButton kind="main" busy={true} disabled={true} data-testid="brawlback-connect">
                {TwitchMessages.connectAccount()}
              </SettingButton>
              <SettingButton onClick={onCancelConnect}>{AddonsSettingsMessages.cancel()}</SettingButton>
            </>
          )}
          {setUp && needsDisc && (
            <SettingButton kind="main" onClick={onChooseDisc}>
              {AddonsSettingsMessages.chooseDisc()}
            </SettingButton>
          )}
          {/* The set-up again: Retry after an error stopped it, Set up after Cancel did (nothing failed). While
              outdated Retry only looks again (the way on is a launcher update), so it is not the card's framed
              button. */}
          {((setUp && !needsDisc) || outdated) && (
            <SettingButton
              kind={outdated ? undefined : "main"}
              disabled={busy}
              onClick={onRetry}
              data-testid="brawlback-retry"
            >
              {state.error || outdated ? PagedListStatusMessages.retry() : GameSettingsMessages.emissarySetUp()}
            </SettingButton>
          )}
          {done && (
            <SettingButton startIcon={<FolderOpenRoundedIcon />} onClick={onOpenFolder}>
              {AddonsSettingsMessages.openFolder()}
            </SettingButton>
          )}
        </SettingActions>
      )}
    </SettingGroup>
  );
};
