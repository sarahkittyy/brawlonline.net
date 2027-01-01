import type { Entry, EventPlatform, Tournament, TournamentEvent } from "@accounts/tournament_types";
import { describe, expect, it } from "vitest";

import { ConnectionsMessages } from "@/components/connections/connections.messages";

import { eventProblemText, platformAlertCount } from "./platform_bits";
import { entryName } from "./shared";

const link = (over: Partial<EventPlatform> = {}): EventPlatform => ({
  event: "tournament/test-9197/event/project-singles",
  url: "https://www.start.gg/tournament/test-9197/event/project-singles",
  name: "Project+ Singles",
  started: true,
  readAt: 1,
  down: false,
  queued: 0,
  ...over,
});

const entry = (over: Partial<Entry> = {}): Entry => ({
  id: 1,
  seed: 1,
  whole: true,
  checkedIn: false,
  place: null,
  out: false,
  members: [],
  ...over,
});

describe("a linked event (tournaments.md 7.3)", () => {
  it("names an entrant nobody here is matched to by its name there", () => {
    expect(entryName(entry({ platformId: "25340385", name: "gamer8" }))).toBe("gamer8");
    const member = { uid: "u", displayName: "Hazel", connectCode: "HAZE#807", checkedIn: false };
    expect(entryName(entry({ platformId: "25340385", name: "gamer8", members: [member] }))).toBe("Hazel");
  });

  it("says what is wrong with its link in the alerts' words", () => {
    expect(eventProblemText(link(), "startgg")).toBeNull();
    expect(eventProblemText(link({ down: true }), "startgg")).toBe(ConnectionsMessages.alertDown("start.gg"));
    expect(eventProblemText(link({ problem: "token", down: true }), "startgg")).toBe(ConnectionsMessages.alertToken());
    expect(eventProblemText(link({ problem: "missing" }), "parry")).toBe(ConnectionsMessages.alertMissing("parry.gg"));
    expect(eventProblemText(link({ problem: "shape", detail: "several pools" }), "startgg")).toBe("several pools");
  });

  it("counts its link's problem and each refused write in the staff's badge", () => {
    const event = (platform: EventPlatform | null) => ({ event: 1, platform } as unknown as TournamentEvent);
    const writes = [{ set: 1, what: "report", error: "no", at: "" }];
    const tournament = {
      platform: { alerts: [{ kind: "token" }] },
      events: [event(link({ problem: "down", down: true, writes })), event(null)],
    } as unknown as Tournament;
    expect(platformAlertCount(tournament)).toBe(3);
  });
});
