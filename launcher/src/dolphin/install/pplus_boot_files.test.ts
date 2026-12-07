import crypto, { randomBytes } from "crypto";
import fs from "fs";
import os from "os";
import path from "path";
import { pathToFileURL } from "url";
import { afterEach, beforeEach, describe, expect, it } from "vitest";

import { withLocalFiles } from "../brawlback/local_fetch";
import type { ZipSource } from "../brawlback/testing";
import { makeZip } from "../brawlback/testing";
import type { PPlusBootFiles } from "./pplus_boot_files";
import { installProjectPlusBootFiles, missingProjectPlusBootFiles, saveTemplateDigest } from "./pplus_boot_files";
import type { PPlusRelease, PPlusTarget } from "./pplus_release";
import { launcherDolPath, netplaySaveStore, PPLUS_LAUNCHER_DOL_ENTRIES, readMarker } from "./pplus_release";

const sha256 = (data: Buffer) => crypto.createHash("sha256").update(data).digest("hex");

describe("Project+'s files a mod needs, read out of its release zip", () => {
  let dir: string;
  let target: PPlusTarget;
  let release: PPlusRelease;
  let pinned: PPlusBootFiles;
  let ranges: string[];
  let fetchFn: typeof fetch;
  const netplay = randomBytes(40_000);
  const offline = randomBytes(41_000);
  const save = {
    "title/00010000/52534245/data/advsv0.bin": randomBytes(9_000),
    "title/00010000/52534245/content/title.tmd": randomBytes(500),
    "title/00000001/00000002/data/setting.txt": Buffer.from("AREA=USA\n"),
  };
  const card = randomBytes(3_000_000);

  beforeEach(async () => {
    dir = await fs.promises.mkdtemp(path.join(os.tmpdir(), "pplus-boot-"));
    const files: ZipSource[] = [
      { name: "user/Wii/sd.raw", data: card, store: true },
      { name: PPLUS_LAUNCHER_DOL_ENTRIES[0], data: netplay },
      { name: PPLUS_LAUNCHER_DOL_ENTRIES[1], data: offline },
      ...Object.entries(save).map(([name, data]) => ({ name: `Sys/NetplaySave/${name}`, data })),
    ];
    const zip = makeZip(files);
    const zipFile = path.join(dir, "release.zip");
    await fs.promises.writeFile(zipFile, zip);
    release = { version: "v9.9", url: pathToFileURL(zipFile).toString(), size: zip.length, sha256: sha256(zip) };
    const lines = Object.entries(save)
      .map(([name, data]) => `${name}=${sha256(data)}\n`)
      .sort()
      .join("");
    pinned = {
      launchers: { [PPLUS_LAUNCHER_DOL_ENTRIES[0]]: sha256(netplay), [PPLUS_LAUNCHER_DOL_ENTRIES[1]]: sha256(offline) },
      saveTemplate: crypto.createHash("sha256").update(lines).digest("hex"),
    };
    target = {
      userFolder: path.join(dir, "User"),
      storeDir: path.join(dir, "pplus"),
      downloadDir: path.join(dir, "pplus", "downloads"),
    };
    ranges = [];
    const local = withLocalFiles(fetch);
    fetchFn = ((input: Parameters<typeof fetch>[0], init?: Parameters<typeof fetch>[1]) => {
      ranges.push(new Headers(init?.headers).get("range") ?? "");
      return local(input, init);
    }) as typeof fetch;
  });

  afterEach(async () => {
    await fs.promises.rm(dir, { recursive: true, force: true });
  });

  it("gets the launcher files and the save template, not the card, and marks the release", async () => {
    expect(await missingProjectPlusBootFiles(target, release)).toEqual([
      "Launcher/Project+ Netplay Launcher.dol",
      "Launcher/Project+ Offline Launcher.dol",
      "NetplaySave",
    ]);
    const progress: [number, number][] = [];
    const result = await installProjectPlusBootFiles({
      target,
      release,
      pinned,
      fetch: fetchFn,
      onProgress: (current, total) => progress.push([current, total]),
    });
    expect(result).toBe("installed");
    expect(await fs.promises.readFile(launcherDolPath(target.userFolder, PPLUS_LAUNCHER_DOL_ENTRIES[0]))).toEqual(
      netplay,
    );
    expect(await fs.promises.readFile(launcherDolPath(target.userFolder, PPLUS_LAUNCHER_DOL_ENTRIES[1]))).toEqual(
      offline,
    );
    expect(await saveTemplateDigest(netplaySaveStore(target.storeDir))).toBe(pinned.saveTemplate);
    expect(await readMarker(target.storeDir)).toMatchObject({ version: "v9.9", sha256: release.sha256 });
    expect(fs.existsSync(path.join(target.userFolder, "Wii", "sd.raw"))).toBe(false);
    // Only Range requests, none of them over the card's bytes.
    expect(ranges.every((r) => /^bytes=\d+-\d+$/.test(r))).toBe(true);
    const read = ranges.slice(2).reduce((sum, r) => {
      const [, from, to] = /^bytes=(\d+)-(\d+)$/.exec(r)!.map(Number);
      return sum + (to - from + 1);
    }, 0);
    expect(read).toBeLessThan(card.length);
    expect(progress[progress.length - 1][0]).toBe(progress[progress.length - 1][1]);
    expect(await missingProjectPlusBootFiles(target, release)).toEqual([]);
    expect(await installProjectPlusBootFiles({ target, release, pinned, fetch: fetchFn })).toBe("present");
    // Nothing left behind of the staging.
    expect(fs.readdirSync(target.downloadDir)).toEqual([]);
  });

  it("keeps a launcher file that is there and gets only what is missing", async () => {
    const kept = launcherDolPath(target.userFolder, PPLUS_LAUNCHER_DOL_ENTRIES[0]);
    await fs.promises.mkdir(path.dirname(kept), { recursive: true });
    await fs.promises.writeFile(kept, "the player's own");
    await installProjectPlusBootFiles({ target, release, pinned, fetch: fetchFn });
    expect(await fs.promises.readFile(kept, "utf8")).toBe("the player's own");
    expect(fs.existsSync(launcherDolPath(target.userFolder, PPLUS_LAUNCHER_DOL_ENTRIES[1]))).toBe(true);
  });

  it("refuses files that are not the release's and puts nothing in place", async () => {
    const wrong = { ...pinned, launchers: { ...pinned.launchers, [PPLUS_LAUNCHER_DOL_ENTRIES[0]]: "0".repeat(64) } };
    await expect(installProjectPlusBootFiles({ target, release, pinned: wrong, fetch: fetchFn })).rejects.toThrow(
      /is not the release's/,
    );
    expect(fs.existsSync(launcherDolPath(target.userFolder, PPLUS_LAUNCHER_DOL_ENTRIES[0]))).toBe(false);
    expect(fs.existsSync(netplaySaveStore(target.storeDir))).toBe(false);
    expect(await readMarker(target.storeDir)).toBeNull();

    await expect(
      installProjectPlusBootFiles({
        target,
        release,
        pinned: { ...pinned, saveTemplate: "0".repeat(64) },
        fetch: fetchFn,
      }),
    ).rejects.toThrow(/save template/);
    expect(fs.existsSync(netplaySaveStore(target.storeDir))).toBe(false);
  });

  it("refuses a download of another size than the release's", async () => {
    await expect(
      installProjectPlusBootFiles({ target, release: { ...release, size: release.size + 1 }, pinned, fetch: fetchFn }),
    ).rejects.toThrow(/bytes, not/);
  });
});
