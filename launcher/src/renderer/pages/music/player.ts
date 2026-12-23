import type { MusicPlayRequest } from "@music/types";
import log from "electron-log";
import { create } from "zustand";

import { assetUrl } from "@/styles/game_theme";

import { MusicMessages as Messages } from "./music_page.messages";

/**
 * Plays the songs of the Music tab, one at a time, looped as the game loops them: at the sample, from the loop's end to
 * its start (an <audio> element can't). The launcher's own process plays them on Windows and Linux (song_player.rs says
 * why), the page elsewhere and where the launcher can't.
 */

type Loop = [number, number];

type Playing = {
  /** What plays, by the caller's own name for it. */
  id: string | null;
  title: string;
  mine: boolean;
  state: "stopped" | "loading" | "playing" | "paused";
  seconds: number;
  loop: Loop | null;
  /** 0-1, kept between starts. */
  volume: number;
  error: string | null;
};

const VOLUME_KEY = "music-volume";

const storedVolume = () => {
  const v = Number(localStorage.getItem(VOLUME_KEY) ?? "0.5");
  return v >= 0 && v <= 1 ? v : 0.5;
};

export const usePlayer = create<Playing>(() => ({
  id: null,
  title: "",
  mine: false,
  state: "stopped",
  seconds: 0,
  loop: null,
  volume: storedVolume(),
  error: null,
}));

/** What makes the sound. */
type Output = {
  /** False when it can't: another output plays it. */
  start(url: string, at: number, loop: Loop | null, volume: number): Promise<boolean>;
  setVolume(volume: number): void;
  stop(): void;
};

const launcher = (): Output => {
  // (More than any number of the page before this one, after a reload.)
  let no = Date.now();
  return {
    start: (url, at, loop, volume) =>
      window.launcher.music.start({ no: ++no, url, at, loop, volume }).catch(() => false),
    setVolume: (volume) => void window.launcher.music.setVolume(volume),
    stop: () => void window.launcher.music.stop(++no),
  };
};

const page = (): Output => {
  let context: AudioContext | null = null;
  let output: GainNode | null = null;
  let source: AudioBufferSourceNode | null = null;
  let last: { url: string; buffer: AudioBuffer } | null = null;
  let turn = 0;
  const stop = () => {
    turn++;
    source?.stop();
    source?.disconnect();
    source = null;
  };
  return {
    async start(url, at, loop, volume) {
      // (No audio in the page on a Linux without GStreamer's sink: sounds.ts.)
      if (typeof AudioContext !== "function") {
        return false;
      }
      stop();
      const now = turn;
      context ??= new AudioContext();
      if (last?.url !== url) {
        const file = await fetch(url).then((r) => r.arrayBuffer());
        last = { url, buffer: await context.decodeAudioData(file) };
      }
      await context.resume();
      if (turn !== now) {
        return true;
      }
      if (!output) {
        output = context.createGain();
        output.connect(context.destination);
      }
      source = context.createBufferSource();
      source.buffer = last.buffer;
      if (loop) {
        source.loop = true;
        [source.loopStart, source.loopEnd] = loop;
      }
      output.gain.value = volume;
      source.connect(output);
      source.start(0, at);
      return true;
    },
    setVolume(volume) {
      if (output) {
        output.gain.value = volume;
      }
    },
    stop,
  };
};

const outputs = [launcher(), page()];
/** The one that plays: the first that could. */
let output = outputs[0];

let url = "";
let gain = 1;
/** Where the song was at the time `since`. */
let from = 0;
let since = 0;
let end: ReturnType<typeof setTimeout> | undefined;
/** The newest play: an older one that was still loading does nothing. */
let turn = 0;
/** The start that waits for the one before it: a bar that is dragged asks for many. */
let next: (() => Promise<void>) | null = null;
let starting = false;

/** Where a song that has played on to `at` is, in a loop. */
export const looped = (at: number, loop: Loop | null, seconds: number) => {
  if (!loop || at < loop[1]) {
    return Math.min(at, seconds);
  }
  return loop[0] + ((at - loop[0]) % (loop[1] - loop[0]));
};

export const playerPosition = () => {
  const { state, loop, seconds } = usePlayer.getState();
  return state === "playing" ? looped(from + (performance.now() - since) / 1000, loop, seconds) : from;
};

const setPosition = (at: number) => {
  from = at;
  since = performance.now();
  clearTimeout(end);
  const { state, loop, seconds } = usePlayer.getState();
  if (state === "playing" && !loop) {
    end = setTimeout(() => {
      from = 0;
      usePlayer.setState({ state: "paused" });
    }, (seconds - at) * 1000);
  }
};

const silence = () => {
  next = null;
  clearTimeout(end);
  output.stop();
};

const run = async () => {
  starting = true;
  while (next) {
    const start = next;
    next = null;
    await start();
  }
  starting = false;
};

const startAt = (at: number) => {
  const mine = ++turn;
  usePlayer.setState({ state: "playing" });
  setPosition(at);
  next = async () => {
    const { loop, volume } = usePlayer.getState();
    for (const one of outputs.slice(outputs.indexOf(output))) {
      const started = one.start(url, at, loop, volume * gain).catch((e) => {
        log.warn("The page could not play a song", e);
        return false;
      });
      if (await started) {
        output = one;
        if (turn === mine) {
          // (It is heard from now on, not from when it was asked for.)
          setPosition(at);
        } else if (usePlayer.getState().state !== "playing" && !next) {
          one.stop();
        }
        return;
      }
    }
    if (turn === mine) {
      silence();
      from = 0;
      usePlayer.setState({ id: null, state: "stopped", error: Messages.cantPlay() });
    }
  };
  if (!starting) {
    void run();
  }
};

/**
 * Plays `what`, or pauses and goes on when it is the one that plays (`id`). A whole song comes without its loop, as that
 * is being set on its page: `ownLoop` is the one it has there.
 */
export const togglePlay = async (
  id: string,
  title: string,
  mine: boolean,
  what: MusicPlayRequest,
  ownLoop: Loop | null = null,
) => {
  const now = usePlayer.getState();
  if (now.id === id && now.state !== "stopped") {
    if (now.state === "playing") {
      from = playerPosition();
      turn++;
      silence();
      usePlayer.setState({ state: "paused" });
    } else if (now.state === "paused") {
      startAt(from);
    }
    return;
  }
  const mineNow = ++turn;
  silence();
  from = 0;
  usePlayer.setState({ id, title, mine, state: "loading", seconds: 0, loop: ownLoop, error: null });
  try {
    const heard = await window.launcher.music.play(what);
    if (turn !== mineNow) {
      return;
    }
    url = assetUrl(heard.file);
    gain = heard.gain;
    // (A whole song's may have been set again while it was read.)
    const loop = "whole" in what ? usePlayer.getState().loop : heard.loop;
    usePlayer.setState({ seconds: heard.seconds, loop });
    startAt(0);
  } catch (e) {
    if (turn === mineNow) {
      usePlayer.setState({ id: null, state: "stopped", error: e instanceof Error ? e.message : String(e) });
    }
  }
};

export const seekPlayer = (at: number) => {
  const { state, seconds } = usePlayer.getState();
  const to = Math.max(0, Math.min(at, seconds - 0.01));
  if (state === "playing") {
    startAt(to);
  } else {
    from = to;
  }
};

/** The loop of what plays, as it is being set on a song's page. */
export const setPlayerLoop = (loop: Loop | null) => {
  const at = playerPosition();
  usePlayer.setState({ loop });
  if (usePlayer.getState().state === "playing") {
    startAt(looped(at, loop, usePlayer.getState().seconds));
  }
};

export const setPlayerVolume = (volume: number) => {
  localStorage.setItem(VOLUME_KEY, String(volume));
  usePlayer.setState({ volume });
  output.setVolume(volume * gain);
};

export const stopPlayer = () => {
  if (usePlayer.getState().id === null) {
    return;
  }
  turn++;
  silence();
  from = 0;
  usePlayer.setState({ id: null, state: "stopped", seconds: 0, loop: null, error: null });
};

// (The launcher's process goes on playing when the page is loaded again.)
window.addEventListener("pagehide", stopPlayer);
