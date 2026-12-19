import { describe, expect, it } from "vitest";

import { fitsRoom, GECKO_LINES_MAX, isRunnable, parsePastedCode } from "./code_rules";
import {
  cleanCodes,
  codeLists,
  gameIniNames,
  parseDatabaseCodes,
  parseIniCodes,
  recommendedCodes,
  recommendedKey,
  startingCodes,
  updateRecommended,
} from "./codes";
import type { ModCode } from "./types";

const gecko = (name: string, lines = 1): ModCode => ({
  name,
  kind: "gecko",
  lines: Array.from({ length: lines }, (_, i) => `04${i.toString(16).padStart(6, "0").toUpperCase()} 00000001`),
});

describe("game inis", () => {
  it("are read in Dolphin's order", () => {
    expect(gameIniNames("GALE01", 2)).toEqual(["G", "GAL", "GALE01", "GALE01r2"]);
    expect(gameIniNames("GALE01")).toEqual(["G", "GAL", "GALE01"]);
  });

  it("give their codes as Dolphin reads them", () => {
    const ini = parseIniCodes(
      [
        "[Gecko]",
        "# a comment",
        "$Netplay Safe Kill Music [Dan Salvato, Summate]",
        "*First note",
        "*Second note",
        "c21c28bc 00000002",
        "+$On Already",
        "04001234 00000001",
        "$Has Options",
        "0412XXXX 00000001",
        "[Gecko_Enabled]",
        "$Netplay Safe Kill Music",
        "[ActionReplay]",
        "$Max Coins [not an author]",
        "0C3B3D2A-8A3C4-1D2E8",
        "[ActionReplay_Disabled]",
        "$Max Coins [not an author]",
        "[Core]",
        "MMU = True",
      ].join("\r\n"),
    );
    expect(ini.codes).toEqual([
      {
        name: "Netplay Safe Kill Music",
        author: "Dan Salvato, Summate",
        kind: "gecko",
        lines: ["C21C28BC 00000002"],
        notes: "First note\nSecond note",
        enabled: false,
      },
      { name: "On Already", kind: "gecko", lines: ["04001234 00000001"], enabled: true },
      { name: "Has Options", kind: "gecko", lines: ["0412XXXX 00000001"], enabled: false },
      // An AR code's whole title is its name.
      { name: "Max Coins [not an author]", kind: "ar", lines: ["0C3B3D2A-8A3C4-1D2E8"], enabled: false },
    ]);
    expect([...ini.enabled]).toEqual(["gecko\u0000Netplay Safe Kill Music"]);
    expect([...ini.disabled]).toEqual(["ar\u0000Max Coins [not an author]"]);
    expect(isRunnable(ini.codes[2])).toBe(false);
  });

  it("start a game with what Dolphin runs: on in the player's ini, or Dolphin's own unless turned off", () => {
    const own = parseIniCodes(
      ["[Gecko]", "$Mine", "04000000 00000001", "[Gecko_Enabled]", "$Mine", "[Gecko_Disabled]", "$SSL Patch"].join(
        "\n",
      ),
    );
    const dolphin = parseIniCodes(
      [
        "[Gecko]",
        "$SSL Patch",
        "04000004 00000001",
        "$Default On",
        "04000008 00000001",
        "[Gecko_Enabled]",
        "$SSL Patch",
        "$Default On",
      ].join("\n"),
    );
    expect(startingCodes(own, dolphin).on.map((c) => [c.name, c.source])).toEqual([
      ["Mine", "own"],
      ["Default On", "dolphin"],
    ]);
  });

  it("show a code once, in the first list that has it", () => {
    const code = "[Gecko]\n$Shared\n04000000 00000001\n$Other\n04000004 00000001\n";
    const lists = codeLists(
      { ...parseIniCodes(code), files: ["own.ini"] },
      parseIniCodes(code + "$Dolphin Only\n04000008 00000001\n"),
      [{ name: "Other", kind: "gecko", lines: ["04000004 00000001"] }],
    );
    expect(lists.own.map((c) => c.name)).toEqual(["Shared"]);
    expect(lists.dolphin.map((c) => c.name)).toEqual(["Dolphin Only"]);
  });
});

describe("the code database", () => {
  it("is read as Dolphin's Download Codes reads it, each version's codes saying their version", () => {
    const text = [
      "GALE01",
      "Super Smash Bros. Melee",
      "",
      "Version 1.0",
      "",
      "Target Test Never Ends [Link Master]",
      "041C3374 38030000",
      "",
      "Unrestricted Pause Camera [Link Master]",
      "04450F94 42000000",
      "04450F98 42000000",
      "Co-author: Jay007",
      "",
      "Version 1.1",
      "",
      "Target Test Never Ends [Link Master]",
      "041C3CD8 38030000",
      "",
    ].join("\r\n");
    expect(parseDatabaseCodes(text)).toEqual([
      {
        name: "Target Test Never Ends",
        author: "Link Master",
        kind: "gecko",
        lines: ["041C3374 38030000"],
        notes: "Version 1.0",
      },
      {
        name: "Unrestricted Pause Camera",
        author: "Link Master",
        kind: "gecko",
        lines: ["04450F94 42000000", "04450F98 42000000"],
        notes: "Version 1.0\nCo-author: Jay007",
      },
      {
        name: "Target Test Never Ends",
        author: "Link Master",
        kind: "gecko",
        lines: ["041C3CD8 38030000"],
        notes: "Version 1.1",
      },
    ]);
  });
});

describe("a pasted code", () => {
  it("is Gecko or Action Replay, as picked, and an encrypted line makes it Action Replay", () => {
    expect(parsePastedCode(" 0426b6a0   0000001e \n\n04001234 00000001", "gecko")).toEqual({
      kind: "gecko",
      lines: ["0426B6A0 0000001E", "04001234 00000001"],
    });
    expect(parsePastedCode("04002F04 CAFEBABE", "ar")?.kind).toBe("ar");
    expect(parsePastedCode("0C3B-3D2A-8A3C4\n1D2E-8F00-3B1C2", "gecko")).toEqual({
      kind: "ar",
      lines: ["0C3B-3D2A-8A3C4", "1D2E-8F00-3B1C2"],
    });
  });

  it("is refused when a line is not a code line", () => {
    expect(parsePastedCode("0412XXXX 00000001", "gecko")).toBeNull();
    expect(parsePastedCode("hello", "gecko")).toBeNull();
    expect(parsePastedCode("0C3B-3D2A-8A3C4", "gecko")?.kind).toBe("ar");
    expect(parsePastedCode("   ", "gecko")).toBeNull();
  });
});

describe("a room's codes", () => {
  it("fit the Gecko code lines the game's RAM holds", () => {
    expect(fitsRoom([gecko("a", GECKO_LINES_MAX)])).toBe(true);
    expect(fitsRoom([gecko("a", GECKO_LINES_MAX), gecko("b")])).toBe(false);
    // Action Replay codes run from Dolphin, not from the game's RAM.
    expect(fitsRoom([gecko("a", GECKO_LINES_MAX), { name: "ar", kind: "ar", lines: ["04002F04 CAFEBABE"] }])).toBe(
      true,
    );
  });

  it("are kept checked: runnable, in order, as many as fit", () => {
    const big = gecko("big", GECKO_LINES_MAX - 1);
    const kept = cleanCodes({
      on: [
        { ...big, source: "dolphin" },
        { ...gecko("too many", 2), source: "dolphin" },
        { ...gecko("fits"), source: "own" },
        { name: "options", kind: "gecko", lines: ["0412XXXX 00000001"], source: "database" },
      ],
      yours: [{ name: " \u0001 ", kind: "gecko", lines: ["04000000 00000001"] }],
    });
    expect(kept.on.map((c) => c.name)).toEqual(["big", "fits"]);
    expect(kept.yours).toEqual([]);
  });
});

describe("recommended codes", () => {
  const table = {
    STKE08: [
      { name: "All Characters", author: "James", kind: "gecko", on: true, lines: ["043EBA84 FFFFFFFF"] },
      { name: "Optional", kind: "gecko", lines: ["04000010 00000001"] },
    ],
    GALE01r2: [{ name: "Rev2 Only", kind: "gecko", on: true, lines: ["041A4C24 C0429A7C"] }],
  };
  const v1 = recommendedCodes("STKE08", null, table);
  const v2 = recommendedCodes("STKE08", null, {
    STKE08: [...table.STKE08, { name: "Skip Intro", kind: "gecko", on: true, lines: ["04000014 00000001"] }],
  });
  const mine = { ...gecko("Mine"), source: "own" as const };
  const MINE = ["[Gecko]", "+$Mine", "04000000 00000001"].join("\n");

  it("are the launcher's list for the game's exact ID (and revision), each on by default or not", () => {
    expect(v1).toEqual([
      { name: "All Characters", author: "James", kind: "gecko", lines: ["043EBA84 FFFFFFFF"], enabled: true },
      { name: "Optional", kind: "gecko", lines: ["04000010 00000001"], enabled: false },
    ]);
    expect(recommendedCodes("STKJ08", null, table)).toEqual([]);
    // Revision-qualified entries match only that revision.
    expect(recommendedCodes("GALE01", 2, table).map((c) => c.name)).toEqual(["Rev2 Only"]);
    expect(recommendedCodes("GALE01", 0, table)).toEqual([]);
    expect(recommendedCodes("GALE01", null, table)).toEqual([]);
    // Tatsunoko vs. Capcom (US) and Melee (US Rev 2) have them in the launcher's own list.
    expect(recommendedCodes("STKE08").filter((c) => c.enabled).length).toBeGreaterThan(0);
    expect(recommendedCodes("STKE08").every((c) => isRunnable(c))).toBe(true);
    expect(recommendedCodes("GALE01", 2).filter((c) => c.enabled).length).toBeGreaterThan(0);
    expect(recommendedCodes("GALE01", 2).every((c) => isRunnable(c))).toBe(true);
    expect(recommendedCodes("GALE01", 0)).toEqual([]);
    // The key changes only with the ones on by default.
    const offChanged = v1.map((c) => (c.enabled ? c : { ...c, lines: ["04000018 00000001"] }));
    expect(recommendedKey(offChanged)).toBe(recommendedKey(v1));
    expect(recommendedKey(v2)).not.toBe(recommendedKey(v1));
    expect(recommendedKey([])).toBeNull();
  });

  it("start a game on, after the player's Dolphin's, and show above Dolphin's", () => {
    const own = parseIniCodes(MINE);
    const start = startingCodes(own, parseIniCodes(""), v1);
    expect(start.on.map((c) => [c.name, c.source])).toEqual([
      ["Mine", "own"],
      ["All Characters", "recommended"],
    ]);
    expect(start).toMatchObject({ changed: false, recommended: recommendedKey(v1) });
    const dolphin = parseIniCodes(["[Gecko]", "$Optional", "04000010 00000001"].join("\n"));
    const lists = codeLists({ ...own, files: [] }, dolphin, [], v1);
    expect(lists.recommended.map((c) => c.name)).toEqual(["All Characters", "Optional"]);
    expect(lists.dolphin).toEqual([]);
  });

  it("come with an update while the player never changed the game's codes", () => {
    const start = startingCodes(parseIniCodes(MINE), parseIniCodes(""), v1);
    const next = updateRecommended(start, v2);
    expect(next.on.map((c) => [c.name, c.source])).toEqual([
      ["Mine", "own"],
      ["All Characters", "recommended"],
      ["Skip Intro", "recommended"],
    ]);
    expect(next).toMatchObject({ changed: false, recommended: recommendedKey(v2) });
    // Nothing new: the same codes.
    expect(updateRecommended(next, v2)).toBe(next);
    // A launcher without them takes them away again.
    const none = updateRecommended(next, []);
    expect(none.on.map((c) => c.name)).toEqual(["Mine"]);
    expect(none).not.toHaveProperty("recommended");
  });

  it("leave the codes alone once the player changed them, or had codes from before", () => {
    const start = startingCodes(parseIniCodes(""), parseIniCodes(""), v1);
    const changed = { ...start, on: [], changed: true };
    expect(updateRecommended(changed, v2)).toBe(changed);
    // Kept before the launcher asked: only a game with no codes at all takes them.
    const old = { on: [mine], yours: [] };
    expect(updateRecommended(old, v2)).toBe(old);
    const empty = updateRecommended({ on: [], yours: [] }, v2);
    expect(empty.on.map((c) => c.name)).toEqual(["All Characters", "Skip Intro"]);
    expect(empty.changed).toBe(false);
  });
});
