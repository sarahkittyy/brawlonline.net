import type { QueueTarget } from "@dolphin/hand_off_target";
import { QUEUE_RANKED, QUEUE_TWOS, QUEUE_UNRANKED } from "@dolphin/hand_off_target";
import TimerOutlinedIcon from "@mui/icons-material/TimerOutlined";
import Button from "@mui/material/Button";
import CircularProgress from "@mui/material/CircularProgress";
import Tooltip from "@mui/material/Tooltip";
import { clsx } from "clsx";
import type React from "react";

import { BrawlbackToggle } from "@/components/brawlback/brawlback_toggle";
import { formatEta } from "@/lib/queue/queue_eta";
import { BrawlbackMessages } from "@/pages/settings/addons_settings/brawlback.messages";

import { PlayButtonsMessages as Messages } from "./play_buttons.messages";
import styles from "./play_buttons.module.css";

export type PlayButtonsBrawlback =
  | { on: boolean; updating?: boolean; onChange: (on: boolean) => void }
  | { onSetUp: () => void };

/**
 * A ticked game's picture after a row's status, and its players in that mode (a badge; none at 0 or absent). `out`:
 * the row's Play leaves it out of the search now (its files are still to download, or downloading): dimmed.
 */
export type RowGame = { key: string; art: React.ReactNode; players?: number; out?: boolean };

export type PlayButtonsViewProps = {
  /** The switched-to game has the 2v2 queue (Project+; not Cobalt or REX, too few players for one). Default true. */
  twos?: boolean;
  /** Ranked is there (a game without it: P+ Ex, vBrawl, the machine games; docs/design/every-game.md §3). Default true. */
  ranked?: boolean;
  /**
   * With games ticked on Home (docs/design/every-game.md §1): each row's games when it has two or more, as pictures
   * after its status, each game but Project+ with a badge of its players (searching and in a match, as a lone game's
   * "X in game"). Absent: no pictures (a row of one game). A row none of the ticked games has is not there.
   */
  games?: { unranked?: readonly RowGame[]; ranked?: readonly RowGame[]; twos?: readonly RowGame[] };
  /**
   * A row whose one ticked game is not Project+: that game's players, searching and in a match together, "X in game",
   * in place of the ETA (the number its badge says beside other games); null while unknown (the space kept). 2v2's
   * lone game gives its counts as twosQueue / twosPlaying.
   */
  inGame?: { unranked?: number | null; ranked?: number | null };
  /**
   * Rows without Project+ among their ticked games: no ETA (it is Project+'s wait; the other games' players are their
   * badges).
   */
  noEta?: { unranked?: boolean; ranked?: boolean };
  /**
   * 2v2's players as one number ("X in game") when two or more ticked games have it, none of them Project+; absent:
   * twosQueue / twosPlaying (Project+'s, or the lone game's).
   */
  twosCount?: number;
  /** Players searching 2v2 (`GET /v1/rooms` `queues.twos`); absent while unknown (logged out, the list not read yet). */
  twosQueue?: number;
  /** Players in a 2v2 match (`playing.twos`); absent while unknown or from an older server (then not shown). */
  twosPlaying?: number;
  /** How long Unranked and Ranked searches wait this hour (`queueEta`); absent while unknown. null: "10+ min". */
  etas?: { unranked: number | null; ranked: number | null };
  /** The queue being handed to the game (its button shows a spinner, both wait). */
  starting?: QueueTarget;
  /** A row whose games are all still to download (or downloading): not playable until they are here. */
  blocked?: { unranked?: boolean; ranked?: boolean; twos?: boolean };
  /**
   * Brawlback's button beside Unranked's (docs/design/brawlback-crossplay.md); absent where Brawlback can't be used
   * (macOS) or its state is not read yet. Once its set-up is done: `on` (Unranked also searches Brawlback, Settings
   * `brawlbackCrossplay`), `updating` (a newer Brawlback release is being installed). Before it (no account, the set-up): `onSetUp` only.
   */
  brawlback?: PlayButtonsBrawlback;
  /** `anchor`: the button, for a pick of the game when several ticked games have that search. */
  onPlay: (queue: QueueTarget, anchor: HTMLElement) => void;
};

/**
 * Play's three buttons, stacked on the left of the ranked card (docs/design/launcher-redesign.md §8): each with its
 * status on its right. Unranked and Ranked show the stopwatch and the hour's ETA (players searching is 0-2 at most
 * hours, so it told nothing; Sarah's board, 2026-11-14); 2v2 keeps its counts ("2 in queue · 8 in game"). A game
 * without the 2v2 queue (Cobalt, REX: too few players for one) has no 2v2 row. With games ticked on Home other than
 * Project+ alone (board card, 2026-12-08): Unranked and Ranked keep Project+'s ETA while it is ticked, and a row of
 * two or more games has their pictures after it, every game but P+ with its players in that mode as a badge
 * (searching and in a match). A row of one game other than P+ has that same number, "X in game", in place of the
 * ETA (board cards, 2026-12-08 and 2026-12-09); 2v2 always has its count ("X in queue · Y in game", Project+'s or the
 * lone game's, else every ticked game's together).
 *
 * Brawlback crossplay (docs/design/brawlback-crossplay.md): Brawlback's logo is a small button after Unranked's ETA,
 * crossed out while Unranked does not search Brawlback: the one thing of Brawlback's here. A player without a
 * Brawlback account (or during its set-up) sees it crossed out, and it takes them to Settings > Add-ons' Brawlback card
 * (Sarah's board, 2026-12-02). A line under the row only while Brawlback is being updated. Not that EmissaryRecomp does
 * not play Brawlback's matches: that is self-explanatory once one opens (Sarah's board, 2026-12-02); Settings says it.
 */
export const PlayButtonsView = ({
  twos = true,
  ranked = true,
  games,
  inGame,
  noEta,
  twosCount,
  twosQueue,
  twosPlaying,
  etas,
  starting,
  blocked,
  brawlback,
  onPlay,
}: PlayButtonsViewProps) => (
  <div className={clsx(styles.buttons, brawlback && styles.withBrawlback)}>
    <div className={styles.play}>
      <PlayButton
        label={Messages.playUnranked()}
        tooltip={Messages.playUnrankedTooltip()}
        starting={starting === QUEUE_UNRANKED}
        disabled={starting != null || !!blocked?.unranked}
        onClick={(anchor) => onPlay(QUEUE_UNRANKED, anchor)}
        testId="play-unranked"
      />
      {brawlback ? (
        <span className={styles.status}>
          <RowStatus
            inGame={inGame?.unranked}
            noEta={noEta?.unranked}
            seconds={etas?.unranked}
            testId="play-unranked"
          />
          {"onChange" in brawlback ? (
            <BrawlbackToggle on={brawlback.on} disabled={starting != null} onChange={brawlback.onChange} />
          ) : (
            <BrawlbackToggle onSetUp={brawlback.onSetUp} />
          )}
          <Pictures games={games?.unranked} testId="play-unranked-games" />
        </span>
      ) : games?.unranked || inGame?.unranked !== undefined ? (
        <span className={styles.status}>
          <RowStatus
            inGame={inGame?.unranked}
            noEta={noEta?.unranked}
            seconds={etas?.unranked}
            testId="play-unranked"
          />
          <Pictures games={games?.unranked} testId="play-unranked-games" />
        </span>
      ) : (
        <Eta seconds={etas?.unranked} testId="play-unranked-eta" />
      )}
    </div>
    <BrawlbackLines brawlback={setUp(brawlback)} />
    {ranked && (
      <div className={styles.play}>
        <PlayButton
          label={Messages.playRanked()}
          tooltip={Messages.playRankedTooltip()}
          starting={starting === QUEUE_RANKED}
          disabled={starting != null || !!blocked?.ranked}
          onClick={(anchor) => onPlay(QUEUE_RANKED, anchor)}
          testId="play-ranked"
        />
        {games?.ranked || inGame?.ranked !== undefined ? (
          <span className={styles.status}>
            <RowStatus inGame={inGame?.ranked} noEta={noEta?.ranked} seconds={etas?.ranked} testId="play-ranked" />
            <Pictures games={games?.ranked} testId="play-ranked-games" />
          </span>
        ) : (
          <Eta seconds={etas?.ranked} testId="play-ranked-eta" />
        )}
      </div>
    )}
    {twos && (
      <div className={styles.play}>
        <PlayButton
          label={Messages.playTwos()}
          tooltip={Messages.playTwosTooltip()}
          starting={starting === QUEUE_TWOS}
          disabled={starting != null || !!blocked?.twos}
          onClick={(anchor) => onPlay(QUEUE_TWOS, anchor)}
          testId="play-twos"
        />
        <span className={styles.status}>
          {twosCount != null ? (
            <InGame players={twosCount} testId="play-twos-count" />
          ) : (
            // Kept in the layout while unknown, so the row does not move when the count comes in.
            <span
              className={styles.count}
              data-testid="play-twos-count"
              style={{ visibility: twosQueue == null ? "hidden" : undefined }}
            >
              {Messages.inQueue(twosQueue ?? 0)}
              {twosQueue != null && twosPlaying != null && ` · ${Messages.inGame(twosPlaying)}`}
            </span>
          )}
          <Pictures games={games?.twos} testId="play-twos-games" />
        </span>
      </div>
    )}
  </div>
);

/** Brawlback's set-up is done: its button is the setting, and the lines under Unranked's row can apply. */
const setUp = (brawlback: PlayButtonsBrawlback | undefined) =>
  brawlback && "onChange" in brawlback ? brawlback : undefined;

/** Under Unranked's row: "Updating Brawlback"; mostly nothing. */
const BrawlbackLines = ({ brawlback }: { brawlback: ReturnType<typeof setUp> }) => {
  if (!brawlback?.updating) {
    return null;
  }
  return (
    <div className={clsx(styles.brawlbackNote, styles.updating)} data-testid="brawlback-updating">
      {BrawlbackMessages.updating()}
    </div>
  );
};

/** A row's ticked games: their pictures, each with its players as a badge (none at 0); one left out dimmed. */
const Pictures = ({ games, testId }: { games?: readonly RowGame[]; testId: string }) =>
  games && games.length > 0 ? (
    <span className={styles.games} data-testid={testId}>
      {games.map((g) => (
        <span
          key={g.key}
          className={clsx(styles.pic, g.out && styles.picOut)}
          data-game={g.key}
          data-out={g.out ? "" : undefined}
        >
          {g.art}
          {g.players != null && g.players > 0 && <span className={styles.badge}>{g.players}</span>}
        </span>
      ))}
    </span>
  ) : null;

/**
 * Unranked's or Ranked's status before its pictures: a lone game's "X in game" (`inGame` given, null while unknown),
 * else Project+'s ETA unless `noEta`.
 */
const RowStatus = ({
  inGame,
  noEta,
  seconds,
  testId,
}: {
  inGame: number | null | undefined;
  noEta: boolean | undefined;
  seconds: number | null | undefined;
  testId: string;
}) =>
  inGame !== undefined ? (
    <InGame players={inGame} testId={`${testId}-count`} />
  ) : noEta ? null : (
    <Eta seconds={seconds} testId={`${testId}-eta`} />
  );

/** "X in game"; kept in the layout while unknown (null), so the row does not move when it comes in. */
const InGame = ({ players, testId }: { players: number | null; testId: string }) => (
  <span className={styles.count} data-testid={testId} style={{ visibility: players == null ? "hidden" : undefined }}>
    {Messages.inGame(players ?? 0)}
  </span>
);

/** The stopwatch and the ETA; nothing while it is unknown. */
const Eta = ({ seconds, testId }: { seconds: number | null | undefined; testId: string }) => (
  <Tooltip title={Messages.etaTooltip()} placement="bottom" disableInteractive={true}>
    <span
      className={styles.count}
      data-testid={testId}
      style={{ visibility: seconds === undefined ? "hidden" : undefined }}
    >
      <TimerOutlinedIcon className={styles.etaIcon} />
      {seconds !== undefined && formatEta(seconds)}
    </span>
  </Tooltip>
);

const PlayButton = ({
  label,
  tooltip,
  starting,
  disabled,
  onClick,
  testId,
}: {
  label: string;
  tooltip: string;
  starting: boolean;
  disabled: boolean;
  onClick: (anchor: HTMLElement) => void;
  testId: string;
}) => (
  <Tooltip title={tooltip} placement="bottom" enterDelay={400} disableInteractive={true}>
    <span className={styles.buttonSlot}>
      <Button
        variant="contained"
        color="primary"
        disableElevation={true}
        disabled={disabled}
        onClick={(e) => onClick(e.currentTarget)}
        data-testid={testId}
        className={styles.button}
      >
        {/* The spinner takes the label's place, so the button keeps its width. */}
        <span style={{ visibility: starting ? "hidden" : undefined }}>{label}</span>
        {starting && <CircularProgress color="inherit" size={16} className={styles.spinner} />}
      </Button>
    </span>
  </Tooltip>
);
