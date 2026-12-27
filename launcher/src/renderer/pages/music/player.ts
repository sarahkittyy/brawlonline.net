import { withoutIpcPrefix } from "@common/disk_space";
import type { MusicPlayRequest } from "@music/types";
import log from "electron-log";
import { create } from "zustand";

import { assetUrl } from "@/styles/game_theme";

import { MusicMessages as Messages } from "./music_page.messages";

/**
 * Plays the songs of the Music tab, one at a time, looped as the game loops them: at the sample, from the loop's end to
 * its start (an <audio> element can't). The launcher's own process plays them on Windows and Linux (song_player.rs says
 * why), the page elsewhere and where the launcher can't.
 *
 * With songs in the queue, one plays to its loop's end and fades out over the loop's start, then the next one plays. The
 * last one goes on in its loop.
 */

type Loop = [number, number];

/** A song to play; `id`: the caller's own name for it. */
export type Track = {
  id: string;
  title: string;
  mine: boolean;
  what: MusicPlayRequest;
  /** The stage it was drawn for. */
  place?: string;
};

type Playing = {
  /** What plays: `now`'s. */
  id: string | null;
  title: string;
  mine: boolean;
  state: "stopped" | "loading" | "playing" | "paused";
  seconds: number;
  loop: Loop | null;
  /** 0-1, kept between starts. */
  volume: number;
  error: string | null;
  now: Track | null;
  /** What plays after it, and what did before it. */
  queue: Track[];
  past: Track[];
};

/** How long a song in a loop fades out before the next one, in seconds. */
const FADE = 4;
/** Previous starts the song again when it is further on than this, in seconds. */
const AGAIN = 3;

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
  now: null,
  queue: [],
  past: [],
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
let fade: ReturnType<typeof setTimeout> | undefined;
/** What is left of the volume as the song fades out. */
let faded = 1;
/** Whether `end` is set for the next song. */
let ending = false;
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

const sendVolume = () => output.setVolume(usePlayer.getState().volume * gain * faded);

/** A whole song whose loop is being set and a preview are not followed by the queue. */
const stays = (track: Track) => !("key" in track.what);

const goesOn = () => {
  const { now, queue } = usePlayer.getState();
  return queue.length > 0 && now !== null && !stays(now);
};

const clearEnd = () => {
  clearTimeout(end);
  clearTimeout(fade);
};

const fadeOut = (began: number) => {
  faded = Math.max(0, 1 - (performance.now() - began) / 1000 / FADE);
  sendVolume();
  if (faded > 0) {
    fade = setTimeout(() => fadeOut(began), 50);
  }
};

/** Sees to what comes at the end of the song, which is at `at`. */
const setEnd = (at: number) => {
  clearEnd();
  if (faded < 1) {
    faded = 1;
    sendVolume();
  }
  const { state, loop, seconds } = usePlayer.getState();
  ending = goesOn();
  if (state !== "playing") {
    return;
  }
  if (!loop) {
    end = setTimeout(() => {
      if (goesOn()) {
        playNext();
      } else {
        from = 0;
        usePlayer.setState({ state: "paused" });
      }
    }, (seconds - at) * 1000);
  } else if (ending) {
    const left = Math.max(0, loop[1] - at) * 1000;
    fade = setTimeout(() => fadeOut(performance.now()), left);
    // (Not by the fade's own timers: those may run once a minute while the window is hidden.)
    end = setTimeout(playNext, left + FADE * 1000);
  }
};

const setPosition = (at: number) => {
  from = at;
  since = performance.now();
  setEnd(at);
};

const silence = () => {
  next = null;
  clearEnd();
  faded = 1;
  output.stop();
};

const NOTHING = { id: null, now: null, state: "stopped", queue: [], past: [] } satisfies Partial<Playing>;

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
      usePlayer.setState({ ...NOTHING, error: Messages.cantPlay() });
    }
  };
  if (!starting) {
    void run();
  }
};

/** A whole song comes without its loop, as that is being set on its page: `ownLoop` is the one it has there. */
const play = async (track: Track, ownLoop: Loop | null = null): Promise<void> => {
  const { id, title, mine, what } = track;
  const mineNow = ++turn;
  silence();
  from = 0;
  usePlayer.setState({ id, title, mine, now: track, state: "loading", seconds: 0, loop: ownLoop, error: null });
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
    if (turn !== mineNow) {
      return;
    }
    if (goesOn()) {
      log.warn(`The queue goes on without ${title}`, e);
      const [first, ...queue] = usePlayer.getState().queue;
      usePlayer.setState({ queue });
      await play(first);
      return;
    }
    const error = withoutIpcPrefix(e instanceof Error ? e.message : String(e));
    usePlayer.setState({ id: null, now: null, state: "stopped", error });
  }
};

/** What played before, with the song that plays now. */
const pastWithNow = () => {
  const { now, past } = usePlayer.getState();
  return now && !stays(now) ? [...past, now] : past;
};

/** Plays `track`, or pauses and goes on when it is the one that plays. The queue stays, for after it. */
export const togglePlay = async (track: Track, ownLoop: Loop | null = null) => {
  const now = usePlayer.getState();
  if (now.id === track.id && now.state !== "stopped") {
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
  usePlayer.setState({ past: pastWithNow() });
  await play(track, ownLoop);
};

/** Plays `tracks` one after another, instead of what was in the queue. */
export const playTracks = (tracks: Track[]) => {
  if (tracks.length > 0) {
    const [first, ...queue] = tracks;
    usePlayer.setState({ past: pastWithNow(), queue });
    void play(first);
  }
};

/** Plays the queue's song `index`; those before it are skipped. */
export const playQueued = (index: number) => {
  const { queue } = usePlayer.getState();
  if (index < queue.length) {
    usePlayer.setState({ past: [...pastWithNow(), ...queue.slice(0, index)], queue: queue.slice(index + 1) });
    void play(queue[index]);
  }
};

export const playNext = () => playQueued(0);

/** Starts the song again, or plays the one before it when it has only begun. */
export const playPrevious = () => {
  const { now, past, queue } = usePlayer.getState();
  if (past.length === 0 || playerPosition() > AGAIN) {
    seekPlayer(0);
    return;
  }
  usePlayer.setState({ past: past.slice(0, -1), queue: now && !stays(now) ? [now, ...queue] : queue });
  void play(past[past.length - 1]);
};

export const setQueue = (queue: Track[]) => {
  usePlayer.setState({ queue });
  // (A song that is fading out already goes on doing so, unless nothing comes after it now.)
  if (goesOn() !== ending) {
    setEnd(playerPosition());
  }
};

/** Puts a song at the queue's end; it plays at once when nothing does. */
export const addToQueue = (track: Track) => {
  const { id, queue } = usePlayer.getState();
  if (id === null) {
    void play(track);
  } else {
    setQueue([...queue, track]);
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
  sendVolume();
};

export const stopPlayer = () => {
  if (usePlayer.getState().id === null) {
    return;
  }
  turn++;
  silence();
  from = 0;
  usePlayer.setState({ ...NOTHING, seconds: 0, loop: null, error: null });
};

// (The launcher's process goes on playing when the page is loaded again.)
window.addEventListener("pagehide", stopPlayer);
