import type { BugReportSent } from "@accounts/types";
import { AccountsError } from "@accounts/types";
import type { BrawlLink } from "@common/brawl_link";
import type { GamesTable } from "@common/games_table";
import { ipc_gamesTableChanged, ipc_gamesTableGet } from "@common/games_table_ipc";
import { send } from "tauri/bridge/host";

import {
  ipc_brawlLinkEvent,
  ipc_checkForUpdate,
  ipc_checkManualPort,
  ipc_checkValidIso,
  ipc_clearTempFolder,
  ipc_controllerStateEvent,
  ipc_downloadLogs,
  ipc_installUpdate,
  ipc_isoVerificationProgressEvent,
  ipc_launcherUpdateDownloadingEvent,
  ipc_launcherUpdateFailedEvent,
  ipc_launcherUpdateFoundEvent,
  ipc_launcherUpdateReadyEvent,
  ipc_listNetplayNetworks,
  ipc_listSystemFonts,
  ipc_openInNewBrowserWindow,
  ipc_openTestAccount,
  ipc_playSound,
  ipc_requiredLauncherUpdate,
  ipc_runNetworkDiagnostics,
  ipc_sendBugReport,
  ipc_setControllerMode,
  ipc_showOpenDialog,
  ipc_takeBrawlLinks,
} from "./ipc";
import type { ControllerState, OpenDialogOptions } from "./types";

export default {
  onDragStart(filePaths: string[]) {
    send("onDragStart", filePaths);
  },
  /** The start running now and the step it waits at, null once it has ended (start_watch.ts; the app watches it too). */
  tellStart(start: { what: string; step: string } | null) {
    send("ppo:start", start);
  },
  async checkValidIso(path: string) {
    const { result } = await ipc_checkValidIso.renderer!.trigger({ path });
    return result;
  },
  /** The zip's path, or null if the player cancelled the save dialog. */
  async downloadLogs(): Promise<string | null> {
    const { result } = await ipc_downloadLogs.renderer!.trigger({});
    return result.path;
  },
  /** Sends a bug report and the logs. Throws if the text did not get there; a failed zip is in the answer. */
  async sendBugReport(uid: string | null, description: string): Promise<BugReportSent> {
    const { result } = await ipc_sendBugReport.renderer!.trigger({ uid, description });
    if (!result.ok) {
      const e = result.error;
      throw new AccountsError(e.code, e.message, e.status, e.retryAfter);
    }
    return result.value;
  },
  async checkForAppUpdates(): Promise<{ updateAvailable: boolean }> {
    const { result } = await ipc_checkForUpdate.renderer!.trigger({});
    return result;
  },
  /** The newer launcher version that is out, or null; Dolphin does not start while there is one. */
  async requiredAppUpdate(): Promise<string | null> {
    const { result } = await ipc_requiredLauncherUpdate.renderer!.trigger({});
    return result.version;
  },
  async installAppUpdate(): Promise<{ success: boolean; error?: string }> {
    const { result } = await ipc_installUpdate.renderer!.trigger({});
    return result;
  },
  /** Test mode (staging): another launcher, beside this one, as one of the seeder's accounts. */
  async openTestAccount(email: string): Promise<void> {
    await ipc_openTestAccount.renderer!.trigger({ email });
  },
  async clearTempFolder() {
    const { result } = await ipc_clearTempFolder.renderer!.trigger({});
    return result;
  },
  async showOpenDialog(options: OpenDialogOptions) {
    const { result } = await ipc_showOpenDialog.renderer!.trigger(options);
    return result;
  },
  async runNetworkDiagnostics() {
    const { result } = await ipc_runNetworkDiagnostics.renderer!.trigger({});
    return result;
  },
  async listNetplayNetworks() {
    const { result } = await ipc_listNetplayNetworks.renderer!.trigger({});
    return result.networks;
  },
  async checkManualPort(port: number) {
    const { result } = await ipc_checkManualPort.renderer!.trigger({ port });
    return result.status;
  },
  /** The installed fonts' family names, sorted (read once a run). */
  async listSystemFonts(): Promise<string[]> {
    const { result } = await ipc_listSystemFonts.renderer!.trigger({});
    return result.families;
  },
  async openInNewBrowserWindow(url: string): Promise<void> {
    await ipc_openInNewBrowserWindow.renderer!.trigger({ url });
  },
  onAppUpdateFound(handle: (version: string) => void) {
    const { destroy } = ipc_launcherUpdateFoundEvent.renderer!.handle(async ({ version }) => {
      handle(version);
    });
    return destroy;
  },
  onAppUpdateDownloadProgress(handle: (percent: number) => void) {
    const { destroy } = ipc_launcherUpdateDownloadingEvent.renderer!.handle(async ({ progressPercent }) => {
      handle(progressPercent);
    });
    return destroy;
  },
  /** Progress of a running `checkValidIso` (bytes hashed), for the "Verifying" indicators. */
  onIsoVerificationProgress(handle: (progress: { path: string; current: number; total: number }) => void) {
    const { destroy } = ipc_isoVerificationProgressEvent.renderer!.handle(async (progress) => {
      handle(progress);
    });
    return destroy;
  },
  onAppUpdateReady(handle: () => void) {
    const { destroy } = ipc_launcherUpdateReadyEvent.renderer!.handle(async () => {
      handle();
    });
    return destroy;
  },
  /** The `brawlonline://` links that arrived since the last call (each is handed out once). */
  async takeBrawlLinks(): Promise<BrawlLink[]> {
    const { result } = await ipc_takeBrawlLinks.renderer!.trigger({});
    return result.links;
  },
  /** A `brawlonline://` link arrived: take it with `takeBrawlLinks`. */
  onBrawlLink(handle: () => void) {
    const { destroy } = ipc_brawlLinkEvent.renderer!.handle(async () => {
      handle();
    });
    return destroy;
  },
  onAppUpdateFailed(handle: () => void) {
    const { destroy } = ipc_launcherUpdateFailedEvent.renderer!.handle(async () => {
      handle();
    });
    return destroy;
  },
  /** Plays a sound of the asset cache (`assetUrl`) at 0-1 in the launcher's own process; false when the page has to. */
  async playSound(url: string, volume: number): Promise<boolean> {
    const { result } = await ipc_playSound.renderer!.trigger({ url, volume });
    return result.played;
  },
  /** Controller mode on or off; answers how things are now (`onControllerState` tells every change). */
  async setControllerMode(on: boolean): Promise<ControllerState> {
    const { result } = await ipc_setControllerMode.renderer!.trigger({ on });
    return result;
  },
  onControllerState(handle: (state: ControllerState) => void) {
    const { destroy } = ipc_controllerStateEvent.renderer!.handle(async (state) => {
      handle(state);
    });
    return destroy;
  },
  /** mm's games table the app plays from (its start waits a few seconds for the server's): `ppo_accounts::games_table`. */
  async getGamesTable(): Promise<GamesTable> {
    const { result } = await ipc_gamesTableGet.renderer!.trigger({});
    return result;
  },
  /** The app put a new games table in place (the server's changed). */
  onGamesTableChange(handle: (table: GamesTable) => void) {
    const { destroy } = ipc_gamesTableChanged.renderer!.handle(async (table) => {
      handle(table);
    });
    return destroy;
  },
};
