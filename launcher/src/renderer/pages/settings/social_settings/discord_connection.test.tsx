import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { DiscordLink } from "@/services/backend/types";

import { DiscordConnection } from "./discord_connection";

let link: DiscordLink = { available: true, linked: null };
const fetchDiscordLink = vi.fn(async () => link);
const discordConnectUrl = vi.fn(async () => "https://discord.com/oauth2/authorize?state=x");
const disconnectDiscord = vi.fn(async () => {
  link = { ...link, linked: null };
});
vi.mock("@/services", () => ({
  useServices: () => ({ backendService: { fetchDiscordLink, discordConnectUrl, disconnectDiscord } }),
}));

const account = { user: { uid: "me" } };
vi.mock("@/lib/hooks/use_account", () => ({
  useAccount: (select: (s: typeof account) => unknown) => select(account),
}));
vi.mock("@/lib/hooks/use_toasts", () => ({ useToasts: () => ({ showError: () => undefined }) }));

const openExternal = vi.fn(async () => undefined);
Object.assign(window, { launcher: { shell: { openExternal } } });

function show() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={client}>
      <DiscordConnection />
    </QueryClientProvider>,
  );
}

describe("DiscordConnection", () => {
  beforeEach(() => {
    link = { available: true, linked: null };
    vi.clearAllMocks();
  });
  afterEach(cleanup);

  it("shows nothing when the server can't connect Discord accounts", async () => {
    link = { available: false, linked: null };
    const view = show();
    await waitFor(() => expect(fetchDiscordLink).toHaveBeenCalled());
    expect(view.container.textContent).toBe("");
  });

  it("opens Discord's sign-in, then shows the connected account until it is disconnected", async () => {
    const view = show();
    fireEvent.click(await view.findByTestId("discord-connect"));
    await waitFor(() => expect(openExternal).toHaveBeenCalledWith("https://discord.com/oauth2/authorize?state=x"));
    // Discord sent the player back: the next read (every few seconds while waiting) shows the account.
    link = {
      available: true,
      linked: { id: "80351110224678912", username: "sarahkitty", globalName: null, avatar: null },
    };
    const connected = await view.findByTestId("discord-connected", undefined, { timeout: 5_000 });
    expect(connected.textContent).toContain("sarahkitty");
    fireEvent.click(view.getByText("Disconnect"));
    await waitFor(() => expect(disconnectDiscord).toHaveBeenCalled());
    await view.findByTestId("discord-connect");
  });
});
