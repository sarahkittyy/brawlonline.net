// Brawlback crossplay's state from main (dolphin/brawlback): Settings > Add-ons' card, the sidebar's search and
// match box, Home's Unranked button with its queue choice and Other Games' Brawlback rooms read it. The sign-in, the
// set-up's downloads and the search go on in main while a page is closed.
import { withoutIpcPrefix } from "@common/disk_space";
import type { BrawlbackJob, BrawlbackMatch, BrawlbackRoom, BrawlbackState } from "@dolphin/brawlback/types";
import log from "electron-log";
import { useEffect } from "react";
import { create } from "zustand";

type Store = { state: BrawlbackState | null };

export const useBrawlback = create<Store>(() => ({ state: null }));

let subscribed = false;

/** Listens to main's state (once) and reads it. Nothing without main (Storybook, the mocked dev page). */
export function watchBrawlback() {
  if (subscribed || !window.launcher?.brawlback) {
    return;
  }
  subscribed = true;
  window.launcher.brawlback.onState((state) => useBrawlback.setState({ state }));
  void refreshBrawlback();
}

/** Reads the state again. */
export async function refreshBrawlback(): Promise<void> {
  try {
    useBrawlback.setState({ state: await window.launcher.brawlback.getState() });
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
    useBrawlback.setState({ state: await window.launcher.brawlback.connect(mode) });
  } catch (err) {
    // Cancel is no error. The bridge from main keeps an error's message and nothing else, so the
    // message tells it (the brawlback crate's auth.rs SignInCancelled).
    const cancelled =
      (err as { cancelled?: boolean }).cancelled === true || (err instanceof Error && /\bCancelled$/.test(err.message));
    if (!cancelled) {
      log.warn(err);
    }
    await refreshBrawlback();
  }
}

export const cancelBrawlbackConnect = () => void window.launcher.brawlback.cancelConnect().catch(log.warn);

export const cancelBrawlbackJob = () => void window.launcher.brawlback.cancelJob().catch(log.warn);

/** Runs the set-up again (Retry). A failure shows in the state's `error`. */
export async function setUpBrawlback(): Promise<void> {
  try {
    await window.launcher.brawlback.setUp();
  } catch (err) {
    log.warn(err);
  }
  await refreshBrawlback();
}

export async function disconnectBrawlback(): Promise<void> {
  await window.launcher.brawlback.disconnect();
  await refreshBrawlback();
}

export async function removeBrawlback(): Promise<void> {
  await window.launcher.brawlback.remove();
  await refreshBrawlback();
}

/**
 * A page that lists Brawlback's rooms is open (true) or closed (false): main keeps `rooms` fresh while one is.
 * Nothing without main (Storybook, the mocked dev page).
 */
export const watchBrawlbackRooms = (watching: boolean) =>
  void window.launcher?.brawlback?.watchRooms(watching).catch(log.warn);

/** Joins a room (`password` for a locked one); throws main's reason, as it is to be shown. */
export async function joinBrawlbackRoom(id: string, password?: string): Promise<void> {
  try {
    await window.launcher.brawlback.joinRoom(id, password);
  } catch (err) {
    throw new Error(withoutIpcPrefix(err instanceof Error ? err.message : String(err)));
  }
}

export const leaveBrawlbackRoom = () => void window.launcher.brawlback.leaveRoom().catch(log.warn);

export const brawlbackJobPercent = (job: BrawlbackJob | null) =>
  job && job.total > 0 ? Math.min(100, (job.current / job.total) * 100) : 0;

/**
 * The set-up's step a status waits on (0 Brawlback's Dolphin, 1 Project+'s unchanged card, 2 the disc's check), 3 once
 * all are done, null before the sign-in. `outdated` has them all done: what it waits on is no step of the set-up.
 */
const waitsOn = (status: BrawlbackState["status"]): number | null => {
  switch (status) {
    case "needsDolphin":
      return 0;
    case "needsCard":
      return 1;
    case "needsDisc":
    case "discUnlisted":
      return 2;
    case "outdated":
    case "off":
    case "ready":
      return 3;
    default:
      return null;
  }
};

/** Whether the card shows the set-up (its job, or what stopped it). */
export const brawlbackInSetUp = (state: BrawlbackState | null): boolean => {
  const at = state ? waitsOn(state.status) : null;
  return at != null && at < 3;
};

/** An account is connected, set up or not. */
export const brawlbackConnected = (state: BrawlbackState | null): boolean =>
  state != null && state.status !== "unsupported" && state.status !== "signedOut" && state.status !== "signingIn";

/**
 * Unranked also searches Brawlback, now or once the set-up is done: an account is connected, the player's switch is
 * on and Brawlback has not changed under the launcher. While it is so and Play Project+ with says EmissaryRecomp, the
 * card and Settings > Game say that Brawlback's matches don't use EmissaryRecomp (Home says it at its queue choice).
 */
export const brawlbackSearchesToo = (state: BrawlbackState | null): boolean =>
  state != null && brawlbackConnected(state) && state.status !== "outdated" && state.status !== "off" && state.enabled;

/** A newer Brawlback release is being installed over the one here (by itself; "Updating Brawlback"). */
export const brawlbackUpdating = (state: BrawlbackState | null): boolean => state?.job?.kind === "update";

/**
 * The set-up is done: Home's Unranked button has Brawlback's button, whichever way it stands. Also during an update:
 * the button does not come and go with one.
 */
export const brawlbackSetUpDone = (state: BrawlbackState | null): boolean =>
  state?.status === "ready" || state?.status === "off" || brawlbackUpdating(state);

/**
 * Brawlback's latest Dolphin does not take this launcher's tickets (Brawlback changed something): crossplay and the
 * rooms are off. The card and Other Games' section show that Dolphin's own reason; Home shows nothing of it.
 */
export const brawlbackOutdated = (state: BrawlbackState | null): boolean => state?.status === "outdated";

/**
 * What Other Games' Brawlback section shows under its title. `hidden`: no section (no release for this platform, or
 * main has not answered). `signedOut`: Connect account, nothing else. `setUp`: the set-up's job, or what stopped it
 * (the rooms under it once listed). `outdated`: its Dolphin's own reason, where the set-up would be (the rooms under it,
 * none of them to join). Then the rooms: `loading` until Brawlback's server answered, `empty`, or the `list`.
 */
export type BrawlbackRoomsLook = "hidden" | "signedOut" | "setUp" | "outdated" | "loading" | "empty" | "list";

export function brawlbackRoomsLook(state: BrawlbackState | null): BrawlbackRoomsLook {
  if (!state || state.status === "unsupported") {
    return "hidden";
  }
  if (!brawlbackConnected(state)) {
    return "signedOut";
  }
  // Retry's download shows as the set-up does.
  if (state.status === "outdated" && state.job == null) {
    return "outdated";
  }
  // A room's game being downloaded is no set-up: its room shows it.
  if (brawlbackInSetUp(state) || (state.job != null && state.job.kind !== "game")) {
    return "setUp";
  }
  if (state.rooms == null) {
    return "loading";
  }
  return state.rooms.length === 0 ? "empty" : "list";
}

/**
 * What a listed room's row offers: `join`; `download` (Join gets the game's files first); `full`; `setUp` (Brawlback's
 * set-up is not done) and `no` (a game this launcher can't start), where Join is off.
 */
export type BrawlbackRoomJoin = "join" | "download" | "full" | "setUp" | "no";

export function brawlbackRoomJoin(room: BrawlbackRoom): BrawlbackRoomJoin {
  if (room.playable === "no" || room.playable === "setUp") {
    return room.playable;
  }
  if (room.players >= room.maxPlayers) {
    return "full";
  }
  return room.playable === "download" ? "download" : "join";
}

/** The rooms to list under the one the player is in: the others. */
export const brawlbackOtherRooms = (state: BrawlbackState): BrawlbackRoom[] =>
  (state.rooms ?? []).filter((room) => room.id !== state.room?.id);

/**
 * A Brawlback match in the sidebar's box: `starting` until the game runs (ours closing, Brawlback's Dolphin starting,
 * connecting and synchronizing), then `playing`, as a match of our own.
 */
export const brawlbackMatchLook = (match: BrawlbackMatch): "starting" | "playing" =>
  match.phase === "playing" ? "playing" : "starting";
