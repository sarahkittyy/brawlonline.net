import type { EventSettings, Tournament, TournamentEvent } from "@accounts/tournament_types";
import { create } from "zustand";

import { tournamentApi } from "./api";
import { act } from "./use_tournaments";

/**
 * What a TO typed in a tournament's settings and has not saved (docs/design/tournaments-ui.md §3.2). Kept here and not
 * in the page, so another tab, another event or another page of the launcher loses nothing; and only what they changed
 * is kept, so what another TO saves meanwhile shows in the fields this one did not touch, and is not saved over.
 */
export type EventDraft = { name?: string; settings: Partial<EventSettings> };
export type DetailsDraft = { name?: string; description?: string; starts?: string };

const NO_EVENT: EventDraft = { settings: {} };
const NO_DETAILS: DetailsDraft = {};

export const useDrafts = create<{ events: Record<string, EventDraft>; details: Record<string, DetailsDraft> }>(() => ({
  events: {},
  details: {},
}));

const eventKey = (code: string, event: number) => `${code}/${event}`;

/** Left out, null and "" are the same setting (no ruleset, Project+). */
const same = (a: unknown, b: unknown) => {
  const plain = (v: unknown) => JSON.stringify(v === undefined || v === "" ? null : v);
  return plain(a) === plain(b);
};

/** What still can change once an event has started (the server's `with_clocks_of`). */
const CLOCKS: (keyof EventSettings)[] = ["absenceSeconds", "absenceForfeits", "confirmSeconds", "objectSeconds"];

export const hasStarted = (event: TournamentEvent) => event.state === "running" || event.state === "complete";

/** An event's name and settings as they are on screen: what is stored, with the draft over it. */
export function withDraft(event: TournamentEvent, draft: EventDraft = NO_EVENT) {
  const mine = Object.fromEntries(
    Object.entries(draft.settings).filter(
      ([key, value]) =>
        (!hasStarted(event) || CLOCKS.includes(key as keyof EventSettings)) &&
        !same(value, event.settings[key as keyof EventSettings]),
    ),
  ) as Partial<EventSettings>;
  const name = draft.name ?? event.name;
  return {
    name,
    settings: { ...event.settings, ...mine } as EventSettings,
    changed: name !== event.name || Object.keys(mine).length > 0,
  };
}

/** The set lengths an event can have: what a room's set can be, or any odd one where nothing counts the games. */
export const setLengths = (settings: EventSettings) => (settings.game ? [1, 3, 5, 7, 9] : [3, 5, 7]);

/** The numbers a setting can be. */
export const RANGES = {
  cap: [2, 1024],
  absenceSeconds: [30, 3600],
  confirmSeconds: [0, 600],
  objectSeconds: [0, 3600],
} as const;

/** Whether the settings on screen can be saved as they are. */
export function canSave(name: string, settings: EventSettings): boolean {
  const lengths = setLengths(settings);
  return (
    name.trim() !== "" &&
    lengths.includes(settings.bestOf) &&
    lengths.includes(settings.finalsBestOf) &&
    (Object.keys(RANGES) as (keyof typeof RANGES)[]).every((key) => inRange(settings[key], RANGES[key]))
  );
}

export const inRange = (value: number, [min, max]: readonly [number, number]) =>
  Number.isInteger(value) && value >= min && value <= max;

export function putEvent(code: string, event: number, change: EventDraft | { name: string }) {
  const key = eventKey(code, event);
  useDrafts.setState((s) => {
    const before = s.events[key] ?? NO_EVENT;
    const settings = { ...before.settings, ...("settings" in change ? change.settings : {}) };
    return { events: { ...s.events, [key]: { ...before, ...change, settings } } };
  });
}

export const dropEvent = (code: string, event: number) =>
  useDrafts.setState((s) => {
    const events = { ...s.events };
    delete events[eventKey(code, event)];
    return { events };
  });

export const useEventDraft = (code: string, event: TournamentEvent) =>
  withDraft(
    event,
    useDrafts((s) => s.events[eventKey(code, event.event)]),
  );

/** Saves an event's draft over what is stored now, not over what this page read a while ago. */
export async function saveEvent(code: string, number: number): Promise<void> {
  const draft = useDrafts.getState().events[eventKey(code, number)];
  if (!draft) {
    return;
  }
  const now = (await tournamentApi.get(code)).events.find((e) => e.event === number);
  if (!now) {
    return;
  }
  const { name, settings } = withDraft(now, draft);
  await act(tournamentApi.updateEvent(code, number, { name, settings }));
  dropEvent(code, number);
}

export const putDetails = (code: string, change: DetailsDraft) =>
  useDrafts.setState((s) => ({ details: { ...s.details, [code]: { ...s.details[code], ...change } } }));

export const dropDetails = (code: string) =>
  useDrafts.setState((s) => {
    const details = { ...s.details };
    delete details[code];
    return { details };
  });

/** `2026-11-21T19:00` for a datetime-local input, in this computer's time. */
export function localInput(iso: string | null): string {
  if (!iso) {
    return "";
  }
  const d = new Date(iso);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/** The tournament's own fields as they are on screen. */
export function detailsWithDraft(tournament: Tournament, draft: DetailsDraft = NO_DETAILS) {
  const stored = {
    name: tournament.name,
    description: tournament.description,
    starts: localInput(tournament.startsAt),
  };
  const shown = { ...stored, ...draft };
  return { ...shown, changed: (["name", "description", "starts"] as const).some((key) => shown[key] !== stored[key]) };
}

export const useDetailsDraft = (tournament: Tournament) =>
  detailsWithDraft(
    tournament,
    useDrafts((s) => s.details[tournament.code]),
  );

export async function saveDetails(tournament: Tournament): Promise<void> {
  const draft = useDrafts.getState().details[tournament.code] ?? NO_DETAILS;
  await act(
    // (Only what was changed here: the rest stays as another TO may have saved it.)
    tournamentApi.update(tournament.code, {
      ...(draft.name != null ? { name: draft.name } : {}),
      ...(draft.description != null ? { description: draft.description } : {}),
      ...(draft.starts != null ? { startsAt: draft.starts ? new Date(draft.starts).toISOString() : null } : {}),
    }),
  );
  dropDetails(tournament.code);
}

/** The events of a tournament, and itself (0), that have something not saved. */
export function useUnsaved(tournament: Tournament | undefined): number[] {
  const { events, details } = useDrafts();
  if (!tournament) {
    return [];
  }
  return [
    ...(detailsWithDraft(tournament, details[tournament.code]).changed ? [0] : []),
    ...tournament.events
      .filter((e) => withDraft(e, events[eventKey(tournament.code, e.event)]).changed)
      .map((e) => e.event),
  ];
}
