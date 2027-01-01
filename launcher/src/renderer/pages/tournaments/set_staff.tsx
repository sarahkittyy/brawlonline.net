import type { BracketSet, SetAction, StaffActName } from "@accounts/tournament_types";
import CampaignOutlinedIcon from "@mui/icons-material/CampaignOutlined";
import DoNotDisturbAltRoundedIcon from "@mui/icons-material/DoNotDisturbAltRounded";
import EditOutlinedIcon from "@mui/icons-material/EditOutlined";
import FlagRoundedIcon from "@mui/icons-material/FlagRounded";
import PauseRoundedIcon from "@mui/icons-material/PauseRounded";
import PersonOffOutlinedIcon from "@mui/icons-material/PersonOffOutlined";
import PlayArrowRoundedIcon from "@mui/icons-material/PlayArrowRounded";
import SwapHorizRoundedIcon from "@mui/icons-material/SwapHorizRounded";
import TimerOffOutlinedIcon from "@mui/icons-material/TimerOffOutlined";
import TimerOutlinedIcon from "@mui/icons-material/TimerOutlined";
import VisibilityOutlinedIcon from "@mui/icons-material/VisibilityOutlined";
import Button from "@mui/material/Button";
import CircularProgress from "@mui/material/CircularProgress";
import type { LiveGameEntry } from "@spectate/types";
import { clsx } from "clsx";
import React, { useState } from "react";

import { setLetter } from "@/lib/tournaments/bracket_layout";
import type { Outcome } from "@/lib/tournaments/line_score";
import { changedWinner, neededOf } from "@/lib/tournaments/line_score";
import { setPlayers, useWatchQueue } from "@/lib/tournaments/play";
import { playingElsewhere } from "@/lib/tournaments/staff";

import type { Confirm } from "./confirm";
import panel from "./set_panel.module.css";
import type { EventContext } from "./shared";
import { entryName, setRoundName } from "./shared";
import { TournamentsMessages as Messages } from "./tournaments.messages";
import styles from "./tournaments.module.css";

/**
 * The staff's half of a set's panel (set_panel.tsx): who won a game its players reported, who of the staff acted on
 * the set last, and their acts at its foot.
 */

/**
 * A game the room did not count and its players reported: who won it is the first and biggest thing the panel asks
 * of the staff. The answer is one more game for that side, which ends the set when it was the last it needed. Dismiss:
 * nobody won it, and it is played again.
 */
export const StaffRuling = ({
  set,
  name,
  busy,
  save,
  send,
}: {
  set: BracketSet;
  name: (slot: 0 | 1) => string;
  busy: boolean;
  /** Sends a new score, asking first when it ends the set. */
  save: (outcome: Outcome, label: string) => void;
  send: (action: SetAction) => Promise<boolean>;
}) => {
  const live = set.live!;
  const rule = (slot: 0 | 1) => {
    const score: [number, number] = [live.score[0], live.score[1]];
    score[slot] += 1;
    // (The score alone: the server knows it for one more game, and which stage it was quit on.)
    save(
      { action: { do: "score", score }, final: score[slot] >= neededOf(set.bestOf), score, resets: false },
      `${Messages.finalResult()} ${score.join("–")}`,
    );
  };
  return (
    <div className={panel.ruling} data-testid="set-ruling">
      <div className={panel.rulingHead}>
        <FlagRoundedIcon style={{ fontSize: 18 }} className={styles.problem} />
        <span className={styles.grow}>{Messages.whoWon(live.game)}</span>
        <button
          type="button"
          className={styles.linkButton}
          disabled={busy}
          data-testid="set-dismiss"
          onClick={() => void send({ do: "dismiss" })}
        >
          {Messages.dismiss()}
        </button>
      </div>
      <div className={panel.rulingSides}>
        {([0, 1] as const).map((slot) => (
          <Button
            key={slot}
            variant="contained"
            color="primary"
            disableElevation={true}
            disabled={busy}
            className={clsx(styles.frameButton, panel.rulingSide)}
            data-testid={`set-rule-${slot}`}
            onClick={() => rule(slot)}
          >
            {name(slot)}
          </Button>
        ))}
      </div>
    </div>
  );
};

/** An act of the staff by the word its button has. */
export function actName(what: StaffActName): string {
  switch (what) {
    case "report":
    case "score":
      return Messages.report();
    case "forfeit":
      return Messages.forfeit();
    case "forfeit-both":
      return Messages.forfeitBoth();
    case "dismiss":
      return Messages.dismiss();
    case "reset":
      return Messages.resetWord();
    case "hold":
      return Messages.hold();
    case "release":
      return Messages.release();
    case "call":
      return Messages.callAgain();
    case "stop-clock":
      return Messages.stopClock();
    case "start-clock":
      return Messages.startClock();
  }
}

/** Who of the staff acted on the set last, what and when; marked when they play in it. */
export const StaffAct = ({ set }: { set: BracketSet }) =>
  set.act ? (
    <div className={panel.lastAct} data-testid="set-last-act">
      <span className={styles.grow}>
        {set.act.name}: {actName(set.act.what)}
      </span>
      {set.act.own && <span className={clsx(styles.tag, styles.problem)}>{Messages.ownSet()}</span>}
      <span className={styles.dim}>
        {new Date(set.act.at).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" })}
      </span>
    </div>
  ) : null;

/** An absent player who is playing another event of the tournament right now: who, and which event. */
export const StaffElsewhere = ({ ctx, set }: { ctx: EventContext; set: BracketSet }) => (
  <>
    {([0, 1] as const).map((slot) => {
      const events = set.live?.players[slot].absent ? playingElsewhere(ctx.tournament, ctx.event, set, slot) : [];
      const id = set.entries[slot];
      return (
        events.length > 0 && (
          <div key={slot} className={panel.elsewhere} data-testid={`set-elsewhere-${slot}`}>
            <span className={styles.liveDot} />
            <span>{entryName(id != null ? ctx.entryById.get(id) : undefined)}</span>
            <span className={styles.dim}>
              {Messages.inGame()}: {events.join(", ")}
            </span>
          </div>
        )
      );
    })}
  </>
);

/** One of the staff's acts on a set: its icon over its name. */
const Tile = ({
  label,
  icon,
  busy,
  on = false,
  testId,
  onClick,
}: {
  label: string;
  icon: React.ReactElement;
  busy: boolean;
  /** A switch that is on (watching when the set starts). */
  on?: boolean;
  testId?: string;
  onClick: () => void;
}) => (
  <button
    type="button"
    className={panel.tile}
    disabled={busy}
    aria-pressed={on || undefined}
    data-testid={testId}
    onClick={onClick}
  >
    {icon}
    <span>{label}</span>
  </button>
);

/**
 * The staff's acts on a set (tournaments.md §16), at the panel's foot. The games themselves are entered in the
 * scoreboard above. A set being played: hold, call again, the clocks, watch, and the forfeits by side. A finished
 * set: correct its score, change its winner, and reset it, which names the sets played after it that go with it.
 * While a reported game waits for them ([`StaffRuling`]) the forfeits, which end the whole set, are behind a tile.
 */
export const StaffFoot = ({
  ctx,
  set,
  busy,
  send,
  game,
  onWatch,
  confirm,
  later,
  resetLabel,
  correcting,
  onCorrect,
  onChangeWinner,
  onForfeitBoth,
}: {
  ctx: EventContext;
  set: BracketSet;
  busy: boolean;
  send: (action: SetAction) => Promise<boolean>;
  /** Its game on the Spectate list, once there is one. */
  game: LiveGameEntry | undefined;
  onWatch: (game: LiveGameEntry) => void;
  confirm: (c: Confirm) => void;
  /** The finished sets played after this one with its players. */
  later: BracketSet[];
  resetLabel: string;
  correcting: boolean;
  onCorrect: () => void;
  onChangeWinner: (outcome: Outcome, label: string) => void;
  onForfeitBoth: () => void;
}) => {
  const { tournament, event } = ctx;
  const called = set.status === "ready";
  const done = set.status === "done";
  const queued = useWatchQueue((s) => s.waiting);
  const isQueued = queued?.code === tournament.code && queued.event === event.event && queued.set === set.id;
  const entries = set.entries.map((id) => (id != null ? ctx.entryById.get(id) : undefined));
  const name = (slot: 0 | 1) => entryName(entries[slot]);
  const uids = setPlayers(event, set);
  const size = { fontSize: 18 };
  const [forfeiting, setForfeiting] = useState(false);
  const hold = !done && (
    <>
      {set.held && !set.live?.disputed && (
        <Tile
          label={Messages.release()}
          icon={<PlayArrowRoundedIcon style={size} />}
          busy={busy}
          onClick={() => void send({ do: "release" })}
        />
      )}
      {!set.held && (
        <Tile
          label={Messages.hold()}
          icon={<PauseRoundedIcon style={size} />}
          busy={busy}
          testId="set-hold"
          onClick={() => void send({ do: "hold" })}
        />
      )}
    </>
  );
  if (set.status === "waiting") {
    // Only a hold can be put on a set whose players are not known yet (marked for the stream).
    return (
      <div className={panel.staffFoot} data-testid="set-staff">
        <div className={panel.tiles}>{hold}</div>
      </div>
    );
  }
  const swapped = done ? changedWinner(set, later.length) : null;
  const claimed = set.live?.claims.some((c) => c != null) ?? false;
  const forfeits = called && (!claimed || forfeiting);
  const resultOf = (s: BracketSet) => {
    const result = s.result;
    if (!result) {
      return "";
    }
    const side = (slot: 0 | 1) => {
      const id = s.entries[slot];
      return entryName(id != null ? ctx.entryById.get(id) : undefined);
    };
    const loser = result.winner === 0 ? 1 : 0;
    const played = result.how === "played";
    if (played) {
      return `${side(result.winner)} ${result.score[result.winner]}–${result.score[loser]} ${side(loser)}`;
    }
    return result.how === "both-forfeit"
      ? `${side(0)}, ${side(1)}: ${Messages.forfeit()}`
      : `${side(result.winner)} · ${side(loser)}: ${Messages.forfeit()}`;
  };

  return (
    <div className={panel.staffFoot} data-testid="set-staff">
      <div className={panel.tiles}>
        {hold}
        {called && (
          <>
            <Tile
              label={Messages.callAgain()}
              icon={<CampaignOutlinedIcon style={size} />}
              busy={busy}
              onClick={() => void send({ do: "call" })}
            />
            {set.live?.clockStopped ? (
              <Tile
                label={Messages.startClock()}
                icon={<TimerOutlinedIcon style={size} />}
                busy={busy}
                onClick={() => void send({ do: "start-clock" })}
              />
            ) : (
              <Tile
                label={Messages.stopClock()}
                icon={<TimerOffOutlinedIcon style={size} />}
                busy={busy}
                onClick={() => void send({ do: "stop-clock" })}
              />
            )}
            {/* Its game when it is on the Spectate list; until then, the launcher waits for it (decision 56). */}
            {!event.settings.game &&
              (game ? (
                <Tile
                  label={Messages.watch()}
                  icon={<VisibilityOutlinedIcon style={size} />}
                  busy={false}
                  onClick={() => onWatch(game)}
                />
              ) : (
                uids && (
                  <Tile
                    label={isQueued ? Messages.waiting() : Messages.watchWhenStarts()}
                    icon={
                      isQueued ? (
                        <CircularProgress size={16} color="inherit" />
                      ) : (
                        <VisibilityOutlinedIcon style={size} />
                      )
                    }
                    busy={false}
                    on={isQueued}
                    testId="set-watch-when"
                    onClick={() =>
                      isQueued
                        ? useWatchQueue.getState().clear()
                        : useWatchQueue
                            .getState()
                            .queue({ code: tournament.code, event: event.event, set: set.id, uids })
                    }
                  />
                )
              ))}
          </>
        )}
        {done && !correcting && (
          <>
            <Tile
              label={Messages.correctScore()}
              icon={<EditOutlinedIcon style={size} />}
              busy={busy}
              testId="set-correct"
              onClick={onCorrect}
            />
            {swapped && (
              <Tile
                label={Messages.changeWinner()}
                icon={<SwapHorizRoundedIcon style={size} />}
                busy={busy}
                testId="set-change-winner"
                onClick={() => onChangeWinner(swapped, Messages.changeWinner())}
              />
            )}
          </>
        )}
        {called && claimed && !forfeiting && (
          <Tile
            label={Messages.forfeit()}
            icon={<PersonOffOutlinedIcon style={size} />}
            busy={busy}
            testId="set-forfeit"
            onClick={() => setForfeiting(true)}
          />
        )}
        {set.objection && (
          <Tile
            label={Messages.dismiss()}
            icon={<DoNotDisturbAltRoundedIcon style={size} />}
            busy={busy}
            onClick={() => void send({ do: "dismiss" })}
          />
        )}
      </div>

      {forfeits && (
        <div className={clsx(styles.actRow, panel.forfeitRow)}>
          <span className={clsx(styles.problem, styles.grow)}>{Messages.forfeit()}</span>
          {([0, 1] as const).map((slot) => (
            <Button
              key={slot}
              size="small"
              variant="outlined"
              disabled={busy}
              className={clsx(styles.plainButton, panel.dangerButton)}
              data-testid={`set-forfeit-${slot}`}
              onClick={() =>
                confirm({
                  title: Messages.sure(`${Messages.forfeit()}: ${name(slot)}`),
                  act: Messages.forfeit(),
                  danger: true,
                  go: () => void send({ do: "forfeit", loser: slot }),
                })
              }
            >
              {name(slot)}
            </Button>
          ))}
          <Button
            size="small"
            variant="outlined"
            disabled={busy}
            className={clsx(styles.plainButton, panel.dangerButton)}
            data-testid="set-forfeit-both"
            onClick={() =>
              confirm({
                title: Messages.sure(`${Messages.forfeitBoth()}: ${Messages.dq()} ${name(0)}, ${name(1)}`),
                act: Messages.forfeitBoth(),
                danger: true,
                go: onForfeitBoth,
              })
            }
          >
            {Messages.both()}
          </Button>
        </div>
      )}

      {done && (
        <>
          {later.length > 0 && (
            <div className={panel.laterSets} data-testid="set-later">
              <span className={styles.dim}>{Messages.playedAfter()}</span>
              {later.map((s) => (
                <button key={s.id} type="button" className={panel.laterSet} onClick={() => ctx.openSet(s.id)}>
                  <b>{setLetter(s.id)}</b>
                  <span>{setRoundName(event, s)}</span>
                  <span className={styles.dim}>{resultOf(s)}</span>
                </button>
              ))}
            </div>
          )}
          <Button
            size="small"
            variant="outlined"
            disabled={busy}
            className={clsx(styles.plainButton, panel.dangerButton, panel.wideButton)}
            data-testid="set-reset"
            onClick={() =>
              confirm({
                title: Messages.sure(resetLabel),
                act: resetLabel,
                danger: true,
                go: () => void send({ do: "reset", ...(later.length > 0 ? { withLater: true } : {}) }),
              })
            }
          >
            {resetLabel}
          </Button>
        </>
      )}
    </div>
  );
};
