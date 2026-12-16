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
  title?: string;
  /** The file or folder it starts at. */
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
};

/** One of the PC's IPv4 networks, for Settings > Game > Netplay network. */
export type NetplayNetwork = {
  /** The adapter's name ("ZeroTier One [8056c2e21c000001]", "Ethernet", "ztks54inm2"). */
  name: string;
  /** "a.b.c.d/prefix": the value the setting keeps (Dolphin's `[Online] LanIP`). */
  cidr: string;
};
