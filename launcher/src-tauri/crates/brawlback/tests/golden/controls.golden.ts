/**
 * What sdl_mapping.ts and controls.ts make of many inputs: mapping expressions renamed for each backend, evdev
 * controls of made-up nodes, sysfs bitmaps, name tags read out of saves, and carryOverControls over User
 * folders of every kind (ports, Wii Remotes, picks, SDL devices, CRLF files), with the files it leaves.
 *
 *   node src-tauri/tools/golden/run.js src-tauri/crates/brawlback/tests/golden/controls.golden.ts > src-tauri/crates/brawlback/tests/golden/controls.json
 *
 * (Scratch folders under E:\brawl-online-testing\tauri-launcher\brawlback\golden, removed at the end.)
 */
import fs from "fs";
import path from "path";

import {
  brawlbackLayout,
  carryOverControls,
  controllerIsHeldByOurGame,
  ourPad,
  ourTag,
  padNeedsOurGameToLetGo,
  tagFromSave,
} from "../../../../../src/dolphin/brawlback/controls";
import type { EvdevNode } from "../../../../../src/dolphin/brawlback/sdl_mapping";
import {
  evdevControls,
  evdevDeviceNames,
  moveExpression,
  moveSdlDevice,
  moveSectionLines,
  parseBitmap,
  parseSdlDevice,
} from "../../../../../src/dolphin/brawlback/sdl_mapping";
import { saveWithTags } from "../../../../../src/dolphin/brawlback/testing";

const SCRATCH = "E:\\brawl-online-testing\\tauri-launcher\\brawlback\\golden";

let seed = 77;
const next = () => (seed = (Math.imul(seed, 1103515245) + 12345) >>> 0) >>> 8;
const pick = <T>(list: readonly T[]): T => list[next() % list.length];

const attempt = (run: () => unknown) => {
  try {
    return { ok: run() ?? null };
  } catch (err) {
    return { error: (err as Error).message };
  }
};

async function main() {
  const devices = [
    "SDL/0/Xbox Series X Controller",
    "  SDL/12/Nintendo Switch Pro Controller  ",
    "SDL/007/XInput Controller #1",
    "SDL/99999999999999999999/Xbox",
    "SDL//x",
    "SDL/1/",
    "sdl/0/Xbox",
    "XInput/0/Gamepad",
    "SDL/2/PS4 Controller",
    "SDL/0/nintendo switch pro controller",
  ];
  const parsed = devices.map((device) => parseSdlDevice(device));

  const bitmaps = [
    "",
    "0",
    "1",
    "ffffffffffffffff",
    "1 0",
    "3003f",
    "7cdb000000000000 0 8000000000 0 0",
    "  a  b  ",
    "zz",
    "1\t2",
  ];
  const bitmapResults = bitmaps.map((text) => attempt(() => [...parseBitmap(text)]));

  const codes = [
    0x110, 0x120, 0x130, 0x131, 0x133, 0x134, 0x136, 0x137, 0x138, 0x139, 0x13a, 0x13b, 0x13c, 0x13d, 0x13e, 0x220,
    0x221, 0x222, 0x223, 0x2c0, 0x2c1, 0x2c2, 0x2c3, 0xa7,
  ];
  const absCodes = [0, 1, 2, 3, 4, 5, 9, 0x0a, 0x10, 0x11, 0x14, 0x15, 0x28, 0x2f];
  const vendors = [0x045e, 0x054c, 0x057e, 0, Number.NaN];
  const nodes: (Omit<EvdevNode, "keys" | "abs" | "ff" | "props"> & {
    keys: number[];
    abs: number[];
    ff: number[];
    props: number[];
  })[] = [];
  const names = [
    "Microsoft X-Box 360 pad",
    "Sony Interactive Entertainment Wireless Controller",
    "Nintendo Co., Ltd. Pro Controller",
    "8BitDo Pro 2",
    "Generic",
  ];
  for (let i = 0; i < 60; i++) {
    nodes.push({
      event: i,
      name: pick(names),
      uniq: pick(["", "aa", "bb"]),
      phys: pick(["", "p1", "p2"]),
      vendor: pick(vendors),
      keys: codes.filter(() => next() % 3 !== 0),
      abs: absCodes.filter(() => next() % 2 === 0),
      ff: next() % 2 ? [0x50] : [],
      props: next() % 5 === 0 ? [pick([0x02, 0x06])] : [],
    });
  }
  const asNode = (n: (typeof nodes)[number]): EvdevNode => ({
    ...n,
    keys: new Set(n.keys),
    abs: new Set(n.abs),
    ff: new Set(n.ff),
    props: new Set(n.props),
  });
  const evdev = nodes.map((n) => [...evdevControls(asNode(n)).entries()]);
  // Per node (the Map's own order is by group).
  const evNodes = nodes.map(asNode);
  const namedNodes = evdevDeviceNames(evNodes);
  const deviceNames = evNodes.map((node) => namedNodes.get(node));

  const expressions = [
    "`Button S`",
    "Start",
    "!Start",
    "$Start",
    "Start(",
    "toggle(`Shoulder L`)",
    "`Button S` | `Button E` & !`Button W`",
    "`Left Y+` * 2",
    "`Motor`",
    "Motor",
    "`SDL/0/Xbox Series X Controller:Button E`",
    "`SDL/1/Other:Button E`",
    "`:Button S`",
    "`Unknown`",
    "Back|Guide",
    "a1 Start_2 Start",
    "`unclosed Start",
    "`` Start ``",
    "é Start",
    "(Start)+`Full Left X+`",
    "Thumb L",
  ];
  const moved = [
    (await moveSdlDevice("SDL/0/Xbox Series X Controller", { platform: "win32" }))!,
    (await moveSdlDevice("SDL/0/Nintendo Switch Pro Controller", { platform: "win32" }))!,
    { device: "evdev/0/pad", controls: evdevControls(asNode(nodes[0])) },
  ];
  const renamed = moved.map((m) => expressions.map((e) => moveExpression(e, "SDL/0/Xbox Series X Controller", m)));
  const sectionLines = [
    "Device = SDL/0/Xbox Series X Controller",
    "device=SDL/0/Xbox Series X Controller",
    "Device = SDL/1/Other",
    "Buttons/A = `Button S`",
    "Buttons/A=Start",
    "=Start",
    "Nothing here",
    " Buttons/B = `Unknown` ",
  ];
  const sections = moved.map((m) => moveSectionLines(sectionLines, "SDL/0/Xbox Series X Controller", m));
  const movedOut = moved.map((m) => ({ device: m.device, controls: [...m.controls.entries()] }));

  // Name tags.
  const tagNames = ["ＮｏＴａｐ", "ＡＢ", "abc", "😀", "Ｚ", "x\u0000y", "ÀÉ€", "日本", "ＳＡＲＡＨ", "  "];
  const saves = [
    saveWithTags(tagNames.slice(0, 5).map((name, i) => ({ name, rumble: i % 2 === 1, tapJump: i % 3 === 0 }))),
    saveWithTags(
      tagNames.slice(5).map((name) => ({ name })),
      115,
    ),
  ];
  const odd = Buffer.from(saves[0]);
  for (let i = 0; i < 45; i++) {
    odd[0x3dd8 + 0x14 + i] = next() & 255;
  }
  saves.push(odd, saves[0].subarray(0, 100));
  const tags = saves.map((save) => tagNames.map((name) => tagFromSave(save, name)));
  const layouts = Array.from({ length: 20 }, () => {
    const layout = Buffer.from(Array.from({ length: 45 + (next() % 3) - 1 }, () => next() & 255));
    return { layout: layout.toString("hex"), sent: brawlbackLayout(layout).toString("hex") };
  });

  // User folders.
  fs.rmSync(SCRATCH, { recursive: true, force: true });
  const dolphins = [
    "",
    "[Core]\nSIDevice0 = 6\n",
    "[Core]\r\nSIDevice0 = 12\r\nSIDevice1 = 6\r\nAdapterRumble1 = False\r\n[Input]\r\nBackgroundInput = True\r\n",
    "[Core]\nSIDevice0 = 0\nSIDevice1 = 0\nSIDevice2 = 0\nSIDevice3 = 0\nWiimoteContinuousScanning = True\nWiimoteEnableSpeaker = False\n[BluetoothPassthrough]\nEnabled = True\nVID = 1\n",
    "[Core]\nSIDevice0 = 3\nSIDevice2 = 6\nWiimoteControllerInterface = x\n",
  ];
  const gcPads = [
    "",
    "[GCPad1]\nDevice = SDL/0/Nintendo Switch Pro Controller\nButtons/A = `Button E`\nButtons/Start = Start\n",
    "[GCPad1]\r\nDevice = DInput/0/Keyboard Mouse\r\n[GCPad2]\r\nDevice = SDL/0/Xbox One Controller\r\nButtons/A = `Button S`\r\n[GCPad3]\r\nDevice = XInput/1/Gamepad\r\n",
  ];
  const wiimotes = [
    "",
    "[Wiimote1]\nSource = 2\n",
    "[Wiimote1]\nSource = 0\n[Wiimote2]\nSource = 1\nDevice = SDL/0/Xbox Series X Controller\nButtons/A = `Button S`\n",
  ];
  const folders: unknown[] = [];
  let n = 0;
  for (const dolphin of dolphins) {
    for (const gc of gcPads) {
      for (const wii of wiimotes) {
        for (const picks of [[], [2], [6, 1], [7]]) {
          n++;
          const ours = path.join(SCRATCH, `${n}`, "ours");
          const theirs = path.join(SCRATCH, `${n}`, "theirs");
          fs.mkdirSync(path.join(ours, "Config"), { recursive: true });
          const write = (name: string, text: string) => text && fs.writeFileSync(path.join(ours, "Config", name), text);
          write("Dolphin.ini", dolphin);
          write("GCPadNew.ini", gc);
          write("WiimoteNew.ini", wii);
          picks.forEach((pad, i) => {
            const file = path.join(ours, "Online", "css-picks", `${pad}.ini`);
            fs.mkdirSync(path.dirname(file), { recursive: true });
            fs.writeFileSync(file, "[Pick]\n");
            fs.utimesSync(file, 1000 + i * 1000, 1000 + i * 1000);
          });
          const runs: unknown[] = [];
          for (const [kind, release, platform] of [
            [undefined, undefined, "win32"],
            ["gamecube", "v1.0.2", "win32"],
            ["wiimote", "v1.0.0", "win32"],
            [undefined, "v1.0.2", "linux"],
          ] as const) {
            const carried = await carryOverControls(ours, theirs, kind, {
              release,
              platform,
              sysInput: path.join(SCRATCH, "nosys"),
            });
            const files = ["GCPadNew.ini", "WiimoteNew.ini"].map((name) => {
              const file = path.join(theirs, "Config", name);
              return fs.existsSync(file) ? fs.readFileSync(file, "utf8") : null;
            });
            runs.push({
              kind: kind ?? null,
              release: release ?? null,
              platform,
              carried,
              files,
              letGo: await padNeedsOurGameToLetGo(ours, kind, release, platform),
              held: await controllerIsHeldByOurGame(ours, kind),
              pad: await ourPad(ours, kind),
            });
          }
          folders.push({ dolphin, gc, wii, picks, runs });
        }
      }
    }
  }

  // ourTag: last-tag.json of every kind.
  const tagFolders: unknown[] = [];
  for (const kept of [
    null,
    "",
    "{",
    "null",
    "5",
    '{"tag":5}',
    '{"tag":""}',
    '{"tag":"ＮｏＴａｐ"}',
    '{"tag":"abc"}',
    '{"tag":"GONE"}',
    '{"tag":"😀"}',
  ]) {
    n++;
    const ours = path.join(SCRATCH, `${n}`, "ours");
    fs.mkdirSync(path.join(ours, "Online"), { recursive: true });
    if (kept !== null) {
      fs.writeFileSync(path.join(ours, "Online", "last-tag.json"), kept);
    }
    const save = path.join(ours, "Wii", "title", "00010000", "52534245", "data");
    fs.mkdirSync(save, { recursive: true });
    fs.writeFileSync(path.join(save, "autosv0.bin"), saves[0]);
    fs.writeFileSync(path.join(save, "autosv1.bin"), saves[1]);
    fs.utimesSync(path.join(save, "autosv1.bin"), 5000, 5000);
    tagFolders.push({ kept, tag: await ourTag(ours) });
  }
  fs.rmSync(SCRATCH, { recursive: true, force: true });

  // eslint-disable-next-line no-console
  console.log(
    JSON.stringify(
      {
        devices,
        parsed,
        bitmaps,
        bitmapResults,
        nodes,
        evdev,
        deviceNames,
        expressions,
        movedOut,
        renamed,
        sectionLines,
        sections,
        tagNames,
        saves: saves.map((s) => s.toString("base64")),
        tags,
        layouts,
        folders,
        tagFolders,
      },
      (_key, value) => (typeof value === "number" && Number.isNaN(value) ? "NaN" : value),
      1,
    ),
  );
}

main().catch((err) => {
  // eslint-disable-next-line no-console
  console.error(err);
  process.exit(1);
});
