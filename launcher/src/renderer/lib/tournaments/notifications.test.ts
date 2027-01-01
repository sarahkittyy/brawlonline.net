import type {
  TournamentList,
  TournamentListItem,
  TournamentListYou,
  TournamentNotice,
} from "@accounts/tournament_types";
import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("@/lib/social/sounds", () => ({ playSoundWhenReady: vi.fn() }));

import { playSoundWhenReady } from "@/lib/social/sounds";

import { cardOfNotice, useTournamentNotifications } from "./notifications";
import type { CalledSet } from "./use_tournaments";
import { tellCalled } from "./use_tournaments";

const store = () => useTournamentNotifications.getState();
const cards = () => store().cards;
const changes = () => cards().map((c) => c.change);

const NOW = Date.parse("2026-12-30T12:00:00Z");
const you = (over: Partial<TournamentListYou> = {}): TournamentListYou => ({
  entered: true,
  checkedIn: false,
  place: null,
  out: false,
  askedBy: [],
  note: null,
  ...over,
});
const note = (what: NonNullable<TournamentListYou["note"]>["what"], at = "2026-12-29T20:00:00Z") => ({
  what,
  from: "u1",
  fromName: "Sable",
  at,
});
type Event = { state?: "registration" | "check-in" | "running" | "complete"; you: TournamentListYou | null };
const item = (events: Event[], over: Partial<TournamentListItem> = {}): TournamentListItem => ({
  code: "ABCDEF",
  name: "Weekly",
  state: "open",
  phase: "registration",
  startsAt: null,
  listed: true,
  featured: false,
  by: null,
  events: events.map((e, i) => ({
    event: i + 1,
    name: ["Singles", "Doubles", "Crews"][i]!,
    state: e.state ?? "registration",
    players: 1,
    cap: 64,
    entries: 2,
    you: e.you,
  })),
  ...over,
});
const list = (...mine: TournamentListItem[]): TournamentList => ({ mine, featured: [], others: [] });
const see = (...mine: TournamentListItem[]) => store().fromList(list(...mine), NOW);
/** The launcher is closed and opened again. */
const restart = () => store().start("me");

describe("what the player is told from where they stand", () => {
  beforeEach(() => {
    window.localStorage.clear();
    store().start("me");
  });

  it("tells a player who was not there that they missed check-in, until they close it, and then never again", () => {
    const missed = item([{ state: "running", you: you({ entered: false, note: note("missed-check-in") }) }]);
    see(missed);
    expect(changes()).toEqual(["missed-check-in"]);
    // Not closed: told again by the next start.
    restart();
    see(missed);
    expect(changes()).toEqual(["missed-check-in"]);
    store().dismiss(cards()[0]!.id);
    see(missed);
    restart();
    see(missed);
    expect(cards()).toEqual([]);
    // Another account on this computer has not been told anything.
    store().start("other");
    see(missed);
    expect(changes()).toEqual(["missed-check-in"]);
  });

  it("asks for check-in with one card for a tournament, on every start until it is done", () => {
    const open = (a: boolean, b: boolean) =>
      item([
        { state: "check-in", you: you({ checkedIn: a }) },
        { state: "check-in", you: you({ checkedIn: b }) },
        { state: "check-in", you: null },
      ]);
    see(open(false, false));
    expect(cards()).toMatchObject([{ change: "check-in", events: [1, 2], eventName: "Singles, Doubles" }]);
    store().dismiss(cards()[0]!.id);
    see(open(false, false));
    expect(cards()).toEqual([]);
    restart();
    see(open(true, false));
    expect(cards()).toMatchObject([{ change: "check-in", events: [2], eventName: "Doubles" }]);
    see(open(true, true));
    expect(cards()).toEqual([]);
  });

  it("says that check-in comes from an hour before the start on", () => {
    const at = (startsAt: string) => item([{ you: you() }], { startsAt });
    see(at("2026-12-30T13:30:00Z"));
    expect(cards()).toEqual([]);
    see(at("2026-12-30T12:45:00Z"));
    expect(changes()).toEqual(["check-in-soon"]);
    // It opens: the same card says so. Then the event runs.
    see(item([{ state: "check-in", you: you() }], { startsAt: "2026-12-30T12:45:00Z" }));
    expect(changes()).toEqual(["check-in"]);
    see(item([{ state: "running", you: you({ checkedIn: true }) }], { startsAt: "2026-12-30T12:45:00Z" }));
    expect(cards()).toEqual([]);
  });

  it("tells a disqualification, its end, and the next one", () => {
    const running = (over: Partial<TournamentListYou>) => item([{ state: "running", you: you(over) }]);
    see(running({ out: true }));
    expect(changes()).toEqual(["disqualified"]);
    store().dismiss(cards()[0]!.id);
    see(running({ note: note("reinstated") }));
    expect(changes()).toEqual(["reinstated"]);
    store().dismiss(cards()[0]!.id);
    // (A new launcher start, since what was closed in this one stays closed.)
    restart();
    see(running({ out: true, note: note("reinstated") }));
    expect(changes()).toEqual(["disqualified"]);
  });

  it("tells the winner and the ones who are out their place, and a corrected one again", () => {
    see(item([{ state: "complete", you: you({ place: 1 }) }]));
    expect(changes()).toEqual(["won"]);
    see(item([{ state: "running", you: you({ place: 5 }) }]));
    expect(cards()).toMatchObject([{ change: "placed", place: 5 }]);
    store().dismiss(cards()[0]!.id);
    // The result was taken back: they play on, and are out again later in the same place.
    see(item([{ state: "running", you: you() }]));
    restart();
    see(item([{ state: "running", you: you({ place: 5 }) }]));
    expect(cards()).toMatchObject([{ change: "placed", place: 5 }]);
  });

  it("says who left, who asks, who made them staff, and that it was cancelled", () => {
    see(
      item(
        [{ you: null }, { you: you({ note: note("partner-left"), askedBy: [{ uid: "u2", displayName: "Vex" }] }) }],
        {
          role: "mod",
          newStaff: true,
        },
      ),
    );
    expect(cards().map((c) => [c.change, c.fromName, c.role])).toEqual([
      ["staff", undefined, "mod"],
      ["partner", "Vex", undefined],
      ["partner-left", "Sable", undefined],
    ]);
    see(item([{ you: you() }], { state: "cancelled" }));
    expect(changes()).toEqual(["cancelled"]);
    // Whoever runs it knows.
    restart();
    see(item([{ you: you() }], { state: "cancelled", role: "owner" }));
    expect(cards()).toEqual([]);
  });

  it("does not say later what something newer took the place of", () => {
    // Entered by a TO while check-in is open: the check-in card says enough.
    see(item([{ state: "check-in", you: you({ note: note("entered") }) }]));
    expect(changes()).toEqual(["check-in"]);
    see(item([{ state: "check-in", you: you({ checkedIn: true, note: note("entered") }) }]));
    expect(cards()).toEqual([]);
  });

  it("says nothing of a tournament whose news is old, or that is a draft", () => {
    see(
      item([{ state: "complete", you: null }]),
      item([{ you: you({ out: true }) }], { code: "DRAFTS", state: "draft" }),
    );
    expect(cards()).toEqual([]);
  });
});

describe("the sound", () => {
  beforeEach(() => {
    window.localStorage.clear();
    store().start("me");
    vi.useFakeTimers({ now: Date.now() + 60_000 });
    vi.mocked(playSoundWhenReady).mockClear();
    return () => vi.useRealTimers();
  });

  it("comes once for the cards of one moment, and not for a card that is there already", async () => {
    const both = () =>
      see(
        item([{ state: "check-in", you: you() }]),
        item([{ state: "running", you: you({ out: true }) }], { code: "GHJKLM" }),
      );
    both();
    expect(cards()).toHaveLength(2);
    await vi.waitFor(() => expect(playSoundWhenReady).toHaveBeenCalledTimes(1));
    vi.advanceTimersByTime(30_000);
    both();
    await vi.advanceTimersByTimeAsync(10);
    expect(playSoundWhenReady).toHaveBeenCalledTimes(1);
  });
});

describe("a called set's card", () => {
  const called = (calledAt: number, owed: "answer" | "ready" | null): CalledSet =>
    ({
      tournament: { code: "ABCDEF", name: "Weekly" },
      event: { event: 1 },
      set: { id: 3, live: { calledAt, players: [{ owed }, { owed: "answer" }] } },
      slot: 0,
      skew: 0,
    } as unknown as CalledSet);

  beforeEach(() => {
    tellCalled([]);
    store().start("me");
  });

  it("comes with each call: the first, a call again, the end of a hold", () => {
    tellCalled([called(100, "answer")]);
    expect(cards()).toMatchObject([{ change: "called", set: 3, owed: "answer" }]);
    store().dismiss(cards()[0]!.id);
    tellCalled([called(100, "answer")]);
    expect(cards()).toEqual([]);
    tellCalled([called(160, "answer")]);
    expect(changes()).toEqual(["called"]);
    store().dismiss(cards()[0]!.id);
    // In the room and not ready: called again all the same. Ready: nothing is asked of them.
    tellCalled([called(200, "ready")]);
    expect(cards()).toMatchObject([{ owed: "ready" }]);
    store().dismiss(cards()[0]!.id);
    tellCalled([called(300, null)]);
    expect(cards()).toEqual([]);
  });

  it("does not come for a set the player is in already when the launcher opens", () => {
    tellCalled([called(100, "ready")]);
    expect(cards()).toEqual([]);
  });

  it("comes again for a set that was reset and is called anew", () => {
    tellCalled([called(100, "answer")]);
    store().dismiss(cards()[0]!.id);
    tellCalled([]);
    tellCalled([called(400, "answer")]);
    expect(changes()).toEqual(["called"]);
  });
});

describe("a notice's own card", () => {
  const notice = (over: Partial<TournamentNotice>): TournamentNotice => ({
    code: "ABCDEF",
    change: "started",
    ...over,
  });

  it("is made of what the list does not say", () => {
    for (const change of ["chat", "called", "removed", "check-in", "partner", "staff", "platform"] as const) {
      expect(cardOfNotice(notice({ change, event: 1 })), change).toBeNull();
    }
    expect(cardOfNotice(notice({ change: "started", event: 2, name: "Weekly" }))).toMatchObject({
      change: "started",
      event: 2,
      name: "Weekly",
    });
  });

  it("of a cancelled tournament is the list's own", () => {
    window.localStorage.clear();
    store().start("me");
    store().push(cardOfNotice(notice({ change: "cancelled" }))!);
    see(item([{ you: you() }], { state: "cancelled" }));
    expect(changes()).toEqual(["cancelled"]);
  });
});
