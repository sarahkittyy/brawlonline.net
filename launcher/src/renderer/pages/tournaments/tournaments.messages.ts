/**
 * Every word of the tournaments pages (docs/design/tournaments-ui.md §6). The first part is words the launcher
 * already had, said again here so the pages have one source; the second is new, kept to names of things and acts. Sentences the server answers with (its errors) are shown as they come.
 */

/** Already in the launcher (the file each comes from in brackets). */
const had = {
  tournaments: () => "Tournaments", // header.messages
  play: () => "Play", // shell.messages
  watch: () => "Watch", // spectate.messages
  watching: () => "Watching", // spectate.messages
  vs: () => "vs", // spectate.messages
  game: (n: number) => `Game ${n}`, // spectate.messages gameScore
  leave: () => "Leave", // mods.messages
  cancel: () => "Cancel",
  delete: () => "Delete", // codes.messages
  edit: () => "Edit",
  save: () => "Save",
  done: () => "Done",
  add: () => "Add",
  remove: () => "Remove",
  close: () => "Close",
  confirm: () => "Confirm", // confirmation_modal.messages
  name: () => "Name",
  search: () => "Search",
  searchPlayers: () => "Search players", // spectate.messages
  message: () => "Message", // social.messages
  accept: () => "Accept",
  decline: () => "Decline",
  minimize: () => "Minimize",
  copyLink: () => "Copy link", // profile.messages
  copyCode: () => "Copy code",
  ruleset: () => "Ruleset", // rulesets
  loading: () => "Loading…",
  retry: () => "Retry", // spectate.messages
  unreachable: () => "Can't reach the server right now.", // spectate.messages
  logIn: () => "Log in", // spectate.messages
  create: () => "Create", // rulesets
  friend: () => "Friend",
  unsaved: () => "Unsaved changes", // rulesets
  discard: () => "Discard", // rulesets
  join: () => "Join", // mods.messages
  inGame: () => "In game", // public rooms
  gameWord: () => "Game", // mods
  noneWord: () => "None", // rulesets
};

/** New, for review. */
const fresh = {
  // The list (decision 11's three parts).
  yours: () => "Your tournaments",
  featured: () => "Featured",
  all: () => "All tournaments",
  none: () => "No tournaments yet.",
  createTitle: () => "Create a tournament",
  // A tournament's phases (tournaments.md §3.1's names).
  draft: () => "Draft",
  registration: () => "Registration",
  checkIn: () => "Check-in",
  running: () => "Running",
  complete: () => "Complete",
  cancelled: () => "Cancelled",
  unlisted: () => "Link only",
  // Tabs.
  bracket: () => "Bracket",
  entrants: () => "Entrants",
  results: () => "Results",
  details: () => "Details",
  staff: () => "Staff",
  feed: () => "Feed",
  people: () => "People",
  seeds: () => "Seeds",
  preview: () => "Preview",
  publishBracket: () => "Publish bracket",
  resetSeeds: () => "Reset seeds",
  notEntered: () => "Not entered",
  linkCopied: () => "Link copied",
  yourSets: () => "Your sets",
  otherSets: () => "Other sets",
  needsTo: () => "Needs a TO",
  beingPlayed: () => "Being played",
  finished: () => "Finished",
  findRulesets: () => "Find Rulesets",
  manageOtherGames: () => "Manage Other Games",
  otherGames: () => "Other Games",
  // The staff's tab with no thread, and the first line of a player's thread with the staff.
  noThreads: () => "No direct chat rooms. Players who need help may message you here.",
  askTosIntro: () => "Talk directly to the TOs here with any questions or issues.",
  waiting: () => "Waiting…",
  // The corner's notifications (tournament_notifications.tsx).
  viewTournament: () => "View tournament",
  isYourPartner: (name: string) => `${name} is your partner.`,
  youWereEntered: () => "A TO entered you.",
  aToRemovedYou: () => "A TO removed you.",
  youMissedCheckIn: () => "You missed check-in and were removed.",
  partnerMissedCheckIn: (name: string) => `${name} missed check-in. Your team was removed.`,
  youHadNoPartner: () => "You had no partner and were removed.",
  isNoLongerYourPartner: (name: string) => `${name} is no longer your partner.`,
  madeStaff: (role: "owner" | "admin" | "mod") =>
    role === "owner"
      ? "A TO made you the owner."
      : role === "admin"
      ? "A TO made you an admin."
      : "A TO made you a mod.",
  youAreOut: () => "You're out.",
  youWon: () => "You won!",
  youWereDisqualified: () => "You were disqualified.",
  youWerePutBack: () => "You were put back in.",
  checkInOpen: () => "Check-in is open.",
  checkInSoon: () => "Check-in opens soon.",
  // In the list, on a tournament the player was taken out of.
  missedCheckIn: () => "Missed check-in",
  eventStarted: (name: string) => `${name} started.`,
  // What a setting does, on its (i): one sentence each.
  tipAbsence: () => "Time to wait after a set is called before a player is considered absent.",
  tipConfirm: () => "Time to wait before a game one player reported counts without the other's answer.",
  tipObject: () => "Time after a set ends in which its players can object to the result.",
  tipFinalsFrom: () => "Sets are the finals length from this placing on.",
  tipCap: () => "Most entries the event takes.",
  tipListed: () => "Shown in the Tournaments list. When off, it opens by its link only.",
  tipGrandFinalReset: () => "If the losers' side wins the grand final, a second set decides it.",
  tipThirdPlace: () => "The semifinals' losers play for third place.",
  tipPublishBracket: () => "Everyone sees the bracket before the event starts.",
  // The bracket, as start.gg names rounds.
  winnersRound: (n: number) => `Winners round ${n}`,
  winnersQuarter: () => "Winners quarterfinal",
  winnersSemi: () => "Winners semifinal",
  winnersFinal: () => "Winners final",
  losersRound: (n: number) => `Losers round ${n}`,
  losersQuarter: () => "Losers quarterfinal",
  losersSemi: () => "Losers semifinal",
  losersFinal: () => "Losers final",
  grandFinal: () => "Grand final",
  grandFinalReset: () => "Grand final reset",
  round: (n: number) => `Round ${n}`,
  quarter: () => "Quarterfinal",
  semi: () => "Semifinal",
  final: () => "Final",
  thirdPlace: () => "Third place",
  bestOf: (n: number) => `Bo${n}`,
  winnerOf: (set: string) => `Winner of ${set}`,
  loserOf: (set: string) => `Loser of ${set}`,
  seed: () => "Seed",
  findMe: () => "Find me",
  dq: () => "DQ",
  // A set's states.
  called: () => "Called",
  held: () => "Held for the stream",
  disputed: () => "Disputed",
  objection: () => "Objection",
  absent: () => "Absent",
  clockStopped: () => "Clock stopped",
  cannotConnect: () => "Can't connect",
  alteredRules: () => "Altered Ruleset",
  waitingFor: () => "Waiting for",
  // What a player does.
  enter: () => "Enter",
  entered: () => "Entered",
  checkInAct: () => "Check in",
  checkedIn: () => "Checked in",
  ask: () => "Ask",
  asked: () => "Asked",
  partner: () => "Partner",
  noPartner: () => "No partner",
  wantsToTeam: () => "wants to team",
  findPartner: () => "Find a partner",
  outWithoutPartner: () => "You're out at the start without one.",
  outWithoutCheckIn: () => "You're out at the start if you don't.",
  leaveDisqualifies: () => "You'll be disqualified.",
  logInToEnter: () => "Log in to enter",
  // A game that was quit (a set's panel).
  reportQuit: () => "Report a quit game",
  gameQuit: (n: number) => `Game ${n} quit`,
  reportOf: (name: string) => `${name}'s report`,
  wonBy: (name: string) => `${name} won`,
  dispute: () => "Dispute",
  gameReported: (n: number) => `Game ${n} reported`,
  // Other Games events (tournaments.md §19).
  inRoom: () => "In the room",
  otherCard: () => "Not the event's SD card",
  object: () => "Object",
  staffChat: () => "Ask TOs",
  // What stands in a chat's empty box: whom it goes to.
  messageTo: (name: string) => `Message ${name}`,
  place: (n: number) => {
    const tens = n % 100;
    const suffix = tens >= 11 && tens <= 13 ? "th" : ["th", "st", "nd", "rd"][n % 10] ?? "th";
    return `${n}${suffix}`;
  },
  // What staff do (tournaments.md §16's acts).
  report: () => "Report",
  saveScore: (a: number, b: number) => `Save ${a}–${b}`,
  finalResult: () => "Final result",
  correctScore: () => "Correct score",
  changeWinner: () => "Change winner",
  forfeit: () => "Forfeit",
  forfeitBoth: () => "Forfeit both",
  both: () => "Both",
  dismiss: () => "Dismiss",
  // The set and the sets played after it, by their letters: "Reset K", "Reset K, M and Q".
  resetSets: (sets: string[]) =>
    `Reset ${sets.length <= 1 ? sets.join("") : `${sets.slice(0, -1).join(", ")} and ${sets[sets.length - 1]}`}`,
  playedAfter: () => "Played after it",
  hold: () => "Hold",
  release: () => "Release",
  callAgain: () => "Call again",
  stopClock: () => "Stop clock",
  startClock: () => "Start clock",
  watchWhenStarts: () => "Watch when it starts",
  putBack: () => "Put back",
  substitute: () => "Substitute",
  pair: () => "Pair",
  publish: () => "Publish",
  openCheckIn: () => "Open check-in",
  start: () => "Start",
  cancelTournament: () => "Cancel tournament",
  featuredToggle: () => "Featured",
  listed: () => "Listed",
  owner: () => "Owner",
  admin: () => "Admin",
  mod: () => "Mod",
  makeOwner: (name: string) => `Make ${name} the owner of this tournament?`,
  addStaff: () => "Add staff member",
  addEvent: () => "Add event",
  playerCode: () => "Connect code",
  // Settings (tournaments.md §8's names).
  description: () => "Description",
  starts: () => "Starts",
  format: () => "Format",
  doubleElimination: () => "Double elimination",
  singleElimination: () => "Single elimination",
  grandFinalResetSetting: () => "Grand final reset",
  thirdPlaceSetting: () => "Third place set",
  singles: () => "Singles",
  doubles: () => "Doubles",
  setLength: () => "Best of",
  finalsLength: () => "Finals best of",
  finalsFrom: () => "Finals from",
  top: (n: number) => `Top ${n}`,
  off: () => "Off",
  cap: () => "Entrant cap",
  absence: () => "Absence time",
  absenceForfeits: () => "Absent players forfeit the set",
  absenceStaff: () => "Staff decide what happens to absent players",
  staffDecide: () => "Staff decide",
  confirmTime: () => "Confirm time",
  objectTime: () => "Time to object",
  seconds: (n: number) => (n % 60 === 0 && n >= 60 ? `${n / 60} min` : `${n} s`),
  // The TO's controls: the next step over the tabs, what a step does before it is taken, disputes.
  whoWon: (n: number) => `Who won game ${n}?`,
  resetWord: () => "Reset",
  setChanged: () => "This set just changed.",
  ownSet: () => "Own set",
  checkedInCount: (n: number, of: number) => `${n}/${of} checked in`,
  notCheckedIn: () => "Not checked in",
  closeCheckIn: () => "Close check-in",
  takenOut: () => "Will be taken out",
  noUndo: () => "This can't be undone.",
  needTwo: () => "An event needs two entries to start.",
  needTwoCheckedIn: () => "An event needs two checked-in entries to start.",
  publishListed: () => "Shown in the Tournaments list.",
  publishLinkOnly: () => "It opens by its link only.",
  // Confirmations (one line each).
  sure: (what: string) => `${what}?`,
};

export const TournamentsMessages = { ...had, ...fresh };
