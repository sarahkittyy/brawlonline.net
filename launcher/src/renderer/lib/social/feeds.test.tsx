import type { SocialEvent } from "@social/types";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, renderHook } from "@testing-library/react";
import React from "react";
import { afterEach, beforeEach, describe, expect, it } from "vitest";

import { useAccount } from "@/lib/hooks/use_account";

import { useLiveFeed, useSocialFeeds } from "./feeds";

const room = (code: string, players: number) => ({ code, players });

describe("the feeds in the page", () => {
  let listeners: ((event: SocialEvent) => void)[];
  let asked: unknown[];
  let client: QueryClient;

  beforeEach(() => {
    listeners = [];
    asked = [];
    (window as any).electron = {
      ...(window as any).electron,
      social: {
        onEvent: (fn: (event: SocialEvent) => void) => {
          listeners.push(fn);
          return () => (listeners = listeners.filter((l) => l !== fn));
        },
        setFeeds: async (want: unknown) => void asked.push(want),
      },
    };
    useAccount.setState({ user: { uid: "me" } as any });
    client = new QueryClient();
  });

  afterEach(() => {
    cleanup();
    useAccount.setState({ user: undefined });
  });

  const mount = () =>
    renderHook(() => useSocialFeeds(), {
      wrapper: ({ children }: { children: React.ReactNode }) => (
        <QueryClientProvider client={client}>{children}</QueryClientProvider>
      ),
    });
  const send = (event: SocialEvent) => act(() => listeners.forEach((l) => l(event)));

  it("puts the whole list, then its changes over the page's copy, the friends' rooms first", () => {
    mount();
    // A page that mounts asks for the room list the main process may have already.
    expect(asked).toContainEqual({ rooms: true });
    send({
      type: "feed",
      feed: "rooms",
      full: { online: 2, rooms: [room("BBBB", 1), room("CCCC", 2)], friendRooms: [room("FFFF", 1)] },
    });
    const first = client.getQueryData<any>(["publicRooms", "me"]);
    expect(first.rooms.map((r: any) => r.code)).toEqual(["FFFF", "BBBB", "CCCC"]);
    send({ type: "feed", feed: "rooms", patch: { online: 3, rooms: { update: [room("CCCC", 3)] } } });
    const next = client.getQueryData<any>(["publicRooms", "me"]);
    expect(next.online).toBe(3);
    expect(next.rooms).toEqual([room("FFFF", 1), room("BBBB", 1), room("CCCC", 3)]);
    expect(client.getQueryData(["publicRooms", "me", "discord"])).toEqual(next);
  });

  it("asks for the whole list once when changes come to a list it never got", () => {
    mount();
    // The mount's ask is on its way: changes before its answer ask nothing more.
    expect(asked).toEqual([{ live: false }, { rooms: true }]);
    send({ type: "feed", feed: "rooms", patch: { online: 3 } });
    expect(asked).toHaveLength(2);
    expect(client.getQueryData(["publicRooms", "me"])).toBeUndefined();
    // The live games are asked for only while something shows them (nothing here).
    send({ type: "feed", feed: "live", patch: { games: { remove: ["a"] } } });
    expect(asked).toHaveLength(2);
    send({ type: "feed", feed: "rooms", full: { online: 4, rooms: [] } });
    expect(client.getQueryData<any>(["publicRooms", "me"]).online).toBe(4);
  });

  it("asks for the live games whole once while they are shown", () => {
    renderHook(
      () => {
        useLiveFeed(true);
        useSocialFeeds();
      },
      {
        wrapper: ({ children }: { children: React.ReactNode }) => (
          <QueryClientProvider client={client}>{children}</QueryClientProvider>
        ),
      },
    );
    asked = [];
    send({ type: "feed", feed: "live", patch: { games: { remove: ["a"] } } });
    send({ type: "feed", feed: "live", patch: { games: { remove: ["b"] } } });
    expect(asked).toEqual([{ live: true }]);
    send({ type: "feed", feed: "live", full: { games: [{ id: "c" }] } });
    send({ type: "feed", feed: "live", patch: { games: { insert: [{ at: 0, item: { id: "d" } }] } } });
    expect(client.getQueryData(["liveGames", "me"])).toEqual({ games: [{ id: "d" }, { id: "c" }] });
  });
});
