import { describe, expect, it } from "vitest";

import { newGameShown, switchCardHtml } from "./switch_card";

describe("the game switch card across a restart", () => {
  it("names the game, escaped", () => {
    const html = switchCardHtml(`Cobalt X <1.34> & "co"`);
    expect(html).toContain("Cobalt X &#60;1.34&#62; &#38; &#34;co&#34;");
    expect(html).not.toContain("<1.34>");
    expect(html).toContain("background: #000");
  });

  it("draws in the game's OSD font when it is known, else a monospace one", () => {
    const font = Buffer.from("not really a font");
    expect(switchCardHtml("REX", font)).toContain(`url(data:font/ttf;base64,${font.toString("base64")})`);
    expect(switchCardHtml("REX")).not.toContain("@font-face");
    expect(switchCardHtml("REX")).toContain("monospace");
  });

  it("goes once the new game is on its character select, searching or playing", () => {
    for (const screen of ["online-css", "searching", "match"]) {
      expect(newGameShown({ pid: 200, screen }, 100)).toBe(true);
    }
  });

  it("stays while the new game boots or the old one still writes its status", () => {
    expect(newGameShown(null, 100)).toBe(false);
    expect(newGameShown({ pid: 200, screen: "other" }, 100)).toBe(false);
    expect(newGameShown({ pid: 200, screen: "menus" }, 100)).toBe(false);
    expect(newGameShown({ pid: 100, screen: "online-css" }, 100)).toBe(false);
    expect(newGameShown({ pid: null, screen: "online-css" }, 100)).toBe(false);
  });
});
