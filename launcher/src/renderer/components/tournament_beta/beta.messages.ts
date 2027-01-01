/** The closed beta of tournaments (docs/design/tournaments.md §12.1). */
export const BetaMessages = {
  shh: () => "shh!!!",
  privateBeta: () => "Tournaments is in private beta. Very boring stuff. Wanna test? File a bug report and ask :)",
  notInBeta: () => "This person is not in the closed tournament beta.",
  close: () => "Close",
  // The Admin box's two lists.
  testers: () => "Tournament beta",
  organizers: () => "Tournament organizers (TO)",
  to: () => "TO",
  add: () => "Add player",
  remove: (name: string) => `Remove ${name}`,
  search: () => "Search",
  nobody: () => "Nobody",
};
