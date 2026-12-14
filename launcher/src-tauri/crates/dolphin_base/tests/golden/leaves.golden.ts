/* eslint-disable */
// The leaf files of src/dolphin that hand something to the game or to Dolphin: the hand-off files'
// text, the codes they take, Dolphin's command lines and the messages shown for a Dolphin that
// cannot be used.
import { emit, pick, rng } from "./_support";
import fs from "fs";
import os from "os";
import path from "path";

import { isBrawlOnlineDolphinVersion, isOlderReleaseDolphin, notBrawlOnlineDolphinMessage, olderReleaseDolphinMessage } from "../../../../../src/dolphin/brawl_online_build";
import { isAbnormalExit } from "../../../../../src/dolphin/crash_log";
import { correctRoomCode, isQueueTarget, queueOf } from "../../../../../src/dolphin/hand_off_target";
import { INPUT_DELAY_REQUEST_FILE, writeInputDelayRequest } from "../../../../../src/dolphin/input_delay_handoff";
import { onlineDelayOf } from "../../../../../src/dolphin/last_online_delay";
import { buildNetplayDolphinArgs, buildPlaybackDolphinArgs, buildRenderDolphinArgs, renderInternalResolution } from "../../../../../src/dolphin/netplay_args";
import { closeIfIdle, QUIT_IF_IDLE_FILE } from "../../../../../src/dolphin/quit_if_idle";
import { repeatsStart } from "../../../../../src/dolphin/repeat_play";
import {
  isConnectCode,
  isHandOffCode,
  isRoomCode,
  isRulesetCode,
  readGameStatus,
  requestPath,
  statusPath,
  writeRoomRequest,
} from "../../../../../src/dolphin/room_handoff";
import { spawnRefusedError } from "../../../../../src/dolphin/spawn_refused";

const random = rng(21);
const ID = /[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}/g;
const message = (err: unknown) => (err instanceof Error ? err.message : String(err));

const codes = [
  "KFQB", "kfqb", "KFQ", "KAQB", "KYQB", "KFQBB", "", "SKON", "SK0N", "SKQN", "SKO", "SOAN", "MODROOM1", "OOOO", "0000", "O0O0", "BCDFGH", "BCDFG",
  "KFQBTR", "AEIOUY", "SARA#1", "AB#9999", "ABCD#123", "sara#1", "A#1", "ABCDE#1", "ABCD#1234", "AB#0", "AB#", "AB1", "AB#12a", "AB#01", "AB#10",
  "ABCD#1000", "ÀB#1", "AB#１", "KFQB\n", " KFQB", "create", "Create", "unranked", "ranked", "twos", "unranked-paired", "ranked-paired",
  "twos-paired", "Ranked", "KF\u00d1B", "QQQQ", "ZZZZZZ", "BCDF#1",
];
const letters = "BCDFGHJKLMNPQRSTVWXZO0AEY#19";
for (let i = 0; i < 60; i++) {
  let code = "";
  const length = 2 + Math.floor(random() * 6);
  for (let c = 0; c < length; c++) {
    code += letters[Math.floor(random() * letters.length)];
  }
  codes.push(code);
}

async function main() {
  const dir = await fs.promises.mkdtemp(path.join(os.tmpdir(), "leaves-golden-"));

  // join-room.json
  const times = ["2026-10-10T12:00:00Z", "2026-12-08T23:59:59.999Z", "1999-12-31T00:00:00.001Z"];
  const roomRequests: unknown[] = [];
  for (const code of codes) {
    for (const ruleset of [undefined, "KFQBTR", "kfqbtr", "KFQB", ""]) {
      for (const isPrivate of [undefined, true, false]) {
        const at = pick(random, times);
        const entry: Record<string, unknown> = { code, ruleset: ruleset ?? null, isPrivate: isPrivate ?? null, at: Date.parse(at) };
        await fs.promises.rm(requestPath(dir), { force: true });
        try {
          const req = await writeRoomRequest(dir, code, new Date(at), ruleset, isPrivate);
          entry.text = (await fs.promises.readFile(requestPath(dir), "utf8")).replace(ID, "ID");
          entry.returned = { ...req, id: "ID" };
        } catch (err) {
          entry.error = message(err);
        }
        entry.left = (await fs.promises.readdir(dir)).sort();
        roomRequests.push(entry);
      }
    }
  }
  await fs.promises.rm(requestPath(dir), { force: true });

  // game-status.json
  const now = Date.parse("2026-11-01T10:00:00.000Z");
  const statusTexts = [
    "",
    "{not json",
    "null",
    "[]",
    "3",
    '"idle"',
    "{}",
    '{"state":"idle"}',
    '{"state":"busy"}',
    '{"state":"Idle","updatedAt":"2026-11-01T10:00:00.000Z"}',
    '{"state":"idle","updatedAt":"2026-11-01T10:00:00.000Z"}',
    '{"state":"idle","updatedAt":"2026-11-01T09:59:45.000Z"}',
    '{"state":"idle","updatedAt":"2026-11-01T09:59:44.999Z"}',
    '{"state":"busy","updatedAt":"2026-11-01T10:00:30.000Z"}',
    '{"state":"busy","updatedAt":"2026-11-01T12:00:00+02:00","screen":"match","room":"KFQB","pid":1234}',
    '{"state":"busy","updatedAt":"not a date"}',
    '{"state":"busy","updatedAt":1793527200000}',
    '{"state":"busy","updatedAt":null}',
    '{"version":1,"state":"idle","screen":"menus","updatedAt":"2026-11-01T10:00:00Z","lastRequest":{"id":"a","result":"accepted"},"inputDelay":{"setting":0,"current":2}}',
    '\uFEFF{"state":"idle","updatedAt":"2026-11-01T10:00:00.000Z"}',
    ' {"state":"idle","updatedAt":"2026-11-01T10:00:00.000Z"}\n',
  ];
  const statusReads: unknown[] = [];
  for (const text of statusTexts) {
    await fs.promises.writeFile(statusPath(dir), text);
    const read = await readGameStatus(dir, now);
    statusReads.push({ text, now, kind: read.kind, status: read.kind === "missing" ? null : read.status });
  }
  await fs.promises.rm(statusPath(dir), { force: true });

  // input-delay.json
  const delays = [undefined, -4, -3, -2, -1, 0, 1, 4, 9, 10, 2.5, NaN, Infinity, -0];
  const inputDelays: unknown[] = [];
  for (const inputDelay of delays) {
    for (const offlineDelay of delays) {
      const entry: Record<string, unknown> = { inputDelay: inputDelay ?? null, offlineDelay: offlineDelay ?? null, hasInput: inputDelay !== undefined, hasOffline: offlineDelay !== undefined };
      const file = path.join(dir, INPUT_DELAY_REQUEST_FILE);
      await fs.promises.rm(file, { force: true });
      try {
        const change: { inputDelay?: number; offlineDelay?: number } = {};
        if (inputDelay !== undefined) {
          change.inputDelay = inputDelay;
        }
        if (offlineDelay !== undefined) {
          change.offlineDelay = offlineDelay;
        }
        await writeInputDelayRequest(dir, change, new Date("2026-10-20T12:00:00.000Z"));
        entry.text = (await fs.promises.readFile(file, "utf8")).replace(ID, "ID");
      } catch (err) {
        entry.error = message(err);
      }
      inputDelays.push(entry);
    }
  }
  await fs.promises.rm(path.join(dir, INPUT_DELAY_REQUEST_FILE), { force: true });

  // quit-if-idle.json: what the open Dolphin reads.
  const quitRequests: unknown[] = [];
  for (const force of [undefined, false, true]) {
    let text: string | null = null;
    let clock = 1793527200000;
    const logs: string[] = [];
    const closed = await closeIfIdle(dir, () => true, {
      force,
      answerTimeoutMs: 300,
      now: () => clock,
      log: (line) => logs.push(line),
      sleep: async (ms) => {
        clock += ms;
        text ??= await fs.promises.readFile(path.join(dir, QUIT_IF_IDLE_FILE), "utf8").catch(() => null);
      },
    });
    quitRequests.push({ force: force ?? null, text: (text as string | null)?.replace(ID, "ID") ?? null, closed, logs, left: await fs.promises.readdir(dir) });
  }
  await fs.promises.rm(dir, { recursive: true, force: true });

  // Dolphin's version.
  const versions = [
    undefined, null, "", "0.1.77", "0.2.36", "0.2.46", "0.2.47", "0.10.0", "1.0.0", "Project+ Dolphin f61c06a1", "Project+ Dolphin v0.2.9", "v0.2.9", "3.2.0",
    "3.4.2", "Dolphin 2512", "Dolphin 5.0-21088", "no version printed", "0.2", "0.2.46-staging.abc", "0.2.46.1", " 0.2.36 ", "Brawl Online 0.2.36", "00.02.036",
    "0.2.36\n", "version 0.2.36 (abc)", "0.2.x", "2512", "5.0-21088", "Faster Project Plus 2.4.2", "Project+ Dolphin", "0.0.1", "99999999999999999999.1.1",
  ];
  const launcherVersions = ["0.2.46", "0.2.46-staging.abc", "0.2.0", "0.10.3", "1.0.0", "0.0.0", "", "dev"];
  const builds = versions.map((version) => ({
    version: version ?? null,
    undefined: version === undefined,
    ours: isBrawlOnlineDolphinVersion(version),
    notOursMessage: notBrawlOnlineDolphinMessage("C:\\Games\\Dolphin\\Dolphin.exe", version ?? ""),
    older: launcherVersions.map((launcher) => ({
      launcher,
      is: isOlderReleaseDolphin(version, launcher),
      message: olderReleaseDolphinMessage("/opt/dolphin/dolphin-emu", version ?? "", launcher),
    })),
  }));

  // Refused starts.
  const spawns: unknown[] = [];
  for (const code of ["EPERM", "UNKNOWN", "EACCES", "ENOENT", "EBUSY", null]) {
    for (const exe of ["C:\\Users\\p\\AppData\\Roaming\\Brawl Online\\netplay\\Dolphin.exe", "/opt/dolphin/dolphin-emu", "Dolphin.exe", ""]) {
      for (const platform of ["win32", "darwin", "linux"] as const) {
        const detail = code === null ? "text" : code === "ENOENT" ? `spawn ${exe} ENOENT` : `spawn ${code}`;
        const err = code === null ? "text" : Object.assign(new Error(detail), { code, syscall: "spawn" });
        spawns.push({ code, detail, exe, platform, message: spawnRefusedError(err, exe, platform)?.message ?? null });
      }
    }
  }

  // Command lines.
  const sdCards = [null, "", "C:\\data\\netplay\\pponline-sd\\sd.raw", "rel\\sd.raw", "rel/sd.raw", "C:\\a=b\\sd.raw", "C:\\Users\\Jos\u00e9\\sd card.raw", "\\\\server\\share\\sd.raw", "C:/mixed\\..\\up/sd.raw"];
  const boots = [null, "", "C:\\data\\netplay\\User\\Launcher\\Project+ Netplay Launcher.dol", "rel/boot.dol"];
  const testModes = [
    { active: false, harnessPort: null, dolphinExtraArgs: [] },
    { active: false, harnessPort: 50123, dolphinExtraArgs: ["-v", "D3D11"] },
    { active: true, harnessPort: null, dolphinExtraArgs: [] },
    { active: true, harnessPort: 50123, dolphinExtraArgs: ["-v", "D3D11", "-C", "Dolphin.DSP.Muted=True"] },
    { active: true, harnessPort: 0, dolphinExtraArgs: ["--batch"] },
  ];
  const textureSets = [undefined, null, { loadPath: "C:\\data\\netplay\\User\\Load" }, { loadPath: "C:\\data\\netplay\\User\\Load", prefetch: false as const }, { loadPath: "C:\\a=b\\Load" }, { loadPath: "rel/Load", prefetch: false as const }, { loadPath: "" }];
  const netplayArgs: unknown[] = [];
  for (const sdCardImage of sdCards) {
    for (const bootFile of boots) {
      for (const testMode of testModes) {
        const userArgs = pick(random, [["-u", "C:\\data\\netplay\\User"], [], ["-u", "rel\\User", "--extra"]]);
        const textures = pick(random, textureSets);
        const entry: Record<string, unknown> = { userArgs, sdCardImage, bootFile, testMode, textures: textures ?? null };
        try {
          entry.netplay = buildNetplayDolphinArgs({ userArgs, sdCardImage, bootFile, testMode });
        } catch (err) {
          entry.netplayError = message(err);
        }
        try {
          entry.playback = buildPlaybackDolphinArgs({ userArgs, sdCardImage, bootFile, testMode, textures });
        } catch (err) {
          entry.playbackError = message(err);
        }
        // Relative paths resolve from the folder the script runs in: "<CWD>" stands for it.
        for (const key of ["netplay", "playback"]) {
          if (Array.isArray(entry[key])) {
            entry[key] = (entry[key] as string[]).map((arg) => arg.split(process.cwd()).join("<CWD>"));
          }
        }
        netplayArgs.push(entry);
      }
    }
  }
  const renders: unknown[] = [];
  for (const resolution of [480, 720, 1080, 1440, 2160] as const) {
    for (const music of [true, false]) {
      renders.push({ resolution, music, internal: renderInternalResolution(resolution), args: buildRenderDolphinArgs({ music, resolution }) });
    }
  }

  const statuses: unknown[] = [
    null, 3, "busy", [], {}, { state: "busy", inputDelay: { setting: 0, current: 2, offline: 1 } }, { inputDelay: { current: 0 } }, { inputDelay: { current: 9 } },
    { inputDelay: { current: 10 } }, { inputDelay: { current: -1 } }, { inputDelay: { current: 1.5 } }, { inputDelay: { current: "2" } }, { inputDelay: { current: null } },
    { inputDelay: null }, { inputDelay: 3 }, { inputDelay: { setting: 2 } }, { inputDelay: [5] }, { inputDelay: { current: true } }, { inputDelay: { current: 9.0 } },
  ];

  emit({
    platform: process.platform,
    codes: codes.map((code) => ({
      code,
      room: isRoomCode(code),
      connect: isConnectCode(code),
      ruleset: isRulesetCode(code),
      handOff: isHandOffCode(code),
      queueTarget: isQueueTarget(code),
      queueOf: queueOf(code as any),
      corrected: correctRoomCode(code),
    })),
    roomRequests,
    statusReads,
    inputDelays,
    quitRequests,
    builds,
    spawns,
    netplayArgs,
    renders,
    abnormal: [[0, null], [1, null], [0xcfffffff, null], [null, "SIGSEGV"], [null, null], [0, "SIGTERM"], [-1, null], [3221225477, null]].map(([code, signal]) => ({
      code,
      signal,
      out: isAbnormalExit(code as number | null, signal as string | null),
    })),
    onlineDelays: statuses.map((status) => ({ status, out: onlineDelayOf(status) })),
    repeats: [
      [null, false, 1000], [{ bootsGame: false, at: 1000 }, false, 1200], [{ bootsGame: true, at: 1000 }, true, 10999], [{ bootsGame: true, at: 1000 }, true, 11000],
      [{ bootsGame: false, at: 1000 }, true, 1200], [{ bootsGame: true, at: 1000 }, false, 1200], [{ bootsGame: true, at: 5000 }, true, 1000],
    ].map(([start, bootsGame, at]) => ({ start, bootsGame, now: at, out: repeatsStart(start as any, bootsGame as boolean, at as number) })),
  });
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
