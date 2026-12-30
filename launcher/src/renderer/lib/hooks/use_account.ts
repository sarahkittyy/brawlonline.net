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

/** Waits before asking the server again after a failed request, the last one repeated until it answers. */
const RETRY_WAITS_MS = [5_000, 10_000, 20_000, 40_000, 60_000];
let retryTimer: ReturnType<typeof setTimeout> | undefined;
let failedRetries = 0;

function stopRetrying() {
  clearTimeout(retryTimer);
  retryTimer = undefined;
  failedRetries = 0;
}

function scheduleRetry(backendService: BackendService) {
  clearTimeout(retryTimer);
  const wait = RETRY_WAITS_MS[Math.min(failedRetries, RETRY_WAITS_MS.length - 1)];
  failedRetries += 1;
  retryTimer = setTimeout(() => void retryUserData(backendService), wait);
}

export async function refreshUserData(backendService: BackendService) {
  // We're already refreshing the key
  if (useAccount.getState().loading) {
    return;
  }

  stopRetrying();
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
    if (requestId !== currentRequestId) {
      // Logged out in the meantime.
      return;
    }
    useAccount.getState().setUserData(undefined);
    useAccount.getState().setServerError(true);
    scheduleRetry(backendService);
  } finally {
    useAccount.getState().setLoading(false);
  }
}

/**
 * Asks for the user data again after a failed refreshUserData. A launcher started before the computer had internet
 * said "Server error" until it was restarted (bug report #1158). Without `loading`: the card keeps its text and Play
 * doesn't wait for it (settledAccount).
 */
export async function retryUserData(backendService: BackendService) {
  if (useAccount.getState().loading || !useAccount.getState().serverError || !useAccount.getState().user) {
    return;
  }

  clearTimeout(retryTimer);
  const currentRequestId = ++requestId;
  try {
    const userData = await backendService.fetchUserData();
    if (requestId !== currentRequestId) {
      return;
    }
    stopRetrying();
    useAccount.getState().setUserData(userData);
    useAccount.getState().setServerError(false);
    log.warn("The account server answers again");
  } catch {
    if (requestId === currentRequestId) {
      scheduleRetry(backendService);
    }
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
  stopRetrying();

  useAccount.getState().setUserData(undefined);
}

/** An admin account is logged in: the launcher's admin tools show (the server checks every admin call again). */
export const useIsAdmin = () => useAccount((s) => s.userData?.admin === true);
