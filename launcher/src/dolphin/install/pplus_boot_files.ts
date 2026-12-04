// What a mod of Project+ needs of P+'s release when the client is switched to it (the logo's menu;
// docs/design/pplus-mods.md §8): P+'s two launcher DOLs (a P+Ex build, Cobalt, boots from P+'s Netplay
// Launcher) and the Brawl save template, not P+'s 2 GB card. They are read out of the pinned release
// zip by Range requests (about 17 MB of its 1.85 GB) and checked against the hashes pinned below,
// since the whole zip's sha256 can't be checked without downloading it. They land where the full
// install puts them (pplus_release.ts), so switching to Project+ later only adds its card.
//
// SPDX-License-Identifier: GPL-3.0-or-later

import crypto from "crypto";
import fs from "fs";
import path from "path";

import type { RemoteZip } from "../brawlback/remote_zip";
import { downloadBytes, extractRemoteEntries, openRemoteZip } from "../brawlback/remote_zip";
import type { PPlusRelease, PPlusTarget } from "./pplus_release";
import {
  launcherDolPath,
  NETPLAY_SAVE_DIR,
  netplaySaveStore,
  PPLUS_LAUNCHER_DOL_ENTRIES,
  PPLUS_NETPLAY_SAVE_PREFIX,
  PPLUS_RELEASE,
  readMarker,
} from "./pplus_release";

/** The files of a release a mod needs, by their SHA-256. */
export type PPlusBootFiles = {
  /** Each launcher DOL's (its entry in the zip). */
  launchers: Record<string, string>;
  /** The save template's: the SHA-256 of its `<path>=<sha256>\n` lines, sorted (saveTemplateDigest). */
  saveTemplate: string;
};

/** Project+ v3.2.1's (PPLUS_RELEASE). A new release pinned there pins its own here. */
export const PPLUS_BOOT_FILES: Readonly<Record<string, PPlusBootFiles>> = {
  "v3.2.1": {
    launchers: {
      "user/Launcher/Project+ Netplay Launcher.dol": "74a0decf1595725928c8830bddc17207669323883112640b0e25e9f2da95c0da",
      "user/Launcher/Project+ Offline Launcher.dol": "db143a7592a7233664af19492074f560df1f5c2f21fb3fae3c19ab5702377205",
    },
    saveTemplate: "724d4a26c4fa6854a092f90c60454a7218374b1c1e11ef61dba005afd13070db",
  },
};

const MARKER_NAME = "pplus.json";

const exists = (p: string) =>
  fs.promises.access(p).then(
    () => true,
    () => false,
  );

const sha256File = async (file: string) =>
  crypto
    .createHash("sha256")
    .update(await fs.promises.readFile(file))
    .digest("hex");

/** The digest PPLUS_BOOT_FILES pins of a save template folder: its files' `<path>=<sha256>` lines, sorted. */
export async function saveTemplateDigest(folder: string): Promise<string> {
  const lines: string[] = [];
  const walk = async (dir: string, rel: string): Promise<void> => {
    for (const entry of await fs.promises.readdir(dir, { withFileTypes: true })) {
      const at = path.join(dir, entry.name);
      const name = rel ? `${rel}/${entry.name}` : entry.name;
      if (entry.isDirectory()) {
        await walk(at, name);
      } else {
        lines.push(`${name}=${await sha256File(at)}\n`);
      }
    }
  };
  await walk(folder, "");
  lines.sort();
  return crypto.createHash("sha256").update(lines.join("")).digest("hex");
}

/** What of the boot files is missing for `release` (empty: nothing to download). */
export async function missingProjectPlusBootFiles(target: PPlusTarget, release = PPLUS_RELEASE): Promise<string[]> {
  const missing: string[] = [];
  for (const entry of PPLUS_LAUNCHER_DOL_ENTRIES) {
    if (!(await exists(launcherDolPath(target.userFolder, entry)))) {
      missing.push(`Launcher/${path.posix.basename(entry)}`);
    }
  }
  const marker = await readMarker(target.storeDir);
  if (!marker || marker.version !== release.version || !(await exists(netplaySaveStore(target.storeDir)))) {
    missing.push(NETPLAY_SAVE_DIR);
  }
  return missing;
}

/**
 * Gets the launcher DOLs that are missing and the save template (always: it is ours) out of the release zip, each
 * checked against PPLUS_BOOT_FILES before it is put in place, and writes the release's marker. `onProgress`
 * counts packed bytes downloaded.
 */
export async function installProjectPlusBootFiles({
  target,
  release = PPLUS_RELEASE,
  pinned = PPLUS_BOOT_FILES[release.version],
  onProgress,
  log = () => undefined,
  fetch: fetchFn,
  signal,
}: {
  target: PPlusTarget;
  release?: PPlusRelease;
  /** Test hook: the hashes to check against. */
  pinned?: PPlusBootFiles;
  onProgress?: (current: number, total: number) => void;
  log?: (message: string) => void;
  fetch?: typeof fetch;
  signal?: AbortSignal;
}): Promise<"present" | "installed"> {
  const missing = await missingProjectPlusBootFiles(target, release);
  if (missing.length === 0) {
    return "present";
  }
  if (!pinned) {
    throw new Error(`No pinned files of Project+ ${release.version} to check its launcher files against.`);
  }
  log(`Project+ files a mod needs are missing (${missing.join(", ")}); reading them from Project+ ${release.version}`);
  const zip: RemoteZip = await openRemoteZip(release.url, { fetch: fetchFn, signal });
  if (zip.size !== release.size) {
    throw new Error(`The Project+ ${release.version} download is ${zip.size} bytes, not ${release.size}.`);
  }
  const staging = path.join(target.downloadDir, `boot-${release.version}`);
  await fs.promises.rm(staging, { recursive: true, force: true });
  const dols: { entry: string; staged: string; dest: string }[] = [];
  for (const name of PPLUS_LAUNCHER_DOL_ENTRIES) {
    const dest = launcherDolPath(target.userFolder, name);
    if (!(await exists(dest))) {
      dols.push({ entry: name, staged: path.join(staging, "Launcher", path.posix.basename(name)), dest });
    }
  }
  const saveRoot = path.join(staging, NETPLAY_SAVE_DIR);
  const items = [
    ...dols.map((d) => {
      const entry = zip.entries.find((e) => e.name === d.entry);
      if (!entry) {
        throw new Error(`The Project+ ${release.version} release has no ${d.entry}.`);
      }
      return { entry, file: d.staged };
    }),
    ...zip.entries
      .filter((e) => e.name.startsWith(PPLUS_NETPLAY_SAVE_PREFIX) && !e.name.endsWith("/"))
      .map((entry) => {
        const rel = entry.name.slice(PPLUS_NETPLAY_SAVE_PREFIX.length);
        const parts = rel.split("/");
        if (rel === "" || parts.some((p) => p === "" || p === "." || p === "..") || path.isAbsolute(rel)) {
          throw new Error(`Unexpected entry in the Project+ release: ${entry.name}`);
        }
        return { entry, file: path.join(saveRoot, ...parts) };
      }),
  ];
  if (!items.some((i) => i.entry.name.startsWith(PPLUS_NETPLAY_SAVE_PREFIX))) {
    throw new Error(`The Project+ ${release.version} release has no ${PPLUS_NETPLAY_SAVE_PREFIX}.`);
  }
  try {
    onProgress?.(0, downloadBytes(items));
    await extractRemoteEntries(zip, items, { fetch: fetchFn, signal, onProgress });
    for (const d of dols) {
      const got = await sha256File(d.staged);
      if (got !== pinned.launchers[d.entry]) {
        throw new Error(`${d.entry} from Project+ ${release.version} is not the release's (sha256 ${got}).`);
      }
    }
    const digest = await saveTemplateDigest(saveRoot);
    if (digest !== pinned.saveTemplate) {
      throw new Error(`The save template of Project+ ${release.version} is not the release's (digest ${digest}).`);
    }
    for (const d of dols) {
      await fs.promises.mkdir(path.dirname(d.dest), { recursive: true });
      await fs.promises.rename(d.staged, d.dest);
      log(`Extracted ${d.entry} -> ${d.dest}`);
    }
    const store = netplaySaveStore(target.storeDir);
    await fs.promises.mkdir(target.storeDir, { recursive: true });
    await fs.promises.rm(store, { recursive: true, force: true });
    await fs.promises.rename(saveRoot, store);
    log(`Extracted ${PPLUS_NETPLAY_SAVE_PREFIX} -> ${store}`);
    await fs.promises.writeFile(
      path.join(target.storeDir, MARKER_NAME),
      JSON.stringify(
        { version: release.version, sha256: release.sha256, installedAt: new Date().toISOString() },
        null,
        2,
      ) + "\n",
    );
  } finally {
    await fs.promises.rm(staging, { recursive: true, force: true });
  }
  return "installed";
}
