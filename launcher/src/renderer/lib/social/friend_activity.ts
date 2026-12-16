import type { PublicRoom } from "@accounts/types";
import type { LiveGameEntry } from "@spectate/types";
import { useQuery } from "@tanstack/react-query";

import { useAccount } from "@/lib/hooks/use_account";
import { useLauncherQuiet } from "@/lib/launcher_quiet";
import { useSharedPoll } from "@/lib/shared_poll";
import { useLiveFeed, useLiveFeedOn } from "@/lib/social/feeds";

/**
 * What a friend is doing, as the Friends tab shows it (docs/design/friends.md): in a room the player
 * can see (public, or friends only), playing a game others can watch, or just online. Private rooms
 * stay private: a friend in one is "online". A room's `game` is the friend's game in it that others
 * can watch, if any: a full room can't be joined, but its game can be watched.
 */
export type FriendActivity =
  | { kind: "room"; room: PublicRoom; yours: boolean; game?: LiveGameEntry }
  | { kind: "game"; game: LiveGameEntry }
  | { kind: "online" };

export function activityOf(
  uid: string,
  rooms: PublicRoom[] | undefined,
  yourRoomCode: string | undefined,
  live: LiveGameEntry[] | undefined,
): FriendActivity {
  const game = live?.find((g) => g.game.state !== "over" && g.players.some((p) => p.uid === uid));
  const room = rooms?.find((r) => r.uids?.includes(uid));
  if (room) {
    return { kind: "room", room, yours: room.code === yourRoomCode, game };
  }
  if (game) {
    return { kind: "game", game };
  }
  return { kind: "online" };
}

/** How often the live games are read while the Friends tab is shown (the Spectate tab reads them every 3 s). */
export const FRIENDS_LIVE_POLL_MS = 10_000;

/**
 * `GET /v1/live` for the Friends tab: which friends play a game others can watch. Spectate's query (use_spectate.ts),
 * so the two tabs shown together read the list once, at the faster of their two polls.
 */
export const useFriendsLiveGames = (enabled: boolean) => {
  const uid = useAccount((s) => s.user?.uid);
  const quiet = useLauncherQuiet((s) => s.quiet);
  // The social stream's live games feed fills this query too (feeds.ts).
  useLiveFeed(enabled);
  const feedOn = useLiveFeedOn();
  const refetchInterval = useSharedPoll(
    `liveGames:${uid}`,
    quiet || feedOn || !enabled || uid == null ? false : FRIENDS_LIVE_POLL_MS,
  );
  return useQuery({
    queryKey: ["liveGames", uid],
    queryFn: () => window.launcher.spectate.list(uid!),
    enabled: enabled && uid != null,
    refetchInterval,
    staleTime: feedOn ? Infinity : 0,
    retry: false,
  });
};
