// game.ts - the parts of the desktop's DolphinManager and SettingsManager that the shared main-process modules run in
// the page use (ANDROID.md): the game is the app's (GameActivity, in its own process), so a playback (a spectated
// game, a replay) starts it with the comm file's path, as the desktop starts EmissaryRecomp with
// BRAWL_ONLINE_REPLAY_COMM; its status, spectator chat and list are the files beside the comm file, as there.
import type { ReplayCommunication, ReplayPlaybackStatus } from "../dolphin/types";
import { readFile, rename, unlink, writeFile, mkdir } from "./modules/fs";
import { callApp, ipcRenderer } from "./electron_shim";

type Paths = { data: string; online: string; launcher: string; replays: string };

export function appPaths(): Paths {
  return JSON.parse(window.AndroidLauncherBridge!.sendSync("android:paths", "null"));
}

function gameRunning(): boolean {
  return JSON.parse(window.AndroidLauncherBridge!.sendSync("android:gameRunning", "null")) === true;
}

let commPath: string | null = null;
let lastWriteMs = 0;
/** The seek bar's launcher side (setPlaybackOverlay), written beside each playback's comm file. */
let overlay: unknown = null;

async function writeJson(file: string, data: unknown): Promise<void> {
  if (data === null) {
    await unlink(file).catch(() => undefined);
    return;
  }
  const tmp = `${file}.launcher.tmp`;
  await writeFile(tmp, JSON.stringify(data));
  await rename(tmp, file);
}

async function writeComm(comm: ReplayCommunication): Promise<void> {
  // The core reads the comm file every 200 ms and acts on a new commandId (ReplayPlayback.cpp); as on the desktop, a
  // second write within a second of the last waits for it, except highlights (the next row, at once).
  if (comm.mode !== "highlights" && comm.mode !== "render") {
    const diff = Date.now() - lastWriteMs;
    if (diff < 1000) await new Promise((resolve) => setTimeout(resolve, 1000 - diff));
  }
  await writeJson(commPath!, comm);
  lastWriteMs = Date.now();
}

/** The playback (EmissaryRecomp's playback on the desktop): the app's game, playing what `comm` says. */
export const playback = {
  isOpen: () => commPath !== null && gameRunning(),
  async launch(comm: ReplayCommunication): Promise<void> {
    if (this.isOpen()) {
      await writeComm(comm);
      return;
    }
    const dir = `${appPaths().launcher}/temp`;
    await mkdir(dir, { recursive: true });
    commPath = `${dir}/playback-comms-${Date.now().toString(16)}.json`;
    lastWriteMs = 0;
    await writeComm(comm);
    if (overlay) await writeJson(`${commPath}.overlay.json`, overlay);
    await callApp("android:playback", { comm: commPath });
  },
  async setOverlay(next: unknown): Promise<void> {
    overlay = next;
    if (this.isOpen()) await writeJson(`${commPath}.overlay.json`, next);
  },
  close(): void {
    if (commPath && gameRunning()) void callApp("android:closeGame", {}).catch(() => undefined);
  },
  async status(): Promise<ReplayPlaybackStatus | null> {
    if (!commPath) return null;
    try {
      return JSON.parse(await readFile(`${commPath}.status.json`, "utf8"));
    } catch {
      return null;
    }
  },
  async writeSide(suffix: "chat" | "spectators" | "overlay", data: unknown): Promise<boolean> {
    if (!this.isOpen()) return false;
    await writeJson(`${commPath}.${suffix}.json`, data);
    return true;
  },
};

/** DolphinManager, as far as social and spectate ask (one playback, "playback"). */
export const gameManager = {
  netplayOnlineDir: () => appPaths().online,
  spectateDir: () => `${appPaths().data}/User/Spectate`,
  launchPlaybackDolphin: (_id: string, comm: ReplayCommunication) => playback.launch(comm),
  isPlaybackOpen: (_id?: string) => playback.isOpen(),
  closePlaybackDolphin: (_id?: string) => playback.close(),
  playbackStatus: (_id?: string) => playback.status(),
  writePlaybackChat: (_id: string, chat: unknown) => playback.writeSide("chat", chat),
  writePlaybackSpectators: (_id: string, list: unknown) => playback.writeSide("spectators", list),
};

/** SettingsManager, as far as they ask: the settings the app keeps (merged over the defaults by the shim). */
function settings(): any {
  return ipcRenderer.sendSync("getAppSettingsSync")?.settings ?? {};
}
export const settingsManager = {
  get: () => ipcRenderer.sendSync("getAppSettingsSync"),
  getDisableChat: (): boolean => !!settings().disableChat,
  getCloseDolphinAfterSpectating: (): boolean => settings().closeDolphinAfterSpectating !== false,
  getEnableMusic: (): boolean => settings().enableMusic !== false,
  onSettingChange(key: string, handler: (value: unknown) => void) {
    ipcRenderer.on("settings_settingChanged", (_e: unknown, payload: { updates?: { key: string; value: unknown }[] }) => {
      const update = payload?.updates?.find((u) => u.key === key);
      if (update) handler(update.value);
    });
  },
};
