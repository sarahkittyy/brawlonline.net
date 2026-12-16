import type { StoredAccount } from "@settings/types";
import log from "electron-log";
import { produce } from "immer";
import { create } from "zustand";
import { combine } from "zustand/middleware";

import type { AuthUser } from "@/services/auth/types";
import type { BackendService, RankedProfile, UserData } from "@/services/backend/types";

export const useAccount = create(
  combine(
    {
      user: undefined as AuthUser | undefined,
      loading: false,
      userData: undefined as UserData | undefined,
      serverError: false,
      displayName: "",
      // Multi-account state
      accounts: [] as readonly StoredAccount[],
      activeAccountId: null as string | null,
    },
    (set) => ({
      setUser: (user: AuthUser | undefined) => {
        if (!user) {
          set({ user: undefined });
          return;
        }

        const displayName = user.displayName || "";
        set({ user, displayName });
      },
      setLoading: (loading: boolean) => set({ loading }),
      setUserData: (userData: UserData | undefined) => set({ userData }),
      setServerError: (serverError: boolean) => set({ serverError }),
      setDisplayName: (displayName: string) => set({ displayName }),
      // Used to only fetch and update the user's rank and rating
      updateRanking: (rankedProfile: RankedProfile) =>
        set((state) =>
          produce(state, (draft) => {
            if (draft.userData) {
              draft.userData.rankedNetplayProfile = rankedProfile;
            }
          }),
        ),
      // Multi-account actions
      setAccounts: (accounts: readonly StoredAccount[]) => set({ accounts }),
      setActiveAccountId: (activeAccountId: string | null) => set({ activeAccountId }),
    }),
  ),
);

let requestId = 0;
export async function refreshUserData(backendService: BackendService) {
  // We're already refreshing the key
  if (useAccount.getState().loading) {
    return;
  }

  const currentRequestId = ++requestId;
  useAccount.getState().setLoading(true);
  try {
    const userData = await backendService.fetchUserData();
    if (requestId !== currentRequestId) {
      // We've already got a new request so just do nothing.
      return;
    }

    useAccount.getState().setUserData(userData);
    useAccount.getState().setServerError(false);
  } catch (err) {
    log.warn("Error fetching play key: ", err);
    useAccount.getState().setUserData(undefined);
    useAccount.getState().setServerError(true);
  } finally {
    useAccount.getState().setLoading(false);
  }
}

/** Longest wait for a running refreshUserData before settledAccount answers with what there is. */
const SETTLED_WAIT_MS = 20_000;

/**
 * The account's state once no refreshUserData is running: what Play checks the play key against. At the
 * launcher's start the user is restored before its user data has come back, so a `brawlonline://` link the
 * start was for (the website's Create private room) reached Play with no play key yet, and a player who has a
 * connect code was asked to choose one.
 */
export async function settledAccount(): Promise<ReturnType<typeof useAccount.getState>> {
  if (useAccount.getState().loading) {
    await new Promise<void>((resolve) => {
      const done = () => {
        clearTimeout(timer);
        unsubscribe();
        resolve();
      };
      const timer = setTimeout(done, SETTLED_WAIT_MS);
      const unsubscribe = useAccount.subscribe((state) => {
        if (!state.loading) {
          done();
        }
      });
    });
  }
  return useAccount.getState();
}

export function clearUserData() {
  // Disregard any pending requests for user data.
  requestId += 1;

  useAccount.getState().setUserData(undefined);
}

/** An admin account is logged in: the launcher's admin tools show (the server checks every admin call again). */
export const useIsAdmin = () => useAccount((s) => s.userData?.admin === true);
