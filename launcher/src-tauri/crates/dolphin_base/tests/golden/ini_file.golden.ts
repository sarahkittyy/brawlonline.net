/* eslint-disable */
// Dolphin's INI files (src/dolphin/config/ini_file.ts): what a file's text loads as and is saved as,
// byte for byte, what edits make of it, and the split of interleaved lines.
import { emit, pick, rng } from "./_support";
import fs from "fs";
import os from "os";
import path from "path";

import { IniFile, splitInterleavedLine } from "../../../../../src/dolphin/config/ini_file";

const random = rng(4);

const texts: string[] = [
  "",
  "\n",
  "[Core]\n",
  "[Core]\nDefaultISO = a.iso\n",
  "[Core]\r\nDefaultISO = E:\\a.iso\r\n[Online]\r\nSaveReplays = True\r\n",
  "[Core]\rA = 1\rB = 2\r",
  "\uFEFF[Core]\nDefaultISO = a.iso\n",
  "[Gecko]\n$Code name [Author]\n04000000 00000000\n*note\n\n[Gecko_Enabled]\n$Code name [Author]\n\n",
  "[Gecko]\n$Code = with equals\n+plus = 1\n*star = 2\n04000000 00000000\nkey = value\n",
  "no section = 1\n[A]\nx = 1\n",
  "[A]\nx=1\ny =2\nz= 3\n  w  =  4  \n",
  '[A]\nq = "quoted"\nh = "half\ne = ""\nt = tail"\ni = in"side\ns = "\nd = " spaced "\n',
  "[A]\n# comment\n; semicolon = 1\nkey = value # trailing\n",
  "[A]\nx = 1\nx = 2\n[A]\ny = 3\nx = 4\n",
  "[A]\n[B]\n[C]\nk = v\n[B]\nlate = 1\n",
  "[A\nx = 1\n[B] trailing\ny = 2\n[]\nz = 3\n[ spaced ]\nw = 4\n",
  "[A]\nonly raw\nmore raw\n[B]\nraw\nk = v\nraw after\n",
  "[A]\n= empty key\nk =\n = \n==\na=b=c\n",
  "[Hotkeys]\nDevice = DInput/0/Keyboard Mouse\nGeneral/Activate NetPlay Chat = Y\nGeneral/Open = @(Ctrl+O)\n",
  "[Hotkeys]\nGeneral/Activate NetPlay Chat = \n",
  "[Online]\nReplayDir = C:\\Users\\Jos\u00e9\\Documents\\Brawl Online\nChatKey = `SLASH`\nLanIP = 10.147.17.5/24\n",
  "[Online]\nReplayDir = /home/\u30d7\u30ec\u30a4\u30e4\u30fc/Brawl Online\nName = \ud83d\ude00\ud83d\ude00 = x\n",
  "[A]\n\tindented = 1\n   spaced key   =   v   \n\u00A0nbsp = 1\n\u3000wide = 2\n",
  "[A]\nx = 1\n\n\n\n[B]\n\ny = 2",
  "[A]\r\n\r\nx = 1\r\n\r\n",
  "[A]\nx = 1\r\r\ny = 2\n\r[B]\n",
  "[Settings]\nHiresTextures = True\nCacheHiresTextures = False\n[Enhancements]\nMaxAnisotropy = 0\n",
  // Interleaved saves.
  [
    "[Core]",
    "DefaultISO = E:\\Roms\\Wii\\SSBB_NTSC.iso",
    "[Online]",
    "ReplayDir = C:\\Users\\player\\Documents\\Brawl Online",
    "SaveReplays = True",
    "ReplayMonthlyFolders = True[[Analytics]IID = 0123456789abcdef0123456789abcdef[[NetPlay]" +
      "TTraversalChoice = traversal[[SDL_Hints]SSDL_JOYSTICK_HINT_0 = 1SSDL_JOYSTICK_HINT_1 = 1" +
      "SSDL_JOYSTICK_HINT_2 = 1SDL_JOYSTICK_HINT_3 = 1",
    "SDL_JOYSTICK_HINT_4 = 1",
    "",
  ].join("\n"),
  "[[Analytics]IID = abc\nK = 1\n[Core]\nA = 1[[Analytics]\nB = 2\n",
  "SSaveReplays = TrueRReplayMonthlyFolders = True[[Analytics]ID = be3ed531\n",
  "[Online]\nID = old\nSSaveReplays = TrueIID = new\nID = newest\n",
  "[A]\nName = BARRReplayDir = x\nAA = 1BB = 2C = 3\n",
];

// Random files from fragments (seeded): lines of every kind, joined with any line ending.
const fragments = [
  "[Core]", "[Online]", "[General]", "[Gecko]", "[SDL_Hints]", "[A]", "[A b]", "[", "]", "[]", "k = v", "key=value", "A = 1", "B = ", " = x",
  "ISOPaths = 2", "ISOPath0 = C:\\Games", "$Raw line", "+Plus", "*Star = 1", "# comment", "#", "plain text", "x = \"q\"", "x = a = b",
  "SSaveReplays = TrueRReplay = x", "[[Core]AA = 1", "AA = 1", "  ", "\t", "Key.With.Dots = 1", "_under = 2", "9digit = 3", "é = 1", "k = é\u00A0",
  "Device = SDL/0/Controller [One]", "IndexServer = https://lobby.example/?aa=1&bb=2",
];
for (let i = 0; i < 120; i++) {
  const eol = pick(random, ["\n", "\n", "\r\n", "\r"]);
  const n = Math.floor(random() * 14);
  let text = "";
  for (let k = 0; k < n; k++) {
    text += pick(random, fragments) + (random() < 0.9 ? eol : "");
  }
  texts.push(text);
}

const lines: string[] = [
  "", "[Core]", "DefaultISO = E:\\Roms\\Wii\\SSBB.iso", "SSAA = True", "ReplayDir = C:\\Users\\Jessica\\Documents\\Brawl Online",
  "IndexServer = https://lobby.example/?aa=1&bb=2", "$Code name [Author]", "# comment [Core]", "Device = SDL/0/Controller [One]",
  "SSaveReplays = TrueRReplayMonthlyFolders = True[[Analytics]ID = be3ed531",
  "TTraversalChoice = traversal[[SDL_Hints]SSDL_JOYSTICK_DIRECTINPUT = 1", "[[Analytics]IID = abc", "A = 1[[Analytics]",
  "Name = BARRReplayDir = x", "AA = 1BB = 2C = 3", "[[A][[B][[C]", "[A][B]", "[A]]", "[[A]", "AA = 1", "A = 1AA = 2", "A = 11B = 2", "A = 1  B = 2",
  "éé = 1", "A = ééB = 2", "A = \u3041\u3041AA = 2", "A = 😀😀BB = 2", "A = xAAA = 2", "A = xAAAA = 2AAAB = 3", "A = [[B]", "A = 1[[B]CC = 2[[D]",
  "x = 1yy = 2zz = 3", "+A = 1AA = 2", "*x", "A = B = CC = D", "A = 1__b = 2", "a.b = 1..c = 2", "A = 1[[9]", "[[A_b9]xx = 1",
];
for (let i = 0; i < 200; i++) {
  const n = 1 + Math.floor(random() * 5);
  let line = "";
  for (let k = 0; k < n; k++) {
    const piece = pick(random, ["A = 1", "Key = value", "[Sec]", "SDL_HINT = 1", "x", "B = ", "R", "[", "]", " = ", "é", "ReplayDir = C:\\x y"]);
    line += (random() < 0.5 ? piece[0] : "") + piece;
  }
  lines.push(line);
}

type Edit =
  | { op: "set"; section: string; key: string; value: string }
  | { op: "deleteKey"; section: string; key: string }
  | { op: "deleteSection"; section: string }
  | { op: "setLines"; section: string; lines: string[] }
  | { op: "getOrCreate"; section: string };

const edits: Edit[][] = [
  [{ op: "set", section: "Core", key: "DefaultISO", value: "new.iso" }],
  [{ op: "set", section: "New", key: "k", value: "v" }, { op: "set", section: "A", key: "x", value: "9" }],
  [{ op: "deleteKey", section: "A", key: "x" }, { op: "deleteKey", section: "Nope", key: "x" }],
  [{ op: "deleteSection", section: "A" }, { op: "deleteSection", section: "Nope" }],
  [{ op: "setLines", section: "Gecko", lines: ["$New code", "04000000 00000001"] }],
  [{ op: "getOrCreate", section: "Online" }],
  [{ op: "set", section: "A", key: "x", value: "" }, { op: "set", section: "A", key: "added", value: " kept spaces " }],
];

async function main() {
  const tmp = await fs.promises.mkdtemp(path.join(os.tmpdir(), "ini-golden-"));
  const file = path.join(tmp, "Dolphin.ini");
  const describe = (ini: IniFile, names: string[]) => ({
    text: ini.toString(),
    repaired: ini.repaired,
    sections: names.filter((name) => ini.hasSection(name) || name === "Nope").map((name) => ({
      name,
      has: ini.hasSection(name),
      keys: ini.getKeys(name),
      lines: ini.getLines(name),
      linesNoComments: ini.getLines(name, true),
    })),
  });
  const names = ["Core", "Online", "General", "Gecko", "Gecko_Enabled", "A", "B", "C", "Hotkeys", "Analytics", "SDL_Hints", "", " spaced ", "Nope"];
  const files = [];
  for (const text of texts) {
    await fs.promises.writeFile(file, text);
    const ini = await IniFile.init(file);
    const loaded = describe(ini, names);
    await ini.save();
    const saved = await fs.promises.readFile(file, "utf8");
    const again = (await IniFile.init(file)).toString();
    const edited = [];
    for (const list of edits) {
      await fs.promises.writeFile(file, text);
      const e = await IniFile.init(file);
      const results: unknown[] = [];
      for (const edit of list) {
        switch (edit.op) {
          case "set":
            e.getOrCreateSection(edit.section).set(edit.key, edit.value);
            results.push(null);
            break;
          case "deleteKey":
            results.push(e.deleteKey(edit.section, edit.key));
            break;
          case "deleteSection":
            results.push(e.deleteSection(edit.section));
            break;
          case "setLines":
            e.setLines(edit.section, edit.lines);
            results.push(null);
            break;
          case "getOrCreate":
            e.getOrCreateSection(edit.section);
            results.push(null);
            break;
        }
      }
      await e.save();
      edited.push({ results, text: await fs.promises.readFile(file, "utf8") });
    }
    files.push({ text, loaded, saved, again, edited });
  }
  // Bytes that are not UTF-8 read as U+FFFD.
  const raw = Buffer.concat([Buffer.from("[A]\nk = caf"), Buffer.from([0xe9, 0x0a, 0xff, 0xfe]), Buffer.from(" = x\nok = \xc3\x28\n", "latin1")]);
  await fs.promises.writeFile(file, raw);
  const lossy = await IniFile.init(file);
  await lossy.save();
  const lossySaved = (await fs.promises.readFile(file)).toString("hex");
  await fs.promises.rm(tmp, { recursive: true, force: true });
  emit({
    edits,
    files,
    lossy: { hex: raw.toString("hex"), savedHex: lossySaved },
    split: lines.map((line) => ({ line, out: splitInterleavedLine(line) ?? null })),
  });
}

void main();
