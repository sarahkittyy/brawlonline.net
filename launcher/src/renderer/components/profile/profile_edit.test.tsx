import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, fireEvent, render, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { UserName } from "@/components/user_name/user_name";
import { useConnections } from "@/lib/connections/use_connections";
import { useProfileView } from "@/lib/hooks/use_profile_view";
import type { DiscordLink, PlayerProfile, ProfileUpdate, TwitchLink } from "@/services/backend/types";
import { useGameAssets } from "@/styles/game_theme";

import { ProfileDialog } from "./profile_dialog";

const base: PlayerProfile = {
  uid: "me",
  displayName: "Sarah",
  connectCode: "SARA#64",
  link: "https://brawlonline.net/profile/sara-64",
  ranked: {
    rank: { tier: "gold", division: 2 },
    rating: 1523.4,
    setsPlayed: 54,
    setsToPlace: 0,
    wins: 34,
    losses: 20,
    position: 4,
    rankedPlayers: 6,
  },
  mains: [],
  country: null,
  socials: [],
};

let stored: PlayerProfile = base;
const fetchProfile = vi.fn(async (id: string) => (id === "me" ? stored : { ...base, uid: id, displayName: "other" }));
const updateProfile = vi.fn(async (u: ProfileUpdate) => {
  stored = {
    ...stored,
    ...(u.mains && { mains: u.mains }),
    ...(u.country !== undefined && { country: u.country }),
    ...(u.socials && {
      socials: Object.entries(u.socials)
        .filter(([, v]) => v)
        .map(([platform, v]) => ({ platform: platform as "twitch", handle: v!, display: `@${v!}`, url: null })),
    }),
  };
  return stored;
});
const changeDisplayName = vi.fn(async (name: string) => {
  stored = { ...stored, displayName: name };
});
let twitch: TwitchLink = { available: true, linked: null, handle: "sarahkitty" };
const fetchTwitchLink = vi.fn(async () => twitch);
const twitchConnectUrl = vi.fn(async () => "https://id.twitch.tv/oauth2/authorize?state=x");
const disconnectTwitch = vi.fn(async () => {
  twitch = { ...twitch, linked: null };
});
const fetchTwitchStreams = vi.fn(async () => []);
let discord: DiscordLink = { available: true, linked: null };
const fetchDiscordLink = vi.fn(async () => discord);
const discordConnectUrl = vi.fn(async () => "https://discord.com/oauth2/authorize?state=x");
const disconnectDiscord = vi.fn(async () => {
  discord = { ...discord, linked: null };
});
vi.mock("@/services", () => ({
  useServices: () => ({
    backendService: {
      fetchProfile,
      updateProfile,
      changeDisplayName,
      fetchTwitchLink,
      twitchConnectUrl,
      disconnectTwitch,
      fetchTwitchStreams,
      fetchDiscordLink,
      discordConnectUrl,
      disconnectDiscord,
    },
  }),
}));

const setDisplayName = vi.fn();
const account = { user: { uid: "me" }, userData: { playKey: { connectCode: "SARA#64" } }, setDisplayName };
vi.mock("@/lib/hooks/use_account", () => ({
  useAccount: (select: (s: typeof account) => unknown) => select(account),
}));

const copied: string[] = [];
vi.mock("@/lib/hooks/use_toasts", () => ({
  useToasts: () => ({ showSuccess: () => undefined, showError: () => undefined, showInfo: () => undefined }),
}));

const openExternal = vi.fn(async () => undefined);
Object.assign(window, { launcher: { social: { setIgnored: vi.fn() }, shell: { openExternal } } });
Object.assign(navigator, { clipboard: { writeText: async (t: string) => void copied.push(t) } });

function open(uid = "me") {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const view = render(
    <QueryClientProvider client={client}>
      <ProfileDialog />
    </QueryClientProvider>,
  );
  act(() => useProfileView.getState().open({ uid }));
  return view;
}

/** Stock icons as the extracted assets have them (the player's disc is set up). */
function withStocks(keys: string[]) {
  const stocks = Object.fromEntries(keys.map((k) => [k, { file: `stocks/${k}.png`, origin: "sd" }]));
  useGameAssets.setState({ state: { status: "READY" as any, manifest: { stocks } as any } });
}

describe("profile edit mode", () => {
  beforeEach(() => {
    stored = base;
    vi.clearAllMocks();
    copied.length = 0;
    useGameAssets.setState({ state: null });
  });
  afterEach(() => {
    cleanup();
    useProfileView.setState({ target: null });
  });

  it("hides mains, country and socials until they are set, and only the own profile has the pencil", async () => {
    const view = open("them");
    await view.findByTestId("profile-view");
    expect(view.queryByTestId("profile-edit")).toBeNull();
    cleanup();
    const own = open();
    await own.findByTestId("profile-view");
    expect(own.queryByTestId("profile-mains")).toBeNull();
    expect(own.queryByTestId("profile-country")).toBeNull();
    expect(own.queryByTestId("profile-socials")).toBeNull();
    // The pencil sits beside the X, not beside the name.
    expect(own.getByTestId("profile-edit").nextElementSibling?.getAttribute("aria-label")).toBe("Close");
    expect(own.getByTestId("profile-name").parentElement?.querySelector("[data-testid=profile-edit]")).toBeNull();
  });

  it("renames through the display name path when the name box loses focus", async () => {
    const view = open();
    fireEvent.click(await view.findByTestId("profile-edit"));
    const box = view.getByTestId("profile-name-input") as HTMLInputElement;
    fireEvent.change(box, { target: { value: "  Kitty " } });
    fireEvent.blur(box);
    await waitFor(() => expect(changeDisplayName).toHaveBeenCalledWith("Kitty"));
    expect(setDisplayName).toHaveBeenCalledWith("Kitty");
    // Unchanged or invalid: no call.
    fireEvent.change(box, { target: { value: "this name is far too long" } });
    fireEvent.blur(box);
    expect(changeDisplayName).toHaveBeenCalledTimes(1);
    expect(view.getByText("Display name is too long")).toBeTruthy();
  });

  it("picks mains with a primary: click toggles, double-click makes primary, Ok saves", async () => {
    withStocks(["marth", "sheik", "fox", "random"]);
    const view = open();
    fireEvent.click(await view.findByTestId("profile-edit"));
    fireEvent.click(view.getByLabelText("Change mains"));
    const picker = await view.findByTestId("mains-picker");
    const pick = (k: string) => picker.querySelector(`[data-testid=pick-${k}]`) as HTMLButtonElement;
    fireEvent.click(pick("sheik"));
    fireEvent.click(pick("marth"));
    fireEvent.click(pick("fox"));
    fireEvent.click(pick("fox"));
    // Sheik, picked first, is primary until Marth is double-clicked.
    expect(pick("sheik").className).toMatch(/primary/);
    fireEvent.doubleClick(pick("marth"));
    expect(pick("marth").className).toMatch(/primary/);
    expect(pick("fox").getAttribute("aria-pressed")).toBe("false");
    fireEvent.click(view.getByText("Ok"));
    await waitFor(() => expect(updateProfile).toHaveBeenCalledWith({ mains: ["marth", "sheik"] }));
    // Shown in the profile, primary first, as stock icons.
    const mains = await view.findByTestId("profile-mains");
    await waitFor(() =>
      expect(Array.from(mains.querySelectorAll("img")).map((i) => i.getAttribute("alt"))).toEqual(["Marth", "Sheik"]),
    );
  });

  it('shows the country under the code, Random as a "?", and saves each "Show next to name"', async () => {
    stored = { ...base, mains: ["random", "fox"], country: "us", showCountry: true, showMain: true };
    withStocks(["fox"]);
    const view = open();
    const country = await view.findByTestId("profile-country");
    expect(country.textContent).toBe("United States");
    expect(country.previousElementSibling?.textContent).toBe("SARA#64");
    expect(view.getByTestId("stock-random").querySelector("text")?.textContent).toBe("?");
    fireEvent.click(view.getByTestId("profile-edit"));
    // The check that leaves edit mode sits beside the X; the label has no second line.
    expect(view.getByTestId("profile-edit").nextElementSibling?.getAttribute("aria-label")).toBe("Close");
    expect(view.getByTestId("show-main").closest("label")?.textContent).toBe("Show next to name");
    fireEvent.click(view.getByTestId("show-main"));
    await waitFor(() => expect(updateProfile).toHaveBeenCalledWith({ showMain: false }));
    fireEvent.click(view.getByTestId("show-country"));
    await waitFor(() => expect(updateProfile).toHaveBeenCalledWith({ showCountry: false }));
  });

  it("shows a small profile card when a name is hovered", async () => {
    stored = { ...base, country: "se", mains: ["fox"] };
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    const view = render(
      <QueryClientProvider client={client}>
        <UserName user={{ uid: "me", displayName: "Sarah" }} />
      </QueryClientProvider>,
    );
    fireEvent.mouseOver(view.getByText("Sarah"));
    const card = await view.findByTestId("mini-profile", undefined, { timeout: 3000 });
    expect(card.textContent).toContain("SARA#64");
    expect(card.textContent).toContain("Sweden");
    expect(card.textContent).toContain("Gold 2");
    expect(fetchProfile).toHaveBeenCalledWith("me");
  });

  it("shows mains as name tags without a disc", async () => {
    stored = { ...base, mains: ["mr_game_and_watch", "random"] };
    const view = open();
    const mains = await view.findByTestId("profile-mains");
    expect(mains.querySelector("img")).toBeNull();
    expect(mains.textContent).toBe("Mains:Mr. Game & WatchRandom");
  });

  it("picks a country from the searchable flag grid, and removes it", async () => {
    const view = open();
    fireEvent.click(await view.findByTestId("profile-edit"));
    fireEvent.click(view.getByLabelText("Change country"));
    const picker = await view.findByTestId("country-picker");
    fireEvent.change(picker.querySelector("input")!, { target: { value: "swed" } });
    expect(picker.querySelectorAll("[data-testid^=pick-country-]").length).toBe(1);
    fireEvent.click(picker.querySelector("[data-testid=pick-country-se]")!);
    await waitFor(() => expect(updateProfile).toHaveBeenCalledWith({ country: "se" }));
    await waitFor(() => expect(view.getByTestId("profile-country").textContent).toContain("Sweden"));
    fireEvent.click(view.getByLabelText("Change country"));
    fireEvent.click((await view.findByTestId("country-picker")).querySelector("[data-testid=pick-no-country]")!);
    await waitFor(() => expect(updateProfile).toHaveBeenLastCalledWith({ country: null }));
  });

  it("saves a social account when its box loses focus; the profile shows its logo", async () => {
    const view = open();
    fireEvent.click(await view.findByTestId("profile-edit"));
    const youtube = view.getByTestId("social-input-youtube");
    fireEvent.change(youtube, { target: { value: "sarahkitty" } });
    fireEvent.blur(youtube);
    await waitFor(() => expect(updateProfile).toHaveBeenCalledWith({ socials: { youtube: "sarahkitty" } }));
    // Leaving edit mode: the row of logos; Discord-like accounts without a page copy the name.
    fireEvent.click(view.getByTestId("profile-edit"));
    const row = await view.findByTestId("profile-socials");
    const button = row.querySelector("button")!;
    expect(button.getAttribute("aria-label")).toBe("YouTube: @sarahkitty");
    fireEvent.click(button);
    await waitFor(() => expect(copied).toEqual(["sarahkitty"]));
  });

  it("connects Twitch rather than typing it: Connect account, then the account with Disconnect", async () => {
    twitch = { available: true, linked: null, handle: "sarahkitty" };
    const view = open();
    fireEvent.click(await view.findByTestId("profile-edit"));
    expect(view.queryByTestId("social-input-twitch")).toBeNull();
    fireEvent.click(await view.findByTestId("twitch-connect"));
    await waitFor(() => expect(openExternal).toHaveBeenCalledWith("https://id.twitch.tv/oauth2/authorize?state=x"));
    cleanup();
    twitch = { available: true, linked: { login: "sarahkitty", displayName: "SarahKitty" }, handle: "sarahkitty" };
    const again = open();
    fireEvent.click(await again.findByTestId("profile-edit"));
    const connected = await again.findByTestId("twitch-connected");
    expect(connected.textContent).toContain("sarahkitty");
    fireEvent.click(again.getByText("Disconnect"));
    await waitFor(() => expect(disconnectTwitch).toHaveBeenCalled());
  });

  it("connects Discord as Twitch; a username typed before stays on the profile until then", async () => {
    twitch = { available: false, linked: null, handle: null };
    discord = { available: true, linked: null };
    stored = {
      ...base,
      socials: [{ platform: "discord", handle: "typed", display: "typed", url: null, unverified: true }],
    };
    const view = open();
    fireEvent.click(await view.findByTestId("profile-edit"));
    expect(view.queryByTestId("social-input-discord")).toBeNull();
    const connect = await view.findByTestId("discord-connect");
    expect(connect.textContent).toBe("Connect account");
    // Leaving edit mode without connecting: nothing saved, the typed username still there.
    fireEvent.click(view.getByTestId("profile-edit"));
    const row = await view.findByTestId("profile-socials");
    expect(row.querySelector("button")!.getAttribute("aria-label")).toBe("Discord: typed (unverified)");
    expect(updateProfile).not.toHaveBeenCalled();
    fireEvent.click(view.getByTestId("profile-edit"));
    fireEvent.click(await view.findByTestId("discord-connect"));
    await waitFor(() => expect(openExternal).toHaveBeenCalledWith("https://discord.com/oauth2/authorize?state=x"));
    // Discord sent the player back: the next read shows the account, and the profile is read again.
    const reads = fetchProfile.mock.calls.length;
    discord = { available: true, linked: { id: "8", username: "sarahkitty", globalName: "Sarah", avatar: null } };
    const connected = await view.findByTestId("discord-connected", undefined, { timeout: 5_000 });
    expect(connected.textContent).toContain("sarahkitty");
    await waitFor(() => expect(fetchProfile.mock.calls.length).toBeGreaterThan(reads));
    fireEvent.click(view.getByText("Disconnect"));
    await waitFor(() => expect(disconnectDiscord).toHaveBeenCalled());
    await view.findByTestId("discord-connect");
  });

  it("connects start.gg as the two, its page opens from the profile, and Disconnect asks first", async () => {
    twitch = { available: false, linked: null, handle: null };
    discord = { available: false, linked: null };
    const none = { available: ["startgg" as const], links: [], requests: [], declined: 0 };
    const linkStartgg = vi.fn(async () => undefined);
    const unlink = vi.fn(async () => useConnections.setState({ links: none }));
    useConnections.setState({ links: none, linkStartgg, unlink });
    stored = {
      ...base,
      socials: [{ platform: "startgg", handle: "user/1a2b", display: "Sarah", url: "https://www.start.gg/user/1a2b" }],
    };
    const view = open();
    const logo = (await view.findByTestId("profile-socials")).querySelector("button")!;
    expect(logo.getAttribute("aria-label")).toBe("start.gg: Sarah");
    fireEvent.click(logo);
    expect(openExternal).toHaveBeenCalledWith("https://www.start.gg/user/1a2b");
    fireEvent.click(view.getByTestId("profile-edit"));
    expect(view.queryByTestId("social-input-startgg")).toBeNull();
    fireEvent.click(await view.findByTestId("startgg-connect"));
    await waitFor(() => expect(linkStartgg).toHaveBeenCalled());
    // The server says the link is made.
    const url = "https://www.start.gg/user/1a2b";
    const linked = { platform: "startgg" as const, id: "42", name: "Sarah", slug: "user/1a2b", url, manage: false };
    act(() => useConnections.setState({ links: { ...none, links: [{ ...linked, linkedAt: "" }] } }));
    expect((await view.findByTestId("startgg-connected")).textContent).toContain("Sarah");
    fireEvent.click(view.getByText("Disconnect"));
    expect(unlink).not.toHaveBeenCalled();
    fireEvent.click(await view.findByTestId("unlink-confirm"));
    await waitFor(() => expect(unlink).toHaveBeenCalledWith("startgg"));
    await view.findByTestId("startgg-connect");
  });
});
