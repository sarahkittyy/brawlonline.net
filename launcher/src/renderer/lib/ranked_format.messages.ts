export const RankedFormatMessages = {
  ranked: () => "Ranked",
  unranked: () => "Unranked",
  direct: () => "Direct",
  oneVsOne: () => "1v1",
  ffa: () => "FFA",
  twos: () => "2v2",
  /** A replay of a game played with no online match. */
  offline: () => "Offline",
  teams: () => "Teams",
  room: () => "Room",
  won: () => "Won",
  lost: () => "Lost",
  draw: () => "Draw",
  /** A player's ranked sets won and lost. */
  record: (wins: number, losses: number) =>
    `${wins === 1 ? "1 win" : `${wins} wins`}, ${losses === 1 ? "1 loss" : `${losses} losses`}`,
  redTeam: () => "Red team",
  blueTeam: () => "Blue team",
  greenTeam: () => "Green team",
  unknownPlayer: () => "Unknown player",
  inProgress: () => "In progress",
  abandonedBy: (name: string) => `Abandoned by ${name}`,
  abandoned: () => "Abandoned",
  qualityLossBy: (name: string) => `Aborted: match quality low on ${name}'s end, their loss`,
  connectionLossBy: (name: string) => `${name}'s connection dropped, their loss`,
  voidConnection: () => "Void: the connection broke, no rating change",
  voidMatchQuality: () => "Void: match quality low, no rating change",
  /** A Ranked set cancelled at its third desync (the server's DESYNCED); Sarah's words, card 1012. */
  gameCancelled: () => "Game cancelled",
  voidDisagreement: () => "Void: the reports disagree, no rating change",
  voidNoResult: () => "Void: no result was reported, no rating change",
  voidOther: () => "Void: no rating change",
};
