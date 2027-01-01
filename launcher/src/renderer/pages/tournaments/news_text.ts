import type { PlayerNote } from "@accounts/tournament_types";

import { TournamentsMessages as Messages } from "./tournaments.messages";

/** What was done to the player in an event, as their corner card and their strip on its page say it. */
export function noteText(what: PlayerNote["what"], from: string | null | undefined): string {
  const name = from ?? Messages.partner();
  switch (what) {
    case "entered":
      return Messages.youWereEntered();
    case "removed":
      return Messages.aToRemovedYou();
    case "reinstated":
      return Messages.youWerePutBack();
    case "teamed":
      return Messages.isYourPartner(name);
    case "partner-left":
      return Messages.isNoLongerYourPartner(name);
    case "missed-check-in":
      return Messages.youMissedCheckIn();
    case "partner-missed-check-in":
      return Messages.partnerMissedCheckIn(name);
    case "no-partner":
      return Messages.youHadNoPartner();
  }
}
