// What a Brawlback match needs on disk, under `<netplay>/brawlback`:
//   client/Dolphin        Brawlback's Dolphin, from its release zip (its debug symbols and its
//                         other programs left out), with its own User folder as it ships
//   client/GameConfigs    its Project+ game config and Gecko codes
//   sd.raw                Project+'s card, unchanged: Brawlback's players all use that exact image
//   nand/                 an empty Wii NAND folder: every player starts from Dolphin's bundled save
//   tickets/, replays/    launch tickets and what its Dolphin records
//   state.json            what is installed (this file's `InstallState`)

import { PPLUS_RELEASE, PPLUS_SD_CARD_ENTRY } from "@dolphin/install/pplus_release";
import { execFile } from "child_process";
import fs from "fs";
import os from "os";
import path from "path";
import { copyFileWithProgress, hashFileWithProgress } from "utils/copy_file";
import { removeTree } from "utils/remove_tree";

import type { PPlusGameConfig } from "./protocol";
import { BRAWLBACK_PPLUS_CARD, BRAWLBACK_PPLUS_LAUNCHER, parsePPlusGameConfig } from "./protocol";
import type { ExtractItem, RemoteZip } from "./remote_zip";
import { downloadBytes, extractLargeEntry, extractRemoteEntries, openRemoteZip } from "./remote_zip";
import { BRAWLBACK_REPO } from "./types";

type Fetch = typeof fetch;
type Progress = (current: number, total: number) => void;

export class BrawlbackCancelled extends Error {
  constructor() {
    super("Cancelled");
  }
}

/** A Brawlback release's download for this platform. */
export type BrawlbackRelease = { version: string; url: string; size: number };

export type InstallState = {
  /** The installed Dolphin: its release, and what it takes on disk. */
  dolphin: { version: string; bytes: number } | null;
  /** The card's size and time when its SHA-256 was last checked: unchanged since means still good. */
  card: { size: number; mtimeMs: number } | null;
  /** Disc images read so far, by path. */
  discs: Record<string, { size: number; mtimeMs: number; md5: string }>;
};

const EMPTY_STATE: InstallState = { dolphin: null, card: null, discs: {} };

/** What differs per platform: the release's download, and Dolphin's program in it. */
export function platformPackage(platform: NodeJS.Platform, arch: string): { asset: string; executable: string } | null {
  if (platform === "win32" && arch === "x64") {
    return { asset: "Brawlback-Windows.zip", executable: "Dolphin.exe" };
  }
  if (platform === "linux" && arch === "x64") {
    return { asset: "Brawlback-Linux.zip", executable: "Dolphin.AppImage" };
  }
  // macOS: its Dolphin.app needs links and file modes a plain file copy does not keep.
  return null;
}

/** Files of the release's Dolphin folder the launcher has no use for. */
const SKIPPED = /\.pdb$|(^|\/)(Updater|DolphinTool|brawlback-dolphin-nogui)(\.exe)?$/i;

export class BrawlbackFiles {
  constructor(readonly root: string, private readonly executable: string) {}

  get client() {
    return path.join(this.root, "client");
  }
  get dolphinFolder() {
    return path.join(this.client, "Dolphin");
  }
  get dolphin() {
    return path.join(this.dolphinFolder, this.executable);
  }
  get user() {
    return path.join(this.dolphinFolder, "User");
  }
  get launcher() {
    return path.join(this.user, "Launcher", BRAWLBACK_PPLUS_LAUNCHER);
  }
  get gameConfig() {
    return path.join(this.client, "GameConfigs", "project-plus", "game.json");
  }
  get card() {
    return path.join(this.root, "sd.raw");
  }
  get nand() {
    return path.join(this.root, "nand");
  }
  get tickets() {
    return path.join(this.root, "tickets");
  }
  get replays() {
    return path.join(this.root, "replays");
  }
  get stateFile() {
    return path.join(this.root, "state.json");
  }

  async readState(): Promise<InstallState> {
    try {
      const value = JSON.parse(await fs.promises.readFile(this.stateFile, "utf8")) as Partial<InstallState>;
      return {
        dolphin:
          value.dolphin && typeof value.dolphin.version === "string"
            ? { version: value.dolphin.version, bytes: Number(value.dolphin.bytes) || 0 }
            : null,
        card: value.card && Number.isFinite(value.card.size) ? value.card : null,
        discs: value.discs && typeof value.discs === "object" ? value.discs : {},
      };
    } catch {
      return { ...EMPTY_STATE, discs: {} };
    }
  }

  async writeState(state: InstallState): Promise<void> {
    await fs.promises.mkdir(this.root, { recursive: true });
    const partial = `${this.stateFile}.tmp`;
    await fs.promises.writeFile(partial, JSON.stringify(state, null, 2));
    await fs.promises.rename(partial, this.stateFile);
  }

  async update(change: (state: InstallState) => void): Promise<InstallState> {
    const state = await this.readState();
    change(state);
    await this.writeState(state);
    return state;
  }

  /** The Project+ game config of the installed release. */
  async readGameConfig(): Promise<{ config: PPlusGameConfig; geckoCodesFile: string }> {
    const config = parsePPlusGameConfig(await fs.promises.readFile(this.gameConfig, "utf8"));
    if (!config.geckoCodes || path.isAbsolute(config.geckoCodes) || config.geckoCodes.includes("..")) {
      throw new Error("Brawlback's Project+ game config names no Gecko codes of its own");
    }
    return { config, geckoCodesFile: path.join(path.dirname(this.gameConfig), config.geckoCodes) };
  }

  /** Dolphin's program, the launcher DOL and the game config are all there. */
  async dolphinComplete(): Promise<boolean> {
    const exists = (file: string) =>
      fs.promises.stat(file).then(
        (stat) => stat.isFile(),
        () => false,
      );
    return (await exists(this.dolphin)) && (await exists(this.launcher)) && (await exists(this.gameConfig));
  }
}

/** GitHub's latest Brawlback release for this platform. */
export async function latestRelease(asset: string, fetchFn: Fetch = fetch): Promise<BrawlbackRelease> {
  const response = await fetchFn(`https://api.github.com/repos/${BRAWLBACK_REPO}/releases/latest`, {
    headers: { accept: "application/vnd.github+json" },
  });
  if (!response.ok) {
    await response.body?.cancel().catch(() => undefined);
    throw new Error(`Could not look up Brawlback's latest release: HTTP ${response.status}`);
  }
  const release = (await response.json()) as {
    tag_name?: unknown;
    assets?: { name?: unknown; size?: unknown; browser_download_url?: unknown }[];
  };
  const found = (release.assets ?? []).find((candidate) => candidate.name === asset);
  if (
    typeof release.tag_name !== "string" ||
    !found ||
    typeof found.browser_download_url !== "string" ||
    !found.browser_download_url.startsWith("https://github.com/") ||
    typeof found.size !== "number"
  ) {
    throw new Error("Brawlback's latest release has no download for this computer");
  }
  return { version: release.tag_name, url: found.browser_download_url, size: found.size };
}

/**
 * What of a release zip is installed, and where: its Dolphin folder (see SKIPPED) and its
 * Project+ game config. The zip holds one top folder ("Brawlback Client"), found by where
 * Dolphin's program is.
 */
export function installItems(zip: RemoteZip, files: BrawlbackFiles, executable: string): ExtractItem[] {
  const marker = `/Dolphin/${executable}`;
  const program = zip.entries.find((entry) => entry.name.endsWith(marker) || entry.name === marker.slice(1));
  if (!program) {
    throw new Error("Brawlback's release has no Dolphin for this computer");
  }
  const top = program.name.slice(0, program.name.length - marker.length + 1);
  const items: ExtractItem[] = [];
  for (const entry of zip.entries) {
    if (!entry.name.startsWith(top) || entry.name.endsWith("/")) {
      continue;
    }
    const relative = entry.name.slice(top.length);
    const wanted =
      (relative.startsWith("Dolphin/") && !SKIPPED.test(relative)) || relative.startsWith("GameConfigs/project-plus/");
    // Names come from the archive: none may leave the install folder.
    const parts = relative.split("/");
    if (!wanted || parts.some((part) => part === "" || part === "." || part === ".." || part.includes("\\"))) {
      continue;
    }
    items.push({ entry, file: path.join(files.client, ...parts) });
  }
  return items;
}

/** What `installDolphin` would download for `release`, in bytes. */
export async function dolphinDownloadBytes(
  release: BrawlbackRelease,
  files: BrawlbackFiles,
  executable: string,
  fetchFn: Fetch = fetch,
): Promise<number> {
  return downloadBytes(installItems(await openRemoteZip(release.url, { fetch: fetchFn }), files, executable));
}

/**
 * Downloads `release`'s Dolphin and Project+ config into `files.client`. Files already there and
 * whole are kept, so a failed or cancelled run continues, and an update only fetches what
 * changed. The player's own files in Dolphin's User folder are never touched.
 */
export async function installDolphin(
  release: BrawlbackRelease,
  files: BrawlbackFiles,
  executable: string,
  opts: { fetch?: Fetch; signal?: AbortSignal; onProgress?: Progress } = {},
): Promise<InstallState> {
  const zip = await openRemoteZip(release.url, { fetch: opts.fetch, signal: opts.signal });
  const items = installItems(zip, files, executable);
  await files.update((state) => {
    state.dolphin = null;
  });
  await extractRemoteEntries(zip, items, opts);
  if (process.platform !== "win32") {
    await fs.promises.chmod(files.dolphin, 0o755);
  }
  if (!(await files.dolphinComplete())) {
    throw new Error("Brawlback's release is missing files this launcher needs");
  }
  // The config must be one this launcher can read, or nothing is installed.
  await files.readGameConfig();
  const bytes = items.reduce((sum, item) => sum + item.entry.size, 0);
  return await files.update((state) => {
    state.dolphin = { version: release.version, bytes };
  });
}

const aborting =
  (signal: AbortSignal | undefined, onProgress: Progress | undefined): Progress =>
  (current, total) => {
    if (signal?.aborted) {
      throw new BrawlbackCancelled();
    }
    onProgress?.(current, total);
  };

async function cardStamp(file: string): Promise<{ size: number; mtimeMs: number } | null> {
  const stat = await fs.promises.stat(file).catch(() => null);
  return stat?.isFile() ? { size: stat.size, mtimeMs: stat.mtimeMs } : null;
}

/** The card image every Brawlback player uses: its size and SHA-256 (tests use a small one). */
export type CardImage = { bytes: number; sha256: string };

/** The card is in place and unchanged since its SHA-256 was checked. */
export async function cardReady(
  files: BrawlbackFiles,
  state: InstallState,
  card: CardImage = BRAWLBACK_PPLUS_CARD,
): Promise<boolean> {
  const stamp = await cardStamp(files.card);
  return (
    stamp !== null &&
    state.card !== null &&
    stamp.size === card.bytes &&
    stamp.size === state.card.size &&
    stamp.mtimeMs === state.card.mtimeMs
  );
}

export type CardProgress = (phase: "verify" | "copy" | "download" | "unpack", current: number, total: number) => void;

/**
 * Puts Project+'s unchanged card at `files.card`: the one already there when its SHA-256 is right,
 * else a copy of `localCard` (the netplay User folder's) when that one is byte for byte the
 * release's, else its entry out of Project+'s release zip. Verified by SHA-256 whichever way.
 */
export async function ensureCard(
  files: BrawlbackFiles,
  localCard: string | null,
  opts: {
    fetch?: Fetch;
    signal?: AbortSignal;
    onProgress?: CardProgress;
    pplusZipUrl?: string;
    card?: CardImage;
  } = {},
): Promise<InstallState> {
  const card = opts.card ?? BRAWLBACK_PPLUS_CARD;
  const report =
    (phase: Parameters<CardProgress>[0]): Progress =>
    (current, total) =>
      opts.onProgress?.(phase, current, total);
  const isRelease = async (file: string) => {
    const stamp = await cardStamp(file);
    if (stamp?.size !== card.bytes) {
      return false;
    }
    const sha256 = await hashFileWithProgress(file, "sha256", aborting(opts.signal, report("verify")));
    return sha256 === card.sha256;
  };
  const accept = async () => {
    const stamp = await cardStamp(files.card);
    return await files.update((state) => {
      state.card = stamp;
    });
  };
  await fs.promises.mkdir(files.root, { recursive: true });
  if (await isRelease(files.card)) {
    return await accept();
  }
  const partial = `${files.card}.copy`;
  if (localCard && path.resolve(localCard) !== path.resolve(files.card) && (await isRelease(localCard))) {
    try {
      await copyFileWithProgress(localCard, partial, { onProgress: aborting(opts.signal, report("copy")) });
      // The copy is checked too: the source may have changed under it.
      if (await isRelease(partial)) {
        await fs.promises.rename(partial, files.card);
        return await accept();
      }
    } finally {
      await fs.promises.rm(partial, { force: true }).catch(() => undefined);
    }
  }
  const zip = await openRemoteZip(opts.pplusZipUrl ?? PPLUS_RELEASE.url, { fetch: opts.fetch, signal: opts.signal });
  const entry = zip.entries.find((candidate) => candidate.name === PPLUS_SD_CARD_ENTRY);
  if (!entry || entry.size !== card.bytes) {
    throw new Error("Project+'s release has no SD card of the expected size");
  }
  await extractLargeEntry(zip, entry, files.card, `${files.card}.packed`, {
    fetch: opts.fetch,
    signal: opts.signal,
    onProgress: (phase, current, total) => opts.onProgress?.(phase, current, total),
  });
  if (!(await isRelease(files.card))) {
    await fs.promises.rm(files.card, { force: true });
    throw new Error("The downloaded Project+ SD card is not the release's");
  }
  return await accept();
}

/** What the card still takes on disk: nothing once it is there, else the image (and its packed download). */
export async function cardNeedsBytes(files: BrawlbackFiles, card: CardImage = BRAWLBACK_PPLUS_CARD): Promise<number> {
  const stamp = await cardStamp(files.card);
  return stamp?.size === card.bytes ? 0 : card.bytes;
}

function runDolphin(program: string, args: string[], signal?: AbortSignal): Promise<number | null> {
  return new Promise((resolve, reject) => {
    const child = execFile(
      program,
      args,
      {
        signal,
        windowsHide: true,
        env: { ...process.env, ...(process.platform === "linux" ? { APPIMAGE_EXTRACT_AND_RUN: "1" } : {}) },
      },
      (err) => {
        if (err && (err as NodeJS.ErrnoException).code === "ABORT_ERR") {
          reject(new BrawlbackCancelled());
        } else if (err && typeof (err as { code?: unknown }).code !== "number") {
          reject(err);
        } else {
          resolve(child.exitCode);
        }
      },
    );
  });
}

/**
 * The disc image's MD5 as Brawlback computes it: by its Dolphin (`--brawlback-disc-hash`), which
 * hashes the disc its reader reconstructs, so an ISO and an RVZ of one dump give the same value.
 * Cached by path, size and time (a dual-layer image takes about half a minute to read).
 */
export async function discMd5(files: BrawlbackFiles, disc: string, signal?: AbortSignal): Promise<string> {
  const stat = await fs.promises.stat(disc);
  const cached = (await files.readState()).discs[disc];
  if (cached && cached.size === stat.size && cached.mtimeMs === stat.mtimeMs && /^[0-9a-f]{32}$/.test(cached.md5)) {
    return cached.md5;
  }
  const output = path.join(os.tmpdir(), `brawlback-disc-hash-${process.pid}-${Date.now()}.json`);
  try {
    const exitCode = await runDolphin(
      files.dolphin,
      ["--user", files.user, "--brawlback-disc-hash", disc, "--brawlback-disc-hash-output", output],
      signal,
    );
    const result = await fs.promises
      .readFile(output, "utf8")
      .then((text) => JSON.parse(text) as { md5?: unknown; error?: unknown })
      .catch(() => null);
    if (exitCode === 0 && result && typeof result.md5 === "string" && /^[0-9a-f]{32}$/.test(result.md5)) {
      const md5 = result.md5;
      await files.update((state) => {
        state.discs = { [disc]: { size: stat.size, mtimeMs: stat.mtimeMs, md5 } };
      });
      return md5;
    }
    throw new Error(
      result && typeof result.error === "string"
        ? `Could not read ${disc}: ${result.error}`
        : `Brawlback's Dolphin could not read ${disc} (exit code ${exitCode ?? "unknown"})`,
    );
  } finally {
    await fs.promises.rm(output, { force: true }).catch(() => undefined);
  }
}

/** Deletes everything under the root. */
export async function removeAll(files: BrawlbackFiles): Promise<void> {
  await removeTree(files.root);
}
