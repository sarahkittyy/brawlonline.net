import type { LauncherUpdateMode } from "@common/launcher_update";

/** The launcher's start-up switches (ENABLE_I18N, --enable-i18n). */
export type ConfigFlags = {
  enableI18n: boolean;
};

/** A filter of the file dialog: its name, and the extensions it shows (without the dot). */
export type FileFilter = {
  name: string;
  extensions: string[];
};

/** What the file dialog (`common.showOpenDialog`) takes; it answers `{ canceled, filePaths }`. */
export type OpenDialogOptions = {
  /** (macOS: the text above the files, as its dialogs have no title.) */
  title?: string;
  /** The file or folder it starts at. Windows: a shell folder's "::{...}" too ("This PC"). */
  defaultPath?: string;
  /** The text of the button that confirms. */
  buttonLabel?: string;
  filters?: FileFilter[];
  /** What it picks and how; none given is `["openFile"]`. */
  properties?: Array<
    | "openFile"
    | "openDirectory"
    | "multiSelections"
    | "showHiddenFiles"
    | "createDirectory"
    | "promptToCreate"
    | "noResolveAliases"
    | "treatPackageAsDirectory"
    | "dontAddToRecent"
  >;
  /** macOS: the text above the dialog's buttons. */
  message?: string;
};

/** How the last launcher update went, shown once after the restart. */
export type UpdateState = {
  status: "succeeded" | "failed";
  version: string;
};

/** What the page is told about the launcher and the PC once, before it starts (window.launcher.bootstrap). */
export type AppBootstrap = {
  operatingSystem: string;
  flags: ConfigFlags;
  isDevelopment: boolean;
  isMac: boolean;
  isLinux: boolean;
  isWindows: boolean;
  /** "x64" or "arm64" (Linux has a build of each). */
  arch: string;
  locale: string;
  updateState?: UpdateState;
  /** How a launcher update is offered: installed in place, or as a download (macOS, see MAC_SELF_UPDATE). */
  launcherUpdateMode: LauncherUpdateMode;
  /** The launcher's test mode (common/test_mode.ts): previews for screenshots and tests. */
  testMode: boolean;
  /** Test mode only: a staging seeder's accounts, for the sidebar's one-click switch (`PPO_TEST_ACCOUNTS`). */
  testAccounts?: TestAccounts;
  /** Test mode only: the account this launcher logs in as at its start (`PPO_TEST_LOGIN`, a launcher opened from
   * another one's account list: src-tauri/app/src/test_accounts.rs). */
  testLogin?: { email: string; password: string };
};

/** `PPO_TEST_ACCOUNTS`' file (tools/staging/seed_tournaments.py writes it): accounts that share one password. */
export type TestAccounts = {
  password: string;
  accounts: { email: string; name: string; code: string; note?: string }[];
};

/**
 * "Manual Port Forward"'s check (src-tauri/crates/main/src/port_check.rs). "unknown": the server did not answer, so
 * nothing is said about the port.
 */
export type ManualPortStatus = "open" | "closed" | "inUse" | "unknown";

/** One of the PC's IPv4 networks, for Settings > Game > Netplay network. */
export type NetplayNetwork = {
  /** The adapter's name ("ZeroTier One [8056c2e21c000001]", "Ethernet", "ztks54inm2"). */
  name: string;
  /** "a.b.c.d/prefix": the value the setting keeps (Dolphin's `[Online] LanIP`). */
  cidr: string;
};

/** What the app tells controller mode (src-tauri/app/src/gamecube_adapter.rs). */
export type ControllerState = {
  /** A game (or a replay, or Dolphin's settings) the launcher started is open: no controller moves the launcher then. */
  gameOpen: boolean;
  /** The GameCube adapter (Wii U mode): read here, open in another program, or not there (or not looked for now). */
  adapter: "none" | "reading" | "inUse";
  /** The controllers plugged into the adapter. */
  controllers: number;
  /** What is held on any of them (lib/controller/controller_pads.ts readAdapter). */
  buttons: number;
  /** The main stick tilted furthest, -100 to 100 (right and up are positive); 0 near its middle. */
  stickX: number;
  stickY: number;
};
