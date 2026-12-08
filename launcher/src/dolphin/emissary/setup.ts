// EmissaryRecomp (emissary.ts): Settings > Add-ons' card, and the auto-update.
//
// SPDX-License-Identifier: GPL-3.0-or-later

import { readTestMode } from "@common/test_mode";
import { IsoValidity } from "@common/types";
import type { SettingsManager } from "@settings/settings_manager";
import { app } from "electron";
import electronLog from "electron-log";
import path from "path";

import type { DolphinManager } from "../manager";
import { readGameStatus } from "../room_handoff";
import { EMISSARY_FOLDER, EmissaryCancelled, EmissaryRecomp, localReleasesFetch } from "./emissary";
import { hostMissingCpuFeatures } from "./host_cpu";
import {
  ipc_emissaryCancel,
  ipc_emissaryGetState,
  ipc_emissaryInstall,
  ipc_emissaryRelaunch,
  ipc_emissaryRemove,
  ipc_emissaryState,
} from "./ipc";
import { EmissaryUpdateWatch, UPDATE_WATCH_MS } from "./update_watch";

const log = electronLog.scope("dolphin/emissary");

const AUTO_UPDATE_FIRST_MS = 60 * 1000;
/** How often the auto-update looks for a newer release while Play plays with EmissaryRecomp... */
const AUTO_UPDATE_PLAYING_MS = 30 * 60 * 1000;
/** ...and otherwise (installed, Dolphin chosen). */
const AUTO_UPDATE_EVERY_MS = 6 * 60 * 60 * 1000;

// eslint-disable-next-line import/no-default-export
export default function setupEmissaryIpc({
  dolphinManager,
  settingsManager,
  checkIso,
}: {
  dolphinManager: DolphinManager;
  settingsManager: SettingsManager;
  checkIso: (isoPath: string) => Promise<IsoValidity>;
}): () => EmissaryRecomp {
  // The netplay folder can move (Settings > Dolphin): one store per folder.
  let store: EmissaryRecomp | null = null;
  // The Settings disc's check (cached on disk by checkIso); the add-on's state reads it synchronously.
  let discValid = false;
  const isoPath = () => settingsManager.get().settings.isoPath;
  const recheckDisc = async () => {
    const iso = isoPath();
    discValid = iso ? (await checkIso(iso).catch(() => IsoValidity.UNVALIDATED)) === IsoValidity.VALID : false;
    if (store) {
      await ipc_emissaryState.main!.trigger(await store.state()).catch(log.warn);
    }
  };
  settingsManager.onSettingChange("isoPath", () => {
    discValid = false;
    void recheckDisc();
  });
  void recheckDisc();

  // A Linux processor without AVX2 can't run the release (bug report #489): said once here, then the add-on says so.
  const missingCpu = hostMissingCpuFeatures();
  if (missingCpu.length) {
    log.warn(`EmissaryRecomp: this computer's processor lacks ${missingCpu.join(", ")}: Dolphin plays`);
  }

  const emissary = (): EmissaryRecomp => {
    const root = path.join(dolphinManager.netplayFolder(), EMISSARY_FOLDER);
    if (!store || store.root !== root) {
      const test = readTestMode(process.env, app.isPackaged);
      const testing = test.active || !app.isPackaged;
      // Releases from a folder instead of GitHub (`PPO_EMISSARY_RELEASES=<dir>`, `<dir>/<tag>/`
      // with the release's assets), to try installs and updates with local builds.
      const localReleases = testing ? process.env.PPO_EMISSARY_RELEASES?.trim() || undefined : undefined;
      if (localReleases) {
        log.warn(`EmissaryRecomp releases come from ${localReleases} (PPO_EMISSARY_RELEASES)`);
      }
      store = new EmissaryRecomp({
        root,
        // Apple silicon also when this launcher is the x64 build under Rosetta: the recomp runs natively.
        arch: app.runningUnderARM64Translation ? "arm64" : process.arch,
        missingCpu,
        isoPath,
        isoValid: () => discValid,
        checkDisc: recheckDisc,
        dolphinTool: () => dolphinManager.dolphinToolPath(),
        // Installs an older release, to try updating (`PPO_EMISSARY_TAG=v0.6.0`).
        tag: testing ? process.env.PPO_EMISSARY_TAG?.trim() || undefined : undefined,
        ...(localReleases ? { fetch: localReleasesFetch(localReleases) } : {}),
        // warn: main.log keeps warn and up in packaged builds; installs, updates and failures belong in bug reports.
        log: (message) => log.warn(message),
        onChange: (state) => {
          void ipc_emissaryState.main!.trigger(state).catch(log.error);
        },
      });
    }
    return store;
  };

  ipc_emissaryGetState.main!.handle(async ({ refresh }) => {
    return await emissary().state({ refresh });
  });

  ipc_emissaryInstall.main!.handle(async () => {
    try {
      return { ok: true as const, state: await emissary().install() };
    } catch (err) {
      return {
        ok: false as const,
        cancelled: err instanceof EmissaryCancelled,
        message: err instanceof Error ? err.message : String(err),
      };
    }
  });

  ipc_emissaryCancel.main!.handle(async () => {
    emissary().cancel();
    return { success: true };
  });

  ipc_emissaryRemove.main!.handle(async () => {
    await emissary().remove();
    // Nothing left to play with: Play uses Dolphin again.
    if (settingsManager.get().settings.playProjectPlusWith === "emissary") {
      await settingsManager.updateSetting("playProjectPlusWith", "dolphin");
    }
    return { success: true };
  });

  // "Update automatically": a newer release downloads by itself (staged while the game is
  // open, emissary.ts; a room, Direct or queue click then starts it once the game is idle,
  // DolphinManager.closeEmissaryForUpdate). Only once installed; never the first download. Every
  // 30 minutes while Play plays with it, else every 6 hours. Play itself downloads a newer release
  // before it starts the game whatever this says (prepareForPlay).
  let lastAutoUpdate = 0;
  const autoUpdate = async () => {
    const { emissaryAutoUpdate, playProjectPlusWith } = settingsManager.get().settings;
    if (!emissaryAutoUpdate) {
      return;
    }
    const every = playProjectPlusWith === "emissary" ? AUTO_UPDATE_PLAYING_MS : AUTO_UPDATE_EVERY_MS;
    if (Date.now() - lastAutoUpdate < every - 1000) {
      return;
    }
    lastAutoUpdate = Date.now();
    const em = emissary();
    const state = await em.state({ refresh: true });
    if (state.installed && !state.upToDate && !state.job) {
      log.info(`EmissaryRecomp: updating ${state.installed.version} to ${state.latest?.version}`);
      await em
        .install()
        .catch((err) => log.warn(`EmissaryRecomp auto-update: ${err instanceof Error ? err.message : err}`));
    }
  };
  // Game files extracted before the program read disc images (about 7 GB) go once it plays the
  // Settings disc in place (useImageForGame; never while the game or a replay plays from them).
  const tidyGameFiles = async () => {
    const em = emissary();
    if (!dolphinManager.isEmissaryRunning() && (await em.state()).installed) {
      await em.useImageForGame();
    }
  };
  const tick = () =>
    void autoUpdate()
      .then(tidyGameFiles)
      .catch((err) => log.warn(`EmissaryRecomp: ${err instanceof Error ? err.message : err}`));
  setTimeout(() => {
    tick();
    setInterval(tick, AUTO_UPDATE_PLAYING_MS).unref();
  }, AUTO_UPDATE_FIRST_MS).unref();

  // The server's word while the game runs (update_watch.ts): a release the game heard of is looked
  // for at once (downloaded with "Update automatically"), and the game's Update Now closes it and
  // starts the new version.
  const watch = new EmissaryUpdateWatch({
    running: () => dolphinManager.isEmissaryRunning(),
    status: async () => {
      const read = await readGameStatus(dolphinManager.netplayOnlineDir());
      return read.kind === "missing" ? null : read.status;
    },
    state: (refresh) => emissary().state({ refresh }),
    install: () => emissary().install(),
    autoUpdate: () => settingsManager.get().settings.emissaryAutoUpdate,
    closeForUpdate: () => dolphinManager.closeEmissaryForUpdate(),
    relaunch: () => void ipc_emissaryRelaunch.main!.trigger({}).catch(log.error),
    log: (message) => log.warn(message),
  });
  let watching = false;
  setInterval(() => {
    if (watching) {
      return;
    }
    watching = true;
    void watch
      .tick()
      .catch((err) => log.warn(`EmissaryRecomp update watch: ${err}`))
      .finally(() => {
        watching = false;
      });
  }, UPDATE_WATCH_MS).unref();

  return emissary;
}
