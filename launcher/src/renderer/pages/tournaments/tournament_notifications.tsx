import CloseRoundedIcon from "@mui/icons-material/CloseRounded";
import EmojiEventsRoundedIcon from "@mui/icons-material/EmojiEventsRounded";
import { clsx } from "clsx";
import React, { useEffect, useState } from "react";
import { useLocation, useNavigate } from "react-router-dom";

import { SocialMessages } from "@/components/social/social.messages";
import social from "@/components/social/social.module.css";
import { useAccount } from "@/lib/hooks/use_account";
import { useToasts } from "@/lib/hooks/use_toasts";
import { errorText, tournamentApi } from "@/lib/tournaments/api";
import { setLetter } from "@/lib/tournaments/bracket_layout";
import type { TournamentCard } from "@/lib/tournaments/notifications";
import { useTournamentNotifications } from "@/lib/tournaments/notifications";
import { playSet, useRoomCode } from "@/lib/tournaments/play";
import { act, calledIn, calledSets, useTournaments } from "@/lib/tournaments/use_tournaments";

import { noteText } from "./news_text";
import { entryName, setRoundName, sourceLabel } from "./shared";
import { TournamentsMessages as Messages } from "./tournaments.messages";

/** The most cards shown at once; the others come up as these are closed. A called set's always is. */
const MAX_SHOWN = 3;

/** Which cards come first: a check-in that is open, what waits for an answer, then what only says what happened. */
const rank = (card: TournamentCard) => (card.change === "check-in" ? 0 : ANSWERED.includes(card.change) ? 1 : 2);
const ANSWERED: TournamentCard["change"][] = ["partner", "reported"];

/**
 * The tournament cards of the corner's stack (components/social/invite_notifications.tsx; the store:
 * lib/tournaments/notifications.ts). Each names its tournament, says what happened in one line, and has what the
 * player does about it: Play for a called set, Accept / Decline for a partner request, Check in, and always
 * "View tournament" and the X. On its event's own page, where the player's strip says the same, a card about where they
 * stand is left out, and told once they look at the page.
 */
export const TournamentNotifications = React.memo(function TournamentNotifications() {
  const cards = useTournamentNotifications((s) => s.cards);
  const { pathname, search } = useLocation();
  const reads = useTournaments((s) => s.reads);
  const onPage = (card: TournamentCard) => {
    const code = /^\/main\/tournaments\/([^/]+)/.exec(pathname)?.[1]?.toUpperCase();
    const shown = Number(new URLSearchParams(search).get("event")) || reads[card.code]?.view?.events[0]?.event;
    return code === card.code && shown === card.event;
  };
  // The result of a set that is over: its page has it, and one that ended the event for the player needs no card
  // beside the one that says so. (One not played says why they are out, so it stays.)
  const result = (card: TournamentCard) =>
    card.change === "reported"
      ? reads[card.code]?.view?.events.find((e) => e.event === card.event)?.bracket?.sets.find((s) => s.id === card.set)
          ?.result
      : null;
  // (A check-in card of several events stays: the page shows one.)
  const onStrip = (card: TournamentCard) =>
    (card.change === "called" ||
      (card.standing === true && (card.events?.length ?? 1) === 1) ||
      result(card) != null) &&
    onPage(card);
  const said = (card: TournamentCard) =>
    result(card)?.how === "played" &&
    cards.some((c) => (c.change === "placed" || c.change === "won") && c.code === card.code && c.event === card.event);
  const over = cards
    .filter(said)
    .map((card) => card.id)
    .join(" ");
  useEffect(() => {
    if (over) {
      over.split(" ").forEach(useTournamentNotifications.getState().dismiss);
    }
  }, [over]);
  const read = cards
    .filter((card) => (card.once || card.change === "reported") && onStrip(card))
    .map((card) => card.id)
    .join(" ");
  useEffect(() => {
    const tell = () => {
      if (read && document.hasFocus()) {
        read.split(" ").forEach(useTournamentNotifications.getState().dismiss);
      }
    };
    tell();
    window.addEventListener("focus", tell);
    return () => window.removeEventListener("focus", tell);
  }, [read]);
  const newest = [...cards].reverse().filter((card) => !onStrip(card) && !said(card));
  const called = newest.filter((card) => card.change === "called");
  const others = newest.filter((card) => card.change !== "called").sort((a, b) => rank(a) - rank(b));
  // The same of two events of a tournament (check-in missed in both) is one card.
  const together: TournamentCard[][] = [];
  for (const card of others) {
    const same = together.find(([first]) => alike(first!, card));
    if (same) {
      same.push(card);
    } else {
      together.push([card]);
    }
  }
  return (
    <>
      {[...called.map((card) => [card]), ...together.slice(0, Math.max(0, MAX_SHOWN - called.length))].map((group) => {
        const sorted = [...group].sort((a, b) => a.event - b.event);
        return <Card key={sorted[0]!.id} card={sorted[0]!} also={sorted.slice(1)} />;
      })}
    </>
  );
});

const alike = (a: TournamentCard, b: TournamentCard) =>
  a.once === true &&
  b.once === true &&
  a.code === b.code &&
  a.change === b.change &&
  a.from === b.from &&
  a.place === b.place;

/** `also`: the cards that say the same of other events, closed with it. */
const Card = ({ card, also }: { card: TournamentCard; also: TournamentCard[] }) => {
  const read = useTournaments((s) => s.reads[card.code]);
  const reads = useTournaments((s) => s.reads);
  const dismiss = useTournamentNotifications((s) => s.dismiss);
  const uid = useAccount((s) => s.user?.uid);
  const roomCode = useRoomCode();
  const navigate = useNavigate();
  const { showError } = useToasts();
  const [busy, setBusy] = useState(false);
  const tournament = read?.view;
  const event = tournament?.events.find((e) => e.event === card.event);
  const set = card.set != null ? event?.bracket?.sets.find((s) => s.id === card.set) : undefined;
  const close = () => [card, ...also].forEach((c) => dismiss(c.id));

  // A card that asks for something goes when that is done or no longer there to do.
  const called =
    card.change === "called"
      ? calledSets(reads).find(
          (c) => c.tournament.code === card.code && c.event.event === card.event && c.set.id === card.set,
        )
      : undefined;
  // What the player owes in it now: nothing while they are ready or playing. One who was told to answer and did is
  // on their way into its room; the sidebar has its Play from then on.
  const owed = called?.set.live?.players[called.slot]?.owed ?? null;
  const answered =
    owed == null || called?.set.live?.phase === "playing" || (card.owed === "answer" && owed === "ready");
  // What the other player reported, while it waits for this one's answer.
  const mySlot = set && event?.you?.entry != null ? set.entries.indexOf(event.you.entry) : -1;
  const claim = card.change === "reported" && mySlot >= 0 ? set?.live?.claims[1 - mySlot] : null;
  const stale =
    (card.change === "called" && read?.view != null && (!called || answered)) ||
    (card.change === "started" &&
      (calledIn(reads, card.code, card.event) || (event != null && event.state !== "running"))) ||
    (card.change === "partner" && event != null && !(event.you?.askedBy ?? []).includes(card.from ?? ""));
  useEffect(() => {
    if (stale) {
      dismiss(card.id);
    }
  }, [stale, dismiss, card.id]);
  if (stale) {
    return null;
  }

  const view = () => {
    const query = card.event > 0 ? `?event=${card.event}${card.set != null ? `&set=${card.set}` : ""}` : "";
    navigate(`/main/tournaments/${card.code}${query}`);
    close();
  };
  const run = async (what: () => Promise<unknown>, thenClose = true) => {
    setBusy(true);
    try {
      await what();
      if (thenClose) {
        close();
      }
    } catch (err) {
      if (errorText(err)) {
        showError(err);
      }
    } finally {
      setBusy(false);
    }
  };
  const me = (action: Parameters<typeof tournamentApi.player>[3]) =>
    run(() => act(tournamentApi.player(card.code, card.event, uid!, action)));
  const checkIn = (events: number[]) =>
    run(async () => {
      for (const number of events) {
        await act(tournamentApi.player(card.code, number, uid!, { do: "check-in" }));
      }
    });

  const from =
    card.fromName ??
    event?.entries.flatMap((e) => e.members).find((m) => m.uid === card.from)?.displayName ??
    Messages.partner();
  // The event is named when the tournament has more than one.
  const eventName = card.eventName
    ? [card, ...also].map((c) => c.eventName).join(", ")
    : event && (tournament?.events.length ?? 0) > 1
    ? event.name
    : null;
  const setName = event && set ? `${setRoundName(event, set)} ${setLetter(set.id)}` : null;
  let line: string;
  let actions: React.ReactNode = null;
  const yes = (label: string, onClick: () => void, testId: string) => (
    <button type="button" className={social.yes} disabled={busy} data-testid={testId} onClick={onClick}>
      {label}
    </button>
  );
  switch (card.change) {
    case "called": {
      const slot = set && event?.you?.entry != null ? set.entries.indexOf(event.you.entry) : -1;
      const other = set && slot >= 0 ? event?.entries.find((e) => e.id === set.entries[1 - slot]) : undefined;
      const opponent = entryName(other) || (set && slot >= 0 ? sourceLabel(set.from[(1 - slot) as 0 | 1]) : "");
      // Held for the stream, or for a TO to settle: its players wait, so there is nothing to play yet (an Other
      // Games set's room is open meanwhile, decision 73). In its room already, there is nothing to press either.
      const disputed = set?.live?.disputed === true;
      const waits = set?.held === true && event?.settings.game == null;
      const inRoom = called?.event.you?.set?.room != null && called.event.you.set.room === roomCode;
      line = [
        disputed ? Messages.disputed() : waits ? Messages.held() : Messages.called(),
        event && set ? setRoundName(event, set) : null,
        opponent && `${Messages.vs()} ${opponent}`,
      ]
        .filter(Boolean)
        .join(" · ");
      actions =
        waits || inRoom
          ? null
          : yes(
              Messages.play(),
              () => void run(() => playSet(card.code, card.event, card.set!), false),
              "tournament-card-play",
            );
      break;
    }
    case "partner":
      line = `${from} ${Messages.wantsToTeam()}`;
      actions = (
        <>
          {yes(Messages.accept(), () => void me({ do: "enter", partner: card.from! }), "tournament-card-accept")}
          <button
            type="button"
            className={social.no}
            disabled={busy}
            onClick={() => void me({ do: "decline", partner: card.from! })}
          >
            {Messages.decline()}
          </button>
        </>
      );
      break;
    case "teamed":
    case "entered":
    case "removed":
    case "reinstated":
    case "partner-left":
    case "missed-check-in":
    case "partner-missed-check-in":
    case "no-partner":
      line = noteText(card.change, from);
      break;
    case "disqualified":
      line = Messages.youWereDisqualified();
      break;
    case "placed":
      line = `${Messages.youAreOut()} ${Messages.place(card.place ?? 0)}`;
      break;
    case "won":
      line = Messages.youWon();
      break;
    case "staff":
      line = Messages.madeStaff(card.role ?? "mod");
      break;
    case "check-in":
      line = Messages.checkInOpen();
      // (Every event it names, at once.)
      actions = yes(Messages.checkInAct(), () => void checkIn(card.events ?? [card.event]), "tournament-card-check-in");
      break;
    case "check-in-soon":
      line = Messages.checkInSoon();
      break;
    case "started":
      line = Messages.eventStarted(event?.name ?? tournament?.name ?? card.name ?? "");
      break;
    case "cancelled":
      line = Messages.cancelled();
      break;
    case "disputed":
      line = [Messages.disputed(), setName].filter(Boolean).join(" · ");
      break;
    case "objected":
      line = [Messages.objection(), setName].filter(Boolean).join(" · ");
      break;
    case "reported": {
      const name = (slot: number) => entryName(event?.entries.find((e) => e.id === set?.entries[slot]));
      const score = set?.result?.score ?? set?.live?.score;
      if (claim != null && set?.live) {
        line = `${Messages.gameReported(set.live.game)} · ${Messages.wonBy(name(claim))}`;
        actions = yes(
          Messages.confirm(),
          () => void run(() => act(tournamentApi.set(card.code, card.event, card.set!, { do: "game", winner: claim }))),
          "tournament-card-confirm",
        );
      } else if (set?.result && set.result.how !== "played") {
        const both = set.result.how === "both-forfeit";
        line = both ? Messages.forfeitBoth() : `${Messages.forfeit()} · ${Messages.wonBy(name(set.result.winner))}`;
      } else {
        line = score ? `${name(0)} ${score.join("–")} ${name(1)}` : setName ?? "";
      }
      break;
    }
  }
  const named = card.change === "started" || card.change === "cancelled" ? null : eventName;
  return (
    <div
      className={clsx(social.invite, social.tournamentCard, card.change === "won" && social.wonCard)}
      role="alertdialog"
      data-testid={`tournament-notice-${card.change}`}
    >
      <div className={social.tournamentCardName}>{tournament?.name ?? card.name ?? Messages.tournaments()}</div>
      {card.change === "won" ? (
        <div className={social.wonLine}>
          <EmojiEventsRoundedIcon style={{ fontSize: 26 }} />
          {line}
        </div>
      ) : (
        <div>{line}</div>
      )}
      {named && <div className={social.inviteDetail}>{named}</div>}
      <div className={social.inviteActions}>
        {actions}
        <button type="button" className={social.no} data-testid="tournament-card-view" onClick={view}>
          {Messages.viewTournament()}
        </button>
      </div>
      <button
        type="button"
        className={clsx(social.iconButton, social.inviteClose)}
        aria-label={SocialMessages.dismiss()}
        onClick={close}
      >
        <CloseRoundedIcon style={{ fontSize: 15 }} />
      </button>
    </div>
  );
};
