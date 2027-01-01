/**
 * What says that a set in Replays was a tournament's: a line on top of it with the tournament's trophy and name, which
 * opens the set in its bracket (a tournament that is over keeps its page), the event and the round.
 */
import type { PlayedSet } from "@accounts/tournament_types";
import EmojiEventsRoundedIcon from "@mui/icons-material/EmojiEventsRounded";
import type { FileResult } from "@replays/types";
import { useQuery } from "@tanstack/react-query";
import { useMemo } from "react";

import { tournamentApi } from "@/lib/tournaments/api";
import { useOpenTournament } from "@/lib/tournaments/open_tournament";
import { useTournamentsShown } from "@/lib/tournaments/use_tournaments";
import { roundName } from "@/pages/tournaments/shared";

import { MatchHistoryPageMessages as Messages } from "./match_history_page.messages";
import type { PlayedSets } from "./match_sets";
import styles from "./tournament_line.module.css";

export const TournamentLine = ({ set }: { set: PlayedSet }) => {
  const openTournament = useOpenTournament();
  const name = set.name || Messages.tournament();
  const where = [set.eventName, set.round && roundName(set.round)].filter(Boolean);
  return (
    <div className={styles.line} data-testid="match-tournament">
      <EmojiEventsRoundedIcon className={styles.trophy} />
      {set.name ? (
        <button
          type="button"
          className={styles.name}
          onClick={(e) => {
            e.stopPropagation();
            void openTournament(set.code, { event: set.event, set: set.set });
          }}
        >
          {name}
        </button>
      ) : (
        <span className={styles.name}>{name}</span>
      )}
      {where.length > 0 && <span className={styles.where}>{where.join(" · ")}</span>}
    </div>
  );
};

/** Matches asked about at once (the server's most). */
const MATCHES_PER_CALL = 500;

const NONE: PlayedSets = new Map();

/**
 * The tournaments' sets among these games, by match id: the games the server's match history doesn't list (spectated
 * ones, the starred ones, a game nobody reported) name only their match.
 */
export const usePlayedSets = (games: readonly FileResult[]): PlayedSets => {
  const shown = useTournamentsShown();
  // (A tournament's set is played in a room.)
  const ids = useMemo(
    () => [...new Set(games.map((g) => g.game.sessionId ?? ""))].filter((id) => id.startsWith("mode.room-")).sort(),
    [games],
  );
  const { data } = useQuery({
    queryKey: ["playedSets", ids],
    queryFn: async (): Promise<PlayedSets> => {
      const calls: Promise<{ matches: Record<string, PlayedSet> }>[] = [];
      for (let at = 0; at < ids.length; at += MATCHES_PER_CALL) {
        calls.push(tournamentApi.playedSets(ids.slice(at, at + MATCHES_PER_CALL)));
      }
      return new Map((await Promise.all(calls)).flatMap((answer) => Object.entries(answer.matches)));
    },
    enabled: shown && ids.length > 0,
    staleTime: 60_000,
    placeholderData: (previous) => previous,
  });
  return data ?? NONE;
};
