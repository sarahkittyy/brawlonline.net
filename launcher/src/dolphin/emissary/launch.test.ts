import { FatImage } from "@brawl_assets/fat32";
import { Fat32Volume } from "@brawl_assets/fat32_writer";
import { makeEmptyFat32Image } from "@brawl_assets/testing/fat_image";
import fs from "fs";
import os from "os";
import path from "path";
import { afterAll, beforeAll, describe, expect, it } from "vitest";

import {
  bootFileGameConfig,
  configInterpolates,
  emissaryConfig,
  getTomlValue,
  netplayGeckoConfigOf,
  OFFLINE_CODESET,
  prepareEmissaryLaunch,
  readNetplayCodeset,
  seedPlaybackUserData,
} from "./launch";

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

describe("readNetplayCodeset", () => {
  it("reads the codeset from the first folder up that has it (Combo Mode's are one above its files)", async () => {
    const image = await card("combo.raw", {
      "/ComboMode+/NETPLAY.GCT": "combo codes",
      "/ComboMode+/rsbe/pf/x.pac": "file",
      "/Project+/NETPLAY.GCT": "p+ codes",
      "/Project+/RSBE01.GCT": "p+ offline",
    });
    const fat = await FatImage.open(image);
    try {
      expect((await readNetplayCodeset(fat, "ComboMode+/rsbe")).toString("latin1")).toBe("combo codes");
      expect((await readNetplayCodeset(fat, "Project+")).toString("latin1")).toBe("p+ codes");
      expect((await readNetplayCodeset(fat, "Project+", OFFLINE_CODESET)).toString("latin1")).toBe("p+ offline");
      await expect(readNetplayCodeset(fat, "ComboMode+/rsbe", OFFLINE_CODESET)).rejects.toThrow();
    } finally {
      await fat.close();
    }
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

describe("configInterpolates", () => {
  const config = (...video: string[]) =>
    ["[paths]", 'dvd_root = "D:/brawl"', "", "[video]", ...video, "", "[audio]", "muted = false", ""].join("\n");

  it("reads a TOML value, a basic string unquoted, a comment left out", () => {
    const text = config("frame_interpolation_fps = 120 # 0, 120, 180", 'frame_interpolation_mode = "interpolate"');
    expect(getTomlValue(text, "video", "frame_interpolation_fps")).toBe("120");
    expect(getTomlValue(text, "video", "frame_interpolation_mode")).toBe("interpolate");
    expect(getTomlValue(text, "paths", "dvd_root")).toBe("D:/brawl");
    expect(getTomlValue(text, "audio", "frame_interpolation_fps")).toBeNull();
  });

  it("is on only above 60 FPS with Interpolate", () => {
    const interpolate = 'frame_interpolation_mode = "interpolate"';
    expect(configInterpolates(config("frame_interpolation_fps = 120", interpolate))).toBe(true);
    expect(configInterpolates(config("frame_interpolation_fps = 240", 'frame_interpolation_mode = "predict"'))).toBe(
      false,
    );
    // Predict when the mode is left out.
    expect(configInterpolates(config("frame_interpolation_fps = 180"))).toBe(false);
    expect(configInterpolates(config("frame_interpolation_fps = 0", interpolate))).toBe(false);
    expect(configInterpolates(config(interpolate))).toBe(false);
    expect(configInterpolates("")).toBe(false);
  });
});

describe("prepareEmissaryLaunch", () => {
  const gcTxt = "RSBE??:\r\ncodeliststart = 80566528\r\ncodelistend = 80580000\r\nhooktype = 7\r\n";

  async function start(name: string, extra: Partial<Parameters<typeof prepareEmissaryLaunch>[0]> = {}) {
    const dir = path.join(root, name);
    const save = path.join(dir, "NetplaySave");
    await fs.promises.mkdir(path.join(save, "title"), { recursive: true });
    const nand = path.join(dir, "Wii");
    await fs.promises.mkdir(nand, { recursive: true });
    const sdCardImage = await card(`${name}.raw`, {
      "/Project+/NETPLAY.GCT": "netplay codes",
      "/Project+/RSBE01.GCT": "offline codes",
      "/Project+/gc.txt": gcTxt,
    });
    const userData = path.join(dir, "UserData");
    const env = await prepareEmissaryLaunch({
      userData,
      gameFolder: path.join(dir, "game"),
      sdCardImage,
      netplaySave: save,
      netplayNand: nand,
      onlineUserFolder: path.join(dir, "User"),
      ...extra,
    });
    const codes = await fs.promises.readFile(path.join(userData, "Codes", "RSBE01.gct"), "latin1");
    return { env, codes };
  }

  it("plays Play's card read-only on the Netplay Launcher's codes, its picture at the frame's end", async () => {
    const { env, codes } = await start("play");
    expect(codes).toBe("netplay codes");
    expect(env.BRAWL_SD_VOLATILE_WRITES).toBe("1");
    expect(env.BRAWL_EARLY_PRESENT).toBeUndefined();
  });

  it("plays Project Punch on the Offline Launcher's codes, writing its card, its picture at the XFB copy (#614)", async () => {
    const { env, codes } = await start("punch", { codeset: OFFLINE_CODESET, cardWrites: true, presentAtCopy: true });
    expect(codes).toBe("offline codes");
    expect(env.BRAWL_SD_VOLATILE_WRITES).toBeUndefined();
    expect(env.BRAWL_EARLY_PRESENT).toBe("0");
  });
});

// Emissary's Graphics menu owns this choice; Play preserves it, replays and spectating inherit it.
describe("Emissary outline settings", () => {
  it.each([0, 1, 2])("keeps outline choice %i when preparing Play", (mode) => {
    const existing = `[video]\noutlines = ${mode} # chosen in Emissary\nresolution_multiplier = 3\n`;
    const prepared = emissaryConfig(existing, "D:/Brawl");
    expect(getTomlValue(prepared, "video", "outlines")).toBe(String(mode));
    expect(getTomlValue(prepared, "video", "resolution_multiplier")).toBe("3");
  });

  it("leaves outlines unset until the player enables them", () => {
    expect(getTomlValue(emissaryConfig("", "D:/Brawl"), "video", "outlines")).toBeNull();
  });

  it("refreshes playback's outlines from Play without changing Play's choice", async () => {
    const play = path.join(root, "outlines-play");
    const playback = path.join(root, "outlines-playback");
    await fs.promises.mkdir(play, { recursive: true });
    for (const mode of [2, 0, 1]) {
      const config = `[video]\noutlines = ${mode}\n`;
      await fs.promises.writeFile(path.join(play, "Config.toml"), config);
      await seedPlaybackUserData(play, playback);
      const copied = await fs.promises.readFile(path.join(playback, "Config.toml"), "utf8");
      expect(getTomlValue(emissaryConfig(copied, "D:/Brawl"), "video", "outlines")).toBe(String(mode));
      await fs.promises.writeFile(path.join(playback, "Config.toml"), "[video]\noutlines = 99\n");
      expect(await fs.promises.readFile(path.join(play, "Config.toml"), "utf8")).toBe(config);
    }
  });
});
