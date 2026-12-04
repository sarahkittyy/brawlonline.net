import type { SocialModsRoom, SocialPlayer, SocialRoom, SocialState } from "@social/types";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";

import { useSocial } from "@/lib/social/use_social";
import { createServiceProvider } from "@/services";
import type { Services } from "@/services/types";

import { InviteButton } from "./invite_button";

const ness: SocialPlayer = { uid: "ness", displayName: "Ness", connectCode: "NESS#44" };
const pxph: SocialModsRoom = { code: "PXPH", game: "REX Raturdays TE", players: 1, open: 2, joinable: true };
const kfqb: SocialRoom = { code: "KFQB", players: 1, openSlots: 2, mode: "1v1", status: "waiting", joinable: true };

function show(rooms: { room?: SocialRoom; modsRoom?: SocialModsRoom }) {
  const state: SocialState = {
    status: "online",
    online: [ness],
    room: rooms.room ?? null,
    modsRoom: rooms.modsRoom ?? null,
    ignored: [],
    invites: [],
    friends: { loaded: true, friends: [], incoming: [], outgoing: [] },
    requestPopups: [],
    conversations: {},
  };
  useSocial.setState({ state, tabs: [], pendingRoom: null } as any);
  const notificationService = { showError: () => undefined, showInfo: () => undefined };
  const { ServiceProvider } = createServiceProvider({ services: { notificationService } as unknown as Services });
  render(
    <ServiceProvider>
      <InviteButton player={ness} />
    </ServiceProvider>,
  );
  const button = screen.getByRole("button", { name: "Invite to game" });
  fireEvent.mouseOver(button.parentElement!);
  return button;
}

describe("the envelope (bug report #470)", () => {
  afterEach(cleanup);

  it("invites to the Other Games room the player is in, by its game's name", async () => {
    const button = show({ modsRoom: pxph });
    expect(await screen.findByText("Invite to REX Raturdays TE")).toBeTruthy();
    expect(button.hasAttribute("disabled")).toBe(false);
  });

  it("is greyed out while that room is full", async () => {
    const button = show({ modsRoom: { ...pxph, players: 2, joinable: false } });
    expect(await screen.findByText("Your room has no open slot.")).toBeTruthy();
    expect(button.hasAttribute("disabled")).toBe(true);
  });

  it("invites to the P+ room first, and to a Direct 1v1 outside rooms", async () => {
    show({ room: kfqb, modsRoom: pxph });
    expect(await screen.findByText("Invite to your room")).toBeTruthy();
    cleanup();
    show({});
    expect(await screen.findByText("Invite to a Direct 1v1")).toBeTruthy();
  });
});
