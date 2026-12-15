import type { TestModeOptions } from "@common/test_mode";
import path from "path";

import { LOGGING_CONFIG_ARGS } from "../netplay_args";
import type { CardCodesFiles } from "./card_codes";
import type { ModTextures } from "./mod_textures";
import type { ModBuild, ModRoomBuild, ModsController, ModsSdChoice } from "./types";

/** What Dolphin's `--mods-room` takes (the JSON of PPR_MODS_ROOM, docs/design/brawl-mods.md §3),
 * the build with its parts for the room (§6.5). */
export type ModsRoomArg =
  | {
      host: true;
      build: ModRoomBuild;
      public: boolean;
      controller: ModsController;
      /** The codes every machine of the room runs (docs/design/room-codes.md); absent: none. */
      codes?: { name: string; kind: "gecko" | "ar"; lines: string[] }[];
      /** Each code's key (code_keys.ts), for joiners to find them in their own lists. */
      codeKeys?: string[];
      /** The game waits for the host's Start (docs/design/room-lobby.md). */
      lobby?: boolean;
      /** The folder of the save files the lobby's game starts from (room_save.ts; `build.save` is their key). */
      start_save?: string;
      /** `start_save` is the host's store as it is: a host who starts the lobby alone plays the store itself (its
       * Mii data and Brawl's collect.vff too). Without `start_save`: the store has no save, and the host's game keeps
       * what it writes in it, with other players too (bug report #725). */
      start_save_is_store?: boolean;
    }
  /** `sd_sync`: the player's answer to the SD card question, asked before Dolphin started (Dolphin
   * asks through the room's status when it is left out: a card that only turned out different
   * there). */
  | {
      join: string;
      build: ModRoomBuild;
      controller: ModsController;
      sd_sync?: ModsSdChoice;
      /** A file with the room card's listing the launcher fetched for the question: Dolphin uses
       * it instead of asking the players for the same list (MachineSession's SDSyncStep). */
      sd_listing?: string;
      /** It boots with a lobby's players at its start (docs/design/room-lobby.md), on these codes: the room's, from
       * this player's own lists. */
      starter?: boolean;
      codes?: { name: string; kind: "gecko" | "ar"; lines: string[] }[];
      /** A starter's: the folder of the save files the lobby's game starts from, the room's (`build.save`). */
      start_save?: string;
    };

/** Where a game played offline keeps its save: the store a room's session starts from and writes back to
 * (`<User>/Saves/<16 hex>`, save_import.ts), so offline and rooms play the same save. A Wii game's store is laid out
 * as a NAND (`title/<hi>/<lo>/data`) and is its NAND; a GameCube game's memory card is the store's `GC` folder. */
export type ModsOfflineSaves = { wiiNand: string } | { gcCard: string };

export type ModsArgsInput = {
  /** Arguments selecting the User folder (`-u <User>`), shared with Play (the login, the settings). */
  userArgs: string[];
  build: Pick<ModBuild, "discPath" | "launcherPath" | "sdPath">;
  /** The mod's own Dolphin folder's HD textures (mod_textures.ts), or null for the User folder's. */
  textures?: ModTextures | null;
  /** The card's codes copied out of it (card_codes.ts), for a build that boots with them; null for none. */
  cardCodes?: CardCodesFiles | null;
  /** The room to open or join; null: the game alone, offline (Other Games' "Play offline"), on `offline`'s save. */
  room: ModsRoomArg | null;
  offline?: ModsOfflineSaves;
  testMode: Pick<TestModeOptions, "active" | "harnessPort" | "dolphinExtraArgs">;
};

/** Dolphin splits `-C` values at '=': such a path would be cut short. */
function configPath(file: string, what: string): string {
  const resolved = path.resolve(file);
  if (resolved.includes("=")) {
    throw new Error(`The ${what} path cannot contain "=": ${resolved}`);
  }
  return resolved;
}

/**
 * Dolphin's command line for a Brawl Mods room: the build's SD card (or none), the mod folder's
 * `Load` folder with custom textures on when it has a pack for the game, the disc as the default
 * ISO (a launcher `.dol` boots it), the launcher or the disc itself as what to boot, and the room.
 * Settings go in Dolphin's command-line config layer (`-C`), not its ini files, so Play keeps P+'s.
 * Offline (no room): the game's own save store instead of the User folder's NAND, whose Brawl save is P+'s.
 */
export function buildModsDolphinArgs(input: ModsArgsInput): string[] {
  const { build } = input;
  const args = [...input.userArgs, ...LOGGING_CONFIG_ARGS];
  if (build.sdPath) {
    args.push(
      "-C",
      `Dolphin.General.WiiSDCardPath=${configPath(build.sdPath, "SD card")}`,
      "-C",
      "Dolphin.Core.WiiSDCard=True",
      "-C",
      "Dolphin.Core.WiiSDCardEnableFolderSync=False",
    );
  } else {
    args.push("-C", "Dolphin.Core.WiiSDCard=False");
  }
  // A path with "=" would be cut short: the textures are left out rather than the room.
  const load = input.textures ? path.resolve(input.textures.loadPath) : null;
  if (load && !load.includes("=")) {
    args.push("-C", `Dolphin.General.LoadPath=${load}`, "-C", "Graphics.Settings.HiresTextures=True");
  }
  // The card's codes, installed at boot as Gecko OS did (Dolphin's CardCodes.cpp): only for the disc, not a launcher.
  if (input.cardCodes && !build.launcherPath) {
    args.push("-C", `Dolphin.Core.CardCodes=${configPath(input.cardCodes.gct, "codes")}`);
    if (input.cardCodes.config) {
      args.push("-C", `Dolphin.Core.CardCodesConfig=${configPath(input.cardCodes.config, "codes")}`);
    }
  }
  const disc = configPath(build.discPath, "disc");
  args.push("-C", `Dolphin.Core.DefaultISO=${disc}`);
  args.push("-e", build.launcherPath ? path.resolve(build.launcherPath) : disc);
  if (input.room) {
    args.push("--mods-room", JSON.stringify(input.room));
  } else if (input.offline && "wiiNand" in input.offline) {
    args.push("-C", `Dolphin.General.NANDRootPath=${configPath(input.offline.wiiNand, "save")}`);
  } else if (input.offline) {
    // The override is the card's folder as it is (GCIFolderAPath would get a region folder added): a GCI folder card.
    args.push(
      "-C",
      "Dolphin.Core.SlotA=8",
      "-C",
      `Dolphin.Core.GCIFolderAPathOverride=${configPath(input.offline.gcCard, "save")}`,
    );
  }
  if (input.testMode.active) {
    if (input.testMode.harnessPort !== null) {
      args.push("--harness-port", String(input.testMode.harnessPort));
    }
    args.push(...input.testMode.dolphinExtraArgs);
  }
  return args;
}
