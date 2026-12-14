/* eslint-disable */
// mods_args.ts: Dolphin's command line for a room or an offline game.
import { emit, pick, rng } from "./_support";

import { buildModsDolphinArgs } from "../../../../../src/dolphin/mods/mods_args";

const random = rng(71);
const cwd = process.cwd();
const mask = (t: string) => t.split(cwd).join("<cwd>");

const PATHS = ["C:\\Games\\Brawl.iso", "/games/Brawl.wbfs", "rel\\disc.rvz", "C:\\a=b\\Brawl.iso", "D:/x/../y/./z.iso", "\\\\server\\share\\d.iso", "C:\\Games\\Bräwl 😀.iso", "games/x=.iso"];
const SDS = [null, "", "C:\\Mods\\sd.raw", "sd.raw", "C:\\a=b\\sd.raw", "/mods/REX/user/Wii/sd.raw"];
const LAUNCHERS = [null, "", "C:\\Mods\\Launcher\\REX Netplay Launcher.elf", "Launcher\\minus.dol", "C:\\a=b\\l.dol"];
const NAMES = ["Brawl", "REX \"0½\" Hotfix", "a\\b", "tab\there", "nl\nx", "\u0001\u001f\u007f", "\u2028\u2029", "😀", ""];
const CODES = [
  { name: "Code", kind: "gecko", lines: ["04000000 00000000"] },
  { name: "AR \"q\"", kind: "ar", lines: ["00000000 11111111", "22222222 33333333"] },
  { name: "Ünï\ncode", kind: "gecko", lines: [] },
];

function roomBuild(): any {
  const b: any = { hash: pick(random, ["h".repeat(64), "3f9a1c07" + "0".repeat(52) + "beef"]), name: pick(random, NAMES) };
  if (random() < 0.6) {
    b.disc = pick(random, ["d".repeat(40), ""]);
    b.discLabel = pick(random, ["RSBE01", "RSBE01 Rev 1", ""]);
    b.sd = pick(random, ["5".repeat(64), ""]);
  }
  if (random() < 0.3) b.save = "s".repeat(64);
  return b;
}

function room(): any {
  const r = random();
  if (r < 0.2) return null;
  if (r < 0.55) {
    const codes = random() < 0.4 ? CODES.slice(0, 1 + Math.floor(random() * 3)) : [];
    const save = random() < 0.4 ? { dir: pick(random, ["C:\\User\\RoomSave", "rel\\save"]), store: random() < 0.5 } : null;
    const host: any = {
      host: true,
      build: roomBuild(),
      public: random() < 0.5,
      controller: pick(random, ["gc", "wiimote"]),
    };
    if (random() < 0.7) host.lobby = true;
    if (codes.length > 0) {
      host.codes = codes;
      host.codeKeys = codes.map((_, i) => String(i).repeat(64));
    }
    if (save) {
      host.start_save = save.dir;
      if (save.store) host.start_save_is_store = true;
    }
    return host;
  }
  const join: any = { join: pick(random, ["KFQB", "ABCD", ""]), build: roomBuild(), controller: pick(random, ["gc", "wiimote"]) };
  if (random() < 0.3) join.sd_sync = pick(random, ["yes", "overwrite"]);
  if (random() < 0.3) join.sd_listing = pick(random, ["C:\\Temp\\listing.bin", "x\"y.bin"]);
  if (random() < 0.3) {
    join.starter = true;
    if (random() < 0.5) join.codes = CODES.slice(0, 2);
    if (random() < 0.5) join.start_save = "C:\\User\\Start";
  }
  return join;
}

const cases: unknown[] = [];
for (let i = 0; i < 600; i++) {
  const input: any = {
    userArgs: pick(random, [["-u", "C:\\Data\\User"], [], ["-u", "rel\\User", "-b"]]),
    build: { discPath: pick(random, PATHS), launcherPath: pick(random, LAUNCHERS), sdPath: pick(random, SDS) },
    room: room(),
    testMode: pick(random, [
      { active: false, harnessPort: 1234, dolphinExtraArgs: ["-x"] },
      { active: true, harnessPort: null, dolphinExtraArgs: [] },
      { active: true, harnessPort: 23456, dolphinExtraArgs: ["-v", "Null"] },
      { active: true, harnessPort: 0, dolphinExtraArgs: ["--a=b"] },
    ]),
  };
  const t = random();
  if (t < 0.3) input.textures = { loadPath: pick(random, ["C:\\Mods\\User\\Load", "rel\\Load", "C:\\a=b\\Load", ""]) };
  else if (t < 0.4) input.textures = null;
  const c = random();
  if (c < 0.35) input.cardCodes = { gct: pick(random, ["C:\\User\\CardCodes\\c.gct", "c.gct", "C:\\a=b\\c.gct"]), config: pick(random, [null, "", "C:\\User\\CardCodes\\c.txt", "C:\\a=b\\c.txt"]) };
  else if (c < 0.45) input.cardCodes = null;
  const o = random();
  if (o < 0.25) input.offline = { wiiNand: pick(random, ["C:\\User\\Saves\\0001000052534245", "rel\\nand", "C:\\a=b\\nand"]) };
  else if (o < 0.45) input.offline = { gcCard: pick(random, ["C:\\User\\Saves\\x\\GC", "C:\\a=b\\GC"]) };
  let out: unknown;
  try {
    out = { args: buildModsDolphinArgs(input).map(mask) };
  } catch (err) {
    out = { error: mask((err as Error).message) };
  }
  cases.push({ input, ...(out as object) });
}
emit({ cases });
