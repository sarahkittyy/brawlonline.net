export const ModsMessages = {
  tabLabel: () => "Games",
  /** The tab with the number of public rooms, once the room list has loaded. */
  tabLabelWithCount: (count: number) => `Games (${count})`,
  intro: () =>
    "Play any Wii/GCN game with rollback (ex. NSMB Wii, REX, Brawl Minus, vBrawl). The whole game is shared. Players can drop in and out whenever they'd like, like plugging in a controller. Everyone in a room needs the exact same game.",
  yourBuilds: () => "Your games",
  addBuild: () => "Add game",
  addBuildTooltip: () => "A Wii or GameCube disc image.",
  addFolder: () => "Add mod folder",
  addFolderTooltip: () => "A Brawl mod's Dolphin folder, like Brawl Minus or REX.",
  noBuilds: () => "Add a game or a mod folder to play.",
  notHashed: () => "Not checked yet",
  hashTooltip: (_hash: string) => "The game's hash. All your friends need the exact same hash.",
  partsTooltip: () =>
    "Rooms compare these: the disc must be the same, and a different SD card is downloaded from the host when you join.",
  checking: (percent: number) => `Checking files… ${percent}%`,
  unpacking: (percent: number) => `Unpacking… ${percent}%`,
  checkingDisc: () => "Checking the disc…",
  hashFailed: (name: string, error: string) => `Couldn't check ${name}: ${error}`,
  edit: () => "Edit",
  editTooltip: () => "Change this game's name or files.",
  // Brawl Online's own Project+ (ModsManager.refreshBuiltIn): the Brawl disc from Settings and the
  // launcher's P+ files.
  builtInFiles: () => "Brawl Online's Project+",
  editBuiltInTooltip: () => "Its save data.",
  builtInHelp: () =>
    "Built into Brawl Online: your Brawl disc from Settings with the launcher's own Project+ files. Rooms never change them. To use another Brawl disc, change it in Settings.",
  // The built-in Brawl (ModBuild.builtInGame "brawl"): the Settings disc alone.
  builtInBrawlHelp: () =>
    "Built into Brawl Online: your Brawl disc from Settings. To use another Brawl disc, change it in Settings.",
  close: () => "Close",
  remove: () => "Remove",
  removeTooltip: () => "Remove this game from the list (your files stay where they are).",
  host: () => "Host",
  hostTooltip: () => "Open a room for this game.",
  join: () => "Join",
  joinTooltip: () => "Join the room with this code. Its game is found among yours.",
  roomCode: () => "Room code",
  publicRoom: () => "Public",
  privateRoom: () => "Private",
  publicRoomTooltip: () => "Public rooms are listed for everyone. Private rooms need the code.",
  controller: () => "Controller",
  gameCube: () => "GameCube controller",
  wiiRemote: () => "Wii Remote",
  realWiiRemote: () => "Real Wii Remote",
  configure: () => "Configure",
  notSetUp: () => "Not set up yet",
  noneSetUp: (kind: string) => `No ${kind} set up in Dolphin: pick Configure.`,
  notPluggedIn: (kind: string) => `No ${kind} plugged in.`,
  playingWith: (label: string) => `Playing with: ${label}`,
  gameNeedsWiiRemote: () => "This game may need a Wii Remote.",
  parts: (disc: string, launcher: string | null, sd: string | null) =>
    [disc, launcher, sd].filter((p): p is string => !!p).join(" · "),

  // The games sidebar and the picked game's panel (docs/design/play-anything.md; Sarah's board, 2026-12-02).
  playOffline: () => "Play offline",
  download: () => "Download",
  // A game of Home's chips not on this computer: its first click asks, the second downloads (Sarah's wording).
  downloadAsk: () => "Download?",
  openGameFolder: () => "Open game folder",
  deleteLocally: () => "Delete locally",
  deleteGameTitle: (name: string) => `Delete ${name}?`,
  // Watching a live game of a mod not on this computer asks first, as Delete does (bug report #886). New wording.
  downloadGameTitle: (name: string) => `Download ${name}?`,
  yes: () => "Yes",
  no: () => "No",
  // Create room for a game the main page has rooms of too (Sarah's words, 2026-12-29).
  mainPageTitle: () => "This game can be played from the Play page",
  mainPageBody: () =>
    "Creating a room here will use whole-machine rollback, enabling things like co-op Subspace Emissary. If you don't need that and just want to play versus, the Play page's rooms are faster and have less input lag.",
  mainPageContinue: () => "Create a room here anyway?",
  dontShowAgain: () => "Don't show this again",
  orderPlayers: () => "Player count",
  orderName: () => "A-Z",
  orderRecent: () => "Most recent",
  downloadingGame: (done: string, total: string) => `Downloading ${done} / ${total}`,
  // A catalog game whose files were deleted outside the launcher (2026-12-02); Play downloads it again. New wording,
  // for her review.
  gameFilesMissing: () => "Files are missing.",
  // A built-in game needs the Brawl disc of Settings.
  needsBrawlDisc: () => "Set your Brawl disc in Settings first.",
  catalogUnreachable: () => "Can't reach the server right now.",

  // The room.
  yourRoom: () => "Your room",
  opening: () => "Starting Dolphin…",
  /** The room panel until Dolphin's room file says the room: no window opens before the host's Start. */
  openingRoom: () => "Opening the room…",
  joiningRoom: () => "Joining the room…",
  inRoom: (code: string) => `Room ${code}`,
  copyCode: () => "Copy code",
  dismiss: () => "Dismiss",
  copied: () => "Copied",
  slot: (n: number) => `Player ${n}`,
  openSlot: () => "Open",
  closedSlot: () => "Closed",
  you: () => "you",
  hostLabel: () => "host",
  joiningPlayer: () => "joining",
  ping: (ms: number) => `${Math.round(ms)} ms`,
  kick: () => "Kick",
  kickTooltip: () => "Remove this player from the room. They can't come back for 10 minutes.",
  closeSlot: () => "Close slot",
  openSlotAction: () => "Open slot",
  leave: () => "Leave",
  // A lobby (docs/design/room-lobby.md; Sarah's board, 2026-12-04). New, for Sarah's review: the host's Start, and
  // what the others see until it.
  start: () => "Start",
  lobbyWaiting: () => "Waiting for the host to start the game.",
  // Joining loads the host's game: a game that has started, or a lobby this player's game cannot start with. New,
  // for Sarah's review (built on her SD card warning, sdSyncWarning).
  joinWarningTitle: (host: string) => (host ? `Join ${host}'s room?` : "Join this room?"),
  joinWarning: () =>
    "(!) Joining loads the host's game and codes on your Wii. Only join a friend you trust, never a stranger.",
  leaveTooltip: () => "Leave the room. Dolphin keeps running; close it to stop.",
  left: () => "You left the room.",
  sessionError: (why: string) => `The session ended: ${why}`,
  buildName: (name: string, hash: string) => (name ? `${name} (${hash})` : hash),

  // Adding a build.
  addBuildTitle: () => "Add a game",
  addModTitle: () => "Add a mod",
  editBuildTitle: () => "Edit game",
  save: () => "Save",
  name: () => "Name",
  namePlaceholder: () => "Leave empty to use the game's name",
  disc: () => "Disc image",
  discHelp: () => "The game's disc image.",
  // Sarah's words (board, 2026-12-04): fills the empty disc box with the Brawl disc of Settings.
  myBrawlDisc: () => "Use my Brawl disc",
  launcher: () => "Mod launcher (optional)",
  launcherHelp: () => "A mod's .dol or .elf. Leave empty to play the disc.",
  sdCard: () => "SD card image (optional)",
  sdCardHelp: () => "The mod's SD card image, if it has one.",
  // A file of the game is no longer where it was picked (Sarah's words, 2026-12-02 board, for the disc).
  discMissing: () => "ISO is missing. Select a new one.",
  launcherMissing: () => "Launcher is missing. Select a new one.",
  sdCardMissing: () => "SD card is missing. Select a new one.",
  // The SD card has no codes for the game (Add a game's codes line, docs/design/sd-only-mods.md).
  cardCodesNone: () => "None",
  clear: () => "Clear",
  cancel: () => "Cancel",
  add: () => "Add",
  duplicate: (name: string) => `You already have this game: ${name}.`,
  dolphinOpen: () => "Dolphin is already open. Close it first.",

  // The game's save in rooms (the edit window).
  saveData: () => "Save data",
  saveNone: () => "No save yet. Rooms you host make one, or import your own.",
  saveSummary: (files: number, modified: string) =>
    `${files} ${files === 1 ? "file" : "files"}, last changed ${modified}`,
  saveLoading: () => "Reading the save…",
  saveNotReady: () => "You can import a save once the game has been checked.",
  saveHelp: () =>
    "Rooms you host play this save and keep your progress. When you join someone else's room, you play their save.",
  importSave: () => "Import save",
  importSaveFile: () => "From a data.bin file…",
  importSaveFolder: () => "From a Dolphin folder…",
  ownDolphinSave: (modified: string) =>
    `Your own Dolphin has another save of this game${
      modified ? ` (last changed ${modified})` : ""
    }. Import save > From your Dolphin uses it here.`,
  importOwnDolphinSave: (modified: string) => `From your Dolphin${modified ? ` (${modified})` : ""}`,
  nearDolphinSave: (modified: string) =>
    `The Dolphin folder this game is in has another save of it${
      modified ? ` (last changed ${modified})` : ""
    }. Import save > From its Dolphin folder uses it here.`,
  importNearDolphinSave: (modified: string) => `From its Dolphin folder${modified ? ` (${modified})` : ""}`,
  saveFileFilter: () => "Wii save (data.bin)",
  importGcSaveFile: () => "From a .gci file or memory card…",
  gcSaveFileFilter: () => "GameCube save (.gci) or memory card (.raw, .gcp)",
  openSaveLocation: () => "Open save location",
  replaceSaveTitle: () => "Replace this save?",
  replaceSave: (summary: string) =>
    `This game already has a save (${summary}). It will be moved to a backup folder, and the save you picked takes its place.`,
  replace: () => "Replace",
  saveImported: () => "Save imported. Rooms you host will use it.",

  // Public rooms.
  publicRooms: () => "Rooms",
  publicRoomsLoggedOut: () => "Log in to see the public rooms.",
  logIn: () => "Log in",
  publicRoomsLoading: () => "Loading rooms…",
  publicRoomsUnreachable: () => "Can't reach the server right now.",
  publicRoomsNone: () => "No public rooms right now. Host one above!",
  roomPlayers: (players: number, open: number) => `${players}/${open}`,
  noGame: () => "No game",
  yourRoomLabel: () => "Your room",
  dragTooltip: () => "Drag to another slot to move this player.",
  yourRoomTooltip: () => "You're in this room.",
  roomHost: (name: string) => `${name}'s room`,
  needBuild: (name: string, hash: string) => `You don't have this game: ${name ? `${name} ` : ""}(${hash}).`,
  noMatchingGameTitle: () => "You don't have any game matching this hash!",
  noMatchingGame: (name: string, hash: string) =>
    `This room plays ${name || "a game"} (${hash.slice(0, 8)}). Add the exact same game (or mod) to join it.`,
  // A code typed in whose room plays the player's game with another disc or SD card (bug #158).
  gameDiffersTitle: () => "Your game is different from the room's",
  changeGame: () => "Change it",
  ok: () => "OK",
  joinPublicTooltip: (build: string) => `Start Dolphin with ${build} and join this room.`,
  // The room list's "Joins with" (Sarah's board, 2026-11-01): which of the player's games joins a
  // room, and a menu to pick another.
  joinsWith: () => "Joins with",
  joinsWithTooltip: () => "Pick which of your games joins this room.",
  joinWithTitle: () => "Join this room with",
  joinWithPickTooltip: () => "More than one of your games can play this room: pick the one to join with.",
  sameModBadge: () => "SAME MOD",
  builtInBadge: () => "BUILT IN",
  joinWithSameMod: () => "The room's mod.",
  joinWithOtherMod: () => "Another launcher than the room's.",
  joinWithCardSame: () => "Same SD card as the room.",
  joinWithCardSmall: (files: number) =>
    `${files} ${files === 1 ? "file" : "files"} of the SD card differ: downloaded for this room only.`,
  joinWithCardBig: () => "Most of the room's SD card to download: probably another mod or release.",
  joinWithCardUnknown: () => "The SD card differs: its size shows when you join.",
  joinWithChecking: () => "Checking the SD card…",
  joinWithSizeSame: () => "same card",
  joinWithRemember: () => "Use my pick for every room of this mod",

  // A room's parts (docs/design/brawl-mods.md §6.5): the disc must match, the SD card is synced.
  discPart: (gameId: string | undefined) => (gameId?.startsWith("RSB") ? "Brawl" : "Disc"),
  sdPart: () => "SD card",
  partHash: (part: string, hash: string) => `${part}: ${hash.slice(0, 6)}`,
  discMatches: () => "Your disc image matches the room's.",
  discDiffers: (label: string | undefined) =>
    `You don't have a disc image that matches this room.${label ? ` The room plays ${label}.` : ""}`,
  discDiffersGame: (label: string | undefined) =>
    `The disc images don't match. Make sure you both have the same version of the game.${
      label ? ` The room plays ${label}.` : ""
    }`,
  sdMatches: () => "Your SD card matches the room's.",
  sdDiffers: () => "SD cards do not match. You can download the host's card when you join.",
  sdMissing: () => "The room's game has an SD card, and yours has none. Add the mod's SD card to your game.",
  sdExtra: () => "The room's game has no SD card, and yours has one.",
  fixPartTooltip: () => "Click to change it in your game.",
  noJoinDisc: () => "Wrong disc",

  // Joining with an SD card that differs: asked before Dolphin starts (dolphin_mods' sd_listing.rs), or by
  // Dolphin (its sd_sync) for a card that only turned out different there.
  sdSyncTitle: () => "Your SD card is different",
  sdAskBody: (mb: string, files: number) =>
    `Your SD card is ${mb} different from the host's (${files} ${files === 1 ? "file" : "files"}). Download it?`,
  sdAskBodyNoFiles: (mb: string) => `Your SD card is ${mb} different from the host's. Download it?`,
  sdAskBodyUnknown: () => "Your SD card is different from the host's. Download theirs?",
  // Said with a difference over SD_BIG_DIFFERENCE_BYTES (Dolphin's chat says it too).
  sdBigDifference: () => "Too big? You might have an entirely different version than the host.",
  // The same, after the question's "Download it?" (the user's wording, 2026-10-19).
  sdBigDifferenceQuestion: () => "If it's too big, you might have an entirely different version than the host.",
  sdSyncBody: (mb: string, files: number, eta: string) =>
    `Your SD card is ${mb} different from the host's (${files} ${
      files === 1 ? "file" : "files"
    }). Download it? ETA: ${eta}`,
  sdSyncWarning: () =>
    "(!) SD cards can be used to run code on your Wii. Only download from a friend you trust, never a stranger.",
  sdSyncFiles: () => "Files that differ:",
  sdSyncMoreFiles: (n: number) => `…and ${n} more`,
  sdSyncNo: () => "No",
  sdSyncYes: () => "Yes",
  sdSyncOverwrite: () => "Yes, and overwrite local card",
  sdSyncOverwriteGame: (game: string) => `Yes, and overwrite ${game}'s card`,
  // Which of the player's games joins (the one on the room's disc), and the room's.
  sdSyncGames: (game: string, room?: string) =>
    room && room !== game
      ? `This room plays ${room}. You're joining with your ${game}.`
      : `You're joining with your ${game}.`,
  sdSyncBuiltInKept: (game: string) =>
    `${game}'s files stay as they are: the host's card is only used for this room, and downloaded again next time.`,
  sdSyncChecking: (percent: number) => `Checking your SD card… ${percent}%`,
  sdSyncDownloading: (percent: number, rate: string, eta: string) =>
    `Downloading the host's SD card… ${percent}% · ${rate} · ${eta} left`,
  // Bug report #498: "Yes, and overwrite local card" writes the downloaded card into the player's
  // own after the download (gigabytes when the card's files moved). New, for Sarah's review.
  sdSyncWriting: (percent: number) => `Writing the host's SD card into yours… ${percent}%`,
  rate: (bytesPerSecond: number) =>
    bytesPerSecond >= 1024 * 1024
      ? `${(bytesPerSecond / 1024 ** 2).toFixed(1)} MB/s`
      : `${Math.max(1, Math.round(bytesPerSecond / 1024))} KB/s`,
  megabytes: (bytes: number) =>
    bytes >= 1024 * 1024 * 1024
      ? `${(bytes / 1024 ** 3).toFixed(1)} GB`
      : `${Math.max(1, Math.round(bytes / 1024 ** 2))} MB`,
  duration: (seconds: number) =>
    seconds < 60
      ? `${Math.max(1, Math.round(seconds))} seconds`
      : `${Math.round(seconds / 60)} ${Math.round(seconds / 60) === 1 ? "minute" : "minutes"}`,
};
