import { newRuleset } from "@common/rulesets";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter, useLocation } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";

import { useRulesetToOpen } from "@/lib/rulesets/open_ruleset";
import { useClosedNotices } from "@/lib/social/notices";
import { useSocial } from "@/lib/social/use_social";

import { AdminDialog } from "./admin_dialog";
import { InviteNotifications } from "./invite_notifications";

const fetchRuleset = vi.fn(async (code: string) => {
  if (code !== "BCDFGH") {
    throw Object.assign(new Error("Not found"), { status: 404 });
  }
  return { code, ruleset: { ...newRuleset(), name: "Weekly", version: 3, by: "ann" } };
});
vi.mock("@/services", () => ({ useServices: () => ({ backendService: { fetchRuleset } }) }));
const showSuccess = vi.fn();
vi.mock("@/lib/hooks/use_toasts", () => ({ useToasts: () => ({ showSuccess }) }));
vi.mock("@/lib/social/use_hand_off", () => ({ useHandOff: () => vi.fn() }));
vi.mock("@/lib/social/use_friends", () => ({ useFriendActions: () => ({}) }));
const playSound = vi.hoisted(() => vi.fn());
vi.mock("@/lib/social/sounds", () => ({ playSound }));

let at = "";
const Where = () => {
  at = useLocation().pathname;
  return null;
};
const show = (ui: React.ReactElement) =>
  render(
    <QueryClientProvider client={new QueryClient()}>
      <MemoryRouter>
        {ui}
        <Where />
      </MemoryRouter>
    </QueryClientProvider>,
  );
const setNotices = (texts: string[]) =>
  act(() => useSocial.getState().applyChanges({ notices: texts.map((text, i) => ({ id: i + 1, text, at: 0 })) }));

afterEach(() => {
  cleanup();
  useClosedNotices.setState({ closed: [] });
});

describe("notifications to every launcher", () => {
  it("stay until closed, and don't come back", () => {
    setNotices(["Tournament at 8", "Update out"]);
    show(<InviteNotifications />);
    expect(screen.getAllByTestId("notice").map((n) => n.textContent)).toEqual([
      expect.stringContaining("Tournament at 8"),
      expect.stringContaining("Update out"),
    ]);
    fireEvent.click(screen.getAllByTestId("notice")[0].querySelector("button")!);
    expect(screen.getAllByTestId("notice")).toHaveLength(1);
    // The next welcome carries it again.
    setNotices(["Tournament at 8", "Update out"]);
    expect(screen.getByTestId("notice").textContent).toContain("Update out");
  });

  it("shows a ruleset's link as its name, which opens it; one nobody has stays text", async () => {
    setNotices(["Use https://brawlonline.net/r/BCDFGH today, not brawlonline.net/r/ZZZZZZ"]);
    show(<InviteNotifications />);
    await waitFor(() => expect(screen.getAllByTestId("ruleset-link")).toHaveLength(1));
    expect(screen.getByTestId("notice").textContent).toContain("Use Weekly v3 today, not brawlonline.net/r/ZZZZZZ");
    fireEvent.click(screen.getByTestId("ruleset-link"));
    expect(at).toBe("/main/rulesets");
    expect(useRulesetToOpen.getState().code).toBe("BCDFGH");
  });
});

describe("the Admin box", () => {
  it("sends only what was written and previewed", async () => {
    const sendNotice = vi.fn(async () => ({ ok: true }));
    (window as any).launcher = { social: { sendNotice } };
    const onClose = vi.fn();
    show(<AdminDialog open={true} onClose={onClose} />);
    const preview = () => screen.getByTestId("admin-notice-preview") as HTMLButtonElement;
    fireEvent.change(screen.getByTestId("admin-notice-text"), { target: { value: "  " } });
    expect(preview().disabled).toBe(true);
    fireEvent.change(screen.getByTestId("admin-notice-text"), { target: { value: " Tournament at 8 " } });
    fireEvent.click(screen.getByRole("checkbox"));
    fireEvent.click(preview());
    expect(playSound).toHaveBeenCalledWith("invite", { preview: true });
    expect(screen.getByTestId("notice").textContent).toContain("Tournament at 8");
    expect(sendNotice).not.toHaveBeenCalled();
    fireEvent.click(screen.getByTestId("admin-notice-send"));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(sendNotice).toHaveBeenCalledWith("Tournament at 8", true);
  });
});
