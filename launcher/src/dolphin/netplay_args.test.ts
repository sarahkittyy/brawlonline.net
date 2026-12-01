import { INACTIVE_TEST_MODE, readTestMode } from "@common/test_mode";
import path from "path";
import { describe, expect, it } from "vitest";

import {
  buildNetplayDolphinArgs,
  buildPlaybackDolphinArgs,
  buildRenderDolphinArgs,
  LOGGING_CONFIG_ARGS,
  WII_SETTINGS_CONFIG_ARGS,
} from "./netplay_args";

const sd = path.resolve("/data/netplay/pponline-sd/sd.raw");
const dol = path.resolve("/data/netplay/User/Launcher/Project+ Netplay Launcher.dol");
const userArgs = ["-u", path.resolve("/data/netplay/User")];

describe("buildNetplayDolphinArgs", () => {
  it("points Dolphin at the patched SD card for this run only, then boots the launcher DOL", () => {
    expect(buildNetplayDolphinArgs({ userArgs, sdCardImage: sd, bootFile: dol, testMode: INACTIVE_TEST_MODE })).toEqual(
      [
        ...userArgs,
        ...LOGGING_CONFIG_ARGS,
        ...WII_SETTINGS_CONFIG_ARGS,
        "-C",
        `Dolphin.General.WiiSDCardPath=${sd}`,
        "-C",
        "Dolphin.Core.WiiSDCard=True",
        "-C",
        "Dolphin.Core.WiiSDCardEnableFolderSync=False",
        "-e",
        dol,
      ],
    );
  });

  it("leaves the SD card and boot target out when there are none", () => {
    expect(
      buildNetplayDolphinArgs({ userArgs, sdCardImage: null, bootFile: null, testMode: INACTIVE_TEST_MODE }),
    ).toEqual([...userArgs, ...LOGGING_CONFIG_ARGS, ...WII_SETTINGS_CONFIG_ARGS]);
  });

  it("pins the Wii's aspect ratio to 16:9, the setting every player's camera must share", () => {
    const args = buildNetplayDolphinArgs({ userArgs, sdCardImage: null, bootFile: null, testMode: INACTIVE_TEST_MODE });
    expect(args[args.indexOf("SYSCONF.IPL.AR=True") - 1]).toBe("-C");
  });

  it("turns on Dolphin's log file for the online code", () => {
    const args = buildNetplayDolphinArgs({ userArgs, sdCardImage: null, bootFile: null, testMode: INACTIVE_TEST_MODE });
    for (const setting of [
      "Logger.Options.WriteToFile=True",
      "Logger.Logs.Brawlback=True",
      "Logger.Logs.MASTER=True",
    ]) {
      expect(args[args.indexOf(setting) - 1]).toBe("-C");
    }
  });

  it("makes the SD path absolute and refuses paths Dolphin would cut at '='", () => {
    const args = buildNetplayDolphinArgs({
      userArgs,
      sdCardImage: "rel/sd.raw",
      bootFile: null,
      testMode: INACTIVE_TEST_MODE,
    });
    expect(args).toContain(`Dolphin.General.WiiSDCardPath=${path.resolve("rel/sd.raw")}`);
    expect(() =>
      buildNetplayDolphinArgs({ userArgs, sdCardImage: "/a=b/sd.raw", bootFile: null, testMode: INACTIVE_TEST_MODE }),
    ).toThrow(/=/);
  });

  it("appends the harness port and extra arguments only in test mode", () => {
    const env = { PPO_HARNESS_PORT: "50123", PPO_DOLPHIN_EXTRA_ARGS: '["-v","D3D11","-C","Dolphin.DSP.Muted=True"]' };
    const tail = ["--harness-port", "50123", "-v", "D3D11", "-C", "Dolphin.DSP.Muted=True"];

    const dev = buildNetplayDolphinArgs({
      userArgs,
      sdCardImage: sd,
      bootFile: dol,
      testMode: readTestMode(env, false),
    });
    expect(dev.slice(-tail.length)).toEqual(tail);
    expect(dev.indexOf("-e")).toBeLessThan(dev.indexOf("--harness-port"));

    const packaged = buildNetplayDolphinArgs({
      userArgs,
      sdCardImage: sd,
      bootFile: dol,
      testMode: readTestMode(env, true),
    });
    expect(packaged).not.toContain("--harness-port");
    expect(packaged).not.toContain("D3D11");
    expect(packaged.slice(-2)).toEqual(["-e", dol]);

    const optedIn = buildNetplayDolphinArgs({
      userArgs,
      sdCardImage: sd,
      bootFile: dol,
      testMode: readTestMode({ ...env, PPO_TEST_MODE: "1" }, true),
    });
    expect(optedIn.slice(-tail.length)).toEqual(tail);
  });
});

describe("buildPlaybackDolphinArgs", () => {
  const playbackUserArgs = ["-u", path.resolve("/data/playback/User")];
  const input = { userArgs: playbackUserArgs, sdCardImage: sd, bootFile: dol, testMode: INACTIVE_TEST_MODE };

  it("never writes the shared SD card or records the replay again", () => {
    const args = buildPlaybackDolphinArgs(input);
    expect(args.slice(0, 2)).toEqual(playbackUserArgs);
    expect(args.slice(-4)).toEqual([
      "-C",
      "Dolphin.Core.WiiSDCardAllowWrites=False",
      "-C",
      "Dolphin.Online.SaveReplays=False",
    ]);
    expect(args.some((a) => a.includes("LoadPath") || a.includes("HiresTextures"))).toBe(false);
  });

  it("reads the netplay User folder's textures with custom textures on, as Play does", () => {
    const load = path.resolve("/data/netplay/User/Load");
    const args = buildPlaybackDolphinArgs({ ...input, textures: { loadPath: load } });
    expect(args.slice(-4)).toEqual([
      "-C",
      `Dolphin.General.LoadPath=${load}`,
      "-C",
      "Graphics.Settings.HiresTextures=True",
    ]);
  });

  it("doesn't prefetch the textures when Play doesn't", () => {
    const load = path.resolve("/data/netplay/User/Load");
    const args = buildPlaybackDolphinArgs({ ...input, textures: { loadPath: load, prefetch: false } });
    expect(args.slice(-6)).toEqual([
      "-C",
      `Dolphin.General.LoadPath=${load}`,
      "-C",
      "Graphics.Settings.HiresTextures=True",
      "-C",
      "Graphics.Settings.CacheHiresTextures=False",
    ]);
  });

  it("leaves the textures out, not the replay, for a Load path with '='", () => {
    const args = buildPlaybackDolphinArgs({ ...input, textures: { loadPath: path.resolve("/a=b/User/Load") } });
    expect(args.some((a) => a.includes("LoadPath") || a.includes("HiresTextures"))).toBe(false);
    expect(args).toContain("-e");
  });
});

describe("buildRenderDolphinArgs", () => {
  it("compiles every shader before its draw, so a video never has draws left out", () => {
    const args = buildRenderDolphinArgs({ music: true, resolution: 720 });
    expect(args).toContain("Graphics.Settings.ShaderCompilationMode=0");
    expect(args).toContain("Graphics.Settings.InternalResolution=2");
  });

  it("never renders in potato mode, so a video shows the whole stage", () => {
    expect(buildRenderDolphinArgs({ music: true, resolution: 720 })).toContain("Dolphin.Online.PotatoMode=False");
  });

  it("renders with the screen shake, so a video shows the game as it was played", () => {
    expect(buildRenderDolphinArgs({ music: true, resolution: 720 })).toContain(
      "Dolphin.Online.DisableScreenShake=False",
    );
  });
});
