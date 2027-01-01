import log from "electron-log";

import { useSettingsStore } from "@/lib/hooks/use_settings";
import { assetUrl, useGameAssets } from "@/styles/game_theme";

import { useSocial } from "./use_social";
import { volumeOf } from "./volume";

/** The sounds extracted from the player's own disc (src/brawl_assets/catalog.ts, SOUND_ROLES). */
export type SoundRole = "chat-message" | "invite" | "match-found" | "room-joined";

const players = new Map<string, HTMLAudioElement>();

/**
 * Plays a notification sound at the volume from the settings, unless the bell in the header turned
 * them off, the player is on a real Wii (its game tells them, on the TV), or the sound isn't extracted
 * (no disc yet, or a cache from before sounds). `preview` (the settings slider) plays even so, at `volume`.
 */
export function playSound(role: SoundRole, opts: { preview?: boolean; volume?: number } = {}) {
  const settings = useSettingsStore.getState().settings;
  if (!opts.preview && (!settings.notificationSounds || useSocial.getState().state.wii)) {
    return;
  }
  const entry = useGameAssets.getState().state?.manifest?.sounds?.[role];
  if (!entry) {
    return;
  }
  const volume = volumeOf(opts.volume ?? settings.notificationVolume);
  if (volume === 0) {
    return;
  }
  const url = assetUrl(entry.file);
  if (!window.launcher.bootstrap.isWindows) {
    playInPage(role, url, volume);
    return;
  }
  // In the launcher's own process: a sound of the page's is WebView2's in Windows' volume mixer, with its icon and a
  // volume that is lost at each WebView2 update.
  window.launcher.common
    .playSound(url, volume)
    .catch((err) => {
      log.warn(`Could not play ${role} in the launcher`, err);
      return false;
    })
    .then((played) => {
      if (!played) {
        playInPage(role, url, volume);
      }
    })
    .catch(log.warn);
}

/**
 * `playSound`, waiting up to `waitMs` for the sounds to be there: a launcher that has just opened has things to tell
 * before it has read what it extracted from the disc.
 */
export function playSoundWhenReady(role: SoundRole, waitMs: number) {
  const ready = () => useGameAssets.getState().state?.manifest != null;
  if (ready()) {
    playSound(role);
    return;
  }
  const stop = useGameAssets.subscribe(() => {
    if (ready()) {
      done();
      playSound(role);
    }
  });
  const timer = setTimeout(() => done(), waitMs);
  const done = () => {
    clearTimeout(timer);
    stop();
  };
}

function playInPage(role: SoundRole, url: string, volume: number) {
  // No Audio in the page: Linux without GStreamer's autoaudiosink, where playing one crashes the web view's page
  // process (src-tauri app/src/linux/webview.rs NO_AUDIO_SHIM).
  if (typeof Audio !== "function") {
    return;
  }
  let audio = players.get(url);
  if (!audio) {
    audio = new Audio(url);
    players.set(url, audio);
  }
  audio.volume = volume;
  audio.currentTime = 0;
  audio.play().catch((err) => log.warn(`Could not play ${role}`, err));
}
