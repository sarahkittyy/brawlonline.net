import type { BracketSet, Entry, Tournament, TournamentEvent, TournamentPerson } from "@accounts/tournament_types";

/** A player's entry in one of the tournament's events. */
export type PlayerEntry = { event: TournamentEvent; entry: Entry };

/** Somebody entered in the tournament, once however many events they are in. */
export type FoundPlayer = {
  /** What the address names them by: their uid, or for a linked event's entrant without an account, that entry. */
  key: string;
  name: string;
  /** Null: an entrant on start.gg or parry.gg nobody here is matched to. */
  person: TournamentPerson | null;
  entries: PlayerEntry[];
};

/** Everyone entered in the tournament's events, by name. */
export function tournamentPlayers(tournament: Tournament): FoundPlayer[] {
  const players = new Map<string, FoundPlayer>();
  const add = (key: string, name: string, person: TournamentPerson | null, at: PlayerEntry) => {
    const known = players.get(key);
    if (known) {
      known.entries.push(at);
    } else {
      players.set(key, { key, name, person, entries: [at] });
    }
  };
  for (const event of tournament.events) {
    for (const entry of event.entries) {
      entry.members.forEach((m) => add(m.uid, m.displayName, m, { event, entry }));
      if (entry.members.length === 0 && entry.name) {
        add(`~${event.event}-${entry.id}`, entry.name, null, { event, entry });
      }
    }
  }
  return [...players.values()].sort(
    (a, b) =>
      a.name.localeCompare(b.name, undefined, { sensitivity: "base", numeric: true }) || (a.key < b.key ? -1 : 1),
  );
}

/** Letters as they are typed: no case, no accents ("Pokémon" is found by "pokemon"). */
const plain = (text: string) => text.normalize("NFKD").replace(/\p{M}/gu, "").toLowerCase().trim();

/**
 * The players `text` finds, the likeliest first: a name it starts, then a word in a name (a team's tag stands before
 * many names), then a code it starts, then anywhere in either, or in their name on start.gg or parry.gg. Nothing
 * typed: everyone.
 */
export function findPlayers(players: FoundPlayer[], text: string): FoundPlayer[] {
  const needle = plain(text);
  if (needle === "") {
    return players;
  }
  const rank = (p: FoundPlayer): number => {
    const name = plain(p.name);
    const code = plain(p.person?.connectCode ?? "");
    const at = name.indexOf(needle);
    if (at === 0) {
      return 0;
    }
    if (at > 0 && name.split(/[^\p{L}\p{N}]+/u).some((word) => word.startsWith(needle))) {
      return 1;
    }
    if (code.startsWith(needle)) {
      return 2;
    }
    // (A team's name there is both players': only one player's entry says who it is.)
    const elsewhere = p.entries.some(
      ({ entry }) => entry.members.length < 2 && plain(entry.name ?? "").includes(needle),
    );
    return at > 0 || code.includes(needle) || elsewhere ? 3 : 4;
  };
  // (Sorting keeps the order of equals: by name.)
  return players
    .map((p) => ({ p, rank: rank(p) }))
    .filter((r) => r.rank < 4)
    .sort((a, b) => a.rank - b.rank)
    .map((r) => r.p);
}

/** Their entry in the event shown, else in their first one. */
export function entryFor(player: FoundPlayer, event: number): PlayerEntry {
  return player.entries.find((e) => e.event.event === event) ?? player.entries[0];
}

export type PlayerRun = {
  /** The set they are called to, or else the next one they play; null once they are done, or before the start. */
  now: BracketSet | null;
  /** The sets they finished, the newest first. */
  played: BracketSet[];
};

/** An entry's way through its event's bracket. */
export function playerRun(event: TournamentEvent, entry: Entry): PlayerRun {
  const sets = (event.bracket?.sets ?? []).filter((s) => s.entries.includes(entry.id));
  return {
    now: sets.find((s) => s.status === "ready") ?? sets.find((s) => s.status === "waiting") ?? null,
    played: sets.filter((s) => s.status === "done").sort((a, b) => (b.endedAt ?? 0) - (a.endedAt ?? 0) || b.id - a.id),
  };
}

/** An entry's seed, where the viewer may see it: once the bracket is everyone's, and before that the staff. */
export function shownSeed(event: TournamentEvent, entry: Entry, staff: boolean): number | null {
  const started = event.state === "running" || event.state === "complete";
  if (!entry.whole || !(started || event.settings.bracketPublished === true || staff)) {
    return null;
  }
  // (As in Entrants: before the start they are listed in the order they are seeded.)
  return entry.seed ?? event.entries.filter((e) => e.whole).indexOf(entry) + 1;
}
