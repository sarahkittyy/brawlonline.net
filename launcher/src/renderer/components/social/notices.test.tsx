import { newRuleset } from "@common/rulesets";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter, useLocation } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";

import { useAccount } from "@/lib/hooks/use_account";
import { useRulesetToOpen } from "@/lib/rulesets/open_ruleset";
import { useClosedNotices } from "@/lib/social/notices";
import { useSocial } from "@/lib/social/use_social";

import { AdminDialog } from "./admin_dialog";
import { InviteNotifications } from "./invite_notifications";
import { LinkedText } from "./linked_text";

const fetchRuleset = vi.fn(async (code: string) => {
  if (code !== "BCDFGH") {
    throw Object.assign(new Error("Not found"), { status: 404 });
  }
  return { code, ruleset: { ...newRuleset(), name: "Weekly", version: 3, by: "ann" } };
});
const adminPlayers = vi.fn(async () => [{ uid: "u-bob", displayName: "Bob", connectCode: "BOB#1", banned: false }]);
vi.mock("@/services", () => ({ useServices: () => ({ backendService: { fetchRuleset, adminPlayers } }) }));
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

describe("images in a notification", () => {
  it("show in place of their links; other links, and one that doesn't load, stay links", () => {
    const image = "https://cdn.discordapp.com/a/b/Bracket.PNG?ex=1&is=2";
    setNotices([`Look:\n${image}\nhttps://start.gg/x.png.html`]);
    show(<InviteNotifications />);
    const card = screen.getByTestId("notice");
    expect(Array.from(card.querySelectorAll("img")).map((i) => i.getAttribute("src"))).toEqual([image]);
    expect(card.textContent).toContain("https://start.gg/x.png.html");
    expect(card.textContent).not.toContain(image);
    fireEvent.error(card.querySelector("img")!);
    expect(card.querySelector("img")).toBeNull();
    expect(card.textContent).toContain(image);
  });

  it("are never loaded from a player's message", () => {
    show(<LinkedText text="https://example.com/a.png" />);
    expect(document.querySelector("img")).toBeNull();
  });
});

describe("the Admin box", () => {
  it("sends to this account only, and keeps the text for the others", async () => {
    const sendNotice = vi.fn(async () => ({ ok: true }));
    (window as any).launcher = { social: { sendNotice } };
    useAccount.setState({ user: { uid: "u-me" } } as any);
    const onClose = vi.fn();
    show(<AdminDialog open={true} onClose={onClose} />);
    fireEvent.change(screen.getByTestId("admin-notice-text"), { target: { value: "Hi" } });
    fireEvent.click(screen.getByTestId("admin-notice-to-me"));
    fireEvent.click(screen.getByTestId("admin-notice-preview"));
    expect(screen.getByTestId("admin-notice-send").textContent).toBe("Send to me");
    fireEvent.click(screen.getByTestId("admin-notice-send"));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(sendNotice).toHaveBeenCalledWith("Hi", false, "u-me");
    fireEvent.click(screen.getByText("Back"));
    expect((screen.getByTestId("admin-notice-text") as HTMLTextAreaElement).value).toBe("Hi");
  });

  it("sends to one player once one is picked", async () => {
    const sendNotice = vi.fn(async () => ({ ok: true }));
    (window as any).launcher = { social: { sendNotice } };
    const onClose = vi.fn();
    show(<AdminDialog open={true} onClose={onClose} />);
    fireEvent.change(screen.getByTestId("admin-notice-text"), { target: { value: "Hi" } });
    fireEvent.click(screen.getByTestId("admin-notice-to-one"));
    const preview = () => screen.getByTestId("admin-notice-preview") as HTMLButtonElement;
    expect(preview().disabled).toBe(true);
    const search = screen.getByTestId("admin-notice-player");
    fireEvent.focus(search);
    fireEvent.mouseDown(search);
    fireEvent.click(await screen.findByText("Bob"));
    fireEvent.click(preview());
    expect(screen.getByTestId("admin-notice-send").textContent).toBe("Send to Bob");
    fireEvent.click(screen.getByTestId("admin-notice-send"));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(sendNotice).toHaveBeenCalledWith("Hi", false, "u-bob");
  });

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
    expect(sendNotice).toHaveBeenCalledWith("Tournament at 8", true, undefined);
  });
});
