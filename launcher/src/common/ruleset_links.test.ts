import { describe, expect, it } from "vitest";

import { parseRulesetRef, splitRulesetLinks } from "./ruleset_links";

describe("splitRulesetLinks", () => {
  it("finds the website's links, with or without https:// and www.", () => {
    expect(splitRulesetLinks("use https://brawlonline.net/r/KFQBTR please")).toEqual([
      { text: "use " },
      { text: "https://brawlonline.net/r/KFQBTR", code: "KFQBTR" },
      { text: " please" },
    ]);
    for (const link of [
      "brawlonline.net/r/kfqbtr",
      "www.brawlonline.net/r/KFQBTR",
      "http://Brawlonline.net/r/KFQBTR/",
    ]) {
      expect(splitRulesetLinks(link)).toEqual([{ text: link, code: "KFQBTR" }]);
    }
    // A staging stage's own.
    expect(splitRulesetLinks("http://192.168.0.10:18080/r/KFQBTR")[0].code).toBe("KFQBTR");
  });

  it("leaves the sentence's punctuation, and takes several", () => {
    expect(splitRulesetLinks("(brawlonline.net/r/KFQBTR), or brawlonline.net/r/BCDFGH?")).toEqual([
      { text: "(" },
      { text: "brawlonline.net/r/KFQBTR", code: "KFQBTR" },
      { text: "), or " },
      { text: "brawlonline.net/r/BCDFGH", code: "BCDFGH" },
      { text: "?" },
    ]);
    expect(splitRulesetLinks("https://brawlonline.net/r/KFQBTR?v=2 ok")[0]).toEqual({
      text: "https://brawlonline.net/r/KFQBTR?v=2",
      code: "KFQBTR",
    });
  });

  it("leaves everything else as text", () => {
    for (const text of [
      "",
      "KFQBTR",
      "https://brawlonline.net/r/AEIOUY",
      "https://brawlonline.net/r/KFQBTRR",
      "https://brawlonline.net/wii",
      "notbrawlonline.net/r/KFQBTR",
      "https://evil.example/brawlonline.net/r/KFQBTR",
      "https://evil.example/r/KFQBTR",
    ]) {
      expect(splitRulesetLinks(text), text).toEqual([{ text }]);
    }
  });
});

describe("parseRulesetRef", () => {
  it("takes a code or a whole link", () => {
    for (const typed of ["KFQBTR", " kfqbtr ", "https://brawlonline.net/r/KFQBTR", "brawlonline.net/r/kfqbtr/ "]) {
      expect(parseRulesetRef(typed), typed).toBe("KFQBTR");
    }
    for (const typed of ["", "KFQ", "AEIOUY", "https://evil.example/r/KFQBTR", "see brawlonline.net/r/KFQBTR"]) {
      expect(parseRulesetRef(typed), typed).toBeNull();
    }
  });
});
