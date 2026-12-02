// Brawlback crossplay's state from main (dolphin/brawlback): Settings > Add-ons' card, the sidebar's search and
// match box and Home's Unranked button read it. The sign-in, the set-up's downloads and the search go on in main
// while a page is closed.
import type { BrawlbackJob, BrawlbackMatch, BrawlbackState } from "@dolphin/brawlback/types";
import log from "electron-log";
import { useEffect } from "react";
import { create } from "zustand";

type Store = { state: BrawlbackState | null };

export const useBrawlback = create<Store>(() => ({ state: null }));

let subscribed = false;

/** Listens to main's state (once) and reads it. Nothing without main (Storybook, the mocked dev page). */
export function watchBrawlback() {
  if (subscribed || !window.electron?.brawlback) {
    return;
  }
  subscribed = true;
  window.electron.brawlback.onState((state) => useBrawlback.setState({ state }));
  void refreshBrawlback();
}

/** Reads the state again. */
export async function refreshBrawlback(): Promise<void> {
  try {
    useBrawlback.setState({ state: await window.electron.brawlback.getState() });
  } catch (err) {
    log.warn(err);
  }
}

/** The state, listened to from the first component that reads it; null until main has answered (or without main). */
export function useBrawlbackState(): BrawlbackState | null {
  useEffect(watchBrawlback, []);
  return useBrawlback((s) => s.state);
}

/**
 * Connect account: opens Brawlback's sign-in in the browser; the set-up follows by itself. A failure shows in the
 * state's `error`; Cancel is no error.
 */
export async function connectBrawlback(mode: "sign-in" | "sign-up" = "sign-in"): Promise<void> {
  try {
    useBrawlback.setState({ state: await window.electron.brawlback.connect(mode) });
  } catch (err) {
    if (!(err as { cancelled?: boolean }).cancelled) {
      log.warn(err);
    }
    await refreshBrawlback();
  }
}

export const cancelBrawlbackConnect = () => void window.electron.brawlback.cancelConnect().catch(log.warn);

export const cancelBrawlbackJob = () => void window.electron.brawlback.cancelJob().catch(log.warn);

/** Runs the set-up again (Retry). A failure shows in the state's `error`. */
export async function setUpBrawlback(): Promise<void> {
  try {
    await window.electron.brawlback.setUp();
  } catch (err) {
    log.warn(err);
  }
  await refreshBrawlback();
}

export async function disconnectBrawlback(): Promise<void> {
  await window.electron.brawlback.disconnect();
  await refreshBrawlback();
}

export async function removeBrawlback(): Promise<void> {
  await window.electron.brawlback.remove();
  await refreshBrawlback();
}

export const brawlbackJobPercent = (job: BrawlbackJob | null) =>
  job && job.total > 0 ? Math.min(100, (job.current / job.total) * 100) : 0;

/** The set-up's steps, in the order they run: Brawlback's Dolphin, Project+'s unchanged card, the disc's check. */
export const BRAWLBACK_STEPS = ["dolphin", "card", "disc"] as const;
export type BrawlbackStep = (typeof BRAWLBACK_STEPS)[number];
export type BrawlbackStepState = "pending" | "running" | "done" | "failed";

/** The step a status waits on (the set-up's statuses), 3 once all are done, null before the sign-in. */
const waitsOn = (status: BrawlbackState["status"]): number | null => {
  switch (status) {
    case "needsDolphin":
      return 0;
    case "needsCard":
      return 1;
    case "needsDisc":
    case "discUnlisted":
      return 2;
    case "off":
    case "ready":
      return 3;
    default:
      return null;
  }
};

/** Whether the card shows the set-up (its steps, then the job or what stopped it). */
export const brawlbackInSetUp = (state: BrawlbackState | null): boolean => {
  const at = state ? waitsOn(state.status) : null;
  return at != null && at < 3;
};

/**
 * Where each set-up step stands. The step with the job runs. Steps before the one the status waits on are done; that
 * one failed when nothing runs and there is a reason (an error, no disc, a disc Brawlback doesn't pair), else it has
 * yet to run; later ones are done only when they are known to be (a card kept from before, a disc already read).
 */
export function brawlbackSteps(state: BrawlbackState): Record<BrawlbackStep, BrawlbackStepState> {
  const at = waitsOn(state.status);
  const known: Record<BrawlbackStep, boolean> = {
    dolphin: state.dolphin.installed != null,
    card: state.cardReady,
    disc: state.disc.status === "listed",
  };
  const stopped =
    state.job == null && (state.error != null || state.disc.status === "none" || state.disc.status === "unlisted");
  const of = (step: BrawlbackStep, i: number): BrawlbackStepState => {
    if (state.job?.kind === step) {
      return "running";
    }
    if (at == null) {
      return known[step] ? "done" : "pending";
    }
    if (i < at) {
      return "done";
    }
    if (i === at) {
      return stopped ? "failed" : "pending";
    }
    return known[step] ? "done" : "pending";
  };
  return { dolphin: of("dolphin", 0), card: of("card", 1), disc: of("disc", 2) };
}

/**
 * A Brawlback match in the sidebar's box: `starting` until the game runs (ours closing, Brawlback's Dolphin starting,
 * connecting and synchronizing), then `playing`, as a match of our own.
 */
export const brawlbackMatchLook = (match: BrawlbackMatch): "starting" | "playing" =>
  match.phase === "playing" ? "playing" : "starting";
