import type { AccountsResult, BugReportSent } from "@accounts/types";
import type { BrawlLink } from "@common/brawl_link";
import type { IsoValidity, NatType, PortMapping, Presence } from "@common/types";
import type { EmptyPayload, SuccessPayload } from "utils/ipc";
import { _, makeEndpoint } from "utils/ipc";

import type { ControllerState, ManualPortStatus, NetplayNetwork, OpenDialogOptions } from "./types";

export const ipc_checkValidIso = makeEndpoint.main(
  "checkValidIso",
  <{ path: string }>_,
  <{ path: string; valid: IsoValidity }>_,
);

/** Asks where to save, then zips the launcher's and Dolphin's logs there (null if the player cancelled). */
export const ipc_downloadLogs = makeEndpoint.main("downloadLogs", <EmptyPayload>_, <{ path: string | null }>_);

/** Sends a bug report with a zip of the logs (`AccountsManager.sendBugReport`); `uid` is the logged-in account, if any. */
export const ipc_sendBugReport = makeEndpoint.main(
  "sendBugReport",
  <{ uid: string | null; description: string }>_,
  <AccountsResult<BugReportSent>>_,
);

export const ipc_checkForUpdate = makeEndpoint.main("checkForUpdate", <EmptyPayload>_, <{ updateAvailable: boolean }>_);

/** The newer launcher version that is out (checked again if the last check is old), or null. No Dolphin starts while there is one. */
export const ipc_requiredLauncherUpdate = makeEndpoint.main(
  "requiredLauncherUpdate",
  <EmptyPayload>_,
  <{ version: string | null }>_,
);

export const ipc_installUpdate = makeEndpoint.main(
  "installUpdate",
  <EmptyPayload>_,
  <{ success: boolean; error?: string }>_,
);

export const ipc_showOpenDialog = makeEndpoint.main(
  "showOpenDialog",
  <OpenDialogOptions>_,
  <{ filePaths: string[]; canceled: boolean }>_,
);

/** Test mode: another launcher, as one of the seeder's accounts (main/test_instance.ts). */
export const ipc_openTestAccount = makeEndpoint.main("openTestAccount", <{ email: string }>_, <SuccessPayload>_);

export const ipc_clearTempFolder = makeEndpoint.main("clearTempFolder", <EmptyPayload>_, <SuccessPayload>_);

export const ipc_runNetworkDiagnostics = makeEndpoint.main(
  "runNetworkDiagnostics",
  <EmptyPayload>_,
  <{ address: string; cgnat: Presence; natType: NatType; portMapping: PortMapping }>_,
);

/** The PC's IPv4 addresses, for Settings' "Network for online games" (src-tauri/crates/main/src/netplay_networks.rs). */
export const ipc_listNetplayNetworks = makeEndpoint.main(
  "listNetplayNetworks",
  <EmptyPayload>_,
  <{ networks: NetplayNetwork[] }>_,
);

/** Whether a UDP port of this PC is open from the outside, for Settings' "Manual Port Forward". */
export const ipc_checkManualPort = makeEndpoint.main(
  "checkManualPort",
  <{ port: number }>_,
  <{ status: ManualPortStatus }>_,
);

/** The installed fonts' family names, for the theme picker's Pick Your Own list (src-tauri/crates/main/src/system_fonts.rs). */
export const ipc_listSystemFonts = makeEndpoint.main("listSystemFonts", <EmptyPayload>_, <{ families: string[] }>_);

/**
 * Windows: plays a sound of the asset cache in the launcher's own process, for its icon and its own volume in the volume
 * mixer (src-tauri/app/src/notification_sounds.rs). `played` false: the page plays it.
 */
export const ipc_playSound = makeEndpoint.main("playSound", <{ url: string; volume: number }>_, <{ played: boolean }>_);

/** Controller mode on or off (src-tauri/app/src/gamecube_adapter.rs): while it is on, the app may read a GameCube adapter. */
export const ipc_setControllerMode = makeEndpoint.main("setControllerMode", <{ on: boolean }>_, <ControllerState>_);

// Events

/** What controller mode has to know changed: a game opened or closed, or the GameCube adapter or its buttons did. */
export const ipc_controllerStateEvent = makeEndpoint.renderer("controllerState", <ControllerState>_);

export const ipc_openInNewBrowserWindow = makeEndpoint.main(
  "openInNewBrowserWindow",
  <{ url: string }>_,
  <SuccessPayload>_,
);

export const ipc_launcherUpdateFoundEvent = makeEndpoint.renderer("launcherupdate_found", <{ version: string }>_);

export const ipc_launcherUpdateDownloadingEvent = makeEndpoint.renderer(
  "launcherupdate_download",
  <{ progressPercent: number }>_,
);

/** The `brawlonline://` links that arrived (src/common/brawl_link.ts), each handed out once. */
export const ipc_takeBrawlLinks = makeEndpoint.main("takeBrawlLinks", <EmptyPayload>_, <{ links: BrawlLink[] }>_);

/** A `brawlonline://` link arrived: the renderer takes it with `takeBrawlLinks`. */
export const ipc_brawlLinkEvent = makeEndpoint.renderer("brawlLink_arrived", <EmptyPayload>_);

/** Bytes of the disc image hashed so far while `checkValidIso` verifies `path`. */
export const ipc_isoVerificationProgressEvent = makeEndpoint.renderer(
  "isoVerification_progress",
  <{ path: string; current: number; total: number }>_,
);

export const ipc_launcherUpdateReadyEvent = makeEndpoint.renderer("launcherupdate_ready", <EmptyPayload>_);

/** Downloading the update failed (the next check tries again); the bar offers the website's download meanwhile. */
export const ipc_launcherUpdateFailedEvent = makeEndpoint.renderer("launcherupdate_failed", <EmptyPayload>_);
