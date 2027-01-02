import { create } from "zustand";

/**
 * The tournaments' closed beta (docs/design/tournaments.md §12.1). The server keeps everyone else out; here is only
 * what they are told: a click on a tournament's name (Spectate, a link of the website) opens a popup in its place.
 */
type BetaPopup =
  /** Tournaments are not there for this player. */
  | "private"
  /** The player they wanted to put into one is not in the beta (the server's `not_in_beta`). */
  | "not-in-beta";

export const useBetaPopup = create<{ popup: BetaPopup | null }>(() => ({
  popup: null,
}));

/**
 * The server's sentence with `not_in_beta` (accounts' access.rs `needs_beta`). The page has only the sentence of a
 * refusal to go by: the launcher's bridge hands it errors without their code (src/tauri/bridge/expose.ts).
 */
const NOT_IN_BETA = "This person is not in the closed tournament beta.";
export const isNotInBeta = (err: unknown) => err instanceof Error && err.message === NOT_IN_BETA;

export const showBetaPopup = (popup: BetaPopup) => useBetaPopup.setState({ popup });
export const closeBetaPopup = () => useBetaPopup.setState({ popup: null });

/** The accounts on this computer that tournaments were there for when the server last said (their uids). */
const SHOWN_KEY = "TOURNAMENTS_SHOWN";

function shownUids(): string[] {
  try {
    const stored: unknown = JSON.parse(localStorage.getItem(SHOWN_KEY) ?? "[]");
    return Array.isArray(stored) ? stored.filter((uid) => typeof uid === "string") : [];
  } catch {
    return [];
  }
}

export const wasShown = (uid: string) => shownUids().includes(uid);

/** Kept over restarts: the Tournaments page is in the sidebar before the server has answered. */
export function rememberShown(uid: string, shown: boolean) {
  const before = shownUids();
  if (before.includes(uid) === shown) {
    return;
  }
  try {
    localStorage.setItem(SHOWN_KEY, JSON.stringify(shown ? [...before, uid] : before.filter((u) => u !== uid)));
  } catch {
    // (No room: asked again at the next start, as for a new account.)
  }
}
