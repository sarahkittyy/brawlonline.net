import type { CooldownNotice } from "@accounts/types";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { CooldownNoticeDialog } from "./cooldown_notice_dialog";

const fetchCooldownNotice = vi.fn<() => Promise<CooldownNotice | null>>();
const dismissCooldownNotice = vi.fn(async () => undefined);
vi.mock("@/services", () => ({
  useServices: () => ({ backendService: { fetchCooldownNotice, dismissCooldownNotice } }),
}));

const account = { user: { uid: "me" } as { uid: string } | null };
vi.mock("@/lib/hooks/use_account", () => ({
  useAccount: (select: (s: typeof account) => unknown) => select(account),
}));
vi.mock("@/lib/hooks/use_toasts", () => ({
  useToasts: () => ({ showSuccess: () => undefined, showWarning: () => undefined, showError: () => undefined }),
}));

let onSocialEvent: ((e: { type: string }) => void) | null = null;
const sendBugReport = vi.fn(async () => ({ logsSent: true }));
Object.assign(window, {
  electron: {
    social: {
      onEvent: (fn: (e: { type: string }) => void) => {
        onSocialEvent = fn;
        return () => (onSocialEvent = null);
      },
    },
    common: { sendBugReport },
  },
});

const notice: CooldownNotice = { id: 7, reason: "desync", endsAt: "2026-11-29T18:00:00Z" };

afterEach(() => {
  cleanup();
  fetchCooldownNotice.mockReset();
  dismissCooldownNotice.mockClear();
  sendBugReport.mockClear();
  account.user = { uid: "me" };
});

describe("CooldownNoticeDialog", () => {
  it("shows the desync cooldown's popup until the X, which dismisses it on the server", async () => {
    fetchCooldownNotice.mockResolvedValue(notice);
    render(<CooldownNoticeDialog />);
    expect((await screen.findByTestId("cooldown-text")).textContent).toBe(
      "You've desynced against multiple opponents in the last 24 hours. Something must be broken with your install. Put in a bug report.",
    );
    expect(screen.getByTestId("cooldown-discord").getAttribute("href")).toBe("https://discord.gg/BsR9xq5bgM");
    expect(screen.getByTestId("cooldown-discord").getAttribute("aria-label")).toBe("Ask @sarahkittyy for help.");
    // A press of Esc keeps it.
    fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
    expect(screen.getByTestId("cooldown-text")).not.toBeNull();
    expect(dismissCooldownNotice).not.toHaveBeenCalled();
    fireEvent.click(screen.getByTestId("cooldown-close"));
    await waitFor(() => expect(screen.queryByTestId("cooldown-text")).toBeNull());
    expect(dismissCooldownNotice).toHaveBeenCalledTimes(1);
  });

  it("is done once the bug report it opens is sent, not when that one is cancelled", async () => {
    fetchCooldownNotice.mockResolvedValue(notice);
    render(<CooldownNoticeDialog />);
    fireEvent.click(await screen.findByTestId("cooldown-bug-report"));
    fireEvent.click(await screen.findByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(screen.queryByRole("button", { name: "Upload Logs" })).toBeNull());
    expect(screen.getByTestId("cooldown-text")).not.toBeNull();
    expect(dismissCooldownNotice).not.toHaveBeenCalled();

    fireEvent.click(screen.getByTestId("cooldown-bug-report"));
    fireEvent.change(await screen.findByLabelText("What happened?"), { target: { value: "desyncs" } });
    fireEvent.click(screen.getByRole("button", { name: "Upload Logs" }));
    await waitFor(() => expect(sendBugReport).toHaveBeenCalledWith("me", "desyncs"));
    await waitFor(() => expect(screen.queryByTestId("cooldown-text")).toBeNull());
    expect(dismissCooldownNotice).toHaveBeenCalledTimes(1);
  });

  it("asks again when the server says the account changed, and shows nothing without a notice", async () => {
    fetchCooldownNotice.mockResolvedValue(null);
    render(<CooldownNoticeDialog />);
    await waitFor(() => expect(fetchCooldownNotice).toHaveBeenCalledTimes(1));
    expect(screen.queryByTestId("cooldown-text")).toBeNull();
    fetchCooldownNotice.mockResolvedValue(notice);
    act(() => onSocialEvent?.({ type: "account" }));
    expect(await screen.findByTestId("cooldown-text")).not.toBeNull();
  });

  it("asks nothing logged out", async () => {
    account.user = null;
    render(<CooldownNoticeDialog />);
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(fetchCooldownNotice).not.toHaveBeenCalled();
  });
});
