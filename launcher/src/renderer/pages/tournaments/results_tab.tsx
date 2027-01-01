import { clsx } from "clsx";

import { setLetter } from "@/lib/tournaments/bracket_layout";

import type { EventContext } from "./shared";
import { EntryLabel, setRoundName, sideForfeited } from "./shared";
import { TournamentsMessages as Messages } from "./tournaments.messages";
import styles from "./tournaments.module.css";

/**
 * An event's results (docs/design/tournaments-ui.md §3.2): the placings once there are any, then every finished
 * set, the newest first; a set opens its panel (its games, and for staff its controls).
 */
export const ResultsTab = ({ ctx }: { ctx: EventContext }) => {
  const { event } = ctx;
  const placed = event.entries
    .filter((e) => e.place != null)
    .sort((a, b) => a.place! - b.place! || (a.seed ?? 0) - (b.seed ?? 0));
  const done = (event.bracket?.sets ?? [])
    .filter((s) => s.status === "done")
    .sort((a, b) => (b.endedAt ?? 0) - (a.endedAt ?? 0) || b.id - a.id);
  return (
    <div className={styles.tabScroll} data-testid="results">
      {placed.length > 0 && (
        <ol className={styles.placings}>
          {placed.map((entry) => (
            <li key={entry.id} className={clsx(styles.placing, entry.id === event.you?.entry && styles.ownRow)}>
              <span className={styles.placeCell} data-place={entry.place}>
                {Messages.place(entry.place!)}
              </span>
              <EntryLabel entry={entry} />
            </li>
          ))}
        </ol>
      )}
      {done.length > 0 && (
        // (In a narrow page a team's side has a line of its own: `data-teams`.)
        <ul className={styles.rows} data-teams={event.settings.players === 2 ? "" : undefined}>
          {done.map((set) => {
            const result = set.result!;
            return (
              <li key={set.id}>
                <button type="button" className={styles.resultRow} onClick={() => ctx.openSet(set.id)}>
                  <span className={styles.setLetter}>{setLetter(set.id)}</span>
                  <span className={styles.resultRound}>{setRoundName(event, set)}</span>
                  {([0, 1] as const).map((slot) => {
                    const entry = set.entries[slot] != null ? ctx.entryById.get(set.entries[slot]!) : undefined;
                    const won = result.winner === slot;
                    return (
                      <span key={slot} className={clsx(styles.resultSide, won ? styles.won : styles.lost)}>
                        {entry && <EntryLabel entry={entry} />}
                        <span className={styles.sideScore}>
                          {sideForfeited(set, slot) ? Messages.forfeit() : result.score[slot]}
                        </span>
                      </span>
                    );
                  })}
                </button>
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
};
