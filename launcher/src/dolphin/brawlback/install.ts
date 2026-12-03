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

import type { CardBlocks } from "./card_build";
import { buildCardFromLocal } from "./card_build";
import { PPLUS_CARD_BLOCKS } from "./pplus_card_blocks";
import type { GameConfig, PPlusGameConfig } from "./protocol";
import { BRAWLBACK_PPLUS_CARD, BRAWLBACK_PPLUS_LAUNCHER, parseGameConfig, parsePPlusGameConfig } from "./protocol";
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

/** A game config as installed: where its folder is. */
export type InstalledGame = { config: GameConfig; folder: string };

/** A config's SD card image comes only when a room needs it (vanilla Brawl's is 700 MB). */
export const CONFIG_CARD_FILE = /\.(raw|img)$/i;

export type InstallState = {
  /**
   * The installed Dolphin: its release, what it takes on disk, and where the release's zip is
   * (a game's large files are fetched from the same one later).
   */
  dolphin: { version: string; bytes: number; url?: string; compat?: Compatibility } | null;
  /**
   * The card's size and time when its SHA-256 was last checked, and that SHA-256: unchanged since
   * means still that image.
   */
  card: { size: number; mtimeMs: number; sha256?: string } | null;
  /** What the installed release's own client is set up with (`releaseSettings`), when it could be read. */
  settings?: ReleaseSettings & { version: string };
  /** Disc images read so far, by path. */
  discs: Record<string, { size: number; mtimeMs: number; md5: string }>;
};

const EMPTY_STATE: InstallState = { dolphin: null, card: null, discs: {} };

/**
 * What differs per platform: the release's download (its name in v1.0.0, and the platform's word
 * in the names since), and Dolphin's program in it.
 */
export type PlatformPackage = { asset: string; platform: "windows" | "linux"; executable: string };

export function platformPackage(platform: NodeJS.Platform, arch: string): PlatformPackage | null {
  if (platform === "win32" && arch === "x64") {
    return { asset: "Brawlback-Windows.zip", platform: "windows", executable: "Dolphin.exe" };
  }
  if (platform === "linux" && arch === "x64") {
    return { asset: "Brawlback-Linux.zip", platform: "linux", executable: "Dolphin.AppImage" };
  }
  // macOS: its Dolphin.app needs links and file modes a plain file copy does not keep.
  return null;
}

/**
 * Whether `name` is the release's download for `pkg`: v1.0.0's Brawlback-Windows.zip, or since
 * v1.0.1 Brawlback-<version>-windows-x86_64-portable.zip (their scripts/updater-release.cjs).
 */
export function isReleaseAsset(pkg: PlatformPackage, name: string): boolean {
  return (
    name === pkg.asset || new RegExp(`^Brawlback-[0-9A-Za-z.+-]+-${pkg.platform}-x86_64(-portable)?\\.zip$`).test(name)
  );
}

/** The download's name in `version` when nothing lists it: as v1.0.1 names it. */
export function releaseAssetName(pkg: PlatformPackage, version: string): string {
  return /^v?1\.0\.0$/.test(version)
    ? pkg.asset
    : `Brawlback-${version.replace(/^v/, "")}-${pkg.platform}-x86_64-portable.zip`;
}

/** Files of the release's Dolphin folder the launcher has no use for. */
const SKIPPED = /\.pdb$|(^|\/)(Updater|DolphinTool|brawlback-dolphin-nogui)(\.exe)?$/i;

/**
 * Whether this launcher's tickets are ones the installed Dolphin takes: asked of that Dolphin
 * itself after each install, and again after a launcher update (`launcher` is the version asked with).
 */
export type Compatibility = { launcher: string; ok: boolean; reason: string };

/**
 * What a Brawlback release's own client is built with, read from its source at the release's tag:
 * its server, its sign-in client id, and the Project+ card it requires. Null where it could not
 * be read (the launcher's own values stand then).
 */
export type ReleaseSettings = {
  serverUrl: string | null;
  workosClientId: string | null;
  card: CardImage | null;
};

/** Settings as read (from the web, or from state.json): only well-formed values are kept. */
export function checkedSettings(value: Partial<ReleaseSettings>): ReleaseSettings {
  let serverUrl: string | null = null;
  try {
    const url = new URL(String(value.serverUrl ?? ""));
    serverUrl = url.protocol === "wss:" && !url.username && !url.password ? url.toString().replace(/\/$/, "") : null;
  } catch {
    serverUrl = null;
  }
  const id = typeof value.workosClientId === "string" ? value.workosClientId : "";
  const card = value.card;
  return {
    serverUrl,
    workosClientId: /^client_[0-9A-Za-z]{10,64}$/.test(id) ? id : null,
    card:
      card &&
      Number.isSafeInteger(card.bytes) &&
      card.bytes > 0 &&
      typeof card.sha256 === "string" &&
      /^[0-9a-f]{64}$/.test(card.sha256)
        ? { bytes: card.bytes, sha256: card.sha256 }
        : null,
  };
}

const RAW_SOURCE = `https://raw.githubusercontent.com/${BRAWLBACK_REPO}`;

/**
 * Reads `version`'s settings out of Brawlback's client source at that tag: the three files that
 * hold them in v1.0.0. Whatever can't be read or has moved comes back null.
 */
export async function releaseSettings(version: string, fetchFn: Fetch = fetch): Promise<ReleaseSettings> {
  const read = async (file: string): Promise<string> => {
    try {
      const response = await fetchFn(`${RAW_SOURCE}/${encodeURIComponent(version)}/${file}`);
      if (!response.ok) {
        await response.body?.cancel().catch(() => undefined);
        return "";
      }
      return (await response.text()).slice(0, 2 * 1024 * 1024);
    } catch {
      return "";
    }
  };
  const [cardJson, model, native] = await Promise.all([
    read("src-tauri/resources/project-plus-sd.json"),
    read("src/app-model.ts"),
    read("src-tauri/src/lib.rs"),
  ]);
  let card: Partial<CardImage> | null = null;
  try {
    const parsed = JSON.parse(cardJson) as { size_bytes?: unknown; sha256?: unknown };
    card = { bytes: Number(parsed.size_bytes), sha256: String(parsed.sha256 ?? "").toLowerCase() };
  } catch {
    card = null;
  }
  return checkedSettings({
    serverUrl: /serverUrl:[^\n]*?"(wss:\/\/[^"\s]+)"/.exec(model)?.[1] ?? null,
    workosClientId: /"(client_[0-9A-Za-z]{10,64})"/.exec(native)?.[1] ?? null,
    card: card as CardImage | null,
  });
}

/**
 * Asks the installed Dolphin whether it takes `ticket` (`--validate-brawlback-ticket`: it reads
 * the ticket as a match would and exits). False with its own words when it does not.
 */
export async function validateTicket(files: BrawlbackFiles, ticket: object): Promise<{ ok: boolean; reason: string }> {
  const file = path.join(os.tmpdir(), `brawlback-ticket-check-${process.pid}-${Date.now()}.json`);
  await fs.promises.writeFile(file, JSON.stringify(ticket));
  try {
    return await new Promise((resolve) => {
      execFile(
        files.dolphin,
        ["--user", files.user, "--validate-brawlback-ticket", file],
        {
          windowsHide: true,
          timeout: 60_000,
          env: { ...process.env, ...(process.platform === "linux" ? { APPIMAGE_EXTRACT_AND_RUN: "1" } : {}) },
        },
        (err, stdout, stderr) => {
          if (!err) {
            resolve({ ok: true, reason: "" });
          } else {
            const said = `${stderr}\n${stdout}`.trim().split(/\r?\n/).filter(Boolean);
            resolve({ ok: false, reason: (said[0] ?? err.message).slice(0, 300) });
          }
        },
      );
    });
  } finally {
    await fs.promises.rm(file, { force: true }).catch(() => undefined);
  }
}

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
            ? {
                version: value.dolphin.version,
                bytes: Number(value.dolphin.bytes) || 0,
                ...(typeof value.dolphin.url === "string" ? { url: value.dolphin.url } : {}),
                ...(value.dolphin.compat && typeof value.dolphin.compat.ok === "boolean"
                  ? { compat: value.dolphin.compat }
                  : {}),
              }
            : null,
        card: value.card && Number.isFinite(value.card.size) ? value.card : null,
        discs: value.discs && typeof value.discs === "object" ? value.discs : {},
        ...(value.settings && typeof value.settings.version === "string"
          ? { settings: { ...checkedSettings(value.settings), version: value.settings.version } }
          : {}),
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

  /** The folder of launcher DOLs Brawlback's Dolphin ships. */
  get launchers() {
    return path.join(this.user, "Launcher");
  }

  /** A NAND folder of a game's own, empty: every player then starts from Dolphin's bundled save. */
  gameNand(key: string) {
    return key === "project-plus" ? this.nand : path.join(this.root, "nands", key.replace(/[^A-Za-z0-9._-]/g, "_"));
  }

  /** The installed game configs the launcher can start, by matchmaking key. */
  async readGames(): Promise<Map<string, InstalledGame>> {
    const games = new Map<string, InstalledGame>();
    const root = path.join(this.client, "GameConfigs");
    const folders = await fs.promises.readdir(root, { withFileTypes: true }).catch(() => []);
    for (const entry of folders) {
      if (!entry.isDirectory()) {
        continue;
      }
      const folder = path.join(root, entry.name);
      try {
        const config = parseGameConfig(await fs.promises.readFile(path.join(folder, "game.json"), "utf8"));
        if (!games.has(config.key)) {
          games.set(config.key, { config, folder });
        }
      } catch {
        // A disc's config, an example, or one this launcher does not start: not a game of ours.
      }
    }
    return games;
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
export async function latestRelease(pkg: PlatformPackage, fetchFn: Fetch = fetch): Promise<BrawlbackRelease> {
  const response = await fetchFn(`https://api.github.com/repos/${BRAWLBACK_REPO}/releases/latest`, {
    headers: { accept: "application/vnd.github+json" },
  });
  if (!response.ok) {
    await response.body?.cancel().catch(() => undefined);
    // GitHub's API answers only so many times an hour per address; its release page has no such limit.
    const page = await fetchFn(`https://github.com/${BRAWLBACK_REPO}/releases/latest`, { redirect: "manual" });
    await page.body?.cancel().catch(() => undefined);
    const tag = /\/releases\/tag\/([^/?#]+)$/.exec(page.headers.get("location") ?? "")?.[1];
    if (!tag) {
      throw new Error(`Could not look up Brawlback's latest release: HTTP ${response.status}`);
    }
    const version = decodeURIComponent(tag);
    const download = `https://github.com/${BRAWLBACK_REPO}/releases/download/${encodeURIComponent(version)}`;
    // The release's SHA256SUMS lists its downloads (since v1.0.1); without it, the name is guessed.
    let listed: string | undefined;
    try {
      const sums = await fetchFn(`${download}/SHA256SUMS`);
      const text = sums.ok ? (await sums.text()).slice(0, 64 * 1024) : "";
      if (!sums.ok) {
        await sums.body?.cancel().catch(() => undefined);
      }
      listed = text
        .split(/\r?\n/)
        .map((line) => /^[0-9a-fA-F]{64}\s+\*?(\S+)\s*$/.exec(line)?.[1] ?? "")
        .find((name) => isReleaseAsset(pkg, name));
    } catch {
      listed = undefined;
    }
    return { version, url: `${download}/${encodeURIComponent(listed ?? releaseAssetName(pkg, version))}`, size: 0 };
  }
  const release = (await response.json()) as {
    tag_name?: unknown;
    assets?: { name?: unknown; size?: unknown; browser_download_url?: unknown }[];
  };
  const found = (release.assets ?? []).find(
    (candidate) => typeof candidate.name === "string" && isReleaseAsset(pkg, candidate.name),
  );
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
    // Every game config comes along, without its SD card image: Project+'s card is the player's
    // own, the others' (vanilla Brawl) come when a room plays them.
    const wanted =
      (relative.startsWith("Dolphin/") && !SKIPPED.test(relative)) ||
      (relative.startsWith("GameConfigs/") && !CONFIG_CARD_FILE.test(relative));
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
    state.dolphin = { version: release.version, bytes, url: release.url };
  });
}

/**
 * Earlier release zips a config's SD card is also looked for in: v1.0.1's zips carry no SD card
 * (its scripts/updater-release.cjs leaves every config's out, vBrawl_V4.raw included), v1.0.0's
 * has vanilla Brawl's. Its Windows zip serves every system: the card is the same file.
 */
export const EARLIER_RELEASE_ZIPS = [
  `https://github.com/${BRAWLBACK_REPO}/releases/download/v1.0.0/Brawlback-Windows.zip`,
];

/**
 * A config's SD card that did not come with the install (CONFIG_CARD_FILE): fetched out of
 * the installed release's zip (or the latest earlier one that has it) into the config's folder,
 * continued where a broken download stopped, checked against the archive's CRC. A card already
 * there whole is kept when no release has it any more.
 */
export async function ensureGameCard(
  files: BrawlbackFiles,
  game: InstalledGame,
  opts: {
    fetch?: Fetch;
    signal?: AbortSignal;
    onProgress?: (phase: "download" | "unpack", current: number, total: number) => void;
    earlierZips?: readonly string[];
  } = {},
): Promise<void> {
  if (game.config.card?.kind !== "file") {
    return;
  }
  const file = path.join(game.folder, game.config.card.file);
  const url = (await files.readState()).dolphin?.url;
  if (!url) {
    throw new Error("Brawlback's Dolphin is not installed");
  }
  const wanted = `/GameConfigs/${path.basename(game.folder)}/${game.config.card.file.replace(/\\/g, "/")}`;
  const have = await fs.promises.stat(file).catch(() => null);
  // An unpacked card is renamed into place only once whole (extractLargeEntry).
  const whole = have?.isFile() === true;
  let failure: unknown = null;
  for (const source of [url, ...(opts.earlierZips ?? EARLIER_RELEASE_ZIPS).filter((earlier) => earlier !== url)]) {
    let zip: RemoteZip;
    try {
      zip = await openRemoteZip(source, { fetch: opts.fetch, signal: opts.signal });
    } catch (err) {
      opts.signal?.throwIfAborted();
      failure ??= err;
      continue;
    }
    const entry = zip.entries.find((candidate) => candidate.name.endsWith(wanted));
    if (!entry) {
      continue;
    }
    if (have?.isFile() && have.size === entry.size) {
      return;
    }
    await extractLargeEntry(zip, entry, file, `${file}.packed`, { ...opts, verifyCrc: true });
    return;
  }
  if (whole) {
    return;
  }
  throw failure instanceof Error
    ? failure
    : new Error(`Brawlback's release has no ${game.config.card.file} for ${game.config.name}`);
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
    stamp.mtimeMs === state.card.mtimeMs &&
    // A card checked against another image (Brawlback moved to another Project+ release) is not this one.
    (state.card.sha256 === undefined || state.card.sha256 === card.sha256)
  );
}

/** Project+'s current card by itself, as Brawlback's own FAQ points players to it. */
export const PPLUS_LATEST_CARD_URL =
  "https://github.com/Project-Plus-Development-Team/PPlusReleases/releases/latest/download/sd.raw";

/** Downloads `url` to `file`, continuing what an earlier try left there. */
async function downloadResumable(
  url: string,
  file: string,
  opts: { fetch?: Fetch; signal?: AbortSignal; onProgress?: Progress },
): Promise<void> {
  const fetchFn = opts.fetch ?? fetch;
  let have = await fs.promises.stat(file).then(
    (stat) => stat.size,
    () => 0,
  );
  const response = await fetchFn(url, {
    signal: opts.signal,
    ...(have > 0 ? { headers: { Range: `bytes=${have}-` } } : {}),
  });
  if (response.status === 416) {
    await response.body?.cancel().catch(() => undefined);
    return;
  }
  if (!response.ok || !response.body) {
    await response.body?.cancel().catch(() => undefined);
    throw new Error(`Could not download ${url}: HTTP ${response.status}`);
  }
  if (response.status !== 206) {
    have = 0;
  }
  const total = have + Number(response.headers.get("content-length") ?? 0);
  const out = fs.createWriteStream(file, { flags: have > 0 ? "a" : "w" });
  try {
    for await (const piece of response.body as unknown as AsyncIterable<Uint8Array>) {
      opts.signal?.throwIfAborted();
      if (!out.write(piece)) {
        await new Promise<void>((resolve) => out.once("drain", () => resolve()));
      }
      have += piece.length;
      opts.onProgress?.(have, Math.max(total, have));
    }
  } finally {
    await new Promise<void>((resolve) => out.end(() => resolve()));
  }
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
    /** Project+'s current card by itself (PPLUS_LATEST_CARD_URL). */
    latestCardUrl?: string;
    card?: CardImage;
    /** The card's block list, to build it from `localCard` (card_build.ts); null: never built. */
    blocks?: CardBlocks | null;
    log?: (message: string) => void;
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
      state.card = stamp ? { ...stamp, sha256: card.sha256 } : null;
    });
  };
  await fs.promises.mkdir(files.root, { recursive: true });
  if (await isRelease(files.card)) {
    return await accept();
  }
  const partial = `${files.card}.copy`;
  const local = localCard && path.resolve(localCard) !== path.resolve(files.card) ? localCard : null;
  const blocks = opts.blocks === undefined ? PPLUS_CARD_BLOCKS : opts.blocks;
  if (local && blocks && blocks.sha256 === card.sha256 && blocks.bytes === card.bytes) {
    // Built here: the player's own card, with the blocks it has differently fetched (none, for a
    // card that was never played on).
    try {
      const fetched = await buildCardFromLocal(local, partial, blocks, {
        fetch: opts.fetch,
        signal: opts.signal,
        onProgress: (phase, current, total) => aborting(opts.signal, report(phase))(current, total),
        log: opts.log,
      });
      if (fetched !== null && (await isRelease(partial))) {
        await fs.promises.rename(partial, files.card);
        opts.log?.(`Brawlback's SD card was built from the one here: ${Math.round(fetched / 1e6)} MB fetched`);
        return await accept();
      }
    } catch (err) {
      if (opts.signal?.aborted || err instanceof BrawlbackCancelled) {
        throw err;
      }
      // The whole download is still there to try.
      opts.log?.(
        `Brawlback's SD card could not be built from the one here: ${err instanceof Error ? err.message : String(err)}`,
      );
    } finally {
      await fs.promises.rm(partial, { force: true }).catch(() => undefined);
    }
  } else if (local && (await isRelease(local))) {
    try {
      await copyFileWithProgress(local, partial, { onProgress: aborting(opts.signal, report("copy")) });
      // The copy is checked too: the source may have changed under it.
      if (await isRelease(partial)) {
        await fs.promises.rename(partial, files.card);
        return await accept();
      }
    } finally {
      await fs.promises.rm(partial, { force: true }).catch(() => undefined);
    }
  }
  // The Project+ release this launcher installs from: its zip holds the card Brawlback wants today.
  const zip = await openRemoteZip(opts.pplusZipUrl ?? PPLUS_RELEASE.url, {
    fetch: opts.fetch,
    signal: opts.signal,
  }).catch((err: unknown) => {
    opts.signal?.throwIfAborted();
    return err instanceof Error ? err : new Error(String(err));
  });
  const entry =
    zip instanceof Error ? undefined : zip.entries.find((candidate) => candidate.name === PPLUS_SD_CARD_ENTRY);
  if (!(zip instanceof Error) && entry && entry.size === card.bytes) {
    await extractLargeEntry(zip, entry, files.card, `${files.card}.packed`, {
      fetch: opts.fetch,
      signal: opts.signal,
      onProgress: (phase, current, total) => opts.onProgress?.(phase, current, total),
    });
    if (await isRelease(files.card)) {
      return await accept();
    }
    await fs.promises.rm(files.card, { force: true });
  }
  // Brawlback has moved to a Project+ release this launcher does not install from yet: Project+'s
  // current card by itself, where Brawlback's own FAQ sends its players.
  const whole = `${files.card}.download`;
  await downloadResumable(opts.latestCardUrl ?? PPLUS_LATEST_CARD_URL, whole, {
    fetch: opts.fetch,
    signal: opts.signal,
    onProgress: report("download"),
  });
  if (!(await isRelease(whole))) {
    await fs.promises.rm(whole, { force: true });
    throw new Error("Project+'s SD card download is not the one Brawlback's players use");
  }
  await fs.promises.rename(whole, files.card);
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
