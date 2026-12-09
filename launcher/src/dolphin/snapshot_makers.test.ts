import fs from "fs";
import os from "os";
import path from "path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";

import type { SnapshotTarget } from "./snapshot_makers";
import { orderSnapshotTargets, snapshotKeyFile, SnapshotMakers } from "./snapshot_makers";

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

  function makers(state: { busy: boolean; inputs: string; made: string[]; ok: boolean; hold?: boolean }) {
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
    const state = { busy: false, inputs: "save 1", made: [] as string[], ok: true };
    const m = makers(state);
    await pass(m);
    await pass(m);
    expect(state.made).toEqual([COBALT.key]);
    state.inputs = "save 2";
    await pass(m);
    expect(state.made).toEqual([COBALT.key, COBALT.key]);
  });

  it("makes nothing while a game runs", async () => {
    const state = { busy: true, inputs: "x", made: [] as string[], ok: true };
    await pass(makers(state));
    expect(state.made).toEqual([]);
  });

  it("does not try a failed one again for the same inputs", async () => {
    const state = { busy: false, inputs: "x", made: [] as string[], ok: false };
    const m = makers(state);
    await pass(m);
    await pass(m);
    expect(state.made).toEqual([COBALT.key]);
  });

  it("stops the maker running when a game starts", async () => {
    const state = { busy: false, inputs: "x", made: [] as string[], ok: true, hold: true };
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
