// Brawlback crossplay (brawlback.ts): Settings > Add-ons' card, the stored session, and the
// links to the rest of the launcher: our own Unranked search (the social link's `queue`), the
// netplay game that closes for a Brawlback match, the Settings disc.

import { SessionStore } from "@accounts/session_store";
import { appVersion } from "@common/constants";
import { PRODUCT_SLUG } from "@common/product";
import { readTestMode } from "@common/test_mode";
import type { SettingsManager } from "@settings/settings_manager";
import type { SocialClient } from "@social/social_client";
import { app, safeStorage, shell } from "electron";
import electronLog from "electron-log";
import fs from "fs";
import path from "path";
import { pathToFileURL } from "url";

import type { DolphinManager } from "../manager";
import { DolphinEventType, DolphinLaunchType } from "../types";
import { SignInCancelled } from "./auth";
import { Brawlback, ourSearchOf } from "./brawlback";
import type { BrawlbackRelease } from "./install";
import {
  ipc_brawlbackCancelConnect,
  ipc_brawlbackCancelJob,
  ipc_brawlbackConnect,
  ipc_brawlbackDisconnect,
  ipc_brawlbackGetState,
  ipc_brawlbackJoinRoom,
  ipc_brawlbackLeaveRoom,
  ipc_brawlbackRemove,
  ipc_brawlbackSetUp,
  ipc_brawlbackState,
  ipc_brawlbackWatchRooms,
} from "./ipc";
import { withLocalFiles } from "./local_fetch";
import { ourGameGeometry, qtGeometryRect } from "./qt_geometry";
import type { BrawlbackSession } from "./server_api";
import { accountFrom } from "./server_api";
import { TransitionWindow } from "./transition_window";

const log = electronLog.scope("dolphin/brawlback");

export const BRAWLBACK_FOLDER = "brawlback";
const SESSION_KEY = "brawlback";
const FIRST_START_MS = 5 * 1000;
/** How often a newer Brawlback release is looked for. */
const UPDATE_EVERY_MS = 6 * 60 * 60 * 1000;

// eslint-disable-next-line import/no-default-export
export default function setupBrawlbackIpc({
  dolphinManager,
  settingsManager,
  socialClient,
}: {
  dolphinManager: DolphinManager;
  settingsManager: SettingsManager;
  socialClient: SocialClient;
}): () => Brawlback {
  const userData = app.getPath("userData");
  const test = readTestMode(process.env, app.isPackaged);
  const testing = test.active || !app.isPackaged;
  const env = (name: string) => (testing ? process.env[name]?.trim() || undefined : undefined);

  // The session: the token encrypted like the account sessions, the account's name beside it.
  const mockKeychain = test.active && process.platform === "darwin";
  const tokens = new SessionStore(path.join(userData, "brawlback-session.json"), mockKeychain ? null : safeStorage);
  const accountFile = path.join(userData, "brawlback-account.json");
  let tokensLoaded = false;
  const loadSession = async (): Promise<BrawlbackSession | null> => {
    if (!tokensLoaded) {
      await app.whenReady();
      tokens.loadSync();
      tokensLoaded = true;
    }
    const token = await tokens.get(SESSION_KEY);
    if (!token) {
      return null;
    }
    try {
      return { token, account: accountFrom(JSON.parse(await fs.promises.readFile(accountFile, "utf8"))) };
    } catch {
      return { token, account: { id: "", username: "", displayName: "", avatarUrl: null } };
    }
  };
  const saveSession = async (session: BrawlbackSession | null) => {
    if (!session) {
      await tokens.delete(SESSION_KEY);
      await fs.promises.rm(accountFile, { force: true });
      return;
    }
    await tokens.set(SESSION_KEY, session.token);
    const { id, username, displayName, avatarUrl } = session.account;
    await fs.promises.writeFile(
      accountFile,
      JSON.stringify({ id, username, display_name: displayName, ...(avatarUrl ? { avatar_url: avatarUrl } : {}) }),
    );
  };

  // Test set-ups (staging, e2e): a Brawlback stand-in on this computer, its numbered test players,
  // release zips from files, and Dolphin's window placed and silent.
  const serverUrl = env("PPO_BRAWLBACK_SERVER");
  const testPlayer = Number(env("PPO_BRAWLBACK_TEST_PLAYER"));
  const testName = env("PPO_BRAWLBACK_TEST_NAME");
  const zip = env("PPO_BRAWLBACK_ZIP");
  const localRelease: BrawlbackRelease | undefined = zip
    ? { version: env("PPO_BRAWLBACK_ZIP_VERSION") ?? "local", url: pathToFileURL(zip).toString(), size: 0 }
    : undefined;
  const pplusZip = env("PPO_BRAWLBACK_PPLUS_ZIP");
  let dolphinArgs: string[] = [];
  try {
    const parsed: unknown = JSON.parse(env("PPO_BRAWLBACK_DOLPHIN_ARGS") ?? "[]");
    if (Array.isArray(parsed) && parsed.every((arg) => typeof arg === "string")) {
      dolphinArgs = parsed;
    }
  } catch {
    log.warn("PPO_BRAWLBACK_DOLPHIN_ARGS is not a JSON array of strings");
  }
  // Dolphin.ini settings for Brawlback's Dolphin, over everything else (staging: no sound; its
  // Dolphin does not take them as arguments the way ours does).
  let dolphinIni: Record<string, Record<string, string>> | undefined;
  try {
    const parsed: unknown = JSON.parse(env("PPO_BRAWLBACK_DOLPHIN_INI") ?? "null");
    if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
      dolphinIni = {};
      for (const [section, values] of Object.entries(parsed as Record<string, unknown>)) {
        if (values && typeof values === "object") {
          dolphinIni[section] = Object.fromEntries(
            Object.entries(values as Record<string, unknown>).map(([key, value]) => [key, String(value)]),
          );
        }
      }
    }
  } catch {
    log.warn("PPO_BRAWLBACK_DOLPHIN_INI is not a JSON object of sections");
  }
  if (serverUrl) {
    log.warn(`Brawlback's server is ${serverUrl} (PPO_BRAWLBACK_SERVER)`);
  }
  const fetchFn = withLocalFiles(fetch);

  // The netplay folder can move (Settings > Dolphin): one store per folder.
  let store: Brawlback | null = null;
  const transition = new TransitionWindow({
    themeColor: () => settingsManager.get().settings.themeColor,
    near: () => {
      // The middle of our game's window as our Dolphin last saved it (qt_geometry.ts).
      try {
        const config = path.join(dolphinManager.netplayUserFolder(), "Config");
        const read = (name: string) => {
          try {
            return fs.readFileSync(path.join(config, name), "utf8");
          } catch {
            return "";
          }
        };
        const raw = ourGameGeometry(read("Qt.ini"), read("Dolphin.ini"));
        const rect = raw === null ? null : qtGeometryRect(raw);
        return rect ? { x: Math.round(rect.x + rect.width / 2), y: Math.round(rect.y + rect.height / 2) } : null;
      } catch {
        return null;
      }
    },
    log: (message) => log.warn(message),
  });

  const brawlback = (): Brawlback => {
    const root = path.join(dolphinManager.netplayFolder(), BRAWLBACK_FOLDER);
    if (!store || store.files.root !== root) {
      store?.dispose();
      store = new Brawlback({
        root,
        // The x64 launcher under Rosetta or on an ARM PC still runs x64 programs.
        arch: process.arch,
        ...(serverUrl ? { serverUrl } : {}),
        launcherVersion: appVersion,
        userAgent: `${PRODUCT_SLUG}-launcher/${appVersion}`,
        fetch: testing ? fetchFn : fetch,
        openUrl: (url) => shell.openExternal(url),
        loadSession,
        saveSession,
        ...(Number.isInteger(testPlayer) && testPlayer > 0 ? { testPlayer, ...(testName ? { testName } : {}) } : {}),
        ...(localRelease ? { release: localRelease } : {}),
        ...(pplusZip ? { pplusZipUrl: pathToFileURL(pplusZip).toString() } : {}),
        dolphinArgs,
        ...(dolphinIni ? { dolphinIni } : {}),
        isoPath: () => settingsManager.get().settings.isoPath,
        netplayUserFolder: () => dolphinManager.netplayUserFolder(),
        localCard: () => dolphinManager.plainSdCardImage(),
        enabled: () => settingsManager.get().settings.brawlbackCrossplay,
        saveReplays: () => settingsManager.get().settings.enableNetplayReplays,
        music: () => settingsManager.get().settings.enableMusic,
        latency: () => {
          const { brawlbackDelay, brawlbackBuffer, brawlbackMaxPing } = settingsManager.get().settings;
          return { delay: brawlbackDelay, buffer: brawlbackBuffer, maxPing: brawlbackMaxPing };
        },
        closeOurGame: (opts) => dolphinManager.closeNetplayForBrawlback(opts?.patient ? 8000 : undefined),
        // warn: main.log keeps warn and up in packaged builds; a match that did not start belongs in bug reports.
        log: (message) => log.warn(message),
        onChange: (state) => {
          // The hand-over window first: it is what the player sees while the game changes hands.
          transition.follow(state.match);
          void ipc_brawlbackState.main!.trigger(state).catch(log.error);
        },
      });
      const isPPlusRunning = () => dolphinManager.isNetplayRunning() && dolphinManager.runningOtherGame() == null;
      store.setOurSearch(ourSearchOf(socialClient.getState(), isPPlusRunning()));
    }
    return store;
  };

  const isPPlusRunning = () => dolphinManager.isNetplayRunning() && dolphinManager.runningOtherGame() == null;
  dolphinManager.setBrawlbackMatch(() => store?.inMatch() ?? false);
  socialClient.onState((state) => {
    brawlback().setOurSearch(ourSearchOf(state, isPPlusRunning()));
  });
  // A closed game searches nothing, whatever the social link last said.
  dolphinManager.events.subscribe((event) => {
    if (event.type === DolphinEventType.CLOSED && event.dolphinType === DolphinLaunchType.NETPLAY) {
      // The manager clears its instance right after it sends the event.
      setImmediate(() => brawlback().setOurSearch(ourSearchOf(socialClient.getState(), isPPlusRunning())));
    }
  });
  settingsManager.onSettingChange("isoPath", () => brawlback().discChanged());
  settingsManager.onSettingChange("brawlbackCrossplay", () => brawlback().enabledChanged());

  ipc_brawlbackGetState.main!.handle(async () => {
    await brawlback().load();
    return brawlback().state();
  });
  ipc_brawlbackConnect.main!.handle(async ({ mode }) => {
    try {
      await brawlback().connect(mode);
      // A newly connected account searches Brawlback too, whatever the switch was left at before.
      if (!settingsManager.get().settings.brawlbackCrossplay) {
        await settingsManager.updateSettings([{ key: "brawlbackCrossplay", value: true }]);
      }
      return { ok: true as const, state: brawlback().state() };
    } catch (err) {
      return {
        ok: false as const,
        cancelled: err instanceof SignInCancelled,
        message: err instanceof Error ? err.message : String(err),
      };
    }
  });
  ipc_brawlbackCancelConnect.main!.handle(async () => {
    brawlback().cancelConnect();
    return { success: true };
  });
  ipc_brawlbackDisconnect.main!.handle(async () => {
    await brawlback().disconnect();
    return { success: true };
  });
  ipc_brawlbackSetUp.main!.handle(async () => {
    void brawlback().setUp({ checkLatest: true });
    return { success: true };
  });
  ipc_brawlbackCancelJob.main!.handle(async () => {
    brawlback().cancelJob();
    return { success: true };
  });
  ipc_brawlbackRemove.main!.handle(async () => {
    await brawlback().remove();
    return { success: true };
  });
  ipc_brawlbackWatchRooms.main!.handle(async ({ watching }) => {
    brawlback().watchRooms(watching);
    return { success: true };
  });
  ipc_brawlbackJoinRoom.main!.handle(async ({ id, password }) => {
    try {
      await brawlback().joinRoom(id, password);
      return { ok: true as const };
    } catch (err) {
      return { ok: false as const, message: err instanceof Error ? err.message : String(err) };
    }
  });
  ipc_brawlbackLeaveRoom.main!.handle(async () => {
    brawlback().leaveRoom();
    return { success: true };
  });

  // A connected player's session is checked and the set-up finished at start; a newer release
  // of Brawlback is looked for now and then. Nothing here runs for a player who never connected.
  setTimeout(() => {
    void brawlback()
      .start()
      .catch((err) => log.warn(`Brawlback start: ${err}`));
    setInterval(() => {
      void brawlback()
        .checkForUpdate()
        .catch((err) => log.warn(`Brawlback update check: ${err}`));
    }, UPDATE_EVERY_MS).unref();
  }, FIRST_START_MS).unref();
  app.on("will-quit", () => {
    transition.close();
    store?.dispose();
  });

  return brawlback;
}
