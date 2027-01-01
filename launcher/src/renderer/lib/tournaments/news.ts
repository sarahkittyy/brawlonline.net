import type {
  PlayerNote,
  StaffRole,
  TournamentList,
  TournamentListEvent,
  TournamentListItem,
  TournamentNotice,
} from "@accounts/tournament_types";

/** What a corner card is about: a notice's change, or where the player stands (`newsOf`). */
export type CardChange =
  | Exclude<TournamentNotice["change"], "chat" | "platform" | "needs" | "changed" | "list" | "access">
  | PlayerNote["what"]
  | "check-in-soon"
  | "won"
  | "placed";

/** Something to tell the player of, and which one it is: told once per `version`. */
export type News = {
  id: string;
  version: string;
  change: CardChange;
  code: string;
  /** The tournament's name, for before its read is there. */
  name?: string;
  event: number;
  /** The event's name, when the tournament has more than one; the check-in card's, every one it is about. */
  eventName?: string;
  /** Every event the check-in card is about. */
  events?: number[];
  set?: number;
  /** A player: who asked to team, who is the partner now, who left. */
  from?: string;
  fromName?: string;
  place?: number;
  role?: StaffRole;
  /**
   * Told once, whatever the launcher does meanwhile: closed, it does not come back when the launcher opens again.
   * Without it (check-in, a partner's request) a closed card comes back with the next start, while it still holds.
   */
  once?: boolean;
};

/** How long before a tournament's start its players hear that check-in comes, and until when after it. */
const SOON_BEFORE_MS = 60 * 60_000;
const SOON_AFTER_MS = 3 * 60 * 60_000;

/** The notes that say the player was taken out. */
export const TAKEN_OUT: ReadonlySet<string> = new Set([
  "removed",
  "missed-check-in",
  "partner-missed-check-in",
  "no-partner",
]);

/** Entered, check-in open, and not checked in. */
export function owesCheckIn(event: TournamentListEvent): boolean {
  return event.state === "check-in" && event.you?.entered === true && !event.you.checkedIn;
}

/**
 * What there is to tell the player of a tournament that is theirs, from where they stand (the list's `you`,
 * server/crates/accounts/src/tournaments.rs `list`): not from having been online when it happened. `told`: what of
 * it is no news any more though it was never shown, since something newer took its place.
 */
export function newsOf(item: TournamentListItem, now: number): { news: News[]; told: News[] } {
  const news: News[] = [];
  const told: News[] = [];
  const several = item.events.length > 1;
  const about = { code: item.code, name: item.name };
  if (item.state === "cancelled") {
    // (Its own staff did that.)
    if (item.role == null && item.events.some((e) => e.you?.entered)) {
      news.push({ ...about, id: `cancelled/${item.code}`, version: "", change: "cancelled", event: 0, once: true });
    }
    return { news, told };
  }
  if (item.newStaff && item.role) {
    const { role } = item;
    news.push({ ...about, id: `staff/${item.code}`, version: role, change: "staff", event: 0, role, once: true });
  }
  if (item.state !== "open") {
    return { news, told };
  }

  const due = item.events.filter(owesCheckIn);
  const starts = item.startsAt ? new Date(item.startsAt).getTime() : NaN;
  const soon =
    now >= starts - SOON_BEFORE_MS && now < starts + SOON_AFTER_MS
      ? item.events.filter((e) => e.state === "registration" && e.you?.entered)
      : [];
  // One card for the tournament, however many of its events the player is in.
  const checkIn = due.length > 0 ? due : soon;
  if (checkIn.length > 0) {
    news.push({
      ...about,
      id: `check-in/${item.code}`,
      version: `${due.length > 0 ? "due" : "soon"}:${checkIn.map((e) => e.event).join()}`,
      change: due.length > 0 ? "check-in" : "check-in-soon",
      event: checkIn[0]!.event,
      events: checkIn.map((e) => e.event),
      eventName: several ? checkIn.map((e) => e.name).join(", ") : undefined,
    });
  }

  for (const event of item.events) {
    const you = event.you;
    if (!you) {
      continue;
    }
    const base = { ...about, event: event.event, eventName: several ? event.name : undefined };
    const key = `${item.code}/${event.event}`;
    for (const asker of you.askedBy) {
      news.push({
        ...base,
        id: `partner/${key}/${asker.uid}`,
        version: "",
        change: "partner",
        from: asker.uid,
        fromName: asker.displayName,
      });
    }
    // Where they stand: the first of these that is so.
    const standing: News[] = [];
    const stands = (change: CardChange, version: string, more: Partial<News> = {}) =>
      standing.push({ ...base, id: `standing/${key}`, version, change, once: true, ...more });
    if (you.entered && you.out) {
      stands("disqualified", "out");
    } else if (you.entered && you.place != null) {
      stands(you.place === 1 ? "won" : "placed", `place:${you.place}`, { place: you.place });
    }
    const note = you.note;
    if (note && TAKEN_OUT.has(note.what) !== you.entered && (note.what !== "partner-left" || taking(event))) {
      stands(note.what, `${note.what}@${note.at}`, {
        from: note.from ?? undefined,
        fromName: note.fromName ?? undefined,
      });
    }
    // (Asked to check in, a player knows that they are entered.)
    const first = due.includes(event) && standing[0]?.change === "entered" ? undefined : standing[0];
    if (first) {
      news.push(first);
    }
    // (A place and a disqualification can come again; a note is of its moment.)
    told.push(...standing.filter((s) => s !== first && s.version.includes("@")));
  }
  return { news, told };
}

const taking = (event: TournamentListEvent) => event.state === "registration" || event.state === "check-in";

/** Everything there is to tell the player, in the list's order. */
export function newsOfList(list: TournamentList, now: number): { news: News[]; told: News[] } {
  const each = list.mine.map((item) => newsOf(item, now));
  return { news: each.flatMap((e) => e.news), told: each.flatMap((e) => e.told) };
}
