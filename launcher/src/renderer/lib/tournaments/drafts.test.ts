import type { EventSettings, Tournament, TournamentEvent } from "@accounts/tournament_types";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { tournamentApi } from "./api";
import { canSave, putEvent, saveEvent, useDrafts, withDraft } from "./drafts";

const settings: EventSettings = {
  players: 1,
  format: { type: "double-elimination", grandFinalReset: true },
  ruleset: null,
  bestOf: 3,
  finalsBestOf: 5,
  finalsFrom: 8,
  cap: 64,
  absenceSeconds: 300,
  absenceForfeits: false,
  confirmSeconds: 60,
  objectSeconds: 120,
};
const event = (over: Partial<TournamentEvent> = {}): TournamentEvent => ({
  event: 1,
  name: "Singles",
  state: "registration",
  settings,
  you: null,
  entries: [],
  bracket: null,
  ...over,
});

describe("a TO's unsaved settings", () => {
  beforeEach(() => {
    useDrafts.setState({ events: {}, details: {} });
    vi.restoreAllMocks();
  });

  it("are what was typed, over whatever is stored", () => {
    putEvent("AAAAAA", 1, { settings: { cap: 16 } });
    const draft = useDrafts.getState().events["AAAAAA/1"];
    expect(withDraft(event(), draft)).toMatchObject({ changed: true, settings: { cap: 16, absenceSeconds: 300 } });
    // Another TO saves another field: it shows, and the one typed here stays.
    const theirs = event({ settings: { ...settings, absenceSeconds: 90 } });
    expect(withDraft(theirs, draft).settings).toMatchObject({ cap: 16, absenceSeconds: 90 });
    // Typed back to what is stored: nothing to save.
    putEvent("AAAAAA", 1, { settings: { cap: 64 } });
    expect(withDraft(event(), useDrafts.getState().events["AAAAAA/1"]).changed).toBe(false);
  });

  it("keep only the clocks once the event has started", () => {
    const started = event({ state: "running" });
    expect(withDraft(started, { settings: { cap: 16 } }).changed).toBe(false);
    expect(withDraft(started, { settings: { cap: 16, confirmSeconds: 30 } }).settings).toMatchObject({
      cap: 64,
      confirmSeconds: 30,
    });
  });

  it("cannot be saved while a number is out of its range or missing", () => {
    expect(canSave("Singles", settings)).toBe(true);
    expect(canSave("Singles", { ...settings, cap: 1 })).toBe(false);
    expect(canSave("Singles", { ...settings, absenceSeconds: NaN })).toBe(false);
    expect(canSave("Singles", { ...settings, bestOf: 9 })).toBe(false);
    expect(canSave(" ", settings)).toBe(false);
  });

  it("are saved over what the server has now, not what the page read", async () => {
    const now = { events: [event({ settings: { ...settings, absenceSeconds: 90 } })] } as unknown as Tournament;
    vi.spyOn(tournamentApi, "get").mockResolvedValue(now);
    const update = vi.spyOn(tournamentApi, "updateEvent").mockResolvedValue({ ...now, code: "AAAAAA", now: 0 });
    putEvent("AAAAAA", 1, { settings: { cap: 16 } });
    await saveEvent("AAAAAA", 1);
    expect(update.mock.calls[0]?.[2]).toEqual({
      name: "Singles",
      settings: { ...settings, cap: 16, absenceSeconds: 90 },
    });
    expect(useDrafts.getState().events).toEqual({});
  });
});
