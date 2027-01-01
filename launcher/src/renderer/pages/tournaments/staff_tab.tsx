import type { BracketSet, Tournament, TournamentEvent } from "@accounts/tournament_types";
import AlternateEmailRoundedIcon from "@mui/icons-material/AlternateEmailRounded";

import { setLetter } from "@/lib/tournaments/bracket_layout";
import { openStaffThread, threadKey, unreadOf, useTournamentChat } from "@/lib/tournaments/chat";
import { playingElsewhere } from "@/lib/tournaments/staff";

import { PlatformAlerts } from "./platform_bits";
import { actName } from "./set_staff";
import type { EventContext } from "./shared";
import { entryName, setRoundName, SetStateIcon } from "./shared";
import { TournamentsMessages as Messages } from "./tournaments.messages";
import styles from "./tournaments.module.css";

/** A set that needs a TO, and why, the most urgent first. */
export type Attention = { event: TournamentEvent; set: BracketSet; why: string; rank: number };

export function staffAttention(tournament: Tournament): Attention[] {
  const list: Attention[] = [];
  for (const event of tournament.events) {
    for (const set of event.bracket?.sets ?? []) {
      if (set.live?.disputed) {
        list.push({ event, set, why: Messages.disputed(), rank: 0 });
      } else if (set.objection) {
        list.push({ event, set, why: Messages.objection(), rank: 1 });
      } else if (set.status === "ready" && set.live?.players.some((p) => p.absent)) {
        list.push({ event, set, why: Messages.absent(), rank: 2 });
      } else if (set.status === "ready" && set.live?.cannotConnect) {
        list.push({ event, set, why: Messages.cannotConnect(), rank: 3 });
      } else if (set.status === "ready" && set.live?.claims.some((c) => c != null)) {
        list.push({ event, set, why: Messages.gameReported(set.live.game), rank: 4 });
      } else if (set.status === "ready" && set.held) {
        list.push({ event, set, why: Messages.held(), rank: 5 });
      } else if (set.status === "ready" && set.live?.alteredRules) {
        list.push({ event, set, why: Messages.alteredRules(), rank: 6 });
      }
    }
  }
  return list.sort((a, b) => a.rank - b.rank || a.set.id - b.set.id);
}

/** The sets whose last act is by somebody of the staff who plays in them, for the others to see. */
const ownSets = (tournament: Tournament) =>
  tournament.events.flatMap((event) =>
    (event.bracket?.sets ?? []).filter((set) => set.act?.own).map((set) => ({ event, set })),
  );

/**
 * What needs a TO (docs/design/tournaments-ui.md §3.2), across the tournament's events: disputes, objections, absent
 * players (with the other event they are in a game of right now), rooms that cannot connect, reported games, held
 * sets, altered rules; the sets one of the staff ruled on and plays in; then the players' threads with the staff,
 * the latest first. A row opens the set's panel, or the thread in the chat bar.
 */
export const StaffTab = ({ ctx, onOpen }: { ctx: EventContext; onOpen: (event: number, set: number) => void }) => {
  const { tournament } = ctx;
  const attention = staffAttention(tournament);
  const ruled = ownSets(tournament);
  // The players who wrote to the staff: kept by the chat store, which reads them again every few seconds and
  // when a line arrives, so the list is never behind; a thread that waits for a TO has its count of lines.
  const threads = useTournamentChat((s) => s.threadList);
  const chat = useTournamentChat();
  const unread = (uid: string) => unreadOf(chat, threadKey(tournament.code, uid));

  return (
    <div className={styles.tabScroll} data-testid="staff-tab">
      {/* What is still to set up on start.gg or parry.gg, over everything else. */}
      <PlatformAlerts ctx={ctx} />
      {attention.length > 0 && (
        <ul className={styles.rows}>
          {attention.map(({ event, set, why }) => {
            const entries = set.entries.map((id) => event.entries.find((e) => e.id === id));
            const elsewhere = ([0, 1] as const).flatMap((slot) =>
              set.live?.players[slot].absent ? playingElsewhere(tournament, event, set, slot) : [],
            );
            return (
              <li key={`${event.event}/${set.id}`}>
                <button type="button" className={styles.attentionRow} onClick={() => onOpen(event.event, set.id)}>
                  <SetStateIcon set={set} />
                  <span className={styles.attentionWhy}>{why}</span>
                  <span className={styles.setLetter}>{setLetter(set.id)}</span>
                  <span className={styles.resultRound}>
                    {tournament.events.length > 1 ? `${event.name}, ` : ""}
                    {setRoundName(event, set)}
                  </span>
                  <span className={styles.attentionSides}>
                    {entryName(entries[0])} <span className={styles.dim}>{Messages.vs()}</span> {entryName(entries[1])}
                  </span>
                  {elsewhere.length > 0 && (
                    <span className={styles.attentionNote} data-testid="attention-elsewhere">
                      {Messages.inGame()}: {[...new Set(elsewhere)].join(", ")}
                    </span>
                  )}
                </button>
              </li>
            );
          })}
        </ul>
      )}
      {ruled.length > 0 && (
        <>
          <h2 className={styles.partHeading}>{Messages.ownSet()}</h2>
          <ul className={styles.rows} data-testid="own-sets">
            {ruled.map(({ event, set }) => (
              <li key={`${event.event}/${set.id}`}>
                <button type="button" className={styles.attentionRow} onClick={() => onOpen(event.event, set.id)}>
                  <SetStateIcon set={set} />
                  <span className={styles.attentionWhy}>{actName(set.act!.what)}</span>
                  <span className={styles.setLetter}>{setLetter(set.id)}</span>
                  <span className={styles.resultRound}>
                    {tournament.events.length > 1 ? `${event.name}, ` : ""}
                    {setRoundName(event, set)}
                  </span>
                  <span className={styles.attentionSides}>{set.act!.name}</span>
                </button>
              </li>
            ))}
          </ul>
        </>
      )}
      <h2 className={styles.partHeading}>{Messages.staffChat()}</h2>
      {threads.length === 0 && (
        <p className={styles.emptyNote} data-testid="no-threads">
          {Messages.noThreads()}
        </p>
      )}
      <ul className={styles.rows}>
        {threads.map((thread) => (
          <li key={thread.uid}>
            <button
              type="button"
              className={styles.threadRow}
              data-testid={`thread-${thread.uid}`}
              onClick={() => openStaffThread(tournament.code, thread.uid, undefined, thread.displayName ?? "")}
            >
              <AlternateEmailRoundedIcon className={styles.staffAt} />
              <span className={styles.threadName}>{thread.displayName}</span>
              {unread(thread.uid) > 0 && (
                <span className={styles.chatCount} data-testid={`thread-unread-${thread.uid}`}>
                  {unread(thread.uid)}
                </span>
              )}
              <span className={styles.code}>{thread.connectCode}</span>
              <span className={styles.threadLast}>
                {thread.last.from.uid !== thread.uid && (
                  <span className={styles.dim}>{thread.last.from.displayName}: </span>
                )}
                {thread.last.text}
              </span>
            </button>
          </li>
        ))}
      </ul>
    </div>
  );
};
