export const MatchHistoryPageMessages = {
  matchHistory: () => "Match history",
  all: () => "All",
  ranked: () => "Ranked",
  unranked: () => "Unranked",
  rooms: () => "Rooms",
  twos: () => "2v2",
  /** The spectated games kept here (bug report #855; the folder's name, <Root Replay Folder>/Spectated). */
  spectated: () => "Spectated",
  /** A 2v2 match: the games that player's team won (the teams change every game). */
  twosWins: (wins: number) => (wins === 1 ? "1 win" : `${wins} wins`),
  noReplays: () => "Not on this computer",
  noReplaysHint: () => "Replays are saved by the computer that played the match (Settings > Replays)",
  /** Beside the score: the match's games on this computer that added no win (GameEnding). */
  noWinGames: ({
    draw,
    quit,
    desync,
    unfinished,
  }: {
    draw: number;
    quit: number;
    desync: number;
    unfinished: number;
  }) =>
    [
      draw && (draw === 1 ? "1 draw" : `${draw} draws`),
      quit && `${quit} quit, not counted`,
      desync && `${desync} desynced, not counted`,
      unfinished && `${unfinished} unfinished`,
    ]
      .filter(Boolean)
      .join(" · "),
  noWinGamesHint: () =>
    "From the replays on this computer: a game that was quit or desynced did not count, and a draw adds no win.",
  noMatches: () => "No matches yet.",
  rulesetPage: (code: string) => `Ruleset ${code} on the website`,
};
