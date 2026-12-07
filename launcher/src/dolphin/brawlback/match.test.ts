import type { ChildProcess } from "child_process";
import { EventEmitter } from "events";
import fs from "fs";
import os from "os";
import path from "path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";

import { ourSearchOf } from "./brawlback";
import { BrawlbackFiles, installItems, platformPackage } from "./install";
import { carryOverSettings, readIniValue, runMatch, setIniValues } from "./match";
import type { DolphinStatus, MatchFound } from "./protocol";
import { BRAWLBACK_PPLUS_LAUNCHER } from "./protocol";
import { until } from "./testing";

const found: MatchFound = {
  type: "match_found",
  contract_version: 1,
  match_id: "m/1",
  player_id: "p:1",
  seat: 1,
  players: [
    {
      player_id: "p:1",
      display_name: "One",
      seat: 1,
      controller_type: "gamecube",
      controller_tag: "",
      controller_profile: "",
    },
    {
      player_id: "p2",
      display_name: "Two",
      seat: 2,
      controller_type: "gamecube",
      controller_tag: "",
      controller_profile: "",
    },
  ],
  rendezvous_addr: "127.0.0.1:9",
  rendezvous_token: "t",
  expires_at: "2026-12-03T00:00:00Z",
  test_solo: false,
  game: "project-plus",
  input_delay_mode: "safe",
  frame_boundary: 1,
};

describe("Dolphin's ini files", () => {
  it("changes and adds values and keeps the rest as it was", () => {
    const before = "[Core]\r\nSIDevice0 = 6\r\nGFXBackend = Vulkan\r\n[DSP]\r\nVolume = 100\r\n";
    const after = setIniValues(before, {
      Core: { SIDevice0: "12", SIDevice1: "0" },
      Interface: { ConfirmStop: "False" },
    });
    expect(after).toBe(
      "[Core]\r\nSIDevice0 = 12\r\nGFXBackend = Vulkan\r\nSIDevice1 = 0\r\n[DSP]\r\nVolume = 100\r\n\r\n[Interface]\r\nConfirmStop = False\r\n",
    );
    expect(setIniValues("", { Core: { A: "1" } })).toBe("[Core]\nA = 1\n");
    expect(readIniValue(after, "core", "sidevice0")).toBe("12");
    expect(readIniValue(after, "DSP", "SIDevice0")).toBeNull();
    expect(readIniValue(after, "Interface", "ConfirmStop")).toBe("False");
  });
});

describe("a Brawlback match's Dolphin", () => {
  let dir: string;
  let files: BrawlbackFiles;

  beforeEach(async () => {
    dir = await fs.promises.mkdtemp(path.join(os.tmpdir(), "brawlback-match-"));
    files = new BrawlbackFiles(path.join(dir, "brawlback"), "Dolphin.exe");
    await fs.promises.mkdir(path.dirname(files.gameConfig), { recursive: true });
    await fs.promises.writeFile(
      files.gameConfig,
      JSON.stringify({
        key: "project-plus",
        game_id: "ID-Project+ Netplay Launcher",
        frame_boundary: "vi_begin_field",
        gecko_codes: "codes.ini",
        known_good_hashes: [],
      }),
    );
    await fs.promises.writeFile(path.join(path.dirname(files.gameConfig), "codes.ini"), "[Gecko]\r\n");
  });

  afterEach(async () => {
    await fs.promises.rm(dir, { recursive: true, force: true });
  });

  /** A stand-in process: the test says what it writes to the status file and when it exits. */
  function fakeDolphin() {
    const child = new EventEmitter() as ChildProcess & { killed_: boolean };
    child.killed_ = false;
    (child as unknown as { kill: () => boolean }).kill = () => {
      child.killed_ = true;
      setImmediate(() => child.emit("exit", null));
      return true;
    };
    let args: string[] = [];
    let sequence = 0;
    return {
      child,
      spawnProcess: (_program: string, given: string[]) => {
        args = given;
        return child;
      },
      args: () => args,
      ticketFile: () => args[args.indexOf("--brawlback-ticket") + 1],
      say: async (state: DolphinStatus["state"], reason = "") => {
        const ticket = JSON.parse(await fs.promises.readFile(args[args.indexOf("--brawlback-ticket") + 1], "utf8")) as {
          status_path: string;
          match_id: string;
        };
        await fs.promises.writeFile(
          ticket.status_path,
          JSON.stringify({ schemaVersion: 1, matchId: ticket.match_id, sequence: ++sequence, state, reason }),
        );
      },
    };
  }

  const video = { backend: "D3D" as const, internalResolution: 2, aspectRatio: 5, fullscreen: false };

  it("gets a one-use ticket, reports Dolphin's states, and ends closed after a started game", async () => {
    const dolphin = fakeDolphin();
    const seen: string[] = [];
    const run = await runMatch({
      files,
      match: found,
      disc: "D:\\brawl.iso",
      video,
      saveReplays: true,
      extraArgs: ["-C", "Dolphin.DSP.Volume=0"],
      onStatus: (status) => seen.push(status.state),
      spawnProcess: dolphin.spawnProcess,
    });
    expect(dolphin.args().slice(0, 4)).toEqual(["--user", files.user, "-C", "Dolphin.DSP.Volume=0"]);
    expect(dolphin.args().slice(-3, -1)).toEqual(["--batch", "--brawlback-ticket"]);
    // Characters of the server's ids that a file name can't have are replaced.
    expect(path.basename(dolphin.ticketFile())).toMatch(/^m_1-p_1-\d+-\d+\.json$/);
    const ticket = JSON.parse(await fs.promises.readFile(dolphin.ticketFile(), "utf8"));
    expect(ticket).toMatchObject({
      match_id: "m/1",
      seat: 1,
      sd_card_path: files.card,
      game_path: files.launcher,
      base_disc_path: "D:\\brawl.iso",
      wii_nand_path: files.nand,
      internal_resolution: 2,
      replay_output_path: files.replays,
    });
    expect(ticket.session_fingerprint).toBe(run.ticket.session_fingerprint);
    expect(fs.existsSync(files.nand)).toBe(true);
    expect(path.basename(files.launcher)).toBe(BRAWLBACK_PPLUS_LAUNCHER);

    await dolphin.say("connecting");
    await until(() => seen.includes("connecting"), "the first state");
    await dolphin.say("started");
    await until(() => seen.includes("started"), "started");
    const ticketFile = dolphin.ticketFile();
    dolphin.child.emit("exit", 0);
    expect(await run.done).toEqual({ result: "closed", started: true, reason: "", exitCode: 0 });
    expect(seen).toEqual(["connecting", "started"]);
    expect(fs.existsSync(ticketFile)).toBe(false);
    expect(fs.readdirSync(files.tickets)).toEqual([]);
    // A clean exit keeps no crash log.
    expect(fs.existsSync(path.join(files.user, "Logs")) ? fs.readdirSync(path.join(files.user, "Logs")) : []).toEqual(
      [],
    );
  });

  it("keeps the log of a match that crashed (bug report #490)", async () => {
    const logs = path.join(files.user, "Logs");
    await fs.promises.mkdir(logs, { recursive: true });
    await fs.promises.writeFile(path.join(logs, "dolphin.log"), "the crash\n");
    const dolphin = fakeDolphin();
    const run = await runMatch({
      files,
      match: found,
      disc: "d",
      video,
      saveReplays: false,
      spawnProcess: dolphin.spawnProcess,
    });
    await dolphin.say("started");
    dolphin.child.emit("exit", 3221225477);
    expect(await run.done).toMatchObject({ result: "closed", started: true, exitCode: 3221225477 });
    const kept = fs.readdirSync(logs).filter((name) => name.startsWith("crash-"));
    expect(kept).toHaveLength(1);
    expect(await fs.promises.readFile(path.join(logs, kept[0]), "utf8")).toBe("the crash\n");
  });

  it("ends failed with Dolphin's own reason, read even when written right before it exits", async () => {
    const dolphin = fakeDolphin();
    const run = await runMatch({
      files,
      match: found,
      disc: "d",
      video,
      saveReplays: false,
      spawnProcess: dolphin.spawnProcess,
    });
    await dolphin.say("failed", "Brawlback rendezvous failed: Timed out");
    dolphin.child.emit("exit", 1);
    expect(await run.done).toEqual({
      result: "failed",
      started: false,
      reason: "Brawlback rendezvous failed: Timed out",
      exitCode: 1,
    });
  });

  it("ends in error when Dolphin goes without a word, and stopped when the launcher ends it", async () => {
    const silent = fakeDolphin();
    const first = await runMatch({
      files,
      match: found,
      disc: "d",
      video,
      saveReplays: false,
      spawnProcess: silent.spawnProcess,
    });
    silent.child.emit("exit", 3);
    expect(await first.done).toMatchObject({ result: "error", started: false, exitCode: 3 });

    const ended = fakeDolphin();
    const second = await runMatch({
      files,
      match: found,
      disc: "d",
      video,
      saveReplays: false,
      spawnProcess: ended.spawnProcess,
    });
    await ended.say("started");
    second.stop();
    expect(await second.done).toMatchObject({ result: "stopped", started: true });
    expect(ended.child.killed_).toBe(true);
  });

  it("plays with the player's own controls and video settings", async () => {
    const ours = path.join(dir, "ours");
    await fs.promises.mkdir(path.join(ours, "Config"), { recursive: true });
    await fs.promises.writeFile(
      path.join(ours, "Config", "Dolphin.ini"),
      "[Core]\nSIDevice0 = 12\nSIDevice1 = 0\nGFXBackend = Vulkan\n[DSP]\nVolume = 35\n[Display]\nFullscreen = True\n",
    );
    await fs.promises.writeFile(path.join(ours, "Config", "GFX.ini"), "[Settings]\nInternalResolution = 3\n");
    await fs.promises.writeFile(path.join(ours, "Config", "GCPadNew.ini"), "[GCPad1]\nDevice = XInput/0/Gamepad\n");
    await fs.promises.mkdir(path.join(files.user, "Config"), { recursive: true });
    await fs.promises.writeFile(path.join(files.user, "Config", "Dolphin.ini"), "[NetPlay]\nEnableInGameChat = True\n");

    expect(await carryOverSettings(ours, files.user)).toEqual({
      backend: "Vulkan",
      internalResolution: 3,
      aspectRatio: 5,
      fullscreen: true,
    });
    const theirs = await fs.promises.readFile(path.join(files.user, "Config", "Dolphin.ini"), "utf8");
    expect(readIniValue(theirs, "Core", "SIDevice0")).toBe("12");
    expect(readIniValue(theirs, "DSP", "Volume")).toBe("35");
    expect(readIniValue(theirs, "Interface", "ConfirmStop")).toBe("False");
    expect(readIniValue(theirs, "NetPlay", "EnableInGameChat")).toBe("True");
    // Never exclusive fullscreen: their Dolphin crashes switching it (bug reports #442, #490).
    const gfx = await fs.promises.readFile(path.join(files.user, "Config", "GFX.ini"), "utf8");
    expect(readIniValue(gfx, "Settings", "BorderlessFullscreen")).toBe("True");
    expect(await fs.promises.readFile(path.join(files.user, "Config", "GCPadNew.ini"), "utf8")).toContain(
      "XInput/0/Gamepad",
    );
    // Its log is on (bug report #427), the last match's kept beside the next one's.
    const logger = await fs.promises.readFile(path.join(files.user, "Config", "Logger.ini"), "utf8");
    expect(readIniValue(logger, "Options", "WriteToFile")).toBe("True");
    expect(readIniValue(logger, "Logs", "NETPLAY")).toBe("True");
    await fs.promises.writeFile(path.join(files.user, "Logs", "dolphin.log"), "the last match\n");

    // Nothing of ours to read: Brawlback's defaults, and a backend every PC has.
    expect(await carryOverSettings(path.join(dir, "nothing"), files.user)).toMatchObject({ internalResolution: 1 });
    expect(await fs.promises.readFile(path.join(files.user, "Logs", "dolphin.prev.log"), "utf8")).toBe(
      "the last match\n",
    );
    expect(fs.existsSync(path.join(files.user, "Logs", "dolphin.log"))).toBe(false);
  });
});

describe("what of a Brawlback release is installed", () => {
  const entry = (name: string) => ({ name, method: 8, crc32: 0, compressedSize: 1, size: 1, offset: 0 });
  const zip = (names: string[]) => ({ url: "", size: 0, entries: names.map(entry) });
  const files = new BrawlbackFiles(path.join("X", "brawlback"), "Dolphin.exe");

  it("takes Dolphin and the game configs, and leaves symbols, other programs and the configs' SD cards", () => {
    const items = installItems(
      zip([
        "Brawlback Client/",
        "Brawlback Client/Brawlback Client.exe",
        "Brawlback Client/.brawlback-release.json",
        "Brawlback Client/Dolphin/Dolphin.exe",
        "Brawlback Client/Dolphin/Dolphin.pdb",
        "Brawlback Client/Dolphin/DolphinTool.exe",
        "Brawlback Client/Dolphin/Updater.exe",
        "Brawlback Client/Dolphin/brawlback-dolphin-nogui.exe",
        "Brawlback Client/Dolphin/Qt6Core.dll",
        "Brawlback Client/Dolphin/Sys/GameSettings/RSBE01.ini",
        "Brawlback Client/Dolphin/User/Launcher/Project+ Netplay Launcher.dol",
        "Brawlback Client/GameConfigs/project-plus/game.json",
        "Brawlback Client/GameConfigs/vbrawl/game.json",
        "Brawlback Client/GameConfigs/vbrawl/vBrawl_V4.raw",
        "Brawlback Client/Dolphin/../../outside.txt",
        "Elsewhere/Dolphin/Qt6Gui.dll",
      ]),
      files,
      "Dolphin.exe",
    );
    expect(items.map((item) => path.relative(files.client, item.file).split(path.sep).join("/"))).toEqual([
      "Dolphin/Dolphin.exe",
      "Dolphin/Qt6Core.dll",
      "Dolphin/Sys/GameSettings/RSBE01.ini",
      "Dolphin/User/Launcher/Project+ Netplay Launcher.dol",
      "GameConfigs/project-plus/game.json",
      "GameConfigs/vbrawl/game.json",
    ]);
  });

  it("refuses a release without a Dolphin for this computer", () => {
    expect(() => installItems(zip(["Brawlback Client/Dolphin/Dolphin.AppImage"]), files, "Dolphin.exe")).toThrow();
  });

  it("knows which platforms Brawlback has a download for", () => {
    expect(platformPackage("win32", "x64")).toEqual({
      asset: "Brawlback-Windows.zip",
      platform: "windows",
      executable: "Dolphin.exe",
    });
    expect(platformPackage("linux", "x64")?.asset).toBe("Brawlback-Linux.zip");
    expect(platformPackage("darwin", "arm64")).toBeNull();
    expect(platformPackage("linux", "arm64")).toBeNull();
  });
});

describe("our own search, as Brawlback's queue follows it", () => {
  const since = "2026-12-01T00:00:00Z";
  it("is Unranked 1v1 only, and only while the game is open", () => {
    expect(ourSearchOf({ queue: { state: "searching", mode: "unranked", since } }, true)).toBe("searching");
    expect(ourSearchOf({ queue: { state: "searching", mode: "unranked", since } }, false)).toBe("idle");
    expect(ourSearchOf({ queue: { state: "searching", mode: "ranked", since } }, true)).toBe("idle");
    expect(ourSearchOf({ queue: { state: "searching", mode: "twos", since } }, true)).toBe("idle");
    expect(
      ourSearchOf({ queue: { state: "playing", mode: "unranked", opponents: [], game: 1, wins: [0, 0] } }, true),
    ).toBe("playing");
    expect(ourSearchOf({ queue: null }, true)).toBe("idle");
    expect(ourSearchOf({}, true)).toBe("idle");
  });
});
