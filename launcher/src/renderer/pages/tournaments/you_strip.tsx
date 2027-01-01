import type { BracketSet } from "@accounts/tournament_types";
import CheckRoundedIcon from "@mui/icons-material/CheckRounded";
import EmojiEventsRoundedIcon from "@mui/icons-material/EmojiEventsRounded";
import HourglassEmptyRoundedIcon from "@mui/icons-material/HourglassEmptyRounded";
import HowToRegOutlinedIcon from "@mui/icons-material/HowToRegOutlined";
import OpenInNewRoundedIcon from "@mui/icons-material/OpenInNewRounded";
import Button from "@mui/material/Button";
import { clsx } from "clsx";
import React, { useState } from "react";

import { ConnectionsMessages } from "@/components/connections/connections.messages";
import { platformName } from "@/lib/connections/use_connections";
import { usePlayDialogs } from "@/lib/dolphin/use_play";
import { useAccount } from "@/lib/hooks/use_account";
import { useLoginModal } from "@/lib/hooks/use_login_modal";
import { tournamentApi } from "@/lib/tournaments/api";
import { setLetter } from "@/lib/tournaments/bracket_layout";
import { useClock } from "@/lib/tournaments/clock";
import { TAKEN_OUT } from "@/lib/tournaments/news";
import { useEventStanding } from "@/lib/tournaments/other_games";
import { playSet, useInSetRoom } from "@/lib/tournaments/play";
import { act } from "@/lib/tournaments/use_tournaments";

import type { Confirm } from "./confirm";
import { ConfirmPopup } from "./confirm";
import { EventGameChips } from "./event_game";
import { noteText } from "./news_text";
import { PartnerDialog } from "./partner_dialog";
import { useAct } from "./set_panel";
import type { EventContext } from "./shared";
import { clockText, EntryLabel, setLook, setRoundName, setScore, SetStateIcon, sourceLabel } from "./shared";
import { TournamentsMessages as Messages } from "./tournaments.messages";
import styles from "./tournaments.module.css";
import own from "./you_strip.module.css";

/**
 * The player's state in one event, with its one action (tournaments.md §3.2). Exactly one framed button, or none.
 * During check-in a player who has not checked in reads so, in the called set's colour, with what missing it does; a
 * doubles player without a partner likewise. Leave asks first: before the start it takes them out; once the event
 * runs it is a drop-out (the server disqualifies their side, which staff can put back). When it is over for them the
 * strip says so: disqualified, won, or their place and that they are out; a player the start took out reads why.
 */
export const YouStrip = ({
  ctx,
  onOpen,
  onEntrants,
}: {
  ctx: EventContext;
  onOpen: (set: number) => void;
  onEntrants: () => void;
}) => {
  const { tournament, event, uid, skew } = ctx;
  const { busy, error, run } = useAct();
  const [confirm, setConfirm] = useState<Confirm | null>(null);
  const [finding, setFinding] = useState(false);
  const you = event.you;
  const entry = you?.entry != null ? ctx.entryById.get(you.entry) : undefined;
  const sets = event.bracket?.sets ?? [];
  const calledSet = you?.set ? sets.find((s) => s.id === you.set!.id) : undefined;
  const nextSet = you?.next ? sets.find((s) => s.id === you.next!.id) : undefined;
  const now = useClock(you?.set != null && calledSet?.live?.players[you.set.slot]?.deadline != null);
  const inRoom = useInSetRoom(event);
  // Taken out, and why: until they enter again.
  const takenOut = !entry && you?.note && TAKEN_OUT.has(you.note.what) ? you.note : null;
  const me = (action: Parameters<typeof tournamentApi.player>[3]) =>
    run(() => act(tournamentApi.player(tournament.code, event.event, uid!, action)));
  const taking = event.state === "registration" || event.state === "check-in";
  const doubles = event.settings.players === 2;
  // A linked event (tournaments.md §7.3): start.gg enters the player from here; leaving, and entering on parry.gg,
  // are done there (decision 74), and the button opens the event's page.
  const link = event.platform ?? null;
  const there = link ? () => void window.launcher.shell.openExternal(link.url) : null;
  const outside = <OpenInNewRoundedIcon style={{ fontSize: 14 }} />;
  // An Other Games event (tournaments.md §19): where the player stands with its game, from their own games.
  const game = event.settings.game ?? null;
  const standing = useEventStanding(game);
  const asked = (you?.askedBy ?? [])
    .map((id) => event.entries.flatMap((e) => e.members).find((m) => m.uid === id))
    .filter((m): m is NonNullable<typeof m> => m != null);

  /** Leave, asked first. After the start the side is out of the event, which its button says. */
  const askLeave = () =>
    setConfirm({
      title: Messages.sure(`${Messages.leave()} ${event.name}`),
      act: Messages.leave(),
      danger: true,
      body: taking ? undefined : <p>{Messages.leaveDisqualifies()}</p>,
      go: () => void me({ do: "leave" }),
    });

  let glow = false;
  let won = false;
  let body: React.ReactNode = null;
  let action: React.ReactNode = null;
  const primary = (label: string, onClick: () => void, testId: string, icon?: React.ReactNode) => (
    <Button
      variant="contained"
      color="primary"
      disableElevation={true}
      disabled={busy}
      className={styles.frameButton}
      data-testid={testId}
      endIcon={icon}
      onClick={onClick}
    >
      {label}
    </Button>
  );
  const quiet = (label: string, onClick: () => void, icon?: React.ReactNode) => (
    <Button
      size="small"
      color="inherit"
      disabled={busy}
      className={styles.plainButton}
      endIcon={icon}
      onClick={onClick}
    >
      {label}
    </Button>
  );
  /** At the end of the line, while they have a set to play. */
  const dropOut = !there && (
    <>
      <span className={styles.grow} />
      {quiet(Messages.leave(), askLeave)}
    </>
  );
  // A partner request: the first one whole, the rest a count that opens the entrants (a strip is one line).
  const first = asked[0];
  const asks = first && (
    <span className={styles.ask}>
      <span>{first.displayName}</span>
      <span className={styles.dim}>{Messages.wantsToTeam()}</span>
      {quiet(Messages.accept(), () => void me({ do: "enter", partner: first.uid }))}
      {quiet(Messages.decline(), () => void me({ do: "decline", partner: first.uid }))}
      {asked.length > 1 && (
        <button type="button" className={styles.stripLink} onClick={onEntrants}>
          +{asked.length - 1}
        </button>
      )}
    </span>
  );

  const versus = (set: BracketSet, slot: 0 | 1) => {
    const other = set.entries[1 - slot];
    const entryOther = other != null ? ctx.entryById.get(other) : undefined;
    return (
      <>
        <button type="button" className={styles.stripLink} onClick={() => onOpen(set.id)}>
          {setRoundName(event, set)}
        </button>
        <span className={styles.stripVersus}>
          <span className={styles.dim}>{Messages.vs()}</span>
          {entryOther ? (
            <EntryLabel entry={entryOther} />
          ) : (
            <span className={styles.dim}>{sourceLabel(set.from[(1 - slot) as 0 | 1])}</span>
          )}
        </span>
      </>
    );
  };

  if (taking) {
    if (!entry) {
      body = (
        <>
          <span className={styles.dim}>
            {takenOut ? noteText(takenOut.what, takenOut.fromName) : Messages.notEntered()}
          </span>
          {asks}
        </>
      );
      action =
        there && link && ctx.tournament.platform?.platform === "parry"
          ? primary(Messages.enter(), there, "strip-enter", outside)
          : primary(Messages.enter(), () => void me({ do: "enter" }), "strip-enter");
    } else {
      const checkedIn = you?.checkedIn ?? false;
      const missing = event.state === "check-in" && !checkedIn;
      body = (
        <>
          {missing ? (
            <span className={own.owed} data-testid="strip-not-checked-in">
              <HowToRegOutlinedIcon style={{ fontSize: 17 }} />
              {Messages.notCheckedIn()}
            </span>
          ) : (
            <span className={styles.ok}>
              <CheckRoundedIcon style={{ fontSize: 16 }} />
              {checkedIn ? Messages.checkedIn() : Messages.entered()}
            </span>
          )}
          {missing && <span className={styles.dim}>{Messages.outWithoutCheckIn()}</span>}
          {doubles && !entry.whole && !there && (
            <>
              <span className={own.owed}>{Messages.noPartner()}</span>
              <span className={styles.dim}>{Messages.outWithoutPartner()}</span>
              {quiet(Messages.findPartner(), () => setFinding(true))}
            </>
          )}
          {doubles && entry.whole && <EntryLabel entry={entry} />}
          {asks}
          <span className={styles.grow} />
          {there ? quiet(Messages.leave(), there, outside) : quiet(Messages.leave(), askLeave)}
        </>
      );
      if (missing) {
        glow = true;
        action = primary(Messages.checkInAct(), () => void me({ do: "check-in" }), "strip-check-in");
      }
    }
  } else if (!entry) {
    if (!takenOut) {
      return null;
    }
    body = <span>{noteText(takenOut.what, takenOut.fromName)}</span>;
  } else if (entry.out) {
    body = (
      <>
        <span className={styles.problem}>{Messages.youWereDisqualified()}</span>
        {entry.place != null && <span className={styles.dim}>{Messages.place(entry.place)}</span>}
      </>
    );
  } else if (calledSet && you?.set) {
    const slot = you.set.slot;
    const mine = calledSet.live?.players[slot];
    const look = setLook(calledSet);
    const score = setScore(calledSet);
    glow = look === "called" && mine?.owed === "answer" && !inRoom;
    body = (
      <>
        <SetStateIcon set={calledSet} size={16} />
        {versus(calledSet, slot)}
        {score && !game && (score[0] > 0 || score[1] > 0 || look === "playing") && (
          <span className={styles.stripScore}>
            {score[slot]}-{score[1 - slot]}
          </span>
        )}
        {look === "held" && (
          <span className={styles.dim}>
            {/* (Held because the platform did not answer when it was called: it goes on when it does.) */}
            {calledSet.linkHeld && ctx.tournament.platform
              ? ConnectionsMessages.alertDown(platformName(ctx.tournament.platform.platform))
              : Messages.held()}
          </span>
        )}
        {look === "problem" && <span className={styles.problem}>{Messages.disputed()}</span>}
        {mine?.deadline != null && <span className={styles.clock}>{clockText(mine.deadline, skew, now)}</span>}
        {mine?.absent && <span className={styles.absentMark}>{Messages.absent()}</span>}
        {dropOut}
      </>
    );
    // (A hold changes nothing in an Other Games room: the two may play meanwhile, decision 73.)
    if (!inRoom && (look === "called" || look === "playing" || (game && look === "held"))) {
      action = primary(
        Messages.play(),
        () => void run(() => playSet(tournament.code, event.event, calledSet.id)),
        "strip-play",
      );
    }
  } else if (nextSet && you?.next) {
    body = (
      <>
        <HourglassEmptyRoundedIcon style={{ fontSize: 16 }} className={styles.dim} />
        {versus(nextSet, you.next.slot)}
        {you.next.waitsFor.length > 0 && (
          <span className={styles.waits}>
            <span className={styles.dim}>{Messages.waitingFor()}</span>
            {you.next.waitsFor.map((id) => (
              <button key={id} type="button" className={styles.stripLink} onClick={() => onOpen(id)}>
                {setLetter(id)}
              </button>
            ))}
          </span>
        )}
        {dropOut}
      </>
    );
  } else if (entry.place === 1) {
    won = true;
    body = (
      <>
        <EmojiEventsRoundedIcon className={styles.wonIcon} style={{ fontSize: 24 }} />
        <span className={styles.wonText}>{Messages.youWon()}</span>
        {doubles && <EntryLabel entry={entry} />}
      </>
    );
  } else if (entry.place != null) {
    body = (
      <>
        <span className={styles.placeBig}>{Messages.place(entry.place)}</span>
        <span className={styles.dim}>{Messages.youAreOut()}</span>
      </>
    );
  }

  return (
    <div
      className={styles.strip}
      data-glow={glow ? "" : undefined}
      data-won={won ? "" : undefined}
      data-testid={`strip-${event.event}`}
    >
      <span className={styles.stripBody}>
        {body}
        {game && (taking || entry) && event.state !== "complete" && (
          <EventGameChips game={game} mods={standing.mods} checked={standing.checked} named={false} />
        )}
      </span>
      {error && <span className={styles.error}>{error}</span>}
      {action}
      <ConfirmPopup confirm={confirm} onClose={() => setConfirm(null)} />
      {finding && <PartnerDialog ctx={ctx} onClose={() => setFinding(false)} />}
    </div>
  );
};

/**
 * The strip's place for someone who can't enter yet, while the event takes entries: logged out, the way in is logging
 * in; an account without a play key (its email not verified) gets the launcher's own dialog for that, as Play does.
 */
export const EnterFirst = () => {
  const user = useAccount((s) => s.user);
  const openLogin = useLoginModal((s) => s.openModal);
  const openActivate = usePlayDialogs((s) => s.setActivateOnlineOpen);
  return (
    <div className={clsx(styles.strip, own.enterFirst)}>
      <span className={styles.stripBody} />
      <Button
        variant="contained"
        color="primary"
        disableElevation={true}
        className={styles.frameButton}
        data-testid="strip-log-in"
        onClick={() => (user ? openActivate(true) : openLogin())}
      >
        {user ? Messages.enter() : Messages.logInToEnter()}
      </Button>
    </div>
  );
};
