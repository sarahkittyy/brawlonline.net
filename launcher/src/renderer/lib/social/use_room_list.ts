import { useQuery } from "@tanstack/react-query";

import { useAccount } from "@/lib/hooks/use_account";
import { useLauncherQuiet } from "@/lib/launcher_quiet";
import { useRoomsFeed } from "@/lib/social/feeds";
import { useServices } from "@/services";

/** How often the list is fetched while Home is shown (the server answers from a 1 s snapshot). */
export const ROOMS_POLL_MS = 4000;

/**
 * `GET /v1/rooms` (players online, the public rooms, the queues), polled while a user of it is
 * shown. Home's room list and its Play buttons share the one query. Not while the launcher is quiet beside a game
 * (launcher_quiet.ts; useLauncherQuietWake reads it again once it is looked at), nor while the social stream carries
 * the list (feeds.ts puts it into this query).
 */
export const useRoomList = (pollMs: number = ROOMS_POLL_MS) => {
  const { backendService } = useServices();
  const uid = useAccount((s) => s.user?.uid);
  const quiet = useLauncherQuiet((s) => s.quiet);
  const feed = useRoomsFeed();
  const query = useQuery({
    queryKey: ["publicRooms", uid],
    queryFn: () => backendService.fetchRooms(),
    enabled: uid != null,
    refetchInterval: quiet || feed ? false : pollMs,
    staleTime: feed ? Infinity : 0,
    retry: false,
  });
  return { uid, query };
};
