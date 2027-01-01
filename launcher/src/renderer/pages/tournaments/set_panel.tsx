import type { BracketSet, SetAction, Tournament } from "@accounts/tournament_types";
import { stageInfo } from "@common/stages";
import AccessTimeRoundedIcon from "@mui/icons-material/AccessTimeRounded";
import AlternateEmailRoundedIcon from "@mui/icons-material/AlternateEmailRounded";
import CheckRoundedIcon from "@mui/icons-material/CheckRounded";
import CloseRoundedIcon from "@mui/icons-material/CloseRounded";
import FlagOutlinedIcon from "@mui/icons-material/FlagOutlined";
import MeetingRoomOutlinedIcon from "@mui/icons-material/MeetingRoomOutlined";
import VisibilityOutlinedIcon from "@mui/icons-material/VisibilityOutlined";
import Button from "@mui/material/Button";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import type { LiveGameEntry } from "@spectate/types";
import { clsx } from "clsx";
import React, { useEffect, useRef, useState } from "react";

import { errorText, tournamentApi } from "@/lib/tournaments/api";
import { setLetter } from "@/lib/tournaments/bracket_layout";
import { openStaffThread } from "@/lib/tournaments/chat";
import { useClock } from "@/lib/tournaments/clock";
import type { Games, Outcome } from "@/lib/tournaments/line_score";
import {
  canToggle,
  countOf,
  isWhole,
  knownGames,
  playedAfter,
  sameGames,
  staffOutcome,
  toggleCell,
} from "@/lib/tournaments/line_score";
import { openSetRoom, setRoomCode } from "@/lib/tournaments/other_games";
import { act, useTournaments } from "@/lib/tournaments/use_tournaments";
import { getCharacterIcon } from "@/lib/utils";

import type { Confirm } from "./confirm";
import { ConfirmPopup } from "./confirm";
import { SetChatButton } from "./set_chat";
import panel from "./set_panel.module.css";
import { StaffAct, StaffElsewhere, StaffFoot, StaffRuling } from "./set_staff";
import type { EventContext } from "./shared";
import {
  clockText,
  EntryLabel,
  entryName,
  setLook,
  setRoundName,
  SetStateIcon,
  sideForfeited,
  sourceLabel,
} from "./shared";
import { TournamentsMessages as Messages } from "./tournaments.messages";
import styles from "./tournaments.module.css";

/** One act at a time: the button that sent it dims, and the server's sentence shows where it was sent from. */
export function useAct() {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | undefined>();
  const run = async (call: () => Promise<Tournament | void | unknown>): Promise<boolean> => {
    setBusy(true);
    setError(undefined);
    try {
      await call();
      return true;
    } catch (err) {
      setError(errorText(err));
      return false;
    } finally {
      setBusy(false);
    }
  };
  return { busy, error, run, say: setError, clearError: () => setError(undefined) };
}

/**
 * A set, opened from the bracket, the feed or the event's line (docs/design/tournaments-ui.md §3.3, the
 * line score). The scoreboard is a table: a row per side, a column per game,
 * the winner of each game ticked, the set's score at the right. Under it the set's state, then what a player of
 * the set does; at the panel's foot Ask TOs and, for the staff, their acts. Where the viewer may enter games (the
 * staff; a player of an Other Games set), the same table's cells are the boxes they tick, and the button that
 * saves says what it saves. It sits over the page's right side; the bracket stays live behind it. Esc closes it.
 */
export const SetPanel = ({
  ctx,
  set,
  game,
  onWatch,
}: {
  ctx: EventContext;
  set: BracketSet;
  game: LiveGameEntry | undefined;
  onWatch: (game: LiveGameEntry) => void;
}) => {
  const { tournament, event, skew } = ctx;
  const now = useClock(set.status !== "waiting");
  const { busy, error, run, say, clearError } = useAct();
  const [confirm, setConfirm] = useState<Confirm | null>(null);
  const [reporting, setReporting] = useState(false);
  // A finished set's games are changed only after "Correct score".
  const [correcting, setCorrecting] = useState(false);
  // An act goes with the set as it is on screen: when somebody changed it meanwhile (another TO, a game that was
  // counted) the server says so instead, and the panel shows what it is now.
  const send = (action: SetAction) => whenChanged(run(() => act(sendSet(action))));
  const sendSet = (action: SetAction) =>
    tournamentApi.set(tournament.code, event.event, set.id, action, ctx.canModerate ? set.seen : undefined);
  const whenChanged = async (sent: Promise<boolean>) => {
    const ok = await sent;
    if (!ok) {
      void useTournaments.getState().refresh(tournament.code);
    }
    return ok;
  };

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !(e.target instanceof HTMLInputElement)) {
        ctx.openSet(null);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const entries = set.entries.map((id) => (id != null ? ctx.entryById.get(id) : undefined));
  const look = setLook(set);
  const mySlot = event.you?.entry != null ? set.entries.indexOf(event.you.entry) : -1;
  const called = set.status === "ready";
  const done = set.status === "done";
  const live = set.live;
  const serverNow = now / 1000 + skew;
  const canObject =
    mySlot >= 0 &&
    done &&
    !set.objection &&
    set.endedAt != null &&
    serverNow < set.endedAt + event.settings.objectSeconds;
  const sideName = (slot: 0 | 1) => entryName(entries[slot]) || sourceLabel(set.from[slot]);
  // An Other Games event's set (tournaments.md §19): played in a room its players open, followed by who is in
  // it only, and its score reported by a player.
  const og = event.settings.game != null;
  const room = og ? setRoomCode(event, set) : null;

  // The games: what the set has, and the viewer's draft of them where they may enter games.
  const known = knownGames(set);
  const knownKey = known.games.join("");
  const [draft, setDraft] = useState<Games>(known.games);
  // Another set, or its games moved under the draft: start from what the set has.
  const before = useRef({ set: set.id, games: known.games });
  useEffect(() => {
    // Games ticked here and not saved, when somebody else changed the set: they are gone, and that is said.
    const was = before.current;
    if (was.set === set.id && !sameGames(draft, was.games) && !sameGames(draft, known.games)) {
      say(Messages.setChanged());
    }
    before.current = { set: set.id, games: known.games };
    setDraft(known.games);
    setCorrecting(false);
    setReporting(false);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [set.id, set.status, knownKey]);
  // (What was refused stays said while the set's news comes in.)
  // eslint-disable-next-line react-hooks/exhaustive-deps
  useEffect(() => clearError(), [set.id]);
  const staffEdits = ctx.canModerate && (called || (done && correcting));
  const playerEdits = !ctx.canModerate && og && called && mySlot >= 0 && live?.reportable === true;
  const editing = staffEdits || playerEdits;
  const shown = editing ? draft : known.ordered ? known.games : [];
  const score = editing ? countOf(draft) : set.result?.score ?? live?.score ?? null;
  const later = done ? playedAfter(event.bracket?.sets ?? [], set.id) : [];
  const laterLetters = later.map((s) => setLetter(s.id));
  const resetLabel = Messages.resetSets([setLetter(set.id), ...laterLetters]);

  /** Sends what a draft (or a change of winner) comes to, asking first when it ends the set or resets others. */
  const save = (outcome: Outcome, label: string) => {
    const go = () => void send(outcome.action);
    if (outcome.resets) {
      setConfirm({ title: Messages.sure(`${label}: ${resetLabel}`), act: label, go });
    } else if (outcome.final) {
      setConfirm({
        title: Messages.sure(`${label}: ${sideName(0)} ${outcome.score.join("–")} ${sideName(1)}`),
        act: label,
        go,
      });
    } else {
      go();
    }
  };
  /**
   * Neither side came: both forfeit the set, and both are out of the bracket. The server's `forfeit-both` sends
   * one of them on by a coin's toss (a bracket needs someone to), who would then play on as if they had won, and
   * the other would play on in the losers' bracket. So both entries are disqualified after it: whatever set either
   * reaches is forfeited. Staff put one back from Entrants.
   */
  const forfeitBoth = () =>
    whenChanged(
      run(async () => {
        await act(sendSet({ do: "forfeit-both" }));
        for (const entry of entries) {
          const member = entry?.members[0];
          if (member && !entry.out) {
            await act(tournamentApi.player(tournament.code, event.event, member.uid, { do: "disqualify" }));
          }
        }
      }),
    );
  const staffSave = staffEdits ? staffOutcome(set, draft, later.length) : null;
  const staffSaveLabel = staffSave
    ? staffSave.final
      ? `${Messages.finalResult()} ${staffSave.score.join("–")}`
      : Messages.saveScore(staffSave.score[0], staffSave.score[1])
    : "";
  const playerWhole = playerEdits && isWhole(draft, set.bestOf);

  // A game the room did not count (it was quit): what its players said of it.
  const claims = live?.claims ?? [null, null];
  const claimed = claims.some((c) => c != null);
  const quitColumn = claimed && live ? live.game - 1 : -1;
  const between = !og && called && live?.phase === "setup" && !live.disputed;
  const mine = mySlot >= 0 ? claims[mySlot] : null;
  const theirs = mySlot >= 0 ? claims[1 - mySlot] : null;

  const columns = Array.from({ length: set.bestOf }, (_, i) => i);
  const cell = (slot: 0 | 1, column: number) => {
    const winner = shown[column];
    const lit = winner === slot;
    if (editing) {
      return (
        <button
          key={column}
          type="button"
          className={clsx(panel.lineCell, panel.lineBox, lit && panel.lineWon)}
          disabled={busy || !canToggle(draft, column, set.bestOf)}
          aria-label={`${Messages.game(column + 1)}: ${sideName(slot)}`}
          aria-pressed={lit}
          data-testid={`set-cell-${slot}-${column}`}
          onClick={() => setDraft(toggleCell(draft, column, slot, set.bestOf))}
        >
          {lit && <CheckRoundedIcon style={{ fontSize: 16 }} />}
        </button>
      );
    }
    // A player's report of the quit game, not counted yet: an outlined tick where they say it went.
    if (column === quitColumn && winner == null) {
      const said = claims.includes(slot);
      return (
        <span key={column} className={clsx(panel.lineCell, said && panel.lineClaim)}>
          {said ? <CheckRoundedIcon style={{ fontSize: 16 }} /> : "·"}
        </span>
      );
    }
    const characters = known.ordered ? set.games?.[column]?.characters?.[slot] : undefined;
    const icon = characters && characters.length === 1 ? characters[0] : undefined;
    return (
      <span key={column} className={clsx(panel.lineCell, lit && panel.lineWon)}>
        {icon != null && winner != null ? (
          <img src={getCharacterIcon(icon)} alt="" />
        ) : lit ? (
          <CheckRoundedIcon style={{ fontSize: 16 }} />
        ) : (
          "·"
        )}
      </span>
    );
  };

  const stages = known.ordered ? (set.games ?? []).filter((g) => g.stage != null) : [];

  return (
    <aside className={clsx(styles.setPanel, panel.wide)} data-testid="set-panel">
      <div className={styles.panelHead}>
        <span className={styles.panelLetter}>{setLetter(set.id)}</span>
        <span className={styles.panelRound}>{setRoundName(event, set)}</span>
        <span className={styles.roundBestOf}>{Messages.bestOf(set.bestOf)}</span>
        <span className={styles.grow} />
        <IconButton size="small" aria-label={Messages.close()} onClick={() => ctx.openSet(null)}>
          <CloseRoundedIcon fontSize="small" />
        </IconButton>
      </div>

      {/* The line score: a row per side, a column per game. */}
      <div
        className={panel.lineScore}
        style={{ "--games": set.bestOf } as React.CSSProperties}
        data-games={set.bestOf}
        data-testid="set-line-score"
      >
        <span className={panel.lineLead} />
        {columns.map((column) => (
          <span key={column} className={clsx(panel.lineNumber, column === quitColumn && panel.lineQuit)}>
            {column + 1}
          </span>
        ))}
        <span />
        {([0, 1] as const).map((slot) => {
          const entry = entries[slot];
          const won = set.result?.winner === slot;
          const lost = set.result != null && !won;
          const player = live?.players[slot];
          return (
            <React.Fragment key={slot}>
              <span className={styles.sideSeed}>{entry?.seed ?? ""}</span>
              <span className={clsx(panel.lineSide, won && styles.won, lost && styles.lost)}>
                {entry ? (
                  <EntryLabel entry={entry} className={styles.sideName} links={true} stack={true} />
                ) : (
                  <span className={clsx(styles.sideName, styles.sideFrom)}>{sourceLabel(set.from[slot])}</span>
                )}
              </span>
              <span className={panel.lineClock}>
                {player?.absent && <span className={styles.absentMark}>{Messages.absent()}</span>}
                {player?.deadline != null && !player.absent && (
                  <span className={styles.clock}>{clockText(player.deadline, skew, now)}</span>
                )}
                {og && called && player && player.owed == null && (
                  <Tooltip title={Messages.inRoom()} placement="top" disableInteractive={true}>
                    <MeetingRoomOutlinedIcon
                      className={styles.ok}
                      style={{ fontSize: 16 }}
                      aria-label={Messages.inRoom()}
                    />
                  </Tooltip>
                )}
              </span>
              {columns.map((column) => cell(slot, column))}
              <span
                className={clsx(panel.lineTotal, lost && styles.lost)}
                data-forfeit={(sideForfeited(set, slot) && !editing) || undefined}
                data-testid={`set-score-${slot}`}
              >
                {sideForfeited(set, slot) && !editing ? Messages.forfeit() : score ? score[slot] : ""}
              </span>
            </React.Fragment>
          );
        })}
      </div>

      <div className={styles.panelState} data-look={look}>
        <SetStateIcon set={set} />
        <span>
          {set.objection
            ? Messages.objection()
            : live?.disputed
            ? Messages.disputed()
            : look === "held"
            ? Messages.held()
            : look === "playing"
            ? og
              ? Messages.inGame()
              : Messages.game(live?.game ?? 1)
            : look === "called"
            ? Messages.called()
            : done
            ? Messages.done()
            : ""}
        </span>
        {live?.otherCard && <span className={styles.tag}>{Messages.otherCard()}</span>}
        {live?.clockStopped && <span className={styles.tag}>{Messages.clockStopped()}</span>}
        {live?.cannotConnect && <span className={clsx(styles.tag, styles.problem)}>{Messages.cannotConnect()}</span>}
        {live?.alteredRules && <span className={styles.tag}>{Messages.alteredRules()}</span>}
        <span className={styles.grow} />
        {/* The staff's changed games: the button says what it saves. */}
        {staffSave && (
          <Button
            size="small"
            variant="contained"
            color="primary"
            disableElevation={true}
            disabled={busy}
            className={styles.plainButton}
            data-testid="set-save"
            onClick={() => save(staffSave, staffSaveLabel)}
          >
            {staffSaveLabel}
          </Button>
        )}
        {staffEdits && (correcting || !sameGames(draft, known.games)) && (
          <Button
            size="small"
            color="inherit"
            className={styles.plainButton}
            onClick={() => {
              setDraft(known.games);
              setCorrecting(false);
            }}
          >
            {Messages.cancel()}
          </Button>
        )}
        {/* An Other Games set has no watching: a TO comes into its room, as a third player (decision 73). */}
        {og && room && mySlot < 0 && ctx.canModerate && (
          <Button
            size="small"
            color="inherit"
            variant="outlined"
            disabled={busy}
            className={styles.plainButton}
            data-testid="set-join-room"
            onClick={() => void run(() => openSetRoom(tournament.code, event.event, set.id))}
          >
            {Messages.join()}
          </Button>
        )}
        {game && !og && !ctx.canModerate && (
          <Button
            size="small"
            color="inherit"
            variant="outlined"
            className={styles.plainButton}
            startIcon={<VisibilityOutlinedIcon />}
            onClick={() => onWatch(game)}
          >
            {Messages.watch()}
          </Button>
        )}
      </div>

      {ctx.canModerate && called && <StaffElsewhere ctx={ctx} set={set} />}
      {/* A game its players reported: who won it is the staff's to say, before anything else here. */}
      {ctx.canModerate && called && claimed && live && (
        <StaffRuling set={set} name={sideName} busy={busy} save={save} send={send} />
      )}

      {/* A finished set's stages, by game. */}
      {done && stages.length > 0 && (
        <ol className={panel.stageList}>
          {(set.games ?? []).map((g, i) => (
            <li key={i}>
              <span className={styles.gameNumber}>{i + 1}</span>
              <span className={panel.stageName}>{g.stage != null ? stageInfo(g.stage)?.name ?? "" : ""}</span>
              <span className={styles.dim}>{sideName(g.winner)}</span>
            </li>
          ))}
        </ol>
      )}

      {/* A player of an Other Games set ticks who won each game, then reports the set. */}
      {playerEdits && (
        <Button
          variant="outlined"
          color="inherit"
          disabled={busy || !playerWhole}
          className={clsx(styles.plainButton, panel.wideButton)}
          data-testid="set-report"
          onClick={() => {
            const result = countOf(draft);
            setConfirm({
              title: Messages.sure(`${Messages.report()}: ${sideName(0)} ${result.join("–")} ${sideName(1)}`),
              act: Messages.report(),
              go: () => void send({ do: "result", score: result }),
            });
          }}
        >
          {Messages.report()} {countOf(draft).join("–")}
        </Button>
      )}

      {/* A game that was quit: the room did not count it, so its players say who won it (decision 22). */}
      {live && claimed && (
        <div className={panel.quit} data-testid="set-claims">
          <div className={panel.quitHead}>
            <FlagOutlinedIcon style={{ fontSize: 16 }} />
            <span>{Messages.gameQuit(live.game)}</span>
            <span className={styles.grow} />
            {live.confirmBy != null && (
              <span className={panel.quitClock}>
                <AccessTimeRoundedIcon style={{ fontSize: 14 }} />
                {clockText(live.confirmBy, skew, now)}
              </span>
            )}
          </div>
          {([0, 1] as const).map((slot) => {
            const claim = claims[slot];
            return (
              claim != null && (
                <div key={slot} className={panel.quitLine}>
                  <span className={styles.dim}>{Messages.reportOf(sideName(slot))}</span>
                  <span>{Messages.wonBy(sideName(claim))}</span>
                </div>
              )
            );
          })}
          {/* The other player's report waits for this one: agree, or say otherwise (a dispute, for the staff). */}
          {between && theirs != null && mine == null && (
            <div className={styles.actRow}>
              <Button
                variant="contained"
                color="primary"
                disableElevation={true}
                disabled={busy}
                className={styles.frameButton}
                style={{ flex: 1 }}
                data-testid="set-confirm-game"
                onClick={() => void send({ do: "game", winner: theirs })}
              >
                {Messages.confirm()}
              </Button>
              <Button
                size="small"
                variant="outlined"
                disabled={busy}
                className={clsx(styles.plainButton, panel.dangerButton)}
                data-testid="set-dispute-game"
                onClick={() =>
                  setConfirm({
                    title: Messages.sure(`${Messages.dispute()}: ${Messages.gameQuit(live.game)}`),
                    act: Messages.dispute(),
                    go: () => void send({ do: "game", winner: mySlot as 0 | 1 }),
                  })
                }
              >
                {Messages.dispute()}
              </Button>
            </div>
          )}
        </div>
      )}
      {between && live?.reportable && mySlot >= 0 && !claimed && (
        <div className={panel.quit}>
          {reporting ? (
            <>
              <div className={panel.quitHead}>
                <FlagOutlinedIcon style={{ fontSize: 16 }} />
                <span>{Messages.gameQuit(live.game)}</span>
                <span className={styles.grow} />
                <button type="button" className={styles.linkButton} onClick={() => setReporting(false)}>
                  {Messages.cancel()}
                </button>
              </div>
              <div className={styles.actRow}>
                {([0, 1] as const).map((slot) => (
                  <Button
                    key={slot}
                    size="small"
                    color="inherit"
                    variant="outlined"
                    disabled={busy}
                    className={clsx(styles.plainButton, styles.grow)}
                    data-testid={`set-game-won-${slot}`}
                    onClick={() => void send({ do: "game", winner: slot })}
                  >
                    {Messages.wonBy(sideName(slot))}
                  </Button>
                ))}
              </div>
            </>
          ) : (
            <button
              type="button"
              className={styles.linkButton}
              data-testid="set-report-quit"
              onClick={() => setReporting(true)}
            >
              {Messages.reportQuit()}
            </button>
          )}
        </div>
      )}

      {error && <p className={styles.error}>{error}</p>}
      <span className={styles.grow} />

      {(mySlot >= 0 || ctx.canModerate) && ctx.uid && (
        <div className={styles.actRow}>
          <SetChatButton ctx={ctx} set={set} />
          {/* (A TO who plays asks the other TOs; the only one has nobody to ask.) */}
          {mySlot >= 0 && tournament.staff.some((s) => s.uid !== ctx.uid) && (
            <Button
              size="small"
              color="inherit"
              variant="outlined"
              className={styles.plainButton}
              startIcon={<AlternateEmailRoundedIcon className={styles.staffAt} />}
              onClick={() => openStaffThread(tournament.code, ctx.uid!, { event: event.event, set: set.id })}
            >
              {Messages.staffChat()}
            </Button>
          )}
          {canObject && (
            <Button
              size="small"
              color="inherit"
              variant="outlined"
              disabled={busy}
              className={styles.plainButton}
              onClick={() => void send({ do: "object" })}
            >
              {Messages.object()}
            </Button>
          )}
        </div>
      )}

      {ctx.canModerate && <StaffAct set={set} />}
      {ctx.canModerate && (
        <StaffFoot
          key={set.id}
          ctx={ctx}
          set={set}
          busy={busy}
          send={send}
          game={game}
          onWatch={onWatch}
          confirm={setConfirm}
          later={later}
          resetLabel={resetLabel}
          correcting={correcting}
          onCorrect={() => setCorrecting(true)}
          onChangeWinner={(outcome, label) => save(outcome, label)}
          onForfeitBoth={() => void forfeitBoth()}
        />
      )}

      <ConfirmPopup confirm={confirm} onClose={() => setConfirm(null)} />
    </aside>
  );
};
