import { FatImage } from "@brawl_assets/fat32";
import { Fat32Volume } from "@brawl_assets/fat32_writer";
import { makeEmptyFat32Image } from "@brawl_assets/testing/fat_image";
import fs from "fs";
import os from "os";
import path from "path";
import { afterAll, beforeAll, describe, expect, it } from "vitest";

import { bootFileGameConfig, netplayGeckoConfigOf } from "./launch";

let root: string;
beforeAll(async () => {
  root = await fs.promises.mkdtemp(path.join(os.tmpdir(), "emissary-launch-"));
});
afterAll(async () => {
  await fs.promises.rm(root, { recursive: true, force: true });
});

async function card(name: string, files: Record<string, string>): Promise<string> {
  const image = path.join(root, name);
  await makeEmptyFat32Image(image);
  const vol = await Fat32Volume.open(image, { writable: true });
  for (const [sdPath, text] of Object.entries(files)) {
    await vol.writeFile(sdPath, Buffer.from(text, "latin1"));
  }
  await vol.close();
  return image;
}

// What a USB Loader GX-based launcher keeps after its strings (vBrawl V4's Netplay Launcher.dol, in short).
const BUILT_IN =
  "RSBE??:\r\ncodeliststart = 80566528\r\ncodelistend = 80597800\r\nhooktype = 7\r\npoke(800042B8, 60000000)\r\n" +
  "pokeifequal(803E9930, 4BFECA1D, 803E9930, 60000000)";
const bootBytes = (text: string) =>
  Buffer.concat([Buffer.from([0x7f, 0x45, 0x00, 0x10]), Buffer.from(text, "latin1"), Buffer.from([0xff, 0xfa, 0xf3])]);

describe("bootFileGameConfig", () => {
  it("finds a launcher's built-in loader settings, up to the first byte that isn't text", () => {
    expect(bootFileGameConfig(bootBytes(`</html>\0\0\0${BUILT_IN}`))?.toString("latin1")).toBe(BUILT_IN + "\r\n");
    // REX's launchers name the game RSB?01.
    const rex = "RSB?01:\r\ncodeliststart = 80570000\r\ncodelistend = 80580000\r\nhooktype = 7";
    expect(bootFileGameConfig(bootBytes(rex))?.toString("latin1")).toBe(rex + "\r\n");
  });

  it("is null for a file without one", () => {
    expect(bootFileGameConfig(bootBytes("sd:/%s/%s gc.txt NETPLAY.gct codeliststart"))).toBeNull();
  });
});

describe("netplayGeckoConfigOf", () => {
  const folderConfig = "RSBE??:\r\ncodeliststart = 80566528\r\ncodelistend = 80580000\r\nhooktype = 7\r\n";

  it("takes the folder's gc.txt first, then the card's gameconfig.txt, as the launchers read them", async () => {
    const image = await card("both.raw", {
      "/Project+/NETPLAY.GCT": "codes",
      "/Project+/gc.txt": folderConfig,
      "/gameconfig.txt": "card wide",
    });
    const fat = await FatImage.open(image);
    try {
      expect((await netplayGeckoConfigOf(fat, "Project+")).toString("latin1")).toBe(folderConfig);
      expect((await netplayGeckoConfigOf(fat, "vBrawl")).toString("latin1")).toBe("card wide");
    } finally {
      await fat.close();
    }
  });

  it("takes the boot file's built-in settings when the card has none (vBrawl V4)", async () => {
    const image = await card("vbrawl.raw", { "/vBrawl/NETPLAY.GCT": "codes" });
    const boot = path.join(root, "vBrawl Netplay Launcher.dol");
    await fs.promises.writeFile(boot, bootBytes(BUILT_IN));
    const fat = await FatImage.open(image);
    try {
      expect((await netplayGeckoConfigOf(fat, "vBrawl", boot)).toString("latin1")).toBe(BUILT_IN + "\r\n");
      await expect(netplayGeckoConfigOf(fat, "vBrawl")).rejects.toThrow(/no \/vBrawl\/gc\.txt or \/gameconfig\.txt/);
      const plain = path.join(root, "plain.dol");
      await fs.promises.writeFile(plain, bootBytes("nothing here"));
      await expect(netplayGeckoConfigOf(fat, "vBrawl", plain)).rejects.toThrow(/plain\.dol names no code list/);
    } finally {
      await fat.close();
    }
  });
});
