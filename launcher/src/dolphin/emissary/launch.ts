// Starting EmissaryRecomp for Play (docs/design/brawl-recompiled.md §8.2): the same game the
// netplay Dolphin boots, set up in the recomp's own UserData before each start.
//
// - the online SD card (the game's one card, our plugin written into it) as `UserData/sd.raw`, a hard
//   link (never a copy of 2 GB), opened read-only (BRAWL_SD_VOLATILE_WRITES: the game's writes stay
//   in memory, as Dolphin's WiiSDCardAllowWrites=False);
// - P+'s netplay codeset from that card (`/Project+/NETPLAY.GCT` + `gc.txt`) as
//   `UserData/Codes/RSBE01.gct`: the recomp installs codes itself, there is no launcher DOL. A mod
//   of P+ played online (mods/plus_family.ts) has its own card, and its codeset is its folder's
//   (`/Cobalt/NETPLAY.GCT`, the one P+'s Netplay Launcher loads for it in Dolphin), or the first
//   folder above it that has one (Combo Mode: files in `ComboMode+/rsbe`, codes in `ComboMode+`);
// - Project Punch (project_punch/project_punch.ts) is P+ offline on a card of its own: the Offline
//   Launcher's codeset (`/Project+/RSBE01.GCT`), the card written to as Dolphin writes it (its
//   settings), and each picture shown at the game's XFB copy (BRAWL_EARLY_PRESENT=0): its training
//   menu is drawn after Brawl's frame-end token, so a picture shown at the token never has it, and the
//   menu, which pauses the match, left the screen on "Ready" (Dolphin does the same for it:
//   docs/design/frame-end-present.md, "Overlays drawn after the token");
// - BRAWL_ONLINE_BOOT_FILE: the file the netplay Dolphin would boot for the game (P+'s Netplay
//   Launcher, or a mod's own), which the core names the game's build by (docs/design/pplus-mods.md
//   §2), so a recomp and a Dolphin on the same build are the same build to mm;
// - the Brawl save template (`<netplay>/pplus/NetplaySave`) as `UserData/NAND`, fresh each start,
//   with the netplay Dolphin's own Brawl save in it: `title/00010000/52534245/data` is a link
//   (a junction on Windows) to that folder of the netplay NAND, so the name tags, rules and records
//   are the same in both engines and what either game writes is in the other's next start, so the
//   name tags are on both. Dolphin plays online on that save too (only Other Games' whole-machine sessions run on a
//   temporary NAND), and nothing online reads the save beyond what the session syncs
//   (docs/game-code.md, "Online determinism"). Without a save P+ boots with there, the template's
//   own copy plays, as before;
// - Config.toml: the game (the extracted disc, or the disc image itself), and the game's own
//   16:9 mode (Dolphin pins SYSCONF IPL.AR on;
//   the game frames its camera, and screen KOs, by it), whatever the player chose in F10;
// - BRAWL_ONLINE_CORE: the netplay Dolphin's User folder (Config/Dolphin.ini with the [Online]
//   settings, Online/ with the account and the room hand-off files, Logs/, the replays), which the
//   recomp's in-process Brawl Online core reads as Dolphin does (docs/design/brawl-online-core.md
//   §10). Without it the recomp plays no one online. Its Config/GCPadNew.ini is the recomp's
//   controls too, and the launcher adds BRAWL_ONLINE_DOLPHIN (the netplay Dolphin's executable) for
//   Dolphin's Controllers window over the game (manager.ts).
//
// SPDX-License-Identifier: GPL-3.0-or-later

import { FatImage } from "@brawl_assets/fat32";
import fs from "fs";
import path from "path";
import { removeTree } from "utils/remove_tree";

import { brawlSaveDir, isUsableBrawlSave, listBrawlSaveFiles } from "../install/brawl_save";
import { codeFolders } from "../mods/plus_family";

/** The card folder whose netplay codeset the recomp installs: P+'s, or a mod's own. */
export const PPLUS_FOLDER = "Project+";
/** P+'s codeset the Netplay Launcher loads (Play, and a mod of P+ online), and the one its Offline Launcher loads. */
export const NETPLAY_CODESET = "NETPLAY.GCT";
export const OFFLINE_CODESET = "RSBE01.GCT";
export const netplayCodeset = (folder: string, codeset = NETPLAY_CODESET) => `/${folder}/${codeset}`;
export const netplayGeckoConfig = (folder: string) => `/${folder}/gc.txt`;
/** The card-wide Gecko loader settings a loader reads when its folder has none (vBrawl's: `sd:/gameconfig.txt`). */
export const CARD_GAME_CONFIG = "/gameconfig.txt";

/**
 * The loader settings a boot file uses when the card has none: USB Loader GX's built-in
 * `gameconfig.txt` text in the file (`RSBE??:` or `RSB?01:`, then `codeliststart = ...`, the
 * hook type and the pokes). vBrawl V4's launchers have it (list at 0x80566528-0x80597800,
 * hooktype 7) and its card has no gc.txt; REX's and P+'s carry one too. Null when there is none.
 */
export function bootFileGameConfig(boot: Buffer): Buffer | null {
  const text = boot.toString("latin1");
  const m = /RSB[A-Z?][0-9?]{2}:\r?\ncodeliststart\s*=\s*[0-9A-Fa-f]{8}[\r\n\x20-\x7e]*/.exec(text);
  return m ? Buffer.from(m[0].trimEnd() + "\r\n", "latin1") : null;
}

/**
 * The Gecko loader settings (gc.txt: where the code list goes, the hook, the pokes) for the
 * folder's codeset, as the game's own launcher finds them: the folder's `gc.txt` (P+, its mods,
 * REX), else the card's `/gameconfig.txt`, else the boot file's built-in text (vBrawl V4). The
 * recomp has no launcher to run: without these it would put the codes at its own default list
 * (0x800022A8, 3.4 KB) where a mod's do not fit, and start the game without them.
 */
export async function netplayGeckoConfigOf(card: FatImage, folder: string, bootFile?: string): Promise<Buffer> {
  for (const file of [...codeFolders(folder).map(netplayGeckoConfig), CARD_GAME_CONFIG]) {
    if (await card.exists(file)) {
      return card.readFile(file);
    }
  }
  const boot = bootFile ? await fs.promises.readFile(bootFile).catch(() => null) : null;
  const builtIn = boot && bootFileGameConfig(boot);
  if (builtIn) {
    return builtIn;
  }
  throw new Error(
    `${folder}'s codes can't be loaded in EmissaryRecomp: the card has no ${netplayGeckoConfig(folder)} ` +
      `or ${CARD_GAME_CONFIG}${bootFile ? `, and ${path.basename(bootFile)} names no code list` : ""}.`,
  );
}

/**
 * The folder's codeset as the game's launcher loads it: from the first of `codeFolders(folder)`
 * that has it (Combo Mode's files are in `ComboMode+/rsbe`, its codesets one folder up).
 */
export async function readNetplayCodeset(card: FatImage, folder: string, codeset = NETPLAY_CODESET): Promise<Buffer> {
  for (const codes of codeFolders(folder)) {
    if (await card.exists(netplayCodeset(codes, codeset))) {
      return card.readFile(netplayCodeset(codes, codeset));
    }
  }
  return card.readFile(netplayCodeset(folder, codeset));
}

export type EmissaryLaunchInput = {
  /** The recomp's UserData (`<emissary-recomp>/UserData`). */
  userData: string;
  /** The game: the extracted disc (`.../game/DATA`), or the disc image the program reads in place. */
  gameFolder: string;
  /** The online card the netplay Dolphin would boot (the game's one card, with our plugin). */
  sdCardImage: string;
  /** The Brawl save template folder (`<netplay>/pplus/NetplaySave`), holding `title/...`. */
  netplaySave: string;
  /** The netplay Dolphin's NAND root (`<User>/Wii`, or its NANDRootPath): its Brawl save is the recomp's. */
  netplayNand: string;
  /** The netplay Dolphin's User folder: the core's (BRAWL_ONLINE_CORE). */
  onlineUserFolder: string;
  /** The game's folder on the card, whose netplay codeset the recomp installs (P+'s when absent). */
  folder?: string;
  /** The file the netplay Dolphin would boot for the game (BRAWL_ONLINE_BOOT_FILE), if known. */
  bootFile?: string;
  /**
   * The codeset in `folder` that file loads, which the recomp installs: the Netplay Launcher's
   * (`NETPLAY.GCT`) when absent, `RSBE01.GCT` for P+'s Offline Launcher (Project Punch).
   */
  codeset?: string;
  /** The game writes to its card (Project Punch's own card, as Dolphin lets it); otherwise its writes stay in memory. */
  cardWrites?: boolean;
  /**
   * Each picture shown at the game's XFB copy, not at Brawl's frame-end token (BRAWL_EARLY_PRESENT=0):
   * for a game that draws after the token (Project Punch's training menu).
   */
  presentAtCopy?: boolean;
};

/** The User folder's Config/ files of the `-C` systems the core reads (its config layer: Dolphin.ini, GFX.ini, Logger.ini). */
const CONFIG_FILES: Record<string, string> = { Dolphin: "Dolphin.ini", GFX: "GFX.ini", Logger: "Logger.ini" };

export type ConfigIniOverride = { file: string; section: string; key: string; value: string };

/**
 * The `-C <System>.<Section>.<Key>=<Value>` settings of a Dolphin command line, which the recomp's
 * core can't be given (it reads the User folder's Config/*.ini only): the launcher writes them into
 * those files before a recomp starts: the logging Dolphin gets on every Play (LOGGING_CONFIG_ARGS,
 * so the core writes Logs/dolphin.log), and in test mode the extra arguments (the staging servers,
 * PPO_DOLPHIN_EXTRA_ARGS). Other systems (SYSCONF.) are left out.
 */
export function configIniOverrides(args: readonly string[]): ConfigIniOverride[] {
  const out: ConfigIniOverride[] = [];
  for (let i = 0; i + 1 < args.length; i++) {
    if (args[i] !== "-C" && args[i] !== "--config") {
      continue;
    }
    const m = /^([^.=]+)\.([^.=]+)\.([^=]+)=(.*)$/.exec(args[i + 1]);
    if (m && CONFIG_FILES[m[1]]) {
      out.push({ file: CONFIG_FILES[m[1]], section: m[2], key: m[3], value: m[4] });
    }
    i++;
  }
  return out;
}

/** Sets `key = value` in `[section]` of a TOML text (adding either), leaving every other line as it was. */
export function setTomlValue(text: string, section: string, key: string, value: string): string {
  const lines = text.length ? text.split(/\r?\n/) : [];
  let start = -1;
  for (let i = 0; i < lines.length; i++) {
    if (lines[i].trim() === `[${section}]`) {
      start = i;
      break;
    }
  }
  const entry = `${key} = ${value}`;
  if (start < 0) {
    while (lines.length && lines[lines.length - 1].trim() === "") {
      lines.pop();
    }
    if (lines.length) {
      lines.push("");
    }
    lines.push(`[${section}]`, entry, "");
    return lines.join("\n");
  }
  let end = lines.length;
  for (let i = start + 1; i < lines.length; i++) {
    if (/^\s*\[/.test(lines[i])) {
      end = i;
      break;
    }
  }
  const keyLine = new RegExp(`^\\s*${key.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\s*=`);
  for (let i = start + 1; i < end; i++) {
    if (keyLine.test(lines[i])) {
      lines[i] = entry;
      return lines.join("\n");
    }
  }
  let at = end;
  while (at > start + 1 && lines[at - 1].trim() === "") {
    at--;
  }
  lines.splice(at, 0, entry);
  return lines.join("\n");
}

/** A TOML basic string. */
export const tomlString = (s: string) => JSON.stringify(s);

/** The value of `key` in `[section]` of a TOML text, a basic string unquoted; null when it isn't there. */
export function getTomlValue(text: string, section: string, key: string): string | null {
  let inSection = false;
  for (const line of text.split(/\r?\n/)) {
    const trimmed = line.trim();
    if (/^\[/.test(trimmed)) {
      inSection = trimmed === `[${section}]`;
      continue;
    }
    const m = inSection ? /^([A-Za-z0-9_-]+)\s*=\s*(.*)$/.exec(trimmed) : null;
    if (m && m[1] === key) {
      const raw = m[2];
      const quoted = /^"((?:[^"\\]|\\.)*)"/.exec(raw);
      if (quoted) {
        try {
          return JSON.parse(`"${quoted[1]}"`) as string;
        } catch {
          return quoted[1];
        }
      }
      return raw.replace(/\s*#.*$/, "").trim();
    }
  }
  return null;
}

/**
 * The recomp's Config.toml makes its frames above 60 FPS by interpolating (`[video] frame_interpolation_fps` above 0
 * and `frame_interpolation_mode = "interpolate"`; left out, the mode is Predict): each frame is shown a frame late,
 * which Match Offline's input delay makes up for (common/input_delay.ts `matchOfflineFrames`).
 */
export function configInterpolates(configToml: string): boolean {
  const fps = Number(getTomlValue(configToml, "video", "frame_interpolation_fps") ?? "0");
  return (
    Number.isFinite(fps) && fps > 0 && getTomlValue(configToml, "video", "frame_interpolation_mode") === "interpolate"
  );
}

/** The Config.toml the recomp starts with: the player's own, with what online play needs set. */
export function emissaryConfig(existing: string, gameFolder: string): string {
  // NUL bytes are never TOML. A write cut short (the PC went off mid-save) can leave hundreds at the top, and the
  // recomp then read none of the file: every start lost the player's settings and asked for the game again, and
  // so did each hidden snapshot maker seeded from it (bug report #592). Left out, the settings after them count.
  let text = existing.replace(/\0/g, "").replace(/^\s+/, "");
  text = setTomlValue(text, "paths", "dvd_root", tomlString(gameFolder.replace(/\\/g, "/")));
  text = setTomlValue(text, "video", "widescreen", "true");
  // 0 is the original 4:3, which turns the game's widescreen mode off; any other shows 16:9 or more.
  if (/^\s*aspect_mode\s*=\s*0\s*$/m.test(text)) {
    text = setTomlValue(text, "video", "aspect_mode", "1");
  }
  return text.endsWith("\n") ? text : text + "\n";
}

async function linkOrReplace(target: string, link: string) {
  await fs.promises.rm(link, { force: true });
  try {
    await fs.promises.link(target, link);
  } catch (err) {
    throw new Error(
      `Could not link the SD card into EmissaryRecomp's folder (${err instanceof Error ? err.message : err}). ` +
        "It must be on the same drive as the game files.",
    );
  }
}

/**
 * Takes away the link `linkBrawlSave` made in `nand` (never the folder it points to). Node's
 * recursive rm doesn't follow a link either; this keeps the player's save out of every delete of
 * the recomp's folder whatever does it.
 */
export async function unlinkBrawlSave(nand: string): Promise<void> {
  const link = brawlSaveDir(nand);
  const st = await fs.promises.lstat(link).catch(() => null);
  if (st?.isSymbolicLink()) {
    await fs.promises.unlink(link);
  }
}

/**
 * Makes `nand`'s Brawl save folder a link to the one in `netplayNand` when that one is a save P+
 * boots with (the launcher seeds it before Play); returns whether it did. Otherwise `nand` keeps
 * what it has (the template's copy).
 */
export async function linkBrawlSave(nand: string, netplayNand: string): Promise<boolean> {
  const own = path.resolve(brawlSaveDir(netplayNand));
  const files = await listBrawlSaveFiles(own);
  if (!files || !isUsableBrawlSave(files)) {
    return false;
  }
  await unlinkBrawlSave(nand);
  const link = brawlSaveDir(nand);
  await removeTree(link);
  await fs.promises.mkdir(path.dirname(link), { recursive: true });
  await fs.promises.symlink(own, link, "junction");
  return true;
}

/** What the playback program's UserData links to in Play's (seedPlaybackUserData): HD texture packs. */
const SHARED_FOLDERS = ["texture_replacements"];

/** Takes away seedPlaybackUserData's links in `userData` (never what they point to). */
export async function unlinkShared(userData: string): Promise<void> {
  for (const name of SHARED_FOLDERS) {
    const link = path.join(userData, name);
    const st = await fs.promises.lstat(link).catch(() => null);
    if (st?.isSymbolicLink()) {
      await fs.promises.unlink(link);
    }
  }
}

/**
 * The playback program's UserData (EmissaryRecomp.prepareForPlayback) before a start, from Play's:
 * the player's settings (Config.toml, copied each time: a change made in a replay's window is not
 * kept), the shader caches when Play's are newer (no pipelines compiled again), and Play's HD
 * texture packs (a link). prepareEmissaryLaunch then does the rest, as for Play.
 */
export async function seedPlaybackUserData(playUserData: string, userData: string): Promise<void> {
  await fs.promises.mkdir(userData, { recursive: true });
  const config = await fs.promises.readFile(path.join(playUserData, "Config.toml"), "utf8").catch(() => null);
  if (config !== null) {
    await fs.promises.writeFile(path.join(userData, "Config.toml"), config);
  }
  const cache = path.join(playUserData, "Cache");
  for (const name of await fs.promises.readdir(cache).catch(() => [] as string[])) {
    const from = path.join(cache, name);
    const to = path.join(userData, "Cache", name);
    const [a, b] = await Promise.all([
      fs.promises.stat(from).catch(() => null),
      fs.promises.stat(to).catch(() => null),
    ]);
    if (a?.isFile() && (!b || a.mtimeMs > b.mtimeMs)) {
      await fs.promises.mkdir(path.dirname(to), { recursive: true });
      await fs.promises.copyFile(from, to).catch(() => undefined);
    }
  }
  for (const name of SHARED_FOLDERS) {
    const target = path.resolve(playUserData, name);
    const link = path.join(userData, name);
    if (!(await fs.promises.lstat(link).catch(() => null)) && (await fs.promises.stat(target).catch(() => null))) {
      await fs.promises.symlink(target, link, "junction");
    }
  }
}

/** Prepares `input.userData` for a start; returns the environment the program needs. */
export async function prepareEmissaryLaunch(
  input: EmissaryLaunchInput,
  log?: (message: string) => void,
): Promise<Record<string, string>> {
  const { userData } = input;
  await fs.promises.mkdir(path.join(userData, "Codes"), { recursive: true });

  const config = path.join(userData, "Config.toml");
  const existing = await fs.promises.readFile(config, "utf8").catch(() => "");
  // Through a temporary file: a write cut short leaves the old file or the new one, never NUL bytes (#592).
  const text = emissaryConfig(existing, input.gameFolder);
  await fs.promises
    .writeFile(`${config}.tmp`, text)
    .then(() => fs.promises.rename(`${config}.tmp`, config))
    .catch(async () => {
      await fs.promises.rm(`${config}.tmp`, { force: true });
      await fs.promises.writeFile(config, text);
    });

  await linkOrReplace(input.sdCardImage, path.join(userData, "sd.raw"));

  const card = await FatImage.open(input.sdCardImage);
  try {
    const folder = input.folder ?? PPLUS_FOLDER;
    await fs.promises.writeFile(
      path.join(userData, "Codes", "RSBE01.gct"),
      await readNetplayCodeset(card, folder, input.codeset),
    );
    await fs.promises.writeFile(
      path.join(userData, "Codes", "gc.txt"),
      await netplayGeckoConfigOf(card, folder, input.bootFile),
    );
  } finally {
    await card.close();
  }

  const nand = path.join(userData, "NAND");
  await unlinkBrawlSave(nand);
  await removeTree(nand);
  await fs.promises.cp(input.netplaySave, nand, { recursive: true });
  const shared = await linkBrawlSave(nand, input.netplayNand);
  log?.(
    shared
      ? `EmissaryRecomp plays with the netplay Dolphin's Brawl save (${brawlSaveDir(input.netplayNand)})`
      : `EmissaryRecomp: no Brawl save in ${brawlSaveDir(input.netplayNand)}; it plays with P+'s template`,
  );

  const env: Record<string, string> = {
    BRAWL_ONLINE_CORE: path.resolve(input.onlineUserFolder),
  };
  if (!input.cardWrites) {
    env.BRAWL_SD_VOLATILE_WRITES = "1";
  }
  if (input.presentAtCopy) {
    env.BRAWL_EARLY_PRESENT = "0";
  }
  if (input.bootFile) {
    env.BRAWL_ONLINE_BOOT_FILE = path.resolve(input.bootFile);
  }
  return env;
}
