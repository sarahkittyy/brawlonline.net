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
