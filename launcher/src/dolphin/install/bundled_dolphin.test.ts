import fs from "fs";
import os from "os";
import path from "path";
import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";

import type { DolphinBundleManifest } from "./bundled_dolphin";
import {
  bundledDolphinSource,
  bundleTotals,
  inOneDriveFolder,
  installBundledDolphin,
  isOtherReleaseDolphin,
  otherReleaseDolphinMessage,
  PROGRESS_BYTES_PER_FILE,
  readDolphinManifest,
} from "./bundled_dolphin";
import { DiskSpaceError } from "./disk_space";

let root: string;
let n = 0;
let dest: string;

beforeAll(async () => {
  root = await fs.promises.mkdtemp(path.join(os.tmpdir(), "bundled-dolphin-"));
});

afterAll(async () => {
  await fs.promises.rm(root, { recursive: true, force: true });
});

beforeEach(() => {
  n += 1;
  dest = path.join(root, `user-${n}`, "netplay");
});

/** Writes a bundle like .github/scripts/dolphin-manifest.sh makes. */
async function makeBundle(version: string, files: Record<string, string>): Promise<string> {
  const dir = path.join(root, `bundle-${n}-${version}`);
  let size = 0;
  for (const [rel, content] of Object.entries(files)) {
    const p = path.join(dir, ...rel.split("/"));
    await fs.promises.mkdir(path.dirname(p), { recursive: true });
    await fs.promises.writeFile(p, content);
    size += Buffer.byteLength(content);
  }
  const entries = [...new Set(Object.keys(files).map((f) => f.split("/")[0]))].sort();
  const manifest: DolphinBundleManifest = {
    version,
    executable: "Dolphin.exe",
    entries,
    files: Object.keys(files).length,
    size,
  };
  await fs.promises.writeFile(path.join(dir, "dolphin.json"), JSON.stringify(manifest));
  return dir;
}

const read = (...p: string[]) => fs.promises.readFile(path.join(dest, ...p), "utf8");

describe("installBundledDolphin", () => {
  it("installs the bundle and its manifest, then does nothing for the same version", async () => {
    const src = await makeBundle("0.1.1", { "Dolphin.exe": "exe-1", "Sys/GameSettings/RSBE01.ini": "ini-1" });
    const progress: [number, number][] = [];
    const first = await installBundledDolphin({
      sourceDir: src,
      destDir: dest,
      onProgress: (c, t) => progress.push([c, t]),
    });
    expect(first.action).toBe("installed");
    expect(await read("Dolphin.exe")).toBe("exe-1");
    expect(await read("Sys", "GameSettings", "RSBE01.ini")).toBe("ini-1");
    expect((await readDolphinManifest(dest))?.version).toBe("0.1.1");
    // Bytes plus a fixed share per file, monotonic up to the total.
    const total = 10 + 2 * PROGRESS_BYTES_PER_FILE;
    expect(progress[0]).toEqual([0, total]);
    expect(progress[progress.length - 1]).toEqual([total, total]);
    progress.forEach(([c, t], i) => {
      expect(t).toBe(total);
      expect(c).toBeGreaterThanOrEqual(i > 0 ? progress[i - 1][0] : 0);
    });

    progress.length = 0;
    const second = await installBundledDolphin({
      sourceDir: src,
      destDir: dest,
      onProgress: (c, t) => progress.push([c, t]),
    });
    expect(second.action).toBe("unchanged");
    expect(progress).toEqual([]);
  });

  it("updates to a new version, removing old files but keeping the user's data", async () => {
    const v1 = await makeBundle("0.1.1", { "Dolphin.exe": "exe-1", "Sys/old.txt": "old", "Old.dll": "dll" });
    await installBundledDolphin({ sourceDir: v1, destDir: dest });
    // What the user and the launcher keep in the install folder.
    await fs.promises.mkdir(path.join(dest, "User", "Wii"), { recursive: true });
    await fs.promises.writeFile(path.join(dest, "User", "Wii", "sd.raw"), "card");
    await fs.promises.mkdir(path.join(dest, "pplus", "NetplaySave"), { recursive: true });
    await fs.promises.mkdir(path.join(dest, "pponline-sd"), { recursive: true });
    await fs.promises.writeFile(path.join(dest, "pponline-sd", "sd.raw"), "patched");
    await fs.promises.mkdir(path.join(dest, "Sys", "NetplaySave"), { recursive: true });

    const v2 = await makeBundle("0.1.2", { "Dolphin.exe": "exe-2", "Sys/new.txt": "new" });
    const result = await installBundledDolphin({ sourceDir: v2, destDir: dest });
    expect(result.action).toBe("installed");
    expect(await read("Dolphin.exe")).toBe("exe-2");
    expect(await read("Sys", "new.txt")).toBe("new");
    expect(fs.existsSync(path.join(dest, "Sys", "old.txt"))).toBe(false);
    expect(fs.existsSync(path.join(dest, "Old.dll"))).toBe(false);
    // Sys was replaced (the save template now lives in <User>/NetplaySave, see ensureNetplaySave).
    expect(fs.existsSync(path.join(dest, "Sys", "NetplaySave"))).toBe(false);
    expect(await read("User", "Wii", "sd.raw")).toBe("card");
    expect(await read("pponline-sd", "sd.raw")).toBe("patched");
    expect(fs.existsSync(path.join(dest, "pplus", "NetplaySave"))).toBe(true);
    expect((await readDolphinManifest(dest))?.version).toBe("0.1.2");
  });

  it("redoes an interrupted install (no manifest written)", async () => {
    const src = await makeBundle("0.1.3", { "Dolphin.exe": "exe-3" });
    await fs.promises.mkdir(dest, { recursive: true });
    await fs.promises.writeFile(path.join(dest, "Dolphin.exe"), "half");
    expect((await installBundledDolphin({ sourceDir: src, destDir: dest })).action).toBe("installed");
    expect(await read("Dolphin.exe")).toBe("exe-3");
  });

  it("installs the same version again when a file went missing or changed size", async () => {
    const src = await makeBundle("0.1.5", {
      "Dolphin.exe": "exe-5",
      "Sys/Rollback/gp-v22.json": "{}",
      "Sys/GameSettings/RSBE01.ini": "ini-5",
    });
    await installBundledDolphin({ sourceDir: src, destDir: dest });
    // Extra files (a user's own) do not count.
    await fs.promises.writeFile(path.join(dest, "Sys", "extra.txt"), "mine");
    expect((await installBundledDolphin({ sourceDir: src, destDir: dest })).action).toBe("unchanged");

    await fs.promises.rm(path.join(dest, "Sys", "Rollback", "gp-v22.json"));
    const logs: string[] = [];
    const again = await installBundledDolphin({ sourceDir: src, destDir: dest, log: (m) => logs.push(m) });
    expect(again.action).toBe("installed");
    expect(await read("Sys", "Rollback", "gp-v22.json")).toBe("{}");
    expect(logs[0]).toContain(path.join("Sys", "Rollback", "gp-v22.json"));

    await fs.promises.writeFile(path.join(dest, "Sys", "GameSettings", "RSBE01.ini"), "ini");
    expect((await installBundledDolphin({ sourceDir: src, destDir: dest })).action).toBe("installed");
    expect(await read("Sys", "GameSettings", "RSBE01.ini")).toBe("ini-5");
  });

  it("refuses a bundle short of its manifest's files and keeps a complete install of its version", async () => {
    // Bug report #111: an update that did not finish left the launcher's bundle without
    // Sys/Rollback/gp-v23.json; installing it copied the gap, and every match failed to start.
    const files = { "Dolphin.exe": "exe-10", "Sys/Rollback/gp-v23.json": "{}", "Sys/a.ini": "ini" };
    const src = await makeBundle("0.1.10", files);
    expect(await bundleTotals(src, ["Dolphin.exe", "Sys"])).toEqual({ files: 3, size: 11 });
    await installBundledDolphin({ sourceDir: src, destDir: dest });

    await fs.promises.rm(path.join(src, "Sys", "Rollback", "gp-v23.json"));
    const logs: string[] = [];
    // The installed copy is whole: it stays and plays.
    expect((await installBundledDolphin({ sourceDir: src, destDir: dest, log: (m) => logs.push(m) })).action).toBe(
      "unchanged",
    );
    expect(logs.join(" ")).toContain("2 of 3 files");

    // The installed copy lacks it too (installed from the short bundle): no install, the error says
    // to reinstall the launcher, and nothing of the install folder is touched.
    await fs.promises.rm(path.join(dest, "Sys", "Rollback", "gp-v23.json"));
    await expect(installBundledDolphin({ sourceDir: src, destDir: dest })).rejects.toThrow(
      /copy of Dolphin 0\.1\.10 is incomplete \(2 of its 3 files\).*install it over this one/,
    );
    expect(await read("Dolphin.exe")).toBe("exe-10");
    expect((await readDolphinManifest(dest))?.version).toBe("0.1.10");

    // A short bundle of a new version is never installed over an older build either.
    const v2 = await makeBundle("0.1.11", { "Dolphin.exe": "exe-11", "Sys/a.ini": "ini-11" });
    await fs.promises.writeFile(path.join(v2, "Sys", "a.ini"), "i");
    await expect(installBundledDolphin({ sourceDir: v2, destDir: dest })).rejects.toThrow(/is incomplete/);
    expect(await read("Dolphin.exe")).toBe("exe-10");

    // Extra files in the bundle (macOS signing adds some) are fine.
    const v3 = await makeBundle("0.1.12", { "Dolphin.exe": "exe-12", "Sys/a.ini": "ini-12" });
    await fs.promises.writeFile(path.join(v3, "Sys", "_CodeSignature"), "x");
    expect((await installBundledDolphin({ sourceDir: v3, destDir: dest })).action).toBe("installed");
  });

  it("names the antivirus when the bundle lost its Dolphin executable or Windows refuses to copy a file", async () => {
    // Bug report #205: copying Dolphin.exe failed with UNKNOWN (Windows' "contains a virus"), then
    // the bundle had 1069 of 1070 files, short by Dolphin.exe, and installing the launcher again
    // did not bring it back.
    const src = await makeBundle("0.1.13", { "Dolphin.exe": "exe-13", "Sys/a.ini": "ini" });
    const refused = Object.assign(new Error("UNKNOWN: unknown error, copyfile"), { code: "UNKNOWN" });
    const copyFile = vi.spyOn(fs.promises, "copyFile").mockRejectedValueOnce(refused);
    try {
      await expect(installBundledDolphin({ sourceDir: src, destDir: dest, platform: "win32" })).rejects.toThrow(
        /Windows refused to copy .*Dolphin\.exe: an antivirus.*\(UNKNOWN: unknown error, copyfile\)/,
      );
    } finally {
      copyFile.mockRestore();
    }

    await fs.promises.rm(path.join(src, "Dolphin.exe"));
    const logs: string[] = [];
    const install = installBundledDolphin({
      sourceDir: src,
      destDir: dest,
      platform: "win32",
      log: (m) => logs.push(m),
    });
    await expect(install).rejects.toThrow(
      /Your antivirus removed Dolphin\.exe .* Dolphin 0\.1\.13.*Protection history/,
    );
    expect(logs.join(" ")).toContain("lacks Dolphin.exe");
    // Another missing file is still an update that did not finish.
    await fs.promises.writeFile(path.join(src, "Dolphin.exe"), "exe-13");
    await fs.promises.rm(path.join(src, "Sys", "a.ini"));
    await expect(installBundledDolphin({ sourceDir: src, destDir: dest, platform: "win32" })).rejects.toThrow(
      /is incomplete \(1 of its 2 files\)/,
    );
  });

  it("updates while another program holds the old Dolphin.exe open, and deletes it on a later start", async () => {
    // prod 2026-10-13: Node opens files sharing delete, like the scanners and overlays that hold an
    // exe open; on Windows, deleting it in place left the name taken and every install failing.
    const v1 = await makeBundle("0.1.6", { "Dolphin.exe": "exe-6", "Sys/a.txt": "a" });
    await installBundledDolphin({ sourceDir: v1, destDir: dest });
    const v2 = await makeBundle("0.1.7", { "Dolphin.exe": "exe-7", "Sys/a.txt": "b" });
    const held = await fs.promises.open(path.join(dest, "Dolphin.exe"), "r");
    try {
      expect((await installBundledDolphin({ sourceDir: v2, destDir: dest })).action).toBe("installed");
      expect(await read("Dolphin.exe")).toBe("exe-7");
      expect(await read("Sys", "a.txt")).toBe("b");
      expect((await installBundledDolphin({ sourceDir: v2, destDir: dest })).action).toBe("unchanged");
    } finally {
      await held.close();
    }
    expect((await installBundledDolphin({ sourceDir: v2, destDir: dest })).action).toBe("unchanged");
    expect(fs.existsSync(path.join(dest, ".old-dolphin"))).toBe(false);
  });

  it.runIf(process.platform === "win32")(
    "says another program has Dolphin open when an old file cannot be moved or deleted",
    async () => {
      const v1 = await makeBundle("0.1.8", { "Dolphin.exe": "exe-8" });
      await installBundledDolphin({ sourceDir: v1, destDir: dest });
      const v2 = await makeBundle("0.1.9", { "Dolphin.exe": "exe-9" });
      // Deleted while held open: the name stays taken until the handle closes.
      const held = await fs.promises.open(path.join(dest, "Dolphin.exe"), "r");
      try {
        await fs.promises.rm(path.join(dest, "Dolphin.exe"));
        await fs.promises.rm(path.join(dest, "dolphin.json"));
        await expect(installBundledDolphin({ sourceDir: v2, destDir: dest })).rejects.toThrow(
          /another program still has the old Dolphin open/,
        );
      } finally {
        await held.close();
      }
      expect((await installBundledDolphin({ sourceDir: v2, destDir: dest })).action).toBe("installed");
      expect(await read("Dolphin.exe")).toBe("exe-9");
    },
    30_000,
  );

  it("refuses a bundle of another version than the launcher's, keeping a whole install of its own", async () => {
    // Bug report #326: launcher 0.2.8, installed in a OneDrive folder, still had the bundle of
    // 0.1.129 (plus the new files of 0.2.8), so it installed a Dolphin the server refused.
    const old = await makeBundle("0.1.129", { "Dolphin.exe": "exe-129", "Sys/a.ini": "ini" });
    await installBundledDolphin({ sourceDir: old, destDir: dest });
    const logs: string[] = [];
    await expect(
      installBundledDolphin({ sourceDir: old, destDir: dest, launcherVersion: "0.2.8", log: (m) => logs.push(m) }),
    ).rejects.toThrow(/copy of Dolphin is from version 0\.1\.129, not 0\.2\.8.*install it over this one/);
    expect(logs.join(" ")).toContain("is 0.1.129, not the launcher's 0.2.8");
    expect(await read("Dolphin.exe")).toBe("exe-129");

    // In a OneDrive folder, the error says to install outside it.
    const oneDrive = path.join(root, `od-${n}`, "OneDrive", "Desktop", "Brawl Online", "resources", "dolphin");
    await fs.promises.mkdir(path.dirname(oneDrive), { recursive: true });
    await fs.promises.cp(old, oneDrive, { recursive: true });
    await expect(
      installBundledDolphin({ sourceDir: oneDrive, destDir: dest, launcherVersion: "0.2.8" }),
    ).rejects.toThrow(/Choose a folder outside OneDrive: .*Brawl Online is in one/);
    expect(inOneDriveFolder("C:\\Users\\a\\OneDrive - Contoso\\Desktop\\x")).toBe(true);
    expect(inOneDriveFolder("C:\\Users\\a\\AppData\\Local\\Programs\\Brawl Online\\resources\\dolphin")).toBe(false);

    // The launcher's own version installs; a staging build's pre-release of it counts as its own.
    const own = await makeBundle("0.2.8", { "Dolphin.exe": "exe-208", "Sys/a.ini": "ini" });
    expect((await installBundledDolphin({ sourceDir: own, destDir: dest, launcherVersion: "0.2.8" })).action).toBe(
      "installed",
    );
    const staging = await makeBundle("0.1.0-staging.abcdef1234", { "Dolphin.exe": "exe-s" });
    const stagingDest = path.join(dest, "..", "staging");
    expect(
      (await installBundledDolphin({ sourceDir: staging, destDir: stagingDest, launcherVersion: "0.1.0" })).action,
    ).toBe("installed");

    // An old bundle after that (OneDrive put the old files back) keeps the whole install of 0.2.8.
    const kept = await installBundledDolphin({ sourceDir: old, destDir: dest, launcherVersion: "0.2.8" });
    expect(kept).toMatchObject({ action: "unchanged", manifest: { version: "0.2.8" } });
    expect(await read("Dolphin.exe")).toBe("exe-208");
  });

  it("refuses a bundle without a manifest or with an entry that would replace user data", async () => {
    const empty = path.join(root, `empty-${n}`);
    await fs.promises.mkdir(empty, { recursive: true });
    await expect(installBundledDolphin({ sourceDir: empty, destDir: dest })).rejects.toThrow(/Reinstall the launcher/);

    const bad = await makeBundle("0.1.4", { "Dolphin.exe": "x", "User/evil": "x" });
    await expect(installBundledDolphin({ sourceDir: bad, destDir: dest })).rejects.toThrow(/Bad entry/);
  });

  it("refuses to copy without room for the build, and installs it once there is room", async () => {
    const src = await makeBundle("0.1.5", { "Dolphin.exe": "exe-5", "Sys/a.ini": "ini" });
    const asked: string[] = [];
    const full = async (dir: string) => {
      asked.push(dir);
      return 50 * 1024 * 1024;
    };
    const err = await installBundledDolphin({ sourceDir: src, destDir: dest, freeBytes: full }).catch((e) => e);
    expect(err).toBeInstanceOf(DiskSpaceError);
    expect(err.message).toMatch(/^Not enough disk space on .+ for Dolphin: \d+ MB needed, 52 MB free\. /);
    expect(asked).toEqual([dest]);
    expect(fs.existsSync(path.join(dest, "Dolphin.exe"))).toBe(false);
    expect(await readDolphinManifest(dest)).toBeNull();

    const roomy = async () => 10 * 1024 * 1024 * 1024;
    expect((await installBundledDolphin({ sourceDir: src, destDir: dest, freeBytes: roomy })).action).toBe("installed");
    expect(await read("Dolphin.exe")).toBe("exe-5");
  });
});

describe("bundledDolphinSource", () => {
  it("uses resources/dolphin when packaged, PPO_BUNDLED_DOLPHIN if set, and nothing in development", () => {
    const resourcesPath = path.resolve("/app/resources");
    expect(bundledDolphinSource({ env: {}, isPackaged: true, resourcesPath })).toBe(
      path.join(resourcesPath, "dolphin"),
    );
    expect(bundledDolphinSource({ env: {}, isPackaged: false, resourcesPath })).toBeNull();
    expect(bundledDolphinSource({ env: { PPO_BUNDLED_DOLPHIN: " /b " }, isPackaged: false, resourcesPath })).toBe("/b");
  });
});

describe("isOtherReleaseDolphin", () => {
  // Bug report #448: launcher 0.2.30 whose update left the Dolphin of 0.2.26 in its bundle.
  it("judges the semver --version printed against the launcher's release", () => {
    expect(isOtherReleaseDolphin("0.2.26", "0.2.30")).toBe(true);
    expect(isOtherReleaseDolphin("0.2.30", "0.2.30")).toBe(false);
    expect(isOtherReleaseDolphin("0.2.30", "0.2.30-staging.abc")).toBe(false);
    expect(isOtherReleaseDolphin("0.2.31", "0.2.30")).toBe(true);
  });

  it("does not judge a version without a semver, or none", () => {
    expect(isOtherReleaseDolphin("Project+ Dolphin 2332460493", "0.2.30")).toBe(false);
    expect(isOtherReleaseDolphin(undefined, "0.2.30")).toBe(false);
  });

  it("tells the player to install the launcher over the folder it is in", () => {
    const source = path.join(path.resolve("/games/Brawl Online"), "resources", "dolphin");
    const message = otherReleaseDolphinMessage(source, "0.2.26", "0.2.30");
    expect(message).toContain("version 0.2.26, not 0.2.30");
    expect(message).toContain(path.resolve("/games/Brawl Online"));
    expect(message).not.toContain("OneDrive");
  });
});
