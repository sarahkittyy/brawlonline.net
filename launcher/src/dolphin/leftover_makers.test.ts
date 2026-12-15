import fs from "fs";
import os from "os";
import path from "path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";

import { deleteOversizedLogs, leftoverMakers, parsePs } from "./leftover_makers";

describe("leftover snapshot makers", () => {
  const netplay = path.resolve("/home/p/.config/Brawl Online/netplay");
  const dolphinMaker = path.join(netplay, "snapshot-maker");
  const emissaryMaker = path.join(netplay, "emissary-recomp", "snapshot-maker");
  const folders = [dolphinMaker, emissaryMaker];

  it("finds the recomp's and Dolphin's makers, and nothing else", () => {
    const processes = [
      { pid: 10, command: `${path.join(emissaryMaker, "program", "WiiCompiled")} ` },
      { pid: 11, command: `/opt/dolphin/dolphin-emu -u ${path.join(dolphinMaker, "User")} -b` },
      // The player's own game, its Dolphin, and folders that only start alike.
      { pid: 12, command: `${path.join(netplay, "emissary-recomp", "program", "WiiCompiled")} ` },
      { pid: 13, command: `/opt/dolphin/dolphin-emu -u ${path.join(netplay, "User")}` },
      { pid: 14, command: `/usr/bin/cat ${dolphinMaker}-old/x` },
      { pid: 15, command: `/usr/bin/vim ${path.join(emissaryMaker, "UserData", "Config.toml")}` },
    ];
    expect(leftoverMakers(processes, folders, 99).map((p) => p.pid)).toEqual([10, 11, 15]);
    expect(leftoverMakers(processes, folders, 10).map((p) => p.pid)).toEqual([11, 15]);
  });

  it("reads ps output", () => {
    expect(parsePs("  123 /Applications/x y/Emissary --flag\n4 /bin/zsh\n\n")).toEqual([
      { pid: 123, command: "/Applications/x y/Emissary --flag" },
      { pid: 4, command: "/bin/zsh" },
    ]);
  });
});

describe("oversized logs", () => {
  let root: string;
  beforeEach(() => {
    root = fs.mkdtempSync(path.join(os.tmpdir(), "leftover-logs-"));
  });
  afterEach(() => {
    fs.rmSync(root, { recursive: true, force: true });
  });

  const file = (rel: string, size: number, mtimeMs?: number) => {
    const p = path.join(root, rel);
    fs.mkdirSync(path.dirname(p), { recursive: true });
    fs.writeFileSync(p, "");
    fs.truncateSync(p, size);
    if (mtimeMs !== undefined) {
      fs.utimesSync(p, mtimeMs / 1000, mtimeMs / 1000);
    }
    return p;
  };

  it("deletes the files over the limit in Logs and its run folders, the player's only when not just written", async () => {
    const now = Date.now();
    const old = now - 10 * 60_000;
    const makerBig = file("maker/Logs/brawl_1_pid2/console.log", 2000, now);
    const makerSmall = file("maker/Logs/brawl_3_pid4/console.log", 1000, old);
    const ownBig = file("own/Logs/brawl_5_pid6/console.log", 5000, old);
    const ownBusy = file("own/Logs/brawl_7_pid8/console.log", 5000, now);
    const flat = file("own/Logs/old.log", 3000, old);
    const deep = file("maker/Logs/brawl_1_pid2/sub/deeper.log", 9000, old);
    const lines: string[] = [];
    const freed = await deleteOversizedLogs(
      [
        { folder: path.join(root, "maker", "Logs"), own: false },
        { folder: path.join(root, "own", "Logs"), own: true },
        { folder: path.join(root, "missing", "Logs"), own: true },
      ],
      (m) => lines.push(m),
      1000,
      now,
    );
    expect(freed).toBe(2000 + 5000 + 3000);
    expect(fs.existsSync(makerBig)).toBe(false);
    expect(fs.existsSync(ownBig)).toBe(false);
    expect(fs.existsSync(flat)).toBe(false);
    expect(fs.existsSync(makerSmall)).toBe(true);
    expect(fs.existsSync(ownBusy)).toBe(true);
    expect(fs.existsSync(deep)).toBe(true);
    expect(lines).toHaveLength(3);
  });
});
