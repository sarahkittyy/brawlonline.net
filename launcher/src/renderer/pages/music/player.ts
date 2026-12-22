import type { MusicPlayRequest } from "@music/types";
import { create } from "zustand";

import { assetUrl } from "@/styles/game_theme";

/**
 * Plays the songs of the Music tab, one at a time, looped as the game loops them: at the sample, from the loop's end to
 * its start (an <audio> element can't).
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

let context: AudioContext | null = null;
let output: GainNode | null = null;
let source: AudioBufferSourceNode | null = null;
let buffer: AudioBuffer | null = null;
let gain = 1;
/** Where the song was at the context's time `since`. */
let from = 0;
let since = 0;
/** The newest play: an older one that was still loading does nothing. */
let turn = 0;

/** Where a song that has played on to `at` is, in a loop. */
export const looped = (at: number, loop: Loop | null, seconds: number) => {
  if (!loop || at < loop[1]) {
    return Math.min(at, seconds);
  }
  return loop[0] + ((at - loop[0]) % (loop[1] - loop[0]));
};

export const playerPosition = () => {
  const { state, loop, seconds } = usePlayer.getState();
  return state === "playing" && context ? looped(from + context.currentTime - since, loop, seconds) : from;
};

const stopSource = () => {
  if (source) {
    source.onended = null;
    source.stop();
    source.disconnect();
    source = null;
  }
};

const startAt = (at: number) => {
  if (!context || !output || !buffer) {
    return;
  }
  stopSource();
  const { loop, volume } = usePlayer.getState();
  const node = context.createBufferSource();
  node.buffer = buffer;
  if (loop) {
    node.loop = true;
    [node.loopStart, node.loopEnd] = loop;
  }
  output.gain.value = volume * gain;
  node.connect(output);
  node.onended = () => {
    if (source === node) {
      source = null;
      from = 0;
      usePlayer.setState({ state: "paused" });
    }
  };
  node.start(0, at);
  source = node;
  from = at;
  since = context.currentTime;
  usePlayer.setState({ state: "playing" });
};

/** Plays `what`, or pauses and goes on when it is the one that plays (`id`). */
export const togglePlay = async (id: string, title: string, mine: boolean, what: MusicPlayRequest) => {
  const now = usePlayer.getState();
  if (now.id === id && now.state !== "stopped") {
    if (now.state === "playing") {
      from = playerPosition();
      stopSource();
      usePlayer.setState({ state: "paused" });
    } else if (now.state === "paused") {
      startAt(from);
    }
    return;
  }
  // (No audio in the page on a Linux without GStreamer's sink: sounds.ts.)
  if (typeof AudioContext !== "function") {
    return;
  }
  const mineNow = ++turn;
  stopSource();
  from = 0;
  usePlayer.setState({ id, title, mine, state: "loading", seconds: 0, loop: null, error: null });
  try {
    const heard = await window.launcher.music.play(what);
    const file = await fetch(assetUrl(heard.file)).then((r) => r.arrayBuffer());
    context ??= new AudioContext();
    if (!output) {
      output = context.createGain();
      output.connect(context.destination);
    }
    const decoded = await context.decodeAudioData(file);
    if (turn !== mineNow) {
      return;
    }
    await context.resume();
    buffer = decoded;
    gain = heard.gain;
    usePlayer.setState({ seconds: heard.seconds, loop: heard.loop });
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
  if (output) {
    output.gain.value = volume * gain;
  }
};

export const stopPlayer = () => {
  turn++;
  stopSource();
  buffer = null;
  from = 0;
  usePlayer.setState({ id: null, state: "stopped", seconds: 0, loop: null, error: null });
};
