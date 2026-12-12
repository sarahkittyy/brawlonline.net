import fs from "fs";
import os from "os";
import path from "path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";

import type { SnapshotTarget } from "./snapshot_makers";
import {
  orderSnapshotTargets,
  saveStamp,
  SNAPSHOT_IDLE_MS,
  SNAPSHOT_REMAKE_MS,
  snapshotKeyFile,
  SnapshotMakers,
  snapshotSettings,
} from "./snapshot_makers";

const COBALT: SnapshotTarget = {
  engine: "dolphin",
  key: "Cobalt:ee8a6422b0cd2077861a51574b09e742",
  name: "Cobalt X",
  card: "",
  boot: "",
};

describe("game switch snapshots made ahead", () => {
  let dir: string;
  beforeEach(async () => {
    dir = await fs.promises.mkdtemp(path.join(os.tmpdir(), "snapshot-makers-"));
  });
  afterEach(async () => {
    await fs.promises.rm(dir, { recursive: true, force: true });
  });

  type State = {
    busy: boolean;
    inputs: string;
    made: string[];
    ok: boolean;
    hold?: boolean;
    /** The clock (ms). */
    now?: number;
    /** SNAPSHOT_IDLE_MS's stand-in: none unless given. */
    idleMs?: number;
  };

  function makers(state: State) {
    const sav = (t: SnapshotTarget) => path.join(dir, t.engine, `${snapshotKeyFile(t.key)}.sav`);
    return new SnapshotMakers({
      busy: () => state.busy,
      targets: async () => [COBALT],
      inputs: async () => [state.inputs],
      snapshotPath: sav,
      make: async (t, signal) => {
        state.made.push(t.key);
        if (state.hold) {
          await new Promise<void>((resolve) => signal.addEventListener("abort", () => resolve()));
          return false;
        }
        if (state.ok) {
          await fs.promises.mkdir(path.dirname(sav(t)), { recursive: true });
          await fs.promises.writeFile(sav(t), "sav");
          await fs.promises.writeFile(sav(t).replace(/\.sav$/, ".json"), "{}");
        }
        return state.ok;
      },
      recordFile: () => path.join(dir, "made.json"),
      log: () => undefined,
      idleMs: state.idleMs ?? 0,
      now: () => state.now ?? 0,
    });
  }

  async function pass(m: SnapshotMakers) {
    m.kick();
    await m.stop();
  }

  it("names a snapshot's file as the core does", () => {
    expect(snapshotKeyFile("Project+:bc29 x/y")).toBe("Project+_bc29_x_y");
  });

  it("makes a missing snapshot once, and again when what went into it changes", async () => {
    const state: State = { busy: false, inputs: "save 1", made: [], ok: true, now: 0 };
    const m = makers(state);
    await pass(m);
    await pass(m);
    expect(state.made).toEqual([COBALT.key]);
    state.inputs = "save 2";
    state.now = SNAPSHOT_REMAKE_MS;
    await pass(m);
    expect(state.made).toEqual([COBALT.key, COBALT.key]);
  });

  it("makes one snapshot at most every ten minutes, whatever keeps changing", async () => {
    const state: State = { busy: false, inputs: "save 1", made: [], ok: true, now: 0 };
    const m = makers(state);
    await pass(m);
    state.inputs = "save 2";
    state.now = SNAPSHOT_REMAKE_MS - 1;
    await pass(m);
    expect(state.made).toEqual([COBALT.key]);
    // A failed one too, its inputs changed meanwhile.
    state.ok = false;
    state.now = SNAPSHOT_REMAKE_MS;
    await pass(m);
    state.inputs = "save 3";
    state.now = 2 * SNAPSHOT_REMAKE_MS - 1;
    await pass(m);
    expect(state.made).toEqual([COBALT.key, COBALT.key]);
    state.now = 2 * SNAPSHOT_REMAKE_MS;
    await pass(m);
    expect(state.made).toEqual([COBALT.key, COBALT.key, COBALT.key]);
  });

  it("waits two minutes after a game before a maker starts", async () => {
    // The launcher opened at 0.
    const state: State = { busy: false, inputs: "x", made: [], ok: true, now: 0, idleMs: SNAPSHOT_IDLE_MS };
    const m = makers(state);
    state.now = SNAPSHOT_IDLE_MS - 1;
    m.kick();
    await m.stop();
    expect(state.made).toEqual([]);
    // A game ran until 10 s later; a launch (stop) counts as one too.
    state.now = SNAPSHOT_IDLE_MS;
    state.busy = true;
    m.kick();
    state.now += 10_000;
    m.kick();
    state.busy = false;
    state.now += SNAPSHOT_IDLE_MS - 1;
    m.kick();
    expect(state.made).toEqual([]);
    state.now += 1;
    m.kick();
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(state.made).toEqual([COBALT.key]);
  });

  it("makes nothing while a game runs", async () => {
    const state: State = { busy: true, inputs: "x", made: [], ok: true };
    await pass(makers(state));
    expect(state.made).toEqual([]);
  });

  it("does not try a failed one again for the same inputs", async () => {
    const state: State = { busy: false, inputs: "x", made: [], ok: false };
    const m = makers(state);
    await pass(m);
    await pass(m);
    expect(state.made).toEqual([COBALT.key]);
  });

  it("stops the maker running when a game starts", async () => {
    const state: State = { busy: false, inputs: "x", made: [], ok: true, hold: true };
    const m = makers(state);
    m.kick();
    for (let i = 0; i < 50 && state.made.length === 0; i++) {
      await new Promise((resolve) => setTimeout(resolve, 10));
    }
    await m.stop();
    expect(state.made).toEqual([COBALT.key]);
    expect(fs.existsSync(path.join(dir, "made.json"))).toBe(false);
  });
});

describe("the Brawl save as a snapshot holds it", () => {
  let dir: string;
  beforeEach(async () => {
    dir = await fs.promises.mkdtemp(path.join(os.tmpdir(), "snapshot-save-"));
  });
  afterEach(async () => {
    await fs.promises.rm(dir, { recursive: true, force: true });
  });

  async function save(edit: (b: Buffer) => void = () => undefined) {
    const b = Buffer.alloc(0xc680, 0x11);
    edit(b);
    await fs.promises.writeFile(path.join(dir, "autosv0.bin"), b);
    await fs.promises.writeFile(path.join(dir, "autosv1.bin"), b);
    return saveStamp(dir);
  }

  it("stays the same over what a session writes: counters, play time, online rules, padding, the checksum", async () => {
    await fs.promises.writeFile(path.join(dir, "collect.vff"), "album");
    const before = await save();
    const same = await save((b) => {
      b.writeUInt32BE(0x398, 0x2bc); // the boots
      b.writeUInt32BE(0x3b673, 0x2dc);
      b.writeUInt32BE(0x7c604, 0x800); // play time
      b[0x821] = 6; // the rules an online game set
      b.fill(0xcc, 0xc660, 0xc67c); // EmissaryRecomp's padding
      b.writeUInt32BE(0xf6f95114, 0xc67c); // the checksum
    });
    expect(same).toBe(before);
  });

  it("changes with a name tag, an option or the save's other files", async () => {
    await fs.promises.writeFile(path.join(dir, "collect.vff"), "album");
    const before = await save();
    expect(await save((b) => b.write("ｋ", 0x44b0, "utf16le"))).not.toBe(before);
    expect(await save((b) => (b[0x82c] = 0))).not.toBe(before); // a pad's rumble
    expect(await save()).toBe(before);
    await fs.promises.writeFile(path.join(dir, "collect.vff"), "album 2");
    expect(await save()).not.toBe(before);
  });

  it("is none without a save", async () => {
    expect(await saveStamp(path.join(dir, "nothing"))).toBe("none");
  });
});

describe("the settings a snapshot holds", () => {
  const dolphinIni = [
    "[General]",
    "ISOPaths = 1",
    "ISOPath0 = C:\\Games",
    "WirelessMac = 00:17:ab:fa:df:93",
    "[Core]",
    "MMU = False",
    "GFXBackend = D3D12",
    "SIDevice0 = 12",
    "[DSP]",
    "DSPHLE = True",
    "Volume = 100",
    "[Online]",
    "InputDelay = 1",
    "OfflineInputDelay = 0",
    "Music = True",
    "ChatWindow = 2 273 396 1375 972 0",
    "[Analytics]",
    "ID = abc",
  ].join("\r\n");

  it("leaves out the launcher's own settings, the chat window, the game list and what the maker sets itself", () => {
    const changed = dolphinIni
      .replace("InputDelay = 1", "InputDelay = 3")
      .replace("OfflineInputDelay = 0", "OfflineInputDelay = 2")
      .replace("ChatWindow = 2 273 396 1375 972 0", "ChatWindow = 2 10 10 800 600 1")
      .replace("ISOPath0 = C:\\Games", "ISOPath0 = D:\\Games")
      .replace("GFXBackend = D3D12", "GFXBackend = Vulkan")
      .replace("SIDevice0 = 12", "SIDevice0 = 6")
      .replace("Volume = 100", "Volume = 0")
      .replace("ID = abc", "ID = def");
    expect(snapshotSettings("Dolphin.ini", changed)).toBe(snapshotSettings("Dolphin.ini", dolphinIni));
  });

  it("keeps the engine's settings and the music switch", () => {
    const base = snapshotSettings("Dolphin.ini", dolphinIni);
    expect(snapshotSettings("Dolphin.ini", dolphinIni.replace("MMU = False", "MMU = True"))).not.toBe(base);
    expect(snapshotSettings("Dolphin.ini", dolphinIni.replace("DSPHLE = True", "DSPHLE = False"))).not.toBe(base);
    expect(snapshotSettings("Dolphin.ini", dolphinIni.replace("Music = True", "Music = False"))).not.toBe(base);
    expect(snapshotSettings("Dolphin.ini", `${dolphinIni}\n[Core]\nCPUCore = 0`)).not.toBe(base);
  });

  it("is the same in another order", () => {
    const lines = dolphinIni.split("\r\n");
    const reordered = [...lines.slice(4, 8), ...lines.slice(0, 4), ...lines.slice(8)].join("\n");
    expect(snapshotSettings("Dolphin.ini", reordered)).toBe(snapshotSettings("Dolphin.ini", dolphinIni));
  });

  it("keeps GFX.ini's copies to RAM, not how the game draws", () => {
    const gfx =
      "[Settings]\nInternalResolution = 4\n[Enhancements]\nPostProcessingShader = \n[Hacks]\nEFBToTextureEnable = False";
    const base = snapshotSettings("GFX.ini", gfx);
    expect(snapshotSettings("GFX.ini", gfx.replace("InternalResolution = 4", "InternalResolution = 2"))).toBe(base);
    expect(
      snapshotSettings("GFX.ini", gfx.replace("EFBToTextureEnable = False", "EFBToTextureEnable = True")),
    ).not.toBe(base);
  });
});

describe("the order snapshots are made in", () => {
  const t = (engine: "dolphin" | "emissary", key: string): SnapshotTarget => ({
    engine,
    key,
    name: key,
    card: "",
    boot: "",
  });
  const ids = (ts: SnapshotTarget[]) => ts.map((x) => `${x.engine}/${x.key}`);

  it("makes the last search's games first, the engine Play plays with first among them", () => {
    const targets = [
      t("dolphin", "Project+"),
      t("emissary", "Project+"),
      t("dolphin", "rex_"),
      t("emissary", "rex_"),
      t("dolphin", "Cobalt"),
      t("emissary", "Cobalt"),
      t("dolphin", "vBrawl"),
      t("emissary", "vBrawl"),
    ];
    expect(ids(orderSnapshotTargets(targets, ["Project+", "vBrawl", "Cobalt"], "emissary"))).toEqual([
      "emissary/Project+",
      "emissary/Cobalt",
      "emissary/vBrawl",
      "dolphin/Project+",
      "dolphin/Cobalt",
      "dolphin/vBrawl",
      "emissary/rex_",
      "dolphin/rex_",
    ]);
  });

  it("keeps the given order with no search and Dolphin playing", () => {
    const targets = [t("dolphin", "Project+"), t("dolphin", "rex_"), t("dolphin", "Cobalt")];
    expect(ids(orderSnapshotTargets(targets, [], "dolphin"))).toEqual(ids(targets));
  });
});
