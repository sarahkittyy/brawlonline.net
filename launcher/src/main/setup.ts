import type { AccountsManager } from "@accounts/accounts_manager";
import { IsoValidity } from "@common/types";
import { BrawlbackFiles } from "@dolphin/brawlback/install";
import { BRAWLBACK_FOLDER } from "@dolphin/brawlback/setup";
import { EMISSARY_FOLDER, EMISSARY_PLAYBACK_FOLDER } from "@dolphin/emissary/emissary";
import { describeSdCard } from "@dolphin/install/sd_card";
import type { DolphinManager } from "@dolphin/manager";
import { DolphinLaunchType } from "@dolphin/types";
import type { SettingsManager } from "@settings/settings_manager";
import { format } from "date-fns";
import { app, BrowserWindow, dialog, ipcMain, nativeImage, screen, shell } from "electron";
import electronLog from "electron-log";
import type { ProgressInfo, UpdateInfo } from "electron-updater";
import { autoUpdater } from "electron-updater";
import os from "os";
import path from "path";

import type { AppUpdater } from "./app_updater";
import { INSTALLER_LOG_FILE } from "./app_updater";
import { getAppBootstrap } from "./bootstrap";
import type { BrowserWindowManager } from "./browser_window_manager";
import { checkIso, isoGameDataReader } from "./check_iso";
import { describeDisplays, describeDisplaySession, describeGpuStatus } from "./drawing_info";
import type { ConfigFlags } from "./flags/flags";
import { driverEventsText, kernelGpuEventsText } from "./gpu_driver_events";
import {
  ipc_checkForUpdate,
  ipc_checkValidIso,
  ipc_clearTempFolder,
  ipc_downloadLogs,
  ipc_installUpdate,
  ipc_launcherUpdateDownloadingEvent,
  ipc_launcherUpdateFoundEvent,
  ipc_launcherUpdateReadyEvent,
  ipc_listNetplayNetworks,
  ipc_openInNewBrowserWindow,
  ipc_requiredLauncherUpdate,
  ipc_runNetworkDiagnostics,
  ipc_sendBugReport,
  ipc_showOpenDialog,
} from "./ipc";
import type { ArchiveFile } from "./logs_archive";
import {
  BUG_REPORT_MAX_FILE_BYTES,
  dolphinUserFiles,
  emissaryFiles,
  folderFiles,
  logsArchiveBuffer,
  macCrashReports,
  writeLogsArchive,
} from "./logs_archive";
import { listNetplayNetworks } from "./netplay_networks";
import type { NetworkDiagnostics } from "./network_report";
import { BUG_REPORT_NETWORK_TIMEOUT_MS, networkReportText } from "./network_report";
import { clearTempFolder } from "./util";

const log = electronLog.scope("main/listeners");
const isMac = process.platform === "darwin";

const TRANSPARENT_PIXEL_PNG =
  "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

export default function setupMainIpc({
  dolphinManager,
  settingsManager,
  flags,
  browserWindowManager,
  appUpdater,
  accountsManager,
}: {
  dolphinManager: DolphinManager;
  settingsManager: SettingsManager;
  flags: ConfigFlags;
  browserWindowManager: BrowserWindowManager;
  appUpdater: AppUpdater;
  accountsManager: AccountsManager;
}) {
  ipcMain.on("onDragStart", (event, files: string[]) => {
    // The Electron.Item type declaration is missing the files attribute
    // so we'll just cast it as unknown for now.
    event.sender.startDrag({
      files,
      // Slippi drags with its file icon; a transparent pixel keeps drag-and-drop working without art.
      icon: nativeImage.createFromDataURL(TRANSPARENT_PIXEL_PNG),
    } as unknown as Electron.Item);
  });

  ipcMain.on("getAppBootstrapSync", (event) => {
    event.returnValue = getAppBootstrap(flags, appUpdater.getUpdateState());
  });

  ipc_checkValidIso.main!.handle(async ({ path: isoPath }) => {
    // Make sure we have a valid path
    if (!isoPath) {
      return { path: isoPath, valid: IsoValidity.UNVALIDATED };
    }

    return { path: isoPath, valid: await checkIso(isoPath, isoGameDataReader(dolphinManager)) };
  });

  ipc_downloadLogs.main!.handle(async () => {
    const stamp = format(new Date(), "yyyy-MM-dd-HHmm");
    const { canceled, filePath } = await dialog.showSaveDialog({
      defaultPath: path.join(app.getPath("downloads"), `brawl-online-logs-${stamp}.zip`),
      filters: [{ name: "Zip", extensions: ["zip"] }],
    });
    if (canceled || !filePath) {
      return { path: null };
    }
    await writeLogsArchive(filePath, await logFiles(dolphinManager, settingsManager, flags));
    shell.showItemInFolder(filePath);
    return { path: filePath };
  });

  ipc_sendBugReport.main!.handle(async ({ uid, description }) => {
    // Runs while the report's text is sent; the zip waits for it up to BUG_REPORT_NETWORK_TIMEOUT_MS.
    const network = bugReportNetworkText();
    const req = {
      description,
      launcherVersion: `${app.getVersion()}${app.isPackaged ? "" : " (development)"}`,
      platform: `${getAppBootstrap(flags).operatingSystem} ${process.arch}`,
    };
    const sent = await accountsManager.sendBugReport(uid, req, async () =>
      logsArchiveBuffer(
        [
          ...(await logFiles(dolphinManager, settingsManager, flags)),
          { name: "network.txt", source: { text: await network } },
        ],
        BUG_REPORT_MAX_FILE_BYTES,
      ),
    );
    if (!sent.ok) {
      log.warn(`Bug report not sent: ${sent.error.message}`);
    } else if (sent.value.logsSent) {
      log.info(`Bug report #${sent.value.id} sent with its logs`);
    } else {
      log.warn(`Bug report #${sent.value.id} sent, its logs not: ${sent.value.logsError}`);
    }
    return sent;
  });

  // check for updates
  autoUpdater.on("update-available", (info: UpdateInfo) => {
    ipc_launcherUpdateFoundEvent.main!.trigger({ version: info.version }).catch(log.warn);
  });

  autoUpdater.on("download-progress", async (progress: ProgressInfo) => {
    if (progress.total !== 0) {
      ipc_launcherUpdateDownloadingEvent
        .main!.trigger({
          progressPercent: progress.percent,
        })
        .catch(log.warn);
    }
  });

  autoUpdater.on("update-downloaded", (info: UpdateInfo) => {
    ipc_launcherUpdateReadyEvent.main!.trigger({}).catch(log.warn);
    // Installing needs pendingUpdateVersion (and the next start checks it), so it is written first.
    settingsManager
      .updateSetting("pendingUpdateVersion", info.version)
      .then(() => appUpdater.installWhenIdle(info.version))
      .catch(log.error);
  });

  ipc_installUpdate.main!.handle(async () => {
    try {
      log.info("Installing update via quitAndInstall");
      await appUpdater.quitAndInstall();
      return { success: true };
    } catch (err) {
      log.error("Failed to install update:", err);
      return { success: false, error: err instanceof Error ? err.message : String(err) };
    }
  });

  ipc_checkForUpdate.main!.handle(async () => {
    return await appUpdater.checkForUpdates(true);
  });

  ipc_requiredLauncherUpdate.main!.handle(async () => {
    return { version: (await appUpdater.requiredUpdate()) ?? null };
  });

  ipc_clearTempFolder.main!.handle(async () => {
    try {
      await clearTempFolder();
    } catch (err) {
      log.error(err);
      throw err;
    }
    return { success: true };
  });

  ipc_showOpenDialog.main!.handle(async (options) => {
    const { canceled, filePaths } = await dialog.showOpenDialog(options);
    return { canceled, filePaths };
  });

  ipc_runNetworkDiagnostics.main!.handle(async () => {
    return (await loadNetworkDiagnostics()).getNetworkDiagnostics();
  });

  ipc_listNetplayNetworks.main!.handle(async () => {
    return { networks: listNetplayNetworks() };
  });

  ipc_openInNewBrowserWindow.main!.handle(async ({ url }: { url: string }) => {
    await browserWindowManager.openInNewBrowserWindow(url);
    return { success: true };
  });
}

/**
 * The network check's module (UPnP/NAT-PMP, STUN and the HTTP client under them: about a fifth of
 * main.js), loaded when a check runs instead of at every start.
 */
const loadNetworkDiagnostics = () => import("./network_diagnostics");

/** The network check for a bug report's network.txt; never rejects. */
async function bugReportNetworkText(): Promise<string> {
  let timer: NodeJS.Timeout | undefined;
  const timeout = new Promise<null>((resolve) => {
    timer = setTimeout(() => resolve(null), BUG_REPORT_NETWORK_TIMEOUT_MS);
  });
  // What the check has found so far, written as it is if the timeout comes first.
  const found: Partial<NetworkDiagnostics> = {};
  try {
    const { getNetworkDiagnostics } = await loadNetworkDiagnostics();
    return networkReportText((await Promise.race([getNetworkDiagnostics(found), timeout])) ?? found);
  } catch (err) {
    return networkReportText(null, err);
  } finally {
    clearTimeout(timer);
  }
}

/** What a logs zip holds: system.txt, the launcher's logs, and the Dolphins' (netplay, playback, render) logs and config files. */
async function logFiles(
  dolphinManager: DolphinManager,
  settingsManager: SettingsManager,
  flags: ConfigFlags,
): Promise<ArchiveFile[]> {
  // The app name is set before logging starts (main.ts), so dev and packaged builds agree.
  const logsFolder = isMac ? app.getPath("logs") : path.resolve(app.getPath("userData"), "logs");
  const files: ArchiveFile[] = [
    { name: "system.txt", source: { text: await systemInfo(dolphinManager, settingsManager, flags) } },
    ...(await folderFiles(logsFolder, "launcher")),
  ];
  // Whether the graphics driver reset (bug report #364: EmissaryRecomp closed on a lost Vulkan device).
  if (process.platform === "win32") {
    files.push({ name: "gpu-driver-events.txt", source: { text: await driverEventsText() } });
    // The last update's installer log, also when the update came up on the new version (bug report
    // #448: an update that left the old Dolphin.exe in the bundle). None when there is none.
    files.push({ name: "launcher/update.log", source: { path: path.join(os.tmpdir(), INSTALLER_LOG_FILE) } });
  }
  // And on Linux, which program's GPU work hung the GPU (bug report #412: Mesa closed Dolphin, "context is lost").
  if (process.platform === "linux") {
    files.push({ name: "gpu-driver-events.txt", source: { text: await kernelGpuEventsText() } });
  }
  // What macOS saw of a crash (bug report #366: Dolphin crashed at start, before its log).
  if (isMac) {
    files.push(
      ...(await macCrashReports(path.join(os.homedir(), "Library", "Logs", "DiagnosticReports"), "crash-reports")),
    );
  }
  for (const [launchType, zipFolder] of [
    [DolphinLaunchType.NETPLAY, "netplay-dolphin"],
    [DolphinLaunchType.PLAYBACK, "playback-dolphin"],
  ] as const) {
    try {
      files.push(...(await dolphinUserFiles(dolphinManager.getInstallation(launchType).userFolder, zipFolder)));
    } catch (err) {
      log.error(`Could not find the ${launchType} Dolphin's User folder: `, err);
    }
  }
  // Brawlback's Dolphin (Settings > Add-ons): its last two matches' logs (bug report #427: a match that never connected).
  try {
    const brawlback = new BrawlbackFiles(path.join(dolphinManager.netplayFolder(), BRAWLBACK_FOLDER), "");
    files.push(...(await dolphinUserFiles(brawlback.user, "brawlback-dolphin")));
  } catch (err) {
    log.error("Could not read Brawlback's Dolphin's logs: ", err);
  }
  // EmissaryRecomp (Settings > Add-ons): its last runs' logs and the crash dumps of the core in it.
  try {
    files.push(
      ...(await emissaryFiles(
        path.join(dolphinManager.netplayFolder(), EMISSARY_FOLDER, "UserData"),
        dolphinManager.getInstallation(DolphinLaunchType.NETPLAY).userFolder,
        "emissary-recomp",
        BUG_REPORT_MAX_FILE_BYTES,
      )),
      // Its replays and spectated games (EMISSARY_PLAYBACK_FOLDER), whose core is the playback Dolphin's.
      ...(await emissaryFiles(
        path.join(dolphinManager.netplayFolder(), EMISSARY_FOLDER, EMISSARY_PLAYBACK_FOLDER, "UserData"),
        dolphinManager.getInstallation(DolphinLaunchType.PLAYBACK).userFolder,
        "emissary-recomp-playback",
        BUG_REPORT_MAX_FILE_BYTES,
      )),
    );
  } catch (err) {
    log.error("Could not read EmissaryRecomp's logs: ", err);
  }
  // The render Dolphin (highlights and replays rendered to video) has a User folder of its own.
  try {
    files.push(...(await dolphinUserFiles(dolphinManager.renderUserFolder(), "render-dolphin")));
  } catch (err) {
    log.error("Could not find the render Dolphin's User folder: ", err);
  }
  return files;
}

/** `read()`, or undefined when it throws (system.txt is written whatever one of its lines can't read). */
function safely<T>(read: () => T): T | undefined {
  try {
    return read();
  } catch {
    return undefined;
  }
}

/** The screen the launcher's first window is on. */
function windowDisplay() {
  const window = BrowserWindow.getAllWindows().find((w) => !w.isDestroyed() && w.isVisible());
  return window ? screen.getDisplayMatching(window.getBounds()) : null;
}

/** system.txt in the logs zip: versions, machine and the settings that change how Dolphin starts. */
async function systemInfo(
  dolphinManager: DolphinManager,
  settingsManager: SettingsManager,
  flags: ConfigFlags,
): Promise<string> {
  const { settings } = settingsManager.get();
  const cpus = os.cpus();
  const gpu = (await app.getGPUInfo("basic").catch(() => null)) as { gpuDevice?: unknown } | null;
  const dolphin = (launchType: DolphinLaunchType) =>
    `${dolphinManager.getDolphinExecutablePath(launchType)} (${
      dolphinManager.cachedDolphinVersion(launchType) ?? "version unknown"
    })`;
  // On Linux, Wayland or X11 (bug report #626).
  const session: [string, unknown][] =
    process.platform === "linux"
      ? [["Display session", describeDisplaySession(process.env, (name) => app.commandLine.getSwitchValue(name))]]
      : [];
  const lines: [string, unknown][] = [
    ["Created", new Date().toString()],
    ["Launcher", `${app.getVersion()}${app.isPackaged ? "" : " (development)"}`],
    ["Electron", process.versions.electron],
    ["OS", getAppBootstrap(flags).operatingSystem],
    ["Arch", process.arch],
    ["CPU", `${cpus[0]?.model ?? "unknown"} (${cpus.length} threads)`],
    ["Memory", `${Math.round(os.totalmem() / 2 ** 30)} GiB`],
    ["GPU", JSON.stringify(gpu?.gpuDevice ?? null)],
    // How the window is drawn (bug report #626: a lagging window on Linux under Hyprland).
    ["Hardware acceleration", settings.hardwareAcceleration ? "on" : "off (Settings > Advanced)"],
    ["Chromium GPU status", describeGpuStatus(safely(() => ({ ...app.getGPUFeatureStatus() })))],
    ...session,
    ["Displays", safely(() => describeDisplays(screen.getAllDisplays(), windowDisplay())) ?? "unknown"],
    ["Interface size", `${settings.interfaceZoom ?? 100} %`],
    ["Netplay Dolphin", dolphin(DolphinLaunchType.NETPLAY)],
    ["Playback Dolphin", dolphin(DolphinLaunchType.PLAYBACK)],
    ["Disc image set", settings.isoPath ? "yes" : "no"],
    ["Launch game on Play", settings.launchGameOnPlay],
    // P+'s card, the plugin written into it (bug report #230: one the game could not read to its end).
    ["SD card", await describeSdCard(dolphinManager.getInstallation(DolphinLaunchType.NETPLAY).sdCardImage)],
  ];
  return lines.map(([label, value]) => `${label}: ${String(value)}\n`).join("");
}
