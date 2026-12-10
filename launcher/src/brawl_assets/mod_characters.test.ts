import { describe, expect, it } from "vitest";

import { buildBrres, buildTex0 } from "./formats/brres";
import { GxFormat } from "./formats/gx";
import { extractModCharacterIcons } from "./mod_characters";
import { decodePng } from "./png";
import type { GameFileSource } from "./sources";

function buildCosmetic(cosId: number, name: string): Buffer {
  const buf = Buffer.alloc(0x40);
  buf.write("COSC", 0, "latin1");
  buf.writeUInt32BE(0x40, 4);
  buf.writeUInt32BE(2, 8);
  buf[0x10] = cosId;
  buf.write(name.slice(0, 20), 0x20, "latin1");
  return buf;
}

function buildCssSlot(opts: { flags: number; charSlot: number; cosSlot: number; firstCostume?: number }): Buffer {
  const buf = Buffer.alloc(0x40);
  buf.write("CSSC", 0, "latin1");
  buf.writeUInt32BE(0x40, 4);
  buf.writeUInt32BE(2, 8);
  buf.writeUInt32BE(opts.flags, 0x0c);
  buf[0x10] = opts.charSlot;
  buf[0x11] = 0xff;
  buf[0x13] = opts.cosSlot;
  if (opts.firstCostume !== undefined) {
    buf[0x20] = 0x02;
    buf[0x21] = opts.firstCostume;
    buf[0x22] = 0x0c;
  } else {
    buf[0x20] = 0x0c;
  }
  return buf;
}

function buildPortrait(name: string, fill: number, w = 24, h = 24): Buffer {
  const tex0 = buildTex0(GxFormat.I8, w, h, new Uint8Array(w * h).fill(fill));
  return buildBrres([{ name, tex0 }]);
}

function sdWith(files: Record<string, Buffer>): GameFileSource {
  return {
    kind: "sd",
    label: "fake-mod-sd",
    read: async (p) => files[p] ?? null,
    list: async (relDir) => {
      const prefix = relDir.replace(/^\/+|\/+$/g, "") + "/";
      const seen = new Map<string, boolean>();
      for (const key of Object.keys(files)) {
        if (!key.startsWith(prefix)) {
          continue;
        }
        const rest = key.slice(prefix.length);
        const slash = rest.indexOf("/");
        if (slash < 0) {
          seen.set(rest, false);
        } else {
          seen.set(rest.slice(0, slash), true);
        }
      }
      return [...seen.entries()].map(([name, isDirectory]) => ({ name, isDirectory }));
    },
    close: async () => undefined,
  };
}

describe("BrawlEx mod character icon extraction", () => {
  it("maps BrawlEx CSSSlotConfig and CosmeticConfig entries to Battle Portraits", async () => {
    const files: Record<string, Buffer> = {
      // Vanilla Mario (0x00 -> cosId 0 -> InfFace0001.brres).
      "info/portrite/InfFace0001.brres": buildPortrait("InfFace.0001", 0x11),
      // Vanilla Wario (0x17 -> cosId 37) with non-zero first costume 6 (InfFace1857.brres).
      "BrawlEx/CSSSlotConfig/CSSSlot15.dat": buildCssSlot({ flags: 0, charSlot: 0x17, cosSlot: 0x14, firstCostume: 6 }),
      "info/portrite/InfFace1857.brres": buildPortrait("InfFace.1857", 0x22),
      // REX Mewtwo (0x33): CSSSlot2E overrides charSlot=0x33 -> cosSlot=0x2D (cosId=38 -> InfFace1901.brres).
      "BrawlEx/CSSSlotConfig/CSSSlot2E.dat": buildCssSlot({ flags: 3, charSlot: 0x33, cosSlot: 0x2d }),
      "BrawlEx/CosmeticConfig/Cosmetic2D.dat": buildCosmetic(38, "Mewtwo"),
      "info/portrite/InfFace1901.brres": buildPortrait("InfFace.1901", 0x33),
      // Mod-only <0x40 fighter (Ridley: kind=0x38 via CSSSlot32 flags=3 -> Cosmetic32 cosId=122 -> InfFace6101.brres).
      "BrawlEx/CSSSlotConfig/CSSSlot32.dat": buildCssSlot({ flags: 3, charSlot: 0x38, cosSlot: 0x32 }),
      "BrawlEx/CosmeticConfig/Cosmetic32.dat": buildCosmetic(122, "Ridley"),
      "info/portrite/InfFace6101.brres": buildPortrait("InfFace.6101", 0x44),
      // Mod-only >=0x40 fighter (Cloud / Excitebike: flags=0 ignores stale template charSlot/cosSlot bytes!).
      "BrawlEx/CSSSlotConfig/CSSSlot4F.dat": buildCssSlot({ flags: 0, charSlot: 0x25, cosSlot: 0x25 }),
      "BrawlEx/CosmeticConfig/Cosmetic4F.dat": buildCosmetic(121, "Cloud"),
      "info/portrite/InfFace6051.brres": buildPortrait("InfFace.6051", 0x55),
      // High cosId (>=200 -> 5-digit InfFace filename) with no CSSSlot file at all (direct Cosmetic >=0x3F).
      "BrawlEx/CosmeticConfig/Cosmetic9A.dat": buildCosmetic(210, "Excitebike"),
      "info/portrite/InfFace10501.brres": buildPortrait("InfFace.10501", 0x66),
      // SetCosmeticSlot-only (flags=2) on >=0x3F slot: keeps kind=0x60 while redirecting cosmeticSlot to 0x61.
      "BrawlEx/CSSSlotConfig/CSSSlot60.dat": buildCssSlot({ flags: 2, charSlot: 0x00, cosSlot: 0x61 }),
      "BrawlEx/CosmeticConfig/Cosmetic61.dat": buildCosmetic(180, "Redirected"),
      "info/portrite/InfFace9001.brres": buildPortrait("InfFace.9001", 0x88),
    };

    const written: Record<string, Buffer> = {};
    const { characters } = await extractModCharacterIcons(
      sdWith(files),
      async (rel, data) => {
        written[rel] = data;
      },
      "games/rex-0.5/characters",
    );

    expect(characters[String(0x00)]).toEqual({ file: "games/rex-0.5/characters/0.png" });
    expect(characters[String(0x17)]).toEqual({ file: "games/rex-0.5/characters/23.png" });
    expect(characters[String(0x33)]).toEqual({ file: "games/rex-0.5/characters/51.png", name: "Mewtwo" });
    expect(characters[String(0x38)]).toEqual({ file: "games/rex-0.5/characters/56.png", name: "Ridley" });
    expect(characters[String(0x4f)]).toEqual({ file: "games/rex-0.5/characters/79.png", name: "Cloud" });
    expect(characters[String(0x60)]).toEqual({ file: "games/rex-0.5/characters/96.png", name: "Redirected" });
    expect(characters[String(0x9a)]).toEqual({ file: "games/rex-0.5/characters/154.png", name: "Excitebike" });

    expect(decodePng(written["games/rex-0.5/characters/0.png"]).rgba[0]).toBe(0x11);
    expect(decodePng(written["games/rex-0.5/characters/23.png"]).rgba[0]).toBe(0x22);
    expect(decodePng(written["games/rex-0.5/characters/51.png"]).rgba[0]).toBe(0x33);
    expect(decodePng(written["games/rex-0.5/characters/56.png"]).rgba[0]).toBe(0x44);
    expect(decodePng(written["games/rex-0.5/characters/79.png"]).rgba[0]).toBe(0x55);
    expect(decodePng(written["games/rex-0.5/characters/96.png"]).rgba[0]).toBe(0x88);
    expect(decodePng(written["games/rex-0.5/characters/154.png"]).rgba[0]).toBe(0x66);
  });

  it("falls back to StockFaceTex.brres when a fighter has no Battle Portrait", async () => {
    const tex0 = buildTex0(GxFormat.I8, 32, 32, new Uint8Array(32 * 32).fill(0x77));
    const files: Record<string, Buffer> = {
      "BrawlEx/CosmeticConfig/Cosmetic40.dat": buildCosmetic(127, "Dark Samus"),
      "menu/common/StockFaceTex.brres": buildBrres([{ name: "InfStc.6351", tex0 }]),
    };

    const written: Record<string, Buffer> = {};
    const { characters } = await extractModCharacterIcons(sdWith(files), async (rel, data) => {
      written[rel] = data;
    });

    expect(characters[String(0x40)]).toEqual({ file: "characters/64.png", name: "Dark Samus" });
    expect(decodePng(written["characters/64.png"]).rgba[0]).toBe(0x77);
  });

  it("returns empty for non-BrawlEx cards or missing SD", async () => {
    expect(await extractModCharacterIcons(null, async () => undefined)).toEqual({ characters: {}, missing: [] });
    expect(
      await extractModCharacterIcons(
        sdWith({ "info/portrite/InfFace0001.brres": buildPortrait("InfFace.0001", 0x11) }),
        async () => undefined,
      ),
    ).toEqual({ characters: {}, missing: [] });
  });
});
