import { describe, expect, it } from "vitest";

import { type BrawlLink, findBrawlLink, modUrl, parseBrawlLink } from "./brawl_link";

/** A create-room link, or undefined. */
const created = (link: string) => {
  const l = parseBrawlLink(link);
  return l?.kind === "create-room" ? (l as Extract<BrawlLink, { kind: "create-room" }>) : undefined;
};

describe("brawlonline:// links", () => {
  it("reads room/create with a ruleset", () => {
    expect(parseBrawlLink("brawlonline://room/create?ruleset=KFQBTR")).toEqual({
      kind: "create-room",
      ruleset: "KFQBTR",
      isPrivate: false,
    });
    expect(parseBrawlLink("brawlonline://room/create/?ruleset=kfqbtr")).toEqual({
      kind: "create-room",
      ruleset: "KFQBTR",
      isPrivate: false,
    });
    expect(created("BRAWLONLINE://Room/Create?ruleset=KFQBTR&x=1")?.ruleset).toBe("KFQBTR");
    expect(parseBrawlLink("brawlonline://room/create")).toEqual({
      kind: "create-room",
      ruleset: null,
      isPrivate: false,
    });
  });

  it("reads a private create (the website's CREATE PRIVATE ROOM)", () => {
    expect(parseBrawlLink("brawlonline://room/create?ruleset=KFQBTR&private=1")).toEqual({
      kind: "create-room",
      ruleset: "KFQBTR",
      isPrivate: true,
    });
    expect(created("brawlonline://room/create?private=true")?.isPrivate).toBe(true);
    expect(created("brawlonline://room/create?ruleset=KFQBTR&private=0")?.isPrivate).toBe(false);
    expect(created("brawlonline://room/create?ruleset=KFQBTR&private=")?.isPrivate).toBe(false);
  });

  it("reads a tournament, its event, and a set to open or watch (the website's /t/<code> page)", () => {
    expect(parseBrawlLink("brawlonline://tournament/GKCLRV")).toEqual({
      kind: "tournament",
      code: "GKCLRV",
      event: null,
      set: null,
      watch: false,
    });
    expect(parseBrawlLink("brawlonline://tournament/gkclrv/?event=2")).toEqual({
      kind: "tournament",
      code: "GKCLRV",
      event: 2,
      set: null,
      watch: false,
    });
    expect(parseBrawlLink("brawlonline://tournament/GKCLRV?event=1&set=0&watch=1")).toEqual({
      kind: "tournament",
      code: "GKCLRV",
      event: 1,
      set: 0,
      watch: true,
    });
    // A set without watch opens its panel; watch without a set is nothing to watch.
    expect(parseBrawlLink("brawlonline://tournament/GKCLRV?set=9")).toMatchObject({ set: 9, watch: false });
    expect(parseBrawlLink("brawlonline://tournament/GKCLRV?watch=1")).toMatchObject({ set: null, watch: false });
    // Numbers that are not small whole ones are left out, not guessed.
    expect(parseBrawlLink("brawlonline://tournament/GKCLRV?event=0&set=-1")).toMatchObject({ event: null, set: null });
    expect(parseBrawlLink("brawlonline://tournament/GKCLRV?event=1e3&set=1.5")).toMatchObject({
      event: null,
      set: null,
    });
    for (const bad of [
      "brawlonline://tournament/",
      "brawlonline://tournament/AEIOUY",
      "brawlonline://tournament/GKCL",
      "brawlonline://tournament/GKCLRV/extra",
      "brawlonline://tournaments/GKCLRV",
    ]) {
      expect(parseBrawlLink(bad), bad).toBeNull();
    }
  });

  it("reads the Wii page (the website's /wii)", () => {
    expect(parseBrawlLink("brawlonline://wii")).toEqual({ kind: "wii" });
    expect(parseBrawlLink("brawlonline://wii/")).toEqual({ kind: "wii" });
    expect(parseBrawlLink("brawlonline://wii/card")).toBeNull();
  });

  it("drops everything else", () => {
    for (const bad of [
      "brawlonline://room/create?ruleset=KFQB",
      "brawlonline://room/create?ruleset=AEIOUY",
      "brawlonline://room/join?code=KFQA",
      "brawlonline://room/join",
      "brawlonline://watch?stream=0123456789",
      "brawlonline://watch?stream=0123456789xy",
      "brawlonline://ruleset/KFQBTR",
      "brawlonline:",
      "https://brawlonline.net/r/KFQBTR",
      "slippi://room/create?ruleset=KFQBTR",
      "not a url",
    ]) {
      expect(parseBrawlLink(bad), bad).toBeNull();
    }
  });

  it("reads the Discord activity's room/join and watch (through the website's /?join= and /?watch=)", () => {
    expect(parseBrawlLink("brawlonline://room/join?code=KFQB")).toEqual({ kind: "join-room", code: "KFQB" });
    expect(parseBrawlLink("brawlonline://room/join/?code=kfqb")).toEqual({ kind: "join-room", code: "KFQB" });
    expect(parseBrawlLink("brawlonline://watch?stream=0123456789AB")).toEqual({
      kind: "watch",
      stream: "0123456789ab",
    });
  });

  it("reads play", () => {
    expect(parseBrawlLink("brawlonline://play")).toEqual({ kind: "play" });
    expect(parseBrawlLink("brawlonline://play/")).toEqual({ kind: "play" });
    expect(parseBrawlLink("brawlonline://play/now")).toBeNull();
  });

  it("reads a mod's page", () => {
    expect(parseBrawlLink("brawlonline://mod?id=247084")).toEqual({ kind: "mod", id: "247084" });
    // (`bo<number>`: one on our own server.)
    expect(parseBrawlLink("brawlonline://mod?id=nu16250")).toEqual({ kind: "mod", id: "nu16250" });
    expect(parseBrawlLink("brawlonline://mod?id=bo12")).toEqual({ kind: "mod", id: "bo12" });
    for (const id of ["", "0", "12a", "-1", "12345678901", "../1", "bo", "bo0", "bobo1", "xbo1"]) {
      expect(parseBrawlLink(`brawlonline://mod?id=${id}`), id).toBeNull();
    }
    expect(parseBrawlLink("brawlonline://mod")).toBeNull();
    expect(modUrl("247084")).toBe("https://brawlonline.net/?mod=247084");
  });

  it("finds a link on a command line", () => {
    expect(findBrawlLink(["Brawl Online.exe", "--flag", "brawlonline://room/create?ruleset=KFQBTR"])).toBe(
      "brawlonline://room/create?ruleset=KFQBTR",
    );
    expect(findBrawlLink(["Brawl Online.exe", "C:\replaysa.rep"])).toBeUndefined();
  });
});
