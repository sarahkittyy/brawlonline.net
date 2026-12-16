import { useQuery } from "@tanstack/react-query";

import { useAccount } from "@/lib/hooks/use_account";
import { useLauncherQuiet } from "@/lib/launcher_quiet";
import { useSharedPoll } from "@/lib/shared_poll";
import { useRoomsFeed } from "@/lib/social/feeds";
import { useServices } from "@/services";

/** How often the list is fetched while Home is shown (the server answers from a 1 s snapshot). */
export const ROOMS_POLL_MS = 4000;

/**
 * `GET /v1/rooms` (players online, the public rooms, the queues), polled while a user of it is
 * shown. Home's room list, its Play buttons and the sidebar's count share the one query and its one poll (shared_poll.ts:
 * the user asking most often polls; `pollMs` is how often this one wants it). Not while the launcher is quiet beside a game
 * (launcher_quiet.ts; useLauncherQuietWake reads it again once it is looked at), nor while the social stream carries
 * the list (feeds.ts puts it into this query).
 */
export const useRoomList = (pollMs: number = ROOMS_POLL_MS) => {
  const { backendService } = useServices();
  const uid = useAccount((s) => s.user?.uid);
  const quiet = useLauncherQuiet((s) => s.quiet);
  const feed = useRoomsFeed();
  const refetchInterval = useSharedPoll(`publicRooms:${uid}`, quiet || feed || uid == null ? false : pollMs);
  const query = useQuery({
    queryKey: ["publicRooms", uid],
    queryFn: () => backendService.fetchRooms(),
    enabled: uid != null,
    refetchInterval,
    staleTime: feed ? Infinity : 0,
    retry: false,
  });
  return { uid, query };
};
