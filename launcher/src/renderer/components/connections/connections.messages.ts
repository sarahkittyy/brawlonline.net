/**
 * Every word of the connections (docs/design/tournaments.md §21). The first part is the cards,
 * the questions and the page; the second words the launcher already had; the third names of things and states.
 */

/** The cards, the questions and the page. */
const main = {
  connections: () => "Connections",
  // The corner card.
  linkWithParry: () => "Link with parry.gg account",
  view: () => "View",
  // The popup.
  isThisYou: () => "Is this you?",
  adjustLater: () => "You can adjust this later in Settings > Connections",
  yes: () => "Yes",
  no: () => "No",
  // Settings > Connections.
  link: () => "Link",
  linkParryHow: () =>
    "Link by entering your connect code (CODE#123) when registering on parry.gg for a brawl online tournament",
  resetDeclined: () => "Reset declined links",
  resetDeclinedTip: () => "Allow old rejected link requests to go through again.",
  resetDeclinedAsk: () => "Account link requests you previously said No to don't get resent. Reset this?",
  resetDeclinedWhy: () =>
    "This is useful if you accidentally declined a link with a parry.gg account that's actually yours.",
  unlinkWarning: (platform: string) =>
    `CAREFUL. This will break ALL tournaments you are involved in that use ${platform}.`,
  unlink: () => "Unlink",
  // (To a player tournaments are not there for yet.)
  unlinkAsk: (platform: string) => `Unlink ${platform}?`,
  // The staff's alerts.
  alertQuestion: () => "The parry.gg page is missing the code registration requirement. Add it?",
  alertBot: () => "Add the brawlonline bot as a manager of the tournament.",
  // What a TO puts in their sign-up on start.gg.
  registrationText: () => "Link your brawl online account. Unlinked accounts will be DQ'd at tournament start.",
};

/** Already in the launcher. */
const had = {
  cancel: () => "Cancel",
  add: () => "Add",
  save: () => "Save",
  copyLink: () => "Copy link", // profile.messages
  dismiss: () => "Dismiss", // social.messages
  open: () => "Open",
};

/** Names of things and states, as short as they go. */
const fresh = {
  notLinked: () => "Not linked",
  linked: () => "Linked",
  // Who someone signed up on the platform is (a tournament's Entrants, to its staff).
  stateMatched: () => "Matched by a TO",
  stateAsked: () => "Asked",
  stateDeclined: () => "Declined",
  stateConflict: () => "Linked to another account",
  stateTypo: () => "No such code",
  stateBeta: () => "Not in the closed beta",
  stateName: () => "Added by name",
  match: () => "Match",
  unmatch: () => "Unmatch",
  typed: () => "Typed",
  // The staff's other alerts.
  alertToken: () => "Link start.gg as this tournament's organizer.",
  alertKey: () => "This server has no parry.gg key.",
  alertMissing: (platform: string) => `No tournament at that address on ${platform}.`,
  alertDown: (platform: string) => `Can't reach ${platform} right now.`,
  // Details: which tournament there this one is played from.
  playedFrom: () => "Played from",
  none: () => "None",
  address: () => "Address",
  checkNow: () => "Check now",
};

export const ConnectionsMessages = { ...main, ...had, ...fresh };
