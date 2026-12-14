/* eslint-disable */
// The synced settings of Dolphin.ini (src/dolphin/config/config.ts): the file after each write,
// byte for byte, and what is read back from it.
import { emit, pick, rng } from "./_support";
import fs from "fs";
import os from "os";
import path from "path";

import { addGamePath, getChatKey, getOnlineSettings, setChatKey, setDefaultIso, setOnlineSettings } from "../../../../../src/dolphin/config/config";
import { IniFile } from "../../../../../src/dolphin/config/ini_file";
import { defaultAppSettings } from "../../../../../src/settings/default_settings";

const random = rng(11);

const starts = [
  "",
  "[Online]\n",
  "[Core]\nDefaultISO = E:\\Roms\\brawl.iso\n[General]\nISOPaths = 2\nISOPath0 = E:\\Roms\nISOPath1 = D:\\More\n",
  "[General]\nISOPaths = 0\n",
  "[Online]\nReplayDir = C:\\Users\\Jos\u00e9\\Documents\\Brawl Online\nSaveReplays = False\nReplayMonthlyFolders = False\nInputDelay = 3\nMusic = False\n",
  "[Online]\nInputDelay = -1\nDisableChat = True\nPotatoMode = True\nDisableScreenShake = True\nRedFlashLCancel = True\nStreamGames = False\n",
  "[Online]\nInputDelay = -2\nChatKey = `SLASH`\nForceLanIP = True\nLanIP = 192.168.5.5\n",
  "[Online]\nInputDelay = -3\nForceLanIP = True\nLanIP = 10.147.17.5/24\n",
  "[Online]\nInputDelay = -4\nSaveReplays = true\nMusic = TRUE\nDisableChat = 1\n",
  "[Online]\nInputDelay = 12\n",
  "[Online]\nInputDelay = 2.5\n",
  "[Online]\nInputDelay = abc\n",
  "[Online]\nInputDelay = \n",
  "[Online]\nInputDelay = 0x3\n",
  "[Online]\nInputDelay = 1e1\n",
  "[Online]\nInputDelay =  7 \n",
  "[Online]\r\nReplayDir = /home/player/Brawl Online\r\nInputDelay = 9\r\n[Core]\r\nDefaultISO = a.iso\r\n",
  "[NetPlay]\nTraversalChoice = traversal\n[Online]\nPPlusRelease = v3.2.0\nShowRank = False\nClipHotkey = 112\nOfflineInputDelay = 4\n[Analytics]\nID = 0123\n",
  "[Online]\nInputDisplay = True\nInputDisplayX = 20\nInputDisplayY = 760\nInputDisplayWidth = 220\n",
];
const hotkeyTexts = [
  undefined,
  "[Hotkeys]\nDevice = DInput/0/Keyboard Mouse\nGeneral/Activate NetPlay Chat = Y\n",
  "[Hotkeys]\nGeneral/Activate NetPlay Chat = \n",
  "[Hotkeys]\nGeneral/Open = @(Ctrl+O)\n",
  "[Other]\nGeneral/Activate NetPlay Chat = Z\n",
];
const numbers = [0, 1, 2, 3, 9, 10, -1, -2, -3, -4, -5, 2.5, -0.5, 100, 0x70, 0.1, 1e21, 4.999];
const paths = ["", "E:\\Roms", "/home/player/roms", "C:\\Users\\Jos\u00e9\\Games\\brawl.iso", "rel/brawl.iso", "a = b.iso", " spaced.iso "];
const bool = () => random() < 0.5;

function options() {
  const o: Record<string, unknown> = {};
  const maybe = (key: string, value: () => unknown) => {
    if (random() < 0.3) {
      o[key] = value();
    }
  };
  maybe("replayPath", () => pick(random, paths));
  maybe("enableNetplayReplays", bool);
  maybe("enableMonthlySubfolders", bool);
  maybe("inputDelay", () => pick(random, numbers));
  maybe("enableMusic", bool);
  maybe("disableChat", bool);
  maybe("potatoMode", bool);
  maybe("disableScreenShake", bool);
  maybe("redFlashLCancel", bool);
  maybe("enableStreamGames", bool);
  maybe("netplayNetwork", () => pick(random, ["", "10.147.17.5/24", "192.168.1.20/16", "192.168.5.5"]));
  maybe("pplusRelease", () => pick(random, ["v3.2.1", "v3.2.0", ""]));
  maybe("inputDisplay", () => ({ enabled: bool(), x: pick(random, numbers), y: pick(random, numbers), width: pick(random, numbers) }));
  maybe("showRank", bool);
  maybe("clipHotkey", () => pick(random, numbers));
  maybe("offlineInputDelay", () => pick(random, numbers));
  return o;
}

async function main() {
  const dir = await fs.promises.mkdtemp(path.join(os.tmpdir(), "config-golden-"));
  const cases: unknown[] = [];
  let n = 0;
  for (const start of starts) {
    for (let round = 0; round < 5; round++) {
      const file = path.join(dir, `${n}.ini`);
      await fs.promises.writeFile(file, start);
      const ini = await IniFile.init(file);
      const steps: unknown[] = [];
      const count = 2 + Math.floor(random() * 4);
      for (let s = 0; s < count; s++) {
        const kind = random();
        let step: Record<string, unknown>;
        if (kind < 0.7) {
          const o = options();
          await setOnlineSettings(ini, o as any);
          step = { op: "setOnlineSettings", options: o };
        } else if (kind < 0.8) {
          const value = pick(random, paths);
          await addGamePath(ini, value);
          step = { op: "addGamePath", value };
        } else if (kind < 0.9) {
          const value = pick(random, paths);
          await setDefaultIso(ini, value);
          step = { op: "setDefaultIso", value };
        } else {
          const value = pick(random, ["`T`", "`SLASH`", "Y", "", "@(Ctrl+T)"]);
          await setChatKey(ini, value);
          step = { op: "setChatKey", value };
        }
        // (setDefaultIso saves nothing when the value is the file's own: the file may still be the start's.)
        step.text = await fs.promises.readFile(file, "utf8");
        steps.push(step);
      }
      const settings = await getOnlineSettings(await IniFile.init(file));
      const hotkeys = pick(random, hotkeyTexts);
      const hotkeysFile = path.join(dir, `${n}-hotkeys.ini`);
      if (hotkeys !== undefined) {
        await fs.promises.writeFile(hotkeysFile, hotkeys);
      }
      const chatKey = getChatKey(await IniFile.init(file), await IniFile.init(hotkeysFile));
      cases.push({ start, steps, settings, hotkeys: hotkeys ?? null, chatKey });
      n++;
    }
  }
  await fs.promises.rm(dir, { recursive: true, force: true });
  emit({ defaultRootSlpPath: defaultAppSettings.settings.rootSlpPath, cases });
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
