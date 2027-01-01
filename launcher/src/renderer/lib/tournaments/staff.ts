import type { BracketSet, Entry, EntryMember, Tournament, TournamentEvent } from "@accounts/tournament_types";

/** The events of the same tournament a player of this side is playing a set of right now, by name. */
export function playingElsewhere(tournament: Tournament, event: TournamentEvent, set: BracketSet, slot: 0 | 1) {
  const side = event.entries.find((e) => e.id === set.entries[slot]);
  const uids = new Set(side?.members.map((m) => m.uid) ?? []);
  const names: string[] = [];
  for (const other of tournament.events) {
    if (other.event === event.event || other.state !== "running") {
      continue;
    }
    const mine = new Set(other.entries.filter((e) => e.members.some((m) => uids.has(m.uid))).map((e) => e.id));
    const plays = (other.bracket?.sets ?? []).some(
      (s) =>
        s.status === "ready" &&
        !s.held &&
        s.live != null &&
        ([0, 1] as const).some((side) => {
          const id = s.entries[side];
          // (In its room, or in a game: they answered the call and are not gone again.)
          return id != null && mine.has(id) && s.live!.players[side].owed !== "answer" && !s.live!.players[side].absent;
        }),
    );
    if (plays) {
      names.push(other.name);
    }
  }
  return names;
}

/** Somebody the start takes out of the event, and why. */
export type Dropped = { entry: Entry; why: "check-in" | "partner"; missing: EntryMember[] };

/** What the start does with an event's entries as they are now (the server's `running`). */
export function startOutcome(event: TournamentEvent): { stay: Entry[]; dropped: Dropped[] } {
  const stay: Entry[] = [];
  const dropped: Dropped[] = [];
  for (const entry of event.entries) {
    const missing = event.state === "check-in" ? entry.members.filter((m) => !m.checkedIn) : [];
    if (missing.length > 0) {
      dropped.push({ entry, why: "check-in", missing });
    } else if (!entry.whole) {
      dropped.push({ entry, why: "partner", missing: [] });
    } else {
      stay.push(entry);
    }
  }
  return { stay, dropped };
}

/** How many of an event's players have checked in, of how many. */
export function checkedIn(event: TournamentEvent): [number, number] {
  const members = event.entries.flatMap((e) => e.members);
  return [members.filter((m) => m.checkedIn).length, members.length];
}
