/**
 * Other Games (docs/design/brawl-mods.md): rooms for whole-machine rollback sessions of any Wii or
 * GameCube game and any Brawl mod (vanilla Brawl, Brawl Minus, REX...). The launcher keeps the
 * player's games ("builds": a disc, maybe a mod's launcher and SD card), hashes them, starts our
 * Dolphin with one and the room to open or join (`--mods-room`), and shows the room from the
 * file Dolphin writes (`mods-room.json`).
 */

import type { PublicModRoom } from "@accounts/types";

import type { OnlineGameLaunchResult, PlusFamilyLaunchResult } from "../types";

/** What a player plays with (design §6.2): a GameCube controller or a Wii Remote. Dolphin plays
 * the first one of the kind plugged in, of the ones set up in its Controllers settings. */
export type ModsController = "gc" | "wiimote";

/** A GameCube port or Wii Remote set up in Dolphin's Controllers settings (dolphin_mods' controllers.rs). */
export type SetUpController = {
  /** The port or Wii Remote number (1-4). */
  index: number;
  /** Dolphin's device ("XInput/0/Gamepad"); "" for a real Wii Remote. */
  device: string;
  /** What a player calls it ("Xbox controller", "Real Wii Remote", "Keyboard + Nunchuk"). */
  label: string;
  real?: boolean;
  /** An emulated Wii Remote's extension (`[WiimoteN] Extension`), when it has one. */
  extension?: "nunchuk" | "classic";
};

/** The controllers set up in Dolphin, folded by kind. */
export type DolphinControllers = { gc: SetUpController[]; wiimote: SetUpController[] };

export type DiscPlatform = "wii" | "gamecube";

/** Each part's hash (dolphin_mods' build_hash.rs): the disc's contents' SHA-1, the launcher's SHA-256, and
 * whether there is an SD card (its contents are the room host's: not part of the build hash).
 * `sdCard` is the card's root (DolphinTool sdhash: BLAKE2b-256 of its manifest), which rooms
 * compare (docs/design/brawl-mods.md §6.5); null for no card, absent until it was hashed. */
/** `codes`: the card's codeset the build boots with (dolphin_mods' card_codes.rs `card_codes_key`), absent for none. */
export type ModBuildParts = {
  disc: string;
  launcher: string | null;
  sd: boolean;
  sdCard?: string | null;
  codes?: string | null;
};

/** A Gecko codeset on a game's SD card (dolphin_mods' card_codes.rs, docs/design/sd-only-mods.md): its .gct and its gc.txt /
 * gameconfig.txt, as paths in the card. */
export type CardCodeset = { gct: string; config: string | null };

/** A game or mod the player added in the tab (design §4). */
export type ModBuild = {
  id: string;
  /** The player's name for it, or the known game's or mod's. */
  name: string;
  /** The player gave no name: `name` follows what the build turns out to be (a known mod). */
  autoName?: boolean;
  /** The game's disc image (any format Dolphin reads). */
  discPath: string;
  /** A `.dol` or `.elf` booted instead of the disc (Minus Launcher, REX, P+ launchers), or null. */
  launcherPath: string | null;
  /** The SD card image the build reads, or null. */
  sdPath: string | null;
  /** Without a launcher, the card's codes Dolphin installs at boot (dolphin_mods' card_codes.rs): null for none on the card,
   * absent until the card was looked at. */
  cardCodes?: CardCodeset | null;
  /** From the disc's header (DolphinTool), null until read. */
  gameId?: string | null;
  /** The disc's revision (Brawl: 0, 1 or 2), from its header; absent from older settings. */
  revision?: number | null;
  gameTitle?: string | null;
  platform?: DiscPlatform | null;
  /** A Wii game's title ID (16 hex digits, a disc's or a WAD's), which names its save; absent from older settings. */
  titleId?: string | null;
  /** SHA-256 (64 hex digits) of the parts, null until hashed. */
  hash: string | null;
  /** The parts' hashes, with `hash`. */
  parts?: ModBuildParts | null;
  /** The parts' sizes and modification times when hashed: a change hashes them again. */
  hashKey: string | null;
  /** The SD card's size and modification time when its root (`parts.sdCard`) was taken. */
  sdHashKey?: string | null;
  /** Brawl Online's own Project+ (ModsManager.refreshBuiltIn): the Brawl disc set in Settings and
   * the launcher's P+ files. Always in the list, its files not the player's to change, and its SD
   * card never overwritten by a room's. Or, with `builtInGame` "brawl", Brawl itself: the Settings
   * disc alone, which runs room codes (the recommended ones first). */
  builtIn?: boolean;
  /** Which built-in game (absent: P+). */
  builtInGame?: "brawl";
  /** A game of the catalog the launcher downloaded (dolphin/games): its id there. Such a game is `builtIn` too
   * (its files are the launcher's, its card is never overwritten by a room's); deleting its files takes it out. */
  catalogId?: string;
  /** The catalog's release its files are. */
  catalogRelease?: string;
  /** The build of mm's games table its card and boot file are (dolphin_mods' plus_family.rs `identify_plus_family_card`, `rex-0.5`):
   * a game the player added that is a plugin game though no catalog game took it in. Null: none; absent: not
   * checked yet (ModsManager checks it with each hash, and once at start). */
  plusFamily?: string | null;
  /** A catalog game whose files were on this computer and are gone (deleted outside the launcher): Play downloads
   * it again. */
  missing?: boolean;
  /** The codes the player's rooms of this game run (docs/design/room-codes.md); absent until the
   * launcher first looked (it starts with the ones on in the player's own Dolphin). */
  codes?: ModBuildCodes;
};

/** A Gecko or Action Replay code (docs/design/room-codes.md). `lines`: "XXXXXXXX YYYYYYYY", or an
 * encrypted Action Replay code's "XXXX-XXXX-XXXXX". */
export type ModCode = { name: string; kind: "gecko" | "ar"; lines: string[]; author?: string; notes?: string };
/** Where a code in the Codes dialog comes from: added there, the player's own Dolphin, Brawl
 * Online's recommended codes (recommended_codes.json), Dolphin's list for the game, or the code
 * database (codes.rc24.xyz, Dolphin's Download Codes). */
export type ModCodeSource = "yours" | "own" | "recommended" | "dolphin" | "database";
/** A code a room runs, with its own copy of the lines: the list it came from changing later does
 * not change the room's. */
export type ModOnCode = ModCode & { source: ModCodeSource };
/** A game's codes: the ones on, and the ones the player added. `changed`: the player changed them
 * in the Codes dialog (false: never; absent: kept before the launcher asked, so not known).
 * `recommended`: the recommended codes on by default the game last took (recommendedKey). Until
 * the player changes them, a launcher with other recommended codes puts its own on instead. */
export type ModBuildCodes = { on: ModOnCode[]; yours: ModCode[]; changed?: boolean; recommended?: string };
/** The Codes dialog's lists of a game (the database's are fetched when that section opens).
 * `ownFiles`: the ini files Your Dolphin's came from. `exclusive`: the recommended codes (their
 * names) that are never on with one that patches the same place. */
export type ModCodeLists = {
  own: ModCode[];
  ownFiles: string[];
  recommended: ModCode[];
  dolphin: ModCode[];
  exclusive?: string[];
};

/** `cardCodes`: the codeset the player picked (absent: the card's first). */
export type ModBuildInput = Pick<ModBuild, "name" | "discPath" | "launcherPath" | "sdPath"> & {
  cardCodes?: CardCodeset | null;
};

/** A Virtual Console title's game ID starts with its console's letter: C Commodore 64, E arcade and
 * Neo Geo, F NES, J SNES, L Master System, M Mega Drive, N Nintendo 64, P TurboGrafx-16, Q its CD. */
const VIRTUAL_CONSOLE_LETTERS = "CEFJLMNPQ";

/** A Virtual Console WAD (a channel, title type 00010001, of a console's letter): it plays with a
 * GameCube controller, and a Wii Remote alone plays few of them (a Nintendo 64 game asks for a
 * Classic Controller). */
export function isVirtualConsole(build: Pick<ModBuild, "gameId" | "titleId">): boolean {
  return (
    !!build.titleId &&
    build.titleId.toLowerCase().startsWith("00010001") &&
    !!build.gameId &&
    VIRTUAL_CONSOLE_LETTERS.includes(build.gameId[0])
  );
}

/** What a game is made for: a Wii game a Wii Remote (Brawl and its mods take either: a GameCube
 * controller first; a Virtual Console game a GameCube controller), a GameCube game a GameCube
 * controller. */
export function defaultController(build: Pick<ModBuild, "gameId" | "platform" | "titleId">): ModsController {
  const brawl = !!build.gameId && build.gameId.startsWith("RSB");
  if (build.platform === "wii" && !brawl && !isVirtualConsole(build)) {
    return "wiimote";
  }
  return "gc";
}

/** What "Add a mod folder" found (dolphin_mods' folder_import.rs). */
export type ModFolderParts = { name: string; launcherPath: string | null; sdPath: string | null };

/** A slot's player as Dolphin's `mods-room.json` shows it. */
export type ModRoomPlayer = {
  displayName: string;
  connectCode: string;
  controller: ModsController | string;
  /** Its session reported where its peers reach it. */
  connected: boolean;
  /** In a lobby that has not started: it boots with the others at the start (docs/design/room-lobby.md). */
  starter?: boolean;
};

export type ModRoomSlot = {
  slot: number;
  open: boolean;
  player?: ModRoomPlayer;
};

/** A room's build as the server says it (docs/design/brawl-mods.md §6.5): with its parts, from a
 * launcher that sends them: the disc's SHA-1 and what it is ("RSBE01 Rev 1"), and the SD card's
 * root ("" for none). */
export type ModRoomBuild = {
  hash: string;
  name: string;
  disc?: string;
  discLabel?: string;
  sd?: string;
  /** The names of the codes the host's game runs (room-codes.md); absent: none, or an older host. */
  codes?: string[];
  /** Each code's key (`codeKey`), in the same order: a lobby's member finds the codes in its own lists by them
   * (docs/design/room-lobby.md). Absent: none, or an older host. */
  codeKeys?: string[];
  /** The key of the save a lobby's game starts from (dolphin_mods' room_save.rs): a member starts with the host only with the
   * same one. Absent: the game starts with no save. */
  save?: string;
};

export type ModRoom = {
  code: string;
  public: boolean;
  build: ModRoomBuild;
  /** The host's slot (1-4). */
  host: number;
  /** This player's slot (1-4). */
  you: number;
  slots: ModRoomSlot[];
  /** A lobby (docs/design/room-lobby.md): its game waits for the host's Start. Absent: an older Dolphin. */
  lobby?: boolean;
  /** Its game runs (a lobby's from its start; any other room's from its creation). Absent: an older Dolphin. */
  started?: boolean;
};

export type ModSessionPeer = { slot: number; connected: boolean; rttMs: number };

/** What this player plays with right now, as Dolphin picked it. */
export type ModLocalInput = {
  controller: ModsController;
  /** The GameCube port or Wii Remote (1-4) it is set up as. */
  index: number;
  /** Dolphin's device; "" when none of the kind is set up. */
  device: string;
  plugged: boolean;
  real: boolean;
};

/** A joiner's SD card before its join (Dolphin's SDSyncStep): checking the player's own card,
 * asking the player (the dialog), downloading the host's, writing it into the player's own
 * ("overwrite local card"). */
export type ModSdSync = {
  step: "checking" | "ask" | "downloading" | "writing" | "ready" | "failed";
  /** The share of the player's own card checked (0-1). */
  checked: number;
  /** What differs from the host's card: bytes and files, and some of those files, the most changed first. */
  bytes: number;
  files: number;
  names: string[];
  /** Seconds the download should take (a guess from the link). */
  eta_s: number;
  /** While downloading: bytes done of the total, and the rate over the last few seconds (bytes a
   * second; the players pace what they send so their game keeps its link). While writing: bytes
   * written of the total. */
  done?: number;
  total?: number;
  rate?: number;
};

export type ModSession = {
  phase?: string;
  /** A joiner whose SD card differs from the host's. */
  sd_sync?: ModSdSync;
  error?: string;
  players?: number;
  epoch?: number;
  frame?: number;
  slot?: number;
  peers?: ModSessionPeer[];
  /** How the session runs, for logs and support (absent from an older Dolphin): passes that
   * waited for the others, frames ahead of them, the speed that sets, rollbacks. */
  stall_polls?: number;
  frames_ahead?: number;
  speed?: number;
  rollbacks?: number;
  frames_resimulated?: number;
  desyncs?: number;
};

/** `<User>/Online/mods-room.json`, written by Dolphin (design §3). */
export type ModRoomStatus = {
  version: number;
  kind: "host" | "join" | "none";
  state: "joining" | "in" | "left";
  error: string;
  room: ModRoom | null;
  session: ModSession;
  /** Absent from an older Dolphin. */
  input?: ModLocalInput;
  lastRequest: { id: string; result: "ok" | "failed"; error?: string } | null;
  pid: number;
  updatedAt: string;
};

/** A request to the running Dolphin's room (`mods-request.json`). */
export type ModRoomRequest =
  | { op: "leave" }
  | { op: "kick"; slot: number }
  | { op: "slot"; slot: number; open: boolean }
  | { op: "public"; public: boolean }
  /** The host: two slots (1-4) swap players, mid-game too (the session swaps them at an epoch). */
  | { op: "move"; from: number; to: number }
  /** This player's own controller, mid-game too. */
  | { op: "controller"; controller: ModsController }
  /** Opens Dolphin's Controllers settings over the game. */
  | { op: "configure" }
  /** A joiner's answer to the SD card's dialog (session.sd_sync.step "ask"). */
  | { op: "sd-sync"; choice: "yes" | "overwrite" | "no" }
  /** The host: the lobby's game starts (docs/design/room-lobby.md). */
  | { op: "start" };

/** Hashing a build: the share done (0-1), or null while the step running reports none
 * (DolphinTool hashing a compressed disc image). */
export type ModsHashProgress = { id: string; fraction: number | null };

export type ModsState = {
  builds: ModBuild[];
  /** Our Dolphin runs a Brawl Mods room. */
  running: boolean;
  /** The room Dolphin last reported, while it runs. */
  status: ModRoomStatus | null;
  /** Why the last room ended, once Dolphin closed (a join that failed: "Room not found."), until
   * the next host or join. */
  lastError: string | null;
  /** What the player plays with (the launcher's controller menu). */
  controller: ModsController;
  /** The controllers set up in Dolphin, as last read. */
  controllers: DolphinControllers;
  /** The builds being hashed, by id, with their progress (`ModsHashProgress.fraction`): kept here,
   * so a tab opened again mid-hash shows it. */
  hashing: Record<string, number | null>;
  /** The game the running room plays (absent from an older launcher's state). */
  runningBuildId?: string | null;
  /** The tournament set the running room was opened for, by its key (`ModsHostOptions.tournament`); null for any
   * other room. While that set is being played the room is the set's: its host has no slot, remove, public or
   * move controls (mm answers "Disabled in a set."). */
  tournament?: string | null;
  /** The build hash of each of the player's discs played alone (`matchRoom`'s `discAlone`), by
   * the disc's part. */
  discAlone?: Record<string, string>;
  /** The game the player joins each room mod with (`matchRoom`'s `chosenId`), by the room's
   * build hash: picked in the room list's "Joins with" menu. */
  roomGames?: Record<string, string>;
  /** The running room is one Play opened for a search (a room for two that another search may join). */
  search?: boolean;
  /** The running Dolphin plays its game offline ("Play offline"): no room. */
  offline?: boolean;
};

export type ModsEvent =
  | { type: "state"; state: ModsState }
  | { type: "hashProgress"; progress: ModsHashProgress }
  /** A game added twice (the same hash as one already in the list): it was taken out again. */
  | { type: "duplicate"; name: string }
  /** The check started when a game was added failed (Host checks it again). */
  | { type: "hashFailed"; name: string; error: string };

/** A file the player picked for a game: its disc, its launcher, its SD card image. */
export type ModBuildFile = "disc" | "launcher" | "sd";

/** A game as it is now (a Brawl mod moved to the Settings disc just now), and its files that are gone. */
export type ModBuildFiles = { build: ModBuild; missing: ModBuildFile[] };

/** A Wii game's save in its build's store (dolphin_mods' save_import.rs), which the game plays in rooms. */
export type ModSaveInfo = {
  /** The save's folder. */
  folder: string;
  files: number;
  bytes: number;
  /** The newest file's change (ISO), or null when the game has no save yet. */
  modified: string | null;
  /** A save of the game in the player's own Dolphin that is not the one here (a Wii game's;
   * `near`: the one in the Dolphin folder the game's launcher or SD card is in,
   * `findDolphinSaveNear`; else `findOwnDolphinSave`), to import with one click. */
  ownDolphin?: { folder: string; files: number; modified: string | null; near?: boolean } | null;
};

/** The save imported, and where the one it replaced went (null: there was none). */
export type ModSaveImportResult = { save: ModSaveInfo; backup: string | null };

/** `uid`: the account that hosts, whose launcher puts the game's SD card listing on the server
 * (docs/design/brawl-mods.md §6.5), so joiners see what differs before their Dolphin starts. */
export type ModsHostOptions = {
  buildId: string;
  public: boolean;
  uid?: string;
  /** Play's own room (a search): a room for two, its other slots closed once it is open. */
  search?: boolean;
  /** The room is a tournament set's (docs/design/tournaments.md §19.5): mm opens it under the set's key
   * (`<tournament's code>/<event>/<set>`), private, for the set's players and the tournament's staff, and it runs
   * the event's codes, whatever the game's own are. */
  tournament?: { key: string; codes: ModEventCode[] };
  /** The room plays `buildId`'s disc alone, no launcher and no SD card (an event of the plain disc, hosted by a
   * player who has that disc only in a mod: room_match.rs `disc_only`, as a join). */
  discOnly?: boolean;
};

/** `key`: the set's (`<tournament's code>/<event>/<set>`); `game`: the event's. */
export type ModsHostSetOptions = { uid?: string; key: string; game: ModEventGame };
export type ModsHostSetResult = { outcome: "hosting" } | Extract<ModsJoinByCodeResult, { outcome: "no-game" }>;

/** A code an event's rooms run, as the tournament keeps it. */
export type ModEventCode = { name: string; kind: "gecko" | "ar"; lines: string[] };
/** What an Other Games event plays (an event's `settings.game`): one of the TO's games as rooms name it, and the
 * codes its sets' rooms run. */
export type ModEventGame = { build: ModRoomBuild; codes: ModEventCode[] };

/** What a joiner would download of a room's SD card, asked in the launcher before Dolphin starts
 * (docs/design/brawl-mods.md §6.5; the user's, 2026-10-19). */
export type ModSdCardCheck =
  /** The player's card is the room's (or one side has none): nothing to ask. */
  | { kind: "same" }
  /** From the host's listing: the bytes and files that differ, the largest named first
   * (`filesKnown` false when the host's card is not a FAT volume the tool reads). */
  | { kind: "differs"; bytes: number; files: number; names: string[]; filesKnown: boolean }
  /** The host's listing is not on the server (a host on an older launcher): asked without sizes. */
  | { kind: "unknown" };
/** The player's answer to the SD card question: download it, or download it and write it into
 * their own card. */
export type ModsSdChoice = "yes" | "overwrite";

/** `sdSync`: the player's answer to the SD card question, once asked; without it a join whose card
 * differs answers `sd-card` instead of starting Dolphin. `uid`: the account that joins. */
/** `discOnly`: the room plays the disc alone (room_match.ts), joined with `buildId`'s disc as its
 * own game. */
export type ModsJoinOptions = {
  buildId: string;
  code: string;
  uid?: string;
  sdSync?: ModsSdChoice;
  discOnly?: boolean;
  /** Play's join of a player waiting: when the room is gone by the time Dolphin joins, the player's own search
   * room opens instead. */
  search?: boolean;
  /** The player said Yes to the warning (`outcome: "warning"`): this game loads the host's. */
  trustHost?: boolean;
};
export type ModsJoinResult =
  | { outcome: "joining" }
  /** Joining would load the host's game (docs/design/room-lobby.md): its game has started, or this player cannot
   * boot it with the others (another game or card, or codes its own lists do not have). Ask the player, then join
   * again with `trustHost`. `codes`: the names of the room's codes. */
  | {
      outcome: "warning";
      buildId: string;
      code: string;
      hostName: string;
      codes: string[];
      roomName?: string;
      gameName: string;
    }
  /** The room's SD card differs: ask the player, then join again with `sdSync`. `roomName`: the
   * room's game, as its host named it. */
  | { outcome: "sd-card"; buildId: string; code: string; check: ModSdCardCheck; roomName?: string };
/** What joining a room whose SD card is `roomRoot` would download, for each of `buildIds` (the
 * room list's "Joins with" menu). `uid`: the account that asks. */
export type ModsRoomCardsOptions = { uid: string; roomRoot: string; buildIds: string[] };
/** A room code typed in: the room's game is looked up (`uid`: the account that asks). */
export type ModsJoinByCodeOptions = { uid: string; code: string };
export type ModsJoinByCodeResult =
  | ModsJoinResult
  /** The code is a P+ room's, not an Other Games room's (bug report #767): joined as Home's room code box joins it. */
  | { outcome: "pplus-room"; code: string }
  /** No game in the list plays the room. `closest`: the player's game of it whose `part` keeps it
   * out (the disc differs, or an SD card is on one side only), to change; none when they have no
   * such game. */
  | {
      outcome: "no-game";
      name: string;
      hash: string;
      discLabel?: string;
      closest?: { buildId: string; part: "disc" | "sd"; roomHasCard: boolean };
      /** The room, for a catalog game the player does not have: its download, then the join (an invite's). */
      room?: PublicModRoom;
    };

export interface ModsService {
  getState(): Promise<ModsState>;
  addBuild(input: ModBuildInput): Promise<ModBuild>;
  updateBuild(id: string, input: Partial<ModBuildInput>): Promise<ModBuild>;
  removeBuild(id: string): Promise<void>;
  /** A mod's Dolphin folder: its launcher and SD card, for the add dialog. */
  inspectFolder(folder: string): Promise<ModFolderParts>;
  /** Hashes the build's parts (when they changed since): progress comes as events. */
  hashBuild(id: string): Promise<ModBuild>;
  host(options: ModsHostOptions): Promise<void>;
  /** Opens a tournament set's room (docs/design/tournaments.md §19.5) with the player's own game of the event's
   * disc, checked first, and the event's codes; `no-game` when they have none that plays it. */
  hostSet(options: ModsHostSetOptions): Promise<ModsHostSetResult>;
  /** Checks (hashes) the player's games that could play this game, so they can be matched with it: an event's
   * game, before the launcher says where the player stands. Their parts come with the state. */
  checkGames(build: ModRoomBuild): Promise<void>;
  /** One of the player's games as an Other Games event names it: checked (hashed) first, with the codes it has
   * on. Throws for a game whose parts are not known. */
  eventGame(buildId: string): Promise<ModEventGame>;
  /** Plays the game offline: no room, its rooms' save. */
  playOffline(buildId: string): Promise<void>;
  /** The supported mod of Project+ the game is (mm's id and its name; dolphin_mods' plus_family.rs), or null:
   * such a game also plays online in P+'s own menus, with `playOnline`. */
  onlineBuildOf(id: string): Promise<{ id: string; name: string } | null>;
  /** Starts the game in the P+ online flow: matchmaking and rooms with players of its build. */
  playOnline(id: string): Promise<PlusFamilyLaunchResult>;
  /** Play of the game the client is switched to (mm's id; the logo's menu): the player's game of it,
   * started as `playOnline` starts one, or `notSetUp` when none of their games is one. */
  playOnlineGame(gameId: string): Promise<OnlineGameLaunchResult>;
  /** Whether one of the player's games is a supported release of that game (Play would start it). */
  hasOnlineGame(gameId: string): Promise<boolean>;
  join(options: ModsJoinOptions): Promise<ModsJoinResult>;
  /** Joins the room with this code with the game whose hash it needs, if the player has it. */
  joinByCode(options: ModsJoinByCodeOptions): Promise<ModsJoinByCodeResult>;
  /** Joins rooms of the mod whose build hash is `roomHash` with this game from now on (null: the
   * launcher's own pick again). */
  setRoomGame(roomHash: string, buildId: string | null): Promise<void>;
  /** The codesets on an SD card for a game on this disc (dolphin_mods' card_codes.rs); none for a game whose codes no card holds. */
  cardCodesets(sdPath: string, discPath: string): Promise<CardCodeset[]>;
  /** What joining the room with each game would download of its SD card, by build id. */
  checkRoomCards(options: ModsRoomCardsOptions): Promise<Record<string, ModSdCardCheck>>;
  request(request: ModRoomRequest): Promise<void>;
  /** Plays with this kind of controller from now on (the running room's at once). */
  setController(controller: ModsController): Promise<void>;
  /** Reads Dolphin's controller settings again (they may have changed in Dolphin). */
  refreshControllers(): Promise<void>;
  /** Opens Dolphin's Controllers settings: over the game while one runs, else in a Dolphin of its own. */
  configureControllers(): Promise<void>;
  /** The player closed the message saying why the last Dolphin closed: it stays gone. */
  dismissError(): Promise<void>;
  /** The game as it is now, and its files that are no longer where the player picked them (moved, renamed,
   * deleted). A Brawl mod moves to the Brawl disc set in Settings first. */
  checkFiles(id: string): Promise<ModBuildFiles>;
  /** The game's save in rooms (a Wii game, once hashed), or null when it has none to show. */
  saveInfo(id: string): Promise<ModSaveInfo | null>;
  /** Puts a save (a data.bin or a folder with one) in the game's store, the old one kept aside. */
  importSave(id: string, source: string): Promise<ModSaveImportResult>;
  /** Opens the game's save folder (made if it is not there yet). */
  openSaveFolder(id: string): Promise<void>;
  /** The game's codes and the Codes dialog's lists (room-codes.md). */
  codeLists(id: string): Promise<{ codes: ModBuildCodes; lists: ModCodeLists }>;
  /** Keeps the game's codes: its next room runs the ones on. */
  setCodes(id: string, codes: ModBuildCodes): Promise<ModBuildCodes>;
  /** The code database's codes for the game (fetched once, then from the cache). */
  databaseCodes(id: string): Promise<ModCode[]>;
  onEvent(handle: (event: ModsEvent) => void): () => void;
}
