import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { AuthUser } from "@/services/auth/types";
import type { BackendService } from "@/services/backend/types";

import { clearUserData, refreshUserData, retryUserData, settledAccount, useAccount } from "./use_account";

vi.mock("electron-log", () => ({ default: { warn: vi.fn() } }));

const userData = { playKey: undefined, rankedNetplayProfile: undefined, admin: false };

describe("settledAccount", () => {
  afterEach(() => {
    vi.useRealTimers();
    useAccount.setState({ loading: false, userData: undefined, serverError: false });
  });

  it("answers at once when no refresh is running", async () => {
    useAccount.setState({ loading: false, userData });
    expect((await settledAccount()).userData).toBe(userData);
  });

  it("waits for a running refresh's user data (a link that started the launcher)", async () => {
    useAccount.setState({ loading: true, userData: undefined });
    let answered = false;
    const settled = settledAccount().then((state) => {
      answered = true;
      return state;
    });
    await Promise.resolve();
    expect(answered).toBe(false);
    useAccount.setState({ userData });
    await Promise.resolve();
    expect(answered).toBe(false);
    useAccount.setState({ loading: false });
    expect((await settled).userData).toBe(userData);
  });

  it("gives up waiting after a while with what there is", async () => {
    vi.useFakeTimers();
    useAccount.setState({ loading: true, userData: undefined });
    const settled = settledAccount();
    await vi.advanceTimersByTimeAsync(20_000);
    expect((await settled).userData).toBeUndefined();
  });
});

describe("a failed refresh (bug report #1158: started without internet)", () => {
  const user = { uid: "u1", displayName: "V4mp", emailVerified: true } as unknown as AuthUser;
  const backend = (fetchUserData: () => Promise<unknown>) => ({ fetchUserData } as unknown as BackendService);

  beforeEach(() => {
    vi.useFakeTimers();
    useAccount.setState({ user, loading: false, userData: undefined, serverError: false });
  });

  afterEach(() => {
    clearUserData();
    vi.useRealTimers();
    useAccount.setState({ user: undefined, loading: false, userData: undefined, serverError: false });
  });

  it("is asked again until the server answers, without showing the account as loading", async () => {
    const loading: boolean[] = [];
    const fetchUserData = vi.fn(async (): Promise<unknown> => {
      loading.push(useAccount.getState().loading);
      if (fetchUserData.mock.calls.length < 4) {
        throw new Error("fetch failed");
      }
      return userData;
    });
    await refreshUserData(backend(fetchUserData));
    expect(useAccount.getState().serverError).toBe(true);

    await vi.advanceTimersByTimeAsync(5_000 + 10_000);
    expect(fetchUserData).toHaveBeenCalledTimes(3);
    expect(useAccount.getState().serverError).toBe(true);

    await vi.advanceTimersByTimeAsync(20_000);
    expect(useAccount.getState()).toMatchObject({ serverError: false, userData });
    expect(loading).toEqual([true, false, false, false]);

    await vi.advanceTimersByTimeAsync(600_000);
    expect(fetchUserData).toHaveBeenCalledTimes(4);
  });

  it("is asked again at once when the internet is back", async () => {
    const fetchUserData = vi.fn().mockRejectedValueOnce(new Error("fetch failed")).mockResolvedValue(userData);
    await refreshUserData(backend(fetchUserData));
    await retryUserData(backend(fetchUserData));
    expect(useAccount.getState()).toMatchObject({ serverError: false, userData });
  });

  it("is not asked again after a logout", async () => {
    const fetchUserData = vi.fn().mockRejectedValue(new Error("fetch failed"));
    await refreshUserData(backend(fetchUserData));
    clearUserData();
    await vi.advanceTimersByTimeAsync(600_000);
    expect(fetchUserData).toHaveBeenCalledTimes(1);
  });

  it("a retry that answers after the account changed is dropped", async () => {
    let answer: (data: unknown) => void = () => {};
    const other = { ...userData, admin: true };
    const fetchUserData = vi
      .fn()
      .mockRejectedValueOnce(new Error("fetch failed"))
      .mockImplementationOnce(() => new Promise((resolve) => (answer = resolve)))
      .mockResolvedValueOnce(other);
    await refreshUserData(backend(fetchUserData));
    const retry = retryUserData(backend(fetchUserData));
    await refreshUserData(backend(fetchUserData));
    answer(userData);
    await retry;
    expect(useAccount.getState().userData).toBe(other);
  });
});
