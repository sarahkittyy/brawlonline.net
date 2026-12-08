import { BufferReader, FatImage } from "@brawl_assets/fat32";
import { type Node, buildFat } from "@brawl_assets/testing/fat_image";
import { mkdtemp, readFile, rm, writeFile } from "fs/promises";
import os from "os";
import path from "path";
import { describe, expect, it } from "vitest";

import { combineBuildHash } from "./build_hash_text";
import { activeCardCodes, cardCodesKey, extractCardCodes, findCardCodesets, isCardCodesGame } from "./card_codes";
import { withCardCodes } from "./mods_manager";
import type { ModBuild } from "./types";

const GCT = Buffer.from("00D0C0DE00D0C0DE04000000000000FFF000000000000000", "hex");
const file = (name: string, text = "x"): Node => ({ name, data: Buffer.from(text) });

async function image(tree: Node[]): Promise<FatImage> {
  return FatImage.fromReader(new BufferReader(buildFat({ fat: 32, partitioned: true, tree })));
}

describe("findCardCodesets", () => {
  it("finds Gecko OS's layout: /codes/<ID>.gct with the card's gameconfig.txt", async () => {
    const img = await image([
      { name: "codes", children: [{ name: "rsbe01.gct", data: GCT, lowerCase: true }] },
      file("gameconfig.txt"),
      { name: "APPS", children: [{ name: "Gecko1931", children: [file("boot.elf")] }] },
    ]);
    expect(await findCardCodesets(img, "RSBE01")).toEqual([{ gct: "/codes/rsbe01.gct", config: "/gameconfig.txt" }]);
  });

  it("prefers a mod folder's netplay codes with its own gc.txt, folders in name order, then /codes", async () => {
    const img = await image([
      { name: "rex_", children: [file("RSBE01.GCT"), file("NETPLAY.GCT"), file("gc.txt")] },
      { name: "Cobalt", children: [file("RSBE01.GCT")] },
      { name: "codes", children: [file("RSBE01.GCT")] },
      { name: "private", children: [file("RSBE01.GCT")] },
      file("gameconfig.txt"),
    ]);
    expect(await findCardCodesets(img, "RSBE01")).toEqual([
      // Cobalt has no gc.txt of its own: the card's.
      { gct: "/Cobalt/RSBE01.GCT", config: "/gameconfig.txt" },
      { gct: "/rex_/NETPLAY.GCT", config: "/rex_/gc.txt" },
      { gct: "/codes/RSBE01.GCT", config: "/gameconfig.txt" },
    ]);
  });

  it("finds nothing on a card without codes, or for another game", async () => {
    const img = await image([{ name: "Project+", children: [file("BOOST.GCT")] }]);
    expect(await findCardCodesets(img, "RSBE01")).toEqual([]);
    expect(isCardCodesGame("RSBE01")).toBe(true);
    expect(isCardCodesGame("SMNE01")).toBe(false);
    expect(isCardCodesGame(null)).toBe(false);
  });
});

describe("a build's card codes", () => {
  const parts = { disc: "d".repeat(40), launcher: null, sd: true, sdCard: "c".repeat(64) };
  const build = {
    id: "1",
    name: "Universe",
    discPath: "/Brawl.iso",
    launcherPath: null,
    sdPath: "/sd.raw",
    hash: combineBuildHash(parts),
    parts,
    hashKey: "k",
  } as ModBuild;
  const codes = { gct: "/codes/rsbe01.gct", config: "/gameconfig.txt" };

  it("is in the hash only when there are some, so other builds keep theirs", () => {
    const withCodes = withCardCodes(build, codes);
    expect(withCodes.parts?.codes).toBe("/codes/rsbe01.gct|/gameconfig.txt");
    expect(withCodes.hash).not.toBe(build.hash);
    expect(withCardCodes(withCodes, null).hash).toBe(build.hash);
    expect(combineBuildHash(parts)).toBe(combineBuildHash({ ...parts, codes: null }));
  });

  it("is not used with a launcher, which brings its own", () => {
    const launcher = { ...build, launcherPath: "/rex.elf", cardCodes: codes };
    expect(activeCardCodes(launcher)).toBeNull();
    expect(cardCodesKey(launcher)).toBeNull();
    expect(withCardCodes(launcher, codes).hash).toBe(build.hash);
    expect(activeCardCodes({ ...build, cardCodes: codes })).toEqual(codes);
  });

  it("copies the codeset's files out of the card", async () => {
    const dir = await mkdtemp(path.join(os.tmpdir(), "card-codes-"));
    try {
      const card = path.join(dir, "sd.raw");
      await writeFile(
        card,
        buildFat({
          fat: 32,
          partitioned: true,
          tree: [
            { name: "codes", children: [{ name: "RSBE01.gct", data: GCT }] },
            file("gameconfig.txt", "hooktype = 7"),
          ],
        }),
      );
      const files = await extractCardCodes(card, { gct: "/codes/RSBE01.gct", config: "/gameconfig.txt" }, dir);
      expect(await readFile(files.gct)).toEqual(GCT);
      expect(await readFile(files.config!, "utf8")).toBe("hooktype = 7");
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  });
});
