import { afterEach, describe, expect, it, vi } from "vitest";

import { settledAccount, useAccount } from "./use_account";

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
